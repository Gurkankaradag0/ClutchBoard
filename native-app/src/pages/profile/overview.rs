//! The Overview tab: rank, RR history, weapons, the season summary, agents, maps and
//! the latest matches.

use super::data::{Archive, Keep, Loaded, Matches, Profile, RrMap, history, open_match, skeleton_rows, stored};
use crate::app::Cx;
use crate::i18n::{self, t, t_args};
use crate::icons::Icon;
use crate::images::img;
use crate::router::{ProfileTab, Route};
use crate::text::{heading, txt};
use crate::theme::*;
use crate::widgets::match_row::{GAP, ROW, match_row};
use crate::widgets::paint::auto_columns;
use crate::widgets::rr_chart::rr_chart;
use crate::widgets::{ErrorAction, Panel, Side, error_state, page, paint_rank_icon, select, skeleton, tier_name, tooltip};
use clutchboard_core::assets::img as urls;
use clutchboard_core::henrik::ApiError;
use clutchboard_core::models::{Mmr, MmrHistoryEntry, StoredMatch};
use clutchboard_core::stats::{self, Agg, AvgPerf, Group};
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui, UiBuilder, Vec2, pos2};
use std::sync::Arc;

/// What the season filter shows.
struct Numbers {
    /// (stored, loaded, season) it was computed from.
    of: (usize, usize, String),
    seasons: Vec<(String, String)>,
    season: String,
    agg: Agg,
    agents: Vec<Group>,
    maps: Vec<Group>,
}

fn numbers(stored: &[StoredMatch], loaded: Option<&Loaded>, chosen: Option<&str>, of: (usize, usize, String)) -> Numbers {
    let seasons = stats::seasons(stored);
    let season = chosen.map(str::to_owned).or_else(|| seasons.first().map(|s| s.0.clone())).unwrap_or_else(|| "all".to_owned());
    let filtered: Vec<&StoredMatch> = stored.iter().filter(|m| season == "all" || m.meta.season.id == season).collect();
    let empty = Default::default();
    let known = loaded.map_or(&empty, |l| &l.known);
    Numbers {
        of,
        agg: stats::aggregate(filtered.iter().copied(), known),
        agents: stats::group_by(filtered.iter().copied(), |m| &m.stats.character, known),
        maps: stats::group_by(filtered.iter().copied(), |m| &m.meta.map, known),
        seasons,
        season,
    }
}

#[derive(Default)]
pub struct OverviewTab {
    archive: Archive,
    rr: RrMap,
    stored: Keep<Vec<StoredMatch>>,
    history: Keep<Vec<MmrHistoryEntry>>,
    /// Chosen in the season select.
    season: Option<String>,
    numbers: Option<Numbers>,
}

