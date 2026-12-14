use anyhow::{Result, ensure};
use clap::{Parser, ValueEnum};
use collider::{
    demo::Demo,
    events,
    sim::{Stats, World, plasma},
};
use std::{fs::File, io::Write, path::PathBuf, time::Instant};
mod experiment;

#[cfg(feature = "desktop")]
mod ui;
#[cfg(feature = "desktop")]
mod view;

#[derive(Parser)]
#[command(about = "Quantum Collider Sandbox • reduced-unit particle dynamics")]
struct Args {
    #[arg(long, value_enum)]
    demo: Option<Demo>,
    /// Without a preset this selects a fixed-density plasma.
    #[arg(long)]
    particles: Option<usize>,
    #[arg(long, default_value_t = 42)]
    seed: u64,
    /// Run without a window for this many integration steps.
    #[arg(long)]
    steps: Option<usize>,
    /// Benchmark plasma (10k, 50k, 100k or --particles N).
    #[arg(long,conflicts_with_all=["data","demo","export","log_physics","verify"])]
    bench: bool,
    /// Check every preset for finite states, bounds and speed.
    #[arg(long,conflicts_with_all=["demo","data","particles","export","log_physics"])]
    verify: bool,
    #[arg(long, conflicts_with = "demo")]
    data: Option<PathBuf>,
    #[arg(long, default_value_t = 1.)]
    scale: f64,
    #[arg(long)]
    export: Option<PathBuf>,
    /// Run a versioned JSON experiment.
    #[arg(long,conflicts_with_all=["demo","particles","data","steps","seed","verify","bench"])]
    experiment: Option<PathBuf>,
    /// Export quantitative number density and cell moments as CSV.
    #[arg(long,conflicts_with_all=["verify","bench"])]
    density: Option<PathBuf>,
    #[arg(long,default_value_t=32,value_parser=clap::value_parser!(u32).range(1..=1024))]
    bins: u32,
    #[cfg(feature = "desktop")]
    #[arg(long)]
    clean: bool,
    #[cfg(feature = "desktop")]
    #[arg(long)]
    ortho: bool,
    #[arg(long)]
    log_physics: bool,
    #[cfg(feature = "desktop")]
    #[arg(long)]
    voxels: bool,
    /// Save an app frame to PNG and exit. Use --steps to pre-roll.
    #[cfg(feature = "desktop")]
    #[arg(long,conflicts_with_all=["bench","verify","export","experiment","density","log_physics"])]
    screenshot: Option<PathBuf>,
}

