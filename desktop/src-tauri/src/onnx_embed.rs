//! `onnx_embed.rs` — Pure-Rust Hugging Face Tokenizer & Header-Verified Dynamic ONNX Runtime
//! Multilingual Embedding Engine (`org.anamnesis.runtime.onnx`, MIT `Xenova/multilingual-e5-small`).
//!
//! Zero new Cargo dependencies (`--offline` safe):
//! - Loads `libonnxruntime.{dylib,so,dll}` dynamically at runtime via OS-native FFI.
//! - Parses `include/onnxruntime_c_api.h` (`struct OrtApi`) to verify every vtable slot index at
//!   load time so ABI offsets can never silently drift across ONNX Runtime releases.
//! - Runs pure-Rust SentencePiece Unigram (Viterbi DP) and WordPiece tokenization from
//!   `models/embeddings/tokenizer.json`.
//! - Falls back gracefully in `0 ms` to deterministic Tier 1 whenever the optional embedding model
//!   is not installed.

use crate::onnx_runtime::{
    fetch_and_install_onnx_runtime_core, find_onnx_library, inspect_onnx_runtime_status,
    plugin_root, set_download_progress, try_begin_download_flight, OnnxRuntimeStatus,
};
use anamnesis_core::analysis::{run_tier2_embedding_pass, Tier2PassReport};
use anamnesis_core::content::BeatAnchor;
use anamnesis_core::practice::EmbeddingProvider;
use anamnesis_core::social::sha256_hex;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DEFAULT_EMBED_MODEL_ID: &str = "intfloat/multilingual-e5-small-int8";
const HF_TOKENIZER_URL: &str =
    "https://huggingface.co/Xenova/multilingual-e5-small/resolve/main/tokenizer.json";
const HF_ONNX_MODEL_URL: &str =
    "https://huggingface.co/Xenova/multilingual-e5-small/resolve/main/onnx/model_quantized.onnx";
const MAX_SEQ_LEN: usize = 256;
const MAX_EMBED_MODEL_BYTES: usize = 180 * 1024 * 1024;
const MAX_TOKENIZER_BYTES: usize = 32 * 1024 * 1024;

// ---------------------------------------------------------------------------
// 1. Paths & Readiness Checks
// ---------------------------------------------------------------------------

fn embeddings_dir(archive_root: &Path) -> PathBuf {
    plugin_root(archive_root).join("models").join("embeddings")
}

fn ort_header_path(archive_root: &Path) -> PathBuf {
    plugin_root(archive_root)
        .join("include")
        .join("onnxruntime_c_api.h")
}

fn find_embedding_onnx_file(archive_root: &Path) -> Option<PathBuf> {
    let dir = embeddings_dir(archive_root);
    let entries = fs::read_dir(&dir).ok()?;
    let mut best: Option<PathBuf> = None;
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
        if name.starts_with("._") || !name.ends_with(".onnx") {
            continue;
        }
        if name.contains("quantized") || best.is_none() {
            best = Some(p);
        }
    }
    best
}

/// True when `libonnxruntime`, `onnxruntime_c_api.h`, an `.onnx` embedding model, and
/// `tokenizer.json` are all installed on disk under `org.anamnesis.runtime.onnx`.
pub fn is_embedding_ready(archive_root: &Path) -> bool {
    find_onnx_library(archive_root).is_some()
        && ort_header_path(archive_root).is_file()
        && find_embedding_onnx_file(archive_root).is_some()
        && embeddings_dir(archive_root).join("tokenizer.json").is_file()
}

// ---------------------------------------------------------------------------
// 2. Pure-Rust Hugging Face `tokenizer.json` (Unigram Viterbi + WordPiece)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct EncodedBatch {
    pub batch_size: usize,
    pub seq_len: usize,
    pub input_ids: Vec<i64>,
    pub attention_mask: Vec<i64>,
    pub token_type_ids: Vec<i64>,
}

#[derive(Debug, Clone)]
enum TokenizerModel {
    Unigram {
        vocab: HashMap<String, (i64, f64)>,
        unk_id: i64,
        max_piece_bytes: usize,
    },
    WordPiece {
        vocab: HashMap<String, i64>,
        unk_id: i64,
        continuing_prefix: String,
    },
}

#[derive(Debug, Clone)]
pub struct HfTokenizer {
    model: TokenizerModel,
    bos_id: i64,
    pad_id: i64,
    eos_id: i64,
}

impl HfTokenizer {
    pub fn from_json_str(raw: &str) -> Result<Self, String> {
        let root: serde_json::Value = serde_json::from_str(raw)
            .map_err(|e| format!("Invalid tokenizer.json: {e}"))?;
        let model_val = root
            .get("model")
            .ok_or_else(|| "tokenizer.json missing `model` section.".to_string())?;
        let model_type = model_val
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("Unigram");

        // Resolve special token IDs from `added_tokens` first when available.
        let mut added_ids: HashMap<String, i64> = HashMap::new();
        if let Some(arr) = root.get("added_tokens").and_then(|v| v.as_array()) {
            for item in arr {
                if let (Some(content), Some(id)) = (
                    item.get("content").and_then(|v| v.as_str()),
                    item.get("id").and_then(|v| v.as_i64()),
                ) {
                    added_ids.insert(content.to_string(), id);
                }
            }
        }

        if model_type.eq_ignore_ascii_case("WordPiece") {
            let vocab_obj = model_val
                .get("vocab")
                .and_then(|v| v.as_object())
                .ok_or_else(|| "WordPiece tokenizer missing `model.vocab` object.".to_string())?;
            let mut vocab = HashMap::with_capacity(vocab_obj.len());
            for (tok, id_val) in vocab_obj {
                if let Some(id) = id_val.as_i64() {
                    vocab.insert(tok.clone(), id);
                }
            }
            let lookup = |name: &str, fallback: i64| {
                added_ids
                    .get(name)
                    .copied()
                    .or_else(|| vocab.get(name).copied())
                    .unwrap_or(fallback)
            };
            let unk_tok = model_val
                .get("unk_token")
                .and_then(|v| v.as_str())
                .unwrap_or("[UNK]");
            let unk_id = lookup(unk_tok, 100);
            let bos_id = lookup("[CLS]", lookup("<s>", 101));
            let eos_id = lookup("[SEP]", lookup("</s>", 102));
            let pad_id = lookup("[PAD]", lookup("<pad>", 0));
            let continuing_prefix = model_val
                .get("continuing_subword_prefix")
                .and_then(|v| v.as_str())
                .unwrap_or("##")
                .to_string();

            return Ok(Self {
                model: TokenizerModel::WordPiece {
                    vocab,
                    unk_id,
                    continuing_prefix,
                },
                bos_id,
                pad_id,
                eos_id,
            });
        }

        // Default: SentencePiece Unigram (`[[piece, score], ...]`).
        let vocab_arr = model_val
            .get("vocab")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "Unigram tokenizer missing `model.vocab` array.".to_string())?;
        let mut vocab = HashMap::with_capacity(vocab_arr.len());
        let mut max_piece_bytes = 1usize;
        for (idx, item) in vocab_arr.iter().enumerate() {
            let Some(pair) = item.as_array() else {
                continue;
            };
            let Some(piece) = pair.first().and_then(|v| v.as_str()) else {
                continue;
            };
            let score = pair.get(1).and_then(|v| v.as_f64()).unwrap_or(-10.0);
            max_piece_bytes = max_piece_bytes.max(piece.len());
            vocab.entry(piece.to_string()).or_insert((idx as i64, score));
        }

