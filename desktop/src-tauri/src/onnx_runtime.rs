//! `onnx_runtime.rs` — On-Demand Shared ONNX Runtime, Local Voice (Piper) & Indexing Status Manager.
//!
//! Zero model bytes ship with Anamnesis. Everything installs strictly on demand inside
//! `<archive_root>/plugins/org.anamnesis.runtime.onnx/`:
//!   - `lib/`      — Official platform ONNX Runtime shared library (`.dylib` / `.so` / `.dll`)
//!   - `models/`   — Optional int8 multilingual embedding, RapidOCR, Whisper STT & Piper TTS models
//!   - `bin/`      — Optional `piper` / `whisper-cli` helper executables
//!
//! All derived outputs (embeddings, OCR caches, generated `.vtt` transcripts) live under
//! `<archive_root>/state/` and never modify read-only `courses/`.

use crate::freenet_sidecar::extract_named_binary_from_tar_gz;
use anamnesis_core::analysis::load_embeddings_cache;
use anamnesis_core::config::normalize_language_iso;
use anamnesis_core::plugins::install_catalog_plugin;
use anamnesis_core::practice::discover_background_indexing_jobs;
use anamnesis_core::social::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const ONNX_PLUGIN_ID: &str = "org.anamnesis.runtime.onnx";

/// Live download/extraction progress for the optional offline speech pack (`sherpa-onnx` + Whisper + Piper).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechDownloadProgress {
    pub active: bool,
    pub stage: String,
    pub percent: u8,
    pub downloaded_mb: f32,
    pub total_mb: Option<f32>,
    pub speed_mbps: f32,
    pub error: Option<String>,
}

static DOWNLOAD_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

fn progress_store() -> &'static Mutex<SpeechDownloadProgress> {
    static STORE: OnceLock<Mutex<SpeechDownloadProgress>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(SpeechDownloadProgress::default()))
}

fn update_download_progress(f: impl FnOnce(&mut SpeechDownloadProgress)) {
    if let Ok(mut guard) = progress_store().lock() {
        f(&mut guard);
    }
}

pub fn current_speech_download_progress() -> SpeechDownloadProgress {
    progress_store()
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn is_speech_download_active() -> bool {
    DOWNLOAD_IN_FLIGHT.load(Ordering::SeqCst)
}

pub(crate) fn set_download_progress(f: impl FnOnce(&mut SpeechDownloadProgress)) {
    update_download_progress(f);
}

pub(crate) fn try_begin_download_flight() -> Option<DownloadFlightGuard> {
    if DOWNLOAD_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_ok()
    {
        Some(DownloadFlightGuard)
    } else {
        None
    }
}

pub(crate) fn detect_total_ram_bytes() -> u64 {
    static RAM_BYTES: OnceLock<u64> = OnceLock::new();
    *RAM_BYTES.get_or_init(|| {
        const FALLBACK: u64 = 8 * 1024 * 1024 * 1024;
        #[cfg(target_os = "macos")]
        {
            if let Ok(out) = Command::new("/usr/sbin/sysctl")
                .args(["-n", "hw.memsize"])
                .output()
            {
                if out.status.success() {
                    if let Ok(v) = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>() {
                        if v > 0 {
                            return v;
                        }
                    }
                }
            }
            FALLBACK
        }
        #[cfg(target_os = "linux")]
        {
            if let Ok(raw) = fs::read_to_string("/proc/meminfo") {
                for line in raw.lines() {
                    if let Some(rest) = line.strip_prefix("MemTotal:") {
                        if let Some(kb_str) = rest.split_whitespace().next() {
                            if let Ok(kb) = kb_str.parse::<u64>() {
                                if kb > 0 {
                                    return kb * 1024;
                                }
                            }
                        }
                    }
                }
            }
            FALLBACK
        }
        #[cfg(target_os = "windows")]
        {
            #[repr(C)]
            struct MemoryStatusEx {
                dw_length: u32,
                dw_memory_load: u32,
                ull_total_phys: u64,
                ull_avail_phys: u64,
                ull_total_page_file: u64,
                ull_avail_page_file: u64,
                ull_total_virtual: u64,
                ull_avail_virtual: u64,
                ull_avail_extended_virtual: u64,
            }
            #[link(name = "kernel32")]
            extern "system" {
                fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
            }
            let mut st = MemoryStatusEx {
                dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
                dw_memory_load: 0,
                ull_total_phys: 0,
                ull_avail_phys: 0,
                ull_total_page_file: 0,
                ull_avail_page_file: 0,
                ull_total_virtual: 0,
                ull_avail_virtual: 0,
                ull_avail_extended_virtual: 0,
            };
            let ok = unsafe { GlobalMemoryStatusEx(&mut st) };
            if ok != 0 && st.ull_total_phys > 0 {
                st.ull_total_phys
            } else {
                FALLBACK
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            FALLBACK
        }
    })
}

/// Pure threshold helper so hardware-tier co-residency headroom is directly unit-testable.
/// Budgets RAM & CPU assuming the OS, Godot 4.8 3D/VR *World of Loci*, optional local LLM,
/// Freenet/`iroh`, and open-tool workbenches (e.g. Blender) may run concurrently.
pub fn recommend_speech_tier_for_specs(ram_gb: u32, cores: usize) -> &'static str {
    if ram_gb >= 16 && cores >= 6 {
        "high"
    } else if ram_gb >= 11 && cores >= 4 {
        "balanced"
    } else {
        "light"
    }
}

/// True when the installed Whisper tier sits below the machine's recommended tier.
pub fn is_installed_whisper_below_recommended(
    installed: Option<&str>,
    recommended_tier: &str,
) -> bool {
    let inst_rank = match installed.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("turbo") | Some("large") => 4,
        Some("small") | Some("high") => 3,
        Some("base") | Some("balanced") => 2,
        Some("tiny") | Some("light") => 1,
        _ => 0,
    };
    let rec_rank = match recommended_tier.trim().to_ascii_lowercase().as_str() {
        "turbo" | "large" => 4,
        "high" | "small" => 3,
        "balanced" | "base" => 2,
        "light" | "tiny" => 1,
        _ => 0,
    };
    inst_rank < rec_rank
}

/// Detect the learner's hardware and recommend `"light"`, `"balanced"`, `"high"`, or `"turbo"`.
pub fn recommend_hardware_speech_tier() -> (String, String) {
    let bytes = detect_total_ram_bytes();
    let ram_gb = (bytes as f64 / (1024.0 * 1024.0 * 1024.0)).round() as u32;
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    let tier = recommend_speech_tier_for_specs(ram_gb, cores);
    let summary = format!(
        "{ram_gb} GB RAM · {cores} cores → {} (headroom for Loci 3D & local tools)",
        match tier {
            "turbo" => "Turbo",
            "high" => "High",
            "balanced" => "Balanced",
            _ => "Light",
        }
    );
    (tier.to_string(), summary)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnnxRuntimeStatus {
    pub plugin_installed: bool,
    pub onnx_library_ready: bool,
    pub onnx_library_path: Option<String>,
    pub embedding_model_ready: bool,
    pub piper_ready: bool,
    pub whisper_ready: bool,
    pub ocr_model_ready: bool,
    pub active_tts_engine: String,
    pub active_stt_engine: String,
    pub installed_whisper_tier: Option<String>,
    pub installed_voice_languages: Vec<String>,
    #[serde(default)]
    pub installed_voice_styles_by_language: std::collections::BTreeMap<String, Vec<String>>,
    pub recommended_tier: String,
    pub hardware_summary: String,
    pub download_progress: SpeechDownloadProgress,
    pub pending_pdf_ocr_count: usize,
    pub pending_video_stt_count: usize,
    pub cached_embeddings_count: usize,
    pub embedding_model_id: Option<String>,
    pub last_message: String,
}

pub(crate) fn plugin_root(archive_root: &Path) -> PathBuf {
    archive_root.join("plugins").join(ONNX_PLUGIN_ID)
}

pub(crate) fn find_onnx_library(archive_root: &Path) -> Option<PathBuf> {
    let lib_dir = plugin_root(archive_root).join("lib");
    let entries = fs::read_dir(&lib_dir).ok()?;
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
        if name.starts_with("libonnxruntime") && (name.ends_with(".dylib") || name.contains(".so"))
            || name == "onnxruntime.dll"
        {
            return Some(p);
        }
    }
    None
}

fn dir_has_file_matching(dir: &Path, predicate: impl Fn(&str) -> bool) -> bool {
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| {
        let p = e.path();
        p.is_file()
            && p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| predicate(&n.to_ascii_lowercase()))
    })
}

fn find_piper_binary(archive_root: &Path) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) { "piper.exe" } else { "piper" };
    let plugin_bin = plugin_root(archive_root).join("bin").join(exe_name);
    if plugin_bin.is_file() {
        return Some(plugin_bin);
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

fn is_kokoro_bundle_name(name: &str) -> bool {
    name.to_ascii_lowercase().contains("kokoro")
}

/// Extract all 2–3 letter ISO language codes supported by a Piper, Coqui VITS, or Kokoro bundle
/// (e.g. `"vits-piper-de_DE-thorsten-medium"` -> `["de"]`, `"vits-coqui-de-css10"` -> `["de"]`,
/// `"kokoro-multi-lang-v1_0"` -> `["en", "zh"]`).
pub fn extract_voice_languages(name: &str) -> Vec<String> {
    let low = name.trim().to_ascii_lowercase();
    let stem = low.strip_suffix(".onnx").unwrap_or(&low);

    if stem.contains("kokoro") {
        if stem.contains("multi-lang") || stem.contains("multi_lang") {
            return vec!["en".to_string(), "zh".to_string()];
        }
        if stem.contains("-en") || stem.contains("_en") {
            return vec!["en".to_string()];
        }
    }

    // Match `vits-coqui-<iso>-*` or `coqui-<iso>-*` bundles.
    let parts: Vec<&str> = stem.split(['-', '_']).collect();
    for win in parts.windows(2) {
        if win[0] == "coqui"
            && matches!(
                win[1],
                "de" | "fr" | "es" | "en" | "nl" | "it" | "pt" | "pl" | "sv" | "uk" | "ru" | "zh"
            )
        {
            return vec![win[1].to_string()];
        }
    }

    for token in stem.split('-') {
        if let Some((lang, region)) = token.split_once('_') {
            if (2..=3).contains(&lang.len())
                && lang.bytes().all(|b| b.is_ascii_lowercase())
                && region.len() == 2
                && region.bytes().all(|b| b.is_ascii_lowercase())
            {
                return vec![lang.to_string()];
            }
        }
    }
    Vec::new()
}

/// Extract a primary 2–3 letter ISO language code from a voice directory or model filename.
pub fn extract_voice_language_iso(name: &str) -> Option<String> {
    extract_voice_languages(name).into_iter().next()
}

/// Infer a fallback language ISO when a drill or caller omits it (`"auto"` / `""`).
fn infer_text_language_iso(text: &str) -> String {
    anamnesis_core::practice::detect_text_language_iso(text, &["en", "de"], "en")
}

/// Normalize an optional listen-and-repeat voice register (`"fem"` | `"masc"`).
pub fn normalize_voice_style(raw: Option<&str>) -> Option<&'static str> {
    let s = raw?.trim().to_ascii_lowercase();
    match s.as_str() {
        "fem" | "feminine" | "female" => Some("fem"),
        "masc" | "masculine" | "male" => Some("masc"),
        _ => None,
    }
}

/// Classify a Piper VITS voice pack directory or model filename as feminine (`"fem"`) or
/// masculine (`"masc"`) when known from upstream speaker metadata.
pub fn classify_voice_register(name: &str) -> Option<&'static str> {
    let low = name.trim().to_ascii_lowercase();
    if low.contains("_female") || low.contains("-female") {
        return Some("fem");
    }
    if low.contains("_male") || low.contains("-male") {
        return Some("masc");
    }
    // Single-speaker German female LibriVox narrator (*Hokuspokus*, 22.05 kHz CSS10).
    if low.contains("coqui-de-css10") || (low.contains("coqui") && low.contains("css10")) {
        return Some("fem");
    }
    const FEM_VOICES: &[&str] = &[
        "ramona",
        "kerstin",
        "eva_k",
        "lessac",
        "amy",
        "kristin",
        "kathleen",
        "ljspeech",
        "alba",
        "cori",
        "jenny_dioco",
        "southern_english_female",
        "hfc_female",
        "daniela",
        "claude",
        "siwis",
        "paola",
        "nathalie",
        "irina",
        "huayan",
        "xiao_ya",
        "gosia",
        "zenski_wg_glos",
        "justyna_wg_glos",
        "lada",
        "alma",
        "lisa",
    ];
    const MASC_VOICES: &[&str] = &[
        "thorsten",
        "thorsten_emotional",
        "pavoque",
        "karlsson",
        "ryan",
        "joe",
        "john",
        "danny",
        "bryce",
        "norman",
        "sam",
        "kusal",
        "alan",
        "northern_english_male",
        "southern_english_male",
        "hfc_male",
        "davefx",
        "ald",
        "carlfm",
        "tom",
        "gilles",
        "riccardo",
        "faber",
        "cadu",
        "jeff",
        "edresson",
        "tugao",
        "pim",
        "ronnie",
        "alex",
        "rdh",
        "dmitri",
        "denis",
        "ruslan",
        "chaowen",
        "darkman",
        "meski_wg_glos",
        "mc_speech",
        "bass",
        "nst",
        "kareem",
    ];
    for tok in low.split('-') {
        let clean = tok.strip_suffix(".onnx").unwrap_or(tok);
        if FEM_VOICES.contains(&clean) {
            return Some("fem");
        }
        if MASC_VOICES.contains(&clean) {
            return Some("masc");
        }
    }
    None
}

fn voice_bundle_supports_style(name: &str, style: Option<&str>) -> bool {
    let Some(st) = normalize_voice_style(style) else {
        return true;
    };
    if is_kokoro_bundle_name(name) {
        return matches!(st, "fem" | "masc");
    }
    classify_voice_register(name) == Some(st)
}

fn voice_matches_request_and_style(
    candidate_name: &str,
    requested: &str,
    style: Option<&str>,
) -> bool {
    if !voice_name_matches_request(candidate_name, requested) {
        return false;
    }
    voice_bundle_supports_style(candidate_name, style)
}

fn voice_name_matches_request(candidate_name: &str, requested: &str) -> bool {
    let req = requested.trim().to_ascii_lowercase();
    if req.is_empty() || req == "auto" {
        return true;
    }
    let req_iso = normalize_language_iso(&req);
    if !req_iso.is_empty() {
        let langs = extract_voice_languages(candidate_name);
        if langs.iter().any(|l| l == &req_iso) {
            return true;
        }
        // Strict language/locale match: never fall back across languages.
        if req.len() <= 3 || req.contains('-') || req.contains('_') {
            return false;
        }
    }
    candidate_name.to_ascii_lowercase().contains(&req)
}

fn is_voice_onnx_name(name_low: &str) -> bool {
    name_low.ends_with(".onnx") && !name_low.contains("encoder") && !name_low.contains("decoder")
}

fn is_appledouble_or_hidden(name: &str) -> bool {
    name.starts_with("._") || name.eq_ignore_ascii_case(".ds_store")
}

/// Detect whether a `sherpa-onnx-offline-tts` binary still ships the built-in `espeak-ng`
/// Piper phonemizer (v1.12.x) rather than `sherpa-onnx >= v2.0.0`, which removed `--vits-data-dir`
/// and fails on every `vits-piper-*` model.
pub fn is_sherpa_tts_binary_espeak_compatible(bin_path: &Path) -> bool {
    let fname = bin_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if !bin_path.is_file() || is_appledouble_or_hidden(fname) {
        return false;
    }
    let meta = match fs::metadata(bin_path) {
        Ok(m) => m,
        Err(_) => return false,
    };
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cache_key = (bin_path.to_path_buf(), len, mtime);
    type TtsCompatCache = Mutex<std::collections::HashMap<(PathBuf, u64, u64), bool>>;
    static COMPAT_CACHE: OnceLock<TtsCompatCache> = OnceLock::new();
    let cache = COMPAT_CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(&cached) = guard.get(&cache_key) {
            return cached;
        }
    }
    const DEPRECATED_MARKER: &[u8] = b"--vits-data-dir is deprecated";
    let compatible = fs::read(bin_path)
        .map(|bytes| {
            !bytes
                .windows(DEPRECATED_MARKER.len())
                .any(|w| w == DEPRECATED_MARKER)
        })
        .unwrap_or(false);
    if let Ok(mut guard) = cache.lock() {
        guard.insert(cache_key, compatible);
    }
    compatible
}

fn find_compatible_sherpa_tts_binary(archive_root: &Path) -> Option<PathBuf> {
    let sherpa_names: &[&str] = if cfg!(windows) {
        &["sherpa-onnx-offline-tts.exe"]
    } else {
        &["sherpa-onnx-offline-tts"]
    };
    find_named_binary(archive_root, sherpa_names)
        .filter(|p| is_sherpa_tts_binary_espeak_compatible(p))
}

/// List sorted, deduplicated 2-letter ISO language codes that have an installed neural voice
/// bundle ready to run with `piper` or an `espeak-ng`-compatible `sherpa-onnx-offline-tts`.
pub fn list_installed_voice_languages(archive_root: &Path) -> Vec<String> {
    let has_piper = find_piper_binary(archive_root).is_some();
    let has_sherpa = find_compatible_sherpa_tts_binary(archive_root).is_some();
    if !has_piper && !has_sherpa {
        return Vec::new();
    }
    let voices_dir = plugin_root(archive_root).join("models").join("voices");
    let Ok(entries) = fs::read_dir(&voices_dir) else {
        return Vec::new();
    };
    let mut langs = BTreeSet::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let entry_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if is_appledouble_or_hidden(entry_name) {
            continue;
        }
        if p.is_file() {
            if has_piper && is_voice_onnx_name(&entry_name.to_ascii_lowercase()) {
                if let Some(iso) = extract_voice_language_iso(entry_name) {
                    langs.insert(iso);
                }
            }
        } else if p.is_dir() {
            let model = find_file_recursive(&p, 2, &is_voice_onnx_name);
            let Some(model_path) = model else {
                continue;
            };
            let tokens = find_file_recursive(&p, 2, &|n| n == "tokens.txt" || n.ends_with("tokens.txt"));
            let usable = has_piper || (has_sherpa && tokens.is_some());
            if !usable {
                continue;
            }
            let model_name = model_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let found_langs = extract_voice_languages(entry_name);
            let final_langs = if found_langs.is_empty() {
                extract_voice_languages(model_name)
            } else {
                found_langs
            };
            for iso in final_langs {
                langs.insert(iso);
            }
        }
    }
    langs.into_iter().collect()
}

fn voice_tier_rank(name: &str) -> u8 {
    let low = name.to_ascii_lowercase();
    if low.contains("kokoro") {
        return if low.contains("int8") { 4 } else { 5 };
    }
    if low.contains("-high") || low.contains("_high") {
        3
    } else if low.contains("-medium")
        || low.contains("_medium")
        || low.contains("coqui-de-css10")
    {
        2
    } else if low.contains("-low") || low.contains("_low") || low.contains("x_low") {
        1
    } else {
        0
    }
}

fn path_mtime_secs(p: &Path) -> u64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Map each installed usable voice language ISO to its available vocal registers
/// (`"fem"` / `"masc"`), sorted and deduplicated.
pub fn list_installed_voice_styles_by_language(
    archive_root: &Path,
) -> std::collections::BTreeMap<String, Vec<String>> {
    let mut map: std::collections::BTreeMap<String, BTreeSet<String>> =
        std::collections::BTreeMap::new();
    let has_piper = find_piper_binary(archive_root).is_some();
    let has_sherpa = find_compatible_sherpa_tts_binary(archive_root).is_some();
    if !has_piper && !has_sherpa {
        return std::collections::BTreeMap::new();
    }
    let voices_dir = plugin_root(archive_root).join("models").join("voices");
    let Ok(entries) = fs::read_dir(&voices_dir) else {
        return std::collections::BTreeMap::new();
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let entry_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if is_appledouble_or_hidden(entry_name) {
            continue;
        }
        if p.is_file() {
            if has_piper && is_voice_onnx_name(&entry_name.to_ascii_lowercase()) {
                if let (Some(iso), Some(reg)) = (
                    extract_voice_language_iso(entry_name),
                    classify_voice_register(entry_name),
                ) {
                    map.entry(iso).or_default().insert(reg.to_string());
                }
            }
        } else if p.is_dir() {
            let Some(model_path) = find_file_recursive(&p, 2, &is_voice_onnx_name) else {
                continue;
            };
            let tokens =
                find_file_recursive(&p, 2, &|n| n == "tokens.txt" || n.ends_with("tokens.txt"));
            let usable = has_piper || (has_sherpa && tokens.is_some());
            if !usable {
                continue;
            }
            let model_name = model_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let found_langs = extract_voice_languages(entry_name);
            let final_langs = if found_langs.is_empty() {
                extract_voice_languages(model_name)
            } else {
                found_langs
            };
            for iso in final_langs {
                if is_kokoro_bundle_name(entry_name) || is_kokoro_bundle_name(model_name) {
                    let entry_set = map.entry(iso).or_default();
                    entry_set.insert("fem".to_string());
                    entry_set.insert("masc".to_string());
                } else if let Some(reg) =
                    classify_voice_register(entry_name).or_else(|| classify_voice_register(model_name))
                {
                    map.entry(iso).or_default().insert(reg.to_string());
                }
            }
        }
    }
    map.into_iter()
        .map(|(iso, regs)| (iso, regs.into_iter().collect()))
        .collect()
}