impl OverviewTab {
    /// The chosen season stays.
    pub fn release(&mut self) {
        self.archive.release();
        self.rr = Default::default();
        self.stored = Default::default();
        self.history = Default::default();
        self.numbers = None;
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, p: &Profile) {
        let (stored_key, stored) = stored(cx, p);
        let of = format!("{}/{}", p.account.puuid, p.mode);
        let stored_data = self.stored.get(&of, &stored.data);
        let stored_error = stored.error.clone().filter(|_| stored_data.is_none());
        let history = history(cx, p);
        let history_data = self.history.get(&p.account.puuid, &history.data);
        let history_pending = history_data.is_none() && history.error.is_none();
        let rr = self.rr.get(&history_data);
        let matches = self.archive.get(cx, p);

        if let Some(data) = &stored_data {
            let loaded = matches.loaded.as_ref().map_or(0, |l| Arc::as_ptr(l) as usize);
            let key = (Arc::as_ptr(data) as usize, loaded, self.season.clone().unwrap_or_default());
            if self.numbers.as_ref().is_none_or(|n| n.of != key) {
                self.numbers = Some(numbers(data, matches.loaded.as_deref(), self.season.as_deref(), key));
            }
        } else {
            self.numbers = None;
        }

        page(ui, 1216.0, 32.0, 24.0, 24.0, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            // `lg:grid-cols-[20rem_1fr] gap-5`.
            let screen = ui.ctx().content_rect().width();
            let two = screen >= 1024.0;
            let width = ui.available_width();
            let origin = ui.cursor().min;
            let left = if two { 320.0 } else { width };

            let area = Rect::from_min_size(origin, Vec2::new(left, f32::INFINITY));
            let mut a = ui.new_child(UiBuilder::new().max_rect(area).id_salt("left"));
            a.spacing_mut().item_spacing = Vec2::ZERO;
            if p.mmr_loading {
                skeleton(&mut a, Vec2::new(left, 288.0));
                a.add_space(20.0);
            } else if let Some(mmr) = &p.mmr {
                rank_panel(&mut a, cx, mmr);
                a.add_space(20.0);
            }
            Panel::new(t("profile.rrHistory")).show(&mut a, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                if history_pending {
                    skeleton(ui, Vec2::new(ui.available_width(), 112.0));
                } else {
                    rr_chart(ui, cx, history_data.as_deref().map_or(&[][..], Vec::as_slice));
                }
            });
            if let Some(loaded) = matches.loaded.as_ref().filter(|l| !l.weapons.is_empty()) {
                a.add_space(20.0);
                weapons(&mut a, loaded);
            }
            let left_bottom = a.min_rect().bottom();

            let at = if two { pos2(origin.x + 340.0, origin.y) } else { pos2(origin.x, left_bottom + 20.0) };
            let right = if two { width - 340.0 } else { width };
            let mut b = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(at, Vec2::new(right, f32::INFINITY))).id_salt("right"));
            b.spacing_mut().item_spacing = Vec2::ZERO;
            self.summary(&mut b, cx, stored_data.is_none() && stored_error.is_none(), stored_error.as_deref(), &stored_key, matches.loaded.as_deref().and_then(|l| l.perf));
            if let Some(n) = self.numbers.as_ref().filter(|n| !n.agents.is_empty()) {
                b.add_space(20.0);
                agents_and_maps(&mut b, n, screen >= 1280.0);
            }
            b.add_space(20.0);
            recent(&mut b, cx, p, &matches, &rr);
            let bottom = left_bottom.max(b.min_rect().bottom());
            ui.allocate_exact_size(Vec2::new(width, bottom - origin.y), Sense::hover());
        });
    }

    fn summary(&mut self, ui: &mut Ui, cx: &mut Cx, pending: bool, error: Option<&ApiError>, key: &str, perf: Option<AvgPerf>) {
        let numbers = self.numbers.as_ref();
        let mut chosen = None;
        let mut panel = Panel::new(t("profile.summary"));
        if let Some(n) = numbers.filter(|n| !n.seasons.is_empty()) {
            let mut options: Vec<(String, String)> = n.seasons.iter().map(|(id, short)| (id.clone(), stats::act_label(short))).collect();
            options.push(("all".to_owned(), t("profile.allSeasons").to_owned()));
            let chosen = &mut chosen;
            let mut value = n.season.clone();
            panel = panel.aside(move |ui| {
                if select(ui, "season", &mut value, &options, 144.0, 32.0) {
                    *chosen = Some(value);
                }
            });
        }
        panel.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if pending {
                skeleton(ui, Vec2::new(ui.available_width(), 144.0));
            } else if let Some(error) = error {
                match error_state(ui, Some(error), None, true) {
                    Some(ErrorAction::Retry) => cx.q.invalidate(key),
                    Some(ErrorAction::Settings) => cx.navigate(Route::Settings),
                    None => {}
                }
            } else if let Some(n) = numbers.filter(|n| n.agg.games > 0) {
                totals(ui, &n.agg, perf);
            } else {
                ui.add(txt(t("profile.noMatches")).muted());
            }
        });
        if let Some(season) = chosen {
            self.season = Some(season);
            ui.ctx().request_repaint();
        }
    }
}

