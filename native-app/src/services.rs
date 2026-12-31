//! Everything long lived the pages and windows share.

use crate::i18n::{self, Lang};
use crate::router;
use crate::update::Updates;
use clutchboard_core::stores::Stores;
use clutchboard_core::{Core, CorePaths};
use clutchboard_platform::autostart::Prefs;
use clutchboard_platform::dirs::Dirs;
use clutchboard_platform::hotkeys::Hotkeys;
use clutchboard_platform::migration;
use clutchboard_platform::overlay::OverlayConfig;
use egui::ViewportId;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// Quiet time before a changed `overlay.json` is written (sliders change it every frame).
const SAVE_AFTER: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Saver {
    generation: AtomicU64,
    writing: Mutex<()>,
}

/// Requests to the main loop from other threads and windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Bring the main window up.
    Show,
    /// Exit even when closing would only hide.
    Quit,
    /// Show or hide the `live` / `friends` panel.
    Toggle(&'static str),
    /// Show a panel if it is closed.
    ShowPanel(&'static str),
    HidePanel(&'static str),
    /// A per player window (`chat-`, `career-`, `inventory-<puuid>`) titled with the player.
    Open {
        id: String,
        title: String,
    },
    Close(String),
    /// Signed out or another account: close the chat windows.
    CloseChats,
    /// Signed in, out or switched: panels refetch.
    SessionChanged,
}

#[derive(Default)]
pub struct Mailbox {
    commands: Mutex<Vec<Command>>,
    /// Set once the window exists.
    pub ctx: OnceLock<egui::Context>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

impl Mailbox {
    pub fn send(&self, command: Command) {
        lock(&self.commands).push(command);
        self.wake();
    }

    /// Wakes the main loop.
    pub fn wake(&self) {
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    pub fn take(&self) -> Vec<Command> {
        std::mem::take(&mut *lock(&self.commands))
    }
}

#[derive(Clone)]
pub struct Services {
    pub dirs: Dirs,
    /// The one tokio runtime; `main` keeps it alive.
    pub runtime: tokio::runtime::Handle,
    /// Henrik, the archive, the local client, game settings, assets and the stores.
    pub core: Arc<Core>,
    /// For pictures.
    pub http: reqwest::Client,
    pub mail: Arc<Mailbox>,
    /// Autostart and close-to-tray.
    pub prefs: Prefs,
    /// `overlay.json`: hotkeys, opacity and panel bounds.
    pub overlay: Arc<Mutex<OverlayConfig>>,
    pub hotkeys: Arc<Mutex<Option<Hotkeys>>>,
    pub updates: Arc<Updates>,
    saver: Arc<Saver>,
}

impl Services {
    /// Reads the stores (file IO) and takes over what 0.6 left behind: call before the window opens.
    pub fn new(dirs: Dirs, runtime: tokio::runtime::Handle, mail: Arc<Mailbox>) -> Self {
        let mut paths = CorePaths::new(&dirs.roaming, &dirs.local);
        if dirs.sandboxed {
            // A sandbox never reads or writes the user's Riot and Valorant folders.
            paths.local_app_data = dirs.local.parent().map(std::path::Path::to_owned);
            paths.downloads = dirs.roaming.join("Downloads");
        }
        let _guard = runtime.enter();
        let core = Arc::new(Core::new(paths));
        take_over(&dirs, &core.stores);
        let http = reqwest::Client::builder().user_agent(concat!("ClutchBoard/", env!("CARGO_PKG_VERSION"))).build().unwrap_or_default();
        let lang = core.stores.prefs().lang.as_deref().and_then(Lang::parse).unwrap_or_else(system_lang);
        i18n::set_lang(lang);
        router::set_default_mode(core.stores.prefs().match_mode.as_deref());
        let prefs = Prefs::load(&dirs);
        let overlay = Arc::new(Mutex::new(OverlayConfig::load(dirs.roaming.join("overlay.json"))));
        Self { dirs, runtime, core, http, mail, prefs, overlay, hotkeys: Arc::default(), updates: Arc::default(), saver: Arc::default() }
    }

    /// Writes `overlay.json` off this thread once it has stopped changing.
    pub fn save_overlay(&self) {
        let generation = self.saver.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let services = self.clone();
        self.runtime.spawn(async move {
            tokio::time::sleep(SAVE_AFTER).await;
            if services.saver.generation.load(Ordering::Relaxed) == generation {
                let _ = tokio::task::spawn_blocking(move || services.flush_overlay()).await;
            }
        });
    }

    /// Writes `overlay.json` now; also the last thing before exit.
    pub fn flush_overlay(&self) {
        let _writing = lock(&self.saver.writing);
        // Copied under the config's lock, written outside it: the UI never waits for the disk.
        let contents = lock(&self.overlay).contents();
        if let Some((path, text)) = contents
            && let Err(error) = clutchboard_platform::files::write_atomic(&path, text.as_bytes())
        {
            log::warn!("overlay.json not saved: {error}");
        }
    }

    pub fn send(&self, command: Command) {
        self.mail.send(command);
    }

    /// (Re)registers the panel hotkeys. Returns the ones another program holds.
    pub fn register_hotkeys(&self) -> Vec<String> {
        let bindings = lock(&self.overlay).bindings();
        let failed = lock(&self.hotkeys).as_ref().map(|h| h.register(bindings)).unwrap_or_default();
        for key in &failed {
            log::warn!("hotkey {key} is not available");
        }
        failed
    }

    /// The match type newly opened profiles start with, remembered across restarts.
    pub fn set_match_mode(&self, mode: &str) {
        router::set_default_mode(Some(mode));
        let core = self.core.clone();
        // Read when written: two quick changes can't end up in the wrong order.
        self.runtime.spawn_blocking(move || core.stores.update_prefs(|p| p.match_mode = Some(router::default_mode().to_owned())));
    }

    /// Switches every window's language and remembers it.
    pub fn set_lang(&self, ctx: &egui::Context, lang: Lang) {
        i18n::set_lang(lang);
        let core = self.core.clone();
        self.runtime.spawn_blocking(move || core.stores.update_prefs(|p| p.lang = Some(lang.code().to_owned())));
        repaint_all(ctx);
    }
}

/// Takes over what 0.6 left behind. The old data is removed only once the new stores hold it on
/// disk; otherwise everything stays and the next start tries again.
fn take_over(dirs: &Dirs, stores: &Stores) {
    let imported = match migration::import(dirs) {
        Ok(imported) => imported,
        Err(error) => return log::warn!("previous data not imported: {error}"),
    };
    if !imported.values.is_empty() {
        let values: HashMap<String, String> = imported.values.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        if let Err(error) = stores.import_local_storage(&values) {
            return log::warn!("previous data not saved, keeping the old copy: {error}");
        }
        log::info!("imported {} stored values from the previous version", values.len());
    }
    if let Err(error) = migration::finish_webview_cleanup(dirs, &imported) {
        log::warn!("old WebView data not removed: {error}");
    }
}

pub fn repaint_all(ctx: &egui::Context) {
    for viewport in ctx.input(|i| i.raw.viewports.keys().copied().collect::<Vec<_>>()) {
        ctx.request_repaint_of(viewport);
    }
}

/// Turkish on a Turkish Windows, else English.
fn system_lang() -> Lang {
    #[cfg(windows)]
    {
        // SAFETY: no arguments, returns a language id.
        let language = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        // The low ten bits are the primary language; 0x1f is Turkish.
        if language & 0x3ff == 0x1f {
            return Lang::Tr;
        }
    }
    Lang::En
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn old_data_stays_until_the_new_stores_are_on_disk() {
        let home = std::env::temp_dir().join(format!("cb-take-over-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let dirs = Dirs::under(&home);
        let webview = dirs.local.join("WebView");
        std::fs::create_dir_all(&webview).unwrap();
        std::fs::create_dir_all(&dirs.roaming).unwrap();
        let source = dirs.roaming.join("native-migration.json");
        std::fs::write(&source, r#"{"values":{"clutchboard:recent":{"state":{"entries":[{"puuid":"a","name":"A","tag":"1","at":5}]}}}}"#).unwrap();

        // Another program holds the target without sharing: it can't be read or replaced.
        let target = dirs.roaming.join("recent.json");
        std::fs::write(&target, r#"{"version":1,"entries":[]}"#).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&target).unwrap();
        take_over(&dirs, &Stores::open(&dirs.roaming));
        assert!(webview.exists() && source.exists(), "nothing removed when saving failed");
        assert!(!dirs.roaming.join("webview-imported").exists());

        // The next start: a new process, so a new path stands in for the session's block list.
        drop(held);
        let retry = home.join("retry");
        std::fs::rename(dirs.roaming.parent().unwrap(), &retry).unwrap();
        let next = Dirs { roaming: retry.join("ClutchBoard"), local: dirs.local.clone(), sandboxed: true };
        let stores = Stores::open(&next.roaming);
        take_over(&next, &stores);
        assert_eq!(Stores::open(&next.roaming).recent().len(), 1);
        assert!(!webview.exists() && !next.roaming.join("native-migration.json").exists());
        assert!(next.roaming.join("import-backup.json").exists());
        let _ = std::fs::remove_dir_all(&home);
    }
}
