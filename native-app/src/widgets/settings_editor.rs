//! The settings editor: the values of one category, edited in place.

use crate::i18n::{t, t_args};
use crate::icons::Icon;
use crate::text::{rich, txt};
use crate::theme::*;
use crate::widgets::gs_kit::{self, Input};
use crate::widgets::{checkbox_box, virtual_rows};
use egui::{Align2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};
use serde_json::Value;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Text, numbers and sliders are committed after a short pause.
const COMMIT_DELAY: Duration = Duration::from_millis(600);

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The setting enum, or `section|key` for a video file value.
    pub id: String,
    pub label: String,
    pub value: Value,
    /// `(section, key)` in `GameUserSettings.ini`.
    pub gus: Option<(String, String)>,
}

pub struct SettingsData<'a> {
    pub signed_in: bool,
    pub rows: &'a [Row],
    /// Settings seen elsewhere: `(enum, label, sample value)`.
    pub addable: &'a [(String, String, Value)],
    /// An edit is being written (reset buttons wait).
    pub pending: bool,
}

pub enum SettingsAction {
    /// Set row `.0` to a value.
    Commit(usize, Value),
    /// Back to the default.
    Reset(String),
    Add(String, Value),
}

struct Draft {
    /// The value the draft started from; a newer one replaces it.
    base: Value,
    sent: Value,
    value: Value,
    text: String,
    since: Instant,
}

#[derive(Default)]
pub struct SettingsState {
    drafts: HashMap<String, Draft>,
}

/// A JSON number as JavaScript would write it.
pub fn number(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9e15 { Value::from(v as i64) } else { serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number) }
}

/// How a value shows in its box.
fn shown(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN).to_string(),
        other => other.to_string(),
    }
}

impl SettingsState {
    /// Edits not yet committed are dropped.
    pub fn clear(&mut self) {
        self.drafts.clear();
    }

    pub fn show(&mut self, ui: &mut Ui, data: &SettingsData) -> Vec<SettingsAction> {
        let mut actions = Vec::new();
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        if !data.signed_in {
            ui.add(txt(t("gs.settings.offlineHint")).xs().muted().wrap());
        }
        if data.rows.is_empty() {
            ui.add_space(16.0);
            ui.add(txt(t("gs.empty")).muted().wrap());
            ui.add_space(16.0);
        } else {
            self.list(ui, data, &mut actions);
        }
        self.commit_due(ui, data, &mut actions);
        if !data.addable.is_empty() {
            let labels: Vec<&str> = data.addable.iter().map(|(_, l, _)| l.as_str()).collect();
            let placeholder = t_args("gs.settings.add", &[("count", &data.addable.len())]);
            if let Some(i) = gs_kit::add_picker(ui, "setting", &placeholder, 288.0, &labels) {
                let (id, _, sample) = &data.addable[i];
                actions.push(SettingsAction::Add(id.clone(), sample.clone()));
            }
        }
        actions
    }

