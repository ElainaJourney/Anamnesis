//! `llm_bridge.rs` — Zero-CLI Managed Local LLM Sidecar (`org.anamnesis.runtime.llm`)
//! & Opt-In External OpenAI-Compatible Endpoint Bridge (Ollama / LM Studio / Homelab).
//!
//! Strictly local-first & disabled by default (`enabled: false`):
//! - Fresh & Barebones installs ship `0 MB` of LLM binaries or weights.
//! - Managed `llama-server` binds strictly to loopback (`127.0.0.1:47293`), wakes lazily on
//!   demand, and unloads automatically after `idle_unload_secs` (default `300s`) so RAM/VRAM
//!   returns to Godot 3D and open tools.
//! - Never invents unauthored lore or course facts; enforces JSON output + deterministic
//!   `validate_bridge_reply_guardrails`.

use anamnesis_core::analysis::{
    apply_tier3_structuring_decisions, prepare_tier3_structuring_work, Tier3CourseLevelDecision,
    Tier3PairDecision, Tier3PassReport, Tier3StructuringDecisions,
};
use anamnesis_core::classical_ml::AutoClozeDrill;
use anamnesis_core::plugins::install_catalog_plugin;
use anamnesis_core::content::{ContentSource, Exercise};
use anamnesis_core::practice::{
    check_reply_vocab_guardrail, validate_bridge_reply_guardrails, BridgeTurnRequest,
    BridgeTurnResponse, OpenResponseFeedback, PracticeSessionDebrief, PracticeTurnRecord,
};
use anamnesis_core::worksheet::{
    find_unresolved_worksheet_candidates, merge_and_save_rescued_worksheet,
    validate_and_convert_rescued_items, RescuedWorksheetCache, Tier3RescuedItemDraft, Worksheet,
};
use anamnesis_core::social::sha256_hex;
use flate2::read::{DeflateDecoder, GzDecoder};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

pub const LLM_PLUGIN_ID: &str = "org.anamnesis.runtime.llm";
pub const MANAGED_LLM_PORT: u16 = 47293;
pub const MANAGED_LLM_ORIGIN: &str = "http://127.0.0.1:47293";
pub const MANAGED_LLM_ENDPOINT: &str = "http://127.0.0.1:47293/v1/chat/completions";
const MAX_SERVER_ARCHIVE_BYTES: usize = 240 * 1024 * 1024;
const MAX_GGUF_BYTES: u64 = 14 * 1024 * 1024 * 1024;
const MIN_GGUF_BYTES: u64 = 32 * 1024 * 1024;

// ---------------------------------------------------------------------------
// 1. Preset Catalog & Hardware Recommender
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmPresetSpec {
    pub id: String,
    pub label: String,
    pub model_name: String,
    pub file_name: String,
    pub download_url: String,
    pub license: String,
    pub approx_size_mb: u32,
    pub min_ram_gb: u32,
    #[serde(default)]
    pub installed: bool,
}

fn raw_preset_catalog() -> Vec<LlmPresetSpec> {
    vec![
        LlmPresetSpec {
            id: "tiny".to_string(),
            label: "Tiny (1.5B · ~1.0 GB)".to_string(),
            model_name: "Qwen 2.5 1.5B Instruct (Q4_K_M)".to_string(),
            file_name: "qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
            download_url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/main/qwen2.5-1.5b-instruct-q4_k_m.gguf".to_string(),
            license: "Apache-2.0".to_string(),
            approx_size_mb: 986,
            min_ram_gb: 6,
            installed: false,
        },
        LlmPresetSpec {
            id: "light".to_string(),
            label: "Light (3B · ~1.9 GB)".to_string(),
            model_name: "Qwen 2.5 3B Instruct (Q4_K_M)".to_string(),
            file_name: "qwen2.5-3b-instruct-q4_k_m.gguf".to_string(),
            download_url: "https://huggingface.co/Qwen/Qwen2.5-3B-Instruct-GGUF/resolve/main/qwen2.5-3b-instruct-q4_k_m.gguf".to_string(),
            license: "Apache-2.0".to_string(),
            approx_size_mb: 1930,
            min_ram_gb: 12,
            installed: false,
        },
        LlmPresetSpec {
            id: "balanced".to_string(),
            label: "Balanced (7B · ~4.7 GB)".to_string(),
            model_name: "Qwen 2.5 7B Instruct (Q4_K_M)".to_string(),
            file_name: "Qwen2.5-7B-Instruct-Q4_K_M.gguf".to_string(),
            download_url: "https://huggingface.co/bartowski/Qwen2.5-7B-Instruct-GGUF/resolve/main/Qwen2.5-7B-Instruct-Q4_K_M.gguf".to_string(),
            license: "Apache-2.0".to_string(),
            approx_size_mb: 4680,
            min_ram_gb: 24,
            installed: false,
        },
        LlmPresetSpec {
            id: "high".to_string(),
            label: "High (14B · ~9.0 GB)".to_string(),
            model_name: "Qwen 2.5 14B Instruct (Q4_K_M)".to_string(),
            file_name: "Qwen2.5-14B-Instruct-Q4_K_M.gguf".to_string(),
            download_url: "https://huggingface.co/bartowski/Qwen2.5-14B-Instruct-GGUF/resolve/main/Qwen2.5-14B-Instruct-Q4_K_M.gguf".to_string(),
            license: "Apache-2.0".to_string(),
            approx_size_mb: 8990,
            min_ram_gb: 42,
            installed: false,
        },
    ]
}

/// Pure hardware-aware recommender budgeting headroom for the OS, Godot 3D/VR, and open tools.
pub fn recommend_llm_preset_for_specs(ram_gb: u32, cores: usize) -> &'static str {
    if ram_gb >= 42 && cores >= 8 {
        "high"
    } else if ram_gb >= 24 && cores >= 6 {
        "balanced"
    } else if ram_gb >= 12 && cores >= 4 {
        "light"
    } else {
        "tiny"
    }
}

pub fn recommend_hardware_llm_preset() -> (String, String) {
    let bytes = crate::onnx_runtime::detect_total_ram_bytes();
    let ram_gb = (bytes as f64 / (1024.0 * 1024.0 * 1024.0)).round() as u32;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let preset = recommend_llm_preset_for_specs(ram_gb, cores);
    let summary = format!(
        "{ram_gb} GB RAM · {cores} cores → {} preset (headroom for Loci 3D & tools)",
        match preset {
            "high" => "High (14B)",
            "balanced" => "Balanced (7B)",
            "light" => "Light (3B)",
            _ => "Tiny (1.5B)",
        }
    );
    (preset.to_string(), summary)
}

fn plugin_root(archive_root: &Path) -> PathBuf {
    archive_root.join("plugins").join(LLM_PLUGIN_ID)
}

fn plugin_bin_dir(archive_root: &Path) -> PathBuf {
    plugin_root(archive_root).join("bin")
}

fn plugin_models_dir(archive_root: &Path) -> PathBuf {
    plugin_root(archive_root).join("models")
}

pub fn find_llama_server_binary(archive_root: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["llama-server.exe"]
    } else {
        &["llama-server"]
    };
    let bin_dir = plugin_bin_dir(archive_root);
    for n in names {
        let p = bin_dir.join(n);
        if p.is_file() {
            return Some(p);
        }
    }
    #[cfg(unix)]
    {
        for abs in ["/opt/homebrew/bin/llama-server", "/usr/local/bin/llama-server"] {
            let p = PathBuf::from(abs);
            if p.is_file() {
                return Some(p);
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            let local_bin = PathBuf::from(home).join(".local").join("bin").join("llama-server");
            if local_bin.is_file() {
                return Some(local_bin);
            }
        }
    }
    None
}

pub fn list_installed_ggufs(archive_root: &Path) -> Vec<String> {
    let dir = plugin_models_dir(archive_root);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let name = p.file_name()?.to_str()?;
            if name.starts_with("._") || !name.to_ascii_lowercase().ends_with(".gguf") {
                return None;
            }
            Some(name.to_string())
        })
        .collect();
    out.sort();
    out
}

fn resolve_preset_catalog(archive_root: &Path) -> Vec<LlmPresetSpec> {
    let installed: HashSet<String> = list_installed_ggufs(archive_root)
        .into_iter()
        .map(|n| n.to_ascii_lowercase())
        .collect();
    raw_preset_catalog()
        .into_iter()
        .map(|mut p| {
            p.installed = installed.contains(&p.file_name.to_ascii_lowercase());
            p
        })
        .collect()
}

fn resolve_selected_gguf_path(archive_root: &Path, selected_preset: &str) -> Option<PathBuf> {
    let models_dir = plugin_models_dir(archive_root);
    let installed = list_installed_ggufs(archive_root);
    if installed.is_empty() {
        return None;
    }
    let sel = selected_preset.trim();
    if !sel.is_empty() && !sel.eq_ignore_ascii_case("auto") {
        // Direct filename match
        if let Some(exact) = installed.iter().find(|n| n.eq_ignore_ascii_case(sel)) {
            return Some(models_dir.join(exact));
        }
        // Preset ID match
        if let Some(spec) = raw_preset_catalog()
            .into_iter()
            .find(|p| p.id.eq_ignore_ascii_case(sel))
        {
            if let Some(found) = installed
                .iter()
                .find(|n| n.eq_ignore_ascii_case(&spec.file_name))
            {
                return Some(models_dir.join(found));
            }
        }
    }
    // Auto: prefer the recommended preset if installed, otherwise highest-tier installed preset,
    // otherwise the first installed `.gguf`.
    let rec = recommend_hardware_llm_preset().0;
    let catalog = raw_preset_catalog();
    if let Some(rec_spec) = catalog.iter().find(|p| p.id == rec) {
        if let Some(found) = installed
            .iter()
            .find(|n| n.eq_ignore_ascii_case(&rec_spec.file_name))
        {
            return Some(models_dir.join(found));
        }
    }
    for spec in catalog.iter().rev() {
        if let Some(found) = installed
            .iter()
            .find(|n| n.eq_ignore_ascii_case(&spec.file_name))
        {
            return Some(models_dir.join(found));
        }
    }
    Some(models_dir.join(&installed[0]))
}

pub fn has_managed_llm_ready(archive_root: &Path, selected_preset: &str) -> bool {
    find_llama_server_binary(archive_root).is_some()
        && resolve_selected_gguf_path(archive_root, selected_preset).is_some()
}

// ---------------------------------------------------------------------------
// 2. Config, Status & Live Download Progress
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmBridgeConfig {
    #[serde(default)]
    pub enabled: bool,
    /// `"auto" | "managed" | "paired_p2p" | "external"`.
    #[serde(default = "default_provider_mode")]
    pub provider_mode: String,
    /// `"auto" | "tiny" | "light" | "balanced" | "high"` or installed `.gguf` filename.
    #[serde(default = "default_model")]
    pub selected_preset: String,
    /// Automatically stop managed `llama-server` and free RAM after this many idle seconds.
    #[serde(default = "default_idle_unload_secs")]
    pub idle_unload_secs: u64,
    /// Allow already-paired devices (laptop, handheld, phone) to borrow this machine's local assistant over encrypted iroh P2P.
    #[serde(default = "default_true")]
    pub allow_paired_compute_borrow: bool,
    #[serde(default = "default_endpoint")]
    pub endpoint_url: String,
    #[serde(default = "default_model")]
    pub model: String,
}

