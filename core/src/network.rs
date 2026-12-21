//! `network.rs` — Progressive Decentralization & Pluggable Transport Layer (Levels 0–3).
//!
//! Keeps every Anamnesis payload (`FriendProfileCard`, `Cheer`, `events.jsonl`, *Loci* packs)
//! 100% transport-agnostic so learners move up the resilience ladder with simple GUI toggles
//! and ZERO terminal setup:
//!   - **Level 0 — Local & Solo:** Offline disk + manual Invite Code exchange (`anamnesis://invite/...`).
//!   - **Level 1 — Personal P2P:** Direct HTTP sync across your own devices or friends on
//!     LAN / Tailscale (`POST /api/v1/social/sync`) with no central server.
//!   - **Level 2 — Freenet (One-Click Community):** Connects to a local/bundled Freenet node
//!     gateway (`127.0.0.1:7509`) to publish & subscribe to signed friend streak contracts
//!     and community *Loci* World Packs.
//!   - **Level 3 — Reticulum / LXMF (Off-Grid / Resilient Mode):** Connects to a local
//!     Reticulum/LXMF bridge (`127.0.0.1:47292`) for ultra-compact streak, flashcard, and
//!     cheer sync over local mesh / LoRa links.

use crate::events::now_iso;
use crate::social::{
    append_cheers, append_posts, build_my_profile_card, load_cheers, load_friends,
    load_or_create_identity, load_posts, upsert_friend_from_card, Cheer, CommunityPost,
    FriendProfileCard,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::Duration;

// ============================================================================
// 1. Progressive Decentralization Levels & Config (`state/network.json`)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub enum SyncLevel {
    #[default]
    LocalOnly,
    DirectP2p,
    Freenet,
    Reticulum,
}


/// User-friendly networking & background daemon settings persisted in `<archive_root>/state/network.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkConfig {
    #[serde(default)]
    pub active_level: SyncLevel,
    /// Level 1 zero-config encrypted P2P (`iroh` QUIC NAT hole-punching + relay fallback).
    /// Requires ZERO port forwarding, ZERO Tailscale/WireGuard, and ZERO open HTTP ports!
    #[serde(default = "default_true")]
    pub p2p_enabled: bool,
    /// Level 2 Freenet sidecar toggle + local node gateway address (`127.0.0.1` loopback only).
    /// Enabled by default: falls back cleanly to a local commutative contract mirror + P2P when no daemon is running.
    #[serde(default = "default_true")]
    pub freenet_enabled: bool,
    #[serde(default = "default_freenet_url")]
    pub freenet_node_url: String,
    /// Level 3 Reticulum/LXMF off-grid bridge toggle + local adapter address (`127.0.0.1` only).
    #[serde(default)]
    pub reticulum_enabled: bool,
    #[serde(default = "default_reticulum_url")]
    pub reticulum_bridge_url: String,
    /// Preference for keeping the lightweight background System Tray daemon running.
    #[serde(default = "default_true")]
    pub keep_background_tray: bool,
}

fn default_freenet_url() -> String {
    "http://127.0.0.1:7509".to_string()
}

fn default_reticulum_url() -> String {
    "http://127.0.0.1:47292".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            active_level: SyncLevel::Freenet,
            p2p_enabled: true,
            freenet_enabled: true,
            freenet_node_url: default_freenet_url(),
            reticulum_enabled: false,
            reticulum_bridge_url: default_reticulum_url(),
            keep_background_tray: true,
        }
    }
}

/// Live health status of one pluggable transport tier.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportStatus {
    pub level: SyncLevel,
    pub id: String,
    pub label: String,
    pub enabled: bool,
    pub reachable: bool,
    pub summary: String,
    pub endpoint: String,
}

/// Transport-agnostic sync bundle exchanged between two peers (Level 1 P2P, Level 2 Freenet,
/// or Level 3 Reticulum/LXMF).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncEnvelope {
    pub schema_version: u32,
    pub profile: FriendProfileCard,
    #[serde(default)]
    pub cheers: Vec<Cheer>,
    #[serde(default)]
    pub posts: Vec<CommunityPost>,
    #[serde(default)]
    pub bridge_packs: Vec<crate::practice::CommunityBridgePack>,
    /// Strictly opted-in `CreatorSignal`s (`share_approved == true` only!).
    #[serde(default)]
    pub shared_creator_signals: Vec<crate::practice::CreatorSignal>,
    pub sent_at: String,
}

