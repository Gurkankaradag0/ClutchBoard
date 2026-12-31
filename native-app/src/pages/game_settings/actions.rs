//! Everything that writes, off the UI thread, and the auto apply watcher.

use crate::i18n::{t, t_args};
use crate::services::Services;
use clutchboard_core::Core;
use clutchboard_core::game_settings::{
    Account, Backup, Category, CloudOutcome, CrosshairOp, CrosshairResult, ERR_GAME_RUNNING, ERR_PROFILE_NOT_FOUND, Gus, KeyOp, LocalOutcome, Patch, Preset, PresetData, WATCH_EVERY, WatchEvent,
};
use clutchboard_core::riot_local::ClientStatus;
use fastframe_ui::{Notification, NotificationId, Notifications};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Grows with every write, so the page reads again.
static DIRTY: AtomicU64 = AtomicU64::new(0);

pub fn dirty() -> u64 {
    DIRTY.load(Ordering::Acquire)
}

pub fn bump(ctx: &egui::Context) {
    DIRTY.fetch_add(1, Ordering::Release);
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

/// A running write. `ok` is only meaningful once `done`.
#[derive(Clone, Default)]
pub struct Job {
    done: Arc<AtomicBool>,
    ok: Arc<AtomicBool>,
}

impl Job {
    pub fn done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }
    pub fn ok(&self) -> bool {
        self.ok.load(Ordering::Relaxed)
    }
}

/// What the writes need.
#[derive(Clone)]
pub struct Env {
    pub core: Arc<Core>,
    pub runtime: tokio::runtime::Handle,
    pub ctx: egui::Context,
}

impl Env {
    pub fn new(services: &Services, ctx: &egui::Context) -> Self {
        Self { core: services.core.clone(), runtime: services.runtime.clone(), ctx: ctx.clone() }
    }

    /// Runs `work`; its result is `Job::ok`.
    pub fn run<F, Fut>(&self, work: F) -> Job
    where
        F: FnOnce(Arc<Core>, egui::Context) -> Fut,
        Fut: Future<Output = bool> + Send + 'static,
    {
        let job = Job::default();
        let (flags, ctx) = (job.clone(), self.ctx.clone());
        let future = work(self.core.clone(), self.ctx.clone());
        self.runtime.spawn(async move {
            flags.ok.store(future.await, Ordering::Relaxed);
            flags.done.store(true, Ordering::Release);
            bump(&ctx);
        });
        job
    }
}

/// A sonner toast with a description.
pub fn success(ctx: &egui::Context, message: String, description: Option<String>, id: Option<&str>) {
    let mut n = match description {
        Some(d) => Notification::success(d).title(message),
        None => Notification::success(message),
    };
    if let Some(id) = id {
        n = n.id(NotificationId::new(id));
    }
    Notifications::push(ctx, n);
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

pub fn error(ctx: &egui::Context, message: String) {
    Notifications::push(ctx, Notification::error(message));
    ctx.request_repaint_of(egui::ViewportId::ROOT);
}

fn failed(ctx: &egui::Context, message: &str) -> bool {
    error(ctx, t_args("gs.apply.failed", &[("message", &message)]));
    false
}

fn fallback_name() -> &'static str {
    t("gs.crosshair.defaultName")
}

pub fn state_change(env: &Env, change: impl FnOnce(&Core) -> Result<(), String> + Send + 'static) -> Job {
    env.run(|core, ctx| async move {
        match tokio::task::spawn_blocking(move || change(&core)).await {
            Ok(Ok(())) => true,
            Ok(Err(e)) => failed(&ctx, &e),
            Err(e) => failed(&ctx, &e.to_string()),
        }
    })
}

