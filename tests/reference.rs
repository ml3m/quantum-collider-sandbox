use collider::sim::{Config, World};
use glam::{DVec3, dvec3};

const PROTON: usize = 26;
const ANTIPROTON: usize = 27;

fn config() -> Config {
    Config {
        dt: 0.02,
        half: 6.0,
        periodic: true,
        cutoff: 2.0,
        coulomb: 0.4,
        soft: 0.3,
        magnetic: DVec3::ZERO,
        relativistic: false,
        ..Config::default()
    }
}

// Unit masses. Recompute every ordered pair at each half-kick, without a pair list.
fn check_direct(initial: &[(usize, DVec3, DVec3)], steps: usize) {
    let cfg = config();
    let mut world = World::new(config(), 42);
    let mut x = Vec::new();
    let mut p = Vec::new();
    for &(kind, position, velocity) in initial {
        world.add(kind, position, velocity);
        x.push(position);
        p.push(velocity);
    }

    let width = 2.0 * cfg.half;
    let wrap = |r: DVec3| r - width * (r / width + DVec3::splat(0.5)).floor();
    let kernel = |r2: f64| (r2 + cfg.soft.powi(2)).powf(-1.5);
    let cutoff2 = cfg.cutoff.powi(2);
    let kick = |x: &[DVec3], p: &mut [DVec3]| {
        for i in 0..x.len() {
            for j in 0..x.len() {
                if i == j {
                    continue;
                }
                let r = wrap(x[i] - x[j]);
                let r2 = r.length_squared();
                if r2 < cutoff2 {
                    let sign = if initial[i].0 == initial[j].0 {
                        1.0
                    } else {
                        -1.0
                    };
                    p[i] +=
                        r * (0.5 * cfg.dt * cfg.coulomb * sign * (kernel(r2) - kernel(cutoff2)));
                }
            }
        }
    };

    for step in 1..=steps {
        kick(&x, &mut p);
        for (r, v) in x.iter_mut().zip(&p) {
            *r = wrap(*r + cfg.dt * *v);
        }
        kick(&x, &mut p);
        world.step();
        for i in 0..x.len() {
            let dx = world.x[i].distance(x[i]);
            let dp = world.p[i].distance(p[i]);
            assert!(
                dx < 1e-10 && dp < 1e-10,
                "step {step}, particle {i}: dx={dx:e}, dp={dp:e}"
            );
        }
    }
}

#[test]
fn interacting_particles_wrap_across_periodic_corner() {
    check_direct(
        &[
            (PROTON, dvec3(5.91, -5.89, 5.87), dvec3(0.6, -0.5, 0.4)),
            (ANTIPROTON, dvec3(-5.1, 5.4, -5.4), DVec3::ZERO),
            (PROTON, dvec3(5.3, 5.2, -5.9), DVec3::Y * 0.2),
            (ANTIPROTON, dvec3(-5.6, -5.1, 5.4), -DVec3::X * 0.3),
        ],
        40,
    );
}

#[test]
fn verlet_list_finds_a_pair_entering_from_far_outside_cutoff() {
    check_direct(
        &[
            (PROTON, dvec3(-2.8, 0.4, 0.0), DVec3::X),
            (PROTON, dvec3(2.8, -0.4, 0.0), -DVec3::X),
        ],
        220,
    );
}

#[test]
fn halving_timestep_quarters_circular_orbit_error() {
    // Opposite charges at unit separation, each orbiting at radius 1/2.
    let error = |steps: usize| {
        let cfg = Config {
            dt: 1.0 / steps as f64,
            ..config()
        };
        let acceleration = cfg.coulomb
            * ((1.0 + cfg.soft.powi(2)).powf(-1.5)
                - (cfg.cutoff.powi(2) + cfg.soft.powi(2)).powf(-1.5));
        let omega = (2.0 * acceleration).sqrt();
        let mut world = World::new(cfg, 42);
        let v = DVec3::Y * (0.5 * omega);
        world.add(PROTON, DVec3::X * 0.5, v);
        world.add(ANTIPROTON, -DVec3::X * 0.5, -v);
        for _ in 0..steps {
            world.step();
        }
        world.x[0].distance(0.5 * dvec3(omega.cos(), omega.sin(), 0.0))
    };
    let ratio = error(20) / error(40);
    assert!((3.9..4.1).contains(&ratio), "error ratio {ratio}");
}

#[test]
fn uniform_field_rotates_opposite_charges_at_constant_speed() {
    let cfg = Config {
        dt: 0.01,
        coulomb: 0.0,
        magnetic: DVec3::Z * 1.5,
        ..config()
    };
    let mut world = World::new(cfg, 42);
    let v = dvec3(0.45, 0.0, 0.2);
    world.add(PROTON, -DVec3::Z * 2.0, v);
    world.add(ANTIPROTON, DVec3::Z * 2.0, v);
    for _ in 0..100 {
        world.step();
    }
    for (i, angle) in [-1.5_f64, 1.5].into_iter().enumerate() {
        let expected = dvec3(v.x * angle.cos(), v.x * angle.sin(), v.z);
        let actual = world.velocity(i);
        assert!((actual.length() - v.length()).abs() < 1e-11);
        // Allow the second-order phase error of a Boris rotation.
        assert!(
            actual.distance(expected) < 2e-5,
            "particle {i}: {actual:?} vs {expected:?}"
        );
    }
}