    fn list(&mut self, ui: &mut Ui, data: &SettingsData, actions: &mut Vec<SettingsAction>) {
        let width = ui.available_width();
        // `py-1.5` around a 32px reset button, or the 28px box of a video value; 1px dividers.
        let height = |i: usize| if data.rows[i].gus.is_none() { 45.0 } else { 41.0 };
        let top = ui.cursor().top();
        let left = ui.cursor().left();
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add_space(1.0);
        virtual_rows(ui, data.rows.len(), height, |ui, i, rect| {
            let row = &data.rows[i];
            if i > 0 {
                ui.painter().hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, BORDER));
            }
            let center = rect.center().y + if i > 0 { 0.5 } else { 0.0 };
            let reset = Rect::from_min_size(egui::pos2(rect.right() - 13.0 - 32.0, center - 16.0), Vec2::splat(32.0));
            let control_right = if row.gus.is_none() { reset.left() - 12.0 } else { rect.right() - 13.0 - 28.0 - 12.0 };
            let control_left = self.control(ui, row, control_right, center, i, actions);

            let label_width = control_left - 12.0 - (rect.left() + 13.0);
            let mut parts = vec![txt(row.label.as_str()).muted()];
            if row.gus.is_some() {
                parts.push(txt(format!("   {}", t("gs.settings.local"))).px(11.0).color(alpha(MUTED_FOREGROUND, 0.7)));
            }
            let galley = ui.painter().layout_job(rich(&parts, label_width));
            let at = egui::pos2(rect.left() + 13.0, center - galley.size().y / 2.0);
            let label = Rect::from_min_size(at, galley.size());
            ui.painter().galley(at, galley, MUTED_FOREGROUND);
            ui.interact(label, ui.scope_id().with("label"), Sense::hover()).on_hover_text(match &row.gus {
                Some((section, key)) => format!("{section} / {key}"),
                None => row.id.clone(),
            });
            if row.gus.is_none() {
                let mut child = ui.new_child(UiBuilder::new().max_rect(reset).id_salt("reset"));
                if data.pending {
                    child.disable();
                }
                if gs_kit::icon_button(&mut child, Icon::RotateCcw, t("gs.settings.reset"), 32.0, MUTED_FOREGROUND, FOREGROUND).clicked() {
                    actions.push(SettingsAction::Reset(row.id.clone()));
                }
            }
        });
        ui.add_space(1.0);
        let frame = Rect::from_min_max(egui::pos2(left, top), egui::pos2(left + width, ui.cursor().top()));
        ui.painter().rect_stroke(frame, RADIUS, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        ui.spacing_mut().item_spacing.y = 12.0;
        ui.add_space(12.0);
    }

    /// The row's control, right aligned at `right`; returns its left edge.
    fn control(&mut self, ui: &mut Ui, row: &Row, right: f32, center: f32, index: usize, actions: &mut Vec<SettingsAction>) -> f32 {
        let at = |w: f32, h: f32| Rect::from_min_size(egui::pos2(right - w, center - h / 2.0), Vec2::new(w, h));
        if let Value::Bool(on) = row.value {
            let rect = at(16.0, 16.0);
            let response = ui.interact(rect, ui.scope_id().with("check"), Sense::click());
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &row.label));
            checkbox_box(ui, rect, on, response.hovered());
            if response.clicked() {
                actions.push(SettingsAction::Commit(index, Value::Bool(!on)));
            }
            return rect.left();
        }
        let draft =
            self.drafts.entry(row.id.clone()).or_insert_with(|| Draft { base: row.value.clone(), sent: row.value.clone(), value: row.value.clone(), text: shown(&row.value), since: Instant::now() });
        if draft.base != row.value {
            *draft = Draft { base: row.value.clone(), sent: row.value.clone(), value: row.value.clone(), text: shown(&row.value), since: Instant::now() };
        }
        let volume = row.gus.is_none() && row.id.contains("Volume") && row.value.as_f64().is_some_and(|v| v <= 1.0);
        if volume {
            // `w-32` slider, `gap-2`, `w-10` percentage.
            let area = at(128.0 + 8.0 + 40.0, 16.0);
            let track = Rect::from_min_size(area.min, Vec2::new(128.0, 16.0));
            let response = ui.interact(track, ui.scope_id().with("volume"), Sense::click_and_drag());
            let mut v = draft.value.as_f64().unwrap_or(0.0);
            response.widget_info(|| egui::WidgetInfo::slider(true, v, &row.label));
            if (response.is_pointer_button_down_on() || response.clicked())
                && let Some(pos) = response.interact_pointer_pos()
            {
                let x = f64::from(((pos.x - track.left() - 8.0) / 112.0).clamp(0.0, 1.0));
                let next = number((x * 100.0).round() / 100.0);
                if next != draft.value {
                    v = next.as_f64().unwrap_or(0.0);
                    draft.value = next;
                    draft.since = Instant::now();
                }
            }
            gs_kit::paint_slider(ui, track, v as f32, response.hovered());
            txt(format!("{}%", (v * 100.0 + 0.5).floor())).xs().paint(ui, area.right_center(), Align2::RIGHT_CENTER);
            return area.left();
        }
        let numeric = row.value.is_number();
        let rect = at(if numeric { 96.0 } else { 160.0 }, 28.0);
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("edit"));
        let input = Input::new(&mut draft.text).width(rect.width()).height(28.0).label(&row.label);
        let edit = if numeric { input.right().show(&mut child) } else { input.show(&mut child) };
        if edit.changed() {
            let next = if numeric {
                // Keeps the last number while the box holds none.
                draft.text.trim().replace(',', ".").parse::<f64>().ok().map(number)
            } else {
                Some(Value::String(draft.text.clone()))
            };
            if let Some(next) = next {
                draft.value = next;
                draft.since = Instant::now();
            }
        } else if !edit.has_focus() {
            draft.text = shown(&draft.value);
        }
        rect.left()
    }

    fn commit_due(&mut self, ui: &Ui, data: &SettingsData, actions: &mut Vec<SettingsAction>) {
        for (id, draft) in &mut self.drafts {
            if draft.value == draft.sent {
                continue;
            }
            let age = draft.since.elapsed();
            if age < COMMIT_DELAY {
                ui.ctx().request_repaint_after(COMMIT_DELAY - age);
                continue;
            }
            if let Some(i) = data.rows.iter().position(|r| r.id == *id) {
                draft.sent = draft.value.clone();
                actions.push(SettingsAction::Commit(i, draft.value.clone()));
            }
        }
    }
}
