//! The compact live match: ranks, parties and skins.

use crate::app::Cx;
use crate::i18n::{self, t};
use crate::icons::Icon;
use crate::local_data::{self, Lobby};
use crate::pages::live::{agent_picture, is_hidden, party_text, shown_name};
use crate::services::Command;
use crate::text::{rich, txt};
use crate::theme::*;
use crate::widgets::{Side, button, loadout, rank, tooltip};
use clutchboard_core::api::henrik_region;
use clutchboard_core::assets::{SkinIndex, category_rank};
use clutchboard_core::local::{FEATURED_WEAPONS, LiveMatch, LivePlayer, LobbyView, PlayerLoadout, Reveal};
use egui::{Align, CursorIcon, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use std::collections::HashSet;

#[derive(Default)]
pub struct LivePanel {
    lobby: Lobby,
    /// Players whose every skin is listed.
    expanded: HashSet<String>,
}

struct Match<'a> {
    game: &'a LiveMatch,
    intel: &'a LobbyView,
    skins: Option<&'a SkinIndex>,
}

impl LivePanel {
    fn skins(ui: &mut Ui, skins: &SkinIndex, worn: &PlayerLoadout, all: bool) -> bool {
        let mut clicked = false;
        let mut guns: Vec<_> = if all { worn.guns.iter().collect() } else { FEATURED_WEAPONS.iter().filter_map(|id| worn.guns.iter().find(|g| g.weapon_id == *id)).collect() };
        if all {
            guns.sort_by_key(|g| skins.weapons.get(&g.weapon_id).map_or(-1, |w| category_rank(&w.category)));
        }
        for gun in guns {
            if let Some(skin) = skins.resolve(gun) {
                clicked |= loadout::mini_tile(ui, skin, all).clicked();
            }
        }
        clicked
    }