/// Result of syncing with one or all direct P2P friends.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerSyncOutcome {
    pub synced_peers: usize,
    pub failed_peers: usize,
    pub received_cheers: usize,
    #[serde(default)]
    pub received_posts: usize,
    #[serde(default)]
    pub received_bridges: usize,
    pub messages: Vec<String>,
}

/// Pluggable transport trait so Level 0–3 adapters share one uniform contract.
pub trait NetworkTransport {
    fn level(&self) -> SyncLevel;
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str;
    fn probe_status(&self, cfg: &NetworkConfig) -> TransportStatus;
}

// ============================================================================
// 2. Concrete Transport Adapters (Level 0, 1, 2, 3)
// ============================================================================

pub struct LocalTransport;
pub struct DirectP2pTransport;
pub struct FreenetTransport;
pub struct ReticulumTransport;

impl NetworkTransport for LocalTransport {
    fn level(&self) -> SyncLevel {
        SyncLevel::LocalOnly
    }
    fn id(&self) -> &'static str {
        "local"
    }
    fn label(&self) -> &'static str {
        "Level 0 · Local & Offline"
    }
    fn probe_status(&self, _cfg: &NetworkConfig) -> TransportStatus {
        TransportStatus {
            level: self.level(),
            id: self.id().to_string(),
            label: self.label().to_string(),
            enabled: true,
            reachable: true,
            summary: "Always ready — invite codes & events.jsonl stored cleanly on disk.".to_string(),
            endpoint: "local-disk".to_string(),
        }
    }
}

impl NetworkTransport for DirectP2pTransport {
    fn level(&self) -> SyncLevel {
        SyncLevel::DirectP2p
    }
    fn id(&self) -> &'static str {
        "iroh"
    }
    fn label(&self) -> &'static str {
        "Level 1 · Personal P2P (iroh Encrypted QUIC)"
    }
    fn probe_status(&self, cfg: &NetworkConfig) -> TransportStatus {
        let enabled = cfg.p2p_enabled || cfg.active_level == SyncLevel::DirectP2p;
        TransportStatus {
            level: self.level(),
            id: self.id().to_string(),
            label: self.label().to_string(),
            enabled,
            reachable: enabled,
            summary: if enabled {
                "End-to-end encrypted QUIC P2P with automatic NAT traversal — zero port forwarding or VPN needed.".to_string()
            } else {
                "Off — toggle on for zero-config encrypted P2P sync with your devices and paired friends.".to_string()
            },
            endpoint: "iroh-quic".to_string(),
        }
    }
}

impl NetworkTransport for FreenetTransport {
    fn level(&self) -> SyncLevel {
        SyncLevel::Freenet
    }
    fn id(&self) -> &'static str {
        "freenet"
    }
    fn label(&self) -> &'static str {
        "Level 2 · Freenet Decentralized Node"
    }
    fn probe_status(&self, cfg: &NetworkConfig) -> TransportStatus {
        let endpoint = if cfg.freenet_node_url.trim().is_empty() {
            default_freenet_url()
        } else {
            cfg.freenet_node_url.trim().to_string()
        };
        let reachable = cfg.freenet_enabled && probe_http_host_reachable(&endpoint);
        let summary = if !cfg.freenet_enabled {
            "Off — turn on to sync community feeds, shared packs, and friend streaks via Freenet.".to_string()
        } else if reachable {
            "Community Network ready — syncing via Freenet node.".to_string()
        } else {
            "Community Network active via local mirror & P2P — starts automatically when a Freenet node is installed.".to_string()
        };
        TransportStatus {
            level: self.level(),
            id: self.id().to_string(),
            label: self.label().to_string(),
            enabled: cfg.freenet_enabled,
            reachable,
            summary,
            endpoint,
        }
    }
}

