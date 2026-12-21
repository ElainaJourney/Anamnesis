//! `lib.rs` — Thin Tauri v2 command layer connecting the Svelte 5 UI to `anamnesis-core`.
//!
//! Every `#[tauri::command]` below is callable directly from JavaScript via `invoke(...)`.

mod bridge_server;
mod freenet_sidecar;
mod llm_bridge;
mod media_worker;
mod native_audio;
mod onnx_embed;
mod onnx_runtime;
mod p2p_iroh;
mod updater_service;

use crate::freenet_sidecar::{FreenetSidecarHandle, FreenetSidecarStatus};
use crate::llm_bridge::{LlmBridgeConfig, LlmBridgeStatus, LlmDownloadProgress, LlmSidecarHandle};
use crate::native_audio::{MicLiveStatus, NativeMicRecorder, RecordedMicClip};
use crate::onnx_runtime::{OnnxRuntimeStatus, SpeechDownloadProgress};
use crate::p2p_iroh::{IrohNodeStatus, IrohP2pHandle};

use anamnesis_core::analysis::{
    build_catalog, build_lesson_catalog, compute_lesson_overlaps, compute_overlaps, detect_series,
    search_library_clips, CourseOverlap, CourseSeries, LessonOverlap, LibraryAnalysis,
    LibraryClipHit,
};
use anamnesis_core::classification::{
    list_udc_children, list_udc_wings, normalize_udc_code, search_udc_catalog, UdcClassification,
    UdcEntry, UdcTreeNode,
};
use anamnesis_core::classical_ml::{
    char_ngram_similarity, derive_bkt_mastery, detect_leech_pairs, evaluate_session_pacing,
    fit_personal_fsrs_profile, fold_unicode_for_ngrams, mine_teacher_cloze_drills,
    mine_teacher_cloze_drills_with_inputs, recommend_goldilocks_content_with_inputs,
    recommend_prerequisite_refreshers_with_inputs, weave_adaptive_learning_path,
    AdaptiveLearningPath, AutoClozeDrill, BktConceptState, ContrastCardItem, ContrastCardPair,
    GoldilocksRecommendation, MicroRefresher, PersonalFsrsProfile, PreloadedCoachInputs,
    SessionPacingAdvice, SessionReviewSample,
};
use anamnesis_core::prosody::{
    apply_prosody_contour_to_wav, compare_prosody_curves, decode_base64, decode_wav_mono_f32,
    discover_prosody_drills, encode_base64, extract_prosody_curve, strip_prosody_stage_notes,
    synthesize_curve_preview_wav, ProsodyCurve, ProsodyDrillItem, ProsodyEvaluation,
};
use anamnesis_core::situations::{
    build_situational_atlas, infer_place_affinities, PlaceAffinity, SituationCatalog,
    SituationalAtlasSnapshot,
};
use anamnesis_core::config::{
    default_config_path, detect_os_native_language, load_config, normalize_language_iso,
    save_config, LastOpenedLesson, UserConfig,
};
use anamnesis_core::content::{BeatAnchor, ContentSource, Exercise};
use anamnesis_core::decks::{
    add_card_to_deck, import_deck_any_file_with_udc, list_decks, resolve_deck_media_path,
    stamp_deck_udc_and_license, DeckImportResult,
};
use anamnesis_core::expedition::{
    build_arcade_card_pool, build_arcade_catalog, build_cartography_branches,
    build_concept_cartography_map, build_expedition_session, build_open_commons_search_terms,
    grade_typed_expedition_answer, is_ai_generated_deck_repo, is_allowed_open_spdx_license,
    is_low_signal_promotional_repo,
    open_deck_catalog, recommend_beginner_decks_for_udc, recommend_decks_for_library,
    ArcadeCardItem, ArcadeCatalogSnapshot, CartographyAtlasSnapshot, CatalogDeckEntry,
    ConceptCartographySnapshot, DeckDiscoverySnapshot, ExpeditionRequest, ExpeditionSession,
    OpenCommonsDeckHit, TypedAnswerGrade,
};
use anamnesis_core::events::{
    append_events, compute_course_progress, compute_streak_summary, load_events, now_iso,
    CourseProgressSnapshot, LearningEvent, StreakSummary,
};
use anamnesis_core::freenet::{
    derive_contract_key, load_pack_descriptor, load_seed_bank, publish_feed_post_contract,
    publish_pack_descriptor, publish_profile_contract, record_watched_file_for_seeding,
    save_seed_bank_config, save_seed_bank_settings, set_seed_item_pinned, FreenetContractKind,
    FreenetPackDescriptor, SeedBankSnapshot,
};
use anamnesis_core::fsrs::{derive_card_states, CardMemoryState};
use anamnesis_core::loci::{
    build_character_social_context, load_loci_world, CharacterSocialContext, LociWorldSnapshot,
};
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
    append_creator_signal, append_practice_turn, build_course_practice_scenarios,
    build_vault_practice_scenarios, diagnose_accent_coaching_tips,
    export_creator_signal_obsidian_stub, generated_vtt_path, load_creator_signals,
    load_practice_turns, match_utterance_to_beat, score_pronunciation_transcript,
    set_creator_signal_share_approved, BeatMatchOutcome, BridgeTurnRequest, CommunityBridgeEntry,
    CoursePracticeScenario, CreatorSignal, KnowledgeGap, PracticeSessionDebrief,
    PracticeTurnRecord, PronunciationReport,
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
    list_course_summaries, list_lesson_media_assets, list_lesson_quizzes, load_course,
    read_lesson_markdown, read_quiz_file, resolve_course_file, save_course_classification,
    CourseManifest, CourseSummary, LessonMediaAsset, LessonQuizEntry, QuizPayload,
};
use anamnesis_core::updater::{AvailableUpdate, UpdateCheckReport};
use anamnesis_core::worksheet::{parse_worksheet_pages, worksheet_to_exercises};
use anamnesis_core::ensure_archive_layout;
use chrono::{Local, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    pub llm_sidecar: LlmSidecarHandle,
    pub mic_recorder: Arc<NativeMicRecorder>,
    pub coach_cache: Arc<RwLock<Option<CachedCoachState>>>,
    pub coach_warming: Arc<AtomicBool>,
    pub library_generation: Arc<AtomicU64>,
    pub tab_caches: Arc<RwLock<TabSnapshotCache>>,
    pub assessing_content: Arc<AtomicBool>,
    pub quitting_explicitly: Arc<AtomicBool>,
    pub course_downloads: Arc<RwLock<HashMap<String, CourseDownloadProgress>>>,
    pub course_download_cancels: Arc<RwLock<HashMap<String, Arc<AtomicBool>>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseDownloadProgress {
    pub course_id: String,
    pub course_title: String,
    /// `"running"` | `"completed"` | `"cancelled"` | `"partial"` | `"failed"`
    pub state: String,
    pub total_lessons: usize,
    pub completed_lessons: usize,
    pub failed_lessons: usize,
    pub current_lesson_title: String,
    pub message: String,
}

const SMART_COACH_CACHE_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CachedCoachState {
    pub schema_version: u32,
    pub archive_root: PathBuf,
    pub user_root: PathBuf,
    pub events_len: usize,
    pub text_cache_mtime: u64,
    pub raw_cloze_pool: Vec<AutoClozeDrill>,
    pub snapshot: SmartCoachSnapshot,
}

struct CoachWarmGuard(Arc<AtomicBool>);
impl Drop for CoachWarmGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

const MAX_CACHED_FILTER_VARIANTS: usize = 8;

#[derive(Default)]
pub struct TabSnapshotCache {
    pub concept_map: HashMap<String, (u64, ConceptCartographySnapshot)>,
    pub cartography_branches: HashMap<String, (u64, CartographyAtlasSnapshot)>,
    pub deck_discovery: Option<(u64, DeckDiscoverySnapshot)>,
    pub complementary_courses:
        HashMap<String, (u64, Vec<anamnesis_core::curriculum::ComplementaryCourseSuggestion>)>,
    pub situational_atlas: HashMap<String, (u64, SituationalAtlasSnapshot)>,
}

impl TabSnapshotCache {
    fn clear(&mut self) {
        self.concept_map.clear();
        self.cartography_branches.clear();
        self.deck_discovery = None;
        self.complementary_courses.clear();
        self.situational_atlas.clear();
    }

    fn insert_bounded<T>(map: &mut HashMap<String, (u64, T)>, key: String, fp: u64, val: T) {
        if map.len() >= MAX_CACHED_FILTER_VARIANTS && !map.contains_key(&key) {
            map.clear();
        }
        map.insert(key, (fp, val));
    }
}

fn fnv1a_update(hash: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *hash ^= u64::from(b);
        *hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn fnv1a_u64(hash: &mut u64, value: u64) {
    fnv1a_update(hash, &value.to_le_bytes());
}

fn hash_path_meta(hash: &mut u64, path: &Path) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            fnv1a_u64(hash, 1);
            fnv1a_u64(hash, meta.len());
            let mtime_nanos = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0);
            fnv1a_u64(hash, mtime_nanos);
        }
        Err(_) => {
            fnv1a_u64(hash, 0);
        }
    }
}

fn hash_dir_entries(hash: &mut u64, dir: &Path, ext_filter: Option<&[&str]>) {
    hash_path_meta(hash, dir);
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut items: Vec<(String, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("._") {
            continue;
        }
        if let Some(exts) = ext_filter {
            let low = name.to_ascii_lowercase();
            if !exts.iter().any(|ext| low.ends_with(ext)) {
                continue;
            }
        }
        items.push((name, entry.path()));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    fnv1a_u64(hash, items.len() as u64);
    for (name, path) in items {
        fnv1a_update(hash, name.as_bytes());
        hash_path_meta(hash, &path);
        let manifest = path.join("course.json");
        if manifest.is_file() {
            hash_path_meta(hash, &manifest);
        }
    }
}

/// Fast (<0.5 ms) freshness fingerprint covering in-app mutations (`generation`) AND external
/// disk changes in `courses/`, `books/`, `decks/`, `events.jsonl`, analysis caches, optional
/// `Downloads/` (`.apkg`/`.colpkg`), and optional `world/loci/` vault.
pub(crate) fn archive_freshness_fingerprint(
    archive_root: &Path,
    user_state_root: &Path,
    downloads_dir: Option<&Path>,
    loci_root: Option<&Path>,
    generation: u64,
) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    fnv1a_u64(&mut hash, generation);
    fnv1a_update(&mut hash, archive_root.to_string_lossy().as_bytes());
    fnv1a_u64(&mut hash, 0xFF);
    fnv1a_update(&mut hash, user_state_root.to_string_lossy().as_bytes());

    hash_path_meta(&mut hash, &user_state_root.join("state").join("events.jsonl"));
    hash_path_meta(&mut hash, &archive_root.join("state").join("library-analysis.json"));
    hash_path_meta(&mut hash, &archive_root.join("state").join("analysis-text-cache.json"));

    hash_dir_entries(&mut hash, &archive_root.join("courses"), None);
    hash_dir_entries(&mut hash, &archive_root.join("books"), None);
    hash_dir_entries(&mut hash, &user_state_root.join("decks"), Some(&[".deck.json"]));
    if user_state_root != archive_root {
        hash_dir_entries(&mut hash, &archive_root.join("decks"), Some(&[".deck.json"]));
    }
    if let Some(dl) = downloads_dir {
        hash_dir_entries(&mut hash, dl, Some(&[".apkg", ".colpkg"]));
    }
    if let Some(lr) = loci_root {
        hash_path_meta(&mut hash, lr);
        hash_dir_entries(&mut hash, &lr.join("locations"), Some(&[".md"]));
        hash_dir_entries(&mut hash, &lr.join("characters"), Some(&[".md"]));
    }
    hash
}

fn bump_library_generation(gen: &AtomicU64, caches: &RwLock<TabSnapshotCache>) {
    gen.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut guard) = caches.write() {
        guard.clear();
    }
}

fn bump_library_generation_state(state: &AppState) {
    bump_library_generation(&state.library_generation, &state.tab_caches);
}

fn file_mtime_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn file_byte_len(path: &Path) -> usize {
    std::fs::metadata(path)
        .map(|m| m.len() as usize)
        .unwrap_or(0)
}

fn smart_coach_cache_path(user_root: &Path) -> PathBuf {
    user_root.join("state").join("smart-coach-cache.json")
}

fn load_coach_disk_cache(archive_root: &Path, user_root: &Path) -> Option<CachedCoachState> {
    let raw = std::fs::read_to_string(smart_coach_cache_path(user_root)).ok()?;
    let cached: CachedCoachState = serde_json::from_str(&raw).ok()?;
    if cached.schema_version != SMART_COACH_CACHE_SCHEMA_VERSION
        || cached.archive_root != archive_root
        || cached.user_root != user_root
    {
        return None;
    }
    Some(cached)
}

fn save_coach_disk_cache(user_root: &Path, cached: &CachedCoachState) {
    let p = smart_coach_cache_path(user_root);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(cached) {
        let _ = std::fs::write(p, json);
    }
}

fn apply_dismissed_to_cached(
    cached: &CachedCoachState,
    dismissed: &HashSet<String>,
) -> SmartCoachSnapshot {
    let mut snap = cached.snapshot.clone();
    snap.cloze_drills = cached
        .raw_cloze_pool
        .iter()
        .filter(|d| !dismissed.contains(&d.id))
        .take(8)
        .cloned()
        .collect();
    snap
}

fn collect_contrast_items_fast(
    archive_root: &Path,
    user_root: &Path,
    courses: &[CourseManifest],
    memory: &HashMap<String, CardMemoryState>,
) -> Vec<ContrastCardItem> {
    let mut items = Vec::new();
    for course in courses {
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
                        if q.question_type == "context"
                            || q.correct.is_empty()
                            || anamnesis_core::analysis::is_course_chatter_sentence(&q.question)
                        {
                            continue;
                        }
                        let card_key = format!("{}/{}/{}/{}", course.id, module.id, lesson.id, q.id);
                        let mem = memory.get(&card_key);
                        items.push(ContrastCardItem {
                            card_key,
                            course_id: course.id.clone(),
                            course_title: course.title.clone(),
                            front: q.question,
                            back: q.correct.join(" / "),
                            lapses: mem.map(|m| m.lapses).unwrap_or(0),
                            reps: mem.map(|m| m.reps).unwrap_or(0),
                        });
                    }
                }
            }
        }
    }

    let mut seen_deck_keys = HashSet::new();
    let mut deck_sources = vec![user_root.to_path_buf()];
    if user_root != archive_root {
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
                    items.push(ContrastCardItem {
                        card_key,
                        course_id: format!("deck:{}", deck.id),
                        course_title: deck.title.clone(),
                        front: c.front,
                        back: c.back,
                        lapses: mem.map(|m| m.lapses).unwrap_or(0),
                        reps: mem.map(|m| m.reps).unwrap_or(0),
                    });
                }
            }
        }
    }
    items
}

fn compute_smart_coach_uncached(
    archive_root: &Path,
    user_root: &Path,
) -> Result<CachedCoachState, String> {
    let courses = anamnesis_core::spec::scan_courses(archive_root).unwrap_or_default();
    let existing_tc = anamnesis_core::analysis::load_text_cache(archive_root);
    let tc_stale = !courses.is_empty()
        && existing_tc
            .as_ref()
            .is_none_or(|c| c.schema_version != anamnesis_core::analysis::TEXT_CACHE_SCHEMA_VERSION);
    let (analysis, text_cache) = if tc_stale {
        let refreshed = anamnesis_core::analysis::refresh_library_analysis(archive_root).ok();
        let tc = anamnesis_core::analysis::load_text_cache(archive_root);
        (refreshed, tc)
    } else {
        (
            anamnesis_core::analysis::load_library_analysis(archive_root),
            existing_tc,
        )
    };

    let events = load_events(user_root).unwrap_or_default();
    let memory = derive_card_states(&events, Utc::now());
    let bkt_states = derive_bkt_mastery(&events);

    let inputs = PreloadedCoachInputs {
        courses: &courses,
        analysis: analysis.as_ref(),
        text_cache: text_cache.as_ref(),
    };
    let refreshers = recommend_prerequisite_refreshers_with_inputs(&inputs, &bkt_states, 6);
    let raw_cloze_pool = mine_teacher_cloze_drills_with_inputs(archive_root, &inputs, &bkt_states, 20);
    let goldilocks = recommend_goldilocks_content_with_inputs(&inputs, &events, &bkt_states, None, 6);
    let fsrs_profile = fit_personal_fsrs_profile(&events);
    let contrast_items = collect_contrast_items_fast(archive_root, user_root, &courses, &memory);
    let leech_pairs = detect_leech_pairs(&contrast_items, 6);

    let dismissed = load_dismissed_cloze_ids(user_root);
    let cloze_drills: Vec<AutoClozeDrill> = raw_cloze_pool
        .iter()
        .filter(|d| !dismissed.contains(&d.id))
        .take(8)
        .cloned()
        .collect();

    let snapshot = SmartCoachSnapshot {
        bkt_states,
        refreshers,
        cloze_drills,
        leech_pairs,
        goldilocks,
        fsrs_profile,
        model_size_mb: 0,
    };

    let cached = CachedCoachState {
        schema_version: SMART_COACH_CACHE_SCHEMA_VERSION,
        archive_root: archive_root.to_path_buf(),
        user_root: user_root.to_path_buf(),
        events_len: file_byte_len(&user_root.join("state").join("events.jsonl")),
        text_cache_mtime: file_mtime_secs(&archive_root.join("state").join("text-cache.json")),
        raw_cloze_pool,
        snapshot,
    };
    save_coach_disk_cache(user_root, &cached);
    Ok(cached)
}

pub(crate) fn spawn_background_coach_warm(
    archive_root: PathBuf,
    user_root: PathBuf,
    coach_cache: Arc<RwLock<Option<CachedCoachState>>>,
    coach_warming: Arc<AtomicBool>,
) {
    if coach_warming
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = CoachWarmGuard(coach_warming);
        if let Ok(cached) = compute_smart_coach_uncached(&archive_root, &user_root) {
            if let Ok(mut slot) = coach_cache.write() {
                *slot = Some(cached);
            }
        }
    });
}

fn trigger_coach_warm_from_state(state: &AppState) {
    bump_library_generation_state(state);
    if let (Ok(ar), Ok(ur)) = (
        state.archive_root.read().map(|g| g.clone()),
        state.user_state_root.read().map(|g| g.clone()),
    ) {
        spawn_background_coach_warm(
            ar,
            ur,
            Arc::clone(&state.coach_cache),
            Arc::clone(&state.coach_warming),
        );
    }
}

/// Automatically assess newly imported/updated content in the background (Tier 1 -> Tier 2 ->
/// optional Tier 3 when enabled & reachable), then refresh Smart Coach and speech packs.
/// Coalesces concurrent triggers via `assessing_content`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn spawn_background_content_assessment(
    archive_root: PathBuf,
    user_root: PathBuf,
    native_lang: String,
    speech_auto_disabled: bool,
    llm_sidecar: LlmSidecarHandle,
    coach_cache: Arc<RwLock<Option<CachedCoachState>>>,
    coach_warming: Arc<AtomicBool>,
    assessing_flag: Arc<AtomicBool>,
) {
    if assessing_flag
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    struct AssessGuard(Arc<AtomicBool>);
    impl Drop for AssessGuard {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    tauri::async_runtime::spawn(async move {
        let _guard = AssessGuard(assessing_flag);
        let ar_t1 = archive_root.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let _ = anamnesis_core::analysis::refresh_library_analysis(&ar_t1);
            let _ = crate::onnx_embed::try_run_tier2_pass(&ar_t1);
        })
        .await;
        let llm_cfg = crate::llm_bridge::load_llm_config(&user_root);
        if llm_cfg.enabled {
            let _ = crate::llm_bridge::run_tier3_library_structuring(
                &archive_root,
                &llm_sidecar,
                &llm_cfg,
            )
            .await;
        }
        spawn_background_speech_pack_if_needed(
            archive_root.clone(),
            native_lang,
            speech_auto_disabled,
        );
        spawn_background_coach_warm(archive_root, user_root, coach_cache, coach_warming);
    });
}

fn trigger_content_assessment_from_state(state: &AppState) {
    bump_library_generation_state(state);
    let Ok(ar) = state.archive_root.read().map(|g| g.clone()) else {
        return;
    };
    let Ok(ur) = state.user_state_root.read().map(|g| g.clone()) else {
        return;
    };
    let (native_lang, auto_disabled) = state
        .config
        .read()
        .map(|c| (c.native_language.clone(), c.speech_auto_download_disabled))
        .unwrap_or_else(|_| (detect_os_native_language(), false));
    spawn_background_content_assessment(
        ar,
        ur,
        native_lang,
        auto_disabled,
        state.llm_sidecar.clone(),
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
        Arc::clone(&state.assessing_content),
    );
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
    pub native_language: String,
    pub speech_auto_download_disabled: bool,
    pub practice_voice_style: String,
    pub practice_voice_source: String,
    pub practice_override_instructor: bool,
    pub auto_import_open_decks: bool,
    pub prefetch_next_lesson: bool,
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
    #[serde(default)]
    pub places: Vec<PlaceAffinity>,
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
        native_language: cfg.native_language.clone(),
        speech_auto_download_disabled: cfg.speech_auto_download_disabled,
        practice_voice_style: cfg.practice_voice_style.clone(),
        practice_voice_source: cfg.practice_voice_source.clone(),
        practice_override_instructor: cfg.practice_override_instructor,
        auto_import_open_decks: cfg.auto_import_open_decks,
        prefetch_next_lesson: cfg.prefetch_next_lesson,
    })
}

fn apply_archive_root_internal(state: &AppState, path: PathBuf) -> Result<(), String> {
    bump_library_generation_state(state);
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
    trigger_coach_warm_from_state(state);
    trigger_speech_pack_from_state(state);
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
#[allow(clippy::too_many_arguments)]
fn update_user_preferences(
    state: State<'_, AppState>,
    theme: Option<String>,
    playback_rate: Option<f64>,
    setup_complete: Option<bool>,
    last_opened: Option<LastOpenedLesson>,
    native_language: Option<String>,
    practice_voice_style: Option<String>,
    practice_voice_source: Option<String>,
    practice_override_instructor: Option<bool>,
    auto_import_open_decks: Option<bool>,
    prefetch_next_lesson: Option<bool>,
) -> Result<AppConfigSnapshot, String> {
    let mut newly_selected_native_lang: Option<String> = None;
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
        if let Some(lang) = native_language {
            let norm = normalize_language_iso(&lang);
            if !norm.is_empty() && norm != cfg.native_language {
                cfg.native_language = norm.clone();
                newly_selected_native_lang = Some(norm);
            }
        }
        if let Some(style) = practice_voice_style {
            cfg.practice_voice_style = anamnesis_core::config::normalize_practice_voice_style(&style);
        }
        if let Some(src) = practice_voice_source {
            cfg.practice_voice_source = anamnesis_core::config::normalize_practice_voice_source(&src);
        }
        if let Some(ov) = practice_override_instructor {
            cfg.practice_override_instructor = ov;
        }
        if let Some(auto_decks) = auto_import_open_decks {
            cfg.auto_import_open_decks = auto_decks;
        }
        if let Some(prefetch_next) = prefetch_next_lesson {
            cfg.prefetch_next_lesson = prefetch_next;
        }
        save_config(&state.config_path, &cfg)?;
    }
    if let Some(new_lang) = newly_selected_native_lang {
        let auto_disabled = state
            .config
            .read()
            .map(|c| c.speech_auto_download_disabled)
            .unwrap_or(false);
        if let Ok(ar) = state.archive_root.read().map(|g| g.clone()) {
            spawn_background_speech_pack_if_needed(ar, new_lang, auto_disabled);
        }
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
    let mut manifest = load_course(&root, &course_id)?;
    let course_dir = root.join("courses").join(&course_id);
    if anamnesis_core::challenges::backfill_course_builtin_challenges(&course_dir, &mut manifest) {
        let _ = std::fs::write(
            course_dir.join("course.json"),
            serde_json::to_string_pretty(&manifest).unwrap_or_default(),
        );
    }
    Ok(manifest)
}

#[tauri::command]
fn get_lesson_challenge(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<Option<anamnesis_core::challenges::CodingChallenge>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let course_dir = root.join("courses").join(&course_id);
    anamnesis_core::challenges::load_or_backfill_lesson_challenge(
        &course_dir,
        &course_id,
        &module_id,
        &lesson_id,
    )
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

fn purge_unverified_kolibri_v2_quizzes(
    ar: &Path,
    ur: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) {
    if !course_id.starts_with("ka-") {
        return;
    }
    let lesson_dir = ar
        .join("courses")
        .join(course_id)
        .join(module_id)
        .join(lesson_id);
    if !lesson_dir.is_dir() || lesson_dir.join(".kolibri_v3.json").is_file() {
        return;
    }
    let mut purged_any = false;
    for qi in 1..=4 {
        let qdir = lesson_dir.join(format!("quiz_{qi:02}"));
        let qpath = qdir.join("quiz.json");
        if !qpath.is_file() {
            continue;
        }
        let is_perseus = std::fs::read_to_string(&qpath)
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .is_some_and(|v| {
                v.get("meta")
                    .and_then(|m| m.get("sourcePlatform"))
                    .and_then(|s| s.as_str())
                    == Some("khan-academy-perseus")
                    || v.get("sourcePlatform").and_then(|s| s.as_str())
                        == Some("khan-academy-perseus")
            });
        if is_perseus {
            let _ = std::fs::remove_dir_all(&qdir);
            purged_any = true;
        }
    }
    let v2_stamp = lesson_dir.join(".kolibri_v2.json");
    if v2_stamp.is_file() {
        let _ = std::fs::remove_file(&v2_stamp);
        purged_any = true;
    }
    if purged_any {
        let lesson_slug = deck_pack_slug(&format!("lesson-{course_id}-{module_id}-{lesson_id}"));
        for root in [ar, ur] {
            for ex_idx in 1..=4 {
                let blob = root
                    .join("p2p-packs")
                    .join(format!("{lesson_slug}-ex{ex_idx}.perseus"));
                if blob.is_file() {
                    let _ = std::fs::remove_file(&blob);
                }
            }
        }
    }
}

#[tauri::command]
fn get_lesson_quizzes(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<Vec<LessonQuizEntry>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    purge_unverified_kolibri_v2_quizzes(&root, &user_root, &course_id, &module_id, &lesson_id);
    list_lesson_quizzes(&root, &course_id, &module_id, &lesson_id)
}

#[tauri::command]
fn get_lesson_media_assets(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<Vec<LessonMediaAsset>, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    list_lesson_media_assets(&root, &course_id, &module_id, &lesson_id)
}

#[tauri::command]
fn read_binary_asset_data_url(
    state: State<'_, AppState>,
    course_id: String,
    relative_path: String,
    mime: String,
) -> Result<String, String> {
    const MAX_BYTES: u64 = 25 * 1024 * 1024;
    let safe_mime = mime.trim();
    if !safe_mime.starts_with("audio/") && safe_mime != "application/pdf" {
        return Err(format!("Unsupported media MIME type: {}", safe_mime));
    }
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let path = resolve_course_file(&root, &course_id, &relative_path)?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("Asset not found: {}", e))?;
    if !meta.is_file() {
        return Err(format!("Asset is not a file: {}", relative_path));
    }
    if meta.len() > MAX_BYTES {
        return Err(format!(
            "Asset exceeds {} MB inline playback limit",
            MAX_BYTES / (1024 * 1024)
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Failed reading asset: {}", e))?;
    Ok(format!("data:{};base64,{}", safe_mime, encode_base64(&bytes)))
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
    let summary = compute_streak_summary(&events, Local::now().date_naive());
    drop(user_root);
    trigger_coach_warm_from_state(&state);
    Ok(summary)
}

fn record_craft_event(user_root: &Path, verb: &str, platform: &str, title: String) {
    let ev = LearningEvent {
        id: format!("craft-{}-{}", verb, Utc::now().timestamp_millis()),
        timestamp: now_iso(),
        client: "anamnesis-desktop".to_string(),
        verb: verb.to_string(),
        modality: "craft".to_string(),
        target: anamnesis_core::events::EventTarget {
            platform: Some(platform.to_string()),
            title: Some(title),
            ..Default::default()
        },
        evaluations: Vec::new(),
        result: anamnesis_core::events::EventResult::default(),
        dedupe_key: None,
    };
    let _ = append_events(user_root, &[ev]);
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
    record_craft_event(&user_root, "crafted", "deck-author", format!("Crafted card in {}", deck.title));
    drop(user_root);
    trigger_coach_warm_from_state(&state);
    Ok(deck.cards.len())
}

#[tauri::command]
fn import_deck_file(
    state: State<'_, AppState>,
    file_path: String,
    deck_title: Option<String>,
    udc_code: Option<String>,
) -> Result<DeckImportResult, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?;
    let res = import_deck_any_file_with_udc(
        &user_root,
        Path::new(file_path.trim()),
        deck_title.as_deref(),
        udc_code.as_deref(),
    )?;
    record_craft_event(&user_root, "authored", "deck-author", format!("Curated deck {}", res.deck_title));
    drop(user_root);
    trigger_content_assessment_from_state(&state);
    Ok(res)
}

#[tauri::command]
async fn import_local_course_source_cmd(
    state: State<'_, AppState>,
    source_path: String,
    title_override: Option<String>,
    udc_code: Option<String>,
) -> Result<anamnesis_core::local_import::LocalCourseImportReport, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let src = PathBuf::from(source_path.trim());
    let report = tokio::task::spawn_blocking(move || {
        anamnesis_core::local_import::import_local_course_source(
            &ar,
            &src,
            title_override.as_deref(),
            udc_code.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Local import worker failed: {e}"))??;
    trigger_content_assessment_from_state(&state);
    Ok(report)
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct OutlineHydrationReport {
    course_id: String,
    module_id: String,
    lesson_id: String,
    downloaded_files: Vec<String>,
    delivery_source: String,
    message: String,
}

#[tauri::command]
fn build_placement_assessment_cmd(
    state: State<'_, AppState>,
    course_id: Option<String>,
    udc_code: Option<String>,
) -> Result<anamnesis_core::placement::PlacementAssessment, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    anamnesis_core::placement::build_placement_assessment(
        &ar,
        &ur,
        &anamnesis_core::placement::PlacementRequest {
            course_id,
            udc_code,
        },
    )
}

#[tauri::command]
fn next_placement_stage_cmd(
    total_stages: usize,
    outcomes: Vec<anamnesis_core::placement::StageOutcome>,
) -> Option<usize> {
    anamnesis_core::placement::next_adaptive_stage_to_probe(total_stages, &outcomes)
}

#[tauri::command]
fn compute_placement_frontier_cmd(
    total_stages: usize,
    outcomes: Vec<anamnesis_core::placement::StageOutcome>,
) -> usize {
    anamnesis_core::placement::compute_frontier_stage(total_stages, &outcomes)
}

#[tauri::command]
async fn apply_placement_result_cmd(
    state: State<'_, AppState>,
    request: anamnesis_core::placement::ApplyPlacementRequest,
    download_mode: Option<String>,
) -> Result<anamnesis_core::placement::ApplyPlacementReport, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let report = tokio::task::spawn_blocking(move || {
        anamnesis_core::placement::apply_placement_result(&ar, &ur, &request)
    })
    .await
    .map_err(|e| format!("Placement apply failed: {e}"))??;

    if let Some(ref start) = report.recommended_start {
        if let Ok(mut cfg) = state.config.write() {
            cfg.last_opened = Some(LastOpenedLesson {
                course_id: start.course_id.clone(),
                course_title: start.course_title.clone(),
                module_id: start.module_id.clone(),
                lesson_id: start.lesson_id.clone(),
                lesson_title: start.lesson_title.clone(),
            });
            let _ = save_config(&state.config_path, &cfg);
        }
    }

    match download_mode.as_deref().map(str::trim) {
        Some("one_ahead") => {
            if let Ok(mut cfg) = state.config.write() {
                cfg.prefetch_next_lesson = true;
                let _ = save_config(&state.config_path, &cfg);
            }
            // Download strictly starting at the learner's recommended frontier lesson —
            // never wasting bandwidth on skipped beginner lessons!
            if let Some(ref start) = report.recommended_start {
                let ar_bg = state.archive_root.read().map_err(|e| e.to_string())?.clone();
                let ur_bg = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
                let cid = start.course_id.clone();
                let mid = start.module_id.clone();
                let lid = start.lesson_id.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = hydrate_outline_lesson_media_internal(&ar_bg, &ur_bg, &cid, &mid, &lid)
                        .await;
                });
            }
        }
        Some("full_course") => {
            let target_cid = report
                .shelved_course_id
                .as_deref()
                .or_else(|| report.recommended_start.as_ref().map(|r| r.course_id.as_str()));
            if let Some(cid) = target_cid {
                let _ = spawn_full_course_download(&state, cid);
            }
        }
        _ => {}
    }

    trigger_content_assessment_from_state(&state);
    trigger_coach_warm_from_state(&state);
    Ok(report)
}

#[tauri::command]
async fn get_complementary_course_suggestions_cmd(
    state: State<'_, AppState>,
    focus_course_id: Option<String>,
    udc_code: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<anamnesis_core::curriculum::ComplementaryCourseSuggestion>, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let gen = state.library_generation.load(Ordering::SeqCst);
    let caches = Arc::clone(&state.tab_caches);
    let clamped_limit = limit.unwrap_or(3).clamp(1, 8);
    let cache_key = format!(
        "{}|{}|{}",
        focus_course_id.as_deref().unwrap_or(""),
        udc_code.as_deref().unwrap_or(""),
        clamped_limit
    );
    tokio::task::spawn_blocking(move || {
        let fp = archive_freshness_fingerprint(&ar, &ur, None, None, gen);
        if let Ok(guard) = caches.read() {
            if let Some((cached_fp, val)) = guard.complementary_courses.get(&cache_key) {
                if *cached_fp == fp {
                    return val.clone();
                }
            }
        }
        let val = anamnesis_core::curriculum::recommend_complementary_courses(
            &ar,
            &ur,
            focus_course_id.as_deref(),
            udc_code.as_deref(),
            clamped_limit,
        );
        if let Ok(mut guard) = caches.write() {
            TabSnapshotCache::insert_bounded(&mut guard.complementary_courses, cache_key, fp, val.clone());
        }
        val
    })
    .await
    .map_err(|e| format!("Course suggestions worker failed: {e}"))
}

#[tauri::command]
fn list_curriculum_frameworks_cmd(
    state: State<'_, AppState>,
    udc_code: Option<String>,
    query: Option<String>,
) -> Result<Vec<anamnesis_core::curriculum::CurriculumFrameworkSummary>, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    Ok(anamnesis_core::curriculum::list_curriculum_frameworks(
        &ar,
        udc_code.as_deref(),
        query.as_deref(),
    ))
}

#[tauri::command]
async fn install_curriculum_outline_cmd(
    state: State<'_, AppState>,
    framework_id: String,
    udc_code: Option<String>,
    download_mode: Option<String>,
) -> Result<CourseManifest, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let manifest = tokio::task::spawn_blocking(move || {
        anamnesis_core::curriculum::materialize_curriculum_outline(
            &ar,
            &framework_id,
            udc_code.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Outline setup failed: {e}"))??;

    match download_mode.as_deref().map(str::trim) {
        Some("one_ahead") => {
            if let Ok(mut cfg) = state.config.write() {
                cfg.prefetch_next_lesson = true;
                let _ = save_config(&state.config_path, &cfg);
            }
            if let Some((mid, lid)) = first_unarchived_downloadable_lesson(&manifest) {
                let ar_bg = state.archive_root.read().map_err(|e| e.to_string())?.clone();
                let ur_bg = ur.clone();
                let cid_bg = manifest.id.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = hydrate_outline_lesson_media_internal(
                        &ar_bg,
                        &ur_bg,
                        &cid_bg,
                        &mid,
                        &lid,
                    )
                    .await;
                });
            }
        }
        Some("full_course") => {
            let _ = spawn_full_course_download(&state, &manifest.id);
        }
        _ => {}
    }

    trigger_content_assessment_from_state(&state);
    Ok(manifest)
}

fn outline_origin_of_lesson(les: &anamnesis_core::spec::CourseLesson) -> Option<String> {
    les.assets.iter().find_map(|a| {
        let s = a.source_platform.as_deref()?;
        if s.starts_with("kolibri:")
            || s.starts_with("ia:")
            || s.starts_with("peertube:")
            || s.starts_with("phet:")
            || s.starts_with("pdf:")
            || s.starts_with("dib_kap:")
        {
            Some(s.to_string())
        } else {
            None
        }
    })
}

fn outline_primary_spec(origin_src: &str) -> (&'static str, &'static str, usize) {
    if origin_src.starts_with("phet:") {
        ("simulation.html", "html", 25 * 1024 * 1024)
    } else if origin_src.starts_with("pdf:") || origin_src.starts_with("dib_kap:") {
        ("document.pdf", "pdf", 120 * 1024 * 1024)
    } else {
        ("video.mp4", "mp4", 250 * 1024 * 1024)
    }
}

fn first_unarchived_downloadable_lesson(manifest: &CourseManifest) -> Option<(String, String)> {
    for mo in &manifest.modules {
        for les in &mo.lessons {
            if les.is_removed() {
                continue;
            }
            let Some(src) = outline_origin_of_lesson(les) else {
                continue;
            };
            let _ = src;
            let already_archived = les.assets.iter().any(|a| {
                a.status == "archived"
                    && matches!(a.asset_type.as_str(), "video" | "pdf" | "simulation")
            });
            if !already_archived {
                return Some((mo.id.clone(), les.id.clone()));
            }
        }
    }
    None
}

fn spawn_full_course_download(
    state: &AppState,
    course_id: &str,
) -> Result<CourseDownloadProgress, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let (native_lang, auto_disabled) = state
        .config
        .read()
        .map(|c| (c.native_language.clone(), c.speech_auto_download_disabled))
        .unwrap_or_else(|_| (detect_os_native_language(), false));

    if let Ok(guard) = state.course_downloads.read() {
        if let Some(existing) = guard.get(course_id) {
            if existing.state == "running" {
                return Ok(existing.clone());
            }
        }
    }

    let course_dir = ar.join("courses").join(course_id);
    let manifest_path = course_dir.join("course.json");
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Could not read course manifest for '{course_id}': {e}"))?;
    let manifest: CourseManifest = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid course.json for '{course_id}': {e}"))?;

    let mut targets: Vec<(String, String, String, &'static str)> = Vec::new();
    let mut already_done = 0usize;
    for mo in &manifest.modules {
        for les in &mo.lessons {
            if les.is_removed() {
                continue;
            }
            let Some(src) = outline_origin_of_lesson(les) else {
                continue;
            };
            let (primary_file, _, _) = outline_primary_spec(&src);
            let lesson_dir = course_dir.join(&mo.id).join(&les.id);
            let exists = if src.starts_with("kolibri:") {
                lesson_dir.join(".kolibri_v3.json").is_file()
                    && (std::fs::metadata(lesson_dir.join(primary_file))
                        .is_ok_and(|m| m.is_file() && m.len() > 1024)
                        || lesson_dir.join("quiz_01/quiz.json").is_file()
                        || lesson_dir.join("simulation.html").is_file()
                        || lesson_dir.join("document.pdf").is_file()
                        || lesson_dir.join("challenge.json").is_file())
            } else {
                std::fs::metadata(lesson_dir.join(primary_file))
                    .is_ok_and(|m| m.is_file() && m.len() > 1024)
            };
            if exists {
                already_done += 1;
            }
            targets.push((mo.id.clone(), les.id.clone(), les.title.clone(), primary_file));
        }
    }

    if targets.is_empty() {
        return Err(
            "This roadmap contains text notes only (already saved offline).".to_string(),
        );
    }

    let total = targets.len();
    if already_done >= total {
        let done = CourseDownloadProgress {
            course_id: course_id.to_string(),
            course_title: manifest.title,
            state: "completed".to_string(),
            total_lessons: total,
            completed_lessons: total,
            failed_lessons: 0,
            current_lesson_title: String::new(),
            message: "All lessons are already downloaded offline.".to_string(),
        };
        if let Ok(mut guard) = state.course_downloads.write() {
            guard.insert(course_id.to_string(), done.clone());
        }
        return Ok(done);
    }

    let initial = CourseDownloadProgress {
        course_id: course_id.to_string(),
        course_title: manifest.title.clone(),
        state: "running".to_string(),
        total_lessons: total,
        completed_lessons: already_done,
        failed_lessons: 0,
        current_lesson_title: targets
            .iter()
            .find(|(m, l, _, f)| {
                !std::fs::metadata(course_dir.join(m).join(l).join(f))
                    .is_ok_and(|mt| mt.is_file() && mt.len() > 1024)
            })
            .map(|(_, _, t, _)| t.clone())
            .unwrap_or_default(),
        message: format!("Downloading full course ({already_done}/{total} ready offline)…"),
    };

    let cancel_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut cg) = state.course_download_cancels.write() {
        cg.insert(course_id.to_string(), Arc::clone(&cancel_flag));
    }
    if let Ok(mut dg) = state.course_downloads.write() {
        dg.insert(course_id.to_string(), initial.clone());
    }

    let downloads_arc = Arc::clone(&state.course_downloads);
    let cancels_arc = Arc::clone(&state.course_download_cancels);
    let llm_sidecar = state.llm_sidecar.clone();
    let coach_cache = Arc::clone(&state.coach_cache);
    let coach_warming = Arc::clone(&state.coach_warming);
    let assessing_content = Arc::clone(&state.assessing_content);
    let cid = course_id.to_string();
    let ctitle = manifest.title;

    tauri::async_runtime::spawn(async move {
        let mut completed = 0usize;
        let mut failed = 0usize;
        let mut cancelled = false;

        for (mid, lid, ltitle, _primary) in targets {
            if cancel_flag.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            if let Ok(mut dg) = downloads_arc.write() {
                dg.insert(
                    cid.clone(),
                    CourseDownloadProgress {
                        course_id: cid.clone(),
                        course_title: ctitle.clone(),
                        state: "running".to_string(),
                        total_lessons: total,
                        completed_lessons: completed,
                        failed_lessons: failed,
                        current_lesson_title: ltitle.clone(),
                        message: format!("Downloading ({completed}/{total}): {ltitle}"),
                    },
                );
            }
            match hydrate_outline_lesson_media_internal(&ar, &ur, &cid, &mid, &lid).await {
                Ok(_) => completed += 1,
                Err(_) => failed += 1,
            }
        }

        let (final_state, final_msg) = if cancelled {
            (
                "cancelled".to_string(),
                format!("Paused ({completed}/{total} saved offline). Resume anytime."),
            )
        } else if failed == 0 {
            (
                "completed".to_string(),
                format!("All {completed}/{total} lessons downloaded offline!"),
            )
        } else if completed > 0 {
            (
                "partial".to_string(),
                format!("{completed}/{total} lessons downloaded ({failed} unavailable right now)."),
            )
        } else {
            (
                "failed".to_string(),
                "Could not download lessons right now (offline or origin unreachable).".to_string(),
            )
        };

        if let Ok(mut dg) = downloads_arc.write() {
            dg.insert(
                cid.clone(),
                CourseDownloadProgress {
                    course_id: cid.clone(),
                    course_title: ctitle,
                    state: final_state,
                    total_lessons: total,
                    completed_lessons: completed,
                    failed_lessons: failed,
                    current_lesson_title: String::new(),
                    message: final_msg,
                },
            );
        }
        if let Ok(mut cg) = cancels_arc.write() {
            cg.remove(&cid);
        }
        spawn_background_content_assessment(
            ar,
            ur,
            native_lang,
            auto_disabled,
            llm_sidecar,
            coach_cache,
            coach_warming,
            assessing_content,
        );
    });

    Ok(initial)
}

