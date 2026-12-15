//! `p2p_iroh.rs` — Level 1 Zero-Config Encrypted P2P Engine powered by `iroh` (QUIC + TLS 1.3).
//!
//! Security & UX Guarantees:
//!   - **Zero port forwarding, zero Tailscale/WireGuard, zero open HTTP ports:**
//!     `iroh` handles NAT hole-punching and end-to-end encrypted relay fallback
//!     automatically using mutual Ed25519 public-key authentication.
//!   - **Strict Paired-Friend Allowlist:**
//!     Every incoming QUIC connection cryptographically proves the remote peer's
//!     Ed25519 `EndpointId`. If that `EndpointId` is NOT in `<archive_root>/state/friends.json`,
//!     the connection is closed immediately (`403 unpaired peer`).
//!   - **Zero Crypto Jargon for End Users:**
//!     The local Ed25519 secret key is generated once and persisted quietly at
//!     `<archive_root>/state/iroh_node.key`. Your public `EndpointId` + relay hint are
//!     automatically embedded inside your friendly `anamnesis://invite/...` code!

use anamnesis_core::events::now_iso;
use anamnesis_core::network::{
    build_sync_envelope, ingest_sync_envelope_counts, load_network_config, PeerSyncOutcome,
    SyncEnvelope,
};
use anamnesis_core::social::{
    is_authorized_iroh_peer, load_friends, load_or_create_identity, save_identity,
};
use iroh::endpoint::presets;
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayUrl, SecretKey};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::runtime::Runtime;

/// Dedicated ALPN protocol name for Anamnesis Level 1 encrypted P2P sync.
pub const ANAMNESIS_SYNC_ALPN: &[u8] = b"anamnesis/sync/1";
/// Maximum incoming `SyncEnvelope` payload size (512 KB — covers profile + cheers + recent posts).
const MAX_ENVELOPE_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IrohNodeStatus {
    pub enabled: bool,
    pub online: bool,
    pub node_id: String,
    pub relay_url: String,
    pub last_error: Option<String>,
}

struct IrohInner {
    online: bool,
    node_id: String,
    relay_url: String,
    last_error: Option<String>,
    endpoint: Option<Endpoint>,
}

/// Thread-safe handle shared across Tauri commands & the local companion bridge.
#[derive(Clone)]
pub struct IrohP2pHandle {
    inner: Arc<RwLock<IrohInner>>,
    runtime: Arc<Runtime>,
    archive_root: Arc<RwLock<PathBuf>>,
}

impl IrohP2pHandle {
    /// Start the `iroh` background runtime and (if Level 1 P2P is enabled) bind an encrypted
    /// QUIC endpoint + paired-friend accept loop. Never blocks Desktop App startup!
    pub fn start(archive_root: Arc<RwLock<PathBuf>>) -> Self {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("failed to start Tokio runtime for iroh P2P"),
        );

        let handle = Self {
            inner: Arc::new(RwLock::new(IrohInner {
                online: false,
                node_id: String::new(),
                relay_url: String::new(),
                last_error: None,
                endpoint: None,
            })),
            runtime,
            archive_root,
        };

        let boot_handle = handle.clone();
        handle.runtime.spawn(async move {
            boot_handle.ensure_started_if_enabled().await;
        });