fn default_true() -> bool {
    true
}

fn default_provider_mode() -> String {
    "auto".to_string()
}

fn default_idle_unload_secs() -> u64 {
    300
}

fn default_endpoint() -> String {
    "http://127.0.0.1:11434/v1/chat/completions".to_string()
}

fn default_model() -> String {
    "auto".to_string()
}

impl Default for LlmBridgeConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider_mode: default_provider_mode(),
            selected_preset: default_model(),
            idle_unload_secs: default_idle_unload_secs(),
            allow_paired_compute_borrow: true,
            endpoint_url: default_endpoint(),
            model: default_model(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmDownloadProgress {
    pub active: bool,
    pub stage: String,
    pub percent: u8,
    pub downloaded_mb: f32,
    pub total_mb: Option<f32>,
    pub speed_mbps: f32,
    pub error: Option<String>,
}

static LLM_DOWNLOAD_ACTIVE: AtomicBool = AtomicBool::new(false);

fn llm_progress_store() -> &'static Mutex<LlmDownloadProgress> {
    static STORE: OnceLock<Mutex<LlmDownloadProgress>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(LlmDownloadProgress::default()))
}

fn update_llm_progress(f: impl FnOnce(&mut LlmDownloadProgress)) {
    if let Ok(mut g) = llm_progress_store().lock() {
        f(&mut g);
    }
}

