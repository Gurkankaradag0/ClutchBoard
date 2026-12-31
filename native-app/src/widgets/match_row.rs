//! One match in a list. The row's numbers are computed once per data change
//! (`RowData`), the row only paints them.

use crate::i18n::{self, t, t_args};
use crate::images::img;
use crate::text::{Txt, heading, rich, txt};
use crate::theme::*;
use crate::widgets::paint::{To, fade};
use crate::widgets::{Side, rank, tooltip};
use clutchboard_core::assets::img as urls;
use clutchboard_core::models::Match;
use clutchboard_core::stats::{self, Mvps, Outcome, Relation};
use clutchboard_core::time::parse_ms;
use egui::{Align2, Color32, CursorIcon, Rect, Response, Sense, Ui, Vec2, pos2};

pub const ROW: f32 = 68.0;
/// With the line under the map name (player-with).
pub const ROW_EXTRA: f32 = 80.5;
/// `gap-1.5`.
pub const GAP: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Mvp,
    TeamMvp,
}

#[derive(Debug, Clone)]
pub struct RowData {
    pub id: String,
    pub region: String,
    pub map: String,
    pub agent_id: String,
    pub agent: String,
    pub queue_id: String,
    pub queue_name: String,
    pub started: i64,
    pub outcome: Outcome,
    pub us: i64,
    pub them: i64,
    pub placement: Option<usize>,
    pub tier: i64,
    pub kills: i64,
    pub deaths: i64,
    pub assists: i64,
    pub hs: f64,
    pub adr: f64,
    /// `None` before 13.06; `Some(None)` when this player has no score.
    pub perf: Option<Option<f64>>,
    pub acs: f64,
    pub badge: Option<Badge>,
}

impl RowData {
    /// `None` when the player is not in the match.
    pub fn new(m: &Match, puuid: &str) -> Option<RowData> {
        let me = stats::find_player(m, puuid)?;
        let line = stats::match_lines(m).into_iter().find(|l| l.player.puuid == puuid);
        let Mvps { match_mvp, team } = stats::mvps(m);
        let res = stats::match_result(m, puuid);
        let s = &me.stats;
        let badge = if match_mvp.as_deref() == Some(puuid) {
            Some(Badge::Mvp)
        } else if team.contains(puuid) {
            Some(Badge::TeamMvp)
        } else {
            None
        };
        Some(RowData {
            id: m.metadata.match_id.clone(),
            region: m.metadata.region.clone(),
            map: m.metadata.map.name.clone(),
            agent_id: me.agent.id.clone(),
            agent: me.agent.name.clone(),
            queue_id: m.metadata.queue.id.clone(),
            queue_name: m.metadata.queue.name.clone(),
            started: parse_ms(&m.metadata.started_at).unwrap_or(0),
            outcome: res.outcome,
            us: res.us,
            them: res.them,
            placement: res.placement,
            tier: me.tier.id,
            kills: s.kills,
            deaths: s.deaths,
            assists: s.assists,
            hs: stats::pct(s.headshots as f64, (s.headshots + s.bodyshots + s.legshots) as f64),
            adr: line.as_ref().map_or(0.0, |l| l.adr),
            perf: me.performance.as_ref().map(|p| p.score),
            acs: line.as_ref().map_or(0.0, |l| l.acs),
            badge,
        })
    }
}

/// The line under the map name on the player-with page.
#[derive(Debug, Clone)]
pub struct Extra {
    pub relation: Relation,
    /// The other player's (agent id, tooltip).
    pub them: Option<(String, String)>,
}

fn relation_tone(r: Relation) -> (Color32, Color32) {
    match r {
        Relation::Together => (GOLD, alpha(GOLD, 0.15)),
        Relation::Team => (WIN, alpha(WIN, 0.12)),
        Relation::Enemy => (LOSS, alpha(LOSS, 0.12)),
    }
}

