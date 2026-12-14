use crate::{Args, sample, stamp, view::View};
use anyhow::Result;
use clap::ValueEnum;
use collider::{
    catalog::{NUM_PARTICLES, PROTON_MASS_MEV, species},
    demo::Demo,
    events,
    sim::{Stats, World},
};
use eframe::egui::{self, Color32, DragValue, Key, RichText, Slider, Ui};
use glam::DVec3;
use std::{fs::File, path::Path, time::Instant};

mod parameters;
use egui_dock::{DockArea, DockState, NodeIndex, TabViewer};
const AQUA: Color32 = Color32::from_rgb(111, 199, 246);
const GOLD: Color32 = Color32::from_rgb(255, 191, 103);

#[derive(Copy, Clone, Debug, Hash)]
enum Tab {
    Physics,
    Rendering,
    Source,
    Measurements,
    Inspector,
    Controls,
}
fn workspace() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Physics, Tab::Rendering, Tab::Source]);
    let tree = dock.main_surface_mut();
    let [_, lower] = tree.split_below(
        NodeIndex::root(),
        0.55,
        vec![Tab::Measurements, Tab::Inspector],
    );
    let [_, help] = tree.split_below(lower, 0.8, vec![Tab::Controls]);
    tree[help].set_collapsed(true);
    dock
}
impl TabViewer for App {
    type Tab = Tab;
    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(*tab)
    }
    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        format!("{tab:?}").into()
    }
    fn is_closeable(&self, _: &Tab) -> bool {
        false
    }
    fn scroll_bars(&self, _: &Tab) -> [bool; 2] {
        [false, true]
    }
    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        ui.take_available_width();
        match tab {
            Tab::Physics => {
                let n = self.w.len();
                parameters::physics(ui, &mut self.w.cfg, &mut self.steps, n)
            }
            Tab::Rendering => parameters::rendering(ui, &mut self.view, &self.w),
            Tab::Source => self.source(ui),
            Tab::Measurements => self.monitor(ui),
            Tab::Inspector => self.inspector(ui),
            Tab::Controls => {
                egui::Grid::new("keys").show(ui, |ui| {
                    for (key, label) in [
                        ("Space", "Pause / resume"),
                        ("R", "Reset experiment"),
                        ("1–9, 0", "Load preset"),
                        ("H", "Hide or show workspace"),
                        ("Drag / wheel", "Orbit / zoom"),
                        ("Tab / P", "Next particle / pin"),
                        ("T / F / Y", "Trails / flashes / photons"),
                        ("B", "Central mass"),
                        ("G / C", "Beam / inject pair"),
                        ("E", "Export snapshot"),
                        ("Esc", "Quit"),
                    ] {
                        ui.monospace(key);
                        ui.label(label);
                        ui.end_row();
                    }
                });
            }
        }
    }
}

