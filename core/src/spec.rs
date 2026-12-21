//! `spec.rs` — Open Learning Archive SPEC v1.1 data models & filesystem scanner.
//!
//! Reads `courses/<course-slug>/course.json`, lesson Markdown notes, and `*.quiz.json`
//! directly from disk ("Filesystem-as-Database"). Course folders are strictly read-only!

use crate::classification::{suggest_udc_for_course, UdcClassification};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Top-level `course.json` manifest (SPEC.md Section 3A).
/// `#[serde(rename_all = "camelCase")]` maps Rust `snake_case` fields to JSON `camelCase`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub instructor: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification: Option<UdcClassification>,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub source_platform: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub archived_at: String,
    #[serde(default)]
    pub assets: Vec<LessonAsset>,
    #[serde(default)]
    pub concepts: Vec<String>,
    #[serde(default)]
    pub requires_plugins: Vec<crate::plugins::PluginDependencyRef>,
    #[serde(default)]
    pub modules: Vec<CourseModule>,
}

fn default_schema_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseModule {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub lessons: Vec<CourseLesson>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseLesson {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source_url: String,
    /// Lesson lifecycle status: `""` (active) or `"removed"` (tombstoned after the source
    /// course dropped the lesson — files are kept, the lesson is hidden by default).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub status: String,
    #[serde(default)]
    pub assets: Vec<LessonAsset>,
}

impl CourseLesson {
    /// True when this lesson was tombstoned (`status == "removed"`).
    pub fn is_removed(&self) -> bool {
        self.status.eq_ignore_ascii_case("removed")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonAsset {
    #[serde(rename = "type")]
    pub asset_type: String,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub html_file: Option<String>,
    #[serde(default)]
    pub source_platform: Option<String>,
    #[serde(default)]
    pub external_url: Option<String>,
    #[serde(default)]
    pub status: String,
}

/// Serde helper: treat JSON `null` the same as a missing field (`T::default()`).
/// Prevents older or partially graded `quiz.json` files with `"feedback": null`
/// or `"options": null` from failing deserialization.
fn null_to_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    let opt = Option::deserialize(deserializer)?;
    Ok(opt.unwrap_or_default())
}

/// Complete `*.quiz.json` file (SPEC.md Section 3B).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizPayload {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub meta: QuizMeta,
    #[serde(default, deserialize_with = "null_to_default")]
    pub questions: Vec<QuizQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizMeta {
    #[serde(default, deserialize_with = "null_to_default")]
    pub title: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub description: String,
    #[serde(default)]
    pub course_id: Option<String>,
    #[serde(default)]
    pub lesson_id: Option<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub source_platform: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub source_url: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub exported_at: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub graded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizQuestion {
    #[serde(default, deserialize_with = "null_to_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub question: String,
    #[serde(rename = "type", default, deserialize_with = "null_to_default")]
    pub question_type: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub options: Vec<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub correct: Vec<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub columns: Vec<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub rows: Vec<QuizGridRow>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub feedback: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub images: Vec<String>,
    #[serde(default, deserialize_with = "null_to_default")]
    pub concepts: Vec<String>,
    #[serde(
        default,
        deserialize_with = "null_to_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub hints: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub numeric_tolerance: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizGridRow {
    #[serde(default, deserialize_with = "null_to_default")]
    pub label: String,
    #[serde(default, deserialize_with = "null_to_default")]
    pub correct: Vec<String>,
}

/// A discovered quiz attached to a lesson (either archived on disk as `quiz.json`
/// or still pending download with its original external URL).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonQuizEntry {
    /// Lesson-relative path to the quiz JSON (e.g. `quiz_01/quiz.json`).
    pub relative_file: String,
    /// Optional lesson-relative path to the standalone HTML quiz (e.g. `quiz_01/quiz.html`).
    pub html_file: Option<String>,
    /// Original online URL (e.g. Google Forms link) when available.
    pub external_url: Option<String>,
    /// `"archived"` when the JSON file exists & parsed cleanly on disk, else `"pending"`.
    pub status: String,
    /// Full parsed SPEC v1.1 quiz payload when archived on disk.
    pub quiz: Option<QuizPayload>,
}

/// Lightweight course card returned to the UI library view.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseSummary {
    pub id: String,
    pub title: String,
    pub instructor: String,
    pub subject: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classification: Option<UdcClassification>,
    #[serde(default)]
    pub classification_auto_suggested: bool,
    pub modules_count: usize,
    pub lessons_count: usize,
    pub logo_path: Option<String>,
    pub cover_path: Option<String>,
    pub folder_path: String,
}

/// Path to user-assigned UDC shelf overrides (`<archive_root>/state/classifications.json`).
/// Keeps course folders strictly read-only while letting learners re-shelve any course!
pub fn classifications_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("classifications.json")
}

