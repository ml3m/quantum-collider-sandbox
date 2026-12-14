# Scenarios and headless experiments

Run the existing [plasma manifest](../examples/plasma.json) from the repository root:

```sh
cargo run --locked --release --no-default-features -- --experiment examples/plasma.json
```

`--experiment` supplies initial conditions and a positive step count. It conflicts with `--demo`, `--seed`, `--data`, `--particles` and `--steps`. Add `--export run.csv` to save [particle data and sampled history](events.md).

## Version 1: seeded presets

Existing version 1 manifests remain supported. This starts the gas preset with its original particle count and settings:

```json
{"version": 1, "demo": "gas", "seed": 0, "steps": 100}
```

| Key | Value |
| --- | --- |
| `version` | Required integer `1`. |
| `demo` | Required, case-sensitive CLI preset name. |
| `seed` | Required unsigned 64-bit integer. Zero is valid. |
| `steps` | Required positive integer number of integration steps. |
| `particles` | Optional integer from 1 through 2,000,000. Omit it to keep the preset's initial count. |
| `config` | Optional object of named physics overrides. Omitted keys keep preset values. |

The original [plasma example](../examples/plasma.json) starts with 512 particles and seed 42, then sets Coulomb coupling to 0.4 and applies a magnetic field along positive z. The run advances 100 steps of 0.001 each.

## Version 2: presets and explicit particles

New `.qcs` scenarios are UTF-8 JSON. The [schema](../schema/qcs.schema.json) describes the format. Choose exactly one of these forms:

1. A named `preset`, optionally with a numeric `particles` count. This preserves the preset's seeded initialization and applies config overrides afterward. See [gas.qcs](../examples/gas.qcs).
2. An explicit `particles` array, with one object per initial particle. See [two-particle.qcs](../examples/two-particle.qcs).

Both forms require `version: 2`, an unsigned 64-bit `seed`, and a positive `steps` count. Explicit scenarios use `Config::default()` before applying optional config overrides. Each particle object requires `kind` (catalog kind 0–39), `position` and `momentum` (three numbers each, in simulation units), and `frozen` (boolean). Positions must be finite and inside `±config.half`; momentum must be finite and representable. The array contains 1–2,000,000 particles.

An explicit `particles` array is an initial-condition list, not an in-progress checkpoint. Loading begins at time and step zero with fresh particle IDs, event counters, and RNG initialized from the supplied seed. Saving a world creates this kind of fresh-start scenario: all current particles and the complete config are stored, and caller-supplied seed and step count are included. It does not preserve stochastic continuation state.

`--scenario FILE` runs the declared duration headlessly, with `--steps N` as an optional override. `--steps 0` saves the initial state without advancing. The new scenario uses the run seed and a duration of at least one step. The CLI creates new scenario files only. Desktop **Open** remembers the source path for **Reset**, and retains scenario seed and duration for **Save scenario**. Desktop replacement uses a synced file in the destination directory and a rename.

Unknown keys, duplicate keys, nulls, positional objects, and mixed preset/list sources are errors. Config overrides are validated after merging with the preset or default settings: lengths and `dt` must be finite and positive, couplings must be finite and nonnegative, vectors must be finite, periodic and detector boundaries are mutually exclusive, and reactions or decays require relativistic motion.

## Exact continuation and provenance

```sh
out=$(mktemp -d)
bin=target/release/collider
"$bin" --demo annihilation --steps 119 --checkpoint "$out/part.qck"
"$bin" --resume "$out/part.qck" --steps 182 --checkpoint "$out/replay.qck"
"$bin" --demo annihilation --steps 301 --checkpoint "$out/full.qck"
cmp "$out/replay.qck" "$out/full.qck"
```

`.qck` version 1 stores the complete solver configuration, time and step, particle columns and next ID, frozen flags, ChaCha12 stream, counters, flashes and neighbor-list rebuild reference. That reference preserves the floating-point traversal order after a cell crossing. The format is internal; use the same build, platform and numerical environment. Save at successful step boundaries. A checkpoint can replace an existing `.qck` after writing and syncing its temporary file. Without `--steps`, desktop `--resume` opens paused. Camera, UI history, edits in progress and future source pulses are outside the solver state. Converting a resumed world to `.qcs` starts a fresh random stream (CLI default seed 42).

On Linux, `bash examples/archive.sh examples/gas.qcs run-001` creates a headless run directory with the executable, input, lockfile, revision, environment, log, final checkpoint and SHA-256 inventory. Use a fresh directory and a clean checkout for reproducible studies.

## Physics overrides

The simulator applies `config` before step zero. For example, changing `magnetic` in `cyclotron` leaves the preset's initial momenta intact. To compare two field strengths, copy the scenario and edit that field. Keep the same simulator revision and dependency lockfile for repeat runs. The manifest version identifies the file format; preset defaults can change between revisions.

| `config` keys | Values in simulation units |
| --- | --- |
| `dt` | Positive time per step. |
| `half` | Positive box half-width large enough to contain every initial position. |
| `cutoff`, `soft`, `range` | Positive pair cutoff, softening length and Gaussian well width. Periodic boxes limit effective cutoff to `half`. |
| `coulomb`, `gravity`, `strong` | Nonnegative electric coupling, gravitational coupling and Gaussian well depth. |
| `gm`, `drag` | Nonnegative central gravitational parameter and momentum damping rate. |
| `electric`, `magnetic`, `center` | Three numbers `[x, y, z]` for each uniform field or the central attractor position. |
| `periodic`, `detector` | Boolean boundary settings. Enable at most one. Both `false` selects reflecting walls. |
| `relativistic`, `elastic`, `reactions`, `decays` | Boolean dynamics settings. Reactions and decays require relativistic motion. |
