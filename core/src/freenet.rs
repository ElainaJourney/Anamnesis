//! `freenet.rs` — Pure-Rust Level 2 Freenet Contract Mirror, Outbox & Dynamic Smart Seed Bank.
//!
//! Makes Freenet an invisible, zero-CLI default backbone for Anamnesis shared state:
//! - Commutative, idempotent contract envelopes (`anm.feed.v1`, `anm.pack.v1`, `anm.profile.v1`, `anm.video.v1`)
//! - Offline-safe local mirror (`<user_state>/state/freenet/contracts/`) & retryable `outbox.jsonl`
//! - Dynamic Smart Seed Bank (`<user_state>/state/freenet/seed-bank.json`) allocating a user-chosen
//!   storage budget by scarcity × recency, while protecting creator-pinned favorites forever.
//!
//! Zero network or C++ dependencies live here; `desktop/src-tauri/src/freenet_sidecar.rs` drives
//! the managed loopback `freenet` daemon and WebSocket outbox flushing.

use crate::events::now_iso;
use crate::social::{sha256_hex, CommunityPost, FriendProfileCard};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Schema version for Freenet contract payloads stored and exchanged by Anamnesis.
pub const FREENET_CONTRACT_SCHEMA_VERSION: u32 = 1;

/// Default donated storage budget for the Dynamic Smart Seed Bank (`1 GB`).
pub const DEFAULT_SEED_BUDGET_MB: u64 = 1024;

/// Kind of decentralized Freenet contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FreenetContractKind {
    Feed,
    Pack,
    Profile,
    VideoManifest,
    Release,
}

impl FreenetContractKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FreenetContractKind::Feed => "anm.feed.v1",
            FreenetContractKind::Pack => "anm.pack.v1",
            FreenetContractKind::Profile => "anm.profile.v1",
            FreenetContractKind::VideoManifest => "anm.video.v1",
            FreenetContractKind::Release => "anm.release.v1",
        }
    }
}

/// Deterministic content-addressed contract key (`anm:<kind>:<sha256[..24]>`).
pub fn derive_contract_key(kind: FreenetContractKind, scope: &str) -> String {
    let normalized = format!("{}|{}", kind.as_str(), scope.trim());
    let digest = sha256_hex(normalized.as_bytes());
    format!("anm:{}:{}", kind.as_str(), &digest[..24.min(digest.len())])
}

/// Replicated feed contract state (commutative + idempotent union over `post.id`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FreenetFeedState {
    #[serde(default = "default_contract_schema")]
    pub schema_version: u32,
    pub channel: String,
    #[serde(default)]
    pub posts: Vec<CommunityPost>,
    pub updated_at: String,
}

fn default_contract_schema() -> u32 {
    FREENET_CONTRACT_SCHEMA_VERSION
}

/// Compare two `CommunityPost` slices as a commutative, idempotent CRDT-style union keyed by `id`.
/// Deterministic ordering: newest `created_at` first, then lexicographical `id`.
pub fn merge_feed_states(a: &FreenetFeedState, b: &FreenetFeedState) -> FreenetFeedState {
    let mut by_id: HashMap<String, CommunityPost> = HashMap::new();
    for post in a.posts.iter().chain(b.posts.iter()) {
        by_id
            .entry(post.id.clone())
            .and_modify(|cur| {
                // Tie-break deterministically so `merge(a, b) == merge(b, a)`.
                if (post.created_at.as_str(), post.payload_digest.as_str())
                    > (cur.created_at.as_str(), cur.payload_digest.as_str())
                {
                    *cur = post.clone();
                }
            })
            .or_insert_with(|| post.clone());
    }

    let mut posts: Vec<CommunityPost> = by_id.into_values().collect();
    posts.sort_by(|x, y| {
        y.created_at
            .cmp(&x.created_at)
            .then_with(|| x.id.cmp(&y.id))
    });

    let updated_at = if a.updated_at >= b.updated_at {
        a.updated_at.clone()
    } else {
        b.updated_at.clone()
    };
    let channel = if !a.channel.is_empty() {
        a.channel.clone()
    } else {
        b.channel.clone()
    };

    FreenetFeedState {
        schema_version: FREENET_CONTRACT_SCHEMA_VERSION,
        channel,
        posts,
        updated_at,
    }
}

/// Small descriptor stored on Freenet for shared packs & Open Video manifests.
/// Bulk bytes stream over P2P `iroh-blobs` (with HTTPS / PeerTube fallback).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FreenetPackDescriptor {
    #[serde(default = "default_contract_schema")]
    pub schema_version: u32,
    pub pack_id: String,
    /// `"lang_pack" | "bridge_pack" | "world_pack" | "avatar_pack" | "video"`.
    pub pack_kind: String,
    pub title: String,
    #[serde(default)]
    pub udc_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub content_hash: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub iroh_ticket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub https_fallback_url: Option<String>,
    /// Optional PeerTube / ActivityPub federated URL for Open Video items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peertube_url: Option<String>,
    /// Optional `.vtt` transcript hash for instant search and slow-link reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vtt_hash: Option<String>,
    /// Optional compact audio/slide ticket for Reticulum / LXMF graceful fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reticulum_audio_ticket: Option<String>,
    #[serde(default = "default_user_origin")]
    pub origin: String,
    pub updated_at: String,
}

fn default_user_origin() -> String {
    "user".to_string()
}

/// Local mirrored snapshot of one Freenet contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreenetContractRecord {
    pub contract_key: String,
    pub kind: FreenetContractKind,
    pub scope: String,
    pub payload: serde_json::Value,
    pub content_hash: String,
    pub updated_at: String,
}

/// Queued outbound Freenet contract mutation awaiting live node flush.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreenetOutboxEntry {
    pub id: String,
    pub contract_key: String,
    pub kind: FreenetContractKind,
    /// `"put" | "update"`.
    pub op: String,
    pub payload: serde_json::Value,
    pub queued_at: String,
}

// ---------------------------------------------------------------------------
// Local mirror & outbox storage (`<user_state>/state/freenet/`)
// ---------------------------------------------------------------------------

pub fn freenet_dir(user_state_root: &Path) -> PathBuf {
    user_state_root.join("state").join("freenet")
}

