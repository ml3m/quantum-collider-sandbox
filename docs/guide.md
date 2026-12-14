# Lab guide to measuring orbit accuracy

A magnetic field can turn a particle without changing its speed. Can the
simulator get the energy right while putting the particle in the wrong place?

From the repository root, build the Rustdoc pages and test the examples.

```sh
cargo doc --lib --no-default-features --no-deps --open
cargo test --release --no-default-features --doc
```

## Predict the endpoint

Use nonrelativistic motion so the proton has mass, charge and speed all equal
to one in simulation units. Launch it from the origin along +x in a unit field
along +z. The force `q v × B` points initially along −y. The orbit has radius
`m v / |q B| = 1` and angular speed `|q B| / m = 1`. After time `π/2` the proton
should be at `(1, −1, 0)` with kinetic energy `1/2`.

## Halve the time step

Start a fresh world for each run. Double the step count while keeping the
elapsed time fixed. Measure the distance from the predicted endpoint and check
the kinetic energy independently. This setup has no random events.

To see the measurements, copy the code into `examples/orbit.rs` and run
`cargo run --release --no-default-features --example orbit`.

```rust
use collider::catalog::PROTON;
use collider::sim::{Config, World};
use glam::DVec3;
use std::f64::consts::FRAC_PI_2;

fn endpoint_error(steps: u32) -> f64 {
    let cfg = Config {
        dt: FRAC_PI_2 / f64::from(steps),
        magnetic: DVec3::Z,
        relativistic: false,
        ..Config::default()
    };
    let mut world = World::new(cfg, 42);
    let i = world.add(PROTON, DVec3::ZERO, DVec3::X);
    for _ in 0..steps {
        world.step();
    }
    assert!((world.kinetic(i) - 0.5).abs() < 1e-12);
    let error = world.x[i].distance(DVec3::new(1.0, -1.0, 0.0));
    println!("steps={steps} dt={:.6} error={error:.6e}", cfg.dt);
    error
}

fn main() {
    let [coarse, medium, fine] = [8, 16, 32].map(endpoint_error);
    assert!(fine < 0.00032);
    for ratio in [coarse / medium, medium / fine] {
        assert!((3.9..4.1).contains(&ratio), "error ratio {ratio}");
    }
}
```

## Interpret the result

Expect position errors of about `0.00502`, `0.00126` and `0.000315` simulation
lengths. Each halving of `dt` cuts the error by a factor close to four, the
signature of second-order convergence. The magnetic rotation preserves speed
to rounding accuracy but turns through a slightly smaller angle than the exact
orbit on each step. An energy check alone misses that lag.

This test covers a smooth orbit far from the walls. A discrete contact or
decay can change which particles survive a step. For stochastic experiments,
compare an observable such as the mean decay count over the same set of seeds
at each resolution.
