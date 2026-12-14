//! Versioned `.qck` checkpoints for exact continuation on the same build.
//! Save only at a successful step boundary. Force fields and step scratch
//! space are derived, but the neighbor list's traversal order affects both
//! floating-point sums and the order in which contacts consume random draws.

use super::{Config, Counters, World};
use crate::catalog::NUM_PARTICLES;
use anyhow::{Context, Result, ensure};
use glam::DVec3;
use rand_chacha::ChaCha12Rng;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::HashSet,
    fs::{self, File},
    io::{BufReader, BufWriter, Write},
    path::Path,
};

const VERSION: u32 = 1;

// Config normally accepts partial settings. A checkpoint must specify every
// field, including settings that happen to equal today's defaults.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Config", deny_unknown_fields)]
struct CompleteConfig {
    dt: f64,
    half: f64,
    periodic: bool,
    detector: bool,
    cutoff: f64,
    soft: f64,
    coulomb: f64,
    gravity: f64,
    strong: f64,
    range: f64,
    electric: DVec3,
    magnetic: DVec3,
    gm: f64,
    center: DVec3,
    drag: f64,
    reactions: bool,
    decays: bool,
    elastic: bool,
    relativistic: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Neighbors<'a> {
    Cold,
    Warm {
        half: f64,
        radius: f64,
        periodic: bool,
        reference: Cow<'a, [DVec3]>,
    },
}

// Borrow the large columns when saving. Serde owns them when reading.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint<'a> {
    version: u32,
    #[serde(with = "CompleteConfig")]
    config: Config,
    time: f64,
    steps: u64,
    events: Counters,
    rng: ChaCha12Rng,
    next_id: u64,
    id: Cow<'a, [u64]>,
    kind: Cow<'a, [usize]>,
    x: Cow<'a, [DVec3]>,
    p: Cow<'a, [DVec3]>,
    frozen: Cow<'a, [bool]>,
    flashes: Cow<'a, [(DVec3, f64)]>,
    rebuilds: usize,
    neighbors: Neighbors<'a>,
}

