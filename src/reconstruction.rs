//! Reconstruct associated hits in a uniform solenoid. See docs/reconstruction.md.
use anyhow::{Context, Result, ensure};
use collider::catalog::{PROTON_MASS_MEV, from_pdg, species};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, BufWriter, Read, Write},
    path::PathBuf,
};

mod fit;
mod metrics;
#[cfg(test)]
mod tests;

use fit::Track;
use metrics::{Efficiency, Validation};

#[derive(clap::Args)]
pub struct Options {
    /// Detector CSV with event,track,layer,x,y,z,energy,time (mm, GeV, ns).
    #[arg(long)]
    hits: PathBuf,
    /// Signed uniform axial magnetic field in tesla.
    #[arg(long, allow_negative_numbers = true)]
    bz: f64,
    /// Common rest mass in GeV/c² for opposite-sign pairs (default muon).
    #[arg(long)]
    mass_gev: Option<f64>,
    /// Eligible tracks CSV with event,track,pt_gev, including tracks without hits.
    #[arg(long)]
    truth: Option<PathBuf>,
    /// Create an offline interactive hit, fit and truth comparison.
    #[arg(long)]
    display: Option<PathBuf>,
    /// Create a JSON report here instead of printing to stdout.
    #[arg(long, short)]
    output: Option<PathBuf>,
}

#[derive(Deserialize, Serialize)]
struct Hit {
    event: u64,
    track: u64,
    layer: u64,
    x: f64,
    y: f64,
    z: f64,
    energy: f64,
    time: f64,
}

impl Hit {
    fn xy(&self) -> DVec2 {
        DVec2::new(self.x, self.y)
    }
}

type Key = (u64, u64);

#[derive(Serialize)]
struct Failure {
    event: u64,
    track: u64,
    hits: usize,
    reason: String,
}

#[derive(Serialize)]
struct Vertex {
    event: u64,
    tracks: usize,
    position_mm: DVec3,
    z_rms_mm: f64,
    transverse_rms_mm: f64,
}

#[derive(Serialize)]
struct Pair {
    event: u64,
    tracks: [u64; 2],
    invariant_mass_gev: f64,
}

#[derive(Serialize)]
struct Report {
    bz_t: f64,
    mass_hypothesis_gev: f64,
    fit_efficiency: Efficiency,
    tracks: Vec<Track>,
    failures: Vec<Failure>,
    vertices: Vec<Vertex>,
    pairs: Vec<Pair>,
    truth: Option<Validation>,
}

fn reader<R: Read>(input: R, header: &[&str]) -> Result<csv::Reader<R>> {
    let mut reader = csv::ReaderBuilder::new().from_reader(input);
    ensure!(
        reader.headers()?.iter().eq(header.iter().copied()),
        "expected CSV header {}",
        header.join(",")
    );
    Ok(reader)
}

fn group(input: impl Read) -> Result<BTreeMap<Key, Vec<Hit>>> {
    let mut rows = reader(
        input,
        &["event", "track", "layer", "x", "y", "z", "energy", "time"],
    )?;
    let mut groups = BTreeMap::<Key, Vec<Hit>>::new();
    let mut seen = BTreeSet::new();
    for row in rows.deserialize() {
        let h: Hit = row?;
        let id = (h.event, h.track, h.layer);
        ensure!(
            h.xy().is_finite()
                && h.z.is_finite()
                && h.energy.is_finite()
                && h.energy >= 0.
                && h.time.is_finite(),
            "invalid hit {id:?}"
        );
        ensure!(seen.insert(id), "duplicate hit {id:?}");
        groups.entry((h.event, h.track)).or_default().push(h);
    }
    Ok(groups)
}

// Expand (E1 + E2)^2 - |p1 + p2|^2 using E - |p| = m² / (E + |p|).
// This keeps nearly parallel, highly boosted candidates numerically stable.
fn invariant_mass(a: DVec3, b: DVec3, m: f64) -> Result<f64> {
    let (p, q) = (a.length(), b.length());
    let (e, f) = (p.hypot(m), q.hypot(m));
    let angular = (a / p - b / q).length_squared() * p * q;
    let squared = 2. * m * m * (1. + f / (e + p) + p / (f + q)) + angular;
    ensure!(squared.is_finite(), "invariant mass overflow");
    Ok(squared.sqrt())
}