pub fn current_llm_download_progress() -> LlmDownloadProgress {
    llm_progress_store()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

struct LlmDownloadGuard;
impl Drop for LlmDownloadGuard {
    fn drop(&mut self) {
        LLM_DOWNLOAD_ACTIVE.store(false, Ordering::SeqCst);
        update_llm_progress(|p| {
            if p.active {
                p.active = false;
                p.speed_mbps = 0.0;
                if p.error.is_none() {
                    p.error = Some("Local assistant download was interrupted — retry to resume.".to_string());
                }
            }
        });
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmBridgeStatus {
    pub config: LlmBridgeConfig,
    pub reachable: bool,
    pub detected_models: Vec<String>,
    pub active_model: Option<String>,
    pub message: String,
    #[serde(default)]
    pub active_provider: String,
    #[serde(default)]
    pub sidecar_installed: bool,
    #[serde(default)]
    pub sidecar_running: bool,
    #[serde(default)]
    pub installed_ggufs: Vec<String>,
    #[serde(default)]
    pub recommended_preset: String,
    #[serde(default)]
    pub hardware_summary: String,
    #[serde(default)]
    pub presets: Vec<LlmPresetSpec>,
    #[serde(default)]
    pub paired_compute_hosts: Vec<String>,
    #[serde(default)]
    pub download_progress: LlmDownloadProgress,
}

fn config_path(user_state_dir: &Path) -> PathBuf {
    user_state_dir.join("llm-bridge-config.json")
}

pub fn load_llm_config(user_state_dir: &Path) -> LlmBridgeConfig {
    let p = config_path(user_state_dir);
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<LlmBridgeConfig>(&s).ok())
        .unwrap_or_default()
}

pub fn save_llm_config(user_state_dir: &Path, cfg: &LlmBridgeConfig) -> Result<(), String> {
    fs::create_dir_all(user_state_dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(config_path(user_state_dir), json).map_err(|e| e.to_string())
}

fn base_origin(endpoint_url: &str) -> String {
    let trimmed = endpoint_url.trim().trim_end_matches('/');
    if let Some(pos) = trimmed.find("/v1/") {
        trimmed[..pos].to_string()
    } else if let Some(pos) = trimmed.find("/api/") {
        trimmed[..pos].to_string()
    } else {
        trimmed.to_string()
    }
}

// ---------------------------------------------------------------------------
// 3. Managed `llama-server` Process Handle & Idle RAM Reaper
// ---------------------------------------------------------------------------

struct ManagedLlmProcess {
    child: Option<Child>,
    loaded_gguf: Option<PathBuf>,
    last_used: Instant,
}

impl Drop for ManagedLlmProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[derive(Debug, Clone)]
pub enum ResolvedLlmBackend {
    Http { endpoint_url: String, model: String },
    PairedP2p { model: String },
}

impl ResolvedLlmBackend {
    pub fn model_label(&self) -> &str {
        match self {
            ResolvedLlmBackend::Http { model, .. } => model,
            ResolvedLlmBackend::PairedP2p { model } => model,
        }
    }
}

#[derive(Clone)]
pub struct LlmSidecarHandle {
    inner: Arc<Mutex<ManagedLlmProcess>>,
    user_state_root: Arc<RwLock<PathBuf>>,
    iroh_p2p: Arc<RwLock<Option<crate::p2p_iroh::IrohP2pHandle>>>,
}

impl LlmSidecarHandle {
    pub fn start(
        user_state_root: Arc<RwLock<PathBuf>>,
        quitting: Arc<AtomicBool>,
    ) -> Self {
        let handle = Self {
            inner: Arc::new(Mutex::new(ManagedLlmProcess {
                child: None,
                loaded_gguf: None,
                last_used: Instant::now(),
            })),
            user_state_root,
            iroh_p2p: Arc::new(RwLock::new(None)),
        };

        let reaper = handle.clone();
        let _ = std::thread::Builder::new()
            .name("anamnesis-llm-reaper".to_string())
            .spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                if quitting.load(Ordering::SeqCst) {
                    reaper.stop_now();
                    break;
                }
                let idle_limit_secs = reaper
                    .user_state_root
                    .read()
                    .ok()
                    .map(|u| load_llm_config(&u).idle_unload_secs)
                    .unwrap_or(300)
                    .max(60);
                if let Ok(mut guard) = reaper.inner.lock() {
                    let exited = guard
                        .child
                        .as_mut()
                        .and_then(|c| c.try_wait().ok())
                        .flatten()
                        .is_some();
                    if exited {
                        guard.child = None;
                        guard.loaded_gguf = None;
                    } else if guard.child.is_some()
                        && guard.last_used.elapsed().as_secs() >= idle_limit_secs
                    {
                        if let Some(mut child) = guard.child.take() {
                            let _ = child.kill();
                            let _ = child.wait();
                        }
                        guard.loaded_gguf = None;
                    }
                }
            });

        handle
    }

    pub fn stop_now(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            if let Some(mut child) = guard.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            guard.loaded_gguf = None;
        }
    }

    pub fn is_running(&self) -> (bool, Option<String>) {
        let Ok(mut guard) = self.inner.lock() else {
            return (false, None);
        };
        if let Some(ref mut child) = guard.child {
            match child.try_wait() {
                Ok(Some(_)) => {
                    guard.child = None;
                    guard.loaded_gguf = None;
                    return (false, None);
                }
                Ok(None) => {
                    let name = guard
                        .loaded_gguf
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .map(String::from);
                    return (true, name);
                }
                Err(_) => {
                    guard.child = None;
                    guard.loaded_gguf = None;
                    return (false, None);
                }
            }
        }
        (false, None)
    }

    fn touch(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.last_used = Instant::now();
        }
    }

    pub fn attach_iroh_p2p(&self, iroh: crate::p2p_iroh::IrohP2pHandle) {
        if let Ok(mut guard) = self.iroh_p2p.write() {
            *guard = Some(iroh);
        }
    }

    pub fn iroh_handle(&self) -> Option<crate::p2p_iroh::IrohP2pHandle> {
        self.iroh_p2p.read().ok().and_then(|g| g.clone())
    }

    /// Resolve a **local-only** backend (`managed` or `external` HTTP endpoint).
    /// Explicitly rejects `paired_p2p` so compute-borrow hosts can never forward recursively.
    pub(crate) async fn resolve_local_only_endpoint(
        &self,
        archive_root: &Path,
        cfg: &LlmBridgeConfig,
    ) -> Result<(String, String), String> {
        if cfg.provider_mode.eq_ignore_ascii_case("paired_p2p") {
            return Err("Single-hop rule: paired_p2p mode cannot serve incoming compute requests.".to_string());
        }
        self.ensure_awake_endpoint_local(archive_root, cfg).await
    }

    /// Resolve the active LLM backend (`managed` -> `paired_p2p` -> `external` in `"auto"` mode).
    pub async fn resolve_awake_backend(
        &self,
        archive_root: &Path,
        cfg: &LlmBridgeConfig,
    ) -> Result<ResolvedLlmBackend, String> {
        if !cfg.enabled {
            return Err("Local LLM assistant is disabled.".to_string());
        }
        let mode = cfg.provider_mode.trim().to_ascii_lowercase();
        if mode == "paired_p2p" {
            let iroh = self
                .iroh_handle()
                .ok_or_else(|| "Level 1 iroh P2P is unavailable on this client.".to_string())?;
            let hosts = iroh.probe_paired_compute_hosts_async().await;
            let first = hosts
                .first()
                .ok_or_else(|| "No paired compute host is currently online.".to_string())?;
            return Ok(ResolvedLlmBackend::PairedP2p {
                model: format!("{} ({})", first.peer_name, first.model),
            });
        }
        if mode == "managed" || mode == "external" {
            let (endpoint_url, model) = self.ensure_awake_endpoint_local(archive_root, cfg).await?;
            return Ok(ResolvedLlmBackend::Http { endpoint_url, model });
        }
        // "auto": 1. local managed GGUF -> 2. paired iroh compute host -> 3. external HTTP endpoint.
        if has_managed_llm_ready(archive_root, &cfg.selected_preset) {
            let (endpoint_url, model) = self.ensure_awake_endpoint_local(archive_root, cfg).await?;
            return Ok(ResolvedLlmBackend::Http { endpoint_url, model });
        }
        if let Some(iroh) = self.iroh_handle() {
            let hosts = iroh.probe_paired_compute_hosts_async().await;
            if let Some(first) = hosts.first() {
                return Ok(ResolvedLlmBackend::PairedP2p {
                    model: format!("{} ({})", first.peer_name, first.model),
                });
            }
        }
        let (endpoint_url, model) = self.ensure_awake_endpoint_local(archive_root, cfg).await?;
        Ok(ResolvedLlmBackend::Http { endpoint_url, model })
    }

    /// Resolve `(chat_completions_url, model_name)`, waking the loopback managed `llama-server`
    /// lazily if needed (local only).
    async fn ensure_awake_endpoint_local(
        &self,
        archive_root: &Path,
        cfg: &LlmBridgeConfig,
    ) -> Result<(String, String), String> {
        if !cfg.enabled {
            return Err("Local LLM assistant is disabled.".to_string());
        }

        let want_managed = cfg.provider_mode.eq_ignore_ascii_case("managed")
            || (!cfg.provider_mode.eq_ignore_ascii_case("external")
                && has_managed_llm_ready(archive_root, &cfg.selected_preset));

        if want_managed {
            let server_bin = find_llama_server_binary(archive_root).ok_or_else(|| {
                "Managed llama-server binary is not installed yet — click Install in the LLM drawer.".to_string()
            })?;
            let gguf_path = resolve_selected_gguf_path(archive_root, &cfg.selected_preset)
                .ok_or_else(|| {
                    "No local .gguf model is installed yet — choose a preset and click Install.".to_string()
                })?;
            let model_label = gguf_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("local-gguf")
                .to_string();

            let already_loaded = {
                if let Ok(mut guard) = self.inner.lock() {
                    let same_model = guard.loaded_gguf.as_deref() == Some(gguf_path.as_path());
                    let alive = guard
                        .child
                        .as_mut()
                        .and_then(|c| c.try_wait().ok())
                        .map(|s| s.is_none())
                        .unwrap_or(false);
                    if alive && same_model {
                        guard.last_used = Instant::now();
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };

            if already_loaded && is_managed_health_ok().await {
                return Ok((MANAGED_LLM_ENDPOINT.to_string(), model_label));
            }

            // Spawn a fresh loopback `llama-server`.
            self.stop_now();
            let bin_dir = plugin_bin_dir(archive_root);
            let threads = std::thread::available_parallelism()
                .map(|n| (n.get() / 2).clamp(2, 8))
                .unwrap_or(4);

            let mut cmd = Command::new(&server_bin);
            cmd.args([
                "--host",
                "127.0.0.1",
                "--port",
                &MANAGED_LLM_PORT.to_string(),
                "-m",
            ])
            .arg(&gguf_path)
            .args(["-c", "4096", "-ngl", "99", "--threads", &threads.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
            apply_bin_library_env(&mut cmd, &bin_dir);

            let child = cmd
                .spawn()
                .map_err(|e| format!("Could not start local llama-server: {e}"))?;

            if let Ok(mut guard) = self.inner.lock() {
                guard.child = Some(child);
                guard.loaded_gguf = Some(gguf_path.clone());
                guard.last_used = Instant::now();
            }

            // Poll `/health` every 200 ms up to 25 s, failing fast if the child exits.
            let deadline = Instant::now() + Duration::from_secs(25);
            while Instant::now() < deadline {
                let (alive, _) = self.is_running();
                if !alive {
                    return Err(
                        "Local llama-server exited during startup — try a smaller preset (e.g. Tiny 1.5B) or check available RAM."
                            .to_string(),
                    );
                }
                if is_managed_health_ok().await {
                    self.touch();
                    return Ok((MANAGED_LLM_ENDPOINT.to_string(), model_label));
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            self.stop_now();
            return Err("Timed out waiting for local llama-server to load the model.".to_string());
        }

        // External OpenAI-compatible escape hatch (Ollama / LM Studio / Homelab).
        let (reachable, models) = probe_external_endpoint(&cfg.endpoint_url).await;
        if !reachable {
            return Err("External local LLM server is not reachable.".to_string());
        }
        let model = if cfg.model.trim().is_empty() || cfg.model.eq_ignore_ascii_case("auto") {
            models
                .first()
                .cloned()
                .ok_or_else(|| "No model detected on the external LLM server.".to_string())?
        } else {
            cfg.model.trim().to_string()
        };
        Ok((cfg.endpoint_url.clone(), model))
    }
}

fn apply_bin_library_env(cmd: &mut Command, bin_dir: &Path) {
    let dir_s = bin_dir.to_string_lossy().to_string();
    #[cfg(target_os = "macos")]
    {
        let prev = std::env::var("DYLD_LIBRARY_PATH").unwrap_or_default();
        let next = if prev.is_empty() {
            dir_s.clone()
        } else {
            format!("{dir_s}:{prev}")
        };
        cmd.env("DYLD_LIBRARY_PATH", next);
    }
    #[cfg(target_os = "linux")]
    {
        let prev = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
        let next = if prev.is_empty() {
            dir_s.clone()
        } else {
            format!("{dir_s}:{prev}")
        };
        cmd.env("LD_LIBRARY_PATH", next);
    }
    let sep = if cfg!(windows) { ";" } else { ":" };
    let prev_path = std::env::var("PATH").unwrap_or_default();
    let next_path = if prev_path.is_empty() {
        dir_s
    } else {
        format!("{dir_s}{sep}{prev_path}")
    };
    cmd.env("PATH", next_path);
}

async fn is_managed_health_ok() -> bool {
    crate::ensure_rustls_crypto_provider();
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(750))
        .build()
    else {
        return false;
    };
    client
        .get(format!("{MANAGED_LLM_ORIGIN}/health"))
        .send()
        .await
        .map(|r| r.status().is_success())
        .unwrap_or(false)
}

async fn probe_external_endpoint(endpoint_url: &str) -> (bool, Vec<String>) {
    let origin = base_origin(endpoint_url);
    crate::ensure_rustls_crypto_provider();
    let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_millis(1200))
        .build()
    else {
        return (false, Vec::new());
    };

    let mut models: Vec<String> = Vec::new();
    let mut reachable = false;

    if let Ok(resp) = client.get(format!("{origin}/v1/models")).send().await {
        if resp.status().is_success() {
            reachable = true;
            if let Ok(bytes) = resp.bytes().await {
                if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                    if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
                        for item in arr {
                            if let Some(id) = item.get("id").and_then(|v| v.as_str()) {
                                models.push(id.to_string());
                            }
                        }
                    }
                }
            }
        }
    }

    if models.is_empty() {
        if let Ok(resp) = client.get(format!("{origin}/api/tags")).send().await {
            if resp.status().is_success() {
                reachable = true;
                if let Ok(bytes) = resp.bytes().await {
                    if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&bytes) {
                        if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
                            for item in arr {
                                if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
                                    models.push(name.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    (reachable, models)
}

/// Non-waking status probe (never spawns a sleeping managed sidecar just to render UI).
pub async fn probe_local_llm(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
) -> LlmBridgeStatus {
    let sidecar_installed = find_llama_server_binary(archive_root).is_some();
    let (sidecar_running, running_gguf) = sidecar.is_running();
    let installed_ggufs = list_installed_ggufs(archive_root);
    let (recommended_preset, hardware_summary) = recommend_hardware_llm_preset();
    let presets = resolve_preset_catalog(archive_root);
    let download_progress = current_llm_download_progress();
    let resolved_gguf = resolve_selected_gguf_path(archive_root, &cfg.selected_preset)
        .and_then(|p| p.file_name().and_then(|s| s.to_str()).map(String::from));

    let paired_hosts = if let Some(iroh) = sidecar.iroh_handle() {
        iroh.probe_paired_compute_hosts_async()
            .await
            .into_iter()
            .map(|h| format!("{} ({})", h.peer_name, h.model))
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };

    let prefer_paired = cfg.provider_mode.eq_ignore_ascii_case("paired_p2p");
    let prefer_managed = cfg.provider_mode.eq_ignore_ascii_case("managed")
        || (!cfg.provider_mode.eq_ignore_ascii_case("external")
            && !prefer_paired
            && sidecar_installed
            && resolved_gguf.is_some());

    if prefer_managed && sidecar_installed && resolved_gguf.is_some() {
        let model_name = running_gguf.or(resolved_gguf);
        let idle_mins = (cfg.idle_unload_secs / 60).max(1);
        let message = if !cfg.enabled {
            format!(
                "Managed local assistant installed ({}) — toggle Enable to use.",
                model_name.as_deref().unwrap_or("ready")
            )
        } else if sidecar_running {
            format!(
                "Local assistant awake on loopback (:47293) · auto-sleeps after {idle_mins}m idle."
            )
        } else {
            "Local assistant ready (sleeping at 0 MB RAM — wakes automatically on demand)."
                .to_string()
        };
        return LlmBridgeStatus {
            config: cfg.clone(),
            reachable: true,
            detected_models: installed_ggufs.clone(),
            active_model: model_name,
            message,
            active_provider: "managed".to_string(),
            sidecar_installed,
            sidecar_running,
            installed_ggufs,
            recommended_preset,
            hardware_summary,
            presets,
            paired_compute_hosts: paired_hosts,
            download_progress,
        };
    }

    if (prefer_paired || !cfg.provider_mode.eq_ignore_ascii_case("external")) && !paired_hosts.is_empty() {
        let first = paired_hosts[0].clone();
        return LlmBridgeStatus {
            config: cfg.clone(),
            reachable: true,
            detected_models: paired_hosts.clone(),
            active_model: Some(first.clone()),
            message: format!("Borrowing assistant from paired device over encrypted P2P: {first}."),
            active_provider: "paired_p2p".to_string(),
            sidecar_installed,
            sidecar_running,
            installed_ggufs,
            recommended_preset,
            hardware_summary,
            presets,
            paired_compute_hosts: paired_hosts,
            download_progress,
        };
    }

    if prefer_paired {
        return LlmBridgeStatus {
            config: cfg.clone(),
            reachable: false,
            detected_models: Vec::new(),
            active_model: None,
            message: "No paired device offering compute borrow is currently online.".to_string(),
            active_provider: "none".to_string(),
            sidecar_installed,
            sidecar_running,
            installed_ggufs,
            recommended_preset,
            hardware_summary,
            presets,
            paired_compute_hosts: paired_hosts,
            download_progress,
        };
    }

    // External Ollama / LM Studio / Homelab probe.
    let (ext_reachable, ext_models) = probe_external_endpoint(&cfg.endpoint_url).await;
    let active_model = if cfg.model.trim().is_empty() || cfg.model.eq_ignore_ascii_case("auto") {
        ext_models.first().cloned()
    } else {
        Some(cfg.model.trim().to_string())
    };
    let active_provider = if ext_reachable {
        "external".to_string()
    } else {
        "none".to_string()
    };
    let message = if ext_reachable && cfg.enabled {
        format!(
            "Connected to external local model {}.",
            active_model.as_deref().unwrap_or("auto")
        )
    } else if ext_reachable {
        format!(
            "External local LLM detected ({}) — toggle Enable to use.",
            active_model.as_deref().unwrap_or("ready")
        )
    } else if cfg.provider_mode.eq_ignore_ascii_case("external") {
        "External local LLM endpoint is not reachable (check Ollama / LM Studio URL).".to_string()
    } else {
        "Zero-LLM mode active — install a preset below for optional local bridging, or connect Ollama / LM Studio."
            .to_string()
    };

    LlmBridgeStatus {
        config: cfg.clone(),
        reachable: ext_reachable,
        detected_models: ext_models,
        active_model,
        message,
        active_provider,
        sidecar_installed,
        sidecar_running,
        installed_ggufs,
        recommended_preset,
        hardware_summary,
        presets,
        paired_compute_hosts: paired_hosts,
        download_progress,
    }
}

// ---------------------------------------------------------------------------
// 4. Verified `llama.cpp` Binary Selector, Extractor & Resumable `.gguf` Installer
// ---------------------------------------------------------------------------

/// Choose the most portable CPU/Metal prebuilt `llama-server` release archive for `(os, arch)`.
pub fn select_llama_cpp_release_asset_name<'a>(
    asset_names: &[&'a str],
    os: &str,
    arch: &str,
) -> Option<&'a str> {
    let os_l = os.trim().to_ascii_lowercase();
    let arch_l = arch.trim().to_ascii_lowercase();

    let mut ranked: Vec<(i32, &'a str)> = Vec::new();
    for &name in asset_names {
        let low = name.to_ascii_lowercase();
        if !(low.ends_with(".tar.gz") || low.ends_with(".tgz") || low.ends_with(".zip")) {
            continue;
        }
        if !(low.contains("bin-") || low.starts_with("llama-")) {
            continue;
        }
        if [
            "cudart",
            "xcframework",
            "opencl",
            "sycl",
            "hip",
            "rocm",
            "cuda",
            "vulkan",
            "kompute",
        ]
        .iter()
        .any(|bad| low.contains(bad))
        {
            continue;
        }

        let target_score = match (os_l.as_str(), arch_l.as_str()) {
            ("macos", "aarch64") if low.contains("macos-arm64") => 115,
            ("macos", "aarch64")
                if (low.contains("macos") || low.contains("darwin") || low.contains("osx"))
                    && (low.contains("arm64") || low.contains("aarch64")) =>
            {
                105
            }
            ("macos", "x86_64") if low.contains("macos-x64") => 115,
            ("macos", "x86_64")
                if (low.contains("macos") || low.contains("darwin") || low.contains("osx"))
                    && (low.contains("x64") || low.contains("x86_64")) =>
            {
                105
            }
            ("linux", "x86_64")
                if low.contains("ubuntu-x64") || low.contains("linux-x64") =>
            {
                100
            }
            ("linux", "aarch64")
                if low.contains("ubuntu-arm64") || low.contains("linux-arm64") =>
            {
                100
            }
            ("windows", "x86_64") if low.contains("win-cpu-x64") => 110,
            ("windows", "x86_64") if low.contains("win-x64") => 90,
            ("windows", "aarch64") if low.contains("win-cpu-arm64") => 110,
            ("windows", "aarch64") if low.contains("win-arm64") => 95,
            ("windows", "aarch64") if low.contains("win-cpu-x64") => 70,
            _ => continue,
        };

        let ext_bonus = if os_l == "windows" {
            if low.ends_with(".zip") { 10 } else { 0 }
        } else if low.ends_with(".tar.gz") || low.ends_with(".tgz") {
            10
        } else {
            0
        };
        ranked.push((target_score + ext_bonus, name));
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    ranked.first().map(|(_, n)| *n)
}

fn is_llama_bundle_file(file_name_low: &str) -> bool {
    file_name_low == "llama-server"
        || file_name_low == "llama-server.exe"
        || file_name_low.ends_with(".dylib")
        || file_name_low.ends_with(".so")
        || file_name_low.contains(".so.")
        || file_name_low.ends_with(".dll")
        || file_name_low.ends_with(".metal")
}

/// Extract `llama-server`, shared libraries, and `.metal` shaders flat into `dest_bin_dir`.
/// Tar symlinks are materialized as file copies so versioned sonames work even on exFAT.
pub fn extract_llama_server_tar_gz(tar_gz_bytes: &[u8], dest_bin_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_bin_dir).map_err(|e| e.to_string())?;
    let mut decoder = GzDecoder::new(tar_gz_bytes);
    let mut tar_bytes = Vec::new();
    decoder
        .read_to_end(&mut tar_bytes)
        .map_err(|e| format!("Failed decompressing llama.cpp tarball: {e}"))?;

    let mut symlinks: Vec<(String, String)> = Vec::new();
    let mut offset = 0usize;
    while offset + 512 <= tar_bytes.len() {
        let header = &tar_bytes[offset..offset + 512];
        offset += 512;
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let str_field = |start: usize, end: usize| {
            let slice = &header[start..end];
            let nul = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
            String::from_utf8_lossy(&slice[..nul]).trim().to_string()
        };
        let raw_name = str_field(0, 100);
        let prefix = str_field(345, 500);
        let full_name = if prefix.is_empty() {
            raw_name
        } else {
            format!("{prefix}/{raw_name}")
        };
        let size_str = str_field(124, 136);
        let size = usize::from_str_radix(&size_str, 8).unwrap_or(0);
        let typeflag = header[156];
        let link_name = str_field(157, 257);
        let data_end = offset.saturating_add(size);

        let leaf = Path::new(&full_name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let leaf_low = leaf.to_ascii_lowercase();

        if is_llama_bundle_file(&leaf_low) {
            if typeflag == b'2' && !link_name.is_empty() {
                let target_leaf = Path::new(&link_name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                if !target_leaf.is_empty() && target_leaf != leaf {
                    symlinks.push((leaf, target_leaf));
                }
            } else if (typeflag == 0 || typeflag == b'0') && size > 0 && data_end <= tar_bytes.len()
            {
                let out = dest_bin_dir.join(&leaf);
                fs::write(&out, &tar_bytes[offset..data_end]).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                if leaf_low == "llama-server"
                    || leaf_low.ends_with(".dylib")
                    || leaf_low.contains(".so")
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&out, fs::Permissions::from_mode(0o755));
                }
            }
        }

        let padded = (size + 511) & !511;
        offset = offset.saturating_add(padded);
    }

    // Materialize symlink aliases iteratively (handles multi-hop chains like `.dylib -> .0.dylib -> .0.0.1.dylib`).
    for _ in 0..4 {
        let mut resolved_any = false;
        for (link_leaf, target_leaf) in &symlinks {
            let dst = dest_bin_dir.join(link_leaf);
            let src = dest_bin_dir.join(target_leaf);
            if !dst.is_file() && src.is_file() && fs::copy(&src, &dst).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&dst, fs::Permissions::from_mode(0o755));
                }
                resolved_any = true;
            }
        }
        if !resolved_any {
            break;
        }
    }

    let (primary, fallback) = if cfg!(windows) {
        ("llama-server.exe", "llama-server")
    } else {
        ("llama-server", "llama-server.exe")
    };
    let server_bin = [dest_bin_dir.join(primary), dest_bin_dir.join(fallback)]
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "Downloaded llama.cpp archive did not contain `llama-server`.".to_string())?;
    post_install_codesign_macos(dest_bin_dir);
    Ok(server_bin)
}

fn extract_llama_server_zip(zip_bytes: &[u8], dest_bin_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_bin_dir).map_err(|e| e.to_string())?;
    let min_pos = zip_bytes.len().saturating_sub(65_557);
    let eocd_off = (min_pos..=zip_bytes.len().saturating_sub(22))
        .rev()
        .find(|&i| zip_bytes[i..i + 4] == [0x50, 0x4B, 0x05, 0x06])
        .ok_or_else(|| "Invalid ZIP archive for llama.cpp.".to_string())?;
    let u16_le = |o: usize| u16::from_le_bytes([zip_bytes[o], zip_bytes[o + 1]]);
    let u32_le = |o: usize| {
        u32::from_le_bytes([
            zip_bytes[o],
            zip_bytes[o + 1],
            zip_bytes[o + 2],
            zip_bytes[o + 3],
        ])
    };
    let count = u16_le(eocd_off + 10) as usize;
    let mut cur = u32_le(eocd_off + 16) as usize;

    for _ in 0..count {
        if cur + 46 > zip_bytes.len() || zip_bytes[cur..cur + 4] != [0x50, 0x4B, 0x01, 0x02] {
            break;
        }
        let method = u16_le(cur + 10);
        let comp_size = u32_le(cur + 20) as usize;
        let name_len = u16_le(cur + 28) as usize;
        let extra_len = u16_le(cur + 30) as usize;
        let comment_len = u16_le(cur + 32) as usize;
        let lfh_off = u32_le(cur + 42) as usize;
        let name = String::from_utf8_lossy(&zip_bytes[cur + 46..cur + 46 + name_len]).to_string();
        let leaf = Path::new(&name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let leaf_low = leaf.to_ascii_lowercase();

        if is_llama_bundle_file(&leaf_low) && lfh_off + 30 <= zip_bytes.len() {
            let ln = u16_le(lfh_off + 26) as usize;
            let le = u16_le(lfh_off + 28) as usize;
            let start = lfh_off + 30 + ln + le;
            let end = start.saturating_add(comp_size);
            if end <= zip_bytes.len() {
                let raw = &zip_bytes[start..end];
                let data = match method {
                    0 => Ok(raw.to_vec()),
                    8 => {
                        let mut dec = DeflateDecoder::new(raw);
                        let mut buf = Vec::new();
                        dec.read_to_end(&mut buf).map(|_| buf)
                    }
                    _ => Err(std::io::Error::other("unsupported ZIP method")),
                };
                if let Ok(bytes) = data {
                    let out = dest_bin_dir.join(&leaf);
                    fs::write(&out, bytes).map_err(|e| e.to_string())?;
                    #[cfg(unix)]
                    if leaf_low == "llama-server"
                        || leaf_low.ends_with(".dylib")
                        || leaf_low.contains(".so")
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&out, fs::Permissions::from_mode(0o755));
                    }
                }
            }
        }
        cur = cur + 46 + name_len + extra_len + comment_len;
    }

    let (primary, fallback) = if cfg!(windows) {
        ("llama-server.exe", "llama-server")
    } else {
        ("llama-server", "llama-server.exe")
    };
    let server_bin = [dest_bin_dir.join(primary), dest_bin_dir.join(fallback)]
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "Downloaded llama.cpp ZIP did not contain `llama-server`.".to_string())?;
    post_install_codesign_macos(dest_bin_dir);
    Ok(server_bin)
}