#[tauri::command]
fn start_full_course_download_cmd(
    state: State<'_, AppState>,
    course_id: String,
) -> Result<CourseDownloadProgress, String> {
    spawn_full_course_download(&state, &course_id)
}

#[tauri::command]
fn get_course_download_progress_cmd(
    state: State<'_, AppState>,
    course_id: Option<String>,
) -> Result<Vec<CourseDownloadProgress>, String> {
    let guard = state.course_downloads.read().map_err(|e| e.to_string())?;
    let mut list: Vec<CourseDownloadProgress> = match course_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(cid) => guard.get(cid).cloned().into_iter().collect(),
        None => guard.values().cloned().collect(),
    };
    list.sort_by(|a, b| a.course_id.cmp(&b.course_id));
    Ok(list)
}

#[tauri::command]
fn cancel_course_download_cmd(
    state: State<'_, AppState>,
    course_id: String,
) -> Result<bool, String> {
    let flag = state
        .course_download_cancels
        .read()
        .map_err(|e| e.to_string())?
        .get(course_id.trim())
        .cloned();
    if let Some(f) = flag {
        f.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

fn kolibri_pack_cache_path(archive_root: &Path, channel_id: &str) -> PathBuf {
    archive_root
        .join("p2p-packs")
        .join(format!("kolibri-{channel_id}.sqlite3"))
}

fn find_cached_media_blob(
    archive_root: &Path,
    user_root: &Path,
    slug: &str,
    ext: &str,
) -> Option<PathBuf> {
    let name = format!("{slug}.{ext}");
    for root in [archive_root, user_root] {
        let p = root.join("p2p-packs").join(&name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[tauri::command]
fn get_lesson_simulation_html(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<Option<String>, String> {
    const MAX_SIM_BYTES: u64 = 25 * 1024 * 1024;
    let root = state.archive_root.read().map_err(|e| e.to_string())?;
    let rel = format!("{module_id}/{lesson_id}/simulation.html");
    let path = match resolve_course_file(&root, &course_id, &rel) {
        Ok(p) => p,
        Err(_) => return Ok(None),
    };
    if !path.is_file() {
        return Ok(None);
    }
    let meta = std::fs::metadata(&path).map_err(|e| format!("Simulation stat failed: {e}"))?;
    if meta.len() > MAX_SIM_BYTES {
        return Err("Simulation HTML exceeds the 25 MB offline safety limit.".to_string());
    }
    let html = std::fs::read_to_string(&path)
        .map_err(|e| format!("Could not read simulation HTML: {e}"))?;
    Ok(Some(html))
}

struct ArchivedMediaFlags {
    video: bool,
    vtt: bool,
    pdf: bool,
    sim: bool,
    quiz_files: Vec<String>,
    clear_unfulfilled_video_outline: bool,
}

fn mark_outline_assets_archived(
    manifest: &mut CourseManifest,
    module_id: &str,
    lesson_id: &str,
    source_tag: &str,
    flags: ArchivedMediaFlags,
) {
    let Some(mo) = manifest.modules.iter_mut().find(|m| m.id == module_id) else {
        return;
    };
    let Some(les) = mo.lessons.iter_mut().find(|l| l.id == lesson_id) else {
        return;
    };
    for a in &mut les.assets {
        if (flags.video && a.asset_type == "video")
            || (flags.pdf && a.asset_type == "pdf")
            || (flags.sim && a.asset_type == "simulation")
        {
            a.status = "archived".to_string();
        }
    }
    if flags.clear_unfulfilled_video_outline && !flags.video {
        les.assets
            .retain(|a| !(a.asset_type == "video" && a.status == "outline"));
    }
    for qrel in flags.quiz_files {
        if !les.assets.iter().any(|a| a.asset_type == "quiz" && a.file == qrel) {
            les.assets.push(anamnesis_core::spec::LessonAsset {
                asset_type: "quiz".to_string(),
                file: qrel,
                html_file: None,
                source_platform: Some("khan-academy-perseus".to_string()),
                external_url: if les.source_url.is_empty() {
                    None
                } else {
                    Some(les.source_url.clone())
                },
                status: "archived".to_string(),
            });
        }
    }
    if flags.vtt && !les.assets.iter().any(|a| a.asset_type == "captions") {
        les.assets.push(anamnesis_core::spec::LessonAsset {
            asset_type: "captions".to_string(),
            file: "captions.vtt".to_string(),
            html_file: None,
            source_platform: Some(source_tag.to_string()),
            external_url: None,
            status: "archived".to_string(),
        });
    }
    if flags.pdf && !les.assets.iter().any(|a| a.asset_type == "pdf") {
        les.assets.push(anamnesis_core::spec::LessonAsset {
            asset_type: "pdf".to_string(),
            file: "document.pdf".to_string(),
            html_file: None,
            source_platform: Some(source_tag.to_string()),
            external_url: None,
            status: "archived".to_string(),
        });
    }
    if flags.sim && !les.assets.iter().any(|a| a.asset_type == "simulation") {
        les.assets.push(anamnesis_core::spec::LessonAsset {
            asset_type: "simulation".to_string(),
            file: "simulation.html".to_string(),
            html_file: None,
            source_platform: Some(source_tag.to_string()),
            external_url: None,
            status: "archived".to_string(),
        });
    }
}

#[tauri::command]
async fn hydrate_outline_lesson_media_cmd(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
) -> Result<OutlineHydrationReport, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let report = hydrate_outline_lesson_media_internal(&ar, &ur, &course_id, &module_id, &lesson_id).await?;
    trigger_content_assessment_from_state(&state);
    Ok(report)
}

async fn hydrate_outline_lesson_media_internal(
    ar: &Path,
    ur: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
) -> Result<OutlineHydrationReport, String> {
    let ar = ar.to_path_buf();
    let ur = ur.to_path_buf();
    let course_id = course_id.to_string();
    let module_id = module_id.to_string();
    let lesson_id = lesson_id.to_string();
    let gw = active_freenet_gateway_url(&ur);

    let course_dir = ar.join("courses").join(&course_id);
    let manifest_path = course_dir.join("course.json");
    let raw_manifest = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Could not read course manifest: {e}"))?;
    let mut manifest: CourseManifest = serde_json::from_str(&raw_manifest)
        .map_err(|e| format!("Invalid course.json: {e}"))?;

    let (unit_title, lesson_title, origin_src_opt) = {
        let mo = manifest
            .modules
            .iter()
            .find(|m| m.id == module_id)
            .ok_or_else(|| format!("Module '{module_id}' not found."))?;
        let les = mo
            .lessons
            .iter()
            .find(|l| l.id == lesson_id)
            .ok_or_else(|| format!("Lesson '{lesson_id}' not found."))?;
        (mo.title.clone(), les.title.clone(), outline_origin_of_lesson(les))
    };

    let origin_src = origin_src_opt.ok_or_else(|| {
        "This lesson does not have a linked open-channel download source yet. You can still open the source link or add local media files.".to_string()
    })?;

    let (primary_file, primary_ext, primary_max_bytes) = outline_primary_spec(&origin_src);

    let lesson_dir = course_dir.join(&module_id).join(&lesson_id);
    std::fs::create_dir_all(&lesson_dir)
        .map_err(|e| format!("Could not prepare lesson folder: {e}"))?;

    // Self-heal any poisoned v2 Perseus quizzes before checking stamp / P2P cache.
    purge_unverified_kolibri_v2_quizzes(&ar, &ur, &course_id, &module_id, &lesson_id);

    // Fast-path resumability check:
    // - Non-Kolibri lessons skip when the primary file already exists.
    // - Kolibri lessons skip only when `.kolibri_v3.json` is present AND at least one
    //   asset (video, quiz, simulation, PDF, or built-in coding challenge) is on disk.
    let is_kolibri_origin = origin_src.starts_with("kolibri:");
    let primary_path = lesson_dir.join(primary_file);
    let primary_on_disk = std::fs::metadata(&primary_path).is_ok_and(|m| m.is_file() && m.len() > 1024);
    let kolibri_v3_stamped = lesson_dir.join(".kolibri_v3.json").is_file();
    let has_any_kolibri_payload = primary_on_disk
        || lesson_dir.join("quiz_01/quiz.json").is_file()
        || lesson_dir.join("simulation.html").is_file()
        || lesson_dir.join("document.pdf").is_file()
        || lesson_dir.join("challenge.json").is_file();
    if (!is_kolibri_origin && primary_on_disk) || (is_kolibri_origin && kolibri_v3_stamped && has_any_kolibri_payload) {
        let mut files = Vec::new();
        if primary_on_disk {
            files.push(primary_file.to_string());
        }
        let got_vtt = std::fs::metadata(lesson_dir.join("captions.vtt"))
            .is_ok_and(|m| m.is_file() && m.len() > 32);
        if got_vtt {
            files.push("captions.vtt".to_string());
        }
        let got_pdf_side = primary_ext != "pdf"
            && std::fs::metadata(lesson_dir.join("document.pdf"))
                .is_ok_and(|m| m.is_file() && m.len() > 1024);
        if got_pdf_side {
            files.push("document.pdf".to_string());
        }
        let got_sim_side = primary_ext != "html"
            && std::fs::metadata(lesson_dir.join("simulation.html"))
                .is_ok_and(|m| m.is_file() && m.len() > 512);
        if got_sim_side {
            files.push("simulation.html".to_string());
        }
        let mut existing_quizzes = Vec::new();
        for qi in 1..=4 {
            let qrel = format!("quiz_{qi:02}/quiz.json");
            if lesson_dir.join(&qrel).is_file() {
                files.push(qrel.clone());
                existing_quizzes.push(qrel);
            }
        }
        if lesson_dir.join("challenge.json").is_file() {
            files.push("challenge.json".to_string());
        }
        mark_outline_assets_archived(
            &mut manifest,
            &module_id,
            &lesson_id,
            &origin_src,
            ArchivedMediaFlags {
                video: primary_ext == "mp4" && primary_on_disk,
                vtt: got_vtt,
                pdf: (primary_ext == "pdf" && primary_on_disk) || got_pdf_side,
                sim: (primary_ext == "html" && primary_on_disk) || got_sim_side,
                quiz_files: existing_quizzes,
                clear_unfulfilled_video_outline: is_kolibri_origin && !primary_on_disk,
            },
        );
        let _ = std::fs::write(
            &manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap_or_default(),
        );
        return Ok(OutlineHydrationReport {
            course_id,
            module_id,
            lesson_id,
            downloaded_files: files,
            delivery_source: "already_archived".to_string(),
            message: "Already downloaded offline.".to_string(),
        });
    }

    let lesson_slug = deck_pack_slug(&format!("lesson-{course_id}-{module_id}-{lesson_id}"));

    // Tier 1: Instant local P2P pack cache (0 ms, offline-ready).
    // For Kolibri lessons without `.kolibri_v2.json`, check cached primary + proceed to pick up
    // any companion `.perseus` exercises that weren't fetched in v1 yet.
    if !is_kolibri_origin {
        if let Some(cached_primary) = find_cached_media_blob(&ar, &ur, &lesson_slug, primary_ext) {
            let _ = std::fs::copy(&cached_primary, lesson_dir.join(primary_file));
            let mut files = vec![primary_file.to_string()];
            let got_video = primary_ext == "mp4";
            let got_sim = primary_ext == "html";
            let mut got_pdf = primary_ext == "pdf";
            let mut got_vtt = false;
            if let Some(cached_vtt) = find_cached_media_blob(&ar, &ur, &lesson_slug, "vtt") {
                let _ = std::fs::copy(&cached_vtt, lesson_dir.join("captions.vtt"));
                files.push("captions.vtt".to_string());
                got_vtt = true;
            }
            if !got_pdf {
                if let Some(cached_pdf) = find_cached_media_blob(&ar, &ur, &lesson_slug, "pdf") {
                    let _ = std::fs::copy(&cached_pdf, lesson_dir.join("document.pdf"));
                    files.push("document.pdf".to_string());
                    got_pdf = true;
                }
            }
            mark_outline_assets_archived(
                &mut manifest,
                &module_id,
                &lesson_id,
                &origin_src,
                ArchivedMediaFlags {
                    video: got_video,
                    vtt: got_vtt,
                    pdf: got_pdf,
                    sim: got_sim,
                    quiz_files: Vec::new(),
                    clear_unfulfilled_video_outline: false,
                },
            );
            let _ = std::fs::write(
                &manifest_path,
                serde_json::to_string_pretty(&manifest).unwrap_or_default(),
            );
            return Ok(OutlineHydrationReport {
                course_id,
                module_id,
                lesson_id,
                downloaded_files: files,
                delivery_source: "p2p_local_cache".to_string(),
                message: "Loaded instantly from your local P2P pack cache.".to_string(),
            });
        }
    }

    ensure_rustls_crypto_provider();

    // Tier 2: Active Freenet node lookup for the lesson media pack.
    let contract_key = derive_contract_key(
        FreenetContractKind::Pack,
        &format!("outline-media:{lesson_slug}"),
    );
    if let Some(ref gw_url) = gw {
        if let Ok(fn_cli) = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(1800))
            .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
            .build()
        {
            let fn_url = format!("{gw_url}/v1/contract/{}", percent_encode_component(&contract_key));
            if let Ok(resp) = fn_cli.get(&fn_url).send().await {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        let min_bytes = if primary_ext == "html" { 1_024 } else { 16_384 };
                        if bytes.len() > min_bytes && bytes.len() <= primary_max_bytes {
                            std::fs::write(lesson_dir.join(primary_file), &bytes)
                                .map_err(|e| format!("Failed saving lesson asset from Freenet: {e}"))?;
                            let _ = cache_pack_bytes_and_publish(
                                &ar,
                                &ur,
                                &lesson_slug,
                                primary_ext,
                                &lesson_title,
                                manifest.classification.as_ref().map(|c| c.code.as_str()),
                                Some(&manifest.license),
                                &bytes,
                            );
                            mark_outline_assets_archived(
                                &mut manifest,
                                &module_id,
                                &lesson_id,
                                &origin_src,
                                ArchivedMediaFlags {
                                    video: primary_ext == "mp4",
                                    vtt: false,
                                    pdf: primary_ext == "pdf",
                                    sim: primary_ext == "html",
                                    quiz_files: Vec::new(),
                                    clear_unfulfilled_video_outline: false,
                                },
                            );
                            let _ = std::fs::write(
                                &manifest_path,
                                serde_json::to_string_pretty(&manifest).unwrap_or_default(),
                            );
                            return Ok(OutlineHydrationReport {
                                course_id,
                                module_id,
                                lesson_id,
                                downloaded_files: vec![primary_file.to_string()],
                                delivery_source: "freenet_p2p".to_string(),
                                message: "Downloaded lesson media directly over Freenet P2P."
                                    .to_string(),
                            });
                        }
                    }
                }
            }
        }
    }

    // Tier 3: Official Open Origin fallback (Kolibri Studio, Internet Archive MIT OCW,
    // Blender Foundation PeerTube, PhET CU Boulder, OpenStax / COERLL PDF).
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not initialize open-origin download client: {e}"))?;

    let mut downloaded_files = Vec::new();
    let mut quiz_files: Vec<String> = Vec::new();
    let mut got_video = false;
    let mut got_vtt = false;
    let mut got_pdf = false;
    let mut got_sim = false;
    let mut clear_video_outline = false;
    let delivery_source: String;
    let report_msg: String;

    if let Some(channel_id) = origin_src.strip_prefix("kolibri:") {
        // Respect any v1 video/captions/pdf/sim already saved on disk so we don't re-download them.
        if primary_on_disk && primary_ext == "mp4" {
            got_video = true;
        }
        if std::fs::metadata(lesson_dir.join("captions.vtt"))
            .is_ok_and(|m| m.is_file() && m.len() > 32)
        {
            got_vtt = true;
        }
        if std::fs::metadata(lesson_dir.join("document.pdf"))
            .is_ok_and(|m| m.is_file() && m.len() > 1024)
        {
            got_pdf = true;
        }
        if std::fs::metadata(lesson_dir.join("simulation.html"))
            .is_ok_and(|m| m.is_file() && m.len() > 512)
        {
            got_sim = true;
        }

        let db_path = kolibri_pack_cache_path(&ar, channel_id);
        let sqlite_bytes = if db_path.is_file() {
            std::fs::read(&db_path)
                .map_err(|e| format!("Could not read cached channel index: {e}"))?
        } else {
            let db_url = format!(
                "{}/content/databases/{channel_id}.sqlite3",
                anamnesis_core::curriculum::KOLIBRI_STUDIO_BASE_URL
            );
            let resp = client.get(&db_url).send().await.map_err(|e| {
                format!("Could not reach the Kolibri Studio open channel index (offline?): {e}")
            })?;
            if !resp.status().is_success() {
                return Err(format!(
                    "Kolibri Studio channel index returned HTTP {}. You can open the source lesson link directly in your browser.",
                    resp.status()
                ));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("Failed reading Kolibri channel index: {e}"))?;
            if bytes.len() > 160 * 1024 * 1024 || bytes.len() < 100 {
                return Err("Channel index exceeded safety size limit or was empty.".to_string());
            }
            if let Some(parent) = db_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&db_path, &bytes);
            bytes.to_vec()
        };

        let c_title = manifest.title.clone();
        let u_title = unit_title.clone();
        let l_title = lesson_title.clone();
        let resolved = tokio::task::spawn_blocking(move || {
            anamnesis_core::curriculum::resolve_kolibri_lesson_assets_from_sqlite(
                &sqlite_bytes,
                &c_title,
                &u_title,
                &l_title,
            )
        })
        .await
        .map_err(|e| format!("Channel index lookup failed: {e}"))??;

        let mut exercise_slot = 0usize;
        let lesson_source_url = manifest
            .modules
            .iter()
            .find(|m| m.id == module_id)
            .and_then(|m| m.lessons.iter().find(|l| l.id == lesson_id))
            .map(|l| l.source_url.clone())
            .unwrap_or_default();

        for asset in resolved {
            match asset.extension.as_str() {
                "mp4" | "webm" if !got_video => {
                    let cached_opt = find_cached_media_blob(&ar, &ur, &lesson_slug, &asset.extension);
                    let bytes = if let Some(cp) = cached_opt {
                        std::fs::read(&cp).ok()
                    } else {
                        match client.get(&asset.storage_url).send().await {
                            Ok(r) if r.status().is_success() => r.bytes().await.ok().map(|b| b.to_vec()),
                            _ => None,
                        }
                    };
                    if let Some(b) = bytes {
                        if !b.is_empty() && b.len() <= 250 * 1024 * 1024
                            && std::fs::write(lesson_dir.join("video.mp4"), &b).is_ok()
                        {
                            got_video = true;
                            let _ = cache_pack_bytes_and_publish(
                                &ar,
                                &ur,
                                &lesson_slug,
                                &asset.extension,
                                &lesson_title,
                                manifest.classification.as_ref().map(|c| c.code.as_str()),
                                Some(&manifest.license),
                                &b,
                            );
                            downloaded_files.push("video.mp4".to_string());
                        }
                    }
                }
                "vtt" if !got_vtt => {
                    let cached_opt = find_cached_media_blob(&ar, &ur, &lesson_slug, "vtt");
                    let bytes = if let Some(cp) = cached_opt {
                        std::fs::read(&cp).ok()
                    } else {
                        match client.get(&asset.storage_url).send().await {
                            Ok(r) if r.status().is_success() => r.bytes().await.ok().map(|b| b.to_vec()),
                            _ => None,
                        }
                    };
                    if let Some(b) = bytes {
                        if !b.is_empty() && b.len() <= 25 * 1024 * 1024
                            && std::fs::write(lesson_dir.join("captions.vtt"), &b).is_ok()
                        {
                            got_vtt = true;
                            let _ = cache_pack_bytes_and_publish(
                                &ar,
                                &ur,
                                &lesson_slug,
                                "vtt",
                                &lesson_title,
                                manifest.classification.as_ref().map(|c| c.code.as_str()),
                                Some(&manifest.license),
                                &b,
                            );
                            downloaded_files.push("captions.vtt".to_string());
                        }
                    }
                }
                "pdf" if !got_pdf => {
                    let resp = match client.get(&asset.storage_url).send().await {
                        Ok(r) if r.status().is_success() => r,
                        _ => continue,
                    };
                    let Ok(bytes) = resp.bytes().await else {
                        continue;
                    };
                    if !bytes.is_empty() && bytes.len() <= 120 * 1024 * 1024
                        && std::fs::write(lesson_dir.join("document.pdf"), &bytes).is_ok()
                    {
                        got_pdf = true;
                        let _ = cache_pack_bytes_and_publish(
                            &ar,
                            &ur,
                            &lesson_slug,
                            "pdf",
                            &lesson_title,
                            manifest.classification.as_ref().map(|c| c.code.as_str()),
                            Some(&manifest.license),
                            &bytes,
                        );
                        downloaded_files.push("document.pdf".to_string());
                    }
                }
                "perseus" if exercise_slot < 2 => {
                    let ex_idx = exercise_slot + 1;
                    let ex_slug = format!("{lesson_slug}-ex{ex_idx}");
                    let cached_opt = find_cached_media_blob(&ar, &ur, &ex_slug, "perseus");
                    let bytes = if let Some(cp) = cached_opt {
                        std::fs::read(&cp).ok()
                    } else {
                        match client.get(&asset.storage_url).send().await {
                            Ok(r) if r.status().is_success() => r.bytes().await.ok().map(|b| b.to_vec()),
                            _ => None,
                        }
                    };
                    if let Some(b) = bytes {
                        if !b.is_empty() && b.len() <= 40 * 1024 * 1024 {
                            let ordered = if asset.assessment_item_ids.is_empty() {
                                None
                            } else {
                                Some(asset.assessment_item_ids.as_slice())
                            };
                            let ex_title = if asset.node_title.trim().is_empty() {
                                format!("{lesson_title} — Practice")
                            } else {
                                asset.node_title.clone()
                            };
                            let ex_url = if lesson_source_url.is_empty() {
                                anamnesis_core::curriculum::KHAN_ACADEMY_ATTRIBUTION_URL.to_string()
                            } else {
                                lesson_source_url.clone()
                            };
                            if let Ok(quiz_payload) = anamnesis_core::perseus::parse_perseus_zip_to_quiz(
                                &b,
                                &ex_title,
                                Some(&course_id),
                                Some(&format!("{module_id}/{lesson_id}")),
                                &ex_url,
                                ordered,
                                &manifest.concepts,
                                16,
                            ) {
                                let qdir = lesson_dir.join(format!("quiz_{ex_idx:02}"));
                                let qrel = format!("quiz_{ex_idx:02}/quiz.json");
                                if std::fs::create_dir_all(&qdir).is_ok()
                                    && std::fs::write(
                                        qdir.join("quiz.json"),
                                        serde_json::to_string_pretty(&quiz_payload).unwrap_or_default(),
                                    )
                                    .is_ok()
                                {
                                    exercise_slot += 1;
                                    let _ = cache_pack_bytes_and_publish(
                                        &ar,
                                        &ur,
                                        &ex_slug,
                                        "perseus",
                                        &ex_title,
                                        manifest.classification.as_ref().map(|c| c.code.as_str()),
                                        Some(&manifest.license),
                                        &b,
                                    );
                                    quiz_files.push(qrel.clone());
                                    downloaded_files.push(qrel);
                                }
                            }
                        }
                    }
                }
                "zip" if asset.node_kind == "html5" && !got_sim => {
                    let resp = match client.get(&asset.storage_url).send().await {
                        Ok(r) if r.status().is_success() => r,
                        _ => continue,
                    };
                    let Ok(bytes) = resp.bytes().await else {
                        continue;
                    };
                    if !bytes.is_empty() && bytes.len() <= 25 * 1024 * 1024 {
                        if let Ok(html) = anamnesis_core::perseus::unpack_kolibri_html5_zip_to_html(&bytes) {
                            if std::fs::write(lesson_dir.join("simulation.html"), html.as_bytes()).is_ok() {
                                got_sim = true;
                                let _ = cache_pack_bytes_and_publish(
                                    &ar,
                                    &ur,
                                    &lesson_slug,
                                    "html",
                                    &lesson_title,
                                    manifest.classification.as_ref().map(|c| c.code.as_str()),
                                    Some(&manifest.license),
                                    html.as_bytes(),
                                );
                                downloaded_files.push("simulation.html".to_string());
                            }
                        }
                    }
                }
                _ => continue,
            }
        }

        // Write completion stamp so full-course downloads & repeat visits skip re-querying SQLite.
        let has_challenge = lesson_dir.join("challenge.json").is_file();
        let any_ready = got_video || got_pdf || got_sim || !quiz_files.is_empty() || has_challenge;
        if !any_ready {
            return Err(
                "No exact matching offline file was found in the Kolibri channel index for this topic yet. Use 'Open Source Lesson ↗' to view it directly on www.khanacademy.org.".to_string(),
            );
        }
        if !got_video {
            clear_video_outline = true;
        }
        let stamp = serde_json::json!({
            "version": 3,
            "hydratedAt": anamnesis_core::events::now_iso(),
            "video": got_video,
            "vtt": got_vtt,
            "pdf": got_pdf,
            "sim": got_sim,
            "quizzes": quiz_files,
            "challenge": has_challenge,
        });
        let _ = std::fs::write(lesson_dir.join(".kolibri_v3.json"), stamp.to_string());
        if downloaded_files.is_empty() && has_challenge {
            downloaded_files.push("challenge.json".to_string());
        } else if downloaded_files.is_empty() && got_video {
            downloaded_files.push("video.mp4".to_string());
        }
        delivery_source = "kolibri_origin".to_string();
        report_msg = if !quiz_files.is_empty() {
            format!(
                "Downloaded from Kolibri Studio open origin ({} interactive exercise(s) unpacked offline) & cached for P2P sharing.",
                quiz_files.len()
            )
        } else if has_challenge && !got_video {
            "Interactive coding challenge is ready offline for this lesson.".to_string()
        } else {
            "Downloaded from Kolibri Studio open origin & cached locally for P2P sharing.".to_string()
        };
    } else if let Some(ia_spec) = origin_src.strip_prefix("ia:") {
        let (item_id_raw, ord_str) = match ia_spec.split_once(':') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (ia_spec.trim(), "0"),
        };
        let lecture_ord = ord_str.parse::<usize>().unwrap_or(0);
        let safe_id = deck_pack_slug(item_id_raw);
        let meta_cache = ar.join("p2p-packs").join(format!("ia-{safe_id}.json"));

        let mut matched_item_id = item_id_raw.to_string();
        let metadata_json = if meta_cache.is_file() {
            std::fs::read_to_string(&meta_cache)
                .map_err(|e| format!("Could not read cached Internet Archive index: {e}"))?
        } else {
            let candidates = [
                item_id_raw.to_string(),
                item_id_raw.replace('.', "_"),
                item_id_raw.replace('_', "."),
            ];
            let mut found = None;
            for cand in candidates {
                let meta_url = format!("https://archive.org/metadata/{}", percent_encode_component(&cand));
                let Ok(resp) = client.get(&meta_url).send().await else {
                    continue;
                };
                if !resp.status().is_success() {
                    continue;
                }
                let Ok(txt) = resp.text().await else {
                    continue;
                };
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&txt) {
                    if v.get("files")
                        .and_then(|f| f.as_array())
                        .is_some_and(|arr| !arr.is_empty())
                    {
                        matched_item_id = cand;
                        found = Some(txt);
                        break;
                    }
                }
            }
            let Some(txt) = found else {
                return Err(format!(
                    "Could not reach MIT OpenCourseWare lecture archive '{item_id_raw}' on Internet Archive (offline or temporarily unavailable). Use 'Open Source Lesson ↗' to view on ocw.mit.edu."
                ));
            };
            if let Some(parent) = meta_cache.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&meta_cache, &txt);
            txt
        };

        let resolved = anamnesis_core::curriculum::resolve_ia_ocw_lesson_assets(
            &metadata_json,
            &matched_item_id,
            lecture_ord,
            &lesson_title,
        )?;
        if resolved.is_empty() {
            return Err(
                "No downloadable MP4 lecture video was listed in this Internet Archive MIT OCW item. Use 'Open Source Lesson ↗' to view it on ocw.mit.edu.".to_string(),
            );
        }

        for asset in resolved {
            let resp = match client.get(&asset.download_url).send().await {
                Ok(r) if r.status().is_success() => r,
                _ => continue,
            };
            let Ok(raw_bytes) = resp.bytes().await else {
                continue;
            };
            if raw_bytes.is_empty() || raw_bytes.len() > 250 * 1024 * 1024 {
                continue;
            }
            let final_bytes: Vec<u8> = if asset.is_srt_caption {
                let vtt = anamnesis_core::local_import::convert_srt_to_webvtt(&String::from_utf8_lossy(&raw_bytes));
                vtt.into_bytes()
            } else {
                raw_bytes.to_vec()
            };
            if std::fs::write(lesson_dir.join(&asset.target_file), &final_bytes).is_ok() {
                let _ = cache_pack_bytes_and_publish(
                    &ar,
                    &ur,
                    &lesson_slug,
                    &asset.cache_ext,
                    &lesson_title,
                    manifest.classification.as_ref().map(|c| c.code.as_str()),
                    Some(&manifest.license),
                    &final_bytes,
                );
                match asset.asset_type.as_str() {
                    "video" => got_video = true,
                    "captions" => got_vtt = true,
                    "pdf" => got_pdf = true,
                    _ => {}
                }
                downloaded_files.push(asset.target_file);
            }
        }
        delivery_source = "mit_ocw_ia_origin".to_string();
        report_msg = "Downloaded MIT OpenCourseWare lecture from Internet Archive & cached locally for P2P sharing.".to_string();
    } else if let Some(pt_spec) = origin_src.strip_prefix("peertube:") {
        let (host, query) = pt_spec
            .split_once(':')
            .ok_or_else(|| "Invalid PeerTube media source descriptor.".to_string())?;
        let clean_host = host
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/');
        if !clean_host.contains('.') || clean_host.contains('/') {
            return Err("Invalid PeerTube host.".to_string());
        }
        let search_url = format!(
            "https://{clean_host}/api/v1/search/videos?search={}&searchTarget=local&count=8",
            percent_encode_component(query.trim())
        );
        let search_resp = client.get(&search_url).send().await.map_err(|e| {
            format!("Could not reach {clean_host} (offline?): {e}")
        })?;
        if !search_resp.status().is_success() {
            return Err(format!("{clean_host} search returned HTTP {}.", search_resp.status()));
        }
        let search_json = search_resp
            .text()
            .await
            .map_err(|e| format!("Failed reading PeerTube search response: {e}"))?;
        let uuid = anamnesis_core::curriculum::pick_best_peertube_video_uuid(
            &search_json,
            &lesson_title,
        )
        .ok_or_else(|| {
            format!("No matching video was found on {clean_host} for \"{lesson_title}\". Use 'Open Source Lesson ↗' to browse it directly.")
        })?;

        let video_url = format!(
            "https://{clean_host}/api/v1/videos/{}",
            percent_encode_component(&uuid)
        );
        let video_resp = client
            .get(&video_url)
            .send()
            .await
            .map_err(|e| format!("Could not load video metadata from {clean_host}: {e}"))?;
        if !video_resp.status().is_success() {
            return Err(format!("{clean_host} video endpoint returned HTTP {}.", video_resp.status()));
        }
        let video_json = video_resp
            .text()
            .await
            .map_err(|e| format!("Failed reading PeerTube video details: {e}"))?;

        let captions_url = format!("{video_url}/captions");
        let captions_json = match client.get(&captions_url).send().await {
            Ok(r) if r.status().is_success() => r.text().await.ok(),
            _ => None,
        };

        let resolved = anamnesis_core::curriculum::resolve_peertube_lesson_assets(
            &video_json,
            captions_json.as_deref(),
            clean_host,
        )?;
        if resolved.is_empty() {
            return Err(format!(
                "Found the video on {clean_host}, but it had no downloadable MP4 under the safety size limit."
            ));
        }

        for asset in resolved {
            let resp = match client.get(&asset.download_url).send().await {
                Ok(r) if r.status().is_success() => r,
                _ => continue,
            };
            let Ok(raw_bytes) = resp.bytes().await else {
                continue;
            };
            if raw_bytes.is_empty() || raw_bytes.len() > 250 * 1024 * 1024 {
                continue;
            }
            let final_bytes: Vec<u8> = if asset.is_srt_caption {
                anamnesis_core::local_import::convert_srt_to_webvtt(&String::from_utf8_lossy(&raw_bytes))
                    .into_bytes()
            } else {
                raw_bytes.to_vec()
            };
            if std::fs::write(lesson_dir.join(&asset.target_file), &final_bytes).is_ok() {
                let _ = cache_pack_bytes_and_publish(
                    &ar,
                    &ur,
                    &lesson_slug,
                    &asset.cache_ext,
                    &lesson_title,
                    manifest.classification.as_ref().map(|c| c.code.as_str()),
                    Some(&manifest.license),
                    &final_bytes,
                );
                match asset.asset_type.as_str() {
                    "video" => got_video = true,
                    "captions" => got_vtt = true,
                    _ => {}
                }
                downloaded_files.push(asset.target_file);
            }
        }
        delivery_source = "peertube_origin".to_string();
        report_msg = format!("Downloaded from {clean_host} (PeerTube) & cached locally for P2P sharing.");
    } else if let Some(sim_slug) = origin_src.strip_prefix("phet:") {
        let dl_url = anamnesis_core::curriculum::phet_simulation_download_url(sim_slug)
            .ok_or_else(|| format!("Invalid PhET simulation slug '{sim_slug}'."))?;
        let resp = client.get(&dl_url).send().await.map_err(|e| {
            format!("Could not reach PhET Interactive Simulations (offline?): {e}")
        })?;
        if !resp.status().is_success() {
            return Err(format!("PhET returned HTTP {} for '{sim_slug}'.", resp.status()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed reading PhET simulation: {e}"))?;
        if bytes.len() < 1_024 || bytes.len() > 25 * 1024 * 1024 {
            return Err("Downloaded PhET simulation was empty or exceeded the 25 MB safety limit.".to_string());
        }
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
        if !head.contains("<!doctype html") && !head.contains("<html") {
            return Err("PhET did not return a valid standalone HTML5 simulation file.".to_string());
        }
        std::fs::write(lesson_dir.join("simulation.html"), &bytes)
            .map_err(|e| format!("Failed saving simulation.html: {e}"))?;
        let _ = cache_pack_bytes_and_publish(
            &ar,
            &ur,
            &lesson_slug,
            "html",
            &lesson_title,
            manifest.classification.as_ref().map(|c| c.code.as_str()),
            Some(&manifest.license),
            &bytes,
        );
        got_sim = true;
        downloaded_files.push("simulation.html".to_string());
        delivery_source = "phet_origin".to_string();
        report_msg = "Downloaded standalone offline PhET HTML5 lab & cached locally for P2P sharing.".to_string();
    } else if origin_src.starts_with("pdf:") || origin_src.starts_with("dib_kap:") {
        let is_valid_pdf_bytes = |bytes: &[u8]| -> bool {
            bytes.len() >= 1_024
                && bytes.len() <= 120 * 1024 * 1024
                && bytes[..bytes.len().min(64)]
                    .windows(4)
                    .any(|w| w == b"%PDF")
        };
        let pdf_candidates: Vec<String> = if let Some(direct) = origin_src.strip_prefix("pdf:") {
            let trimmed = direct.trim();
            if !trimmed.starts_with("https://") {
                return Err("Only HTTPS open-licensed PDF origins are allowed.".to_string());
            }
            vec![trimmed.to_string()]
        } else {
            let chap_num = origin_src
                .strip_prefix("dib_kap:")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .ok_or_else(|| "Invalid Deutsch im Blick chapter number.".to_string())?;
            // Self-heal old `?page=index` source links in saved course.json so "Open Source Lesson ↗"
            // lands directly on Kapitel `chap_num`.
            let healed_toc_url = format!("https://coerll.utexas.edu/dib/toc.php?k={chap_num}");
            let mut healed = false;
            if let Some(mo) = manifest.modules.iter_mut().find(|m| m.id == module_id) {
                if let Some(les) = mo.lessons.iter_mut().find(|l| l.id == lesson_id) {
                    if les.source_url.contains("?page=index") || les.source_url.trim().is_empty() {
                        les.source_url = healed_toc_url.clone();
                        healed = true;
                    }
                }
            }
            if healed {
                let _ = std::fs::write(
                    &manifest_path,
                    serde_json::to_string_pretty(&manifest).unwrap_or_default(),
                );
            }

            let pages = [
                (healed_toc_url, true),
                ("https://coerll.utexas.edu/dib/siteindex.php".to_string(), false),
                ("https://coerll.utexas.edu/dib/sitemap.php".to_string(), false),
                ("https://coerll.utexas.edu/dib/index.php?p=siteindex".to_string(), false),
            ];
            let mut seen = std::collections::HashSet::new();
            let mut cands = Vec::new();
            for (page_url, is_toc) in pages {
                if let Ok(resp) = client.get(&page_url).send().await {
                    if resp.status().is_success() {
                        if let Ok(html) = resp.text().await {
                            for u in anamnesis_core::curriculum::resolve_dib_chapter_pdf_candidates(
                                &html, chap_num, is_toc,
                            ) {
                                if seen.insert(u.clone()) {
                                    cands.push(u);
                                }
                            }
                        }
                    }
                }
                if !cands.is_empty() && is_toc {
                    break;
                }
            }
            for u in anamnesis_core::curriculum::dib_direct_pdf_fallback_urls(chap_num) {
                if seen.insert(u.clone()) {
                    cands.push(u);
                }
            }
            cands
        };

        let mut downloaded_bytes: Option<Vec<u8>> = None;
        let mut last_err = String::new();
        for pdf_url in pdf_candidates.into_iter().take(8) {
            match client.get(&pdf_url).send().await {
                Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                    Ok(bytes) if is_valid_pdf_bytes(&bytes) => {
                        downloaded_bytes = Some(bytes.to_vec());
                        break;
                    }
                    Ok(_) => {
                        last_err = "Remote host did not return a valid PDF within the 120 MB safety limit.".to_string();
                    }
                    Err(e) => {
                        last_err = format!("Failed reading PDF bytes: {e}");
                    }
                },
                Ok(resp) => {
                    last_err = format!("Open PDF host returned HTTP {}.", resp.status());
                }
                Err(e) => {
                    last_err = format!("Could not download open PDF resource (offline?): {e}");
                }
            }
        }
        let Some(bytes) = downloaded_bytes else {
            return Err(if origin_src.starts_with("dib_kap:") {
                let chap_num = origin_src.strip_prefix("dib_kap:").unwrap_or("?").trim();
                format!("Could not locate the PDF link for Kapitel {chap_num} on COERLL ({last_err}). Use 'Open Source Lesson ↗' to download it directly.")
            } else if last_err.is_empty() {
                "Could not download open PDF resource.".to_string()
            } else {
                last_err
            });
        };
        std::fs::write(lesson_dir.join("document.pdf"), &bytes)
            .map_err(|e| format!("Failed saving document.pdf: {e}"))?;
        let _ = cache_pack_bytes_and_publish(
            &ar,
            &ur,
            &lesson_slug,
            "pdf",
            &lesson_title,
            manifest.classification.as_ref().map(|c| c.code.as_str()),
            Some(&manifest.license),
            &bytes,
        );
        got_pdf = true;
        downloaded_files.push("document.pdf".to_string());
        delivery_source = "open_pdf_origin".to_string();
        report_msg = "Downloaded open-licensed PDF & cached locally for P2P sharing.".to_string();
    } else {
        return Err("Unsupported outline download source.".to_string());
    }

    if downloaded_files.is_empty() {
        return Err(
            "Matched the lesson at the open origin, but its media file could not be downloaded right now. Try again or use 'Open Source Lesson ↗'.".to_string(),
        );
    }

    mark_outline_assets_archived(
        &mut manifest,
        &module_id,
        &lesson_id,
        &origin_src,
        ArchivedMediaFlags {
            video: got_video,
            vtt: got_vtt,
            pdf: got_pdf,
            sim: got_sim,
            quiz_files,
            clear_unfulfilled_video_outline: clear_video_outline,
        },
    );
    let _ = std::fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_default(),
    );

    Ok(OutlineHydrationReport {
        course_id,
        module_id,
        lesson_id,
        downloaded_files,
        delivery_source,
        message: report_msg,
    })
}

