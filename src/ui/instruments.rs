//! Step-scheduled sources, particle editing and instantaneous diagnostics.

use super::{AQUA, GOLD, heading};
use anyhow::{Context, Result, ensure};
use collider::{
    catalog::{LIFETIME_SCALE, NUM_PARTICLES, PROTON, PROTON_MASS_MEV, species},
    sim::{C, World},
};
use eframe::egui::{self, ComboBox, DragValue, Ui};
use egui_plot::{Bar, BarChart, HoverPosition, Plot, PlotPoint, Points};
use glam::DVec3;
use rand::{Rng, SeedableRng, rngs::SmallRng};
use std::{f64::consts::TAU, fmt::Write};

#[derive(Default)]
pub(super) struct Instruments {
    beam: Beam,
    train: Option<Train>,
    source_note: String,
    draft: Option<Draft>,
    edit_note: String,
    analysis: Analysis,
    changed: bool,
}

fn number(value: &mut f64) -> DragValue<'_> {
    DragValue::new(value)
        .speed(0.005)
        .max_decimals(12)
        .update_while_editing(false)
        .custom_parser(|s| {
            s.trim()
                .replace('−', "-")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
        })
}

fn vector(ui: &mut Ui, label: &str, value: &mut DVec3) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding.x = 3.;
        ui.add_sized([66., 20.], egui::Label::new(label));
        ui.spacing_mut().interact_size.x = ((ui.available_width() - 6.) / 3.).floor().max(40.);
        for (i, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            ui.add(number(&mut value[i]).prefix(format!("{axis} ")))
                .on_hover_text(format!("{label} {axis} = {}", value[i]));
        }
    });
}

fn catalog(ui: &mut Ui, kind: &mut usize) {
    for k in 0..NUM_PARTICLES {
        let s = species(k);
        ui.selectable_value(kind, k, format!("{}  ·  PDG {}", s.name, s.pdg));
    }
}

#[derive(Clone, Copy)]
struct Beam {
    kind: usize,
    speed: f64,
    momentum: f64,
    origin: DVec3,
    axis: DVec3,
    radius: f64,
    angle: f64,
    count: usize,
    pulses: usize,
    interval: u64,
    seed: u32,
}

impl Default for Beam {
    fn default() -> Self {
        Self {
            kind: PROTON,
            speed: 6.,
            momentum: 1.,
            origin: -DVec3::X,
            axis: DVec3::X,
            radius: 0.5,
            angle: 2.,
            count: 20,
            pulses: 1,
            interval: 50,
            seed: 42,
        }
    }
}

struct Train {
    beam: Beam,
    rng: SmallRng,
    next: u64,
    remaining: usize,
    continuous: bool,
}

