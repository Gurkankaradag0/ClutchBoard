use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use serde_json::Value;
use std::path::{Path, PathBuf};

fn main() {
    if let Err(error) = run() {
        eprintln!("Update signature verification failed: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args = std::env::args_os().collect::<Vec<_>>();
    let release_dir = args
        .get(1)
        .map(PathBuf::from)
        .ok_or("Usage: verify-updater-signatures <release-directory>")?;
    let manifest_path = release_dir.join("latest.json");
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(&manifest_path).map_err(|error| error.to_string())?)
            .map_err(|error| format!("Invalid latest.json: {error}"))?;
    let version = manifest["version"]
        .as_str()
        .ok_or("latest.json has no version")?;
    let config: Value = serde_json::from_slice(
        &std::fs::read("src-tauri/tauri.conf.json").map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("Invalid Tauri config: {error}"))?;
    let key_text = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .ok_or("Tauri updater public key is missing")?;
    let key_text = String::from_utf8(
        STANDARD
            .decode(key_text)
            .map_err(|error| format!("Invalid public key encoding: {error}"))?,
    )
    .map_err(|error| format!("Public key is not UTF-8: {error}"))?;
    let key = PublicKey::decode(&key_text)
        .map_err(|error| format!("Invalid updater public key: {error}"))?;

    let platforms = manifest["platforms"]
        .as_object()
        .ok_or("latest.json has no platform packages")?;
    let mut native_package_bytes: Option<Vec<u8>> = None;
    for platform in ["windows-x86_64", "windows-x86_64-native"] {
        let package = platforms
            .get(platform)
            .ok_or_else(|| format!("latest.json is missing {platform}"))?;
        let url = package["url"]
            .as_str()
            .ok_or_else(|| format!("{platform} has no package URL"))?;
        if !url.starts_with(&format!(
            "https://github.com/Gurkankaradag0/ClutchBoard/releases/download/v{version}/"
        )) {
            return Err(format!("{platform} URL does not match feed version"));
        }
        let file_name = url
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty() && !name.contains(['\\', ':']))
            .ok_or_else(|| format!("{platform} URL has an invalid file name"))?;
        let path = release_dir.join(file_name);
        let package_bytes = std::fs::read(&path)
            .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
        if let Some(native_bytes) = &native_package_bytes {
            if native_bytes != &package_bytes {
                return Err("Legacy and native updater platforms must install the same native package during cutover".into());
            }
        } else {
            native_package_bytes = Some(package_bytes);
        }
        verify_package(
            &path,
            &key,
            package["signature"]
                .as_str()
                .ok_or_else(|| format!("{platform} has no signature in latest.json"))?,
            version,
        )?;
        println!("{platform}: signature valid for v{version}");
    }
    Ok(())
}

fn verify_package(
    path: &Path,
    key: &PublicKey,
    encoded_signature: &str,
    version: &str,
) -> Result<(), String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("Could not read {}: {error}", path.display()))?;
    let signature_text = String::from_utf8(
        STANDARD
            .decode(encoded_signature)
            .map_err(|error| format!("Invalid signature encoding: {error}"))?,
    )
    .map_err(|error| format!("Signature is not UTF-8: {error}"))?;
    let signature = Signature::decode(&signature_text)
        .map_err(|error| format!("Invalid Minisign signature: {error}"))?;
    if let Ok(mut verifier) = key.verify_stream(&signature) {
        verifier.update(&bytes);
        verifier
            .finalize()
            .map_err(|error| format!("{}: {error}", path.display()))?;
    } else {
        key.verify(&bytes, &signature, true)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }
    let signed_version = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix("version:"))
        .ok_or("Signature has no signed version comment")?;
    let signed_file = signature
        .trusted_comment()
        .split('\t')
        .find_map(|field| field.strip_prefix("file:"))
        .ok_or("Signature has no signed file comment")?;
    let expected_file = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("Package file name is not valid UTF-8")?;
    if signed_file != expected_file {
        return Err(format!(
            "{} signature is bound to {signed_file}",
            path.display()
        ));
    }
    if signed_version.trim_start_matches('v') != version.trim_start_matches('v') {
        return Err(format!(
            "{} is signed for v{signed_version}, feed says v{version}",
            path.display()
        ));
    }
    Ok(())
}
