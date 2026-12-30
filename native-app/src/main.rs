#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../../src-tauri/src/archive.rs"]
mod archive;
mod archive_page;
mod cloud_settings;
mod crosshair;
mod friends;
mod game_settings;
#[path = "../../src-tauri/src/henrik.rs"]
mod henrik;
mod local_views;
mod match_detail;
mod migration;
mod overlay_panels;
mod profile;
mod recent;
#[path = "../../src-tauri/src/riot_local.rs"]
mod riot_local;
mod settings;
mod startup;
mod teammates;
mod updater;

use eframe::egui::{self, Color32, RichText};
use fastframe_ui::{picker_styles, Button, Picker};
use henrik::{ApiError, Henrik};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::thread;
use tokio::runtime::Runtime;

const ACCENT: Color32 = Color32::from_rgb(239, 68, 88);
const BACKGROUND: Color32 = Color32::from_rgb(15, 18, 24);
const SURFACE: Color32 = Color32::from_rgb(23, 28, 37);
const MUTED: Color32 = Color32::from_rgb(149, 158, 174);
const ROW_HEIGHT: f32 = 68.0;

const MODES: [(&str, &str); 8] = [
    ("", "All modes"),
    ("competitive", "Competitive"),
    ("unrated", "Unrated"),
    ("swiftplay", "Swiftplay"),
    ("spikerush", "Spike Rush"),
    ("deathmatch", "Deathmatch"),
    ("teamdeathmatch", "Team Deathmatch"),
    ("premier", "Premier"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Search,
    Profile,
    Matches,
    MatchDetail,
    Settings,
    MyAccount,
    LiveMatch,
    GameSettings,
    Panels,
    Players,
    Friends,
}

impl Section {
    const ALL: [(Self, &'static str); 11] = [
        (Self::Search, "Search"),
        (Self::Profile, "Profile"),
        (Self::Matches, "Matches"),
        (Self::MatchDetail, "Match detail"),
        (Self::Settings, "Settings"),
        (Self::MyAccount, "My Account"),
        (Self::LiveMatch, "Live Match"),
        (Self::GameSettings, "Game Settings"),
        (Self::Panels, "Panels"),
        (Self::Players, "Players"),
        (Self::Friends, "Friends"),
    ];

    fn title(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(section, _)| *section == self)
            .map_or("Search", |(_, title)| title)
    }
}

#[derive(Clone)]
struct Profile {
    puuid: String,
    name: String,
    tag: String,
    region: String,
    level: Option<u64>,
}

struct PageResult {
    puuid: String,
    mode: String,
    offset: usize,
    result: Result<archive_page::ArchivePage, String>,
}

#[cfg(windows)]
enum TrayAction {
    Show,
    Quit,
}

struct NativeApp {
    section: Section,
    riot_id: String,
    loading: bool,
    result: Option<Value>,
    error: Option<String>,
    profile: Option<Profile>,
    recent: recent::RecentStore,
    settings: settings::SettingsScreen,
    update_cache_dir: PathBuf,
    last_update_check: std::time::Instant,
    match_mode: String,
    app_data_dir: PathBuf,
    archive_root: PathBuf,
    page_offset: usize,
    page_total: usize,
    page_complete: bool,
    page_loading: bool,
    page_error: Option<String>,
    matches: Vec<Value>,
    selected_match: Option<Value>,
    match_detail: match_detail::MatchDetailScreen,
    local_views: local_views::LocalViews,
    friends: friends::FriendsView,
    cloud_settings: cloud_settings::CloudSettingsScreen,
    overlay_panels: overlay_panels::OverlayPanels,
    overview: profile::ProfileOverview,
    teammates: teammates::TeammatesScreen,
    tx: mpsc::Sender<Result<Value, ApiError>>,
    rx: mpsc::Receiver<Result<Value, ApiError>>,
    page_tx: mpsc::Sender<PageResult>,
    page_rx: mpsc::Receiver<PageResult>,
    henrik: Arc<Henrik>,
    riot_local: Arc<riot_local::RiotLocal>,
    runtime: Arc<Runtime>,
    minimize_on_first_frame: bool,
    #[cfg(windows)]
    tray_icon: Option<tray_icon::TrayIcon>,
    #[cfg(windows)]
    tray_attempted: bool,
    #[cfg(windows)]
    force_exit: bool,
    #[cfg(windows)]
    tray_tx: mpsc::Sender<TrayAction>,
    #[cfg(windows)]
    tray_rx: mpsc::Receiver<TrayAction>,
    #[cfg(windows)]
    tray_listener_started: bool,
}

impl NativeApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        style(&cc.egui_ctx);
        let root = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("ClutchBoard");
        let cache = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("ClutchBoard")
            .join("Cache")
            .join("henrik");
        let update_cache_dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("ClutchBoard")
            .join("Cache")
            .join("updates");
        let archive_root = root.join("archive");
        let _ = migration::import_webview_state(&root);
        let recent = recent::RecentStore::load(&root);
        let match_mode = read_preferences(&root.join("native-preferences.json"));
        let _ = std::fs::create_dir_all(&cache);
        let runtime = Arc::new(Runtime::new().expect("Tokio runtime"));
        let henrik = Arc::new(Henrik::new(cache, root.join("settings.json")));
        let riot_local = Arc::new(riot_local::RiotLocal::new());
        let mut settings = settings::SettingsScreen::new();
        settings.initialize(&root);
        let _autostart_enabled = startup::initialize(&root);
        let overlay_panels = overlay_panels::OverlayPanels::new(&root);
        #[cfg(windows)]
        overlay_panels.register_hotkeys();
        settings.check_updates_on_startup(&update_cache_dir);
        let (tx, rx) = mpsc::channel();
        let (page_tx, page_rx) = mpsc::channel();
        #[cfg(windows)]
        let (tray_tx, tray_rx) = mpsc::channel();
        Self {
            section: Section::Search,
            riot_id: String::new(),
            loading: false,
            result: None,
            error: None,
            profile: None,
            recent,
            settings,
            update_cache_dir,
            last_update_check: std::time::Instant::now(),
            match_mode,
            app_data_dir: root.clone(),
            archive_root,
            page_offset: 0,
            page_total: 0,
            page_complete: false,
            page_loading: false,
            page_error: None,
            matches: Vec::new(),
            selected_match: None,
            match_detail: match_detail::MatchDetailScreen::default(),
            local_views: local_views::LocalViews::new(),
            friends: friends::FriendsView::default(),
            cloud_settings: cloud_settings::CloudSettingsScreen::default(),
            overlay_panels,
            overview: profile::ProfileOverview::default(),
            teammates: teammates::TeammatesScreen::default(),
            tx,
            rx,
            page_tx,
            page_rx,
            henrik,
            riot_local,
            runtime,
            minimize_on_first_frame: startup::launched_at_login(),
            #[cfg(windows)]
            tray_icon: None,
            #[cfg(windows)]
            tray_attempted: false,
            #[cfg(windows)]
            force_exit: false,
            #[cfg(windows)]
            tray_tx,
            #[cfg(windows)]
            tray_rx,
            #[cfg(windows)]
            tray_listener_started: false,
        }
    }

    fn start_lookup(&mut self) {
        let Some((name, tag)) = self.riot_id.trim().split_once('#') else {
            self.error = Some("Enter a Riot ID in Name#Tag format.".into());
            return;
        };
        let (name, tag) = (name.trim().to_owned(), tag.trim().to_owned());
        if name.is_empty() || tag.is_empty() {
            self.error = Some("Enter a Riot ID in Name#Tag format.".into());
            return;
        }

        self.error = None;
        self.result = None;
        self.loading = true;
        let tx = self.tx.clone();
        let henrik = self.henrik.clone();
        let runtime = self.runtime.clone();
        thread::spawn(move || {
            let request = async move {
                henrik
                    .get(
                        &["v2".into(), "account".into(), name, tag],
                        &[],
                        Some(3600),
                        false,
                    )
                    .await
            };
            let _ = tx.send(runtime.block_on(request));
        });
    }

    fn poll_lookup(&mut self, ctx: &egui::Context) {
        match self.rx.try_recv() {
            Ok(Ok(value)) => {
                self.open_profile(value);
                self.loading = false;
            }
            Ok(Err(error)) => {
                self.error = Some(error_message(error));
                self.loading = false;
            }
            Err(mpsc::TryRecvError::Empty) if self.loading => {
                ctx.request_repaint_after(std::time::Duration::from_millis(120))
            }
            Err(_) => {}
        }
        if let Ok(page) = self.page_rx.try_recv() {
            if self
                .profile
                .as_ref()
                .is_some_and(|profile| profile.puuid == page.puuid)
                && self.match_mode == page.mode
                && self.page_offset == page.offset
            {
                self.page_loading = false;
                match page.result {
                    Ok(page) => {
                        self.page_total = page.total;
                        self.page_complete = page.complete;
                        self.matches = page.matches;
                        self.page_error = None;
                    }
                    Err(error) => {
                        self.matches.clear();
                        self.page_error = Some(error);
                    }
                }
            }
        } else if self.page_loading {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn open_profile(&mut self, value: Value) {
        let Some(data) = value.get("data") else {
            self.error = Some("HenrikDev returned an empty account.".into());
            return;
        };
        let Some(puuid) = data.get("puuid").and_then(Value::as_str) else {
            self.error = Some("HenrikDev did not return a player id.".into());
            return;
        };
        let identity = profile::ProfileIdentity {
            puuid: puuid.to_owned(),
            name: data
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Unknown")
                .to_owned(),
            tag: data
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            region: data
                .get("region")
                .and_then(Value::as_str)
                .unwrap_or("Unknown region")
                .to_owned(),
        };
        self.local_views.clear();
        self.teammates.clear();
        self.profile = Some(Profile {
            puuid: identity.puuid.clone(),
            name: identity.name.clone(),
            tag: identity.tag.clone(),
            region: identity.region.clone(),
            level: data.get("account_level").and_then(Value::as_u64),
        });
        self.match_detail.clear();
        self.selected_match = None;
        let dropped = self.recent.remember(recent::RecentEntry {
            name: identity.name.clone(),
            tag: identity.tag.clone(),
            puuid: identity.puuid.clone(),
            region: identity.region.clone(),
            card: data
                .get("card")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            level: data
                .get("account_level")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
            tier: None,
            tier_name: None,
            favorite: false,
            at: 0,
        });
        self.cleanup_players(dropped);
        self.overview.load(
            identity,
            self.match_mode.clone(),
            self.henrik.clone(),
            self.runtime.clone(),
        );
        self.result = Some(value);
        self.error = None;
        self.section = Section::Profile;
        self.load_archive_page(0);
    }

    fn cleanup_players(&self, puuids: Vec<String>) {
        if puuids.is_empty() {
            return;
        }
        self.henrik.forget(&puuids);
        let archive = archive::Archive::new(self.archive_root.clone());
        let _ = archive.delete(&puuids);
    }

    fn open_recent(&mut self, entry: recent::RecentEntry) {
        self.riot_id = format!("{}#{}", entry.name, entry.tag);
        let account = serde_json::json!({
            "data": {
                "puuid": entry.puuid,
                "name": entry.name,
                "tag": entry.tag,
                "region": entry.region,
                "account_level": entry.level,
                "card": entry.card,
            }
        });
        self.open_profile(account);
    }

    fn select_mode(&mut self, mode: &str) {
        if self.match_mode == mode {
            return;
        }
        self.match_mode = mode.to_owned();
        self.teammates.clear();
        let _ = save_preferences(&self.archive_root, &self.match_mode);
        self.page_total = 0;
        self.page_complete = false;
        if let Some(profile) = self.profile.as_ref() {
            self.overview.load(
                profile::ProfileIdentity {
                    puuid: profile.puuid.clone(),
                    name: profile.name.clone(),
                    tag: profile.tag.clone(),
                    region: profile.region.clone(),
                },
                self.match_mode.clone(),
                self.henrik.clone(),
                self.runtime.clone(),
            );
        }
        self.load_archive_page(0);
        if self.section == Section::Players {
            self.load_teammates();
        }
    }

    fn load_teammates(&mut self) {
        if let Some(profile) = &self.profile {
            self.teammates.load(
                self.archive_root.clone(),
                profile.puuid.clone(),
                self.match_mode.clone(),
            );
        } else {
            self.teammates.clear();
        }
    }

    fn load_archive_page(&mut self, offset: usize) {
        let Some(profile) = self.profile.as_ref() else {
            return;
        };
        self.page_offset = offset;
        self.page_loading = true;
        self.page_error = None;
        self.matches = Vec::new();
        let tx = self.page_tx.clone();
        let root = self.archive_root.clone();
        let puuid = profile.puuid.clone();
        let region = profile.region.clone();
        let mode = self.match_mode.clone();
        let henrik = self.henrik.clone();
        let runtime = self.runtime.clone();
        let should_sync_latest = offset == 0;
        let should_fetch_older = offset > 0 && offset >= self.page_total && !self.page_complete;
        thread::spawn(move || {
            let result = runtime.block_on(async {
                if should_sync_latest {
                    archive_page::sync_latest(&root, &puuid, &region, &mode, &henrik).await?;
                } else if should_fetch_older {
                    archive_page::fetch_older_page(&root, &puuid, &region, &mode, &henrik).await?;
                }
                archive_page::load_page(&root, &puuid, &mode, offset)
            });
            let _ = tx.send(PageResult {
                puuid,
                mode,
                offset,
                result,
            });
        });
    }

    fn profile_page(&mut self, ui: &mut egui::Ui) {
        let Some(profile) = self.profile.clone() else {
            ui.heading("Search for a player to open a profile");
            return;
        };
        if self.section == Section::Profile {
            self.overview.show(ui, &self.matches, &profile.puuid);
            return;
        }
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading(RichText::new(format!("{}#{}", profile.name, profile.tag)).size(28.0));
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        profile.region,
                        profile
                            .level
                            .map_or_else(|| "level unavailable".into(), |n| format!("level {n}"))
                    ))
                    .color(MUTED),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut selected = self.match_mode.clone();
                ui.add(
                    Picker::new("global-match-mode", &mut selected)
                        .items(MODES.map(|(value, label)| (value.to_owned(), label)))
                        .style(&picker_styles::Menu)
                        .width(190.0),
                );
                if selected != self.match_mode {
                    self.select_mode(&selected);
                }
            });
        });
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.heading(RichText::new("Match history").size(20.0));
            ui.label(RichText::new(format!("{} archived", self.page_total)).color(MUTED));
        });
        ui.add_space(8.0);
        let page_index = self.page_offset;
        let loaded = &self.matches;
        let total = self.page_total;
        let loading = self.page_loading;
        let complete = self.page_complete;
        let player_puuid = profile.puuid.clone();
        let mut pending_offset = None;
        let mut open_match = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                if total == 0 {
                    ui.label(if loading {
                        "Reading match archive…"
                    } else {
                        "No matches are archived for this mode yet."
                    });
                    return;
                }
                let approaching =
                    ((viewport.max.y + ROW_HEIGHT * 2.0) / ROW_HEIGHT).floor() as usize;
                let requested_offset =
                    (approaching / archive_page::PAGE_SIZE) * archive_page::PAGE_SIZE;
                if !loading && requested_offset != page_index {
                    if requested_offset < total {
                        pending_offset = Some(requested_offset);
                    } else if !complete && total > 0 {
                        pending_offset = Some(total);
                    }
                }
                ui.add_space(page_index as f32 * ROW_HEIGHT);
                if loaded.is_empty() {
                    let count = archive_page::PAGE_SIZE.min(total.saturating_sub(page_index));
                    for _ in 0..count {
                        match_skeleton(ui, ROW_HEIGHT);
                    }
                    ui.add_space(total.saturating_sub(page_index + count) as f32 * ROW_HEIGHT);
                } else {
                    for match_data in loaded {
                        if match_row(ui, match_data, &player_puuid, ROW_HEIGHT) {
                            open_match = Some(match_data.clone());
                        }
                    }
                    ui.add_space(
                        total.saturating_sub(page_index + loaded.len()) as f32 * ROW_HEIGHT,
                    );
                }
            });
        if let Some(match_data) = open_match {
            let region = match_data
                .pointer("/metadata/region")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let match_id = match_data
                .pointer("/metadata/match_id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            self.match_detail
                .load(region, match_id, self.henrik.clone());
            self.selected_match = Some(match_data);
            self.matches.clear();
            self.section = Section::MatchDetail;
        }
        if let Some(offset) = pending_offset {
            self.load_archive_page(offset);
        }
        if let Some(error) = &self.page_error {
            ui.label(RichText::new(error).color(Color32::from_rgb(255, 112, 124)));
        } else if total > 0 && !complete {
            ui.label(
                RichText::new("Showing matches already stored in the local archive.")
                    .color(MUTED)
                    .size(12.0),
            );
        }
    }

    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.label(RichText::new("C").strong().size(24.0).color(ACCENT));
            ui.label(
                RichText::new("CLUTCHBOARD")
                    .strong()
                    .size(15.0)
                    .extra_letter_spacing(1.0),
            );
        });
        ui.add_space(24.0);
        for (section, label) in Section::ALL {
            if section == Section::Players && self.profile.is_none() {
                continue;
            }
            let active = self.section == section;
            let response = ui.add_sized(
                [ui.available_width() - 22.0, 38.0],
                Button::new(label).selected(active),
            );
            if response.clicked() {
                self.local_views.clear();
                if section != Section::Friends {
                    self.friends.clear();
                }
                if section != Section::GameSettings {
                    self.cloud_settings.clear();
                }
                if section != Section::Players {
                    self.teammates.clear();
                }
                if !matches!(section, Section::Profile | Section::Matches) {
                    self.match_detail.clear();
                    self.selected_match = None;
                    self.matches = Vec::new();
                    self.page_loading = false;
                }
                if section != Section::MatchDetail {
                    self.selected_match = None;
                }
                self.section = section;
                if section == Section::Players {
                    self.load_teammates();
                }
            }
            ui.add_space(4.0);
        }
    }

    fn search_page(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Find a player").size(28.0));
        ui.add_space(7.0);
        ui.label(RichText::new("Look up a Valorant profile by Riot ID.").color(MUTED));
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            let input = ui.add_sized(
                [360.0, 42.0],
                egui::TextEdit::singleline(&mut self.riot_id).hint_text("Name#Tag"),
            );
            let clicked = ui
                .add_sized([116.0, 42.0], Button::primary("Search"))
                .clicked();
            if (clicked || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                && !self.loading
            {
                self.start_lookup();
            }
        });

        if self.loading {
            ui.add_space(22.0);
            ui.spinner();
            ui.label("Loading Riot account…");
        }
        if let Some(error) = &self.error {
            ui.add_space(18.0);
            ui.label(RichText::new(error).color(Color32::from_rgb(255, 112, 124)));
        }
        if let Some(data) = &self.result {
            ui.add_space(24.0);
            egui::Frame::new().fill(SURFACE).corner_radius(8.0).inner_margin(18.0).show(ui, |ui| {
                let name = data.pointer("/data/name").and_then(Value::as_str).unwrap_or("Unknown");
                let tag = data.pointer("/data/tag").and_then(Value::as_str).unwrap_or("");
                ui.label(RichText::new(format!("{name}#{tag}")).strong().size(20.0));
                ui.add_space(5.0);
                let region = data.pointer("/data/region").and_then(Value::as_str).unwrap_or("Region unavailable");
                let level = data.pointer("/data/account_level").and_then(Value::as_u64).map_or_else(|| "Level unavailable".into(), |n| format!("Level {n}"));
                ui.label(RichText::new(format!("{region} · {level}")).color(MUTED));
                ui.add_space(10.0);
                ui.label("Account lookup is connected. Select this profile to open its native overview and archived match history.");
            });
        }

        let mut open = None;
        let mut toggle = None;
        let mut remove = None;
        let mut clear_recent = false;
        let favorites: Vec<_> = self
            .recent
            .entries
            .iter()
            .filter(|entry| entry.favorite)
            .cloned()
            .collect();
        let recents: Vec<_> = self
            .recent
            .entries
            .iter()
            .filter(|entry| !entry.favorite)
            .cloned()
            .collect();

        if !favorites.is_empty() {
            ui.add_space(26.0);
            ui.label(RichText::new("FAVORITES").strong().size(12.0).color(MUTED));
            recent_rows(ui, &favorites, &mut open, &mut toggle, &mut remove);
        }
        if !recents.is_empty() {
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("RECENT SEARCHES")
                        .strong()
                        .size(12.0)
                        .color(MUTED),
                );
                if ui.small_button("Clear recent").clicked() {
                    clear_recent = true;
                }
            });
            recent_rows(ui, &recents, &mut open, &mut toggle, &mut remove);
        }

        if clear_recent {
            let dropped = self.recent.clear_recent();
            self.cleanup_players(dropped);
        } else if let Some(puuid) = remove {
            let dropped = self.recent.remove(&puuid);
            self.cleanup_players(dropped);
        } else if let Some(puuid) = toggle {
            self.recent.toggle_favorite(&puuid);
        } else if let Some(entry) = open {
            self.open_recent(entry);
        }
    }
}