/// True when a usable neural voice for `lang_iso` (and optional `"fem"` / `"masc"` register)
/// is already installed on disk.
pub fn has_installed_voice_for_language_and_style(
    archive_root: &Path,
    lang_iso: &str,
    voice_style: Option<&str>,
) -> bool {
    find_sherpa_tts_bundle_with_style(archive_root, Some(lang_iso), voice_style).is_some()
        || find_piper_voice_with_style(archive_root, Some(lang_iso), voice_style).is_some()
}

fn find_piper_voice(archive_root: &Path, voice_id: Option<&str>) -> Option<PathBuf> {
    find_piper_voice_with_style(archive_root, voice_id, None)
}

fn find_piper_voice_with_style(
    archive_root: &Path,
    voice_id: Option<&str>,
    voice_style: Option<&str>,
) -> Option<PathBuf> {
    let voices_dir = plugin_root(archive_root).join("models").join("voices");
    let entries = fs::read_dir(&voices_dir).ok()?;
    let requested = voice_id.map(|s| s.trim()).unwrap_or("");
    let norm_style = normalize_voice_style(voice_style);
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort_by_key(|p| {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        std::cmp::Reverse((voice_tier_rank(name), path_mtime_secs(p), name.to_ascii_lowercase()))
    });
    for p in paths {
        let top_name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if is_appledouble_or_hidden(top_name) {
            continue;
        }
        if p.is_file() {
            if !is_voice_onnx_name(&top_name.to_ascii_lowercase()) {
                continue;
            }
            if (requested.is_empty() && norm_style.is_none())
                || voice_matches_request_and_style(top_name, requested, norm_style)
            {
                return Some(p);
            }
        } else if p.is_dir() {
            let dir_name = top_name;
            let Ok(sub_entries) = fs::read_dir(&p) else {
                continue;
            };
            let mut sub_paths: Vec<PathBuf> = sub_entries.flatten().map(|e| e.path()).collect();
            sub_paths.sort_by_key(|sp| {
                let name = sp.file_name().and_then(|s| s.to_str()).unwrap_or("");
                std::cmp::Reverse((voice_tier_rank(name), path_mtime_secs(sp), name.to_ascii_lowercase()))
            });
            for sp in sub_paths {
                if !sp.is_file() {
                    continue;
                }
                let fname = sp.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if is_appledouble_or_hidden(fname)
                    || !is_voice_onnx_name(&fname.to_ascii_lowercase())
                {
                    continue;
                }
                if (requested.is_empty() && norm_style.is_none())
                    || voice_matches_request_and_style(fname, requested, norm_style)
                    || voice_matches_request_and_style(dir_name, requested, norm_style)
                {
                    return Some(sp);
                }
            }
        }
    }
    None
}

/// Inspect the shared ONNX plugin folder and background indexing queues without downloading anything.
pub fn inspect_onnx_runtime_status(archive_root: &Path, last_message: Option<String>) -> OnnxRuntimeStatus {
    let root = plugin_root(archive_root);
    let plugin_installed = root.join("plugin.json").is_file();
    let lib_path = find_onnx_library(archive_root);
    let models_dir = root.join("models");
    let emb_dir = models_dir.join("embeddings");
    let embedding_model_ready = dir_has_file_matching(&emb_dir, |n| n.ends_with(".onnx"))
        && emb_dir.join("tokenizer.json").is_file();
    let ocr_model_ready = dir_has_file_matching(&models_dir.join("ocr"), |n| n.ends_with(".onnx"));
    let has_whisper_cli =
        find_whisper_binary(archive_root).is_some() && find_whisper_model(archive_root).is_some();
    let has_sherpa_stt = find_sherpa_stt_bundle(archive_root).is_some();
    let installed_whisper_tier = detect_installed_whisper_tier(archive_root);
    let whisper_ready = has_whisper_cli || has_sherpa_stt;
    let active_stt_engine = if has_whisper_cli {
        "whisper-cli".to_string()
    } else if has_sherpa_stt {
        "sherpa-whisper".to_string()
    } else {
        "none".to_string()
    };

    let has_piper_cli =
        find_piper_binary(archive_root).is_some() && find_piper_voice(archive_root, None).is_some();
    let sherpa_tts_top = find_sherpa_tts_bundle(archive_root, None);
    let has_sherpa_tts = sherpa_tts_top.is_some();
    let piper_ready = has_piper_cli || has_sherpa_tts;
    let active_tts_engine = if let Some((_, _, _, _, ref top_label)) = sherpa_tts_top {
        if is_kokoro_bundle_name(top_label) {
            "sherpa-kokoro".to_string()
        } else {
            "sherpa-vits".to_string()
        }
    } else if has_piper_cli {
        "piper".to_string()
    } else if cfg!(target_os = "macos") {
        "macos-system".to_string()
    } else if cfg!(target_os = "windows") {
        "windows-system".to_string()
    } else if cfg!(target_os = "linux") {
        "linux-system".to_string()
    } else {
        "none".to_string()
    };

    let (pending_ocr, pending_stt) = discover_background_indexing_jobs(archive_root);
    let emb_cache = load_embeddings_cache(archive_root);
    let cached_embeddings_count = emb_cache.as_ref().map(|c| c.vectors.len()).unwrap_or(0);
    let embedding_model_id = emb_cache.map(|c| c.model_id);

    let msg = last_message.unwrap_or_else(|| {
        if lib_path.is_some() {
            "Shared ONNX Runtime library is installed and ready.".to_string()
        } else if plugin_installed {
            "ONNX plugin registered — click Download to fetch the platform runtime library.".to_string()
        } else {
            "Zero extra runtime bytes installed (lightweight default). Click to enable on demand.".to_string()
        }
    });

    let (recommended_tier, hardware_summary) = recommend_hardware_speech_tier();
    let installed_voice_languages = list_installed_voice_languages(archive_root);
    let installed_voice_styles_by_language = list_installed_voice_styles_by_language(archive_root);
    let download_progress = current_speech_download_progress();

    OnnxRuntimeStatus {
        plugin_installed,
        onnx_library_ready: lib_path.is_some(),
        onnx_library_path: lib_path.map(|p| p.to_string_lossy().to_string()),
        embedding_model_ready,
        piper_ready,
        whisper_ready,
        ocr_model_ready,
        active_tts_engine,
        active_stt_engine,
        installed_whisper_tier,
        installed_voice_languages,
        installed_voice_styles_by_language,
        recommended_tier,
        hardware_summary,
        download_progress,
        pending_pdf_ocr_count: pending_ocr.len(),
        pending_video_stt_count: pending_stt.len(),
        cached_embeddings_count,
        embedding_model_id,
        last_message: msg,
    }
}

fn onnx_release_target() -> (&'static str, &'static str) {
    let os_tok = match std::env::consts::OS {
        "macos" => "osx",
        "linux" => "linux",
        "windows" => "win",
        other => other,
    };
    let arch_tok = match std::env::consts::ARCH {
        "aarch64" => {
            if cfg!(target_os = "macos") {
                "arm64"
            } else {
                "aarch64"
            }
        }
        "x86_64" => {
            if cfg!(target_os = "macos") {
                "x86_64"
            } else {
                "x64"
            }
        }
        other => other,
    };
    (os_tok, arch_tok)
}

/// Download and SHA-256-verify the official Microsoft `onnxruntime` C-API library + header on
/// demand into `<archive_root>/plugins/org.anamnesis.runtime.onnx/{lib,include}/`.
pub async fn fetch_and_install_onnx_runtime_core(archive_root: &Path) -> Result<OnnxRuntimeStatus, String> {
    let _ = install_catalog_plugin(archive_root, ONNX_PLUGIN_ID)?;
    let header_dest = plugin_root(archive_root)
        .join("include")
        .join("onnxruntime_c_api.h");
    if find_onnx_library(archive_root).is_some() {
        if !header_dest.is_file() {
            let tag = fs::read_to_string(plugin_root(archive_root).join("lib").join("receipt.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v.get("tagName").and_then(|t| t.as_str()).map(String::from))
                .unwrap_or_else(|| "v1.20.1".to_string());
            let _ = fetch_onnx_c_header_raw(&tag, &header_dest).await;
        }
        return Ok(inspect_onnx_runtime_status(
            archive_root,
            Some("ONNX Runtime library is already installed.".to_string()),
        ));
    }

    let (os_tok, arch_tok) = onnx_release_target();
    let needle = format!("onnxruntime-{}-{}-", os_tok, arch_tok);
    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(45))
        .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not initialize HTTPS client: {}", e))?;

    let release_text = client
        .get("https://api.github.com/repos/microsoft/onnxruntime/releases/latest")
        .send()
        .await
        .map_err(|e| format!("Could not reach ONNX Runtime releases: {}", e))?
        .text()
        .await
        .map_err(|e| format!("Could not read ONNX Runtime release metadata: {}", e))?;
    let release: serde_json::Value = serde_json::from_str(&release_text)
        .map_err(|e| format!("Invalid ONNX Runtime release JSON: {}", e))?;

    let tag_name = release
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("latest")
        .to_string();
    let assets = release
        .get("assets")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "ONNX Runtime release listed no downloadable assets.".to_string())?;

    let chosen = assets
        .iter()
        .find(|a| {
            let name = a
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let url = a
                .get("browser_download_url")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            name.starts_with(&needle)
                && !name.contains("gpu")
                && (name.ends_with(".tgz")
                    || name.ends_with(".tar.gz")
                    || (cfg!(windows) && name.ends_with(".zip")))
                && url.starts_with("https://")
        })
        .ok_or_else(|| {
            format!(
                "No pre-built CPU ONNX Runtime tarball found for {}/{} in release '{}'.",
                std::env::consts::OS,
                std::env::consts::ARCH,
                tag_name
            )
        })?;

    let download_url = chosen
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Missing browser_download_url for ONNX Runtime.".to_string())?
        .to_string();
    let expected_sha256 = chosen
        .get("digest")
        .and_then(|v| v.as_str())
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|s| s.trim().to_ascii_lowercase());

    let resp = client
        .get(&download_url)
        .send()
        .await
        .map_err(|e| format!("Failed downloading ONNX Runtime: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("ONNX Runtime download failed with HTTP {}", resp.status()));
    }
    const MAX_BYTES: usize = 160 * 1024 * 1024;
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading ONNX Runtime bytes: {}", e))?;
    if bytes.len() > MAX_BYTES {
        return Err("ONNX Runtime archive exceeded 160 MB safety limit.".to_string());
    }
    let actual_sha = sha256_hex(&bytes);
    if let Some(ref expected) = expected_sha256 {
        if actual_sha != *expected {
            return Err(format!(
                "ONNX Runtime SHA-256 verification failed (expected {}, got {}).",
                expected, actual_sha
            ));
        }
    }

    let lib_dir = plugin_root(archive_root).join("lib");
    let lib_name = if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else if cfg!(windows) {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    };
    let dest = lib_dir.join(lib_name);
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &["libonnxruntime.dylib"]
    } else if cfg!(windows) {
        &["onnxruntime.dll"]
    } else {
        &["libonnxruntime.so"]
    };

    if download_url.to_ascii_lowercase().ends_with(".zip") {
        extract_onnx_lib_and_header_from_zip(&bytes, &dest, &header_dest)?;
    } else {
        // Match versioned soname too (e.g. `libonnxruntime.1.20.1.dylib`) via `tar.gz` extraction fallback.
        if extract_named_binary_from_tar_gz(&bytes, candidates, &dest).is_err() {
            extract_first_onnx_lib_from_tar_gz(&bytes, &dest)?;
        }
        if extract_onnx_c_header_from_tar_gz(&bytes, &header_dest).is_err() {
            let _ = fetch_onnx_c_header_raw(&tag_name, &header_dest).await;
        }
    }
    if !header_dest.is_file() {
        let _ = fetch_onnx_c_header_raw(&tag_name, &header_dest).await;
    }

    let receipt = serde_json::json!({
        "pluginId": ONNX_PLUGIN_ID,
        "tagName": tag_name,
        "sourceUrl": download_url,
        "sha256": actual_sha,
        "installedAt": chrono::Utc::now().to_rfc3339(),
    });
    let _ = fs::write(
        lib_dir.join("receipt.json"),
        serde_json::to_string_pretty(&receipt).unwrap_or_default(),
    );
    Ok(inspect_onnx_runtime_status(
        archive_root,
        Some(format!("Installed & verified ONNX Runtime ({}).", tag_name)),
    ))
}

fn extract_first_onnx_lib_from_tar_gz(tar_gz_bytes: &[u8], dest_path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut decoder = flate2::read::GzDecoder::new(tar_gz_bytes);
    let mut tar_bytes = Vec::new();
    decoder
        .read_to_end(&mut tar_bytes)
        .map_err(|e| format!("Failed decompressing ONNX archive: {}", e))?;

    let mut offset = 0usize;
    while offset + 512 <= tar_bytes.len() {
        let header = &tar_bytes[offset..offset + 512];
        offset += 512;
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let name_end = header[0..100].iter().position(|&b| b == 0).unwrap_or(100);
        let name = std::str::from_utf8(&header[..name_end]).unwrap_or("").trim();
        let size_end = header[124..136].iter().position(|&b| b == 0).unwrap_or(12);
        let size_str = std::str::from_utf8(&header[124..124 + size_end])
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_str, 8).unwrap_or(0);
        let typeflag = header[156];
        let data_end = offset.saturating_add(size);
        let file_name = Path::new(name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_onnx_lib = (typeflag == 0 || typeflag == b'0')
            && size > 1024
            && ((file_name.starts_with("libonnxruntime")
                && (file_name.ends_with(".dylib") || file_name.contains(".so")))
                || file_name == "onnxruntime.dll");
        if is_onnx_lib && data_end <= tar_bytes.len() {
            if let Some(parent) = dest_path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(dest_path, &tar_bytes[offset..data_end]).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let padded = (size + 511) & !511;
        offset = offset.saturating_add(padded);
    }
    Err("Could not locate libonnxruntime inside downloaded archive.".to_string())
}

fn extract_onnx_c_header_from_tar_gz(tar_gz_bytes: &[u8], dest_header: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut decoder = flate2::read::GzDecoder::new(tar_gz_bytes);
    let mut tar_bytes = Vec::new();
    decoder
        .read_to_end(&mut tar_bytes)
        .map_err(|e| format!("Failed decompressing ONNX archive: {}", e))?;

    let mut offset = 0usize;
    while offset + 512 <= tar_bytes.len() {
        let header = &tar_bytes[offset..offset + 512];
        offset += 512;
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let name_end = header[0..100].iter().position(|&b| b == 0).unwrap_or(100);
        let name = std::str::from_utf8(&header[..name_end]).unwrap_or("").trim();
        let size_end = header[124..136].iter().position(|&b| b == 0).unwrap_or(12);
        let size_str = std::str::from_utf8(&header[124..124 + size_end])
            .unwrap_or("")
            .trim();
        let size = usize::from_str_radix(size_str, 8).unwrap_or(0);
        let typeflag = header[156];
        let data_end = offset.saturating_add(size);
        let file_name = Path::new(name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if (typeflag == 0 || typeflag == b'0')
            && file_name == "onnxruntime_c_api.h"
            && size > 1024
            && data_end <= tar_bytes.len()
        {
            if let Some(parent) = dest_header.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            fs::write(dest_header, &tar_bytes[offset..data_end]).map_err(|e| e.to_string())?;
            return Ok(());
        }
        let padded = (size + 511) & !511;
        offset = offset.saturating_add(padded);
    }
    Err("Could not locate onnxruntime_c_api.h inside downloaded archive.".to_string())
}

fn extract_onnx_lib_and_header_from_zip(
    zip_bytes: &[u8],
    dest_lib: &Path,
    dest_header: &Path,
) -> Result<(), String> {
    use std::io::Read;
    let mut eocd = None;
    let min_pos = zip_bytes.len().saturating_sub(65_557);
    for i in (min_pos..=zip_bytes.len().saturating_sub(22)).rev() {
        if zip_bytes[i..i + 4] == [0x50, 0x4B, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
    }
    let eocd_off = eocd.ok_or_else(|| "Invalid ZIP archive for ONNX Runtime.".to_string())?;
    let read_u16 = |o: usize| u16::from_le_bytes([zip_bytes[o], zip_bytes[o + 1]]);
    let read_u32 = |o: usize| {
        u32::from_le_bytes([
            zip_bytes[o],
            zip_bytes[o + 1],
            zip_bytes[o + 2],
            zip_bytes[o + 3],
        ])
    };
    let count = read_u16(eocd_off + 10) as usize;
    let cd_off = read_u32(eocd_off + 16) as usize;
    let mut cur = cd_off;
    let mut got_lib = false;
    for _ in 0..count {
        if cur + 46 > zip_bytes.len() || zip_bytes[cur..cur + 4] != [0x50, 0x4B, 0x01, 0x02] {
            break;
        }
        let method = read_u16(cur + 10);
        let comp_size = read_u32(cur + 20) as usize;
        let name_len = read_u16(cur + 28) as usize;
        let extra_len = read_u16(cur + 30) as usize;
        let comment_len = read_u16(cur + 32) as usize;
        let lfh_off = read_u32(cur + 42) as usize;
        let name = String::from_utf8_lossy(&zip_bytes[cur + 46..cur + 46 + name_len]).to_string();
        let file_name = Path::new(&name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let target = if file_name == "onnxruntime.dll" {
            Some(dest_lib)
        } else if file_name == "onnxruntime_c_api.h" {
            Some(dest_header)
        } else {
            None
        };
        if let Some(out_path) = target {
            if lfh_off + 30 <= zip_bytes.len() {
                let ln = read_u16(lfh_off + 26) as usize;
                let le = read_u16(lfh_off + 28) as usize;
                let start = lfh_off + 30 + ln + le;
                let end = start.saturating_add(comp_size);
                if end <= zip_bytes.len() {
                    let raw = &zip_bytes[start..end];
                    let data = match method {
                        0 => Ok(raw.to_vec()),
                        8 => {
                            let mut dec = flate2::read::DeflateDecoder::new(raw);
                            let mut buf = Vec::new();
                            dec.read_to_end(&mut buf).map(|_| buf)
                        }
                        _ => Err(std::io::Error::other("unsupported zip method")),
                    };
                    if let Ok(bytes) = data {
                        if let Some(parent) = out_path.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        fs::write(out_path, bytes).map_err(|e| e.to_string())?;
                        if file_name == "onnxruntime.dll" {
                            got_lib = true;
                        }
                    }
                }
            }
        }
        cur = cur + 46 + name_len + extra_len + comment_len;
    }
    if got_lib {
        Ok(())
    } else {
        Err("Could not locate onnxruntime.dll inside downloaded ZIP.".to_string())
    }
}

async fn fetch_onnx_c_header_raw(tag_name: &str, dest_header: &Path) -> Result<(), String> {
    let url = format!(
        "https://raw.githubusercontent.com/microsoft/onnxruntime/{}/include/onnxruntime/core/session/onnxruntime_c_api.h",
        tag_name.trim()
    );
    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Could not fetch onnxruntime_c_api.h: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Header fetch returned HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() < 4096 {
        return Err("Fetched onnxruntime_c_api.h looked truncated.".to_string());
    }
    if let Some(parent) = dest_header.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(dest_header, &bytes).map_err(|e| e.to_string())
}

/// Synthesize read-aloud audio via local `piper` OR `sherpa-onnx-offline-tts` + consented `.onnx`
/// voice pack when installed, returning a `data:audio/wav;base64,...` URI. Returns `Ok(None)`
/// cleanly when no matching neural voice for `voice_id` is installed yet so the UI falls back
/// seamlessly to OS/browser speech synthesis.
pub fn synthesize_speech_wav_data_url(
    archive_root: &Path,
    text: &str,
    voice_id: Option<&str>,
) -> Result<Option<String>, String> {
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Ok(None);
    }
    if let (Some(piper_bin), Some(model_path)) =
        (find_piper_binary(archive_root), find_piper_voice(archive_root, voice_id))
    {
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_tts_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut piper_cmd = Command::new(&piper_bin);
        apply_plugin_library_paths(&mut piper_cmd, archive_root);
        let mut child = piper_cmd
            .arg("--model")
            .arg(&model_path)
            .arg("--output_file")
            .arg(&tmp_wav)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not launch Piper TTS: {}", e))?;

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(clean_text.as_bytes());
        }
        let status = child
            .wait()
            .map_err(|e| format!("Piper TTS failed: {}", e))?;
        if status.success() && tmp_wav.is_file() {
            let wav_bytes = fs::read(&tmp_wav).unwrap_or_default();
            let _ = fs::remove_file(&tmp_wav);
            if !wav_bytes.is_empty() {
                return Ok(Some(format!(
                    "data:audio/wav;base64,{}",
                    base64_encode(&wav_bytes)
                )));
            }
        }
        let _ = fs::remove_file(&tmp_wav);
    }

    synthesize_prosody_speech_wav_data_url(archive_root, clean_text, voice_id, None, "neutral", None)
        .map(|opt| opt.map(|(url, _)| url))
}

fn find_whisper_binary(archive_root: &Path) -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &["whisper-cli.exe", "whisper-cpp.exe", "whisper.exe"]
    } else {
        &["whisper-cli", "whisper-cpp", "whisper"]
    };
    let plugin_bin_dir = plugin_root(archive_root).join("bin");
    for exe in candidates {
        let p = plugin_bin_dir.join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for exe in candidates {
                let p = dir.join(exe);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn find_whisper_model(archive_root: &Path) -> Option<PathBuf> {
    let stt_dir = plugin_root(archive_root).join("models").join("stt");
    let entries = fs::read_dir(&stt_dir).ok()?;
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
        if is_appledouble_or_hidden(&name) {
            continue;
        }
        if name.ends_with(".bin") || name.ends_with(".onnx") {
            return Some(p);
        }
    }
    None
}

fn find_named_binary(archive_root: &Path, names: &[&str]) -> Option<PathBuf> {
    let bin_dir = plugin_root(archive_root).join("bin");
    for exe in names {
        let p = bin_dir.join(exe);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for exe in names {
                let p = dir.join(exe);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn find_file_recursive(dir: &Path, max_depth: usize, pred: &impl Fn(&str) -> bool) -> Option<PathBuf> {
    if max_depth == 0 {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_file() {
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_appledouble_or_hidden(&name) {
                continue;
            }
            if pred(&name) {
                return Some(p);
            }
        } else if p.is_dir() {
            let dname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !is_appledouble_or_hidden(dname) {
                subdirs.push(p);
            }
        }
    }
    for sd in subdirs {
        if let Some(found) = find_file_recursive(&sd, max_depth - 1, pred) {
            return Some(found);
        }
    }
    None
}

fn optimal_inference_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 3).clamp(1, 3))
        .unwrap_or(2)
}

fn optimal_stt_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| (n.get() / 2).clamp(2, 6))
        .unwrap_or(2)
}

