//! Versioned JSON scenarios for seeded runs. See docs/experiments.md.

use std::{
    fmt, fs,
    io::{BufReader, BufWriter, Read, Write},
    marker::PhantomData,
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use clap::ValueEnum;
use collider::{
    catalog::NUM_PARTICLES,
    demo::Demo,
    sim::{Config, World},
};
use glam::DVec3;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::{Map, Value};

const MAX_PARTICLES: usize = 2_000_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    #[serde(default, deserialize_with = "present")]
    demo: Option<String>,
    #[serde(default, deserialize_with = "present")]
    preset: Option<String>,
    seed: u64,
    #[serde(default, deserialize_with = "present")]
    particles: Option<Particles>,
    steps: usize,
    #[serde(default, deserialize_with = "overrides")]
    config: Map<String, Value>,
}

// Optional fields may be omitted, but an explicit null is invalid.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

// Serde normally accepts positional arrays for structs, even with deny_unknown_fields.
struct Object<T>(T);
impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);
        impl<'de, T: Deserialize<'de>> de::Visitor<'de> for ObjectVisitor<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                T::deserialize(de::value::MapAccessDeserializer::new(map)).map(Object)
            }
        }
        d.deserialize_map(ObjectVisitor(PhantomData))
    }
}

enum Particles {
    Count(usize),
    List(Vec<Particle>),
}

impl<'de> Deserialize<'de> for Particles {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Source;
        impl<'de> de::Visitor<'de> for Source {
            type Value = Particles;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a particle count or an array of particle objects")
            }

            fn visit_u64<E: de::Error>(self, n: u64) -> Result<Particles, E> {
                if !(1..=MAX_PARTICLES as u64).contains(&n) {
                    return Err(E::custom(format!(
                        "particles must be in 1..={MAX_PARTICLES}"
                    )));
                }
                Ok(Particles::Count(n as usize))
            }

            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Particles, A::Error> {
                let mut rows = Vec::new();
                while let Some(Object(row)) = seq
                    .next_element::<Object<Particle>>()
                    .map_err(|e| de::Error::custom(format!("particles[{}]: {e}", rows.len())))?
                {
                    if rows.len() == MAX_PARTICLES {
                        return Err(de::Error::custom(format!(
                            "at most {MAX_PARTICLES} particles allowed"
                        )));
                    }
                    rows.push(row);
                }
                if rows.is_empty() {
                    return Err(de::Error::custom("particles must not be empty"));
                }
                Ok(Particles::List(rows))
            }
        }
        d.deserialize_any(Source)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Particle {
    kind: usize,
    position: DVec3,
    momentum: DVec3,
    frozen: bool,
}

impl Particle {
    fn at(w: &World, i: usize) -> Self {
        Self {
            kind: w.kind[i],
            position: w.x[i],
            momentum: w.p[i],
            frozen: w.frozen[i],
        }
    }

    fn validate(&self, i: usize, half: f64) -> Result<()> {
        ensure!(
            self.kind < NUM_PARTICLES,
            "particles[{i}].kind must be in 0..{NUM_PARTICLES}"
        );
        ensure!(
            self.position.is_finite() && self.position.abs().max_element() <= half,
            "particles[{i}].position must be finite and inside ±config.half"
        );
        ensure!(
            self.momentum.length_squared().is_finite(),
            "particles[{i}].momentum is non-finite or overflowing"
        );
        Ok(())
    }
}

// A plain JSON map would silently keep the last of two conflicting settings.
fn overrides<'de, D: Deserializer<'de>>(d: D) -> Result<Map<String, Value>, D::Error> {
    struct Overrides;
    impl<'de> de::Visitor<'de> for Overrides {
        type Value = Map<String, Value>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("an object of config overrides")
        }

        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut values = Map::new();
            while let Some(key) = map.next_key::<String>()? {
                if values.contains_key(&key) {
                    return Err(de::Error::custom(format!("duplicate config.{key}")));
                }
                values.insert(key, map.next_value()?);
            }
            Ok(values)
        }
    }
    d.deserialize_map(Overrides)
}

