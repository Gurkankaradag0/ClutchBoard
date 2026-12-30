use crate::henrik::{ApiError, Henrik};
use eframe::egui::{self, Color32, RichText};
use fastframe_ui::Button;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{mpsc, Arc};
use std::thread;
use tokio::runtime::Runtime;

const WIN: Color32 = Color32::from_rgb(111, 206, 151);
const LOSS: Color32 = Color32::from_rgb(243, 102, 117);
const MUTED: Color32 = Color32::from_rgb(149, 158, 174);
const SURFACE: Color32 = Color32::from_rgb(23, 28, 37);

enum DetailResult {
    Loaded(Value),
    Failed(String),
}

/// Owns at most the one full match currently displayed. Full detail stays in memory only and is
/// never written to the archive.
pub struct MatchDetailScreen {
    match_data: Option<Value>,
    error: Option<String>,
    loading_id: Option<String>,
    tx: mpsc::Sender<(String, DetailResult)>,
    rx: mpsc::Receiver<(String, DetailResult)>,
}

impl Default for MatchDetailScreen {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            match_data: None,
            error: None,
            loading_id: None,
            tx,
            rx,
        }
    }
}

impl MatchDetailScreen {
    pub fn clear(&mut self) {
        self.match_data = None;
        self.error = None;
        self.loading_id = None;
    }

    pub fn load(
        &mut self,
        region: impl Into<String>,
        match_id: impl Into<String>,
        henrik: Arc<Henrik>,
    ) {
        let (region, match_id) = (region.into(), match_id.into());
        if self.loading_id.as_deref() == Some(&match_id)
            || self
                .match_data
                .as_ref()
                .and_then(|v| v.pointer("/metadata/match_id").and_then(Value::as_str))
                == Some(&match_id)
        {
            return;
        }
        self.match_data = None;
        self.error = None;
        self.loading_id = Some(match_id.clone());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = Runtime::new()
                .map_err(|e| e.to_string())
                .and_then(|runtime| {
                    runtime
                        .block_on(henrik.get(
                            &["v4".into(), "match".into(), region, match_id.clone()],
                            &[],
                            None,
                            false,
                        ))
                        .map_err(api_error)
                });
            let message = match result {
                Ok(value) => DetailResult::Loaded(value),
                Err(error) => DetailResult::Failed(error),
            };
            let _ = tx.send((match_id, message));
        });
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((id, result)) = self.rx.try_recv() {
            if self.loading_id.as_deref() != Some(&id) {
                continue;
            }
            self.loading_id = None;
            match result {
                DetailResult::Loaded(value) => self.match_data = Some(value),
                DetailResult::Failed(error) => self.error = Some(error),
            }
        }
        if self.loading_id.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    pub fn show(&self, ui: &mut egui::Ui, highlighted_puuid: Option<&str>) {
        if let Some(match_data) = &self.match_data {
            show(ui, match_data, highlighted_puuid);
        } else if let Some(error) = &self.error {
            ui.label(RichText::new(error).color(LOSS));
        } else {
            ui.spinner();
            ui.label("Loading full match details…");
        }
    }
}

fn api_error(error: ApiError) -> String {
    match error {
        ApiError::NoKey => "Add a HenrikDev API key in Settings.".into(),
        ApiError::NotFound { .. } => "Match was not found.".into(),
        ApiError::RateLimited { retry_after } => {
            format!("HenrikDev rate limit reached. Try again in {retry_after} seconds.")
        }
        ApiError::Http { status, message } => {
            format!("HenrikDev returned HTTP {status}: {message}")
        }
        ApiError::Network { message } => format!("Network request failed: {message}"),
    }
}

struct PlayerLine<'a> {
    player: &'a Value,
    perf: Option<f64>,
    acs: f64,
    adr: f64,
    hs: f64,
    kast: f64,
    fk: u64,
    fd: u64,
    multi: u64,
}