#[tauri::command]
fn get_udc_children(parent_code: Option<String>) -> Vec<UdcTreeNode> {
    list_udc_children(parent_code.as_deref())
}

#[tauri::command]
fn get_beginner_decks_for_udc(
    state: State<'_, AppState>,
    udc_code: String,
) -> Result<Vec<CatalogDeckEntry>, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    Ok(recommend_beginner_decks_for_udc(
        &udc_code,
        &ar,
        &ur,
        &default_os_downloads_dir(),
    ))
}

#[tauri::command]
async fn get_concept_cartography_map(
    state: State<'_, AppState>,
    udc_wing: Option<String>,
) -> Result<ConceptCartographySnapshot, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let dl = default_os_downloads_dir();
    let gen = state.library_generation.load(Ordering::SeqCst);
    let caches = Arc::clone(&state.tab_caches);
    let cache_key = udc_wing.as_deref().unwrap_or("").trim().to_string();
    tokio::task::spawn_blocking(move || {
        let fp = archive_freshness_fingerprint(&ar, &ur, Some(&dl), None, gen);
        if let Ok(guard) = caches.read() {
            if let Some((cached_fp, val)) = guard.concept_map.get(&cache_key) {
                if *cached_fp == fp {
                    return val.clone();
                }
            }
        }
        let val = build_concept_cartography_map(&ar, &ur, &dl, udc_wing.as_deref());
        if let Ok(mut guard) = caches.write() {
            TabSnapshotCache::insert_bounded(&mut guard.concept_map, cache_key, fp, val.clone());
        }
        val
    })
    .await
    .map_err(|e| format!("Concept map worker failed: {e}"))
}

#[tauri::command]
fn get_arcade_catalog(state: State<'_, AppState>) -> Result<ArcadeCatalogSnapshot, String> {
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    Ok(build_arcade_catalog(&ur, true))
}

#[tauri::command]
fn get_arcade_cards(
    state: State<'_, AppState>,
    udc_wing: Option<String>,
    branch_id: Option<String>,
    deck_id: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<ArcadeCardItem>, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let mut cards = build_arcade_card_pool(
        &ar,
        &ur,
        udc_wing.as_deref(),
        branch_id.as_deref(),
        deck_id.as_deref(),
        limit.unwrap_or(30),
    );
    for card in &mut cards {
        if let (Some(did), Some(rel)) = (card.media_deck_id.clone(), card.audio_path.clone()) {
            let abs = resolve_deck_media_path(&ur, &did, &rel)
                .or_else(|| resolve_deck_media_path(&ar, &did, &rel));
            card.audio_path = abs.map(|p| p.to_string_lossy().to_string());
        }
    }
    Ok(cards)
}

fn default_os_downloads_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join("Downloads");
    }
    PathBuf::from("Downloads")
}

#[tauri::command]
async fn get_deck_discovery_snapshot(
    state: State<'_, AppState>,
) -> Result<DeckDiscoverySnapshot, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let dl = default_os_downloads_dir();
    let gen = state.library_generation.load(Ordering::SeqCst);
    let caches = Arc::clone(&state.tab_caches);
    tokio::task::spawn_blocking(move || {
        let fp = archive_freshness_fingerprint(&ar, &ur, Some(&dl), None, gen);
        if let Ok(guard) = caches.read() {
            if let Some((cached_fp, ref val)) = guard.deck_discovery {
                if cached_fp == fp {
                    return val.clone();
                }
            }
        }
        let val = recommend_decks_for_library(&ar, &ur, &dl);
        if let Ok(mut guard) = caches.write() {
            guard.deck_discovery = Some((fp, val.clone()));
        }
        val
    })
    .await
    .map_err(|e| format!("Deck discovery worker failed: {e}"))
}

fn percent_encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

