//! Seeded initial conditions for the interactive and headless simulations.

use std::f64::consts::TAU;

use glam::{DVec3, dvec3};
use rand::{Rng, SeedableRng, rngs::StdRng};

use crate::catalog::{
    ANTIPROTON, ELECTRON, NEUTRON, PHOTON, PI_MINUS, PI_PLUS, PI_ZERO, POSITRON, PROTON, species,
};
use crate::sim::{C, Config, World, plasma};

// Indices in the original particle table, distinct from PDG codes.
const MUON_MINUS: usize = 2;
const MUON_PLUS: usize = 3;
const K_PLUS: usize = 21;
const K_MINUS: usize = 22;
const DELTA_PP: usize = 35;

#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Demo {
    Default,
    Rutherford,
    Cyclotron,
    Gas,
    BlackHole,
    TwoBeam,
    Lhc,
    Annihilation,
    Playground,
    Cluster,
    Minimal,
    Plasma,
}

impl Demo {
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Rutherford => "Rutherford scattering",
            Self::Cyclotron => "Cyclotron",
            Self::Gas => "Gas",
            Self::BlackHole => "Black hole",
            Self::TwoBeam => "Two beams",
            Self::Lhc => "LHC proton collisions",
            Self::Annihilation => "Electron-positron annihilation",
            Self::Playground => "Physics playground",
            Self::Cluster => "Virial cluster",
            Self::Minimal => "Minimal",
            Self::Plasma => "Plasma",
        }
    }

    pub fn build(self, seed: u64, count: Option<usize>) -> World {
        let mut w = match self {
            Self::Default => mixed(seed),
            Self::Rutherford => rutherford(seed),
            Self::Cyclotron => cyclotron(seed),
            Self::Gas => gas(seed),
            Self::BlackHole => black_hole(seed),
            Self::TwoBeam => {
                let cfg = Config {
                    coulomb: 0.6,
                    elastic: true,
                    ..Config::default()
                };
                beams(World::new(cfg, seed), [PROTON; 2], 10, 7.0, 6.0, 0.14)
            }
            Self::Lhc => {
                let cfg = Config {
                    coulomb: 0.8,
                    strong: 6.0,
                    elastic: true,
                    reactions: true,
                    decays: true,
                    ..Config::default()
                };
                beams(World::new(cfg, seed), [PROTON; 2], 6, 6.0, 0.85 * C, 0.09)
            }
            Self::Annihilation => {
                // Scale the coupling to the lepton mass so the bunches stay collimated.
                let cfg = Config {
                    coulomb: species(ELECTRON).mass,
                    reactions: true,
                    ..Config::default()
                };
                beams(
                    World::new(cfg, seed),
                    [ELECTRON, POSITRON],
                    5,
                    6.0,
                    0.7 * C,
                    0.0,
                )
            }
            Self::Playground => playground(seed),
            Self::Cluster => cluster(seed),
            Self::Minimal => {
                let cfg = Config {
                    coulomb: 20.0,
                    relativistic: false,
                    ..Config::default()
                };
                beams(World::new(cfg, seed), [PROTON; 2], 1, 4.0, 3.0, 0.0)
            }
            Self::Plasma => return plasma(count.unwrap_or(10_000), seed),
        };
        if let Some(n) = count {
            w.resize(n);
        }
        w
    }
}