        let unk_id = model_val
            .get("unk_id")
            .and_then(|v| v.as_i64())
            .or_else(|| added_ids.get("<unk>").copied())
            .unwrap_or(3);
        let lookup = |name: &str, fallback: i64| {
            added_ids
                .get(name)
                .copied()
                .or_else(|| vocab.get(name).map(|(id, _)| *id))
                .unwrap_or(fallback)
        };
        let bos_id = lookup("<s>", 0);
        let pad_id = lookup("<pad>", 1);
        let eos_id = lookup("</s>", 2);

        Ok(Self {
            model: TokenizerModel::Unigram {
                vocab,
                unk_id,
                max_piece_bytes,
            },
            bos_id,
            pad_id,
            eos_id,
        })
    }

    pub fn from_file(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("Could not read tokenizer {}: {e}", path.display()))?;
        Self::from_json_str(&raw)
    }

    pub fn encode_single(&self, text: &str, max_seq_len: usize) -> Vec<i64> {
        let max_inner = max_seq_len.saturating_sub(2);
        let mut ids = Vec::with_capacity(max_inner + 2);
        ids.push(self.bos_id);

        match &self.model {
            TokenizerModel::Unigram {
                vocab,
                unk_id,
                max_piece_bytes,
            } => {
                let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !collapsed.is_empty() {
                    let meta = format!("\u{2581}{}", collapsed.replace(' ', "\u{2581}"));
                    let mut pieces = viterbi_unigram(&meta, vocab, *unk_id, *max_piece_bytes);
                    pieces.truncate(max_inner);
                    ids.extend(pieces);
                }
            }
            TokenizerModel::WordPiece {
                vocab,
                unk_id,
                continuing_prefix,
            } => {
                let mut count = 0usize;
                for word in split_basic_wordpiece(text) {
                    if count >= max_inner {
                        break;
                    }
                    let pieces = wordpiece_tokenize_word(&word, vocab, *unk_id, continuing_prefix);
                    for id in pieces {
                        if count >= max_inner {
                            break;
                        }
                        ids.push(id);
                        count += 1;
                    }
                }
            }
        }

        ids.push(self.eos_id);
        ids
    }

    pub fn encode_batch(&self, texts: &[String], max_seq_len: usize) -> EncodedBatch {
        let encoded: Vec<Vec<i64>> = texts
            .iter()
            .map(|t| self.encode_single(t, max_seq_len))
            .collect();
        let batch_size = encoded.len();
        let seq_len = encoded.iter().map(Vec::len).max().unwrap_or(1).max(1);
        let total = batch_size * seq_len;
        let mut input_ids = vec![self.pad_id; total];
        let mut attention_mask = vec![0i64; total];
        let token_type_ids = vec![0i64; total];

        for (b, seq) in encoded.iter().enumerate() {
            let row = b * seq_len;
            for (t, &id) in seq.iter().enumerate() {
                input_ids[row + t] = id;
                attention_mask[row + t] = 1;
            }
        }

        EncodedBatch {
            batch_size,
            seq_len,
            input_ids,
            attention_mask,
            token_type_ids,
        }
    }
}

fn viterbi_unigram(
    s: &str,
    vocab: &HashMap<String, (i64, f64)>,
    unk_id: i64,
    max_piece_bytes: usize,
) -> Vec<i64> {
    let n = s.len();
    if n == 0 {
        return Vec::new();
    }
    let mut best_score = vec![f64::NEG_INFINITY; n + 1];
    let mut prev_pos = vec![0usize; n + 1];
    let mut prev_tok = vec![unk_id; n + 1];
    best_score[0] = 0.0;

    let boundaries: Vec<usize> = s
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(n))
        .collect();

    for bi in 0..boundaries.len() - 1 {
        let start = boundaries[bi];
        if !best_score[start].is_finite() {
            continue;
        }
        let mut matched_any = false;
        for &end in &boundaries[bi + 1..] {
            if end - start > max_piece_bytes {
                break;
            }
            if let Some(&(id, score)) = vocab.get(&s[start..end]) {
                matched_any = true;
                let cand = best_score[start] + score;
                if cand > best_score[end] {
                    best_score[end] = cand;
                    prev_pos[end] = start;
                    prev_tok[end] = id;
                }
            }
        }
        if !matched_any {
            let next = boundaries[bi + 1];
            let cand = best_score[start] - 20.0;
            if cand > best_score[next] {
                best_score[next] = cand;
                prev_pos[next] = start;
                prev_tok[next] = unk_id;
            }
        }
    }

    let mut out = Vec::new();
    let mut cur = n;
    while cur > 0 {
        out.push(prev_tok[cur]);
        cur = prev_pos[cur];
    }
    out.reverse();
    out
}

fn split_basic_wordpiece(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
        } else if ch.is_ascii_punctuation() {
            if !cur.is_empty() {
                tokens.push(std::mem::take(&mut cur));
            }
            tokens.push(ch.to_string());
        } else {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens
}

fn wordpiece_tokenize_word(
    word: &str,
    vocab: &HashMap<String, i64>,
    unk_id: i64,
    continuing_prefix: &str,
) -> Vec<i64> {
    let chars: Vec<(usize, char)> = word.char_indices().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut start_ci = 0usize;
    let total_chars = chars.len();

    while start_ci < total_chars {
        let start_byte = chars[start_ci].0;
        let mut end_ci = total_chars;
        let mut found: Option<i64> = None;

        while end_ci > start_ci {
            let end_byte = if end_ci == total_chars {
                word.len()
            } else {
                chars[end_ci].0
            };
            let slice = &word[start_byte..end_byte];
            let key = if start_ci == 0 {
                slice.to_string()
            } else {
                format!("{continuing_prefix}{slice}")
            };
            if let Some(&id) = vocab.get(&key) {
                found = Some(id);
                break;
            }
            end_ci -= 1;
        }

        let Some(id) = found else {
            return vec![unk_id];
        };
        out.push(id);
        start_ci = end_ci;
    }
    out
}