fn contracts_dir(user_state_root: &Path) -> PathBuf {
    freenet_dir(user_state_root).join("contracts")
}

fn outbox_path(user_state_root: &Path) -> PathBuf {
    freenet_dir(user_state_root).join("outbox.jsonl")
}

fn contract_file_name(contract_key: &str) -> String {
    let safe: String = contract_key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{}.json", safe)
}

fn save_contract_and_queue(
    user_state_root: &Path,
    kind: FreenetContractKind,
    scope: &str,
    payload: serde_json::Value,
) -> Result<FreenetOutboxEntry, String> {
    let dir = contracts_dir(user_state_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;

    let contract_key = derive_contract_key(kind, scope);
    let path = dir.join(contract_file_name(&contract_key));
    let op = if path.exists() { "update" } else { "put" };
    let serialized_payload = serde_json::to_string(&payload)
        .map_err(|e| format!("Failed to serialize contract payload: {}", e))?;
    let content_hash = sha256_hex(serialized_payload.as_bytes());
    let updated_at = now_iso();

    let record = FreenetContractRecord {
        contract_key: contract_key.clone(),
        kind,
        scope: scope.to_string(),
        payload: payload.clone(),
        content_hash: content_hash.clone(),
        updated_at: updated_at.clone(),
    };
    let rec_json = serde_json::to_string_pretty(&record)
        .map_err(|e| format!("Failed to serialize contract record: {}", e))?;
    fs::write(&path, rec_json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;

    let outbox_id = format!(
        "fn-{}",
        &sha256_hex(format!("{}|{}", contract_key, content_hash).as_bytes())[..16]
    );
    let entry = FreenetOutboxEntry {
        id: outbox_id.clone(),
        contract_key,
        kind,
        op: op.to_string(),
        payload,
        queued_at: updated_at,
    };

    // Deduplicate identical pending payload mutations before appending.
    let existing = load_outbox(user_state_root);
    if !existing.iter().any(|e| e.id == outbox_id) {
        let o_path = outbox_path(user_state_root);
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&o_path)
            .map_err(|e| format!("Failed to open {}: {}", o_path.display(), e))?;
        let line = serde_json::to_string(&entry)
            .map_err(|e| format!("Failed to serialize outbox entry: {}", e))?;
        writeln!(f, "{}", line)
            .map_err(|e| format!("Failed to append {}: {}", o_path.display(), e))?;
    }

    Ok(entry)
}

/// Mirror & queue a `CommunityPost` into its channel's commutative Freenet feed contract.
pub fn publish_feed_post_contract(
    user_state_root: &Path,
    post: &CommunityPost,
) -> Result<FreenetOutboxEntry, String> {
    let contract_key = derive_contract_key(FreenetContractKind::Feed, &post.channel);
    let existing_path = contracts_dir(user_state_root).join(contract_file_name(&contract_key));
    let current = fs::read_to_string(&existing_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<FreenetContractRecord>(&raw).ok())
        .and_then(|rec| serde_json::from_value::<FreenetFeedState>(rec.payload).ok())
        .unwrap_or_else(|| FreenetFeedState {
            schema_version: FREENET_CONTRACT_SCHEMA_VERSION,
            channel: post.channel.clone(),
            posts: Vec::new(),
            updated_at: post.created_at.clone(),
        });

    let incoming = FreenetFeedState {
        schema_version: FREENET_CONTRACT_SCHEMA_VERSION,
        channel: post.channel.clone(),
        posts: vec![post.clone()],
        updated_at: now_iso(),
    };
    let mut merged = merge_feed_states(&current, &incoming);
    if existing_path.exists() && merged.posts == current.posts {
        // State is unchanged: preserve `current.updated_at` so re-publishing is 100% idempotent.
        merged.updated_at = current.updated_at.clone();
    }
    let payload = serde_json::to_value(&merged)
        .map_err(|e| format!("Failed to convert feed state to JSON: {}", e))?;
    save_contract_and_queue(user_state_root, FreenetContractKind::Feed, &post.channel, payload)
}

/// Mirror & queue a learner's public profile / rendezvous card (`anm.profile.v1`).
pub fn publish_profile_contract(
    user_state_root: &Path,
    card: &FriendProfileCard,
) -> Result<FreenetOutboxEntry, String> {
    let payload = serde_json::to_value(card)
        .map_err(|e| format!("Failed to convert profile card to JSON: {}", e))?;
    save_contract_and_queue(
        user_state_root,
        FreenetContractKind::Profile,
        &card.peer_id,
        payload,
    )
}

/// Mirror & queue a shared pack or Open Video manifest descriptor.
pub fn publish_pack_descriptor(
    user_state_root: &Path,
    pack: &FreenetPackDescriptor,
) -> Result<FreenetOutboxEntry, String> {
    let kind = if pack.pack_kind == "video" {
        FreenetContractKind::VideoManifest
    } else {
        FreenetContractKind::Pack
    };
    let payload = serde_json::to_value(pack)
        .map_err(|e| format!("Failed to convert pack descriptor to JSON: {}", e))?;
    save_contract_and_queue(user_state_root, kind, &pack.pack_id, payload)
}

/// Load a previously mirrored `FreenetPackDescriptor` from the local Freenet contract store.
pub fn load_pack_descriptor(
    user_state_root: &Path,
    pack_id: &str,
) -> Option<FreenetPackDescriptor> {
    let contract_key = derive_contract_key(FreenetContractKind::Pack, pack_id);
    let path = contracts_dir(user_state_root).join(contract_file_name(&contract_key));
    let raw = fs::read_to_string(path).ok()?;
    let rec = serde_json::from_str::<FreenetContractRecord>(&raw).ok()?;
    serde_json::from_value::<FreenetPackDescriptor>(rec.payload).ok()
}

/// Mirror & queue a `CommunityBridgePack` into a commutative Freenet `anm.pack.v1` contract.
/// Merges entries with any existing local mirror so updates stay idempotent & order-independent.
pub fn publish_bridge_pack_contract(
    user_state_root: &Path,
    pack: &crate::practice::CommunityBridgePack,
    udc_code: &str,
) -> Result<FreenetOutboxEntry, String> {
    let scope = format!("bridge:{}", pack.applies_to_activity_id.trim());
    let contract_key = derive_contract_key(FreenetContractKind::Pack, &scope);
    let existing_path = contracts_dir(user_state_root).join(contract_file_name(&contract_key));
    let mut merged_pack = pack.clone();
    if let Some(prev_pack) = fs::read_to_string(&existing_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<FreenetContractRecord>(&raw).ok())
        .and_then(|rec| rec.payload.get("bridgePack").cloned())
        .and_then(|v| serde_json::from_value::<crate::practice::CommunityBridgePack>(v).ok())
    {
        merged_pack.entries =
            crate::practice::merge_bridge_entries(&prev_pack.entries, &pack.entries);
    }

    let json_bytes = serde_json::to_vec(&merged_pack)
        .map_err(|e| format!("Failed to serialize bridge pack: {}", e))?;
    let content_hash = sha256_hex(&json_bytes);
    let descriptor = FreenetPackDescriptor {
        schema_version: FREENET_CONTRACT_SCHEMA_VERSION,
        pack_id: merged_pack.id.clone(),
        pack_kind: "bridge_pack".to_string(),
        title: format!("Community Bridges · {}", merged_pack.applies_to_activity_id),
        udc_code: udc_code.to_string(),
        language: None,
        content_hash,
        size_bytes: json_bytes.len() as u64,
        iroh_ticket: None,
        https_fallback_url: None,
        peertube_url: None,
        vtt_hash: None,
        reticulum_audio_ticket: None,
        origin: "user".to_string(),
        updated_at: now_iso(),
    };
    let mut payload = serde_json::to_value(&descriptor)
        .map_err(|e| format!("Failed to encode bridge descriptor: {}", e))?;
    if let Some(obj) = payload.as_object_mut() {
        obj.insert(
            "bridgePack".to_string(),
            serde_json::to_value(&merged_pack)
                .map_err(|e| format!("Failed to embed bridge pack JSON: {}", e))?,
        );
    }
    save_contract_and_queue(user_state_root, FreenetContractKind::Pack, &scope, payload)
}

/// Pull any locally mirrored Freenet `bridge_pack` contracts into `<archive_root>/packs/bridges/`.
/// Returns the total count of newly added bridge entries.
pub fn sync_mirrored_bridge_packs_to_archive(
    user_state_root: &Path,
    archive_root: &Path,
) -> Result<usize, String> {
    let mut total_added = 0usize;
    for rec in list_local_contracts(user_state_root) {
        if rec.kind != FreenetContractKind::Pack {
            continue;
        }
        let Some(bp_val) = rec.payload.get("bridgePack") else {
            continue;
        };
        if let Ok(bp) = serde_json::from_value::<crate::practice::CommunityBridgePack>(bp_val.clone()) {
            total_added += crate::practice::merge_incoming_bridge_pack(archive_root, &bp)?;
        }
    }
    Ok(total_added)
}

/// Load all pending outbound Freenet contract mutations.
pub fn load_outbox(user_state_root: &Path) -> Vec<FreenetOutboxEntry> {
    let path = outbox_path(user_state_root);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                serde_json::from_str::<FreenetOutboxEntry>(trimmed).ok()
            }
        })
        .collect()
}