fn mixed(seed: u64) -> World {
    let cfg = Config {
        coulomb: 0.015,
        gravity: 0.6,
        magnetic: 0.05 * DVec3::Z,
        electric: 0.025 * DVec3::Y,
        reactions: true,
        elastic: true,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    for (kind, x, v) in [
        (PROTON, [-4., -2., 0.], [3., 5., 0.2]),
        (ANTIPROTON, [4., -2., 0.], [-3., 5., -0.2]),
        (PROTON, [-2., -3., 1.], [2., 4., 0.]),
        (NEUTRON, [2., -3., -1.], [-2., 4., 0.]),
        (PI_PLUS, [0., 2., 0.], [2., 0., 1.]),
        (PI_MINUS, [0., -2., 0.], [-2., 0., -1.]),
        (K_PLUS, [-3., 0., 2.], [1., 3., -0.5]),
        (MUON_MINUS, [3., 0., -2.], [-1., -3., 0.5]),
        (ELECTRON, [-1., 1., 0.], [4., 2., 0.]),
        (POSITRON, [1., -1., 0.], [-4., -2., 0.]),
    ] {
        w.add(kind, x.into(), v.into());
    }
    w
}

fn rutherford(seed: u64) -> World {
    let cfg = Config {
        coulomb: 7.0,
        soft: 0.12,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    let target = w.add(DELTA_PP, DVec3::ZERO, DVec3::ZERO);
    w.frozen[target] = true;
    // Leave room between protons so the central ray reaches the target's field.
    for i in -3..=4 {
        w.add(PROTON, dvec3(-8.0, 1.4 * f64::from(i), 0.0), 7.0 * DVec3::X);
    }
    w
}

fn cyclotron(seed: u64) -> World {
    let cfg = Config {
        magnetic: 0.35 * DVec3::Z,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    let kinds = [ELECTRON, POSITRON, MUON_MINUS, MUON_PLUS, PI_PLUS, PI_MINUS];
    for (i, kind) in kinds.into_iter().enumerate() {
        let (sin, cos) = (TAU * i as f64 / 6.0).sin_cos();
        // r = p_perp / |qB|. Give each conjugate pair equal, visible orbits.
        let radius = 1.5 * (1 + i / 2) as f64;
        let p = radius * w.cfg.magnetic.z * dvec3(cos, sin, 0.0);
        w.push(kind, DVec3::ZERO, p);
    }
    w
}

fn random_cube(rng: &mut StdRng) -> DVec3 {
    DVec3::from_array(std::array::from_fn(|_| rng.random_range(-1.0..1.0)))
}

fn gas(seed: u64) -> World {
    let cfg = Config {
        half: 8.0,
        coulomb: 0.001,
        gravity: 0.04,
        elastic: true,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    let mut rng = StdRng::seed_from_u64(seed);
    let kinds = [PROTON, ELECTRON, PI_PLUS, PI_MINUS, NEUTRON];
    for _ in 0..60 {
        let kind = kinds[rng.random_range(0..kinds.len())];
        let x = random_cube(&mut rng) * dvec3(5., 5., 3.);
        let v = random_cube(&mut rng) * dvec3(2., 2., 1.);
        w.add(kind, x, v);
    }
    w
}

fn black_hole(seed: u64) -> World {
    let cfg = Config {
        gm: 300.0,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    let inner = [
        PROTON, ELECTRON, PI_PLUS, PI_MINUS, K_PLUS, MUON_MINUS, NEUTRON, POSITRON, K_MINUS,
        MUON_PLUS, PHOTON, PI_ZERO,
    ];
    let outer = [
        PROTON, ELECTRON, PI_PLUS, K_PLUS, NEUTRON, PI_MINUS, MUON_MINUS, POSITRON,
    ];
    for (kinds, r, fraction) in [(inner.as_slice(), 3.0, 1.0), (outer.as_slice(), 7.5, 0.7)] {
        // Plummer force supplies gamma m v²/r. The slower outer ring falls inward.
        let a = w.cfg.gm * r * r / (r * r + w.cfg.soft.powi(2)).powf(1.5);
        let b = a / (2.0 * C * C);
        let speed = fraction * (a / (b.hypot(1.0) + b)).sqrt();
        for (i, &kind) in kinds.iter().enumerate() {
            let (sin, cos) = (TAU * i as f64 / kinds.len() as f64).sin_cos();
            let x = r * dvec3(cos, 0., sin);
            // World::add uses only the direction for the massless tracer.
            w.add(kind, x, speed * dvec3(-sin, 0., cos));
        }
    }
    w
}

fn beams(
    mut w: World,
    kinds: [usize; 2],
    pairs: usize,
    distance: f64,
    speed: f64,
    impact: f64,
) -> World {
    let offset = dvec3(distance, impact / 2.0, 0.0);
    let v = speed * DVec3::X;
    for i in 0..pairs {
        let y = 0.8 * (i as f64 - (pairs - 1) as f64 / 2.0);
        w.add(kinds[0], y * DVec3::Y - offset, v);
        w.add(kinds[1], y * DVec3::Y + offset, -v);
    }
    w
}

fn playground(seed: u64) -> World {
    let cfg = Config {
        half: 10.0,
        gravity: 1.0,
        coulomb: 0.025,
        magnetic: 0.15 * DVec3::Z,
        electric: 0.3 * DVec3::Y,
        drag: 0.02,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    for i in 0..12 {
        let (sin, cos) = (TAU * i as f64 / 12.0).sin_cos();
        let kind = [PROTON, ELECTRON, PI_PLUS][i % 3];
        let x = dvec3(4.0 * cos, -2.0, 4.0 * sin);
        let v = dvec3(0.5 - 2.0 * sin, 3.0 + 1.5 * (i % 3) as f64, 2.0 * cos);
        w.add(kind, x, v);
    }
    w
}

fn cluster(seed: u64) -> World {
    let cfg = Config {
        half: 18.0,
        cutoff: 36.0,
        gravity: 1.0,
        relativistic: false,
        ..Config::default()
    };
    let mut w = World::new(cfg, seed);
    let mut rng = StdRng::seed_from_u64(seed);
    let kinds = [PROTON, NEUTRON, PI_PLUS, PI_MINUS, K_PLUS, MUON_MINUS];
    let mut in_ball = || loop {
        let x = random_cube(&mut rng);
        if x.length_squared() <= 1.0 {
            break x;
        }
    };
    for i in 0..80 {
        w.add(kinds[i % kinds.len()], 4.5 * in_ball(), in_ball());
    }

    // Remove bulk motion and normalize to 2K = -sum x_i · F_i for this sample.
    // All initial separations are inside the force-shifted cutoff.
    let masses: Vec<_> = w.kind.iter().map(|&kind| species(kind).mass).collect();
    let drift = w.p.iter().copied().sum::<DVec3>() / masses.iter().sum::<f64>();
    let soft2 = w.cfg.soft.powi(2);
    let shift = (w.cfg.cutoff.powi(2) + soft2).powf(-1.5);
    let mut virial = 0.0;
    let mut twice_k = 0.0;
    for (i, &m) in masses.iter().enumerate() {
        w.p[i] -= m * drift;
        twice_k += w.p[i].length_squared() / m;
        for (j, &other) in masses[..i].iter().enumerate() {
            let r2 = w.x[i].distance_squared(w.x[j]);
            virial += w.cfg.gravity * m * other * r2 * ((r2 + soft2).powf(-1.5) - shift);
        }
    }
    let scale = (virial / twice_k).sqrt();
    for p in &mut w.p {
        *p *= scale;
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::ValueEnum;

    #[test]
    fn presets_support_default_counts_and_seeded_resizing() {
        let counts = [10, 9, 6, 60, 20, 20, 12, 10, 12, 80, 2, 10_000];
        assert_eq!(Demo::value_variants().len(), counts.len());
        for (&demo, count) in Demo::value_variants().iter().zip(counts) {
            let original = demo.build(42, None);
            assert_eq!(original.len(), count, "{demo:?}");
            assert_eq!(demo.build(42, Some(0)).len(), 0);
            let grown = demo.build(42, Some(85));
            let replay = demo.build(42, Some(85));
            assert_eq!(grown.len(), 85);
            assert_eq!(grown.x, replay.x);
            assert_eq!(grown.p, replay.p);
            assert_eq!(grown.kind, replay.kind);
            if demo != Demo::Plasma {
                assert_eq!(grown.x[..count], original.x);
                assert_eq!(grown.p[..count], original.p);
            }
        }
    }
}
