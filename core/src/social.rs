//! `social.rs` — Transport-agnostic learner identity, friends list, invite codes,
//! and accountability cheers (stored as plain human-readable files in `<archive_root>/state/`).
//!
//! Files on disk:
//!   - `state/identity.json` — Your local peer ID, display name, and sharing toggles
//!   - `state/friends.json`  — Added study partners & their latest synced streak snapshots
//!   - `state/cheers.jsonl`  — Append-only log of sent & received cheers ("🔥 Nice streak!")
//!
//! Design principle (Progressive Decentralization):
//!   Every struct here is 100% transport-agnostic JSON with deterministic SHA-256
//!   content digests, so the exact same `FriendProfileCard` and `Cheer` payloads work
//!   across Level 0 (offline invite codes), Level 1 (direct LAN/Tailscale P2P),
//!   Level 2 (Freenet contracts), and Level 3 (Reticulum/LXMF off-grid mesh).

use crate::events::{compute_streak_summary, load_events, now_iso};
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const SOCIAL_SCHEMA_VERSION: u32 = 1;

// ============================================================================
// 1. Data Schemas (Identity, Friend Profile Card, Friend Record, Cheer)
// ============================================================================

/// The local learner's shareable identity stored in `<archive_root>/state/identity.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalIdentity {
    /// Stable opaque peer identifier (e.g. `anm_a1b2c3d4e5f6...`). Never shown as raw crypto jargon.
    pub peer_id: String,
    /// Human-friendly display name shown to friends (e.g. "Elaina").
    pub display_name: String,
    /// Simple avatar icon/emoji chosen by the learner.
    #[serde(default = "default_avatar")]
    pub avatar_emoji: String,
    /// Whether to include live streak & lesson counts in shared cards.
    #[serde(default = "default_true")]
    pub share_streaks: bool,
    /// Level 1 zero-config encrypted `iroh` Ed25519 EndpointId (auto-managed, hidden from raw UI).
    #[serde(default)]
    pub iroh_node_id: String,
    /// Optional `iroh` relay URL hint embedded into Invite Codes for instant NAT traversal.
    #[serde(default)]
    pub iroh_relay_url: String,
    /// Legacy optional HTTP peer endpoint (kept only for backward-compatible JSON parsing).
    #[serde(default)]
    pub p2p_endpoint: String,
    /// Optional Level 2 Freenet contract key populated once published to Freenet.
    #[serde(default)]
    pub freenet_contract_key: String,
    pub created_at: String,
    pub updated_at: String,
}

fn default_avatar() -> String {
    "🧭".to_string()
}

fn default_true() -> bool {
    true
}

/// Compact, transport-agnostic snapshot of a learner's public study card.
/// Shared via `anamnesis://invite/...` codes, direct P2P sync, Freenet contracts, or Reticulum.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendProfileCard {
    #[serde(default = "default_social_schema")]
    pub schema_version: u32,
    pub peer_id: String,
    pub display_name: String,
    #[serde(default = "default_avatar")]
    pub avatar_emoji: String,
    #[serde(default)]
    pub current_streak: u32,
    #[serde(default)]
    pub longest_streak: u32,
    #[serde(default)]
    pub studied_today: bool,
    #[serde(default)]
    pub completed_lessons_count: usize,
    #[serde(default)]
    pub total_study_minutes: u64,
    #[serde(default)]
    pub study_flame: u8,
    #[serde(default)]
    pub craft_flame: u8,
    #[serde(default)]
    pub give_flame: u8,
    #[serde(default)]
    pub status_text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub iroh_node_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub iroh_relay_url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub p2p_endpoint: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub freenet_contract_key: String,
    pub updated_at: String,
    /// Deterministic SHA-256 digest of the canonical profile fields for integrity & deduplication.
    #[serde(default)]
    pub payload_digest: String,
}

fn default_social_schema() -> u32 {
    SOCIAL_SCHEMA_VERSION
}

