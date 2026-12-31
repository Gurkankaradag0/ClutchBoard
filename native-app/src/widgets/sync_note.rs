//! The sync note: shown while newer matches load in the background.

use crate::app::Cx;
use crate::i18n::{t, t_args};
use crate::icons::Icon;
use crate::text::txt;
use crate::theme::MUTED_FOREGROUND;
use clutchboard_core::sync::ArchiveState;
use egui::{Align2, Sense, Ui, Vec2};
use std::time::Duration;

/// Says that requests are waiting for the Henrik quota, so a skeleton never looks stuck. Takes
/// no room otherwise.
pub fn quota_note(ui: &mut Ui, cx: &Cx) {
    if cx.q.in_flight() == 0 {
        return;
    }
    // The wait starts on a worker thread: look again while something is in flight.
    ui.ctx().request_repaint_after(Duration::from_secs(1));
    let Some(secs) = cx.services.core.henrik().waiting_secs() else { return };
    crate::widgets::page(ui, 1216.0, 32.0, 8.0, 0.0, |ui| line(ui, &t_args("errors.waiting", &[("n", &secs)])));
}

fn line(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
    Icon::Loader.paint_spinning(ui, egui::pos2(rect.left() + 11.0, rect.center().y), 14.0, MUTED_FOREGROUND);
    txt(text).xs().muted().paint(ui, egui::pos2(rect.left() + 26.0, rect.center().y), Align2::LEFT_CENTER);
    ui.add_space(8.0);
}

/// 16px line and `mb-2`.
pub fn sync_note(ui: &mut Ui, state: &ArchiveState) {
    if !state.syncing || state.matches.is_empty() {
        return;
    }
    let text = if state.found > 0 { t_args("archive.found", &[("n", &state.found)]) } else { t("archive.syncing").to_owned() };
    line(ui, &text);
}
