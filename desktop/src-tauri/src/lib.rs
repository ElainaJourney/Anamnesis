//! `lib.rs` — Thin Tauri v2 command layer connecting the Svelte 5 UI to `anamnesis-core`.
//!
//! Every `#[tauri::command]` below is callable directly from JavaScript via `invoke(...)`.

mod bridge_server;
mod freenet_sidecar;
mod onnx_runtime;
mod p2p_iroh;
mod updater_service;

use crate::freenet_sidecar::{FreenetSidecarHandle, FreenetSidecarStatus};
use crate::onnx_runtime::OnnxRuntimeStatus;
use crate::p2p_iroh::{IrohNodeStatus, IrohP2pHandle};

use anamnesis_core::analysis::{
    build_catalog, build_lesson_catalog, compute_lesson_overlaps, compute_overlaps, detect_series,
    search_library_clips, CourseOverlap, CourseSeries, LessonOverlap, LibraryAnalysis,
    LibraryClipHit,
};
use anamnesis_core::classification::{
    list_udc_wings, normalize_udc_code, search_udc_catalog, UdcClassification, UdcEntry,
};
use anamnesis_core::config::{
    default_config_path, load_config, save_config, LastOpenedLesson, UserConfig,
};
use anamnesis_core::content::{BeatAnchor, ContentSource, Exercise};
use anamnesis_core::decks::{
    add_card_to_deck, import_anki_text_file, list_decks, DeckImportResult,
};
use anamnesis_core::events::{
    append_events, compute_course_progress, compute_streak_summary, load_events, now_iso,
    CourseProgressSnapshot, LearningEvent, StreakSummary,
};
use anamnesis_core::freenet::{
    load_seed_bank, publish_feed_post_contract, publish_profile_contract,
    record_watched_file_for_seeding, save_seed_bank_config, save_seed_bank_settings,
    set_seed_item_pinned, SeedBankSnapshot,
};
use anamnesis_core::fsrs::{derive_card_states, CardMemoryState};
use anamnesis_core::loci::{load_loci_world, LociWorldSnapshot};
use anamnesis_core::migrate::{
    archive_uses_downloads_relay, diagnose_archive_health, fold_extension_events_outbox,
    inspect_migration_plan, migrate_archive, read_moved_pointer, repair_archive_issue_for_user,
    resolve_downloads_staging_root,
    sweep_downloads_inbox_for_user, ArchiveHealthReport, InboxSweepReport, MigrationPlan,
    MigrationReport,
};
use anamnesis_core::network::{
    load_network_config, probe_all_transports, save_network_config, NetworkConfig, PeerSyncOutcome,
    TransportStatus,
};
use anamnesis_core::pdf::{extract_pages, extract_text};
use anamnesis_core::plugins::{
    install_catalog_plugin, install_plugin_from_course, load_plugin_registry_snapshot,
    uninstall_plugin, InstalledPluginRecord, PluginRegistrySnapshot,
};
use anamnesis_core::practice::{
    append_creator_signal, generated_vtt_path, load_creator_signals, match_utterance_to_beat,
    score_pronunciation_transcript, BeatMatchOutcome, CommunityBridgeEntry, CreatorSignal,
    KnowledgeGap, PronunciationReport,
};
use anamnesis_core::profiles::{
    create_user_profile, ensure_profiles_initialized, load_saved_quiz_state, save_quiz_state,
    sync_profile_metadata, ProfilesSnapshot, SavedQuizState,
};
use anamnesis_core::social::{
    build_my_profile_card, create_post, decode_invite_code, load_friends, load_or_create_identity,
    load_posts, load_social_snapshot, remove_friend, save_identity, send_cheer,
    upsert_friend_from_card, CommunityPost, SocialSnapshot,
};
use anamnesis_core::spec::{
    list_course_summaries, list_lesson_quizzes, load_course, read_lesson_markdown, read_quiz_file,
    resolve_course_file, save_course_classification, CourseManifest, CourseSummary,
    LessonQuizEntry, QuizPayload,
};
use anamnesis_core::updater::{AvailableUpdate, UpdateCheckReport};
use anamnesis_core::worksheet::{parse_worksheet_pages, worksheet_to_exercises};
use anamnesis_core::ensure_archive_layout;
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, State, WindowEvent};

/// Shared app state guarded by `RwLock` so both Tauri commands and the background
/// `127.0.0.1:47291` companion bridge always read the same archive & Loci folders.
pub struct AppState {
    pub archive_root: Arc<RwLock<PathBuf>>,
    pub user_state_root: Arc<RwLock<PathBuf>>,
    pub loci_root: Arc<RwLock<PathBuf>>,
    pub config: Arc<RwLock<UserConfig>>,
    pub config_path: PathBuf,
    pub iroh_p2p: IrohP2pHandle,
    pub freenet: FreenetSidecarHandle,
    pub quitting_explicitly: Arc<AtomicBool>,
}

fn show_and_focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

