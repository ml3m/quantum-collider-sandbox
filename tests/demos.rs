use collider::{
    catalog::{PHOTON, species},
    demo::Demo,
    sim::{C, World},
};
use glam::DVec3;

fn advance(w: &mut World, duration: f64) {
    for _ in 0..(duration / w.cfg.dt).round() as usize {
        w.step();
    }
}

#[test]
fn all_five_lepton_pairs_annihilate_on_the_first_pass() {
    let mut w = Demo::Annihilation.build(42, None);
    advance(&mut w, 0.30);
    assert_eq!(w.events.annihilations, 5);
    assert_eq!(w.kind, [PHOTON; 10]);
    for i in 0..w.len() {
        assert!((w.velocity(i).length() - C).abs() < 1e-10);
    }
}

#[test]
fn proton_beams_scatter_before_reaching_the_opposite_wall() {
    for (demo, duration) in [(Demo::TwoBeam, 1.25), (Demo::Lhc, 0.25)] {
        let mut w = demo.build(42, None);
        let pairs = w.len() / 2;
        advance(&mut w, duration);
        assert!(w.events.elastic + w.events.inelastic >= pairs, "{demo:?}");
        assert!(w.p.iter().any(|p| p.y.abs() > 2.0), "{demo:?}");
        assert!(w.stats().momentum.length() < 1e-8);
    }
}

#[test]
fn rutherford_has_backscatter_and_transmission() {
    let mut w = Demo::Rutherford.build(42, None);
    advance(&mut w, 1.8);
    assert_eq!(w.x[0], DVec3::ZERO);
    assert!(w.p[1..].iter().any(|p| p.x < -1.0));
    assert!(w.x[1..].iter().any(|x| x.x > 2.0 && x.y.abs() > 1.0));
}

#[test]
fn minimal_protons_turn_around_without_touching() {
    let mut w = Demo::Minimal.build(42, None);
    let mut closest = f64::INFINITY;
    for _ in 0..1000 {
        w.step();
        closest = closest.min(w.x[1].x - w.x[0].x);
    }
    assert!((1.0..3.0).contains(&closest));
    assert!(w.p[0].x < 0.0 && w.p[1].x > 0.0);
}

#[test]
fn cyclotron_orbits_keep_their_guiding_centers_and_radii() {
    let mut w = Demo::Cyclotron.build(42, None);
    let center = |w: &World, i: usize| {
        w.x[i] + w.p[i].cross(DVec3::Z) / (species(w.kind[i]).charge * w.cfg.magnetic.z)
    };
    let centers: Vec<_> = (0..w.len()).map(|i| center(&w, i)).collect();
    advance(&mut w, 1.0);
    for (i, initial) in centers.into_iter().enumerate() {
        assert!(initial.length() > 1.0);
        assert!(initial.distance(center(&w, i)) < 1e-6);
        assert!((w.x[i].distance(initial) - initial.length()).abs() < 1e-6);
        assert!(w.x[i].length() > 0.1);
    }
}

#[test]
fn central_mass_holds_the_inner_ring_as_the_outer_ring_falls() {
    let mut w = Demo::BlackHole.build(42, None);
    advance(&mut w, 1.0);
    for (i, x) in w.x.iter().enumerate() {
        if i >= 12 {
            assert!(x.length() < 6.5);
        } else if w.kind[i] != PHOTON {
            assert!((x.length() - 3.0).abs() < 0.001);
        }
    }
}

#[test]
fn cluster_starts_bound_in_virial_balance_without_drift() {
    for seed in [1, 42] {
        let mut w = Demo::Cluster.build(seed, None);
        let stats = w.stats();
        assert!(stats.energy() < 0.0);
        assert!(stats.momentum.length() < 1e-10);
        // d/dt sum(x · p) = 2K + sum(x · F). Measure it with the real integrator.
        let dilation = |w: &World| w.x.iter().zip(&w.p).map(|(x, p)| x.dot(*p)).sum::<f64>();
        let before = dilation(&w);
        w.step();
        let rate = (dilation(&w) - before) / w.cfg.dt;
        assert!(rate.abs() < 0.01 * stats.kinetic, "{rate}");
    }
}