fn recent_rows(
    ui: &mut egui::Ui,
    entries: &[recent::RecentEntry],
    open: &mut Option<recent::RecentEntry>,
    toggle: &mut Option<String>,
    remove: &mut Option<String>,
) {
    for entry in entries {
        ui.horizontal(|ui| {
            if ui
                .add_sized(
                    [300.0, 34.0],
                    Button::new(format!("{}#{}", entry.name, entry.tag)),
                )
                .clicked()
            {
                *open = Some(entry.clone());
            }
            if ui
                .add(Button::new(if entry.favorite { "★" } else { "☆" }))
                .clicked()
            {
                *toggle = Some(entry.puuid.clone());
            }
            if ui.add(Button::new("×")).clicked() {
                *remove = Some(entry.puuid.clone());
            }
            ui.label(
                RichText::new(entry.region.to_uppercase())
                    .small()
                    .color(MUTED),
            );
        });
    }
}

fn read_preferences(path: &std::path::Path) -> String {
    let saved = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| {
            value
                .get("match_mode")
                .and_then(Value::as_str)
                .map(str::to_owned)
        });
    saved
        .filter(|mode| MODES.iter().any(|(value, _)| value == mode))
        .unwrap_or_else(|| "competitive".into())
}

fn save_preferences(archive_root: &std::path::Path, mode: &str) -> Result<(), String> {
    let root = archive_root.parent().ok_or("Invalid preferences path")?;
    std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let path = root.join("native-preferences.json");
    let tmp = root.join("native-preferences.json.tmp");
    let mut preferences = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    preferences.insert("match_mode".into(), Value::String(mode.to_owned()));
    let bytes =
        serde_json::to_vec(&Value::Object(preferences)).map_err(|error| error.to_string())?;
    std::fs::write(&tmp, bytes).map_err(|error| error.to_string())?;
    std::fs::rename(tmp, path).map_err(|error| error.to_string())
}

