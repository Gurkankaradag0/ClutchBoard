//! The match page: the banner, the scoreboard and the rounds with their kill feed.

use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::images::img;
use crate::query::Options;
use crate::router::Route;
use crate::scroll::Tracked;
use crate::text::{Txt, heading, txt};
use crate::theme::*;
use crate::widgets::paint::{To, gradient};
use crate::widgets::sync_note::quota_note;
use crate::widgets::{self, Side, card, paint_rank_icon, segmented, skeleton, tooltip};
use clutchboard_core::assets::img as urls;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::models::Match;
use clutchboard_core::stats::{self, Party};
use clutchboard_core::stores::Stores;
use clutchboard_core::time::parse_ms;
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2};
use std::sync::Arc;
use std::time::Duration;

const HEADER: f32 = 152.0;
const HEAD_ROW: f32 = 32.0;
const ROW: f32 = 45.0;
const MIN_WIDTH: f32 = 960.0;
const COLS: [&str; 12] =
    ["stats.acs", "stats.kills_short", "stats.deaths_short", "stats.assists_short", "stats.plusMinus", "stats.kd", "stats.adr", "stats.hs", "stats.kast", "stats.fk", "stats.fd", "stats.mk"];

/// One scoreboard row.
struct Line {
    puuid: String,
    name: String,
    tag: String,
    team: String,
    agent_id: String,
    agent: String,
    tier: i64,
    party: Option<Party>,
    perf: Option<f64>,
    grade: Option<String>,
    rank: f64,
    plus_minus: i64,
    /// The texts of `COLS`.
    cells: [String; 12],
}

struct Team {
    id: String,
    won: bool,
    rounds: i64,
}

/// Everything the page shows, computed once per match.
struct Board {
    /// (match, names revision) it was built from.
    of: (usize, u64),
    /// Highlighted player's team first, otherwise the winners.
    teams: Vec<Team>,
    /// Performance Score order, ACS before 13.06.
    lines: Vec<Line>,
    has_perf: bool,
    mvp: Option<String>,
    team_mvps: Vec<String>,
    /// Party colours used.
    colors: Vec<usize>,
    my_team: String,
}

impl Board {
    fn new(m: &Arc<Match>, highlight: Option<&str>, stores: &Stores) -> Board {
        let mut lines = stats::match_lines(m);
        stats::sort_lines(&mut lines);
        let has_perf = m.players.iter().any(|p| p.performance.is_some());
        let mvps = stats::mvps(m);
        let parties = stats::party_groups(m);
        let lines: Vec<Line> = lines
            .into_iter()
            .map(|l| {
                let p = l.player;
                let s = &p.stats;
                // The match keeps the name of its day; players are shown under today's.
                let (name, tag) = stores.current_name(&p.puuid).unwrap_or_else(|| (p.name.clone(), p.tag.clone()));
                Line {
                    puuid: p.puuid.clone(),
                    name,
                    tag,
                    team: p.team_id.clone(),
                    agent_id: p.agent.id.clone(),
                    agent: p.agent.name.clone(),
                    tier: p.tier.id,
                    party: parties.get(&p.puuid).copied(),
                    perf: l.perf,
                    grade: l.grade.filter(|g| !g.is_empty()).map(str::to_owned),
                    rank: stats::rank_value(p),
                    plus_minus: l.plus_minus,
                    cells: [
                        stats::fmt(l.acs, 0),
                        s.kills.to_string(),
                        s.deaths.to_string(),
                        s.assists.to_string(),
                        stats::signed(l.plus_minus),
                        stats::fmt(stats::kd(s.kills, s.deaths), 2),
                        stats::fmt(l.adr, 0),
                        format!("{}%", stats::fmt(l.hs, 0)),
                        format!("{}%", stats::fmt(l.kast, 0)),
                        l.fk.to_string(),
                        l.fd.to_string(),
                        l.multi_kills.to_string(),
                    ],
                }
            })
            .collect();
        let me = m.players.iter().find(|p| Some(p.puuid.as_str()) == highlight).map(|p| p.team_id.clone());
        let mut teams: Vec<Team> = m.teams.iter().map(|t| Team { id: t.team_id.clone(), won: t.won, rounds: t.rounds.won }).collect();
        teams.sort_by_key(|t| (Some(&t.id) != me.as_ref(), !t.won));
        // Deathmatch: one table for everyone, no score in the header.
        if stats::is_free_for_all(m) {
            teams.clear();
        }
        let mut colors: Vec<usize> = Vec::new();
        for l in &lines {
            if let Some(p) = l.party
                && !colors.contains(&p.color)
            {
                colors.push(p.color);
            }
        }
        colors.sort_unstable();
        let my_team = me.or_else(|| teams.first().map(|t| t.id.clone())).unwrap_or_else(|| "Blue".to_owned());
        let team_mvps = if stats::is_free_for_all(m) { Default::default() } else { mvps.team.into_iter().collect() };
        Board { of: (Arc::as_ptr(m) as usize, stores.names_rev()), teams, lines, has_perf, mvp: mvps.match_mvp, team_mvps, colors, my_team }
    }
}