fn caption(ui: &Ui, text: &str, pos: egui::Pos2, width: f32) {
    txt(text).xs().muted().uppercase().truncate().paint_max(ui, pos, Align2::LEFT_TOP, width);
}

fn rank_panel(ui: &mut Ui, cx: &Cx, mmr: &Mmr) {
    Panel::new(t("stats.rank")).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let width = ui.available_width();
        let column = (width - 16.0) / 2.0;
        // Icon above the name so long names fit.
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 119.0), Sense::hover());
        let block = |ui: &Ui, x: f32, title: &str, tier: i64, fallback: &str, line: Option<String>| {
            caption(ui, title, pos2(x, rect.top()), column);
            paint_rank_icon(ui, tier, Rect::from_min_size(pos2(x, rect.top() + 22.0), Vec2::splat(40.0)));
            tier_name(cx, tier, fallback).truncate().paint_max(ui, pos2(x, rect.top() + 71.0), Align2::LEFT_TOP, column);
            if let Some(line) = line {
                txt(line).muted().paint(ui, pos2(x, rect.top() + 99.0), Align2::LEFT_TOP);
            }
        };
        let cur = &mmr.current;
        let rr = (cur.tier.id >= 3).then(|| t_args("profile.rr", &[("n", &cur.rr)]));
        block(ui, rect.left(), t("profile.current"), cur.tier.id, &cur.tier.name, rr);
        if let Some(peak) = &mmr.peak {
            block(ui, rect.left() + column + 16.0, t("profile.peak"), peak.tier.id, &peak.tier.name, Some(stats::act_label(&peak.season.short)));
        }

        let acts: Vec<_> = mmr.seasonal.iter().filter(|s| s.games > 0).collect();
        if acts.is_empty() {
            return;
        }
        ui.add_space(20.0);
        ui.add(heading(t("profile.acts")).xs().semibold().muted().uppercase());
        ui.add_space(8.0);
        for (i, act) in acts.iter().rev().take(8).enumerate() {
            if i > 0 {
                ui.add_space(4.0);
            }
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
            let mid = row.center().y;
            let x = row.left() + 4.0;
            txt(stats::act_label(&act.season.short)).xs().display().muted().paint(ui, pos2(x, mid), Align2::LEFT_CENTER);
            paint_rank_icon(ui, act.end_tier.id, Rect::from_min_size(pos2(x + 68.0, mid - 10.0), Vec2::splat(20.0)));
            // Season `wins` exclude placement wins, so losses aren't derived from it.
            let games = txt(t_args("profile.actGames", &[("games", &act.games), ("wins", &act.wins)])).xs().muted();
            let hint = games.paint(ui, pos2(row.right() - 4.0, mid), Align2::RIGHT_CENTER);
            let name_x = x + 100.0;
            tier_name(cx, act.end_tier.id, &act.end_tier.name).sm().truncate().paint_max(ui, pos2(name_x, mid), Align2::LEFT_CENTER, hint.left() - 12.0 - name_x);
            tooltip(ui, &ui.interact(hint, ui.scope_id().with(("act", i)), Sense::hover()), t("profile.actWinsHint"), Side::Top);
        }
    });
}

fn weapons(ui: &mut Ui, loaded: &Loaded) {
    let hint = t_args("profile.weaponsHint", &[("n", &loaded.matches.len())]);
    let total: u32 = loaded.weapons.iter().map(|w| w.kills).sum();
    Panel::new(t("profile.weapons")).compact().aside(move |ui| _ = ui.add(txt(hint).xs().muted())).show(ui, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        let width = ui.available_width();
        for (i, weapon) in loaded.weapons.iter().take(6).enumerate() {
            if i > 0 {
                ui.add_space(12.0);
            }
            let (row, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
            img(urls::weapon_kill(&weapon.id)).contain().bare().paint_at(ui, Rect::from_min_size(pos2(row.left(), row.center().y - 12.0), Vec2::new(80.0, 24.0)));
            let x = row.left() + 92.0;
            txt(weapon.name.as_str()).paint(ui, pos2(x, row.top()), Align2::LEFT_TOP);
            txt(weapon.kills.to_string()).paint(ui, pos2(row.right(), row.top()), Align2::RIGHT_TOP);
            let bar = Rect::from_min_max(pos2(x, row.top() + 24.0), pos2(row.right(), row.top() + 28.0));
            ui.painter().rect_filled(bar, 2.0, BACKGROUND);
            let share = weapon.kills as f32 / total.max(1) as f32;
            ui.painter().rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * share, 4.0)), 2.0, PRIMARY);
        }
    });
}

