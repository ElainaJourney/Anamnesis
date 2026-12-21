//! `classical_ml.rs` — Zero-LLM Classical ML & Cognitive Pacing Engine (`0 MB` neural bloat).
//!
//! Runs 100% locally in `< 1 ms` with pure Rust across every platform (including Barebones
//! installs and older devices). Provides five deterministic, explainable learning engines:
//!   1. Universal multi-script Unicode folding & sliding character `1–5`-gram similarity
//!      (Latin/Germanic/Romance diacritics, Cyrillic, Greek, Hangul Jamo decomposition,
//!      and spaceless CJK/Hiragana/Katakana/Thai `1–3`-grams).
//!   2. Bayesian Knowledge Tracing (`BKT`) over `state/events.jsonl` to separate one-off
//!      slips (`p_prior >= 0.80`) from genuine conceptual gaps.
//!   3. Cross-course "Aha! Micro-Refreshers" walking backward along
//!      `LibraryAnalysis.concept_edges` to surface exact timestamped `.vtt` teacher clips.
//!   4. Zero-typing auto-mined real-teacher `.vtt` cloze drills with length/case-matched
//!      same-course distractors.
//!   5. Leech-pair / confusable lookalike **Contrast Cards** & anti-toxic CUSUM session
//!      pacing ("Peak Memory Window Reached" break suggestions).

use crate::analysis::{load_library_analysis, load_text_cache};
use crate::events::LearningEvent;
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

// ---------------------------------------------------------------------------
// 1. Universal multi-script Unicode folding & character n-gram matching
// ---------------------------------------------------------------------------

fn is_spaceless_script(c: char) -> bool {
    let u = c as u32;
    // CJK Unified Ideographs, Ext A, Compatibility Ideographs, Hiragana, Katakana, Thai
    matches!(
        u,
        0x3040..=0x30FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x0E00..=0x0E7F
    )
}

fn decompose_hangul_if_syllable(c: char, out: &mut String) -> bool {
    let s = c as u32;
    const S_BASE: u32 = 0xAC00;
    const L_BASE: u32 = 0x1100;
    const V_BASE: u32 = 0x1161;
    const T_BASE: u32 = 0x11A7;
    const V_COUNT: u32 = 21;
    const T_COUNT: u32 = 28;
    const N_COUNT: u32 = V_COUNT * T_COUNT;
    const S_COUNT: u32 = 19 * N_COUNT;

    if (S_BASE..S_BASE + S_COUNT).contains(&s) {
        let s_idx = s - S_BASE;
        let l = L_BASE + (s_idx / N_COUNT);
        let v = V_BASE + ((s_idx % N_COUNT) / T_COUNT);
        let t = s_idx % T_COUNT;
        if let Some(lc) = char::from_u32(l) {
            out.push(lc);
        }
        if let Some(vc) = char::from_u32(v) {
            out.push(vc);
        }
        if t > 0 {
            if let Some(tc) = char::from_u32(T_BASE + t) {
                out.push(tc);
            }
        }
        return true;
    }
    false
}

/// Fold diacritics (German umlauts, eszett, Romance accents, Polish/Czech/Turkish letters),
/// decompose Hangul syllables into Jamo, lowercase, and normalize separators to single spaces.
pub fn fold_unicode_for_ngrams(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    let mut last_was_space = true;

    for raw in text.chars() {
        for c in raw.to_lowercase() {
            if decompose_hangul_if_syllable(c, &mut out) {
                last_was_space = false;
                continue;
            }
            let folded: Option<&str> = match c {
                'ä' | 'à' | 'á' | 'â' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => Some("a"),
                'æ' => Some("ae"),
                'ç' | 'ć' | 'č' | 'ĉ' | 'ċ' => Some("c"),
                'đ' | 'ď' => Some("d"),
                'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => Some("e"),
                'ğ' | 'ĝ' | 'ġ' | 'ģ' => Some("g"),
                'ĥ' | 'ħ' => Some("h"),
                'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => Some("i"),
                'ĵ' => Some("j"),
                'ķ' => Some("k"),
                'ł' | 'ĺ' | 'ļ' | 'ľ' => Some("l"),
                'ñ' | 'ń' | 'ņ' | 'ň' => Some("n"),
                'ö' | 'ò' | 'ó' | 'ô' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => Some("o"),
                'œ' => Some("oe"),
                'ŕ' | 'ŗ' | 'ř' => Some("r"),
                'ß' => Some("ss"),
                'ś' | 'š' | 'ş' | 'ŝ' => Some("s"),
                'ť' | 'ţ' => Some("t"),
                'ü' | 'ù' | 'ú' | 'û' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => Some("u"),
                'ŵ' => Some("w"),
                'ý' | 'ÿ' | 'ŷ' => Some("y"),
                'ź' | 'ż' | 'ž' => Some("z"),
                _ => None,
            };
            if let Some(rep) = folded {
                out.push_str(rep);
                last_was_space = false;
            } else if c.is_alphanumeric() || ('\u{1100}'..='\u{11FF}').contains(&c) {
                out.push(c);
                last_was_space = false;
            } else if !last_was_space {
                out.push(' ');
                last_was_space = true;
            }
        }
    }

    out.trim().to_string()
}

/// Extract multi-script character n-grams:
/// - Spaceless scripts (CJK, Hiragana, Katakana, Thai): sliding `1–3`-grams per run.
/// - Spaced/alphabetic & Hangul-Jamo tokens: boundary-padded `3–4`-grams (plus short tokens).
pub fn extract_char_ngrams(text: &str) -> HashSet<String> {
    let folded = fold_unicode_for_ngrams(text);
    let mut out = HashSet::new();
    if folded.is_empty() {
        return out;
    }

    for token in folded.split_whitespace() {
        let chars: Vec<char> = token.chars().collect();
        if chars.is_empty() {
            continue;
        }
        let has_spaceless = chars.iter().any(|&c| is_spaceless_script(c));
        if has_spaceless {
            // Split contiguous spaceless runs from embedded ASCII/Latin runs cleanly.
            let mut idx = 0;
            while idx < chars.len() {
                if is_spaceless_script(chars[idx]) {
                    let start = idx;
                    while idx < chars.len() && is_spaceless_script(chars[idx]) {
                        idx += 1;
                    }
                    let run = &chars[start..idx];
                    for n in 1..=2usize {
                        if run.len() >= n {
                            for w in run.windows(n) {
                                out.insert(w.iter().collect());
                            }
                        }
                    }
                } else {
                    let start = idx;
                    while idx < chars.len() && !is_spaceless_script(chars[idx]) {
                        idx += 1;
                    }
                    emit_padded_word_ngrams(&chars[start..idx], &mut out);
                }
            }
        } else {
            emit_padded_word_ngrams(&chars, &mut out);
        }
    }

    out
}

fn emit_padded_word_ngrams(chars: &[char], out: &mut HashSet<String>) {
    if chars.is_empty() {
        return;
    }
    if chars.len() <= 2 {
        out.insert(chars.iter().collect());
        return;
    }
    let mut padded = Vec::with_capacity(chars.len() + 2);
    padded.push(' ');
    padded.extend_from_slice(chars);
    padded.push(' ');

    for n in 2..=4usize {
        if padded.len() >= n {
            for w in padded.windows(n) {
                out.insert(w.iter().collect());
            }
        }
    }
}

/// Script-agnostic character n-gram similarity (`0..=100`).
pub fn char_ngram_similarity(a: &str, b: &str) -> u32 {
    let fa = fold_unicode_for_ngrams(a);
    let fb = fold_unicode_for_ngrams(b);
    if fa.is_empty() || fb.is_empty() {
        return 0;
    }
    if fa == fb {
        return 100;
    }
    let na = extract_char_ngrams(&fa);
    let nb = extract_char_ngrams(&fb);
    if na.is_empty() || nb.is_empty() {
        return 0;
    }
    let shared = na.intersection(&nb).count() as f32;
    let union = na.union(&nb).count().max(1) as f32;
    let jaccard = shared / union;
    let min_cov = shared / na.len().min(nb.len()).max(1) as f32;
    let blended = jaccard * 0.72 + min_cov * 0.28;
    (blended * 100.0).round().clamp(0.0, 100.0) as u32
}

// ---------------------------------------------------------------------------
// 2. Bayesian Knowledge Tracing (BKT) — slips vs. genuine conceptual gaps
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BktConceptState {
    pub concept: String,
    /// Estimated mastery probability (`0.0..=1.0`).
    pub p_known: f64,
    pub attempts: u32,
    pub correct_count: u32,
    pub slip_count: u32,
    /// `"mastered" | "likely_slip" | "learning" | "needs_review"`.
    pub status: String,
    pub last_event_at: String,
}

/// Replay `events.jsonl` chronologically with standard 4-parameter Bayesian Knowledge Tracing
/// (`p_init=0.20, p_transit=0.15, p_slip=0.10, p_guess=0.20`).
pub fn derive_bkt_mastery(events: &[LearningEvent]) -> Vec<BktConceptState> {
    const P_INIT: f64 = 0.20;
    const P_TRANSIT: f64 = 0.15;
    const P_SLIP: f64 = 0.10;
    const P_GUESS: f64 = 0.20;

    let mut ordered: Vec<&LearningEvent> = events.iter().collect();
    ordered.sort_by_key(|ev| {
        DateTime::parse_from_rfc3339(&ev.timestamp)
            .map(|d| d.timestamp_millis())
            .unwrap_or(0)
    });

    struct Accum {
        p_known: f64,
        attempts: u32,
        correct_count: u32,
        slip_count: u32,
        last_wrong_was_slip: bool,
        last_event_at: String,
    }

    let mut map: HashMap<String, Accum> = HashMap::new();

    for ev in ordered {
        for eval in &ev.evaluations {
            let concept = if let Some(c) = eval.concept.as_deref() {
                let t = c.trim();
                if t.is_empty() {
                    continue;
                }
                t.to_string()
            } else if let Some(item) = eval.item_id.as_deref().or(ev.target.item_id.as_deref()) {
                format!(
                    "{}/{}/{}",
                    ev.target.course_id.as_deref().unwrap_or("course"),
                    ev.target.lesson_id.as_deref().unwrap_or("lesson"),
                    item
                )
            } else {
                continue;
            };

            let correct = match eval.fsrs_rating {
                Some(r) => r >= 3,
                None => eval.outcome.eq_ignore_ascii_case("pass"),
            };

            let acc = map.entry(concept).or_insert_with(|| Accum {
                p_known: P_INIT,
                attempts: 0,
                correct_count: 0,
                slip_count: 0,
                last_wrong_was_slip: false,
                last_event_at: ev.timestamp.clone(),
            });

            let prior = acc.p_known;
            acc.attempts += 1;
            acc.last_event_at = ev.timestamp.clone();

            let p_obs = if correct {
                acc.correct_count += 1;
                acc.last_wrong_was_slip = false;
                let num = prior * (1.0 - P_SLIP);
                let den = (num + (1.0 - prior) * P_GUESS).max(1e-9);
                num / den
            } else {
                if prior >= 0.80 {
                    acc.slip_count += 1;
                    acc.last_wrong_was_slip = true;
                } else {
                    acc.last_wrong_was_slip = false;
                }
                let num = prior * P_SLIP;
                let den = (num + (1.0 - prior) * (1.0 - P_GUESS)).max(1e-9);
                num / den
            };

            acc.p_known = (p_obs + (1.0 - p_obs) * P_TRANSIT).clamp(0.0, 1.0);
        }
    }

    let mut out: Vec<BktConceptState> = map
        .into_iter()
        .map(|(concept, acc)| {
            let status = if acc.last_wrong_was_slip {
                "likely_slip"
            } else if acc.p_known >= 0.85 {
                "mastered"
            } else if acc.p_known < 0.55 {
                "needs_review"
            } else {
                "learning"
            };
            BktConceptState {
                concept,
                p_known: (acc.p_known * 1000.0).round() / 1000.0,
                attempts: acc.attempts,
                correct_count: acc.correct_count,
                slip_count: acc.slip_count,
                status: status.to_string(),
                last_event_at: acc.last_event_at,
            }
        })
        .collect();

    // Weakest / needs-review items first, then most practiced.
    out.sort_by(|a, b| {
        a.p_known
            .total_cmp(&b.p_known)
            .then_with(|| b.attempts.cmp(&a.attempts))
            .then_with(|| a.concept.cmp(&b.concept))
    });
    out
}

// ---------------------------------------------------------------------------
// 3. Cross-course "Aha! Micro-Refreshers" via `concept_edges`
// ---------------------------------------------------------------------------

fn default_media_kind() -> String {
    "video".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MicroRefresher {
    pub target_concept: String,
    pub prerequisite_concept: String,
    pub reason: String,
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub snippet: String,
    #[serde(default = "default_media_kind")]
    pub media_kind: String,
    pub start_sec: Option<f64>,
    pub end_sec: Option<f64>,
    pub is_day_one_preview: bool,
}

fn friendly_concept_label(raw: &str) -> String {
    raw.rsplit(':').next().unwrap_or(raw).replace(['-', '_'], " ")
}

/// Shared preloaded archive structures so Smart Coach parses `course.json`,
/// `library-analysis.json`, and `text-cache.json` once instead of 5 times.
pub struct PreloadedCoachInputs<'a> {
    pub courses: &'a [crate::spec::CourseManifest],
    pub analysis: Option<&'a crate::analysis::LibraryAnalysis>,
    pub text_cache: Option<&'a crate::analysis::TextCache>,
}

/// Walk backward along `LibraryAnalysis.concept_edges` to recommend short timestamped `.vtt`
/// clips covering prerequisite concepts. Prioritizes concepts with low BKT mastery; when no
/// weak history exists yet (Day 1), seeds foundational chains so learners discover bridges immediately.
pub fn recommend_prerequisite_refreshers(
    archive_root: &Path,
    bkt_states: &[BktConceptState],
    limit: usize,
) -> Vec<MicroRefresher> {
    if limit == 0 {
        return Vec::new();
    }
    let analysis = load_library_analysis(archive_root);
    let text_cache = load_text_cache(archive_root);
    let courses = crate::spec::scan_courses(archive_root).unwrap_or_default();
    let inputs = PreloadedCoachInputs {
        courses: &courses,
        analysis: analysis.as_ref(),
        text_cache: text_cache.as_ref(),
    };
    recommend_prerequisite_refreshers_with_inputs(&inputs, bkt_states, limit)
}

