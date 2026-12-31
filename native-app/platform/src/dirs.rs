//! Data folders. `CLUTCHBOARD_HOME=<dir>` moves them under `<dir>` for tests and dev runs, and
//! turns off everything that touches the real user profile (registry, updates, hotkeys).

use std::path::{Path, PathBuf};

pub const APP_DIR: &str = "ClutchBoard";
pub const HOME_ENV: &str = "CLUTCHBOARD_HOME";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dirs {
    /// Settings, archive, game settings.
    pub roaming: PathBuf,
    /// Cache, logs and other machine-local files.
    pub local: PathBuf,
    /// Set by `CLUTCHBOARD_HOME`.
    pub sandboxed: bool,
}

impl Dirs {
    /// From the environment. Falls back to the current folder only if Windows gives no profile.
    pub fn from_env() -> Self {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        match var(HOME_ENV) {
            Some(home) => Self::under(&home),
            None => Self { roaming: var("APPDATA").unwrap_or_else(|| ".".into()).join(APP_DIR), local: var("LOCALAPPDATA").unwrap_or_else(|| ".".into()).join(APP_DIR), sandboxed: false },
        }
    }

    /// The sandbox layout: `<home>/Roaming/ClutchBoard` and `<home>/Local/ClutchBoard`.
    pub fn under(home: &Path) -> Self {
        Self { roaming: home.join("Roaming").join(APP_DIR), local: home.join("Local").join(APP_DIR), sandboxed: true }
    }

    pub fn cache(&self) -> PathBuf {
        self.local.join("Cache")
    }

    pub fn logs(&self) -> PathBuf {
        self.local.join("Logs")
    }

    /// Downloaded update installers.
    pub fn updates(&self) -> PathBuf {
        self.local.join("Cache").join("updates")
    }
}

/// True when `CLUTCHBOARD_HOME` is set.
pub fn sandboxed() -> bool {
    std::env::var_os(HOME_ENV).is_some_and(|v| !v.is_empty())
}
