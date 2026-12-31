//! The app's own stores in the data dir: recent searches, seen players, chat read state and
//! preferences. Reads what 0.6.2 left behind when the new files don't exist yet.

use crate::fsutil::{now_ms, read_json, read_store, write_json};
use crate::json::nd;
use crate::models::{Account, Match};
use crate::stats::Mate;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Favorites don't count toward the limit.
pub const MAX_RECENT: usize = 12;
/// Seen players; the oldest drop first.
pub const MAX_SEEN: usize = 5000;
/// Former names kept per player.
pub const MAX_FORMER: usize = 5;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RecentEntry {
    #[serde(deserialize_with = "nd")]
    pub name: String,
    #[serde(deserialize_with = "nd")]
    pub tag: String,
    #[serde(deserialize_with = "nd")]
    pub puuid: String,
    #[serde(deserialize_with = "nd")]
    pub region: String,
    #[serde(deserialize_with = "nd")]
    pub card: String,
    #[serde(deserialize_with = "nd")]
    pub level: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier_name: Option<String>,
    #[serde(deserialize_with = "nd")]
    pub favorite: bool,
    #[serde(deserialize_with = "nd")]
    pub at: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SeenPlayer {
    #[serde(deserialize_with = "nd")]
    pub puuid: String,
    #[serde(deserialize_with = "nd")]
    pub name: String,
    #[serde(deserialize_with = "nd")]
    pub tag: String,
    #[serde(deserialize_with = "nd")]
    pub card: String,
    #[serde(deserialize_with = "nd")]
    pub tier: i64,
    #[serde(deserialize_with = "nd")]
    pub tier_name: String,
    #[serde(deserialize_with = "nd")]
    pub region: String,
    /// Last match (or lookup) the player showed up in.
    #[serde(deserialize_with = "nd")]
    pub seen: i64,
    /// When `name#tag` was last observed; 0 = at `seen`.
    #[serde(skip_serializing_if = "is_zero")]
    pub named: i64,
    /// Earlier Riot IDs, newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<NameTag>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NameTag {
    pub name: String,
    pub tag: String,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

/// Riot IDs ignore case.
pub fn same_riot_id(a: (&str, &str), b: (&str, &str)) -> bool {
    a.0.to_lowercase() == b.0.to_lowercase() && a.1.to_lowercase() == b.1.to_lowercase()
}

impl SeenPlayer {
    fn named_at(&self) -> i64 {
        if self.named > 0 { self.named } else { self.seen }
    }

    /// Had or has this Riot ID.
    fn was_called(&self, name: &str, tag: &str) -> bool {
        same_riot_id((&self.name, &self.tag), (name, tag)) || self.former.iter().any(|f| same_riot_id((&f.name, &f.tag), (name, tag)))
    }

    fn add_former(&mut self, name: String, tag: String) -> bool {
        if self.was_called(&name, &tag) {
            return false;
        }
        self.former.insert(0, NameTag { name, tag });
        self.former.truncate(MAX_FORMER);
        true
    }

    /// Takes in another observation of the same player: the newer name wins, whatever the order
    /// they arrive in. `false` when nothing worth saving changed.
    fn observe(&mut self, p: SeenPlayer) -> bool {
        let mut changed = false;
        let at = p.named_at();
        if at >= self.named_at() {
            if self.name != p.name || self.tag != p.tag {
                let old = (std::mem::replace(&mut self.name, p.name), std::mem::replace(&mut self.tag, p.tag));
                self.former.retain(|f| !same_riot_id((&f.name, &f.tag), (&self.name, &self.tag)));
                self.add_former(old.0, old.1);
                changed = true;
            }
            if at > self.named_at() {
                // A confirmation is only worth a write once a day (the client reports every 10 s).
                changed |= at - self.named_at() > 86_400_000;
                self.named = at;
            }
        } else {
            changed |= self.add_former(p.name, p.tag);
        }
        if p.seen > self.seen {
            // Keep the time of the name apart from the time of the last match.
            self.named = self.named_at();
            self.seen = p.seen;
            for (mine, theirs) in [(&mut self.card, p.card), (&mut self.tier_name, p.tier_name), (&mut self.region, p.region)] {
                if !theirs.is_empty() {
                    *mine = theirs;
                }
            }
            if p.tier > 0 {
                self.tier = p.tier;
            }
            changed = true;
        }
        changed
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    /// `tr` / `en`; `None` = follow the system.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Anything else the UI wants to keep.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `Name#TAG`; Riot names are 3-16 chars, tags 3-5.
pub fn parse_riot_id(raw: &str) -> Option<(String, String)> {
    let (name, tag) = raw.rsplit_once('#')?;
    let (name, tag) = (name.trim(), tag.trim());
    let ok = (3..=16).contains(&name.encode_utf16().count()) && (3..=5).contains(&tag.encode_utf16().count());
    ok.then(|| (name.to_owned(), tag.to_owned()))
}

/// Entries without a puuid match by name; two puuids are two players, even with one name.
fn same_id(a: &RecentEntry, b: &RecentEntry) -> bool {
    (a.puuid.is_empty() || b.puuid.is_empty()) && same_riot_id((&a.name, &a.tag), (&b.name, &b.tag))
}

/// The recent list shows the current names; `false` when all were.
fn mirror_names(recent: &mut [RecentEntry], seen: &IndexMap<String, SeenPlayer>) -> bool {
    let mut changed = false;
    for e in recent {
        if let Some(p) = seen.get(&e.puuid)
            && (e.name != p.name || e.tag != p.tag)
        {
            e.name.clone_from(&p.name);
            e.tag.clone_from(&p.tag);
            changed = true;
        }
    }
    changed
}

/// Union by puuid: a favorite stays one, the newer entry wins. Newest first.
fn merge_recent(into: &mut Vec<RecentEntry>, from: Vec<RecentEntry>) {
    for e in from.into_iter().filter(|e| !e.puuid.is_empty()) {
        match into.iter_mut().find(|x| x.puuid == e.puuid) {
            Some(x) => {
                let favorite = x.favorite || e.favorite;
                if e.at > x.at {
                    *x = e;
                }
                x.favorite = favorite;
            }
            None => into.push(e),
        }
    }
    into.sort_by_key(|e| std::cmp::Reverse(e.at));
}

/// Adds or refreshes; `(changed, renamed)`.
fn merge_seen(into: &mut IndexMap<String, SeenPlayer>, list: impl IntoIterator<Item = SeenPlayer>) -> (bool, bool) {
    let (mut changed, mut renamed) = (false, false);
    for mut p in list {
        // Hidden and anonymised players have no name.
        if p.puuid.is_empty() || p.name.is_empty() || p.tag.is_empty() {
            continue;
        }
        match into.get_mut(&p.puuid) {
            Some(prev) => {
                let before = (prev.name.clone(), prev.tag.clone());
                changed |= prev.observe(p);
                renamed |= before.0 != prev.name || before.1 != prev.tag;
            }
            None => {
                if p.seen == 0 {
                    p.seen = p.named;
                }
                into.insert(p.puuid.clone(), p);
                changed = true;
            }
        }
    }
    if changed && into.len() > MAX_SEEN {
        into.sort_by(|_, a, _, b| b.seen.cmp(&a.seen));
        into.truncate(MAX_SEEN);
    }
    (changed, renamed)
}

/// Zustand `persist` wrapper or the bare state.
fn state_of(v: &Value) -> &Value {
    v.get("state").unwrap_or(v)
}

fn recent_of(v: &Value) -> Vec<RecentEntry> {
    let list = if v.is_array() { Some(v) } else { state_of(v).get("entries") };
    list.and_then(Value::as_array).into_iter().flatten().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect()
}

fn seen_of(v: &Value) -> Vec<SeenPlayer> {
    let players = state_of(v).get("players").and_then(Value::as_object);
    players.into_iter().flat_map(|m| m.values()).filter_map(|p| serde_json::from_value(p.clone()).ok()).collect()
}

fn chat_of(v: &Value) -> HashMap<String, i64> {
    v.as_object().into_iter().flatten().filter_map(|(k, t)| Some((k.clone(), t.as_f64()? as i64))).collect()
}

/// `*` (everything older is read) takes the earlier time, conversations the later one.
fn merge_chat(into: &mut HashMap<String, i64>, from: HashMap<String, i64>) {
    for (cid, time) in from {
        match into.get_mut(&cid) {
            Some(t) if cid == "*" => *t = (*t).min(time),
            Some(t) => *t = (*t).max(time),
            None => {
                into.insert(cid, time);
            }
        }
    }
}

#[derive(Serialize, Deserialize, Default)]
struct RecentFile {
    version: u32,
    entries: Vec<RecentEntry>,
}

#[derive(Serialize, Deserialize, Default)]
struct PlayersFile {
    version: u32,
    players: Vec<SeenPlayer>,
}

/// Every method that changes something saves right away (atomically); call off the UI thread.
/// Readers never wait for a file: data is copied under its lock and written outside it, and
/// `writing` keeps the writes of one file in order.
pub struct Stores {
    dir: PathBuf,
    recent: Mutex<Vec<RecentEntry>>,
    seen: Mutex<IndexMap<String, SeenPlayer>>,
    chat_seen: Mutex<HashMap<String, i64>>,
    prefs: Mutex<Preferences>,
    writing: [Mutex<()>; 4],
    /// Grows when a known player's name changes.
    names_rev: AtomicU64,
}

fn save<T: Serialize + ?Sized>(path: &Path, value: &T) {
    if let Err(e) = write_json(path, value) {
        log::warn!("can't save {}: {e}", path.display());
    }
}

impl Stores {
    pub fn open(dir: &Path) -> Self {
        let imported: Value = read_json(&dir.join("native-imported.json")).unwrap_or_default();
        let values = &imported["values"];

        let recent = match read_store::<RecentFile>(&dir.join("recent.json")) {
            Some(f) => f.entries,
            None => {
                let mut list = Vec::new();
                merge_recent(&mut list, read_json::<Value>(&dir.join("native-recent.json")).map(|v| recent_of(&v)).unwrap_or_default());
                merge_recent(&mut list, recent_of(&values["clutchboard:recent"]));
                if !list.is_empty() {
                    save(&dir.join("recent.json"), &RecentFile { version: 1, entries: list.clone() });
                }
                list
            }
        };
        let seen = match read_store::<PlayersFile>(&dir.join("players.json")) {
            Some(f) => f.players.into_iter().map(|p| (p.puuid.clone(), p)).collect(),
            None => {
                let mut map = IndexMap::new();
                if merge_seen(&mut map, seen_of(&values["clutchboard:seen"])).0 {
                    save(&dir.join("players.json"), &PlayersFile { version: 1, players: map.values().cloned().collect() });
                }
                map
            }
        };
        let chat_seen = match read_store::<HashMap<String, i64>>(&dir.join("chat-seen.json")) {
            Some(m) => m,
            None => {
                // First run: older messages count as read.
                let mut map = chat_of(&values["clutchboard:chat-seen"]);
                if map.is_empty() {
                    map.insert("*".into(), now_ms() as i64);
                }
                save(&dir.join("chat-seen.json"), &map);
                map
            }
        };
        let prefs = read_store::<Preferences>(&dir.join("preferences.json")).unwrap_or_else(|| {
            let old: Value = read_json(&dir.join("native-preferences.json")).unwrap_or_default();
            let text = |v: &Value| v.as_str().map(str::to_owned);
            let lang = text(&old["language"]).or_else(|| text(&values["clutchboard:lang"])).filter(|l| l == "tr" || l == "en");
            let prefs = Preferences { lang, match_mode: text(&old["match_mode"]), ..Default::default() };
            if prefs != Preferences::default() {
                save(&dir.join("preferences.json"), &prefs);
            }
            prefs
        });
        // A recent entry can know a newer name than the last match indexed, and the other way
        // round. Only in memory: the files are written at the next change.
        let (mut recent, mut seen) = (recent, seen);
        for e in &recent {
            if let Some(p) = seen.get_mut(&e.puuid)
                && !e.name.is_empty()
                && e.at as i64 > p.named_at()
            {
                p.observe(SeenPlayer { name: e.name.clone(), tag: e.tag.clone(), named: e.at as i64, ..Default::default() });
            }
        }
        mirror_names(&mut recent, &seen);
        Self {
            names_rev: AtomicU64::new(0),
            dir: dir.to_owned(),
            recent: Mutex::new(recent),
            seen: Mutex::new(seen),
            chat_seen: Mutex::new(chat_seen),
            prefs: Mutex::new(prefs),
            writing: Default::default(),
        }
    }

    /// Old WebView localStorage (key -> JSON string), merged into what's here. Safe to repeat.
    /// `Ok` only once all four files were written and read back: the caller may then delete
    /// the source.
    pub fn import_local_storage(&self, values: &HashMap<String, String>) -> Result<(), String> {
        let json = |k: &str| values.get(k).and_then(|raw| serde_json::from_str::<Value>(raw).ok()).unwrap_or_default();
        merge_recent(&mut self.recent.lock().unwrap(), recent_of(&json("clutchboard:recent")));
        merge_seen(&mut self.seen.lock().unwrap(), seen_of(&json("clutchboard:seen")));
        merge_chat(&mut self.chat_seen.lock().unwrap(), chat_of(&json("clutchboard:chat-seen")));
        if let Some(lang) = values.get("clutchboard:lang").map(|l| l.trim_matches('"')).filter(|l| *l == "tr" || *l == "en") {
            self.prefs.lock().unwrap().lang.get_or_insert_with(|| lang.to_owned());
        }
        self.persist_recent()?;
        self.persist_seen()?;
        self.persist_chat()?;
        self.persist_prefs()
    }

    /// Writes the current value of one store and checks that the file holds it.
    fn persist<T, F>(&self, store: usize, name: &str, snapshot: impl FnOnce() -> T, file: impl FnOnce(&T) -> F) -> Result<(), String>
    where
        F: Serialize + for<'de> Deserialize<'de>,
    {
        let _writing = self.writing[store].lock().unwrap();
        let value = file(&snapshot());
        let path = self.dir.join(name);
        let fail = |e: String| {
            log::warn!("can't save {}: {e}", path.display());
            format!("{name}: {e}")
        };
        write_json(&path, &value).map_err(&fail)?;
        let back: F = read_json(&path).ok_or_else(|| fail("can't be read back".into()))?;
        let json = |v: &F| serde_json::to_value(v).ok();
        if json(&back) != json(&value) {
            return Err(fail("reads back differently".into()));
        }
        Ok(())
    }

    fn persist_recent(&self) -> Result<(), String> {
        self.persist(0, "recent.json", || self.recent(), |e| RecentFile { version: 1, entries: e.clone() })
    }

    fn persist_seen(&self) -> Result<(), String> {
        self.persist(1, "players.json", || self.with_seen(|m| m.values().cloned().collect::<Vec<_>>()), |p| PlayersFile { version: 1, players: p.clone() })
    }

    fn persist_chat(&self) -> Result<(), String> {
        self.persist(2, "chat-seen.json", || self.chat_seen(), Clone::clone)
    }

    fn persist_prefs(&self) -> Result<(), String> {
        self.persist(3, "preferences.json", || self.prefs(), Clone::clone)
    }

    // ---- Recent searches ----

    pub fn recent(&self) -> Vec<RecentEntry> {
        self.recent.lock().unwrap().clone()
    }

    /// Changes the list and returns the puuids that are no longer in it.
    fn change_recent(&self, f: impl FnOnce(&mut Vec<RecentEntry>)) -> Vec<String> {
        let dropped = {
            let mut entries = self.recent.lock().unwrap();
            let before: Vec<String> = entries.iter().map(|e| e.puuid.clone()).collect();
            f(&mut entries);
            let keep: HashSet<&str> = entries.iter().map(|e| e.puuid.as_str()).collect();
            before.into_iter().filter(|p| !keep.contains(p.as_str())).collect()
        };
        // A failure is logged by `persist`.
        let _ = self.persist_recent();
        dropped
    }

    /// Puts a searched player first (`favorite` and `at` of the argument are ignored). Returns the
    /// dropped puuids.
    pub fn remember(&self, entry: RecentEntry) -> Vec<String> {
        self.change_recent(|entries| {
            let prev = entries.iter().position(|x| x.puuid == entry.puuid || same_id(x, &entry)).map(|i| entries.remove(i));
            let mut next = entry;
            next.favorite = prev.as_ref().is_some_and(|p| p.favorite);
            if let Some(p) = prev {
                next.tier = next.tier.or(p.tier);
                next.tier_name = next.tier_name.or(p.tier_name);
            }
            next.at = now_ms();
            // A cached account answer can be older than the last match seen.
            if let Some((name, tag)) = self.current_name(&next.puuid) {
                (next.name, next.tag) = (name, tag);
            }
            entries.insert(0, next);
            let mut plain = 0;
            entries.retain(|x| {
                x.favorite || {
                    plain += 1;
                    plain <= MAX_RECENT
                }
            });
        })
    }

    pub fn patch(&self, puuid: &str, f: impl FnOnce(&mut RecentEntry)) {
        self.change_recent(|entries| {
            if let Some(e) = entries.iter_mut().find(|x| x.puuid == puuid) {
                f(e);
            }
        });
    }

    pub fn toggle_favorite(&self, puuid: &str) {
        self.patch(puuid, |e| e.favorite = !e.favorite);
    }

    pub fn remove(&self, puuid: &str) -> Vec<String> {
        self.change_recent(|e| e.retain(|x| x.puuid != puuid))
    }

    /// Removes the non-favorites.
    pub fn clear(&self) -> Vec<String> {
        self.change_recent(|e| e.retain(|x| x.favorite))
    }

    pub fn clear_favorites(&self) -> Vec<String> {
        self.change_recent(|e| e.retain(|x| !x.favorite))
    }

    pub fn clear_all(&self) -> Vec<String> {
        self.change_recent(Vec::clear)
    }

    // ---- Seen players (autocomplete) ----

    pub fn with_seen<T>(&self, f: impl FnOnce(&IndexMap<String, SeenPlayer>) -> T) -> T {
        f(&self.seen.lock().unwrap())
    }

    pub fn seen_count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub fn add_seen(&self, list: impl IntoIterator<Item = SeenPlayer>) {
        let (changed, renamed) = merge_seen(&mut self.seen.lock().unwrap(), list);
        if changed {
            let _ = self.persist_seen();
        }
        if renamed {
            self.names_rev.fetch_add(1, Ordering::Relaxed);
            let mirrored = mirror_names(&mut self.recent.lock().unwrap(), &self.seen.lock().unwrap());
            if mirrored {
                let _ = self.persist_recent();
            }
        }
    }

    // ---- Riot IDs ----

    /// A looked up account, as old as Henrik says its data is.
    pub fn observe_account(&self, a: &Account) {
        let named = crate::time::parse_ms(&a.updated_at).filter(|t| *t > 0).unwrap_or_else(|| now_ms() as i64);
        self.add_seen([SeenPlayer { puuid: a.puuid.clone(), name: a.name.clone(), tag: a.tag.clone(), card: a.card.clone(), region: a.region.clone(), named, ..Default::default() }]);
    }

    /// What the running client calls players right now. Only known players are followed.
    pub fn observe_live<'a>(&self, names: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>) {
        let named = now_ms() as i64;
        let known: Vec<SeenPlayer> = {
            let seen = self.seen.lock().unwrap();
            names
                .into_iter()
                .filter(|n| seen.contains_key(n.0))
                .map(|(puuid, name, tag)| SeenPlayer { puuid: puuid.to_owned(), name: name.to_owned(), tag: tag.to_owned(), named, ..Default::default() })
                .collect()
        };
        if !known.is_empty() {
            self.add_seen(known);
        }
    }

    pub fn current_name(&self, puuid: &str) -> Option<(String, String)> {
        self.seen.lock().unwrap().get(puuid).map(|p| (p.name.clone(), p.tag.clone()))
    }

    /// Everyone known to have, or have had, this Riot ID.
    pub fn owners_of(&self, name: &str, tag: &str) -> Vec<String> {
        let mut out: Vec<String> = self.seen.lock().unwrap().values().filter(|p| p.was_called(name, tag)).map(|p| p.puuid.clone()).collect();
        for e in self.recent.lock().unwrap().iter() {
            if !e.puuid.is_empty() && same_riot_id((&e.name, &e.tag), (name, tag)) && !out.contains(&e.puuid) {
                out.push(e.puuid.clone());
            }
        }
        out
    }

    /// Recompute what shows player names when this changes.
    pub fn names_rev(&self) -> u64 {
        self.names_rev.load(Ordering::Relaxed)
    }

    /// Lists the people in these matches under today's names: the matches keep those of their day.
    pub fn rename_mates(&self, matches: &[Arc<Match>], mates: &mut [Mate]) {
        // Matches read from the archive may know names the index doesn't yet.
        self.index_matches(matches);
        let seen = self.seen.lock().unwrap();
        for mate in mates {
            if let Some(p) = seen.get(&mate.puuid) {
                mate.name.clone_from(&p.name);
                mate.tag.clone_from(&p.tag);
            }
        }
    }

    /// Indexes everyone in these matches.
    pub fn index_matches<M: Borrow<Match>>(&self, matches: &[M]) {
        let now = now_ms() as i64;
        self.add_seen(matches.iter().flat_map(|m| {
            let m: &Match = m.borrow();
            let seen = crate::time::parse_ms(&m.metadata.started_at).filter(|t| *t != 0).unwrap_or(now);
            m.players.iter().map(move |p| SeenPlayer {
                puuid: p.puuid.clone(),
                name: p.name.clone(),
                tag: p.tag.clone(),
                card: p.customization.card.clone(),
                tier: p.tier.id,
                tier_name: p.tier.name.clone(),
                region: m.metadata.region.clone(),
                seen,
                ..Default::default()
            })
        }));
    }

    pub fn clear_seen(&self) {
        self.seen.lock().unwrap().clear();
        let _ = self.persist_seen();
    }

    // ---- Chat read state ----

    /// conversation id -> time of the last read message (`*` = default).
    pub fn chat_seen(&self) -> HashMap<String, i64> {
        self.chat_seen.lock().unwrap().clone()
    }

    /// Only moves forward.
    pub fn mark_seen(&self, cid: &str, time: i64) {
        {
            let mut chat = self.chat_seen.lock().unwrap();
            if chat.get(cid).copied().unwrap_or(0) >= time {
                return;
            }
            chat.insert(cid.to_owned(), time);
        }
        let _ = self.persist_chat();
    }

    // ---- Preferences ----

    pub fn prefs(&self) -> Preferences {
        self.prefs.lock().unwrap().clone()
    }

    pub fn update_prefs(&self, f: impl FnOnce(&mut Preferences)) {
        f(&mut self.prefs.lock().unwrap());
        let _ = self.persist_prefs();
    }
}
