//! Native view and guarded editor for local Valorant display/video configuration.
//!
//! Riot cloud settings (crosshair and keybinds) need the signed-in Riot Client bridge. This module
//! deliberately exposes only local disk state until that bridge is integrated into the native app.

#[path = "../../src-tauri/src/game_settings.rs"]
mod backend;
#[path = "../../src-tauri/src/riot_local.rs"]
mod riot_local;

use eframe::egui::{self, RichText};
use fastframe_ui::Button;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use tokio::runtime::Runtime;

#[derive(Clone)]
struct AccountRow {
    dir: String,
    puuid: String,
    region: String,
    modified: u64,
}

#[derive(Clone, Default)]
struct LocalFiles {
    ini: Option<String>,
    gus: Option<String>,
}

/// One selected player's local settings are held at a time; account files stay on disk.
#[derive(Clone)]
pub struct GameSettingsScreen {
    initialized: bool,
    accounts: Vec<AccountRow>,
    selected_dir: Option<String>,
    files: LocalFiles,
    error: Option<String>,
    draft_gus: BTreeMap<(String, String), String>,
    confirm_apply: bool,
    apply_busy: bool,
    apply_message: Option<(bool, String)>,
    request_id: u64,
    tx: mpsc::Sender<ApplyResult>,
    rx: Arc<Mutex<mpsc::Receiver<ApplyResult>>>,
}

struct ApplyResult {
    request_id: u64,
    result: Result<String, String>,
}

impl GameSettingsScreen {
    fn refresh_accounts(&mut self) {
        self.accounts = backend::accounts()
            .into_iter()
            .filter_map(|account| {
                let value = serde_json::to_value(account).ok()?;
                Some(AccountRow {
                    dir: string(&value, "dir")?.to_owned(),
                    puuid: string(&value, "puuid")?.to_owned(),
                    region: string(&value, "region")?.to_owned(),
                    modified: value.get("modified").and_then(Value::as_u64).unwrap_or(0),
                })
            })
            .collect();
        self.initialized = true;
        if self
            .selected_dir
            .as_ref()
            .is_none_or(|dir| !self.accounts.iter().any(|account| &account.dir == dir))
        {
            self.selected_dir = self.accounts.first().map(|account| account.dir.clone());
        }
        self.read_selected();
    }

    fn read_selected(&mut self) {
        self.request_id = self.request_id.wrapping_add(1);
        self.draft_gus.clear();
        self.confirm_apply = false;
        self.apply_busy = false;
        self.apply_message = None;
        let Some(dir) = self.selected_dir.as_deref() else {
            self.files = LocalFiles::default();
            return;
        };
        match backend::read_local(dir)
            .and_then(|files| serde_json::to_value(files).map_err(|error| error.to_string()))
        {
            Ok(value) => {
                self.files = LocalFiles {
                    ini: value.get("ini").and_then(Value::as_str).map(str::to_owned),
                    gus: value.get("gus").and_then(Value::as_str).map(str::to_owned),
                };
                self.error = None;
            }
            Err(error) => {
                self.files = LocalFiles::default();
                self.error = Some(error);
            }
        }
    }
}

impl Default for GameSettingsScreen {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            initialized: false,
            accounts: Vec::new(),
            selected_dir: None,
            files: LocalFiles::default(),
            error: None,
            draft_gus: BTreeMap::new(),
            confirm_apply: false,
            apply_busy: false,
            apply_message: None,
            request_id: 0,
            tx,
            rx: Arc::new(Mutex::new(rx)),
        }
    }
}

