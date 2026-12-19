//! `import_bundle.rs` — The adapter output contract (Phase 2).
//!
//! Every platform adapter emits **one** normalised JSON bundle; `core` validates it and,
//! in a later phase, writes it into the archive. Clients never know which platform a
//! bundle came from. See `docs/ADAPTER_CONTRACT.md`.
//!
//! Rules:
//!   - Adapters extract and describe; they do **not** download — they declare a
//!     `resolver` + `url` per media item (see `docs/CONTENT_MODEL.md` §7).
//!   - Exercise kinds use `content::Exercise` and are normalised through `normalize_kind`.
//!   - `validate()` checks structure and reference integrity so a bad adapter can't write
//!     broken content.

use crate::content::{normalize_kind, Activity, Exercise};
use crate::spec::{
    CourseLesson, CourseManifest, CourseModule, LessonAsset, QuizMeta, QuizPayload, QuizQuestion,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const IMPORT_BUNDLE_SCHEMA_VERSION: u32 = 1;

/// A normalised, platform-agnostic bundle of content produced by one adapter run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportBundle {
    pub schema_version: u32,
    pub source: ImportSource,
    #[serde(default)]
    pub concepts: Vec<ImportConcept>,
    /// Ordered learning paths / units / sections. `items` are ordered item ids.
    #[serde(default)]
    pub collections: Vec<ImportCollection>,
    /// Atomic content: lessons, notes, or activities.
    #[serde(default)]
    pub items: Vec<ImportItem>,
    #[serde(default)]
    pub exercises: Vec<Exercise>,
    #[serde(default)]
    pub media: Vec<ImportMedia>,
}

/// Where a bundle came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportSource {
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// A concept discovered while importing (used to seed the concept graph).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportConcept {
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// An ordered collection of items (a course, path, unit, or section).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportCollection {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// Ordered item ids.
    #[serde(default)]
    pub items: Vec<String>,
}

/// One atomic content item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportItem {
    pub id: String,
    /// `lesson` | `note` | `activity`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Stable identity key for dedupe / removal detection (e.g. the source lesson URL).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    /// Markdown body for `lesson` / `note`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Media ids (ordered).
    #[serde(default)]
    pub media: Vec<String>,
    /// Exercise ids (ordered).
    #[serde(default)]
    pub exercises: Vec<String>,
    /// Present when `kind == "activity"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
}

/// A media item the adapter found but did not download.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportMedia {
    pub id: String,
    /// `video` | `audio` | `image` | `pdf`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Resolver hint (`direct` | `wistia` | `hls` | `youtube` | `drive` | `platform-api`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolver: Option<String>,
    /// The locator the resolver acts on.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<crate::content::MediaClip>,
}

impl ImportBundle {
    /// Normalise alias names onto canonical kinds (mutates exercise kinds in place).
    pub fn normalize(&mut self) {
        for ex in &mut self.exercises {
            ex.kind = normalize_kind(&ex.kind);
        }
    }