/// Atomically remove flushed entry IDs from `outbox.jsonl`. Returns count removed.
pub fn mark_outbox_entries_flushed(
    user_state_root: &Path,
    flushed_ids: &[String],
) -> Result<usize, String> {
    if flushed_ids.is_empty() {
        return Ok(0);
    }
    let flushed_set: HashSet<&str> = flushed_ids.iter().map(String::as_str).collect();
    let existing = load_outbox(user_state_root);
    let mut kept = Vec::new();
    let mut removed = 0usize;
    for entry in existing {
        if flushed_set.contains(entry.id.as_str()) {
            removed += 1;
        } else {
            kept.push(entry);
        }
    }

    let path = outbox_path(user_state_root);
    if kept.is_empty() {
        let _ = fs::remove_file(&path);
    } else {
        let tmp = freenet_dir(user_state_root).join("outbox.jsonl.tmp");
        let mut buf = String::new();
        for entry in &kept {
            let line = serde_json::to_string(entry)
                .map_err(|e| format!("Failed to serialize remaining outbox entry: {}", e))?;
            buf.push_str(&line);
            buf.push('\n');
        }
        fs::write(&tmp, buf).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
        fs::rename(&tmp, &path)
            .map_err(|e| format!("Failed to replace {}: {}", path.display(), e))?;
    }
    Ok(removed)
}

/// List all locally mirrored Freenet contracts.
pub fn list_local_contracts(user_state_root: &Path) -> Vec<FreenetContractRecord> {
    let dir = contracts_dir(user_state_root);
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) == Some("json") {
            if let Ok(raw) = fs::read_to_string(&path) {
                if let Ok(rec) = serde_json::from_str::<FreenetContractRecord>(&raw) {
                    out.push(rec);
                }
            }
        }
    }
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    out
}

// ---------------------------------------------------------------------------
// Dynamic Smart Seed Bank (`<user_state>/state/freenet/seed-bank.json`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SeedBankConfig {
    #[serde(default = "default_seed_enabled")]
    pub enabled: bool,
    #[serde(default = "default_seed_budget_mb")]
    pub budget_mb: u64,
    /// `None` = Unlimited monthly upload data (default); `Some(mb)` = strict hard monthly upload cap.
    /// Hard data cap overrides ALL seeding (including active on-device content and pinned favorites).
    #[serde(default)]
    pub monthly_data_cap_mb: Option<u64>,
}

fn default_seed_enabled() -> bool {
    true
}

fn default_seed_budget_mb() -> u64 {
    DEFAULT_SEED_BUDGET_MB
}

