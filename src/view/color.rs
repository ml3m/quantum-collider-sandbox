//! The scale used to shade a frame also supplies the legend and its inverse ticks.
use collider::{catalog::species, sim::World};
use glam::Vec3;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    Species,
    Speed,
    Kinetic,
    Charge,
    Count,
    Density,
    Mass,
}

impl Quantity {
    pub(super) fn value(self, w: &World, i: usize) -> f64 {
        match self {
            Self::Species => 0.,
            Self::Speed => w.velocity(i).length(),
            Self::Kinetic => w.kinetic(i),
            Self::Charge => species(w.kind[i]).charge,
            Self::Count | Self::Density => 1.,
            Self::Mass => species(w.kind[i]).mass,
        }
    }

    pub(super) fn label(self, voxels: bool) -> &'static str {
        match self {
            Self::Species => "Species",
            Self::Speed => "Speed · L/T",
            Self::Kinetic if voxels => "K / cell · reduced units · log",
            Self::Kinetic => "K · reduced units · log",
            Self::Charge if voxels => "Net charge · e / cell",
            Self::Charge => "Charge · e",
            Self::Mass => "Proton masses / cell · log",
            Self::Count => "Particles / cell · log",
            Self::Density => "Number density · 1/L³ · log",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Scale {
    pub(super) quantity: Quantity,
    peak: f64,
    log_peak: f64,
    zero_range: bool,
}

impl Scale {
    pub fn new(quantity: Quantity, values: impl Iterator<Item = f64>) -> Self {
        let floor = match quantity {
            Quantity::Count => 8.,
            Quantity::Charge => 1.,
            _ => 0.,
        };
        let values: Vec<_> = values.filter(|v| v.is_finite()).map(f64::abs).collect();
        let zero_range = values.iter().all(|&v| v == 0.)
            && !matches!(quantity, Quantity::Count | Quantity::Charge);
        let peak = values.into_iter().fold(floor, f64::max);
        let peak = if peak == 0. { 1. } else { peak };
        Self {
            quantity,
            peak,
            log_peak: peak.ln_1p(),
            zero_range,
        }
    }

    pub fn particles(w: &World, quantity: Quantity, photons: bool) -> Self {
        if quantity == Quantity::Species {
            return Self::new(quantity, std::iter::empty());
        }
        let values = (0..w.len())
            .filter(|&i| photons || w.kind[i] != collider::catalog::PHOTON)
            .map(|i| quantity.value(w, i));
        Self::new(quantity, values)
    }

    pub fn particle(self, w: &World, i: usize) -> [f32; 3] {
        if self.quantity == Quantity::Species {
            species(w.kind[i]).color
        } else {
            self.color(self.quantity.value(w, i))
        }
    }

    fn normalize(self, value: f64) -> f64 {
        match self.quantity {
            Quantity::Charge => 0.5 + 0.5 * value / self.peak,
            Quantity::Speed => value / self.peak,
            _ => value.ln_1p() / self.log_peak,
        }
    }

    pub fn tick(self, t: f64) -> f64 {
        if self.zero_range {
            return 0.;
        }
        match self.quantity {
            Quantity::Charge => (2. * t - 1.) * self.peak,
            Quantity::Speed => t * self.peak,
            _ => (t * self.log_peak).exp_m1(),
        }
    }

    pub fn color(self, value: f64) -> [f32; 3] {
        self.ramp(self.normalize(value) as f32)
    }

    pub fn ramp(self, t: f32) -> [f32; 3] {
        // Sampled viridis for magnitudes. Equal and opposite charges share
        // the same distance from the pale neutral midpoint.
        let stops = if self.quantity == Quantity::Charge {
            [
                [32, 126, 251],
                [77, 182, 247],
                [227, 238, 245],
                [255, 168, 81],
                [248, 76, 54],
            ]
        } else {
            [
                [68, 1, 84],
                [59, 82, 139],
                [33, 145, 140],
                [94, 201, 98],
                [253, 231, 37],
            ]
        };
        let x = t.clamp(0., 1.) * 4.;
        let i = (x as usize).min(3);
        let stop = |j: usize| Vec3::from_array(stops[j].map(|c| c as f32 / 255.));
        stop(i).lerp(stop(i + 1), x - i as f32).to_array()
    }
}
