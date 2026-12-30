use crate::friends::FriendsView;
use crate::henrik::Henrik;
use crate::local_views::LocalViews;
use crate::riot_local::RiotLocal;
use eframe::egui::{self, ViewportBuilder, ViewportId};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tokio::runtime::Runtime;

const KEY: &str = "native-overlays.json";

pub struct OverlayPanels {
    root: PathBuf,
    loadout: Arc<AtomicBool>,
    live: Arc<AtomicBool>,
    chat: Arc<AtomicBool>,
    mouse_passthrough: Arc<AtomicBool>,
    career_target: Arc<Mutex<Option<String>>>,
    career_state: Arc<Mutex<CareerView>>,
    career_tx: std::sync::mpsc::Sender<String>,
    career_rx: std::sync::mpsc::Receiver<String>,
    account_state: Arc<Mutex<LocalViews>>,
    live_state: Arc<Mutex<LocalViews>>,
    chat_state: Arc<Mutex<FriendsView>>,
}

impl OverlayPanels {
    pub fn new(root: &Path) -> Self {
        let saved = std::fs::read(root.join(KEY))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .unwrap_or(Value::Null);
        let (career_tx, career_rx) = std::sync::mpsc::channel();
        Self {
            root: root.to_path_buf(),
            loadout: Arc::new(AtomicBool::new(saved["loadout"].as_bool().unwrap_or(false))),
            live: Arc::new(AtomicBool::new(saved["live"].as_bool().unwrap_or(false))),
            chat: Arc::new(AtomicBool::new(saved["chat"].as_bool().unwrap_or(false))),
            mouse_passthrough: Arc::new(AtomicBool::new(
                saved["mousePassthrough"].as_bool().unwrap_or(false),
            )),
            career_target: Arc::new(Mutex::new(None)),
            career_state: Arc::new(Mutex::new(CareerView::default())),
            career_tx,
            career_rx,
            account_state: Arc::new(Mutex::new(LocalViews::new())),
            live_state: Arc::new(Mutex::new(LocalViews::new())),
            chat_state: Arc::new(Mutex::new(FriendsView::default())),
        }
    }

    pub fn show_controls(&mut self, ui: &mut egui::Ui) {
        ui.heading("Native overlay panels");
        ui.label("Independent always-on-top windows. Drag them to place over the game.");
        ui.add_space(12.0);
        let mut loadout = self.loadout.load(Ordering::Relaxed);
        if ui.checkbox(&mut loadout, "My Account loadout").changed() {
            self.loadout.store(loadout, Ordering::Relaxed);
            if !loadout {
                if let Ok(mut state) = self.account_state.lock() {
                    state.clear();
                }
            }
            self.persist();
        }
        let mut live = self.live.load(Ordering::Relaxed);
        if ui.checkbox(&mut live, "Live Match").changed() {
            self.live.store(live, Ordering::Relaxed);
            if !live {
                if let Ok(mut state) = self.live_state.lock() {
                    state.clear();
                }
            }
            self.persist();
        }
        let mut chat = self.chat.load(Ordering::Relaxed);
        if ui
            .checkbox(&mut chat, "Friends & direct messages")
            .changed()
        {
            self.chat.store(chat, Ordering::Relaxed);
            if !chat {
                if let Ok(mut state) = self.chat_state.lock() {
                    state.clear();
                }
            }
            self.persist();
        }
        ui.add_space(8.0);
        let mut passthrough = self.mouse_passthrough.load(Ordering::Relaxed);
        if ui
            .checkbox(
                &mut passthrough,
                "Click-through (overlay clicks go to the game)",
            )
            .changed()
        {
            self.mouse_passthrough.store(passthrough, Ordering::Relaxed);
            self.persist();
        }
        ui.label("Ctrl+Shift+F10 toggles click-through while overlays are active.");
        ui.label("Hotkeys: Ctrl+Shift+F7 loadout · F8 live match · F9 friends/chat. Close a panel or uncheck it to release its data.");
    }

    pub fn open_career(&self, puuid: String) {
        if puuid.is_empty() {
            return;
        }
        let _ = self.career_tx.send(puuid);
    }