/// Friend entry saved in `<archive_root>/state/friends.json`.
/// Field names (`displayName`, `currentStreak`, `studiedToday`, `statusText`) match
/// what the Firefox Native Sidebar (`sidebar.js`) reads directly!
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FriendRecord {
    pub peer_id: String,
    pub display_name: String,
    #[serde(default = "default_avatar")]
    pub avatar_emoji: String,
    #[serde(default)]
    pub current_streak: u32,
    #[serde(default)]
    pub longest_streak: u32,
    #[serde(default)]
    pub studied_today: bool,
    #[serde(default)]
    pub completed_lessons_count: usize,
    #[serde(default)]
    pub total_study_minutes: u64,
    #[serde(default)]
    pub study_flame: u8,
    #[serde(default)]
    pub craft_flame: u8,
    #[serde(default)]
    pub give_flame: u8,
    #[serde(default)]
    pub status_text: String,
    #[serde(default)]
    pub iroh_node_id: String,
    #[serde(default)]
    pub iroh_relay_url: String,
    #[serde(default)]
    pub p2p_endpoint: String,
    #[serde(default)]
    pub freenet_contract_key: String,
    /// Which transport last updated this friend: `"invite" | "p2p" | "freenet" | "reticulum"`.
    #[serde(default = "default_transport")]
    pub transport: String,
    pub added_at: String,
    pub last_synced_at: String,
}

fn default_transport() -> String {
    "invite".to_string()
}

/// Lightweight accountability cheer stored in `<archive_root>/state/cheers.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cheer {
    pub id: String,
    pub from_peer_id: String,
    pub from_name: String,
    pub to_peer_id: String,
    #[serde(default = "default_cheer_emoji")]
    pub emoji: String,
    pub message: String,
    pub timestamp: String,
    /// `"sent"` or `"received"` from the local learner's perspective.
    #[serde(default = "default_direction")]
    pub direction: String,
    #[serde(default)]
    pub delivered: bool,
}

fn default_cheer_emoji() -> String {
    "🔥".to_string()
}

fn default_direction() -> String {
    "sent".to_string()
}

/// Portable AT-Protocol-inspired signed social record stored in `<archive_root>/state/posts.jsonl`.
/// Supports BOTH Bluesky-style public posts (`channel = "public"`, `collection = "org.anamnesis.feed.post"`)
/// AND River/Fluxer-style Neighborhood channel messages (`channel = "#german-study"`,
/// `collection = "org.anamnesis.neighborhood.message"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityPost {
    pub id: String,
    pub collection: String,
    pub channel: String,
    pub author_did: String,
    pub author_peer_id: String,
    pub author_name: String,
    #[serde(default = "default_avatar")]
    pub author_avatar: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub udc_code: String,
    pub text: String,
    pub created_at: String,
    #[serde(default)]
    pub payload_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialChannel {
    pub id: String,
    pub label: String,
    pub kind: String, // "feed" | "neighborhood"
    pub description: String,
    pub udc_code: String,
}

/// Combined social state returned to the Desktop UI & Sidebar in a single call.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialSnapshot {
    pub identity: LocalIdentity,
    pub did_key: String,
    pub my_card: FriendProfileCard,
    pub invite_code: String,
    pub friends: Vec<FriendRecord>,
    pub recent_cheers: Vec<Cheer>,
    pub channels: Vec<SocialChannel>,
    pub recent_posts: Vec<CommunityPost>,
}

// ============================================================================
// 2. File Paths & Pure-Rust SHA-256 + Base64URL Helpers (Zero Extra Crates!)
// ============================================================================

pub fn identity_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("identity.json")
}

pub fn friends_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("friends.json")
}

pub fn cheers_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("cheers.jsonl")
}

pub fn posts_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("posts.jsonl")
}