    /// Check structural integrity and reference consistency.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != IMPORT_BUNDLE_SCHEMA_VERSION {
            return Err(format!(
                "unsupported import bundle schema {} (expected {})",
                self.schema_version, IMPORT_BUNDLE_SCHEMA_VERSION
            ));
        }
        if self.source.platform.trim().is_empty() {
            return Err("import bundle source.platform is required".to_string());
        }

        let ids = |xs: &[&str]| -> Result<HashSet<String>, String> {
            let mut set = HashSet::with_capacity(xs.len());
            for &x in xs {
                if !set.insert(x.to_string()) {
                    return Err(format!("duplicate id: {x}"));
                }
            }
            Ok(set)
        };
        let item_ids = ids(&self.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>())?;
        let exercise_ids = ids(
            &self
                .exercises
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
        )?;
        let media_ids = ids(
            &self.media.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        )?;
        ids(
            &self
                .collections
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
        )?;

        for c in &self.collections {
            for item in &c.items {
                if !item_ids.contains(item.as_str()) {
                    return Err(format!("collection {} references unknown item {item}", c.id));
                }
            }
        }
        for item in &self.items {
            if item.id.trim().is_empty() {
                return Err("item id must not be empty".to_string());
            }
            match item.kind.as_str() {
                "activity" => {
                    if item.activity.is_none() {
                        return Err(format!("activity item {} has no activity", item.id));
                    }
                }
                "lesson" | "note" => {}
                _ => return Err(format!("item {} has unknown kind {}", item.id, item.kind)),
            }
            for m in &item.media {
                if !media_ids.contains(m.as_str()) {
                    return Err(format!("item {} references unknown media {m}", item.id));
                }
            }
            for e in &item.exercises {
                if !exercise_ids.contains(e.as_str()) {
                    return Err(format!("item {} references unknown exercise {e}", item.id));
                }
            }
        }
        for exercise in &self.exercises {
            exercise.validate()?;
        }
        for item in &self.items {
            if let Some(activity) = &item.activity {
                activity.validate()?;
            }
        }
        Ok(())
    }

    /// Materialise this bundle into a SPEC v1.1 archive on disk, **merging** into any existing
    /// `course.json` instead of overwriting it.
    ///
    /// - Lessons are keyed by `sourceUrl` (falling back to `id`); a re-archive reuses the
    ///   existing lesson id/folder, so nothing is duplicated.
    /// - Existing lessons whose key is absent from this bundle are **tombstoned**
    ///   (`status: "removed"`): files are kept, hidden by default, never auto-deleted.
    /// - Media assets are recorded as `pending` (the resolver layer downloads them later).
    ///
    /// Returns the written `course.json` path.
    pub fn write_archive(&self, archive_root: &Path) -> Result<String, String> {
        self.validate()?;
        let course_id = self.course_id();
        let course_dir = archive_root.join("courses").join(&course_id);
        let manifest_path = course_dir.join("course.json");

        // Load any existing manifest for merge + tombstone.
        let existing: Option<CourseManifest> = std::fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        let index = ExistingIndex::from_manifest(existing.as_ref());

        // Identity keys present in this bundle (for removal detection).
        let incoming_keys: HashSet<String> = self
            .collections
            .iter()
            .flat_map(|c| c.items.iter())
            .filter_map(|id| self.item_by_id(id))
            .map(item_key)
            .collect();

        // Build incoming modules, reusing existing lesson ids when keys match.
        let mut modules: Vec<CourseModule> = self
            .collections
            .iter()
            .enumerate()
            .map(|(mi, col)| {
                let module_id = format!("Module_{}", mi + 1);
                let lessons = col
                    .items
                    .iter()
                    .filter_map(|id| self.item_by_id(id))
                    .map(|item| {
                        let key = item_key(item);
                        let id = index
                            .lesson_id_for(&key)
                            .unwrap_or_else(|| safe_segment(&item.id));
                        self.item_to_lesson(item, id)
                    })
                    .collect();
                CourseModule {
                    id: module_id,
                    title: col.title.clone(),
                    lessons,
                }
            })
            .collect();

        // Tombstone existing lessons no longer present in this bundle.
        if let Some(em) = &existing {
            for m in &em.modules {
                let removed: Vec<CourseLesson> = m
                    .lessons
                    .iter()
                    .filter(|l| {
                        let key = if l.source_url.is_empty() {
                            l.id.clone()
                        } else {
                            l.source_url.clone()
                        };
                        !incoming_keys.contains(&key)
                    })
                    .map(|l| {
                        let mut cl = l.clone();
                        cl.status = "removed".to_string();
                        cl
                    })
                    .collect();
                if !removed.is_empty() {
                    modules.push(CourseModule {
                        id: m.id.clone(),
                        title: m.title.clone(),
                        lessons: removed,
                    });
                }
            }
        }

        let manifest = CourseManifest {
            schema_version: 1,
            id: course_id.clone(),
            title: self
                .collections
                .first()
                .map(|c| c.title.clone())
                .unwrap_or_default(),
            instructor: String::new(),
            subject: String::new(),
            classification: None,
            license: "personal-archive".to_string(),
            source_platform: self.source.platform.clone(),
            source_url: self.source.url.clone().unwrap_or_default(),
            archived_at: self.source.fetched_at.clone().unwrap_or_default(),
            assets: vec![],
            concepts: self.concepts.iter().map(|c| c.id.clone()).collect(),
            requires_plugins: vec![],
            modules,
        };

        std::fs::create_dir_all(&course_dir).map_err(|e| e.to_string())?;
        std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;

        // Lessons and their quiz payloads (incoming only; tombstones already exist on disk).
        for (mi, col) in self.collections.iter().enumerate() {
            for item_id in &col.items {
                if let Some(item) = self.item_by_id(item_id) {
                    let module_id = format!("Module_{}", mi + 1);
                    let lesson_id = index
                        .lesson_id_for(&item_key(item))
                        .unwrap_or_else(|| safe_segment(&item.id));
                    let lesson_dir = course_dir.join(&module_id).join(&lesson_id);
                    std::fs::create_dir_all(&lesson_dir).map_err(|e| e.to_string())?;
                    if let Some(body) = &item.body {
                        std::fs::write(lesson_dir.join("lesson.md"), body).map_err(|e| e.to_string())?;
                    }
                    if !item.exercises.is_empty() {
                        let questions: Vec<QuizQuestion> = item
                            .exercises
                            .iter()
                            .filter_map(|eid| self.exercise_by_id(eid))
                            .map(exercise_to_quiz_question)
                            .collect();
                        let quiz = QuizPayload {
                            schema_version: 1,
                            meta: QuizMeta {
                                title: item.title.clone().unwrap_or_default(),
                                description: String::new(),
                                course_id: Some(course_id.clone()),
                                lesson_id: Some(format!("{module_id}/{lesson_id}")),
                                source_platform: self.source.platform.clone(),
                                source_url: self.source.url.clone().unwrap_or_default(),
                                exported_at: String::new(),
                                graded: false,
                            },
                            questions,
                        };
                        let quiz_dir = lesson_dir.join("quiz_01");
                        std::fs::create_dir_all(&quiz_dir).map_err(|e| e.to_string())?;
                        std::fs::write(
                            quiz_dir.join("quiz.json"),
                            serde_json::to_string_pretty(&quiz).map_err(|e| e.to_string())?,
                        )
                        .map_err(|e| e.to_string())?;
                    }
                }
            }
        }
        Ok(manifest_path.display().to_string())
    }

    fn course_id(&self) -> String {
        let id = self
            .collections
            .first()
            .map(|c| c.id.as_str())
            .unwrap_or(self.source.platform.as_str());
        safe_segment(id)
    }

    fn item_by_id(&self, id: &str) -> Option<&ImportItem> {
        self.items.iter().find(|i| i.id == id)
    }

    fn exercise_by_id(&self, id: &str) -> Option<&Exercise> {
        self.exercises.iter().find(|e| e.id == id)
    }

    fn item_to_lesson(&self, item: &ImportItem, id: String) -> CourseLesson {
        let mut assets = Vec::new();
        if item.body.is_some() {
            assets.push(LessonAsset {
                asset_type: "notes".to_string(),
                file: "lesson.md".to_string(),
                html_file: None,
                source_platform: Some(self.source.platform.clone()),
                external_url: None,
                status: "archived".to_string(),
            });
        }
        for mid in &item.media {
            if let Some(m) = self.media.iter().find(|x| &x.id == mid) {
                let file = m
                    .asset
                    .clone()
                    .unwrap_or_else(|| format!("media/{}", safe_segment(&m.id)));
                assets.push(LessonAsset {
                    asset_type: m.kind.clone(),
                    file,
                    html_file: None,
                    source_platform: None,
                    external_url: Some(m.url.clone()),
                    status: "pending".to_string(),
                });
            }
        }
        if !item.exercises.is_empty() {
            assets.push(LessonAsset {
                asset_type: "quiz".to_string(),
                file: "quiz_01/quiz.json".to_string(),
                html_file: None,
                source_platform: Some(self.source.platform.clone()),
                external_url: None,
                status: "archived".to_string(),
            });
        }
        CourseLesson {
            id,
            title: item.title.clone().unwrap_or_else(|| item.id.clone()),
            source_url: item.source_url.clone().unwrap_or_default(),
            status: String::new(),
            assets,
        }
    }
}