#[cfg(target_os = "macos")]
fn post_install_codesign_macos(bin_dir: &Path) {
    let _ = Command::new("/usr/bin/xattr")
        .args(["-cr"])
        .arg(bin_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Ok(entries) = fs::read_dir(bin_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name == "llama-server" || name.ends_with(".dylib") {
                let _ = Command::new("/usr/bin/codesign")
                    .args(["--force", "--sign", "-"])
                    .arg(&p)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn post_install_codesign_macos(_bin_dir: &Path) {}

/// Scan either a GitHub releases array (newest first) or a single release object
/// and pick the first non-draft release containing a prebuilt binary for `(os, arch)`.
/// Avoids failing when `ggml-org/llama.cpp` tags a new commit before macOS CI finishes uploading.
pub fn select_llama_cpp_asset_across_releases(
    releases_json: &serde_json::Value,
    os: &str,
    arch: &str,
) -> Option<(String, String, Option<String>)> {
    let list: Vec<&serde_json::Value> = if let Some(arr) = releases_json.as_array() {
        arr.iter().collect()
    } else if releases_json.is_object() {
        vec![releases_json]
    } else {
        return None;
    };

    for rel in list {
        if rel.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) else {
            continue;
        };
        let names: Vec<&str> = assets
            .iter()
            .filter_map(|a| a.get("name").and_then(|v| v.as_str()))
            .collect();
        let Some(chosen_name) = select_llama_cpp_release_asset_name(&names, os, arch) else {
            continue;
        };
        let Some(chosen) = assets
            .iter()
            .find(|a| a.get("name").and_then(|v| v.as_str()) == Some(chosen_name))
        else {
            continue;
        };
        let Some(dl_url) = chosen
            .get("browser_download_url")
            .and_then(|v| v.as_str())
            .filter(|s| s.starts_with("https://"))
        else {
            continue;
        };
        let expected_sha = chosen
            .get("digest")
            .and_then(|v| v.as_str())
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(|s| s.trim().to_ascii_lowercase());
        return Some((chosen_name.to_string(), dl_url.to_string(), expected_sha));
    }
    None
}

async fn fetch_and_install_llama_server(
    client: &reqwest::Client,
    archive_root: &Path,
) -> Result<PathBuf, String> {
    if let Some(existing) = find_llama_server_binary(archive_root) {
        return Ok(existing);
    }

    update_llm_progress(|p| {
        p.active = true;
        p.stage = "Locating official llama-server release…".to_string();
        p.percent = 3;
        p.error = None;
    });

    let mut chosen_opt: Option<(String, String, Option<String>)> = None;
    let mut last_lookup_err = String::new();
    for url in [
        "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=12",
        "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest",
    ] {
        match client.get(url).send().await {
            Ok(resp) if resp.status().is_success() => {
                if let Ok(rel_bytes) = resp.bytes().await {
                    match serde_json::from_slice::<serde_json::Value>(&rel_bytes) {
                        Ok(val) => {
                            if let Some(hit) = select_llama_cpp_asset_across_releases(
                                &val,
                                std::env::consts::OS,
                                std::env::consts::ARCH,
                            ) {
                                chosen_opt = Some(hit);
                                break;
                            }
                        }
                        Err(e) => last_lookup_err = format!("Invalid llama.cpp release JSON: {e}"),
                    }
                }
            }
            Ok(resp) => {
                last_lookup_err = format!("llama.cpp release lookup returned HTTP {}.", resp.status());
            }
            Err(e) => {
                last_lookup_err = format!("Could not reach llama.cpp releases: {e}");
            }
        }
    }
    let (chosen_name, dl_url, expected_sha) = chosen_opt.ok_or_else(|| {
        if last_lookup_err.is_empty() {
            format!(
                "No portable llama-server binary found in recent releases for {}/{}.",
                std::env::consts::OS,
                std::env::consts::ARCH
            )
        } else {
            last_lookup_err
        }
    })?;

    let mut resp = client
        .get(&dl_url)
        .send()
        .await
        .map_err(|e| format!("Could not download llama-server: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("llama-server download failed (HTTP {}).", resp.status()));
    }
    let total = resp.content_length();
    let mut bytes = Vec::new();
    let started = Instant::now();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Interrupted downloading llama-server: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_SERVER_ARCHIVE_BYTES {
            return Err("llama-server archive exceeded 240 MB safety limit.".to_string());
        }
        bytes.extend_from_slice(&chunk);
        let speed = (bytes.len() as f32 / (1024.0 * 1024.0)) / started.elapsed().as_secs_f32().max(0.05);
        let pct = match total {
            Some(t) if t > 0 => 5 + ((bytes.len() as f64 / t as f64) * 15.0) as u8,
            _ => 8,
        };
        update_llm_progress(|p| {
            p.active = true;
            p.stage = format!("Downloading llama-server ({chosen_name})…");
            p.percent = pct.min(20);
            p.downloaded_mb = bytes.len() as f32 / (1024.0 * 1024.0);
            p.total_mb = total.map(|t| t as f32 / (1024.0 * 1024.0));
            p.speed_mbps = speed;
        });
    }

    if let Some(ref exp) = expected_sha {
        let actual = sha256_hex(&bytes);
        if actual != *exp {
            return Err(format!(
                "llama-server SHA-256 verification failed (expected {exp}, got {actual})."
            ));
        }
    }

    let bin_dir = plugin_bin_dir(archive_root);
    let server_bin = if chosen_name.to_ascii_lowercase().ends_with(".zip") {
        extract_llama_server_zip(&bytes, &bin_dir)?
    } else {
        extract_llama_server_tar_gz(&bytes, &bin_dir)?
    };
    Ok(server_bin)
}

async fn download_gguf_resumable(
    client: &reqwest::Client,
    spec: &LlmPresetSpec,
    models_dir: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(models_dir).map_err(|e| e.to_string())?;
    let dest = models_dir.join(&spec.file_name);
    if dest.is_file() {
        return Ok(dest);
    }
    let part = models_dir.join(format!("{}.part", spec.file_name));
    let existing = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);

    let mut req = client.get(&spec.download_url);
    if existing > 0 {
        req = req.header("Range", format!("bytes={existing}-"));
    }
    let mut resp = req
        .send()
        .await
        .map_err(|e| format!("Could not download {}: {e}", spec.model_name))?;

    let is_partial = resp.status().as_u16() == 206 && existing > 0;
    if !resp.status().is_success() && !is_partial {
        return Err(format!(
            "Model download failed for {} (HTTP {}).",
            spec.model_name,
            resp.status()
        ));
    }

    let (mut file, mut received, total_bytes) = if is_partial {
        let rem = resp.content_length().unwrap_or(0);
        let tot = if rem > 0 {
            Some(existing.saturating_add(rem))
        } else {
            Some(spec.approx_size_mb as u64 * 1024 * 1024)
        };
        let f = OpenOptions::new()
            .append(true)
            .open(&part)
            .map_err(|e| e.to_string())?;
        (f, existing, tot)
    } else {
        let tot = resp
            .content_length()
            .or(Some(spec.approx_size_mb as u64 * 1024 * 1024));
        let f = fs::File::create(&part).map_err(|e| e.to_string())?;
        (f, 0u64, tot)
    };

    let started = Instant::now();
    let start_offset = received;
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Download paused — click Install again to resume: {e}"))?
    {
        received = received.saturating_add(chunk.len() as u64);
        if received > MAX_GGUF_BYTES {
            return Err("GGUF model exceeded 14 GB safety limit.".to_string());
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;

        let session_mb = received.saturating_sub(start_offset) as f32 / (1024.0 * 1024.0);
        let speed = session_mb / started.elapsed().as_secs_f32().max(0.05);
        let pct = match total_bytes {
            Some(t) if t > 0 => 20u8.saturating_add(((received as f64 / t as f64) * 78.0) as u8),
            _ => 25,
        };
        update_llm_progress(|p| {
            p.active = true;
            p.stage = format!("Downloading {}…", spec.model_name);
            p.percent = pct.min(98);
            p.downloaded_mb = received as f32 / (1024.0 * 1024.0);
            p.total_mb = total_bytes.map(|t| t as f32 / (1024.0 * 1024.0));
            p.speed_mbps = speed;
            p.error = None;
        });
    }
    drop(file);

    // Verify minimum size and GGUF magic header (`b"GGUF"`).
    let final_len = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if final_len < MIN_GGUF_BYTES {
        let _ = fs::remove_file(&part);
        return Err("Downloaded model file looked truncated — please retry.".to_string());
    }
    let mut magic = [0u8; 4];
    {
        let mut f = fs::File::open(&part).map_err(|e| e.to_string())?;
        f.read_exact(&mut magic).map_err(|e| e.to_string())?;
    }
    if &magic != b"GGUF" {
        let _ = fs::remove_file(&part);
        return Err("Downloaded file was not a valid GGUF model.".to_string());
    }

    fs::rename(&part, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// 1-click installer for `llama-server` + chosen (or hardware-recommended) Apache-2.0 GGUF preset.
pub async fn install_managed_llm_preset(
    archive_root: &Path,
    user_root: &Path,
    preset_id: Option<&str>,
) -> Result<LlmBridgeConfig, String> {
    if LLM_DOWNLOAD_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("A local LLM download is already running — please wait a moment.".to_string());
    }
    let _guard = LlmDownloadGuard;

    let res: Result<LlmBridgeConfig, String> = async {
        let _ = install_catalog_plugin(archive_root, LLM_PLUGIN_ID)?;
        let chosen_id = match preset_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) if !id.eq_ignore_ascii_case("auto") => id.to_ascii_lowercase(),
            _ => recommend_hardware_llm_preset().0,
        };
        let spec = raw_preset_catalog()
            .into_iter()
            .find(|p| p.id == chosen_id)
            .ok_or_else(|| format!("Unknown local LLM preset '{chosen_id}'."))?;

        crate::ensure_rustls_crypto_provider();
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60 * 30))
            .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;

        fetch_and_install_llama_server(&client, archive_root).await?;
        download_gguf_resumable(&client, &spec, &plugin_models_dir(archive_root)).await?;

        let mut cfg = load_llm_config(user_root);
        cfg.enabled = true;
        cfg.selected_preset = spec.id;
        if !cfg.provider_mode.eq_ignore_ascii_case("external") {
            cfg.provider_mode = "managed".to_string();
        }
        save_llm_config(user_root, &cfg)?;
        Ok(cfg)
    }
    .await;

    match res {
        Ok(cfg) => {
            update_llm_progress(|p| {
                p.active = false;
                p.stage = "Local assistant ready!".to_string();
                p.percent = 100;
                p.speed_mbps = 0.0;
                p.error = None;
            });
            Ok(cfg)
        }
        Err(err) => {
            update_llm_progress(|p| {
                p.active = false;
                p.speed_mbps = 0.0;
                p.stage = "Local assistant download paused".to_string();
                p.error = Some(err.clone());
            });
            Err(err)
        }
    }
}

