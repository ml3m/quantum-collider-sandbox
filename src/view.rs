//! Desktop particle and voxel viewport. Camera angles are radians. Zoom and
//! particle size are multipliers. Cinematic mode uses perspective projection.

mod color;
mod gpu;
mod overlay;
mod volume;

use std::collections::{HashMap, VecDeque};

use collider::{
    catalog::{PHOTON, species},
    sim::World,
};
pub use color::Quantity;
use color::Scale;
use eframe::{egui, egui_wgpu};
use glam::{Mat3, Vec3};
use gpu::{Camera, Instance, Renderer};
use volume::Density;
pub(crate) use volume::Grid;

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
    /// Fraction of layers to keep, starting at the negative axis face.
    pub slice: f32,
    pub axis: usize,
    pub single: bool,
    pub particle_color: Quantity,
    pub voxel_color: Quantity,
    pub opacity: f32,
    pub axes: bool,
    pub fields: bool,
    pub scale_bar: bool,
    pub legend: bool,
    renderer: Renderer,
    instances: Vec<Instance>,
    density: Density,
    history: History,
}

impl View {
    pub fn new(rs: &egui_wgpu::RenderState) -> Self {
        Self::with_renderer(Renderer::new(&rs.device, &rs.queue, rs.target_format))
    }

    pub fn offscreen() -> anyhow::Result<Self> {
        use egui_wgpu::wgpu;
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        Ok(Self::with_renderer(Renderer::new(
            &device,
            &queue,
            wgpu::TextureFormat::Rgba8Unorm,
        )))
    }