        handle
    }

    /// Snapshot live `iroh` node status for the Desktop UI & Sidebar.
    pub fn status(&self) -> IrohNodeStatus {
        let archive = self.current_archive_root();
        let cfg = load_network_config(&archive);
        let guard = self.inner.read().ok();
        match guard {
            Some(st) => IrohNodeStatus {
                enabled: cfg.p2p_enabled,
                online: cfg.p2p_enabled && st.online && st.endpoint.is_some(),
                node_id: st.node_id.clone(),
                relay_url: st.relay_url.clone(),
                last_error: st.last_error.clone(),
            },
            None => IrohNodeStatus {
                enabled: cfg.p2p_enabled,
                online: false,
                node_id: String::new(),
                relay_url: String::new(),
                last_error: Some("Lock unavailable".to_string()),
            },
        }
    }

    /// Re-apply `NetworkConfig.p2p_enabled` after the user toggles Level 1 P2P in the UI.
    pub fn refresh_from_config(&self) {
        let h = self.clone();
        self.runtime.spawn(async move {
            let archive = h.current_archive_root();
            let cfg = load_network_config(&archive);
            if cfg.p2p_enabled {
                h.ensure_started_if_enabled().await;
            } else {
                h.shutdown_endpoint().await;
            }
        });
    }

    /// Shut down any active `iroh` endpoint and rebind using the newly switched learner's key.
    pub fn reload_for_active_user(&self) {
        let h = self.clone();
        self.runtime.spawn(async move {
            h.shutdown_endpoint().await;
            let state_root = h.current_archive_root();
            let cfg = load_network_config(&state_root);
            if cfg.p2p_enabled {
                h.ensure_started_if_enabled().await;
            }
        });
    }

    fn current_archive_root(&self) -> PathBuf {
        self.archive_root
            .read()
            .map(|p| p.clone())
            .unwrap_or_default()
    }

    async fn shutdown_endpoint(&self) {
        let ep_opt = {
            if let Ok(mut st) = self.inner.write() {
                st.online = false;
                st.endpoint.take()
            } else {
                None
            }
        };
        if let Some(ep) = ep_opt {
            ep.close().await;
        }
    }

    /// Bind the `iroh` QUIC endpoint (loading or creating `state/iroh_node.key`),
    /// mirror our `EndpointId` + relay hint into `state/identity.json`, and spawn the
    /// mutually-authenticated incoming sync accept loop.
    async fn ensure_started_if_enabled(&self) {
        let archive = self.current_archive_root();
        let cfg = load_network_config(&archive);
        if !cfg.p2p_enabled {
            return;
        }
        if self
            .inner
            .read()
            .map(|s| s.endpoint.is_some())
            .unwrap_or(false)
        {
            return;
        }

        let secret_key = match load_or_create_secret_key(&archive) {
            Ok(k) => k,
            Err(err) => {
                if let Ok(mut st) = self.inner.write() {
                    st.last_error = Some(err);
                }
                return;
            }
        };

        let bind_res = Endpoint::builder(presets::N0)
            .secret_key(secret_key)
            .alpns(vec![ANAMNESIS_SYNC_ALPN.to_vec()])
            .bind()
            .await;

        let endpoint = match bind_res {
            Ok(ep) => ep,
            Err(err) => {
                if let Ok(mut st) = self.inner.write() {
                    st.online = false;
                    st.last_error = Some(format!("iroh bind failed: {}", err));
                }
                return;
            }
        };

        let node_id = endpoint.id().to_string();
        let initial_relay = first_relay_url_string(&endpoint);

        if let Ok(mut st) = self.inner.write() {
            st.online = true;
            st.node_id = node_id.clone();
            st.relay_url = initial_relay.clone();
            st.last_error = None;
            st.endpoint = Some(endpoint.clone());
        }
        persist_iroh_info_to_identity(&archive, &node_id, &initial_relay);

        // Wait briefly in background for relay discovery to finish, then refresh `identity.json`
        let relay_handle = self.clone();
        let relay_ep = endpoint.clone();
        let relay_node_id = node_id.clone();
        tokio::spawn(async move {
            let _ = tokio::time::timeout(Duration::from_secs(6), relay_ep.online()).await;
            let live_relay = first_relay_url_string(&relay_ep);
            if !live_relay.is_empty() {
                if let Ok(mut st) = relay_handle.inner.write() {
                    st.relay_url = live_relay.clone();
                }
                let root = relay_handle.current_archive_root();
                persist_iroh_info_to_identity(&root, &relay_node_id, &live_relay);
            }
        });

        // Spawn the strictly authenticated incoming QUIC sync loop
        let accept_archive = Arc::clone(&self.archive_root);
        tokio::spawn(async move {
            while let Some(incoming) = endpoint.accept().await {
                let archive_ref = Arc::clone(&accept_archive);
                tokio::spawn(async move {
                    if let Err(err) = handle_incoming_connection(incoming, archive_ref).await {
                        eprintln!("[anamnesis-iroh] Incoming peer sync ended: {}", err);
                    }
                });
            }
        });
    }

    /// Trigger an encrypted `iroh` QUIC sync with one specific paired friend (blocking helper
    /// for synchronous Tauri commands / bridge requests with tight timeouts).
    pub fn sync_single_friend_blocking(
        &self,
        friend_node_id: &str,
        friend_relay_url: &str,
        target_peer_id: &str,
    ) -> Result<(usize, usize), String> {
        let h = self.clone();
        let nid = friend_node_id.trim().to_string();
        let rurl = friend_relay_url.trim().to_string();
        let tpid = target_peer_id.trim().to_string();
        self.runtime
            .block_on(async move { h.sync_single_friend(&nid, &rurl, &tpid).await })
    }

    /// Fire-and-forget encrypted `iroh` delivery (used after clicking 🔥 Cheer so the UI stays instant!).
    pub fn trigger_friend_sync_async(
        &self,
        friend_node_id: String,
        friend_relay_url: String,
        target_peer_id: String,
    ) {
        if friend_node_id.trim().is_empty() {
            return;
        }
        let h = self.clone();
        self.runtime.spawn(async move {
            let _ = h
                .sync_single_friend(&friend_node_id, &friend_relay_url, &target_peer_id)
                .await;
        });
    }

    /// Fire-and-forget encrypted `iroh` sync across all paired friends that carry an
    /// `iroh_node_id` (used when publishing a Subject/Course chat message or study feed post).
    pub fn trigger_all_friends_sync_async(&self) {
        let h = self.clone();
        self.runtime.spawn(async move {
            let archive = h.current_archive_root();
            let Ok(friends) = load_friends(&archive) else {
                return;
            };
            for friend in friends {
                if friend.iroh_node_id.trim().is_empty() {
                    continue;
                }
                let _ = h
                    .sync_single_friend(
                        &friend.iroh_node_id,
                        &friend.iroh_relay_url,
                        &friend.peer_id,
                    )
                    .await;
            }
        });
    }

    /// Sync all paired friends that carry an `iroh_node_id` over encrypted QUIC streams.
    pub fn sync_all_friends_blocking(&self) -> Result<PeerSyncOutcome, String> {
        let h = self.clone();
        self.runtime.block_on(async move {
            let archive = h.current_archive_root();
            let friends = load_friends(&archive)?;
            let mut outcome = PeerSyncOutcome {
                synced_peers: 0,
                failed_peers: 0,
                received_cheers: 0,
                received_posts: 0,
                messages: Vec::new(),
            };

            for friend in friends {
                if friend.iroh_node_id.trim().is_empty() {
                    continue;
                }
                match h
                    .sync_single_friend(
                        &friend.iroh_node_id,
                        &friend.iroh_relay_url,
                        &friend.peer_id,
                    )
                    .await
                {
                    Ok((cheers, posts)) => {
                        outcome.synced_peers += 1;
                        outcome.received_cheers += cheers;
                        outcome.received_posts += posts;
                        outcome
                            .messages
                            .push(format!("Synced with {} via iroh P2P", friend.display_name));
                    }
                    Err(err) => {
                        outcome.failed_peers += 1;
                        outcome
                            .messages
                            .push(format!("{} offline ({})", friend.display_name, err));
                    }
                }
            }
            Ok(outcome)
        })
    }

    async fn sync_single_friend(
        &self,
        friend_node_id: &str,
        friend_relay_url: &str,
        target_peer_id: &str,
    ) -> Result<(usize, usize), String> {
        self.ensure_started_if_enabled().await;
        let endpoint = self
            .inner
            .read()
            .ok()
            .and_then(|st| st.endpoint.clone())
            .ok_or_else(|| "Level 1 iroh P2P is disabled or starting up".to_string())?;

        let remote_id: EndpointId = friend_node_id
            .trim()
            .parse()
            .map_err(|e| format!("Invalid friend iroh Node ID: {}", e))?;

        let mut addr = EndpointAddr::new(remote_id);
        if !friend_relay_url.trim().is_empty() {
            if let Ok(relay) = friend_relay_url.trim().parse::<RelayUrl>() {
                addr = addr.with_relay_url(relay);
            }
        }

        let conn = tokio::time::timeout(
            Duration::from_secs(8),
            endpoint.connect(addr, ANAMNESIS_SYNC_ALPN),
        )
        .await
        .map_err(|_| "Timed out reaching peer".to_string())?
        .map_err(|e| format!("Could not connect to peer: {}", e))?;

        let archive = self.current_archive_root();
        let outgoing = build_sync_envelope(&archive, Some(target_peer_id))?;
        let payload = serde_json::to_vec(&outgoing)
            .map_err(|e| format!("Failed to encode sync envelope: {}", e))?;

        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| format!("Failed opening encrypted QUIC stream: {}", e))?;

        send.write_all(&payload)
            .await
            .map_err(|e| format!("Failed writing sync envelope: {}", e))?;
        send.finish()
            .map_err(|e| format!("Failed finishing QUIC stream: {}", e))?;

        let reply_bytes = tokio::time::timeout(
            Duration::from_secs(6),
            recv.read_to_end(MAX_ENVELOPE_BYTES),
        )
        .await
        .map_err(|_| "Timed out waiting for peer reply".to_string())?
        .map_err(|e| format!("Failed reading peer reply: {}", e))?;

        let reply_env: SyncEnvelope = serde_json::from_slice(&reply_bytes)
            .map_err(|e| format!("Invalid SyncEnvelope from peer: {}", e))?;

        let (received_cheers, received_posts) =
            ingest_sync_envelope_counts(&archive, &reply_env, "iroh")?;
        conn.close(0u32.into(), b"done");
        Ok((received_cheers, received_posts))
    }
}

