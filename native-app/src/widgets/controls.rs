//! Tabs, select, text field and checkbox, drawn in the shadcn/ui style.

use crate::fonts::Family;
use crate::icons::Icon;
use crate::scroll::Tracked;
use crate::text::txt;
use crate::theme::*;
use egui::{Align2, Color32, CornerRadius, CursorIcon, Id, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

/// The segmented `TabsList`: `h-9 rounded-lg bg-muted p-[3px]`. Returns true when changed.
pub fn segmented(ui: &mut Ui, selected: &mut usize, labels: &[&str]) -> bool {
    let texts: Vec<_> = labels.iter().map(|l| txt(*l).medium()).collect();
    let widths: Vec<f32> = texts.iter().map(|t| t.width(ui) + 18.0).collect();
    let (list, _) = ui.allocate_exact_size(Vec2::new(widths.iter().sum::<f32>() + 6.0, 36.0), Sense::hover());
    ui.painter().rect_filled(list, RADIUS_LG, MUTED);
    let mut x = list.left() + 3.0;
    let mut changed = false;
    for (i, (label, width)) in texts.into_iter().zip(widths).enumerate() {
        let rect = Rect::from_min_size(egui::pos2(x, list.top() + 3.0), Vec2::new(width, 30.0));
        x += width;
        let response = ui.interact(rect, ui.scope_id().with(("segment", i, labels[i])), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, *selected == i, labels[i]));
        if response.clicked() && *selected != i {
            *selected = i;
            changed = true;
        }
        let active = *selected == i;
        if active {
            ui.painter().rect(rect, RADIUS, alpha(INPUT, 0.3), Stroke::new(1.0, INPUT), StrokeKind::Inside);
        }
        let color = if active || response.hovered() { FOREGROUND } else { MUTED_FOREGROUND };
        label.color(color).paint(ui, rect.center(), Align2::CENTER_CENTER);
    }
    changed
}

/// The underlined tabs of the profile (`font-display text-sm uppercase`, `py-3`, red underline).
/// Lays them out left to right with `gap-6`; returns the clicked index.
pub fn underline_tabs(ui: &mut Ui, rect: Rect, labels: &[&str], active: usize) -> Option<usize> {
    let mut x = rect.left();
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        let text = txt(*label).display().semibold().tracking(0.05).uppercase();
        let width = text.width(ui) + 8.0;
        let tab = Rect::from_min_size(egui::pos2(x, rect.top()), Vec2::new(width, rect.height()));
        x += width + 24.0;
        let response = ui.interact(tab, ui.scope_id().with(("tab", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, i == active, *label));
        let color = if i == active || response.hovered() { FOREGROUND } else { MUTED_FOREGROUND };
        text.color(color).paint(ui, tab.center(), Align2::CENTER_CENTER);
        if i == active {
            ui.painter().rect_filled(Rect::from_min_max(egui::pos2(tab.left(), tab.bottom() - 2.0), tab.max), 0.0, PRIMARY);
        }
        if response.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// `SelectTrigger` with its item-aligned list. `height` 36 (default) or 32 (sm).
/// Returns true when the choice changed.
pub fn select<T: PartialEq + Clone>(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut T, options: &[(T, String)], width: f32, height: f32) -> bool {
    let id = Id::unique("select").with(id);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let current = options.iter().find(|(v, _)| v == value).map_or("", |(_, l)| l.as_str());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, current));
    if ui.is_rect_visible(rect) {
        let fill = alpha(INPUT, if response.hovered() { 0.5 } else { 0.3 });
        ui.painter().rect(rect, RADIUS, fill, Stroke::new(1.0, INPUT), StrokeKind::Inside);
        txt(current).paint_max(ui, rect.left_center() + Vec2::new(13.0, 0.0), Align2::LEFT_CENTER, width - 46.0);
        Icon::ChevronDown.paint(ui, rect.right_center() - Vec2::new(21.0, 0.0), 16.0, alpha(MUTED_FOREGROUND, 0.5));
    }
    let mut changed = false;
    let frame = egui::Frame::new().fill(POPOVER).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(4).shadow(shadow_md());
    egui::Popup::menu(&response).id(id).frame(frame).gap(4.0).width(width - 10.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .show(ui, |ui| {
                let wanted = options.iter().map(|(_, l)| txt(l.as_str()).width(ui) + 40.0).fold((width - 10.0).max(128.0), f32::max);
                for (option, label) in options {
                    let (row, item) = ui.allocate_exact_size(Vec2::new(wanted, 32.0), Sense::click());
                    item.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, option == value, label));
                    if item.hovered() {
                        ui.painter().rect_filled(row, RADIUS_SM, ACCENT);
                    }
                    txt(label.as_str()).paint(ui, row.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER);
                    if option == value {
                        Icon::Check.paint(ui, row.right_center() - Vec2::new(16.0, 0.0), 16.0, MUTED_FOREGROUND);
                    }
                    if item.clicked() {
                        changed = option != value;
                        *value = option.clone();
                        ui.close();
                    }
                }
            })
            .tracked(ui);
    });
    changed
}

pub fn shadow_md() -> egui::Shadow {
    egui::Shadow { offset: [0, 4], blur: 8, spread: 0, color: Color32::from_black_alpha(64) }
}

