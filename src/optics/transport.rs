//! First-order maps about the design orbit. The longitudinal momentum error
//! is shared by both planes and remains constant along the line.

use anyhow::{Result, ensure};
use glam::{DMat2, DVec2};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Element {
    Drift {
        name: String,
        length_m: f64,
    },
    Quadrupole {
        name: String,
        length_m: f64,
        k1_per_m2: f64,
    },
    Bend {
        name: String,
        length_m: f64,
        angle_rad: f64,
    },
    /// A longitudinal field map sampled as piecewise constant slices.
    Field {
        name: String,
        length_m: f64,
        by_t: f64,
        gradient_t_per_m: f64,
    },
}

pub(super) struct Map {
    pub name: String,
    pub length_m: f64,
    pub field_t: f64,
    pub gradient_t_per_m: f64,
    pub x: DMat2,
    pub y: DMat2,
    pub dispersion: DVec2,
}

// Fundamental solutions of u'' + k u = 0 through a hard-edge element.
fn matrix(k: f64, length: f64) -> DMat2 {
    let q = k.abs().sqrt();
    let phase = q * length;
    let (s, c) = if k > 0.0 {
        (phase.sin() / q, phase.cos())
    } else if k < 0.0 {
        (phase.sinh() / q, phase.cosh())
    } else {
        (length, 1.0)
    };
    DMat2::from_cols(DVec2::new(c, -k * s), DVec2::new(s, c))
}

impl Element {
    pub fn transfer(self, rigidity: f64) -> Result<Map> {
        let (name, length_m, k1, angle) = match self {
            Self::Drift { name, length_m } => (name, length_m, 0.0, 0.0),
            Self::Quadrupole {
                name,
                length_m,
                k1_per_m2,
            } => (name, length_m, k1_per_m2, 0.0),
            Self::Bend {
                name,
                length_m,
                angle_rad,
            } => (name, length_m, 0.0, angle_rad),
            Self::Field {
                name,
                length_m,
                by_t,
                gradient_t_per_m,
            } => (
                name,
                length_m,
                gradient_t_per_m / rigidity,
                length_m * by_t / rigidity,
            ),
        };
        ensure!(!name.trim().is_empty(), "empty element name");
        ensure!(length_m > 0.0, "{name}: length_m must be positive");
        let h = angle / length_m;
        // Solve D'' + K D = h. Half-angle form avoids cancellation for weak fields.
        let k = k1 + h * h;
        let integral = if k == 0.0 {
            0.5 * length_m * length_m
        } else {
            let phase = 0.5 * k.abs().sqrt() * length_m;
            let s = if k > 0. { phase.sin() } else { phase.sinh() };
            2. * s.powi(2) / k.abs()
        };
        let field_t = h * rigidity;
        let gradient_t_per_m = k1 * rigidity;
        let x = matrix(k, length_m);
        let dispersion = h * DVec2::new(integral, x.y_axis.x);
        let y = matrix(-k1, length_m);
        ensure!(
            field_t.is_finite()
                && gradient_t_per_m.is_finite()
                && dispersion.is_finite()
                && x.is_finite()
                && y.is_finite(),
            "{name}: non-finite transfer or field"
        );
        Ok(Map {
            name,
            length_m,
            field_t,
            gradient_t_per_m,
            x,
            y,
            dispersion,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Plane {
    pub normalized_emittance_m_rad: f64,
    pub beta_m: f64,
    #[serde(default)]
    pub alpha: f64,
    #[serde(default)]
    pub position_m: f64,
    #[serde(default)]
    pub slope_rad: f64,
    #[serde(default)]
    pub dispersion_m: f64,
    #[serde(default)]
    pub dispersion_prime: f64,
}

pub(super) struct Envelope {
    centroid: DVec2,
    // Two independent unit-rms rays. Betatron covariance = basis * basis^T.
    basis: DMat2,
    dispersion: DVec2,
}

#[derive(Serialize)]
pub(super) struct Diagnostics {
    pub position_m: f64,
    pub slope_rad: f64,
    pub dispersion_m: f64,
    pub dispersion_prime: f64,
    pub sigma_m: f64,
    pub sigma_slope_rad: f64,
    pub intrinsic_emittance_m_rad: f64,
    pub projected_emittance_m_rad: f64,
}

impl Plane {
    pub fn launch(&self, beta_gamma: f64) -> Result<Envelope> {
        let emit = self.normalized_emittance_m_rad / beta_gamma;
        ensure!(
            emit > 0.0 && self.beta_m > 0.0,
            "emittance and beta_m must be positive"
        );
        let size = (emit * self.beta_m).sqrt();
        let slope = (emit / self.beta_m).sqrt();
        Ok(Envelope {
            centroid: DVec2::new(self.position_m, self.slope_rad),
            basis: DMat2::from_cols(
                DVec2::new(size, -self.alpha * slope),
                DVec2::new(0.0, slope),
            ),
            dispersion: DVec2::new(self.dispersion_m, self.dispersion_prime),
        })
    }
}

impl Envelope {
    pub fn advance(&mut self, matrix: DMat2, kick: DVec2, mean_delta: f64) {
        self.centroid = matrix * self.centroid + kick * mean_delta;
        self.basis = matrix * self.basis;
        self.dispersion = matrix * self.dispersion + kick;
    }

    pub fn diagnostics(&self, sigma_delta: f64) -> Result<Diagnostics> {
        let d = self.dispersion * sigma_delta;
        let a = self.basis.x_axis;
        let b = self.basis.y_axis;
        let sigma_m = a.x.hypot(b.x).hypot(d.x);
        let sigma_slope_rad = a.y.hypot(b.y).hypot(d.y);
        let intrinsic = a.perp_dot(b);
        // Cauchy-Binet for [a b d]. Avoid subtracting large, nearly equal
        // covariance products when dispersion dominates the beam size.
        let projected = intrinsic.hypot(a.perp_dot(d)).hypot(b.perp_dot(d));
        ensure!(
            self.centroid.is_finite()
                && self.dispersion.is_finite()
                && sigma_m.is_finite()
                && sigma_m > 0.0
                && intrinsic > 0.0
                && projected.is_finite(),
            "non-finite or singular beam envelope"
        );
        ensure!(
            self.centroid.y.abs() <= 0.1 && sigma_slope_rad <= 0.1,
            "mean or rms slope exceeds the 0.1 rad paraxial limit"
        );
        Ok(Diagnostics {
            position_m: self.centroid.x,
            slope_rad: self.centroid.y,
            dispersion_m: self.dispersion.x,
            dispersion_prime: self.dispersion.y,
            sigma_m,
            sigma_slope_rad,
            intrinsic_emittance_m_rad: intrinsic,
            projected_emittance_m_rad: projected,
        })
    }
}
