//! `freenet_sidecar.rs` — Managed Zero-CLI Level 2 Freenet Sidecar & Outbox Flusher.
//!
//! Runs silently in the background alongside `p2p_iroh.rs`:
//! 1. If a local Freenet node is already listening on `127.0.0.1:7509` (or the user's configured
//!    URL), attaches cleanly (`mode = "externalNode"`).
//! 2. Otherwise, if a `freenet` binary lives in `<archive_root>/plugins/org.anamnesis.network.freenet/`
//!    or on `PATH`, spawns it on loopback with isolated data dir `<user_state>/state/freenet/node-data`
//!    (`mode = "managedSidecar"`).
//! 3. Otherwise, enters graceful `mode = "localMirror"` — zero scary errors! Every post, profile,
//!    and pack descriptor stays mirrored locally in `state/freenet/` and flushes automatically the
//!    moment a node comes online.

use anamnesis_core::freenet::{
    freenet_dir, list_local_contracts, load_outbox, mark_outbox_entries_flushed, FreenetOutboxEntry,
};
use anamnesis_core::network::load_network_config;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::runtime::Runtime;

const FREENET_WS_PATH: &str = "/v1/contract/command";
const FREENET_PLUGIN_ID: &str = "org.anamnesis.network.freenet";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FreenetSidecarStatus {
    pub enabled: bool,
    /// `"externalNode" | "managedSidecar" | "localMirror" | "disabled"`.
    pub mode: String,
    pub online: bool,
    pub gateway_url: String,
    pub ws_url: String,
    pub binary_path: Option<String>,
    pub pending_outbox: usize,
    pub local_contracts: usize,
    pub last_error: Option<String>,
}

struct FreenetInner {
    mode: String,
    online: bool,
    gateway_url: String,
    ws_url: String,
    binary_path: Option<String>,
    last_error: Option<String>,
    child: Option<Child>,
}

impl Drop for FreenetInner {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Thread-safe handle shared across Tauri commands & startup hooks.
#[derive(Clone)]
pub struct FreenetSidecarHandle {
    inner: Arc<Mutex<FreenetInner>>,
    runtime: Arc<Runtime>,
    archive_root: Arc<RwLock<PathBuf>>,
    user_state_root: Arc<RwLock<PathBuf>>,
}

impl FreenetSidecarHandle {
    pub fn start(
        archive_root: Arc<RwLock<PathBuf>>,
        user_state_root: Arc<RwLock<PathBuf>>,
    ) -> Self {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .build()
                .expect("failed to start Tokio runtime for Freenet sidecar"),
        );

        let handle = Self {
            inner: Arc::new(Mutex::new(FreenetInner {
                mode: "localMirror".to_string(),
                online: false,
                gateway_url: "http://127.0.0.1:7509".to_string(),
                ws_url: format!("ws://127.0.0.1:7509{}", FREENET_WS_PATH),
                binary_path: None,
                last_error: None,
                child: None,
            })),
            runtime,
            archive_root,
            user_state_root,
        };

