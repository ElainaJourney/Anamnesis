//! `events.rs` — Append-only `events.jsonl` log & retroactive streak engine (SPEC Section 3C).
//!
//! Mirrors `extension/lib/events.js` so the Firefox Extension, Tauri Desktop App,
//! Homelab Server, and Godot VR builds compute identical streaks from the same log.

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearningEvent {
    pub id: String,
    pub timestamp: String,
    #[serde(default = "default_client")]
    pub client: String,
    pub verb: String,
    #[serde(default = "default_modality")]
    pub modality: String,
    #[serde(default)]
    pub target: EventTarget,
    #[serde(default)]
    pub evaluations: Vec<EventEvaluation>,
    #[serde(default)]
    pub result: EventResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe_key: Option<String>,
}

fn default_client() -> String {
    "anamnesis-desktop".to_string()
}

fn default_modality() -> String {
    "reading".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventTarget {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEvaluation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concept: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fsrs_rating: Option<u8>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points_earned: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points_possible: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graded: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grading_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retroactive: Option<bool>,
}

/// Three-bar break-friendly energy state replacing brittle day-streaks:
/// - `study_pct` (**Learn**, Cyan `#17e8e2`): fueled by lessons, quizzes, flashcards, prosody, dialogue.
/// - `craft_pct` (**Craft**, Hot Pink `#f42eb1`): fueled by creating cards/decks, open-tool projects, writing.
/// - `give_pct` (**Give**, Warm Gold/Violet): fueled by Seed Bank donations, sharing bridges/voices/lore, mentoring.
///
/// All three bars hold steady across a 72-hour rest buffer, cool gently toward a warm resting ember
/// floor tied to real FSRS memory stability, and grant a 2× Rekindling boost on return.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LociFlameState {
    pub study_pct: u8,
    pub craft_pct: u8,
    #[serde(default)]
    pub give_pct: u8,
    pub combined_pct: u8,
    pub rest_buffer_active: bool,
    pub rest_buffer_hours_left: u8,
    pub rekindling_boost_active: bool,
    pub ember_floor_pct: u8,
    pub status_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreakSummary {
    pub current_streak: u32,
    pub longest_streak: u32,
    pub active_days_count: usize,
    pub studied_today: bool,
    pub today_events: usize,
    pub completed_lessons_count: usize,
    pub completed_lessons_by_course: HashMap<String, usize>,
    pub quiz_count: usize,
    pub average_quiz_score: Option<f64>,
    pub total_study_minutes: u64,
    pub total_events: usize,
    pub last_activity_at: String,
    #[serde(default)]
    pub flame: LociFlameState,
}

/// Canonical path to the append-only event log: `<archive_root>/state/events.jsonl`.
pub fn events_log_path(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("events.jsonl")
}

/// Read all valid `LearningEvent`s from `<archive_root>/state/events.jsonl`.
pub fn load_events(archive_root: &Path) -> Result<Vec<LearningEvent>, String> {
    let path = events_log_path(archive_root);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    Ok(parse_jsonl(&raw))
}

/// Parse JSONL text safely, ignoring blank or malformed lines.
pub fn parse_jsonl(raw: &str) -> Vec<LearningEvent> {
    raw.lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                return None;
            }
            serde_json::from_str::<LearningEvent>(trimmed).ok()
        })
        .collect()
}

/// Append a batch of `LearningEvent`s to `state/events.jsonl` with idempotent
/// deduplication on both `id` and `dedupe_key`. Returns the IDs accepted (including
/// already-present IDs so offline sync queues can safely mark them synced!).
pub fn append_events(
    archive_root: &Path,
    incoming: &[LearningEvent],
) -> Result<Vec<String>, String> {
    let state_dir = archive_root.join("state");
    fs::create_dir_all(&state_dir)
        .map_err(|e| format!("Failed to create {}: {}", state_dir.display(), e))?;

    let existing = load_events(archive_root)?;
    let mut seen_ids: HashSet<String> = existing.iter().map(|e| e.id.clone()).collect();
    let mut seen_dedupe: HashSet<String> = existing
        .iter()
        .filter_map(|e| e.dedupe_key.clone())
        .collect();

    let path = events_log_path(archive_root);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("Failed to open {}: {}", path.display(), e))?;

    let mut accepted_ids = Vec::new();
    for ev in incoming {
        accepted_ids.push(ev.id.clone());
        if seen_ids.contains(&ev.id) {
            continue;
        }
        if let Some(dk) = &ev.dedupe_key {
            if seen_dedupe.contains(dk) {
                continue;
            }
            seen_dedupe.insert(dk.clone());
        }
        seen_ids.insert(ev.id.clone());

        let line = serde_json::to_string(ev)
            .map_err(|e| format!("Failed to serialize event {}: {}", ev.id, e))?;
        writeln!(file, "{}", line)
            .map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    }

    Ok(accepted_ids)
}

