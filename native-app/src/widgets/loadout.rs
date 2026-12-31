//! Skins of a player: the collection banner with its spray wheel, the buy
//! menu and the small tiles of the live match.

use crate::i18n::{self, t};
use crate::images::img;
use crate::text::{heading, txt};
use crate::theme::*;
use clutchboard_core::assets::{BUY_MENU, SkinIndex, SkinInfo, img as urls};
use clutchboard_core::local::{Equipped, ExpressionItem, Identity};
use egui::{Align2, Color32, CornerRadius, Mesh, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

fn white(opacity: f32) -> Color32 {
    alpha(Color32::WHITE, opacity)
}

pub fn tier_color(skin: &SkinInfo) -> Option<Color32> {
    skin.tier_color.as_deref().and_then(parse_hex)
}

/// Spray / flex wheel, items spaced evenly clockwise from the top.
fn wheel(ui: &Ui, rect: Rect, items: &[ExpressionItem]) {
    let center = rect.center();
    let side = rect.width();
    ui.painter().circle(center, side / 2.0, Color32::from_black_alpha(115), Stroke::new(1.0, white(0.15)));
    ui.painter().circle_stroke(center, 6.0, Stroke::new(1.0, white(0.3)));
    // Item radius pulled in for larger wheels so items stay inside the circle.
    let (radius, item) = if items.len() > 4 { (0.31 * side, 44.0) } else { (0.29 * side, 52.0) };
    for (i, expression) in items.iter().enumerate() {
        let angle = i as f32 / items.len() as f32 * TAU - FRAC_PI_2;
        let at = center + radius * vec2(angle.cos(), angle.sin());
        img(urls::expression(expression)).contain().bare().paint_at(ui, Rect::from_center_size(at, Vec2::splat(item)));
    }
}

/// Account level on top of the preferred level border.
fn level_badge(ui: &mut Ui, identity: &Identity) {
    let Some(level) = identity.account_level.filter(|_| !identity.hide_account_level) else { return };
    let (rect, _) = ui.allocate_exact_size(vec2(96.0, 36.0), Sense::hover());
    if let Some(border) = identity.preferred_level_border_id.as_deref().filter(|b| !b.is_empty() && !b.starts_with("00000000")) {
        img(urls::level_border(border)).contain().bare().paint_at(ui, rect);
    }
    let text = heading(level.to_string()).sm().bold();
    text.clone().color(Color32::from_black_alpha(230)).paint(ui, rect.center() + vec2(0.0, 1.0), Align2::CENTER_CENTER);
    text.color(FOREGROUND).paint(ui, rect.center(), Align2::CENTER_CENTER);
}

/// `bg-linear-to-r from-black/80 via-black/40 to-black/60`.
fn shade(ui: &Ui, rect: Rect) {
    let mut mesh = Mesh::default();
    let stops = [(rect.left(), 204), (rect.center().x, 102), (rect.right(), 153)];
    for (x, a) in stops {
        mesh.colored_vertex(pos2(x, rect.top()), Color32::from_black_alpha(a));
        mesh.colored_vertex(pos2(x, rect.bottom()), Color32::from_black_alpha(a));
    }
    for base in [0, 2] {
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 1, base + 3, base + 2);
    }
    ui.painter().add(mesh);
}

