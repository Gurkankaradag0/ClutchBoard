//! ClutchBoard without a UI: Henrik, the match archive, the local Riot Client, game settings,
//! stats and the app's stores. Async functions need a tokio runtime; everything that touches the
//! disk or network must run off the UI thread.

pub mod api;
pub mod archive;
pub mod assets;
pub mod chat;
mod core;
pub mod crosshair;
pub mod fsutil;
pub mod game_settings;
pub mod henrik;
pub mod json;
pub mod label;
pub mod listmatch;
pub mod local;
pub mod models;
pub mod profile;
pub mod riot_local;
pub mod stats;
pub mod stores;
pub mod suggest;
pub mod sync;
pub mod time;

pub use crate::core::{ClearRecent, Core, CorePaths, StorageUsage};
pub use crate::profile::Profile;
