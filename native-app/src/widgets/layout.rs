//! Page container, list virtualisation, table cells, Riot IDs.

use crate::text::{Txt, rich, txt};
use crate::theme::*;
use egui::{Align2, Rect, Response, Sense, Ui, UiBuilder, Vec2};

/// `mx-auto max-w-* px-* pt-* pb-*`: a centred column (`max_width` includes the padding).
pub fn page<R>(ui: &mut Ui, max_width: f32, pad_x: f32, top: f32, bottom: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let outer = ui.available_width();
    let width = outer.min(max_width);
    let left = ui.cursor().left() + ((outer - width) / 2.0).floor() + pad_x;
    let start = ui.cursor().top();
    let rect = Rect::from_min_size(egui::pos2(left, start + top), Vec2::new(width - 2.0 * pad_x, f32::INFINITY));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_width(rect.width());
    let result = add(&mut child);
    let height = child.min_rect().bottom() + bottom - start;
    ui.allocate_exact_size(Vec2::new(outer, height), Sense::hover());
    result
}

/// Lays out only the rows in view, for lists inside the page's scroll area.
/// `heights(i)` gives each row's height (include the gap in it).
pub fn virtual_rows(ui: &mut Ui, count: usize, heights: impl Fn(usize) -> f32, mut row: impl FnMut(&mut Ui, usize, Rect)) {
    let width = ui.available_width();
    let total: f32 = (0..count).map(&heights).sum();
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, total), Sense::hover());
    let visible = ui.clip_rect().expand(100.0);
    let mut y = area.top();
    for i in 0..count {
        let height = heights(i);
        if y > visible.bottom() {
            break;
        }
        if y + height >= visible.top() {
            let rect = Rect::from_min_size(egui::pos2(area.left(), y), Vec2::new(width, height));
            let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("row", i)));
            row(&mut child, i, rect);
        }
        y += height;
    }
}

/// A table column: a fixed width, or `None` to share what is left.
#[derive(Clone, Copy, Debug)]
pub struct Col {
    pub width: Option<f32>,
    /// Numbers are right aligned.
    pub right: bool,
}

impl Col {
    pub const fn fill() -> Col {
        Col { width: None, right: false }
    }
    pub const fn left(width: f32) -> Col {
        Col { width: Some(width), right: false }
    }
    pub const fn num(width: f32) -> Col {
        Col { width: Some(width), right: true }
    }
}

/// Cell rects of a row.
pub fn cells(rect: Rect, cols: &[Col]) -> Vec<Rect> {
    let fixed: f32 = cols.iter().filter_map(|c| c.width).sum();
    let fills = cols.iter().filter(|c| c.width.is_none()).count().max(1) as f32;
    let fill = ((rect.width() - fixed) / fills).max(0.0);
    let mut x = rect.left();
    cols.iter()
        .map(|c| {
            let width = c.width.unwrap_or(fill);
            let cell = Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(width, rect.height()));
            x += width;
            cell
        })
        .collect()
}

/// Paints text in a cell with 8px padding, aligned as its column.
pub fn cell_text(ui: &Ui, cell: Rect, col: Col, text: Txt) {
    let inner = cell.shrink2(Vec2::new(8.0, 0.0));
    let (pos, anchor) = if col.right { (inner.right_center(), Align2::RIGHT_CENTER) } else { (inner.left_center(), Align2::LEFT_CENTER) };
    text.truncate().paint_max(ui, pos, anchor, inner.width() + 1.0);
}

/// `name` then a muted `#tag`, cut with an ellipsis. Never upper case a player's name.
pub fn riot_id(ui: &mut Ui, name: &str, tag: &str, size: Size, medium: bool) -> Response {
    let mut name = txt(name).size(size);
    if medium {
        name = name.medium();
    }
    let tag = txt(format!(" #{tag}")).size(size).muted();
    let galley = ui.painter().layout_job(rich(&[name, tag], ui.available_width()));
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, FOREGROUND);
    response
}
