use eframe::egui::{self, Color32, RichText};
use fastframe_ui::Button;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

const SURFACE: Color32 = Color32::from_rgb(23, 28, 37);
const MUTED: Color32 = Color32::from_rgb(149, 158, 174);

#[derive(Clone, Debug, Default)]
pub struct TeammateSummary {
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub card: String,
    pub tier: u64,
    pub tier_name: String,
    pub met: u64,
    pub together: u64,
    pub same_team: u64,
    pub enemy: u64,
    pub wins: u64,
    pub losses: u64,
    pub kills: u64,
    pub deaths: u64,
    pub assists: u64,
    pub score: u64,
    pub rounds: u64,
    pub headshots: u64,
    pub shots: u64,
    pub my_kills: u64,
    pub my_deaths: u64,
    pub last: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Together,
    Team,
    Enemy,
}

#[derive(Clone, Debug)]
pub struct SharedMatch {
    pub id: String,
    pub started_at: String,
    pub map: String,
    pub queue: String,
    pub relation: Relation,
    pub result: String,
    pub mate_agent: String,
    pub mate_kills: u64,
    pub mate_deaths: u64,
    pub mate_assists: u64,
    pub my_kills: u64,
    pub my_deaths: u64,
}

pub struct TeammateDetail {
    pub summary: TeammateSummary,
    pub matches: Vec<SharedMatch>,
}

enum Message {
    Summary(u64, Result<(usize, Vec<TeammateSummary>), String>),
    Detail(u64, Result<TeammateDetail, String>),
}

/// Teammate state holds aggregate counters and compact shared-match rows only. Full archive
/// match JSON is read and dropped one file at a time on workers.
pub struct TeammatesScreen {
    tx: mpsc::Sender<Message>,
    rx: mpsc::Receiver<Message>,
    generation: u64,
    puuid: Option<String>,
    mode: String,
    root: PathBuf,
    sample_count: usize,
    loading: bool,
    error: Option<String>,
    entries: Vec<TeammateSummary>,
    selected: Option<TeammateDetail>,
    detail_loading: bool,
}

impl Default for TeammatesScreen {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            generation: 0,
            puuid: None,
            mode: String::new(),
            root: PathBuf::new(),
            sample_count: 0,
            loading: false,
            error: None,
            entries: Vec::new(),
            selected: None,
            detail_loading: false,
        }
    }
}