/// Draws one archived match's scoreboard and round-by-round kill feed.
///
/// Archived match payloads retain aggregate player/team stats, round results, and kill events.
/// `rounds[].stats` and kill `player_locations` are intentionally stripped by the archive writer.
pub fn show(ui: &mut egui::Ui, match_data: &Value, highlighted_puuid: Option<&str>) {
    let metadata = &match_data["metadata"];
    let map = nested_str(metadata, &["map", "name"]).unwrap_or("Unknown map");
    let queue = nested_str(metadata, &["queue", "name"])
        .or_else(|| nested_str(metadata, &["queue", "id"]))
        .unwrap_or("Match");
    ui.heading(RichText::new(map).size(24.0));
    ui.label(
        RichText::new(format!(
            "{queue} · {}",
            str_at(metadata, "started_at").unwrap_or("Date unavailable")
        ))
        .color(MUTED),
    );

    let mut lines = player_lines(match_data);
    if lines.is_empty() {
        ui.add_space(12.0);
        ui.label("This match has no player scoreboard data.");
    } else {
        let has_performance = lines.iter().any(|line| line.perf.is_some());
        lines.sort_by(|a, b| {
            let left = a.perf.unwrap_or(a.acs);
            let right = b.perf.unwrap_or(b.acs);
            right.total_cmp(&left)
        });
        let players = match_data["players"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let teams = ordered_teams(match_data, highlighted_puuid);
        if teams.len() >= 2 {
            for (index, team) in teams.iter().enumerate() {
                let id = str_at(team, "team_id").unwrap_or("Unknown");
                let score = team
                    .pointer("/rounds/won")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let won = team.get("won").and_then(Value::as_bool);
                let tint = match won {
                    Some(true) => WIN,
                    Some(false) => LOSS,
                    None => MUTED,
                };
                team_header(
                    ui,
                    if index == 0 { "Team A" } else { "Team B" },
                    id,
                    score,
                    tint,
                );
                draw_scoreboard(
                    ui,
                    lines
                        .iter()
                        .filter(|line| str_at(line.player, "team_id") == Some(id)),
                    highlighted_puuid,
                    has_performance,
                    players,
                );
                ui.add_space(8.0);
            }
        } else {
            team_header(ui, queue, "", 0, MUTED);
            draw_scoreboard(
                ui,
                lines.iter(),
                highlighted_puuid,
                has_performance,
                players,
            );
        }
    }

    ui.add_space(18.0);
    ui.separator();
    ui.add_space(8.0);
    ui.heading(RichText::new("Rounds").size(19.0));
    show_rounds(ui, match_data, highlighted_puuid);
}

fn team_header(ui: &mut egui::Ui, title: &str, team_id: &str, score: u64, tint: Color32) {
    egui::Frame::new()
        .fill(SURFACE)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().color(tint));
                if !team_id.is_empty() {
                    ui.label(RichText::new(team_id).small().color(MUTED));
                }
                if score > 0 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(score.to_string()).strong().size(18.0));
                    });
                }
            });
        });
}