fn match_skeleton(ui: &mut egui::Ui, height: f32) {
    egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(7.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_min_height(height - 24.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Loading archived match…").color(MUTED));
            });
        });
    ui.add_space(6.0);
}

fn match_row(ui: &mut egui::Ui, value: &Value, puuid: &str, height: f32) -> bool {
    let map = value
        .pointer("/metadata/map/name")
        .and_then(Value::as_str)
        .unwrap_or("Unknown map");
    let queue = value
        .pointer("/metadata/queue/name")
        .and_then(Value::as_str)
        .or_else(|| value.pointer("/metadata/queue/id").and_then(Value::as_str))
        .unwrap_or("Match");
    let started = value
        .pointer("/metadata/started_at")
        .and_then(Value::as_str)
        .unwrap_or("Date unavailable");
    let player = value
        .get("players")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|player| player.get("puuid").and_then(Value::as_str) == Some(puuid));
    let kda = player.map_or_else(
        || "Stats unavailable".to_owned(),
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
    let frame = egui::Frame::new()
        .fill(SURFACE)
        .corner_radius(7.0)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_min_height(height - 24.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("{map} · {queue}"))
                            .strong()
                            .size(15.0),
                    );
                    ui.label(RichText::new(started).color(MUTED).size(12.0));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(kda).strong());
                });
            });
        });
    let id = value
        .pointer("/metadata/match_id")
        .and_then(Value::as_str)
        .unwrap_or("archived-match");
    let clicked = ui
        .interact(
            frame.response.rect,
            ui.scope_id().with(id),
            egui::Sense::click(),
        )
        .clicked();
    ui.add_space(6.0);
    clicked
}