impl Beam {
    fn controls(&mut self, ui: &mut Ui, half: f64) {
        heading(ui, "INJECTION");
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("beam species")
                .selected_text(&species(self.kind).name)
                .show_ui(ui, |ui| catalog(ui, &mut self.kind));
            if species(self.kind).mass == 0. {
                ui.add(number(&mut self.momentum).prefix("|p| "))
                    .on_hover_text(
                        "Massless particles move at c. Set positive momentum in reduced units.",
                    );
            } else {
                ui.add(
                    number(&mut self.speed)
                        .prefix("Speed ")
                        .range(0.0..=C - 0.000001),
                )
                .on_hover_text("Speed in reduced units, c = 30");
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(DragValue::new(&mut self.seed).prefix("Seed "));
            ui.small("Advances after injection");
        });
        heading(ui, "BEAM GEOMETRY");
        vector(ui, "Origin", &mut self.origin);
        vector(ui, "Direction", &mut self.axis);
        ui.horizontal_wrapped(|ui| {
            if ui.button("From −X").clicked() {
                self.origin = DVec3::NEG_X * (0.65 * half);
                self.axis = DVec3::X;
            }
            if ui.button("Aim at center").clicked() {
                self.axis = (-self.origin).normalize_or(DVec3::X);
            }
            if ui.button("Reverse").clicked() {
                self.axis = -self.axis;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                number(&mut self.radius)
                    .prefix("Spot radius ")
                    .range(0.0..=half),
            )
            .on_hover_text("Uniform disk perpendicular to the beam axis");
            ui.add(
                number(&mut self.angle)
                    .speed(0.1)
                    .prefix("Cone ±")
                    .suffix("°")
                    .range(0.0..=180.0),
            )
            .on_hover_text("Half-angle in degrees. Uniform solid angle, 180° is isotropic.");
        });
        heading(ui, "PULSE TRAIN");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                DragValue::new(&mut self.count)
                    .prefix("Per pulse ")
                    .range(1..=4096),
            );
            ui.add(
                DragValue::new(&mut self.pulses)
                    .prefix("Pulses ")
                    .range(1..=1000),
            );
        });
        {
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    DragValue::new(&mut self.interval)
                        .prefix("Every ")
                        .suffix(" steps")
                        .range(1..=1_000_000),
                );
                ui.small("Pulse spacing · also used by continuous beam");
            });
        }
    }

    fn emit(self, w: &mut World, rng: &mut SmallRng) -> Result<()> {
        ensure!(
            (1..=4096).contains(&self.count) && w.len() + self.count <= 2_000_000,
            "Pulse exceeds the particle limit"
        );
        let axis = self
            .axis
            .try_normalize()
            .context("Enter a nonzero direction")?;
        let (u, v) = axis.any_orthonormal_pair();
        ensure!(
            self.origin.is_finite()
                && self.radius.is_finite()
                && self.radius >= 0.
                && (0.0..=180.0).contains(&self.angle),
            "Invalid beam geometry"
        );
        // Check the entire disk before adding anything, including oblique spots.
        for i in 0..3 {
            ensure!(
                self.origin[i].abs() + self.radius * u[i].hypot(v[i]) <= w.cfg.half,
                "The spot extends outside the box (±{})",
                w.cfg.half
            );
        }
        let massless = species(self.kind).mass == 0.;
        if massless {
            ensure!(
                self.momentum.is_finite()
                    && self.momentum > 0.
                    && (self.momentum * self.momentum).is_finite(),
                "Enter a positive, finite momentum"
            );
        } else {
            ensure!(
                (0.0..=C - 0.000001).contains(&self.speed),
                "Speed must be below c"
            );
        }
        let transverse = |azimuth: f64| {
            let (s, c) = azimuth.sin_cos();
            u * c + v * s
        };
        let cone = 1. - self.angle.to_radians().cos();
        for _ in 0..self.count {
            let r = self.radius * rng.random::<f64>().sqrt();
            let x = self.origin + r * transverse(TAU * rng.random::<f64>());
            let cos = 1. - cone * rng.random::<f64>();
            let direction =
                axis * cos + (1. - cos * cos).sqrt() * transverse(TAU * rng.random::<f64>());
            if massless {
                w.push(self.kind, x, direction * self.momentum);
            } else {
                w.add(self.kind, x, direction * self.speed);
            }
        }
        Ok(())
    }
}

impl Instruments {
    pub(super) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn start(&mut self, w: &mut World, beam: Beam) {
        self.schedule(w, beam, false);
    }

    pub(super) fn toggle(&mut self, w: &mut World) {
        if self.train.take().is_some() {
            self.source_note = "Source stopped".into();
        } else {
            self.schedule(
                w,
                Beam {
                    pulses: 1,
                    ..self.beam
                },
                true,
            );
        }
    }

    fn schedule(&mut self, w: &mut World, beam: Beam, continuous: bool) {
        if !(1..=1000).contains(&beam.pulses)
            || beam.count == 0
            || beam.count.saturating_mul(beam.pulses) > 2_000_000usize.saturating_sub(w.len())
        {
            self.source_note = "Train must fit within the 2,000,000 particle limit".into();
            return;
        }
        self.train = Some(Train {
            beam,
            rng: SmallRng::seed_from_u64(beam.seed.into()),
            next: w.steps,
            remaining: beam.pulses,
            continuous,
        });
        let before = w.len();
        self.tick(w);
        if w.len() > before {
            self.beam.seed = self.beam.seed.wrapping_add(1);
        }
    }

    pub(super) fn tick(&mut self, w: &mut World) {
        let Some(train) = &mut self.train else { return };
        if w.steps < train.next {
            return;
        }
        let b = train.beam;
        if let Err(e) = b.emit(w, &mut train.rng) {
            self.source_note = e.to_string();
            self.train = None;
            return;
        }
        self.changed = true;
        if !train.continuous {
            train.remaining -= 1;
        }
        self.source_note = format!(
            "Injected {} × {} at step {} · seed {}",
            b.count,
            species(b.kind).name,
            w.steps,
            b.seed
        );
        if train.remaining == 0 {
            self.train = None;
        } else {
            train.next = w.steps.saturating_add(b.interval);
        }
    }

