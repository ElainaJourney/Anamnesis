//! `analysis.rs` — Tier 1 deterministic local course analysis.
//!
//! **READ `docs/ANALYSIS_TIERS.md` BEFORE EDITING THIS FILE.**
//! Provenance precedence is non-negotiable: `native` = `user` > `tier3` > `tier2` > `tier1`
//! (`native` = course-authored value; a user edit warns first via `user_edit_needs_warning`).
//! A producer may only replace a record whose origin rank is <= its own; a higher-ranked
//! record is kept verbatim. `origin_rank` is the single precedence table and
//! `merge_series` applies it. Every generated record carries an `origin` field.
//!
//! This module is the only producer today (`origin: "tier1"`). It needs no model and no
//! network; it reads `courses/` and writes only `state/library-analysis.json` plus the
//! generated `state/library-map.md`. It produces: course/lesson catalogues, overlap
//! candidates, series detection, book→lesson page ranges, keywords, a topic index and
//! level/UDC guesses.
//!
//! Signals used (in priority order):
//!   1. Shared UDC branch — both courses live under the same decimal prefix.
//!   2. Shared concept tag — an exact match in each course's concept list (course-level
//!      `concepts` plus any per-question `concepts` on archived quizzes).
//!   3. Shared term — meaningful (stemmed, stopword-filtered) words from titles, lesson
//!      notes/transcripts, quiz text and PDF text.
//!
//! These are *candidates*, not facts: the score is a heuristic for ranking only.

use crate::content::MediaClip;
use crate::lang_pack::{load_language_pack_for_udc, VocabLevelEstimate};
use crate::pdf::{extract_pages, extract_text};
use crate::spec::{
    list_lesson_quizzes, load_classification_overrides, read_lesson_markdown, resolve_course_file,
    scan_courses,
};
use crate::vtt::{cues_to_media_clips, cues_to_transcript, parse_vtt_cues};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

/// Field weight multiplier for terms/bigrams appearing in lesson/module titles and headings.
const HEADLINE_FIELD_WEIGHT: u32 = 12;

/// Canonical fallback filenames checked on disk for video & standalone audio lessons.
pub const FALLBACK_AV_FILENAMES: &[&str] = &[
    "video.mp4",
    "video.webm",
    "lesson.mp4",
    "audio.mp3",
    "audio.m4a",
    "audio.ogg",
    "audio.wav",
    "audio.opus",
    "lesson.mp3",
    "podcast.mp3",
];

/// Canonical fallback `.vtt` caption/transcript filenames checked for video & audio lessons.
pub const FALLBACK_VTT_FILENAMES: &[&str] = &[
    "video.vtt",
    "audio.vtt",
    "captions.vtt",
    "transcript.vtt",
    "subtitles.vtt",
];

/// True when `path` ends with a standard standalone audio extension.
pub fn is_audio_path(path: &str) -> bool {
    let low = path.trim().to_ascii_lowercase();
    [".mp3", ".m4a", ".wav", ".ogg", ".oga", ".flac", ".opus", ".aac", ".weba"]
        .iter()
        .any(|ext| low.ends_with(ext))
}

/// True when `path` ends with a standard video extension.
pub fn is_video_path(path: &str) -> bool {
    let low = path.trim().to_ascii_lowercase();
    [".mp4", ".webm", ".m4v", ".mkv", ".mov", ".ogv"]
        .iter()
        .any(|ext| low.ends_with(ext))
}

/// True when an asset represents playable video or audio media.
pub fn is_av_media_asset(asset_type: &str, file: &str) -> bool {
    asset_type == "video" || asset_type == "audio" || is_audio_path(file) || is_video_path(file)
}

/// Derive `<stem>.vtt` from a relative media filename like `podcast.mp3` -> `podcast.vtt`.
pub fn sibling_vtt_name(media_file: &str) -> Option<String> {
    let base = media_file.trim().trim_start_matches("./").rsplit('/').next()?;
    let (stem, _) = base.rsplit_once('.')?;
    if stem.is_empty() || stem.starts_with("._") {
        None
    } else {
        Some(format!("{stem}.vtt"))
    }
}
/// Field weight multiplier for terms appearing in quiz prompts/options/titles.
const QUIZ_FIELD_WEIGHT: u32 = 3;
/// Maximum character length of a single unigram token (filters glued PDF table runs).
const MAX_TOKEN_CHARS: usize = 28;

/// A single archived course reduced to the metadata needed for overlap detection.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseCatalogEntry {
    pub course_id: String,
    pub title: String,
    /// `course.json` subject text (used for UDC suggestions).
    pub subject: String,
    /// `course.json` sourcePlatform ("thinkific", …; "anamnesis"/"native" = native course).
    pub source_platform: String,
    /// Host of `sourceUrl` (e.g. "germanyfastlane.com") — used to detect a course series.
    pub source_host: String,
    /// Effective UDC code (user override, else `course.json`), empty when unclassified.
    pub udc_code: String,
    /// Label that belongs to `course.json`'s classification (empty when it has none).
    pub udc_label: String,
    /// Normalized concept tags gathered from the course, quizzes, and language pack.
    pub concepts: Vec<String>,
    pub lesson_titles: Vec<String>,
    /// Pre-tokenized meaningful words (and title bigrams) from every text source above.
    pub terms: Vec<String>,
    /// Weighted term frequencies across the course (titles/headings boosted over body text).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub term_weights: HashMap<String, u32>,
    /// Optional CEFR vocabulary + sentence-complexity estimate (for language courses).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocab_estimate: Option<VocabLevelEstimate>,
    /// Number of non-removed substantive (`"core"`) lessons in this course.
    #[serde(default)]
    pub core_lesson_count: usize,
    /// Lowercase text (including raw markdown URLs) gathered from closing/handoff lessons.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub outro_text: String,
    /// True when a language course (`811.*`) has substantial prose (`>= 1000` chars) yet no
    /// detectable target-language vocabulary density (e.g. an English-language grammar primer).
    #[serde(default)]
    pub base_language_primer_signal: bool,
}

/// Why two courses were linked. `detail` carries the shared prefix / tag / word.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", tag = "kind", content = "detail")]
pub enum OverlapReason {
    SharedUdcBranch(String),
    SharedConcept(String),
    SharedTerm(String),
}

/// A candidate relationship between two courses, with reasons and a ranking score.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseOverlap {
    pub course_a_id: String,
    pub course_a_title: String,
    pub course_b_id: String,
    pub course_b_title: String,
    pub reasons: Vec<OverlapReason>,
    /// Heuristic ranking score: concept (30 each) + UDC depth (10/digit) + 0..100 for the
    /// IDF-weighted Jaccard similarity of the two term sets.
    pub score: u32,
    /// Which producer made this assessment: "tier1" (deterministic) today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Generic words that appear in almost every course; excluded from term overlap.
const STOPWORDS: &[&str] = &[
    "the", "and", "for", "with", "this", "that", "from", "your", "into", "how", "what", "why",
    "when", "about", "course", "lesson", "part", "basic", "learn", "master", "guide", "intro",
    "introduction", "chapter", "module", "section", "unit", "overview", "using", "new",
    // German function words (this is a German-course archive)
    "der", "die", "das", "den", "dem", "des", "ein", "eine", "einen", "einem", "einer", "eines",
    "und", "oder", "aber", "nicht", "mit", "von", "vom", "zu", "zum", "zur", "im", "am", "auf",
    "aus", "bei", "nach", "über", "unter", "vor", "für", "durch", "ist", "sind", "war", "bin",
    "hat", "haben", "wird", "werden", "ich", "du", "er", "sie", "es", "wir", "ihr", "auch",
    "noch", "nur", "schon", "sehr", "mehr", "wie", "was", "wer", "wann", "warum", "wo", "hier",
    "dort", "dann", "wenn", "dass", "weil", "sich", "man", "jetzt", "immer", "wieder", "etwas",
    // generic file/format words
    "assets", "pdf", "page", "pages", "http", "https", "www", "com", "html", "file", "files",
    "json", "vtt",
    // boilerplate lesson words (welcome / bonus / exam / practice template lessons)
    "practice", "practise", "welcome", "speaking", "speak", "exercise", "exercises", "exam",
    "exams", "preparation", "dictation", "mock", "listening", "comprehension", "recap", "review",
    "bonus", "drill", "drills", "solutions", "strategies", "worksheet", "worksheets",
    "audio", "video", "transcript", "transcripts", "captions", "content", "complete",
    "quiz", "quizzes", "short", "note", "notes", "check", "checklist",
    // media-stream boilerplate from lesson.md headings / embeds
    "captured", "stream", "streams", "media", "wistia", "vimeo", "youtube", "embed",
    "player", "playlist", "watch", "duration", "external",
];

/// Cap on how many `SharedTerm` reasons are emitted, so transcripts don't flood the output.
const MAX_EMITTED_TERM_REASONS: usize = 8;

/// Lowercase and trim a concept tag for stable comparison.
fn normalize_tag(tag: &str) -> String {
    tag.trim().to_lowercase()
}

/// Push a value only if it is non-empty and not already present.
fn push_unique(vec: &mut Vec<String>, value: String) {
    if !value.is_empty() && !vec.contains(&value) {
        vec.push(value);
    }
}

/// Split text into lowercase meaningful words (>= 3 chars, not stopwords).
///
/// Splits on non-alphanumerics AND at digit/letter boundaries so glued transcript tokens
/// like `101SpeedyGerman` become `speedygerman`, not one long junk token.
fn tokens_from(text: &str) -> HashSet<String> {
    tokens_impl(text, false)
}

/// Like `tokens_from`, but also applies the light plural stemmer and emits adjacent 2-word
/// phrase bigrams (e.g. `"noun gender"`, `"separable verb"`, `"word order"`). Used for title
/// and heading text, never for arbitrary German body prose where `-s` is often singular.
fn title_tokens(text: &str) -> HashSet<String> {
    let mut out = tokens_impl(text, true);
    out.extend(extract_bigrams(text));
    out
}

fn tokens_impl(text: &str, stem: bool) -> HashSet<String> {
    let mut out = HashSet::new();
    for tok in ordered_tokens(text, stem) {
        out.insert(tok);
    }
    out
}

/// Ordered token stream preserving word occurrences (for TF counting and bigram windows).
fn ordered_tokens(text: &str, stem: bool) -> Vec<String> {
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        if raw.is_empty() {
            continue;
        }
        let chars: Vec<char> = raw.chars().collect();
        let mut start = 0;
        for i in 1..=chars.len() {
            let boundary =
                i == chars.len() || chars[i].is_ascii_digit() != chars[i - 1].is_ascii_digit();
            if boundary {
                let piece: String = chars[start..i].iter().collect();
                start = i;
                let t = piece.to_lowercase();
                let len = t.chars().count();
                if (3..=MAX_TOKEN_CHARS).contains(&len)
                    && t.chars().any(|c| c.is_alphabetic())
                    && !STOPWORDS.contains(&t.as_str())
                {
                    let final_tok = if stem { stem_token(&t) } else { t };
                    let flen = final_tok.chars().count();
                    if (3..=MAX_TOKEN_CHARS).contains(&flen)
                        && !STOPWORDS.contains(&final_tok.as_str())
                    {
                        out.push(final_tok);
                    }
                }
            }
        }
    }
    out
}

/// Extract adjacent 2-word topic bigrams within punctuation-bounded clauses (e.g.
/// `"What is Noun Gender?"` -> `"noun gender"`, `"Noun Genders and Articles"` -> `"noun gender"`).
fn extract_bigrams(text: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    for clause in text.split(['.', ',', ';', ':', '?', '!', '(', ')', '[', ']', '/', '\n', '–', '—'])
    {
        // Split further around coordinating conjunctions/stopwords so `"genders and articles"`
        // does NOT glue across `"and"` into `"gender article"`, while `"noun genders"` DOES
        // form `"noun gender"`.
        let mut run: Vec<String> = Vec::new();
        for raw in clause.split(|c: char| !c.is_alphanumeric()) {
            if raw.is_empty() {
                continue;
            }
            let low = raw.to_lowercase();
            let len = low.chars().count();
            if !(3..=22).contains(&len)
                || !low.chars().any(|c| c.is_alphabetic())
                || low.chars().any(|c| c.is_ascii_digit())
                || STOPWORDS.contains(&low.as_str())
                || cefr_rank(&low).is_some()
            {
                run.clear();
                continue;
            }
            let stemmed = stem_token(&low);
            if stemmed.chars().count() < 3 || STOPWORDS.contains(&stemmed.as_str()) {
                run.clear();
                continue;
            }
            if let Some(prev) = run.last() {
                if prev != &stemmed {
                    out.insert(format!("{prev} {stemmed}"));
                }
            }
            run.push(stemmed);
        }
    }
    out
}

/// Strip archiver-generated boilerplate sections/links from `lesson.md` (e.g. `## Captured Media Streams`,
/// `quiz_01/quiz.json` link rows) and return `(cleaned_markdown, extracted_headings)`.
fn clean_lesson_markdown_and_headings(md: &str) -> (String, String) {
    let no_urls = strip_urls(md);
    let mut body_lines = Vec::new();
    let mut headings = Vec::new();
    let mut skip_section = false;

    for line in no_urls.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let heading = rest.trim_start_matches('#').trim();
            let h_low = heading.to_lowercase();
            skip_section = h_low.contains("captured media")
                || h_low.contains("linked quiz")
                || h_low.contains("archived quiz");
            if !skip_section && !heading.is_empty() {
                headings.push(heading.to_string());
            }
            if skip_section {
                continue;
            }
        }
        if skip_section {
            continue;
        }
        let low = trimmed.to_lowercase();
        if low.contains("quiz_0") && (low.contains("quiz.json") || low.contains("quiz.html")) {
            continue;
        }
        body_lines.push(line);
    }
    (body_lines.join("\n"), headings.join("\n"))
}

/// Classify whether a lesson is a structural/administrative wrapper (`"meta"`) or a substantive
/// teaching lesson (`"core"`), so welcome/recap/exam-note wrappers don't drown out topic matches.
fn classify_lesson_role(title: &str) -> &'static str {
    let low = title.to_lowercase();
    let is_meta = low.starts_with("welcome")
        || low.contains("you made it")
        || low.starts_with("congrats")
        || low.contains("short note on")
        || low.contains("short note about")
        || low.contains("a note on")
        || low.contains("a note about")
        || low.starts_with("note on ")
        || low.starts_with("note about ")
        || low.contains("readiness checklist")
        || low.contains("survival kit")
        || low.contains("how to use")
        || low.contains("recap")
        || low.contains("wrap-up")
        || low.contains("wrap up")
        || low.ends_with("quizzes")
        || low.ends_with("quizzes text")
        || looks_like_book_title(&low);
    if is_meta {
        "meta"
    } else {
        "core"
    }
}

/// True when a lesson or its containing module is an administrative, welcome, mindset,
/// orientation, community, survey, or closing wrapper rather than substantive subject content.
/// Used by downstream review/drill/recommendation/situation engines so learners never get
/// quizzed on pep talks or onboarding housekeeping.
pub fn is_non_pedagogical_wrapper(module_title: &str, lesson_title: &str) -> bool {
    if classify_lesson_role(lesson_title) == "meta"
        || classify_lesson_role(module_title) == "meta"
        || is_closing_or_handoff_lesson(module_title, lesson_title)
    {
        return true;
    }
    let m = module_title.trim().to_lowercase();
    let l = lesson_title.trim().to_lowercase();
    if matches!(
        l.as_str(),
        "introduction" | "intro" | "welcome" | "start here" | "overview" | "faq" | "downloads"
    ) || matches!(
        m.as_str(),
        "start here" | "welcome" | "orientation" | "onboarding" | "housekeeping" | "downloads"
    ) {
        return true;
    }
    const WRAPPER_CUES: &[&str] = &[
        "start here",
        "before you begin",
        "before we begin",
        "before we start",
        "getting started",
        "course tour",
        "course overview",
        "how this course",
        "about this course",
        "intro to the course",
        "introduction to the course",
        "study plan",
        "study tips",
        "mindset",
        "faq",
        "facebook",
        "discord",
        "community",
        "about your teacher",
        "meet your",
        "survey",
        "feedback form",
        "testimonial",
        "bonus resources",
        "downloads",
    ];
    WRAPPER_CUES.iter().any(|cue| m.contains(cue) || l.contains(cue))
}

/// True when a sentence or question is course marketing, mindset reassurance, or video-player
/// housekeeping rather than genuine subject matter.
pub fn is_course_chatter_sentence(text: &str) -> bool {
    let low = text.trim().to_lowercase();
    if low.is_empty() {
        return false;
    }
    const CHATTER_PHRASES: &[&str] = &[
        "online course",
        "this course",
        "our course",
        "the course",
        "this program",
        "in this video",
        "next video",
        "last video",
        "previous video",
        "this video",
        "in this lesson",
        "next lesson",
        "previous lesson",
        "welcome to",
        "welcome back",
        "glad you're here",
        "glad you are here",
        "so excited",
        "skeptical",
        "work for me",
        "going to work for",
        "right place",
        "click below",
        "click the link",
        "link below",
        "download below",
        "download the pdf",
        "pdf below",
        "worksheet below",
        "comment below",
        "leave a comment",
        "subscribe",
        "facebook",
        "discord",
        "let's get started",
        "lets get started",
        "let's dive in",
        "lets dive in",
        "without further ado",
        "see you in the",
        "hope you enjoyed",
        "thanks for watching",
        "thank you for watching",
        "feel overwhelmed",
        "feeling overwhelmed",
        "don't worry if",
        "dont worry if",
        "trust the process",
        "bonus module",
        "sign up",
        "enroll",
        "money back",
        "where did you hear about",
        "rate this course",
    ];
    CHATTER_PHRASES.iter().any(|p| low.contains(p))
}

/// Light English plural stemmer: `genders` -> `gender`, `classes` -> `class`.
///
/// Deliberately tiny (no full stemmer) — just enough that singular/plural lesson titles
/// ("Noun Genders and Articles" vs "What is noun gender?") share a term.
fn stem_token(t: &str) -> String {
    let char_len = t.chars().count();
    if char_len > 4 && t.ends_with("ies") {
        return format!("{}y", &t[..t.len() - 3]);
    }
    if char_len > 4 && t.ends_with("es") {
        let stem = &t[..t.len() - 2];
        // classes -> class, boxes -> box; but articles -> article (just drop the s).
        if stem.ends_with('s')
            || stem.ends_with('x')
            || stem.ends_with('z')
            || stem.ends_with("ch")
            || stem.ends_with("sh")
        {
            return stem.to_string();
        }
    }
    if char_len > 3 && t.ends_with('s') && !t.ends_with("ss") {
        return t[..t.len() - 1].to_string();
    }
    t.to_string()
}

/// Remove `http(s)://...` URLs from text so URL fragments don't become shared terms.
///
/// `lesson.md` has a "Captured Media Streams" section full of streaming URLs; without
/// this, tokens like `cloudfront` or `jsonp` match every course that used the same CDN.
fn strip_urls(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with("http://") || rest.starts_with("https://") {
            let mut j = i;
            for (off, c) in rest.char_indices() {
                if c.is_whitespace() || c == ')' || c == ']' || c == '"' || c == '>' {
                    j = i + off;
                    break;
                }
                j = i + off + c.len_utf8();
            }
            i = j;
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// Longest shared UDC decimal prefix, requiring at least the leading wing digit.
fn shared_udc_prefix(a: &str, b: &str) -> Option<String> {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return None;
    }
    let mut prefix = String::new();
    for (ca, cb) in a.chars().zip(b.chars()) {
        if ca == cb && (ca.is_ascii_digit() || ca == '.' || ca == '\'' || ca == ':') {
            prefix.push(ca);
        } else {
            break;
        }
    }
    // Only count it as a shared branch when it starts with a digit (e.g. "811"), not ".".
    if prefix.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        Some(prefix)
    } else {
        None
    }
}

/// Hash of a lesson folder's file metadata (relative path, size, mtime) — no file reads.
/// If it matches the cached fingerprint, the cached lesson text is reused without reading
/// `lesson.md`, quizzes or PDFs. Any add/remove/size/mtime change misses the cache.
fn lesson_source_fingerprint(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson: &crate::spec::CourseLesson,
) -> String {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            // Match the extractor: skip macOS AppleDouble sidecars and Finder litter.
            if name.starts_with("._") || name == ".DS_Store" {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                walk(base, &path, out);
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos().to_string())
                    .unwrap_or_default();
                out.push(format!("{}|{}|{}", rel, meta.len(), mtime));
            }
        }
    }

    let rel = format!("{}/{}", module_id, lesson.id);
    let mut rows: Vec<String> = Vec::new();
    if let Ok(dir) = resolve_course_file(archive_root, course_id, &rel) {
        if dir.is_dir() {
            walk(&dir, &dir, &mut rows);
        }
    }
    rows.sort();
    // Both the lesson title and its manifest asset list live in `course.json` (outside the
    // lesson folder), so fold both into the fingerprint explicitly — otherwise a retitled
    // lesson or newly attached pending/course-level PDF would keep stale cached terms.
    let mut sig = rows.join("\n");
    sig.push_str("\nTITLE:");
    sig.push_str(&lesson.title);
    for a in &lesson.assets {
        sig.push_str("\nASSET:");
        sig.push_str(&a.asset_type);
        sig.push('|');
        sig.push_str(&a.file);
        // Fold sidecar OCR cache state into the fingerprint so newly completed background OCR
        // automatically refreshes this lesson's TextCache entry.
        if (a.asset_type == "pdf" || a.file.to_ascii_lowercase().ends_with(".pdf"))
            && !a.file.trim().is_empty()
        {
            let clean = a.file.trim().trim_start_matches("./");
            let pdf_rel = format!("{}/{}/{}", module_id, lesson.id, clean);
            if let Ok(abs) = resolve_course_file(archive_root, course_id, &pdf_rel) {
                if abs.is_file() {
                    if let Some(pdf_hash) = crate::practice::fast_file_sha256(&abs) {
                        let ocr_path = crate::practice::ocr_cache_dir(archive_root)
                            .join(format!("{}.json", pdf_hash));
                        if let Ok(meta) = std::fs::metadata(&ocr_path) {
                            sig.push_str(&format!("\nOCR:{}|{}", pdf_hash, meta.len()));
                        }
                    }
                }
            }
        }
    }
    // Fold generated `.vtt` transcript cache state (never modifies read-only `courses/`).
    let gen_vtt = crate::practice::generated_vtt_path(archive_root, course_id, module_id, &lesson.id);
    if let Ok(meta) = std::fs::metadata(&gen_vtt) {
        sig.push_str(&format!("\nGENVTT:{}", meta.len()));
    }
    crate::social::sha256_hex(sig.as_bytes())
}

/// Rebuild a cached book lesson's `BookSource`s from the text cache's `bookPages` entries.
fn cached_book_sources(
    cache: &TextCache,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
    lesson_title: &str,
) -> Vec<BookSource> {
    let prefix = format!("{}/{}/", module_id, lesson_id);
    let mut by_file: HashMap<&str, Vec<&BookPageTextEntry>> = HashMap::new();
    for p in &cache.book_pages {
        if p.course_id == course_id && p.book_file.starts_with(&prefix) {
            by_file.entry(p.book_file.as_str()).or_default().push(p);
        }
    }
    let mut out: Vec<BookSource> = by_file
        .into_iter()
        .map(|(file, mut pages)| {
            pages.sort_by_key(|p| p.page);
            BookSource {
                course_id: course_id.to_string(),
                module_id: module_id.to_string(),
                lesson_id: lesson_id.to_string(),
                lesson_title: lesson_title.to_string(),
                book_file: file[prefix.len()..].to_string(),
                page_texts: pages.into_iter().map(|p| p.text.clone()).collect(),
            }
        })
        .collect();
    out.sort_by(|a, b| a.book_file.cmp(&b.book_file));
    out
}

/// The three artefacts of a single Tier 1 read pass.
type CatalogSet = (
    Vec<CourseCatalogEntry>,
    Vec<LessonCatalogEntry>,
    Vec<BookSource>,
);

/// Build **both** the course and lesson catalogues in one pass: each lesson's text, quiz
/// and PDF is read and tokenised once, then its signals feed the lesson entry and its
/// course aggregate. `build_catalog` / `build_lesson_catalog` are views over this.
pub fn build_catalogs(archive_root: &Path) -> Result<CatalogSet, String> {
    let manifests = scan_courses(archive_root)?;
    let overrides = load_classification_overrides(archive_root);

    // Reuse the last extraction when a lesson's file metadata is unchanged: hashing the
    // metadata is read-free, whereas extracting text/quizzes/PDFs is the expensive part.
    let cache = load_text_cache(archive_root)
        .filter(|c| c.schema_version == TEXT_CACHE_SCHEMA_VERSION);
    let mut cache_by_key: HashMap<(&str, &str, &str), &LessonTextEntry> = HashMap::new();
    if let Some(c) = &cache {
        for l in &c.lessons {
            cache_by_key.insert(
                (
                    l.course_id.as_str(),
                    l.module_id.as_str(),
                    l.lesson_id.as_str(),
                ),
                l,
            );
        }
    }

    let mut courses = Vec::with_capacity(manifests.len());
    let mut lesson_entries = Vec::new();
    let mut book_sources: Vec<BookSource> = Vec::new();
    for m in manifests {
        // Same priority as the Courses view: user override, then course.json classification.
        let udc_code = overrides
            .get(&m.id)
            .map(|c| c.code.clone())
            .or_else(|| m.classification.as_ref().map(|c| c.code.clone()))
            .unwrap_or_default();
        let udc_label = m
            .classification
            .as_ref()
            .map(|c| c.label.clone())
            .unwrap_or_default();

        let source_host = source_host_from_url(&m.source_url);
        let effective_udc_for_pack = if !udc_code.trim().is_empty() {
            udc_code.trim().to_string()
        } else {
            crate::classification::suggest_udc_for_course(&m.title, &m.subject)
                .map(|c| c.code)
                .unwrap_or_default()
        };
        let mut lang_pack = load_language_pack_for_udc(archive_root, &effective_udc_for_pack);

        let mut concepts: Vec<String> = Vec::new();
        for c in &m.concepts {
            push_unique(&mut concepts, normalize_tag(c));
        }

        let mut terms: HashSet<String> = title_tokens(&m.title);
        let mut course_term_weights: HashMap<String, u32> = HashMap::new();
        for t in &terms {
            *course_term_weights.entry(t.clone()).or_default() += HEADLINE_FIELD_WEIGHT;
        }
        let mut course_body_sample = String::new();
        let mut lesson_titles: Vec<String> = Vec::new();
        let mut core_lesson_count: usize = 0;
        let mut outro_parts: Vec<String> = Vec::new();
        let last_non_empty_mod_idx = m
            .modules
            .iter()
            .enumerate()
            .rev()
            .find(|(_, mo)| mo.lessons.iter().any(|l| !l.is_removed()))
            .map(|(idx, _)| idx);

        for (mod_idx, mo) in m.modules.iter().enumerate() {
            for lesson in &mo.lessons {
                if lesson.is_removed() {
                    continue;
                }
                let fingerprint =
                    lesson_source_fingerprint(archive_root, &m.id, &mo.id, lesson);
                let mut sig = match cache_by_key
                    .get(&(m.id.as_str(), mo.id.as_str(), lesson.id.as_str()))
                {
                    Some(e)
                        if !e.source_fingerprint.is_empty()
                            && e.source_fingerprint == fingerprint =>
                    {
                        LessonSignals {
                            terms: e.terms.iter().cloned().collect(),
                            headline_terms: e.headline_terms.iter().cloned().collect(),
                            term_weights: e.term_weights.clone(),
                            headline_text: e.headline_text.clone(),
                            concepts: e.concepts.clone(),
                            text: e.text.clone(),
                            content_hash: e.content_hash.clone(),
                            clips: e.clips.clone(),
                            book_sources: if lesson_has_book_pdf(lesson) {
                                match &cache {
                                    Some(c) => cached_book_sources(
                                        c,
                                        &m.id,
                                        &mo.id,
                                        &lesson.id,
                                        &lesson.title,
                                    ),
                                    None => Vec::new(),
                                }
                            } else {
                                Vec::new()
                            },
                        }
                    }
                    _ => collect_lesson_signals(archive_root, &m.id, &mo.id, &mo.title, lesson),
                };

                let role = classify_lesson_role(&lesson.title).to_string();
                if role == "core" {
                    core_lesson_count += 1;
                }
                if Some(mod_idx) == last_non_empty_mod_idx
                    || is_closing_or_handoff_lesson(&mo.title, &lesson.title)
                {
                    if !sig.text.trim().is_empty() {
                        outro_parts.push(sig.text.to_lowercase());
                    }
                    // Also keep raw markdown so outbound URL slugs (e.g. `t2-german-foundations`)
                    // remain visible even on a `TextCache` hit where `sig.text` stripped URLs.
                    if let Ok(raw_md) =
                        read_lesson_markdown(archive_root, &m.id, &mo.id, &lesson.id)
                    {
                        if !raw_md.trim().is_empty() {
                            outro_parts.push(raw_md.to_lowercase());
                        }
                    }
                }
                if let Some(pack) = &mut lang_pack {
                    pack.harvest_archive_vocab_lesson(&lesson.title, &sig.text);
                    if role == "core" {
                        for c in pack.match_concepts(&sig.headline_text, &sig.text) {
                            push_unique(&mut sig.concepts, normalize_tag(&c));
                        }
                    }
                }

                lesson_titles.push(lesson.title.clone());
                terms.extend(sig.terms.iter().cloned());
                for (tok, w) in &sig.term_weights {
                    *course_term_weights.entry(tok.clone()).or_default() += *w;
                }
                if role == "core" && course_body_sample.len() < 250_000 {
                    course_body_sample.push_str(&sig.text);
                    course_body_sample.push('\n');
                }
                for c in &sig.concepts {
                    push_unique(&mut concepts, c.clone());
                }
                book_sources.extend(sig.book_sources);
                let mut headline_vec: Vec<String> = sig.headline_terms.into_iter().collect();
                headline_vec.sort();
                lesson_entries.push(LessonCatalogEntry {
                    course_id: m.id.clone(),
                    course_title: m.title.clone(),
                    source_host: source_host.clone(),
                    module_id: mo.id.clone(),
                    module_title: mo.title.clone(),
                    lesson_id: lesson.id.clone(),
                    lesson_title: lesson.title.clone(),
                    role,
                    concepts: sig.concepts,
                    terms: sig.terms.into_iter().collect(),
                    headline_terms: headline_vec,
                    term_weights: sig.term_weights,
                    clips: sig.clips,
                    headline_text: sig.headline_text,
                    content_hash: sig.content_hash,
                    text: sig.text,
                    source_fingerprint: fingerprint,
                });
            }
        }

        let vocab_estimate = lang_pack
            .as_ref()
            .and_then(|pack| pack.estimate_vocab_level(&course_body_sample));
        let base_language_primer_signal = effective_udc_for_pack.starts_with("811")
            && course_body_sample.len() >= 1000
            && vocab_estimate.is_none();

        courses.push(CourseCatalogEntry {
            course_id: m.id,
            title: m.title,
            subject: m.subject,
            source_platform: m.source_platform,
            source_host,
            udc_code,
            udc_label,
            concepts,
            lesson_titles,
            terms: terms.into_iter().collect(),
            term_weights: course_term_weights,
            vocab_estimate,
            core_lesson_count,
            outro_text: outro_parts.join("\n"),
            base_language_primer_signal,
        });
    }
    Ok((courses, lesson_entries, book_sources))
}

/// Course-level catalogue only (one-pass wrapper around `build_catalogs`).
pub fn build_catalog(archive_root: &Path) -> Result<Vec<CourseCatalogEntry>, String> {
    Ok(build_catalogs(archive_root)?.0)
}

/// Text + concept signals gathered for a single lesson.
struct LessonSignals {
    terms: HashSet<String>,
    headline_terms: HashSet<String>,
    term_weights: HashMap<String, u32>,
    headline_text: String,
    concepts: Vec<String>,
    /// Cleaned text for the Tier 2 text cache (title + notes + quiz + PDF + VTT text).
    text: String,
    /// SHA-256 (hex) of `text`: a cache key so later tiers can skip unchanged lessons.
    content_hash: String,
    /// Timestamped playable sentence clips parsed from `.vtt` caption tracks.
    clips: Vec<MediaClip>,
    /// Page texts of book-like PDFs read during this same pass (for book page mapping).
    book_sources: Vec<BookSource>,
}

