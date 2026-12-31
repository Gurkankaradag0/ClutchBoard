//! Keeps the archive current. Cached matches show up immediately; newer ones are fetched until a
//! known match is reached, and "Load more" continues from the end of the archive. Henrik pages by
//! offset, which shifts as new matches arrive, so these calls skip the disk cache.
//! The UI calls `ensure` when a profile page is shown (or refreshed) and reads `state`.
//! Only the [`KEPT`] profiles read last stay in memory; the others are read from disk again.

use crate::api::{Api, PAGE_SIZE};
use crate::archive::{Archive, List, Stored, list_key, slim};
use crate::henrik::{ApiError, Henrik};
use crate::listmatch::ListMatch;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// If no known match shows up within this many matches, the list starts over.
pub const GAP_LIMIT: usize = 300;
pub const SYNC_EVERY: Duration = Duration::from_secs(2 * 60);
/// Profiles whose matches stay in memory: the one on screen and the one before it.
pub const KEPT: usize = 2;
/// A failed sync isn't retried for this long (unless `rev` changes).
const RETRY_AFTER: Duration = Duration::from_secs(10);

/// Where match pages come from (Henrik; faked in tests).
pub trait MatchSource: Send + Sync {
    fn page(&self, region: &str, puuid: &str, mode: &str, start: usize) -> impl Future<Output = Result<Vec<Value>, ApiError>> + Send;
}

impl MatchSource for Arc<Henrik> {
    async fn page(&self, region: &str, puuid: &str, mode: &str, start: usize) -> Result<Vec<Value>, ApiError> {
        Api::new(self.clone()).matches_live(region, puuid, mode, start).await
    }
}

#[derive(Debug, Clone, Default)]
pub struct ArchiveState {
    pub matches: Arc<Vec<Arc<ListMatch>>>,
    /// Changes whenever `matches` changes: recompute stats only then.
    pub version: u64,
    /// Show the skeleton (only while the archive is empty).
    pub is_pending: bool,
    pub error: Option<ApiError>,
    pub syncing: bool,
    /// New matches found so far by the running sync.
    pub found: usize,
    pub has_more: bool,
    pub loading_more: bool,
    /// The matches were dropped from memory: [`ArchiveService::reload`] brings them back.
    pub released: Option<u64>,
}

/// (matches, end reached, version)
type View = (Arc<Vec<Arc<ListMatch>>>, bool, u64);

#[derive(Clone, Default)]
struct Entry {
    view: Option<View>,
    status: Option<Status>,
    /// Version of the view that was dropped from memory.
    released: Option<u64>,
}

#[derive(Clone)]
struct Status {
    syncing: bool,
    found: usize,
    loading_more: bool,
    error: Option<ApiError>,
    failed_at: Option<Instant>,
    synced_at: Option<Instant>,
    rev: i64,
}

impl Default for Status {
    fn default() -> Self {
        Self { syncing: false, found: 0, loading_more: false, error: None, failed_at: None, synced_at: None, rev: -1 }
    }
}

type Key = (String, String);
type Hook = Box<dyn Fn() + Send + Sync>;
type MatchHook = Box<dyn Fn(&[Arc<ListMatch>]) + Send + Sync>;

#[derive(Default)]
struct Gates {
    sync: Arc<tokio::sync::Mutex<()>>,
    more: Arc<tokio::sync::Mutex<()>>,
}

pub struct ArchiveService<S: MatchSource = Arc<Henrik>> {
    pub archive: Arc<Archive>,
    source: S,
    loaded: tokio::sync::Mutex<HashMap<String, Arc<Mutex<Stored>>>>,
    entries: Mutex<HashMap<Key, Entry>>,
    gates: Mutex<HashMap<Key, Gates>>,
    /// Bumped when players are forgotten, so a running fetch doesn't write them back.
    forgotten: Mutex<HashMap<String, u64>>,
    /// Puuids by when their state was last asked for, newest first.
    recent: Mutex<Vec<String>>,
    /// Syncs and loads running per puuid: their matches stay.
    busy: Mutex<HashMap<String, usize>>,
    /// A save failed: memory may hold the only copy.
    unsaved: Mutex<HashSet<String>>,
    version: AtomicU64,
    on_change: Mutex<Option<Hook>>,
    on_matches: Mutex<Option<MatchHook>>,
}