/// `stats.*` of the season.
fn totals(ui: &mut Ui, agg: &Agg, perf: Option<AvgPerf>) {
    let d = stats::derived(agg);
    let wide = ui.ctx().content_rect().width() >= 768.0;
    let width = ui.available_width();
    // stored-matches has no Performance Score; the average comes from the loaded matches.
    let third = match perf {
        Some(perf) => (t_args("stats.perfAvg", &[("n", &perf.n)]), stats::fmt(perf.avg, 0), FOREGROUND),
        None => (t("stats.acs").to_owned(), stats::fmt(d.acs, 0), FOREGROUND),
    };
    let big: [(String, String, Color32); 4] = [
        (t("stats.kd").to_owned(), stats::fmt(d.kd, 2), if d.kd >= 1.0 { WIN } else { LOSS }),
        (t("stats.win").to_owned(), format!("{}%", stats::fmt(d.win, 1)), FOREGROUND),
        third,
        (t("stats.hs").to_owned(), format!("{}%", stats::fmt(d.hs, 1)), FOREGROUND),
    ];
    let columns = if wide { 4 } else { 2 };
    let w = (width - 24.0 * (columns - 1) as f32) / columns as f32;
    let rows = big.len().div_ceil(columns);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * 52.0 + (rows - 1) as f32 * 24.0), Sense::hover());
    for (i, (label, value, color)) in big.into_iter().enumerate() {
        let at = rect.min + Vec2::new((i % columns) as f32 * (w + 24.0), (i / columns) as f32 * 76.0);
        caption(ui, &label, at, w);
        heading(value).xl3().tracking(0.0).color(color).paint(ui, at + Vec2::new(0.0, 16.0), Align2::LEFT_TOP);
    }

    ui.add_space(20.0);
    let last = match perf {
        Some(_) => (t("stats.acs"), stats::fmt(d.acs, 0)),
        None => (t("stats.kills"), i18n::fmt_int(agg.kills as f64)),
    };
    let small: [(&str, String); 6] = [
        (t("profile.matchesCount"), agg.games.to_string()),
        (t("profile.recordShort"), format!("{} / {} / {}", agg.wins, agg.draws, agg.losses)),
        (t("stats.kda"), stats::fmt(d.kda, 2)),
        (t("stats.adr"), stats::fmt(d.adr, 0)),
        (t("stats.kpr"), stats::fmt(d.kpr, 2)),
        last,
    ];
    let columns = if wide { 6 } else { 3 };
    let w = (width - 8.0 * (columns - 1) as f32) / columns as f32;
    let rows = small.len().div_ceil(columns);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, rows as f32 * 60.5 + (rows - 1) as f32 * 8.0), Sense::hover());
    for (i, (label, value)) in small.into_iter().enumerate() {
        let tile = Rect::from_min_size(rect.min + Vec2::new((i % columns) as f32 * (w + 8.0), (i / columns) as f32 * 68.5), Vec2::new(w, 60.5));
        ui.painter().rect_filled(tile, RADIUS_SM, alpha(BACKGROUND, 0.5));
        txt(label).px(11.0).muted().uppercase().truncate().paint_max(ui, tile.min + Vec2::new(12.0, 8.0), Align2::LEFT_TOP, w - 24.0);
        txt(value).lg().display().semibold().truncate().paint_max(ui, tile.min + Vec2::new(12.0, 24.5), Align2::LEFT_TOP, w - 24.0);
    }
}

