//! `practice.rs` — Pure-Rust contracts, runtime traits, and Rung-1 beat/bridge matching for
//! background indexing, spoken/typed practice, and dialogue bridging (`docs/PRACTICE_AND_INDEXING.md`).
//!
//! Zero external C++ or network dependencies live in this module: optional on-demand runtimes
//! (`org.anamnesis.runtime.onnx`, `org.anamnesis.runtime.llm`) plug in behind the traits below.
//! All derived outputs live under `<archiveRoot>/state/` or `<archiveRoot>/users/<id>/state/`
//! and carry `origin` provenance ranked exclusively by `crate::analysis::origin_rank`.

use crate::analysis::origin_rank;
use crate::content::{
    Activity, ActivityCast, ActivitySetting, BeatAnchor, Completion, ContentSource, MediaClip, Scene,
};
use crate::events::{now_iso, LearningEvent};
use crate::loci::LociWorldSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Schema version for Community Bridge Packs.
pub const BRIDGE_PACK_SCHEMA_VERSION: u32 = 1;

/// Minimum fused score (`0..=100`) required for Rung-1 anchor or bridge matching.
pub const BEAT_MATCH_THRESHOLD: u32 = 42;

// ---------------------------------------------------------------------------
// Optional runtime provider traits (implemented outside `anamnesis-core`)
// ---------------------------------------------------------------------------

/// Multilingual text embedding engine (e.g. int8 ONNX via `org.anamnesis.runtime.onnx`).
pub trait EmbeddingProvider {
    fn model_id(&self) -> &str;
    fn embed_texts(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String>;
}

/// Image OCR engine for scanned PDF pages and settled video slide/whiteboard keyframes.
pub trait OcrProvider {
    fn ocr_image_file(&self, image_path: &Path) -> Result<String, String>;
}

/// Speech-to-text engine used for live learner turns and background `.vtt` captioning.
pub trait SttProvider {
    fn transcribe_to_vtt(
        &self,
        media_path: &Path,
        language_hint: Option<&str>,
    ) -> Result<String, String>;
}

/// Real-time local TTS engine (e.g. Piper voices) for read-aloud and dynamic bridges.
pub trait TtsProvider {
    fn synthesize_opus(&self, text: &str, voice_id: &str) -> Result<Vec<u8>, String>;
}

/// Phoneme-level pronunciation scorer (paired with STT for Goodness of Pronunciation).
pub trait PronunciationProvider {
    fn score_pronunciation(
        &self,
        audio_path: &Path,
        expected_text: &str,
        language_iso: &str,
    ) -> Result<PronunciationReport, String>;
}

/// Opt-in dialogue bridge / debrief assistant (`org.anamnesis.runtime.llm` or local endpoint).
pub trait BridgeAssistantProvider {
    fn respond_turn(&self, req: &BridgeTurnRequest) -> Result<BridgeTurnResponse, String>;
}

// ---------------------------------------------------------------------------
// State & overlay data contracts
// ---------------------------------------------------------------------------

/// One reusable detour bridge back onto an authored quest beat (`< 1 KB` with `i8` embedding).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommunityBridgeEntry {
    pub scene_id: String,
    pub detour_intent: String,
    #[serde(default)]
    pub sample_utterances: Vec<String>,
    /// Quantized unit vector (`[-127..=127]`) for compact storage & fast Rung-1 cosine match.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embedding_q8: Vec<i8>,
    pub reply: String,
    pub next_scene: String,
    #[serde(default)]
    pub author: String,
    /// Provenance: `"native" | "user" | "tier3" | "tier2" | "tier1"`.
    #[serde(default = "default_tier3_origin")]
    pub origin: String,
}

fn default_tier3_origin() -> String {
    "tier3".to_string()
}

fn default_tier2_origin() -> String {
    "tier2".to_string()
}

fn default_bridge_schema() -> u32 {
    BRIDGE_PACK_SCHEMA_VERSION
}

/// Shareable overlay pack of verified detour bridges for one activity (`CONTENT_MODEL.md §9`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommunityBridgePack {
    #[serde(default = "default_bridge_schema")]
    pub schema_version: u32,
    pub id: String,
    pub applies_to_activity_id: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub entries: Vec<CommunityBridgeEntry>,
}

/// Merge incoming bridge entries into `existing` using `crate::analysis::origin_rank`.
/// Entries are keyed by `(scene_id, detour_intent.to_lowercase())`; higher-precedence records
/// (e.g. `user` / `native`) are never overwritten by lower tiers (`tier3` / `tier2` / `tier1`).
pub fn merge_bridge_entries(
    existing: &[CommunityBridgeEntry],
    incoming: &[CommunityBridgeEntry],
) -> Vec<CommunityBridgeEntry> {
    let mut out: Vec<CommunityBridgeEntry> = Vec::with_capacity(existing.len() + incoming.len());
    let mut index_by_key: HashMap<(String, String), usize> = HashMap::new();

    for e in existing {
        let key = (e.scene_id.clone(), e.detour_intent.trim().to_lowercase());
        if let Some(&idx) = index_by_key.get(&key) {
            if origin_rank(&e.origin) >= origin_rank(&out[idx].origin) {
                out[idx] = e.clone();
            }
        } else {
            index_by_key.insert(key, out.len());
            out.push(e.clone());
        }
    }

    for inc in incoming {
        let key = (inc.scene_id.clone(), inc.detour_intent.trim().to_lowercase());
        if let Some(&idx) = index_by_key.get(&key) {
            if origin_rank(&inc.origin) >= origin_rank(&out[idx].origin) {
                let mut merged = inc.clone();
                for u in &out[idx].sample_utterances {
                    if !merged
                        .sample_utterances
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(u))
                    {
                        merged.sample_utterances.push(u.clone());
                    }
                }
                out[idx] = merged;
            }
        } else {
            index_by_key.insert(key, out.len());
            out.push(inc.clone());
        }
    }

    out
}

/// Canonical disk path for a shareable activity Community Bridge Pack:
/// `<archive_root>/packs/bridges/<safe_activity_id>.bridge.json`.
pub fn bridge_pack_path(archive_root: &Path, activity_id: &str) -> PathBuf {
    archive_root
        .join("packs")
        .join("bridges")
        .join(format!("{}.bridge.json", safe_cache_segment(activity_id)))
}

/// Load a persisted `CommunityBridgePack` for `activity_id`, if present and valid.
pub fn load_community_bridge_pack(
    archive_root: &Path,
    activity_id: &str,
) -> Option<CommunityBridgePack> {
    let raw = fs::read_to_string(bridge_pack_path(archive_root, activity_id)).ok()?;
    serde_json::from_str::<CommunityBridgePack>(&raw).ok()
}

/// Distill a verified detour into `<archive_root>/packs/bridges/<activity_id>.bridge.json`,
/// merging via `merge_bridge_entries` (`origin_rank` precedence) and writing atomically.
pub fn distill_verified_bridge_entry(
    archive_root: &Path,
    activity_id: &str,
    entry: CommunityBridgeEntry,
) -> Result<CommunityBridgePack, String> {
    let clean_id = safe_cache_segment(activity_id);
    let existing = load_community_bridge_pack(archive_root, activity_id).unwrap_or(
        CommunityBridgePack {
            schema_version: BRIDGE_PACK_SCHEMA_VERSION,
            id: format!("org.anamnesis.bridge.{clean_id}"),
            applies_to_activity_id: activity_id.to_string(),
            license: "CC-BY-SA-4.0".to_string(),
            entries: Vec::new(),
        },
    );
    let merged_entries = merge_bridge_entries(&existing.entries, &[entry]);
    let pack = CommunityBridgePack {
        schema_version: BRIDGE_PACK_SCHEMA_VERSION,
        id: existing.id,
        applies_to_activity_id: existing.applies_to_activity_id,
        license: if existing.license.is_empty() {
            "CC-BY-SA-4.0".to_string()
        } else {
            existing.license
        },
        entries: merged_entries,
    };

    let path = bridge_pack_path(archive_root, activity_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(&pack)
        .map_err(|e| format!("Failed to serialize CommunityBridgePack: {}", e))?;
    fs::write(&tmp, json).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })?;
    Ok(pack)
}

/// Structured knowledge gap flagged instead of inventing lore or out-of-scope facts.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGap {
    /// `"character_lore" | "world_lore" | "course_topic"`.
    pub kind: String,
    pub subject_id: String,
    pub topic: String,
}

/// Local-first record logged to `users/<id>/state/creator-signals.jsonl` when a learner touches
/// unauthored lore or course territory. Never leaves the device unless `share_approved` is opted in.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CreatorSignal {
    pub id: String,
    pub created_at: String,
    /// `"character_lore" | "world_lore" | "course_topic"`.
    pub kind: String,
    pub subject_id: String,
    #[serde(default)]
    pub activity_id: String,
    pub topic: String,
    /// Strictly `false` by default; flipped to `true` only via explicit user opt-in.
    #[serde(default)]
    pub share_approved: bool,
}

/// Canonical path of a user's local creator-signals log.
pub fn creator_signals_path(user_state_dir: &Path) -> PathBuf {
    user_state_dir.join("creator-signals.jsonl")
}

/// Load all recorded `CreatorSignal` entries from `users/<id>/state/creator-signals.jsonl`.
pub fn load_creator_signals(user_state_dir: &Path) -> Vec<CreatorSignal> {
    let path = creator_signals_path(user_state_dir);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                serde_json::from_str::<CreatorSignal>(trimmed).ok()
            }
        })
        .collect()
}

/// Append a `CreatorSignal` to `users/<id>/state/creator-signals.jsonl`, deduplicating identical
/// `(kind, subject_id, topic.to_lowercase())` tuples so repeated deflections never spam the inbox.
/// Always forces `share_approved = false` on newly appended signals.
/// Returns `Ok(true)` if newly appended, `Ok(false)` if deduplicated.
pub fn append_creator_signal(
    user_state_dir: &Path,
    gap: &KnowledgeGap,
    activity_id: &str,
) -> Result<bool, String> {
    let topic_norm = gap.topic.trim().to_lowercase();
    if topic_norm.is_empty() {
        return Ok(false);
    }

    let existing = load_creator_signals(user_state_dir);
    if existing.iter().any(|s| {
        s.kind == gap.kind
            && s.subject_id == gap.subject_id
            && s.topic.trim().to_lowercase() == topic_norm
    }) {
        return Ok(false);
    }

    fs::create_dir_all(user_state_dir).map_err(|e| {
        format!(
            "Failed to create state dir {}: {}",
            user_state_dir.display(),
            e
        )
    })?;

    let hash = crate::social::sha256_hex(
        format!("{}|{}|{}", gap.kind, gap.subject_id, topic_norm).as_bytes(),
    );
    let signal = CreatorSignal {
        id: format!("sig-{}", &hash[..12.min(hash.len())]),
        created_at: now_iso(),
        kind: gap.kind.clone(),
        subject_id: gap.subject_id.clone(),
        activity_id: activity_id.to_string(),
        topic: gap.topic.trim().to_string(),
        share_approved: false,
    };

    let path = creator_signals_path(user_state_dir);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Failed to open {}: {}", path.display(), e))?;
    let line = serde_json::to_string(&signal)
        .map_err(|e| format!("Failed to serialize CreatorSignal: {}", e))?;
    writeln!(file, "{}", line)
        .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(true)
}

/// List all persisted `CommunityBridgePack`s under `<archive_root>/packs/bridges/`,
/// skipping macOS AppleDouble `._*` sidecar files.
pub fn list_community_bridge_packs(archive_root: &Path) -> Vec<CommunityBridgePack> {
    let dir = archive_root.join("packs").join("bridges");
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut packs = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if name.starts_with("._") || !name.ends_with(".bridge.json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&p) {
            if let Ok(pack) = serde_json::from_str::<CommunityBridgePack>(&raw) {
                packs.push(pack);
            }
        }
    }
    packs.sort_by(|a, b| a.applies_to_activity_id.cmp(&b.applies_to_activity_id));
    packs
}

/// Commutatively merge an incoming `CommunityBridgePack` into `<archive_root>/packs/bridges/`.
/// Respects `origin_rank` precedence and returns the number of newly added `(scene_id, detour_intent)` entries.
pub fn merge_incoming_bridge_pack(
    archive_root: &Path,
    incoming: &CommunityBridgePack,
) -> Result<usize, String> {
    if incoming.applies_to_activity_id.trim().is_empty() || incoming.entries.is_empty() {
        return Ok(0);
    }
    let existing = load_community_bridge_pack(archive_root, &incoming.applies_to_activity_id);
    let prev_entries = existing
        .as_ref()
        .map(|p| p.entries.as_slice())
        .unwrap_or(&[]);
    let prev_keys: HashSet<(String, String)> = prev_entries
        .iter()
        .map(|e| (e.scene_id.clone(), e.detour_intent.trim().to_lowercase()))
        .collect();

    let merged_entries = merge_bridge_entries(prev_entries, &incoming.entries);
    let added = merged_entries
        .iter()
        .filter(|e| !prev_keys.contains(&(e.scene_id.clone(), e.detour_intent.trim().to_lowercase())))
        .count();

    if existing.as_ref().map(|p| p.entries == merged_entries).unwrap_or(false) {
        return Ok(0);
    }

    let clean_id = safe_cache_segment(&incoming.applies_to_activity_id);
    let pack = CommunityBridgePack {
        schema_version: BRIDGE_PACK_SCHEMA_VERSION,
        id: if incoming.id.trim().is_empty() {
            format!("org.anamnesis.bridge.{clean_id}")
        } else {
            incoming.id.clone()
        },
        applies_to_activity_id: incoming.applies_to_activity_id.clone(),
        license: if incoming.license.trim().is_empty() {
            "CC-BY-SA-4.0".to_string()
        } else {
            incoming.license.clone()
        },
        entries: merged_entries,
    };

    let path = bridge_pack_path(archive_root, &incoming.applies_to_activity_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(&pack)
        .map_err(|e| format!("Failed to serialize CommunityBridgePack: {}", e))?;
    fs::write(&tmp, json).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })?;
    Ok(added)
}

/// Update `share_approved` on one local `CreatorSignal` and rewrite `creator-signals.jsonl` atomically.
pub fn set_creator_signal_share_approved(
    user_state_dir: &Path,
    signal_id: &str,
    approved: bool,
) -> Result<Vec<CreatorSignal>, String> {
    let mut signals = load_creator_signals(user_state_dir);
    let mut found = false;
    for sig in &mut signals {
        if sig.id == signal_id {
            sig.share_approved = approved;
            found = true;
        }
    }
    if !found {
        return Err(format!("Creator signal '{}' not found.", signal_id));
    }
    write_creator_signals_atomic(user_state_dir, &signals)?;
    Ok(signals)
}

/// Merge opted-in incoming `CreatorSignal`s into the local inbox, forcing `share_approved = false`
/// on newly imported signals so learners never re-broadcast peer signals without explicit consent.
pub fn merge_shared_creator_signals(
    user_state_dir: &Path,
    incoming: &[CreatorSignal],
) -> Result<usize, String> {
    let mut existing = load_creator_signals(user_state_dir);
    let mut added = 0usize;
    for sig in incoming {
        if !sig.share_approved {
            continue;
        }
        let topic_norm = sig.topic.trim().to_lowercase();
        if topic_norm.is_empty() {
            continue;
        }
        let dup = existing.iter().any(|e| {
            e.kind == sig.kind
                && e.subject_id == sig.subject_id
                && e.topic.trim().to_lowercase() == topic_norm
        });
        if dup {
            continue;
        }
        let mut copy = sig.clone();
        copy.share_approved = false;
        existing.push(copy);
        added += 1;
    }
    if added > 0 {
        write_creator_signals_atomic(user_state_dir, &existing)?;
    }
    Ok(added)
}

fn write_creator_signals_atomic(
    user_state_dir: &Path,
    signals: &[CreatorSignal],
) -> Result<(), String> {
    fs::create_dir_all(user_state_dir).map_err(|e| {
        format!(
            "Failed to create state dir {}: {}",
            user_state_dir.display(),
            e
        )
    })?;
    let path = creator_signals_path(user_state_dir);
    let tmp = user_state_dir.join("creator-signals.jsonl.tmp");
    let mut buf = String::new();
    for sig in signals {
        let line = serde_json::to_string(sig)
            .map_err(|e| format!("Failed to serialize CreatorSignal: {}", e))?;
        buf.push_str(&line);
        buf.push('\n');
    }
    fs::write(&tmp, buf).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })?;
    Ok(())
}

/// Export a human-author Obsidian inbox stub formatted to match `world/loci/_templates/story-beat.md`.
/// Zero AI-generated lore: writes only structured YAML metadata and the flagged topic prompt.
/// If the stub already exists on disk, returns its path unchanged without overwriting human edits.
pub fn export_creator_signal_obsidian_stub(
    loci_root: &Path,
    signal: &CreatorSignal,
    author_handle: &str,
) -> Result<PathBuf, String> {
    let inbox_dir = loci_root.join("inbox");
    fs::create_dir_all(&inbox_dir)
        .map_err(|e| format!("Failed to create {}: {}", inbox_dir.display(), e))?;
    let slug = safe_cache_segment(&format!("{}-{}", signal.subject_id, signal.id));
    let stub_path = inbox_dir.join(format!("signal-{slug}.md"));
    if stub_path.exists() {
        return Ok(stub_path);
    }
    let clean_topic = signal.topic.replace('"', "'");
    let clean_author = author_handle.trim().replace('"', "'");
    let clean_subject = signal.subject_id.replace('"', "'");
    let clean_activity = signal.activity_id.replace('"', "'");
    let content = format!(
        "---\n\
type: story-beat\n\
id: \"signal-{slug}\"\n\
title: \"Draft: {clean_topic}\"\n\
udc_code: \"\"\n\
location: \"\"\n\
characters: [\"{clean_subject}\"]\n\
trigger_type: manual_draft\n\
trigger_concepts: []\n\
min_stability_days: 0\n\
reward_effect: \"\"\n\
canon_status: inbox\n\
signal_kind: \"{kind}\"\n\
source_activity: \"{clean_activity}\"\n\
author: \"{clean_author}\"\n\
license: CC-BY-SA-4.0\n\
---\n\n\
# Draft: {clean_topic}\n\n\
> Flagged locally during practice (`{kind}` for `{clean_subject}`, activity `{clean_activity}`).\n\
> Please write any lore or dialogue below yourself — Anamnesis never generates canon lore.\n\n\
## Scene Setup\n\
*(Where is the learner, and what introduces \"{clean_topic}\"?)*\n\n\
## Scene / Dialogue\n\
*(Add authored lines and anchors below using the standard beat format.)*\n\n\
<!--\n\
### Beat: opening\n\
- **Speaker:** [[{clean_subject}]]\n\
- **Line:** \"\"\n\
- **Anchor -> `end`:**\n\
  - **Intent:** Respond to the topic\n\
  - **Examples:** \"\" | \"\"\n\
  - **Button:** \"\"\n\
-->\n",
        kind = signal.kind,
    );
    fs::write(&stub_path, content)
        .map_err(|e| format!("Failed to write {}: {}", stub_path.display(), e))?;
    Ok(stub_path)
}