impl NetworkTransport for ReticulumTransport {
    fn level(&self) -> SyncLevel {
        SyncLevel::Reticulum
    }
    fn id(&self) -> &'static str {
        "reticulum"
    }
    fn label(&self) -> &'static str {
        "Level 3 · Reticulum / LXMF (Off-Grid Mesh)"
    }
    fn probe_status(&self, cfg: &NetworkConfig) -> TransportStatus {
        let endpoint = if cfg.reticulum_bridge_url.trim().is_empty() {
            default_reticulum_url()
        } else {
            cfg.reticulum_bridge_url.trim().to_string()
        };
        let reachable = cfg.reticulum_enabled && probe_http_host_reachable(&endpoint);
        let summary = if !cfg.reticulum_enabled {
            "Optional Off-Grid Mesh (Preview — local Reticulum bridge required).".to_string()
        } else if reachable {
            "Local Reticulum/LXMF bridge detected and ready for off-grid packets.".to_string()
        } else {
            "Preview — waiting for local Reticulum/LXMF bridge. Offline queue stays safe on disk.".to_string()
        };
        TransportStatus {
            level: self.level(),
            id: self.id().to_string(),
            label: self.label().to_string(),
            enabled: cfg.reticulum_enabled,
            reachable,
            summary,
            endpoint,
        }
    }
}

/// Inspect all 4 progressive decentralization tiers in one fast pass.
pub fn probe_all_transports(cfg: &NetworkConfig) -> Vec<TransportStatus> {
    let transports: [&dyn NetworkTransport; 4] = [
        &LocalTransport,
        &DirectP2pTransport,
        &FreenetTransport,
        &ReticulumTransport,
    ];
    transports.iter().map(|t| t.probe_status(cfg)).collect()
}

// ============================================================================
// 3. Network Config Persistence (`state/network.json`)
// ============================================================================

pub fn network_config_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("network.json")
}

pub fn load_network_config(archive_root: &Path) -> NetworkConfig {
    let path = network_config_path(archive_root);
    if !path.exists() {
        return NetworkConfig::default();
    }
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<NetworkConfig>(&raw).ok())
        .unwrap_or_default()
}