// ---------------------------------------------------------------------------
// 3. Header-Verified Dynamic ONNX Runtime C-API VTable Parser
// ---------------------------------------------------------------------------

fn strip_c_comments(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else {
            let ch = raw[i..].chars().next().unwrap_or('\0');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

/// Parse `struct OrtApi { ... };` from `onnxruntime_c_api.h` into a `name -> slot_index` map.
/// Fails closed if any non-empty declaration inside `struct OrtApi` is unrecognized so vtable
/// offsets can never silently misalign.
pub fn parse_ort_api_vtable_slots(header_text: &str) -> Result<HashMap<String, usize>, String> {
    let stripped = strip_c_comments(header_text);
    let mut search_from = 0usize;
    let body_start = loop {
        let Some(rel) = stripped[search_from..].find("struct OrtApi") else {
            return Err("Could not locate `struct OrtApi {` in onnxruntime_c_api.h.".to_string());
        };
        let pos = search_from + rel;
        let after = &stripped[pos + "struct OrtApi".len()..];
        let trimmed = after.trim_start();
        if let Some(rest_brace) = trimmed.strip_prefix('{') {
            let brace_offset = stripped.len() - rest_brace.len();
            break brace_offset;
        }
        search_from = pos + "struct OrtApi".len();
    };

    let mut depth = 1i32;
    let mut body_end = None;
    for (rel, ch) in stripped[body_start..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    body_end = Some(body_start + rel);
                    break;
                }
            }
            _ => {}
        }
    }
    let body_end =
        body_end.ok_or_else(|| "Unclosed `struct OrtApi {` body in header.".to_string())?;
    let raw_body = &stripped[body_start..body_end];

    let mut slots = HashMap::new();
    let mut idx = 0usize;
    for stmt in raw_body.split(';') {
        // Drop any line-level preprocessor directives accidentally sitting before a declaration.
        let cleaned: String = stmt
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect::<Vec<_>>()
            .join(" ");
        let t = cleaned.trim();
        if t.is_empty() {
            continue;
        }

        let name = if let Some(rest) = t
            .strip_prefix("ORT_API2_STATUS(")
            .or_else(|| t.strip_prefix("ORT_API_STATUS("))
        {
            rest.split([',', ')'])
                .next()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        } else if let Some(rest) = t.strip_prefix("ORT_CLASS_RELEASE(") {
            rest.split(')')
                .next()
                .map(|cls| format!("Release{}", cls.trim()))
                .filter(|s| s.len() > "Release".len())
        } else if let Some(call_pos) = t.find("ORT_API_CALL") {
            let after_call = &t[call_pos + "ORT_API_CALL".len()..];
            after_call.find('*').and_then(|star_pos| {
                let after_star = &after_call[star_pos + 1..];
                after_star
                    .split(')')
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
            })
        } else {
            None
        };

        let Some(fn_name) = name else {
            return Err(format!(
                "Unrecognized declaration inside `struct OrtApi` at slot {idx}: {t}"
            ));
        };
        if !fn_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(format!(
                "Invalid function identifier '{fn_name}' in `struct OrtApi` at slot {idx}"
            ));
        }
        slots.insert(fn_name, idx);
        idx += 1;
    }

    if slots.is_empty() {
        return Err("No function pointers found in `struct OrtApi`.".to_string());
    }
    Ok(slots)
}

// ---------------------------------------------------------------------------
// 4. Cross-Platform Dynamic Library Loader & `OrtApi` Session Wrapper
// ---------------------------------------------------------------------------

struct DynamicLib(*mut c_void);

unsafe impl Send for DynamicLib {}
unsafe impl Sync for DynamicLib {}

impl DynamicLib {
    #[cfg(unix)]
    unsafe fn open(path: &Path) -> Result<Self, String> {
        extern "C" {
            fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
            fn dlerror() -> *const c_char;
        }
        let c_path = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| "Invalid ONNX library path.".to_string())?;
        // RTLD_NOW = 2
        let handle = dlopen(c_path.as_ptr(), 2);
        if handle.is_null() {
            let err_ptr = dlerror();
            let msg = if err_ptr.is_null() {
                "unknown dlopen error".to_string()
            } else {
                CStr::from_ptr(err_ptr).to_string_lossy().into_owned()
            };
            return Err(format!(
                "Could not load {}: {msg}",
                path.display()
            ));
        }
        Ok(Self(handle))
    }

    #[cfg(unix)]
    unsafe fn symbol(&self, name: &str) -> Result<*const (), String> {
        extern "C" {
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
        let c_name = CString::new(name).map_err(|_| "Invalid symbol name.".to_string())?;
        let ptr = dlsym(self.0, c_name.as_ptr());
        if ptr.is_null() {
            return Err(format!("Missing symbol `{name}` in ONNX Runtime library."));
        }
        Ok(ptr as *const ())
    }

    #[cfg(windows)]
    unsafe fn open(path: &Path) -> Result<Self, String> {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        extern "system" {
            fn LoadLibraryW(lp_lib_file_name: *const u16) -> *mut c_void;
        }
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        let handle = LoadLibraryW(wide.as_ptr());
        if handle.is_null() {
            return Err(format!("Could not load {} via LoadLibraryW.", path.display()));
        }
        Ok(Self(handle))
    }

    #[cfg(windows)]
    unsafe fn symbol(&self, name: &str) -> Result<*const (), String> {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *mut c_void;
        }
        let c_name = CString::new(name).map_err(|_| "Invalid symbol name.".to_string())?;
        let ptr = GetProcAddress(self.0, c_name.as_ptr());
        if ptr.is_null() {
            return Err(format!("Missing symbol `{name}` in onnxruntime.dll."));
        }
        Ok(ptr as *const ())
    }
}

impl Drop for DynamicLib {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        #[cfg(unix)]
        unsafe {
            extern "C" {
                fn dlclose(handle: *mut c_void) -> c_int;
            }
            let _ = dlclose(self.0);
        }
        #[cfg(windows)]
        unsafe {
            #[link(name = "kernel32")]
            extern "system" {
                fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
            }
            let _ = FreeLibrary(self.0);
        }
    }
}

#[repr(C)]
struct OrtApiBase {
    get_api: unsafe extern "system" fn(version: u32) -> *const *const (),
    get_version_string: unsafe extern "system" fn() -> *const c_char,
}

type OrtGetApiBaseFn = unsafe extern "system" fn() -> *const OrtApiBase;
type OrtStatusPtr = *mut c_void;
type OrtEnvPtr = *mut c_void;
type OrtSessionOptionsPtr = *mut c_void;
type OrtSessionPtr = *mut c_void;
type OrtMemoryInfoPtr = *mut c_void;
type OrtValuePtr = *mut c_void;
type OrtAllocatorPtr = *mut c_void;
type OrtTensorTypeAndShapeInfoPtr = *mut c_void;