impl GameSettingsScreen {
    fn poll_apply(&mut self, ctx: &egui::Context) {
        let messages = self
            .rx
            .lock()
            .map(|receiver| receiver.try_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        for message in messages {
            if message.request_id != self.request_id {
                continue;
            }
            self.apply_busy = false;
            self.confirm_apply = false;
            match message.result {
                Ok(backup) => {
                    self.read_selected();
                    self.apply_message = Some((true, format!("Saved. Backup: {backup}")));
                }
                Err(error) => self.apply_message = Some((false, error)),
            }
        }
        if self.apply_busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn start_apply(&mut self, app_data_dir: &Path) {
        let (Some(dir), Some(original)) = (self.selected_dir.clone(), self.files.gus.clone())
        else {
            self.apply_message = Some((
                false,
                "The selected account has no local settings file.".into(),
            ));
            return;
        };
        if self.draft_gus.is_empty() || self.apply_busy {
            return;
        }
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.apply_busy = true;
        self.confirm_apply = false;
        self.apply_message = None;
        let changes = self.draft_gus.clone();
        let backup_root = app_data_dir.join("game-settings").join("native-backups");
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = Runtime::new()
                .map_err(|error| format!("Could not start settings safety check: {error}"))
                .and_then(|runtime| {
                    let riot = riot_local::RiotLocal::new();
                    match runtime.block_on(riot.client_status()) {
                        Ok(Some(status)) if !status.game_running => {}
                        Ok(Some(_)) => {
                            return Err("Close Valorant before applying local settings.".into())
                        }
                        Ok(None) => {
                            return Err(
                                "Riot Client status is unavailable; settings were not changed."
                                    .into(),
                            )
                        }
                        Err(error) => {
                            return Err(format!("Could not verify Valorant status: {error}"))
                        }
                    }
                    let latest = backend::read_local(&dir)
                        .and_then(|files| serde_json::to_value(files).map_err(|error| error.to_string()))
                        .map_err(|error| format!("Could not reload local settings: {error}"))?;
                    if latest.get("gus").and_then(Value::as_str) != Some(original.as_str()) {
                        return Err("The local settings file changed while editing. Refresh it and try again.".into());
                    }
                    let updated = patch_ini_values(&original, &changes)?;
                    let backup = create_backup(&backup_root, &dir, Some(&original))?;
                    // Re-check immediately before the write to reduce the chance that the game
                    // starts after the initial safety check.
                    match runtime.block_on(riot.client_status()) {
                        Ok(Some(status)) if !status.game_running => {}
                        Ok(Some(_)) => return Err(
                            "Valorant started during the safety check; settings were not changed."
                                .into(),
                        ),
                        Ok(None) => {
                            return Err(
                                "Riot Client status became unavailable; settings were not changed."
                                    .into(),
                            )
                        }
                        Err(error) => {
                            return Err(format!("Could not re-check Valorant status: {error}"))
                        }
                    }
                    backend::write_local(&dir, None, Some(updated))
                        .map_err(|error| format!("Could not write local settings: {error}"))?;
                    Ok(backup.to_string_lossy().into_owned())
                });
            let _ = tx.send(ApplyResult { request_id, result });
        });
    }
}