// ---------------------------------------------------------------------------
// Non-destructive OCR & generated-transcript caches (`state/ocr-cache`, `state/transcripts`)
// ---------------------------------------------------------------------------

/// Canonical directory holding cached OCR pages for image-only PDFs (`<archiveRoot>/state/ocr-cache/`).
pub fn ocr_cache_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("ocr-cache")
}

/// Sanitize a cache key or path segment so cache files can never escape their root directory.
fn safe_cache_segment(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .collect();
    let no_dots = clean.replace("..", "_");
    if no_dots.is_empty() {
        "unknown".to_string()
    } else {
        no_dots
    }
}

/// Load cached OCR pages for a PDF identified by its SHA-256 hex digest.
pub fn load_cached_pdf_ocr(archive_root: &Path, pdf_sha256: &str) -> Option<Vec<OcrPageRecord>> {
    let key = safe_cache_segment(pdf_sha256);
    let path = ocr_cache_dir(archive_root).join(format!("{}.json", key));
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<Vec<OcrPageRecord>>(&raw).ok()
}

/// Atomically persist OCR pages for a PDF into `<archiveRoot>/state/ocr-cache/<sha256>.json`.
pub fn save_cached_pdf_ocr(
    archive_root: &Path,
    pdf_sha256: &str,
    pages: &[OcrPageRecord],
) -> Result<(), String> {
    let dir = ocr_cache_dir(archive_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    let key = safe_cache_segment(pdf_sha256);
    let path = dir.join(format!("{}.json", key));
    let tmp = dir.join(format!(".{}.tmp", key));
    let json = serde_json::to_string_pretty(pages)
        .map_err(|e| format!("Failed to serialize OCR cache: {}", e))?;
    fs::write(&tmp, json).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })
}

/// Canonical path for a background-generated `.vtt` transcript (never writes into read-only `courses/`).
pub fn generated_vtt_path(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> PathBuf {
    archive_root
        .join("state")
        .join("transcripts")
        .join(safe_cache_segment(course_id))
        .join(safe_cache_segment(module_id))
        .join(format!("{}.vtt", safe_cache_segment(lesson_id)))
}

/// Persist a generated WebVTT transcript atomically under `state/transcripts/`.
pub fn save_generated_vtt(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
    vtt: &str,
) -> Result<PathBuf, String> {
    let path = generated_vtt_path(archive_root, course_id, module_id, lesson_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let tmp = path.with_extension("vtt.tmp");
    fs::write(&tmp, vtt).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })?;
    Ok(path)
}

/// Fast SHA-256 over a local file's length + head (64 KB) + tail (64 KB) for cache lookup.
pub fn fast_file_sha256(path: &Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const CHUNK: usize = 65_536;
    let mut f = fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut buf = Vec::with_capacity(8 + CHUNK * 2);
    buf.extend_from_slice(&size.to_le_bytes());
    let mut head = vec![0u8; CHUNK.min(size as usize)];
    if !head.is_empty() {
        f.read_exact(&mut head).ok()?;
        buf.extend_from_slice(&head);
    }
    if size > CHUNK as u64 {
        let tail_len = CHUNK.min((size - CHUNK as u64) as usize);
        f.seek(SeekFrom::End(-(tail_len as i64))).ok()?;
        let mut tail = vec![0u8; tail_len];
        f.read_exact(&mut tail).ok()?;
        buf.extend_from_slice(&tail);
    }
    Some(crate::social::sha256_hex(&buf))
}

/// A scanned/image-only PDF awaiting background OCR.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingOcrJob {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub relative_pdf_path: String,
    pub pdf_sha256: String,
}

/// A video/audio lesson missing both archived `.vtt` captions and a generated transcript.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingSttJob {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub relative_media_path: String,
}

/// Scan shelved courses (read-only) to find image-only PDFs needing OCR and uncaptioned media
/// lessons needing background `.vtt` transcription.
pub fn discover_background_indexing_jobs(
    archive_root: &Path,
) -> (Vec<PendingOcrJob>, Vec<PendingSttJob>) {
    let mut ocr_jobs = Vec::new();
    let mut stt_jobs = Vec::new();
    let Ok(courses) = crate::spec::scan_courses(archive_root) else {
        return (ocr_jobs, stt_jobs);
    };

    for course in courses {
        for mo in &course.modules {
            for lesson in &mo.lessons {
                if lesson.is_removed() {
                    continue;
                }
                let mut has_vtt = false;
                let mut media_rel: Option<String> = None;

                for a in &lesson.assets {
                    let clean = a.file.trim().trim_start_matches("./");
                    if clean.is_empty() || clean.starts_with("._") || clean.contains("/._") {
                        continue;
                    }
                    let rel = if clean.contains('/') {
                        clean.to_string()
                    } else {
                        format!("{}/{}/{}", mo.id, lesson.id, clean)
                    };
                    let low = clean.to_ascii_lowercase();
                    if a.asset_type == "captions" || low.ends_with(".vtt") {
                        if let Ok(abs) =
                            crate::spec::resolve_course_file(archive_root, &course.id, &rel)
                        {
                            if abs.is_file() {
                                has_vtt = true;
                            }
                        }
                    } else if crate::analysis::is_av_media_asset(&a.asset_type, clean)
                        && media_rel.is_none()
                    {
                        if let Ok(abs) =
                            crate::spec::resolve_course_file(archive_root, &course.id, &rel)
                        {
                            if abs.is_file() {
                                media_rel = Some(rel);
                            }
                        }
                    } else if a.asset_type == "pdf" || low.ends_with(".pdf") {
                        if let Ok(abs) =
                            crate::spec::resolve_course_file(archive_root, &course.id, &rel)
                        {
                            if abs.is_file() {
                                if let Some(hash) = fast_file_sha256(&abs) {
                                    if load_cached_pdf_ocr(archive_root, &hash).is_none()
                                        && crate::pdf::extract_text(&abs).trim().len() < 32
                                    {
                                        ocr_jobs.push(PendingOcrJob {
                                            course_id: course.id.clone(),
                                            module_id: mo.id.clone(),
                                            lesson_id: lesson.id.clone(),
                                            relative_pdf_path: rel,
                                            pdf_sha256: hash,
                                        });
                                    }
                                }
                            }
                        }
                    }
                }

                if media_rel.is_none() {
                    for name in crate::analysis::FALLBACK_AV_FILENAMES {
                        let rel = format!("{}/{}/{}", mo.id, lesson.id, name);
                        if let Ok(abs) =
                            crate::spec::resolve_course_file(archive_root, &course.id, &rel)
                        {
                            if abs.is_file() {
                                media_rel = Some(rel);
                                break;
                            }
                        }
                    }
                }
                if !has_vtt {
                    let mut vtt_checks: Vec<String> = Vec::new();
                    if let Some(mrel) = &media_rel {
                        if let Some(sib) = crate::analysis::sibling_vtt_name(mrel) {
                            vtt_checks.push(sib);
                        }
                    }
                    for name in crate::analysis::FALLBACK_VTT_FILENAMES {
                        vtt_checks.push((*name).to_string());
                    }
                    for name in vtt_checks {
                        let disk_vtt = format!("{}/{}/{}", mo.id, lesson.id, name);
                        if let Ok(abs) =
                            crate::spec::resolve_course_file(archive_root, &course.id, &disk_vtt)
                        {
                            if abs.is_file() {
                                has_vtt = true;
                                break;
                            }
                        }
                    }
                }
                if let Some(mrel) = media_rel {
                    let gen_vtt =
                        generated_vtt_path(archive_root, &course.id, &mo.id, &lesson.id);
                    if !has_vtt && !gen_vtt.is_file() {
                        stt_jobs.push(PendingSttJob {
                            course_id: course.id.clone(),
                            module_id: mo.id.clone(),
                            lesson_id: lesson.id.clone(),
                            relative_media_path: mrel,
                        });
                    }
                }
            }
        }
    }

    (ocr_jobs, stt_jobs)
}

/// Lightweight deterministic grapheme-to-IPA approximation (German, Spanish, French, Italian
/// + generic Latin fallback) used when no external phoneme aligner model is installed.
fn approx_word_to_ipa(word: &str, language_iso: &str) -> String {
    let low = word.trim().to_lowercase();
    let iso = language_iso.trim().to_ascii_lowercase();
    if iso.starts_with("de") {
        let mut s = low;
        if s.starts_with("st") {
            s.replace_range(0..2, "ʃt");
        } else if s.starts_with("sp") {
            s.replace_range(0..2, "ʃp");
        }
        return s
            .replace("sch", "ʃ")
            .replace("ch", "ç")
            .replace("ei", "aɪ")
            .replace("ai", "aɪ")
            .replace("eu", "ɔʏ")
            .replace("äu", "ɔʏ")
            .replace("ie", "iː")
            .replace('ß', "s")
            .replace("ss", "s")
            .replace('ä', "ɛ")
            .replace('ö', "ø")
            .replace('ü', "y")
            .replace('z', "ts")
            .replace('w', "v");
    }
    if iso.starts_with("es") {
        let mut s = low;
        if s.starts_with('h') && !s.starts_with("hi") {
            s.remove(0);
        }
        return s
            .replace("ll", "ʎ")
            .replace('ñ', "ɲ")
            .replace("ch", "tʃ")
            .replace("qu", "k")
            .replace('j', "x");
    }
    if iso.starts_with("fr") {
        return low
            .replace("eau", "o")
            .replace("au", "o")
            .replace("ou", "u")
            .replace("oi", "wa")
            .replace("ch", "ʃ")
            .replace("gn", "ɲ")
            .replace("qu", "k");
    }
    if iso.starts_with("it") {
        return low
            .replace("gli", "ʎi")
            .replace("gn", "ɲ")
            .replace("sc", "ʃ")
            .replace("ch", "k");
    }
    low
}

fn char_similarity_pct(a: &str, b: &str) -> u8 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() && bc.is_empty() {
        return 100;
    }
    if ac.is_empty() || bc.is_empty() {
        return 0;
    }
    let mut dp = vec![vec![0usize; bc.len() + 1]; ac.len() + 1];
    for (i, row) in dp.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=ac.len() {
        for j in 1..=bc.len() {
            let cost = usize::from(ac[i - 1] != bc[j - 1]);
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
        }
    }
    let dist = dp[ac.len()][bc.len()];
    let max_len = ac.len().max(bc.len());
    (((max_len.saturating_sub(dist)) as f32 / max_len as f32) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u8
}

fn canonical_lang_prefix(language_iso: &str) -> &'static str {
    let iso = language_iso.trim().to_ascii_lowercase();
    if iso.starts_with("de") {
        "de"
    } else if iso.starts_with("es") {
        "es"
    } else if iso.starts_with("fr") {
        "fr"
    } else if iso.starts_with("it") {
        "it"
    } else if iso.starts_with("pt") {
        "pt"
    } else if iso.starts_with("nl") {
        "nl"
    } else {
        "en"
    }
}

fn number_word_for_digit(token: &str, lang: &str) -> Option<&'static str> {
    let table: &[(&str, &str)] = match lang {
        "de" => &[
            ("0", "null"), ("1", "eins"), ("2", "zwei"), ("3", "drei"), ("4", "vier"),
            ("5", "fünf"), ("6", "sechs"), ("7", "sieben"), ("8", "acht"), ("9", "neun"),
            ("10", "zehn"), ("11", "elf"), ("12", "zwölf"), ("13", "dreizehn"), ("14", "vierzehn"),
            ("15", "fünfzehn"), ("16", "sechzehn"), ("17", "siebzehn"), ("18", "achtzehn"),
            ("19", "neunzehn"), ("20", "zwanzig"), ("30", "dreißig"), ("40", "vierzig"),
            ("50", "fünfzig"), ("60", "sechzig"), ("70", "siebzig"), ("80", "achtzig"),
            ("90", "neunzig"), ("100", "hundert"),
        ],
        "es" => &[
            ("0", "cero"), ("1", "uno"), ("2", "dos"), ("3", "tres"), ("4", "cuatro"),
            ("5", "cinco"), ("6", "seis"), ("7", "siete"), ("8", "ocho"), ("9", "nueve"),
            ("10", "diez"), ("11", "once"), ("12", "doce"), ("13", "trece"), ("14", "catorce"),
            ("15", "quince"), ("16", "dieciséis"), ("17", "diecisiete"), ("18", "dieciocho"),
            ("19", "diecinueve"), ("20", "veinte"), ("30", "treinta"), ("40", "cuarenta"),
            ("50", "cincuenta"), ("60", "sesenta"), ("70", "setenta"), ("80", "ochenta"),
            ("90", "noventa"), ("100", "cien"),
        ],
        "fr" => &[
            ("0", "zéro"), ("1", "un"), ("2", "deux"), ("3", "trois"), ("4", "quatre"),
            ("5", "cinq"), ("6", "six"), ("7", "sept"), ("8", "huit"), ("9", "neuf"),
            ("10", "dix"), ("11", "onze"), ("12", "douze"), ("13", "treize"), ("14", "quatorze"),
            ("15", "quinze"), ("16", "seize"), ("17", "dix-sept"), ("18", "dix-huit"),
            ("19", "dix-neuf"), ("20", "vingt"), ("30", "trente"), ("40", "quarante"),
            ("50", "cinquante"), ("60", "soixante"), ("70", "soixante-dix"), ("80", "quatre-vingts"),
            ("90", "quatre-vingt-dix"), ("100", "cent"),
        ],
        "it" => &[
            ("0", "zero"), ("1", "uno"), ("2", "due"), ("3", "tre"), ("4", "quattro"),
            ("5", "cinque"), ("6", "sei"), ("7", "sette"), ("8", "otto"), ("9", "nove"),
            ("10", "dieci"), ("11", "undici"), ("12", "dodici"), ("13", "tredici"), ("14", "quattordici"),
            ("15", "quindici"), ("16", "sedici"), ("17", "diciassette"), ("18", "diciotto"),
            ("19", "diciannove"), ("20", "venti"), ("30", "trenta"), ("40", "quaranta"),
            ("50", "cinquanta"), ("60", "sessanta"), ("70", "settanta"), ("80", "ottanta"),
            ("90", "novanta"), ("100", "cento"),
        ],
        "pt" => &[
            ("0", "zero"), ("1", "um"), ("2", "dois"), ("3", "três"), ("4", "quatro"),
            ("5", "cinco"), ("6", "seis"), ("7", "sete"), ("8", "oito"), ("9", "nove"),
            ("10", "dez"), ("11", "onze"), ("12", "doze"), ("13", "treze"), ("14", "catorze"),
            ("15", "quinze"), ("16", "dezesseis"), ("17", "dezessete"), ("18", "dezoito"),
            ("19", "dezenove"), ("20", "vinte"), ("30", "trinta"), ("40", "quarenta"),
            ("50", "cinquenta"), ("60", "sessenta"), ("70", "setenta"), ("80", "oitenta"),
            ("90", "noventa"), ("100", "cem"),
        ],
        "nl" => &[
            ("0", "nul"), ("1", "een"), ("2", "twee"), ("3", "drie"), ("4", "vier"),
            ("5", "vijf"), ("6", "zes"), ("7", "zeven"), ("8", "acht"), ("9", "negen"),
            ("10", "tien"), ("11", "elf"), ("12", "twaalf"), ("13", "dertien"), ("14", "veertien"),
            ("15", "vijftien"), ("16", "zestien"), ("17", "zeventien"), ("18", "achttien"),
            ("19", "negentien"), ("20", "twintig"), ("30", "dertig"), ("40", "veertig"),
            ("50", "vijftig"), ("60", "zestig"), ("70", "zeventig"), ("80", "tachtig"),
            ("90", "negentig"), ("100", "honderd"),
        ],
        _ => &[
            ("0", "zero"), ("1", "one"), ("2", "two"), ("3", "three"), ("4", "four"),
            ("5", "five"), ("6", "six"), ("7", "seven"), ("8", "eight"), ("9", "nine"),
            ("10", "ten"), ("11", "eleven"), ("12", "twelve"), ("13", "thirteen"), ("14", "fourteen"),
            ("15", "fifteen"), ("16", "sixteen"), ("17", "seventeen"), ("18", "eighteen"),
            ("19", "nineteen"), ("20", "twenty"), ("30", "thirty"), ("40", "forty"),
            ("50", "fifty"), ("60", "sixty"), ("70", "seventy"), ("80", "eighty"),
            ("90", "ninety"), ("100", "hundred"),
        ],
    };
    table.iter().find(|(d, _)| *d == token).map(|(_, w)| *w)
}

fn inflected_one_variants(lang: &str) -> &'static [&'static str] {
    match lang {
        "de" => &["eins", "ein", "eine", "einen", "einem", "einer"],
        "es" | "it" => &["uno", "una", "un"],
        "fr" => &["un", "une"],
        "pt" => &["um", "uma"],
        "nl" => &["een", "één"],
        _ => &["one"],
    }
}

fn digit_for_number_word(word: &str) -> Option<&'static str> {
    let folded = word.replace('ß', "ss");
    match folded.as_str() {
        "0" | "zero" | "null" | "cero" | "zéro" | "nul" => Some("0"),
        "1" | "one" | "eins" | "ein" | "eine" | "einen" | "einem" | "einer" | "uno" | "una"
        | "un" | "une" | "um" | "uma" | "een" | "één" => Some("1"),
        "2" | "two" | "zwei" | "dos" | "deux" | "due" | "dois" | "twee" => Some("2"),
        "3" | "three" | "drei" | "tres" | "trois" | "tre" | "três" | "drie" => Some("3"),
        "4" | "four" | "vier" | "cuatro" | "quatre" | "quattro" | "quatro" => Some("4"),
        "5" | "five" | "fünf" | "funf" | "cinco" | "cinq" | "cinque" | "vijf" => Some("5"),
        "6" | "six" | "sechs" | "seis" | "sei" | "zes" => Some("6"),
        "7" | "seven" | "sieben" | "siete" | "sept" | "sette" | "sete" | "zeven" => Some("7"),
        "8" | "eight" | "acht" | "ocho" | "huit" | "otto" | "oito" => Some("8"),
        "9" | "nine" | "neun" | "nueve" | "neuf" | "nove" | "negen" => Some("9"),
        "10" | "ten" | "zehn" | "diez" | "dix" | "dieci" | "dez" | "tien" => Some("10"),
        "11" | "eleven" | "elf" | "once" | "onze" | "undici" => Some("11"),
        "12" | "twelve" | "zwölf" | "zwolf" | "doce" | "douze" | "dodici" | "doze" | "twaalf" => {
            Some("12")
        }
        "13" | "thirteen" | "dreizehn" | "trece" | "treize" | "tredici" | "treze" | "dertien" => {
            Some("13")
        }
        "14" | "fourteen" | "vierzehn" | "catorce" | "quatorze" | "quattordici" | "veertien" => {
            Some("14")
        }
        "15" | "fifteen" | "fünfzehn" | "quince" | "quinze" | "quindici" | "vijftien" => Some("15"),
        "16" | "sixteen" | "sechzehn" | "dieciséis" | "seize" | "sedici" | "dezesseis"
        | "zestien" => Some("16"),
        "17" | "seventeen" | "siebzehn" | "diecisiete" | "diciassette" | "dezessete"
        | "zeventien" => Some("17"),
        "18" | "eighteen" | "achtzehn" | "dieciocho" | "diciotto" | "dezoito" | "achttien" => {
            Some("18")
        }
        "19" | "nineteen" | "neunzehn" | "diecinueve" | "diciannove" | "dezenove"
        | "negentien" => Some("19"),
        "20" | "twenty" | "zwanzig" | "veinte" | "vingt" | "venti" | "vinte" | "twintig" => {
            Some("20")
        }
        "30" | "thirty" | "dreissig" | "treinta" | "trente" | "trenta" | "trinta" | "dertig" => {
            Some("30")
        }
        "40" | "forty" | "vierzig" | "cuarenta" | "quarante" | "quaranta" | "quarenta"
        | "veertig" => Some("40"),
        "50" | "fifty" | "fünfzig" | "cincuenta" | "cinquante" | "cinquanta" | "cinquenta"
        | "vijftig" => Some("50"),
        "60" | "sixty" | "sechzig" | "sesenta" | "soixante" | "sessanta" | "sessenta"
        | "zestig" => Some("60"),
        "70" | "seventy" | "siebzig" | "setenta" | "settanta" | "zeventig" => Some("70"),
        "80" | "eighty" | "achtzig" | "ochenta" | "ottanta" | "oitenta" | "tachtig" => Some("80"),
        "90" | "ninety" | "neunzig" | "noventa" | "negentig" => Some("90"),
        "100" | "hundred" | "hundert" | "cien" | "cent" | "cento" | "cem" | "honderd" => {
            Some("100")
        }
        _ => None,
    }
}

