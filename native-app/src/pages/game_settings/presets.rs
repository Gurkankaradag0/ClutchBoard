//! The presets card, the category picker and `ApplyDialog`.

use super::actions::{self, Job};
use super::{Names, Page};
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::scroll::Tracked;
use crate::text::txt;
use crate::theme::*;
use crate::widgets::{BadgeKind, badge, button, card, checkbox_box, gs_kit};
use clutchboard_core::game_settings::{Account, Category, Preset, PresetData};
use egui::{Align2, CursorIcon, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

/// `Name#TAG`, else "Unknown account · 1234abcd".
pub fn known(names: &Names, puuid: &str) -> String {
    names.get(puuid).cloned().unwrap_or_else(|| format!("{} · {}", t("gs.unknown"), puuid.chars().take(8).collect::<String>()))
}

/// A bordered checkbox row (`Check`). `aside` is painted at the right in the win colour.
pub fn check_row(ui: &mut Ui, width: f32, checked: bool, label: &str, aside: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, checked, label));
    if ui.is_rect_visible(rect) {
        let (fill, border) = if checked { (alpha(PRIMARY, 0.08), alpha(PRIMARY, 0.6)) } else { (egui::Color32::TRANSPARENT, BORDER) };
        gs_kit::box_at(ui, rect, fill, border);
        checkbox_box(ui, Rect::from_center_size(rect.left_center() + Vec2::new(21.0, 0.0), Vec2::splat(16.0)), checked, response.hovered());
        let mut right = 13.0;
        if !aside.is_empty() {
            let at = txt(aside).xs().color(WIN).paint(ui, rect.right_center() - Vec2::new(13.0, 0.0), Align2::RIGHT_CENTER);
            right += at.width() + 8.0;
        }
        txt(label).truncate().paint_max(ui, rect.left_center() + Vec2::new(37.0, 0.0), Align2::LEFT_CENTER, width - 37.0 - right);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).clicked()
}

/// `CategoryPicker`. Returns the new choice; toggled-on categories go to the end.
pub fn category_picker(ui: &mut Ui, available: &[Category], value: &[Category]) -> Option<Vec<Category>> {
    let mut next = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        ui.add(txt(t("gs.apply.categories")).xs().semibold().muted().uppercase());
        ui.add_space(8.0);
        let cell = (ui.available_width() - 16.0) / 3.0;
        for (i, row) in available.chunks(3).enumerate() {
            if i > 0 {
                ui.add_space(8.0);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for &c in row {
                    let on = value.contains(&c);
                    if check_row(ui, cell, on, t(c.key()), "") {
                        let mut v: Vec<Category> = value.iter().copied().filter(|x| *x != c).collect();
                        if !on {
                            v.push(c);
                        }
                        next = Some(v);
                    }
                }
            });
        }
    });
    next
}

/// Applies a preset (or another account's settings) to the chosen accounts.
pub struct ApplyState {
    label: String,
    data: PresetData,
    available: Vec<Category>,
    /// Source account, left out of the targets.
    exclude: Option<String>,
    cats: Vec<Category>,
    targets: Vec<String>,
    job: Option<Job>,
}

impl ApplyState {
    pub fn new(label: String, data: PresetData, available: Vec<Category>, exclude: Option<String>) -> Self {
        Self { label, data, cats: available.clone(), available, exclude, targets: Vec::new(), job: None }
    }

    /// False once it closes.
    pub fn show(&mut self, page: &Page) -> bool {
        if self.job.as_ref().is_some_and(Job::done) {
            if self.job.as_ref().is_some_and(Job::ok) {
                return false;
            }
            self.job = None;
        }
        let list: Vec<&Account> = page.accounts.iter().filter(|a| self.exclude.as_deref() != Some(a.puuid.as_str())).collect();
        let mut open = true;
        let title = t_args("gs.apply.title", &[("name", &self.label)]);
        gs_kit::modal(&page.env.ctx, "apply", &mut open, 672.0, &title, Some(t("gs.apply.note")), |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 16.0);
            if let Some(v) = category_picker(ui, &self.available, &self.cats) {
                self.cats = v;
            }
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let width = ui.available_width();
                let (head, _) = ui.allocate_exact_size(Vec2::new(width, 16.0), Sense::hover());
                txt(t("gs.apply.targets")).xs().semibold().muted().uppercase().paint(ui, head.left_center(), Align2::LEFT_CENTER);
                let all = self.targets.len() == list.len();
                let link = txt(t(if all { "gs.apply.none" } else { "gs.apply.all" })).xs().semibold().color(PRIMARY);
                let area = Rect::from_min_max(egui::pos2(head.right() - link.width(ui), head.top()), head.max);
                let response = ui.interact(area, ui.scope_id().with("all"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                let painted = link.paint(ui, head.right_center(), Align2::RIGHT_CENTER);
                if response.hovered() {
                    ui.painter().hline(painted.x_range(), painted.bottom() - 2.0, Stroke::new(1.0, PRIMARY));
                }
                if response.clicked() {
                    self.targets = if all { Vec::new() } else { list.iter().map(|a| a.puuid.clone()).collect() };
                }
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .max_height(264.0)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 6.0;
                        let width = ui.available_width();
                        for a in &list {
                            let on = self.targets.contains(&a.puuid);
                            let signed = if page.client.is_some_and(|c| c.puuid == a.puuid) { t("gs.badge.signedIn") } else { "" };
                            if check_row(ui, width, on, &known(page.names, &a.puuid), signed) {
                                if on {
                                    self.targets.retain(|p| *p != a.puuid);
                                } else {
                                    self.targets.push(a.puuid.clone());
                                }
                            }
                        }
                    })
                    .tracked(ui);
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ready = self.job.is_none() && !self.cats.is_empty() && !self.targets.is_empty();
                let label = t_args("gs.apply.run", &[("count", &self.targets.len())]);
                if ui.add(button::primary(label).disabled(!ready)).clicked() {
                    let targets = list.iter().filter(|a| self.targets.contains(&a.puuid)).map(|a| (*a).clone()).collect();
                    self.job = Some(actions::apply(&page.env, targets, page.client.cloned(), self.data.clone(), self.cats.clone(), self.label.clone()));
                }
            });
        });
        open
    }
}