impl<'a> Checkpoint<'a> {
    fn capture(w: &'a World) -> Self {
        Self {
            version: VERSION,
            config: w.cfg,
            time: w.time,
            steps: w.steps,
            events: w.events,
            rng: w.rng.clone(),
            next_id: w.next_id,
            id: Cow::Borrowed(&w.id),
            kind: Cow::Borrowed(&w.kind),
            x: Cow::Borrowed(&w.x),
            p: Cow::Borrowed(&w.p),
            frozen: Cow::Borrowed(&w.frozen),
            flashes: Cow::Borrowed(&w.flashes),
            rebuilds: w.neighbors.rebuilds,
            neighbors: match w.neighbors.key {
                None => Neighbors::Cold,
                Some((half, radius, periodic)) => Neighbors::Warm {
                    half,
                    radius,
                    periodic,
                    reference: Cow::Borrowed(&w.neighbors.reference),
                },
            },
        }
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION,
            "unsupported checkpoint version {}",
            self.version
        );
        let c = self.config;
        ensure!(
            [c.dt, c.half, c.soft, c.range, c.cutoff]
                .into_iter()
                .all(|v| v.is_finite() && v > 0.)
                && [c.coulomb, c.gravity, c.strong, c.gm, c.drag]
                    .into_iter()
                    .all(f64::is_finite)
                && c.electric.is_finite()
                && c.magnetic.is_finite()
                && c.center.is_finite(),
            "invalid simulation configuration"
        );
        ensure!(
            self.time.is_finite() && self.events.detected_energy.is_finite(),
            "invalid simulation time or detected energy"
        );
        ensure!(
            self.flashes
                .iter()
                .all(|(x, life)| x.is_finite() && life.is_finite()),
            "invalid flash"
        );
        let n = self.x.len();
        ensure!(
            self.p.len() == n
                && self.kind.len() == n
                && self.frozen.len() == n
                && self.id.len() == n,
            "inconsistent particle array lengths"
        );
        let mut ids = HashSet::with_capacity(n);
        for i in 0..n {
            ensure!(
                self.kind[i] < NUM_PARTICLES,
                "invalid particle kind at index {i}"
            );
            ensure!(
                self.x[i].is_finite() && self.p[i].is_finite(),
                "non-finite particle at index {i}"
            );
            ensure!(
                self.id[i] < self.next_id && ids.insert(self.id[i]),
                "invalid or duplicate particle ID at index {i}"
            );
        }
        if let Neighbors::Warm {
            half,
            radius,
            reference,
            ..
        } = &self.neighbors
        {
            ensure!(
                half.is_finite()
                    && *half > 0.
                    && radius.is_finite()
                    && *radius > 0.
                    && reference.len() == n
                    && reference.iter().all(|x| x.is_finite()),
                "invalid neighbor reference"
            );
        }
        Ok(())
    }

    fn restore(self) -> Result<World> {
        self.validate()?;
        let mut w = World::new(self.config, 0);
        for i in 0..self.x.len() {
            w.push(self.kind[i], self.x[i], self.p[i]);
        }
        w.frozen = self.frozen.into_owned();
        w.id = self.id.into_owned();
        w.next_id = self.next_id;
        w.rng = self.rng;
        w.time = self.time;
        w.steps = self.steps;
        w.events = self.events;
        w.flashes = self.flashes.into_owned();
        // The last rebuild may precede a cell crossing. Reproduce its row
        // order and displacement threshold using those original positions.
        if let Neighbors::Warm {
            half,
            radius,
            periodic,
            reference,
        } = self.neighbors
        {
            w.neighbors.ensure(&reference, half, periodic, radius)?;
        }
        w.neighbors.rebuilds = self.rebuilds;
        Ok(w)
    }
}

/// Encode a solver boundary for an in-memory timeline.
pub fn encode(w: &World) -> Result<Vec<u8>> {
    let state = Checkpoint::capture(w);
    state.validate()?;
    Ok(serde_json::to_vec(&state)?)
}

/// Restore a boundary recorded by [`encode`].
pub fn decode(bytes: &[u8]) -> Result<World> {
    serde_json::from_slice::<Checkpoint<'_>>(bytes)?.restore()
}

fn check_extension(path: &Path) -> Result<()> {
    ensure!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("qck")),
        "expected a .qck path: {}",
        path.display()
    );
    Ok(())
}