    pub(super) fn source(&mut self, ui: &mut Ui, w: &mut World) {
        ui.add_enabled_ui(self.train.is_none(), |ui| {
            self.beam.controls(ui, w.cfg.half);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Inject one").on_hover_text("On axis at the origin").clicked() {
                    self.start(w, Beam { origin: DVec3::ZERO, count: 1, pulses: 1, angle: 0., radius: 0., ..self.beam });
                }
                if ui.button(if self.beam.pulses == 1 { "Fire pulse" } else { "Start train" }).clicked() {
                    self.start(w, self.beam);
                }
                if ui.button("Continuous  G").clicked() { self.toggle(w); }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Isotropic");
                for (label, count, radius) in [("Center ×1", 1, 0.), ("Burst ×20", 20, w.cfg.half.min(1.5))] {
                    if ui.button(label).on_hover_text("Random directions from a centered source, independent of beam geometry").clicked() {
                        self.start(w, Beam { origin: DVec3::ZERO, axis: DVec3::Z, radius, angle: 180., count, pulses: 1, ..self.beam });
                    }
                }
            });
        });
        if let Some(train) = &self.train {
            let status = if train.continuous {
                format!("Continuous · next step {}", train.next)
            } else {
                format!("{} left · next step {}", train.remaining, train.next)
            };
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(AQUA, status);
                if ui.button("Cancel train").clicked() {
                    self.train = None;
                    self.source_note = "Train canceled".into();
                }
            });
        }
        if !self.source_note.is_empty() {
            ui.colored_label(GOLD, &self.source_note);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Channel {
    Speed,
    Kinetic,
    Momentum,
    Transverse,
    Position(usize),
    Component(usize),
}

impl Channel {
    fn name(self) -> &'static str {
        match self {
            Self::Speed => "Speed",
            Self::Kinetic => "Kinetic energy",
            Self::Momentum => "|p|",
            Self::Transverse => "pT (XY plane)",
            Self::Position(i) => ["X", "Y", "Z"][i],
            Self::Component(i) => ["pX", "pY", "pZ"][i],
        }
    }

    fn value(self, w: &World, i: usize) -> f64 {
        match self {
            Self::Speed => w.velocity(i).length(),
            Self::Kinetic => w.kinetic(i),
            Self::Momentum => w.p[i].length(),
            Self::Transverse => w.p[i].x.hypot(w.p[i].y),
            Self::Position(k) => w.x[i][k],
            Self::Component(k) => w.p[i][k],
        }
    }

    fn choose(&mut self, ui: &mut Ui, label: &str) {
        ComboBox::from_id_salt(label)
            .selected_text(self.name())
            .show_ui(ui, |ui| {
                for channel in [
                    Self::Speed,
                    Self::Kinetic,
                    Self::Momentum,
                    Self::Transverse,
                    Self::Position(0),
                    Self::Position(1),
                    Self::Position(2),
                    Self::Component(0),
                    Self::Component(1),
                    Self::Component(2),
                ] {
                    ui.selectable_value(self, channel, channel.name());
                }
            });
    }
}

#[derive(PartialEq)]
enum Mode {
    Histogram,
    Phase,
    Composition,
}

struct Analysis {
    mode: Mode,
    kind: Option<usize>,
    channel: Channel,
    bins: usize,
    auto: bool,
    limits: [f64; 2],
    x: Channel,
    y: Channel,
}

impl Default for Analysis {
    fn default() -> Self {
        Self {
            mode: Mode::Histogram,
            kind: None,
            channel: Channel::Speed,
            bins: 32,
            auto: true,
            limits: [0., C],
            x: Channel::Position(0),
            y: Channel::Component(0),
        }
    }
}

impl Instruments {
    pub(super) fn analysis(&mut self, ui: &mut Ui, w: &World, selected: &mut Option<u64>) {
        let a = &mut self.analysis;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut a.mode, Mode::Histogram, "Histogram");
            ui.selectable_value(&mut a.mode, Mode::Phase, "Phase space");
            ui.selectable_value(&mut a.mode, Mode::Composition, "Composition");
        });
        if a.mode == Mode::Composition {
            composition(ui, w, selected);
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("filter species")
                .selected_text(a.kind.map_or("All species", |k| &species(k).name))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut a.kind, None, "All species");
                    for k in 0..NUM_PARTICLES {
                        ui.selectable_value(&mut a.kind, Some(k), &species(k).name);
                    }
                });
            ui.small("Reduced units · includes held");
        });
        if a.mode == Mode::Histogram {
            a.histogram(ui, w);
        } else {
            a.phase(ui, w, selected);
        }
    }
}