/// Identity key for a content item: its stable source URL, falling back to its id.
fn item_key(item: &ImportItem) -> String {
    item.source_url
        .clone()
        .unwrap_or_else(|| item.id.clone())
}

/// Index of existing lessons in a course manifest, keyed by identity (source URL or id).
struct ExistingIndex {
    map: HashMap<String, String>,
}

impl ExistingIndex {
    fn from_manifest(manifest: Option<&CourseManifest>) -> Self {
        let mut map = HashMap::new();
        if let Some(m) = manifest {
            for module in &m.modules {
                for lesson in &module.lessons {
                    let key = if lesson.source_url.is_empty() {
                        lesson.id.clone()
                    } else {
                        lesson.source_url.clone()
                    };
                    map.entry(key).or_insert_with(|| lesson.id.clone());
                }
            }
        }
        ExistingIndex { map }
    }

    fn lesson_id_for(&self, key: &str) -> Option<String> {
        self.map.get(key).cloned()
    }
}

/// Convert a content-model `Exercise` into a SPEC `QuizQuestion` (best-effort, common kinds).
fn exercise_to_quiz_question(ex: &Exercise) -> QuizQuestion {
    let payload = ex.payload.clone().unwrap_or(serde_json::Value::Null);
    let answer = ex.answer.clone().unwrap_or(serde_json::Value::Null);
    let mut q = QuizQuestion {
        id: ex.id.clone(),
        question: ex.prompt.clone().unwrap_or_default(),
        question_type: String::new(),
        body: None,
        options: Vec::new(),
        correct: Vec::new(),
        columns: Vec::new(),
        rows: Vec::new(),
        feedback: String::new(),
        images: Vec::new(),
        concepts: ex.concepts.clone(),
    };
    match normalize_kind(&ex.kind).as_str() {
        "choice.single" => {
            q.question_type = "radio".to_string();
            q.options = str_array(&payload, "options");
            q.correct = str_array(&answer, "correct");
        }
        "choice.multiple" => {
            q.question_type = "checkbox".to_string();
            q.options = str_array(&payload, "options");
            q.correct = str_array(&answer, "correct");
        }
        "text.short" => {
            q.question_type = "text".to_string();
            q.correct = str_array(&answer, "correct");
        }
        "context" => {
            q.question_type = "context".to_string();
            q.body = ex.prompt.clone();
        }
        other => {
            q.question_type = "context".to_string();
            q.body = Some(format!("[{other} not yet converted]"));
        }
    }
    q
}