fn background_stt_threads() -> usize {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    if cores <= 4 {
        1
    } else {
        2
    }
}

/// True when any local Whisper STT runtime (`sherpa-onnx-offline` bundle or `whisper-cli` + model)
/// is installed and ready to run offline.
pub fn has_local_stt_installed(archive_root: &Path) -> bool {
    find_sherpa_stt_bundle(archive_root).is_some()
        || (find_whisper_binary(archive_root).is_some() && find_whisper_model(archive_root).is_some())
}

fn prepend_env_path(cmd: &mut Command, var: &str, dirs: &[PathBuf]) {
    let sep = if cfg!(windows) { ";" } else { ":" };
    let mut parts: Vec<String> = dirs
        .iter()
        .filter(|d| d.is_dir())
        .map(|d| d.to_string_lossy().to_string())
        .collect();
    if parts.is_empty() {
        return;
    }
    if let Some(existing) = std::env::var_os(var) {
        let ex_str = existing.to_string_lossy();
        if !ex_str.is_empty() {
            parts.push(ex_str.to_string());
        }
    }
    cmd.env(var, parts.join(sep));
}

fn apply_plugin_library_paths(cmd: &mut Command, archive_root: &Path) {
    let root = plugin_root(archive_root);
    let dirs = [root.join("lib"), root.join("bin")];
    #[cfg(target_os = "linux")]
    prepend_env_path(cmd, "LD_LIBRARY_PATH", &dirs);
    #[cfg(target_os = "macos")]
    {
        prepend_env_path(cmd, "DYLD_LIBRARY_PATH", &dirs);
        prepend_env_path(cmd, "DYLD_FALLBACK_LIBRARY_PATH", &dirs);
    }
    #[cfg(target_os = "windows")]
    prepend_env_path(cmd, "PATH", &dirs);
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let _ = (cmd, dirs, prepend_env_path);
}

fn whisper_tier_rank(name: &str) -> (u8, Option<&'static str>) {
    let low = name.to_ascii_lowercase();
    if low.contains("turbo") || low.contains("large") {
        (4, Some("turbo"))
    } else if low.contains("small") {
        (3, Some("small"))
    } else if low.contains("base") {
        (2, Some("base"))
    } else if low.contains("tiny") {
        (1, Some("tiny"))
    } else {
        (0, None)
    }
}

fn select_whisper_onnx_pair_in_dir(dir: &Path, prefer_fp32: bool) -> Option<(PathBuf, PathBuf)> {
    let int8_enc =
        find_file_recursive(dir, 3, &|n| n.contains("encoder") && n.ends_with(".int8.onnx"));
    let int8_dec =
        find_file_recursive(dir, 3, &|n| n.contains("decoder") && n.ends_with(".int8.onnx"));
    let int8_pair = match (int8_enc, int8_dec) {
        (Some(e), Some(dec)) => Some((e, dec)),
        _ => None,
    };

    let fp32_enc = find_file_recursive(dir, 3, &|n| {
        n.contains("encoder") && n.ends_with(".onnx") && !n.ends_with(".int8.onnx")
    });
    let fp32_dec = find_file_recursive(dir, 3, &|n| {
        n.contains("decoder") && n.ends_with(".onnx") && !n.ends_with(".int8.onnx")
    });
    let fp32_pair = match (fp32_enc, fp32_dec) {
        (Some(e), Some(dec)) => {
            let ename = e
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let weights_ok = if ename.contains("turbo") {
                e.with_extension("weights").is_file() || dir.join("turbo-encoder.weights").is_file()
            } else {
                true
            };
            weights_ok.then_some((e, dec))
        }
        _ => None,
    };

    if prefer_fp32 {
        fp32_pair.or(int8_pair)
    } else {
        int8_pair.or(fp32_pair)
    }
}

fn find_sherpa_stt_bundle_with_tier(
    archive_root: &Path,
) -> Option<(PathBuf, PathBuf, PathBuf, PathBuf, Option<String>)> {
    let names: &[&str] = if cfg!(windows) {
        &["sherpa-onnx-offline.exe"]
    } else {
        &["sherpa-onnx-offline"]
    };
    let bin = find_named_binary(archive_root, names)?;
    let stt_dir = plugin_root(archive_root).join("models").join("stt");
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(&stt_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                dirs.push(p);
            }
        }
    }
    dirs.sort_by_key(|d| {
        let name = d.file_name().and_then(|s| s.to_str()).unwrap_or("");
        std::cmp::Reverse(whisper_tier_rank(name).0)
    });
    dirs.push(stt_dir);

    let prefer_fp32 = detect_total_ram_bytes() >= 10 * 1024 * 1024 * 1024;
    for d in dirs {
        let Some((encoder, decoder)) = select_whisper_onnx_pair_in_dir(&d, prefer_fp32) else {
            continue;
        };
        let Some(tokens) = find_file_recursive(&d, 3, &|n| n.ends_with("tokens.txt")) else {
            continue;
        };
        let dir_name = d.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let tier = whisper_tier_rank(dir_name)
            .1
            .or_else(|| {
                let enc_name = encoder.file_name().and_then(|s| s.to_str()).unwrap_or("");
                whisper_tier_rank(enc_name).1
            })
            .map(String::from);
        return Some((bin, encoder, decoder, tokens, tier));
    }
    None
}

fn find_sherpa_stt_bundle(archive_root: &Path) -> Option<(PathBuf, PathBuf, PathBuf, PathBuf)> {
    let (bin, enc, dec, tok, _) = find_sherpa_stt_bundle_with_tier(archive_root)?;
    Some((bin, enc, dec, tok))
}

fn detect_installed_whisper_tier(archive_root: &Path) -> Option<String> {
    if let Some((_, _, _, _, tier)) = find_sherpa_stt_bundle_with_tier(archive_root) {
        if tier.is_some() {
            return tier;
        }
    }
    find_whisper_model(archive_root).and_then(|p| {
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        whisper_tier_rank(name).1.map(String::from)
    })
}

fn find_sherpa_tts_bundle(
    archive_root: &Path,
    voice_id: Option<&str>,
) -> Option<(PathBuf, PathBuf, PathBuf, Option<PathBuf>, String)> {
    find_sherpa_tts_bundle_with_style(archive_root, voice_id, None)
}

fn find_sherpa_tts_bundle_with_style(
    archive_root: &Path,
    voice_id: Option<&str>,
    voice_style: Option<&str>,
) -> Option<(PathBuf, PathBuf, PathBuf, Option<PathBuf>, String)> {
    let bin = find_compatible_sherpa_tts_binary(archive_root)?;
    let voices_dir = plugin_root(archive_root).join("models").join("voices");
    let req = voice_id.map(|s| s.trim()).unwrap_or("");
    let norm_style = normalize_voice_style(voice_style);

    let entries = fs::read_dir(&voices_dir).ok()?;
    let mut dirs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            dirs.push(p);
        }
    }
    if req.is_empty() && norm_style.is_none() {
        dirs.sort_by_key(|d| {
            let name = d.file_name().and_then(|s| s.to_str()).unwrap_or("");
            std::cmp::Reverse((voice_tier_rank(name), path_mtime_secs(d), name.to_ascii_lowercase()))
        });
        dirs.push(voices_dir.clone());
    } else {
        dirs.sort_by_key(|d| {
            let name = d.file_name().and_then(|s| s.to_str()).unwrap_or("");
            std::cmp::Reverse((
                voice_matches_request_and_style(name, req, norm_style),
                voice_tier_rank(name),
                path_mtime_secs(d),
                name.to_ascii_lowercase(),
            ))
        });
    }

    for d in dirs {
        let dir_name = d.file_name().and_then(|s| s.to_str()).unwrap_or("");
        let Some(model) = find_file_recursive(&d, 2, &is_voice_onnx_name) else {
            continue;
        };
        if !req.is_empty() || norm_style.is_some() {
            let model_name = model.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !voice_matches_request_and_style(dir_name, req, norm_style)
                && !voice_matches_request_and_style(model_name, req, norm_style)
            {
                continue;
            }
        }
        let Some(tokens) = find_file_recursive(&d, 2, &|n| n == "tokens.txt" || n.ends_with("tokens.txt")) else {
            continue;
        };
        let data_dir = model
            .parent()
            .map(|p| p.join("espeak-ng-data"))
            .filter(|p| p.is_dir())
            .or_else(|| {
                let dd = d.join("espeak-ng-data");
                dd.is_dir().then_some(dd)
            });
        let raw_stem = model
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("piper");
        let label = if (raw_stem.eq_ignore_ascii_case("model")
            || raw_stem.eq_ignore_ascii_case("model.int8"))
            && d != voices_dir
            && !dir_name.is_empty()
        {
            dir_name.to_string()
        } else {
            raw_stem.to_string()
        };
        return Some((bin, model, tokens, data_dir, label));
    }

    // Also allow a matching flat voice model directly inside `models/voices/` (depth 1).
    if !req.is_empty() || norm_style.is_some() {
        let tokens = find_file_recursive(&voices_dir, 1, &|n| n == "tokens.txt" || n.ends_with("tokens.txt"))?;
        let ok_entries = fs::read_dir(&voices_dir).ok()?;
        for entry in ok_entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if is_voice_onnx_name(&fname.to_ascii_lowercase())
                && voice_matches_request_and_style(fname, req, norm_style)
            {
                let data_dir = voices_dir.join("espeak-ng-data");
                let label = p.file_stem().and_then(|s| s.to_str()).unwrap_or("piper").to_string();
                return Some((
                    bin,
                    p,
                    tokens,
                    if data_dir.is_dir() { Some(data_dir) } else { None },
                    label,
                ));
            }
        }
    }
    None
}

/// Remove common non-speech Whisper hallucination markers (e.g. `[BLANK_AUDIO]`, `(Musik)`,
/// `[Silence]`) case-insensitively and collapse whitespace. Returns `""` if only silence/punctuation remains.
pub fn strip_whisper_silence_markers(raw: &str) -> String {
    const MARKERS: &[&str] = &[
        "[blank_audio]",
        "(blank audio)",
        "[silence]",
        "(silence)",
        "[music]",
        "(music)",
        "[musik]",
        "(musik)",
        "[inaudible]",
        "(inaudible)",
        "[sound]",
        "(sound)",
        "[applause]",
        "(applause)",
    ];
    let mut s = raw.to_string();
    loop {
        let low = s.to_ascii_lowercase();
        let mut removed = false;
        for marker in MARKERS {
            if let Some(pos) = low.find(marker) {
                s.replace_range(pos..pos + marker.len(), " ");
                removed = true;
                break;
            }
        }
        if !removed {
            break;
        }
    }
    let collapsed = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if !collapsed.chars().any(|c| c.is_alphanumeric()) {
        String::new()
    } else {
        collapsed
    }
}

/// Extract the final spoken transcript from `sherpa-onnx-offline` stdout/stderr output,
/// resilient to preceding debug/config lines that also contain `{ ... }` braces.
pub fn extract_sherpa_stt_text(merged: &str) -> Option<String> {
    // Prefer single-line JSON printed last (standard sherpa-onnx-offline output format).
    for line in merged.lines().rev() {
        if let (Some(start), Some(end)) = (line.find('{'), line.rfind('}')) {
            if end > start {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&line[start..=end]) {
                    if let Some(tx) = val.get("text").and_then(|v| v.as_str()) {
                        let clean = strip_whisper_silence_markers(tx);
                        if !clean.is_empty() {
                            return Some(clean);
                        }
                    }
                }
            }
        }
    }

    // Fallback for multi-line JSON objects emitted at the end of stdout/stderr.
    let end = merged.rfind('}')?;
    for (start, _) in merged[..=end].rmatch_indices('{') {
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(&merged[start..=end]) {
            if let Some(tx) = val.get("text").and_then(|v| v.as_str()) {
                let clean = strip_whisper_silence_markers(tx);
                if !clean.is_empty() {
                    return Some(clean);
                }
            }
        }
    }
    None
}

fn fold_vocab_token(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars().flat_map(|c| c.to_lowercase()) {
        match ch {
            'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' => out.push('a'),
            'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' => out.push('o'),
            'ü' | 'ù' | 'ú' | 'û' => out.push('u'),
            'ß' => out.push_str("ss"),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'í' | 'ì' | 'î' | 'ï' => out.push('i'),
            'ñ' => out.push('n'),
            'ç' => out.push('c'),
            _ => out.push(ch),
        }
    }
    out
}

fn initial_sound_class(c: char) -> char {
    match c {
        'b' | 'p' | 'v' | 'f' | 'w' => 'b',
        'd' | 't' => 'd',
        'g' | 'k' | 'c' => 'g',
        's' | 'z' => 's',
        other => other,
    }
}

fn phonetic_skeleton(word: &str) -> String {
    let mut folded = fold_vocab_token(word);
    // Collapse multi-letter sibilant/palatal/affricate clusters before single-char folding so
    // `"Brötchen"` (`-tchen`) and `"Polchen"` (`-chen`) share the same skeleton `"blxm"`.
    for (pat, rep) in [
        ("tzsch", "x"),
        ("tsch", "x"),
        ("dsch", "x"),
        ("tch", "x"),
        ("sch", "x"),
        ("ch", "x"),
        ("sh", "x"),
        ("ck", "g"),
        ("tz", "s"),
        ("ph", "b"),
        ("th", "d"),
        ("dt", "d"),
    ] {
        if folded.contains(pat) {
            folded = folded.replace(pat, rep);
        }
    }
    let mut out = String::new();
    let mut prev = '\0';
    for (i, ch) in folded.chars().enumerate() {
        if !ch.is_ascii_alphabetic() {
            continue;
        }
        // Drop silent 'h' after consonant and interior vowels (lightweight Soundex-like key).
        if i > 0 && (ch == 'h' || matches!(ch, 'a' | 'e' | 'i' | 'o' | 'u' | 'y')) {
            continue;
        }
        let mapped = match ch {
            'p' | 'v' | 'f' | 'w' => 'b',
            't' => 'd',
            'k' | 'c' | 'q' => 'g',
            'z' => 's',
            'n' => 'm',
            'r' | 'l' => 'l',
            'x' => 'x',
            other => other,
        };
        if mapped != prev {
            out.push(mapped);
            prev = mapped;
        }
    }
    out
}

fn levenshtein_distance(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() {
        return bc.len();
    }
    if bc.is_empty() {
        return ac.len();
    }
    let mut prev: Vec<usize> = (0..=bc.len()).collect();
    let mut curr = vec![0usize; bc.len() + 1];
    for (i, &ca) in ac.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in bc.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bc.len()]
}

