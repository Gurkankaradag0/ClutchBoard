//! Per player windows: career (rank and latest matches) and inventory (every skin).

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::images::img;
use crate::local_data;
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::{loadout, rank};
use clutchboard_core::assets::img as urls;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::models::Match;
use clutchboard_core::stats::{Outcome, find_player, match_result};
use egui::{Align, Align2, Color32, Frame, Layout, Margin, Rect, Sense, Ui, Vec2, pos2, vec2};

fn outcome_color(outcome: Outcome) -> Color32 {
    match outcome {
        Outcome::Win => WIN,
        Outcome::Loss => LOSS,
        Outcome::Draw => DRAW,
    }
}

fn match_row(ui: &mut Ui, m: &Match, puuid: &str) {
    let Some(me) = find_player(m, puuid) else { return };
    let result = match_result(m, puuid);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().rect_filled(rect, RADIUS, alpha(Color32::WHITE, 0.05));
    let color = outcome_color(result.outcome);
    ui.painter().with_clip_rect(Rect::from_min_size(rect.min, vec2(4.0, rect.height())).intersect(ui.clip_rect())).rect_filled(rect, RADIUS, color);
    let agent = Rect::from_min_size(pos2(rect.left() + 12.0, rect.center().y - 16.0), Vec2::splat(32.0));
    ui.painter().rect_filled(agent, RADIUS_SM, Color32::from_black_alpha(77));
    img(urls::agent(&me.agent.id)).bare().paint_at(ui, agent);

    let right = rect.right() - 10.0;
    txt(format!("{}/{}/{}", me.stats.kills, me.stats.deaths, me.stats.assists)).xs().display().semibold().paint(ui, pos2(right, rect.center().y), Align2::RIGHT_CENTER);
    let score = result.placement.map_or_else(|| format!("{}:{}", result.us, result.them), |p| format!("#{p}"));
    txt(score).sm().display().bold().color(color).paint(ui, pos2(right - 74.0, rect.center().y), Align2::RIGHT_CENTER);

    let left = agent.right() + 10.0;
    let width = right - 74.0 - 50.0 - left;
    txt(m.metadata.map.name.as_str()).sm().semibold().truncate().paint_max(ui, pos2(left, rect.top() + 5.0), Align2::LEFT_TOP, width);
    let queue = i18n::queue_label(&m.metadata.queue.id, &m.metadata.queue.name);
    let ago = clutchboard_core::time::parse_ms(&m.metadata.started_at).map(i18n::time_ago).unwrap_or_default();
    txt(format!("{queue} · {ago}")).px(11.0).line(15.0).muted().truncate().paint_max(ui, pos2(left, rect.bottom() - 5.0), Align2::LEFT_BOTTOM, width);
}

fn failure(error: &ApiError) -> String {
    match error {
        ApiError::NoKey => t("errors.noKey").to_owned(),
        ApiError::NotFound { .. } => t("chat.noValorant").to_owned(),
        ApiError::RateLimited { retry_after } => t_args("errors.rateLimited", &[("n", retry_after)]),
        ApiError::Http { message, .. } | ApiError::Network { message } => message.clone(),
    }
}

/// Henrik is asked once per window (a right click); no polling.
pub fn career(ui: &mut Ui, cx: &mut Cx, id: &str) {
    let puuid = id.strip_prefix("career-").unwrap_or_default();
    let account = local_data::account(cx, puuid);
    let region = account.data.as_ref().map(|a| a.region.clone());
    let mmr = region.as_ref().map(|r| local_data::mmr(cx, r, puuid));
    let matches = region.as_ref().map(|r| local_data::career_matches(cx, r, puuid));
    let error = account.error.clone().or_else(|| mmr.as_ref().and_then(|q| q.error.clone())).or_else(|| matches.as_ref().and_then(|q| q.error.clone()));
    if let Some(error) = error {
        super::note(ui, &failure(&error));
        return;
    }
    let (Some(account), Some(mmr)) = (account.data, mmr.and_then(|q| q.data)) else {
        super::note(ui, t("match.loading"));
        return;
    };

    ui.spacing_mut().item_spacing.y = 12.0;
    Frame::new().fill(alpha(Color32::WHITE, 0.05)).corner_radius(RADIUS).inner_margin(Margin::same(10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let current = &mmr.current;
            rank::rank_icon(ui, current.tier.id, 40.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(rank::tier_name(cx, current.tier.id, &current.tier.name));
                let level = t_args("profile.level", &[("n", &account.account_level)]);
                let line = if current.tier.id >= 3 { format!("{} {} · {level}", current.rr, t("profile.rrUnit")) } else { level };
                ui.add(txt(line).xs().muted());
            });
            if let Some(peak) = mmr.peak.as_ref().filter(|p| p.tier.id >= 3) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(heading(t("profile.peak")).px(11.0).line(16.0).uppercase().muted());
                        ui.add(rank::tier_name(cx, peak.tier.id, &peak.tier.name).sm());
                    });
                });
            }
        });
    });
    match matches.and_then(|q| q.data) {
        None => super::note(ui, t("match.loading")),
        Some(list) if list.is_empty() => super::note(ui, t("chat.noMatches")),
        Some(list) => {
            ui.spacing_mut().item_spacing.y = 6.0;
            for m in list.iter() {
                match_row(ui, m, puuid);
            }
        }
    }
}

/// A live match player's full loadout, read once per window.
pub fn inventory(ui: &mut Ui, cx: &mut Cx, id: &str, title: &str) {
    let puuid = id.strip_prefix("inventory-").unwrap_or_default();
    let query = local_data::live(cx, None, false);
    if query.is_pending() {
        super::note(ui, t("match.loading"));
        return;
    }
    let game = query.data.as_ref().and_then(|d| d.as_ref().as_ref());
    let loadouts = game.map(local_data::loadouts).unwrap_or_default();
    let Some(worn) = loadouts.get(puuid) else {
        super::note(ui, t("local.noMatch"));
        return;
    };
    let Some(skins) = local_data::skins(cx).data else {
        super::note(ui, t("match.loading"));
        return;
    };
    let identity = game.and_then(|g| g.players().iter().find(|p| p.subject == puuid)).map(|p| p.identity.clone()).unwrap_or_default();
    loadout::loadout_view(ui, &identity, &worn.guns, &worn.expressions, &skins, |ui| {
        ui.add(txt(title).xl2().medium());
    });
}
