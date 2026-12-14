use std::collections::HashMap;

use collider::{catalog::PHOTON, density::cell, sim::World};
use glam::{Mat3, UVec3, Vec3};

use super::{Instance, Quantity, Scale};

/// A half-open interval of whole bins shared by the slice controls, geometry
/// and picking. The box's outermost positive face belongs to the last bin.
#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub n: u32,
    pub axis: usize,
    pub start: u32,
    pub end: u32,
    pub step: f64,
    half: f64,
}

impl Grid {
    pub(super) fn new(half: f64, n: u32, axis: usize, fraction: f32, single: bool) -> Self {
        let n = n.clamp(1, 1024);
        let end = (fraction.clamp(0., 1.) * n as f32).ceil() as u32;
        Self {
            n,
            axis: axis.min(2),
            start: if single { end.saturating_sub(1) } else { 0 },
            end,
            step: 2. * half / f64::from(n),
            half,
        }
    }

    pub fn face(self, layer: u32) -> f64 {
        f64::from(layer) * self.step - self.half
    }

    pub(super) fn contains(self, p: glam::DVec3) -> bool {
        if self.start == 0 && self.end == self.n {
            return p.is_finite();
        }
        p.is_finite()
            && self.end > 0
            && p.abs().max_element() <= self.half
            && (self.start == 0 || p[self.axis] >= self.face(self.start))
            && (self.end == self.n || p[self.axis] < self.face(self.end))
    }

    pub(super) fn clip(self, a: Vec3, b: Vec3) -> Option<(Vec3, Vec3)> {
        if self.end == 0 {
            return None;
        }
        if self.start == 0 && self.end == self.n {
            return Some((a, b));
        }
        let (x, y) = (a[self.axis], b[self.axis]);
        let mut first = 0_f32;
        let mut last = 1_f32;
        for (layer, lower) in [(self.start, true), (self.end, false)] {
            if layer == 0 || layer == self.n {
                continue;
            }
            let plane = self.face(layer) as f32;
            let (inside_a, inside_b) = ((x >= plane) == lower, (y >= plane) == lower);
            match (inside_a, inside_b) {
                (false, false) => return None,
                (false, true) => first = (plane - x) / (y - x),
                (true, false) => last = (plane - x) / (y - x),
                _ => (),
            }
        }
        (first < last).then(|| (a.lerp(b, first), a.lerp(b, last)))
    }

    pub(super) fn outline(self, out: &mut Vec<Instance>) {
        let normal = Vec3::AXES[self.axis];
        let u = Vec3::AXES[(self.axis + 1) % 3] * self.half as f32;
        let v = Vec3::AXES[(self.axis + 2) % 3] * self.half as f32;
        for layer in [self.start, self.end] {
            if layer == 0 || layer == self.n {
                continue;
            }
            let origin = normal * self.face(layer) as f32;
            for (along, across) in [(u, v), (v, u)] {
                for side in [-1., 1.] {
                    let mid = origin + across * side;
                    out.push(Instance::line(
                        mid - along,
                        mid + along,
                        [0.31, 0.95, 0.96],
                        0.86,
                        1.4,
                    ));
                }
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Density {
    cells: HashMap<u32, f64>,
}

impl Density {
    pub fn build(
        &mut self,
        w: &World,
        grid: Grid,
        photons: bool,
        quantity: Quantity,
        out: &mut Vec<Instance>,
    ) -> Scale {
        self.cells.clear();
        let n = grid.n;
        for (i, &x) in w.x.iter().enumerate() {
            if !photons && w.kind[i] == PHOTON {
                continue;
            }
            if let Some(key) = cell(x, grid.half, n) {
                *self.cells.entry(key).or_default() += quantity.value(w, i);
            }
        }
        if quantity == Quantity::Density {
            let volume = grid.step.powi(3);
            for count in self.cells.values_mut() {
                *count /= volume;
            }
        }
        // Measure the full population first so cuts never rescale the colors.
        let scale = Scale::new(quantity, self.cells.values().copied());
        for (&key, &value) in &self.cells {
            let index = UVec3::new(key % n, key / n % n, key / (n * n));
            if !(grid.start..grid.end).contains(&index[grid.axis]) {
                continue;
            }
            let center = (index.as_vec3() + Vec3::splat(0.5)) * grid.step as f32
                - Vec3::splat(grid.half as f32);
            out.push(Instance::object(
                center,
                grid.step as f32 * 0.49,
                scale.color(value),
            ));
        }
        scale
    }
}

/// Composite the three front faces of each occupied cell back to front.
/// Sorting is only needed for the optional transparent volume pass.
pub(super) fn composite(cells: &mut [Instance], rotation: Mat3, opacity: f32) {
    let axis = rotation.row(2);
    for cell in cells.iter_mut() {
        cell.end[0] = axis.dot(Vec3::from_array(cell.pos));
        cell.rgba[3] = (opacity * 255.).round() as u8;
    }
    cells.sort_unstable_by(|a, b| {
        a.end[0].total_cmp(&b.end[0]).then_with(|| {
            a.pos
                .partial_cmp(&b.pos)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
}