/// Wide player card with level, name and spray wheel. `name` draws the name block.
fn banner(ui: &mut Ui, identity: &Identity, expressions: &[ExpressionItem], name: impl FnOnce(&mut Ui)) {
    let width = ui.available_width();
    // The name column is centred by the height it had last frame.
    let memory = ui.scope_id().with("banner-name");
    let name_height: f32 = ui.data(|d| d.get_temp(memory)).unwrap_or(80.0);
    let height = (name_height + 40.0).max(192.0).max(if expressions.is_empty() { 0.0 } else { 216.0 });
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let card = identity.player_card_id.as_deref().filter(|c| !c.is_empty());
    ui.painter().rect_filled(rect, RADIUS, CARD);
    if let Some(card) = card {
        img(urls::card_wide(card)).rounding(CornerRadius::same(RADIUS as u8)).bare().paint_at(ui, rect.shrink(1.0));
    }
    shade(ui, rect.shrink(1.0));
    ui.painter().rect_stroke(rect, RADIUS, Stroke::new(1.0, BORDER), StrokeKind::Inside);

    let mut left = rect.left() + 20.0;
    if let Some(card) = card {
        let small = Rect::from_min_size(pos2(left, rect.center().y - 48.0), Vec2::splat(96.0));
        img(urls::card_small(card)).rounding(CornerRadius::same(4)).paint_at(ui, small);
        ui.painter().rect_stroke(small, 4.0, Stroke::new(2.0, white(0.25)), StrokeKind::Inside);
        left = small.right() + 16.0;
    }
    let wheel_side = if expressions.is_empty() { 0.0 } else { 176.0 };
    let column = Rect::from_min_max(pos2(left, rect.center().y - name_height / 2.0), pos2((rect.right() - 36.0 - wheel_side).max(left + 40.0), rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(column).layout(egui::Layout::top_down(egui::Align::Min)));
    child.spacing_mut().item_spacing.y = 6.0;
    name(&mut child);
    level_badge(&mut child, identity);
    let used = child.min_rect().height();
    if (used - name_height).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(memory, used));
        ui.ctx().request_repaint();
    }
    if !expressions.is_empty() {
        wheel(ui, Rect::from_min_size(pos2(rect.right() - 20.0 - wheel_side, rect.center().y - wheel_side / 2.0), Vec2::splat(wheel_side)), expressions);
    }
}

fn buddy(ui: &Ui, level: Option<&str>, rect: Rect) {
    if let Some(level) = level.filter(|l| !l.is_empty()) {
        img(urls::buddy(level)).contain().bare().paint_at(ui, rect);
    }
}

fn gradient(ui: &Ui, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    ui.painter().add(mesh);
}

fn buy_tile(ui: &mut Ui, skin: &SkinInfo, buddy_level: Option<&str>) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 112.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    gradient(ui, rect.shrink(1.0), white(0.06), white(0.02));
    ui.painter().rect_stroke(rect, RADIUS_SM, Stroke::new(1.0, white(if response.hovered() { 0.3 } else { 0.1 })), StrokeKind::Inside);
    if let Some(color) = tier_color(skin) {
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 1.0, rect.bottom() - 3.0), rect.max - vec2(1.0, 1.0)), 0.0, color);
    }
    let inner = rect.shrink(11.0);
    let cost = (skin.cost > 0).then(|| format!("¤ {}", i18n::fmt_int(skin.cost as f64)));
    let cost_width = cost.as_ref().map_or(0.0, |c| txt(c.as_str()).px(11.0).line(16.0).tracking(0.05).width(ui) + 6.0);
    txt(skin.weapon_name.as_str()).px(11.0).line(16.0).tracking(0.05).uppercase().muted().truncate().paint_max(ui, inner.left_top(), Align2::LEFT_TOP, inner.width() - cost_width);
    if let Some(cost) = cost {
        txt(cost).px(11.0).line(16.0).tracking(0.05).muted().paint(ui, inner.right_top(), Align2::RIGHT_TOP);
    }
    let picture = Rect::from_min_max(inner.min + vec2(0.0, 22.0), inner.max - vec2(0.0, 22.0));
    let picture = if response.hovered() { picture.scale_from_center(1.05) } else { picture };
    img(skin.image.as_str()).contain().bare().paint_at(ui, picture);
    txt(skin.skin_name.as_str()).xs().medium().truncate().paint_max(ui, inner.left_bottom(), Align2::LEFT_BOTTOM, inner.width());
    buddy(ui, buddy_level, Rect::from_min_size(rect.max - vec2(34.0, 52.0), Vec2::splat(28.0)));
    response.on_hover_text(skin.skin_name.as_str());
}

