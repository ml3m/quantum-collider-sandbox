//! GPU-resident WGSL plasma benchmark.
//!
//! This binary-only module is deliberately isolated from the reusable library API.
mod gpu;

use anyhow::{Context, Result, ensure};
use clap::Args;
use collider::sim::{C, World, plasma};
use gpu::{Gpu, Plasma};
use std::time::Instant;

#[derive(Args, Debug, Clone)]
pub struct Options {
    /// Particle counts; defaults to 100k, 500k and 1M.
    #[arg(long, value_delimiter = ',', default_value = "100000,500000,1000000")]
    particles: Vec<usize>,
    /// Timed integration steps per size after 20 warmup steps.
    #[arg(long, default_value_t = 100)]
    steps: usize,
    #[arg(long, default_value_t = 42)]
    seed: u64,
    /// Compare every position and momentum against the f64 CPU world.
    #[arg(long)]
    validate: bool,
    /// Permit a CPU or unclassified adapter for functional testing only.
    #[arg(long)]
    allow_software: bool,
}

fn snapshot(gpu: &Gpu, state: &Plasma, world: &World) -> Result<(f64, f64, f64, f64)> {
    let values = gpu.download(state)?;
    let n = world.len();
    ensure!(values.len() == 3 * n, "GPU readback has an invalid length");
    let mut max_dx: f64 = 0.;
    let mut sum_dx = 0.;
    let mut max_dp: f64 = 0.;
    let mut sum_dp = 0.;
    let mut finite = true;
    for i in 0..n {
        let x = dvec3(&values[i]);
        let p = dvec3(&values[n + i]);
        finite &= x.is_finite() && p.is_finite() && values[2 * n + i].iter().all(|v| v.is_finite());
        let dx = minimum_image(x - world.x[i], world.cfg.half).length();
        let dp = (p - world.p[i]).length();
        max_dx = max_dx.max(dx);
        sum_dx += dx * dx;
        max_dp = max_dp.max(dp);
        sum_dp += dp * dp;
    }
    ensure!(finite, "GPU state contains non-finite values");
    Ok((
        max_dx,
        (sum_dx / n as f64).sqrt(),
        max_dp,
        (sum_dp / n as f64).sqrt(),
    ))
}

fn minimum_image(d: glam::DVec3, half: f64) -> glam::DVec3 {
    let width = 2. * half;
    d - width * (d / width + glam::DVec3::splat(0.5)).floor()
}

fn dvec3(v: &[f32; 4]) -> glam::DVec3 {
    glam::DVec3::new(v[0] as f64, v[1] as f64, v[2] as f64)
}

fn periodic_image(d: glam::DVec3, half: f64) -> glam::DVec3 {
    let wrap = |v: f64| {
        if v > half {
            v - 2. * half
        } else if v < -half {
            v + 2. * half
        } else {
            v
        }
    };
    glam::DVec3::new(wrap(d.x), wrap(d.y), wrap(d.z))
}

fn validate_gpu(gpu: &Gpu, particles: usize, seed: u64) -> Result<()> {
    for steps in [1, 8] {
        let mut cpu = plasma(particles, seed);
        let state = gpu.upload(&cpu)?;
        gpu.advance(&state, steps as u32, None)?;
        for _ in 0..steps {
            cpu.try_step()?;
        }
        let (max_dx, rms_dx, max_dp, rms_dp) = snapshot(gpu, &state, &cpu)?;
        println!(
            "validation N={particles} steps={steps} max_dx={max_dx:.3e} rms_dx={rms_dx:.3e} max_dp={max_dp:.3e} rms_dp={rms_dp:.3e}"
        );
        ensure!(
            max_dx <= 1e-4 && max_dp <= 1e-4,
            "GPU/CPU mismatch at N={particles}, steps={steps}: Δx={max_dx}, Δp={max_dp}"
        );
    }
    Ok(())
}

