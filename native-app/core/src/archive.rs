//! Per-player match archive under `<data>/archive`.
//! `lists/<puuid>.json` holds ordered match ids per mode; `matches/<id>.json` is shared
//! between players. Deleting lists also removes matches no list references anymore.

use crate::fsutil::{read_json, write_atomic};
use crate::listmatch::ListMatch;
use crate::models::Match;
use crate::stores::same_riot_id;
use indexmap::IndexMap;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    #[serde(default)]
    pub ids: Vec<String>,
    /// The end of the player's history was reached.
    #[serde(default)]
    pub complete: bool,
}

/// Per mode (`all`, `competitive`, ...).
pub type Lists = IndexMap<String, List>;

pub fn list_key(mode: &str) -> &str {
    if mode.is_empty() { "all" } else { mode }
}

#[derive(Default)]
pub struct Stored {
    pub lists: Lists,
    pub matches: HashMap<String, Arc<ListMatch>>,
}

/// Ids are hex + dashes only, so they can't escape the archive directory.
fn safe(id: &str) -> Result<&str, String> {
    if !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') { Ok(id) } else { Err(format!("invalid id: {id}")) }
}

fn list_ids(lists: &Lists) -> impl Iterator<Item = &str> {
    lists.values().flat_map(|l| l.ids.iter().map(String::as_str))
}

/// Drops heavy fields the UI never reads (~350 KB -> ~95 KB per match).
pub fn slim(m: &mut Value) {
    if let Some(kills) = m.get_mut("kills").and_then(Value::as_array_mut) {
        for k in kills.iter_mut().filter_map(Value::as_object_mut) {
            k.shift_remove("player_locations");
        }
    }
    if let Some(rounds) = m.get_mut("rounds").and_then(Value::as_array_mut) {
        for r in rounds.iter_mut().filter_map(Value::as_object_mut) {
            r.insert("stats".into(), Value::Array(Vec::new()));
        }
    }
}

pub struct Archive {
    root: PathBuf,
    /// Serializes writes and deletes.
    lock: Mutex<()>,
    /// Matches some profile still holds, so another one doesn't parse its own copy.
    shared: Mutex<HashMap<String, Weak<ListMatch>>>,
}

impl Archive {
    pub fn new(root: PathBuf) -> Self {
        Self { root, lock: Mutex::new(()), shared: Default::default() }
    }

    fn lists_dir(&self) -> PathBuf {
        self.root.join("lists")
    }

    fn matches_dir(&self) -> PathBuf {
        self.root.join("matches")
    }

    fn list_path(&self, puuid: &str) -> Result<PathBuf, String> {
        Ok(self.lists_dir().join(format!("{}.json", safe(puuid)?)))
    }

