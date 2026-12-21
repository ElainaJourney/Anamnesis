//! `placement.rs` — Optional Adaptive Placement Test for Courses & UDC Curriculums.
//!
//! Lets learners skip material they already know instead of forcing everyone through Lesson 1.
//! Strictly adheres to project ethos (`AGENTS.md`):
//!   - **Zero AI-generated fake questions:** Draws strictly from real archived `*.quiz.json`
//!     questions, installed human-authored Anki decks (`FlashcardDeck`), and mined teacher
//!     `.vtt` cloze drills. For `0 MB` outline stages without downloaded quizzes/decks yet,
//!     falls back transparently to honest **Syllabus Readiness Checkpoints** (`self.assess`).
//!   - **Logarithmic adaptive bracketing:** Finds a learner's true frontier in 3–6 stages.
//!   - **Append-only `state/events.jsonl` persistence:** Marks placed-out lessons completed
//!     retroactively, records 2 `pass` evaluations per mastered concept (BKT `~0.89` `"mastered"`),
//!     and fast-forwards unreviewed beginner Anki cards (`fsrs_rating: 4`, 7-day stability) without
//!     ever mutating read-only course folders.

use crate::analysis::{load_library_analysis, load_text_cache};
use crate::classical_ml::{
    derive_bkt_mastery, mine_teacher_cloze_drills_with_inputs, PreloadedCoachInputs,
};
use crate::classification::matches_udc_branch;
use crate::curriculum::{
    find_curriculum_framework, framework_stage_order_for_family, list_curriculum_frameworks,
    match_lesson_to_curriculum_stage, materialize_curriculum_outline, CurriculumFramework,
};
use crate::decks::FlashcardDeck;
use crate::events::{
    append_events, compute_course_progress, load_events, now_iso, EventEvaluation, EventResult,
    EventTarget, LearningEvent,
};
use crate::expedition::{
    card_matches_branch, deterministic_shuffle, load_all_decks, recommend_beginner_decks_for_udc,
};
use crate::fsrs::derive_card_states;
use crate::lang_pack::load_language_pack_for_udc;
use crate::situations::{SituationCatalog, SituationMatcher};
use crate::spec::{
    list_lesson_quizzes, load_course, scan_courses, CourseLesson, CourseManifest, CourseModule,
    LessonAsset,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlacementRequest {
    #[serde(default)]
    pub course_id: Option<String>,
    #[serde(default)]
    pub udc_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlacementLessonRef {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlacementQuestion {
    pub id: String,
    pub stage_index: usize,
    /// `"choice.single"` | `"choice.multi"` | `"type.answer"` | `"self.assess"`
    pub kind: String,
    /// `"course-quiz"` | `"anki-deck"` | `"vtt-cloze"` | `"syllabus-checkpoint"`
    pub source_kind: String,
    pub source_label: String,
    pub prompt: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub correct_options: Vec<String>,
    #[serde(default)]
    pub explanation: String,
    #[serde(default)]
    pub checkpoint_topics: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlacementStage {
    pub stage_index: usize,
    pub stage_number: usize,
    pub id: String,
    pub title: String,
    pub summary: String,
    pub concept_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default)]
    pub lessons: Vec<PlacementLessonRef>,
    pub already_completed_count: usize,
    #[serde(default)]
    pub questions: Vec<PlacementQuestion>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlacementAssessment {
    /// `"course"` | `"curriculum"`
    pub scope_kind: String,
    pub title: String,
    pub subtitle: String,
    pub udc_code: String,
    #[serde(default)]
    pub course_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unshelved_framework_id: Option<String>,
    pub total_lessons: usize,
    pub objective_question_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_open_deck_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_open_deck_title: Option<String>,
    pub initial_stage_index: usize,
    #[serde(default)]
    pub stages: Vec<PlacementStage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StageOutcome {
    pub stage_index: usize,
    /// `"passed"` | `"rusty"` | `"failed"`
    pub status: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyPlacementRequest {
    pub udc_code: String,
    #[serde(default)]
    pub unshelved_framework_id: Option<String>,
    #[serde(default)]
    pub placed_out_lessons: Vec<PlacementLessonRef>,
    #[serde(default)]
    pub mastered_concepts: Vec<String>,
    #[serde(default)]
    pub recommended_start: Option<PlacementLessonRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApplyPlacementReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shelved_course_id: Option<String>,
    pub lessons_marked_completed: usize,
    pub concepts_mastered: usize,
    pub cards_fast_forwarded: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_start: Option<PlacementLessonRef>,
    pub message: String,
}

fn strip_simple_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_tag = false;
    for ch in raw.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cefr_rank(lvl: Option<&str>) -> u8 {
    match lvl.unwrap_or("").trim().to_ascii_uppercase().as_str() {
        "A0" | "PRIMER" => 0,
        "A1" => 1,
        "A2" => 2,
        "B1" => 3,
        "B2" => 4,
        "C1" => 5,
        "C2" => 6,
        _ => 3,
    }
}

fn framework_to_virtual_manifest(fw: &'static CurriculumFramework) -> CourseManifest {
    let modules = fw
        .units
        .iter()
        .map(|u| CourseModule {
            id: u.id.to_string(),
            title: format!("Unit {}: {}", u.stage_index, u.title),
            lessons: u
                .topics
                .iter()
                .map(|tp| CourseLesson {
                    id: tp.id.to_string(),
                    title: tp.title.to_string(),
                    source_url: tp.source_url.to_string(),
                    status: String::new(),
                    assets: if let Some(src) = tp.media_source {
                        vec![LessonAsset {
                            asset_type: if src.starts_with("phet:") {
                                "simulation".to_string()
                            } else if src.starts_with("pdf:") || src.starts_with("dib_kap:") {
                                "pdf".to_string()
                            } else {
                                "video".to_string()
                            },
                            file: String::new(),
                            html_file: None,
                            source_platform: Some(src.to_string()),
                            external_url: Some(tp.source_url.to_string()),
                            status: "outline".to_string(),
                        }]
                    } else {
                        Vec::new()
                    },
                })
                .collect(),
        })
        .collect();

    CourseManifest {
        schema_version: 1,
        id: fw.id.to_string(),
        title: fw.title.to_string(),
        instructor: fw.instructor.to_string(),
        subject: fw.udc_label.to_string(),
        classification: Some(crate::classification::UdcClassification {
            system: "udc".to_string(),
            code: fw.udc_code.to_string(),
            label: fw.udc_label.to_string(),
            relations: Vec::new(),
        }),
        license: fw.license.to_string(),
        source_platform: fw.provider.to_string(),
        source_url: fw.attribution_url.to_string(),
        archived_at: String::new(),
        assets: Vec::new(),
        concepts: fw.units.iter().map(|u| u.family_key.to_string()).collect(),
        requires_plugins: Vec::new(),
        modules,
    }
}

fn tokenize_words(raw: &str) -> HashSet<String> {
    raw.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3)
        .filter(|w| {
            !matches!(
                *w,
                "the" | "and" | "for" | "with" | "from" | "into" | "unit" | "module" | "lesson"
                    | "chapter" | "part" | "intro" | "introduction" | "basics" | "lecture"
                    | "course" | "overview" | "review" | "kapitel"
            )
        })
        .map(String::from)
        .collect()
}

fn initial_probe_index(total_stages: usize) -> usize {
    if total_stages <= 4 {
        0
    } else {
        (total_stages / 3).max(1).min(total_stages - 1)
    }
}

/// Deterministic logarithmic bracketing stepper for the adaptive placement test.
/// Returns `None` once the learner's frontier is precisely bracketed (or all stages are probed).
pub fn next_adaptive_stage_to_probe(
    total_stages: usize,
    outcomes: &[StageOutcome],
) -> Option<usize> {
    if total_stages == 0 {
        return None;
    }
    if outcomes.is_empty() {
        return Some(initial_probe_index(total_stages));
    }

    let mut status_by_idx: HashMap<usize, &str> = HashMap::new();
    for o in outcomes {
        if o.stage_index < total_stages {
            status_by_idx.insert(o.stage_index, o.status.as_str());
        }
    }
    if status_by_idx.is_empty() {
        return Some(initial_probe_index(total_stages));
    }

    let lowest_stop = status_by_idx
        .iter()
        .filter(|(_, s)| matches!(**s, "failed" | "rusty"))
        .map(|(i, _)| *i)
        .min();

    if let Some(stop_idx) = lowest_stop {
        if stop_idx == 0 {
            return None;
        }
        let highest_pass_below = status_by_idx
            .iter()
            .filter(|(i, s)| **i < stop_idx && **s == "passed")
            .map(|(i, _)| *i)
            .max();

        if status_by_idx.get(&stop_idx).copied() == Some("rusty")
            && (stop_idx == 0 || highest_pass_below.is_some())
        {
            return None;
        }

        if let Some(hp) = highest_pass_below {
            if stop_idx <= hp + 1 {
                return None;
            }
            let mid = (hp + stop_idx) / 2;
            return (!status_by_idx.contains_key(&mid)).then_some(mid);
        }

        let probe = stop_idx / 2;
        return (!status_by_idx.contains_key(&probe)).then_some(probe);
    }

    // All probed stages passed so far: march upward logarithmically toward the end.
    let highest_pass = status_by_idx
        .iter()
        .filter(|(_, s)| **s == "passed")
        .map(|(i, _)| *i)
        .max()?;
    if highest_pass + 1 >= total_stages {
        return None;
    }
    let next = (highest_pass + (total_stages - highest_pass).div_ceil(2)).min(total_stages - 1);
    if status_by_idx.contains_key(&next) {
        (highest_pass + 1..total_stages).find(|i| !status_by_idx.contains_key(i))
    } else {
        Some(next)
    }
}

/// Compute the 0-based recommended starting stage index (`total_stages` means placed out of all).
pub fn compute_frontier_stage(total_stages: usize, outcomes: &[StageOutcome]) -> usize {
    if total_stages == 0 {
        return 0;
    }
    if let Some(stop_idx) = outcomes
        .iter()
        .filter(|o| o.stage_index < total_stages && matches!(o.status.as_str(), "failed" | "rusty"))
        .map(|o| o.stage_index)
        .min()
    {
        return stop_idx;
    }
    if let Some(hp) = outcomes
        .iter()
        .filter(|o| o.stage_index < total_stages && o.status == "passed")
        .map(|o| o.stage_index)
        .max()
    {
        return (hp + 1).min(total_stages);
    }
    0
}

fn udc_matches_filter(code: &str, filter: &str) -> bool {
    let c = code.trim();
    let f = filter.trim();
    if f.is_empty() || c.is_empty() {
        return false;
    }
    if f.len() == 1 {
        c.starts_with(f)
    } else {
        matches_udc_branch(c, f) || matches_udc_branch(f, c)
    }
}

fn card_matches_placed_concept(
    deck: &FlashcardDeck,
    card: &crate::decks::DeckCard,
    concept_key: &str,
    udc_code: &str,
    sit_matcher: &SituationMatcher<'_>,
) -> bool {
    let ck_low = concept_key.trim().to_ascii_lowercase();
    if ck_low.is_empty() {
        return false;
    }
    if card.tags.iter().any(|t| t.trim().eq_ignore_ascii_case(&ck_low)) {
        return true;
    }
    let wing = udc_code.chars().next().unwrap_or('0');
    // Known Wing 8 families use rich synonym expansion inside `card_matches_branch`.
    if matches!(
        ck_low.as_str(),
        "cases"
            | "nouns_gender"
            | "pronunciation"
            | "verbs"
            | "sentence_structure"
            | "pronouns"
            | "prepositions"
            | "adjectives"
    ) {
        let prefixed = format!("concept:{wing}:{ck_low}:1");
        return card_matches_branch(deck, card, Some(&prefixed), sit_matcher);
    }
    // Strip generic subject prefixes (`calc_limits` -> `limits`) so `calc` never matches `Taylor series`.
    let specific_tail = match ck_low.split_once('_') {
        Some((
            "calc"
            | "la"
            | "alg"
            | "geo"
            | "stat"
            | "precalc"
            | "math"
            | "phys"
            | "chem"
            | "bio"
            | "astro"
            | "anat"
            | "elec"
            | "cook"
            | "cs"
            | "b3d"
            | "ge"
            | "phil"
            | "cog"
            | "econ"
            | "civ"
            | "edu"
            | "mus"
            | "art"
            | "film"
            | "arch"
            | "ah"
            | "wh"
            | "hist"
            | "writ"
            | "rel",
            rest,
        )) => rest,
        _ => ck_low.as_str(),
    };
    let stem = specific_tail.trim_end_matches('s');
    let hay = format!(
        "{} {} {} {}",
        card.front.to_lowercase(),
        card.back.to_lowercase(),
        card.tags.join(" ").to_lowercase(),
        card.subdeck.as_deref().unwrap_or("").to_lowercase()
    );
    if stem.len() >= 3 && hay.contains(stem) {
        return true;
    }
    let prefixed = format!("concept:{wing}:{specific_tail}:1");
    specific_tail.len() >= 4
        && specific_tail.contains('_')
        && card_matches_branch(deck, card, Some(&prefixed), sit_matcher)
}

fn deck_matches_udc_scope(deck: &FlashcardDeck, scope_udc: &str) -> bool {
    let d_udc = deck.udc_code.as_deref().unwrap_or("").trim();
    if d_udc.is_empty() || scope_udc.trim().is_empty() {
        return false;
    }
    if scope_udc.starts_with("811.") {
        return matches_udc_branch(d_udc, scope_udc);
    }
    udc_matches_filter(d_udc, scope_udc)
}

fn clean_question_options(opts: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for o in opts {
        let t = strip_simple_html(o);
        if !t.is_empty() && seen.insert(t.to_lowercase()) {
            out.push(t);
        }
    }
    out
}

/// Build an adaptive placement assessment for either a specific course (shelved or catalog outline)
/// or an entire UDC curriculum wing/branch.
pub fn build_placement_assessment(
    archive_root: &Path,
    user_state_root: &Path,
    req: &PlacementRequest,
) -> Result<PlacementAssessment, String> {
    let events = load_events(user_state_root).unwrap_or_default();
    let analysis = load_library_analysis(archive_root);
    let text_cache = load_text_cache(archive_root);
    let all_shelved = scan_courses(archive_root).unwrap_or_default();
    let sit_catalog = SituationCatalog::load(archive_root);
let sit_matcher = SituationMatcher::new(&sit_catalog);
    let loaded_decks = load_all_decks(archive_root, user_state_root);

    let course_req = req.course_id.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let udc_req = req.udc_code.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let mut scope_kind = "course".to_string();
    let title: String;
    let subtitle: String;
    let mut udc_code: String;
    let mut unshelved_framework_id: Option<String> = None;
    let mut target_courses: Vec<(CourseManifest, bool)> = Vec::new(); // (manifest, is_on_disk)

    if let Some(cid) = course_req {
        if let Ok(c) = load_course(archive_root, cid) {
            udc_code = c
                .classification
                .as_ref()
                .map(|cl| cl.code.clone())
                .unwrap_or_else(|| "001".to_string());
            title = c.title.clone();
            subtitle = format!(
                "{} placement check — skip units you already know.",
                c.classification
                    .as_ref()
                    .map(|cl| cl.label.as_str())
                    .unwrap_or("Course")
            );
            target_courses.push((c, true));
        } else if let Some(fw) = find_curriculum_framework(cid) {
            udc_code = fw.udc_code.to_string();
            title = fw.title.to_string();
            subtitle = format!(
                "Quick check before starting {} — jump straight to the right unit.",
                fw.udc_label
            );
            unshelved_framework_id = Some(fw.id.to_string());
            target_courses.push((framework_to_virtual_manifest(fw), false));
        } else {
            return Err(format!("Could not find course or curriculum outline '{cid}'."));
        }
    } else if let Some(uf) = udc_req {
        scope_kind = "curriculum".to_string();
        udc_code = uf.to_string();
        let mut matching: Vec<CourseManifest> = all_shelved
            .iter()
            .filter(|c| {
                let c_udc = c
                    .classification
                    .as_ref()
                    .map(|cl| cl.code.as_str())
                    .unwrap_or("");
                if c_udc.starts_with('2') && !uf.starts_with('2') {
                    return false;
                }
                udc_matches_filter(c_udc, uf)
            })
            .cloned()
            .collect();

        if !matching.is_empty() {
            // Order shelved courses from Primer -> CEFR/Series order -> Title.
            matching.sort_by(|a, b| {
                let meta_a = analysis
                    .as_ref()
                    .and_then(|an| an.courses.iter().find(|x| x.course_id == a.id));
                let meta_b = analysis
                    .as_ref()
                    .and_then(|an| an.courses.iter().find(|x| x.course_id == b.id));
                let primer_a = meta_a.is_some_and(|m| m.is_primer);
                let primer_b = meta_b.is_some_and(|m| m.is_primer);
                let lvl_a = cefr_rank(
                    meta_a
                        .and_then(|m| m.cefr_level.as_deref().or(m.inferred_level.as_deref())),
                );
                let lvl_b = cefr_rank(
                    meta_b
                        .and_then(|m| m.cefr_level.as_deref().or(m.inferred_level.as_deref())),
                );
                let pos_a = meta_a.and_then(|m| m.series_position).unwrap_or(99);
                let pos_b = meta_b.and_then(|m| m.series_position).unwrap_or(99);
                (!primer_a)
                    .cmp(&(!primer_b))
                    .then_with(|| lvl_a.cmp(&lvl_b))
                    .then_with(|| pos_a.cmp(&pos_b))
                    .then_with(|| a.title.cmp(&b.title))
            });
            let first_label = matching[0]
                .classification
                .as_ref()
                .map(|cl| cl.label.clone())
                .unwrap_or_else(|| format!("UDC {uf}"));
            title = format!("{first_label} Placement Test");
            subtitle = format!(
                "Covers {} shelved course(s) in order so you can start at your exact level.",
                matching.len()
            );
            if let Some(first_udc) = matching[0].classification.as_ref().map(|cl| cl.code.clone()) {
                udc_code = first_udc;
            }
            for c in matching {
                target_courses.push((c, true));
            }
        } else {
            let fws = list_curriculum_frameworks(archive_root, Some(uf), None);
            let Some(top_fw_sum) = fws.first() else {
                return Err(format!(
                    "No courses or curriculum outlines match UDC '{uf}' yet."
                ));
            };
            let fw = find_curriculum_framework(&top_fw_sum.id)
                .ok_or_else(|| "Matched framework metadata missing.".to_string())?;
            udc_code = fw.udc_code.to_string();
            title = format!("{} Placement Test", fw.udc_label);
            subtitle = format!(
                "Quick readiness check using {} before adding it to your shelf.",
                fw.title
            );
            unshelved_framework_id = Some(fw.id.to_string());
            target_courses.push((framework_to_virtual_manifest(fw), false));
        }
    } else {
        return Err("Specify either a course or a subject UDC code for placement.".to_string());
    }

    // Build lookup maps for concept mapping & completed lessons.
    let mut completed_by_course: HashMap<String, HashSet<String>> = HashMap::new();
    for (c, is_on_disk) in &target_courses {
        if *is_on_disk {
            let prog = compute_course_progress(&events, &c.id);
            completed_by_course.insert(c.id.clone(), prog.completed_lessons.into_iter().collect());
        }
    }

    let mut label_lookup: HashMap<(String, String, String), (String, String)> = HashMap::new();
    if let Some(ref an) = analysis {
        for lbl in &an.lesson_concept_labels {
            label_lookup.insert(
                (lbl.course_id.clone(), lbl.module_id.clone(), lbl.lesson_id.clone()),
                (lbl.family_key.clone(), lbl.family_title.clone()),
            );
        }
    }

    let is_lesson_done = |c_id: &str, m_id: &str, les: &CourseLesson| -> bool {
        let Some(set) = completed_by_course.get(c_id) else {
            return false;
        };
        let comp = format!("{m_id}/{}", les.id);
        set.contains(&comp)
            || set.contains(&les.id)
            || (!les.source_url.is_empty() && set.contains(les.source_url.trim()))
            || set.contains(&format!("title:{}", les.title.trim().to_lowercase()))
    };

    struct RawStage {
        id: String,
        title: String,
        summary: String,
        concept_key: String,
        level: Option<String>,
        order_key: (u8, u16, usize),
        lessons: Vec<PlacementLessonRef>,
        already_completed_count: usize,
        checkpoint_topics: Vec<String>,
        on_disk_flags: Vec<bool>,
    }

    let mut raw_stages: Vec<RawStage> = Vec::new();
    let mut stage_counter = 0usize;

    if scope_kind == "course" {
        let (course, on_disk) = &target_courses[0];
        let fw_opt = find_curriculum_framework(&course.id);
        let active_mods: Vec<&CourseModule> = course
            .modules
            .iter()
            .filter(|m| m.lessons.iter().any(|l| !l.is_removed()))
            .collect();

        // Single-module courses with 6+ lessons split into ~3-lesson checkpoints so learners can place mid-module.
        if active_mods.len() == 1 {
            let mo = active_mods[0];
            let live_lessons: Vec<&CourseLesson> =
                mo.lessons.iter().filter(|l| !l.is_removed()).collect();
            let chunk_size = if live_lessons.len() >= 6 { 3 } else { live_lessons.len().max(1) };
            for (ci, chunk) in live_lessons.chunks(chunk_size).enumerate() {
                stage_counter += 1;
                let first_title = chunk[0].title.clone();
                let fk = match_lesson_to_curriculum_stage(&udc_code, &first_title, &[])
                    .map(|m| m.family_key.to_string())
                    .unwrap_or_else(|| format!("{}:part_{}", course.id, ci + 1));
                let already_done = chunk
                    .iter()
                    .filter(|l| is_lesson_done(&course.id, &mo.id, l))
                    .count();
                let refs: Vec<PlacementLessonRef> = chunk
                    .iter()
                    .map(|l| PlacementLessonRef {
                        course_id: course.id.clone(),
                        course_title: course.title.clone(),
                        module_id: mo.id.clone(),
                        lesson_id: l.id.clone(),
                        lesson_title: l.title.clone(),
                    })
                    .collect();
                let topics = refs.iter().map(|r| r.lesson_title.clone()).collect();
                raw_stages.push(RawStage {
                    id: format!("{}:{}:p{}", course.id, mo.id, ci + 1),
                    title: if live_lessons.len() >= 6 {
                        format!("{} — Part {}", mo.title, ci + 1)
                    } else {
                        mo.title.clone()
                    },
                    summary: format!("{} lesson(s) in this section", refs.len()),
                    concept_key: fk,
                    level: None,
                    order_key: (0, ci as u16, stage_counter),
                    lessons: refs,
                    already_completed_count: already_done,
                    checkpoint_topics: topics,
                    on_disk_flags: vec![*on_disk; chunk.len()],
                });
            }
        } else {
            for (mi, mo) in active_mods.iter().enumerate() {
                let live_lessons: Vec<&CourseLesson> =
                    mo.lessons.iter().filter(|l| !l.is_removed()).collect();
                if live_lessons.is_empty() {
                    continue;
                }
                stage_counter += 1;
                let fw_unit = fw_opt.and_then(|fw| fw.units.iter().find(|u| u.id == mo.id));
                let (fk, summary, mut cp_topics) = if let Some(u) = fw_unit {
                    let kws: Vec<String> = u
                        .topics
                        .iter()
                        .map(|t| t.title.to_string())
                        .take(5)
                        .collect();
                    (u.family_key.to_string(), u.summary.to_string(), kws)
                } else {
                    let lbl_fk = live_lessons.iter().find_map(|l| {
                        label_lookup
                            .get(&(course.id.clone(), mo.id.clone(), l.id.clone()))
                            .map(|(fk, _)| fk.clone())
                    });
                    let fallback_fk = lbl_fk
                        .or_else(|| {
                            match_lesson_to_curriculum_stage(&udc_code, &mo.title, &[])
                                .map(|m| m.family_key.to_string())
                        })
                        .unwrap_or_else(|| format!("{}:{}", course.id, mo.id));
                    (
                        fallback_fk,
                        format!("{} lesson(s) in this unit", live_lessons.len()),
                        live_lessons.iter().map(|l| l.title.clone()).take(5).collect(),
                    )
                };
                if cp_topics.is_empty() {
                    cp_topics = live_lessons.iter().map(|l| l.title.clone()).take(5).collect();
                }
                let already_done = live_lessons
                    .iter()
                    .filter(|l| is_lesson_done(&course.id, &mo.id, l))
                    .count();
                let refs: Vec<PlacementLessonRef> = live_lessons
                    .iter()
                    .map(|l| PlacementLessonRef {
                        course_id: course.id.clone(),
                        course_title: course.title.clone(),
                        module_id: mo.id.clone(),
                        lesson_id: l.id.clone(),
                        lesson_title: l.title.clone(),
                    })
                    .collect();
                raw_stages.push(RawStage {
                    id: format!("{}:{}", course.id, mo.id),
                    title: mo.title.clone(),
                    summary,
                    concept_key: fk,
                    level: None,
                    order_key: (0, mi as u16, stage_counter),
                    lessons: refs,
                    already_completed_count: already_done,
                    checkpoint_topics: cp_topics,
                    on_disk_flags: vec![*on_disk; live_lessons.len()],
                });
            }
        }
    } else {
        // Curriculum mode: group lessons across ordered courses into concept stages (max 12).
        let mut by_key: HashMap<String, usize> = HashMap::new();
        for (c_idx, (course, on_disk)) in target_courses.iter().enumerate() {
            let c_udc = course
                .classification
                .as_ref()
                .map(|cl| cl.code.as_str())
                .unwrap_or(&udc_code);
            let fw_opt = find_curriculum_framework(&course.id);
            let lp_opt = if c_udc.starts_with('8') {
                load_language_pack_for_udc(archive_root, c_udc)
            } else {
                None
            };
            let meta_lvl = analysis
                .as_ref()
                .and_then(|an| an.courses.iter().find(|x| x.course_id == course.id))
                .and_then(|m| m.cefr_level.clone().or_else(|| m.inferred_level.clone()));

            for (mi, mo) in course.modules.iter().enumerate() {
                let fw_unit = fw_opt.and_then(|fw| fw.units.iter().find(|u| u.id == mo.id));
                for les in &mo.lessons {
                    if les.is_removed() {
                        continue;
                    }
                    let (fk, st_title, stage_ord) = if let Some(u) = fw_unit {
                        (u.family_key.to_string(), u.title.to_string(), u.stage_index)
                    } else if let Some((fk, ft)) =
                        label_lookup.get(&(course.id.clone(), mo.id.clone(), les.id.clone()))
                    {
                        let ord = framework_stage_order_for_family(c_udc, fk)
                            .map(|(_, _, idx)| idx)
                            .unwrap_or((mi + 1) as u8);
                        (fk.clone(), ft.clone(), ord)
                    } else if let Some(ref lp) = lp_opt {
                        let tag = lp.match_concepts(&les.title, "").into_iter().next();
                        if let Some(t) = tag.and_then(|t| {
                            crate::expedition::map_pack_concept_to_family(&t)
                                .map(|(fk, ft, _, _, band)| (fk.to_string(), ft.to_string(), band + 1))
                        }) {
                            t
                        } else {
                            (
                                format!("{}:{}", course.id, mo.id),
                                mo.title.clone(),
                                (mi + 1) as u8,
                            )
                        }
                    } else if let Some(sm) =
                        match_lesson_to_curriculum_stage(c_udc, &les.title, &[])
                    {
                        (
                            sm.family_key.to_string(),
                            sm.family_title.to_string(),
                            sm.stage_index,
                        )
                    } else {
                        (
                            format!("{}:{}", course.id, mo.id),
                            mo.title.clone(),
                            (mi + 1) as u8,
                        )
                    };

                    let done = is_lesson_done(&course.id, &mo.id, les);
                    let lref = PlacementLessonRef {
                        course_id: course.id.clone(),
                        course_title: course.title.clone(),
                        module_id: mo.id.clone(),
                        lesson_id: les.id.clone(),
                        lesson_title: les.title.clone(),
                    };

                    if let Some(&idx) = by_key.get(&fk) {
                        let rs = &mut raw_stages[idx];
                        rs.lessons.push(lref);
                        rs.on_disk_flags.push(*on_disk);
                        if done {
                            rs.already_completed_count += 1;
                        }
                        if rs.checkpoint_topics.len() < 5 && !rs.checkpoint_topics.contains(&les.title) {
                            rs.checkpoint_topics.push(les.title.clone());
                        }
                    } else {
                        stage_counter += 1;
                        let idx = raw_stages.len();
                        by_key.insert(fk.clone(), idx);
                        raw_stages.push(RawStage {
                            id: format!("stage:{fk}"),
                            title: st_title,
                            summary: course.title.clone(),
                            concept_key: fk,
                            level: meta_lvl.clone(),
                            order_key: (stage_ord, c_idx as u16, stage_counter),
                            lessons: vec![lref],
                            already_completed_count: usize::from(done),
                            checkpoint_topics: vec![les.title.clone()],
                            on_disk_flags: vec![*on_disk],
                        });
                    }
                }
            }
        }
        raw_stages.sort_by_key(|s| s.order_key);
        if raw_stages.len() > 12 {
            // Merge tail stages gently into 12 checkpoints so the test stays breezy.
            let tail = raw_stages.split_off(11);
            let mut merged_lessons = Vec::new();
            let mut merged_flags = Vec::new();
            let mut merged_done = 0usize;
            let mut merged_topics = Vec::new();
            let first_fk = tail[0].concept_key.clone();
            for t in tail {
                merged_lessons.extend(t.lessons);
                merged_flags.extend(t.on_disk_flags);
                merged_done += t.already_completed_count;
                for cp in t.checkpoint_topics {
                    if merged_topics.len() < 5 {
                        merged_topics.push(cp);
                    }
                }
            }
            raw_stages.push(RawStage {
                id: "stage:advanced".to_string(),
                title: "Advanced Topics".to_string(),
                summary: format!("{} advanced lesson(s)", merged_lessons.len()),
                concept_key: first_fk,
                level: None,
                order_key: (255, 255, 9999),
                lessons: merged_lessons,
                already_completed_count: merged_done,
                checkpoint_topics: merged_topics,
                on_disk_flags: merged_flags,
            });
        }
    }

    if raw_stages.is_empty() {
        return Err("No active lessons were found to build a placement test.".to_string());
    }

    // Preload mined teacher `.vtt` clozes once for all on-disk courses.
    let cloze_inputs = PreloadedCoachInputs {
        courses: &all_shelved,
        analysis: analysis.as_ref(),
        text_cache: text_cache.as_ref(),
    };
    let bkt_states = derive_bkt_mastery(&events);
    let mined_clozes = mine_teacher_cloze_drills_with_inputs(archive_root, &cloze_inputs, &bkt_states, 40);

    // Filter Anki decks strictly matching this subject/language.
    let matching_decks: Vec<&FlashcardDeck> = loaded_decks
        .iter()
        .map(|(d, _)| d)
        .filter(|d| deck_matches_udc_scope(d, &udc_code))
        .collect();
    let mut used_card_ids: HashSet<String> = HashSet::new();
    let mut total_objective = 0usize;
    let mut total_lessons = 0usize;

    let mut stages: Vec<PlacementStage> = Vec::with_capacity(raw_stages.len());
    for (s_idx, rs) in raw_stages.into_iter().enumerate() {
        total_lessons += rs.lessons.len();
        let mut qs: Vec<PlacementQuestion> = Vec::new();

        // Source 1: Real archived `*.quiz.json` questions inside this stage's lessons.
        for (lref, on_disk) in rs.lessons.iter().zip(rs.on_disk_flags.iter()) {
            if qs.len() >= 2 {
                break;
            }
            if !*on_disk {
                continue;
            }
            let Ok(entries) = list_lesson_quizzes(
                archive_root,
                &lref.course_id,
                &lref.module_id,
                &lref.lesson_id,
            ) else {
                continue;
            };
            for entry in entries {
                let Some(quiz) = entry.quiz else {
                    continue;
                };
                for q in quiz.questions {
                    if qs.len() >= 2 {
                        break;
                    }
                    if q.question_type == "context"
                        || q.question_type.eq_ignore_ascii_case("order")
                        || q.correct.is_empty()
                        || crate::analysis::is_course_chatter_sentence(&q.question)
                    {
                        continue;
                    }
                    let opts = clean_question_options(&q.options);
                    let corr = clean_question_options(&q.correct);
                    if corr.is_empty() {
                        continue;
                    }
                    let qt_low = q.question_type.trim().to_ascii_lowercase();
                    let is_multi = matches!(
                        qt_low.as_str(),
                        "checkbox" | "checkboxes" | "multi_select" | "multiple_select" | "multi"
                    ) || (opts.len() >= 2 && corr.len() > 1);
                    let kind = if opts.len() >= 2 && is_multi {
                        "choice.multi"
                    } else if opts.len() >= 2 {
                        "choice.single"
                    } else {
                        "type.answer"
                    };
                    qs.push(PlacementQuestion {
                        id: format!("pl-q-{s_idx}-{}-{}", lref.lesson_id, q.id),
                        stage_index: s_idx,
                        kind: kind.to_string(),
                        source_kind: "course-quiz".to_string(),
                        source_label: format!("{} · {}", lref.course_title, lref.lesson_title),
                        prompt: q.question,
                        options: opts,
                        correct_options: corr,
                        explanation: q.feedback,
                        checkpoint_topics: Vec::new(),
                    });
                }
            }
        }

        // Source 2: Installed human-authored Anki deck cards matching this stage's concept.
        if qs.len() < 2 && !matching_decks.is_empty() {
            let mut stage_words = tokenize_words(&rs.title);
            for lt in &rs.checkpoint_topics {
                stage_words.extend(tokenize_words(lt));
            }
            for deck in &matching_decks {
                if qs.len() >= 2 {
                    break;
                }
                for card in &deck.cards {
                    if qs.len() >= 2 {
                        break;
                    }
                    let ck = format!("{}/{}", deck.id, card.id);
                    if used_card_ids.contains(&ck) {
                        continue;
                    }
                    let by_branch = card_matches_placed_concept(deck, card, &rs.concept_key, &udc_code, &sit_matcher);
                    let hay_toks = tokenize_words(&format!(
                        "{} {} {} {}",
                        card.front,
                        card.back,
                        card.tags.join(" "),
                        card.subdeck.as_deref().unwrap_or("")
                    ));
                    let by_words = !stage_words.is_empty()
                        && stage_words.intersection(&hay_toks).count() >= 1;
                    if !by_branch && !by_words {
                        continue;
                    }
                    let prompt = strip_simple_html(&card.front);
                    let answer = strip_simple_html(&card.back);
                    if prompt.len() < 2 || answer.is_empty() || prompt.eq_ignore_ascii_case(&answer) {
                        continue;
                    }
                    let mut options = vec![answer.clone()];
                    let mut seen_opt: HashSet<String> = HashSet::from([answer.to_lowercase()]);
                    for sib in &deck.cards {
                        if options.len() >= 4 {
                            break;
                        }
                        if sib.id == card.id {
                            continue;
                        }
                        let sb = strip_simple_html(&sib.back);
                        if !sb.is_empty() && sb.len() <= 96 && seen_opt.insert(sb.to_lowercase()) {
                            options.push(sb);
                        }
                    }
                    used_card_ids.insert(ck.clone());
                    let kind = if options.len() >= 2 {
                        deterministic_shuffle(&mut options, &format!("pl:{s_idx}:{ck}"));
                        "choice.single"
                    } else {
                        options.clear();
                        "type.answer"
                    };
                    qs.push(PlacementQuestion {
                        id: format!("pl-card-{s_idx}-{}", card.id),
                        stage_index: s_idx,
                        kind: kind.to_string(),
                        source_kind: "anki-deck".to_string(),
                        source_label: deck.title.clone(),
                        prompt,
                        options,
                        correct_options: vec![answer],
                        explanation: card.notes.clone(),
                        checkpoint_topics: Vec::new(),
                    });
                }
            }
        }

        // Source 3: Real mined teacher `.vtt` cloze drills for lessons in this stage.
        if qs.len() < 2 && !mined_clozes.is_empty() {
            let lesson_set: HashSet<(&str, &str, &str)> = rs
                .lessons
                .iter()
                .map(|l| (l.course_id.as_str(), l.module_id.as_str(), l.lesson_id.as_str()))
                .collect();
            for drill in &mined_clozes {
                if qs.len() >= 2 {
                    break;
                }
                if !lesson_set.contains(&(
                    drill.course_id.as_str(),
                    drill.module_id.as_str(),
                    drill.lesson_id.as_str(),
                )) || drill.choices.len() < 2
                {
                    continue;
                }
                qs.push(PlacementQuestion {
                    id: format!("pl-vtt-{s_idx}-{}", drill.id),
                    stage_index: s_idx,
                    kind: "choice.single".to_string(),
                    source_kind: "vtt-cloze".to_string(),
                    source_label: format!("{} · {}", drill.course_title, drill.lesson_title),
                    prompt: format!("Fill in the blank: {}", drill.prompt_with_blank),
                    options: drill.choices.clone(),
                    correct_options: vec![drill.answer.clone()],
                    explanation: drill.full_sentence.clone(),
                    checkpoint_topics: Vec::new(),
                });
            }
        }

        if qs.is_empty() {
            // Honest fallback: Syllabus Readiness Checkpoint (zero fake AI trivia).
            qs.push(PlacementQuestion {
                id: format!("pl-self-{s_idx}"),
                stage_index: s_idx,
                kind: "self.assess".to_string(),
                source_kind: "syllabus-checkpoint".to_string(),
                source_label: "Syllabus Readiness Check".to_string(),
                prompt: format!("How comfortable are you with \"{}\"?", rs.title),
                options: Vec::new(),
                correct_options: Vec::new(),
                explanation: rs.summary.clone(),
                checkpoint_topics: rs.checkpoint_topics.clone(),
            });
        } else {
            total_objective += qs.len();
        }

        stages.push(PlacementStage {
            stage_index: s_idx,
            stage_number: s_idx + 1,
            id: rs.id,
            title: rs.title,
            summary: rs.summary,
            concept_key: rs.concept_key,
            level: rs.level,
            lessons: rs.lessons,
            already_completed_count: rs.already_completed_count,
            questions: qs,
        });
    }

    let (suggested_open_deck_id, suggested_open_deck_title) = if total_objective == 0 {
        recommend_beginner_decks_for_udc(&udc_code, archive_root, user_state_root, archive_root)
            .into_iter()
            .find(|d| d.direct_download && !d.installed)
            .map(|d| (Some(d.id), Some(d.title)))
            .unwrap_or((None, None))
    } else {
        (None, None)
    };

    let course_ids: Vec<String> = target_courses.iter().map(|(c, _)| c.id.clone()).collect();
    let initial_stage_index = initial_probe_index(stages.len());

    Ok(PlacementAssessment {
        scope_kind,
        title,
        subtitle,
        udc_code,
        course_ids,
        unshelved_framework_id,
        total_lessons,
        objective_question_count: total_objective,
        suggested_open_deck_id,
        suggested_open_deck_title,
        initial_stage_index,
        stages,
    })
}

/// Persist the learner's confirmed placement result to append-only `state/events.jsonl`:
///   - Materializes `unshelved_framework_id` if present.
///   - Marks checked placed-out lessons as retroactively `"completed"` (`modality: "placement"`).
///   - Records 2 `pass` (`fsrs_rating: 4`) evaluations per mastered concept so BKT immediately
///     scores them `"mastered"` (`p_known >= 0.89`).
///   - Fast-forwards up to 150 unreviewed matching Anki cards (`reps == 0`) to `7-day` stability
///     so Practice doesn't flood experienced learners with Day-1 basics.
pub fn apply_placement_result(
    archive_root: &Path,
    user_state_root: &Path,
    req: &ApplyPlacementRequest,
) -> Result<ApplyPlacementReport, String> {
    let mut shelved_course_id: Option<String> = None;
    if let Some(fw_id) = req
        .unshelved_framework_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let udc_ov = (!req.udc_code.trim().is_empty()).then_some(req.udc_code.trim());
        let manifest = materialize_curriculum_outline(archive_root, fw_id, udc_ov)?;
        shelved_course_id = Some(manifest.id);
    }

    let existing_events = load_events(user_state_root).unwrap_or_default();
    let now = Utc::now();
    let ts = now_iso();

    let mut completed_cache: HashMap<String, HashSet<String>> = HashMap::new();
    let mut new_events: Vec<LearningEvent> = Vec::new();
    let mut lessons_marked = 0usize;

    for (idx, lref) in req.placed_out_lessons.iter().enumerate() {
        let done_set = completed_cache
            .entry(lref.course_id.clone())
            .or_insert_with(|| {
                compute_course_progress(&existing_events, &lref.course_id)
                    .completed_lessons
                    .into_iter()
                    .collect()
            });
        let comp_id = format!("{}/{}", lref.module_id, lref.lesson_id);
        if done_set.contains(&comp_id) || done_set.contains(&lref.lesson_id) {
            continue;
        }
        done_set.insert(comp_id.clone());
        lessons_marked += 1;
        new_events.push(LearningEvent {
            id: format!("placement-done-{}-{idx}", now.timestamp_millis()),
            timestamp: ts.clone(),
            client: "anamnesis-desktop".to_string(),
            verb: "completed".to_string(),
            modality: "placement".to_string(),
            target: EventTarget {
                course_id: Some(lref.course_id.clone()),
                lesson_id: Some(comp_id),
                platform: Some("placement-test".to_string()),
                title: Some(lref.lesson_title.clone()),
                ..Default::default()
            },
            evaluations: Vec::new(),
            result: EventResult {
                score: Some(1.0),
                progress: Some(1.0),
                graded: Some(true),
                grading_source: Some("placement_test".to_string()),
                retroactive: Some(true),
                ..Default::default()
            },
            dedupe_key: Some(format!(
                "placement:{}:{}/{}",
                lref.course_id, lref.module_id, lref.lesson_id
            )),
        });
    }

    // Emit 2 `pass` (`fsrs_rating: 4`) evaluations per placed-out concept so BKT hits ~0.89 ("mastered").
    let mut unique_concepts: Vec<String> = Vec::new();
    let mut seen_c = HashSet::new();
    for c in &req.mastered_concepts {
        let t = c.trim();
        if !t.is_empty() && seen_c.insert(t.to_lowercase()) {
            unique_concepts.push(t.to_string());
        }
    }
    let mut concept_evals: Vec<EventEvaluation> = Vec::with_capacity(unique_concepts.len() * 2);
    for c in &unique_concepts {
        for _ in 0..2 {
            concept_evals.push(EventEvaluation {
                concept: Some(c.clone()),
                item_id: None,
                outcome: "pass".to_string(),
                fsrs_rating: Some(4),
            });
        }
    }

    // Fast-forward unreviewed beginner Anki cards matching placed-out concepts (up to 150).
    let mut cards_fast_forwarded = 0usize;
    if !unique_concepts.is_empty() && !req.udc_code.trim().is_empty() {
        let mem = derive_card_states(&existing_events, now);
        let sit_catalog = SituationCatalog::load(archive_root);
let sit_matcher = SituationMatcher::new(&sit_catalog);
        let decks = load_all_decks(archive_root, user_state_root);
        for (deck, _) in &decks {
            if !deck_matches_udc_scope(deck, &req.udc_code) {
                continue;
            }
            for card in &deck.cards {
                if cards_fast_forwarded >= 150 {
                    break;
                }
                let card_key = format!("deck/{}/{}", deck.id, card.id);
                if mem.get(&card_key).is_some_and(|m| m.reps > 0) {
                    continue;
                }
                let matches_any = unique_concepts.iter().any(|ck| {
                    card_matches_placed_concept(deck, card, ck, &req.udc_code, &sit_matcher)
                });
                if !matches_any {
                    continue;
                }
                cards_fast_forwarded += 1;
                concept_evals.push(EventEvaluation {
                    concept: Some(card_key),
                    item_id: Some(card.id.clone()),
                    outcome: "pass".to_string(),
                    fsrs_rating: Some(4),
                });
            }
        }
    }

    if !concept_evals.is_empty() {
        new_events.push(LearningEvent {
            id: format!("placement-mastery-{}", now.timestamp_millis()),
            timestamp: ts,
            client: "anamnesis-desktop".to_string(),
            verb: "answered".to_string(),
            modality: "placement".to_string(),
            target: EventTarget {
                course_id: req
                    .recommended_start
                    .as_ref()
                    .map(|r| r.course_id.clone())
                    .or_else(|| shelved_course_id.clone()),
                platform: Some("placement-test".to_string()),
                title: Some("Placement Mastery Snapshot".to_string()),
                ..Default::default()
            },
            evaluations: concept_evals,
            result: EventResult {
                score: Some(1.0),
                graded: Some(true),
                grading_source: Some("placement_test".to_string()),
                retroactive: Some(true),
                ..Default::default()
            },
            dedupe_key: None,
        });
    }

    if !new_events.is_empty() {
        append_events(user_state_root, &new_events)?;
    }

    let message = match (&req.recommended_start, lessons_marked) {
        (Some(start), 0) => format!(
            "Ready to begin at \"{}\".",
            start.lesson_title
        ),
        (Some(start), n) => format!(
            "Placed out of {n} lesson(s) ({} concept(s) mastered{}). Starting at \"{}\".",
            unique_concepts.len(),
            if cards_fast_forwarded > 0 {
                format!(", {cards_fast_forwarded} beginner card(s) fast-forwarded")
            } else {
                String::new()
            },
            start.lesson_title
        ),
        (None, n) => format!(
            "Nice work! Placed out of {n} lesson(s) ({} concept(s) mastered) — you're ready for the next course!",
            unique_concepts.len()
        ),
    };

    Ok(ApplyPlacementReport {
        shelved_course_id,
        lessons_marked_completed: lessons_marked,
        concepts_mastered: unique_concepts.len(),
        cards_fast_forwarded,
        recommended_start: req.recommended_start.clone(),
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_placement_{tag}_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn simulate_profile(total: usize, target_frontier: usize, rusty_at: Option<usize>) -> (usize, usize) {
        let mut outcomes: Vec<StageOutcome> = Vec::new();
        let mut seen = HashSet::new();
        let mut probes = 0usize;
        while let Some(next) = next_adaptive_stage_to_probe(total, &outcomes) {
            assert!(seen.insert(next), "Adaptive stepper re-probed stage {next}!");
            probes += 1;
            let status = if rusty_at == Some(next) {
                "rusty"
            } else if next < target_frontier {
                "passed"
            } else {
                "failed"
            };
            outcomes.push(StageOutcome {
                stage_index: next,
                status: status.to_string(),
            });
            assert!(probes <= total);
        }
        (compute_frontier_stage(total, &outcomes), probes)
    }

    #[test]
    fn adaptive_bracket_converges_for_beginner_intermediate_rusty_and_expert() {
        let (f_beg, p_beg) = simulate_profile(8, 0, None);
        assert_eq!(f_beg, 0);
        assert!(p_beg <= 5);

        let (f_mid, p_mid) = simulate_profile(8, 4, None);
        assert_eq!(f_mid, 4);
        assert!(p_mid <= 5);

        let (f_rusty, p_rusty) = simulate_profile(8, 5, Some(2));
        assert_eq!(f_rusty, 2);
        assert!(p_rusty <= 5);

        let (f_exp, p_exp) = simulate_profile(8, 8, None);
        assert_eq!(f_exp, 8);
        assert!(p_exp <= 5);
    }

    #[test]
    fn course_placement_extracts_archived_quizzes_including_multi_select() {
        let dir = temp_dir("quiz_multi");
        let cdir = dir.join("courses").join("de-basics");
        fs::create_dir_all(cdir.join("m1").join("l1")).unwrap();
        fs::create_dir_all(cdir.join("m2").join("l1")).unwrap();
        let manifest = serde_json::json!({
            "schemaVersion": 1,
            "id": "de-basics",
            "title": "German Basics",
            "sourcePlatform": "thinkific",
            "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
            "modules": [
                { "id": "m1", "title": "Gender", "lessons": [{ "id": "l1", "title": "Noun Gender" }] },
                { "id": "m2", "title": "Cases", "lessons": [{ "id": "l1", "title": "Dative Case" }] }
            ]
        });
        fs::write(cdir.join("course.json"), manifest.to_string()).unwrap();

        let quiz = serde_json::json!({
            "schemaVersion": 1,
            "meta": { "title": "Gender Check" },
            "questions": [{
                "id": "q1",
                "type": "checkbox",
                "question": "SELECT the genders used in German:",
                "options": ["masculine", "neuter", "feminine"],
                "correct": ["masculine", "neuter", "feminine"]
            }]
        });
        fs::write(cdir.join("m1").join("l1").join("gender.quiz.json"), quiz.to_string()).unwrap();

        let a = build_placement_assessment(
            &dir,
            &dir,
            &PlacementRequest {
                course_id: Some("de-basics".to_string()),
                udc_code: None,
            },
        )
        .unwrap();
        assert_eq!(a.stages.len(), 2);
        assert_eq!(a.stages[0].questions[0].kind, "choice.multi");
        assert_eq!(a.stages[0].questions[0].correct_options.len(), 3);
        assert_eq!(a.stages[1].questions[0].kind, "self.assess");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn outline_placement_uses_honest_syllabus_checkpoints_without_fake_questions() {
        let dir = temp_dir("outline_cp");
        let a = build_placement_assessment(
            &dir,
            &dir,
            &PlacementRequest {
                course_id: Some("mit-6-0001-python".to_string()),
                udc_code: None,
            },
        )
        .unwrap();
        assert_eq!(a.unshelved_framework_id.as_deref(), Some("mit-6-0001-python"));
        assert_eq!(a.objective_question_count, 0);
        assert!(a.stages.len() >= 3);
        for st in &a.stages {
            assert_eq!(st.questions[0].kind, "self.assess");
            assert_eq!(st.questions[0].source_kind, "syllabus-checkpoint");
            assert!(!st.questions[0].checkpoint_topics.is_empty());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_placement_completes_lessons_masters_bkt_fast_forwards_cards_and_unlocks_map_frontier() {
        let dir = temp_dir("apply_full");
        materialize_curriculum_outline(&dir, "ka-calculus", None).unwrap();

        // Seed an unreviewed Calculus deck card matching `calc_limits`.
        let decks_dir = dir.join("decks");
        fs::create_dir_all(&decks_dir).unwrap();
        let deck = serde_json::json!({
            "schemaVersion": 1,
            "id": "calc-starter",
            "title": "Calculus Starter",
            "udcCode": "517.2",
            "cards": [
                { "id": "c1", "front": "What is a limit?", "back": "Approached value", "tags": ["calc_limits"] },
                { "id": "c2", "front": "What is a Taylor series?", "back": "Polynomial approximation", "tags": ["calc_series"] }
            ]
        });
        fs::write(decks_dir.join("calc-starter.deck.json"), deck.to_string()).unwrap();

        let assessment = build_placement_assessment(
            &dir,
            &dir,
            &PlacementRequest {
                course_id: Some("ka-calculus".to_string()),
                udc_code: None,
            },
        )
        .unwrap();
        let placed_lessons: Vec<PlacementLessonRef> = assessment.stages[0]
            .lessons
            .iter()
            .chain(assessment.stages[1].lessons.iter())
            .cloned()
            .collect();
        let start_ref = assessment.stages[2].lessons[0].clone();

        let report = apply_placement_result(
            &dir,
            &dir,
            &ApplyPlacementRequest {
                udc_code: "517.2".to_string(),
                unshelved_framework_id: None,
                placed_out_lessons: placed_lessons.clone(),
                mastered_concepts: vec!["calc_limits".to_string(), "calc_derivatives".to_string()],
                recommended_start: Some(start_ref.clone()),
            },
        )
        .unwrap();

        assert_eq!(report.lessons_marked_completed, placed_lessons.len());
        assert_eq!(report.concepts_mastered, 2);
        assert_eq!(report.cards_fast_forwarded, 1);

        let events = load_events(&dir).unwrap();
        let prog = compute_course_progress(&events, "ka-calculus");
        assert!(prog
            .completed_lessons
            .contains(&format!("{}/{}", placed_lessons[0].module_id, placed_lessons[0].lesson_id)));

        let bkt = derive_bkt_mastery(&events);
        let lim = bkt.iter().find(|b| b.concept == "calc_limits").unwrap();
        assert_eq!(lim.status, "mastered");
        assert!(lim.p_known >= 0.85, "Expected BKT >= 0.85, got {}", lim.p_known);

        let mem = derive_card_states(&events, Utc::now());
        assert!(!mem.get("deck/calc-starter/c1").unwrap().is_due);
        assert!(!mem.contains_key("deck/calc-starter/c2"));

        let dl = dir.join("dl");
        fs::create_dir_all(&dl).unwrap();
        let snap = crate::expedition::build_concept_cartography_map(&dir, &dir, &dl, Some("5"));
        let start_node = snap
            .nodes
            .iter()
            .find(|n| n.concept_key == "calc_applications")
            .unwrap();
        assert_eq!(start_node.lessons_away, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