// `ORT_LOGGING_LEVEL_ERROR = 3`, `ORT_ENABLE_ALL = 99`, `ONNX_TENSOR_ELEMENT_DATA_TYPE_FLOAT = 1`, `INT64 = 7`.
const ORT_LOGGING_LEVEL_ERROR: c_int = 3;
const ORT_ENABLE_ALL: c_int = 99;
const ONNX_TENSOR_FLOAT: c_int = 1;
const ONNX_TENSOR_INT64: c_int = 7;

struct OrtFnTable {
    get_error_message: unsafe extern "system" fn(status: OrtStatusPtr) -> *const c_char,
    release_status: unsafe extern "system" fn(status: OrtStatusPtr),
    create_env: unsafe extern "system" fn(
        log_level: c_int,
        logid: *const c_char,
        out: *mut OrtEnvPtr,
    ) -> OrtStatusPtr,
    release_env: unsafe extern "system" fn(env: OrtEnvPtr),
    create_session_options:
        unsafe extern "system" fn(options: *mut OrtSessionOptionsPtr) -> OrtStatusPtr,
    set_intra_op_num_threads:
        unsafe extern "system" fn(options: OrtSessionOptionsPtr, threads: c_int) -> OrtStatusPtr,
    set_graph_opt_level:
        unsafe extern "system" fn(options: OrtSessionOptionsPtr, level: c_int) -> OrtStatusPtr,
    release_session_options: unsafe extern "system" fn(options: OrtSessionOptionsPtr),
    #[cfg(unix)]
    create_session: unsafe extern "system" fn(
        env: OrtEnvPtr,
        model_path: *const c_char,
        options: OrtSessionOptionsPtr,
        out: *mut OrtSessionPtr,
    ) -> OrtStatusPtr,
    #[cfg(windows)]
    create_session: unsafe extern "system" fn(
        env: OrtEnvPtr,
        model_path: *const u16,
        options: OrtSessionOptionsPtr,
        out: *mut OrtSessionPtr,
    ) -> OrtStatusPtr,
    release_session: unsafe extern "system" fn(session: OrtSessionPtr),
    session_get_input_count:
        unsafe extern "system" fn(session: OrtSessionPtr, out: *mut usize) -> OrtStatusPtr,
    session_get_output_count:
        unsafe extern "system" fn(session: OrtSessionPtr, out: *mut usize) -> OrtStatusPtr,
    session_get_input_name: unsafe extern "system" fn(
        session: OrtSessionPtr,
        index: usize,
        allocator: OrtAllocatorPtr,
        value: *mut *mut c_char,
    ) -> OrtStatusPtr,
    session_get_output_name: unsafe extern "system" fn(
        session: OrtSessionPtr,
        index: usize,
        allocator: OrtAllocatorPtr,
        value: *mut *mut c_char,
    ) -> OrtStatusPtr,
    get_allocator_with_default_options:
        unsafe extern "system" fn(out: *mut OrtAllocatorPtr) -> OrtStatusPtr,
    allocator_free:
        unsafe extern "system" fn(allocator: OrtAllocatorPtr, ptr: *mut c_void) -> OrtStatusPtr,
    create_cpu_memory_info: unsafe extern "system" fn(
        alloc_type: c_int,
        mem_type: c_int,
        out: *mut OrtMemoryInfoPtr,
    ) -> OrtStatusPtr,
    release_memory_info: unsafe extern "system" fn(info: OrtMemoryInfoPtr),
    create_tensor_with_data: unsafe extern "system" fn(
        info: OrtMemoryInfoPtr,
        p_data: *mut c_void,
        p_data_len: usize,
        shape: *const i64,
        shape_len: usize,
        tensor_type: c_int,
        out: *mut OrtValuePtr,
    ) -> OrtStatusPtr,
    release_value: unsafe extern "system" fn(value: OrtValuePtr),
    run: unsafe extern "system" fn(
        session: OrtSessionPtr,
        run_options: *const c_void,
        input_names: *const *const c_char,
        inputs: *const OrtValuePtr,
        input_len: usize,
        output_names: *const *const c_char,
        output_names_len: usize,
        outputs: *mut OrtValuePtr,
    ) -> OrtStatusPtr,
    get_tensor_mutable_data:
        unsafe extern "system" fn(value: OrtValuePtr, out: *mut *mut c_void) -> OrtStatusPtr,
    get_tensor_type_and_shape: unsafe extern "system" fn(
        value: OrtValuePtr,
        out: *mut OrtTensorTypeAndShapeInfoPtr,
    ) -> OrtStatusPtr,
    release_tensor_type_and_shape_info:
        unsafe extern "system" fn(info: OrtTensorTypeAndShapeInfoPtr),
    get_dimensions_count: unsafe extern "system" fn(
        info: OrtTensorTypeAndShapeInfoPtr,
        out: *mut usize,
    ) -> OrtStatusPtr,
    get_dimensions: unsafe extern "system" fn(
        info: OrtTensorTypeAndShapeInfoPtr,
        dim_values: *mut i64,
        dim_values_length: usize,
    ) -> OrtStatusPtr,
}

impl OrtFnTable {
    unsafe fn load(
        api_table: *const *const (),
        slots: &HashMap<String, usize>,
    ) -> Result<Self, String> {
        macro_rules! slot {
            ($name:expr, $ty:ty) => {{
                let &idx = slots.get($name).ok_or_else(|| {
                    format!(
                        "ONNX Runtime header missing required OrtApi symbol `{}`.",
                        $name
                    )
                })?;
                let ptr = *api_table.add(idx);
                if ptr.is_null() {
                    return Err(format!("OrtApi slot `{}` (index {idx}) is null.", $name));
                }
                #[allow(clippy::missing_transmute_annotations)]
                std::mem::transmute::<*const (), $ty>(ptr)
            }};
        }

        Ok(Self {
            get_error_message: slot!("GetErrorMessage", _),
            release_status: slot!("ReleaseStatus", _),
            create_env: slot!("CreateEnv", _),
            release_env: slot!("ReleaseEnv", _),
            create_session_options: slot!("CreateSessionOptions", _),
            set_intra_op_num_threads: slot!("SetIntraOpNumThreads", _),
            set_graph_opt_level: slot!("SetSessionGraphOptimizationLevel", _),
            release_session_options: slot!("ReleaseSessionOptions", _),
            create_session: slot!("CreateSession", _),
            release_session: slot!("ReleaseSession", _),
            session_get_input_count: slot!("SessionGetInputCount", _),
            session_get_output_count: slot!("SessionGetOutputCount", _),
            session_get_input_name: slot!("SessionGetInputName", _),
            session_get_output_name: slot!("SessionGetOutputName", _),
            get_allocator_with_default_options: slot!("GetAllocatorWithDefaultOptions", _),
            allocator_free: slot!("AllocatorFree", _),
            create_cpu_memory_info: slot!("CreateCpuMemoryInfo", _),
            release_memory_info: slot!("ReleaseMemoryInfo", _),
            create_tensor_with_data: slot!("CreateTensorWithDataAsOrtValue", _),
            release_value: slot!("ReleaseValue", _),
            run: slot!("Run", _),
            get_tensor_mutable_data: slot!("GetTensorMutableData", _),
            get_tensor_type_and_shape: slot!("GetTensorTypeAndShape", _),
            release_tensor_type_and_shape_info: slot!("ReleaseTensorTypeAndShapeInfo", _),
            get_dimensions_count: slot!("GetDimensionsCount", _),
            get_dimensions: slot!("GetDimensions", _),
        })
    }