fn outcome_color(o: Outcome) -> Color32 {
    match o {
        Outcome::Win => WIN,
        Outcome::Loss => LOSS,
        Outcome::Draw => DRAW,
    }
}

/// Value over its caption (`text-base` display over 11px upper case).
fn stat(ui: &Ui, x: f32, top: f32, align: Align2, value: Txt, caption: &str) -> f32 {
    let a = value.paint(ui, pos2(x, top), align);
    let b = txt(caption).px(11.0).muted().uppercase().paint(ui, pos2(x, top + 24.0), align);
    a.width().max(b.width())
}

/// Paints one row in `rect` and returns its click response.
pub fn match_row(ui: &Ui, rect: Rect, row: &RowData, rr: Option<i64>, extra: Option<&Extra>) -> Response {
    let id = ui.scope_id().with(("match", row.id.as_str()));
    let response = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &row.map));
    let color = outcome_color(row.outcome);
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS, if response.hovered() { over(CARD, alpha(ACCENT, 0.7)) } else { CARD });
    fade(ui, Rect::from_min_size(rect.min, Vec2::new(rect.width() / 3.0, rect.height())), To::Right, color, 0.12);
    // The 4px stripe follows the row's rounded corners.
    painter.with_clip_rect(Rect::from_min_size(rect.min, Vec2::new(4.0, rect.height())).intersect(ui.clip_rect())).rect_filled(rect, RADIUS, color);

    let mid = rect.center().y;
    let left = rect.left() + 20.0;
    let avatar = Rect::from_min_size(pos2(left, mid - 24.0), Vec2::splat(48.0));
    painter.rect_filled(avatar, RADIUS_SM, alpha(BACKGROUND, 0.6));
    img(urls::agent(&row.agent_id)).rounding(RADIUS_SM as u8).bare().paint_at(ui, avatar);
    tooltip(ui, &ui.interact(avatar, id.with("agent"), Sense::hover()), &row.agent, Side::Top);

    // Map, queue and time, the extra line.
    let x = avatar.right() + 16.0;
    let block = if extra.is_some() { 60.5 } else { 40.0 };
    let top = mid - block / 2.0;
    heading(row.map.as_str()).base().semibold().tracking(0.0).truncate().paint_max(ui, pos2(x, top), Align2::LEFT_TOP, 128.0);
    let queue = format!("{} · {}", i18n::queue_label(&row.queue_id, &row.queue_name), i18n::clock(row.started));
    txt(queue).xs().muted().truncate().paint_max(ui, pos2(x, top + 24.0), Align2::LEFT_TOP, 128.0);
    if let Some(extra) = extra {
        let (ink, fill) = relation_tone(extra.relation);
        let label = txt(t(extra.relation.key())).px(11.0).semibold().uppercase().color(ink);
        let line = Rect::from_min_size(pos2(x, top + 44.0), Vec2::new(label.width(ui) + 8.0, 16.5));
        painter.rect_filled(line, RADIUS_SM, fill);
        label.paint(ui, line.center(), Align2::CENTER_CENTER);
        if let Some((agent, tip)) = &extra.them {
            let icon = Rect::from_min_size(pos2(line.right() + 6.0, line.center().y - 8.0), Vec2::splat(16.0));
            img(urls::agent(agent)).rounding(RADIUS_SM as u8).bare().paint_at(ui, icon);
            tooltip(ui, &ui.interact(icon, id.with("them"), Sense::hover()), tip, Side::Top);
        }
    }

    // Score.
    let x = x + 128.0 + 16.0;
    let score = match row.placement {
        Some(p) => format!("#{p}"),
        None => format!("{} : {}", row.us, row.them),
    };
    heading(score).xl().tracking(0.0).color(color).paint(ui, pos2(x, mid - 22.25), Align2::LEFT_TOP);
    txt(t(row.outcome.key())).px(11.0).muted().uppercase().paint(ui, pos2(x, mid + 5.75), Align2::LEFT_TOP);

    let mut x = x + 80.0 + 16.0;
    if row.tier > 0 {
        rank::paint_rank_icon(ui, row.tier, Rect::from_min_size(pos2(x, mid - 20.0), Vec2::splat(40.0)));
        x += 40.0 + 16.0;
    }

    // K / D / A.
    let number = |n: i64| txt(n.to_string()).base().display().semibold();
    let slash = || txt(" / ").base().display().semibold().muted();
    let kda = painter.layout_job(rich(&[number(row.kills), slash(), number(row.deaths), slash(), number(row.assists)], f32::INFINITY));
    let top = mid - 20.25;
    painter.galley(pos2(x, top), kda, FOREGROUND);
    txt("K / D / A").px(11.0).muted().uppercase().paint(ui, pos2(x, top + 24.0), Align2::LEFT_TOP);

    // The right side: cells (container queries: 672px and 896px) and the badge column.
    let right = rect.right() - 16.0;
    let value = |s: String| txt(s).base().display().semibold();
    let mut x = right - 96.0 - 20.0;
    let mut cell = |label: &str, text: Txt| {
        let width = stat(ui, x, top, Align2::RIGHT_TOP, text, label);
        x -= width.max(56.0) + 20.0;
    };
    let width = rect.width();
    if width >= 672.0 {
        match row.perf {
            Some(perf) => cell(t("stats.perf"), value(stats::fmt(perf.unwrap_or(f64::NAN), 0))),
            None => cell(t("stats.acs"), value(stats::fmt(row.acs, 0))),
        }
        if width >= 896.0 {
            cell(t("stats.adr"), value(stats::fmt(row.adr, 0)));
            cell(t("stats.hs"), value(format!("{}%", stats::fmt(row.hs, 0))));
        }
        let kd = value(stats::fmt(stats::kd(row.kills, row.deaths), 1)).color(if row.kills >= row.deaths { WIN } else { LOSS });
        cell(t("stats.kd"), kd);
    }

    let badge = match (row.placement, row.badge) {
        (Some(n), badge) => Some((t_args("match.placement", &[("n", &n)]), badge == Some(Badge::Mvp))),
        (None, Some(Badge::Mvp)) => Some((t("match.mvp").to_owned(), true)),
        (None, Some(Badge::TeamMvp)) => Some((t("match.teamMvp").to_owned(), false)),
        (None, None) => None,
    };
    let rr_text = rr.map(|n| {
        let color = if n > 0 {
            WIN
        } else if n < 0 {
            LOSS
        } else {
            MUTED_FOREGROUND
        };
        txt(format!("{} {}", stats::signed(n), t("profile.rrUnit"))).display().semibold().color(color)
    });
    // A 24px badge line and `mt-1` + 20px of rating change, centred as a block.
    let height = badge.as_ref().map_or(0.0, |_| 24.0) + rr_text.as_ref().map_or(0.0, |_| 24.0);
    let mut y = mid - height / 2.0;
    if let Some((text, gold)) = badge {
        let label = txt(text).xs().display().bold().tracking(0.05).uppercase().color(if gold { GOLD } else { SECONDARY_FOREGROUND });
        let pill = Rect::from_min_size(pos2(right - label.width(ui) - 12.0, y + 2.0), Vec2::new(label.width(ui) + 12.0, 20.0));
        painter.rect_filled(pill, RADIUS_SM, if gold { alpha(GOLD, 0.15) } else { SECONDARY });
        label.paint(ui, pill.center(), Align2::CENTER_CENTER);
        y += 24.0;
    }
    if let Some(rr) = rr_text {
        rr.paint(ui, pos2(right, y + 4.0), Align2::RIGHT_TOP);
    }

    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_of_a_missing_player_is_none() {
        assert!(RowData::new(&Match::default(), "nobody").is_none());
    }
}
