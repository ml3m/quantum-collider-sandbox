# Headless experiments

Run the [plasma example](../examples/plasma.json) from the repository root.

```sh
cargo run --locked --release --no-default-features -- --experiment examples/plasma.json
```

The example starts with 512 particles, seed 42 and the plasma demo's periodic box. It sets the Coulomb coupling to 0.4 and applies a magnetic field along the positive z axis. The run advances 100 steps of 0.001 each, for 0.1 simulated time units.

`--experiment` supplies the initial conditions and step count. It conflicts with `--demo`, `--seed`, `--data`, `--particles` and `--steps`. Add `--export run.csv` to save [particle data and sampled history](events.md).

## Version 1

The manifest is a UTF-8 JSON object. This minimal example runs the gas demo with its original particle count and physics settings.

```json
{"version": 1, "demo": "gas", "seed": 0, "steps": 100}
```

| Key | Value |
| --- | --- |
| `version` | Required integer `1`. |
| `demo` | Required, case-sensitive CLI name. Choose `default`, `rutherford`, `cyclotron`, `gas`, `black-hole`, `two-beam`, `lhc`, `annihilation`, `playground`, `cluster`, `minimal` or `plasma`. |
| `seed` | Required unsigned 64-bit integer. Zero is valid. |
| `steps` | Required positive integer giving the number of integration steps. |
| `particles` | Optional integer from 1 through 2,000,000. Omit it to keep the demo's initial count. |
| `config` | Optional object of named physics overrides. Omitted keys keep the demo's values. |

Unknown keys, duplicate keys and `null` values are errors. Use JSON numbers and booleans directly, without quotes.

## Physics overrides

The simulator first builds the seeded demo at the requested count, then applies `config` before step zero. For example, changing `magnetic` in `cyclotron` leaves the initial momenta intact. To compare two field strengths, copy the manifest and edit just that field. Keep the same simulator revision and dependency lockfile for repeat runs. The manifest version identifies the file format, and demo defaults can change between revisions.

| `config` keys | Values in simulation units |
| --- | --- |
| `dt` | Positive time per step. |
| `half` | Positive box half-width large enough to contain all initial positions. |
| `cutoff`, `soft`, `range` | Positive pair cutoff, softening length and Gaussian well width, respectively. Periodic boxes limit the effective cutoff to `half`. |
| `coulomb`, `gravity`, `strong` | Nonnegative electric coupling, gravitational coupling and Gaussian well depth. |
| `gm`, `drag` | Nonnegative central gravitational parameter and momentum damping rate. |
| `electric`, `magnetic`, `center` | Three numbers `[x, y, z]` for each uniform field or the central attractor's position. Each override replaces the full vector. |
| `periodic`, `detector` | Boolean boundary settings. Enable at most one. Both `false` selects reflecting walls. |
| `relativistic`, `elastic`, `reactions`, `decays` | Boolean dynamics settings. Reactions and decays require `relativistic` to be `true`. |

Validation uses the combined settings. For example, to switch plasma from periodic to detector boundaries, set both `"periodic": false` and `"detector": true` in `config`.
