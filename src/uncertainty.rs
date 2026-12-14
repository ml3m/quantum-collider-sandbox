//! Equal-time convergence and paired seed studies for versioned experiments.

mod statistics;
#[cfg(test)]
mod tests;

use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::PathBuf,
};

use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use collider::{
    demo::Demo,
    sim::{Config, World},
};
use serde::{Deserialize, Serialize};
use statistics::{Summary, summarize};

#[derive(clap::Args)]
pub struct Options {
    /// Version 1 experiment or version 2 scenario specifying the coarse timestep and step count.
    #[arg(long)]
    experiment: PathBuf,
    /// Distinct comma-separated seeds, replacing the manifest seed.
    #[arg(long, value_delimiter = ',')]
    seeds: Vec<u64>,
    /// Final observables, in covariance matrix order.
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        default_value = "kinetic,potential,energy,px"
    )]
    observables: Vec<Observable>,
    /// Vary one config field at a time, e.g. --sweep soft=0.1,0.3. Repeatable.
    #[arg(long, value_name = "FIELD=VALUE,...")]
    sweep: Vec<String>,
    /// Absolute tolerance for the medium-to-fine change in each mean.
    #[arg(long, default_value_t = 1e-8)]
    atol: f64,
    /// Relative tolerance, scaled by the absolute fine mean.
    #[arg(long, default_value_t = 1e-3)]
    rtol: f64,
    /// Exit unsuccessfully after writing the report if any tolerance fails.
    #[arg(long)]
    strict: bool,
    /// Write JSON to this new file instead of stdout.
    #[arg(long)]
    output: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, ValueEnum, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Observable {
    Kinetic,
    Potential,
    Energy,
    Px,
    Py,
    Pz,
    Count,
    MaxSpeed,
    Charge,
    Hits,
    Decays,
    Elastic,
    Annihilations,
    Inelastic,
}

impl Observable {
    fn unit(self) -> &'static str {
        match self {
            Self::Kinetic | Self::Potential | Self::Energy => "M L^2/T^2",
            Self::Px | Self::Py | Self::Pz => "M L/T",
            Self::MaxSpeed => "L/T",
            Self::Charge => "e",
            _ => "count",
        }
    }
}

fn endpoint(mut w: World, steps: usize, observables: &[Observable]) -> Result<Vec<f64>> {
    ensure!(
        w.x.iter().all(|x| x.abs().max_element() <= w.cfg.half),
        "box excludes initial particles"
    );
    for step in 1..=steps {
        w.try_step()
            .with_context(|| format!("integrating step {step}"))?;
    }
    let s = w.try_stats()?;
    ensure!(
        s.time.is_finite()
            && s.energy().is_finite()
            && s.momentum.is_finite()
            && s.max_speed.is_finite()
            && s.charge.is_finite()
            && w.events.detected_energy.is_finite()
            && w.x.iter().all(|x| x.is_finite()),
        "non-finite final state"
    );
    use Observable::*;
    let values: Vec<_> = observables
        .iter()
        .map(|o| match o {
            Kinetic => s.kinetic,
            Potential => s.potential,
            Energy => s.energy(),
            Px => s.momentum.x,
            Py => s.momentum.y,
            Pz => s.momentum.z,
            Count => s.count as f64,
            MaxSpeed => s.max_speed,
            Charge => s.charge,
            Hits => w.events.hits as f64,
            Decays => w.events.decays as f64,
            Elastic => w.events.elastic as f64,
            Annihilations => w.events.annihilations as f64,
            Inelastic => w.events.inelastic as f64,
        })
        .collect();
    ensure!(
        values.iter().all(|v| v.is_finite()),
        "non-finite observable"
    );
    Ok(values)
}

#[derive(Serialize)]
struct Variation {
    field: String,
    value: f64,
    effective_cutoff: f64,
    ensemble: Ensemble,
    paired_shift: Summary,
    central_slope: Option<Summary>,
}

