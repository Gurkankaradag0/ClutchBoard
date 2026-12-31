//! Controls only the game settings screen needs: modal dialog, inputs, slider rows, colour field,
//! dropdown menu rows.

use crate::fonts::Family;
use crate::icons::Icon;
use crate::scroll::Tracked;
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::shadow_md;
use egui::{Align2, Color32, CornerRadius, CursorIcon, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

/// `font-mono` is Consolas on Windows; egui's own monospace face stays behind it.
pub fn install_mono(ctx: &egui::Context) {
    let flag = Id::unique("gs-consolas");
    if ctx.data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(flag), true)) {
        return;
    }
    let Some(windows) = std::env::var_os("SystemRoot") else { return };
    let Ok(bytes) = std::fs::read(std::path::Path::new(&windows).join("Fonts").join("consola.ttf")) else { return };
    let family = egui::epaint::text::InsertFontFamily { family: egui::FontFamily::Monospace, priority: egui::epaint::text::FontPriority::Highest };
    ctx.add_font(egui::epaint::text::FontInsert::new("consolas", egui::FontData::from_owned(bytes), vec![family]));
}

pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}

/// Paints one truncated monospace line, vertically centred at `left`.
pub fn mono_line(ui: &Ui, left: egui::Pos2, text: &str, size: f32, color: Color32, max_width: f32) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), mono(size), color);
    job.wrap = egui::text::TextWrapping { max_width, max_rows: 1, break_anywhere: true, ..Default::default() };
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(left - Vec2::new(0.0, galley.size().y / 2.0), galley, color);
}

/// shadcn `DialogContent`: `bg-background border rounded-lg p-6 gap-4`, centred, close button.
/// `open` turns false on Escape, the close button or a click outside.
pub fn modal(ctx: &egui::Context, id: &str, open: &mut bool, width: f32, title: &str, description: Option<&str>, body: impl FnOnce(&mut Ui)) {
    let screen = ctx.content_rect();
    let width = width.min(screen.width() - 32.0);
    let frame = egui::Frame::new().fill(BACKGROUND).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS_LG).inner_margin(24).shadow(shadow_md());
    let response = egui::Modal::new(Id::unique(("gs-modal", id))).backdrop_color(Color32::from_black_alpha(128)).frame(frame).show(ctx, |ui| {
        ui.set_width(width - 50.0);
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
        let corner = ui.cursor().min + Vec2::new(width - 50.0, 0.0);
        ui.add(txt(title).lg().semibold().line(18.0).wrap());
        if let Some(description) = description {
            ui.add(txt(description).muted().wrap());
        }
        ui.add_space(8.0);
        body(ui);
        // `absolute top-4 right-4`, 16px at 70%.
        let close = Rect::from_min_size(egui::pos2(corner.x - 8.0, corner.y - 8.0), Vec2::splat(16.0));
        let r = ui.interact(close, ui.scope_id().with("close"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close"));
        Icon::X.paint(ui, close.center(), 16.0, if r.hovered() { FOREGROUND } else { alpha(FOREGROUND, 0.7) });
        r.clicked()
    });
    if response.inner || response.should_close() {
        *open = false;
    }
}

/// shadcn `Input` with the two things `TextField` lacks here: a monospace face and autofocus on
/// demand. `height` 36 (default) or 32.
pub struct Input<'a> {
    value: &'a mut String,
    hint: &'a str,
    width: f32,
    height: f32,
    mono: Option<f32>,
    invalid: bool,
    focus: bool,
    max: usize,
    right: bool,
    interactive: bool,
    label: &'a str,
}

impl<'a> Input<'a> {
    pub fn new(value: &'a mut String) -> Self {
        Self { value, hint: "", width: f32::INFINITY, height: 36.0, mono: None, invalid: false, focus: false, max: usize::MAX, right: false, interactive: true, label: "" }
    }
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = label;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
    pub fn mono(mut self, size: f32) -> Self {
        self.mono = Some(size);
        self
    }
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }
    pub fn max(mut self, max: usize) -> Self {
        self.max = max;
        self
    }
    pub fn interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }
    /// Right aligned (number boxes).
    pub fn right(mut self) -> Self {
        self.right = true;
        self
    }

    /// The returned response is the text edit's (`changed`, `lost_focus`).
    pub fn show(self, ui: &mut Ui) -> Response {
        let width = self.width.min(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, self.height), Sense::hover());
        let id = ui.scope_id().with(("gs-input", ui.next_auto_id()));
        let focused = ui.memory(|m| m.has_focus(id));
        let border = if self.invalid {
            DESTRUCTIVE
        } else if focused {
            RING
        } else {
            INPUT
        };
        if focused {
            ui.painter().rect_stroke(rect, RADIUS, Stroke::new(3.0, alpha(if self.invalid { DESTRUCTIVE } else { RING }, 0.5)), StrokeKind::Outside);
        }
        ui.painter().rect(rect, RADIUS, alpha(INPUT, 0.3), Stroke::new(1.0, border), StrokeKind::Inside);
        let font = self.mono.map_or_else(|| Family::Sans.id(if self.height < 30.0 { 12.0 } else { 14.0 }), mono);
        let pad = if self.height < 30.0 { 7.0 } else { 13.0 };
        let inner = rect.shrink2(Vec2::new(pad, 1.0));
        let hint = egui::RichText::new(self.hint).font(font.clone()).color(MUTED_FOREGROUND);
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(id));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        let response = child.put(
            inner,
            egui::TextEdit::singleline(self.value)
                .id(id)
                .interactive(self.interactive)
                .font(font)
                .text_color(FOREGROUND)
                .hint_text(hint)
                .char_limit(self.max)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(if self.right { Align2::RIGHT_CENTER } else { Align2::LEFT_CENTER })
                .desired_width(inner.width()),
        );
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, self.label));
        if self.focus {
            response.request_focus();
        }
        response
    }
}