    unsafe fn check(&self, status: OrtStatusPtr, ctx: &str) -> Result<(), String> {
        if status.is_null() {
            return Ok(());
        }
        let msg_ptr = (self.get_error_message)(status);
        let msg = if msg_ptr.is_null() {
            "unknown ONNX Runtime error".to_string()
        } else {
            CStr::from_ptr(msg_ptr).to_string_lossy().into_owned()
        };
        (self.release_status)(status);
        Err(format!("{ctx}: {msg}"))
    }
}

struct OrtDynamicEngine {
    _lib: DynamicLib,
    api: OrtFnTable,
    env: OrtEnvPtr,
    session: OrtSessionPtr,
    mem_info: OrtMemoryInfoPtr,
    input_names: Vec<String>,
    output_name: String,
}

unsafe impl Send for OrtDynamicEngine {}
unsafe impl Sync for OrtDynamicEngine {}

impl Drop for OrtDynamicEngine {
    fn drop(&mut self) {
        unsafe {
            if !self.mem_info.is_null() {
                (self.api.release_memory_info)(self.mem_info);
            }
            if !self.session.is_null() {
                (self.api.release_session)(self.session);
            }
            if !self.env.is_null() {
                (self.api.release_env)(self.env);
            }
        }
    }
}

impl OrtDynamicEngine {
    fn load(lib_path: &Path, header_path: &Path, model_path: &Path) -> Result<Self, String> {
        let header_text = fs::read_to_string(header_path)
            .map_err(|e| format!("Could not read {}: {e}", header_path.display()))?;
        let slots = parse_ort_api_vtable_slots(&header_text)?;

        unsafe {
            let lib = DynamicLib::open(lib_path)?;
            let get_base_sym = lib.symbol("OrtGetApiBase")?;
            let get_base: OrtGetApiBaseFn = std::mem::transmute(get_base_sym);
            let base = get_base();
            if base.is_null() {
                return Err("OrtGetApiBase returned null.".to_string());
            }

            let mut api_ptr: *const *const () = std::ptr::null();
            for ver in [17u32, 16, 15, 14, 13] {
                let p = ((*base).get_api)(ver);
                if !p.is_null() {
                    api_ptr = p;
                    break;
                }
            }
            if api_ptr.is_null() {
                return Err(
                    "ONNX Runtime library does not support OrtApi versions 13–17.".to_string(),
                );
            }

            let api = OrtFnTable::load(api_ptr, &slots)?;

            let log_id = CString::new("anamnesis-embed").unwrap();
            let mut env: OrtEnvPtr = std::ptr::null_mut();
            api.check(
                (api.create_env)(ORT_LOGGING_LEVEL_ERROR, log_id.as_ptr(), &mut env),
                "CreateEnv",
            )?;

            let mut opts: OrtSessionOptionsPtr = std::ptr::null_mut();
            if let Err(e) = api.check((api.create_session_options)(&mut opts), "CreateSessionOptions")
            {
                (api.release_env)(env);
                return Err(e);
            }
            let _ = api.check((api.set_intra_op_num_threads)(opts, 2), "SetIntraOpNumThreads");
            let _ = api.check(
                (api.set_graph_opt_level)(opts, ORT_ENABLE_ALL),
                "SetSessionGraphOptimizationLevel",
            );

            let mut session: OrtSessionPtr = std::ptr::null_mut();
            #[cfg(unix)]
            let sess_res = {
                let c_model = CString::new(model_path.to_string_lossy().as_bytes())
                    .map_err(|_| "Invalid embedding model path.".to_string())?;
                api.check(
                    (api.create_session)(env, c_model.as_ptr(), opts, &mut session),
                    "CreateSession",
                )
            };
            #[cfg(windows)]
            let sess_res = {
                use std::os::windows::ffi::OsStrExt;
                let mut wide: Vec<u16> = model_path.as_os_str().encode_wide().collect();
                wide.push(0);
                api.check(
                    (api.create_session)(env, wide.as_ptr(), opts, &mut session),
                    "CreateSession",
                )
            };
            (api.release_session_options)(opts);
            if let Err(e) = sess_res {
                (api.release_env)(env);
                return Err(e);
            }

            let mut mem_info: OrtMemoryInfoPtr = std::ptr::null_mut();
            // OrtArenaAllocator = 1, OrtMemTypeDefault = 0
            if let Err(e) = api.check(
                (api.create_cpu_memory_info)(1, 0, &mut mem_info),
                "CreateCpuMemoryInfo",
            ) {
                (api.release_session)(session);
                (api.release_env)(env);
                return Err(e);
            }

            let mut allocator: OrtAllocatorPtr = std::ptr::null_mut();
            api.check(
                (api.get_allocator_with_default_options)(&mut allocator),
                "GetAllocatorWithDefaultOptions",
            )?;

            let mut in_count = 0usize;
            api.check(
                (api.session_get_input_count)(session, &mut in_count),
                "SessionGetInputCount",
            )?;
            let mut input_names = Vec::with_capacity(in_count);
            for i in 0..in_count {
                let mut name_ptr: *mut c_char = std::ptr::null_mut();
                api.check(
                    (api.session_get_input_name)(session, i, allocator, &mut name_ptr),
                    "SessionGetInputName",
                )?;
                if !name_ptr.is_null() {
                    input_names.push(CStr::from_ptr(name_ptr).to_string_lossy().into_owned());
                    let _ = (api.allocator_free)(allocator, name_ptr as *mut c_void);
                }
            }

            let mut out_count = 0usize;
            api.check(
                (api.session_get_output_count)(session, &mut out_count),
                "SessionGetOutputCount",
            )?;
            let mut output_names = Vec::with_capacity(out_count);
            for i in 0..out_count {
                let mut name_ptr: *mut c_char = std::ptr::null_mut();
                api.check(
                    (api.session_get_output_name)(session, i, allocator, &mut name_ptr),
                    "SessionGetOutputName",
                )?;
                if !name_ptr.is_null() {
                    output_names.push(CStr::from_ptr(name_ptr).to_string_lossy().into_owned());
                    let _ = (api.allocator_free)(allocator, name_ptr as *mut c_void);
                }
            }

            let output_name = output_names
                .iter()
                .find(|n| n.as_str() == "sentence_embedding")
                .or_else(|| output_names.iter().find(|n| n.as_str() == "last_hidden_state"))
                .or_else(|| output_names.first())
                .cloned()
                .ok_or_else(|| "Embedding model declares zero outputs.".to_string())?;

            Ok(Self {
                _lib: lib,
                api,
                env,
                session,
                mem_info,
                input_names,
                output_name,
            })
        }
    }