/// Normalize Whisper orthographic formatting quirks (`ß` -> `ss`, ASCII digits -> spoken words
/// matching `reference_tokens` inflections for `"1"` when provided) without masking real
/// mispronunciations.
fn normalize_spoken_formatting_tokens(
    tokens: &[String],
    language_iso: &str,
    reference_tokens: Option<&[String]>,
) -> Vec<String> {
    let lang = canonical_lang_prefix(language_iso);
    let one_variants = inflected_one_variants(lang);
    tokens
        .iter()
        .map(|tok| {
            let folded = tok.to_lowercase().replace('ß', "ss");
            if folded == "1" {
                if let Some(refs) = reference_tokens {
                    if let Some(matched) = refs.iter().find(|r| one_variants.contains(&r.as_str())) {
                        return matched.clone();
                    }
                }
            }
            if let Some(word) = number_word_for_digit(&folded, lang) {
                word.replace('ß', "ss")
            } else {
                folded
            }
        })
        .collect()
}

/// Align a spoken transcript against expected target text into a syllable/word `PronunciationReport`,
/// attaching the best matching teacher `MediaClip` when provided.
pub fn score_pronunciation_transcript(
    spoken_transcript: &str,
    expected_text: &str,
    language_iso: &str,
    reference_clips: &[MediaClip],
) -> PronunciationReport {
    let tokenize = |t: &str| -> Vec<String> {
        t.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect()
    };
    let cleaned_expected = crate::prosody::strip_prosody_stage_notes(expected_text);
    let raw_expected = tokenize(&cleaned_expected);
    let expected = normalize_spoken_formatting_tokens(&raw_expected, language_iso, None);
    let raw_spoken = tokenize(spoken_transcript);
    let norm_spoken =
        normalize_spoken_formatting_tokens(&raw_spoken, language_iso, Some(&expected));

    // Pre-split any single spoken token that is the exact concatenation of two adjacent expected tokens
    // (e.g. expected `"kennen lernen"` vs Whisper `"kennenlernen"`).
    let mut spoken: Vec<String> = Vec::with_capacity(norm_spoken.len() + 2);
    for sp in norm_spoken {
        let mut split_pair: Option<(String, String)> = None;
        if expected.len() >= 2 {
            for pair in expected.windows(2) {
                if pair[0].chars().count() >= 2
                    && pair[1].chars().count() >= 2
                    && sp.len() == pair[0].len() + pair[1].len()
                    && sp == format!("{}{}", pair[0], pair[1])
                {
                    split_pair = Some((pair[0].clone(), pair[1].clone()));
                    break;
                }
            }
        }
        if let Some((a, b)) = split_pair {
            spoken.push(a);
            spoken.push(b);
        } else {
            spoken.push(sp);
        }
    }

    let mut syllables = Vec::with_capacity(expected.len());
    let mut used = vec![false; spoken.len()];

    for (i, exp) in expected.iter().enumerate() {
        let exp_ipa = approx_word_to_ipa(exp, language_iso);
        // Prefer positional neighborhood first, else best global unused word match.
        let mut best: Option<(usize, usize, String, u8)> = None;
        for (j, sp) in spoken.iter().enumerate() {
            if used[j] {
                continue;
            }
            let sp_ipa = approx_word_to_ipa(sp, language_iso);
            let sim = char_similarity_pct(&exp_ipa, &sp_ipa);
            let bonus_sim = if j == i { sim.saturating_add(1) } else { sim };
            if best
                .as_ref()
                .is_none_or(|(_, _, _, prev)| bonus_sim > *prev)
            {
                best = Some((j, 1, sp_ipa, sim));
            }
        }

        // Also test adjacent unused pairs concatenated for split compounds (e.g. `"Apfel Kuchen"` -> `"Apfelkuchen"`).
        if exp.chars().count() >= 6 && spoken.len() >= 2 {
            let best_single_sim = best.as_ref().map(|(_, _, _, s)| *s).unwrap_or(0);
            for j in 0..(spoken.len() - 1) {
                if used[j] || used[j + 1] {
                    continue;
                }
                let joined = format!("{}{}", spoken[j], spoken[j + 1]);
                let joined_ipa = approx_word_to_ipa(&joined, language_iso);
                let sim = char_similarity_pct(&exp_ipa, &joined_ipa);
                if sim >= 75 && sim >= best_single_sim.saturating_add(12)
                    && best.as_ref().is_none_or(|(_, _, _, prev)| sim > *prev)
                {
                    best = Some((j, 2, joined_ipa, sim));
                }
            }
        }

        let (obs_ipa, score) = match best {
            Some((j, span, sp_ipa, sim)) if sim >= 25 => {
                for slot in used.iter_mut().skip(j).take(span) {
                    *slot = true;
                }
                (sp_ipa, sim)
            }
            _ => (String::new(), 0),
        };
        syllables.push(SyllablePronunciationScore {
            token: raw_expected.get(i).cloned().unwrap_or_else(|| exp.clone()),
            expected_ipa: exp_ipa,
            observed_ipa: obs_ipa,
            score,
        });
    }

    let overall_score = if syllables.is_empty() {
        0
    } else {
        let sum: u32 = syllables.iter().map(|s| s.score as u32).sum();
        (sum / syllables.len() as u32).clamp(0, 100) as u8
    };

    let reference_clip = reference_clips
        .iter()
        .map(|clip| {
            (
                lexical_similarity_score(&cleaned_expected, clip.text.as_deref().unwrap_or("")),
                clip,
            )
        })
        .filter(|(s, _)| *s >= 30)
        .max_by_key(|(s, _)| *s)
        .map(|(_, clip)| clip.clone());

    PronunciationReport {
        overall_score,
        syllables,
        reference_clip,
    }
}

/// Provide concise, encouraging articulatory coaching tips when a learner-accent transcript
/// hits well-known German sound substitutions (e.g. soft `"ch"` `/ç/` heard as `"s"`, or English
/// curled `"r"` + unrounded vowel in `"Brötchen"` heard as `"Polchen"`).
pub fn diagnose_accent_coaching_tips(
    spoken_transcript: &str,
    expected_text: &str,
    language_iso: &str,
) -> Vec<String> {
    if !language_iso.trim().to_ascii_lowercase().starts_with("de") {
        return Vec::new();
    }
    let tokenize = |t: &str| -> Vec<String> {
        t.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect()
    };
    let cleaned_expected = crate::prosody::strip_prosody_stage_notes(expected_text);
    let expected = tokenize(&cleaned_expected);
    let spoken = tokenize(spoken_transcript);
    if expected.is_empty() || spoken.is_empty() {
        return Vec::new();
    }

    let has_soft_ch_after_front_vowel = |word: &str| -> bool {
        let low = word.to_lowercase();
        for (idx, _) in low.match_indices("ch") {
            let before = &low[..idx];
            if before.ends_with("ei")
                || before.ends_with("eu")
                || before.ends_with("äu")
                || before
                    .chars()
                    .next_back()
                    .is_some_and(|c| matches!(c, 'i' | 'e' | 'ä' | 'ö' | 'ü'))
            {
                return true;
            }
        }
        false
    };

    let has_onset_r_rounded = |word: &str| -> bool {
        let chars: Vec<char> = word.chars().collect();
        if chars.len() < 3 {
            return false;
        }
        matches!(chars[0], 'b' | 'p' | 'd' | 't' | 'f' | 'g' | 'k')
            && chars[1] == 'r'
            && matches!(chars[2], 'ö' | 'ü' | 'o')
    };

    let best_match_for = |exp_word: &str| -> (Option<String>, u8) {
        let exp_ipa = approx_word_to_ipa(exp_word, language_iso);
        let mut best: Option<(String, u8)> = None;
        for sp in &spoken {
            let sp_ipa = approx_word_to_ipa(sp, language_iso);
            let sim = char_similarity_pct(&exp_ipa, &sp_ipa);
            if best.as_ref().is_none_or(|(_, prev)| sim > *prev) {
                best = Some((sp.clone(), sim));
            }
        }
        match best {
            Some((w, s)) => (Some(w), s),
            None => (None, 0),
        }
    };

    let mut tips = Vec::new();

    // 1. Soft German "ch" (/ç/) misheard as alveolar "s"/"ss"/"sch" (e.g. "möchte" -> "müsste").
    let mut soft_ch_hit = false;
    for exp in &expected {
        if has_soft_ch_after_front_vowel(exp) {
            let (best_sp, sim) = best_match_for(exp);
            let s_sub = best_sp.as_deref().is_some_and(|w| {
                w.contains('s') || w.contains("sch") || w.contains('ß')
            });
            if sim < 85 && s_sub {
                soft_ch_hit = true;
                break;
            }
        }
    }
    if soft_ch_hit {
        tips.push(
            "For soft German \"ch\" (as in \"möchte\"), arch the middle of your tongue toward the palate like the breathy \"h-y\" at the start of English \"huge\", keeping your tongue tip behind your bottom teeth so it doesn't turn into an \"s\".".to_string(),
        );
    }

    // 2. German onset C+r+ö/ü/o cluster misheard without "r" (e.g. "Brötchen" -> "Polchen").
    let mut r_cluster_hit = false;
    for exp in &expected {
        if has_onset_r_rounded(exp) {
            let (best_sp, sim) = best_match_for(exp);
            let dropped_r = best_sp
                .as_deref()
                .is_none_or(|w| !w.chars().take(3).any(|c| c == 'r'));
            if sim < 85 && dropped_r {
                r_cluster_hit = true;
                break;
            }
        }
    }
    if r_cluster_hit {
        tips.push(
            "For \"Brötchen\", purse your lips forward for \"ö\" (say \"eh\" through rounded \"oo\" lips) and use a light throat or tapped \"r\" right after \"B\" — curling the tongue back for an English \"r\" makes speech models hear \"Pol-\" or \"Bol-\".".to_string(),
        );
    }

    tips.truncate(2);
    tips
}

/// Candidate diagram region detected on a settled video slide or whiteboard frame.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DiagramCrop {
    /// Normalized `[x, y, width, height]` bounding box (`0.0..=1.0`).
    pub crop: [f32; 4],
    #[serde(default)]
    pub caption: String,
}

/// OCR + diagram metadata extracted from a settled video slideshow/whiteboard frame.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VideoSlideRecord {
    pub asset: String,
    pub timestamp_sec: f64,
    #[serde(default)]
    pub ocr_text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub diagrams: Vec<DiagramCrop>,
    #[serde(default)]
    pub frame_dhash: String,
    #[serde(default = "default_tier2_origin")]
    pub origin: String,
}

/// OCR text extracted from a single scanned PDF page into `state/ocr-cache/<hash>.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OcrPageRecord {
    pub page: usize,
    pub text: String,
    #[serde(default = "default_tier2_origin")]
    pub origin: String,
}

/// Syllable/word-level Goodness of Pronunciation (GOP) score.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SyllablePronunciationScore {
    pub token: String,
    pub expected_ipa: String,
    pub observed_ipa: String,
    /// `0..=100`
    pub score: u8,
}

/// Phoneme-aligned pronunciation report with optional link to a teacher clip.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PronunciationReport {
    /// `0..=100`
    pub overall_score: u8,
    #[serde(default)]
    pub syllables: Vec<SyllablePronunciationScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_clip: Option<MediaClip>,
}

/// Grounded turn request sent to Engine 2 (`org.anamnesis.runtime.llm` or local endpoint).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeTurnRequest {
    /// `"quest_railroad"` | `"open_practice"`.
    pub mode: String,
    pub character_id: String,
    #[serde(default)]
    pub character_summary: String,
    #[serde(default)]
    pub allowed_concepts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocab_level: Option<String>,
    #[serde(default)]
    pub current_scene_id: String,
    #[serde(default)]
    pub current_line: String,
    #[serde(default)]
    pub anchors: Vec<BeatAnchor>,
    pub learner_utterance: String,
    #[serde(default)]
    pub subject_udc: String,
    #[serde(default)]
    pub offscreen_arc: String,
    #[serde(default)]
    pub social_relationships: Vec<String>,
    #[serde(default)]
    pub recent_turns: Vec<PracticeTurnRecord>,
    /// Grounded summary of the learner's active courses, levels, and recent/weak concepts.
    #[serde(default)]
    pub learner_context: String,
    /// ISO language code (`"en"`, `"de"`, etc.) the companion MUST respond in.
    #[serde(default)]
    pub response_language: String,
}

/// Grammar-constrained turn response returned by Engine 2.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BridgeTurnResponse {
    pub reply: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routed_next_scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge_gap: Option<KnowledgeGap>,
}

/// Single logged turn in `users/<id>/state/practice-sessions/<sessionId>.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PracticeTurnRecord {
    pub session_id: String,
    pub timestamp: String,
    pub speaker: String,
    pub text: String,
    #[serde(default)]
    pub scene_id: String,
    #[serde(default)]
    pub origin: String,
}

/// One deterministic, zero-hallucination diagnostic note from the classical exoskeleton.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ClassicalDiagnosticNote {
    pub category: String,
    pub observed: String,
    pub suggestion: String,
    pub concept_tag: String,
}

/// Result of checking a generated character reply against the learner's target level.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VocabGuardrailCheck {
    pub passed: bool,
    pub target_level: String,
    #[serde(default)]
    pub over_level_terms: Vec<String>,
    pub avg_sentence_words: f64,
    #[serde(default)]
    pub simplify_hint: String,
}

/// Diagnostic feedback for an open/short-answer learner response (`grading: "assistant"` / `"self"`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OpenResponseFeedback {
    /// `"strong" | "partial" | "needs_review"`
    pub verdict: String,
    pub headline: String,
    pub explanation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_tip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub similarity_pct: Option<u8>,
    #[serde(default)]
    pub classical_notes: Vec<ClassicalDiagnosticNote>,
    #[serde(default)]
    pub clip_hits: Vec<crate::analysis::LibraryClipHit>,
    pub grading_source: String,
    pub origin: String,
}

/// Post-conversation debrief summarizing strengths, patterns, teacher clips, and card ideas.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PracticeSessionDebrief {
    pub session_id: String,
    pub summary: String,
    #[serde(default)]
    pub recurring_patterns: Vec<String>,
    #[serde(default)]
    pub cited_clips: Vec<MediaClip>,
    #[serde(default)]
    pub clip_hits: Vec<crate::analysis::LibraryClipHit>,
    #[serde(default)]
    pub classical_notes: Vec<ClassicalDiagnosticNote>,
    #[serde(default)]
    pub suggested_cards: Vec<String>,
    #[serde(default = "default_tier3_origin")]
    pub origin: String,
}

// ---------------------------------------------------------------------------
// Compact q8 vector helpers + Rung-1 Beat / Bridge matcher
// ---------------------------------------------------------------------------

/// Quantize a float embedding vector into unit-scaled `i8` bytes (`[-127..=127]`).
pub fn quantize_unit_vector_q8(v: &[f32]) -> Vec<i8> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm <= f32::EPSILON {
        return vec![0; v.len()];
    }
    v.iter()
        .map(|x| ((x / norm) * 127.0).round().clamp(-127.0, 127.0) as i8)
        .collect()
}

/// Cosine similarity (`-1.0..=1.0`) between a float query vector and a quantized `i8` vector.
pub fn cosine_similarity_q8(a: &[f32], b_q8: &[i8]) -> f32 {
    if a.is_empty() || a.len() != b_q8.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&fa, &qb) in a.iter().zip(b_q8.iter()) {
        let fb = qb as f32 / 127.0;
        dot += fa * fb;
        na += fa * fa;
        nb += fb * fb;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f32::EPSILON {
        0.0
    } else {
        (dot / denom).clamp(-1.0, 1.0)
    }
}

fn cosine_similarity_f32(a: &[f32], b: &[f32]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&fa, &fb) in a.iter().zip(b.iter()) {
        dot += fa * fb;
        na += fa * fa;
        nb += fb * fb;
    }
    let denom = na.sqrt() * nb.sqrt();
    if denom <= f32::EPSILON {
        0.0
    } else {
        (dot / denom).clamp(-1.0, 1.0)
    }
}

/// Outcome of Rung-1 local matching (`0` LLM compute).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeatMatchOutcome {
    DirectAnchor {
        next_scene: String,
        anchor_index: usize,
        score: u32,
    },
    CommunityBridge {
        reply: String,
        next_scene: String,
        score: u32,
        origin: String,
    },
    NeedsBridge {
        closest_next_scene: Option<String>,
        best_score: u32,
    },
}

fn normalize_tokens_and_bigrams(text: &str) -> HashSet<String> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.replace('ß', "ss"))
        .collect();
    let mut out: HashSet<String> = HashSet::with_capacity(words.len() * 2);
    for w in &words {
        if let Some(d) = digit_for_number_word(w) {
            out.insert(format!("@num:{d}"));
        } else {
            out.insert(w.clone());
        }
    }
    for pair in words.windows(2) {
        let a = digit_for_number_word(&pair[0])
            .map(|d| format!("@num:{d}"))
            .unwrap_or_else(|| pair[0].clone());
        let b = digit_for_number_word(&pair[1])
            .map(|d| format!("@num:{d}"))
            .unwrap_or_else(|| pair[1].clone());
        out.insert(format!("{a} {b}"));
        if pair[0].chars().count() >= 3
            && pair[1].chars().count() >= 3
            && pair[0].chars().all(|c| c.is_alphabetic())
            && pair[1].chars().all(|c| c.is_alphabetic())
        {
            out.insert(format!("{}{}", pair[0], pair[1]));
        }
    }
    out
}