/// True when a `LearningEvent` represents giving or acts of service — Seed Bank donations,
/// sharing bridges/voices/lore/art, cheering peers, or mentoring — fueling the **Give** bar.
pub fn is_give_event(ev: &LearningEvent) -> bool {
    let verb = ev.verb.trim().to_ascii_lowercase();
    if matches!(
        verb.as_str(),
        "seeded" | "donated" | "shared" | "cheered" | "mentored" | "relayed" | "contributed"
    ) {
        return true;
    }
    let modality = ev.modality.trim().to_ascii_lowercase();
    if matches!(
        modality.as_str(),
        "seeding" | "donation" | "service" | "giving" | "community" | "mentoring"
    ) {
        return true;
    }
    if let Some(plat) = ev.target.platform.as_deref() {
        let p = plat.trim().to_ascii_lowercase();
        if [
            "seed-bank",
            "voice-contribution",
            "bridge-contribution",
            "lore-contribution",
            "art-contribution",
            "freenet-seed",
            "loci-social",
            "open-reader-curation",
        ]
        .iter()
        .any(|prefix| p.starts_with(prefix))
        {
            return true;
        }
    }
    false
}

/// True when a `LearningEvent` represents creation, authoring, writing, or open-tool building —
/// fueling the pink **Craft** bar rather than **Learn** or **Give**.
pub fn is_craft_event(ev: &LearningEvent) -> bool {
    if is_give_event(ev) {
        return false;
    }
    let verb = ev.verb.trim().to_ascii_lowercase();
    if matches!(
        verb.as_str(),
        "created"
            | "crafted"
            | "authored"
            | "published"
            | "recorded"
            | "built"
            | "sculpted"
            | "modeled"
            | "wrote"
    ) {
        return true;
    }
    let modality = ev.modality.trim().to_ascii_lowercase();
    if matches!(
        modality.as_str(),
        "creation" | "craft" | "writing" | "journaling" | "workbench" | "modeling" | "filmmaking"
    ) {
        return true;
    }
    if let Some(plat) = ev.target.platform.as_deref() {
        let p = plat.trim().to_ascii_lowercase();
        if [
            "org.anamnesis.tool.",
            "blender",
            "freecad",
            "godot",
            "kdenlive",
            "kicad",
            "obsidian",
            "deck-author",
            "course-author",
            "loci-world",
        ]
        .iter()
        .any(|prefix| p.starts_with(prefix))
        {
            return true;
        }
    }
    false
}

fn cool_flame_charge(
    charge: f64,
    peak: f64,
    gap_hours: f64,
    ember_floor: f64,
    half_life_days: f64,
) -> f64 {
    if peak <= 0.0 || charge <= 0.0 {
        return 0.0;
    }
    if gap_hours <= 72.0 {
        return charge;
    }
    let floor = if peak >= 12.0 {
        ember_floor
    } else {
        (peak * 0.5).max(4.0)
    };
    let excess_days = (gap_hours - 72.0) / 24.0;
    (floor + (charge - floor).max(0.0) * 0.5_f64.powf(excess_days / half_life_days)).max(floor)
}

