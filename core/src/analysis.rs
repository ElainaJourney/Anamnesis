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

use crate::pdf::{extract_pages, extract_text};
use crate::spec::{
    list_lesson_quizzes, load_classification_overrides, read_lesson_markdown, resolve_course_file,
    scan_courses,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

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
    /// Normalized concept tags gathered from the course and its quizzes.
    pub concepts: Vec<String>,
    pub lesson_titles: Vec<String>,
    /// Pre-tokenized meaningful words from every text source above.
    pub terms: Vec<String>,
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
    // boilerplate lesson words (welcome / bonus / exam / practice template lessons)
    "practice", "practise", "welcome", "speaking", "speak", "exercise", "exam", "exams",
    "preparation", "dictation", "mock", "listening", "comprehension", "recap", "review",
    "bonus", "drill", "drills", "solutions", "strategies", "worksheet", "worksheets",
    "audio", "video", "transcript", "transcripts", "captions", "content", "complete",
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

/// Like `tokens_from`, but also applies the light plural stemmer. Used **only for title
/// text** (course/lesson titles are English and need `genders` → `gender`), never for
/// lesson/transcript/PDF body text, where `-s` is often a real German singular ending
/// (e.g. `Haus`, `Glas`) and stripping it would corrupt the token.
fn title_tokens(text: &str) -> HashSet<String> {
    tokens_impl(text, true)
}

fn tokens_impl(text: &str, stem: bool) -> HashSet<String> {
    let mut out = HashSet::new();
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
                if t.chars().count() >= 3
                    && t.chars().any(|c| c.is_alphabetic())
                    && !STOPWORDS.contains(&t.as_str())
                {
                    let final_tok = if stem { stem_token(&t) } else { t.clone() };
                    if final_tok.chars().count() >= 3
                        && !STOPWORDS.contains(&final_tok.as_str())
                    {
                        out.insert(final_tok);
                    }
                }
            }
        }
    }
    out
}

