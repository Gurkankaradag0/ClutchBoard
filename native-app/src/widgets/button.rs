//! shadcn/ui's Button variants on fastframe-ui's `Button`.
//!
//! `ui.add(button::outline("Yenile").small().icon(Icon::RefreshCw.plain(16.0)))`

use crate::fonts::Family;
use crate::icons::Icon;
use crate::theme::*;
use egui::{Color32, Image, Response, Ui, Vec2, WidgetText};
use fastframe_ui::{Button, ButtonConfiguration, ButtonStyle, Size, Tint, Tokens};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Default,
    Secondary,
    Outline,
    Ghost,
    Destructive,
    Link,
}

impl Variant {
    /// (fill, text, border) at rest or hovered.
    fn colors(self, hovered: bool, selected: bool) -> (Color32, Color32, Option<Color32>) {
        let hovered = hovered || selected;
        match self {
            Variant::Default => (if hovered { alpha(PRIMARY, 0.9) } else { PRIMARY }, PRIMARY_FOREGROUND, None),
            Variant::Secondary => (if hovered { alpha(SECONDARY, 0.8) } else { SECONDARY }, SECONDARY_FOREGROUND, None),
            Variant::Outline => (alpha(INPUT, if hovered { 0.5 } else { 0.3 }), if hovered { ACCENT_FOREGROUND } else { FOREGROUND }, Some(INPUT)),
            Variant::Ghost => (if hovered { alpha(ACCENT, 0.5) } else { Color32::TRANSPARENT }, if hovered { ACCENT_FOREGROUND } else { FOREGROUND }, None),
            Variant::Destructive => (alpha(DESTRUCTIVE, if hovered { 0.9 } else { 0.6 }), Color32::WHITE, None),
            Variant::Link => (Color32::TRANSPARENT, PRIMARY, None),
        }
    }
}

impl ButtonStyle for Variant {
    fn paint(&self, ui: &Ui, button: &ButtonConfiguration<'_>) {
        let state = button.state;
        let (mut fill, mut text, mut border) = self.colors(state.hovered, state.selected);
        if !state.enabled {
            (fill, text, border) = self.colors(false, false);
        }
        // `disabled:opacity-50`. A disabled `Ui` already fades everything it paints by half;
        // only a button disabled on its own needs it here.
        if !state.enabled && ui.is_enabled() {
            fill = alpha(fill, 0.5);
            text = alpha(text, 0.5);
            border = border.map(|c| alpha(c, 0.5));
        }
        button.paint_frame(button.corner_radius.min(RADIUS), fill, border);
        button.paint_content(ui, text, *self == Variant::Link && state.hovered);
        button.paint_focus_ring(button.tokens(), RADIUS);
    }

    fn font(&self, _ctx: &egui::Context, theme: &Tokens, size: Size, _tint: Option<Tint>) -> egui::FontId {
        Family::SansMedium.id(theme.shape.controls.text_sizes[size])
    }
}

static DEFAULT: Variant = Variant::Default;
static SECONDARY_STYLE: Variant = Variant::Secondary;
static OUTLINE: Variant = Variant::Outline;
static GHOST: Variant = Variant::Ghost;
static DESTRUCTIVE_STYLE: Variant = Variant::Destructive;
static LINK: Variant = Variant::Link;

fn styled(label: impl Into<WidgetText>, style: &'static Variant) -> Button<'static> {
    Button::new(label).style(style)
}

pub fn primary(label: impl Into<WidgetText>) -> Button<'static> {
    styled(label, &DEFAULT)
}
pub fn secondary(label: impl Into<WidgetText>) -> Button<'static> {
    styled(label, &SECONDARY_STYLE)
}
pub fn outline(label: impl Into<WidgetText>) -> Button<'static> {
    styled(label, &OUTLINE)
}
pub fn ghost(label: impl Into<WidgetText>) -> Button<'static> {
    styled(label, &GHOST)
}
pub fn destructive(label: impl Into<WidgetText>) -> Button<'static> {
    styled(label, &DESTRUCTIVE_STYLE)
}
pub fn link(label: impl Into<WidgetText>) -> Button<'static> {
    styled(label, &LINK)
}

/// A square icon button: `size` 24 (icon-xs), 32 (icon-sm), 36 (icon) or 40. `tooltip` is also
/// its accessible name.
pub fn icon(ui: &mut Ui, variant: Variant, glyph: Icon, tooltip: &str, size: f32) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let enabled = ui.is_enabled();
    if ui.is_rect_visible(rect) {
        // A disabled `Ui` fades this by itself (`disabled:opacity-50`).
        let (fill, text, border) = variant.colors(response.hovered() && enabled, false);
        ui.painter().rect(rect, RADIUS, fill, border.map_or(egui::Stroke::NONE, |c| egui::Stroke::new(1.0, c)), egui::StrokeKind::Inside);
        glyph.paint(ui, rect.center(), if size < 30.0 { 12.0 } else { 16.0 }, text);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    if enabled {
        response = response.on_hover_cursor(egui::CursorIcon::Default);
    }
    response
}

impl Icon {
    /// The icon as an image for `Button::icon` (the button tints it).
    pub fn plain(self, size: f32) -> Image<'static> {
        self.image(Color32::WHITE, size)
    }
}