/// Pure-Rust Base58BTC encoder for W3C `did:key:z...` identifiers (zero extra crates).
pub fn base58btc_encode(input: &[u8]) -> String {
    const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    let mut zeros = 0usize;
    while zeros < input.len() && input[zeros] == 0 {
        zeros += 1;
    }
    let mut digits: Vec<u8> = Vec::new();
    for &byte in &input[zeros..] {
        let mut carry = byte as u32;
        for d in digits.iter_mut() {
            carry += (*d as u32) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut out = String::with_capacity(zeros + digits.len());
    for _ in 0..zeros {
        out.push('1');
    }
    for &d in digits.iter().rev() {
        out.push(ALPHABET[d as usize] as char);
    }
    out
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    let trimmed = hex.trim();
    if trimmed.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&trimmed[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// Derive a standard W3C `did:key:z6Mk...` (Ed25519 multicodec `0xed, 0x01`) from the
/// learner's portable root identity—bridging AT Protocol / Bluesky, `iroh`, Freenet, and Reticulum!
pub fn derive_did_key(identity: &LocalIdentity) -> String {
    let pubkey_bytes: [u8; 32] = decode_hex_32(&identity.iroh_node_id).unwrap_or_else(|| {
        let fallback_hex = sha256_hex(format!("anamnesis-did-v1:{}", identity.peer_id).as_bytes());
        decode_hex_32(&fallback_hex).unwrap_or([0u8; 32])
    });
    let mut multicodec = Vec::with_capacity(34);
    multicodec.push(0xed);
    multicodec.push(0x01);
    multicodec.extend_from_slice(&pubkey_bytes);
    format!("did:key:z{}", base58btc_encode(&multicodec))
}

pub fn default_social_channels() -> Vec<SocialChannel> {
    vec![
        SocialChannel {
            id: "public".to_string(),
            label: "🌐 Public Study Feed".to_string(),
            kind: "feed".to_string(),
            description: "Bluesky / AT-Proto-style public study milestones, tips & resource shares".to_string(),
            udc_code: String::new(),
        },
        SocialChannel {
            id: "#general".to_string(),
            label: "#general".to_string(),
            kind: "neighborhood".to_string(),
            description: "Cozy Neighborhood Commons — hang out, share streaks & discover worlds".to_string(),
            udc_code: "0".to_string(),
        },
        SocialChannel {
            id: "#german-study".to_string(),
            label: "#german-study".to_string(),
            kind: "neighborhood".to_string(),
            description: "UDC 811.112.2 — German learners sharing notes, grammar wins & decks".to_string(),
            udc_code: "811.112.2".to_string(),
        },
        SocialChannel {
            id: "#loci-builders".to_string(),
            label: "#loci-builders".to_string(),
            kind: "neighborhood".to_string(),
            description: "UDC 7 — Artists, Blender modelers & lore writers building Loci together".to_string(),
            udc_code: "7".to_string(),
        },
    ]
}

/// Compact pure-Rust SHA-256 implementation (FIPS 180-4) so `anamnesis-core` can
/// generate deterministic content digests & peer IDs with zero external crypto crates.
pub fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (input.len() as u64) * 8;
    let mut padded = input.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0x00);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    h.iter().map(|word| format!("{:08x}", word)).collect()
}

/// URL-safe Base64 encoding (RFC 4648 §5, no padding) for compact Invite Codes & QR payloads.
pub fn base64url_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity((data.len() * 4).div_ceil(3));
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        }
    }
    out
}

/// Decode URL-safe (or standard) Base64 strings cleanly.
pub fn base64url_decode(input: &str) -> Result<Vec<u8>, String> {
    let clean: String = input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '=')
        .collect();
    let mut vals = Vec::with_capacity(clean.len());
    for ch in clean.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return Err(format!("Invalid character in invite code: '{}'", ch as char)),
        };
        vals.push(v);
    }

    let mut out = Vec::with_capacity((vals.len() * 3) / 4);
    let mut i = 0;
    while i < vals.len() {
        let rem = vals.len() - i;
        if rem < 2 {
            return Err("Truncated invite code".to_string());
        }
        let a = vals[i] as u32;
        let b = vals[i + 1] as u32;
        let c = if rem > 2 { vals[i + 2] as u32 } else { 0 };
        let d = if rem > 3 { vals[i + 3] as u32 } else { 0 };
        let triple = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((triple >> 16) & 0xff) as u8);
        if rem > 2 {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if rem > 3 {
            out.push((triple & 0xff) as u8);
        }
        i += 4;
    }
    Ok(out)
}

