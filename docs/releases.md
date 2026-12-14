# Quantum Collider Sandbox headless packages

The headless `collider` executable runs seeded simulations, reads experiment manifests and exports CSV files. It needs no Rust installation or display. For the desktop viewer or HDF5 support, use the [source build](https://github.com/ml3m/quantum-collider-sandbox#build-and-run).

## Get a package

In GitHub Actions, open a successful **Package headless binaries** run for the desired commit. Download the artifact matching your machine. Its name includes the Cargo version, Rust target and first 12 characters of the commit SHA.

| Platform | Rust target | Build runner |
| --- | --- | --- |
| Linux x86-64 with glibc | `x86_64-unknown-linux-gnu` | `ubuntu-22.04` |
| macOS on Apple silicon | `aarch64-apple-darwin` | `macos-15` |
| Windows x86-64 | `x86_64-pc-windows-msvc` | `windows-2025` |

Unzip the Actions download into an empty directory. It contains a `.tar.gz` archive and a `.sha256` file. The checksum detects transfer errors. The packages are unsigned, so confirm the repository, workflow and commit before running a binary.

### Linux and macOS

From the unzipped directory, verify and extract the archive. The inner archive preserves the executable bit.

```sh
shasum -a 256 -c *.tar.gz.sha256 && tar -xzf *.tar.gz
cd collider-*/
./collider --verify --steps 10 --seed 42
./collider --experiment plasma.json
```

On Linux you can also use `sha256sum -c *.tar.gz.sha256` for verification.

### Windows PowerShell

```powershell
$archive = Get-Item .\*.tar.gz
$expected = (Get-Content "$($archive.FullName).sha256").Split(' ')[0]
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $expected) { throw 'Checksum mismatch' }
tar -xzf $archive.FullName
if ($LASTEXITCODE -ne 0) { throw 'Extraction failed' }
Set-Location ($archive.Name -replace '\.tar\.gz$', '')
.\collider.exe --verify --steps 10 --seed 42
.\collider.exe --experiment plasma.json
```

The first command checks every preset. The second runs the included plasma experiment. Supply `--steps` for ordinary simulations, for example `./collider --demo gas --steps 2000 --seed 42`. Keep `BUILD.txt`, the archive checksum and the exact inputs with your results. `CITATION.cff` contains the software citation.

## Build and verify packages

Maintainers can select **Actions → Package headless binaries → Run workflow** and choose a branch. GitHub requires the workflow on the default branch before manual dispatch is available. Each runner builds from the selected commit with stable Rust and the checked-in lockfile.

```sh
cargo build --release --locked --no-default-features --bin collider
```

Each job runs the preset checks and example above from a fresh extraction outside the checkout. Successful jobs upload artifacts for 14 days. The workflow does not publish a release. For longer studies, archive the download separately and verify it on the target machine.

## CI performance measurements

Use `--bench --particles 100000 --steps 300 --workload dense` and repeat for `sparse` and `reactive`. Dense scales all plasma positions and the box by 0.75; sparse scales by 2. Reactive uses the original density with relativistic reactions and decays. Event counts include warmup; timings and rebuild counts exclude it. The CI job archives Linux resource usage and 100-step runs for these cases.

Local Linux release measurements, Ryzen 9 6900HS, 16 threads, seed 42, 20 warmup and 300 measured steps. Peak RSS from `wait4`, rebuild time accumulated inside the list builder:

| Workload | Mean ms/step | p95 ms | Peak RSS KiB | Rebuilds | Total rebuild ms | Final N |
|---|---:|---:|---:|---:|---:|---:|
| Dense | 11.362 | 11.188 | 51,160 | 8 | 341.299 | 100,000 |
| Sparse | 2.523 | 3.016 | 25,860 | 6 | 35.672 | 100,000 |
| Reactive | 229.186 | 315.792 | 63,804 | 900 | 29,653.915 | 147,689 |

The reactive case includes 7,804 annihilations and 24,023 decays. Changes in K + U include rest-energy conversion. The GPU benchmark supports only the nonreactive plasma and reports compute-pass timing, separate from desktop graphics frame time.

The **Rust CI** headless job uploads `performance-<commit SHA>`. To repeat its CPU benchmark, build as above and run the following from the repository root.

```sh
RAYON_NUM_THREADS=2 target/release/collider --bench --steps 50 --seed 42
```

The benchmark warms up for 20 steps per size, then measures 50 steps at 10,000, 50,000 and 100,000 particles. `benchmark.txt` preserves the full output. `benchmark.csv` omits the initial thread, seed and warmup line for direct import. `environment.txt` records the commit, command, compiler, runner and CPU details. Shared runner timings vary with host load. Compare repeated runs on matched hardware before drawing conclusions about performance.