fn composition(ui: &mut Ui, w: &World, selected: &mut Option<u64>) {
    let mut counts = [0usize; NUM_PARTICLES];
    let mut speed = 0.;
    for (i, &kind) in w.kind.iter().enumerate() {
        counts[kind] += 1;
        speed += w.velocity(i).length();
    }
    if w.events.hits > 0 {
        ui.monospace(format!(
            "Mean detected KE {:.8e}",
            w.events.detected_energy / w.events.hits as f64
        ));
    }
    if w.is_empty() {
        ui.small("No particles in the box.");
        return;
    }
    ui.monospace(format!(
        "N {}    Mean speed {:.8e}",
        w.len(),
        speed / w.len() as f64
    ));
    let current = selected.and_then(|id| w.id.iter().position(|&k| k == id));
    egui::Grid::new("composition").striped(true).show(ui, |ui| {
        ui.strong("Species");
        ui.strong("Count");
        ui.strong("Fraction");
        ui.end_row();
        for (k, count) in counts.into_iter().enumerate().filter(|(_, n)| *n > 0) {
            let s = species(k);
            let active = current.is_some_and(|i| w.kind[i] == k);
            if ui
                .selectable_label(active, &s.name)
                .on_hover_text(format!("PDG {} · select next {}", s.pdg, s.name))
                .clicked()
            {
                let start = if active { current.unwrap() + 1 } else { 0 };
                *selected = (start..w.len())
                    .chain(0..start)
                    .find(|&i| w.kind[i] == k)
                    .map(|i| w.id[i]);
            }
            ui.monospace(count.to_string());
            ui.monospace(format!("{:.3}%", 100. * count as f64 / w.len() as f64));
            ui.end_row();
        }
    });
}

struct Histogram {
    edges: Vec<f64>,
    counts: Vec<usize>,
    n: usize,
    mean: f64,
    sigma: f64,
    under: usize,
    over: usize,
    invalid: usize,
}