    #[cfg(windows)]
    pub fn register_hotkeys(&self) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            RegisterHotKey, MOD_CONTROL, MOD_SHIFT, VK_F10, VK_F7, VK_F8, VK_F9,
        };
        unsafe {
            let modifiers = MOD_CONTROL | MOD_SHIFT;
            let _ = RegisterHotKey(std::ptr::null_mut(), 1, modifiers, VK_F7 as u32);
            let _ = RegisterHotKey(std::ptr::null_mut(), 2, modifiers, VK_F8 as u32);
            let _ = RegisterHotKey(std::ptr::null_mut(), 3, modifiers, VK_F9 as u32);
            let _ = RegisterHotKey(std::ptr::null_mut(), 4, modifiers, VK_F10 as u32);
        }
    }

    #[cfg(windows)]
    pub fn poll_hotkeys(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            PeekMessageW, MSG, PM_REMOVE, WM_HOTKEY,
        };
        loop {
            let mut message: MSG = unsafe { std::mem::zeroed() };
            let found = unsafe {
                PeekMessageW(
                    &mut message,
                    std::ptr::null_mut(),
                    WM_HOTKEY,
                    WM_HOTKEY,
                    PM_REMOVE,
                )
            };
            if found == 0 {
                break;
            }
            self.toggle_hotkey(message.wParam as i32);
        }
    }

    #[cfg(windows)]
    fn toggle_hotkey(&self, id: i32) {
        if id == 4 {
            self.mouse_passthrough.fetch_xor(true, Ordering::Relaxed);
            self.persist();
            return;
        }
        let active = match id {
            1 => &self.loadout,
            2 => &self.live,
            3 => &self.chat,
            _ => return,
        };
        let now_active = !active.load(Ordering::Relaxed);
        active.store(now_active, Ordering::Relaxed);
        if !now_active {
            match id {
                1 => {
                    if let Ok(mut state) = self.account_state.lock() {
                        state.clear();
                    }
                }
                2 => {
                    if let Ok(mut state) = self.live_state.lock() {
                        state.clear();
                    }
                }
                3 => {
                    if let Ok(mut state) = self.chat_state.lock() {
                        state.clear();
                    }
                }
                _ => {}
            }
        }
        self.persist();
    }

    pub fn show_viewports(
        &self,
        ctx: &egui::Context,
        riot: Arc<RiotLocal>,
        runtime: Arc<Runtime>,
        henrik: Arc<Henrik>,
        tr: bool,
    ) {
        while let Ok(puuid) = self.career_rx.try_recv() {
            if let Ok(mut target) = self.career_target.lock() {
                if target.as_deref() != Some(&puuid) {
                    *target = Some(puuid);
                    if let Ok(mut state) = self.career_state.lock() {
                        state.reset();
                    }
                }
            }
        }
        if self.loadout.load(Ordering::Relaxed) {
            let active = self.loadout.clone();
            let state = self.account_state.clone();
            let riot = riot.clone();
            let runtime = runtime.clone();
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("clutchboard-native-loadout-overlay"),
                overlay_builder(
                    "ClutchBoard · My Account",
                    [410.0, 520.0],
                    self.mouse_passthrough.load(Ordering::Relaxed),
                ),
                move |ui, _| {
                    if ui.ctx().input(|input| input.viewport().close_requested()) {
                        active.store(false, Ordering::Relaxed);
                        if let Ok(mut state) = state.lock() {
                            state.clear();
                        }
                        return;
                    }
                    if let Ok(mut state) = state.lock() {
                        state.show_account(ui, riot.clone(), runtime.clone(), tr);
                    }
                },
            );
        }
        if self.live.load(Ordering::Relaxed) {
            let active = self.live.clone();
            let state = self.live_state.clone();
            let riot = riot.clone();
            let runtime = runtime.clone();
            let henrik = henrik.clone();
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("clutchboard-native-live-overlay"),
                overlay_builder(
                    "ClutchBoard · Live Match",
                    [500.0, 640.0],
                    self.mouse_passthrough.load(Ordering::Relaxed),
                ),
                move |ui, _| {
                    if ui.ctx().input(|input| input.viewport().close_requested()) {
                        active.store(false, Ordering::Relaxed);
                        if let Ok(mut state) = state.lock() {
                            state.clear();
                        }
                        return;
                    }
                    if let Ok(mut state) = state.lock() {
                        state.show_live(
                            ui,
                            riot.clone(),
                            runtime.clone(),
                            henrik.clone(),
                            None,
                            tr,
                        );
                    }
                },
            );
        }
        if self.chat.load(Ordering::Relaxed) {
            let active = self.chat.clone();
            let state = self.chat_state.clone();
            let riot = riot.clone();
            let runtime = runtime.clone();
            let career_tx = self.career_tx.clone();
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("clutchboard-native-chat-overlay"),
                overlay_builder(
                    "ClutchBoard · Friends",
                    [620.0, 520.0],
                    self.mouse_passthrough.load(Ordering::Relaxed),
                ),
                move |ui, _| {
                    if ui.ctx().input(|input| input.viewport().close_requested()) {
                        active.store(false, Ordering::Relaxed);
                        if let Ok(mut state) = state.lock() {
                            state.clear();
                        }
                        return;
                    }
                    if let Ok(mut state) = state.lock() {
                        if let Some(puuid) = state.show(ui, riot.clone(), runtime.clone()) {
                            let _ = career_tx.send(puuid);
                        }
                    }
                },
            );
        }
        let target = self
            .career_target
            .lock()
            .ok()
            .and_then(|target| target.clone());
        if let Some(puuid) = target {
            let target_state = self.career_target.clone();
            let state = self.career_state.clone();
            let henrik = henrik.clone();
            let runtime = runtime.clone();
            ctx.show_viewport_deferred(
                ViewportId::from_hash_of("clutchboard-native-career-overlay"),
                overlay_builder(
                    "ClutchBoard · Career",
                    [560.0, 650.0],
                    self.mouse_passthrough.load(Ordering::Relaxed),
                ),
                move |ui, _| {
                    if ui.ctx().input(|input| input.viewport().close_requested()) {
                        if let Ok(mut target) = target_state.lock() {
                            *target = None;
                        }
                        if let Ok(mut state) = state.lock() {
                            state.reset();
                        }
                        return;
                    }
                    if let Ok(mut state) = state.lock() {
                        state.show(ui, &puuid, henrik.clone(), runtime.clone());
                    }
                },
            );
        }
    }

    fn persist(&self) {
        let value = json!({
            "loadout": self.loadout.load(Ordering::Relaxed),
            "live": self.live.load(Ordering::Relaxed),
            "chat": self.chat.load(Ordering::Relaxed),
            "mousePassthrough": self.mouse_passthrough.load(Ordering::Relaxed),
        });
        if let Ok(bytes) = serde_json::to_vec_pretty(&value) {
            let _ = std::fs::create_dir_all(&self.root);
            let _ = std::fs::write(self.root.join(KEY), bytes);
        }
    }
}

