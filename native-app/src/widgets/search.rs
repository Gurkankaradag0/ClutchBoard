//! `RiotIdSearch`: the Riot ID box with autocomplete from recent searches and seen players.

use crate::app::Cx;
use crate::i18n::{self, t};
use crate::icons::Icon;
use crate::images::img;
use crate::router::Route;
use crate::scroll::Tracked;
use crate::text::{rich, txt};
use crate::theme::*;
use crate::widgets::{TextField, rank};
use clutchboard_core::assets::img as urls;
use clutchboard_core::stores::parse_riot_id;
use clutchboard_core::suggest::{Source, Suggestion};
use egui::{Align2, CursorIcon, Id, Key, LayerId, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

fn scrolled_id() -> Id {
    Id::unique("page-scrolled")
}

fn list_id() -> Id {
    Id::unique("riot-list-layer")
}

/// The page under a search box moved: the next pass closes its list and drops its focus.
pub fn page_scrolled(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(scrolled_id(), pass));
    ctx.request_repaint();
}

/// Is the suggestion list the topmost thing at `at`?
pub fn over_list(ctx: &egui::Context, at: egui::Pos2) -> bool {
    ctx.data(|d| d.get_temp::<LayerId>(list_id())).is_some_and(|list| ctx.layer_id_at(at) == Some(list))
}

#[derive(Default)]
pub struct RiotSearch {
    value: String,
    open: bool,
    active: Option<usize>,
    error: bool,
    /// Suggestions of `for_value`.
    suggestions: Vec<Suggestion>,
    for_value: Option<String>,
    focused_once: bool,
}

/// `large`: the search page's (56px, submit button); else the top bar's (36px).
#[derive(Clone, Copy)]
pub struct SearchStyle {
    pub large: bool,
    pub autofocus: bool,
}

impl RiotSearch {
    /// Takes the available width. Navigates to the profile on submit.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut Cx, style: SearchStyle) {
        let large = style.large;
        let id = ui.scope_id().with(("riot-search", large));
        let field = Id::unique("field").with(id);
        let pass = ui.ctx().cumulative_pass_nr();
        if ui.data(|d| d.get_temp::<u64>(scrolled_id())).is_some_and(|at| at + 1 == pass) {
            self.open = false;
            self.active = None;
            ui.memory_mut(|m| m.surrender_focus(field));
        }
        let focused = ui.memory(|m| m.has_focus(field));
        let mut go: Option<Route> = None;
        let mut submit = false;
        let mut keyed = false;
        // Keys are read before the text field sees them.
        if focused {
            let n = self.suggestions.len();
            ui.input_mut(|input| {
                if input.consume_key(Modifiers::NONE, Key::ArrowDown) && n > 0 {
                    self.open = true;
                    keyed = true;
                    self.active = Some(self.active.map_or(0, |i| (i + 1) % n));
                }
                if input.consume_key(Modifiers::NONE, Key::ArrowUp) && n > 0 {
                    self.open = true;
                    keyed = true;
                    self.active = Some(self.active.map_or(n - 1, |i| (i + n - 1) % n));
                }
                if input.consume_key(Modifiers::NONE, Key::Escape) {
                    self.open = false;
                }
                submit |= input.consume_key(Modifiers::NONE, Key::Enter);
            });
        }

