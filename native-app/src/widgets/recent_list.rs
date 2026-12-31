//! Recent searches and favorites.

use crate::app::Cx;
use crate::i18n::{self, t};
use crate::icons::Icon;
use crate::images::img;
use crate::router::Route;
use crate::text::{heading, rich, txt};
use crate::theme::*;
use crate::widgets::{empty, paint_rank_icon};
use clutchboard_core::ClearRecent;
use clutchboard_core::assets::img as urls;
use clutchboard_core::stores::RecentEntry;
use egui::{Align2, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2};

const ROW: f32 = 70.0;

enum Action {
    Open(Route),
    Favorite(String),
    Remove(String),
}

fn row(ui: &mut Ui, e: &RecentEntry) -> Option<Action> {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return None;
    }
    let id = ui.scope_id().with(("recent", e.puuid.as_str()));
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, format!("{}#{}", e.name, e.tag)));
    // `group-hover`: also over the buttons.
    let hovered = ui.rect_contains_pointer(rect);
    let (fill, border) = if hovered { (over(CARD, alpha(ACCENT, 0.6)), BORDER) } else { (CARD, egui::Color32::TRANSPARENT) };
    ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, border), StrokeKind::Inside);

    let mid = rect.center().y;
    let avatar = Rect::from_min_size(pos2(rect.left() + 13.0, mid - 20.0), Vec2::splat(40.0));
    img(urls::card_small(&e.card)).rounding(RADIUS_SM as u8).paint_at(ui, avatar);

    let mut action = None;
    // Right side: remove (on hover), favourite, rank.
    let mut x = rect.right() - 13.0;
    let button = |ui: &Ui, x: f32, key: &str, label: &str| {
        let area = Rect::from_min_size(pos2(x - 28.0, mid - 14.0), Vec2::splat(28.0));
        let response = ui.interact(area, id.with(key), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        (area, response)
    };
    let (area, remove) = button(ui, x, "remove", t("search.remove"));
    if hovered || remove.has_focus() {
        Icon::X.paint(ui, area.center(), 16.0, if remove.hovered() { FOREGROUND } else { MUTED_FOREGROUND });
    }
    if remove.clicked() {
        action = Some(Action::Remove(e.puuid.clone()));
    }
    x -= 28.0 + 4.0;
    let (area, favorite) = button(ui, x, "favorite", t(if e.favorite { "search.unfavorite" } else { "search.favorite" }));
    if e.favorite {
        Icon::StarFilled.paint(ui, area.center(), 16.0, GOLD);
    } else {
        Icon::Star.paint(ui, area.center(), 16.0, if favorite.hovered() { GOLD } else { MUTED_FOREGROUND });
    }
    if favorite.clicked() {
        action = Some(Action::Favorite(e.puuid.clone()));
    }
    x -= 28.0 + 12.0;
    if let Some(tier) = e.tier {
        paint_rank_icon(ui, tier, Rect::from_min_size(pos2(x - 40.0, mid - 20.0), Vec2::splat(40.0)));
        x -= 40.0 + 12.0;
    }

    let left = avatar.right() + 12.0;
    let galley = ui.painter().layout_job(rich(&[txt(e.name.as_str()).base().medium(), txt(format!(" #{}", e.tag)).base().muted()], x - left));
    ui.painter().galley(pos2(left, mid - 24.0), galley, FOREGROUND);
    let when = format!("{} · {}", e.region, i18n::time_ago(e.at as i64));
    txt(when).xs().muted().uppercase().paint_max(ui, pos2(left, mid + 4.0), Align2::LEFT_TOP, x - left);

    if response.clicked() {
        action = Some(Action::Open(Route::player(e.puuid.clone(), e.name.clone(), e.tag.clone())));
    }
    action
}

/// The header line of a column.
fn title(ui: &mut Ui, text: &str, clear: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.0), Sense::hover());
    heading(text).semibold().muted().uppercase().paint(ui, rect.left_center(), Align2::LEFT_CENTER);
    let mut clicked = false;
    if clear {
        let label = txt(t("search.clear")).xs();
        let width = label.width(ui);
        let area = Rect::from_min_size(pos2(rect.right() - width, rect.top()), Vec2::new(width, 20.0));
        let response = ui.interact(area, ui.scope_id().with("clear"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("search.clear")));
        label.color(if response.hovered() { FOREGROUND } else { MUTED_FOREGROUND }).paint(ui, area.center(), Align2::CENTER_CENTER);
        clicked = response.clicked();
    }
    ui.add_space(12.0);
    clicked
}

pub fn recent_list(ui: &mut Ui, cx: &mut Cx) {
    let entries = cx.services.core.stores.recent();
    let (favorites, recent): (Vec<&RecentEntry>, Vec<&RecentEntry>) = entries.iter().partition(|e| e.favorite);
    // `lg:grid-cols-2 gap-8`.
    let two = ui.ctx().content_rect().width() >= 1024.0;
    let width = ui.available_width();
    let column = if two { (width - 32.0) / 2.0 } else { width };
    let origin = ui.cursor().min;
    let mut action = None;
    let mut clear = false;

    let left = Rect::from_min_size(origin, Vec2::new(column, f32::INFINITY));
    let mut a = ui.new_child(UiBuilder::new().max_rect(left).id_salt("recent"));
    a.spacing_mut().item_spacing = Vec2::ZERO;
    clear |= title(&mut a, t("search.recent"), !recent.is_empty());
    if recent.is_empty() {
        empty(&mut a, t("search.emptyRecent"));
    }
    for (i, e) in recent.iter().enumerate() {
        if i > 0 {
            a.add_space(6.0);
        }
        action = row(&mut a, e).or(action);
    }
    let mut bottom = a.min_rect().bottom();

    if !favorites.is_empty() {
        let at = if two { pos2(origin.x + column + 32.0, origin.y) } else { pos2(origin.x, bottom + 32.0) };
        let mut b = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(at, Vec2::new(column, f32::INFINITY))).id_salt("favorites"));
        b.spacing_mut().item_spacing = Vec2::ZERO;
        title(&mut b, t("search.favorites"), false);
        for (i, e) in favorites.iter().enumerate() {
            if i > 0 {
                b.add_space(6.0);
            }
            action = row(&mut b, e).or(action);
        }
        bottom = bottom.max(b.min_rect().bottom());
    }
    ui.allocate_exact_size(Vec2::new(width, bottom - origin.y), Sense::hover());

    // Changing the list deletes archives: off the UI thread.
    let core = cx.services.core.clone();
    let ctx = ui.ctx().clone();
    let run = |job: Box<dyn FnOnce(&clutchboard_core::Core) + Send>| {
        cx.services.runtime.spawn_blocking(move || {
            job(&core);
            ctx.request_repaint();
        });
    };
    if clear {
        for e in &recent {
            cx.q.remove(&format!("derived/{}", e.puuid));
        }
        run(Box::new(|core| core.clear_recent(ClearRecent::Others)));
        return;
    }
    match action {
        Some(Action::Open(route)) => cx.navigate(route),
        Some(Action::Favorite(puuid)) => run(Box::new(move |core| core.stores.toggle_favorite(&puuid))),
        Some(Action::Remove(puuid)) => {
            cx.q.remove(&format!("derived/{puuid}"));
            run(Box::new(move |core| core.remove_player(&puuid)));
        }
        None => {}
    }
}
