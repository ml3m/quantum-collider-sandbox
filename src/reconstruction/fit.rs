use super::Hit;
use anyhow::{Result, ensure};
use glam::{DMat2, DVec2, DVec3};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct Track {
    pub event: u64,
    pub track: u64,
    pub charge_e: Option<i8>,
    pub center_mm: DVec2,
    pub radius_mm: f64,
    pub pt_gev: Option<f64>,
    pub momentum_gev: Option<DVec3>,
    pub beam_dca_mm: f64,
    pub beam_z_mm: Option<f64>,
    pub radial_rms_mm: f64,
    pub z_rms_mm: f64,
    pub residuals: Vec<Residual>,
}

#[derive(Serialize)]
pub(super) struct Residual {
    pub layer: u64,
    pub radial_mm: f64,
    pub z_mm: f64,
}

fn outer(u: DVec2) -> DMat2 {
    DMat2::from_cols(u * u.x, u * u.y)
}

fn circle(hits: &[Hit]) -> Result<(DVec2, f64)> {
    let n = hits.len() as f64;
    let mean = hits.iter().map(Hit::xy).sum::<DVec2>() / n;
    let scale = hits
        .iter()
        .map(|h| h.xy().distance(mean))
        .fold(0., f64::max);
    ensure!(scale > 0. && scale.is_finite(), "no transverse extent");
    let points: Vec<_> = hits.iter().map(|h| (h.xy() - mean) / scale).collect();

    // Algebraic seed in centered, dimensionless coordinates.
    let mut normal = DMat2::ZERO;
    let mut rhs = DVec2::ZERO;
    for &u in &points {
        normal += outer(u);
        rhs += u * u.length_squared();
    }
    let trace = normal.x_axis.x + normal.y_axis.y;
    ensure!(
        normal.determinant() > 1e-12 * trace * trace,
        "unresolved curvature"
    );
    let mut center = normal.inverse() * rhs * 0.5;

    // For fixed center the least-squares radius is the mean distance. Eliminate
    // it and take Gauss-Newton steps on the two remaining parameters.
    let evaluate = |c: DVec2| {
        let r = points.iter().map(|u| c.distance(*u)).sum::<f64>() / n;
        let loss = points
            .iter()
            .map(|u| (c.distance(*u) - r).powi(2))
            .sum::<f64>();
        (r, loss)
    };
    let (mut radius, mut loss) = evaluate(center);
    for _ in 0..12 {
        let direction = |u: &DVec2| (center - *u).normalize_or_zero();
        let avg = points.iter().map(direction).sum::<DVec2>() / n;
        let mut hessian = DMat2::ZERO;
        let mut gradient = DVec2::ZERO;
        for u in &points {
            let jac = direction(u) - avg;
            hessian += outer(jac);
            gradient += jac * (center.distance(*u) - radius);
        }
        if hessian.determinant() <= 0. {
            break;
        }
        let mut step = hessian.inverse() * gradient;
        if step.length() <= 1e-13 * radius {
            break;
        }
        let mut improved = false;
        for _ in 0..8 {
            let (r, next) = evaluate(center - step);
            if next < loss {
                center -= step;
                (radius, loss) = (r, next);
                improved = true;
                break;
            }
            step *= 0.5;
        }
        if !improved {
            break;
        }
    }
    ensure!(radius > 0. && radius.is_finite(), "unresolved curvature");
    let center = mean + center * scale;
    let radius = radius * scale;
    ensure!(
        center.is_finite() && radius.is_finite() && radius > 0.,
        "circle fit overflow"
    );
    Ok((center, radius))
}

fn angle(from: DVec2, to: DVec2) -> f64 {
    from.perp_dot(to).atan2(from.dot(to))
}

pub(super) fn fit(hits: &mut [Hit], bz: f64) -> Result<Track> {
    ensure!(hits.len() >= 3, "fewer than three hits");
    hits.sort_by(|a, b| a.time.total_cmp(&b.time));
    let first = &hits[0];
    let (center, radius) = circle(hits)?;
    let start = first.xy() - center;
    let mut arc = vec![0.];
    let mut turn = 0.;
    for pair in hits.windows(2) {
        ensure!(pair[0].time < pair[1].time, "ambiguous hit times");
        let delta = angle(pair[0].xy() - center, pair[1].xy() - center);
        ensure!(
            delta.abs() > 1e-12
                && delta.abs() < std::f64::consts::PI - 1e-12
                && (turn == 0. || delta * turn > 0.),
            "ambiguous turn"
        );
        turn += delta;
        arc.push(turn.abs() * radius);
    }
    let h = turn.signum();
    let n = hits.len() as f64;
    let s_mean = arc.iter().sum::<f64>() / n;
    let z_mean = hits.iter().map(|p| p.z).sum::<f64>() / n;
    let mut ss = 0.;
    let mut sz = 0.;
    for (hit, s) in hits.iter().zip(&arc) {
        ss += (s - s_mean).powi(2);
        sz += (s - s_mean) * (hit.z - z_mean);
    }
    let slope = sz / ss;
    let z = |s: f64| z_mean + slope * (s - s_mean);
    let mut radial_sq = 0.;
    let mut z_sq = 0.;
    let mut residuals = Vec::with_capacity(hits.len());
    for (hit, s) in hits.iter().zip(arc) {
        let radial_mm = hit.xy().distance(center) - radius;
        let z_mm = hit.z - z(s);
        radial_sq += radial_mm.powi(2);
        z_sq += z_mm.powi(2);
        residuals.push(Residual {
            layer: hit.layer,
            radial_mm,
            z_mm,
        });
    }

    // Use the closest approach to the beam on the branch nearest the first
    // hit. A concentric circle has no preferred approach or vertex z.
    let d = center.length();
    let (radial, beam_z_mm) = if d > 1e-12 * radius {
        let approach = -center / d;
        let mut delta = angle(start, approach);
        if h * delta > 0. {
            delta -= h * std::f64::consts::TAU;
        }
        let beam_z = z(h * radius * delta);
        // The nearest point to the beam is not necessarily on the upstream
        // branch (a loop can circle past the beam). The local tangent there
        // is the correct production momentum direction.
        (approach, Some(beam_z))
    } else {
        (start.normalize(), None)
    };
    let pt_gev = (bz != 0.).then_some(0.000_299_792_458 * bz.abs() * radius);
    let momentum_gev = pt_gev.map(|pt| (radial.perp() * h).extend(slope) * pt);
    ensure!(
        pt_gev.is_none_or(|pt| pt > 0. && pt.is_finite())
            && momentum_gev.is_none_or(|p| p.length_squared().is_finite())
            && radial_sq.is_finite()
            && z_sq.is_finite()
            && d.is_finite()
            && beam_z_mm.is_none_or(|v| (v * v).is_finite()),
        "track fit overflow"
    );
    Ok(Track {
        event: first.event,
        track: first.track,
        charge_e: (bz != 0.).then_some((-h * bz.signum()) as i8),
        center_mm: center,
        radius_mm: radius,
        pt_gev,
        momentum_gev,
        beam_dca_mm: (d - radius).abs(),
        beam_z_mm,
        radial_rms_mm: (radial_sq / n).sqrt(),
        z_rms_mm: (z_sq / n).sqrt(),
        residuals,
    })
}