fn fallback_tray_icon() -> Image<'static> {
    let size = 16usize;
    let mut rgba = vec![0u8; size * size * 4];
    for y in 0..size {
        for x in 0..size {
            let dx = (x as i32 - 7).abs();
            let dy = (y as i32 - 7).abs();
            let i = (y * size + x) * 4;
            if dx + dy <= 6 {
                // Cosmic cyan diamond over deep purple rim
                if dx + dy <= 4 {
                    rgba[i] = 0x17;
                    rgba[i + 1] = 0xe8;
                    rgba[i + 2] = 0xe2;
                } else {
                    rgba[i] = 0x2b;
                    rgba[i + 1] = 0x1c;
                    rgba[i + 2] = 0x54;
                }
                rgba[i + 3] = 0xff;
            }
        }
    }
    Image::new_owned(rgba, size as u32, size as u32)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigSnapshot {
    pub archive_root: String,
    pub user_state_root: String,
    pub active_user_id: String,
    pub user_state_root_override: Option<String>,
    pub loci_root: String,
    pub bridge_url: String,
    pub app_version: String,
    pub theme: String,
    pub playback_rate: f64,
    pub setup_complete: bool,
    pub previous_archive_roots: Vec<String>,
    pub downloads_staging_folder: String,
    pub uses_downloads_relay: bool,
    pub last_migrated_at: Option<String>,
    pub last_opened: Option<LastOpenedLesson>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PracticeCard {
    pub card_key: String,
    pub course_id: String,
    pub course_title: String,
    pub udc_code: String,
    pub lesson_id: String,
    pub source_type: String,
    pub question: String,
    pub answer: String,
    pub feedback: String,
    pub is_due: bool,
    pub reps: u32,
    pub stability_days: f64,
}

/// Auto-discover `world/loci` relative to the archive root or project workspace.
fn discover_loci_root(archive_root: &Path) -> PathBuf {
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

pub(crate) fn fallback_local_state_dir(config_path: &Path) -> PathBuf {
    config_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("local-state")
}

fn snapshot_config(state: &AppState) -> Result<AppConfigSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    let user_state_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?;
    let cfg = state.config.read().map_err(|e| e.to_string())?;
    let staging = resolve_downloads_staging_root(&cfg.downloads_staging_folder);
    let uses_relay = archive_uses_downloads_relay(&archive_root, &staging);
    Ok(AppConfigSnapshot {
        archive_root: archive_root.to_string_lossy().to_string(),
        user_state_root: user_state_root.to_string_lossy().to_string(),
        active_user_id: cfg.active_user_id.clone(),
        user_state_root_override: cfg.user_state_root_override.clone(),
        loci_root: loci_root.to_string_lossy().to_string(),
        bridge_url: format!("http://{}", bridge_server::BRIDGE_ADDR),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        theme: cfg.theme.clone(),
        playback_rate: cfg.playback_rate,
        setup_complete: cfg.setup_complete,
        previous_archive_roots: cfg.previous_archive_roots.clone(),
        downloads_staging_folder: staging.to_string_lossy().to_string(),
        uses_downloads_relay: uses_relay,
        last_migrated_at: cfg.last_migrated_at.clone(),
        last_opened: cfg.last_opened.clone(),
    })
}

fn apply_archive_root_internal(state: &AppState, path: PathBuf) -> Result<(), String> {
    let _ = ensure_archive_layout(&path);
    let fallback = fallback_local_state_dir(&state.config_path);
    let (wanted_user, state_override) = {
        let cfg = state.config.read().map_err(|e| e.to_string())?;
        (
            cfg.active_user_id.clone(),
            cfg.user_state_root_override.clone(),
        )
    };
    let profiles = ensure_profiles_initialized(
        &path,
        &wanted_user,
        state_override.as_deref(),
        &fallback,
    )?;
    let user_state_path = PathBuf::from(&profiles.user_state_root);

    {
        let mut guard = state.archive_root.write().map_err(|e| e.to_string())?;
        *guard = path.clone();
    }
    {
        let mut user_guard = state.user_state_root.write().map_err(|e| e.to_string())?;
        *user_guard = user_state_path;
    }
    {
        let mut loci_guard = state.loci_root.write().map_err(|e| e.to_string())?;
        *loci_guard = discover_loci_root(&path);
    }
    let staging_cfg = {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        cfg.archive_root = path.to_string_lossy().to_string();
        cfg.active_user_id = profiles.active_user_id;
        cfg.setup_complete = true;
        save_config(&state.config_path, &cfg)?;
        cfg.downloads_staging_folder.clone()
    };
    let staging = resolve_downloads_staging_root(&staging_cfg);
    let current_user_root = PathBuf::from(&profiles.user_state_root);
    let _ = fold_extension_events_outbox(&staging, &current_user_root);
    state.iroh_p2p.reload_for_active_user();
    state.freenet.reload_for_active_user();
    Ok(())
}

#[tauri::command]
fn get_app_config(state: State<'_, AppState>) -> Result<AppConfigSnapshot, String> {
    snapshot_config(&state)
}

fn allow_archive_asset_scope(app: &AppHandle, path: &Path) {
    let _ = app.asset_protocol_scope().allow_directory(path, true);
}

#[tauri::command]
fn set_archive_root(
    app: AppHandle,
    state: State<'_, AppState>,
    new_path: String,
) -> Result<AppConfigSnapshot, String> {
    let path = PathBuf::from(new_path.trim());
    allow_archive_asset_scope(&app, &path);
    apply_archive_root_internal(&state, path)?;
    snapshot_config(&state)
}

#[tauri::command]
fn update_user_preferences(
    state: State<'_, AppState>,
    theme: Option<String>,
    playback_rate: Option<f64>,
    setup_complete: Option<bool>,
    last_opened: Option<LastOpenedLesson>,
) -> Result<AppConfigSnapshot, String> {
    {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        if let Some(t) = theme {
            if t == "dark" || t == "light" {
                cfg.theme = t;
            }
        }
        if let Some(rate) = playback_rate {
            if (0.5..=3.0).contains(&rate) {
                cfg.playback_rate = rate;
            }
        }
        if let Some(done) = setup_complete {
            cfg.setup_complete = done;
        }
        if let Some(last) = last_opened {
            cfg.last_opened = Some(last);
        }
        save_config(&state.config_path, &cfg)?;
    }
    snapshot_config(&state)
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
fn get_course_progress(
    state: State<'_, AppState>,
    course_id: String,
) -> Result<CourseProgressSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let events = load_events(&user_root)?;
    Ok(compute_course_progress(&events, &course_id))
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
fn get_lesson_quizzes(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<Vec<LessonQuizEntry>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    list_lesson_quizzes(&root, &course_id, &module_id, &lesson_id)
}

#[tauri::command]
fn resolve_asset_path(
    state: State<'_, AppState>,
    course_id: String,
    relative_path: String,
) -> Result<String, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let path = resolve_course_file(&root, &course_id, &relative_path)?;
    // Only resolve to a real file so callers (the lesson video/PDF/audio players) never
    // render a broken element for an asset that is still missing on disk.
    if !path.is_file() {
        return Err(format!("Asset not found: {}", relative_path));
    }
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn get_loci_world(state: State<'_, AppState>) -> Result<LociWorldSnapshot, String> {
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?;
    Ok(load_loci_world(&loci_root))
}

#[tauri::command]
fn get_streak_summary(state: State<'_, AppState>) -> Result<StreakSummary, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let events = load_events(&user_root)?;
    Ok(compute_streak_summary(&events, Local::now().date_naive()))
}

#[tauri::command]
fn record_event(state: State<'_, AppState>, mut event: LearningEvent) -> Result<StreakSummary, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    if event.timestamp.is_empty() {
        event.timestamp = now_iso();
    }
    if event.id.is_empty() {
        event.id = format!("desktop-{}", Utc::now().timestamp_millis());
    }
    append_events(&user_root, &[event])?;
    let events = load_events(&user_root)?;
    Ok(compute_streak_summary(&events, Local::now().date_naive()))
}

#[tauri::command]
fn add_custom_flashcard(
    state: State<'_, AppState>,
    deck_title: String,
    front: String,
    back: String,
    notes: String,
) -> Result<usize, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let deck = add_card_to_deck(&user_root, &deck_title, &front, &back, &notes)?;
    Ok(deck.cards.len())
}