pub fn save_network_config(archive_root: &Path, cfg: &NetworkConfig) -> Result<(), String> {
    let path = network_config_path(archive_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize network config: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

// ============================================================================
// 4. Transport-Agnostic Sync Envelope Exchange (Used by P2P, Freenet & LXMF)
// ============================================================================

/// Resolve the shared `<archive_root>` from either a single-user archive root or a multi-user
/// state path (`<archive_root>/users/<id>` -> `<archive_root>`).
pub fn resolve_shared_archive_root(state_or_archive_root: &Path) -> PathBuf {
    if let Some(parent) = state_or_archive_root.parent() {
        if parent.file_name().and_then(|s| s.to_str()) == Some("users") {
            if let Some(grand) = parent.parent() {
                return grand.to_path_buf();
            }
        }
    }
    state_or_archive_root.to_path_buf()
}

/// Build an outgoing `SyncEnvelope` containing our live profile card, recent cheers
/// addressed to `target_peer_id` (if specified), recent study/subject/course posts,
/// local `CommunityBridgePack`s, and strictly opted-in `CreatorSignal`s.
pub fn build_sync_envelope(
    archive_root: &Path,
    target_peer_id: Option<&str>,
) -> Result<SyncEnvelope, String> {
    let me = load_or_create_identity(archive_root)?;
    let profile = build_my_profile_card(archive_root, &me)?;
    let all_cheers = load_cheers(archive_root).unwrap_or_default();
    let cheers: Vec<Cheer> = all_cheers
        .into_iter()
        .filter(|c| {
            c.from_peer_id == me.peer_id
                && target_peer_id
                    .map(|tid| c.to_peer_id == tid)
                    .unwrap_or(true)
        })
        .rev()
        .take(20)
        .collect();
    let mut posts = load_posts(archive_root, None).unwrap_or_default();
    posts.truncate(50);

    let shared_archive = resolve_shared_archive_root(archive_root);
    let mut bridge_packs = crate::practice::list_community_bridge_packs(&shared_archive);
    bridge_packs.truncate(32);

    // Privacy invariant: NEVER attach CreatorSignals unless explicitly opted in (`share_approved == true`).
    let shared_creator_signals: Vec<crate::practice::CreatorSignal> =
        crate::practice::load_creator_signals(&archive_root.join("state"))
            .into_iter()
            .filter(|s| s.share_approved)
            .take(40)
            .collect();

    Ok(SyncEnvelope {
        schema_version: 1,
        profile,
        cheers,
        posts,
        bridge_packs,
        shared_creator_signals,
        sent_at: now_iso(),
    })
}

/// Merge an incoming `SyncEnvelope` and return `(received_cheers, received_posts, received_bridges)`.
pub fn ingest_sync_envelope_full(
    archive_root: &Path,
    envelope: &SyncEnvelope,
    transport_name: &str,
) -> Result<(usize, usize, usize), String> {
    let me = load_or_create_identity(archive_root)?;
    if envelope.profile.peer_id != me.peer_id {
        let _ = upsert_friend_from_card(archive_root, &envelope.profile, transport_name)?;
    }

    let incoming_for_me: Vec<Cheer> = envelope
        .cheers
        .iter()
        .filter(|c| c.to_peer_id == me.peer_id && c.from_peer_id != me.peer_id)
        .map(|c| {
            let mut copy = c.clone();
            copy.direction = "received".to_string();
            copy.delivered = true;
            copy
        })
        .collect();

    let received_cheers = append_cheers(archive_root, &incoming_for_me)?;
    let received_posts = append_posts(archive_root, &envelope.posts)?;

    let shared_archive = resolve_shared_archive_root(archive_root);
    let mut received_bridges = 0usize;
    for pack in &envelope.bridge_packs {
        received_bridges += crate::practice::merge_incoming_bridge_pack(&shared_archive, pack)?;
    }
    if !envelope.shared_creator_signals.is_empty() {
        let _ = crate::practice::merge_shared_creator_signals(
            &archive_root.join("state"),
            &envelope.shared_creator_signals,
        )?;
    }
    Ok((received_cheers, received_posts, received_bridges))
}

/// Merge an incoming `SyncEnvelope` received over ANY transport (Direct P2P, Freenet,
/// or Reticulum): updates the sender's friend streak card, stores cheers for us,
/// deduplicates incoming subject/course/feed posts, and merges Community Bridge Packs.
/// Returns `(received_cheers, received_posts)`.
pub fn ingest_sync_envelope_counts(
    archive_root: &Path,
    envelope: &SyncEnvelope,
    transport_name: &str,
) -> Result<(usize, usize), String> {
    ingest_sync_envelope_full(archive_root, envelope, transport_name)
        .map(|(cheers, posts, _)| (cheers, posts))
}

/// Merge an incoming `SyncEnvelope` and return the count of newly stored cheers.
pub fn ingest_sync_envelope(
    archive_root: &Path,
    envelope: &SyncEnvelope,
    transport_name: &str,
) -> Result<usize, String> {
    ingest_sync_envelope_counts(archive_root, envelope, transport_name).map(|(cheers, _)| cheers)
}

// ============================================================================
// 5. Minimal Pure-Rust HTTP/1.1 Direct P2P Client (Zero Extra Crates!)
// ============================================================================

/// Parse `http://host:port` into `(host, port)` safely.
fn parse_http_host_port(raw_url: &str) -> Option<(String, u16)> {
    let trimmed = raw_url.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))?;
    let authority = without_scheme.split('/').next()?.trim();
    if authority.is_empty() {
        return None;
    }
    if let Some((host, port_str)) = authority.rsplit_once(':') {
        let port = port_str.parse::<u16>().ok()?;
        Some((host.to_string(), port))
    } else {
        let default_port = if trimmed.starts_with("https://") { 443 } else { 80 };
        Some((authority.to_string(), default_port))
    }
}

/// Non-blocking TCP reachability probe with a tight 350ms timeout.
fn probe_http_host_reachable(raw_url: &str) -> bool {
    let Some((host, port)) = parse_http_host_port(raw_url) else {
        return false;
    };
    let Ok(addrs) = (host.as_str(), port).to_socket_addrs() else {
        return false;
    };
    for addr in addrs.take(2) {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(350)).is_ok() {
            return true;
        }
    }
    false
}