/// A square ghost button (`icon-sm`: 32) whose icon takes `rest`, or `hover` under the pointer.
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, size: f32, rest: Color32, hover: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tip));
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() && enabled;
        if hovered {
            ui.painter().rect_filled(rect, RADIUS, alpha(ACCENT, 0.5));
        }
        let color = if hovered { hover } else { rest };
        icon.paint(ui, rect.center(), 16.0, color);
    }
    crate::widgets::tooltip(ui, &response, tip, crate::widgets::Side::Top);
    response
}

/// Width of the slider rows' three columns: `9rem 1fr 3.5rem`, `gap-3`.
const LABEL: f32 = 144.0;
const BOX: f32 = 56.0;

fn js_round3(v: f64) -> f64 {
    (v * 1000.0 + 0.5).floor() / 1000.0
}

/// A slider with its number box. Returns the new value when the user changed it.
pub fn range(ui: &mut Ui, label: &str, value: f64, min: f64, max: f64, step: f64, enabled: bool) -> Option<f64> {
    let mut changed = None;
    let width = ui.available_width();
    ui.scope(|ui| {
        // `disabled:opacity-40`; the widgets stop reacting through `enabled`.
        if !enabled {
            ui.set_opacity(0.4);
        }
        let (row, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
        txt(label).muted().truncate().paint_max(ui, row.left_center(), Align2::LEFT_CENTER, LABEL);
        let track = Rect::from_min_max(egui::pos2(row.left() + LABEL + 12.0, row.top() + 4.0), egui::pos2(row.right() - BOX - 12.0, row.bottom() - 4.0));
        let id = ui.scope_id().with(("range", label));
        let response = ui.interact(track, id, if enabled { Sense::click_and_drag() } else { Sense::hover() });
        response.widget_info(|| egui::WidgetInfo::slider(enabled, value, label));
        let snap = |v: f64| {
            let v = ((v - min) / step).round() * step + min;
            js_round3(v.clamp(min, max))
        };
        if (response.is_pointer_button_down_on() || response.clicked())
            && let Some(pos) = response.interact_pointer_pos()
        {
            let x = ((pos.x - track.left() - 8.0) / (track.width() - 16.0)).clamp(0.0, 1.0);
            let next = snap(min + f64::from(x) * (max - min));
            if (next - value).abs() > 1e-9 {
                changed = Some(next);
            }
        }
        if response.has_focus() {
            let delta = ui.input(|i| {
                let n = |k| i.num_presses(k) as f64;
                n(egui::Key::ArrowRight) + n(egui::Key::ArrowUp) - n(egui::Key::ArrowLeft) - n(egui::Key::ArrowDown)
            });
            if delta != 0.0 {
                changed = Some(snap(value + delta * step));
            }
        }
        paint_slider(ui, track, ((value - min) / (max - min)) as f32, response.hovered());

        let box_rect = Rect::from_min_max(egui::pos2(row.right() - BOX, row.top()), row.max);
        let buffer = id.with("text");
        let editing: Option<String> = ui.data(|d| d.get_temp(buffer));
        let mut text = editing.unwrap_or_else(|| js_round3(value).to_string());
        let mut child = ui.new_child(UiBuilder::new().max_rect(box_rect).id_salt(id));
        let edit = Input::new(&mut text).height(28.0).width(BOX).label(label).right().interactive(enabled).show(&mut child);
        if edit.changed() {
            // `Math.min(max, Math.max(min, Number(value)))`; an empty box counts as 0.
            if let Ok(v) = if text.trim().is_empty() { Ok(0.0) } else { text.trim().replace(',', ".").parse::<f64>() } {
                changed = Some(v.clamp(min, max));
            }
        }
        if edit.has_focus() {
            ui.data_mut(|d| d.insert_temp(buffer, text));
        } else {
            ui.data_mut(|d| d.remove_temp::<String>(buffer));
        }
    });
    changed
}

/// Chromium's range input with `accent-primary`.
pub fn paint_slider(ui: &Ui, rect: Rect, fraction: f32, hovered: bool) {
    let fraction = if fraction.is_finite() { fraction.clamp(0.0, 1.0) } else { 0.0 };
    let bar = Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 8.0));
    let x = bar.left() + 8.0 + fraction * (bar.width() - 16.0);
    ui.painter().rect(bar, 4.0, Color32::from_gray(239), Stroke::new(1.0, Color32::from_gray(178)), StrokeKind::Inside);
    let fill = if hovered { alpha(PRIMARY, 0.85) } else { PRIMARY };
    ui.painter().rect_filled(Rect::from_min_max(bar.min, egui::pos2(x, bar.bottom())), 4.0, fill);
    ui.painter().circle_filled(egui::pos2(x, bar.center().y), 8.0, fill);
}