// ---------------------------------------------------------------------------
// 5. Dialogue Bridge & Cloze Polish Calls
// ---------------------------------------------------------------------------

fn strip_code_fences(raw: &str) -> String {
    let t = raw.trim();
    if let Some(after) = t.strip_prefix("```") {
        let body = after
            .split_once('\n')
            .map(|(_, rest)| rest)
            .unwrap_or(after);
        return body.trim_end_matches("```").trim().to_string();
    }
    t.to_string()
}

/// Extract the first `{...}` JSON object even if a small local model wraps it in prose or fences.
pub fn extract_first_json_object(raw: &str) -> String {
    let stripped = strip_code_fences(raw);
    if let (Some(start), Some(end)) = (stripped.find('{'), stripped.rfind('}')) {
        if end > start {
            return stripped[start..=end].to_string();
        }
    }
    stripped
}

pub(crate) async fn send_http_chat_completion(
    client: &reqwest::Client,
    endpoint_url: &str,
    model: &str,
    sidecar: &LlmSidecarHandle,
    messages: &[serde_json::Value],
    temperature: f32,
    max_tokens: u32,
) -> Result<String, String> {
    let body = serde_json::json!({
        "model": model,
        "messages": messages,
        "temperature": temperature,
        "max_tokens": max_tokens
    });
    let resp = client
        .post(endpoint_url)
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("Local LLM request failed: {e}"))?;
    sidecar.touch();
    if !resp.status().is_success() {
        return Err(format!("Local LLM returned HTTP {}.", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading local LLM response: {e}"))?;
    let json: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("Invalid local LLM JSON: {e}"))?;
    json.get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|s| s.as_str())
        .map(String::from)
        .ok_or_else(|| "Local LLM response contained no message content.".to_string())
}

async fn dispatch_chat_messages(
    client: &reqwest::Client,
    sidecar: &LlmSidecarHandle,
    backend: &ResolvedLlmBackend,
    messages: Vec<serde_json::Value>,
    temperature: f32,
    max_tokens: u32,
) -> Result<String, String> {
    match backend {
        ResolvedLlmBackend::Http { endpoint_url, model } => {
            send_http_chat_completion(
                client,
                endpoint_url,
                model,
                sidecar,
                &messages,
                temperature,
                max_tokens,
            )
            .await
        }
        ResolvedLlmBackend::PairedP2p { .. } => {
            let iroh = sidecar
                .iroh_handle()
                .ok_or_else(|| "Level 1 iroh P2P is unavailable.".to_string())?;
            let (content, _) = iroh
                .borrow_paired_chat_async(messages, temperature, max_tokens)
                .await?;
            Ok(content)
        }
    }
}

