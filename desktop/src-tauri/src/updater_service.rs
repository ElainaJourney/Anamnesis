//! `updater_service.rs` — Signed Update Checker & Installer Downloader (Freenet-first + GitHub fallback).
//!
//! Checks the local Freenet `anm.release.v1` contract mirror first, then falls back to
//! GitHub Releases `latest.json`. Downloads strictly over `https://`, writes to a `.part`
//! file, verifies SHA-256 (when provided) and Ed25519 signature (when a release public key
//! is pinned), and cleans up `.part` on any error.

use anamnesis_core::social::sha256_hex;
use anamnesis_core::updater::{
    current_platform_target, evaluate_update, load_local_release_manifest, verify_payload_sha256,
    AvailableUpdate, UpdateCheckReport, UpdateManifest, DEFAULT_GITHUB_UPDATE_URL,
};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use std::fs;
use std::path::Path;
use std::time::Duration;

/// Optional pinned Ed25519 release public key (64 hex chars). Can also be supplied at
/// compile time or runtime via `ANAMNESIS_RELEASE_PUBKEY_HEX`.
pub const RELEASE_PUBKEY_HEX: &str = "";

fn active_pubkey_hex() -> String {
    if let Some(runtime_key) = std::env::var("ANAMNESIS_RELEASE_PUBKEY_HEX")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        return runtime_key;
    }
    if let Some(compile_key) = option_env!("ANAMNESIS_RELEASE_PUBKEY_HEX")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return compile_key.to_string();
    }
    RELEASE_PUBKEY_HEX.trim().to_string()
}

fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    let clean = hex.trim();
    if !clean.len().is_multiple_of(2) {
        return Err("Hex string has odd length".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    for i in (0..clean.len()).step_by(2) {
        let byte = u8::from_str_radix(&clean[i..i + 2], 16)
            .map_err(|e| format!("Invalid hex byte: {}", e))?;
        out.push(byte);
    }
    Ok(out)
}

fn verify_ed25519_signature(
    payload_bytes: &[u8],
    signature_hex: &str,
    pubkey_hex: &str,
) -> Result<(), String> {
    let pk_bytes = hex_decode(pubkey_hex)?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| "Release public key must be 32 bytes (64 hex chars)".to_string())?;
    let verifying_key = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|e| format!("Invalid Ed25519 release key: {}", e))?;

    let sig_bytes = hex_decode(signature_hex)?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "Update signature must be 64 bytes (128 hex chars)".to_string())?;
    let sig = Signature::from_bytes(&sig_arr);

    // Sign over the SHA-256 digest string (hex) for compact cross-tool signing.
    let digest_hex = sha256_hex(payload_bytes);
    verifying_key
        .verify(digest_hex.as_bytes(), &sig)
        .map_err(|_| "Update Ed25519 signature verification failed!".to_string())
}

/// Check Freenet mirror first, then GitHub Releases `latest.json` (offline-safe).
pub async fn check_updates(
    user_state_root: &Path,
    current_version: &str,
    custom_url: Option<&str>,
) -> UpdateCheckReport {
    let target = current_platform_target();

    // 1. Check decentralized Freenet `anm.release.v1` contract mirror first.
    if let Some(manifest) = load_local_release_manifest(user_state_root) {
        let report = evaluate_update(current_version, target, &manifest, "freenet");
        if report.available {
            return report;
        }
    }

    // 2. Fallback to GitHub Releases `latest.json` with a short timeout (offline-safe).
    let url = custom_url.unwrap_or(DEFAULT_GITHUB_UPDATE_URL);
    crate::ensure_rustls_crypto_provider();
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .user_agent(format!("Anamnesis/{}", current_version))
        .build()
    {
        Ok(c) => c,
        Err(_) => {
            return UpdateCheckReport {
                available: false,
                current_version: current_version.to_string(),
                latest_version: None,
                checked_source: "offline".to_string(),
                message: format!("Anamnesis v{} is up to date (offline mode).", current_version),
                update: None,
            };
        }
    };

    let resp = match client.get(url).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => {
            return UpdateCheckReport {
                available: false,
                current_version: current_version.to_string(),
                latest_version: None,
                checked_source: "offline/github".to_string(),
                message: format!(
                    "Anamnesis v{} is up to date (offline-safe check).",
                    current_version
                ),
                update: None,
            };
        }
    };

    let body = match resp.text().await {
        Ok(t) => t,
        Err(_) => {
            return UpdateCheckReport {
                available: false,
                current_version: current_version.to_string(),
                latest_version: None,
                checked_source: "github".to_string(),
                message: format!("Anamnesis v{} is up to date.", current_version),
                update: None,
            };
        }
    };

    match serde_json::from_str::<UpdateManifest>(&body) {
        Ok(manifest) => evaluate_update(current_version, target, &manifest, "github"),
        Err(_) => UpdateCheckReport {
            available: false,
            current_version: current_version.to_string(),
            latest_version: None,
            checked_source: "github".to_string(),
            message: format!("Anamnesis v{} is up to date.", current_version),
            update: None,
        },
    }
}

