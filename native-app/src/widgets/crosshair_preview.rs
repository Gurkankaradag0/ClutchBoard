//! The crosshair at rest, 48 game pixels across,
//! with hard edges.

use crate::theme::RADIUS;
use clutchboard_core::crosshair::{Layer, Lines, Rgba, layer_color};
use egui::{Color32, Rect, Response, Sense, Shape, Ui, Vec2, emath::GuiRounding};

const VIEW: f32 = 48.0;
const BACKDROP: Color32 = Color32::from_rgb(0x5b, 0x66, 0x72);

/// `[x, y, w, h]` in game pixels, centred on the origin.
type GameRect = [f64; 4];

fn fill(c: Rgba, opacity: f64) -> Color32 {
    let a = (c.a / 255.0 * opacity).clamp(0.0, 1.0);
    let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
    // Blended in gamma space, as the browser does.
    crate::theme::alpha(Color32::from_rgb(byte(c.r), byte(c.g), byte(c.b)), a as f32)
}

fn arms(l: &Lines) -> Vec<GameRect> {
    if !l.show_lines || l.line_length <= 0.0 || l.line_thickness <= 0.0 {
        return Vec::new();
    }
    let t = l.line_thickness;
    let h = l.line_length;
    let v = if l.allow_vert_scaling { l.line_length_vertical } else { l.line_length };
    let o = l.line_offset;
    vec![[-o - h, -t / 2.0, h, t], [o, -t / 2.0, h, t], [-t / 2.0, -o - v, t, v], [-t / 2.0, o, t, v]]
}

/// The rectangles to paint, back to front.
fn shapes(layer: &Layer) -> Vec<(GameRect, Color32)> {
    let color = layer_color(layer);
    let dot = layer.center_dot_size;
    let dot = if layer.display_center_dot && dot > 0.0 { vec![[-dot / 2.0, -dot / 2.0, dot, dot]] } else { Vec::new() };
    let groups = [(arms(&layer.outer_lines), layer.outer_lines.opacity), (arms(&layer.inner_lines), layer.inner_lines.opacity), (dot, layer.center_dot_opacity)];
    let ot = if layer.has_outline { layer.outline_thickness } else { 0.0 };
    let outline = fill(layer.outline_color, layer.outline_opacity);
    let mut out = Vec::new();
    for (rects, opacity) in groups {
        if ot > 0.0 {
            out.extend(rects.iter().map(|&[x, y, w, h]| ([x - ot, y - ot, w + ot * 2.0, h + ot * 2.0], outline)));
        }
        let color = fill(color, opacity);
        out.extend(rects.into_iter().map(|r| (r, color)));
    }
    out
}

/// Paints into the square `rect`.
pub fn paint(ui: &Ui, rect: Rect, layer: &Layer) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let rect = rect.round_to_pixels(ui.pixels_per_point());
    ui.painter().rect_filled(rect, RADIUS, BACKDROP);
    let scale = rect.width() / VIEW;
    let ppp = ui.pixels_per_point();
    let mut mesh = egui::Mesh::default();
    for ([x, y, w, h], color) in shapes(layer) {
        let at = |x: f64, y: f64| rect.center() + Vec2::new(x as f32 * scale, y as f32 * scale);
        // Snapped edges, no feathering: crisp like SVG's crispEdges.
        let r = Rect::from_min_max(at(x, y), at(x + w, y + h)).round_to_pixels(ppp).intersect(rect);
        if r.is_positive() {
            mesh.add_colored_rect(r, color);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

pub fn show(ui: &mut Ui, layer: &Layer, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    paint(ui, rect, layer);
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use clutchboard_core::crosshair::default_profile;

    #[test]
    fn draws_outlines_under_each_group() {
        let mut p = default_profile("t");
        // Default: outlined inner and outer arms, no dot.
        assert_eq!(shapes(&p.primary).len(), 16);
        assert_eq!(shapes(&p.primary)[0].0, [-13.0, -2.0, 4.0, 4.0]);
        p.primary.has_outline = false;
        p.primary.outer_lines.show_lines = false;
        p.primary.display_center_dot = true;
        let all = shapes(&p.primary);
        assert_eq!(all.len(), 5);
        assert_eq!(all[4].0, [-1.0, -1.0, 2.0, 2.0]);
        assert_eq!(all[4].1, Color32::WHITE);
    }
}