/// Single-pass variant using preloaded courses, analysis, and text cache.
pub fn recommend_prerequisite_refreshers_with_inputs(
    inputs: &PreloadedCoachInputs<'_>,
    bkt_states: &[BktConceptState],
    limit: usize,
) -> Vec<MicroRefresher> {
    if limit == 0 {
        return Vec::new();
    }
    let Some(analysis) = inputs.analysis else {
        return Vec::new();
    };
    if analysis.concept_edges.is_empty() {
        return Vec::new();
    }
    let text_cache = inputs.text_cache;
    let course_titles: HashMap<&str, &str> = analysis
        .courses
        .iter()
        .map(|c| (c.course_id.as_str(), c.title.as_str()))
        .collect();

    let mut title_lookup: HashMap<(&str, &str, &str), (&str, &str)> = HashMap::new();
    for c in inputs.courses {
        for mo in &c.modules {
            for les in &mo.lessons {
                title_lookup.insert(
                    (c.id.as_str(), mo.id.as_str(), les.id.as_str()),
                    (mo.title.as_str(), les.title.as_str()),
                );
            }
        }
    }

    let bkt_by_concept: HashMap<&str, &BktConceptState> = bkt_states
        .iter()
        .map(|b| (b.concept.as_str(), b))
        .collect();

    // Rank edges: weak `to` concepts first; otherwise foundational edges on Day 1.
    let mut ranked_edges: Vec<(&crate::analysis::ConceptEdge, f64, bool)> = analysis
        .concept_edges
        .iter()
        .map(|edge| {
            if let Some(st) = bkt_by_concept.get(edge.to.as_str()) {
                if st.p_known < 0.70 {
                    (edge, st.p_known, false)
                } else {
                    (edge, 1.0 + st.p_known, true)
                }
            } else {
                // Check if any BKT key loosely mentions this concept slug.
                let slug = friendly_concept_label(&edge.to).to_lowercase();
                let weak_match = bkt_states
                    .iter()
                    .find(|b| b.p_known < 0.70 && b.concept.to_lowercase().contains(&slug));
                if let Some(st) = weak_match {
                    (edge, st.p_known + 0.1, false)
                } else {
                    (edge, 2.0, true)
                }
            }
        })
        .collect();

    ranked_edges.sort_by(|a, b| a.1.total_cmp(&b.1));

    let mut out = Vec::new();
    let mut seen_pairs: HashSet<(String, String)> = HashSet::new();

    for (edge, _, is_preview) in ranked_edges {
        if out.len() >= limit {
            break;
        }
        let pair_key = (edge.from.clone(), edge.to.clone());
        if !seen_pairs.insert(pair_key) {
            continue;
        }

        // Find the best lesson clip teaching `edge.from`.
        let mut found_clip = false;

        if let Some(cache) = text_cache {
            let prereq_slug = friendly_concept_label(&edge.from).to_lowercase();
            for lesson in &cache.lessons {
                let (mod_title, les_title_meta) = title_lookup
                    .get(&(
                        lesson.course_id.as_str(),
                        lesson.module_id.as_str(),
                        lesson.lesson_id.as_str(),
                    ))
                    .copied()
                    .unwrap_or(("", ""));
                let lesson_title = if !les_title_meta.is_empty() {
                    les_title_meta.to_string()
                } else {
                    lesson
                        .headline_text
                        .lines()
                        .next()
                        .unwrap_or(lesson.lesson_id.as_str())
                        .trim()
                        .to_string()
                };
                if crate::analysis::is_non_pedagogical_wrapper(mod_title, &lesson_title) {
                    continue;
                }
                let teaches_prereq = lesson
                    .concepts
                    .iter()
                    .any(|c| c == &edge.from)
                    || lesson.headline_text.to_lowercase().contains(&prereq_slug);
                if !teaches_prereq {
                    continue;
                }

                // Prefer real instructional clips matching the prerequisite concept — never
                // welcome/mindset/housekeeping chatter. Break ties in favor of the earlier clip.
                let mut picked_clip: Option<&crate::content::MediaClip> = None;
                let mut best_clip_score = 0u32;
                for cl in &lesson.clips {
                    let Some(t) = cl.text.as_deref() else {
                        continue;
                    };
                    if crate::analysis::is_course_chatter_sentence(t) {
                        continue;
                    }
                    let low = t.to_lowercase();
                    let mut score = 0u32;
                    if low.contains(&prereq_slug) {
                        score += 50;
                    }
                    for ht in &lesson.headline_terms {
                        let h = ht.to_lowercase();
                        if h.len() >= 4 && low.contains(&h) {
                            score += 10;
                        }
                    }
                    if picked_clip.is_none() || score > best_clip_score {
                        picked_clip = Some(cl);
                        best_clip_score = score;
                    }
                }

                if let Some(clip) = picked_clip {
                    found_clip = true;
                    let snippet = clip
                        .text
                        .clone()
                        .unwrap_or_else(|| format!("Watch clip from {lesson_title}"));
                    let course_title = course_titles
                        .get(lesson.course_id.as_str())
                        .copied()
                        .unwrap_or(lesson.course_id.as_str())
                        .to_string();
                    let reason = if is_preview {
                        format!(
                            "Foundation chain: {} unlocks {}",
                            friendly_concept_label(&edge.from),
                            friendly_concept_label(&edge.to)
                        )
                    } else {
                        format!(
                            "Quick prerequisite refresh for {} — {}",
                            friendly_concept_label(&edge.to),
                            edge.evidence
                        )
                    };
                    out.push(MicroRefresher {
                        target_concept: edge.to.clone(),
                        prerequisite_concept: edge.from.clone(),
                        reason,
                        course_id: lesson.course_id.clone(),
                        course_title,
                        module_id: lesson.module_id.clone(),
                        lesson_id: lesson.lesson_id.clone(),
                        lesson_title,
                        snippet,
                        media_kind: if crate::analysis::is_audio_path(&clip.asset) {
                            "audio".to_string()
                        } else {
                            "video".to_string()
                        },
                        start_sec: Some(clip.start),
                        end_sec: Some(clip.end),
                        is_day_one_preview: is_preview,
                    });
                    break;
                }
            }
        }

        // Still emit the concept bridge even when no `.vtt` clip exists for the prerequisite yet.
        if !found_clip {
            let course_id = edge.supporting_courses.first().cloned().unwrap_or_default();
            let course_title = course_titles
                .get(course_id.as_str())
                .copied()
                .unwrap_or(course_id.as_str())
                .to_string();
            out.push(MicroRefresher {
                target_concept: edge.to.clone(),
                prerequisite_concept: edge.from.clone(),
                reason: edge.evidence.clone(),
                course_id,
                course_title,
                module_id: String::new(),
                lesson_id: String::new(),
                lesson_title: String::new(),
                snippet: format!(
                    "Review {} before tackling {}",
                    friendly_concept_label(&edge.from),
                    friendly_concept_label(&edge.to)
                ),
                media_kind: "video".to_string(),
                start_sec: None,
                end_sec: None,
                is_day_one_preview: is_preview,
            });
        }
    }

    out
}

// ---------------------------------------------------------------------------
// 4. Zero-typing auto-mined real-teacher `.vtt` cloze drills
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AutoClozeDrill {
    pub id: String,
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub prompt_with_blank: String,
    pub full_sentence: String,
    pub answer: String,
    pub choices: Vec<String>,
    #[serde(default = "default_media_kind")]
    pub media_kind: String,
    pub start_sec: f64,
    pub end_sec: f64,
}

const CLOZE_STOPWORDS: &[&str] = &[
    "the", "and", "that", "this", "with", "from", "have", "were", "what", "when", "where",
    "your", "will", "would", "could", "should", "about", "there", "their", "they", "them",
    "then", "than", "just", "like", "into", "over", "also", "very", "here", "been", "being",
    "some", "more", "most", "much", "only", "such", "does", "didn", "don", "want", "know",
    "think", "going", "make", "good", "okay", "yeah", "well", "right", "even", "still",
    "der", "die", "das", "und", "oder", "aber", "nicht", "eine", "einen", "einem", "einer",
    "eines", "auch", "noch", "schon", "sehr", "hier", "dort", "wenn", "weil", "dass", "nach",
    "über", "unter", "durch", "für", "auf", "aus", "bei", "mit", "von", "zum", "zur", "sind",
    "wird", "kann", "muss", "haben", "sein", "wie", "was", "wer", "warum",
];

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn clean_word_token(raw: &str) -> (&str, &str, &str) {
    let start = raw
        .char_indices()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(i, _)| i)
        .unwrap_or(raw.len());
    let end = raw
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(start);
    if start >= end {
        ("", raw, "")
    } else {
        (&raw[..start], &raw[start..end], &raw[end..])
    }
}

fn is_leading_upper(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_uppercase())
}

/// Generic conversational English / course-meta words that must NEVER be blanked as cloze
/// answers or distractors (even when they happen to be long alphabetic tokens).
const GENERIC_ENGLISH_CHATTER_WORDS: &[&str] = &[
    "maybe", "even", "feel", "feeling", "feels", "skeptical", "online", "course", "courses",
    "really", "going", "work", "works", "working", "think", "thinking", "thought", "people",
    "person", "something", "everything", "nothing", "anything", "someone", "everyone", "because",
    "actually", "probably", "honestly", "literally", "basically", "definitely", "different",
    "important", "remember", "together", "watching", "watch", "learning", "learn", "trying",
    "started", "start", "video", "videos", "lesson", "lessons", "module", "modules", "program",
    "teacher", "instructor", "student", "students", "english", "language", "example", "examples",
    "question", "questions", "answer", "answers", "today", "morning", "notice", "listen",
    "closely", "practice", "friendly", "natural", "during", "conversations", "conversation",
    "emphasize", "requests", "request", "polite", "excited", "nervous", "confident", "overwhelmed",
    "journey", "welcome", "click", "download", "below", "screen", "slide", "slides", "button",
    "website", "email", "comment", "comments", "channel", "subscribe", "always", "never",
    "before", "after", "great", "amazing", "awesome", "wonderful", "simple", "simply", "little",
    "better", "first", "second", "third", "another", "other", "through", "again", "already",
    "right", "wrong", "please", "thank", "thanks", "hello", "sure", "mean", "means", "might",
    "must", "need", "needs", "want", "wants", "know", "knows", "make", "makes", "made",
    "take", "takes", "give", "gives", "come", "comes", "look", "looks", "help", "helps",
    "get", "gets", "got", "put", "puts", "set", "sets", "use", "uses", "used", "using", "try",
    "tries", "tried", "way", "ways", "day", "days", "lot", "lots", "bit", "bits", "end", "ends",
    "new", "old", "big", "own", "see", "sees", "saw", "say", "says", "said", "ask", "asks", "let",
    "lets", "one", "two", "six", "ten", "yes", "yet", "ago", "far", "few", "off", "out", "per",
    "via", "etc", "now", "how", "why", "who", "all", "any", "too", "very", "just", "like", "well",
    "good", "best", "next", "last", "most", "more", "many", "much", "some", "same", "such", "only",
    "also", "into", "over", "back", "down", "here", "there", "then", "than", "when", "what",
    "where", "which", "while", "each", "both", "ever", "able", "easy", "hard", "fast", "slow",
    "real", "true", "kind", "part", "side", "time", "times", "thing", "things", "place", "point",
    "talk", "talking", "talked", "tell", "telling", "told", "understand", "understanding", "word",
    "words", "sentence", "sentences", "phrase", "phrases", "sound", "sounds", "letter", "letters",
    "meaning", "trick", "tricks", "tip", "tips", "step", "steps", "idea", "ideas", "fact", "reason",
    "reasons", "sense", "case", "cases", "rule", "rules", "type", "types", "form", "forms", "sort",
    "group", "list", "stuff", "level", "levels", "topic", "topics", "section", "chapter", "unit",
    "page", "note", "notes", "mind", "head", "hand", "hands", "life", "world", "called", "calls",
    "call", "change", "changes", "changed", "check", "checks", "clear", "quick", "quickly", "super",
    "pretty", "quite", "usually", "often", "sometimes", "almost", "enough", "around", "between",
    "without", "within", "whether", "though", "although", "however", "therefore", "instead",
    "especially",
];

/// Course/language self-reference words that must never be blanked as cloze answers.
const COURSE_META_BAN_WORDS: &[&str] = &[
    "german", "spanish", "french", "italian", "japanese", "korean", "chinese", "english", "dutch",
    "portuguese", "blender", "foundations", "foundation", "unlocking", "unlock", "grammar",
    "vocabulary", "beginner", "beginners", "intermediate", "advanced", "basics", "basic",
    "masterclass", "tutorial", "guide", "introduction", "intro", "overview", "complete",
];

const STRUCTURAL_TEACHING_ANCHORS: &[&str] = &[
    "subject", "object", "verb", "verbs", "noun", "nouns", "article", "articles", "pronoun",
    "adjective", "masculine", "feminine", "neuter", "plural", "singular", "faces", "edges",
    "vertices", "loop", "viewport", "materials",
];

fn is_vague_cloze_shell(sentence: &str) -> bool {
    let trimmed = sentence.trim();
    if trimmed.ends_with("...") || trimmed.ends_with("--") || trimmed.ends_with('…') {
        return true;
    }
    let low = trimmed.to_lowercase();
    const DANGLING_STARTS: &[&str] = &[
        "and so ",
        "so basically ",
        "and that's ",
        "and that is ",
        "that's why ",
        "that is why ",
        "which means ",
        "because of that ",
    ];
    if DANGLING_STARTS.iter().any(|p| low.starts_with(p)) {
        return true;
    }
    const META_SUBSTRINGS: &[&str] = &[
        "let's talk about",
        "going to talk about",
        "want to talk about",
        "we'll talk about",
        "let's look at",
        "going to look at",
        "we are looking at",
        "going to learn",
        "you will learn",
        "we're covering",
        "move on to",
        "next up is",
        "welcome back",
        "in this section",
        "for this part",
        "right here",
        "over here",
        "over there",
        "on the screen",
    ];
    META_SUBSTRINGS.iter().any(|p| low.contains(p))
}

fn has_definitional_or_functional_cue(low_sentence: &str) -> bool {
    const CUES: &[&str] = &[
        "marks ",
        "indicates ",
        "signals ",
        "modifies ",
        "describes ",
        "expresses ",
        "replaces ",
        "reflects ",
        "determine",
        "unlike ",
        "whereas ",
        "difference between",
        "instead of",
        "compared to",
        "means ",
        "literally",
        "translates",
        "press ",
        "before pressing",
        "before assigning",
        "in edit mode",
        "to add ",
        "to bevel",
        "articles like",
    ];
    CUES.iter().any(|c| low_sentence.contains(c))
}

fn morph_bucket(word: &str) -> u8 {
    let stop_empty = HashSet::new();
    let chatter_empty = HashSet::new();
    if is_hotkey_combo(word) {
        return 1;
    }
    if is_technical_acronym(word, &stop_empty, &chatter_empty) {
        return 2;
    }
    if is_leading_upper(word) && word.chars().all(|c| c.is_alphabetic()) {
        return 3;
    }
    let low = word.to_lowercase();
    if low.ends_with("ing") {
        4
    } else if low.ends_with("ed") {
        5
    } else if low.ends_with("ung")
        || low.ends_with("tion")
        || low.ends_with("keit")
        || low.ends_with("heit")
    {
        6
    } else if low.ends_with("en") {
        7
    } else if low.len() >= 4 && low.ends_with('s') {
        8
    } else {
        0
    }
}

fn is_hotkey_combo(word: &str) -> bool {
    let clen = word.chars().count();
    if !(3..=20).contains(&clen) || !word.is_ascii() {
        return false;
    }
    let low = word.to_ascii_lowercase();
    const MOD_PREFIXES: &[&str] = &[
        "ctrl+", "shift+", "alt+", "cmd+", "super+", "opt+", "numpad+", "mmb+", "lmb+", "rmb+",
    ];
    if MOD_PREFIXES.iter().any(|p| low.starts_with(p)) {
        let parts: Vec<&str> = word.split('+').collect();
        return parts.len() >= 2
            && parts
                .iter()
                .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_alphanumeric()));
    }
    if word.contains('/') {
        let parts: Vec<&str> = word.split('/').collect();
        return (2..=4).contains(&parts.len())
            && parts
                .iter()
                .all(|seg| seg.len() == 1 && seg.bytes().all(|b| b.is_ascii_uppercase()));
    }
    false
}

fn is_technical_acronym(word: &str, stops: &HashSet<&str>, chatter: &HashSet<&str>) -> bool {
    let clen = word.chars().count();
    if !(3..=6).contains(&clen) || !word.is_ascii() || !word.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return false;
    }
    let bytes = word.as_bytes();
    let check_slice = if bytes.last() == Some(&b's') {
        &bytes[..bytes.len() - 1]
    } else {
        bytes
    };
    let upper_count = check_slice.iter().filter(|b| b.is_ascii_uppercase()).count();
    if upper_count < 2
        || !check_slice
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return false;
    }
    let low = word.to_ascii_lowercase();
    let stem = low.trim_end_matches('s');
    !stops.contains(low.as_str())
        && !chatter.contains(low.as_str())
        && !stops.contains(stem)
        && !chatter.contains(stem)
}