fn config_value(cfg: Config, field: &str) -> f64 {
    match field {
        "soft" => cfg.soft,
        "cutoff" => cfg.cutoff,
        "range" => cfg.range,
        "half" => cfg.half,
        "coulomb" => cfg.coulomb,
        "gravity" => cfg.gravity,
        "strong" => cfg.strong,
        "gm" => cfg.gm,
        "drag" => cfg.drag,
        _ => unreachable!("validated sweep field"),
    }
}

fn variations(base: Config, sweeps: &[String]) -> Result<Vec<(&str, f64, Config)>> {
    let mut settings = vec![];
    for sweep in sweeps {
        let (field, values) = sweep
            .split_once('=')
            .context("expected --sweep FIELD=VALUE,...")?;
        for raw in values.split(',') {
            let value: f64 = raw
                .parse()
                .with_context(|| format!("invalid sweep {field}={raw}"))?;
            let mut cfg = base;
            let slot = match field {
                "soft" => &mut cfg.soft,
                "cutoff" => &mut cfg.cutoff,
                "range" => &mut cfg.range,
                "half" => &mut cfg.half,
                "coulomb" => &mut cfg.coulomb,
                "gravity" => &mut cfg.gravity,
                "strong" => &mut cfg.strong,
                "gm" => &mut cfg.gm,
                "drag" => &mut cfg.drag,
                _ => anyhow::bail!("unsupported sweep field {field}"),
            };
            let positive = matches!(field, "soft" | "cutoff" | "range" | "half");
            ensure!(
                value.is_finite() && value >= 0. && (!positive || value > 0.),
                "invalid sweep {field}={value}"
            );
            *slot = value;
            ensure!(
                !settings
                    .iter()
                    .any(|&(name, v, _)| name == field && v == value),
                "duplicate sweep {field}={value}"
            );
            settings.push((field, value, cfg));
        }
    }
    Ok(settings)
}

// The experiment loader validates the full schema and resolves config overrides.
// Recover only the construction arguments needed to rebuild the RNG per seed.
#[derive(Serialize)]
struct Preset {
    demo: Option<String>,
    preset: Option<String>,
    particles: Option<usize>,
    seed: u64,
}

enum Initial<'a> {
    Preset(Demo, Option<usize>),
    Explicit(&'a World),
}

#[derive(Serialize)]
struct Ensemble {
    dt: f64,
    steps: usize,
    endpoints: Vec<Vec<f64>>,
    summary: Summary,
}

fn ensemble(initial: &Initial<'_>, cfg: Config, steps: usize, args: &Options) -> Result<Ensemble> {
    let mut endpoints = vec![];
    for &seed in &args.seeds {
        let mut world = match initial {
            Initial::Preset(d, count) => d.build(seed, *count),
            Initial::Explicit(source) => {
                let mut w = World::new(cfg, seed);
                for i in 0..source.len() {
                    w.push(source.kind[i], source.x[i], source.p[i]);
                    w.frozen[i] = source.frozen[i];
                }
                w
            }
        };
        world.cfg = cfg;
        endpoints.push(
            endpoint(world, steps, &args.observables)
                .with_context(|| format!("seed {seed}, dt={}, steps={steps}", cfg.dt))?,
        );
    }
    Ok(Ensemble {
        dt: cfg.dt,
        steps,
        summary: summarize(&endpoints)?,
        endpoints,
    })
}

fn shift(new: &Ensemble, reference: &Ensemble) -> Result<Summary> {
    // Both ensembles were generated in exactly the same seed order.
    let rows: Vec<_> = new
        .endpoints
        .iter()
        .zip(&reference.endpoints)
        .map(|(a, b)| a.iter().zip(b).map(|(x, y)| x - y).collect())
        .collect();
    summarize(&rows)
}

