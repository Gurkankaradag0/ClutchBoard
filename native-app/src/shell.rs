//! The app shell: the icon rail, the top bar and the scrolling page area.

use crate::app::Cx;
use crate::i18n::t;
use crate::icons::Icon;
use crate::pages::Page;
use crate::query::{Options, Queries};
use crate::router::{Nav, Route};
use crate::scroll::Tracked;
use crate::services::Services;
use crate::theme::*;
use crate::widgets::button::{self, Variant};
use crate::widgets::{self, RiotSearch, SearchStyle, Side, tooltip};
use egui::{CursorIcon, Id, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use std::time::{Duration, Instant};

pub const RAIL: f32 = 64.0;
pub const TOPBAR: f32 = 56.0;
/// How long a restored scroll position is retried while the page's content arrives.
const RESTORE_FOR: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Shell {
    search: RiotSearch,
    /// History entry on screen.
    entry: Option<u64>,
    /// (target offset, give up at).
    restore: Option<(f32, Instant)>,
    /// (entry, offset, largest offset) of the page as last drawn.
    seen: Option<(u64, f32, f32)>,
}

impl Shell {
    /// Puts the current entry's saved offset back on the next pass (its content was dropped).
    pub fn restore_scroll(&mut self) {
        self.entry = None;
    }
}

/// Did the user move the page? A layout that shrank under the old offset clamps it, and a text
/// field that scrolls itself into view comes without wheel or button.
fn user_scrolled(before: f32, offset: f32, max: f32, wheel: bool, button: bool) -> bool {
    (wheel || button) && (offset - before.min(max)).abs() > 0.1
}

/// Is Valorant running and signed in? (`useLocalStatus`: asked when shown and on focus.)
fn valorant_running(q: &Queries, services: &Services) -> bool {
    let riot = services.core.riot.clone();
    let options = Options::stale(std::time::Duration::from_secs(5)).on_focus();
    let status = q.get("local/status", options, move || async move {
        #[cfg(feature = "shots")]
        if let Some(fixture) = crate::fixtures::get() {
            return Ok(fixture.status.clone());
        }
        riot.status().await
    });
    status.data.is_some_and(|s| s.is_some())
}

fn rail_link(ui: &mut Ui, rect: Rect, glyph: Icon, label: &str, active: bool, dot: bool) -> bool {
    let response = ui.interact(rect, Id::unique(("rail", label)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    let lit = active || response.hovered();
    if lit {
        ui.painter().rect_filled(rect, RADIUS, ACCENT);
    }
    glyph.paint(ui, rect.center(), 20.0, if lit { FOREGROUND } else { MUTED_FOREGROUND });
    if active {
        let bar = Rect::from_min_size(egui::pos2(rect.left() - 10.0, rect.top() + 8.0), Vec2::new(2.0, rect.height() - 16.0));
        ui.painter().rect_filled(bar, 1.0, PRIMARY);
    }
    if dot {
        let center = rect.right_top() + Vec2::new(-10.0, 10.0);
        ui.painter().circle(center, 4.0, WIN, Stroke::new(2.0, CARD));
    }
    tooltip(ui, &response, label, Side::Right);
    response.clicked()
}

fn rail(ui: &mut Ui, rect: Rect, nav: &mut Nav, running: bool) {
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, alpha(CARD, 0.6));
    painter.vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, BORDER));
    let center = rect.left() + (RAIL - 1.0) / 2.0;
    let route = nav.current().route.clone();
    let mut go = None;

    let mark = Rect::from_center_size(egui::pos2(center, rect.top() + 32.0), Vec2::splat(32.0));
    let response = ui.interact(mark, Id::unique("rail-mark"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("app.name")));
    let shape = Rect::from_center_size(mark.center(), Vec2::new(32.0, 32.0 * 568.0 / 616.0));
    Icon::Mark.image(PRIMARY, 32.0).paint_at(ui, shape);
    if response.clicked() {
        go = Some(Route::Search);
    }

    let link = |top: f32| Rect::from_min_size(egui::pos2((center - 22.0).floor() + 0.5, top), Vec2::splat(44.0));
    let items = [
        (Route::Search, Icon::Search, "nav.search", matches!(route, Route::Search), false),
        (Route::Me, Icon::UserRound, "nav.me", matches!(route, Route::Me), running),
        (Route::Live { of: None }, Icon::Crosshair, "nav.live", matches!(route, Route::Live { .. }), running),
        (Route::GameSettings, Icon::SlidersHorizontal, "nav.gameSettings", matches!(route, Route::GameSettings), false),
    ];
    for (i, (to, glyph, label, active, dot)) in items.into_iter().enumerate() {
        if rail_link(ui, link(rect.top() + 72.0 + 52.0 * i as f32), glyph, t(label), active, dot) {
            go = Some(to);
        }
    }
    if rail_link(ui, link(rect.bottom() - 60.0), Icon::Settings, t("nav.settings"), matches!(route, Route::Settings), false) {
        go = Some(Route::Settings);
    }
    if let Some(to) = go.filter(|to| *to != route) {
        nav.push(to);
    }
}

