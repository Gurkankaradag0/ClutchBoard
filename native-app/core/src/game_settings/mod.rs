//! Game settings of every Valorant account on this PC.
//!
//! Roaming settings (crosshair, keys, audio, mouse...) live in Riot's cloud and are readable and
//! writable only for the account signed in to the Riot Client. Each account's config folder caches
//! them in `RiotUserSettings.ini` (no keybinds) next to machine-only video settings. So video is
//! written to the folder right away and cloud changes wait until that account signs in.
//!
//! All methods block on small file reads/writes; call them from the async runtime, not the UI thread.

pub mod files;
pub mod ini;
pub mod model;
pub mod names;
pub mod store;

pub use files::{Account, ConfigRoot, LocalFiles};
pub use model::*;
pub use store::{Backup, BackupKind, Snapshot, Store};

use crate::crosshair::Profile;
use crate::fsutil::{now_ms, write_atomic};
use crate::riot_local::{ClientStatus, RiotLocal};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const ERR_NOT_SIGNED_IN: &str = "account not signed in";
pub const ERR_PROFILE_NOT_FOUND: &str = "crosshair profile not found";
pub const ERR_GAME_RUNNING: &str = "game running";
pub const ERR_EMPTY_BACKUP: &str = "backup is empty";
/// Watcher poll while there is something to apply.
pub const WATCH_EVERY: Duration = Duration::from_secs(5);
const MAX_BACKUPS: usize = 5;
const FORMAT: &str = "clutchboard.game-settings";

/// The signed-in account (the Riot Client; faked in tests).
pub trait Cloud: Send + Sync {
    fn client_status(&self) -> impl Future<Output = Result<Option<ClientStatus>, String>> + Send;
    /// `(puuid, settings)` of the signed-in account.
    fn settings_get(&self) -> impl Future<Output = Result<Option<(String, Blob)>, String>> + Send;
    fn settings_put(&self, puuid: &str, settings: &Blob) -> impl Future<Output = Result<(), String>> + Send;
}

impl Cloud for Arc<RiotLocal> {
    async fn client_status(&self) -> Result<Option<ClientStatus>, String> {
        RiotLocal::client_status(self).await
    }

    async fn settings_get(&self) -> Result<Option<(String, Blob)>, String> {
        let Some(mut v) = RiotLocal::settings_get(self).await? else { return Ok(None) };
        let puuid = v["puuid"].as_str().unwrap_or_default().to_owned();
        let Value::Object(settings) = v["settings"].take() else { return Err("settings JSON: not an object".into()) };
        Ok(Some((puuid, settings)))
    }

    async fn settings_put(&self, puuid: &str, settings: &Blob) -> Result<(), String> {
        RiotLocal::settings_put(self, puuid, &Value::Object(settings.clone())).await
    }
}

