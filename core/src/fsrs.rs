//! `fsrs.rs` — Lightweight FSRS-inspired spaced-repetition state calculator.
//!
//! Computes card stability, difficulty, and next review due date purely from the
//! append-only `events.jsonl` log (so there is zero separate mutable database to
//! desync across devices!).
//!
//! Ratings follow standard FSRS 1–4 scale:
//!   1 = Again (forgot)
//!   2 = Hard
//!   3 = Good
//!   4 = Easy

use crate::events::LearningEvent;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardMemoryState {
    pub card_key: String,
    pub stability_days: f64,
    pub difficulty: f64,
    pub reps: u32,
    pub lapses: u32,
    pub last_review_at: Option<String>,
    pub next_due_at: Option<String>,
    pub is_due: bool,
}

/// Apply one FSRS rating (1..=4) to a card's `(stability_days, difficulty)`.
pub fn step_memory(stability_days: f64, difficulty: f64, rating: u8) -> (f64, f64) {
    let clamped = rating.clamp(1, 4);
    let new_difficulty = (difficulty + match clamped {
        1 => 1.2,
        2 => 0.4,
        3 => -0.15,
        _ => -0.5,
    })
    .clamp(1.0, 10.0);

    let new_stability = if stability_days <= 0.0 {
        match clamped {
            1 => 0.25, // 6 hours
            2 => 1.0,  // 1 day
            3 => 3.0,  // 3 days
            _ => 7.0,  // 7 days
        }
    } else {
        match clamped {
            1 => (stability_days * 0.25).max(0.25),
            2 => (stability_days * 1.2).max(1.0),
            3 => stability_days * (2.2 - (new_difficulty - 1.0) * 0.08).max(1.35),
            _ => stability_days * (2.9 - (new_difficulty - 1.0) * 0.08).max(1.8),
        }
    };

    ((new_stability * 100.0).round() / 100.0, (new_difficulty * 100.0).round() / 100.0)
}

/// Replay `events.jsonl` chronologically to derive each card/concept's FSRS memory state.
pub fn derive_card_states(
    events: &[LearningEvent],
    now: DateTime<Utc>,
) -> HashMap<String, CardMemoryState> {
    let mut map: HashMap<String, CardMemoryState> = HashMap::new();

    for ev in events {
        let ev_time = DateTime::parse_from_rfc3339(&ev.timestamp)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or(now);

        for eval in &ev.evaluations {
            let rating = eval.fsrs_rating.unwrap_or_else(|| {
                if eval.outcome == "pass" { 3 } else { 1 }
            });
            let card_key = if let Some(concept) = &eval.concept {
                concept.clone()
            } else {
                format!(
                    "{}/{}/{}",
                    ev.target.course_id.as_deref().unwrap_or("course"),
                    ev.target.lesson_id.as_deref().unwrap_or("lesson"),
                    eval.item_id
                        .as_deref()
                        .or(ev.target.item_id.as_deref())
                        .unwrap_or("item")
                )
            };

            let entry = map.entry(card_key.clone()).or_insert_with(|| CardMemoryState {
                card_key,
                stability_days: 0.0,
                difficulty: 5.0,
                reps: 0,
                lapses: 0,
                last_review_at: None,
                next_due_at: None,
                is_due: true,
            });

            let (next_stab, next_diff) = step_memory(entry.stability_days, entry.difficulty, rating);
            entry.stability_days = next_stab;
            entry.difficulty = next_diff;
            entry.reps += 1;
            if rating == 1 {
                entry.lapses += 1;
            }
            let due_time = ev_time + Duration::seconds((next_stab * 86400.0) as i64);
            entry.last_review_at = Some(ev_time.to_rfc3339());
            entry.next_due_at = Some(due_time.to_rfc3339());
            entry.is_due = due_time <= now;
        }
    }

    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stability_grows_on_good_and_resets_on_again() {
        let (s1, d1) = step_memory(0.0, 5.0, 3);
        assert!(s1 >= 3.0);
        let (s2, d2) = step_memory(s1, d1, 3);
        assert!(s2 > s1);
        let (s3, _) = step_memory(s2, d2, 1);
        assert!(s3 < s2);
    }
}
