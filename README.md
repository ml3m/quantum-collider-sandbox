# Quantum Collider Sandbox

Explore reduced-unit particle dynamics in Rust. Run seeded experiments with a CPU solver, inspect trajectories with wgpu, and export particle states and voxel measurements. The equations support numerical experiments in classical and relativistic mechanics. Collider presets illustrate selected processes. They have no calibrated event rates or detector response.

![Virial cluster with sampled trajectories, cropped from a desktop capture](assets/cluster.jpg)

## Build and run

Use current stable Rust and Cargo. On Ubuntu install `pkg-config libhdf5-dev libwayland-dev libxkbcommon-dev libx11-dev`. The desktop needs a display and a working wgpu graphics driver. The tested desktop was Linux with Vulkan on an AMD Radeon RX 6700S. No Python runtime is required.

```sh
cargo build --release --locked
target/release/collider --demo cluster
target/release/collider --particles 100000 --voxels
target/release/collider --demo cluster --steps 2600 --clean --screenshot cluster.png
target/release/collider --help
```

For desktop without HDF5, use `cargo run --release --no-default-features --features desktop`. For compute-only hosts without graphics or HDF5 libraries, run the following.

```sh
cargo run --release --locked --no-default-features -- --demo gas --steps 2000
cargo run --release --locked --no-default-features -- --experiment examples/plasma.json --export event.csv --density cells.csv --bins 16
```

Choose fresh filenames. `--steps` runs headlessly unless capturing a PNG. `--log-physics` writes JSONL under `data/logs/`. `--data` imports a CSV or HDF5 event. HDF5 exports also preserve configuration, time and step. Loading starts fresh counters, RNG and particle IDs. Use the same build, seed and experiment manifest to reproduce a run from the beginning.

## Workspace

![Dockable physics and measurement tabs](assets/workspace.jpg)

Drag tabs to regroup them. **Layout** restores the dock. **Physics** edits the model. **Source** adds particles or builds a fixed-density plasma. **Rendering** controls camera, filtering and slices. **Measurements** plots energy against simulation time. **Inspector** selects and holds particles by stable ID. Holding leaves stored momentum intact. Parameter edits, injection and holding can change conservation diagnostics.

| Keys | Action |
|---|---|
| Space, R, H, Esc | Pause, reset, hide/restore workspace, exit |
| 1–5 | Default, Rutherford, cyclotron, gas, central mass |
| 6–9, 0 | Two beams, LHC illustration, annihilation, playground, virial cluster |
| Tab, P, E | Next particle, pin, export to `data/exports/` |
| G, C, B | Toggle beam, inject proton pair of opposite charges, toggle central attraction |
| T, F, Y | Trails, flashes, photons |
| Drag, scroll | Orbit, zoom |

Small scenes use perspective by default. Cinematic mode exaggerates radii and uses procedural background stars, directional lighting and fading paths. `--ortho` restores an orthographic box view. Display sizes are illustrative in both views. Trails sample display frames, capped at 180 segments for 4,096 tracks, and start disabled for larger systems. The step count per frame controls playback speed. Motion in a screen recording is not a calibrated clock.

![100,000 particles as a 32 cubed occupancy grid](assets/plasma.png)

Voxels show log particle counts in occupied cells. Colors scale with the full visible population's peak count or 8, whichever is larger. The Z cut hides upper layers. `--density cells.csv --bins 32` exports **all** occupied bins in the box, independent of display filters, including indices, centers, count, number density, charge, rest mass and momentum sum. Voxelization measures the state and has no feedback into the equations.

## What is modeled

The solver stores f64 positions and mechanical momenta in separate arrays. It uses symmetric kicks and drifts, Boris rotation in uniform magnetic fields, softened Coulomb and gravitational forces with a smooth finite cutoff, and an optional Gaussian attraction. `c = 30` in reduced units. The central mass uses a softened Newtonian potential and an absorbing sphere. Contacts use catalog radii and subdivide steps to limit travel. The detector counts particles leaving the box. The 40-species catalog and selected stochastic reactions have local kinematic checks. None of the presets simulates an operational accelerator, QCD showers or detector materials.

The plasma workload has unit number density, alternating proton and antiproton species, periodic boundaries, `dt = 0.002`, Coulomb coefficient 0.25, softening 0.25 and cutoff 1.5. It has continuous pair interactions with discrete collisions, reactions and decays disabled. The box grows with N. `--particles N` alone selects this workload. Overriding counts on other presets changes density instead.

## Reproduce verification

```sh
cargo test --release --locked
cargo test --release --locked --no-default-features
cargo clippy --release --all-targets --all-features --locked -- -D warnings
cargo fmt --all -- --check
RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --all-features --locked
cargo build --release --locked
target/release/collider --verify --steps 2000 --seed 42
RAYON_NUM_THREADS=16 target/release/collider --bench --steps 500 --seed 42
```

Measured on a Ryzen 9 6900HS, 8 cores / 16 threads, Linux x86-64, rustc 1.100.1, release profile. One run after 20 warmup steps per size. Times cover full physics steps including list rebuilds. Initialization, visualization, logging and diagnostic reductions are excluded. Steps/s uses the mean. Relative energy change is the absolute endpoint change in K + U divided by its initial magnitude after warmup.

| N | Mean ms | Median ms | p95 ms | Steps/s | Final pairs | Rebuilds | Relative energy change | Momentum change norm |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10,000 | 0.687 | 0.618 | 0.879 | 1454.71 | 70,712 | 11 | 6.012e-7 | 2.390e-13 |
| 50,000 | 2.979 | 2.709 | 3.500 | 335.67 | 352,161 | 11 | 6.038e-7 | 3.388e-12 |
| 100,000 | 6.287 | 5.713 | 6.979 | 159.07 | 706,262 | 12 | 5.899e-7 | 1.410e-12 |

Local tests passed with 56 checks in the default build and 48 headless. All 12 presets remained finite and in bounds for 2,000 steps. The maximum absolute K + U excursions were 7.816e-14 for cyclotron, 1.011e-3 for cluster and 4.217e-3 for 10k plasma. `--verify` checks bounds and finite state, and reports energy excursions without imposing a universal tolerance. The central mass captured one particle. Five electron–positron pairs annihilated. Rest-energy conversion, losses and drag change K + U. For quantitative work repeat with finer dt and check the target observable.

The uniform grid builds directed Verlet lists for Rayon blocks of 512 particles. A 25% skin amortizes rebuilds until any particle moves half the skin. At bounded density and fixed range this keeps expected work near linear. Dense systems can still be quadratic. A conservative upper bound of 256 million candidate visits rejects expensive grids before allocating lists. Reset after an interrupted step. For higher counts, profile rebuild spikes and memory bandwidth, test spatial sorting and GPU tiled evaluation against the direct-sum oracle. Long-range work would require a separately validated method such as particle mesh.

## Guides

[Physics](docs/physics.md) · [Reactions](docs/reactions.md) · [Numerical lab](docs/guide.md) · [Manifest](docs/experiments.md) · [Event I/O](docs/events.md) · [Migration](docs/migration.md) · [Decisions](DECISIONS.md) · [Laboratory roadmap](docs/roadmap.md)

MIT license. See [LICENSE](LICENSE).
