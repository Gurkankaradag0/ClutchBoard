use crate::henrik::Henrik;
use crate::riot_local::RiotLocal;
use eframe::egui::{self, Color32, RichText};
use fastframe_ui::Button;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;

const SURFACE: Color32 = Color32::from_rgb(23, 28, 37);
const MUTED: Color32 = Color32::from_rgb(149, 158, 174);
const GREEN: Color32 = Color32::from_rgb(111, 206, 151);
const RED: Color32 = Color32::from_rgb(243, 102, 117);
enum ResultMessage {
    Account(u64, Result<Option<Value>, String>),
    Live(u64, Result<Option<Value>, String>),
    Ranks(u64, HashMap<String, RankInfo>),
    Name {
        request_id: u64,
        puuid: String,
        result: Result<Option<Value>, String>,
    },
}

#[derive(Clone)]
struct RankInfo {
    tier: String,
    rr: Option<i64>,
}

/// Transient state for My Account and Live Match. Riot responses are fetched on worker threads;
/// the UI retains only the currently viewed account/match payload and explicitly revealed names.
pub struct LocalViews {
    tx: mpsc::Sender<ResultMessage>,
    rx: mpsc::Receiver<ResultMessage>,
    account: Option<Value>,
    account_error: Option<String>,
    account_loading: bool,
    live: Option<Value>,
    live_error: Option<String>,
    live_loading: bool,
    last_live_fetch: Option<Instant>,
    requested_target: Option<String>,
    request_id: u64,
    revealed: HashMap<String, (String, String)>,
    revealing: Vec<String>,
    ranks: HashMap<String, RankInfo>,
    ranks_loading: bool,
    ranks_loaded: bool,
}

impl Default for LocalViews {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            account: None,
            account_error: None,
            account_loading: false,
            live: None,
            live_error: None,
            live_loading: false,
            last_live_fetch: None,
            requested_target: None,
            request_id: 0,
            revealed: HashMap::new(),
            revealing: Vec::new(),
            ranks: HashMap::new(),
            ranks_loading: false,
            ranks_loaded: false,
        }
    }
}

impl LocalViews {
    pub fn new() -> Self {
        Self::default()
    }

    /// Drop view payloads when navigating away so match and loadout data do not linger in RAM.
    pub fn clear(&mut self) {
        self.request_id = self.request_id.wrapping_add(1);
        self.account = None;
        self.account_error = None;
        self.account_loading = false;
        self.live = None;
        self.live_error = None;
        self.live_loading = false;
        self.revealed.clear();
        self.revealing.clear();
        self.ranks.clear();
        self.ranks_loading = false;
        self.ranks_loaded = false;
        self.requested_target = None;
        self.last_live_fetch = None;
    }

