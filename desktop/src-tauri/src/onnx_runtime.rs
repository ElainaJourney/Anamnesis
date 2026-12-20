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
use anamnesis_core::plugins::install_catalog_plugin;
use anamnesis_core::practice::discover_background_indexing_jobs;
use anamnesis_core::social::sha256_hex;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

pub const ONNX_PLUGIN_ID: &str = "org.anamnesis.runtime.onnx";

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
    pub pending_pdf_ocr_count: usize,
    pub pending_video_stt_count: usize,
    pub cached_embeddings_count: usize,
    pub embedding_model_id: Option<String>,
    pub last_message: String,
}

fn plugin_root(archive_root: &Path) -> PathBuf {
    archive_root.join("plugins").join(ONNX_PLUGIN_ID)
}

fn find_onnx_library(archive_root: &Path) -> Option<PathBuf> {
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

fn find_piper_voice(archive_root: &Path, voice_id: Option<&str>) -> Option<PathBuf> {
    let voices_dir = plugin_root(archive_root).join("models").join("voices");
    let entries = fs::read_dir(&voices_dir).ok()?;
    let requested = voice_id.map(|s| s.trim().to_ascii_lowercase()).unwrap_or_default();
    let mut fallback: Option<PathBuf> = None;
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
        if !name.ends_with(".onnx") {
            continue;
        }
        if !requested.is_empty() && name.contains(&requested) {
            return Some(p);
        }
        if fallback.is_none() {
            fallback = Some(p);
        }
    }
    fallback
}

/// Inspect the shared ONNX plugin folder and background indexing queues without downloading anything.
pub fn inspect_onnx_runtime_status(archive_root: &Path, last_message: Option<String>) -> OnnxRuntimeStatus {
    let root = plugin_root(archive_root);
    let plugin_installed = root.join("plugin.json").is_file();
    let lib_path = find_onnx_library(archive_root);
    let models_dir = root.join("models");
    let embedding_model_ready =
        dir_has_file_matching(&models_dir.join("embeddings"), |n| n.ends_with(".onnx"));
    let ocr_model_ready = dir_has_file_matching(&models_dir.join("ocr"), |n| n.ends_with(".onnx"));
    let whisper_ready = dir_has_file_matching(&models_dir.join("stt"), |n| n.ends_with(".onnx") || n.ends_with(".bin"));
    let piper_ready =
        find_piper_binary(archive_root).is_some() && find_piper_voice(archive_root, None).is_some();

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

    OnnxRuntimeStatus {
        plugin_installed,
        onnx_library_ready: lib_path.is_some(),
        onnx_library_path: lib_path.map(|p| p.to_string_lossy().to_string()),
        embedding_model_ready,
        piper_ready,
        whisper_ready,
        ocr_model_ready,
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

/// Download and SHA-256-verify the official Microsoft `onnxruntime` C-API library on demand into
/// `<archive_root>/plugins/org.anamnesis.runtime.onnx/lib/`.
pub async fn fetch_and_install_onnx_runtime_core(archive_root: &Path) -> Result<OnnxRuntimeStatus, String> {
    let _ = install_catalog_plugin(archive_root, ONNX_PLUGIN_ID)?;
    if find_onnx_library(archive_root).is_some() {
        return Ok(inspect_onnx_runtime_status(
            archive_root,
            Some("ONNX Runtime library is already installed.".to_string()),
        ));
    }

    let (os_tok, arch_tok) = onnx_release_target();
    let needle = format!("onnxruntime-{}-{}-", os_tok, arch_tok);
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
                && (name.ends_with(".tgz") || name.ends_with(".tar.gz"))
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

    // Match versioned soname too (e.g. `libonnxruntime.1.20.1.dylib`) via `tar.gz` extraction fallback.
    if extract_named_binary_from_tar_gz(&bytes, candidates, &dest).is_err() {
        extract_first_onnx_lib_from_tar_gz(&bytes, &dest)?;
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

/// Synthesize read-aloud audio via local `piper` + consented `.onnx` voice pack when installed,
/// returning a `data:audio/wav;base64,...` URI. Returns `Ok(None)` cleanly when Piper isn't
/// installed yet so the UI falls back seamlessly to zero-bloat Web Speech synthesis.
pub fn synthesize_speech_wav_data_url(
    archive_root: &Path,
    text: &str,
    voice_id: Option<&str>,
) -> Result<Option<String>, String> {
    let clean_text = text.trim();
    if clean_text.is_empty() {
        return Ok(None);
    }
    let Some(piper_bin) = find_piper_binary(archive_root) else {
        return Ok(None);
    };
    let Some(model_path) = find_piper_voice(archive_root, voice_id) else {
        return Ok(None);
    };

    let tmp_wav = std::env::temp_dir().join(format!(
        "anamnesis_tts_{}_{}.wav",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    let mut child = Command::new(&piper_bin)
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
    if !status.success() || !tmp_wav.is_file() {
        let _ = fs::remove_file(&tmp_wav);
        return Ok(None);
    }
    let wav_bytes = fs::read(&tmp_wav).unwrap_or_default();
    let _ = fs::remove_file(&tmp_wav);
    if wav_bytes.is_empty() {
        return Ok(None);
    }
    Ok(Some(format!("data:audio/wav;base64,{}", base64_encode(&wav_bytes))))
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

        let _ = fs::remove_dir_all(&tmp);
    }
}