fn draw_scoreboard<'a>(
    ui: &mut egui::Ui,
    lines: impl Iterator<Item = &'a PlayerLine<'a>>,
    highlighted: Option<&str>,
    performance: bool,
    _players: &[Value],
) {
    let lines: Vec<&PlayerLine<'_>> = lines.collect();
    egui::Frame::new()
        .fill(SURFACE)
        .inner_margin(egui::Margin::symmetric(9, 7))
        .show(ui, |ui| {
            egui::Grid::new(ui.next_auto_id())
                .striped(true)
                .min_col_width(34.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("PLAYER").small().strong().color(MUTED));
                    ui.label(RichText::new("RANK").small().strong().color(MUTED));
                    if performance {
                        ui.label(RichText::new("PERF").small().strong().color(MUTED));
                    }
                    ui.label(RichText::new("ACS").small().strong().color(MUTED));
                    ui.label(RichText::new("K / D / A").small().strong().color(MUTED));
                    ui.label(RichText::new("ADR").small().strong().color(MUTED));
                    ui.label(RichText::new("HS").small().strong().color(MUTED));
                    ui.label(RichText::new("KAST").small().strong().color(MUTED));
                    ui.label(RichText::new("FK / FD").small().strong().color(MUTED));
                    ui.label(RichText::new("3K+").small().strong().color(MUTED));
                    ui.end_row();
                    for line in lines {
                        let player = line.player;
                        let puuid = str_at(player, "puuid");
                        let mut name = str_at(player, "name")
                            .unwrap_or("Unknown player")
                            .to_owned();
                        if let Some(tag) = str_at(player, "tag") {
                            name.push_str(&format!("#{tag}"));
                        }
                        if puuid.is_some() && puuid == highlighted {
                            ui.label(RichText::new(name).strong().color(Color32::WHITE));
                        } else {
                            ui.label(name);
                        }
                        ui.label(nested_str(player, &["tier", "name"]).unwrap_or("—"));
                        if performance {
                            ui.label(line.perf.map_or_else(|| "—".into(), number0));
                        }
                        ui.label(number0(line.acs));
                        let stats = &player["stats"];
                        ui.label(format!(
                            "{} / {} / {}",
                            num(stats, "kills"),
                            num(stats, "deaths"),
                            num(stats, "assists")
                        ));
                        ui.label(number0(line.adr));
                        ui.label(format!("{}%", number0(line.hs)));
                        ui.label(format!("{}%", number0(line.kast)));
                        ui.label(format!("{} / {}", line.fk, line.fd));
                        ui.label(line.multi.to_string());
                        ui.end_row();
                    }
                });
        });
}

fn show_rounds(ui: &mut egui::Ui, match_data: &Value, highlighted: Option<&str>) {
    let rounds = match_data["rounds"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if rounds.is_empty() {
        ui.label(RichText::new("Round events are unavailable for this match.").color(MUTED));
        return;
    }
    let id = str_at(&match_data["metadata"], "match_id").unwrap_or("match");
    let state_id =
        ui.make_persistent_id(("clutchboard-match-round", id, highlighted.unwrap_or("")));
    let mut selected = ui
        .ctx()
        .data(|data| data.get_temp::<usize>(state_id))
        .unwrap_or(0)
        .min(rounds.len() - 1);
    ui.horizontal_wrapped(|ui| {
        for (index, round) in rounds.iter().enumerate() {
            let result = str_at(round, "result").unwrap_or("Round");
            let button = Button::new(format!("{} · {}", index + 1, result))
                .small()
                .selected(index == selected);
            if ui.add(button).clicked() {
                selected = index;
            }
        }
    });
    ui.ctx()
        .data_mut(|data| data.insert_temp(state_id, selected));

    let round = &rounds[selected];
    let result = str_at(round, "result").unwrap_or("Unknown result");
    let my_team = highlighted.and_then(|puuid| player_team(match_data, puuid));
    let win = str_at(round, "winning_team")
        .zip(my_team)
        .is_some_and(|(winner, ours)| winner == ours);
    let tint = if my_team.is_some() {
        if win {
            WIN
        } else {
            LOSS
        }
    } else {
        MUTED
    };
    ui.add_space(8.0);
    egui::Frame::new()
        .fill(SURFACE)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.label(
                RichText::new(format!(
                    "Round {} · {result}",
                    round
                        .get("id")
                        .and_then(Value::as_u64)
                        .unwrap_or(selected as u64)
                        + 1
                ))
                .strong()
                .color(tint),
            );
            if let Some(site) = nested_str(round, &["plant", "site"]) {
                ui.label(RichText::new(format!("Spike planted at {site}")).color(MUTED));
            }
            if let Some(player) = nested_str(round, &["plant", "player", "name"]) {
                ui.label(RichText::new(format!("Plant: {player}")).color(MUTED));
            }
            if let Some(player) = nested_str(round, &["defuse", "player", "name"]) {
                ui.label(RichText::new(format!("Defuse: {player}")).color(MUTED));
            }
        });

    let round_id = round
        .get("id")
        .and_then(Value::as_u64)
        .unwrap_or(selected as u64);
    let mut kills = match_data["kills"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|kill| kill.get("round").and_then(Value::as_u64) == Some(round_id))
        .collect::<Vec<_>>();
    kills.sort_by_key(|kill| num(kill, "time_in_round_in_ms"));
    if kills.is_empty() {
        ui.label(RichText::new("No kills recorded in this round.").color(MUTED));
        return;
    }
    for kill in kills {
        let time = num(kill, "time_in_round_in_ms");
        let killer = &kill["killer"];
        let victim = &kill["victim"];
        let killer_name = player_name(killer);
        let victim_name = player_name(victim);
        let killer_color = team_color(str_at(killer, "team"), my_team);
        let victim_color = team_color(str_at(victim, "team"), my_team);
        let weapon = if kill["weapon"].is_null() {
            "—"
        } else {
            str_at(&kill["weapon"], "name")
                .or_else(|| str_at(&kill["weapon"], "type"))
                .unwrap_or("—")
        };
        egui::Frame::new()
            .fill(SURFACE)
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(mmss(time)).small().color(MUTED));
                    ui.label(RichText::new(killer_name).strong().color(killer_color));
                    ui.label(RichText::new("→").color(MUTED));
                    ui.label(RichText::new(weapon).small().color(MUTED));
                    ui.label(RichText::new("→").color(MUTED));
                    ui.label(RichText::new(victim_name).color(victim_color));
                    if let Some(assistants) = kill
                        .get("assistants")
                        .and_then(Value::as_array)
                        .filter(|list| !list.is_empty())
                    {
                        let names = assistants
                            .iter()
                            .map(player_name)
                            .collect::<Vec<_>>()
                            .join(", ");
                        ui.label(
                            RichText::new(format!("assist: {names}"))
                                .small()
                                .color(MUTED),
                        );
                    }
                });
            });
        ui.add_space(3.0);
    }
}