/// Shows discovered Valorant config folders and the selected account's local display/video keys.
/// Supported local display/video values can be edited after a backup and a stopped-game check.
/// Account files are loaded only after selection and are never kept for every account at once.
pub fn show(ui: &mut egui::Ui, _app_data_dir: &Path) {
    ui.heading(RichText::new("Game Settings").size(28.0));
    ui.add_space(6.0);
    ui.label(
        RichText::new("Local display/video settings · apply only while Valorant is closed")
            .color(egui::Color32::from_gray(160)),
    );
    ui.add_space(16.0);

    // egui persists widget-local state. The app data path is part of the id to keep this screen
    // isolated if the same binary is used with another data directory.
    let state_id = ui.make_persistent_id(("native-game-settings", _app_data_dir));
    let mut screen = ui
        .ctx()
        .data_mut(|data| data.get_temp::<GameSettingsScreen>(state_id))
        .unwrap_or_default();
    screen.poll_apply(ui.ctx());
    if !screen.initialized {
        screen.refresh_accounts();
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("{} local accounts", screen.accounts.len())).strong());
        if ui
            .add_enabled(!screen.apply_busy, Button::new("Refresh"))
            .clicked()
        {
            screen.refresh_accounts();
        }
    });
    ui.add_space(10.0);

    if screen.accounts.is_empty() {
        ui.label("No Valorant account settings folders were found on this computer.");
        save_screen(ui, state_id, screen);
        return;
    }

    let accounts = screen.accounts.clone();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(260.0, ui.available_height()),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for account in &accounts {
                        let selected = screen.selected_dir.as_deref() == Some(&account.dir);
                        let label = format!(
                            "{}\n{} · {}",
                            &account.puuid[..8.min(account.puuid.len())],
                            account.region.to_uppercase(),
                            if account.modified == 0 {
                                "No local files".to_owned()
                            } else {
                                format!("updated {}", relative_time(account.modified))
                            }
                        );
                        let response = ui.add_enabled_ui(!screen.apply_busy, |ui| {
                            ui.add_sized(
                                [ui.available_width(), 48.0],
                                Button::new(label).selected(selected),
                            )
                        });
                        if response.inner.clicked() && !selected {
                            screen.selected_dir = Some(account.dir.clone());
                            screen.read_selected();
                        }
                        ui.add_space(4.0);
                    }
                });
            },
        );
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if let Some(error) = &screen.error {
                ui.colored_label(egui::Color32::from_rgb(255, 112, 124), error);
            }
            let Some(account) = screen
                .accounts
                .iter()
                .find(|account| Some(account.dir.as_str()) == screen.selected_dir.as_deref())
            else {
                ui.label("Select a local account.");
                return;
            };
            ui.heading(format!("{} · {}", &account.puuid[..8.min(account.puuid.len())], account.region.to_uppercase()));
            ui.add_space(8.0);
            ui.label("Local display and video settings");
            ui.label(
                RichText::new("Cloud account settings are shown below and can be backed up before applying.")
                    .small()
                    .color(egui::Color32::from_gray(155)),
            );
            ui.add_space(12.0);

            let editable = !screen.apply_busy;
            ui.add_enabled_ui(editable, |ui| {
                edit_video_settings(ui, &mut screen);
            });
            if !screen.draft_gus.is_empty() {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} unsaved changes", screen.draft_gus.len())).strong());
                    if ui.add_enabled(!screen.apply_busy, Button::primary("Apply changes")).clicked() {
                        screen.confirm_apply = true;
                    }
                });
                if screen.confirm_apply {
                    ui.horizontal(|ui| {
                        ui.colored_label(egui::Color32::from_rgb(255, 196, 90), "Confirm writing these settings? The original file will be backed up first.");
                        if ui.add_enabled(!screen.apply_busy, Button::primary("Confirm and apply")).clicked() {
                            screen.start_apply(_app_data_dir);
                        }
                        if ui.add_enabled(!screen.apply_busy, Button::new("Cancel")).clicked() {
                            screen.confirm_apply = false;
                        }
                    });
                }
                if screen.apply_busy {
                    ui.horizontal(|ui| { ui.spinner(); ui.label("Checking Valorant and applying settings…"); });
                }
                if let Some((ok, message)) = &screen.apply_message {
                    ui.colored_label(if *ok { egui::Color32::from_rgb(111, 206, 151) } else { egui::Color32::from_rgb(243, 102, 117) }, message);
                }
            }

            let mut rows = Vec::new();
            if let Some(ini) = &screen.files.ini {
                for line in ini.lines() {
                    let line = line.trim();
                    if line.starts_with("EAres") {
                        if let Some((key, value)) = line.split_once('=') {
                            rows.push((key.rsplit("::").next().unwrap_or(key).to_owned(), value.to_owned(), "Local settings"));
                        }
                    }
                }
            }
            if let Some(gus) = &screen.files.gus {
                let mut section = "";
                for line in gus.lines().map(str::trim) {
                    if line.starts_with('[') && line.ends_with(']') {
                        section = &line[1..line.len() - 1];
                        continue;
                    }
                    if section == "ScalabilityGroups" || section == "/Script/ShooterGame.ShooterGameUserSettings" {
                        if let Some((key, value)) = line.split_once('=') {
                            if !key.is_empty() && !key.starts_with(';') {
                                rows.push((key.trim().to_owned(), value.trim().to_owned(), section));
                            }
                        }
                    }
                }
            }
            if rows.is_empty() {
                ui.label("No local settings file was found for this account.");
                return;
            }
            ui.add_space(4.0);
            egui::Grid::new("native-game-settings-grid")
                .striped(true)
                .min_col_width(110.0)
                .show(ui, |ui| {
                    ui.label(RichText::new("SETTING").strong());
                    ui.label(RichText::new("VALUE").strong());
                    ui.label(RichText::new("SOURCE").strong());
                    ui.end_row();
                    for (key, value, source) in rows.into_iter().take(160) {
                        ui.label(RichText::new(key).small());
                        ui.label(RichText::new(value).small().monospace());
                        ui.label(RichText::new(source).small().color(egui::Color32::from_gray(145)));
                        ui.end_row();
                    }
                });
        });
    });
    save_screen(ui, state_id, screen);
}