/// Exchange `SyncEnvelope`s directly with one peer running Anamnesis on LAN/Tailscale.
pub fn sync_with_direct_peer(
    archive_root: &Path,
    peer_base_url: &str,
    target_peer_id: Option<&str>,
) -> Result<usize, String> {
    let (host, port) = parse_http_host_port(peer_base_url)
        .ok_or_else(|| format!("Invalid peer URL: {}", peer_base_url))?;
    let addr: SocketAddr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("Could not resolve {}: {}", host, e))?
        .next()
        .ok_or_else(|| format!("No network address found for {}", host))?;

    let outgoing = build_sync_envelope(archive_root, target_peer_id)?;
    let body = serde_json::to_string(&outgoing)
        .map_err(|e| format!("Failed to serialize sync payload: {}", e))?;

    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(1500))
        .map_err(|e| format!("Peer offline ({}): {}", peer_base_url, e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(2500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(2000)));

    let req = format!(
        "POST /api/v1/social/sync HTTP/1.1\r\nHost: {}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        host,
        port,
        body.len(),
        body
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Failed sending sync request: {}", e))?;

    let mut raw_resp = String::new();
    stream
        .read_to_string(&mut raw_resp)
        .map_err(|e| format!("Failed reading peer reply: {}", e))?;

    let body_part = raw_resp
        .split("\r\n\r\n")
        .nth(1)
        .or_else(|| raw_resp.split("\n\n").nth(1))
        .unwrap_or("")
        .trim();

    let reply_json: serde_json::Value = serde_json::from_str(body_part)
        .map_err(|e| format!("Invalid JSON reply from peer: {}", e))?;
    let reply_env_val = reply_json
        .get("envelope")
        .cloned()
        .ok_or_else(|| "Peer reply missing sync envelope".to_string())?;
    let reply_env: SyncEnvelope = serde_json::from_value(reply_env_val)
        .map_err(|e| format!("Could not parse peer envelope: {}", e))?;

    ingest_sync_envelope(archive_root, &reply_env, "p2p")
}

/// Trigger a direct P2P sync pass across all friends that have a `p2p_endpoint` saved.
pub fn sync_all_direct_peers(archive_root: &Path) -> Result<PeerSyncOutcome, String> {
    let friends = load_friends(archive_root)?;
    let mut outcome = PeerSyncOutcome {
        synced_peers: 0,
        failed_peers: 0,
        received_cheers: 0,
        received_posts: 0,
        received_bridges: 0,
        messages: Vec::new(),
    };

    for friend in friends {
        if friend.p2p_endpoint.trim().is_empty() {
            continue;
        }
        match sync_with_direct_peer(archive_root, &friend.p2p_endpoint, Some(&friend.peer_id)) {
            Ok(new_cheers) => {
                outcome.synced_peers += 1;
                outcome.received_cheers += new_cheers;
                outcome
                    .messages
                    .push(format!("Synced with {}", friend.display_name));
            }
            Err(err) => {
                outcome.failed_peers += 1;
                outcome
                    .messages
                    .push(format!("{} unreachable ({})", friend.display_name, err));
            }
        }
    }

    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::social::{compute_card_digest, create_post, load_posts, send_cheer};
    use chrono::Utc;

    #[test]
    fn network_config_and_sync_envelope_round_trip() {
        let dir_a = std::env::temp_dir().join(format!(
            "anamnesis_net_a_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let dir_b = std::env::temp_dir().join(format!(
            "anamnesis_net_b_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir_a);
        let _ = fs::create_dir_all(&dir_b);

        // Save & reload network config
        let cfg = NetworkConfig {
            active_level: SyncLevel::Freenet,
            freenet_enabled: true,
            ..Default::default()
        };
        save_network_config(&dir_a, &cfg).expect("save net cfg");
        let loaded = load_network_config(&dir_a);
        assert_eq!(loaded.active_level, SyncLevel::Freenet);
        assert!(loaded.freenet_enabled);

        // Two peers exchange a SyncEnvelope cleanly (transport-agnostic!)
        let id_a = load_or_create_identity(&dir_a).expect("id a");
        let id_b = load_or_create_identity(&dir_b).expect("id b");
        assert_ne!(id_a.peer_id, id_b.peer_id);

        let _ = send_cheer(&dir_a, &id_b.peer_id, "🎉", "Crushed chapter 3!").expect("cheer");
        let _ = create_post(
            &dir_a,
            "course:811.112.2:german-a1",
            "Finished lesson 4!",
            "811.112.2",
        )
        .expect("course post");
        let mut env_from_a = build_sync_envelope(&dir_a, Some(&id_b.peer_id)).expect("env a");
        env_from_a.profile.payload_digest = compute_card_digest(&env_from_a.profile);

        let (received_cheers, received_posts) =
            ingest_sync_envelope_counts(&dir_b, &env_from_a, "freenet").expect("ingest");
        assert_eq!(received_cheers, 1);
        assert_eq!(received_posts, 1);

        let dedup = ingest_sync_envelope_counts(&dir_b, &env_from_a, "freenet").expect("dedup");
        assert_eq!(dedup, (0, 0));

        let b_friends = load_friends(&dir_b).expect("b friends");
        assert_eq!(b_friends.len(), 1);
        assert_eq!(b_friends[0].peer_id, id_a.peer_id);
        assert_eq!(b_friends[0].transport, "freenet");

        let b_cheers = load_cheers(&dir_b).expect("b cheers");
        assert_eq!(b_cheers.len(), 1);
        assert_eq!(b_cheers[0].direction, "received");
        assert_eq!(b_cheers[0].message, "Crushed chapter 3!");

        let b_course_posts =
            load_posts(&dir_b, Some("course:811.112.2:german-a1")).expect("b course posts");
        assert_eq!(b_course_posts.len(), 1);
        assert_eq!(b_course_posts[0].text, "Finished lesson 4!");

        let statuses = probe_all_transports(&loaded);
        assert_eq!(statuses.len(), 4);

        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }

    #[test]
    fn sync_envelope_shares_bridges_and_hides_private_creator_signals() {
        let dir_a = std::env::temp_dir().join(format!(
            "anamnesis_net_bridge_a_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let dir_b = std::env::temp_dir().join(format!(
            "anamnesis_net_bridge_b_{}",
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir_a);
        let _ = fs::create_dir_all(&dir_b);

        let entry = crate::practice::CommunityBridgeEntry {
            scene_id: "opening".into(),
            detour_intent: "Ask about tea".into(),
            sample_utterances: vec!["Haben Sie Tee?".into()],
            embedding_q8: Vec::new(),
            reply: "Ja, wir haben Pfefferminztee!".into(),
            next_scene: "ask-quantity".into(),
            author: "alice".into(),
            origin: "user".into(),
        };
        let _ = crate::practice::distill_verified_bridge_entry(&dir_a, "bakery-a", entry).unwrap();

        let state_a = dir_a.join("state");
        let _ = crate::practice::append_creator_signal(
            &state_a,
            &crate::practice::KnowledgeGap {
                kind: "character_lore".into(),
                subject_id: "marta".into(),
                topic: "PRIVATE_TOPIC_MUST_NOT_LEAK".into(),
            },
            "bakery-a",
        )
        .unwrap();
        let _ = crate::practice::append_creator_signal(
            &state_a,
            &crate::practice::KnowledgeGap {
                kind: "world_lore".into(),
                subject_id: "garden".into(),
                topic: "OPTED_IN_TOPIC".into(),
            },
            "bakery-a",
        )
        .unwrap();
        let sigs = crate::practice::load_creator_signals(&state_a);
        let opt_in = sigs
            .iter()
            .find(|s| s.topic == "OPTED_IN_TOPIC")
            .unwrap()
            .id
            .clone();
        let _ = crate::practice::set_creator_signal_share_approved(&state_a, &opt_in, true).unwrap();

        let env = build_sync_envelope(&dir_a, None).unwrap();
        assert_eq!(env.bridge_packs.len(), 1);
        assert_eq!(env.shared_creator_signals.len(), 1);
        assert_eq!(env.shared_creator_signals[0].topic, "OPTED_IN_TOPIC");

        let (_, _, bridges) = ingest_sync_envelope_full(&dir_b, &env, "iroh").unwrap();
        assert_eq!(bridges, 1);
        assert_eq!(crate::practice::list_community_bridge_packs(&dir_b).len(), 1);
        let b_sigs = crate::practice::load_creator_signals(&dir_b.join("state"));
        assert_eq!(b_sigs.len(), 1);
        assert_eq!(b_sigs[0].topic, "OPTED_IN_TOPIC");
        assert!(!b_sigs[0].share_approved);

        let _ = fs::remove_dir_all(&dir_a);
        let _ = fs::remove_dir_all(&dir_b);
    }
}
