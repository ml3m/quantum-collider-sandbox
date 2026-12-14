//! Local relativistic reactions. All energies and invariant masses in this
//! module are expressed in momentum units (E/c and M c, respectively).

use crate::catalog::{ELECTRON, PHOTON, PI_MINUS, PI_PLUS, PI_ZERO, POSITRON, species};
use crate::sim::C;
use glam::DVec3;
#[cfg(test)]
use rand::rngs::SmallRng;
use rand::{Rng, distr::Open01, seq::SliceRandom};
use std::f64::consts::TAU;

fn mc(kind: usize) -> f64 {
    species(kind).mass * C
}

fn threshold(kinds: &[usize]) -> f64 {
    kinds.iter().map(|&k| mc(k)).sum()
}

fn numbers(kinds: &[usize]) -> (f64, i8, i8) {
    let mut totals = (0., 0, 0);
    for &k in kinds {
        let s = species(k);
        totals.0 += s.charge;
        totals.1 += s.baryon_num;
        totals.2 += s.lepton_num;
    }
    totals
}

/// Draw from the conditional distribution over open channels only.
fn choose<'a, T: AsRef<[usize]>>(
    incoming: &[usize],
    mass: f64,
    channels: &'a [(f64, T)],
    rng: &mut impl Rng,
) -> Option<&'a [usize]> {
    let conserved = numbers(incoming);
    let open = channels.iter().filter_map(|(weight, ids)| {
        let ids = ids.as_ref();
        ((2..=5).contains(&ids.len())
            && *weight > 0.0
            && threshold(ids) <= mass
            && numbers(ids) == conserved)
            .then_some((*weight, ids))
    });
    let total: f64 = open.clone().map(|(w, _)| w).sum();
    let draw = rng.random::<f64>() * total;
    let mut cumulative = 0.0;
    for (weight, ids) in open {
        cumulative += weight;
        if draw < cumulative {
            return Some(ids);
        }
    }
    None
}

fn direction(rng: &mut impl Rng) -> DVec3 {
    let z: f64 = rng.random_range(-1.0..1.0);
    let r = (1.0 - z * z).sqrt();
    let (sin, cos) = (TAU * rng.random::<f64>()).sin_cos();
    DVec3::new(r * cos, r * sin, z)
}

/// Split the current cluster into one daughter and a recoiling cluster,
/// finishing with a two-body split into the last two real daughters.
fn products(mut mass: f64, mut p: DVec3, ids: &[usize], rng: &mut impl Rng) -> Vec<(usize, DVec3)> {
    let mut result = Vec::with_capacity(ids.len());
    for (i, &kind) in ids[..ids.len() - 1].iter().enumerate() {
        let m = mc(kind);
        let rest = &ids[i + 1..];
        let mut recoil = threshold(rest);
        if rest.len() > 1 {
            recoil += rng.sample::<f64, _>(Open01) * (mass - m - recoil).max(0.0);
        }

        // Factored two-body momentum avoids subtracting two large squares
        // near threshold. Roundoff at threshold can give a tiny negative.
        let sum = (m + recoil) / mass;
        let diff = (m - recoil) / mass;
        let q = 0.5
            * mass
            * ((1. - sum) * (1. + sum) * (1. - diff) * (1. + diff))
                .max(0.)
                .sqrt();
        let local = direction(rng) * q;
        // Boost via the cluster four-momentum, without evaluating 1 - beta^2.
        let energy = mass.hypot(p.length());
        let lab = local + p * ((m.hypot(q) + local.dot(p) / (energy + mass)) / mass);
        result.push((kind, lab));
        p -= lab;
        mass = recoil;
    }
    result.push((ids[ids.len() - 1], p));
    result
}

/// Sample a decay over a lab-frame time step using the parent's proper lifetime.
pub fn decay(kind: usize, p: DVec3, dt: f64, rng: &mut impl Rng) -> Option<Vec<(usize, DVec3)>> {
    let s = species(kind);
    let mass = mc(kind);
    if s.decays.is_empty() || mass == 0.0 || dt <= 0.0 || dt.is_nan() || !p.is_finite() {
        return None;
    }
    let gamma = mass.hypot(p.length()) / mass;
    let probability = -(-dt / gamma / s.lifetime).exp_m1();
    if rng.random::<f64>() >= probability {
        return None;
    }
    let ids = choose(&[kind], mass, &s.decays, rng)?;
    Some(products(mass, p, ids, rng))
}