/// Compute the break-friendly three-bar **Loci Flame** (`Learn`, `Craft`, & `Give`) purely from
/// append-only `events.jsonl` plus FSRS memory stability.
pub fn compute_loci_flame(events: &[LearningEvent], now_utc: DateTime<Utc>) -> LociFlameState {
    const REST_BUFFER_HOURS: f64 = 72.0;

    let mut ordered: Vec<(DateTime<Utc>, &LearningEvent)> = events
        .iter()
        .filter(|ev| ev.result.retroactive != Some(true))
        .filter_map(|ev| {
            DateTime::parse_from_rfc3339(&ev.timestamp)
                .ok()
                .map(|dt| (dt.with_timezone(&Utc), ev))
        })
        .collect();
    ordered.sort_by_key(|(dt, _)| *dt);

    if ordered.is_empty() {
        return LociFlameState {
            study_pct: 0,
            craft_pct: 0,
            give_pct: 0,
            combined_pct: 0,
            rest_buffer_active: false,
            rest_buffer_hours_left: 0,
            rekindling_boost_active: false,
            ember_floor_pct: 12,
            status_label: "Unlit hearth · Start a lesson or review to spark your Loci Flame"
                .to_string(),
        };
    }

    // Anchor ember floor & cooling half-life to real FSRS stability + completed lessons.
    let card_states = crate::fsrs::derive_card_states(events, now_utc);
    let avg_stability = if card_states.is_empty() {
        5.0
    } else {
        card_states.values().map(|c| c.stability_days).sum::<f64>() / card_states.len() as f64
    };
    let completed_lessons = ordered
        .iter()
        .filter(|(_, ev)| ev.verb == "completed" && ev.target.item_id.is_none())
        .filter_map(|(_, ev)| ev.target.lesson_id.as_deref())
        .collect::<HashSet<_>>()
        .len();
    let stability_anchor = (avg_stability + (completed_lessons as f64 * 0.75).min(30.0)).clamp(3.0, 90.0);
    let ember_floor = (12.0 + (stability_anchor / 90.0) * 16.0).clamp(12.0, 28.0);
    let half_life_days = (7.0 + stability_anchor * 0.45).clamp(8.0, 45.0);

    let mut study_charge = 0.0f64;
    let mut study_peak = 0.0f64;
    let mut study_last: Option<DateTime<Utc>> = None;
    let mut study_rekindle_until: Option<DateTime<Utc>> = None;

    let mut craft_charge = 0.0f64;
    let mut craft_peak = 0.0f64;
    let mut craft_last: Option<DateTime<Utc>> = None;
    let mut craft_rekindle_until: Option<DateTime<Utc>> = None;

    let mut give_charge = 0.0f64;
    let mut give_peak = 0.0f64;
    let mut give_last: Option<DateTime<Utc>> = None;
    let mut give_rekindle_until: Option<DateTime<Utc>> = None;

    let mut daily_study_raw: HashMap<NaiveDate, f64> = HashMap::new();

    for (dt, ev) in ordered {
        let verb = ev.verb.trim().to_ascii_lowercase();
        if is_give_event(ev) {
            if let Some(prev) = give_last {
                let gap_hours = ((dt - prev).num_seconds().max(0) as f64) / 3600.0;
                give_charge = cool_flame_charge(give_charge, give_peak, gap_hours, ember_floor, half_life_days);
                if gap_hours > REST_BUFFER_HOURS {
                    give_rekindle_until = Some(dt + Duration::hours(24));
                }
            }
            let base = if matches!(verb.as_str(), "donated" | "contributed" | "mentored") {
                15.0
            } else {
                12.0
            };
            let dur_bonus = (ev.result.duration_sec.unwrap_or(0).min(1800) as f64 / 60.0) * 1.2;
            let mult = if give_rekindle_until.is_some_and(|u| dt <= u) {
                2.0
            } else {
                1.0
            };
            give_charge = (give_charge + (base + dur_bonus) * mult).clamp(0.0, 100.0);
            if give_charge > give_peak {
                give_peak = give_charge;
            }
            give_last = Some(dt);
        } else if is_craft_event(ev) {
            if let Some(prev) = craft_last {
                let gap_hours = ((dt - prev).num_seconds().max(0) as f64) / 3600.0;
                craft_charge = cool_flame_charge(craft_charge, craft_peak, gap_hours, ember_floor, half_life_days);
                if gap_hours > REST_BUFFER_HOURS {
                    craft_rekindle_until = Some(dt + Duration::hours(24));
                }
            }
            let base = if matches!(verb.as_str(), "published" | "authored" | "built") {
                14.0
            } else {
                10.0
            };
            let dur_bonus = (ev.result.duration_sec.unwrap_or(0).min(1800) as f64 / 60.0) * 1.5;
            let mult = if craft_rekindle_until.is_some_and(|u| dt <= u) {
                2.0
            } else {
                1.0
            };
            craft_charge = (craft_charge + (base + dur_bonus) * mult).clamp(0.0, 100.0);
            if craft_charge > craft_peak {
                craft_peak = craft_charge;
            }
            craft_last = Some(dt);
        } else {
            if let Some(prev) = study_last {
                let gap_hours = ((dt - prev).num_seconds().max(0) as f64) / 3600.0;
                study_charge = cool_flame_charge(study_charge, study_peak, gap_hours, ember_floor, half_life_days);
                if gap_hours > REST_BUFFER_HOURS {
                    study_rekindle_until = Some(dt + Duration::hours(24));
                }
            }
            let raw_gain = if verb == "completed" && ev.target.item_id.is_none() {
                14.0
            } else if verb == "completed" || verb == "attempted" {
                8.0 + ev.result.score.unwrap_or(0.75).clamp(0.0, 1.0) * 8.0
            } else if verb == "reviewed" {
                let passed = ev
                    .evaluations
                    .first()
                    .is_some_and(|e| e.fsrs_rating.unwrap_or(3) >= 3 || e.outcome == "pass");
                if passed { 2.8 } else { 1.8 }
            } else if verb == "practiced" {
                5.0
            } else if verb == "watched" || verb == "listened" {
                ((ev.result.duration_sec.unwrap_or(45).min(600) as f64 / 60.0) * 2.2).max(1.5)
            } else {
                2.5
            };
            // Gentle anti-grind taper beyond 38 Study points in a single day.
            let day_slot = daily_study_raw.entry(dt.date_naive()).or_insert(0.0);
            let tapered = if *day_slot >= 38.0 {
                raw_gain * 0.35
            } else {
                raw_gain
            };
            *day_slot += raw_gain;

            let mult = if study_rekindle_until.is_some_and(|u| dt <= u) {
                2.0
            } else {
                1.0
            };
            study_charge = (study_charge + tapered * mult).clamp(0.0, 100.0);
            if study_charge > study_peak {
                study_peak = study_charge;
            }
            study_last = Some(dt);
        }
    }

    // Cool all three bars from their last activity to `now_utc`.
    let study_gap_h = study_last.map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0);
    let craft_gap_h = craft_last.map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0);
    let give_gap_h = give_last.map(|t| ((now_utc - t).num_seconds().max(0) as f64) / 3600.0);

    if let Some(gh) = study_gap_h {
        study_charge = cool_flame_charge(study_charge, study_peak, gh, ember_floor, half_life_days);
    }
    if let Some(gh) = craft_gap_h {
        craft_charge = cool_flame_charge(craft_charge, craft_peak, gh, ember_floor, half_life_days);
    }
    if let Some(gh) = give_gap_h {
        give_charge = cool_flame_charge(give_charge, give_peak, gh, ember_floor, half_life_days);
    }

    let most_recent_gap_h = [study_gap_h, craft_gap_h, give_gap_h]
        .into_iter()
        .flatten()
        .reduce(f64::min);

    let rest_buffer_active = most_recent_gap_h.is_some_and(|h| h <= REST_BUFFER_HOURS);
    let rest_buffer_hours_left = most_recent_gap_h
        .map(|h| (REST_BUFFER_HOURS - h).ceil().clamp(0.0, REST_BUFFER_HOURS) as u8)
        .unwrap_or(0);
    let rekindling_boost_active = study_rekindle_until.is_some_and(|u| now_utc <= u)
        || craft_rekindle_until.is_some_and(|u| now_utc <= u)
        || give_rekindle_until.is_some_and(|u| now_utc <= u)
        || study_gap_h.is_some_and(|h| study_peak > 0.0 && h > REST_BUFFER_HOURS)
        || craft_gap_h.is_some_and(|h| craft_peak > 0.0 && h > REST_BUFFER_HOURS)
        || give_gap_h.is_some_and(|h| give_peak > 0.0 && h > REST_BUFFER_HOURS);

    let study_pct = study_charge.round().clamp(0.0, 100.0) as u8;
    let craft_pct = craft_charge.round().clamp(0.0, 100.0) as u8;
    let give_pct = give_charge.round().clamp(0.0, 100.0) as u8;
    let combined_pct = ((study_pct as u16 + craft_pct as u16 + give_pct as u16) / 3) as u8;

    let status_label = if rest_buffer_active {
        format!("Steady flame · {}h rest buffer", rest_buffer_hours_left)
    } else if rekindling_boost_active {
        "Warm ember · 2× Rekindling boost ready".to_string()
    } else {
        "Steady flame".to_string()
    };

    LociFlameState {
        study_pct,
        craft_pct,
        give_pct,
        combined_pct,
        rest_buffer_active,
        rest_buffer_hours_left,
        rekindling_boost_active,
        ember_floor_pct: ember_floor.round().clamp(0.0, 100.0) as u8,
        status_label,
    }
}

