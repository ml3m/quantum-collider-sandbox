use super::*;
use clap::Parser;

#[derive(Parser)]
struct Cli {
    #[command(flatten)]
    options: Options,
}

fn rotation() -> Options {
    Cli::parse_from([
        "uncertainty",
        "--experiment",
        "examples/uncertainty/rotation.json",
        "--observables",
        "px,kinetic",
    ])
    .options
}

#[test]
fn boris_rotation_resolves_phase_error_at_fixed_time() -> Result<()> {
    let report = study(rotation())?;
    assert_eq!(report.seeds, [42]);
    for (level, n) in report.levels.iter().zip([10, 20, 40]) {
        assert_eq!(level.steps, n);
        assert_eq!(level.dt * n as f64, 1.);
        assert!(level.summary.sampling.is_none());
        let phase = 2. * n as f64 * (0.5 / n as f64).atan();
        assert!((level.summary.mean[0] - 3. * phase.cos()).abs() < 1e-12);
        assert!((level.summary.mean[1] - 4.5).abs() < 1e-12);
    }
    let phase = &report.refinement[0];
    assert!((phase.order.unwrap() - 2.).abs() < 0.01);
    let exact_error = report.levels[2].summary.mean[0] - 3. * 1_f64.cos();
    assert!((phase.estimated_fine_error.unwrap() / exact_error - 1.).abs() < 0.001);
    assert_eq!(report.refinement[1].status, "unresolved");
    assert!(report.passed);
    let mut tight = rotation();
    tight.rtol = 0.;
    let report = study(tight)?;
    assert!(!report.passed);
    assert!(!report.refinement[0].passed);
    assert!(report.refinement[1].passed);
    Ok(())
}

#[test]
fn drag_sweep_matches_exponential_kinetic_energy_loss() -> Result<()> {
    let mut args = rotation();
    args.sweep.push("drag=0.25,0.5".into());
    let report = study(args)?;
    assert_eq!(report.sweeps.len(), 2);
    for v in report.sweeps {
        let kinetic = 4.5 * (-2. * v.value).exp();
        assert!((v.ensemble.summary.mean[1] - kinetic).abs() < 1e-12);
        assert!((v.paired_shift.mean[1] - (kinetic - 4.5)).abs() < 1e-12);
    }
    Ok(())
}

#[test]
fn seed_ensemble_rebuilds_initial_conditions_and_pairs_variations() -> Result<()> {
    let args = Cli::parse_from([
        "uncertainty",
        "--experiment",
        "examples/uncertainty/ensemble.json",
        "--seeds",
        "8,3,5",
        "--sweep",
        "cutoff=3",
        "--sweep",
        "soft=0.25,0.2,0.3",
    ])
    .options;
    let report = study(args)?;
    assert_eq!(report.seeds, [8, 3, 5]);
    let fine = &report.levels[2];
    assert_ne!(fine.endpoints[0][0], fine.endpoints[1][0]);
    assert_eq!(report.sweeps[1].ensemble.endpoints, fine.endpoints);
    assert_eq!(report.sweeps[0].effective_cutoff, 2.);
    assert!(report.sweeps[3].central_slope.is_some());
    let json = serde_json::to_value(&report)?;
    let shift = &json["sweeps"][1]["paired_shift"];
    assert_eq!(shift["n"], 3);
    assert_eq!(shift["sampling"]["sample_covariance"][0][0], 0.);
    assert_eq!(shift["sampling"]["ci95"][0], serde_json::json!([0., 0.]));
    Ok(())
}

#[test]
fn rejects_duplicate_seeds_nonfinite_tolerances_and_invalid_sweeps() {
    let mut args = rotation();
    args.seeds = vec![1, 1];
    assert!(study(args).is_err());
    let mut args = rotation();
    args.rtol = f64::NAN;
    assert!(study(args).is_err());
    for sweep in [
        "dt=1",
        "drag=-1",
        "soft=0",
        "half=1",
        "cutoff=inf",
        "gm=0,0",
    ] {
        let mut args = rotation();
        args.sweep.push(sweep.into());
        assert!(study(args).is_err(), "accepted {sweep}");
    }
}
