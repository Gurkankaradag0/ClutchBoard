//! The Players tab: everyone met in the loaded matches.

use super::data::{Archive, Profile, skeleton_rows};
use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::router::{ProfileTab, Route};
use crate::text::txt;
use crate::widgets::teammates::{MateAction, load_more, table_columns, teammates_table};
use crate::widgets::{empty, error_state, page};
use egui::{Ui, Vec2};
use std::sync::Arc;

#[derive(Default)]
pub struct PlayersTab {
    archive: Archive,
    /// Column widths, measured for `of`.
    of: (usize, &'static str),
    columns: Vec<f32>,
}

impl PlayersTab {
    pub fn release(&mut self) {
        self.archive.release();
        self.of = Default::default();
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, p: &Profile) {
        let matches = self.archive.get(cx, p);
        page(ui, 1216.0, 32.0, 24.0, 24.0, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if matches.is_pending() {
                return skeleton_rows(ui, 6);
            }
            if let Some(error) = matches.error() {
                if let Some(crate::widgets::ErrorAction::Settings) = error_state(ui, Some(error), None, false) {
                    cx.navigate(Route::Settings);
                }
                return;
            }
            let Some(loaded) = matches.loaded.as_ref() else { return };
            ui.add(txt(t_args("mates.explain", &[("n", &loaded.matches.len())])).muted().wrap());
            ui.add_space(12.0);
            let mut action = None;
            if loaded.mates.is_empty() {
                empty(ui, t("mates.empty"));
            } else {
                let of = (Arc::as_ptr(loaded) as usize, i18n::lang().code());
                if of != self.of {
                    self.of = of;
                    self.columns = table_columns(ui, &loaded.mates);
                }
                action = teammates_table(ui, &loaded.mates, &self.columns);
            }
            if load_more(ui, cx, &matches.state) {
                Archive::load_more(cx, p);
            }
            match action {
                Some(MateAction::Profile(puuid, name, tag)) => cx.navigate(Route::player(puuid, name, tag)),
                Some(MateAction::Shared(puuid)) => {
                    if let Route::Profile { name, tag, mode, puuid: of, .. } = cx.route.clone() {
                        cx.navigate(Route::Profile { name, tag, tab: ProfileTab::PlayerWith(puuid), mode, puuid: of });
                    }
                }
                _ => {}
            }
        });
    }
}