#[tauri::command]
fn import_deck_file(
    state: State<'_, AppState>,
    file_path: String,
    deck_title: Option<String>,
) -> Result<DeckImportResult, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    import_anki_text_file(&user_root, Path::new(file_path.trim()), deck_title.as_deref())
}

/// Shared helper used by BOTH the Desktop Practice UI (`list_practice_cards`) and the
/// local companion bridge (`GET /api/v1/practice`) so Godot's 3D Hex Flashcard Totems
/// receive the shared courses + merged decks paired strictly with this learner's FSRS state!
pub fn collect_practice_cards(
    archive_root: &Path,
    user_state_root: &Path,
) -> Result<Vec<PracticeCard>, String> {
    let events = load_events(user_state_root)?;
    let memory: HashMap<String, CardMemoryState> = derive_card_states(&events, Utc::now());
    let courses = anamnesis_core::spec::scan_courses(archive_root)?;
    let summaries = list_course_summaries(archive_root).unwrap_or_default();
    let udc_by_course: HashMap<String, String> = summaries
        .into_iter()
        .filter_map(|s| s.classification.map(|c| (s.id, c.code)))
        .collect();
    let mut cards = Vec::new();

    // 1. Cards derived from archived shared course quizzes
    for course in courses {
        let course_udc = udc_by_course.get(&course.id).cloned().unwrap_or_default();
        for module in &course.modules {
            for lesson in &module.lessons {
                let Ok(quiz_entries) =
                    list_lesson_quizzes(archive_root, &course.id, &module.id, &lesson.id)
                else {
                    continue;
                };
                for entry in quiz_entries {
                    let Some(quiz) = entry.quiz else {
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
                            udc_code: course_udc.clone(),
                            lesson_id: lesson_key,
                            source_type: "quiz".to_string(),
                            question: q.question,
                            answer: q.correct.join(" / "),
                            feedback: q.feedback,
                            is_due: mem.map(|m| m.is_due).unwrap_or(true),
                            reps: mem.map(|m| m.reps).unwrap_or(0),
                            stability_days: mem.map(|m| m.stability_days).unwrap_or(0.0),
                        });
                    }
                }
            }
        }
    }

    // 2. Cards from personal `<user_state_root>/decks/` AND shared `<archive_root>/decks/`
    let mut seen_deck_keys = HashSet::new();
    let mut deck_sources = vec![user_state_root.to_path_buf()];
    if user_state_root != archive_root {
        deck_sources.push(archive_root.to_path_buf());
    }
    for deck_root in deck_sources {
        if let Ok(decks) = list_decks(&deck_root) {
            for deck in decks {
                for c in deck.cards {
                    let card_key = format!("deck/{}/{}", deck.id, c.id);
                    if !seen_deck_keys.insert(card_key.clone()) {
                        continue;
                    }
                    let mem = memory.get(&card_key);
                    cards.push(PracticeCard {
                        card_key,
                        course_id: format!("deck:{}", deck.id),
                        course_title: deck.title.clone(),
                        udc_code: "8".to_string(),
                        lesson_id: "deck".to_string(),
                        source_type: "deck".to_string(),
                        question: c.front,
                        answer: c.back,
                        feedback: c.notes,
                        is_due: mem.map(|m| m.is_due).unwrap_or(true),
                        reps: mem.map(|m| m.reps).unwrap_or(0),
                        stability_days: mem.map(|m| m.stability_days).unwrap_or(0.0),
                    });
                }
            }
        }
    }

    // Show due cards first, then newer/shorter-stability cards first
    cards.sort_by(|a, b| {
        b.is_due
            .cmp(&a.is_due)
            .then_with(|| a.stability_days.total_cmp(&b.stability_days))
    });
    Ok(cards)
}

#[tauri::command]
fn list_practice_cards(state: State<'_, AppState>) -> Result<Vec<PracticeCard>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    collect_practice_cards(&archive_root, &user_root)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkStatusSnapshot {
    pub config: NetworkConfig,
    pub transports: Vec<TransportStatus>,
    pub iroh: IrohNodeStatus,
    pub freenet: FreenetSidecarStatus,
}

#[tauri::command]
fn get_social_snapshot(state: State<'_, AppState>) -> Result<SocialSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    load_social_snapshot(&user_root)
}

#[tauri::command]
fn update_local_identity(
    state: State<'_, AppState>,
    display_name: Option<String>,
    avatar_emoji: Option<String>,
    share_streaks: Option<bool>,
    p2p_endpoint: Option<String>,
) -> Result<SocialSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let (active_id, state_override) = {
        let cfg = state.config.read().map_err(|e| e.to_string())?;
        (cfg.active_user_id.clone(), cfg.user_state_root_override.clone())
    };
    let mut id = load_or_create_identity(&user_root)?;
    if let Some(name) = display_name {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            id.display_name = trimmed.to_string();
        }
    }
    if let Some(emoji) = avatar_emoji {
        let trimmed = emoji.trim();
        if !trimmed.is_empty() {
            id.avatar_emoji = trimmed.to_string();
        }
    }
    if let Some(share) = share_streaks {
        id.share_streaks = share;
    }
    if let Some(ep) = p2p_endpoint {
        id.p2p_endpoint = ep.trim().to_string();
    }
    id.updated_at = now_iso();
    save_identity(&user_root, &id)?;
    if let Ok(card) = build_my_profile_card(&user_root, &id) {
        let _ = publish_profile_contract(&user_root, &card);
        state.freenet.trigger_flush_async();
    }
    let fallback = fallback_local_state_dir(&state.config_path);
    sync_profile_metadata(
        &archive_root,
        &active_id,
        &id.display_name,
        &id.avatar_emoji,
        state_override.as_deref(),
        &fallback,
    );
    load_social_snapshot(&user_root)
}