impl eframe::App for NativeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.minimize_on_first_frame {
            self.minimize_on_first_frame = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        #[cfg(windows)]
        while let Ok(action) = self.tray_rx.try_recv() {
            match action {
                TrayAction::Show => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::Quit => {
                    self.force_exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        #[cfg(windows)]
        {
            self.overlay_panels.poll_hotkeys();
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
        self.poll_lookup(&ctx);
        if self.last_update_check.elapsed() >= std::time::Duration::from_secs(30 * 60) {
            self.settings.refresh_updates(&self.update_cache_dir);
            self.last_update_check = std::time::Instant::now();
        }
        #[cfg(windows)]
        if !self.tray_attempted {
            self.tray_attempted = true;
            self.tray_icon = create_tray();
            if self.tray_icon.is_some() && !self.tray_listener_started {
                self.tray_listener_started = true;
                start_tray_listener(self.tray_tx.clone(), ctx.clone());
            }
        }
        #[cfg(windows)]
        if ctx.input(|input| input.viewport().close_requested()) {
            if !self.force_exit
                && self.tray_icon.is_some()
                && startup::close_to_tray(&self.app_data_dir)
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        self.match_detail.poll(&ctx);
        if self.settings.poll_background(&ctx) == settings::SettingsAction::ExitForUpdate {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(218.0, ui.available_height()),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::Frame::new()
                        .fill(SURFACE)
                        .inner_margin(egui::Margin::symmetric(0, 4))
                        .show(ui, |ui| self.sidebar(ui));
                },
            );
            ui.separator();
            egui::Frame::new()
                .fill(BACKGROUND)
                .inner_margin(egui::Margin::same(28))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let update_notice = self.settings.update_notice();
                    if let Some(notice) = update_notice {
                        let mut open_settings = false;
                        let mut dismiss = false;
                        egui::Frame::new()
                            .fill(SURFACE)
                            .corner_radius(7.0)
                            .inner_margin(10.0)
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(notice).strong());
                                    if ui
                                        .add(Button::primary(if self.settings.is_turkish() {
                                            "Ayarları aç"
                                        } else {
                                            "Open settings"
                                        }))
                                        .clicked()
                                    {
                                        open_settings = true;
                                    }
                                    if ui.small_button("×").clicked() {
                                        dismiss = true;
                                    }
                                });
                            });
                        if open_settings {
                            self.section = Section::Settings;
                        }
                        if dismiss {
                            self.settings.dismiss_update_notice();
                        }
                        ui.add_space(12.0);
                    }
                    if self.section == Section::Search {
                        self.search_page(ui);
                    } else if matches!(self.section, Section::Profile | Section::Matches) {
                        self.profile_page(ui);
                    } else if self.section == Section::Players {
                        if self.profile.is_some() {
                            self.teammates.show(ui);
                        } else {
                            ui.heading("Search for a player to open a profile");
                        }
                    } else if self.section == Section::Settings {
                        let action = self.settings.show_with_update_cache(
                            ui,
                            self.henrik.clone(),
                            &self.app_data_dir,
                            &self.update_cache_dir,
                        );
                        if action == settings::SettingsAction::ExitForUpdate {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    } else if self.section == Section::GameSettings {
                        game_settings::show(ui, &self.app_data_dir);
                        self.cloud_settings.show(
                            ui,
                            self.riot_local.clone(),
                            self.runtime.clone(),
                            &self.app_data_dir,
                        );
                    } else if self.section == Section::Panels {
                        self.overlay_panels.show_controls(ui);
                    } else if self.section == Section::MyAccount {
                        let tr = self.settings.is_turkish();
                        self.local_views.show_account(
                            ui,
                            self.riot_local.clone(),
                            self.runtime.clone(),
                            tr,
                        );
                    } else if self.section == Section::LiveMatch {
                        let tr = self.settings.is_turkish();
                        self.local_views.show_live(
                            ui,
                            self.riot_local.clone(),
                            self.runtime.clone(),
                            self.henrik.clone(),
                            None,
                            tr,
                        );
                    } else if self.section == Section::Friends {
                        if let Some(puuid) =
                            self.friends
                                .show(ui, self.riot_local.clone(), self.runtime.clone())
                        {
                            self.overlay_panels.open_career(puuid);
                        }
                    } else if self.section == Section::MatchDetail {
                        if ui.button("← Back to matches").clicked() {
                            self.section = Section::Matches;
                            self.selected_match = None;
                            self.match_detail.clear();
                            self.load_archive_page(self.page_offset);
                        } else if let Some(profile) = self.profile.as_ref() {
                            self.match_detail.show(ui, Some(&profile.puuid));
                        } else {
                            ui.label("Select a match from the match history first.");
                        }
                    } else {
                        ui.heading(RichText::new(self.section.title()).size(28.0));
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(
                                "This view is part of the native migration and is not ported yet.",
                            )
                            .color(MUTED),
                        );
                    }
                });
        });
        self.overlay_panels.show_viewports(
            &ctx,
            self.riot_local.clone(),
            self.runtime.clone(),
            self.henrik.clone(),
            self.settings.is_turkish(),
        );
    }
}