#[derive(Serialize)]
struct Refinement {
    observable: Observable,
    status: &'static str,
    order: Option<f64>,
    estimated_fine_error: Option<f64>,
    absolute_change: f64,
    tolerance: f64,
    passed: bool,
}

fn refinement(
    observable: Observable,
    deltas: [f64; 2],
    fine: f64,
    cfg: Config,
    args: &Options,
) -> Result<Refinement> {
    let [a, b] = deltas;
    let absolute_change = b.abs();
    let tolerance = args.atol + args.rtol * fine.abs();
    ensure!(tolerance.is_finite(), "tolerance overflow");
    let mut order = None;
    let mut estimated_fine_error = None;
    let floor = 64. * f64::EPSILON * fine.abs().max(a.abs()).max(b.abs());
    let status = if cfg.decays || cfg.reactions || cfg.elastic || cfg.detector || cfg.gm > 0. {
        "events_or_substeps"
    } else if a.abs().min(b.abs()) <= floor {
        "unresolved"
    } else if a.signum() != b.signum() {
        "oscillating"
    } else if a.abs() <= b.abs() {
        "not_shrinking"
    } else {
        let p = a.abs().log2() - b.abs().log2();
        order = Some(p);
        if (p - 2.).abs() <= 0.25 {
            estimated_fine_error = Some(absolute_change / 3.);
            "consistent_with_second_order"
        } else {
            "other_order"
        }
    };
    Ok(Refinement {
        observable,
        status,
        order,
        estimated_fine_error,
        absolute_change,
        tolerance,
        passed: absolute_change <= tolerance,
    })
}

