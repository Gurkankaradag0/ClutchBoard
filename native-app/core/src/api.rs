//! Typed Henrik requests with the app's TTLs (seconds; `None` = forever, `0` = no cache).

use crate::henrik::{ApiError, Henrik, Query};
use crate::label::Label;
use crate::models::{Account, Match, Mmr, MmrHistoryEntry, StoredMatch};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

pub const PLATFORM: &str = "pc";
pub const PAGE_SIZE: usize = 10;

/// Henrik `mode` filter; `""` = all.
pub const MODES: [&str; 8] = ["", "competitive", "unrated", "swiftplay", "spikerush", "deathmatch", "teamdeathmatch", "premier"];

/// Label key of a mode filter in the selector.
pub fn mode_key(mode: &str) -> String {
    format!("modes.{}", if mode.is_empty() { "all" } else { mode })
}

/// The profile URL's mode: missing = competitive, `all` = everything, unknown = competitive.
pub fn parse_mode(raw: Option<&str>) -> &'static str {
    match raw.unwrap_or("competitive") {
        "all" => "",
        m => MODES.iter().find(|x| **x == m).copied().unwrap_or("competitive"),
    }
}

/// Translation `modes.<id>`, then Henrik's name, then a readable id (`skirmish_2v2` -> `Skirmish 2v2`).
pub fn queue_label(id: &str, name: &str) -> Label {
    let fallback = if name.is_empty() {
        let spaced = id.replace('_', " ");
        let mut chars = spaced.chars();
        match chars.next() {
            Some(c) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string() + chars.as_str(),
            _ => spaced,
        }
    } else {
        name.to_owned()
    };
    Label { key: Some(format!("modes.{id}")), args: Vec::new(), fallback }
}

/// `data` of the envelope, typed.
pub(crate) fn data<T: DeserializeOwned>(mut envelope: Value) -> Result<T, ApiError> {
    serde_json::from_value(envelope["data"].take()).map_err(|e| ApiError::Network { message: e.to_string() })
}

/// The `data` array; a `null` is an empty list.
pub(crate) fn items(mut envelope: Value) -> Vec<Value> {
    match envelope["data"].take() {
        Value::Array(a) => a,
        _ => Vec::new(),
    }
}

/// One odd entry is skipped instead of failing the whole page.
pub(crate) fn typed<T: DeserializeOwned>(values: Vec<Value>) -> Vec<T> {
    values.into_iter().filter_map(|v| serde_json::from_value(v).map_err(|e| log::warn!("skipped unreadable Henrik entry: {e}")).ok()).collect()
}

#[derive(Clone)]
pub struct Api {
    pub henrik: Arc<Henrik>,
    observer: Option<Observer>,
}

/// Told about every account that was looked up, to follow renames.
type Observer = Arc<dyn Fn(&Account) + Send + Sync>;

impl Api {
    pub fn new(henrik: Arc<Henrik>) -> Self {
        Self { henrik, observer: None }
    }

    pub fn observing(mut self, observer: impl Fn(&Account) + Send + Sync + 'static) -> Self {
        self.observer = Some(Arc::new(observer));
        self
    }

    pub fn observe(&self, account: &Account) {
        if let Some(observer) = &self.observer {
            observer(account);
        }
    }

    fn observed(&self, account: Result<Account, ApiError>) -> Result<Account, ApiError> {
        if let Ok(account) = &account {
            self.observe(account);
        }
        account
    }

    /// One more try after a second for network / server errors (what the screens do).
    async fn get_retry(&self, path: &[&str], query: Query<'_>, ttl: Option<u64>, fresh: bool) -> Result<Value, ApiError> {
        match self.henrik.get(path, query, ttl, fresh).await {
            Err(e) if e.retryable() => {
                tokio::time::sleep(Duration::from_secs(1)).await;
                self.henrik.get(path, query, ttl, fresh).await
            }
            r => r,
        }
    }

    pub async fn account(&self, name: &str, tag: &str, fresh: bool) -> Result<Account, ApiError> {
        self.observed(data(self.get_retry(&["v2", "account", name, tag], &[], Some(3600), fresh).await?))
    }

    pub async fn account_by_puuid(&self, puuid: &str) -> Result<Account, ApiError> {
        self.observed(data(self.henrik.get(&["v2", "by-puuid", "account", puuid], &[], Some(7 * 86400), false).await?))
    }

    /// As fresh as a lookup by name: for the profile.
    pub async fn profile_by_puuid(&self, puuid: &str, fresh: bool) -> Result<Account, ApiError> {
        self.observed(data(self.get_retry(&["v2", "by-puuid", "account", puuid], &[], Some(3600), fresh).await?))
    }

    pub async fn mmr(&self, region: &str, puuid: &str, fresh: bool) -> Result<Mmr, ApiError> {
        data(self.get_retry(&["v3", "by-puuid", "mmr", region, PLATFORM, puuid], &[], Some(300), fresh).await?)
    }

    fn match_query(mode: &str, start: usize) -> [(&'static str, String); 3] {
        [("mode", mode.to_owned()), ("size", PAGE_SIZE.to_string()), ("start", start.to_string())]
    }

    pub async fn matches(&self, region: &str, puuid: &str, mode: &str, start: usize, fresh: bool) -> Result<Vec<Arc<Match>>, ApiError> {
        let query = Self::match_query(mode, start);
        let ttl = Some(if start == 0 { 120 } else { 1800 });
        let v = self.henrik.get(&["v4", "by-puuid", "matches", region, PLATFORM, puuid], &query, ttl, fresh && start == 0).await?;
        Ok(typed::<Match>(items(v)).into_iter().map(Arc::new).collect())
    }

    /// Uncached raw page: offset pages shift as new matches come in.
    pub async fn matches_live(&self, region: &str, puuid: &str, mode: &str, start: usize) -> Result<Vec<Value>, ApiError> {
        let query = Self::match_query(mode, start);
        Ok(items(self.henrik.get(&["v4", "by-puuid", "matches", region, PLATFORM, puuid], &query, Some(0), false).await?))
    }

    /// A finished match never changes. Check the archive first (`ArchiveService::find`).
    pub async fn match_detail(&self, region: &str, id: &str) -> Result<Arc<Match>, ApiError> {
        data::<Match>(self.get_retry(&["v4", "match", region, id], &[], None, false).await?).map(Arc::new)
    }

    pub async fn stored_matches(&self, region: &str, puuid: &str, mode: &str, fresh: bool) -> Result<Vec<StoredMatch>, ApiError> {
        let query = [("mode", mode.to_owned()), ("page", "1".into()), ("size", "200".into())];
        Ok(typed(items(self.get_retry(&["v1", "by-puuid", "stored-matches", region, puuid], &query, Some(300), fresh).await?)))
    }

    pub async fn mmr_history(&self, region: &str, puuid: &str, fresh: bool) -> Result<Vec<MmrHistoryEntry>, ApiError> {
        let query = [("page", "1".to_owned()), ("size", "100".into())];
        Ok(typed(items(self.get_retry(&["v2", "by-puuid", "stored-mmr-history", region, PLATFORM, puuid], &query, Some(300), fresh).await?)))
    }
}

/// The local "tr" deployment is "eu" on Henrik.
pub fn henrik_region(region: &str) -> &str {
    if ["eu", "na", "latam", "br", "ap", "kr"].contains(&region) { region } else { "eu" }
}