fn save_screen(ui: &egui::Ui, id: egui::Id, screen: GameSettingsScreen) {
    ui.ctx().data_mut(|data| data.insert_temp(id, screen));
}

fn edit_video_settings(ui: &mut egui::Ui, screen: &mut GameSettingsScreen) {
    if screen.files.gus.is_none() {
        ui.label("Local display settings are unavailable for this account.");
        return;
    }
    let has_window_mode = screen.files.gus.as_deref().is_some_and(|gus| {
        has_setting(
            gus,
            "/Script/ShooterGame.ShooterGameUserSettings",
            "LastConfirmedFullscreenMode",
        )
    });
    ui.label(RichText::new("Display").strong());
    ui.horizontal_wrapped(|ui| {
        int_editor(
            ui,
            screen,
            "Width",
            "/Script/ShooterGame.ShooterGameUserSettings",
            "ResolutionSizeX",
            800..=7680,
        );
        int_editor(
            ui,
            screen,
            "Height",
            "/Script/ShooterGame.ShooterGameUserSettings",
            "ResolutionSizeY",
            600..=4320,
        );
        int_editor(
            ui,
            screen,
            "Frame rate limit",
            "/Script/ShooterGame.ShooterGameUserSettings",
            "FrameRateLimit",
            0..=1000,
        );
    });
    if has_window_mode {
        ui.horizontal(|ui| {
            ui.label("Window mode");
            for (value, label) in [(0, "Fullscreen"), (1, "Borderless"), (2, "Windowed")] {
                let selected = setting_value(
                    screen,
                    "/Script/ShooterGame.ShooterGameUserSettings",
                    "LastConfirmedFullscreenMode",
                )
                .and_then(|value| value.parse::<i64>().ok())
                    == Some(value);
                if ui.add(Button::new(label).selected(selected)).clicked() && !selected {
                    screen.draft_gus.insert(
                        (
                            "/Script/ShooterGame.ShooterGameUserSettings".into(),
                            "LastConfirmedFullscreenMode".into(),
                        ),
                        value.to_string(),
                    );
                }
            }
        });
    }
    ui.horizontal_wrapped(|ui| {
        bool_editor(
            ui,
            screen,
            "VSync",
            "/Script/ShooterGame.ShooterGameUserSettings",
            "bUseVSync",
        );
        bool_editor(
            ui,
            screen,
            "Dynamic resolution",
            "/Script/ShooterGame.ShooterGameUserSettings",
            "bUseDynamicResolution",
        );
        bool_editor(
            ui,
            screen,
            "HDR output",
            "/Script/ShooterGame.ShooterGameUserSettings",
            "bUseHDRDisplayOutput",
        );
    });

    ui.add_space(8.0);
    ui.label(RichText::new("Quality levels").strong());
    ui.horizontal_wrapped(|ui| {
        for (key, label) in [
            ("sg.ViewDistanceQuality", "View distance"),
            ("sg.AntiAliasingQuality", "Anti-aliasing"),
            ("sg.ShadowQuality", "Shadows"),
            ("sg.PostProcessQuality", "Post-processing"),
            ("sg.TextureQuality", "Textures"),
            ("sg.EffectsQuality", "Effects"),
            ("sg.FoliageQuality", "Foliage"),
            ("sg.ShadingQuality", "Shading"),
        ] {
            int_editor(ui, screen, label, "ScalabilityGroups", key, 0..=3);
        }
    });
}

fn has_setting(text: &str, section: &str, key: &str) -> bool {
    setting_in_text(text, section, key).is_some()
}

fn setting_in_text<'a>(text: &'a str, wanted_section: &str, wanted_key: &str) -> Option<&'a str> {
    let mut section = "";
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            section = &line[1..line.len() - 1];
            continue;
        }
        if !section.eq_ignore_ascii_case(wanted_section) {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case(wanted_key) {
            return Some(value.trim());
        }
    }
    None
}

