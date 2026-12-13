//! `lib.rs` — Thin Tauri v2 command layer connecting the Svelte 5 UI to `anamnesis-core`.
//!
//! Every `#[tauri::command]` below is callable directly from JavaScript via `invoke(...)`.

mod bridge_server;

use anamnesis_core::events::{
    append_events, compute_streak_summary, load_events, now_iso, LearningEvent, StreakSummary,
};
use anamnesis_core::fsrs::{derive_card_states, CardMemoryState};
use anamnesis_core::loci::{load_loci_world, LociWorldSnapshot};
use anamnesis_core::spec::{
    list_course_summaries, load_course, read_lesson_markdown, read_quiz_file, resolve_course_file,
    CourseManifest, CourseSummary, QuizPayload,
};
use anamnesis_core::{default_archive_root, ensure_archive_layout};
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use tauri::State;

/// Shared app state guarded by `RwLock` so both Tauri commands and the background
/// `127.0.0.1:47291` companion bridge always read the same archive & Loci folders.
pub struct AppState {
    pub archive_root: Arc<RwLock<PathBuf>>,
    pub loci_root: Arc<RwLock<PathBuf>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigSnapshot {
    pub archive_root: String,
    pub loci_root: String,
    pub bridge_url: String,
    pub app_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PracticeCard {
    pub card_key: String,
    pub course_id: String,
    pub course_title: String,
    pub lesson_id: String,
    pub question: String,
    pub answer: String,
    pub feedback: String,
    pub is_due: bool,
    pub stability_days: f64,
}

/// Auto-discover `world/loci` relative to the archive root or project workspace.
fn discover_loci_root(archive_root: &PathBuf) -> PathBuf {
    let in_archive = archive_root.join("world").join("loci");
    if in_archive.exists() {
        return in_archive;
    }
    // During local development (`desktop/src-tauri`), walk up to repo root `world/loci`
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors() {
            let candidate = ancestor.join("world").join("loci");
            if candidate.exists() {
                return candidate;
            }
        }
    }
    in_archive
}

#[tauri::command]
fn get_app_config(state: State<'_, AppState>) -> Result<AppConfigSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?;
    Ok(AppConfigSnapshot {
        archive_root: archive_root.to_string_lossy().to_string(),
        loci_root: loci_root.to_string_lossy().to_string(),
        bridge_url: format!("http://{}", bridge_server::BRIDGE_ADDR),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
    })
}

#[tauri::command]
fn set_archive_root(state: State<'_, AppState>, new_path: String) -> Result<AppConfigSnapshot, String> {
    let path = PathBuf::from(new_path.trim());
    ensure_archive_layout(&path)?;
    {
        let mut guard = state.archive_root.write().map_err(|e| e.to_string())?;
        *guard = path.clone();
    }
    {
        let mut loci_guard = state.loci_root.write().map_err(|e| e.to_string())?;
        *loci_guard = discover_loci_root(&path);
    }
    get_app_config(state)
}

#[tauri::command]
fn list_courses(state: State<'_, AppState>) -> Result<Vec<CourseSummary>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    list_course_summaries(&root)
}

#[tauri::command]
fn get_course(state: State<'_, AppState>, course_id: String) -> Result<CourseManifest, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    load_course(&root, &course_id)
}

#[tauri::command]
fn get_lesson_markdown(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<String, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    read_lesson_markdown(&root, &course_id, &module_id, &lesson_id)
}

#[tauri::command]
fn get_quiz(
    state: State<'_, AppState>,
    course_id: String,
    relative_quiz_path: String,
) -> Result<QuizPayload, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    read_quiz_file(&root, &course_id, &relative_quiz_path)
}

#[tauri::command]
fn resolve_asset_path(
    state: State<'_, AppState>,
    course_id: String,
    relative_path: String,
) -> Result<String, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let path = resolve_course_file(&root, &course_id, &relative_path)?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn get_loci_world(state: State<'_, AppState>) -> Result<LociWorldSnapshot, String> {
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?;
    Ok(load_loci_world(&loci_root))
}

#[tauri::command]
fn get_streak_summary(state: State<'_, AppState>) -> Result<StreakSummary, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let events = load_events(&root)?;
    Ok(compute_streak_summary(&events, Local::now().date_naive()))
}

#[tauri::command]
fn record_event(state: State<'_, AppState>, mut event: LearningEvent) -> Result<StreakSummary, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    if event.timestamp.is_empty() {
        event.timestamp = now_iso();
    }
    if event.id.is_empty() {
        event.id = format!("desktop-{}", Utc::now().timestamp_millis());
    }
    append_events(&root, &[event])?;
    let events = load_events(&root)?;
    Ok(compute_streak_summary(&events, Local::now().date_naive()))
}

/// Build FSRS practice flashcards automatically from every archived graded `quiz.json`
/// across all courses so Loci characters can quiz the learner right away!
#[tauri::command]
fn list_practice_cards(state: State<'_, AppState>) -> Result<Vec<PracticeCard>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let events = load_events(&root)?;
    let memory: HashMap<String, CardMemoryState> = derive_card_states(&events, Utc::now());
    let courses = anamnesis_core::spec::scan_courses(&root)?;
    let mut cards = Vec::new();

    for course in courses {
        for module in &course.modules {
            for lesson in &module.lessons {
                for asset in &lesson.assets {
                    if asset.asset_type != "quiz" || asset.status != "archived" || asset.file.is_empty() {
                        continue;
                    }
                    let rel = format!("{}/{}/{}", module.id, lesson.id, asset.file);
                    let Ok(quiz) = read_quiz_file(&root, &course.id, &rel) else {
                        continue;
                    };
                    for q in quiz.questions {
                        if q.question_type == "context" || q.correct.is_empty() {
                            continue;
                        }
                        let lesson_key = format!("{}/{}", module.id, lesson.id);
                        let card_key = format!("{}/{}/{}", course.id, lesson_key, q.id);
                        let mem = memory.get(&card_key);
                        cards.push(PracticeCard {
                            card_key,
                            course_id: course.id.clone(),
                            course_title: course.title.clone(),
                            lesson_id: lesson_key,
                            question: q.question,
                            answer: q.correct.join(" / "),
                            feedback: q.feedback,
                            is_due: mem.map(|m| m.is_due).unwrap_or(true),
                            stability_days: mem.map(|m| m.stability_days).unwrap_or(0.0),
                        });
                    }
                }
            }
        }
    }

    // Show due cards first!
    cards.sort_by(|a, b| b.is_due.cmp(&a.is_due));
    Ok(cards)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let archive_path = default_archive_root();
    let _ = ensure_archive_layout(&archive_path);
    let loci_path = discover_loci_root(&archive_path);

    let archive_arc = Arc::new(RwLock::new(archive_path));
    let loci_arc = Arc::new(RwLock::new(loci_path));

    // Launch the loopback HTTP bridge (`127.0.0.1:47291`) for Firefox Extension & Godot
    bridge_server::start_bridge_server(Arc::clone(&archive_arc), Arc::clone(&loci_arc));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            archive_root: archive_arc,
            loci_root: loci_arc,
        })
        .invoke_handler(tauri::generate_handler![
            get_app_config,
            set_archive_root,
            list_courses,
            get_course,
            get_lesson_markdown,
            get_quiz,
            resolve_asset_path,
            get_loci_world,
            get_streak_summary,
            record_event,
            list_practice_cards,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Anamnesis desktop application");
}