#[derive(Default)]
pub struct MatchPage {
    data: Option<Arc<Match>>,
    board: Option<Board>,
    /// 0 = scoreboard, 1 = rounds.
    tab: usize,
    round: i64,
}

impl MatchPage {
    /// Forgets the match; it is read again when shown.
    pub fn release(&mut self) {
        self.data = None;
        self.board = None;
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Route::Match { region, id } = cx.route.clone() else { return };
        // Lists hold light matches: the full one is read from the archive file.
        if self.data.is_none() {
            let key = format!("match/{id}");
            let core = cx.services.core.clone();
            let query = cx.q.get::<Arc<Match>, ApiError, _, _>(&key, Options::stale(Duration::from_secs(u64::from(u32::MAX))), move || async move { core.match_detail(&region, &id).await });
            cx.q.keep_only("match/", &key);
            match (&query.data, &query.error) {
                (Some(m), _) => self.data = Some(Arc::clone(m)),
                (None, Some(error)) => {
                    widgets::page(ui, 4000.0, 32.0, 32.0, 32.0, |ui| {
                        if cx.error(ui, Some(error), Some(t("errors.matchNotFound")), true) {
                            cx.q.invalidate(&key);
                        }
                    });
                    return;
                }
                (None, None) => {
                    widgets::page(ui, 4000.0, 32.0, 32.0, 32.0, |ui| {
                        skeleton(ui, Vec2::new(ui.available_width(), 384.0));
                    });
                    quota_note(ui, cx);
                    return;
                }
            }
        }
        let Some(m) = self.data.clone() else { return };
        let highlight = cx.nav.current().state.clone();
        let stores = &cx.services.core.stores;
        if self.board.as_ref().is_none_or(|b| b.of != (Arc::as_ptr(&m) as usize, stores.names_rev())) {
            self.board = Some(Board::new(&m, highlight.as_deref(), stores));
        }
        let Some(board) = self.board.as_ref() else { return };

        ui.spacing_mut().item_spacing = Vec2::ZERO;
        banner(ui, cx, &m, board);
        widgets::page(ui, 1280.0, 32.0, 24.0, 24.0, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let mut labels = vec![t("match.scoreboard")];
            if !m.rounds.is_empty() {
                labels.push(t("match.rounds"));
            }
            segmented(ui, &mut self.tab, &labels);
            ui.add_space(24.0);
            if self.tab == 0 {
                scoreboard(ui, cx, &m, board, highlight.as_deref());
            } else {
                rounds(ui, &m, board, &mut self.round);
            }
        });
    }
}

