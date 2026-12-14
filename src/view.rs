//! Desktop particle and number-density viewport. Camera angles are radians;
//! zoom and particle size are multipliers. The projection is orthographic.

mod gpu;

use std::collections::{HashMap, VecDeque};

use collider::{
    catalog::{PHOTON, species},
    sim::World,
};
use eframe::{egui, egui_wgpu};
use glam::{Mat3, UVec3, Vec3};
use gpu::{Camera, Instance, Renderer};

const YAW: f32 = -0.44;
const PITCH: f32 = 0.32;

pub struct View {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub size: f32,
    pub voxels: bool,
    pub cinematic: bool,
    pub trails: bool,
    pub flashes: bool,
    pub photons: bool,
    pub resolution: u32,
    /// Fraction of the voxel layers to show, starting at the -Z face.
    pub slice: f32,
    renderer: Renderer,
    instances: Vec<Instance>,
    density: Density,
    history: History,
}

impl View {
    pub fn new(rs: &egui_wgpu::RenderState) -> Self {
        Self {
            yaw: YAW,
            pitch: PITCH,
            zoom: 1.,
            size: 1.,
            voxels: false,
            cinematic: false,
            trails: true,
            flashes: true,
            photons: true,
            resolution: 32,
            slice: 1.,
            renderer: Renderer::new(rs),
            instances: Vec::new(),
            density: Density::default(),
            history: History::default(),
        }
    }

    pub fn reset(&mut self) {
        self.yaw = YAW;
        self.pitch = PITCH;
        self.zoom = 1.;
        self.history.clear();
    }

    pub fn record(&mut self, w: &World) {
        if self.trails && !self.voxels {
            self.instances.clear();
            self.history
                .draw(w, self.photons, None, &mut self.instances);
        }
    }
    pub fn paint(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        w: &World,
        selected: Option<usize>,
    ) {
        if !rect.is_positive() || !ui.is_rect_visible(rect) {
            return;
        }
        ui.painter()
            .rect_filled(rect, 0., egui::Color32::from_rgb(7, 12, 23));
        let half = (w.cfg.half as f32).max(1e-6);
        let rotation = Mat3::from_rotation_x(self.pitch) * Mat3::from_rotation_y(self.yaw);
        let mut camera = Camera::new(rect.size(), half, rotation, self.zoom);
        let cinematic = self.cinematic && !self.voxels;
        if cinematic {
            camera.cinematic = 1.;
        }
        let point = camera.world_per_point;
        let items = &mut self.instances;
        items.clear();

        let mut selection = None;
        if w.cfg.gm != 0. {
            items.push(Instance::object(
                w.cfg.center.as_vec3(),
                half * 0.034,
                [0.95, 0.54, 0.16],
            ));
        }
        if !self.voxels {
            for i in 0..w.len() {
                let s = species(w.kind[i]);
                if !self.photons && w.kind[i] == PHOTON {
                    continue;
                }
                let radius = ((if cinematic {
                    0.04 + 2.9 * s.radius as f32
                } else {
                    0.085 + s.radius as f32
                }) * self.size)
                    .max(point * 1.65);
                let pos = w.x[i].as_vec3();
                items.push(Instance::object(pos, radius, s.color));
                if Some(i) == selected {
                    selection = Some((pos, radius));
                }
            }
        }
        let spheres = items.len() as u32;
        if self.voxels {
            self.density
                .build(w, self.resolution, self.slice, self.photons, items);
        }
        let solids = items.len() as u32;

        if !cinematic {
            box_edges(items, half, rotation);
        }
        if self.trails && !self.voxels {
            self.history.draw(w, self.photons, selected, items);
        } else {
            self.history.clear();
        }
        let lines = items.len() as u32;
        if self.flashes {
            for &(pos, remaining) in &w.flashes {
                let life = remaining.clamp(0., 1.) as f32;
                let radius = (half * 0.1).max(18. * point) * (1.35 - 0.85 * life);
                let mut flash = Instance::object(pos.as_vec3(), radius, [1., 0.65, 0.22]);
                flash.rgba[3] = (life.sqrt() * 255.) as u8;
                items.push(flash);
            }
        }
        if let Some((pos, radius)) = selection {
            // Negative size selects the hollow marker in the effects pass.
            items.push(Instance::object(pos, -(radius + 7. * point), [0.9, 1., 1.]));
        }
        let callback = self.renderer.upload(camera, items, spheres, solids, lines);
        ui.painter()
            .add(egui_wgpu::Callback::new_paint_callback(rect, callback));
    }
}