fn write_png(path: &Path, image: &egui::ColorImage) -> Result<()> {
    let mut encoder = png::Encoder::new(
        File::create_new(path)?,
        image.width() as u32,
        image.height() as u32,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(
        &image
            .pixels
            .iter()
            .flat_map(|p| p.to_array())
            .collect::<Vec<_>>(),
    )?;
    Ok(())
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(path) = self
            .args
            .screenshot
            .as_deref()
            .or_else(|| self.capture.as_deref().map(Path::new))
        {
            if let Some(img) = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            }) {
                self.message = match write_png(path, &img) {
                    Ok(()) => format!("Saved {}", path.display()),
                    Err(e) => e.to_string(),
                };
                self.capture = None;
                if self.args.screenshot.is_some() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            } else if self.frames == 3 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            }
            ctx.request_repaint();
        }
        let elapsed = self.last.elapsed().as_secs_f32();
        self.last = Instant::now();
        self.fps = 0.92 * self.fps + 0.08 / elapsed.max(0.001);
        if self.frames == 0 {
            self.measure();
        }
        self.frames += 1;
        if !ctx.egui_wants_keyboard_input() {
            let key = |k| ctx.input(|i| i.key_pressed(k));
            if key(Key::H) {
                self.clean = !self.clean;
            }
            if key(Key::Escape) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close)
            }
            if key(Key::Space) {
                self.paused = !self.paused
            }
            if key(Key::R) {
                self.reset(None)
            }
            if key(Key::C) {
                self.pair()
            }
            if key(Key::G) {
                self.gun = !self.gun
            }
            if key(Key::T) {
                self.view.trails = !self.view.trails
            }
            if key(Key::F) {
                self.view.flashes = !self.view.flashes
            }
            if key(Key::Y) {
                self.view.photons = !self.view.photons
            }
            if key(Key::E) {
                self.export()
            }
            if key(Key::Tab) {
                self.next()
            }
            if key(Key::P)
                && let Some(i) = self.index()
            {
                self.w.frozen[i] = !self.w.frozen[i]
            }
            if key(Key::B) {
                self.w.cfg.gm = if self.w.cfg.gm == 0. { 200. } else { 0. }
            }
            for (i, k) in [
                Key::Num1,
                Key::Num2,
                Key::Num3,
                Key::Num4,
                Key::Num5,
                Key::Num6,
                Key::Num7,
                Key::Num8,
                Key::Num9,
                Key::Num0,
            ]
            .into_iter()
            .enumerate()
            {
                if key(k) {
                    self.reset(Some(Demo::value_variants()[i]))
                }
            }
        }
        if !self.paused {
            if self.gun {
                self.budget += self.rate * f64::from(elapsed.min(0.1));
                while self.budget >= 1. {
                    self.spawn(1);
                    self.budget -= 1.;
                }
            }
            let t = Instant::now();
            for _ in 0..self.steps {
                if let Err(e) = self.w.try_step() {
                    self.paused = true;
                    self.message = e.to_string();
                    break;
                }
            }
            self.ms = t.elapsed().as_secs_f64() * 1000. / self.steps as f64;
            if self.frames.is_multiple_of(5) {
                self.measure()
            }
            ctx.request_repaint();
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        if !self.clean {
            egui::Panel::top("transport").show_inside(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Open…").clicked()
                        && let Some(path) = rfd::FileDialog::new()
                            .add_filter("Particle events", &["csv", "h5", "hdf5"])
                            .pick_file()
                    {
                        match events::load(&path, usize::MAX, 1., self.args.seed) {
                            Ok(w) => {
                                self.args.data = Some(path);
                                self.args.demo = None;
                                self.args.scale = 1.;
                                self.args.particles = None;
                                self.origin = true;
                                self.preset = None;
                                self.replace(w);
                                self.paused = true;
                            }
                            Err(e) => self.message = format!("{e:#}"),
                        }
                    }
                    if ui.button("Export").clicked() {
                        self.export()
                    }
                    ui.separator();
                    egui::ComboBox::from_id_salt("preset")
                        .selected_text(self.preset.map_or("Imported event", Demo::name))
                        .show_ui(ui, |ui| {
                            for &d in Demo::value_variants() {
                                if ui
                                    .selectable_label(self.preset == Some(d), d.name())
                                    .clicked()
                                {
                                    self.reset(Some(d))
                                }
                            }
                        });
                    if ui
                        .button(if self.paused { "Run" } else { "Pause" })
                        .clicked()
                    {
                        self.paused = !self.paused;
                        self.measure();
                    }
                    if ui.button("Step").clicked() {
                        self.paused = true;
                        match self.w.try_step() {
                            Ok(()) => self.measure(),
                            Err(e) => self.message = e.to_string(),
                        }
                    }
                    if ui.button("Reset").clicked() {
                        self.reset(None)
                    }
                    ui.separator();
                    if ui
                        .selectable_value(&mut self.view.voxels, false, "Particles")
                        .changed()
                    {
                        self.frame_scene();
                    }
                    if ui
                        .selectable_value(&mut self.view.voxels, true, "Voxels")
                        .changed()
                    {
                        self.frame_scene();
                    }
                    if !self.view.voxels
                        && ui
                            .toggle_value(&mut self.view.cinematic, "Cinematic")
                            .changed()
                    {
                        self.frame_scene();
                    }
                    if ui
                        .button("Layout")
                        .on_hover_text("Restore default dock layout")
                        .clicked()
                    {
                        self.dock = Some(workspace());
                    }
                    if ui.button("Hide UI").on_hover_text("H to restore").clicked() {
                        self.clean = true;
                    }
                    if ui.button("Capture").clicked() {
                        let path = format!("collider-{}.png", stamp());
                        self.capture = Some(path);
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::Screenshot(
                                Default::default(),
                            ));
                    }
                });
            });
            egui::Panel::bottom("status").show_inside(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.colored_label(
                        if self.paused { GOLD } else { AQUA },
                        if self.paused { "PAUSED" } else { "RUNNING" },
                    );
                    ui.monospace(format!(
                        "N {}    step {}    t {:.5}    {:.2} ms/step    {:.0} fps",
                        self.w.len(),
                        self.w.steps,
                        self.w.time,
                        self.ms,
                        self.fps
                    ));
                    ui.separator();
                    if self.message.is_empty() {
                        ui.small("Drag to orbit    Scroll to zoom    H to hide UI");
                    } else {
                        ui.colored_label(GOLD, &self.message);
                    }
                });
            });
            egui::Panel::left("workspace")
                .frame(egui::Frame::NONE)
                .default_size((ui.available_width() * 0.31).clamp(340., 415.))
                .size_range(340.0..=(ui.available_width() * 0.55).clamp(340., 820.))
                .show_inside(ui, |ui| {
                    let mut dock = self.dock.take().unwrap();
                    let cfg = self.w.cfg;
                    DockArea::new(&mut dock)
                        .style(egui_dock::Style::from_egui(ui.style()))
                        .show_leaf_close_all_buttons(false)
                        .show_close_buttons(false)
                        .show_inside(ui, self);
                    self.dock = Some(dock);
                    if self.paused && cfg != self.w.cfg {
                        self.measure();
                    }
                });
        }
        let (rect, r) = ui.allocate_exact_size(ui.available_size(), egui::Sense::drag());
        if r.dragged() {
            self.view.yaw += r.drag_delta().x * 0.008;
            self.view.pitch = (self.view.pitch + r.drag_delta().y * 0.008).clamp(-1.57, 1.57);
        }
        if r.hovered() {
            self.view.zoom = (self.view.zoom
                * (ui.input(|i| i.smooth_scroll_delta.y) * 0.003).exp())
            .clamp(0.25, 12.);
        }
        self.view.paint(ui, rect, &self.w, self.index());
    }
}