impl Histogram {
    fn measure(
        values: impl Iterator<Item = f64> + Clone,
        bins: usize,
        fixed: Option<[f64; 2]>,
    ) -> Result<Self> {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut n, mut mean, mut m2, mut invalid) = (0usize, 0., 0., 0usize);
        for value in values.clone() {
            if !value.is_finite() {
                invalid += 1;
                continue;
            }
            lo = lo.min(value);
            hi = hi.max(value);
            n += 1;
            let delta = value - mean;
            mean += delta / n as f64;
            m2 += delta * (value - mean);
        }
        ensure!(n > 0, "No finite values · {invalid} invalid");
        if let Some(bounds) = fixed {
            [lo, hi] = bounds;
        } else if hi - lo <= hi.abs().max(lo.abs()) * 1e-12 {
            let pad = if lo == 0. { 0.5 } else { lo.abs() * 0.025 };
            lo -= pad;
            hi += pad;
        }
        let width = (hi - lo) / bins as f64;
        ensure!(
            width.is_finite() && width > 0.,
            "Set a finite range with min < max"
        );
        let mut edges: Vec<_> = (0..bins).map(|i| lo + width * i as f64).collect();
        edges.push(hi);
        ensure!(
            edges.windows(2).all(|e| e[0] < e[1]),
            "Widen the range or reduce the bin count"
        );
        let mut counts = vec![0; bins];
        let (mut under, mut over) = (0, 0);
        for value in values.filter(|v| v.is_finite()) {
            if value < lo {
                under += 1;
            } else if value > hi {
                over += 1;
            } else {
                // Compare with the exported edges so rounding never moves an exact boundary left.
                let i = edges[1..bins].partition_point(|&edge| value >= edge);
                counts[i] += 1;
            }
        }
        Ok(Self {
            edges,
            counts,
            n,
            mean,
            sigma: (m2 / n as f64).sqrt(),
            under,
            over,
            invalid,
        })
    }

    fn rows(&self) -> impl Iterator<Item = (f64, f64, usize)> + '_ {
        self.edges
            .windows(2)
            .zip(&self.counts)
            .map(|(e, &n)| (e[0], e[1], n))
    }

    fn plot(&self, ui: &mut Ui, channel: Channel, kind: Option<usize>) {
        let bars = self
            .rows()
            .enumerate()
            .map(|(i, (lo, hi, count))| {
                let end = if i + 1 == self.counts.len() { ']' } else { ')' };
                Bar::new(lo + (hi - lo) * 0.5, count as f64)
                    .width((hi - lo) * 0.96)
                    .name(format!("[{lo}, {hi}{end}\n{count} particles"))
            })
            .collect();
        let chart = BarChart::new("Particles", bars)
            .color(AQUA)
            .element_formatter(Box::new(|bar, _| bar.name.clone()));
        Plot::new(("distribution", channel, kind))
            .height(185.)
            .allow_scroll(false)
            .x_axis_label(channel.name())
            .y_axis_label("Count")
            .include_y(0.)
            .show(ui, |plot| plot.bar_chart(chart));
        ui.monospace(format!(
            "N {}   Invalid {}\nUnder {}   Over {}",
            self.n, self.invalid, self.under, self.over
        ));
        ui.monospace(format!("Mean {:.10e}\nσ    {:.10e}", self.mean, self.sigma))
            .on_hover_text(
                "Population statistics over all finite values, including underflow and overflow",
            );
        ui.small("Bins include the left edge. The last also includes the right edge.");
        if ui.button("Copy bin table").clicked() {
            let mut text = String::from("lower\tupper\tcount\n");
            for (lo, hi, count) in self.rows() {
                writeln!(text, "{lo}\t{hi}\t{count}").unwrap();
            }
            ui.ctx().copy_text(text);
        }
        ui.collapsing("Numerical bins", |ui| {
            egui::Grid::new("numeric bins")
                .striped(true)
                .show(ui, |ui| {
                    for label in ["Lower", "Upper", "Count"] {
                        ui.strong(label);
                    }
                    ui.end_row();
                    for (lo, hi, count) in self.rows() {
                        ui.monospace(format!("{lo:.6e}"))
                            .on_hover_text(lo.to_string());
                        ui.monospace(format!("{hi:.6e}"))
                            .on_hover_text(hi.to_string());
                        ui.monospace(count.to_string());
                        ui.end_row();
                    }
                });
        });
    }
}

impl Analysis {
    fn histogram(&mut self, ui: &mut Ui, w: &World) {
        ui.horizontal_wrapped(|ui| {
            self.channel.choose(ui, "histogram channel");
            ui.add(
                DragValue::new(&mut self.bins)
                    .range(2..=256)
                    .suffix(" bins"),
            );
            ui.checkbox(&mut self.auto, "Auto range");
        });
        if !self.auto {
            ui.horizontal_wrapped(|ui| {
                ui.add(number(&mut self.limits[0]).prefix("Min "));
                ui.add(number(&mut self.limits[1]).prefix("Max "));
            });
        }
        let values = (0..w.len())
            .filter(|&i| self.kind.is_none_or(|k| w.kind[i] == k))
            .map(|i| self.channel.value(w, i));
        match Histogram::measure(values, self.bins, (!self.auto).then_some(self.limits)) {
            Ok(hist) => {
                if self.auto {
                    self.limits = [hist.edges[0], hist.edges[self.bins]];
                }
                hist.plot(ui, self.channel, self.kind);
            }
            Err(e) => {
                ui.colored_label(GOLD, e.to_string());
            }
        }
    }

