//! Versioned JSON inputs for seeded headless runs.

use std::{fmt, fs, path::Path};

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use collider::{demo::Demo, sim::World};
use serde::{Deserialize, Deserializer, de};
use serde_json::{Map, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    demo: String,
    seed: u64,
    #[serde(default, deserialize_with = "particle_count")]
    particles: Option<usize>,
    steps: usize,
    #[serde(default, deserialize_with = "overrides")]
    config: Map<String, Value>,
}

// Omission uses the preset count. An explicit null is a malformed count.
fn particle_count<'de, D: Deserializer<'de>>(d: D) -> Result<Option<usize>, D::Error> {
    usize::deserialize(d).map(Some)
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

pub fn load(path: &Path) -> Result<(World, usize)> {
    let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    parse(&text).with_context(|| format!("invalid experiment {}", path.display()))
}

fn parse(text: &str) -> Result<(World, usize)> {
    // Serde also accepts positional arrays for structs. Require named options.
    ensure!(text.trim_start().starts_with('{'), "expected a JSON object");
    let m: Manifest = serde_json::from_str(text)?;
    ensure!(
        m.version == 1,
        "unsupported experiment version {}",
        m.version
    );
    ensure!(m.steps > 0, "steps must be positive");
    if let Some(n) = m.particles {
        ensure!(
            (1..=2_000_000).contains(&n),
            "particles must be in 1..=2000000"
        );
    }
    let demo = Demo::from_str(&m.demo, false).map_err(anyhow::Error::msg)?;
    let mut world = demo.build(m.seed, m.particles);

    // Config defaults differ from the demo's settings and its deserializer
    // ignores unknown fields. Replace only keys already present in this demo.
    let mut config = serde_json::to_value(world.cfg)?;
    for (name, value) in m.config {
        let slot = config
            .get_mut(&name)
            .with_context(|| format!("unknown config.{name}"))?;
        *slot = value;
    }
    world.cfg = serde_json::from_value(config).context("invalid config override")?;
    let c = world.cfg;
    for (name, value) in [
        ("dt", c.dt),
        ("half", c.half),
        ("cutoff", c.cutoff),
        ("soft", c.soft),
        ("range", c.range),
    ] {
        ensure!(value > 0., "config.{name} must be positive");
    }
    for (name, value) in [
        ("coulomb", c.coulomb),
        ("gravity", c.gravity),
        ("strong", c.strong),
        ("gm", c.gm),
        ("drag", c.drag),
    ] {
        ensure!(value >= 0., "config.{name} must be nonnegative");
    }
    ensure!(
        !(c.periodic && c.detector),
        "periodic and detector are mutually exclusive"
    );
    ensure!(
        c.relativistic || !(c.reactions || c.decays),
        "reactions and decays require relativistic motion"
    );
    ensure!(
        world.x.iter().all(|x| x.abs().max_element() <= c.half),
        "config.half excludes initial particles"
    );
    Ok((world, m.steps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_changes_dynamics_but_keeps_seeded_plasma() -> Result<()> {
        let (mut world, steps) = load(Path::new("examples/plasma.json"))?;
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
            let (world, _) = parse(&text.to_string())?;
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
        ] {
            assert!(parse(text).is_err(), "accepted {text}");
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
        ] {
            let text = format!(
                r#"{{"version":1,"demo":"plasma","seed":1,"particles":8,"steps":1,"config":{config}}}"#
            );
            assert!(parse(&text).is_err(), "accepted {text}");
        }
    }
}