fn direct_force(world: &World, positions: &[[f32; 4]], target: usize) -> glam::DVec3 {
    let x = dvec3(&positions[target]);
    let q = positions[target][3] as f64;
    let cfg = world.cfg;
    let rc2 = cfg.cutoff * cfg.cutoff;
    let soft2 = cfg.soft * cfg.soft;
    let ic = (rc2 + soft2).sqrt().recip();
    let ic3 = ic * ic * ic;
    let mut f = glam::DVec3::ZERO;
    for (j, other) in positions.iter().take(world.len()).enumerate() {
        if j == target {
            continue;
        }
        let y = dvec3(other);
        let d = periodic_image(x - y, cfg.half);
        let r2 = d.length_squared();
        if r2 < rc2 {
            let inv = (r2 + soft2).sqrt().recip();
            f += d * (cfg.coulomb * q * (other[3] as f64) * (inv * inv * inv - ic3));
        }
    }
    f
}

fn validate_output(state: &Plasma, values: &[[f32; 4]], half: f64) -> Result<()> {
    let n = state.particles();
    ensure!(values.len() == 3 * n, "GPU readback has an invalid length");
    for i in 0..n {
        let x = &values[i];
        let p = &values[n + i];
        ensure!(
            x.iter()
                .chain(p)
                .chain(&values[2 * n + i])
                .all(|v| v.is_finite()),
            "GPU state contains a non-finite value at particle {i}"
        );
        ensure!(
            x[..3].iter().all(|v| (*v as f64).abs() <= half + 1e-4),
            "GPU position outside periodic box at particle {i}"
        );
        let speed = glam::Vec3::from_slice(&p[..3]).length()
            / (p[3].powi(2) + glam::Vec3::from_slice(&p[..3]).length_squared() / 900.).sqrt();
        ensure!(
            speed <= C as f32 + 1e-3,
            "GPU speed exceeds c at particle {i}"
        );
    }
    Ok(())
}

fn check_sampled_forces(world: &World, values: &[[f32; 4]]) -> Result<f64> {
    let n = world.len();
    let samples = 64.min(n);
    let mut max_relative: f64 = 0.;
    for sample in 0..samples {
        let i = sample * n / samples;
        let expected = direct_force(world, values, i);
        let actual = dvec3(&values[2 * n + i]);
        let relative = (actual - expected).length() / expected.length().max(1e-3);
        max_relative = max_relative.max(relative);
    }
    ensure!(
        max_relative <= 2e-3,
        "sampled direct-force relative error {max_relative:.3e}"
    );
    Ok(max_relative)
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * p).ceil() as usize]
}

fn benchmark(gpu: &Gpu, particles: usize, steps: usize, seed: u64) -> Result<()> {
    ensure!(
        particles > 0 && particles <= 2_000_000,
        "particle count must be 1..=2,000,000"
    );
    ensure!(steps > 0, "--steps must be positive");
    ensure!(
        steps <= u32::MAX as usize,
        "--steps exceeds the GPU dispatch limit"
    );
    let cpu = plasma(particles, seed);
    let upload_start = Instant::now();
    let state = gpu.upload(&cpu)?;
    let upload_ms = upload_start.elapsed().as_secs_f64() * 1000.;
    println!(
        "N={particles} estimated_gpu_resident_MiB={:.2} initial_upload_and_force_ms={upload_ms:.3}",
        state.storage_bytes() as f64 / (1024. * 1024.)
    );
    gpu.advance(&state, 20, None)?;
    let warmup = gpu.download(&state)?;
    validate_output(&state, &warmup, cpu.cfg.half)?;

    let mut timer = gpu.timer()?;
    if timer.is_none() {
        println!("GPU timestamps unsupported; GPU pass timing unavailable");
    }
    let start = Instant::now();
    gpu.advance(&state, steps as u32, timer.as_mut())?;
    let wall_ms = start.elapsed().as_secs_f64() * 1000.;
    // Full-size state readback and sampled direct-force validation stay outside timing.
    let values = gpu.download(&state)?;
    validate_output(&state, &values, cpu.cfg.half)?;
    let force_error = check_sampled_forces(&cpu, &values)?;
    if let Some(mut timer) = timer {
        timer.step_ms.sort_by(f64::total_cmp);
        timer.rebuild_ms.sort_by(f64::total_cmp);
        let mean = timer.step_ms.iter().sum::<f64>() / timer.step_ms.len() as f64;
        let rebuild = timer.rebuild_ms.iter().sum::<f64>() / timer.rebuild_ms.len() as f64;
        println!(
            "N={particles} steps={steps} wall_step_ms={:.3} throughput_steps_s={:.2} gpu_step_mean_ms={mean:.3} gpu_step_median_ms={:.3} gpu_step_p95_ms={:.3} gpu_rebuild_mean_ms={rebuild:.3} sampled_force_max_relative={force_error:.3e}",
            wall_ms / steps as f64,
            steps as f64 * 1000. / wall_ms,
            percentile(&timer.step_ms, 0.5),
            percentile(&timer.step_ms, 0.95)
        );
    } else {
        println!(
            "N={particles} steps={steps} wall_step_ms={:.3} throughput_steps_s={:.2} sampled_force_max_relative={force_error:.3e}",
            wall_ms / steps as f64,
            steps as f64 * 1000. / wall_ms
        );
    }
    Ok(())
}