async fn send_llm_json_prompt(
    client: &reqwest::Client,
    backend: &ResolvedLlmBackend,
    sidecar: &LlmSidecarHandle,
    system_prompt: &str,
    user_payload: &str,
    max_tokens: u32,
) -> Result<String, String> {
    let messages = vec![
        serde_json::json!({ "role": "system", "content": system_prompt }),
        serde_json::json!({ "role": "user", "content": user_payload }),
    ];
    let content = dispatch_chat_messages(client, sidecar, backend, messages, 0.1, max_tokens).await?;
    Ok(extract_first_json_object(&content))
}

/// Run Tier 3 quote-backed library structuring (lesson-pair classification, prerequisite
/// proposals, and course-level refinement) using small micro-batches suited to 1.5B–14B models.
pub async fn run_tier3_library_structuring(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
) -> Result<Tier3PassReport, String> {
    let backend = sidecar.resolve_awake_backend(archive_root, cfg).await?;
    let model = backend.model_label().to_string();
    let root_prep = archive_root.to_path_buf();
    let work = tokio::task::spawn_blocking(move || prepare_tier3_structuring_work(&root_prep, 12, 8))
        .await
        .map_err(|e| format!("Tier 3 prep worker failed: {e}"))??;

    if work.lesson_pairs.is_empty() && work.courses.is_empty() && work.concept_clusters.is_empty() {
        return Ok(Tier3PassReport {
            model_id: model,
            ..Tier3PassReport::default()
        });
    }

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let mut decisions = Tier3StructuringDecisions::default();

    let pair_system = "You classify relationships between pairs of human-authored course lessons for a personal study library.\n\
        Do NOT invent facts or course content. For each pair, choose EXACTLY one `relation`:\n\
        - `same_concept`: teaches the same core concept (duplicate or alternate angle)\n\
        - `prerequisite_a_to_b`: understanding Lesson A is needed before Lesson B\n\
        - `prerequisite_b_to_a`: understanding Lesson B is needed before Lesson A\n\
        - `continuation_a_to_b`: Part 2 continuing Part 1\n\
        - `unrelated`: noisy lexical match with no real conceptual link\n\
        Include a short verbatim `quote` (<=120 chars) copied from either excerpt justifying your choice.\n\
        Respond ONLY as JSON: {\"pairDecisions\":[{\"pairId\":\"p1\",\"relation\":\"...\",\"fromConcept\":\"optional\",\"toConcept\":\"optional\",\"quote\":\"...\"}]}.";

    for chunk in work.lesson_pairs.chunks(4) {
        let payload: Vec<serde_json::Value> = chunk
            .iter()
            .map(|p| {
                serde_json::json!({
                    "pairId": p.pair_id,
                    "sameCourse": p.same_course,
                    "lessonA": {
                        "course": p.course_a_title,
                        "title": p.lesson_a_title,
                        "defaultConcept": p.default_concept_a,
                        "excerpt": p.excerpt_a
                    },
                    "lessonB": {
                        "course": p.course_b_title,
                        "title": p.lesson_b_title,
                        "defaultConcept": p.default_concept_b,
                        "excerpt": p.excerpt_b
                    }
                })
            })
            .collect();
        if let Ok(raw_json) = send_llm_json_prompt(
            &client,
            &backend,
            sidecar,
            pair_system,
            &serde_json::to_string(&payload).unwrap_or_default(),
            480,
        )
        .await
        {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_json) {
                if let Some(arr) = val.get("pairDecisions").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Ok(dec) = serde_json::from_value::<Tier3PairDecision>(item.clone()) {
                            decisions.pair_decisions.push(dec);
                        }
                    }
                }
            }
        }
    }

    let course_system = "You estimate the difficulty level of untitled courses using only the provided titles and lesson excerpts.\n\
        If `isLanguageCourse` is true, use CEFR (`A1`, `A2`, `B1`, `B2`, `C1`, `C2`).\n\
        Otherwise use `Beginner`, `Elementary`, `Intermediate`, or `Advanced`.\n\
        Include a short verbatim `quote` (<=120 chars) from the lessons justifying the level, `confidence` (55..95), and `isPrimer` (true only for compact introductory primers).\n\
        Respond ONLY as JSON: {\"courseLevels\":[{\"courseId\":\"...\",\"level\":\"...\",\"confidence\":82,\"isPrimer\":false,\"quote\":\"...\"}]}.";

    for chunk in work.courses.chunks(4) {
        let payload: Vec<serde_json::Value> = chunk
            .iter()
            .map(|c| {
                serde_json::json!({
                    "courseId": c.course_id,
                    "title": c.title,
                    "isLanguageCourse": c.is_language_course,
                    "sampleLessons": c.sample_lessons,
                    "excerpts": c.excerpts,
                    "priorInferredLevel": c.prior_inferred_level
                })
            })
            .collect();
        if let Ok(raw_json) = send_llm_json_prompt(
            &client,
            &backend,
            sidecar,
            course_system,
            &serde_json::to_string(&payload).unwrap_or_default(),
            420,
        )
        .await
        {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_json) {
                if let Some(arr) = val.get("courseLevels").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Ok(dec) =
                            serde_json::from_value::<Tier3CourseLevelDecision>(item.clone())
                        {
                            decisions.course_levels.push(dec);
                        }
                    }
                }
            }
        }
    }

    let cluster_system = "You polish short concept-territory titles for a personal study map using only the provided lesson titles, keywords, and excerpts.\n\
        For each cluster, propose a specific 2-4 word Title Case topic name (e.g. \"Train Tickets & Platforms\", \"Three-Point Lighting\").\n\
        NEVER return structural or generic names like Chapter, Module, Unit, Lesson, Podcast, Audio, Basics, Overview, or General Topics.\n\
        Include a short verbatim `quote` (<=120 chars) copied from the excerpts or titles justifying the topic.\n\
        Respond ONLY as JSON: {\"clusterTitles\":[{\"clusterId\":\"c1\",\"title\":\"...\",\"quote\":\"...\"}]}.";

    for chunk in work.concept_clusters.chunks(4) {
        let payload: Vec<serde_json::Value> = chunk
            .iter()
            .map(|c| {
                serde_json::json!({
                    "clusterId": c.cluster_id,
                    "currentLabel": c.current_label,
                    "sampleTitles": c.sample_titles,
                    "topKeywords": c.top_keywords,
                    "excerpts": c.excerpts
                })
            })
            .collect();
        if let Ok(raw_json) = send_llm_json_prompt(
            &client,
            &backend,
            sidecar,
            cluster_system,
            &serde_json::to_string(&payload).unwrap_or_default(),
            360,
        )
        .await
        {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_json) {
                if let Some(arr) = val.get("clusterTitles").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Ok(dec) = serde_json::from_value::<
                            anamnesis_core::analysis::Tier3ConceptClusterDecision,
                        >(item.clone())
                        {
                            decisions.cluster_titles.push(dec);
                        }
                    }
                }
            }
        }
    }

    let root_apply = archive_root.to_path_buf();
    let model_id = model.clone();
    tokio::task::spawn_blocking(move || {
        apply_tier3_structuring_decisions(&root_apply, &work, &decisions, &model_id)
    })
    .await
    .map_err(|e| format!("Tier 3 merge worker failed: {e}"))?
}

pub async fn run_bridge_turn(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
    req: &BridgeTurnRequest,
    valid_scene_ids: &[String],
) -> Result<BridgeTurnResponse, String> {
    let backend = sidecar.resolve_awake_backend(archive_root, cfg).await?;

    let rel_block = if req.social_relationships.is_empty() {
        "None listed.".to_string()
    } else {
        req.social_relationships.join("\n- ")
    };
    let anchor_block = if req.anchors.is_empty() {
        "Open conversation (no fixed scene exit).".to_string()
    } else {
        req.anchors
            .iter()
            .map(|a| format!("- next=`{}`: {}", a.next, a.intent))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let level_note = req
        .vocab_level
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("Match the learner's level naturally");

    // Retrieve top 2 relevant teacher library snippets, filtering out meta/welcome boilerplate.
    let clip_qvec = crate::onnx_embed::embed_query_opt(archive_root, &req.learner_utterance);
    let grounded_snippets: Vec<String> =
        anamnesis_core::analysis::search_library_clips(
            archive_root,
            &req.learner_utterance,
            clip_qvec.as_deref(),
            6,
        )
        .into_iter()
        .filter(|h| {
            let low_l = h.lesson_title.to_ascii_lowercase();
            let low_s = h.snippet.to_ascii_lowercase();
            h.score >= 30
                && !h.snippet.trim().is_empty()
                && !low_l.starts_with("welcome to")
                && !low_s.contains("captured media streams")
                && !low_s.contains("online course")
        })
        .take(2)
        .map(|h| {
            let short: String = h.snippet.trim().chars().take(140).collect();
            format!("- [{} / {}]: \"{}\"", h.course_title, h.lesson_title, short)
        })
        .collect();
    let snippet_block = if grounded_snippets.is_empty() {
        String::new()
    } else {
        format!(
            "Relevant course excerpts (align phrasing with these when helpful):\n{}\n",
            grounded_snippets.join("\n")
        )
    };
    let learner_ctx_block = if req.learner_context.trim().is_empty() {
        String::new()
    } else {
        format!("Learner's active study profile:\n{}\n", req.learner_context.trim())
    };
    let lang_rule = if req.response_language.trim().is_empty() {
        "Respond naturally in the same language the learner just used.".to_string()
    } else {
        format!(
            "Respond STRICTLY in language ISO `{}` (unless briefly clarifying a requested translation word).",
            req.response_language.trim()
        )
    };

    let system_prompt = format!(
        "You are roleplaying as `{char_id}` inside The World of Loci.\n\
         Mode: {mode}\n\
         Subject UDC: {udc}\n\
         Level target: {level}\n\
         Character summary: {summary}\n\
         Current off-screen arc: {arc}\n\
         1-hop relationships & feelings:\n- {rels}\n\
         Allowed concepts: {concepts}\n\
         {learner_ctx}\
         {snippets}\
         Current line: {cur_line}\n\
         Available scene anchors:\n{anchors}\n\
         STRICT RULES:\n\
         1. Keep your reply concise (1–2 natural sentences, under 320 chars). {lang_rule}\n\
         2. Stay strictly inside the authored character identity, relationships, and off-screen arc, and keep examples relevant to the learner's active study profile.\n\
         3. In `quest_railroad` mode, handle the learner's detour naturally and gently steer back toward the anchors; set `routedNextScene` ONLY if the learner fulfilled an anchor's intent.\n\
         4. NEVER invent unauthored biography, world lore, or course facts. If asked about unauthored canon, deflect warmly in-character and populate `knowledgeGap`.\n\
         5. Respond ONLY as valid JSON: {{\"reply\":\"...\",\"routedNextScene\":null,\"knowledgeGap\":null}} where `knowledgeGap` is either null or {{\"kind\":\"character_lore\"|\"world_lore\"|\"course_topic\",\"subjectId\":\"{char_id}\",\"topic\":\"...\"}}.",
        char_id = req.character_id,
        mode = req.mode,
        udc = req.subject_udc,
        level = level_note,
        summary = req.character_summary,
        arc = if req.offscreen_arc.is_empty() {
            "None specified."
        } else {
            &req.offscreen_arc
        },
        rels = rel_block,
        concepts = req.allowed_concepts.join(", "),
        learner_ctx = learner_ctx_block,
        snippets = snippet_block,
        cur_line = req.current_line,
        anchors = anchor_block,
        lang_rule = lang_rule,
    );

    let mut messages = vec![serde_json::json!({ "role": "system", "content": system_prompt })];
    for t in req.recent_turns.iter().rev().take(6).rev() {
        let role = if t.speaker.eq_ignore_ascii_case("learner")
            || t.speaker.eq_ignore_ascii_case("you")
        {
            "user"
        } else {
            "assistant"
        };
        messages.push(serde_json::json!({ "role": role, "content": t.text }));
    }
    messages.push(serde_json::json!({ "role": "user", "content": req.learner_utterance }));

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let content = dispatch_chat_messages(&client, sidecar, &backend, messages, 0.45, 220).await?;

    let cleaned = extract_first_json_object(&content);
    let mut parsed = serde_json::from_str::<BridgeTurnResponse>(&cleaned).unwrap_or(
        BridgeTurnResponse {
            reply: strip_code_fences(&content),
            routed_next_scene: None,
            knowledge_gap: None,
        },
    );
    validate_bridge_reply_guardrails(&mut parsed, valid_scene_ids, 360);

    // Post-generation classical vocabulary/sentence-length guardrail (one bounded micro-rewrite).
    let guard = check_reply_vocab_guardrail(
        archive_root,
        &req.subject_udc,
        req.vocab_level.as_deref(),
        &parsed.reply,
    );
    if !guard.passed && !parsed.reply.is_empty() {
        let rewrite_system = format!(
            "You simplify character dialogue while staying in-character as `{}`. Keep the exact same meaning and warmth. Respond ONLY as JSON: {{\"reply\":\"...\"}}.",
            req.character_id
        );
        let rewrite_user = serde_json::json!({
            "originalReply": parsed.reply,
            "instruction": guard.simplify_hint
        })
        .to_string();
        if let Ok(rewritten_raw) = send_llm_json_prompt(
            &client,
            &backend,
            sidecar,
            &rewrite_system,
            &rewrite_user,
            180,
        )
        .await
        {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&rewritten_raw) {
                if let Some(simpler) = val
                    .get("reply")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    parsed.reply = simpler.to_string();
                    validate_bridge_reply_guardrails(&mut parsed, valid_scene_ids, 360);
                }
            }
        }
    }

    Ok(parsed)
}

