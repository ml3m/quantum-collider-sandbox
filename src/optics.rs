//! Single-pass Gaussian beam transport in physical units, independent of World.

use std::{
    collections::{HashMap, HashSet},
    f64::consts::TAU,
    fs,
    io::{self, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use collider::catalog;
use glam::DVec2;
use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;
mod transport;
use transport::{Diagnostics, Element, Map, Plane};

#[derive(clap::Args)]
pub struct Options {
    /// Version 1 JSON beam and lattice description.
    lattice: PathBuf,
    /// Write the JSON transport report to this file instead of stdout.
    #[arg(long)]
    output: Option<PathBuf>,
}

pub fn run(args: Options) -> Result<()> {
    let source = fs::read_to_string(&args.lattice)
        .with_context(|| format!("reading {}", args.lattice.display()))?;
    let report = simulate(&source)
        .with_context(|| format!("invalid optics lattice {}", args.lattice.display()))?;
    let mut out: Box<dyn Write> = match args.output {
        Some(path) => Box::new(io::BufWriter::new(
            fs::File::create_new(&path).with_context(|| format!("creating {}", path.display()))?,
        )),
        None => Box::new(io::stdout().lock()),
    };
    serde_json::to_writer_pretty(&mut out, &report)?;
    writeln!(out)?;
    out.flush()?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lattice {
    version: u32,
    pdg: i32,
    momentum_gev_c: f64,
    elements: Vec<Element>,
    bunches: Vec<Bunch>,
    #[serde(default)]
    collisions: Vec<Collision>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bunch {
    id: String,
    population: u64,
    sigma_z_m: f64,
    sigma_delta: f64,
    #[serde(default)]
    mean_delta: f64,
    x: Plane,
    y: Plane,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Collision {
    a: String,
    b: String,
    pairs: u32,
    revolution_hz: f64,
}

#[derive(Serialize)]
struct Report {
    version: u32,
    pdg: i32,
    momentum_gev_c: f64,
    energy_gev: f64,
    rigidity_t_m: f64,
    bunches: Vec<Track>,
    collisions: Vec<Contribution>,
    luminosity_cm2_s: f64,
}

#[derive(Serialize)]
struct Track {
    id: String,
    population: u64,
    sigma_z_m: f64,
    mean_delta: f64,
    sigma_delta: f64,
    sigma_energy_gev: f64,
    stations: Vec<Station>,
}

#[derive(Serialize)]
struct Station {
    element: String,
    s_m: f64,
    field_t: f64,
    gradient_t_per_m: f64,
    x: Diagnostics,
    y: Diagnostics,
}

#[derive(Serialize)]
struct Contribution {
    #[serde(flatten)]
    collision: Collision,
    luminosity_cm2_s: f64,
}

impl Bunch {
    fn track(self, maps: &[Map], beta_gamma: f64, beta_p: f64) -> Result<Track> {
        ensure!(
            self.population > 0 && self.sigma_z_m > 0.0,
            "population and sigma_z_m must be positive"
        );
        ensure!(
            (0.0..=0.1).contains(&self.sigma_delta) && self.mean_delta.abs() <= 0.1,
            "require 0 <= sigma_delta <= 0.1 and |mean_delta| <= 0.1"
        );
        let mut x = self.x.launch(beta_gamma).context("x launch")?;
        let mut y = self.y.launch(beta_gamma).context("y launch")?;
        let mut s_m = 0.0;
        let mut stations = vec![Station {
            element: "entrance".into(),
            s_m,
            field_t: 0.0,
            gradient_t_per_m: 0.0,
            x: x.diagnostics(self.sigma_delta).context("x entrance")?,
            y: y.diagnostics(self.sigma_delta).context("y entrance")?,
        }];
        for map in maps {
            s_m += map.length_m;
            ensure!(s_m.is_finite(), "lattice length overflow");
            x.advance(map.x, map.dispersion, self.mean_delta);
            y.advance(map.y, DVec2::ZERO, self.mean_delta);
            stations.push(Station {
                element: map.name.clone(),
                s_m,
                field_t: map.field_t,
                gradient_t_per_m: map.gradient_t_per_m,
                x: x.diagnostics(self.sigma_delta)
                    .with_context(|| format!("x after {}", map.name))?,
                y: y.diagnostics(self.sigma_delta)
                    .with_context(|| format!("y after {}", map.name))?,
            });
        }
        Ok(Track {
            id: self.id,
            population: self.population,
            sigma_z_m: self.sigma_z_m,
            mean_delta: self.mean_delta,
            sigma_delta: self.sigma_delta,
            sigma_energy_gev: beta_p * self.sigma_delta,
            stations,
        })
    }
}

impl Track {
    fn exit(&self) -> &Station {
        self.stations
            .last()
            .expect("every track includes its entrance")
    }

    // Both transverse positions include the same random momentum error.
    fn xy_covariance(&self) -> f64 {
        let ip = self.exit();
        (ip.x.dispersion_m * self.sigma_delta) * (ip.y.dispersion_m * self.sigma_delta)
    }
}

impl Collision {
    fn luminosity(&self, a: &Track, b: &Track) -> Result<f64> {
        ensure!(
            self.pairs > 0 && self.revolution_hz > 0.0,
            "pairs and revolution_hz must be positive"
        );
        let (p, q) = (a.exit(), b.exit());
        let sx = p.x.sigma_m.hypot(q.x.sigma_m);
        let sy = p.y.sigma_m.hypot(q.y.sigma_m);
        let rho = (a.xy_covariance() + b.xy_covariance()) / (sx * sy);
        let area_factor = (1.0 - rho * rho).sqrt();
        let area = TAU * sx * sy * area_factor;
        ensure!(
            area.is_finite() && area > 0.0,
            "singular transverse overlap"
        );
        let dx = (p.x.position_m - q.x.position_m) / sx;
        let dy = (p.y.position_m - q.y.position_m) / sy;
        let distance2 = dx * dx + ((dy - rho * dx) / area_factor).powi(2);
        let rate = self.revolution_hz * f64::from(self.pairs);
        let luminosity =
            rate * a.population as f64 * b.population as f64 * (-0.5 * distance2).exp() * 1e-4
                / area;
        ensure!(luminosity.is_finite(), "non-finite luminosity");
        Ok(luminosity)
    }
}

fn simulate(source: &str) -> Result<Report> {
    ensure!(
        source.trim_start().starts_with('{'),
        "expected a JSON object"
    );
    let input: Lattice = serde_json::from_str(source)?;
    ensure!(
        input.version == 1,
        "unsupported optics version {}",
        input.version
    );
    ensure!(!input.bunches.is_empty(), "need at least one bunch");
    ensure!(
        input.bunches.len().saturating_mul(input.elements.len() + 1) <= 1_000_000,
        "more than 1000000 bunch stations"
    );
    let kind = catalog::from_pdg(input.pdg).context("unknown beam PDG code")?;
    let species = catalog::species(kind);
    ensure!(
        species.mass > 0.0 && species.charge != 0.0,
        "beam must be massive and charged"
    );
    let p = input.momentum_gev_c;
    let mass = species.mass * catalog::PROTON_MASS_MEV * 1e-3;
    let energy_gev = p.hypot(mass);
    let rigidity_t_m = p / (0.299_792_458 * species.charge);
    ensure!(
        p > 0.0 && rigidity_t_m.is_finite() && (p / mass).is_finite(),
        "invalid momentum_gev_c"
    );
    let maps = input
        .elements
        .into_iter()
        .map(|element| element.transfer(rigidity_t_m))
        .collect::<Result<Vec<_>>>()?;
    let mut bunches = Vec::new();
    let mut by_id = HashMap::new();
    for bunch in input.bunches {
        let id = bunch.id.clone();
        ensure!(
            !id.trim().is_empty() && by_id.insert(id.clone(), bunches.len()).is_none(),
            "empty or duplicate bunch id {id:?}"
        );
        bunches.push(
            bunch
                .track(&maps, p / mass, (p / energy_gev) * p)
                .with_context(|| format!("bunch {id}"))?,
        );
    }
    let find = |id: &str| {
        by_id
            .get(id)
            .map(|&i| &bunches[i])
            .with_context(|| format!("unknown bunch {id:?}"))
    };
    let mut collisions = Vec::new();
    let mut seen_pairs = HashSet::new();
    let mut total = 0.0;
    for collision in input.collisions {
        let (first, second) = if collision.a <= collision.b {
            (&collision.a, &collision.b)
        } else {
            (&collision.b, &collision.a)
        };
        ensure!(
            seen_pairs.insert((first.clone(), second.clone())),
            "duplicate collision pair {:?}-{:?}",
            collision.a,
            collision.b
        );
        let luminosity_cm2_s = collision.luminosity(find(&collision.a)?, find(&collision.b)?)?;
        total += luminosity_cm2_s;
        collisions.push(Contribution {
            collision,
            luminosity_cm2_s,
        });
    }
    ensure!(total.is_finite(), "total luminosity overflow");
    Ok(Report {
        version: input.version,
        pdg: input.pdg,
        momentum_gev_c: p,
        energy_gev,
        rigidity_t_m,
        bunches,
        collisions,
        luminosity_cm2_s: total,
    })
}