fn percent_encode_path_segments(path: &str) -> String {
    path.split('/')
        .map(percent_encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

fn deck_pack_slug(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in raw.trim().to_ascii_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "open-deck".to_string()
    } else {
        trimmed
    }
}

fn find_cached_p2p_deck_file(archive_root: &Path, user_root: &Path, pack_slug: &str) -> Option<PathBuf> {
    const EXTS: &[&str] = &["apkg", "colpkg", "zip", "json", "tsv", "csv"];
    for root in [archive_root, user_root] {
        let dir = root.join("packs").join("decks");
        for ext in EXTS {
            let cand = dir.join(format!("{pack_slug}.{ext}"));
            if cand.is_file() {
                if let Ok(meta) = std::fs::metadata(&cand) {
                    if meta.len() > 0 {
                        return Some(cand);
                    }
                }
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ForgeHost {
    GitHub,
    Codeberg,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ForgeRepo {
    host: ForgeHost,
    owner_repo: String,
}

impl ForgeRepo {
    fn key(&self) -> String {
        match self.host {
            ForgeHost::GitHub => self.owner_repo.clone(),
            ForgeHost::Codeberg => format!("codeberg:{}", self.owner_repo),
        }
    }
}

fn parse_single_forge_repo(raw: &str) -> Option<ForgeRepo> {
    let trimmed = raw.trim().trim_end_matches('/').trim_end_matches(".git");
    let (host, stripped) = if let Some(rest) = trimmed.strip_prefix("codeberg:") {
        (ForgeHost::Codeberg, rest)
    } else if let Some(rest) = trimmed.strip_prefix("https://codeberg.org/") {
        (ForgeHost::Codeberg, rest)
    } else if let Some(rest) = trimmed.strip_prefix("http://codeberg.org/") {
        (ForgeHost::Codeberg, rest)
    } else if let Some(rest) = trimmed.strip_prefix("codeberg.org/") {
        (ForgeHost::Codeberg, rest)
    } else if let Some(rest) = trimmed.strip_prefix("https://github.com/") {
        (ForgeHost::GitHub, rest)
    } else if let Some(rest) = trimmed.strip_prefix("http://github.com/") {
        (ForgeHost::GitHub, rest)
    } else if let Some(rest) = trimmed.strip_prefix("github.com/") {
        (ForgeHost::GitHub, rest)
    } else {
        (ForgeHost::GitHub, trimmed)
    };
    let mut parts = stripped.split('/').filter(|s| !s.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?;
    let valid_seg = |s: &str| {
        !s.is_empty()
            && !s.contains(' ')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if valid_seg(owner) && valid_seg(repo) && !owner.contains('.') {
        Some(ForgeRepo {
            host,
            owner_repo: format!("{owner}/{repo}"),
        })
    } else {
        None
    }
}

fn parse_forge_repo_chain(raw: &str) -> Vec<ForgeRepo> {
    raw.split('|')
        .filter_map(parse_single_forge_repo)
        .collect()
}

fn active_freenet_gateway_url(user_root: &Path) -> Option<String> {
    let net = load_network_config(user_root);
    if !net.freenet_enabled {
        return None;
    }
    let url = net.freenet_node_url.trim().trim_end_matches('/').to_string();
    if url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") {
        Some(url)
    } else {
        None
    }
}

const MAX_DECK_DOWNLOAD_BYTES: usize = 250 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LangGroup {
    De,
    Es,
    Fr,
    It,
    Pt,
    Nl,
    Ru,
    Ar,
    Sv,
    Pl,
    Ja,
    Ko,
    Zh,
    En,
}

fn lang_group_from_hint(raw_hint: &str) -> Option<LangGroup> {
    match raw_hint.trim().to_ascii_lowercase().as_str() {
        "de" | "deu" | "ger" | "german" | "deutsch" => Some(LangGroup::De),
        "es" | "spa" | "spanish" | "espanol" | "español" => Some(LangGroup::Es),
        "fr" | "fra" | "fre" | "french" | "francais" | "français" => Some(LangGroup::Fr),
        "it" | "ita" | "italian" | "italiano" => Some(LangGroup::It),
        "pt" | "por" | "portuguese" | "portugues" | "português" => Some(LangGroup::Pt),
        "nl" | "nld" | "dut" | "dutch" | "nederlands" => Some(LangGroup::Nl),
        "ru" | "rus" | "russian" | "russisch" => Some(LangGroup::Ru),
        "ar" | "ara" | "arabic" | "arabisch" => Some(LangGroup::Ar),
        "sv" | "swe" | "swedish" | "svenska" => Some(LangGroup::Sv),
        "pl" | "pol" | "polish" | "polski" => Some(LangGroup::Pl),
        "ja" | "jpn" | "japanese" | "nihongo" | "jlpt" | "kanji" => Some(LangGroup::Ja),
        "ko" | "kor" | "korean" | "hangul" | "topik" => Some(LangGroup::Ko),
        "zh" | "cmn" | "zho" | "chi" | "chinese" | "mandarin" | "hsk" | "xiehanzi" => {
            Some(LangGroup::Zh)
        }
        "en" | "eng" | "english" => Some(LangGroup::En),
        _ => None,
    }
}

fn lang_aliases_for_group(group: LangGroup) -> &'static [&'static str] {
    match group {
        LangGroup::De => &[
            "deu_eng", "eng_deu", "deu-eng", "eng-deu", "de-en", "en-de", "de_en", "en_de",
            "deu-", "deu_", "deu.", "/deu", "german", "deutsch",
        ],
        LangGroup::Es => &[
            "spa_eng", "eng_spa", "spa-eng", "eng-spa", "es-en", "en-es", "es_en", "en_es",
            "spa-", "spa_", "spa.", "/spa", "spanish", "espanol", "español",
        ],
        LangGroup::Fr => &[
            "fra_eng", "eng_fra", "fra-eng", "eng-fra", "fr-en", "en-fr", "fr_en", "en_fr",
            "fra-", "fra_", "fra.", "/fra", "french", "francais", "français",
        ],
        LangGroup::It => &[
            "ita_eng", "eng_ita", "ita-eng", "eng-ita", "it-en", "en-it", "it_en", "en_it",
            "ita-", "ita_", "ita.", "/ita", "italian", "italiano",
        ],
        LangGroup::Pt => &[
            "por_eng", "eng_por", "por-eng", "eng-por", "pt-en", "en-pt", "pt_en", "en_pt",
            "por-", "por_", "por.", "/por", "portuguese", "portugues", "português",
        ],
        LangGroup::Nl => &[
            "nld_eng", "eng_nld", "nld-eng", "eng-nld", "nl-en", "en-nl", "nl_en", "en_nl",
            "nld-", "nld_", "nld.", "/nld", "dutch", "nederlands",
        ],
        LangGroup::Ru => &[
            "rus_eng", "eng_rus", "rus-eng", "eng-rus", "ru-en", "en-ru", "ru_en", "en_ru",
            "rus-", "rus_", "rus.", "/rus", "russian", "russisch",
        ],
        LangGroup::Ar => &[
            "ara_eng", "eng_ara", "ara-eng", "eng-ara", "ar-en", "en-ar", "ar_en", "en_ar",
            "ara-", "ara_", "ara.", "/ara", "arabic", "arabisch",
        ],
        LangGroup::Sv => &[
            "swe_eng", "eng_swe", "swe-eng", "eng-swe", "sv-en", "en-sv", "sv_en", "en_sv",
            "swe-", "swe_", "swe.", "/swe", "swedish", "svenska",
        ],
        LangGroup::Pl => &[
            "pol_eng", "eng_pol", "pol-eng", "eng-pol", "pl-en", "en-pl", "pl_en", "en_pl",
            "pol-", "pol_", "pol.", "/pol", "polish", "polski",
        ],
        LangGroup::Ja => &[
            "jpn_eng", "eng_jpn", "jpn-eng", "eng-jpn", "ja-en", "en-ja", "ja_en", "en_ja",
            "jpn-", "jpn_", "jpn.", "/jpn", "japanese", "jlpt", "kanji",
        ],
        LangGroup::Ko => &[
            "kor_eng", "eng_kor", "kor-eng", "eng-kor", "ko-en", "en-ko", "ko_en", "en_ko",
            "kor-", "kor_", "kor.", "/kor", "korean", "topik", "hangul",
        ],
        LangGroup::Zh => &[
            "cmn_eng", "eng_cmn", "cmn-eng", "eng-cmn", "zho_eng", "eng_zho", "zho-eng", "eng-zho",
            "zh-en", "en-zh", "zh_en", "en_zh", "cmn-", "zho-", "cmn_", "zho_", "cmn.", "zho.",
            "hsk", "chinese", "mandarin", "xiehanzi",
        ],
        LangGroup::En => &["avl", "english"],
    }
}

fn token_foreign_lang_group(token: &str) -> Option<LangGroup> {
    match token {
        "deu" | "ger" | "german" | "deutsch" | "de" => Some(LangGroup::De),
        "spa" | "spanish" | "espanol" | "spanisch" | "es" => Some(LangGroup::Es),
        "fra" | "fre" | "french" | "francais" | "franzosisch" | "fr" => Some(LangGroup::Fr),
        "ita" | "italian" | "italiano" | "italienisch" | "it" => Some(LangGroup::It),
        "por" | "portuguese" | "portugues" | "pt" => Some(LangGroup::Pt),
        "nld" | "dut" | "dutch" | "nederlands" | "nl" => Some(LangGroup::Nl),
        "rus" | "russian" | "russisch" | "ru" => Some(LangGroup::Ru),
        "ara" | "arabic" | "arabisch" | "ar" => Some(LangGroup::Ar),
        "swe" | "swedish" | "svenska" | "sv" => Some(LangGroup::Sv),
        "pol" | "polish" | "polski" | "polnisch" | "pl" => Some(LangGroup::Pl),
        "jpn" | "japanese" | "nihongo" | "japanisch" | "ja" => Some(LangGroup::Ja),
        "kor" | "korean" | "hangul" | "koreanisch" | "ko" => Some(LangGroup::Ko),
        "cmn" | "zho" | "chi" | "chinese" | "mandarin" | "chinesisch" | "zh" => {
            Some(LangGroup::Zh)
        }
        // Additional non-English languages that must not sneak into a target-to-English deck pair.
        "ben" | "bengali" | "bangla" | "bn"
        | "ces" | "cze" | "czech" | "tschechisch" | "cs"
        | "tur" | "turkish" | "tuerkisch" | "tr"
        | "ukr" | "ukrainian" | "uk"
        | "heb" | "hebrew" | "he"
        | "hin" | "hindi" | "hi"
        | "epo" | "esperanto" | "eo"
        | "afr" | "afrikaans"
        | "fin" | "finnish" | "suomi"
        | "dan" | "danish" | "dansk"
        | "nor" | "nob" | "nno" | "norwegian"
        | "ell" | "gre" | "greek"
        | "hun" | "hungarian" | "magyar"
        | "ron" | "rum" | "romanian"
        | "vie" | "vietnamese"
        | "tha" | "thai"
        | "ind" | "indonesian"
        | "fas" | "per" | "persian" | "farsi"
        | "urd" | "urdu"
        | "bul" | "bulgarian"
        | "hrv" | "croatian"
        | "srp" | "serbian"
        | "slk" | "slovak"
        | "slv" | "slovenian"
        | "cat" | "catalan"
        | "lat" | "latin"
        | "gle" | "irish"
        | "cym" | "welsh" => Some(LangGroup::En), // sentinel meaning "conflicts with any non-EN target"
        _ => None,
    }
}

fn has_conflicting_foreign_lang(target: LangGroup, text_low: &str) -> bool {
    if target == LangGroup::En {
        return false;
    }
    for tok in text_low
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        if matches!(tok, "de" | "es" | "fr" | "it" | "pt" | "nl" | "ru" | "ar" | "sv" | "pl" | "ja" | "ko" | "zh" | "bn" | "cs" | "tr" | "uk" | "he" | "hi" | "eo") {
            // Only treat 2-letter codes as language conflicts when used with hyphen/underscore/slash pair separators.
            let is_paired = text_low.contains(&format!("-{tok}-"))
                || text_low.contains(&format!("_{tok}_"))
                || text_low.contains(&format!("-{tok}."))
                || text_low.contains(&format!("_{tok}."))
                || text_low.contains(&format!("{tok}-en"))
                || text_low.contains(&format!("en-{tok}"))
                || text_low.contains(&format!("{tok}_en"))
                || text_low.contains(&format!("en_{tok}"))
                || text_low.contains(&format!("/{tok}-"))
                || text_low.contains(&format!("/{tok}_"))
                || text_low.starts_with(&format!("{tok}-"))
                || text_low.starts_with(&format!("{tok}_"));
            if !is_paired {
                continue;
            }
        }
        if let Some(found) = token_foreign_lang_group(tok) {
            // `LangGroup::En` is the sentinel for extra non-English languages (ben, ces, tur, etc.)
            if found != target {
                return true;
            }
        }
    }
    false
}

fn is_known_monorepo(owner_repo_low: &str) -> bool {
    owner_repo_low.ends_with("/tatoeba-to-anki")
        || owner_repo_low.ends_with("/universal-foreign-language-flashcards")
        || owner_repo_low.ends_with("/eth-anki")
        || owner_repo_low.ends_with("/ultimate-geography")
        || owner_repo_low.ends_with("/ankidecks")
}

#[cfg(test)]
fn score_deck_candidate_name(name_or_path: &str, hint: Option<&str>, is_release: bool) -> i32 {
    score_deck_candidate_name_in_repo("", name_or_path, hint, is_release)
}

fn score_deck_candidate_name_in_repo(
    owner_repo: &str,
    name_or_path: &str,
    hint: Option<&str>,
    is_release: bool,
) -> i32 {
    let low = name_or_path.to_ascii_lowercase();
    let file_name = low.rsplit('/').next().unwrap_or(&low);
    let repo_low = owner_repo.trim().to_ascii_lowercase();
    if low.starts_with("__macosx/")
        || low.contains("/__macosx/")
        || low.contains("/test")
        || low.contains("package.json")
        || low.contains("package-lock.json")
        || low.contains("tsconfig")
        || low.contains("composer.json")
        || low.contains("schema.json")
        || low.contains(".github/")
        || [
            "readme",
            "license",
            "copying",
            "requirements",
            "cmakelists",
            "changelog",
            "contributing",
            "todo",
            "authors",
            "notice",
            "package",
            "cargo",
        ]
        .iter()
        .any(|bad| file_name.starts_with(bad))
    {
        return -1_000;
    }

    let mut score = if is_release { 40 } else { 10 };
    if low.ends_with(".apkg") {
        score += 35;
    } else if low.ends_with(".colpkg") {
        score += 25;
    } else if low.ends_with(".zip") {
        score += 18;
    } else if low == "deck.json" || low.ends_with("/deck.json") {
        score += 28;
    } else if low.ends_with(".tsv") {
        score += 22;
    } else if low.ends_with(".csv") {
        score += 18;
    } else if low.ends_with(".txt") {
        score += 12;
    } else if low.ends_with(".json") {
        score += 8;
    } else {
        return -1_000;
    }

    if [
        "all", "complete", "full", "core", "vocab", "wordlist", "goethe", "1000", "1500", "top",
    ]
    .iter()
    .any(|kw| file_name.contains(kw))
    {
        score += 22;
    }
    if ["chapter", "kapitel", "lesson_", "unit_"]
        .iter()
        .any(|kw| file_name.contains(kw))
    {
        score -= 15;
    }

    if let Some(raw_hint) = hint.map(str::trim).filter(|s| !s.is_empty()) {
        let h = raw_hint.to_ascii_lowercase();
        let is_generic_hint = matches!(h.as_str(), "deck" | "deck.json");
        let lang_group = lang_group_from_hint(&h);
        let lang_aliases: &[&str] = lang_group.map(lang_aliases_for_group).unwrap_or(&[]);

        if let Some(target_group) = lang_group {
            if has_conflicting_foreign_lang(target_group, &low) {
                return -1_000;
            }
        }

        let mut hint_matched = false;
        let matches_path_tokens = |target_low: &str, target_file: &str| -> bool {
            if !lang_aliases.is_empty() {
                let alias_hit = lang_aliases.iter().any(|al| target_low.contains(al))
                    || (h.len() == 3
                        && (target_file.starts_with(&format!("{h}-"))
                            || target_file.starts_with(&format!("{h}_"))
                            || target_file.starts_with(&format!("{h}."))));
                if alias_hit {
                    return true;
                }
            } else if h.len() == 2 {
                return target_file.contains(&format!("-{h}."))
                    || target_file.contains(&format!("_{h}."))
                    || target_file.contains(&format!("[{h}]"))
                    || target_file.contains(&format!("({h})"))
                    || target_file.contains(&format!("-{h}-"))
                    || target_file.contains(&format!("_{h}_"))
                    || target_file.starts_with(&format!("{h}."));
            }
            false
        };

        if !lang_aliases.is_empty() {
            if matches_path_tokens(&low, file_name) {
                score += 110;
                hint_matched = true;
            }
        } else if h.len() == 2 {
            // Language code hint like "de", "es", "fr", "en"
            if matches_path_tokens(&low, file_name) {
                score += 120;
                hint_matched = true;
            } else if h == "en"
                && !["de", "es", "fr", "it", "pt", "ru", "ja", "zh", "ko", "pl", "nl"]
                    .iter()
                    .any(|code| {
                        file_name.contains(&format!("-{code}."))
                            || file_name.contains(&format!("_{code}."))
                            || file_name.contains(&format!("[{code}]"))
                    })
            {
                score += 60;
                hint_matched = true;
            }
        } else if low.contains(&h) {
            score += 100;
            hint_matched = true;
        } else {
            for word in h.split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 3) {
                if low.contains(word) {
                    score += 30;
                    hint_matched = true;
                }
            }
        }

        // Special-case AnubisNekhet/AnkiDecks root `deck.json` for biology/physics/chemistry.
        if !hint_matched
            && repo_low == "anubisnekhet/ankidecks"
            && (low == "deck.json" || low.ends_with("/deck.json"))
            && matches!(h.as_str(), "biology" | "physics" | "chemistry")
        {
            score += 35;
            hint_matched = true;
        }

        // For dedicated single-purpose repositories, accept inner deck files when `owner_repo` itself matches `hint`.
        if !hint_matched && !repo_low.is_empty() && !is_known_monorepo(&repo_low) {
            let repo_matches = if !lang_aliases.is_empty() {
                lang_aliases.iter().any(|al| repo_low.contains(al))
                    || lang_group.is_some_and(|g| {
                        repo_low
                            .split(|c: char| !c.is_ascii_alphanumeric())
                            .filter(|t| !t.is_empty())
                            .any(|t| token_foreign_lang_group(t) == Some(g))
                    })
            } else if h.len() == 2 {
                repo_low
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .any(|t| t == h)
            } else {
                repo_low.contains(&h)
                    || h.split(|c: char| !c.is_alphanumeric())
                        .filter(|w| w.len() >= 3)
                        .any(|w| repo_low.contains(w))
            };
            if repo_matches {
                score += 55;
                hint_matched = true;
            }
        }

        // Prefer English-paired decks when requesting a non-English target language.
        if hint_matched {
            if let Some(target_group) = lang_group {
                if target_group != LangGroup::En {
                    let paired_with_en = low
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|tok| matches!(tok, "en" | "eng" | "english"));
                    if paired_with_en {
                        score += 140;
                    }
                }
            }
        }

        // Hard rejection: never download an unrelated language/topic file (e.g. Bengali for German).
        if !is_generic_hint && !hint_matched {
            return -1_000;
        }
    }

    score
}

fn infer_deck_ext_from_url_and_bytes(url: &str, bytes: &[u8]) -> &'static str {
    let url_low = url.to_ascii_lowercase();
    let url_path = url_low.split('?').next().unwrap_or(&url_low);
    if bytes.len() >= 4 && bytes[..4] == [0x50, 0x4B, 0x03, 0x04] {
        if url_path.ends_with(".colpkg") {
            "colpkg"
        } else if url_path.ends_with(".zip") || url_path.ends_with(".json") {
            "zip"
        } else {
            "apkg"
        }
    } else if url_path.ends_with(".json")
        || bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{')
    {
        "json"
    } else if url_path.ends_with(".csv") {
        "csv"
    } else {
        "tsv"
    }
}

#[allow(clippy::too_many_arguments)]
fn cache_pack_bytes_and_publish(
    archive_root: &Path,
    user_root: &Path,
    pack_slug: &str,
    ext: &str,
    title: &str,
    udc_code: Option<&str>,
    source_url: Option<&str>,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let packs_dir = archive_root.join("packs").join("decks");
    std::fs::create_dir_all(&packs_dir)
        .map_err(|e| format!("Could not create P2P pack cache folder: {e}"))?;
    let part_path = packs_dir.join(format!("{pack_slug}.{ext}.part"));
    let final_path = packs_dir.join(format!("{pack_slug}.{ext}"));
    std::fs::write(&part_path, bytes).map_err(|e| format!("Could not cache deck pack: {e}"))?;
    std::fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Could not finalize cached deck pack: {e}"))?;

    let content_hash = anamnesis_core::social::sha256_hex(bytes);
    let desc = FreenetPackDescriptor {
        schema_version: anamnesis_core::freenet::FREENET_CONTRACT_SCHEMA_VERSION,
        pack_id: format!("deck:{pack_slug}"),
        pack_kind: "anki_deck".to_string(),
        title: title.to_string(),
        udc_code: udc_code.unwrap_or("").to_string(),
        language: None,
        content_hash,
        size_bytes: bytes.len() as u64,
        iroh_ticket: None,
        https_fallback_url: source_url.map(String::from),
        peertube_url: None,
        vtt_hash: None,
        reticulum_audio_ticket: None,
        origin: "user".to_string(),
        updated_at: now_iso(),
    };
    let _ = publish_pack_descriptor(user_root, &desc);
    Ok(final_path)
}

async fn fetch_deck_bytes_with_limit(
    client: &reqwest::Client,
    url: &str,
) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err("Refusing to download a deck over a non-HTTPS URL.".to_string());
    }
    if url.to_ascii_lowercase().contains("ankiweb.net") {
        return Err("AnkiWeb links cannot be auto-downloaded directly. Save the .apkg in your browser and click Import.".to_string());
    }
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Network request failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading downloaded deck bytes: {e}"))?;
    // Follow GitHub Git-LFS pointer files automatically for large `.apkg` blobs.
    if bytes.starts_with(b"version https://git-lfs.github.com/spec/v1") {
        if let Some((owner_repo, git_ref, rel_path)) = parse_raw_github_url(url) {
            let encoded_ref = percent_encode_path_segments(&git_ref);
            let encoded_rel = percent_encode_path_segments(&rel_path);
            for lfs_url in [
                format!("https://media.githubusercontent.com/media/{owner_repo}/{encoded_ref}/{encoded_rel}"),
                format!("https://github.com/{owner_repo}/raw/{encoded_ref}/{encoded_rel}"),
            ] {
                if let Ok(r2) = client.get(&lfs_url).send().await {
                    if r2.status().is_success() {
                        if let Ok(b2) = r2.bytes().await {
                            if !b2.starts_with(b"version https://git-lfs.github.com/spec/v1")
                                && !b2.is_empty()
                                && b2.len() <= MAX_DECK_DOWNLOAD_BYTES
                            {
                                return Ok(b2.to_vec());
                            }
                        }
                    }
                }
            }
        }
        return Err("Deck file is stored in Git LFS and could not be hydrated automatically.".to_string());
    }
    if bytes.is_empty() || bytes.len() > MAX_DECK_DOWNLOAD_BYTES {
        return Err("Downloaded deck was empty or exceeded the 250 MB safety limit.".to_string());
    }
    Ok(bytes.to_vec())
}

async fn read_response_json(resp: reqwest::Response) -> Result<serde_json::Value, String> {
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading JSON response bytes: {e}"))?;
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .map_err(|e| format!("Invalid JSON response: {e}"))
}

async fn verify_github_repo_policy(
    client: &reqwest::Client,
    owner_repo: &str,
) -> Result<serde_json::Value, String> {
    let url = format!("https://api.github.com/repos/{owner_repo}");
    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| format!("Could not check repository metadata for {owner_repo}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Repository '{owner_repo}' is unavailable on GitHub (HTTP {}).",
            resp.status()
        ));
    }
    let val = read_response_json(resp)
        .await
        .map_err(|e| format!("Invalid GitHub repository response: {e}"))?;
    let full_name = val.get("full_name").and_then(|v| v.as_str()).unwrap_or(owner_repo);
    let desc = val.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let topics: Vec<String> = val
        .get("topics")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|t| t.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    if is_ai_generated_deck_repo(full_name, desc, &topics) {
        return Err(format!(
            "Skipped '{full_name}': Anamnesis only auto-pulls human-authored flashcard decks."
        ));
    }
    let spdx = val
        .get("license")
        .and_then(|l| l.get("spdx_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let key = val
        .get("license")
        .and_then(|l| l.get("key"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if !is_allowed_open_spdx_license(spdx) && !is_allowed_open_spdx_license(key) {
        return Err(format!(
            "Skipped '{full_name}': repository does not declare an open SPDX license (found '{}').",
            if spdx.is_empty() { "none" } else { spdx }
        ));
    }
    Ok(val)
}

const MAX_TREE_MEDIA_FILES: usize = 64;
const MAX_SINGLE_MEDIA_BYTES: usize = 8 * 1024 * 1024;
const MAX_TOTAL_TREE_MEDIA_BYTES: usize = 48 * 1024 * 1024;
const MEDIA_FETCH_CONCURRENCY: usize = 6;

fn parse_raw_github_url(url: &str) -> Option<(String, String, String)> {
    let trimmed = url.trim().split('?').next().unwrap_or(url.trim());
    let rest = trimmed.strip_prefix("https://raw.githubusercontent.com/")?;
    let mut parts = rest.splitn(3, '/');
    let owner = parts.next()?.trim();
    let repo = parts.next()?.trim();
    let after_repo = parts.next()?;
    if owner.is_empty() || repo.is_empty() || after_repo.is_empty() {
        return None;
    }

    let (git_ref, rel_raw) = if let Some(after_heads) = after_repo.strip_prefix("refs/heads/") {
        let mut r = after_heads.splitn(2, '/');
        (r.next()?.to_string(), r.next()?.to_string())
    } else {
        let mut r = after_repo.splitn(2, '/');
        (r.next()?.to_string(), r.next()?.to_string())
    };
    if git_ref.is_empty() || rel_raw.is_empty() {
        return None;
    }
    let decoded_rel = rel_raw
        .split('/')
        .map(anamnesis_core::anki_apkg::percent_decode_filename)
        .collect::<Vec<_>>()
        .join("/");
    Some((format!("{owner}/{repo}"), git_ref, decoded_rel))
}

fn match_crowdanki_tree_media_blobs(
    deck_rel_path: &str,
    media_refs: &[String],
    tree_blob_paths: &[String],
    max_files: usize,
) -> Vec<(String, String)> {
    let dir_prefix = deck_rel_path
        .rsplit_once('/')
        .map(|(dir, _)| format!("{dir}/"))
        .unwrap_or_default();
    let deck_file_name = deck_rel_path
        .rsplit('/')
        .next()
        .unwrap_or(deck_rel_path);

    let exact_set: std::collections::HashSet<&str> =
        tree_blob_paths.iter().map(String::as_str).collect();
    let mut lower_map: std::collections::HashMap<String, &str> =
        std::collections::HashMap::with_capacity(tree_blob_paths.len());
    for p in tree_blob_paths {
        lower_map
            .entry(p.to_ascii_lowercase())
            .or_insert(p.as_str());
    }

    let lookup = |cand: &str| -> Option<String> {
        if exact_set.contains(cand) {
            return Some(cand.to_string());
        }
        lower_map
            .get(&cand.to_ascii_lowercase())
            .map(|s| (*s).to_string())
    };

    let mut matched = Vec::new();
    let mut seen_leaves: std::collections::HashSet<String> = std::collections::HashSet::new();

    for orig_ref in media_refs {
        if matched.len() >= max_files {
            break;
        }
        let raw_leaf = orig_ref
            .trim()
            .trim_start_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(orig_ref.trim());
        let decoded_leaf = anamnesis_core::anki_apkg::percent_decode_filename(raw_leaf);
        if decoded_leaf.is_empty()
            || decoded_leaf == "."
            || decoded_leaf == ".."
            || seen_leaves.contains(&decoded_leaf)
        {
            continue;
        }

        let mut found_blob: Option<String> = None;
        for leaf in [decoded_leaf.as_str(), raw_leaf] {
            if leaf.is_empty() {
                continue;
            }
            let c1 = format!("{dir_prefix}media/{leaf}");
            let c2 = format!("media/{leaf}");
            let c3 = format!("{dir_prefix}{leaf}");
            found_blob = lookup(&c1)
                .or_else(|| lookup(&c2))
                .or_else(|| {
                    if !leaf.eq_ignore_ascii_case(deck_file_name) {
                        lookup(&c3)
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    let s1 = format!("/{dir_prefix}media/{leaf}").to_ascii_lowercase();
                    let s2 = format!("/media/{leaf}").to_ascii_lowercase();
                    tree_blob_paths
                        .iter()
                        .find(|p| {
                            let pl = p.to_ascii_lowercase();
                            (!dir_prefix.is_empty() && pl.ends_with(&s1)) || pl.ends_with(&s2)
                        })
                        .cloned()
                });
            if found_blob.is_some() {
                break;
            }
        }

        if let Some(blob_path) = found_blob {
            seen_leaves.insert(decoded_leaf.clone());
            matched.push((decoded_leaf, blob_path));
        }
    }
    matched
}

async fn hydrate_crowdanki_tree_media_into_zip(
    client: &reqwest::Client,
    owner_repo: &str,
    git_ref: &str,
    deck_rel_path: &str,
    deck_json_bytes: Vec<u8>,
    preloaded_tree_paths: Option<Vec<String>>,
) -> Vec<u8> {
    let Ok(json_str) = std::str::from_utf8(&deck_json_bytes) else {
        return deck_json_bytes;
    };
    let media_refs = anamnesis_core::anki_apkg::collect_crowdanki_media_refs(json_str);
    if media_refs.is_empty() {
        return deck_json_bytes;
    }

    let tree_paths = if let Some(paths) = preloaded_tree_paths {
        paths
    } else {
        let tree_url = format!(
            "https://api.github.com/repos/{owner_repo}/git/trees/{}?recursive=1",
            percent_encode_component(git_ref)
        );
        let Ok(resp) = client.get(&tree_url).send().await else {
            return deck_json_bytes;
        };
        if !resp.status().is_success() {
            return deck_json_bytes;
        }
        let Ok(tree_val) = read_response_json(resp).await else {
            return deck_json_bytes;
        };
        tree_val
            .get("tree")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter(|it| it.get("type").and_then(|v| v.as_str()) == Some("blob"))
                    .filter_map(|it| it.get("path").and_then(|v| v.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    };

    let matched = match_crowdanki_tree_media_blobs(
        deck_rel_path,
        &media_refs,
        &tree_paths,
        MAX_TREE_MEDIA_FILES,
    );
    if matched.is_empty() {
        return deck_json_bytes;
    }

    let mut fetched_media: Vec<(String, Vec<u8>)> = Vec::with_capacity(matched.len());
    let mut total_bytes = 0usize;
    let encoded_ref = percent_encode_path_segments(git_ref);

    for chunk in matched.chunks(MEDIA_FETCH_CONCURRENCY) {
        if total_bytes >= MAX_TOTAL_TREE_MEDIA_BYTES {
            break;
        }
        let mut handles = Vec::with_capacity(chunk.len());
        for (leaf_name, blob_path) in chunk {
            let cli = client.clone();
            let raw_url = format!(
                "https://raw.githubusercontent.com/{owner_repo}/{encoded_ref}/{}",
                percent_encode_path_segments(blob_path)
            );
            let leaf = leaf_name.clone();
            handles.push(tokio::spawn(async move {
                let resp = cli
                    .get(&raw_url)
                    .timeout(std::time::Duration::from_secs(20))
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let bytes = resp.bytes().await.ok()?;
                if bytes.is_empty() || bytes.len() > MAX_SINGLE_MEDIA_BYTES {
                    return None;
                }
                Some((leaf, bytes.to_vec()))
            }));
        }
        for h in handles {
            if let Ok(Some((leaf, bytes))) = h.await {
                if total_bytes.saturating_add(bytes.len()) > MAX_TOTAL_TREE_MEDIA_BYTES {
                    break;
                }
                total_bytes = total_bytes.saturating_add(bytes.len());
                fetched_media.push((leaf, bytes));
            }
        }
    }

    if fetched_media.is_empty() {
        deck_json_bytes
    } else {
        anamnesis_core::anki_apkg::pack_crowdanki_zip(&deck_json_bytes, &fetched_media)
    }
}

type DeckTreeContext = (String, Vec<String>);
type GitHubDeckFetch = (String, Vec<u8>, Option<DeckTreeContext>);

fn is_valid_downloaded_deck_bytes(url_or_path: &str, bytes: &[u8]) -> (bool, bool) {
    let is_zip = bytes.len() >= 4 && bytes[..4] == [0x50, 0x4B, 0x03, 0x04];
    if is_zip {
        return (true, false);
    }
    let low = url_or_path.to_ascii_lowercase();
    if let Ok(s) = std::str::from_utf8(bytes) {
        if anamnesis_core::anki_apkg::is_crowdanki_json_str(s) {
            return (true, true);
        }
        if (low.ends_with(".tsv") || low.ends_with(".csv") || low.ends_with(".txt"))
            && anamnesis_core::decks::parse_anki_delimited_text(s).len() >= 15
        {
            return (true, false);
        }
    }
    (false, false)
}

async fn resolve_forge_repo_deck_download(
    client: &reqwest::Client,
    forge: &ForgeRepo,
    asset_hint: Option<&str>,
) -> Result<GitHubDeckFetch, String> {
    let owner_repo = forge.owner_repo.as_str();
    let target_lang = asset_hint.and_then(lang_group_from_hint);
    let rel_url = match forge.host {
        ForgeHost::GitHub => format!("https://api.github.com/repos/{owner_repo}/releases?per_page=50"),
        ForgeHost::Codeberg => format!("https://codeberg.org/api/v1/repos/{owner_repo}/releases?limit=30"),
    };
    if let Ok(resp) = client.get(&rel_url).send().await {
        if resp.status().is_success() {
            if let Ok(releases) = read_response_json(resp).await {
                let mut candidates: Vec<(i32, String, String)> = Vec::new();
                let mut ranked_releases: Vec<(i32, &serde_json::Value)> = Vec::new();
                if let Some(arr) = releases.as_array() {
                    for rel in arr {
                        let tag = rel.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
                        let rname = rel.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let meta_low = format!("{tag} {rname}").to_ascii_lowercase();
                        if let Some(tg) = target_lang {
                            if has_conflicting_foreign_lang(tg, &meta_low) {
                                continue;
                            }
                        }
                        let mut rel_rank = 0i32;
                        if let Some(raw_hint) = asset_hint.map(str::trim).filter(|s| !s.is_empty()) {
                            let h = raw_hint.to_ascii_lowercase();
                            if let Some(tg) = target_lang {
                                if lang_aliases_for_group(tg).iter().any(|al| meta_low.contains(al))
                                    || meta_low
                                        .split(|c: char| !c.is_ascii_alphanumeric())
                                        .any(|t| token_foreign_lang_group(t) == Some(tg))
                                {
                                    rel_rank += 100;
                                }
                            } else if meta_low.contains(&h) {
                                rel_rank += 80;
                            }
                        }
                        ranked_releases.push((rel_rank, rel));
                    }
                }
                ranked_releases.sort_by_key(|a| std::cmp::Reverse(a.0));

                let score_asset = |asset: &serde_json::Value| -> Option<(i32, String, String)> {
                    let name = asset.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    let dl = asset
                        .get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let size = asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    if size > MAX_DECK_DOWNLOAD_BYTES as u64 || !dl.starts_with("https://") {
                        return None;
                    }
                    let mut score =
                        score_deck_candidate_name_in_repo(owner_repo, name, asset_hint, true);
                    if score <= 0 {
                        return None;
                    }
                    if size > 0 && size <= 60 * 1024 * 1024 {
                        score += 20;
                    }
                    Some((score, name.to_string(), dl.to_string()))
                };

                for (_rank, rel) in &ranked_releases {
                    if let Some(assets) = rel.get("assets").and_then(|v| v.as_array()) {
                        for asset in assets {
                            if let Some(cand) = score_asset(asset) {
                                candidates.push(cand);
                            }
                        }
                    }
                }

                // GitHub embeds only the first 30 assets alphabetically on `/releases`.
                // Paginate `/releases/{id}/assets?per_page=100` (up to 8 pages / 800 assets) on the top
                // matching/monolithic release when needed so later languages (`deu`, `spa`, etc.) are found.
                let has_strong_candidate = candidates.iter().any(|(s, _, _)| *s >= 260);
                if forge.host == ForgeHost::GitHub && !has_strong_candidate {
                    if let Some((_rank, top_rel)) = ranked_releases.iter().find(|(_, r)| {
                        r.get("assets")
                            .and_then(|v| v.as_array())
                            .map(|a| a.len() >= 30)
                            .unwrap_or(false)
                    }) {
                        if let Some(rel_id) = top_rel.get("id").and_then(|v| v.as_u64()) {
                            for page in 1..=8 {
                                let page_url = format!(
                                    "https://api.github.com/repos/{owner_repo}/releases/{rel_id}/assets?per_page=100&page={page}"
                                );
                                let Ok(pr) = client.get(&page_url).send().await else {
                                    break;
                                };
                                if !pr.status().is_success() {
                                    break;
                                }
                                let Ok(parr) = read_response_json(pr).await else {
                                    break;
                                };
                                let Some(items) = parr.as_array() else {
                                    break;
                                };
                                for asset in items {
                                    if let Some(cand) = score_asset(asset) {
                                        candidates.push(cand);
                                    }
                                }
                                if items.len() < 100 || candidates.iter().any(|(s, _, _)| *s >= 260) {
                                    break;
                                }
                            }
                        }
                    }
                }

                candidates.sort_by_key(|a| std::cmp::Reverse(a.0));
                candidates.dedup_by(|a, b| a.2 == b.2);
                for (_score, name, dl_url) in candidates.into_iter().take(4) {
                    if let Ok(bytes) = fetch_deck_bytes_with_limit(client, &dl_url).await {
                        let (ok, _) = is_valid_downloaded_deck_bytes(&name, &bytes);
                        if ok {
                            return Ok((dl_url, bytes, None));
                        }
                    }
                }
            }
        }
    }

    // 2. Fallback to recursive git tree for in-repo `.apkg`, CrowdAnki `deck.json`, or `.tsv`/`.csv`/`.txt`.
    let (tree_val, chosen_branch) = match forge.host {
        ForgeHost::GitHub => {
            let tree_url = format!("https://api.github.com/repos/{owner_repo}/git/trees/HEAD?recursive=1");
            let resp = client
                .get(&tree_url)
                .send()
                .await
                .map_err(|e| format!("Could not browse '{owner_repo}' files on GitHub: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!(
                    "No downloadable release assets found and repository tree returned HTTP {} for '{owner_repo}'.",
                    resp.status()
                ));
            }
            let val = read_response_json(resp)
                .await
                .map_err(|e| format!("Invalid GitHub tree response for '{owner_repo}': {e}"))?;
            (val, "HEAD".to_string())
        }
        ForgeHost::Codeberg => {
            let meta_url = format!("https://codeberg.org/api/v1/repos/{owner_repo}");
            let default_branch = match client.get(&meta_url).send().await {
                Ok(r) if r.status().is_success() => read_response_json(r)
                    .await
                    .ok()
                    .and_then(|v| v.get("default_branch").and_then(|b| b.as_str()).map(String::from))
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "main".to_string()),
                _ => "main".to_string(),
            };
            let mut found_tree = None;
            let mut used_branch = default_branch.clone();
            for br in [default_branch.as_str(), "main", "master"] {
                let tree_url = format!(
                    "https://codeberg.org/api/v1/repos/{owner_repo}/git/trees/{}?recursive=1",
                    percent_encode_component(br)
                );
                if let Ok(r) = client.get(&tree_url).send().await {
                    if r.status().is_success() {
                        if let Ok(val) = read_response_json(r).await {
                            found_tree = Some(val);
                            used_branch = br.to_string();
                            break;
                        }
                    }
                }
            }
            let Some(val) = found_tree else {
                return Err(format!(
                    "No downloadable release assets or git tree found for Codeberg repo '{owner_repo}'."
                ));
            };
            (val, used_branch)
        }
    };

    let mut all_blob_paths: Vec<String> = Vec::new();
    let mut blobs: Vec<(i32, String)> = Vec::new();
    if let Some(items) = tree_val.get("tree").and_then(|v| v.as_array()) {
        for item in items {
            if item.get("type").and_then(|v| v.as_str()) != Some("blob") {
                continue;
            }
            let Some(path) = item.get("path").and_then(|v| v.as_str()) else { continue };
            all_blob_paths.push(path.to_string());
            let score = score_deck_candidate_name_in_repo(owner_repo, path, asset_hint, false);
            if score > 0 {
                blobs.push((score, path.to_string()));
            }
        }
    }
    blobs.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_score, rel_path) in blobs.into_iter().take(6) {
        let encoded_rel = percent_encode_path_segments(&rel_path);
        let raw_url = match forge.host {
            ForgeHost::GitHub => format!("https://raw.githubusercontent.com/{owner_repo}/HEAD/{encoded_rel}"),
            ForgeHost::Codeberg => format!(
                "https://codeberg.org/{owner_repo}/raw/branch/{}/{}",
                percent_encode_path_segments(&chosen_branch),
                encoded_rel
            ),
        };
        let Ok(bytes) = fetch_deck_bytes_with_limit(client, &raw_url).await else {
            continue;
        };
        let (ok, is_crowd) = is_valid_downloaded_deck_bytes(&rel_path, &bytes);
        if ok {
            let tree_ctx = if is_crowd && forge.host == ForgeHost::GitHub {
                Some((rel_path, all_blob_paths))
            } else {
                None
            };
            return Ok((raw_url, bytes, tree_ctx));
        }
    }

    Err(format!(
        "No compatible .apkg, CrowdAnki .zip/deck.json, or .tsv/.csv deck was found in '{}'.",
        forge.key()
    ))
}

async fn verify_forge_repo_policy(
    client: &reqwest::Client,
    forge: &ForgeRepo,
) -> Result<Option<String>, String> {
    if forge.host == ForgeHost::GitHub {
        let meta = verify_github_repo_policy(client, &forge.owner_repo).await?;
        Ok(meta
            .get("license")
            .and_then(|l| l.get("spdx_id"))
            .and_then(|v| v.as_str())
            .map(String::from))
    } else {
        let url = format!("https://codeberg.org/api/v1/repos/{}", forge.owner_repo);
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Could not check Codeberg repo {}: {e}", forge.owner_repo))?;
        if !resp.status().is_success() {
            return Err(format!("Codeberg repository '{}' returned HTTP {}.", forge.owner_repo, resp.status()));
        }
        let val = read_response_json(resp).await?;
        let full_name = val.get("full_name").and_then(|v| v.as_str()).unwrap_or(&forge.owner_repo);
        let desc = val.get("description").and_then(|v| v.as_str()).unwrap_or("");
        if is_ai_generated_deck_repo(full_name, desc, &[]) {
            return Err(format!("Skipped '{full_name}': Anamnesis only auto-pulls human-authored flashcard decks."));
        }
        let lic = val
            .get("license")
            .and_then(|v| v.as_str())
            .map(String::from)
            .filter(|s| !s.trim().is_empty());
        Ok(lic)
    }
}

fn load_deck_by_id_if_valid(
    user_root: &Path,
    deck_id: &str,
) -> Option<anamnesis_core::decks::FlashcardDeck> {
    let p = anamnesis_core::decks::decks_dir(user_root).join(format!("{deck_id}.deck.json"));
    let raw = std::fs::read_to_string(p).ok()?;
    serde_json::from_str::<anamnesis_core::decks::FlashcardDeck>(&raw).ok()
}

#[allow(clippy::too_many_arguments)]
async fn try_finalize_downloaded_deck(
    client: &reqwest::Client,
    archive_root: &Path,
    user_root: &Path,
    safe_slug: &str,
    title: &str,
    udc_code: Option<&str>,
    verified_license: Option<String>,
    matched_forge: Option<&ForgeRepo>,
    fetched: GitHubDeckFetch,
) -> Result<DeckImportResult, String> {
    let (resolved_url, mut bytes, tree_ctx) = fetched;
    // If we pulled a raw CrowdAnki JSON from GitHub, discover & bundle sibling `media/` files
    // into a self-contained CrowdAnki `.zip` for both local playback and future P2P/Freenet peers.
    let is_raw_crowdanki = !(bytes.len() >= 4 && bytes[..4] == [0x50, 0x4B, 0x03, 0x04])
        && std::str::from_utf8(&bytes).is_ok_and(anamnesis_core::anki_apkg::is_crowdanki_json_str);
    if is_raw_crowdanki {
        let media_source = if let Some((rel_path, blob_paths)) = tree_ctx {
            matched_forge
                .filter(|f| f.host == ForgeHost::GitHub)
                .map(|f| (f.owner_repo.clone(), "HEAD".to_string(), rel_path, Some(blob_paths)))
        } else {
            parse_raw_github_url(&resolved_url)
                .map(|(repo, git_ref, rel_path)| (repo, git_ref, rel_path, None))
        };
        if let Some((owner_repo, git_ref, rel_path, preloaded)) = media_source {
            bytes = hydrate_crowdanki_tree_media_into_zip(
                client,
                &owner_repo,
                &git_ref,
                &rel_path,
                bytes,
                preloaded,
            )
            .await;
        }
    }

    let ext = infer_deck_ext_from_url_and_bytes(&resolved_url, &bytes);
    let cached_path = cache_pack_bytes_and_publish(
        archive_root,
        user_root,
        safe_slug,
        ext,
        title,
        udc_code,
        Some(&resolved_url),
        &bytes,
    )?;

    let udc_c = udc_code.map(String::from);
    let lic_c = verified_license;
    let title_c = title.to_string();
    let ur = user_root.to_path_buf();
    let cached_for_cleanup = cached_path.clone();
    tokio::task::spawn_blocking(move || {
        let mut res = match import_deck_any_file_with_udc(
            &ur,
            &cached_path,
            Some(&title_c),
            udc_c.as_deref(),
        ) {
            Ok(r) => r,
            Err(e) => {
                let _ = std::fs::remove_file(&cached_for_cleanup);
                return Err(e);
            }
        };
        stamp_deck_udc_and_license(&ur, &res.deck_id, udc_c.as_deref(), lic_c.as_deref());
        if let Some(loaded) = load_deck_by_id_if_valid(&ur, &res.deck_id) {
            if !anamnesis_core::expedition::deck_matches_expected_script(&loaded) {
                let _ = std::fs::remove_file(
                    anamnesis_core::decks::decks_dir(&ur).join(format!("{}.deck.json", res.deck_id)),
                );
                let _ = std::fs::remove_file(&cached_for_cleanup);
                return Err(format!(
                    "Downloaded file for '{title_c}' did not match the expected language script and was discarded safely."
                ));
            }
        }
        res.delivery_source = Some("open_commons_https".to_string());
        Ok::<DeckImportResult, String>(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[allow(clippy::too_many_arguments)]
async fn resolve_and_install_open_deck(
    archive_root: PathBuf,
    user_root: PathBuf,
    pack_slug: String,
    title: String,
    udc_code: Option<String>,
    license: Option<String>,
    direct_url: Option<String>,
    github_repo: Option<String>,
    asset_hint: Option<String>,
    freenet_gateway_url: Option<String>,
    license_preverified: bool,
) -> Result<DeckImportResult, String> {
    let safe_slug = deck_pack_slug(&pack_slug);
    let pack_id = format!("deck:{safe_slug}");
    let contract_key = derive_contract_key(FreenetContractKind::Pack, &pack_id);

    // Tier 1: Instant local P2P pack cache (0 ms, offline-ready), validated for script match.
    let _existing_desc = load_pack_descriptor(&user_root, &pack_id);
    if let Some(cached_path) = find_cached_p2p_deck_file(&archive_root, &user_root, &safe_slug) {
        let udc_c = udc_code.clone();
        let lic_c = license.clone();
        let title_c = title.clone();
        let ur = user_root.clone();
        let cp_for_err = cached_path.clone();
        let imported = tokio::task::spawn_blocking(move || {
            let mut res = import_deck_any_file_with_udc(
                &ur,
                &cached_path,
                Some(&title_c),
                udc_c.as_deref(),
            )?;
            stamp_deck_udc_and_license(&ur, &res.deck_id, udc_c.as_deref(), lic_c.as_deref());
            if let Some(loaded) = load_deck_by_id_if_valid(&ur, &res.deck_id) {
                if !anamnesis_core::expedition::deck_matches_expected_script(&loaded) {
                    let _ = std::fs::remove_file(
                        anamnesis_core::decks::decks_dir(&ur).join(format!("{}.deck.json", res.deck_id)),
                    );
                    let _ = std::fs::remove_file(&cp_for_err);
                    return Err("Cached deck failed script verification".to_string());
                }
            }
            res.delivery_source = Some("p2p_local_cache".to_string());
            Ok::<DeckImportResult, String>(res)
        })
        .await
        .map_err(|e| e.to_string())?;
        if let Ok(ok_res) = imported {
            return Ok(ok_res);
        }
    }

    ensure_rustls_crypto_provider();

    // Tier 2: Active Freenet P2P loopback sidecar lookup (fast 1.8s timeout).
    if let Some(gw) = freenet_gateway_url {
        if let Ok(fn_client) = reqwest::Client::builder()
            .timeout(std::time::Duration::from_millis(1800))
            .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
            .build()
        {
            let fn_url = format!("{gw}/v1/contract/{}", percent_encode_component(&contract_key));
            if let Ok(resp) = fn_client.get(&fn_url).send().await {
                if resp.status().is_success() {
                    if let Ok(bytes) = resp.bytes().await {
                        let is_zip = bytes.len() >= 4 && bytes[..4] == [0x50, 0x4B, 0x03, 0x04];
                        let is_crowd = !is_zip
                            && std::str::from_utf8(&bytes)
                                .is_ok_and(anamnesis_core::anki_apkg::is_crowdanki_json_str);
                        if is_zip || is_crowd {
                            let ext = if is_zip { "apkg" } else { "json" };
                            if let Ok(cached_path) = cache_pack_bytes_and_publish(
                                &archive_root,
                                &user_root,
                                &safe_slug,
                                ext,
                                &title,
                                udc_code.as_deref(),
                                None,
                                &bytes,
                            ) {
                                let udc_c = udc_code.clone();
                                let lic_c = license.clone();
                                let title_c = title.clone();
                                let ur = user_root.clone();
                                let imported = tokio::task::spawn_blocking(move || {
                                    let mut res = import_deck_any_file_with_udc(
                                        &ur,
                                        &cached_path,
                                        Some(&title_c),
                                        udc_c.as_deref(),
                                    )?;
                                    stamp_deck_udc_and_license(
                                        &ur,
                                        &res.deck_id,
                                        udc_c.as_deref(),
                                        lic_c.as_deref(),
                                    );
                                    res.delivery_source = Some("freenet_p2p".to_string());
                                    Ok::<DeckImportResult, String>(res)
                                })
                                .await
                                .map_err(|e| e.to_string())??;
                                return Ok(imported);
                            }
                        }
                    }
                }
            }
        }
    }

    // Tier 3: Open-licensed HTTPS Commons Fallback (Direct URL -> GitHub/Codeberg Release -> Repo Tree).
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(180))
        .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not initialize Open Commons downloader: {e}"))?;

    let mut last_err = String::new();

    if let Some(durl) = direct_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        match fetch_deck_bytes_with_limit(&client, durl).await {
            Ok(bytes) => match try_finalize_downloaded_deck(
                &client,
                &archive_root,
                &user_root,
                &safe_slug,
                &title,
                udc_code.as_deref(),
                license.clone(),
                None,
                (durl.to_string(), bytes, None),
            )
            .await
            {
                Ok(ok_res) => return Ok(ok_res),
                Err(err) => last_err = err,
            },
            Err(err) => last_err = err,
        }
    }

    if let Some(raw_chain) = github_repo.as_deref() {
        for forge in parse_forge_repo_chain(raw_chain) {
            let mut verified_license = license.clone();
            if !license_preverified {
                match verify_forge_repo_policy(&client, &forge).await {
                    Ok(lic_opt) => {
                        if verified_license.is_none() {
                            verified_license = lic_opt;
                        }
                    }
                    Err(err) => {
                        last_err = err;
                        continue;
                    }
                }
            }
            match resolve_forge_repo_deck_download(&client, &forge, asset_hint.as_deref()).await {
                Ok(hit) => match try_finalize_downloaded_deck(
                    &client,
                    &archive_root,
                    &user_root,
                    &safe_slug,
                    &title,
                    udc_code.as_deref(),
                    verified_license,
                    Some(&forge),
                    hit,
                )
                .await
                {
                    Ok(ok_res) => return Ok(ok_res),
                    Err(err) => last_err = err,
                },
                Err(err) => last_err = err,
            }
        }
    }

    // Tier 4: Live Open-Commons search fallback across Codeberg & GitHub if mirrors were absent/unavailable.
    let search_terms = build_open_commons_search_terms(
        &title,
        udc_code.as_deref(),
        None,
    );
    let mut fallback_candidates: Vec<ForgeRepo> = Vec::new();
    let cb_url = format!(
        "https://codeberg.org/api/v1/repos/search?q={}&limit=6",
        percent_encode_component(&format!("anki {search_terms}"))
    );
    if let Ok(resp) = client.get(&cb_url).send().await {
        if resp.status().is_success() {
            if let Ok(body) = read_response_json(resp).await {
                if let Some(arr) = body.get("data").and_then(|v| v.as_array()) {
                    for item in arr {
                        let full = item.get("full_name").and_then(|v| v.as_str()).unwrap_or("");
                        let desc = item.get("description").and_then(|v| v.as_str()).unwrap_or("");
                        if !full.is_empty()
                            && !is_ai_generated_deck_repo(full, desc, &[])
                            && !is_low_signal_promotional_repo(full, desc, &[])
                        {
                            fallback_candidates.push(ForgeRepo {
                                host: ForgeHost::Codeberg,
                                owner_repo: full.to_string(),
                            });
                        }
                    }
                }
            }
        }
    }
    let gh_q = format!("(anki OR crowdanki) {search_terms} archived:false");
    let gh_url = format!(
        "https://api.github.com/search/repositories?q={}&sort=stars&order=desc&per_page=6",
        percent_encode_component(&gh_q)
    );
    if let Ok(resp) = client.get(&gh_url).send().await {
        if resp.status().is_success() {
            if let Ok(body) = read_response_json(resp).await {
                if let Some(arr) = body.get("items").and_then(|v| v.as_array()) {
                    for item in arr {
                        let full = item.get("full_name").and_then(|v| v.as_str()).unwrap_or("");
                        let desc = item.get("description").and_then(|v| v.as_str()).unwrap_or("");
                        let spdx = item.get("license").and_then(|l| l.get("spdx_id")).and_then(|v| v.as_str()).unwrap_or("");
                        let lic_key = item.get("license").and_then(|l| l.get("key")).and_then(|v| v.as_str()).unwrap_or("");
                        if !full.is_empty()
                            && !is_ai_generated_deck_repo(full, desc, &[])
                            && !is_low_signal_promotional_repo(full, desc, &[])
                            && (is_allowed_open_spdx_license(spdx) || is_allowed_open_spdx_license(lic_key))
                        {
                            fallback_candidates.push(ForgeRepo {
                                host: ForgeHost::GitHub,
                                owner_repo: full.to_string(),
                            });
                        }
                    }
                }
            }
        }
    }
    let is_language_udc = udc_code
        .as_deref()
        .unwrap_or("")
        .trim()
        .starts_with("811.");
    for forge in fallback_candidates.into_iter().take(3) {
        let mut hit_opt = resolve_forge_repo_deck_download(&client, &forge, asset_hint.as_deref())
            .await
            .ok();
        if hit_opt.is_none() && !is_language_udc {
            hit_opt = resolve_forge_repo_deck_download(&client, &forge, None)
                .await
                .ok();
        }
        if let Some(hit) = hit_opt {
            match try_finalize_downloaded_deck(
                &client,
                &archive_root,
                &user_root,
                &safe_slug,
                &title,
                udc_code.as_deref(),
                license.clone(),
                Some(&forge),
                hit,
            )
            .await
            {
                Ok(ok_res) => return Ok(ok_res),
                Err(err) => last_err = err,
            }
        }
    }

    let reason = if last_err.is_empty() {
        "No P2P peer or open-source mirror was available."
    } else {
        last_err.as_str()
    };
    Err(format!(
        "Could not pull '{title}' from P2P or the Open Anki Commons ({reason}). You can also import any saved .apkg, CrowdAnki .zip/deck.json, or .csv file manually."
    ))
}

#[tauri::command]
async fn install_open_catalog_deck(
    state: State<'_, AppState>,
    deck_id: String,
    udc_code: Option<String>,
) -> Result<DeckImportResult, String> {
    let entry = open_deck_catalog()
        .into_iter()
        .find(|d| d.id == deck_id.trim())
        .ok_or_else(|| format!("Open deck '{deck_id}' was not found in the catalog."))?;
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let gw = active_freenet_gateway_url(&ur);
    let target_udc = udc_code
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| Some(entry.udc_code.clone()));

    let res = resolve_and_install_open_deck(
        ar,
        ur.clone(),
        entry.id,
        entry.title,
        target_udc,
        Some(entry.license),
        (!entry.download_url.is_empty()).then_some(entry.download_url),
        entry.github_repo,
        entry.asset_hint,
        gw,
        entry.direct_download,
    )
    .await?;
    record_craft_event(&ur, "authored", "deck-author", format!("Added deck {}", res.deck_title));
    trigger_content_assessment_from_state(&state);
    Ok(res)
}

#[tauri::command]
async fn search_open_anki_commons(
    state: State<'_, AppState>,
    query: Option<String>,
    udc_code: Option<String>,
    udc_label: Option<String>,
) -> Result<Vec<OpenCommonsDeckHit>, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let raw_query = query.unwrap_or_default();
    let target_udc = udc_code.as_deref().unwrap_or("").trim().to_string();

    let installed_ids: std::collections::HashSet<String> = list_decks(&ur)
        .unwrap_or_default()
        .into_iter()
        .chain(list_decks(&ar).unwrap_or_default())
        .map(|d| d.id)
        .collect();

    ensure_rustls_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent(format!("Anamnesis/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not initialize Open Anki Commons search: {e}"))?;

    let mut raw_items: Vec<serde_json::Value> = Vec::new();
    if let Some(direct_forge) = parse_single_forge_repo(&raw_query) {
        let url = match direct_forge.host {
            ForgeHost::GitHub => format!("https://api.github.com/repos/{}", direct_forge.owner_repo),
            ForgeHost::Codeberg => format!("https://codeberg.org/api/v1/repos/{}", direct_forge.owner_repo),
        };
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Could not reach {} to inspect '{}': {e}", if direct_forge.host == ForgeHost::Codeberg { "Codeberg" } else { "GitHub" }, direct_forge.owner_repo))?;
        if resp.status().is_success() {
            if let Ok(mut item) = read_response_json(resp).await {
                if direct_forge.host == ForgeHost::Codeberg {
                    if let Some(obj) = item.as_object_mut() {
                        obj.insert("_forge".to_string(), serde_json::json!("codeberg"));
                    }
                }
                raw_items.push(item);
            }
        }
    } else {
        let terms = build_open_commons_search_terms(
            &raw_query,
            udc_code.as_deref(),
            udc_label.as_deref(),
        );
        let q = format!("(anki OR crowdanki) {terms} archived:false");
        let url = format!(
            "https://api.github.com/search/repositories?q={}&sort=stars&order=desc&per_page=20",
            percent_encode_component(&q)
        );
        let resp = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Open Anki Commons search is offline right now: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!(
                "GitHub Open Commons search returned HTTP {}. You can try again shortly or import a local deck.",
                resp.status()
            ));
        }
        let body = read_response_json(resp)
            .await
            .map_err(|e| format!("Invalid search response from Open Anki Commons: {e}"))?;
        if let Some(arr) = body.get("items").and_then(|v| v.as_array()) {
            raw_items.extend(arr.iter().cloned());
        }
        // Best-effort Codeberg keyword search alongside GitHub.
        let cb_url = format!(
            "https://codeberg.org/api/v1/repos/search?q={}&limit=8",
            percent_encode_component(&format!("anki {terms}"))
        );
        if let Ok(cb_resp) = client.get(&cb_url).send().await {
            if cb_resp.status().is_success() {
                if let Ok(cb_body) = read_response_json(cb_resp).await {
                    if let Some(arr) = cb_body.get("data").and_then(|v| v.as_array()) {
                        for it in arr {
                            let mut cloned = it.clone();
                            if let Some(obj) = cloned.as_object_mut() {
                                obj.insert("_forge".to_string(), serde_json::json!("codeberg"));
                            }
                            raw_items.push(cloned);
                        }
                    }
                }
            }
        }
    }

    let mut hits: Vec<OpenCommonsDeckHit> = Vec::new();
    for item in raw_items {
        let is_codeberg = item
            .get("_forge")
            .and_then(|v| v.as_str())
            .is_some_and(|s| s == "codeberg");
        let full_name_raw = item
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim();
        if full_name_raw.is_empty() {
            continue;
        }
        let repo_full_name = if is_codeberg {
            format!("codeberg:{full_name_raw}")
        } else {
            full_name_raw.to_string()
        };
        let full_name = full_name_raw;
        let description = item
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let topics: Vec<String> = item
            .get("topics")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| t.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        // Enforce human-first AI & educational-focus boundaries.
        if is_ai_generated_deck_repo(full_name, &description, &topics)
            || is_low_signal_promotional_repo(full_name, &description, &topics)
        {
            continue;
        }

        // Enforce explicit open SPDX license (supports both GitHub object and Codeberg string fields).
        let (spdx, lic_key) = match item.get("license") {
            Some(serde_json::Value::String(s)) => (s.as_str(), s.as_str()),
            Some(obj) => (
                obj.get("spdx_id").and_then(|v| v.as_str()).unwrap_or(""),
                obj.get("key").and_then(|v| v.as_str()).unwrap_or(""),
            ),
            None => ("", ""),
        };
        let license_label = if is_allowed_open_spdx_license(spdx) {
            spdx.to_string()
        } else if is_allowed_open_spdx_license(lic_key) {
            lic_key.to_ascii_uppercase()
        } else if is_codeberg && spdx.is_empty() {
            "Open Source (Codeberg)".to_string()
        } else {
            continue;
        };

        // Respect religious neutrality when not explicitly browsing Wing 2 or searching religious terms.
        if raw_query.trim().is_empty() && !target_udc.starts_with('2') {
            let low = format!("{full_name} {description}").to_ascii_lowercase();
            if ["bible", "quran", "torah", "scripture", "theology", "catechism"]
                .iter()
                .any(|w| low.contains(w))
            {
                continue;
            }
        }

        // Content-aware subject/language gate when browsing a specific UDC branch without an explicit override query.
        let repo_name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(full_name)
            .replace(['-', '_'], " ");
        let prof = anamnesis_core::decks::analyze_deck_content_profile(
            &repo_name,
            &description,
            &topics,
            &[],
        );
        if !target_udc.is_empty() && raw_query.trim().is_empty() {
            if !prof.primary_udc.is_empty()
                && prof.primary_udc != "001"
                && !prof.primary_udc.starts_with(&target_udc)
                && !target_udc.starts_with(&prof.primary_udc)
            {
                continue;
            }
            if target_udc.starts_with("811.") && !prof.is_language_acquisition_deck {
                continue;
            }
        }
        let slug = deck_pack_slug(full_name);
        let cached_in_p2p = find_cached_p2p_deck_file(&ar, &ur, &slug).is_some();
        let installed = installed_ids.contains(&deck_pack_slug(&repo_name))
            || installed_ids.contains(&slug);
        let stars = item.get("stargazers_count").and_then(|v| v.as_u64()).unwrap_or(0);
        let updated_at = item
            .get("pushed_at")
            .or_else(|| item.get("updated_at"))
            .and_then(|v| v.as_str())
            .map(|s| s.chars().take(10).collect::<String>())
            .unwrap_or_default();
        let html_url = item
            .get("html_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        hits.push(OpenCommonsDeckHit {
            id: slug.clone(),
            repo_full_name,
            title: repo_name,
            description,
            license: license_label,
            stars,
            updated_at,
            udc_code: if prof.primary_udc != "001" {
                prof.primary_udc
            } else {
                target_udc.clone()
            },
            html_url,
            freenet_contract_key: derive_contract_key(
                FreenetContractKind::Pack,
                &format!("deck:{slug}"),
            ),
            installed,
            cached_in_p2p,
        });
    }

    // Re-rank hits by subject match & P2P cache availability first, then community stars.
    hits.sort_by(|a, b| {
        let a_exact = !target_udc.is_empty() && a.udc_code.starts_with(&target_udc);
        let b_exact = !target_udc.is_empty() && b.udc_code.starts_with(&target_udc);
        b_exact
            .cmp(&a_exact)
            .then_with(|| b.cached_in_p2p.cmp(&a.cached_in_p2p))
            .then_with(|| b.stars.cmp(&a.stars))
    });
    hits.truncate(12);

    Ok(hits)
}