#[derive(Default)]
struct CareerView {
    loading: bool,
    requested: Option<String>,
    account: Option<Value>,
    mmr: Option<Value>,
    matches: Vec<Value>,
    error: Option<String>,
    tx: Option<std::sync::mpsc::Sender<CareerResult>>,
    rx: Option<std::sync::mpsc::Receiver<CareerResult>>,
}

struct CareerResult {
    account: Result<Value, String>,
    mmr: Result<Value, String>,
    matches: Result<Value, String>,
}

impl CareerView {
    fn reset(&mut self) {
        *self = Self::default();
    }

    fn show(&mut self, ui: &mut egui::Ui, puuid: &str, henrik: Arc<Henrik>, runtime: Arc<Runtime>) {
        self.poll();
        if self.requested.as_deref() != Some(puuid) && !self.loading {
            self.load(puuid.to_owned(), henrik, runtime);
        }
        ui.heading("Player career");
        if self.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Loading account, rank and recent matches…");
            });
        }
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::from_rgb(243, 102, 117), error);
        }
        if self.account.is_some() && self.mmr.is_none() {
            ui.colored_label(
                egui::Color32::from_rgb(255, 196, 90),
                "Rank data is unavailable for this account.",
            );
        }
        if let Some(account) = &self.account {
            let data = &account["data"];
            let name = data["name"].as_str().unwrap_or("Unknown");
            let tag = data["tag"].as_str().unwrap_or_default();
            ui.label(
                egui::RichText::new(format!("{name}#{tag}"))
                    .strong()
                    .size(22.0),
            );
            ui.label(format!(
                "{} · Level {}",
                data["region"]
                    .as_str()
                    .unwrap_or("Unknown region")
                    .to_uppercase(),
                data["account_level"].as_u64().unwrap_or_default()
            ));
            if let Some(mmr) = &self.mmr {
                let current = &mmr["data"]["current"];
                let peak = &mmr["data"]["peak"];
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "Current: {} · {} RR",
                        current["tier"]["name"].as_str().unwrap_or("Unranked"),
                        current["rr"].as_i64().unwrap_or_default()
                    ));
                    ui.separator();
                    ui.label(format!(
                        "Peak: {}",
                        peak["tier"]["name"].as_str().unwrap_or("Unavailable")
                    ));
                });
            }
            ui.separator();
            ui.label(egui::RichText::new("RECENT MATCHES").strong().size(12.0));
            if self.matches.is_empty() && !self.loading {
                ui.label("No recent matches found.");
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                for game in &self.matches {
                    career_match_row(ui, game, puuid);
                }
            });
        }
    }

    fn load(&mut self, puuid: String, henrik: Arc<Henrik>, runtime: Arc<Runtime>) {
        self.reset();
        self.loading = true;
        self.requested = Some(puuid.clone());
        let (tx, rx) = std::sync::mpsc::channel();
        self.tx = Some(tx.clone());
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let result = runtime.block_on(async {
                let account = henrik
                    .get(
                        &[
                            "v2".into(),
                            "by-puuid".into(),
                            "account".into(),
                            puuid.clone(),
                        ],
                        &[],
                        Some(7 * 86400),
                        false,
                    )
                    .await
                    .map_err(|error| format!("HenrikDev request failed: {error:?}"));
                let region = account
                    .as_ref()
                    .ok()
                    .and_then(|v| v.pointer("/data/region"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let mmr = if region.is_empty() {
                    Err("Could not determine the player's region.".into())
                } else {
                    henrik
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
                        .map_err(|error| format!("HenrikDev request failed: {error:?}"))
                };
                let matches = if region.is_empty() {
                    Err("Could not determine the player's region.".into())
                } else {
                    henrik
                        .get(
                            &[
                                "v4".into(),
                                "by-puuid".into(),
                                "matches".into(),
                                region,
                                "pc".into(),
                                puuid.clone(),
                            ],
                            &[("size".into(), "10".into()), ("start".into(), "0".into())],
                            Some(300),
                            false,
                        )
                        .await
                        .map_err(|error| format!("HenrikDev request failed: {error:?}"))
                };
                CareerResult {
                    account,
                    mmr,
                    matches,
                }
            });
            let _ = tx.send(result);
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.rx else {
            return;
        };
        let Ok(result) = rx.try_recv() else {
            return;
        };
        self.loading = false;
        self.error = result.account.as_ref().err().cloned();
        self.account = result.account.ok();
        self.mmr = result.mmr.ok();
        self.matches = result
            .matches
            .ok()
            .and_then(|value| value["data"].as_array().cloned())
            .unwrap_or_default();
    }
}

fn career_match_row(ui: &mut egui::Ui, game: &Value, puuid: &str) {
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
    let stats = player.map(|player| &player["stats"]);
    let team_id = player.and_then(|player| player["team_id"].as_str());
    let won = team_id
        .and_then(|team| {
            game["teams"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|entry| entry["team_id"].as_str() == Some(team))
        })
        .and_then(|entry| entry["won"].as_bool());
    let color = match won {
        Some(true) => egui::Color32::from_rgb(90, 210, 140),
        Some(false) => egui::Color32::from_rgb(235, 95, 105),
        None => egui::Color32::GRAY,
    };
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(23, 28, 37))
        .corner_radius(6.0)
        .inner_margin(9.0)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(format!("{map} · {queue}")).strong());
                    ui.label(
                        egui::RichText::new(started)
                            .color(egui::Color32::from_rgb(149, 158, 174))
                            .size(11.0),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} / {} / {}",
                            stats.and_then(|s| s["kills"].as_u64()).unwrap_or_default(),
                            stats.and_then(|s| s["deaths"].as_u64()).unwrap_or_default(),
                            stats
                                .and_then(|s| s["assists"].as_u64())
                                .unwrap_or_default()
                        ))
                        .strong(),
                    );
                    ui.label(
                        egui::RichText::new(match won {
                            Some(true) => "WIN",
                            Some(false) => "LOSS",
                            None => "—",
                        })
                        .color(color)
                        .strong(),
                    );
                });
            });
        });
}

fn overlay_builder(title: &str, size: [f32; 2], mouse_passthrough: bool) -> ViewportBuilder {
    ViewportBuilder::default()
        .with_title(title)
        .with_icon(overlay_icon())
        .with_inner_size(size)
        .with_min_inner_size([320.0, 260.0])
        .with_always_on_top()
        .with_taskbar(false)
        .with_mouse_passthrough(mouse_passthrough)
}

fn overlay_icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../assets/icons/128x128.png"))
        .expect("embedded ClutchBoard overlay icon")
        .into_rgba8();
    let (width, height) = image.dimensions();
    egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}
