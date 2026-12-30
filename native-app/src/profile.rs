use crate::archive_page::{self, WeaponKills};
use crate::henrik::{ApiError, Henrik};
use eframe::egui::{self, Color32, RichText, Stroke};
use fastframe_ui::{picker_styles, Picker};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::{mpsc, Arc};
use std::thread;
use tokio::runtime::Runtime;

const CARD: Color32 = Color32::from_rgb(23, 28, 37);
const MUTED: Color32 = Color32::from_rgb(149, 158, 174);
const ACCENT: Color32 = Color32::from_rgb(239, 68, 88);

#[derive(Clone, Debug)]
pub struct ProfileIdentity {
    pub puuid: String,
    pub name: String,
    pub tag: String,
    pub region: String,
}

#[derive(Clone, Debug, Default)]
pub struct MatchSummary {
    pub games: u64,
    pub wins: u64,
    pub losses: u64,
    pub draws: u64,
    pub kills: u64,
    pub deaths: u64,
    pub assists: u64,
    pub headshots: u64,
    pub bodyshots: u64,
    pub legshots: u64,
    pub score: u64,
    pub damage: u64,
    pub rounds: u64,
}

impl MatchSummary {
    fn kd(&self) -> f64 {
        ratio(self.kills, self.deaths)
    }

    fn win_rate(&self) -> f64 {
        let decided = self.wins + self.losses + self.draws;
        ratio(self.wins, decided) * 100.0
    }

    fn kda(&self) -> f64 {
        ratio(self.kills + self.assists, self.deaths)
    }

    fn headshot_rate(&self) -> f64 {
        let shots = self.headshots + self.bodyshots + self.legshots;
        ratio(self.headshots, shots) * 100.0
    }

    fn acs(&self) -> f64 {
        ratio(self.score, self.rounds)
    }

    fn adr(&self) -> f64 {
        ratio(self.damage, self.rounds)
    }

    fn kills_per_round(&self) -> f64 {
        ratio(self.kills, self.rounds)
    }
}

#[derive(Clone, Debug, Default)]
pub struct RankSummary {
    pub tier: String,
    pub rr: Option<i64>,
    pub peak_tier: String,
    pub peak_rr: Option<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct ProfileSummary {
    pub rank: RankSummary,
    pub matches: MatchSummary,
    pub seasons: Vec<SeasonSummary>,
    pub top_agents: Vec<DistributionSummary>,
    pub top_maps: Vec<DistributionSummary>,
    pub recent_acts: Vec<ActSummary>,
    pub weapon_kills: Vec<WeaponKills>,
    /// At most 100 compact rating values, in the order returned by Henrik.
    pub rr_history: Vec<i64>,
}

#[derive(Clone, Debug, Default)]
pub struct SeasonSummary {
    pub id: String,
    pub short: String,
    pub stats: MatchSummary,
}

#[derive(Clone, Debug, Default)]
pub struct DistributionSummary {
    pub id: String,
    pub name: String,
    pub stats: MatchSummary,
}

#[derive(Clone, Debug, Default)]
pub struct ActSummary {
    pub short: String,
    pub tier: String,
    pub rr: i64,
    pub games: u64,
    pub wins: u64,
    pub win_tiers: Vec<String>,
}

enum LoadMessage {
    Loaded {
        request_id: u64,
        result: Result<ProfileSummary, String>,
    },
}

/// A compact profile view. The raw MMR/match response is aggregated on a worker and dropped there;
/// this component retains only a few counters and up to 100 RR-history values.
pub struct ProfileOverview {
    identity: Option<ProfileIdentity>,
    mode: String,
    loading: bool,
    error: Option<String>,
    summary: Option<ProfileSummary>,
    selected_season: Option<String>,
    tx: mpsc::Sender<LoadMessage>,
    rx: mpsc::Receiver<LoadMessage>,
    request_id: u64,
}

impl Default for ProfileOverview {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            identity: None,
            mode: "competitive".into(),
            loading: false,
            error: None,
            summary: None,
            selected_season: None,
            tx,
            rx,
            request_id: 0,
        }
    }
}