pub fn run(args: Args, mut w: World, log: Option<File>) -> Result<()> {
    if let Some(path) = &args.screenshot {
        anyhow::ensure!(!path.exists(), "screenshot file already exists");
    }
    let options = eframe::NativeOptions {
        depth_buffer: 32,
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1320., 840.])
            .with_min_inner_size([760., 500.]),
        ..Default::default()
    };
    let shot = args.screenshot.clone();
    eframe::run_native(
        "Quantum Collider Sandbox",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            cc.egui_ctx.global_style_mut(|s| {
                s.spacing.item_spacing = egui::vec2(7., 5.);
                s.spacing.button_padding = egui::vec2(8., 4.);
                s.visuals.selection.bg_fill = Color32::from_rgb(12, 91, 134);
            });
            let rs = cc.wgpu_render_state.as_ref().ok_or("wgpu unavailable")?;
            eprintln!("Graphics adapter: {}", rs.adapter.get_info().name);
            let mut view = View::new(rs);
            view.voxels = args.voxels;
            view.resolution = args.bins;
            let n = w.len();
            view.cinematic = !args.ortho && n < 2500;
            view.trails = n <= 4096;
            let paused = args.screenshot.is_some();
            let preset = args.demo.or_else(|| {
                if args.data.is_some() {
                    None
                } else if args.particles.is_some() {
                    Some(Demo::Plasma)
                } else {
                    Some(Demo::Default)
                }
            });
            let mut history = vec![];
            if let Some(steps) = args.steps {
                let stride = steps.div_ceil(180).max(1);
                for i in 0..steps {
                    if i % stride == 0 {
                        view.record(&w);
                        history.push(w.try_stats()?.row());
                    }
                    w.try_step()?;
                }
            }
            let clean = args.clean;
            let mut app = App {
                w,
                view,
                args,
                log,
                paused,
                preset,
                origin: true,
                history,
                stats: Stats::default(),
                last: Instant::now(),
                ms: 0.,
                fps: 0.,
                dock: Some(workspace()),
                steps: if n > 2000 { 1 } else { 6 },
                selected: None,
                count: n,
                kind: 26,
                speed: 6.,
                gun: false,
                rate: 5.,
                budget: 0.,
                message: String::new(),
                frames: 0,
                clean,
                capture: None,
                metric: 0,
            };
            app.frame_scene();
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    if let Some(p) = shot {
        anyhow::ensure!(p.exists(), "frame capture failed");
    }
    Ok(())
}
struct App {
    w: World,
    view: View,
    args: Args,
    log: Option<File>,
    paused: bool,
    preset: Option<Demo>,
    origin: bool,
    history: Vec<[f64; 5]>,
    stats: Stats,
    last: Instant,
    ms: f64,
    fps: f32,
    dock: Option<DockState<Tab>>,
    steps: u32,
    selected: Option<u64>,
    count: usize,
    kind: usize,
    speed: f64,
    gun: bool,
    rate: f64,
    budget: f64,
    message: String,
    frames: usize,
    clean: bool,
    capture: Option<String>,
    metric: usize,
}
fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(text).strong().color(AQUA).size(12.));
}
impl App {
    fn frame_scene(&mut self) {
        self.view.zoom = if self.view.cinematic && !self.view.voxels {
            match self.preset {
                Some(Demo::Cluster) => 4.2,
                Some(Demo::Gas) => 1.55,
                Some(Demo::Default | Demo::Cyclotron | Demo::Minimal) => 2.6,
                _ => 1.75,
            }
        } else {
            1.
        };
    }
    fn reset(&mut self, demo: Option<Demo>) {
        let w = if let Some(d) = demo {
            self.preset = Some(d);
            self.origin = false;
            d.build(self.args.seed, None)
        } else if self.origin {
            match self.args.initial() {
                Ok(w) => w,
                Err(e) => {
                    self.message = e.to_string();
                    return;
                }
            }
        } else {
            self.preset.unwrap().build(self.args.seed, None)
        };
        self.replace(w);
    }
    fn replace(&mut self, w: World) {
        self.w = w;
        self.count = self.w.len();
        self.history.clear();
        self.selected = None;
        self.gun = false;
        self.steps = if self.count > 2000 { 1 } else { 6 };
        self.view.reset();
        self.view.cinematic = !self.args.ortho && self.count < 2500;
        self.view.trails = self.count <= 4096;
        self.frame_scene();
        self.message.clear();
        self.measure();
    }
    fn measure(&mut self) {
        match sample(&mut self.w, &mut self.log) {
            Ok(s) => {
                self.stats = s;
                if self.history.len() >= 8192 {
                    self.history.drain(..1024);
                }
                self.history.push(s.row());
            }
            Err(e) => {
                self.paused = true;
                self.message = e.to_string();
            }
        }
    }
    fn export(&mut self) {
        let ext = if cfg!(feature = "hdf5") { "h5" } else { "csv" };
        let path = format!("data/exports/state_{}.{ext}", stamp());
        self.measure();
        self.message = match std::fs::create_dir_all("data/exports")
            .map_err(anyhow::Error::from)
            .and_then(|_| events::save(Path::new(&path), &self.w, &self.history))
        {
            Ok(()) => format!("Saved {path}"),
            Err(e) => e.to_string(),
        };
    }
    fn index(&self) -> Option<usize> {
        let id = self.selected?;
        self.w.id.iter().position(|&k| k == id)
    }
    fn next(&mut self) {
        if !self.w.is_empty() {
            self.selected = Some(self.w.id[self.index().map_or(0, |i| (i + 1) % self.w.len())]);
        }
    }
    fn pair(&mut self) {
        let x = DVec3::X * self.w.cfg.half.min(6.) * 0.8;
        self.w.add(26, -x, DVec3::X * 6.);
        self.w.add(27, x, -DVec3::X * 6.);
    }
    fn spawn(&mut self, n: usize) {
        for i in 0..n {
            let a = i as f64 * 2.4;
            let r = (i as f64).sqrt() * 0.26;
            self.w.add(
                self.kind,
                DVec3::new(-0.65 * self.w.cfg.half, r * a.sin(), r * a.cos()),
                DVec3::X * self.speed,
            );
        }
    }
    fn source(&mut self, ui: &mut Ui) {
        heading(ui, "POPULATION");
        ui.horizontal(|ui| {
            ui.add(
                DragValue::new(&mut self.count)
                    .range(0..=2_000_000)
                    .speed(10),
            );
            if ui.button("Resize").clicked() {
                self.w.resize(self.count);
                self.measure();
            }
        });
        ui.small("Adds alternating protons and antiprotons in the current box. Resizing changes density.");
        if ui.button("New plasma at fixed density").clicked() {
            self.args.particles = Some(self.count.max(1));
            self.args.data = None;
            self.args.demo = Some(Demo::Plasma);
            self.preset = self.args.demo;
            self.origin = true;
            self.reset(None);
        }
        heading(ui, "PARTICLE SOURCE");
        egui::ComboBox::from_id_salt("kind")
            .selected_text(&species(self.kind).name)
            .show_ui(ui, |ui| {
                for k in 0..NUM_PARTICLES {
                    ui.selectable_value(&mut self.kind, k, &species(k).name);
                }
            });
        ui.add(Slider::new(&mut self.speed, 0.0..=29.9).text("Speed"));
        ui.horizontal(|ui| {
            if ui.button("Single").clicked() {
                self.spawn(1)
            }
            if ui.button("Burst ×20").clicked() {
                self.spawn(20)
            }
        });
        ui.checkbox(&mut self.gun, "Continuous beam   G");
        ui.add(Slider::new(&mut self.rate, 1.0..=60.).text("Per second"));
        if ui.button("Proton / antiproton pair   C").clicked() {
            self.pair()
        }
    }
    fn monitor(&mut self, ui: &mut Ui) {
        let s = self.stats;
        let e = self.w.events;
        ui.horizontal(|ui| {
            for (i, label) in ["Kinetic", "Potential", "K + U", "Δ(K + U)"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.metric, i, label);
            }
        });
        let base = self.history.first().map_or(0., |p| p[2] + p[3]);
        let curve = egui_plot::PlotPoints::from_iter(self.history.iter().map(|p| {
            [
                p[0],
                match self.metric {
                    0 => p[2],
                    1 => p[3],
                    2 => p[2] + p[3],
                    _ => p[2] + p[3] - base,
                },
            ]
        }));
        egui_plot::Plot::new(("energy", self.metric))
            .height(145.)
            .x_axis_label("Simulation time")
            .y_axis_label("Energy")
            .show(ui, |plot| {
                plot.line(egui_plot::Line::new("Energy", curve).color(AQUA))
            });
        egui::Grid::new("stats").spacing([18., 6.]).show(ui, |ui| {
            for (key, val) in [
                ("Kinetic", s.kinetic),
                ("Potential", s.potential),
                ("K + U", s.energy()),
                ("|Momentum|", s.momentum.length()),
                ("Net charge", s.charge),
                ("Peak speed", s.max_speed),
            ] {
                ui.label(key);
                ui.monospace(format!("{val:.5}"));
                ui.end_row();
            }
        });
        ui.monospace(format!("Pairs {}   Rebuilds {}", s.pairs, s.rebuilds));
        ui.label(format!(
            "Elastic {}   Decays {}\nAnnihilation {}   Inelastic {}\nDetected {}   Captured {}",
            e.elastic, e.decays, e.annihilations, e.inelastic, e.hits, e.captures
        ));
    }
    fn inspector(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button("Next   Tab").clicked() {
                self.next()
            }
            if ui.button("Clear").clicked() {
                self.selected = None
            }
        });
        if let Some(i) = self.index() {
            let t = species(self.w.kind[i]);
            ui.strong(format!("#{}   {}   PDG {}", self.w.id[i], t.name, t.pdg));
            ui.label(format!(
                "m {:.4} MeV/c²   q {:+}\nSpin {}   B {}   L {}   S {}",
                t.mass * PROTON_MASS_MEV,
                t.charge,
                t.spin,
                t.baryon_num,
                t.lepton_num,
                t.strangeness
            ));
            ui.monospace(format!(
                "x {:.2}\nv {:.2}\nKE {:.5}",
                self.w.x[i],
                self.w.velocity(i),
                self.w.kinetic(i)
            ));
            ui.checkbox(&mut self.w.frozen[i], "Hold position   P");
        }
        heading(ui, "SPECIES");
        let mut counts = [0usize; NUM_PARTICLES];
        for &k in &self.w.kind {
            counts[k] += 1;
        }
        for (k, n) in counts.into_iter().enumerate().filter(|(_, n)| *n != 0) {
            let s = species(k);
            let [r, g, b] = s.color.map(|v| (v * 255.) as u8);
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::Vec2::splat(12.), egui::Sense::hover());
                ui.painter()
                    .circle_filled(rect.center(), 4.5, Color32::from_rgb(r, g, b));
                if ui
                    .selectable_label(false, format!("{}   {n}", s.name))
                    .clicked()
                {
                    self.selected = self
                        .w
                        .kind
                        .iter()
                        .position(|&t| t == k)
                        .map(|i| self.w.id[i]);
                }
            });
        }
    }
}
