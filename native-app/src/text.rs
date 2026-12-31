//! Text as the browser lays it out: a Tailwind size with its line height, letter spacing and
//! weight. Turkish aware upper casing.

use crate::fonts::Family;
use crate::{i18n, theme};
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Align2, Color32, Galley, Pos2, Rect, Response, Sense, Ui, Vec2, Widget};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Txt {
    text: String,
    size: theme::Size,
    family: Family,
    color: Color32,
    tracking: f32,
    upper: bool,
    wrap: bool,
    truncate: bool,
    align: Align,
}

/// Body text: Barlow 14/20 in the foreground colour.
pub fn txt(text: impl Into<String>) -> Txt {
    Txt { text: text.into(), size: theme::TEXT_SM, family: Family::Sans, color: theme::FOREGROUND, tracking: 0.0, upper: false, wrap: false, truncate: false, align: Align::Min }
}

/// A heading (`h1`..`h4`): Chakra Petch with `tracking-wide`.
pub fn heading(text: impl Into<String>) -> Txt {
    txt(text).family(Family::DisplayBold).tracking(0.025)
}

impl Txt {
    pub fn size(mut self, size: theme::Size) -> Self {
        self.size = size;
        self
    }
    /// Arbitrary size such as `text-[0.6875rem]` (line height 1.5).
    pub fn px(self, font: f32) -> Self {
        self.size(theme::Size { font, line: font * 1.5 })
    }
    pub fn line(mut self, line: f32) -> Self {
        self.size.line = line;
        self
    }
    pub fn xs(self) -> Self {
        self.size(theme::TEXT_XS)
    }
    pub fn sm(self) -> Self {
        self.size(theme::TEXT_SM)
    }
    pub fn base(self) -> Self {
        self.size(theme::TEXT_BASE)
    }
    pub fn lg(self) -> Self {
        self.size(theme::TEXT_LG)
    }
    pub fn xl(self) -> Self {
        self.size(theme::TEXT_XL)
    }
    pub fn xl2(self) -> Self {
        self.size(theme::TEXT_2XL)
    }
    pub fn xl3(self) -> Self {
        self.size(theme::TEXT_3XL)
    }
    pub fn xl4(self) -> Self {
        self.size(theme::TEXT_4XL)
    }
    pub fn family(mut self, family: Family) -> Self {
        self.family = family;
        self
    }
    pub fn medium(self) -> Self {
        let family = match self.family {
            Family::DisplayMedium | Family::DisplaySemibold | Family::DisplayBold => Family::DisplayMedium,
            _ => Family::SansMedium,
        };
        self.family(family)
    }
    pub fn semibold(self) -> Self {
        let family = match self.family {
            Family::DisplayMedium | Family::DisplaySemibold | Family::DisplayBold => Family::DisplaySemibold,
            _ => Family::SansSemibold,
        };
        self.family(family)
    }
    /// Bold. Barlow ships up to 600, so this is semibold for body text, as in the browser.
    pub fn bold(self) -> Self {
        let family = match self.family {
            Family::DisplayMedium | Family::DisplaySemibold | Family::DisplayBold => Family::DisplayBold,
            _ => Family::SansSemibold,
        };
        self.family(family)
    }
    /// `font-display`.
    pub fn display(self) -> Self {
        let family = match self.family {
            Family::Sans => Family::DisplayMedium,
            Family::SansMedium => Family::DisplayMedium,
            Family::SansSemibold => Family::DisplaySemibold,
            other => other,
        };
        self.family(family)
    }
    pub fn color(mut self, color: Color32) -> Self {
        self.color = color;
        self
    }
    pub fn muted(self) -> Self {
        self.color(theme::MUTED_FOREGROUND)
    }
    /// Letter spacing in em (`tracking-wider` = 0.05).
    pub fn tracking(mut self, em: f32) -> Self {
        self.tracking = em;
        self
    }
    /// CSS `uppercase`, with the language's casing. Never use it on player names.
    pub fn uppercase(mut self) -> Self {
        self.upper = true;
        self
    }
    /// Wraps at the available width.
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }
    /// One line, cut with an ellipsis at the available width.
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
    pub fn center(mut self) -> Self {
        self.align = Align::Center;
        self
    }
    pub fn right(mut self) -> Self {
        self.align = Align::Max;
        self
    }

    fn format(&self) -> TextFormat {
        TextFormat {
            font_id: self.family.id(self.size.font),
            color: self.color,
            line_height: Some(self.size.line),
            extra_letter_spacing: self.tracking * self.size.font,
            valign: Align::Center,
            ..Default::default()
        }
    }

    pub fn job(&self, max_width: f32) -> LayoutJob {
        let text = if self.upper { i18n::upper(&self.text) } else { self.text.clone() };
        let mut job = LayoutJob::default();
        job.append(&text, 0.0, self.format());
        job.halign = self.align;
        job.wrap = if self.truncate {
            TextWrapping { max_width, max_rows: 1, break_anywhere: true, ..Default::default() }
        } else if self.wrap {
            TextWrapping { max_width, ..Default::default() }
        } else {
            TextWrapping { max_width: f32::INFINITY, ..Default::default() }
        };
        job
    }

    pub fn galley(&self, ui: &Ui, max_width: f32) -> Arc<Galley> {
        ui.painter().layout_job(self.job(max_width))
    }

    /// Width of the text on one line.
    pub fn width(&self, ui: &Ui) -> f32 {
        self.galley(ui, f32::INFINITY).size().x
    }

    /// Paints with its line box anchored at `pos`; returns the box.
    pub fn paint(&self, ui: &Ui, pos: Pos2, anchor: Align2) -> Rect {
        self.paint_max(ui, pos, anchor, f32::INFINITY)
    }

    /// As [`Txt::paint`], truncated or wrapped at `max_width`.
    pub fn paint_max(&self, ui: &Ui, pos: Pos2, anchor: Align2, max_width: f32) -> Rect {
        let galley = self.galley(ui, max_width);
        let rect = anchor.anchor_size(pos, galley.size());
        // With a non-left halign the galley's x origin is its alignment anchor.
        let origin = Pos2::new(rect.min.x - galley.rect.min.x, rect.min.y);
        ui.painter().galley(origin, galley, self.color);
        rect
    }
}

impl Widget for Txt {
    fn ui(self, ui: &mut Ui) -> Response {
        let max = ui.available_width();
        let galley = self.galley(ui, max);
        let width = if self.align == Align::Min { galley.size().x } else { max };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(width, galley.size().y), Sense::hover());
        if ui.is_rect_visible(rect) {
            let x = match self.align {
                Align::Min => rect.min.x,
                Align::Center => rect.center().x,
                Align::Max => rect.max.x,
            };
            ui.painter().galley(Pos2::new(x, rect.min.y), galley, self.color);
        }
        response
    }
}

/// Several styled runs on one line (`<p>a <span>b</span></p>`), baseline aligned.
pub fn rich(parts: &[Txt], max_width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for part in parts {
        let text = if part.upper { i18n::upper(&part.text) } else { part.text.clone() };
        let mut format = part.format();
        format.valign = Align::BOTTOM;
        job.append(&text, 0.0, format);
    }
    job.wrap = TextWrapping { max_width, max_rows: 1, break_anywhere: true, ..Default::default() };
    job
}