    /// Draws the signed-in player's current equipped loadout. `tr` selects Turkish labels.
    pub fn show_account(
        &mut self,
        ui: &mut egui::Ui,
        riot: Arc<RiotLocal>,
        runtime: Arc<Runtime>,
        tr: bool,
    ) {
        self.poll(ui.ctx());
        if self.account.is_none() && self.account_error.is_none() && !self.account_loading {
            self.fetch_account(riot.clone(), runtime.clone());
        }

        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(if tr { "Hesabım" } else { "My Account" });
                ui.label(
                    RichText::new(if tr {
                        "Valorant istemcisinden salt okunur ekipman görünümü"
                    } else {
                        "Read-only equipped loadout from the Valorant client"
                    })
                    .color(MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.account_loading,
                        Button::new(if tr { "Yenile" } else { "Refresh" }),
                    )
                    .clicked()
                {
                    refresh = true;
                }
            });
        });
        if refresh {
            self.account = None;
            self.account_error = None;
            self.fetch_account(riot, runtime);
        }
        ui.add_space(18.0);

        if self.account_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if tr {
                    "Valorant istemcisi okunuyor…"
                } else {
                    "Reading the Valorant client…"
                });
            });
        }
        if let Some(error) = &self.account_error {
            error_panel(ui, error, tr);
        }
        let Some(account) = &self.account else {
            return;
        };
        if account.is_null() {
            not_running(ui, tr);
            return;
        }

        let name = account
            .get("name")
            .filter(|value| !value.is_null())
            .and_then(|value| {
                Some((
                    value.get("gameName")?.as_str()?,
                    value.get("tagLine")?.as_str()?,
                ))
            });
        let region = account.get("region").and_then(Value::as_str).unwrap_or("—");
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(name.map_or_else(
                    || if tr { "Oyuncu".into() } else { "Player".into() },
                    |(game, tag)| format!("{game}#{tag}"),
                ))
                .strong()
                .size(22.0),
            );
            ui.label(RichText::new(region.to_uppercase()).color(MUTED));
        });
        ui.add_space(14.0);

        let loadout = &account["loadout"];
        if loadout.is_null() {
            ui.label(if tr {
                "Ekipman verisi alınamadı."
            } else {
                "Loadout data is unavailable."
            });
            return;
        }
        draw_identity(ui, &loadout["Identity"], tr);
        ui.add_space(12.0);
        ui.heading(if tr {
            "Kuşanılmış silahlar"
        } else {
            "Equipped weapons"
        });
        let guns = loadout["Guns"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if guns.is_empty() {
            ui.label(
                RichText::new(if tr {
                    "Silah bulunamadı."
                } else {
                    "No weapons found."
                })
                .color(MUTED),
            );
        }
        egui::Grid::new("native-account-guns")
            .num_columns(3)
            .spacing([10.0, 10.0])
            .show(ui, |ui| {
                for (index, gun) in guns.iter().enumerate() {
                    let id = text(gun, "ID").unwrap_or("—");
                    let skin = text(gun, "SkinID").unwrap_or_else(|| {
                        if tr {
                            "Varsayılan görünüm"
                        } else {
                            "Default skin"
                        }
                    });
                    egui::Frame::new()
                        .fill(SURFACE)
                        .corner_radius(6.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_min_width(190.0);
                            ui.label(RichText::new(weapon_name(id)).strong());
                            ui.label(RichText::new(skin).small().color(MUTED));
                            if let Some(chroma) = text(gun, "ChromaID") {
                                ui.label(
                                    RichText::new(format!("Chroma {chroma}"))
                                        .small()
                                        .color(MUTED),
                                );
                            }
                            if let Some(buddy) = text(gun, "CharmLevelID") {
                                ui.label(
                                    RichText::new(format!("Buddy {buddy}")).small().color(MUTED),
                                );
                            }
                        });
                    if index % 3 == 2 {
                        ui.end_row();
                    }
                }
            });
        ui.add_space(14.0);
        let expressions = loadout["ActiveExpressions"]
            .as_array()
            .map(Vec::as_slice)
            .or_else(|| loadout["Sprays"].as_array().map(Vec::as_slice))
            .unwrap_or_default();
        if !expressions.is_empty() {
            ui.heading(if tr { "İfadeler" } else { "Expressions" });
            ui.horizontal_wrapped(|ui| {
                for expression in expressions.iter().take(12) {
                    let id = text(expression, "AssetID")
                        .or_else(|| text(expression, "SprayID"))
                        .unwrap_or("—");
                    ui.label(
                        RichText::new(format!("{} · {id}", expression_kind(expression)))
                            .color(MUTED),
                    );
                }
            });
        }
    }

    /// Draws a current match. It fetches when opened or when `target` changes; refresh is manual.
    pub fn show_live(
        &mut self,
        ui: &mut egui::Ui,
        riot: Arc<RiotLocal>,
        runtime: Arc<Runtime>,
        henrik: Arc<Henrik>,
        target: Option<&str>,
        tr: bool,
    ) {
        self.poll(ui.ctx());
        let target_owned = target.map(str::to_owned);
        if self.requested_target != target_owned {
            self.clear();
            self.live = None;
            self.live_error = None;
            self.requested_target = target_owned.clone();
            self.last_live_fetch = None;
        }
        if self.last_live_fetch.is_none() && !self.live_loading {
            self.fetch_live(riot.clone(), runtime.clone(), target_owned.clone());
        }

        let mut refresh = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(if tr { "Canlı Maç" } else { "Live Match" });
                ui.label(
                    RichText::new(if tr {
                        "Yalnızca görüntüleme · elle yenilenir"
                    } else {
                        "Read only · manual refresh"
                    })
                    .color(MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        !self.live_loading,
                        Button::new(if tr { "Yenile" } else { "Refresh" }),
                    )
                    .clicked()
                {
                    refresh = true;
                }
            });
        });
        if refresh {
            self.last_live_fetch = None;
            self.fetch_live(riot.clone(), runtime.clone(), target_owned);
        }

        if self.live_loading && self.live.is_none() {
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if tr {
                    "Maç kontrol ediliyor…"
                } else {
                    "Checking for a match…"
                });
            });
            return;
        }
        if let Some(error) = &self.live_error {
            error_panel(ui, error, tr);
            return;
        }
        if !self.ranks_loading && !self.ranks_loaded {
            if let Some(payload) = self.live.as_ref().filter(|payload| !payload.is_null()) {
                let region = text(payload, "region").unwrap_or("eu").to_owned();
                let puuids: Vec<String> = payload["match"]["Players"]
                    .as_array()
                    .or_else(|| {
                        payload
                            .pointer("/match/AllyTeam/Players")
                            .and_then(Value::as_array)
                    })
                    .into_iter()
                    .flatten()
                    .filter_map(|player| text(player, "Subject").map(str::to_owned))
                    .collect();
                self.fetch_ranks(region, puuids, henrik.clone(), runtime.clone());
            }
        }
        let Some(live) = self.live.as_ref() else {
            not_running(ui, tr);
            return;
        };
        if live.is_null() {
            ui.add_space(15.0);
            ui.label(
                RichText::new(if tr {
                    "Şu anda etkin bir maç yok."
                } else {
                    "There is no active match right now."
                })
                .strong()
                .size(18.0),
            );
            return;
        }

        let phase = text(live, "phase").unwrap_or("core-game");
        let map = text(&live["match"], "MapID").unwrap_or("Map unavailable");
        let queue = text(&live["match"], "QueueID")
            .or_else(|| text(&live["match"], "ModeID"))
            .unwrap_or("Match");
        ui.add_space(12.0);
        ui.label(
            RichText::new(format!(
                "{} · {queue} · {map}",
                if phase == "pregame" {
                    if tr {
                        "Seçim aşaması"
                    } else {
                        "Agent select"
                    }
                } else if tr {
                    "Maç başladı"
                } else {
                    "In game"
                }
            ))
            .strong()
            .size(19.0),
        );
        let players = live["match"]["Players"]
            .as_array()
            .or_else(|| {
                live.pointer("/match/AllyTeam/Players")
                    .and_then(Value::as_array)
            })
            .map(Vec::as_slice)
            .unwrap_or_default();
        let target_puuid = text(&live, "target").or_else(|| text(&live, "puuid"));
        let own_team = players
            .iter()
            .find(|player| text(player, "Subject") == target_puuid)
            .and_then(|player| text(player, "TeamID"));
        let names: HashMap<&str, &Value> = live["names"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|value| Some((text(value, "Subject")?, value)))
            .collect();
        let loadouts = live["loadouts"]["Loadouts"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut teams: Vec<&str> = players.iter().filter_map(|p| text(p, "TeamID")).collect();
        teams.sort_unstable();
        teams.dedup();
        teams.sort_by_key(|team| usize::from(Some(*team) != own_team));
        if teams.is_empty() {
            teams.push("");
        }
        let mut requested_reveals = Vec::new();
        for team in teams {
            let is_own = Some(team) == own_team;
            ui.add_space(14.0);
            ui.label(
                RichText::new(if is_own {
                    if tr {
                        "Müttefikler"
                    } else {
                        "Allies"
                    }
                } else if tr {
                    "Rakipler"
                } else {
                    "Enemies"
                })
                .strong()
                .color(if is_own { GREEN } else { RED }),
            );
            for player in players
                .iter()
                .filter(|player| text(player, "TeamID").unwrap_or("") == team)
            {
                if let Some(puuid) = draw_live_player(
                    ui,
                    player,
                    &live,
                    &names,
                    loadouts,
                    &self.revealed,
                    &self.revealing,
                    self.ranks.get(text(player, "Subject").unwrap_or("")),
                    tr,
                ) {
                    requested_reveals.push(puuid);
                }
            }
        }
        for puuid in requested_reveals {
            self.request_reveal(&puuid, riot.clone(), runtime.clone());
        }
    }

    fn fetch_account(&mut self, riot: Arc<RiotLocal>, runtime: Arc<Runtime>) {
        self.account_loading = true;
        self.account_error = None;
        let request_id = self.request_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = runtime.block_on(async { riot.my_loadout().await });
            let _ = tx.send(ResultMessage::Account(request_id, result));
        });
    }

    fn fetch_live(&mut self, riot: Arc<RiotLocal>, runtime: Arc<Runtime>, target: Option<String>) {
        self.live_loading = true;
        self.live_error = None;
        self.ranks.clear();
        self.ranks_loading = false;
        self.ranks_loaded = false;
        self.last_live_fetch = Some(Instant::now());
        let request_id = self.request_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = runtime.block_on(riot.live_match(target));
            let _ = tx.send(ResultMessage::Live(request_id, result));
        });
    }

    fn fetch_ranks(
        &mut self,
        region: String,
        puuids: Vec<String>,
        henrik: Arc<Henrik>,
        runtime: Arc<Runtime>,
    ) {
        self.ranks_loading = true;
        let request_id = self.request_id;
        let tx = self.tx.clone();
        thread::spawn(move || {
            let ranks = runtime.block_on(async move {
                let mut ranks = HashMap::new();
                for puuid in puuids {
                    let Ok(value) = henrik
                        .get(
                            &[
                                "v3".into(),
                                "by-puuid".into(),
                                "mmr".into(),
                                region.clone(),
                                "pc".into(),
                                puuid.clone(),
                            ],
                            &[],
                            Some(300),
                            false,
                        )
                        .await
                    else {
                        continue;
                    };
                    let current = &value["data"]["current"];
                    ranks.insert(
                        puuid,
                        RankInfo {
                            tier: current
                                .pointer("/tier/name")
                                .and_then(Value::as_str)
                                .unwrap_or("Unranked")
                                .to_owned(),
                            rr: current.get("rr").and_then(Value::as_i64),
                        },
                    );
                }
                ranks
            });
            let _ = tx.send(ResultMessage::Ranks(request_id, ranks));
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let mut received = false;
        while let Ok(message) = self.rx.try_recv() {
            received = true;
            match message {
                ResultMessage::Account(request_id, result) if request_id == self.request_id => {
                    self.account_loading = false;
                    match result {
                        Ok(Some(loadout)) => self.account = Some(loadout),
                        Ok(None) => self.account = Some(Value::Null),
                        Err(error) => self.account_error = Some(error),
                    }
                }
                ResultMessage::Live(request_id, result) if request_id == self.request_id => {
                    self.live_loading = false;
                    match result {
                        Ok(value) => self.live = Some(value.unwrap_or(Value::Null)),
                        Err(error) => self.live_error = Some(error),
                    }
                }
                ResultMessage::Ranks(request_id, ranks) if request_id == self.request_id => {
                    self.ranks_loading = false;
                    self.ranks_loaded = true;
                    self.ranks = ranks;
                }
                ResultMessage::Name {
                    request_id,
                    puuid,
                    result,
                } if request_id == self.request_id => {
                    self.revealing.retain(|id| id != &puuid);
                    if let Ok(Some(value)) = result {
                        if let (Some(name), Some(tag)) =
                            (text(&value, "GameName"), text(&value, "TagLine"))
                        {
                            self.revealed
                                .insert(puuid, (name.to_owned(), tag.to_owned()));
                        }
                    }
                }
                ResultMessage::Account(_, _)
                | ResultMessage::Live(_, _)
                | ResultMessage::Ranks(_, _)
                | ResultMessage::Name { .. } => {}
            }
        }
        if !received && (self.account_loading || self.live_loading || !self.revealing.is_empty()) {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
        if self.live_loading {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
    }

    fn request_reveal(&mut self, puuid: &str, riot: Arc<RiotLocal>, runtime: Arc<Runtime>) {
        if self.revealed.contains_key(puuid) || self.revealing.iter().any(|id| id == puuid) {
            return;
        }
        self.revealing.push(puuid.to_owned());
        let request_id = self.request_id;
        let tx = self.tx.clone();
        let id = puuid.to_owned();
        thread::spawn(move || {
            let result = runtime.block_on(riot.name(&id));
            let _ = tx.send(ResultMessage::Name {
                request_id,
                puuid: id,
                result,
            });
        });
    }
}

fn draw_live_player(
    ui: &mut egui::Ui,
    player: &Value,
    live: &Value,
    names: &HashMap<&str, &Value>,
    loadouts: &[Value],
    revealed: &HashMap<String, (String, String)>,
    revealing: &[String],
    rank: Option<&RankInfo>,
    tr: bool,
) -> Option<String> {
    let id = text(player, "Subject").unwrap_or("");
    let identity = &player["PlayerIdentity"];
    let is_me = id
        == text(&live, "target")
            .or_else(|| text(&live, "puuid"))
            .unwrap_or("");
    let hidden = identity["Incognito"].as_bool().unwrap_or(false) && !is_me;
    let revealed_name = revealed.get(id);
    let name_value = names.get(id).copied();
    let display_name = if hidden {
        revealed_name.map(|(name, tag)| format!("{name}#{tag}"))
    } else {
        name_value.and_then(|value| {
            Some(format!(
                "{}#{}",
                text(value, "GameName")?,
                text(value, "TagLine")?
            ))
        })
    };
    let character = text(player, "CharacterID").unwrap_or("Unknown agent");
    let loadout = loadouts.iter().find(|entry| {
        if entry.get("Loadout").is_some() {
            text(&entry["Loadout"], "Subject") == Some(id)
        } else {
            text(entry, "Subject") == Some(id)
        }
    });
    let mut reveal_clicked = false;
    egui::Frame::new()
        .fill(if is_me {
            Color32::from_rgb(35, 45, 60)
        } else {
            SURFACE
        })
        .corner_radius(6.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(character).strong());
                ui.label(
                    RichText::new(display_name.unwrap_or_else(|| {
                        if hidden {
                            if tr {
                                "Gizli".into()
                            } else {
                                "Hidden".into()
                            }
                        } else {
                            "—".into()
                        }
                    }))
                    .color(if hidden && revealed_name.is_none() {
                        MUTED
                    } else {
                        Color32::WHITE
                    }),
                );
                if hidden && revealed_name.is_none() {
                    if ui
                        .add_enabled(
                            !revealing.iter().any(|value| value == id),
                            Button::new(if revealing.iter().any(|value| value == id) {
                                "…"
                            } else if tr {
                                "Adı göster"
                            } else {
                                "Reveal name"
                            }),
                        )
                        .clicked()
                    {
                        reveal_clicked = true;
                    }
                }
                if let Some(rank) = rank {
                    ui.label(
                        RichText::new(format!(
                            "{}{}",
                            rank.tier,
                            rank.rr.map_or(String::new(), |rr| format!(" · {rr} RR"))
                        ))
                        .small()
                        .color(MUTED),
                    );
                } else {
                    ui.label(RichText::new("—").small().color(MUTED));
                }
                if let Some(loadout) = loadout {
                    let l = loadout.get("Loadout").unwrap_or(loadout);
                    let guns = l["Items"]
                        .as_object()
                        .map(|o| o.keys().take(4).cloned().collect::<Vec<_>>())
                        .unwrap_or_default();
                    if !guns.is_empty() {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                RichText::new(
                                    guns.into_iter()
                                        .map(|id| weapon_name(&id).to_owned())
                                        .collect::<Vec<_>>()
                                        .join(" · "),
                                )
                                .small()
                                .color(MUTED),
                            );
                        });
                    }
                }
            });
        });
    reveal_clicked.then(|| id.to_owned())
}