impl ProfileOverview {
    /// Starts (or refreshes) the summary request. Passing the global mode makes stored statistics
    /// agree with the match-list mode for every profile.
    pub fn load(
        &mut self,
        identity: ProfileIdentity,
        mode: impl Into<String>,
        henrik: Arc<Henrik>,
        runtime: Arc<Runtime>,
    ) {
        let mode = mode.into();
        if self
            .identity
            .as_ref()
            .is_some_and(|old| old.puuid == identity.puuid)
            && self.mode == mode
            && (self.loading || self.summary.is_some())
        {
            return;
        }
        self.identity = Some(identity.clone());
        self.mode = mode.clone();
        self.summary = None;
        self.selected_season = None;
        self.error = None;
        self.loading = true;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        let archive_root = std::env::var_os("APPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("ClutchBoard")
            .join("archive");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut result = runtime.block_on(fetch_summary(&identity, &mode, &henrik));
            if let Ok(summary) = &mut result {
                summary.weapon_kills =
                    archive_page::weapon_kills(&archive_root, &identity.puuid, &mode)
                        .unwrap_or_default();
            }
            let _ = tx.send(LoadMessage::Loaded { request_id, result });
        });
    }

    /// Draws the current compact summary and polls the worker channel without blocking.
    pub fn show(&mut self, ui: &mut egui::Ui, matches: &[Value], puuid: &str) {
        self.poll(ui.ctx());
        let Some(identity) = self.identity.as_ref() else {
            ui.label(
                RichText::new("Open a player profile to see ranked and season statistics.")
                    .color(MUTED),
            );
            return;
        };

        ui.heading(RichText::new(format!("{}#{}", identity.name, identity.tag)).size(26.0));
        ui.label(RichText::new(identity.region.to_uppercase()).color(MUTED));
        ui.add_space(18.0);

        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading profile summary…");
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(Color32::from_rgb(255, 112, 124), error);
        }
        if let Some(summary) = &self.summary {
            let mut selected = self.selected_season.clone().unwrap_or_default();
            let mut choices = vec![(String::new(), "All seasons".to_owned())];
            choices.extend(
                summary
                    .seasons
                    .iter()
                    .map(|season| (season.id.clone(), season.short.clone())),
            );
            ui.add(
                Picker::new("profile-season", &mut selected)
                    .items(choices)
                    .style(&picker_styles::Menu)
                    .width(190.0),
            );
            self.selected_season = if selected.is_empty() {
                None
            } else {
                Some(selected.clone())
            };
            let stats = self
                .selected_season
                .as_deref()
                .and_then(|id| summary.seasons.iter().find(|season| season.id == id))
                .map_or(&summary.matches, |season| &season.stats);
            ui.horizontal_wrapped(|ui| {
                metric_card(
                    ui,
                    "CURRENT RANK",
                    if summary.rank.tier.is_empty() {
                        "Unranked".into()
                    } else {
                        summary.rank.tier.clone()
                    },
                    summary
                        .rank
                        .rr
                        .map(|rr| format!("{rr} RR"))
                        .unwrap_or_default(),
                );
                metric_card(
                    ui,
                    "PEAK RANK",
                    if summary.rank.peak_tier.is_empty() {
                        "Unavailable".into()
                    } else {
                        summary.rank.peak_tier.clone()
                    },
                    summary
                        .rank
                        .peak_rr
                        .map(|rr| format!("{rr} RR"))
                        .unwrap_or_default(),
                );
                metric_card(
                    ui,
                    "MATCHES",
                    stats.games.to_string(),
                    format!("{} W · {} L · {} D", stats.wins, stats.losses, stats.draws),
                );
            });
            ui.add_space(16.0);
            ui.horizontal_wrapped(|ui| {
                metric_card(
                    ui,
                    "K / D",
                    format!("{:.2}", stats.kd()),
                    format!("{} / {} / {} KDA", stats.kills, stats.deaths, stats.assists),
                );
                metric_card(
                    ui,
                    "WIN RATE",
                    format!("{:.1}%", stats.win_rate()),
                    "selected match mode".into(),
                );
                metric_card(
                    ui,
                    "HEADSHOT",
                    format!("{:.1}%", stats.headshot_rate()),
                    format!("{} headshots", stats.headshots),
                );
                metric_card(
                    ui,
                    "ACS",
                    format!("{:.0}", stats.acs()),
                    format!("{} rounds", stats.rounds),
                );
                metric_card(
                    ui,
                    "KDA",
                    format!("{:.2}", stats.kda()),
                    "kills + assists / deaths".into(),
                );
                metric_card(
                    ui,
                    "ADR",
                    format!("{:.0}", stats.adr()),
                    "damage per round".into(),
                );
                metric_card(
                    ui,
                    "K / ROUND",
                    format!("{:.2}", stats.kills_per_round()),
                    "kills per round".into(),
                );
            });
            if !summary.recent_acts.is_empty() {
                ui.add_space(18.0);
                ui.label(
                    RichText::new("RECENT ACT RANKS")
                        .strong()
                        .size(12.0)
                        .color(MUTED),
                );
                egui::Frame::new()
                    .fill(CARD)
                    .corner_radius(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        for act in &summary.recent_acts {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&act.short).strong().size(12.0));
                                ui.label(&act.tier);
                                ui.label(RichText::new(format!("{} RR", act.rr)).color(MUTED));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let win_tiers = if act.win_tiers.is_empty() {
                                            String::new()
                                        } else {
                                            format!(" · {}", act.win_tiers.join(", "))
                                        };
                                        ui.label(
                                            RichText::new(format!(
                                                "{} games · {} wins{win_tiers}",
                                                act.games, act.wins,
                                            ))
                                            .color(MUTED)
                                            .size(11.0),
                                        );
                                    },
                                );
                            });
                        }
                    });
            }
            if !summary.seasons.is_empty() {
                ui.add_space(18.0);
                ui.label(
                    RichText::new("SEASON BREAKDOWN")
                        .strong()
                        .size(12.0)
                        .color(MUTED),
                );
                egui::Frame::new()
                    .fill(CARD)
                    .corner_radius(8.0)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        for season in summary.seasons.iter().take(4) {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&season.short).strong());
                                ui.label(format!("{} matches", season.stats.games));
                                ui.label(
                                    RichText::new(format!("{:.2} K/D", season.stats.kd()))
                                        .color(MUTED),
                                );
                                ui.label(
                                    RichText::new(format!("{:.0}% win", season.stats.win_rate()))
                                        .color(MUTED),
                                );
                            });
                        }
                    });
            }
            if !summary.top_agents.is_empty() || !summary.top_maps.is_empty() {
                ui.add_space(18.0);
                ui.horizontal_top(|ui| {
                    distribution_panel(ui, "AGENTS", &summary.top_agents);
                    distribution_panel(ui, "MAPS", &summary.top_maps);
                });
            }
            if !summary.weapon_kills.is_empty() {
                ui.add_space(18.0);
                ui.label(
                    RichText::new("TOP WEAPONS BY KILLS")
                        .strong()
                        .size(12.0)
                        .color(MUTED),
                );
                distribution_weapon_panel(ui, &summary.weapon_kills);
            }
            if !matches.is_empty() {
                ui.add_space(18.0);
                ui.label(
                    RichText::new("RECENT MATCHES")
                        .strong()
                        .size(12.0)
                        .color(MUTED),
                );
                for game in matches.iter().take(5) {
                    recent_match_row(ui, game, puuid);
                }
            }
            if !summary.rr_history.is_empty() {
                ui.add_space(22.0);
                ui.label(
                    RichText::new("RANK RATING HISTORY")
                        .strong()
                        .size(12.0)
                        .color(MUTED),
                );
                rr_chart(ui, &summary.rr_history);
            }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        match self.rx.try_recv() {
            Ok(LoadMessage::Loaded { request_id, result }) => match result {
                Ok(summary) if request_id == self.request_id => {
                    self.summary = Some(summary);
                    self.loading = false;
                    self.error = None;
                }
                Err(error) if request_id == self.request_id => {
                    self.loading = false;
                    self.error = Some(error);
                }
                _ => {}
            },
            Err(mpsc::TryRecvError::Empty) if self.loading => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(_) => {}
        }
    }
}