    /// Who played under this Riot ID in any stored match. Reads every file: only for a typed ID
    /// that nobody has any more.
    pub fn players_named(&self, name: &str, tag: &str) -> Vec<String> {
        let files: Vec<PathBuf> = std::fs::read_dir(self.matches_dir()).into_iter().flatten().flatten().map(|e| e.path()).collect();
        let mut out: Vec<String> = files
            .into_par_iter()
            .filter_map(|file| read_json::<ListMatch>(&file))
            .flat_map_iter(|m| m.players.into_iter().filter(|p| !p.puuid.is_empty() && same_riot_id((&p.name, &p.tag), (name, tag))).map(|p| p.puuid))
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// One archived match by id, with its kills and rounds. Call off the UI thread.
    pub fn match_file(&self, id: &str) -> Option<Arc<Match>> {
        read_json::<Match>(&self.matches_dir().join(format!("{}.json", safe(id).ok()?))).filter(|m| m.id() == id).map(Arc::new)
    }

    fn held(&self, id: &str) -> Option<Arc<ListMatch>> {
        self.shared.lock().unwrap().get(id).and_then(Weak::upgrade)
    }

    /// The copy of this match already in memory if there is one, else `m`, remembered.
    pub fn share(&self, m: Arc<ListMatch>) -> Arc<ListMatch> {
        let mut shared = self.shared.lock().unwrap();
        if let Some(held) = shared.get(m.id()).and_then(Weak::upgrade) {
            return held;
        }
        shared.insert(m.id().to_owned(), Arc::downgrade(&m));
        m
    }

    /// Lists and matches for a player; match files are parsed in parallel. Call off the UI thread.
    pub fn load(&self, puuid: &str) -> Result<Stored, String> {
        let Some(lists) = read_json::<Lists>(&self.list_path(puuid)?) else {
            return Ok(Stored::default());
        };
        let ids: HashSet<&str> = list_ids(&lists).collect();
        let dir = self.matches_dir();
        let matches = ids
            .into_iter()
            .collect::<Vec<_>>()
            .into_par_iter()
            .filter_map(|id| {
                // Lightened right here, so full matches never pile up.
                let m = self.held(id).or_else(|| Some(self.share(Arc::new(read_json::<ListMatch>(&dir.join(format!("{}.json", safe(id).ok()?)))?))))?;
                Some((id.to_owned(), m))
            })
            .collect();
        self.shared.lock().unwrap().retain(|_, m| m.strong_count() > 0);
        Ok(Stored { lists, matches })
    }

    /// Writes any match files that don't exist yet, then the lists.
    pub fn save(&self, puuid: &str, lists: &Lists, matches: &[Value]) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap();
        let list_path = self.list_path(puuid)?;
        let md = self.matches_dir();
        for m in matches {
            let id = safe(m.pointer("/metadata/match_id").and_then(Value::as_str).unwrap_or(""))?;
            let path = md.join(format!("{id}.json"));
            if !path.exists() {
                let body = serde_json::to_vec(m).map_err(|e| e.to_string())?;
                write_atomic(&path, &body).map_err(|e| e.to_string())?;
            }
        }
        crate::fsutil::write_json(&list_path, lists)
    }

    /// Total archive size and the size of each group of players (matches counted once per group).
    pub fn usage(&self, groups: &[Vec<String>]) -> (u64, Vec<u64>) {
        let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let total = [self.lists_dir(), self.matches_dir()].iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|e| e.metadata().map(|m| m.len()).unwrap_or(0)).sum();
        let per = groups
            .iter()
            .map(|g| {
                let mut ids = HashSet::new();
                let mut bytes = 0;
                for p in g {
                    let Ok(path) = self.list_path(p) else { continue };
                    bytes += size(&path);
                    if let Some(lists) = read_json::<Lists>(&path) {
                        ids.extend(list_ids(&lists).map(str::to_owned));
                    }
                }
                bytes + ids.iter().filter(|id| safe(id).is_ok()).map(|id| size(&self.matches_dir().join(format!("{id}.json")))).sum::<u64>()
            })
            .collect();
        (total, per)
    }

    /// Removes the lists, then any match file no remaining list points to.
    pub fn delete(&self, puuids: &[String]) -> Result<(), String> {
        let _guard = self.lock.lock().unwrap();
        for p in puuids {
            let _ = std::fs::remove_file(self.list_path(p)?);
        }
        let mut keep = HashSet::new();
        for e in std::fs::read_dir(self.lists_dir()).into_iter().flatten().flatten() {
            let path = e.path();
            if path.extension().is_none_or(|x| x != "json") {
                continue;
            }
            match read_json::<Lists>(&path) {
                Some(lists) => keep.extend(list_ids(&lists).map(str::to_owned)),
                // An unreadable list could reference anything: keep all match files.
                None => return Ok(()),
            }
        }
        for e in std::fs::read_dir(self.matches_dir()).into_iter().flatten().flatten() {
            let path = e.path();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_owned();
            if !keep.contains(&stem) {
                let _ = std::fs::remove_file(path);
            }
        }
        Ok(())
    }
}