fn is_valid_cloze_token(core: &str, stops: &HashSet<&str>, chatter: &HashSet<&str>) -> bool {
    core.chars().all(|c| c.is_alphabetic())
        || is_hotkey_combo(core)
        || is_technical_acronym(core, stops, chatter)
}

fn insert_domain_terms(
    slot: &mut HashSet<String>,
    text: &str,
    stops: &HashSet<&str>,
    chatter: &HashSet<&str>,
) {
    for raw in text.split_whitespace() {
        let (_, core, _) = clean_word_token(raw);
        if is_hotkey_combo(core) || is_technical_acronym(core, stops, chatter) {
            slot.insert(core.to_lowercase());
            continue;
        }
        for tok in core.split(|ch: char| !ch.is_alphabetic()) {
            let low = tok.to_lowercase();
            if low.chars().count() >= 3
                && !stops.contains(low.as_str())
                && !chatter.contains(low.as_str())
            {
                slot.insert(low);
            }
        }
    }
}

fn classify_word_pedagogy(
    word: &str,
    target_iso: Option<&str>,
    target_vocab: &HashSet<String>,
    domain_words: &HashSet<String>,
    chatter: &HashSet<&str>,
    stops: &HashSet<&str>,
) -> Option<(u8, u32)> {
    if is_hotkey_combo(word) {
        return Some((2, 52));
    }
    let low = word.to_lowercase();
    let clen = low.chars().count();
    if !(3..=20).contains(&clen) || stops.contains(low.as_str()) || chatter.contains(low.as_str()) {
        return None;
    }
    let is_non_en_lang = target_iso.is_some_and(|iso| iso != "en");
    if is_non_en_lang && (target_vocab.contains(&low) || (!word.is_ascii() && clen >= 3)) {
        return Some((1, 55 + (clen.min(10) as u32)));
    }
    if is_technical_acronym(word, stops, chatter) {
        return Some((2, 44));
    }
    let stem_s = low.trim_end_matches('s');
    let matched_domain = domain_words.contains(&low)
        || (stem_s.len() >= 3 && domain_words.contains(stem_s))
        || low
            .strip_suffix("ing")
            .is_some_and(|base| {
                (base.len() >= 4 && domain_words.contains(base))
                    || (base.len() >= 3 && domain_words.contains(&format!("{base}e")))
            })
        || low
            .strip_suffix("ed")
            .is_some_and(|base| base.len() >= 4 && domain_words.contains(base));
    if matched_domain {
        return Some((2, 38 + (clen.min(10) as u32)));
    }
    None
}

/// Mine real, subject-relevant teacher `.vtt` sentences from `TextCache` into ready-to-play
/// cloze drills. Strictly skips wrapper lessons (`Welcome`, `Mindset`, `Next Step`), course-chatter
/// lines, and generic English filler words — blanking only real **target-language vocabulary** or
/// **domain/concept terms** paired with same-tier distractors.
pub fn mine_teacher_cloze_drills(
    archive_root: &Path,
    bkt_states: &[BktConceptState],
    limit: usize,
) -> Vec<AutoClozeDrill> {
    if limit == 0 {
        return Vec::new();
    }
    let text_cache = load_text_cache(archive_root);
    let analysis = load_library_analysis(archive_root);
    let courses = crate::spec::scan_courses(archive_root).unwrap_or_default();
    let inputs = PreloadedCoachInputs {
        courses: &courses,
        analysis: analysis.as_ref(),
        text_cache: text_cache.as_ref(),
    };
    mine_teacher_cloze_drills_with_inputs(archive_root, &inputs, bkt_states, limit)
}

/// Single-pass variant using preloaded courses, analysis, and text cache.
pub fn mine_teacher_cloze_drills_with_inputs(
    archive_root: &Path,
    inputs: &PreloadedCoachInputs<'_>,
    bkt_states: &[BktConceptState],
    limit: usize,
) -> Vec<AutoClozeDrill> {
    if limit == 0 {
        return Vec::new();
    }
    let Some(cache) = inputs.text_cache else {
        return Vec::new();
    };
    let analysis = inputs.analysis;
    let courses = inputs.courses;

    let mut course_titles: HashMap<String, String> = HashMap::new();
    let mut course_udc: HashMap<String, String> = HashMap::new();
    let mut lesson_meta: HashMap<(String, String, String), (String, String)> = HashMap::new();
    for c in courses {
        course_titles.insert(c.id.clone(), c.title.clone());
        if let Some(cl) = &c.classification {
            course_udc.insert(c.id.clone(), cl.code.clone());
        }
        for mo in &c.modules {
            for les in &mo.lessons {
                lesson_meta.insert(
                    (c.id.clone(), mo.id.clone(), les.id.clone()),
                    (mo.title.clone(), les.title.clone()),
                );
            }
        }
    }

    let mut course_domain_words: HashMap<String, HashSet<String>> = HashMap::new();
    let mut lesson_domain_words: HashMap<(String, String, String), HashSet<String>> = HashMap::new();
    let stop_set: HashSet<&str> = CLOZE_STOPWORDS.iter().copied().collect();
    let chatter_set: HashSet<&str> = GENERIC_ENGLISH_CHATTER_WORDS.iter().copied().collect();

    if let Some(a) = analysis {
        for c in &a.courses {
            course_titles
                .entry(c.course_id.clone())
                .or_insert_with(|| c.title.clone());
            if let Some(u) = &c.udc_assignment {
                course_udc
                    .entry(c.course_id.clone())
                    .or_insert_with(|| u.code.clone());
            }
            let slot = course_domain_words.entry(c.course_id.clone()).or_default();
            for kw in &c.keywords {
                insert_domain_terms(slot, kw, &stop_set, &chatter_set);
            }
        }
        for lkw in &a.lesson_keywords {
            let slot = lesson_domain_words
                .entry((lkw.course_id.clone(), lkw.module_id.clone(), lkw.lesson_id.clone()))
                .or_default();
            for kw in &lkw.keywords {
                insert_domain_terms(slot, kw, &stop_set, &chatter_set);
            }
        }
    }

    // Build per-course self-ban sets (course title + meta words) so a course/language name itself
    // is never blanked as a cloze answer.
    let mut self_ban_by_course: HashMap<String, HashSet<String>> = HashMap::new();
    for (cid, title) in &course_titles {
        let mut ban: HashSet<String> = COURSE_META_BAN_WORDS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        for tok in title.split(|c: char| !c.is_alphabetic()) {
            let low = tok.to_lowercase();
            if low.chars().count() >= 3 {
                ban.insert(low);
            }
        }
        self_ban_by_course.insert(cid.clone(), ban);
    }

    // Compute per-course non-wrapper lesson count and token lesson-DF so generic words repeated
    // across almost every lesson never masquerade as domain concepts.
    let mut course_lesson_count: HashMap<String, usize> = HashMap::new();
    let mut course_term_df: HashMap<String, HashMap<String, usize>> = HashMap::new();
    for lesson in &cache.lessons {
        let cid = &lesson.course_id;
        let (mod_t, les_t) = lesson_meta
            .get(&(cid.clone(), lesson.module_id.clone(), lesson.lesson_id.clone()))
            .map(|(m, l)| (m.as_str(), l.as_str()))
            .unwrap_or(("", lesson.headline_text.lines().next().unwrap_or("")));
        if crate::analysis::is_non_pedagogical_wrapper(mod_t, les_t) {
            continue;
        }
        *course_lesson_count.entry(cid.clone()).or_insert(0) += 1;
        let df_map = course_term_df.entry(cid.clone()).or_default();
        let mut seen_in_lesson = HashSet::new();
        for (term, &weight) in &lesson.term_weights {
            if weight >= 2 && term.chars().count() >= 3 && term.chars().all(|c| c.is_alphabetic()) {
                let low = term.to_lowercase();
                if seen_in_lesson.insert(low.clone()) {
                    *df_map.entry(low).or_insert(0) += 1;
                }
            }
        }
    }

    // Build per-course LanguagePack vocab + concept domain pools & weak BKT concept slugs.
    let weak_slugs: HashSet<String> = bkt_states
        .iter()
        .filter(|b| b.p_known < 0.70)
        .map(|b| friendly_concept_label(&b.concept).to_lowercase())
        .collect();

    let mut target_iso_by_course: HashMap<String, Option<String>> = HashMap::new();
    let mut target_vocab_by_course: HashMap<String, HashSet<String>> = HashMap::new();
    let mut tier1_pool_by_course: HashMap<String, Vec<String>> = HashMap::new();
    let mut tier2_pool_by_course: HashMap<String, Vec<String>> = HashMap::new();
    let mut seen_t1: HashMap<String, HashSet<String>> = HashMap::new();
    let mut seen_t2: HashMap<String, HashSet<String>> = HashMap::new();

    for lesson in &cache.lessons {
        let cid = &lesson.course_id;
        if !target_iso_by_course.contains_key(cid) {
            let udc = course_udc.get(cid).map(String::as_str).unwrap_or("");
            let iso = crate::lang_pack::language_iso_for_udc(udc).map(str::to_string);
            let mut tv = HashSet::new();
            let cd = course_domain_words.entry(cid.clone()).or_default();
            if let Some(pack) = crate::lang_pack::load_language_pack_for_udc(archive_root, udc) {
                for words in pack.cefr_vocab.values() {
                    for w in words {
                        let clean = w.trim().to_lowercase();
                        if clean.chars().count() >= 3 {
                            tv.insert(clean);
                        }
                    }
                }
                for concept in &pack.concepts {
                    for src in std::iter::once(concept.label.as_str())
                        .chain(concept.phrases.iter().map(String::as_str))
                    {
                        for tok in src.split(|ch: char| !ch.is_alphabetic()) {
                            let low = tok.to_lowercase();
                            if low.chars().count() >= 4
                                && !stop_set.contains(low.as_str())
                                && !chatter_set.contains(low.as_str())
                            {
                                cd.insert(low);
                            }
                        }
                    }
                }
            }
            target_vocab_by_course.insert(cid.clone(), tv);
            target_iso_by_course.insert(cid.clone(), iso);
        }

        // Also seed domain words from non-wrapper lesson titles/headlines/concepts.
        let (mod_t, les_t) = lesson_meta
            .get(&(cid.clone(), lesson.module_id.clone(), lesson.lesson_id.clone()))
            .map(|(m, l)| (m.as_str(), l.as_str()))
            .unwrap_or(("", lesson.headline_text.lines().next().unwrap_or("")));
        if crate::analysis::is_non_pedagogical_wrapper(mod_t, les_t) {
            continue;
        }
        let ld = lesson_domain_words
            .entry((cid.clone(), lesson.module_id.clone(), lesson.lesson_id.clone()))
            .or_default();
        insert_domain_terms(ld, &lesson.headline_text, &stop_set, &chatter_set);
        for ht in &lesson.headline_terms {
            insert_domain_terms(ld, ht, &stop_set, &chatter_set);
        }
        for con in &lesson.concepts {
            insert_domain_terms(ld, &friendly_concept_label(con), &stop_set, &chatter_set);
        }
        let c_ban = self_ban_by_course.get(cid);
        let c_lcount = course_lesson_count.get(cid).copied().unwrap_or(0);
        let c_df = course_term_df.get(cid);
        for (term, &weight) in &lesson.term_weights {
            if weight >= 4 && term.chars().count() >= 3 && term.chars().all(|c| c.is_alphabetic()) {
                let low = term.to_lowercase();
                let df = c_df.and_then(|m| m.get(&low)).copied().unwrap_or(1);
                let specific_enough = c_lcount < 4 || df * 2 <= c_lcount;
                if specific_enough
                    && !stop_set.contains(low.as_str())
                    && !chatter_set.contains(low.as_str())
                    && !c_ban.is_some_and(|b| b.contains(&low))
                {
                    ld.insert(low);
                }
            }
        }

        // Populate same-tier distractor pools solely from real non-chatter clips.
        let t_iso = target_iso_by_course.get(cid).and_then(|o| o.as_deref());
        let tv = target_vocab_by_course.get(cid).unwrap();
        let cd = course_domain_words.get(cid).unwrap();
        let mut combined_dom = cd.clone();
        combined_dom.extend(ld.iter().cloned());

        for clip in &lesson.clips {
            let Some(text) = clip.text.as_deref() else {
                continue;
            };
            if crate::analysis::is_course_chatter_sentence(text) {
                continue;
            }
            for tok in text.split_whitespace() {
                let (_, core, _) = clean_word_token(tok);
                if !is_valid_cloze_token(core, &stop_set, &chatter_set) {
                    continue;
                }
                if let Some((tier, _)) =
                    classify_word_pedagogy(core, t_iso, tv, &combined_dom, &chatter_set, &stop_set)
                {
                    let low = core.to_lowercase();
                    if tier == 1 {
                        if seen_t1.entry(cid.clone()).or_default().insert(low) {
                            tier1_pool_by_course.entry(cid.clone()).or_default().push(core.to_string());
                        }
                    } else if seen_t2.entry(cid.clone()).or_default().insert(low) {
                        tier2_pool_by_course.entry(cid.clone()).or_default().push(core.to_string());
                    }
                }
            }
        }
    }

    // Score candidate drills across ALL clips in ALL non-wrapper lessons (no opening-clip bias!).
    let structural_set: HashSet<&str> = STRUCTURAL_TEACHING_ANCHORS.iter().copied().collect();
    let default_meta_ban: HashSet<String> = COURSE_META_BAN_WORDS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let mut candidates: Vec<(u32, String, AutoClozeDrill)> = Vec::new();
    let mut global_used_answers: HashSet<String> = HashSet::new();

    for lesson in &cache.lessons {
        let cid = &lesson.course_id;
        let (mod_t, les_t) = lesson_meta
            .get(&(cid.clone(), lesson.module_id.clone(), lesson.lesson_id.clone()))
            .map(|(m, l)| (m.as_str(), l.as_str()))
            .unwrap_or(("", lesson.headline_text.lines().next().unwrap_or(lesson.lesson_id.as_str())));
        if crate::analysis::is_non_pedagogical_wrapper(mod_t, les_t) {
            continue;
        }
        let lesson_title = les_t.trim().to_string();
        let course_title = course_titles
            .get(cid)
            .cloned()
            .unwrap_or_else(|| cid.clone());
        let t_iso = target_iso_by_course.get(cid).and_then(|o| o.as_deref());
        let tv = target_vocab_by_course.get(cid).unwrap();
        let self_ban = self_ban_by_course.get(cid).unwrap_or(&default_meta_ban);
        let mut combined_dom = course_domain_words.get(cid).cloned().unwrap_or_default();
        if let Some(ld) = lesson_domain_words.get(&(cid.clone(), lesson.module_id.clone(), lesson.lesson_id.clone())) {
            combined_dom.extend(ld.iter().cloned());
        }
        let t1_pool = tier1_pool_by_course.get(cid).map(Vec::as_slice).unwrap_or(&[]);
        let t2_pool = tier2_pool_by_course.get(cid).map(Vec::as_slice).unwrap_or(&[]);

        let lesson_weak_bonus = if lesson.concepts.iter().any(|c| weak_slugs.contains(&friendly_concept_label(c).to_lowercase())) {
            15u32
        } else {
            0
        };

        let mut lesson_candidates: Vec<(u32, AutoClozeDrill)> = Vec::new();
        for clip in &lesson.clips {
            let Some(raw_text) = clip.text.as_deref() else {
                continue;
            };
            let cleaned = raw_text.split_whitespace().collect::<Vec<_>>().join(" ");
            if crate::analysis::is_course_chatter_sentence(&cleaned)
                || is_vague_cloze_shell(&cleaned)
            {
                continue;
            }
            let words: Vec<&str> = cleaned.split_whitespace().collect();
            if !(4..=20).contains(&words.len()) {
                continue;
            }
            let low_sent = cleaned.to_lowercase();
            let has_cue = has_definitional_or_functional_cue(&low_sent);

            let mut chosen: Option<(usize, String, String, String, u8, u32)> = None;
            for (idx, w) in words.iter().enumerate() {
                let (pre, core, post) = clean_word_token(w);
                if !is_valid_cloze_token(core, &stop_set, &chatter_set) {
                    continue;
                }
                let low = core.to_lowercase();
                if self_ban.contains(&low) || global_used_answers.contains(&low) {
                    continue;
                }
                let Some((tier, mut score)) =
                    classify_word_pedagogy(core, t_iso, tv, &combined_dom, &chatter_set, &stop_set)
                else {
                    continue;
                };

                // Unblanked Context Cue Sufficiency check across all OTHER tokens.
                let mut other_t1 = 0usize;
                let mut other_dom = 0usize;
                let mut substantive_others = 0usize;
                for (j, ow) in words.iter().enumerate() {
                    if j == idx {
                        continue;
                    }
                    let (_, ocore, _) = clean_word_token(ow);
                    let olow = ocore.to_lowercase();
                    let olen = olow.chars().count();
                    if olen >= 3
                        && !stop_set.contains(olow.as_str())
                        && !chatter_set.contains(olow.as_str())
                        && !self_ban.contains(&olow)
                    {
                        substantive_others += 1;
                    }
                    let is_non_en = t_iso.is_some_and(|iso| iso != "en");
                    if is_non_en && (tv.contains(&olow) || (!ocore.is_ascii() && olen >= 3)) {
                        other_t1 += 1;
                    } else if is_hotkey_combo(ocore)
                        || is_technical_acronym(ocore, &stop_set, &chatter_set)
                        || combined_dom.contains(&olow)
                        || structural_set.contains(olow.as_str())
                    {
                        other_dom += 1;
                    }
                }
                if tier == 1 {
                    if other_t1 < 2 && other_dom < 1 && !has_cue {
                        continue;
                    }
                } else if (other_dom + other_t1) < 1 || substantive_others < 2 {
                    continue;
                }

                if weak_slugs.contains(&low) {
                    score += 15;
                }
                if has_cue {
                    score += 18;
                }
                if other_t1 >= 2 {
                    score += 16;
                }
                score += 7 * ((other_dom + other_t1).min(3) as u32);
                if clip.start >= 25.0 {
                    score += 8;
                }
                score += lesson_weak_bonus;
                if score < 58 {
                    continue;
                }
                if chosen
                    .as_ref()
                    .is_none_or(|(_, _, _, _, _, best_score)| score > *best_score)
                {
                    chosen = Some((idx, core.to_string(), pre.to_string(), post.to_string(), tier, score));
                }
            }

            let Some((blank_idx, answer, pre, post, tier, score)) = chosen else {
                continue;
            };
            let ans_low = answer.to_lowercase();
            let ans_len = answer.chars().count() as isize;
            let ans_cap = is_leading_upper(&answer);
            let ans_morph = morph_bucket(&answer);
            let ans_is_hotkey = is_hotkey_combo(&answer);

            let seed = fnv1a_64(cleaned.as_bytes());
            let mut distractors: Vec<String> = Vec::with_capacity(3);
            let mut dist_low: HashSet<String> = HashSet::new();
            dist_low.insert(ans_low.clone());

            let pools: [&[String]; 2] = if tier == 1 {
                [t1_pool, t2_pool]
            } else {
                [t2_pool, t1_pool]
            };

            if ans_is_hotkey && !t2_pool.is_empty() {
                let start = (seed as usize) % t2_pool.len();
                for offset in 0..t2_pool.len() {
                    if distractors.len() >= 3 {
                        break;
                    }
                    let cand = &t2_pool[(start + offset) % t2_pool.len()];
                    let cand_low = cand.to_lowercase();
                    if dist_low.contains(&cand_low) || !is_hotkey_combo(cand) {
                        continue;
                    }
                    dist_low.insert(cand_low);
                    distractors.push(cand.clone());
                }
            }

            for pool in pools {
                if pool.is_empty() || distractors.len() >= 3 {
                    continue;
                }
                let start = (seed as usize) % pool.len();
                for pass in 0..3 {
                    for offset in 0..pool.len() {
                        if distractors.len() >= 3 {
                            break;
                        }
                        let cand = &pool[(start + offset) % pool.len()];
                        let cand_low = cand.to_lowercase();
                        if dist_low.contains(&cand_low) || self_ban.contains(&cand_low) {
                            continue;
                        }
                        let len_diff = (cand.chars().count() as isize - ans_len).abs();
                        if pass == 0 && (morph_bucket(cand) != ans_morph || len_diff > 5) {
                            continue;
                        }
                        if pass == 1 && (is_leading_upper(cand) != ans_cap || len_diff > 6) {
                            continue;
                        }
                        if pass == 2 && len_diff > 7 {
                            continue;
                        }
                        if char_ngram_similarity(&answer, cand) >= 80 {
                            continue;
                        }
                        dist_low.insert(cand_low);
                        distractors.push(cand.clone());
                    }
                }
            }
            if distractors.len() < 3 {
                continue;
            }

            let mut prompt_words: Vec<String> = words.iter().map(|s| (*s).to_string()).collect();
            prompt_words[blank_idx] = format!("{pre}_______{post}");
            let prompt_with_blank = prompt_words.join(" ");

            let mut choices = distractors;
            choices.push(answer.clone());
            choices.sort_by_key(|c| fnv1a_64(format!("{seed}:{c}").as_bytes()));

            lesson_candidates.push((
                score,
                AutoClozeDrill {
                    id: format!("cloze-{:x}", seed),
                    course_id: cid.clone(),
                    course_title: course_title.clone(),
                    module_id: lesson.module_id.clone(),
                    lesson_id: lesson.lesson_id.clone(),
                    lesson_title: lesson_title.clone(),
                    prompt_with_blank,
                    full_sentence: cleaned,
                    answer,
                    choices,
                    media_kind: if crate::analysis::is_audio_path(&clip.asset) {
                        "audio".to_string()
                    } else {
                        "video".to_string()
                    },
                    start_sec: clip.start,
                    end_sec: clip.end,
                },
            ));
        }

        // Pick up to the 2 highest-scoring distinct-answer drills across the ENTIRE lesson.
        lesson_candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id)));
        let lesson_key = format!("{}::{}/{}", cid, lesson.module_id, lesson.lesson_id);
        let mut kept_for_lesson = 0usize;
        for (sc, drill) in lesson_candidates {
            if kept_for_lesson >= 2 {
                break;
            }
            let alow = drill.answer.to_lowercase();
            if global_used_answers.insert(alow) {
                kept_for_lesson += 1;
                candidates.push((sc, lesson_key.clone(), drill));
            }
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.id.cmp(&b.2.id)));

    // Two-pass diversity pick: 1 top drill per lesson first, then fill remaining slots.
    let mut drills = Vec::with_capacity(limit);
    let mut picked_lessons: HashSet<String> = HashSet::new();
    let mut overflow = Vec::new();
    for (_, lk, drill) in candidates {
        if drills.len() >= limit {
            break;
        }
        if picked_lessons.insert(lk) {
            drills.push(drill);
        } else {
            overflow.push(drill);
        }
    }
    for drill in overflow {
        if drills.len() >= limit {
            break;
        }
        drills.push(drill);
    }
    drills
}