/// Handle a single incoming encrypted QUIC connection:
///   1. Verify the remote Ed25519 `EndpointId` belongs to a paired friend in `state/friends.json`.
///   2. Read their `SyncEnvelope`, merge their streaks/cheers, and reply with ours!
async fn handle_incoming_connection(
    incoming: iroh::endpoint::Incoming,
    archive_root: Arc<RwLock<PathBuf>>,
) -> Result<(), String> {
    let conn = incoming
        .await
        .map_err(|e| format!("QUIC handshake failed: {}", e))?;
    let remote_node_id = conn.remote_id().to_string();
    let archive = archive_root
        .read()
        .map(|p| p.clone())
        .unwrap_or_default();

    // Strict Zero-Trust Check: only already-paired friends can sync with this device!
    if !is_authorized_iroh_peer(&archive, &remote_node_id) {
        conn.close(403u32.into(), b"unpaired peer");
        return Err(format!("Rejected unpaired peer {}", remote_node_id));
    }

    let (mut send, mut recv) = tokio::time::timeout(Duration::from_secs(6), conn.accept_bi())
        .await
        .map_err(|_| "Timed out waiting for peer stream".to_string())?
        .map_err(|e| format!("accept_bi failed: {}", e))?;

    let req_bytes = tokio::time::timeout(
        Duration::from_secs(6),
        recv.read_to_end(MAX_ENVELOPE_BYTES),
    )
    .await
    .map_err(|_| "Timed out reading peer sync payload".to_string())?
    .map_err(|e| format!("read_to_end failed: {}", e))?;

    let incoming_env: SyncEnvelope = serde_json::from_slice(&req_bytes)
        .map_err(|e| format!("Malformed SyncEnvelope: {}", e))?;
    let sender_peer_id = incoming_env.profile.peer_id.clone();

    let _ = ingest_sync_envelope_counts(&archive, &incoming_env, "iroh")?;
    let reply_env = build_sync_envelope(&archive, Some(&sender_peer_id))?;
    let reply_bytes = serde_json::to_vec(&reply_env)
        .map_err(|e| format!("Failed encoding reply envelope: {}", e))?;

    send.write_all(&reply_bytes)
        .await
        .map_err(|e| format!("Failed writing reply: {}", e))?;
    send.finish()
        .map_err(|e| format!("Failed finishing reply stream: {}", e))?;

    // Give the QUIC FIN frame a brief moment to flush before closing cleanly
    tokio::time::sleep(Duration::from_millis(80)).await;
    conn.close(0u32.into(), b"ok");
    Ok(())
}

