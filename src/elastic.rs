use crate::sim::C;
use glam::DVec3;

/// Elastic impulse for two massive particles. With unit `n` pointing from B
/// to A, `j > 0` means approach. Add `j * n` to A and subtract it from B.
///
/// Write e = energy / C and q = p · n. The impulse leaves each particle's
/// e² - q² = (m C)² + |p × n|² unchanged. If A gains (d, j) and B loses
/// (d, j), subtracting their two invariance equations gives E d = Q j,
/// where E and Q are the pair totals. Substitution into A's equation gives
/// the nontrivial root j = 2 E (ea qb - eb qa) / (E² - Q²).
pub(crate) fn impulse(pa: DVec3, pb: DVec3, ma: f64, mb: f64, n: DVec3) -> f64 {
    let qa = pa.dot(n);
    let qb = pb.dot(n);
    let q = qa + qb;
    let s = q.signum();

    // Use r = e - s q_i so the determinant is ra qb - rb qa and the
    // denominator is (E + |Q|)(ra + rb). Rationalize the small difference
    // before rounding can erase it, even when E and |Q| round identically.
    let components = |p: DVec3, m: f64, qi: f64| {
        let transverse2 = (m * C).powi(2) + p.cross(n).length_squared();
        let e = (transverse2 + qi * qi).sqrt();
        let r = if s * qi > 0. {
            transverse2 / (e + s * qi)
        } else {
            e - s * qi
        };
        (e, r)
    };
    let (ea, ra) = components(pa, ma, qa);
    let (eb, rb) = components(pb, mb, qb);
    let e = ea + eb;
    (2. * e / (e + q.abs())) * ((ra * qb - rb * qa) / (ra + rb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collinear_neutrinos_exchange_momenta() {
        let m = 1e-6 / 938.272_088_16;
        let pa = 4. * DVec3::X;
        let pb = 2. * DVec3::X;
        let n = -DVec3::X;
        let j = impulse(pa, pb, m, m, n);
        assert!(j.is_finite() && j > 0.);
        assert!((pa + j * n).distance(pb) < 1e-14);
        assert!((pb - j * n).distance(pa) < 1e-14);
        assert_eq!(impulse(pa, pb, m, m, -n), -j);
        assert_eq!(impulse(pa, pb, 2. * m, m, n), 0.);
    }

    #[test]
    fn oblique_contact_conserves_energy_and_reverses_approach() {
        let pa = DVec3::new(-20., 3., -4.);
        let pb = DVec3::new(7., 12., 5.);
        let (ma, mb) = (0.1, 1.);
        let n = DVec3::new(2., 1., 2.).normalize();
        let j = impulse(pa, pb, ma, mb, n);
        assert!(j > 0.);
        let a = pa + j * n;
        let b = pb - j * n;
        let energy = |p: DVec3, m: f64| C * p.length().hypot(m * C);
        let before = energy(pa, ma) + energy(pb, mb);
        let after = energy(a, ma) + energy(b, mb);
        assert!((after - before).abs() < 1e-14 * before);
        assert!((a + b).distance(pa + pb) < 1e-14);
        assert!((impulse(a, b, ma, mb, n) + j).abs() < 1e-14 * j);
    }
}