/// Compute a deterministic SHA-256 digest over a `FriendProfileCard`'s core fields.
pub fn compute_card_digest(card: &FriendProfileCard) -> String {
    let canonical = format!(
        "v{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
        card.schema_version,
        card.peer_id,
        card.display_name,
        card.current_streak,
        card.longest_streak,
        card.studied_today,
        card.completed_lessons_count,
        card.total_study_minutes,
        card.status_text,
        card.updated_at
    );
    sha256_hex(canonical.as_bytes())
}

// ============================================================================
// 3. Identity & Profile Card Persistence
// ============================================================================

/// Load `<archive_root>/state/identity.json`, or auto-create a fresh local identity on first run.
pub fn load_or_create_identity(archive_root: &Path) -> Result<LocalIdentity, String> {
    let path = identity_path(archive_root);
    if path.exists() {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
        if let Ok(parsed) = serde_json::from_str::<LocalIdentity>(&raw) {
            if !parsed.peer_id.trim().is_empty() {
                return Ok(parsed);
            }
        }
    }

    let now = now_iso();
    let user_hint = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "Learner".to_string());
    let seed = format!(
        "anamnesis|{}|{}|{}|{}",
        user_hint,
        archive_root.display(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0),
        std::process::id()
    );
    let peer_id = format!("anm_{}", &sha256_hex(seed.as_bytes())[..20]);

    let identity = LocalIdentity {
        peer_id,
        display_name: capitalize_name(&user_hint),
        avatar_emoji: default_avatar(),
        share_streaks: true,
        iroh_node_id: String::new(),
        iroh_relay_url: String::new(),
        p2p_endpoint: String::new(),
        freenet_contract_key: String::new(),
        created_at: now.clone(),
        updated_at: now,
    };
    save_identity(archive_root, &identity)?;
    Ok(identity)
}

fn capitalize_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Learner".to_string();
    }
    let mut chars = trimmed.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Learner".to_string(),
    }
}