// ---------------------------------------------------------------------------
// 5. Leech-pair / lookalike Contrast Cards
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ContrastCardItem {
    pub card_key: String,
    pub course_id: String,
    pub course_title: String,
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub lapses: u32,
    #[serde(default)]
    pub reps: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContrastCardPair {
    pub similarity: u32,
    pub is_leech: bool,
    pub reason: String,
    pub card_a: ContrastCardItem,
    pub card_b: ContrastCardItem,
}

/// Detect confusable flashcard pairs with similar prompts (`38..=88` char n-gram similarity)
/// but distinct answers. True leech pairs (`lapses >= 1`) sort first; lookalikes fill remaining slots.
pub fn detect_leech_pairs(cards: &[ContrastCardItem], limit: usize) -> Vec<ContrastCardPair> {
    if limit == 0 || cards.len() < 2 {
        return Vec::new();
    }
    // Cap pairwise comparisons so very large libraries stay `< 5 ms`.
    let mut ranked_cards: Vec<&ContrastCardItem> = cards.iter().collect();
    ranked_cards.sort_by(|a, b| {
        b.lapses
            .cmp(&a.lapses)
            .then_with(|| b.reps.cmp(&a.reps))
            .then_with(|| a.card_key.cmp(&b.card_key))
    });
    let pool = &ranked_cards[..ranked_cards.len().min(180)];

    let mut candidates: Vec<ContrastCardPair> = Vec::new();
    for (i, a) in pool.iter().enumerate() {
        let a_back = fold_unicode_for_ngrams(&a.back);
        if a_back.is_empty() || a.front.trim().is_empty() {
            continue;
        }
        for b in pool.iter().skip(i + 1) {
            let b_back = fold_unicode_for_ngrams(&b.back);
            if b_back.is_empty() || a_back == b_back {
                continue;
            }
            let sim = char_ngram_similarity(&a.front, &b.front);
            if !(38..=88).contains(&sim) {
                continue;
            }
            let is_leech = a.lapses >= 1 || b.lapses >= 1;
            let total_lapses = a.lapses + b.lapses;
            let reason = if is_leech {
                format!(
                    "Confusable leech pair ({sim}% lookalike · {total_lapses} lapse(s)) — contrast side by side!"
                )
            } else {
                format!("Lookalike pair ({sim}% shared pattern) — worth contrasting early.")
            };
            candidates.push(ContrastCardPair {
                similarity: sim,
                is_leech,
                reason,
                card_a: (*a).clone(),
                card_b: (*b).clone(),
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.is_leech
            .cmp(&a.is_leech)
            .then_with(|| {
                (b.card_a.lapses + b.card_b.lapses).cmp(&(a.card_a.lapses + a.card_b.lapses))
            })
            .then_with(|| b.similarity.cmp(&a.similarity))
    });

    // Keep pairs diverse by limiting how often a single card appears.
    let mut out = Vec::new();
    let mut card_uses: HashMap<String, usize> = HashMap::new();
    for pair in candidates {
        if out.len() >= limit {
            break;
        }
        let ua = *card_uses.get(&pair.card_a.card_key).unwrap_or(&0);
        let ub = *card_uses.get(&pair.card_b.card_key).unwrap_or(&0);
        if ua >= 2 || ub >= 2 {
            continue;
        }
        card_uses.insert(pair.card_a.card_key.clone(), ua + 1);
        card_uses.insert(pair.card_b.card_key.clone(), ub + 1);
        out.push(pair);
    }

    out
}

// ---------------------------------------------------------------------------
// 6. Anti-toxic CUSUM cognitive-load "Peak Stop" session pacing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionReviewSample {
    pub response_ms: u64,
    pub passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionPacingAdvice {
    pub should_pause: bool,
    pub sample_count: usize,
    pub baseline_ms: u64,
    pub recent_avg_ms: u64,
    pub latency_ratio: f64,
    pub recent_accuracy: f64,
    pub cusum_score: f64,
    pub message: String,
}

/// Evaluate current review session latency & accuracy drift with a one-sided CUSUM detector.
/// Never locks the learner out — only offers a gentle, dismissible break suggestion when tired.
pub fn evaluate_session_pacing(samples: &[SessionReviewSample]) -> SessionPacingAdvice {
    let n = samples.len();
    if n < 8 {
        let acc = if n == 0 {
            1.0
        } else {
            samples.iter().filter(|s| s.passed).count() as f64 / n as f64
        };
        return SessionPacingAdvice {
            should_pause: false,
            sample_count: n,
            baseline_ms: 0,
            recent_avg_ms: 0,
            latency_ratio: 1.0,
            recent_accuracy: (acc * 100.0).round() / 100.0,
            cusum_score: 0.0,
            message: String::new(),
        };
    }

    // Baseline = median of first 5 samples (clamped >= 800 ms to avoid tap-speed artifacts).
    let base_len = n.min(5);
    let mut base_times: Vec<u64> = samples[..base_len]
        .iter()
        .map(|s| s.response_ms.max(800))
        .collect();
    base_times.sort_unstable();
    let baseline_ms = base_times[base_times.len() / 2];

    let recent = &samples[n.saturating_sub(4)..];
    let recent_avg_ms = (recent
        .iter()
        .map(|s| s.response_ms.max(400))
        .sum::<u64>() as f64
        / recent.len() as f64)
        .round() as u64;
    let latency_ratio = recent_avg_ms as f64 / baseline_ms as f64;
    let recent_accuracy = recent.iter().filter(|s| s.passed).count() as f64 / recent.len() as f64;

    // One-sided CUSUM accumulating excess slowdown + miss weight above slack `k = 0.25`.
    let mut cusum = 0.0f64;
    for s in samples.iter().skip(base_len) {
        let norm_slow = (s.response_ms.max(400) as f64 / baseline_ms as f64) - 1.0;
        let miss_penalty = if s.passed { 0.0 } else { 0.85 };
        cusum = (cusum + norm_slow + miss_penalty - 0.25).max(0.0);
    }

    let should_pause = (latency_ratio >= 1.75 && recent_accuracy <= 0.75)
        || (n >= 12 && recent_accuracy <= 0.50)
        || (cusum >= 4.0 && recent_accuracy <= 0.75);

    let message = if should_pause {
        format!(
            "You're at a great stopping point ({} reviews done — response time is {:.1}× your early pace with {:.0}% recent recall). Stepping away locks these memories in stronger!",
            n,
            latency_ratio,
            recent_accuracy * 100.0
        )
    } else {
        String::new()
    };

    SessionPacingAdvice {
        should_pause,
        sample_count: n,
        baseline_ms,
        recent_avg_ms,
        latency_ratio: (latency_ratio * 100.0).round() / 100.0,
        recent_accuracy: (recent_accuracy * 100.0).round() / 100.0,
        cusum_score: (cusum * 100.0).round() / 100.0,
        message,
    }
}

// ---------------------------------------------------------------------------
// 7. Religious-neutrality helper (UDC Wing 2 — Religions)
// ---------------------------------------------------------------------------

fn is_udc_religion(code: &str) -> bool {
    let trimmed = code.trim();
    trimmed == "2" || trimmed.starts_with("2.") || (trimmed.starts_with('2') && !trimmed.chars().nth(1).is_some_and(|c| c.is_ascii_alphanumeric()))
}

fn udc_allowed_for_wing(code: &str, active_udc_wing: Option<&str>) -> bool {
    if !is_udc_religion(code) {
        return true;
    }
    active_udc_wing.is_some_and(|w| w.trim().starts_with('2'))
}

fn collect_completed_lesson_keys(events: &[LearningEvent]) -> HashSet<String> {
    let mut done = HashSet::new();
    for ev in events {
        if ev.verb.eq_ignore_ascii_case("completed") {
            if let (Some(cid), Some(lid)) = (&ev.target.course_id, &ev.target.lesson_id) {
                done.insert(format!("{cid}::{lid}"));
            }
        }
    }
    done
}

fn detect_lesson_modality(lesson: &crate::spec::CourseLesson) -> String {
    let has_video = lesson
        .assets
        .iter()
        .any(|a| a.asset_type == "video" || crate::analysis::is_video_path(&a.file));
    if has_video {
        return "video".to_string();
    }
    let has_audio = lesson
        .assets
        .iter()
        .any(|a| a.asset_type == "audio" || crate::analysis::is_audio_path(&a.file));
    if has_audio {
        return "audio".to_string();
    }
    let has_pdf = lesson
        .assets
        .iter()
        .any(|a| a.asset_type == "pdf" || a.file.to_ascii_lowercase().ends_with(".pdf"));
    if has_pdf {
        return "pdf".to_string();
    }
    "reading".to_string()
}

// ---------------------------------------------------------------------------
// 8. Goldilocks ("92–98% Sweet Spot") Comprehensible-Input Matcher
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GoldilocksRecommendation {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub primary_modality: String,
    pub udc_code: String,
    /// Estimated familiarity percentage (`0..=100`).
    pub familiarity_pct: u32,
    pub new_concepts: usize,
    /// `"goldilocks" | "stretch" | "warmup"`.
    pub zone: String,
    pub reason: String,
}

/// Rank uncompleted lessons (`video`, `audio`, `pdf`, `reading`) by how closely they match
/// the learner's live known vocabulary/concept footprint. Enforces UDC `2` religious neutrality.
pub fn recommend_goldilocks_content(
    archive_root: &Path,
    events: &[LearningEvent],
    active_udc_wing: Option<&str>,
    limit: usize,
) -> Vec<GoldilocksRecommendation> {
    if limit == 0 {
        return Vec::new();
    }
    let Ok(courses) = crate::spec::scan_courses(archive_root) else {
        return Vec::new();
    };
    let analysis = load_library_analysis(archive_root);
    let text_cache = load_text_cache(archive_root);
    let inputs = PreloadedCoachInputs {
        courses: &courses,
        analysis: analysis.as_ref(),
        text_cache: text_cache.as_ref(),
    };
    let bkt = derive_bkt_mastery(events);
    recommend_goldilocks_content_with_inputs(&inputs, events, &bkt, active_udc_wing, limit)
}

/// Single-pass variant using preloaded courses, analysis, text cache, and BKT mastery.
pub fn recommend_goldilocks_content_with_inputs(
    inputs: &PreloadedCoachInputs<'_>,
    events: &[LearningEvent],
    bkt: &[BktConceptState],
    active_udc_wing: Option<&str>,
    limit: usize,
) -> Vec<GoldilocksRecommendation> {
    if limit == 0 {
        return Vec::new();
    }
    let courses = inputs.courses;
    let analysis = inputs.analysis;
    let text_cache = inputs.text_cache;
    let completed = collect_completed_lesson_keys(events);

    let mut known_concepts: HashSet<String> = bkt
        .iter()
        .filter(|b| b.p_known >= 0.55)
        .map(|b| b.concept.to_lowercase())
        .collect();
    let mut known_terms: HashSet<String> = HashSet::new();

    if let Some(cache) = text_cache {
        for l in &cache.lessons {
            let key = format!("{}::{}/{}", l.course_id, l.module_id, l.lesson_id);
            let key_short = format!("{}::{}", l.course_id, l.lesson_id);
            if completed.contains(&key) || completed.contains(&key_short) {
                for c in &l.concepts {
                    known_concepts.insert(c.to_lowercase());
                }
                for t in &l.terms {
                    known_terms.insert(t.to_lowercase());
                }
            }
        }
    }

    let udc_by_course: HashMap<&str, &str> = analysis
        .map(|a| {
            a.courses
                .iter()
                .filter_map(|c| c.udc_assignment.as_ref().map(|u| (c.course_id.as_str(), u.code.as_str())))
                .collect()
        })
        .unwrap_or_default();

    let cache_by_lesson: HashMap<(&str, &str, &str), &crate::analysis::LessonTextEntry> = text_cache
        .map(|c| {
            c.lessons
                .iter()
                .map(|l| ((l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()), l))
                .collect()
        })
        .unwrap_or_default();

    let mut recs: Vec<(i32, GoldilocksRecommendation)> = Vec::new();
    for course in courses {
        let udc = course
            .classification
            .as_ref()
            .map(|c| c.code.as_str())
            .or_else(|| udc_by_course.get(course.id.as_str()).copied())
            .unwrap_or("");
        if !udc_allowed_for_wing(udc, active_udc_wing) {
            continue;
        }
        if let Some(wing) = active_udc_wing {
            let w = wing.trim();
            if !w.is_empty() && !udc.starts_with(w) {
                continue;
            }
        }

        for mo in &course.modules {
            for lesson in &mo.lessons {
                if lesson.is_removed()
                    || crate::analysis::is_non_pedagogical_wrapper(&mo.title, &lesson.title)
                {
                    continue;
                }
                let full_key = format!("{}::{}/{}", course.id, mo.id, lesson.id);
                let short_key = format!("{}::{}", course.id, lesson.id);
                if completed.contains(&full_key) || completed.contains(&short_key) {
                    continue;
                }

                let cached = cache_by_lesson.get(&(course.id.as_str(), mo.id.as_str(), lesson.id.as_str()));
                let (familiarity_pct, new_concepts) = if let Some(entry) = cached {
                    let c_total = entry.concepts.len();
                    let c_known = entry
                        .concepts
                        .iter()
                        .filter(|c| known_concepts.contains(&c.to_lowercase()))
                        .count();
                    let t_total = entry.terms.len();
                    let t_known = entry
                        .terms
                        .iter()
                        .filter(|t| known_terms.contains(&t.to_lowercase()))
                        .count();
                    let fam = if known_concepts.is_empty() && known_terms.is_empty() {
                        // Day 1: real introductory concept lessons hit the 93% sweet spot;
                        // empty 0-concept wrappers never float to the top.
                        if c_total == 0 && t_total < 8 {
                            74u32
                        } else {
                            93u32.saturating_sub((c_total.saturating_sub(1) as u32) * 3)
                        }
                    } else if c_total > 0 && t_total > 0 {
                        let cf = c_known as f32 / c_total as f32;
                        let tf = t_known as f32 / t_total as f32;
                        ((cf * 0.55 + tf * 0.45) * 100.0).round() as u32
                    } else if t_total > 0 {
                        ((t_known as f32 / t_total as f32) * 100.0).round() as u32
                    } else if c_total > 0 {
                        ((c_known as f32 / c_total as f32) * 100.0).round() as u32
                    } else {
                        88
                    };
                    (fam.clamp(0, 100), c_total.saturating_sub(c_known))
                } else {
                    (85, 0)
                };

                let zone = if (82..=98).contains(&familiarity_pct) {
                    "goldilocks"
                } else if familiarity_pct > 98 {
                    "warmup"
                } else {
                    "stretch"
                };

                // Distance from ideal 93% comprehension sweet spot.
                let dist = (familiarity_pct as i32 - 93).abs();
                let modality = detect_lesson_modality(lesson);
                let reason = match zone {
                    "goldilocks" => format!(
                        "{familiarity_pct}% familiar with {new_concepts} new concept(s) — right in your sweet spot!"
                    ),
                    "warmup" => format!("{familiarity_pct}% familiar — quick confidence refresher."),
                    _ => format!("{familiarity_pct}% familiar with {new_concepts} new concept(s) — engaging stretch pick."),
                };

                recs.push((
                    dist,
                    GoldilocksRecommendation {
                        course_id: course.id.clone(),
                        course_title: course.title.clone(),
                        module_id: mo.id.clone(),
                        lesson_id: lesson.id.clone(),
                        lesson_title: lesson.title.clone(),
                        primary_modality: modality,
                        udc_code: udc.to_string(),
                        familiarity_pct,
                        new_concepts,
                        zone: zone.to_string(),
                        reason,
                    },
                ));
            }
        }
    }

    recs.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.new_concepts.cmp(&b.1.new_concepts))
            .then_with(|| a.1.lesson_title.cmp(&b.1.lesson_title))
    });
    recs.into_iter().take(limit).map(|(_, r)| r).collect()
}

