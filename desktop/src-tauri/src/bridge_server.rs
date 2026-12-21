//! `bridge_server.rs` — Local Companion HTTP Bridge (`http://127.0.0.1:47291`).
//!
//! Implements `SPEC.md` Section 4 so both the Firefox extension and the Godot games can
//! communicate seamlessly with the Desktop App over localhost:
//! - the Anamnesis Firefox Extension (live Thinkific & Google Forms streaks/grades)
//! - native Godot 4 *Loci* games (Desktop, Steam Frame, Quest via `anamnesis_sdk.gd`)
//!
//! Security: Strictly binds to `127.0.0.1` (loopback only — never exposed to LAN/internet).

use crate::llm_bridge::LlmSidecarHandle;
use crate::native_audio::NativeMicRecorder;
use crate::p2p_iroh::IrohP2pHandle;
use anamnesis_core::content::BeatAnchor;
use anamnesis_core::practice::CommunityBridgeEntry;
use anamnesis_core::config::UserConfig;
use anamnesis_core::events::{
    append_events, compute_course_progress, compute_streak_summary, load_events, now_iso,
    EventEvaluation, EventResult, EventTarget, LearningEvent,
};
use anamnesis_core::fsrs::derive_card_states;
use anamnesis_core::loci::load_loci_world;
use anamnesis_core::migrate::{
    archive_uses_downloads_relay, resolve_downloads_staging_root, sweep_downloads_inbox_for_user,
};
use anamnesis_core::network::{
    build_sync_envelope, ingest_sync_envelope, load_network_config, probe_all_transports,
    SyncEnvelope,
};
use anamnesis_core::plugins::load_plugin_registry_snapshot;
use anamnesis_core::profiles::list_registered_users;
use anamnesis_core::social::{
    build_my_profile_card, create_post, default_social_channels, derive_did_key,
    encode_invite_code, load_friends, load_or_create_identity, load_posts, send_cheer,
};
use anamnesis_core::spec::list_course_summaries;
use chrono::{Local, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use tiny_http::{Header, Method, Response, Server};

pub const BRIDGE_ADDR: &str = "127.0.0.1:47291";
pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AppendEventsRequest {
    #[serde(default)]
    events: Vec<LearningEvent>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SendCheerRequest {
    to_peer_id: String,
    #[serde(default)]
    emoji: String,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatePostRequest {
    #[serde(default)]
    channel: String,
    text: String,
    #[serde(default)]
    udc_code: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PluginTelemetryRequest {
    plugin_id: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    object_name: String,
    #[serde(default)]
    target_path: String,
    #[serde(default)]
    course_id: String,
    #[serde(default)]
    concepts: Vec<String>,
    #[serde(default)]
    duration_sec: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DialogueTurnRequest {
    session_id: String,
    #[serde(default = "default_quest_mode")]
    mode: String,
    activity_id: String,
    character_id: String,
    #[serde(default)]
    character_summary: String,
    #[serde(default)]
    subject_udc: String,
    #[serde(default)]
    vocab_level: Option<String>,
    #[serde(default)]
    allowed_concepts: Vec<String>,
    #[serde(default)]
    current_scene_id: String,
    #[serde(default)]
    current_line: String,
    #[serde(default)]
    anchors: Vec<BeatAnchor>,
    #[serde(default)]
    bridges: Vec<CommunityBridgeEntry>,
    #[serde(default)]
    valid_scene_ids: Vec<String>,
    utterance: String,
    #[serde(default)]
    synthesize_voice: bool,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    preferred_language: Option<String>,
    #[serde(default)]
    voice_style: Option<String>,
    #[serde(default)]
    nearby_characters: Vec<NearbyCharacterRef>,
    #[serde(default)]
    current_target_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct NearbyCharacterRef {
    id: String,
    name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MicStartRequest {
    #[serde(default)]
    include_preroll: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MicStopRequest {
    #[serde(default)]
    transcribe: Option<bool>,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    expected_phrases: Vec<String>,
    #[serde(default)]
    nearby_characters: Vec<NearbyCharacterRef>,
    #[serde(default)]
    current_target_id: Option<String>,
}

fn default_quest_mode() -> String {
    "quest_railroad".to_string()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DialogueDebriefRequest {
    session_id: String,
    #[serde(default)]
    target_concepts: Vec<String>,
    #[serde(default)]
    flagged_gaps: Vec<String>,
    #[serde(default)]
    subject_udc: Option<String>,
    #[serde(default)]
    vocab_level: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpeechTtsRequest {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    voice_style: Option<String>,
    #[serde(default)]
    character_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SpeechSttRequest {
    wav_base64: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    expected_phrases: Vec<String>,
}

/// Start the background loopback HTTP bridge on `127.0.0.1:47291`.
/// Non-fatal if the port is already bound by another instance.
pub fn start_bridge_server(
    archive_root: Arc<RwLock<PathBuf>>,
    user_state_root: Arc<RwLock<PathBuf>>,
    loci_root: Arc<RwLock<PathBuf>>,
    config: Arc<RwLock<UserConfig>>,
    iroh_p2p: IrohP2pHandle,
    llm_sidecar: LlmSidecarHandle,
    mic_recorder: Arc<NativeMicRecorder>,
) {
    thread::spawn(move || {
        let server = match Server::http(BRIDGE_ADDR) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("[anamnesis-bridge] Could not bind {}: {}", BRIDGE_ADDR, err);
                return;
            }
        };
        let async_rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("failed to start async runtime for bridge server"),
        );

        for request in server.incoming_requests() {
            let archive_clone = Arc::clone(&archive_root);
            let user_state_clone = Arc::clone(&user_state_root);
            let loci_clone = Arc::clone(&loci_root);
            let config_clone = Arc::clone(&config);
            let iroh_clone = iroh_p2p.clone();
            let llm_clone = llm_sidecar.clone();
            let mic_clone = Arc::clone(&mic_recorder);
            let rt_clone = Arc::clone(&async_rt);
            thread::spawn(move || {
                handle_bridge_request(
                    request,
                    archive_clone,
                    user_state_clone,
                    loci_clone,
                    config_clone,
                    iroh_clone,
                    llm_clone,
                    mic_clone,
                    rt_clone,
                );
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn handle_bridge_request(
    mut request: tiny_http::Request,
    archive_root: Arc<RwLock<PathBuf>>,
    user_state_root: Arc<RwLock<PathBuf>>,
    loci_root: Arc<RwLock<PathBuf>>,
    config: Arc<RwLock<UserConfig>>,
    iroh_p2p: IrohP2pHandle,
    llm_sidecar: LlmSidecarHandle,
    mic_recorder: Arc<NativeMicRecorder>,
    async_rt: Arc<tokio::runtime::Runtime>,
) {
            // Allow browser extension & local dev frontends to call 127.0.0.1 cleanly
            if request.method() == &Method::Options {
                let resp = cors_json_response(204, String::new());
                let _ = request.respond(resp);
                return;
            }

            let full_url = request.url().to_string();
            let mut url_parts = full_url.splitn(2, '?');
            let url = url_parts.next().unwrap_or("/").to_string();
            let query_str = url_parts.next().unwrap_or("").to_string();
            let method = request.method().clone();
            let current_archive = archive_root.read().map(|p| p.clone()).unwrap_or_default();
            let current_user_state = user_state_root
                .read()
                .map(|p| p.clone())
                .unwrap_or_else(|_| current_archive.clone());
            let current_loci = loci_root.read().map(|p| p.clone()).unwrap_or_default();
            let current_cfg = config.read().map(|c| c.clone()).unwrap_or_default();
            let staging_root = resolve_downloads_staging_root(&current_cfg.downloads_staging_folder);
            let uses_downloads_relay = archive_uses_downloads_relay(&current_archive, &staging_root);
            let active_identity = load_or_create_identity(&current_user_state).ok();
            let active_user_json = json!({
                "id": current_cfg.active_user_id,
                "displayName": active_identity.as_ref().map(|i| i.display_name.clone()).unwrap_or_else(|| "Learner".to_string()),
                "avatarEmoji": active_identity.as_ref().map(|i| i.avatar_emoji.clone()).unwrap_or_else(|| "🧭".to_string()),
            });

            let (status, body) = match (method, url.as_str()) {
                // Health check used by Firefox Extension (`PING_DESKTOP_APP`) and Godot SDK
                (Method::Get, "/api/v1/ping") => (
                    200,
                    json!({
                        "ok": true,
                        "protocolVersion": PROTOCOL_VERSION,
                        "type": "PONG",
                        "appVersion": env!("CARGO_PKG_VERSION"),
                        "archiveRoot": current_archive.to_string_lossy(),
                        "userStateRoot": current_user_state.to_string_lossy(),
                        "activeUser": active_user_json,
                        "lastMigratedAt": current_cfg.last_migrated_at,
                        "usesDownloadsRelay": uses_downloads_relay,
                        "downloadsStagingRoot": staging_root.to_string_lossy(),
                        "suggestedArchiveFolder": derive_suggested_archive_folder(&staging_root)
                    })
                    .to_string(),
                ),

                // List learner profiles sharing this course bank
                (Method::Get, "/api/v1/users") => {
                    let fallback = crate::fallback_local_state_dir(
                        &anamnesis_core::config::default_config_path(),
                    );
                    let users = list_registered_users(
                        &current_archive,
                        current_cfg.user_state_root_override.as_deref(),
                        &fallback,
                    );
                    (
                        200,
                        json!({
                            "ok": true,
                            "activeUserId": current_cfg.active_user_id,
                            "activeUser": active_user_json,
                            "users": users
                        })
                        .to_string(),
                    )
                }

                // Append LearningEvents from Firefox Extension or Godot games into active user's `events.jsonl`
                (Method::Post, "/api/v1/events") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read body" }).to_string())
                    } else {
                        match serde_json::from_str::<AppendEventsRequest>(&raw_body) {
                            Ok(payload) => match append_events(&current_user_state, &payload.events) {
                                Ok(accepted_ids) => {
                                    if !accepted_ids.is_empty() {
                                        crate::spawn_background_speech_pack_if_needed(
                                            current_archive.clone(),
                                            current_cfg.native_language.clone(),
                                            current_cfg.speech_auto_download_disabled,
                                        );
                                    }
                                    (
                                        200,
                                        json!({
                                            "ok": true,
                                            "protocolVersion": PROTOCOL_VERSION,
                                            "type": "ACK_EVENTS",
                                            "acceptedIds": accepted_ids
                                        })
                                        .to_string(),
                                    )
                                }
                                Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                            },
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                // Live unified streak & completion summary (used by Godot HUD & Extension)
                (Method::Get, "/api/v1/summary") => match load_events(&current_user_state) {
                    Ok(events) => {
                        let today = Local::now().date_naive();
                        let summary = compute_streak_summary(&events, today);
                        let cards = derive_card_states(&events, Utc::now());
                        let due_count = cards.values().filter(|c| c.is_due).count();
                        (
                            200,
                            json!({
                                "ok": true,
                                "activeUser": active_user_json,
                                "summary": summary,
                                "dueCardsCount": due_count
                            })
                            .to_string(),
                        )
                    }
                    Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                },

                // Expose human-authored Loci characters, locations & story beats to Godot
                (Method::Get, "/api/v1/loci") => {
                    let world = load_loci_world(&current_loci);
                    (200, json!({ "ok": true, "world": world }).to_string())
                }

                // Expose many-to-many situational place mappings (Grocery, Market, Picnic, etc.)
                (Method::Get, "/api/v1/situations") => {
                    let world = load_loci_world(&current_loci);
                    let atlas = anamnesis_core::situations::build_situational_atlas(
                        &current_archive,
                        &world,
                        None,
                        false,
                    );
                    (200, json!({ "ok": true, "atlas": atlas }).to_string())
                }

                // Unified snapshot for the Firefox Native Sidebar (`sidebar_action`):
                (Method::Get, "/api/v1/sidebar") => {
                    let body = build_sidebar_snapshot_json(
                        &current_archive,
                        &current_user_state,
                        &current_loci,
                        &active_user_json,
                    );
                    (200, body)
                }

                // Full on-disk course archive hydration for fresh Extension installs & disk reconciliation
                (Method::Get, "/api/v1/archive/hydrate") => {
                    let mut course_filter: Option<String> = None;
                    let mut metadata_only = false;
                    for kv in query_str.split('&').filter(|s| !s.is_empty()) {
                        if let Some(raw) = kv.strip_prefix("course=") {
                            let decoded = decode_query_component(raw);
                            if !decoded.is_empty() {
                                course_filter = Some(decoded);
                            }
                        } else if let Some(val) = kv.strip_prefix("metadataOnly=") {
                            metadata_only = val == "1" || val.eq_ignore_ascii_case("true");
                        }
                    }
                    let swept = if uses_downloads_relay {
                        sweep_downloads_inbox_for_user(
                            &staging_root,
                            &current_archive,
                            &current_user_state,
                        )
                        .map(|r| r.moved_files)
                        .unwrap_or(0)
                    } else {
                        0
                    };
                    if swept > 0 {
                        let ar_bg = current_archive.clone();
                        let ur_bg = current_user_state.clone();
                        let sidecar_bg = llm_sidecar.clone();
                        let native_bg = current_cfg.native_language.clone();
                        let auto_dis_bg = current_cfg.speech_auto_download_disabled;
                        async_rt.spawn(async move {
                            let ar_t1 = ar_bg.clone();
                            let _ = tokio::task::spawn_blocking(move || {
                                let _ = anamnesis_core::analysis::refresh_library_analysis(&ar_t1);
                                let _ = crate::onnx_embed::try_run_tier2_pass(&ar_t1);
                            })
                            .await;
                            let llm_cfg = crate::llm_bridge::load_llm_config(&ur_bg);
                            if llm_cfg.enabled {
                                let _ = crate::llm_bridge::run_tier3_library_structuring(
                                    &ar_bg,
                                    &sidecar_bg,
                                    &llm_cfg,
                                )
                                .await;
                            }
                            crate::spawn_background_speech_pack_if_needed(
                                ar_bg,
                                native_bg,
                                auto_dis_bg,
                            );
                        });
                    } else {
                        crate::spawn_background_speech_pack_if_needed(
                            current_archive.clone(),
                            current_cfg.native_language.clone(),
                            current_cfg.speech_auto_download_disabled,
                        );
                    }
                    let body = build_archive_hydrate_json_with_meta(
                        &current_archive,
                        course_filter.as_deref(),
                        metadata_only,
                        current_cfg.last_migrated_at.as_deref(),
                        uses_downloads_relay,
                        &staging_root,
                        swept,
                    );
                    (200, body)
                }

                // Sweep newly downloaded course files & events from Firefox's Downloads staging folder
                (Method::Post, "/api/v1/archive/ingest") => {
                    match sweep_downloads_inbox_for_user(
                        &staging_root,
                        &current_archive,
                        &current_user_state,
                    ) {
                        Ok(report) => {
                            if report.moved_files > 0 {
                                let ar_bg = current_archive.clone();
                                let ur_bg = current_user_state.clone();
                                let sidecar_bg = llm_sidecar.clone();
                                let native_bg = current_cfg.native_language.clone();
                                let auto_dis_bg = current_cfg.speech_auto_download_disabled;
                                async_rt.spawn(async move {
                                    let ar_t1 = ar_bg.clone();
                                    let _ = tokio::task::spawn_blocking(move || {
                                        let _ = anamnesis_core::analysis::refresh_library_analysis(&ar_t1);
                                        let _ = crate::onnx_embed::try_run_tier2_pass(&ar_t1);
                                    })
                                    .await;
                                    let llm_cfg = crate::llm_bridge::load_llm_config(&ur_bg);
                                    if llm_cfg.enabled {
                                        let _ = crate::llm_bridge::run_tier3_library_structuring(
                                            &ar_bg,
                                            &sidecar_bg,
                                            &llm_cfg,
                                        )
                                        .await;
                                    }
                                    crate::spawn_background_speech_pack_if_needed(
                                        ar_bg,
                                        native_bg,
                                        auto_dis_bg,
                                    );
                                });
                            }
                            (
                                200,
                                json!({
                                    "ok": true,
                                    "archiveRoot": report.archive_root,
                                    "stagingRoot": report.staging_root,
                                    "usesDownloadsRelay": uses_downloads_relay,
                                    "movedFiles": report.moved_files,
                                    "movedBytes": report.moved_bytes,
                                    "mergedEvents": report.merged_events,
                                    "skippedIncomplete": report.skipped_incomplete,
                                })
                                .to_string(),
                            )
                        }
                        Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                    }
                }

                // Canonical unified 2D/3D Hex Honeycomb Concept Cartography (`(hexQ, hexR)` + `materialization`)!
                (Method::Get, "/api/v1/cartography") => {
                    let snapshot = anamnesis_core::expedition::build_concept_cartography_map(
                        &current_archive,
                        &current_user_state,
                        &staging_root,
                        None,
                    );
                    (
                        200,
                        json!({
                            "ok": true,
                            "cartography": snapshot
                        })
                        .to_string(),
                    )
                }

                // Cross-ecosystem Starlight Arcade catalog + card pool for 3D Garden Cabinets!
                (Method::Get, "/api/v1/arcade") => {
                    let mut wing_filter: Option<String> = None;
                    let mut limit: usize = 36;
                    for kv in query_str.split('&').filter(|s| !s.is_empty()) {
                        if let Some(raw) = kv.strip_prefix("wing=") {
                            let decoded = decode_query_component(raw).trim().to_string();
                            if !decoded.is_empty() {
                                wing_filter = Some(decoded);
                            }
                        } else if let Some(val) = kv.strip_prefix("limit=") {
                            if let Ok(parsed) = val.parse::<usize>() {
                                limit = parsed.clamp(4, 60);
                            }
                        }
                    }
                    let catalog =
                        anamnesis_core::expedition::build_arcade_catalog(&current_user_state, true);
                    let mut cards = anamnesis_core::expedition::build_arcade_card_pool(
                        &current_archive,
                        &current_user_state,
                        wing_filter.as_deref(),
                        None,
                        None,
                        limit,
                    );
                    for card in &mut cards {
                        if let (Some(did), Some(rel)) =
                            (card.media_deck_id.clone(), card.audio_path.clone())
                        {
                            let abs = anamnesis_core::decks::resolve_deck_media_path(
                                &current_user_state,
                                &did,
                                &rel,
                            )
                            .or_else(|| {
                                anamnesis_core::decks::resolve_deck_media_path(
                                    &current_archive,
                                    &did,
                                    &rel,
                                )
                            });
                            card.audio_path = abs.map(|p| p.to_string_lossy().to_string());
                        }
                    }
                    (
                        200,
                        json!({
                            "ok": true,
                            "catalog": catalog,
                            "cards": cards
                        })
                        .to_string(),
                    )
                }

                // Live study data for Godot's 3D Library Course Screens & Hex Flashcard Totems!
                (Method::Get, "/api/v1/practice") => {
                    let cards =
                        crate::collect_practice_cards(&current_archive, &current_user_state)
                            .unwrap_or_default();
                    let events = load_events(&current_user_state).unwrap_or_default();
                    let courses: Vec<Value> = list_course_summaries(&current_archive)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|course| {
                            let progress = compute_course_progress(&events, &course.id);
                            let udc_code = course
                                .classification
                                .as_ref()
                                .map(|c| c.code.clone())
                                .unwrap_or_default();
                            let udc_label = course
                                .classification
                                .as_ref()
                                .map(|c| c.label.clone())
                                .unwrap_or_default();
                            json!({
                                "id": course.id,
                                "title": course.title,
                                "udcCode": udc_code,
                                "udcLabel": udc_label,
                                "modulesCount": course.modules_count,
                                "lessonsCount": course.lessons_count,
                                "completedLessons": progress.completed_lessons.len(),
                            })
                        })
                        .collect();
                    (
                        200,
                        json!({
                            "ok": true,
                            "courses": courses,
                            "cards": cards.into_iter().take(48).collect::<Vec<_>>()
                        })
                        .to_string(),
                    )
                }

                // Read-only shareable learner card + invite code (used by Level 1 P2P & QR)
                (Method::Get, "/api/v1/social/profile") => {
                    match load_or_create_identity(&current_user_state)
                        .and_then(|id| build_my_profile_card(&current_user_state, &id))
                    {
                        Ok(card) => {
                            let invite_code = encode_invite_code(&card).unwrap_or_default();
                            (
                                200,
                                json!({
                                    "ok": true,
                                    "profile": card,
                                    "inviteCode": invite_code
                                })
                                .to_string(),
                            )
                        }
                        Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                    }
                }

                // Level 1 Direct P2P Sync: accept a peer's `SyncEnvelope` and return ours
                (Method::Post, "/api/v1/social/sync") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read sync body" }).to_string())
                    } else {
                        match serde_json::from_str::<SyncEnvelope>(&raw_body) {
                            Ok(incoming) => {
                                let sender_id = incoming.profile.peer_id.clone();
                                match ingest_sync_envelope(&current_user_state, &incoming, "p2p") {
                                    Ok(received_cheers) => match build_sync_envelope(&current_user_state, Some(&sender_id)) {
                                        Ok(reply_env) => (
                                            200,
                                            json!({
                                                "ok": true,
                                                "receivedCheers": received_cheers,
                                                "envelope": reply_env
                                            })
                                            .to_string(),
                                        ),
                                        Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                                    },
                                    Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                                }
                            }
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid sync envelope: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                // Unified Public Study Feed & Neighborhood Channels (used by 3D Loci Holo-Tablet!)
                (Method::Get, "/api/v1/social/posts") => {
                    let channel_param: Option<String> = query_str
                        .split('&')
                        .find_map(|kv| kv.strip_prefix("channel="))
                        .map(|raw| raw.replace("%23", "#").replace("%20", " "));
                    match load_or_create_identity(&current_user_state) {
                        Ok(identity) => {
                            let did_key = derive_did_key(&identity);
                            let posts = load_posts(&current_user_state, channel_param.as_deref())
                                .unwrap_or_default();
                            (
                                200,
                                json!({
                                    "ok": true,
                                    "identity": identity,
                                    "didKey": did_key,
                                    "channels": default_social_channels(),
                                    "posts": posts
                                })
                                .to_string(),
                            )
                        }
                        Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                    }
                }

                // Publish a Public Post or Neighborhood Channel message directly from 3D Loci!
                (Method::Post, "/api/v1/social/posts") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read post body" }).to_string())
                    } else {
                        match serde_json::from_str::<CreatePostRequest>(&raw_body) {
                            Ok(payload) => match create_post(
                                &current_user_state,
                                &payload.channel,
                                &payload.text,
                                &payload.udc_code,
                            ) {
                                Ok(post) => (200, json!({ "ok": true, "post": post }).to_string()),
                                Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                            },
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid post JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                // One-click Cheer endpoint called from the Firefox Native Sidebar & 3D Loci
                (Method::Post, "/api/v1/social/cheer") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read cheer body" }).to_string())
                    } else {
                        match serde_json::from_str::<SendCheerRequest>(&raw_body) {
                            Ok(payload) => match send_cheer(
                                &current_user_state,
                                payload.to_peer_id.trim(),
                                &payload.emoji,
                                &payload.message,
                            ) {
                                Ok(cheer) => {
                                    // Deliver immediately over encrypted `iroh` P2P if friend has a ticket
                                    if let Ok(friends) = load_friends(&current_user_state) {
                                        if let Some(f) = friends.into_iter().find(|x| x.peer_id == payload.to_peer_id.trim()) {
                                            if !f.iroh_node_id.trim().is_empty() {
                                                iroh_p2p.trigger_friend_sync_async(
                                                    f.iroh_node_id,
                                                    f.iroh_relay_url,
                                                    f.peer_id,
                                                );
                                            }
                                        }
                                    }
                                    (200, json!({ "ok": true, "cheer": cheer }).to_string())
                                }
                                Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                            },
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid cheer JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                // Expose installed & available on-demand tool plugins (`SPEC.md` Section 9)
                (Method::Get, "/api/v1/plugins") => {
                    let registry = load_plugin_registry_snapshot(&current_archive);
                    (
                        200,
                        json!({
                            "ok": true,
                            "registry": registry
                        })
                        .to_string(),
                    )
                }

                // Unified Open-Source Ecosystem Account & Cross-App Project Handoff Graph (`SPEC.md` 9.4)
                (Method::Get, "/api/v1/ecosystem/handoff") => {
                    let registry = load_plugin_registry_snapshot(&current_archive);
                    let did_key = active_identity
                        .as_ref()
                        .map(derive_did_key)
                        .unwrap_or_default();
                    let handoffs: Vec<Value> = registry
                        .catalog
                        .iter()
                        .filter(|item| !item.manifest.handoff_targets.is_empty())
                        .map(|item| {
                            json!({
                                "from": item.manifest.id,
                                "name": item.manifest.name,
                                "installed": item.installed,
                                "vrStrategy": item.manifest.vr_strategy,
                                "formats": item.manifest.handoff_formats,
                                "targets": item.manifest.handoff_targets,
                            })
                        })
                        .collect();
                    (
                        200,
                        json!({
                            "ok": true,
                            "activeUser": active_user_json,
                            "didKey": did_key,
                            "archiveRoot": current_archive.to_string_lossy(),
                            "userStateRoot": current_user_state.to_string_lossy(),
                            "installedPluginIds": registry.installed.iter().map(|r| r.manifest.id.clone()).collect::<Vec<_>>(),
                            "handoffs": handoffs,
                        })
                        .to_string(),
                    )
                }

                // Receive companion telemetry from external open-source tools (Blender, FreeCAD, Krita, VSCodium)
                (Method::Post, "/api/v1/plugins/telemetry") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read telemetry body" }).to_string())
                    } else {
                        match serde_json::from_str::<PluginTelemetryRequest>(&raw_body) {
                            Ok(payload) => {
                                let clean_plugin = payload.plugin_id.trim().to_string();
                                let action = if payload.action.trim().is_empty() {
                                    "practice".to_string()
                                } else {
                                    payload.action.trim().to_string()
                                };
                                let obj_name = if payload.object_name.trim().is_empty() {
                                    action.clone()
                                } else {
                                    payload.object_name.trim().to_string()
                                };
                                let course_id = if payload.course_id.trim().is_empty() {
                                    clean_plugin.clone()
                                } else {
                                    payload.course_id.trim().to_string()
                                };
                                let evaluations: Vec<EventEvaluation> = payload
                                    .concepts
                                    .into_iter()
                                    .map(|c| EventEvaluation {
                                        concept: Some(c),
                                        item_id: Some(obj_name.clone()),
                                        outcome: "correct".to_string(),
                                        fsrs_rating: None,
                                    })
                                    .collect();
                                let ev = LearningEvent {
                                    id: format!(
                                        "evt_plugin_{}",
                                        Utc::now().timestamp_nanos_opt().unwrap_or(0)
                                    ),
                                    timestamp: now_iso(),
                                    client: clean_plugin.clone(),
                                    verb: "practiced".to_string(),
                                    modality: "spatial".to_string(),
                                    target: EventTarget {
                                        course_id: Some(course_id),
                                        lesson_id: Some(action.clone()),
                                        item_id: Some(obj_name.clone()),
                                        platform: Some(clean_plugin),
                                        title: Some(obj_name),
                                        url: if payload.target_path.trim().is_empty() {
                                            None
                                        } else {
                                            Some(payload.target_path.trim().to_string())
                                        },
                                    },
                                    evaluations,
                                    result: EventResult {
                                        duration_sec: payload.duration_sec,
                                        progress: Some(1.0),
                                        ..EventResult::default()
                                    },
                                    dedupe_key: None,
                                };
                                match append_events(&current_user_state, &[ev]) {
                                    Ok(accepted) => (
                                        200,
                                        json!({
                                            "ok": true,
                                            "acceptedIds": accepted
                                        })
                                        .to_string(),
                                    ),
                                    Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                                }
                            }
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid telemetry JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                // 3D World of Loci Live NPC Dialogue & Speech Bridge
                (Method::Get, "/api/v1/dialogue/scenarios") => {
                    let scenarios = crate::collect_all_practice_scenarios(
                        &current_archive,
                        &current_loci,
                        &current_user_state,
                        &current_cfg.native_language,
                    );
                    let llm_cfg = crate::llm_bridge::load_llm_config(&current_user_state);
                    (
                        200,
                        json!({
                            "ok": true,
                            "scenarios": scenarios,
                            "llmEnabled": llm_cfg.enabled,
                            "nativeLanguage": current_cfg.native_language
                        })
                        .to_string(),
                    )
                }

                (Method::Post, "/api/v1/dialogue/turn") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read dialogue turn body" }).to_string())
                    } else {
                        match serde_json::from_str::<DialogueTurnRequest>(&raw_body) {
                            Ok(payload) => {
                                let want_tts = payload.synthesize_voice;
                                let pref_lang = payload.preferred_language.clone();
                                let raw_hint_lang = pref_lang
                                    .clone()
                                    .or_else(|| payload.language.clone())
                                    .unwrap_or_else(|| "auto".to_string());
                                let tts_style = payload.voice_style.clone();
                                let nearby_pairs: Vec<(String, String)> = payload
                                    .nearby_characters
                                    .iter()
                                    .map(|c| (c.id.clone(), c.name.clone()))
                                    .collect();
                                let cur_target = payload
                                    .current_target_id
                                    .as_deref()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or(&payload.character_id);
                                let addressed_char_id = if nearby_pairs.is_empty() {
                                    payload.character_id.clone()
                                } else {
                                    anamnesis_core::practice::resolve_addressed_character(
                                        &payload.utterance,
                                        &nearby_pairs,
                                        cur_target,
                                    )
                                };
                                let detected_utt_lang = anamnesis_core::practice::detect_text_language_iso(
                                    &payload.utterance,
                                    &["de", "es", "fr", "it", "pt", "nl", "en"],
                                    if raw_hint_lang == "auto" {
                                        &current_cfg.native_language
                                    } else {
                                        &raw_hint_lang
                                    },
                                );
                                let tts_char_id = addressed_char_id.clone();
                                let turn_res = async_rt.block_on(crate::run_conversation_turn_core(
                                    current_archive.clone(),
                                    current_user_state.clone(),
                                    current_loci.clone(),
                                    llm_sidecar.clone(),
                                    payload.session_id,
                                    payload.mode,
                                    payload.activity_id,
                                    addressed_char_id.clone(),
                                    payload.character_summary,
                                    payload.subject_udc,
                                    payload.vocab_level,
                                    payload.allowed_concepts,
                                    payload.current_scene_id,
                                    payload.current_line,
                                    payload.anchors,
                                    payload.bridges,
                                    payload.valid_scene_ids,
                                    payload.utterance,
                                    pref_lang,
                                ));
                                match turn_res {
                                    Ok(turn) => {
                                        let mut tts_b64 = String::new();
                                        let mut tts_engine = String::new();
                                        let mut visemes = Vec::new();
                                        let mut tts_lang = detected_utt_lang.clone();
                                        if want_tts {
                                            if let Some(ref reply_txt) = turn.reply {
                                                if !reply_txt.trim().is_empty() {
                                                    if let Ok((b64, eng, vis, dl)) = async_rt.block_on(
                                                        crate::synthesize_dialogue_wav_base64(
                                                            current_archive.clone(),
                                                            current_loci.clone(),
                                                            reply_txt.clone(),
                                                            raw_hint_lang,
                                                            tts_style,
                                                            Some(tts_char_id),
                                                        ),
                                                    ) {
                                                        tts_b64 = b64;
                                                        tts_engine = eng;
                                                        visemes = vis;
                                                        tts_lang = dl;
                                                    }
                                                }
                                            }
                                        }
                                        (
                                            200,
                                            json!({
                                                "ok": true,
                                                "turn": turn,
                                                "ttsAudioBase64": tts_b64,
                                                "ttsEngine": tts_engine,
                                                "visemes": visemes,
                                                "language": tts_lang,
                                                "detectedLanguage": detected_utt_lang,
                                                "addressedCharacterId": addressed_char_id
                                            })
                                            .to_string(),
                                        )
                                    }
                                    Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                                }
                            }
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid dialogue turn JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                (Method::Post, "/api/v1/dialogue/debrief") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read debrief body" }).to_string())
                    } else {
                        match serde_json::from_str::<DialogueDebriefRequest>(&raw_body) {
                            Ok(payload) => match async_rt.block_on(crate::finish_conversation_debrief_core(
                                current_archive.clone(),
                                current_user_state.clone(),
                                llm_sidecar.clone(),
                                payload.session_id,
                                payload.target_concepts,
                                payload.flagged_gaps,
                                payload.subject_udc,
                                payload.vocab_level,
                            )) {
                                Ok(debrief) => (200, json!({ "ok": true, "debrief": debrief }).to_string()),
                                Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                            },
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid debrief JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                (Method::Post, "/api/v1/speech/tts") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read TTS body" }).to_string())
                    } else {
                        match serde_json::from_str::<SpeechTtsRequest>(&raw_body) {
                            Ok(payload) => {
                                let lang = payload
                                    .language
                                    .unwrap_or_else(|| current_cfg.native_language.clone());
                                match async_rt.block_on(crate::synthesize_dialogue_wav_base64(
                                    current_archive.clone(),
                                    current_loci.clone(),
                                    payload.text,
                                    lang,
                                    payload.voice_style,
                                    payload.character_id,
                                )) {
                                    Ok((audio_b64, engine, visemes, detected_lang)) => (
                                        200,
                                        json!({
                                            "ok": true,
                                            "audioBase64": audio_b64,
                                            "engine": engine,
                                            "visemes": visemes,
                                            "language": detected_lang
                                        })
                                        .to_string(),
                                    ),
                                    Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                                }
                            }
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid TTS JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                (Method::Post, "/api/v1/speech/stt") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read STT body" }).to_string())
                    } else {
                        match serde_json::from_str::<SpeechSttRequest>(&raw_body) {
                            Ok(payload) => {
                                let lang = payload
                                    .language
                                    .unwrap_or_else(|| current_cfg.native_language.clone());
                                match async_rt.block_on(crate::transcribe_dialogue_wav_base64(
                                    current_archive.clone(),
                                    payload.wav_base64,
                                    lang,
                                    payload.expected_phrases,
                                )) {
                                    Ok(res) => (
                                        200,
                                        json!({
                                            "ok": true,
                                            "transcript": res.transcript,
                                            "sttSource": res.stt_source,
                                            "engine": res.engine_label,
                                            "needsSttInstall": res.needs_stt_install
                                        })
                                        .to_string(),
                                    ),
                                    Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                                }
                            }
                            Err(err) => (
                                400,
                                json!({ "ok": false, "error": format!("Invalid STT JSON: {}", err) })
                                    .to_string(),
                            ),
                        }
                    }
                }

                (Method::Post, "/api/v1/speech/mic/start") => {
                    let mut raw_body = String::new();
                    let _ = request.as_reader().read_to_string(&mut raw_body);
                    let req: MicStartRequest = serde_json::from_str(&raw_body).unwrap_or_default();
                    let _ = mic_recorder.warm();
                    match mic_recorder.start(req.include_preroll.unwrap_or(true)) {
                        Ok(()) => (200, json!({ "ok": true, "recording": true }).to_string()),
                        Err(err) => (500, json!({ "ok": false, "error": err }).to_string()),
                    }
                }

                (Method::Get, "/api/v1/speech/mic/status") => {
                    let st = mic_recorder.live_status();
                    (
                        200,
                        json!({
                            "ok": true,
                            "status": st
                        })
                        .to_string(),
                    )
                }

                (Method::Post, "/api/v1/speech/mic/stop") => {
                    let mut raw_body = String::new();
                    let _ = request.as_reader().read_to_string(&mut raw_body);
                    let payload: MicStopRequest =
                        serde_json::from_str(&raw_body).unwrap_or_default();
                    if payload.transcribe == Some(false) {
                        let _ = mic_recorder.stop();
                        (200, json!({ "ok": true, "cancelled": true }).to_string())
                    } else {
                        match mic_recorder.stop() {
                            Ok(clip) => {
                                let req_lang = payload
                                    .language
                                    .clone()
                                    .filter(|s| !s.trim().is_empty() && !s.eq_ignore_ascii_case("auto"))
                                    .unwrap_or_else(|| "auto".to_string());
                                match async_rt.block_on(crate::transcribe_dialogue_wav_base64(
                                    current_archive.clone(),
                                    clip.wav_base64,
                                    req_lang.clone(),
                                    payload.expected_phrases,
                                )) {
                                    Ok(res) => {
                                        let detected_lang =
                                            anamnesis_core::practice::detect_text_language_iso(
                                                &res.transcript,
                                                &["de", "es", "fr", "it", "pt", "nl", "en"],
                                                if req_lang == "auto" {
                                                    &current_cfg.native_language
                                                } else {
                                                    &req_lang
                                                },
                                            );
                                        let nearby_pairs: Vec<(String, String)> = payload
                                            .nearby_characters
                                            .iter()
                                            .map(|c| (c.id.clone(), c.name.clone()))
                                            .collect();
                                        let cur_target =
                                            payload.current_target_id.as_deref().unwrap_or("");
                                        let addressed = if nearby_pairs.is_empty() {
                                            cur_target.to_string()
                                        } else {
                                            anamnesis_core::practice::resolve_addressed_character(
                                                &res.transcript,
                                                &nearby_pairs,
                                                cur_target,
                                            )
                                        };
                                        (
                                            200,
                                            json!({
                                                "ok": true,
                                                "transcript": res.transcript,
                                                "sttSource": res.stt_source,
                                                "engine": res.engine_label,
                                                "needsSttInstall": res.needs_stt_install,
                                                "detectedLanguage": detected_lang,
                                                "addressedCharacterId": addressed,
                                                "durationSec": clip.duration_sec
                                            })
                                            .to_string(),
                                        )
                                    }
                                    Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                                }
                            }
                            Err(err) => (400, json!({ "ok": false, "error": err }).to_string()),
                        }
                    }
                }

                _ => (
                    404,
                    json!({ "ok": false, "error": "Unknown Anamnesis bridge endpoint" }).to_string(),
                ),
            };

            let _ = request.respond(cors_json_response(status, body));
}

/// Read optional `<archive_root>/state/friends.json` for sidebar accountability cards.
/// Designed to stay transport-agnostic so Level 1 P2P & Level 2 Freenet sync can populate
/// this file directly without changing the sidebar schema.
fn load_friends_json(archive_root: &Path) -> Vec<Value> {
    let friends_path = archive_root.join("state").join("friends.json");
    let raw = match fs::read_to_string(&friends_path) {
        Ok(text) => text,
        Err(_) => return Vec::new(),
    };
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Array(arr)) => arr,
        Ok(Value::Object(map)) => map
            .get("friends")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Build the unified JSON payload served by `GET /api/v1/sidebar`.
fn build_sidebar_snapshot_json(
    archive_root: &Path,
    user_state_root: &Path,
    loci_root: &Path,
    active_user_json: &Value,
) -> String {
    let events = load_events(user_state_root).unwrap_or_default();
    let today = Local::now().date_naive();
    let summary = compute_streak_summary(&events, today);
    let card_states = derive_card_states(&events, Utc::now());
    let due_cards_count = card_states.values().filter(|c| c.is_due).count();
    let total_cards_count = card_states.len();

    // Enrich each archived course with its live completion count & UDC code for the active learner
    let courses: Vec<Value> = list_course_summaries(archive_root)
        .unwrap_or_default()
        .into_iter()
        .map(|course| {
            let progress = compute_course_progress(&events, &course.id);
            let udc_code = course
                .classification
                .as_ref()
                .map(|c| c.code.clone())
                .unwrap_or_default();
            json!({
                "id": course.id,
                "title": course.title,
                "udcCode": udc_code,
                "modulesCount": course.modules_count,
                "lessonsCount": course.lessons_count,
                "completedLessons": progress.completed_lessons.len(),
                "source": "desktop"
            })
        })
        .collect();

    let friends = load_friends_json(user_state_root);
    let net_cfg = load_network_config(user_state_root);
    let transports = probe_all_transports(&net_cfg);
    let world = load_loci_world(loci_root);
    let companion = world.characters.first().map(|ch| {
        json!({
            "id": ch.id,
            "name": ch.name,
            "role": ch.role
        })
    });

    json!({
        "ok": true,
        "protocolVersion": PROTOCOL_VERSION,
        "appVersion": env!("CARGO_PKG_VERSION"),
        "archiveRoot": archive_root.to_string_lossy(),
        "userStateRoot": user_state_root.to_string_lossy(),
        "activeUser": active_user_json,
        "summary": summary,
        "dueCardsCount": due_cards_count,
        "totalCardsCount": total_cards_count,
        "courses": courses,
        "friends": friends,
        "transports": transports,
        "companion": companion
    })
    .to_string()
}

fn cors_json_response(status: u16, body: String) -> Response<std::io::Cursor<Vec<u8>>> {
    let mut resp = Response::from_string(body).with_status_code(status);
    let headers = [
        ("Content-Type", "application/json; charset=utf-8"),
        ("Access-Control-Allow-Origin", "*"),
        ("Access-Control-Allow-Methods", "GET, POST, OPTIONS"),
        ("Access-Control-Allow-Headers", "Content-Type"),
    ];
    for (k, v) in headers {
        if let Ok(h) = Header::from_bytes(k.as_bytes(), v.as_bytes()) {
            resp.add_header(h);
        }
    }
    resp
}

const MIN_VALID_VIDEO_BYTES: u64 = 100 * 1024;
const MAX_HYDRATE_TEXT_BYTES: u64 = 4 * 1024 * 1024;

fn decode_query_component(raw: &str) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (
                    (bytes[i + 1] as char).to_digit(16),
                    (bytes[i + 2] as char).to_digit(16),
                ) {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).trim().to_string()
}

fn derive_suggested_archive_folder(archive_root: &Path) -> String {
    let norm = archive_root.to_string_lossy().replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    if let Some(idx) = lower.rfind("/downloads/") {
        let sub = norm[idx + "/downloads/".len()..].trim_matches('/');
        if !sub.is_empty() && !sub.contains("..") {
            return sub.to_string();
        }
    }
    "Anamnesis".to_string()
}

fn is_video_extension(rel_lower: &str) -> bool {
    rel_lower.ends_with(".mp4") || rel_lower.ends_with(".m4v") || rel_lower.ends_with(".webm")
}

fn is_quiz_json_rel(rel_lower: &str) -> bool {
    rel_lower == "quiz.json"
        || rel_lower.ends_with("/quiz.json")
        || rel_lower.ends_with(".quiz.json")
}

fn summarize_quiz_json(quiz: &Value) -> Value {
    let meta = quiz.get("meta");
    let title = meta
        .and_then(|m| m.get("title"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let source_platform = meta
        .and_then(|m| m.get("sourcePlatform"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let source_url = meta
        .and_then(|m| m.get("sourceUrl"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let meta_graded = meta
        .and_then(|m| m.get("graded"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let questions = quiz
        .get("questions")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);

    let mut total_gradable: usize = 0;
    let mut known_answers: usize = 0;
    for q in questions {
        let qtype = q.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if qtype == "context" {
            continue;
        }
        total_gradable += 1;
        let has_direct_correct = q
            .get("correct")
            .and_then(|v| v.as_array())
            .map(|a| !a.is_empty())
            .unwrap_or(false);
        let has_grid_correct = q
            .get("rows")
            .and_then(|v| v.as_array())
            .map(|rows| {
                rows.iter().any(|r| {
                    r.get("correct")
                        .and_then(|c| c.as_array())
                        .map(|a| !a.is_empty())
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false);
        if has_direct_correct || has_grid_correct {
            known_answers += 1;
        }
    }

    let graded = meta_graded || known_answers > 0;
    json!({
        "title": title,
        "sourcePlatform": source_platform,
        "sourceUrl": source_url,
        "graded": graded,
        "questionCount": questions.len(),
        "knownAnswers": known_answers,
        "totalGradable": total_gradable,
    })
}

fn walk_course_directory(
    course_dir: &Path,
    rel_prefix: &str,
    metadata_only: bool,
    disk_files: &mut Vec<Value>,
    part_files: &mut Vec<String>,
    text_files: &mut Vec<Value>,
    quiz_summaries: &mut serde_json::Map<String, Value>,
) {
    let entries = match fs::read_dir(course_dir) {
        Ok(rd) => rd,
        Err(_) => return,
    };
    let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|x| x.path())).collect();
    children.sort();

    for path in children {
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.is_empty()
            || name.starts_with("._")
            || name == ".DS_Store"
            || name.eq_ignore_ascii_case("Thumbs.db")
        {
            continue;
        }
        let rel = if rel_prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}/{}", rel_prefix, name)
        };
        if meta.is_dir() {
            walk_course_directory(
                &path,
                &rel,
                metadata_only,
                disk_files,
                part_files,
                text_files,
                quiz_summaries,
            );
            continue;
        }
        if !meta.is_file() {
            continue;
        }

        let rel_lower = rel.to_ascii_lowercase();
        if rel_lower.ends_with(".part") {
            part_files.push(rel);
            continue;
        }

        let size = meta.len();
        let valid = if is_video_extension(&rel_lower) {
            size >= MIN_VALID_VIDEO_BYTES
        } else {
            size > 0
        };

        disk_files.push(json!({
            "path": rel,
            "size": size,
            "valid": valid,
        }));

        if is_quiz_json_rel(&rel_lower) && size <= MAX_HYDRATE_TEXT_BYTES {
            if let Ok(text) = fs::read_to_string(&path) {
                if let Ok(parsed_quiz) = serde_json::from_str::<Value>(&text) {
                    quiz_summaries.insert(rel.clone(), summarize_quiz_json(&parsed_quiz));
                    if !metadata_only {
                        text_files.push(json!({
                            "path": rel,
                            "mime": "application/json;charset=utf-8",
                            "content": text,
                        }));
                    }
                }
            }
        } else if !metadata_only && size <= MAX_HYDRATE_TEXT_BYTES {
            if rel_lower == "lesson.md" || rel_lower.ends_with("/lesson.md") {
                if let Ok(text) = fs::read_to_string(&path) {
                    text_files.push(json!({
                        "path": rel,
                        "mime": "text/markdown;charset=utf-8",
                        "content": text,
                    }));
                }
            } else if rel_lower.ends_with(".vtt") {
                if let Ok(text) = fs::read_to_string(&path) {
                    text_files.push(json!({
                        "path": rel,
                        "mime": "text/vtt;charset=utf-8",
                        "content": text,
                    }));
                }
            }
        }
    }
}

/// Build full disk archive hydration payload for `GET /api/v1/archive/hydrate`.
#[allow(dead_code)]
pub fn build_archive_hydrate_json(
    archive_root: &Path,
    course_filter: Option<&str>,
    metadata_only: bool,
) -> String {
    let staging_fallback = archive_root.to_path_buf();
    build_archive_hydrate_json_with_meta(
        archive_root,
        course_filter,
        metadata_only,
        None,
        false,
        &staging_fallback,
        0,
    )
}

pub fn build_archive_hydrate_json_with_meta(
    archive_root: &Path,
    course_filter: Option<&str>,
    metadata_only: bool,
    last_migrated_at: Option<&str>,
    uses_downloads_relay: bool,
    downloads_staging_root: &Path,
    swept_from_inbox_count: usize,
) -> String {
    let suggested_folder = derive_suggested_archive_folder(downloads_staging_root);
    let courses_dir = archive_root.join("courses");
    let mut courses: Vec<Value> = Vec::new();

    if let Ok(entries) = fs::read_dir(&courses_dir) {
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();

        for dir in dirs {
            let dir_name = dir
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let manifest_path = dir.join("course.json");
            let manifest_raw = match fs::read_to_string(&manifest_path) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let manifest: Value = match serde_json::from_str::<Value>(&manifest_raw) {
                Ok(v) if v.is_object() => v,
                _ => continue,
            };
            let manifest_id = manifest
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&dir_name)
                .to_string();

            if let Some(filter) = course_filter {
                if !dir_name.eq_ignore_ascii_case(filter)
                    && !manifest_id.eq_ignore_ascii_case(filter)
                {
                    continue;
                }
            }

            let mut disk_files: Vec<Value> = Vec::new();
            let mut part_files: Vec<String> = Vec::new();
            let mut text_files: Vec<Value> = Vec::new();
            let mut quiz_summaries = serde_json::Map::new();

            walk_course_directory(
                &dir,
                "",
                metadata_only,
                &mut disk_files,
                &mut part_files,
                &mut text_files,
                &mut quiz_summaries,
            );

            courses.push(json!({
                "id": manifest_id,
                "dirName": dir_name,
                "manifest": manifest,
                "diskFiles": disk_files,
                "partFiles": part_files,
                "textFiles": text_files,
                "quizSummaries": Value::Object(quiz_summaries),
            }));
        }
    }

    json!({
        "ok": true,
        "protocolVersion": PROTOCOL_VERSION,
        "archiveRoot": archive_root.to_string_lossy(),
        "suggestedArchiveFolder": suggested_folder,
        "lastMigratedAt": last_migrated_at,
        "usesDownloadsRelay": uses_downloads_relay,
        "downloadsStagingRoot": downloads_staging_root.to_string_lossy(),
        "sweptFromInboxCount": swept_from_inbox_count,
        "courses": courses,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hydrate_scans_courses_videos_parts_and_quizzes() {
        let base = std::env::temp_dir().join(format!(
            "anamnesis_hydrate_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let archive = base.join("Downloads").join("Anamnesis");
        let lesson1 = archive
            .join("courses")
            .join("german-a1")
            .join("01_M1_Basics")
            .join("01_Greetings");
        let quiz_dir = lesson1.join("quiz_01");
        let course2_dir = archive.join("courses").join("other-course");
        fs::create_dir_all(&quiz_dir).unwrap();
        fs::create_dir_all(&course2_dir).unwrap();

        fs::write(
            archive.join("courses").join("german-a1").join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","modules":[]}"#,
        )
        .unwrap();
        fs::write(
            course2_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"other-course","title":"Other Course","modules":[]}"#,
        )
        .unwrap();

        // Valid >= 100 KB video
        fs::write(lesson1.join("video.mp4"), vec![0u8; 110 * 1024]).unwrap();
        // Partial .part file and corrupt < 100 KB video stub in module 2
        let lesson2 = archive
            .join("courses")
            .join("german-a1")
            .join("01_M1_Basics")
            .join("02_Broken");
        fs::create_dir_all(&lesson2).unwrap();
        fs::write(lesson2.join("video.mp4"), vec![0u8; 1024]).unwrap();
        fs::write(lesson2.join("video.mp4.part"), vec![0u8; 2048]).unwrap();

        fs::write(lesson1.join("lesson.md"), "# Greetings\nHallo!").unwrap();
        fs::write(
            quiz_dir.join("quiz.json"),
            r#"{"schemaVersion":1,"meta":{"title":"Q1","graded":true},"questions":[{"id":"ctx-1","type":"context"},{"id":"q-1","type":"radio","correct":["Hallo"]},{"id":"q-2","type":"radio","correct":[]}]}"#,
        )
        .unwrap();

        let full_raw = build_archive_hydrate_json(&archive, None, false);
        let full: Value = serde_json::from_str(&full_raw).unwrap();
        assert_eq!(full["ok"], true);
        assert_eq!(full["suggestedArchiveFolder"], "Anamnesis");
        let courses = full["courses"].as_array().unwrap();
        assert_eq!(courses.len(), 2);

        let a1 = courses.iter().find(|c| c["id"] == "german-a1").unwrap();
        let disk_files = a1["diskFiles"].as_array().unwrap();
        let vid1 = disk_files
            .iter()
            .find(|f| f["path"] == "01_M1_Basics/01_Greetings/video.mp4")
            .unwrap();
        assert_eq!(vid1["valid"], true);
        let vid2 = disk_files
            .iter()
            .find(|f| f["path"] == "01_M1_Basics/02_Broken/video.mp4")
            .unwrap();
        assert_eq!(vid2["valid"], false);
        assert!(disk_files
            .iter()
            .all(|f| !f["path"].as_str().unwrap().ends_with(".part")));

        let part_files = a1["partFiles"].as_array().unwrap();
        assert_eq!(part_files, &vec![json!("01_M1_Basics/02_Broken/video.mp4.part")]);

        let text_files = a1["textFiles"].as_array().unwrap();
        assert!(text_files
            .iter()
            .any(|t| t["path"] == "01_M1_Basics/01_Greetings/lesson.md"));
        assert!(text_files
            .iter()
            .any(|t| t["path"] == "01_M1_Basics/01_Greetings/quiz_01/quiz.json"));

        let qsum = &a1["quizSummaries"]["01_M1_Basics/01_Greetings/quiz_01/quiz.json"];
        assert_eq!(qsum["graded"], true);
        assert_eq!(qsum["knownAnswers"], 1);
        assert_eq!(qsum["totalGradable"], 2);

        // Filtered + metadataOnly query
        let filtered_raw = build_archive_hydrate_json(&archive, Some("german-a1"), true);
        let filtered: Value = serde_json::from_str(&filtered_raw).unwrap();
        assert_eq!(filtered["courses"].as_array().unwrap().len(), 1);
        assert_eq!(
            filtered["courses"][0]["textFiles"].as_array().unwrap().len(),
            0
        );

        let _ = fs::remove_dir_all(&base);
    }
}