fn box_edges(items: &mut Vec<Instance>, half: f32, rotation: Mat3) {
    for (dir, u, v) in [
        (Vec3::X, Vec3::Y, Vec3::Z),
        (Vec3::Y, Vec3::Z, Vec3::X),
        (Vec3::Z, Vec3::X, Vec3::Y),
    ] {
        for a in [-half, half] {
            for b in [-half, half] {
                let mid = u * a + v * b;
                let alpha = 0.56 + 0.18 * (rotation * mid).z / half;
                items.push(Instance::line(
                    mid - dir * half,
                    mid + dir * half,
                    [0.39, 0.57, 0.75],
                    alpha,
                    1.,
                ));
            }
        }
    }
}

#[derive(Default)]
struct Density {
    cells: HashMap<u32, u32>,
}

impl Density {
    fn build(
        &mut self,
        w: &World,
        resolution: u32,
        slice: f32,
        photons: bool,
        out: &mut Vec<Instance>,
    ) {
        // Sparse keys keep memory proportional to occupancy, even at high resolution.
        self.cells.clear();
        let n = resolution.clamp(1, 1024);
        let half = w.cfg.half;
        let step = 2. * half / f64::from(n);
        let mut peak = 0;
        for (&x, &kind) in w.x.iter().zip(&w.kind) {
            if (!photons && kind == PHOTON) || !x.is_finite() || x.abs().max_element() > half {
                continue;
            }
            // Include particles exactly on the positive boundary in the last bin.
            let Some(key) = collider::density::cell(x, half, n) else {
                continue;
            };
            let count = self.cells.entry(key).or_default();
            *count += 1;
            peak = peak.max(*count);
        }
        // Keep the color scale stable while the user cuts into the volume.
        let layers = (slice.clamp(0., 1.) * n as f32).ceil() as u32;
        let scale = (peak.max(8) as f32).ln_1p().recip();
        let step = step as f32;
        for (&key, &count) in &self.cells {
            let z = key / (n * n);
            if z >= layers {
                continue;
            }
            let index = UVec3::new(key % n, key / n % n, z);
            let center = (index.as_vec3() + Vec3::splat(0.5)) * step - Vec3::splat(half as f32);
            let t = (count as f32).ln_1p() * scale;
            out.push(Instance::object(center, step * 0.48, ramp(t)));
        }
    }
}

fn ramp(t: f32) -> [f32; 3] {
    const STOPS: [Vec3; 5] = [
        Vec3::new(0.23, 0.15, 0.68),
        Vec3::new(0.13, 0.48, 1.),
        Vec3::new(0.07, 0.91, 0.88),
        Vec3::new(1., 0.65, 0.21),
        Vec3::new(1., 0.98, 0.76),
    ];
    let x = t.clamp(0., 1.) * 4.;
    let i = (x as usize).min(3);
    STOPS[i].lerp(STOPS[i + 1], x - i as f32).to_array()
}

// Keep both the history and upload bounded in very large worlds.
const TRACKS: usize = 4096;
const SAMPLES: usize = 181;

#[derive(Default)]
struct History {
    time: Option<f64>,
    tracks: HashMap<u64, Track>,
}

struct Track {
    points: VecDeque<Vec3>,
    visible: bool,
}

impl History {
    fn clear(&mut self) {
        self.time = None;
        self.tracks.clear();
    }