    fn run_batch_pooled(&mut self, batch: &EncodedBatch) -> Result<Vec<Vec<f32>>, String> {
        let shape = [batch.batch_size as i64, batch.seq_len as i64];
        let byte_len = batch.input_ids.len() * std::mem::size_of::<i64>();
        let mut ids_buf = batch.input_ids.clone();
        let mut mask_buf = batch.attention_mask.clone();
        let mut type_buf = batch.token_type_ids.clone();

        unsafe {
            let mut c_in_names: Vec<CString> = Vec::with_capacity(self.input_names.len());
            let mut in_tensors: Vec<OrtValuePtr> = Vec::with_capacity(self.input_names.len());

            for name in &self.input_names {
                let buf_ptr: *mut c_void = match name.as_str() {
                    "input_ids" => ids_buf.as_mut_ptr() as *mut c_void,
                    "attention_mask" => mask_buf.as_mut_ptr() as *mut c_void,
                    "token_type_ids" => type_buf.as_mut_ptr() as *mut c_void,
                    _ => continue,
                };
                let mut tensor: OrtValuePtr = std::ptr::null_mut();
                let res = self.api.check(
                    (self.api.create_tensor_with_data)(
                        self.mem_info,
                        buf_ptr,
                        byte_len,
                        shape.as_ptr(),
                        shape.len(),
                        ONNX_TENSOR_INT64,
                        &mut tensor,
                    ),
                    "CreateTensorWithDataAsOrtValue",
                );
                if let Err(e) = res {
                    for t in in_tensors {
                        (self.api.release_value)(t);
                    }
                    return Err(e);
                }
                c_in_names.push(CString::new(name.as_str()).unwrap());
                in_tensors.push(tensor);
            }

            let in_name_ptrs: Vec<*const c_char> = c_in_names.iter().map(|s| s.as_ptr()).collect();
            let c_out_name = CString::new(self.output_name.as_str()).unwrap();
            let out_name_ptrs = [c_out_name.as_ptr()];
            let mut out_tensor: OrtValuePtr = std::ptr::null_mut();

            let run_res = self.api.check(
                (self.api.run)(
                    self.session,
                    std::ptr::null(),
                    in_name_ptrs.as_ptr(),
                    in_tensors.as_ptr(),
                    in_tensors.len(),
                    out_name_ptrs.as_ptr(),
                    1,
                    &mut out_tensor,
                ),
                "OrtSession::Run",
            );
            for t in in_tensors {
                (self.api.release_value)(t);
            }
            run_res?;

            let extract_res = (|| -> Result<Vec<Vec<f32>>, String> {
                let mut info: OrtTensorTypeAndShapeInfoPtr = std::ptr::null_mut();
                self.api.check(
                    (self.api.get_tensor_type_and_shape)(out_tensor, &mut info),
                    "GetTensorTypeAndShape",
                )?;
                let mut dim_count = 0usize;
                let dc_res = self.api.check(
                    (self.api.get_dimensions_count)(info, &mut dim_count),
                    "GetDimensionsCount",
                );
                if let Err(e) = dc_res {
                    (self.api.release_tensor_type_and_shape_info)(info);
                    return Err(e);
                }
                let mut dims = vec![0i64; dim_count];
                let d_res = self.api.check(
                    (self.api.get_dimensions)(info, dims.as_mut_ptr(), dim_count),
                    "GetDimensions",
                );
                (self.api.release_tensor_type_and_shape_info)(info);
                d_res?;

                let mut data_ptr: *mut c_void = std::ptr::null_mut();
                self.api.check(
                    (self.api.get_tensor_mutable_data)(out_tensor, &mut data_ptr),
                    "GetTensorMutableData",
                )?;
                if data_ptr.is_null() {
                    return Err("ONNX output tensor data pointer was null.".to_string());
                }
                let _ = ONNX_TENSOR_FLOAT;

                let mut vectors = Vec::with_capacity(batch.batch_size);
                match dims.as_slice() {
                    [b, h] => {
                        let b = *b as usize;
                        let h = *h as usize;
                        let slice = std::slice::from_raw_parts(data_ptr as *const f32, b * h);
                        for row in 0..b {
                            let mut v = slice[row * h..(row + 1) * h].to_vec();
                            l2_normalize_in_place(&mut v);
                            vectors.push(v);
                        }
                    }
                    [b, s, h] => {
                        let b = *b as usize;
                        let s = *s as usize;
                        let h = *h as usize;
                        let slice = std::slice::from_raw_parts(data_ptr as *const f32, b * s * h);
                        for row in 0..b {
                            let mut pooled = vec![0.0f32; h];
                            let mut denom = 0.0f32;
                            for tok in 0..s {
                                let m = batch
                                    .attention_mask
                                    .get(row * batch.seq_len + tok)
                                    .copied()
                                    .unwrap_or(0);
                                if m == 0 {
                                    continue;
                                }
                                denom += 1.0;
                                let off = (row * s + tok) * h;
                                for d in 0..h {
                                    pooled[d] += slice[off + d];
                                }
                            }
                            if denom > 0.0 {
                                for v in &mut pooled {
                                    *v /= denom;
                                }
                            }
                            l2_normalize_in_place(&mut pooled);
                            vectors.push(pooled);
                        }
                    }
                    other => {
                        return Err(format!("Unexpected embedding output shape: {other:?}"));
                    }
                }
                Ok(vectors)
            })();

            (self.api.release_value)(out_tensor);
            extract_res
        }
    }
}

fn l2_normalize_in_place(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

// ---------------------------------------------------------------------------
// 5. Cached Embedder & `EmbeddingProvider` Implementation
// ---------------------------------------------------------------------------

struct CachedEmbedder {
    model_path: PathBuf,
    model_mtime: u64,
    tokenizer: HfTokenizer,
    engine: Mutex<OrtDynamicEngine>,
}

fn embedder_cache() -> &'static Mutex<Option<Arc<CachedEmbedder>>> {
    static CACHE: OnceLock<Mutex<Option<Arc<CachedEmbedder>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn file_mtime_secs(p: &Path) -> u64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        })
}