#[derive(Serialize)]
struct Report {
    version: u32,
    preset: Preset,
    config: Config,
    target_time: f64,
    effective_cutoff: f64,
    seeds: Vec<u64>,
    observables: Vec<Observable>,
    units: Vec<&'static str>,
    levels: [Ensemble; 3],
    medium_minus_coarse: Summary,
    fine_minus_medium: Summary,
    atol: f64,
    rtol: f64,
    refinement: Vec<Refinement>,
    passed: bool,
    sweeps: Vec<Variation>,
    limits: [&'static str; 3],
}

fn study(mut args: Options) -> Result<Report> {
    ensure!(
        args.atol.is_finite() && args.rtol.is_finite() && args.atol >= 0. && args.rtol >= 0.,
        "tolerances must be finite and nonnegative"
    );
    ensure!(
        !args.observables.is_empty()
            && args.observables.iter().collect::<HashSet<_>>().len() == args.observables.len(),
        "expected distinct observables"
    );
    let (initial, steps, seed) = crate::experiment::load(&args.experiment)?;
    let config = initial.cfg;
    #[derive(Deserialize)]
    struct Names {
        demo: Option<String>,
        preset: Option<String>,
    }
    let names: Names =
        serde_json::from_reader(io::BufReader::new(fs::File::open(&args.experiment)?))?;
    let preset = Preset {
        demo: names.demo,
        preset: names.preset,
        particles: Some(initial.len()),
        seed,
    };
    let source = if let Some(name) = preset.demo.as_ref().or(preset.preset.as_ref()) {
        Initial::Preset(
            Demo::from_str(name, false).map_err(anyhow::Error::msg)?,
            preset.particles,
        )
    } else {
        Initial::Explicit(&initial)
    };
    if args.seeds.is_empty() {
        args.seeds.push(preset.seed);
    }
    ensure!(
        args.seeds.iter().collect::<HashSet<_>>().len() == args.seeds.len(),
        "seeds must be distinct"
    );
    let target_time = config.dt * steps as f64;
    ensure!(
        target_time.is_finite() && config.dt / 4. > 0.,
        "invalid refinement time"
    );
    let medium_steps = steps
        .checked_mul(2)
        .context("medium refinement step count overflow")?;
    let fine_steps = steps
        .checked_mul(4)
        .context("fine refinement step count overflow")?;
    let settings = variations(config, &args.sweep)?;
    let levels = [
        ensemble(&source, config, steps, &args)?,
        ensemble(
            &source,
            Config {
                dt: config.dt / 2.,
                ..config
            },
            medium_steps,
            &args,
        )?,
        ensemble(
            &source,
            Config {
                dt: config.dt / 4.,
                ..config
            },
            fine_steps,
            &args,
        )?,
    ];
    let [coarse, medium, fine] = &levels;
    let medium_minus_coarse = shift(medium, coarse)?;
    let fine_minus_medium = shift(fine, medium)?;
    let mut checks = vec![];
    for (i, &o) in args.observables.iter().enumerate() {
        checks.push(refinement(
            o,
            [medium_minus_coarse.mean[i], fine_minus_medium.mean[i]],
            fine.summary.mean[i],
            config,
            &args,
        )?);
    }
    let mut sweeps = vec![];
    for (field, value, cfg) in settings {
        let varied = ensemble(
            &source,
            Config {
                dt: cfg.dt / 4.,
                ..cfg
            },
            fine_steps,
            &args,
        )
        .with_context(|| format!("sweep {field}={value}"))?;
        sweeps.push(Variation {
            field: field.into(),
            value,
            effective_cutoff: cfg.radius(),
            paired_shift: shift(&varied, fine)?,
            ensemble: varied,
            central_slope: None,
        });
    }
    // A symmetric pair around the baseline defines a central derivative.
    // Form it seed-by-seed before computing covariance across the paired slopes.
    for i in 0..sweeps.len() {
        let base_value = config_value(config, &sweeps[i].field);
        let opposite = 2. * base_value - sweeps[i].value;
        if let Some(j) = (0..sweeps.len()).find(|&j| {
            j != i
                && sweeps[j].field == sweeps[i].field
                && (sweeps[j].value - opposite).abs() <= 16. * f64::EPSILON * opposite.abs().max(1.)
        }) && sweeps[i].value > base_value
        {
            let denominator = sweeps[i].value - sweeps[j].value;
            let rows: Vec<_> = sweeps[i]
                .ensemble
                .endpoints
                .iter()
                .zip(&sweeps[j].ensemble.endpoints)
                .map(|(plus, minus)| {
                    plus.iter()
                        .zip(minus)
                        .map(|(a, b)| (a - b) / denominator)
                        .collect()
                })
                .collect();
            sweeps[i].central_slope = Some(summarize(&rows)?);
        }
    }
    Ok(Report {
        version: 1,
        preset,
        config,
        target_time,
        effective_cutoff: config.radius(),
        seeds: args.seeds,
        units: args.observables.iter().map(|o| o.unit()).collect(),
        observables: args.observables,
        levels,
        medium_minus_coarse,
        fine_minus_medium,
        atol: args.atol,
        rtol: args.rtol,
        passed: checks.iter().all(|c| c.passed),
        refinement: checks,
        sweeps,
        limits: [
            "Marginal Student intervals assume independent seeds. Small samples, rare counts and zero observed spread can mislead.",
            "Refinement gates compare endpoint means. Substeps, wall crossings and changing random draws can mask integration error.",
            "Sweeps measure sensitivity in reduced units. The sandbox has no calibrated event rates or input probability model.",
        ],
    })
}

pub fn run(mut args: Options) -> Result<()> {
    let output = args.output.take();
    let strict = args.strict;
    let report = study(args)?;
    let mut writer: Box<dyn Write> = if let Some(path) = output {
        Box::new(io::BufWriter::new(
            fs::File::create_new(&path).with_context(|| format!("creating {}", path.display()))?,
        ))
    } else {
        Box::new(io::stdout().lock())
    };
    serde_json::to_writer_pretty(&mut writer, &report)?;
    writeln!(writer)?;
    writer.flush()?;
    ensure!(
        !strict || report.passed,
        "timestep refinement tolerance failed"
    );
    Ok(())
}
