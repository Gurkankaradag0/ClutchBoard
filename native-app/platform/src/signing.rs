//! Release signing with the key format of `tauri signer generate` (base64 of a minisign secret
//! key box, empty password), so the key of the earlier releases keeps working. Release tool only.
//! The key is never logged or written.

use base64::{Engine, engine::general_purpose::STANDARD};
use minisign::SecretKeyBox;
use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the feed signature (base64 of the `.minisig` text) with `file` and `version` in the
/// signed trusted comment. Errors never contain key material.
pub fn sign(data: &[u8], key_file: &str, password: &str, file: &str, version: &str) -> Result<String, String> {
    let text = STANDARD.decode(key_file.trim()).ok().and_then(|b| String::from_utf8(b).ok()).ok_or("the signing key is not a base64 minisign key file")?;
    let key = SecretKeyBox::from_string(&text).and_then(|b| b.into_secret_key(Some(password.to_string()))).map_err(|_| "the signing key could not be read (wrong password or format)")?;
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e| e.to_string())?.as_secs();
    let comment = format!("timestamp:{timestamp}\tfile:{file}\tversion:{version}");
    let signature = minisign::sign(None, &key, std::io::Cursor::new(data), Some(&comment), Some("signature from ClutchBoard release tool")).map_err(|e| format!("signing failed: {e}"))?;
    Ok(STANDARD.encode(signature.into_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use minisign::{KeyAlgorithm, KeyPair};

    #[test]
    fn signs_what_the_updater_accepts() {
        // A throwaway key in the same wrapping as the release key.
        let pair = KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, Some(String::new())).unwrap();
        let key = STANDARD.encode(pair.sk.to_box(None).unwrap().into_string());
        let public = pair.pk.to_box().unwrap().into_string();
        let signature = sign(b"setup bytes", &key, "", "a.exe", "0.7.0").unwrap();
        crate::updater::verify(b"setup bytes", &signature, "0.7.0", &public).unwrap();
        assert!(crate::updater::verify(b"other bytes", &signature, "0.7.0", &public).is_err());
        assert!(crate::updater::verify(b"setup bytes", &signature, "0.7.1", &public).is_err());
        assert!(crate::updater::verify(b"setup bytes", &signature, "0.7.0", crate::updater::PUBLIC_KEY_FILE).is_err());
        assert!(sign(b"x", "junk", "", "a.exe", "0.7.0").is_err());
    }
}