/// Conservatively snap near-homophone mishearings inside **Conversations** toward active
/// scenario vocabulary hints (character names, concept words, and spoken shortcuts like `Ctrl+R`).
/// NEVER call this in Pronunciation Trainer so acoustic mispronunciations are never masked.
pub fn apply_conversation_vocab_hints(transcript: &str, vocab_hints: &[String]) -> String {
    if transcript.trim().is_empty() || vocab_hints.is_empty() {
        return transcript.to_string();
    }

    let mut result = transcript.to_string();

    // 1. Expand spoken shortcut phrases ONLY when the target shortcut exists in `vocab_hints`.
    for hint in vocab_hints {
        let trimmed = hint.trim();
        let Some((mod_raw, key_raw)) = trimmed.split_once('+') else {
            continue;
        };
        let mod_low = mod_raw.trim().to_ascii_lowercase();
        let key_low = key_raw.trim().to_ascii_lowercase();
        if key_low.len() != 1 {
            continue;
        }
        let mod_words: &[&str] = match mod_low.as_str() {
            "ctrl" | "control" => &["control", "ctrl"],
            "shift" => &["shift"],
            "alt" => &["alt", "option"],
            _ => continue,
        };
        let key_homophones: Vec<String> = match key_low.as_str() {
            "r" => vec!["r".into(), "our".into(), "are".into()],
            "b" => vec!["b".into(), "be".into(), "bee".into()],
            "c" => vec!["c".into(), "see".into(), "sea".into()],
            "i" => vec!["i".into(), "eye".into()],
            "s" => vec!["s".into(), "es".into()],
            "a" => vec!["a".into(), "eh".into()],
            other => vec![other.to_string()],
        };
        let canonical = format!("{}+{}", mod_raw.trim(), key_raw.trim().to_ascii_uppercase());
        for mw in mod_words {
            for kw in &key_homophones {
                let needle = format!("{mw} {kw}");
                let low = result.to_ascii_lowercase();
                if let Some(pos) = low.find(&needle) {
                    let end = pos + needle.len();
                    let left_ok = pos == 0
                        || !result[..pos]
                            .chars()
                            .next_back()
                            .is_some_and(|c| c.is_alphanumeric());
                    let right_ok = end == result.len()
                        || !result[end..]
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_alphanumeric());
                    if left_ok && right_ok {
                        result.replace_range(pos..end, &canonical);
                    }
                }
            }
        }
    }

    // 2. Collect unique alphabetic hint words (>= 4 chars).
    let mut hint_words: Vec<String> = Vec::new();
    for raw in vocab_hints {
        for part in raw.split(|c: char| !c.is_alphabetic()) {
            let clean = part.trim();
            if clean.chars().count() >= 4
                && !hint_words.iter().any(|h| h.eq_ignore_ascii_case(clean))
            {
                hint_words.push(clean.to_string());
            }
        }
    }
    if hint_words.is_empty() {
        return result;
    }

    let hint_meta: Vec<(String, String, String, char)> = hint_words
        .iter()
        .map(|h| {
            let folded = fold_vocab_token(h);
            let skel = phonetic_skeleton(h);
            let init = folded.chars().next().map(initial_sound_class).unwrap_or('\0');
            (h.clone(), folded, skel, init)
        })
        .collect();

    // 3. Grammar-safe German polite-request modal disambiguation:
    //    When `"möchte"` is in active scenario hints, rewrite misheard `"müsste"`/`"musste"`/`"möste"`
    //    ONLY inside ordering phrases (never obligation clauses like `"Ich müsste jetzt gehen"`).
    let snapped_tokens: Vec<String> = {
        let mut toks: Vec<String> = result.split(' ').map(String::from).collect();
        if let Some((mochte_hint, _, _, _)) = hint_meta
            .iter()
            .find(|(_, hf, _, _)| hf == "mochte")
        {
            let plain_words: Vec<String> = toks
                .iter()
                .map(|t| {
                    t.trim_matches(|c: char| !c.is_alphabetic())
                        .to_lowercase()
                })
                .collect();
            const OBLIGATION_INFINITIVES: &[&str] = &[
                "gehen", "fahren", "machen", "arbeiten", "lernen", "schlafen", "fragen",
                "wissen", "sehen", "sagen", "zahlen", "bezahlen",
            ];
            let has_obligation_inf = plain_words
                .iter()
                .any(|w| OBLIGATION_INFINITIVES.contains(&w.as_str()));
            if !has_obligation_inf {
                let has_polite_cue = plain_words
                    .iter()
                    .any(|w| matches!(w.as_str(), "bitte" | "gern" | "gerne"));
                const ORDER_QUANTIFIERS: &[&str] = &[
                    "ein", "eine", "einen", "zwei", "drei", "vier", "fünf", "etwas",
                ];
                for i in 0..toks.len() {
                    let core_low = plain_words[i].as_str();
                    if !matches!(core_low, "müsste" | "musste" | "möste") {
                        continue;
                    }
                    let ich_before = i > 0 && plain_words[i - 1] == "ich";
                    let quant_after = i + 1 < plain_words.len()
                        && ORDER_QUANTIFIERS.contains(&plain_words[i + 1].as_str());
                    if has_polite_cue || (ich_before && quant_after) {
                        let tok = &toks[i];
                        let lead_len = tok
                            .find(|c: char| c.is_alphabetic())
                            .unwrap_or(tok.len());
                        let tail_start = tok
                            .rfind(|c: char| c.is_alphabetic())
                            .map(|idx| idx + tok[idx..].chars().next().map_or(0, char::len_utf8))
                            .unwrap_or(lead_len);
                        let prefix = &tok[..lead_len];
                        let core = &tok[lead_len..tail_start];
                        let suffix = &tok[tail_start..];
                        let is_cap = core.chars().next().is_some_and(|c| c.is_uppercase());
                        let rep = if is_cap {
                            let mut chars = mochte_hint.chars();
                            match chars.next() {
                                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                                None => mochte_hint.clone(),
                            }
                        } else {
                            mochte_hint.to_lowercase()
                        };
                        toks[i] = format!("{prefix}{rep}{suffix}");
                    }
                }
            }
        }

        // 4. Snap close word tokens while preserving surrounding punctuation.
        toks.into_iter()
            .map(|tok| {
                let lead_len = tok
                    .find(|c: char| c.is_alphabetic())
                    .unwrap_or(tok.len());
                let tail_start = tok
                    .rfind(|c: char| c.is_alphabetic())
                    .map(|idx| idx + tok[idx..].chars().next().map_or(0, char::len_utf8))
                    .unwrap_or(lead_len);
                if tail_start <= lead_len {
                    return tok;
                }
                let prefix = &tok[..lead_len];
                let core = &tok[lead_len..tail_start];
                let suffix = &tok[tail_start..];
                if core.chars().count() < 4 || !core.chars().all(|c| c.is_alphabetic()) {
                    return tok;
                }
                let core_folded = fold_vocab_token(core);
                if hint_meta.iter().any(|(_, hf, _, _)| hf == &core_folded) {
                    return tok;
                }
                let core_skel = phonetic_skeleton(core);
                let core_init = core_folded
                    .chars()
                    .next()
                    .map(initial_sound_class)
                    .unwrap_or('\0');
                let core_len = core_folded.chars().count();

                let mut best: Option<(f32, &str)> = None;
                for (orig, hf, hskel, hinit) in &hint_meta {
                    if *hinit != core_init {
                        continue;
                    }
                    let hlen = hf.chars().count();
                    if core_len.abs_diff(hlen) > 2 {
                        continue;
                    }
                    let max_len = core_len.max(hlen).max(1) as f32;
                    let dist = levenshtein_distance(&core_folded, hf);
                    let sim = 1.0 - (dist as f32 / max_len);
                    let exact_skel = !core_skel.is_empty() && &core_skel == hskel && sim >= 0.58;
                    if (exact_skel || sim >= 0.75) && best.is_none_or(|(bs, _)| sim > bs) {
                        best = Some((sim, orig.as_str()));
                    }
                }
                if let Some((_, replacement)) = best {
                    format!("{prefix}{replacement}{suffix}")
                } else {
                    tok
                }
            })
            .collect()
    };

    snapped_tokens.join(" ")
}

static STT_WARMUP_ACTIVE: AtomicBool = AtomicBool::new(false);
static STT_LAST_WARMUP: OnceLock<Mutex<Option<(PathBuf, Instant)>>> = OnceLock::new();
static COREML_PROVIDER_CACHE: OnceLock<Mutex<HashMap<PathBuf, &'static str>>> = OnceLock::new();

fn stt_last_warmup_slot() -> &'static Mutex<Option<(PathBuf, Instant)>> {
    STT_LAST_WARMUP.get_or_init(|| Mutex::new(None))
}

fn coreml_provider_cache() -> &'static Mutex<HashMap<PathBuf, &'static str>> {
    COREML_PROVIDER_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cached_sherpa_provider(encoder: &Path) -> Option<&'static str> {
    coreml_provider_cache()
        .lock()
        .ok()
        .and_then(|map| map.get(encoder).copied())
}

fn warm_file_os_cache(path: &Path) {
    use std::io::Read;
    let Ok(mut file) = fs::File::open(path) else {
        return;
    };
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match file.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

#[cfg(target_os = "macos")]
fn probe_coreml_provider_for_encoder(
    archive_root: &Path,
    sherpa_bin: &Path,
    encoder: &Path,
    decoder: &Path,
    tokens: &Path,
) -> &'static str {
    let ename = encoder
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    // Quantized `.int8.onnx` graphs tend to thrash between CPU & CoreML partitions.
    if ename.ends_with(".int8.onnx") {
        return "cpu";
    }
    let tmp_wav = std::env::temp_dir().join(format!(
        "anamnesis_coreml_probe_{}_{}.wav",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let silent = vec![0.0f32; 8_000]; // 0.5 s @ 16 kHz
    let wav_bytes = anamnesis_core::prosody::encode_wav_mono_i16(16_000, &silent);
    if fs::write(&tmp_wav, wav_bytes).is_err() {
        return "cpu";
    }

    let run_once = |provider: &str| -> Option<Duration> {
        let mut cmd = Command::new(sherpa_bin);
        apply_plugin_library_paths(&mut cmd, archive_root);
        cmd.arg(format!("--whisper-encoder={}", encoder.display()))
            .arg(format!("--whisper-decoder={}", decoder.display()))
            .arg(format!("--tokens={}", tokens.display()))
            .arg(format!("--num-threads={}", optimal_stt_threads()))
            .arg(format!("--provider={provider}"))
            .arg("--whisper-tail-paddings=800")
            .arg("--whisper-task=transcribe")
            .arg(&tmp_wav)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let start = Instant::now();
        let status = cmd.status().ok()?;
        status.success().then_some(start.elapsed())
    };

    let cpu_time = run_once("cpu");
    // Run one throwaway warmup pass before timing CoreML so ANE compilation isn't penalized.
    let coreml_warm = run_once("coreml");
    let coreml_time = if coreml_warm.is_some() {
        run_once("coreml")
    } else {
        None
    };
    let _ = fs::remove_file(&tmp_wav);

    match (cpu_time, coreml_time) {
        (Some(cpu_d), Some(cml_d)) if cml_d + Duration::from_millis(20) < cpu_d => "coreml",
        _ => "cpu",
    }
}

/// Pre-warm active Whisper STT weights into the OS page cache (0 permanent app heap)
/// and, on macOS for non-int8 ONNX encoders, probe once whether `--provider=coreml` beats CPU.
pub fn start_stt_warmup_background(archive_root: PathBuf) {
    if STT_WARMUP_ACTIVE
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }

    struct WarmupGuard;
    impl Drop for WarmupGuard {
        fn drop(&mut self) {
            STT_WARMUP_ACTIVE.store(false, Ordering::SeqCst);
        }
    }

    std::thread::spawn(move || {
        let _guard = WarmupGuard;
        if let Some((sherpa_bin, encoder, decoder, tokens)) = find_sherpa_stt_bundle(&archive_root) {
            let recently_warmed = stt_last_warmup_slot()
                .lock()
                .ok()
                .and_then(|slot| {
                    slot.as_ref().map(|(prev_path, when)| {
                        prev_path == &encoder && when.elapsed() < Duration::from_secs(600)
                    })
                })
                .unwrap_or(false);
            if recently_warmed && cached_sherpa_provider(&encoder).is_some() {
                return;
            }

            warm_file_os_cache(&sherpa_bin);
            warm_file_os_cache(&encoder);
            let weights_sibling = encoder.with_extension("weights");
            if weights_sibling.is_file() {
                warm_file_os_cache(&weights_sibling);
            }
            warm_file_os_cache(&decoder);
            warm_file_os_cache(&tokens);

            #[cfg(target_os = "macos")]
            {
                if cached_sherpa_provider(&encoder).is_none() {
                    let chosen = probe_coreml_provider_for_encoder(
                        &archive_root,
                        &sherpa_bin,
                        &encoder,
                        &decoder,
                        &tokens,
                    );
                    if let Ok(mut map) = coreml_provider_cache().lock() {
                        map.insert(encoder.clone(), chosen);
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                if let Ok(mut map) = coreml_provider_cache().lock() {
                    map.insert(encoder.clone(), "cpu");
                }
            }

            if let Ok(mut slot) = stt_last_warmup_slot().lock() {
                *slot = Some((encoder, Instant::now()));
            }
        } else if let Some(model_path) = find_whisper_model(&archive_root) {
            let recently_warmed = stt_last_warmup_slot()
                .lock()
                .ok()
                .and_then(|slot| {
                    slot.as_ref().map(|(prev_path, when)| {
                        prev_path == &model_path && when.elapsed() < Duration::from_secs(600)
                    })
                })
                .unwrap_or(false);
            if recently_warmed {
                return;
            }
            warm_file_os_cache(&model_path);
            if let Ok(mut slot) = stt_last_warmup_slot().lock() {
                *slot = Some((model_path, Instant::now()));
            }
        }
    });
}

/// Transcribe mono WAV bytes locally using `whisper-cli` OR `sherpa-onnx-offline`
/// inside `<archive_root>/plugins/org.anamnesis.runtime.onnx/` (or `PATH`).
/// Returns `Ok(None)` cleanly when local STT is not installed so callers can fall back.
pub fn transcribe_speech_wav_bytes(
    archive_root: &Path,
    wav_bytes: &[u8],
    language_iso: &str,
) -> Result<Option<String>, String> {
    transcribe_speech_wav_bytes_with_prompt(archive_root, wav_bytes, language_iso, None)
}

/// Same as `transcribe_speech_wav_bytes`, with an optional domain prompt hint (used strictly
/// in **Conversations** to bias proper nouns & technical terms; never in Pronunciation Trainer).
pub fn transcribe_speech_wav_bytes_with_prompt(
    archive_root: &Path,
    wav_bytes: &[u8],
    language_iso: &str,
    prompt_hint: Option<&str>,
) -> Result<Option<String>, String> {
    transcribe_speech_wav_bytes_with_options(archive_root, wav_bytes, language_iso, prompt_hint, None)
}

/// Low-priority background STT entry point used by `media_worker.rs` (`1–2` threads so the UI
/// and interactive voice flows remain smooth and cool).
pub fn transcribe_speech_wav_bytes_background(
    archive_root: &Path,
    wav_bytes: &[u8],
    language_iso: &str,
) -> Result<Option<String>, String> {
    transcribe_speech_wav_bytes_with_options(
        archive_root,
        wav_bytes,
        language_iso,
        None,
        Some(background_stt_threads()),
    )
}

fn transcribe_speech_wav_bytes_with_options(
    archive_root: &Path,
    wav_bytes: &[u8],
    language_iso: &str,
    prompt_hint: Option<&str>,
    max_threads: Option<usize>,
) -> Result<Option<String>, String> {
    let thread_count = max_threads.unwrap_or_else(optimal_stt_threads);
    if wav_bytes.is_empty() {
        return Ok(None);
    }
    // Anti-alias resample any incoming WAV (e.g. 44.1/48 kHz browser fallback) to 16 kHz,
    // then condition for Whisper (DC/rumble filter, consonant clarity, speech-RMS leveling, pad).
    let conditioned_buf: Vec<u8>;
    let effective_wav = match anamnesis_core::prosody::decode_wav_mono_f32(wav_bytes) {
        Ok((sr, samples)) if !samples.is_empty() && sr > 0 => {
            let resampled = crate::native_audio::resample_mono_to_16khz(&samples, sr);
            let (cond, _) = crate::native_audio::condition_mic_samples_for_speech(
                &resampled,
                crate::native_audio::TARGET_STT_SAMPLE_RATE,
            );
            if !cond.is_empty() {
                conditioned_buf = anamnesis_core::prosody::encode_wav_mono_i16(
                    crate::native_audio::TARGET_STT_SAMPLE_RATE,
                    &cond,
                );
                conditioned_buf.as_slice()
            } else {
                wav_bytes
            }
        }
        _ => wav_bytes,
    };

    let clean_lang = language_iso.trim().to_ascii_lowercase();
    let lang_arg = if clean_lang.is_empty() || clean_lang == "auto" {
        "auto".to_string()
    } else {
        clean_lang
            .split(['-', '_'])
            .next()
            .unwrap_or("auto")
            .to_string()
    };

    // 1. Try `whisper-cli` when installed.
    if let (Some(whisper_bin), Some(model_path)) =
        (find_whisper_binary(archive_root), find_whisper_model(archive_root))
    {
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_stt_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::write(&tmp_wav, effective_wav)
            .map_err(|e| format!("Could not write temporary WAV: {}", e))?;

        let mut whisper_cmd = Command::new(&whisper_bin);
        apply_plugin_library_paths(&mut whisper_cmd, archive_root);
        whisper_cmd
            .arg("-m")
            .arg(&model_path)
            .arg("-l")
            .arg(&lang_arg)
            .arg("-t")
            .arg(thread_count.to_string())
            .arg("-f")
            .arg(&tmp_wav)
            .arg("-nt")
            .arg("-np");
        if let Some(hint) = prompt_hint.map(str::trim).filter(|s| !s.is_empty()) {
            whisper_cmd.arg("--prompt").arg(hint);
        }
        let output = whisper_cmd
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let _ = fs::remove_file(&tmp_wav);

        let output = output.map_err(|e| format!("Could not launch local Whisper STT: {}", e))?;
        if output.status.success() {
            let raw = String::from_utf8_lossy(&output.stdout);
            let raw_joined = raw
                .lines()
                .map(|line| {
                    let trimmed = line.trim();
                    if trimmed.starts_with('[') {
                        if let Some(end) = trimmed.find(']') {
                            return trimmed[end + 1..].trim();
                        }
                    }
                    trimmed
                })
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let cleaned = strip_whisper_silence_markers(&raw_joined);
            if !cleaned.is_empty() {
                return Ok(Some(cleaned));
            }
        }
    }

    // 2. Try `sherpa-onnx-offline` Whisper ONNX bundle when installed.
    if let Some((sherpa_bin, encoder, decoder, tokens)) = find_sherpa_stt_bundle(archive_root) {
        repair_macos_macho_permissions_and_rpath(archive_root, false);
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_sherpa_stt_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::write(&tmp_wav, effective_wav)
            .map_err(|e| format!("Could not write temporary WAV: {}", e))?;

        let provider = match cached_sherpa_provider(&encoder) {
            Some(p) => p,
            None => {
                start_stt_warmup_background(archive_root.to_path_buf());
                "cpu"
            }
        };

        let mut cmd = Command::new(&sherpa_bin);
        apply_plugin_library_paths(&mut cmd, archive_root);
        cmd.arg(format!("--whisper-encoder={}", encoder.display()))
            .arg(format!("--whisper-decoder={}", decoder.display()))
            .arg(format!("--tokens={}", tokens.display()))
            .arg(format!("--num-threads={thread_count}"))
            .arg(format!("--provider={provider}"))
            .arg("--whisper-tail-paddings=800")
            .arg("--whisper-task=transcribe");
        if lang_arg != "auto" {
            cmd.arg(format!("--whisper-language={lang_arg}"));
        }
        cmd.arg(&tmp_wav).stdin(Stdio::null());
        let output = cmd.output();
        let _ = fs::remove_file(&tmp_wav);

        if let Ok(out) = output {
            if out.status.success() {
                let merged = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                if let Some(clean) = extract_sherpa_stt_text(&merged) {
                    return Ok(Some(clean));
                }
            }
        }
    }

    Ok(None)
}

/// Choose a Kokoro speaker ID and name for `(is_multi_lang, lang_iso, style, character_seed)`.
/// Standard voice dropdown requests (`character_seed == None`) return the flagship speaker
/// (`af_heart`, `am_michael`, `zf_xiaobei`, `zm_yunjian`); named characters hash deterministically
/// across the pool so each companion gets a distinct voice.
fn select_kokoro_speaker(
    is_multi_lang: bool,
    lang_iso: &str,
    style: Option<&str>,
    character_seed: Option<&str>,
) -> (u32, &'static str) {
    let iso = normalize_language_iso(lang_iso);
    let st = normalize_voice_style(style).unwrap_or("fem");
    let pool: &[(u32, &'static str)] = if is_multi_lang {
        match (iso.as_str(), st) {
            ("zh", "masc") => &[(49, "zm_yunjian"), (50, "zm_yunxi"), (52, "zm_yunyang")],
            ("zh", _) => &[(45, "zf_xiaobei"), (47, "zf_xiaoxiao"), (48, "zf_xiaoyi")],
            (_, "masc") => &[
                (16, "am_michael"),
                (11, "am_adam"),
                (15, "am_liam"),
                (13, "am_eric"),
                (26, "bm_george"),
                (24, "bm_daniel"),
            ],
            _ => &[
                (3, "af_heart"),
                (2, "af_bella"),
                (7, "af_nova"),
                (21, "bf_emma"),
                (9, "af_sarah"),
                (10, "af_sky"),
            ],
        }
    } else if st == "masc" {
        &[(6, "am_michael"), (5, "am_adam"), (9, "bm_george"), (10, "bm_lewis")]
    } else {
        &[(1, "af_bella"), (3, "af_sarah"), (4, "af_sky"), (7, "bf_emma"), (2, "af_nicole")]
    };
    let idx = match character_seed.map(str::trim).filter(|s| !s.is_empty()) {
        None => 0,
        Some(seed) => {
            let mut h = 5381u64;
            for b in seed.to_ascii_lowercase().bytes() {
                h = h.wrapping_mul(33).wrapping_add(b as u64);
            }
            (h as usize) % pool.len()
        }
    };
    pool[idx]
}

fn german_int_to_words(n: u32) -> Option<String> {
    const ONES: &[&str] = &[
        "null", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun", "zehn",
        "elf", "zwölf", "dreizehn", "vierzehn", "fünfzehn", "sechzehn", "siebzehn", "achtzehn",
        "neunzehn", "zwanzig",
    ];
    if n <= 20 {
        return Some(ONES[n as usize].to_string());
    }
    if n == 100 {
        return Some("hundert".to_string());
    }
    if n > 100 {
        return None;
    }
    const TENS: &[&str] = &[
        "", "", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig",
        "neunzig",
    ];
    let t = (n / 10) as usize;
    let o = (n % 10) as usize;
    if o == 0 {
        Some(TENS[t].to_string())
    } else {
        let unit = if o == 1 { "ein" } else { ONES[o] };
        Some(format!("{unit}und{}", TENS[t]))
    }
}

/// Normalize text for character-based Coqui VITS bundles (like `vits-coqui-de-css10`) that have
/// no `espeak-ng-data` frontend: expand standalone `0..=100` integers, clean typographic quotes,
/// and match `tokens.txt` case / `ß` coverage.
fn normalize_text_for_character_vits(text: &str, tokens_path: &Path, lang_iso: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '„' | '“' | '”' | '«' | '»' | '‘' | '’' | '"' => cleaned.push(' '),
            '—' | '–' => cleaned.push_str(", "),
            _ => cleaned.push(ch),
        }
    }
    let iso = normalize_language_iso(lang_iso);
    let words: Vec<String> = cleaned
        .split_whitespace()
        .map(|w| {
            let lead_len = w.find(|c: char| c.is_alphanumeric()).unwrap_or(w.len());
            let tail_start = w
                .rfind(|c: char| c.is_alphanumeric())
                .map(|idx| idx + w[idx..].chars().next().map_or(0, char::len_utf8))
                .unwrap_or(lead_len);
            if tail_start > lead_len {
                let prefix = &w[..lead_len];
                let core = &w[lead_len..tail_start];
                let suffix = &w[tail_start..];
                if core.bytes().all(|b| b.is_ascii_digit()) {
                    if let Ok(n) = core.parse::<u32>() {
                        if iso == "de" {
                            if let Some(spelled) = german_int_to_words(n) {
                                return format!("{prefix}{spelled}{suffix}");
                            }
                        }
                    }
                }
            }
            w.to_string()
        })
        .collect();
    let mut out = words.join(" ");

    if let Ok(tok_raw) = fs::read_to_string(tokens_path) {
        let mut has_lower_a = false;
        let mut has_upper_a = false;
        let mut has_eszett = false;
        for line in tok_raw.lines() {
            if let Some(sym) = line.split_whitespace().next() {
                if sym == "a" {
                    has_lower_a = true;
                } else if sym == "A" {
                    has_upper_a = true;
                } else if sym == "ß" {
                    has_eszett = true;
                }
            }
        }
        if has_lower_a && !has_upper_a {
            out = out.to_lowercase();
        }
        if !has_eszett {
            out = out.replace('ß', "ss");
        }
    }
    out
}

fn extract_clean_curve_from_wav(wav_bytes: &[u8]) -> Option<anamnesis_core::prosody::ProsodyCurve> {
    anamnesis_core::prosody::decode_wav_mono_f32(wav_bytes)
        .ok()
        .map(|(sr, samples)| anamnesis_core::prosody::extract_prosody_curve(&samples, sr, 15))
        .filter(|c| c.f0_hz.iter().any(|&f| f > 0.0))
}

/// Synthesize clean, unwarped neural TTS speech (`Kokoro-82M`, `Coqui VITS`, or `Piper VITS`)
/// and return `(wav_data_url, engine_label, extracted_prosody_curve)`.
/// Neural waveforms are NEVER passed through the delay-line pitch warper so vocal tone stays crisp.
pub fn synthesize_neural_tts_with_curve(
    archive_root: &Path,
    text: &str,
    voice_id: Option<&str>,
    focus: &str,
    voice_style: Option<&str>,
    character_seed: Option<&str>,
) -> Result<Option<(String, String, Option<anamnesis_core::prosody::ProsodyCurve>)>, String> {
    let spoken = anamnesis_core::prosody::strip_prosody_stage_notes(text);
    if spoken.is_empty() {
        return Ok(None);
    }

    let (length_scale, noise_scale, noise_w) = match focus {
        "vowel_length" => ("1.16", "0.50", "0.65"),
        "intonation" | "stress" | "melody" => ("1.03", "0.55", "0.68"),
        _ => ("1.0", "0.58", "0.70"),
    };
    let norm_style = normalize_voice_style(voice_style);

    // Resolve `"auto"` / empty requests cleanly to the inferred text language (or any installed voice).
    let normalized_req = voice_id.map(|s| s.trim()).unwrap_or("");
    let inferred_lang_buf: String;
    let effective_voice_id: Option<&str> =
        if normalized_req.is_empty() || normalized_req.eq_ignore_ascii_case("auto") {
            let inferred = infer_text_language_iso(&spoken);
            if find_sherpa_tts_bundle_with_style(archive_root, Some(&inferred), norm_style).is_some()
                || find_piper_voice_with_style(archive_root, Some(&inferred), norm_style).is_some()
            {
                inferred_lang_buf = inferred;
                Some(inferred_lang_buf.as_str())
            } else {
                None
            }
        } else {
            Some(normalized_req)
        };
    let lang_iso_for_norm = effective_voice_id
        .map(normalize_language_iso)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| infer_text_language_iso(&spoken).to_string());

    // 1. Try `sherpa-onnx-offline-tts` FIRST when a higher-rank bundle (e.g. Kokoro or Coqui CSS10)
    //    or any matching sherpa bundle is installed.
    if let Some((tts_bin, model, tokens, data_dir, vlabel)) =
        find_sherpa_tts_bundle_with_style(archive_root, effective_voice_id, norm_style)
    {
        repair_macos_macho_permissions_and_rpath(archive_root, false);
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_sherpa_tts_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut cmd = Command::new(&tts_bin);
        apply_plugin_library_paths(&mut cmd, archive_root);

        let bundle_dir = model.parent().unwrap_or_else(|| Path::new("."));
        let is_kokoro = is_kokoro_bundle_name(&vlabel)
            || bundle_dir.join("voices.bin").is_file();

        let (synth_text, engine_label) = if is_kokoro {
            let voices_bin = bundle_dir.join("voices.bin");
            let vlabel_low = vlabel.to_ascii_lowercase();
            let is_multi = vlabel_low.contains("multi-lang") || vlabel_low.contains("multi_lang");
            let (sid, spk_name) =
                select_kokoro_speaker(is_multi, &lang_iso_for_norm, norm_style, character_seed);
            let k_len_scale = if focus == "vowel_length" { "1.14" } else { "1.0" };
            cmd.arg(format!("--kokoro-model={}", model.display()))
                .arg(format!("--kokoro-voices={}", voices_bin.display()))
                .arg(format!("--kokoro-tokens={}", tokens.display()))
                .arg(format!("--kokoro-length-scale={k_len_scale}"))
                .arg(format!("--sid={sid}"))
                .arg(format!("--num-threads={}", optimal_inference_threads()))
                .arg(format!("--output-filename={}", tmp_wav.display()));
            if let Some(dd) = data_dir {
                cmd.arg(format!("--kokoro-data-dir={}", dd.display()));
            }
            let dict_dir = bundle_dir.join("dict");
            if dict_dir.is_dir() {
                cmd.arg(format!("--kokoro-dict-dir={}", dict_dir.display()));
            }
            let mut lexicons: Vec<String> = Vec::new();
            for lex_name in ["lexicon-us-en.txt", "lexicon-gb-en.txt", "lexicon-zh.txt"] {
                let lp = bundle_dir.join(lex_name);
                if lp.is_file() {
                    lexicons.push(lp.to_string_lossy().to_string());
                }
            }
            if !lexicons.is_empty() {
                cmd.arg(format!("--kokoro-lexicon={}", lexicons.join(",")));
            }
            let reg_tag = match norm_style {
                Some("fem") => " (Feminine)",
                Some("masc") => " (Masculine)",
                _ => "",
            };
            (spoken.clone(), format!("Kokoro-82M{reg_tag} · {spk_name}"))
        } else {
            let vits_text = if data_dir.is_none() {
                normalize_text_for_character_vits(&spoken, &tokens, &lang_iso_for_norm)
            } else {
                spoken.clone()
            };
            cmd.arg(format!("--vits-model={}", model.display()))
                .arg(format!("--vits-tokens={}", tokens.display()))
                .arg(format!("--vits-length-scale={length_scale}"))
                .arg(format!("--vits-noise-scale={noise_scale}"))
                .arg(format!("--vits-noise-scale-w={noise_w}"))
                .arg(format!("--num-threads={}", optimal_inference_threads()))
                .arg(format!("--output-filename={}", tmp_wav.display()));
            if let Some(dd) = data_dir {
                cmd.arg(format!("--vits-data-dir={}", dd.display()));
            } else {
                let lex_file = bundle_dir.join("lexicon.txt");
                if lex_file.is_file() {
                    cmd.arg(format!("--vits-lexicon={}", lex_file.display()));
                }
            }
            let reg_tag = match classify_voice_register(&vlabel) {
                Some("fem") => " (Feminine)",
                Some("masc") => " (Masculine)",
                _ => "",
            };
            (vits_text, format!("Neural Voice{reg_tag} · {vlabel}"))
        };

        cmd.arg(&synth_text).stdin(Stdio::null());
        match cmd.output() {
            Ok(out) if out.status.success() && tmp_wav.is_file() => {
                let raw_wav = fs::read(&tmp_wav).unwrap_or_default();
                let _ = fs::remove_file(&tmp_wav);
                if !raw_wav.is_empty() {
                    let extracted = extract_clean_curve_from_wav(&raw_wav);
                    return Ok(Some((
                        format!("data:audio/wav;base64,{}", base64_encode(&raw_wav)),
                        engine_label,
                        extracted,
                    )));
                }
            }
            Ok(out) => {
                let err_txt = String::from_utf8_lossy(&out.stderr);
                eprintln!(
                    "[anamnesis-tts] sherpa-onnx-offline-tts exited {:?}: {}",
                    out.status.code(),
                    err_txt.trim()
                );
            }
            Err(e) => {
                eprintln!("[anamnesis-tts] Failed launching sherpa-onnx-offline-tts: {e}");
            }
        }
        let _ = fs::remove_file(&tmp_wav);
    }

    // 2. Fall back to standalone `piper` binary when installed.
    if let (Some(piper_bin), Some(model_path)) = (
        find_piper_binary(archive_root),
        find_piper_voice_with_style(archive_root, effective_voice_id, norm_style),
    ) {
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_prosody_tts_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let mut piper_cmd = Command::new(&piper_bin);
        apply_plugin_library_paths(&mut piper_cmd, archive_root);
        let mut child = piper_cmd
            .arg("--model")
            .arg(&model_path)
            .arg("--length_scale")
            .arg(length_scale)
            .arg("--noise_scale")
            .arg(noise_scale)
            .arg("--noise_w")
            .arg(noise_w)
            .arg("--output_file")
            .arg(&tmp_wav)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Could not launch Piper TTS: {}", e))?;

        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(spoken.as_bytes());
        }
        let status = child
            .wait()
            .map_err(|e| format!("Piper TTS failed: {}", e))?;
        if status.success() && tmp_wav.is_file() {
            let raw_wav = fs::read(&tmp_wav).unwrap_or_default();
            let _ = fs::remove_file(&tmp_wav);
            if !raw_wav.is_empty() {
                let extracted = extract_clean_curve_from_wav(&raw_wav);
                let vname = model_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("piper");
                let reg_tag = match classify_voice_register(vname) {
                    Some("fem") => " (Feminine)",
                    Some("masc") => " (Masculine)",
                    _ => "",
                };
                return Ok(Some((
                    format!("data:audio/wav;base64,{}", base64_encode(&raw_wav)),
                    format!("Neural Voice{reg_tag} · Piper ({vname})"),
                    extracted,
                )));
            }
        }
        let _ = fs::remove_file(&tmp_wav);
    }

    Ok(None)
}

