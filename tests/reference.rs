use collider::sim::{Config, World};
use glam::{DVec3, dvec3};
use rand::{Rng, SeedableRng, rngs::SmallRng};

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

fn wrap(r: DVec3, half: f64) -> DVec3 {
    let width = 2.0 * half;
    r - width * (r / width + DVec3::splat(0.5)).floor()
}

fn direct_force(cfg: Config, kind: &[usize], x: &[DVec3], i: usize) -> DVec3 {
    let kernel = |r2: f64| (r2 + cfg.soft.powi(2)).powf(-1.5);
    let cutoff2 = cfg.cutoff.powi(2);
    let mut force = DVec3::ZERO;
    for j in 0..x.len() {
        if i == j {
            continue;
        }
        let r = wrap(x[i] - x[j], cfg.half);
        let r2 = r.length_squared();
        if r2 < cutoff2 {
            let sign = if kind[i] == kind[j] { 1.0 } else { -1.0 };
            force += r * (cfg.coulomb * sign * (kernel(r2) - kernel(cutoff2)));
        }
    }
    force
}

// Unit masses. Recompute every ordered pair at each half-kick, without a pair list.
fn check_direct(initial: &[(usize, DVec3, DVec3)], steps: usize) -> World {
    let cfg = config();
    let mut world = World::new(cfg, 42);
    let mut kinds = Vec::new();
    let mut x = Vec::new();
    let mut p = Vec::new();
    for &(kind, position, velocity) in initial {
        world.add(kind, position, velocity);
        kinds.push(kind);
        x.push(position);
        p.push(velocity);
    }

    let kick = |x: &[DVec3], p: &mut [DVec3]| {
        for (i, momentum) in p.iter_mut().enumerate() {
            *momentum += direct_force(cfg, &kinds, x, i) * (0.5 * cfg.dt);
        }
    };

    for step in 1..=steps {
        kick(&x, &mut p);
        for (r, v) in x.iter_mut().zip(&p) {
            *r = wrap(*r + cfg.dt * *v, cfg.half);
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
    world
}

fn random_vector(rng: &mut SmallRng) -> DVec3 {
    DVec3::from_array(rng.random()) * 2.0 - 1.0
}

#[test]
fn seeded_periodic_grid_matches_direct_sum_through_rebuild() {
    // Box width 12 and buffered radius 2.5 give four cells per axis.
    let mut initial = vec![
        (PROTON, DVec3::splat(5.95), DVec3::ONE),
        (ANTIPROTON, DVec3::splat(-5.4), DVec3::ZERO),
    ];
    let mut rng = SmallRng::seed_from_u64(917);
    for i in 0..160 {
        let kind = if i % 2 == 0 { PROTON } else { ANTIPROTON };
        initial.push((
            kind,
            random_vector(&mut rng) * config().half,
            random_vector(&mut rng),
        ));
    }
    let mut world = check_direct(&initial, 20);
    assert!(world.x[0].max_element() < 0.0, "expected a corner crossing");
    assert!(
        world.stats().rebuilds > 1,
        "expected a rebuild after motion"
    );
}

#[test]
fn parallel_periodic_grid_matches_pair_count_and_sampled_forces() {
    const SIDE: usize = 17;
    const SPACING: f64 = 1.6;
    let cfg = Config {
        half: SIDE as f64 * SPACING / 2.0,
        ..config()
    };
    let mut world = World::new(cfg, 42);
    let mut rng = SmallRng::seed_from_u64(203);
    // Jitter breaks force symmetry but keeps just the six axial neighbors
    // inside the cutoff, including across the periodic faces.
    for i in 0..SIDE.pow(3) {
        let cell = dvec3(
            (i % SIDE) as f64,
            (i / SIDE % SIDE) as f64,
            (i / SIDE.pow(2)) as f64,
        );
        let x = (cell + 0.5) * SPACING - cfg.half + random_vector(&mut rng) * 0.04;
        let kind = if i % 2 == 0 { PROTON } else { ANTIPROTON };
        world.add(kind, x, DVec3::ZERO);
    }

    // Exercise both parallel passes even on single-core test hosts.
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .build()
        .unwrap();
    let x = world.x.clone();
    pool.install(|| {
        assert_eq!(world.stats().pairs, 3 * SIDE.pow(3));
        world.step();
    });

    // Starting at rest, the drift gives F(0) = 2 dx / dt² for unit mass.
    // Sample both sides of each block boundary and the partial block's end.
    for i in (0..x.len()).step_by(512) {
        for j in [i, (i + 511).min(x.len() - 1)] {
            let expected = direct_force(cfg, &world.kind, &x, j);
            let actual = 2.0 * (world.x[j] - x[j]) / cfg.dt.powi(2);
            assert!(
                actual.distance(expected) < 1e-10,
                "particle {j}: {actual:?} vs {expected:?}"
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