/// Gather the deterministic signals for one lesson: its title, module title, lesson notes
/// (`lesson.md`), `.vtt` captions, quiz text + quiz concepts, and PDF filenames + PDF text layers.
fn collect_lesson_signals(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    module_title: &str,
    lesson: &crate::spec::CourseLesson,
) -> LessonSignals {
    let mut terms: HashSet<String> = title_tokens(&lesson.title);
    let mut headline_terms: HashSet<String> = terms.clone();
    headline_terms.extend(title_tokens(module_title));

    let mut term_weights: HashMap<String, u32> = HashMap::new();
    for t in &headline_terms {
        *term_weights.entry(t.clone()).or_default() += HEADLINE_FIELD_WEIGHT;
    }

    let mut headline_parts: Vec<String> = vec![lesson.title.clone(), module_title.to_string()];
    let mut concepts: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut clips: Vec<MediaClip> = Vec::new();
    let mut book_sources: Vec<BookSource> = Vec::new();
    let title_is_book = looks_like_book_title(&lesson.title);
    text.push_str(&lesson.title);
    text.push_str("\n\n");

    let mut md_had_transcript = false;
    if let Ok(md) = read_lesson_markdown(archive_root, course_id, module_id, &lesson.id) {
        md_had_transcript = md.to_lowercase().contains("## video transcript");
        let (cleaned, md_headings) = clean_lesson_markdown_and_headings(&md);
        if !md_headings.is_empty() {
            headline_parts.push(md_headings.clone());
            for ht in title_tokens(&md_headings) {
                headline_terms.insert(ht.clone());
                *term_weights.entry(ht).or_default() += HEADLINE_FIELD_WEIGHT / 2;
            }
        }
        for tok in ordered_tokens(&cleaned, false) {
            terms.insert(tok.clone());
            *term_weights.entry(tok).or_default() += 1;
        }
        text.push_str(&cleaned);
        text.push_str("\n\n");
    }

    if let Ok(quiz_entries) = list_lesson_quizzes(archive_root, course_id, module_id, &lesson.id) {
        for entry in quiz_entries {
            if let Some(quiz) = entry.quiz {
                if !quiz.meta.title.trim().is_empty() {
                    headline_parts.push(quiz.meta.title.clone());
                    for ht in title_tokens(&quiz.meta.title) {
                        headline_terms.insert(ht.clone());
                        *term_weights.entry(ht).or_default() += QUIZ_FIELD_WEIGHT;
                    }
                }
                for q in quiz.questions {
                    let qtext = strip_urls(&q.question);
                    for tok in ordered_tokens(&qtext, false) {
                        terms.insert(tok.clone());
                        *term_weights.entry(tok).or_default() += QUIZ_FIELD_WEIGHT;
                    }
                    text.push_str(&qtext);
                    text.push('\n');
                    for opt in &q.options {
                        let otext = strip_urls(opt);
                        for tok in ordered_tokens(&otext, false) {
                            terms.insert(tok.clone());
                            *term_weights.entry(tok).or_default() += 1;
                        }
                        text.push_str(&otext);
                        text.push('\n');
                    }
                    let ftext = strip_urls(&q.feedback);
                    for tok in ordered_tokens(&ftext, false) {
                        terms.insert(tok.clone());
                        *term_weights.entry(tok).or_default() += 1;
                    }
                    text.push_str(&ftext);
                    text.push('\n');
                    for c in q.concepts {
                        push_unique(&mut concepts, normalize_tag(&c));
                    }
                }
            }
        }
    }

    // Parse `.vtt` caption files (for BOTH video and standalone audio lessons!) into playable
    // timestamped `MediaClip`s, and index their text when `lesson.md` lacked an inline transcript.
    let primary_media = lesson
        .assets
        .iter()
        .find(|a| !a.file.is_empty() && is_av_media_asset(&a.asset_type, &a.file))
        .map(|a| a.file.trim().trim_start_matches("./").to_string())
        .or_else(|| {
            FALLBACK_AV_FILENAMES.iter().find_map(|name| {
                let rel = format!("{}/{}/{}", module_id, lesson.id, name);
                resolve_course_file(archive_root, course_id, &rel)
                    .ok()
                    .filter(|p| p.is_file())
                    .map(|_| (*name).to_string())
            })
        })
        .unwrap_or_else(|| "video.mp4".to_string());
    let mut vtt_candidates: Vec<String> = lesson
        .assets
        .iter()
        .filter(|a| {
            !a.file.is_empty()
                && (a.asset_type == "captions" || a.file.to_ascii_lowercase().ends_with(".vtt"))
        })
        .map(|a| a.file.trim().trim_start_matches("./").to_string())
        .collect();
    if let Some(sib) = sibling_vtt_name(&primary_media) {
        vtt_candidates.push(sib);
    }
    for fallback in FALLBACK_VTT_FILENAMES {
        vtt_candidates.push((*fallback).to_string());
    }
    let mut seen_vtt: HashSet<String> = HashSet::new();
    for vtt_rel_in_lesson in vtt_candidates {
        if vtt_rel_in_lesson.starts_with("._") || !seen_vtt.insert(vtt_rel_in_lesson.clone()) {
            continue;
        }
        let rel = format!("{}/{}/{}", module_id, lesson.id, vtt_rel_in_lesson);
        if let Ok(abs) = resolve_course_file(archive_root, course_id, &rel) {
            if let Ok(raw_vtt) = crate::text_hygiene::read_text_smart(&abs) {
                let cues = parse_vtt_cues(&raw_vtt);
                if !cues.is_empty() {
                    clips.extend(cues_to_media_clips(&cues, &primary_media));
                    if !md_had_transcript {
                        let vtt_text = strip_urls(&cues_to_transcript(&cues));
                        if !vtt_text.is_empty() {
                            for tok in ordered_tokens(&vtt_text, false) {
                                terms.insert(tok.clone());
                                *term_weights.entry(tok).or_default() += 1;
                            }
                            text.push_str(&vtt_text);
                            text.push_str("\n\n");
                        }
                    }
                }
            }
        }
    }
    // Fall back to a background-generated `.vtt` transcript in `state/transcripts/` when no
    // archived `.vtt` lived inside the read-only course folder.
    if clips.is_empty() {
        let gen_vtt =
            crate::practice::generated_vtt_path(archive_root, course_id, module_id, &lesson.id);
        if let Ok(raw_vtt) = crate::text_hygiene::read_text_smart(&gen_vtt) {
            let cues = parse_vtt_cues(&raw_vtt);
            if !cues.is_empty() {
                clips.extend(cues_to_media_clips(&cues, &primary_media));
                if !md_had_transcript {
                    let vtt_text = strip_urls(&cues_to_transcript(&cues));
                    if !vtt_text.is_empty() {
                        for tok in ordered_tokens(&vtt_text, false) {
                            terms.insert(tok.clone());
                            *term_weights.entry(tok).or_default() += 1;
                        }
                        text.push_str(&vtt_text);
                        text.push_str("\n\n");
                    }
                }
            }
        }
    }

    for a in &lesson.assets {
        if a.asset_type == "pdf" && !a.file.is_empty() {
            let clean = a.file.trim().trim_start_matches("./");
            // Skip macOS AppleDouble resource-fork sidecars (`._name.pdf`).
            if clean.starts_with("._") || clean.contains("/._") {
                continue;
            }
            // Filename is always a cheap signal; also try to read the text layer.
            for tok in ordered_tokens(clean, false) {
                terms.insert(tok.clone());
                *term_weights.entry(tok).or_default() += QUIZ_FIELD_WEIGHT;
            }
            headline_parts.push(clean.to_string());
            for ht in title_tokens(clean) {
                headline_terms.insert(ht.clone());
                *term_weights.entry(ht).or_default() += QUIZ_FIELD_WEIGHT;
            }
            // Always keep the filename in the text: it is a term source even when the PDF is
            // missing/pending or has no text layer, so `tokens_from(text)` must equal the terms.
            text.push_str(&format!("\n\n[PDF: {}]\n", clean));
            let rel = format!("{}/{}/{}", module_id, lesson.id, clean);
            if let Ok(abs) = resolve_course_file(archive_root, course_id, &rel) {
                if abs.is_file() {
                    let book_like = title_is_book || looks_like_book_title(clean);
                    let (mut pdf_text, mut page_texts) = if book_like {
                        let pages: Vec<String> =
                            extract_pages(&abs).iter().map(|p| strip_urls(p)).collect();
                        if pages.is_empty() {
                            (extract_text(&abs), Vec::new())
                        } else {
                            (pages.join("\n\n"), pages)
                        }
                    } else {
                        (extract_text(&abs), Vec::new())
                    };
                    // Fold non-destructive OCR cache pages when a PDF had little/no text layer.
                    if pdf_text.trim().len() < 32 {
                        if let Some(pdf_hash) = crate::practice::fast_file_sha256(&abs) {
                            if let Some(ocr_pages) =
                                crate::practice::load_cached_pdf_ocr(archive_root, &pdf_hash)
                            {
                                let cleaned_pages: Vec<String> =
                                    ocr_pages.iter().map(|p| strip_urls(&p.text)).collect();
                                let joined = cleaned_pages.join("\n\n");
                                if !joined.trim().is_empty() {
                                    pdf_text = joined;
                                    if book_like {
                                        page_texts = cleaned_pages;
                                    }
                                }
                            }
                        }
                    }
                    if !pdf_text.is_empty() {
                        for tok in ordered_tokens(&pdf_text, false) {
                            terms.insert(tok.clone());
                            *term_weights.entry(tok).or_default() += 1;
                        }
                        text.push_str(&pdf_text);
                    }
                    if !page_texts.is_empty() {
                        book_sources.push(BookSource {
                            course_id: course_id.to_string(),
                            module_id: module_id.to_string(),
                            lesson_id: lesson.id.clone(),
                            lesson_title: lesson.title.clone(),
                            book_file: clean.to_string(),
                            page_texts,
                        });
                    }
                }
            }
        }
    }

    let content_hash = crate::social::sha256_hex(text.as_bytes());
    LessonSignals {
        terms,
        headline_terms,
        term_weights,
        headline_text: headline_parts.join("\n"),
        concepts,
        text,
        content_hash,
        clips,
        book_sources,
    }
}

/// One lesson reduced to the metadata + text tokens used for lesson-level matching.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonCatalogEntry {
    pub course_id: String,
    pub course_title: String,
    /// Host of the course's `sourceUrl`; lessons from the same series are skipped.
    pub source_host: String,
    pub module_id: String,
    pub module_title: String,
    pub lesson_id: String,
    pub lesson_title: String,
    /// `"core"` (substantive teaching lesson) or `"meta"` (welcome/recap/checklist wrapper).
    #[serde(default = "default_lesson_role")]
    pub role: String,
    pub concepts: Vec<String>,
    pub terms: Vec<String>,
    /// High-signal title/module/heading tokens + 2-word bigrams.
    #[serde(default)]
    pub headline_terms: Vec<String>,
    /// Within-lesson field-weighted token occurrences (for TF-IDF keywords & Ruzicka overlap).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub term_weights: HashMap<String, u32>,
    /// Playable sentence clips extracted from `.vtt` caption tracks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<MediaClip>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub headline_text: String,
    /// SHA-256 (hex) of the cleaned lesson text (see `text_cache_path`).
    pub content_hash: String,
    /// Cleaned text used for tokenising; persisted in the text cache, not in this struct's JSON.
    pub text: String,
    /// Hash of the lesson folder's file metadata (relative path, size, mtime) — the cache key.
    pub source_fingerprint: String,
}

fn default_lesson_role() -> String {
    "core".to_string()
}

/// A candidate match between two lessons of different courses.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonOverlap {
    pub course_a_id: String,
    pub course_a_title: String,
    pub module_a_id: String,
    pub lesson_a_id: String,
    pub lesson_a_title: String,
    pub course_b_id: String,
    pub course_b_title: String,
    pub module_b_id: String,
    pub lesson_b_id: String,
    pub lesson_b_title: String,
    pub reasons: Vec<OverlapReason>,
    pub score: u32,
    /// Which producer made this assessment: "tier1" (deterministic) today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Cap on how many lesson-overlap pairs are returned (highest score first).
const MAX_LESSON_OVERLAPS: usize = 200;

/// Lesson-level catalogue only (one-pass wrapper around `build_catalogs`).
pub fn build_lesson_catalog(archive_root: &Path) -> Result<Vec<LessonCatalogEntry>, String> {
    Ok(build_catalogs(archive_root)?.1)
}

/// Effective field multiplier of a term inside a lesson (title/heading terms boosted,
/// body terms log-saturated so one repeated filler word doesn't dominate).
fn lesson_term_multiplier(lesson: &LessonCatalogEntry, term: &str, headline_set: &HashSet<&str>) -> f64 {
    let in_head = headline_set.contains(term);
    let raw_tf = lesson.term_weights.get(term).copied().unwrap_or(1);
    let base = if in_head {
        HEADLINE_FIELD_WEIGHT as f64
    } else {
        1.0 + (raw_tf as f64).ln().min(2.5)
    };
    // Bigrams carry two words of specificity.
    if term.contains(' ') {
        base * 1.5
    } else {
        base
    }
}

/// Compute candidate lesson-level matches between different courses using field-weighted
/// Generalized Jaccard (Ruzicka similarity) over lesson + headline terms and bigrams, plus
/// concept overlap. Meta/wrapper lessons are dampened so core teaching lessons rank first.
pub fn compute_lesson_overlaps(lessons: &[LessonCatalogEntry]) -> Vec<LessonOverlap> {
    let total = lessons.len();
    if total < 2 {
        return Vec::new();
    }

    // Lesson-level document frequency across `terms ∪ headline_terms`: rarer shared terms count more.
    let all_term_sets: Vec<HashSet<&str>> = lessons
        .iter()
        .map(|e| {
            e.terms
                .iter()
                .chain(e.headline_terms.iter())
                .map(|s| s.as_str())
                .collect()
        })
        .collect();
    let headline_sets: Vec<HashSet<&str>> = lessons
        .iter()
        .map(|e| e.headline_terms.iter().map(|s| s.as_str()).collect())
        .collect();

    let mut df: HashMap<String, usize> = HashMap::new();
    for unique in &all_term_sets {
        for &t in unique {
            *df.entry(t.to_string()).or_insert(0) += 1;
        }
    }

    let weight_of = |t: &str| -> u32 {
        if total <= 2 {
            return 5;
        }
        let freq = df.get(t).copied().unwrap_or(1);
        if freq >= total {
            0
        } else {
            (((total as f64) / (freq as f64)).ln() * 10.0).round() as u32
        }
    };

    let mut out = Vec::new();
    for (i, a) in lessons.iter().enumerate() {
        for (offset, b) in lessons[i + 1..].iter().enumerate() {
            let j = i + 1 + offset;
            if a.course_id == b.course_id {
                continue; // lesson matches only make sense across different courses
            }
            if !a.source_host.is_empty()
                && a.source_host == b.source_host
                && !is_multi_creator_host(&a.source_host)
            {
                continue; // same single-school series: overlaps are expected and drown out cross-series matches
            }

            let mut reasons = Vec::new();
            let mut score = 0u32;

            let a_concepts: HashSet<&str> = a.concepts.iter().map(|s| s.as_str()).collect();
            let b_concepts: HashSet<&str> = b.concepts.iter().map(|s| s.as_str()).collect();
            let mut shared_concept_count = 0usize;
            for c in &b.concepts {
                if a_concepts.contains(c.as_str()) {
                    shared_concept_count += 1;
                    reasons.push(OverlapReason::SharedConcept(c.clone()));
                }
            }
            if shared_concept_count > 0 {
                let concept_union = a_concepts.union(&b_concepts).count().max(1);
                let concept_jaccard = shared_concept_count as f64 / concept_union as f64;
                score += ((concept_jaccard * 35.0).round() as u32).max(12);
            }

            let a_terms = &all_term_sets[i];
            let b_terms = &all_term_sets[j];
            let a_head = &headline_sets[i];
            let b_head = &headline_sets[j];

            let mut scored_terms: Vec<(u32, String)> = Vec::new();
            let mut shared_weight = 0.0f64;
            let mut union_weight = 0.0f64;

            for &t in a_terms.union(b_terms) {
                let idf = weight_of(t) as f64;
                if idf <= 0.0 {
                    continue;
                }
                let wa = if a_terms.contains(t) {
                    idf * lesson_term_multiplier(a, t, a_head)
                } else {
                    0.0
                };
                let wb = if b_terms.contains(t) {
                    idf * lesson_term_multiplier(b, t, b_head)
                } else {
                    0.0
                };
                let min_w = wa.min(wb);
                let max_w = wa.max(wb);
                shared_weight += min_w;
                union_weight += max_w;
                if min_w > 0.0 {
                    scored_terms.push((min_w.round() as u32, t.to_string()));
                }
            }
            scored_terms.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.cmp(&y.1)));

            if union_weight > 0.0 {
                score += ((shared_weight / union_weight) * 100.0).round() as u32;
            }
            for (_, t) in scored_terms.into_iter().take(MAX_EMITTED_TERM_REASONS) {
                reasons.push(OverlapReason::SharedTerm(t));
            }

            // Dampen administrative/recap wrapper lessons so substantive topic pairs lead.
            if a.role == "meta" || b.role == "meta" {
                score /= 5;
            }

            if !reasons.is_empty() && score > 0 {
                out.push(LessonOverlap {
                    course_a_id: a.course_id.clone(),
                    course_a_title: a.course_title.clone(),
                    module_a_id: a.module_id.clone(),
                    lesson_a_id: a.lesson_id.clone(),
                    lesson_a_title: a.lesson_title.clone(),
                    course_b_id: b.course_id.clone(),
                    course_b_title: b.course_title.clone(),
                    module_b_id: b.module_id.clone(),
                    lesson_b_id: b.lesson_id.clone(),
                    lesson_b_title: b.lesson_title.clone(),
                    reasons,
                    score,
                    origin: "tier1".to_string(),
                });
            }
        }
    }

    out.sort_by(|x, y| {
        y.score
            .cmp(&x.score)
            .then_with(|| x.course_a_id.cmp(&y.course_a_id))
            .then_with(|| x.lesson_a_id.cmp(&y.lesson_a_id))
            .then_with(|| x.course_b_id.cmp(&y.course_b_id))
            .then_with(|| x.lesson_b_id.cmp(&y.lesson_b_id))
    });
    out.truncate(MAX_LESSON_OVERLAPS);
    out
}

/// A set of courses that appear to belong to one series (same source site).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseSeries {
    /// Series key (`sourceHost::udcCode`, e.g. "germanyfastlane.com::811.112.2").
    pub key: String,
    /// Human-friendly label (common title stem when there is one, else the key).
    pub label: String,
    /// How members were ordered: "cefr" | "number" | "handoff" | "primer" | "unknown" | "user" | "native".
    pub ordered_by: String,
    /// Ordered course ids (only groups with 2+ courses are returned).
    pub course_ids: Vec<String>,
    /// Sorting provenance: "tier1" (deterministic, this module), "tier2" (embeddings),
    /// "tier3" (LLM), "native" (course-authored), or "user" (hand-edited). Higher precedence
    /// never gets overwritten: native = user > tier3 > tier2 > tier1.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Serde fallback for older records without `origin`: tier1 (the only producer so far).
/// New producers must still set `origin` explicitly.
fn default_series_origin() -> String {
    "tier1".to_string()
}

/// Precedence rank of an `origin` string. Human-sourced values share the top rank:
/// `native` (the course's own hand-authored value) and `user` (a learner edit).
/// Precedence: `native` = `user` > tier3 > tier2 > tier1 > unknown.
pub(crate) fn origin_rank(origin: &str) -> u8 {
    match origin.to_ascii_lowercase().as_str() {
        "user" | "human" | "native" => 4,
        "tier3" => 3,
        "tier2" => 2,
        "tier1" | "machine" => 1,
        _ => 0,
    }
}

/// Does a user edit of a record with this `origin` need a confirmation warning first?
///
/// `native` values are hand-authored content shipped with an Anamnesis-native course. A
/// user may still override them (same priority band as `user`), but the UI must warn that
/// the original value will be replaced. All other origins need no warning.
pub fn user_edit_needs_warning(origin: &str) -> bool {
    origin.eq_ignore_ascii_case("native")
}

/// The source-platform convention that marks an Anamnesis-native course.
pub fn is_native_source_platform(source_platform: &str) -> bool {
    matches!(
        source_platform.trim().to_ascii_lowercase().as_str(),
        "anamnesis" | "native"
    )
}

/// Normalize a source URL to its host (lowercase, without "www.").
fn source_host_from_url(url: &str) -> String {
    let no_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let authority = no_scheme.split('/').next().unwrap_or("").trim();
    let host = authority.split(':').next().unwrap_or("").to_lowercase();
    host.strip_prefix("www.").unwrap_or(&host).to_string()
}

/// Public multi-creator platforms where sharing a hostname does not imply a single author's series.
fn is_multi_creator_host(host: &str) -> bool {
    matches!(
        host,
        "youtube.com"
            | "youtu.be"
            | "udemy.com"
            | "coursera.org"
            | "edx.org"
            | "skillshare.com"
            | "khanacademy.org"
    )
}

/// Rank both CEFR tokens (`"A1".."C2"`) and general-subject difficulty labels
/// (`"Beginner"`, `"Elementary"`, `"Intermediate"`, `"Upper-Intermediate"`, `"Advanced"`, `"Expert"`).
pub fn curriculum_level_rank(level: &str) -> Option<u8> {
    let low = level.trim().to_ascii_lowercase();
    match low.as_str() {
        "a1" | "beginner" | "foundations" => Some(0),
        "a2" | "elementary" => Some(1),
        "b1" | "intermediate" => Some(2),
        "b2" | "upper-intermediate" | "upper intermediate" => Some(3),
        "c1" | "advanced" => Some(4),
        "c2" | "expert" | "mastery" => Some(5),
        _ => cefr_rank(level),
    }
}

/// CEFR rank of a standalone level token in a title ("A1" -> 0 ... "C2" -> 5).
fn cefr_rank(title: &str) -> Option<u8> {
    for raw in title.split(|c: char| !c.is_alphanumeric()) {
        let t = raw.to_ascii_lowercase();
        let rank = match t.as_str() {
            "a1" => 0,
            "a2" => 1,
            "b1" => 2,
            "b2" => 3,
            "c1" => 4,
            "c2" => 5,
            _ => continue,
        };
        return Some(rank);
    }
    None
}

/// Last sequence number token in a title ("German Foundations 2" -> 2), ignoring 4-digit years.
fn number_rank(title: &str) -> Option<u32> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|t| t.parse::<u32>().ok())
        .rfind(|&n| !(1900..=2100).contains(&n))
}

/// Fallback title-based series key: meaningful title words with level tokens/numbers removed.
fn series_stem(title: &str) -> String {
    let mut toks: Vec<String> = title
        .split(|c: char| !c.is_alphanumeric())
        .map(|t| t.to_lowercase())
        .filter(|t| !t.is_empty())
        .filter(|t| {
            !matches!(
                t.as_str(),
                "course" | "courses" | "level" | "part" | "vol" | "volume" | "the" | "a" | "an"
            )
        })
        .filter(|t| cefr_rank(t).is_none())
        .filter(|t| t.parse::<u32>().is_err())
        .collect();
    toks.sort();
    toks.join(" ")
}

/// The most specific UDC subject code available for a course: the effective classification
/// when one exists, otherwise the Tier 1 suggestion. Empty only when neither exists.
fn series_subject_code(e: &CourseCatalogEntry) -> String {
    if !e.udc_code.trim().is_empty() {
        e.udc_code.trim().to_string()
    } else {
        crate::classification::suggest_udc_for_course(&e.title, &e.subject)
            .map(|c| c.code)
            .unwrap_or_default()
    }
}

/// True when a module or lesson title indicates a closing / next-step handoff section.
fn is_closing_or_handoff_lesson(module_title: &str, lesson_title: &str) -> bool {
    let m = module_title.to_lowercase();
    let l = lesson_title.to_lowercase();
    const CUES: &[&str] = &[
        "next step",
        "now what",
        "continued learning",
        "what's next",
        "whats next",
        "where to go",
        "course completed",
        "wrap-up",
        "wrap up",
        "outro",
        "congrats",
    ];
    CUES.iter().any(|cue| m.contains(cue) || l.contains(cue))
}

/// Normalize text to lowercase alphanumeric tokens joined by single spaces.
fn normalize_alnum_phrase(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Check whether `needle` appears in `haystack` on non-alphanumeric boundaries.
/// When `!allow_trailing_number`, rejects matches immediately followed by a sequel token
/// (`"2"`, `"3"`, `"ii"`, `"iii"`) so `"german-foundations-2"` does not match `"german-foundations"`.
fn contains_bounded_phrase(haystack: &str, needle: &str, allow_trailing_number: bool) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let mut search_from = 0usize;
    while let Some(rel) = haystack[search_from..].find(needle) {
        let start = search_from + rel;
        let end = start + needle.len();
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        if before_ok && after_ok {
            if allow_trailing_number {
                return true;
            }
            let after_slice = haystack[end..].trim_start_matches(|c: char| c.is_whitespace() || c == '-' || c == '_' || c == '®' || c == '™');
            let next_tok: String = after_slice
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect();
            let next_low = next_tok.to_ascii_lowercase();
            let is_sequel_num = matches!(next_low.as_str(), "2" | "3" | "4" | "5" | "ii" | "iii" | "iv" | "v");
            if !is_sequel_num {
                return true;
            }
        }
        search_from = start + needle.len().max(1);
    }
    false
}

/// True when course A's closing/handoff lessons explicitly mention or link to course B.
fn course_mentions_handoff_to(a: &CourseCatalogEntry, b: &CourseCatalogEntry) -> bool {
    if a.course_id == b.course_id || a.outro_text.trim().is_empty() {
        return false;
    }
    let raw_outro = a.outro_text.to_lowercase();
    let slug = b.course_id.trim().to_lowercase();
    if slug.len() >= 5 {
        let allow_num = slug.chars().last().is_some_and(|c| c.is_ascii_digit());
        if contains_bounded_phrase(&raw_outro, &slug, allow_num) {
            return true;
        }
    }
    let norm_title = normalize_alnum_phrase(&b.title);
    if norm_title.split_whitespace().count() >= 2 || norm_title.len() >= 10 {
        let phrase_outro = normalize_alnum_phrase(&a.outro_text);
        let allow_num = norm_title.chars().last().is_some_and(|c| c.is_ascii_digit());
        if contains_bounded_phrase(&phrase_outro, &norm_title, allow_num) {
            return true;
        }
    }
    false
}

/// True when a course title carries a beginner primer/starter cue.
fn has_primer_title_cue(title: &str) -> bool {
    let norm = normalize_alnum_phrase(title);
    const PHRASES: &[&str] = &[
        "primer",
        "unlocking",
        "intro",
        "introduction",
        "starter",
        "kickstart",
        "crash course",
        "getting started",
        "first steps",
    ];
    PHRASES.iter().any(|p| contains_bounded_phrase(&norm, p, true))
}

/// True when a course looks like a compact foundational primer preceding a fuller course.
fn looks_like_primer_course(e: &CourseCatalogEntry) -> bool {
    e.core_lesson_count > 0
        && e.core_lesson_count <= 12
        && cefr_rank(&e.title).is_none()
        && (has_primer_title_cue(&e.title) || e.base_language_primer_signal)
}

/// Group courses into series by **source host AND subject UDC**, then order each series by
/// CEFR level token, trailing number, explicit next-step handoff, primer scope, else alphabetically.
///
/// Using the full UDC code (not just the top wing) keeps two same-source courses apart when
/// they are different subjects — e.g. a piano course (`786.2`) and a guitar course
/// (`787.87`) on one site do not merge, while all SpeedyGerman levels (`811.112.2`) do.
pub fn detect_series(entries: &[CourseCatalogEntry]) -> Vec<CourseSeries> {
    let mut groups: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        let host = e.source_host.clone();
        let udc = series_subject_code(e);
        // A series needs at least one of (source, subject); never group on nothing.
        if host.is_empty() && udc.is_empty() {
            continue;
        }
        let key = format!("{}::{}", host, udc);
        groups.entry(key).or_default().push(i);
    }

    let mut out = Vec::new();
    for (key, mut idxs) in groups {
        if idxs.len() < 2 {
            continue;
        }

        let stems: Vec<String> = idxs
            .iter()
            .map(|&i| series_stem(&entries[i].title))
            .collect();
        let common_stem =
            !stems.is_empty() && !stems[0].is_empty() && stems.iter().all(|s| s == &stems[0]);
        let numbered_count = idxs
            .iter()
            .filter(|&&i| number_rank(&entries[i].title).is_some())
            .count();

        let ordered_by = if idxs.iter().all(|&i| cefr_rank(&entries[i].title).is_some()) {
            idxs.sort_by_key(|&i| cefr_rank(&entries[i].title).unwrap_or(u8::MAX));
            "cefr"
        } else if numbered_count >= 2 || (numbered_count == 1 && common_stem) {
            idxs.sort_by_key(|&i| number_rank(&entries[i].title).unwrap_or(1));
            "number"
        } else {
            // Check explicit next-step / outro handoff edges (`A -> B`).
            let m = idxs.len();
            let mut adj: Vec<Vec<usize>> = vec![Vec::new(); m];
            let mut indeg: Vec<usize> = vec![0; m];
            let mut edge_count = 0usize;
            for a_pos in 0..m {
                for b_pos in 0..m {
                    if a_pos == b_pos {
                        continue;
                    }
                    let a = &entries[idxs[a_pos]];
                    let b = &entries[idxs[b_pos]];
                    if course_mentions_handoff_to(a, b) && !course_mentions_handoff_to(b, a) {
                        adj[a_pos].push(b_pos);
                        indeg[b_pos] += 1;
                        edge_count += 1;
                    }
                }
            }

            let topo_order = if edge_count > 0 {
                let mut remaining: Vec<usize> = (0..m).filter(|&p| indeg[p] == 0).collect();
                let mut sorted_pos: Vec<usize> = Vec::with_capacity(m);
                while !remaining.is_empty() {
                    remaining.sort_by(|&pa, &pb| {
                        let ea = &entries[idxs[pa]];
                        let eb = &entries[idxs[pb]];
                        (!looks_like_primer_course(ea))
                            .cmp(&(!looks_like_primer_course(eb)))
                            .then_with(|| {
                                number_rank(&ea.title)
                                    .unwrap_or(1)
                                    .cmp(&number_rank(&eb.title).unwrap_or(1))
                            })
                            .then_with(|| {
                                cefr_rank(&ea.title)
                                    .unwrap_or(u8::MAX)
                                    .cmp(&cefr_rank(&eb.title).unwrap_or(u8::MAX))
                            })
                            .then_with(|| ea.core_lesson_count.cmp(&eb.core_lesson_count))
                            .then_with(|| ea.title.cmp(&eb.title))
                    });
                    let cur = remaining.remove(0);
                    sorted_pos.push(cur);
                    for &next in &adj[cur] {
                        indeg[next] -= 1;
                        if indeg[next] == 0 {
                            remaining.push(next);
                        }
                    }
                }
                (sorted_pos.len() == m).then_some(sorted_pos)
            } else {
                None
            };

            if let Some(order) = topo_order {
                idxs = order.into_iter().map(|p| idxs[p]).collect();
                "handoff"
            } else if idxs.iter().any(|&i| {
                looks_like_primer_course(&entries[i])
                    && idxs.iter().any(|&j| {
                        j != i
                            && !looks_like_primer_course(&entries[j])
                            && entries[j].core_lesson_count
                                >= entries[i].core_lesson_count.max(1).saturating_mul(3)
                    })
            }) {
                idxs.sort_by(|&a, &b| {
                    let ea = &entries[a];
                    let eb = &entries[b];
                    (!looks_like_primer_course(ea))
                        .cmp(&(!looks_like_primer_course(eb)))
                        .then_with(|| ea.core_lesson_count.cmp(&eb.core_lesson_count))
                        .then_with(|| ea.title.cmp(&eb.title))
                });
                "primer"
            } else {
                idxs.sort_by(|&a, &b| entries[a].title.cmp(&entries[b].title));
                "unknown"
            }
        };
        let label = if common_stem {
            stems[0].clone()
        } else {
            key.clone()
        };
        out.push(CourseSeries {
            key,
            label,
            ordered_by: ordered_by.to_string(),
            course_ids: idxs.iter().map(|&i| entries[i].course_id.clone()).collect(),
            origin: "tier1".to_string(),
        });
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// Schema version for the persisted `state/library-analysis.json`.
pub const LIBRARY_ANALYSIS_SCHEMA_VERSION: u32 = 4;

/// Transparent breakdown of the three signals combined to estimate a course's CEFR level:
/// (1) explicit title/lesson badges, (2) cross-course topic/concept neighbour similarity,
/// and (3) target-language vocabulary + sentence complexity.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LevelSignals {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbor_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub neighbor_score: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocab_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vocab_score: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avg_sentence_words: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_primer: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier3_evidence: Option<String>,
}