fn setting_value<'a>(screen: &'a GameSettingsScreen, section: &str, key: &str) -> Option<&'a str> {
    screen
        .draft_gus
        .get(&(section.to_owned(), key.to_owned()))
        .map(String::as_str)
        .or_else(|| {
            screen
                .files
                .gus
                .as_deref()
                .and_then(|gus| setting_in_text(gus, section, key))
        })
}

fn int_editor(
    ui: &mut egui::Ui,
    screen: &mut GameSettingsScreen,
    label: &str,
    section: &str,
    key: &str,
    range: std::ops::RangeInclusive<i64>,
) {
    let Some(raw) = setting_value(screen, section, key) else {
        return;
    };
    let Ok(mut value) = raw.parse::<i64>() else {
        return;
    };
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label)
                .small()
                .color(egui::Color32::from_gray(155)),
        );
        if ui
            .add(egui::DragValue::new(&mut value).range(range))
            .changed()
        {
            screen
                .draft_gus
                .insert((section.to_owned(), key.to_owned()), value.to_string());
        }
    });
}

fn bool_editor(
    ui: &mut egui::Ui,
    screen: &mut GameSettingsScreen,
    label: &str,
    section: &str,
    key: &str,
) {
    let Some(raw) = setting_value(screen, section, key) else {
        return;
    };
    let Some(mut value) = parse_bool(raw) else {
        return;
    };
    if ui.checkbox(&mut value, label).changed() {
        screen.draft_gus.insert(
            (section.to_owned(), key.to_owned()),
            if value { "True" } else { "False" }.into(),
        );
    }
}

fn parse_bool(value: &str) -> Option<bool> {
    if value.eq_ignore_ascii_case("true") {
        Some(true)
    } else if value.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

fn patch_ini_values(
    text: &str,
    changes: &BTreeMap<(String, String), String>,
) -> Result<String, String> {
    let mut pending = changes.clone();
    let mut current_section = String::new();
    let mut output = String::with_capacity(text.len());
    for raw in text.split_inclusive('\n') {
        let (line, ending) = if let Some(line) = raw.strip_suffix("\r\n") {
            (line, "\r\n")
        } else if let Some(line) = raw.strip_suffix('\n') {
            (line, "\n")
        } else {
            (raw, "")
        };
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            current_section = trimmed[1..trimmed.len() - 1].to_owned();
        } else if let Some((key, _)) = line.split_once('=') {
            if let Some((draft_key, value)) = pending
                .iter()
                .find(|((section, draft_key), _)| {
                    section.eq_ignore_ascii_case(&current_section)
                        && draft_key.eq_ignore_ascii_case(key.trim())
                })
                .map(|(key, value)| (key.clone(), value.clone()))
            {
                let (prefix, _) = line.split_once('=').unwrap_or((line, ""));
                output.push_str(prefix);
                output.push('=');
                output.push_str(&value);
                output.push_str(ending);
                pending.remove(&draft_key);
                continue;
            }
        }
        output.push_str(raw);
    }
    if !pending.is_empty() {
        return Err(
            "The local settings changed while editing. Refresh the account before applying.".into(),
        );
    }
    Ok(output)
}

fn create_backup(root: &Path, account_dir: &str, gus: Option<&str>) -> Result<PathBuf, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_millis();
    let path = root.join(format!("{account_dir}-{stamp}"));
    std::fs::create_dir_all(&path)
        .map_err(|error| format!("Could not create settings backup: {error}"))?;
    if let Some(gus) = gus {
        std::fs::write(path.join("GameUserSettings.ini"), gus)
            .map_err(|error| format!("Could not save settings backup: {error}"))?;
    } else {
        std::fs::write(path.join("GameUserSettings.ini.missing"), [])
            .map_err(|error| format!("Could not record missing settings file: {error}"))?;
    }
    Ok(path)
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn relative_time(timestamp: u64) -> String {
    let elapsed = now_ms().saturating_sub(timestamp) / 1_000;
    if elapsed < 60 {
        "just now".into()
    } else if elapsed < 3_600 {
        format!("{}m ago", elapsed / 60)
    } else if elapsed < 86_400 {
        format!("{}h ago", elapsed / 3_600)
    } else {
        format!("{}d ago", elapsed / 86_400)
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