fn banner(ui: &mut Ui, cx: &mut Cx, m: &Match, board: &Board) {
    let width = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(Vec2::new(width, HEADER + 1.0), Sense::hover());
    let rect = Rect::from_min_size(outer.min, Vec2::new(width, HEADER));
    img(urls::map_splash(&m.metadata.map.id)).size(rect.size()).opacity(0.25).bare().paint_at(ui, rect);
    gradient(ui, rect, To::Top, &[(0.0, BACKGROUND), (0.5, alpha(BACKGROUND, 0.7)), (1.0, alpha(BACKGROUND, 0.3))]);
    ui.painter().rect_filled(Rect::from_min_max(rect.left_bottom(), outer.max), 0.0, BORDER);

    // Back.
    let label = txt(t("match.back")).medium();
    let back = Rect::from_min_size(rect.min + Vec2::new(24.0, 16.0), Vec2::new(label.width(ui) + 42.0, 32.0));
    let response = ui.interact(back, ui.scope_id().with("back"), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("match.back")));
    if response.hovered() {
        ui.painter().rect_filled(back, RADIUS, alpha(ACCENT, 0.5));
    }
    Icon::ArrowLeft.paint(ui, pos2(back.left() + 18.0, back.center().y), 16.0, FOREGROUND);
    label.paint(ui, pos2(back.left() + 32.0, back.center().y), Align2::LEFT_CENTER);
    if response.clicked() {
        cx.nav.back();
        cx.ctx.request_repaint();
    }

    let bottom = rect.bottom() - 24.0;
    let mut right = rect.right() - 32.0;
    if let [first, second, ..] = board.teams.as_slice() {
        let score = |ui: &Ui, text: String, color: Color32, right: f32| heading(text).px(48.0).line(48.0).tracking(0.0).color(color).paint(ui, pos2(right, bottom), Align2::RIGHT_BOTTOM).left();
        let tone = |won: bool| if won { WIN } else { LOSS };
        let x = score(ui, second.rounds.to_string(), tone(second.won), right);
        let x = score(ui, ":".to_owned(), MUTED_FOREGROUND, x - 12.0);
        right = score(ui, first.rounds.to_string(), tone(first.won), x - 12.0) - 24.0;
    }
    let x = rect.left() + 32.0;
    let meta = [
        i18n::queue_label(&m.metadata.queue.id, &m.metadata.queue.name),
        i18n::full_date(parse_ms(&m.metadata.started_at).unwrap_or(0)),
        t_args("match.duration", &[("m", &((m.metadata.game_length_in_ms as f64 / 60000.0).round() as i64))]),
        m.metadata.cluster.clone(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    txt(meta).muted().truncate().paint_max(ui, pos2(x, bottom), Align2::LEFT_BOTTOM, right - x);
    heading(m.metadata.map.name.as_str()).xl4().uppercase().truncate().paint_max(ui, pos2(x, bottom - 24.0), Align2::LEFT_BOTTOM, right - x);
}

fn scoreboard(ui: &mut Ui, cx: &mut Cx, m: &Match, board: &Board, highlight: Option<&str>) {
    let mut go = None;
    if board.teams.len() >= 2 {
        for (i, team) in board.teams.iter().enumerate() {
            if i > 0 {
                ui.add_space(20.0);
            }
            let lines: Vec<&Line> = board.lines.iter().filter(|l| l.team == team.id).collect();
            let title = t(if i == 0 { "match.teamA" } else { "match.teamB" });
            team_table(ui, board, &team.id, title, Some(team), &lines, highlight, &mut go);
        }
    } else {
        // Deathmatch: one table, by score.
        let mut lines: Vec<&Line> = board.lines.iter().collect();
        lines.sort_by(|a, b| b.rank.total_cmp(&a.rank));
        let title = i18n::queue_label(&m.metadata.queue.id, &m.metadata.queue.name);
        team_table(ui, board, "all", &title, None, &lines, highlight, &mut go);
    }
    if !board.colors.is_empty() {
        ui.add_space(20.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 16.0), Sense::hover());
        let mut x = rect.left();
        for color in &board.colors {
            ui.painter().rect_filled(Rect::from_min_size(pos2(x, rect.center().y - 6.0), Vec2::new(4.0, 12.0)), 2.0, PARTY[color % PARTY.len()]);
            x += 6.0;
        }
        txt(t("match.partyHint")).xs().muted().paint(ui, pos2(x + 6.0, rect.center().y), Align2::LEFT_CENTER);
    }
    if let Some((puuid, name, tag)) = go {
        cx.navigate(Route::player(puuid, name, tag));
    }
}

