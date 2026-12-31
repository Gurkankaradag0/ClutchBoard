//! JSON documents under `<data>/game-settings` (state, cloud snapshots, backups).

use super::model::Blob;
use crate::fsutil::{without_bom, write_json};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::PathBuf;

/// Last cloud copy seen for an account (`snap-<puuid>`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    #[serde(default, serialize_with = "crate::json::ser_num")]
    pub at: f64,
    #[serde(default)]
    pub settings: Blob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackupKind {
    Cloud,
    Local,
}

/// Taken before every write (`backup-<puuid>`, newest first).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    #[serde(default, serialize_with = "crate::json::ser_num")]
    pub at: f64,
    pub kind: BackupKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Blob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ini: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gus: Option<String>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        let ok = !name.is_empty() && name.len() <= 80 && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !ok {
            return Err("invalid name".into());
        }
        Ok(self.dir.join(format!("{name}.json")))
    }

    /// `Ok(None)` when there is no such document; a corrupt one is an error (never overwritten
    /// blindly).
    pub fn load<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>, String> {
        match std::fs::read(self.path(name)?) {
            Ok(bytes) => serde_json::from_slice(without_bom(&bytes)).map_err(|e| format!("{name}.json: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("{name}.json: {e}")),
        }
    }

    pub fn delete(&self, name: &str) -> Result<(), String> {
        match std::fs::remove_file(self.path(name)?) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }

    pub fn save<T: Serialize + ?Sized>(&self, name: &str, value: &T) -> Result<(), String> {
        write_json(&self.path(name)?, value)
    }
}