fn get_or_load_embedder(archive_root: &Path) -> Result<Arc<CachedEmbedder>, String> {
    let lib_path = find_onnx_library(archive_root)
        .ok_or_else(|| "ONNX Runtime library is not installed yet.".to_string())?;
    let header_path = ort_header_path(archive_root);
    if !header_path.is_file() {
        return Err("ONNX Runtime C header (onnxruntime_c_api.h) is missing.".to_string());
    }
    let model_path = find_embedding_onnx_file(archive_root)
        .ok_or_else(|| "Embedding model (.onnx) is not installed yet.".to_string())?;
    let tok_path = embeddings_dir(archive_root).join("tokenizer.json");
    if !tok_path.is_file() {
        return Err("Embedding tokenizer.json is missing.".to_string());
    }
    let mtime = file_mtime_secs(&model_path);

    if let Ok(guard) = embedder_cache().lock() {
        if let Some(ref cached) = *guard {
            if cached.model_path == model_path && cached.model_mtime == mtime {
                return Ok(Arc::clone(cached));
            }
        }
    }

    let tokenizer = HfTokenizer::from_file(&tok_path)?;
    let engine = OrtDynamicEngine::load(&lib_path, &header_path, &model_path)?;
    let arc = Arc::new(CachedEmbedder {
        model_path,
        model_mtime: mtime,
        tokenizer,
        engine: Mutex::new(engine),
    });
    if let Ok(mut guard) = embedder_cache().lock() {
        *guard = Some(Arc::clone(&arc));
    }
    Ok(arc)
}

struct E5EmbeddingProvider {
    embedder: Arc<CachedEmbedder>,
}

impl EmbeddingProvider for E5EmbeddingProvider {
    fn model_id(&self) -> &str {
        DEFAULT_EMBED_MODEL_ID
    }

    fn embed_texts(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let prefixed: Vec<String> = texts
            .iter()
            .map(|t| format!("passage: {}", t.trim()))
            .collect();
        let batch = self.embedder.tokenizer.encode_batch(&prefixed, MAX_SEQ_LEN);
        let mut engine = self
            .embedder
            .engine
            .lock()
            .map_err(|_| "Embedding engine lock poisoned.".to_string())?;
        engine.run_batch_pooled(&batch)
    }
}

// ---------------------------------------------------------------------------
// 6. On-Demand Installer & High-Level Entrypoints
// ---------------------------------------------------------------------------

async fn download_file_with_progress(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    stage: &str,
    base_pct: u8,
    span_pct: u8,
    max_bytes: usize,
) -> Result<String, String> {
    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Could not download {stage}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{stage} download failed (HTTP {}).", resp.status()));
    }
    let total_bytes = resp.content_length();
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part_path = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|s| s.to_str()).unwrap_or("bin")
    ));
    let mut file = fs::File::create(&part_path).map_err(|e| e.to_string())?;
    let mut received = 0usize;
    let mut all_bytes = Vec::new();
    let started = std::time::Instant::now();

    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("Interrupted while downloading {stage}: {e}"))?
    {
        received = received.saturating_add(chunk.len());
        if received > max_bytes {
            let _ = fs::remove_file(&part_path);
            return Err(format!("{stage} exceeded safety size limit."));
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        all_bytes.extend_from_slice(&chunk);

        let elapsed = started.elapsed().as_secs_f32().max(0.05);
        let speed_mbps = (received as f32 / (1024.0 * 1024.0)) / elapsed;
        let pct = match total_bytes {
            Some(total) if total > 0 => {
                base_pct.saturating_add(((received as f64 / total as f64) * span_pct as f64) as u8)
            }
            _ => base_pct,
        };
        set_download_progress(|p| {
            p.active = true;
            p.stage = stage.to_string();
            p.percent = pct.min(99);
            p.downloaded_mb = received as f32 / (1024.0 * 1024.0);
            p.total_mb = total_bytes.map(|t| t as f32 / (1024.0 * 1024.0));
            p.speed_mbps = speed_mbps;
            p.error = None;
        });
    }
    drop(file);
    fs::rename(&part_path, dest).map_err(|e| e.to_string())?;
    Ok(sha256_hex(&all_bytes))
}

/// Download and verify `libonnxruntime`, `onnxruntime_c_api.h`, and MIT-licensed
/// `Xenova/multilingual-e5-small` (`tokenizer.json` + quantized int8 `.onnx`).
pub async fn fetch_and_install_embedding_model(
    archive_root: &Path,
) -> Result<OnnxRuntimeStatus, String> {
    if is_embedding_ready(archive_root) {
        return Ok(inspect_onnx_runtime_status(
            archive_root,
            Some("Multilingual embedding model is already installed.".to_string()),
        ));
    }

    let _guard = try_begin_download_flight()
        .ok_or_else(|| "Another ONNX model download is currently running — please wait a moment.".to_string())?;
    set_download_progress(|p| {
        p.active = true;
        p.stage = "Preparing ONNX Runtime library…".to_string();
        p.percent = 4;
        p.downloaded_mb = 0.0;
        p.total_mb = None;
        p.speed_mbps = 0.0;
        p.error = None;
    });

    fetch_and_install_onnx_runtime_core(archive_root).await?;

    crate::ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not initialize HTTPS client: {e}"))?;

    let dir = embeddings_dir(archive_root);
    let tok_dest = dir.join("tokenizer.json");
    let model_dest = dir.join("model_quantized.onnx");

    let tok_sha = if tok_dest.is_file() {
        fs::read(&tok_dest).map(|b| sha256_hex(&b)).unwrap_or_default()
    } else {
        download_file_with_progress(
            &client,
            HF_TOKENIZER_URL,
            &tok_dest,
            "Downloading multilingual tokenizer…",
            12,
            15,
            MAX_TOKENIZER_BYTES,
        )
        .await?
    };

    let model_sha = if model_dest.is_file() {
        fs::read(&model_dest).map(|b| sha256_hex(&b)).unwrap_or_default()
    } else {
        download_file_with_progress(
            &client,
            HF_ONNX_MODEL_URL,
            &model_dest,
            "Downloading multilingual-e5-small (int8 ONNX)…",
            27,
            70,
            MAX_EMBED_MODEL_BYTES,
        )
        .await?
    };

    let receipt = serde_json::json!({
        "modelId": DEFAULT_EMBED_MODEL_ID,
        "sourceRepo": "Xenova/multilingual-e5-small",
        "license": "MIT",
        "tokenizerSha256": tok_sha,
        "modelSha256": model_sha,
        "installedAt": chrono::Utc::now().to_rfc3339(),
    });
    let _ = fs::write(
        dir.join("receipt.json"),
        serde_json::to_string_pretty(&receipt).unwrap_or_default(),
    );

    set_download_progress(|p| {
        p.active = false;
        p.stage = "Embedding model ready!".to_string();
        p.percent = 100;
        p.speed_mbps = 0.0;
        p.error = None;
    });

    Ok(inspect_onnx_runtime_status(
        archive_root,
        Some("Installed MIT multilingual-e5-small (int8 ONNX) embeddings.".to_string()),
    ))
}

