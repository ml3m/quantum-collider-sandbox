use collider::{
    catalog::{PHOTON, PROTON},
    sim::{Config, World},
};
use glam::DVec3;

#[test]
fn pathological_density_rejected_before_neighbor_allocation() {
    let mut w = World::new(
        Config {
            coulomb: 1.,
            ..Config::default()
        },
        1,
    );
    for _ in 0..20_000 {
        w.push(PROTON, DVec3::ZERO, DVec3::ZERO);
    }
    assert!(w.try_step().is_err());
    assert_eq!(w.steps, 0);
}

#[test]
fn fast_photons_convert_before_crossing() {
    let mut w = World::new(
        Config {
            reactions: true,
            ..Config::default()
        },
        42,
    );
    for sign in [-1., 1.] {
        w.push(PHOTON, sign * 0.05 * DVec3::X, -sign * DVec3::X);
    }
    w.step();
    assert_eq!(w.events.inelastic, 1);
    assert!(w.kind.iter().all(|&k| k < 2));
    assert_eq!(w.time, w.cfg.dt);
}

#[test]
fn detector_records_drift_momentum_and_compacts() {
    let mut w = World::new(
        Config {
            detector: true,
            electric: DVec3::X * 2.,
            relativistic: false,
            ..Config::default()
        },
        1,
    );
    w.add(PROTON, DVec3::X * (w.cfg.half - 1e-6), DVec3::ZERO);
    w.add(PROTON, DVec3::ZERO, DVec3::ZERO);
    w.step();
    assert_eq!(w.events.hits, 1);
    assert_eq!(w.id, [1]);
    assert!((w.events.detected_energy - 2e-6).abs() < 1e-14);
}