        let boot = handle.clone();
        handle.runtime.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || boot.reconcile_and_flush()).await;
        });

        handle
    }

    pub fn status(&self) -> FreenetSidecarStatus {
        let user_root = self.current_user_state_root();
        let cfg = load_network_config(&user_root);
        let pending_outbox = load_outbox(&user_root).len();
        let local_contracts = list_local_contracts(&user_root).len();
        let guard = self.inner.lock().ok();
        match guard {
            Some(st) => FreenetSidecarStatus {
                enabled: cfg.freenet_enabled,
                mode: if cfg.freenet_enabled {
                    st.mode.clone()
                } else {
                    "disabled".to_string()
                },
                online: cfg.freenet_enabled && st.online,
                gateway_url: st.gateway_url.clone(),
                ws_url: st.ws_url.clone(),
                binary_path: st.binary_path.clone(),
                pending_outbox,
                local_contracts,
                last_error: st.last_error.clone(),
            },
            None => FreenetSidecarStatus {
                enabled: cfg.freenet_enabled,
                mode: "localMirror".to_string(),
                online: false,
                gateway_url: cfg.freenet_node_url.clone(),
                ws_url: gateway_to_ws_url(&cfg.freenet_node_url),
                binary_path: None,
                pending_outbox,
                local_contracts,
                last_error: Some("Sidecar lock unavailable".to_string()),
            },
        }
    }

    pub fn refresh_from_config(&self) {
        let h = self.clone();
        self.runtime.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || h.reconcile_and_flush()).await;
        });
    }

    pub fn reload_for_active_user(&self) {
        self.refresh_from_config();
    }

    pub fn trigger_flush_async(&self) {
        let h = self.clone();
        self.runtime.spawn(async move {
            let _ = tokio::task::spawn_blocking(move || {
                let _ = h.flush_outbox_if_online();
            })
            .await;
        });
    }

    pub fn reconcile_and_flush(&self) -> FreenetSidecarStatus {
        let archive_root = self.current_archive_root();
        let user_root = self.current_user_state_root();
        let cfg = load_network_config(&user_root);
        let gateway_url = if cfg.freenet_node_url.trim().is_empty() {
            "http://127.0.0.1:7509".to_string()
        } else {
            cfg.freenet_node_url.trim().to_string()
        };
        let ws_url = gateway_to_ws_url(&gateway_url);
        let found_bin = find_freenet_binary(&archive_root);

        if !cfg.freenet_enabled {
            if let Ok(mut st) = self.inner.lock() {
                if let Some(mut child) = st.child.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                st.mode = "disabled".to_string();
                st.online = false;
                st.gateway_url = gateway_url;
                st.ws_url = ws_url;
                st.binary_path = found_bin.map(|p| p.to_string_lossy().to_string());
                st.last_error = None;
            }
            return self.status();
        }

        // 1. Check if an external Freenet node is already listening on the configured loopback port.
        if probe_tcp_gateway(&gateway_url) {
            if let Ok(mut st) = self.inner.lock() {
                st.mode = "externalNode".to_string();
                st.online = true;
                st.gateway_url = gateway_url;
                st.ws_url = ws_url;
                st.binary_path = found_bin.map(|p| p.to_string_lossy().to_string());
                st.last_error = None;
            }
            let _ = self.flush_outbox_if_online();
            return self.status();
        }

        // 2. Otherwise, if a local `freenet` binary is present, start it quietly as a managed sidecar.
        if let Some(bin_path) = found_bin {
            let port = parse_gateway_port(&gateway_url).unwrap_or(7509);
            let data_dir = freenet_dir(&user_root).join("node-data");
            let _ = std::fs::create_dir_all(&data_dir);
            let spawn_res = Command::new(&bin_path)
                .args(["network", "--ws-api-port", &port.to_string()])
                .env("FREENET_DATA_DIR", &data_dir)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();

            match spawn_res {
                Ok(child) => {
                    // Give the sidecar a short moment to bind the loopback WebSocket port.
                    let mut online = false;
                    for _ in 0..8 {
                        std::thread::sleep(Duration::from_millis(250));
                        if probe_tcp_gateway(&gateway_url) {
                            online = true;
                            break;
                        }
                    }
                    if let Ok(mut st) = self.inner.lock() {
                        if let Some(mut prev) = st.child.take() {
                            let _ = prev.kill();
                            let _ = prev.wait();
                        }
                        st.child = Some(child);
                        st.mode = if online {
                            "managedSidecar".to_string()
                        } else {
                            "localMirror".to_string()
                        };
                        st.online = online;
                        st.gateway_url = gateway_url;
                        st.ws_url = ws_url;
                        st.binary_path = Some(bin_path.to_string_lossy().to_string());
                        st.last_error = if online {
                            None
                        } else {
                            Some("Freenet sidecar launched; waiting for local gateway port.".to_string())
                        };
                    }
                    if online {
                        let _ = self.flush_outbox_if_online();
                    }
                    return self.status();
                }
                Err(err) => {
                    if let Ok(mut st) = self.inner.lock() {
                        st.mode = "localMirror".to_string();
                        st.online = false;
                        st.gateway_url = gateway_url;
                        st.ws_url = ws_url;
                        st.binary_path = Some(bin_path.to_string_lossy().to_string());
                        st.last_error = Some(format!("Could not start Freenet sidecar: {}", err));
                    }
                    return self.status();
                }
            }
        }

        // 3. Graceful fallback: local contract mirror + outbox stay active with zero errors.
        if let Ok(mut st) = self.inner.lock() {
            st.mode = "localMirror".to_string();
            st.online = false;
            st.gateway_url = gateway_url;
            st.ws_url = ws_url;
            st.binary_path = None;
            st.last_error = None;
        }
        self.status()
    }

    /// Flush queued outbound contract mutations to a live local Freenet WebSocket gateway.
    /// In `localMirror` mode, entries remain safely queued on disk (`returns 0`).
    pub fn flush_outbox_if_online(&self) -> usize {
        let user_root = self.current_user_state_root();
        let (gateway_url, online) = match self.inner.lock() {
            Ok(st) => (st.gateway_url.clone(), st.online),
            Err(_) => return 0,
        };
        if !online {
            return 0;
        }
        let outbox = load_outbox(&user_root);
        if outbox.is_empty() {
            return 0;
        }
        let Ok(flushed_ids) = push_outbox_over_ws(&gateway_url, &outbox) else {
            return 0;
        };
        mark_outbox_entries_flushed(&user_root, &flushed_ids).unwrap_or(0)
    }

    fn current_archive_root(&self) -> PathBuf {
        self.archive_root
            .read()
            .map(|p| p.clone())
            .unwrap_or_default()
    }

    fn current_user_state_root(&self) -> PathBuf {
        self.user_state_root
            .read()
            .map(|p| p.clone())
            .unwrap_or_default()
    }
}