/// Badge widths wrapped into `width` (`flex-wrap gap-1`): the lines, each a list of indices.
fn wrap(widths: &[f32], width: f32) -> Vec<Vec<usize>> {
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut used = 0.0;
    for (i, w) in widths.iter().enumerate() {
        match lines.last_mut() {
            Some(line) if used + 4.0 + w <= width => {
                line.push(i);
                used += 4.0 + w;
            }
            _ => {
                lines.push(vec![i]);
                used = *w;
            }
        }
    }
    lines
}

fn preset_card(ui: &mut Ui, page: &Page, rect: Rect, p: &Preset, apply: &mut Option<ApplyState>) {
    let is_default = page.state.default_id.as_deref() == Some(p.id.as_str());
    let (fill, border) = if is_default { (alpha(GOLD, 0.05), alpha(GOLD, 0.5)) } else { (egui::Color32::TRANSPARENT, BORDER) };
    gs_kit::box_at(ui, rect, fill, border);
    let inner = rect.shrink(13.0);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(("preset", &p.id)));
    ui.spacing_mut().item_spacing = Vec2::ZERO;

    let text_width = inner.width() - 40.0;
    txt(p.name.as_str()).base().medium().truncate().paint_max(&ui, inner.min + Vec2::new(0.0, 12.0), Align2::LEFT_CENTER, text_width);
    let from = p.source.as_ref().and_then(|s| s.name.as_deref()).filter(|n| !n.is_empty()).map_or_else(String::new, |n| t_args("gs.presets.from", &[("name", &n)]));
    let line = format!("{from} {}", i18n::time_ago(p.created_at as i64));
    txt(line.trim()).xs().muted().truncate().paint_max(&ui, inner.min + Vec2::new(0.0, 32.0), Align2::LEFT_CENTER, text_width);
    let star = Rect::from_min_size(egui::pos2(inner.right() - 32.0, inner.top()), Vec2::splat(32.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(star).id_salt("star"));
    let (icon, color) = if is_default { (Icon::StarFilled, GOLD) } else { (Icon::Star, FOREGROUND) };
    if gs_kit::icon_button(&mut child, icon, t("gs.presets.makeDefault"), 32.0, color, color).clicked() {
        let id = (!is_default).then(|| p.id.clone());
        actions::state_change(&page.env, move |core| core.game_settings.set_default(id.as_deref()));
    }

    let labels: Vec<&str> = p.categories.iter().map(|c| t(c.key())).collect();
    let widths: Vec<f32> = labels.iter().map(|l| txt(*l).xs().medium().width(&ui) + 18.0).collect();
    let mut y = inner.top() + 40.0 + 8.0;
    for line in wrap(&widths, inner.width()) {
        let row = Rect::from_min_size(egui::pos2(inner.left(), y), Vec2::new(inner.width(), 22.0));
        let mut row = ui.new_child(UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt(("badges", line.first())));
        row.spacing_mut().item_spacing.x = 4.0;
        for i in line {
            badge(&mut row, labels[i], BadgeKind::Secondary);
        }
        y += 26.0;
    }

    let row = Rect::from_min_size(egui::pos2(inner.left(), inner.bottom() - 32.0), Vec2::new(inner.width(), 32.0));
    let mut row = ui.new_child(UiBuilder::new().max_rect(row).layout(egui::Layout::left_to_right(egui::Align::Center)).id_salt("buttons"));
    row.spacing_mut().item_spacing.x = 4.0;
    if row.add(button::primary(t("gs.presets.apply")).small().icon(Icon::Send.plain(16.0))).clicked() {
        *apply = Some(ApplyState::new(p.name.clone(), p.data.clone(), p.categories.clone(), None));
    }
    if row.add(button::ghost(t("gs.presets.export")).small().icon(Icon::Download.plain(16.0))).clicked() {
        actions::export(&page.env, p.clone());
    }
    row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if gs_kit::icon_button(ui, Icon::Trash, t("gs.presets.delete"), 32.0, MUTED_FOREGROUND, LOSS).clicked() {
            let id = p.id.clone();
            actions::state_change(&page.env, move |core| core.game_settings.delete_preset(&id));
        }
    });
}

