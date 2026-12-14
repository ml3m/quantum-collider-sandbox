# GPU plasma compute benchmark

The `compute` command runs the same seeded, fixed-density plasma as `collider
--particles N`, using WGSL and the `wgpu` device already supplied by the
desktop feature. It keeps particle positions, momenta, force/potential, and
linked-cell lists resident on the GPU. Cell lists are rebuilt each step. The
implementation covers the nonreactive periodic Coulomb plasma; it does not
model the other forces and events in the general simulation.

```sh
cargo run --release -- compute --validate --steps 100
cargo run --release -- compute --particles 100000,500000,1000000 --steps 100
cargo run --release -- compute --particles 4097 --steps 4 --allow-software
```

Adapter discovery has no CPU simulation fallback. CPU and unclassified
adapters are refused unless `--allow-software` is set, and their timings are
functional checks only. The command prints adapter, driver and backend.
`--validate` compares GPU positions and momenta with `collider::sim::World`
after 1 and 8 steps at 65 and 4097 particles; every timed run also validates
its warmup, final state and 64 sampled direct-force calculations.

Reported resident storage is an estimate for particle arrays and atomic cell
heads. It excludes staging, uniforms, driver allocations and peak memory.
Wall throughput includes queue submission, synchronization, timestamp readback
and state readback. GPU step and rebuild timings use supported wgpu timestamp
queries; on adapters without timestamps the command reports that GPU timings
are unavailable. Twenty untimed integration steps warm each size.

## Example

```sh
bash examples/compute/run.sh
```
