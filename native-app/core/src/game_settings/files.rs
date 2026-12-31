//! Valorant per-account config folders (`%LOCALAPPDATA%\VALORANT\Saved\Config\<puuid>-<region>`).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const INI: &str = r"Windows\RiotUserSettings.ini";
const GUS: &str = r"WindowsClient\GameUserSettings.ini";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub dir: String,
    pub puuid: String,
    pub region: String,
    /// Last write to the account's config files, unix ms.
    pub modified: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LocalFiles {
    pub ini: Option<String>,
    pub gus: Option<String>,
}

/// `<uuid>-<region>`; anything else (machine folders, `WindowsClient`) is skipped.
fn parse_dir(name: &str) -> Option<(String, String)> {
    let (puuid, region) = name.split_at_checked(36)?;
    let region = region.strip_prefix('-')?;
    let ok = crate::henrik::is_uuid(puuid) && !region.is_empty() && region.chars().all(|c| c.is_ascii_alphanumeric());
    ok.then(|| (puuid.to_lowercase(), region.to_lowercase()))
}

fn modified(path: &Path) -> u64 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

/// How a settings file is stored. Kept when it is written back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
}

/// Text without its byte order mark. `None` for anything else than UTF-8 and UTF-16 LE: such a
/// file is left alone.
fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return Some((String::from_utf8(rest.to_vec()).ok()?, Encoding::Utf8Bom));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        let (units, odd) = rest.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|c| u16::from_le_bytes(*c)).collect();
        return (odd.is_empty()).then(|| String::from_utf16(&units).ok()).flatten().map(|t| (t, Encoding::Utf16Le));
    }
    // UTF-8 never holds a NUL in these files; UTF-16 without a mark would.
    let text = String::from_utf8(bytes.to_vec()).ok().filter(|t| !t.contains('\0'))?;
    Some((text, Encoding::Utf8))
}

fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => [b"\xEF\xBB\xBF".as_slice(), text.as_bytes()].concat(),
        Encoding::Utf16Le => [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
    }
}

fn read_text(path: &Path) -> Option<String> {
    Some(decode(&std::fs::read(path).ok()?)?.0)
}

/// The `Saved\Config` folder. `None` when unknown: everything is then empty.
#[derive(Debug, Clone)]
pub struct ConfigRoot(pub Option<PathBuf>);

impl ConfigRoot {
    pub fn under(local_app_data: Option<&Path>) -> Self {
        Self(local_app_data.map(|p| p.join(r"VALORANT\Saved\Config")))
    }

    fn account_dir(&self, dir: &str) -> Result<PathBuf, String> {
        parse_dir(dir).ok_or("invalid account folder")?;
        Ok(self.0.as_ref().ok_or("LOCALAPPDATA not set")?.join(dir))
    }

    /// Most recently used first.
    pub fn accounts(&self) -> Vec<Account> {
        let Some(Ok(entries)) = self.0.as_ref().map(std::fs::read_dir) else { return Vec::new() };
        let mut list: Vec<Account> = entries
            .flatten()
            .filter_map(|e| {
                let dir = e.file_name().to_string_lossy().into_owned();
                let (puuid, region) = parse_dir(&dir)?;
                let path = e.path();
                let modified = modified(&path.join(INI)).max(modified(&path.join(GUS)));
                Some(Account { dir, puuid, region, modified })
            })
            .collect();
        list.sort_by_key(|a| std::cmp::Reverse(a.modified));
        list
    }

    /// Valorant's window mode for an account, from `LastConfirmedFullscreenMode` (UE: 0 fullscreen,
    /// 1 windowed fullscreen, 2 windowed). Newest folder wins when a puuid has several regions.
    pub fn window_mode(&self, puuid: &str) -> Option<u8> {
        let puuid = puuid.to_lowercase();
        let dir = std::fs::read_dir(self.0.as_ref()?)
            .ok()?
            .flatten()
            .filter(|e| parse_dir(&e.file_name().to_string_lossy()).is_some_and(|(p, _)| p == puuid))
            .max_by_key(|e| modified(&e.path().join(GUS)))?;
        let text = read_text(&dir.path().join(GUS))?;
        // Key casing varies between writes.
        let value = |key: &str| {
            text.lines().find_map(|l| {
                let (k, v) = l.split_once('=')?;
                k.trim().eq_ignore_ascii_case(key).then(|| v.trim().parse().ok()).flatten()
            })
        };
        value("LastConfirmedFullscreenMode").or_else(|| value("FullscreenMode"))
    }

    pub fn read(&self, dir: &str) -> Result<LocalFiles, String> {
        let path = self.account_dir(dir)?;
        let read = |rel: &str| read_text(&path.join(rel));
        Ok(LocalFiles { ini: read(INI), gus: read(GUS) })
    }

    /// Writes through a temp file. The caller makes sure the game isn't running on this account.
    pub(crate) fn write(&self, dir: &str, ini: Option<&str>, gus: Option<&str>) -> Result<(), String> {
        let path = self.account_dir(dir)?;
        for (rel, text) in [(INI, ini), (GUS, gus)] {
            let Some(text) = text else { continue };
            let file = path.join(rel);
            // A file we can't decode or read is never replaced.
            let encoding = match std::fs::read(&file) {
                Ok(bytes) => decode(&bytes).ok_or_else(|| format!("{rel}: unsupported text encoding"))?.1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Encoding::Utf8,
                Err(e) => return Err(format!("{rel}: {e}")),
            };
            // Players lock GameUserSettings.ini read-only (e.g. stretched resolution); keep the flag.
            let locked = std::fs::metadata(&file).is_ok_and(|m| m.permissions().readonly());
            let set_readonly = |on: bool| {
                if let Ok(meta) = std::fs::metadata(&file) {
                    let mut perms = meta.permissions();
                    #[allow(clippy::permissions_set_readonly_false)]
                    perms.set_readonly(on);
                    let _ = std::fs::set_permissions(&file, perms);
                }
            };
            if locked {
                set_readonly(false);
            }
            let result = crate::fsutil::write_atomic(&file, &encode(text, encoding)).map_err(|e| format!("{rel}: {e}"));
            if locked {
                set_readonly(true);
            }
            result?;
        }
        Ok(())
    }

    /// Removes the account's config folder. Valorant recreates it on the next sign-in.
    pub(crate) fn delete(&self, dir: &str) -> Result<(), String> {
        let path = self.account_dir(dir)?;
        if !path.exists() {
            return Ok(());
        }
        std::fs::remove_dir_all(&path).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod encoding_tests {
    use super::*;

    const TEXT: &str = "[Settings]\r\nName=\u{130}smail\r\n";

    #[test]
    fn bom_and_utf16_survive_a_round_trip() {
        for encoding in [Encoding::Utf8, Encoding::Utf8Bom, Encoding::Utf16Le] {
            let bytes = encode(TEXT, encoding);
            let (text, found) = decode(&bytes).unwrap();
            assert_eq!((text.as_str(), found), (TEXT, encoding));
        }
        assert!(decode(&[0xFE, 0xFF, 0, b'a']).is_none(), "UTF-16 BE is refused");
        assert!(decode(&[0xC3, 0x28]).is_none(), "not UTF-8");
    }
}