/// Save a world to a `.qck` file. Replace an existing checkpoint only after
/// the entire new file has been written and synced.
pub fn save(path: &Path, w: &World) -> Result<()> {
    check_extension(path)?;
    let checkpoint = Checkpoint::capture(w);
    checkpoint.validate()?;
    let temp = path.with_extension(format!("qck.{:016x}.tmp", rand::random::<u64>()));
    let file = File::create_new(&temp).with_context(|| format!("creating {}", temp.display()))?;
    let result = (|| -> Result<()> {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer(&mut writer, &checkpoint)?;
        writer.flush()?;
        writer.get_ref().sync_all()?;
        drop(writer);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("saving checkpoint {}", path.display()))
}

/// Restore a `.qck` file, including the full ChaCha12 stream state.
pub fn load(path: &Path) -> Result<World> {
    check_extension(path)?;
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let checkpoint: Checkpoint = serde_json::from_reader(BufReader::new(file))
        .with_context(|| format!("reading checkpoint {}", path.display()))?;
    checkpoint
        .restore()
        .with_context(|| format!("invalid checkpoint {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{PI_PLUS, PROTON};

    fn path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("collider-{:016x}.qck", rand::random::<u64>()))
    }

    fn restart(w: &World) -> Result<World> {
        let file = path();
        save(&file, w)?;
        let resumed = load(&file);
        fs::remove_file(file)?;
        resumed
    }

    fn assert_same(a: &World, b: &World) {
        // Compare the exact output, including signed zeros and all counters.
        assert_eq!(a.rng, b.rng);
        assert_eq!(
            serde_json::to_string(&Checkpoint::capture(a)).unwrap(),
            serde_json::to_string(&Checkpoint::capture(b)).unwrap()
        );
    }

    #[test]
    fn stochastic_decays_resume_in_the_same_stream() -> Result<()> {
        let mut w = World::new(
            Config {
                decays: true,
                dt: 0.01,
                ..Config::default()
            },
            72,
        );
        w.rng.set_stream(9);
        w.rng.set_word_pos((1 << 65) + 17);
        for i in 0..96 {
            w.push(PI_PLUS, DVec3::X * (i as f64 / 10.), DVec3::Y);
        }
        w.frozen[0] = true;
        for _ in 0..7 {
            w.step();
        }
        let decays = w.events.decays;
        assert!(decays > 0);
        // Leave a gap after the highest surviving ID.
        w.push(PROTON, DVec3::ZERO, DVec3::ZERO);
        w.resize(w.len() - 1);
        w.flashes.push((DVec3::NEG_Z, 0.8));
        w.events.detected_energy = 0.123_456_789_012_345_66;
        let mut resumed = restart(&w)?;
        assert_same(&w, &resumed);
        for _ in 0..20 {
            w.step();
            resumed.step();
        }
        assert!(w.events.decays > decays);
        assert_same(&w, &resumed);
        Ok(())
    }

    #[test]
    fn cell_crossing_preserves_neighbor_order_and_rebuild_schedule() -> Result<()> {
        let mut w = World::new(
            Config {
                periodic: true,
                half: 2.,
                cutoff: 1.5,
                coulomb: 0.25,
                ..Config::default()
            },
            7,
        );
        // Two cells per axis. Cross x=0 while staying well inside the skin.
        w.push(PROTON, -0.001 * DVec3::X, 2. * DVec3::X);
        for x in [-0.7, -0.4, 0.3, 0.8] {
            w.push(PROTON, x * DVec3::X, DVec3::ZERO);
        }
        w.step();
        assert!(w.neighbors.reference[0].x < 0. && w.x[0].x > 0.);
        let mut resumed = restart(&w)?;
        assert_eq!(
            w.neighbors.blocks[0].row(1),
            resumed.neighbors.blocks[0].row(1)
        );
        for _ in 0..80 {
            w.step();
            resumed.step();
            assert_eq!(w.stats().rebuilds, resumed.stats().rebuilds);
        }
        assert!(w.neighbors.rebuilds > 1);
        assert_same(&w, &resumed);
        Ok(())
    }

    #[test]
    fn malformed_checkpoints_and_nonfinite_saves_are_rejected() -> Result<()> {
        let file = path();
        let mut w = World::new(Config::default(), 1);
        w.resize(2);
        assert!(save(&file.with_extension("json"), &w).is_err());
        save(&file, &w)?;
        let original = fs::read(&file)?;
        w.p[0].x = f64::NAN;
        assert!(save(&file, &w).is_err());
        assert_eq!(fs::read(&file)?, original);
        fs::write(&file, &original[..original.len() - 1])?;
        assert!(load(&file).is_err());
        for (key, invalid) in [
            ("version", serde_json::json!(2)),
            ("config", serde_json::json!({})),
            ("kind", serde_json::json!([0, NUM_PARTICLES])),
            ("id", serde_json::json!([0, 0])),
            ("next_id", serde_json::json!(1)),
            ("p", serde_json::json!([])),
        ] {
            let mut data: serde_json::Value = serde_json::from_slice(&original)?;
            data[key] = invalid;
            fs::write(&file, serde_json::to_vec(&data)?)?;
            assert!(load(&file).is_err(), "accepted invalid {key}");
        }
        fs::remove_file(file)?;
        Ok(())
    }
}