/// A bordered `fieldset` whose `legend` sits on the border.
pub fn fieldset(ui: &mut Ui, legend: &str, body: impl FnOnce(&mut Ui)) {
    let title = txt(legend).xs().semibold().uppercase();
    let width = ui.available_width();
    let top = ui.cursor().top() + 8.0;
    let inner = Rect::from_min_size(egui::pos2(ui.cursor().left() + 13.0, top + 14.0), Vec2::new(width - 26.0, f32::INFINITY));
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).id_salt(legend));
    child.set_width(inner.width());
    child.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
    body(&mut child);
    let bottom = child.min_rect().bottom() + 13.0;
    let frame = Rect::from_min_max(egui::pos2(ui.cursor().left(), top), egui::pos2(ui.cursor().left() + width, bottom));
    ui.painter().rect_stroke(frame, RADIUS, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    let at = egui::pos2(frame.left() + 12.0, top);
    let w = title.width(ui);
    ui.painter().rect_filled(Rect::from_min_size(egui::pos2(at.x - 4.0, top - 1.0), Vec2::new(w + 8.0, 3.0)), 0.0, BACKGROUND);
    title.paint(ui, at, Align2::LEFT_CENTER);
    ui.allocate_exact_size(Vec2::new(width, bottom - ui.cursor().top()), Sense::hover());
}

/// Popup frame of `DropdownMenuContent` / `SelectContent`.
pub fn menu_frame() -> egui::Frame {
    egui::Frame::new().fill(POPOVER).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(4).shadow(shadow_md())
}

/// `DropdownMenuItem` of `width`; `aside` is right aligned muted text.
pub fn menu_item(ui: &mut Ui, width: f32, label: &str, aside: &str, destructive: bool, enabled: bool) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let fade = if enabled { 1.0 } else { 0.5 };
    if response.hovered() && enabled {
        ui.painter().rect_filled(rect, RADIUS_SM, if destructive { alpha(DESTRUCTIVE, 0.2) } else { ACCENT });
    }
    let color = if destructive { DESTRUCTIVE } else { FOREGROUND };
    txt(label).color(alpha(color, fade)).paint(ui, rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER);
    if !aside.is_empty() {
        txt(aside).xs().color(alpha(MUTED_FOREGROUND, fade)).paint(ui, rect.right_center() - Vec2::new(8.0, 0.0), Align2::RIGHT_CENTER);
    }
    if response.clicked() && enabled {
        ui.close();
    }
    response
}

pub fn menu_separator(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 9.0), Sense::hover());
    ui.painter().hline(rect.expand2(Vec2::new(4.0, 0.0)).x_range(), rect.center().y, Stroke::new(1.0, BORDER));
}

/// A `Select` that always shows its placeholder (the "add ..." pickers). Only visible rows are laid
/// out. Returns the chosen index.
pub fn add_picker(ui: &mut Ui, id: &str, placeholder: &str, width: f32, labels: &[&str]) -> Option<usize> {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, placeholder));
    if ui.is_rect_visible(rect) {
        ui.painter().rect(rect, RADIUS, alpha(INPUT, if response.hovered() { 0.5 } else { 0.3 }), Stroke::new(1.0, INPUT), StrokeKind::Inside);
        txt(placeholder).muted().truncate().paint_max(ui, rect.left_center() + Vec2::new(13.0, 0.0), Align2::LEFT_CENTER, width - 46.0);
        Icon::ChevronDown.paint(ui, rect.right_center() - Vec2::new(21.0, 0.0), 16.0, alpha(MUTED_FOREGROUND, 0.5));
    }
    let mut picked = None;
    egui::Popup::menu(&response).id(Id::unique(("gs-add", id))).frame(menu_frame()).gap(4.0).width(width - 10.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show_rows(ui, 32.0, labels.len(), |ui, rows| {
                for i in rows {
                    if menu_item(ui, width - 10.0, labels[i], "", false, true).clicked() {
                        picked = Some(i);
                    }
                }
            })
            .tracked(ui);
    });
    picked
}

/// The dashed 1px box around `rect`, and a bordered card fill.
pub fn box_at(ui: &Ui, rect: Rect, fill: Color32, border: Color32) {
    ui.painter().rect(rect, CornerRadius::same(RADIUS as u8), fill, Stroke::new(1.0, border), StrokeKind::Inside);
}

/// `h2` of a section: `font-display text-lg font-bold uppercase`.
pub fn section_title(text: &str) -> crate::text::Txt {
    heading(text).lg().uppercase()
}
