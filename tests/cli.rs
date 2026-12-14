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