fn id_of(v: &Value) -> Option<&str> {
    v.pointer("/metadata/match_id").and_then(Value::as_str).filter(|s| !s.is_empty())
}

/// Slimmed raw match plus its typed form; unreadable ones are skipped.
fn parse(mut raw: Value) -> Option<(Value, Arc<ListMatch>)> {
    id_of(&raw)?;
    slim(&mut raw);
    match serde::Deserialize::deserialize(&raw) {
        Ok(m) => Some((raw, Arc::new(m))),
        Err::<ListMatch, serde_json::Error>(e) => {
            log::warn!("skipped unreadable match: {e}");
            None
        }
    }
}

struct Busy<'a> {
    busy: &'a Mutex<HashMap<String, usize>>,
    puuid: String,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = busy.get_mut(&self.puuid) {
            *n -= 1;
            if *n == 0 {
                busy.remove(&self.puuid);
            }
        }
    }
}

fn view_of(s: &Stored, mode: &str) -> (Vec<Arc<ListMatch>>, bool) {
    let list = s.lists.get(list_key(mode));
    let matches = list.map(|l| l.ids.iter().filter_map(|id| s.matches.get(id).cloned()).collect()).unwrap_or_default();
    (matches, list.is_some_and(|l| l.complete))
}

impl<S: MatchSource> ArchiveService<S> {
    pub fn new(archive: Arc<Archive>, source: S) -> Self {
        Self {
            archive,
            source,
            loaded: Default::default(),
            entries: Default::default(),
            gates: Default::default(),
            forgotten: Default::default(),
            recent: Default::default(),
            busy: Default::default(),
            unsaved: Default::default(),
            version: AtomicU64::new(0),
            on_change: Default::default(),
            on_matches: Default::default(),
        }
    }

    /// Called after every change to a state (request a repaint).
    pub fn set_on_change(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self.on_change.lock().unwrap() = Some(Box::new(hook));
    }

    /// Called with published matches (the players index).
    pub fn set_on_matches(&self, hook: impl Fn(&[Arc<ListMatch>]) + Send + Sync + 'static) {
        *self.on_matches.lock().unwrap() = Some(Box::new(hook));
    }

    pub fn state(&self, puuid: &str, mode: &str) -> ArchiveState {
        self.touch(puuid);
        let entries = self.entries.lock().unwrap();
        let entry = entries.get(&(puuid.to_owned(), list_key(mode).to_owned())).cloned().unwrap_or_default();
        drop(entries);
        let loaded = entry.view.is_some();
        let (matches, complete, version) = entry.view.unwrap_or_default();
        let st = entry.status;
        let syncing = st.as_ref().is_some_and(|s| s.syncing);
        let empty = matches.is_empty();
        ArchiveState {
            is_pending: !loaded || (empty && syncing) || (empty && st.is_none()),
            error: st.as_ref().and_then(|s| s.error.clone()),
            syncing,
            found: st.as_ref().map_or(0, |s| s.found),
            has_more: !complete,
            loading_more: st.as_ref().is_some_and(|s| s.loading_more),
            matches,
            version,
            released: entry.released,
        }
    }

    fn touch(&self, puuid: &str) {
        let mut recent = self.recent.lock().unwrap();
        if puuid.is_empty() || recent.first().is_some_and(|p| p == puuid) {
            return;
        }
        recent.retain(|p| p != puuid);
        recent.insert(0, puuid.to_owned());
    }

