//! Particle event interchange. See docs/events.md for the file layouts and units.
use crate::{
    catalog::{NUM_PARTICLES, PROTON, from_pdg, species},
    sim::{Config, World},
};
use anyhow::{Context, Result, bail, ensure};
use glam::DVec3;
use std::{fs, path::Path};

const MOMENTUM: [&str; 3] = ["px", "py", "pz"];
const POSITION: [&str; 3] = ["x", "y", "z"];
const VERTEX: [&str; 3] = ["vx", "vy", "vz"];
const HISTORY: [&str; 5] = ["time", "count", "kinetic", "potential", "charge"];

enum Format {
    Csv,
    #[cfg(feature = "hdf5")]
    Hdf5,
}

fn format(path: &Path) -> Result<Format> {
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("csv") => Ok(Format::Csv),
        #[cfg(feature = "hdf5")]
        Some("h5" | "hdf5") => Ok(Format::Hdf5),
        #[cfg(not(feature = "hdf5"))]
        Some("h5" | "hdf5") => bail!("HDF5 support requires the hdf5 feature"),
        _ => bail!("expected a .csv, .h5 or .hdf5 path: {}", path.display()),
    }
}

/// Load up to `limit` particles, multiplying their momenta by `scale` (normally 1).
pub fn load(path: &Path, limit: usize, scale: f64, seed: u64) -> Result<World> {
    ensure!(scale.is_finite(), "momentum scale must be finite");
    match format(path)? {
        Format::Csv => load_csv(path, limit, scale, seed),
        #[cfg(feature = "hdf5")]
        Format::Hdf5 => h5::load(path, limit, scale, seed),
    }
    .with_context(|| format!("loading {}", path.display()))
}

/// Create a new export. Each history row holds time, count, kinetic, potential and charge.
pub fn save(path: &Path, w: &World, history: &[[f64; 5]]) -> Result<()> {
    ensure!(
        [w.p.len(), w.kind.len(), w.frozen.len()]
            .iter()
            .all(|&n| n == w.len()),
        "inconsistent particle array lengths"
    );
    for i in 0..w.len() {
        ensure!(
            w.kind[i] < NUM_PARTICLES,
            "invalid particle type at index {i}"
        );
        check_vectors(w.x[i], w.p[i]).with_context(|| format!("particle {i}"))?;
    }
    ensure!(
        history.iter().flatten().all(|v| v.is_finite()),
        "non-finite history value"
    );
    match format(path)? {
        Format::Csv => save_csv(path, w, history),
        #[cfg(feature = "hdf5")]
        Format::Hdf5 => h5::save(path, w, history),
    }
    .with_context(|| format!("saving {}", path.display()))
}

fn check_vectors(x: DVec3, p: DVec3) -> Result<()> {
    ensure!(x.is_finite(), "non-finite position");
    ensure!(
        p.length_squared().is_finite(),
        "non-finite or overflowing momentum"
    );
    Ok(())
}

// Preserve the approximations in the original Python data_loader.PDG_TO_TYPE.
fn event_kind(code: i32) -> usize {
    from_pdg(code)
        .or_else(|| {
            from_pdg(match code.checked_abs()? {
                311 | 130 => 310,
                3212 => 3122,
                3322 => 3312,
                2214 | 2114 | 1114 => 2224,
                411 => 421,
                other => other,
            })
        })
        .unwrap_or(PROTON)
}

// Both formats resolve the same column aliases. Keep complete triples together.
struct Columns {
    position: Option<[&'static str; 3]>,
    pdg: Option<&'static str>,
    frozen: bool,
}

impl Columns {
    fn resolve(has: impl Fn(&str) -> bool) -> Result<Self> {
        for key in MOMENTUM {
            ensure!(has(key), "missing momentum column {key}");
        }
        let position = [POSITION, VERTEX]
            .into_iter()
            .find(|keys| keys.iter().all(|k| has(k)));
        ensure!(
            position.is_some() || !POSITION.into_iter().chain(VERTEX).any(&has),
            "expected a complete x,y,z or vx,vy,vz triple"
        );
        let pdg = ["pdgId", "pdgid", "pid", "pdg_id", "pdg"]
            .into_iter()
            .find(|k| has(k));
        Ok(Self {
            position,
            pdg,
            frozen: has("frozen"),
        })
    }