/// All weapons in buy menu layout; unequipped ones use the default skin.
fn buy_menu(ui: &mut Ui, guns: &[Equipped], skins: &SkinIndex) {
    let columns = if ui.ctx().content_rect().width() >= 1024.0 { 4 } else { 2 };
    let width = ui.available_width();
    let column_width = ((width - 16.0 * (columns - 1) as f32) / columns as f32).floor();
    let top = ui.cursor().top();
    let left = ui.cursor().left();
    let mut row_top = top;
    let mut bottom = top;
    for (i, categories) in BUY_MENU.iter().enumerate() {
        if i > 0 && i % columns == 0 {
            row_top = bottom + 24.0;
        }
        let x = left + (i % columns) as f32 * (column_width + 16.0);
        let rect = Rect::from_min_size(pos2(x, row_top), vec2(column_width, f32::INFINITY));
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("buy", i)).layout(egui::Layout::top_down(egui::Align::Min)));
        child.spacing_mut().item_spacing.y = 8.0;
        for (n, category) in categories.iter().enumerate() {
            if n > 0 {
                child.add_space(8.0);
            }
            let (head, _) = child.allocate_exact_size(vec2(column_width, 21.0), Sense::hover());
            heading(t(&format!("local.categories.{category}"))).xs().semibold().tracking(0.2).uppercase().muted().paint(&child, head.left_top(), Align2::LEFT_TOP);
            child.painter().rect_filled(Rect::from_min_max(pos2(head.left(), head.bottom() - 1.0), head.max), 0.0, white(0.1));
            for id in &skins.order {
                if !skins.weapons.get(id).is_some_and(|w| w.category.ends_with(category)) {
                    continue;
                }
                let equipped = guns.iter().find(|g| &g.weapon_id == id).cloned().unwrap_or_else(|| Equipped { weapon_id: id.clone(), ..Equipped::default() });
                if let Some(skin) = skins.resolve(&equipped) {
                    buy_tile(&mut child, skin, equipped.buddy_level_id.as_deref());
                }
            }
        }
        bottom = bottom.max(child.min_rect().bottom());
    }
    ui.allocate_exact_size(vec2(width, bottom - top), Sense::hover());
}

/// Banner and buy menu, shared by the Live Match dialog, My Account and the inventory window.
pub fn loadout_view(ui: &mut Ui, identity: &Identity, guns: &[Equipped], expressions: &[ExpressionItem], skins: &SkinIndex, name: impl FnOnce(&mut Ui)) {
    banner(ui, identity, expressions, name);
    ui.add_space(24.0 - ui.spacing().item_spacing.y);
    buy_menu(ui, guns, skins);
}

/// Compact equipped skin (`h-14 w-28`); the bottom edge uses the rarity colour.
pub fn skin_tile(ui: &mut Ui, skin: &SkinInfo, buddy_level: Option<&str>, width: f32) {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 56.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().rect(rect, RADIUS, CARD, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    if let Some(color) = tier_color(skin) {
        ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 2.0, rect.bottom() - 2.0), rect.max - vec2(2.0, 0.0)), 0.0, color);
    }
    img(skin.image.as_str()).contain().bare().paint_at(ui, Rect::from_center_size(rect.center(), vec2(width - 16.0, 36.0)));
    buddy(ui, buddy_level, Rect::from_min_size(rect.max - vec2(20.0, 20.0), Vec2::splat(16.0)));
    response.on_hover_text(skin.skin_name.as_str());
}

/// The overlay panel's tiny tile (`h-6 w-14`, `h-8 w-20` when `large`).
pub fn mini_tile(ui: &mut Ui, skin: &SkinInfo, large: bool) -> egui::Response {
    let size = if large { vec2(80.0, 32.0) } else { vec2(56.0, 24.0) };
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, RADIUS_SM, white(0.05));
        if let Some(color) = tier_color(skin) {
            ui.painter().rect_filled(Rect::from_min_max(pos2(rect.left() + 1.0, rect.bottom() - 2.0), rect.max - vec2(1.0, 0.0)), 0.0, color);
        }
        img(skin.image.as_str()).contain().bare().paint_at(ui, rect.shrink2(vec2(4.0, 1.0)));
    }
    response.on_hover_text(format!("{}: {}", skin.weapon_name, skin.skin_name))
}