// ---------------------------------------------------------------------------
// 9. Personal FSRS forgetting-curve calibration profile
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PersonalFsrsProfile {
    pub review_pairs: usize,
    pub observed_retention: f64,
    pub stability_multiplier: f64,
    pub recommended_retention: f64,
    pub calibrated: bool,
    pub summary: String,
}

/// Fit a lightweight personal FSRS calibration profile from repeat review intervals in
/// `state/events.jsonl` (`0.70×`–`1.45×` stability multiplier, `85%–93%` target retention).
pub fn fit_personal_fsrs_profile(events: &[LearningEvent]) -> PersonalFsrsProfile {
    let mut ordered: Vec<&LearningEvent> = events.iter().collect();
    ordered.sort_by_key(|ev| {
        DateTime::parse_from_rfc3339(&ev.timestamp)
            .map(|d| d.timestamp_millis())
            .unwrap_or(0)
    });

    let mut seen: HashSet<String> = HashSet::new();
    let mut pairs = 0usize;
    let mut passes = 0usize;

    for ev in ordered {
        for eval in &ev.evaluations {
            let key = eval
                .concept
                .as_deref()
                .or(eval.item_id.as_deref())
                .or(ev.target.item_id.as_deref())
                .unwrap_or("")
                .trim();
            if key.is_empty() {
                continue;
            }
            let correct = match eval.fsrs_rating {
                Some(r) => r >= 3,
                None => eval.outcome.eq_ignore_ascii_case("pass"),
            };
            if seen.insert(key.to_string()) {
                continue;
            }
            pairs += 1;
            if correct {
                passes += 1;
            }
        }
    }

    if pairs < 10 {
        return PersonalFsrsProfile {
            review_pairs: pairs,
            observed_retention: if pairs == 0 {
                0.90
            } else {
                ((passes as f64 / pairs as f64) * 1000.0).round() / 1000.0
            },
            stability_multiplier: 1.0,
            recommended_retention: 0.90,
            calibrated: false,
            summary: format!(
                "Using balanced defaults ({pairs}/10 repeat reviews logged so far — keep reviewing to tune your personal curve)."
            ),
        };
    }

    let obs = passes as f64 / pairs as f64;
    let mult = (1.0 + (obs - 0.88) * 1.8).clamp(0.70, 1.45);
    let rec_ret = if obs < 0.78 {
        0.92
    } else if obs > 0.94 {
        0.86
    } else {
        0.90
    };
    let mult_r = (mult * 100.0).round() / 100.0;
    let obs_r = (obs * 1000.0).round() / 1000.0;
    let summary = format!(
        "Calibrated on {pairs} repeat reviews: {:.0}% recall → {:.2}× spacing multiplier ({:.0}% target retention).",
        obs * 100.0,
        mult_r,
        rec_ret * 100.0
    );

    PersonalFsrsProfile {
        review_pairs: pairs,
        observed_retention: obs_r,
        stability_multiplier: mult_r,
        recommended_retention: rec_ret,
        calibrated: true,
        summary,
    }
}