pub fn load(path: &Path) -> Result<(World, usize, u64)> {
    let file = fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    parse(BufReader::new(file)).with_context(|| format!("invalid experiment {}", path.display()))
}

fn parse(reader: impl Read) -> Result<(World, usize, u64)> {
    let Object(m): Object<Manifest> = serde_json::from_reader(reader)?;
    ensure!(m.steps > 0, "steps must be positive");
    let preset = match (m.version, m.demo, m.preset) {
        (1, Some(name), None) => Some(name),
        (1, _, _) => bail!("version 1 requires demo and does not support preset"),
        (2, None, preset) => preset,
        (2, Some(_), _) => bail!("use preset instead of demo in version 2"),
        (version, _, _) => bail!("unsupported experiment version {version}"),
    };
    let mut world = if let Some(name) = preset {
        let count = match m.particles {
            None => None,
            Some(Particles::Count(n)) => Some(n),
            Some(Particles::List(_)) => bail!("a preset accepts only a particle count"),
        };
        Demo::from_str(&name, false)
            .map_err(anyhow::Error::msg)?
            .build(m.seed, count)
    } else {
        let Some(Particles::List(rows)) = m.particles else {
            bail!("version 2 requires a preset or an explicit particles array");
        };
        let cfg = configure(Config::default(), m.config)?;
        let mut world = World::new(cfg, m.seed);
        for (i, row) in rows.into_iter().enumerate() {
            row.validate(i, cfg.half)?;
            let index = world.push(row.kind, row.position, row.momentum);
            world.frozen[index] = row.frozen;
        }
        return Ok((world, m.steps, m.seed));
    };
    world.cfg = configure(world.cfg, m.config)?;
    ensure!(
        world
            .x
            .iter()
            .all(|x| x.abs().max_element() <= world.cfg.half),
        "config.half excludes initial particles"
    );
    Ok((world, m.steps, m.seed))
}

fn configure(base: Config, overrides: Map<String, Value>) -> Result<Config> {
    // Config defaults differ from the demo's settings and its deserializer
    // ignores unknown fields. Replace only keys already present in this demo.
    let mut config = serde_json::to_value(base)?;
    for (name, value) in overrides {
        let slot = config
            .get_mut(&name)
            .with_context(|| format!("unknown config.{name}"))?;
        *slot = value;
    }
    let cfg = serde_json::from_value(config).context("invalid config override")?;
    validate_config(cfg)?;
    Ok(cfg)
}

fn validate_config(c: Config) -> Result<()> {
    for (name, value) in [
        ("dt", c.dt),
        ("half", c.half),
        ("cutoff", c.cutoff),
        ("soft", c.soft),
        ("range", c.range),
    ] {
        ensure!(
            value.is_finite() && value > 0.,
            "config.{name} must be finite and positive"
        );
    }
    for (name, value) in [
        ("coulomb", c.coulomb),
        ("gravity", c.gravity),
        ("strong", c.strong),
        ("gm", c.gm),
        ("drag", c.drag),
    ] {
        ensure!(
            value.is_finite() && value >= 0.,
            "config.{name} must be finite and nonnegative"
        );
    }
    for (name, value) in [
        ("electric", c.electric),
        ("magnetic", c.magnetic),
        ("center", c.center),
    ] {
        ensure!(value.is_finite(), "config.{name} must be finite");
    }
    ensure!(
        !(c.periodic && c.detector),
        "periodic and detector are mutually exclusive"
    );
    ensure!(
        c.relativistic || !(c.reactions || c.decays),
        "reactions and decays require relativistic motion"
    );
    Ok(())
}

#[derive(Serialize)]
struct Snapshot<'a> {
    version: u32,
    seed: u64,
    steps: usize,
    config: Config,
    #[serde(serialize_with = "write_particles")]
    particles: &'a World,
}

fn write_particles<S: Serializer>(w: &World, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq((0..w.len()).map(|i| Particle::at(w, i)))
}