    fn row(&mut self, ui: &mut Ui, cx: &mut Cx, m: &Match<'_>, player: &LivePlayer, worn: Option<&PlayerLoadout>) {
        let Match { game, intel, skins } = *m;
        let puuid = player.subject.as_str();
        let me = puuid == game.puuid;
        let hidden = is_hidden(game, player);
        let shown = shown_name(game, intel, player);
        let title = shown.as_ref().map_or_else(|| t("local.hidden").to_owned(), |(n, tag)| format!("{n}#{tag}"));
        let region = henrik_region(&game.region).to_owned();
        let mmr = local_data::mmr(cx, &region, puuid);
        let expanded = self.expanded.contains(puuid);
        let response = Frame::new().fill(if me { alpha(egui::Color32::WHITE, 0.06) } else { egui::Color32::TRANSPARENT }).corner_radius(RADIUS).inner_margin(Margin::symmetric(6, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 28.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (agent, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                agent_picture(ui, player, agent);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if let (Some(worn), Some(skins)) = (worn, skins) {
                        let (rect, open) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                        open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("local.allSkins")));
                        ui.painter().rect_filled(rect, RADIUS_SM, alpha(egui::Color32::WHITE, if open.hovered() { 0.1 } else { 0.05 }));
                        Icon::LayoutGrid.paint(ui, rect.center(), 14.0, if open.hovered() { FOREGROUND } else { MUTED_FOREGROUND });
                        tooltip(ui, &open, t("local.allSkins"), Side::Top);
                        if open.clicked() {
                            cx.services.send(Command::Open { id: format!("inventory-{puuid}"), title: title.clone() });
                        }
                        let mut toggle = false;
                        if !expanded {
                            // Right to left: a left-to-right group keeps the weapon order.
                            ui.allocate_ui_with_layout(vec2(236.0f32.min(ui.available_width() * 0.6), 24.0), Layout::left_to_right(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                toggle = Self::skins(ui, skins, worn, false);
                            });
                        }
                        if toggle {
                            self.expanded.insert(puuid.to_owned());
                        }
                    }
                    if let Some(mmr) = &mmr.data {
                        rank::rank_icon(ui, mmr.current.tier.id, 20.0);
                    }
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if hidden {
                            Icon::EyeOff.show(ui, 14.0, MUTED_FOREGROUND);
                        }
                        if let Some((name, tag)) = &shown {
                            let mut job = rich(&[txt(name.as_str()).sm(), txt(format!(" #{tag}")).xs().muted()], f32::INFINITY);
                            job.wrap = egui::text::TextWrapping { max_width: ui.available_width(), max_rows: 1, break_anywhere: true, ..Default::default() };
                            let galley = ui.painter().layout_job(job);
                            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
                            ui.painter().galley(rect.min, galley, FOREGROUND);
                            if response.hovered() {
                                ui.painter().hline(rect.x_range(), rect.bottom() - 2.0, Stroke::new(1.0, FOREGROUND));
                            }
                            if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(t("chat.career")).clicked() {
                                cx.services.send(Command::Open { id: format!("career-{puuid}"), title: title.clone() });
                            }
                        } else if hidden {
                            ui.add(txt(t("local.hidden")).sm().muted());
                            match intel.names.get(puuid) {
                                Some(Reveal::Pending) => {
                                    crate::widgets::spinner(ui, 14.0, MUTED_FOREGROUND);
                                }
                                Some(Reveal::Failed(_)) => {
                                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                                    Icon::ScanSearch.paint(ui, rect.center(), 14.0, alpha(MUTED_FOREGROUND, 0.4));
                                    response.on_hover_text(t("local.revealFailed"));
                                }
                                _ => {
                                    if button::icon(ui, button::Variant::Ghost, Icon::ScanSearch, t("local.reveal"), 24.0).on_hover_text(t("local.reveal")).clicked() {
                                        local_data::reveal(cx, game, puuid);
                                    }
                                }
                            }
                        } else {
                            ui.add(txt("—").sm());
                        }
                    });
                });
            });
            if expanded && let (Some(worn), Some(skins)) = (worn, skins) {
                let mut collapse = false;
                ui.horizontal(|ui| {
                    ui.add_space(36.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                        collapse = Self::skins(ui, skins, worn, true);
                    });
                });
                if collapse {
                    self.expanded.remove(puuid);
                }
            }
        });
        if let Some(party) = intel.parties.get(puuid) {
            let rect = response.response.rect;
            let strip = Rect::from_min_max(rect.min, pos2(rect.left() + 3.0, rect.bottom()));
            ui.painter().with_clip_rect(strip.intersect(ui.clip_rect())).rect_filled(rect, RADIUS, PARTY[party.color % PARTY.len()]);
            let hover = ui.interact(strip.expand2(vec2(3.0, 0.0)), ui.scope_id().with(("party", puuid)), Sense::hover());
            hover.on_hover_text(party_text(party));
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let status = local_data::status(cx, true);
        if status.data.as_ref().is_none_or(|s| s.is_none()) {
            super::note(ui, t("local.notRunningTitle"));
            return;
        }
        let query = local_data::live(cx, None, true);
        let Some(game) = query.data.as_ref().and_then(|d| d.as_ref().as_ref()) else {
            super::note(ui, t("local.noMatch"));
            return;
        };
        let intel = self.lobby.view(cx, &query).unwrap_or_default();
        let skins = local_data::skins(cx).data;
        let loadouts = local_data::loadouts(game);
        let my_team = game.my_team().map(str::to_owned);
        let mut teams = game.teams();
        teams.sort_by_key(|(team, _)| Some(*team) != my_team.as_deref());

        ui.spacing_mut().item_spacing.y = 8.0;
        let phase = if game.phase == "pregame" { "local.pregame" } else { "local.ingame" };
        ui.add(txt(format!(" {}", i18n::upper(t(phase)))).px(11.0).line(16.0).muted());
        let m = Match { game, intel: &intel, skins: skins.as_deref().map(|s| &**s) };
        for (team, players) in teams {
            let mine = Some(team) == my_team.as_deref() || my_team.is_none();
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let label = i18n::upper(t(if mine { "local.allies" } else { "local.enemies" }));
                ui.add(txt(format!(" {label}")).px(11.0).line(16.0).semibold().color(if mine { WIN } else { LOSS }));
                for player in players {
                    ui.push_id(&player.subject, |ui| self.row(ui, cx, &m, player, loadouts.get(&player.subject)));
                }
            });
        }
    }
}
