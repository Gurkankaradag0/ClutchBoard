//! Account names for the list: from local data first, then Henrik one by one while the page is open.

use super::{Account, Cloud, GameSettings, GsState, NameTag};
use crate::api::Api;
use crate::fsutil::now_ms;
use crate::henrik::ApiError;
use crate::stores::{RecentEntry, SeenPlayer};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const NAME_GAP: Duration = Duration::from_millis(2500);
pub const MISS_RETRY_MS: u64 = 7 * 86_400_000;

/// puuid -> "Name#TAG" from everything known locally.
pub fn known_names(state: Option<&GsState>, recent: &[RecentEntry], seen: &IndexMap<String, SeenPlayer>) -> HashMap<String, String> {
    // The seen players follow renames, so they win.
    let mut out = HashMap::new();
    for (puuid, n) in state.into_iter().flat_map(|s| &s.names) {
        out.insert(puuid.clone(), format!("{}#{}", n.name, n.tag));
    }
    for e in recent {
        out.insert(e.puuid.clone(), format!("{}#{}", e.name, e.tag));
    }
    for p in seen.values() {
        out.insert(p.puuid.clone(), format!("{}#{}", p.name, p.tag));
    }
    out
}

/// Accounts to look up: no known name and no miss in the last 7 days.
pub fn unnamed(accounts: &[Account], names: &HashMap<String, String>, state: &GsState, now: u64) -> Vec<String> {
    accounts.iter().filter(|a| !names.contains_key(&a.puuid) && state.name_misses.get(&a.puuid).is_none_or(|t| now as f64 - t >= MISS_RETRY_MS as f64)).map(|a| a.puuid.clone()).collect()
}

impl<C: Cloud> GameSettings<C> {
    /// Forgets names of accounts whose folder is gone (deleted here or by hand).
    pub fn forget_orphan_names(&self, signed_in: Option<&str>) -> Result<(), String> {
        let accounts = self.accounts();
        if accounts.is_empty() {
            return Ok(());
        }
        // The signed-in account may not have a folder yet.
        let live: HashSet<&str> = accounts.iter().map(|a| a.puuid.as_str()).chain(signed_in).collect();
        let state = self.state()?;
        if state.names.keys().chain(state.name_misses.keys()).all(|k| live.contains(k.as_str())) {
            return Ok(());
        }
        self.update_state(|s| {
            s.names.retain(|k, _| live.contains(k.as_str()));
            s.name_misses.retain(|k, _| live.contains(k.as_str()));
        })
        .map(drop)
    }

    /// Asks Henrik for `todo`, 2.5 s apart. `progress` gets the number still left (0 when done).
    /// Set `cancel` when the page closes.
    pub async fn lookup_names(&self, api: &Api, todo: &[String], cancel: &AtomicBool, progress: impl Fn(usize)) {
        let mut i = 0;
        while i < todo.len() && !cancel.load(Ordering::Relaxed) {
            progress(todo.len() - i);
            let puuid = &todo[i];
            let result = api.account_by_puuid(puuid).await;
            // The account may have been deleted while its request was in flight.
            let exists = self.accounts().iter().any(|a| &a.puuid == puuid);
            let saved = match result {
                Ok(acc) if exists && !acc.name.is_empty() => self.update_state(|s| {
                    s.names.insert(puuid.clone(), NameTag { name: acc.name, tag: acc.tag });
                }),
                Ok(_) => self.state(),
                Err(ApiError::NoKey | ApiError::Network { .. }) => break,
                Err(ApiError::RateLimited { retry_after }) => {
                    tokio::time::sleep(Duration::from_secs(retry_after)).await;
                    continue;
                }
                Err(_) if exists => self.update_state(|s| {
                    s.name_misses.insert(puuid.clone(), now_ms() as f64);
                }),
                Err(_) => self.state(),
            };
            if let Err(e) = saved {
                log::warn!("{e}");
            }
            i += 1;
            tokio::time::sleep(NAME_GAP).await;
        }
        progress(0);
    }
}
