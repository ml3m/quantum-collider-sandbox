# Event files

Save the following two particles as `pair.csv`.

```csv
px,py,pz,pdgId,x,y,z
2,0,0,2212,-1,0,0
-2,0,0,-2212,1,0,0
```

Run 100 steps and export the final particles and sampled history. Choose a new output name for each run. The exporter refuses to overwrite existing files, including the history file.

```sh
cargo run --release --no-default-features -- --data pair.csv --steps 100 --export run.csv
cargo run --release --no-default-features --features hdf5 -- --data pair.csv --steps 100 --export run.h5
```

CSV works with every build. The default build includes the `hdf5` feature for `.h5` and `.hdf5` files. File extensions are case insensitive.

## Event columns

Use a CSV header and one row per particle, or one numeric HDF5 root dataset of shape `(N,)` per column. CSV headers ignore case and surrounding whitespace. HDF5 names are case sensitive.

| Columns | Meaning |
| --- | --- |
| `px,py,pz` | Required momentum components in proton mass × simulation velocity units. |
| `pdgId` | Signed integer PDG code. Also accepts `pdgid`, `pid`, `pdg_id` and `pdg`, in that order of preference after `pdgId`. |
| `x,y,z` | Position in simulation units. The loader uses `vx,vy,vz` as vertex coordinates if the first triple is unavailable. With neither triple it uses the origin. |
| `frozen` | Optional flag, `1` for frozen and `0` for mobile. Defaults to `0`. |

The reader ignores other columns, including `E`. It checks the selected HDF5 columns for matching lengths even when reading a prefix. Duplicate CSV headers, incomplete coordinate triples without a complete alternative, fractional or out-of-range PDG codes and non-finite particle data produce errors.

`--particles N` reads at most the first N particles. `--scale S` multiplies all momentum components by S, default `1.0`, and leaves positions unchanged. The Rust loader treats the three `p` columns as momentum. The old Python event loader used them as scaled velocities, which gives different results for particles of different masses.

Signed catalog entries take priority. The Python approximations are retained for unrepresented codes. The reader maps `311` and `130` to `310`, `3212` to `3122`, `3322` to `3312`, `2214`, `2114` and `1114` to `2224`, and `411` to `421`. It also tries the absolute code if a signed entry is missing. Missing or unknown codes default to a proton.

## Python state files

An HDF5 file without momentum columns can supply `positions` and `velocities` of shape `(N, 3)` and `types` of shape `(N,)`. These are the Python simulator's internal IDs from 0 through 39. The catalog supplies masses and charges. Massive particles must have speed below `c = 30`. The reader converts velocities to relativistic momenta before applying `--scale`. A massless particle's velocity supplies only a direction, so the simulator assigns unit momentum before scaling and uses the positive x direction for zero velocity.

## Export and reload

Both formats preserve particle order, kind, position, momentum and frozen flags at scale 1. The history columns are `time,count,kinetic,potential,charge` in simulation units.

- `run.csv` contains the event columns. Nonempty history goes in `run.history.csv`. Loading CSV starts at time zero with the default configuration.
- `run.h5` contains the event columns and one dataset per history column under `timeseries/`. The names `ke` and `particles` link to `kinetic` and `count`. For Python analysis it also includes `positions`, `velocities`, `types`, `masses`, `charges` and a `num_particles` attribute. On reload, the event columns take priority to preserve exact momentum, including photon momentum magnitude.
- Rust HDF5 exports store configuration, time and step count as UTF-8 JSON bytes in `collider_json`. Files without that dataset use the default configuration and start at time zero.

Each load assigns fresh particle IDs, initializes the random generator from the supplied seed and starts fresh counters and history. A stochastic run can therefore diverge from an uninterrupted run after reloading.