    fn append(&self, w: &mut World, scale: f64, get: impl Fn(&str) -> Result<f64>) -> Result<()> {
        let vector =
            |[a, b, c]: [&str; 3]| -> Result<DVec3> { Ok(DVec3::new(get(a)?, get(b)?, get(c)?)) };
        let p = vector(MOMENTUM)? * scale;
        let x = self.position.map(vector).transpose()?.unwrap_or_default();
        check_vectors(x, p)?;
        let code = self.pdg.map(&get).transpose()?.unwrap_or(2212.);
        ensure!(
            code.fract() == 0. && (i32::MIN as f64..=i32::MAX as f64).contains(&code),
            "invalid PDG ID {code}"
        );
        let kind = event_kind(code as i32);
        let frozen = if self.frozen { get("frozen")? } else { 0. };
        ensure!(frozen == 0. || frozen == 1., "expected frozen = 0 or 1");
        let i = w.push(kind, x, p);
        w.frozen[i] = frozen == 1.;
        Ok(())
    }
}

fn load_csv(path: &Path, limit: usize, scale: f64, seed: u64) -> Result<World> {
    let mut reader = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .comment(Some(b'#'))
        .from_path(path)?;
    let mut indices = std::collections::HashMap::new();
    for (i, name) in reader.headers()?.iter().enumerate() {
        ensure!(
            indices.insert(name.to_ascii_lowercase(), i).is_none(),
            "duplicate CSV column {name}"
        );
    }
    let columns = Columns::resolve(|k| indices.contains_key(k))?;
    let mut w = World::new(Config::default(), seed);
    for (i, row) in reader.records().take(limit).enumerate() {
        let row = row?;
        columns
            .append(&mut w, scale, |key| {
                row[indices[key]]
                    .parse()
                    .with_context(|| format!("invalid {key}"))
            })
            .with_context(|| format!("CSV record {}", i + 1))?;
    }
    Ok(w)
}

fn save_csv(path: &Path, w: &World, history: &[[f64; 5]]) -> Result<()> {
    let file = fs::File::create_new(path)?;
    let result = (|| -> Result<()> {
        let mut writer = csv::Writer::from_writer(file);
        writer.write_record(["px", "py", "pz", "pdgId", "x", "y", "z", "frozen"])?;
        for i in 0..w.len() {
            writer.serialize((
                w.p[i].to_array(),
                species(w.kind[i]).pdg,
                w.x[i].to_array(),
                u8::from(w.frozen[i]),
            ))?;
        }
        writer.flush()?;
        if !history.is_empty() {
            let sidecar = path.with_extension("history.csv");
            let file = fs::File::create_new(&sidecar)
                .with_context(|| format!("creating {}", sidecar.display()))?;
            if let Err(err) = write_history(file, history) {
                let _ = fs::remove_file(sidecar);
                return Err(err);
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

fn write_history(file: fs::File, history: &[[f64; 5]]) -> Result<()> {
    let mut writer = csv::Writer::from_writer(file);
    writer.write_record(HISTORY)?;
    for row in history {
        writer.serialize(row)?;
    }
    writer.flush()?;
    Ok(())
}

#[cfg(feature = "hdf5")]
mod h5 {
    use super::*;
    use crate::sim::C;
    use hdf5_metno::{Dataset, File, Group, H5Type};

    const BATCH: usize = 8192;

    #[derive(serde::Serialize, serde::Deserialize)]
    struct Snapshot {
        config: Config,
        time: f64,
        steps: u64,
    }

    impl Snapshot {
        fn validate(&self) -> Result<()> {
            let cfg = self.config;
            ensure!(self.time.is_finite(), "invalid simulation time");
            ensure!(
                [cfg.dt, cfg.half, cfg.soft, cfg.range, cfg.cutoff]
                    .into_iter()
                    .all(|v| v.is_finite() && v > 0.)
                    && [cfg.coulomb, cfg.gravity, cfg.strong, cfg.gm, cfg.drag]
                        .into_iter()
                        .all(f64::is_finite)
                    && cfg.electric.is_finite()
                    && cfg.magnetic.is_finite()
                    && cfg.center.is_finite(),
                "invalid simulation configuration"
            );
            Ok(())
        }
    }

    pub(super) fn load(path: &Path, limit: usize, scale: f64, seed: u64) -> Result<World> {
        let f = File::open(path)?;
        if !MOMENTUM.iter().any(|k| f.link_exists(k)) && f.link_exists("positions") {
            return python_state(&f, limit, scale, seed);
        }
        let columns = Columns::resolve(|k| f.link_exists(k))?;
        let n = vector_len(&f, "px")?;
        let mut w = if f.link_exists("collider_json") {
            let ds = f.dataset("collider_json")?;
            ensure!(
                ds.ndim() == 1 && ds.size() <= 65536,
                "invalid collider_json size"
            );
            let state: Snapshot =
                serde_json::from_slice(&ds.read_raw::<u8>()?).context("invalid collider_json")?;
            state.validate()?;
            let mut w = World::new(state.config, seed);
            w.time = state.time;
            w.steps = state.steps;
            w
        } else {
            World::new(Config::default(), seed)
        };
        let mut datasets = Vec::new();
        for key in MOMENTUM
            .into_iter()
            .chain(columns.position.into_iter().flatten())
            .chain(columns.pdg)
            .chain(columns.frozen.then_some("frozen"))
        {
            datasets.push((key, checked(&f, key, &[n])?));
        }
        // Read bounded slices even if a file advertises very large dimensions.
        let count = n.min(limit);
        for start in (0..count).step_by(BATCH) {
            let end = start.saturating_add(BATCH).min(count);
            let mut data = std::collections::HashMap::new();
            for (name, ds) in &datasets {
                data.insert(
                    *name,
                    ds.read_slice_1d::<f64, _>(start..end)
                        .with_context(|| format!("reading {name}"))?,
                );
            }
            for i in start..end {
                columns
                    .append(&mut w, scale, |key| Ok(data[key][i - start]))
                    .with_context(|| format!("particle {i}"))?;
            }
        }
        Ok(w)
    }

    fn vector_len(f: &File, name: &str) -> Result<usize> {
        let shape = f.dataset(name)?.shape();
        ensure!(
            shape.len() == 1,
            "expected a one-dimensional {name} dataset, got {shape:?}"
        );
        Ok(shape[0])
    }

    fn checked(f: &File, name: &str, shape: &[usize]) -> Result<Dataset> {
        let ds = f
            .dataset(name)
            .with_context(|| format!("reading dataset {name}"))?;
        ensure!(
            ds.shape() == shape,
            "expected {name} shape {shape:?}, got {:?}",
            ds.shape()
        );
        Ok(ds)
    }

    fn python_state(f: &File, limit: usize, scale: f64, seed: u64) -> Result<World> {
        let n = vector_len(f, "types")?;
        let positions = checked(f, "positions", &[n, 3])?;
        let velocities = checked(f, "velocities", &[n, 3])?;
        let types = f.dataset("types")?;
        let count = n.min(limit);
        let mut w = World::new(Config::default(), seed);
        for start in (0..count).step_by(BATCH) {
            let end = start.saturating_add(BATCH).min(count);
            let x = positions.read_slice_2d::<f64, _>((start..end, ..))?;
            let v = velocities.read_slice_2d::<f64, _>((start..end, ..))?;
            let kinds = types.read_slice_1d::<f64, _>(start..end)?;
            for (row, &kind) in kinds.iter().enumerate() {
                let i = start + row;
                ensure!(
                    kind.fract() == 0. && (0.0..NUM_PARTICLES as f64).contains(&kind),
                    "invalid Python type {kind} at index {i}"
                );
                let kind = kind as usize;
                let x = DVec3::new(x[[row, 0]], x[[row, 1]], x[[row, 2]]);
                let v = DVec3::new(v[[row, 0]], v[[row, 1]], v[[row, 2]]);
                ensure!(
                    v.length_squared().is_finite()
                        && (species(kind).mass == 0. || v.length_squared() < C * C),
                    "invalid Python velocity at index {i}"
                );
                let j = w.add(kind, x, v);
                w.p[j] *= scale;
                check_vectors(x, w.p[j]).with_context(|| format!("particle {i}"))?;
            }
        }
        Ok(w)
    }

    pub(super) fn save(path: &Path, w: &World, history: &[[f64; 5]]) -> Result<()> {
        let f = File::create_excl(path)?;
        let result = write(&f, w, history).and_then(|_| Ok(f.close()?));
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }

    fn column<T: H5Type>(g: &Group, name: &str, data: impl Iterator<Item = T>) -> Result<()> {
        let data: Vec<_> = data.collect();
        g.new_dataset_builder().with_data(&data).create(name)?;
        Ok(())
    }

    fn write(f: &File, w: &World, history: &[[f64; 5]]) -> Result<()> {
        let state = Snapshot {
            config: w.cfg,
            time: w.time,
            steps: w.steps,
        };
        state.validate()?;
        f.new_dataset_builder()
            .with_data(&serde_json::to_vec(&state)?)
            .create("collider_json")?;
        f.new_attr::<u64>()
            .create("num_particles")?
            .write_scalar(&(w.len() as u64))?;
        for (keys, values) in [(MOMENTUM, &w.p), (POSITION, &w.x)] {
            for (axis, key) in keys.into_iter().enumerate() {
                column(f, key, values.iter().map(|v| v[axis]))?;
            }
        }
        column(f, "pdgId", w.kind.iter().map(|&k| species(k).pdg))?;
        column(f, "frozen", w.frozen.iter().map(|&b| u8::from(b)))?;

        // Also expose the legacy layout for Python analysis scripts.
        for key in ["positions", "velocities"] {
            let data: Vec<_> = (0..w.len())
                .flat_map(|i| {
                    if key == "positions" {
                        w.x[i].to_array()
                    } else {
                        w.velocity(i).to_array()
                    }
                })
                .collect();
            f.new_dataset::<f64>()
                .shape((w.len(), 3))
                .create(key)?
                .write_raw(&data)?;
        }
        column(f, "types", w.kind.iter().map(|&k| k as i32))?;
        column(f, "masses", w.kind.iter().map(|&k| species(k).mass))?;
        column(f, "charges", w.kind.iter().map(|&k| species(k).charge))?;
        let group = f.create_group("timeseries")?;
        for (j, key) in HISTORY.into_iter().enumerate() {
            column(&group, key, history.iter().map(|row| row[j]))?;
        }
        group.link_hard("kinetic", "ke")?;
        group.link_hard("count", "particles")?;
        f.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ANTIPROTON, ELECTRON, PHOTON};
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("collider-{:016x}", rand::random::<u64>()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn csv_aliases_limit_and_scale() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("input.CSV");
        fs::write(
            &path,
            "pid, px,py,pz,vx,vy,vz,E\n-2212,1,2,-3,4,5,6,ignored\n11,nan,0,0,0,0,0,0\n",
        )?;
        let w = load(&path, 1, 2., 0)?;
        assert_eq!(w.kind, [ANTIPROTON]);
        assert_eq!(w.p, [DVec3::new(2., 4., -6.)]);
        assert_eq!(w.x, [DVec3::new(4., 5., 6.)]);
        assert!(load(&path, 2, 1., 0).is_err());
        fs::write(
            &path,
            "pdgId,px,py,pz\n11.0,1,0,0\n99999,0,0,0\n-311,0,0,0\n",
        )?;
        let w = load(&path, 3, 1., 0)?;
        assert_eq!(w.kind, [ELECTRON, PROTON, 23]);
        assert_eq!(w.x, [DVec3::ZERO; 3]);
        Ok(())
    }

    #[test]
    fn rejects_bad_csv_and_scale() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("input.csv");
        for bad in [
            "px,py\n1,2",
            "px,py,pz\n1,2",
            "px,py,pz,x\n1,2,3,4",
            "px,py,pz,pid\n1,2,3,1.5",
            "px,py,pz,PX\n1,2,3,4",
            "px,py,pz\n1e308,1,2",
        ] {
            fs::write(&path, bad)?;
            assert!(load(&path, 1, 2., 0).is_err(), "{bad}");
        }
        fs::write(&path, "px,py,pz\n1,2,3\n")?;
        assert!(load(&path, 1, f64::NAN, 0).is_err());
        assert_eq!(load(&path, 1, 1., 0)?.kind, [PROTON]);
        Ok(())
    }

    const ROW: [f64; 5] = [0.1, 2., 1.25, -0.5, -1.];
    fn round_trip(path: &Path) -> Result<()> {
        let mut w = World::new(Config::default(), 42);
        w.push(ELECTRON, DVec3::Y, DVec3::new(0.1, 0.2, -0.3));
        w.push(PHOTON, DVec3::ZERO, DVec3::X * 3.);
        w.frozen[0] = true;
        save(path, &w, &[ROW])?;
        assert!(save(path, &World::new(Config::default(), 1), &[]).is_err());
        let imported = load(path, usize::MAX, 1., 42)?;
        assert_eq!(imported.kind, w.kind);
        assert_eq!(imported.p, w.p);
        assert_eq!(imported.x, w.x);
        assert_eq!(imported.frozen, w.frozen);
        Ok(())
    }

    #[test]
    fn csv_round_trip_and_history_conflict() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("run.csv");
        round_trip(&path)?;
        let history = dir.0.join("run.history.csv");
        let original = fs::read_to_string(&history)?;
        assert_eq!(
            original,
            "time,count,kinetic,potential,charge\n0.1,2.0,1.25,-0.5,-1.0\n"
        );
        fs::remove_file(&path)?;
        assert!(save(&path, &World::new(Config::default(), 42), &[ROW]).is_err());
        assert!(!path.exists());
        assert_eq!(fs::read_to_string(history)?, original);
        Ok(())
    }

    #[cfg(feature = "hdf5")]
    #[test]
    fn hdf5_round_trip_and_python_columns() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("events.hdf5");
        round_trip(&path)?;
        let f = hdf5_metno::File::open(path)?;
        assert_eq!(f.dataset("positions")?.shape(), [2, 3]);
        assert_eq!(f.dataset("types")?.read_raw::<i32>()?, [0, 12]);
        assert_eq!(f.dataset("timeseries/ke")?.read_raw::<f64>()?, [ROW[2]]);
        for (i, key) in HISTORY.iter().enumerate() {
            assert_eq!(
                f.dataset(&format!("timeseries/{key}"))?.read_raw::<f64>()?,
                [ROW[i]]
            );
        }
        Ok(())
    }

    #[cfg(feature = "hdf5")]
    #[test]
    fn hdf5_empty_world_preserves_settings_and_time() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("empty.h5");
        let mut w = World::new(
            Config {
                periodic: true,
                magnetic: DVec3::Z,
                half: 23.,
                ..Config::default()
            },
            7,
        );
        w.time = 1.25;
        w.steps = 625;
        save(&path, &w, &[])?;
        let loaded = load(&path, 1, 1., 7)?;
        assert!(loaded.is_empty());
        assert_eq!(loaded.cfg, w.cfg);
        assert_eq!(loaded.time, w.time);
        assert_eq!(loaded.steps, w.steps);
        Ok(())
    }

    #[cfg(feature = "hdf5")]
    #[test]
    fn hdf5_vertex_and_inconsistent_lengths() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("input.h5");
        let f = hdf5_metno::File::create_excl(&path)?;
        for (i, name) in MOMENTUM.into_iter().chain(VERTEX).enumerate() {
            f.new_dataset_builder()
                .with_data(&[i as f32, 2.])
                .create(name)?;
        }
        f.new_dataset_builder()
            .with_data(&[-2212i32, 22])
            .create("pid")?;
        let w = load(&path, 1, 2., 1)?;
        assert_eq!(w.x, [DVec3::new(3., 4., 5.)]);
        assert_eq!(w.p, [DVec3::new(0., 2., 4.)]);
        assert_eq!(w.kind, [ANTIPROTON]);
        f.new_dataset_builder()
            .with_data(&[11i32])
            .create("pdgId")?;
        assert!(load(&path, 1, 1., 1).is_err());
        Ok(())
    }

    #[cfg(feature = "hdf5")]
    #[test]
    fn python_state_converts_velocity_before_scaling() -> Result<()> {
        let dir = Temp::new();
        let path = dir.0.join("state.h5");
        let f = hdf5_metno::File::create_excl(&path)?;
        let types = f
            .new_dataset_builder()
            .with_data(&[0i32, 26])
            .create("types")?;
        f.new_dataset::<f32>()
            .shape((2, 3))
            .create("positions")?
            .write_raw(&[4f32, 5., 6., 1., 2., 3.])?;
        f.new_dataset::<f32>()
            .shape((2, 3))
            .create("velocities")?
            .write_raw(&[15f32, 0., 0., 30., 0., 0.])?;
        let w = load(&path, 1, 2., 0)?;
        assert_eq!(w.kind, [ELECTRON]);
        assert_eq!(w.x, [DVec3::new(4., 5., 6.)]);
        assert!((w.p[0].x - 30. * species(ELECTRON).mass / 0.75_f64.sqrt()).abs() < 1e-14);
        assert!(load(&path, 2, 1., 0).is_err());
        types.write_raw(&[-1i32, 26])?;
        assert!(load(&path, 1, 1., 0).is_err());
        Ok(())
    }
}