/// Compute retroactive streaks, three-bar Loci Flame, per-course completion counts, and quiz
/// averages directly from the append-only `LearningEvent` list.
pub fn compute_streak_summary(events: &[LearningEvent], today_local: NaiveDate) -> StreakSummary {
    let yesterday_local = today_local - Duration::days(1);
    let mut active_days: BTreeSet<NaiveDate> = BTreeSet::new();
    let mut completed_lessons: HashSet<String> = HashSet::new();
    let mut completed_by_course: HashMap<String, HashSet<String>> = HashMap::new();
    let mut quiz_scores: Vec<f64> = Vec::new();
    let mut today_events: usize = 0;
    let mut total_duration_sec: u64 = 0;
    let mut last_activity_at = String::new();

    for ev in events {
        let is_retro = ev.result.retroactive.unwrap_or(false);
        if let Ok(dt_utc) = DateTime::parse_from_rfc3339(&ev.timestamp) {
            let local_day = dt_utc.with_timezone(&Local).date_naive();
            if !is_retro {
                active_days.insert(local_day);
                if local_day == today_local {
                    today_events += 1;
                }
                if last_activity_at.is_empty() || ev.timestamp > last_activity_at {
                    last_activity_at = ev.timestamp.clone();
                }
            }
        }

        if let Some(dur) = ev.result.duration_sec {
            total_duration_sec = total_duration_sec.saturating_add(dur);
        }

        if ev.verb == "completed" && ev.target.item_id.is_none() {
            if let Some(lesson_id) = &ev.target.lesson_id {
                let course_id = ev
                    .target
                    .course_id
                    .clone()
                    .unwrap_or_else(|| "course".to_string());
                let full_key = format!("{}/{}", course_id, lesson_id);
                completed_lessons.insert(full_key);
                completed_by_course
                    .entry(course_id)
                    .or_default()
                    .insert(lesson_id.clone());
            }
        }

        if ev.verb == "completed" && ev.result.graded != Some(false) {
            if let Some(score) = ev.result.score {
                if !score.is_nan() {
                    quiz_scores.push(score.clamp(0.0, 1.0));
                }
            }
        }
    }

    let mut longest_streak: u32 = 0;
    let mut run: u32 = 0;
    let mut prev: Option<NaiveDate> = None;
    for day in &active_days {
        if let Some(p) = prev {
            if *day == p + Duration::days(1) {
                run += 1;
            } else {
                run = 1;
            }
        } else {
            run = 1;
        }
        if run > longest_streak {
            longest_streak = run;
        }
        prev = Some(*day);
    }

    let mut current_streak: u32 = 0;
    let mut cursor = if active_days.contains(&today_local) {
        Some(today_local)
    } else if active_days.contains(&yesterday_local) {
        Some(yesterday_local)
    } else {
        None
    };
    while let Some(d) = cursor {
        if active_days.contains(&d) {
            current_streak += 1;
            cursor = Some(d - Duration::days(1));
        } else {
            break;
        }
    }

    let average_quiz_score = if quiz_scores.is_empty() {
        None
    } else {
        let sum: f64 = quiz_scores.iter().sum();
        Some((sum / quiz_scores.len() as f64 * 1000.0).round() / 1000.0)
    };

    let completed_lessons_by_course = completed_by_course
        .into_iter()
        .map(|(k, v)| (k, v.len()))
        .collect();

    let now_ref = if today_local == Local::now().date_naive() {
        Utc::now()
    } else {
        today_local
            .and_hms_opt(23, 59, 59)
            .and_then(|ndt| ndt.and_local_timezone(Local).single())
            .map(|dt| dt.with_timezone(&Utc))
            .unwrap_or_else(Utc::now)
    };
    let flame = compute_loci_flame(events, now_ref);

    StreakSummary {
        current_streak,
        longest_streak,
        active_days_count: active_days.len(),
        studied_today: active_days.contains(&today_local),
        today_events,
        completed_lessons_count: completed_lessons.len(),
        completed_lessons_by_course,
        quiz_count: quiz_scores.len(),
        average_quiz_score,
        total_study_minutes: total_duration_sec / 60,
        total_events: events.len(),
        last_activity_at,
        flame,
    }
}