    fn phase(&mut self, ui: &mut Ui, w: &World, selected: &mut Option<u64>) {
        ui.horizontal_wrapped(|ui| {
            ui.label("X");
            self.x.choose(ui, "phase x");
            ui.label("Y");
            self.y.choose(ui, "phase y");
        });
        // Deterministic reservoir sampling avoids aliasing alternating species.
        const LIMIT: usize = 8192;
        let mut rng = SmallRng::seed_from_u64(1);
        let mut points = Vec::with_capacity(LIMIT.min(w.len()));
        let mut highlighted = None;
        let mut total = 0;
        for (i, &id) in w.id.iter().enumerate() {
            if self.kind.is_some_and(|k| w.kind[i] != k) {
                continue;
            }
            let point = [self.x.value(w, i), self.y.value(w, i)];
            if !point.into_iter().all(f64::is_finite) {
                continue;
            }
            if Some(id) == *selected {
                highlighted = Some(point);
            }
            total += 1;
            if total <= LIMIT {
                points.push((id, point));
            } else {
                let j = rng.random_range(0..total);
                if j < LIMIT {
                    points[j] = (id, point);
                }
            }
        }
        if total == 0 {
            ui.small("No finite points for this selection.");
            return;
        }
        ui.small(format!(
            "Showing {} of {total} · click a point to select",
            points.len()
        ));
        let response = Plot::new(("phase", self.x, self.y, self.kind))
            .height(220.)
            .x_axis_label(self.x.name())
            .y_axis_label(self.y.name())
            .label_formatter(|hover| {
                let position = match hover {
                    HoverPosition::NearDataPoint { position, .. }
                    | HoverPosition::Elsewhere { position } => position,
                };
                Some(format!("X {:.12e}\nY {:.12e}", position.x, position.y))
            })
            .show(ui, |plot| {
                let series: Vec<_> = points.iter().map(|&(_, p)| p).collect();
                plot.points(Points::new("Particles", series).radius(2_f32).color(AQUA));
                if let Some(p) = highlighted {
                    plot.points(Points::new("Selected", vec![p]).radius(5_f32).color(GOLD));
                }
            });
        if response.response.clicked()
            && let Some(cursor) = response.response.interact_pointer_pos()
        {
            let mut best = 9.0_f32;
            for &(id, [x, y]) in &points {
                let p = response
                    .transform
                    .position_from_point(&PlotPoint::new(x, y));
                let d = p.distance(cursor);
                if response.transform.frame().contains(p) && d < best {
                    *selected = Some(id);
                    best = d;
                }
            }
        }
        ui.small("Drag to pan · pinch to zoom · double-click to fit");
    }
}

struct Draft {
    id: u64,
    step: u64,
    kind: usize,
    x: DVec3,
    p: DVec3,
    frozen: bool,
}

impl Draft {
    fn load(w: &World, i: usize) -> Self {
        Self {
            id: w.id[i],
            step: w.steps,
            kind: w.kind[i],
            x: w.x[i],
            p: w.p[i],
            frozen: w.frozen[i],
        }
    }
}