fn lexical_similarity_score(query: &str, candidate: &str) -> u32 {
    let q_norm = query.trim().to_lowercase();
    let c_norm = candidate.trim().to_lowercase();
    if q_norm.is_empty() || c_norm.is_empty() {
        return 0;
    }
    if q_norm == c_norm {
        return 100;
    }
    let q_set = normalize_tokens_and_bigrams(&q_norm);
    let c_set = normalize_tokens_and_bigrams(&c_norm);
    if q_set.is_empty() || c_set.is_empty() {
        return 0;
    }
    let shared = q_set.intersection(&c_set).count() as f32;
    let union = q_set.union(&c_set).count().max(1) as f32;
    let jaccard = shared / union;
    // Coverage rewards concise learner phrases matching a fuller example utterance.
    let coverage = shared / q_set.len().max(1) as f32;
    let word_score = ((jaccard * 0.65 + coverage * 0.35) * 100.0)
        .round()
        .clamp(0.0, 100.0) as u32;
    // Blend universal multi-script character n-grams so typos, missing umlauts, and
    // spaceless scripts (CJK/Thai/Hangul) still match authored beat anchors with zero LLM.
    let ngram = crate::classical_ml::char_ngram_similarity(&q_norm, &c_norm);
    let ngram_blend = ((word_score as f32 * 0.25) + (ngram as f32 * 0.75))
        .round()
        .clamp(0.0, 100.0) as u32;
    word_score.max(ngram_blend)
}

fn fuse_score(lexical: u32, cosine: Option<f32>) -> u32 {
    match cosine {
        Some(c) => {
            let cos_score = (c.max(0.0) * 100.0).round() as u32;
            ((lexical as f32 * 0.4) + (cos_score as f32 * 0.6))
                .round()
                .clamp(0.0, 100.0) as u32
        }
        None => lexical,
    }
}

/// Rung-1 matcher comparing a free-typed/spoken learner utterance against a beat's authored
/// `BeatAnchor`s and any synced `CommunityBridgeEntry` detours, fusing lexical token/bigram
/// similarity (`0..=100`) with cosine similarity (`0..=100`) whenever vectors are supplied.
pub fn match_utterance_to_beat(
    utterance: &str,
    utterance_vec: Option<&[f32]>,
    anchors: &[BeatAnchor],
    anchor_vecs: Option<&[Vec<f32>]>,
    bridges: &[CommunityBridgeEntry],
) -> BeatMatchOutcome {
    let mut best_anchor: Option<(usize, u32)> = None;
    for (idx, anchor) in anchors.iter().enumerate() {
        let mut lex = lexical_similarity_score(utterance, &anchor.intent);
        if let Some(btn) = &anchor.button {
            lex = lex.max(lexical_similarity_score(utterance, btn));
        }
        for ex in &anchor.examples {
            lex = lex.max(lexical_similarity_score(utterance, ex));
        }
        let cos = match (utterance_vec, anchor_vecs.and_then(|vs| vs.get(idx))) {
            (Some(uv), Some(av)) => Some(cosine_similarity_f32(uv, av)),
            _ => None,
        };
        let score = fuse_score(lex, cos);
        if best_anchor.is_none_or(|(_, s)| score > s) {
            best_anchor = Some((idx, score));
        }
    }

    let mut best_bridge: Option<(&CommunityBridgeEntry, u32)> = None;
    for bridge in bridges {
        let mut lex = lexical_similarity_score(utterance, &bridge.detour_intent);
        for ex in &bridge.sample_utterances {
            lex = lex.max(lexical_similarity_score(utterance, ex));
        }
        let cos = match (utterance_vec, bridge.embedding_q8.is_empty()) {
            (Some(uv), false) => Some(cosine_similarity_q8(uv, &bridge.embedding_q8)),
            _ => None,
        };
        let score = fuse_score(lex, cos);
        if best_bridge.is_none_or(|(_, s)| score > s) {
            best_bridge = Some((bridge, score));
        }
    }

    match (best_anchor, best_bridge) {
        (Some((a_idx, a_score)), Some((_, b_score)))
            if a_score >= BEAT_MATCH_THRESHOLD && a_score >= b_score =>
        {
            BeatMatchOutcome::DirectAnchor {
                next_scene: anchors[a_idx].next.clone(),
                anchor_index: a_idx,
                score: a_score,
            }
        }
        (_, Some((bridge, b_score))) if b_score >= BEAT_MATCH_THRESHOLD => {
            BeatMatchOutcome::CommunityBridge {
                reply: bridge.reply.clone(),
                next_scene: bridge.next_scene.clone(),
                score: b_score,
                origin: bridge.origin.clone(),
            }
        }
        (Some((a_idx, a_score)), None) if a_score >= BEAT_MATCH_THRESHOLD => {
            BeatMatchOutcome::DirectAnchor {
                next_scene: anchors[a_idx].next.clone(),
                anchor_index: a_idx,
                score: a_score,
            }
        }
        (a_opt, b_opt) => {
            let (closest_next_scene, best_score) = match (a_opt, b_opt) {
                (Some((a_idx, a_score)), Some((b, b_score))) => {
                    if a_score >= b_score {
                        (Some(anchors[a_idx].next.clone()), a_score)
                    } else {
                        (Some(b.next_scene.clone()), b_score)
                    }
                }
                (Some((a_idx, a_score)), None) => (Some(anchors[a_idx].next.clone()), a_score),
                (None, Some((b, b_score))) => (Some(b.next_scene.clone()), b_score),
                (None, None) => (None, 0),
            };
            BeatMatchOutcome::NeedsBridge {
                closest_next_scene,
                best_score,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Practice session turn logs, guardrails & debrief generator (`Batch 3`)
// ---------------------------------------------------------------------------

/// Canonical path for a conversation session's JSONL log inside `users/<id>/state/practice-sessions/`.
pub fn practice_session_path(user_state_dir: &Path, session_id: &str) -> PathBuf {
    user_state_dir
        .join("practice-sessions")
        .join(format!("{}.jsonl", safe_cache_segment(session_id)))
}

/// Append one `PracticeTurnRecord` line to `users/<id>/state/practice-sessions/<sessionId>.jsonl`.
pub fn append_practice_turn(
    user_state_dir: &Path,
    turn: &PracticeTurnRecord,
) -> Result<(), String> {
    let path = practice_session_path(user_state_dir, &turn.session_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Failed to open {}: {}", path.display(), e))?;
    let line = serde_json::to_string(turn)
        .map_err(|e| format!("Failed to serialize PracticeTurnRecord: {}", e))?;
    writeln!(file, "{}", line)
        .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(())
}

/// Load all persisted `PracticeTurnRecord` entries for `session_id`.
pub fn load_practice_turns(user_state_dir: &Path, session_id: &str) -> Vec<PracticeTurnRecord> {
    let path = practice_session_path(user_state_dir, session_id);
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                None
            } else {
                serde_json::from_str::<PracticeTurnRecord>(trimmed).ok()
            }
        })
        .collect()
}

/// Apply deterministic post-generation guardrails to an Engine-2 reply:
/// caps runaway length cleanly on a sentence boundary and drops any hallucinated `routed_next_scene`
/// not present in `valid_scene_ids`.
pub fn validate_bridge_reply_guardrails(
    resp: &mut BridgeTurnResponse,
    valid_scene_ids: &[String],
    max_chars: usize,
) {
    let cap = if max_chars == 0 { 360 } else { max_chars };
    let mut cleaned = resp.reply.trim().to_string();
    if cleaned.chars().count() > cap {
        let slice: String = cleaned.chars().take(cap).collect();
        if let Some(pos) = slice.rfind(['.', '!', '?']) {
            cleaned = slice[..=pos].trim().to_string();
        } else if let Some(sp) = slice.rfind(' ') {
            cleaned = format!("{}…", slice[..sp].trim());
        } else {
            cleaned = format!("{}…", slice.trim());
        }
    }
    resp.reply = cleaned;

    if let Some(ref target) = resp.routed_next_scene {
        if !valid_scene_ids.iter().any(|id| id == target) {
            resp.routed_next_scene = None;
        }
    }
}

fn extract_si_quantity_unit(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == ',') {
                i += 1;
            }
            let num: String = chars[start..i].iter().collect::<String>().replace(',', ".");
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            let u_start = i;
            while i < chars.len()
                && (chars[i].is_alphabetic() || matches!(chars[i], 'Ω' | 'ω' | 'µ' | 'μ'))
            {
                i += 1;
            }
            let unit: String = chars[u_start..i].iter().collect();
            if !unit.is_empty() {
                out.push((num, unit));
            }
        } else {
            i += 1;
        }
    }
    out
}

fn canonical_si_base_and_prefix(unit: &str) -> Option<(&'static str, &'static str)> {
    match unit {
        "kΩ" | "kohm" | "kOhm" | "kOHM" => Some(("Ω", "k")),
        "MΩ" | "Mohm" | "MOhm" => Some(("Ω", "M")),
        "Ω" | "ohm" | "Ohm" => Some(("Ω", "")),
        "mA" => Some(("A", "m")),
        "A" => Some(("A", "")),
        "µF" | "μF" | "uF" => Some(("F", "µ")),
        "F" => Some(("F", "")),
        "kHz" => Some(("Hz", "k")),
        "MHz" => Some(("Hz", "M")),
        "Hz" => Some(("Hz", "")),
        "mV" => Some(("V", "m")),
        "V" => Some(("V", "")),
        "km" => Some(("m", "k")),
        "mm" => Some(("m", "m")),
        "m" => Some(("m", "")),
        _ => None,
    }
}

