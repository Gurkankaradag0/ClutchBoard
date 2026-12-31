//! HenrikDev client: API key, rate limiting (30/min), one retry on 429 and a TTL disk cache.
//! The key is never logged or returned.

use crate::fsutil::{read_existing, set_aside, without_bom, write_atomic};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

/// 8-4-4-4-12 hex (puuid / match id).
pub fn is_uuid(s: &str) -> bool {
    s.len() == 36 && s.char_indices().all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// Expired files are only ignored on read, so old ones are removed on startup.
const PRUNE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

fn prune(dir: &Path, max_age: Duration) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > max_age);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

const BASE: &str = "https://api.henrikdev.xyz/valorant/";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ApiError {
    NoKey,
    NotFound { message: String },
    RateLimited { retry_after: u64 },
    Http { status: u16, message: String },
    Network { message: String },
}

impl ApiError {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NoKey => "noKey",
            Self::NotFound { .. } => "notFound",
            Self::RateLimited { .. } => "rateLimited",
            Self::Http { .. } => "http",
            Self::Network { .. } => "network",
        }
    }

    /// Worth one more try (the others fail the same way again).
    pub fn retryable(&self) -> bool {
        matches!(self, Self::Http { .. } | Self::Network { .. })
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoKey => f.write_str("noKey"),
            Self::NotFound { message } => write!(f, "notFound: {message}"),
            Self::RateLimited { retry_after } => write!(f, "rateLimited: {retry_after}s"),
            Self::Http { status, message } => write!(f, "http {status}: {message}"),
            Self::Network { message } => write!(f, "network: {message}"),
        }
    }
}

/// What `settings.json` says about the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyState {
    Loaded,
    /// No `settings.json`.
    Missing,
    /// The file is there but holds no key.
    NoKey,
    /// The file exists but can't be read or parsed (logged).
    Unreadable,
}

/// The whole file, so unknown fields survive a save.
fn read_settings(path: &Path) -> Result<Option<Map<String, Value>>, String> {
    let Some(bytes) = read_existing(path)? else { return Ok(None) };
    match serde_json::from_slice::<Value>(without_bom(&bytes)) {
        Ok(Value::Object(map)) => Ok(Some(map)),
        Ok(_) => Err("not a JSON object".into()),
        // Only the position: a parse message could quote file contents.
        Err(e) => Err(format!("invalid JSON at line {} column {}", e.line(), e.column())),
    }
}

fn load_key(path: &Path) -> (Option<String>, KeyState) {
    match read_settings(path) {
        Ok(None) => (None, KeyState::Missing),
        Ok(Some(map)) => match map.get("hdev_api_key").and_then(Value::as_str).map(str::trim).filter(|k| !k.is_empty()) {
            Some(k) => (Some(k.to_owned()), KeyState::Loaded),
            None => (None, KeyState::NoKey),
        },
        Err(e) => {
            log::warn!("settings.json unreadable ({}): {e}", path.display());
            (None, KeyState::Unreadable)
        }
    }
}

struct Gate {
    remaining: i64,
    reset_at: Instant,
}

/// Counted while a request sits out the quota, so the UI can say so.
struct Waiting<'a>(&'a AtomicUsize);

