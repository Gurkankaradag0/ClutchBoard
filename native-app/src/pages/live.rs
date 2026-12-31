//! The Live Match page: both teams of your (or a searched player's) match, with ranks, parties and skins.

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::images::img;
use crate::local_data::{self, Lobby};
use crate::pages::me::{header, local_error, not_running};
use crate::router::Route;
use crate::scroll::Tracked;
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::{Side, button, dialog, loadout, page, rank, skeleton, tooltip};
use clutchboard_core::api::henrik_region;
use clutchboard_core::assets::{SkinIndex, img as urls};
use clutchboard_core::local::{FEATURED_WEAPONS, LiveMatch, LivePlayer, LobbyParty, LobbyView, PlayerLoadout, Reveal};
use egui::{Align, CursorIcon, Frame, Layout, Margin, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};

#[derive(Default)]
pub struct LivePage {
    lobby: Lobby,
    /// The player whose full loadout is open.
    open: Option<String>,
}

/// A name to show: the client's, or the looked up one of a hidden player.
pub fn shown_name(game: &LiveMatch, intel: &LobbyView, player: &LivePlayer) -> Option<(String, String)> {
    if is_hidden(game, player) {
        match intel.names.get(&player.subject) {
            Some(Reveal::Name { name, tag }) => Some((name.clone(), tag.clone())),
            _ => None,
        }
    } else {
        game.name_of(&player.subject).filter(|n| !n.game_name.is_empty()).map(|n| (n.game_name.clone(), n.tag_line.clone()))
    }
}

pub fn is_hidden(game: &LiveMatch, player: &LivePlayer) -> bool {
    player.identity.incognito && player.subject != game.puuid && player.subject != game.target
}

/// "Party of 2" / "Probably a party of 2".
pub fn party_text(party: &LobbyParty) -> String {
    let key = if party.inferred { "local.partyInferred" } else { "match.party" };
    t_args(key, &[("n", &party.size)])
}

/// Name, or "Hidden" with the button that looks it up.
fn player_name(ui: &mut Ui, cx: &mut Cx, game: &LiveMatch, intel: &LobbyView, player: &LivePlayer) {
    let hidden = is_hidden(game, player);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if let Some((name, tag)) = shown_name(game, intel, player) {
            if hidden {
                Icon::EyeOff.show(ui, 14.0, MUTED_FOREGROUND);
            }
            let width = ui.available_width();
            let job = crate::text::rich(&[txt(name.as_str()).medium(), txt(format!(" #{tag}")).medium().muted()], f32::INFINITY);
            let mut job = job;
            job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, ..Default::default() };
            let galley = ui.painter().layout_job(job);
            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::click());
            ui.painter().galley(rect.min, galley, FOREGROUND);
            if response.hovered() {
                ui.painter().hline(rect.x_range(), rect.bottom() - 3.0, Stroke::new(1.0, FOREGROUND));
            }
            if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                cx.navigate(Route::player(player.subject.clone(), name, tag));
            }
        } else if hidden {
            Icon::EyeOff.show(ui, 16.0, MUTED_FOREGROUND);
            ui.add(txt(t("local.hidden")).muted());
            let reveal = intel.names.get(&player.subject);
            match reveal {
                Some(Reveal::Pending) => {
                    crate::widgets::spinner(ui, 14.0, MUTED_FOREGROUND);
                }
                Some(Reveal::Failed(reasons)) => {
                    let (rect, response) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    Icon::ScanSearch.paint(ui, rect.center(), 14.0, alpha(MUTED_FOREGROUND, 0.5));
                    let text = format!("{}\n{}", t("local.revealFailed"), reasons.join(" · "));
                    tooltip(ui, &response, &text, Side::Top);
                }
                _ => {
                    if button::icon(ui, button::Variant::Ghost, Icon::ScanSearch, t("local.reveal"), 24.0).clicked() {
                        local_data::reveal(cx, game, &player.subject);
                    }
                }
            }
        } else {
            ui.add(txt("—").muted());
        }
    });
}

pub fn agent_picture(ui: &Ui, player: &LivePlayer, rect: Rect) {
    ui.painter().rect_filled(rect, RADIUS_SM, MUTED);
    if !player.character_id.is_empty() {
        img(urls::agent(&player.character_id.to_lowercase())).bare().paint_at(ui, rect);
    }
}

