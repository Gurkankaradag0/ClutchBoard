//! Native client for ClutchBoard's existing Tauri updater feed.
//!
//! `check` and `download_verified` are async so callers can run them on a worker thread/runtime,
//! never in the egui frame. The installer is written to disk and its signature is checked before
//! `VerifiedInstaller::install` can launch it.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use minisign_verify::{Error as MinisignError, PublicKey, Signature};
use semver::Version;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;

const ENDPOINT: &str =
    "https://github.com/Gurkankaradag0/ClutchBoard/releases/latest/download/latest.json";
const RELEASE_PREFIX: &str = "https://github.com/Gurkankaradag0/ClutchBoard/releases/download/";
// A separate platform entry keeps legacy Tauri clients on their existing package while native
// clients consume a native-only signed installer from the same latest.json document.
const WINDOWS_PLATFORM: &str = "windows-x86_64-native";
const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;

// Public Minisign key from src-tauri/tauri.conf.json, decoded as a standard minisign public-key
// file. This is public verification material; the release private key remains outside this repo.
const PUBLIC_KEY_FILE: &str = "untrusted comment: minisign public key: C59AE2E147CCD505\n\
RWQF1cxH4eKaxc/JNJ/wx1n1gr4dkgX0muHfGssR+96Jn9a9Icjkdqpd\n";

#[derive(Debug, Deserialize)]
struct Feed {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    platforms: std::collections::HashMap<String, PlatformAsset>,
}

#[derive(Debug, Deserialize)]
struct PlatformAsset {
    signature: String,
    url: String,
}

#[derive(Clone, Debug)]
pub struct UpdateRelease {
    pub version: String,
    pub notes: Option<String>,
    url: String,
    signature: String,
}

impl UpdateRelease {
    pub fn version(&self) -> &str {
        &self.version
    }
}

pub struct UpdateService {
    client: reqwest::Client,
    current_version: Version,
    update_dir: PathBuf,
}

impl UpdateService {
    /// `current_version` should be `env!("CARGO_PKG_VERSION")`; `update_dir` should be the
    /// application's local cache directory, not the user data/archive directory.
    pub fn new(current_version: &str, update_dir: PathBuf) -> Result<Self, String> {
        let current_version = Version::parse(current_version.trim_start_matches('v'))
            .map_err(|error| format!("Invalid current app version: {error}"))?;
        let client = reqwest::Client::builder()
            .user_agent(concat!("ClutchBoard/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|error| format!("Could not create update HTTP client: {error}"))?;
        Ok(Self {
            client,
            current_version,
            update_dir,
        })
    }

    /// Fetches the same GitHub `latest.json` document used by existing ClutchBoard installs.
    /// Call from a worker thread or async runtime task, not from `eframe::App::update`.
    pub async fn check(&self) -> Result<Option<UpdateRelease>, String> {
        let feed: Feed = self
            .client
            .get(ENDPOINT)
            .send()
            .await
            .map_err(|error| format!("Update check failed: {error}"))?
            .error_for_status()
            .map_err(|error| format!("Update feed returned an error: {error}"))?
            .json()
            .await
            .map_err(|error| format!("Invalid update feed: {error}"))?;

        let version = Version::parse(feed.version.trim_start_matches('v'))
            .map_err(|error| format!("Invalid update version: {error}"))?;
        if version <= self.current_version {
            return Ok(None);
        }
        let asset = feed
            .platforms
            .get(WINDOWS_PLATFORM)
            .ok_or("No native Windows x86_64 installer is listed in latest.json")?;
        validate_release_url(&asset.url)?;
        Ok(Some(UpdateRelease {
            version: feed.version,
            notes: feed.notes,
            url: asset.url.clone(),
            signature: asset.signature.clone(),
        }))
    }

    /// Downloads and verifies the signed NSIS installer. Only verified bytes are returned as an
    /// installable value. A failed download or verification removes its partial file.
    pub async fn download_verified(
        &self,
        release: &UpdateRelease,
    ) -> Result<VerifiedInstaller, String> {
        validate_release_url(&release.url)?;
        let signature = decode_signature(&release.signature)?;
        let public_key = PublicKey::decode(PUBLIC_KEY_FILE)
            .map_err(|error| format!("Invalid built-in update public key: {error}"))?;
        let signature = Signature::decode(&signature)
            .map_err(|error| format!("Invalid installer signature encoding: {error}"))?;

        std::fs::create_dir_all(&self.update_dir)
            .map_err(|error| format!("Could not create update cache: {error}"))?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("System clock error: {error}"))?
            .as_nanos();
        let stem = format!(
            "clutchboard-update-{}-{nonce}",
            safe_version(&release.version)?
        );
        let partial = self.update_dir.join(format!("{stem}.part"));
        let installer = self.update_dir.join(format!("{stem}.exe"));

        let result = self
            .download_and_verify(
                &release.url,
                &partial,
                &release.version,
                &public_key,
                &signature,
            )
            .await;
        if let Err(error) = result {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        std::fs::rename(&partial, &installer).map_err(|error| {
            let _ = std::fs::remove_file(&partial);
            format!("Could not finalize verified installer: {error}")
        })?;
        Ok(VerifiedInstaller {
            path: installer,
            version: release.version.clone(),
        })
    }

    async fn download_and_verify(
        &self,
        url: &str,
        partial: &Path,
        announced_version: &str,
        public_key: &PublicKey,
        signature: &Signature,
    ) -> Result<(), String> {
        let mut response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("Installer download failed: {error}"))?
            .error_for_status()
            .map_err(|error| format!("Installer server returned an error: {error}"))?;
        if response
            .content_length()
            .is_some_and(|length| length > MAX_INSTALLER_BYTES)
        {
            return Err("Installer exceeds the 512 MiB safety limit".into());
        }

        let mut verifier = match public_key.verify_stream(signature) {
            Ok(verifier) => Some(verifier),
            // Tauri's verifier accepts old non-prehashed Minisign signatures. Keep that
            // compatibility path, verifying the completed file after it has been streamed to disk.
            Err(MinisignError::UnsupportedLegacyMode) => None,
            Err(error) => return Err(format!("Could not initialize signature verifier: {error}")),
        };
        let mut file = tokio::fs::File::create(partial)
            .await
            .map_err(|error| format!("Could not create installer cache file: {error}"))?;
        let mut length = 0u64;
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("Installer download failed: {error}"))?
        {
            length = length.saturating_add(chunk.len() as u64);
            if length > MAX_INSTALLER_BYTES {
                return Err("Installer exceeds the 512 MiB safety limit".into());
            }
            if let Some(verifier) = verifier.as_mut() {
                verifier.update(&chunk);
            }
            file.write_all(&chunk)
                .await
                .map_err(|error| format!("Could not write installer cache file: {error}"))?;
        }
        file.flush()
            .await
            .map_err(|error| format!("Could not flush installer cache file: {error}"))?;
        drop(file);

        if let Some(mut verifier) = verifier {
            verifier
                .finalize()
                .map_err(|error| format!("Installer signature verification failed: {error}"))?;
        } else {
            let bytes = tokio::fs::read(partial).await.map_err(|error| {
                format!("Could not read legacy installer for verification: {error}")
            })?;
            public_key
                .verify(&bytes, signature, true)
                .map_err(|error| format!("Installer signature verification failed: {error}"))?;
        }
        verify_signed_version(signature, announced_version)?;
        Ok(())
    }
}

