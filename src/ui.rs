use crate::{Args, sample, stamp, view::View};
use anyhow::Result;
use clap::ValueEnum;
use collider::{
    catalog::{NUM_PARTICLES, PROTON_MASS_MEV, species},
    demo::Demo,
    events,
    sim::{Config, Stats, World},
};
use eframe::egui::{self, Color32, DragValue, Key, RichText, Slider, Ui};
use glam::DVec3;
use std::{fs::File, path::Path, time::Instant};

const AQUA: Color32 = Color32::from_rgb(95, 227, 211);
const GOLD: Color32 = Color32::from_rgb(255, 191, 103);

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
        if let Some(path) = &self.args.screenshot {
            if let Some(img) = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            }) {
                if let Err(e) = write_png(path, &img) {
                    eprintln!("{e}");
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
                self.w.step();
            }
            self.ms = t.elapsed().as_secs_f64() * 1000. / self.steps as f64;
            if self.frames.is_multiple_of(5) {
                self.measure()
            }
            ctx.request_repaint();
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        egui::Panel::top("transport").show_inside(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("COLLIDER").strong().color(AQUA).size(17.));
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
                    self.w.step();
                    self.measure();
                }
                if ui.button("Reset").clicked() {
                    self.reset(None)
                }
                ui.separator();
                ui.selectable_value(&mut self.view.voxels, false, "Particles");
                ui.selectable_value(&mut self.view.voxels, true, "Voxels");
                ui.toggle_value(&mut self.show_stats, "Monitor");
                if ui.button("Export").clicked() {
                    self.export()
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
                ui.small("Drag to orbit    Scroll to zoom");
            });
        });
        egui::Panel::left("setup")
            .default_size(269.)
            .size_range(245.0..=400.)
            .show_inside(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.controls(ui));
            });
        if self.show_stats {
            egui::Panel::right("measurements")
                .default_size(225.)
                .size_range(202.0..=360.)
                .show_inside(ui, |ui| {
                    egui::ScrollArea::vertical().show(ui, |ui| self.monitor(ui));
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

pub fn run(args: Args, w: World, log: Option<File>) -> Result<()> {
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
                s.spacing.item_spacing = egui::vec2(8., 7.);
                s.spacing.button_padding = egui::vec2(9., 5.);
                s.visuals.panel_fill = Color32::from_rgb(17, 25, 39);
                s.visuals.widgets.inactive.bg_fill = Color32::from_rgb(36, 51, 73);
                s.visuals.widgets.inactive.weak_bg_fill = s.visuals.widgets.inactive.bg_fill;
                s.visuals.selection.bg_fill = Color32::from_rgb(20, 101, 106);
                s.visuals.override_text_color = Some(Color32::from_rgb(207, 220, 237));
            });
            let rs = cc.wgpu_render_state.as_ref().ok_or("wgpu unavailable")?;
            eprintln!("Graphics adapter: {}", rs.adapter.get_info().name);
            let mut view = View::new(rs);
            view.voxels = args.voxels;
            let n = w.len();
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
            Ok(Box::new(App {
                w,
                view,
                args,
                log,
                paused,
                preset,
                origin: true,
                history: vec![],
                stats: Stats::default(),
                last: Instant::now(),
                ms: 0.,
                fps: 0.,
                tab: 0,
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
                show_stats: true,
            }))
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
    tab: usize,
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
    show_stats: bool,
}
fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.);
    ui.label(RichText::new(text).strong().color(AQUA).size(12.));
}
fn vector(ui: &mut Ui, label: &str, v: &mut DVec3) {
    ui.horizontal(|ui| {
        ui.label(label);
        for i in 0..3 {
            ui.add(
                DragValue::new(&mut v[i])
                    .speed(0.01)
                    .prefix(["x ", "y ", "z "][i]),
            );
        }
    });
}
fn physics(ui: &mut Ui, c: &mut Config) {
    heading(ui, "PAIR POTENTIAL");
    ui.add(
        Slider::new(&mut c.coulomb, 0.0..=80.0)
            .logarithmic(true)
            .text("Coulomb"),
    );
    ui.add(
        Slider::new(&mut c.gravity, 0.0..=25.)
            .logarithmic(true)
            .text("Gravity"),
    );
    ui.add(Slider::new(&mut c.soft, 0.01..=2.).text("Softening"));
    ui.add(
        Slider::new(&mut c.cutoff, 0.1..=c.half * 3.5)
            .logarithmic(true)
            .text("Cutoff"),
    );
    ui.add(Slider::new(&mut c.strong, 0.0..=50.).text("Gaussian well"));
    if c.strong > 0. {
        ui.add(Slider::new(&mut c.range, 0.05..=3.).text("Well width"));
    }
    heading(ui, "EXTERNAL FIELDS");
    vector(ui, "E", &mut c.electric);
    vector(ui, "B", &mut c.magnetic);
    ui.add(Slider::new(&mut c.gm, 0.0..=600.).text("Central GM"));
    if c.gm > 0. {
        vector(ui, "At", &mut c.center);
    }
    ui.add(Slider::new(&mut c.drag, 0.0..=1.).text("Drag"));
    heading(ui, "DYNAMICS");
    ui.checkbox(&mut c.relativistic, "Relativistic kinematics");
    ui.checkbox(&mut c.elastic, "Elastic contacts");
    ui.add_enabled_ui(c.relativistic, |ui| {
        ui.checkbox(&mut c.reactions, "Reactions on contact");
        ui.checkbox(&mut c.decays, "Stochastic decays");
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(!c.periodic && !c.detector, "Reflect")
            .clicked()
        {
            c.periodic = false;
            c.detector = false;
        }
        if ui.selectable_label(c.periodic, "Periodic").clicked() {
            c.periodic = true;
            c.detector = false;
        }
        if ui.selectable_label(c.detector, "Detector").clicked() {
            c.detector = true;
            c.periodic = false;
        }
    });
    ui.label(format!(
        "Half-width {:.2}    Effective cutoff {:.2}",
        c.half,
        c.radius()
    ));
}
impl App {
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
        self.w = w;
        self.count = self.w.len();
        self.history.clear();
        self.selected = None;
        self.gun = false;
        self.steps = if self.count > 2000 { 1 } else { 6 };
        self.view.reset();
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
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, label) in ["Physics", "Source", "View"].iter().enumerate() {
                ui.selectable_value(&mut self.tab, i, *label);
            }
        });
        ui.separator();
        match self.tab {
            0 => physics(ui, &mut self.w.cfg),
            1 => self.source(ui),
            _ => {
                let v = &mut self.view;
                heading(ui, "CAMERA");
                ui.add(
                    Slider::new(&mut v.zoom, 0.25..=12.)
                        .logarithmic(true)
                        .text("Zoom"),
                );
                if ui.button("Reset view").clicked() {
                    v.reset();
                }
                heading(ui, "PARTICLES");
                ui.add(Slider::new(&mut v.size, 0.2..=5.).text("Radius scale"));
                ui.checkbox(&mut v.trails, "Trails   T");
                ui.checkbox(&mut v.flashes, "Flashes   F");
                ui.checkbox(&mut v.photons, "Photons   Y");
                heading(ui, "VOXEL DENSITY");
                ui.add(Slider::new(&mut v.resolution, 4..=160).text("Bins / axis"));
                ui.add(Slider::new(&mut v.slice, 0.01..=1.).text("Z fraction"));
                ui.small(
                    "Log particle count per bin. Blue = low, amber = high. Slice starts at −Z.",
                );
            }
        }
        ui.separator();
        heading(ui, "INTEGRATION");
        ui.add(
            Slider::new(&mut self.w.cfg.dt, 0.000001..=0.02)
                .logarithmic(true)
                .max_decimals(7)
                .text("Step dt"),
        );
        ui.add(Slider::new(&mut self.steps, 1..=32).text("Steps / frame"));
        if !self.message.is_empty() {
            ui.colored_label(GOLD, &self.message);
        }
    }
    fn monitor(&mut self, ui: &mut Ui) {
        let s = self.stats;
        let e = self.w.events;
        heading(ui, "MEASUREMENTS");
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
        heading(ui, "KINETIC ENERGY   /   RECENT");
        let points = &self.history[self.history.len().saturating_sub(200)..];
        let peak = points.iter().map(|r| r[2]).fold(1e-12, f64::max);
        let (r, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 50.), egui::Sense::hover());
        ui.painter()
            .rect_filled(r, 4., Color32::from_rgb(8, 14, 25));
        let graph = points
            .iter()
            .enumerate()
            .map(|(i, p)| {
                egui::pos2(
                    r.left() + i as f32 * r.width() / 199.,
                    r.bottom() - 3. - 44. * (p[2] / peak) as f32,
                )
            })
            .collect();
        ui.painter()
            .add(egui::Shape::line(graph, egui::Stroke::new(1.5_f32, AQUA)));
        ui.monospace(format!("Pairs {}   Rebuilds {}", s.pairs, s.rebuilds));
        ui.label(format!(
            "Elastic {}   Decays {}\nAnnihilation {}   Inelastic {}\nDetected {}   Captured {}",
            e.elastic, e.decays, e.annihilations, e.inelastic, e.hits, e.captures
        ));
        ui.separator();
        heading(ui, "INSPECTOR");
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
