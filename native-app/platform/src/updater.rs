//! Updates from GitHub Releases: same feed, public key and signature rules as the earlier apps.
//! `check` and `download` are async; run them off the UI thread.

use base64::{Engine, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const ENDPOINT: &str = "https://github.com/Gurkankaradag0/ClutchBoard/releases/latest/download/latest.json";
pub const RELEASE_PREFIX: &str = "https://github.com/Gurkankaradag0/ClutchBoard/releases/download/";
/// Feed entries, preferred first. Releases carry both with the same installer.
pub const PLATFORMS: [&str; 2] = ["windows-x86_64-native", "windows-x86_64"];
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
const FILE_PREFIX: &str = "clutchboard-update-";

/// The public half of the release key, as a minisign public-key file.
pub const PUBLIC_KEY_FILE: &str = "untrusted comment: minisign public key: C59AE2E147CCD505\n\
RWQF1cxH4eKaxc/JNJ/wx1n1gr4dkgX0muHfGssR+96Jn9a9Icjkdqpd\n";

#[derive(Debug, Deserialize)]
struct Feed {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    platforms: std::collections::HashMap<String, Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    signature: String,
    url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: Option<String>,
    url: String,
    signature: String,
}

/// A downloaded installer whose signature was checked.
#[derive(Debug)]
pub struct Installer {
    path: PathBuf,
    pub version: String,
}

/// Updates apply to installed copies only (never in dev or with `CLUTCHBOARD_HOME`).
pub fn enabled() -> bool {
    crate::autostart::installed_exe().is_some()
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(concat!("ClutchBoard/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(8))
        .read_timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| format!("update client: {e}"))
}

/// `current` is the app's `env!("CARGO_PKG_VERSION")`. `Ok(None)` when up to date or disabled.
pub async fn check(current: &str) -> Result<Option<Release>, String> {
    if !enabled() {
        return Ok(None);
    }
    let fail = |e: reqwest::Error| format!("update check: {e}");
    let response = client()?.get(ENDPOINT).timeout(std::time::Duration::from_secs(30)).send().await.and_then(reqwest::Response::error_for_status).map_err(fail)?;
    newer(response.json().await.map_err(fail)?, current)
}

fn newer(feed: Feed, current: &str) -> Result<Option<Release>, String> {
    if parse_version(&feed.version)? <= parse_version(current)? {
        return Ok(None);
    }
    let asset = PLATFORMS.iter().find_map(|p| feed.platforms.get(*p)).ok_or("latest.json lists no Windows installer")?;
    validate_url(&asset.url)?;
    Ok(Some(Release { version: feed.version, notes: feed.notes, url: asset.url.clone(), signature: asset.signature.clone() }))
}

fn parse_version(text: &str) -> Result<Version, String> {
    Version::parse(text.trim_start_matches('v')).map_err(|e| format!("invalid version {text}: {e}"))
}

fn validate_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| format!("installer URL: {e}"))?;
    if parsed.as_str() != url || !url.starts_with(RELEASE_PREFIX) {
        return Err("installer URL is outside the official releases".into());
    }
    Ok(())
}

/// Checks a feed signature (base64 of a `.minisig`) against `data` and the announced version,
/// which must be in the signed trusted comment.
pub fn verify(data: &[u8], signature: &str, version: &str, public_key_file: &str) -> Result<(), String> {
    let text = STANDARD.decode(signature.trim()).ok().and_then(|b| String::from_utf8(b).ok()).ok_or("signature is not base64 text")?;
    let signature = Signature::decode(&text).map_err(|e| format!("signature: {e}"))?;
    let key = PublicKey::decode(public_key_file).map_err(|e| format!("public key: {e}"))?;
    // Legacy (not prehashed) signatures stay accepted, as before.
    key.verify(data, &signature, true).map_err(|e| format!("signature verification failed: {e}"))?;
    let signed = signature.trusted_comment().split('\t').find_map(|f| f.strip_prefix("version:")).ok_or("signature carries no version")?;
    if parse_version(signed)? != parse_version(version)? {
        return Err(format!("installer is signed for {signed}, the feed says {version}"));
    }
    Ok(())
}

