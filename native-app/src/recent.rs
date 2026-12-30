use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_RECENT: usize = 12;
const IMPORT_FILE: &str = "native-imported.json";
const STATE_FILE: &str = "native-recent.json";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentEntry {
    pub name: String,
    pub tag: String,
    pub puuid: String,
    pub region: String,
    #[serde(default)]
    pub card: String,
    #[serde(default)]
    pub level: u64,
    #[serde(default)]
    pub tier: Option<u64>,
    #[serde(default)]
    pub tier_name: Option<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub at: u64,
}

#[derive(Default)]
pub struct RecentStore {
    path: Option<PathBuf>,
    pub entries: Vec<RecentEntry>,
}

impl RecentStore {
    pub fn load(app_data_dir: &Path) -> Self {
        let path = app_data_dir.join(STATE_FILE);
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(entries) = serde_json::from_slice::<Vec<RecentEntry>>(&bytes) {
                return Self {
                    path: Some(path),
                    entries: validate(entries),
                };
            }
        }

        let imported = app_data_dir.join(IMPORT_FILE);
        let entries = read_imported_recent(&imported).unwrap_or_default();
        let store = Self {
            path: Some(path),
            entries: validate(entries),
        };
        let _ = store.persist();
        store
    }

    /// Adds or refreshes recent-player metadata, returning puuids evicted by the 12-entry limit.
    pub fn remember(&mut self, mut entry: RecentEntry) -> Vec<String> {
        let old_ids: std::collections::HashSet<String> =
            self.entries.iter().map(|old| old.puuid.clone()).collect();
        let prev_index = self.entries.iter().position(|old| {
            old.puuid == entry.puuid
                || (old.name.eq_ignore_ascii_case(&entry.name)
                    && old.tag.eq_ignore_ascii_case(&entry.tag))
        });
        let previous = prev_index.map(|index| self.entries.remove(index));
        entry.favorite = previous.as_ref().is_some_and(|old| old.favorite);
        entry.tier = previous.as_ref().and_then(|old| old.tier);
        entry.tier_name = previous.and_then(|old| old.tier_name);
        entry.at = now_ms();
        self.entries.insert(0, entry);

        let mut plain = 0;
        self.entries.retain(|candidate| {
            candidate.favorite || {
                plain += 1;
                plain <= MAX_RECENT
            }
        });
        let keep: std::collections::HashSet<&str> = self
            .entries
            .iter()
            .map(|entry| entry.puuid.as_str())
            .collect();
        let evicted = old_ids
            .into_iter()
            .filter(|puuid| !keep.contains(puuid.as_str()))
            .collect();
        let _ = self.persist();
        evicted
    }

    pub fn toggle_favorite(&mut self, puuid: &str) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.puuid == puuid) {
            entry.favorite = !entry.favorite;
        }
        let _ = self.persist();
    }

    pub fn remove(&mut self, puuid: &str) -> Vec<String> {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.puuid != puuid);
        let removed = if self.entries.len() < before {
            vec![puuid.to_owned()]
        } else {
            Vec::new()
        };
        let _ = self.persist();
        removed
    }

    pub fn clear_recent(&mut self) -> Vec<String> {
        let (keep, removed): (Vec<_>, Vec<_>) =
            self.entries.drain(..).partition(|entry| entry.favorite);
        self.entries = keep;
        let removed = removed.into_iter().map(|entry| entry.puuid).collect();
        let _ = self.persist();
        removed
    }

    fn persist(&self) -> Result<(), String> {
        let Some(path) = self.path.as_ref() else {
            return Ok(());
        };
        let parent = path.parent().ok_or("Invalid recent state path")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let bytes = serde_json::to_vec(&self.entries).map_err(|error| error.to_string())?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, bytes).map_err(|error| error.to_string())?;
        std::fs::rename(temp, path).map_err(|error| error.to_string())
    }
}

fn read_imported_recent(path: &Path) -> Option<Vec<RecentEntry>> {
    let bytes = std::fs::read(path).ok()?;
    let value: Value = serde_json::from_slice(&bytes).ok()?;
    if value.get("schema_version").and_then(Value::as_u64) != Some(1) {
        return None;
    }
    let entries = value
        .pointer("/values/clutchboard:recent/state/entries")?
        .as_array()?;
    Some(
        entries
            .iter()
            .filter_map(|entry| serde_json::from_value(entry.clone()).ok())
            .collect(),
    )
}

fn validate(entries: Vec<RecentEntry>) -> Vec<RecentEntry> {
    let mut seen = std::collections::HashSet::new();
    let mut plain = 0;
    entries
        .into_iter()
        .filter(|entry| {
            safe_puuid(&entry.puuid)
                && !entry.name.trim().is_empty()
                && !entry.tag.trim().is_empty()
                && !entry.region.trim().is_empty()
                && seen.insert(entry.puuid.to_ascii_lowercase())
                && (entry.favorite || {
                    plain += 1;
                    plain <= MAX_RECENT
                })
        })
        .collect()
}

fn safe_puuid(value: &str) -> bool {
    value.len() == 36
        && value
            .chars()
            .enumerate()
            .all(|(index, character)| match index {
                8 | 13 | 18 | 23 => character == '-',
                _ => character.is_ascii_hexdigit(),
            })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