fn str_array(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|e| e.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn safe_segment(s: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in s.trim().to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "item".to_string()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bundle() -> ImportBundle {
        ImportBundle {
            schema_version: IMPORT_BUNDLE_SCHEMA_VERSION,
            source: ImportSource {
                platform: "thinkific".to_string(),
                url: Some("https://school.com/courses/x".to_string()),
                fetched_at: None,
                content_hash: None,
            },
            concepts: vec![ImportConcept {
                id: "de:grammar:gender".to_string(),
                label: "Noun Gender".to_string(),
            }],
            collections: vec![ImportCollection {
                id: "c1".to_string(),
                title: "German A1".to_string(),
                level: Some("A1".to_string()),
                items: vec!["lesson-1".to_string()],
            }],
            items: vec![ImportItem {
                id: "lesson-1".to_string(),
                kind: "lesson".to_string(),
                title: Some("Noun gender".to_string()),
                source_url: Some("https://school.com/lessons/1".to_string()),
                body: Some("Nouns have gender.".to_string()),
                media: vec!["m1".to_string()],
                exercises: vec!["ex-1".to_string()],
                activity: None,
            }],
            exercises: vec![serde_json::from_value(serde_json::json!({
                "id": "ex-1",
                "kind": "radio"
            }))
            .unwrap()],
            media: vec![ImportMedia {
                id: "m1".to_string(),
                kind: "video".to_string(),
                asset: Some("video.mp4".to_string()),
                resolver: Some("wistia".to_string()),
                url: "https://fast.wistia.com/…".to_string(),
                clip: None,
            }],
        }
    }

    #[test]
    fn bundle_round_trips_and_validates() {
        let bundle = sample_bundle();
        bundle.validate().unwrap();
        let json = serde_json::to_string(&bundle).unwrap();
        let back: ImportBundle = serde_json::from_str(&json).unwrap();
        assert_eq!(back, bundle);
    }

    #[test]
    fn validate_rejects_dangling_media_and_exercise_refs() {
        let mut bundle = sample_bundle();
        bundle.items[0].media = vec!["missing-media".to_string()];
        assert!(bundle.validate().is_err());

        let mut bundle = sample_bundle();
        bundle.items[0].exercises = vec!["missing-exercise".to_string()];
        assert!(bundle.validate().is_err());
    }

    #[test]
    fn validate_rejects_unknown_schema_version() {
        let mut bundle = sample_bundle();
        bundle.schema_version = 99;
        assert!(bundle.validate().unwrap_err().contains("unsupported import bundle schema"));
    }

    #[test]
    fn normalize_maps_aliases() {
        let mut bundle = sample_bundle();
        bundle.normalize();
        assert_eq!(bundle.exercises[0].kind, "choice.single");
    }

    #[test]
    fn write_archive_materializes_spec_files() {
        let dir = std::env::temp_dir().join(format!("anamnesis-import-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let manifest_path = sample_bundle().write_archive(&dir).unwrap();
        assert!(Path::new(&manifest_path).exists());

        let course_json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        assert_eq!(course_json["id"], "c1");
        assert_eq!(course_json["modules"][0]["lessons"][0]["title"], "Noun gender");

        let lesson_md = dir.join("courses/c1/Module_1/lesson-1/lesson.md");
        assert_eq!(std::fs::read_to_string(&lesson_md).unwrap(), "Nouns have gender.");

        let quiz_path = dir.join("courses/c1/Module_1/lesson-1/quiz_01/quiz.json");
        let quiz: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&quiz_path).unwrap()).unwrap();
        // `radio` alias normalises to choice.single -> SPEC `radio` question type
        assert_eq!(quiz["questions"][0]["type"], "radio");

        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bundle_with(entries: &[(&str, &str)]) -> ImportBundle {
        let ids: Vec<&str> = entries.iter().map(|(id, _)| *id).collect();
        let item_vals: Vec<serde_json::Value> = entries
            .iter()
            .map(|(id, url)| {
                serde_json::json!({
                    "id": id,
                    "kind": "lesson",
                    "title": id,
                    "sourceUrl": url,
                    "body": format!("body of {id}"),
                    "media": [],
                    "exercises": []
                })
            })
            .collect();
        serde_json::from_value(serde_json::json!({
            "schemaVersion": 1,
            "source": { "platform": "thinkific", "url": "https://x/course" },
            "collections": [ { "id": "c1", "title": "Course", "items": ids } ],
            "items": item_vals,
            "exercises": [],
            "media": []
        }))
        .unwrap()
    }

    #[test]
    fn write_archive_is_idempotent_and_tombstones_removed() {
        let dir = std::env::temp_dir().join(format!("anamnesis-merge-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        // Write two lessons, then write the same bundle again -> no duplicates.
        bundle_with(&[("a", "https://x/a"), ("b", "https://x/b")])
            .write_archive(&dir)
            .unwrap();
        bundle_with(&[("a", "https://x/a"), ("b", "https://x/b")])
            .write_archive(&dir)
            .unwrap();

        // Now re-archive with only "a"; "b" must be tombstoned, not deleted.
        bundle_with(&[("a", "https://x/a")]).write_archive(&dir).unwrap();

        let manifest_path = dir.join("courses/c1/course.json");
        let manifest: CourseManifest =
            serde_json::from_str(&std::fs::read_to_string(&manifest_path).unwrap()).unwrap();
        let lessons: Vec<(String, String, String)> = manifest
            .modules
            .iter()
            .flat_map(|m| m.lessons.iter())
            .map(|l| (l.id.clone(), l.status.clone(), l.source_url.clone()))
            .collect();

        assert_eq!(lessons.len(), 2, "no duplicates, b kept as tombstone");
        assert!(lessons.iter().any(|(id, st, _)| id == "a" && st.is_empty()));
        assert!(lessons.iter().any(|(id, st, _)| id == "b" && st == "removed"));

        // Tombstoned lesson's files are still on disk.
        assert!(dir.join("courses/c1/Module_1/b/lesson.md").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