    fn pin(&self, puuid: &str) -> Busy<'_> {
        *self.busy.lock().unwrap().entry(puuid.to_owned()).or_insert(0) += 1;
        Busy { busy: &self.busy, puuid: puuid.to_owned() }
    }

    /// Drops the matches of every profile but the `kept` newest and those that must stay. What
    /// is known about their syncs is kept.
    async fn evict(&self, kept: usize) {
        let mut loaded = self.loaded.lock().await;
        let busy = self.busy.lock().unwrap();
        let unsaved = self.unsaved.lock().unwrap();
        let recent = self.recent.lock().unwrap();
        let stays = |p: &String| busy.contains_key(p) || unsaved.contains(p) || recent.iter().take(kept).any(|r| r == p);
        loaded.retain(|p, _| stays(p));
        for (key, entry) in self.entries.lock().unwrap().iter_mut() {
            if !stays(&key.0)
                && let Some((_, _, version)) = entry.view.take()
            {
                entry.released = Some(version);
            }
        }
    }

    /// Drops all matches from memory (the window went to the tray).
    pub async fn release(&self) {
        self.evict(0).await;
    }

    /// Reads a released profile from disk again, without asking Henrik.
    pub async fn reload(&self, puuid: &str, mode: &str) {
        self.touch(puuid);
        {
            let _pin = self.pin(puuid);
            self.show_stored(&(puuid.to_owned(), list_key(mode).to_owned()), mode).await;
        }
        self.evict(KEPT).await;
    }

    /// Publishes what the archive has, unless the matches are on show already.
    async fn show_stored(&self, key: &Key, mode: &str) {
        if self.entries.lock().unwrap().get(key).is_some_and(|e| e.view.is_some()) {
            return;
        }
        let stored = self.stored(&key.0).await;
        let (matches, complete) = view_of(&stored.lock().unwrap(), mode);
        self.publish(key, matches, complete);
    }

    fn changed(&self) {
        if let Some(hook) = self.on_change.lock().unwrap().as_ref() {
            hook();
        }
    }

    fn set_status(&self, key: &Key, f: impl FnOnce(&mut Status)) {
        f(self.entries.lock().unwrap().entry(key.clone()).or_default().status.get_or_insert_with(Status::default));
        self.changed();
    }

    fn publish(&self, key: &Key, matches: Vec<Arc<ListMatch>>, complete: bool) {
        if let Some(hook) = self.on_matches.lock().unwrap().as_ref() {
            hook(&matches);
        }
        let version = self.version.fetch_add(1, Ordering::Relaxed) + 1;
        {
            let mut entries = self.entries.lock().unwrap();
            let entry = entries.entry(key.clone()).or_default();
            entry.view = Some((Arc::new(matches), complete, version));
            entry.released = None;
        }
        self.changed();
    }

    fn generation(&self, puuid: &str) -> u64 {
        self.forgotten.lock().unwrap().get(puuid).copied().unwrap_or(0)
    }

    /// Reads the player's archive once, on a worker thread.
    async fn stored(&self, puuid: &str) -> Arc<Mutex<Stored>> {
        let mut loaded = self.loaded.lock().await;
        if let Some(s) = loaded.get(puuid) {
            return s.clone();
        }
        let (archive, id) = (self.archive.clone(), puuid.to_owned());
        let stored = tokio::task::spawn_blocking(move || archive.load(&id)).await.map_err(|e| e.to_string()).and_then(|r| r).unwrap_or_else(|e| {
            log::warn!("archive load failed: {e}");
            Stored::default()
        });
        let stored = Arc::new(Mutex::new(stored));
        loaded.insert(puuid.to_owned(), stored.clone());
        stored
    }

    fn gate(&self, key: &Key) -> (Arc<tokio::sync::Mutex<()>>, Arc<tokio::sync::Mutex<()>>) {
        let mut gates = self.gates.lock().unwrap();
        let g = gates.entry(key.clone()).or_default();
        (g.sync.clone(), g.more.clone())
    }

    /// Shows the archive, then syncs if `rev` changed or the last sync is 2 minutes old.
    /// `rev` > 0 = the user hit Refresh. Safe to call often; a running sync is not repeated.
    pub async fn ensure(&self, region: &str, puuid: &str, mode: &str, rev: i64) {
        self.touch(puuid);
        {
            let _pin = self.pin(puuid);
            self.ensure_pinned(region, puuid, mode, rev).await;
        }
        self.evict(KEPT).await;
    }

    async fn ensure_pinned(&self, region: &str, puuid: &str, mode: &str, rev: i64) {
        let key = (puuid.to_owned(), list_key(mode).to_owned());
        self.show_stored(&key, mode).await;
        {
            let mut entries = self.entries.lock().unwrap();
            let st = &mut entries.entry(key.clone()).or_default().status;
            if let Some(s) = st
                && s.rev == rev
                && (s.syncing || s.synced_at.is_some_and(|t| t.elapsed() < SYNC_EVERY) || s.failed_at.is_some_and(|t| t.elapsed() < RETRY_AFTER))
            {
                return;
            }
            st.get_or_insert_with(Status::default).rev = rev;
        }
        self.sync(region, puuid, mode).await;
    }

    /// Fetches newer matches until one that's already archived, showing them as they arrive.
    pub async fn sync(&self, region: &str, puuid: &str, mode: &str) {
        let key = (puuid.to_owned(), list_key(mode).to_owned());
        let (gate, _) = self.gate(&key);
        let Ok(_running) = gate.try_lock() else {
            // Already running: wait for it instead of fetching twice.
            drop(gate.lock().await);
            return;
        };
        let _pin = self.pin(puuid);
        self.set_status(&key, |s| {
            s.syncing = true;
            s.found = 0;
            s.error = None;
        });
        match self.run_sync(&key, region, puuid, mode).await {
            Ok(found) => self.set_status(&key, |s| {
                s.syncing = false;
                s.found = found;
                s.synced_at = Some(Instant::now());
                s.failed_at = None;
            }),
            Err(error) => self.set_status(&key, |s| {
                s.syncing = false;
                s.failed_at = Some(Instant::now());
                s.error = Some(error);
            }),
        }
    }

    async fn run_sync(&self, key: &Key, region: &str, puuid: &str, mode: &str) -> Result<usize, ApiError> {
        let generation = self.generation(puuid);
        let stored = self.stored(puuid).await;
        let list: List = stored.lock().unwrap().lists.get(&key.1).cloned().unwrap_or_default();
        let known: HashSet<&str> = list.ids.iter().map(String::as_str).collect();
        let mut fresh: Vec<(Value, Arc<ListMatch>)> = Vec::new();
        let mut saved = 0;
        let mut joined = false;
        let mut complete = list.complete;
        let mut start = 0;
        while start < GAP_LIMIT {
            let page = self.source.page(region, puuid, mode, start).await?;
            let len = page.len();
            let at = page.iter().position(|m| id_of(m).is_some_and(|id| known.contains(id)));
            fresh.extend(page.into_iter().take(at.unwrap_or(len)).filter_map(parse).map(|(raw, m)| (raw, self.archive.share(m))));
            if at.is_some() || list.ids.is_empty() || len < PAGE_SIZE {
                joined = true;
                // First visit: one page. Fewer than a full page means the end of history.
                if list.ids.is_empty() && len < PAGE_SIZE {
                    complete = true;
                }
                break;
            }
            // Show partial results while catching up.
            let found = fresh.len();
            self.set_status(key, |s| s.found = found);
            // What is on show is on disk, so a match can be opened from it.
            if self.generation(puuid) == generation {
                let lists = stored.lock().unwrap().lists.clone();
                self.persist(puuid, lists, fresh[saved..].iter().map(|f| f.0.clone()).collect()).await;
                saved = fresh.len();
            }
            let mut matches: Vec<Arc<ListMatch>> = fresh.iter().map(|f| f.1.clone()).collect();
            matches.extend(view_of(&stored.lock().unwrap(), mode).0);
            self.publish(key, matches, complete);
            start += PAGE_SIZE;
        }
        if self.generation(puuid) != generation {
            return Ok(0);
        }
        let found = fresh.len();
        let (added, lists, view) = {
            let mut s = stored.lock().unwrap();
            let added: Vec<Value> = fresh.iter().filter(|(_, m)| !s.matches.contains_key(m.id())).map(|f| f.0.clone()).collect();
            let mut ids: Vec<String> = fresh.iter().map(|f| f.1.id().to_owned()).collect();
            for (_, m) in fresh {
                s.matches.insert(m.id().to_owned(), m);
            }
            if joined {
                ids.extend(list.ids.iter().cloned());
            }
            s.lists.insert(key.1.clone(), List { ids, complete: joined && complete });
            (added, s.lists.clone(), view_of(&s, mode))
        };
        self.persist(puuid, lists, added).await;
        self.publish(key, view.0, view.1);
        Ok(found)
    }

    /// Writes on a worker thread; a failed write only means refetching later.
    async fn persist(&self, puuid: &str, lists: crate::archive::Lists, added: Vec<Value>) {
        let (archive, id) = (self.archive.clone(), puuid.to_owned());
        let result = tokio::task::spawn_blocking(move || archive.save(&id, &lists, &added)).await;
        if let Err(e) = result.map_err(|e| e.to_string()).and_then(|r| r) {
            self.unsaved.lock().unwrap().insert(puuid.to_owned());
            log::warn!("archive save failed: {e}");
        }
    }

    /// One more page of older matches. Waits for a sync: the offset is only valid on a gapless list.
    pub async fn load_more(&self, region: &str, puuid: &str, mode: &str) {
        let key = (puuid.to_owned(), list_key(mode).to_owned());
        let (sync, more) = self.gate(&key);
        let Ok(_running) = more.try_lock() else {
            drop(more.lock().await);
            return;
        };
        let _after_sync = sync.lock().await;
        let pin = self.pin(puuid);
        self.set_status(&key, |s| {
            s.loading_more = true;
            s.error = None;
        });
        let generation = self.generation(puuid);
        let stored = self.stored(puuid).await;
        let list: List = stored.lock().unwrap().lists.get(&key.1).cloned().unwrap_or_default();
        match self.source.page(region, puuid, mode, list.ids.len()).await {
            Ok(page) if self.generation(puuid) == generation => {
                let len = page.len();
                let have: HashSet<&str> = list.ids.iter().map(String::as_str).collect();
                let older: Vec<(Value, Arc<ListMatch>)> =
                    page.into_iter().filter(|m| id_of(m).is_some_and(|id| !have.contains(id))).filter_map(parse).map(|(raw, m)| (raw, self.archive.share(m))).collect();
                let (added, lists, view) = {
                    let mut s = stored.lock().unwrap();
                    let added: Vec<Value> = older.iter().filter(|(_, m)| !s.matches.contains_key(m.id())).map(|f| f.0.clone()).collect();
                    let mut ids = list.ids.clone();
                    ids.extend(older.iter().map(|f| f.1.id().to_owned()));
                    for (_, m) in older {
                        s.matches.insert(m.id().to_owned(), m);
                    }
                    s.lists.insert(key.1.clone(), List { ids, complete: len < PAGE_SIZE });
                    (added, s.lists.clone(), view_of(&s, mode))
                };
                self.persist(puuid, lists, added).await;
                self.publish(&key, view.0, view.1);
                self.set_status(&key, |s| s.loading_more = false);
            }
            Ok(_) => self.set_status(&key, |s| s.loading_more = false),
            Err(error) => self.set_status(&key, |s| {
                s.loading_more = false;
                s.error = Some(error);
            }),
        }
        drop(pin);
        self.evict(KEPT).await;
    }

    /// Drops the in-memory copies (the files are removed by `Core::forget_players`).
    pub fn forget(&self, puuids: &[String]) {
        for p in puuids {
            *self.forgotten.lock().unwrap().entry(p.clone()).or_insert(0) += 1;
        }
        self.entries.lock().unwrap().retain(|k, _| !puuids.contains(&k.0));
        self.recent.lock().unwrap().retain(|p| !puuids.contains(p));
        self.unsaved.lock().unwrap().retain(|p| !puuids.contains(p));
        // A held lock means a load is in progress; the generation check covers that case.
        if let Ok(mut loaded) = self.loaded.try_lock() {
            loaded.retain(|k, _| !puuids.contains(k));
        }
        self.changed();
    }
}