fn first_relay_url_string(endpoint: &Endpoint) -> String {
    endpoint
        .addr()
        .relay_urls()
        .next()
        .map(|u| u.to_string())
        .unwrap_or_default()
}

/// Mirror the active `iroh` EndpointId + RelayUrl onto `state/identity.json` so
/// generated `anamnesis://invite/...` codes always include live P2P reachability.
fn persist_iroh_info_to_identity(archive_root: &Path, node_id: &str, relay_url: &str) {
    if let Ok(mut id) = load_or_create_identity(archive_root) {
        let changed = id.iroh_node_id != node_id || (!relay_url.is_empty() && id.iroh_relay_url != relay_url);
        if changed {
            id.iroh_node_id = node_id.to_string();
            if !relay_url.is_empty() {
                id.iroh_relay_url = relay_url.to_string();
            }
            id.updated_at = now_iso();
            let _ = save_identity(archive_root, &id);
        }
    }
}

/// Load or generate a persistent 32-byte Ed25519 key in `<archive_root>/state/iroh_node.key`.
fn load_or_create_secret_key(archive_root: &Path) -> Result<SecretKey, String> {
    let key_path = archive_root.join("state").join("iroh_node.key");
    if key_path.exists() {
        let hex_str = fs::read_to_string(&key_path)
            .map_err(|e| format!("Failed to read {}: {}", key_path.display(), e))?;
        if let Some(bytes) = decode_hex_32(hex_str.trim()) {
            return Ok(SecretKey::from_bytes(&bytes));
        }
    }

    // Generate a fresh key using OS randomness (never hardcode or derive from predictable inputs!)
    let mut raw = [0u8; 32];
    fill_os_random(&mut raw)?;
    let key = SecretKey::from_bytes(&raw);

    if let Some(parent) = key_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let encoded: String = key.to_bytes().iter().map(|b| format!("{:02x}", b)).collect();
    fs::write(&key_path, encoded)
        .map_err(|e| format!("Failed to write {}: {}", key_path.display(), e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
    }

    Ok(key)
}

fn fill_os_random(dest: &mut [u8; 32]) -> Result<(), String> {
    getrandom::getrandom(dest).map_err(|e| format!("Failed reading OS entropy: {}", e))
}

fn decode_hex_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}