#[tauri::command]
fn add_friend_by_invite(
    state: State<'_, AppState>,
    invite_code: String,
) -> Result<SocialSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let card = decode_invite_code(&invite_code)?;
    upsert_friend_from_card(&user_root, &card, "invite")?;
    load_social_snapshot(&user_root)
}

#[tauri::command]
fn remove_friend_by_id(
    state: State<'_, AppState>,
    peer_id: String,
) -> Result<SocialSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let _ = remove_friend(&user_root, peer_id.trim())?;
    load_social_snapshot(&user_root)
}

#[tauri::command]
fn send_friend_cheer(
    state: State<'_, AppState>,
    to_peer_id: String,
    emoji: String,
    message: String,
) -> Result<SocialSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let _ = send_cheer(&user_root, to_peer_id.trim(), &emoji, &message)?;
    // Best-effort instant encrypted `iroh` P2P delivery (non-blocking!) if friend has an iroh ticket
    if let Ok(friends) = load_friends(&user_root) {
        if let Some(friend) = friends.into_iter().find(|f| f.peer_id == to_peer_id.trim()) {
            if !friend.iroh_node_id.trim().is_empty() {
                state.iroh_p2p.trigger_friend_sync_async(
                    friend.iroh_node_id,
                    friend.iroh_relay_url,
                    friend.peer_id,
                );
            }
        }
    }
    load_social_snapshot(&user_root)
}

#[tauri::command]
fn get_network_status(state: State<'_, AppState>) -> Result<NetworkStatusSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let config = load_network_config(&user_root);
    let iroh = state.iroh_p2p.status();
    let freenet = state.freenet.status();
    let mut transports = probe_all_transports(&config);
    for t in &mut transports {
        if t.id == "iroh" {
            t.reachable = iroh.online;
            if iroh.enabled && iroh.online {
                t.summary = if iroh.relay_url.is_empty() {
                    "Encrypted QUIC P2P online (NAT traversal ready — zero port forwarding or VPN needed).".to_string()
                } else {
                    "Encrypted QUIC P2P online with relay fallback — friends can sync from any network!".to_string()
                };
            } else if iroh.enabled {
                t.summary = iroh
                    .last_error
                    .clone()
                    .unwrap_or_else(|| "Starting encrypted iroh QUIC endpoint...".to_string());
            }
        } else if t.id == "freenet" {
            t.reachable = freenet.online;
            if freenet.enabled && freenet.online {
                t.summary = if freenet.mode == "managedSidecar" {
                    "Community Network online (managed local Freenet node).".to_string()
                } else {
                    "Community Network online (attached to local Freenet node).".to_string()
                };
            } else if freenet.enabled {
                t.summary = format!(
                    "Active via local mirror & P2P ({} contract(s), {} queued) — syncs automatically when a Freenet node connects.",
                    freenet.local_contracts, freenet.pending_outbox
                );
            }
        }
    }
    Ok(NetworkStatusSnapshot {
        config,
        transports,
        iroh,
        freenet,
    })
}

#[tauri::command]
fn save_network_settings(
    state: State<'_, AppState>,
    new_config: NetworkConfig,
) -> Result<NetworkStatusSnapshot, String> {
    {
        let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
        save_network_config(&user_root, &new_config)?;
    }
    state.iroh_p2p.refresh_from_config();
    state.freenet.refresh_from_config();
    get_network_status(state)
}

#[tauri::command]
fn get_udc_wings() -> Vec<UdcEntry> {
    list_udc_wings()
}

#[tauri::command]
fn search_udc(query: String) -> Vec<UdcEntry> {
    search_udc_catalog(&query)
}

#[tauri::command]
fn get_course_overlaps(state: State<'_, AppState>) -> Result<Vec<CourseOverlap>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let entries = build_catalog(&root)?;
    Ok(compute_overlaps(&entries))
}

#[tauri::command]
fn get_lesson_overlaps(state: State<'_, AppState>) -> Result<Vec<LessonOverlap>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let lessons = build_lesson_catalog(&root)?;
    Ok(compute_lesson_overlaps(&lessons))
}

#[tauri::command]
fn get_course_series(state: State<'_, AppState>) -> Result<Vec<CourseSeries>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let entries = build_catalog(&root)?;
    Ok(detect_series(&entries))
}

#[tauri::command]
async fn refresh_library_analysis(state: State<'_, AppState>) -> Result<LibraryAnalysis, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || anamnesis_core::analysis::refresh_library_analysis(&root))
        .await
        .map_err(|e| format!("Analysis worker failed: {}", e))?
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorksheetExtractionPayload {
    total_exercises: usize,
    solved_exercises: usize,
    exercises: Vec<Exercise>,
}

#[tauri::command]
async fn extract_pdf_worksheet_exercises(
    state: State<'_, AppState>,
    course_id: String,
    relative_pdf_path: String,
) -> Result<WorksheetExtractionPayload, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || {
        let abs = resolve_course_file(&root, &course_id, &relative_pdf_path)?;
        if !abs.is_file() {
            return Err(format!("PDF not found on disk: {}", relative_pdf_path));
        }
        let pages = extract_pages(&abs);
        let ws = if !pages.is_empty() {
            parse_worksheet_pages(&pages)
        } else {
            let text = extract_text(&abs);
            if text.trim().is_empty() {
                return Ok(WorksheetExtractionPayload {
                    total_exercises: 0,
                    solved_exercises: 0,
                    exercises: Vec::new(),
                });
            }
            parse_worksheet_pages(&[text])
        };
        let total_exercises = ws.exercises.len();
        let solved_exercises = ws
            .exercises
            .iter()
            .filter(|ex| !ex.items.is_empty() && ex.items.len() == ex.solution.len())
            .count();
        let source = ContentSource {
            platform: "pdf-worksheet".to_string(),
            url: None,
            content_hash: None,
        };
        let id_prefix = format!("{}:{}", course_id, relative_pdf_path);
        let exercises = worksheet_to_exercises(&ws, &id_prefix, &source, &[], None);
        Ok(WorksheetExtractionPayload {
            total_exercises,
            solved_exercises,
            exercises,
        })
    })
    .await
    .map_err(|e| format!("Worksheet extractor failed: {}", e))?
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BeatEvaluationResult {
    /// `"directAnchor" | "communityBridge" | "needsBridge"`
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    next_scene: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    anchor_index: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply: Option<String>,
    score: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
}