/// Enrich a deterministic `PracticeSessionDebrief` with pre-verified classical diagnostics
/// and top retrieved teacher quotes (never inventing unverified errors or course facts).
pub async fn enrich_session_debrief_with_llm(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
    debrief: &mut PracticeSessionDebrief,
    turns: &[PracticeTurnRecord],
    subject_udc: &str,
    vocab_level: Option<&str>,
) -> Result<(), String> {
    let backend = sidecar.resolve_awake_backend(archive_root, cfg).await?;

    let turn_tail: Vec<serde_json::Value> = turns
        .iter()
        .rev()
        .take(8)
        .rev()
        .map(|t| serde_json::json!({ "speaker": t.speaker, "text": t.text }))
        .collect();
    let clip_quotes: Vec<serde_json::Value> = debrief
        .clip_hits
        .iter()
        .take(2)
        .map(|h| {
            serde_json::json!({
                "course": h.course_title,
                "lesson": h.lesson_title,
                "quote": h.snippet.chars().take(160).collect::<String>()
            })
        })
        .collect();
    let payload = serde_json::json!({
        "subjectUdc": subject_udc,
        "vocabLevel": vocab_level.unwrap_or(""),
        "recentTurns": turn_tail,
        "verifiedDiagnostics": debrief.classical_notes,
        "teacherQuotes": clip_quotes
    })
    .to_string();

    let system_prompt = "You write a warm, concise post-conversation study debrief.\n\
        Treat `verifiedDiagnostics` as ground truth; explain them kindly without inventing fake errors or new lore.\n\
        Reference `teacherQuotes` when relevant. Keep `summary` to 1–2 encouraging sentences.\n\
        Respond ONLY as JSON: {\"summary\":\"...\",\"coachingPoints\":[\"...\"],\"suggestedCards\":[{\"front\":\"...\",\"back\":\"...\"}]}.";

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let raw = send_llm_json_prompt(&client, &backend, sidecar, system_prompt, &payload, 340).await?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| "Invalid debrief JSON from local LLM.".to_string())?;

    if let Some(s) = val
        .get("summary")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        debrief.summary = s.chars().take(360).collect();
    }
    if let Some(arr) = val.get("coachingPoints").and_then(|v| v.as_array()) {
        let mut pts: Vec<String> = arr
            .iter()
            .filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()))
            .take(3)
            .map(String::from)
            .collect();
        for existing in &debrief.recurring_patterns {
            if !pts.iter().any(|p| p.eq_ignore_ascii_case(existing)) {
                pts.push(existing.clone());
            }
        }
        debrief.recurring_patterns = pts;
    }
    if let Some(arr) = val.get("suggestedCards").and_then(|v| v.as_array()) {
        let cards: Vec<String> = arr
            .iter()
            .filter_map(|obj| {
                let front = obj.get("front").and_then(|v| v.as_str())?.trim();
                let back = obj.get("back").and_then(|v| v.as_str())?.trim();
                if front.is_empty() || back.is_empty() {
                    None
                } else {
                    Some(format!("{front} — {back}"))
                }
            })
            .take(3)
            .collect();
        if !cards.is_empty() {
            debrief.suggested_cards = cards;
        }
    }
    debrief.origin = "tier3".to_string();
    Ok(())
}

/// Enrich classical open-response diagnostic feedback (`grading: "assistant"`) using a compact
/// micro-prompt grounded in `verifiedDiagnostics` and retrieved teacher quotes.
#[allow(clippy::too_many_arguments)]
pub async fn enrich_open_response_feedback_with_llm(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
    feedback: &mut OpenResponseFeedback,
    prompt: &str,
    learner_response: &str,
    expected_answer: Option<&str>,
    teacher_notes: Option<&str>,
    subject_udc: &str,
) -> Result<(), String> {
    let backend = sidecar.resolve_awake_backend(archive_root, cfg).await?;

    let clip_quotes: Vec<serde_json::Value> = feedback
        .clip_hits
        .iter()
        .take(2)
        .map(|h| {
            serde_json::json!({
                "course": h.course_title,
                "lesson": h.lesson_title,
                "quote": h.snippet.chars().take(160).collect::<String>()
            })
        })
        .collect();
    let payload = serde_json::json!({
        "subjectUdc": subject_udc,
        "prompt": prompt,
        "learnerResponse": learner_response,
        "expectedAnswer": expected_answer.unwrap_or(""),
        "teacherNotes": teacher_notes.unwrap_or(""),
        "verifiedDiagnostics": feedback.classical_notes,
        "teacherQuotes": clip_quotes
    })
    .to_string();

    let system_prompt = "You provide concise, encouraging diagnostic feedback on a learner's short-answer response.\n\
        Treat `verifiedDiagnostics`, `expectedAnswer`, and `teacherNotes` as ground truth. Cite `teacherQuotes` briefly if helpful.\n\
        Never invent course content or hallucinate mistakes.\n\
        Respond ONLY as JSON: {\"verdict\":\"strong\"|\"partial\"|\"needs_review\",\"headline\":\"...\",\"explanation\":\"...\",\"nextTip\":\"...\"}.";

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let raw = send_llm_json_prompt(&client, &backend, sidecar, system_prompt, &payload, 260).await?;
    let val: serde_json::Value =
        serde_json::from_str(&raw).map_err(|_| "Invalid feedback JSON from local LLM.".to_string())?;

    if let Some(v) = val.get("verdict").and_then(|x| x.as_str()) {
        if matches!(v, "strong" | "partial" | "needs_review") {
            feedback.verdict = v.to_string();
        }
    }
    if let Some(h) = val
        .get("headline")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        feedback.headline = h.chars().take(140).collect();
    }
    if let Some(ex) = val
        .get("explanation")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        feedback.explanation = ex.chars().take(420).collect();
    }
    if let Some(tip) = val
        .get("nextTip")
        .and_then(|x| x.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        feedback.next_tip = Some(tip.chars().take(220).collect());
    }
    feedback.grading_source = "assistant".to_string();
    feedback.origin = "tier3".to_string();
    Ok(())
}

/// Rescue messy/table/misaligned PDF worksheet blocks into grounded `origin: "tier3"` exercises
/// stored under `state/worksheet-rescue/<pdf_sha256>.json` (never modifying `courses/*`).
#[allow(clippy::too_many_arguments)]
pub async fn rescue_messy_worksheet_with_llm(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
    course_id: &str,
    relative_pdf_path: &str,
    pdf_sha256: &str,
    pages: &[String],
    ws: &Worksheet,
    tier1_exercises: &[Exercise],
    concepts: &[String],
    level: Option<&str>,
) -> Result<RescuedWorksheetCache, String> {
    let backend = sidecar.resolve_awake_backend(archive_root, cfg).await?;
    let model = backend.model_label().to_string();
    let candidates = find_unresolved_worksheet_candidates(pages, ws, 6);
    if candidates.is_empty() {
        return merge_and_save_rescued_worksheet(
            archive_root,
            course_id,
            relative_pdf_path,
            pdf_sha256,
            &model,
            &[],
            &[],
        );
    }

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(90))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let system_prompt = "You extract structured practice exercises from messy multi-column or table PDF worksheet text.\n\
        NEVER invent new exercises or rewrite the author's language. Extract up to 6 items from `worksheetText` as:\n\
        - `cloze` (keep `___` blanks verbatim)\n\
        - `choice.single` (`options`: [..])\n\
        - `text.short`\n\
        Populate `correct` ONLY when the answer is explicitly shown in `solutionContext` or an inline key; otherwise set `correct`: [].\n\
        Include a short verbatim `sourceQuote` copied directly from `worksheetText`.\n\
        Respond ONLY as JSON: {\"items\":[{\"kind\":\"cloze\"|\"choice.single\"|\"text.short\",\"prompt\":\"...\",\"options\":[],\"correct\":[],\"sourceQuote\":\"...\"}]}.";

    let mut drafts: Vec<Tier3RescuedItemDraft> = Vec::new();
    let mut rescued_pages: Vec<usize> = Vec::new();

    for cand in &candidates {
        let payload = serde_json::json!({
            "page": cand.page,
            "heading": cand.heading,
            "worksheetText": cand.raw_text,
            "solutionContext": cand.solution_context
        })
        .to_string();

        if let Ok(raw) =
            send_llm_json_prompt(&client, &backend, sidecar, system_prompt, &payload, 520)
                .await
        {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(arr) = val.get("items").and_then(|v| v.as_array()) {
                    let mut added_for_page = false;
                    for item in arr {
                        if let Ok(mut d) =
                            serde_json::from_value::<Tier3RescuedItemDraft>(item.clone())
                        {
                            if d.page == 0 {
                                d.page = cand.page;
                            }
                            drafts.push(d);
                            added_for_page = true;
                        }
                    }
                    if added_for_page {
                        rescued_pages.push(cand.page);
                    }
                }
            }
        }
    }

    let source = ContentSource {
        platform: "pdf-worksheet".to_string(),
        url: None,
        content_hash: Some(pdf_sha256.to_string()),
    };
    let id_prefix = format!("{course_id}:{relative_pdf_path}");
    let validated = validate_and_convert_rescued_items(
        &drafts,
        pages,
        tier1_exercises,
        &id_prefix,
        &source,
        concepts,
        level,
        &model,
    );
    merge_and_save_rescued_worksheet(
        archive_root,
        course_id,
        relative_pdf_path,
        pdf_sha256,
        &model,
        &rescued_pages,
        &validated,
    )
}