#[allow(clippy::too_many_arguments)]
fn team_table(ui: &mut Ui, board: &Board, key: &str, title: &str, team: Option<&Team>, lines: &[&Line], highlight: Option<&str>, go: &mut Option<(String, String, String)>) {
    card::frame(0).show(ui, |ui| {
        let width = ui.available_width();
        ui.set_width(width);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::hover());
        let tone = team.map(|t| if t.won { WIN } else { LOSS });
        if let Some(tone) = tone {
            let corners = egui::CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 };
            ui.painter().rect_filled(head, corners, alpha(tone, 0.1));
        }
        heading(title).bold().uppercase().color(tone.unwrap_or(FOREGROUND)).paint(ui, head.left_center() + Vec2::new(16.0, 0.0), Align2::LEFT_CENTER);
        if let Some(team) = team {
            heading(team.rounds.to_string()).xl().tracking(0.0).paint(ui, head.right_center() - Vec2::new(16.0, 0.0), Align2::RIGHT_CENTER);
        }
        let (line, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, BORDER);
        if width < MIN_WIDTH {
            egui::ScrollArea::horizontal().id_salt(("team", key)).show(ui, |ui| rows(ui, board, lines, highlight, MIN_WIDTH, go)).tracked(ui);
        } else {
            rows(ui, board, lines, highlight, width, go);
        }
    });
}

/// A small upper case tag after a player's name.
fn pill(ui: &Ui, x: f32, mid: f32, text: &Txt, fill: Color32) -> f32 {
    let rect = Rect::from_min_size(pos2(x, mid - 7.5), Vec2::new(text.width(ui) + 8.0, 15.0));
    ui.painter().rect_filled(rect, RADIUS_SM, fill);
    text.paint(ui, rect.center(), Align2::CENTER_CENTER);
    rect.right()
}