#[tauri::command]
async fn install_open_commons_deck(
    state: State<'_, AppState>,
    repo_full_name: Option<String>,
    download_url: Option<String>,
    asset_hint: Option<String>,
    title: String,
    udc_code: Option<String>,
    license: Option<String>,
) -> Result<DeckImportResult, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let gw = active_freenet_gateway_url(&ur);
    let slug_basis = repo_full_name
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(title.as_str());
    let slug = deck_pack_slug(slug_basis);
    let preverified = license
        .as_deref()
        .is_some_and(is_allowed_open_spdx_license);

    let res = resolve_and_install_open_deck(
        ar,
        ur.clone(),
        slug,
        title,
        udc_code,
        license,
        download_url,
        repo_full_name,
        asset_hint,
        gw,
        preverified,
    )
    .await?;
    record_craft_event(&ur, "authored", "deck-author", format!("Added deck {}", res.deck_title));
    trigger_content_assessment_from_state(&state);
    Ok(res)
}

#[tauri::command]
async fn get_cartography_atlas_branches(
    state: State<'_, AppState>,
    udc_wing: Option<String>,
) -> Result<CartographyAtlasSnapshot, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let dl = default_os_downloads_dir();
    let gen = state.library_generation.load(Ordering::SeqCst);
    let caches = Arc::clone(&state.tab_caches);
    let cache_key = udc_wing.as_deref().unwrap_or("").trim().to_string();
    tokio::task::spawn_blocking(move || {
        let fp = archive_freshness_fingerprint(&ar, &ur, Some(&dl), None, gen);
        if let Ok(guard) = caches.read() {
            if let Some((cached_fp, val)) = guard.cartography_branches.get(&cache_key) {
                if *cached_fp == fp {
                    return val.clone();
                }
            }
        }
        let val = build_cartography_branches(&ar, &ur, &dl, udc_wing.as_deref());
        if let Ok(mut guard) = caches.write() {
            TabSnapshotCache::insert_bounded(&mut guard.cartography_branches, cache_key, fp, val.clone());
        }
        val
    })
    .await
    .map_err(|e| format!("Atlas branches worker failed: {e}"))
}

fn resolve_session_media_paths(session: &mut ExpeditionSession, ur: &Path, ar: &Path) {
    for step in &mut session.steps {
        if let Some(did) = step.media_deck_id.clone() {
            if let Some(rel) = step.audio_path.clone() {
                let abs = resolve_deck_media_path(ur, &did, &rel)
                    .or_else(|| resolve_deck_media_path(ar, &did, &rel));
                step.audio_path = abs.map(|p| p.to_string_lossy().to_string());
            }
            if let Some(rel) = step.image_path.clone() {
                let abs = resolve_deck_media_path(ur, &did, &rel)
                    .or_else(|| resolve_deck_media_path(ar, &did, &rel));
                step.image_path = abs.map(|p| p.to_string_lossy().to_string());
            }
            if let Some(rel) = step.question_mask_path.clone() {
                let abs = resolve_deck_media_path(ur, &did, &rel)
                    .or_else(|| resolve_deck_media_path(ar, &did, &rel));
                step.question_mask_path = abs.map(|p| p.to_string_lossy().to_string());
            }
            if let Some(rel) = step.answer_mask_path.clone() {
                let abs = resolve_deck_media_path(ur, &did, &rel)
                    .or_else(|| resolve_deck_media_path(ar, &did, &rel));
                step.answer_mask_path = abs.map(|p| p.to_string_lossy().to_string());
            }
        }
    }
}

#[tauri::command]
async fn get_lesson_inline_activities(
    state: State<'_, AppState>,
    course_id: String,
    module_id: String,
    lesson_id: String,
    max_steps: Option<usize>,
) -> Result<ExpeditionSession, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let speech_allowed = state
        .config
        .read()
        .ok()
        .map(|c| !c.speech_auto_download_disabled)
        .unwrap_or(true);
    tokio::task::spawn_blocking(move || {
        let speech_enabled = speech_allowed && onnx_runtime::has_local_stt_installed(&ar);
        let mut session = anamnesis_core::expedition::build_lesson_inline_activities(
            &ar,
            &ur,
            &course_id,
            &module_id,
            &lesson_id,
            speech_enabled,
            max_steps.unwrap_or(6),
        );
        resolve_session_media_paths(&mut session, &ur, &ar);
        session
    })
    .await
    .map_err(|e| format!("Lesson activities worker failed: {e}"))
}

#[tauri::command]
async fn build_practice_expedition(
    state: State<'_, AppState>,
    udc_wing: Option<String>,
    course_id: Option<String>,
    branch_id: Option<String>,
    deck_id: Option<String>,
    max_steps: Option<usize>,
) -> Result<ExpeditionSession, String> {
    let ar = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let ur = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let last_opened = state.config.read().ok().and_then(|c| c.last_opened.clone());
    tokio::task::spawn_blocking(move || {
        let speech_enabled = onnx_runtime::has_local_stt_installed(&ar);
        let mut session = build_expedition_session(
            &ar,
            &ur,
            last_opened.as_ref(),
            &ExpeditionRequest {
                udc_wing,
                course_id,
                branch_id,
                deck_id,
                max_steps: max_steps.unwrap_or(10),
                speech_enabled,
            },
        );

        resolve_session_media_paths(&mut session, &ur, &ar);
        session
    })
    .await
    .map_err(|e| format!("Expedition worker failed: {e}"))
}

#[tauri::command]
fn grade_expedition_typed_answer(
    submitted: String,
    expected: String,
    language_iso: Option<String>,
) -> TypedAnswerGrade {
    grade_typed_expedition_answer(&submitted, &expected, language_iso.as_deref().unwrap_or("en"))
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
    let sit_catalog = SituationCatalog::load(archive_root);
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
                        if q.question_type == "context"
                            || q.correct.is_empty()
                            || anamnesis_core::analysis::is_course_chatter_sentence(&q.question)
                        {
                            continue;
                        }
                        let lesson_key = format!("{}/{}", module.id, lesson.id);
                        let card_key = format!("{}/{}/{}", course.id, lesson_key, q.id);
                        let mem = memory.get(&card_key);
                        let answer_str = q.correct.join(" / ");
                        let places = infer_place_affinities(
                            &format!("{} {} {}", q.question, answer_str, lesson.title),
                            &course_udc,
                            &sit_catalog,
                            4,
                        );
                        cards.push(PracticeCard {
                            card_key,
                            course_id: course.id.clone(),
                            course_title: course.title.clone(),
                            udc_code: course_udc.clone(),
                            lesson_id: lesson_key,
                            source_type: "quiz".to_string(),
                            question: q.question,
                            answer: answer_str,
                            feedback: q.feedback,
                            is_due: mem.map(|m| m.is_due).unwrap_or(true),
                            reps: mem.map(|m| m.reps).unwrap_or(0),
                            stability_days: mem.map(|m| m.stability_days).unwrap_or(0.0),
                            places,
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
                    let deck_udc = deck.udc_code.clone().unwrap_or_else(|| "001".to_string());
                    let places = infer_place_affinities(
                        &format!("{} {} {}", c.front, c.back, deck.title),
                        &deck_udc,
                        &sit_catalog,
                        4,
                    );
                    cards.push(PracticeCard {
                        card_key,
                        course_id: format!("deck:{}", deck.id),
                        course_title: deck.title.clone(),
                        udc_code: deck_udc,
                        lesson_id: c.subdeck.clone().unwrap_or_else(|| "deck".to_string()),
                        source_type: "deck".to_string(),
                        question: c.front,
                        answer: c.back,
                        feedback: c.notes,
                        is_due: mem.map(|m| m.is_due).unwrap_or(true),
                        reps: mem.map(|m| m.reps).unwrap_or(0),
                        stability_days: mem.map(|m| m.stability_days).unwrap_or(0.0),
                        places,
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
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let (native_lang, auto_disabled) = state
        .config
        .read()
        .map(|c| (c.native_language.clone(), c.speech_auto_download_disabled))
        .unwrap_or_else(|_| (detect_os_native_language(), false));
    let root_for_job = root.clone();
    let analysis = tokio::task::spawn_blocking(move || {
        let mut analysis = anamnesis_core::analysis::refresh_library_analysis(&root_for_job)?;
        if let Ok(Some(_rep)) = crate::onnx_embed::try_run_tier2_pass(&root_for_job) {
            if let Some(upgraded) =
                anamnesis_core::analysis::load_library_analysis(&root_for_job)
            {
                analysis = upgraded;
            }
        }
        Ok::<LibraryAnalysis, String>(analysis)
    })
    .await
    .map_err(|e| format!("Analysis worker failed: {}", e))??;
    bump_library_generation_state(&state);
    spawn_background_speech_pack_if_needed(root.clone(), native_lang, auto_disabled);
    spawn_background_coach_warm(
        root,
        user_root,
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
    );
    Ok(analysis)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorksheetExtractionPayload {
    pdf_sha256: String,
    total_exercises: usize,
    solved_exercises: usize,
    unresolved_candidate_count: usize,
    rescued_count: usize,
    used_ocr_cache: bool,
    exercises: Vec<Exercise>,
}

fn load_pdf_pages_with_ocr_fallback(archive_root: &Path, abs: &Path) -> (Vec<String>, String, bool) {
    let sha = anamnesis_core::practice::fast_file_sha256(abs)
        .unwrap_or_else(|| anamnesis_core::social::sha256_hex(abs.to_string_lossy().as_bytes()));
    let mut pages = extract_pages(abs);
    if pages.is_empty() {
        let text = extract_text(abs);
        if !text.trim().is_empty() {
            pages = vec![text];
        }
    }
    let non_ws_chars: usize = pages
        .iter()
        .map(|p| p.chars().filter(|c| !c.is_whitespace()).count())
        .sum();
    if non_ws_chars < 32 {
        if let Some(ocr_pages) = anamnesis_core::practice::load_cached_pdf_ocr(archive_root, &sha) {
            let texts: Vec<String> = ocr_pages.into_iter().map(|r| r.text).collect();
            let ocr_chars: usize = texts
                .iter()
                .map(|p| p.chars().filter(|c| !c.is_whitespace()).count())
                .sum();
            if ocr_chars >= 16 {
                return (texts, sha, true);
            }
        }
    }
    (pages, sha, false)
}

fn assemble_worksheet_payload(
    archive_root: &Path,
    course_id: &str,
    relative_pdf_path: &str,
) -> Result<
    (
        WorksheetExtractionPayload,
        Vec<String>,
        anamnesis_core::worksheet::Worksheet,
        Vec<Exercise>,
    ),
    String,
> {
    let abs = resolve_course_file(archive_root, course_id, relative_pdf_path)?;
    if !abs.is_file() {
        return Err(format!("PDF not found on disk: {}", relative_pdf_path));
    }
    let (pages, pdf_sha256, used_ocr_cache) = load_pdf_pages_with_ocr_fallback(archive_root, &abs);
    if pages.is_empty() {
        return Ok((
            WorksheetExtractionPayload {
                pdf_sha256,
                total_exercises: 0,
                solved_exercises: 0,
                unresolved_candidate_count: 0,
                rescued_count: 0,
                used_ocr_cache,
                exercises: Vec::new(),
            },
            Vec::new(),
            anamnesis_core::worksheet::Worksheet::default(),
            Vec::new(),
        ));
    }
    let ws = parse_worksheet_pages(&pages);
    let total_exercises = ws.exercises.len();
    let solved_exercises = ws
        .exercises
        .iter()
        .filter(|ex| !ex.items.is_empty() && ex.items.len() == ex.solution.len())
        .count();
    let unresolved_candidate_count =
        anamnesis_core::worksheet::find_unresolved_worksheet_candidates(&pages, &ws, 6).len();
    let source = ContentSource {
        platform: "pdf-worksheet".to_string(),
        url: None,
        content_hash: Some(pdf_sha256.clone()),
    };
    let id_prefix = format!("{}:{}", course_id, relative_pdf_path);
    let tier1 = worksheet_to_exercises(&ws, &id_prefix, &source, &[], None);

    let mut exercises = tier1.clone();
    let mut rescued_count = 0usize;
    if let Some(cache) =
        anamnesis_core::worksheet::load_rescued_worksheet_cache(archive_root, &pdf_sha256)
    {
        let dismissed: std::collections::HashSet<&str> =
            cache.dismissed_ids.iter().map(String::as_str).collect();
        let tier1_ids: std::collections::HashSet<&str> =
            tier1.iter().map(|e| e.id.as_str()).collect();
        for ex in cache.exercises {
            if !dismissed.contains(ex.id.as_str()) && !tier1_ids.contains(ex.id.as_str()) {
                rescued_count += 1;
                exercises.push(ex);
            }
        }
    }

    Ok((
        WorksheetExtractionPayload {
            pdf_sha256,
            total_exercises,
            solved_exercises,
            unresolved_candidate_count,
            rescued_count,
            used_ocr_cache,
            exercises,
        },
        pages,
        ws,
        tier1,
    ))
}

#[tauri::command]
async fn extract_pdf_worksheet_exercises(
    state: State<'_, AppState>,
    course_id: String,
    relative_pdf_path: String,
) -> Result<WorksheetExtractionPayload, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || {
        let (payload, _, _, _) = assemble_worksheet_payload(&root, &course_id, &relative_pdf_path)?;
        Ok(payload)
    })
    .await
    .map_err(|e| format!("Worksheet extractor failed: {}", e))?
}

#[tauri::command]
async fn rescue_pdf_worksheet_with_llm(
    state: State<'_, AppState>,
    course_id: String,
    relative_pdf_path: String,
) -> Result<WorksheetExtractionPayload, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let mut cfg = llm_bridge::load_llm_config(&user_root);
    if !cfg.enabled {
        let has_managed = llm_bridge::find_llama_server_binary(&root).is_some()
            && !llm_bridge::list_installed_ggufs(&root).is_empty();
        if has_managed || cfg.provider_mode.eq_ignore_ascii_case("external") {
            cfg.enabled = true;
            let _ = llm_bridge::save_llm_config(&user_root, &cfg);
        } else {
            return Err(
                "Install or enable your optional Tier 3 Local Assistant in Library Insights or Conversations first to rescue messy PDF tables."
                    .to_string(),
            );
        }
    }

    let root_prep = root.clone();
    let cid = course_id.clone();
    let rel = relative_pdf_path.clone();
    let (base_payload, pages, ws, tier1) = tokio::task::spawn_blocking(move || {
        assemble_worksheet_payload(&root_prep, &cid, &rel)
    })
    .await
    .map_err(|e| format!("Worksheet prep failed: {}", e))??;

    let level = anamnesis_core::analysis::load_library_analysis(&root).and_then(|a| {
        a.courses
            .into_iter()
            .find(|c| c.course_id == course_id)
            .and_then(|c| c.cefr_level.or(c.inferred_level))
    });

    llm_bridge::rescue_messy_worksheet_with_llm(
        &root,
        &state.llm_sidecar,
        &cfg,
        &course_id,
        &relative_pdf_path,
        &base_payload.pdf_sha256,
        &pages,
        &ws,
        &tier1,
        &[],
        level.as_deref(),
    )
    .await?;

    tokio::task::spawn_blocking(move || {
        let (payload, _, _, _) = assemble_worksheet_payload(&root, &course_id, &relative_pdf_path)?;
        Ok(payload)
    })
    .await
    .map_err(|e| format!("Worksheet refresh failed: {}", e))?
}

#[tauri::command]
async fn review_rescued_worksheet_item(
    state: State<'_, AppState>,
    course_id: String,
    relative_pdf_path: String,
    exercise_id: String,
    action: String,
    updated_answer: Option<String>,
) -> Result<WorksheetExtractionPayload, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || {
        let (base_payload, _, _, _) =
            assemble_worksheet_payload(&root, &course_id, &relative_pdf_path)?;
        anamnesis_core::worksheet::review_rescued_worksheet_exercise(
            &root,
            &base_payload.pdf_sha256,
            &exercise_id,
            &action,
            updated_answer.as_deref(),
        )?;
        let (payload, _, _, _) = assemble_worksheet_payload(&root, &course_id, &relative_pdf_path)?;
        Ok(payload)
    })
    .await
    .map_err(|e| format!("Worksheet review failed: {}", e))?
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
    state: State<'_, AppState>,
    utterance: String,
    anchors: Vec<BeatAnchor>,
    bridges: Vec<CommunityBridgeEntry>,
) -> BeatEvaluationResult {
    let ar = state.archive_root.read().ok().map(|g| g.clone());
    let (u_vec, a_vecs) = if let Some(ref root) = ar {
        (
            onnx_embed::embed_query_opt(root, &utterance),
            onnx_embed::embed_anchors_f32_opt(root, &anchors),
        )
    } else {
        (None, None)
    };
    let match_origin = if u_vec.is_some() { "tier2" } else { "tier1" };
    match match_utterance_to_beat(
        &utterance,
        u_vec.as_deref(),
        &anchors,
        a_vecs.as_deref(),
        &bridges,
    ) {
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
            origin: Some(match_origin.to_string()),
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

pub(crate) fn collect_all_practice_scenarios(
    archive_root: &Path,
    loci_root: &Path,
    user_root: &Path,
    native_language: &str,
) -> Vec<CoursePracticeScenario> {
    let world = load_loci_world(loci_root);
    let events = load_events(user_root).unwrap_or_default();
    let mut out = build_vault_practice_scenarios(archive_root, &world, native_language);
    let course_scenarios =
        build_course_practice_scenarios(archive_root, &world, &events, native_language, 24);
    out.extend(course_scenarios);
    out
}

#[tauri::command]
fn list_practice_scenarios(state: State<'_, AppState>) -> Result<Vec<CoursePracticeScenario>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let native_lang = state
        .config
        .read()
        .map(|c| c.native_language.clone())
        .unwrap_or_else(|_| detect_os_native_language());
    Ok(collect_all_practice_scenarios(
        &archive_root,
        &loci_root,
        &user_root,
        &native_lang,
    ))
}

#[tauri::command]
fn toggle_creator_signal_share(
    state: State<'_, AppState>,
    signal_id: String,
    approved: bool,
) -> Result<Vec<CreatorSignal>, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let updated = set_creator_signal_share_approved(&user_root.join("state"), &signal_id, approved)?;
    if approved {
        state.iroh_p2p.trigger_all_friends_sync_async();
    }
    Ok(updated)
}

#[tauri::command]
fn create_obsidian_stub_from_signal(
    state: State<'_, AppState>,
    signal_id: String,
) -> Result<String, String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let signals = load_creator_signals(&user_root.join("state"));
    let signal = signals
        .iter()
        .find(|s| s.id == signal_id)
        .ok_or_else(|| format!("Creator signal '{}' not found.", signal_id))?;
    let author = load_or_create_identity(&user_root)
        .map(|id| id.display_name)
        .unwrap_or_else(|_| "learner".to_string());
    let stub = export_creator_signal_obsidian_stub(&loci_root, signal, &author)?;
    Ok(stub.to_string_lossy().to_string())
}