/// Optional local-LLM quality filter that keeps only self-contained, genuinely useful cloze
/// questions where the unblanked sentence gives fair clues for the target answer.
pub async fn polish_cloze_drills(
    archive_root: &Path,
    sidecar: &LlmSidecarHandle,
    cfg: &LlmBridgeConfig,
    drills: &[AutoClozeDrill],
) -> Result<Vec<AutoClozeDrill>, String> {
    if drills.is_empty() {
        return Ok(Vec::new());
    }
    let backend = sidecar.resolve_awake_backend(archive_root, cfg).await?;

    let items: Vec<serde_json::Value> = drills
        .iter()
        .map(|d| {
            serde_json::json!({
                "id": d.id,
                "promptWithBlank": d.prompt_with_blank,
                "answer": d.answer,
                "fullSentence": d.full_sentence,
            })
        })
        .collect();

    let system_prompt = "You are a strict pedagogy reviewer filtering auto-mined fill-in-the-blank study drills.\n\
        Keep ONLY self-contained questions where a learner can reasonably deduce the blanked answer from the surrounding sentence and it tests real subject knowledge (NOT meta-talk, filler, or vague announcements).\n\
        Respond ONLY as JSON: {\"keepIds\":[\"id1\",\"id2\",...]}.";

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;
    let cleaned = send_llm_json_prompt(
        &client,
        &backend,
        sidecar,
        system_prompt,
        &serde_json::to_string(&items).unwrap_or_default(),
        256,
    )
    .await?;
    let parsed: serde_json::Value = serde_json::from_str(&cleaned)
        .map_err(|_| "Local LLM did not return valid keepIds JSON.".to_string())?;
    let keep_ids: HashSet<String> = parsed
        .get("keepIds")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();

    let kept: Vec<AutoClozeDrill> = drills
        .iter()
        .filter(|d| keep_ids.contains(&d.id))
        .cloned()
        .collect();
    if kept.is_empty() {
        Ok(drills.iter().take(4).cloned().collect())
    } else {
        Ok(kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;

    fn append_tar_entry(tar: &mut Vec<u8>, name: &str, typeflag: u8, data: &[u8], linkname: &str) {
        let mut hdr = [0u8; 512];
        let nb = name.as_bytes();
        hdr[..nb.len().min(100)].copy_from_slice(&nb[..nb.len().min(100)]);
        let mode = b"0000755\0";
        hdr[100..108].copy_from_slice(mode);
        let size_s = format!("{:011o}\0", data.len());
        hdr[124..136].copy_from_slice(size_s.as_bytes());
        hdr[156] = typeflag;
        if !linkname.is_empty() {
            let lb = linkname.as_bytes();
            hdr[157..157 + lb.len().min(100)].copy_from_slice(&lb[..lb.len().min(100)]);
        }
        hdr[257..263].copy_from_slice(b"ustar\0");
        hdr[263..265].copy_from_slice(b"00");
        tar.extend_from_slice(&hdr);
        if !data.is_empty() {
            tar.extend_from_slice(data);
            let rem = (512 - (data.len() % 512)) % 512;
            tar.extend(std::iter::repeat_n(0u8, rem));
        }
    }

    #[test]
    fn recommends_llm_preset_with_headroom_for_loci_and_tools() {
        assert_eq!(recommend_llm_preset_for_specs(8, 4), "tiny");
        assert_eq!(recommend_llm_preset_for_specs(16, 8), "light");
        assert_eq!(recommend_llm_preset_for_specs(32, 8), "balanced");
        assert_eq!(recommend_llm_preset_for_specs(64, 12), "high");
    }

    #[test]
    fn selects_portable_llama_cpp_release_assets_across_platforms() {
        let assets = [
            "llama-b5000-bin-macos-arm64.tar.gz",
            "llama-b5000-bin-macos-arm64.zip",
            "llama-b5000-bin-macos-x64.tar.gz",
            "llama-b5000-bin-ubuntu-x64.tar.gz",
            "llama-b5000-bin-ubuntu-vulkan-x64.tar.gz",
            "llama-b5000-bin-win-cpu-x64.zip",
            "llama-b5000-bin-win-cuda-12.4-x64.zip",
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
        ];
        assert_eq!(
            select_llama_cpp_release_asset_name(&assets, "macos", "aarch64"),
            Some("llama-b5000-bin-macos-arm64.tar.gz")
        );
        assert_eq!(
            select_llama_cpp_release_asset_name(&assets, "macos", "x86_64"),
            Some("llama-b5000-bin-macos-x64.tar.gz")
        );
        assert_eq!(
            select_llama_cpp_release_asset_name(&assets, "linux", "x86_64"),
            Some("llama-b5000-bin-ubuntu-x64.tar.gz")
        );
        assert_eq!(
            select_llama_cpp_release_asset_name(&assets, "windows", "x86_64"),
            Some("llama-b5000-bin-win-cpu-x64.zip")
        );
        assert_eq!(
            select_llama_cpp_release_asset_name(&assets, "windows", "aarch64"),
            Some("llama-b5000-bin-win-cpu-x64.zip")
        );
    }

    #[test]
    fn extracts_llama_server_and_resolves_tar_symlinks_on_exfat() {
        let mut tar = Vec::new();
        append_tar_entry(&mut tar, "build/bin/llama-server", b'0', b"FAKE_BIN", "");
        append_tar_entry(
            &mut tar,
            "build/bin/libllama.0.0.1.dylib",
            b'0',
            b"FAKE_DYLIB",
            "",
        );
        append_tar_entry(
            &mut tar,
            "build/bin/libllama.0.dylib",
            b'2',
            &[],
            "libllama.0.0.1.dylib",
        );
        tar.extend(std::iter::repeat_n(0u8, 1024));

        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        gz.write_all(&tar).unwrap();
        let gz_bytes = gz.finish().unwrap();

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_llama_extract_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let bin = extract_llama_server_tar_gz(&gz_bytes, &dir).unwrap();
        assert!(bin.is_file());
        assert!(dir.join("libllama.0.0.1.dylib").is_file());
        assert!(dir.join("libllama.0.dylib").is_file());
        assert_eq!(
            fs::read(dir.join("libllama.0.dylib")).unwrap(),
            b"FAKE_DYLIB"
        );
        let _ = fs::remove_dir_all(&dir);

        // Also confirm Windows `llama-server.exe` tarballs extract cleanly on every OS.
        let mut tar_win = Vec::new();
        append_tar_entry(&mut tar_win, "build/bin/llama-server.exe", b'0', b"FAKE_EXE", "");
        tar_win.extend(std::iter::repeat_n(0u8, 1024));
        let mut gz_win = GzEncoder::new(Vec::new(), Compression::default());
        gz_win.write_all(&tar_win).unwrap();
        let gz_win_bytes = gz_win.finish().unwrap();
        let dir_win = std::env::temp_dir().join(format!(
            "anamnesis_llama_extract_win_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir_win);
        let bin_win = extract_llama_server_tar_gz(&gz_win_bytes, &dir_win).unwrap();
        assert!(bin_win.is_file());
        assert_eq!(
            bin_win.file_name().and_then(|s| s.to_str()),
            Some("llama-server.exe")
        );
        let _ = fs::remove_dir_all(&dir_win);
    }

    #[test]
    fn extract_first_json_object_handles_fences_and_preambles() {
        let fenced = "Here is the analysis:\n```json\n{\"pairDecisions\":[{\"pairId\":\"p1\",\"relation\":\"same_concept\",\"quote\":\"direct object case\"}]}\n```\nHope that helps!";
        let extracted = extract_first_json_object(fenced);
        let parsed: serde_json::Value = serde_json::from_str(&extracted).unwrap();
        assert_eq!(parsed["pairDecisions"][0]["pairId"], "p1");
        assert_eq!(parsed["pairDecisions"][0]["relation"], "same_concept");
    }

    #[test]
    fn llm_config_defaults_allow_paired_compute_and_rejects_recursive_hop() {
        let cfg = LlmBridgeConfig::default();
        assert!(cfg.allow_paired_compute_borrow);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_llm_single_hop_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir);
        let sidecar = LlmSidecarHandle::start(
            Arc::new(RwLock::new(dir.clone())),
            Arc::new(AtomicBool::new(true)),
        );
        let mut p2p_cfg = LlmBridgeConfig {
            enabled: true,
            provider_mode: "paired_p2p".to_string(),
            ..Default::default()
        };
        let err = rt
            .block_on(sidecar.resolve_local_only_endpoint(&dir, &p2p_cfg))
            .unwrap_err();
        assert!(err.contains("Single-hop"));
        p2p_cfg.allow_paired_compute_borrow = false;
        let saved = serde_json::to_string(&p2p_cfg).unwrap();
        let reloaded: LlmBridgeConfig = serde_json::from_str(&saved).unwrap();
        assert!(!reloaded.allow_paired_compute_borrow);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn scans_recent_llama_cpp_releases_when_latest_is_still_building_macos_asset() {
        let releases = serde_json::json!([
            {
                "tag_name": "b9001",
                "draft": false,
                "assets": [
                    { "name": "llama-b9001-bin-ubuntu-x64.tar.gz", "browser_download_url": "https://example.com/linux.tar.gz" }
                ]
            },
            {
                "tag_name": "b9000",
                "draft": true,
                "assets": [
                    { "name": "llama-b9000-bin-macos-arm64.tar.gz", "browser_download_url": "https://example.com/draft.tar.gz" }
                ]
            },
            {
                "tag_name": "b8999",
                "draft": false,
                "assets": [
                    {
                        "name": "llama-b8999-bin-macos-arm64.tar.gz",
                        "browser_download_url": "https://example.com/b8999-mac.tar.gz",
                        "digest": "sha256:abcdef012345"
                    }
                ]
            }
        ]);
        let hit = select_llama_cpp_asset_across_releases(&releases, "macos", "aarch64").unwrap();
        assert_eq!(hit.0, "llama-b8999-bin-macos-arm64.tar.gz");
        assert_eq!(hit.1, "https://example.com/b8999-mac.tar.gz");
        assert_eq!(hit.2.as_deref(), Some("abcdef012345"));
    }
}