fn win_tone(win: f64) -> Color32 {
    if win >= 50.0 { WIN } else { LOSS }
}

/// `xl:grid-cols-[1fr_18rem]`, both panels as tall as the taller one.
fn agents_and_maps(ui: &mut Ui, n: &Numbers, side_by_side: bool) {
    let agents = &n.agents[..n.agents.len().min(8)];
    let maps = &n.maps[..n.maps.len().min(8)];
    let agents_height = 24.0 + 41.0 * agents.len() as f32;
    let maps_height = 56.0 * maps.len() as f32 - 8.0;
    let body = if side_by_side { agents_height.max(maps_height) } else { 0.0 };
    let width = ui.available_width();
    let origin = ui.cursor().min;
    let first = if side_by_side { width - 288.0 - 20.0 } else { width };

    let mut a = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(origin, Vec2::new(first, f32::INFINITY))).id_salt("agents"));
    a.spacing_mut().item_spacing = Vec2::ZERO;
    Panel::new(t("profile.topAgents")).show(&mut a, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        agent_table(ui, agents);
        ui.add_space((body - agents_height).max(0.0));
    });
    let at = if side_by_side { pos2(origin.x + first + 20.0, origin.y) } else { pos2(origin.x, a.min_rect().bottom() + 20.0) };
    let second = if side_by_side { 288.0 } else { width };
    let mut b = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(at, Vec2::new(second, f32::INFINITY))).id_salt("maps"));
    b.spacing_mut().item_spacing = Vec2::ZERO;
    Panel::new(t("profile.topMaps")).show(&mut b, |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        map_list(ui, maps);
        ui.add_space((body - maps_height).max(0.0));
    });
    let bottom = a.min_rect().bottom().max(b.min_rect().bottom());
    ui.allocate_exact_size(Vec2::new(width, bottom - origin.y), Sense::hover());
}

fn agent_table(ui: &mut Ui, rows: &[Group]) {
    let headers = ["stats.agent", "profile.matchesCount", "stats.win", "stats.kd", "stats.acs", "stats.adr", "stats.hs"];
    let head = |i: usize| txt(t(headers[i])).xs().medium().muted().uppercase();
    let cells: Vec<[(String, Color32); 6]> = rows
        .iter()
        .map(|r| {
            let d = stats::derived(&r.agg);
            [
                (r.agg.games.to_string(), FOREGROUND),
                (format!("{}%", stats::fmt(d.win, 0)), win_tone(d.win)),
                (stats::fmt(d.kd, 2), FOREGROUND),
                (stats::fmt(d.acs, 0), FOREGROUND),
                (stats::fmt(d.adr, 0), FOREGROUND),
                (format!("{}%", stats::fmt(d.hs, 0)), FOREGROUND),
            ]
        })
        .collect();
    let mut content: Vec<f32> = (0..7).map(|i| head(i).width(ui)).collect();
    for (r, row) in rows.iter().zip(&cells) {
        content[0] = content[0].max(36.0 + txt(r.name.as_str()).medium().width(ui));
        for (i, (text, _)) in row.iter().enumerate() {
            content[i + 1] = content[i + 1].max(txt(text.as_str()).width(ui));
        }
    }
    let width = ui.available_width();
    let columns = auto_columns(&content, width);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 24.0 + 41.0 * rows.len() as f32), Sense::hover());
    let rights: Vec<f32> = columns
        .iter()
        .scan(rect.left(), |x, w| {
            *x += w;
            Some(*x)
        })
        .collect();
    head(0).paint(ui, rect.min, Align2::LEFT_TOP);
    for (i, right) in rights.iter().enumerate().skip(1) {
        head(i).paint(ui, pos2(*right, rect.top()), Align2::RIGHT_TOP);
    }
    for (n, (r, row)) in rows.iter().zip(cells).enumerate() {
        let top = rect.top() + 24.0 + 41.0 * n as f32;
        ui.painter().rect_filled(Rect::from_min_size(pos2(rect.left(), top), Vec2::new(width, 1.0)), 0.0, alpha(BORDER, 0.6));
        let mid = top + 21.0;
        img(urls::agent(&r.id)).rounding(RADIUS_SM as u8).paint_at(ui, Rect::from_min_size(pos2(rect.left(), mid - 14.0), Vec2::splat(28.0)));
        txt(r.name.as_str()).medium().truncate().paint_max(ui, pos2(rect.left() + 36.0, mid), Align2::LEFT_CENTER, columns[0] - 36.0 + 1.0);
        for (i, (text, color)) in row.into_iter().enumerate() {
            txt(text).color(color).paint(ui, pos2(rights[i + 1], mid), Align2::RIGHT_CENTER);
        }
    }
}

