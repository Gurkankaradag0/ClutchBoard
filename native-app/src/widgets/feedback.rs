//! Badge, skeleton, spinner, tooltip, empty and error states, toasts and dialogs.

use crate::icons::Icon;
use crate::text::txt;
use crate::theme::*;
use crate::{i18n::t, i18n::t_args, widgets::button};
use clutchboard_core::henrik::ApiError;
use egui::{Align2, Color32, Frame, Id, Margin, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

use fastframe_ui::Dialog;
pub use fastframe_ui::{Notification, NotificationId, Notifications};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Default,
    Secondary,
    Outline,
}

/// `rounded-full px-2 py-0.5 text-xs font-medium`.
pub fn badge(ui: &mut Ui, text: &str, kind: BadgeKind) -> Response {
    let label = txt(text).xs().medium();
    let (rect, response) = ui.allocate_exact_size(Vec2::new(label.width(ui) + 18.0, 22.0), Sense::hover());
    let (fill, color, border) = match kind {
        BadgeKind::Default => (PRIMARY, PRIMARY_FOREGROUND, Color32::TRANSPARENT),
        BadgeKind::Secondary => (SECONDARY, SECONDARY_FOREGROUND, Color32::TRANSPARENT),
        BadgeKind::Outline => (Color32::TRANSPARENT, FOREGROUND, BORDER),
    };
    ui.painter().rect(rect, 11.0, fill, Stroke::new(1.0, border), StrokeKind::Inside);
    label.color(color).paint(ui, rect.center(), Align2::CENTER_CENTER);
    response
}

/// `animate-pulse rounded-md bg-accent`.
pub fn skeleton_at(ui: &Ui, rect: Rect) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let phase = (ui.input(|i| i.time) / 2.0).fract() as f32;
    let pulse = 0.75 + 0.25 * (phase * std::f32::consts::TAU).cos();
    ui.painter().rect_filled(rect, RADIUS, alpha(ACCENT, pulse));
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
}

pub fn skeleton(ui: &mut Ui, size: impl Into<Vec2>) -> Response {
    let size = size.into();
    let size = Vec2::new(size.x.min(ui.available_width()), size.y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    skeleton_at(ui, rect);
    response
}

/// A spinning `Loader2`.
pub fn spinner(ui: &mut Ui, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if ui.is_rect_visible(rect) {
        Icon::Loader.paint_spinning(ui, rect.center(), size, color);
    }
    response
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
    Right,
}

/// shadcn tooltip (inverted colours, arrow) after 300ms of hovering.
pub fn tooltip(ui: &Ui, response: &Response, text: &str, side: Side) {
    let id = response.id.with("tip");
    if !response.hovered() || text.is_empty() {
        ui.ctx().data_mut(|d| d.remove_temp::<f64>(id));
        return;
    }
    let now = ui.input(|i| i.time);
    let since = ui.ctx().data_mut(|d| *d.get_temp_mut_or_insert_with(id, || now));
    if now - since < 0.3 {
        ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(0.3 - (now - since)));
        return;
    }
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, id));
    let label = txt(text).xs().color(BACKGROUND).wrap();
    let galley = label.galley(ui, 280.0);
    let size = galley.size() + Vec2::new(24.0, 12.0);
    let anchor = response.rect;
    let screen = ui.ctx().content_rect().shrink(4.0);
    let mut rect = match side {
        Side::Right => Rect::from_min_size(egui::pos2(anchor.right() + 5.0, anchor.center().y - size.y / 2.0), size),
        Side::Top => Rect::from_min_size(egui::pos2(anchor.center().x - size.x / 2.0, anchor.top() - 5.0 - size.y), size),
        Side::Bottom => Rect::from_min_size(egui::pos2(anchor.center().x - size.x / 2.0, anchor.bottom() + 5.0), size),
    };
    rect = rect.translate(Vec2::new((screen.left() - rect.left()).max(0.0) - (rect.right() - screen.right()).max(0.0), 0.0));
    let tip = match side {
        Side::Right => egui::pos2(rect.left(), anchor.center().y),
        Side::Top => egui::pos2(anchor.center().x, rect.bottom()),
        Side::Bottom => egui::pos2(anchor.center().x, rect.top()),
    };
    // The arrow is a rotated 10px square under the edge.
    let d = 5.0;
    painter.add(egui::Shape::convex_polygon(vec![tip + Vec2::new(-d, 0.0), tip + Vec2::new(0.0, -d), tip + Vec2::new(d, 0.0), tip + Vec2::new(0.0, d)], FOREGROUND, Stroke::NONE));
    painter.rect_filled(rect, RADIUS, FOREGROUND);
    painter.galley(rect.min + Vec2::new(12.0, 6.0), galley, BACKGROUND);
}

/// The dashed box of an empty list (`rounded-md border border-dashed p-6`).
pub fn empty(ui: &mut Ui, text: &str) {
    let width = ui.available_width();
    let galley = txt(text).muted().wrap().galley(ui, width - 50.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, galley.size().y + 50.0), Sense::hover());
    dashed_rect(ui, rect.shrink(0.5), BORDER);
    ui.painter().galley(rect.min + Vec2::splat(25.0), galley, MUTED_FOREGROUND);
}