    fn with_renderer(renderer: Renderer) -> Self {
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
            axis: 2,
            single: false,
            particle_color: Quantity::Species,
            voxel_color: Quantity::Count,
            opacity: 1.,
            axes: false,
            fields: false,
            scale_bar: false,
            legend: true,
            renderer,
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
            self.history.sample(w, self.photons, None);
        }
    }

    pub(crate) fn grid(&self, w: &World) -> Grid {
        Grid::new(
            w.cfg.half,
            self.resolution,
            self.axis,
            self.slice,
            self.single,
        )
    }

    fn scene(&self, w: &World, rect: egui::Rect) -> Scene {
        let half = (w.cfg.half as f32).max(1e-6);
        let rotation = Mat3::from_rotation_x(self.pitch) * Mat3::from_rotation_y(self.yaw);
        let mut camera = Camera::new(rect.size(), half, rotation, self.zoom);
        if self.cinematic && !self.voxels {
            camera.cinematic = 1.;
        }
        Scene {
            half,
            rotation,
            camera,
            grid: self.grid(w),
            size: self.size,
            photons: self.photons,
        }
    }

    /// Pick the frontmost particle surface. Aggregated cells have no unique ID.
    pub fn pick(&self, w: &World, rect: egui::Rect, pos: egui::Pos2) -> Option<u64> {
        if self.voxels || !rect.is_positive() || !rect.is_finite() || !rect.contains(pos) {
            return None;
        }
        self.scene(w, rect).pick(w, pos - rect.center())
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
        let (callback, scene, scale) = self.prepare(rect, w, selected);
        ui.painter()
            .add(egui_wgpu::Callback::new_paint_callback(rect, callback));
        self.overlays(&ui.painter_at(rect), rect, w, &scene, scale);
    }

    pub fn clear_trails(&mut self) {
        self.history.clear();
    }

    pub fn render_png(
        &mut self,
        w: &World,
        path: &std::path::Path,
        uhd: bool,
    ) -> anyhow::Result<()> {
        let (width, height) = if uhd { (3840, 2160) } else { (1920, 1080) };
        let rect =
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width as f32, height as f32));
        let (frame, _, _) = self.prepare(rect, w, None);
        let bytes = self.renderer.read_frame(&frame, width, height)?;
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(std::fs::File::create_new(path)?),
            width,
            height,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&bytes)?;
        writer.finish()?;
        Ok(())
    }

    fn prepare(
        &mut self,
        rect: egui::Rect,
        w: &World,
        selected: Option<usize>,
    ) -> (gpu::Frame, Scene, Scale) {
        let scene = self.scene(w, rect);
        let Scene {
            half,
            rotation,
            camera,
            grid,
            ..
        } = scene;
        let cinematic = camera.cinematic > 0.;
        let point = camera.world_per_point;
        let items = &mut self.instances;
        items.clear();

        let mut selection = None;
        if let Some((center, radius)) = scene.attractor(w) {
            items.push(Instance::object(center, radius, [0.95, 0.54, 0.16]));
        }
        let mut scale = Scale::particles(
            w,
            if self.voxels {
                Quantity::Species
            } else {
                self.particle_color
            },
            self.photons,
        );
        if !self.voxels {
            for i in 0..w.len() {
                let Some((pos, radius)) = scene.particle(w, i) else {
                    continue;
                };
                let mut object = Instance::object(pos, radius, scale.particle(w, i));
                // The object pipeline uses the otherwise unused endpoint to
                // distinguish calibrated colors from glossy species shading.
                if scale.quantity != Quantity::Species {
                    object.end[0] = 1.;
                }
                items.push(object);
                if Some(i) == selected {
                    selection = Some((pos, radius));
                }
            }
        }
        let spheres = items.len() as u32;
        let transparent = self.voxels && !self.single && self.opacity < 1.;
        if self.voxels {
            scale = self
                .density
                .build(w, grid, self.photons, self.voxel_color, items);
            if transparent {
                volume::composite(&mut items[spheres as usize..], rotation, self.opacity);
            }
        }
        let solids = items.len() as u32;

        if !cinematic {
            box_edges(items, half, rotation);
        }
        grid.outline(items);
        if self.trails && !self.voxels {
            self.history.sample(w, self.photons, selected);
            self.history.draw(w, grid, scale, selected, items);
        } else {
            self.history.clear();
        }
        let lines = items.len() as u32;
        if self.flashes {
            for &(pos, remaining) in &w.flashes {
                if !grid.contains(pos) {
                    continue;
                }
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
        let callback = self
            .renderer
            .upload(camera, items, spheres, solids, lines, transparent);
        (callback, scene, scale)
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

struct Scene {
    half: f32,
    rotation: Mat3,
    camera: Camera,
    grid: Grid,
    size: f32,
    photons: bool,
}

impl Scene {
    fn attractor(&self, w: &World) -> Option<(Vec3, f32)> {
        (w.cfg.gm != 0. && self.grid.contains(w.cfg.center))
            .then(|| (w.cfg.center.as_vec3(), self.half * 0.034))
    }

    fn particle(&self, w: &World, i: usize) -> Option<(Vec3, f32)> {
        if (!self.photons && w.kind[i] == PHOTON) || !self.grid.contains(w.x[i]) {
            return None;
        }
        let r = species(w.kind[i]).radius as f32;
        let radius = if self.camera.cinematic > 0. {
            0.04 + 2.9 * r
        } else {
            0.085 + r
        };
        Some((
            w.x[i].as_vec3(),
            (radius * self.size).max(self.camera.world_per_point * 1.65),
        ))
    }

    fn pick(&self, w: &World, delta: egui::Vec2) -> Option<u64> {
        let q = Vec3::new(delta.x, -delta.y, 0.) * self.camera.world_per_point;
        let perspective = self.camera.cinematic > 0.;
        let eye = Vec3::Z * self.camera.distance;
        let (origin, ray) = if perspective {
            (eye, (q - eye).normalize())
        } else {
            (q, -Vec3::Z)
        };
        // Ray entry projected onto camera Z. Comparing surface depths, rather
        // than centers, agrees with the shader where unequal spheres overlap.
        let depth = |(x, radius): (Vec3, f32)| {
            let center = self.rotation * x;
            if perspective && eye.z - center.z <= eye.z * 0.02 {
                return None;
            }
            if !perspective && center.z.abs() > self.half * 2.5 {
                return None;
            }
            let rel = center - origin;
            let t = rel.dot(ray);
            let h2 = radius * radius - (rel - t * ray).length_squared();
            if h2 < 0. {
                return None;
            }
            let z = origin.z + (t - h2.sqrt()) * ray.z;
            (!perspective || eye.z - z > eye.z * 0.02).then_some(z)
        };
        let mut front = self
            .attractor(w)
            .and_then(depth)
            .unwrap_or(f32::NEG_INFINITY);
        let mut id = None;
        for i in 0..w.len() {
            if let Some(z) = self.particle(w, i).and_then(depth)
                && z >= front
            {
                front = z;
                id = Some(w.id[i]);
            }
        }
        id
    }
}

// Keep both the history and upload bounded in very large worlds.
const TRACKS: usize = 4096;
const SAMPLES: usize = 181;

#[derive(Default)]
struct History {
    time: Option<f64>,
    tracks: HashMap<u64, Track>,
    active: Vec<usize>,
}

struct Track {
    points: VecDeque<Vec3>,
    visible: bool,
}

impl History {
    fn clear(&mut self) {
        self.time = None;
        self.tracks.clear();
        self.active.clear();
    }

    fn sample(&mut self, w: &World, photons: bool, selected: Option<usize>) {
        if self.time.is_some_and(|time| w.time < time) {
            self.clear();
        }
        let sample = self.time != Some(w.time);
        self.time = Some(w.time);
        self.active.clear();
        // Visit the selection first so it always has a trail in a dense world.
        let selected = selected.filter(|&i| i < w.len());
        let indices = selected
            .into_iter()
            .chain((0..w.len()).filter(|i| Some(*i) != selected));
        for i in indices {
            if w.frozen[i] {
                continue;
            }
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
            self.active.push(i);
            if self.active.len() == TRACKS {
                break;
            }
        }
        self.tracks
            .retain(|_, track| std::mem::take(&mut track.visible));
    }

    fn draw(
        &self,
        w: &World,
        grid: Grid,
        scale: Scale,
        selected: Option<usize>,
        out: &mut Vec<Instance>,
    ) {
        for &i in &self.active {
            let track = &self.tracks[&w.id[i]].points;
            let color = scale.particle(w, i);
            let bright = selected == Some(i) && grid.contains(w.x[i]);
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
                let Some((from, to)) = grid.clip(from, to) else {
                    continue;
                };
                let fade = 1. - age as f32 / (SAMPLES - 1) as f32;
                out.push(Instance::line(
                    from,
                    to,
                    color,
                    fade * if bright { 1. } else { 0.82 },
                    // Negative widths select luminous trails in the line pass.
                    if bright { -2.6 } else { -1.6 },
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collider::{catalog::PROTON, sim::Config};
    use glam::DVec3;

    fn draw(history: &mut History, w: &World, lines: &mut Vec<Instance>) {
        history.sample(w, true, None);
        history.draw(
            w,
            Grid::new(w.cfg.half, 4, 2, 1., false),
            Scale::particles(w, Quantity::Species, true),
            None,
            lines,
        );
    }

    #[test]
    fn picking_respects_depth_photons_cuts_and_occlusion() {
        let mut w = World::new(Default::default(), 1);
        w.push(26, -Vec3::Z.as_dvec3(), Default::default());
        w.push(PHOTON, Vec3::Z.as_dvec3(), Vec3::X.as_dvec3());
        let half = w.cfg.half;
        for perspective in [0., 1.] {
            let mut camera = Camera::new(egui::vec2(800., 600.), half as f32, Mat3::IDENTITY, 1.);
            camera.cinematic = perspective;
            let mut s = Scene {
                half: half as f32,
                rotation: Mat3::IDENTITY,
                camera,
                grid: Grid::new(half, 10, 2, 1., false),
                size: 1.,
                photons: true,
            };
            w.cfg.gm = 0.;
            assert_eq!(s.pick(&w, egui::Vec2::ZERO), Some(w.id[1]));
            s.photons = false;
            assert_eq!(s.pick(&w, egui::Vec2::ZERO), Some(w.id[0]));
            w.cfg.gm = 1.;
            assert_eq!(s.pick(&w, egui::Vec2::ZERO), None);
            s.photons = true;
            s.grid = Grid::new(half, 10, 2, 0.5, false);
            assert_eq!(s.pick(&w, egui::Vec2::ZERO), Some(w.id[0]));
        }
    }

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
        let cut = |slice| Grid::new(w.cfg.half, 4, 2, slice, false);
        grid.build(&w, cut(1.), false, Quantity::Count, &mut cells);
        assert_eq!(cells.len(), 2);
        cells.sort_by(|a, b| a.pos[2].total_cmp(&b.pos[2]));
        assert_eq!(cells[0].pos, [-9.; 3]);
        assert_eq!(cells[1].pos, [9.; 3]);
        assert_ne!(cells[0].rgba, cells[1].rgba);
        let low = cells[0].rgba;
        cells.clear();
        grid.build(&w, cut(0.5), true, Quantity::Count, &mut cells);
        assert_eq!(cells.len(), 1);
        assert_eq!(cells[0].rgba, low);
        cells.clear();
        grid.build(&w, cut(0.), true, Quantity::Count, &mut cells);
        assert!(cells.is_empty());
        grid.build(&w, cut(1.), true, Quantity::Count, &mut cells);
        assert_eq!(cells.len(), 3);
    }

    #[test]
    fn trails_follow_ids_across_reordering_and_pause() {
        let mut w = World::new(Config::default(), 0);
        w.push(PROTON, DVec3::ZERO, DVec3::ZERO);
        w.push(PROTON, DVec3::X * 5., DVec3::ZERO);
        let mut history = History::default();
        let mut lines = vec![];
        draw(&mut history, &w, &mut lines);
        w.id.swap(0, 1);
        w.x.swap(0, 1);
        w.x[1] = DVec3::X;
        w.time = 1.;
        for _ in 0..2 * SAMPLES {
            lines.clear();
            draw(&mut history, &w, &mut lines);
        }
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].pos, [0.; 3]);
        assert_eq!(lines[0].end, [1., 0., 0.]);
        w.time = 0.;
        lines.clear();
        draw(&mut history, &w, &mut lines);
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
        draw(&mut history, &w, &mut lines);
        w.x[0].x = -11.;
        w.time = 1.;
        draw(&mut history, &w, &mut lines);
        assert!(lines.is_empty());
        w.x[0].x += 1.;
        w.time = 2.;
        draw(&mut history, &w, &mut lines);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].pos[0], -11.);
    }
}