impl TeammatesScreen {
    pub fn load(&mut self, root: PathBuf, puuid: String, mode: String) {
        if self.puuid.as_deref() == Some(&puuid) && self.mode == mode && self.root == root {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        self.puuid = Some(puuid.clone());
        self.mode = mode.clone();
        self.root = root.clone();
        self.loading = true;
        self.error = None;
        self.sample_count = 0;
        self.entries.clear();
        self.selected = None;
        self.detail_loading = false;
        let generation = self.generation;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = summarize_archive(&root, &puuid, &mode);
            let _ = tx.send(Message::Summary(generation, result));
        });
    }

    pub fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.puuid = None;
        self.entries.clear();
        self.selected = None;
        self.loading = false;
        self.detail_loading = false;
        self.error = None;
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll(ui.ctx());
        if let Some(detail) = self.selected.as_ref() {
            let back = Self::show_detail(ui, detail, self.detail_loading);
            if back {
                self.selected = None;
                self.detail_loading = false;
            }
            return;
        }

        ui.heading(RichText::new("Players met").size(28.0));
        ui.add_space(6.0);
        ui.label(
            RichText::new(format!(
                "{} archived matches · {} players",
                self.sample_count,
                self.entries.len()
            ))
            .color(MUTED),
        );
        ui.add_space(16.0);

        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Scanning saved match files…");
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
            return;
        }
        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(255, 112, 124), error);
            return;
        }
        if self.entries.is_empty() {
            ui.label("No other players are present in this match archive yet.");
            return;
        }

        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for title in [
                    "PLAYER",
                    "RANK",
                    "MET / PARTY",
                    "TEAM",
                    "ENEMY",
                    "WIN %",
                    "K/D",
                    "ACS",
                    "HS",
                    "YOUR K/D",
                    "LAST",
                ] {
                    ui.add_sized(
                        [if title == "PLAYER" { 190.0 } else { 76.0 }, 18.0],
                        egui::Label::new(RichText::new(title).strong().small().color(MUTED)),
                    );
                }
            });
        });
        ui.separator();
        let mut open = None;
        egui::ScrollArea::both().show(ui, |ui| {
            for mate in &self.entries {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(6.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let player_button = ui.add_sized(
                                [210.0, 34.0],
                                Button::new(format!("{}#{}", mate.name, mate.tag)),
                            );
                            if !mate.card.is_empty() {
                                player_button
                                    .clone()
                                    .on_hover_text(format!("Player card: {}", mate.card));
                            }
                            if player_button.clicked() {
                                open = Some(mate.puuid.clone());
                            }
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(if mate.tier > 2 {
                                    mate.tier_name.as_str()
                                } else {
                                    "—"
                                }),
                            );
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(format!("{} / {}", mate.together, mate.met)),
                            );
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(mate.same_team.to_string()),
                            );
                            ui.add_sized([76.0, 18.0], egui::Label::new(mate.enemy.to_string()));
                            let win = ratio(mate.wins, mate.wins + mate.losses) * 100.0;
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(if mate.wins + mate.losses == 0 {
                                    "—".into()
                                } else {
                                    format!("{win:.0}%")
                                }),
                            );
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(format!("{:.2}", ratio(mate.kills, mate.deaths))),
                            );
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(format!("{:.0}", ratio(mate.score, mate.rounds))),
                            );
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(format!(
                                    "{:.0}%",
                                    ratio(mate.headshots, mate.shots) * 100.0
                                )),
                            );
                            ui.add_sized(
                                [76.0, 18.0],
                                egui::Label::new(format!(
                                    "{:.2}",
                                    ratio(mate.my_kills, mate.my_deaths)
                                )),
                            );
                            ui.add_sized([96.0, 18.0], egui::Label::new(mate.last.clone()));
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(if mate.tier_name.is_empty() {
                                    "Rank unavailable"
                                } else {
                                    &mate.tier_name
                                })
                                .small()
                                .color(MUTED),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "KDA {} / {} / {} · your K/D {} / {}",
                                    mate.kills,
                                    mate.deaths,
                                    mate.assists,
                                    mate.my_kills,
                                    mate.my_deaths
                                ))
                                .small()
                                .color(MUTED),
                            );
                        });
                    });
                ui.add_space(4.0);
            }
        });
        if let Some(puuid) = open {
            self.open_detail(puuid);
        }
    }

    fn show_detail(ui: &mut egui::Ui, detail: &TeammateDetail, detail_loading: bool) -> bool {
        if ui.button("← Back to players").clicked() {
            return true;
        }
        let mate = &detail.summary;
        ui.heading(format!("{}#{}", mate.name, mate.tag));
        ui.label(
            RichText::new(format!("{} · {} shared matches", mate.tier_name, mate.met)).color(MUTED),
        );
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            metric(
                ui,
                "Together / met",
                format!("{} / {}", mate.together, mate.met),
            );
            metric(ui, "Same team", mate.same_team.to_string());
            metric(ui, "Enemy", mate.enemy.to_string());
            metric(
                ui,
                "Wins / losses",
                format!("{} / {}", mate.wins, mate.losses),
            );
            metric(
                ui,
                "Win together",
                format!("{:.1}%", ratio(mate.wins, mate.wins + mate.losses) * 100.0),
            );
            metric(
                ui,
                "Their K/D",
                format!("{:.2}", ratio(mate.kills, mate.deaths)),
            );
            metric(
                ui,
                "Your K/D",
                format!("{:.2}", ratio(mate.my_kills, mate.my_deaths)),
            );
        });
        ui.add_space(12.0);
        if detail_loading {
            ui.spinner();
            ui.label("Loading shared match summaries…");
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for game in &detail.matches {
                egui::Frame::new()
                    .fill(SURFACE)
                    .corner_radius(6.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(format!("{} · {}", game.map, game.queue))
                                        .strong(),
                                );
                                ui.label(RichText::new(&game.started_at).small().color(MUTED));
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(format!(
                                        "Mate {} / {} / {} · You {} / {}",
                                        game.mate_kills,
                                        game.mate_deaths,
                                        game.mate_assists,
                                        game.my_kills,
                                        game.my_deaths
                                    ));
                                    ui.label(
                                        RichText::new(relation_label(game.relation))
                                            .color(relation_color(game.relation)),
                                    );
                                    ui.label(&game.result);
                                },
                            );
                        });
                        ui.label(
                            RichText::new(format!("{} · {}", game.id, game.mate_agent))
                                .small()
                                .color(MUTED),
                        );
                    });
                ui.add_space(4.0);
            }
        });
        false
    }

    fn open_detail(&mut self, puuid: String) {
        let Some(player_puuid) = self.puuid.clone() else {
            return;
        };
        let root = self.root.clone();
        let mode = self.mode.clone();
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.detail_loading = true;
        self.selected = Some(TeammateDetail::default());
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = detail_archive(&root, &player_puuid, &puuid, &mode);
            let _ = tx.send(Message::Detail(generation, result));
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut received = false;
        while let Ok(message) = self.rx.try_recv() {
            received = true;
            match message {
                Message::Summary(generation, result) if generation == self.generation => {
                    self.loading = false;
                    match result {
                        Ok((sample_count, entries)) => {
                            self.sample_count = sample_count;
                            self.entries = entries;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                Message::Detail(generation, result) if generation == self.generation => {
                    self.detail_loading = false;
                    match result {
                        Ok(detail) => self.selected = Some(detail),
                        Err(error) => self.error = Some(error),
                    }
                }
                _ => {}
            }
        }
        if !received && (self.loading || self.detail_loading) {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

impl Default for TeammateDetail {
    fn default() -> Self {
        Self {
            summary: TeammateSummary::default(),
            matches: Vec::new(),
        }
    }
}

fn summarize_archive(
    root: &Path,
    puuid: &str,
    mode: &str,
) -> Result<(usize, Vec<TeammateSummary>), String> {
    let ids = read_ids(root, puuid, mode)?;
    let sample_count = ids.len();
    let mut summary = HashMap::<String, TeammateSummary>::new();
    for id in ids {
        let Some(game) = read_match(root, &id) else {
            continue;
        };
        let players = game["players"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let Some(me) = players
            .iter()
            .find(|player| string(player, "puuid") == Some(puuid))
        else {
            continue;
        };
        let result = match_result(&game, me);
        let rounds = round_count(&game);
        let my_kills = number(&me["stats"], "kills");
        let my_deaths = number(&me["stats"], "deaths");
        let my_team = string(me, "team_id").unwrap_or_default();
        let my_party = string(me, "party_id").unwrap_or_default();
        let started = game
            .pointer("/metadata/started_at")
            .and_then(Value::as_str)
            .unwrap_or("");
        for player in players {
            let mate_id = string(player, "puuid").unwrap_or("");
            if mate_id.is_empty() || mate_id == puuid {
                continue;
            }
            let team = string(player, "team_id").unwrap_or_default();
            let party = string(player, "party_id").unwrap_or_default();
            let relation = if team != my_team {
                Relation::Enemy
            } else if !my_party.is_empty() && party == my_party {
                Relation::Together
            } else {
                Relation::Team
            };
            let row = summary
                .entry(mate_id.to_owned())
                .or_insert_with(|| TeammateSummary {
                    puuid: mate_id.to_owned(),
                    name: string(player, "name").unwrap_or("Unknown").to_owned(),
                    tag: string(player, "tag").unwrap_or("").to_owned(),
                    card: player
                        .pointer("/customization/card")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    tier: player
                        .pointer("/tier/id")
                        .and_then(Value::as_u64)
                        .unwrap_or_default(),
                    tier_name: player
                        .pointer("/tier/name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    last: started.to_owned(),
                    ..Default::default()
                });
            row.met += 1;
            row.kills += number(&player["stats"], "kills");
            row.deaths += number(&player["stats"], "deaths");
            row.assists += number(&player["stats"], "assists");
            row.score += number(&player["stats"], "score");
            row.rounds += rounds;
            let headshots = number(&player["stats"], "headshots");
            row.headshots += headshots;
            row.shots += headshots
                + number(&player["stats"], "bodyshots")
                + number(&player["stats"], "legshots");
            row.my_kills += my_kills;
            row.my_deaths += my_deaths;
            if relation == Relation::Enemy {
                row.enemy += 1;
            } else {
                row.same_team += 1;
                if relation == Relation::Together {
                    row.together += 1;
                }
                if result == MatchResult::Win {
                    row.wins += 1;
                } else if result == MatchResult::Loss {
                    row.losses += 1;
                }
            }
        }
        drop(game);
    }
    let mut entries: Vec<_> = summary.into_values().collect();
    entries.sort_by(|a, b| {
        b.met
            .cmp(&a.met)
            .then_with(|| b.together.cmp(&a.together))
            .then_with(|| b.last.cmp(&a.last))
    });
    Ok((sample_count, entries))
}

fn detail_archive(
    root: &Path,
    puuid: &str,
    mate_puuid: &str,
    mode: &str,
) -> Result<TeammateDetail, String> {
    let mut summary = TeammateSummary::default();
    let mut matches = Vec::new();
    let ids = read_ids(root, puuid, mode)?;
    for id in ids {
        let Some(game) = read_match(root, &id) else {
            continue;
        };
        let players = game["players"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let Some(me) = players
            .iter()
            .find(|player| string(player, "puuid") == Some(puuid))
        else {
            continue;
        };
        let Some(mate) = players
            .iter()
            .find(|player| string(player, "puuid") == Some(mate_puuid))
        else {
            continue;
        };
        let my_team = string(me, "team_id").unwrap_or_default();
        let mate_team = string(mate, "team_id").unwrap_or_default();
        let relation = if my_team != mate_team {
            Relation::Enemy
        } else if !string(me, "party_id").unwrap_or_default().is_empty()
            && string(me, "party_id") == string(mate, "party_id")
        {
            Relation::Together
        } else {
            Relation::Team
        };
        let result = match_result(&game, me);
        let match_id = game
            .pointer("/metadata/match_id")
            .and_then(Value::as_str)
            .unwrap_or(&id)
            .to_owned();
        matches.push(SharedMatch {
            id: match_id,
            started_at: game
                .pointer("/metadata/started_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            map: game
                .pointer("/metadata/map/name")
                .and_then(Value::as_str)
                .unwrap_or("Unknown map")
                .to_owned(),
            queue: game
                .pointer("/metadata/queue/name")
                .and_then(Value::as_str)
                .or_else(|| game.pointer("/metadata/queue/id").and_then(Value::as_str))
                .unwrap_or("Match")
                .to_owned(),
            relation,
            result: match result {
                MatchResult::Win => "Win",
                MatchResult::Loss => "Loss",
                MatchResult::Draw => "Draw",
            }
            .to_owned(),
            mate_agent: mate
                .pointer("/agent/name")
                .and_then(Value::as_str)
                .unwrap_or("Unknown agent")
                .to_owned(),
            mate_kills: number(&mate["stats"], "kills"),
            mate_deaths: number(&mate["stats"], "deaths"),
            mate_assists: number(&mate["stats"], "assists"),
            my_kills: number(&me["stats"], "kills"),
            my_deaths: number(&me["stats"], "deaths"),
        });
        if summary.puuid.is_empty() {
            summary.puuid = mate_puuid.to_owned();
            summary.name = string(mate, "name").unwrap_or("Unknown").to_owned();
            summary.tag = string(mate, "tag").unwrap_or("").to_owned();
            summary.tier = mate
                .pointer("/tier/id")
                .and_then(Value::as_u64)
                .unwrap_or_default();
            summary.tier_name = mate
                .pointer("/tier/name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
        }
        summary.met += 1;
        if relation == Relation::Together {
            summary.together += 1;
        }
        if relation == Relation::Enemy {
            summary.enemy += 1;
        } else {
            summary.same_team += 1;
            if result == MatchResult::Win {
                summary.wins += 1;
            }
            if result == MatchResult::Loss {
                summary.losses += 1;
            }
        }
        summary.kills += number(&mate["stats"], "kills");
        summary.deaths += number(&mate["stats"], "deaths");
        summary.my_kills += number(&me["stats"], "kills");
        summary.my_deaths += number(&me["stats"], "deaths");
        summary.score += number(&mate["stats"], "score");
        summary.rounds += round_count(&game);
        let heads = number(&mate["stats"], "headshots");
        summary.headshots += heads;
        summary.shots +=
            heads + number(&mate["stats"], "bodyshots") + number(&mate["stats"], "legshots");
        if summary.last.is_empty() {
            summary.last = game
                .pointer("/metadata/started_at")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
        }
    }
    Ok(TeammateDetail { summary, matches })
}

fn read_ids(root: &Path, puuid: &str, mode: &str) -> Result<Vec<String>, String> {
    if !safe_id(puuid) {
        return Err("Invalid player id".into());
    }
    let path = root.join("lists").join(format!("{puuid}.json"));
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.to_string()),
    };
    let index: Value =
        serde_json::from_str(&text).map_err(|error| format!("Invalid archive index: {error}"))?;
    let key = if mode.is_empty() { "all" } else { mode };
    Ok(index[key]["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|id| safe_id(id))
        .map(str::to_owned)
        .collect())
}

fn read_match(root: &Path, id: &str) -> Option<Value> {
    let file = File::open(root.join("matches").join(format!("{id}.json"))).ok()?;
    serde_json::from_reader(file).ok()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MatchResult {
    Win,
    Loss,
    Draw,
}

fn match_result(game: &Value, me: &Value) -> MatchResult {
    let teams = game["teams"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let team_id = string(me, "team_id").unwrap_or_default();
    if teams.len() >= 2 {
        let own_won = teams
            .iter()
            .find(|team| string(team, "team_id") == Some(team_id))
            .and_then(|team| team["won"].as_bool());
        return match own_won {
            Some(true) => MatchResult::Win,
            Some(false) if teams.iter().any(|team| team["won"].as_bool() == Some(true)) => {
                MatchResult::Loss
            }
            Some(false) => MatchResult::Draw,
            None => MatchResult::Draw,
        };
    }
    let puuid = string(me, "puuid").unwrap_or_default();
    let mut players = game["players"].as_array().cloned().unwrap_or_default();
    players.sort_by_key(|player| std::cmp::Reverse(number(&player["stats"], "score")));
    if players.first().and_then(|player| string(player, "puuid")) == Some(puuid) {
        MatchResult::Win
    } else {
        MatchResult::Loss
    }
}

fn round_count(game: &Value) -> u64 {
    let count = game["rounds"]
        .as_array()
        .map_or(0, |rounds| rounds.len() as u64);
    if count > 0 {
        return count;
    }
    game["teams"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|team| number(&team["rounds"], "won") + number(&team["rounds"], "lost"))
        .max()
        .unwrap_or(1)
        .max(1)
}

fn safe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}
fn number(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or_default()
}
fn ratio(a: u64, b: u64) -> f64 {
    if b == 0 {
        a as f64
    } else {
        a as f64 / b as f64
    }
}
fn relation_label(relation: Relation) -> &'static str {
    match relation {
        Relation::Together => "Party",
        Relation::Team => "Team",
        Relation::Enemy => "Enemy",
    }
}
fn relation_color(relation: Relation) -> Color32 {
    match relation {
        Relation::Together => Color32::from_rgb(236, 194, 91),
        Relation::Team => Color32::from_rgb(111, 206, 151),
        Relation::Enemy => Color32::from_rgb(243, 102, 117),
    }
}

fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(6.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.label(RichText::new(label).small().color(MUTED));
            ui.label(RichText::new(value).strong());
        });
}
