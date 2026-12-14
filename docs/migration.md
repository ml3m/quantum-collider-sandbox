# Moving from Python to Rust

The original Python/Taichi application, scripts and Sphinx guides are available
at [commit `ff03519`](https://github.com/ml3m/quantum-collider-sandbox/tree/ff03519).
Run the Cargo commands below from the repository root.

| Python workflow | Rust command |
| --- | --- |
| `make install` | `cargo build --release` |
| `make run` or `python -m quantum_collider_sandbox` | `cargo run --release` |
| `quantum-collider --preset lhc_pp` | `cargo run --release -- --demo lhc` |
| Run a simulation from a script | `cargo run --release --no-default-features -- --demo gas --steps 100` |
| `python scrips/benchmark.py` | `cargo run --release -- --bench` |
| `make test` | `cargo test` |
| `make format` or `make format-check` | `cargo fmt` or `cargo fmt --check` |
| `make lint` | `cargo clippy --all-targets` |
| `make docs` | Read the guides in `docs/` or run `cargo doc --no-deps --open` for the API. |

The headless example skips the desktop and HDF5 dependencies. Use
`cargo run --release -- --help` for demo names and export options.
The simulation now runs on the CPU. The [integrator and preset changes](../DECISIONS.md)
mean that trajectories can differ even with the same seed.