        let height = if large { 56.0 } else { 36.0 };
        let width = ui.available_width();
        let submit_label = txt(t("search.submit")).base().display().semibold().tracking(0.05).uppercase();
        let submit_width = if large { submit_label.width(ui) + 64.0 } else { 0.0 };
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        let input = Rect::from_min_size(row.min, Vec2::new(width - if large { submit_width + 8.0 } else { 0.0 }, height));
        let response = {
            let mut child = ui.new_child(UiBuilder::new().max_rect(input));
            TextField::new(id, &mut self.value)
                .hint(t("search.placeholder"))
                .icon(Icon::Search, if large { 20.0 } else { 16.0 })
                .height(height)
                // `md:text-sm` of the base input wins over `text-lg`.
                .font(14.0)
                .fill(CARD)
                .invalid(self.error)
                .focus(style.autofocus && !self.focused_once)
                .show(&mut child)
        };
        self.focused_once = true;
        if large {
            let button = Rect::from_min_max(egui::pos2(input.right() + 8.0, row.top()), row.max);
            let pressed = ui.interact(button, id.with("submit"), Sense::click()).on_hover_cursor(CursorIcon::Default);
            pressed.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("search.submit")));
            ui.painter().rect_filled(button, RADIUS, if pressed.hovered() { alpha(PRIMARY, 0.9) } else { PRIMARY });
            submit_label.color(PRIMARY_FOREGROUND).paint(ui, button.center(), Align2::CENTER_CENTER);
            submit |= pressed.clicked();
        }
        if response.changed() {
            self.error = false;
            self.open = true;
            self.active = None;
        }
        if response.gained_focus() {
            self.open = true;
        }
        if self.open && self.for_value.as_deref() != Some(self.value.as_str()) {
            self.suggestions = cx.services.core.suggestions(&self.value);
            self.for_value = Some(self.value.clone());
        }
        // Never hang a list from a box that is out of sight.
        let shown = self.open && !self.suggestions.is_empty() && ui.is_rect_visible(row);

        if self.error {
            ui.add_space(8.0);
            ui.add(txt(t("search.invalid")).color(LOSS));
        }

        if shown {
            // As wide as the form (input and button).
            let list_width = width;
            let area = egui::Area::new(id.with("list")).order(egui::Order::Foreground).fixed_pos(row.left_bottom() + Vec2::new(0.0, 4.0));
            // Kept on screen it would slide up over its own box.
            let area = area.constrain(false);
            // As tall as the window leaves room for; the rest scrolls.
            let full = self.suggestions.len() as f32 * 48.0 + 10.0;
            let fit = (ui.ctx().content_rect().bottom() - row.bottom() - 12.0).max(106.0);
            let layer = area.layer();
            ui.data_mut(|d| {
                if full > fit {
                    d.remove::<LayerId>(list_id());
                } else {
                    d.insert_temp(list_id(), layer);
                }
            });
            let inner = area.show(ui.ctx(), |ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(list_width, full.min(fit)), Sense::click());
                ui.painter().add(crate::widgets::shadow_md().as_shape(rect, RADIUS));
                ui.painter().rect(rect, RADIUS, POPOVER, Stroke::new(1.0, BORDER), StrokeKind::Inside);
                let mut body = ui.new_child(UiBuilder::new().max_rect(rect.shrink2(Vec2::new(1.0, 5.0))));
                egui::ScrollArea::vertical()
                    .id_salt("options")
                    .auto_shrink(false)
                    .show(&mut body, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        for (i, s) in self.suggestions.iter().enumerate() {
                            let (item, _) = ui.allocate_exact_size(Vec2::new(list_width - 2.0, 48.0), Sense::hover());
                            let r = ui.interact(item, id.with(("option", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                            r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, self.active == Some(i), format!("{}#{}", s.name, s.tag)));
                            // A still pointer must not take the choice back from the arrow keys.
                            if r.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                                self.active = Some(i);
                            }
                            if r.clicked() {
                                go = Some(Route::player(s.puuid.clone(), s.name.clone(), s.tag.clone()));
                            }
                            if self.active == Some(i) {
                                ui.painter().rect_filled(item, 0.0, ACCENT);
                                if keyed {
                                    r.scroll_to_me(None);
                                }
                            }
                            suggestion_row(ui, item, s, &self.value);
                        }
                    })
                    .tracked(&body);
            });
            // Clicking outside both closes the list.
            let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !inner.response.rect.contains(p) && !row.contains(p)));
            if outside || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Tab))) {
                self.open = false;
            }
        }

        if submit && go.is_none() {
            let pick = shown.then(|| self.active.and_then(|i| self.suggestions.get(i))).flatten();
            // A typed ID has no puuid: whoever owns it now is meant.
            match pick.map(|s| Route::player(s.puuid.clone(), s.name.clone(), s.tag.clone())).or_else(|| parse_riot_id(&self.value).map(|(name, tag)| Route::profile(name, tag))) {
                Some(route) => go = Some(route),
                None => self.error = true,
            }
        }
        if let Some(route) = go {
            self.value.clear();
            self.open = false;
            self.active = None;
            self.for_value = None;
            self.suggestions.clear();
            ui.memory_mut(|m| m.surrender_focus(field));
            cx.nav.push(route);
        }
    }
}

fn suggestion_row(ui: &Ui, item: Rect, s: &Suggestion, value: &str) {
    let mid = item.center().y;
    let avatar = Rect::from_min_size(egui::pos2(item.left() + 12.0, mid - 16.0), Vec2::splat(32.0));
    img(urls::card_small(&s.card)).rounding(RADIUS_SM as u8).paint_at(ui, avatar);

    // Right side: rank, region, source.
    let mut right = item.right() - 12.0;
    if let Some(tier) = s.tier.filter(|t| *t > 2) {
        rank::paint_rank_icon(ui, tier, Rect::from_min_size(egui::pos2(right - 24.0, mid - 12.0), Vec2::splat(24.0)));
    }
    right -= 24.0 + 12.0;
    txt(s.region.as_str()).px(11.0).muted().uppercase().paint(ui, egui::pos2(right, mid), Align2::RIGHT_CENTER);
    right -= 32.0 + 12.0;
    match s.source {
        Source::Favorite => Icon::StarFilled.paint(ui, egui::pos2(right - 7.0, mid), 14.0, GOLD),
        Source::Recent => Icon::Clock.paint(ui, egui::pos2(right - 7.0, mid), 14.0, MUTED_FOREGROUND),
        Source::Seen => {}
    }
    right -= 14.0 + 12.0;

    // The matched part of the name is bold.
    let query = i18n::lower(value.trim().split('#').next().unwrap_or(""));
    let lower = i18n::lower(&s.name);
    let found = (!query.is_empty()).then(|| lower.find(&query)).flatten().filter(|_| lower.len() == s.name.len());
    let mut parts = Vec::new();
    match found.and_then(|i| Some((s.name.get(..i)?, s.name.get(i..i + query.len())?, s.name.get(i + query.len()..)?))) {
        Some((before, hit, after)) => {
            parts.push(txt(before).muted());
            parts.push(txt(hit).semibold());
            parts.push(txt(after).muted());
        }
        None => parts.push(txt(s.name.as_str()).muted()),
    }
    parts.push(txt(format!(" #{}", s.tag)).color(alpha(MUTED_FOREGROUND, 0.7)));
    let left = avatar.right() + 12.0;
    let galley = ui.painter().layout_job(rich(&parts, right - left));
    ui.painter().galley(egui::pos2(left, mid - galley.size().y / 2.0), galley, FOREGROUND);
}
