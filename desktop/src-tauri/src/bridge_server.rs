//! `bridge_server.rs` — Local Companion HTTP Bridge (`http://127.0.0.1:47291`).
//!
//! Implements `SPEC.md` Section 4 so BOTH:
//!   - The Anamnesis Firefox Extension (live Thinkific & Google Forms streaks/grades)
//!   - Native Godot 4 *Loci* games (Desktop, Steam Frame, Quest via `anamnesis_sdk.gd`)
//! can communicate seamlessly with the Desktop App over localhost!
//!
//! Security: Strictly binds to `127.0.0.1` (loopback only — never exposed to LAN/internet).

use anamnesis_core::events::{
    append_events, compute_streak_summary, load_events, LearningEvent,
};
use anamnesis_core::fsrs::derive_card_states;
use anamnesis_core::loci::load_loci_world;
use chrono::{Local, Utc};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;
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

/// Start the background loopback HTTP bridge on `127.0.0.1:47291`.
/// Non-fatal if the port is already bound by another instance.
pub fn start_bridge_server(
    archive_root: Arc<RwLock<PathBuf>>,
    loci_root: Arc<RwLock<PathBuf>>,
) {
    thread::spawn(move || {
        let server = match Server::http(BRIDGE_ADDR) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("[anamnesis-bridge] Could not bind {}: {}", BRIDGE_ADDR, err);
                return;
            }
        };

        for mut request in server.incoming_requests() {
            // Allow browser extension & local dev frontends to call 127.0.0.1 cleanly
            if request.method() == &Method::Options {
                let resp = cors_json_response(204, String::new());
                let _ = request.respond(resp);
                continue;
            }

            let url = request.url().split('?').next().unwrap_or("/").to_string();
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

                _ => (
                    404,
                    json!({ "ok": false, "error": "Unknown Anamnesis bridge endpoint" }).to_string(),
                ),
            };

            let _ = request.respond(cors_json_response(status, body));
        }
    });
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