/// Per-course progress derived purely from append-only `state/events.jsonl`.
///
/// Combines events from ALL surfaces (Desktop App, Firefox Extension on Thinkific/
/// Google Forms, Homelab, Godot) so completion checkmarks, video resume timestamps,
/// and best quiz scores stay unified with zero extra database tables!
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CourseProgressSnapshot {
    pub course_id: String,
    /// Lesson keys (`"<moduleId>/<lessonId>"` and raw `lessonId`/`url` tokens) marked completed.
    pub completed_lessons: Vec<String>,
    /// Latest saved video playback position in seconds, keyed by `"<moduleId>/<lessonId>"`.
    pub video_positions: HashMap<String, u64>,
    /// Best quiz score (0.0..=1.0) per lesson key.
    pub best_quiz_scores: HashMap<String, f64>,
}

/// Derive live completions, video resume timestamps, and best quiz scores for `course_id`.
pub fn compute_course_progress(events: &[LearningEvent], course_id: &str) -> CourseProgressSnapshot {
    let mut completed_set: BTreeSet<String> = BTreeSet::new();
    let mut video_positions: HashMap<String, u64> = HashMap::new();
    let mut best_quiz_scores: HashMap<String, f64> = HashMap::new();

    for ev in events {
        if ev.target.course_id.as_deref() != Some(course_id) {
            continue;
        }

        let lesson_key = ev.target.lesson_id.clone().unwrap_or_default();

        // 1. Lesson completion (matches both Desktop `<mod>/<lesson>` and Firefox extension Thinkific IDs/URLs)
        if ev.verb == "completed" && ev.target.item_id.is_none() {
            if !lesson_key.is_empty() {
                completed_set.insert(lesson_key.clone());
                if let Some(tail) = lesson_key.rsplit('/').next() {
                    completed_set.insert(tail.to_string());
                }
            }
            if let Some(url) = &ev.target.url {
                if !url.is_empty() {
                    completed_set.insert(url.trim().to_string());
                }
            }
            if let Some(title) = &ev.target.title {
                if !title.trim().is_empty() {
                    completed_set.insert(format!("title:{}", title.trim().to_lowercase()));
                }
            }
        }

        // 2. Latest video playback position (`watched` events with `positionSec`)
        if !lesson_key.is_empty() {
            if let Some(pos) = ev.result.position_sec {
                video_positions.insert(lesson_key.clone(), pos);
            }
        }

        // 3. Best quiz score per lesson
        if !lesson_key.is_empty() {
            if let Some(score) = ev.result.score {
                if ev.result.graded == Some(true) || ev.target.item_id.is_some() {
                    let entry = best_quiz_scores.entry(lesson_key).or_insert(0.0);
                    if score > *entry {
                        *entry = score;
                    }
                }
            }
        }
    }

    CourseProgressSnapshot {
        course_id: course_id.to_string(),
        completed_lessons: completed_set.into_iter().collect(),
        video_positions,
        best_quiz_scores,
    }
}