/// Synthesize a clean neural TTS clip using local `sherpa-onnx-offline-tts` (`Kokoro`/`Coqui`/`Piper`)
/// or standalone `piper`. Kept for backwards compatibility with callers expecting `(wav_data_url, label)`.
pub fn synthesize_prosody_speech_wav_data_url(
    archive_root: &Path,
    text: &str,
    voice_id: Option<&str>,
    _reference_curve: Option<&anamnesis_core::prosody::ProsodyCurve>,
    focus: &str,
    voice_style: Option<&str>,
) -> Result<Option<(String, String)>, String> {
    Ok(synthesize_neural_tts_with_curve(
        archive_root,
        text,
        voice_id,
        focus,
        voice_style,
        None,
    )?
    .map(|(url, label, _)| (url, label)))
}

async fn download_single_file_atomic(
    client: &reqwest::Client,
    url: &str,
    dest_file: &Path,
    max_bytes: u64,
    label: &str,
    stage_prefix: &str,
    pct_range: (u8, u8),
) -> Result<(), String> {
    if dest_file.is_file() && fs::metadata(dest_file).is_ok_and(|m| m.len() > 1024) {
        return Ok(());
    }
    if let Some(parent) = dest_file.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed creating {}: {e}", parent.display()))?;
    }
    let (pct_start, pct_end) = pct_range;
    update_download_progress(|p| {
        p.active = true;
        p.stage = format!("{stage_prefix} · Downloading {label}…");
        p.percent = pct_start;
        p.downloaded_mb = 0.0;
        p.total_mb = None;
        p.speed_mbps = 0.0;
        p.error = None;
    });

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Could not download {label}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{label} download failed with HTTP {}.", resp.status()));
    }
    let total_bytes = resp.content_length();
    let part_path = dest_file.with_extension(format!(
        "{}.part",
        dest_file
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("bin")
    ));
    let file =
        fs::File::create(&part_path).map_err(|e| format!("Could not stage {label}: {e}"))?;
    let mut writer = std::io::BufWriter::new(file);
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let dl_span = pct_end.saturating_sub(pct_start).max(1) as f32;

    let mut chunk_iter_count = 0usize;
    loop {
        let next_chunk = tokio::time::timeout(Duration::from_secs(45), resp.chunk())
            .await
            .map_err(|_| {
                let _ = fs::remove_file(&part_path);
                format!("{label} download stalled for 45s — check your connection and try again.")
            })?
            .map_err(|e| {
                let _ = fs::remove_file(&part_path);
                format!("Could not read {label} stream: {e}")
            })?;
        let Some(chunk) = next_chunk else {
            break;
        };
        chunk_iter_count += 1;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > max_bytes {
            let _ = fs::remove_file(&part_path);
            return Err(format!("{label} exceeded safety download size limit."));
        }
        if let Err(e) = writer.write_all(&chunk) {
            let _ = fs::remove_file(&part_path);
            return Err(format!("Could not write {label}: {e}"));
        }
        if chunk_iter_count == 1
            || chunk_iter_count.is_multiple_of(4)
            || downloaded == total_bytes.unwrap_or(0)
        {
            let elapsed = started.elapsed().as_secs_f32().max(0.05);
            let dl_mb = downloaded as f32 / (1024.0 * 1024.0);
            let speed = dl_mb / elapsed;
            let tot_mb = total_bytes.map(|t| t as f32 / (1024.0 * 1024.0));
            let frac = total_bytes
                .filter(|&t| t > 0)
                .map(|t| (downloaded as f32 / t as f32).clamp(0.0, 1.0))
                .unwrap_or(0.5);
            let pct = (pct_start as f32 + frac * dl_span).round() as u8;
            update_download_progress(|p| {
                p.percent = pct.min(pct_end);
                p.downloaded_mb = (dl_mb * 10.0).round() / 10.0;
                p.total_mb = tot_mb.map(|m| (m * 10.0).round() / 10.0);
                p.speed_mbps = (speed * 10.0).round() / 10.0;
            });
        }
    }
    let _ = writer.flush();
    drop(writer);
    fs::rename(&part_path, dest_file).map_err(|e| {
        let _ = fs::remove_file(&part_path);
        format!("Could not finalize {label}: {e}")
    })
}

async fn download_and_extract_tar_bz2(
    client: &reqwest::Client,
    url: &str,
    dest_dir: &Path,
    max_bytes: u64,
    label: &str,
    stage_prefix: &str,
    pct_range: (u8, u8),
) -> Result<(), String> {
    let (pct_start, pct_end) = pct_range;
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed creating {}: {e}", dest_dir.display()))?;
    update_download_progress(|p| {
        p.active = true;
        p.stage = format!("{stage_prefix} · Downloading {label}…");
        p.percent = pct_start;
        p.downloaded_mb = 0.0;
        p.total_mb = None;
        p.speed_mbps = 0.0;
        p.error = None;
    });

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Could not download {label}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{label} download failed with HTTP {}.", resp.status()));
    }
    let total_bytes = resp.content_length();
    let tmp_archive = std::env::temp_dir().join(format!(
        "anamnesis_pack_{}_{}.tar.bz2",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let file =
        fs::File::create(&tmp_archive).map_err(|e| format!("Could not stage {label}: {e}"))?;
    let mut writer = std::io::BufWriter::new(file);
    let mut downloaded: u64 = 0;
    let started = Instant::now();
    let dl_span = pct_end.saturating_sub(pct_start).saturating_sub(4).max(1) as f32;

    let mut chunk_iter_count = 0usize;
    loop {
        let next_chunk = tokio::time::timeout(Duration::from_secs(45), resp.chunk())
            .await
            .map_err(|_| {
                let _ = fs::remove_file(&tmp_archive);
                format!("{label} download stalled for 45s — check your connection and try again.")
            })?
            .map_err(|e| {
                let _ = fs::remove_file(&tmp_archive);
                format!("Could not read {label} stream: {e}")
            })?;
        let Some(chunk) = next_chunk else {
            break;
        };
        chunk_iter_count += 1;
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > max_bytes {
            let _ = fs::remove_file(&tmp_archive);
            return Err(format!("{label} exceeded safety download size limit."));
        }
        if let Err(e) = writer.write_all(&chunk) {
            let _ = fs::remove_file(&tmp_archive);
            return Err(format!("Could not write {label}: {e}"));
        }
        if chunk_iter_count == 1
            || chunk_iter_count.is_multiple_of(2)
            || downloaded == total_bytes.unwrap_or(0)
        {
            let elapsed = started.elapsed().as_secs_f32().max(0.05);
            let dl_mb = downloaded as f32 / (1024.0 * 1024.0);
            let speed = dl_mb / elapsed;
            let tot_mb = total_bytes.map(|t| t as f32 / (1024.0 * 1024.0));
            let frac = total_bytes
                .filter(|&t| t > 0)
                .map(|t| (downloaded as f32 / t as f32).clamp(0.0, 1.0))
                .unwrap_or(0.5);
            let pct = (pct_start as f32 + frac * dl_span).round() as u8;
            update_download_progress(|p| {
                p.percent = pct.min(pct_end.saturating_sub(2));
                p.downloaded_mb = (dl_mb * 10.0).round() / 10.0;
                p.total_mb = tot_mb.map(|m| (m * 10.0).round() / 10.0);
                p.speed_mbps = (speed * 10.0).round() / 10.0;
            });
        }
    }
    let _ = writer.flush();
    drop(writer);

    update_download_progress(|p| {
        p.stage = format!("{stage_prefix} · Extracting {label}…");
        p.percent = pct_end.saturating_sub(2);
        p.speed_mbps = 0.0;
    });

    let tmp_clone = tmp_archive.clone();
    let dest_clone = dest_dir.to_path_buf();
    let status = tokio::task::spawn_blocking(move || {
        Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-xjf")
            .arg(&tmp_clone)
            .arg("-C")
            .arg(&dest_clone)
            .status()
    })
    .await
    .map_err(|e| format!("Extraction task failed for {label}: {e}"))?;
    let _ = fs::remove_file(&tmp_archive);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("Failed extracting {label} (tar exit {s}).")),
        Err(e) => Err(format!("Could not invoke system `tar` for {label}: {e}")),
    }
}

/// Select the best prebuilt `sherpa-onnx` CLI archive for `(os, arch)`.
/// Prefers `-shared` (~22 MB) over `-static` (~170 MB!) for fast downloads and extraction,
/// excludes mobile/GPU/WASM builds, and falls back cleanly from `windows/aarch64` -> `windows/x64`.
#[allow(dead_code)]
pub fn select_sherpa_release_asset_name<'a>(
    asset_names: &[&'a str],
    os: &str,
    arch: &str,
) -> Option<&'a str> {
    let os_key = match os {
        "macos" => "osx",
        "linux" => "linux",
        "windows" => "win",
        other => other,
    };
    let arch_key = match arch {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };

    let pick = |target_os: &str, target_arch: &str| -> Option<&'a str> {
        let needle_os = format!("-{target_os}-");
        let mut best: Option<(u8, &'a str)> = None;
        for &name in asset_names {
            let low = name.to_ascii_lowercase();
            if !low.ends_with(".tar.bz2")
                || !low.contains(&needle_os)
                || low.contains("no-tts")
                || low.contains("debug")
                || low.contains("rknn")
                || low.contains("axera")
                || low.contains("axcl")
                || low.contains("spacemit")
                || low.contains("onnxruntime-")
                || low.contains("-v2.")
                || low.contains("jni")
                || low.contains("apk")
                || low.contains("ios")
                || low.contains("wasm")
                || low.contains("cuda")
                || low.contains("gpu")
            {
                continue;
            }
            if !(low.contains(target_arch) || low.contains("universal")) {
                continue;
            }
            let rank = if low.contains("shared") {
                2
            } else if low.contains("static") {
                1
            } else {
                0
            };
            if best.is_none_or(|(br, _)| rank > br) {
                best = Some((rank, name));
            }
        }
        best.map(|(_, name)| name)
    };

    pick(os_key, arch_key).or_else(|| {
        if os_key == "win" && arch_key == "arm64" {
            pick("win", "x64")
        } else {
            None
        }
    })
}