fn player_lines(match_data: &Value) -> Vec<PlayerLine<'_>> {
    let players = match_data["players"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if players.is_empty() {
        return Vec::new();
    }
    let teams = match_data["teams"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let rounds = match_data["rounds"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let round_count = rounds
        .len()
        .max(
            teams
                .iter()
                .map(|team| num(&team["rounds"], "won") + num(&team["rounds"], "lost"))
                .max()
                .unwrap_or(0) as usize,
        )
        .max(1) as f64;
    let kills = match_data["kills"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut kast: HashMap<String, HashSet<u64>> = HashMap::new();
    let mut fk = HashMap::new();
    let mut fd = HashMap::new();
    let mut multi = HashMap::new();
    let mut rounds_seen: HashMap<u64, Vec<&Value>> = HashMap::new();
    for kill in kills {
        let round = num(kill, "round");
        rounds_seen.entry(round).or_default().push(kill);
    }
    for (round, events) in rounds_seen {
        let mut sorted = events;
        sorted.sort_by_key(|kill| num(kill, "time_in_round_in_ms"));
        if let Some(first) = sorted.first() {
            inc(&mut fk, nested_str(first, &["killer", "puuid"]));
            inc(&mut fd, nested_str(first, &["victim", "puuid"]));
        }
        let mut dead = HashSet::new();
        let mut per_killer: HashMap<String, u64> = HashMap::new();
        for kill in &sorted {
            let killer = nested_str(kill, &["killer", "puuid"]);
            let victim = nested_str(kill, &["victim", "puuid"]);
            if let Some(id) = victim {
                dead.insert(id.to_owned());
            }
            if let Some(id) = killer {
                if Some(id) != victim {
                    kast.entry(id.to_owned()).or_default().insert(round);
                    *per_killer.entry(id.to_owned()).or_default() += 1;
                }
            }
            if let Some(assistants) = kill.get("assistants").and_then(Value::as_array) {
                for assistant in assistants {
                    if let Some(id) = str_at(assistant, "puuid") {
                        kast.entry(id.to_owned()).or_default().insert(round);
                    }
                }
            }
            if let (Some(victim_id), Some(killer_id), Some(victim_team)) =
                (victim, killer, nested_str(kill, &["victim", "team"]))
            {
                let victim_was_traded = sorted.iter().any(|trade| {
                    nested_str(trade, &["victim", "puuid"]) == Some(killer_id)
                        && nested_str(trade, &["killer", "team"]) == Some(victim_team)
                        && num(trade, "time_in_round_in_ms") >= num(kill, "time_in_round_in_ms")
                        && num(trade, "time_in_round_in_ms")
                            .saturating_sub(num(kill, "time_in_round_in_ms"))
                            <= 3000
                });
                if victim_was_traded {
                    kast.entry(victim_id.to_owned()).or_default().insert(round);
                }
            }
        }
        for (id, count) in per_killer {
            if count >= 3 {
                *multi.entry(id).or_insert(0) += 1;
            }
        }
        for player in players {
            if let Some(id) = str_at(player, "puuid") {
                if !dead.contains(id) {
                    kast.entry(id.to_owned()).or_default().insert(round);
                }
            }
        }
    }
    players
        .iter()
        .map(|player| {
            let id = str_at(player, "puuid").unwrap_or("");
            let stats = &player["stats"];
            let shots = num(stats, "headshots") + num(stats, "bodyshots") + num(stats, "legshots");
            PlayerLine {
                player,
                perf: player.pointer("/performance/score").and_then(Value::as_f64),
                acs: num(stats, "score") as f64 / round_count,
                adr: num(stats.pointer("/damage").unwrap_or(&Value::Null), "dealt") as f64
                    / round_count,
                hs: if shots == 0 {
                    0.0
                } else {
                    num(stats, "headshots") as f64 * 100.0 / shots as f64
                },
                kast: if rounds.is_empty() {
                    0.0
                } else {
                    kast.get(id).map_or(0, HashSet::len) as f64 * 100.0 / round_count
                },
                fk: fk.get(id).copied().unwrap_or(0),
                fd: fd.get(id).copied().unwrap_or(0),
                multi: multi.get(id).copied().unwrap_or(0),
            }
        })
        .collect()
}

fn ordered_teams<'a>(match_data: &'a Value, highlighted: Option<&str>) -> Vec<&'a Value> {
    let mut teams: Vec<&Value> = match_data["teams"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    let my_team = highlighted.and_then(|puuid| player_team(match_data, puuid));
    teams.sort_by_key(|team| {
        if my_team.is_some() && str_at(team, "team_id") == my_team {
            0
        } else if team.get("won").and_then(Value::as_bool) == Some(true) {
            1
        } else {
            2
        }
    });
    teams
}

fn player_team<'a>(match_data: &'a Value, puuid: &str) -> Option<&'a str> {
    match_data["players"]
        .as_array()?
        .iter()
        .find(|player| str_at(player, "puuid") == Some(puuid))
        .and_then(|player| str_at(player, "team_id"))
}

fn team_color(team: Option<&str>, ours: Option<&str>) -> Color32 {
    match (team, ours) {
        (Some(team), Some(ours)) if team == ours => WIN,
        (Some(_), Some(_)) => LOSS,
        _ => MUTED,
    }
}

fn inc(map: &mut HashMap<String, u64>, id: Option<&str>) {
    if let Some(id) = id {
        *map.entry(id.to_owned()).or_default() += 1;
    }
}

fn player_name(value: &Value) -> String {
    let name = str_at(value, "name").unwrap_or("Unknown");
    str_at(value, "tag").map_or_else(|| name.to_owned(), |tag| format!("{name}#{tag}"))
}

fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn nested_str<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(value, |value, key| value.get(*key))
        .and_then(Value::as_str)
}

fn num(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

fn number0(value: f64) -> String {
    format!("{value:.0}")
}

fn mmss(milliseconds: u64) -> String {
    format!(
        "{}:{:02}",
        milliseconds / 60_000,
        milliseconds % 60_000 / 1_000
    )
}