#[tauri::command]
fn evaluate_beat_utterance(
    utterance: String,
    anchors: Vec<BeatAnchor>,
    bridges: Vec<CommunityBridgeEntry>,
) -> BeatEvaluationResult {
    match match_utterance_to_beat(&utterance, None, &anchors, None, &bridges) {
        BeatMatchOutcome::DirectAnchor {
            next_scene,
            anchor_index,
            score,
        } => BeatEvaluationResult {
            kind: "directAnchor".to_string(),
            next_scene: Some(next_scene),
            anchor_index: Some(anchor_index),
            reply: None,
            score,
            origin: Some("tier1".to_string()),
        },
        BeatMatchOutcome::CommunityBridge {
            reply,
            next_scene,
            score,
            origin,
        } => BeatEvaluationResult {
            kind: "communityBridge".to_string(),
            next_scene: Some(next_scene),
            anchor_index: None,
            reply: Some(reply),
            score,
            origin: Some(origin),
        },
        BeatMatchOutcome::NeedsBridge {
            closest_next_scene,
            best_score,
        } => BeatEvaluationResult {
            kind: "needsBridge".to_string(),
            next_scene: closest_next_scene,
            anchor_index: None,
            reply: None,
            score: best_score,
            origin: None,
        },
    }
}

#[tauri::command]
fn list_creator_signals(state: State<'_, AppState>) -> Result<Vec<CreatorSignal>, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    Ok(load_creator_signals(&user_root.join("state")))
}

#[tauri::command]
fn log_creator_signal(
    state: State<'_, AppState>,
    kind: String,
    subject_id: String,
    activity_id: String,
    topic: String,
) -> Result<bool, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let gap = KnowledgeGap {
        kind,
        subject_id,
        topic,
    };
    append_creator_signal(&user_root.join("state"), &gap, &activity_id)
}

#[tauri::command]
fn get_library_analysis(state: State<'_, AppState>) -> Result<Option<LibraryAnalysis>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    Ok(anamnesis_core::analysis::load_library_analysis(&root))
}

#[tauri::command]
fn set_course_udc(
    state: State<'_, AppState>,
    course_id: String,
    code: String,
    label: String,
) -> Result<UdcClassification, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let clean_code = normalize_udc_code(&code)?;
    let clean_label = if label.trim().is_empty() {
        search_udc_catalog(&clean_code)
            .into_iter()
            .next()
            .map(|e| e.label)
            .unwrap_or_else(|| format!("UDC {}", clean_code))
    } else {
        label.trim().to_string()
    };
    let entry = UdcClassification {
        system: "udc".to_string(),
        code: clean_code,
        label: clean_label,
        relations: Vec::new(),
    };
    save_course_classification(&root, course_id.trim(), entry.clone())?;
    Ok(entry)
}

#[tauri::command]
fn list_social_posts(
    state: State<'_, AppState>,
    channel: Option<String>,
) -> Result<Vec<CommunityPost>, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    load_posts(&user_root, channel.as_deref())
}

#[tauri::command]
fn create_social_post(
    state: State<'_, AppState>,
    channel: String,
    text: String,
    udc_code: Option<String>,
) -> Result<CommunityPost, String> {
    let created = {
        let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
        let post = create_post(&user_root, &channel, &text, udc_code.as_deref().unwrap_or(""))?;
        let _ = publish_feed_post_contract(&user_root, &post);
        post
    };
    state.iroh_p2p.trigger_all_friends_sync_async();
    state.freenet.trigger_flush_async();
    Ok(created)
}

#[tauri::command]
fn sync_direct_peers_now(state: State<'_, AppState>) -> Result<PeerSyncOutcome, String> {
    state.iroh_p2p.sync_all_friends_blocking()
}

#[tauri::command]
fn get_seed_bank(state: State<'_, AppState>) -> Result<SeedBankSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    Ok(load_seed_bank(&user_root))
}

#[tauri::command]
fn set_seed_bank_budget(
    state: State<'_, AppState>,
    budget_mb: u64,
) -> Result<SeedBankSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    save_seed_bank_config(&user_root, budget_mb)
}

#[tauri::command]
fn save_seed_bank_preferences(
    state: State<'_, AppState>,
    budget_mb: u64,
    monthly_data_cap_mb: Option<u64>,
) -> Result<SeedBankSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    save_seed_bank_settings(&user_root, budget_mb, monthly_data_cap_mb)
}

#[tauri::command]
fn complete_onboarding_setup(
    state: State<'_, AppState>,
    bundle: String,
    seed_budget_mb: u64,
    monthly_data_cap_mb: Option<u64>,
) -> Result<AppConfigSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();

    let plugin_ids: &[&str] = match bundle.trim().to_ascii_lowercase().as_str() {
        "full" => &[
            "org.anamnesis.runtime.onnx",
            "org.anamnesis.runtime.llm",
            "org.anamnesis.network.freenet",
        ],
        "essential" => &["org.anamnesis.runtime.onnx", "org.anamnesis.network.freenet"],
        "barebones" => &["org.anamnesis.network.freenet"],
        other => return Err(format!("Unknown setup bundle: '{}'", other)),
    };
    for pid in plugin_ids {
        let _ = install_catalog_plugin(&archive_root, pid)?;
    }

    // Freenet is core default infrastructure across every onboarding choice (including Barebones).
    let mut net_cfg = load_network_config(&user_root);
    net_cfg.freenet_enabled = true;
    save_network_config(&user_root, &net_cfg)?;

    save_seed_bank_settings(&user_root, seed_budget_mb, monthly_data_cap_mb)?;

    {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        cfg.setup_complete = true;
        save_config(&state.config_path, &cfg)?;
    }
    state.freenet.refresh_from_config();
    get_app_config(state)
}

#[tauri::command]
async fn check_for_app_update(state: State<'_, AppState>) -> Result<UpdateCheckReport, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let current = env!("CARGO_PKG_VERSION");
    Ok(updater_service::check_updates(&user_root, current, None).await)
}