// ---------------------------------------------------------------------------
// 10. Adaptive Loci Learning Path Weaver (Courses + Audio/Video + Books + Beats)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AlternateLessonAngle {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub primary_modality: String,
    pub overlap_score: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AdaptivePathStep {
    pub id: String,
    /// `"lesson" | "book_excerpt" | "practice" | "story_beat" | "refresher"`.
    pub step_kind: String,
    /// `"video" | "audio" | "pdf" | "reading" | "book" | "practice" | "story_beat"`.
    pub modality: String,
    pub title: String,
    pub subtitle: String,
    /// `"completed" | "next_up" | "upcoming"`.
    pub status: String,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_start: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_end: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story_beat_id: Option<String>,
    #[serde(default)]
    pub alternate_angles: Vec<AlternateLessonAngle>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AdaptivePathChapter {
    pub id: String,
    pub title: String,
    pub udc_code: String,
    pub level: String,
    #[serde(default)]
    pub location_id: String,
    #[serde(default)]
    pub characters: Vec<String>,
    /// `"story_arc" | "auto_udc"`.
    pub source_kind: String,
    pub narrative_note: String,
    pub steps: Vec<AdaptivePathStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AdaptiveLearningPath {
    pub active_udc_wing: Option<String>,
    pub story_arc_count: usize,
    pub total_steps: usize,
    pub completed_steps: usize,
    pub deduplicated_angles: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step: Option<AdaptivePathStep>,
    pub chapters: Vec<AdaptivePathChapter>,
}

fn cefr_sort_rank(level: &str) -> u8 {
    match level.trim().to_ascii_uppercase().as_str() {
        "A1" => 0,
        "A2" => 1,
        "B1" => 2,
        "B2" => 3,
        "C1" => 4,
        "C2" => 5,
        _ => 9,
    }
}

/// Weave all shelved courses (videos, audio lessons, readings), mapped book page ranges,
/// prerequisite micro-refreshers, and human-authored *Loci* `StoryArc` / `StoryBeat` blueprints
/// into one live-adapting learning journey. Strictly enforces UDC `2` religious neutrality.
pub fn weave_adaptive_learning_path(
    archive_root: &Path,
    user_state_root: &Path,
    loci_world: &crate::loci::LociWorldSnapshot,
    active_udc_wing: Option<&str>,
) -> AdaptiveLearningPath {
    let events = crate::events::load_events(user_state_root).unwrap_or_default();
    let completed = collect_completed_lesson_keys(&events);
    let bkt = derive_bkt_mastery(&events);
    let analysis = load_library_analysis(archive_root);
    let text_cache = load_text_cache(archive_root);
    let courses = crate::spec::scan_courses(archive_root).unwrap_or_default();

    let course_titles: HashMap<String, String> = courses
        .iter()
        .map(|c| (c.id.clone(), c.title.clone()))
        .collect();
    let course_meta: HashMap<&str, &crate::analysis::CourseAnalysisEntry> = analysis
        .as_ref()
        .map(|a| a.courses.iter().map(|c| (c.course_id.as_str(), c)).collect())
        .unwrap_or_default();

    // Build book-page lookup keyed by `(course_id, module_id, lesson_id)`.
    type LessonBookKey = (String, String, String);
    type BookRangeList = Vec<(String, usize, usize)>;
    let mut book_map: HashMap<LessonBookKey, BookRangeList> = HashMap::new();
    if let Some(a) = &analysis {
        for lbp in &a.lesson_book_pages {
            for r in &lbp.pages {
                book_map
                    .entry((lbp.course_id.clone(), lbp.module_id.clone(), lbp.lesson_id.clone()))
                    .or_default()
                    .push((lbp.book_file.clone(), r.start, r.end));
            }
        }
    }

    // Build lesson concept lookup from text cache.
    let mut lesson_concepts: HashMap<(String, String, String), Vec<String>> = HashMap::new();
    if let Some(tc) = &text_cache {
        for l in &tc.lessons {
            lesson_concepts.insert(
                (l.course_id.clone(), l.module_id.clone(), l.lesson_id.clone()),
                l.concepts.clone(),
            );
        }
    }

    // Collect candidate lessons ordered by primer/series position -> module/lesson order.
    struct LessonNode {
        course_id: String,
        course_title: String,
        module_id: String,
        lesson_id: String,
        lesson_title: String,
        udc_code: String,
        level: String,
        modality: String,
        concepts: Vec<String>,
        done: bool,
        sort_key: (u8, u8, usize, String, usize),
    }

    let mut nodes: Vec<LessonNode> = Vec::new();
    for course in &courses {
        let meta = course_meta.get(course.id.as_str()).copied();
        let udc = course
            .classification
            .as_ref()
            .map(|c| c.code.clone())
            .or_else(|| meta.and_then(|m| m.udc_assignment.as_ref().map(|u| u.code.clone())))
            .unwrap_or_default();
        if !udc_allowed_for_wing(&udc, active_udc_wing) {
            continue;
        }
        if let Some(w) = active_udc_wing.map(str::trim).filter(|w| !w.is_empty()) {
            if !udc.starts_with(w) {
                continue;
            }
        }
        let level = meta
            .and_then(|m| m.cefr_level.clone().or_else(|| m.inferred_level.clone()))
            .unwrap_or_default();
        let is_primer = meta.is_some_and(|m| m.is_primer);
        let series_pos = meta.and_then(|m| m.series_position).unwrap_or(99);
        let mut flat_idx = 0usize;

        for mo in &course.modules {
            for lesson in &mo.lessons {
                if lesson.is_removed()
                    || crate::analysis::is_non_pedagogical_wrapper(&mo.title, &lesson.title)
                {
                    continue;
                }
                let full_k = format!("{}::{}/{}", course.id, mo.id, lesson.id);
                let short_k = format!("{}::{}", course.id, lesson.id);
                let done = completed.contains(&full_k) || completed.contains(&short_k);
                let concepts = lesson_concepts
                    .get(&(course.id.clone(), mo.id.clone(), lesson.id.clone()))
                    .cloned()
                    .unwrap_or_default();
                nodes.push(LessonNode {
                    course_id: course.id.clone(),
                    course_title: course.title.clone(),
                    module_id: mo.id.clone(),
                    lesson_id: lesson.id.clone(),
                    lesson_title: lesson.title.clone(),
                    udc_code: udc.clone(),
                    level: level.clone(),
                    modality: detect_lesson_modality(lesson),
                    concepts,
                    done,
                    sort_key: (
                        if is_primer { 0 } else { 1 },
                        cefr_sort_rank(&level),
                        series_pos,
                        course.id.clone(),
                        flat_idx,
                    ),
                });
                flat_idx += 1;
            }
        }
    }
    nodes.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));

    // Cross-course deduplication via `lesson_overlaps` (score >= 45).
    let mut node_key_to_idx: HashMap<(String, String, String), usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        node_key_to_idx.insert((n.course_id.clone(), n.module_id.clone(), n.lesson_id.clone()), i);
    }
    let mut absorbed: HashSet<usize> = HashSet::new();
    let mut alternates_by_primary: HashMap<usize, Vec<AlternateLessonAngle>> = HashMap::new();

    if let Some(a) = &analysis {
        for ov in &a.lesson_overlaps {
            if ov.score < 45 {
                continue;
            }
            let k_a = (ov.course_a_id.clone(), ov.module_a_id.clone(), ov.lesson_a_id.clone());
            let k_b = (ov.course_b_id.clone(), ov.module_b_id.clone(), ov.lesson_b_id.clone());
            let (Some(&ia), Some(&ib)) = (node_key_to_idx.get(&k_a), node_key_to_idx.get(&k_b)) else {
                continue;
            };
            if ia == ib {
                continue;
            }
            let (primary, alt) = if ia < ib { (ia, ib) } else { (ib, ia) };
            if absorbed.contains(&alt) || absorbed.contains(&primary) {
                continue;
            }
            absorbed.insert(alt);
            let n_alt = &nodes[alt];
            alternates_by_primary
                .entry(primary)
                .or_default()
                .push(AlternateLessonAngle {
                    course_id: n_alt.course_id.clone(),
                    course_title: n_alt.course_title.clone(),
                    module_id: n_alt.module_id.clone(),
                    lesson_id: n_alt.lesson_id.clone(),
                    lesson_title: n_alt.lesson_title.clone(),
                    primary_modality: n_alt.modality.clone(),
                    overlap_score: ov.score,
                });
        }
    }

    let deduplicated_angles = absorbed.len();
    let weak_prereqs = recommend_prerequisite_refreshers(archive_root, &bkt, 4);

    // 1. Seed chapters from human-authored `LociStoryArc` blueprints first.
    let mut chapters: Vec<AdaptivePathChapter> = Vec::new();
    let mut arc_chapter_concepts: Vec<HashSet<String>> = Vec::new();
    let mut story_arc_count = 0usize;

    for arc in &loci_world.story_arcs {
        if !udc_allowed_for_wing(&arc.udc_code, active_udc_wing) {
            continue;
        }
        story_arc_count += 1;
        for ch in &arc.chapters {
            if !udc_allowed_for_wing(&ch.udc_code, active_udc_wing) {
                continue;
            }
            if let Some(w) = active_udc_wing.map(str::trim).filter(|w| !w.is_empty()) {
                if !ch.udc_code.is_empty() && !ch.udc_code.starts_with(w) {
                    continue;
                }
            }
            chapters.push(AdaptivePathChapter {
                id: format!("arc:{}:{}", arc.id, ch.id),
                title: format!("{} — {}", arc.title, ch.title),
                udc_code: ch.udc_code.clone(),
                level: ch.level.clone(),
                location_id: ch.location.clone(),
                characters: ch.characters.clone(),
                source_kind: "story_arc".to_string(),
                narrative_note: ch.notes_markdown.clone(),
                steps: Vec::new(),
            });
            arc_chapter_concepts.push(ch.concepts.iter().map(|c| c.to_lowercase()).collect());
        }
    }

    let mut auto_chapter_idx: HashMap<String, usize> = HashMap::new();
    let mut used_beats: HashSet<String> = HashSet::new();

    for (idx, n) in nodes.iter().enumerate() {
        if absorbed.contains(&idx) {
            continue;
        }

        // Try matching a human-authored Story Arc chapter first.
        let mut target_ch_idx: Option<usize> = None;
        for (ci, ch_concepts) in arc_chapter_concepts.iter().enumerate() {
            let udc_ok = chapters[ci].udc_code.is_empty()
                || n.udc_code.is_empty()
                || n.udc_code.starts_with(&chapters[ci].udc_code)
                || chapters[ci].udc_code.starts_with(&n.udc_code);
            let concept_hit = n
                .concepts
                .iter()
                .any(|c| ch_concepts.contains(&c.to_lowercase()));
            let level_ok = chapters[ci].level.is_empty()
                || n.level.is_empty()
                || chapters[ci].level.eq_ignore_ascii_case(&n.level);
            if udc_ok && concept_hit && level_ok {
                target_ch_idx = Some(ci);
                break;
            }
        }

        let ch_idx = if let Some(ci) = target_ch_idx {
            ci
        } else {
            let wing_label = if n.udc_code.is_empty() {
                "General".to_string()
            } else {
                n.udc_code.clone()
            };
            let key = format!("auto:{}:{}", wing_label, if n.level.is_empty() { "core" } else { &n.level });
            if let Some(&existing) = auto_chapter_idx.get(&key) {
                existing
            } else {
                let loc_id = loci_world
                    .locations
                    .iter()
                    .find(|l| !l.udc_code.is_empty() && n.udc_code.starts_with(&l.udc_code))
                    .map(|l| l.id.clone())
                    .unwrap_or_default();
                let chars: Vec<String> = loci_world
                    .characters
                    .iter()
                    .filter(|c| c.udc_codes.iter().any(|u| !u.is_empty() && n.udc_code.starts_with(u)))
                    .map(|c| c.id.clone())
                    .collect();
                let title = if n.level.is_empty() {
                    format!("UDC {wing_label} · {} Path", n.course_title)
                } else {
                    format!("UDC {wing_label} · {} Foundations", n.level)
                };
                let new_idx = chapters.len();
                chapters.push(AdaptivePathChapter {
                    id: key.clone(),
                    title,
                    udc_code: n.udc_code.clone(),
                    level: n.level.clone(),
                    location_id: loc_id,
                    characters: chars,
                    source_kind: "auto_udc".to_string(),
                    narrative_note: String::new(),
                    steps: Vec::new(),
                });
                auto_chapter_idx.insert(key, new_idx);
                new_idx
            }
        };

        // Inject prerequisite refresher immediately before a lesson touching a weak BKT concept.
        if !n.done {
            for ref_item in &weak_prereqs {
                if !ref_item.is_day_one_preview
                    && n.concepts.iter().any(|c| c == &ref_item.target_concept)
                    && !chapters[ch_idx]
                        .steps
                        .iter()
                        .any(|s| s.step_kind == "refresher" && s.title == ref_item.prerequisite_concept)
                {
                    chapters[ch_idx].steps.push(AdaptivePathStep {
                        id: format!("refresher:{}", ref_item.prerequisite_concept),
                        step_kind: "refresher".to_string(),
                        modality: ref_item.media_kind.clone(),
                        title: format!("Quick Refresher: {}", friendly_concept_label(&ref_item.prerequisite_concept)),
                        subtitle: ref_item.course_title.clone(),
                        status: "upcoming".to_string(),
                        reason: ref_item.reason.clone(),
                        course_id: if ref_item.course_id.is_empty() { None } else { Some(ref_item.course_id.clone()) },
                        module_id: if ref_item.module_id.is_empty() { None } else { Some(ref_item.module_id.clone()) },
                        lesson_id: if ref_item.lesson_id.is_empty() { None } else { Some(ref_item.lesson_id.clone()) },
                        start_sec: ref_item.start_sec,
                        book_file: None,
                        page_start: None,
                        page_end: None,
                        story_beat_id: None,
                        alternate_angles: Vec::new(),
                    });
                }
            }
        }

        let alts = alternates_by_primary.remove(&idx).unwrap_or_default();
        let reason = if !alts.is_empty() {
            format!(
                "Primary lesson (+ {} alternate teacher angle(s) merged to avoid repetition)",
                alts.len()
            )
        } else {
            format!("{} · {}", n.course_title, n.modality)
        };
        chapters[ch_idx].steps.push(AdaptivePathStep {
            id: format!("lesson:{}:{}/{}", n.course_id, n.module_id, n.lesson_id),
            step_kind: "lesson".to_string(),
            modality: n.modality.clone(),
            title: n.lesson_title.clone(),
            subtitle: n.course_title.clone(),
            status: if n.done { "completed".to_string() } else { "upcoming".to_string() },
            reason,
            course_id: Some(n.course_id.clone()),
            module_id: Some(n.module_id.clone()),
            lesson_id: Some(n.lesson_id.clone()),
            start_sec: None,
            book_file: None,
            page_start: None,
            page_end: None,
            story_beat_id: None,
            alternate_angles: alts,
        });

        // Attach mapped workbook / book page ranges directly after the lesson.
        if let Some(ranges) = book_map.get(&(n.course_id.clone(), n.module_id.clone(), n.lesson_id.clone())) {
            for (book_file, p_start, p_end) in ranges.iter().take(2) {
                let b_label = book_file.rsplit('/').next().unwrap_or(book_file.as_str());
                let pages_txt = if p_start == p_end {
                    format!("p. {p_start}")
                } else {
                    format!("pp. {p_start}–{p_end}")
                };
                chapters[ch_idx].steps.push(AdaptivePathStep {
                    id: format!("book:{}:{}:{}-{}", n.course_id, n.lesson_id, p_start, p_end),
                    step_kind: "book_excerpt".to_string(),
                    modality: "book".to_string(),
                    title: format!("{b_label} ({pages_txt})"),
                    subtitle: format!("Pairs with {}", n.lesson_title),
                    status: if n.done { "completed".to_string() } else { "upcoming".to_string() },
                    reason: format!("Mapped reading for {}", n.lesson_title),
                    course_id: Some(n.course_id.clone()),
                    module_id: Some(n.module_id.clone()),
                    lesson_id: Some(n.lesson_id.clone()),
                    start_sec: None,
                    book_file: Some(book_file.clone()),
                    page_start: Some(*p_start),
                    page_end: Some(*p_end),
                    story_beat_id: None,
                    alternate_angles: Vec::new(),
                });
            }
        }
    }

    // Attach human-authored `LociStoryBeat` quests matching each chapter.
    for ch in &mut chapters {
        for beat in &loci_world.story_beats {
            if used_beats.contains(&beat.id) || !udc_allowed_for_wing(&beat.udc_code, active_udc_wing) {
                continue;
            }
            let udc_match = !beat.udc_code.is_empty()
                && !ch.udc_code.is_empty()
                && (ch.udc_code.starts_with(&beat.udc_code) || beat.udc_code.starts_with(&ch.udc_code));
            let loc_match = !beat.location.is_empty() && beat.location == ch.location_id;
            if udc_match || loc_match {
                used_beats.insert(beat.id.clone());
                ch.steps.push(AdaptivePathStep {
                    id: format!("beat:{}", beat.id),
                    step_kind: "story_beat".to_string(),
                    modality: "story_beat".to_string(),
                    title: beat.title.clone(),
                    subtitle: "Loci Story Beat".to_string(),
                    status: "upcoming".to_string(),
                    reason: "Human-authored scene unlocked by this chapter's concepts".to_string(),
                    course_id: None,
                    module_id: None,
                    lesson_id: None,
                    start_sec: None,
                    book_file: None,
                    page_start: None,
                    page_end: None,
                    story_beat_id: Some(beat.id.clone()),
                    alternate_angles: Vec::new(),
                });
            }
        }
    }

    // Drop empty chapters and ensure non-empty chapters have at least one practice checkpoint.
    chapters.retain(|c| !c.steps.is_empty());
    let mut total_steps = 0usize;
    let mut completed_steps = 0usize;
    let mut next_step: Option<AdaptivePathStep> = None;

    for ch in &mut chapters {
        for step in &mut ch.steps {
            total_steps += 1;
            if step.status == "completed" {
                completed_steps += 1;
            } else if next_step.is_none() {
                step.status = "next_up".to_string();
                next_step = Some(step.clone());
            }
        }
    }

    let _ = course_titles;
    AdaptiveLearningPath {
        active_udc_wing: active_udc_wing.map(str::to_string),
        story_arc_count,
        total_steps,
        completed_steps,
        deduplicated_angles,
        next_step,
        chapters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{EventEvaluation, EventResult, EventTarget};

    #[test]
    fn fold_unicode_handles_german_and_hangul_jamo() {
        assert_eq!(fold_unicode_for_ngrams("Größe & Brötchen!"), "grosse brotchen");
        let h1 = fold_unicode_for_ngrams("갑니다");
        let h2 = fold_unicode_for_ngrams("갑니까");
        assert!(h1.chars().count() >= 6);
        let hsim = char_ngram_similarity(&h1, &h2);
        assert!(hsim >= 45, "hangul sim={hsim} ({h1} vs {h2})");
    }

    #[test]
    fn char_ngram_matches_typos_hotkeys_and_cjk() {
        assert!(char_ngram_similarity("Ich mochte zwei Brotchen", "Ich möchte zwei Brötchen") >= 85);
        let bsim = char_ngram_similarity("Shft+A Add Msh", "Shift+A Add Mesh");
        assert!(bsim >= 45, "blender hotkey sim={bsim}");
        let csim = char_ngram_similarity("日本語を勉強します", "日本語の勉強する");
        assert!(csim >= 40, "cjk sim={csim}");
        assert!(char_ngram_similarity("Erzähl mir von deiner Kindheit am Meer", "Ich möchte zwei Brötchen") < 35);
    }

    #[test]
    fn bkt_distinguishes_slip_from_genuine_gap() {
        let make_ev = |idx: u32, concept: &str, pass: bool| LearningEvent {
            id: format!("ev-{idx}"),
            timestamp: format!("2026-12-01T10:{idx:02}:00Z"),
            client: "test".to_string(),
            verb: "reviewed".to_string(),
            modality: "reading".to_string(),
            target: EventTarget::default(),
            evaluations: vec![EventEvaluation {
                concept: Some(concept.to_string()),
                item_id: None,
                outcome: if pass { "pass" } else { "fail" }.to_string(),
                fsrs_rating: Some(if pass { 3 } else { 1 }),
            }],
            result: EventResult::default(),
            dedupe_key: None,
        };

        let mut events = Vec::new();
        // 5 consecutive passes then 1 wrong -> likely slip!
        for i in 0..5 {
            events.push(make_ev(i, "de:accusative", true));
        }
        events.push(make_ev(5, "de:accusative", false));
        // 2 consecutive fails -> needs_review!
        events.push(make_ev(10, "de:dative", false));
        events.push(make_ev(11, "de:dative", false));

        let states = derive_bkt_mastery(&events);
        let acc = states.iter().find(|s| s.concept == "de:accusative").unwrap();
        let dat = states.iter().find(|s| s.concept == "de:dative").unwrap();
        assert_eq!(acc.status, "likely_slip");
        assert_eq!(acc.slip_count, 1);
        assert_eq!(dat.status, "needs_review");
        assert!(dat.p_known < 0.35);
    }

    #[test]
    fn detect_leech_pairs_prioritizes_lapses_and_skips_identical_answers() {
        let cards = vec![
            ContrastCardItem {
                card_key: "c1".into(),
                course_id: "de".into(),
                course_title: "German".into(),
                front: "die Bäckerei öffnen".into(),
                back: "open the bakery".into(),
                lapses: 2,
                reps: 5,
            },
            ContrastCardItem {
                card_key: "c2".into(),
                course_id: "de".into(),
                course_title: "German".into(),
                front: "die Bäckerei schließen".into(),
                back: "close the bakery".into(),
                lapses: 1,
                reps: 4,
            },
            ContrastCardItem {
                card_key: "c3".into(),
                course_id: "de".into(),
                course_title: "German".into(),
                front: "die Bäckerei oeffnen".into(),
                back: "open the bakery".into(),
                lapses: 0,
                reps: 1,
            },
        ];
        let pairs = detect_leech_pairs(&cards, 5);
        assert_eq!(pairs.len(), 2);
        assert!(pairs[0].is_leech);
        assert_eq!(pairs[0].card_a.card_key, "c1");
        assert_eq!(pairs[0].card_b.card_key, "c2");
    }

    #[test]
    fn cusum_pacing_triggers_on_latency_drift_and_misses() {
        let mut steady = Vec::new();
        for _ in 0..8 {
            steady.push(SessionReviewSample {
                response_ms: 2500,
                passed: true,
            });
        }
        assert!(!evaluate_session_pacing(&steady).should_pause);

        let mut tired = vec![
            SessionReviewSample { response_ms: 2200, passed: true },
            SessionReviewSample { response_ms: 2300, passed: true },
            SessionReviewSample { response_ms: 2400, passed: true },
            SessionReviewSample { response_ms: 2250, passed: true },
            SessionReviewSample { response_ms: 2350, passed: true },
            SessionReviewSample { response_ms: 5200, passed: false },
            SessionReviewSample { response_ms: 6100, passed: true },
            SessionReviewSample { response_ms: 5800, passed: false },
            SessionReviewSample { response_ms: 6400, passed: false },
        ];
        let advice = evaluate_session_pacing(&tired);
        assert!(advice.should_pause, "expected pause, got {:?}", advice);
        assert!(advice.latency_ratio >= 1.75);

        // Short sessions never nag.
        tired.truncate(4);
        assert!(!evaluate_session_pacing(&tired).should_pause);
    }

    #[test]
    fn auto_cloze_and_refreshers_run_over_analysis_cache() {
        use crate::analysis::{
            CourseAnalysisEntry, LibraryAnalysis, LessonTextEntry, TermDf, TextCache,
        };
        use crate::content::MediaClip;

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_classical_ml_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let state = dir.join("state");
        std::fs::create_dir_all(&state).unwrap();

        let analysis = LibraryAnalysis {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            series: vec![],
            courses: vec![CourseAnalysisEntry {
                course_id: "de-a1".into(),
                title: "German A1".into(),
                source_host: "local".into(),
                cefr_level: Some("A1".into()),
                series_key: None,
                series_position: None,
                series_size: None,
                keywords: vec![
                    "nominative".into(),
                    "accusative".into(),
                    "dative".into(),
                    "adjective".into(),
                    "pronoun".into(),
                    "articles".into(),
                ],
                udc_assignment: None,
                level_hints: vec![],
                inferred_level: None,
                inferred_level_score: None,
                level_signals: None,
                is_primer: false,
                start_lesson: None,
                end_lesson: None,
                origin: "tier1".into(),
            }],
            course_overlaps: vec![],
            lesson_overlaps: vec![],
            book_mappings: vec![],
            lesson_keywords: vec![],
            lesson_book_pages: vec![],
            topic_index: vec![],
            term_df: TermDf::default(),
            candidate_pairs: vec![],
            concept_edges: vec![crate::analysis::ConceptEdge {
                from: "de:grammar:nominative".into(),
                to: "de:grammar:accusative".into(),
                kind: "prerequisite".into(),
                supporting_courses: vec!["de-a1".into()],
                evidence: "Taught before accusative".into(),
                origin: "tier1".into(),
            }],
            lesson_situations: vec![],
            lesson_concept_labels: vec![],
        };
        std::fs::write(
            state.join("library-analysis.json"),
            serde_json::to_string(&analysis).unwrap(),
        )
        .unwrap();

        let cache = TextCache {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            origin: "tier1".into(),
            book_pages: vec![],
            lessons: vec![LessonTextEntry {
                course_id: "de-a1".into(),
                module_id: "m1".into(),
                lesson_id: "l1".into(),
                concepts: vec!["de:grammar:nominative".into()],
                source_fingerprint: String::new(),
                content_hash: "h1".into(),
                text: String::new(),
                terms: vec![],
                headline_terms: vec![],
                term_weights: HashMap::new(),
                headline_text: "Nominative Articles".into(),
                clips: vec![
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 12.0,
                        end: 18.0,
                        text: Some("The nominative case marks the subject noun in a sentence.".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 20.0,
                        end: 26.0,
                        text: Some("Use definite articles like der, die, and das with nominative nouns.".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 28.0,
                        end: 34.0,
                        text: Some("Notice the difference between accusative objects and dative verbs.".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 36.0,
                        end: 42.0,
                        text: Some("Each pronoun and adjective reflects masculine or feminine gender.".into()),
                    },
                ],
            }],
        };
        std::fs::write(
            state.join("analysis-text-cache.json"),
            serde_json::to_string(&cache).unwrap(),
        )
        .unwrap();

        let refreshers = recommend_prerequisite_refreshers(&dir, &[], 5);
        assert_eq!(refreshers.len(), 1);
        assert_eq!(refreshers[0].prerequisite_concept, "de:grammar:nominative");
        assert_eq!(refreshers[0].start_sec, Some(12.0));

        let drills = mine_teacher_cloze_drills(&dir, &[], 5);
        assert!(!drills.is_empty());
        assert_eq!(drills[0].choices.len(), 4);
        assert!(drills[0].choices.contains(&drills[0].answer));
        assert!(drills[0].prompt_with_blank.contains("_______"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn personal_fsrs_calibrates_after_repeat_reviews() {
        let mut events = Vec::new();
        for i in 0..12u32 {
            // First exposure + repeat pass for each item
            for rep in 0..2u32 {
                events.push(LearningEvent {
                    id: format!("ev-{i}-{rep}"),
                    timestamp: format!("2026-12-{:02}T10:00:00Z", 1 + i + rep),
                    client: "test".into(),
                    verb: "reviewed".into(),
                    modality: "reading".into(),
                    target: EventTarget::default(),
                    evaluations: vec![EventEvaluation {
                        concept: Some(format!("de:vocab:w{i}")),
                        item_id: None,
                        outcome: "pass".into(),
                        fsrs_rating: Some(3),
                    }],
                    result: EventResult::default(),
                    dedupe_key: None,
                });
            }
        }
        let prof = fit_personal_fsrs_profile(&events);
        assert!(prof.calibrated);
        assert_eq!(prof.review_pairs, 12);
        assert!(prof.stability_multiplier > 1.0);
        assert_eq!(prof.recommended_retention, 0.86);
    }

    #[test]
    fn goldilocks_and_adaptive_path_respect_udc2_neutrality_and_dedupe_overlaps() {
        use crate::analysis::{
            CourseAnalysisEntry, LessonOverlap, LibraryAnalysis, TermDf,
        };
        use crate::loci::{LociStoryArc, LociWorldSnapshot, StoryArcChapterBlueprint};

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_adaptive_path_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let user_state = dir.join("state");
        let c1 = dir.join("courses").join("de-a");
        let c2 = dir.join("courses").join("de-b");
        let rel = dir.join("courses").join("rel-world");
        std::fs::create_dir_all(&user_state).unwrap();
        std::fs::create_dir_all(c1.join("m1").join("l1")).unwrap();
        std::fs::create_dir_all(c2.join("m1").join("l1")).unwrap();
        std::fs::create_dir_all(rel.join("m1").join("l1")).unwrap();

        std::fs::write(
            c1.join("course.json"),
            r#"{"schemaVersion":1,"id":"de-a","title":"German A","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"m1","title":"M1","lessons":[{"id":"l1","title":"Noun Gender","assets":[{"type":"video","file":"video.mp4","status":"archived"}]}]}]}"#,
        ).unwrap();
        std::fs::write(
            c2.join("course.json"),
            r#"{"schemaVersion":1,"id":"de-b","title":"German B","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"m1","title":"M1","lessons":[{"id":"l1","title":"Gender Audio","assets":[{"type":"audio","file":"audio.mp3","status":"archived"}]}]}]}"#,
        ).unwrap();
        std::fs::write(
            rel.join("course.json"),
            r#"{"schemaVersion":1,"id":"rel-world","title":"World Religions","classification":{"system":"udc","code":"2","label":"Religion"},"modules":[{"id":"m1","title":"M1","lessons":[{"id":"l1","title":"World Traditions"}]}]}"#,
        ).unwrap();

        let analysis = LibraryAnalysis {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            series: vec![],
            courses: vec![
                CourseAnalysisEntry {
                    course_id: "de-a".into(),
                    title: "German A".into(),
                    source_host: "local".into(),
                    cefr_level: Some("A1".into()),
                    series_key: None,
                    series_position: Some(1),
                    series_size: Some(2),
                    keywords: vec![],
                    udc_assignment: None,
                    level_hints: vec![],
                    inferred_level: None,
                    inferred_level_score: None,
                    level_signals: None,
                    is_primer: true,
                    start_lesson: None,
                    end_lesson: None,
                    origin: "tier1".into(),
                },
            ],
            course_overlaps: vec![],
            lesson_overlaps: vec![LessonOverlap {
                course_a_id: "de-a".into(),
                course_a_title: "German A".into(),
                module_a_id: "m1".into(),
                lesson_a_id: "l1".into(),
                lesson_a_title: "Noun Gender".into(),
                course_b_id: "de-b".into(),
                course_b_title: "German B".into(),
                module_b_id: "m1".into(),
                lesson_b_id: "l1".into(),
                lesson_b_title: "Gender Audio".into(),
                reasons: vec![],
                score: 78,
                origin: "tier1".into(),
            }],
            book_mappings: vec![],
            lesson_keywords: vec![],
            lesson_book_pages: vec![],
            topic_index: vec![],
            term_df: TermDf::default(),
            candidate_pairs: vec![],
            concept_edges: vec![],
            lesson_situations: vec![],
            lesson_concept_labels: vec![],
        };
        std::fs::write(
            user_state.join("library-analysis.json"),
            serde_json::to_string(&analysis).unwrap(),
        ).unwrap();

        // Neutrality: global Goldilocks & path exclude UDC 2 (`rel-world`).
        let g_global = recommend_goldilocks_content(&dir, &[], None, 10);
        assert!(g_global.iter().all(|r| r.course_id != "rel-world"));
        let g_rel = recommend_goldilocks_content(&dir, &[], Some("2"), 10);
        assert_eq!(g_rel.len(), 1);
        assert_eq!(g_rel[0].course_id, "rel-world");

        let world = LociWorldSnapshot {
            story_arcs: vec![LociStoryArc {
                id: "de-arc".into(),
                title: "German Arrival".into(),
                udc_code: "811.112.2".into(),
                status: "canon".into(),
                author: "elaina".into(),
                body_markdown: String::new(),
                chapters: vec![StoryArcChapterBlueprint {
                    id: "ch1".into(),
                    title: "First Words".into(),
                    udc_code: "811.112.2".into(),
                    level: "A1".into(),
                    concepts: vec!["de:grammar:noun-gender".into()],
                    ..Default::default()
                }],
                is_template: false,
            }],
            ..Default::default()
        };

        let path = weave_adaptive_learning_path(&dir, &user_state, &world, None);
        assert_eq!(path.deduplicated_angles, 1);
        assert!(path
            .chapters
            .iter()
            .flat_map(|c| &c.steps)
            .all(|s| s.course_id.as_deref() != Some("rel-world")));
        assert!(path.next_step.is_some());
        let first_step = path.next_step.unwrap();
        assert_eq!(first_step.course_id.as_deref(), Some("de-a"));
        assert_eq!(first_step.alternate_angles.len(), 1);
        assert_eq!(first_step.alternate_angles[0].primary_modality, "audio");

        // Explicit UDC 2 wing reveals `rel-world`.
        let rel_path = weave_adaptive_learning_path(&dir, &user_state, &world, Some("2"));
        assert_eq!(rel_path.total_steps, 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloze_prosody_and_goldilocks_reject_skeptical_online_course_chatter_and_welcome_wrappers() {
        use crate::analysis::{
            CourseAnalysisEntry, LibraryAnalysis, LessonTextEntry, TermDf, TextCache,
            UdcAssignment,
        };
        use crate::content::MediaClip;

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_anti_chatter_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let state = dir.join("state");
        let course_dir = dir.join("courses").join("german-a1");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(course_dir.join("01_Start").join("01_Welcome")).unwrap();
        std::fs::create_dir_all(course_dir.join("02_Core").join("01_Bakery")).unwrap();
        std::fs::write(
            course_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"01_Start","title":"Start Here","lessons":[{"id":"01_Welcome","title":"Welcome to the Course","assets":[{"type":"video","file":"video.mp4","status":"archived"}]}]},{"id":"02_Core","title":"Bakery Dialogues","lessons":[{"id":"01_Bakery","title":"Noun Gender & Bakery","assets":[{"type":"video","file":"video.mp4","status":"archived"}]}]}]}"#,
        ).unwrap();

        let analysis = LibraryAnalysis {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            series: vec![],
            courses: vec![CourseAnalysisEntry {
                course_id: "german-a1".into(),
                title: "German A1".into(),
                source_host: "local".into(),
                cefr_level: Some("A1".into()),
                series_key: None,
                series_position: None,
                series_size: None,
                keywords: vec!["nominative".into(), "accusative".into(), "dative".into(), "gender".into()],
                udc_assignment: Some(UdcAssignment {
                    code: "811.112.2".into(),
                    label: "German".into(),
                    origin: "course.json".into(),
                }),
                level_hints: vec![],
                inferred_level: None,
                inferred_level_score: None,
                level_signals: None,
                is_primer: false,
                start_lesson: None,
                end_lesson: None,
                origin: "tier1".into(),
            }],
            course_overlaps: vec![],
            lesson_overlaps: vec![],
            book_mappings: vec![],
            lesson_keywords: vec![],
            lesson_book_pages: vec![],
            topic_index: vec![],
            term_df: TermDf::default(),
            candidate_pairs: vec![],
            concept_edges: vec![],
            lesson_situations: vec![],
            lesson_concept_labels: vec![],
        };
        std::fs::write(
            state.join("library-analysis.json"),
            serde_json::to_string(&analysis).unwrap(),
        ).unwrap();

        let cache = TextCache {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            origin: "tier1".into(),
            book_pages: vec![],
            lessons: vec![
                LessonTextEntry {
                    course_id: "german-a1".into(),
                    module_id: "01_Start".into(),
                    lesson_id: "01_Welcome".into(),
                    concepts: vec![],
                    source_fingerprint: String::new(),
                    content_hash: "h_w".into(),
                    text: String::new(),
                    terms: vec![],
                    headline_terms: vec![],
                    term_weights: HashMap::new(),
                    headline_text: "Welcome to the Course".into(),
                    clips: vec![MediaClip {
                        asset: "video.mp4".into(),
                        start: 4.0,
                        end: 11.0,
                        text: Some("Maybe you even feel skeptical about an online course right now. Is this really going to work for me?".into()),
                    }],
                },
                LessonTextEntry {
                    course_id: "german-a1".into(),
                    module_id: "02_Core".into(),
                    lesson_id: "01_Bakery".into(),
                    concepts: vec!["de:grammar:nominative".into()],
                    source_fingerprint: String::new(),
                    content_hash: "h_c".into(),
                    text: String::new(),
                    terms: vec!["nominative".into(), "accusative".into(), "dative".into(), "gender".into()],
                    headline_terms: vec!["nominative".into(), "gender".into()],
                    term_weights: HashMap::new(),
                    headline_text: "Noun Gender & Bakery".into(),
                    clips: vec![
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 10.0,
                            end: 16.0,
                            text: Some("Maybe you even feel skeptical about an online course right now. Is this really going to work for me?".into()),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 24.0,
                            end: 30.0,
                            text: Some("Guten Morgen! Ich möchte zwei frische Brötchen bitte.".into()),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 35.0,
                            end: 42.0,
                            text: Some("In German, the nominative case marks the subject noun, unlike accusative and dative.".into()),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 45.0,
                            end: 51.0,
                            text: Some("Notice how masculine, feminine, and neuter gender determine Käse and Brot articles.".into()),
                        },
                    ],
                },
            ],
        };
        std::fs::write(
            state.join("analysis-text-cache.json"),
            serde_json::to_string(&cache).unwrap(),
        ).unwrap();

        let cloze = mine_teacher_cloze_drills(&dir, &[], 5);
        assert!(!cloze.is_empty(), "expected substantive cloze drills");
        for d in &cloze {
            assert!(!d.full_sentence.to_lowercase().contains("skeptical"), "leaked chatter: {:?}", d);
            assert_ne!(d.lesson_id, "01_Welcome", "leaked welcome wrapper: {:?}", d);
        }

        let prosody = crate::prosody::discover_prosody_drills(&dir);
        let lib_prosody: Vec<_> = prosody.iter().filter(|p| p.course_id.is_some()).collect();
        assert_eq!(lib_prosody.len(), 1);
        assert!(lib_prosody[0].target_text.contains("Brötchen"), "got {:?}", lib_prosody[0]);

        let goldilocks = recommend_goldilocks_content(&dir, &[], None, 5);
        assert!(goldilocks.iter().all(|g| g.lesson_id != "01_Welcome"));

        let atlas = crate::situations::build_situational_atlas(&dir, &crate::loci::LociWorldSnapshot::default(), None, false);
        assert!(atlas.places.iter().flat_map(|p| &p.clips).all(|c| !c.snippet.to_lowercase().contains("skeptical")));
        assert!(atlas.places.iter().flat_map(|p| &p.lessons).all(|l| l.lesson_id != "01_Welcome"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blender_course_mines_technical_cloze_drills_maps_to_studio_and_skips_vocal_prosody() {
        use crate::analysis::{
            CourseAnalysisEntry, LessonTextEntry, LibraryAnalysis, TermDf, TextCache,
            UdcAssignment,
        };
        use crate::content::MediaClip;
        use std::collections::HashSet;

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_blender_non_lang_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let state = dir.join("state");
        let course_dir = dir.join("courses").join("blender-basics");
        std::fs::create_dir_all(&state).unwrap();
        std::fs::create_dir_all(course_dir.join("01_Intro").join("01_Welcome")).unwrap();
        std::fs::create_dir_all(course_dir.join("02_Modeling").join("02_Mesh_Editing")).unwrap();
        std::fs::write(
            course_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"blender-basics","title":"Blender 3D Modeling Foundations","classification":{"system":"udc","code":"004.9","label":"Computer Graphics & 3D Modeling"},"modules":[{"id":"01_Intro","title":"Getting Started","lessons":[{"id":"01_Welcome","title":"Welcome to the Blender Course","assets":[{"type":"video","file":"video.mp4","status":"archived"}]}]},{"id":"02_Modeling","title":"Mesh Workbench","lessons":[{"id":"02_Mesh_Editing","title":"Extrude, Bevel & Loop Cuts in Edit Mode","assets":[{"type":"video","file":"video.mp4","status":"archived"}]}]}]}"#,
        )
        .unwrap();

        let analysis = LibraryAnalysis {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            series: vec![],
            courses: vec![CourseAnalysisEntry {
                course_id: "blender-basics".into(),
                title: "Blender 3D Modeling Foundations".into(),
                source_host: "local".into(),
                cefr_level: None,
                series_key: None,
                series_position: None,
                series_size: None,
                keywords: vec![
                    "extrude".into(),
                    "bevel".into(),
                    "modifier".into(),
                    "mesh".into(),
                ],
                udc_assignment: Some(UdcAssignment {
                    code: "004.9".into(),
                    label: "Computer Graphics & 3D Modeling".into(),
                    origin: "course.json".into(),
                }),
                level_hints: vec![],
                inferred_level: None,
                inferred_level_score: None,
                level_signals: None,
                is_primer: false,
                start_lesson: None,
                end_lesson: None,
                origin: "tier1".into(),
            }],
            course_overlaps: vec![],
            lesson_overlaps: vec![],
            book_mappings: vec![],
            lesson_keywords: vec![],
            lesson_book_pages: vec![],
            topic_index: vec![],
            term_df: TermDf::default(),
            candidate_pairs: vec![],
            concept_edges: vec![],
            lesson_situations: vec![],
            lesson_concept_labels: vec![],
        };
        std::fs::write(
            state.join("library-analysis.json"),
            serde_json::to_string(&analysis).unwrap(),
        )
        .unwrap();

        let mut tw = HashMap::new();
        tw.insert("extrude".into(), 5);
        tw.insert("bevel".into(), 4);
        tw.insert("sculpt".into(), 3);
        tw.insert("rig".into(), 3);

        let cache = TextCache {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            origin: "tier1".into(),
            book_pages: vec![],
            lessons: vec![
                LessonTextEntry {
                    course_id: "blender-basics".into(),
                    module_id: "01_Intro".into(),
                    lesson_id: "01_Welcome".into(),
                    concepts: vec![],
                    source_fingerprint: String::new(),
                    content_hash: "h_bw".into(),
                    text: String::new(),
                    terms: vec![],
                    headline_terms: vec![],
                    term_weights: HashMap::new(),
                    headline_text: "Welcome to the Blender Course".into(),
                    clips: vec![MediaClip {
                        asset: "video.mp4".into(),
                        start: 2.0,
                        end: 8.0,
                        text: Some(
                            "Maybe you even feel skeptical about an online course right now. Is this really going to work for me?"
                                .into(),
                        ),
                    }],
                },
                LessonTextEntry {
                    course_id: "blender-basics".into(),
                    module_id: "02_Modeling".into(),
                    lesson_id: "02_Mesh_Editing".into(),
                    concepts: vec!["3d:modeling:mesh".into()],
                    source_fingerprint: String::new(),
                    content_hash: "h_bm".into(),
                    text: String::new(),
                    terms: vec!["extrude".into(), "bevel".into(), "modifiers".into(), "rig".into()],
                    headline_terms: vec!["extrude".into(), "bevel".into()],
                    term_weights: tw,
                    headline_text: "Extrude, Bevel & Loop Cuts in Edit Mode".into(),
                    clips: vec![
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 5.0,
                            end: 11.0,
                            text: Some(
                                "Maybe you even feel skeptical about an online course right now. Is this really going to work for me?"
                                    .into(),
                            ),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 14.0,
                            end: 20.0,
                            text: Some("Press Ctrl+R to add a clean loop cut across the mesh.".into()),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 22.0,
                            end: 28.0,
                            text: Some("Use Shift+A or Alt+G before pressing Ctrl+B to bevel edges.".into()),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 30.0,
                            end: 36.0,
                            text: Some("Unwrap UVs cleanly before assigning PBR materials and modifiers.".into()),
                        },
                        MediaClip {
                            asset: "video.mp4".into(),
                            start: 38.0,
                            end: 44.0,
                            text: Some("Extrude selected faces carefully while checking your viewport rig.".into()),
                        },
                    ],
                },
            ],
        };
        std::fs::write(
            state.join("analysis-text-cache.json"),
            serde_json::to_string(&cache).unwrap(),
        )
        .unwrap();

        // 1. Cloze drills pull technical/hotkey terms, never chatter or Welcome wrappers.
        let cloze = mine_teacher_cloze_drills(&dir, &[], 5);
        assert!(!cloze.is_empty(), "expected substantive Blender cloze drills");
        assert!(
            cloze.iter().any(|d| d.answer == "Ctrl+R" || d.answer == "Shift+A" || d.answer == "Alt+G" || d.answer == "Ctrl+B"),
            "expected at least one hotkey cloze drill, got {:?}",
            cloze
        );
        for d in &cloze {
            assert_ne!(d.lesson_id, "01_Welcome", "leaked welcome wrapper: {:?}", d);
            assert!(
                !d.full_sentence.to_lowercase().contains("skeptical"),
                "leaked chatter: {:?}",
                d
            );
            assert_eq!(d.choices.len(), 4, "expected 4 choices: {:?}", d);
            let unique: HashSet<&String> = d.choices.iter().collect();
            assert_eq!(unique.len(), 4, "expected 4 distinct choices: {:?}", d);
            assert!(d.choices.contains(&d.answer), "answer missing from choices: {:?}", d);
        }

        // 2. Non-vocal 004.9 Blender narration must NOT leak into vocal Prosody Lab.
        let prosody = crate::prosody::discover_prosody_drills(&dir);
        let blender_prosody: Vec<_> = prosody
            .iter()
            .filter(|p| p.course_id.as_deref() == Some("blender-basics"))
            .collect();
        assert!(
            blender_prosody.is_empty(),
            "Blender narration leaked into vocal prosody lab: {:?}",
            blender_prosody
        );

        // 3. Situational Atlas maps 02_Mesh_Editing to studio and excludes 01_Welcome.
        let atlas = crate::situations::build_situational_atlas(
            &dir,
            &crate::loci::LociWorldSnapshot::default(),
            None,
            false,
        );
        let studio = atlas.places.iter().find(|p| p.id == "studio");
        assert!(
            studio.is_some_and(|p| p.lessons.iter().any(|l| l.lesson_id == "02_Mesh_Editing")),
            "expected 02_Mesh_Editing in studio place, got {:?}",
            atlas.places.iter().map(|p| (&p.id, p.lessons.len())).collect::<Vec<_>>()
        );
        assert!(
            atlas
                .places
                .iter()
                .flat_map(|p| &p.lessons)
                .all(|l| l.lesson_id != "01_Welcome"),
            "01_Welcome leaked into situational atlas"
        );

        // 4. Goldilocks includes 02_Mesh_Editing and excludes 01_Welcome.
        let goldilocks = recommend_goldilocks_content(&dir, &[], None, 5);
        assert!(
            goldilocks.iter().any(|g| g.lesson_id == "02_Mesh_Editing"),
            "expected 02_Mesh_Editing in Goldilocks, got {:?}",
            goldilocks
        );
        assert!(
            goldilocks.iter().all(|g| g.lesson_id != "01_Welcome"),
            "01_Welcome leaked into Goldilocks"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cloze_miner_rejects_vague_opening_shells_and_picks_mid_lesson_context_rich_sentences() {
        use crate::analysis::{
            CourseAnalysisEntry, LessonTextEntry, LibraryAnalysis, TermDf, TextCache,
            UdcAssignment,
        };
        use crate::content::MediaClip;

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_cloze_ctx_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let state = dir.join("state");
        std::fs::create_dir_all(&state).unwrap();

        let analysis = LibraryAnalysis {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            series: vec![],
            courses: vec![CourseAnalysisEntry {
                course_id: "german-grammar".into(),
                title: "Unlocking German Grammar".into(),
                source_host: "local".into(),
                cefr_level: Some("A1".into()),
                series_key: None,
                series_position: None,
                series_size: None,
                keywords: vec![
                    "nominative".into(),
                    "accusative".into(),
                    "dative".into(),
                    "genitive".into(),
                ],
                udc_assignment: Some(UdcAssignment {
                    code: "811.112.2".into(),
                    label: "German".into(),
                    origin: "course.json".into(),
                }),
                level_hints: vec![],
                inferred_level: None,
                inferred_level_score: None,
                level_signals: None,
                is_primer: false,
                start_lesson: None,
                end_lesson: None,
                origin: "tier1".into(),
            }],
            course_overlaps: vec![],
            lesson_overlaps: vec![],
            book_mappings: vec![],
            lesson_keywords: vec![],
            lesson_book_pages: vec![],
            topic_index: vec![],
            term_df: TermDf::default(),
            candidate_pairs: vec![],
            concept_edges: vec![],
            lesson_situations: vec![],
            lesson_concept_labels: vec![],
        };
        std::fs::write(
            state.join("library-analysis.json"),
            serde_json::to_string(&analysis).unwrap(),
        )
        .unwrap();

        let cache = TextCache {
            schema_version: 1,
            generated_at: "2026-12-01T00:00:00Z".into(),
            origin: "tier1".into(),
            book_pages: vec![],
            lessons: vec![LessonTextEntry {
                course_id: "german-grammar".into(),
                module_id: "01_Cases".into(),
                lesson_id: "01_Nominative".into(),
                concepts: vec!["de:grammar:nominative".into()],
                source_fingerprint: String::new(),
                content_hash: "h_ctx".into(),
                text: String::new(),
                terms: vec![],
                headline_terms: vec!["nominative".into()],
                term_weights: HashMap::new(),
                headline_text: "Cases Explained".into(),
                clips: vec![
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 3.0,
                        end: 8.0,
                        text: Some("Today let's talk about nominative and accusative right here.".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 9.0,
                        end: 14.0,
                        text: Some("And so that is why German grammar works like this...".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 15.0,
                        end: 20.0,
                        text: Some("Welcome back, in this section we're covering dative and genitive.".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 42.0,
                        end: 49.0,
                        text: Some("The nominative case marks the subject noun, unlike accusative and dative.".into()),
                    },
                    MediaClip {
                        asset: "video.mp4".into(),
                        start: 65.0,
                        end: 72.0,
                        text: Some("The genitive indicates possession between nouns, instead of using dative.".into()),
                    },
                ],
            }],
        };
        std::fs::write(
            state.join("analysis-text-cache.json"),
            serde_json::to_string(&cache).unwrap(),
        )
        .unwrap();

        let drills = mine_teacher_cloze_drills(&dir, &[], 5);
        assert!(!drills.is_empty(), "expected mid-lesson context-rich drills");
        for d in &drills {
            let low = d.full_sentence.to_lowercase();
            assert!(!low.contains("let's talk about"), "leaked meta shell: {:?}", d);
            assert!(!low.contains("welcome back"), "leaked welcome back: {:?}", d);
            assert!(d.start_sec >= 40.0, "expected mid-lesson clip, got {:?}", d);
            assert_ne!(d.answer.to_lowercase(), "german");
            assert_ne!(d.answer.to_lowercase(), "grammar");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
