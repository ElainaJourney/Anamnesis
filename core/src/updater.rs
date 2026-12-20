//! `updater.rs` — Pure-Rust Signed Auto-Updater Contracts & SemVer / SHA-256 Verification.
//!
//! Checks Freenet's local `anm.release.v1` contract mirror first (decentralized-by-default!),
//! falling back to GitHub Releases `latest.json`. Format is 100% compatible with standard
//! Tauri v2 updater manifests plus optional `sha256` and `irohTicket` fields.

use crate::freenet::{derive_contract_key, list_local_contracts, FreenetContractKind};
use crate::social::sha256_hex;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::Path;

pub const DEFAULT_GITHUB_UPDATE_URL: &str =
    "https://github.com/ElainaJourney/Anamnesis/releases/latest/download/latest.json";

pub const RELEASE_CONTRACT_SCOPE: &str = "org.anamnesis.desktop.release";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlatformAsset {
    pub url: String,
    #[serde(default)]
    pub signature: String,
    #[serde(default)]
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iroh_ticket: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub pub_date: String,
    pub platforms: BTreeMap<String, UpdatePlatformAsset>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AvailableUpdate {
    pub current_version: String,
    pub latest_version: String,
    pub notes: String,
    pub pub_date: String,
    pub target: String,
    pub asset: UpdatePlatformAsset,
    /// `"freenet" | "github"`.
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckReport {
    pub available: bool,
    pub current_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    pub checked_source: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<AvailableUpdate>,
}

/// Map current `(OS, ARCH)` to the Tauri updater platform key.
pub fn current_platform_target() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-aarch64",
        ("macos", "x86_64") => "darwin-x86_64",
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("windows", "x86_64") => "windows-x86_64",
        ("windows", "aarch64") => "windows-aarch64",
        _ => "unknown",
    }
}

fn parse_semver(raw: &str) -> Option<((u64, u64, u64), Option<String>)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p.to_string())),
        None => (trimmed, None),
    };
    let core = core.split('+').next().unwrap_or(core);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some(((major, minor, patch), pre))
}

/// Compare two SemVer strings (`"1.1.0"` > `"1.1.0-rc.1"` > `"1.0.1"`).
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    match (parse_semver(a), parse_semver(b)) {
        (Some((pa, prea)), Some((pb, preb))) => match pa.cmp(&pb) {
            Ordering::Equal => match (prea, preb) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater, // final > pre-release
                (Some(_), None) => Ordering::Less,
                (Some(x), Some(y)) => x.cmp(&y),
            },
            other => other,
        },
        _ => a.cmp(b),
    }
}

/// Evaluate whether `manifest` offers a newer build for `target`.
pub fn evaluate_update(
    current_version: &str,
    target: &str,
    manifest: &UpdateManifest,
    source: &str,
) -> UpdateCheckReport {
    let clean_current = current_version.trim().trim_start_matches(['v', 'V']);
    let clean_latest = manifest.version.trim().trim_start_matches(['v', 'V']);

    if compare_semver(clean_latest, clean_current) != Ordering::Greater {
        return UpdateCheckReport {
            available: false,
            current_version: clean_current.to_string(),
            latest_version: Some(clean_latest.to_string()),
            checked_source: source.to_string(),
            message: format!("Anamnesis v{} is up to date.", clean_current),
            update: None,
        };
    }

    let Some(asset) = manifest.platforms.get(target).cloned() else {
        return UpdateCheckReport {
            available: false,
            current_version: clean_current.to_string(),
            latest_version: Some(clean_latest.to_string()),
            checked_source: source.to_string(),
            message: format!(
                "Update v{} is published, but no installer was listed yet for {}.",
                clean_latest, target
            ),
            update: None,
        };
    };

    UpdateCheckReport {
        available: true,
        current_version: clean_current.to_string(),
        latest_version: Some(clean_latest.to_string()),
        checked_source: source.to_string(),
        message: format!("Update available: Anamnesis v{} (via {}).", clean_latest, source),
        update: Some(AvailableUpdate {
            current_version: clean_current.to_string(),
            latest_version: clean_latest.to_string(),
            notes: manifest.notes.clone(),
            pub_date: manifest.pub_date.clone(),
            target: target.to_string(),
            asset,
            source: source.to_string(),
        }),
    }
}

/// Verify SHA-256 hex digest of downloaded installer bytes.
pub fn verify_payload_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.is_empty() {
        return Err("Missing expected SHA-256 checksum".to_string());
    }
    let actual = sha256_hex(bytes);
    if actual != expected {
        return Err(format!(
            "Update integrity check failed (expected {}, got {})",
            expected, actual
        ));
    }
    Ok(())
}

/// Load a locally mirrored Freenet `anm.release.v1` manifest if present.
pub fn load_local_release_manifest(user_state_root: &Path) -> Option<UpdateManifest> {
    let target_key = derive_contract_key(FreenetContractKind::Release, RELEASE_CONTRACT_SCOPE);
    list_local_contracts(user_state_root)
        .into_iter()
        .find(|rec| rec.kind == FreenetContractKind::Release && rec.contract_key == target_key)
        .and_then(|rec| serde_json::from_value::<UpdateManifest>(rec.payload).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_semver_orders_versions_and_prereleases() {
        assert_eq!(compare_semver("v1.2.0", "1.1.9"), Ordering::Greater);
        assert_eq!(compare_semver("1.1.0", "1.1.0-rc.1"), Ordering::Greater);
        assert_eq!(compare_semver("1.1.0", "1.1.0"), Ordering::Equal);
        assert_eq!(compare_semver("1.0.1", "1.1.0"), Ordering::Less);
    }

    #[test]
    fn evaluate_update_detects_newer_target_and_ignores_older() {
        let mut platforms = BTreeMap::new();
        platforms.insert(
            "darwin-aarch64".to_string(),
            UpdatePlatformAsset {
                url: "https://example.com/Anamnesis.dmg".to_string(),
                signature: "sig".to_string(),
                sha256: "abc".to_string(),
                iroh_ticket: None,
            },
        );
        let manifest = UpdateManifest {
            version: "1.2.0".to_string(),
            notes: "Freenet improvements".to_string(),
            pub_date: "2026-12-20T00:00:00Z".to_string(),
            platforms,
        };
        let up = evaluate_update("1.1.0", "darwin-aarch64", &manifest, "freenet");
        assert!(up.available);
        assert_eq!(up.update.unwrap().latest_version, "1.2.0");

        let same = evaluate_update("1.2.0", "darwin-aarch64", &manifest, "github");
        assert!(!same.available);
    }

    #[test]
    fn verify_payload_sha256_accepts_match_and_rejects_mismatch() {
        let digest = sha256_hex(b"abc");
        assert!(verify_payload_sha256(b"abc", &digest).is_ok());
        assert!(verify_payload_sha256(b"abd", &digest).is_err());
    }
}