impl Default for SeedBankConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            budget_mb: DEFAULT_SEED_BUDGET_MB,
            monthly_data_cap_mb: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SeedBankItem {
    pub content_hash: String,
    pub title: String,
    /// `"video" | "lang_pack" | "bridge_pack" | "world_pack"`.
    pub kind: String,
    #[serde(default)]
    pub creator: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub estimated_seeders: u32,
    pub last_accessed_at: String,
    /// Pinned items are kept forever to support favorite creators/resources and are exempt
    /// from the dynamic watched-cache storage cap (`budget_mb`).
    #[serde(default)]
    pub pinned: bool,
    /// Active on-device content (installed plugins, voice models, packs, and actively shelved courses
    /// currently in use) is seeded without counting against the learner's watched-content storage
    /// donation budget. Unpinned watched videos and one-off media (`active_on_device == false`)
    /// DO count toward `budget_mb`.
    #[serde(default)]
    pub active_on_device: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SeedBankSnapshot {
    pub config: SeedBankConfig,
    /// Donated watched-cache storage used (unpinned opportunistic watched media only;
    /// active tools/voice models, packs, shelved courses, and pinned items are exempt).
    pub total_bytes: u64,
    /// Active installed plugins, voice models, packs, and shelved courses (unpinned) seeded
    /// without using watched-cache donation space.
    #[serde(default)]
    pub on_device_shared_bytes: u64,
    /// Explicitly pinned items kept forever to support creators (exempt from `budget_bytes`).
    pub pinned_bytes: u64,
    pub budget_bytes: u64,
    #[serde(default)]
    pub uploaded_bytes_this_month: u64,
    #[serde(default)]
    pub monthly_data_cap_bytes: Option<u64>,
    #[serde(default)]
    pub data_cap_reached: bool,
    #[serde(default)]
    pub last_seeder_count: usize,
    pub items: Vec<SeedBankItem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeedBankFile {
    #[serde(default)]
    config: SeedBankConfig,
    #[serde(default)]
    billing_month: String,
    #[serde(default)]
    uploaded_bytes_this_month: u64,
    #[serde(default)]
    items: Vec<SeedBankItem>,
}

fn current_billing_month() -> String {
    Utc::now().format("%Y-%m").to_string()
}

fn normalize_billing_month(file: &mut SeedBankFile) {
    let now_month = current_billing_month();
    if file.billing_month != now_month {
        file.billing_month = now_month;
        file.uploaded_bytes_this_month = 0;
    }
}

/// True when this device may be the final known copy of an item (`estimated_seeders <= 1`).
pub fn is_last_seeder(item: &SeedBankItem) -> bool {
    item.estimated_seeders <= 1
}

/// Hard monthly upload data guard: strictly overrides ALL seeding (including active on-device
/// content and pinned favorites) so metered mobile or home plans are never exceeded.
pub fn can_upload_seed_bytes(
    config: &SeedBankConfig,
    uploaded_this_month: u64,
    candidate_bytes: u64,
) -> bool {
    let Some(cap_mb) = config.monthly_data_cap_mb else {
        return true;
    };
    let cap_bytes = cap_mb.saturating_mul(1024 * 1024);
    if candidate_bytes == 0 {
        uploaded_this_month < cap_bytes
    } else {
        uploaded_this_month.saturating_add(candidate_bytes) <= cap_bytes
    }
}

fn seed_bank_path(user_state_root: &Path) -> PathBuf {
    freenet_dir(user_state_root).join("seed-bank.json")
}

/// True when `kind` represents an active pack, plugin, voice model, or course rather than
/// opportunistic watched-history media cache.
pub fn is_pack_or_active_tool_kind(kind: &str) -> bool {
    let k = kind.trim().to_ascii_lowercase();
    k.ends_with("_pack") || matches!(k.as_str(), "pack" | "plugin" | "voice" | "model" | "course")
}

/// True when a `SeedBankItem` is exempt from the dynamic watched-cache storage cap (`budget_mb`):
/// - Content/models/plugins/courses currently in use on device (`active_on_device`),
/// - Packs (`lang_pack`, `bridge_pack`, `world_pack`, `avatar_pack`, `voice_pack`, etc.), or
/// - Videos/items the learner explicitly pinned to keep seeding (`pinned == true`).
pub fn is_exempt_from_storage_cap(item: &SeedBankItem) -> bool {
    item.active_on_device || item.pinned || is_pack_or_active_tool_kind(&item.kind)
}

fn build_seed_snapshot(mut file: SeedBankFile) -> SeedBankSnapshot {
    normalize_billing_month(&mut file);
    let total_bytes = file
        .items
        .iter()
        .filter(|i| !is_exempt_from_storage_cap(i))
        .map(|i| i.size_bytes)
        .sum();
    let on_device_shared_bytes = file
        .items
        .iter()
        .filter(|i| !i.pinned && is_exempt_from_storage_cap(i))
        .map(|i| i.size_bytes)
        .sum();
    let pinned_bytes = file
        .items
        .iter()
        .filter(|i| i.pinned)
        .map(|i| i.size_bytes)
        .sum();
    let last_seeder_count = file.items.iter().filter(|i| is_last_seeder(i)).count();
    let budget_bytes = if file.config.enabled {
        file.config.budget_mb.saturating_mul(1024 * 1024)
    } else {
        0
    };
    let monthly_data_cap_bytes = file
        .config
        .monthly_data_cap_mb
        .map(|mb| mb.saturating_mul(1024 * 1024));
    let data_cap_reached = monthly_data_cap_bytes
        .map(|cap| file.uploaded_bytes_this_month >= cap)
        .unwrap_or(false);

    let mut items = file.items;
    let now_epoch = Utc::now().timestamp();
    items.sort_by(|a, b| {
        b.pinned
            .cmp(&a.pinned)
            .then_with(|| is_last_seeder(b).cmp(&is_last_seeder(a)))
            .then_with(|| seed_priority_score(b, now_epoch).cmp(&seed_priority_score(a, now_epoch)))
    });
    SeedBankSnapshot {
        config: file.config,
        total_bytes,
        on_device_shared_bytes,
        pinned_bytes,
        budget_bytes,
        uploaded_bytes_this_month: file.uploaded_bytes_this_month,
        monthly_data_cap_bytes,
        data_cap_reached,
        last_seeder_count,
        items,
    }
}

fn read_seed_bank_file(user_state_root: &Path) -> SeedBankFile {
    let path = seed_bank_path(user_state_root);
    let mut file = fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SeedBankFile>(&raw).ok())
        .unwrap_or_default();
    normalize_billing_month(&mut file);
    file
}

fn write_seed_bank_file(user_state_root: &Path, file: &SeedBankFile) -> Result<(), String> {
    let dir = freenet_dir(user_state_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    let path = seed_bank_path(user_state_root);
    let json = serde_json::to_string_pretty(file)
        .map_err(|e| format!("Failed to serialize seed bank: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

/// Priority score for keeping a watched video or pack in the user's donated Seed Bank.
/// - Pinned & active on-device items return `u64::MAX`.
/// - Anti-extinction guard: sole-seeder items (`estimated_seeders <= 1`) return `u64::MAX - 1`.
/// - Other unpinned items combine:
///   - **Scarcity bonus:** `10_000 / max(1, estimated_seeders)`
///   - **Recency bonus:** `0..=2000` decaying smoothly over 30 days.
pub fn seed_priority_score(item: &SeedBankItem, now_epoch_secs: i64) -> u64 {
    if is_exempt_from_storage_cap(item) {
        return u64::MAX;
    }
    if is_last_seeder(item) {
        return u64::MAX - 1;
    }
    let scarcity = 10_000u64 / (item.estimated_seeders.max(1) as u64);
    let age_secs = DateTime::parse_from_rfc3339(&item.last_accessed_at)
        .map(|dt| (now_epoch_secs - dt.timestamp()).max(0))
        .unwrap_or(30 * 86_400);
    let window_secs = 30 * 86_400i64;
    let recency = if age_secs >= window_secs {
        0u64
    } else {
        (((window_secs - age_secs) as f64 / window_secs as f64) * 2000.0).round() as u64
    };
    scarcity.saturating_add(recency)
}

/// Return `content_hash`es of lowest-priority donated items to evict until donated `used <= budget_bytes`.
/// - Never evicts `pinned`, pack, or `active_on_device` items (none of these count toward the
///   donated watched-cache storage cap).
/// - Anti-extinction guard: when `budget_bytes > 0`, never evicts `estimated_seeders <= 1` items
///   so community content never drops to zero seeds while a seeder is participating.
pub fn plan_seed_evictions(
    items: &[SeedBankItem],
    budget_bytes: u64,
    now_epoch_secs: i64,
) -> Vec<String> {
    let mut donated_total: u64 = items
        .iter()
        .filter(|i| !is_exempt_from_storage_cap(i))
        .map(|i| i.size_bytes)
        .sum();
    if donated_total <= budget_bytes {
        return Vec::new();
    }

    let protect_last_seeder = budget_bytes > 0;
    let mut evictable: Vec<(&SeedBankItem, u64)> = items
        .iter()
        .filter(|i| {
            !is_exempt_from_storage_cap(i) && !(protect_last_seeder && is_last_seeder(i))
        })
        .map(|i| (i, seed_priority_score(i, now_epoch_secs)))
        .collect();
    // Evict lowest priority first; deterministic tie-break by hash.
    evictable.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.content_hash.cmp(&b.0.content_hash)));

    let mut evicted = Vec::new();
    for (item, _) in evictable {
        if donated_total <= budget_bytes {
            break;
        }
        evicted.push(item.content_hash.clone());
        donated_total = donated_total.saturating_sub(item.size_bytes);
    }
    evicted
}

/// Select items from the learner's OWN explicit watch history that may be re-fetched for seeding
/// into free donated storage (prioritizing `estimated_seeders == 1` first so community seeds never hit 0).
///
/// HARD CONSENT INVARIANT: Never selects any content hash that is not present in
/// `user_watch_history_hashes`. Anamnesis never downloads unfamiliar or unseen content onto a
/// learner's machine for seeding.
pub fn select_watch_history_reseed_candidates(
    candidates: &[SeedBankItem],
    user_watch_history_hashes: &HashSet<String>,
    free_budget_bytes: u64,
) -> Vec<String> {
    if free_budget_bytes == 0 || user_watch_history_hashes.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<&SeedBankItem> = candidates
        .iter()
        .filter(|c| {
            !is_exempt_from_storage_cap(c)
                && !c.content_hash.trim().is_empty()
                && user_watch_history_hashes.contains(&c.content_hash)
                && c.size_bytes <= free_budget_bytes
        })
        .collect();
    sorted.sort_by(|a, b| {
        a.estimated_seeders
            .cmp(&b.estimated_seeders)
            .then_with(|| a.size_bytes.cmp(&b.size_bytes))
            .then_with(|| a.content_hash.cmp(&b.content_hash))
    });
    let mut remaining = free_budget_bytes;
    let mut chosen = Vec::new();
    for c in sorted {
        if c.size_bytes <= remaining {
            chosen.push(c.content_hash.clone());
            remaining = remaining.saturating_sub(c.size_bytes);
        }
    }
    chosen
}

pub fn load_seed_bank(user_state_root: &Path) -> SeedBankSnapshot {
    build_seed_snapshot(read_seed_bank_file(user_state_root))
}

pub fn save_seed_bank_settings(
    user_state_root: &Path,
    budget_mb: u64,
    monthly_data_cap_mb: Option<u64>,
) -> Result<SeedBankSnapshot, String> {
    let mut file = read_seed_bank_file(user_state_root);
    file.config.budget_mb = budget_mb;
    file.config.enabled = budget_mb > 0;
    file.config.monthly_data_cap_mb = monthly_data_cap_mb;
    let budget_bytes = if file.config.enabled {
        budget_mb.saturating_mul(1024 * 1024)
    } else {
        0
    };
    let evicted: HashSet<String> = plan_seed_evictions(&file.items, budget_bytes, Utc::now().timestamp())
        .into_iter()
        .collect();
    if !evicted.is_empty() {
        file.items.retain(|i| !evicted.contains(&i.content_hash));
    }
    write_seed_bank_file(user_state_root, &file)?;
    Ok(build_seed_snapshot(file))
}

pub fn save_seed_bank_config(
    user_state_root: &Path,
    budget_mb: u64,
) -> Result<SeedBankSnapshot, String> {
    let existing = read_seed_bank_file(user_state_root);
    save_seed_bank_settings(user_state_root, budget_mb, existing.config.monthly_data_cap_mb)
}

/// Record outbound seeding bytes for the current billing month, enforcing the hard data cap.
pub fn record_seed_upload_bytes(
    user_state_root: &Path,
    bytes: u64,
) -> Result<SeedBankSnapshot, String> {
    let mut file = read_seed_bank_file(user_state_root);
    if !can_upload_seed_bytes(&file.config, file.uploaded_bytes_this_month, bytes) {
        return Err("Monthly seeding data limit reached".to_string());
    }
    file.uploaded_bytes_this_month = file.uploaded_bytes_this_month.saturating_add(bytes);
    write_seed_bank_file(user_state_root, &file)?;
    Ok(build_seed_snapshot(file))
}

pub fn record_seed_bank_item(
    user_state_root: &Path,
    item: SeedBankItem,
) -> Result<SeedBankSnapshot, String> {
    let mut file = read_seed_bank_file(user_state_root);
    if let Some(existing) = file
        .items
        .iter_mut()
        .find(|i| i.content_hash == item.content_hash)
    {
        let keep_pin = existing.pinned || item.pinned;
        *existing = item;
        existing.pinned = keep_pin;
    } else {
        file.items.push(item);
    }
    let budget_bytes = if file.config.enabled {
        file.config.budget_mb.saturating_mul(1024 * 1024)
    } else {
        0
    };
    let evicted: HashSet<String> = plan_seed_evictions(&file.items, budget_bytes, Utc::now().timestamp())
        .into_iter()
        .collect();
    if !evicted.is_empty() {
        file.items.retain(|i| !evicted.contains(&i.content_hash));
    }
    write_seed_bank_file(user_state_root, &file)?;
    Ok(build_seed_snapshot(file))
}

/// Compute a fast, deterministic SHA-256 content hash for a local media file without reading
/// gigabytes into memory (hashes file length + first 64 KB + last 64 KB).
fn fast_media_content_hash(path: &Path, size_bytes: u64) -> Result<String, String> {
    const CHUNK: usize = 65_536;
    let mut f = fs::File::open(path)
        .map_err(|e| format!("Failed to open {} for seeding hash: {}", path.display(), e))?;
    let mut buf = Vec::with_capacity(8 + CHUNK * 2);
    buf.extend_from_slice(&size_bytes.to_le_bytes());

    let mut head = vec![0u8; CHUNK.min(size_bytes as usize)];
    if !head.is_empty() {
        f.read_exact(&mut head)
            .map_err(|e| format!("Failed to read {} head: {}", path.display(), e))?;
        buf.extend_from_slice(&head);
    }
    if size_bytes > CHUNK as u64 {
        let tail_len = CHUNK.min((size_bytes - CHUNK as u64) as usize);
        f.seek(SeekFrom::End(-(tail_len as i64)))
            .map_err(|e| format!("Failed to seek {}: {}", path.display(), e))?;
        let mut tail = vec![0u8; tail_len];
        f.read_exact(&mut tail)
            .map_err(|e| format!("Failed to read {} tail: {}", path.display(), e))?;
        buf.extend_from_slice(&tail);
    }
    Ok(sha256_hex(&buf))
}

/// Record a video file that the learner just finished watching into their donated Seed Bank.
///
/// Respects the learner's storage donation setting (`enabled && budget_mb > 0`), preserves any
/// existing pin and seeder estimate, and sets `active_on_device: false` so watched media counts
/// toward the learner's watched-cache storage space donation.
pub fn record_watched_file_for_seeding(
    user_state_root: &Path,
    archive_root: &Path,
    course_id: &str,
    course_title: &str,
    relative_file: &str,
    lesson_title: &str,
) -> Result<Option<SeedBankSnapshot>, String> {
    let existing_file = read_seed_bank_file(user_state_root);
    let abs_path = crate::spec::resolve_course_file(archive_root, course_id, relative_file)?;
    if !abs_path.is_file() {
        return Ok(None);
    }
    let size_bytes = fs::metadata(&abs_path)
        .map_err(|e| format!("Failed to stat {}: {}", abs_path.display(), e))?
        .len();
    if size_bytes == 0 {
        return Ok(None);
    }
    let content_hash = fast_media_content_hash(&abs_path, size_bytes)?;
    let existing_item = existing_file
        .items
        .iter()
        .find(|i| i.content_hash == content_hash);
    let already_pinned = existing_item.is_some_and(|i| i.pinned);
    if !already_pinned && (!existing_file.config.enabled || existing_file.config.budget_mb == 0) {
        return Ok(None);
    }
    let existing_seeders = existing_item
        .map(|i| i.estimated_seeders.max(1))
        .unwrap_or(1);

    let title = if lesson_title.trim().is_empty() {
        relative_file.trim().to_string()
    } else if course_title.trim().is_empty() {
        lesson_title.trim().to_string()
    } else {
        format!("{} — {}", course_title.trim(), lesson_title.trim())
    };
    let item = SeedBankItem {
        content_hash,
        title,
        kind: if crate::analysis::is_audio_path(relative_file) {
            "audio".to_string()
        } else {
            "video".to_string()
        },
        creator: course_title.trim().to_string(),
        size_bytes,
        estimated_seeders: existing_seeders,
        last_accessed_at: now_iso(),
        pinned: false,
        active_on_device: false,
    };
    record_seed_bank_item(user_state_root, item).map(Some)
}

pub fn set_seed_item_pinned(
    user_state_root: &Path,
    content_hash: &str,
    pinned: bool,
) -> Result<SeedBankSnapshot, String> {
    let mut file = read_seed_bank_file(user_state_root);
    if let Some(item) = file.items.iter_mut().find(|i| i.content_hash == content_hash) {
        item.pinned = pinned;
        if !pinned {
            let budget_bytes = if file.config.enabled {
                file.config.budget_mb.saturating_mul(1024 * 1024)
            } else {
                0
            };
            let evicted: HashSet<String> =
                plan_seed_evictions(&file.items, budget_bytes, Utc::now().timestamp())
                    .into_iter()
                    .collect();
            if !evicted.is_empty() {
                file.items.retain(|i| !evicted.contains(&i.content_hash));
            }
        }
        write_seed_bank_file(user_state_root, &file)?;
    }
    Ok(build_seed_snapshot(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_freenet_test_{}_{}_{}",
            name,
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn post(id: &str, text: &str, ts: &str) -> CommunityPost {
        CommunityPost {
            id: id.to_string(),
            collection: "org.anamnesis.post".to_string(),
            channel: "subject:811.112.2".to_string(),
            author_did: "did:key:zTest".to_string(),
            author_peer_id: "anm_test".to_string(),
            author_name: "Learner".to_string(),
            author_avatar: "🧭".to_string(),
            udc_code: "811.112.2".to_string(),
            text: text.to_string(),
            created_at: ts.to_string(),
            payload_digest: sha256_hex(text.as_bytes()),
        }
    }

    #[test]
    fn feed_contract_merge_is_commutative_and_idempotent() {
        let a = FreenetFeedState {
            schema_version: 1,
            channel: "subject:811.112.2".to_string(),
            posts: vec![post("p1", "Hallo!", "2026-12-20T10:00:00Z")],
            updated_at: "2026-12-20T10:00:00Z".to_string(),
        };
        let b = FreenetFeedState {
            schema_version: 1,
            channel: "subject:811.112.2".to_string(),
            posts: vec![
                post("p1", "Hallo!", "2026-12-20T10:00:00Z"),
                post("p2", "Guten Tag!", "2026-12-20T11:00:00Z"),
            ],
            updated_at: "2026-12-20T11:00:00Z".to_string(),
        };

        let ab = merge_feed_states(&a, &b);
        let ba = merge_feed_states(&b, &a);
        assert_eq!(ab, ba);
        assert_eq!(ab.posts.len(), 2);
        assert_eq!(ab.posts[0].id, "p2");
        assert_eq!(merge_feed_states(&ab, &ab), ab);
    }

    #[test]
    fn publish_feed_and_outbox_flush_round_trip() {
        let dir = temp_dir("outbox");
        let p = post("p1", "Shared note", "2026-12-20T12:00:00Z");
        let queued = publish_feed_post_contract(&dir, &p).unwrap();
        assert_eq!(queued.op, "put");

        // Publishing same post twice deduplicates in outbox.
        let _ = publish_feed_post_contract(&dir, &p).unwrap();
        assert_eq!(load_outbox(&dir).len(), 1);
        assert_eq!(list_local_contracts(&dir).len(), 1);

        let removed = mark_outbox_entries_flushed(&dir, &[queued.id]).unwrap();
        assert_eq!(removed, 1);
        assert!(load_outbox(&dir).is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn seed_bank_evicts_well_seeded_items_before_rare_and_protects_last_seeder_and_pinned() {
        let now = DateTime::parse_from_rfc3339("2026-12-20T12:00:00Z")
            .unwrap()
            .timestamp();
        let items = vec![
            SeedBankItem {
                content_hash: "popular".to_string(),
                title: "Popular Lesson".to_string(),
                kind: "video".to_string(),
                creator: "A".to_string(),
                size_bytes: 600,
                estimated_seeders: 100,
                last_accessed_at: "2026-12-19T12:00:00Z".to_string(),
                pinned: false,
                active_on_device: false,
            },
            SeedBankItem {
                content_hash: "rare".to_string(),
                title: "Rare German Dialects".to_string(),
                kind: "video".to_string(),
                creator: "B".to_string(),
                size_bytes: 600,
                estimated_seeders: 1,
                last_accessed_at: "2026-12-19T12:00:00Z".to_string(),
                pinned: false,
                active_on_device: false,
            },
            SeedBankItem {
                content_hash: "pinned-popular".to_string(),
                title: "Favorite Creator Intro".to_string(),
                kind: "video".to_string(),
                creator: "C".to_string(),
                size_bytes: 600,
                estimated_seeders: 500,
                last_accessed_at: "2026-11-01T12:00:00Z".to_string(),
                pinned: true,
                active_on_device: false,
            },
        ];

        // `pinned-popular` is exempt from dynamic watched-cache budget, so 1200 fits both
        // unpinned items (`popular` + `rare` = 1200) without eviction!
        assert!(plan_seed_evictions(&items, 1200, now).is_empty());

        // Dynamic budget of 600 fits 1 unpinned item: "popular" must be evicted, keeping "rare" + "pinned-popular".
        let evicted = plan_seed_evictions(&items, 600, now);
        assert_eq!(evicted, vec!["popular".to_string()]);

        // Under a tight NON-ZERO budget, the anti-extinction guard keeps sole-seeder items (`seeders <= 1`) AND pinned items.
        let evicted_tight = plan_seed_evictions(&items, 100, now);
        assert_eq!(evicted_tight, vec!["popular".to_string()]);
        assert!(!evicted_tight.contains(&"rare".to_string()));
        assert!(!evicted_tight.contains(&"pinned-popular".to_string()));

        // Only when extra donated budget is explicitly Off (0) are unpinned donated caches evicted; pinned stays protected.
        let evicted_off = plan_seed_evictions(&items, 0, now);
        assert!(evicted_off.contains(&"popular".to_string()));
        assert!(evicted_off.contains(&"rare".to_string()));
        assert!(!evicted_off.contains(&"pinned-popular".to_string()));
    }

    #[test]
    fn active_on_device_items_do_not_consume_donated_budget_but_data_cap_overrides_all() {
        let dir = temp_dir("seed_caps");
        let on_device = SeedBankItem {
            content_hash: "active-course".to_string(),
            title: "Installed Course Pack".to_string(),
            kind: "world_pack".to_string(),
            creator: "Anamnesis".to_string(),
            size_bytes: 5 * 1024 * 1024 * 1024, // 5 GB already on device
            estimated_seeders: 2,
            last_accessed_at: now_iso(),
            pinned: false,
            active_on_device: true,
        };
        let snap = record_seed_bank_item(&dir, on_device).unwrap();
        // Default budget is 1 GB, default monthly data cap is Unlimited (`None`).
        assert_eq!(snap.config.budget_mb, 1024);
        assert_eq!(snap.config.monthly_data_cap_mb, None);
        assert_eq!(snap.total_bytes, 0);
        assert_eq!(snap.on_device_shared_bytes, 5 * 1024 * 1024 * 1024);
        assert_eq!(snap.items.len(), 1);

        // Set a hard 1 MB monthly data cap: uploads above 1 MB MUST be blocked even for active/pinned content.
        let capped = save_seed_bank_settings(&dir, 1024, Some(1)).unwrap();
        assert_eq!(capped.monthly_data_cap_bytes, Some(1024 * 1024));
        assert!(record_seed_upload_bytes(&dir, 700 * 1024).is_ok());
        assert!(record_seed_upload_bytes(&dir, 500 * 1024).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watched_videos_count_toward_storage_donation_and_unseen_content_is_never_downloaded() {
        let dir = temp_dir("seed_consent");
        let unpinned_video = SeedBankItem {
            content_hash: "watched-unpinned".to_string(),
            title: "Watched Grammar Lesson".to_string(),
            kind: "video".to_string(),
            creator: "Creator A".to_string(),
            size_bytes: 250_000,
            estimated_seeders: 1,
            last_accessed_at: now_iso(),
            pinned: false,
            active_on_device: false,
        };
        let snap = record_seed_bank_item(&dir, unpinned_video).unwrap();
        // Unpinned watched videos DO count toward the learner's dynamic storage space donation.
        assert_eq!(snap.total_bytes, 250_000);
        assert_eq!(snap.pinned_bytes, 0);
        assert_eq!(snap.on_device_shared_bytes, 0);

        // Explicitly pinning the video exempts it from `total_bytes`.
        let snap_pinned = set_seed_item_pinned(&dir, "watched-unpinned", true).unwrap();
        assert_eq!(snap_pinned.total_bytes, 0);
        assert_eq!(snap_pinned.pinned_bytes, 250_000);
        assert_eq!(snap_pinned.on_device_shared_bytes, 0);

        // Packs (even if `active_on_device: false`) are also exempt from `total_bytes`.
        let lang_pack = SeedBankItem {
            content_hash: "pack-de".to_string(),
            title: "German Language Pack".to_string(),
            kind: "lang_pack".to_string(),
            creator: "Community".to_string(),
            size_bytes: 500_000,
            estimated_seeders: 4,
            last_accessed_at: now_iso(),
            pinned: false,
            active_on_device: false,
        };
        let snap_pack = record_seed_bank_item(&dir, lang_pack).unwrap();
        assert_eq!(snap_pack.total_bytes, 0);
        assert_eq!(snap_pack.pinned_bytes, 250_000);
        assert_eq!(snap_pack.on_device_shared_bytes, 500_000);

        // Hard consent rule: unseen content is NEVER selected even if it has only 1 seeder.
        let cands = vec![
            SeedBankItem {
                content_hash: "unseen-sole-seeder".to_string(),
                title: "Never Watched By User".to_string(),
                kind: "video".to_string(),
                creator: "Unknown".to_string(),
                size_bytes: 100,
                estimated_seeders: 1,
                last_accessed_at: now_iso(),
                pinned: false,
                active_on_device: false,
            },
            SeedBankItem {
                content_hash: "watched-three-seeders".to_string(),
                title: "Previously Watched (3 seeders)".to_string(),
                kind: "video".to_string(),
                creator: "X".to_string(),
                size_bytes: 400,
                estimated_seeders: 3,
                last_accessed_at: now_iso(),
                pinned: false,
                active_on_device: false,
            },
            SeedBankItem {
                content_hash: "watched-sole-seeder".to_string(),
                title: "Previously Watched (1 seeder)".to_string(),
                kind: "video".to_string(),
                creator: "Y".to_string(),
                size_bytes: 400,
                estimated_seeders: 1,
                last_accessed_at: now_iso(),
                pinned: false,
                active_on_device: false,
            },
        ];

        // Empty watch history -> NEVER downloads anything.
        let empty_history: HashSet<String> = HashSet::new();
        assert!(select_watch_history_reseed_candidates(&cands, &empty_history, 10_000).is_empty());

        // With watch history containing the two watched items -> skips `unseen-sole-seeder`
        // and prioritizes `watched-sole-seeder` (1 seeder) ahead of `watched-three-seeders`.
        let mut history: HashSet<String> = HashSet::new();
        history.insert("watched-three-seeders".to_string());
        history.insert("watched-sole-seeder".to_string());
        assert_eq!(
            select_watch_history_reseed_candidates(&cands, &history, 500),
            vec!["watched-sole-seeder".to_string()]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_watched_file_populates_seed_bank_and_preserves_pin() {
        let dir = temp_dir("watched_seed_hook");
        let course_dir = dir.join("courses").join("demo-course");
        let lesson_dir = course_dir.join("01_Mod").join("01_Les");
        fs::create_dir_all(&lesson_dir).unwrap();
        let video_path = lesson_dir.join("video.mp4");
        fs::write(&video_path, vec![42u8; 2048]).unwrap();

        let snap = record_watched_file_for_seeding(
            &dir,
            &dir,
            "demo-course",
            "Demo Course",
            "01_Mod/01_Les/video.mp4",
            "Lesson One",
        )
        .unwrap()
        .expect("should record watched video when seeding enabled");
        assert_eq!(snap.items.len(), 1);
        assert_eq!(snap.total_bytes, 2048);
        assert!(!snap.items[0].active_on_device);
        assert_eq!(snap.items[0].title, "Demo Course — Lesson One");

        let hash = snap.items[0].content_hash.clone();
        set_seed_item_pinned(&dir, &hash, true).unwrap();

        // Re-watching preserves the existing pin without duplicating the entry.
        let snap2 = record_watched_file_for_seeding(
            &dir,
            &dir,
            "demo-course",
            "Demo Course",
            "01_Mod/01_Les/video.mp4",
            "Lesson One",
        )
        .unwrap()
        .unwrap();
        assert_eq!(snap2.items.len(), 1);
        assert!(snap2.items[0].pinned);

        // When watched-cache space donation is Off (0 MB), re-watching an already-pinned video
        // still succeeds (since pinned items are exempt), while a brand-new unpinned video is skipped.
        save_seed_bank_settings(&dir, 0, None).unwrap();
        let kept_pinned = record_watched_file_for_seeding(
            &dir,
            &dir,
            "demo-course",
            "Demo Course",
            "01_Mod/01_Les/video.mp4",
            "Lesson One",
        )
        .unwrap();
        assert!(kept_pinned.is_some());

        let video2_path = lesson_dir.join("video2.mp4");
        fs::write(&video2_path, vec![99u8; 1024]).unwrap();
        let skipped = record_watched_file_for_seeding(
            &dir,
            &dir,
            "demo-course",
            "Demo Course",
            "01_Mod/01_Les/video2.mp4",
            "Lesson Two",
        )
        .unwrap();
        assert!(skipped.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