/// Read user UDC classification overrides from `<archive_root>/state/classifications.json`.
pub fn load_classification_overrides(archive_root: &Path) -> HashMap<String, UdcClassification> {
    let path = classifications_path(archive_root);
    if !path.exists() {
        return HashMap::new();
    }
    fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<HashMap<String, UdcClassification>>(&raw).ok())
        .unwrap_or_default()
}

/// Save a learner's UDC classification for a course into `<archive_root>/state/classifications.json`.
pub fn save_course_classification(
    archive_root: &Path,
    course_id: &str,
    classification: UdcClassification,
) -> Result<(), String> {
    let path = classifications_path(archive_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let mut map = load_classification_overrides(archive_root);
    map.insert(course_id.to_string(), classification);
    let json = serde_json::to_string_pretty(&map)
        .map_err(|e| format!("Failed to serialize classifications.json: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

/// Scan `<archive_root>/courses/*/course.json` and return all valid archived courses.
fn is_ignored_os_metadata_name(name: &str) -> bool {
    name.is_empty()
        || name.starts_with("._")
        || name == ".DS_Store"
        || name.eq_ignore_ascii_case("Thumbs.db")
}

/// Strip random Thinkific upload token prefixes (e.g. `TTXG1TgpQnSBIY697bNM_Mini_Podcast_A1_Ep2.mp3`
/// -> `Mini_Podcast_A1_Ep2.mp3`) strictly for display while keeping disk paths untouched.
fn clean_media_display_title(raw_filename: &str) -> String {
    if let Some((prefix, rest)) = raw_filename.split_once('_') {
        let len_ok = (16..=28).contains(&prefix.len());
        let all_alnum = prefix.bytes().all(|b| b.is_ascii_alphanumeric());
        let has_upper = prefix.bytes().any(|b| b.is_ascii_uppercase());
        let has_lower = prefix.bytes().any(|b| b.is_ascii_lowercase());
        let has_digit = prefix.bytes().any(|b| b.is_ascii_digit());
        if len_ok && all_alnum && has_upper && has_lower && has_digit && rest.len() >= 3 {
            return rest.to_string();
        }
    }
    raw_filename.to_string()
}

pub fn scan_courses(archive_root: &Path) -> Result<Vec<CourseManifest>, String> {
    let courses_dir = archive_root.join("courses");
    if !courses_dir.exists() {
        return Ok(Vec::new());
    }

    let mut courses = Vec::new();
    let entries = fs::read_dir(&courses_dir)
        .map_err(|e| format!("Could not read {}: {}", courses_dir.display(), e))?;

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if is_ignored_os_metadata_name(&name) {
            continue;
        }
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let manifest_path = path.join("course.json");
        if !manifest_path.exists() {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&manifest_path) {
            if let Ok(manifest) = serde_json::from_str::<CourseManifest>(&raw) {
                courses.push(manifest);
            }
        }
    }

    courses.sort_by_key(|a| a.title.to_lowercase());
    Ok(courses)
}

/// Build summary cards for the Courses Library view.
pub fn list_course_summaries(archive_root: &Path) -> Result<Vec<CourseSummary>, String> {
    let manifests = scan_courses(archive_root)?;
    let overrides = load_classification_overrides(archive_root);
    let summaries = manifests
        .into_iter()
        .map(|m| {
            let folder = archive_root.join("courses").join(&m.id);
            let lessons_count = m
                .modules
                .iter()
                .map(|mo| mo.lessons.iter().filter(|l| !l.is_removed()).count())
                .sum();
            let modules_count = m
                .modules
                .iter()
                .filter(|mo| mo.lessons.is_empty() || mo.lessons.iter().any(|l| !l.is_removed()))
                .count();
            let logo_path = m
                .assets
                .iter()
                .find(|a| a.asset_type == "logo" && !a.file.is_empty())
                .map(|a| folder.join(&a.file))
                .filter(|p| p.exists())
                .map(|p| p.to_string_lossy().to_string());
            let cover_path = m
                .assets
                .iter()
                .find(|a| (a.asset_type == "cover" || a.asset_type == "banner") && !a.file.is_empty())
                .map(|a| folder.join(&a.file))
                .filter(|p| p.exists())
                .map(|p| p.to_string_lossy().to_string());

            // Priority: 1) User override in state/classifications.json, 2) course.json, 3) Auto-suggest
            let (classification, classification_auto_suggested) =
                if let Some(ov) = overrides.get(&m.id) {
                    (Some(ov.clone()), false)
                } else if let Some(c) = m.classification.clone() {
                    (Some(c), false)
                } else {
                    match suggest_udc_for_course(&m.title, &m.subject) {
                        Some(s) => (Some(s), true),
                        None => (None, false),
                    }
                };

            CourseSummary {
                id: m.id,
                title: m.title,
                instructor: m.instructor,
                subject: m.subject,
                classification,
                classification_auto_suggested,
                modules_count,
                lessons_count,
                logo_path,
                cover_path,
                folder_path: folder.to_string_lossy().to_string(),
            }
        })
        .collect();
    Ok(summaries)
}

/// Load a single course's `course.json` by its slug ID.
pub fn load_course(archive_root: &Path, course_id: &str) -> Result<CourseManifest, String> {
    let safe_id = sanitize_path_segment(course_id)?;
    let path = archive_root.join("courses").join(safe_id).join("course.json");
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Could not read {}: {}", path.display(), e))?;
    serde_json::from_str::<CourseManifest>(&raw)
        .map_err(|e| format!("Invalid course.json in {}: {}", path.display(), e))
}

/// Safely resolve a file inside `<archive_root>/courses/<course_id>/` (rejects `..` traversal).
pub fn resolve_course_file(
    archive_root: &Path,
    course_id: &str,
    relative_path: &str,
) -> Result<PathBuf, String> {
    let safe_id = sanitize_path_segment(course_id)?;
    let mut full = archive_root.join("courses").join(safe_id);
    for seg in relative_path.replace('\\', "/").split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return Err("Path traversal ('..') is not allowed".to_string());
        }
        full.push(seg);
    }
    Ok(full)
}

/// Read a lesson's Markdown notes (`lesson.md` or legacy `<lesson>.md`).
pub fn read_lesson_markdown(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> Result<String, String> {
    let nested = resolve_course_file(
        archive_root,
        course_id,
        &format!("{}/{}/lesson.md", module_id, lesson_id),
    )?;
    if nested.exists() {
        return crate::text_hygiene::read_text_smart(&nested);
    }
    let flat = resolve_course_file(
        archive_root,
        course_id,
        &format!("{}/{}.md", module_id, lesson_id),
    )?;
    if flat.exists() {
        return crate::text_hygiene::read_text_smart(&flat);
    }
    Ok(String::new())
}

/// Read and parse a `quiz.json` file inside a course.
pub fn read_quiz_file(
    archive_root: &Path,
    course_id: &str,
    relative_quiz_path: &str,
) -> Result<QuizPayload, String> {
    let path = resolve_course_file(archive_root, course_id, relative_quiz_path)?;
    let raw = crate::text_hygiene::read_raw_utf8_or_windows1252(&path)
        .map_err(|e| format!("Could not read quiz {}: {}", path.display(), e))?;
    let mut quiz = serde_json::from_str::<QuizPayload>(&raw)
        .map_err(|e| format!("Invalid quiz JSON {}: {}", path.display(), e))?;
    quiz.meta.title = crate::text_hygiene::sanitize_text_encoding(&quiz.meta.title);
    for q in &mut quiz.questions {
        q.question = crate::text_hygiene::sanitize_text_encoding(&q.question);
        q.options = q
            .options
            .iter()
            .map(|o| crate::text_hygiene::sanitize_text_encoding(o))
            .collect();
        q.correct = q
            .correct
            .iter()
            .map(|c| crate::text_hygiene::sanitize_text_encoding(c))
            .collect();
        q.feedback = crate::text_hygiene::sanitize_text_encoding(&q.feedback);
    }
    Ok(quiz)
}

/// Discover ALL quizzes for a given lesson using a Filesystem-as-Database approach:
///   1. Scans the actual lesson directory on disk (`<module>/<lesson>/quiz_*/quiz.json`
///      and any `*.quiz.json`) so archived quizzes ALWAYS appear even if `course.json`
///      still says `"status": "pending"`.
///   2. Merges metadata (`externalUrl`, `htmlFile`, pending entries) from `course.json`
///      so un-downloaded quizzes still show up clearly with a link to archive them.
pub fn list_lesson_quizzes(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> Result<Vec<LessonQuizEntry>, String> {
    use std::collections::BTreeMap;

    let mut by_file: BTreeMap<String, LessonQuizEntry> = BTreeMap::new();
    let lesson_prefix = format!("{}/{}", module_id, lesson_id);

    // 1. Pull declared quiz assets from course.json (preserving externalUrl & htmlFile)
    if let Ok(manifest) = load_course(archive_root, course_id) {
        if let Some(module) = manifest.modules.iter().find(|m| m.id == module_id) {
            if let Some(lesson) = module.lessons.iter().find(|l| l.id == lesson_id) {
                for asset in &lesson.assets {
                    if asset.asset_type != "quiz" {
                        continue;
                    }
                    let clean_file = asset.file.trim().trim_start_matches("./").to_string();
                    let key = if clean_file.is_empty() {
                        asset.external_url.clone().unwrap_or_default()
                    } else {
                        clean_file.clone()
                    };
                    if key.is_empty() {
                        continue;
                    }
                    let rel_to_course = format!("{}/{}", lesson_prefix, clean_file);
                    let parsed = if !clean_file.is_empty() {
                        read_quiz_file(archive_root, course_id, &rel_to_course).ok()
                    } else {
                        None
                    };
                    let status = if parsed.is_some() {
                        "archived".to_string()
                    } else {
                        "pending".to_string()
                    };

                    // Prefer an archived entry over a duplicate pending placeholder pointing to the same URL
                    by_file.insert(
                        key,
                        LessonQuizEntry {
                            relative_file: clean_file,
                            html_file: asset.html_file.clone(),
                            external_url: asset.external_url.clone(),
                            status,
                            quiz: parsed,
                        },
                    );
                }
            }
        }
    }

    // 2. Scan the actual lesson folder on disk (`quiz_*/quiz.json` and `*.quiz.json`)
    if let Ok(lesson_dir) = resolve_course_file(archive_root, course_id, &lesson_prefix) {
        if lesson_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&lesson_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if is_ignored_os_metadata_name(&name) {
                        continue;
                    }

                    // Case A: Nested folder `quiz_01/quiz.json` (SPEC v1.1 standard)
                    if path.is_dir() {
                        let nested_json = path.join("quiz.json");
                        if nested_json.is_file() {
                            let rel_file = format!("{}/quiz.json", name);
                            let rel_html = if path.join("quiz.html").is_file() {
                                Some(format!("{}/quiz.html", name))
                            } else {
                                None
                            };
                            let rel_to_course = format!("{}/{}", lesson_prefix, rel_file);
                            if let Ok(quiz) = read_quiz_file(archive_root, course_id, &rel_to_course) {
                                let existing_ext = by_file
                                    .get(&rel_file)
                                    .and_then(|e| e.external_url.clone())
                                    .or_else(|| {
                                        if quiz.meta.source_url.is_empty() {
                                            None
                                        } else {
                                            Some(quiz.meta.source_url.clone())
                                        }
                                    });
                                by_file.insert(
                                    rel_file.clone(),
                                    LessonQuizEntry {
                                        relative_file: rel_file,
                                        html_file: rel_html,
                                        external_url: existing_ext,
                                        status: "archived".to_string(),
                                        quiz: Some(quiz),
                                    },
                                );
                            }
                        }
                    }
                    // Case B: Legacy flat `<name>.quiz.json` directly inside the lesson folder
                    else if path.is_file() && name.ends_with(".quiz.json") {
                        let rel_to_course = format!("{}/{}", lesson_prefix, name);
                        if let Ok(quiz) = read_quiz_file(archive_root, course_id, &rel_to_course) {
                            let html_candidate = name.replace(".quiz.json", ".quiz.html");
                            let rel_html = if lesson_dir.join(&html_candidate).is_file() {
                                Some(html_candidate)
                            } else {
                                None
                            };
                            by_file.insert(
                                name.clone(),
                                LessonQuizEntry {
                                    relative_file: name,
                                    html_file: rel_html,
                                    external_url: if quiz.meta.source_url.is_empty() {
                                        None
                                    } else {
                                        Some(quiz.meta.source_url.clone())
                                    },
                                    status: "archived".to_string(),
                                    quiz: Some(quiz),
                                },
                            );
                        }
                    }
                }
            }
        }
    }

    // 3. Remove duplicate "pending" legacy placeholders if an archived quiz already covers the same externalUrl
    let archived_urls: std::collections::HashSet<String> = by_file
        .values()
        .filter(|e| e.status == "archived")
        .filter_map(|e| e.external_url.as_ref().map(|u| u.trim().to_lowercase()))
        .collect();

    let mut result: Vec<LessonQuizEntry> = by_file
        .into_values()
        .filter(|e| {
            if e.status == "archived" {
                return true;
            }
            if let Some(url) = &e.external_url {
                if archived_urls.contains(&url.trim().to_lowercase()) {
                    return false;
                }
            }
            // Hide legacy pending `.quiz.json` placeholders when a real `quiz_*/quiz.json` is already archived
            !(e.relative_file.ends_with(".quiz.json") && !archived_urls.is_empty())
        })
        .collect();

    // Sort archived quizzes first, then by filename (`quiz_01`, `quiz_02`, ...)
    result.sort_by(|a, b| {
        let rank_a = if a.status == "archived" { 0 } else { 1 };
        let rank_b = if b.status == "archived" { 0 } else { 1 };
        rank_a.cmp(&rank_b).then_with(|| a.relative_file.cmp(&b.relative_file))
    });

    Ok(result)
}