impl Instruments {
    pub(super) fn edit(&mut self, ui: &mut Ui, w: &mut World, selected: &mut Option<u64>) {
        let mut index = (*selected).and_then(|id| w.id.iter().position(|&k| k == id));
        if selected.is_some() && index.is_none() {
            *selected = None;
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!w.is_empty(), egui::Button::new("Next   Tab"))
                .clicked()
            {
                index = Some(index.map_or(0, |i| (i + 1) % w.len()));
            }
            if ui.button("Clear").clicked() {
                index = None;
            }
            *selected = index.map(|i| w.id[i]);
            if let Some(i) = index {
                let s = species(w.kind[i]);
                ui.strong(format!("#{}  {}  PDG {}", w.id[i], s.name, s.pdg));
            }
        });
        let Some(i) = index else {
            self.draft = None;
            ui.small("Select a particle in the scene or in Analysis, or press Tab to cycle.");
            return;
        };
        let s = species(w.kind[i]);
        let lifetime = if s.lifetime.is_finite() {
            format!("τ {:.4e} s", s.lifetime * LIFETIME_SCALE)
        } else {
            "stable".into()
        };
        ui.label(format!(
            "m {:.6} MeV/c²    q {:+}    {lifetime}\nSpin {}    B {}    L {}    S {}",
            s.mass * PROTON_MASS_MEV,
            s.charge,
            s.spin,
            s.baryon_num,
            s.lepton_num,
            s.strangeness
        ));
        ui.monospace(format!(
            "Speed {:.7e}   KE {:.7e}",
            w.velocity(i).length(),
            w.kinetic(i)
        ));
        ui.collapsing("Live state · reduced units", |ui| {
            egui::Grid::new("live state").show(ui, |ui| {
                for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
                    for (label, v) in [
                        ("Position", w.x[i]),
                        ("Momentum", w.p[i]),
                        ("Velocity", w.velocity(i)),
                    ] {
                        ui.label(format!("{label} {name}"));
                        ui.monospace(v[axis].to_string());
                        ui.end_row();
                    }
                }
            });
        });
        if self.draft.as_ref().map(|d| d.id) != *selected {
            self.draft = Some(Draft::load(w, i));
            self.edit_note.clear();
        }
        let draft = self.draft.as_mut().unwrap();
        ui.push_id(draft.id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(AQUA, format!("Draft · step {}", draft.step));
                if ui.button("Reload live").clicked() {
                    *draft = Draft::load(w, i);
                    self.edit_note.clear();
                }
            });
            ui.horizontal_wrapped(|ui| {
                ComboBox::from_id_salt("edit species")
                    .selected_text(&species(draft.kind).name)
                    .show_ui(ui, |ui| catalog(ui, &mut draft.kind));
                ui.checkbox(&mut draft.frozen, "Hold position")
                    .on_hover_text("Holding preserves the stored momentum");
            });
            vector(ui, "Position", &mut draft.x);
            vector(ui, "Momentum", &mut draft.p);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Apply draft")
                    .on_hover_text(
                        "Replace all live fields with this draft, even if time has advanced",
                    )
                    .clicked()
                {
                    match w.edit_particle(draft.id, draft.kind, draft.x, draft.p, draft.frozen) {
                        Ok(()) => {
                            self.changed = true;
                            draft.step = w.steps;
                            self.edit_note = format!("Applied at step {}", w.steps);
                        }
                        Err(e) => self.edit_note = e.to_string(),
                    }
                }
                if ui
                    .add_enabled(self.train.is_none(), egui::Button::new("Live → beam"))
                    .on_hover_text("Copy live species, origin, direction and speed to the source")
                    .clicked()
                {
                    self.beam.kind = w.kind[i];
                    self.beam.origin = w.x[i];
                    self.beam.axis = w.p[i].normalize_or(DVec3::X);
                    if s.mass == 0. {
                        self.beam.momentum = w.p[i].length();
                    } else {
                        self.beam.speed = w.velocity(i).length();
                    }
                    self.edit_note = format!("Copied #{} to the beam source", w.id[i]);
                }
            });
        });
        if !self.edit_note.is_empty() {
            ui.colored_label(GOLD, &self.edit_note);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use collider::catalog::PHOTON;

    #[test]
    fn histogram_accounts_for_boundaries_and_nonfinite_values() -> Result<()> {
        let data = [-1., 0., 1., 2., 3., f64::NAN];
        let h = Histogram::measure(data.into_iter(), 2, Some([0., 2.]))?;
        assert_eq!(h.counts, [1, 2]);
        assert_eq!((h.n, h.under, h.over, h.invalid), (5, 1, 1, 1));
        assert_eq!(h.mean, 1.);
        assert!((h.sigma - 2_f64.sqrt()).abs() < 1e-12);
        let h = Histogram::measure([0.; 8].into_iter(), 4, None)?;
        assert_eq!(h.counts, [0, 0, 8, 0]);
        assert!(Histogram::measure([0.].into_iter(), 2, Some([2., 1.])).is_err());
        Ok(())
    }

    #[test]
    fn pulses_follow_the_step_clock_and_keep_photon_momentum() {
        let mut w = World::new(Default::default(), 42);
        let mut instruments = Instruments::default();
        let beam = Beam {
            kind: PHOTON,
            momentum: 4.,
            axis: 3. * DVec3::Z,
            radius: 0.,
            angle: 0.,
            count: 2,
            pulses: 2,
            interval: 3,
            ..Beam::default()
        };
        instruments.start(&mut w, beam);
        assert!(instruments.take_changed());
        for _ in 0..3 {
            instruments.tick(&mut w);
            w.step();
        }
        assert_eq!(w.len(), 2);
        assert!(!instruments.take_changed());
        instruments.tick(&mut w);
        assert_eq!(w.len(), 4);
        assert_eq!(w.x[2], beam.origin);
        assert_eq!(w.p[2], 4. * DVec3::Z);
        assert!(instruments.train.is_none());
    }

    #[test]
    fn rejects_invalid_spots_before_injection() {
        let mut w = World::new(Default::default(), 42);
        let mut rng = SmallRng::seed_from_u64(42);
        for beam in [
            Beam {
                axis: DVec3::ZERO,
                ..Beam::default()
            },
            Beam {
                origin: w.cfg.half * DVec3::Y,
                ..Beam::default()
            },
            Beam {
                speed: C,
                ..Beam::default()
            },
        ] {
            assert!(beam.emit(&mut w, &mut rng).is_err());
            assert!(w.is_empty());
        }
    }
}