#[tauri::command]
async fn download_app_update(
    state: State<'_, AppState>,
    update: AvailableUpdate,
) -> Result<String, String> {
    let staging = {
        let cfg = state.config.read().map_err(|e| e.to_string())?;
        resolve_downloads_staging_root(&cfg.downloads_staging_folder)
    };
    updater_service::download_update_installer(&staging, &update).await
}

#[tauri::command]
fn toggle_seed_item_pin(
    state: State<'_, AppState>,
    content_hash: String,
    pinned: bool,
) -> Result<SeedBankSnapshot, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    set_seed_item_pinned(&user_root, &content_hash, pinned)
}

#[tauri::command]
fn record_watched_video_seed(
    state: State<'_, AppState>,
    course_id: String,
    course_title: String,
    relative_video_path: String,
    lesson_title: String,
) -> Result<Option<SeedBankSnapshot>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    record_watched_file_for_seeding(
        &user_root,
        &archive_root,
        &course_id,
        &course_title,
        &relative_video_path,
        &lesson_title,
    )
}

#[tauri::command]
async fn flush_freenet_outbox_now(state: State<'_, AppState>) -> Result<FreenetSidecarStatus, String> {
    let freenet = state.freenet.clone();
    tokio::task::spawn_blocking(move || freenet.reconcile_and_flush())
        .await
        .map_err(|e| format!("Freenet sync failed: {}", e))
}

#[tauri::command]
async fn fetch_freenet_node_binary(state: State<'_, AppState>) -> Result<FreenetSidecarStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let _ = freenet_sidecar::fetch_and_install_freenet_binary(&archive_root).await?;
    let freenet = state.freenet.clone();
    tokio::task::spawn_blocking(move || freenet.reconcile_and_flush())
        .await
        .map_err(|e| format!("Freenet startup failed: {}", e))
}

#[tauri::command]
async fn get_onnx_runtime_status(state: State<'_, AppState>) -> Result<OnnxRuntimeStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || onnx_runtime::inspect_onnx_runtime_status(&archive_root, None))
        .await
        .map_err(|e| format!("Failed inspecting ONNX runtime: {}", e))
}

#[tauri::command]
async fn fetch_onnx_runtime_core(state: State<'_, AppState>) -> Result<OnnxRuntimeStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    onnx_runtime::fetch_and_install_onnx_runtime_core(&archive_root).await
}

#[tauri::command]
fn search_teacher_clips(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<LibraryClipHit>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    Ok(search_library_clips(
        &archive_root,
        &query,
        None,
        limit.unwrap_or(16).min(50),
    ))
}

#[tauri::command]
fn resolve_lesson_captions_path(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<Option<String>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    let gen = generated_vtt_path(&archive_root, &course_id, &module_id, &lesson_id);
    if gen.is_file() {
        Ok(Some(gen.to_string_lossy().to_string()))
    } else {
        Ok(None)
    }
}

#[tauri::command]
fn evaluate_pronunciation(
    state: State<'_, AppState>,
    spoken_text: String,
    expected_text: String,
    language_iso: String,
    course_id: Option<String>,
) -> Result<PronunciationReport, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    let clips: Vec<anamnesis_core::content::MediaClip> = anamnesis_core::analysis::load_text_cache(&archive_root)
        .map(|tc| {
            tc.lessons
                .into_iter()
                .filter(|l| course_id.as_deref().is_none_or(|cid| l.course_id == cid))
                .flat_map(|l| l.clips)
                .collect()
        })
        .unwrap_or_default();
    Ok(score_pronunciation_transcript(
        &spoken_text,
        &expected_text,
        &language_iso,
        &clips,
    ))
}

#[tauri::command]
async fn synthesize_read_aloud(
    state: State<'_, AppState>,
    text: String,
    voice_id: Option<String>,
) -> Result<Option<String>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || {
        onnx_runtime::synthesize_speech_wav_data_url(&archive_root, &text, voice_id.as_deref())
    })
    .await
    .map_err(|e| format!("Read-aloud synthesis failed: {}", e))?
}

#[tauri::command]
fn get_plugin_registry(state: State<'_, AppState>) -> Result<PluginRegistrySnapshot, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    Ok(load_plugin_registry_snapshot(&root))
}

#[tauri::command]
fn install_tool_plugin(
    state: State<'_, AppState>,
    plugin_id: String,
) -> Result<InstalledPluginRecord, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    install_catalog_plugin(&root, &plugin_id)
}

#[tauri::command]
fn install_course_plugin(
    state: State<'_, AppState>,
    course_id: String,
    plugin_id: String,
) -> Result<InstalledPluginRecord, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    install_plugin_from_course(&root, &course_id, &plugin_id)
}

#[tauri::command]
fn uninstall_tool_plugin(state: State<'_, AppState>, plugin_id: String) -> Result<(), String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    uninstall_plugin(&root, &plugin_id)
}

#[tauri::command]
fn preview_archive_migration(
    state: State<'_, AppState>,
    destination_path: String,
) -> Result<MigrationPlan, String> {
    let source = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let staging = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .downloads_staging_folder
        .clone();
    let dst = PathBuf::from(destination_path.trim());
    inspect_migration_plan(&source, &dst, &staging)
}

#[tauri::command]
fn migrate_archive_root(
    app: AppHandle,
    state: State<'_, AppState>,
    destination_path: String,
    delete_source_after_verify: bool,
) -> Result<MigrationReport, String> {
    let source = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let staging = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .downloads_staging_folder
        .clone();
    let dst = PathBuf::from(destination_path.trim());
    let report = migrate_archive(&source, &dst, &staging, delete_source_after_verify)?;
    let migrated_path = PathBuf::from(&report.destination_root);

    {
        let mut guard = state.archive_root.write().map_err(|e| e.to_string())?;
        *guard = migrated_path.clone();
    }
    {
        let mut loci_guard = state.loci_root.write().map_err(|e| e.to_string())?;
        *loci_guard = discover_loci_root(&migrated_path);
    }
    {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        let old_str = source.to_string_lossy().to_string();
        if !old_str.is_empty() && !cfg.previous_archive_roots.contains(&old_str) {
            cfg.previous_archive_roots.push(old_str);
        }
        cfg.last_migrated_at = Some(report.migrated_at.clone());
    }
    allow_archive_asset_scope(&app, &migrated_path);
    apply_archive_root_internal(&state, migrated_path)?;

    Ok(report)
}