/// Save `<archive_root>/state/identity.json` cleanly on disk.
pub fn save_identity(archive_root: &Path, identity: &LocalIdentity) -> Result<(), String> {
    let path = identity_path(archive_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(identity)
        .map_err(|e| format!("Failed to serialize identity: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

/// Build your current shareable `FriendProfileCard` directly from `identity.json` + `events.jsonl`.
pub fn build_my_profile_card(
    archive_root: &Path,
    identity: &LocalIdentity,
) -> Result<FriendProfileCard, String> {
    let events = load_events(archive_root).unwrap_or_default();
    let summary = compute_streak_summary(&events, Local::now().date_naive());

    let status_text = if !identity.share_streaks {
        "Studying offline".to_string()
    } else {
        format!(
            "Flame: Learn {}% · {} done",
            summary.flame.study_pct, summary.completed_lessons_count
        )
    };

    let mut card = FriendProfileCard {
        schema_version: SOCIAL_SCHEMA_VERSION,
        peer_id: identity.peer_id.clone(),
        display_name: identity.display_name.clone(),
        avatar_emoji: identity.avatar_emoji.clone(),
        current_streak: if identity.share_streaks {
            summary.current_streak
        } else {
            0
        },
        longest_streak: if identity.share_streaks {
            summary.longest_streak
        } else {
            0
        },
        studied_today: identity.share_streaks && summary.studied_today,
        completed_lessons_count: if identity.share_streaks {
            summary.completed_lessons_count
        } else {
            0
        },
        total_study_minutes: if identity.share_streaks {
            summary.total_study_minutes
        } else {
            0
        },
        study_flame: if identity.share_streaks {
            summary.flame.study_pct
        } else {
            0
        },
        craft_flame: if identity.share_streaks {
            summary.flame.craft_pct
        } else {
            0
        },
        give_flame: if identity.share_streaks {
            summary.flame.give_pct
        } else {
            0
        },
        status_text,
        iroh_node_id: identity.iroh_node_id.clone(),
        iroh_relay_url: identity.iroh_relay_url.clone(),
        p2p_endpoint: identity.p2p_endpoint.clone(),
        freenet_contract_key: identity.freenet_contract_key.clone(),
        updated_at: now_iso(),
        payload_digest: String::new(),
    };
    card.payload_digest = compute_card_digest(&card);
    Ok(card)
}

// ============================================================================
// 4. Zero-CLI Invite Codes (`anamnesis://invite/<base64url>`)
// ============================================================================

/// Encode a `FriendProfileCard` into a single shareable `anamnesis://invite/...` code.
pub fn encode_invite_code(card: &FriendProfileCard) -> Result<String, String> {
    let json = serde_json::to_vec(card)
        .map_err(|e| format!("Failed to serialize invite card: {}", e))?;
    Ok(format!("anamnesis://invite/{}", base64url_encode(&json)))
}

/// Decode a friend's Invite Code (supports `anamnesis://invite/...`, bare base64url, or raw JSON).
pub fn decode_invite_code(raw: &str) -> Result<FriendProfileCard, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Invite code is empty".to_string());
    }

    let card: FriendProfileCard = if trimmed.starts_with('{') {
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid invite JSON: {}", e))?
    } else {
        let token = trimmed
            .strip_prefix("anamnesis://invite/")
            .or_else(|| trimmed.split("#invite=").nth(1))
            .unwrap_or(trimmed)
            .trim();
        let bytes = base64url_decode(token)?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("Could not read invite card payload: {}", e))?
    };

    if card.peer_id.trim().is_empty() || card.display_name.trim().is_empty() {
        return Err("Invite code is missing a peer ID or display name".to_string());
    }
    if !card.payload_digest.is_empty() {
        let expected = compute_card_digest(&card);
        if expected != card.payload_digest {
            return Err("Invite code checksum mismatch — make sure the entire code was copied".to_string());
        }
    }
    Ok(card)
}

// ============================================================================
// 5. Friends List (`state/friends.json`) & Cheers (`state/cheers.jsonl`)
// ============================================================================

/// Read `<archive_root>/state/friends.json` cleanly (returns empty vec if not created yet).
pub fn load_friends(archive_root: &Path) -> Result<Vec<FriendRecord>, String> {
    let path = friends_path(archive_root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    serde_json::from_str(&raw).map_err(|e| format!("Invalid friends.json: {}", e))
}

/// Write `<archive_root>/state/friends.json` cleanly so both Desktop & Firefox Sidebar see it.
pub fn save_friends(archive_root: &Path, friends: &[FriendRecord]) -> Result<(), String> {
    let path = friends_path(archive_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(friends)
        .map_err(|e| format!("Failed to serialize friends.json: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

/// Add or refresh a friend from a decoded `FriendProfileCard` (never adds yourself).
pub fn upsert_friend_from_card(
    archive_root: &Path,
    card: &FriendProfileCard,
    transport: &str,
) -> Result<FriendRecord, String> {
    let me = load_or_create_identity(archive_root)?;
    if card.peer_id == me.peer_id {
        return Err("That's your own invite code — share it with a friend to connect!".to_string());
    }

    let mut friends = load_friends(archive_root)?;
    let now = now_iso();

    let updated = if let Some(existing) = friends.iter_mut().find(|f| f.peer_id == card.peer_id) {
        existing.display_name = card.display_name.clone();
        existing.avatar_emoji = card.avatar_emoji.clone();
        existing.current_streak = card.current_streak;
        existing.longest_streak = card.longest_streak;
        existing.studied_today = card.studied_today;
        existing.completed_lessons_count = card.completed_lessons_count;
        existing.total_study_minutes = card.total_study_minutes;
        existing.study_flame = card.study_flame;
        existing.craft_flame = card.craft_flame;
        existing.give_flame = card.give_flame;
        existing.status_text = card.status_text.clone();
        if !card.iroh_node_id.is_empty() {
            existing.iroh_node_id = card.iroh_node_id.clone();
        }
        if !card.iroh_relay_url.is_empty() {
            existing.iroh_relay_url = card.iroh_relay_url.clone();
        }
        if !card.p2p_endpoint.is_empty() {
            existing.p2p_endpoint = card.p2p_endpoint.clone();
        }
        if !card.freenet_contract_key.is_empty() {
            existing.freenet_contract_key = card.freenet_contract_key.clone();
        }
        existing.transport = transport.to_string();
        existing.last_synced_at = now;
        existing.clone()
    } else {
        let rec = FriendRecord {
            peer_id: card.peer_id.clone(),
            display_name: card.display_name.clone(),
            avatar_emoji: card.avatar_emoji.clone(),
            current_streak: card.current_streak,
            longest_streak: card.longest_streak,
            studied_today: card.studied_today,
            completed_lessons_count: card.completed_lessons_count,
            total_study_minutes: card.total_study_minutes,
            study_flame: card.study_flame,
            craft_flame: card.craft_flame,
            give_flame: card.give_flame,
            status_text: card.status_text.clone(),
            iroh_node_id: card.iroh_node_id.clone(),
            iroh_relay_url: card.iroh_relay_url.clone(),
            p2p_endpoint: card.p2p_endpoint.clone(),
            freenet_contract_key: card.freenet_contract_key.clone(),
            transport: transport.to_string(),
            added_at: now.clone(),
            last_synced_at: now,
        };
        friends.push(rec.clone());
        rec
    };

    // Sort friends by active streak descending, then alphabetically
    friends.sort_by(|a, b| {
        b.current_streak
            .cmp(&a.current_streak)
            .then_with(|| a.display_name.to_lowercase().cmp(&b.display_name.to_lowercase()))
    });

    save_friends(archive_root, &friends)?;
    Ok(updated)
}

/// Check whether a cryptographically verified remote `iroh` Node ID belongs to an
/// already-paired friend in `<archive_root>/state/friends.json`.
/// Unknown peers on the internet are strictly rejected by the `iroh` sync listener!
pub fn is_authorized_iroh_peer(archive_root: &Path, remote_node_id: &str) -> bool {
    let target = remote_node_id.trim();
    if target.is_empty() {
        return false;
    }
    load_friends(archive_root)
        .map(|friends| friends.iter().any(|f| f.iroh_node_id.trim() == target))
        .unwrap_or(false)
}

/// Remove a friend from `<archive_root>/state/friends.json` by `peer_id`.
pub fn remove_friend(archive_root: &Path, peer_id: &str) -> Result<bool, String> {
    let mut friends = load_friends(archive_root)?;
    let before = friends.len();
    friends.retain(|f| f.peer_id != peer_id);
    if friends.len() == before {
        return Ok(false);
    }
    save_friends(archive_root, &friends)?;
    Ok(true)
}

/// Load all cheers from `<archive_root>/state/cheers.jsonl`.
pub fn load_cheers(archive_root: &Path) -> Result<Vec<Cheer>, String> {
    let path = cheers_path(archive_root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(c) = serde_json::from_str::<Cheer>(trimmed) {
            out.push(c);
        }
    }
    Ok(out)
}

/// Append one or more cheers into `<archive_root>/state/cheers.jsonl`, deduplicating by `id`.
pub fn append_cheers(archive_root: &Path, incoming: &[Cheer]) -> Result<usize, String> {
    if incoming.is_empty() {
        return Ok(0);
    }
    let path = cheers_path(archive_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }

    let existing = load_cheers(archive_root)?;
    let mut seen: HashSet<String> = existing.into_iter().map(|c| c.id).collect();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Failed to open {}: {}", path.display(), e))?;

    let mut added = 0;
    for cheer in incoming {
        if cheer.id.trim().is_empty() || seen.contains(&cheer.id) {
            continue;
        }
        let line = serde_json::to_string(cheer)
            .map_err(|e| format!("Failed to serialize cheer: {}", e))?;
        writeln!(file, "{}", line)
            .map_err(|e| format!("Failed to append cheer: {}", e))?;
        seen.insert(cheer.id.clone());
        added += 1;
    }
    Ok(added)
}

/// Create and record a new outgoing accountability cheer for a friend.
pub fn send_cheer(
    archive_root: &Path,
    to_peer_id: &str,
    emoji: &str,
    message: &str,
) -> Result<Cheer, String> {
    let me = load_or_create_identity(archive_root)?;
    let ts = now_iso();
    let id_seed = format!("{}|{}|{}|{}", me.peer_id, to_peer_id, message, Utc::now().timestamp_nanos_opt().unwrap_or(0));
    let cheer = Cheer {
        id: format!("chr_{}", &sha256_hex(id_seed.as_bytes())[..16]),
        from_peer_id: me.peer_id,
        from_name: me.display_name,
        to_peer_id: to_peer_id.to_string(),
        emoji: if emoji.trim().is_empty() {
            default_cheer_emoji()
        } else {
            emoji.trim().to_string()
        },
        message: if message.trim().is_empty() {
            "Keep that streak going!".to_string()
        } else {
            message.trim().to_string()
        },
        timestamp: ts,
        direction: "sent".to_string(),
        delivered: false,
    };
    append_cheers(archive_root, std::slice::from_ref(&cheer))?;
    Ok(cheer)
}

/// Load portable public feed & neighborhood channel posts from `<archive_root>/state/posts.jsonl`.
pub fn load_posts(
    archive_root: &Path,
    channel_filter: Option<&str>,
) -> Result<Vec<CommunityPost>, String> {
    let path = posts_path(archive_root);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path).map_err(|e| format!("Failed to read posts.jsonl: {}", e))?;
    let mut posts = Vec::new();
    let filter = channel_filter
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "all");
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(post) = serde_json::from_str::<CommunityPost>(trimmed) {
            if let Some(ch) = filter {
                if post.channel != ch {
                    continue;
                }
            }
            posts.push(post);
        }
    }
    // Newest first for feeds & channels
    posts.reverse();
    Ok(posts)
}

pub fn append_posts(archive_root: &Path, incoming: &[CommunityPost]) -> Result<usize, String> {
    if incoming.is_empty() {
        return Ok(0);
    }
    let path = posts_path(archive_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create state folder: {}", e))?;
    }
    let existing = load_posts(archive_root, None)?;
    let mut seen: HashSet<String> = existing.into_iter().map(|p| p.id).collect();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Failed to open posts.jsonl: {}", e))?;

    let mut added = 0usize;
    for post in incoming {
        if seen.contains(&post.id) {
            continue;
        }
        let line = serde_json::to_string(post)
            .map_err(|e| format!("Failed to serialize post: {}", e))?;
        writeln!(file, "{}", line).map_err(|e| format!("Failed to write post: {}", e))?;
        seen.insert(post.id.clone());
        added += 1;
    }
    Ok(added)
}

/// Create and persist a new portable public post or neighborhood channel message.
pub fn create_post(
    archive_root: &Path,
    channel: &str,
    text: &str,
    udc_code: &str,
) -> Result<CommunityPost, String> {
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Err("Post text cannot be empty.".to_string());
    }
    let clean_channel = if channel.trim().is_empty() {
        "public".to_string()
    } else {
        channel.trim().to_string()
    };
    let identity = load_or_create_identity(archive_root)?;
    let author_did = derive_did_key(&identity);
    let ts = now_iso();
    let collection = if clean_channel == "public" {
        "org.anamnesis.feed.post".to_string()
    } else {
        "org.anamnesis.neighborhood.message".to_string()
    };
    let digest = sha256_hex(
        format!(
            "{}|{}|{}|{}|{}",
            collection, clean_channel, author_did, clean_text, ts
        )
        .as_bytes(),
    );
    let post = CommunityPost {
        id: format!("post_{}", &digest[..16]),
        collection,
        channel: clean_channel,
        author_did,
        author_peer_id: identity.peer_id,
        author_name: identity.display_name,
        author_avatar: identity.avatar_emoji,
        udc_code: udc_code.trim().to_string(),
        text: clean_text.to_string(),
        created_at: ts,
        payload_digest: digest,
    };
    append_posts(archive_root, std::slice::from_ref(&post))?;
    Ok(post)
}

/// Build the full `SocialSnapshot` for the Desktop UI & Sidebar.
pub fn load_social_snapshot(archive_root: &Path) -> Result<SocialSnapshot, String> {
    let identity = load_or_create_identity(archive_root)?;
    let did_key = derive_did_key(&identity);
    let my_card = build_my_profile_card(archive_root, &identity)?;
    let invite_code = encode_invite_code(&my_card)?;
    let friends = load_friends(archive_root)?;
    let mut recent_cheers = load_cheers(archive_root)?;
    recent_cheers.reverse();
    recent_cheers.truncate(20);
    let mut recent_posts = load_posts(archive_root, None)?;
    recent_posts.truncate(50);
    Ok(SocialSnapshot {
        identity,
        did_key,
        my_card,
        invite_code,
        friends,
        recent_cheers,
        channels: default_social_channels(),
        recent_posts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_abc_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn invite_code_round_trips_and_verifies_digest() {
        let mut card = FriendProfileCard {
            schema_version: 1,
            peer_id: "anm_1234567890abcdef1234".to_string(),
            display_name: "Lina".to_string(),
            avatar_emoji: "🦊".to_string(),
            current_streak: 14,
            longest_streak: 21,
            studied_today: true,
            completed_lessons_count: 42,
            total_study_minutes: 310,
            study_flame: 64,
            craft_flame: 40,
            give_flame: 0,
            status_text: "Studied today · 42 lessons done".to_string(),
            iroh_node_id: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
            iroh_relay_url: "https://use1-1.relay.iroh.network./".to_string(),
            p2p_endpoint: String::new(),
            freenet_contract_key: String::new(),
            updated_at: "2026-12-13T12:00:00Z".to_string(),
            payload_digest: String::new(),
        };
        card.payload_digest = compute_card_digest(&card);

        let code = encode_invite_code(&card).expect("encode invite");
        assert!(code.starts_with("anamnesis://invite/"));

        let decoded = decode_invite_code(&code).expect("decode invite");
        assert_eq!(decoded.peer_id, card.peer_id);
        assert_eq!(decoded.display_name, "Lina");
        assert_eq!(decoded.current_streak, 14);
        assert_eq!(
            decoded.iroh_node_id,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
        );
    }

    #[test]
    fn friends_and_cheers_persist_and_deduplicate() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_social_test_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&tmp);

        let me = load_or_create_identity(&tmp).expect("create identity");
        assert!(me.peer_id.starts_with("anm_"));

        let mut friend_card = FriendProfileCard {
            schema_version: 1,
            peer_id: "anm_friend_9999".to_string(),
            display_name: "Marcus".to_string(),
            avatar_emoji: "📚".to_string(),
            current_streak: 7,
            longest_streak: 12,
            studied_today: true,
            completed_lessons_count: 19,
            total_study_minutes: 180,
            study_flame: 52,
            craft_flame: 28,
            give_flame: 0,
            status_text: "Studied today".to_string(),
            iroh_node_id: "abcdef0123456789".to_string(),
            iroh_relay_url: String::new(),
            p2p_endpoint: String::new(),
            freenet_contract_key: String::new(),
            updated_at: now_iso(),
            payload_digest: String::new(),
        };
        friend_card.payload_digest = compute_card_digest(&friend_card);

        let saved = upsert_friend_from_card(&tmp, &friend_card, "invite").expect("add friend");
        assert_eq!(saved.display_name, "Marcus");
        assert_eq!(load_friends(&tmp).unwrap().len(), 1);

        let cheer = send_cheer(&tmp, "anm_friend_9999", "🔥", "Awesome streak!").expect("send cheer");
        // Re-appending the exact same cheer ID must deduplicate to 0 new entries
        assert_eq!(append_cheers(&tmp, std::slice::from_ref(&cheer)).unwrap(), 0);
        assert_eq!(load_cheers(&tmp).unwrap().len(), 1);

        // W3C did:key + portable public & neighborhood posts round-trip cleanly!
        let did = derive_did_key(&me);
        assert!(did.starts_with("did:key:z6Mk"));

        let pub_post = create_post(&tmp, "public", "Finished German M1!", "811.112.2").expect("public post");
        assert_eq!(pub_post.collection, "org.anamnesis.feed.post");
        let ch_post = create_post(&tmp, "#german-study", "Hallo zusammen!", "811.112.2").expect("channel post");
        assert_eq!(ch_post.collection, "org.anamnesis.neighborhood.message");
        assert_eq!(load_posts(&tmp, Some("public")).unwrap().len(), 1);
        assert_eq!(load_posts(&tmp, Some("#german-study")).unwrap().len(), 1);
        assert_eq!(load_posts(&tmp, None).unwrap().len(), 2);

        let _ = fs::remove_dir_all(&tmp);
    }
}
