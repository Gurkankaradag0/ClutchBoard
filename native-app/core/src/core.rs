//! Everything wired together over one data dir.

use crate::api::Api;
use crate::archive::Archive;
use crate::assets::Assets;
use crate::game_settings::{ConfigRoot, GameSettings};
use crate::henrik::{ApiError, Henrik};
use crate::local::LobbyIntel;
use crate::models::Match;
use crate::profile::{self, Profile};
use crate::riot_local::RiotLocal;
use crate::stores::{RecentEntry, Stores};
use crate::suggest::{Suggestion, suggest};
use crate::sync::ArchiveService;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Where things live. Build with [`CorePaths::new`] and override fields for tests.
#[derive(Debug, Clone)]
pub struct CorePaths {
    /// `%APPDATA%\ClutchBoard`: settings, stores, archive, game settings.
    pub data: PathBuf,
    /// Henrik's disk cache.
    pub cache: PathBuf,
    /// `%LOCALAPPDATA%`: the Riot lockfile and Valorant's config folders (written by game
    /// settings). `None` = behave as if neither exists.
    pub local_app_data: Option<PathBuf>,
    /// Where exports are saved.
    pub downloads: PathBuf,
}

impl CorePaths {
    /// `roaming` / `local` are the app's own folders (`clutchboard_platform::dirs`).
    pub fn new(roaming: &Path, local: &Path) -> Self {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        Self {
            data: roaming.to_owned(),
            cache: local.join("Cache").join("henrik"),
            local_app_data: env("LOCALAPPDATA"),
            downloads: env("USERPROFILE").map_or_else(|| roaming.to_owned(), |p| p.join("Downloads")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClearRecent {
    /// Non-favorites.
    Others,
    Favorites,
    All,
}

/// Bytes, for the settings screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorageUsage {
    /// The whole Henrik cache.
    pub cache: u64,
    /// The whole archive.
    pub archive: u64,
    /// Non-favorites, favorites, everyone in the recent list.
    pub groups: [u64; 3],
}

pub struct Core {
    pub paths: CorePaths,
    pub api: Api,
    pub riot: Arc<RiotLocal>,
    pub archive: Arc<ArchiveService>,
    pub game_settings: Arc<GameSettings>,
    pub assets: Arc<Assets>,
    pub stores: Arc<Stores>,
    pub lobby: Arc<LobbyIntel>,
}

impl Core {
    /// Reads the stores and settings (file IO): call off the UI thread.
    pub fn new(paths: CorePaths) -> Self {
        let henrik = Arc::new(Henrik::new(paths.cache.clone(), paths.data.join("settings.json")));
        let riot = Arc::new(RiotLocal::new(paths.local_app_data.clone()));
        let stores = Arc::new(Stores::open(&paths.data));
        let archive = Arc::new(ArchiveService::new(Arc::new(Archive::new(paths.data.join("archive"))), henrik.clone()));
        let index = stores.clone();
        archive.set_on_matches(move |m| index.index_matches(m));
        let game_settings = Arc::new(GameSettings::new(riot.clone(), paths.data.join("game-settings"), ConfigRoot::under(paths.local_app_data.as_deref()), paths.downloads.clone()));
        let names = stores.clone();
        let api = Api::new(henrik).observing(move |a| names.observe_account(a));
        Self { paths, api, riot, archive, game_settings, assets: Arc::new(Assets::new()), stores, lobby: Default::default() }
    }

    pub fn henrik(&self) -> &Arc<Henrik> {
        &self.api.henrik
    }

    /// The copy in memory or in the archive if there is one, else Henrik (kept forever).
    pub async fn match_detail(&self, region: &str, id: &str) -> Result<Arc<Match>, ApiError> {
        let m = match self.archive.find(id) {
            Some(m) => m,
            None => {
                let (archive, wanted) = (self.archive.archive.clone(), id.to_owned());
                match tokio::task::spawn_blocking(move || archive.match_file(&wanted)).await.ok().flatten() {
                    Some(m) => m,
                    None => self.api.match_detail(region, id).await?,
                }
            }
        };
        self.stores.index_matches(std::slice::from_ref(&m));
        Ok(m)
    }

    /// The account behind a profile, see [`profile::open`].
    pub async fn open_profile(&self, name: &str, tag: &str, puuid: Option<&str>, fresh: bool) -> Result<Profile, ApiError> {
        profile::open(&self.api, &self.stores, &self.archive.archive, name, tag, puuid, fresh).await
    }

    pub fn suggestions(&self, raw: &str) -> Vec<Suggestion> {
        let recent = self.stores.recent();
        self.stores.with_seen(|seen| suggest(raw, &recent, seen))
    }

    /// Deletes the players' archives and cached Henrik responses.
    pub fn forget_players(&self, puuids: &[String]) -> Result<(), String> {
        if puuids.is_empty() {
            return Ok(());
        }
        self.archive.forget(puuids);
        self.henrik().forget(puuids);
        self.archive.archive.delete(puuids)
    }

    fn forget_dropped(&self, puuids: Vec<String>) {
        if let Err(e) = self.forget_players(&puuids) {
            log::warn!("can't delete archives: {e}");
        }
    }

    /// The recent list owns the archives: whoever leaves it is forgotten.
    pub fn remember_player(&self, entry: RecentEntry) {
        let dropped = self.stores.remember(entry);
        self.forget_dropped(dropped);
    }

    pub fn remove_player(&self, puuid: &str) {
        let dropped = self.stores.remove(puuid);
        self.forget_dropped(dropped);
    }

    pub fn clear_recent(&self, which: ClearRecent) {
        let dropped = match which {
            ClearRecent::Others => self.stores.clear(),
            ClearRecent::Favorites => self.stores.clear_favorites(),
            ClearRecent::All => self.stores.clear_all(),
        };
        self.forget_dropped(dropped);
    }

    pub fn storage_usage(&self) -> StorageUsage {
        let recent = self.stores.recent();
        let ids = |f: &dyn Fn(&RecentEntry) -> bool| recent.iter().filter(|e| f(e)).map(|e| e.puuid.clone()).collect::<Vec<_>>();
        let groups = [ids(&|e| !e.favorite), ids(&|e| e.favorite), ids(&|_| true)];
        let (cache, cache_per) = self.henrik().usage();
        let (archive, archive_per) = self.archive.archive.usage(&groups);
        let mut out = StorageUsage { cache, archive, groups: [0; 3] };
        for (i, group) in groups.iter().enumerate() {
            out.groups[i] = archive_per.get(i).copied().unwrap_or(0) + group.iter().filter_map(|p| cache_per.get(p)).sum::<u64>();
        }
        out
    }
}