// Weights count permutations of each neutral combination of pion charges.
const FOUR_PIONS: &[(f64, &[usize])] = &[
    (1., &[PI_ZERO; 4]),
    (12., &[PI_PLUS, PI_MINUS, PI_ZERO, PI_ZERO]),
    (6., &[PI_PLUS, PI_MINUS, PI_PLUS, PI_MINUS]),
];
const FIVE_PIONS: &[(f64, &[usize])] = &[
    (1., &[PI_ZERO; 5]),
    (20., &[PI_PLUS, PI_MINUS, PI_ZERO, PI_ZERO, PI_ZERO]),
    (30., &[PI_PLUS, PI_MINUS, PI_PLUS, PI_MINUS, PI_ZERO]),
];

/// Try a collision of an already selected pair, in either order. `None` leaves
/// both inputs intact and allows the caller to try elastic scattering.
pub fn collide(
    a: usize,
    b: usize,
    pa: DVec3,
    pb: DVec3,
    rng: &mut impl Rng,
) -> Option<Vec<(usize, DVec3)>> {
    let s = species(a);
    if s.anti_id != Some(b) {
        return None;
    }
    let channels: &[(f64, &[usize])] = match a {
        PHOTON => &[(1., &[ELECTRON, POSITRON])],
        PI_PLUS | PI_MINUS => FOUR_PIONS,
        _ if s.lepton_num != 0 => &[(1., &[PHOTON, PHOTON])],
        _ if s.baryon_num != 0 => FIVE_PIONS,
        _ => return None,
    };

    let (ma, mb) = (mc(a), mc(b));
    let (ea, eb) = (ma.hypot(pa.length()), mb.hypot(pb.length()));
    if ea == 0. || eb == 0. {
        return None;
    }
    // Equivalent to (ea + eb)^2 - |pa + pb|^2, but retains the rest masses
    // of fast co-moving particles and resolves almost parallel photon beams.
    let relative = pa / ea - pb / eb;
    let mass =
        ((ea + eb) * (ma * ma / ea + mb * mb / eb) + ea * eb * relative.length_squared()).sqrt();
    if !mass.is_finite() || mass <= 0.0 {
        return None;
    }
    let ids = choose(&[a, b], mass, channels, rng)?;
    if ids.len() > 2 {
        let mut shuffled = ids.to_vec();
        shuffled.shuffle(rng);
        Some(products(mass, pa + pb, &shuffled, rng))
    } else {
        Some(products(mass, pa + pb, ids, rng))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{ANTINEUTRON, ANTIPROTON, GLUON, NEUTRON, NUM_PARTICLES, PROTON};
    use rand::SeedableRng;

    fn assert_conserved(before: &[(usize, DVec3)], after: &[(usize, DVec3)]) {
        let totals = |particles: &[(usize, DVec3)]| {
            let mut p = DVec3::ZERO;
            let mut energy = 0.0;
            let mut ids = Vec::new();
            for &(kind, momentum) in particles {
                p += momentum;
                energy += (momentum.length_squared() * C.powi(2)
                    + species(kind).mass.powi(2) * C.powi(4))
                .sqrt();
                ids.push(kind);
            }
            (numbers(&ids), p, energy)
        };
        let (n, p, e) = totals(before);
        let (n2, p2, e2) = totals(after);
        assert_eq!(n, n2);
        assert!((p - p2).length() * C < 1e-11 * e, "{p} vs {p2}");
        assert!((e - e2).abs() < 1e-11 * e, "{e} vs {e2}");
    }

    #[test]
    fn every_open_decay_channel_conserves_at_rest_and_in_flight() {
        let mut rng = SmallRng::seed_from_u64(7);
        let mut count = 0;
        for k in 0..NUM_PARTICLES {
            let s = species(k);
            let mass = mc(k);
            if k == GLUON || s.decays.is_empty() {
                assert!(decay(k, DVec3::X, f64::INFINITY, &mut rng).is_none());
                continue;
            }
            for channel in &s.decays {
                // Isolate even the rarest branches so each gets exercised.
                let ids = choose(&[k], mass, std::slice::from_ref(channel), &mut rng).unwrap();
                for p in [DVec3::ZERO, DVec3::new(4., -15., 8.) * mass] {
                    let children = products(mass, p, ids, &mut rng);
                    assert_conserved(&[(k, p)], &children);
                }
                count += 1;
            }
        }
        assert_eq!(count, 82);
    }

    #[test]
    fn muon_decay_probability_uses_proper_time() {
        let mut rng = SmallRng::seed_from_u64(8);
        let tau = species(2).lifetime;
        assert!(decay(2, DVec3::ZERO, 0., &mut rng).is_none());
        for gamma in [1.0_f64, 10.0] {
            let p = DVec3::Z * mc(2) * (gamma * gamma - 1.0).sqrt();
            let n = (0..10_000)
                .filter(|_| decay(2, p, tau, &mut rng).is_some())
                .count();
            let expected = 1. - (-1. / gamma).exp();
            assert!((n as f64 / 10_000. - expected).abs() < 0.02);
        }
    }

    #[test]
    fn unphysical_channels_are_excluded_before_sampling() {
        let channels = [
            (1., [ELECTRON, PHOTON]),   // charge
            (1., [6, PHOTON]),          // lepton number
            (1., [NEUTRON, PHOTON]),    // baryon number
            (1., [PROTON, ANTIPROTON]), // threshold
            (0.001, [ELECTRON, POSITRON]),
        ];
        let mut rng = SmallRng::seed_from_u64(12);
        for _ in 0..100 {
            assert_eq!(
                choose(&[PHOTON, PHOTON], 40., &channels, &mut rng).unwrap(),
                [ELECTRON, POSITRON]
            );
        }
    }

    #[test]
    fn annihilation_and_pion_production_conserve_in_both_orders() {
        let mut rng = SmallRng::seed_from_u64(42);
        for (a, b, n) in [
            (ELECTRON, POSITRON, 2),
            (2, 3, 2),
            (4, 5, 2),
            (6, 7, 2),
            (PROTON, ANTIPROTON, 5),
            (NEUTRON, ANTINEUTRON, 5),
            (PI_PLUS, PI_MINUS, 4),
        ] {
            for (i, j) in [(a, b), (b, a)] {
                for _ in 0..64 {
                    let pa = DVec3::new(85., 4., -10.);
                    let pb = DVec3::new(-4., 12., 0.);
                    let out = collide(i, j, pa, pb, &mut rng).unwrap();
                    assert_eq!(out.len(), n);
                    assert_conserved(&[(i, pa), (j, pb)], &out);
                    if n == 2 {
                        assert!(out.iter().all(|&(k, _)| k == PHOTON));
                    } else {
                        assert!(
                            out.iter()
                                .all(|&(k, _)| matches!(k, PI_ZERO | PI_PLUS | PI_MINUS))
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn photon_pair_threshold_depends_on_invariant_energy() {
        let mut rng = SmallRng::seed_from_u64(15);
        let mut pair = |a, b| collide(PHOTON, PHOTON, a, b, &mut rng);
        let p = DVec3::X * mc(ELECTRON);
        assert!(pair(p, -0.999 * p).is_none());
        assert!(pair(100. * p, 200. * p).is_none());
        assert!(pair(DVec3::ZERO, p).is_none());
        let out = pair(p, -p).unwrap();
        assert_eq!(out, [(ELECTRON, DVec3::ZERO), (POSITRON, DVec3::ZERO)]);
        let a = 1e8 * DVec3::X;
        let b = a + 0.1 * DVec3::Y;
        let out = pair(a, b).unwrap();
        assert_conserved(&[(PHOTON, a), (PHOTON, b)], &out);
    }

    #[test]
    fn low_energy_pion_pair_has_only_neutral_products_or_no_reaction() {
        let mut rng = SmallRng::seed_from_u64(29);
        let fast = 200. * DVec3::Z;
        assert!(collide(PI_PLUS, PI_MINUS, fast, fast, &mut rng).is_none());
        assert!(collide(PI_PLUS, PI_PLUS, fast, -fast, &mut rng).is_none());
        let energy = 2. * mc(PI_ZERO) + 0.01;
        let p = (energy.powi(2) - mc(PI_PLUS).powi(2)).sqrt() * DVec3::Y;
        let out = collide(PI_PLUS, PI_MINUS, p, -p, &mut rng).unwrap();
        assert!(out.iter().all(|&(kind, _)| kind == PI_ZERO));
        assert_conserved(&[(PI_PLUS, p), (PI_MINUS, -p)], &out);
    }
}