/// A proposed directed edge between two concepts (e.g. `de:grammar:noun-gender` ->
/// `de:grammar:accusative`), seeded deterministically from consistent syllabus ordering
/// and asymmetric vocabulary dependency across shelved courses.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConceptEdge {
    pub from: String,
    pub to: String,
    /// `"prerequisite"` | `"related"`.
    pub kind: String,
    /// Course IDs whose lesson order supports `from` before `to`.
    #[serde(default)]
    pub supporting_courses: Vec<String>,
    pub evidence: String,
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Lightweight derived facts for one course (stored in `library-analysis.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseAnalysisEntry {
    pub course_id: String,
    pub title: String,
    #[serde(default)]
    pub source_host: String,
    /// CEFR level found in the title, if any ("A1".."C2").
    #[serde(default)]
    pub cefr_level: Option<String>,
    /// Series key this course belongs to, if any.
    #[serde(default)]
    pub series_key: Option<String>,
    /// 1-based position within its series (from the ordered `courseIds`).
    #[serde(default)]
    pub series_position: Option<usize>,
    /// Number of courses in its series.
    #[serde(default)]
    pub series_size: Option<usize>,
    /// Distinctive terms for this course (TF-IDF + headline-weighted).
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Resolved UDC assignment with its origin
    /// ("user" > "native"/"course.json" > "tier1" guess; tier2/tier3 reserved).
    #[serde(default)]
    pub udc_assignment: Option<UdcAssignment>,
    /// CEFR tokens found in lesson titles (content-level level hints).
    #[serde(default)]
    pub level_hints: Vec<String>,
    /// Best-guess CEFR level inferred by the ensemble (neighbor similarity + vocab + hints)
    /// when the course title itself has no CEFR badge.
    #[serde(default)]
    pub inferred_level: Option<String>,
    /// Confidence (0-100) of `inferred_level`.
    #[serde(default)]
    pub inferred_level_score: Option<u32>,
    /// Sub-signal breakdown (title badge, neighbor similarity, vocabulary profile).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_signals: Option<LevelSignals>,
    /// True when this course is a compact beginner primer preceding fuller courses.
    #[serde(default)]
    pub is_primer: bool,
    /// First lesson of the course.
    #[serde(default)]
    pub start_lesson: Option<LessonRef>,
    /// Last lesson of the course.
    #[serde(default)]
    pub end_lesson: Option<LessonRef>,
    /// Which producer made these course-level assessments: "tier1" today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// The resolved UDC assignment plus where it came from. Lowest priority is the
/// tier1 guess; it is used only when no user or course.json label exists.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UdcAssignment {
    pub code: String,
    pub label: String,
    /// "user" | "native" | "course.json" | "tier1" (tier2/tier3 reserved).
    pub origin: String,
}

/// A small lesson pointer used for start/end-of-course references.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonRef {
    pub module_id: String,
    pub lesson_id: String,
    pub title: String,
}

/// The persisted, user-editable result of the deterministic analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryAnalysis {
    pub schema_version: u32,
    pub generated_at: String,
    pub series: Vec<CourseSeries>,
    #[serde(default)]
    pub courses: Vec<CourseAnalysisEntry>,
    #[serde(default)]
    pub course_overlaps: Vec<CourseOverlap>,
    #[serde(default)]
    pub lesson_overlaps: Vec<LessonOverlap>,
    /// Course book/workbook PDFs and the page ranges matched to each lesson.
    #[serde(default)]
    pub book_mappings: Vec<BookMapping>,
    /// Distinctive terms per lesson (rarity-weighted).
    #[serde(default)]
    pub lesson_keywords: Vec<LessonKeywordEntry>,
    /// Flat `lesson -> book pages` index (same data as `bookMappings`, by lesson).
    #[serde(default)]
    pub lesson_book_pages: Vec<LessonBookPages>,
    /// Inverted keyword index: term -> lessons where it is a top keyword.
    #[serde(default)]
    pub topic_index: Vec<TopicEntry>,
    /// Document frequency per term across courses and lessons (Tier 2 sparse baseline).
    #[serde(default)]
    pub term_df: TermDf,
    /// Tier 1 lexical shortlist of lesson pairs for Tier 2 hybrid fusion.
    #[serde(default)]
    pub candidate_pairs: Vec<CandidatePair>,
    /// Proposed concept prerequisite edges derived from consistent syllabus order (`origin: "tier1"`).
    #[serde(default)]
    pub concept_edges: Vec<ConceptEdge>,
    /// Many-to-many situational place mappings per lesson (`origin`-gated via `origin_rank`).
    #[serde(default)]
    pub lesson_situations: Vec<LessonSituationEntry>,
    /// Concept territory labels per lesson (`origin`-gated via `origin_rank`:
    /// `native = user > tier3 > tier2 > tier1`).
    #[serde(default)]
    pub lesson_concept_labels: Vec<LessonConceptLabel>,
}

/// Persisted territory label override/refinement for a single lesson on the Concept Cartography
/// Map. Merged strictly via `origin_rank` so lower tiers never overwrite higher tiers, and
/// `user_edit_needs_warning("native")` guards hand-authored native course labels.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LessonConceptLabel {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub family_key: String,
    pub family_title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub icon: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub evidence: String,
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Situational place affinities for one lesson (many-to-many: a single lesson can belong to
/// `grocery_store`, `convenience_store`, `market`, `restaurant`, etc. simultaneously).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LessonSituationEntry {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default)]
    pub places: Vec<crate::situations::PlaceAffinity>,
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Document frequency of every term across the course and lesson catalogues.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TermDf {
    /// "tier1" today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
    #[serde(default)]
    pub course_count: usize,
    #[serde(default)]
    pub lesson_count: usize,
    /// Term -> number of courses whose term set contains it (BTreeMap: stable file order).
    #[serde(default)]
    pub course: BTreeMap<String, usize>,
    /// Term -> number of lessons whose term set contains it.
    #[serde(default)]
    pub lesson: BTreeMap<String, usize>,
}

/// One Tier 1 lexical shorthand candidate pair for Tier 2 to embed/rerank.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidatePair {
    pub course_a_id: String,
    pub course_a_title: String,
    pub module_a_id: String,
    pub lesson_a_id: String,
    pub lesson_a_title: String,
    pub course_b_id: String,
    pub course_b_title: String,
    pub module_b_id: String,
    pub lesson_b_id: String,
    pub lesson_b_title: String,
    /// IDF-weighted Jaccard score (0..100) from Tier 1.
    pub score: u32,
    /// The strongest shared terms that justified the candidate.
    pub shared_terms: Vec<String>,
    /// True when both lessons are in the same course (possible prerequisite pair).
    pub same_course: bool,
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Schema version of the Tier 2 text cache (`state/analysis-text-cache.json`).
/// Bump it whenever the extracted text or the fingerprint rules change (cache invalidates).
pub const TEXT_CACHE_SCHEMA_VERSION: u32 = 8;

/// Path of the cleaned-text cache handed to later analysis tiers.
pub fn text_cache_path(archive_root: &Path) -> std::path::PathBuf {
    archive_root.join("state").join("analysis-text-cache.json")
}

/// One lesson's cleaned text + content hash (Tier 2 cache entry).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonTextEntry {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    /// Concepts collected from the lesson's quiz questions (needed to rebuild signals on a hit).
    #[serde(default)]
    pub concepts: Vec<String>,
    /// Hash of the lesson folder's file metadata at extraction time.
    #[serde(default)]
    pub source_fingerprint: String,
    pub content_hash: String,
    pub text: String,
    /// The exact term set computed during extraction (title-stemmed + body-unstemmed),
    /// restored verbatim on a cache hit so re-tokenisation is unnecessary.
    #[serde(default)]
    pub terms: Vec<String>,
    /// High-signal title/module/heading tokens + 2-word bigrams.
    #[serde(default)]
    pub headline_terms: Vec<String>,
    /// Field-weighted term occurrence counts for TF-IDF keywords and Ruzicka overlap.
    #[serde(default)]
    pub term_weights: HashMap<String, u32>,
    /// Combined title/module/heading text for deterministic language-pack concept matching.
    #[serde(default)]
    pub headline_text: String,
    /// Timestamped playable sentence clips parsed from `.vtt` caption tracks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clips: Vec<MediaClip>,
}

/// One book page's cleaned text + content hash (Tier 2 cache entry).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookPageTextEntry {
    pub course_id: String,
    pub book_file: String,
    /// 1-based page number (same numbering as `bookMappings[].lessons[].ranges`).
    pub page: usize,
    pub content_hash: String,
    pub text: String,
}

/// The Tier 2 text cache: avoids re-reading lessons/quizzes and re-extracting PDFs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextCache {
    pub schema_version: u32,
    pub generated_at: String,
    pub origin: String,
    pub lessons: Vec<LessonTextEntry>,
    pub book_pages: Vec<BookPageTextEntry>,
}

/// Read the text cache, if it exists and parses.
pub fn load_text_cache(archive_root: &Path) -> Option<TextCache> {
    let raw = std::fs::read_to_string(text_cache_path(archive_root)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Flat per-lesson lookup into one book's page ranges.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonBookPages {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub book_file: String,
    pub pages: Vec<PageRange>,
    /// "tier1" today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Distinctive terms for one lesson (stored in `lessonKeywords`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonKeywordEntry {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub keywords: Vec<String>,
    /// "tier1" today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// One lesson that lists a keyword topic.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicLessonRef {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    /// 1-based position of the term in the lesson's rarity-ranked keyword list.
    pub rank: usize,
}

/// Inverted keyword index entry: a term and the lessons that use it as a top keyword.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopicEntry {
    pub term: String,
    pub lessons: Vec<TopicLessonRef>,
    /// "tier1" today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// A contiguous, 1-based inclusive page range in a book PDF.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PageRange {
    pub start: usize,
    pub end: usize,
    /// Average similarity score of the pages in this range (0-100).
    #[serde(default)]
    pub avg_score: u32,
}

/// Pages of one book PDF that belong to one lesson.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonPageRange {
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub ranges: Vec<PageRange>,
}

/// A course textbook/workbook PDF and the lesson → page-range map.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookMapping {
    pub course_id: String,
    pub book_title: String,
    /// Course-relative path (`<module>/<lesson>/<asset file>`).
    pub book_file: String,
    pub page_count: usize,
    /// How many pages matched a lesson above the score threshold.
    pub assigned_pages: usize,
    /// `assigned_pages / page_count` as a rounded percentage.
    pub coverage_percent: u32,
    pub lessons: Vec<LessonPageRange>,
    /// "tier1" today.
    #[serde(default = "default_series_origin")]
    pub origin: String,
}

/// Page texts of a book/workbook PDF, captured during the single Tier 1 read pass.
#[derive(Debug, Clone)]
pub struct BookSource {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    /// Asset filename relative to the lesson folder (e.g. "assets/document.pdf").
    pub book_file: String,
    /// Cleaned (URL-stripped) text, one entry per PDF page.
    pub page_texts: Vec<String>,
}

/// Does a lesson title or PDF filename look like an overarching book/workbook?
fn looks_like_book_title(title: &str) -> bool {
    let t = title.to_lowercase();
    [
        "exercise book",
        "workbook",
        "work book",
        "work_book",
        "textbook",
        "text book",
        "text_book",
        "course book",
        "coursebook",
        "course_book",
        "handbook",
        "übungsbuch",
        "uebungsbuch",
        "arbeitsbuch",
        "lehrbuch",
        "kursbuch",
    ]
    .iter()
    .any(|k| t.contains(k))
}

fn lesson_has_book_pdf(lesson: &crate::spec::CourseLesson) -> bool {
    if looks_like_book_title(&lesson.title) {
        return true;
    }
    lesson
        .assets
        .iter()
        .any(|a| a.asset_type == "pdf" && looks_like_book_title(&a.file))
}

/// Match pages of course book/workbook PDFs to the course's lessons.
///
/// Heuristic: a book is a PDF asset on a lesson whose title says book/workbook
/// (e.g. "SpeedyGerman A1 Exercise Book"). Every page is compared against every
/// lesson of the same course with the IDF-weighted Jaccard score; the best lesson
/// above a small threshold wins, and consecutive pages for the same lesson are
/// merged into ranges. Read-only. Takes the page texts captured in the single Tier 1
/// read pass (`BookSource`); also returns them with content hashes for the Tier 2 cache.
pub fn compute_book_mappings_from_sources(
    lessons: &[LessonCatalogEntry],
    sources: &[BookSource],
) -> (Vec<BookMapping>, Vec<BookPageTextEntry>) {
    /// Minimum per-page similarity before a page is assigned to a lesson.
    const MIN_PAGE_SCORE: u32 = 18;

    /// One book-candidate discovery hit: the book-like lesson and its PDF.
    struct Candidate {
        course_id: String,
        module_id: String,
        lesson_id: String,
        lesson_title: String,
        book_file: String,
    }
    /// A candidate with its extracted, tokenised page texts.
    struct Book {
        candidate: Candidate,
        pages: Vec<HashSet<String>>,
        page_texts: Vec<String>,
    }

    let mut books: Vec<Book> = Vec::new();
    for s in sources {
        if s.page_texts.is_empty() {
            continue;
        }
        let page_texts = s.page_texts.clone();
        let pages: Vec<HashSet<String>> = page_texts.iter().map(|p| tokens_from(p)).collect();
        books.push(Book {
            candidate: Candidate {
                course_id: s.course_id.clone(),
                module_id: s.module_id.clone(),
                lesson_id: s.lesson_id.clone(),
                lesson_title: s.lesson_title.clone(),
                book_file: s.book_file.clone(),
            },
            pages,
            page_texts,
        });
    }
    if books.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // IDF over all documents involved: every lesson + every book page.
    let mut df: HashMap<String, usize> = HashMap::new();
    let mut doc_count = 0usize;
    for l in lessons {
        doc_count += 1;
        let unique: HashSet<&str> = l.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *df.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    for b in &books {
        for page in &b.pages {
            doc_count += 1;
            for t in page {
                *df.entry(t.clone()).or_insert(0) += 1;
            }
        }
    }
    let weight_of = |t: &str| -> u32 {
        if doc_count <= 2 {
            return 5;
        }
        let freq = df.get(t).copied().unwrap_or(1);
        if freq >= doc_count {
            0
        } else {
            (((doc_count as f64) / (freq as f64)).ln() * 10.0).round() as u32
        }
    };

    let mut out: Vec<BookMapping> = Vec::new();

    for book in &books {
        let book_file = format!(
            "{}/{}/{}",
            book.candidate.module_id, book.candidate.lesson_id, book.candidate.book_file
        );
        // Target lessons: same course, excluding the lesson that owns the book and purely
        // administrative welcome/outro wrappers when substantive core lessons exist.
        let all_same_course: Vec<usize> = lessons
            .iter()
            .enumerate()
            .filter(|(_, l)| l.course_id == book.candidate.course_id)
            .filter(|(_, l)| {
                !(l.module_id == book.candidate.module_id
                    && l.lesson_id == book.candidate.lesson_id)
            })
            .map(|(i, _)| i)
            .collect();
        let core_targets: Vec<usize> = all_same_course
            .iter()
            .copied()
            .filter(|&i| lessons[i].role != "meta")
            .collect();
        let targets = if core_targets.is_empty() {
            all_same_course
        } else {
            core_targets
        };
        if targets.is_empty() {
            continue;
        }

        // Precompute each target lesson's term set + headline set for fast page scoring.
        let target_sets: Vec<(usize, HashSet<&str>, HashSet<&str>)> = targets
            .iter()
            .map(|&ti| {
                let l = &lessons[ti];
                let terms: HashSet<&str> = l.terms.iter().map(|s| s.as_str()).collect();
                let head: HashSet<&str> = l.headline_terms.iter().map(|s| s.as_str()).collect();
                (ti, terms, head)
            })
            .collect();

        // Raw score matrix (page -> Vec<score per target>) + monotonic syllabus-order prior:
        // workbooks progress in roughly the same sequence as syllabus lessons, so continuing
        // the current lesson or advancing forward slightly (`last_pos..=last_pos+2`) gets a
        // small continuity tie-breaker (+4 pts) instead of jumping 30 lessons backward on noise.
        const CONTINUITY_BONUS: u32 = 4;
        const BRIDGE_MIN_RAW_SCORE: u32 = 8;

        let mut page_raw_scores: Vec<Vec<u32>> = Vec::with_capacity(book.pages.len());
        let mut assignment: Vec<Option<(usize, u32)>> = Vec::with_capacity(book.pages.len());
        let mut last_target_pos: Option<usize> = None;

        for page in &book.pages {
            if page.is_empty() {
                page_raw_scores.push(Vec::new());
                assignment.push(None);
                continue;
            }
            let p_terms: HashSet<&str> = page.iter().map(|s| s.as_str()).collect();
            let mut raw_row = Vec::with_capacity(target_sets.len());
            let mut best: Option<(u32, u32, usize, usize)> = None; // (eff_score, raw_score, ti, pos)

            for (pos, (ti, a_terms, a_head)) in target_sets.iter().enumerate() {
                let shared: u32 = p_terms
                    .intersection(a_terms)
                    .map(|t| {
                        let w = weight_of(t);
                        if a_head.contains(t) {
                            w.saturating_mul(2)
                        } else {
                            w
                        }
                    })
                    .sum();
                let union: u32 = a_terms
                    .union(&p_terms)
                    .map(|t| {
                        let w = weight_of(t);
                        if a_head.contains(t) {
                            w.saturating_mul(2)
                        } else {
                            w
                        }
                    })
                    .sum();
                let raw_score = if union > 0 {
                    ((shared as f64 / union as f64) * 100.0).round() as u32
                } else {
                    0
                };
                raw_row.push(raw_score);

                let bonus = match last_target_pos {
                    Some(lp) if raw_score >= BRIDGE_MIN_RAW_SCORE && (lp..=lp + 2).contains(&pos) => {
                        CONTINUITY_BONUS
                    }
                    _ => 0,
                };
                let eff_score = raw_score + bonus;
                if eff_score >= MIN_PAGE_SCORE
                    && raw_score >= MIN_PAGE_SCORE.saturating_sub(CONTINUITY_BONUS)
                    && best.is_none_or(|(bs, _, _, _)| eff_score > bs)
                {
                    best = Some((eff_score, raw_score, *ti, pos));
                }
            }
            page_raw_scores.push(raw_row);
            if let Some((_, raw_score, ti, pos)) = best {
                last_target_pos = Some(pos);
                assignment.push(Some((ti, raw_score)));
            } else {
                assignment.push(None);
            }
        }

        // 1-page sandwich smoothing: if pages `p-1` and `p+1` both map to the same lesson `ti`,
        // bridge a low-text middle page `p` (e.g. a diagram/solution page) when it is either
        // unassigned (with non-empty text) or a weak single-page detour.
        if assignment.len() >= 3 {
            for p in 1..assignment.len() - 1 {
                if book.pages[p].is_empty() {
                    continue;
                }
                let (Some((left_ti, left_s)), Some((right_ti, right_s))) =
                    (assignment[p - 1], assignment[p + 1])
                else {
                    continue;
                };
                if left_ti != right_ti {
                    continue;
                }
                let Some(pos) = targets.iter().position(|&t| t == left_ti) else {
                    continue;
                };
                let mid_raw_for_ti = page_raw_scores[p].get(pos).copied().unwrap_or(0);
                let should_bridge = match assignment[p] {
                    None => mid_raw_for_ti >= BRIDGE_MIN_RAW_SCORE / 2,
                    Some((mid_ti, mid_s)) => {
                        mid_ti != left_ti
                            && mid_s < left_s.min(right_s)
                            && mid_raw_for_ti + CONTINUITY_BONUS >= mid_s
                    }
                };
                if should_bridge {
                    assignment[p] = Some((left_ti, mid_raw_for_ti.max(MIN_PAGE_SCORE)));
                }
            }
        }

        // Merge consecutive pages assigned to the same lesson into ranges.
        let mut lesson_ranges: Vec<LessonPageRange> = Vec::new();
        let n = assignment.len();
        let mut i = 0usize;
        while i < n {
            let Some((ti, _)) = assignment[i] else {
                i += 1;
                continue;
            };
            let start = i + 1;
            let mut j = i;
            while j + 1 < n && assignment[j + 1].map(|(t, _)| t) == Some(ti) {
                j += 1;
            }
            let end = j + 1;
            let score_sum: u32 = assignment[i..=j]
                .iter()
                .filter_map(|a| a.map(|(_, s)| s))
                .sum();
            let avg_score = (score_sum as f64 / (j - i + 1) as f64).round() as u32;
            if let Some(entry) = lesson_ranges
                .iter_mut()
                .find(|e| e.module_id == lessons[ti].module_id && e.lesson_id == lessons[ti].lesson_id)
            {
                entry.ranges.push(PageRange { start, end, avg_score });
            } else {
                lesson_ranges.push(LessonPageRange {
                    module_id: lessons[ti].module_id.clone(),
                    lesson_id: lessons[ti].lesson_id.clone(),
                    lesson_title: lessons[ti].lesson_title.clone(),
                    ranges: vec![PageRange { start, end, avg_score }],
                });
            }
            i = j + 1;
        }

        let assigned_pages = assignment.iter().filter(|a| a.is_some()).count();
        let coverage_percent = if book.pages.is_empty() {
            0
        } else {
            ((assigned_pages as f64 / book.pages.len() as f64) * 100.0).round() as u32
        };

        if !lesson_ranges.is_empty() {
            out.push(BookMapping {
                course_id: book.candidate.course_id.clone(),
                book_title: book.candidate.lesson_title.clone(),
                book_file: book_file.clone(),
                page_count: book.pages.len(),
                assigned_pages,
                coverage_percent,
                lessons: lesson_ranges,
                origin: "tier1".to_string(),
            });
        }
    }

    let mut page_entries: Vec<BookPageTextEntry> = Vec::new();
    for book in &books {
        let book_file = format!(
            "{}/{}/{}",
            book.candidate.module_id, book.candidate.lesson_id, book.candidate.book_file
        );
        for (i, text) in book.page_texts.iter().enumerate() {
            page_entries.push(BookPageTextEntry {
                course_id: book.candidate.course_id.clone(),
                book_file: book_file.clone(),
                page: i + 1,
                content_hash: crate::social::sha256_hex(text.as_bytes()),
                text: text.clone(),
            });
        }
    }

    (out, page_entries)
}

/// Path of the editable analysis file: `<archive_root>/state/library-analysis.json`.
pub fn library_analysis_path(archive_root: &Path) -> std::path::PathBuf {
    archive_root.join("state").join("library-analysis.json")
}

/// Read the persisted analysis, if it exists and parses.
pub fn load_library_analysis(archive_root: &Path) -> Option<LibraryAnalysis> {
    let raw = std::fs::read_to_string(library_analysis_path(archive_root)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Keep every existing series whose `origin` is "user"; fresh machine series fill the rest.
fn merge_series(
    machine: &[CourseSeries],
    existing: &[CourseSeries],
    producer_rank: u8,
) -> Vec<CourseSeries> {
    // Keep everything the existing file says with a higher precedence than this producer
    // (native = user > tier3 > tier2 > tier1) verbatim. Same-or-lower-precedence records
    // are refreshed, and any machine series whose members are already owned by a protected
    // higher-ranked series (for example, after a course's UDC code changed `site::` ->
    // `site::811.112.2`) is trimmed/skipped so courses never land in duplicate series.
    let mut out: Vec<CourseSeries> = Vec::new();
    let mut protected_keys: HashSet<&str> = HashSet::new();
    let mut protected_courses: HashSet<&str> = HashSet::new();
    for e in existing {
        if origin_rank(&e.origin) > producer_rank {
            protected_keys.insert(e.key.as_str());
            for cid in &e.course_ids {
                protected_courses.insert(cid.as_str());
            }
            out.push(e.clone());
        }
    }
    for m in machine {
        if protected_keys.contains(m.key.as_str()) {
            continue;
        }
        let remaining: Vec<String> = m
            .course_ids
            .iter()
            .filter(|cid| !protected_courses.contains(cid.as_str()))
            .cloned()
            .collect();
        if remaining.len() >= 2 {
            let mut trimmed = m.clone();
            trimmed.course_ids = remaining;
            out.push(trimmed);
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// Distinctive terms per course (highest TF-IDF + headline weight first, up to `limit`).
///
/// Using log-TF * IDF (rather than binary IDF alone) prevents 1-off hapax/typos that all
/// tie at `df == 1` from sorting alphabetically (`"aalborg"`, `"abfliegen"`, …) ahead of
/// real recurring course topics.
fn course_keywords(entries: &[CourseCatalogEntry], limit: usize) -> Vec<Vec<String>> {
    let n = entries.len();
    let mut df: HashMap<&str, usize> = HashMap::new();
    for e in entries {
        let unique: HashSet<&str> = e.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *df.entry(t).or_insert(0) += 1;
        }
    }
    entries
        .iter()
        .map(|e| {
            let require_repeat = e.terms.len() >= 30 && !e.term_weights.is_empty();
            let mut scored: Vec<(f64, &str)> = e
                .terms
                .iter()
                .filter_map(|t| {
                    let tf_w = e.term_weights.get(t.as_str()).copied().unwrap_or(1);
                    if require_repeat && tf_w < 2 {
                        return None;
                    }
                    let freq = df.get(t.as_str()).copied().unwrap_or(n).max(1) as f64;
                    let idf = if n > 1 {
                        ((n as f64 + 0.5) / (freq + 0.5)).ln().max(0.0)
                    } else {
                        1.0
                    };
                    if n > 1 && freq as usize >= n {
                        return None;
                    }
                    let bigram_boost = if t.contains(' ') { 1.35 } else { 1.0 };
                    let weight = (1.0 + (tf_w as f64).ln()) * idf * bigram_boost;
                    (weight > 0.0).then_some((weight, t.as_str()))
                })
                .collect();
            scored.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(b.1))
            });
            scored
                .into_iter()
                .take(limit)
                .map(|(_, t)| t.to_string())
                .collect()
        })
        .collect()
}

/// Distinctive terms per lesson (highest TF-IDF + headline weight first, up to `limit`).
fn lesson_keywords(lessons: &[LessonCatalogEntry], limit: usize) -> Vec<Vec<String>> {
    let n = lessons.len();
    let all_sets: Vec<HashSet<&str>> = lessons
        .iter()
        .map(|l| {
            l.terms
                .iter()
                .chain(l.headline_terms.iter())
                .map(|s| s.as_str())
                .collect()
        })
        .collect();
    let mut df: HashMap<&str, usize> = HashMap::new();
    for unique in &all_sets {
        for &t in unique {
            *df.entry(t).or_insert(0) += 1;
        }
    }
    lessons
        .iter()
        .enumerate()
        .map(|(idx, l)| {
            let mut scored: Vec<(f64, &str)> = all_sets[idx]
                .iter()
                .filter_map(|&t| {
                    let freq = df.get(t).copied().unwrap_or(n).max(1) as f64;
                    if n > 1 && freq as usize >= n {
                        return None;
                    }
                    let idf = if n > 1 { (n as f64 / freq).ln() } else { 1.0 };
                    let tf_w = l.term_weights.get(t).copied().unwrap_or(1);
                    let bigram_boost = if t.contains(' ') { 1.35 } else { 1.0 };
                    let weight = (1.0 + (tf_w as f64).ln()) * idf * bigram_boost;
                    (weight > 0.0).then_some((weight, t))
                })
                .collect();
            scored.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(b.1))
            });
            scored
                .into_iter()
                .take(limit)
                .map(|(_, t)| t.to_string())
                .collect()
        })
        .collect()
}

/// Invert the per-lesson keyword lists into a term → lessons index, ordered by how many
/// lessons mention the term (then alphabetically).
fn build_topic_index(lessons: &[LessonCatalogEntry], keywords: &[Vec<String>]) -> Vec<TopicEntry> {
    let mut map: HashMap<String, Vec<TopicLessonRef>> = HashMap::new();
    for (l, kws) in lessons.iter().zip(keywords) {
        for (i, term) in kws.iter().enumerate() {
            let list = map.entry(term.clone()).or_default();
            if list
                .iter()
                .any(|e| {
                    e.course_id == l.course_id
                        && e.module_id == l.module_id
                        && e.lesson_id == l.lesson_id
                })
            {
                continue;
            }
            list.push(TopicLessonRef {
                course_id: l.course_id.clone(),
                module_id: l.module_id.clone(),
                lesson_id: l.lesson_id.clone(),
                lesson_title: l.lesson_title.clone(),
                rank: i + 1,
            });
        }
    }
    let mut out: Vec<TopicEntry> = map
        .into_iter()
        .map(|(term, ls)| TopicEntry {
            term,
            lessons: ls,
            origin: "tier1".to_string(),
        })
        .collect();
    out.sort_by(|a, b| {
        b.lessons
            .len()
            .cmp(&a.lessons.len())
            .then_with(|| a.term.cmp(&b.term))
    });
    out
}

/// Document frequency of every term across courses and lessons, for Tier 2 to reuse.
fn compute_term_df(entries: &[CourseCatalogEntry], lessons: &[LessonCatalogEntry]) -> TermDf {
    let mut course: BTreeMap<String, usize> = BTreeMap::new();
    for e in entries {
        let unique: HashSet<&str> = e.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *course.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    let mut lesson: BTreeMap<String, usize> = BTreeMap::new();
    for l in lessons {
        let unique: HashSet<&str> = l.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *lesson.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    TermDf {
        origin: "tier1".to_string(),
        course_count: entries.len(),
        lesson_count: lessons.len(),
        course,
        lesson,
    }
}

/// How many lexical neighbours each lesson contributes to the Tier 2 candidate list.
const CANDIDATE_NEIGHBOURS_PER_LESSON: usize = 5;
/// Upper bound for the candidate pair list (5 × 446 lessons ≤ ~2230 directed, so this
/// effectively keeps every lesson's top-5 neighbours rather than dropping whole lessons).
const MAX_CANDIDATE_PAIRS: usize = 5000;

/// Tier 1 lexical shortlist for Tier 2 hybrid fusion: keeps both top cross-course AND top
/// same-course field-weighted neighbours per lesson so intra-course siblings never starve
/// cross-course candidates.
fn compute_candidate_pairs(lessons: &[LessonCatalogEntry]) -> Vec<CandidatePair> {
    let n = lessons.len();
    if n < 2 {
        return Vec::new();
    }

    let sets: Vec<HashSet<&str>> = lessons
        .iter()
        .map(|l| {
            l.terms
                .iter()
                .chain(l.headline_terms.iter())
                .map(|s| s.as_str())
                .collect()
        })
        .collect();
    let heads: Vec<HashSet<&str>> = lessons
        .iter()
        .map(|l| l.headline_terms.iter().map(|s| s.as_str()).collect())
        .collect();

    let mut df: HashMap<String, usize> = HashMap::new();
    for unique in &sets {
        for &t in unique {
            *df.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    let weight_of = |t: &str| -> u32 {
        if n <= 2 {
            return 5;
        }
        let freq = df.get(t).copied().unwrap_or(1);
        if freq >= n {
            0
        } else {
            (((n as f64) / (freq as f64)).ln() * 10.0).round() as u32
        }
    };

    let mut cross_neighbours: Vec<Vec<(u32, usize)>> = vec![Vec::new(); n];
    let mut same_neighbours: Vec<Vec<(u32, usize)>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in (i + 1)..n {
            if sets[i].is_empty() || sets[j].is_empty() {
                continue;
            }
            let mut shared = 0.0f64;
            let mut union = 0.0f64;
            for &t in sets[i].union(&sets[j]) {
                let idf = weight_of(t) as f64;
                if idf <= 0.0 {
                    continue;
                }
                let wa = if sets[i].contains(t) {
                    idf * lesson_term_multiplier(&lessons[i], t, &heads[i])
                } else {
                    0.0
                };
                let wb = if sets[j].contains(t) {
                    idf * lesson_term_multiplier(&lessons[j], t, &heads[j])
                } else {
                    0.0
                };
                shared += wa.min(wb);
                union += wa.max(wb);
            }
            if shared <= 0.0 || union <= 0.0 {
                continue;
            }
            let score = ((shared / union) * 100.0).round() as u32;
            if score == 0 {
                continue;
            }
            if lessons[i].course_id == lessons[j].course_id {
                same_neighbours[i].push((score, j));
                same_neighbours[j].push((score, i));
            } else {
                cross_neighbours[i].push((score, j));
                cross_neighbours[j].push((score, i));
            }
        }
    }

    let mut selected: HashMap<(usize, usize), u32> = HashMap::new();
    let per_bucket = CANDIDATE_NEIGHBOURS_PER_LESSON.div_ceil(2).max(3);
    for i in 0..n {
        cross_neighbours[i].sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        cross_neighbours[i].truncate(per_bucket);
        same_neighbours[i].sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        same_neighbours[i].truncate(per_bucket);
        for &(score, j) in cross_neighbours[i].iter().chain(same_neighbours[i].iter()) {
            let key = if i < j { (i, j) } else { (j, i) };
            let slot = selected.entry(key).or_insert(0);
            if score > *slot {
                *slot = score;
            }
        }
    }

    let mut out: Vec<CandidatePair> = selected
        .into_iter()
        .map(|((i, j), score)| {
            let a = &lessons[i];
            let b = &lessons[j];
            let mut shared: Vec<(u32, &str)> = sets[i]
                .intersection(&sets[j])
                .map(|t| (weight_of(t), *t))
                .collect();
            shared.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.cmp(y.1)));
            CandidatePair {
                course_a_id: a.course_id.clone(),
                course_a_title: a.course_title.clone(),
                module_a_id: a.module_id.clone(),
                lesson_a_id: a.lesson_id.clone(),
                lesson_a_title: a.lesson_title.clone(),
                course_b_id: b.course_id.clone(),
                course_b_title: b.course_title.clone(),
                module_b_id: b.module_id.clone(),
                lesson_b_id: b.lesson_id.clone(),
                lesson_b_title: b.lesson_title.clone(),
                score,
                shared_terms: shared
                    .into_iter()
                    .take(5)
                    .map(|(_, t)| t.to_string())
                    .collect(),
                same_course: a.course_id == b.course_id,
                origin: "tier1".to_string(),
            }
        })
        .collect();

    out.sort_by(|x, y| {
        y.score
            .cmp(&x.score)
            .then_with(|| x.course_a_id.cmp(&y.course_a_id))
            .then_with(|| x.lesson_a_id.cmp(&y.lesson_a_id))
            .then_with(|| x.course_b_id.cmp(&y.course_b_id))
            .then_with(|| x.lesson_b_id.cmp(&y.lesson_b_id))
    });
    out.truncate(MAX_CANDIDATE_PAIRS);
    out
}

/// IDF-weighted Jaccard similarity (0..100) between two term lists.
fn weighted_jaccard(
    a: &[String],
    b: &[String],
    df: &HashMap<String, usize>,
    total: usize,
) -> u32 {
    let a_set: HashSet<&str> = a.iter().map(|s| s.as_str()).collect();
    let b_set: HashSet<&str> = b.iter().map(|s| s.as_str()).collect();
    let weight = |t: &str| -> u32 {
        if total <= 2 {
            return 5;
        }
        let freq = df.get(t).copied().unwrap_or(1);
        if freq >= total {
            0
        } else {
            (((total as f64) / (freq as f64)).ln() * 10.0).round() as u32
        }
    };
    let shared: u32 = a_set.intersection(&b_set).map(|t| weight(t)).sum();
    let union: u32 = a_set.union(&b_set).map(|t| weight(t)).sum();
    if union == 0 {
        0
    } else {
        ((shared as f64 / union as f64) * 100.0).round() as u32
    }
}

/// 3-vote ensemble CEFR level estimator: combines 1) explicit title/lesson badges,
/// 2) cross-course topic/concept similarity to known-level courses, and 3) target-language
/// vocabulary & sentence-length profiling.
///
/// Returns `(inferred_for_untitled, full_signals)` per course. When a course title already
/// carries an explicit CEFR badge, `inferred_for_untitled` stays `None` (since `cefrLevel`
/// is already known) while `full_signals` still records every sub-signal transparently.
fn infer_levels_ensemble(
    entries: &[CourseCatalogEntry],
    lessons: &[LessonCatalogEntry],
    series: &[CourseSeries],
) -> Vec<(Option<(String, u32)>, LevelSignals)> {
    let n = entries.len();
    let mut df: HashMap<String, usize> = HashMap::new();
    for e in entries {
        let unique: HashSet<&str> = e.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *df.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    let names = ["A1", "A2", "B1", "B2", "C1", "C2"];
    let rank_of_name = |name: &str| -> Option<u8> { cefr_rank(name) };
    let idx_by_id: HashMap<&str, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.course_id.as_str(), i))
        .collect();

    // Courses leading a handoff/primer series with a much larger sequel also count as primers.
    let mut series_primer_ids: HashSet<&str> = HashSet::new();
    for ser in series {
        if matches!(ser.ordered_by.as_str(), "handoff" | "primer") && ser.course_ids.len() >= 2 {
            if let (Some(&first_idx), Some(&next_idx)) = (
                idx_by_id.get(ser.course_ids[0].as_str()),
                idx_by_id.get(ser.course_ids[1].as_str()),
            ) {
                let first = &entries[first_idx];
                let next = &entries[next_idx];
                if first.core_lesson_count > 0
                    && first.core_lesson_count <= 15
                    && next.core_lesson_count >= first.core_lesson_count.saturating_mul(2)
                {
                    series_primer_ids.insert(first.course_id.as_str());
                }
            }
        }
    }

    let mut results: Vec<(Option<(String, u32)>, LevelSignals)> = entries
        .iter()
        .map(|e| {
            let explicit_rank = cefr_rank(&e.title);
            let hints = level_hints_for(lessons, &e.course_id);
            let title_level = explicit_rank
                .map(|r| names[r as usize].to_string())
                .or_else(|| hints.first().cloned());

            // Vote 2: Cross-course topic + concept similarity to known-level courses.
            let mut weighted_rank = 0.0f64;
            let mut sim_sum = 0.0f64;
            let mut known_count = 0usize;
            let e_concepts: HashSet<&str> = e.concepts.iter().map(|s| s.as_str()).collect();
            for k in entries {
                if k.course_id == e.course_id {
                    continue;
                }
                if let Some(rank) = cefr_rank(&k.title) {
                    known_count += 1;
                    let term_sim = weighted_jaccard(&e.terms, &k.terms, &df, n) as f64;
                    let shared_concepts = k
                        .concepts
                        .iter()
                        .filter(|c| e_concepts.contains(c.as_str()))
                        .count() as f64;
                    let sim = (term_sim + shared_concepts * 12.0).min(100.0);
                    if sim > 0.0 {
                        weighted_rank += sim * rank as f64;
                        sim_sum += sim;
                    }
                }
            }
            let neighbor = if sim_sum > 0.0 && known_count > 0 {
                let avg = ((weighted_rank / sim_sum).round() as usize).min(names.len() - 1);
                let conf = ((sim_sum / known_count as f64).round() as u32).min(100);
                Some((names[avg].to_string(), conf))
            } else {
                None
            };

            // Vote 3: Target-language vocabulary + sentence-complexity profile.
            let vocab = e
                .vocab_estimate
                .as_ref()
                .map(|v| (v.level.clone(), v.confidence, v.avg_sentence_words));

            let is_primer = explicit_rank.is_none()
                && hints.is_empty()
                && (looks_like_primer_course(e)
                    || series_primer_ids.contains(e.course_id.as_str()));

            let signals = LevelSignals {
                title_level: title_level.clone(),
                neighbor_level: neighbor.as_ref().map(|(l, _)| l.clone()),
                neighbor_score: neighbor.as_ref().map(|(_, s)| *s),
                vocab_level: vocab.as_ref().map(|(l, _, _)| l.clone()),
                vocab_score: vocab.as_ref().map(|(_, s, _)| *s),
                avg_sentence_words: vocab.as_ref().map(|(_, _, w)| *w),
                is_primer,
                tier3_evidence: None,
            };

            if explicit_rank.is_some() {
                return (None, signals);
            }

            // Combine available non-explicit votes (lesson-title hints + neighbor + vocab).
            let mut vote_num = 0.0f64;
            let mut vote_den = 0.0f64;
            let mut conf_parts: Vec<u32> = Vec::new();
            if let Some(hint_lvl) = hints.first() {
                if let Some(r) = rank_of_name(hint_lvl) {
                    vote_num += r as f64 * 1.4;
                    vote_den += 1.4;
                    conf_parts.push(70);
                }
            }
            if let Some((nl, ns)) = &neighbor {
                if let Some(r) = rank_of_name(nl) {
                    let w = (*ns as f64 / 100.0).max(0.25);
                    vote_num += r as f64 * w;
                    vote_den += w;
                    conf_parts.push(*ns);
                }
            }
            if let Some((vl, vs, _)) = &vocab {
                if let Some(r) = rank_of_name(vl) {
                    let w = (*vs as f64 / 100.0).max(0.35) * 1.15;
                    vote_num += r as f64 * w;
                    vote_den += w;
                    conf_parts.push(*vs);
                }
            }

            let raw_conf = if conf_parts.is_empty() {
                0
            } else {
                let sum: u32 = conf_parts.iter().sum();
                (sum / conf_parts.len() as u32).min(100)
            };

            if is_primer {
                // Beginner primers taught in English should not be pulled up to A2 by grammar
                // metalanguage overlapping intermediate courses.
                return (Some(("A1".to_string(), raw_conf.max(75))), signals);
            }

            if vote_den <= 0.0 {
                (None, signals)
            } else {
                let final_idx = ((vote_num / vote_den).round() as usize).min(names.len() - 1);
                (Some((names[final_idx].to_string(), raw_conf)), signals)
            }
        })
        .collect();

    // Monotonic series-predecessor cap: if Course A precedes Course B inside an ordered series,
    // A's inferred level must never exceed B's known or inferred level.
    for ser in series {
        if !matches!(
            ser.ordered_by.as_str(),
            "handoff" | "primer" | "number" | "user" | "native"
        ) || ser.course_ids.len() < 2
        {
            continue;
        }
        for pair in ser.course_ids.windows(2).rev() {
            let (Some(&ai), Some(&bi)) = (
                idx_by_id.get(pair[0].as_str()),
                idx_by_id.get(pair[1].as_str()),
            ) else {
                continue;
            };
            if cefr_rank(&entries[ai].title).is_some() {
                continue;
            }
            let rank_b = cefr_rank(&entries[bi].title).or_else(|| {
                results[bi]
                    .0
                    .as_ref()
                    .and_then(|(lvl, _)| rank_of_name(lvl))
            });
            if let Some(rb) = rank_b {
                let clamp = match &results[ai].0 {
                    Some((la, _)) => rank_of_name(la).is_some_and(|ra| ra > rb),
                    None => false,
                };
                if clamp {
                    let conf = results[ai].0.as_ref().map(|(_, s)| *s).unwrap_or(60);
                    results[ai].0 = Some((names[rb as usize].to_string(), conf));
                }
            }
        }
    }

    results
}

/// Backward-compatible wrapper used by unit tests.
#[cfg(test)]
fn infer_levels(entries: &[CourseCatalogEntry]) -> Vec<Option<(String, u32)>> {
    infer_levels_ensemble(entries, &[], &[])
        .into_iter()
        .map(|(inf, _)| inf)
        .collect()
}

/// Derive deterministic `origin: "tier1"` prerequisite edges from consistent syllabus
/// ordering across courses/series: when concept `A` is introduced strictly before concept `B`
/// across 2+ courses with zero contradictions (or within an ordered CEFR series where later
/// lessons teaching `B` keep referencing `A`'s terms), propose `A -> B` and transitively
/// reduce redundant shortcuts.
fn compute_concept_edges(
    lessons: &[LessonCatalogEntry],
    series: &[CourseSeries],
) -> Vec<ConceptEdge> {
    // Map each course -> ordered list of lessons -> first index (0..1 normalized & raw) of each concept.
    let mut first_pos_in_course: HashMap<(&str, &str), (usize, &str)> = HashMap::new();
    let mut course_lesson_counts: HashMap<&str, usize> = HashMap::new();
    let mut concept_terms: HashMap<&str, HashSet<&str>> = HashMap::new();

    for l in lessons {
        let idx = *course_lesson_counts.get(l.course_id.as_str()).unwrap_or(&0);
        course_lesson_counts.insert(l.course_id.as_str(), idx + 1);
        if l.role == "meta" {
            continue;
        }
        for c in &l.concepts {
            first_pos_in_course
                .entry((l.course_id.as_str(), c.as_str()))
                .or_insert((idx, l.lesson_title.as_str()));
            let slot = concept_terms.entry(c.as_str()).or_default();
            for ht in &l.headline_terms {
                slot.insert(ht.as_str());
            }
        }
    }

    let mut all_concepts: Vec<&str> = concept_terms.keys().copied().collect();
    all_concepts.sort();
    if all_concepts.len() < 2 {
        return Vec::new();
    }

    // Also build a global sequence position across ordered series (e.g. A1 -> A2 -> B1).
    let mut first_pos_in_series: HashMap<(&str, &str), (usize, usize, &str, &str)> = HashMap::new();
    for ser in series {
        if matches!(
            ser.ordered_by.as_str(),
            "cefr" | "number" | "handoff" | "primer" | "user" | "native"
        ) {
            for (c_ord, cid) in ser.course_ids.iter().enumerate() {
                for l in lessons.iter().filter(|l| &l.course_id == cid && l.role != "meta") {
                    for c in &l.concepts {
                        if let Some(&(pos, _)) = first_pos_in_course.get(&(cid.as_str(), c.as_str()))
                        {
                            first_pos_in_series
                                .entry((ser.key.as_str(), c.as_str()))
                                .or_insert((c_ord, pos, cid.as_str(), l.lesson_title.as_str()));
                        }
                    }
                }
            }
        }
    }

    let course_ids: Vec<&str> = course_lesson_counts.keys().copied().collect();
    // Raw directed edges `(i -> j)` with `(supporting_courses, evidence)`.
    let mut raw_edges: HashMap<(usize, usize), (Vec<String>, String)> = HashMap::new();

    for (i, &ca) in all_concepts.iter().enumerate() {
        let ns_a = ca.rsplit_once(':').map(|(p, _)| p).unwrap_or("");
        for (j, &cb) in all_concepts.iter().enumerate() {
            if i == j {
                continue;
            }
            let ns_b = cb.rsplit_once(':').map(|(p, _)| p).unwrap_or("");
            if ns_a != ns_b {
                continue; // only link concepts within the same domain namespace (e.g. `de:grammar`)
            }

            let mut a_before_b: Vec<(&str, &str, &str)> = Vec::new();
            let mut b_before_a = 0usize;

            for &cid in &course_ids {
                if let (Some(&(pa, ta)), Some(&(pb, tb))) = (
                    first_pos_in_course.get(&(cid, ca)),
                    first_pos_in_course.get(&(cid, cb)),
                ) {
                    if pa < pb {
                        a_before_b.push((cid, ta, tb));
                    } else if pb < pa {
                        b_before_a += 1;
                    }
                }
            }

            // Cross-course within an ordered series (e.g. taught in A1 before B1).
            let mut series_support: Option<(&str, &str, &str, &str)> = None;
            for ser in series {
                if let (Some(&(ca_ord, ca_pos, ca_cid, ta)), Some(&(cb_ord, cb_pos, cb_cid, tb))) = (
                    first_pos_in_series.get(&(ser.key.as_str(), ca)),
                    first_pos_in_series.get(&(ser.key.as_str(), cb)),
                ) {
                    if (ca_ord, ca_pos) < (cb_ord, cb_pos) && ca_cid != cb_cid {
                        series_support = Some((ca_cid, ta, cb_cid, tb));
                    } else if (cb_ord, cb_pos) < (ca_ord, ca_pos) {
                        b_before_a += 1;
                    }
                }
            }

            if b_before_a > 0 {
                continue;
            }

            if a_before_b.len() >= 2 {
                let mut courses: Vec<String> =
                    a_before_b.iter().map(|(c, _, _)| (*c).to_string()).collect();
                courses.sort();
                courses.dedup();
                let (c0, ta, tb) = a_before_b[0];
                let evidence = format!(
                    "Taught before `{cb}` across {} courses (e.g. `{c0}`: \"{ta}\" → \"{tb}\")",
                    courses.len()
                );
                raw_edges.insert((i, j), (courses, evidence));
            } else if a_before_b.len() == 1 {
                if let Some((sc_a, _, sc_b, tb)) = series_support {
                    let (c0, ta, _) = a_before_b[0];
                    let mut courses = vec![c0.to_string(), sc_a.to_string(), sc_b.to_string()];
                    courses.sort();
                    courses.dedup();
                    if courses.len() >= 2 {
                        let evidence = format!(
                            "Taught earlier in `{c0}` (\"{ta}\") and across ordered series `{sc_a}` → `{sc_b}` (\"{tb}\")"
                        );
                        raw_edges.insert((i, j), (courses, evidence));
                    }
                }
            }
        }
    }

    // Transitive reduction: drop `i -> k` whenever `i -> m` and a path `m ->* k` already exist,
    // keeping clean step-by-step chains instead of N² clique arrows.
    let n = all_concepts.len();
    let mut reach = vec![vec![false; n]; n];
    for &(u, v) in raw_edges.keys() {
        reach[u][v] = true;
    }
    for mid in 0..n {
        for u in 0..n {
            if reach[u][mid] {
                for v in 0..n {
                    if reach[mid][v] {
                        reach[u][v] = true;
                    }
                }
            }
        }
    }

    let mut edges: Vec<ConceptEdge> = raw_edges
        .into_iter()
        .filter(|&((u, v), _)| {
            !(0..n).any(|mid| mid != u && mid != v && reach[u][mid] && reach[mid][v])
        })
        .map(|((u, v), (supporting_courses, evidence))| ConceptEdge {
            from: all_concepts[u].to_string(),
            to: all_concepts[v].to_string(),
            kind: "prerequisite".to_string(),
            supporting_courses,
            evidence,
            origin: "tier1".to_string(),
        })
        .collect();
    edges.sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
    edges
}

/// Path of human-rejected concept edges (`<archive_root>/state/rejected-concept-edges.json`).
pub fn rejected_concept_edges_path(archive_root: &Path) -> std::path::PathBuf {
    archive_root.join("state").join("rejected-concept-edges.json")
}

/// Load rejected `(from, to)` concept edges (normalized lowercase pairs).
pub fn load_rejected_concept_edges(archive_root: &Path) -> std::collections::BTreeSet<(String, String)> {
    let Ok(raw) = std::fs::read_to_string(rejected_concept_edges_path(archive_root)) else {
        return std::collections::BTreeSet::new();
    };
    let pairs: Vec<(String, String)> = serde_json::from_str(&raw).unwrap_or_default();
    pairs
        .into_iter()
        .map(|(f, t)| (normalize_tag(&f), normalize_tag(&t)))
        .collect()
}

fn save_rejected_concept_edges(
    archive_root: &Path,
    rejected: &std::collections::BTreeSet<(String, String)>,
) -> Result<(), String> {
    let list: Vec<(&str, &str)> = rejected
        .iter()
        .map(|(f, t)| (f.as_str(), t.as_str()))
        .collect();
    let json = serde_json::to_string_pretty(&list)
        .map_err(|e| format!("Failed to serialize rejected concept edges: {}", e))?;
    write_atomic(&rejected_concept_edges_path(archive_root), &json)
}

/// Merge concept edges respecting `origin_rank` (`native = user > tier3 > tier2 > tier1`).
#[cfg_attr(not(test), allow(dead_code))]
fn merge_concept_edges(
    machine: &[ConceptEdge],
    existing: &[ConceptEdge],
    producer_rank: u8,
) -> Vec<ConceptEdge> {
    let empty = std::collections::BTreeSet::new();
    merge_concept_edges_with_rejections(machine, existing, producer_rank, &empty)
}

/// Merge concept edges respecting `origin_rank` AND filtering out human-rejected machine edges.
fn merge_concept_edges_with_rejections(
    machine: &[ConceptEdge],
    existing: &[ConceptEdge],
    producer_rank: u8,
    rejected: &std::collections::BTreeSet<(String, String)>,
) -> Vec<ConceptEdge> {
    let user_rank = origin_rank("user");
    let mut out: Vec<ConceptEdge> = Vec::new();
    let mut protected: HashSet<(String, String)> = HashSet::new();
    for e in existing {
        let key = (normalize_tag(&e.from), normalize_tag(&e.to));
        let rank = origin_rank(&e.origin);
        if rank > producer_rank {
            if rank < user_rank && rejected.contains(&key) {
                continue;
            }
            protected.insert(key);
            out.push(e.clone());
        }
    }
    for m in machine {
        let key = (normalize_tag(&m.from), normalize_tag(&m.to));
        let rank = origin_rank(&m.origin);
        if rank < user_rank && rejected.contains(&key) {
            continue;
        }
        if !protected.contains(&key) {
            protected.insert(key);
            out.push(m.clone());
        }
    }
    out.sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
    out
}

/// Order courses in curriculum sequence (subject -> level -> primer first -> series order -> title)
/// so primers appear before full beginner courses instead of alphabetically at the end.
fn sort_course_analysis_entries(courses: &mut [CourseAnalysisEntry]) {
    let mut series_anchor_title: HashMap<String, String> = HashMap::new();
    for c in courses.iter() {
        if c.is_primer {
            continue;
        }
        if let Some(sk) = &c.series_key {
            let entry = series_anchor_title
                .entry(sk.clone())
                .or_insert_with(|| c.title.to_lowercase());
            if c.series_position == Some(1) {
                *entry = c.title.to_lowercase();
            }
        }
    }
    courses.sort_by(|a, b| {
        let udc_a = a
            .udc_assignment
            .as_ref()
            .map(|u| u.code.as_str())
            .unwrap_or("");
        let udc_b = b
            .udc_assignment
            .as_ref()
            .map(|u| u.code.as_str())
            .unwrap_or("");
        let lvl_a = a
            .cefr_level
            .as_deref()
            .or(a.inferred_level.as_deref())
            .and_then(curriculum_level_rank)
            .unwrap_or(99);
        let lvl_b = b
            .cefr_level
            .as_deref()
            .or(b.inferred_level.as_deref())
            .and_then(curriculum_level_rank)
            .unwrap_or(99);
        let anchor_a = a
            .series_key
            .as_ref()
            .and_then(|sk| series_anchor_title.get(sk))
            .map(|s| s.as_str())
            .unwrap_or("");
        let anchor_b = b
            .series_key
            .as_ref()
            .and_then(|sk| series_anchor_title.get(sk))
            .map(|s| s.as_str())
            .unwrap_or("");
        udc_a
            .cmp(udc_b)
            .then_with(|| lvl_a.cmp(&lvl_b))
            .then_with(|| (!a.is_primer).cmp(&(!b.is_primer)))
            .then_with(|| {
                let ta = if anchor_a.is_empty() {
                    a.title.to_lowercase()
                } else {
                    anchor_a.to_string()
                };
                let tb = if anchor_b.is_empty() {
                    b.title.to_lowercase()
                } else {
                    anchor_b.to_string()
                };
                ta.cmp(&tb)
            })
            .then_with(|| {
                a.series_position
                    .unwrap_or(usize::MAX)
                    .cmp(&b.series_position.unwrap_or(usize::MAX))
            })
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
}

/// Merge concept territory labels strictly honoring `origin_rank`
/// (`native = user > tier3 > tier2 > tier1`).
pub fn merge_lesson_concept_labels(
    fresh: &[LessonConceptLabel],
    existing: &[LessonConceptLabel],
    producer_rank: u8,
) -> Vec<LessonConceptLabel> {
    let mut out: Vec<LessonConceptLabel> = Vec::new();
    let mut protected: HashSet<(&str, &str, &str)> = HashSet::new();
    for e in existing {
        if origin_rank(&e.origin) > producer_rank {
            protected.insert((e.course_id.as_str(), e.module_id.as_str(), e.lesson_id.as_str()));
            out.push(e.clone());
        }
    }
    let mut added_fresh: HashSet<(&str, &str, &str)> = HashSet::new();
    for m in fresh {
        let key = (m.course_id.as_str(), m.module_id.as_str(), m.lesson_id.as_str());
        if !protected.contains(&key) && added_fresh.insert(key) {
            out.push(m.clone());
        }
    }
    // Keep existing records at or below `producer_rank` when `fresh` does not replace them.
    for e in existing {
        let key = (e.course_id.as_str(), e.module_id.as_str(), e.lesson_id.as_str());
        if origin_rank(&e.origin) <= producer_rank
            && !protected.contains(&key)
            && added_fresh.insert(key)
        {
            out.push(e.clone());
        }
    }
    out.sort_by(|a, b| {
        a.course_id
            .cmp(&b.course_id)
            .then_with(|| a.module_id.cmp(&b.module_id))
            .then_with(|| a.lesson_id.cmp(&b.lesson_id))
    });
    out
}

/// Persist a learner-authored (`origin: "user"`) concept territory label for a lesson.
/// Returns `Ok(true)` without modifying disk when the existing label has `origin: "native"`
/// and `force_override_native` is `false` (so the UI warns first per `docs/ANALYSIS_TIERS.md`).
pub fn set_user_lesson_concept_label(
    archive_root: &Path,
    mut label: LessonConceptLabel,
    force_override_native: bool,
) -> Result<bool, String> {
    let mut analysis = match load_library_analysis(archive_root) {
        Some(a) => a,
        None => refresh_library_analysis(archive_root)?,
    };
    let clean_title = label.family_title.trim().to_string();
    if clean_title.is_empty() {
        return Err("Territory title cannot be empty.".to_string());
    }
    if label.family_key.trim().is_empty() {
        label.family_key = crate::decks::slugify(&clean_title);
    }
    label.family_title = clean_title;
    label.origin = "user".to_string();

    if let Some(existing) = analysis.lesson_concept_labels.iter().find(|e| {
        e.course_id == label.course_id
            && e.module_id == label.module_id
            && e.lesson_id == label.lesson_id
    }) {
        if user_edit_needs_warning(&existing.origin) && !force_override_native {
            return Ok(true);
        }
    }

    analysis.lesson_concept_labels = merge_lesson_concept_labels(
        &[label],
        &analysis.lesson_concept_labels,
        origin_rank("user"),
    );
    analysis.generated_at = crate::events::now_iso();
    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    write_atomic(&library_analysis_path(archive_root), &json)?;
    write_atomic(&library_map_path(archive_root), &render_library_map(&analysis))?;
    Ok(false)
}

/// Merge situational place mappings strictly honoring `origin_rank` (`native = user > tier3 > tier2 > tier1`).
fn merge_lesson_situations(
    machine: &[LessonSituationEntry],
    existing: &[LessonSituationEntry],
    producer_rank: u8,
) -> Vec<LessonSituationEntry> {
    let mut out: Vec<LessonSituationEntry> = Vec::new();
    let mut protected: HashSet<(&str, &str, &str)> = HashSet::new();
    for e in existing {
        if origin_rank(&e.origin) > producer_rank {
            protected.insert((e.course_id.as_str(), e.module_id.as_str(), e.lesson_id.as_str()));
            out.push(e.clone());
        }
    }
    for m in machine {
        if !protected.contains(&(m.course_id.as_str(), m.module_id.as_str(), m.lesson_id.as_str())) {
            out.push(m.clone());
        }
    }
    out.sort_by(|a, b| {
        a.course_id
            .cmp(&b.course_id)
            .then_with(|| a.module_id.cmp(&b.module_id))
            .then_with(|| a.lesson_id.cmp(&b.lesson_id))
    });
    out
}

/// CEFR tokens found in a course's lesson titles (content-level level hints).
fn level_hints_for(lessons: &[LessonCatalogEntry], course_id: &str) -> Vec<String> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for l in lessons.iter().filter(|l| l.course_id == course_id) {
        for raw in l.lesson_title.split(|c: char| !c.is_alphanumeric()) {
            let label = match raw.to_ascii_lowercase().as_str() {
                "a1" => "A1",
                "a2" => "A2",
                "b1" => "B1",
                "b2" => "B2",
                "c1" => "C1",
                "c2" => "C2",
                _ => continue,
            };
            *counts.entry(label.to_string()).or_insert(0) += 1;
        }
    }
    let mut v: Vec<(usize, String)> = counts.into_iter().map(|(k, c)| (c, k)).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    v.into_iter().map(|(_, k)| k).collect()
}

/// Flatten the book→lesson page map into a per-lesson index.
fn build_lesson_book_pages(mappings: &[BookMapping]) -> Vec<LessonBookPages> {
    let mut out = Vec::new();
    for b in mappings {
        for l in &b.lessons {
            out.push(LessonBookPages {
                course_id: b.course_id.clone(),
                module_id: l.module_id.clone(),
                lesson_id: l.lesson_id.clone(),
                book_file: b.book_file.clone(),
                pages: l.ranges.clone(),
                origin: "tier1".to_string(),
            });
        }
    }
    out
}

/// Resolve the UDC assignment: user override > course.json classification > tier1 guess.
fn resolve_udc_assignment(
    e: &CourseCatalogEntry,
    overrides: &HashMap<String, crate::classification::UdcClassification>,
) -> Option<UdcAssignment> {
    if let Some(ov) = overrides.get(&e.course_id) {
        Some(UdcAssignment {
            code: ov.code.clone(),
            label: ov.label.clone(),
            origin: "user".to_string(),
        })
    } else if !e.udc_code.is_empty() {
        let origin = if is_native_source_platform(&e.source_platform) {
            "native"
        } else {
            "course.json"
        };
        Some(UdcAssignment {
            code: e.udc_code.clone(),
            label: e.udc_label.clone(),
            origin: origin.to_string(),
        })
    } else {
        crate::classification::suggest_udc_for_course(&e.title, &e.subject).map(|c| UdcAssignment {
            code: c.code,
            label: c.label,
            origin: "tier1".to_string(),
        })
    }
}

/// Recompute the deterministic analysis for `archive_root` and persist it to
/// `<archive_root>/state/library-analysis.json`.
///
/// **User precedence:** if the existing file has a series with `origin: "user"`, that
/// record is kept exactly as written (order, label, members) and the fresh machine
/// result for the same key is discarded. Everything else is refreshed.
pub fn refresh_library_analysis(archive_root: &Path) -> Result<LibraryAnalysis, String> {
    let (entries, lessons, book_sources) = build_catalogs(archive_root)?;

    let machine_series = detect_series(&entries);
    // If a `library-analysis.json` already exists but cannot be parsed, refuse to overwrite
    // it: it may contain hand-edited `user`/`native` series that a machine rewrite would
    // silently erase. A missing file is a normal first run.
    let existing_analysis = if library_analysis_path(archive_root).exists() {
        match load_library_analysis(archive_root) {
            Some(a) => Some(a),
            None => {
                return Err(format!(
                    "Refusing to overwrite unreadable {} — fix or remove it manually to protect user-owned series.",
                    library_analysis_path(archive_root).display()
                ));
            }
        }
    } else {
        None
    };
    let existing_courses: Vec<CourseAnalysisEntry> = existing_analysis
        .as_ref()
        .map(|a| a.courses.clone())
        .unwrap_or_default();
    let existing_courses_by_id: HashMap<&str, &CourseAnalysisEntry> = existing_courses
        .iter()
        .map(|c| (c.course_id.as_str(), c))
        .collect();
    let existing_edges = existing_analysis
        .as_ref()
        .map(|a| a.concept_edges.clone())
        .unwrap_or_default();
    let existing_situations = existing_analysis
        .as_ref()
        .map(|a| a.lesson_situations.clone())
        .unwrap_or_default();
    let existing_concept_labels = existing_analysis
        .as_ref()
        .map(|a| a.lesson_concept_labels.clone())
        .unwrap_or_default();
    let existing_lesson_overlaps = existing_analysis
        .as_ref()
        .map(|a| a.lesson_overlaps.clone())
        .unwrap_or_default();
    let rejected_edges = load_rejected_concept_edges(archive_root);
    let suppressed_overlaps = load_suppressed_overlaps(archive_root);
    let series = match existing_analysis {
        Some(existing) => merge_series(&machine_series, &existing.series, origin_rank("tier1")),
        None => machine_series,
    };

    let keywords = course_keywords(&entries, 12);
    let mut series_key_for: HashMap<&str, String> = HashMap::new();
    let mut series_pos_for: HashMap<&str, usize> = HashMap::new();
    let mut series_size_for: HashMap<&str, usize> = HashMap::new();
    for s in &series {
        for (i, id) in s.course_ids.iter().enumerate() {
            series_key_for.insert(id.as_str(), s.key.clone());
            series_pos_for.insert(id.as_str(), i + 1);
            series_size_for.insert(id.as_str(), s.course_ids.len());
        }
    }

    let level_ensemble = infer_levels_ensemble(&entries, &lessons, &series);
    let mut first_lesson: HashMap<&str, &LessonCatalogEntry> = HashMap::new();
    let mut last_lesson: HashMap<&str, &LessonCatalogEntry> = HashMap::new();
    for l in &lessons {
        first_lesson.entry(l.course_id.as_str()).or_insert(l);
        last_lesson.insert(l.course_id.as_str(), l);
    }
    let overrides = load_classification_overrides(archive_root);

    let mut courses: Vec<CourseAnalysisEntry> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let explicit_cefr = cefr_rank(&e.title)
                .map(|r| ["A1", "A2", "B1", "B2", "C1", "C2"][r as usize].to_string());
            let mut inferred_level = level_ensemble[i].0.as_ref().map(|(l, _)| l.clone());
            let mut inferred_level_score = level_ensemble[i].0.as_ref().map(|(_, s)| *s);
            let mut signals = level_ensemble[i].1.clone();
            let mut is_primer = signals.is_primer;
            let mut origin = "tier1".to_string();

            if explicit_cefr.is_none() {
                if let Some(prev) = existing_courses_by_id.get(e.course_id.as_str()) {
                    if origin_rank(&prev.origin) > origin_rank("tier1") {
                        inferred_level = prev.inferred_level.clone();
                        inferred_level_score = prev.inferred_level_score;
                        is_primer = prev.is_primer;
                        signals.is_primer = prev.is_primer;
                        signals.tier3_evidence = prev
                            .level_signals
                            .as_ref()
                            .and_then(|s| s.tier3_evidence.clone());
                        origin = prev.origin.clone();
                    }
                }
            }

            CourseAnalysisEntry {
                course_id: e.course_id.clone(),
                title: e.title.clone(),
                source_host: e.source_host.clone(),
                cefr_level: explicit_cefr,
                series_key: series_key_for.get(e.course_id.as_str()).cloned(),
                series_position: series_pos_for.get(e.course_id.as_str()).copied(),
                series_size: series_size_for.get(e.course_id.as_str()).copied(),
                keywords: keywords[i].clone(),
                udc_assignment: resolve_udc_assignment(e, &overrides),
                level_hints: level_hints_for(&lessons, &e.course_id),
                inferred_level,
                inferred_level_score,
                level_signals: Some(signals),
                is_primer,
                start_lesson: first_lesson.get(e.course_id.as_str()).map(|l| LessonRef {
                    module_id: l.module_id.clone(),
                    lesson_id: l.lesson_id.clone(),
                    title: l.lesson_title.clone(),
                }),
                end_lesson: last_lesson.get(e.course_id.as_str()).map(|l| LessonRef {
                    module_id: l.module_id.clone(),
                    lesson_id: l.lesson_id.clone(),
                    title: l.lesson_title.clone(),
                }),
                origin,
            }
        })
        .collect();

    sort_course_analysis_entries(&mut courses);

    let lkw = lesson_keywords(&lessons, 8);
    let topic_index = build_topic_index(&lessons, &lkw);
    let lesson_keyword_entries: Vec<LessonKeywordEntry> = lessons
        .iter()
        .zip(lkw)
        .map(|(l, kw)| LessonKeywordEntry {
            course_id: l.course_id.clone(),
            module_id: l.module_id.clone(),
            lesson_id: l.lesson_id.clone(),
            keywords: kw,
            origin: "tier1".to_string(),
        })
        .collect();

    let term_df = compute_term_df(&entries, &lessons);
    let candidate_pairs = compute_candidate_pairs(&lessons);
    let machine_edges = compute_concept_edges(&lessons, &series);
    let concept_edges = merge_concept_edges_with_rejections(
        &machine_edges,
        &existing_edges,
        origin_rank("tier1"),
        &rejected_edges,
    );

    // Many-to-many situational place mappings (`origin: "tier1"`, preserving higher-tier records).
    // Read directly from in-memory `lessons` (`headline_text` + `text`) so cold refreshes see
    // full lesson transcripts/notes immediately instead of waiting for a second pass.
    let sit_catalog = crate::situations::SituationCatalog::load(archive_root);
    let sit_matcher = crate::situations::SituationMatcher::new(&sit_catalog);
    let course_meta_for_sit: HashMap<&str, (&str, Option<&str>)> = courses
        .iter()
        .map(|c| {
            let udc = c.udc_assignment.as_ref().map(|u| u.code.as_str()).unwrap_or("");
            let lvl = c.cefr_level.as_deref().or(c.inferred_level.as_deref());
            (c.course_id.as_str(), (udc, lvl))
        })
        .collect();
    let machine_situations: Vec<LessonSituationEntry> = lessons
        .iter()
        .filter(|l| !is_non_pedagogical_wrapper(&l.module_title, &l.lesson_title))
        .filter_map(|l| {
            let (udc, lvl) = course_meta_for_sit
                .get(l.course_id.as_str())
                .copied()
                .unwrap_or(("", None));
            let body = if !l.text.trim().is_empty() || !l.headline_text.trim().is_empty() {
                format!("{}\n{}", l.headline_text, l.text)
            } else {
                format!("{} {}", l.module_title, l.lesson_title)
            };
            let places = crate::situations::infer_place_affinities_with_matcher(&body, udc, &sit_matcher, 5);
            if places.is_empty() {
                None
            } else {
                Some(LessonSituationEntry {
                    course_id: l.course_id.clone(),
                    module_id: l.module_id.clone(),
                    lesson_id: l.lesson_id.clone(),
                    level: lvl.map(str::to_string),
                    places,
                    origin: "tier1".to_string(),
                })
            }
        })
        .collect();
    let lesson_situations =
        merge_lesson_situations(&machine_situations, &existing_situations, origin_rank("tier1"));

    let live_lessons: HashSet<(&str, &str, &str)> = lessons
        .iter()
        .map(|l| (l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()))
        .collect();
    let native_course_ids: HashSet<&str> = entries
        .iter()
        .filter(|e| is_native_source_platform(&e.source_platform))
        .map(|e| e.course_id.as_str())
        .collect();
    let native_concept_labels: Vec<LessonConceptLabel> = lessons
        .iter()
        .filter(|l| native_course_ids.contains(l.course_id.as_str()))
        .filter_map(|l| {
            let first_tag = l.concepts.iter().find(|c| !c.trim().is_empty())?;
            let (fk, ft, ic, _, _) = crate::expedition::map_pack_concept_to_family(first_tag)?;
            Some(LessonConceptLabel {
                course_id: l.course_id.clone(),
                module_id: l.module_id.clone(),
                lesson_id: l.lesson_id.clone(),
                family_key: fk.to_string(),
                family_title: ft.to_string(),
                icon: ic.to_string(),
                evidence: format!("native course concept: {first_tag}"),
                origin: "native".to_string(),
            })
        })
        .collect();
    let live_existing_concept_labels: Vec<LessonConceptLabel> = existing_concept_labels
        .into_iter()
        .filter(|cl| {
            live_lessons.contains(&(
                cl.course_id.as_str(),
                cl.module_id.as_str(),
                cl.lesson_id.as_str(),
            ))
        })
        .collect();
    let lesson_concept_labels = merge_lesson_concept_labels(
        &native_concept_labels,
        &live_existing_concept_labels,
        origin_rank("tier1"),
    );
    let live_existing_overlaps: Vec<LessonOverlap> = existing_lesson_overlaps
        .into_iter()
        .filter(|o| {
            live_lessons.contains(&(
                o.course_a_id.as_str(),
                o.module_a_id.as_str(),
                o.lesson_a_id.as_str(),
            )) && live_lessons.contains(&(
                o.course_b_id.as_str(),
                o.module_b_id.as_str(),
                o.lesson_b_id.as_str(),
            ))
        })
        .collect();
    let machine_lesson_overlaps = compute_lesson_overlaps(&lessons);
    let lesson_overlaps = merge_lesson_overlaps_with_suppressions(
        &machine_lesson_overlaps,
        &live_existing_overlaps,
        origin_rank("tier1"),
        &suppressed_overlaps,
    );

    let (book_mappings, book_page_texts) =
        compute_book_mappings_from_sources(&lessons, &book_sources);
    let lesson_book_pages = build_lesson_book_pages(&book_mappings);

    let analysis = LibraryAnalysis {
        schema_version: LIBRARY_ANALYSIS_SCHEMA_VERSION,
        generated_at: crate::events::now_iso(),
        series,
        courses,
        course_overlaps: compute_overlaps(&entries),
        lesson_overlaps,
        book_mappings,
        lesson_keywords: lesson_keyword_entries,
        lesson_book_pages,
        topic_index,
        term_df,
        candidate_pairs,
        concept_edges,
        lesson_situations,
        lesson_concept_labels,
    };

    let path = library_analysis_path(archive_root);
    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    write_atomic(&path, &json)?;

    let text_cache = TextCache {
        schema_version: TEXT_CACHE_SCHEMA_VERSION,
        generated_at: analysis.generated_at.clone(),
        origin: "tier1".to_string(),
        lessons: lessons
            .iter()
            .map(|l| LessonTextEntry {
                course_id: l.course_id.clone(),
                module_id: l.module_id.clone(),
                lesson_id: l.lesson_id.clone(),
                concepts: l.concepts.clone(),
                source_fingerprint: l.source_fingerprint.clone(),
                content_hash: l.content_hash.clone(),
                text: l.text.clone(),
                terms: {
                    // Sort so the cache file is byte-stable across runs.
                    let mut t = l.terms.clone();
                    t.sort();
                    t
                },
                headline_terms: l.headline_terms.clone(),
                term_weights: l.term_weights.clone(),
                headline_text: l.headline_text.clone(),
                clips: l.clips.clone(),
            })
            .collect(),
        book_pages: book_page_texts,
    };
    let cache_path = text_cache_path(archive_root);
    let cache_json = serde_json::to_string(&text_cache)
        .map_err(|e| format!("Failed to serialize text cache: {}", e))?;
    write_atomic(&cache_path, &cache_json)?;

    let map_path = library_map_path(archive_root);
    let map = render_library_map(&analysis);
    write_atomic(&map_path, &map)?;

    Ok(analysis)
}

// ---------------------------------------------------------------------------
// Tier 2 Embeddings Cache, Hybrid Overlap Fusion & Teacher-First Clip Search
// ---------------------------------------------------------------------------

pub const EMBEDDINGS_CACHE_SCHEMA_VERSION: u32 = 1;

/// Content-addressed quantized (`i8`) embeddings cache persisted in
/// `<archive_root>/state/embeddings-cache.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingsCache {
    pub schema_version: u32,
    pub model_id: String,
    pub dim: usize,
    /// `content_hash -> quantized unit vector (i8)`
    #[serde(default)]
    pub vectors: BTreeMap<String, Vec<i8>>,
}

/// Canonical path of the shared embeddings cache.
pub fn embeddings_cache_path(archive_root: &Path) -> std::path::PathBuf {
    archive_root.join("state").join("embeddings-cache.json")
}

/// Read `<archive_root>/state/embeddings-cache.json`, if present and valid.
pub fn load_embeddings_cache(archive_root: &Path) -> Option<EmbeddingsCache> {
    let raw = std::fs::read_to_string(embeddings_cache_path(archive_root)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Summary returned after running a Tier 2 embedding pass over the library.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier2PassReport {
    pub model_id: String,
    pub newly_embedded: usize,
    pub total_cached_vectors: usize,
    pub upgraded_lesson_overlaps: usize,
    #[serde(default)]
    pub upgraded_concept_labels: usize,
}

fn cosine_q8_q8(a: &[i8], b: &[i8]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&qa, &qb) in a.iter().zip(b.iter()) {
        let fa = qa as f32 / 127.0;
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

type LessonPairKey = ((String, String, String), (String, String, String));

fn lesson_pair_key(o: &LessonOverlap) -> LessonPairKey {
    let a = (o.course_a_id.clone(), o.module_a_id.clone(), o.lesson_a_id.clone());
    let b = (o.course_b_id.clone(), o.module_b_id.clone(), o.lesson_b_id.clone());
    if a <= b { (a, b) } else { (b, a) }
}

/// Persisted suppression entry written when Tier 3 (or a human) marks a candidate lesson pair
/// as `"unrelated"`, preventing lower-rank Tier 1/2 refreshes from resurrecting the noise.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SuppressedLessonOverlap {
    pub course_a_id: String,
    pub module_a_id: String,
    pub lesson_a_id: String,
    pub course_b_id: String,
    pub module_b_id: String,
    pub lesson_b_id: String,
    #[serde(default = "default_series_origin")]
    pub origin: String,
    #[serde(default)]
    pub evidence: String,
}

impl SuppressedLessonOverlap {
    fn pair_key(&self) -> LessonPairKey {
        let a = (self.course_a_id.clone(), self.module_a_id.clone(), self.lesson_a_id.clone());
        let b = (self.course_b_id.clone(), self.module_b_id.clone(), self.lesson_b_id.clone());
        if a <= b { (a, b) } else { (b, a) }
    }
}

/// Path of suppressed lesson overlaps (`<archive_root>/state/tier3-suppressed-overlaps.json`).
pub fn suppressed_overlaps_path(archive_root: &Path) -> std::path::PathBuf {
    archive_root.join("state").join("tier3-suppressed-overlaps.json")
}

/// Load persisted suppressed lesson overlaps.
pub fn load_suppressed_overlaps(archive_root: &Path) -> Vec<SuppressedLessonOverlap> {
    let Ok(raw) = std::fs::read_to_string(suppressed_overlaps_path(archive_root)) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_suppressed_overlaps(
    archive_root: &Path,
    suppressed: &[SuppressedLessonOverlap],
) -> Result<(), String> {
    let json = serde_json::to_string_pretty(suppressed)
        .map_err(|e| format!("Failed to serialize suppressed overlaps: {}", e))?;
    write_atomic(&suppressed_overlaps_path(archive_root), &json)
}

/// Merge fresh `LessonOverlap` entries into `existing`, strictly preserving any record whose
/// `origin_rank` exceeds `producer_rank` (`native = user > tier3 > tier2 > tier1`).
#[allow(dead_code)]
fn merge_lesson_overlaps(
    fresh: &[LessonOverlap],
    existing: &[LessonOverlap],
    producer_rank: u8,
) -> Vec<LessonOverlap> {
    merge_lesson_overlaps_with_suppressions(fresh, existing, producer_rank, &[])
}

/// Like `merge_lesson_overlaps`, also filtering out pairs suppressed by a higher-rank producer
/// (e.g. Tier 3 marking a lexical/embedding match `"unrelated"`).
fn merge_lesson_overlaps_with_suppressions(
    fresh: &[LessonOverlap],
    existing: &[LessonOverlap],
    producer_rank: u8,
    suppressed: &[SuppressedLessonOverlap],
) -> Vec<LessonOverlap> {
    let mut blocked_pairs: HashSet<LessonPairKey> = HashSet::new();
    for s in suppressed {
        if origin_rank(&s.origin) > producer_rank {
            blocked_pairs.insert(s.pair_key());
        }
    }

    let mut out = Vec::new();
    let mut protected_pairs = HashSet::new();
    for e in existing {
        let key = lesson_pair_key(e);
        if origin_rank(&e.origin) > producer_rank {
            protected_pairs.insert(key);
            out.push(e.clone());
        }
    }
    for m in fresh {
        let key = lesson_pair_key(m);
        if !protected_pairs.contains(&key) && !blocked_pairs.contains(&key) {
            out.push(m.clone());
        }
    }
    out.sort_by(|x, y| {
        y.score
            .cmp(&x.score)
            .then_with(|| x.course_a_id.cmp(&y.course_a_id))
            .then_with(|| x.lesson_a_id.cmp(&y.lesson_a_id))
            .then_with(|| x.course_b_id.cmp(&y.course_b_id))
            .then_with(|| x.lesson_b_id.cmp(&y.lesson_b_id))
    });
    out.truncate(MAX_LESSON_OVERLAPS);
    out
}

/// Run an incremental Tier 2 multilingual embedding pass over `TextCache`, caching quantized
/// unit vectors by `content_hash` and fusing cosine similarity with Tier 1 lexical overlaps.
/// Strictly honors `origin_rank`: never overwrites `tier3`, `user`, or `native` records.
pub fn run_tier2_embedding_pass(
    archive_root: &Path,
    provider: &dyn crate::practice::EmbeddingProvider,
) -> Result<Tier2PassReport, String> {
    let mut analysis = match load_library_analysis(archive_root) {
        Some(a) => a,
        None => refresh_library_analysis(archive_root)?,
    };
    let cache_text = load_text_cache(archive_root)
        .ok_or_else(|| "Text cache missing — run library analysis first.".to_string())?;

    let mut emb = load_embeddings_cache(archive_root).unwrap_or_else(|| EmbeddingsCache {
        schema_version: EMBEDDINGS_CACHE_SCHEMA_VERSION,
        model_id: provider.model_id().to_string(),
        dim: 0,
        vectors: BTreeMap::new(),
    });
    if emb.model_id != provider.model_id() {
        emb.model_id = provider.model_id().to_string();
        emb.dim = 0;
        emb.vectors.clear();
    }

    // Gather unique `(content_hash, text)` items not yet embedded.
    let mut to_embed: Vec<(String, String)> = Vec::new();
    let mut seen_hashes: HashSet<String> = HashSet::new();
    for l in &cache_text.lessons {
        if !l.content_hash.is_empty()
            && !emb.vectors.contains_key(&l.content_hash)
            && seen_hashes.insert(l.content_hash.clone())
        {
            let truncated: String = l.text.chars().take(1800).collect();
            to_embed.push((l.content_hash.clone(), truncated));
        }
    }
    for bp in &cache_text.book_pages {
        if !bp.content_hash.is_empty()
            && !bp.text.trim().is_empty()
            && !emb.vectors.contains_key(&bp.content_hash)
            && seen_hashes.insert(bp.content_hash.clone())
        {
            let truncated: String = bp.text.chars().take(1800).collect();
            to_embed.push((bp.content_hash.clone(), truncated));
        }
    }
    let prototypes = crate::expedition::canonical_concept_prototypes();
    let mut proto_cache_keys: Vec<(&str, &str, &str, String)> = Vec::with_capacity(prototypes.len());
    for &(fkey, ftitle, ficon, desc) in prototypes {
        let p_hash = crate::social::sha256_hex(desc.as_bytes());
        let p_key = format!("proto:v1:{fkey}:{}", &p_hash[..16.min(p_hash.len())]);
        if !emb.vectors.contains_key(&p_key) && seen_hashes.insert(p_key.clone()) {
            to_embed.push((p_key.clone(), desc.to_string()));
        }
        proto_cache_keys.push((fkey, ftitle, ficon, p_key));
    }
    // Also queue canonical subject prototypes (`proto:v1:subj:*`) for non-language courses.
    let mut subj_proto_keys: HashMap<String, Vec<(&'static str, &'static str, &'static str, String)>> =
        HashMap::new();
    for c in &analysis.courses {
        let Some(ref udc_assign) = c.udc_assignment else {
            continue;
        };
        let udc = udc_assign.code.trim();
        if udc.is_empty() || udc.starts_with("811") || subj_proto_keys.contains_key(udc) {
            continue;
        }
        let s_protos = crate::curriculum::subject_prototypes_for_udc(udc);
        let mut keys_for_udc = Vec::with_capacity(s_protos.len());
        for (fk, ft, ic, desc) in s_protos {
            let p_hash = crate::social::sha256_hex(desc.as_bytes());
            let p_key = format!("proto:v1:subj:{udc}:{fk}:{}", &p_hash[..12.min(p_hash.len())]);
            if !emb.vectors.contains_key(&p_key) && seen_hashes.insert(p_key.clone()) {
                to_embed.push((p_key.clone(), desc));
            }
            keys_for_udc.push((fk, ft, ic, p_key));
        }
        subj_proto_keys.insert(udc.to_string(), keys_for_udc);
    }

    let mut newly_embedded = 0usize;
    for batch in to_embed.chunks(16) {
        let refs: Vec<&str> = batch.iter().map(|(_, t)| t.as_str()).collect();
        let vecs = provider.embed_texts(&refs)?;
        if vecs.len() != batch.len() {
            return Err(format!(
                "EmbeddingProvider returned {} vectors for {} inputs",
                vecs.len(),
                batch.len()
            ));
        }
        for ((hash, _), vec_f32) in batch.iter().zip(vecs.iter()) {
            if emb.dim == 0 {
                emb.dim = vec_f32.len();
            }
            emb.vectors
                .insert(hash.clone(), crate::practice::quantize_unit_vector_q8(vec_f32));
            if !hash.starts_with("proto:") {
                newly_embedded += 1;
            }
        }
    }

    let emb_json = serde_json::to_string(&emb)
        .map_err(|e| format!("Failed to serialize embeddings cache: {}", e))?;
    write_atomic(&embeddings_cache_path(archive_root), &emb_json)?;

    // Build lookup tables for Tier 2 hybrid fusion.
    let course_info: HashMap<&str, (&str, &str)> = analysis
        .courses
        .iter()
        .map(|c| (c.course_id.as_str(), (c.title.as_str(), c.source_host.as_str())))
        .collect();
    let existing_lex_score: HashMap<LessonPairKey, (u32, Vec<OverlapReason>)> = analysis
        .lesson_overlaps
        .iter()
        .map(|o| (lesson_pair_key(o), (o.score, o.reasons.clone())))
        .collect();
    let lesson_title_by_key: HashMap<(&str, &str, &str), String> = analysis
        .topic_index
        .iter()
        .flat_map(|t| t.lessons.iter())
        .map(|r| {
            (
                (r.course_id.as_str(), r.module_id.as_str(), r.lesson_id.as_str()),
                r.lesson_title.clone(),
            )
        })
        .collect();

    let mut fresh_tier2: Vec<LessonOverlap> = Vec::new();
    for (i, a) in cache_text.lessons.iter().enumerate() {
        let Some(va) = emb.vectors.get(&a.content_hash) else {
            continue;
        };
        let (title_a, host_a) = course_info
            .get(a.course_id.as_str())
            .copied()
            .unwrap_or((a.course_id.as_str(), ""));
        for b in cache_text.lessons.iter().skip(i + 1) {
            if a.course_id == b.course_id {
                continue;
            }
            let (title_b, host_b) = course_info
                .get(b.course_id.as_str())
                .copied()
                .unwrap_or((b.course_id.as_str(), ""));
            if !host_a.is_empty() && host_a == host_b && !is_multi_creator_host(host_a) {
                continue;
            }
            let Some(vb) = emb.vectors.get(&b.content_hash) else {
                continue;
            };
            let cos_pct = (cosine_q8_q8(va, vb).max(0.0) * 100.0).round() as u32;
            let key = {
                let ka = (a.course_id.clone(), a.module_id.clone(), a.lesson_id.clone());
                let kb = (b.course_id.clone(), b.module_id.clone(), b.lesson_id.clone());
                if ka <= kb { (ka, kb) } else { (kb, ka) }
            };
            let (lex, mut reasons) = existing_lex_score
                .get(&key)
                .cloned()
                .unwrap_or((0, Vec::new()));
            let fused = if lex > 0 {
                (lex as f32 * 0.45 + cos_pct as f32 * 0.55).round() as u32
            } else {
                cos_pct
            };
            let keep = cos_pct >= 55 || (lex > 0 && fused >= 35);
            if !keep {
                continue;
            }
            if reasons.is_empty() {
                reasons.push(OverlapReason::SharedConcept(format!(
                    "semantic:{}",
                    cos_pct
                )));
            }
            let lt_a = lesson_title_by_key
                .get(&(a.course_id.as_str(), a.module_id.as_str(), a.lesson_id.as_str()))
                .cloned()
                .or_else(|| a.headline_text.lines().next().map(String::from))
                .unwrap_or_else(|| a.lesson_id.clone());
            let lt_b = lesson_title_by_key
                .get(&(b.course_id.as_str(), b.module_id.as_str(), b.lesson_id.as_str()))
                .cloned()
                .or_else(|| b.headline_text.lines().next().map(String::from))
                .unwrap_or_else(|| b.lesson_id.clone());
            let mut score = fused;
            if classify_lesson_role(&lt_a) == "meta" || classify_lesson_role(&lt_b) == "meta" {
                score /= 5;
            }
            if score == 0 {
                continue;
            }
            fresh_tier2.push(LessonOverlap {
                course_a_id: a.course_id.clone(),
                course_a_title: title_a.to_string(),
                module_a_id: a.module_id.clone(),
                lesson_a_id: a.lesson_id.clone(),
                lesson_a_title: lt_a,
                course_b_id: b.course_id.clone(),
                course_b_title: title_b.to_string(),
                module_b_id: b.module_id.clone(),
                lesson_b_id: b.lesson_id.clone(),
                lesson_b_title: lt_b,
                reasons,
                score,
                origin: "tier2".to_string(),
            });
        }
    }

    let suppressed_overlaps = load_suppressed_overlaps(archive_root);
    let merged_overlaps = merge_lesson_overlaps_with_suppressions(
        &fresh_tier2,
        &analysis.lesson_overlaps,
        origin_rank("tier2"),
        &suppressed_overlaps,
    );
    let upgraded_count = merged_overlaps
        .iter()
        .filter(|o| o.origin == "tier2")
        .count();
    analysis.lesson_overlaps = merged_overlaps;

    // Semantic rescue for unmapped workbook pages using already-embedded lesson & page vectors.
    for bm in &mut analysis.book_mappings {
        if origin_rank(&bm.origin) > origin_rank("tier2") {
            continue;
        }
        let mut assigned_pages: HashSet<usize> = HashSet::new();
        for lpr in &bm.lessons {
            for r in &lpr.ranges {
                for p in r.start..=r.end {
                    assigned_pages.insert(p);
                }
            }
        }
        let lesson_vecs: Vec<(&str, &str, String, &Vec<i8>)> = cache_text
            .lessons
            .iter()
            .filter(|l| l.course_id == bm.course_id)
            .filter_map(|l| {
                let lt = lesson_title_by_key
                    .get(&(l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()))
                    .cloned()
                    .or_else(|| l.headline_text.lines().next().map(String::from))
                    .unwrap_or_else(|| l.lesson_id.clone());
                if classify_lesson_role(&lt) == "meta" {
                    return None;
                }
                let vec = emb.vectors.get(&l.content_hash)?;
                Some((l.module_id.as_str(), l.lesson_id.as_str(), lt, vec))
            })
            .collect();
        if lesson_vecs.is_empty() {
            continue;
        }
        let mut added_any = false;
        for bp in cache_text
            .book_pages
            .iter()
            .filter(|p| p.course_id == bm.course_id && p.book_file == bm.book_file)
        {
            if assigned_pages.contains(&bp.page) {
                continue;
            }
            let Some(vp) = emb.vectors.get(&bp.content_hash) else {
                continue;
            };
            let best = lesson_vecs
                .iter()
                .map(|(mid, lid, lt, vl)| {
                    let cos_pct = (cosine_q8_q8(vp, vl).max(0.0) * 100.0).round() as u32;
                    (*mid, *lid, lt.as_str(), cos_pct)
                })
                .max_by_key(|x| x.3);
            if let Some((mid, lid, lt, best_cos_pct)) = best {
                if best_cos_pct >= 62 {
                    assigned_pages.insert(bp.page);
                    added_any = true;
                    if let Some(lpr) = bm
                        .lessons
                        .iter_mut()
                        .find(|l| l.module_id == mid && l.lesson_id == lid)
                    {
                        if let Some(prev) = lpr
                            .ranges
                            .iter_mut()
                            .find(|r| r.end + 1 == bp.page)
                        {
                            let old_len = (prev.end - prev.start + 1) as u32;
                            prev.avg_score =
                                (prev.avg_score * old_len + best_cos_pct) / (old_len + 1);
                            prev.end = bp.page;
                        } else {
                            lpr.ranges.push(PageRange {
                                start: bp.page,
                                end: bp.page,
                                avg_score: best_cos_pct,
                            });
                        }
                        lpr.ranges.sort_by_key(|r| r.start);
                    } else {
                        bm.lessons.push(LessonPageRange {
                            module_id: mid.to_string(),
                            lesson_id: lid.to_string(),
                            lesson_title: lt.to_string(),
                            ranges: vec![PageRange {
                                start: bp.page,
                                end: bp.page,
                                avg_score: best_cos_pct,
                            }],
                        });
                    }
                }
            }
        }
        if added_any {
            bm.assigned_pages = assigned_pages.len();
            bm.coverage_percent = if bm.page_count > 0 {
                ((bm.assigned_pages as f32 / bm.page_count as f32) * 100.0).round() as u32
            } else {
                0
            };
            bm.origin = "tier2".to_string();
        }
    }
    analysis.lesson_book_pages = build_lesson_book_pages(&analysis.book_mappings);

    // Tier 2 Semantic Concept Territory Labeling:
    //   1. Cross-subject semantic neighbor propagation (same UDC wing) from strongly-labeled lessons.
    //   2. Canonical archetype prototype snap for `811.*` language courses (margin-guarded against
    //      anisotropic embedding cones).
    let tier2_rank = origin_rank("tier2");
    let course_udc_by_id: HashMap<&str, String> = analysis
        .courses
        .iter()
        .map(|c| {
            let udc = c
                .udc_assignment
                .as_ref()
                .map(|u| u.code.clone())
                .unwrap_or_else(|| "001".to_string());
            (c.course_id.as_str(), udc)
        })
        .collect();
    let existing_label_by_key: HashMap<(&str, &str, &str), &LessonConceptLabel> = analysis
        .lesson_concept_labels
        .iter()
        .map(|cl| {
            (
                (cl.course_id.as_str(), cl.module_id.as_str(), cl.lesson_id.as_str()),
                cl,
            )
        })
        .collect();
    let mut pack_by_udc: HashMap<String, Option<crate::lang_pack::LanguagePack>> = HashMap::new();
    // Strong anchors for semantic neighbor propagation.
    struct ConceptAnchor<'a> {
        wing: char,
        title: String,
        family_key: String,
        family_title: String,
        icon: String,
        vec: &'a Vec<i8>,
    }
    let mut strong_anchors: Vec<ConceptAnchor<'_>> = Vec::new();
    let mut needs_tier2: Vec<(&LessonTextEntry, char, String, &Vec<i8>)> = Vec::new();

    for l in &cache_text.lessons {
        let Some(vec) = emb.vectors.get(&l.content_hash) else {
            continue;
        };
        let udc = course_udc_by_id
            .get(l.course_id.as_str())
            .cloned()
            .unwrap_or_else(|| "001".to_string());
        let wing = udc.chars().next().unwrap_or('0');
        let lt = lesson_title_by_key
            .get(&(l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()))
            .cloned()
            .or_else(|| l.headline_text.lines().next().map(String::from))
            .unwrap_or_else(|| l.lesson_id.clone());
        if classify_lesson_role(&lt) == "meta" {
            continue;
        }
        let lkey = (l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str());
        if let Some(existing) = existing_label_by_key.get(&lkey) {
            if origin_rank(&existing.origin) > tier2_rank {
                strong_anchors.push(ConceptAnchor {
                    wing,
                    title: lt,
                    family_key: existing.family_key.clone(),
                    family_title: existing.family_title.clone(),
                    icon: if existing.icon.is_empty() {
                        "🧭".to_string()
                    } else {
                        existing.icon.clone()
                    },
                    vec,
                });
                continue;
            }
        }
        let pack_opt = pack_by_udc
            .entry(udc.clone())
            .or_insert_with(|| crate::lang_pack::load_language_pack_for_udc(archive_root, &udc));
        let mut pack_family: Option<(&str, &str, &str)> = None;
        if let Some(pack) = pack_opt.as_ref() {
            let head_hits = pack.match_concepts(&format!("{lt}\n{}", l.headline_text), "");
            for tag in head_hits.iter().chain(l.concepts.iter()) {
                if let Some((fk, ft, ic, _, _)) = crate::expedition::map_pack_concept_to_family(tag)
                {
                    pack_family = Some((fk, ft, ic));
                    break;
                }
            }
        }
        if let Some((fk, ft, ic)) = pack_family {
            strong_anchors.push(ConceptAnchor {
                wing,
                title: lt,
                family_key: fk.to_string(),
                family_title: ft.to_string(),
                icon: ic.to_string(),
                vec,
            });
        } else if wing != '8' {
            if let Some(sm) = crate::curriculum::match_lesson_to_curriculum_stage(
                &udc,
                &format!("{lt}\n{}", l.headline_text),
                &[],
            ) {
                strong_anchors.push(ConceptAnchor {
                    wing,
                    title: lt,
                    family_key: sm.family_key.to_string(),
                    family_title: sm.family_title.to_string(),
                    icon: sm.icon.to_string(),
                    vec,
                });
                continue;
            }
            if let Some(clean) = crate::expedition::clean_topical_phrase(&lt, &[]) {
                let fk = crate::decks::slugify(&clean);
                if !fk.is_empty() {
                    strong_anchors.push(ConceptAnchor {
                        wing,
                        title: lt,
                        family_key: fk,
                        family_title: clean,
                        icon: "🧭".to_string(),
                        vec,
                    });
                    continue;
                }
            }
            needs_tier2.push((l, wing, udc, vec));
        } else {
            needs_tier2.push((l, wing, udc, vec));
        }
    }

    let median_u32 = |scores: &mut [u32]| -> u32 {
        if scores.is_empty() {
            return 0;
        }
        scores.sort_unstable();
        scores[scores.len() / 2]
    };

    let mut fresh_labels: Vec<LessonConceptLabel> = Vec::new();
    for (l, wing, udc, vl) in needs_tier2 {
        let mut n_scores: Vec<(u32, usize)> = strong_anchors
            .iter()
            .enumerate()
            .filter(|(_, a)| a.wing == wing)
            .map(|(idx, a)| {
                let pct = (cosine_q8_q8(vl, a.vec).max(0.0) * 100.0).round() as u32;
                (pct, idx)
            })
            .collect();
        let mut matched: Option<LessonConceptLabel> = None;
        if let Some(&(best_pct, best_idx)) = n_scores.iter().max_by_key(|x| x.0) {
            let mut raw_scores: Vec<u32> = n_scores.iter().map(|x| x.0).collect();
            let med = median_u32(&mut raw_scores);
            let margin_ok = n_scores.len() < 2 || best_pct >= med.saturating_add(6);
            if best_pct >= 66 && margin_ok {
                let anchor = &strong_anchors[best_idx];
                matched = Some(LessonConceptLabel {
                    course_id: l.course_id.clone(),
                    module_id: l.module_id.clone(),
                    lesson_id: l.lesson_id.clone(),
                    family_key: anchor.family_key.clone(),
                    family_title: anchor.family_title.clone(),
                    icon: anchor.icon.clone(),
                    evidence: format!("semantic neighbor ({best_pct}%): {}", anchor.title),
                    origin: "tier2".to_string(),
                });
            }
        }
        if matched.is_none() && !udc.starts_with("811") {
            if let Some(sp_list) = subj_proto_keys.get(&udc) {
                let p_scores: Vec<(u32, &str, &str, &str)> = sp_list
                    .iter()
                    .filter_map(|(fk, ft, ic, pk)| {
                        let vp = emb.vectors.get(pk)?;
                        let pct = (cosine_q8_q8(vl, vp).max(0.0) * 100.0).round() as u32;
                        Some((pct, *fk, *ft, *ic))
                    })
                    .collect();
                if let Some(&(best_pct, fk, ft, ic)) = p_scores.iter().max_by_key(|x| x.0) {
                    let mut raw_scores: Vec<u32> = p_scores.iter().map(|x| x.0).collect();
                    let med = median_u32(&mut raw_scores);
                    let margin_ok = p_scores.len() < 2 || best_pct >= med.saturating_add(6);
                    if best_pct >= 64 && margin_ok {
                        matched = Some(LessonConceptLabel {
                            course_id: l.course_id.clone(),
                            module_id: l.module_id.clone(),
                            lesson_id: l.lesson_id.clone(),
                            family_key: fk.to_string(),
                            family_title: ft.to_string(),
                            icon: ic.to_string(),
                            evidence: format!("subject prototype ({best_pct}%): {ft}"),
                            origin: "tier2".to_string(),
                        });
                    }
                }
            }
        }
        if matched.is_none() && udc.starts_with("811") {
            let p_scores: Vec<(u32, &str, &str, &str)> = proto_cache_keys
                .iter()
                .filter_map(|(fk, ft, ic, pk)| {
                    let vp = emb.vectors.get(pk)?;
                    let pct = (cosine_q8_q8(vl, vp).max(0.0) * 100.0).round() as u32;
                    Some((pct, *fk, *ft, *ic))
                })
                .collect();
            if let Some(&(best_pct, fk, ft, ic)) = p_scores.iter().max_by_key(|x| x.0) {
                let mut raw_scores: Vec<u32> = p_scores.iter().map(|x| x.0).collect();
                let med = median_u32(&mut raw_scores);
                let margin_ok = p_scores.len() < 2 || best_pct >= med.saturating_add(6);
                if best_pct >= 64 && margin_ok {
                    matched = Some(LessonConceptLabel {
                        course_id: l.course_id.clone(),
                        module_id: l.module_id.clone(),
                        lesson_id: l.lesson_id.clone(),
                        family_key: fk.to_string(),
                        family_title: ft.to_string(),
                        icon: ic.to_string(),
                        evidence: format!("semantic prototype ({best_pct}%): {ft}"),
                        origin: "tier2".to_string(),
                    });
                }
            }
        }
        n_scores.clear();
        if let Some(lbl) = matched {
            fresh_labels.push(lbl);
        }
    }
    let upgraded_concept_labels = fresh_labels.len();
    if !fresh_labels.is_empty() {
        analysis.lesson_concept_labels = merge_lesson_concept_labels(
            &fresh_labels,
            &analysis.lesson_concept_labels,
            tier2_rank,
        );
    }

    analysis.generated_at = crate::events::now_iso();

    let analysis_json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    write_atomic(&library_analysis_path(archive_root), &analysis_json)?;
    write_atomic(&library_map_path(archive_root), &render_library_map(&analysis))?;

    let total_doc_vectors = emb
        .vectors
        .keys()
        .filter(|k| !k.starts_with("proto:"))
        .count();
    Ok(Tier2PassReport {
        model_id: emb.model_id,
        newly_embedded,
        total_cached_vectors: total_doc_vectors,
        upgraded_lesson_overlaps: upgraded_count,
        upgraded_concept_labels,
    })
}

// ---------------------------------------------------------------------------
// Tier 3 Library Structuring & DIY-MKG Human Concept-Graph Review
// ---------------------------------------------------------------------------

/// One compact lesson-pair packet sent to the opt-in Tier 3 local LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3LessonPairPrompt {
    pub pair_id: String,
    pub course_a_id: String,
    pub course_a_title: String,
    pub module_a_id: String,
    pub lesson_a_id: String,
    pub lesson_a_title: String,
    pub default_concept_a: String,
    pub excerpt_a: String,
    pub course_b_id: String,
    pub course_b_title: String,
    pub module_b_id: String,
    pub lesson_b_id: String,
    pub lesson_b_title: String,
    pub default_concept_b: String,
    pub excerpt_b: String,
    pub same_course: bool,
    pub prior_score: u32,
    pub prior_origin: String,
}

/// One compact course-level packet sent to the opt-in Tier 3 local LLM.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3CourseLevelPrompt {
    pub course_id: String,
    pub title: String,
    pub udc_code: String,
    pub is_language_course: bool,
    pub sample_lessons: Vec<String>,
    pub excerpts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_inferred_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_score: Option<u32>,
}

/// Lesson pointer inside a Tier 3 concept-cluster naming prompt.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Tier3ClusterLessonRef {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
}

/// One compact cluster of lessons needing a quote-grounded 2–4 word territory title polish.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3ConceptClusterPrompt {
    pub cluster_id: String,
    pub udc_wing: String,
    pub current_label: String,
    pub lesson_refs: Vec<Tier3ClusterLessonRef>,
    pub sample_titles: Vec<String>,
    pub top_keywords: Vec<String>,
    pub excerpts: Vec<String>,
}