/// shadcn `Input`.
pub struct TextField<'a> {
    value: &'a mut String,
    id: Id,
    hint: &'a str,
    icon: Option<(Icon, f32)>,
    width: f32,
    height: f32,
    font: f32,
    fill: Color32,
    password: bool,
    invalid: bool,
    focus: bool,
}

impl<'a> TextField<'a> {
    pub fn new(id: impl std::hash::Hash + std::fmt::Debug, value: &'a mut String) -> Self {
        Self { value, id: Id::unique("field").with(id), hint: "", icon: None, width: f32::INFINITY, height: 36.0, font: 14.0, fill: alpha(INPUT, 0.3), password: false, invalid: false, focus: false }
    }
    pub fn hint(mut self, hint: &'a str) -> Self {
        self.hint = hint;
        self
    }
    /// A leading icon of `size` 12px from the left.
    pub fn icon(mut self, icon: Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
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
    pub fn font(mut self, size: f32) -> Self {
        self.font = size;
        self
    }
    pub fn fill(mut self, fill: Color32) -> Self {
        self.fill = fill;
        self
    }
    pub fn password(mut self) -> Self {
        self.password = true;
        self
    }
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }
    /// Takes the keyboard this frame.
    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let width = self.width.min(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, self.height), Sense::hover());
        let focused = ui.memory(|m| m.has_focus(self.id));
        let border = if self.invalid {
            DESTRUCTIVE
        } else if focused {
            RING
        } else {
            INPUT
        };
        if focused {
            let ring = if self.invalid { alpha(DESTRUCTIVE, 0.4) } else { alpha(RING, 0.5) };
            ui.painter().rect_stroke(rect, RADIUS, Stroke::new(3.0, ring), StrokeKind::Outside);
        }
        ui.painter().rect(rect, RADIUS, self.fill, Stroke::new(1.0, border), StrokeKind::Inside);
        let mut left = 13.0;
        if let Some((icon, size)) = self.icon {
            icon.paint(ui, rect.left_center() + Vec2::new(12.0 + size / 2.0, 0.0), size, MUTED_FOREGROUND);
            left = 12.0 + size + if size > 16.0 { 13.0 } else { 9.0 };
        }
        let inner = Rect::from_min_max(rect.min + Vec2::new(left, 1.0), rect.max - Vec2::new(12.0, 1.0));
        let hint = egui::RichText::new(self.hint).font(Family::Sans.id(self.font)).color(MUTED_FOREGROUND);
        // A child, not `ui.put`: that moves the cursor back inside the box.
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown)));
        let response = child.add(
            egui::TextEdit::singleline(self.value)
                .id(self.id)
                .font(Family::Sans.id(self.font))
                .text_color(FOREGROUND)
                .hint_text(hint)
                .password(self.password)
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::ZERO)
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(inner.width()),
        );
        // The whole box focuses, not only the text.
        let around = ui.interact(rect, self.id.with("box"), Sense::click()).on_hover_cursor(CursorIcon::Text);
        if self.focus || around.clicked() {
            response.request_focus();
        }
        response
    }
}

/// The browser's checkbox with `accent-primary`, 16px.
pub fn checkbox_box(ui: &Ui, rect: Rect, on: bool, hovered: bool) {
    let radius = CornerRadius::same(3);
    if on {
        let fill = if hovered { alpha(PRIMARY, 0.85) } else { PRIMARY };
        ui.painter().rect_filled(rect, radius, fill);
        // Chromium's tick is heavier than the lucide glyph.
        let at = |x: f32, y: f32| rect.min + Vec2::new(x, y) * (rect.width() / 16.0);
        ui.painter().add(egui::Shape::line(vec![at(3.5, 8.3), at(6.5, 11.2), at(12.5, 4.8)], Stroke::new(2.2, Color32::WHITE)));
    } else {
        let border = Color32::from_gray(if hovered { 90 } else { 118 });
        ui.painter().rect(rect, radius, Color32::WHITE, Stroke::new(1.0, border), StrokeKind::Inside);
    }
}

/// `<label><input type=checkbox> label <span>hint</span></label>`; returns true when toggled.
pub fn checkbox(ui: &mut Ui, on: &mut bool, label: &str, hint: Option<&str>) -> bool {
    let width = ui.available_width();
    let text = txt(label).wrap().galley(ui, width - 24.0);
    let hint = hint.map(|h| txt(h).xs().muted().wrap().galley(ui, width - 24.0));
    let height = text.size().y + hint.as_ref().map_or(0.0, |h| h.size().y);
    let text_width = text.size().x.max(hint.as_ref().map_or(0.0, |h| h.size().x));
    let (rect, response) = ui.allocate_exact_size(Vec2::new(24.0 + text_width, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, label));
    let toggled = response.clicked();
    if toggled {
        *on = !*on;
    }
    if ui.is_rect_visible(rect) {
        checkbox_box(ui, Rect::from_min_size(rect.min + Vec2::new(0.0, 2.0), Vec2::splat(16.0)), *on, response.hovered());
        let at = rect.min + Vec2::new(24.0, 0.0);
        let text_height = text.size().y;
        ui.painter().galley(at, text, FOREGROUND);
        if let Some(hint) = hint {
            ui.painter().galley(at + Vec2::new(0.0, text_height), hint, MUTED_FOREGROUND);
        }
    }
    toggled
}