fn rows(ui: &mut Ui, board: &Board, lines: &[&Line], highlight: Option<&str>, width: f32, go: &mut Option<(String, String, String)>) {
    // Rank and Performance are 64px, the numbers 56px (the last one 64px), the player the rest.
    let perf = board.has_perf;
    let mut widths = vec![0.0, 64.0];
    if perf {
        widths.push(64.0);
    }
    widths.extend(COLS.iter().map(|c| if *c == "stats.mk" { 64.0 } else { 56.0 }));
    widths[0] = width - widths.iter().sum::<f32>();
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, HEAD_ROW + ROW * lines.len() as f32), Sense::hover());
    let edges: Vec<f32> = widths
        .iter()
        .scan(area.left(), |x, w| {
            *x += w;
            Some(*x)
        })
        .collect();
    let right = |i: usize| edges[i] - if i == widths.len() - 1 { 16.0 } else { 8.0 };
    let first = usize::from(perf) + 2;

    let head = |text: &str| txt(text).xs().medium().muted().uppercase();
    let y = area.top() + HEAD_ROW / 2.0;
    head(t("stats.player")).paint(ui, pos2(area.left() + 16.0, y), Align2::LEFT_CENTER);
    head(t("stats.rank")).paint(ui, pos2(edges[1] - widths[1] / 2.0, y), Align2::CENTER_CENTER);
    if perf {
        let r = head(t("stats.perf")).paint(ui, pos2(right(2), y), Align2::RIGHT_CENTER);
        tooltip(ui, &ui.interact(r, ui.scope_id().with("perf-hint"), Sense::hover()), t("stats.perfHint"), Side::Top);
    }
    for (i, key) in COLS.iter().enumerate() {
        head(t(key)).paint(ui, pos2(right(first + i), y), Align2::RIGHT_CENTER);
    }

    for (n, l) in lines.iter().enumerate() {
        let top = area.top() + HEAD_ROW + ROW * n as f32;
        let row = Rect::from_min_size(pos2(area.left(), top), Vec2::new(width, ROW));
        if Some(l.puuid.as_str()) == highlight {
            ui.painter().rect_filled(row, 0.0, ACCENT);
        }
        ui.painter().rect_filled(Rect::from_min_size(row.min, Vec2::new(width, 1.0)), 0.0, alpha(BORDER, 0.6));
        let mid = top + 1.0 + (ROW - 1.0) / 2.0;
        let id = ui.scope_id().with(("line", l.puuid.as_str()));
        if let Some(party) = l.party {
            let stripe = Rect::from_min_size(pos2(area.left(), top + 1.0), Vec2::new(4.0, ROW - 1.0));
            ui.painter().rect_filled(stripe, 0.0, PARTY[party.color % PARTY.len()]);
            let cell = Rect::from_min_size(row.min, Vec2::new(widths[0], ROW));
            tooltip(ui, &ui.interact(cell, id.with("party"), Sense::hover()), &t_args("match.party", &[("n", &party.size)]), Side::Top);
        }

        let agent = Rect::from_min_size(pos2(area.left() + 16.0, mid - 16.0), Vec2::splat(32.0));
        img(urls::agent(&l.agent_id)).rounding(RADIUS_SM as u8).paint_at(ui, agent);
        tooltip(ui, &ui.interact(agent, id.with("agent"), Sense::hover()), &l.agent, Side::Top);

        let mut pills: Vec<(Txt, Color32)> = Vec::new();
        let small = |text: &str, color: Color32| txt(text).px(10.0).semibold().uppercase().color(color);
        if board.mvp.as_deref() == Some(l.puuid.as_str()) {
            pills.push((small(t("match.mvp"), GOLD), alpha(GOLD, 0.15)));
        } else if board.team_mvps.contains(&l.puuid) {
            pills.push((small(t("match.teamMvp"), FOREGROUND), SECONDARY));
        }
        let grade_name = l.grade.as_ref().map(|g| {
            let key = format!("grades.{g}");
            if i18n::has(&key) { i18n::t(&key).to_owned() } else { g.clone() }
        });
        if let (Some(grade), Some(name)) = (&l.grade, &grade_name) {
            // Red means loss here, so grades use other colours.
            let tone = match grade.as_str() {
                "masterful" => Some((GOLD, 0.15)),
                "distinction" => Some((PARTY[1], 0.15)),
                "merit" => Some((WIN, 0.12)),
                _ => None,
            };
            if let Some((color, opacity)) = tone {
                pills.push((small(name, color), alpha(color, opacity)));
            }
        }
        let x = agent.right() + 10.0;
        let taken: f32 = pills.iter().map(|(p, _)| p.width(ui) + 18.0).sum();
        let max = area.left() + widths[0] - 16.0 - taken - x;
        let job = crate::text::rich(&[txt(l.name.as_str()).medium(), txt(format!(" #{}", l.tag)).muted()], max.max(20.0));
        let galley = ui.painter().layout_job(job);
        let name = Rect::from_min_size(pos2(x, mid - galley.size().y / 2.0), galley.size());
        let response = ui.interact(name, id.with("name"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.painter().galley(name.min, galley, FOREGROUND);
        if response.hovered() {
            ui.painter().hline(name.x_range(), name.center().y + 7.0, Stroke::new(1.0, FOREGROUND));
            tooltip(ui, &response, &format!("{}#{}", l.name, l.tag), Side::Top);
        }
        if response.clicked() {
            *go = Some((l.puuid.clone(), l.name.clone(), l.tag.clone()));
        }
        let mut x = name.right() + 10.0;
        for (text, fill) in &pills {
            x = pill(ui, x, mid, text, *fill) + 10.0;
        }

        paint_rank_icon(ui, l.tier, Rect::from_center_size(pos2(edges[1] - widths[1] / 2.0, mid), Vec2::splat(24.0)));
        if perf {
            let value = l.perf.map_or_else(|| "\u{2014}".to_owned(), |p| stats::fmt(p, 0));
            let r = txt(value).semibold().paint(ui, pos2(right(2), mid), Align2::RIGHT_CENTER);
            if let Some(name) = &grade_name {
                tooltip(ui, &ui.interact(r, id.with("grade"), Sense::hover()), name, Side::Top);
            }
        }
        for (i, value) in l.cells.iter().enumerate() {
            let mut text = txt(value.as_str());
            if i == 0 && !perf {
                text = text.semibold();
            }
            if i == 4 && l.plus_minus != 0 {
                text = text.color(if l.plus_minus > 0 { WIN } else { LOSS });
            }
            text.paint(ui, pos2(right(first + i), mid), Align2::RIGHT_CENTER);
        }
    }
}

/// `rounds[].result`: Elimination | Detonate | Defuse | Surrendered.
fn result_icon(result: &str) -> Icon {
    match result {
        "Detonate" => Icon::Bomb,
        "Defuse" => Icon::ShieldCheck,
        "Surrendered" => Icon::Flag,
        _ => Icon::Skull,
    }
}

fn result_name(result: &str) -> String {
    let key = format!("match.results.{result}");
    if i18n::has(&key) { i18n::t(&key).to_owned() } else { result.to_owned() }
}

fn rounds(ui: &mut Ui, m: &Match, board: &Board, selected: &mut i64) {
    if m.rounds.is_empty() {
        ui.add(txt(t("match.noKills")).muted());
        return;
    }
    let width = ui.available_width();
    let per_row = (((width + 4.0) / 40.0).floor() as usize).max(1);
    let lines = m.rounds.len().div_ceil(per_row);
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, lines as f32 * 48.0 + (lines - 1) as f32 * 4.0), Sense::hover());
    for (i, r) in m.rounds.iter().enumerate() {
        let rect = Rect::from_min_size(area.min + Vec2::new((i % per_row) as f32 * 40.0, (i / per_row) as f32 * 52.0), Vec2::new(36.0, 48.0));
        let tone = if r.winning_team == board.my_team { WIN } else { LOSS };
        let response = ui.interact(rect, ui.scope_id().with(("round", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        let tip = format!("{} · {}", t_args("match.round", &[("n", &(r.id + 1))]), result_name(&r.result));
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *selected == r.id, &tip));
        ui.painter().rect(rect, RADIUS_SM, alpha(tone, 0.1), Stroke::new(1.0, alpha(tone, 0.3)), StrokeKind::Inside);
        if *selected == r.id {
            ui.painter().rect_stroke(rect, RADIUS_SM, Stroke::new(2.0, alpha(FOREGROUND, 0.6)), StrokeKind::Outside);
        }
        result_icon(&r.result).paint(ui, pos2(rect.center().x, rect.top() + 14.0), 14.0, tone);
        txt((r.id + 1).to_string()).px(10.0).muted().paint(ui, pos2(rect.center().x, rect.top() + 33.0), Align2::CENTER_CENTER);
        tooltip(ui, &response, &tip, Side::Top);
        if response.clicked() {
            *selected = r.id;
            ui.ctx().request_repaint();
        }
    }

    let Some(round) = usize::try_from(*selected).ok().and_then(|i| m.rounds.get(i)) else { return };
    let mut kills: Vec<_> = m.kills.iter().filter(|k| k.round == *selected).collect();
    kills.sort_by_key(|k| k.time_in_round_in_ms);
    ui.add_space(16.0);
    card::frame(0).show(ui, |ui| {
        let width = ui.available_width();
        ui.set_width(width);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let (head, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
        let tone = if round.winning_team == board.my_team { WIN } else { LOSS };
        let parts = [heading(format!("{} · ", t_args("match.round", &[("n", &(round.id + 1))]))).semibold().uppercase(), heading(result_name(&round.result)).semibold().uppercase().color(tone)];
        let galley = ui.painter().layout_job(crate::text::rich(&parts, width - 32.0));
        ui.painter().galley(pos2(head.left() + 16.0, head.center().y - galley.size().y / 2.0), galley, FOREGROUND);
        txt(t("match.killFeed")).xs().muted().paint(ui, head.right_center() - Vec2::new(16.0, 0.0), Align2::RIGHT_CENTER);
        let (line, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, BORDER);
        if kills.is_empty() {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::hover());
            txt(t("match.noKills")).muted().paint(ui, rect.left_center() + Vec2::new(16.0, 0.0), Align2::LEFT_CENTER);
            return;
        }
        let agent_of = |puuid: &str| m.players.iter().find(|p| p.puuid == puuid).map_or("", |p| p.agent.id.as_str());
        let name_of = |who: &str, then: &str| board.lines.iter().find(|l| l.puuid == who).map_or_else(|| then.to_owned(), |l| l.name.clone());
        let tone = |team: &str| if team == board.my_team { WIN } else { LOSS };
        for (i, k) in kills.iter().enumerate() {
            if i > 0 {
                let (line, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
                ui.painter().rect_filled(line, 0.0, alpha(BORDER, 0.6));
            }
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
            if !ui.is_rect_visible(row) {
                continue;
            }
            let mid = row.center().y;
            txt(stats::mmss(k.time_in_round_in_ms)).xs().muted().paint(ui, pos2(row.left() + 16.0, mid), Align2::LEFT_CENTER);
            // time (40) | killer | weapon (64) | victim, `gap-3`.
            let side = (width - 32.0 - 40.0 - 64.0 - 36.0) / 2.0;
            let killer_right = row.left() + 16.0 + 40.0 + 12.0 + side;
            let weapon = Rect::from_min_size(pos2(killer_right + 12.0, mid - 10.0), Vec2::new(64.0, 20.0));
            let icon = Rect::from_min_size(pos2(killer_right - 24.0, mid - 12.0), Vec2::splat(24.0));
            img(urls::agent(agent_of(&k.killer.puuid))).rounding(RADIUS_SM as u8).paint_at(ui, icon);
            txt(name_of(&k.killer.puuid, &k.killer.name)).color(tone(&k.killer.team)).truncate().paint_max(ui, pos2(icon.left() - 8.0, mid), Align2::RIGHT_CENTER, side - 32.0);
            match &k.weapon {
                Some(w) if w.kind == "Weapon" && !w.id.is_empty() => {
                    img(urls::weapon_kill(&w.id)).contain().bare().paint_at(ui, weapon);
                    if let Some(name) = &w.name {
                        tooltip(ui, &ui.interact(weapon, ui.scope_id().with(("weapon", i)), Sense::hover()), name, Side::Top);
                    }
                }
                w => {
                    let name = w.as_ref().and_then(|w| w.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                        let key = format!("match.killTypes.{}", w.as_ref().map_or("", |w| w.kind.as_str()));
                        if i18n::has(&key) { i18n::t(&key).to_owned() } else { "\u{2014}".to_owned() }
                    });
                    txt(name).xs().muted().truncate().paint_max(ui, weapon.center(), Align2::CENTER_CENTER, 64.0);
                }
            }
            let icon = Rect::from_min_size(pos2(weapon.right() + 12.0, mid - 12.0), Vec2::splat(24.0));
            img(urls::agent(agent_of(&k.victim.puuid))).rounding(RADIUS_SM as u8).grayscale(true).opacity(0.6).paint_at(ui, icon);
            txt(name_of(&k.victim.puuid, &k.victim.name)).color(tone(&k.victim.team)).truncate().paint_max(ui, pos2(icon.right() + 8.0, mid), Align2::LEFT_CENTER, side - 32.0);
        }
    });
}