fn top_bar(shell: &mut Shell, ui: &mut Ui, rect: Rect, cx: &mut Cx) {
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, BORDER));
    let back = Rect::from_min_size(egui::pos2(rect.left() + 24.0, rect.top() + 11.5), Vec2::splat(32.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(back));
    if !cx.nav.can_back() {
        child.disable();
    }
    if button::icon(&mut child, Variant::Ghost, Icon::ArrowLeft, t("nav.back"), 32.0).clicked() {
        cx.nav.back();
    }
    let width = 448.0_f32.min(rect.right() - 24.0 - (back.right() + 12.0));
    let field = Rect::from_min_size(egui::pos2(back.right() + 12.0, rect.top() + 9.5), Vec2::new(width, 36.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(field));
    shell.search.show(&mut child, cx, SearchStyle { large: false, autofocus: false });
}

pub fn show(shell: &mut Shell, ui: &mut Ui, page: &mut Page, nav: &mut Nav, q: &Queries, services: &Services) {
    let full = ui.max_rect();
    let running = valorant_running(q, services);
    let left = Rect::from_min_size(full.min, Vec2::new(RAIL, full.height()));
    rail(ui, left, nav, running);

    let main = Rect::from_min_max(egui::pos2(left.right(), full.top()), full.max);
    let home = nav.current().route == Route::Search;
    let area = if home { main } else { Rect::from_min_max(main.min + Vec2::new(0.0, TOPBAR), main.max) };
    if !home {
        let bar = Rect::from_min_size(main.min, Vec2::new(main.width(), TOPBAR));
        let route = nav.current().route.clone();
        let mut cx = Cx { route, nav, q, services, viewport: area, ctx: ui.ctx().clone() };
        top_bar(shell, ui, bar, &mut cx);
    }

    // A new history entry: top after a push, the saved offset after back or forward.
    let entry = nav.current().clone();
    if shell.entry != Some(entry.key) {
        shell.entry = Some(entry.key);
        shell.restore = Some((entry.scroll, Instant::now() + RESTORE_FOR));
    }
    if !page.accepts(&entry.route) {
        *page = Page::new(&entry.route);
    }

    let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt("page").layout(egui::Layout::top_down(egui::Align::Min)));
    child.set_clip_rect(area);
    child.spacing_mut().item_spacing = Vec2::ZERO;
    let mut scroll = egui::ScrollArea::vertical().id_salt("page-scroll").auto_shrink([false, false]).animated(false);
    // Read before the area takes it.
    let (wheel, button, pointer) = ui.input(|i| (i.smooth_scroll_delta().y, i.pointer.any_down(), i.pointer.latest_pos()));
    let seen = shell.seen.filter(|s| s.0 == entry.key);
    if let Some((target, _)) = shell.restore {
        // Past the end of a page that is still loading, the rubber band would pull the offset back
        // and keep that velocity after the content arrives.
        child.spacing_mut().scroll.kinetic.rubber_band = false;
        scroll = scroll.vertical_scroll_offset(target);
    } else if let Some((_, offset, max)) = seen
        && wheel != 0.0
        && pointer.is_some_and(|p| widgets::search::over_list(ui.ctx(), p))
    {
        // The suggestions don't scroll: the wheel over them moves the page.
        scroll = scroll.vertical_scroll_offset((offset - wheel).clamp(0.0, max));
        ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
    }
    let output = scroll
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            ui.push_id(entry.key, |ui| {
                let mut cx = Cx { route: entry.route.clone(), nav, q, services, viewport: area, ctx: ui.ctx().clone() };
                page.ui(ui, &mut cx);
            });
        })
        .tracked(&child);
    let offset = output.state.clamped_offset().y;
    let max = (output.content_size.y - output.inner_rect.height()).max(0.0);
    if shell.restore.is_none() && seen.is_some_and(|(_, before, _)| user_scrolled(before, offset, max, wheel != 0.0, button)) {
        // Nothing anchored to the content may stay behind.
        egui::Popup::close_all(ui.ctx());
        widgets::search::page_scrolled(ui.ctx());
    }
    shell.seen = Some((entry.key, offset, max));
    // Nothing navigated while drawing: the offset belongs to the entry on screen.
    if nav.current().key == entry.key {
        match &mut shell.restore {
            Some((target, until)) => {
                if (offset - *target).abs() <= 2.0 || Instant::now() >= *until || wheel != 0.0 {
                    shell.restore = None;
                } else {
                    ui.ctx().request_repaint();
                }
            }
            None => nav.current_mut().scroll = offset,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::user_scrolled;

    #[test]
    fn only_the_user_moving_the_page_counts() {
        assert!(user_scrolled(0.0, 100.0, 500.0, true, false), "wheel");
        assert!(user_scrolled(200.0, 50.0, 500.0, false, true), "scrollbar drag");
        assert!(!user_scrolled(500.0, 500.0, 500.0, true, false), "wheel at the end");
        assert!(!user_scrolled(0.0, 0.0, 0.0, true, false), "nothing to scroll");
        assert!(!user_scrolled(400.0, 300.0, 300.0, true, false), "the content shrank");
        assert!(!user_scrolled(0.0, 40.0, 500.0, false, false), "scrolled into view while typing");
    }
}