/// Pure-Rust prompt batch handed from `anamnesis-core` to the Tier 3 LLM runner.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3StructuringWork {
    pub lesson_pairs: Vec<Tier3LessonPairPrompt>,
    pub courses: Vec<Tier3CourseLevelPrompt>,
    #[serde(default)]
    pub concept_clusters: Vec<Tier3ConceptClusterPrompt>,
}

/// Structured classification returned by Tier 3 for one lesson pair.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3PairDecision {
    pub pair_id: String,
    /// `"same_concept" | "prerequisite_a_to_b" | "prerequisite_b_to_a" | "continuation_a_to_b" | "unrelated"`
    pub relation: String,
    #[serde(default)]
    pub from_concept: Option<String>,
    #[serde(default)]
    pub to_concept: Option<String>,
    #[serde(default)]
    pub quote: String,
}

/// Structured level assessment returned by Tier 3 for one course.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3CourseLevelDecision {
    pub course_id: String,
    pub level: String,
    #[serde(default)]
    pub confidence: Option<u32>,
    #[serde(default)]
    pub is_primer: Option<bool>,
    #[serde(default)]
    pub quote: String,
}

/// Structured territory title returned by Tier 3 for one concept cluster.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3ConceptClusterDecision {
    pub cluster_id: String,
    pub title: String,
    #[serde(default)]
    pub quote: String,
}