#[tauri::command]
fn get_archive_health(state: State<'_, AppState>) -> Result<ArchiveHealthReport, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let cfg = state.config.read().map_err(|e| e.to_string())?.clone();
    Ok(diagnose_archive_health(
        &root,
        &cfg.previous_archive_roots,
        &cfg.downloads_staging_folder,
    ))
}

#[tauri::command]
fn run_archive_autofix(
    app: AppHandle,
    state: State<'_, AppState>,
    fix_id: String,
) -> Result<String, String> {
    if fix_id == "follow_moved_pointer" {
        let current_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
        let prev_roots = state
            .config
            .read()
            .map_err(|e| e.to_string())?
            .previous_archive_roots
            .clone();
        let ptr = read_moved_pointer(&current_root).or_else(|| {
            prev_roots
                .iter()
                .find_map(|p| read_moved_pointer(Path::new(p)))
        });
        let Some(ptr) = ptr else {
            return Err("No migration forwarding marker was found.".to_string());
        };
        let target = PathBuf::from(&ptr.moved_to);
        if !target.exists() {
            return Err(format!(
                "The migrated folder {} is currently unavailable. Please reconnect that drive if it is external.",
                target.display()
            ));
        }
        allow_archive_asset_scope(&app, &target);
        apply_archive_root_internal(&state, target.clone())?;
        return Ok(format!("Switched active library to {}.", target.display()));
    }

    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let staging = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .downloads_staging_folder
        .clone();
    repair_archive_issue_for_user(&root, &user_root, &staging, &fix_id)
}

#[tauri::command]
fn sweep_downloads_inbox_now(state: State<'_, AppState>) -> Result<InboxSweepReport, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let staging_cfg = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .downloads_staging_folder
        .clone();
    let staging = resolve_downloads_staging_root(&staging_cfg);
    sweep_downloads_inbox_for_user(&staging, &root, &user_root)
}

#[tauri::command]
fn get_profiles_snapshot(state: State<'_, AppState>) -> Result<ProfilesSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let (active_id, state_override) = {
        let cfg = state.config.read().map_err(|e| e.to_string())?;
        (cfg.active_user_id.clone(), cfg.user_state_root_override.clone())
    };
    let fallback = fallback_local_state_dir(&state.config_path);
    ensure_profiles_initialized(&archive_root, &active_id, state_override.as_deref(), &fallback)
}

#[tauri::command]
fn create_learner_profile(
    state: State<'_, AppState>,
    display_name: String,
    avatar_emoji: String,
) -> Result<ProfilesSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let state_override = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .user_state_root_override
        .clone();
    let fallback = fallback_local_state_dir(&state.config_path);
    let snap = create_user_profile(
        &archive_root,
        &display_name,
        &avatar_emoji,
        state_override.as_deref(),
        &fallback,
    )?;
    {
        let mut user_guard = state.user_state_root.write().map_err(|e| e.to_string())?;
        *user_guard = PathBuf::from(&snap.user_state_root);
    }
    {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        cfg.active_user_id = snap.active_user_id.clone();
        save_config(&state.config_path, &cfg)?;
    }
    state.iroh_p2p.reload_for_active_user();
    state.freenet.reload_for_active_user();
    Ok(snap)
}

#[tauri::command]
fn switch_learner_profile(
    state: State<'_, AppState>,
    user_id: String,
) -> Result<ProfilesSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let state_override = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .user_state_root_override
        .clone();
    let fallback = fallback_local_state_dir(&state.config_path);
    let snap = ensure_profiles_initialized(
        &archive_root,
        &user_id,
        state_override.as_deref(),
        &fallback,
    )?;
    {
        let mut user_guard = state.user_state_root.write().map_err(|e| e.to_string())?;
        *user_guard = PathBuf::from(&snap.user_state_root);
    }
    {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        cfg.active_user_id = snap.active_user_id.clone();
        save_config(&state.config_path, &cfg)?;
    }
    state.iroh_p2p.reload_for_active_user();
    state.freenet.reload_for_active_user();
    Ok(snap)
}

#[tauri::command]
fn set_personal_state_folder(
    state: State<'_, AppState>,
    custom_path: Option<String>,
) -> Result<ProfilesSnapshot, String> {
    let clean_override = custom_path
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let active_id = state
        .config
        .read()
        .map_err(|e| e.to_string())?
        .active_user_id
        .clone();
    let fallback = fallback_local_state_dir(&state.config_path);
    let snap = ensure_profiles_initialized(
        &archive_root,
        &active_id,
        clean_override.as_deref(),
        &fallback,
    )?;
    {
        let mut user_guard = state.user_state_root.write().map_err(|e| e.to_string())?;
        *user_guard = PathBuf::from(&snap.user_state_root);
    }
    {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        cfg.user_state_root_override = clean_override;
        cfg.active_user_id = snap.active_user_id.clone();
        save_config(&state.config_path, &cfg)?;
    }
    state.iroh_p2p.reload_for_active_user();
    state.freenet.reload_for_active_user();
    Ok(snap)
}

#[tauri::command]
fn get_saved_quiz_answers(
    state: State<'_, AppState>,
    quiz_key: String,
) -> Result<Option<SavedQuizState>, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    Ok(load_saved_quiz_state(&user_root, &quiz_key))
}