/// `ApplyDialog`: a preset, or another account's settings, to the chosen accounts.
pub fn apply(env: &Env, targets: Vec<Account>, client: Option<ClientStatus>, data: PresetData, cats: Vec<Category>, label: String) -> Job {
    env.run(|core, ctx| async move {
        let mut results = Vec::new();
        for account in &targets {
            match core.game_settings.apply_to(account, client.as_ref(), &data, &cats, &label, fallback_name()).await {
                Ok(r) => results.push(r),
                Err(e) => {
                    failed(&ctx, &e);
                    break;
                }
            }
        }
        if results.is_empty() {
            return false;
        }
        let pending = results.iter().filter(|r| r.cloud == CloudOutcome::Pending).count();
        let mut notes = Vec::new();
        if pending > 0 {
            notes.push(t_args("gs.apply.pendingInfo", &[("count", &pending)]));
        }
        if results.iter().any(|r| r.crosshair == Some(CrosshairResult::Full)) {
            notes.push(t("gs.apply.crosshairFull").to_owned());
        }
        if results.iter().any(|r| r.local == LocalOutcome::Blocked) {
            notes.push(t("gs.apply.localBlocked").to_owned());
        }
        if results.iter().any(|r| r.cloud == CloudOutcome::Applied) && client.is_some_and(|c| c.game_running) {
            notes.push(t("gs.apply.gameRunning").to_owned());
        }
        let description = (!notes.is_empty()).then(|| notes.join(" · "));
        success(&ctx, t_args("gs.apply.done", &[("count", &results.len())]), description, None);
        true
    })
}

/// Adds one crosshair profile (from a code or the editor).
pub fn add_profile(env: &Env, account: Account, client: Option<ClientStatus>, profile: clutchboard_core::crosshair::Profile) -> Job {
    let label = format!("{}: {}", t("gs.categories.crosshair"), profile.profile_name);
    env.run(|core, ctx| async move {
        match core.game_settings.add_profile(&account, client.as_ref(), &profile, &label, fallback_name()).await {
            Ok(r) if r.crosshair == Some(CrosshairResult::Full) => error(&ctx, t("gs.apply.crosshairFull").to_owned()),
            Ok(r) => {
                let key = if r.cloud == CloudOutcome::Pending {
                    "gs.crosshair.addedPending"
                } else if r.crosshair == Some(CrosshairResult::Exists) {
                    "gs.crosshair.exists"
                } else {
                    "gs.crosshair.added"
                };
                success(&ctx, t(key).to_owned(), None, None);
            }
            Err(e) => return failed(&ctx, &e),
        }
        true
    })
}

/// Edits to existing profiles. `name` labels the pending job; `done` is the success message's key.
pub fn crosshair_ops(env: &Env, account: Account, client: Option<ClientStatus>, ops: Vec<CrosshairOp>, name: String, done: &'static str) -> Job {
    let label = format!("{}: {name}", t("gs.categories.crosshair"));
    env.run(move |core, ctx| async move {
        match core.game_settings.edit_crosshairs(&account, client.as_ref(), ops, &label).await {
            Ok(outcome) => success(&ctx, t(if outcome == CloudOutcome::Pending { "gs.crosshair.editPending" } else { done }).to_owned(), None, None),
            Err(e) if e.contains(ERR_PROFILE_NOT_FOUND) => error(&ctx, t_args("gs.crosshair.opMissing", &[("label", &name)])),
            Err(e) => return failed(&ctx, &e),
        }
        true
    })
}

pub fn key_ops(env: &Env, account: Account, client: Option<ClientStatus>, ops: Vec<KeyOp>) -> Job {
    env.run(|core, ctx| async move {
        match core.game_settings.edit_keybinds(&account, client.as_ref(), ops, t("gs.keybinds.pendingLabel")).await {
            Ok(outcome) => {
                let running = outcome == CloudOutcome::Applied && client.is_some_and(|c| c.game_running);
                let message = t(if outcome == CloudOutcome::Pending { "gs.settings.savedPending" } else { "gs.settings.saved" });
                success(&ctx, message.to_owned(), running.then(|| t("gs.apply.gameRunning").to_owned()), Some("gs-keys"));
                true
            }
            Err(e) => failed(&ctx, &e),
        }
    })
}

pub fn edit_settings(env: &Env, account: Account, client: Option<ClientStatus>, patch: Patch, gus: Option<Gus>) -> Job {
    env.run(|core, ctx| async move {
        match core.game_settings.edit_settings(&account, client.as_ref(), &patch, gus.as_ref(), t("gs.settings.pendingLabel")).await {
            Ok(r) if r.local == LocalOutcome::Blocked && r.cloud == CloudOutcome::Skipped => error(&ctx, t("gs.settings.blocked").to_owned()),
            Ok(r) => {
                let running = r.cloud == CloudOutcome::Applied && client.is_some_and(|c| c.game_running);
                let message = t(if r.cloud == CloudOutcome::Pending { "gs.settings.savedPending" } else { "gs.settings.saved" });
                success(&ctx, message.to_owned(), running.then(|| t("gs.apply.gameRunning").to_owned()), Some("gs-edit"));
            }
            Err(e) => return failed(&ctx, &e),
        }
        true
    })
}

