//! Digitize external Geant4 steps in mm, GeV and ns. See docs/detector.md.

use anyhow::{Context, Result, ensure};
use glam::DVec3;
use rand::{Rng, SeedableRng, distr::Open01, rngs::StdRng};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Write},
    path::PathBuf,
};

#[cfg(test)]
mod tests;

#[derive(clap::Args)]
pub struct Options {
    /// Versioned geometry and response calibration JSON.
    #[arg(long)]
    config: PathBuf,
    /// Geant4 sensitive volume steps CSV (mm, GeV, ns).
    #[arg(long)]
    steps: PathBuf,
    /// Create a new measured hit CSV.
    #[arg(long, visible_alias = "hits")]
    output: PathBuf,
    /// Seed for the digitizer, independent of the transport seed.
    #[arg(long, default_value_t = 42)]
    seed: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u32,
    provenance: String,
    layers: Vec<Layer>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    id: u32,
    material: String,
    center_mm: DVec3,
    size_mm: DVec3,
    response: Response,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Response {
    efficiency: f64,
    gain: f64,
    noise_gev: f64,
    fractional_resolution: f64,
    threshold_gev: f64,
    sigma_mm: DVec3,
    sigma_ns: f64,
}

impl Config {
    fn parse(text: &str) -> Result<Self> {
        ensure!(text.trim_start().starts_with('{'), "expected JSON object");
        let mut config: Self = serde_json::from_str(text)?;
        ensure!(
            config.version == 1,
            "unsupported detector version {}",
            config.version
        );
        ensure!(!config.provenance.trim().is_empty(), "missing provenance");
        ensure!(!config.layers.is_empty(), "no sensitive layers");
        config.layers.sort_by_key(|layer| layer.id);
        for (i, layer) in config.layers.iter().enumerate() {
            let id = layer.id;
            let half = layer.size_mm * 0.5;
            let min = layer.center_mm - half;
            let max = layer.center_mm + half;
            ensure!(
                !layer.material.trim().is_empty(),
                "missing material for layer {id}"
            );
            ensure!(
                min.is_finite() && max.is_finite() && min.cmplt(max).all(),
                "invalid bounds for layer {id}"
            );
            for other in &config.layers[..i] {
                ensure!(other.id != id, "duplicate layer {id}");
                let distance = (other.center_mm - layer.center_mm).abs();
                ensure!(
                    !distance.cmplt(half + other.size_mm * 0.5).all(),
                    "layers {} and {id} overlap",
                    other.id
                );
            }
            let r = &layer.response;
            ensure!(
                (0.0..=1.0).contains(&r.efficiency)
                    && r.gain > 0.0
                    && r.gain.is_finite()
                    && r.noise_gev >= 0.0
                    && r.fractional_resolution >= 0.0
                    && r.threshold_gev >= 0.0
                    && r.sigma_mm.cmpge(DVec3::ZERO).all()
                    && r.sigma_ns >= 0.0,
                "invalid calibration for layer {id}"
            );
        }
        Ok(config)
    }
}

const STEPS: [&str; 8] = [
    "event", "track", "layer", "x_mm", "y_mm", "z_mm", "edep_GeV", "time_ns",
];
const HITS: [&str; 8] = ["event", "track", "layer", "x", "y", "z", "energy", "time"];
// The layer index follows the sorted copy numbers, even when IDs are sparse.
type Key = (u64, u64, usize);
type Step = (u64, u64, u32, f64, f64, f64, f64, f64);

#[derive(Clone, Copy)]
struct Signal {
    position: DVec3,
    energy: f64,
    time: f64,
}

fn crossings(config: &Config, input: impl Read) -> Result<BTreeMap<Key, Signal>> {
    let mut reader = csv::Reader::from_reader(input);
    ensure!(
        reader.headers()?.iter().eq(STEPS),
        "expected step header {}",
        STEPS.join(",")
    );
    let mut groups = BTreeMap::new();
    for (i, row) in reader.deserialize::<Step>().enumerate() {
        let n = i + 1;
        let (event, track, id, x, y, z, energy, time) = row?;
        let index = config
            .layers
            .binary_search_by_key(&id, |layer| layer.id)
            .map_err(|_| anyhow::anyhow!("step {n}: unknown layer {id}"))?;
        let layer = &config.layers[index];
        let position = DVec3::new(x, y, z);
        ensure!(
            energy.is_finite() && energy >= 0.0 && time.is_finite() && position.is_finite(),
            "step {n}: invalid deposit, time or position"
        );
        let half = layer.size_mm * 0.5;
        ensure!(
            position.cmpge(layer.center_mm - half).all()
                && position.cmple(layer.center_mm + half).all(),
            "step {n}: outside layer {id}"
        );
        if energy == 0.0 {
            continue;
        }
        // Incremental centroid avoids multiplying world coordinates by the total deposit.
        let group = groups.entry((event, track, index)).or_insert(Signal {
            position,
            energy: 0.0,
            time,
        });
        group.energy += energy;
        ensure!(group.energy.is_finite(), "step {n}: deposit sum overflow");
        group.position += (position - group.position) * (energy / group.energy);
        group.time = group.time.min(time);
    }
    Ok(groups)
}

fn normal(rng: &mut StdRng) -> f64 {
    let u: f64 = rng.sample(Open01);
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * rng.random::<f64>()).cos()
}