/// Light English plural stemmer: `genders` -> `gender`, `classes` -> `class`.
///
/// Deliberately tiny (no full stemmer) — just enough that singular/plural lesson titles
/// ("Noun Genders and Articles" vs "What is noun gender?") share a term.
fn stem_token(t: &str) -> String {
    if t.chars().count() > 4 && t.ends_with("ies") {
        return format!("{}y", &t[..t.len() - 3]);
    }
    if t.len() > 4 && t.ends_with("es") {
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
    if t.len() > 3 && t.ends_with('s') && !t.ends_with("ss") {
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
    lesson_id: &str,
    title: &str,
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

    let rel = format!("{}/{}", module_id, lesson_id);
    let mut rows: Vec<String> = Vec::new();
    if let Ok(dir) = resolve_course_file(archive_root, course_id, &rel) {
        if dir.is_dir() {
            walk(&dir, &dir, &mut rows);
        }
    }
    rows.sort();
    // The lesson title lives in `course.json` (outside the lesson folder), so it must be
    // folded into the fingerprint explicitly — otherwise a retitled lesson would keep the
    // stale cached terms.
    let mut sig = rows.join("\n");
    sig.push_str("\nTITLE:");
    sig.push_str(title);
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

        let mut concepts: Vec<String> = Vec::new();
        for c in &m.concepts {
            push_unique(&mut concepts, normalize_tag(c));
        }

        let mut terms: HashSet<String> = title_tokens(&m.title);
        let mut lesson_titles: Vec<String> = Vec::new();
        for mo in &m.modules {
            for lesson in &mo.lessons {
                let fingerprint =
                    lesson_source_fingerprint(
                        archive_root,
                        &m.id,
                        &mo.id,
                        &lesson.id,
                        &lesson.title,
                    );
                let sig = match cache_by_key
                    .get(&(m.id.as_str(), mo.id.as_str(), lesson.id.as_str()))
                {
                    Some(e)
                        if !e.source_fingerprint.is_empty()
                            && e.source_fingerprint == fingerprint =>
                    {
                        LessonSignals {
                            terms: e.terms.iter().cloned().collect(),
                            concepts: e.concepts.clone(),
                            text: e.text.clone(),
                            content_hash: e.content_hash.clone(),
                            book_sources: if looks_like_book_title(&lesson.title) {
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
                    _ => collect_lesson_signals(archive_root, &m.id, &mo.id, lesson),
                };
                lesson_titles.push(lesson.title.clone());
                terms.extend(sig.terms.iter().cloned());
                for c in &sig.concepts {
                    push_unique(&mut concepts, c.clone());
                }
                book_sources.extend(sig.book_sources);
                lesson_entries.push(LessonCatalogEntry {
                    course_id: m.id.clone(),
                    course_title: m.title.clone(),
                    source_host: source_host.clone(),
                    module_id: mo.id.clone(),
                    module_title: mo.title.clone(),
                    lesson_id: lesson.id.clone(),
                    lesson_title: lesson.title.clone(),
                    concepts: sig.concepts,
                    terms: sig.terms.into_iter().collect(),
                    content_hash: sig.content_hash,
                    text: sig.text,
                    source_fingerprint: fingerprint,
                });
            }
        }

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
    concepts: Vec<String>,
    /// Cleaned text for the Tier 2 text cache (title + notes + quiz + PDF text).
    text: String,
    /// SHA-256 (hex) of `text`: a cache key so later tiers can skip unchanged lessons.
    content_hash: String,
    /// Page texts of book-like PDFs read during this same pass (for book page mapping).
    book_sources: Vec<BookSource>,
}

/// Gather the deterministic signals for one lesson: its title, lesson notes/transcript
/// (`lesson.md`), quiz text + quiz concepts, and PDF filenames + PDF text layers.
fn collect_lesson_signals(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson: &crate::spec::CourseLesson,
) -> LessonSignals {
    let mut terms: HashSet<String> = title_tokens(&lesson.title);
    let mut concepts: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut book_sources: Vec<BookSource> = Vec::new();
    let book_like = looks_like_book_title(&lesson.title);
    text.push_str(&lesson.title);
    text.push_str("\n\n");

    if let Ok(md) = read_lesson_markdown(archive_root, course_id, module_id, &lesson.id) {
        let cleaned = strip_urls(&md);
        terms.extend(tokens_from(&cleaned));
        text.push_str(&cleaned);
        text.push_str("\n\n");
    }

    if let Ok(quiz_entries) = list_lesson_quizzes(archive_root, course_id, module_id, &lesson.id) {
        for entry in quiz_entries {
            if let Some(quiz) = entry.quiz {
                for q in quiz.questions {
                    let qtext = strip_urls(&q.question);
                    terms.extend(tokens_from(&qtext));
                    text.push_str(&qtext);
                    text.push('\n');
                    for opt in &q.options {
                        let otext = strip_urls(opt);
                        terms.extend(tokens_from(&otext));
                        text.push_str(&otext);
                        text.push('\n');
                    }
                    let ftext = strip_urls(&q.feedback);
                    terms.extend(tokens_from(&ftext));
                    text.push_str(&ftext);
                    text.push('\n');
                    for c in q.concepts {
                        push_unique(&mut concepts, normalize_tag(&c));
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
            terms.extend(tokens_from(clean));
            // Always keep the filename in the text: it is a term source even when the PDF is
            // missing/pending or has no text layer, so `tokens_from(text)` must equal the terms.
            text.push_str(&format!("\n\n[PDF: {}]\n", clean));
            let rel = format!("{}/{}/{}", module_id, lesson.id, clean);
            if let Ok(abs) = resolve_course_file(archive_root, course_id, &rel) {
                if abs.is_file() {
                    let (pdf_text, page_texts) = if book_like {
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
                    if !pdf_text.is_empty() {
                        terms.extend(tokens_from(&pdf_text));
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
        concepts,
        text,
        content_hash,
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
    pub concepts: Vec<String>,
    pub terms: Vec<String>,
    /// SHA-256 (hex) of the cleaned lesson text (see `text_cache_path`).
    pub content_hash: String,
    /// Cleaned text used for tokenising; persisted in the text cache, not in this struct's JSON.
    pub text: String,
    /// Hash of the lesson folder's file metadata (relative path, size, mtime) — the cache key.
    pub source_fingerprint: String,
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

/// Compute candidate lesson-level matches between different courses (IDF-weighted
/// Jaccard over lesson terms). Returns the top `MAX_LESSON_OVERLAPS`, best first.
pub fn compute_lesson_overlaps(lessons: &[LessonCatalogEntry]) -> Vec<LessonOverlap> {
    let total = lessons.len();
    if total < 2 {
        return Vec::new();
    }

    // Lesson-level document frequency: rarer shared terms count more.
    let mut df: HashMap<String, usize> = HashMap::new();
    for e in lessons {
        let unique: HashSet<&str> = e.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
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
        for b in &lessons[i + 1..] {
            if a.course_id == b.course_id {
                continue; // lesson matches only make sense across different courses
            }
            if !a.source_host.is_empty() && a.source_host == b.source_host {
                continue; // same series: overlaps are expected and drown out cross-series matches
            }

            let mut reasons = Vec::new();
            let mut score = 0u32;

            let a_concepts: HashSet<&str> = a.concepts.iter().map(|s| s.as_str()).collect();
            for c in &b.concepts {
                if a_concepts.contains(c.as_str()) {
                    score += 30;
                    reasons.push(OverlapReason::SharedConcept(c.clone()));
                }
            }

            let a_terms: HashSet<&str> = a.terms.iter().map(|s| s.as_str()).collect();
            let b_terms: HashSet<&str> = b.terms.iter().map(|s| s.as_str()).collect();
            let mut scored_terms: Vec<(u32, String)> = b_terms
                .intersection(&a_terms)
                .filter_map(|t| {
                    let w = weight_of(t);
                    (w > 0).then(|| (w, (*t).to_string()))
                })
                .collect();
            scored_terms.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.cmp(&y.1)));

            let shared_weight: u32 = scored_terms.iter().map(|(w, _)| *w).sum();
            let union_weight: u32 = a_terms.union(&b_terms).map(|t| weight_of(t)).sum();
            if union_weight > 0 {
                score += ((shared_weight as f64 / union_weight as f64) * 100.0).round() as u32;
            }
            for (_, t) in scored_terms.into_iter().take(MAX_EMITTED_TERM_REASONS) {
                reasons.push(OverlapReason::SharedTerm(t));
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
    /// How members were ordered: "cefr" | "number" | "unknown" | "user" | "native".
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
fn origin_rank(origin: &str) -> u8 {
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

/// Last number token in a title ("German Foundations 2" -> 2).
fn number_rank(title: &str) -> Option<u32> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter_map(|t| t.parse::<u32>().ok())
        .next_back()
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

/// Group courses into series by **source host AND subject UDC**, then order each series by
/// CEFR level token, then trailing number, else alphabetically.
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
        
        let ordered_by = if idxs.iter().all(|&i| cefr_rank(&entries[i].title).is_some()) {
            idxs.sort_by_key(|&i| cefr_rank(&entries[i].title).unwrap_or(u8::MAX));
            "cefr"
        } else if idxs.iter().any(|&i| number_rank(&entries[i].title).is_some()) {
            idxs.sort_by_key(|&i| number_rank(&entries[i].title).unwrap_or(1));
            "number"
        } else {
            idxs.sort_by(|&a, &b| entries[a].title.cmp(&entries[b].title));
            "unknown"
        };
        let stems: Vec<String> = idxs
            .iter()
            .map(|&i| series_stem(&entries[i].title))
            .collect();
        let label = if !stems.is_empty() && stems.iter().all(|s| s == &stems[0]) && !stems[0].is_empty()
        {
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
pub const LIBRARY_ANALYSIS_SCHEMA_VERSION: u32 = 3;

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
    /// Distinctive terms for this course (rarity-weighted).
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Resolved UDC assignment with its origin
    /// ("user" > "native"/"course.json" > "tier1" guess; tier2/tier3 reserved).
    #[serde(default)]
    pub udc_assignment: Option<UdcAssignment>,
    /// CEFR tokens found in lesson titles (content-level level hints).
    #[serde(default)]
    pub level_hints: Vec<String>,
    /// Best-guess CEFR level inferred from similarity to courses whose level is known.
    #[serde(default)]
    pub inferred_level: Option<String>,
    /// Confidence (average similarity to the known-level courses, 0-100).
    #[serde(default)]
    pub inferred_level_score: Option<u32>,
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
    /// Tier 1 lexical shortlist of lesson pairs for Tier 2 to embed/rerank.
    #[serde(default)]
    pub candidate_pairs: Vec<CandidatePair>,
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
pub const TEXT_CACHE_SCHEMA_VERSION: u32 = 5;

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

/// Does a lesson title look like an overarching book/workbook?
fn looks_like_book_title(title: &str) -> bool {
    let t = title.to_lowercase();
    [
        "exercise book",
        "workbook",
        "work book",
        "textbook",
        "text book",
        "course book",
        "coursebook",
        "handbook",
    ]
    .iter()
    .any(|k| t.contains(k))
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
        // Target lessons: same course, excluding the lesson that owns the book.
        let targets: Vec<usize> = lessons
            .iter()
            .enumerate()
            .filter(|(_, l)| l.course_id == book.candidate.course_id)
            .filter(|(_, l)| {
                !(l.module_id == book.candidate.module_id
                    && l.lesson_id == book.candidate.lesson_id)
            })
            .map(|(i, _)| i)
            .collect();
        if targets.is_empty() {
            continue;
        }

        // Best lesson for each page (None = below threshold).
        let mut assignment: Vec<Option<(usize, u32)>> = Vec::with_capacity(book.pages.len());
        for page in &book.pages {
            if page.is_empty() {
                assignment.push(None);
                continue;
            }
            let p_terms: HashSet<&str> = page.iter().map(|s| s.as_str()).collect();
            let mut best: Option<(u32, usize)> = None;
            for &ti in &targets {
                let l = &lessons[ti];
                let a_terms: HashSet<&str> = l.terms.iter().map(|s| s.as_str()).collect();
                let shared: u32 = p_terms
                    .intersection(&a_terms)
                    .map(|t| weight_of(t))
                    .sum();
                let union: u32 = a_terms.union(&p_terms).map(|t| weight_of(t)).sum();
                let score = if union > 0 {
                    ((shared as f64 / union as f64) * 100.0).round() as u32
                } else {
                    0
                };
                if score >= MIN_PAGE_SCORE && best.is_none_or(|(bs, _)| score > bs) {
                    best = Some((score, ti));
                }
            }
            assignment.push(best.map(|(score, i)| (i, score)));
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
    // (user > tier3 > tier2 > tier1). Same-or-lower-precedence records are refreshed.
    let mut out: Vec<CourseSeries> = Vec::new();
    let mut protected: HashSet<&str> = HashSet::new();
    for e in existing {
        if origin_rank(&e.origin) > producer_rank {
            protected.insert(e.key.as_str());
            out.push(e.clone());
        }
    }
    for m in machine {
        if !protected.contains(m.key.as_str()) {
            out.push(m.clone());
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// Distinctive terms per course (highest IDF weight first, up to `limit`).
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
            let mut scored: Vec<(f64, &str)> = e
                .terms
                .iter()
                .map(|t| {
                    let freq = df.get(t.as_str()).copied().unwrap_or(n).max(1) as f64;
                    let weight = if n > 0 { (n as f64 / freq).ln() } else { 0.0 };
                    (weight, t.as_str())
                })
                .filter(|(w, _)| *w > 0.0)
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

/// Distinctive terms per lesson (highest IDF weight first, up to `limit`).
fn lesson_keywords(lessons: &[LessonCatalogEntry], limit: usize) -> Vec<Vec<String>> {
    let n = lessons.len();
    let mut df: HashMap<&str, usize> = HashMap::new();
    for l in lessons {
        let unique: HashSet<&str> = l.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *df.entry(t).or_insert(0) += 1;
        }
    }
    lessons
        .iter()
        .map(|l| {
            let mut scored: Vec<(f64, &str)> = l
                .terms
                .iter()
                .map(|t| {
                    let freq = df.get(t.as_str()).copied().unwrap_or(n).max(1) as f64;
                    let weight = if n > 0 { (n as f64 / freq).ln() } else { 0.0 };
                    (weight, t.as_str())
                })
                .filter(|(w, _)| *w > 0.0)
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

/// Tier 1 lexical shortlist for Tier 2: each lesson's top-5 most similar lessons (any
/// course, including its own), deduplicated and capped. Tier 2 can embed/rerank these
/// instead of comparing all ~N² lesson pairs itself.
fn compute_candidate_pairs(lessons: &[LessonCatalogEntry]) -> Vec<CandidatePair> {
    let n = lessons.len();
    if n < 2 {
        return Vec::new();
    }

    let mut df: HashMap<String, usize> = HashMap::new();
    for l in lessons {
        let unique: HashSet<&str> = l.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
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
    let sets: Vec<HashSet<&str>> = lessons
        .iter()
        .map(|l| l.terms.iter().map(|s| s.as_str()).collect())
        .collect();

    let mut neighbours: Vec<Vec<(u32, usize)>> = vec![Vec::new(); n];
    for i in 0..n {
        for j in (i + 1)..n {
            if sets[i].is_empty() || sets[j].is_empty() {
                continue;
            }
            let shared: u32 = sets[i].intersection(&sets[j]).map(|t| weight_of(t)).sum();
            if shared == 0 {
                continue;
            }
            let union: u32 = sets[i].union(&sets[j]).map(|t| weight_of(t)).sum();
            if union == 0 {
                continue;
            }
            let score = ((shared as f64 / union as f64) * 100.0).round() as u32;
            if score == 0 {
                continue;
            }
            neighbours[i].push((score, j));
            neighbours[j].push((score, i));
        }
    }

    let mut selected: HashMap<(usize, usize), u32> = HashMap::new();
    for (i, list) in neighbours.iter_mut().enumerate() {
        list.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        list.truncate(CANDIDATE_NEIGHBOURS_PER_LESSON);
        for &(score, j) in list.iter() {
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

/// Guess a level for courses without a CEFR token in their title, by comparing their
/// terms with courses whose level is known. Returns `(level, confidence 0..100)`.
fn infer_levels(entries: &[CourseCatalogEntry]) -> Vec<Option<(String, u32)>> {
    let n = entries.len();
    let mut df: HashMap<String, usize> = HashMap::new();
    for e in entries {
        let unique: HashSet<&str> = e.terms.iter().map(|s| s.as_str()).collect();
        for t in unique {
            *df.entry(t.to_string()).or_insert(0) += 1;
        }
    }
    let names = ["A1", "A2", "B1", "B2", "C1", "C2"];

    entries
        .iter()
        .map(|e| {
            if cefr_rank(&e.title).is_some() {
                return None; // already known from the title
            }
            let mut weighted_rank = 0.0f64;
            let mut sim_sum = 0.0f64;
            let mut known_count = 0usize;
            for k in entries {
                if let Some(rank) = cefr_rank(&k.title) {
                    known_count += 1;
                    let sim = weighted_jaccard(&e.terms, &k.terms, &df, n) as f64;
                    if sim > 0.0 {
                        weighted_rank += sim * rank as f64;
                        sim_sum += sim;
                    }
                }
            }
            if sim_sum <= 0.0 || known_count == 0 {
                return None;
            }
            let avg = ((weighted_rank / sim_sum).round() as usize).min(names.len() - 1);
            let confidence = (sim_sum / known_count as f64).round() as u32;
            Some((names[avg].to_string(), confidence))
        })
        .collect()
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

    let inferred_levels = infer_levels(&entries);
    let mut first_lesson: HashMap<&str, &LessonCatalogEntry> = HashMap::new();
    let mut last_lesson: HashMap<&str, &LessonCatalogEntry> = HashMap::new();
    for l in &lessons {
        first_lesson.entry(l.course_id.as_str()).or_insert(l);
        last_lesson.insert(l.course_id.as_str(), l);
    }
    let overrides = load_classification_overrides(archive_root);

    let courses: Vec<CourseAnalysisEntry> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| CourseAnalysisEntry {
            course_id: e.course_id.clone(),
            title: e.title.clone(),
            source_host: e.source_host.clone(),
            cefr_level: cefr_rank(&e.title)
                .map(|r| ["A1", "A2", "B1", "B2", "C1", "C2"][r as usize].to_string()),
            series_key: series_key_for.get(e.course_id.as_str()).cloned(),
            series_position: series_pos_for.get(e.course_id.as_str()).copied(),
            series_size: series_size_for.get(e.course_id.as_str()).copied(),
            keywords: keywords[i].clone(),
            udc_assignment: resolve_udc_assignment(e, &overrides),
            level_hints: level_hints_for(&lessons, &e.course_id),
            inferred_level: inferred_levels[i].as_ref().map(|(l, _)| l.clone()),
            inferred_level_score: inferred_levels[i].as_ref().map(|(_, s)| *s),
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
            origin: "tier1".to_string(),
        })
        .collect();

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

    let (book_mappings, book_page_texts) =
        compute_book_mappings_from_sources(&lessons, &book_sources);
    let lesson_book_pages = build_lesson_book_pages(&book_mappings);

    let analysis = LibraryAnalysis {
        schema_version: LIBRARY_ANALYSIS_SCHEMA_VERSION,
        generated_at: crate::events::now_iso(),
        series,
        courses,
        course_overlaps: compute_overlaps(&entries),
        lesson_overlaps: compute_lesson_overlaps(&lessons),
        book_mappings,
        lesson_keywords: lesson_keyword_entries,
        lesson_book_pages,
        topic_index,
        term_df,
        candidate_pairs,
    };

    let path = library_analysis_path(archive_root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|e| format!("Failed to serialize analysis: {}", e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    std::fs::rename(&tmp, &path)
        .map_err(|e| format!("Failed to replace {}: {}", path.display(), e))?;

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
            })
            .collect(),
        book_pages: book_page_texts,
    };
    let cache_path = text_cache_path(archive_root);
    let cache_json = serde_json::to_string(&text_cache)
        .map_err(|e| format!("Failed to serialize text cache: {}", e))?;
    std::fs::write(&cache_path, cache_json)
        .map_err(|e| format!("Failed to write {}: {}", cache_path.display(), e))?;

    let map_path = library_map_path(archive_root);
    let map = render_library_map(&analysis);
    std::fs::write(&map_path, map)
        .map_err(|e| format!("Failed to write {}: {}", map_path.display(), e))?;

    Ok(analysis)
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
            let lvl = c.and_then(|c| c.cefr_level.as_deref()).unwrap_or("—");
            s.push_str(&format!("{}. {} — level {} (`{}`)\n", i + 1, md_cell(title), lvl, id));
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
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_analysis_test_{}_{}_{}",
            name,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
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
            concepts: Vec::new(),
            terms: terms.iter().map(|s| s.to_string()).collect(),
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
}
