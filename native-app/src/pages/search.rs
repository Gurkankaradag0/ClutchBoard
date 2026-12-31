//! The search page.

use crate::app::Cx;
use crate::i18n::t;
use crate::text::{heading, txt};
use crate::theme::PRIMARY;
use crate::widgets::recent_list::recent_list;
use crate::widgets::{RiotSearch, SearchStyle, page};
use clutchboard_core::henrik::ApiError;

#[derive(Default)]
pub struct SearchPage {
    search: RiotSearch,
}

impl SearchPage {
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut Cx) {
        page(ui, 1024.0, 32.0, 64.0, 48.0, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add(txt(t("app.name")).xs().display().semibold().tracking(0.3).uppercase().color(PRIMARY));
            ui.add_space(8.0);
            ui.add(heading(t("search.title")).xl4().uppercase());
            ui.add_space(8.0);
            ui.add(txt(t("search.subtitle")).base().muted());
            ui.add_space(40.0);
            if !cx.services.core.henrik().has_key() {
                cx.error(ui, Some(&ApiError::NoKey), None, false);
                ui.add_space(40.0);
            }
            ui.scope(|ui| {
                ui.set_max_width(672.0);
                self.search.show(ui, cx, SearchStyle { large: true, autofocus: true });
            });
            ui.add_space(40.0);
            recent_list(ui, cx);
        });
    }
}
