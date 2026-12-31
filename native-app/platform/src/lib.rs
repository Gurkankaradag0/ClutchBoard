//! Windows and lifecycle layer of ClutchBoard: data folders, one-time migration, autostart,
//! single instance, tray, global hotkeys, overlay window helpers and the updater.
//! See README.md for the API.

pub mod autostart;
pub mod dirs;
pub mod files;
pub mod hotkeys;
pub mod instance;
pub mod memory;
pub mod migration;
pub mod overlay;
pub mod tray;
pub mod updater;
pub mod watch;
pub mod window;

#[cfg(feature = "release-tools")]
pub mod signing;
