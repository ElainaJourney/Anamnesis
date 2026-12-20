//! `practice.rs` — Pure-Rust contracts, runtime traits, and Rung-1 beat/bridge matching for
//! background indexing, spoken/typed practice, and dialogue bridging (`docs/PRACTICE_AND_INDEXING.md`).
//!
//! Zero external C++ or network dependencies live in this module: optional on-demand runtimes
//! (`org.anamnesis.runtime.onnx`, `org.anamnesis.runtime.llm`) plug in behind the traits below.
//! All derived outputs live under `<archiveRoot>/state/` or `<archiveRoot>/users/<id>/state/`
//! and carry `origin` provenance ranked exclusively by `crate::analysis::origin_rank`.

use crate::analysis::origin_rank;
use crate::content::{BeatAnchor, MediaClip};
use crate::events::now_iso;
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
                out[idx] = inc.clone();
            }
        } else {
            index_by_key.insert(key, out.len());
            out.push(inc.clone());
        }
    }

    out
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
                    } else if (a.asset_type == "video" || a.asset_type == "audio")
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
                    for name in ["video.mp4", "video.webm", "lesson.mp4"] {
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
                    let disk_vtt = format!("{}/{}/video.vtt", mo.id, lesson.id);
                    if let Ok(abs) =
                        crate::spec::resolve_course_file(archive_root, &course.id, &disk_vtt)
                    {
                        if abs.is_file() {
                            has_vtt = true;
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

/// Lightweight deterministic grapheme-to-IPA approximation (German-aware + generic Latin fallback)
/// used when no external phoneme aligner model is installed.
fn approx_word_to_ipa(word: &str, language_iso: &str) -> String {
    let low = word.trim().to_lowercase();
    let is_de = language_iso.trim().to_ascii_lowercase().starts_with("de");
    if !is_de {
        return low;
    }
    let mut s = low;
    if s.starts_with("st") {
        s.replace_range(0..2, "ʃt");
    } else if s.starts_with("sp") {
        s.replace_range(0..2, "ʃp");
    }
    s.replace("sch", "ʃ")
        .replace("ch", "ç")
        .replace("ei", "aɪ")
        .replace("ai", "aɪ")
        .replace("eu", "ɔʏ")
        .replace("äu", "ɔʏ")
        .replace("ie", "iː")
        .replace('ß', "s")
        .replace('ä', "ɛ")
        .replace('ö', "ø")
        .replace('ü', "y")
        .replace('z', "ts")
        .replace('w', "v")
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
    let expected = tokenize(expected_text);
    let spoken = tokenize(spoken_transcript);
    let mut syllables = Vec::with_capacity(expected.len());
    let mut used = vec![false; spoken.len()];

    for (i, exp) in expected.iter().enumerate() {
        let exp_ipa = approx_word_to_ipa(exp, language_iso);
        // Prefer positional neighborhood first, else best global unused word match.
        let mut best: Option<(usize, String, u8)> = None;
        for (j, sp) in spoken.iter().enumerate() {
            if used[j] {
                continue;
            }
            let sp_ipa = approx_word_to_ipa(sp, language_iso);
            let sim = char_similarity_pct(&exp_ipa, &sp_ipa);
            let bonus_sim = if j == i { sim.saturating_add(1) } else { sim };
            if best
                .as_ref()
                .is_none_or(|(_, _, prev)| bonus_sim > *prev)
            {
                best = Some((j, sp_ipa, sim));
            }
        }
        let (obs_ipa, score) = match best {
            Some((j, sp_ipa, sim)) if sim >= 25 => {
                used[j] = true;
                (sp_ipa, sim)
            }
            _ => (String::new(), 0),
        };
        syllables.push(SyllablePronunciationScore {
            token: exp.clone(),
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
                lexical_similarity_score(expected_text, clip.text.as_deref().unwrap_or("")),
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
        .map(String::from)
        .collect();
    let mut out: HashSet<String> = words.iter().cloned().collect();
    for pair in words.windows(2) {
        out.insert(format!("{} {}", pair[0], pair[1]));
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
    let blended = jaccard * 0.65 + coverage * 0.35;
    (blended * 100.0).round().clamp(0.0, 100.0) as u32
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
}
