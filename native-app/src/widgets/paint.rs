//! What egui lacks of CSS: linear gradients, links and automatic table columns.

use crate::text::Txt;
use crate::theme::alpha;
use egui::{Align2, Color32, CursorIcon, Id, Mesh, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2};

/// Where a gradient goes (`bg-linear-to-*`).
#[derive(Clone, Copy, Debug)]
pub enum To {
    Right,
    Top,
}

/// A linear gradient through `stops` (position 0..1, colour).
pub fn gradient(ui: &Ui, rect: Rect, to: To, stops: &[(f32, Color32)]) {
    let mut mesh = Mesh::default();
    for (i, (at, color)) in stops.iter().enumerate() {
        let (a, b) = match to {
            To::Right => {
                let x = rect.left() + rect.width() * at;
                (pos2(x, rect.top()), pos2(x, rect.bottom()))
            }
            To::Top => {
                let y = rect.bottom() - rect.height() * at;
                (pos2(rect.left(), y), pos2(rect.right(), y))
            }
        };
        mesh.colored_vertex(a, *color);
        mesh.colored_vertex(b, *color);
        if i > 0 {
            let base = (i as u32 - 1) * 2;
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base + 1, base + 3, base + 2);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// `from-c to-transparent`.
pub fn fade(ui: &Ui, rect: Rect, to: To, color: Color32, opacity: f32) {
    gradient(ui, rect, to, &[(0.0, alpha(color, opacity)), (1.0, Color32::TRANSPARENT)]);
}

/// A clickable text anchored at `pos`, underlined while hovered (`hover:underline`).
pub fn link(ui: &Ui, id: Id, text: Txt, pos: egui::Pos2, anchor: Align2, max_width: f32) -> Response {
    let galley = text.galley(ui, max_width);
    let rect = anchor.anchor_size(pos, galley.size());
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let color = galley.job.sections.first().map_or(crate::theme::FOREGROUND, |s| s.format.color);
    ui.painter().galley(rect.min - Vec2::new(galley.rect.min.x, 0.0), galley, color);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.center().y + rect.height() * 0.32, Stroke::new(1.0, color));
    }
    response
}

/// CSS automatic table layout: the width left over (or missing) is shared in proportion to each
/// column's widest content.
pub fn auto_columns(content: &[f32], width: f32) -> Vec<f32> {
    let total: f32 = content.iter().sum::<f32>().max(1.0);
    content.iter().map(|w| w * width / total).collect()
}