struct Row<'a> {
    game: &'a LiveMatch,
    intel: &'a LobbyView,
    player: &'a LivePlayer,
    loadout: Option<&'a PlayerLoadout>,
    skins: Option<&'a SkinIndex>,
}

impl LivePage {
    fn row(&mut self, ui: &mut Ui, cx: &mut Cx, row: Row<'_>) {
        let Row { game, intel, player, loadout, skins } = row;
        let me = player.subject == *if game.target.is_empty() { &game.puuid } else { &game.target };
        let party = intel.parties.get(&player.subject);
        let region = henrik_region(&game.region).to_owned();
        let mmr = local_data::mmr(cx, &region, &player.subject);
        let response = Frame::new().fill(if me { ACCENT } else { CARD }).corner_radius(RADIUS).inner_margin(Margin::symmetric(16, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.allocate_ui_with_layout(vec2(ui.available_width(), 56.0), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                let (agent, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
                agent_picture(ui, player, agent);
                // Narrow windows shrink the name column and the skins.
                let total = ui.available_width() + 60.0;
                let name_width = (total * 0.24).clamp(150.0, 224.0);
                ui.allocate_ui_with_layout(vec2(name_width, 44.0), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(name_width);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let level = player.identity.account_level.filter(|_| !player.identity.hide_account_level);
                    if level.is_none() {
                        ui.add_space(12.0);
                    }
                    player_name(ui, cx, game, intel, player);
                    if let Some(level) = level {
                        ui.add(txt(t_args("profile.level", &[("n", &level)])).xs().muted());
                    }
                });
                ui.allocate_ui_with_layout(vec2(144.0, 32.0), Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(144.0);
                    if let Some(mmr) = &mmr.data {
                        rank::rank_badge(ui, cx, mmr.current.tier.id, &mmr.current.tier.name, 24.0);
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let ready = loadout.is_some() && skins.is_some();
                    if all_button(ui, ready).clicked() {
                        self.open = Some(player.subject.clone());
                    }
                    let width = ((ui.available_width() - 24.0) / 4.0).min(112.0).floor();
                    if let (Some(loadout_), Some(skins)) = (loadout, skins) {
                        // Right to left, so last weapon first.
                        for id in FEATURED_WEAPONS.iter().rev() {
                            let Some(gun) = loadout_.guns.iter().find(|g| g.weapon_id == *id) else { continue };
                            if let Some(skin) = skins.resolve(gun) {
                                loadout::skin_tile(ui, skin, gun.buddy_level_id.as_deref(), width);
                            }
                        }
                    }
                });
            });
        });
        let rect = response.response.rect;
        if let Some(party) = party {
            ui.painter().with_clip_rect(Rect::from_min_max(rect.min, pos2(rect.left() + 4.0, rect.bottom())).intersect(ui.clip_rect())).rect_filled(rect, RADIUS, PARTY[party.color % PARTY.len()]);
            let strip = ui.interact(Rect::from_min_max(rect.min, pos2(rect.left() + 56.0, rect.bottom())), ui.scope_id().with(("party", &player.subject)), Sense::hover());
            tooltip(ui, &strip, &party_text(party), Side::Top);
        }
    }

    fn all_skins(&mut self, cx: &mut Cx, game: &LiveMatch, intel: &LobbyView, skins: Option<&SkinIndex>) {
        let Some(puuid) = self.open.clone() else { return };
        let loadouts = local_data::loadouts(game);
        let (Some(player), Some(loadout_), Some(skins)) = (game.players().iter().find(|p| p.subject == puuid), loadouts.get(&puuid), skins) else {
            self.open = None;
            return;
        };
        let ctx = cx.ctx.clone();
        let screen = ctx.content_rect().size();
        let mut open = true;
        let title = shown_name(game, intel, player).map_or_else(|| t("local.hidden").to_owned(), |(n, tag)| format!("{n}#{tag}"));
        dialog(&ctx, "all-skins", &mut open, (screen.x - 80.0).min(1100.0), t("local.allSkins"), None, |ui| {
            egui::ScrollArea::vertical()
                .max_height(screen.y * 0.9 - 110.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    loadout::loadout_view(ui, &player.identity, &loadout_.guns, &loadout_.expressions, skins, |ui| {
                        ui.add(heading(title.as_str()).xl2().bold());
                    });
                })
                .tracked(ui);
        });
        // A click on the name inside navigates away.
        if !open {
            self.open = None;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let of = match &cx.route {
            // The label follows renames; the player is the puuid.
            Route::Live { of } => of.clone().map(|(puuid, label)| {
                let label = cx.services.core.stores.current_name(&puuid).map_or(label, |(name, tag)| format!("{name}#{tag}"));
                (puuid, label)
            }),
            _ => None,
        };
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
        if status.data.as_ref().is_none_or(|s| s.is_none()) {
            not_running(ui);
            return;
        }

        let target = of.as_ref().map(|(puuid, _)| puuid.as_str());
        let query = local_data::live(cx, target, true);
        let game = query.data.as_ref().and_then(|d| d.as_ref().as_ref());
        let intel = self.lobby.view(cx, &query).unwrap_or_default();
        let skins = game.map(|_| local_data::skins(cx)).and_then(|q| q.data);
        let skins = skins.as_deref().map(|s| &**s);

        page(ui, 1152.0, 32.0, 32.0, 32.0, |ui| {
            let refresh = header(ui, query.fetching, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    // The name stays as typed: uppercase would turn i into İ.
                    if let Some((_, name)) = &of {
                        ui.add(heading(name.as_str()).xl3().bold());
                    }
                    ui.add(heading(t("nav.live")).xl3().bold().uppercase());
                });
                let phase = game.map_or("local.noMatch", |g| if g.phase == "pregame" { "local.pregame" } else { "local.ingame" });
                ui.add(txt(format!("{} · {}", t(phase), t("local.autoRefresh"))).sm().muted());
            });
            if refresh {
                cx.q.invalidate(&local_data::live_key(target));
            }
            if let (None, Some(error)) = (&query.data, &query.error) {
                if local_error(ui, error) {
                    cx.q.invalidate(&local_data::live_key(target));
                }
                return;
            }
            if query.is_pending() {
                skeleton(ui, vec2(ui.available_width(), 384.0));
                return;
            }
            let Some(game) = game else {
                crate::widgets::feedback::empty(ui, t("local.noMatchHint"));
                return;
            };

            let loadouts = local_data::loadouts(game);
            let tracked = if game.target.is_empty() { &game.puuid } else { &game.target };
            let my_team = game.players().iter().find(|p| &p.subject == tracked).and_then(|p| p.team_id.clone()).or_else(|| game.my_team().map(str::to_owned));
            // Teams relative to the tracked player.
            let mut teams = game.teams();
            teams.sort_by_key(|(team, _)| Some(*team) != my_team.as_deref());
            for (team, players) in teams {
                let mine = Some(team) == my_team.as_deref() || team == my_team.as_deref().unwrap_or_default();
                let label = if !mine {
                    "local.enemies"
                } else if of.is_some() {
                    "local.theirTeam"
                } else {
                    "local.allies"
                };
                ui.add(txt(i18n::upper(t(label))).sm().semibold().color(if mine { WIN } else { LOSS }));
                ui.add_space(8.0 - ui.spacing().item_spacing.y);
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    for player in players {
                        ui.push_id(&player.subject, |ui| self.row(ui, cx, Row { game, intel: &intel, player, loadout: loadouts.get(&player.subject), skins }));
                    }
                });
                ui.add_space(24.0 - ui.spacing().item_spacing.y);
            }
            if !intel.parties.is_empty() {
                ui.add(txt(t("local.partyHint")).xs().muted().wrap());
            }
            if intel.parties.values().any(|p| p.inferred) {
                ui.add(txt(t("local.partyInferredHint")).xs().muted().wrap());
            }
        });
        if let Some(game) = game {
            self.all_skins(cx, game, &intel, skins);
        }
    }
}

/// The square "all skins" button (`h-14 w-14`).
fn all_button(ui: &mut Ui, enabled: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(56.0), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, t("local.allSkins")));
    let dim = if enabled { 1.0 } else { 0.5 };
    let hovered = enabled && response.hovered();
    ui.painter().rect(rect, RADIUS, alpha(INPUT, if hovered { 0.5 } else { 0.3 * dim }), Stroke::new(1.0, alpha(INPUT, dim)), egui::StrokeKind::Inside);
    Icon::LayoutGrid.paint(ui, rect.center() - vec2(0.0, 8.0), 16.0, alpha(FOREGROUND, dim));
    txt(t("local.all")).px(10.0).line(14.0).medium().tracking(0.05).uppercase().color(alpha(FOREGROUND, dim)).paint(ui, rect.center() + vec2(0.0, 12.0), egui::Align2::CENTER_CENTER);
    tooltip(ui, &response, t("local.allSkins"), Side::Top);
    response
}