#[tauri::command]
fn save_quiz_answers(
    state: State<'_, AppState>,
    quiz_key: String,
    answers: serde_json::Value,
    submitted: bool,
) -> Result<SavedQuizState, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    save_quiz_state(&user_root, &quiz_key, answers, submitted)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let config_path = default_config_path();
    let mut cfg = load_config(&config_path);
    let archive_path = PathBuf::from(&cfg.archive_root);
    let _ = ensure_archive_layout(&archive_path);

    let fallback = fallback_local_state_dir(&config_path);
    let profiles = ensure_profiles_initialized(
        &archive_path,
        &cfg.active_user_id,
        cfg.user_state_root_override.as_deref(),
        &fallback,
    );
    let user_state_path = match &profiles {
        Ok(snap) => {
            if cfg.active_user_id != snap.active_user_id {
                cfg.active_user_id = snap.active_user_id.clone();
                let _ = save_config(&config_path, &cfg);
            }
            PathBuf::from(&snap.user_state_root)
        }
        Err(_) => {
            let safe_fallback = fallback.join("users").join("default");
            let _ = std::fs::create_dir_all(safe_fallback.join("state"));
            safe_fallback
        }
    };

    let staging = resolve_downloads_staging_root(&cfg.downloads_staging_folder);
    if archive_uses_downloads_relay(&archive_path, &staging) {
        let _ = sweep_downloads_inbox_for_user(&staging, &archive_path, &user_state_path);
    } else {
        // Fold the Firefox extension's outbox into this user's canonical events log even when the
        // archive is the default Downloads folder (no relay), so offline extension events recorded
        // while the Desktop App was closed are merged on next launch.
        let _ = fold_extension_events_outbox(&staging, &user_state_path);
    }
    let loci_path = discover_loci_root(&archive_path);
    let setup_archive_path = archive_path.clone();
    let setup_user_state_path = user_state_path.clone();

    let archive_arc = Arc::new(RwLock::new(archive_path));
    let user_state_arc = Arc::new(RwLock::new(user_state_path));
    let loci_arc = Arc::new(RwLock::new(loci_path));
    let config_arc = Arc::new(RwLock::new(cfg));

    // Start Level 1 zero-config encrypted `iroh` P2P endpoint keyed strictly to the active learner
    let iroh_p2p = IrohP2pHandle::start(Arc::clone(&user_state_arc));

    // Start Level 2 zero-CLI Freenet sidecar / local commutative contract mirror
    let freenet = FreenetSidecarHandle::start(Arc::clone(&archive_arc), Arc::clone(&user_state_arc));

    // Launch the loopback-only HTTP bridge (`127.0.0.1:47291`) for Firefox Extension & Godot
    bridge_server::start_bridge_server(
        Arc::clone(&archive_arc),
        Arc::clone(&user_state_arc),
        Arc::clone(&loci_arc),
        Arc::clone(&config_arc),
        iroh_p2p.clone(),
    );

    let quitting_explicitly = Arc::new(AtomicBool::new(false));

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let _ = app
                .asset_protocol_scope()
                .allow_directory(&setup_archive_path, true);
            if setup_user_state_path != setup_archive_path {
                let _ = app
                    .asset_protocol_scope()
                    .allow_directory(&setup_user_state_path, true);
            }

            // Native background System Tray (keeps :47291 bridge, iroh P2P & Freenet Seed Bank alive).
            let _ = (|| -> tauri::Result<()> {
                let open_item =
                    MenuItem::with_id(app, "open", "Open Library of Loci", true, None::<&str>)?;
                let sync_item =
                    MenuItem::with_id(app, "sync_now", "Sync Freenet & P2P Now", true, None::<&str>)?;
                let sep = PredefinedMenuItem::separator(app)?;
                let quit_item =
                    MenuItem::with_id(app, "quit", "Quit Anamnesis", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&open_item, &sync_item, &sep, &quit_item])?;
                let icon = app
                    .default_window_icon()
                    .map(|img| Image::new_owned(img.rgba().to_vec(), img.width(), img.height()))
                    .unwrap_or_else(fallback_tray_icon);
                let _tray = TrayIconBuilder::with_id("anamnesis-tray")
                    .icon(icon)
                    .tooltip("Anamnesis — Companion Bridge (:47291) & Freenet Seed Bank")
                    .menu(&menu)
                    .show_menu_on_left_click(false)
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_and_focus_main_window(tray.app_handle());
                        }
                    })
                    .on_menu_event(|app, event| match event.id().as_ref() {
                        "open" => show_and_focus_main_window(app),
                        "sync_now" => {
                            let st = app.state::<AppState>();
                            st.freenet.trigger_flush_async();
                            st.iroh_p2p.trigger_all_friends_sync_async();
                        }
                        "quit" => {
                            let st = app.state::<AppState>();
                            st.quitting_explicitly.store(true, Ordering::SeqCst);
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .build(app)?;
                Ok(())
            })();
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let st = window.state::<AppState>();
                if !st.quitting_explicitly.load(Ordering::SeqCst) {
                    let keep_tray = st
                        .user_state_root
                        .read()
                        .ok()
                        .map(|u| load_network_config(&u).keep_background_tray)
                        .unwrap_or(true);
                    if keep_tray {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .manage(AppState {
            archive_root: archive_arc,
            user_state_root: user_state_arc,
            loci_root: loci_arc,
            config: config_arc,
            config_path,
            iroh_p2p,
            freenet,
            quitting_explicitly,
        })
        .invoke_handler(tauri::generate_handler![
            get_app_config,
            set_archive_root,
            update_user_preferences,
            list_courses,
            get_course,
            get_course_progress,
            get_lesson_markdown,
            get_quiz,
            get_lesson_quizzes,
            resolve_asset_path,
            get_loci_world,
            get_streak_summary,
            record_event,
            add_custom_flashcard,
            import_deck_file,
            list_practice_cards,
            get_social_snapshot,
            update_local_identity,
            add_friend_by_invite,
            remove_friend_by_id,
            send_friend_cheer,
            list_social_posts,
            create_social_post,
            get_network_status,
            save_network_settings,
            sync_direct_peers_now,
            get_udc_wings,
            search_udc,
            get_course_overlaps,
            get_lesson_overlaps,
            get_course_series,
            refresh_library_analysis,
            get_library_analysis,
            set_course_udc,
            get_plugin_registry,
            install_tool_plugin,
            install_course_plugin,
            uninstall_tool_plugin,
            preview_archive_migration,
            migrate_archive_root,
            get_archive_health,
            run_archive_autofix,
            sweep_downloads_inbox_now,
            get_profiles_snapshot,
            create_learner_profile,
            switch_learner_profile,
            set_personal_state_folder,
            get_saved_quiz_answers,
            save_quiz_answers,
            extract_pdf_worksheet_exercises,
            evaluate_beat_utterance,
            list_creator_signals,
            log_creator_signal,
            get_seed_bank,
            set_seed_bank_budget,
            save_seed_bank_preferences,
            toggle_seed_item_pin,
            record_watched_video_seed,
            flush_freenet_outbox_now,
            fetch_freenet_node_binary,
            get_onnx_runtime_status,
            fetch_onnx_runtime_core,
            search_teacher_clips,
            resolve_lesson_captions_path,
            evaluate_pronunciation,
            synthesize_read_aloud,
            complete_onboarding_setup,
            check_for_app_update,
            download_app_update,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Anamnesis desktop application");
}