    fn draw(&mut self, w: &World, photons: bool, selected: Option<usize>, out: &mut Vec<Instance>) {
        if self.time.is_some_and(|time| w.time < time) {
            self.clear();
        }
        let sample = self.time != Some(w.time);
        self.time = Some(w.time);
        let mut seen = 0;
        // Visit the selection first so it always has a trail in a dense world.
        let selected = selected.filter(|&i| i < w.len());
        let indices = selected
            .into_iter()
            .chain((0..w.len()).filter(|i| Some(*i) != selected));
        for i in indices {
            if w.frozen[i] {
                continue;
            }
            let s = species(w.kind[i]);
            if !photons && w.kind[i] == PHOTON {
                continue;
            }
            let entry = self.tracks.entry(w.id[i]).or_insert_with(|| Track {
                points: VecDeque::with_capacity(SAMPLES),
                visible: true,
            });
            entry.visible = true;
            let track = &mut entry.points;
            if sample || track.is_empty() {
                if track.len() == SAMPLES {
                    track.pop_front();
                }
                track.push_back(w.x[i].as_vec3());
            }
            let bright = selected == Some(i);
            for (age, (&to, &from)) in track
                .iter()
                .rev()
                .zip(track.iter().rev().skip(1))
                .enumerate()
            {
                if from == to
                    || (w.cfg.periodic && (to - from).abs().max_element() > w.cfg.half as f32)
                {
                    continue;
                }
                let fade = 1. - age as f32 / (SAMPLES - 1) as f32;
                out.push(Instance::line(
                    from,
                    to,
                    s.color,
                    fade * if bright { 0.95 } else { 0.68 },
                    if bright { 2.4 } else { 1.5 },
                ));
            }
            seen += 1;
            if seen == TRACKS {
                break;
            }
        }
        self.tracks
            .retain(|_, track| std::mem::take(&mut track.visible));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collider::{catalog::PROTON, sim::Config};
    use glam::DVec3;

    #[test]
    fn density_preserves_boundary_bins_and_colors_across_slices() {
        let mut w = World::new(Config::default(), 0);
        let corner = DVec3::splat(w.cfg.half);
        w.push(PROTON, -corner, DVec3::ZERO);
        w.push(PHOTON, DVec3::ZERO, DVec3::X);
        for _ in 0..20 {
            w.push(PROTON, corner, DVec3::ZERO);
        }
        let mut grid = Density::default();
        let mut cells = vec![];
        grid.build(&w, 4, 1., false, &mut cells);
        assert_eq!(cells.len(), 2);
        cells.sort_by(|a, b| a.pos[2].total_cmp(&b.pos[2]));
        assert_eq!(cells[0].pos, [-9.; 3]);
        assert_eq!(cells[1].pos, [9.; 3]);
        assert_ne!(cells[0].rgba, cells[1].rgba);
        let low = cells[0].rgba;
        cells.clear();
        grid.build(&w, 4, 0.5, true, &mut cells);
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].rgba, low);
        cells.clear();
        grid.build(&w, 4, 0., true, &mut cells);
        assert!(cells.is_empty());
        grid.build(&w, 4, 1., true, &mut cells);
        assert_eq!(cells.len(), 3);
    }

    #[test]
    fn trails_follow_ids_across_reordering_and_pause() {
        let mut w = World::new(Config::default(), 0);
        w.push(PROTON, DVec3::ZERO, DVec3::ZERO);
        w.push(PROTON, DVec3::X * 5., DVec3::ZERO);
        let mut history = History::default();
        let mut lines = vec![];
        history.draw(&w, true, None, &mut lines);
        w.id.swap(0, 1);
        w.x.swap(0, 1);
        w.x[1] = DVec3::X;
        w.time = 1.;
        for _ in 0..2 * SAMPLES {
            lines.clear();
            history.draw(&w, true, None, &mut lines);
        }
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].pos, [0.; 3]);
        assert_eq!(lines[0].end, [1., 0., 0.]);
        w.time = 0.;
        lines.clear();
        history.draw(&w, true, None, &mut lines);
        assert!(lines.is_empty());
    }

    #[test]
    fn periodic_trails_skip_the_wrap_but_resume_after_it() {
        let mut w = World::new(
            Config {
                periodic: true,
                ..Default::default()
            },
            0,
        );
        w.push(PROTON, DVec3::X * 11., DVec3::ZERO);
        let mut history = History::default();
        let mut lines = vec![];
        history.draw(&w, true, None, &mut lines);
        w.x[0].x = -11.;
        w.time = 1.;
        history.draw(&w, true, None, &mut lines);
        assert!(lines.is_empty());
        w.x[0].x += 1.;
        w.time = 2.;
        history.draw(&w, true, None, &mut lines);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].pos[0], -11.);
    }
}