/// Return ordered consented open Piper VITS voice pack candidates for `(language_iso, tier_label, voice_style)`.
/// When `voice_style` is `Some("fem")` or `Some("masc")`, returns only verified single-speaker packs
/// matching that vocal register (or `None` when none exists upstream).
pub fn voice_pack_candidates_for_language_and_style(
    language_iso: &str,
    tier_label: &str,
    voice_style: Option<&str>,
) -> Option<Vec<&'static str>> {
    let Some(style) = normalize_voice_style(voice_style) else {
        return voice_pack_candidates_for_language(language_iso, tier_label);
    };
    let iso = normalize_language_iso(language_iso);
    let voices = match (style, iso.as_str()) {
        ("fem", "de") => match tier_label {
            "tiny" => vec![
                "vits-piper-de_DE-kerstin-low",
                "vits-piper-de_DE-ramona-low",
            ],
            _ => vec![
                "vits-coqui-de-css10",
                "vits-piper-de_DE-kerstin-low",
                "vits-piper-de_DE-ramona-low",
            ],
        },
        ("fem", "en") => match tier_label {
            "tiny" => vec![
                "vits-piper-en_US-lessac-low",
                "vits-piper-en_US-amy-low",
            ],
            "small" | "turbo" => vec![
                "kokoro-multi-lang-v1_0",
                "kokoro-int8-multi-lang-v1_0",
                "kokoro-en-v0_19",
                "kokoro-int8-en-v0_19",
                "vits-piper-en_US-lessac-high",
                "vits-piper-en_US-lessac-medium",
            ],
            _ => vec![
                "kokoro-int8-multi-lang-v1_0",
                "kokoro-int8-en-v0_19",
                "vits-piper-en_US-lessac-medium",
                "vits-piper-en_US-amy-medium",
            ],
        },
        ("fem", "es") => vec![
            "vits-piper-es_AR-daniela-high",
            "vits-piper-es_MX-claude-high",
        ],
        ("fem", "fr") => match tier_label {
            "tiny" => vec![
                "vits-piper-fr_FR-siwis-low",
                "vits-piper-fr_FR-siwis-medium",
            ],
            _ => vec![
                "vits-piper-fr_FR-siwis-medium",
                "vits-piper-fr_FR-siwis-low",
            ],
        },
        ("fem", "it") => vec!["vits-piper-it_IT-paola-medium"],
        ("fem", "nl") => vec![
            "vits-piper-nl_BE-nathalie-medium",
            "vits-piper-nl_BE-nathalie-x_low",
        ],
        ("fem", "ru") => vec!["vits-piper-ru_RU-irina-medium"],
        ("fem", "zh") => match tier_label {
            "tiny" => vec![
                "vits-piper-zh_CN-huayan-medium",
                "vits-piper-zh_CN-xiao_ya-medium",
            ],
            "small" | "turbo" => vec![
                "kokoro-multi-lang-v1_0",
                "kokoro-int8-multi-lang-v1_0",
                "vits-piper-zh_CN-huayan-medium",
                "vits-piper-zh_CN-xiao_ya-medium",
            ],
            _ => vec![
                "kokoro-int8-multi-lang-v1_0",
                "vits-piper-zh_CN-huayan-medium",
                "vits-piper-zh_CN-xiao_ya-medium",
            ],
        },
        ("fem", "pl") => vec![
            "vits-piper-pl_PL-gosia-medium",
            "vits-piper-pl_PL-zenski_wg_glos-medium",
            "vits-piper-pl_PL-justyna_wg_glos-medium",
        ],
        ("fem", "uk") => vec!["vits-piper-uk_UA-lada-x_low"],
        ("fem", "sv") => vec![
            "vits-piper-sv_SE-alma-medium",
            "vits-piper-sv_SE-lisa-medium",
        ],
        ("masc", "de") => match tier_label {
            "tiny" => vec![
                "vits-piper-de_DE-thorsten-low",
                "vits-piper-de_DE-thorsten-medium",
            ],
            _ => vec![
                "vits-piper-de_DE-thorsten-high",
                "vits-piper-de_DE-thorsten-medium",
                "vits-piper-de_DE-thorsten_emotional-medium",
                "vits-piper-de_DE-thorsten-low",
            ],
        },
        ("masc", "en") => match tier_label {
            "tiny" => vec![
                "vits-piper-en_US-ryan-low",
                "vits-piper-en_US-danny-low",
            ],
            "small" | "turbo" => vec![
                "kokoro-multi-lang-v1_0",
                "kokoro-int8-multi-lang-v1_0",
                "kokoro-en-v0_19",
                "kokoro-int8-en-v0_19",
                "vits-piper-en_US-ryan-high",
                "vits-piper-en_US-ryan-medium",
            ],
            _ => vec![
                "kokoro-int8-multi-lang-v1_0",
                "kokoro-int8-en-v0_19",
                "vits-piper-en_US-ryan-medium",
                "vits-piper-en_US-joe-medium",
            ],
        },
        ("masc", "es") => vec![
            "vits-piper-es_ES-davefx-medium",
            "vits-piper-es_MX-ald-medium",
        ],
        ("masc", "fr") => vec![
            "vits-piper-fr_FR-tom-medium",
            "vits-piper-fr_FR-gilles-low",
        ],
        ("masc", "it") => vec!["vits-piper-it_IT-riccardo-x_low"],
        ("masc", "pt") => vec![
            "vits-piper-pt_BR-faber-medium",
            "vits-piper-pt_BR-cadu-medium",
            "vits-piper-pt_BR-edresson-low",
        ],
        ("masc", "nl") => vec![
            "vits-piper-nl_NL-pim-medium",
            "vits-piper-nl_NL-ronnie-medium",
            "vits-piper-nl_NL-alex-medium",
        ],
        ("masc", "ru") => vec![
            "vits-piper-ru_RU-dmitri-medium",
            "vits-piper-ru_RU-denis-medium",
            "vits-piper-ru_RU-ruslan-medium",
        ],
        ("masc", "zh") => match tier_label {
            "tiny" => vec!["vits-piper-zh_CN-chaowen-medium"],
            "small" | "turbo" => vec![
                "kokoro-multi-lang-v1_0",
                "kokoro-int8-multi-lang-v1_0",
                "vits-piper-zh_CN-chaowen-medium",
            ],
            _ => vec![
                "kokoro-int8-multi-lang-v1_0",
                "vits-piper-zh_CN-chaowen-medium",
            ],
        },
        ("masc", "pl") => vec![
            "vits-piper-pl_PL-meski_wg_glos-medium",
            "vits-piper-pl_PL-darkman-medium",
        ],
        ("masc", "sv") => vec!["vits-piper-sv_SE-nst-medium"],
        ("masc", "ar") => vec![
            "vits-piper-ar_JO-kareem-medium",
            "vits-piper-ar_JO-kareem-low",
        ],
        _ => return None,
    };
    Some(voices)
}

/// True when upstream `sherpa-onnx` provides a prebuilt voice pack for `(language_iso, voice_style)`.
pub fn has_prebuilt_voice_for_language_and_style(
    language_iso: &str,
    voice_style: Option<&str>,
) -> bool {
    voice_pack_candidates_for_language_and_style(language_iso, "base", voice_style).is_some()
}

/// Highest installed `voice_tier_rank` among complete bundles matching `(lang_iso, voice_style)`.
pub fn installed_voice_tier_rank(
    archive_root: &Path,
    lang_iso: &str,
    voice_style: Option<&str>,
) -> Option<u8> {
    let req_iso = normalize_language_iso(lang_iso);
    if req_iso.is_empty() {
        return None;
    }
    let norm_style = normalize_voice_style(voice_style);
    let voices_dir = plugin_root(archive_root).join("models").join("voices");
    let entries = fs::read_dir(&voices_dir).ok()?;
    let mut best: Option<u8> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if is_appledouble_or_hidden(name) {
            continue;
        }
        if p.is_dir() && voice_bundle_dir_complete(&p) {
            let model_name = find_file_recursive(&p, 2, &is_voice_onnx_name)
                .and_then(|mp| mp.file_name().and_then(|s| s.to_str()).map(String::from))
                .unwrap_or_default();
            let matches = voice_matches_request_and_style(name, &req_iso, norm_style)
                || (!model_name.is_empty()
                    && voice_matches_request_and_style(&model_name, &req_iso, norm_style));
            if matches {
                let rank = voice_tier_rank(name).max(voice_tier_rank(&model_name));
                best = Some(best.map_or(rank, |prev| prev.max(rank)));
            }
        } else if p.is_file()
            && is_voice_onnx_name(&name.to_ascii_lowercase())
            && voice_matches_request_and_style(name, &req_iso, norm_style)
        {
            let rank = voice_tier_rank(name);
            best = Some(best.map_or(rank, |prev| prev.max(rank)));
        }
    }
    best
}

/// Minimum acceptable `voice_tier_rank` for automatic background upgrades (Kokoro INT8 rank `4`
/// satisfies Kokoro FP32 rank `5` so auto-checks don't re-download 350 MB over a healthy 132 MB pack).
pub fn recommended_voice_min_rank(
    lang_iso: &str,
    tier_label: &str,
    voice_style: Option<&str>,
) -> u8 {
    let top_rank = voice_pack_candidates_for_language_and_style(lang_iso, tier_label, voice_style)
        .and_then(|v| v.first().copied())
        .map(voice_tier_rank)
        .unwrap_or(0);
    if top_rank >= 5 {
        4
    } else {
        top_rank
    }
}

/// True when the learner already has a complete installed voice for `(lang_iso, voice_style)`
/// that meets or exceeds the recommended quality rank for their hardware tier.
pub fn has_recommended_voice_for_language_and_style(
    archive_root: &Path,
    lang_iso: &str,
    voice_style: Option<&str>,
) -> bool {
    let (tier_label, _, _) = speech_pack_urls_for_tier(lang_iso, "auto");
    let min_rank = recommended_voice_min_rank(lang_iso, tier_label, voice_style);
    if min_rank == 0 {
        return has_installed_voice_for_language_and_style(archive_root, lang_iso, voice_style);
    }
    installed_voice_tier_rank(archive_root, lang_iso, voice_style)
        .is_some_and(|rank| rank >= min_rank)
}

/// Return ordered consented open Piper VITS voice pack folder candidates for a language ISO
/// and resolved Whisper/voice tier (`"tiny"` | `"base"` | `"small"`).
/// Returns `None` when no prebuilt Piper VITS pack is listed for that language.
pub fn voice_pack_candidates_for_language(
    language_iso: &str,
    tier_label: &str,
) -> Option<Vec<&'static str>> {
    let iso = normalize_language_iso(language_iso);
    let voices = match iso.as_str() {
        "en" => match tier_label {
            "tiny" => vec![
                "vits-piper-en_US-lessac-low",
                "vits-piper-en_US-lessac-medium",
            ],
            "small" | "turbo" => vec![
                "kokoro-multi-lang-v1_0",
                "kokoro-int8-multi-lang-v1_0",
                "kokoro-en-v0_19",
                "kokoro-int8-en-v0_19",
                "vits-piper-en_US-lessac-high",
                "vits-piper-en_US-lessac-medium",
            ],
            _ => vec![
                "kokoro-int8-multi-lang-v1_0",
                "kokoro-int8-en-v0_19",
                "vits-piper-en_US-lessac-medium",
                "vits-piper-en_US-lessac-low",
            ],
        },
        "de" => match tier_label {
            "tiny" => vec![
                "vits-piper-de_DE-thorsten-low",
                "vits-piper-de_DE-thorsten-medium",
            ],
            _ => vec![
                "vits-piper-de_DE-thorsten-high",
                "vits-piper-de_DE-thorsten-medium",
                "vits-piper-de_DE-thorsten_emotional-medium",
                "vits-piper-de_DE-thorsten-low",
            ],
        },
        "es" => vec![
            "vits-piper-es_ES-davefx-medium",
            "vits-piper-es_MX-ald-medium",
        ],
        "fr" => vec![
            "vits-piper-fr_FR-siwis-medium",
            "vits-piper-fr_FR-siwis-low",
        ],
        "it" => vec![
            "vits-piper-it_IT-paola-medium",
            "vits-piper-it_IT-riccardo-x_low",
        ],
        "pt" => vec![
            "vits-piper-pt_BR-faber-medium",
            "vits-piper-pt_BR-edresson-low",
        ],
        "nl" => vec![
            "vits-piper-nl_NL-mls-medium",
            "vits-piper-nl_BE-nathalie-medium",
        ],
        "ru" => vec!["vits-piper-ru_RU-irina-medium"],
        "zh" => match tier_label {
            "tiny" => vec!["vits-piper-zh_CN-huayan-medium"],
            "small" | "turbo" => vec![
                "kokoro-multi-lang-v1_0",
                "kokoro-int8-multi-lang-v1_0",
                "vits-piper-zh_CN-huayan-medium",
            ],
            _ => vec![
                "kokoro-int8-multi-lang-v1_0",
                "vits-piper-zh_CN-huayan-medium",
            ],
        },
        "pl" => vec!["vits-piper-pl_PL-gosia-medium"],
        "uk" => vec![
            "vits-piper-uk_UA-ukrainian_tts-medium",
            "vits-piper-uk_UA-lada-x_low",
        ],
        "sv" => vec!["vits-piper-sv_SE-nst-medium"],
        _ => return None,
    };
    Some(voices)
}

/// True when a prebuilt consented open Piper VITS neural voice pack exists in our catalog.
pub fn supports_neural_voice_language(language_iso: &str) -> bool {
    voice_pack_candidates_for_language(language_iso, "base").is_some()
}

/// Resolve `(tier_label, whisper_folder, ordered_voice_pack_candidates)` for a hardware tier.
/// Supports `"auto"` (detects RAM + CPU cores), `"light"`, `"balanced"`, and `"high"`.
pub fn speech_pack_urls_for_tier(
    language_iso: &str,
    quality_tier: &str,
) -> (&'static str, &'static str, Vec<&'static str>) {
    let tier_low = quality_tier.trim().to_ascii_lowercase();
    let effective = if tier_low.is_empty() || tier_low == "auto" {
        recommend_hardware_speech_tier().0
    } else {
        tier_low
    };
    let (tier_label, whisper_dir) = match effective.as_str() {
        "light" | "tiny" => ("tiny", "sherpa-onnx-whisper-tiny"),
        "turbo" | "large" => ("turbo", "sherpa-onnx-whisper-turbo"),
        "high" | "small" => ("small", "sherpa-onnx-whisper-small"),
        _ => ("base", "sherpa-onnx-whisper-base"),
    };
    let voices = voice_pack_candidates_for_language(language_iso, tier_label)
        .or_else(|| voice_pack_candidates_for_language("en", tier_label))
        .unwrap_or_else(|| vec!["vits-piper-en_US-lessac-medium"]);
    (tier_label, whisper_dir, voices)
}

fn copy_shared_libs_recursive(src: &Path, max_depth: usize, lib_dir: &Path, bin_dir: &Path) {
    if max_depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            copy_shared_libs_recursive(&p, max_depth - 1, lib_dir, bin_dir);
        } else if p.is_file() {
            let fname = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if is_appledouble_or_hidden(&fname) {
                continue;
            }
            let real_name = p.file_name().unwrap();
            if fname.ends_with(".dll") {
                let dst_b = bin_dir.join(real_name);
                let dst_l = lib_dir.join(real_name);
                let _ = fs::remove_file(&dst_b);
                let _ = fs::remove_file(&dst_l);
                let _ = fs::copy(&p, dst_b);
                let _ = fs::copy(&p, dst_l);
            } else if fname.ends_with(".dylib") || fname.contains(".so") {
                let dst_l = lib_dir.join(real_name);
                let _ = fs::remove_file(&dst_l);
                let _ = fs::copy(&p, dst_l);
            }
        }
    }
}

/// Pinned verified `sherpa-onnx` v1.12.23 CLI archives (last release series bundling built-in
/// `espeak-ng` so all `vits-piper-*` voice packs synthesize out of the box across every OS).
pub fn fallback_sherpa_cli_download_url(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("macos", _) => Some(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.23/sherpa-onnx-v1.12.23-osx-universal2-shared.tar.bz2",
        ),
        ("linux", "aarch64") => Some(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.23/sherpa-onnx-v1.12.23-linux-aarch64-shared-cpu.tar.bz2",
        ),
        ("linux", _) => Some(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.23/sherpa-onnx-v1.12.23-linux-x64-shared.tar.bz2",
        ),
        ("windows", "aarch64") => Some(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.23/sherpa-onnx-v1.12.23-win-arm64-shared-MD-Release.tar.bz2",
        ),
        ("windows", _) => Some(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.12.23/sherpa-onnx-v1.12.23-win-x64-shared.tar.bz2",
        ),
        _ => None,
    }
}

fn stt_bundle_dir_complete(dir: &Path) -> bool {
    dir.is_dir()
        && find_file_recursive(dir, 2, &|n| n.contains("encoder") && n.ends_with(".onnx")).is_some()
        && find_file_recursive(dir, 2, &|n| n.contains("decoder") && n.ends_with(".onnx")).is_some()
        && find_file_recursive(dir, 2, &|n| n.ends_with("tokens.txt")).is_some()
}