/// Fast (`< 0.2 ms`), zero-hallucination deterministic misconception inspector across languages
/// (`811.*`), 3D/Blender (`004.9`), filmmaking (`791`/`77`), and STEM SI unit prefixes (`5*`/`6*`).
pub fn inspect_classical_diagnostics(
    text: &str,
    subject_udc: &str,
    expected_hint: Option<&str>,
) -> Vec<ClassicalDiagnosticNote> {
    let raw = text.trim();
    if raw.is_empty() {
        return Vec::new();
    }
    let low = raw.to_lowercase();
    let padded = format!(
        " {} ",
        low.split(|c: char| !c.is_alphanumeric() && c != '+')
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    );
    let udc = subject_udc.trim();
    let mut notes: Vec<ClassicalDiagnosticNote> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_note = |category: &str, observed: &str, suggestion: &str, concept_tag: &str| {
        let key = format!("{category}:{concept_tag}:{observed}");
        if seen.insert(key) && notes.len() < 4 {
            notes.push(ClassicalDiagnosticNote {
                category: category.to_string(),
                observed: observed.to_string(),
                suggestion: suggestion.to_string(),
                concept_tag: concept_tag.to_string(),
            });
        }
    };

    // 1. German morphology & agreement pitfalls (`811.112.2`).
    if udc.starts_with("811.112.2") {
        let gender_rules: &[(&str, &str, &str)] = &[
            (" die tisch ", "die Tisch", "Tisch is masculine — use `der Tisch` (or `den Tisch` as direct object)."),
            (" das tisch ", "das Tisch", "Tisch is masculine — use `der Tisch` (or `den Tisch` as direct object)."),
            (" der brot ", "der Brot", "Brot is neuter — use `das Brot` or `ein Brot`."),
            (" die brot ", "die Brot", "Brot is neuter — use `das Brot` or `ein Brot`."),
            (" eine brot ", "eine Brot", "Brot is neuter — use `ein Brot`."),
            (" einen brot ", "einen Brot", "Brot is neuter — use `ein Brot`."),
            (" der brötchen ", "der Brötchen", "Nouns ending in `-chen` are always neuter — use `das Brötchen` or `ein Brötchen`."),
            (" eine brötchen ", "eine Brötchen", "Nouns ending in `-chen` are always neuter — use `ein Brötchen`."),
            (" einen brötchen ", "einen Brötchen", "Nouns ending in `-chen` are always neuter — use `ein Brötchen`."),
            (" der wasser ", "der Wasser", "Wasser is neuter — use `das Wasser`."),
            (" die wasser ", "die Wasser", "Wasser is neuter — use `das Wasser`."),
            (" der haus ", "der Haus", "Haus is neuter — use `das Haus`."),
            (" die haus ", "die Haus", "Haus is neuter — use `das Haus`."),
            (" ein karte ", "ein Karte", "Karte is feminine — use `eine Karte`."),
            (" ein tür ", "ein Tür", "Tür is feminine — use `eine Tür`."),
            (" ein frau ", "ein Frau", "Frau is feminine — use `eine Frau`."),
            (" ein tasse ", "ein tasse", "Tasse is feminine — use `eine Tasse`."),
            (" ein flasche ", "ein Flasche", "Flasche is feminine — use `eine Flasche`."),
        ];
        for &(needle, obs, sugg) in gender_rules {
            if padded.contains(needle) {
                push_note("grammar", obs, sugg, "de:grammar:noun-gender");
            }
        }

        let acc_verbs = ["möchte", "kaufe", "nehme", "habe", "hätte gern", "brauche"];
        let masc_nominatives = [
            ("der tisch", "den Tisch"),
            ("der kaffee", "den Kaffee"),
            ("der apfel", "den Apfel"),
            ("der käse", "den Käse"),
            ("der salat", "den Salat"),
        ];
        for v in acc_verbs {
            for (nom, acc) in masc_nominatives {
                let pat = format!(" {v} {nom} ");
                if padded.contains(&pat) {
                    push_note(
                        "grammar",
                        &format!("{v} {nom}"),
                        &format!("After `{v}`, a masculine direct object takes the accusative: `{v} {acc}`."),
                        "de:grammar:accusative",
                    );
                }
            }
        }

        let conj_rules: &[(&str, &str, &str)] = &[
            (" ich möchten ", "ich möchten", "With `ich`, drop the `-n`: use `ich möchte`."),
            (" ich haben ", "ich haben", "With `ich`, conjugate `haben` as `ich habe`."),
            (" ich sein ", "ich sein", "With `ich`, conjugate `sein` as `ich bin`."),
            (" du hat ", "du hat", "With `du`, conjugate `haben` as `du hast`."),
            (" er haben ", "er haben", "With `er/sie/es`, conjugate `haben` as `hat`."),
        ];
        for &(needle, obs, sugg) in conj_rules {
            if padded.contains(needle) {
                push_note("grammar", obs, sugg, "de:grammar:present-conjugation");
            }
        }
    }

    // 2. 3D / Blender checks (`004.9` or explicit modeling keywords).
    let is_3d = udc.starts_with("004.9")
        || low.contains("bevel")
        || low.contains("modifier")
        || low.contains("normals");
    if is_3d {
        let bevel_issue = low.contains("uneven bevel")
            || low.contains("stretched bevel")
            || low.contains("warped modifier");
        if bevel_issue && !low.contains("apply scale") && !low.contains("ctrl+a") {
            push_note(
                "technique",
                "uneven bevel / warped modifier",
                "Try `Ctrl+A` → Apply Scale in Object Mode before beveling so offsets stay uniform.",
                "3d:blender:apply-scale",
            );
        }
        let normals_issue = low.contains("inside out")
            || low.contains("dark shading")
            || low.contains("boolean glitch");
        if normals_issue && !low.contains("normals") && !low.contains("shift+n") {
            push_note(
                "technique",
                "shading / boolean artifact",
                "Press `Shift+N` (Recalculate Normals) in Edit Mode and check for non-manifold edges.",
                "3d:blender:normals",
            );
        }
    }

    // 3. Filmmaking 180-degree shutter rule (`791` / `77`).
    if (udc.starts_with("791") || udc.starts_with("77"))
        && (low.contains("24fps") || low.contains("24 fps"))
        && (low.contains("1/24") || low.contains("1/250") || low.contains("1/500"))
        && !low.contains("staccato")
        && !low.contains("action")
    {
        push_note(
            "technique",
            "24 fps shutter speed mismatch",
            "For natural motion blur at 24 fps, the 180° shutter rule targets ~`1/48s` (or `1/50s`).",
            "film:camera:shutter-angle",
        );
    }

    // 4. SI unit prefix mismatch check (when `expected_hint` is supplied or STEM UDC `5*`/`6*`).
    if let Some(exp) = expected_hint.filter(|s| !s.trim().is_empty()) {
        if udc.starts_with('5') || udc.starts_with('6') || exp.contains('Ω') || exp.contains("ohm") {
            let exp_units = extract_si_quantity_unit(exp);
            let got_units = extract_si_quantity_unit(raw);
            for (en, eu) in &exp_units {
                let Some((ebase, epfx)) = canonical_si_base_and_prefix(eu) else {
                    continue;
                };
                for (gn, gu) in &got_units {
                    if gn == en {
                        if let Some((gbase, gpfx)) = canonical_si_base_and_prefix(gu) {
                            if gbase == ebase && gpfx != epfx {
                                push_note(
                                    "units",
                                    &format!("{gn} {gu}"),
                                    &format!(
                                        "Check the SI unit prefix: expected `{en} {eu}` rather than `{gn} {gu}` (prefixes scale by 10³ / 10⁶)."
                                    ),
                                    "stem:units:prefix-scale",
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    notes
}

/// Fast (`< 0.1 ms`) post-generation vocabulary & sentence-length guardrail checking whether a
/// dialogue reply stays inside the learner's target CEFR / difficulty envelope.
pub fn check_reply_vocab_guardrail(
    archive_root: &Path,
    subject_udc: &str,
    target_level: Option<&str>,
    reply: &str,
) -> VocabGuardrailCheck {
    let level_label = target_level.unwrap_or("").trim().to_string();
    let Some(target_rank) = target_level.and_then(crate::analysis::curriculum_level_rank) else {
        return VocabGuardrailCheck {
            passed: true,
            target_level: level_label,
            over_level_terms: Vec::new(),
            avg_sentence_words: 0.0,
            simplify_hint: String::new(),
        };
    };
    if target_rank >= 3 || reply.trim().is_empty() {
        return VocabGuardrailCheck {
            passed: true,
            target_level: level_label,
            over_level_terms: Vec::new(),
            avg_sentence_words: 0.0,
            simplify_hint: String::new(),
        };
    }

    let words: Vec<String> = reply
        .split(|c: char| !c.is_alphabetic())
        .filter(|w| w.chars().count() >= 2)
        .map(|w| w.to_lowercase())
        .collect();
    let sentences = reply
        .chars()
        .filter(|c| matches!(c, '.' | '!' | '?'))
        .count()
        .max(1);
    let avg_sentence_words = ((words.len() as f64 / sentences as f64) * 10.0).round() / 10.0;

    let mut over_level_terms: Vec<String> = Vec::new();
    let mut above_next_count = 0usize;
    if subject_udc.trim().starts_with("811") {
        if let Some(pack) = crate::lang_pack::load_language_pack_for_udc(archive_root, subject_udc) {
            let mut word_rank: HashMap<&str, u8> = HashMap::new();
            for (band, rank) in [("A1", 0u8), ("A2", 1), ("B1", 2), ("B2", 3), ("C1", 4)] {
                if let Some(list) = pack.cefr_vocab.get(band) {
                    for w in list {
                        word_rank.entry(w.as_str()).or_insert(rank);
                    }
                }
            }
            let mut seen = HashSet::new();
            let mut a2_plus_hits = Vec::new();
            for w in &words {
                if let Some(&r) = word_rank.get(w.as_str()) {
                    if r > target_rank + 1 && seen.insert(w.clone()) {
                        over_level_terms.push(w.clone());
                    }
                    if target_rank == 0 && r >= 1 {
                        above_next_count += 1;
                        if !a2_plus_hits.contains(w) {
                            a2_plus_hits.push(w.clone());
                        }
                    }
                }
            }
            if target_rank == 0 && above_next_count >= 3 && over_level_terms.is_empty() {
                over_level_terms = a2_plus_hits;
            }
        }
    }

    let length_exceeded = words.len() >= 14
        && ((target_rank == 0 && avg_sentence_words > 16.0)
            || (target_rank == 1 && avg_sentence_words > 21.0));
    let passed = over_level_terms.is_empty() && !length_exceeded;

    let simplify_hint = if passed {
        String::new()
    } else {
        let max_wps = if target_rank == 0 { 12 } else { 16 };
        let mut msg = format!(
            "Rewrite simpler for a {level_label} learner using short sentences (max {max_wps} words/sentence)."
        );
        if !over_level_terms.is_empty() {
            msg.push_str(&format!(
                " Replace these advanced words with everyday equivalents: {}.",
                over_level_terms.join(", ")
            ));
        }
        msg
    };

    VocabGuardrailCheck {
        passed,
        target_level: level_label,
        over_level_terms,
        avg_sentence_words,
        simplify_hint,
    }
}

/// Build a deterministic post-session debrief (`0` LLM required) summarizing turn stats,
/// classical diagnostic notes, exercised concepts, flagged knowledge gaps, matching teacher clips,
/// and flashcard suggestions.
pub fn build_practice_session_debrief(
    archive_root: &Path,
    session_id: &str,
    turns: &[PracticeTurnRecord],
    target_concepts: &[String],
    flagged_gaps: &[String],
) -> PracticeSessionDebrief {
    build_practice_session_debrief_with_context(
        archive_root,
        session_id,
        turns,
        "",
        target_concepts,
        flagged_gaps,
        None,
    )
}

/// Context-aware debrief builder running classical diagnostics + optional Tier 2 semantic clip retrieval.
pub fn build_practice_session_debrief_with_context(
    archive_root: &Path,
    session_id: &str,
    turns: &[PracticeTurnRecord],
    subject_udc: &str,
    target_concepts: &[String],
    flagged_gaps: &[String],
    query_vec: Option<&[f32]>,
) -> PracticeSessionDebrief {
    let learner_turns: Vec<&PracticeTurnRecord> = turns
        .iter()
        .filter(|t| t.speaker.eq_ignore_ascii_case("learner") || t.speaker.eq_ignore_ascii_case("you"))
        .collect();
    let total_words: usize = learner_turns
        .iter()
        .map(|t| t.text.split_whitespace().count())
        .sum();
    let avg_words = if learner_turns.is_empty() {
        0
    } else {
        (total_words as f32 / learner_turns.len() as f32).round() as usize
    };

    let joined_learner = learner_turns
        .iter()
        .map(|t| t.text.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ");

    let mut exercised: Vec<String> = Vec::new();
    for c in target_concepts {
        let label = c
            .rsplit(':')
            .next()
            .unwrap_or(c)
            .replace(['-', '_'], " ")
            .to_lowercase();
        if !label.is_empty() && joined_learner.contains(&label) {
            exercised.push(c.clone());
        }
    }

    let mut classical_notes: Vec<ClassicalDiagnosticNote> = Vec::new();
    let mut seen_notes: HashSet<String> = HashSet::new();
    for lt in &learner_turns {
        for note in inspect_classical_diagnostics(&lt.text, subject_udc, None) {
            let key = format!("{}:{}", note.category, note.observed);
            if seen_notes.insert(key) && classical_notes.len() < 4 {
                classical_notes.push(note);
            }
        }
    }

    let mut recurring_patterns: Vec<String> = Vec::new();
    if learner_turns.is_empty() {
        recurring_patterns.push("No learner turns logged yet—try replying freely to get tailored feedback.".to_string());
    } else if avg_words <= 2 {
        recurring_patterns.push("Replies averaged 1–2 words; try extending with one extra detail next round.".to_string());
    }
    if !exercised.is_empty() {
        recurring_patterns.push(format!("Exercised concepts: {}.", exercised.join(", ")));
    }
    for note in &classical_notes {
        recurring_patterns.push(format!("{} → {}", note.observed, note.suggestion));
    }
    for gap in flagged_gaps.iter().take(3) {
        let clean = gap.trim();
        if !clean.is_empty() {
            recurring_patterns.push(format!("Flagged lore/topic gap: \"{}\".", clean));
        }
    }

    // Search library clips for relevant teacher video/audio/PDF references (max 3).
    let mut query_terms: Vec<String> = Vec::new();
    for note in classical_notes.iter().take(2) {
        query_terms.push(
            note.concept_tag
                .rsplit(':')
                .next()
                .unwrap_or(&note.concept_tag)
                .replace(['-', '_'], " "),
        );
    }
    for c in target_concepts.iter().take(2) {
        query_terms.push(c.rsplit(':').next().unwrap_or(c).replace(['-', '_'], " "));
    }
    for lt in learner_turns.iter().rev().take(2) {
        query_terms.push(lt.text.clone());
    }
    let mut cited_clips: Vec<MediaClip> = Vec::new();
    let mut clip_hits: Vec<crate::analysis::LibraryClipHit> = Vec::new();
    let mut seen_clip_keys: HashSet<String> = HashSet::new();
    for q in &query_terms {
        if cited_clips.len() >= 3 {
            break;
        }
        let hits = crate::analysis::search_library_clips(archive_root, q, query_vec, 2);
        for h in hits {
            if cited_clips.len() >= 3 {
                break;
            }
            let start_s = h.start_sec.unwrap_or(0.0);
            let end_s = h.end_sec.unwrap_or(start_s);
            let key = format!("{}:{}:{}", h.course_id, h.lesson_id, start_s.round() as u64);
            if seen_clip_keys.insert(key) {
                cited_clips.push(MediaClip {
                    asset: format!("{} / {}", h.course_title, h.lesson_title),
                    start: start_s,
                    end: end_s,
                    text: Some(h.snippet.clone()),
                });
                clip_hits.push(h);
            }
        }
    }

    let mut suggested_cards: Vec<String> = Vec::new();
    let mut seen_cards: HashSet<String> = HashSet::new();
    for note in classical_notes.iter().take(2) {
        let card = format!("Fix `{}` — {}", note.observed, note.suggestion);
        if seen_cards.insert(card.to_lowercase()) {
            suggested_cards.push(card);
        }
    }
    for (idx, lt) in learner_turns.iter().enumerate() {
        if suggested_cards.len() >= 3 {
            break;
        }
        let clean = lt.text.trim();
        if clean.split_whitespace().count() >= 3 && seen_cards.insert(clean.to_lowercase()) {
            let prompt = if idx > 0 {
                format!("Recall phrasing: \"{}\"", clean)
            } else {
                format!("Practice opener: \"{}\"", clean)
            };
            suggested_cards.push(prompt);
        }
    }
    for gap in flagged_gaps.iter().take(2) {
        if suggested_cards.len() >= 3 {
            break;
        }
        let g = gap.trim();
        if !g.is_empty() && seen_cards.insert(g.to_lowercase()) {
            suggested_cards.push(format!("Follow-up topic: \"{}\"", g));
        }
    }

    let summary = if learner_turns.is_empty() {
        "Conversation ended with no spoken or typed learner turns yet.".to_string()
    } else {
        format!(
            "Completed {} learner turn(s) (avg {} words/turn), touched {} target concept(s), and flagged {} gap(s).",
            learner_turns.len(),
            avg_words,
            exercised.len(),
            flagged_gaps.len()
        )
    };

    let origin = if query_vec.is_some() && !clip_hits.is_empty() {
        "tier2"
    } else {
        "tier1"
    };

    PracticeSessionDebrief {
        session_id: session_id.to_string(),
        summary,
        recurring_patterns,
        cited_clips,
        clip_hits,
        classical_notes,
        suggested_cards,
        origin: origin.to_string(),
    }
}

/// Pure-Rust diagnostic evaluator for open/short-answer responses (`text.short` / self-check).
pub fn build_classical_open_response_feedback(
    archive_root: &Path,
    subject_udc: &str,
    prompt: &str,
    learner_response: &str,
    expected_answer: Option<&str>,
    teacher_notes: Option<&str>,
    query_vec: Option<&[f32]>,
) -> OpenResponseFeedback {
    let resp = learner_response.trim();
    let classical_notes = inspect_classical_diagnostics(resp, subject_udc, expected_answer);

    let (similarity_pct, verdict, headline, explanation) =
        if let Some(exp) = expected_answer.map(str::trim).filter(|s| !s.is_empty()) {
            let sim = crate::classical_ml::char_ngram_similarity(resp, exp).min(100) as u8;
            let v = if sim >= 85 && classical_notes.is_empty() {
                "strong"
            } else if sim >= 55 {
                "partial"
            } else {
                "needs_review"
            };
            let hl = match v {
                "strong" => "Right on target".to_string(),
                "partial" => format!("Close ({sim}% match) — worth refining"),
                _ => format!("Needs a quick review ({sim}% match)"),
            };
            let mut ex = if let Some(first_note) = classical_notes.first() {
                first_note.suggestion.clone()
            } else if v == "strong" {
                "Your answer matches the expected phrasing cleanly.".to_string()
            } else {
                format!("Compare your phrasing with the expected answer: \"{exp}\".")
            };
            if let Some(tn) = teacher_notes.map(str::trim).filter(|s| !s.is_empty()) {
                ex.push_str(&format!(" Note: {tn}"));
            }
            (Some(sim), v, hl, ex)
        } else {
            let words = resp.split_whitespace().count();
            let v = if !classical_notes.is_empty() {
                "partial"
            } else if words >= 3 {
                "strong"
            } else {
                "needs_review"
            };
            let hl = match v {
                "strong" => "Solid self-check response".to_string(),
                "partial" => "Good start — spotted a pattern to polish".to_string(),
                _ => "Try expanding your answer".to_string(),
            };
            let ex = if let Some(first_note) = classical_notes.first() {
                first_note.suggestion.clone()
            } else if let Some(tn) = teacher_notes.map(str::trim).filter(|s| !s.is_empty()) {
                tn.to_string()
            } else {
                "No fixed answer key is attached; check your phrasing against the linked lesson clip below.".to_string()
            };
            (None, v, hl, ex)
        };

    let clip_query = expected_answer
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(prompt);
    let clip_hits = crate::analysis::search_library_clips(archive_root, clip_query, query_vec, 2);
    let next_tip = classical_notes.first().map(|n| n.suggestion.clone());
    let origin = if query_vec.is_some() && !clip_hits.is_empty() {
        "tier2"
    } else {
        "tier1"
    };

    OpenResponseFeedback {
        verdict: verdict.to_string(),
        headline,
        explanation,
        next_tip,
        similarity_pct,
        classical_notes,
        clip_hits,
        grading_source: if expected_answer.is_some() {
            "key".to_string()
        } else {
            "self".to_string()
        },
        origin: origin.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Dynamic Course-Anchored & Vault Practice Scenarios (0-LLM deterministic)
// ---------------------------------------------------------------------------

/// A playable conversation practice scenario derived deterministically either from an authored
/// `world/loci/story-beats/*.md` quest (`origin: "vault"`) or from an archived course lesson
/// (`origin: "course"`). Zero AI-generated canon lore: every concept, phrase, and anchor comes
/// straight from the human-authored course files or vault markdown.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CoursePracticeScenario {
    pub id: String,
    /// `"vault" | "course"`.
    pub origin: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_title: Option<String>,
    /// `"languages" | "computing" | "arts" | "science" | "all"`.
    pub subject_wing: String,
    #[serde(default)]
    pub udc_code: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub level: String,
    /// Situational venue inferred from lesson keywords (`"bakery"`, `"cafe"`, `"market"`, `"studio"`, `"library_nook"`, etc.).
    #[serde(default)]
    pub venue: String,
    pub character_id: String,
    pub character_name: String,
    /// `"fem" | "masc"`.
    #[serde(default = "default_voice_style")]
    pub voice_style: String,
    #[serde(default)]
    pub character_summary: String,
    #[serde(default)]
    pub concepts: Vec<String>,
    pub activity: Activity,
    #[serde(default)]
    pub bridges: Vec<CommunityBridgeEntry>,
}

fn default_voice_style() -> String {
    "fem".to_string()
}

fn wing_for_udc_code(udc: &str) -> &'static str {
    let u = udc.trim();
    if u.starts_with("81") || u.starts_with('8') {
        "languages"
    } else if u.starts_with("004") || u.starts_with("00") || u.starts_with("62") {
        "computing"
    } else if u.starts_with('7') {
        "arts"
    } else if u.starts_with('5') || u.starts_with('6') {
        "science"
    } else {
        "all"
    }
}

fn infer_language_iso_for_course(udc: &str, title: &str, native_language: &str) -> String {
    let u = udc.trim();
    if u.starts_with("811.112.2") {
        return "de".to_string();
    }
    if u.starts_with("811.133.1") {
        return "fr".to_string();
    }
    if u.starts_with("811.134.2") {
        return "es".to_string();
    }
    if u.starts_with("811.131.1") {
        return "it".to_string();
    }
    if u.starts_with("811.134.3") {
        return "pt".to_string();
    }
    if u.starts_with("811.521") {
        return "ja".to_string();
    }
    if u.starts_with("811.531") {
        return "ko".to_string();
    }
    if u.starts_with("811.581") {
        return "zh".to_string();
    }
    if u.starts_with("811.111") {
        return "en".to_string();
    }
    if u.starts_with("811.112.5") {
        return "nl".to_string();
    }
    if u.starts_with("811.161.1") {
        return "ru".to_string();
    }
    if u.starts_with("811.411.21") {
        return "ar".to_string();
    }
    let low = title.to_ascii_lowercase();
    for (kw, iso) in [
        ("german", "de"),
        ("deutsch", "de"),
        ("french", "fr"),
        ("français", "fr"),
        ("spanish", "es"),
        ("español", "es"),
        ("italian", "it"),
        ("portuguese", "pt"),
        ("japanese", "ja"),
        ("korean", "ko"),
        ("chinese", "zh"),
        ("mandarin", "zh"),
        ("dutch", "nl"),
        ("russian", "ru"),
        ("arabic", "ar"),
    ] {
        if low.contains(kw) {
            return iso.to_string();
        }
    }
    let nat = native_language.trim().to_ascii_lowercase();
    if nat.is_empty() {
        "en".to_string()
    } else {
        nat
    }
}

fn infer_cefr_or_level(course_title: &str, lesson_title: &str, fallback: Option<&str>) -> String {
    if let Some(f) = fallback {
        let clean = f.trim();
        if !clean.is_empty() {
            return clean.to_string();
        }
    }
    let combined = format!("{} {}", course_title, lesson_title).to_ascii_uppercase();
    for lvl in ["A1", "A2", "B1", "B2", "C1", "C2"] {
        if combined
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == lvl)
        {
            return lvl.to_string();
        }
    }
    let low = combined.to_ascii_lowercase();
    if low.contains("beginner") || low.contains("starter") || low.contains("foundation") || low.contains("primer") {
        "Beginner".to_string()
    } else if low.contains("intermediate") {
        "Intermediate".to_string()
    } else if low.contains("advanced") {
        "Advanced".to_string()
    } else {
        String::new()
    }
}

fn infer_scenario_venue(udc: &str, text: &str) -> String {
    let low = text.to_ascii_lowercase();
    let checks: &[(&[&str], &str)] = &[
        (&["bakery", "bäckerei", "boulangerie", "bread", "brötchen", "brot"], "bakery"),
        (&["cafe", "café", "coffee", "kaffee", "restaurant", "menu", "speisekarte", "order", "bestell"], "cafe"),
        (&["grocery", "supermarket", "market", "markt", "shop", "store", "einkauf", "buy", "kaufen", "price", "preis"], "market"),
        (&["train", "bahnhof", "airport", "travel", "reise", "ticket", "bus", "subway", "hotel"], "transit_hub"),
        (&["park", "garden", "garten", "weather", "wetter", "picnic", "walk", "spazier"], "garden"),
        (&["blender", "3d", "modeling", "mesh", "shader", "render", "cad", "kicad", "circuit", "godot", "code", "python", "rust"], "studio"),
        (&["film", "camera", "lighting", "audio", "music", "podcast", "sound", "edit", "video"], "studio"),
    ];
    for (keywords, venue) in checks {
        if keywords.iter().any(|k| low.contains(k)) {
            return (*venue).to_string();
        }
    }
    if udc.starts_with("004") || udc.starts_with('7') {
        "studio".to_string()
    } else {
        "library_nook".to_string()
    }
}

fn pick_companion_for_course(
    world: &LociWorldSnapshot,
    udc: &str,
    subject_wing: &str,
    venue: &str,
) -> (String, String, String, String) {
    // 1. Prefer a human-authored `world/loci/characters/` match for this UDC branch or subject.
    if let Some(ch) = world.characters.iter().find(|c| {
        !c.is_template
            && (c.udc_codes.iter().any(|u| {
                let u = u.trim();
                !u.is_empty() && (udc.starts_with(u) || u.starts_with(udc) || u.chars().next() == udc.chars().next())
            }) || c.subjects.iter().any(|s| s.eq_ignore_ascii_case(subject_wing)))
    }) {
        let style = match ch.voice_spectrum {
            Some(v) if v < -0.15 => "masc",
            _ => "fem",
        };
        return (
            ch.id.clone(),
            ch.name.clone(),
            style.to_string(),
            ch.role.clone(),
        );
    }

    // 2. Otherwise fall back to clean neutral mentor presets (zero invented lore).
    if subject_wing == "languages" {
        if venue == "bakery" || venue == "cafe" || venue == "market" {
            return (
                "marta".to_string(),
                "Marta".to_string(),
                "fem".to_string(),
                "Warm neighborhood mentor for everyday conversation practice.".to_string(),
            );
        }
        return (
            "marta".to_string(),
            "Marta".to_string(),
            "fem".to_string(),
            "Patient language companion focused on natural phrasing.".to_string(),
        );
    }
    if subject_wing == "computing" || venue == "studio" {
        if udc.starts_with("78") || udc.starts_with("791") {
            return (
                "lukas".to_string(),
                "Lukas".to_string(),
                "masc".to_string(),
                "Calm audio & filmmaking collaborator focused on hands-on craft.".to_string(),
            );
        }
        return (
            "kira".to_string(),
            "Kira".to_string(),
            "fem".to_string(),
            "Patient creative workbench mentor focused on clear fundamentals.".to_string(),
        );
    }
    (
        "sol".to_string(),
        "Sol".to_string(),
        "masc".to_string(),
        "Library archivist companion for calm concept check-ins.".to_string(),
    )
}

/// Fast multi-language detector distinguishing `en`, `de`, `es`, `fr`, `it`, `pt`, `nl`,
/// `ja`, `ko`, `zh`, `ru`, and `ar`. Designed so a single quoted foreign noun inside an English
/// sentence (e.g. `"What does Brötchen mean?"`) still resolves to `"en"`, while natural German
/// sentences (`"Guten Morgen! Ich möchte ein Brötchen, bitte."`) resolve cleanly to `"de"`.
pub fn detect_text_language_iso(text: &str, candidate_isos: &[&str], fallback_iso: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return fallback_iso.to_string();
    }
    if trimmed.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)) {
        return "ja".to_string();
    }
    if trimmed.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c)) {
        return "ko".to_string();
    }
    if trimmed.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return "zh".to_string();
    }
    if trimmed.chars().any(|c| ('\u{0400}'..='\u{04ff}').contains(&c)) {
        return "ru".to_string();
    }
    if trimmed.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c)) {
        return "ar".to_string();
    }

    const EN_WORDS: &[&str] = &[
        "the", "and", "is", "are", "you", "your", "what", "how", "why", "where", "when",
        "would", "could", "should", "ready", "practice", "own", "words", "this", "that",
        "with", "from", "about", "mean", "please", "thank", "thanks", "hello", "hey",
        "can", "will", "not", "for", "have", "has", "was", "were", "does", "did", "tell",
        "me", "my", "we", "our", "talk", "working", "want", "like", "know", "welcome",
    ];
    const DE_WORDS: &[&str] = &[
        "ich", "du", "sie", "wir", "ihr", "und", "oder", "ist", "sind", "war", "bin",
        "ein", "eine", "einen", "einem", "einer", "der", "die", "das", "den", "dem", "des",
        "nicht", "bitte", "danke", "hallo", "guten", "morgen", "tag", "abend", "wie", "was",
        "wo", "wann", "warum", "wer", "möchte", "hätte", "gern", "kann", "können", "mit",
        "von", "für", "auf", "aus", "über", "zu", "zum", "zur", "auch", "noch", "schon",
        "mir", "mich", "dir", "dich", "geht", "heißt", "üben", "zusammen", "kurzen", "satz",
        "mein", "meine", "dein", "deine", "wollen", "probier", "sehr", "gut", "ja", "nein",
    ];
    const ES_WORDS: &[&str] = &[
        "el", "la", "los", "las", "un", "una", "y", "es", "son", "estoy", "está", "hola",
        "gracias", "por", "favor", "qué", "cómo", "dónde", "cuándo", "quiero", "puedo",
        "con", "para", "del", "pero", "muy", "buenos", "días", "yo", "tú", "nosotros",
    ];
    const FR_WORDS: &[&str] = &[
        "le", "la", "les", "un", "une", "des", "et", "est", "sont", "je", "tu", "nous",
        "vous", "bonjour", "merci", "oui", "non", "pas", "que", "qui", "quoi", "comment",
        "avec", "pour", "dans", "sur", "très", "bien", "suis", "veux", "peux", "voudrais",
    ];
    const IT_WORDS: &[&str] = &[
        "il", "lo", "la", "gli", "le", "un", "una", "ciao", "grazie", "per", "favore",
        "sono", "sei", "come", "dove", "quando", "voglio", "posso", "con", "molto", "bene",
    ];
    const PT_WORDS: &[&str] = &[
        "o", "a", "os", "as", "um", "uma", "olá", "obrigado", "obrigada", "por", "favor",
        "estou", "está", "você", "não", "sim", "como", "onde", "quero", "posso", "com",
    ];
    const NL_WORDS: &[&str] = &[
        "het", "een", "ik", "jij", "wij", "is", "zijn", "niet", "hallo", "dank", "dankjewel",
        "alsjeblieft", "hoe", "wat", "waar", "met", "voor", "van", "naar", "kan", "wil",
    ];

    let mut scores: HashMap<&'static str, i32> = HashMap::new();
    let table: &[(&'static str, &[&str])] = &[
        ("en", EN_WORDS),
        ("de", DE_WORDS),
        ("es", ES_WORDS),
        ("fr", FR_WORDS),
        ("it", IT_WORDS),
        ("pt", PT_WORDS),
        ("nl", NL_WORDS),
    ];
    let mut word_count = 0usize;
    for raw in trimmed.split(|c: char| !c.is_alphabetic()) {
        if raw.is_empty() {
            continue;
        }
        word_count += 1;
        let low = raw.to_lowercase();
        for &(iso, dict) in table {
            if dict.iter().any(|&w| w == low) {
                *scores.entry(iso).or_insert(0) += 3;
            }
        }
    }

    // Small capped diacritic nudge so a single quoted German word (`"What does Brötchen mean?"`)
    // never flips an English sentence to German.
    if trimmed.chars().any(|c| matches!(c, 'ä' | 'ö' | 'ü' | 'ß' | 'Ä' | 'Ö' | 'Ü')) {
        *scores.entry("de").or_insert(0) += 2;
    }
    if trimmed.chars().any(|c| matches!(c, 'ñ' | '¿' | '¡')) {
        *scores.entry("es").or_insert(0) += 2;
    }
    if trimmed.chars().any(|c| matches!(c, 'œ' | 'ç')) {
        *scores.entry("fr").or_insert(0) += 2;
    }

    // Slightly favor candidate ISOs only as a gentle tie-breaker.
    for &cand in candidate_isos {
        let base = cand.split(['-', '_']).next().unwrap_or(cand).to_ascii_lowercase();
        if let Some((k, _)) = table.iter().find(|(iso, _)| *iso == base) {
            if scores.contains_key(k) {
                *scores.entry(k).or_insert(0) += 1;
            }
        }
    }

    if let Some((&best_iso, &best_score)) = scores.iter().max_by_key(|(_, &s)| s) {
        if best_score >= 3 || (word_count <= 2 && best_score >= 2) {
            return best_iso.to_string();
        }
    }
    let clean_fb = fallback_iso
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("en")
        .to_ascii_lowercase();
    if clean_fb.is_empty() {
        "en".to_string()
    } else {
        clean_fb
    }
}

/// Resolve which nearby NPC the learner is **directly addressing** (vocative), distinguishing
/// direct calls (`"Hey Kira, what is Marta working on?"` -> `"kira"`) from third-person mentions
/// (`"What is Marta working on?"` -> keeps `current_target_id`).
pub fn resolve_addressed_character(
    utterance: &str,
    nearby_characters: &[(String, String)],
    current_target_id: &str,
) -> String {
    if nearby_characters.is_empty() {
        return current_target_id.to_string();
    }
    let clean = utterance.trim();
    if clean.is_empty() {
        return current_target_id.to_string();
    }
    let low = clean.to_lowercase();

    const LEADING_GREETINGS: &[&str] = &[
        "guten morgen", "guten tag", "guten abend", "excuse me", "entschuldigung",
        "hey there", "hi there", "hello", "hallo", "hey", "hi", "yo", "ok", "okay",
        "servus", "moin", "grüß gott", "sag mal", "tell me",
    ];
    const TRAILING_GREETINGS: &[&str] = &[
        "danke", "thanks", "thank you", "bitte", "please", "hallo", "hey", "hi",
    ];
    const THIRD_PERSON_BEFORE: &[&str] = &[
        "about", "with", "from", "for", "of", "to", "at", "like", "know", "seen",
        "see", "ask", "tell", "called", "named", "where", "is", "does", "did", "was",
        "über", "mit", "von", "für", "bei", "nach", "zu", "ist", "hat", "macht", "wo",
    ];

    // Normalize leading greeting strip.
    let mut after_greeting = low.as_str();
    for g in LEADING_GREETINGS {
        if let Some(rest) = after_greeting.strip_prefix(g) {
            let trimmed_rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',' || c == '!' || c == '.');
            if !trimmed_rest.is_empty() {
                after_greeting = trimmed_rest;
                break;
            }
        }
    }

    // 1. Check leading vocative: `<Name>` (or `<Greeting> <Name>`) at the start.
    //    Exclude `"Marta is ..."` (3rd-person statement) by skipping verb-following bare names unless comma/greeting preceded!
    let had_greeting = after_greeting.len() < low.len();
    for (cid, cname) in nearby_characters {
        let name_low = cname.trim().to_lowercase();
        let short_name = name_low.split_whitespace().next().unwrap_or(&name_low);
        for candidate in [name_low.as_str(), short_name] {
            if candidate.len() < 2 {
                continue;
            }
            if let Some(rest) = after_greeting.strip_prefix(candidate) {
                let first_sep = rest.chars().next();
                let is_voc_punct = matches!(first_sep, None | Some(',') | Some('!') | Some(':') | Some('?') | Some('.'));
                let after_ws = rest.trim_start();
                let next_word = after_ws
                    .split(|c: char| !c.is_alphabetic())
                    .next()
                    .unwrap_or("");
                let is_third_person_verb = matches!(
                    next_word,
                    "is" | "was" | "does" | "did" | "has" | "said" | "told" | "works" | "went"
                        | "ist" | "war" | "hat" | "macht" | "sagte" | "geht" | "arbeitet"
                );
                if is_voc_punct || (had_greeting && !is_third_person_verb && first_sep.is_some_and(char::is_whitespace)) {
                    return cid.clone();
                }
            }
        }
    }

    // 2. Check trailing vocative: `..., <Name>[!?.]` or `... danke <Name>!`.
    if let Some((_, tail_raw)) = low.rsplit_once(',') {
        let tail = tail_raw
            .trim()
            .trim_end_matches(['!', '?', '.', ',']);
        let tail_stripped = TRAILING_GREETINGS
            .iter()
            .find_map(|g| tail.strip_suffix(g).map(|s| s.trim()).filter(|s| !s.is_empty()))
            .unwrap_or(tail);
        for (cid, cname) in nearby_characters {
            let name_low = cname.trim().to_lowercase();
            let short_name = name_low.split_whitespace().next().unwrap_or(&name_low);
            if tail_stripped == name_low || tail_stripped == short_name {
                return cid.clone();
            }
        }
    }

    // 3. Explicit safeguard: ignore 3rd-person mentions anywhere in the middle.
    let _ = THIRD_PERSON_BEFORE;
    current_target_id.to_string()
}