pub fn restore(env: &Env, account: Account, backup: Backup) -> Job {
    env.run(|core, ctx| async move {
        match core.game_settings.restore_backup(&account, &backup).await {
            Ok(()) => {
                success(&ctx, t("gs.backups.restored").to_owned(), None, None);
                true
            }
            Err(e) => failed(&ctx, &e),
        }
    })
}

pub fn delete_account(env: &Env, account: Account) -> Job {
    env.run(|core, ctx| async move {
        match core.game_settings.delete_account(&account).await {
            Ok(()) => {
                success(&ctx, t("gs.delete.done").to_owned(), None, None);
                true
            }
            Err(e) if e.contains(ERR_GAME_RUNNING) => {
                error(&ctx, t("gs.delete.gameRunning").to_owned());
                false
            }
            Err(e) => failed(&ctx, &e),
        }
    })
}

/// Saves a preset into the Downloads folder.
pub fn export(env: &Env, preset: Preset) -> Job {
    env.run(|core, ctx| async move {
        match tokio::task::spawn_blocking(move || core.game_settings.export(&preset)).await {
            Ok(Ok(path)) => {
                success(&ctx, t_args("gs.export.saved", &[("path", &path.display())]), None, None);
                true
            }
            Ok(Err(e)) => {
                error(&ctx, e);
                false
            }
            Err(e) => failed(&ctx, &e.to_string()),
        }
    })
}

fn import_text(core: &Core, ctx: &egui::Context, text: Result<String, String>) -> bool {
    match text.and_then(|t| core.game_settings.import(&t)) {
        Ok(_) => {
            success(ctx, t("gs.presets.imported").to_owned(), None, None);
            true
        }
        Err(e) => {
            error(ctx, t_args("gs.presets.importFailed", &[("message", &e)]));
            false
        }
    }
}

/// The file picker, then the import. `None` path = ask.
pub fn import(env: &Env, file: Option<std::path::PathBuf>) -> Job {
    env.run(|core, ctx| async move {
        tokio::task::spawn_blocking(move || {
            let Some(path) = file.or_else(|| rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file()) else { return false };
            import_text(&core, &ctx, std::fs::read_to_string(path).map_err(|e| e.to_string()))
        })
        .await
        .unwrap_or(false)
    })
}

fn show_event(ctx: &egui::Context, event: WatchEvent) {
    match event {
        WatchEvent::Applied { preset, name, crosshair_full, game_running } => {
            let description = if crosshair_full {
                Some(t("gs.apply.crosshairFull").to_owned())
            } else if game_running {
                Some(t("gs.apply.gameRunning").to_owned())
            } else {
                None
            };
            success(ctx, t_args("gs.autoApplied", &[("preset", &preset), ("name", &name)]), description, None);
        }
        WatchEvent::OpMissing { label } => {
            Notifications::push(ctx, Notification::warning(t_args("gs.crosshair.opMissing", &[("label", &label)])));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        WatchEvent::Failed { message } => {
            failed(ctx, &message);
        }
    }
}

/// Starts the watcher once: pending changes and the default preset are applied when an account signs
/// in to the Riot Client, whatever page (if any) is on screen. Cheap to call again. The task runs
/// on the runtime, so it also works while the window is hidden in the tray.
pub fn tick_watcher(services: &Services, ctx: &egui::Context) {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    let (core, ctx) = (services.core.clone(), ctx.clone());
    services.runtime.spawn(async move {
        loop {
            let gs = core.game_settings.clone();
            let active = tokio::task::spawn_blocking(move || {
                gs.state().is_ok_and(|s| clutchboard_core::game_settings::GameSettings::<std::sync::Arc<clutchboard_core::riot_local::RiotLocal>>::watcher_active(&s))
            })
            .await
            .unwrap_or(false);
            // The client is only asked while there is something to apply.
            if active && let Ok(client) = core.game_settings.client().await {
                let events = core.game_settings.watch(client.as_ref(), fallback_name()).await;
                if !events.is_empty() {
                    bump(&ctx);
                }
                for event in events {
                    show_event(&ctx, event);
                }
            }
            tokio::time::sleep(WATCH_EVERY).await;
        }
    });
}