/// Ensure macOS Gatekeeper quarantine attributes are stripped, `@executable_path/../lib`
/// `LC_RPATH` is present, and downloaded Mach-O binaries & dylibs carry valid ad-hoc signatures
/// so Apple Silicon Hardened Runtime never kills `sherpa-onnx-offline-tts` silently.
fn repair_macos_macho_permissions_and_rpath(archive_root: &Path, force: bool) {
    #[cfg(target_os = "macos")]
    {
        let root = plugin_root(archive_root);
        let bin_dir = root.join("bin");
        let lib_dir = root.join("lib");
        let marker = bin_dir.join(".macos_signed_v2");
        if !force && marker.is_file() {
            return;
        }
        if !bin_dir.is_dir() {
            return;
        }
        let _ = Command::new("/usr/bin/xattr")
            .args(["-cr"])
            .arg(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();

        if let Ok(entries) = fs::read_dir(&lib_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.file_name()
                        .and_then(|s| s.to_str())
                        .is_some_and(|n| !is_appledouble_or_hidden(n) && n.ends_with(".dylib"))
                {
                    let _ = Command::new("/usr/bin/codesign")
                        .args(["--force", "--sign", "-"])
                        .arg(&p)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            }
        }
        for name in ["sherpa-onnx-offline", "sherpa-onnx-offline-tts"] {
            let bin = bin_dir.join(name);
            if bin.is_file() {
                let has_rpath = Command::new("/usr/bin/otool")
                    .args(["-l"])
                    .arg(&bin)
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                    .map(|o| {
                        String::from_utf8_lossy(&o.stdout).contains("@executable_path/../lib")
                    })
                    .unwrap_or(false);
                if !has_rpath {
                    let _ = Command::new("/usr/bin/install_name_tool")
                        .args(["-add_rpath", "@executable_path/../lib"])
                        .arg(&bin)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
                let _ = Command::new("/usr/bin/codesign")
                    .args(["--force", "--sign", "-"])
                    .arg(&bin)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        let _ = Command::new("/usr/bin/xattr")
            .args(["-cr"])
            .arg(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::write(marker, b"ok");
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (archive_root, force);
    }
}

fn voice_bundle_dir_complete(dir: &Path) -> bool {
    if !dir.is_dir()
        || find_file_recursive(dir, 2, &is_voice_onnx_name).is_none()
        || find_file_recursive(dir, 2, &|n| n == "tokens.txt" || n.ends_with("tokens.txt"))
            .is_none()
    {
        return false;
    }
    let dir_low = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if dir_low.contains("kokoro") {
        let has_voices = find_file_recursive(dir, 2, &|n| n == "voices.bin").is_some();
        let has_espeak = find_file_recursive(dir, 3, &|n| n == "phontab").is_some();
        let has_lex = if dir_low.contains("multi-lang") || dir_low.contains("multi_lang") {
            find_file_recursive(dir, 2, &|n| n == "lexicon-us-en.txt").is_some()
        } else {
            true
        };
        return has_voices && has_espeak && has_lex;
    }
    if dir_low.contains("piper") {
        return find_file_recursive(dir, 3, &|n| n == "phontab").is_some();
    }
    true
}

pub(crate) struct DownloadFlightGuard;

impl Drop for DownloadFlightGuard {
    fn drop(&mut self) {
        DOWNLOAD_IN_FLIGHT.store(false, Ordering::SeqCst);
        update_download_progress(|p| {
            if p.active {
                p.active = false;
                p.speed_mbps = 0.0;
                if p.error.is_none() {
                    p.error = Some(
                        "Speech pack installer was interrupted — click Install to retry."
                            .to_string(),
                    );
                }
            }
        });
    }
}

/// Immediately enqueue an offline speech pack install on a background task (returns in `< 1 ms`).
/// Returns `true` if a new background install started, or `false` if one was already active.
pub fn start_speech_models_install_background(
    archive_root: PathBuf,
    languages: Vec<String>,
    quality_tier: String,
) -> bool {
    start_speech_models_install_background_with_style(archive_root, languages, quality_tier, None)
}

/// Immediately enqueue an offline speech pack install with an optional register (`"fem"` | `"masc"`)
/// for the primary language (`languages[0]`), keeping all previously installed voices intact.
pub fn start_speech_models_install_background_with_style(
    archive_root: PathBuf,
    languages: Vec<String>,
    quality_tier: String,
    primary_voice_style: Option<String>,
) -> bool {
    if DOWNLOAD_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return false;
    }
    update_download_progress(|p| {
        p.active = true;
        p.stage = "Initializing background speech installer…".to_string();
        p.percent = 3;
        p.downloaded_mb = 0.0;
        p.total_mb = None;
        p.speed_mbps = 0.0;
        p.error = None;
    });
    tauri::async_runtime::spawn(async move {
        let _guard = DownloadFlightGuard;
        let result = fetch_and_install_speech_models_inner(
            &archive_root,
            &languages,
            &quality_tier,
            primary_voice_style.as_deref(),
        )
        .await;
        match result {
            Ok(status) => {
                if status.whisper_ready {
                    start_stt_warmup_background(archive_root.clone());
                }
                update_download_progress(|p| {
                    p.active = false;
                    p.percent = 100;
                    p.stage = status.last_message.clone();
                    p.speed_mbps = 0.0;
                    p.error = None;
                });
            }
            Err(err) => {
                update_download_progress(|p| {
                    p.active = false;
                    p.speed_mbps = 0.0;
                    p.error = Some(err);
                });
            }
        }
    });
    true
}

/// 1-click / background installer for offline neural speech (`sherpa-onnx` Whisper STT + Piper VITS TTS)
/// placed strictly inside `<archive_root>/plugins/org.anamnesis.runtime.onnx/`.
/// Installs the shared CLI and multilingual Whisper STT once, then additively installs a neural voice
/// pack for every requested language ISO without removing previously installed languages.
/// Single-flight guarded with an RAII drop guard so progress can never stick at 2%.
#[allow(dead_code)]
pub async fn fetch_and_install_speech_models_for_languages(
    archive_root: &Path,
    languages: &[String],
    quality_tier: &str,
) -> Result<OnnxRuntimeStatus, String> {
    if DOWNLOAD_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(inspect_onnx_runtime_status(
            archive_root,
            Some("Speech pack download is already running in the background.".to_string()),
        ));
    }
    let _guard = DownloadFlightGuard;
    let result =
        fetch_and_install_speech_models_inner(archive_root, languages, quality_tier, None).await;
    match &result {
        Ok(status) => {
            update_download_progress(|p| {
                p.active = false;
                p.percent = 100;
                p.stage = status.last_message.clone();
                p.speed_mbps = 0.0;
                p.error = None;
            });
        }
        Err(err) => {
            update_download_progress(|p| {
                p.active = false;
                p.speed_mbps = 0.0;
                p.error = Some(err.clone());
            });
        }
    }
    result
}

/// Convenience wrapper for installing or switching a single voice language alongside Whisper STT.
#[allow(dead_code)]
pub async fn fetch_and_install_speech_models(
    archive_root: &Path,
    language_iso: &str,
    quality_tier: &str,
) -> Result<OnnxRuntimeStatus, String> {
    fetch_and_install_speech_models_for_languages(
        archive_root,
        &[language_iso.to_string()],
        quality_tier,
    )
    .await
}

async fn fetch_and_install_speech_models_inner(
    archive_root: &Path,
    raw_languages: &[String],
    quality_tier: &str,
    primary_voice_style: Option<&str>,
) -> Result<OnnxRuntimeStatus, String> {
    let _ = install_catalog_plugin(archive_root, ONNX_PLUGIN_ID)?;
    let root = plugin_root(archive_root);
    let bin_dir = root.join("bin");
    let lib_dir = root.join("lib");
    let stt_dir = root.join("models").join("stt");
    let voices_dir = root.join("models").join("voices");

    let mut languages: Vec<String> = Vec::new();
    for raw in raw_languages {
        let iso = normalize_language_iso(raw);
        if !iso.is_empty() && !languages.contains(&iso) {
            languages.push(iso);
        }
    }
    if languages.is_empty() {
        languages.push("en".to_string());
    }

    let (tier_label, whisper_folder, _) = speech_pack_urls_for_tier(&languages[0], quality_tier);

    update_download_progress(|p| {
        p.active = true;
        p.stage = format!("Preparing Speech Pack ({tier_label})…");
        p.percent = 3;
        p.downloaded_mb = 0.0;
        p.total_mb = None;
        p.speed_mbps = 0.0;
        p.error = None;
    });

    // Build TLS client off the async executor so macOS trust-store loading never stalls UI threads.
    let client = tokio::task::spawn_blocking(|| {
        crate::ensure_rustls_crypto_provider();
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(45))
            .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
            .build()
    })
    .await
    .map_err(|e| format!("HTTPS client setup failed: {e}"))?
    .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;

    update_download_progress(|p| {
        p.stage = format!("Checking installed speech tools ({tier_label})…");
        p.percent = 5;
    });

    // 1. Ensure pinned `sherpa-onnx` v1.12.23 CLI (with built-in `espeak-ng` for Piper VITS)
    //    is installed locally, replacing any incompatible `sherpa-onnx >= v2.0.0` binary cleanly.
    let has_local_stt_bin = bin_dir.join("sherpa-onnx-offline").is_file()
        || bin_dir.join("sherpa-onnx-offline.exe").is_file();
    let local_tts_path = if cfg!(windows) {
        bin_dir.join("sherpa-onnx-offline-tts.exe")
    } else {
        bin_dir.join("sherpa-onnx-offline-tts")
    };
    let has_compat_local_tts = is_sherpa_tts_binary_espeak_compatible(&local_tts_path);
    if !has_local_stt_bin || !has_compat_local_tts {
        update_download_progress(|p| {
            p.stage = "1/3 · Installing sherpa-onnx v1.12.23 speech engine…".to_string();
            p.percent = 6;
        });

        let dl_url = fallback_sherpa_cli_download_url(std::env::consts::OS, std::env::consts::ARCH)
            .map(String::from)
            .ok_or_else(|| {
                format!(
                    "No prebuilt sherpa-onnx v1.12.23 CLI archive found for {}/{}.",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                )
            })?;

        let stage_dir = root.join("sherpa_stage");
        let _ = fs::remove_dir_all(&stage_dir);
        download_and_extract_tar_bz2(
            &client,
            &dl_url,
            &stage_dir,
            380 * 1024 * 1024,
            "sherpa-onnx CLI v1.12.23",
            "1/3",
            (7, 24),
        )
        .await?;

        // Clean stale dylibs/binaries before copying v1.12.23 so v2.0 libraries never mix with v1.12.
        let _ = fs::remove_dir_all(&lib_dir);
        for old_bin in [
            "sherpa-onnx-offline",
            "sherpa-onnx-offline.exe",
            "sherpa-onnx-offline-tts",
            "sherpa-onnx-offline-tts.exe",
            ".macos_signed_v2",
        ] {
            let _ = fs::remove_file(bin_dir.join(old_bin));
        }
        fs::create_dir_all(&bin_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&lib_dir).map_err(|e| e.to_string())?;

        for target_bin in [
            "sherpa-onnx-offline",
            "sherpa-onnx-offline.exe",
            "sherpa-onnx-offline-tts",
            "sherpa-onnx-offline-tts.exe",
        ] {
            if let Some(found) = find_file_recursive(&stage_dir, 4, &|n| n == target_bin) {
                let dest = bin_dir.join(found.file_name().unwrap());
                let _ = fs::remove_file(&dest);
                let _ = fs::copy(&found, &dest);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(m) = fs::metadata(&dest) {
                        let mut p = m.permissions();
                        p.set_mode(0o755);
                        let _ = fs::set_permissions(&dest, p);
                    }
                }
            }
        }
        copy_shared_libs_recursive(&stage_dir, 4, &lib_dir, &bin_dir);
        let _ = fs::remove_dir_all(&stage_dir);
        repair_macos_macho_permissions_and_rpath(archive_root, true);
    }

    // 2. Additively install consented open Piper VITS neural voice pack(s) FIRST so voices
    //    become playable in seconds before the larger Whisper STT model finishes downloading.
    let multi = languages.len() > 1;
    let total_langs = languages.len().max(1);
    let mut installed_any = false;
    let mut skipped_unsupported = Vec::new();
    let mut last_voice_err = String::new();

    for (idx, lang) in languages.iter().enumerate() {
        let req_style = if idx == 0 {
            normalize_voice_style(primary_voice_style)
        } else {
            None
        };
        let Some(_voice_candidates) =
            voice_pack_candidates_for_language_and_style(lang, tier_label, req_style)
        else {
            skipped_unsupported.push(lang.to_ascii_uppercase());
            continue;
        };

        // Build register targets for this language so upgrading a lower-tier installed pack
        // (e.g. `ramona-low` -> `vits-coqui-de-css10`, `thorsten-medium` -> `thorsten-high`)
        // happens automatically without losing any already-installed registers.
        let is_auto_tier = quality_tier.trim().is_empty()
            || quality_tier.trim().eq_ignore_ascii_case("auto");
        let mut style_targets: Vec<Option<&'static str>> = vec![req_style];
        if req_style.is_none() {
            for st in ["fem", "masc"] {
                if installed_voice_tier_rank(archive_root, lang, Some(st)).is_some()
                    && !has_recommended_voice_for_language_and_style(archive_root, lang, Some(st))
                {
                    style_targets.push(Some(st));
                }
            }
        }

        let span = 34u8 / (total_langs as u8).max(1);
        let pct_start = 26u8.saturating_add((idx as u8).saturating_mul(span));
        let pct_end = if idx + 1 == total_langs {
            60
        } else {
            pct_start.saturating_add(span.saturating_sub(1)).min(59)
        };
        let stage_tag = if multi {
            format!("2/3 ({}/{total_langs} {})", idx + 1, lang.to_ascii_uppercase())
        } else {
            format!("2/3 ({})", lang.to_ascii_uppercase())
        };

        let mut lang_ok = false;
        for st_target in style_targets {
            let Some(st_candidates) =
                voice_pack_candidates_for_language_and_style(lang, tier_label, st_target)
            else {
                continue;
            };
            let min_needed = recommended_voice_min_rank(lang, tier_label, st_target);
            let cur_rank = installed_voice_tier_rank(archive_root, lang, st_target);
            if (is_auto_tier && cur_rank.is_some_and(|r| r >= min_needed))
                || (multi
                    && idx > 0
                    && cur_rank.is_some_and(|r| r >= min_needed))
            {
                lang_ok = true;
                installed_any = true;
                continue;
            }
            for cand in &st_candidates {
                let cand_dir = voices_dir.join(cand);
                if voice_bundle_dir_complete(&cand_dir) {
                    lang_ok = true;
                    installed_any = true;
                    break;
                }
                if cand_dir.exists() {
                    let _ = fs::remove_dir_all(&cand_dir);
                }
                let voice_url = format!(
                    "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/{cand}.tar.bz2"
                );
                match download_and_extract_tar_bz2(
                    &client,
                    &voice_url,
                    &voices_dir,
                    520 * 1024 * 1024u64,
                    cand,
                    &stage_tag,
                    (pct_start, pct_end),
                )
                .await
                {
                    Ok(()) => {
                        lang_ok = true;
                        installed_any = true;
                        break;
                    }
                    Err(err) => {
                        last_voice_err = err;
                    }
                }
            }
        }
        if !lang_ok && !multi {
            return Err(if last_voice_err.is_empty() {
                format!(
                    "Could not install neural voice pack for {}.",
                    lang.to_ascii_uppercase()
                )
            } else {
                last_voice_err
            });
        }
    }

    if !installed_any && !last_voice_err.is_empty() {
        return Err(last_voice_err);
    }

    // 3. Download requested multilingual Whisper ONNX tier if incomplete or missing.
    //    For `"turbo"`, download the 3 compact int8 files atomically (~1.03 GB total) from Hugging Face
    //    with GitHub `asr-models` `.tar.bz2` fallback.
    let whisper_dest = stt_dir.join(whisper_folder);
    if !stt_bundle_dir_complete(&whisper_dest) {
        if tier_label == "turbo" {
            let hf_base = "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-turbo/resolve/main";
            let _ = fs::create_dir_all(&whisper_dest);
            let enc_res = download_single_file_atomic(
                &client,
                &format!("{hf_base}/turbo-encoder.int8.onnx"),
                &whisper_dest.join("turbo-encoder.int8.onnx"),
                950 * 1024 * 1024,
                "turbo-encoder.int8.onnx",
                "3/3",
                (62, 83),
            )
            .await;
            let dec_res = match enc_res {
                Ok(()) => {
                    download_single_file_atomic(
                        &client,
                        &format!("{hf_base}/turbo-decoder.int8.onnx"),
                        &whisper_dest.join("turbo-decoder.int8.onnx"),
                        550 * 1024 * 1024,
                        "turbo-decoder.int8.onnx",
                        "3/3",
                        (84, 96),
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            let tok_res = match dec_res {
                Ok(()) => {
                    download_single_file_atomic(
                        &client,
                        &format!("{hf_base}/turbo-tokens.txt"),
                        &whisper_dest.join("turbo-tokens.txt"),
                        10 * 1024 * 1024,
                        "turbo-tokens.txt",
                        "3/3",
                        (97, 99),
                    )
                    .await
                }
                Err(e) => Err(e),
            };
            if let Err(_hf_err) = tok_res {
                if whisper_dest.exists() {
                    let _ = fs::remove_dir_all(&whisper_dest);
                }
                let whisper_url = format!(
                    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/{whisper_folder}.tar.bz2"
                );
                download_and_extract_tar_bz2(
                    &client,
                    &whisper_url,
                    &stt_dir,
                    4_800 * 1024 * 1024u64,
                    whisper_folder,
                    "3/3",
                    (62, 98),
                )
                .await?;
            }
        } else {
            if whisper_dest.exists() {
                let _ = fs::remove_dir_all(&whisper_dest);
            }
            let whisper_url = format!(
                "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/{whisper_folder}.tar.bz2"
            );
            let max_bytes: u64 = match tier_label {
                "small" => 1_400 * 1024 * 1024,
                "base" => 700 * 1024 * 1024,
                _ => 400 * 1024 * 1024,
            };
            download_and_extract_tar_bz2(
                &client,
                &whisper_url,
                &stt_dir,
                max_bytes,
                whisper_folder,
                "3/3",
                (62, 98),
            )
            .await?;
        }
    }

    let status_langs = list_installed_voice_languages(archive_root);
    let voices_label = if status_langs.is_empty() {
        "system voice fallback".to_string()
    } else {
        status_langs
            .iter()
            .map(|l| l.to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let summary = if skipped_unsupported.is_empty() {
        format!("Installed offline Whisper ({tier_label}) + neural voices ({voices_label})!")
    } else {
        format!(
            "Installed offline Whisper ({tier_label}) + neural voices ({voices_label}); {} uses OS voice.",
            skipped_unsupported.join(", ")
        )
    };

    Ok(inspect_onnx_runtime_status(archive_root, Some(summary)))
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
        out.push(if chunk.len() > 1 { TABLE[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspects_fresh_archive_with_zero_runtime_bloat() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_onnx_status_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("courses")).unwrap();

        let status = inspect_onnx_runtime_status(&tmp, None);
        assert!(!status.plugin_installed);
        assert!(!status.onnx_library_ready);
        assert_eq!(status.cached_embeddings_count, 0);
        assert_eq!(status.pending_pdf_ocr_count, 0);
        assert_eq!(status.pending_video_stt_count, 0);
        assert!(synthesize_speech_wav_data_url(&tmp, "Hallo!", None)
            .unwrap()
            .is_none());
        assert!(transcribe_speech_wav_bytes(&tmp, b"RIFF", "de")
            .unwrap()
            .is_none());
        assert!(synthesize_prosody_speech_wav_data_url(
            &tmp,
            "Kommst du mit?",
            Some("de"),
            None,
            "intonation",
            None
        )
        .unwrap()
        .is_none());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn selects_best_sherpa_release_assets_and_windows_arm64_fallback() {
        let assets = &[
            "sherpa-onnx-v1.10-osx-universal2-shared.tar.bz2",
            "sherpa-onnx-v1.10-osx-universal2-static.tar.bz2",
            "sherpa-onnx-v1.10-linux-x64-static.tar.bz2",
            "sherpa-onnx-v1.10-linux-aarch64-shared.tar.bz2",
            "sherpa-onnx-v1.10-win-x64-shared.tar.bz2",
            "sherpa-onnx-v1.10-win-x64-cuda.tar.bz2",
            "sherpa-onnx-v1.10-android-arm64-jni.tar.bz2",
        ];
        assert_eq!(
            select_sherpa_release_asset_name(assets, "macos", "aarch64"),
            Some("sherpa-onnx-v1.10-osx-universal2-shared.tar.bz2")
        );
        assert_eq!(
            select_sherpa_release_asset_name(assets, "linux", "x86_64"),
            Some("sherpa-onnx-v1.10-linux-x64-static.tar.bz2")
        );
        assert_eq!(
            select_sherpa_release_asset_name(assets, "windows", "x86_64"),
            Some("sherpa-onnx-v1.10-win-x64-shared.tar.bz2")
        );
        // Windows on ARM falls back cleanly to x64 emulation asset when no native arm64 exists.
        assert_eq!(
            select_sherpa_release_asset_name(assets, "windows", "aarch64"),
            Some("sherpa-onnx-v1.10-win-x64-shared.tar.bz2")
        );
        // When both `-shared` and `-static` exist for Linux x64, prefer `-shared` (~22 MB vs ~170 MB).
        let linux_both = &[
            "sherpa-onnx-v1.10-linux-x64-static.tar.bz2",
            "sherpa-onnx-v1.10-linux-x64-shared.tar.bz2",
            "sherpa-onnx-v1.10-linux-x64-shared-no-tts.tar.bz2",
            "sherpa-onnx-v2.0.0-linux-x64-shared.tar.bz2",
        ];
        assert_eq!(
            select_sherpa_release_asset_name(linux_both, "linux", "x86_64"),
            Some("sherpa-onnx-v1.10-linux-x64-shared.tar.bz2")
        );
        // Reject `-Debug` and `-no-tts` on Windows ARM64.
        let win_arm = &[
            "sherpa-onnx-v1.12.23-win-arm64-shared-MD-Debug.tar.bz2",
            "sherpa-onnx-v1.12.23-win-arm64-shared-MD-Release-no-tts.tar.bz2",
            "sherpa-onnx-v1.12.23-win-arm64-shared-MD-Release.tar.bz2",
        ];
        assert_eq!(
            select_sherpa_release_asset_name(win_arm, "windows", "aarch64"),
            Some("sherpa-onnx-v1.12.23-win-arm64-shared-MD-Release.tar.bz2")
        );
        // Verify pinned v1.12.23 fallback URLs cover all 5 desktop targets.
        for (os, arch, needle) in [
            ("macos", "aarch64", "osx-universal2-shared.tar.bz2"),
            ("linux", "x86_64", "linux-x64-shared.tar.bz2"),
            ("linux", "aarch64", "linux-aarch64-shared-cpu.tar.bz2"),
            ("windows", "x86_64", "win-x64-shared.tar.bz2"),
            ("windows", "aarch64", "win-arm64-shared-MD-Release.tar.bz2"),
        ] {
            let url = fallback_sherpa_cli_download_url(os, arch).unwrap();
            assert!(url.contains("v1.12.23") && url.ends_with(needle), "{os}/{arch}: {url}");
        }
    }

    #[test]
    fn recommends_valid_hardware_tier_and_resolves_auto() {
        let (tier, summary) = recommend_hardware_speech_tier();
        assert!(matches!(tier.as_str(), "light" | "balanced" | "high"));
        assert!(!summary.is_empty());
        let (auto_label, auto_dir, auto_voices) = speech_pack_urls_for_tier("de", "auto");
        assert!(matches!(auto_label, "tiny" | "base" | "small"));
        assert!(auto_dir.contains(auto_label));
        assert!(!auto_voices.is_empty());
    }

    #[test]
    fn resolves_tier_urls_and_prefers_highest_installed_whisper_tier() {
        let (t_label, t_dir, t_voices) = speech_pack_urls_for_tier("de", "light");
        assert_eq!(t_label, "tiny");
        assert_eq!(t_dir, "sherpa-onnx-whisper-tiny");
        assert!(t_voices[0].contains("thorsten-low"));

        let (h_label, h_dir, h_voices) = speech_pack_urls_for_tier("de", "high");
        assert_eq!(h_label, "small");
        assert_eq!(h_dir, "sherpa-onnx-whisper-small");
        assert!(h_voices[0].contains("thorsten-high"));
        assert!(h_voices.iter().any(|v| v.contains("medium")));

        // Verify `small` wins over `base` and `tiny` when multiple Whisper bundles exist.
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_whisper_rank_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let bin_name = if cfg!(windows) {
            "sherpa-onnx-offline.exe"
        } else {
            "sherpa-onnx-offline"
        };
        let root = plugin_root(&tmp);
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin").join(bin_name), b"bin").unwrap();
        for folder in ["sherpa-onnx-whisper-tiny", "sherpa-onnx-whisper-base", "sherpa-onnx-whisper-small"] {
            let d = root.join("models").join("stt").join(folder);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("encoder.onnx"), b"e").unwrap();
            fs::write(d.join("decoder.onnx"), b"d").unwrap();
            fs::write(d.join("tokens.txt"), b"t").unwrap();
        }
        assert_eq!(detect_installed_whisper_tier(&tmp).as_deref(), Some("small"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn matches_voice_bundles_strictly_by_language_without_cross_language_bleed() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_voice_lang_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let bin_name = if cfg!(windows) {
            "sherpa-onnx-offline-tts.exe"
        } else {
            "sherpa-onnx-offline-tts"
        };
        let root = plugin_root(&tmp);
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin").join(bin_name), b"bin").unwrap();

        let de_dir = root
            .join("models")
            .join("voices")
            .join("vits-piper-de_DE-thorsten-medium");
        fs::create_dir_all(&de_dir).unwrap();
        fs::write(de_dir.join("de_DE-thorsten-medium.onnx"), b"de").unwrap();
        fs::write(de_dir.join("tokens.txt"), b"tok").unwrap();

        assert_eq!(list_installed_voice_languages(&tmp), vec!["de".to_string()]);
        assert!(find_sherpa_tts_bundle(&tmp, Some("de")).is_some());
        assert!(find_sherpa_tts_bundle(&tmp, Some("en")).is_none());
        assert!(find_piper_voice(&tmp, Some("en")).is_none());
        assert!(find_piper_voice(&tmp, Some("de")).is_some());

        let en_dir = root
            .join("models")
            .join("voices")
            .join("vits-piper-en_US-lessac-medium");
        fs::create_dir_all(&en_dir).unwrap();
        fs::write(en_dir.join("en_US-lessac-medium.onnx"), b"en").unwrap();
        fs::write(en_dir.join("tokens.txt"), b"tok").unwrap();

        assert_eq!(
            list_installed_voice_languages(&tmp),
            vec!["de".to_string(), "en".to_string()]
        );
        let en_bundle = find_sherpa_tts_bundle(&tmp, Some("en")).unwrap();
        let de_bundle = find_sherpa_tts_bundle(&tmp, Some("de")).unwrap();
        assert!(en_bundle.4.contains("en_US"));
        assert!(de_bundle.4.contains("de_DE"));
        assert_eq!(extract_voice_language_iso("vits-piper-fr_FR-siwis-medium").as_deref(), Some("fr"));
        assert_eq!(extract_voice_language_iso("en_GB-alba-medium.onnx").as_deref(), Some("en"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn co_residency_tier_reserves_headroom_and_fallback_urls_resolve() {
        assert_eq!(recommend_speech_tier_for_specs(8, 4), "light");
        assert_eq!(recommend_speech_tier_for_specs(12, 4), "balanced");
        assert_eq!(recommend_speech_tier_for_specs(16, 8), "high");
        assert_eq!(recommend_speech_tier_for_specs(24, 10), "high");
        assert_eq!(recommend_speech_tier_for_specs(32, 10), "high");
        assert_eq!(recommend_speech_tier_for_specs(32, 4), "balanced");
        assert!(is_installed_whisper_below_recommended(Some("base"), "high"));
        assert!(is_installed_whisper_below_recommended(Some("small"), "turbo"));
        assert!(!is_installed_whisper_below_recommended(Some("small"), "high"));
        assert!(!is_installed_whisper_below_recommended(Some("turbo"), "high"));
        assert_eq!(whisper_tier_rank("sherpa-onnx-whisper-turbo"), (4, Some("turbo")));
        assert!(whisper_tier_rank("turbo").0 > whisper_tier_rank("small").0);

        assert!(fallback_sherpa_cli_download_url("macos", "aarch64")
            .unwrap()
            .contains("osx-universal2-shared"));
        assert!(fallback_sherpa_cli_download_url("linux", "x86_64")
            .unwrap()
            .contains("linux-x64-shared"));
        assert!(fallback_sherpa_cli_download_url("linux", "aarch64")
            .unwrap()
            .contains("linux-aarch64-shared"));
        assert!(fallback_sherpa_cli_download_url("windows", "x86_64")
            .unwrap()
            .contains("win-x64-shared"));
    }

    #[test]
    fn builds_reqwest_https_client_with_installed_crypto_provider() {
        crate::ensure_rustls_crypto_provider();
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .build()
            .expect("reqwest HTTPS client must build without panicking");
    }

    #[test]
    fn resolves_auto_voice_and_prefers_matched_int8_whisper_pair() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_auto_int8_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let root = plugin_root(&tmp);
        let tts_bin_name = if cfg!(windows) {
            "sherpa-onnx-offline-tts.exe"
        } else {
            "sherpa-onnx-offline-tts"
        };
        let stt_bin_name = if cfg!(windows) {
            "sherpa-onnx-offline.exe"
        } else {
            "sherpa-onnx-offline"
        };
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin").join(tts_bin_name), b"bin").unwrap();
        fs::write(root.join("bin").join(stt_bin_name), b"bin").unwrap();

        let de_dir = root
            .join("models")
            .join("voices")
            .join("vits-piper-de_DE-thorsten-medium");
        fs::create_dir_all(&de_dir).unwrap();
        fs::write(de_dir.join("de_DE-thorsten-medium.onnx"), b"de").unwrap();
        fs::write(de_dir.join("tokens.txt"), b"tok").unwrap();

        assert!(voice_name_matches_request("vits-piper-de_DE-thorsten-medium", "auto"));
        assert!(find_sherpa_tts_bundle(&tmp, Some("auto")).is_some());
        assert_eq!(infer_text_language_iso("Wir hören uns!"), "de");
        assert_eq!(infer_text_language_iso("Hello friend"), "en");

        let stt_dir = root.join("models").join("stt").join("sherpa-onnx-whisper-small");
        fs::create_dir_all(&stt_dir).unwrap();
        fs::write(stt_dir.join("small-encoder.onnx"), b"fp32e").unwrap();
        fs::write(stt_dir.join("small-decoder.onnx"), b"fp32d").unwrap();
        fs::write(stt_dir.join("small-encoder.int8.onnx"), b"int8e").unwrap();
        fs::write(stt_dir.join("small-decoder.int8.onnx"), b"int8d").unwrap();
        fs::write(stt_dir.join("small-tokens.txt"), b"t").unwrap();

        let (fp_enc, fp_dec) = select_whisper_onnx_pair_in_dir(&stt_dir, true).unwrap();
        assert!(!fp_enc.file_name().unwrap().to_str().unwrap().ends_with(".int8.onnx"));
        assert!(!fp_dec.file_name().unwrap().to_str().unwrap().ends_with(".int8.onnx"));

        let (i8_enc, i8_dec) = select_whisper_onnx_pair_in_dir(&stt_dir, false).unwrap();
        assert!(i8_enc.file_name().unwrap().to_str().unwrap().ends_with(".int8.onnx"));
        assert!(i8_dec.file_name().unwrap().to_str().unwrap().ends_with(".int8.onnx"));

        // Turbo fp32 encoder without `.weights` sidecar MUST fall back to int8 pair.
        let turbo_dir = root.join("models").join("stt").join("sherpa-onnx-whisper-turbo");
        fs::create_dir_all(&turbo_dir).unwrap();
        fs::write(turbo_dir.join("turbo-encoder.onnx"), b"stub").unwrap();
        fs::write(turbo_dir.join("turbo-decoder.onnx"), b"stub").unwrap();
        fs::write(turbo_dir.join("turbo-encoder.int8.onnx"), b"int8e").unwrap();
        fs::write(turbo_dir.join("turbo-decoder.int8.onnx"), b"int8d").unwrap();
        fs::write(turbo_dir.join("turbo-tokens.txt"), b"t").unwrap();
        let (t_enc, _) = select_whisper_onnx_pair_in_dir(&turbo_dir, true).unwrap();
        assert!(t_enc.file_name().unwrap().to_str().unwrap().ends_with(".int8.onnx"));
        assert_eq!(detect_installed_whisper_tier(&tmp).as_deref(), Some("turbo"));

        let (_, _, _, _, tier) = find_sherpa_stt_bundle_with_tier(&tmp).unwrap();
        assert_eq!(tier.as_deref(), Some("turbo"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn ranks_voice_tiers_deterministically() {
        assert!(voice_tier_rank("vits-piper-de_DE-thorsten-high") > voice_tier_rank("vits-piper-de_DE-thorsten-medium"));
        assert!(voice_tier_rank("vits-piper-de_DE-thorsten-medium") > voice_tier_rank("vits-piper-de_DE-thorsten-low"));
        assert!(voice_tier_rank("vits-piper-it_IT-riccardo-x_low") > voice_tier_rank("custom-voice"));
    }

    #[test]
    fn rejects_sherpa_v2_deprecated_tts_binary_and_accepts_v1_espeak_binary() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_tts_compat_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&tmp).unwrap();
        let v2_bin = tmp.join("v2_tts");
        let v1_bin = tmp.join("v1_tts");
        fs::write(&v2_bin, b"WARNING: --vits-data-dir is deprecated and ignored in sherpa-onnx >= v2.0.0").unwrap();
        fs::write(&v1_bin, b"sherpa-onnx v1.12.23 with espeak-ng frontend").unwrap();

        assert!(!is_sherpa_tts_binary_espeak_compatible(&v2_bin));
        assert!(is_sherpa_tts_binary_espeak_compatible(&v1_bin));
        assert!(!is_sherpa_tts_binary_espeak_compatible(&tmp.join("missing")));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn ignores_exfat_appledouble_sidecar_files_during_model_discovery() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_exfat_sidecar_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let vdir = tmp.join("vits-piper-de_DE-thorsten-medium");
        fs::create_dir_all(&vdir).unwrap();
        fs::write(vdir.join("._de_DE-thorsten-medium.onnx"), b"appledouble").unwrap();
        assert!(find_file_recursive(&vdir, 2, &is_voice_onnx_name).is_none());
        fs::write(vdir.join("de_DE-thorsten-medium.onnx"), b"realmodel").unwrap();
        let found = find_file_recursive(&vdir, 2, &is_voice_onnx_name).unwrap();
        assert_eq!(found.file_name().unwrap().to_str().unwrap(), "de_DE-thorsten-medium.onnx");
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn classifies_feminine_and_masculine_piper_voices_and_filters_strictly_by_style() {
        assert_eq!(classify_voice_register("vits-piper-de_DE-ramona-low"), Some("fem"));
        assert_eq!(classify_voice_register("vits-piper-en_US-lessac-medium"), Some("fem"));
        assert_eq!(classify_voice_register("vits-piper-fr_FR-siwis-medium"), Some("fem"));
        assert_eq!(classify_voice_register("vits-piper-de_DE-thorsten-medium"), Some("masc"));
        assert_eq!(classify_voice_register("vits-piper-en_US-ryan-medium"), Some("masc"));
        assert_eq!(classify_voice_register("vits-piper-es_ES-davefx-medium"), Some("masc"));

        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_voice_style_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let root = plugin_root(&tmp);
        let tts_bin_name = if cfg!(windows) {
            "sherpa-onnx-offline-tts.exe"
        } else {
            "sherpa-onnx-offline-tts"
        };
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin").join(tts_bin_name), b"sherpa-onnx v1.12.23").unwrap();

        let masc_dir = root.join("models").join("voices").join("vits-piper-de_DE-thorsten-medium");
        fs::create_dir_all(&masc_dir).unwrap();
        fs::write(masc_dir.join("de_DE-thorsten-medium.onnx"), b"masc").unwrap();
        fs::write(masc_dir.join("tokens.txt"), b"tok").unwrap();

        // Requesting feminine when only masculine is installed MUST return None (no wrong gender bleed).
        assert!(find_sherpa_tts_bundle_with_style(&tmp, Some("de"), Some("fem")).is_none());
        assert!(find_sherpa_tts_bundle_with_style(&tmp, Some("de"), Some("masc")).is_some());

        let fem_dir = root.join("models").join("voices").join("vits-piper-de_DE-ramona-low");
        fs::create_dir_all(&fem_dir).unwrap();
        fs::write(fem_dir.join("de_DE-ramona-low.onnx"), b"fem").unwrap();
        fs::write(fem_dir.join("tokens.txt"), b"tok").unwrap();

        let (_, _, _, _, fem_label) =
            find_sherpa_tts_bundle_with_style(&tmp, Some("de"), Some("fem")).unwrap();
        let (_, _, _, _, masc_label) =
            find_sherpa_tts_bundle_with_style(&tmp, Some("de"), Some("masc")).unwrap();
        assert!(fem_label.contains("ramona"));
        assert!(masc_label.contains("thorsten"));

        let styles = list_installed_voice_styles_by_language(&tmp);
        assert_eq!(styles.get("de").unwrap(), &vec!["fem".to_string(), "masc".to_string()]);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extracts_sherpa_stt_text_past_config_braces_and_strips_silence_markers() {
        let single_line = r#"OfflineRecognizerConfig{feat_config={sample_rate=16000}}
----
/tmp/clip.wav
{"text": " Ich hätte gern drei Brötchen, bitte. [BLANK_AUDIO] "}
----"#;
        assert_eq!(
            extract_sherpa_stt_text(single_line).as_deref(),
            Some("Ich hätte gern drei Brötchen, bitte.")
        );

        let multi_line = r#"debug: {foo: bar}
{
  "lang": "de",
  "text": "Guten Morgen! (Musik)"
}"#;
        assert_eq!(
            extract_sherpa_stt_text(multi_line).as_deref(),
            Some("Guten Morgen!")
        );

        assert_eq!(strip_whisper_silence_markers("[BLANK_AUDIO]"), "");
        assert_eq!(strip_whisper_silence_markers(" (Musik) [Silence] ... "), "");
        assert_eq!(
            strip_whisper_silence_markers("Hallo [Music] Welt"),
            "Hallo Welt"
        );
        assert_eq!(
            extract_sherpa_stt_text(r#"{"text": "[BLANK_AUDIO]"}"#),
            None
        );
    }

    #[test]
    fn conversation_vocab_hints_snap_homophones_without_touching_off_script_words() {
        let bakery_hints = vec![
            "Marta".to_string(),
            "Brötchen".to_string(),
            "Bäckerei".to_string(),
        ];
        assert_eq!(
            apply_conversation_vocab_hints("Hallo Martha, drei Brötschen und Apfelkuchen!", &bakery_hints),
            "Hallo Marta, drei Brötchen und Apfelkuchen!"
        );

        let blender_hints = vec![
            "Ctrl+R".to_string(),
            "Bevel".to_string(),
            "Subdivision".to_string(),
        ];
        assert_eq!(
            apply_conversation_vocab_hints("Hit control our and add a bavel.", &blender_hints),
            "Hit Ctrl+R and add a Bevel."
        );

        let bakery_mochte = vec![
            "Marta".to_string(),
            "Brötchen".to_string(),
            "möchte".to_string(),
            "Bäckerei".to_string(),
        ];
        assert_eq!(phonetic_skeleton("Brötchen"), "blxm");
        assert_eq!(phonetic_skeleton("Polchen"), "blxm");
        assert_eq!(
            apply_conversation_vocab_hints("Ich müsste ein Polchen bitte.", &bakery_mochte),
            "Ich möchte ein Brötchen bitte."
        );
        // Obligation sentences must remain untouched!
        assert_eq!(
            apply_conversation_vocab_hints("Ich müsste jetzt gehen.", &bakery_mochte),
            "Ich müsste jetzt gehen."
        );
        assert_eq!(
            apply_conversation_vocab_hints("Ich müsste mit Karte zahlen.", &bakery_mochte),
            "Ich müsste mit Karte zahlen."
        );
    }

    #[test]
    fn cached_sherpa_provider_is_non_blocking_for_unprobed_encoder() {
        let fake = PathBuf::from("/tmp/anamnesis_unprobed_encoder.onnx");
        assert!(cached_sherpa_provider(&fake).is_none());
    }

    #[test]
    fn discovers_kokoro_and_coqui_css10_with_quality_first_ranking_and_upgrades() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_kokoro_css10_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let root = plugin_root(&tmp);
        let tts_bin_name = if cfg!(windows) {
            "sherpa-onnx-offline-tts.exe"
        } else {
            "sherpa-onnx-offline-tts"
        };
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin").join(tts_bin_name), b"sherpa-onnx v1.12.23").unwrap();

        // 1. German feminine: `vits-coqui-de-css10` outranks `vits-piper-de_DE-ramona-low`.
        assert_eq!(extract_voice_languages("vits-coqui-de-css10"), vec!["de".to_string()]);
        assert_eq!(classify_voice_register("vits-coqui-de-css10"), Some("fem"));
        assert!(voice_tier_rank("vits-coqui-de-css10") > voice_tier_rank("vits-piper-de_DE-ramona-low"));

        let ramona = root.join("models").join("voices").join("vits-piper-de_DE-ramona-low");
        fs::create_dir_all(ramona.join("espeak-ng-data")).unwrap();
        fs::write(ramona.join("de_DE-ramona-low.onnx"), b"low").unwrap();
        fs::write(ramona.join("tokens.txt"), b"t").unwrap();
        fs::write(ramona.join("espeak-ng-data").join("phontab"), b"p").unwrap();

        // `ramona-low` alone should be flagged below recommended on balanced/high/turbo hardware.
        let (de_tier, _, _) = speech_pack_urls_for_tier("de", "auto");
        if de_tier != "tiny" {
            assert!(!has_recommended_voice_for_language_and_style(&tmp, "de", Some("fem")));
        }

        let css10 = root.join("models").join("voices").join("vits-coqui-de-css10");
        fs::create_dir_all(&css10).unwrap();
        fs::write(css10.join("model.onnx"), b"css10").unwrap();
        fs::write(css10.join("tokens.txt"), b"a 0\nb 1\n").unwrap();

        let (_, _, _, _, de_fem_label) =
            find_sherpa_tts_bundle_with_style(&tmp, Some("de"), Some("fem")).unwrap();
        assert_eq!(de_fem_label, "vits-coqui-de-css10");
        assert!(has_recommended_voice_for_language_and_style(&tmp, "de", Some("fem")));

        // German masculine: `thorsten-medium` flagged for upgrade when `thorsten-high` is recommended.
        let tm = root.join("models").join("voices").join("vits-piper-de_DE-thorsten-medium");
        fs::create_dir_all(tm.join("espeak-ng-data")).unwrap();
        fs::write(tm.join("de_DE-thorsten-medium.onnx"), b"med").unwrap();
        fs::write(tm.join("tokens.txt"), b"t").unwrap();
        fs::write(tm.join("espeak-ng-data").join("phontab"), b"p").unwrap();
        if de_tier != "tiny" {
            assert!(!has_recommended_voice_for_language_and_style(&tmp, "de", Some("masc")));
        }

        // Character-based VITS text normalization expands digits & matches lowercase `tokens.txt`.
        assert_eq!(
            normalize_text_for_character_vits(
                "Ich möchte 2 Brötchen — Straße!",
                &css10.join("tokens.txt"),
                "de"
            ),
            "ich möchte zwei brötchen , strasse!"
        );

        // 2. Kokoro multi-lang bundle matches both `en` & `zh`, both `fem` & `masc`, and outranks Piper.
        let lessac = root.join("models").join("voices").join("vits-piper-en_US-lessac-medium");
        fs::create_dir_all(lessac.join("espeak-ng-data")).unwrap();
        fs::write(lessac.join("en_US-lessac-medium.onnx"), b"p").unwrap();
        fs::write(lessac.join("tokens.txt"), b"t").unwrap();
        fs::write(lessac.join("espeak-ng-data").join("phontab"), b"p").unwrap();

        let kokoro = root.join("models").join("voices").join("kokoro-int8-multi-lang-v1_0");
        fs::create_dir_all(kokoro.join("espeak-ng-data")).unwrap();
        fs::write(kokoro.join("model.int8.onnx"), b"k").unwrap();
        fs::write(kokoro.join("voices.bin"), b"v").unwrap();
        fs::write(kokoro.join("tokens.txt"), b"t").unwrap();
        fs::write(kokoro.join("lexicon-us-en.txt"), b"l").unwrap();
        fs::write(kokoro.join("espeak-ng-data").join("phontab"), b"p").unwrap();

        assert!(voice_bundle_dir_complete(&kokoro));
        assert_eq!(
            extract_voice_languages("kokoro-int8-multi-lang-v1_0"),
            vec!["en".to_string(), "zh".to_string()]
        );
        let (_, _, _, _, en_fem) =
            find_sherpa_tts_bundle_with_style(&tmp, Some("en"), Some("fem")).unwrap();
        let (_, _, _, _, zh_masc) =
            find_sherpa_tts_bundle_with_style(&tmp, Some("zh"), Some("masc")).unwrap();
        assert_eq!(en_fem, "kokoro-int8-multi-lang-v1_0");
        assert_eq!(zh_masc, "kokoro-int8-multi-lang-v1_0");

        let status = inspect_onnx_runtime_status(&tmp, None);
        assert_eq!(status.active_tts_engine, "sherpa-kokoro");
        assert!(status.installed_voice_styles_by_language.get("zh").unwrap().contains(&"fem".to_string()));
        assert!(status.installed_voice_styles_by_language.get("zh").unwrap().contains(&"masc".to_string()));
        assert!(has_recommended_voice_for_language_and_style(&tmp, "en", Some("fem")));

        // Kokoro speaker selection returns flagship voices by default & varies deterministically by character.
        assert_eq!(select_kokoro_speaker(true, "en", Some("fem"), None), (3, "af_heart"));
        assert_eq!(select_kokoro_speaker(true, "en", Some("masc"), None), (16, "am_michael"));
        assert_eq!(select_kokoro_speaker(true, "zh", Some("fem"), None), (45, "zf_xiaobei"));
        assert_eq!(select_kokoro_speaker(true, "zh", Some("masc"), None), (49, "zm_yunjian"));
        assert_eq!(select_kokoro_speaker(false, "en", Some("masc"), None), (6, "am_michael"));

        let _ = fs::remove_dir_all(&tmp);
    }
}