/// Combined structured output validated & merged by `apply_tier3_structuring_decisions`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3StructuringDecisions {
    #[serde(default)]
    pub pair_decisions: Vec<Tier3PairDecision>,
    #[serde(default)]
    pub course_levels: Vec<Tier3CourseLevelDecision>,
    #[serde(default)]
    pub cluster_titles: Vec<Tier3ConceptClusterDecision>,
}

/// Summary returned after running a Tier 3 library structuring pass.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier3PassReport {
    pub model_id: String,
    pub pairs_reviewed: usize,
    pub overlaps_upgraded: usize,
    pub noisy_overlaps_suppressed: usize,
    pub proposed_edges_added: usize,
    pub courses_leveled: usize,
    #[serde(default)]
    pub clusters_polished: usize,
}

fn compact_excerpt(text: &str, max_chars: usize) -> String {
    let flat: String = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = flat.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}

fn sanitize_tier3_quote(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”'))
        .to_string();
    if clean.chars().count() < 6 {
        return None;
    }
    Some(clean.chars().take(180).collect())
}

fn slugify_concept_part(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for c in raw.trim().to_ascii_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').chars().take(36).collect()
}

fn derive_default_concept_tag(
    udc_code: &str,
    cached: Option<&LessonTextEntry>,
    lesson_title: &str,
) -> String {
    if let Some(entry) = cached {
        if let Some(tag) = entry
            .concepts
            .iter()
            .find(|c| !c.trim().is_empty())
        {
            return normalize_tag(tag);
        }
    }
    let prefix = if udc_code.starts_with("811") {
        "lang:topic"
    } else if let Some(wing) = udc_code.chars().next().filter(|c| c.is_ascii_digit()) {
        match wing {
            '0' => "udc0:topic",
            '1' => "udc1:topic",
            '2' => "udc2:topic",
            '3' => "udc3:topic",
            '5' => "udc5:topic",
            '6' => "udc6:topic",
            '7' => "udc7:topic",
            '8' => "udc8:topic",
            _ => "udc9:topic",
        }
    } else {
        "topic:core"
    };
    let slug = slugify_concept_part(lesson_title);
    if slug.is_empty() {
        format!("{prefix}:lesson")
    } else {
        format!("{prefix}:{slug}")
    }
}

fn normalize_tier3_concept_id(raw: Option<&str>, fallback: &str) -> String {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return normalize_tag(fallback);
    };
    let low = normalize_tag(s);
    if low.contains(':') {
        let parts: Vec<String> = low
            .split(':')
            .map(slugify_concept_part)
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() >= 2 {
            return parts.join(":");
        }
    }
    let slug = slugify_concept_part(&low);
    if slug.is_empty() {
        normalize_tag(fallback)
    } else if let Some((ns, _)) = fallback.rsplit_once(':') {
        format!("{ns}:{slug}")
    } else {
        format!("topic:{slug}")
    }
}

fn graph_reaches(edges: &[ConceptEdge], start: &str, goal: &str) -> bool {
    let start_n = normalize_tag(start);
    let goal_n = normalize_tag(goal);
    if start_n == goal_n {
        return true;
    }
    let mut adj: HashMap<String, Vec<String>> = HashMap::new();
    for e in edges {
        if e.kind != "related" {
            adj.entry(normalize_tag(&e.from))
                .or_default()
                .push(normalize_tag(&e.to));
        }
    }
    let mut stack = vec![start_n];
    let mut visited = HashSet::new();
    while let Some(cur) = stack.pop() {
        if !visited.insert(cur.clone()) {
            continue;
        }
        if let Some(nexts) = adj.get(&cur) {
            for nx in nexts {
                if nx == &goal_n {
                    return true;
                }
                stack.push(nx.clone());
            }
        }
    }
    false
}

fn normalize_tier3_level(raw: &str, is_language: bool) -> Option<String> {
    let low = raw.trim().to_ascii_lowercase();
    if is_language {
        match low.as_str() {
            "a1" | "beginner" | "foundations" => Some("A1".to_string()),
            "a2" | "elementary" => Some("A2".to_string()),
            "b1" | "intermediate" => Some("B1".to_string()),
            "b2" | "upper-intermediate" | "upper intermediate" => Some("B2".to_string()),
            "c1" | "advanced" => Some("C1".to_string()),
            "c2" | "expert" | "mastery" => Some("C2".to_string()),
            _ => cefr_rank(raw).map(|r| ["A1", "A2", "B1", "B2", "C1", "C2"][r as usize].to_string()),
        }
    } else {
        match low.as_str() {
            "a1" => Some("A1".to_string()),
            "a2" => Some("A2".to_string()),
            "b1" => Some("B1".to_string()),
            "b2" => Some("B2".to_string()),
            "c1" => Some("C1".to_string()),
            "c2" => Some("C2".to_string()),
            "beginner" | "foundations" => Some("Beginner".to_string()),
            "elementary" => Some("Elementary".to_string()),
            "intermediate" => Some("Intermediate".to_string()),
            "upper-intermediate" | "upper intermediate" => Some("Upper-Intermediate".to_string()),
            "advanced" => Some("Advanced".to_string()),
            "expert" | "mastery" => Some("Expert".to_string()),
            _ => None,
        }
    }
}

