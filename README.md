# Quantum Collider Sandbox

Explore reduced-unit particle dynamics in Rust. Run seeded experiments with a CPU solver, inspect trajectories with wgpu, and export particle states and voxel measurements. The equations support numerical experiments in classical and relativistic mechanics. Collider presets illustrate selected processes. They have no calibrated event rates or detector response.

`main` contains the Rust application. The original Python/Taichi application is preserved on [`legacy-python`](https://github.com/ml3m/quantum-collider-sandbox/tree/legacy-python). See the [migration guide](docs/migration.md) for equivalent commands.

![Virial cluster with shaded particles and multicolored orbital trails against a dark background](assets/cluster.jpg)

*Virial cluster after 2,600 solver steps. Species colors and sampled trajectories reveal the motion. Particle sizes are exaggerated for visibility.*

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

## Laboratory workflows

Use `target/release/collider` as `bin` below. The [laboratory roadmap](docs/roadmap.md) lists the evidence and validation limits for each workflow.

```sh
bin=target/release/collider
out=$(mktemp -d)
"$bin" --scenario examples/gas.qcs --checkpoint "$out/run.qck"
"$bin" --resume "$out/run.qck" --steps 40 --save-scenario "$out/new.qcs"
"$bin" uncertainty --experiment "$out/new.qcs" --seeds 11,22,33 --output "$out/study.json"
"$bin" detector --config examples/detector/curved.json --steps examples/detector/curved.csv --output "$out/hits.csv"
"$bin" reconstruction --hits "$out/hits.csv" --bz 2 --truth examples/detector/truth.csv --display "$out/event.html" --output "$out/tracks.json"
```

An editable [`.qcs` scenario](docs/experiments.md) specifies initial conditions, seed and duration. A `.qck` checkpoint resumes the solver at the exact saved step on the same build. **Open** accepts both formats and event files. **Save scenario** starts a new experiment from the current particles; **Save checkpoint** preserves the solver stream.

Physical-unit workflows run separately: [CMS dimuon spectra](docs/validation.md), [HepMC3 and PYTHIA](docs/generator.md), [optics and field slices](docs/optics.md), [detector digitization](docs/detector.md) and [reconstruction](docs/reconstruction.md). The [uncertainty study](docs/uncertainty.md) and [GPU plasma benchmark](docs/compute.md) use the sandbox's reduced units. See [distribution](docs/releases.md) for builds and CI artifacts.

![Detector track comparison with curved measured hits on the left and linked reconstructed and truth transverse momenta on the right](assets/reconstruction.png)

*Synthetic detector example in the offline event display. Selecting a track links its measured hits, fitted arc and transverse momentum comparison.*

## Workspace

![Desktop workspace showing physics controls, energy history, analysis and timeline tabs alongside a virial cluster](assets/workspace.jpg)

*The live workspace pairs the 3D view with physics settings and an energy history. Analysis, particle editing and timeline controls share the lower dock.*

Drag tabs to regroup them. **Layout** restores the dock. **Physics** edits the model. **Source** controls seeded pulses, beam geometry, population and fixed-density plasma. **Rendering** controls camera, filtering and slices. **Measurements** plots energy against simulation time. Click a particle or a phase-space point in **Analysis**, then use **Edit** to inspect or change the particle by stable ID. Holding leaves stored momentum intact. Parameter edits, injection and holding can change conservation diagnostics.

**Timeline** records up to 600 frames or 128 MiB of solver states. Seeking pauses, clears pending injections and resets the measurement history. Recording again replaces later frames. Export replays the stored states with the current view at 1080p or 4K, without the UI. Batch rendering uses the same GPU passes, needs no window and writes a step/time index alongside the PNGs:

```sh
target/release/collider --demo cluster --steps 600 --sequence cluster-frames --frame-stride 10 --uhd
```

| Keys | Action |
|---|---|
| Space, R, H, Esc | Pause, reset, hide/restore workspace, exit |
| 1–5 | Default, Rutherford, cyclotron, gas, central mass |
| 6–9, 0 | Two beams, LHC illustration, annihilation, playground, virial cluster |
| Tab, P, E | Next particle, pin, export to `data/exports/` |
| G, C, B | Start continuous pulses or stop a train, inject a proton/antiproton pair, toggle central attraction |
| T, F, Y | Trails, flashes, photons |
| Drag, scroll | Orbit, zoom |

Small scenes use perspective by default. Cinematic mode exaggerates radii and uses procedural background stars, directional lighting and fading paths. `--ortho` restores an orthographic box view. Display sizes are illustrative in both views. Trails sample display frames, capped at 180 segments for 4,096 tracks, and start disabled for larger systems. The step count per frame controls playback speed. Motion in a screen recording is not a calibrated clock.

![100,000-particle plasma rendered as a blue-green voxel cube with a logarithmic occupancy legend and measurement controls](assets/plasma.png)

*100,000 particles after 100 solver steps, binned into a 32 × 32 × 32 grid. The color legend reports particle counts on a logarithmic scale.*

Color particles by species, speed, kinetic energy or charge. Voxels show count, density, charge, mass or kinetic energy. The count scale uses the peak before cutting or 8, whichever is larger. Cut along X, Y or Z or isolate one opaque layer. Translucent rendering approximates volume compositing; use an opaque slice for measurements. `--density cells.csv --bins 32` exports **all** occupied bins, independent of display filters, including indices, centers, count, number density, charge, rest mass and momentum sum. Voxelization has no feedback into the equations.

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

All 12 presets remained finite and in bounds for 2,000 steps. `--verify` checks bounds and finite state, and reports energy excursions without imposing a universal tolerance. The central mass captured one particle. Five electron–positron pairs annihilated. Rest-energy conversion, losses and drag change K + U. For quantitative work repeat with finer dt and check the target observable.

The uniform grid builds directed Verlet lists for Rayon blocks of 512 particles. A 25% skin amortizes rebuilds until any particle moves half the skin. At bounded density and fixed range this keeps expected work near linear. Dense systems can still be quadratic. A conservative upper bound of 256 million candidate visits rejects expensive grids before allocating lists. Reset after an interrupted step. For higher counts, profile rebuild spikes and memory bandwidth, test spatial sorting and GPU tiled evaluation against the direct-sum oracle. Long-range work would require a separately validated method such as particle mesh.

## Guides

[Physics](docs/physics.md) · [Reactions](docs/reactions.md) · [Numerical lab](docs/guide.md) · [Manifest](docs/experiments.md) · [Event I/O](docs/events.md) · [Migration](docs/migration.md) · [Decisions](DECISIONS.md) · [Laboratory roadmap](docs/roadmap.md)

MIT license. See [LICENSE](LICENSE).