#[tauri::command]
fn sync_community_bridge_packs(state: State<'_, AppState>) -> Result<usize, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let added = anamnesis_core::freenet::sync_mirrored_bridge_packs_to_archive(
        &user_root,
        &archive_root,
    )?;
    state.freenet.trigger_flush_async();
    state.iroh_p2p.trigger_all_friends_sync_async();
    Ok(added)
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
    let added = append_creator_signal(&user_root.join("state"), &gap, &activity_id)?;
    if added {
        record_craft_event(&user_root, "contributed", "loci-world", "Contributed world gap note".to_string());
    }
    Ok(added)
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
    let root_clone = root.clone();
    drop(root);
    let _ = root_clone;
    trigger_content_assessment_from_state(&state);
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
        record_craft_event(&user_root, "published", "loci-social", "Published community post".to_string());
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

fn apply_onboarding_bundle_llm_config(
    user_root: &Path,
    bundle: &str,
) -> Result<llm_bridge::LlmBridgeConfig, String> {
    let mut llm_cfg = llm_bridge::load_llm_config(user_root);
    let norm = bundle.trim().to_ascii_lowercase();
    if norm == "full" {
        llm_cfg.enabled = true;
        if llm_cfg.selected_preset.trim().is_empty() {
            llm_cfg.selected_preset = "auto".to_string();
        }
        if !llm_cfg.provider_mode.eq_ignore_ascii_case("external") {
            llm_cfg.provider_mode = "auto".to_string();
        }
    } else if !llm_cfg.provider_mode.eq_ignore_ascii_case("external") {
        llm_cfg.enabled = false;
    }
    llm_bridge::save_llm_config(user_root, &llm_cfg)?;
    Ok(llm_cfg)
}

fn spawn_background_onnx_embedding_after_speech(archive_root: PathBuf) {
    if onnx_embed::is_embedding_ready(&archive_root) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("anamnesis-onboarding-onnx".to_string())
        .spawn(move || {
            // Wait for any active speech-pack download so we never race the shared ONNX flight lock.
            for _ in 0..1000 {
                if !onnx_runtime::is_speech_download_active() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(1500));
            }
            if onnx_embed::is_embedding_ready(&archive_root)
                || onnx_runtime::is_speech_download_active()
            {
                return;
            }
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            let res = rt.block_on(onnx_embed::fetch_and_install_embedding_model(&archive_root));
            if res.is_ok() {
                let _ = onnx_embed::try_run_tier2_pass(&archive_root);
            }
        });
}

fn spawn_background_llm_preset_if_needed(archive_root: PathBuf, user_root: PathBuf) {
    let llm_cfg = llm_bridge::load_llm_config(&user_root);
    if !llm_cfg.enabled
        || llm_cfg.provider_mode.eq_ignore_ascii_case("external")
        || llm_cfg.provider_mode.eq_ignore_ascii_case("paired_p2p")
        || llm_bridge::has_managed_llm_ready(&archive_root, &llm_cfg.selected_preset)
    {
        return;
    }
    let preset_arg = if llm_cfg.selected_preset.trim().is_empty() {
        "auto".to_string()
    } else {
        llm_cfg.selected_preset.clone()
    };
    let _ = std::thread::Builder::new()
        .name("anamnesis-onboarding-llm".to_string())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            let _ = rt.block_on(llm_bridge::install_managed_llm_preset(
                &archive_root,
                &user_root,
                Some(preset_arg.as_str()),
            ));
        });
}

pub(crate) fn spawn_onboarding_bundle_downloads(
    archive_root: PathBuf,
    user_root: PathBuf,
    bundle: String,
    native_language: String,
) {
    let norm = bundle.trim().to_ascii_lowercase();
    if norm == "barebones" {
        return;
    }
    if norm == "essential" || norm == "full" {
        spawn_background_speech_pack_if_needed(archive_root.clone(), native_language, false);
        spawn_background_onnx_embedding_after_speech(archive_root.clone());
    }
    if norm == "full" {
        spawn_background_llm_preset_if_needed(archive_root, user_root);
    }
}

#[tauri::command]
fn complete_onboarding_setup(
    state: State<'_, AppState>,
    bundle: String,
    seed_budget_mb: u64,
    monthly_data_cap_mb: Option<u64>,
    native_language: Option<String>,
) -> Result<AppConfigSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let norm_bundle = bundle.trim().to_ascii_lowercase();

    let plugin_ids: &[&str] = match norm_bundle.as_str() {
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

    let _ = apply_onboarding_bundle_llm_config(&user_root, &norm_bundle)?;

    // Freenet is core default infrastructure across every onboarding choice (including Barebones).
    let mut net_cfg = load_network_config(&user_root);
    net_cfg.freenet_enabled = true;
    save_network_config(&user_root, &net_cfg)?;

    save_seed_bank_settings(&user_root, seed_budget_mb, monthly_data_cap_mb)?;

    let is_barebones = norm_bundle == "barebones";
    let effective_native_lang = {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        if let Some(lang) = native_language {
            let norm = normalize_language_iso(&lang);
            if !norm.is_empty() {
                cfg.native_language = norm;
            }
        }
        cfg.speech_auto_download_disabled = is_barebones;
        cfg.setup_complete = true;
        save_config(&state.config_path, &cfg)?;
        cfg.native_language.clone()
    };
    state.freenet.refresh_from_config();
    spawn_background_coach_warm(
        archive_root.clone(),
        user_root.clone(),
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
    );
    if !is_barebones {
        spawn_onboarding_bundle_downloads(
            archive_root,
            user_root,
            norm_bundle,
            effective_native_lang,
        );
    }
    get_app_config(state)
}

fn is_language_udc_code(code: &str) -> bool {
    let clean = code.trim();
    clean == "81"
        || clean.starts_with("811")
        || clean.starts_with("81.")
        || clean.starts_with("81'")
}

fn scan_language_keyword(text: &str) -> Option<&'static str> {
    for raw in text.split(|c: char| !c.is_alphanumeric()) {
        if raw.is_empty() {
            continue;
        }
        let low = raw.to_ascii_lowercase();
        let mapped = match low.as_str() {
            "german" | "deutsch" => Some("de"),
            "spanish" | "espanol" | "español" => Some("es"),
            "french" | "francais" | "français" => Some("fr"),
            "italian" | "italiano" => Some("it"),
            "portuguese" | "portugues" | "português" => Some("pt"),
            "dutch" | "nederlands" => Some("nl"),
            "russian" => Some("ru"),
            "ukrainian" => Some("uk"),
            "polish" | "polski" => Some("pl"),
            "swedish" | "svenska" => Some("sv"),
            "chinese" | "mandarin" => Some("zh"),
            "japanese" | "nihongo" => Some("ja"),
            "korean" | "hangul" => Some("ko"),
            "arabic" => Some("ar"),
            _ if low.len() >= 5 => {
                if low.contains("german") || low.contains("deutsch") {
                    Some("de")
                } else if low.contains("spanish") || low.contains("espanol") || low.contains("español") {
                    Some("es")
                } else if low.contains("french") || low.contains("francais") || low.contains("français") {
                    Some("fr")
                } else if low.contains("italian") || low.contains("italiano") {
                    Some("it")
                } else if low.contains("portuguese") || low.contains("portugues") || low.contains("português") {
                    Some("pt")
                } else if low.contains("dutch") || low.contains("nederlands") {
                    Some("nl")
                } else if low.contains("russian") {
                    Some("ru")
                } else if low.contains("ukrainian") {
                    Some("uk")
                } else if low.contains("polish") || low.contains("polski") {
                    Some("pl")
                } else if low.contains("swedish") || low.contains("svenska") {
                    Some("sv")
                } else if low.contains("chinese") || low.contains("mandarin") {
                    Some("zh")
                } else if low.contains("japanese") || low.contains("nihongo") {
                    Some("ja")
                } else if low.contains("korean") || low.contains("hangul") {
                    Some("ko")
                } else if low.contains("arabic") {
                    Some("ar")
                } else {
                    None
                }
            }
            _ => None,
        };
        if mapped.is_some() {
            return mapped;
        }
    }
    None
}

/// Immediately classify whether a `CourseManifest` is a language course (and its ISO code
/// when known) using only `course.json` — no wait for `library-analysis.json`.
pub(crate) fn infer_manifest_language_course(course: &CourseManifest) -> (bool, Option<String>) {
    if let Some(ref cl) = course.classification {
        let code = cl.code.trim();
        if !code.is_empty() {
            if is_language_udc_code(code) {
                return (
                    true,
                    anamnesis_core::lang_pack::language_iso_for_udc(code).map(String::from),
                );
            }
            return (false, None);
        }
    }

    if let Some(suggested) =
        anamnesis_core::classification::suggest_udc_for_course(&course.title, &course.subject)
    {
        if is_language_udc_code(&suggested.code) {
            return (
                true,
                anamnesis_core::lang_pack::language_iso_for_udc(&suggested.code).map(String::from),
            );
        }
        return (false, None);
    }

    // Also check compound course titles (e.g. "SpeedyGerman A1 Course") when UDC didn't match.
    if let Some(iso) = scan_language_keyword(&course.title) {
        return (true, Some(iso.to_string()));
    }
    if let Some(iso) = scan_language_keyword(&course.subject) {
        return (true, Some(iso.to_string()));
    }

    let mut checked_lessons = 0usize;
    for module in &course.modules {
        if let Some(iso) = scan_language_keyword(&module.title) {
            return (true, Some(iso.to_string()));
        }
        for lesson in &module.lessons {
            if checked_lessons >= 24 {
                break;
            }
            checked_lessons += 1;
            if let Some(iso) = scan_language_keyword(&lesson.title) {
                return (true, Some(iso.to_string()));
            }
        }
    }
    (false, None)
}

/// Inspect the library on disk right now (both `course.json` manifests and
/// `library-analysis.json`) to report `(has_any_language_course, supported_voice_isos)`.
pub(crate) fn detect_library_language_courses(archive_root: &Path) -> (bool, Vec<String>) {
    let mut has_any = false;
    let mut isos: Vec<String> = Vec::new();
    let push_iso = |list: &mut Vec<String>, iso: &str| {
        if onnx_runtime::supports_neural_voice_language(iso) && !list.iter().any(|l| l == iso) {
            list.push(iso.to_string());
        }
    };

    if let Ok(courses) = anamnesis_core::spec::scan_courses(archive_root) {
        for c in &courses {
            let (is_lang, iso_opt) = infer_manifest_language_course(c);
            if is_lang {
                has_any = true;
                if let Some(iso) = iso_opt {
                    push_iso(&mut isos, &iso);
                }
            }
        }
    }
    if let Some(analysis) = anamnesis_core::analysis::load_library_analysis(archive_root) {
        for entry in analysis.courses {
            if let Some(udc) = entry.udc_assignment {
                if is_language_udc_code(&udc.code) {
                    has_any = true;
                    if let Some(iso) = anamnesis_core::lang_pack::language_iso_for_udc(&udc.code) {
                        push_iso(&mut isos, iso);
                    }
                }
            }
        }
    }
    (has_any, isos)
}

/// Build the ordered list of speech voice languages to keep installed:
/// always puts the learner's `native_language` first (because NPC mentors speak it across
/// every subject), followed by any distinct supported `UDC 811.*` course languages found
/// in course manifests or `library-analysis.json`.
fn required_speech_languages(archive_root: &Path, native_language: &str) -> Vec<String> {
    let mut langs: Vec<String> = Vec::new();
    let native = {
        let norm = normalize_language_iso(native_language);
        if norm.is_empty() {
            detect_os_native_language()
        } else {
            norm
        }
    };
    langs.push(native);

    let (_, course_isos) = detect_library_language_courses(archive_root);
    for iso in course_isos {
        if !langs.iter().any(|l| l == &iso) {
            langs.push(iso);
        }
    }
    langs
}

pub(crate) fn spawn_background_speech_pack_if_needed(
    archive_root: PathBuf,
    native_language: String,
    speech_auto_download_disabled: bool,
) {
    if speech_auto_download_disabled || onnx_runtime::is_speech_download_active() {
        return;
    }
    let (has_any_lang_course, course_voice_isos) = detect_library_language_courses(&archive_root);
    let status = onnx_runtime::inspect_onnx_runtime_status(&archive_root, None);
    if !status.plugin_installed && !has_any_lang_course {
        return;
    }

    let native = {
        let norm = normalize_language_iso(&native_language);
        if norm.is_empty() {
            detect_os_native_language()
        } else {
            norm
        }
    };

    // Put missing language-course voices FIRST so they become playable right away in Step 2,
    // followed by the learner's native mentor voice, then any already-installed course voices.
    let mut ordered_langs: Vec<String> = Vec::new();
    for iso in &course_voice_isos {
        let is_installed = status.installed_voice_languages.iter().any(|inst| inst == iso);
        if !is_installed && !ordered_langs.contains(iso) {
            ordered_langs.push(iso.clone());
        }
    }
    if onnx_runtime::supports_neural_voice_language(&native) && !ordered_langs.contains(&native) {
        ordered_langs.push(native);
    }
    for iso in course_voice_isos {
        if !ordered_langs.contains(&iso) {
            ordered_langs.push(iso);
        }
    }
    for iso in required_speech_languages(&archive_root, &native_language) {
        if onnx_runtime::supports_neural_voice_language(&iso) && !ordered_langs.contains(&iso) {
            ordered_langs.push(iso);
        }
    }

    let mut missing_sig: Vec<String> = ordered_langs
        .iter()
        .filter(|l| {
            if !onnx_runtime::supports_neural_voice_language(l) {
                return false;
            }
            if !status.installed_voice_languages.iter().any(|inst| inst == *l) {
                return true;
            }
            if !onnx_runtime::has_recommended_voice_for_language_and_style(&archive_root, l, None) {
                return true;
            }
            for st in ["fem", "masc"] {
                if onnx_runtime::installed_voice_tier_rank(&archive_root, l, Some(st)).is_some()
                    && !onnx_runtime::has_recommended_voice_for_language_and_style(
                        &archive_root,
                        l,
                        Some(st),
                    )
                {
                    return true;
                }
            }
            false
        })
        .cloned()
        .collect();
    if !status.whisper_ready
        || onnx_runtime::is_installed_whisper_below_recommended(
            status.installed_whisper_tier.as_deref(),
            &status.recommended_tier,
        )
    {
        missing_sig.push(format!("__whisper_{}__", status.recommended_tier));
    }
    if missing_sig.is_empty() {
        return;
    }

    static LAST_AUTO_SPEECH_ATTEMPT: std::sync::Mutex<Option<(std::time::Instant, Vec<String>)>> =
        std::sync::Mutex::new(None);
    if let Ok(mut guard) = LAST_AUTO_SPEECH_ATTEMPT.lock() {
        let now = std::time::Instant::now();
        if let Some((prev_time, ref prev_sig)) = *guard {
            if prev_sig == &missing_sig && now.duration_since(prev_time) < std::time::Duration::from_secs(60) {
                return;
            }
        }
        *guard = Some((now, missing_sig));
    }

    onnx_runtime::start_speech_models_install_background(
        archive_root,
        ordered_langs,
        "auto".to_string(),
    );
}

fn trigger_speech_pack_from_state(state: &AppState) {
    let (native_lang, auto_disabled) = state
        .config
        .read()
        .map(|c| (c.native_language.clone(), c.speech_auto_download_disabled))
        .unwrap_or_else(|_| (detect_os_native_language(), false));
    if let Ok(ar) = state.archive_root.read().map(|g| g.clone()) {
        spawn_background_speech_pack_if_needed(ar, native_lang, auto_disabled);
    }
}

fn dismissed_cloze_path(user_root: &Path) -> PathBuf {
    user_root.join("state").join("dismissed-cloze.json")
}

fn load_dismissed_cloze_ids(user_root: &Path) -> HashSet<String> {
    std::fs::read_to_string(dismissed_cloze_path(user_root))
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .map(|v| v.into_iter().collect())
        .unwrap_or_default()
}

