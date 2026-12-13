//! `spec.rs` — Open Learning Archive SPEC v1.1 data models & filesystem scanner.
//!
//! Reads `courses/<course-slug>/course.json`, lesson Markdown notes, and `*.quiz.json`
//! directly from disk ("Filesystem-as-Database"). Course folders are strictly read-only!

use serde::{Deserialize, Serialize};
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
    #[serde(default)]
    pub assets: Vec<LessonAsset>,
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

/// Complete `*.quiz.json` file (SPEC.md Section 3B).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizPayload {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub meta: QuizMeta,
    #[serde(default)]
    pub questions: Vec<QuizQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizMeta {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub course_id: Option<String>,
    #[serde(default)]
    pub lesson_id: Option<String>,
    #[serde(default)]
    pub source_platform: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub exported_at: String,
    #[serde(default)]
    pub graded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizQuestion {
    pub id: String,
    pub question: String,
    #[serde(rename = "type")]
    pub question_type: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub correct: Vec<String>,
    #[serde(default)]
    pub columns: Vec<String>,
    #[serde(default)]
    pub rows: Vec<QuizGridRow>,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub concepts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuizGridRow {
    pub label: String,
    #[serde(default)]
    pub correct: Vec<String>,
}

/// Lightweight course card returned to the UI library view.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseSummary {
    pub id: String,
    pub title: String,
    pub instructor: String,
    pub subject: String,
    pub modules_count: usize,
    pub lessons_count: usize,
    pub logo_path: Option<String>,
    pub cover_path: Option<String>,
    pub folder_path: String,
}

/// Scan `<archive_root>/courses/*/course.json` and return all valid archived courses.
pub fn scan_courses(archive_root: &Path) -> Result<Vec<CourseManifest>, String> {
    let courses_dir = archive_root.join("courses");
    if !courses_dir.exists() {
        return Ok(Vec::new());
    }

    let mut courses = Vec::new();
    let entries = fs::read_dir(&courses_dir)
        .map_err(|e| format!("Could not read {}: {}", courses_dir.display(), e))?;

    for entry in entries.flatten() {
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

    courses.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(courses)
}

/// Build summary cards for the Courses Library view.
pub fn list_course_summaries(archive_root: &Path) -> Result<Vec<CourseSummary>, String> {
    let manifests = scan_courses(archive_root)?;
    let summaries = manifests
        .into_iter()
        .map(|m| {
            let folder = archive_root.join("courses").join(&m.id);
            let lessons_count = m.modules.iter().map(|mo| mo.lessons.len()).sum();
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

            CourseSummary {
                id: m.id,
                title: m.title,
                instructor: m.instructor,
                subject: m.subject,
                modules_count: m.modules.len(),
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
        return fs::read_to_string(&nested).map_err(|e| e.to_string());
    }
    let flat = resolve_course_file(
        archive_root,
        course_id,
        &format!("{}/{}.md", module_id, lesson_id),
    )?;
    if flat.exists() {
        return fs::read_to_string(&flat).map_err(|e| e.to_string());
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
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Could not read quiz {}: {}", path.display(), e))?;
    serde_json::from_str::<QuizPayload>(&raw)
        .map_err(|e| format!("Invalid quiz JSON {}: {}", path.display(), e))
}

fn sanitize_path_segment(seg: &str) -> Result<&str, String> {
    if seg.is_empty() || seg == "." || seg == ".." || seg.contains('/') || seg.contains('\\') {
        return Err(format!("Invalid path segment: '{}'", seg));
    }
    Ok(seg)
}