/// Build compact, quote-grounded lesson-pair and course-level micro-prompts for Tier 3.
pub fn prepare_tier3_structuring_work(
    archive_root: &Path,
    max_pairs: usize,
    max_courses: usize,
) -> Result<Tier3StructuringWork, String> {
    let analysis = match load_library_analysis(archive_root) {
        Some(a) => a,
        None => refresh_library_analysis(archive_root)?,
    };
    let text_cache = match load_text_cache(archive_root) {
        Some(tc) => tc,
        None => {
            let _ = refresh_library_analysis(archive_root)?;
            load_text_cache(archive_root)
                .ok_or_else(|| "Text cache missing — run library analysis first.".to_string())?
        }
    };
    let suppressed = load_suppressed_overlaps(archive_root);
    let suppressed_keys: HashSet<LessonPairKey> = suppressed
        .iter()
        .filter(|s| origin_rank(&s.origin) >= origin_rank("tier3"))
        .map(|s| s.pair_key())
        .collect();

    let course_by_id: HashMap<&str, &CourseAnalysisEntry> = analysis
        .courses
        .iter()
        .map(|c| (c.course_id.as_str(), c))
        .collect();
    let tc_by_lesson: HashMap<(&str, &str, &str), &LessonTextEntry> = text_cache
        .lessons
        .iter()
        .map(|l| {
            (
                (l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()),
                l,
            )
        })
        .collect();
    let title_by_lesson: HashMap<(&str, &str, &str), String> = analysis
        .topic_index
        .iter()
        .flat_map(|t| t.lessons.iter())
        .map(|r| {
            (
                (r.course_id.as_str(), r.module_id.as_str(), r.lesson_id.as_str()),
                r.lesson_title.clone(),
            )
        })
        .collect();

    let mut seen_pairs: HashSet<LessonPairKey> = HashSet::new();
    let mut lesson_pairs: Vec<Tier3LessonPairPrompt> = Vec::new();
    let tier3_rank = origin_rank("tier3");

    // 1. Prioritize ambiguous cross-course `lesson_overlaps` not yet verified by Tier 3+.
    let mut overlap_order: Vec<&LessonOverlap> = analysis
        .lesson_overlaps
        .iter()
        .filter(|o| origin_rank(&o.origin) < tier3_rank)
        .filter(|o| classify_lesson_role(&o.lesson_a_title) != "meta")
        .filter(|o| classify_lesson_role(&o.lesson_b_title) != "meta")
        .collect();
    overlap_order.sort_by_key(|o| {
        let mid_bonus = if (18..=88).contains(&o.score) { 0u8 } else { 1u8 };
        (mid_bonus, std::cmp::Reverse(o.score))
    });

    for o in overlap_order {
        if lesson_pairs.len() >= max_pairs {
            break;
        }
        let pk = lesson_pair_key(o);
        if suppressed_keys.contains(&pk) || !seen_pairs.insert(pk) {
            continue;
        }
        let tc_a = tc_by_lesson
            .get(&(o.course_a_id.as_str(), o.module_a_id.as_str(), o.lesson_a_id.as_str()))
            .copied();
        let tc_b = tc_by_lesson
            .get(&(o.course_b_id.as_str(), o.module_b_id.as_str(), o.lesson_b_id.as_str()))
            .copied();
        let udc_a = course_by_id
            .get(o.course_a_id.as_str())
            .and_then(|c| c.udc_assignment.as_ref())
            .map(|u| u.code.as_str())
            .unwrap_or("");
        let udc_b = course_by_id
            .get(o.course_b_id.as_str())
            .and_then(|c| c.udc_assignment.as_ref())
            .map(|u| u.code.as_str())
            .unwrap_or("");
        let excerpt_a = compact_excerpt(
            tc_a.map(|t| t.text.as_str()).unwrap_or(&o.lesson_a_title),
            240,
        );
        let excerpt_b = compact_excerpt(
            tc_b.map(|t| t.text.as_str()).unwrap_or(&o.lesson_b_title),
            240,
        );
        let pair_id = format!("p{}", lesson_pairs.len() + 1);
        lesson_pairs.push(Tier3LessonPairPrompt {
            pair_id,
            course_a_id: o.course_a_id.clone(),
            course_a_title: o.course_a_title.clone(),
            module_a_id: o.module_a_id.clone(),
            lesson_a_id: o.lesson_a_id.clone(),
            lesson_a_title: o.lesson_a_title.clone(),
            default_concept_a: derive_default_concept_tag(udc_a, tc_a, &o.lesson_a_title),
            excerpt_a,
            course_b_id: o.course_b_id.clone(),
            course_b_title: o.course_b_title.clone(),
            module_b_id: o.module_b_id.clone(),
            lesson_b_id: o.lesson_b_id.clone(),
            lesson_b_title: o.lesson_b_title.clone(),
            default_concept_b: derive_default_concept_tag(udc_b, tc_b, &o.lesson_b_title),
            excerpt_b,
            same_course: o.course_a_id == o.course_b_id,
            prior_score: o.score,
            prior_origin: o.origin.clone(),
        });
    }

    // 2. Fill remaining slots with top `candidate_pairs` (including intra-course prerequisite pairs).
    if lesson_pairs.len() < max_pairs {
        let mut cands: Vec<&CandidatePair> = analysis
            .candidate_pairs
            .iter()
            .filter(|c| origin_rank(&c.origin) < tier3_rank)
            .filter(|c| classify_lesson_role(&c.lesson_a_title) != "meta")
            .filter(|c| classify_lesson_role(&c.lesson_b_title) != "meta")
            .collect();
        cands.sort_by_key(|c| std::cmp::Reverse(c.score));

        for c in cands {
            if lesson_pairs.len() >= max_pairs {
                break;
            }
            let ka = (c.course_a_id.clone(), c.module_a_id.clone(), c.lesson_a_id.clone());
            let kb = (c.course_b_id.clone(), c.module_b_id.clone(), c.lesson_b_id.clone());
            let pk = if ka <= kb { (ka, kb) } else { (kb, ka) };
            if suppressed_keys.contains(&pk) || !seen_pairs.insert(pk) {
                continue;
            }
            let tc_a = tc_by_lesson
                .get(&(c.course_a_id.as_str(), c.module_a_id.as_str(), c.lesson_a_id.as_str()))
                .copied();
            let tc_b = tc_by_lesson
                .get(&(c.course_b_id.as_str(), c.module_b_id.as_str(), c.lesson_b_id.as_str()))
                .copied();
            let udc_a = course_by_id
                .get(c.course_a_id.as_str())
                .and_then(|x| x.udc_assignment.as_ref())
                .map(|u| u.code.as_str())
                .unwrap_or("");
            let udc_b = course_by_id
                .get(c.course_b_id.as_str())
                .and_then(|x| x.udc_assignment.as_ref())
                .map(|u| u.code.as_str())
                .unwrap_or("");
            let pair_id = format!("p{}", lesson_pairs.len() + 1);
            lesson_pairs.push(Tier3LessonPairPrompt {
                pair_id,
                course_a_id: c.course_a_id.clone(),
                course_a_title: c.course_a_title.clone(),
                module_a_id: c.module_a_id.clone(),
                lesson_a_id: c.lesson_a_id.clone(),
                lesson_a_title: c.lesson_a_title.clone(),
                default_concept_a: derive_default_concept_tag(udc_a, tc_a, &c.lesson_a_title),
                excerpt_a: compact_excerpt(
                    tc_a.map(|t| t.text.as_str()).unwrap_or(&c.lesson_a_title),
                    240,
                ),
                course_b_id: c.course_b_id.clone(),
                course_b_title: c.course_b_title.clone(),
                module_b_id: c.module_b_id.clone(),
                lesson_b_id: c.lesson_b_id.clone(),
                lesson_b_title: c.lesson_b_title.clone(),
                default_concept_b: derive_default_concept_tag(udc_b, tc_b, &c.lesson_b_title),
                excerpt_b: compact_excerpt(
                    tc_b.map(|t| t.text.as_str()).unwrap_or(&c.lesson_b_title),
                    240,
                ),
                same_course: c.same_course,
                prior_score: c.score,
                prior_origin: c.origin.clone(),
            });
        }
    }

    // 3. Collect untitled courses needing quote-backed level inference.
    let mut courses: Vec<Tier3CourseLevelPrompt> = Vec::new();
    for c in &analysis.courses {
        if courses.len() >= max_courses {
            break;
        }
        if c.cefr_level.is_some() || origin_rank(&c.origin) >= tier3_rank {
            continue;
        }
        let udc_code = c
            .udc_assignment
            .as_ref()
            .map(|u| u.code.clone())
            .unwrap_or_default();
        let is_language_course = udc_code.starts_with("811");
        let course_lessons: Vec<&LessonTextEntry> = text_cache
            .lessons
            .iter()
            .filter(|l| l.course_id == c.course_id)
            .collect();
        let sample_lessons: Vec<String> = course_lessons
            .iter()
            .filter_map(|l| {
                let lt = title_by_lesson
                    .get(&(l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()))
                    .cloned()
                    .or_else(|| l.headline_text.lines().next().map(String::from))
                    .unwrap_or_else(|| l.lesson_id.clone());
                if classify_lesson_role(&lt) == "meta" {
                    None
                } else {
                    Some(lt)
                }
            })
            .take(10)
            .collect();
        let mut excerpts: Vec<String> = Vec::new();
        if let Some(first) = course_lessons.first() {
            let ex = compact_excerpt(&first.text, 220);
            if !ex.is_empty() {
                excerpts.push(ex);
            }
        }
        if course_lessons.len() > 2 {
            let mid = &course_lessons[course_lessons.len() / 2];
            let ex = compact_excerpt(&mid.text, 220);
            if !ex.is_empty() {
                excerpts.push(ex);
            }
        }
        courses.push(Tier3CourseLevelPrompt {
            course_id: c.course_id.clone(),
            title: c.title.clone(),
            udc_code,
            is_language_course,
            sample_lessons,
            excerpts,
            prior_inferred_level: c.inferred_level.clone(),
            prior_score: c.inferred_level_score,
        });
    }

    // 4. Collect coarse/fallback concept clusters needing quote-grounded 2–4 word title polish.
    let existing_label_rank: HashMap<(&str, &str, &str), u8> = analysis
        .lesson_concept_labels
        .iter()
        .map(|cl| {
            (
                (cl.course_id.as_str(), cl.module_id.as_str(), cl.lesson_id.as_str()),
                origin_rank(&cl.origin),
            )
        })
        .collect();
    let kw_by_lesson: HashMap<(&str, &str, &str), &Vec<String>> = analysis
        .lesson_keywords
        .iter()
        .map(|k| {
            (
                (k.course_id.as_str(), k.module_id.as_str(), k.lesson_id.as_str()),
                &k.keywords,
            )
        })
        .collect();
    struct ClusterBucket {
        current_label: String,
        lesson_refs: Vec<Tier3ClusterLessonRef>,
        sample_titles: Vec<String>,
        top_keywords: Vec<String>,
        excerpts: Vec<String>,
    }
    let mut pack_cache: HashMap<String, Option<crate::lang_pack::LanguagePack>> = HashMap::new();
    let mut cluster_buckets: BTreeMap<(char, String), ClusterBucket> = BTreeMap::new();

    for l in &text_cache.lessons {
        if crate::curriculum::find_curriculum_framework(&l.course_id).is_some() {
            continue;
        }
        let lkey = (l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str());
        if existing_label_rank.get(&lkey).copied().unwrap_or(0) >= tier3_rank {
            continue;
        }
        let lt = title_by_lesson
            .get(&lkey)
            .cloned()
            .or_else(|| l.headline_text.lines().next().map(String::from))
            .unwrap_or_else(|| l.lesson_id.clone());
        if classify_lesson_role(&lt) == "meta" {
            continue;
        }
        let udc_code = course_by_id
            .get(l.course_id.as_str())
            .and_then(|c| c.udc_assignment.as_ref())
            .map(|u| u.code.clone())
            .unwrap_or_else(|| "001".to_string());
        let wing = udc_code.chars().next().unwrap_or('0');
        let pack_opt = pack_cache
            .entry(udc_code.clone())
            .or_insert_with(|| crate::lang_pack::load_language_pack_for_udc(archive_root, &udc_code));
        if let Some(pack) = pack_opt.as_ref() {
            let hits = pack.match_concepts(&format!("{lt}\n{}", l.headline_text), "");
            if hits
                .iter()
                .chain(l.concepts.iter())
                .any(|t| crate::expedition::map_pack_concept_to_family(t).is_some())
            {
                continue;
            }
        }
        let current_label = crate::expedition::clean_topical_phrase(&lt, &[])
            .or_else(|| {
                kw_by_lesson
                    .get(&lkey)
                    .and_then(|kws| kws.iter().find_map(|k| crate::expedition::clean_topical_phrase(k, &[])))
            })
            .unwrap_or_else(|| "Core Foundations".to_string());
        let slug = crate::decks::slugify(&current_label);
        let bucket_key = (wing, if slug.is_empty() { "foundations".to_string() } else { slug });
        let ent = cluster_buckets.entry(bucket_key).or_insert_with(|| ClusterBucket {
            current_label,
            lesson_refs: Vec::new(),
            sample_titles: Vec::new(),
            top_keywords: Vec::new(),
            excerpts: Vec::new(),
        });
        ent.lesson_refs.push(Tier3ClusterLessonRef {
            course_id: l.course_id.clone(),
            module_id: l.module_id.clone(),
            lesson_id: l.lesson_id.clone(),
        });
        if ent.sample_titles.len() < 5 && !ent.sample_titles.contains(&lt) {
            ent.sample_titles.push(lt);
        }
        if let Some(kws) = kw_by_lesson.get(&lkey) {
            for kw in kws.iter().take(4) {
                if ent.top_keywords.len() < 6 && !ent.top_keywords.contains(kw) {
                    ent.top_keywords.push(kw.clone());
                }
            }
        }
        if ent.excerpts.len() < 2 {
            let ex = compact_excerpt(&l.text, 200);
            if !ex.is_empty() {
                ent.excerpts.push(ex);
            }
        }
    }

    let mut concept_clusters: Vec<Tier3ConceptClusterPrompt> = Vec::new();
    for ((wing, _), b) in cluster_buckets.into_iter().take(8) {
        concept_clusters.push(Tier3ConceptClusterPrompt {
            cluster_id: format!("c{}", concept_clusters.len() + 1),
            udc_wing: wing.to_string(),
            current_label: b.current_label,
            lesson_refs: b.lesson_refs,
            sample_titles: b.sample_titles,
            top_keywords: b.top_keywords,
            excerpts: b.excerpts,
        });
    }

    Ok(Tier3StructuringWork {
        lesson_pairs,
        courses,
        concept_clusters,
    })
}

/// Validate and merge Tier 3 LLM structuring outputs into `state/library-analysis.json`.
///
/// Strictly honors `origin_rank` (`native = user > tier3 > tier2 > tier1`), rejects self-loops
/// and DAG cycles, filters human-rejected edges (`state/rejected-concept-edges.json`), and
/// records `"unrelated"` pair suppressions (`state/tier3-suppressed-overlaps.json`).
pub fn apply_tier3_structuring_decisions(
    archive_root: &Path,
    work: &Tier3StructuringWork,
    decisions: &Tier3StructuringDecisions,
    model_id: &str,
) -> Result<Tier3PassReport, String> {
    let mut analysis = load_library_analysis(archive_root)
        .ok_or_else(|| "Library analysis missing — run library analysis first.".to_string())?;
    let rejected_edges = load_rejected_concept_edges(archive_root);
    let mut suppressed = load_suppressed_overlaps(archive_root);
    let tier3_rank = origin_rank("tier3");
    let user_rank = origin_rank("user");

    let pair_by_id: HashMap<&str, &Tier3LessonPairPrompt> = work
        .lesson_pairs
        .iter()
        .map(|p| (p.pair_id.as_str(), p))
        .collect();

    let mut report = Tier3PassReport {
        model_id: model_id.to_string(),
        ..Tier3PassReport::default()
    };

    let mut fresh_overlaps: Vec<LessonOverlap> = Vec::new();
    let mut new_edges: Vec<ConceptEdge> = Vec::new();
    let mut suppressed_changed = false;

    let mut working_edges = analysis.concept_edges.clone();

    for dec in &decisions.pair_decisions {
        let Some(pair) = pair_by_id.get(dec.pair_id.as_str()).copied() else {
            continue;
        };
        let Some(quote) = sanitize_tier3_quote(&dec.quote) else {
            continue;
        };
        let rel = dec.relation.trim().to_ascii_lowercase();
        let ka = (
            pair.course_a_id.clone(),
            pair.module_a_id.clone(),
            pair.lesson_a_id.clone(),
        );
        let kb = (
            pair.course_b_id.clone(),
            pair.module_b_id.clone(),
            pair.lesson_b_id.clone(),
        );
        let pk = if ka <= kb { (ka, kb) } else { (kb, ka) };

        match rel.as_str() {
            "same_concept" | "continuation" | "continuation_a_to_b" => {
                report.pairs_reviewed += 1;
                if !pair.same_course {
                    let existing_rank = analysis
                        .lesson_overlaps
                        .iter()
                        .find(|o| lesson_pair_key(o) == pk)
                        .map(|o| origin_rank(&o.origin))
                        .unwrap_or(0);
                    if existing_rank <= tier3_rank {
                        let rel_label = if rel == "same_concept" {
                            "same_concept"
                        } else {
                            "continuation"
                        };
                        let floor_score = if rel == "same_concept" { 74 } else { 66 };
                        fresh_overlaps.push(LessonOverlap {
                            course_a_id: pair.course_a_id.clone(),
                            course_a_title: pair.course_a_title.clone(),
                            module_a_id: pair.module_a_id.clone(),
                            lesson_a_id: pair.lesson_a_id.clone(),
                            lesson_a_title: pair.lesson_a_title.clone(),
                            course_b_id: pair.course_b_id.clone(),
                            course_b_title: pair.course_b_title.clone(),
                            module_b_id: pair.module_b_id.clone(),
                            lesson_b_id: pair.lesson_b_id.clone(),
                            lesson_b_title: pair.lesson_b_title.clone(),
                            reasons: vec![OverlapReason::SharedConcept(format!(
                                "tier3:{rel_label}: \"{quote}\""
                            ))],
                            score: pair.prior_score.clamp(floor_score, 100),
                            origin: "tier3".to_string(),
                        });
                        report.overlaps_upgraded += 1;
                        let before = suppressed.len();
                        suppressed.retain(|s| s.pair_key() != pk || origin_rank(&s.origin) > tier3_rank);
                        if suppressed.len() != before {
                            suppressed_changed = true;
                        }
                    }
                }
            }
            "prerequisite_a_to_b" | "prerequisite_b_to_a" => {
                report.pairs_reviewed += 1;
                let (def_from, def_to) = if rel == "prerequisite_a_to_b" {
                    (pair.default_concept_a.as_str(), pair.default_concept_b.as_str())
                } else {
                    (pair.default_concept_b.as_str(), pair.default_concept_a.as_str())
                };
                let from = normalize_tier3_concept_id(dec.from_concept.as_deref(), def_from);
                let to = normalize_tier3_concept_id(dec.to_concept.as_deref(), def_to);
                let edge_key = (normalize_tag(&from), normalize_tag(&to));

                let already_protected = analysis.concept_edges.iter().any(|e| {
                    (normalize_tag(&e.from), normalize_tag(&e.to)) == edge_key
                        && origin_rank(&e.origin) > tier3_rank
                });
                if from != to
                    && !rejected_edges.contains(&edge_key)
                    && !already_protected
                    && !graph_reaches(&working_edges, &to, &from)
                {
                    let mut courses = vec![pair.course_a_id.clone(), pair.course_b_id.clone()];
                    courses.sort();
                    courses.dedup();
                    let edge = ConceptEdge {
                        from: from.clone(),
                        to: to.clone(),
                        kind: "prerequisite".to_string(),
                        supporting_courses: courses,
                        evidence: format!("Tier 3 quote: \"{quote}\""),
                        origin: "tier3".to_string(),
                    };
                    working_edges.push(edge.clone());
                    new_edges.push(edge);
                    report.proposed_edges_added += 1;
                }

                if !pair.same_course {
                    let existing_rank = analysis
                        .lesson_overlaps
                        .iter()
                        .find(|o| lesson_pair_key(o) == pk)
                        .map(|o| origin_rank(&o.origin))
                        .unwrap_or(0);
                    if existing_rank <= tier3_rank {
                        fresh_overlaps.push(LessonOverlap {
                            course_a_id: pair.course_a_id.clone(),
                            course_a_title: pair.course_a_title.clone(),
                            module_a_id: pair.module_a_id.clone(),
                            lesson_a_id: pair.lesson_a_id.clone(),
                            lesson_a_title: pair.lesson_a_title.clone(),
                            course_b_id: pair.course_b_id.clone(),
                            course_b_title: pair.course_b_title.clone(),
                            module_b_id: pair.module_b_id.clone(),
                            lesson_b_id: pair.lesson_b_id.clone(),
                            lesson_b_title: pair.lesson_b_title.clone(),
                            reasons: vec![OverlapReason::SharedConcept(format!(
                                "tier3:prerequisite: {from} → {to}"
                            ))],
                            score: pair.prior_score.clamp(62, 100),
                            origin: "tier3".to_string(),
                        });
                        report.overlaps_upgraded += 1;
                    }
                }
            }
            "unrelated" => {
                report.pairs_reviewed += 1;
                let has_protected = analysis
                    .lesson_overlaps
                    .iter()
                    .any(|o| lesson_pair_key(o) == pk && origin_rank(&o.origin) >= user_rank);
                if has_protected {
                    continue;
                }
                let before_ov = analysis.lesson_overlaps.len();
                analysis
                    .lesson_overlaps
                    .retain(|o| !(lesson_pair_key(o) == pk && origin_rank(&o.origin) <= tier3_rank));
                if analysis.lesson_overlaps.len() < before_ov {
                    report.noisy_overlaps_suppressed += 1;
                }
                if let Some(existing_sup) = suppressed.iter_mut().find(|s| s.pair_key() == pk) {
                    if origin_rank(&existing_sup.origin) <= tier3_rank {
                        existing_sup.origin = "tier3".to_string();
                        existing_sup.evidence = quote;
                        suppressed_changed = true;
                    }
                } else {
                    suppressed.push(SuppressedLessonOverlap {
                        course_a_id: pair.course_a_id.clone(),
                        module_a_id: pair.module_a_id.clone(),
                        lesson_a_id: pair.lesson_a_id.clone(),
                        course_b_id: pair.course_b_id.clone(),
                        module_b_id: pair.module_b_id.clone(),
                        lesson_b_id: pair.lesson_b_id.clone(),
                        origin: "tier3".to_string(),
                        evidence: quote,
                    });
                    suppressed_changed = true;
                }
            }
            _ => {}
        }
    }

    if !fresh_overlaps.is_empty() {
        analysis.lesson_overlaps = merge_lesson_overlaps_with_suppressions(
            &fresh_overlaps,
            &analysis.lesson_overlaps,
            tier3_rank,
            &suppressed,
        );
    }

    if !new_edges.is_empty() {
        analysis.concept_edges = merge_concept_edges_with_rejections(
            &new_edges,
            &analysis.concept_edges,
            tier3_rank,
            &rejected_edges,
        );
    }

    if suppressed_changed {
        save_suppressed_overlaps(archive_root, &suppressed)?;
    }

    let course_prompt_by_id: HashMap<&str, &Tier3CourseLevelPrompt> = work
        .courses
        .iter()
        .map(|c| (c.course_id.as_str(), c))
        .collect();
    for dec in &decisions.course_levels {
        let Some(prompt) = course_prompt_by_id.get(dec.course_id.as_str()).copied() else {
            continue;
        };
        let Some(quote) = sanitize_tier3_quote(&dec.quote) else {
            continue;
        };
        let Some(level) = normalize_tier3_level(&dec.level, prompt.is_language_course) else {
            continue;
        };
        let Some(entry) = analysis
            .courses
            .iter_mut()
            .find(|c| c.course_id == dec.course_id)
        else {
            continue;
        };
        if entry.cefr_level.is_some() || origin_rank(&entry.origin) > tier3_rank {
            continue;
        }
        entry.inferred_level = Some(level.clone());
        entry.inferred_level_score = Some(dec.confidence.unwrap_or(82).clamp(55, 96));
        entry.origin = "tier3".to_string();
        let primer_ok = dec.is_primer.unwrap_or(entry.is_primer)
            && matches!(level.as_str(), "A1" | "Beginner");
        entry.is_primer = primer_ok;
        let signals = entry.level_signals.get_or_insert_with(LevelSignals::default);
        signals.is_primer = primer_ok;
        signals.tier3_evidence = Some(quote);
        report.courses_leveled += 1;
    }

    let cluster_by_id: HashMap<&str, &Tier3ConceptClusterPrompt> = work
        .concept_clusters
        .iter()
        .map(|c| (c.cluster_id.as_str(), c))
        .collect();
    let mut tier3_labels: Vec<LessonConceptLabel> = Vec::new();
    for dec in &decisions.cluster_titles {
        let Some(cluster) = cluster_by_id.get(dec.cluster_id.as_str()).copied() else {
            continue;
        };
        let Some(quote) = sanitize_tier3_quote(&dec.quote) else {
            continue;
        };
        // Quote-grounding check: at least one 4+ char token from `quote` must appear in the
        // cluster's excerpts or sample lesson titles.
        let haystack = format!(
            "{} {}",
            cluster.sample_titles.join(" "),
            cluster.excerpts.join(" ")
        )
        .to_lowercase();
        let grounded = quote
            .split(|c: char| !c.is_alphanumeric())
            .any(|tok| tok.chars().count() >= 4 && haystack.contains(&tok.to_lowercase()));
        if !grounded {
            continue;
        }
        // Clean proposed title and reject generic containers like "Chapter 1" or "General Topics".
        let clean_title = dec
            .title
            .trim()
            .trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”'))
            .trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace())
            .trim()
            .to_string();
        let word_count = clean_title.split_whitespace().count();
        let char_len = clean_title.chars().count();
        if !(1..=5).contains(&word_count)
            || !(3..=42).contains(&char_len)
            || crate::expedition::is_generic_container_label(&clean_title)
        {
            continue;
        }
        let family_key = crate::decks::slugify(&clean_title);
        if family_key.is_empty() {
            continue;
        }
        let mut applied_this_cluster = false;
        for lref in &cluster.lesson_refs {
            let existing_rank = analysis
                .lesson_concept_labels
                .iter()
                .find(|e| {
                    e.course_id == lref.course_id
                        && e.module_id == lref.module_id
                        && e.lesson_id == lref.lesson_id
                })
                .map(|e| origin_rank(&e.origin))
                .unwrap_or(0);
            if existing_rank <= tier3_rank {
                tier3_labels.push(LessonConceptLabel {
                    course_id: lref.course_id.clone(),
                    module_id: lref.module_id.clone(),
                    lesson_id: lref.lesson_id.clone(),
                    family_key: family_key.clone(),
                    family_title: clean_title.clone(),
                    icon: "🧭".to_string(),
                    evidence: format!("Tier 3 quote: \"{quote}\""),
                    origin: "tier3".to_string(),
                });
                applied_this_cluster = true;
            }
        }
        if applied_this_cluster {
            report.clusters_polished += 1;
        }
    }
    if !tier3_labels.is_empty() {
        analysis.lesson_concept_labels = merge_lesson_concept_labels(
            &tier3_labels,
            &analysis.lesson_concept_labels,
            tier3_rank,
        );
    }

    sort_course_analysis_entries(&mut analysis.courses);
    analysis.generated_at = crate::events::now_iso();

    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    write_atomic(&library_analysis_path(archive_root), &json)?;
    write_atomic(&library_map_path(archive_root), &render_library_map(&analysis))?;

    Ok(report)
}

/// Confirm (`origin: "user"`) or reject (remove + remember in `state/rejected-concept-edges.json`)
/// a concept graph edge. Enforces `user_edit_needs_warning("native")` unless `force_override_native`.
pub fn review_concept_edge(
    archive_root: &Path,
    from: &str,
    to: &str,
    action: &str,
    force_override_native: bool,
) -> Result<LibraryAnalysis, String> {
    let mut analysis = load_library_analysis(archive_root)
        .ok_or_else(|| "Library analysis missing — run library analysis first.".to_string())?;
    let key = (normalize_tag(from), normalize_tag(to));
    let Some(idx) = analysis
        .concept_edges
        .iter()
        .position(|e| (normalize_tag(&e.from), normalize_tag(&e.to)) == key)
    else {
        return Err(format!("Concept edge `{from}` → `{to}` was not found."));
    };

    if user_edit_needs_warning(&analysis.concept_edges[idx].origin) && !force_override_native {
        return Err(
            "NATIVE_WARNING: This prerequisite link came from an Anamnesis-native course author. Confirm if you want to override it."
                .to_string(),
        );
    }

    let mut rejected = load_rejected_concept_edges(archive_root);
    match action.trim().to_ascii_lowercase().as_str() {
        "confirm" => {
            analysis.concept_edges[idx].origin = "user".to_string();
            if rejected.remove(&key) {
                save_rejected_concept_edges(archive_root, &rejected)?;
            }
        }
        "reject" => {
            analysis.concept_edges.remove(idx);
            rejected.insert(key);
            save_rejected_concept_edges(archive_root, &rejected)?;
        }
        other => {
            return Err(format!(
                "Unknown review action `{other}` — expected `confirm` or `reject`."
            ));
        }
    }

    analysis.generated_at = crate::events::now_iso();
    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    write_atomic(&library_analysis_path(archive_root), &json)?;
    write_atomic(&library_map_path(archive_root), &render_library_map(&analysis))?;
    Ok(analysis)
}

fn resolve_user_concept_input(raw: &str, existing_edges: &[ConceptEdge]) -> String {
    let trimmed = raw.trim();
    if trimmed.contains(':') {
        let parts: Vec<String> = trimmed
            .split(':')
            .map(slugify_concept_part)
            .filter(|p| !p.is_empty())
            .collect();
        return parts.join(":");
    }
    let slug = slugify_concept_part(trimmed);
    if slug.is_empty() {
        return String::new();
    }
    for e in existing_edges {
        for cand in [&e.from, &e.to] {
            if cand.rsplit(':').next() == Some(slug.as_str()) {
                return normalize_tag(cand);
            }
        }
    }
    format!("custom:concept:{slug}")
}

/// Add or confirm a human-owned (`origin: "user"`) concept edge with DAG cycle protection.
pub fn add_user_concept_edge(
    archive_root: &Path,
    from: &str,
    to: &str,
    kind: &str,
    evidence: &str,
    force_override_native: bool,
) -> Result<LibraryAnalysis, String> {
    let mut analysis = match load_library_analysis(archive_root) {
        Some(a) => a,
        None => refresh_library_analysis(archive_root)?,
    };
    let resolved_from = resolve_user_concept_input(from, &analysis.concept_edges);
    let resolved_to = resolve_user_concept_input(to, &analysis.concept_edges);
    if resolved_from.is_empty() || resolved_to.is_empty() {
        return Err("Enter both a starting concept and the concept it unlocks.".to_string());
    }
    if resolved_from == resolved_to {
        return Err("A concept cannot be a prerequisite for itself.".to_string());
    }
    let clean_kind = if kind.trim().eq_ignore_ascii_case("related") {
        "related".to_string()
    } else {
        "prerequisite".to_string()
    };

    let key = (normalize_tag(&resolved_from), normalize_tag(&resolved_to));
    if let Some(pos) = analysis
        .concept_edges
        .iter()
        .position(|e| (normalize_tag(&e.from), normalize_tag(&e.to)) == key)
    {
        if user_edit_needs_warning(&analysis.concept_edges[pos].origin) && !force_override_native {
            return Err(
                "NATIVE_WARNING: This prerequisite link came from an Anamnesis-native course author. Confirm if you want to override it."
                    .to_string(),
            );
        }
        analysis.concept_edges[pos].kind = clean_kind;
        analysis.concept_edges[pos].origin = "user".to_string();
        if !evidence.trim().is_empty() {
            analysis.concept_edges[pos].evidence = evidence.trim().to_string();
        }
    } else {
        if clean_kind == "prerequisite"
            && graph_reaches(&analysis.concept_edges, &resolved_to, &resolved_from)
        {
            return Err(format!(
                "Adding `{resolved_from}` → `{resolved_to}` would create a circular prerequisite loop."
            ));
        }
        let note = if evidence.trim().is_empty() {
            "Confirmed by learner".to_string()
        } else {
            evidence.trim().to_string()
        };
        analysis.concept_edges.push(ConceptEdge {
            from: resolved_from,
            to: resolved_to,
            kind: clean_kind,
            supporting_courses: Vec::new(),
            evidence: note,
            origin: "user".to_string(),
        });
    }

    analysis
        .concept_edges
        .sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
    let mut rejected = load_rejected_concept_edges(archive_root);
    if rejected.remove(&key) {
        save_rejected_concept_edges(archive_root, &rejected)?;
    }
    analysis.generated_at = crate::events::now_iso();
    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    write_atomic(&library_analysis_path(archive_root), &json)?;
    write_atomic(&library_map_path(archive_root), &render_library_map(&analysis))?;
    Ok(analysis)
}

/// A searchable jump-point returned by `search_library_clips`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LibraryClipHit {
    /// `"video_clip" | "workbook_page" | "lesson_note"`.
    pub kind: String,
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub snippet: String,
    #[serde(default)]
    pub asset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
    pub score: u32,
    pub origin: String,
}

fn clip_lexical_score(q_tokens: &HashSet<String>, q_low: &str, text: &str) -> u32 {
    if q_tokens.is_empty() {
        return 0;
    }
    let t_low = text.to_lowercase();
    let exact_bonus = if !q_low.is_empty() && t_low.contains(q_low) {
        35u32
    } else {
        0
    };
    let t_tokens = tokens_from(text);
    let hits = q_tokens
        .iter()
        .filter(|qt| t_tokens.contains(*qt) || t_low.contains(qt.as_str()))
        .count();
    if hits == 0 && exact_bonus == 0 {
        // Multi-script character n-gram fallback handles typos, missing umlauts, Hangul Jamo,
        // and spaceless CJK/Thai queries with zero neural model overhead.
        let ng = crate::classical_ml::char_ngram_similarity(q_low, text);
        if ng >= 58 {
            return (ng.min(72)).min(100);
        }
        let best_tok = q_tokens
            .iter()
            .filter(|qt| qt.chars().count() >= 3)
            .flat_map(|qt| {
                t_tokens
                    .iter()
                    .map(move |tt| crate::classical_ml::char_ngram_similarity(qt, tt))
            })
            .max()
            .unwrap_or(0);
        if best_tok >= 72 {
            return ((best_tok as f32) * 0.65).round() as u32;
        }
        return 0;
    }
    let cov = ((hits as f32 / q_tokens.len().max(1) as f32) * 65.0).round() as u32;
    (cov + exact_bonus).min(100)
}

/// Teacher-first search over timestamped `.vtt` video clips, workbook/OCR pages, and lesson notes.
/// Uses `EmbeddingsCache` cosine boost (`origin: "tier2"`) when `query_vec` is provided, and fast
/// deterministic lexical matching (`origin: "tier1"`) otherwise.
pub fn search_library_clips(
    archive_root: &Path,
    query: &str,
    query_vec: Option<&[f32]>,
    limit: usize,
) -> Vec<LibraryClipHit> {
    let q_low = query.trim().to_lowercase();
    if q_low.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut q_tokens: HashSet<String> = tokens_from(&q_low);
    if q_tokens.is_empty() {
        for w in q_low.split(|c: char| !c.is_alphanumeric()) {
            if w.chars().count() >= 2 {
                q_tokens.insert(w.to_string());
            }
        }
    }

    let Some(cache_text) = load_text_cache(archive_root) else {
        return Vec::new();
    };
    let emb = query_vec.and_then(|_| load_embeddings_cache(archive_root));
    let analysis = load_library_analysis(archive_root);
    let course_titles: HashMap<&str, &str> = analysis
        .as_ref()
        .map(|a| {
            a.courses
                .iter()
                .map(|c| (c.course_id.as_str(), c.title.as_str()))
                .collect()
        })
        .unwrap_or_default();

    let mut hits: Vec<LibraryClipHit> = Vec::new();

    for l in &cache_text.lessons {
        let course_title = course_titles
            .get(l.course_id.as_str())
            .copied()
            .unwrap_or(l.course_id.as_str());
        let lesson_title = l
            .headline_text
            .lines()
            .next()
            .unwrap_or(l.lesson_id.as_str());
        let vec_boost = match (query_vec, &emb) {
            (Some(qv), Some(ec)) => ec
                .vectors
                .get(&l.content_hash)
                .map(|v| (crate::practice::cosine_similarity_q8(qv, v).max(0.0) * 100.0).round() as u32),
            _ => None,
        };

        let mut clip_matched = false;
        for clip in &l.clips {
            let clip_text = clip.text.as_deref().unwrap_or("");
            let lex = clip_lexical_score(&q_tokens, &q_low, clip_text);
            if lex > 0 {
                clip_matched = true;
                let (score, origin) = match vec_boost {
                    Some(vb) => (((lex as f32 * 0.6) + (vb as f32 * 0.4)).round() as u32, "tier2"),
                    None => (lex, "tier1"),
                };
                hits.push(LibraryClipHit {
                    kind: if is_audio_path(&clip.asset) {
                        "audio_clip".to_string()
                    } else {
                        "video_clip".to_string()
                    },
                    course_id: l.course_id.clone(),
                    course_title: course_title.to_string(),
                    module_id: l.module_id.clone(),
                    lesson_id: l.lesson_id.clone(),
                    lesson_title: lesson_title.to_string(),
                    snippet: clip_text.chars().take(200).collect(),
                    asset: clip.asset.clone(),
                    start_sec: Some(clip.start),
                    end_sec: Some(clip.end),
                    page: None,
                    score,
                    origin: origin.to_string(),
                });
            }
        }

        if !clip_matched {
            let lex = clip_lexical_score(&q_tokens, &q_low, &format!("{} {}", l.headline_text, l.text));
            let score_opt = match (lex, vec_boost) {
                (lx, Some(vb)) if lx > 0 || vb >= 60 => {
                    Some((((lx as f32 * 0.45) + (vb as f32 * 0.55)).round() as u32, "tier2"))
                }
                (lx, None) if lx >= 35 => Some((lx, "tier1")),
                _ => None,
            };
            if let Some((score, origin)) = score_opt {
                let snippet: String = l
                    .text
                    .lines()
                    .find(|line| line.to_lowercase().contains(&q_low) || q_tokens.iter().any(|t| line.to_lowercase().contains(t.as_str())))
                    .or_else(|| l.text.lines().find(|line| !line.trim().is_empty()))
                    .unwrap_or("")
                    .chars()
                    .take(200)
                    .collect();
                hits.push(LibraryClipHit {
                    kind: "lesson_note".to_string(),
                    course_id: l.course_id.clone(),
                    course_title: course_title.to_string(),
                    module_id: l.module_id.clone(),
                    lesson_id: l.lesson_id.clone(),
                    lesson_title: lesson_title.to_string(),
                    snippet,
                    asset: String::new(),
                    start_sec: None,
                    end_sec: None,
                    page: None,
                    score,
                    origin: origin.to_string(),
                });
            }
        }
    }

    for bp in &cache_text.book_pages {
        let course_title = course_titles
            .get(bp.course_id.as_str())
            .copied()
            .unwrap_or(bp.course_id.as_str());
        let (mod_id, les_id) = {
            let mut parts = bp.book_file.splitn(3, '/');
            (
                parts.next().unwrap_or("").to_string(),
                parts.next().unwrap_or("").to_string(),
            )
        };
        let lex = clip_lexical_score(&q_tokens, &q_low, &bp.text);
        let vec_boost = match (query_vec, &emb) {
            (Some(qv), Some(ec)) => ec
                .vectors
                .get(&bp.content_hash)
                .map(|v| (crate::practice::cosine_similarity_q8(qv, v).max(0.0) * 100.0).round() as u32),
            _ => None,
        };
        let score_opt = match (lex, vec_boost) {
            (lx, Some(vb)) if lx > 0 || vb >= 60 => {
                Some((((lx as f32 * 0.45) + (vb as f32 * 0.55)).round() as u32, "tier2"))
            }
            (lx, None) if lx >= 35 => Some((lx, "tier1")),
            _ => None,
        };
        if let Some((score, origin)) = score_opt {
            let snippet: String = bp
                .text
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("")
                .chars()
                .take(200)
                .collect();
            hits.push(LibraryClipHit {
                kind: "workbook_page".to_string(),
                course_id: bp.course_id.clone(),
                course_title: course_title.to_string(),
                module_id: mod_id,
                lesson_id: les_id,
                lesson_title: bp.book_file.rsplit('/').next().unwrap_or(&bp.book_file).to_string(),
                snippet,
                asset: bp.book_file.clone(),
                start_sec: None,
                end_sec: None,
                page: Some(bp.page),
                score,
                origin: origin.to_string(),
            });
        }
    }

    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| (b.kind == "video_clip").cmp(&(a.kind == "video_clip")))
            .then_with(|| a.course_id.cmp(&b.course_id))
    });
    hits.truncate(limit);
    hits
}

fn write_atomic(path: &Path, contents: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "state".to_string());
    let nonce = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let tmp = path.with_file_name(format!(".{}.{}.{}.tmp", name, std::process::id(), nonce));
    std::fs::write(&tmp, contents)
        .map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })
}

/// Path of the generated human-readable summary: `<archive_root>/state/library-map.md`.
pub fn library_map_path(archive_root: &Path) -> std::path::PathBuf {
    archive_root.join("state").join("library-map.md")
}

/// Escape text for a Markdown table cell (a bare `|` would split the column).
fn md_cell(s: &str) -> String {
    s.replace('|', "\\|").replace('\n', " ")
}