/// A media or document asset discovered for a lesson via Filesystem-as-Database scanning
/// (`<lessonDir>/`, `<lessonDir>/assets/`, plus declared `course.json` entries).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LessonMediaAsset {
    /// `"audio"` or `"pdf"`.
    pub kind: String,
    /// Relative path inside the lesson folder (e.g. `"assets/track_01.mp3"` or `"assets/doc.pdf"`).
    pub relative_file: String,
    /// Relative path inside the course folder (e.g. `"01_Mod/01_Lesson/assets/track_01.mp3"`).
    pub course_relative_path: String,
    /// Absolute filesystem path (empty when declared in `course.json` with only an `externalUrl`).
    pub absolute_path: String,
    /// Display filename/title.
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    /// Set to a true audio MIME type (e.g. `"audio/mpeg"`) when a `.pdf`-named file on disk
    /// contains audio bytes instead of `%PDF-` (from an older misnamed download).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub misnamed_audio_mime: Option<String>,
}

fn is_audio_extension_lower(name_lower: &str) -> bool {
    [
        ".mp3", ".m4a", ".wav", ".ogg", ".oga", ".flac", ".opus", ".aac", ".weba",
    ]
    .iter()
    .any(|ext| name_lower.ends_with(ext))
}

fn sniff_audio_mime_from_header(path: &Path) -> Option<&'static str> {
    use std::io::Read;
    let mut f = fs::File::open(path).ok()?;
    let mut buf = [0u8; 16];
    let n = f.read(&mut buf).ok()?;
    if n < 4 {
        return None;
    }
    if n >= 5 && &buf[..5] == b"%PDF-" {
        return None;
    }
    if &buf[..3] == b"ID3" || (buf[0] == 0xFF && (buf[1] & 0xE0) == 0xE0) {
        return Some("audio/mpeg");
    }
    if n >= 8 && &buf[4..8] == b"ftyp" {
        return Some("audio/mp4");
    }
    if n >= 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WAVE" {
        return Some("audio/wav");
    }
    if &buf[..4] == b"OggS" {
        return Some("audio/ogg");
    }
    if &buf[..4] == b"fLaC" {
        return Some("audio/flac");
    }
    None
}

