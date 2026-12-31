#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "shots")]
mod fixtures;
mod fonts;
#[allow(dead_code)] // shared API for the pages
mod i18n;
mod icons;
#[allow(dead_code)] // shared API for the pages
mod images;
mod local_data;
mod look;
mod overlays;
mod pages;
#[allow(dead_code)] // shared API for the pages
mod query;
mod router;
mod scroll;
mod services;
mod shell;
#[cfg(feature = "shots")]
mod shots;
mod splash;
mod text;
#[allow(dead_code)] // shared API for the pages
mod theme;
mod update;
#[allow(dead_code)] // shared API for the pages
mod widgets;

use clutchboard_platform::dirs::Dirs;
use clutchboard_platform::{autostart, instance, migration, updater};
use services::{Command, Mailbox, Services};
use std::sync::Arc;

fn main() -> eframe::Result {
    let dirs = Dirs::from_env();
    #[cfg(feature = "shots")]
    let shot = shots::Shot::from_args(std::env::args().skip(1));
    #[cfg(not(feature = "shots"))]
    let shot = ();
    #[cfg(feature = "shots")]
    let harness = shot.is_some();
    #[cfg(not(feature = "shots"))]
    let harness = false;

    let mail: Arc<Mailbox> = Arc::default();
    let at_login = autostart::launched_at_login();
    // Window tests: fixture data in a normal run of a sandboxed copy.
    #[cfg(feature = "shots")]
    if clutchboard_platform::dirs::sandboxed()
        && let Ok(name) = std::env::var("CLUTCHBOARD_TEST_FIXTURE")
    {
        fixtures::load(&name);
    }

    // Screenshot runs live next to each other; the app itself runs once.
    let _instance = if harness {
        None
    } else {
        let mail = mail.clone();
        match instance::claim(&dirs, at_login, move || mail.send(Command::Show)) {
            instance::Instance::First(guard) => Some(guard),
            instance::Instance::Exit => return Ok(()),
        }
    };
    start_log(&dirs);
    migration::move_old_folders(&dirs);

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().map_err(|e| eframe::Error::AppCreation(Box::new(e)))?;
    let services = Services::new(dirs, runtime.handle().clone(), mail);
    if !harness {
        if let Err(error) = services.prefs.sync_run_entry() {
            log::warn!("startup entry not written: {error}");
        }
        updater::remove_old_downloads(&services.dirs.updates());
    }
    app::run(services, shot, at_login)
}

/// Local log for bug reports. Errors from HTTP clients never carry the API key (it is a header).
fn start_log(dirs: &Dirs) {
    let logs = dirs.logs();
    let started = fastframe_log::Logging::new("clutchboard", env!("CARGO_PKG_VERSION"))
        .filter("warn,clutchboard=info,clutchboard_core=info,clutchboard_platform=info")
        .file(logs.join("clutchboard.log"))
        .panic_log(logs.join("panic.log"))
        .max_file_size(2 * 1024 * 1024)
        .init();
    if started.is_err() {
        // A logger is already set; the app works without the file.
        log::warn!("log file not started");
    }
}