#[cfg(windows)]
fn create_tray() -> Option<tray_icon::TrayIcon> {
    use tray_icon::menu::{Menu, MenuItem};
    let menu = Menu::new();
    let open = MenuItem::with_id("open", "Open ClutchBoard", true, None);
    let quit = MenuItem::with_id("quit", "Quit", true, None);
    if menu.append(&open).is_err() || menu.append(&quit).is_err() {
        return None;
    }
    let image = image::load_from_memory(include_bytes!("../assets/icons/32x32.png"))
        .ok()?
        .into_rgba8();
    let (width, height) = image.dimensions();
    let icon = tray_icon::Icon::from_rgba(image.into_raw(), width, height).ok()?;
    tray_icon::TrayIconBuilder::new()
        .with_tooltip("ClutchBoard")
        .with_menu(Box::new(menu))
        .with_icon(icon)
        .with_menu_on_left_click(false)
        .build()
        .ok()
}

fn app_icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../assets/icons/128x128.png"))
        .expect("embedded ClutchBoard app icon")
        .into_rgba8();
    let (width, height) = image.dimensions();
    egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

#[cfg(windows)]
fn start_tray_listener(tx: mpsc::Sender<TrayAction>, ctx: egui::Context) {
    use tray_icon::menu::MenuEvent;
    let menu_tx = tx.clone();
    let menu_ctx = ctx.clone();
    thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            let action = match event.id.as_ref() {
                "open" => TrayAction::Show,
                "quit" => TrayAction::Quit,
                _ => continue,
            };
            if menu_tx.send(action).is_err() {
                break;
            }
            menu_ctx.request_repaint();
        }
    });
    thread::spawn(move || {
        use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
        while let Ok(event) = TrayIconEvent::receiver().recv() {
            let open = matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            );
            if open {
                if tx.send(TrayAction::Show).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        }
    });
}

fn style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BACKGROUND;
    visuals.window_fill = SURFACE;
    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.selection.bg_fill = ACCENT;
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(9.0, 9.0);
        style.visuals.override_text_color = Some(Color32::from_rgb(238, 241, 246));
    });
}

fn error_message(error: ApiError) -> String {
    match error {
        ApiError::NoKey => {
            "Add a HenrikDev API key in the existing ClutchBoard settings first.".into()
        }
        ApiError::NotFound { .. } => "That Riot ID was not found.".into(),
        ApiError::RateLimited { retry_after } => {
            format!("HenrikDev rate limit reached. Try again in {retry_after} seconds.")
        }
        ApiError::Http { status, message } => {
            format!("HenrikDev returned HTTP {status}: {message}")
        }
        ApiError::Network { message } => format!("Network request failed: {message}"),
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ClutchBoard")
            .with_icon(app_icon())
            .with_inner_size([1180.0, 760.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ClutchBoard",
        options,
        Box::new(|cc| Ok(Box::new(NativeApp::new(cc)))),
    )
}