impl Args {
    fn initial(&self) -> Result<World> {
        if let Some(path) = &self.data {
            return events::load(
                path,
                self.particles.unwrap_or(usize::MAX),
                self.scale,
                self.seed,
            );
        }
        let demo = self.demo.unwrap_or(if self.particles.is_some() {
            Demo::Plasma
        } else {
            Demo::Default
        });
        Ok(demo.build(self.seed, self.particles))
    }
}
fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
fn sample(w: &mut World, log: &mut Option<File>) -> Result<Stats> {
    let s = w.try_stats()?;
    ensure!(
        s.energy().is_finite() && s.momentum.is_finite(),
        "non-finite state at step {}",
        w.steps
    );
    if let Some(f) = log {
        writeln!(
            f,
            "{}",
            serde_json::json!({"step":w.steps,"stats":s,"events":w.events,"config":w.cfg})
        )?;
    }
    Ok(s)
}
fn benchmark(n: usize, steps: usize, seed: u64) -> Result<()> {
    ensure!(steps > 0, "positive --steps required");
    let mut w = plasma(n, seed);
    for _ in 0..20 {
        w.try_step()?
    }
    let a = w.try_stats()?;
    let mut times = Vec::with_capacity(steps);
    for _ in 0..steps {
        let start = Instant::now();
        w.try_step()?;
        times.push(start.elapsed().as_secs_f64() * 1000.);
    }
    let b = w.try_stats()?;
    times.sort_unstable_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / steps as f64;
    let drift = (b.energy() - a.energy()).abs() / a.energy().abs();
    let dp = b.momentum.distance(a.momentum);
    println!(
        "{n},{},{mean:.3},{:.3},{:.3},{:.2},{},{},{drift:.3e},{dp:.3e}",
        steps,
        times[steps / 2],
        times[(steps * 95).div_ceil(100) - 1],
        1000. / mean,
        b.pairs,
        b.rebuilds - a.rebuilds
    );
    ensure!(
        drift.is_finite() && dp.is_finite() && w.len() == n,
        "invalid benchmark state"
    );
    Ok(())
}
fn verify(steps: usize, seed: u64) -> Result<()> {
    for &demo in Demo::value_variants() {
        let mut w = demo.build(seed, None);
        let start = w.try_stats()?;
        let mut vmax: f64 = 0.;
        let mut max_de: f64 = 0.;
        for _ in 0..steps {
            w.try_step()?;
            let s = sample(&mut w, &mut None)?;
            ensure!(
                w.x.iter()
                    .all(|x| x.is_finite() && x.abs().max_element() <= w.cfg.half)
                    && (!w.cfg.relativistic || s.max_speed <= collider::sim::C + 1e-9),
                "{demo:?} out of bounds at step {}",
                w.steps
            );
            vmax = vmax.max(s.max_speed);
            max_de = max_de.max((s.energy() - start.energy()).abs());
        }
        println!(
            "{demo:?} steps={steps} N={}->{} vmax={vmax:.6} max|Δ(K+U)|={max_de:.3e} {:?}",
            start.count,
            w.len(),
            w.events
        );
    }
    Ok(())
}
fn main() -> Result<()> {
    let args = Args::parse();
    ensure!(args.particles != Some(0), "--particles must be positive");
    ensure!(
        args.particles.is_none_or(|n| n <= 2_000_000),
        "particle limit is 2000000"
    );
    if args.bench {
        println!(
            "threads={} seed={} warmup=20",
            rayon::current_num_threads(),
            args.seed
        );
        println!(
            "particles,steps,mean_ms,median_ms,p95_ms,steps_s,pairs_end,rebuilds,rel_energy_change,abs_delta_p"
        );
        for n in args
            .particles
            .map_or_else(|| vec![10_000, 50_000, 100_000], |n| vec![n])
        {
            benchmark(n, args.steps.unwrap_or(300), args.seed)?
        }
        return Ok(());
    }
    if args.verify {
        return verify(args.steps.unwrap_or(1000), args.seed);
    }
    let (mut w, steps) = if let Some(path) = &args.experiment {
        let (w, n) = experiment::load(path)?;
        (w, Some(n))
    } else {
        (args.initial()?, args.steps)
    };
    ensure!(
        steps.is_some() || (args.export.is_none() && args.density.is_none()),
        "export requires --steps or --experiment"
    );
    let mut log = if args.log_physics {
        std::fs::create_dir_all("data/logs")?;
        let path = format!("data/logs/physics_{}.jsonl", stamp());
        println!("Logging to {path}");
        Some(File::create_new(path)?)
    } else {
        None
    };
    #[cfg(feature = "desktop")]
    if args.screenshot.is_some() {
        return ui::run(args, w, log);
    }
    if let Some(steps) = steps {
        let mut series = Vec::new();
        let start = sample(&mut w, &mut log)?;
        if args.export.is_some() {
            series.push(start.row());
        }
        for i in 1..=steps {
            w.try_step()?;
            if i % 10 == 0 || i == steps {
                let s = sample(&mut w, &mut log)?;
                if args.export.is_some() {
                    series.push(s.row());
                }
            }
        }
        println!(
            "{}",
            serde_json::json!({"step":w.steps,"stats":w.try_stats()?,"events":w.events})
        );
        if let Some(path) = &args.export {
            events::save(path, &w, &series)?;
        }
        if let Some(path) = &args.density {
            collider::density::save(path, &w, args.bins)?;
        }
        return Ok(());
    }
    #[cfg(feature = "desktop")]
    return ui::run(args, w, log);
    #[cfg(not(feature = "desktop"))]
    anyhow::bail!("use --steps N or enable the desktop feature")
}
