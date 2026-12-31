//! The My Account page: your own loadout while Valorant runs.

use crate::app::Cx;
use crate::i18n::{self, t};
use crate::icons::Icon;
use crate::local_data;
use crate::router::Route;
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::{button, loadout, page, rank, skeleton};
use clutchboard_core::api::henrik_region;
use clutchboard_core::local::MyLoadout;
use egui::{Align, Color32, CursorIcon, Frame, Layout, Margin, Sense, Stroke, Ui, Vec2, vec2};

#[derive(Default)]
pub struct MePage;

/// Shown while Valorant is closed; status is re-checked every 5s.
pub fn not_running(ui: &mut Ui) {
    page(ui, 576.0, 32.0, 64.0, 64.0, |ui| {
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.add(heading(t("local.notRunningTitle")).xl2().uppercase());
            ui.add(txt(t("local.notRunning")).px(16.0).line(24.0).muted().wrap().center());
            ui.add_space(16.0);
            let text = txt(t("local.waiting")).sm().muted();
            let width = text.width(ui) + 24.0;
            ui.allocate_ui_with_layout(vec2(width, 20.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                crate::widgets::spinner(ui, 16.0, MUTED_FOREGROUND);
                ui.add(text);
            });
        });
    });
}

/// The failing step and status code. True when "retry" was pressed.
pub fn local_error(ui: &mut Ui, error: &str) -> bool {
    let mut retry = false;
    Frame::new().fill(alpha(LOSS, 0.08)).stroke(Stroke::new(1.0, alpha(LOSS, 0.3))).corner_radius(RADIUS).inner_margin(Margin::same(16)).outer_margin(Margin::same(32)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
        ui.horizontal(|ui| {
            Icon::TriangleAlert.show(ui, 16.0, LOSS);
            ui.add(txt(t("local.error")).sm().medium());
        });
        ui.add(egui::Label::new(egui::RichText::new(error).monospace().size(12.0).color(MUTED_FOREGROUND)).wrap());
        retry = ui.add(button::outline(t("errors.retry")).small()).clicked();
    });
    retry
}

/// Riot ID (links to the profile), title and rank with RR.
fn my_name(ui: &mut Ui, cx: &mut Cx, me: &MyLoadout, title: Option<&str>) {
    let region = henrik_region(&me.region).to_owned();
    let mmr = local_data::mmr(cx, &region, &me.puuid);
    match &me.name {
        Some(name) if !name.game_name.is_empty() => {
            let id = ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.add(heading(name.game_name.as_str()).xl2().bold());
                ui.add(heading(format!("#{}", name.tag_line)).lg().semibold().color(alpha(Color32::WHITE, 0.6)));
            });
            let response = ui.interact(id.response.rect, ui.scope_id().with("my-name"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if response.clicked() {
                cx.navigate(Route::player(me.puuid.clone(), name.game_name.clone(), name.tag_line.clone()));
            }
        }
        _ => {
            ui.add(heading(t("nav.me")).xl2().bold());
        }
    }
    if let Some(title) = title.filter(|t| !t.is_empty()) {
        ui.add(txt(title).sm().medium().color(alpha(Color32::WHITE, 0.75)));
    }
    let Some(mmr) = mmr.data else { return };
    let current = &mmr.current;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        rank::rank_icon(ui, current.tier.id, 24.0);
        ui.add(rank::tier_name(cx, current.tier.id, &current.tier.name));
        if current.tier.id >= 3 {
            ui.add(txt(format!("{} {}", current.rr, t("profile.rrUnit"))).sm().medium().color(alpha(Color32::WHITE, 0.75)));
        }
        if let Some(peak) = mmr.peak.as_ref().filter(|p| p.tier.id >= 3) {
            ui.add(txt(format!("· {}", t("profile.peak"))).sm().medium().color(alpha(Color32::WHITE, 0.6)));
            ui.add(rank::tier_name(cx, peak.tier.id, &peak.tier.name).sm());
        }
    });
}

/// Title block with the refresh button. True when it was pressed.
pub fn header(ui: &mut Ui, fetching: bool, title: impl FnOnce(&mut Ui)) -> bool {
    let mut refresh = false;
    ui.horizontal(|ui| {
        ui.vertical(title);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let button = button::outline(t("profile.refresh")).small().icon(Icon::RefreshCw.plain(16.0));
            refresh = ui.add_enabled(!fetching, button).clicked();
        });
    });
    ui.add_space(24.0 - ui.spacing().item_spacing.y);
    refresh
}

impl MePage {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let status = local_data::status(cx, true);
        if status.is_pending() {
            page(ui, 1152.0, 32.0, 32.0, 32.0, |ui| {
                skeleton(ui, vec2(ui.available_width(), 256.0));
            });
            return;
        }
        if let (None, Some(error)) = (&status.data, &status.error) {
            if local_error(ui, error) {
                cx.q.invalidate("local/status");
            }
            return;
        }
        let Some(local) = status.data.as_ref().and_then(|s| s.as_ref().clone()) else {
            not_running(ui);
            return;
        };

        let query = local_data::my_loadout(cx);
        let skins = local_data::skins(cx);
        let mine = query.data.as_ref().and_then(|d| d.as_ref().as_ref());
        let title = mine.and_then(|m| local_data::title(cx, m.identity.player_title_id.as_deref().unwrap_or_default()));
        page(ui, 1152.0, 32.0, 32.0, 32.0, |ui| {
            let refresh = header(ui, query.fetching, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(heading(t("nav.me")).xl3().uppercase());
                ui.add(txt(format!("{} · {}", i18n::upper(&local.region), t("local.readOnly"))).sm().muted());
            });
            if refresh {
                cx.q.invalidate("local/loadout");
            }
            if let (None, Some(error)) = (&query.data, &query.error) {
                if local_error(ui, error) {
                    cx.q.invalidate("local/loadout");
                }
            } else if query.is_pending() || (mine.is_some() && skins.is_pending()) {
                skeleton(ui, vec2(ui.available_width(), 600.0));
            } else if let (Some(mine), Some(skins)) = (mine, skins.data.as_deref()) {
                loadout::loadout_view(ui, &mine.identity, &mine.loadout.guns, &mine.loadout.expressions, skins, |ui| my_name(ui, cx, mine, title.as_deref()));
            } else {
                ui.add(txt(t("local.loadoutUnavailable")).muted().wrap());
            }
        });
    }
}