pub struct VerifiedInstaller {
    path: PathBuf,
    version: String,
}

impl VerifiedInstaller {
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Launches the verified NSIS setup in the existing silent update mode. After this succeeds,
    /// the caller should exit the app so NSIS can replace `clutchboard.exe` and restart it.
    #[cfg(windows)]
    pub fn install(self) -> Result<Child, String> {
        Command::new(&self.path)
            .args(["/S", "/UPDATE", "/R"])
            .spawn()
            .map_err(|error| format!("Could not start the signed update installer: {error}"))
    }

    #[cfg(not(windows))]
    pub fn install(self) -> Result<Child, String> {
        let _ = self;
        Err("The current ClutchBoard installer is only supported on Windows".into())
    }
}

fn decode_signature(signature: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(signature)
        .map_err(|error| format!("Invalid base64 updater signature: {error}"))?;
    String::from_utf8(bytes).map_err(|error| format!("Updater signature is not UTF-8: {error}"))
}

fn validate_release_url(url: &str) -> Result<(), String> {
    if !url.starts_with(RELEASE_PREFIX) {
        return Err("Update URL is outside the official ClutchBoard GitHub releases".into());
    }
    let parsed =
        reqwest::Url::parse(url).map_err(|error| format!("Invalid installer URL: {error}"))?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("github.com") {
        return Err("Installer URL must use HTTPS on github.com".into());
    }
    Ok(())
}

fn safe_version(version: &str) -> Result<&str, String> {
    if version.is_empty()
        || !version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
    {
        return Err("Invalid update version for installer path".into());
    }
    Ok(version)
}

fn verify_signed_version(signature: &Signature, announced_version: &str) -> Result<(), String> {
    let signed = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
        .ok_or("Installer signature does not contain a signed version")?;
    let announced_semver = Version::parse(announced_version.trim_start_matches('v'))
        .map_err(|error| format!("Invalid announced update version: {error}"))?;
    let signed_semver = Version::parse(signed.trim_start_matches('v'))
        .map_err(|error| format!("Invalid signed update version: {error}"))?;
    if signed_semver != announced_semver {
        return Err(format!(
            "Signed installer version {signed} does not match feed version {announced_version}"
        ));
    }
    Ok(())
}