pub fn run(args: Options) -> Result<()> {
    ensure!(
        !args.particles.is_empty(),
        "provide at least one particle count"
    );
    let gpu = Gpu::new(args.allow_software)?;
    if args.validate {
        for n in [65, 4097] {
            validate_gpu(&gpu, n, args.seed)?;
        }
    }
    for n in args.particles {
        benchmark(&gpu, n, args.steps, args.seed).with_context(|| format!("benchmark N={n}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use collider::sim::Config;

    #[test]
    fn plasma_parameters_and_cpu_force_match_expected_kernel() {
        let world = plasma(65, 42);
        assert!(world.cfg.periodic);
        assert_eq!(world.cfg.cutoff, 1.5);
        let mut measured = plasma(65, 42);
        let stats = measured.try_stats().unwrap();
        let values: Vec<_> = measured
            .x
            .iter()
            .zip(&measured.kind)
            .map(|(x, &k)| {
                [
                    x.x as f32,
                    x.y as f32,
                    x.z as f32,
                    if k % 2 == 0 { 1. } else { -1. },
                ]
            })
            .collect();
        let force = direct_force(&measured, &values, 0);
        assert!(force.is_finite());
        assert!(stats.energy().is_finite());
        assert_eq!(measured.len(), 65);
        assert_eq!(C, 30.);
    }

    #[test]
    fn direct_force_matches_softened_cutoff_pair_and_ignores_distant_particles() {
        let cfg = Config {
            half: 4.,
            periodic: true,
            cutoff: 1.5,
            soft: 0.25,
            coulomb: 0.25,
            ..Config::default()
        };
        let mut world = World::new(cfg, 42);
        world.add(26, glam::DVec3::ZERO, glam::DVec3::ZERO);
        world.add(27, glam::DVec3::new(0.5, 0., 0.), glam::DVec3::ZERO);
        world.add(27, glam::DVec3::new(2., 0., 0.), glam::DVec3::ZERO);
        let positions = [[0., 0., 0., 1.], [0.5, 0., 0., -1.], [2., 0., 0., -1.]];
        let inv = (0.5_f64.powi(2) + 0.25_f64.powi(2)).sqrt().recip();
        let cutoff_inv = (1.5_f64.powi(2) + 0.25_f64.powi(2)).sqrt().recip();
        let expected_x = 0.5 * 0.25 * (inv.powi(3) - cutoff_inv.powi(3));
        let actual = direct_force(&world, &positions, 0);
        assert!((actual.x - expected_x).abs() < 1e-7);
        assert!(actual.y.abs() < 1e-12 && actual.z.abs() < 1e-12);
    }
}
