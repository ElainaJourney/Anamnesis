//! `bridge_server.rs` — Local Companion HTTP Bridge (`http://127.0.0.1:47291`).
//!
//! Implements `SPEC.md` Section 4 so BOTH:
//!   - The Anamnesis Firefox Extension (live Thinkific & Google Forms streaks/grades)
//!   - Native Godot 4 *Loci* games (Desktop, Steam Frame, Quest via `anamnesis_sdk.gd`)
//! can communicate seamlessly with the Desktop App over localhost!
//!
//! Security: Strictly binds to `127.0.0.1` (loopback only — never exposed to LAN/internet).

use crate::p2p_iroh::IrohP2pHandle;
use anamnesis_core::events::{
    append_events, compute_course_progress, compute_streak_summary, load_events, LearningEvent,
};
use anamnesis_core::fsrs::derive_card_states;
use anamnesis_core::loci::load_loci_world;
use anamnesis_core::network::{
    build_sync_envelope, ingest_sync_envelope, load_network_config, probe_all_transports,
    SyncEnvelope,
};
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

/// Start the background loopback HTTP bridge on `127.0.0.1:47291`.
/// Non-fatal if the port is already bound by another instance.
pub fn start_bridge_server(
    archive_root: Arc<RwLock<PathBuf>>,
    loci_root: Arc<RwLock<PathBuf>>,
    iroh_p2p: IrohP2pHandle,
) {
    thread::spawn(move || {
        let server = match Server::http(BRIDGE_ADDR) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("[anamnesis-bridge] Could not bind {}: {}", BRIDGE_ADDR, err);
                return;
            }
        };

        for request in server.incoming_requests() {
            let archive_clone = Arc::clone(&archive_root);
            let loci_clone = Arc::clone(&loci_root);
            let iroh_clone = iroh_p2p.clone();
            thread::spawn(move || {
                handle_bridge_request(request, archive_clone, loci_clone, iroh_clone);
            });
        }
    });
}

fn handle_bridge_request(
    mut request: tiny_http::Request,
    archive_root: Arc<RwLock<PathBuf>>,
    loci_root: Arc<RwLock<PathBuf>>,
    iroh_p2p: IrohP2pHandle,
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
            let current_loci = loci_root.read().map(|p| p.clone()).unwrap_or_default();

            let (status, body) = match (method, url.as_str()) {
                // Health check used by Firefox Extension (`PING_DESKTOP_APP`) and Godot SDK
                (Method::Get, "/api/v1/ping") => (
                    200,
                    json!({
                        "ok": true,
                        "protocolVersion": PROTOCOL_VERSION,
                        "type": "PONG",
                        "appVersion": env!("CARGO_PKG_VERSION"),
                        "archiveRoot": current_archive.to_string_lossy()
                    })
                    .to_string(),
                ),

                // Append LearningEvents from Firefox Extension or Godot games into `state/events.jsonl`
                (Method::Post, "/api/v1/events") => {
                    let mut raw_body = String::new();
                    if request.as_reader().read_to_string(&mut raw_body).is_err() {
                        (400, json!({ "ok": false, "error": "Could not read body" }).to_string())
                    } else {
                        match serde_json::from_str::<AppendEventsRequest>(&raw_body) {
                            Ok(payload) => match append_events(&current_archive, &payload.events) {
                                Ok(accepted_ids) => (
                                    200,
                                    json!({
                                        "ok": true,
                                        "protocolVersion": PROTOCOL_VERSION,
                                        "type": "ACK_EVENTS",
                                        "acceptedIds": accepted_ids
                                    })
                                    .to_string(),
                                ),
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
                (Method::Get, "/api/v1/summary") => match load_events(&current_archive) {
                    Ok(events) => {
                        let today = Local::now().date_naive();
                        let summary = compute_streak_summary(&events, today);
                        let cards = derive_card_states(&events, Utc::now());
                        let due_count = cards.values().filter(|c| c.is_due).count();
                        (
                            200,
                            json!({
                                "ok": true,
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

                // Unified snapshot for the Firefox Native Sidebar (`sidebar_action`):
                // returns live streaks, FSRS due cards, archived course progress, and
                // optional friends list (`<archive_root>/state/friends.json`) in one call.
                (Method::Get, "/api/v1/sidebar") => {
                    let body = build_sidebar_snapshot_json(&current_archive, &current_loci);
                    (200, body)
                }

                // Live study data for Godot's 3D Library Course Screens & Hex Flashcard Totems!
                (Method::Get, "/api/v1/practice") => {
                    let cards = crate::collect_practice_cards(&current_archive).unwrap_or_default();
                    let events = load_events(&current_archive).unwrap_or_default();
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
                    match load_or_create_identity(&current_archive)
                        .and_then(|id| build_my_profile_card(&current_archive, &id))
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
                                match ingest_sync_envelope(&current_archive, &incoming, "p2p") {
                                    Ok(received_cheers) => match build_sync_envelope(&current_archive, Some(&sender_id)) {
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
                    match load_or_create_identity(&current_archive) {
                        Ok(identity) => {
                            let did_key = derive_did_key(&identity);
                            let posts = load_posts(&current_archive, channel_param.as_deref())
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
                                &current_archive,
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
                                &current_archive,
                                payload.to_peer_id.trim(),
                                &payload.emoji,
                                &payload.message,
                            ) {
                                Ok(cheer) => {
                                    // Deliver immediately over encrypted `iroh` P2P if friend has a ticket
                                    if let Ok(friends) = load_friends(&current_archive) {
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
fn build_sidebar_snapshot_json(archive_root: &Path, loci_root: &Path) -> String {
    let events = load_events(archive_root).unwrap_or_default();
    let today = Local::now().date_naive();
    let summary = compute_streak_summary(&events, today);
    let card_states = derive_card_states(&events, Utc::now());
    let due_cards_count = card_states.values().filter(|c| c.is_due).count();
    let total_cards_count = card_states.len();

    // Enrich each archived course with its live completion count & UDC code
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

    let friends = load_friends_json(archive_root);
    let net_cfg = load_network_config(archive_root);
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
