use crate::view::{Quantity, View};
use collider::sim::{Config, World};
use eframe::egui::{self, DragValue, RichText, Slider, Ui};
use glam::DVec3;

fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    ui.scope(|ui| {
        ui.visuals_mut().collapsing_header_frame = true;
        ui.spacing_mut().item_spacing = egui::vec2(6., 4.);
        egui::CollapsingHeader::new(RichText::new(title).strong())
            .default_open(true)
            .show_unindented(ui, body);
    });
}

fn row_label(ui: &mut Ui, label: &str, tip: &str) -> egui::Id {
    let response = ui.label(label).on_hover_text(tip);
    ui.add_space((96. - response.rect.width()).max(0.));
    response.id
}

fn finite_number(text: &str) -> Option<f64> {
    text.trim()
        .replace('−', "-")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn slider(ui: &mut Ui, label: &str, slider: Slider<'_>, tip: &str) -> egui::Response {
    ui.horizontal(|ui| {
        let id = row_label(ui, label, tip);
        let value_width = 84.;
        ui.spacing_mut().interact_size.x = value_width;
        ui.spacing_mut().slider_width =
            (ui.available_width() - value_width - ui.spacing().item_spacing.x).max(48.);
        // Opening a panel must not round a preset or clamp an imported value.
        ui.add(
            slider
                .clamping(egui::SliderClamping::Edits)
                .custom_parser(finite_number)
                .update_while_editing(false),
        )
        .labelled_by(id)
        .on_hover_text(tip)
    })
    .inner
}

fn vector(ui: &mut Ui, label: &str, v: &mut DVec3, tip: &str) {
    ui.horizontal(|ui| {
        let id = row_label(ui, label, tip);
        ui.spacing_mut().item_spacing.x = 3.;
        ui.spacing_mut().button_padding.x = 3.;
        ui.spacing_mut().interact_size.x = ((ui.available_width() - 6.) / 3.).floor();
        for (i, axis) in ["X ", "Y ", "Z "].into_iter().enumerate() {
            ui.add(
                DragValue::new(&mut v[i])
                    .prefix(axis)
                    .speed(0.001)
                    .fixed_decimals(3)
                    .custom_parser(finite_number)
                    .update_while_editing(false),
            )
            .labelled_by(id)
            .on_hover_text(tip);
        }
    });
}

pub(super) fn physics(ui: &mut Ui, c: &mut Config, steps: &mut u32, n: usize) {
    section(ui, "Integration", |ui| {
        slider(
            ui,
            "Time step",
            Slider::new(&mut c.dt, 0.000001..=0.02)
                .logarithmic(true)
                .fixed_decimals(7),
            "Simulated time per step in reduced units. Use smaller steps for fast motion or strong forces.",
        );
        slider(
            ui,
            "Steps / frame",
            Slider::new(steps, 1..=32),
            "Integration steps per rendered frame. More steps advance time faster but increase CPU work.",
        );
        ui.small(format!(
            "{:.7} time units / frame",
            c.dt * f64::from(*steps)
        ));
    });

    section(ui, "Dynamics", |ui| {
        ui.columns(2, |cols| {
            if cols[0].checkbox(&mut c.relativistic, "Relativistic motion")
                .on_hover_text("Use relativistic momentum and energy. Light travels at 30 reduced length units per time unit.").changed() && !c.relativistic {
                c.reactions = false;
                c.decays = false;
            }
            cols[1].checkbox(&mut c.elastic, "Elastic contacts")
                .on_hover_text("Scatter approaching massive particles on contact if they do not react.");
            cols[0].add_enabled(c.relativistic, egui::Checkbox::new(&mut c.reactions, "Contact reactions"))
                .on_hover_text("Allow annihilation and inelastic reactions when particles touch.")
                .on_disabled_hover_text("Enable relativistic motion to allow reactions.");
            cols[1].add_enabled(c.relativistic, egui::Checkbox::new(&mut c.decays, "Stochastic decays"))
                .on_hover_text("Sample decays of unstable particles at each step.")
                .on_disabled_hover_text("Enable relativistic motion to allow decays.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Boundary");
            for (name, periodic, detector, tip) in [
                (
                    "Reflect",
                    false,
                    false,
                    "Bounce particles off the box walls.",
                ),
                (
                    "Periodic",
                    true,
                    false,
                    "Wrap across opposite faces and use the closest periodic image.",
                ),
                (
                    "Detector",
                    false,
                    true,
                    "Remove escaping particles and record their hits and kinetic energy.",
                ),
            ] {
                if ui
                    .selectable_label((c.periodic, c.detector) == (periodic, detector), name)
                    .on_hover_text(tip)
                    .clicked()
                {
                    (c.periodic, c.detector) = (periodic, detector);
                }
            }
        });
        let density = n as f64 / (2. * c.half).powi(3);
        ui.small(format!(
            "Half-width {:.2}     Density {:.3e}",
            c.half, density
        ))
        .on_hover_text(
            "Distance from the origin to each wall and mean particle count per cubic length unit.",
        );
    });

    section(ui, "Pair potential", |ui| {
        slider(
            ui,
            "Coulomb",
            Slider::new(&mut c.coulomb, 0.0..=80.)
                .logarithmic(true)
                .smallest_positive(1e-6)
                .min_decimals(3)
                .max_decimals(7),
            "Electric coupling in reduced units. Like charges repel and opposite charges attract.",
        );
        slider(
            ui,
            "Gravity",
            Slider::new(&mut c.gravity, 0.0..=25.)
                .logarithmic(true)
                .smallest_positive(1e-6)
                .min_decimals(3)
                .max_decimals(7),
            "Gravitational coupling between massive particles in reduced units.",
        );
        slider(
            ui,
            "Softening",
            Slider::new(&mut c.soft, 0.01..=2.).fixed_decimals(3),
            "Length scale that limits electric and gravitational forces at short distances.",
        );
        slider(
            ui,
            "Cutoff",
            Slider::new(&mut c.cutoff, 0.1..=(c.half * 3.5).max(0.1))
                .logarithmic(true)
                .fixed_decimals(3),
            "Pair forces fall to zero at this separation in reduced length units. Larger values include more neighbors.",
        );
        ui.small(format!("Effective cutoff {:.3}", c.radius()))
            .on_hover_text(
                "Periodic boundaries limit the interaction distance to the box half-width.",
            );
        slider(
            ui,
            "Gaussian well",
            Slider::new(&mut c.strong, 0.0..=50.).fixed_decimals(3),
            "Depth of the attractive well between massive particles in reduced energy units.",
        );
        if c.strong > 0. {
            slider(
                ui,
                "Well width",
                Slider::new(&mut c.range, 0.05..=3.).fixed_decimals(3),
                "Gaussian standard deviation in reduced length units.",
            );
        }
    });

    section(ui, "External fields", |ui| {
        vector(
            ui,
            "Electric E",
            &mut c.electric,
            "Uniform electric field in world coordinates. Force per unit charge.",
        );
        vector(
            ui,
            "Magnetic B",
            &mut c.magnetic,
            "Uniform magnetic field in world coordinates. Deflects moving charges through q(v × B).",
        );
        slider(
            ui,
            "Central GM",
            Slider::new(&mut c.gm, 0.0..=600.).fixed_decimals(2),
            "Gravitational parameter of a fixed attractor. Particles inside radius 2GM/c² are captured. Set to zero to disable.",
        );
        if c.gm > 0. {
            vector(
                ui,
                "Center",
                &mut c.center,
                "Attractor position in reduced length units from the box center.",
            );
        }
        slider(
            ui,
            "Drag",
            Slider::new(&mut c.drag, 0.0..=1.).fixed_decimals(4),
            "Exponential momentum damping rate per unit of simulated time.",
        );
    });
}

pub(super) fn rendering(ui: &mut Ui, v: &mut View, w: &World) {
    section(ui, "Camera", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Plane");
            for (name, yaw, pitch) in [("XY", 0_f32, 0_f32), ("XZ", 0., 90.), ("YZ", 90., 0.)] {
                if ui
                    .button(name)
                    .on_hover_text(format!("Face the {name} plane at the current zoom."))
                    .clicked()
                {
                    v.yaw = yaw.to_radians();
                    v.pitch = pitch.to_radians();
                }
            }
            if ui
                .button("Reset view")
                .on_hover_text("Restore default rotation and zoom and clear trails.")
                .clicked()
            {
                v.reset();
            }
        });
        slider(
            ui,
            "Zoom",
            Slider::new(&mut v.zoom, 0.25..=12.)
                .logarithmic(true)
                .fixed_decimals(2)
                .suffix("×"),
            "Magnification at the origin. Scroll over the viewport to zoom.",
        );
        let mut yaw = v.yaw.to_degrees() % 360.;
        if yaw.abs() > 180. {
            yaw -= yaw.signum() * 360.;
        }
        if slider(
            ui,
            "Yaw",
            Slider::new(&mut yaw, -180.0..=180.)
                .fixed_decimals(1)
                .suffix("°"),
            "Rotation around the world Y axis. Drag horizontally to orbit.",
        )
        .changed()
        {
            v.yaw = yaw.to_radians();
        }
        let mut pitch = v.pitch.to_degrees();
        if slider(
            ui,
            "Pitch",
            Slider::new(&mut pitch, -90.0..=90.)
                .fixed_decimals(1)
                .suffix("°"),
            "Rotation around the screen X axis. Drag vertically to tilt.",
        )
        .changed()
        {
            v.pitch = pitch.to_radians();
        }
    });

    section(ui, "Visibility & overlays", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut v.photons, "Photons  Y")
                .on_hover_text("Show photons and include them in voxel counts.");
            ui.checkbox(&mut v.flashes, "Flashes  F")
                .on_hover_text("Show brief flashes at collision reactions.");
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut v.axes, "XYZ axes");
            ui.checkbox(&mut v.fields,"E / B fields").on_hover_text("Show directions and magnitudes of nonzero uniform fields in reduced units. A dot points toward you and a cross points away.");
            ui.checkbox(&mut v.scale_bar,"Scale bar").on_hover_text("L is one reduced length unit. In perspective the scale applies at the origin.");
        });
    });
    section(
        ui,
        if v.voxels {
            "Cell colors"
        } else {
            "Particle colors"
        },
        |ui| {
            ui.horizontal_wrapped(|ui| {
                if v.voxels {
                    for (q, name, tip) in [
                        (
                            Quantity::Count,
                            "Count",
                            "Particle count per cell. The upper limit is at least eight.",
                        ),
                        (
                            Quantity::Density,
                            "Density",
                            "Particle count divided by cell volume, in reduced units.",
                        ),
                        (
                            Quantity::Charge,
                            "Charge",
                            "Net electric charge per cell in units of e.",
                        ),
                        (
                            Quantity::Mass,
                            "Mass",
                            "Rest mass per cell in proton masses.",
                        ),
                        (
                            Quantity::Kinetic,
                            "Kinetic",
                            "Sum of kinetic energies per cell in reduced units.",
                        ),
                    ] {
                        ui.selectable_value(&mut v.voxel_color, q, name)
                            .on_hover_text(tip);
                    }
                } else {
                    for (q, name, tip) in [
                        (Quantity::Species, "Species", "Use the catalog colors."),
                        (
                            Quantity::Speed,
                            "Speed",
                            "Speed from stored momentum in reduced length per time unit.",
                        ),
                        (
                            Quantity::Kinetic,
                            "Kinetic",
                            "Kinetic energy from stored momentum in reduced units.",
                        ),
                        (
                            Quantity::Charge,
                            "Charge",
                            "Signed electric charge in units of e.",
                        ),
                    ] {
                        ui.selectable_value(&mut v.particle_color, q, name)
                            .on_hover_text(tip);
                    }
                }
            });
            if v.voxels || v.particle_color != Quantity::Species {
                ui.checkbox(&mut v.legend,"Color legend").on_hover_text("The scale uses the full population before cutting. Log scales use ln(1 + value). Held particles retain their stored momenta.");
            }
            if v.voxels {
                ui.add_enabled_ui(!v.single,|ui| {
                slider(ui,"Opacity",Slider::new(&mut v.opacity,0.02..=1.).fixed_decimals(2),"Lower opacity to see interior cells. Blended colors are approximate. Use an opaque single layer for measurements.");
            });
                return;
            }
            slider(
                ui,
                "Radius scale",
                Slider::new(&mut v.size, 0.2..=5.)
                    .fixed_decimals(2)
                    .suffix("×"),
                "Display radius multiplier in particle mode. Collision distances stay the same.",
            );
            ui.checkbox(&mut v.trails, "Motion trails  T")
                .on_hover_text("Draw recent paths using each particle's current color.");
        },
    );
    section(ui, "Cut plane", |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Axis");
            for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
                ui.selectable_value(&mut v.axis, axis, name);
            }
            ui.checkbox(&mut v.single, "Single layer").on_hover_text(
                "Show only the layer ending at the cut. Voxel colors are opaque in this mode.",
            );
        });
        slider(
            ui,
            "Bins / axis",
            Slider::new(&mut v.resolution, 4..=160),
            "Number of equal bins along each box axis. Finer grids show more detail.",
        );
        let grid = v.grid(w);
        let mut layer = grid.end;
        if slider(ui,"Layer", Slider::new(&mut layer,1..=grid.n),"Count from the negative face. Particle centers are filtered by the same planes as voxel layers.").changed() {
            v.slice = (layer as f32 / grid.n as f32).next_down();
        }
        ui.horizontal_wrapped(|ui| {
            for (name, fraction) in [
                ("First layer", (1. / grid.n as f32).next_down()),
                ("Middle", 0.5),
                ("Full volume", 1.),
            ] {
                if ui.button(name).clicked() {
                    v.slice = fraction;
                    if fraction == 1. {
                        v.single = false;
                    }
                }
            }
        });
        let grid = v.grid(w);
        ui.small(format!(
            "{} / {} layers    {} {:.2} to {:.2}    Bin width {:.3}",
            grid.end - grid.start,
            grid.n,
            ["X", "Y", "Z"][grid.axis],
            grid.face(grid.start),
            grid.face(grid.end),
            grid.step
        ))
        .on_hover_text("Visible depth and voxel edge length in reduced length units.");
    });
}