/// An account's settings as known on this PC.
#[derive(Debug, Clone, Default)]
pub struct AccountView {
    pub blob: Blob,
    pub gus: Gus,
    /// When the cloud copy was read; `None` = only the local copy is shown.
    pub cloud_at: Option<f64>,
    pub has_ini: bool,
    pub has_keybinds: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CloudOutcome {
    Applied,
    /// Queued until that account signs in.
    Pending,
    #[default]
    Skipped,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LocalOutcome {
    Applied,
    /// The game is running on that account.
    Blocked,
    #[default]
    Skipped,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ApplyResult {
    pub cloud: CloudOutcome,
    pub local: LocalOutcome,
    pub crosshair: Option<CrosshairResult>,
}

#[derive(Debug, Clone)]
pub struct CatalogItem {
    pub setting_enum: String,
    pub category: Category,
    /// A value seen somewhere, used when adding the setting.
    pub sample: Value,
}

/// What the auto apply watcher did (show as toasts).
#[derive(Debug, Clone, PartialEq)]
pub enum WatchEvent {
    /// `gs.autoApplied {preset, name}`; detail `gs.apply.crosshairFull` or `gs.apply.gameRunning`.
    Applied { preset: String, name: String, crosshair_full: bool, game_running: bool },
    /// `gs.crosshair.opMissing {label}`
    OpMissing { label: String },
    /// `gs.apply.failed {message}`
    Failed { message: String },
}

/// Extra edits applied on top of a preset-like change.
#[derive(Debug, Clone, Copy, Default)]
pub struct Extra<'a> {
    pub ops: &'a [CrosshairOp],
    pub patch: Option<&'a Patch>,
    pub key_ops: &'a [KeyOp],
}

pub struct GameSettings<C: Cloud = Arc<RiotLocal>> {
    cloud: C,
    pub store: Store,
    pub root: ConfigRoot,
    downloads: PathBuf,
    /// Serializes read-modify-write of `state.json`.
    state_lock: Mutex<()>,
    /// Held over each read-modify-write of an account's settings, files, snapshot and backups, so
    /// two edits can't overwrite each other. Not reentrant: `_locked` helpers expect it held.
    writing: tokio::sync::Mutex<()>,
    /// Accounts the watcher already handled since the client appeared.
    handled: Mutex<HashSet<String>>,
}

/// Video lives in the files; it only goes to the cloud if the preset has video settings there too.
fn needs_cloud(data: &PresetData, cats: &[Category]) -> bool {
    cats.iter().any(|c| *c != Category::Video) || entries(&data.blob).any(|e| category_of(enum_of(e)) == Some(Category::Video))
}

pub fn export_json(p: &Preset) -> String {
    let mut out = serde_json::Map::new();
    out.insert("format".into(), FORMAT.into());
    out.insert("version".into(), 1.into());
    out.insert("name".into(), p.name.clone().into());
    out.insert("createdAt".into(), crate::json::num(p.created_at));
    if let Some(source) = &p.source {
        out.insert("source".into(), serde_json::to_value(source).unwrap_or_default());
    }
    out.insert("categories".into(), serde_json::to_value(&p.categories).unwrap_or_default());
    out.insert("data".into(), serde_json::to_value(&p.data).unwrap_or_default());
    serde_json::to_string_pretty(&out).unwrap_or_default()
}

pub fn import_json(text: &str) -> Result<Preset, String> {
    let j: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    if j["format"] != FORMAT || !j["data"]["blob"].is_object() {
        return Err("not a ClutchBoard settings file".into());
    }
    let data: PresetData = serde_json::from_value(j["data"].clone()).map_err(|e| e.to_string())?;
    let categories = j["categories"].as_array().into_iter().flatten().filter_map(|c| serde_json::from_value(c.clone()).ok()).collect();
    let source = serde_json::from_value(j["source"].clone()).ok();
    let name = match &j["name"] {
        Value::Null => "Imported".to_owned(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    Ok(Preset::new(&name, categories, data, source))
}

impl<C: Cloud> GameSettings<C> {
    /// `dir`: `<data>/game-settings`; `downloads`: where exports go.
    pub fn new(cloud: C, dir: PathBuf, root: ConfigRoot, downloads: PathBuf) -> Self {
        Self { cloud, store: Store::new(dir), root, downloads, state_lock: Mutex::new(()), writing: Default::default(), handled: Default::default() }
    }

    // ---- State ----

    pub fn state(&self) -> Result<GsState, String> {
        Ok(self.store.load("state")?.unwrap_or_default())
    }

    /// Changes and persists the state.
    pub fn update_state(&self, f: impl FnOnce(&mut GsState)) -> Result<GsState, String> {
        let _guard = self.state_lock.lock().unwrap();
        let mut state = self.state()?;
        f(&mut state);
        self.store.save("state", &state)?;
        Ok(state)
    }

    pub fn save_preset(&self, preset: Preset) -> Result<(), String> {
        self.update_state(|s| s.presets.push(preset)).map(drop)
    }

    pub fn delete_preset(&self, id: &str) -> Result<(), String> {
        self.update_state(|s| {
            s.presets.retain(|p| p.id != id);
            if s.default_id.as_deref() == Some(id) {
                s.default_id = None;
            }
        })
        .map(drop)
    }

    pub fn set_default(&self, id: Option<&str>) -> Result<(), String> {
        self.update_state(|s| s.default_id = id.map(str::to_owned)).map(drop)
    }

    pub fn set_auto_enabled(&self, on: bool) -> Result<(), String> {
        self.update_state(|s| s.auto.enabled = on).map(drop)
    }

    /// `picked` among the default preset's categories; categories it lacks stay as they were.
    pub fn set_auto_categories(&self, picked: &[Category]) -> Result<(), String> {
        self.update_state(|s| {
            let Some(available) = s.default_preset().map(|p| p.categories.clone()) else { return };
            let kept: Vec<Category> = s.auto.categories.iter().copied().filter(|c| !available.contains(c)).collect();
            s.auto.categories = picked.iter().copied().chain(kept).collect();
        })
        .map(drop)
    }

    pub fn set_excluded(&self, puuid: &str, excluded: bool) -> Result<(), String> {
        self.update_state(|s| {
            s.excluded.retain(|x| x != puuid);
            if excluded {
                s.excluded.push(puuid.to_owned());
            }
        })
        .map(drop)
    }

    pub fn remove_pending(&self, puuid: &str, index: usize) -> Result<(), String> {
        self.update_state(|s| {
            if let Some(list) = s.pending.get_mut(puuid) {
                if index < list.len() {
                    list.remove(index);
                }
                if list.is_empty() {
                    s.pending.shift_remove(puuid);
                }
            }
        })
        .map(drop)
    }

    // ---- Accounts and files ----

    pub fn accounts(&self) -> Vec<Account> {
        self.root.accounts()
    }

    pub async fn client(&self) -> Result<Option<ClientStatus>, String> {
        self.cloud.client_status().await
    }

    /// Refused while Valorant runs on that account: the game rewrites these files on exit.
    pub async fn local_write(&self, dir: &str, ini: Option<&str>, gus: Option<&str>) -> Result<(), String> {
        let _writing = self.writing.lock().await;
        self.local_write_locked(dir, ini, gus).await
    }

    async fn local_write_locked(&self, dir: &str, ini: Option<&str>, gus: Option<&str>) -> Result<(), String> {
        if let Some(c) = self.cloud.client_status().await?
            && c.game_running
            && dir.to_lowercase().starts_with(&c.puuid)
        {
            return Err(ERR_GAME_RUNNING.into());
        }
        self.root.write(dir, ini, gus)
    }

    /// Deletes the account's Valorant config folder and everything the app keeps for it.
    pub async fn delete_account(&self, account: &Account) -> Result<(), String> {
        let _writing = self.writing.lock().await;
        let puuid = account.puuid.as_str();
        if let Some(c) = self.cloud.client_status().await?
            && c.game_running
            && c.puuid == puuid
        {
            return Err(ERR_GAME_RUNNING.into());
        }
        self.root.delete(&account.dir)?;
        self.store.delete(&format!("snap-{puuid}"))?;
        self.store.delete(&format!("backup-{puuid}"))?;
        self.update_state(|s| {
            s.names.shift_remove(puuid);
            s.name_misses.shift_remove(puuid);
            s.pending.shift_remove(puuid);
            s.applied.shift_remove(puuid);
            s.excluded.retain(|x| x != puuid);
        })
        .map(drop)
    }

    fn snapshot(&self, puuid: &str) -> Option<Snapshot> {
        self.store.load(&format!("snap-{puuid}")).unwrap_or_else(|e| {
            log::warn!("{e}");
            None
        })
    }

    fn save_snapshot(&self, puuid: &str, settings: &Blob) -> Result<(), String> {
        self.store.save(&format!("snap-{puuid}"), &Snapshot { at: now_ms() as f64, settings: settings.clone() })
    }

    /// Reads the signed-in account's cloud settings and keeps them as its snapshot.
    pub async fn capture_cloud(&self) -> Result<Option<(String, Blob)>, String> {
        let _writing = self.writing.lock().await;
        let Some((puuid, settings)) = self.cloud.settings_get().await? else { return Ok(None) };
        self.save_snapshot(&puuid, &settings)?;
        Ok(Some((puuid, settings)))
    }

    /// Local files merged with the cloud snapshot (per key, the newer wins).
    pub fn account_view(&self, account: &Account) -> Result<AccountView, String> {
        let files = self.root.read(&account.dir)?;
        let snap = self.snapshot(&account.puuid);
        let cloud_at = snap.as_ref().map(|s| s.at);
        let blob = combine(files.ini.as_deref().map(ini::parse_ini), snap.map(|s| (s.at, s.settings)), account.modified as f64);
        Ok(AccountView { has_keybinds: !list(&blob, "actionMappings").is_empty(), gus: files.gus.as_deref().map(ini::parse_gus).unwrap_or_default(), has_ini: files.ini.is_some(), cloud_at, blob })
    }

    /// Keybinds with queued changes shown as if applied.
    pub fn with_pending_keys(&self, view: &AccountView, state: &GsState, puuid: &str) -> Blob {
        let ops: Vec<KeyOp> = state.pending.get(puuid).into_iter().flatten().flat_map(|j| j.key_ops.iter().flatten().cloned()).collect();
        let mut blob = view.blob.clone();
        if !ops.is_empty() {
            apply_key_ops(&mut blob, &ops);
        }
        blob
    }

    // ---- Backups ----

    pub fn backups(&self, puuid: &str) -> Vec<Backup> {
        self.store.load(&format!("backup-{puuid}")).ok().flatten().unwrap_or_default()
    }

    fn push_backup(&self, puuid: &str, mut backup: Backup) -> Result<(), String> {
        let name = format!("backup-{puuid}");
        let mut all: Vec<Backup> = self.store.load(&name)?.unwrap_or_default();
        backup.at = now_ms() as f64;
        all.insert(0, backup);
        all.truncate(MAX_BACKUPS);
        self.store.save(&name, &all)
    }

    /// Restores a backup after backing up what is there now. Cloud backups need the account
    /// signed in.
    pub async fn restore_backup(&self, account: &Account, backup: &Backup) -> Result<(), String> {
        let _writing = self.writing.lock().await;
        match (backup.kind, &backup.settings) {
            (BackupKind::Cloud, Some(settings)) if !settings.is_empty() => {
                let current = self.cloud.settings_get().await?.filter(|c| c.0 == account.puuid);
                let Some((_, current)) = current else { return Err(ERR_NOT_SIGNED_IN.into()) };
                self.push_backup(&account.puuid, Backup { at: 0.0, kind: BackupKind::Cloud, settings: Some(current), ini: None, gus: None })?;
                self.cloud.settings_put(&account.puuid, settings).await?;
                self.save_snapshot(&account.puuid, settings)
            }
            (BackupKind::Local, _) if backup.ini.is_some() || backup.gus.is_some() => {
                let files = self.root.read(&account.dir)?;
                let next = LocalFiles { ini: backup.ini.clone(), gus: backup.gus.clone() };
                self.write_with_backup(account, &files, &next).await
            }
            _ => Err(ERR_EMPTY_BACKUP.into()),
        }
    }

    // ---- Apply ----

    /// Cloud part for the signed-in account. Backs up the current settings first.
    pub async fn apply_cloud(&self, puuid: &str, data: &PresetData, cats: &[Category], fallback_name: &str, extra: Extra<'_>) -> Result<Option<CrosshairResult>, String> {
        let _writing = self.writing.lock().await;
        let current = self.cloud.settings_get().await?.filter(|c| c.0 == puuid);
        let Some((_, settings)) = current else { return Err(ERR_NOT_SIGNED_IN.into()) };
        self.push_backup(puuid, Backup { at: 0.0, kind: BackupKind::Cloud, settings: Some(settings.clone()), ini: None, gus: None })?;
        let (mut blob, crosshair) = merge_settings(&settings, data, cats, fallback_name);
        if !extra.ops.is_empty() && apply_crosshair_ops(&mut blob, extra.ops) == 0 {
            return Err(ERR_PROFILE_NOT_FOUND.into());
        }
        if let Some(patch) = extra.patch {
            apply_patch(&mut blob, patch);
        }
        if !extra.key_ops.is_empty() {
            apply_key_ops(&mut blob, extra.key_ops);
        }
        self.cloud.settings_put(puuid, &blob).await?;
        self.save_snapshot(puuid, &blob)?;
        Ok(crosshair)
    }

    /// Writes new contents over `files`, keeping a backup of what was there. Needs `writing`.
    async fn write_with_backup(&self, account: &Account, files: &LocalFiles, next: &LocalFiles) -> Result<(), String> {
        self.push_backup(&account.puuid, Backup { at: 0.0, kind: BackupKind::Local, settings: None, ini: files.ini.clone(), gus: files.gus.clone() })?;
        self.local_write_locked(&account.dir, next.ini.as_deref(), next.gus.as_deref()).await
    }

    /// Video part into the account's files; `false` when nothing changes.
    pub async fn apply_local(&self, account: &Account, data: &PresetData) -> Result<bool, String> {
        let _writing = self.writing.lock().await;
        let files = self.root.read(&account.dir)?;
        let next = ini::merge_local(&files, data);
        if next.ini.is_none() && next.gus.is_none() {
            return Ok(false);
        }
        self.write_with_backup(account, &files, &next).await?;
        Ok(true)
    }

    fn queue(&self, puuid: &str, job: Pending) -> Result<(), String> {
        self.update_state(|s| s.pending.entry(puuid.to_owned()).or_default().push(job)).map(drop)
    }

    /// Applies now what can be applied: video into the account's files, cloud settings if it's the
    /// signed-in account. Otherwise the cloud part waits in `pending`.
    pub async fn apply_to(&self, account: &Account, client: Option<&ClientStatus>, data: &PresetData, cats: &[Category], label: &str, fallback_name: &str) -> Result<ApplyResult, String> {
        let mut res = ApplyResult::default();
        if needs_cloud(data, cats) {
            if client.is_some_and(|c| c.puuid == account.puuid) {
                res.crosshair = self.apply_cloud(&account.puuid, data, cats, fallback_name, Extra::default()).await?;
                res.cloud = CloudOutcome::Applied;
            } else {
                self.queue(&account.puuid, Pending { label: label.to_owned(), categories: cats.to_vec(), data: data.clone(), at: now_ms() as f64, ..Default::default() })?;
                res.cloud = CloudOutcome::Pending;
            }
        }
        if cats.contains(&Category::Video) {
            res.local = match self.apply_local(account, data).await {
                Ok(true) => LocalOutcome::Applied,
                Ok(false) => LocalOutcome::Skipped,
                Err(e) if e.contains(ERR_GAME_RUNNING) => LocalOutcome::Blocked,
                Err(e) => return Err(e),
            };
        }
        Ok(res)
    }

    /// Adds one crosshair profile to an account (from a code or the editor).
    pub async fn add_profile(&self, account: &Account, client: Option<&ClientStatus>, profile: &Profile, label: &str, fallback_name: &str) -> Result<ApplyResult, String> {
        let value = json!({ "currentProfile": 0, "profiles": [profile_value(profile)] }).to_string();
        let mut blob = Blob::new();
        blob.insert("stringSettings".into(), json!([{ "settingEnum": PROFILE_KEY, "value": value }]));
        self.apply_to(account, client, &PresetData { blob, gus: None }, &[Category::Crosshair], label, fallback_name).await
    }

    /// Crosshair edits: right away on the signed-in account, otherwise when it signs in.
    pub async fn edit_crosshairs(&self, account: &Account, client: Option<&ClientStatus>, ops: Vec<CrosshairOp>, label: &str) -> Result<CloudOutcome, String> {
        if client.is_some_and(|c| c.puuid == account.puuid) {
            self.apply_cloud(&account.puuid, &PresetData::default(), &[], "", Extra { ops: &ops, ..Default::default() }).await?;
            return Ok(CloudOutcome::Applied);
        }
        self.queue(&account.puuid, Pending { label: label.to_owned(), categories: vec![Category::Crosshair], ops: Some(ops), at: now_ms() as f64, ..Default::default() })?;
        Ok(CloudOutcome::Pending)
    }

    /// Keybinds live only in the cloud: applied now on the signed-in account, otherwise queued
    /// (one pending job).
    pub async fn edit_keybinds(&self, account: &Account, client: Option<&ClientStatus>, ops: Vec<KeyOp>, label: &str) -> Result<CloudOutcome, String> {
        if client.is_some_and(|c| c.puuid == account.puuid) {
            self.apply_cloud(&account.puuid, &PresetData::default(), &[], "", Extra { key_ops: &ops, ..Default::default() }).await?;
            return Ok(CloudOutcome::Applied);
        }
        self.update_state(|s| {
            let list = s.pending.entry(account.puuid.clone()).or_default();
            let at = now_ms() as f64;
            match list.iter_mut().find(|j| j.key_ops.is_some()) {
                Some(job) => {
                    job.key_ops.get_or_insert_default().extend(ops);
                    job.at = at;
                }
                None => list.push(Pending { label: label.to_owned(), key_ops: Some(ops), at, ..Default::default() }),
            }
        })?;
        Ok(CloudOutcome::Pending)
    }

    /// Edits single settings. The cloud copy changes now on the signed-in account, otherwise it is
    /// queued (merged into one job). The local files are updated too, so the change shows.
    /// `gus` holds `GameUserSettings.ini` values, which only exist locally.
    pub async fn edit_settings(&self, account: &Account, client: Option<&ClientStatus>, patch: &Patch, gus: Option<&Gus>, label: &str) -> Result<ApplyResult, String> {
        let mut res = ApplyResult::default();
        if !patch.is_empty() {
            if client.is_some_and(|c| c.puuid == account.puuid) {
                self.apply_cloud(&account.puuid, &PresetData::default(), &[], "", Extra { patch: Some(patch), ..Default::default() }).await?;
                res.cloud = CloudOutcome::Applied;
            } else {
                self.update_state(|s| {
                    let list = s.pending.entry(account.puuid.clone()).or_default();
                    let at = now_ms() as f64;
                    match list.iter_mut().find(|j| j.patch.is_some() && j.ops.is_none() && j.categories.is_empty()) {
                        Some(job) => {
                            job.patch = job.patch.as_ref().map(|p| merge_patch(p, patch));
                            job.at = at;
                        }
                        None => list.push(Pending { label: label.to_owned(), patch: Some(patch.clone()), at, ..Default::default() }),
                    }
                })?;
                res.cloud = CloudOutcome::Pending;
            }
        }
        let _writing = self.writing.lock().await;
        let files = self.root.read(&account.dir)?;
        let mut next = LocalFiles::default();
        if let Some(text) = &files.ini
            && !patch.is_empty()
        {
            let mut values: IndexMap<String, Option<String>> = patch.remove.iter().map(|r| (r.clone(), None)).collect();
            for e in &patch.set {
                values.insert(e.setting_enum.clone(), Some(ini::ini_text(&e.value)));
            }
            let edited = ini::edit_ini(text, "Settings", &values);
            if &edited != text {
                next.ini = Some(edited);
            }
        }
        if let (Some(original), Some(gus)) = (&files.gus, gus) {
            let mut text = original.clone();
            for (section, values) in gus {
                let values = values.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
                text = ini::edit_ini(&text, section, &values);
            }
            if &text != original {
                next.gus = Some(text);
            }
        }
        if next.ini.is_some() || next.gus.is_some() {
            res.local = match self.write_with_backup(account, &files, &next).await {
                Ok(()) => LocalOutcome::Applied,
                Err(e) if e.contains(ERR_GAME_RUNNING) => LocalOutcome::Blocked,
                Err(e) => return Err(e),
            };
        }
        Ok(res)
    }

    // ---- Catalogs ----

    /// Every setting seen on any account on this PC, so defaults (which aren't stored) can be set.
    pub fn catalog(&self) -> Vec<CatalogItem> {
        let mut map: IndexMap<String, CatalogItem> = IndexMap::new();
        for a in self.accounts() {
            let local = self.root.read(&a.dir).ok().and_then(|f| f.ini).map(|t| ini::parse_ini(&t)).unwrap_or_default();
            let cloud = self.snapshot(&a.puuid).map(|s| s.settings).unwrap_or_default();
            for e in entries(&local).chain(entries(&cloud)) {
                let name = enum_of(e);
                if let Some(category) = category_of(name).filter(|c| *c != Category::Crosshair) {
                    map.entry(name.to_owned()).or_insert_with(|| CatalogItem { setting_enum: name.to_owned(), category, sample: e["value"].clone() });
                }
            }
        }
        map.into_values().collect()
    }

    /// Every keybind action seen in any account's cloud copy.
    pub fn action_catalog(&self) -> Vec<String> {
        let mut names: indexmap::IndexSet<String> = Default::default();
        for a in self.accounts() {
            if let Some(snap) = self.snapshot(&a.puuid) {
                names.extend(list(&snap.settings, "actionMappings").iter().filter_map(|m| m["name"].as_str().map(str::to_owned)));
            }
        }
        names.into_iter().collect()
    }

    // ---- Import / export ----

    /// Saves into the Downloads folder and returns the path.
    pub fn export(&self, preset: &Preset) -> Result<PathBuf, String> {
        let name = format!("ClutchBoard-{}.json", preset.name);
        let safe: String = name.chars().map(|c| if c.is_alphanumeric() || "-_.#".contains(c) { c } else { '_' }).collect();
        let path = self.downloads.join(safe);
        write_atomic(&path, export_json(preset).as_bytes()).map_err(|e| e.to_string())?;
        Ok(path)
    }

    pub fn import(&self, text: &str) -> Result<Preset, String> {
        let preset = import_json(text)?;
        self.save_preset(preset.clone())?;
        Ok(preset)
    }

    // ---- Watcher ----

    /// Poll the client (every `WATCH_EVERY`) only while this is true.
    pub fn watcher_active(state: &GsState) -> bool {
        (state.auto.enabled && state.default_id.is_some()) || !state.pending.is_empty()
    }

    /// Remembers the signed-in account's name for the account list.
    pub fn remember_name(&self, client: &ClientStatus) -> Result<(), String> {
        let Some(name) = client.name.clone() else { return Ok(()) };
        if self.state()?.names.get(&client.puuid).is_some_and(|n| n.name == name && Some(&n.tag) == client.tag.as_ref()) {
            return Ok(());
        }
        let tag = client.tag.clone().unwrap_or_default();
        self.update_state(|s| {
            s.names.insert(client.puuid.clone(), NameTag { name, tag });
        })
        .map(drop)
    }

    /// One watcher step: applies pending changes and the default preset once when an account signs
    /// in to the Riot Client. `client` = the latest status (`None` when closed).
    pub async fn watch(&self, client: Option<&ClientStatus>, fallback_name: &str) -> Vec<WatchEvent> {
        let Some(client) = client else {
            self.handled.lock().unwrap().clear();
            return Vec::new();
        };
        if let Err(e) = self.remember_name(client) {
            log::warn!("{e}");
        }
        let state = match self.state() {
            Ok(s) => s,
            Err(e) => {
                log::warn!("{e}");
                return Vec::new();
            }
        };
        if !Self::watcher_active(&state) || !self.handled.lock().unwrap().insert(client.puuid.clone()) {
            return Vec::new();
        }
        let puuid = client.puuid.as_str();
        let name = match &client.name {
            Some(n) => format!("{n}#{}", client.tag.as_deref().unwrap_or_default()),
            None => puuid.chars().take(8).collect(),
        };

        let queued = state.pending.get(puuid).cloned().unwrap_or_default();
        let mut jobs: Vec<(Pending, Option<String>)> = queued.iter().map(|j| (j.clone(), None)).collect();
        if let Some(def) = state.default_preset() {
            let cats: Vec<Category> = state.auto.categories.iter().copied().filter(|c| def.categories.contains(c)).collect();
            if state.auto.enabled && !cats.is_empty() && state.applied.get(puuid) != Some(&def.id) && !state.excluded.iter().any(|x| x == puuid) && def.source.as_ref().is_none_or(|s| s.puuid != puuid)
            {
                let job = Pending { label: def.name.clone(), categories: cats, data: def.data.clone(), at: now_ms() as f64, ..Default::default() };
                jobs.insert(0, (job, Some(def.id.clone())));
            }
        }
        // Keep a fresh snapshot of every account that signs in.
        if let Err(e) = self.capture_cloud().await {
            log::warn!("cloud snapshot failed: {e}");
        }
        let mut events = Vec::new();
        if jobs.is_empty() {
            return events;
        }
        for (job, preset) in &jobs {
            let extra = Extra { ops: job.ops.as_deref().unwrap_or_default(), patch: job.patch.as_ref(), key_ops: job.key_ops.as_deref().unwrap_or_default() };
            match self.apply_cloud(puuid, &job.data, &job.categories, fallback_name, extra).await {
                Ok(crosshair) => {
                    // Pending jobs wrote their video part when queued; the default preset does it
                    // now, before the game starts.
                    if preset.is_some()
                        && job.categories.contains(&Category::Video)
                        && let Some(account) = self.accounts().into_iter().find(|a| a.puuid == puuid)
                        && let Err(e) = self.apply_local(&account, &job.data).await
                    {
                        log::warn!("video settings not written: {e}");
                    }
                    events.push(WatchEvent::Applied { preset: job.label.clone(), name: name.clone(), crosshair_full: crosshair == Some(CrosshairResult::Full), game_running: client.game_running });
                }
                // Changed or deleted in game since: drop the job instead of retrying forever.
                Err(e) if e.contains(ERR_PROFILE_NOT_FOUND) => events.push(WatchEvent::OpMissing { label: job.label.clone() }),
                Err(message) => {
                    events.push(WatchEvent::Failed { message });
                    return events;
                }
            }
        }
        let applied = jobs.iter().find_map(|j| j.1.clone());
        let result = self.update_state(|s| {
            // Jobs queued while applying stay.
            if let Some(list) = s.pending.get_mut(puuid) {
                list.retain(|j| !queued.iter().any(|q| q.at == j.at && q.label == j.label));
                if list.is_empty() {
                    s.pending.shift_remove(puuid);
                }
            }
            if let Some(id) = applied {
                s.applied.insert(puuid.to_owned(), id);
            }
        });
        if let Err(message) = result {
            events.push(WatchEvent::Failed { message });
        }
        events
    }
}
