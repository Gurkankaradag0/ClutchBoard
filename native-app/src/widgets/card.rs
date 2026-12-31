//! Cards, the overview `Panel` and the stat blocks.

use crate::text::{heading, txt};
use crate::theme::*;
use egui::{Color32, Frame, Margin, Rect, Stroke, Ui, UiBuilder, Vec2};

/// `rounded-md border bg-card` with `padding`.
pub fn frame(padding: impl Into<Margin>) -> Frame {
    // egui puts the stroke outside the margin, as CSS `border-box` adds it inside the box.
    Frame::new().fill(CARD).stroke(Stroke::new(1.0, BORDER)).corner_radius(RADIUS).inner_margin(padding.into())
}

/// A full-width card.
pub fn card<R>(ui: &mut Ui, padding: i8, add: impl FnOnce(&mut Ui) -> R) -> R {
    frame(padding)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// A card with a header line: title (`text-sm font-semibold uppercase`), an optional `aside` on
/// the right, then the body with 16px padding.
type Aside<'a> = Box<dyn FnOnce(&mut Ui) + 'a>;

pub struct Panel<'a> {
    title: String,
    aside: Option<Aside<'a>>,
    padding: i8,
    compact: bool,
}

impl<'a> Panel<'a> {
    pub fn new(title: impl Into<String>) -> Self {
        Self { title: title.into(), aside: None, padding: 16, compact: false }
    }
    /// Right side of the header (added right to left).
    pub fn aside(mut self, add: impl FnOnce(&mut Ui) + 'a) -> Self {
        self.aside = Some(Box::new(add));
        self
    }
    /// The aside is a line of text: the header stays as low as without one.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
    /// Body padding (default 16).
    pub fn padding(mut self, padding: i8) -> Self {
        self.padding = padding;
        self
    }

    pub fn show<R>(self, ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
        frame(0)
            .show(ui, |ui| {
                let width = ui.available_width();
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                // `px-4 py-2.5`: 10 + 20 + 10, taller when the aside is.
                let height = if self.aside.is_some() && !self.compact { 52.0 } else { 40.0 };
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
                heading(self.title).sm().semibold().uppercase().paint(ui, rect.left_center() + Vec2::new(16.0, 0.0), egui::Align2::LEFT_CENTER);
                if let Some(aside) = self.aside {
                    let inner = Rect::from_min_max(rect.min + Vec2::new(16.0, 0.0), rect.max - Vec2::new(16.0, 0.0));
                    let layout = egui::Layout::right_to_left(egui::Align::Center);
                    aside(&mut ui.new_child(UiBuilder::new().max_rect(inner).layout(layout)));
                }
                ui.painter().hline(rect.x_range(), rect.bottom() + 0.5, Stroke::new(1.0, BORDER));
                ui.add_space(1.0);
                Frame::new().inner_margin(Margin::same(self.padding)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    body(ui)
                })
            })
            .inner
            .inner
    }
}

/// The big number of a summary: label `text-xs uppercase`, value `text-3xl font-bold` display.
pub fn stat_big(ui: &mut Ui, label: &str, value: &str, tone: Option<Color32>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(txt(label).xs().muted().uppercase());
        ui.add(heading(value).xl3().color(tone.unwrap_or(FOREGROUND)));
    });
}

/// The small stat tile: `rounded-md bg-background/60 px-3 py-2`, value `text-lg` display.
pub fn stat_small(ui: &mut Ui, width: f32, label: &str, value: &str) {
    Frame::new().fill(alpha(BACKGROUND, 0.6)).corner_radius(RADIUS).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width((width - 24.0).max(0.0));
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(txt(label).xs().muted().uppercase().truncate());
        ui.add(txt(value).lg().display().semibold());
    });
}