fn normalize_lesson_rel_path(lesson_prefix: &str, raw_hint: &str) -> (String, String) {
    let clean = raw_hint.replace('\\', "/");
    let trimmed = clean.trim().trim_start_matches("./").trim_start_matches('/');
    if trimmed.is_empty() {
        return (String::new(), String::new());
    }
    let course_rel = if trimmed.starts_with(lesson_prefix) {
        trimmed.to_string()
    } else if trimmed.starts_with("../") {
        let mut parts: Vec<&str> = lesson_prefix.split('/').filter(|s| !s.is_empty()).collect();
        for seg in trimmed.split('/') {
            if seg.is_empty() || seg == "." {
                continue;
            }
            if seg == ".." {
                parts.pop();
            } else {
                parts.push(seg);
            }
        }
        parts.join("/")
    } else {
        format!("{}/{}", lesson_prefix, trimmed)
    };
    let lesson_rel = course_rel
        .strip_prefix(&format!("{}/", lesson_prefix))
        .unwrap_or(trimmed)
        .to_string();
    (lesson_rel, course_rel)
}

/// Discover ALL audio and PDF assets for a given lesson using Filesystem-as-Database scanning
/// (strictly read-only on course folders). Also detects legacy `.pdf`-named audio files via
/// magic bytes so they play cleanly instead of showing up as broken PDFs.
pub fn list_lesson_media_assets(
    archive_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> Result<Vec<LessonMediaAsset>, String> {
    use std::collections::BTreeMap;

    let mut by_key: BTreeMap<String, LessonMediaAsset> = BTreeMap::new();
    let lesson_prefix = format!("{}/{}", module_id, lesson_id);

    let insert_real_file =
        |map: &mut BTreeMap<String, LessonMediaAsset>, rel_in_lesson: String, abs_path: &Path| {
            let lower = rel_in_lesson.to_ascii_lowercase();
            let is_audio_ext = is_audio_extension_lower(&lower);
            let is_pdf_ext = lower.ends_with(".pdf");
            if !is_audio_ext && !is_pdf_ext {
                return;
            }
            let misnamed_audio_mime = if is_pdf_ext {
                sniff_audio_mime_from_header(abs_path).map(|s| s.to_string())
            } else {
                None
            };
            let kind = if is_audio_ext || misnamed_audio_mime.is_some() {
                "audio".to_string()
            } else {
                "pdf".to_string()
            };
            let course_rel = format!("{}/{}", lesson_prefix, rel_in_lesson);
            let raw_title = abs_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&rel_in_lesson);
            let title = clean_media_display_title(raw_title);
            map.insert(
                course_rel.to_ascii_lowercase(),
                LessonMediaAsset {
                    kind,
                    relative_file: rel_in_lesson,
                    course_relative_path: course_rel,
                    absolute_path: abs_path.to_string_lossy().to_string(),
                    title,
                    external_url: None,
                    misnamed_audio_mime,
                },
            );
        };

    // 1. Scan real files in `<lessonDir>/` and `<lessonDir>/assets/`
    if let Ok(lesson_dir) = resolve_course_file(archive_root, course_id, &lesson_prefix) {
        if lesson_dir.is_dir() {
            for sub in [lesson_dir.clone(), lesson_dir.join("assets")] {
                let is_assets = sub != lesson_dir;
                if !sub.is_dir() {
                    continue;
                }
                if let Ok(entries) = fs::read_dir(&sub) {
                    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
                    paths.sort();
                    for path in paths {
                        if !path.is_file() {
                            continue;
                        }
                        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                            continue;
                        };
                        if is_ignored_os_metadata_name(name) {
                            continue;
                        }
                        let rel = if is_assets {
                            format!("assets/{}", name)
                        } else {
                            name.to_string()
                        };
                        insert_real_file(&mut by_key, rel, &path);
                    }
                }
            }
        }
    }

    // 2. Merge declared audio/pdf assets from `course.json` (preserving `externalUrl` and
    //    resolving course-root-relative paths like `../../assets/guide.pdf`).
    if let Ok(manifest) = load_course(archive_root, course_id) {
        if let Some(module) = manifest.modules.iter().find(|m| m.id == module_id) {
            if let Some(lesson) = module.lessons.iter().find(|l| l.id == lesson_id) {
                for asset in &lesson.assets {
                    let t = asset.asset_type.to_ascii_lowercase();
                    let file_lower = asset.file.to_ascii_lowercase();
                    let is_audio_declared = t == "audio" || is_audio_extension_lower(&file_lower);
                    let is_pdf_declared = t == "pdf" || file_lower.ends_with(".pdf");
                    if !is_audio_declared && !is_pdf_declared {
                        continue;
                    }
                    let (rel_in_lesson, course_rel) =
                        normalize_lesson_rel_path(&lesson_prefix, &asset.file);
                    if let Some(base_name) = rel_in_lesson.rsplit('/').next() {
                        if is_ignored_os_metadata_name(base_name) {
                            continue;
                        }
                    }
                    let key = if !course_rel.is_empty() {
                        course_rel.to_ascii_lowercase()
                    } else if let Some(u) = &asset.external_url {
                        format!("url:{}", u.trim().to_ascii_lowercase())
                    } else {
                        continue;
                    };

                    if let Some(existing) = by_key.get_mut(&key) {
                        if existing.external_url.is_none() {
                            existing.external_url = asset.external_url.clone();
                        }
                        continue;
                    }

                    if !course_rel.is_empty() {
                        if let Ok(abs) = resolve_course_file(archive_root, course_id, &course_rel) {
                            if abs.is_file() {
                                let misnamed = if course_rel.to_ascii_lowercase().ends_with(".pdf") {
                                    sniff_audio_mime_from_header(&abs).map(|s| s.to_string())
                                } else {
                                    None
                                };
                                let kind = if is_audio_declared || misnamed.is_some() {
                                    "audio".to_string()
                                } else {
                                    "pdf".to_string()
                                };
                                let raw_title = abs
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or(&rel_in_lesson);
                                let title = clean_media_display_title(raw_title);
                                by_key.insert(
                                    key,
                                    LessonMediaAsset {
                                        kind,
                                        relative_file: rel_in_lesson,
                                        course_relative_path: course_rel,
                                        absolute_path: abs.to_string_lossy().to_string(),
                                        title,
                                        external_url: asset.external_url.clone(),
                                        misnamed_audio_mime: misnamed,
                                    },
                                );
                                continue;
                            }
                        }
                    }

                    if asset.external_url.is_some() {
                        let raw_title = rel_in_lesson
                            .rsplit('/')
                            .next()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(if is_audio_declared {
                                "Audio"
                            } else {
                                "Worksheet.pdf"
                            });
                        let title = clean_media_display_title(raw_title);
                        by_key.insert(
                            key,
                            LessonMediaAsset {
                                kind: if is_audio_declared {
                                    "audio".to_string()
                                } else {
                                    "pdf".to_string()
                                },
                                relative_file: rel_in_lesson,
                                course_relative_path: course_rel,
                                absolute_path: String::new(),
                                title,
                                external_url: asset.external_url.clone(),
                                misnamed_audio_mime: None,
                            },
                        );
                    }
                }
            }
        }
    }

    let mut out: Vec<LessonMediaAsset> = by_key.into_values().collect();
    out.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.title.to_ascii_lowercase().cmp(&b.title.to_ascii_lowercase()))
    });
    Ok(out)
}