fn draw_identity(ui: &mut egui::Ui, identity: &Value, tr: bool) {
    if identity.is_null() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        if let Some(level) = identity["AccountLevel"].as_u64() {
            ui.label(
                RichText::new(format!("{} {level}", if tr { "Seviye" } else { "Level" }))
                    .color(MUTED),
            );
        }
        if let Some(title) = text(identity, "PlayerTitleID") {
            ui.label(
                RichText::new(format!("{} {title}", if tr { "Unvan" } else { "Title" }))
                    .color(MUTED),
            );
        }
        if let Some(card) = text(identity, "PlayerCardID") {
            ui.label(
                RichText::new(format!("{} {card}", if tr { "Kart" } else { "Card" })).color(MUTED),
            );
        }
    });
}

fn not_running(ui: &mut egui::Ui, tr: bool) {
    ui.add_space(24.0);
    ui.label(
        RichText::new(if tr {
            "Valorant açık değil."
        } else {
            "Valorant is not running."
        })
        .strong()
        .size(22.0),
    );
    ui.label(
        RichText::new(if tr {
            "Riot Client ve Valorant açıldığında bu görünüm otomatik yenilenir."
        } else {
            "This view refreshes when Riot Client and Valorant are open."
        })
        .color(MUTED),
    );
}