fn is_meta_or_welcome_lesson(title: &str) -> bool {
    let low = title
        .replace(['®', '™'], "")
        .trim()
        .to_ascii_lowercase();
    const META_PREFIXES: &[&str] = &[
        "welcome to",
        "welcome!",
        "welcome ",
        "course overview",
        "how to use",
        "getting started",
        "before you begin",
        "about this course",
        "course resources",
        "downloads",
        "disclaimer",
        "faq",
        "introduction to the course",
        "start here",
    ];
    META_PREFIXES.iter().any(|p| low == p.trim() || low.starts_with(p))
}

pub fn is_archiver_boilerplate_text(text: &str) -> bool {
    let low = text
        .replace(['®', '™'], "")
        .trim()
        .to_ascii_lowercase();
    if low.is_empty() {
        return true;
    }
    const BAD_MARKERS: &[&str] = &[
        "captured media streams",
        "media streams",
        "lesson audio",
        "lesson video",
        "source:",
        "attachments",
        "download pdf",
        "thinkific",
        "wistia",
        "http://",
        "https://",
        ".mp4",
        ".mp3",
        ".m4a",
        ".pdf",
        ".vtt",
        "all rights reserved",
        "online course",
        "skeptical about",
        "really going to work for me",
    ];
    low == "source"
        || low == "media"
        || low == "downloads"
        || low == "resources"
        || low == "audio"
        || low == "video"
        || BAD_MARKERS.iter().any(|m| low.contains(m))
}

fn is_concept_noise(term: &str) -> bool {
    let clean_raw = term.replace(['®', '™'], "");
    let low = clean_raw.trim().to_ascii_lowercase();
    if low.len() < 3 || low.len() > 42 {
        return true;
    }
    if is_archiver_boilerplate_text(&low) {
        return true;
    }
    if low.chars().all(|c| !c.is_alphabetic()) {
        return true;
    }
    matches!(
        low.as_str(),
        "the"
            | "and"
            | "for"
            | "that"
            | "this"
            | "with"
            | "from"
            | "your"
            | "have"
            | "will"
            | "lesson"
            | "module"
            | "course"
            | "video"
            | "audio"
            | "notes"
            | "overview"
            | "welcome"
            | "introduction"
            | "intro"
            | "summary"
            | "review"
            | "quiz"
            | "worksheet"
            | "pdf"
            | "download"
            | "source"
            | "captured"
            | "streams"
            | "part"
            | "episode"
            | "chapter"
            | "section"
            | "practice"
            | "exercise"
            | "answer"
            | "answers"
            | "here"
            | "there"
            | "what"
            | "when"
            | "where"
            | "which"
            | "about"
            | "der"
            | "die"
            | "das"
            | "und"
            | "ein"
            | "eine"
            | "ich"
            | "sie"
            | "wir"
            | "ist"
            | "sind"
    )
}

fn extract_lesson_concepts_and_line(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson: &crate::spec::CourseLesson,
    analysis_keywords: &[String],
) -> (Vec<String>, Option<String>) {
    let mut concepts: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut sample_line: Option<String> = None;

    let lesson_title_norm = lesson.title.replace(['®', '™'], "").trim().to_lowercase();
    let push_term = |raw: &str, list: &mut Vec<String>, s: &mut HashSet<String>| {
        let cleaned = raw
            .replace(['®', '™'], "")
            .trim()
            .trim_matches(|c: char| matches!(c, '*' | '_' | '`' | '"' | '\'' | ':' | ';' | ',' | '.' | '!' | '?' | '(' | ')' | '[' | ']'))
            .to_string();
        if cleaned.is_empty()
            || is_concept_noise(&cleaned)
            || cleaned.to_lowercase() == lesson_title_norm
            || cleaned.to_lowercase().starts_with("welcome to ")
            || list.len() >= 12
        {
            return;
        }
        let key = cleaned.to_lowercase();
        if s.insert(key) {
            list.push(cleaned);
        }
    };

    // 1. Markdown bold terms (`**Term**`) and headings (`# ...`).
    let mut md_text = crate::spec::read_lesson_markdown(archive_root, course_id, module_id, &lesson.id).ok();
    if md_text.as_deref().map(str::trim).unwrap_or("").is_empty() {
        for asset in &lesson.assets {
            let k = asset.asset_type.to_ascii_lowercase();
            let p = asset.file.to_ascii_lowercase();
            if k == "markdown" || p.ends_with(".md") {
                if let Ok(full) = crate::spec::resolve_course_file(archive_root, course_id, &asset.file) {
                    if let Ok(raw) = fs::read_to_string(&full) {
                        if !raw.trim().is_empty() {
                            md_text = Some(raw);
                            break;
                        }
                    }
                }
            }
        }
    }
    if let Some(md) = md_text {
        for line in md.lines() {
            let trimmed = line.trim();
            let low_line = trimmed.to_ascii_lowercase();
            if is_archiver_boilerplate_text(trimmed)
                || low_line.starts_with("**course:**")
                || low_line.starts_with("**module:**")
                || low_line.starts_with("**source:**")
            {
                continue;
            }
            if trimmed.starts_with('#') {
                let heading = trimmed.trim_start_matches('#').trim();
                push_term(heading, &mut concepts, &mut seen);
            }
            let mut rest = trimmed;
            while let Some(start) = rest.find("**") {
                let after = &rest[start + 2..];
                let Some(end) = after.find("**") else {
                    break;
                };
                let inside = after[..end].trim();
                let inside_key = inside.trim_end_matches(':').to_ascii_lowercase();
                if !matches!(
                    inside_key.as_str(),
                    "mp4" | "wistia" | "hls" | "dash" | "embed" | "course" | "module" | "source"
                ) {
                    push_term(inside, &mut concepts, &mut seen);
                }
                rest = &after[end + 2..];
            }
        }
    }

    // 2. Analysis keywords (rarity-weighted TF-IDF terms already extracted by Tier 1).
    for kw in analysis_keywords {
        push_term(kw, &mut concepts, &mut seen);
    }

    // 3. First meaningful VTT cue for an authentic target-language/instructor prompt line.
    for asset in &lesson.assets {
        let kind_low = asset.asset_type.to_ascii_lowercase();
        let path_low = asset.file.to_ascii_lowercase();
        if !(kind_low == "captions" || kind_low == "transcript" || path_low.ends_with(".vtt")) {
            continue;
        }
        if let Ok(full) = crate::spec::resolve_course_file(archive_root, course_id, &asset.file) {
            if let Ok(raw) = fs::read_to_string(&full) {
                let cues = crate::vtt::parse_vtt_cues(&raw);
                for cue in cues {
                    let clean = cue.text.trim();
                    if clean.len() >= 14
                        && clean.len() <= 140
                        && !is_archiver_boilerplate_text(clean)
                    {
                        sample_line = Some(clean.to_string());
                        break;
                    }
                }
            }
        }
        if sample_line.is_some() {
            break;
        }
    }

    // 4. Fallback: clean words from the lesson title itself.
    if concepts.is_empty() {
        for tok in lesson.title.split(|c: char| !c.is_alphanumeric() && c != '-' && c != '+') {
            push_term(tok, &mut concepts, &mut seen);
        }
    }

    (concepts, sample_line)
}

/// Convert human-authored `world/loci/story-beats/*.md` quests into unified `CoursePracticeScenario` entries.
pub fn build_vault_practice_scenarios(
    archive_root: &Path,
    world: &LociWorldSnapshot,
    native_language: &str,
) -> Vec<CoursePracticeScenario> {
    let mut out = Vec::new();
    for beat in &world.story_beats {
        if beat.is_template {
            continue;
        }
        let Some(ref activity) = beat.activity else {
            continue;
        };
        if activity.scenes.is_empty() {
            continue;
        }
        let first_char = beat.characters.first().map(String::as_str).unwrap_or("");
        let char_obj = world
            .characters
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(first_char) || c.name.eq_ignore_ascii_case(first_char));
        let char_id = char_obj
            .map(|c| c.id.clone())
            .unwrap_or_else(|| if first_char.is_empty() { "companion".to_string() } else { first_char.to_string() });
        let char_name = char_obj
            .map(|c| c.name.clone())
            .unwrap_or_else(|| if first_char.is_empty() { "Companion".to_string() } else { first_char.to_string() });
        let voice_style = match char_obj.and_then(|c| c.voice_spectrum) {
            Some(v) if v < -0.15 => "masc".to_string(),
            _ => "fem".to_string(),
        };
        let udc = beat.udc_code.clone();
        let wing = wing_for_udc_code(&udc).to_string();
        let lang = infer_language_iso_for_course(&udc, &beat.title, native_language);
        let venue = if beat.location.trim().is_empty() {
            infer_scenario_venue(&udc, &beat.title)
        } else {
            beat.location.trim().to_string()
        };
        let bridges = load_community_bridge_pack(archive_root, &beat.id)
            .map(|p| p.entries)
            .unwrap_or_default();

        out.push(CoursePracticeScenario {
            id: beat.id.clone(),
            origin: "vault".to_string(),
            label: format!("{} (Vault)", beat.title),
            course_id: None,
            course_title: None,
            lesson_id: None,
            lesson_title: None,
            subject_wing: wing,
            udc_code: udc,
            language: lang,
            level: char_obj.map(|c| c.cefr_level.clone()).unwrap_or_default(),
            venue,
            character_id: char_id,
            character_name: char_name,
            voice_style,
            character_summary: char_obj.map(|c| c.role.clone()).unwrap_or_default(),
            concepts: beat.trigger_concepts.clone(),
            activity: activity.clone(),
            bridges,
        });
    }
    out
}