/// Create a fresh scenario using the current particles as initial conditions.
/// Time, IDs, counters and the RNG restart when the file is loaded.
pub fn save(path: &Path, w: &World, seed: u64, steps: usize) -> Result<()> {
    ensure!(steps > 0, "steps must be positive");
    ensure!(
        (1..=MAX_PARTICLES).contains(&w.len()),
        "particles must be in 1..={MAX_PARTICLES}"
    );
    ensure!(
        [w.p.len(), w.kind.len(), w.frozen.len()]
            .iter()
            .all(|&n| n == w.len()),
        "inconsistent particle array lengths"
    );
    validate_config(w.cfg)?;
    for i in 0..w.len() {
        Particle::at(w, i).validate(i, w.cfg.half)?;
    }

    let snapshot = Snapshot {
        version: 2,
        seed,
        steps,
        config: w.cfg,
        particles: w,
    };
    let file =
        fs::File::create_new(path).with_context(|| format!("creating {}", path.display()))?;
    let result = (|| -> Result<()> {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer_pretty(&mut writer, &snapshot)?;
        writeln!(writer)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result.with_context(|| format!("saving {}", path.display()))
}

/// The desktop save dialog handles overwrite confirmation. Keep create-new
/// semantics for batch jobs, and never truncate a working scenario on error.
#[cfg(feature = "desktop")]
pub fn replace(path: &Path, w: &World, seed: u64, steps: usize) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("qcs")),
        "Expected a .qcs filename"
    );
    let tmp = path.with_extension(format!("qcs.{:016x}.tmp", rand::random::<u64>()));
    save(&tmp, w, seed, steps)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_changes_dynamics_but_keeps_seeded_plasma() -> Result<()> {
        let (mut world, steps, _) = load(Path::new("examples/plasma.json"))?;
        let mut expected = Demo::Plasma.build(42, Some(512));
        expected.cfg.dt = 0.001;
        expected.cfg.coulomb = 0.4;
        expected.cfg.magnetic.z = 0.1;
        assert_eq!(steps, 100);
        assert_eq!(world.cfg, expected.cfg);
        assert_eq!(world.steps, 0);
        world.step();
        expected.step();
        assert_eq!(world.x, expected.x);
        assert_eq!(world.p, expected.p);
        Ok(())
    }

    #[test]
    fn omitted_options_preserve_each_demo() -> Result<()> {
        for &demo in Demo::value_variants() {
            let name = demo.to_possible_value().unwrap();
            let text =
                serde_json::json!({"version":1, "demo":name.get_name(), "seed":0, "steps":1});
            let (world, _, _) = parse(text.to_string().as_bytes())?;
            let expected = demo.build(0, None);
            assert_eq!(world.cfg, expected.cfg);
            assert_eq!(world.x, expected.x);
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_run_options() {
        for text in [
            r#"[1,"gas",42,10,20,{}]"#,
            r#"{"version":2,"demo":"gas","seed":42,"steps":1}"#,
            r#"{"version":1,"demo":"Gas","seed":42,"steps":1}"#,
            r#"{"version":1,"demo":"gas","steps":1}"#,
            r#"{"version":1,"demo":"gas","seed":-1,"steps":1}"#,
            r#"{"version":1,"demo":"gas","seed":42,"steps":0}"#,
            r#"{"version":1,"demo":"gas","seed":42,"steps":1,"paritcles":5}"#,
            r#"{"version":1,"demo":"gas","seed":42,"steps":1,"particles":null}"#,
            r#"{"version":1,"demo":"gas","seed":42,"steps":1,"particles":0}"#,
            r#"{"version":1,"demo":"gas","seed":42,"steps":1,"particles":2000001}"#,
            r#"{"version":3,"preset":"gas","seed":42,"steps":1}"#,
            r#"{"version":1,"demo":"gas","seed":42,"steps":1,"preset":"gas"}"#,
            r#"{"version":2,"preset":"gas","seed":42,"steps":1,"particles":null}"#,
            r#"{"version":2,"preset":"gas","seed":42,"steps":1,"steps":2}"#,
            r#"{"version":2,"preset":"gas","seed":18446744073709551616,"steps":1}"#,
            r#"{"version":2,"seed":42,"steps":1}"#,
            r#"{"version":2,"seed":42,"steps":1,"particles":42}"#,
            r#"{"version":2,"seed":42,"steps":1,"particles":[]}"#,
        ] {
            assert!(parse(text.as_bytes()).is_err(), "accepted {text}");
        }
    }

    #[test]
    fn rejects_invalid_overrides_including_conflicts_with_preset() {
        for config in [
            "null",
            r#"{"coluomb":1}"#,
            r#"{"dt":1,"dt":2}"#,
            r#"{"dt":0}"#,
            r#"{"soft":-1}"#,
            r#"{"drag":-0.1}"#,
            r#"{"half":0.1}"#,
            r#"{"electric":[0,0]}"#,
            r#"{"magnetic":[1,2,3,4]}"#,
            r#"{"elastic":1}"#,
            r#"{"detector":true}"#,
            r#"{"relativistic":false,"decays":true}"#,
            r#"{"dt":1e999}"#,
            r#"{"electric":[0,1e999,0]}"#,
        ] {
            let text = format!(
                r#"{{"version":1,"demo":"plasma","seed":1,"particles":8,"steps":1,"config":{config}}}"#
            );
            assert!(parse(text.as_bytes()).is_err(), "accepted {text}");
        }
    }

    #[test]
    fn version_two_examples_apply_overrides_to_the_right_defaults() -> Result<()> {
        let (gas, steps, _) = load(Path::new("examples/gas.qcs"))?;
        let mut expected = Demo::Gas.build(42, None);
        expected.cfg.dt = 0.001;
        expected.cfg.gravity = 0.02;
        assert_eq!(steps, 100);
        assert_eq!(gas.cfg, expected.cfg);
        assert_eq!(gas.x, expected.x);
        assert_eq!(gas.p, expected.p);
        let (mut explicit, steps, _) = load(Path::new("examples/two-particle.qcs"))?;
        assert_eq!(steps, 250);
        assert_eq!(
            explicit.cfg,
            Config {
                dt: 0.001,
                coulomb: 0.5,
                magnetic: DVec3::Z * 0.1,
                ..Config::default()
            }
        );
        assert_eq!(explicit.kind, [26, 27]);
        assert_eq!(explicit.p, [DVec3::X, DVec3::ZERO]);
        assert_eq!(explicit.frozen, [false, true]);
        explicit.try_step()?;
        assert!(explicit.x[0].x > -2.);
        assert_eq!(explicit.x[1], 2. * DVec3::X);
        Ok(())
    }

    #[test]
    fn particle_sources_are_mutually_exclusive() -> Result<()> {
        let (world, _, _) =
            parse(br#"{"version":2,"preset":"gas","particles":12,"seed":1,"steps":3}"#.as_slice())?;
        assert_eq!(world.x, Demo::Gas.build(1, Some(12)).x);
        let mut manifest: Value =
            serde_json::from_str(include_str!("../examples/two-particle.qcs"))?;
        for (version, key) in [(1, "demo"), (2, "preset")] {
            manifest["version"] = version.into();
            manifest[key] = "gas".into();
            assert!(parse(manifest.to_string().as_bytes()).is_err());
            manifest.as_object_mut().unwrap().remove(key);
        }
        Ok(())
    }

    #[test]
    fn particle_rows_are_strict_and_errors_identify_the_row() -> Result<()> {
        let row = r#"{"kind":39,"position":[-12,12,0],"momentum":[1,2,3],"frozen":false}"#;
        let input = |second: &str| {
            format!(r#"{{"version":2,"seed":0,"steps":1,"particles":[{row},{second}]}}"#)
        };
        let (world, _, _) = parse(input(row).as_bytes())?;
        assert_eq!(world.cfg, Config::default());
        for bad in [
            "[39,[-12,12,0],[1,2,3],false]".to_owned(),
            row.replace("39", "40"),
            row.replace("39", "-1"),
            row.replace("39", "39,\"kind\":0"),
            row.replace("-12", "-12.01"),
            row.replace("1,2,3", "1,2"),
            row.replace("1,2,3", "1e308,2,3"),
            row.replace("momentum", "velocity"),
            row.replace(",\"frozen\":false", ""),
            row.replace("false", "null"),
            row.replace("false", "0"),
            row.replace("false", "false,\"extra\":0"),
        ] {
            let err = parse(input(&bad).as_bytes()).err().expect("invalid row");
            assert!(err.to_string().contains("particles[1]"), "{bad}: {err}");
        }
        Ok(())
    }

    #[test]
    fn saved_snapshot_restarts_with_supplied_seed_and_steps() -> Result<()> {
        let path = std::env::temp_dir().join(format!("collider-{}.qcs", rand::random::<u64>()));
        let mut world = Demo::Rutherford.build(5, None);
        world.try_step()?;
        world.events.hits = 3;
        world.id[0] = 99;
        save(&path, &world, u64::MAX, 17)?;
        assert!(save(&path, &world, 4, 2).is_err());
        let data: Value = serde_json::from_reader(fs::File::open(&path)?)?;
        let (mut loaded, steps, _) = load(&path)?;
        fs::remove_file(&path)?;
        assert_eq!(data["version"], 2);
        assert_eq!(data["seed"], u64::MAX);
        assert_eq!(data["config"], serde_json::to_value(world.cfg)?);
        assert!(data["particles"].is_array());
        assert_eq!(steps, 17);
        assert_eq!(loaded.cfg, world.cfg);
        assert_eq!(loaded.x, world.x);
        assert_eq!(loaded.p, world.p);
        assert_eq!(loaded.kind, world.kind);
        assert_eq!(loaded.frozen, world.frozen);
        assert_eq!(loaded.time, 0.);
        assert_eq!(loaded.steps, 0);
        assert_eq!(loaded.id[0], 0);
        assert_eq!(loaded.events.hits, 0);
        let mut fresh = World::new(world.cfg, u64::MAX);
        fresh.resize(1);
        loaded.resize(world.len() + 1);
        assert_eq!(loaded.x.last(), fresh.x.first());
        Ok(())
    }

    #[test]
    fn schema_tracks_config_catalog_and_presets() -> Result<()> {
        let schema: Value = serde_json::from_str(include_str!("../schema/qcs.schema.json"))?;
        let defs = &schema["$defs"];
        let keys = defs["config"]["properties"].as_object().unwrap();
        let config = serde_json::to_value(Config::default())?;
        let actual = config.as_object().unwrap();
        assert_eq!(keys.len(), actual.len());
        assert!(actual.keys().all(|key| keys.contains_key(key)));
        assert_eq!(
            defs["particle"]["properties"]["kind"]["maximum"],
            NUM_PARTICLES - 1
        );
        assert_eq!(defs["count"]["maximum"], MAX_PARTICLES);
        let presets = defs["preset"]["enum"].as_array().unwrap();
        assert_eq!(presets.len(), Demo::value_variants().len());
        for demo in Demo::value_variants() {
            let name = demo.to_possible_value().unwrap();
            assert!(presets.iter().any(|preset| preset == name.get_name()));
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_snapshots_before_creating_output() {
        let path = std::env::temp_dir().join(format!("collider-{}.qcs", rand::random::<u64>()));
        let mut world = Demo::Minimal.build(5, None);
        assert!(save(&path, &world, 99, 0).is_err());
        let invalid = |world: &World| {
            assert!(save(&path, world, 99, 17).is_err());
            assert!(!path.exists());
        };
        invalid(&World::new(Config::default(), 0));
        world.cfg.dt = f64::INFINITY;
        invalid(&world);
        world.cfg = Config::default();
        world.cfg.center.y = f64::NAN;
        invalid(&world);
        world.cfg = Config::default();
        world.x[0].x = 100.;
        invalid(&world);
        world.x[0] = DVec3::ZERO;
        world.p[0].x = f64::MAX;
        invalid(&world);
        world.p[0] = DVec3::ZERO;
        world.kind[0] = NUM_PARTICLES;
        invalid(&world);
        world.kind[0] = 0;
        world.frozen.pop();
        invalid(&world);
    }
}