fn error_panel(ui: &mut egui::Ui, error: &str, tr: bool) {
    egui::Frame::new()
        .fill(Color32::from_rgb(65, 31, 40))
        .corner_radius(7.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.label(
                RichText::new(if tr {
                    "Yerel Riot istemcisi okunamadı"
                } else {
                    "Could not read the local Riot client"
                })
                .strong()
                .color(RED),
            );
            ui.label(RichText::new(error).small().color(MUTED));
        });
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
}

fn weapon_name(id: &str) -> &str {
    match id.to_ascii_lowercase().as_str() {
        "9c82e19d-4575-0200-1a81-3eacf00cf872" => "Vandal",
        "ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a" => "Phantom",
        "a03b24d3-4319-996d-0f8c-94bbfba1dfc7" => "Operator",
        "e336c6b8-418d-9340-d77f-7a9e4cfe0702" => "Sheriff",
        "29a0cfab-485b-f5d5-779a-b59f85e204a8" => "Classic",
        "f7e1b454-4ad4-1063-ec0a-159e56b58941" => "Ghost",
        "1baa85b4-4c70-1284-64bb-6481dfc3bb4e" => "Spectre",
        "910be174-449b-c412-ab22-d0873436b21b" => "Odin",
        _ => id,
    }
}

fn expression_kind(value: &Value) -> &'static str {
    if text(value, "TypeID").is_some() {
        "Expression"
    } else {
        "Spray"
    }
}
