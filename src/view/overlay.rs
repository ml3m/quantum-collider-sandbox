//! Screen-space annotations use the same camera as the GPU projection.
use collider::sim::World;
use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Stroke, vec2};
use glam::Vec3;

use super::{Quantity, Scale, Scene, View};

const INK: Color32 = Color32::from_rgb(210, 232, 248);

fn number(value: f64) -> String {
    if value == 0. {
        return "0".into();
    }
    if !(0.01..10000.).contains(&value.abs()) {
        return format!("{value:.2e}");
    }
    format!("{value:.3}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}

fn panel(p: &Painter, rect: Rect) {
    p.rect_filled(rect, 5., Color32::from_black_alpha(155));
}

fn direction(p: &Painter, origin: Pos2, v: Vec3, length: f32, color: Color32) -> Pos2 {
    let d = vec2(v.x, -v.y);
    if d.length() < 0.16 {
        // A dot comes out of the screen, a cross goes into it.
        p.circle_stroke(origin, 5., Stroke::new(1.4_f32, color));
        if v.z > 0. {
            p.circle_filled(origin, 1.8, color);
        } else {
            for x in [-3., 3.] {
                let diag = vec2(x, 3.);
                p.line_segment([origin - diag, origin + diag], Stroke::new(1.3_f32, color));
            }
        }
        origin + vec2(-11., 11.)
    } else {
        p.arrow(origin, d * length, Stroke::new(1.8_f32, color));
        origin + d * length + d.normalized() * 9.
    }
}

fn legend(p: &Painter, rect: Rect, scale: Scale, voxels: bool) {
    let corner = rect.right_top() + vec2(-228., 12.);
    panel(p, Rect::from_min_size(corner, vec2(216., 66.)));
    let origin = corner + vec2(12., 26.);
    p.text(
        origin - vec2(0., 13.),
        Align2::LEFT_CENTER,
        scale.quantity.label(voxels),
        FontId::proportional(12.),
        INK,
    );
    for i in 0..96 {
        let [r, g, b] = scale.ramp(i as f32 / 95.).map(|c| (c * 255.).round() as u8);
        p.rect_filled(
            Rect::from_min_size(origin + vec2(2. * i as f32, 0.), vec2(2.5, 9.)),
            0.,
            Color32::from_rgb(r, g, b),
        );
    }
    for (t, align) in [
        (0., Align2::LEFT_TOP),
        (0.5, Align2::CENTER_TOP),
        (1., Align2::RIGHT_TOP),
    ] {
        let tick = origin + vec2(t as f32 * 192., 9.);
        p.line_segment([tick, tick + vec2(0., 4.)], Stroke::new(1.0_f32, INK));
        p.text(
            tick + vec2(0., 6.),
            align,
            number(scale.tick(t)),
            FontId::monospace(11.),
            INK,
        );
    }
}

fn scale_bar(p: &Painter, rect: Rect, scene: &Scene) {
    let point = scene.camera.world_per_point;
    let target = point * 110.;
    let decade = 10_f32.powf(target.log10().floor());
    let length = decade
        * if target >= 5. * decade {
            5.
        } else if target >= 2. * decade {
            2.
        } else {
            1.
        };
    let center = rect.right_bottom() - vec2(90., 24.);
    panel(
        p,
        Rect::from_center_size(center - vec2(0., 10.), vec2(156., 44.)),
    );
    let d = vec2(0.5 * length / point, 0.);
    let stroke = Stroke::new(1.6_f32, INK);
    p.line_segment([center - d, center + d], stroke);
    for tip in [center - d, center + d] {
        p.line_segment([tip - vec2(0., 4.), tip + vec2(0., 4.)], stroke);
    }
    let plane = if scene.camera.cinematic > 0. {
        " at origin"
    } else {
        ""
    };
    p.text(
        center - vec2(0., 16.),
        Align2::CENTER_CENTER,
        format!("{} L{plane}", number(length as f64)),
        FontId::monospace(11.),
        INK,
    );
}

impl View {
    pub(super) fn overlays(&self, p: &Painter, rect: Rect, w: &World, scene: &Scene, scale: Scale) {
        if rect.width() < 240. || rect.height() < 180. {
            return;
        }
        if self.legend && scale.quantity != Quantity::Species {
            legend(p, rect, scale, self.voxels);
        }
        if self.axes {
            let center = rect.left_bottom() + vec2(62., -62.);
            panel(p, Rect::from_center_size(center, vec2(100., 100.)));
            for (axis, name, color) in [
                (Vec3::X, "X", Color32::from_rgb(255, 126, 123)),
                (Vec3::Y, "Y", Color32::from_rgb(128, 233, 161)),
                (Vec3::Z, "Z", Color32::from_rgb(100, 184, 255)),
            ] {
                let at = direction(p, center, scene.rotation * axis, 32., color);
                p.text(
                    at,
                    Align2::CENTER_CENTER,
                    name,
                    FontId::monospace(12.),
                    color,
                );
            }
        }
        if self.scale_bar && (!self.axes || rect.width() >= 290.) {
            scale_bar(p, rect, scene);
        }
        if self.fields {
            let mut corner = rect.left_top() + vec2(12., 12.);
            if self.legend && scale.quantity != Quantity::Species && rect.width() < 395. {
                corner.y += 74.;
            }
            for (field, name, color) in [
                (w.cfg.electric, "E", Color32::from_rgb(255, 193, 91)),
                (w.cfg.magnetic, "B", Color32::from_rgb(85, 223, 255)),
            ] {
                if let Some(unit) = field.try_normalize() {
                    panel(p, Rect::from_min_size(corner, vec2(146., 48.)));
                    direction(
                        p,
                        corner + vec2(24., 24.),
                        scene.rotation * unit.as_vec3(),
                        19.,
                        color,
                    );
                    p.text(
                        corner + vec2(51., 24.),
                        Align2::LEFT_CENTER,
                        format!("{name}  {}", number(field.length())),
                        FontId::monospace(12.),
                        color,
                    );
                    corner.y += 54.;
                }
            }
        }
    }
}