fn recent_match_row(ui: &mut egui::Ui, game: &Value, puuid: &str) {
    let map = game
        .pointer("/metadata/map/name")
        .and_then(Value::as_str)
        .unwrap_or("Unknown map");
    let queue = game
        .pointer("/metadata/queue/name")
        .and_then(Value::as_str)
        .or_else(|| game.pointer("/metadata/queue/id").and_then(Value::as_str))
        .unwrap_or("Match");
    let started = game
        .pointer("/metadata/started_at")
        .and_then(Value::as_str)
        .unwrap_or("Date unavailable");
    let player = game["players"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|player| player["puuid"].as_str() == Some(puuid));
    let kda = player.map_or_else(
        || "— / — / —".into(),
        |player| {
            let stats = &player["stats"];
            format!(
                "{} / {} / {}",
                stats["kills"].as_u64().unwrap_or(0),
                stats["deaths"].as_u64().unwrap_or(0),
                stats["assists"].as_u64().unwrap_or(0)
            )
        },
    );
    let team_id = player.and_then(|player| player["team_id"].as_str());
    let won = team_id
        .and_then(|team| {
            game["teams"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["team_id"].as_str() == Some(team))
        })
        .and_then(|team| team["won"].as_bool());
    let result = won.map_or("Result unavailable", |won| if won { "WIN" } else { "LOSS" });
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(6.0)
        .inner_margin(9.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("{map} · {queue}")).strong());
                    ui.label(RichText::new(started).color(MUTED).size(11.0));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(kda).strong());
                    ui.label(
                        RichText::new(result)
                            .color(if result == "WIN" {
                                Color32::from_rgb(90, 210, 140)
                            } else {
                                Color32::from_rgb(235, 95, 105)
                            })
                            .strong(),
                    );
                });
            });
        });
}