fn grid(ui: &mut Ui, page: &Page, apply: &mut Option<ApplyState>) {
    let cols = if page.viewport >= 1280.0 {
        3
    } else if page.viewport >= 768.0 {
        2
    } else {
        1
    };
    let width = ui.available_width();
    let cell = (width - 8.0 * (cols - 1) as f32) / cols as f32;
    for (row, presets) in page.state.presets.chunks(cols).enumerate() {
        if row > 0 {
            ui.add_space(8.0);
        }
        // Cards of a row stretch to the tallest.
        let height = presets
            .iter()
            .map(|p| {
                let widths: Vec<f32> = p.categories.iter().map(|c| txt(t(c.key())).xs().medium().width(ui) + 18.0).collect();
                let lines = wrap(&widths, cell - 26.0).len() as f32;
                let badges = if lines > 0.0 { lines * 26.0 - 4.0 } else { 0.0 };
                13.0 + 40.0 + 8.0 + badges + 8.0 + 32.0 + 13.0
            })
            .fold(0.0, f32::max);
        let (area, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
        if !ui.is_rect_visible(area) {
            continue;
        }
        for (i, p) in presets.iter().enumerate() {
            let at = area.min + Vec2::new(i as f32 * (cell + 8.0), 0.0);
            preset_card(ui, page, Rect::from_min_size(at, Vec2::new(cell, height)), p, apply);
        }
    }
}

pub fn section(ui: &mut Ui, page: &Page, apply: &mut Option<ApplyState>, importing: &mut Option<Job>) {
    card(ui, 16, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let width = ui.available_width();
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
        gs_kit::section_title(t("gs.presets.title")).paint(ui, head.left_center(), Align2::LEFT_CENTER);
        let mut right = ui.new_child(UiBuilder::new().max_rect(head).layout(egui::Layout::right_to_left(egui::Align::Center)).id_salt("import"));
        if right.add(button::outline(t("gs.presets.import")).small().icon(Icon::Upload.plain(16.0))).clicked() && importing.is_none() {
            *importing = Some(actions::import(&page.env, None));
        }
        ui.add_space(12.0);
        if page.state.presets.is_empty() {
            ui.add(txt(t("gs.presets.none")).muted().wrap());
        } else {
            grid(ui, page, apply);
        }

        ui.add_space(16.0);
        let (line, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
        ui.painter().hline(line.x_range(), line.center().y, Stroke::new(1.0, BORDER));
        ui.add_space(16.0);
        auto_apply(ui, page);
    });
}

fn auto_apply(ui: &mut Ui, page: &Page) {
    let def = page.state.default_preset();
    let enabled = page.state.auto.enabled;
    let width = ui.available_width();
    let before = ui.opacity();
    if def.is_none() {
        // `disabled:opacity-60` on the whole label.
        ui.multiply_opacity(0.6);
    }
    let label = txt(t("gs.auto.label")).medium().wrap().galley(ui, width - 24.0);
    let hint = def.map_or_else(|| t("gs.auto.noDefault").to_owned(), |d| t_args("gs.auto.hint", &[("name", &d.name)]));
    let hint = txt(hint).xs().muted().wrap().galley(ui, width - 24.0);
    let size = Vec2::new(24.0 + label.size().x.max(hint.size().x), label.size().y + hint.size().y);
    let (rect, response) = ui.allocate_exact_size(size, if def.is_some() { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, def.is_some(), enabled, t("gs.auto.label")));
    checkbox_box(ui, Rect::from_min_size(rect.min + Vec2::new(0.0, 2.0), Vec2::splat(16.0)), enabled, response.hovered() && def.is_some());
    let text_height = label.size().y;
    ui.painter().galley(rect.min + Vec2::new(24.0, 0.0), label, FOREGROUND);
    ui.painter().galley(rect.min + Vec2::new(24.0, text_height), hint, MUTED_FOREGROUND);
    ui.set_opacity(before);
    if response.clicked() {
        actions::state_change(&page.env, move |core| core.game_settings.set_auto_enabled(!enabled));
    }
    if let Some(def) = def.filter(|_| enabled) {
        ui.add_space(12.0);
        let value: Vec<Category> = page.state.auto.categories.iter().copied().filter(|c| def.categories.contains(c)).collect();
        if let Some(v) = category_picker(ui, &def.categories, &value) {
            actions::state_change(&page.env, move |core| core.game_settings.set_auto_categories(&v));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_wrap_like_flex() {
        assert_eq!(wrap(&[50.0, 50.0, 50.0], 110.0), vec![vec![0, 1], vec![2]]);
        assert_eq!(wrap(&[200.0], 100.0), vec![vec![0]]);
        assert!(wrap(&[], 100.0).is_empty());
    }
}