impl<'a> Waiting<'a> {
    fn new(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::Relaxed);
        Self(count)
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

pub struct Henrik {
    http: reqwest::Client,
    key: RwLock<Option<String>>,
    state: RwLock<KeyState>,
    /// Never held across an await: a waiting request must not hold back answered ones.
    gate: Mutex<Gate>,
    waiting: AtomicUsize,
    cache_dir: PathBuf,
    config_path: PathBuf,
}

/// Query pairs; empty values are dropped.
pub type Query<'a> = &'a [(&'a str, String)];

impl Henrik {
    /// Reads the key and prunes old cache files (does file IO).
    pub fn new(cache_dir: PathBuf, config_path: PathBuf) -> Self {
        prune(&cache_dir, PRUNE_AFTER);
        let (saved, state) = load_key(&config_path);
        // Debug builds only: a developer key from the environment.
        #[cfg(debug_assertions)]
        let saved = saved.or_else(|| std::env::var("HDEV_API_KEY").ok().filter(|k| !k.is_empty()));
        Self {
            http: reqwest::Client::builder().user_agent(concat!("ClutchBoard/", env!("CARGO_PKG_VERSION"))).timeout(Duration::from_secs(20)).build().expect("reqwest client"),
            key: RwLock::new(saved),
            state: RwLock::new(state),
            gate: Mutex::new(Gate { remaining: 30, reset_at: Instant::now() }),
            waiting: AtomicUsize::new(0),
            cache_dir,
            config_path,
        }
    }

    pub fn has_key(&self) -> bool {
        self.key.read().unwrap().is_some()
    }

    pub fn key_state(&self) -> KeyState {
        *self.state.read().unwrap()
    }

    /// Saves (or clears, when empty) the key; other fields in `settings.json` are kept.
    pub fn set_key(&self, key: &str) -> Result<(), String> {
        let key = Some(key.trim().to_owned()).filter(|k| !k.is_empty());
        let mut map = match read_settings(&self.config_path) {
            Ok(map) => map.unwrap_or_default(),
            // Readable but broken: kept beside the new one. Unreadable: the write below fails.
            Err(e) => {
                if !crate::fsutil::is_blocked(&self.config_path) {
                    set_aside(&self.config_path, &e);
                }
                Map::new()
            }
        };
        map.insert("hdev_api_key".into(), key.clone().map_or(Value::Null, Value::String));
        let body = serde_json::to_vec(&map).map_err(|e| e.to_string())?;
        write_atomic(&self.config_path, &body).map_err(|e| e.to_string())?;
        *self.state.write().unwrap() = if key.is_some() { KeyState::Loaded } else { KeyState::NoKey };
        *self.key.write().unwrap() = key;
        Ok(())
    }

    pub fn clear_cache(&self) -> Result<(), String> {
        match std::fs::remove_dir_all(&self.cache_dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    /// `<puuid>_<hash>.json` when the URL has a puuid, so a player's cache can be removed.
    fn cache_path(&self, url: &str) -> PathBuf {
        let mut h = DefaultHasher::new();
        url.hash(&mut h);
        let owner = url.split(['/', '?', '&', '=']).find(|seg| is_uuid(seg)).map(|u| format!("{u}_")).unwrap_or_default();
        self.cache_dir.join(format!("{owner}{:016x}.json", h.finish()))
    }

    pub fn forget(&self, puuids: &[String]) {
        for e in std::fs::read_dir(&self.cache_dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if puuids.iter().any(|p| name.starts_with(&format!("{p}_"))) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    /// (total bytes, bytes per puuid prefix)
    pub fn usage(&self) -> (u64, HashMap<String, u64>) {
        let mut total = 0;
        let mut per = HashMap::new();
        for e in std::fs::read_dir(&self.cache_dir).into_iter().flatten().flatten() {
            let size = e.metadata().map(|m| m.len()).unwrap_or(0);
            total += size;
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some((owner, _)) = name.split_once('_') {
                *per.entry(owner.to_owned()).or_insert(0) += size;
            }
        }
        (total, per)
    }

    /// `ttl`: `None` never expires, `Some(0)` skips the cache.
    fn read_cache(&self, url: &str, ttl: Option<u64>) -> Option<Value> {
        if ttl == Some(0) {
            return None;
        }
        let path = self.cache_path(url);
        if let Some(ttl) = ttl {
            let age = std::fs::metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or(Duration::MAX);
            if age > Duration::from_secs(ttl) {
                return None;
            }
        }
        serde_json::from_slice(&std::fs::read(path).ok()?).ok()
    }

    fn write_cache(&self, url: &str, body: &str) {
        if let Err(e) = write_atomic(&self.cache_path(url), body.as_bytes()) {
            log::debug!("cache write failed: {e}");
        }
    }

    /// Waits for the window to reset (max 60s) when the quota is used up; an answer that says
    /// there is quota again ends the wait early.
    async fn acquire(&self) {
        let started = Instant::now();
        let mut waiting = None;
        loop {
            let wait = {
                let mut gate = self.gate.lock().unwrap();
                let left = gate.reset_at.saturating_duration_since(Instant::now());
                if gate.remaining > 0 || left.is_zero() || started.elapsed() >= Duration::from_secs(60) {
                    gate.remaining = (gate.remaining - 1).max(0);
                    return;
                }
                left.min(Duration::from_millis(200))
            };
            waiting.get_or_insert_with(|| Waiting::new(&self.waiting));
            tokio::time::sleep(wait).await;
        }
    }

    fn set_quota(&self, remaining: i64, reset_secs: i64) {
        let mut gate = self.gate.lock().unwrap();
        gate.remaining = remaining;
        gate.reset_at = Instant::now() + Duration::from_secs(reset_secs.max(0) as u64);
    }

    fn update_gate(&self, headers: &reqwest::header::HeaderMap) {
        let num = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok());
        if let (Some(remaining), Some(reset)) = (num("x-ratelimit-remaining"), num("x-ratelimit-reset")) {
            self.set_quota(remaining, reset);
        }
    }

    /// Seconds until the quota resets, while a request is waiting for it.
    pub fn waiting_secs(&self) -> Option<u64> {
        if self.waiting.load(Ordering::Relaxed) == 0 {
            return None;
        }
        Some(self.gate.lock().unwrap().reset_at.saturating_duration_since(Instant::now()).as_secs() + 1)
    }

    fn url(path: &[&str], query: Query) -> String {
        let mut url = reqwest::Url::parse(BASE).expect("base url");
        url.path_segments_mut().expect("base url").pop_if_empty().extend(path);
        if query.iter().any(|(_, v)| !v.is_empty()) {
            url.query_pairs_mut().extend_pairs(query.iter().filter(|(_, v)| !v.is_empty()));
        }
        url.to_string()
    }

    /// GET returning the whole response envelope. Each path segment is encoded separately.
    pub async fn get(&self, path: &[&str], query: Query<'_>, ttl: Option<u64>, fresh: bool) -> Result<Value, ApiError> {
        let url = Self::url(path, query);
        if !fresh && let Some(hit) = self.read_cache(&url, ttl) {
            return Ok(hit);
        }
        let key = self.key.read().unwrap().clone().ok_or(ApiError::NoKey)?;

        let mut attempt = 0;
        loop {
            attempt += 1;
            self.acquire().await;
            let sent = Instant::now();
            let res = self.http.get(&url).header("Authorization", &key).send().await.map_err(|e| ApiError::Network { message: e.without_url().to_string() })?;
            self.update_gate(res.headers());
            let status = res.status().as_u16();
            // The URL holds no secret (the key is a header); `remaining` tells why a request waits.
            log::debug!(
                "GET {} -> {status} in {} ms, {} left",
                url.trim_start_matches(BASE),
                sent.elapsed().as_millis(),
                res.headers().get("x-ratelimit-remaining").and_then(|v| v.to_str().ok()).unwrap_or("?")
            );

            if status == 429 {
                let retry = ["x-ratelimit-reset", "retry-after"].iter().find_map(|h| res.headers().get(*h)?.to_str().ok()?.parse::<u64>().ok()).unwrap_or(30);
                if attempt == 1 && retry <= 60 {
                    // The next `acquire` sits out the window, visibly.
                    self.set_quota(0, retry as i64);
                    continue;
                }
                return Err(ApiError::RateLimited { retry_after: retry });
            }

            let body = res.text().await.map_err(|e| ApiError::Network { message: e.without_url().to_string() })?;
            if !(200..300).contains(&status) {
                // Error body: {"errors":[{"message":"..."}]}
                let message = serde_json::from_str::<Value>(&body).ok().and_then(|v| v.pointer("/errors/0/message").and_then(Value::as_str).map(str::to_owned)).unwrap_or_default();
                return Err(if status == 404 { ApiError::NotFound { message } } else { ApiError::Http { status, message } });
            }
            let json: Value = serde_json::from_str(&body).map_err(|e| ApiError::Network { message: e.to_string() })?;
            if ttl != Some(0) {
                self.write_cache(&url, &body);
            }
            return Ok(json);
        }
    }

    /// Test helper: puts a response in the disk cache without any network.
    #[doc(hidden)]
    pub fn seed_cache(&self, path: &[&str], query: Query<'_>, body: &str) {
        self.write_cache(&Self::url(path, query), body);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A response that had arrived stayed unprocessed while another request slept for the quota
    /// holding the gate, so pages sat on their skeleton with nothing to show why.
    #[tokio::test]
    async fn waiting_for_the_quota_is_visible_and_holds_nothing_back() {
        let dir = std::env::temp_dir().join(format!("clutchboard-gate-{}", std::process::id()));
        let henrik = Arc::new(Henrik::new(dir.join("cache"), dir.join("settings.json")));
        assert_eq!(henrik.waiting_secs(), None);
        henrik.set_quota(0, 60);
        let waiter = tokio::spawn({
            let henrik = henrik.clone();
            async move { henrik.acquire().await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(henrik.waiting_secs().is_some_and(|s| s > 55));
        let other = tokio::task::spawn_blocking({
            let henrik = henrik.clone();
            move || henrik.set_quota(10, 60)
        });
        tokio::time::timeout(Duration::from_millis(500), other).await.expect("the gate is free while waiting").unwrap();
        tokio::time::timeout(Duration::from_secs(2), waiter).await.expect("new quota ends the wait").unwrap();
        assert_eq!(henrik.waiting_secs(), None);
    }
}