async fn fetch_summary(
    identity: &ProfileIdentity,
    mode: &str,
    henrik: &Henrik,
) -> Result<ProfileSummary, String> {
    let mmr = henrik
        .get(
            &[
                "v3".into(),
                "by-puuid".into(),
                "mmr".into(),
                identity.region.clone(),
                "pc".into(),
                identity.puuid.clone(),
            ],
            &[],
            Some(300),
            false,
        )
        .await
        .map_err(api_error)?;
    let mut matches = MatchSummary::default();
    let mut seasons = Vec::new();
    let mut agents = BTreeMap::new();
    let mut maps = BTreeMap::new();
    // Process fifty stored matches at a time. The API response is dropped each iteration, keeping
    // only scalar totals rather than an in-memory history array.
    for page in 1..=4 {
        let stored = henrik
            .get(
                &[
                    "v2".into(),
                    "by-puuid".into(),
                    "stored-matches".into(),
                    identity.region.clone(),
                    identity.puuid.clone(),
                ],
                &stored_query(mode, page),
                Some(300),
                false,
            )
            .await
            .map_err(api_error)?;
        let count = stored["data"].as_array().map_or(0, Vec::len);
        aggregate_stored_page(
            &mut matches,
            &mut seasons,
            &mut agents,
            &mut maps,
            &stored["data"],
        );
        if count < 50 {
            break;
        }
    }
    let history = henrik
        .get(
            &[
                "v2".into(),
                "by-puuid".into(),
                "stored-mmr-history".into(),
                identity.region.clone(),
                "pc".into(),
                identity.puuid.clone(),
            ],
            &[("page".into(), "1".into()), ("size".into(), "100".into())],
            Some(300),
            false,
        )
        .await
        .map_err(api_error)?;

    let rank = rank_summary(&mmr["data"]);
    let rr_history = history["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.pointer("/rr").and_then(Value::as_i64))
        .take(100)
        .collect();
    let recent_acts = mmr["data"]["seasonal"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|act| as_u64(&act["games"]) > 0)
        .map(|act| ActSummary {
            short: act
                .pointer("/season/short")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            tier: act
                .pointer("/end_tier/name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            rr: act["end_rr"].as_i64().unwrap_or_default(),
            games: as_u64(&act["games"]),
            wins: as_u64(&act["wins"]),
            win_tiers: act["act_wins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|tier| tier["name"].as_str().map(str::to_owned))
                .collect(),
        })
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take(8)
        .collect();
    Ok(ProfileSummary {
        rank,
        matches,
        seasons,
        top_agents: top_distributions(agents),
        top_maps: top_distributions(maps),
        recent_acts,
        weapon_kills: Vec::new(),
        rr_history,
    })
}

fn stored_query(mode: &str, page: usize) -> Vec<(String, String)> {
    let mut query = vec![
        ("page".into(), page.to_string()),
        ("size".into(), "50".into()),
    ];
    if !mode.is_empty() {
        query.push(("mode".into(), mode.to_owned()));
    }
    query
}

fn rank_summary(data: &Value) -> RankSummary {
    RankSummary {
        tier: data
            .pointer("/current/tier/name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        rr: data.pointer("/current/rr").and_then(Value::as_i64),
        peak_tier: data
            .pointer("/peak/tier/name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        peak_rr: data.pointer("/peak/rr").and_then(Value::as_i64),
    }
}

fn aggregate_stored_page(
    summary: &mut MatchSummary,
    seasons: &mut Vec<SeasonSummary>,
    agents: &mut BTreeMap<String, DistributionSummary>,
    maps: &mut BTreeMap<String, DistributionSummary>,
    data: &Value,
) {
    let Some(matches) = data.as_array() else {
        return;
    };
    for game in matches {
        add_stored_game(summary, game);
        let stats = &game["stats"];

        if let Some(id) = game.pointer("/meta/season/id").and_then(Value::as_str) {
            let short = game
                .pointer("/meta/season/short")
                .and_then(Value::as_str)
                .unwrap_or(id);
            let index = seasons
                .iter()
                .position(|season| season.id == id)
                .unwrap_or_else(|| {
                    seasons.push(SeasonSummary {
                        id: id.to_owned(),
                        short: short.to_owned(),
                        stats: MatchSummary::default(),
                    });
                    seasons.len() - 1
                });
            add_stored_game(&mut seasons[index].stats, game);
        }

        add_distribution(agents, &stats["character"], game);
        add_distribution(maps, &game["meta"]["map"], game);
    }
}

fn add_stored_game(summary: &mut MatchSummary, game: &Value) {
    let stats = &game["stats"];
    let teams = &game["teams"];
    summary.games += 1;
    summary.kills += as_u64(&stats["kills"]);
    summary.deaths += as_u64(&stats["deaths"]);
    summary.assists += as_u64(&stats["assists"]);
    summary.headshots += as_u64(&stats["shots"]["head"]);
    summary.bodyshots += as_u64(&stats["shots"]["body"]);
    summary.legshots += as_u64(&stats["shots"]["leg"]);
    summary.score += as_u64(&stats["score"]);
    summary.damage += as_u64(&stats["damage"]["made"]);
    let red = teams["red"].as_i64();
    let blue = teams["blue"].as_i64();
    if let (Some(red), Some(blue)) = (red, blue) {
        summary.rounds += (red + blue).max(0) as u64;
        let team = stats["team"].as_str().unwrap_or_default();
        let (us, them) = if team.eq_ignore_ascii_case("red") {
            (red, blue)
        } else {
            (blue, red)
        };
        if us > them {
            summary.wins += 1;
        } else if us < them {
            summary.losses += 1;
        } else {
            summary.draws += 1;
        }
    }
}

fn add_distribution(
    distributions: &mut BTreeMap<String, DistributionSummary>,
    reference: &Value,
    game: &Value,
) {
    let Some(id) = reference["id"].as_str() else {
        return;
    };
    let name = reference["name"].as_str().unwrap_or(id);
    let entry = distributions
        .entry(id.to_owned())
        .or_insert_with(|| DistributionSummary {
            id: id.to_owned(),
            name: name.to_owned(),
            stats: MatchSummary::default(),
        });
    add_stored_game(&mut entry.stats, game);
}

fn top_distributions(
    distributions: BTreeMap<String, DistributionSummary>,
) -> Vec<DistributionSummary> {
    let mut rows: Vec<_> = distributions.into_values().collect();
    rows.sort_by(|a, b| {
        b.stats
            .games
            .cmp(&a.stats.games)
            .then_with(|| a.name.cmp(&b.name))
    });
    rows
}

fn as_u64(value: &Value) -> u64 {
    value.as_u64().unwrap_or_default()
}

fn ratio(a: u64, b: u64) -> f64 {
    if b == 0 {
        a as f64
    } else {
        a as f64 / b as f64
    }
}

fn api_error(error: ApiError) -> String {
    format!("HenrikDev request failed: {error:?}")
}

fn metric_card(ui: &mut egui::Ui, label: &str, value: String, detail: String) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(8.0)
        .inner_margin(14.0)
        .show(ui, |ui| {
            ui.set_min_width(142.0);
            ui.label(RichText::new(label).strong().size(11.0).color(MUTED));
            ui.add_space(5.0);
            ui.label(RichText::new(value).strong().size(20.0));
            if !detail.is_empty() {
                ui.add_space(3.0);
                ui.label(RichText::new(detail).size(11.0).color(MUTED));
            }
        });
}

fn distribution_panel(ui: &mut egui::Ui, title: &str, rows: &[DistributionSummary]) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_min_width(220.0);
            ui.label(RichText::new(title).strong().size(12.0).color(MUTED));
            ui.add_space(6.0);
            for row in rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&row.name).strong())
                        .on_hover_text(&row.id);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} · {:.0}% · {:.2} K/D",
                                row.stats.games,
                                row.stats.win_rate(),
                                row.stats.kd()
                            ))
                            .color(MUTED)
                            .size(11.0),
                        );
                    });
                });
            }
        });
}

