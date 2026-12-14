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
    pub retroactive: Option<bool>,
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

/// Compute retroactive streaks, per-course completion counts, and quiz averages
/// directly from the append-only `LearningEvent` list.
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
}
