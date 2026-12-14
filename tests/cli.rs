use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

struct RunDir(PathBuf);

impl RunDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("collider-cli-{}", rand::random::<u64>()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_collider"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn summary(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        serde_json::from_str(stdout.lines().last().unwrap()).unwrap()
    }

    fn rejects(&self, args: &[&str], message: &str) {
        let out = self.run(args);
        assert!(!out.status.success(), "{args:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(message),
            "{out:?}"
        );
    }
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stochastic_resume_preserves_every_checkpoint_byte() {
    let dir = RunDir::new();
    let start = [
        "--demo",
        "annihilation",
        "--steps",
        "119",
        "--checkpoint",
        "restart.qck",
    ];
    dir.summary(&start);
    let resumed = dir.summary(&[
        "--resume",
        "restart.qck",
        "--steps",
        "182",
        "--checkpoint",
        "restart.qck",
    ]);
    let whole = dir.summary(&[
        "--demo",
        "annihilation",
        "--steps",
        "301",
        "--checkpoint",
        "full.qck",
    ]);
    assert_eq!(whole["events"]["annihilations"], 5);
    assert_eq!(resumed, whole);
    assert_eq!(
        fs::read(dir.0.join("restart.qck")).unwrap(),
        fs::read(dir.0.join("full.qck")).unwrap()
    );
}

#[test]
fn scenario_snapshot_preserves_seed_and_accepts_refinement() {
    let dir = RunDir::new();
    fs::write(
        dir.0.join("input.qcs"),
        include_str!("../examples/two-particle.qcs"),
    )
    .unwrap();
    let run = dir.summary(&[
        "--scenario",
        "input.qcs",
        "--steps",
        "3",
        "--save-scenario",
        "state.qcs",
    ]);
    assert_eq!(run["step"], 3);
    let snapshot: Value =
        serde_json::from_slice(&fs::read(dir.0.join("state.qcs")).unwrap()).unwrap();
    assert_eq!(snapshot["seed"], 7);
    assert_eq!(snapshot["steps"], 3);
    assert_eq!(dir.summary(&["--scenario", "state.qcs"])["step"], 3);
    let study = dir.run(&["uncertainty", "--experiment", "state.qcs", "--seeds", "1,2"]);
    assert!(study.status.success(), "{study:?}");
    let report: Value = serde_json::from_slice(&study.stdout).unwrap();
    assert_eq!(report["levels"][2]["steps"], 12);
}

#[test]
fn detector_hits_reconstruct_the_expected_dimuon() {
    let dir = RunDir::new();
    for (name, data) in [
        (
            "config.json",
            include_str!("../examples/detector/curved.json"),
        ),
        ("steps.csv", include_str!("../examples/detector/curved.csv")),
        ("truth.csv", include_str!("../examples/detector/truth.csv")),
    ] {
        fs::write(dir.0.join(name), data).unwrap();
    }
    dir.summary(&[
        "detector",
        "--config",
        "config.json",
        "--steps",
        "steps.csv",
        "--output",
        "hits.csv",
    ]);
    let fit = dir.run(&[
        "reconstruction",
        "--hits",
        "hits.csv",
        "--bz",
        "2",
        "--truth",
        "truth.csv",
        "--display",
        "event.html",
    ]);
    assert!(fit.status.success(), "{fit:?}");
    let report: Value = serde_json::from_slice(&fit.stdout).unwrap();
    assert_eq!(report["truth"]["efficiency"]["successes"], 2);
    assert!(
        (report["pairs"][0]["invariant_mass_gev"].as_f64().unwrap() - 1.3572638383).abs() < 1e-9
    );
    let html = fs::read_to_string(dir.0.join("event.html")).unwrap();
    assert!(!html.contains("__TRACKS__"));
    assert!(html.contains("\"truth\":0.599584916"));
}

#[test]
fn csv_run_exports_advanced_particles_and_history() {
    let dir = RunDir::new();
    fs::write(dir.0.join("in.csv"), "px,py,pz,pdgId\n2,0,0,2212\n").unwrap();
    let result = dir.summary(&["--data", "in.csv", "--steps", "3", "--export", "out.csv"]);
    assert_eq!(result["step"], 3);
    assert_eq!(result["stats"]["count"], 1);

    let world = collider::events::load(&dir.0.join("out.csv"), usize::MAX, 1., 42).unwrap();
    assert_eq!(world.len(), 1);
    assert_eq!(world.p[0].x, 2.);
    assert!(world.x[0].x > 0.);
    let mut history = csv::Reader::from_path(dir.0.join("out.history.csv")).unwrap();
    let rows: Vec<[f64; 5]> = history.deserialize().map(Result::unwrap).collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0], 0.);
    assert_eq!(rows[1][0], result["stats"]["time"].as_f64().unwrap());
}

#[test]
fn seed_controls_repeatability() {
    let dir = RunDir::new();
    let run = |seed| dir.summary(&["--particles", "16", "--steps", "4", "--seed", seed]);
    let first = run("71");
    assert_eq!(first["stats"]["count"], 16);
    assert_eq!(first["stats"], run("71")["stats"]);
    assert_ne!(first["stats"], run("72")["stats"]);
}

#[test]
fn physics_log_includes_initial_periodic_and_final_samples() {
    let dir = RunDir::new();
    let result = dir.summary(&["--particles", "8", "--steps", "12", "--log-physics"]);
    let mut logs = fs::read_dir(dir.0.join("data/logs")).unwrap();
    let path = logs.next().unwrap().unwrap().path();
    assert!(logs.next().is_none());
    assert_eq!(path.extension().unwrap(), "jsonl");
    let samples: Vec<Value> = fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let steps: Vec<_> = samples
        .iter()
        .map(|s| s["step"].as_u64().unwrap())
        .collect();
    assert_eq!(steps, [0, 10, 12]);
    assert_eq!(samples[2]["stats"], result["stats"]);
}

#[test]
fn invalid_arguments_and_malformed_data_report_errors() {
    let dir = RunDir::new();
    dir.rejects(&["--export", "out.csv"], "--steps");
    dir.rejects(&["--steps", "1", "--particles", "0"], "--particles");
    fs::write(dir.0.join("bad.csv"), "px,py\n1,2\n").unwrap();
    dir.rejects(&["--data", "bad.csv", "--steps", "1"], "pz");
}

#[test]
fn export_preserves_existing_particles_or_history() {
    let dir = RunDir::new();
    let args = ["--particles", "4", "--steps", "1", "--export", "out.csv"];
    for name in ["out.csv", "out.history.csv"] {
        let existing = dir.0.join(name);
        fs::write(&existing, "keep").unwrap();
        dir.rejects(&args, name);
        assert_eq!(fs::read_to_string(&existing).unwrap(), "keep");
        fs::remove_file(existing).unwrap();
        assert!(!dir.0.join("out.csv").exists());
        assert!(!dir.0.join("out.history.csv").exists());
    }
}
