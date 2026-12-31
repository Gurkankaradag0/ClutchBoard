//! The RR chart: the Elo line (tier x 100 + RR) with its hover tooltip.

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::text::txt;
use crate::theme::*;
use crate::widgets::{shadow_md, tier_name};
use clutchboard_core::models::MmrHistoryEntry;
use clutchboard_core::stats::signed;
use clutchboard_core::time::parse_ms;
use egui::{Align2, CursorIcon, Id, Key, LayerId, Mesh, Modifiers, Order, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2};

const LIMIT: usize = 40;
/// Vertical padding so end points and rings aren't clipped.
const PAD: f32 = 0.08;
const HEIGHT: f32 = 112.0;

fn tone(n: i64) -> egui::Color32 {
    if n > 0 {
        WIN
    } else if n < 0 {
        LOSS
    } else {
        MUTED_FOREGROUND
    }
}

pub fn rr_chart(ui: &mut Ui, cx: &Cx, history: &[MmrHistoryEntry]) {
    let shown = &history[..history.len().min(LIMIT)];
    let count = shown.len();
    if count < 2 {
        ui.add(txt(t("profile.noRrHistory")).muted().wrap());
        return;
    }
    // Oldest first.
    let at = |i: usize| &shown[count - 1 - i];
    let unit = t("profile.rrUnit");
    let min = shown.iter().map(|p| p.elo).min().unwrap_or(0);
    let max = shown.iter().map(|p| p.elo).max().unwrap_or(0);
    let span = (max - min).max(1) as f32;
    let net: i64 = shown.iter().map(|p| p.last_change).sum();
    let width = ui.available_width();

    // Current tier and the net change.
    let last = at(count - 1);
    let (head, _) = ui.allocate_exact_size(Vec2::new(width, 24.0), Sense::hover());
    tier_name(cx, last.tier.id, &last.tier.name).paint(ui, head.left_center(), Align2::LEFT_CENTER);
    txt(format!("{} {unit}", signed(net))).display().semibold().color(if net >= 0 { WIN } else { LOSS }).paint(ui, head.right_center(), Align2::RIGHT_CENTER);
    ui.add_space(8.0);

    let id = Id::unique("rr-chart").with(ui.scope_id());
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, HEIGHT), Sense::hover());
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::Crosshair);
    response.widget_info(|| {
        let label = t_args("profile.rrChartLabel", &[("n", &count), ("net", &signed(net)), ("unit", &unit)]);
        egui::WidgetInfo::labeled(egui::Role::Image, true, label)
    });
    let y_of = |frac: f32| rect.top() + rect.height() * (PAD + (1.0 - frac) * (1.0 - 2.0 * PAD));
    let point = |i: usize| pos2(rect.left() + rect.width() * i as f32 / (count - 1) as f32, y_of((at(i).elo - min) as f32 / span));
    let painter = ui.painter();

    // Tier boundaries in range, at most 4.
    let first = min.div_euclid(100) + i64::from(min.rem_euclid(100) != 0);
    for elo in (first..=max.div_euclid(100)).map(|n| n * 100).filter(|e| *e > min && *e < max).take(4) {
        painter.hline(rect.x_range(), y_of((elo - min) as f32 / span), Stroke::new(1.0, BORDER));
    }
    let points: Vec<Pos2> = (0..count).map(point).collect();
    let mut area = Mesh::default();
    let fill = alpha(PRIMARY, 0.1);
    for (i, p) in points.iter().enumerate() {
        area.colored_vertex(*p, fill);
        area.colored_vertex(pos2(p.x, rect.bottom()), fill);
        if i > 0 {
            let base = (i as u32 - 1) * 2;
            area.add_triangle(base, base + 1, base + 2);
            area.add_triangle(base + 1, base + 3, base + 2);
        }
    }
    painter.add(Shape::mesh(area));
    painter.add(Shape::line(points.clone(), Stroke::new(2.0, PRIMARY)));

    // Snap to the nearest match under the pointer; arrows step while focused.
    let mut active: Option<usize> = ui.data(|d| d.get_temp(id));
    if let Some(pointer) = response.hover_pos() {
        let frac = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        active = Some((frac * (count - 1) as f32).round() as usize);
    } else if response.has_focus() {
        let (left, right) = ui.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::ArrowLeft), i.consume_key(Modifiers::NONE, Key::ArrowRight)));
        let mut i = active.unwrap_or(count - 1);
        if left {
            i = i.saturating_sub(1);
        }
        if right {
            i = (i + 1).min(count - 1);
        }
        active = Some(i);
        ui.painter().rect_stroke(rect, RADIUS_SM, Stroke::new(2.0, alpha(RING, 0.5)), StrokeKind::Outside);
    } else {
        active = None;
    }
    ui.data_mut(|d| {
        if let Some(i) = active {
            d.insert_temp(id, i);
        } else {
            d.remove_temp::<usize>(id);
        }
    });

    if let Some(i) = active.filter(|i| *i < count) {
        let p = at(i);
        let here = points[i];
        let painter = ui.painter();
        painter.vline(here.x, rect.y_range(), Stroke::new(1.0, alpha(FOREGROUND, 0.25)));
        for q in &points {
            painter.circle_filled(*q, 3.0, alpha(PRIMARY, 0.6));
        }
        painter.circle(here, 5.0, PRIMARY, Stroke::new(0.0, CARD));
        painter.circle_stroke(here, 6.0, Stroke::new(2.0, CARD));

        // The tooltip sits beside the point, vertically centred, over everything.
        let tip = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, id));
        let lines = [
            txt(format!("{} {unit}", p.rr)).lg().line(22.5).display().bold().galley(ui, f32::INFINITY),
            tier_name(cx, p.tier.id, &p.tier.name).sm().galley(ui, f32::INFINITY),
            txt(format!("{} {unit}", signed(p.last_change))).semibold().color(tone(p.last_change)).galley(ui, f32::INFINITY),
            txt(format!("{} · {}", p.map.name, i18n::full_date(parse_ms(&p.date).unwrap_or(0)))).xs().muted().galley(ui, f32::INFINITY),
        ];
        let inner = lines.iter().map(|g| g.size().x).fold(0.0, f32::max);
        let size = Vec2::new((inner + 26.0).max(128.0), lines.iter().map(|g| g.size().y).sum::<f32>() + 4.0 + 18.0);
        let to_right = here.x < rect.center().x;
        let left = if to_right { here.x + 12.0 } else { here.x - 12.0 - size.x };
        let boxed = Rect::from_min_size(pos2(left, rect.center().y - size.y / 2.0), size);
        tip.add(shadow_md().as_shape(boxed, RADIUS));
        tip.rect(boxed, RADIUS, POPOVER, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let mut y = boxed.top() + 9.0;
        for (n, galley) in lines.into_iter().enumerate() {
            if n == 2 {
                y += 4.0;
            }
            let height = galley.size().y;
            tip.galley(pos2(boxed.left() + 13.0, y), galley, FOREGROUND);
            y += height;
        }
    }

    // The last 20 results as dashes.
    ui.add_space(8.0);
    let recent = count.min(20);
    let per_row = (((width + 4.0) / 14.0).floor() as usize).max(1);
    let rows = recent.div_ceil(per_row);
    let (dots, _) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * 6.0 + (rows - 1) as f32 * 4.0), Sense::hover());
    for n in 0..recent {
        let p = at(count - recent + n);
        let dash = Rect::from_min_size(dots.min + Vec2::new((n % per_row) as f32 * 14.0, (n / per_row) as f32 * 10.0), Vec2::new(10.0, 6.0));
        ui.painter().rect_filled(dash, 3.0, if p.last_change == 0 { DRAW } else { tone(p.last_change) });
        let response = ui.interact(dash, id.with(("dash", n)), Sense::hover());
        if response.hovered() {
            let tip = format!("{} {} {unit}", p.map.name, signed(p.last_change));
            crate::widgets::tooltip(ui, &response, &tip, crate::widgets::Side::Top);
        }
    }
}