/// Downloads into `dir` (see `Dirs::updates`) and verifies. `progress(received, total)`.
pub async fn download(release: &Release, dir: &Path, mut progress: impl FnMut(u64, Option<u64>) + Send) -> Result<Installer, String> {
    use tokio::io::AsyncWriteExt;
    validate_url(&release.url)?;
    // Parsed, so it is safe in a file name.
    let version = parse_version(&release.version)?;
    let fail = |e: reqwest::Error| format!("installer download: {e}");
    let io = |e: std::io::Error| format!("installer file: {e}");
    let mut response = client()?.get(&release.url).send().await.and_then(reqwest::Response::error_for_status).map_err(fail)?;
    let total = response.content_length();
    if total.is_some_and(|n| n > MAX_INSTALLER_BYTES) {
        return Err("installer is too large".into());
    }
    std::fs::create_dir_all(dir).map_err(io)?;
    let path = dir.join(format!("{FILE_PREFIX}{version}.exe"));
    let partial = path.with_extension("part");
    let result = async {
        let mut file = tokio::fs::File::create(&partial).await.map_err(io)?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(fail)? {
            if (data.len() + chunk.len()) as u64 > MAX_INSTALLER_BYTES {
                return Err("installer is too large".to_string());
            }
            data.extend_from_slice(&chunk);
            file.write_all(&chunk).await.map_err(io)?;
            progress(data.len() as u64, total);
        }
        file.flush().await.map_err(io)?;
        drop(file);
        verify(&data, &release.signature, &release.version, PUBLIC_KEY_FILE)?;
        tokio::fs::rename(&partial, &path).await.map_err(io)
    }
    .await;
    if let Err(error) = result {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    Ok(Installer { path, version: release.version.clone() })
}

impl Installer {
    /// Starts the setup (silent update, restarts the app) detached from this process.
    /// Exit the app right after.
    pub fn launch(self) -> Result<(), String> {
        spawn_detached(&self.path, &["/S", "/UPDATE", "/R"]).map_err(|e| format!("could not start the installer: {e}"))
    }
}

fn spawn_detached(exe: &Path, args: &[&str]) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
    let start = |flags: u32| Command::new(exe).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).spawn();
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // Leaving the job fails when the job forbids it; start inside it then.
    start(flags | CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(flags))?;
    Ok(())
}

/// Removes earlier downloads; call at start. A setup still running stays until next time.
pub fn remove_old_downloads(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(FILE_PREFIX) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(version: &str, platform: &str, url: &str) -> Feed {
        serde_json::from_value(serde_json::json!({
            "version": version,
            "platforms": { platform: { "signature": "s", "url": url } }
        }))
        .unwrap()
    }

    #[test]
    fn only_newer_official_releases() {
        let url = format!("{RELEASE_PREFIX}v0.8.0/ClutchBoard-Setup.exe");
        for platform in PLATFORMS {
            assert!(newer(feed("0.8.0", platform, &url), "0.7.0").unwrap().is_some());
        }
        assert!(newer(feed("0.7.0", PLATFORMS[0], &url), "0.7.0").unwrap().is_none());
        assert!(newer(feed("0.8.0", "linux-x86_64", &url), "0.7.0").is_err());
        for bad in ["https://example.com/x.exe", &format!("{RELEASE_PREFIX}../../../evil/x.exe")] {
            assert!(newer(feed("0.8.0", PLATFORMS[0], bad), "0.7.0").is_err(), "{bad}");
        }
    }

    #[test]
    fn built_in_key_parses_and_junk_fails() {
        PublicKey::decode(PUBLIC_KEY_FILE).unwrap();
        assert!(verify(b"x", "bm9wZQ==", "1.0.0", PUBLIC_KEY_FILE).is_err());
    }

    #[test]
    fn old_downloads_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("clutchboard-update-0.1.0.exe"), "").unwrap();
        std::fs::write(dir.path().join("keep"), "").unwrap();
        remove_old_downloads(dir.path());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