/// Run the incremental Tier 2 semantic pass when the ONNX embedding model is installed.
/// Returns `Ok(None)` in `0 ms` when no embedding model is installed.
pub fn try_run_tier2_pass(archive_root: &Path) -> Result<Option<Tier2PassReport>, String> {
    if !is_embedding_ready(archive_root) {
        return Ok(None);
    }
    let embedder = get_or_load_embedder(archive_root)?;
    let provider = E5EmbeddingProvider { embedder };
    let report = run_tier2_embedding_pass(archive_root, &provider)?;
    Ok(Some(report))
}

/// Embed a search query or learner utterance (`"query: ..."` prefix for E5).
/// Returns `None` in `0 ms` when embeddings are not installed.
pub fn embed_query_opt(archive_root: &Path, query: &str) -> Option<Vec<f32>> {
    let trimmed = query.trim();
    if trimmed.is_empty() || !is_embedding_ready(archive_root) {
        return None;
    }
    let embedder = get_or_load_embedder(archive_root).ok()?;
    let prefixed = vec![format!("query: {trimmed}")];
    let batch = embedder.tokenizer.encode_batch(&prefixed, MAX_SEQ_LEN);
    let mut engine = embedder.engine.lock().ok()?;
    engine.run_batch_pooled(&batch).ok()?.into_iter().next()
}

/// Embed authored beat anchors as unit `f32` vectors (`"passage: ..."` prefix for E5)
/// for fast `< 10 ms` Rung-1 semantic matching.
pub fn embed_anchors_f32_opt(archive_root: &Path, anchors: &[BeatAnchor]) -> Option<Vec<Vec<f32>>> {
    if anchors.is_empty() || !is_embedding_ready(archive_root) {
        return None;
    }
    let embedder = get_or_load_embedder(archive_root).ok()?;
    let texts: Vec<String> = anchors
        .iter()
        .map(|a| {
            let mut parts = vec![a.intent.trim()];
            if let Some(btn) = a.button.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                parts.push(btn);
            }
            for ex in &a.examples {
                let t = ex.trim();
                if !t.is_empty() {
                    parts.push(t);
                }
            }
            format!("passage: {}", parts.join(" | "))
        })
        .collect();
    let batch = embedder.tokenizer.encode_batch(&texts, MAX_SEQ_LEN);
    let mut engine = embedder.engine.lock().ok()?;
    engine.run_batch_pooled(&batch).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ort_api_c_header_vtable_slots_accurately() {
        let header = r#"
            struct OrtApi;
            typedef struct OrtApi OrtApi;
            struct OrtApiBase {
                const OrtApi*(ORT_API_CALL* GetApi)(uint32_t version);
            };
            /* Main C API table */
            struct OrtApi {
                // Slot 0
                OrtStatus*(ORT_API_CALL* CreateStatus)(OrtErrorCode code, const char* msg);
                OrtErrorCode(ORT_API_CALL* GetErrorCode)(const OrtStatus* status);
                const char*(ORT_API_CALL* GetErrorMessage)(const OrtStatus* status);
                ORT_API2_STATUS(CreateEnv, OrtLoggingLevel log_severity_level, const char* logid, OrtEnv** out);
                ORT_CLASS_RELEASE(Env);
                ORT_CLASS_RELEASE(Status);
            };
        "#;
        let slots = parse_ort_api_vtable_slots(header).unwrap();
        assert_eq!(slots.get("CreateStatus"), Some(&0));
        assert_eq!(slots.get("GetErrorCode"), Some(&1));
        assert_eq!(slots.get("GetErrorMessage"), Some(&2));
        assert_eq!(slots.get("CreateEnv"), Some(&3));
        assert_eq!(slots.get("ReleaseEnv"), Some(&4));
        assert_eq!(slots.get("ReleaseStatus"), Some(&5));
        assert_eq!(slots.len(), 6);

        let broken = "struct OrtApi { int totally_unexpected_field; };";
        assert!(parse_ort_api_vtable_slots(broken).is_err());
    }

    #[test]
    fn tokenizes_sentencepiece_unigram_and_wordpiece_json_accurately() {
        // 1. Unigram SentencePiece tokenizer (`multilingual-e5-small` style)
        let unigram_json = serde_json::json!({
            "added_tokens": [
                { "id": 0, "content": "<s>" },
                { "id": 1, "content": "<pad>" },
                { "id": 2, "content": "</s>" },
                { "id": 3, "content": "<unk>" }
            ],
            "model": {
                "type": "Unigram",
                "unk_id": 3,
                "vocab": [
                    ["<s>", 0.0],
                    ["<pad>", 0.0],
                    ["</s>", 0.0],
                    ["<unk>", 0.0],
                    ["\u{2581}das", -1.0],
                    ["\u{2581}Bröt", -1.5],
                    ["chen", -1.2],
                    ["\u{2581}B", -3.0],
                    ["röt", -3.5]
                ]
            }
        });
        let tok = HfTokenizer::from_json_str(&unigram_json.to_string()).unwrap();
        let batch = tok.encode_batch(&["das Brötchen".to_string(), "das".to_string()], 16);
        assert_eq!(batch.batch_size, 2);
        assert_eq!(batch.seq_len, 5); // <s>, ▁das, ▁Bröt, chen, </s>
        assert_eq!(&batch.input_ids[0..5], &[0, 4, 5, 6, 2]);
        assert_eq!(&batch.attention_mask[0..5], &[1, 1, 1, 1, 1]);
        assert_eq!(&batch.input_ids[5..10], &[0, 4, 2, 1, 1]);
        assert_eq!(&batch.attention_mask[5..10], &[1, 1, 1, 0, 0]);

        // 2. WordPiece tokenizer
        let wp_json = serde_json::json!({
            "model": {
                "type": "WordPiece",
                "unk_token": "[UNK]",
                "continuing_subword_prefix": "##",
                "vocab": {
                    "[PAD]": 0,
                    "[UNK]": 100,
                    "[CLS]": 101,
                    "[SEP]": 102,
                    "play": 10,
                    "##ing": 11
                }
            }
        });
        let wp = HfTokenizer::from_json_str(&wp_json.to_string()).unwrap();
        let ids = wp.encode_single("Playing", 16);
        assert_eq!(ids, vec![101, 10, 11, 102]);
    }
}