/// Helper to generate a simple UTC RFC-3339 timestamp string.
pub fn now_iso() -> String {
    Utc::now().to_rfc3339()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_consecutive_streak_and_ignores_retroactive_import() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let mk = |id: &str, ts: &str, retro: bool, score: Option<f64>| LearningEvent {
            id: id.into(),
            timestamp: ts.into(),
            client: "test".into(),
            verb: "completed".into(),
            modality: "reading".into(),
            target: EventTarget {
                course_id: Some("german-foundations".into()),
                lesson_id: Some(format!("01_M1/{}", id)),
                item_id: score.map(|_| "quiz_01".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult {
                score,
                graded: score.map(|_| true),
                retroactive: Some(retro),
                duration_sec: Some(120),
                ..Default::default()
            },
            dedupe_key: None,
        };

        let events = vec![
            mk("l1", "2026-12-11T12:00:00Z", false, None),
            mk("l2", "2026-12-12T12:00:00Z", false, None),
            mk("q1", "2026-12-13T12:00:00Z", false, Some(0.9)),
            mk("old", "2026-12-13T12:01:00Z", true, None),
        ];

        let summary = compute_streak_summary(&events, today);
        assert_eq!(summary.current_streak, 3);
        assert_eq!(summary.longest_streak, 3);
        assert_eq!(summary.completed_lessons_count, 3);
        assert_eq!(summary.quiz_count, 1);
        assert_eq!(summary.average_quiz_score, Some(0.9));
    }

    #[test]
    fn computes_course_progress_and_latest_video_position() {
        let events = vec![
            LearningEvent {
                id: "e1".into(),
                timestamp: "2026-12-13T10:00:00Z".into(),
                client: "anamnesis-desktop".into(),
                verb: "watched".into(),
                modality: "video".into(),
                target: EventTarget {
                    course_id: Some("german-foundations".into()),
                    lesson_id: Some("01_Mod/01_Intro".into()),
                    ..Default::default()
                },
                evaluations: vec![],
                result: EventResult {
                    position_sec: Some(142),
                    ..Default::default()
                },
                dedupe_key: None,
            },
            LearningEvent {
                id: "e2".into(),
                timestamp: "2026-12-13T10:05:00Z".into(),
                client: "anamnesis-desktop".into(),
                verb: "completed".into(),
                modality: "reading".into(),
                target: EventTarget {
                    course_id: Some("german-foundations".into()),
                    lesson_id: Some("01_Mod/01_Intro".into()),
                    title: Some("Intro Lesson".into()),
                    ..Default::default()
                },
                evaluations: vec![],
                result: EventResult::default(),
                dedupe_key: None,
            },
        ];

        let prog = compute_course_progress(&events, "german-foundations");
        assert!(prog.completed_lessons.contains(&"01_Mod/01_Intro".to_string()));
        assert_eq!(prog.video_positions.get("01_Mod/01_Intro"), Some(&142));
    }

    #[test]
    fn loci_flame_holds_steady_across_72h_rest_buffer() {
        let ev = LearningEvent {
            id: "s1".into(),
            timestamp: "2026-12-10T10:00:00Z".into(),
            client: "test".into(),
            verb: "completed".into(),
            modality: "video".into(),
            target: EventTarget {
                course_id: Some("de".into()),
                lesson_id: Some("l1".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let t0 = DateTime::parse_from_rfc3339("2026-12-10T10:00:00Z").unwrap().with_timezone(&Utc);
        let t60h = t0 + Duration::hours(60);
        let f0 = compute_loci_flame(std::slice::from_ref(&ev), t0);
        let f60 = compute_loci_flame(std::slice::from_ref(&ev), t60h);
        assert_eq!(f0.study_pct, f60.study_pct);
        assert!(f60.rest_buffer_active);
        assert!(f60.rest_buffer_hours_left >= 11);
    }

    #[test]
    fn loci_flame_cools_to_warm_ember_never_zero_and_rekindles_2x() {
        let base_ev = LearningEvent {
            id: "s1".into(),
            timestamp: "2026-12-01T10:00:00Z".into(),
            client: "test".into(),
            verb: "completed".into(),
            modality: "video".into(),
            target: EventTarget {
                course_id: Some("de".into()),
                lesson_id: Some("l1".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let far_future = DateTime::parse_from_rfc3339("2027-06-01T10:00:00Z").unwrap().with_timezone(&Utc);
        let cooled = compute_loci_flame(std::slice::from_ref(&base_ev), far_future);
        assert!(cooled.study_pct >= cooled.ember_floor_pct);
        assert!(cooled.study_pct > 0);
        assert!(cooled.rekindling_boost_active);

        // Returning after > 72h grants 2× rekindling gain (+28 instead of +14 for a lesson).
        let ret = LearningEvent {
            id: "s2".into(),
            timestamp: "2026-12-10T10:00:00Z".into(),
            client: "test".into(),
            verb: "completed".into(),
            modality: "video".into(),
            target: EventTarget {
                course_id: Some("de".into()),
                lesson_id: Some("l2".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let t_ret = DateTime::parse_from_rfc3339("2026-12-10T11:00:00Z").unwrap().with_timezone(&Utc);
        let after_ret = compute_loci_flame(&[base_ev, ret], t_ret);
        assert!(after_ret.study_pct >= 38, "expected 2x rekindling boost, got {:?}", after_ret);
    }

    #[test]
    fn loci_flame_charges_learn_craft_and_give_bars_independently() {
        let learn = LearningEvent {
            id: "l1".into(),
            timestamp: "2026-12-12T09:00:00Z".into(),
            client: "test".into(),
            verb: "completed".into(),
            modality: "video".into(),
            target: EventTarget {
                course_id: Some("de".into()),
                lesson_id: Some("les1".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let craft = LearningEvent {
            id: "c1".into(),
            timestamp: "2026-12-12T10:00:00Z".into(),
            client: "test".into(),
            verb: "authored".into(),
            modality: "craft".into(),
            target: EventTarget {
                platform: Some("blender".into()),
                title: Some("Garden lantern".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let give = LearningEvent {
            id: "g1".into(),
            timestamp: "2026-12-12T10:30:00Z".into(),
            client: "test".into(),
            verb: "seeded".into(),
            modality: "seeding".into(),
            target: EventTarget {
                platform: Some("seed-bank".into()),
                title: Some("German A1 video".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let now = DateTime::parse_from_rfc3339("2026-12-12T11:00:00Z").unwrap().with_timezone(&Utc);

        let f_learn = compute_loci_flame(std::slice::from_ref(&learn), now);
        assert!(f_learn.study_pct >= 14);
        assert_eq!(f_learn.craft_pct, 0);
        assert_eq!(f_learn.give_pct, 0);

        let f_craft = compute_loci_flame(std::slice::from_ref(&craft), now);
        assert_eq!(f_craft.study_pct, 0);
        assert!(f_craft.craft_pct >= 14);
        assert_eq!(f_craft.give_pct, 0);

        let f_give = compute_loci_flame(std::slice::from_ref(&give), now);
        assert_eq!(f_give.study_pct, 0);
        assert_eq!(f_give.craft_pct, 0);
        assert!(f_give.give_pct >= 12);

        // Voice contributions belong strictly to Give, not Craft.
        let voice = LearningEvent {
            id: "g2".into(),
            timestamp: "2026-12-12T10:45:00Z".into(),
            client: "test".into(),
            verb: "recorded".into(),
            modality: "audio".into(),
            target: EventTarget {
                platform: Some("voice-contribution".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        assert!(is_give_event(&voice));
        assert!(!is_craft_event(&voice));

        // 72h rest buffer holds Give steady; long breaks cool to warm ember and grant 2x rekindling.
        let t60h = now + Duration::hours(60);
        let f_give_60 = compute_loci_flame(std::slice::from_ref(&give), t60h);
        assert_eq!(f_give.give_pct, f_give_60.give_pct);
        assert!(f_give_60.rest_buffer_active);

        let far_future = DateTime::parse_from_rfc3339("2027-06-01T10:00:00Z").unwrap().with_timezone(&Utc);
        let cooled = compute_loci_flame(std::slice::from_ref(&give), far_future);
        assert!(cooled.give_pct >= cooled.ember_floor_pct);
        assert!(cooled.rekindling_boost_active);

        let give_ret = LearningEvent {
            id: "g3".into(),
            timestamp: "2026-12-20T10:00:00Z".into(),
            client: "test".into(),
            verb: "donated".into(),
            modality: "donation".into(),
            target: EventTarget {
                platform: Some("seed-bank".into()),
                ..Default::default()
            },
            evaluations: vec![],
            result: EventResult::default(),
            dedupe_key: None,
        };
        let t_ret = DateTime::parse_from_rfc3339("2026-12-20T11:00:00Z").unwrap().with_timezone(&Utc);
        let rekindled = compute_loci_flame(&[give, give_ret], t_ret);
        assert!(rekindled.give_pct >= 38, "expected 2x rekindling boost for give, got {:?}", rekindled);
    }
}