fn map_list(ui: &mut Ui, rows: &[Group]) {
    let width = ui.available_width();
    for (i, r) in rows.iter().enumerate() {
        if i > 0 {
            ui.add_space(8.0);
        }
        let d = stats::derived(&r.agg);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 48.0), Sense::hover());
        img(urls::map(&r.id)).rounding(RADIUS_SM as u8).opacity(0.3).paint_at(ui, rect);
        let draws = if r.agg.draws > 0 { format!("{}{} ", r.agg.draws, t("profile.drawShort")) } else { String::new() };
        let record = format!("{}{} {draws}{}{}", r.agg.wins, t("profile.winShort"), r.agg.losses, t("profile.lossShort"));
        let record = txt(record).muted().paint(ui, pos2(rect.right() - 12.0, rect.center().y), Align2::RIGHT_CENTER);
        let win = txt(format!("{}%", stats::fmt(d.win, 0))).color(win_tone(d.win)).paint(ui, pos2(record.left() - 8.0, rect.center().y), Align2::RIGHT_CENTER);
        txt(r.name.as_str()).base().display().semibold().truncate().paint_max(ui, pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, win.left() - rect.left() - 20.0);
    }
}

fn recent(ui: &mut Ui, cx: &mut Cx, p: &Profile, matches: &Matches, rr: &std::collections::HashMap<String, i64>) {
    let mut all = false;
    let mut open = None;
    let loaded = matches.loaded.as_deref();
    Panel::new(t("profile.recentMatches"))
        .compact()
        .aside(|ui| {
            let label = txt(t("profile.viewAll")).xs();
            let (rect, response) = ui.allocate_exact_size(Vec2::new(label.width(ui) + 18.0, 16.0), Sense::click());
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, t("profile.viewAll")));
            let color = if response.hovered() { FOREGROUND } else { MUTED_FOREGROUND };
            label.color(color).paint(ui, rect.left_center(), Align2::LEFT_CENTER);
            Icon::ChevronRight.paint(ui, rect.right_center() - Vec2::new(7.0, 0.0), 14.0, color);
            all = response.clicked();
        })
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if matches.is_pending() {
                return skeleton_rows(ui, 4);
            }
            if let Some(error) = matches.error() {
                if let Some(ErrorAction::Settings) = error_state(ui, Some(error), None, false) {
                    cx.navigate(Route::Settings);
                }
                return;
            }
            let Some(loaded) = loaded.filter(|l| !l.rows.is_empty()) else {
                ui.add(txt(t("profile.noMatches")).muted());
                return;
            };
            let width = ui.available_width();
            for (i, row) in loaded.rows.iter().take(5).enumerate() {
                if i > 0 {
                    ui.add_space(GAP);
                }
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, ROW), Sense::hover());
                if ui.is_rect_visible(rect) && match_row(ui, rect, row, rr.get(&row.id).copied(), None).clicked() {
                    open = Some(i);
                }
            }
        });
    if all && let Route::Profile { name, tag, mode, puuid, .. } = cx.route.clone() {
        cx.navigate(Route::Profile { name, tag, tab: ProfileTab::Matches, mode, puuid });
    }
    if let (Some(i), Some(loaded)) = (open, loaded) {
        open_match(cx, &loaded.rows[i], &p.account.puuid);
    }
}