/// Short human text for one overlap reason (used in the Markdown summary).
fn overlap_reason_text(r: &OverlapReason) -> String {
    match r {
        OverlapReason::SharedUdcBranch(t) => format!("udc {}", t),
        OverlapReason::SharedConcept(t) => format!("concept {}", t),
        OverlapReason::SharedTerm(t) => t.clone(),
    }
}

/// Render the human-readable library map: series order, start lessons, book page
/// guide, and the top overlap candidates. Regenerated on every refresh.
pub fn render_library_map(a: &LibraryAnalysis) -> String {
    let mut s = String::new();
    s.push_str("# Library map\n\n");
    s.push_str(&format!(
        "Generated {} by the Tier 1 deterministic pass.\n\n",
        a.generated_at
    ));
    s.push_str(
        "To hand-sort a series, edit `state/library-analysis.json` and set its \
         `origin` to `\"user\"`; refreshes never overwrite user-owned series.\n\n",
    );
    s.push_str(&format!(
        "{} courses · {} lessons · {} series · {} course overlaps · {} lesson matches · {} book maps\n\n",
        a.courses.len(),
        a.lesson_keywords.len(),
        a.series.len(),
        a.course_overlaps.len(),
        a.lesson_overlaps.len(),
        a.book_mappings.len()
    ));

    s.push_str("## Series order\n\n");
    for ser in &a.series {
        s.push_str(&format!("### {} — `{}`\n\n", ser.label, ser.key));
        s.push_str(&format!(
            "Ordered by `{}` · provenance `{}`\n\n",
            ser.ordered_by, ser.origin
        ));
        for (i, id) in ser.course_ids.iter().enumerate() {
            let c = a.courses.iter().find(|c| &c.course_id == id);
            let title = c.map(|c| c.title.as_str()).unwrap_or(id.as_str());
            let lvl = c
                .and_then(|c| c.cefr_level.as_deref())
                .map(|l| l.to_string())
                .or_else(|| c.and_then(|c| c.inferred_level.as_deref()).map(|l| format!("~{}", l)))
                .unwrap_or_else(|| "—".to_string());
            let primer_tag = if c.is_some_and(|c| c.is_primer) {
                " (primer)"
            } else {
                ""
            };
            s.push_str(&format!(
                "{}. {} — level {}{} (`{}`)\n",
                i + 1,
                md_cell(title),
                lvl,
                primer_tag,
                id
            ));
        }
        s.push('\n');
    }

    s.push_str("## Start here\n\n");
    for c in &a.courses {
        match (&c.start_lesson, &c.end_lesson) {
            (Some(st), Some(en)) => s.push_str(&format!(
                "- **{}** — start: {} → end: {}\n",
                md_cell(&c.title),
                md_cell(&st.title),
                md_cell(&en.title)
            )),
            (Some(st), None) => s.push_str(&format!(
                "- **{}** — start: {}\n",
                md_cell(&c.title),
                md_cell(&st.title)
            )),
            _ => {}
        }
    }
    s.push('\n');

    s.push_str("## Book page guide\n\n");
    for b in &a.book_mappings {
        s.push_str(&format!(
            "### {} — {} pages, {} mapped ({}%)\n\n",
            md_cell(&b.book_title),
            b.page_count,
            b.assigned_pages,
            b.coverage_percent
        ));
        s.push_str(&format!("`{}`\n\n", b.book_file));
        s.push_str("| Lesson | Pages |\n| :--- | :--- |\n");
        for l in &b.lessons {
            let pages = l
                .ranges
                .iter()
                .map(|r| {
                    if r.start == r.end {
                        format!("{}", r.start)
                    } else {
                        format!("{}–{}", r.start, r.end)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            s.push_str(&format!("| {} | {} |\n", md_cell(&l.lesson_title), pages));
        }
        s.push('\n');
    }

    s.push_str("## Course overlaps\n\n");
    for o in &a.course_overlaps {
        let terms: Vec<String> = o
            .reasons
            .iter()
            .map(overlap_reason_text)
            .take(5)
            .collect();
        s.push_str(&format!(
            "- **{}** ↔ **{}** — score {} ({})\n",
            md_cell(&o.course_a_title),
            md_cell(&o.course_b_title),
            o.score,
            terms.join(", ")
        ));
    }
    s.push('\n');

    s.push_str("## Top lesson matches\n\n");
    s.push_str("| Score | Lesson A | Lesson B |\n| :--- | :--- | :--- |\n");
    for o in a.lesson_overlaps.iter().take(20) {
        s.push_str(&format!(
            "| {} | {} — {} | {} — {} |\n",
            o.score,
            md_cell(&o.course_a_title),
            md_cell(&o.lesson_a_title),
            md_cell(&o.course_b_title),
            md_cell(&o.lesson_b_title)
        ));
    }
    s.push('\n');

    if !a.concept_edges.is_empty() {
        s.push_str("## Concept prerequisite path (origin tier1)\n\n");
        for edge in &a.concept_edges {
            s.push_str(&format!(
                "- `{}` → `{}` — {}\n",
                edge.from,
                edge.to,
                md_cell(&edge.evidence)
            ));
        }
        s.push('\n');
    }

    let guessed: Vec<_> = a
        .courses
        .iter()
        .filter(|c| c.inferred_level.is_some() || !c.level_hints.is_empty())
        .collect();
    if !guessed.is_empty() {
        s.push_str("## Level guesses (unverified)\n\n");
        for c in guessed {
            s.push_str(&format!(
                "- **{}** — title level {}, hints [{}], inferred {} (confidence {})\n",
                md_cell(&c.title),
                c.cefr_level.as_deref().unwrap_or("—"),
                c.level_hints.join(", "),
                c.inferred_level.as_deref().unwrap_or("—"),
                c.inferred_level_score
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "—".to_string())
            ));
        }
        s.push('\n');
    }

    let with_udc: Vec<_> = a
        .courses
        .iter()
        .filter(|c| c.udc_assignment.is_some())
        .collect();
    if !with_udc.is_empty() {
        s.push_str("## UDC assignment (lowest-priority guess: origin tier1)\n\n");
        for c in with_udc {
            let u = c.udc_assignment.as_ref().unwrap();
            s.push_str(&format!(
                "- **{}** → `{}` {} (origin `{}`)\n",
                md_cell(&c.title),
                u.code,
                u.label,
                u.origin
            ));
        }
        s.push('\n');
    }

    s.push_str("---\n\n");
    s.push_str(&format!(
        "Source data: `state/library-analysis.json` (schema v{}) · `state/analysis-text-cache.json` · tier rules: `docs/ANALYSIS_TIERS.md`\n",
        a.schema_version
    ));

    s
}

/// Compute candidate overlaps between every pair of courses (unordered, no self-pairs).
pub fn compute_overlaps(entries: &[CourseCatalogEntry]) -> Vec<CourseOverlap> {
    let total_courses = entries.len();
    if total_courses < 2 {
        return Vec::new();
    }

    // Document frequency: in how many distinct courses does each term appear?
    // Rarer shared terms are more meaningful than words found in every course.
    let mut df: HashMap<String, usize> = HashMap::new();
    for e in entries {
        let unique: HashSet<&str> = e.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *df.entry(t.to_string()).or_insert(0) += 1;
        }
    }

    let mut out = Vec::new();

    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            let mut reasons = Vec::new();
            let mut score = 0u32;

            if let Some(prefix) = shared_udc_prefix(&a.udc_code, &b.udc_code) {
                score += prefix.chars().filter(|c| c.is_ascii_digit()).count() as u32 * 10;
                reasons.push(OverlapReason::SharedUdcBranch(prefix));
            }

            let a_concepts: HashSet<String> = a.concepts.iter().cloned().collect();
            for c in &b.concepts {
                let tag = c.clone();
                if a_concepts.contains(&tag) {
                    score += 30;
                    reasons.push(OverlapReason::SharedConcept(tag));
                }
            }

            let a_terms: HashSet<&str> = a.terms.iter().map(|s| s.as_str()).collect();
            let b_terms: HashSet<&str> = b.terms.iter().map(|s| s.as_str()).collect();

            // IDF-style weight: rare terms count more; a term in every course is ignored
            // (except in a 2-course catalogue, where every shared term is "universal").
            let weight_of = |t: &str| -> u32 {
                if total_courses <= 2 {
                    return 5;
                }
                let freq = df.get(t).copied().unwrap_or(1);
                if freq >= total_courses {
                    0
                } else {
                    (((total_courses as f64) / (freq as f64)).ln() * 10.0).round() as u32
                }
            };

            let mut scored_terms: Vec<(u32, String)> = b_terms
                .intersection(&a_terms)
                .filter_map(|t| {
                    let weight = weight_of(t);
                    (weight > 0).then(|| (weight, (*t).to_string()))
                })
                .collect();
            scored_terms.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.cmp(&y.1)));

            // Weighted Jaccard similarity of the two term sets: shared weight / union weight.
            let shared_weight: u32 = scored_terms.iter().map(|(w, _)| *w).sum();
            let union_weight: u32 = a_terms.union(&b_terms).map(|t| weight_of(t)).sum();
            if union_weight > 0 {
                let similarity = shared_weight as f64 / union_weight as f64;
                score += (similarity * 100.0).round() as u32;
            }
            for (_, t) in scored_terms.into_iter().take(MAX_EMITTED_TERM_REASONS) {
                reasons.push(OverlapReason::SharedTerm(t));
            }

            // Drop pairs whose only shared terms are too weak to round above zero.
            if !reasons.is_empty() && score > 0 {
                out.push(CourseOverlap {
                    course_a_id: a.course_id.clone(),
                    course_a_title: a.title.clone(),
                    course_b_id: b.course_id.clone(),
                    course_b_title: b.title.clone(),
                    reasons,
                    score,
                    origin: "tier1".to_string(),
                });
            }
        }
    }

    out.sort_by(|x, y| {
        y.score
            .cmp(&x.score)
            .then_with(|| x.course_a_id.cmp(&y.course_a_id))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fresh per-test scratch directory under the OS temp dir.
    fn temp_dir(name: &str) -> std::path::PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_analysis_test_{}_{}_{}_{}",
            name,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Build a minimal `CourseCatalogEntry`: terms come from the title + lesson titles.
    fn entry(
        id: &str,
        title: &str,
        udc: &str,
        concepts: &[&str],
        lessons: &[&str],
    ) -> CourseCatalogEntry {
        let mut terms = title_tokens(title);
        for l in lessons {
            terms.extend(title_tokens(l));
        }
        CourseCatalogEntry {
            course_id: id.to_string(),
            title: title.to_string(),
            subject: String::new(),
            source_platform: String::new(),
            source_host: String::new(),
            udc_code: udc.to_string(),
            udc_label: String::new(),
            concepts: concepts.iter().map(|s| s.to_string()).collect(),
            lesson_titles: lessons.iter().map(|s| s.to_string()).collect(),
            terms: terms.into_iter().collect(),
            term_weights: HashMap::new(),
            vocab_estimate: None,
            core_lesson_count: lessons
                .iter()
                .filter(|t| classify_lesson_role(t) == "core")
                .count(),
            outro_text: String::new(),
            base_language_primer_signal: false,
        }
    }

    /// Build a minimal `LessonCatalogEntry` with the given terms.
    fn lesson(
        course_id: &str,
        lesson_id: &str,
        lesson_title: &str,
        terms: &[&str],
    ) -> LessonCatalogEntry {
        LessonCatalogEntry {
            course_id: course_id.to_string(),
            course_title: course_id.to_string(),
            source_host: String::new(),
            module_id: "m".to_string(),
            module_title: "Module".to_string(),
            lesson_id: lesson_id.to_string(),
            lesson_title: lesson_title.to_string(),
            role: "core".to_string(),
            concepts: Vec::new(),
            terms: terms.iter().map(|s| s.to_string()).collect(),
            headline_terms: Vec::new(),
            term_weights: HashMap::new(),
            clips: Vec::new(),
            headline_text: String::new(),
            content_hash: String::new(),
            text: String::new(),
            source_fingerprint: String::new(),
        }
    }

    #[test]
    fn shared_concept_and_udc_branch_produce_an_overlap() {
        let a = entry("german-a1", "German A1", "811.112.2", &["de:grammar:noun-gender"], &["Noun gender"]);
        let b = entry("german-a2", "German A2", "811.112.2", &["de:grammar:noun-gender"], &["Review"]);
        let overlaps = compute_overlaps(&[a, b]);
        assert_eq!(overlaps.len(), 1);
        assert!(overlaps[0]
            .reasons
            .iter()
            .any(|r| matches!(r, OverlapReason::SharedConcept(_))));
        assert!(overlaps[0]
            .reasons
            .iter()
            .any(|r| matches!(r, OverlapReason::SharedUdcBranch(_))));
    }

    #[test]
    fn shared_title_term_only_still_produces_an_overlap() {
        let a = entry("a", "German noun gender", "", &[], &[]);
        let b = entry("b", "German cases", "", &[], &[]);
        let overlaps = compute_overlaps(&[a, b]);
        assert_eq!(overlaps.len(), 1);
        assert!(overlaps[0]
            .reasons
            .iter()
            .any(|r| matches!(r, OverlapReason::SharedTerm(_))));
    }

    #[test]
    fn unrelated_courses_have_no_overlap() {
        let a = entry("german", "German grammar", "811.112.2", &["de:grammar"], &["Nouns"]);
        let b = entry("wood", "Woodworking joinery", "674", &["wood:joinery"], &["Dovetails"]);
        let overlaps = compute_overlaps(&[a, b]);
        assert!(overlaps.is_empty());
    }

    #[test]
    fn universal_term_is_ignored_in_larger_catalog_and_rare_term_counts() {
        // "german" appears in all three courses -> universal, ignored.
        let a = entry("a", "german accusative", "", &[], &[]);
        let b = entry("b", "german accusative drill", "", &[], &[]);
        let c = entry("c", "german verbs", "", &[], &[]);
        let overlaps = compute_overlaps(&[a, b, c]);
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].course_a_id, "a");
        assert_eq!(overlaps[0].course_b_id, "b");
        assert!(overlaps[0]
            .reasons
            .iter()
            .any(|r| matches!(r, OverlapReason::SharedTerm(t) if t == "accusative")));
        assert!(!overlaps[0]
            .reasons
            .iter()
            .any(|r| matches!(r, OverlapReason::SharedTerm(t) if t == "german")));
    }

    #[test]
    fn tokens_split_digit_letter_runs_and_drop_pure_numbers() {
        let tokens = tokens_from("101SpeedyGerman 2026 begrüßen");
        assert!(tokens.contains("speedygerman"));
        assert!(!tokens.contains("101speedygerman"));
        assert!(!tokens.contains("2026"));
        assert!(tokens.contains("begrüßen"));
    }

    #[test]
    fn lesson_overlaps_match_shared_terms_across_courses_only() {
        let a = lesson("a", "l1", "Noun gender", &["noun", "gender", "akkusativ"]);
        let b = lesson("b", "l1", "Noun gender", &["noun", "gender", "akkusativ"]);
        let c = lesson("a", "l2", "Verbs", &["verb", "tense"]);
        let overlaps = compute_lesson_overlaps(&[a, b, c]);
        assert_eq!(overlaps.len(), 1);
        assert_eq!(overlaps[0].course_a_id, "a");
        assert_eq!(overlaps[0].lesson_a_id, "l1");
        assert_eq!(overlaps[0].course_b_id, "b");
        assert!(overlaps[0].score > 0);
    }

    #[test]
    fn series_detect_by_host_and_order_by_cefr() {
        let mut a1 = entry("a1", "SpeedyGerman A1 Course", "", &[], &[]);
        a1.source_host = "germanyfastlane.com".to_string();
        let mut a2 = entry("a2", "SpeedyGerman A2 Course", "", &[], &[]);
        a2.source_host = "germanyfastlane.com".to_string();
        let mut b1 = entry("b1", "SpeedyGerman B1 Course", "", &[], &[]);
        b1.source_host = "germanyfastlane.com".to_string();
        let mut gf = entry("gf", "German Foundations", "", &[], &[]);
        gf.source_host = "learn.germanwithlaura.com".to_string();

        let series = detect_series(&[b1, gf, a1, a2]);
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].ordered_by, "cefr");
        assert_eq!(series[0].course_ids, vec!["a1", "a2", "b1"]);
    }

    #[test]
    fn series_orders_numbered_courses() {
        let mut f1 = entry("gf", "German Foundations", "", &[], &[]);
        f1.source_host = "learn.germanwithlaura.com".to_string();
        let mut f2 = entry("gf2", "German Foundations 2", "", &[], &[]);
        f2.source_host = "learn.germanwithlaura.com".to_string();

        let series = detect_series(&[f2, f1]);
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].ordered_by, "number");
        assert_eq!(series[0].course_ids, vec!["gf", "gf2"]);
    }

    #[test]
    fn series_groups_by_source_and_udc_not_just_source() {
        // Same host, different subject UDC -> separate (each stays a single-course group).
        let mut piano = entry("piano", "Piano Course", "786.2", &[], &[]);
        piano.source_host = "musicschool.com".to_string();
        let mut guitar = entry("guitar", "Guitar Course", "787.87", &[], &[]);
        guitar.source_host = "musicschool.com".to_string();
        assert!(detect_series(&[piano, guitar]).is_empty());

        // Same host + same subject UDC -> grouped.
        let mut a1 = entry("a1", "German A1", "811.112.2", &[], &[]);
        a1.source_host = "german.com".to_string();
        let mut a2 = entry("a2", "German A2", "811.112.2", &[], &[]);
        a2.source_host = "german.com".to_string();
        let series = detect_series(&[a1, a2]);
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].key, "german.com::811.112.2");
        assert_eq!(series[0].course_ids, vec!["a1", "a2"]);
    }

    #[test]
    fn urls_are_stripped_before_tokenizing() {
        let cleaned = strip_urls("See https://embed-cloudfront.wistia.com/deliveries/abc.m3u8 for elephant");
        let tokens = tokens_from(&cleaned);
        assert!(tokens.contains("elephant"));
        assert!(!tokens.contains("cloudfront"));
        assert!(!tokens.contains("wistia"));
    }

    #[test]
    fn build_catalog_collects_lesson_quiz_and_concept_terms() {
        let dir = temp_dir("catalog");
        let course_dir = dir.join("courses").join("german-a1");
        let lesson_dir = course_dir.join("01_Noun_Gender").join("01_Why_Gender");
        std::fs::create_dir_all(lesson_dir.join("quiz_01")).unwrap();

        std::fs::write(
            course_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","modules":[{"id":"01_Noun_Gender","title":"Noun Gender","lessons":[{"id":"01_Why_Gender","title":"Why Noun Gender","assets":[{"type":"pdf","file":"assets/missing_workbook.pdf","status":"pending"}]}]}]}"#,
        )
        .unwrap();
        std::fs::write(lesson_dir.join("lesson.md"), "# Notes\nWhich word is neutrum?\n").unwrap();
        std::fs::write(
            lesson_dir.join("quiz_01").join("quiz.json"),
            r#"{"schemaVersion":1,"meta":{"title":"Gender Quiz"},"questions":[{"id":"q1","question":"Choose the article for Tisch.","type":"radio","options":["der","die","das"],"correct":["das"],"concepts":["de:grammar:noun-gender"]}]}"#,
        )
        .unwrap();

        let entries = build_catalog(&dir).unwrap();
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        // lesson.md term
        assert!(e.terms.iter().any(|t| t == "neutrum"));
        // quiz question term (options like "der/die/das" are stopwords now)
        assert!(e.terms.iter().any(|t| t == "tisch"));
        // quiz concept merged into the course concept list
        assert!(e.concepts.iter().any(|c| c == "de:grammar:noun-gender"));

        // A missing/pending PDF's filename is still a term; the text must contain it too so
        // that a cache hit reproduces the term set exactly (title stemmed, body not).
        let (_, lessons, _) = build_catalogs(&dir).unwrap();
        let l = &lessons[0];
        assert!(l.terms.iter().any(|t| t == "workbook"));
        let body = l.text.strip_prefix(&l.lesson_title).unwrap_or(&l.text);
        let mut expected: HashSet<String> = title_tokens(&l.lesson_title);
        expected.extend(tokens_from(body));
        assert_eq!(expected, l.terms.iter().cloned().collect());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn text_cache_hits_when_fingerprint_matches_and_misses_when_a_file_changes() {
        let dir = temp_dir("cachehit");
        let course_dir = dir.join("courses").join("german-a1");
        let lesson_dir = course_dir.join("01_Module").join("01_Lesson");
        std::fs::create_dir_all(&lesson_dir).unwrap();
        std::fs::write(
            course_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","modules":[{"id":"01_Module","title":"Module","lessons":[{"id":"01_Lesson","title":"Lesson One"}]}]}"#,
        )
        .unwrap();
        std::fs::write(lesson_dir.join("lesson.md"), "# Notes\nalpha\n").unwrap();

        refresh_library_analysis(&dir).unwrap();
        let mut cache = load_text_cache(&dir).unwrap();
        assert_eq!(cache.schema_version, TEXT_CACHE_SCHEMA_VERSION);
        assert!(!cache.lessons[0].source_fingerprint.is_empty());

        // Tamper with the cached text: a cache hit must use it instead of re-reading the file.
        cache.lessons[0].text = "sentinel cache hit".to_string();
        std::fs::write(text_cache_path(&dir), serde_json::to_string(&cache).unwrap()).unwrap();
        let (_, lessons, _) = build_catalogs(&dir).unwrap();
        assert_eq!(lessons[0].text, "sentinel cache hit");

        // A changed source file changes the fingerprint -> cache miss -> re-read.
        std::fs::write(lesson_dir.join("lesson.md"), "# Notes\nbeta beta beta\n").unwrap();
        let (_, lessons, _) = build_catalogs(&dir).unwrap();
        assert!(lessons[0].text.contains("beta"));
        assert_ne!(lessons[0].text, "sentinel cache hit");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stemming_merges_singular_plural_and_boilerplate_is_filtered() {
        // Titles are stemmed (English plural)…
        let t = title_tokens("Noun Genders and Articles");
        assert!(t.contains("gender"));
        assert!(t.contains("article"));
        // …but body text is not (a German singular ending in `-s` must survive).
        let body = tokens_from("das Haus und die Häuser");
        assert!(body.contains("haus"));
        assert!(!body.contains("hau"));
        let b = tokens_from("Speaking Practice 1");
        assert!(!b.contains("practice"));
        assert!(!b.contains("speaking"));
    }

    #[test]
    fn user_sorted_series_are_never_overwritten_by_machine() {
        let machine = vec![CourseSeries {
            key: "host".to_string(),
            label: "machine".to_string(),
            ordered_by: "cefr".to_string(),
            course_ids: vec!["a1".to_string(), "a2".to_string()],
            origin: "tier1".to_string(),
        }];
        let user = vec![CourseSeries {
            key: "host".to_string(),
            label: "my label".to_string(),
            ordered_by: "user".to_string(),
            course_ids: vec!["a2".to_string(), "a1".to_string()],
            origin: "user".to_string(),
        }];
        let merged = merge_series(&machine, &user, 1);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].course_ids, vec!["a2".to_string(), "a1".to_string()]);
        assert_eq!(merged[0].origin, "user");
        assert_eq!(merged[0].ordered_by, "user");
    }

    #[test]
    fn higher_tier_machine_sorting_is_not_overwritten_by_lower_tier() {
        // Existing tier2 (embeddings: authoritative). Tier1 (deterministic) must not override it.
        let existing = vec![CourseSeries {
            key: "host".to_string(),
            label: "tier2 result".to_string(),
            ordered_by: "tier2".to_string(),
            course_ids: vec!["b".to_string(), "a".to_string()],
            origin: "tier2".to_string(),
        }];
        let machine_tier1 = vec![CourseSeries {
            key: "host".to_string(),
            label: "tier1 result".to_string(),
            ordered_by: "cefr".to_string(),
            course_ids: vec!["a".to_string(), "b".to_string()],
            origin: "tier1".to_string(),
        }];
        let merged = merge_series(&machine_tier1, &existing, 1);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, "tier2");
        assert_eq!(merged[0].course_ids, vec!["b".to_string(), "a".to_string()]);

        // A tier2 producer may override an existing tier1 record.
        let mut existing_tier1 = existing.clone();
        existing_tier1[0].origin = "tier1".to_string();
        let machine_tier2 = vec![CourseSeries {
            key: "host".to_string(),
            label: "tier2 result".to_string(),
            ordered_by: "tier2".to_string(),
            course_ids: vec!["a".to_string(), "b".to_string()],
            origin: "tier2".to_string(),
        }];
        let merged = merge_series(&machine_tier2, &existing_tier1, 2);
        assert_eq!(merged[0].origin, "tier2");
    }

    #[test]
    fn origin_precedence_table_is_user_tier3_tier2_tier1() {
        // The one place that assigns meaning to origin strings: keep this order pinned.
        assert!(origin_rank("user") > origin_rank("tier3"));
        assert!(origin_rank("tier3") > origin_rank("tier2"));
        assert!(origin_rank("tier2") > origin_rank("tier1"));
        assert_eq!(origin_rank("native"), origin_rank("user")); // same top band
        assert_eq!(origin_rank("machine"), origin_rank("tier1")); // legacy alias
        assert_eq!(origin_rank("USER"), origin_rank("user")); // case-insensitive
        assert_eq!(origin_rank("nonsense"), 0); // unknown is weakest
    }

    #[test]
    fn native_is_user_priority_and_warns_before_a_user_edit() {
        assert!(origin_rank("native") > origin_rank("tier1"));
        assert!(user_edit_needs_warning("native"));
        assert!(!user_edit_needs_warning("user"));
        assert!(!user_edit_needs_warning("tier1"));
        assert!(is_native_source_platform("anamnesis"));
        assert!(is_native_source_platform("NATIVE"));
        assert!(!is_native_source_platform("thinkific"));
    }

    #[test]
    fn native_series_is_not_overwritten_by_tier1() {
        let existing = vec![CourseSeries {
            key: "host".to_string(),
            label: "native order".to_string(),
            ordered_by: "native".to_string(),
            course_ids: vec!["b".to_string(), "a".to_string()],
            origin: "native".to_string(),
        }];
        let machine_tier1 = vec![CourseSeries {
            key: "host".to_string(),
            label: "tier1 result".to_string(),
            ordered_by: "cefr".to_string(),
            course_ids: vec!["a".to_string(), "b".to_string()],
            origin: "tier1".to_string(),
        }];
        let merged = merge_series(&machine_tier1, &existing, 1);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, "native");
        assert_eq!(merged[0].course_ids, vec!["b".to_string(), "a".to_string()]);
    }

    #[test]
    fn refresh_writes_analysis_and_preserves_user_series() {
        let dir = temp_dir("refresh");
        for (id, title) in [("g1", "German One"), ("g2", "German Two")] {
            let cd = dir.join("courses").join(id);
            std::fs::create_dir_all(&cd).unwrap();
            std::fs::write(
                cd.join("course.json"),
                format!(
                    r#"{{"schemaVersion":1,"id":"{}","title":"{}","sourceUrl":"https://example.com/courses/{}","modules":[]}}"#,
                    id, title, id
                ),
            )
            .unwrap();
        }

        let first = refresh_library_analysis(&dir).unwrap();
        assert!(library_analysis_path(&dir).is_file());
        assert_eq!(first.series.len(), 1);
        assert_eq!(first.series[0].origin, "tier1");

        // Simulate a user edit: reverse the order and mark the series as user-owned.
        let mut edited = load_library_analysis(&dir).unwrap();
        edited.series[0].course_ids.reverse();
        edited.series[0].origin = "user".to_string();
        edited.series[0].ordered_by = "user".to_string();
        std::fs::write(
            library_analysis_path(&dir),
            serde_json::to_string_pretty(&edited).unwrap(),
        )
        .unwrap();

        let refreshed = refresh_library_analysis(&dir).unwrap();
        assert_eq!(refreshed.series[0].origin, "user");
        assert_eq!(refreshed.series[0].ordered_by, "user");
        assert_eq!(
            refreshed.series[0].course_ids,
            vec!["g2".to_string(), "g1".to_string()]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_refuses_to_overwrite_unreadable_existing_analysis() {
        let dir = temp_dir("malformed");
        for (id, title) in [("g1", "German One"), ("g2", "German Two")] {
            let cd = dir.join("courses").join(id);
            std::fs::create_dir_all(&cd).unwrap();
            std::fs::write(
                cd.join("course.json"),
                format!(
                    r#"{{"schemaVersion":1,"id":"{}","title":"{}","sourceUrl":"https://example.com/courses/{}","modules":[]}}"#,
                    id, title, id
                ),
            )
            .unwrap();
        }
        std::fs::create_dir_all(dir.join("state")).unwrap();
        let malformed = "{ this is not valid json";
        std::fs::write(library_analysis_path(&dir), malformed).unwrap();

        let err = refresh_library_analysis(&dir).unwrap_err();
        assert!(err.contains("Refusing"), "unexpected error: {err}");

        // The hand-edited file must be left untouched.
        assert_eq!(
            std::fs::read_to_string(library_analysis_path(&dir)).unwrap(),
            malformed
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn level_inference_picks_the_known_level_with_the_most_similar_terms() {
        let a1 = entry("k1", "SpeedyGerman A1", "", &[], &["noun gender"]);
        let b1 = entry("k2", "SpeedyGerman B1", "", &[], &["subjunctive"]);
        let unknown = entry("u", "German Grammar", "", &[], &["noun gender"]);
        let guesses = infer_levels(&[a1, b1, unknown]);
        assert!(guesses[0].is_none());
        assert!(guesses[1].is_none());
        assert_eq!(
            guesses[2].as_ref().map(|(l, _)| l.as_str()),
            Some("A1")
        );
    }

    #[test]
    fn udc_assignment_priority_is_user_then_course_then_tier1() {
        let mut e = entry("c1", "SpeedyGerman A1 Course", "", &[], &[]);
        let tier1 = resolve_udc_assignment(&e, &HashMap::new()).unwrap();
        assert_eq!(tier1.origin, "tier1");
        assert_eq!(tier1.code, "811.112.2");

        e.udc_code = "430".to_string();
        e.udc_label = "German".to_string();
        assert_eq!(
            resolve_udc_assignment(&e, &HashMap::new()).unwrap().origin,
            "course.json"
        );

        // A native course's own classification is origin "native" (user-level band).
        e.source_platform = "anamnesis".to_string();
        assert_eq!(
            resolve_udc_assignment(&e, &HashMap::new()).unwrap().origin,
            "native"
        );
        e.source_platform = String::new();

        let mut overrides = HashMap::new();
        overrides.insert(
            "c1".to_string(),
            crate::classification::UdcClassification {
                system: "udc".to_string(),
                code: "900".to_string(),
                label: "History".to_string(),
                relations: vec![],
            },
        );
        let u = resolve_udc_assignment(&e, &overrides).unwrap();
        assert_eq!(u.origin, "user");
        assert_eq!(u.code, "900");
    }

    #[test]
    fn topic_index_inverts_lesson_keywords() {
        let lessons = vec![
            lesson("c1", "l1", "Noun gender", &["noun", "gender"]),
            lesson("c2", "l2", "Noun gender", &["noun", "gender"]),
        ];
        let kws = vec![
            vec!["noun".to_string(), "gender".to_string()],
            vec!["noun".to_string(), "gender".to_string()],
        ];
        let idx = build_topic_index(&lessons, &kws);
        assert_eq!(idx.len(), 2);
        assert_eq!(idx[0].term, "gender");
        assert_eq!(idx[0].lessons.len(), 2);
        assert_eq!(idx[0].lessons[0].lesson_title, "Noun gender");
    }

    #[test]
    fn topic_index_keeps_same_lesson_id_in_different_modules() {
        // a1 repeats a lesson id across two modules; both must stay in the index.
        let mut a = lesson("c1", "l1", "Lesson", &["noun", "gender"]);
        a.module_id = "m1".to_string();
        let mut b = lesson("c1", "l1", "Lesson", &["noun", "gender"]);
        b.module_id = "m2".to_string();
        let kws = vec![
            vec!["noun".to_string(), "gender".to_string()],
            vec!["noun".to_string(), "gender".to_string()],
        ];
        let idx = build_topic_index(&[a, b], &kws);
        let noun = idx.iter().find(|t| t.term == "noun").unwrap();
        assert_eq!(noun.lessons.len(), 2);
        assert_ne!(noun.lessons[0].module_id, noun.lessons[1].module_id);
    }

    #[test]
    fn term_df_counts_courses_and_lessons() {
        let a = entry("c1", "Noun gender", "", &[], &["noun gender"]);
        let b = entry("c2", "Noun gender", "", &[], &["noun gender"]);
        let ls = vec![
            lesson("c1", "l1", "Noun gender", &["noun", "gender"]),
            lesson("c2", "l2", "Noun", &["noun"]),
        ];
        let df = compute_term_df(&[a, b], &ls);
        assert_eq!(df.course_count, 2);
        assert_eq!(df.lesson_count, 2);
        assert_eq!(df.lesson.get("noun"), Some(&2));
        assert_eq!(df.lesson.get("gender"), Some(&1));
        assert_eq!(df.origin, "tier1");
    }

    #[test]
    fn candidate_pairs_keep_the_lexical_neighbours() {
        let l1 = lesson("c1", "l1", "Noun gender", &["noun", "gender", "article"]);
        let l2 = lesson("c2", "l2", "Noun gender", &["noun", "gender", "article"]);
        let l3 = lesson("c3", "l3", "World war", &["war", "history"]);
        let pairs = compute_candidate_pairs(&[l1, l2, l3]);
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].score, 100);
        assert!(!pairs[0].same_course);
        assert!(pairs[0].shared_terms.iter().any(|t| t == "gender"));
        assert_eq!(pairs[0].origin, "tier1");
    }

    #[test]
    fn higher_tier_series_prevents_duplicate_machine_series_when_udc_changes() {
        // User hand-sorted g1/g2 when unclassified (`site.com::`). After UDC is assigned,
        // Tier 1 emits `site.com::811.112.2` for the same courses — merge_series must keep
        // the user's record verbatim and not emit a duplicate machine series for g1/g2.
        let user_series = vec![CourseSeries {
            key: "site.com::".to_string(),
            label: "My German Path".to_string(),
            ordered_by: "user".to_string(),
            course_ids: vec!["g2".to_string(), "g1".to_string()],
            origin: "user".to_string(),
        }];
        let machine_after_udc = vec![CourseSeries {
            key: "site.com::811.112.2".to_string(),
            label: "site.com::811.112.2".to_string(),
            ordered_by: "unknown".to_string(),
            course_ids: vec!["g1".to_string(), "g2".to_string()],
            origin: "tier1".to_string(),
        }];
        let merged = merge_series(&machine_after_udc, &user_series, origin_rank("tier1"));
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, "user");
        assert_eq!(merged[0].course_ids, vec!["g2", "g1"]);
    }

    #[test]
    fn multibyte_short_words_and_lone_version_numbers_do_not_misfire() {
        // 3-character umlaut token ending in 's' ("öls" = 3 chars, 4 UTF-8 bytes) must not
        // be stemmed down to 2 chars and dropped.
        let toks = title_tokens("Öls und Gas");
        assert!(toks.contains("öls"));

        // A lone version number on an unmatching stem ("Blender 4 Intro" + "Blender Modeling")
        // or a 4-digit year ("Tax Guide 2026" + "Tax Guide") must not force `"number"` order.
        let mut b4 = entry("b4", "Blender 4 Intro", "004.9", &[], &[]);
        b4.source_host = "school.example".to_string();
        let mut bm = entry("bm", "Blender Modeling", "004.9", &[], &[]);
        bm.source_host = "school.example".to_string();
        let s = detect_series(&[b4, bm]);
        assert_eq!(s[0].ordered_by, "unknown");

        let mut t1 = entry("t1", "Tax Guide", "336.2", &[], &[]);
        t1.source_host = "tax.example".to_string();
        let mut t2 = entry("t2", "Tax Guide 2026", "336.2", &[], &[]);
        t2.source_host = "tax.example".to_string();
        let s_year = detect_series(&[t2, t1]);
        assert_eq!(s_year[0].ordered_by, "unknown");
    }

    #[test]
    fn bigrams_and_headline_boost_surface_topic_pair_over_long_transcript_noise() {
        let toks = title_tokens("What is Noun Genders and Word Order?");
        assert!(toks.contains("noun gender"));
        assert!(toks.contains("word order"));

        // Lesson A ("What is noun gender?") has a long noisy body; Lesson B ("Noun Genders and Articles")
        // shares the headline bigram + concept; Lesson C is a short meta wrapper sharing one body word.
        let mut a = lesson("gf", "l1", "What is noun gender?", &["noun", "gender", "noun gender", "apple", "banana", "carrot", "desk", "eagle", "forest", "guitar", "hotel", "island", "jacket"]);
        a.headline_terms = vec!["noun".into(), "gender".into(), "noun gender".into()];
        let mut b = lesson("a1", "l2", "Noun Genders and Articles", &["noun", "gender", "article", "noun gender"]);
        b.headline_terms = vec!["noun".into(), "gender".into(), "article".into(), "noun gender".into()];
        let mut meta = lesson("a1", "l0", "Welcome to A1", &["apple"]);
        meta.role = "meta".into();

        let overlaps = compute_lesson_overlaps(&[a, b, meta]);
        assert!(!overlaps.is_empty());
        assert_eq!(overlaps[0].lesson_a_id, "l1");
        assert_eq!(overlaps[0].lesson_b_id, "l2");
        assert!(overlaps[0].score > 30);
    }

    #[test]
    fn concept_edges_reduce_transitively_and_never_overwrite_higher_tier_edges() {
        // Two courses both teach noun-gender -> nominative -> accusative in that order.
        let mut c1_l1 = lesson("c1", "1", "Noun Gender", &["gender"]);
        c1_l1.concepts = vec!["de:grammar:noun-gender".into()];
        let mut c1_l2 = lesson("c1", "2", "Nominative", &["nominative"]);
        c1_l2.concepts = vec!["de:grammar:nominative".into()];
        let mut c1_l3 = lesson("c1", "3", "Accusative", &["accusative"]);
        c1_l3.concepts = vec!["de:grammar:accusative".into()];

        let mut c2_l1 = lesson("c2", "1", "Gender", &["gender"]);
        c2_l1.concepts = vec!["de:grammar:noun-gender".into()];
        let mut c2_l2 = lesson("c2", "2", "Nominative", &["nominative"]);
        c2_l2.concepts = vec!["de:grammar:nominative".into()];
        let mut c2_l3 = lesson("c2", "3", "Accusative", &["accusative"]);
        c2_l3.concepts = vec!["de:grammar:accusative".into()];

        let edges = compute_concept_edges(
            &[c1_l1, c1_l2, c1_l3, c2_l1, c2_l2, c2_l3],
            &[],
        );
        // Transitively reduced: gender -> nominative and nominative -> accusative,
        // without the redundant shortcut gender -> accusative.
        assert_eq!(edges.len(), 2);
        assert!(edges.iter().any(|e| e.from == "de:grammar:noun-gender" && e.to == "de:grammar:nominative"));
        assert!(edges.iter().any(|e| e.from == "de:grammar:nominative" && e.to == "de:grammar:accusative"));

        // Higher-ranked `user` or `tier3` edge must never be overwritten by `tier1`.
        let user_edge = ConceptEdge {
            from: "de:grammar:noun-gender".into(),
            to: "de:grammar:nominative".into(),
            kind: "prerequisite".into(),
            supporting_courses: vec!["hand-curated".into()],
            evidence: "Confirmed by learner".into(),
            origin: "user".into(),
        };
        let merged = merge_concept_edges(&edges, &[user_edge], origin_rank("tier1"));
        let kept = merged
            .iter()
            .find(|e| e.from == "de:grammar:noun-gender" && e.to == "de:grammar:nominative")
            .unwrap();
        assert_eq!(kept.origin, "user");
        assert_eq!(kept.evidence, "Confirmed by learner");
    }

    #[test]
    fn vtt_captions_extract_timestamped_media_clips_into_text_cache() {
        let dir = temp_dir("vtt_clips");
        let course_dir = dir.join("courses").join("german-a1");
        let lesson_dir = course_dir.join("01_Module").join("01_Gender");
        std::fs::create_dir_all(&lesson_dir).unwrap();
        std::fs::write(
            course_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","modules":[{"id":"01_Module","title":"Noun Gender","lessons":[{"id":"01_Gender","title":"What is noun gender?","assets":[{"type":"video","file":"video.mp4","status":"archived"},{"type":"captions","file":"video.vtt","status":"archived"}]}]}]}"#,
        )
        .unwrap();
        std::fs::write(
            lesson_dir.join("video.vtt"),
            "WEBVTT\n\n1\n00:00:02.000 --> 00:00:09.500\nEvery German noun has grammatical gender: maskulin, feminin, or neutrum.\n",
        )
        .unwrap();

        let analysis = refresh_library_analysis(&dir).unwrap();
        let cache = load_text_cache(&dir).unwrap();
        assert_eq!(cache.lessons[0].clips.len(), 1);
        assert_eq!(cache.lessons[0].clips[0].asset, "video.mp4");
        assert_eq!(cache.lessons[0].clips[0].start, 2.0);
        // Language pack also tagged `de:grammar:noun-gender` on this German course!
        assert!(cache.lessons[0]
            .concepts
            .contains(&"de:grammar:noun-gender".to_string()));
        assert_eq!(analysis.schema_version, LIBRARY_ANALYSIS_SCHEMA_VERSION);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn primer_with_next_step_handoff_orders_first_and_infers_a1() {
        let dir = temp_dir("primer_handoff");

        // Course 1: Unlocking German Grammar (short beginner primer with explicit handoff link)
        let ugg_dir = dir.join("courses").join("unlocking-german-grammar");
        let ugg_intro = ugg_dir.join("01_Core_Concepts").join("01_Nouns");
        let ugg_outro = ugg_dir.join("03_Next_Step").join("01_Next_Step");
        std::fs::create_dir_all(&ugg_intro).unwrap();
        std::fs::create_dir_all(&ugg_outro).unwrap();
        std::fs::write(
            ugg_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"unlocking-german-grammar","title":"Unlocking German Grammar","sourceUrl":"https://learn.germanwithlaura.com/courses/unlocking-german-grammar","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"01_Core_Concepts","title":"Core Concepts","lessons":[{"id":"01_Nouns","title":"Determiners, Adjectives & Cases"}]},{"id":"03_Next_Step","title":"Next Step","lessons":[{"id":"01_Next_Step","title":"Next Step"}]}]}"#,
        )
        .unwrap();
        std::fs::write(
            ugg_intro.join("lesson.md"),
            "# Determiners, Adjectives & Cases\nEnglish overview of noun slots, determiners, adjectives, and cases.\n",
        )
        .unwrap();
        std::fs::write(
            ugg_outro.join("lesson.md"),
            "# Ready for the next step? [Click here to get started with German Foundations®](https://germanwithlaura.com/t2-german-foundations/)\n",
        )
        .unwrap();

        // Course 2: German Foundations (main multi-lesson course from same school)
        let gf_dir = dir.join("courses").join("german-foundations");
        let gf_l1 = gf_dir.join("01_Basics").join("01_Gender");
        let gf_l2 = gf_dir.join("10_Now_What").join("01_Continued");
        std::fs::create_dir_all(&gf_l1).unwrap();
        std::fs::create_dir_all(&gf_l2).unwrap();
        std::fs::write(
            gf_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-foundations","title":"German Foundations®","sourceUrl":"https://learn.germanwithlaura.com/courses/german-foundations","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"01_Basics","title":"Basics","lessons":[{"id":"01_Gender","title":"Noun Gender"}]},{"id":"10_Now_What","title":"Now What","lessons":[{"id":"01_Continued","title":"Continued learning"}]}]}"#,
        )
        .unwrap();
        std::fs::write(
            gf_l2.join("lesson.md"),
            "# Ready for German Foundations 2!\n[Go to german-foundations-2](https://germanwithlaura.com/german-foundations-2/)\n",
        )
        .unwrap();

        // Course 3: An A2 course sharing English grammar terms ("determiners", "adjectives", "cases")
        let a2_dir = dir.join("courses").join("speedygerman-a2");
        let a2_l1 = a2_dir.join("01_Declension").join("01_Adjectives");
        std::fs::create_dir_all(&a2_l1).unwrap();
        std::fs::write(
            a2_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"speedygerman-a2","title":"SpeedyGerman A2","sourceUrl":"https://germanyfastlane.com/a2","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"01_Declension","title":"Declension","lessons":[{"id":"01_Adjectives","title":"Determiners, Adjectives & Cases"}]}]}"#,
        )
        .unwrap();

        let analysis = refresh_library_analysis(&dir).unwrap();
        assert_eq!(analysis.series.len(), 1);
        assert_eq!(analysis.series[0].ordered_by, "handoff");
        assert_eq!(
            analysis.series[0].course_ids,
            vec!["unlocking-german-grammar", "german-foundations"]
        );

        let ugg = analysis
            .courses
            .iter()
            .find(|c| c.course_id == "unlocking-german-grammar")
            .unwrap();
        assert!(ugg.is_primer);
        assert_eq!(ugg.inferred_level.as_deref(), Some("A1"));
        assert_eq!(ugg.series_position, Some(1));
        assert_eq!(analysis.courses[0].course_id, "unlocking-german-grammar");

        // Ensure sequel mention (`german-foundations-2`) did NOT create a reverse edge back to `german-foundations`.
        let gf = analysis
            .courses
            .iter()
            .find(|c| c.course_id == "german-foundations")
            .unwrap();
        assert_eq!(gf.series_position, Some(2));

        let _ = std::fs::remove_dir_all(&dir);
    }

    struct MockEmbeddingProvider;
    impl crate::practice::EmbeddingProvider for MockEmbeddingProvider {
        fn model_id(&self) -> &str {
            "mock-e5-q8"
        }
        fn embed_texts(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
            Ok(texts
                .iter()
                .map(|t| {
                    let low = t.to_lowercase();
                    if low.contains("accusative") || low.contains("akkusativ") {
                        vec![1.0, 0.0, 0.0, 0.0]
                    } else {
                        vec![0.0, 1.0, 0.0, 0.0]
                    }
                })
                .collect())
        }
    }

    #[test]
    fn tier2_embedding_pass_caches_vectors_upgrades_overlaps_and_never_overwrites_higher_tiers() {
        let dir = temp_dir("tier2_fusion");
        for (cid, host, title, text) in [
            ("c1", "school-a.example", "German A", "Understanding the accusative object."),
            ("c2", "school-b.example", "German B", "Den Akkusativ richtig verwenden."),
        ] {
            let ldir = dir.join("courses").join(cid).join("01_M").join("01_L");
            std::fs::create_dir_all(&ldir).unwrap();
            std::fs::write(
                dir.join("courses").join(cid).join("course.json"),
                format!(
                    r#"{{"schemaVersion":1,"id":"{cid}","title":"{title}","sourceUrl":"https://{host}/{cid}","modules":[{{"id":"01_M","title":"Cases","lessons":[{{"id":"01_L","title":"Object Case"}}]}}]}}"#
                ),
            )
            .unwrap();
            std::fs::write(ldir.join("lesson.md"), text).unwrap();
        }

        // Seed a higher-ranked `user` overlap on (c1, c2) first -> Tier 2 must NOT overwrite it.
        let mut initial = refresh_library_analysis(&dir).unwrap();
        initial.lesson_overlaps = vec![LessonOverlap {
            course_a_id: "c1".into(),
            course_a_title: "German A".into(),
            module_a_id: "01_M".into(),
            lesson_a_id: "01_L".into(),
            lesson_a_title: "Object Case".into(),
            course_b_id: "c2".into(),
            course_b_title: "German B".into(),
            module_b_id: "01_M".into(),
            lesson_b_id: "01_L".into(),
            lesson_b_title: "Object Case".into(),
            reasons: vec![OverlapReason::SharedConcept("user-confirmed".into())],
            score: 88,
            origin: "user".into(),
        }];
        std::fs::write(
            library_analysis_path(&dir),
            serde_json::to_string_pretty(&initial).unwrap(),
        )
        .unwrap();

        let rep1 = run_tier2_embedding_pass(&dir, &MockEmbeddingProvider).unwrap();
        assert_eq!(rep1.newly_embedded, 2);
        assert_eq!(rep1.total_cached_vectors, 2);
        let after = load_library_analysis(&dir).unwrap();
        assert_eq!(after.lesson_overlaps[0].origin, "user");
        assert_eq!(after.lesson_overlaps[0].score, 88);

        // Second pass skips already-cached content hashes.
        let rep2 = run_tier2_embedding_pass(&dir, &MockEmbeddingProvider).unwrap();
        assert_eq!(rep2.newly_embedded, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_library_clips_finds_timestamped_vtt_cues_and_ocr_cached_pdfs() {
        let dir = temp_dir("clip_search");
        let ldir = dir.join("courses").join("german-a1").join("01_M").join("01_L");
        std::fs::create_dir_all(&ldir).unwrap();
        std::fs::write(
            dir.join("courses").join("german-a1").join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","modules":[{"id":"01_M","title":"Pronunciation","lessons":[{"id":"01_L","title":"Umlauts","assets":[{"type":"video","file":"video.mp4","status":"archived"},{"type":"pdf","file":"scan.pdf","status":"archived"}]}]}]}"#,
        )
        .unwrap();
        // Store a stub scanned PDF + matching sidecar OCR cache entry + generated VTT cache.
        let pdf_path = ldir.join("scan.pdf");
        std::fs::write(&pdf_path, b"stub-scan-bytes").unwrap();
        let pdf_hash = crate::practice::fast_file_sha256(&pdf_path).unwrap();
        crate::practice::save_cached_pdf_ocr(
            &dir,
            &pdf_hash,
            &[crate::practice::OcrPageRecord {
                page: 1,
                text: "Die Aussprache von Umlauten ist wichtig.".into(),
                origin: "tier2".into(),
            }],
        )
        .unwrap();
        crate::practice::save_generated_vtt(
            &dir,
            "german-a1",
            "01_M",
            "01_L",
            "WEBVTT\n\n00:01:12.000 --> 00:01:19.000\nHeute üben wir die Umlaute ä, ö und ü!\n",
        )
        .unwrap();

        refresh_library_analysis(&dir).unwrap();
        let cache = load_text_cache(&dir).unwrap();
        assert!(cache.lessons[0].text.contains("Aussprache"));
        assert_eq!(cache.lessons[0].clips.len(), 1);

        let hits = search_library_clips(&dir, "Umlaute", None, 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].kind, "video_clip");
        assert_eq!(hits[0].start_sec, Some(72.0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn audio_lessons_extract_vtt_media_clips_and_surface_in_clip_search() {
        let dir = temp_dir("audio_clips");
        let ldir = dir.join("courses").join("german-pod").join("01_M").join("01_L");
        std::fs::create_dir_all(&ldir).unwrap();
        std::fs::write(
            dir.join("courses").join("german-pod").join("course.json"),
            r#"{"schemaVersion":1,"id":"german-pod","title":"German Podcast","modules":[{"id":"01_M","title":"Listening","lessons":[{"id":"01_L","title":"At the Bakery","assets":[{"type":"audio","file":"audio.mp3","status":"archived"}]}]}]}"#,
        )
        .unwrap();
        std::fs::write(ldir.join("audio.mp3"), b"fake-mp3").unwrap();
        std::fs::write(
            ldir.join("audio.vtt"),
            "WEBVTT\n\n00:00:14.000 --> 00:00:21.000\nGuten Morgen! Zwei frische Brötchen bitte.\n",
        )
        .unwrap();

        refresh_library_analysis(&dir).unwrap();
        let cache = load_text_cache(&dir).unwrap();
        assert_eq!(cache.lessons[0].clips.len(), 1);
        assert_eq!(cache.lessons[0].clips[0].asset, "audio.mp3");

        let hits = search_library_clips(&dir, "Brötchen", None, 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].kind, "audio_clip");
        assert_eq!(hits[0].start_sec, Some(14.0));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn higher_tier_lesson_situations_are_never_overwritten_by_tier1() {
        let existing = vec![LessonSituationEntry {
            course_id: "de-a1".into(),
            module_id: "m1".into(),
            lesson_id: "l1".into(),
            level: Some("A1".into()),
            places: vec![crate::situations::PlaceAffinity {
                place_id: "market".into(),
                score: 99,
                matched_facets: vec!["transactional".into()],
                matched_cues: vec!["market".into()],
                origin: "user".into(),
            }],
            origin: "user".into(),
        }];
        let machine = vec![LessonSituationEntry {
            course_id: "de-a1".into(),
            module_id: "m1".into(),
            lesson_id: "l1".into(),
            level: Some("A1".into()),
            places: vec![crate::situations::PlaceAffinity {
                place_id: "grocery_store".into(),
                score: 40,
                matched_facets: vec!["transactional".into()],
                matched_cues: vec!["price".into()],
                origin: "tier1".into(),
            }],
            origin: "tier1".into(),
        }];
        let merged = merge_lesson_situations(&machine, &existing, origin_rank("tier1"));
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].origin, "user");
        assert_eq!(merged[0].places[0].place_id, "market");
    }

    #[test]
    fn tier1_refresh_preserves_higher_tier_lesson_overlaps_and_drops_deleted_lessons() {
        let dir = temp_dir("tier1_preserves_tier2_overlaps");
        for (id, title, body) in [
            ("c1", "German A", "Akkusativ direct object case den Mann"),
            ("c2", "German B", "Direct object accusative declension den Tisch"),
            ("c3", "German C", "Accusative endings direct object den Hund"),
        ] {
            let ldir = dir.join("courses").join(id).join("01_M").join("01_L");
            std::fs::create_dir_all(&ldir).unwrap();
            std::fs::write(ldir.join("lesson.md"), body).unwrap();
            std::fs::write(
                dir.join("courses").join(id).join("course.json"),
                serde_json::json!({
                    "schemaVersion": 1,
                    "id": id,
                    "title": title,
                    "modules": [{
                        "id": "01_M",
                        "title": "Cases",
                        "lessons": [{
                            "id": "01_L",
                            "title": "Object Case",
                            "assets": [{ "type": "notes", "file": "lesson.md" }]
                        }]
                    }]
                })
                .to_string(),
            )
            .unwrap();
        }

        let _ = refresh_library_analysis(&dir).unwrap();
        let _ = run_tier2_embedding_pass(&dir, &MockEmbeddingProvider).unwrap();

        let after_t2 = load_library_analysis(&dir).unwrap();
        assert!(
            after_t2.lesson_overlaps.iter().any(|o| o.origin == "tier2"),
            "expected at least one tier2 overlap after embedding pass"
        );

        // Delete c3 from disk, then run Tier 1 refresh again.
        let _ = std::fs::remove_dir_all(dir.join("courses").join("c3"));
        let after_t1 = refresh_library_analysis(&dir).unwrap();
        assert!(
            after_t1
                .lesson_overlaps
                .iter()
                .any(|o| o.origin == "tier2" && o.course_a_id != "c3" && o.course_b_id != "c3"),
            "Tier 1 refresh must preserve live tier2 lesson_overlaps"
        );
        assert!(
            after_t1
                .lesson_overlaps
                .iter()
                .all(|o| o.course_a_id != "c3" && o.course_b_id != "c3"),
            "deleted course overlaps must be pruned during refresh"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tier3_structuring_applies_edges_overlaps_levels_and_suppressions_without_overwriting_user_or_native()
    {
        let dir = temp_dir("tier3_structuring_provenance");
        for (id, title, mod_title, lesson_title, body) in [
            (
                "c1",
                "German Basics",
                "Cases",
                "Direct Objects",
                "The accusative case marks the direct object such as den Mann.",
            ),
            (
                "c2",
                "Everyday Deutsch",
                "Grammar",
                "Accusative Case",
                "Direct object declension uses den Mann and einen Tisch.",
            ),
            (
                "c3",
                "Speaking Studio",
                "Travel",
                "Train Ticket",
                "Direct object accusative ticket phrase den Tisch and eine Karte.",
            ),
        ] {
            let ldir = dir.join("courses").join(id).join("01_M").join("01_L");
            std::fs::create_dir_all(&ldir).unwrap();
            std::fs::write(ldir.join("lesson.md"), body).unwrap();
            std::fs::write(
                dir.join("courses").join(id).join("course.json"),
                serde_json::json!({
                    "schemaVersion": 1,
                    "id": id,
                    "title": title,
                    "classification": { "code": "811.112.2", "label": "German" },
                    "modules": [{
                        "id": "01_M",
                        "title": mod_title,
                        "lessons": [{
                            "id": "01_L",
                            "title": lesson_title,
                            "assets": [{ "type": "notes", "file": "lesson.md" }]
                        }]
                    }]
                })
                .to_string(),
            )
            .unwrap();
        }

        // Seed a protected user course level and a native concept edge.
        let mut initial = refresh_library_analysis(&dir).unwrap();
        if let Some(c2) = initial.courses.iter_mut().find(|c| c.course_id == "c2") {
            c2.inferred_level = Some("B1".to_string());
            c2.inferred_level_score = Some(100);
            c2.origin = "user".to_string();
        }
        initial.concept_edges.push(ConceptEdge {
            from: "de:grammar:noun-gender".to_string(),
            to: "de:grammar:accusative".to_string(),
            kind: "prerequisite".to_string(),
            supporting_courses: vec!["c1".to_string()],
            evidence: "Native author link".to_string(),
            origin: "native".to_string(),
        });
        write_atomic(
            &library_analysis_path(&dir),
            &serde_json::to_string_pretty(&initial).unwrap(),
        )
        .unwrap();

        let work = prepare_tier3_structuring_work(&dir, 12, 8).unwrap();
        assert!(!work.lesson_pairs.is_empty());
        assert!(
            work.courses.iter().any(|c| c.course_id == "c1"),
            "untitled tier1 course c1 must be included in Tier 3 work"
        );
        assert!(
            work.courses.iter().all(|c| c.course_id != "c2"),
            "user-leveled course c2 must be skipped by Tier 3 work"
        );

        let p1 = &work.lesson_pairs[0];
        let mut pair_decisions = vec![Tier3PairDecision {
            pair_id: p1.pair_id.clone(),
            relation: "prerequisite_a_to_b".to_string(),
            from_concept: Some("de:grammar:nominative".to_string()),
            to_concept: Some("de:grammar:accusative".to_string()),
            quote: "accusative case marks the direct object".to_string(),
        }];
        let suppressed_pair = work.lesson_pairs.get(1).cloned();
        if let Some(ref p2) = suppressed_pair {
            pair_decisions.push(Tier3PairDecision {
                pair_id: p2.pair_id.clone(),
                relation: "unrelated".to_string(),
                from_concept: None,
                to_concept: None,
                quote: "ticket phrase is unrelated to grammar intro".to_string(),
            });
        }
        let decisions = Tier3StructuringDecisions {
            pair_decisions,
            course_levels: vec![Tier3CourseLevelDecision {
                course_id: "c1".to_string(),
                level: "A1".to_string(),
                confidence: Some(86),
                is_primer: Some(true),
                quote: "accusative case marks the direct object".to_string(),
            }],
            cluster_titles: vec![],
        };

        let report = apply_tier3_structuring_decisions(&dir, &work, &decisions, "qwen-test").unwrap();
        assert!(report.proposed_edges_added >= 1);
        assert_eq!(report.courses_leveled, 1);

        // Tier 1 refresh must preserve Tier 3 course level, Tier 3 edges, native edges, user level,
        // and keep the suppressed pair suppressed.
        let after_t1 = refresh_library_analysis(&dir).unwrap();
        let c1 = after_t1.courses.iter().find(|c| c.course_id == "c1").unwrap();
        assert_eq!(c1.origin, "tier3");
        assert_eq!(c1.inferred_level.as_deref(), Some("A1"));
        assert!(c1.is_primer);
        assert_eq!(
            c1.level_signals.as_ref().and_then(|s| s.tier3_evidence.as_deref()),
            Some("accusative case marks the direct object")
        );
        let c2 = after_t1.courses.iter().find(|c| c.course_id == "c2").unwrap();
        assert_eq!(c2.origin, "user");
        assert_eq!(c2.inferred_level.as_deref(), Some("B1"));
        assert!(after_t1
            .concept_edges
            .iter()
            .any(|e| e.from == "de:grammar:noun-gender" && e.origin == "native"));
        assert!(after_t1
            .concept_edges
            .iter()
            .any(|e| e.from == "de:grammar:nominative" && e.origin == "tier3"));
        if let Some(p2) = suppressed_pair {
            let p2_key = {
                let a = (p2.course_a_id, p2.module_a_id, p2.lesson_a_id);
                let b = (p2.course_b_id, p2.module_b_id, p2.lesson_b_id);
                if a <= b { (a, b) } else { (b, a) }
            };
            assert!(
                after_t1.lesson_overlaps.iter().all(|o| lesson_pair_key(o) != p2_key),
                "Tier 1 refresh must not resurrect Tier 3 suppressed overlaps"
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn diy_mkg_confirm_reject_and_add_concept_edge_persists_and_guards_native() {
        let dir = temp_dir("diy_mkg_review");
        let ldir = dir.join("courses").join("c1").join("01_M").join("01_L");
        std::fs::create_dir_all(&ldir).unwrap();
        std::fs::write(ldir.join("lesson.md"), "Noun gender before accusative case.").unwrap();
        std::fs::write(
            dir.join("courses").join("c1").join("course.json"),
            serde_json::json!({
                "schemaVersion": 1,
                "id": "c1",
                "title": "Native German",
                "modules": [{
                    "id": "01_M",
                    "title": "Core",
                    "lessons": [{ "id": "01_L", "title": "Gender", "assets": [{ "type": "notes", "file": "lesson.md" }] }]
                }]
            })
            .to_string(),
        )
        .unwrap();

        let mut analysis = refresh_library_analysis(&dir).unwrap();
        analysis.concept_edges = vec![
            ConceptEdge {
                from: "de:grammar:noun-gender".to_string(),
                to: "de:grammar:accusative".to_string(),
                kind: "prerequisite".to_string(),
                supporting_courses: vec!["c1".to_string()],
                evidence: "Proposed by tier3".to_string(),
                origin: "tier3".to_string(),
            },
            ConceptEdge {
                from: "de:grammar:accusative".to_string(),
                to: "de:grammar:dative".to_string(),
                kind: "prerequisite".to_string(),
                supporting_courses: vec!["c1".to_string()],
                evidence: "Native link".to_string(),
                origin: "native".to_string(),
            },
        ];
        write_atomic(
            &library_analysis_path(&dir),
            &serde_json::to_string_pretty(&analysis).unwrap(),
        )
        .unwrap();

        // Confirm promotes tier3 -> user.
        let confirmed = review_concept_edge(
            &dir,
            "de:grammar:noun-gender",
            "de:grammar:accusative",
            "confirm",
            false,
        )
        .unwrap();
        assert_eq!(
            confirmed
                .concept_edges
                .iter()
                .find(|e| e.from == "de:grammar:noun-gender")
                .unwrap()
                .origin,
            "user"
        );

        // Native edge requires warning confirmation before override/reject.
        let native_err = review_concept_edge(
            &dir,
            "de:grammar:accusative",
            "de:grammar:dative",
            "reject",
            false,
        )
        .unwrap_err();
        assert!(native_err.starts_with("NATIVE_WARNING:"));

        // Force-reject removes and records in rejected-concept-edges.json.
        let after_reject = review_concept_edge(
            &dir,
            "de:grammar:accusative",
            "de:grammar:dative",
            "reject",
            true,
        )
        .unwrap();
        assert!(after_reject
            .concept_edges
            .iter()
            .all(|e| !(e.from == "de:grammar:accusative" && e.to == "de:grammar:dative")));
        assert!(load_rejected_concept_edges(&dir).contains(&(
            "de:grammar:accusative".to_string(),
            "de:grammar:dative".to_string()
        )));

        // Cycle guard rejects `accusative -> noun-gender` when `noun-gender -> accusative` exists.
        let cycle_err = add_user_concept_edge(
            &dir,
            "de:grammar:accusative",
            "de:grammar:noun-gender",
            "prerequisite",
            "",
            false,
        )
        .unwrap_err();
        assert!(cycle_err.contains("circular prerequisite loop"));

        // Re-adding a previously rejected edge explicitly as user un-rejects and persists it.
        let re_added = add_user_concept_edge(
            &dir,
            "de:grammar:accusative",
            "de:grammar:dative",
            "prerequisite",
            "Learner wants dative next",
            false,
        )
        .unwrap();
        assert!(re_added
            .concept_edges
            .iter()
            .any(|e| e.from == "de:grammar:accusative" && e.to == "de:grammar:dative" && e.origin == "user"));
        assert!(!load_rejected_concept_edges(&dir).contains(&(
            "de:grammar:accusative".to_string(),
            "de:grammar:dative".to_string()
        )));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lesson_concept_labels_honor_origin_precedence_and_warn_on_native() {
        let base = |origin: &str, title: &str| LessonConceptLabel {
            course_id: "c1".into(),
            module_id: "m1".into(),
            lesson_id: "l1".into(),
            family_key: crate::decks::slugify(title),
            family_title: title.into(),
            icon: "🧭".into(),
            evidence: String::new(),
            origin: origin.into(),
        };

        // tier1 cannot overwrite tier2; tier2 cannot overwrite tier3; tier3 cannot overwrite user or native.
        let m12 = merge_lesson_concept_labels(&[base("tier1", "From Tier1")], &[base("tier2", "From Tier2")], origin_rank("tier1"));
        assert_eq!(m12[0].family_title, "From Tier2");

        let m23 = merge_lesson_concept_labels(&[base("tier2", "From Tier2")], &[base("tier3", "From Tier3")], origin_rank("tier2"));
        assert_eq!(m23[0].family_title, "From Tier3");

        let m3u = merge_lesson_concept_labels(&[base("tier3", "From Tier3")], &[base("user", "User Custom")], origin_rank("tier3"));
        assert_eq!(m3u[0].family_title, "User Custom");

        let m3n = merge_lesson_concept_labels(&[base("tier3", "From Tier3")], &[base("native", "Author Native")], origin_rank("tier3"));
        assert_eq!(m3n[0].family_title, "Author Native");

        // End-to-end native warning guard in `set_user_lesson_concept_label`.
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_native_label_warn_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let ldir = dir.join("courses").join("c1").join("m1").join("l1");
        std::fs::create_dir_all(&ldir).unwrap();
        std::fs::write(ldir.join("lesson.md"), "# Author Topic\nNative content.").unwrap();
        std::fs::write(
            dir.join("courses").join("c1").join("course.json"),
            r#"{"schemaVersion":1,"id":"c1","title":"Native Course","sourcePlatform":"anamnesis","classification":{"code":"811.112.2"},"modules":[{"id":"m1","title":"M1","lessons":[{"id":"l1","title":"L1"}]}]}"#,
        )
        .unwrap();
        let mut analysis = refresh_library_analysis(&dir).unwrap();
        analysis.lesson_concept_labels.push(base("native", "Author Native"));
        let json = serde_json::to_string_pretty(&analysis).unwrap();
        write_atomic(&library_analysis_path(&dir), &json).unwrap();

        let needs_warn = set_user_lesson_concept_label(&dir, base("user", "Learner Override"), false).unwrap();
        assert!(needs_warn, "must warn before overriding a native label");
        assert_eq!(
            load_library_analysis(&dir).unwrap().lesson_concept_labels[0].family_title,
            "Author Native"
        );

        let needs_warn_forced = set_user_lesson_concept_label(&dir, base("user", "Learner Override"), true).unwrap();
        assert!(!needs_warn_forced);
        let saved = load_library_analysis(&dir).unwrap();
        assert_eq!(saved.lesson_concept_labels[0].family_title, "Learner Override");
        assert_eq!(saved.lesson_concept_labels[0].origin, "user");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tier2_and_tier3_polish_concept_territory_labels_without_hallucinating_containers() {
        struct DirectionalMock;
        impl crate::practice::EmbeddingProvider for DirectionalMock {
            fn model_id(&self) -> &str {
                "mock-territory-e5"
            }
            fn embed_texts(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, String> {
                let mut out = Vec::with_capacity(texts.len());
                for t in texts {
                    let low = t.to_lowercase();
                    // Axis 0: transit/station, Axis 1: bakery/coffee, Axis 2: grammar/cases, Axis 3: noise
                    let v = if low.contains("gleis") || low.contains("fahrkarte") || low.contains("train") || low.contains("station") || low.contains("transit") {
                        vec![1.0, 0.0, 0.0, 0.0]
                    } else if low.contains("kaffee") || low.contains("bäckerei") || low.contains("coffee") {
                        vec![0.0, 1.0, 0.0, 0.0]
                    } else if low.contains("nominativ") || low.contains("akkusativ") || low.contains("cases") {
                        vec![0.0, 0.0, 1.0, 0.0]
                    } else {
                        vec![0.0, 0.0, 0.0, 1.0]
                    };
                    out.push(v);
                }
                Ok(out)
            }
        }

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_t2_t3_labels_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let c_root = dir.join("courses").join("de-pack");
        for (mid, lid, md) in [
            ("ch1", "l_anchor", "# Travel & Directions\nAt the train station platform buying a ticket."),
            ("ch2", "l_zero_overlap", "# Audio Clip\nAm Gleis steht der Express und braucht eine Fahrkarte."),
            ("ch3", "l_polish", "# Deep Dive\nChoosing regional rail passes and checking departure boards."),
        ] {
            let ldir = c_root.join(mid).join(lid);
            std::fs::create_dir_all(&ldir).unwrap();
            std::fs::write(ldir.join("lesson.md"), md).unwrap();
        }
        std::fs::write(
            c_root.join("course.json"),
            r#"{"schemaVersion":1,"id":"de-pack","title":"German Mix","classification":{"code":"811.112.2"},"modules":[{"id":"ch1","title":"Chapter 1","lessons":[{"id":"l_anchor","title":"Asking for Directions"}]},{"id":"ch2","title":"Chapter 2","lessons":[{"id":"l_zero_overlap","title":"Mini Podcast 2"}]},{"id":"ch3","title":"Chapter 3","lessons":[{"id":"l_polish","title":"Regional Pass Notes"}]}]}"#,
        )
        .unwrap();

        let _ = refresh_library_analysis(&dir).unwrap();
        let t2_report = run_tier2_embedding_pass(&dir, &DirectionalMock).unwrap();
        assert!(t2_report.upgraded_concept_labels >= 1);

        let after_t2 = load_library_analysis(&dir).unwrap();
        let snapped = after_t2
            .lesson_concept_labels
            .iter()
            .find(|l| l.lesson_id == "l_zero_overlap")
            .expect("expected Tier 2 semantic label on l_zero_overlap");
        assert_eq!(snapped.family_key, "travel_directions");
        assert_eq!(snapped.origin, "tier2");

        // Now run Tier 3 polish on remaining unmapped cluster (`l_polish`).
        let work = prepare_tier3_structuring_work(&dir, 4, 4).unwrap();
        let cluster = work
            .concept_clusters
            .iter()
            .find(|c| c.lesson_refs.iter().any(|r| r.lesson_id == "l_polish"))
            .expect("expected l_polish in Tier 3 concept_clusters");

        let decisions = Tier3StructuringDecisions {
            pair_decisions: vec![],
            course_levels: vec![],
            cluster_titles: vec![
                // Valid quote-grounded specific title -> accepted with origin: "tier3".
                Tier3ConceptClusterDecision {
                    cluster_id: cluster.cluster_id.clone(),
                    title: "Train Tickets & Platforms".into(),
                    quote: "regional rail passes and checking departure boards".into(),
                },
            ],
        };
        let t3_report = apply_tier3_structuring_decisions(&dir, &work, &decisions, "mock-llm").unwrap();
        assert_eq!(t3_report.clusters_polished, 1);

        // Verify generic container output like "Chapter 1" is rejected even with valid quote.
        let bad_decisions = Tier3StructuringDecisions {
            pair_decisions: vec![],
            course_levels: vec![],
            cluster_titles: vec![Tier3ConceptClusterDecision {
                cluster_id: cluster.cluster_id.clone(),
                title: "Chapter 1".into(),
                quote: "regional rail passes".into(),
            }],
        };
        let bad_report = apply_tier3_structuring_decisions(&dir, &work, &bad_decisions, "mock-llm").unwrap();
        assert_eq!(bad_report.clusters_polished, 0);

        let after_t3 = load_library_analysis(&dir).unwrap();
        let polished = after_t3
            .lesson_concept_labels
            .iter()
            .find(|l| l.lesson_id == "l_polish")
            .unwrap();
        assert_eq!(polished.family_title, "Train Tickets & Platforms");
        assert_eq!(polished.origin, "tier3");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