fn sanitize_path_segment(seg: &str) -> Result<&str, String> {
    if seg.is_empty() || seg == "." || seg == ".." || seg.contains('/') || seg.contains('\\') {
        return Err(format!("Invalid path segment: '{}'", seg));
    }
    Ok(seg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_archived_quiz_on_disk_even_when_manifest_says_pending() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_spec_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);

        let lesson_dir = tmp
            .join("courses")
            .join("demo-course")
            .join("01_Mod")
            .join("01_Lesson");
        let quiz_dir = lesson_dir.join("quiz_01");
        fs::create_dir_all(&quiz_dir).unwrap();

        // Manifest still says "pending" and also has a legacy placeholder for the same URL
        let course_json = r#"{
            "schemaVersion": 1,
            "id": "demo-course",
            "title": "Demo Course",
            "modules": [{
                "id": "01_Mod",
                "title": "Module 1",
                "lessons": [{
                    "id": "01_Lesson",
                    "title": "Lesson 1",
                    "assets": [
                        {
                            "type": "quiz",
                            "file": "01_Lesson.quiz.json",
                            "externalUrl": "https://forms.gle/abc123",
                            "status": "pending"
                        },
                        {
                            "type": "quiz",
                            "file": "quiz_01/quiz.json",
                            "htmlFile": "quiz_01/quiz.html",
                            "externalUrl": "https://forms.gle/abc123",
                            "status": "pending"
                        }
                    ]
                }]
            }]
        }"#;
        fs::write(tmp.join("courses/demo-course/course.json"), course_json).unwrap();

        // Quiz JSON with null fields to verify null-safe parsing too
        let quiz_json = r#"{
            "schemaVersion": 1,
            "meta": {
                "title": "Noun Gender Check",
                "description": null,
                "sourcePlatform": "google-forms",
                "graded": true
            },
            "questions": [{
                "id": "q-01",
                "question": "All German nouns have a gender.",
                "type": "radio",
                "options": ["Richtig", "Falsch"],
                "correct": ["Richtig"],
                "feedback": null,
                "images": null
            }]
        }"#;
        fs::write(quiz_dir.join("quiz.json"), quiz_json).unwrap();
        fs::write(quiz_dir.join("quiz.html"), "<html></html>").unwrap();

        let quizzes = list_lesson_quizzes(&tmp, "demo-course", "01_Mod", "01_Lesson").unwrap();
        let _ = fs::remove_dir_all(&tmp);

        assert_eq!(quizzes.len(), 1);
        assert_eq!(quizzes[0].status, "archived");
        assert_eq!(quizzes[0].relative_file, "quiz_01/quiz.json");
        assert_eq!(quizzes[0].html_file.as_deref(), Some("quiz_01/quiz.html"));
        let parsed = quizzes[0].quiz.as_ref().unwrap();
        assert_eq!(parsed.meta.title, "Noun Gender Check");
        assert_eq!(parsed.questions.len(), 1);
    }

    #[test]
    fn list_course_summaries_excludes_removed_tombstone_lessons() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_tombstone_summary_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("courses/demo")).unwrap();
        fs::write(
            tmp.join("courses/demo/course.json"),
            r#"{
              "schemaVersion": 1,
              "id": "demo",
              "title": "Demo",
              "modules": [
                {
                  "id": "m1",
                  "title": "Active Module",
                  "lessons": [
                    { "id": "l1", "title": "Kept" },
                    { "id": "l2", "title": "Dropped", "status": "removed" }
                  ]
                },
                {
                  "id": "m2",
                  "title": "Tombstone-Only Module",
                  "lessons": [
                    { "id": "l3", "title": "Old", "status": "removed" }
                  ]
                }
              ]
            }"#,
        )
        .unwrap();

        let summaries = list_course_summaries(&tmp).unwrap();
        let _ = fs::remove_dir_all(&tmp);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].modules_count, 1);
        assert_eq!(summaries[0].lessons_count, 1);
    }

    #[test]
    fn discovers_audio_and_pdf_assets_and_detects_misnamed_mp3_pdf() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_media_assets_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let assets_dir = tmp
            .join("courses")
            .join("de-course")
            .join("01_Mod")
            .join("01_Lesson")
            .join("assets");
        fs::create_dir_all(&assets_dir).unwrap();
        fs::write(
            tmp.join("courses/de-course/course.json"),
            r#"{
              "schemaVersion": 1,
              "id": "de-course",
              "title": "German Audio Course",
              "modules": [{
                "id": "01_Mod",
                "title": "Module 1",
                "lessons": [{
                  "id": "01_Lesson",
                  "title": "Lesson 1",
                  "assets": [
                    { "type": "pdf", "file": "assets/remote_only.pdf", "externalUrl": "https://example.com/remote.pdf", "status": "pending" }
                  ]
                }]
              }]
            }"#,
        )
        .unwrap();

        // Undeclared MP3 in assets/
        fs::write(assets_dir.join("dialogue_01.mp3"), b"ID3\x03\x00\x00\x00\x00\x00\x00fake-mp3").unwrap();
        // Thinkific hash-prefixed MP3 + macOS exFAT AppleDouble sidecar files (must be hidden!)
        fs::write(
            assets_dir.join("TTXG1TgpQnSBIY697bNM_Mini_Podcast_A1_Ep2.mp3"),
            b"ID3\x03\x00\x00\x00\x00\x00\x00real-podcast",
        )
        .unwrap();
        fs::write(
            assets_dir.join("._TTXG1TgpQnSBIY697bNM_Mini_Podcast_A1_Ep2.mp3"),
            b"\x00\x05\x16\x07\x00\x02\x00\x00Mac OS X",
        )
        .unwrap();
        fs::write(assets_dir.join("._worksheet.pdf"), b"\x00\x05\x16\x07sidecar").unwrap();
        // Genuine PDF in assets/
        fs::write(assets_dir.join("worksheet.pdf"), b"%PDF-1.7\nhello").unwrap();
        // Legacy misnamed MP3 saved with .pdf extension
        fs::write(assets_dir.join("legacy_clip.pdf"), b"ID3\x03\x00\x00\x00\x00\x00\x00audio-bytes").unwrap();

        let media = list_lesson_media_assets(&tmp, "de-course", "01_Mod", "01_Lesson").unwrap();
        let _ = fs::remove_dir_all(&tmp);

        assert!(
            media.iter().all(|m| !m.title.starts_with("._") && !m.relative_file.contains("/._")),
            "macOS exFAT AppleDouble sidecars must be excluded: {:?}",
            media
        );

        let podcast = media
            .iter()
            .find(|m| m.relative_file.ends_with("TTXG1TgpQnSBIY697bNM_Mini_Podcast_A1_Ep2.mp3"))
            .expect("podcast mp3 missing");
        assert_eq!(podcast.kind, "audio");
        assert_eq!(podcast.title, "Mini_Podcast_A1_Ep2.mp3");

        let d1 = media.iter().find(|m| m.title == "dialogue_01.mp3").expect("dialogue_01.mp3 missing");
        assert_eq!(d1.kind, "audio");
        assert!(d1.misnamed_audio_mime.is_none());

        let legacy = media.iter().find(|m| m.title == "legacy_clip.pdf").expect("legacy_clip.pdf missing");
        assert_eq!(legacy.kind, "audio");
        assert_eq!(legacy.misnamed_audio_mime.as_deref(), Some("audio/mpeg"));

        let ws = media.iter().find(|m| m.title == "worksheet.pdf").expect("worksheet.pdf missing");
        assert_eq!(ws.kind, "pdf");
        assert!(ws.misnamed_audio_mime.is_none());

        let remote = media.iter().find(|m| m.title == "remote_only.pdf").expect("remote_only.pdf missing");
        assert_eq!(remote.kind, "pdf");
        assert_eq!(remote.external_url.as_deref(), Some("https://example.com/remote.pdf"));
    }
}