/// Locate a `freenet` executable in the on-demand plugin folder or on `PATH`.
pub fn find_freenet_binary(archive_root: &Path) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "freenet.exe" } else { "freenet" };
    let plugin_candidate = archive_root
        .join("plugins")
        .join(FREENET_PLUGIN_ID)
        .join(exe_name);
    if plugin_candidate.is_file() {
        return Some(plugin_candidate);
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn gateway_to_ws_url(gateway_url: &str) -> String {
    let trimmed = gateway_url.trim().trim_end_matches('/');
    let host_part = trimmed
        .strip_prefix("https://")
        .map(|s| format!("wss://{}", s))
        .or_else(|| trimmed.strip_prefix("http://").map(|s| format!("ws://{}", s)))
        .unwrap_or_else(|| format!("ws://{}", trimmed));
    format!("{}{}", host_part, FREENET_WS_PATH)
}

fn parse_host_port(url: &str) -> Option<(String, u16)> {
    let trimmed = url.trim();
    let without_scheme = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"))
        .or_else(|| trimmed.strip_prefix("ws://"))
        .or_else(|| trimmed.strip_prefix("wss://"))
        .unwrap_or(trimmed);
    let authority = without_scheme.split('/').next()?;
    if let Some((host, port_str)) = authority.rsplit_once(':') {
        let port = port_str.parse::<u16>().ok()?;
        Some((host.to_string(), port))
    } else {
        Some((authority.to_string(), 7509))
    }
}

fn parse_gateway_port(url: &str) -> Option<u16> {
    parse_host_port(url).map(|(_, p)| p)
}

fn probe_tcp_gateway(url: &str) -> bool {
    let Some((host, port)) = parse_host_port(url) else {
        return false;
    };
    let target = format!("{}:{}", host, port);
    let Ok(addrs) = target.to_socket_addrs() else {
        return false;
    };
    for addr in addrs {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_ok() {
            return true;
        }
    }
    false
}

/// Minimal RFC-6455 loopback client sending queued contract JSON frames over `/v1/contract/command`.
/// Marks entries flushed strictly after receiving `HTTP/1.1 101` and completing socket writes.
fn push_outbox_over_ws(gateway_url: &str, entries: &[FreenetOutboxEntry]) -> Result<Vec<String>, String> {
    let (host, port) = parse_host_port(gateway_url)
        .ok_or_else(|| format!("Invalid Freenet gateway URL: {}", gateway_url))?;
    let addr: SocketAddr = format!("{}:{}", host, port)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .next()
        .ok_or_else(|| "No socket address resolved".to_string())?;

    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(600))
        .map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1200)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1200)));

    let mut key_bytes = [0u8; 16];
    let _ = getrandom::getrandom(&mut key_bytes);
    let ws_key = base64_encode(&key_bytes);

    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        FREENET_WS_PATH, host, port, ws_key
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;

    let mut resp_buf = [0u8; 1024];
    let n = stream.read(&mut resp_buf).map_err(|e| e.to_string())?;
    let header = String::from_utf8_lossy(&resp_buf[..n]);
    if !header.starts_with("HTTP/1.1 101") && !header.starts_with("HTTP/1.0 101") {
        return Err("Freenet gateway did not accept WebSocket upgrade".to_string());
    }

    let mut flushed = Vec::with_capacity(entries.len());
    for entry in entries {
        let payload = serde_json::to_string(entry).map_err(|e| e.to_string())?;
        if write_ws_masked_text_frame(&mut stream, payload.as_bytes()).is_ok() {
            flushed.push(entry.id.clone());
        } else {
            break;
        }
    }
    Ok(flushed)
}

fn write_ws_masked_text_frame(stream: &mut TcpStream, data: &[u8]) -> std::io::Result<()> {
    let mut mask = [0u8; 4];
    let _ = getrandom::getrandom(&mut mask);
    let mut frame = Vec::with_capacity(data.len() + 14);
    frame.push(0x81); // FIN + text frame
    let len = data.len();
    if len <= 125 {
        frame.push(0x80 | (len as u8));
    } else if len <= u16::MAX as usize {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, &b) in data.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream.write_all(&frame)
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_gateway_url_and_discovers_plugin_binary() {
        assert_eq!(
            gateway_to_ws_url("http://127.0.0.1:7509"),
            "ws://127.0.0.1:7509/v1/contract/command"
        );
        assert_eq!(parse_gateway_port("http://127.0.0.1:7512/"), Some(7512));

        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_fn_sidecar_{}",
            std::process::id()
        ));
        let plug_dir = tmp.join("plugins").join(FREENET_PLUGIN_ID);
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&plug_dir).unwrap();
        let exe_name = if cfg!(windows) { "freenet.exe" } else { "freenet" };
        let bin = plug_dir.join(exe_name);
        std::fs::write(&bin, b"").unwrap();
        assert_eq!(find_freenet_binary(&tmp), Some(bin));
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