#[tauri::command]
fn dismiss_cloze_drill(state: State<'_, AppState>, drill_id: String) -> Result<(), String> {
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let mut ids = load_dismissed_cloze_ids(&user_root);
    if !drill_id.trim().is_empty() {
        ids.insert(drill_id.trim().to_string());
    }
    let p = dismissed_cloze_path(&user_root);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut list: Vec<String> = ids.into_iter().collect();
    list.sort();
    std::fs::write(p, serde_json::to_string_pretty(&list).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn polish_smart_coach_cloze_with_llm(
    state: State<'_, AppState>,
) -> Result<Vec<AutoClozeDrill>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let events = load_events(&user_root).unwrap_or_default();
    let bkt_states = derive_bkt_mastery(&events);
    let dismissed = load_dismissed_cloze_ids(&user_root);
    let drills: Vec<AutoClozeDrill> = mine_teacher_cloze_drills(&archive_root, &bkt_states, 20)
        .into_iter()
        .filter(|d| !dismissed.contains(&d.id))
        .take(12)
        .collect();
    let cfg = llm_bridge::load_llm_config(&user_root);
    llm_bridge::polish_cloze_drills(&archive_root, &state.llm_sidecar, &cfg, &drills).await
}

#[tauri::command]
fn get_speech_download_progress() -> SpeechDownloadProgress {
    onnx_runtime::current_speech_download_progress()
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
    let snap = set_seed_item_pinned(&user_root, &content_hash, pinned)?;
    if pinned {
        record_craft_event(&user_root, "seeded", "seed-bank", "Pinned community seed".to_string());
    }
    Ok(snap)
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartCoachSnapshot {
    pub bkt_states: Vec<BktConceptState>,
    pub refreshers: Vec<MicroRefresher>,
    pub cloze_drills: Vec<AutoClozeDrill>,
    pub leech_pairs: Vec<ContrastCardPair>,
    pub goldilocks: Vec<GoldilocksRecommendation>,
    pub fsrs_profile: PersonalFsrsProfile,
    pub model_size_mb: u32,
}

#[tauri::command]
async fn get_smart_coach_snapshot(
    state: State<'_, AppState>,
    force_refresh: Option<bool>,
) -> Result<SmartCoachSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state
        .user_state_root
        .read()
        .map_err(|e| e.to_string())?
        .clone();
    let dismissed = load_dismissed_cloze_ids(&user_root);
    let cur_events_len = file_byte_len(&user_root.join("state").join("events.jsonl"));
    let cur_tc_mtime = file_mtime_secs(&archive_root.join("state").join("text-cache.json"));

    if !force_refresh.unwrap_or(false) {
        if let Ok(guard) = state.coach_cache.read() {
            if let Some(ref cached) = *guard {
                if cached.archive_root == archive_root && cached.user_root == user_root {
                    let is_stale = cached.events_len != cur_events_len
                        || cached.text_cache_mtime != cur_tc_mtime;
                    let snap = apply_dismissed_to_cached(cached, &dismissed);
                    drop(guard);
                    if is_stale {
                        spawn_background_coach_warm(
                            archive_root,
                            user_root,
                            Arc::clone(&state.coach_cache),
                            Arc::clone(&state.coach_warming),
                        );
                    }
                    return Ok(snap);
                }
            }
        }
        if let Some(disk_cached) = load_coach_disk_cache(&archive_root, &user_root) {
            let is_stale = disk_cached.events_len != cur_events_len
                || disk_cached.text_cache_mtime != cur_tc_mtime;
            let snap = apply_dismissed_to_cached(&disk_cached, &dismissed);
            if let Ok(mut slot) = state.coach_cache.write() {
                *slot = Some(disk_cached);
            }
            if is_stale {
                spawn_background_coach_warm(
                    archive_root,
                    user_root,
                    Arc::clone(&state.coach_cache),
                    Arc::clone(&state.coach_warming),
                );
            }
            return Ok(snap);
        }
    }

    let ar_clone = archive_root.clone();
    let ur_clone = user_root.clone();
    let cached = tokio::task::spawn_blocking(move || {
        compute_smart_coach_uncached(&ar_clone, &ur_clone)
    })
    .await
    .map_err(|e| format!("Smart Coach worker failed: {}", e))??;
    let snap = apply_dismissed_to_cached(&cached, &dismissed);
    if let Ok(mut slot) = state.coach_cache.write() {
        *slot = Some(cached);
    }
    Ok(snap)
}

#[tauri::command]
fn list_prosody_drills(state: State<'_, AppState>) -> Result<Vec<ProsodyDrillItem>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    Ok(discover_prosody_drills(&archive_root))
}

#[tauri::command]
fn evaluate_prosody_recording(
    wav_base64: String,
    reference_curve: ProsodyCurve,
    focus: String,
) -> Result<ProsodyEvaluation, String> {
    let bytes = decode_base64(&wav_base64)?;
    let (sample_rate, samples) = decode_wav_mono_f32(&bytes)?;
    let attempt = extract_prosody_curve(&samples, sample_rate, reference_curve.hop_ms.max(10));
    Ok(compare_prosody_curves(&reference_curve, &attempt, &focus))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PronunciationAttemptEvaluation {
    pub combined_score: u8,
    pub prosody: ProsodyEvaluation,
    pub pronunciation: Option<PronunciationReport>,
    pub transcript: Option<String>,
    /// `"whisper_local"` | `"web_speech"` | `"prosody_only"`
    pub stt_source: String,
    pub coaching_tips: Vec<String>,
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn evaluate_pronunciation_attempt(
    state: State<'_, AppState>,
    wav_base64: String,
    reference_curve: ProsodyCurve,
    focus: String,
    expected_text: String,
    language_iso: String,
    course_id: Option<String>,
    fallback_transcript: Option<String>,
) -> Result<PronunciationAttemptEvaluation, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let bytes = decode_base64(&wav_base64)?;
    let (sample_rate, samples) = decode_wav_mono_f32(&bytes)?;
    let attempt = extract_prosody_curve(&samples, sample_rate, reference_curve.hop_ms.max(10));
    let prosody = compare_prosody_curves(&reference_curve, &attempt, &focus);

    let local_tx = onnx_runtime::transcribe_speech_wav_bytes(&archive_root, &bytes, &language_iso)
        .ok()
        .flatten()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let fallback_tx = fallback_transcript
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let (transcript, stt_source) = if let Some(tx) = local_tx {
        (Some(tx), "whisper_local".to_string())
    } else if let Some(tx) = fallback_tx {
        (Some(tx), "web_speech".to_string())
    } else {
        (None, "prosody_only".to_string())
    };

    if let Some(ref spoken) = transcript {
        let clips: Vec<anamnesis_core::content::MediaClip> =
            anamnesis_core::analysis::load_text_cache(&archive_root)
                .map(|tc| {
                    tc.lessons
                        .into_iter()
                        .filter(|l| course_id.as_deref().is_none_or(|cid| l.course_id == cid))
                        .flat_map(|l| l.clips)
                        .collect()
                })
                .unwrap_or_default();
        let report = score_pronunciation_transcript(spoken, &expected_text, &language_iso, &clips);
        let combined_score = if matches!(focus.as_str(), "intonation" | "vowel_length" | "stress") {
            ((report.overall_score as f32 * 0.45) + (prosody.overall_score as f32 * 0.55))
                .round()
                .clamp(0.0, 100.0) as u8
        } else {
            ((report.overall_score as f32 * 0.55) + (prosody.overall_score as f32 * 0.45))
                .round()
                .clamp(0.0, 100.0) as u8
        };

        let mut coaching_tips: Vec<String> = Vec::new();
        let weak_words: Vec<String> = report
            .syllables
            .iter()
            .filter(|s| s.score < 80)
            .take(3)
            .map(|s| format!("\"{}\" (/{}/)", s.token, s.expected_ipa))
            .collect();
        if !weak_words.is_empty() {
            coaching_tips.push(format!("Focus sound clarity on: {}.", weak_words.join(", ")));
        }
        coaching_tips.extend(diagnose_accent_coaching_tips(
            spoken,
            &expected_text,
            &language_iso,
        ));
        coaching_tips.extend(prosody.coaching_tips.iter().cloned());

        Ok(PronunciationAttemptEvaluation {
            combined_score,
            prosody,
            pronunciation: Some(report),
            transcript,
            stt_source,
            coaching_tips,
        })
    } else {
        let coaching_tips = prosody.coaching_tips.clone();
        Ok(PronunciationAttemptEvaluation {
            combined_score: prosody.overall_score,
            prosody,
            pronunciation: None,
            transcript: None,
            stt_source,
            coaching_tips,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProsodyReferenceAudio {
    /// `"teacher_media"` | `"character_media"` | `"piper_prosody_shaped"` | `"os_system_wav"` | `"web_speech_fallback"`
    pub source: String,
    pub engine_label: String,
    pub file_path: Option<String>,
    pub wav_data_url: Option<String>,
    pub spoken_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extracted_curve: Option<ProsodyCurve>,
}

async fn wait_briefly_for_active_speech_upgrade() {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while onnx_runtime::is_speech_download_active() && std::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

fn load_safe_character_audio_data_url(loci_root: &Path, rel_audio: &str) -> Option<String> {
    let rel = rel_audio.trim().trim_start_matches('/');
    if rel.is_empty() || rel.contains("..") || rel.contains('\\') {
        return None;
    }
    let abs = loci_root.join(rel);
    let meta = std::fs::metadata(&abs).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 25 * 1024 * 1024 {
        return None;
    }
    let canon_root = std::fs::canonicalize(loci_root).ok()?;
    let canon_file = std::fs::canonicalize(&abs).ok()?;
    if !canon_file.starts_with(&canon_root) {
        return None;
    }
    let mime = match abs
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("wav") => "audio/wav",
        Some("opus") | Some("ogg") => "audio/ogg",
        Some("mp3") => "audio/mpeg",
        Some("m4a") | Some("mp4") => "audio/mp4",
        _ => "application/octet-stream",
    };
    let bytes = std::fs::read(&canon_file).ok()?;
    Some(format!("data:{mime};base64,{}", encode_base64(&bytes)))
}

#[allow(clippy::too_many_arguments)]
async fn synthesize_real_voice_or_os_fallback(
    archive_root: PathBuf,
    spoken_text: String,
    language_iso: String,
    voice_pack_override: Option<String>,
    focus: String,
    reference_curve: ProsodyCurve,
    target_reg: &'static str,
    auto_disabled: bool,
    label_prefix: Option<String>,
) -> Result<ProsodyReferenceAudio, String> {
    let format_label = |base: String| -> String {
        match &label_prefix {
            Some(prefix) => format!("{prefix} · {base}"),
            None => base,
        }
    };

    // 1. If a character specifies an explicit `voice_pack` matching this language, try it first
    //    (clean unwarped real voice model).
    if let Some(ref pack_id) = voice_pack_override {
        let pack_matches_lang = onnx_runtime::extract_voice_languages(pack_id)
            .iter()
            .any(|iso| iso.eq_ignore_ascii_case(&language_iso))
            || onnx_runtime::extract_voice_language_iso(pack_id).is_none();
        if pack_matches_lang {
            let ar = archive_root.clone();
            let txt = spoken_text.clone();
            let pid = pack_id.clone();
            let foc = focus.clone();
            let char_seed = label_prefix.clone();
            let pack_wav = tokio::task::spawn_blocking(move || {
                onnx_runtime::synthesize_neural_tts_with_curve(
                    &ar,
                    &txt,
                    Some(&pid),
                    &foc,
                    None,
                    char_seed.as_deref(),
                )
            })
            .await
            .ok()
            .and_then(|r| r.ok())
            .flatten();
            if let Some((wav_data_url, engine_label, extracted_curve)) = pack_wav {
                return Ok(ProsodyReferenceAudio {
                    source: "piper_prosody_shaped".to_string(),
                    engine_label: format_label(engine_label),
                    file_path: None,
                    wav_data_url: Some(wav_data_url),
                    spoken_text,
                    extracted_curve,
                });
            }
        }
    }

    // 2. Auto-fetch/upgrade matching register neural pack in background if missing or below
    //    recommended quality rank (e.g. `ramona-low` -> `vits-coqui-de-css10`, `lessac` -> `kokoro`).
    if !auto_disabled
        && !onnx_runtime::has_recommended_voice_for_language_and_style(
            &archive_root,
            &language_iso,
            Some(target_reg),
        )
        && onnx_runtime::has_prebuilt_voice_for_language_and_style(&language_iso, Some(target_reg))
    {
        onnx_runtime::start_speech_models_install_background_with_style(
            archive_root.clone(),
            vec![language_iso.clone()],
            "auto".to_string(),
            Some(target_reg.to_string()),
        );
    }
    wait_briefly_for_active_speech_upgrade().await;

    let ar = archive_root.clone();
    let spoken_clone = spoken_text.clone();
    let lang_clone = language_iso.clone();
    let focus_clone = focus.clone();
    let char_seed = label_prefix.clone();
    let wav_opt = tokio::task::spawn_blocking(move || {
        onnx_runtime::synthesize_neural_tts_with_curve(
            &ar,
            &spoken_clone,
            Some(&lang_clone),
            &focus_clone,
            Some(target_reg),
            char_seed.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Reference audio synthesis failed: {}", e))??;

    if let Some((wav_data_url, engine_label, extracted_curve)) = wav_opt {
        return Ok(ProsodyReferenceAudio {
            source: "piper_prosody_shaped".to_string(),
            engine_label: format_label(engine_label),
            file_path: None,
            wav_data_url: Some(wav_data_url),
            spoken_text,
            extracted_curve,
        });
    }

    // 3. Cross-OS zero-download system voice WAV (macOS `say`, Windows SAPI, Linux `espeak-ng`)
    //    matched strictly to `target_reg`. Keep macOS/Windows system voices unwarped and extract
    //    their natural YIN curve; only warp Linux `espeak-ng` if its pitch is flat.
    let say_text = spoken_text.clone();
    let say_lang = language_iso.clone();
    let say_focus = focus.clone();
    let say_curve = reference_curve.clone();
    let os_wav_opt = tokio::task::spawn_blocking(move || {
        let (raw_wav, engine_label) =
            native_audio::synthesize_os_system_wav(&say_text, &say_lang, &say_focus, Some(target_reg))?;
        let final_wav = if engine_label.to_ascii_lowercase().contains("espeak") {
            apply_prosody_contour_to_wav(&raw_wav, &say_curve, &say_focus).unwrap_or(raw_wav)
        } else {
            raw_wav
        };
        let extracted = decode_wav_mono_f32(&final_wav)
            .ok()
            .map(|(sr, s)| extract_prosody_curve(&s, sr, 15))
            .filter(|c| c.f0_hz.iter().any(|&f| f > 0.0));
        Some((
            format!("data:audio/wav;base64,{}", encode_base64(&final_wav)),
            engine_label,
            extracted,
        ))
    })
    .await
    .ok()
    .flatten();

    if let Some((wav_data_url, engine_label, extracted_curve)) = os_wav_opt {
        return Ok(ProsodyReferenceAudio {
            source: "os_system_wav".to_string(),
            engine_label: format_label(engine_label),
            file_path: None,
            wav_data_url: Some(wav_data_url),
            spoken_text,
            extracted_curve,
        });
    }

    // 4. Clean zero-bloat fallback so the UI can speak with browser Web Speech synthesis.
    Ok(ProsodyReferenceAudio {
        source: "web_speech_fallback".to_string(),
        engine_label: format_label("Browser System Voice".to_string()),
        file_path: None,
        wav_data_url: None,
        spoken_text,
        extracted_curve: None,
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn get_prosody_reference_audio(
    state: State<'_, AppState>,
    text: String,
    language_iso: String,
    focus: String,
    reference_curve: ProsodyCurve,
    course_id: Option<String>,
    module_id: Option<String>,
    lesson_id: Option<String>,
    media_asset: Option<String>,
    voice_style: Option<String>,
    character_id: Option<String>,
    prefer_tts: Option<bool>,
    scene_audio: Option<String>,
) -> Result<ProsodyReferenceAudio, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let auto_disabled = state
        .config
        .read()
        .map(|c| c.speech_auto_download_disabled)
        .unwrap_or(false);
    let spoken_text = strip_prosody_stage_notes(&text);

    // 0. If the scene/beat specifies an explicit recorded audio clip inside `world/loci/`, play it first.
    if let Some(rel) = scene_audio
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(data_url) = load_safe_character_audio_data_url(&loci_root, rel) {
            return Ok(ProsodyReferenceAudio {
                source: "character_media".to_string(),
                engine_label: "Recorded Character Voice".to_string(),
                file_path: None,
                wav_data_url: Some(data_url),
                spoken_text,
                extracted_curve: None,
            });
        }
    }

    let raw_style = voice_style.as_deref().map(str::trim).unwrap_or("");
    let norm_style = onnx_runtime::normalize_voice_style(Some(raw_style));
    let want_character = character_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // 1. Human-authored character voice from `world/loci/characters/*.md`:
    //    recorded scripted line -> character voice_pack -> neural/OS voice driven strictly
    //    by `character.voice_spectrum` (never `presenting_gender`).
    if let Some(cid) = want_character {
        let world = load_loci_world(&loci_root);
        if let Some(ch) = world
            .characters
            .into_iter()
            .find(|c| c.id.eq_ignore_ascii_case(cid) || c.name.eq_ignore_ascii_case(cid))
        {
            for line in &ch.scripted_lines {
                if let Some(ref rel_audio) = line.audio {
                    if strip_prosody_stage_notes(&line.text).eq_ignore_ascii_case(&spoken_text) {
                        if let Some(data_url) =
                            load_safe_character_audio_data_url(&loci_root, rel_audio)
                        {
                            return Ok(ProsodyReferenceAudio {
                                source: "character_media".to_string(),
                                engine_label: format!("{} · Recorded Voice", ch.name),
                                file_path: None,
                                wav_data_url: Some(data_url),
                                spoken_text,
                                extracted_curve: None,
                            });
                        }
                    }
                }
            }
            let char_reg = ch
                .voice_spectrum
                .map(anamnesis_core::loci::fallback_voice_register_for_spectrum)
                .or_else(|| onnx_runtime::classify_voice_register(&ch.voice_pack))
                .unwrap_or("fem");
            let pack_override = (!ch.voice_pack.trim().is_empty()).then(|| ch.voice_pack.clone());
            return synthesize_real_voice_or_os_fallback(
                archive_root,
                spoken_text,
                language_iso,
                pack_override,
                focus,
                reference_curve,
                char_reg,
                auto_disabled,
                Some(ch.name),
            )
            .await;
        }
    }

    // 2. Prefer real human teacher media slice on disk unless the learner explicitly picked
    //    Text-to-Speech for listen-and-repeat.
    let explicit_tts = prefer_tts.unwrap_or(false) || norm_style.is_some();
    if !explicit_tts {
        if let (Some(cid), Some(asset)) = (course_id.as_deref(), media_asset.as_deref()) {
            let mut candidates: Vec<String> = Vec::new();
            if let (Some(mid), Some(lid)) = (module_id.as_deref(), lesson_id.as_deref()) {
                candidates.push(format!("{}/{}/{}", mid, lid, asset));
            }
            candidates.push(asset.to_string());
            for rel in candidates {
                if let Ok(abs) = resolve_course_file(&archive_root, cid, &rel) {
                    if abs.is_file() {
                        return Ok(ProsodyReferenceAudio {
                            source: "teacher_media".to_string(),
                            engine_label: "Human Instructor Recording".to_string(),
                            file_path: Some(abs.to_string_lossy().to_string()),
                            wav_data_url: None,
                            spoken_text,
                            extracted_curve: None,
                        });
                    }
                }
            }
        }
    }

    // 3. Real unshifted TTS voice (even on instructor drills when explicitly selected).
    let target_reg = norm_style.unwrap_or("fem");
    synthesize_real_voice_or_os_fallback(
        archive_root,
        spoken_text,
        language_iso,
        None,
        focus,
        reference_curve,
        target_reg,
        auto_disabled,
        None,
    )
    .await
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechTranscriptionResult {
    pub transcript: String,
    /// `"whisper_local"` | `"web_speech"` | `"empty_speech"` | `"stt_unavailable"`
    pub stt_source: String,
    pub engine_label: String,
    pub needs_stt_install: bool,
}

#[tauri::command]
async fn transcribe_conversation_audio(
    state: State<'_, AppState>,
    wav_base64: String,
    language_iso: String,
    fallback_transcript: Option<String>,
    vocab_hints: Option<Vec<String>>,
) -> Result<SpeechTranscriptionResult, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let (native_lang, auto_disabled) = state
        .config
        .read()
        .map(|c| (c.native_language.clone(), c.speech_auto_download_disabled))
        .unwrap_or_else(|_| ("en".to_string(), false));
    let bytes = decode_base64(&wav_base64)?;
    let hints: Vec<String> = vocab_hints
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(40)
        .collect();
    let prompt_hint: Option<String> = if hints.is_empty() {
        None
    } else {
        Some(
            hints
                .iter()
                .take(24)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    let fallback_tx = fallback_transcript
        .map(|s| onnx_runtime::strip_whisper_silence_markers(&s))
        .map(|s| onnx_runtime::apply_conversation_vocab_hints(&s, &hints))
        .filter(|s| !s.is_empty());

    let st = onnx_runtime::inspect_onnx_runtime_status(&archive_root, None);
    if st.whisper_ready {
        let ar = archive_root.clone();
        let lang = language_iso.clone();
        let p_hint = prompt_hint.clone();
        let local_tx = tokio::task::spawn_blocking(move || {
            onnx_runtime::transcribe_speech_wav_bytes_with_prompt(
                &ar,
                &bytes,
                &lang,
                p_hint.as_deref(),
            )
        })
        .await
        .map_err(|e| format!("Local speech transcription failed: {e}"))??;

        if let Some(tx) = local_tx {
            let snapped = onnx_runtime::apply_conversation_vocab_hints(&tx, &hints);
            let tier_suffix = st
                .installed_whisper_tier
                .map(|t| format!(" ({t})"))
                .unwrap_or_default();
            return Ok(SpeechTranscriptionResult {
                transcript: snapped,
                stt_source: "whisper_local".to_string(),
                engine_label: format!("Offline Whisper{tier_suffix}"),
                needs_stt_install: false,
            });
        }
        if let Some(tx) = fallback_tx {
            return Ok(SpeechTranscriptionResult {
                transcript: tx,
                stt_source: "web_speech".to_string(),
                engine_label: "Browser Speech Recognition".to_string(),
                needs_stt_install: false,
            });
        }
        return Ok(SpeechTranscriptionResult {
            transcript: String::new(),
            stt_source: "empty_speech".to_string(),
            engine_label: "No Speech Detected".to_string(),
            needs_stt_install: false,
        });
    }

    if let Some(tx) = fallback_tx {
        return Ok(SpeechTranscriptionResult {
            transcript: tx,
            stt_source: "web_speech".to_string(),
            engine_label: "Browser Speech Recognition".to_string(),
            needs_stt_install: false,
        });
    }

    if !auto_disabled && !onnx_runtime::is_speech_download_active() {
        let req_lang = normalize_language_iso(&language_iso);
        if !req_lang.is_empty() {
            let mut langs = vec![req_lang];
            for l in required_speech_languages(&archive_root, &native_lang) {
                if !langs.iter().any(|x| x == &l) {
                    langs.push(l);
                }
            }
            onnx_runtime::start_speech_models_install_background_with_style(
                archive_root,
                langs,
                "auto".to_string(),
                None,
            );
        } else {
            spawn_background_speech_pack_if_needed(archive_root, native_lang, false);
        }
    }

    Ok(SpeechTranscriptionResult {
        transcript: String::new(),
        stt_source: "stt_unavailable".to_string(),
        engine_label: "Offline Whisper Not Installed".to_string(),
        needs_stt_install: true,
    })
}

#[tauri::command]
fn warm_native_mic(state: State<'_, AppState>) -> Result<(), String> {
    state.mic_recorder.warm()
}

#[tauri::command]
fn start_native_mic_recording(
    state: State<'_, AppState>,
    include_preroll: Option<bool>,
) -> Result<(), String> {
    state.mic_recorder.start(include_preroll.unwrap_or(true))
}

#[tauri::command]
fn stop_native_mic_recording(state: State<'_, AppState>) -> Result<RecordedMicClip, String> {
    state.mic_recorder.stop()
}

#[tauri::command]
fn release_native_mic(state: State<'_, AppState>) -> Result<(), String> {
    state.mic_recorder.release();
    Ok(())
}

#[tauri::command]
fn get_native_mic_live_status(state: State<'_, AppState>) -> MicLiveStatus {
    state.mic_recorder.live_status()
}

#[tauri::command]
fn warm_speech_runtime(state: State<'_, AppState>) -> Result<(), String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    onnx_runtime::start_stt_warmup_background(archive_root);
    Ok(())
}

#[tauri::command]
async fn install_local_speech_pack(
    state: State<'_, AppState>,
    language_iso: Option<String>,
    quality_tier: Option<String>,
    voice_style: Option<String>,
) -> Result<OnnxRuntimeStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let native_lang = {
        let mut cfg = state.config.write().map_err(|e| e.to_string())?;
        if cfg.speech_auto_download_disabled {
            cfg.speech_auto_download_disabled = false;
            let _ = save_config(&state.config_path, &cfg);
        }
        cfg.native_language.clone()
    };
    let tier = quality_tier.unwrap_or_else(|| "auto".to_string());
    let mut langs: Vec<String> = Vec::new();
    if let Some(req) = language_iso.map(|s| normalize_language_iso(&s)) {
        if !req.is_empty() {
            langs.push(req);
        }
    }
    for l in required_speech_languages(&archive_root, &native_lang) {
        if !langs.iter().any(|x| x == &l) {
            langs.push(l);
        }
    }
    let norm_style = onnx_runtime::normalize_voice_style(voice_style.as_deref()).map(String::from);
    let started = onnx_runtime::start_speech_models_install_background_with_style(
        archive_root.clone(),
        langs,
        tier,
        norm_style,
    );
    let msg = if started {
        "Speech pack installer started in the background.".to_string()
    } else {
        "Speech pack download is already running in the background.".to_string()
    };
    Ok(onnx_runtime::inspect_onnx_runtime_status(&archive_root, Some(msg)))
}

#[tauri::command]
async fn get_llm_bridge_status(state: State<'_, AppState>) -> Result<LlmBridgeStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let cfg = llm_bridge::load_llm_config(&user_root);
    Ok(llm_bridge::probe_local_llm(&archive_root, &state.llm_sidecar, &cfg).await)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn save_llm_bridge_settings(
    state: State<'_, AppState>,
    enabled: bool,
    endpoint_url: String,
    model: String,
    provider_mode: Option<String>,
    selected_preset: Option<String>,
    idle_unload_secs: Option<u64>,
    allow_paired_compute_borrow: Option<bool>,
) -> Result<LlmBridgeStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let prev = llm_bridge::load_llm_config(&user_root);
    let clean_ep = if endpoint_url.trim().is_empty() {
        LlmBridgeConfig::default().endpoint_url
    } else {
        endpoint_url.trim().to_string()
    };
    let clean_model = if model.trim().is_empty() {
        "auto".to_string()
    } else {
        model.trim().to_string()
    };
    let next_provider = provider_mode
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| matches!(s.as_str(), "auto" | "managed" | "paired_p2p" | "external"))
        .unwrap_or(prev.provider_mode);
    let next_preset = selected_preset
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(prev.selected_preset);
    let next_idle = idle_unload_secs.unwrap_or(prev.idle_unload_secs).max(60);
    let next_borrow = allow_paired_compute_borrow.unwrap_or(prev.allow_paired_compute_borrow);

    let cfg = LlmBridgeConfig {
        enabled,
        provider_mode: next_provider,
        selected_preset: next_preset,
        idle_unload_secs: next_idle,
        allow_paired_compute_borrow: next_borrow,
        endpoint_url: clean_ep,
        model: clean_model,
    };
    llm_bridge::save_llm_config(&user_root, &cfg)?;
    if !cfg.enabled || cfg.provider_mode.eq_ignore_ascii_case("external") {
        state.llm_sidecar.stop_now();
    }
    Ok(llm_bridge::probe_local_llm(&archive_root, &state.llm_sidecar, &cfg).await)
}

#[tauri::command]
async fn install_local_llm_preset(
    state: State<'_, AppState>,
    preset_id: Option<String>,
) -> Result<LlmBridgeStatus, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let cfg =
        llm_bridge::install_managed_llm_preset(&archive_root, &user_root, preset_id.as_deref())
            .await?;
    Ok(llm_bridge::probe_local_llm(&archive_root, &state.llm_sidecar, &cfg).await)
}

#[tauri::command]
fn get_llm_download_progress() -> LlmDownloadProgress {
    llm_bridge::current_llm_download_progress()
}

#[tauri::command]
async fn stop_local_llm_sidecar(state: State<'_, AppState>) -> Result<LlmBridgeStatus, String> {
    state.llm_sidecar.stop_now();
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let cfg = llm_bridge::load_llm_config(&user_root);
    Ok(llm_bridge::probe_local_llm(&archive_root, &state.llm_sidecar, &cfg).await)
}

#[tauri::command]
async fn run_tier3_library_pass(
    state: State<'_, AppState>,
) -> Result<anamnesis_core::analysis::Tier3PassReport, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let mut cfg = llm_bridge::load_llm_config(&user_root);
    if !cfg.enabled {
        let has_managed = llm_bridge::find_llama_server_binary(&archive_root).is_some()
            && !llm_bridge::list_installed_ggufs(&archive_root).is_empty();
        let has_ext = !cfg.endpoint_url.trim().is_empty();
        if has_managed || (cfg.provider_mode.eq_ignore_ascii_case("external") && has_ext) {
            cfg.enabled = true;
            let _ = llm_bridge::save_llm_config(&user_root, &cfg);
        } else {
            return Err(
                "Local Tier 3 assistant is not installed yet — click Install Sidecar or connect Ollama / LM Studio first."
                    .to_string(),
            );
        }
    }
    let report =
        llm_bridge::run_tier3_library_structuring(&archive_root, &state.llm_sidecar, &cfg).await?;
    bump_library_generation_state(&state);
    spawn_background_coach_warm(
        archive_root,
        user_root,
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
    );
    Ok(report)
}

#[tauri::command]
fn review_library_concept_edge(
    state: State<'_, AppState>,
    from: String,
    to: String,
    action: String,
    force_override_native: Option<bool>,
) -> Result<LibraryAnalysis, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let updated = anamnesis_core::analysis::review_concept_edge(
        &archive_root,
        &from,
        &to,
        &action,
        force_override_native.unwrap_or(false),
    )?;
    bump_library_generation_state(&state);
    spawn_background_coach_warm(
        archive_root,
        user_root,
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
    );
    Ok(updated)
}

#[tauri::command]
fn add_custom_concept_edge(
    state: State<'_, AppState>,
    from: String,
    to: String,
    kind: Option<String>,
    evidence: Option<String>,
    force_override_native: Option<bool>,
) -> Result<LibraryAnalysis, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let updated = anamnesis_core::analysis::add_user_concept_edge(
        &archive_root,
        &from,
        &to,
        kind.as_deref().unwrap_or("prerequisite"),
        evidence.as_deref().unwrap_or(""),
        force_override_native.unwrap_or(false),
    )?;
    bump_library_generation_state(&state);
    spawn_background_coach_warm(
        archive_root,
        user_root,
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
    );
    Ok(updated)
}

#[tauri::command]
fn get_character_social_context(
    state: State<'_, AppState>,
    character_id: String,
) -> Result<Option<CharacterSocialContext>, String> {
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let world = load_loci_world(&loci_root);
    Ok(build_character_social_context(&world, &character_id))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTurnResult {
    /// `"directAnchor"` | `"communityBridge"` | `"llmBridge"` | `"openPractice"` | `"needsBridge"`
    pub kind: String,
    pub reply: Option<String>,
    pub audio_path: Option<String>,
    pub next_scene: Option<String>,
    pub score: u32,
    pub origin: String,
    pub knowledge_gap: Option<KnowledgeGap>,
    pub gap_logged: bool,
    pub engine_label: String,
}

pub(crate) fn build_learner_relevance_summary(archive_root: &Path, user_root: &Path) -> String {
    let mut lines: Vec<String> = Vec::new();
    let courses = anamnesis_core::spec::scan_courses(archive_root).unwrap_or_default();
    let mut course_labels: Vec<String> = Vec::new();
    let mut lang_isos: Vec<String> = Vec::new();
    for c in &courses {
        let clean_title = c.title.replace(['®', '™'], "").trim().to_string();
        if clean_title.is_empty() {
            continue;
        }
        let (is_lang, iso_opt) = infer_manifest_language_course(c);
        let udc = c
            .classification
            .as_ref()
            .map(|cl| cl.code.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                anamnesis_core::classification::suggest_udc_for_course(&clean_title, "")
                    .map(|h| h.code)
                    .unwrap_or_default()
            });
        if is_lang {
            if let Some(ref iso) = iso_opt {
                if !lang_isos.contains(iso) {
                    lang_isos.push(iso.clone());
                }
            }
        }
        course_labels.push(format!("{clean_title} (UDC {udc})"));
    }
    if !course_labels.is_empty() {
        lines.push(format!(
            "Active courses: {}",
            course_labels.iter().take(6).cloned().collect::<Vec<_>>().join("; ")
        ));
    }
    if !lang_isos.is_empty() {
        lines.push(format!(
            "Target language(s): {}. Stay strictly relevant to these subjects and do NOT switch to unrelated languages unless asked.",
            lang_isos.join(", ")
        ));
    }
    if let Ok(events) = load_events(user_root) {
        let mut recent_concepts: Vec<String> = Vec::new();
        for ev in events.iter().rev().take(60) {
            for eval in &ev.evaluations {
                if let Some(ref concept) = eval.concept {
                    let trimmed = concept.trim();
                    if !trimmed.is_empty()
                        && !anamnesis_core::practice::is_archiver_boilerplate_text(trimmed)
                        && !recent_concepts.iter().any(|x| x.eq_ignore_ascii_case(trimmed))
                    {
                        recent_concepts.push(trimmed.to_string());
                    }
                }
            }
            if recent_concepts.len() >= 10 {
                break;
            }
        }
        if !recent_concepts.is_empty() {
            lines.push(format!("Recent learner concepts: {}", recent_concepts.join(", ")));
        }
    }
    lines.join("\n")
}

pub(crate) async fn synthesize_dialogue_wav_base64(
    archive_root: PathBuf,
    loci_root: PathBuf,
    text: String,
    language_iso: String,
    voice_style: Option<String>,
    character_id: Option<String>,
) -> Result<(String, String, Vec<anamnesis_core::prosody::VisemeCue>, String), String> {
    let spoken = strip_prosody_stage_notes(&text);
    if spoken.trim().is_empty() {
        return Err("No text to speak.".to_string());
    }
    let norm_lang = normalize_language_iso(&language_iso);
    let hint_lang = if norm_lang.is_empty() || norm_lang == "auto" {
        "en".to_string()
    } else {
        norm_lang
    };
    let mut cands: Vec<&str> = Vec::with_capacity(4);
    if hint_lang != "en" {
        cands.push(hint_lang.as_str());
    }
    cands.push("en");
    if !cands.contains(&"de") {
        cands.push("de");
    }
    let lang = anamnesis_core::practice::detect_text_language_iso(&spoken, &cands, &hint_lang);
    let mut target_reg = onnx_runtime::normalize_voice_style(voice_style.as_deref()).unwrap_or("fem");
    let mut char_label: Option<String> = None;
    if let Some(cid) = character_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let world = load_loci_world(&loci_root);
        if let Some(ch) = world
            .characters
            .iter()
            .find(|c| c.id.eq_ignore_ascii_case(cid) || c.name.eq_ignore_ascii_case(cid))
        {
            char_label = Some(ch.name.clone());
            if voice_style.as_deref().map(str::trim).unwrap_or("").is_empty() {
                if let Some(vs) = ch.voice_spectrum {
                    target_reg = if vs < -0.15 { "masc" } else { "fem" };
                }
            }
        } else {
            char_label = Some(cid.to_string());
        }
    }

    let ar = archive_root.clone();
    let txt = spoken.clone();
    let lg = lang.clone();
    let reg = target_reg.to_string();
    let seed = char_label.clone();
    let neural_opt = tokio::task::spawn_blocking(move || {
        onnx_runtime::synthesize_neural_tts_with_curve(
            &ar,
            &txt,
            Some(&lg),
            "natural",
            Some(&reg),
            seed.as_deref(),
        )
    })
    .await
    .ok()
    .and_then(|r| r.ok())
    .flatten();

    if let Some((wav_data_url, engine_label, _)) = neural_opt {
        let raw_b64 = wav_data_url
            .strip_prefix("data:audio/wav;base64,")
            .unwrap_or(&wav_data_url)
            .to_string();
        let visemes = decode_base64(&raw_b64)
            .map(|raw| anamnesis_core::prosody::build_viseme_timeline(&raw, &spoken))
            .unwrap_or_default();
        return Ok((raw_b64, engine_label, visemes, lang));
    }

    let say_txt = spoken.clone();
    let say_lang = lang.clone();
    let say_reg = target_reg.to_string();
    let (raw_wav, engine_label) = tokio::task::spawn_blocking(move || {
        native_audio::synthesize_os_system_wav(&say_txt, &say_lang, "natural", Some(&say_reg))
    })
    .await
    .map_err(|e| format!("System voice synthesis failed: {e}"))?
    .ok_or_else(|| "No local neural or system voice is available on this device.".to_string())?;
    let visemes = anamnesis_core::prosody::build_viseme_timeline(&raw_wav, &spoken);
    Ok((encode_base64(&raw_wav), engine_label, visemes, lang))
}

pub(crate) async fn transcribe_dialogue_wav_base64(
    archive_root: PathBuf,
    wav_base64: String,
    language_iso: String,
    expected_phrases: Vec<String>,
) -> Result<SpeechTranscriptionResult, String> {
    let bytes = decode_base64(&wav_base64)?;
    let hints: Vec<String> = expected_phrases
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .take(40)
        .collect();
    let prompt_hint: Option<String> = if hints.is_empty() {
        None
    } else {
        Some(
            hints
                .iter()
                .take(24)
                .cloned()
                .collect::<Vec<_>>()
                .join(", "),
        )
    };
    let st = onnx_runtime::inspect_onnx_runtime_status(&archive_root, None);
    if !st.whisper_ready {
        return Ok(SpeechTranscriptionResult {
            transcript: String::new(),
            stt_source: "stt_unavailable".to_string(),
            engine_label: "Offline Whisper Not Installed".to_string(),
            needs_stt_install: true,
        });
    }
    let ar = archive_root.clone();
    let lang = language_iso.clone();
    let local_tx = tokio::task::spawn_blocking(move || {
        onnx_runtime::transcribe_speech_wav_bytes_with_prompt(
            &ar,
            &bytes,
            &lang,
            prompt_hint.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Local speech transcription failed: {e}"))??;
    if let Some(tx) = local_tx {
        let snapped = onnx_runtime::apply_conversation_vocab_hints(&tx, &hints);
        let tier_suffix = st
            .installed_whisper_tier
            .map(|t| format!(" ({t})"))
            .unwrap_or_default();
        return Ok(SpeechTranscriptionResult {
            transcript: snapped,
            stt_source: "whisper_local".to_string(),
            engine_label: format!("Offline Whisper{tier_suffix}"),
            needs_stt_install: false,
        });
    }
    Ok(SpeechTranscriptionResult {
        transcript: String::new(),
        stt_source: "empty_speech".to_string(),
        engine_label: "No Speech Detected".to_string(),
        needs_stt_install: false,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_conversation_turn_core(
    archive_root: PathBuf,
    user_root: PathBuf,
    loci_root: PathBuf,
    llm_sidecar: LlmSidecarHandle,
    session_id: String,
    mode: String,
    activity_id: String,
    character_id: String,
    character_summary: String,
    subject_udc: String,
    vocab_level: Option<String>,
    allowed_concepts: Vec<String>,
    current_scene_id: String,
    current_line: String,
    anchors: Vec<BeatAnchor>,
    bridges: Vec<CommunityBridgeEntry>,
    valid_scene_ids: Vec<String>,
    utterance: String,
    preferred_language: Option<String>,
) -> Result<ConversationTurnResult, String> {
    let clean_utt = utterance.trim().to_string();
    if clean_utt.is_empty() {
        return Err("Please enter or speak a reply first.".to_string());
    }
    let state_dir = user_root.join("state");
    let learner_context = build_learner_relevance_summary(&archive_root, &user_root);
    let pref_norm = preferred_language
        .as_deref()
        .map(normalize_language_iso)
        .filter(|s| !s.is_empty() && s != "auto");
    let fallback_lang = pref_norm.as_deref().unwrap_or("en");
    let response_language = pref_norm.clone().unwrap_or_else(|| {
        anamnesis_core::practice::detect_text_language_iso(
            &clean_utt,
            &["de", "es", "fr", "it", "pt", "nl", "en"],
            fallback_lang,
        )
    });

    let learner_turn = PracticeTurnRecord {
        session_id: session_id.clone(),
        timestamp: now_iso(),
        speaker: "learner".to_string(),
        text: clean_utt.clone(),
        scene_id: current_scene_id.clone(),
        origin: "user".to_string(),
    };
    let _ = append_practice_turn(&state_dir, &learner_turn);
    let recent_turns = load_practice_turns(&state_dir, &session_id);

    let world = load_loci_world(&loci_root);
    let social_ctx = build_character_social_context(&world, &character_id);
    let offscreen_arc = social_ctx
        .as_ref()
        .map(|s| s.current_offscreen_arc.clone())
        .unwrap_or_default();
    let social_relationships: Vec<String> = social_ctx
        .as_ref()
        .map(|s| {
            s.neighbors
                .iter()
                .map(|n| {
                    let bond = if n.bond.is_empty() { "" } else { &n.bond };
                    format!(
                        "{} ({}): {} | Off-screen: {}",
                        n.name, bond, n.feelings, n.current_offscreen_arc
                    )
                })
                .collect()
        })
        .unwrap_or_default();

    // 1. In Quest mode, always run Rung-1 deterministic (+ Tier 2 semantic when installed) anchor & bridge match (`0 LLM`),
    //    automatically merging any distilled Community Bridge Pack entries saved on disk.
    if mode != "open_practice" {
        let mut merged_bridges = bridges;
        if let Some(pack) =
            anamnesis_core::practice::load_community_bridge_pack(&archive_root, &activity_id)
        {
            let scene_entries: Vec<CommunityBridgeEntry> = pack
                .entries
                .into_iter()
                .filter(|e| e.scene_id == current_scene_id)
                .collect();
            if !scene_entries.is_empty() {
                merged_bridges =
                    anamnesis_core::practice::merge_bridge_entries(&merged_bridges, &scene_entries);
            }
        }
        let u_vec = onnx_embed::embed_query_opt(&archive_root, &clean_utt);
        let a_vecs = onnx_embed::embed_anchors_f32_opt(&archive_root, &anchors);
        let match_label = if u_vec.is_some() {
            "Scripted Beat Anchor (Tier 2 Semantic)"
        } else {
            "Scripted Beat Anchor (0 LLM)"
        };
        match match_utterance_to_beat(
            &clean_utt,
            u_vec.as_deref(),
            &anchors,
            a_vecs.as_deref(),
            &merged_bridges,
        ) {
            BeatMatchOutcome::DirectAnchor {
                next_scene, score, ..
            } => {
                return Ok(ConversationTurnResult {
                    kind: "directAnchor".to_string(),
                    reply: None,
                    audio_path: None,
                    next_scene: Some(next_scene),
                    score,
                    origin: "native".to_string(),
                    knowledge_gap: None,
                    gap_logged: false,
                    engine_label: match_label.to_string(),
                });
            }
            BeatMatchOutcome::CommunityBridge {
                reply,
                next_scene,
                score,
                origin,
            } => {
                let _ = append_practice_turn(
                    &state_dir,
                    &PracticeTurnRecord {
                        session_id,
                        timestamp: now_iso(),
                        speaker: character_id,
                        text: reply.clone(),
                        scene_id: current_scene_id,
                        origin: origin.clone(),
                    },
                );
                return Ok(ConversationTurnResult {
                    kind: "communityBridge".to_string(),
                    reply: Some(reply),
                    audio_path: None,
                    next_scene: Some(next_scene),
                    score,
                    origin,
                    knowledge_gap: None,
                    gap_logged: false,
                    engine_label: "Community Bridge (0 LLM)".to_string(),
                });
            }
            BeatMatchOutcome::NeedsBridge { best_score, .. } => {
                let llm_cfg = llm_bridge::load_llm_config(&user_root);
                if llm_cfg.enabled {
                    let req = BridgeTurnRequest {
                        mode: "quest_railroad".to_string(),
                        character_id: character_id.clone(),
                        character_summary,
                        allowed_concepts,
                        vocab_level,
                        current_scene_id: current_scene_id.clone(),
                        current_line,
                        anchors,
                        learner_utterance: clean_utt,
                        subject_udc,
                        offscreen_arc,
                        social_relationships,
                        recent_turns,
                        learner_context: learner_context.clone(),
                        response_language: response_language.clone(),
                    };
                    if let Ok(resp) = llm_bridge::run_bridge_turn(
                        &archive_root,
                        &llm_sidecar,
                        &llm_cfg,
                        &req,
                        &valid_scene_ids,
                    )
                    .await
                    {
                        let gap_logged = if let Some(ref gap) = resp.knowledge_gap {
                            append_creator_signal(&state_dir, gap, &activity_id).unwrap_or(false)
                        } else {
                            false
                        };
                        let _ = append_practice_turn(
                            &state_dir,
                            &PracticeTurnRecord {
                                session_id,
                                timestamp: now_iso(),
                                speaker: character_id,
                                text: resp.reply.clone(),
                                scene_id: current_scene_id,
                                origin: "tier3".to_string(),
                            },
                        );
                        return Ok(ConversationTurnResult {
                            kind: "llmBridge".to_string(),
                            reply: Some(resp.reply),
                            audio_path: None,
                            next_scene: resp.routed_next_scene,
                            score: best_score,
                            origin: "tier3".to_string(),
                            knowledge_gap: resp.knowledge_gap,
                            gap_logged,
                            engine_label: "Local LLM GM Bridge".to_string(),
                        });
                    }
                }
                return Ok(ConversationTurnResult {
                    kind: "needsBridge".to_string(),
                    reply: None,
                    audio_path: None,
                    next_scene: None,
                    score: best_score,
                    origin: "tier1".to_string(),
                    knowledge_gap: None,
                    gap_logged: false,
                    engine_label: "Needs Bridge (0 LLM)".to_string(),
                });
            }
        }
    }

    // 2. Open Practice mode: try opt-in local LLM grounded in 1-hop social context first.
    let llm_cfg = llm_bridge::load_llm_config(&user_root);
    if llm_cfg.enabled {
        let req = BridgeTurnRequest {
            mode: "open_practice".to_string(),
            character_id: character_id.clone(),
            character_summary,
            allowed_concepts,
            vocab_level,
            current_scene_id: current_scene_id.clone(),
            current_line,
            anchors: Vec::new(),
            learner_utterance: clean_utt,
            subject_udc,
            offscreen_arc,
            social_relationships,
            recent_turns,
            learner_context,
            response_language,
        };
        if let Ok(resp) = llm_bridge::run_bridge_turn(
            &archive_root,
            &llm_sidecar,
            &llm_cfg,
            &req,
            &valid_scene_ids,
        )
        .await
        {
            let gap_logged = if let Some(ref gap) = resp.knowledge_gap {
                append_creator_signal(&state_dir, gap, &activity_id).unwrap_or(false)
            } else {
                false
            };
            let _ = append_practice_turn(
                &state_dir,
                &PracticeTurnRecord {
                    session_id,
                    timestamp: now_iso(),
                    speaker: character_id,
                    text: resp.reply.clone(),
                    scene_id: current_scene_id,
                    origin: "tier3".to_string(),
                },
            );
            return Ok(ConversationTurnResult {
                kind: "openPractice".to_string(),
                reply: Some(resp.reply),
                audio_path: None,
                next_scene: None,
                score: 0,
                origin: "tier3".to_string(),
                knowledge_gap: resp.knowledge_gap,
                gap_logged,
                engine_label: "Local LLM · Grounded Open Practice".to_string(),
            });
        }
    }

    // Fallback with 0 LLM: surface a character's authored scripted line if available.
    let scripted = world
        .characters
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(&character_id))
        .and_then(|c| c.scripted_lines.first().cloned());
    if let Some(line) = scripted {
        let audio_data = line
            .audio
            .as_deref()
            .and_then(|rel| load_safe_character_audio_data_url(&loci_root, rel));
        Ok(ConversationTurnResult {
            kind: "communityBridge".to_string(),
            reply: Some(line.text),
            audio_path: audio_data,
            next_scene: None,
            score: 0,
            origin: "native".to_string(),
            knowledge_gap: None,
            gap_logged: false,
            engine_label: "Scripted Line (0 LLM)".to_string(),
        })
    } else {
        Ok(ConversationTurnResult {
            kind: "needsBridge".to_string(),
            reply: Some("Open Practice needs an optional local assistant enabled in ⚙ LLM above for unscripted replies.".to_string()),
            audio_path: None,
            next_scene: None,
            score: 0,
            origin: "tier1".to_string(),
            knowledge_gap: None,
            gap_logged: false,
            engine_label: "Local LLM Off".to_string(),
        })
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn run_conversation_turn(
    state: State<'_, AppState>,
    session_id: String,
    mode: String,
    activity_id: String,
    character_id: String,
    character_summary: String,
    subject_udc: String,
    vocab_level: Option<String>,
    allowed_concepts: Vec<String>,
    current_scene_id: String,
    current_line: String,
    anchors: Vec<BeatAnchor>,
    bridges: Vec<CommunityBridgeEntry>,
    valid_scene_ids: Vec<String>,
    utterance: String,
) -> Result<ConversationTurnResult, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let llm_sidecar = state.llm_sidecar.clone();
    run_conversation_turn_core(
        archive_root,
        user_root,
        loci_root,
        llm_sidecar,
        session_id,
        mode,
        activity_id,
        character_id,
        character_summary,
        subject_udc,
        vocab_level,
        allowed_concepts,
        current_scene_id,
        current_line,
        anchors,
        bridges,
        valid_scene_ids,
        utterance,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn finish_conversation_debrief_core(
    archive_root: PathBuf,
    user_root: PathBuf,
    llm_sidecar: LlmSidecarHandle,
    session_id: String,
    target_concepts: Vec<String>,
    flagged_gaps: Vec<String>,
    subject_udc: Option<String>,
    vocab_level: Option<String>,
) -> Result<PracticeSessionDebrief, String> {
    let turns = load_practice_turns(&user_root.join("state"), &session_id);
    let udc = subject_udc.unwrap_or_default();
    let last_learner_text = turns
        .iter()
        .rev()
        .find(|t| t.speaker.eq_ignore_ascii_case("learner") || t.speaker.eq_ignore_ascii_case("you"))
        .map(|t| t.text.clone());
    let q_vec = last_learner_text
        .as_deref()
        .and_then(|q| onnx_embed::embed_query_opt(&archive_root, q));
    let mut debrief = anamnesis_core::practice::build_practice_session_debrief_with_context(
        &archive_root,
        &session_id,
        &turns,
        &udc,
        &target_concepts,
        &flagged_gaps,
        q_vec.as_deref(),
    );
    let llm_cfg = llm_bridge::load_llm_config(&user_root);
    if llm_cfg.enabled && last_learner_text.is_some() {
        let _ = llm_bridge::enrich_session_debrief_with_llm(
            &archive_root,
            &llm_sidecar,
            &llm_cfg,
            &mut debrief,
            &turns,
            &udc,
            vocab_level.as_deref(),
        )
        .await;
    }
    Ok(debrief)
}

#[tauri::command]
async fn finish_conversation_debrief(
    state: State<'_, AppState>,
    session_id: String,
    target_concepts: Vec<String>,
    flagged_gaps: Vec<String>,
    subject_udc: Option<String>,
    vocab_level: Option<String>,
) -> Result<PracticeSessionDebrief, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let llm_sidecar = state.llm_sidecar.clone();
    finish_conversation_debrief_core(
        archive_root,
        user_root,
        llm_sidecar,
        session_id,
        target_concepts,
        flagged_gaps,
        subject_udc,
        vocab_level,
    )
    .await
}

#[tauri::command]
fn get_community_bridge_pack(
    state: State<'_, AppState>,
    activity_id: String,
) -> Result<Option<anamnesis_core::practice::CommunityBridgePack>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    Ok(anamnesis_core::practice::load_community_bridge_pack(
        &archive_root,
        &activity_id,
    ))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn promote_detour_to_community_bridge(
    state: State<'_, AppState>,
    activity_id: String,
    udc_code: Option<String>,
    scene_id: String,
    detour_intent: Option<String>,
    learner_utterance: String,
    reply: String,
    next_scene: String,
) -> Result<anamnesis_core::practice::CommunityBridgePack, String> {
    let clean_utt = learner_utterance.trim();
    let clean_reply = reply.trim();
    if clean_utt.is_empty() || clean_reply.is_empty() {
        return Err("Provide both the learner detour phrase and the in-character reply.".to_string());
    }
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let embedding_q8 = onnx_embed::embed_query_opt(&archive_root, clean_utt)
        .map(|v| anamnesis_core::practice::quantize_unit_vector_q8(&v))
        .unwrap_or_default();
    let intent = detour_intent
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| clean_utt.chars().take(80).collect());
    let entry = CommunityBridgeEntry {
        scene_id: scene_id.trim().to_string(),
        detour_intent: intent,
        sample_utterances: vec![clean_utt.to_string()],
        embedding_q8,
        reply: clean_reply.to_string(),
        next_scene: if next_scene.trim().is_empty() {
            scene_id.trim().to_string()
        } else {
            next_scene.trim().to_string()
        },
        author: "learner".to_string(),
        origin: "user".to_string(),
    };
    let pack = anamnesis_core::practice::distill_verified_bridge_entry(
        &archive_root,
        &activity_id,
        entry,
    )?;
    let _ = anamnesis_core::freenet::publish_bridge_pack_contract(
        &user_root,
        &pack,
        udc_code.as_deref().unwrap_or(""),
    );
    state.freenet.trigger_flush_async();
    state.iroh_p2p.trigger_all_friends_sync_async();
    Ok(pack)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn evaluate_open_response_feedback(
    state: State<'_, AppState>,
    course_id: Option<String>,
    subject_udc: Option<String>,
    prompt: String,
    learner_response: String,
    expected_answer: Option<String>,
    teacher_notes: Option<String>,
) -> Result<anamnesis_core::practice::OpenResponseFeedback, String> {
    if learner_response.trim().is_empty() {
        return Err("Type a response first before requesting diagnostic feedback.".to_string());
    }
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let mut udc = subject_udc.unwrap_or_default().trim().to_string();
    if udc.is_empty() {
        if let Some(cid) = course_id.as_deref().filter(|s| !s.trim().is_empty()) {
            if let Some(analysis) = anamnesis_core::analysis::load_library_analysis(&archive_root) {
                if let Some(c) = analysis.courses.iter().find(|c| c.course_id == cid) {
                    udc = c
                        .udc_assignment
                        .as_ref()
                        .map(|u| u.code.clone())
                        .unwrap_or_default();
                }
            }
        }
    }
    let clip_q = expected_answer
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&prompt);
    let q_vec = onnx_embed::embed_query_opt(&archive_root, clip_q);
    let mut feedback = anamnesis_core::practice::build_classical_open_response_feedback(
        &archive_root,
        &udc,
        &prompt,
        &learner_response,
        expected_answer.as_deref(),
        teacher_notes.as_deref(),
        q_vec.as_deref(),
    );
    let llm_cfg = llm_bridge::load_llm_config(&user_root);
    if llm_cfg.enabled {
        let _ = llm_bridge::enrich_open_response_feedback_with_llm(
            &archive_root,
            &state.llm_sidecar,
            &llm_cfg,
            &mut feedback,
            &prompt,
            &learner_response,
            expected_answer.as_deref(),
            teacher_notes.as_deref(),
            &udc,
        )
        .await;
    }
    Ok(feedback)
}

#[tauri::command]
fn preview_prosody_curve_wav(
    reference_curve: ProsodyCurve,
    base_hz: Option<f32>,
) -> Result<String, String> {
    let wav = synthesize_curve_preview_wav(&reference_curve, base_hz.unwrap_or(196.0));
    Ok(format!("data:audio/wav;base64,{}", encode_base64(&wav)))
}

#[tauri::command]
fn get_adaptive_learning_path(
    state: State<'_, AppState>,
    udc_wing: Option<String>,
) -> Result<AdaptiveLearningPath, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state
        .user_state_root
        .read()
        .map_err(|e| e.to_string())?
        .clone();
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let loci_world = load_loci_world(&loci_root);
    Ok(weave_adaptive_learning_path(
        &archive_root,
        &user_root,
        &loci_world,
        udc_wing.as_deref(),
    ))
}

#[tauri::command]
async fn get_situational_atlas(
    state: State<'_, AppState>,
    level_filter: Option<String>,
) -> Result<SituationalAtlasSnapshot, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let loci_root = state.loci_root.read().map_err(|e| e.to_string())?.clone();
    let gen = state.library_generation.load(Ordering::SeqCst);
    let caches = Arc::clone(&state.tab_caches);
    let cache_key = level_filter.as_deref().unwrap_or("").trim().to_string();
    tokio::task::spawn_blocking(move || {
        let fp = archive_freshness_fingerprint(&archive_root, &user_root, None, Some(&loci_root), gen);
        if let Ok(guard) = caches.read() {
            if let Some((cached_fp, val)) = guard.situational_atlas.get(&cache_key) {
                if *cached_fp == fp {
                    return val.clone();
                }
            }
        }
        let loci_world = load_loci_world(&loci_root);
        let val = build_situational_atlas(
            &archive_root,
            &loci_world,
            level_filter.as_deref(),
            false,
        );
        if let Ok(mut guard) = caches.write() {
            TabSnapshotCache::insert_bounded(&mut guard.situational_atlas, cache_key, fp, val.clone());
        }
        val
    })
    .await
    .map_err(|e| format!("Situational atlas worker failed: {e}"))
}

#[tauri::command]
fn check_session_pacing(samples: Vec<SessionReviewSample>) -> Result<SessionPacingAdvice, String> {
    Ok(evaluate_session_pacing(&samples))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NgramMatchResult {
    pub similarity: u32,
    pub folded_a: String,
    pub folded_b: String,
}

#[tauri::command]
fn test_char_ngram_match(a: String, b: String) -> Result<NgramMatchResult, String> {
    Ok(NgramMatchResult {
        similarity: char_ngram_similarity(&a, &b),
        folded_a: fold_unicode_for_ngrams(&a),
        folded_b: fold_unicode_for_ngrams(&b),
    })
}

#[tauri::command]
async fn install_and_run_tier2_embeddings(
    state: State<'_, AppState>,
) -> Result<anamnesis_core::analysis::Tier2PassReport, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();

    onnx_embed::fetch_and_install_embedding_model(&archive_root).await?;

    let ar_job = archive_root.clone();
    let report = tokio::task::spawn_blocking(move || {
        if anamnesis_core::analysis::load_library_analysis(&ar_job).is_none()
            || anamnesis_core::analysis::load_text_cache(&ar_job).is_none()
        {
            let _ = anamnesis_core::analysis::refresh_library_analysis(&ar_job)?;
        }
        match onnx_embed::try_run_tier2_pass(&ar_job)? {
            Some(rep) => Ok(rep),
            None => Err(
                "Embedding model files were not found after download — please retry.".to_string(),
            ),
        }
    })
    .await
    .map_err(|e| format!("Tier 2 embedding worker failed: {e}"))??;
    bump_library_generation_state(&state);
    spawn_background_coach_warm(
        archive_root,
        user_root,
        Arc::clone(&state.coach_cache),
        Arc::clone(&state.coach_warming),
    );
    Ok(report)
}

#[tauri::command]
fn search_teacher_clips(
    state: State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<LibraryClipHit>, String> {
    let archive_root = state.archive_root.read().map_err(|e| e.to_string())?;
    let q_vec = onnx_embed::embed_query_opt(&archive_root, &query);
    Ok(search_library_clips(
        &archive_root,
        &query,
        q_vec.as_deref(),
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
    let effective_voice = match voice_id.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(v) => Some(v),
        None => state
            .config
            .read()
            .ok()
            .map(|c| c.native_language.clone())
            .filter(|s| !s.is_empty()),
    };
    wait_briefly_for_active_speech_upgrade().await;
    tokio::task::spawn_blocking(move || {
        onnx_runtime::synthesize_speech_wav_data_url(
            &archive_root,
            &text,
            effective_voice.as_deref(),
        )
    })
    .await
    .map_err(|e| format!("Read-aloud synthesis failed: {}", e))?
}

#[tauri::command]
async fn get_plugin_registry(state: State<'_, AppState>) -> Result<PluginRegistrySnapshot, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    tokio::task::spawn_blocking(move || load_plugin_registry_snapshot(&root))
        .await
        .map_err(|e| format!("Plugin registry worker failed: {e}"))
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
    let res = repair_archive_issue_for_user(&root, &user_root, &staging, &fix_id);
    if res.is_ok() {
        bump_library_generation_state(&state);
    }
    res
}

#[tauri::command]
fn sweep_downloads_inbox_now(state: State<'_, AppState>) -> Result<InboxSweepReport, String> {
    let root = state.archive_root.read().map_err(|e| e.to_string())?.clone();
    let user_root = state.user_state_root.read().map_err(|e| e.to_string())?.clone();
    let (staging_cfg, native_lang, auto_disabled) = {
        let cfg = state.config.read().map_err(|e| e.to_string())?;
        (
            cfg.downloads_staging_folder.clone(),
            cfg.native_language.clone(),
            cfg.speech_auto_download_disabled,
        )
    };
    let staging = resolve_downloads_staging_root(&staging_cfg);
    let report = sweep_downloads_inbox_for_user(&staging, &root, &user_root)?;
    if report.moved_files > 0 {
        trigger_content_assessment_from_state(&state);
    } else {
        spawn_background_speech_pack_if_needed(root.clone(), native_lang, auto_disabled);
        spawn_background_coach_warm(
            root,
            user_root,
            Arc::clone(&state.coach_cache),
            Arc::clone(&state.coach_warming),
        );
    }
    Ok(report)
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
    trigger_coach_warm_from_state(&state);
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
    trigger_coach_warm_from_state(&state);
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
    trigger_coach_warm_from_state(&state);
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
    let saved = save_quiz_state(&user_root, &quiz_key, answers, submitted)?;
    drop(user_root);
    trigger_coach_warm_from_state(&state);
    Ok(saved)
}

/// Install the process-level `rustls` `ring` CryptoProvider once so `reqwest` 0.13
/// (pulled in by `iroh` with `rustls-no-provider`) builds HTTPS clients safely.
/// (`ring` is already locked in `Cargo.lock`; `aws-lc-rs` is not used offline.)
#[allow(deprecated)]
pub(crate) fn ensure_rustls_crypto_provider() {
    static INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    INIT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    ensure_rustls_crypto_provider();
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

    let quitting_explicitly = Arc::new(AtomicBool::new(false));
    let llm_sidecar =
        LlmSidecarHandle::start(Arc::clone(&user_state_arc), Arc::clone(&quitting_explicitly));
    // Connect bidirectional Rung-2 compute borrow between iroh P2P and local LLM sidecar (single-hop guarded).
    llm_sidecar.attach_iroh_p2p(iroh_p2p.clone());
    iroh_p2p.attach_compute_host(Arc::clone(&archive_arc), llm_sidecar.clone());

    let mic_recorder = Arc::new(NativeMicRecorder::default());
    // Launch the loopback-only HTTP bridge (`127.0.0.1:47291`) for Firefox Extension & Godot
    bridge_server::start_bridge_server(
        Arc::clone(&archive_arc),
        Arc::clone(&user_state_arc),
        Arc::clone(&loci_arc),
        Arc::clone(&config_arc),
        iroh_p2p.clone(),
        llm_sidecar.clone(),
        Arc::clone(&mic_recorder),
    );

    let app = tauri::Builder::default()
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
                            st.llm_sidecar.stop_now();
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .build(app)?;
                Ok(())
            })();
            let (native_lang, auto_disabled, setup_complete) = app
                .state::<AppState>()
                .config
                .read()
                .map(|c| {
                    (
                        c.native_language.clone(),
                        c.speech_auto_download_disabled,
                        c.setup_complete,
                    )
                })
                .unwrap_or_else(|_| (detect_os_native_language(), false, false));
            {
                let a_root = app
                    .state::<AppState>()
                    .archive_root
                    .read()
                    .ok()
                    .map(|g| g.clone());
                let u_root = app
                    .state::<AppState>()
                    .user_state_root
                    .read()
                    .ok()
                    .map(|g| g.clone());
                if let (Some(ar), Some(ur)) = (a_root, u_root) {
                    spawn_background_coach_warm(
                        ar.clone(),
                        ur.clone(),
                        Arc::clone(&app.state::<AppState>().coach_cache),
                        Arc::clone(&app.state::<AppState>().coach_warming),
                    );
                    spawn_background_speech_pack_if_needed(ar.clone(), native_lang, auto_disabled);
                    if setup_complete && !auto_disabled {
                        let snap = load_plugin_registry_snapshot(&ar);
                        if snap
                            .installed
                            .iter()
                            .any(|p| p.manifest.id == "org.anamnesis.runtime.onnx")
                            && !onnx_embed::is_embedding_ready(&ar)
                        {
                            spawn_background_onnx_embedding_after_speech(ar.clone());
                        }
                        if snap
                            .installed
                            .iter()
                            .any(|p| p.manifest.id == "org.anamnesis.runtime.llm")
                        {
                            spawn_background_llm_preset_if_needed(ar, ur);
                        }
                    }
                }
                media_worker::spawn_background_media_worker(
                    Arc::clone(&app.state::<AppState>().archive_root),
                    Arc::clone(&app.state::<AppState>().user_state_root),
                    app.state::<AppState>().mic_recorder.recording_flag(),
                    Arc::clone(&app.state::<AppState>().coach_cache),
                    Arc::clone(&app.state::<AppState>().coach_warming),
                    Arc::clone(&app.state::<AppState>().quitting_explicitly),
                );
            }

            // Lightweight background library & inbox watcher: detects newly added language
            // courses (whether downloaded directly by the extension, relayed from Downloads
            // staging, or dropped into `courses/` manually) and immediately starts the
            // recommended background voice model download.
            {
                let watch_archive = Arc::clone(&app.state::<AppState>().archive_root);
                let watch_user = Arc::clone(&app.state::<AppState>().user_state_root);
                let watch_cfg = Arc::clone(&app.state::<AppState>().config);
                let watch_coach_cache = Arc::clone(&app.state::<AppState>().coach_cache);
                let watch_coach_warming = Arc::clone(&app.state::<AppState>().coach_warming);
                let watch_lib_gen = Arc::clone(&app.state::<AppState>().library_generation);
                let watch_tab_caches = Arc::clone(&app.state::<AppState>().tab_caches);
                let watch_quitting = Arc::clone(&app.state::<AppState>().quitting_explicitly);
                tauri::async_runtime::spawn(async move {
                    type CourseWatchSet = std::collections::BTreeSet<(String, Option<String>)>;
                    let mut baseline: Option<(PathBuf, CourseWatchSet)> = None;
                    loop {
                        tokio::time::sleep(std::time::Duration::from_secs(6)).await;
                        if watch_quitting.load(Ordering::SeqCst) {
                            break;
                        }
                        let (ar, ur, staging_cfg, native_l, auto_dis) = match (
                            watch_archive.read().ok().map(|g| g.clone()),
                            watch_user.read().ok().map(|g| g.clone()),
                            watch_cfg.read().ok().map(|c| {
                                (
                                    c.downloads_staging_folder.clone(),
                                    c.native_language.clone(),
                                    c.speech_auto_download_disabled,
                                )
                            }),
                        ) {
                            (Some(a), Some(u), Some((s, n, d))) => (a, u, s, n, d),
                            _ => continue,
                        };
                        let prev_baseline = baseline.clone();
                        let res = tokio::task::spawn_blocking(move || {
                            let staging = resolve_downloads_staging_root(&staging_cfg);
                            if archive_uses_downloads_relay(&ar, &staging) {
                                let _ = sweep_downloads_inbox_for_user(&staging, &ar, &ur);
                            } else {
                                let _ = fold_extension_events_outbox(&staging, &ur);
                            }
                            let current: std::collections::BTreeSet<(String, Option<String>)> =
                                anamnesis_core::spec::scan_courses(&ar)
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|c| {
                                        let (_, iso) = infer_manifest_language_course(&c);
                                        (c.id, iso)
                                    })
                                    .collect();
                            let changed = match prev_baseline {
                                None => false,
                                Some((ref prev_ar, ref prev_set)) => {
                                    prev_ar != &ar
                                        || current.difference(prev_set).next().is_some()
                                }
                            };
                            (ar, ur, current, changed, native_l, auto_dis)
                        })
                        .await;
                        if let Ok((ar, ur, current, changed, native_l, auto_dis)) = res {
                            baseline = Some((ar.clone(), current));
                            if changed {
                                bump_library_generation(&watch_lib_gen, &watch_tab_caches);
                                spawn_background_speech_pack_if_needed(
                                    ar.clone(),
                                    native_l,
                                    auto_dis,
                                );
                                spawn_background_coach_warm(
                                    ar,
                                    ur,
                                    Arc::clone(&watch_coach_cache),
                                    Arc::clone(&watch_coach_warming),
                                );
                            }
                        }
                    }
                });
            }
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
                    if keep_tray && window.app_handle().tray_by_id("anamnesis-tray").is_some() {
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
            llm_sidecar,
            mic_recorder,
            coach_cache: Arc::new(RwLock::new(None)),
            coach_warming: Arc::new(AtomicBool::new(false)),
            library_generation: Arc::new(AtomicU64::new(1)),
            tab_caches: Arc::new(RwLock::new(TabSnapshotCache::default())),
            assessing_content: Arc::new(AtomicBool::new(false)),
            quitting_explicitly,
            course_downloads: Arc::new(RwLock::new(HashMap::new())),
            course_download_cancels: Arc::new(RwLock::new(HashMap::new())),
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
            get_lesson_challenge,
            get_lesson_inline_activities,
            get_lesson_media_assets,
            get_lesson_simulation_html,
            read_binary_asset_data_url,
            resolve_asset_path,
            get_loci_world,
            get_streak_summary,
            record_event,
            add_custom_flashcard,
            import_deck_file,
            import_local_course_source_cmd,
            list_curriculum_frameworks_cmd,
            build_placement_assessment_cmd,
            next_placement_stage_cmd,
            compute_placement_frontier_cmd,
            apply_placement_result_cmd,
            get_complementary_course_suggestions_cmd,
            install_curriculum_outline_cmd,
            start_full_course_download_cmd,
            get_course_download_progress_cmd,
            cancel_course_download_cmd,
            hydrate_outline_lesson_media_cmd,
            get_udc_children,
            get_beginner_decks_for_udc,
            get_concept_cartography_map,
            get_arcade_catalog,
            get_arcade_cards,
            get_deck_discovery_snapshot,
            install_open_catalog_deck,
            search_open_anki_commons,
            install_open_commons_deck,
            get_cartography_atlas_branches,
            build_practice_expedition,
            grade_expedition_typed_answer,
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
            rescue_pdf_worksheet_with_llm,
            review_rescued_worksheet_item,
            evaluate_beat_utterance,
            list_practice_scenarios,
            list_creator_signals,
            toggle_creator_signal_share,
            create_obsidian_stub_from_signal,
            sync_community_bridge_packs,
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
            install_and_run_tier2_embeddings,
            search_teacher_clips,
            get_smart_coach_snapshot,
            list_prosody_drills,
            evaluate_prosody_recording,
            evaluate_pronunciation_attempt,
            get_prosody_reference_audio,
            transcribe_conversation_audio,
            warm_native_mic,
            start_native_mic_recording,
            stop_native_mic_recording,
            release_native_mic,
            get_native_mic_live_status,
            warm_speech_runtime,
            install_local_speech_pack,
            get_speech_download_progress,
            dismiss_cloze_drill,
            polish_smart_coach_cloze_with_llm,
            get_llm_bridge_status,
            save_llm_bridge_settings,
            install_local_llm_preset,
            get_llm_download_progress,
            stop_local_llm_sidecar,
            run_tier3_library_pass,
            review_library_concept_edge,
            add_custom_concept_edge,
            get_character_social_context,
            run_conversation_turn,
            finish_conversation_debrief,
            get_community_bridge_pack,
            promote_detour_to_community_bridge,
            evaluate_open_response_feedback,
            preview_prosody_curve_wav,
            get_adaptive_learning_path,
            get_situational_atlas,
            check_session_pacing,
            test_char_ngram_match,
            resolve_lesson_captions_path,
            evaluate_pronunciation,
            synthesize_read_aloud,
            complete_onboarding_setup,
            check_for_app_update,
            download_app_update,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Anamnesis desktop application");

    app.run(|app_handle, event| match event {
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen {
            has_visible_windows: false,
            ..
        } => {
            show_and_focus_main_window(app_handle);
        }
        tauri::RunEvent::Exit => {
            let st = app_handle.state::<AppState>();
            st.quitting_explicitly.store(true, Ordering::SeqCst);
            st.llm_sidecar.stop_now();
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_test_course(archive_root: &Path, id: &str, title: &str, subject: &str, module_title: &str) {
        let dir = archive_root.join("courses").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({
            "specVersion": "1.1",
            "id": id,
            "title": title,
            "subject": subject,
            "modules": [
                {
                    "id": "m1",
                    "title": module_title,
                    "lessons": [
                        { "id": "l1", "title": "Intro" }
                    ]
                }
            ]
        });
        std::fs::write(dir.join("course.json"), manifest.to_string()).unwrap();
    }

    #[test]
    fn detects_language_courses_immediately_from_course_manifests() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_lang_detect_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(tmp.join("courses")).unwrap();

        assert_eq!(detect_library_language_courses(&tmp), (false, vec![]));

        write_test_course(&tmp, "blender-basics", "Blender 4 Fundamentals", "3D", "Modeling");
        assert_eq!(detect_library_language_courses(&tmp), (false, vec![]));

        write_test_course(&tmp, "german-foundations", "German Foundations", "", "Noun Gender");
        write_test_course(&tmp, "unlocking-german", "Unlocking German Grammar", "", "Primer");
        let (has_lang, isos) = detect_library_language_courses(&tmp);
        assert!(has_lang);
        assert_eq!(isos, vec!["de".to_string()]);

        write_test_course(&tmp, "spanish-starter", "Everyday Spanish", "", "Greetings");
        let (has_lang2, mut isos2) = detect_library_language_courses(&tmp);
        isos2.sort();
        assert!(has_lang2);
        assert_eq!(isos2, vec!["de".to_string(), "es".to_string()]);

        // Unclassified creative course title inferred from module title keyword
        write_test_course(&tmp, "atelier", "Cafe Stories", "", "Basic French Phrases");
        let (has_lang3, isos3) = detect_library_language_courses(&tmp);
        assert!(has_lang3);
        assert!(isos3.contains(&"fr".to_string()));

        // Compound course title (e.g. "SpeedyGerman Course")
        write_test_course(&tmp, "speedygerman", "SpeedyGerman Course", "", "Unit 1");
        let (has_lang4, isos4) = detect_library_language_courses(&tmp);
        assert!(has_lang4);
        assert!(isos4.contains(&"de".to_string()));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn matches_crowdanki_tree_media_paths_and_parses_raw_github_urls() {
        assert_eq!(
            parse_raw_github_url("https://raw.githubusercontent.com/owner/repo/main/decks/My%20Deck/deck.json"),
            Some((
                "owner/repo".to_string(),
                "main".to_string(),
                "decks/My Deck/deck.json".to_string()
            ))
        );
        assert_eq!(
            parse_raw_github_url("https://raw.githubusercontent.com/owner/repo/refs/heads/master/deck.json?token=abc"),
            Some((
                "owner/repo".to_string(),
                "master".to_string(),
                "deck.json".to_string()
            ))
        );
        assert_eq!(
            parse_raw_github_url("https://example.com/owner/repo/main/deck.json"),
            None
        );

        let tree = vec![
            "decks/de/deck.json".to_string(),
            "decks/de/media/flag of de.svg".to_string(),
            "media/shared_beep.mp3".to_string(),
            "decks/de/diagram.png".to_string(),
        ];
        let refs = vec![
            "flag%20of%20de.svg".to_string(),
            "shared_beep.mp3".to_string(),
            "diagram.png".to_string(),
            "deck.json".to_string(),
            "missing.png".to_string(),
        ];
        let matched = match_crowdanki_tree_media_blobs("decks/de/deck.json", &refs, &tree, 64);
        assert_eq!(
            matched,
            vec![
                ("flag of de.svg".to_string(), "decks/de/media/flag of de.svg".to_string()),
                ("shared_beep.mp3".to_string(), "media/shared_beep.mp3".to_string()),
                ("diagram.png".to_string(), "decks/de/diagram.png".to_string()),
            ]
        );

        assert_eq!(
            infer_deck_ext_from_url_and_bytes(
                "https://raw.githubusercontent.com/owner/repo/main/deck.json",
                &[0x50, 0x4B, 0x03, 0x04, 0x14, 0x00]
            ),
            "zip"
        );
    }

    #[test]
    fn onboarding_bundle_updates_llm_config_safely() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_onboarding_llm_test_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let full = apply_onboarding_bundle_llm_config(&dir, "full").unwrap();
        assert!(full.enabled);
        assert_eq!(full.selected_preset, "auto");
        assert_eq!(full.provider_mode, "auto");

        let essential = apply_onboarding_bundle_llm_config(&dir, "essential").unwrap();
        assert!(!essential.enabled);

        let bare = apply_onboarding_bundle_llm_config(&dir, "barebones").unwrap();
        assert!(!bare.enabled);

        // Preserve explicit external endpoint preference even on barebones/essential.
        let mut ext = llm_bridge::load_llm_config(&dir);
        ext.enabled = true;
        ext.provider_mode = "external".to_string();
        llm_bridge::save_llm_config(&dir, &ext).unwrap();
        let after_ess = apply_onboarding_bundle_llm_config(&dir, "essential").unwrap();
        assert!(after_ess.enabled);
        assert_eq!(after_ess.provider_mode, "external");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn freshness_fingerprint_detects_new_course_book_deck_and_generation_bump() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_fp_test_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        std::fs::create_dir_all(dir.join("courses")).unwrap();
        std::fs::create_dir_all(dir.join("books")).unwrap();
        std::fs::create_dir_all(dir.join("decks")).unwrap();

        let base = archive_freshness_fingerprint(&dir, &dir, None, None, 1);
        assert_eq!(base, archive_freshness_fingerprint(&dir, &dir, None, None, 1));

        // 1. In-app generation bump invalidates even with zero disk changes.
        let after_gen = archive_freshness_fingerprint(&dir, &dir, None, None, 2);
        assert_ne!(base, after_gen);

        // 2. Adding a new course folder + course.json invalidates immediately.
        let cdir = dir.join("courses").join("sample-course");
        std::fs::create_dir_all(&cdir).unwrap();
        std::fs::write(cdir.join("course.json"), "{}").unwrap();
        let after_course = archive_freshness_fingerprint(&dir, &dir, None, None, 2);
        assert_ne!(after_gen, after_course);

        // 3. Adding a new book file invalidates immediately.
        std::fs::write(dir.join("books").join("reader.epub"), "epub").unwrap();
        let after_book = archive_freshness_fingerprint(&dir, &dir, None, None, 2);
        assert_ne!(after_course, after_book);

        // 4. Adding a new deck file invalidates immediately.
        std::fs::write(dir.join("decks").join("vocab.deck.json"), "{}").unwrap();
        let after_deck = archive_freshness_fingerprint(&dir, &dir, None, None, 2);
        assert_ne!(after_book, after_deck);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn score_deck_candidate_rejects_mismatched_language_hint() {
        assert!(
            score_deck_candidate_name("ben_eng.apkg", Some("deu"), true) < 0,
            "Bengali deck must be rejected when searching for German (`deu`)"
        );
        assert!(
            score_deck_candidate_name("afrikaans_eng.apkg", Some("deu"), true) < 0,
            "Afrikaans deck must be rejected when searching for German (`deu`)"
        );
        assert!(
            score_deck_candidate_name("deu_eng.apkg", Some("deu"), true) > 100,
            "German deck should score strongly when searching for `deu`"
        );
    }

    #[test]
    fn score_deck_candidate_handles_bilingual_monorepos_and_single_language_repos() {
        // darigovresearch/Universal-Foreign-Language-Flashcards: de-en/, full deck > chapter, reject es-en/
        let darigov = "darigovresearch/Universal-Foreign-Language-Flashcards";
        let full_de = score_deck_candidate_name_in_repo(
            darigov,
            "de-en/Deutsch_im_Blick.apkg",
            Some("deu"),
            false,
        );
        let chap_de = score_deck_candidate_name_in_repo(
            darigov,
            "de-en/Chapter_01.apkg",
            Some("deu"),
            false,
        );
        let es_wrong = score_deck_candidate_name_in_repo(
            darigov,
            "es-en/Spanish.apkg",
            Some("deu"),
            false,
        );
        assert!(full_de > chap_de, "Full German deck ({full_de}) must outrank chapter split ({chap_de})");
        assert!(chap_de > 0, "German chapter deck must remain valid ({chap_de})");
        assert!(es_wrong < 0, "Spanish deck must be rejected for German (`deu`)");

        // Vuizur/tatoeba-to-anki: English pairs score > 200; non-English pairs & deck.json rejected
        let tatoeba = "Vuizur/tatoeba-to-anki";
        assert!(
            score_deck_candidate_name_in_repo(tatoeba, "deu_eng.apkg", Some("deu"), true) > 200,
            "deu_eng.apkg should score > 200"
        );
        assert!(
            score_deck_candidate_name_in_repo(tatoeba, "eng-deu.apkg", Some("deu"), true) > 200,
            "eng-deu.apkg should score > 200"
        );
        assert!(
            score_deck_candidate_name_in_repo(tatoeba, "ben_eng.apkg", Some("deu"), true) < 0,
            "ben_eng.apkg must be rejected for `deu`"
        );
        assert!(
            score_deck_candidate_name_in_repo(tatoeba, "deu_ben.apkg", Some("deu"), true) < 0,
            "deu_ben.apkg must be rejected for `deu`"
        );
        assert!(
            score_deck_candidate_name_in_repo(
                tatoeba,
                "Tatoeba-Deutsch-Tschechisch.apkg",
                Some("deu"),
                true,
            ) < 0,
            "Tatoeba-Deutsch-Tschechisch.apkg must be rejected for `deu`"
        );
        assert!(
            score_deck_candidate_name_in_repo(tatoeba, "deck.json", Some("deu"), false) < 0,
            "Monorepo generic deck.json must be rejected when path has no language signal"
        );

        // Single-language repo: accepts generic inner filenames under `deu`
        let patrizia = "patrizia/anki_german_a1_vocab";
        assert!(
            score_deck_candidate_name_in_repo(patrizia, "wordlist.tsv", Some("deu"), false) > 0,
            "Single-language German repo must accept wordlist.tsv"
        );
        assert!(
            score_deck_candidate_name_in_repo(patrizia, "vocab.csv", Some("deu"), false) > 0,
            "Single-language German repo must accept vocab.csv"
        );
        assert!(
            score_deck_candidate_name_in_repo(patrizia, "deck.json", Some("deu"), false) > 0,
            "Single-language German repo must accept deck.json"
        );
    }
}