pub fn dashed_rect(ui: &Ui, rect: Rect, color: Color32) {
    let r = RADIUS;
    let corner = |center: egui::Pos2, from: f32| -> Vec<egui::Pos2> { (0..=6).map(|i| from + i as f32 / 6.0 * std::f32::consts::FRAC_PI_2).map(|a| center + r * Vec2::angled(a)).collect() };
    let pi = std::f32::consts::PI;
    let mut path = corner(rect.left_top() + Vec2::splat(r), pi);
    path.extend(corner(egui::pos2(rect.right() - r, rect.top() + r), 1.5 * pi));
    path.extend(corner(rect.right_bottom() - Vec2::splat(r), 0.0));
    path.extend(corner(egui::pos2(rect.left() + r, rect.bottom() - r), 0.5 * pi));
    path.push(path[0]);
    ui.painter().extend(egui::Shape::dashed_line(&path, Stroke::new(1.0, color), 3.0, 3.0));
}

/// The message of `ErrorState`.
pub fn error_message(error: Option<&ApiError>, not_found: Option<&str>) -> String {
    match error {
        None => t("errors.unknown").to_owned(),
        Some(ApiError::NoKey) => t("errors.noKey").to_owned(),
        Some(ApiError::NotFound { .. }) => not_found.map_or_else(|| t("errors.notFound").to_owned(), str::to_owned),
        Some(ApiError::RateLimited { retry_after }) => t_args("errors.rateLimited", &[("n", retry_after)]),
        Some(ApiError::Http { status, message }) => t_args("errors.http", &[("status", status), ("message", message)]),
        Some(ApiError::Network { message }) => t_args("errors.network", &[("message", message)]),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorAction {
    Retry,
    /// "Go to settings" (no API key).
    Settings,
}

/// `ErrorState`: red-tinted box with the message and its button. Returns the pressed button.
/// Navigation stays with the caller: `Cx::error` handles both.
pub fn error_state(ui: &mut Ui, error: Option<&ApiError>, not_found: Option<&str>, retry: bool) -> Option<ErrorAction> {
    let message = error_message(error, not_found);
    let mut action = None;
    Frame::new().fill(alpha(LOSS, 0.08)).stroke(Stroke::new(1.0, alpha(LOSS, 0.3))).corner_radius(RADIUS).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        ui.horizontal(|ui| {
            Icon::TriangleAlert.show(ui, 16.0, LOSS);
            ui.add(txt(message).wrap());
        });
        if matches!(error, Some(ApiError::NoKey)) {
            if ui.add(button::outline(t("errors.goSettings")).small()).clicked() {
                action = Some(ErrorAction::Settings);
            }
        } else if retry && !matches!(error, Some(ApiError::NotFound { .. })) && ui.add(button::outline(t("errors.retry")).small()).clicked() {
            action = Some(ErrorAction::Retry);
        }
    });
    action
}

/// Toasts (sonner): bottom right.
pub mod toast {
    use super::*;

    pub fn configure(ctx: &egui::Context) {
        let settings = fastframe_ui::NotificationSettings { placement: fastframe_ui::NotificationPlacement::BottomRight, margin: Vec2::splat(24.0), width: 356.0, max_items: 3, timeout: 4.0 };
        Notifications::configure(ctx, settings);
    }

    pub fn success(ctx: &egui::Context, message: impl Into<String>) {
        Notifications::push(ctx, Notification::success(message));
    }
    pub fn error(ctx: &egui::Context, message: impl Into<String>) {
        Notifications::push(ctx, Notification::error(message));
    }
    pub fn info(ctx: &egui::Context, message: impl Into<String>) {
        Notifications::push(ctx, Notification::info(message));
    }
    /// A toast that stays, with one button. `clicked` reports it from `Notifications::show`.
    pub fn sticky(ctx: &egui::Context, id: &str, message: impl Into<String>, action: impl Into<String>) -> NotificationId {
        let id = NotificationId::new(Id::unique(id));
        Notifications::push(ctx, Notification::info(message).id(id).action(action).autohide(false))
    }
}

/// shadcn `DialogContent`: centred, 512 wide, 24 padding, title `text-lg font-semibold`. `body`
/// draws the content and any footer. `open` turns false on Escape, the close button or a click
/// outside.
pub fn dialog<R>(ctx: &egui::Context, id: &str, open: &mut bool, width: f32, title: &str, description: Option<&str>, body: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let mut dialog = Dialog::new(id).width(width).centered().padding(24.0).title(egui::RichText::new(title).font(crate::fonts::Family::DisplaySemibold.id(18.0)));
    if let Some(description) = description {
        dialog = dialog.description(egui::RichText::new(description).font(crate::fonts::Family::Sans.id(14.0)).color(MUTED_FOREGROUND));
    }
    fastframe_ui::set_look(ctx, crate::look::dialog_look());
    let shown = dialog.show(ctx, open, |ui| {
        // What the dialog holds keeps the usual popover colour.
        fastframe_ui::set_look(ui.ctx(), crate::look::look());
        body(ui)
    });
    fastframe_ui::set_look(ctx, crate::look::look());
    shown.inner
}