fn infer_installer_extension(url: &str) -> &'static str {
    let lower = url.to_ascii_lowercase();
    if lower.ends_with(".dmg") {
        "dmg"
    } else if lower.ends_with(".app.tar.gz") {
        "app.tar.gz"
    } else if lower.ends_with(".appimage") {
        "AppImage"
    } else if lower.ends_with(".deb") {
        "deb"
    } else if lower.ends_with(".rpm") {
        "rpm"
    } else if lower.ends_with(".msi") {
        "msi"
    } else if lower.ends_with(".exe") {
        "exe"
    } else {
        "bin"
    }
}

/// Download a verified update installer strictly over HTTPS into `downloads_dir`.
/// Writes to a `.part` file first, verifies SHA-256 + optional Ed25519 signature,
/// deletes `.part` on any failure, and atomically renames on success.
pub async fn download_update_installer(
    downloads_dir: &Path,
    update: &AvailableUpdate,
) -> Result<String, String> {
    if !update.asset.url.starts_with("https://") {
        return Err("Refusing update download over non-HTTPS URL".to_string());
    }

    fs::create_dir_all(downloads_dir)
        .map_err(|e| format!("Failed to create downloads dir: {}", e))?;

    let ext = infer_installer_extension(&update.asset.url);
    let safe_ver: String = update
        .latest_version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
        .collect();
    let final_path = downloads_dir.join(format!("Anamnesis-Update-{}.{}", safe_ver, ext));
    let part_path = downloads_dir.join(format!("Anamnesis-Update-{}.{}.part", safe_ver, ext));

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .user_agent(format!("Anamnesis/{}", update.current_version))
        .build()
        .map_err(|e| format!("Could not initialize downloader: {}", e))?;

    let bytes = client
        .get(&update.asset.url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {}", e))?
        .error_for_status()
        .map_err(|e| format!("Update server returned error: {}", e))?
        .bytes()
        .await
        .map_err(|e| format!("Failed reading update body: {}", e))?;

    fs::write(&part_path, &bytes).map_err(|e| format!("Failed saving .part file: {}", e))?;

    if !update.asset.sha256.trim().is_empty() {
        if let Err(err) = verify_payload_sha256(&bytes, &update.asset.sha256) {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    }

    let pubkey_hex = active_pubkey_hex();
    if !pubkey_hex.is_empty() {
        if let Err(err) = verify_ed25519_signature(&bytes, &update.asset.signature, &pubkey_hex) {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    }

    fs::rename(&part_path, &final_path).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        format!("Failed finalizing downloaded update: {}", e)
    })?;

    Ok(final_path.to_string_lossy().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn hex_encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn ed25519_update_signature_verifies_and_rejects_tampering() {
        let signing_key = SigningKey::from_bytes(&[7u8; 32]);
        let verifying_key = signing_key.verifying_key();
        let other_key = SigningKey::from_bytes(&[9u8; 32]).verifying_key();

        let payload = b"Anamnesis v1.1.0 installer bytes";
        let digest_hex = sha256_hex(payload);
        let sig = signing_key.sign(digest_hex.as_bytes());
        let sig_hex = hex_encode(&sig.to_bytes());
        let pk_hex = hex_encode(&verifying_key.to_bytes());
        let wrong_pk_hex = hex_encode(&other_key.to_bytes());

        assert!(verify_ed25519_signature(payload, &sig_hex, &pk_hex).is_ok());

        let mut tampered = payload.to_vec();
        tampered[0] ^= 0x01;
        assert!(verify_ed25519_signature(&tampered, &sig_hex, &pk_hex).is_err());
        assert!(verify_ed25519_signature(payload, &sig_hex, &wrong_pk_hex).is_err());
    }
}