impl Response {
    fn digitize(&self, deposit: Signal, rng: &mut StdRng) -> Result<Option<Signal>> {
        if rng.random::<f64>() >= self.efficiency {
            return Ok(None);
        }
        let mean = self.gain * deposit.energy;
        let sigma = self.noise_gev.hypot(self.fractional_resolution * mean);
        let energy = mean + sigma * normal(rng);
        ensure!(energy.is_finite(), "energy response overflow");
        if energy <= 0.0 || energy < self.threshold_gev {
            return Ok(None);
        }
        let position =
            deposit.position + self.sigma_mm * DVec3::new(normal(rng), normal(rng), normal(rng));
        let time = deposit.time + self.sigma_ns * normal(rng);
        ensure!(
            position.is_finite() && time.is_finite(),
            "position or time response overflow"
        );
        Ok(Some(Signal {
            position,
            energy,
            time,
        }))
    }
}

#[derive(Default, Serialize)]
struct Counts {
    crossings: usize,
    hits: usize,
    deposited_gev: f64,
    measured_gev: f64,
}

fn write_hits(
    config: &Config,
    groups: BTreeMap<Key, Signal>,
    seed: u64,
    output: impl Write,
) -> Result<BTreeMap<u32, Counts>> {
    let mut counts: BTreeMap<_, _> = config
        .layers
        .iter()
        .map(|layer| (layer.id, Counts::default()))
        .collect();
    let mut rng = StdRng::seed_from_u64(seed);
    let mut writer = csv::Writer::from_writer(output);
    writer.write_record(HITS)?;
    for ((event, track, index), deposit) in groups {
        let layer = &config.layers[index];
        let id = layer.id;
        let stats = counts.entry(id).or_default();
        stats.crossings += 1;
        stats.deposited_gev += deposit.energy;
        if let Some(hit) = layer
            .response
            .digitize(deposit, &mut rng)
            .with_context(|| format!("event {event}, track {track}, layer {id}"))?
        {
            writer.serialize((
                event,
                track,
                id,
                hit.position.x,
                hit.position.y,
                hit.position.z,
                hit.energy,
                hit.time,
            ))?;
            stats.hits += 1;
            stats.measured_gev += hit.energy;
        }
        ensure!(
            stats.deposited_gev.is_finite() && stats.measured_gev.is_finite(),
            "layer {id}: energy total overflow"
        );
    }
    writer.flush()?;
    Ok(counts)
}

pub fn run(args: Options) -> Result<()> {
    let text = fs::read_to_string(&args.config)
        .with_context(|| format!("reading {}", args.config.display()))?;
    let config =
        Config::parse(&text).with_context(|| format!("loading {}", args.config.display()))?;
    let file =
        File::open(&args.steps).with_context(|| format!("opening {}", args.steps.display()))?;
    let groups =
        crossings(&config, file).with_context(|| format!("reading {}", args.steps.display()))?;
    let file = File::create_new(&args.output)
        .with_context(|| format!("creating {}", args.output.display()))?;
    let counts = write_hits(&config, groups, args.seed, file).inspect_err(|_| {
        let _ = fs::remove_file(&args.output);
    })?;
    println!(
        "{}",
        serde_json::json!({"seed": args.seed, "provenance": config.provenance, "layers": counts})
    );
    Ok(())
}