/// Deterministically build playable companion practice scenarios from archived courses,
/// selecting up to 3 high-value lessons per course (most recently studied, next incomplete,
/// and one rich foundational lesson) without mutating any course files.
pub fn build_course_practice_scenarios(
    archive_root: &Path,
    world: &LociWorldSnapshot,
    events: &[LearningEvent],
    native_language: &str,
    max_scenarios: usize,
) -> Vec<CoursePracticeScenario> {
    let Ok(summaries) = crate::spec::list_course_summaries(archive_root) else {
        return Vec::new();
    };
    let analysis = crate::analysis::load_library_analysis(archive_root);

    // Map latest event timestamp per `(course_id, lesson_id)` and completed lesson ids per course.
    let mut completed_by_course: HashMap<String, HashSet<String>> = HashMap::new();
    let mut last_seen_by_course_lesson: HashMap<(String, String), String> = HashMap::new();
    for ev in events {
        let Some(ref cid) = ev.target.course_id else {
            continue;
        };
        let Some(ref lid) = ev.target.lesson_id else {
            continue;
        };
        if ev.verb == "completed" {
            completed_by_course
                .entry(cid.clone())
                .or_default()
                .insert(lid.clone());
        }
        let key = (cid.clone(), lid.clone());
        let slot = last_seen_by_course_lesson.entry(key).or_default();
        if ev.timestamp > *slot {
            *slot = ev.timestamp.clone();
        }
    }

    let mut ranked: Vec<(String, CoursePracticeScenario)> = Vec::new();
    for summary in summaries {
        let Ok(manifest) = crate::spec::load_course(archive_root, &summary.id) else {
            continue;
        };
        let course_analysis = analysis
            .as_ref()
            .and_then(|a| a.courses.iter().find(|c| c.course_id == manifest.id));
        let udc = manifest
            .classification
            .as_ref()
            .map(|c| c.code.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                crate::classification::suggest_udc_for_course(&manifest.title, &manifest.subject)
                    .map(|hit| hit.code.trim().to_string())
                    .filter(|code| !code.is_empty())
            })
            .unwrap_or_default();
        let completed_set = completed_by_course.get(&manifest.id);

        let all_active_lessons: Vec<(String, &crate::spec::CourseLesson)> = manifest
            .modules
            .iter()
            .flat_map(|m| {
                m.lessons
                    .iter()
                    .filter(|l| !l.is_removed())
                    .map(move |l| (m.id.clone(), l))
            })
            .collect();
        let non_meta: Vec<(String, &crate::spec::CourseLesson)> = all_active_lessons
            .iter()
            .filter(|(_, l)| !is_meta_or_welcome_lesson(&l.title))
            .cloned()
            .collect();
        let flat_lessons = if non_meta.is_empty() {
            all_active_lessons
        } else {
            non_meta
        };
        if flat_lessons.is_empty() {
            continue;
        }

        // Choose up to 3 high-value lessons per course:
        //  1. Most recently touched lesson
        //  2. First incomplete lesson in syllabus order
        //  3. First lesson with captions/markdown content (foundational anchor)
        let mut chosen_indices: Vec<usize> = Vec::new();
        let mut recent_best: Option<(usize, String)> = None;
        for (idx, (_, l)) in flat_lessons.iter().enumerate() {
            if let Some(ts) = last_seen_by_course_lesson.get(&(manifest.id.clone(), l.id.clone())) {
                if recent_best.as_ref().map(|(_, best)| ts > best).unwrap_or(true) {
                    recent_best = Some((idx, ts.clone()));
                }
            }
        }
        let sort_ts = recent_best
            .as_ref()
            .map(|(_, ts)| ts.clone())
            .unwrap_or_default();
        if let Some((idx, _)) = recent_best {
            chosen_indices.push(idx);
        }
        if let Some(next_idx) = flat_lessons.iter().position(|(_, l)| {
            completed_set.map(|s| !s.contains(&l.id)).unwrap_or(true)
        }) {
            if !chosen_indices.contains(&next_idx) {
                chosen_indices.push(next_idx);
            }
        }
        if let Some(rich_idx) = flat_lessons.iter().position(|(_, l)| {
            l.assets.iter().any(|a| {
                let k = a.asset_type.to_ascii_lowercase();
                k == "captions" || k == "markdown" || k == "transcript"
            })
        }) {
            if chosen_indices.len() < 3 && !chosen_indices.contains(&rich_idx) {
                chosen_indices.push(rich_idx);
            }
        }
        if chosen_indices.is_empty() {
            chosen_indices.push(0);
        }
        chosen_indices.truncate(3);

        let wing = wing_for_udc_code(&udc).to_string();
        let lang = infer_language_iso_for_course(&udc, &manifest.title, native_language);

        for idx in chosen_indices {
            let (mod_id, lesson) = &flat_lessons[idx];
            let analysis_kws: Vec<String> = analysis
                .as_ref()
                .and_then(|a| {
                    a.lesson_keywords
                        .iter()
                        .find(|e| {
                            e.course_id == manifest.id
                                && e.module_id == *mod_id
                                && e.lesson_id == lesson.id
                        })
                        .map(|e| e.keywords.clone())
                })
                .unwrap_or_default();
            let (concepts, sample_line) = extract_lesson_concepts_and_line(
                archive_root,
                &manifest.id,
                mod_id,
                lesson,
                &analysis_kws,
            );
            let combined_text = format!(
                "{} {} {}",
                manifest.title,
                lesson.title,
                concepts.join(" ")
            );
            let venue = infer_scenario_venue(&udc, &combined_text);
            let level = infer_cefr_or_level(
                &manifest.title,
                &lesson.title,
                course_analysis.and_then(|c| c.cefr_level.as_deref()),
            );
            let (char_id, char_name, voice_style, char_summary) =
                pick_companion_for_course(world, &udc, &wing, &venue);
            let id = format!("course:{}:{}", manifest.id, lesson.id);

            let top_terms: Vec<String> = concepts.iter().take(3).cloned().collect();
            let terms_preview = if top_terms.is_empty() {
                lesson.title.clone()
            } else {
                top_terms.join(", ")
            };

            let clean_lesson_title = lesson.title.replace(['®', '™'], "").trim().to_string();
            let opening_line = match lang.as_str() {
                "de" => {
                    if let Some(ref line) = sample_line {
                        format!(
                            "Hallo! Wollen wir zusammen „{}“ üben? Antworte gern auf diesen Satz aus deiner Lektion: „{}“",
                            clean_lesson_title, line
                        )
                    } else {
                        format!(
                            "Hallo! Wollen wir zusammen „{}“ üben? Probier gern einen kurzen Satz mit: {}.",
                            clean_lesson_title, terms_preview
                        )
                    }
                }
                "es" => {
                    if let Some(ref line) = sample_line {
                        format!("¡Hola! ¿Practicamos «{}» juntos? Responde a esta frase: «{}»", clean_lesson_title, line)
                    } else {
                        format!("¡Hola! ¿Practicamos «{}» juntos? Prueba una frase corta con: {}.", clean_lesson_title, terms_preview)
                    }
                }
                "fr" => {
                    if let Some(ref line) = sample_line {
                        format!("Bonjour ! On pratique « {} » ensemble ? Essaie de répondre à : « {} »", clean_lesson_title, line)
                    } else {
                        format!("Bonjour ! On pratique « {} » ensemble ? Essaie une courte phrase avec : {}.", clean_lesson_title, terms_preview)
                    }
                }
                _ => {
                    if let Some(ref line) = sample_line {
                        format!(
                            "Let's practice \"{}\" together! Try responding to this line from your lesson: \"{}\"",
                            clean_lesson_title, line
                        )
                    } else {
                        format!(
                            "Ready to practice \"{}\"? In your own words, how would you use {}?",
                            clean_lesson_title, terms_preview
                        )
                    }
                }
            };

            let mut opening_examples = top_terms.clone();
            if let Some(ref line) = sample_line {
                opening_examples.push(line.clone());
            }
            if opening_examples.is_empty() {
                opening_examples.push(clean_lesson_title.clone());
            }

            let followup_line = match lang.as_str() {
                "de" if top_terms.len() >= 2 => format!(
                    "Super Anfang! Verbinde jetzt „{}“ und „{}“ in einem kurzen Satz.",
                    top_terms[0], top_terms[1]
                ),
                "de" => format!(
                    "Sehr gut! Gib mir noch ein kurzes Alltagsbeispiel mit „{}“.",
                    terms_preview
                ),
                "es" if top_terms.len() >= 2 => format!(
                    "¡Muy bien! Ahora une «{}» y «{}» en una frase corta.",
                    top_terms[0], top_terms[1]
                ),
                "fr" if top_terms.len() >= 2 => format!(
                    "Très bien ! Relie « {} » et « {} » dans une courte phrase.",
                    top_terms[0], top_terms[1]
                ),
                _ if top_terms.len() >= 2 => format!(
                    "Great start! Now try connecting \"{}\" with \"{}\" in one short sentence or example.",
                    top_terms[0], top_terms[1]
                ),
                _ => format!(
                    "Nice! Can you give one quick real-life example using \"{}\"?",
                    terms_preview
                ),
            };

            let activity = Activity {
                id: id.clone(),
                kind: "activity.dialogue".to_string(),
                version: 1,
                goal: Some(format!("Practice concepts from {}", lesson.title)),
                setting: Some(ActivitySetting {
                    place: Some(venue.clone()),
                    cast: vec![ActivityCast {
                        id: char_id.clone(),
                        name: char_name.clone(),
                    }],
                }),
                scenes: vec![
                    Scene::Beat {
                        id: "opening".to_string(),
                        speaker: Some(char_name.clone()),
                        line: opening_line,
                        audio: None,
                        anchors: vec![BeatAnchor {
                            next: "practice-core".to_string(),
                            intent: format!("Try using key concepts from {}: {}", lesson.title, terms_preview),
                            examples: opening_examples.clone(),
                            button: Some(
                                opening_examples
                                    .first()
                                    .cloned()
                                    .unwrap_or_else(|| "Let's try an example!".to_string()),
                            ),
                            condition: None,
                        }],
                        next: None,
                    },
                    Scene::Beat {
                        id: "practice-core".to_string(),
                        speaker: Some(char_name.clone()),
                        line: followup_line,
                        audio: None,
                        anchors: vec![BeatAnchor {
                            next: "end".to_string(),
                            intent: format!("Give one short follow-up example about {}", terms_preview),
                            examples: top_terms.clone(),
                            button: Some(format!("Here's my example with {}", top_terms.first().map(String::as_str).unwrap_or("this topic"))),
                            condition: None,
                        }],
                        next: None,
                    },
                    Scene::End {
                        id: "end".to_string(),
                    },
                ],
                completion: Completion::All,
                concepts: concepts.clone(),
                level: if level.is_empty() { None } else { Some(level.clone()) },
                source: ContentSource {
                    platform: manifest.source_platform.clone(),
                    url: if lesson.source_url.trim().is_empty() {
                        None
                    } else {
                        Some(lesson.source_url.clone())
                    },
                    content_hash: None,
                },
                origin: "native".to_string(),
            };

            let bridges = load_community_bridge_pack(archive_root, &id)
                .map(|p| p.entries)
                .unwrap_or_default();
            let label = format!("{} · {} — with {}", manifest.title, lesson.title, char_name);

            ranked.push((
                sort_ts.clone(),
                CoursePracticeScenario {
                    id,
                    origin: "course".to_string(),
                    label,
                    course_id: Some(manifest.id.clone()),
                    course_title: Some(manifest.title.clone()),
                    lesson_id: Some(lesson.id.clone()),
                    lesson_title: Some(lesson.title.clone()),
                    subject_wing: wing.clone(),
                    udc_code: udc.clone(),
                    language: lang.clone(),
                    level,
                    venue,
                    character_id: char_id,
                    character_name: char_name,
                    voice_style,
                    character_summary: char_summary,
                    concepts,
                    activity,
                    bridges,
                },
            ));
        }
    }

    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.cmp(&b.1.label)));
    ranked
        .into_iter()
        .take(max_scenarios.max(1))
        .map(|(_, sc)| sc)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_anchors() -> Vec<BeatAnchor> {
        vec![
            BeatAnchor {
                next: "ask-quantity".to_string(),
                intent: "Greet and ask to buy bread or rolls".to_string(),
                examples: vec![
                    "Ich hätte gern Brötchen.".to_string(),
                    "Zwei Brote, bitte.".to_string(),
                ],
                button: Some("Ich hätte gern frische Brötchen, bitte.".to_string()),
                condition: None,
            },
            BeatAnchor {
                next: "just-browsing".to_string(),
                intent: "Politely say they are just looking".to_string(),
                examples: vec!["Ich schaue nur, danke.".to_string()],
                button: Some("Ich schaue mich nur um, danke!".to_string()),
                condition: None,
            },
        ]
    }

    #[test]
    fn rung1_matches_anchor_without_vectors_and_with_vector_boost() {
        let anchors = sample_anchors();

        // Tier-1-only lexical match (no vectors supplied).
        let lex_hit =
            match_utterance_to_beat("Zwei Brote, bitte!", None, &anchors, None, &[]);
        assert_eq!(
            lex_hit,
            BeatMatchOutcome::DirectAnchor {
                next_scene: "ask-quantity".to_string(),
                anchor_index: 0,
                score: 100,
            }
        );

        // Vector-boosted paraphrase match where surface words barely overlap.
        let q_vec = [0.0f32, 1.0, 0.0, 0.0];
        let a_vecs = vec![vec![1.0, 0.0, 0.0, 0.0], vec![0.0, 0.99, 0.1, 0.0]];
        let vec_hit = match_utterance_to_beat(
            "Nur gucken, vielen Dank",
            Some(&q_vec),
            &anchors,
            Some(&a_vecs),
            &[],
        );
        match vec_hit {
            BeatMatchOutcome::DirectAnchor {
                next_scene, score, ..
            } => {
                assert_eq!(next_scene, "just-browsing");
                assert!(score >= 55);
            }
            other => panic!("expected DirectAnchor, got {:?}", other),
        }
    }

    #[test]
    fn off_script_detour_hits_community_bridge_with_zero_llm() {
        let anchors = sample_anchors();
        let bridge = CommunityBridgeEntry {
            scene_id: "opening".to_string(),
            detour_intent: "Ask if card payment is accepted".to_string(),
            sample_utterances: vec!["Kann ich mit Karte zahlen?".to_string()],
            embedding_q8: quantize_unit_vector_q8(&[0.0, 0.0, 1.0, 0.0]),
            reply: "Natürlich, Karte geht! Welche Brötchen möchtest du?".to_string(),
            next_scene: "ask-quantity".to_string(),
            author: "elaina".to_string(),
            origin: "user".to_string(),
        };

        let hit = match_utterance_to_beat(
            "Kann ich mit Karte zahlen?",
            None,
            &anchors,
            None,
            &[bridge],
        );
        match hit {
            BeatMatchOutcome::CommunityBridge {
                reply,
                next_scene,
                score,
                origin,
            } => {
                assert!(reply.contains("Karte"));
                assert_eq!(next_scene, "ask-quantity");
                assert_eq!(score, 100);
                assert_eq!(origin, "user");
            }
            other => panic!("expected CommunityBridge, got {:?}", other),
        }
    }

    #[test]
    fn unknown_detour_returns_needs_bridge() {
        let anchors = sample_anchors();
        let out = match_utterance_to_beat(
            "Erzähl mir von deiner Kindheit am Meer",
            None,
            &anchors,
            None,
            &[],
        );
        match out {
            BeatMatchOutcome::NeedsBridge { best_score, .. } => {
                assert!(best_score < BEAT_MATCH_THRESHOLD);
            }
            other => panic!("expected NeedsBridge, got {:?}", other),
        }
    }

    #[test]
    fn creator_signals_persist_locally_deduplicate_and_default_private() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_practice_sig_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);

        let gap1 = KnowledgeGap {
            kind: "character_lore".to_string(),
            subject_id: "frau-weber".to_string(),
            topic: "Childhood Hometown".to_string(),
        };
        let gap_dup = KnowledgeGap {
            kind: "character_lore".to_string(),
            subject_id: "frau-weber".to_string(),
            topic: "childhood hometown".to_string(),
        };

        assert!(append_creator_signal(&dir, &gap1, "bakery-morning").unwrap());
        assert!(!append_creator_signal(&dir, &gap_dup, "bakery-morning").unwrap());

        let loaded = load_creator_signals(&dir);
        assert_eq!(loaded.len(), 1);
        assert!(!loaded[0].share_approved);
        assert_eq!(loaded[0].subject_id, "frau-weber");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn merge_bridge_entries_respects_origin_rank() {
        let user_bridge = CommunityBridgeEntry {
            scene_id: "opening".to_string(),
            detour_intent: "Ask about card payment".to_string(),
            sample_utterances: vec!["Karte?".to_string()],
            embedding_q8: Vec::new(),
            reply: "Human-verified answer!".to_string(),
            next_scene: "ask-quantity".to_string(),
            author: "elaina".to_string(),
            origin: "user".to_string(),
        };
        let tier3_bridge = CommunityBridgeEntry {
            reply: "Machine draft answer".to_string(),
            origin: "tier3".to_string(),
            ..user_bridge.clone()
        };

        let merged = merge_bridge_entries(&[user_bridge], &[tier3_bridge]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, "user");
        assert_eq!(merged[0].reply, "Human-verified answer!");
    }

    #[test]
    fn ocr_cache_and_generated_vtt_round_trip_and_pronunciation_scores() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_practice_cache_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);

        let pages = vec![OcrPageRecord {
            page: 1,
            text: "Der Tisch ist groß.".to_string(),
            origin: "tier2".to_string(),
        }];
        save_cached_pdf_ocr(&dir, "abc123", &pages).unwrap();
        assert_eq!(load_cached_pdf_ocr(&dir, "abc123"), Some(pages));

        let vtt_path = save_generated_vtt(
            &dir,
            "german-a1",
            "01_mod",
            "01_les",
            "WEBVTT\n\n00:00:00.000 --> 00:00:03.000\nGuten Morgen!\n",
        )
        .unwrap();
        assert!(vtt_path.is_file());

        let report = score_pronunciation_transcript(
            "Ich möschte Brotchen",
            "Ich möchte Brötchen",
            "de",
            &[MediaClip {
                asset: "video.mp4".to_string(),
                start: 4.0,
                end: 7.0,
                text: Some("Ich möchte Brötchen bitte.".to_string()),
            }],
        );
        assert!(report.overall_score >= 70, "got {}", report.overall_score);
        assert_eq!(report.syllables.len(), 3);
        assert_eq!(report.syllables[0].expected_ipa, "iç");
        assert!(report.reference_clip.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn typo_and_missing_umlaut_utterance_matches_beat_via_char_ngrams() {
        let anchors = vec![BeatAnchor {
            intent: "Order bread rolls".to_string(),
            next: "ask-drink".to_string(),
            examples: vec!["Ich möchte zwei Brötchen bitte".to_string()],
            button: None,
            condition: None,
        }];
        let hit = match_utterance_to_beat(
            "Ich mochte zwei Brotchen btte",
            None,
            &anchors,
            None,
            &[],
        );
        match hit {
            BeatMatchOutcome::DirectAnchor { next_scene, score, .. } => {
                assert_eq!(next_scene, "ask-drink");
                assert!(score >= 60, "expected >= 60, got {}", score);
            }
            other => panic!("expected DirectAnchor, got {:?}", other),
        }
    }

    #[test]
    fn uncaptioned_audio_lesson_queues_stt_job_until_vtt_exists() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_practice_audio_stt_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let ldir = dir.join("courses").join("pod-de").join("01_M").join("01_L");
        fs::create_dir_all(&ldir).unwrap();
        fs::write(
            dir.join("courses").join("pod-de").join("course.json"),
            r#"{"schemaVersion":1,"id":"pod-de","title":"Podcast DE","modules":[{"id":"01_M","title":"M1","lessons":[{"id":"01_L","title":"Ep 1","assets":[]}]}]}"#,
        )
        .unwrap();
        fs::write(ldir.join("podcast.mp3"), b"mp3-bytes").unwrap();

        let (_, jobs_before) = discover_background_indexing_jobs(&dir);
        assert_eq!(jobs_before.len(), 1);
        assert_eq!(jobs_before[0].relative_media_path, "01_M/01_L/podcast.mp3");

        fs::write(
            ldir.join("podcast.vtt"),
            "WEBVTT\n\n00:00:00.000 --> 00:00:04.000\nHallo zusammen!\n",
        )
        .unwrap();
        let (_, jobs_after) = discover_background_indexing_jobs(&dir);
        assert!(jobs_after.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pronunciation_scorer_ignores_inline_stage_notes() {
        let report = score_pronunciation_transcript("Staat", "Staat (long aa)", "de", &[]);
        assert_eq!(report.overall_score, 100);
        assert_eq!(report.syllables.len(), 1);
    }

    #[test]
    fn diagnose_accent_coaching_tips_explains_german_ch_and_br_clusters() {
        let tips = diagnose_accent_coaching_tips(
            "Ich müsste ein Polchen bitte.",
            "Ich möchte ein Brötchen bitte.",
            "de",
        );
        assert_eq!(tips.len(), 2, "expected 2 tips, got {tips:?}");
        assert!(tips[0].contains("soft German \"ch\""));
        assert!(tips[1].contains("Brötchen"));

        // Exact match produces zero nagging tips.
        assert!(diagnose_accent_coaching_tips(
            "Ich möchte ein Brötchen bitte.",
            "Ich möchte ein Brötchen bitte.",
            "de",
        )
        .is_empty());

        // Non-German drills skip German articulatory tips.
        assert!(diagnose_accent_coaching_tips(
            "Ich müsste ein Polchen bitte.",
            "Ich möchte ein Brötchen bitte.",
            "en",
        )
        .is_empty());
    }

    #[test]
    fn pronunciation_and_anchor_matching_normalize_digits_eszett_and_compounds() {
        // Digits <-> spoken words (including German inflected "ein" for "1").
        let r_num = score_pronunciation_transcript("2 Brötchen", "zwei Brötchen", "de", &[]);
        assert_eq!(r_num.overall_score, 100);
        let r_one = score_pronunciation_transcript("1 Brötchen bitte", "ein Brötchen bitte", "de", &[]);
        assert_eq!(r_one.overall_score, 100);

        // ß <-> ss equivalence.
        let r_ss = score_pronunciation_transcript("Die Strasse ist gross", "Die Straße ist groß", "de", &[]);
        assert_eq!(r_ss.overall_score, 100);

        // Split spoken compound matches joined expected compound (and vice versa).
        let r_split = score_pronunciation_transcript("Apfel Kuchen", "Apfelkuchen", "de", &[]);
        assert_eq!(r_split.overall_score, 100);
        let r_join = score_pronunciation_transcript("kennenlernen", "kennen lernen", "de", &[]);
        assert_eq!(r_join.overall_score, 100);

        // Real mispronunciation is still honestly penalized.
        let r_bad = score_pronunciation_transcript("Apfelküche", "Apfelkuchen", "de", &[]);
        assert!(r_bad.overall_score < 90, "expected real mismatch penalized, got {:?}", r_bad);

        // Rung-1 beat anchor matching recognizes digits <-> words and split compounds.
        let anchors = sample_anchors();
        let hit = match_utterance_to_beat("2 Brote, bitte!", None, &anchors, None, &[]);
        match hit {
            BeatMatchOutcome::DirectAnchor { next_scene, score, .. } => {
                assert_eq!(next_scene, "ask-quantity");
                assert!(score >= 85, "expected high score, got {score}");
            }
            other => panic!("expected DirectAnchor, got {:?}", other),
        }
        let compound_set = normalize_tokens_and_bigrams("Apfel Kuchen");
        assert!(compound_set.contains("apfelkuchen"));
    }

    #[test]
    fn practice_session_logging_guardrails_and_debrief() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_practice_batch3_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let user_state = dir.join("users").join("default").join("state");
        fs::create_dir_all(&user_state).unwrap();

        let t1 = PracticeTurnRecord {
            session_id: "sess-01".into(),
            timestamp: "2026-12-20T08:00:00Z".into(),
            speaker: "learner".into(),
            text: "Ich möchte zwei Brötchen für das Frühstück kaufen.".into(),
            scene_id: "opening".into(),
            origin: "user".into(),
        };
        append_practice_turn(&user_state, &t1).unwrap();
        let loaded = load_practice_turns(&user_state, "sess-01");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].text, t1.text);

        let mut resp = BridgeTurnResponse {
            reply: "First sentence. Second sentence is much longer than allowed here.".into(),
            routed_next_scene: Some("hallucinated-scene".into()),
            knowledge_gap: None,
        };
        validate_bridge_reply_guardrails(&mut resp, &["ask-quantity".into(), "end".into()], 30);
        assert!(resp.routed_next_scene.is_none());
        assert_eq!(resp.reply, "First sentence.");

        let debrief = build_practice_session_debrief(
            &dir,
            "sess-01",
            &loaded,
            &["de:vocab:brötchen".into()],
            &["Where did Marta grow up?".into()],
        );
        assert!(debrief.summary.contains("1 learner turn"));
        assert!(!debrief.suggested_cards.is_empty());
        assert!(debrief
            .recurring_patterns
            .iter()
            .any(|p| p.contains("Where did Marta grow up?")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn classical_diagnostics_catches_german_morphology_blender_scale_and_si_units() {
        let de_notes = inspect_classical_diagnostics(
            "Ich möchten bitte die Tisch.",
            "811.112.2",
            None,
        );
        assert!(de_notes.iter().any(|n| n.concept_tag == "de:grammar:noun-gender"));
        assert!(de_notes.iter().any(|n| n.concept_tag == "de:grammar:present-conjugation"));

        let b3d_notes = inspect_classical_diagnostics(
            "I keep getting an uneven bevel on this cube.",
            "004.9",
            None,
        );
        assert!(b3d_notes.iter().any(|n| n.concept_tag == "3d:blender:apply-scale"));

        let si_notes = inspect_classical_diagnostics(
            "Set the pull-up resistor to 10 Ω.",
            "621.3",
            Some("10 kΩ"),
        );
        assert!(si_notes.iter().any(|n| n.concept_tag == "stem:units:prefix-scale"));
    }

    #[test]
    fn vocab_guardrail_flags_b1_leak_in_a1_reply_and_passes_clean_a1() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_guardrail_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let ok = check_reply_vocab_guardrail(
            &dir,
            "811.112.2",
            Some("A1"),
            "Guten Morgen! Möchtest du heute frisches Brot oder Kaffee kaufen?",
        );
        assert!(ok.passed, "expected A1 reply to pass, got {ok:?}");

        let bad = check_reply_vocab_guardrail(
            &dir,
            "811.112.2",
            Some("A1"),
            "Infolgedessen beeinflusst die Voraussetzung unsere wirtschaftliche Entscheidung.",
        );
        assert!(!bad.passed, "expected B1 reply to fail A1 guardrail");
        assert!(!bad.over_level_terms.is_empty());
    }

    #[test]
    fn distill_verified_bridge_pack_persists_merges_by_origin_rank_and_matches_at_rung1() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_bridge_distill_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);

        let user_entry = CommunityBridgeEntry {
            scene_id: "opening".into(),
            detour_intent: "Ask about oat milk".into(),
            sample_utterances: vec!["Haben Sie Hafermilch?".into()],
            embedding_q8: quantize_unit_vector_q8(&[0.0, 1.0, 0.0, 0.0]),
            reply: "Ja, wir haben frische Hafermilch! Möchtest du auch Brötchen?".into(),
            next_scene: "ask-quantity".into(),
            author: "elaina".into(),
            origin: "user".into(),
        };
        let pack1 = distill_verified_bridge_entry(&dir, "fixture-terrace-bakery", user_entry).unwrap();
        assert!(bridge_pack_path(&dir, "fixture-terrace-bakery").is_file());
        assert_eq!(pack1.entries.len(), 1);

        // Lower-rank tier3 draft must NOT overwrite the user-verified bridge reply.
        let tier3_entry = CommunityBridgeEntry {
            scene_id: "opening".into(),
            detour_intent: "Ask about oat milk".into(),
            sample_utterances: vec!["Gibt es Hafermilch?".into()],
            embedding_q8: Vec::new(),
            reply: "Lower-rank machine reply".into(),
            next_scene: "end".into(),
            author: "llm".into(),
            origin: "tier3".into(),
        };
        let pack2 = distill_verified_bridge_entry(&dir, "fixture-terrace-bakery", tier3_entry).unwrap();
        assert_eq!(pack2.entries.len(), 1);
        assert_eq!(pack2.entries[0].origin, "user");
        assert!(pack2.entries[0].reply.contains("frische Hafermilch"));

        // Reload from disk and verify instant 0-LLM Rung-1 match.
        let loaded = load_community_bridge_pack(&dir, "fixture-terrace-bakery").unwrap();
        let hit = match_utterance_to_beat(
            "Haben Sie Hafermilch?",
            None,
            &sample_anchors(),
            None,
            &loaded.entries,
        );
        match hit {
            BeatMatchOutcome::CommunityBridge { next_scene, origin, .. } => {
                assert_eq!(next_scene, "ask-quantity");
                assert_eq!(origin, "user");
            }
            other => panic!("expected CommunityBridge, got {:?}", other),
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn course_practice_scenarios_extract_language_concepts_and_beats() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_course_scenarios_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let cdir = dir.join("courses").join("de-a1");
        fs::create_dir_all(cdir.join("notes")).unwrap();
        let manifest = r#"{
            "schemaVersion": 1,
            "id": "de-a1",
            "title": "SpeedyGerman A1 Course",
            "classification": { "code": "811.112.2" },
            "modules": [{
                "id": "m1",
                "title": "Module 1",
                "lessons": [{
                    "id": "l1",
                    "title": "Ordering Coffee and Brötchen at the Bakery",
                    "assets": [
                        { "type": "markdown", "file": "notes/l1.md" },
                        { "type": "captions", "file": "notes/l1.vtt" }
                    ]
                }]
            }]
        }"#;
        fs::write(cdir.join("course.json"), manifest).unwrap();
        fs::write(
            cdir.join("notes/l1.md"),
            "# Bakery Basics\n- **Brötchen**: fresh bread roll\n- **Rechnung**: the bill\n- **Kartenzahlung**: card payment\n",
        )
        .unwrap();
        fs::write(
            cdir.join("notes/l1.vtt"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nGuten Morgen, ich möchte ein Brötchen bitte.\n",
        )
        .unwrap();

        let world = LociWorldSnapshot::default();
        let scenarios = build_course_practice_scenarios(&dir, &world, &[], "en", 12);
        assert_eq!(scenarios.len(), 1);
        let sc = &scenarios[0];
        assert_eq!(sc.id, "course:de-a1:l1");
        assert_eq!(sc.origin, "course");
        assert_eq!(sc.language, "de");
        assert_eq!(sc.subject_wing, "languages");
        assert_eq!(sc.venue, "bakery");
        assert_eq!(sc.level, "A1");
        assert!(!sc.concepts.is_empty());
        assert!(sc.activity.validate().is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bridge_pack_merge_and_obsidian_stub_export_preserve_human_authorship() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_bridge_sync_test_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);

        let local_entry = CommunityBridgeEntry {
            scene_id: "opening".into(),
            detour_intent: "Ask about vegan rolls".into(),
            sample_utterances: vec!["Haben Sie vegane Brötchen?".into()],
            embedding_q8: Vec::new(),
            reply: "Ja, unsere Roggenbrötchen sind vegan!".into(),
            next_scene: "ask-quantity".into(),
            author: "local".into(),
            origin: "user".into(),
        };
        let incoming = CommunityBridgePack {
            schema_version: BRIDGE_PACK_SCHEMA_VERSION,
            id: "org.anamnesis.bridge.bakery".into(),
            applies_to_activity_id: "bakery-morning".into(),
            license: "CC-BY-SA-4.0".into(),
            entries: vec![
                local_entry,
                CommunityBridgeEntry {
                    scene_id: "opening".into(),
                    detour_intent: "Ask opening hours".into(),
                    sample_utterances: vec!["Wann öffnen Sie?".into()],
                    embedding_q8: Vec::new(),
                    reply: "Wir öffnen jeden Tag um sieben Uhr.".into(),
                    next_scene: "ask-quantity".into(),
                    author: "peer".into(),
                    origin: "user".into(),
                },
            ],
        };
        let added = merge_incoming_bridge_pack(&dir, &incoming).unwrap();
        assert_eq!(added, 2);
        let dedup = merge_incoming_bridge_pack(&dir, &incoming).unwrap();
        assert_eq!(dedup, 0);
        assert_eq!(list_community_bridge_packs(&dir).len(), 1);

        let state_dir = dir.join("state");
        let gap = KnowledgeGap {
            kind: "character_lore".into(),
            subject_id: "marta".into(),
            topic: "Where Marta learned sourdough baking".into(),
        };
        assert!(append_creator_signal(&state_dir, &gap, "bakery-morning").unwrap());
        let sigs = load_creator_signals(&state_dir);
        assert!(!sigs[0].share_approved);

        let updated = set_creator_signal_share_approved(&state_dir, &sigs[0].id, true).unwrap();
        assert!(updated[0].share_approved);

        let stub = export_creator_signal_obsidian_stub(&dir.join("loci"), &updated[0], "elaina").unwrap();
        assert!(stub.is_file());
        let body = fs::read_to_string(&stub).unwrap();
        assert!(body.contains("canon_status: inbox"));
        assert!(body.contains("license: CC-BY-SA-4.0"));
        assert!(body.contains("Where Marta learned sourdough baking"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_utterance_language_and_distinguishes_vocative_from_third_person() {
        assert_eq!(
            detect_text_language_iso("Ready to practice your German vocabulary today?", &["de", "en"], "de"),
            "en"
        );
        assert_eq!(
            detect_text_language_iso("What does Brötchen mean in English?", &["de", "en"], "de"),
            "en"
        );
        assert_eq!(
            detect_text_language_iso("Guten Morgen! Ich möchte ein Brötchen, bitte.", &["de", "en"], "en"),
            "de"
        );
        assert_eq!(
            detect_text_language_iso("Hallo! Wollen wir zusammen üben?", &["de", "en"], "en"),
            "de"
        );

        let nearby = vec![
            ("marta".to_string(), "Marta".to_string()),
            ("kira".to_string(), "Kira".to_string()),
            ("sol".to_string(), "Sol".to_string()),
        ];
        // Direct vocative switches target even when another character is mentioned in 3rd person.
        assert_eq!(
            resolve_addressed_character("Hey Kira, what is Marta working on?", &nearby, "marta"),
            "kira"
        );
        assert_eq!(
            resolve_addressed_character("What do you think, Sol?", &nearby, "marta"),
            "sol"
        );
        // Pure 3rd-person mention MUST NOT switch target.
        assert_eq!(
            resolve_addressed_character("What is Marta working on today?", &nearby, "kira"),
            "kira"
        );
        assert_eq!(
            resolve_addressed_character("Tell me about Sol.", &nearby, "marta"),
            "marta"
        );
    }

    #[test]
    fn skips_welcome_lessons_and_archiver_boilerplate_and_infers_german_companion() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_clean_scenarios_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let cdir = dir.join("courses").join("german-foundations");
        fs::create_dir_all(cdir.join("notes")).unwrap();
        fs::write(
            cdir.join("course.json"),
            r#"{
                "schemaVersion": 1,
                "id": "german-foundations",
                "title": "German Foundations®",
                "modules": [{
                    "id": "m1",
                    "title": "Start",
                    "lessons": [
                        { "id": "l0", "title": "Welcome to German Foundations®", "assets": [{ "type": "markdown", "file": "notes/l0.md" }] },
                        { "id": "l1", "title": "Basic Greetings", "assets": [{ "type": "markdown", "file": "notes/l1.md" }] }
                    ]
                }]
            }"#,
        )
        .unwrap();
        fs::write(
            cdir.join("notes/l0.md"),
            "# Welcome to German Foundations®\n## Source\n## Captured Media Streams\n",
        )
        .unwrap();
        fs::write(
            cdir.join("notes/l1.md"),
            "# Basic Greetings\n## Source\n## Captured Media Streams\n- **Guten Morgen**: good morning\n- **Wie geht es dir?**: how are you?\n",
        )
        .unwrap();

        let world = LociWorldSnapshot::default();
        let scenarios = build_course_practice_scenarios(&dir, &world, &[], "en", 10);
        assert_eq!(scenarios.len(), 1);
        let sc = &scenarios[0];
        assert_eq!(sc.lesson_id.as_deref(), Some("l1"));
        assert_eq!(sc.language, "de");
        assert_eq!(sc.character_id, "marta");
        assert!(!sc.concepts.iter().any(|c| c.to_lowercase().contains("captured media")));
        assert!(!sc.concepts.iter().any(|c| c.eq_ignore_ascii_case("source")));

        let _ = fs::remove_dir_all(&dir);
    }
}