fn reconstruct(input: impl Read, bz: f64, mass: f64) -> Result<Report> {
    ensure!(bz.is_finite(), "--bz must be finite");
    ensure!(
        (mass * mass).is_finite() && mass >= 0.,
        "invalid --mass-gev"
    );
    let groups = group(input)?;
    let observed = groups.len();
    let mut tracks = Vec::new();
    let mut failures = Vec::new();
    for ((event, track), mut hits) in groups {
        match fit::fit(&mut hits, bz) {
            Ok(t) => tracks.push(t),
            Err(error) => failures.push(Failure {
                event,
                track,
                hits: hits.len(),
                reason: error.to_string(),
            }),
        }
    }

    let mut vertices = Vec::new();
    let mut pairs = Vec::new();
    for event_tracks in tracks.chunk_by(|a, b| a.event == b.event) {
        let prompt: Vec<_> = event_tracks
            .iter()
            .filter_map(|t| t.beam_z_mm.map(|z| (t, z)))
            .collect();
        let event = event_tracks[0].event;
        if prompt.len() >= 2 {
            let n = prompt.len() as f64;
            let z = prompt.iter().map(|(_, z)| z).sum::<f64>() / n;
            let z_variance = prompt
                .iter()
                .map(|(_, v)| ((v - z) / n.sqrt()).powi(2))
                .sum::<f64>();
            let transverse_variance = prompt
                .iter()
                .map(|(t, _)| (t.beam_dca_mm / n.sqrt()).powi(2))
                .sum::<f64>();
            ensure!(
                z_variance.is_finite() && transverse_variance.is_finite(),
                "vertex overflow in event {event}"
            );
            vertices.push(Vertex {
                event,
                tracks: prompt.len(),
                position_mm: DVec3::new(0., 0., z),
                z_rms_mm: z_variance.sqrt(),
                transverse_rms_mm: transverse_variance.sqrt(),
            });
        }
        // Pair every successful same-event opposite-charge fit once, including
        // tracks without a defined prompt beam approach.
        for (i, a) in event_tracks.iter().enumerate() {
            for b in &event_tracks[i + 1..] {
                if let (Some(charge_a), Some(charge_b), Some(momentum_a), Some(momentum_b)) =
                    (a.charge_e, b.charge_e, a.momentum_gev, b.momentum_gev)
                    && charge_a != charge_b
                {
                    pairs.push(Pair {
                        event,
                        tracks: [a.track, b.track],
                        invariant_mass_gev: invariant_mass(momentum_a, momentum_b, mass)?,
                    });
                }
            }
        }
    }
    Ok(Report {
        bz_t: bz,
        mass_hypothesis_gev: mass,
        fit_efficiency: Efficiency::new(tracks.len(), observed),
        tracks,
        failures,
        vertices,
        pairs,
        truth: None,
    })
}

fn muon_mass() -> f64 {
    species(from_pdg(13).expect("catalog includes the muon")).mass * PROTON_MASS_MEV / 1000.
}

pub fn run(args: Options) -> Result<()> {
    let input =
        File::open(&args.hits).with_context(|| format!("opening {}", args.hits.display()))?;
    let mut report = reconstruct(input, args.bz, args.mass_gev.unwrap_or_else(muon_mass))?;
    if let Some(path) = &args.truth {
        report.truth = Some(
            metrics::validate(File::open(path)?, &report.tracks)
                .with_context(|| format!("validating against {}", path.display()))?,
        );
    }
    if let Some(path) = args.display {
        let groups = group(File::open(&args.hits)?)?;
        let truth = args
            .truth
            .map(|p| metrics::read_truth(File::open(p)?))
            .transpose()?
            .unwrap_or_default();
        let fits: BTreeMap<_, _> = report
            .tracks
            .iter()
            .map(|t| ((t.event, t.track), t))
            .collect();
        let keys: BTreeSet<_> = groups.keys().chain(truth.keys()).copied().collect();
        ensure!(!keys.is_empty(), "no tracks to display");
        let mut rows = Vec::new();
        for key in keys {
            let mut hits: Vec<_> = groups.get(&key).into_iter().flatten().collect();
            hits.sort_by(|a, b| a.time.total_cmp(&b.time));
            // Keep identifiers exact even beyond JavaScript's safe integer range.
            let positions: Vec<_> = hits
                .iter()
                .map(|h| (h.x, h.y, h.z, h.layer.to_string(), h.time, h.energy))
                .collect();
            rows.push(serde_json::json!({"event":key.0.to_string(),"track":key.1.to_string(),"hits":positions,"fit":fits.get(&key),"truth":truth.get(&key)}));
        }
        let html = include_str!("reconstruction/display.html").replace(
            "__TRACKS__",
            &serde_json::to_string(&rows)?.replace('<', "\\u003c"),
        );
        File::create_new(path)?.write_all(html.as_bytes())?;
    }
    let stdout = io::stdout();
    let sink: Box<dyn Write + '_> = match args.output {
        Some(path) => Box::new(
            File::create_new(&path).with_context(|| format!("creating {}", path.display()))?,
        ),
        None => Box::new(stdout.lock()),
    };
    let mut out = BufWriter::new(sink);
    serde_json::to_writer_pretty(&mut out, &report)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}