fn distribution_weapon_panel(ui: &mut egui::Ui, rows: &[WeaponKills]) {
    let max = rows.iter().map(|row| row.kills).max().unwrap_or(1).max(1) as f32;
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(8.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_min_width(300.0);
            for row in rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&row.name).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(row.kills.to_string()).color(MUTED));
                    });
                });
                ui.add(
                    egui::ProgressBar::new(row.kills as f32 / max)
                        .fill(ACCENT)
                        .show_percentage(),
                );
            }
        });
}

fn rr_chart(ui: &mut egui::Ui, values: &[i64]) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(720.0), 150.0),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(rect, 7.0, CARD);
    if values.len() < 2 {
        return;
    }
    let min = *values.iter().min().unwrap_or(&0) as f32;
    let max = *values.iter().max().unwrap_or(&0) as f32;
    let span = (max - min).max(1.0);
    let inset = 12.0;
    let points: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = rect.left()
                + inset
                + (rect.width() - inset * 2.0) * index as f32 / (values.len() - 1) as f32;
            let y = rect.bottom()
                - inset
                - (rect.height() - inset * 2.0) * (*value as f32 - min) / span;
            egui::pos2(x, y)
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, Stroke::new(2.0, ACCENT)));
    ui.painter().text(
        rect.left_top() + egui::vec2(12.0, 8.0),
        egui::Align2::LEFT_TOP,
        format!("{} RR", values.last().unwrap_or(&0)),
        egui::FontId::proportional(11.0),
        MUTED,
    );
}
