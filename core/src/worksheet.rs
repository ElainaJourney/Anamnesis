//! `worksheet.rs` — Tier 1 worksheet prototype: deterministic structure extraction from
//! exercise PDFs.
//!
//! Reads the flat per-page text produced by `pdf::extract_pages` and recovers the regular
//! `Exercise N:` / numbered items / `___` blanks / `a) b) c)` options / `(solution)` blocks
//! the SpeedyGerman PDFs use. Prompt text is kept verbatim; nothing is rewritten.
//!
//! Prototype scope: correctness depends on a regular PDF text layer. Layout, images and
//! tables are not recovered, and no confidence threshold is enforced yet.

use crate::analysis::origin_rank;
use crate::content::{ContentSource, Exercise, Grader, Grading};
use crate::social::sha256_hex;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const WORKSHEET_RESCUE_SCHEMA_VERSION: u32 = 1;

static HEADER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?im)(?:^\s*exercise\s+(\d+)\s*(\(\s*solutions?\s*\))?\s*(?:[:.\-]|\r?\n)\s*|\bexercise\s+(\d+)\s*(?:(\(\s*solutions?\s*\))\s*[:.\-]?|[:\-])\s*)",
    )
    .unwrap()
});

static NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\.\s*").unwrap());
static BLANK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"_{2,}").unwrap());
static CHOICE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([a-eA-E])\)").unwrap());
static ORDINAL_FOLLOWER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(januar|februar|märz|maerz|april|mai|juni|juli|august|september|oktober|november|dezember|january|february|march|may|june|july|october|december|person|singular|plural|fall|stock|etage|klasse|jahrhundert)\b",
    )
    .unwrap()
});

/// One numbered item inside an exercise.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorksheetItem {
    pub number: u32,
    pub text: String,
    /// Number of `___` blank runs in the item text.
    pub blanks: usize,
    /// Multiple-choice options (`a)`, `b)`, …) when present.
    pub choices: Vec<String>,
}

/// One numbered answer inside an `(solution)` block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorksheetSolutionItem {
    pub number: u32,
    pub text: String,
}

/// One `Exercise N:` block.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorksheetExercise {
    pub number: u32,
    /// 1-based page where the exercise heading starts.
    pub page: usize,
    pub instruction: String,
    pub items: Vec<WorksheetItem>,
    /// The matching `Exercise N (solution)` block, if the PDF has one.
    pub solution: Vec<WorksheetSolutionItem>,
}

/// A parsed worksheet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct Worksheet {
    pub page_count: usize,
    /// Non-exercise text before the first Exercise heading (intro / explanation).
    pub intro: String,
    pub exercises: Vec<WorksheetExercise>,
}

/// Parse the per-page text of a PDF into a `Worksheet`.
pub fn parse_worksheet_pages(pages: &[String]) -> Worksheet {
    let joined = pages.join("\n");
    let mut page_starts = Vec::with_capacity(pages.len());
    let mut offset = 0usize;
    for p in pages {
        page_starts.push(offset);
        offset += p.len() + 1; // joined adds one `\n`
    }
    let page_of = |off: usize| -> usize {
        let mut page = 0usize;
        for (i, &start) in page_starts.iter().enumerate() {
            if start <= off {
                page = i;
            } else {
                break;
            }
        }
        page + 1
    };

    struct Header {
        order: usize,
        start: usize,
        end: usize,
        number: u32,
        is_solution: bool,
        page: usize,
    }
    let headers: Vec<Header> = HEADER_RE
        .captures_iter(&joined)
        .enumerate()
        .filter_map(|(order, cap)| {
            let num_str = cap.get(1).or_else(|| cap.get(3))?.as_str();
            let number: u32 = num_str.parse().ok()?;
            let is_solution = cap.get(2).is_some() || cap.get(4).is_some();
            let whole = cap.get(0)?;
            Some(Header {
                order,
                start: whole.start(),
                end: whole.end(),
                number,
                is_solution,
                page: page_of(whole.start()),
            })
        })
        .collect();

    struct TaskBlock {
        order: usize,
        number: u32,
        page: usize,
        block: String,
    }
    struct SolutionBlock {
        order: usize,
        number: u32,
        block: String,
        used: bool,
    }

    let mut tasks: Vec<TaskBlock> = Vec::new();
    let mut solutions: Vec<SolutionBlock> = Vec::new();
    for (i, h) in headers.iter().enumerate() {
        let block_end = headers.get(i + 1).map(|n| n.start).unwrap_or(joined.len());
        if h.end > block_end {
            continue;
        }
        let block = joined[h.end..block_end].trim().to_string();
        if h.is_solution {
            solutions.push(SolutionBlock {
                order: h.order,
                number: h.number,
                block,
                used: false,
            });
        } else {
            tasks.push(TaskBlock {
                order: h.order,
                number: h.number,
                page: h.page,
                block,
            });
        }
    }

    // Two-pass Task -> Solution pairing so multi-chapter workbooks (where every chapter
    // restarts at `Exercise 1:`) pair each exercise with its own chapter's `(solution)`
    // block, while back-of-book answer keys still pair in FIFO order.
    let mut paired_solution_idx: Vec<Option<usize>> = vec![None; tasks.len()];

    // Pass 1: chapter-local window (after this task, before the next task with the same number).
    for (ti, task) in tasks.iter().enumerate() {
        let next_same_order = tasks[ti + 1..]
            .iter()
            .find(|t| t.number == task.number)
            .map(|t| t.order)
            .unwrap_or(usize::MAX);
        if let Some((si, sol)) = solutions.iter_mut().enumerate().find(|(_, s)| {
            !s.used && s.number == task.number && s.order > task.order && s.order < next_same_order
        }) {
            sol.used = true;
            paired_solution_idx[ti] = Some(si);
        }
    }

    // Pass 2: back-of-book answer key fallback (first remaining unused solution after the task).
    for (ti, task) in tasks.iter().enumerate() {
        if paired_solution_idx[ti].is_some() {
            continue;
        }
        if let Some((si, sol)) = solutions
            .iter_mut()
            .enumerate()
            .find(|(_, s)| !s.used && s.number == task.number && s.order > task.order)
        {
            sol.used = true;
            paired_solution_idx[ti] = Some(si);
        }
    }

    let mut exercises = Vec::with_capacity(tasks.len());
    for (ti, task) in tasks.iter().enumerate() {
        let (instruction, numbered_items) = split_numbered_items(&task.block);
        let items: Vec<WorksheetItem> = numbered_items
            .into_iter()
            .map(|(num, text)| WorksheetItem {
                number: num,
                blanks: count_blanks(&text),
                choices: choices_of(&text),
                text,
            })
            .collect();
        let solution = paired_solution_idx[ti]
            .map(|si| {
                split_numbered_items(&solutions[si].block)
                    .1
                    .into_iter()
                    .map(|(num, text)| WorksheetSolutionItem { number: num, text })
                    .collect()
            })
            .unwrap_or_default();
        exercises.push(WorksheetExercise {
            number: task.number,
            page: task.page,
            instruction,
            items,
            solution,
        });
    }

    let intro = headers
        .first()
        .map(|h| joined[..h.start].trim().to_string())
        .unwrap_or_else(|| joined.trim().to_string());

    Worksheet {
        page_count: pages.len(),
        intro,
        exercises,
    }
}

/// Split a block into its `instruction` (before the first item) and the numbered items.
/// Numbers are accepted only when they count up from 1 sequentially.
fn split_numbered_items(s: &str) -> (String, Vec<(u32, String)>) {
    // `\s*` (not `\s+`): extracted text often has no space after the dot (`ist2. `, `1.b)`).
    let mut selected: Vec<(usize, usize, u32)> = Vec::new();
    let mut expected = 1u32;
    for cap in NUMBER_RE.captures_iter(s) {
        let n: u32 = match cap[1].parse() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let num_match = cap.get(1).unwrap();
        let whole = cap.get(0).unwrap();
        // Skip compound numbers like `1.2.` or `14.02.` where `<digit>.` immediately precedes
        // digits, WITHOUT skipping `pronouns.1.` where a sentence-ending period is glued to `1.`.
        if num_match.start() >= 2
            && s.as_bytes()[num_match.start() - 1] == b'.'
            && s.as_bytes()[num_match.start() - 2].is_ascii_digit()
        {
            continue;
        }
        let after = &s[whole.end()..];
        // Skip decimals like `3.14` (the next char after the dot is a digit).
        if after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        // Skip inline German/English ordinals like `am 2. Mai` or `1. Person Singular`
        // unless the number is at the start of a line.
        let at_line_start = s[..num_match.start()]
            .rsplit('\n')
            .next()
            .is_some_and(|prefix| prefix.trim().is_empty());
        if !at_line_start && ORDINAL_FOLLOWER_RE.is_match(after) {
            continue;
        }
        if n == expected {
            selected.push((num_match.start(), whole.end(), n));
            expected += 1;
        }
    }
    if selected.is_empty() {
        return (s.trim().to_string(), Vec::new());
    }
    let instruction = s[..selected[0].0].trim().to_string();
    let mut items = Vec::new();
    for (k, (_, end, num)) in selected.iter().enumerate() {
        let stop = selected.get(k + 1).map(|n| n.0).unwrap_or(s.len());
        items.push((*num, s[*end..stop].trim().to_string()));
    }
    (instruction, items)
}

/// Count runs of 2+ underscores (the fill-in-the-blank markers).
fn count_blanks(s: &str) -> usize {
    BLANK_RE.find_iter(s).count()
}

/// True when `offset` lies inside an unclosed `(...)` parenthetical span (e.g. `(sofa)`).
fn inside_open_parens(s: &str, offset: usize) -> bool {
    let mut depth = 0i32;
    for &b in &s.as_bytes()[..offset] {
        if b == b'(' {
            depth += 1;
        } else if b == b')' && depth > 0 {
            depth -= 1;
        }
    }
    depth > 0
}

/// Extract multiple-choice options if consecutive `a)`, `b)`, `c)` markers exist.
fn choices_of(s: &str) -> Vec<String> {
    let mut selected: Vec<(usize, usize)> = Vec::new();
    let mut expected = b'a';
    for m in CHOICE_RE.find_iter(s) {
        // Ignore `)` that closes an open parenthetical hint such as `(sofa)` or `(tub)`.
        if inside_open_parens(s, m.start()) {
            continue;
        }
        let ch = s.as_bytes().get(m.start()).copied().unwrap_or(0) as char;
        let lower = ch.to_ascii_lowercase() as u8;
        // The very first option `a)` must start after whitespace/punctuation, not mid-word
        // (subsequent options like `Wohnzimmerb)` may be glued in multi-column PDF text).
        if lower == b'a'
            && m.start() > 0
            && s[..m.start()]
                .chars()
                .next_back()
                .is_some_and(|prev| prev.is_alphabetic())
        {
            continue;
        }
        if lower == expected {
            selected.push((m.start(), m.end()));
            expected += 1;
            if expected > b'e' {
                break;
            }
        }
    }
    if selected.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..selected.len() {
        let start = selected[i].1;
        let stop = selected.get(i + 1).map(|n| n.0).unwrap_or(s.len());
        out.push(s[start..stop].trim().to_string());
    }
    out
}

/// Strip the trailing `a) ... b) ...` options block from a multiple-choice item prompt.
fn prompt_before_choices(s: &str) -> String {
    for m in CHOICE_RE.find_iter(s) {
        if inside_open_parens(s, m.start()) {
            continue;
        }
        let ch = s.as_bytes().get(m.start()).copied().unwrap_or(0) as char;
        if ch.eq_ignore_ascii_case(&'a')
            && (m.start() == 0
                || !s[..m.start()]
                    .chars()
                    .next_back()
                    .is_some_and(|prev| prev.is_alphabetic()))
        {
            return s[..m.start()].trim().to_string();
        }
    }
    s.trim().to_string()
}

/// Strip trailing English parenthetical translation glosses from a solution line when
/// matching against a German sentence template (e.g. `"Ich schlafe in dem Bett. (I sleep in the bed.)"`).
fn strip_trailing_parenthetical(s: &str) -> &str {
    let trimmed = s.trim();
    if trimmed.ends_with(')') {
        if let Some(open) = trimmed.rfind('(') {
            let before = trimmed[..open].trim();
            if !before.is_empty() {
                return before;
            }
        }
    }
    trimmed
}

/// Try to recover the exact words filled into `_{2,}` blanks by anchoring the literal text
/// fragments around each blank against `solution_text`.
fn extract_cloze_fills(item_text: &str, solution_text: &str) -> Vec<String> {
    let template = strip_trailing_parenthetical(item_text);
    let sol = strip_trailing_parenthetical(solution_text);
    let parts: Vec<&str> = BLANK_RE.split(template).map(str::trim).collect();
    if parts.len() < 2 {
        return Vec::new();
    }
    let mut fills = Vec::with_capacity(parts.len() - 1);
    let mut cursor = 0usize;

    for idx in 0..(parts.len() - 1) {
        let prefix = parts[idx];
        let suffix = parts[idx + 1];
        if !prefix.is_empty() {
            if let Some(pos) = sol[cursor..].find(prefix) {
                cursor += pos + prefix.len();
            } else {
                return Vec::new();
            }
        }
        let rest = sol[cursor..].trim_start();
        let fill_end = if suffix.is_empty() {
            rest.trim_end_matches(['.', '!', '?']).len()
        } else if let Some(pos) = rest.find(suffix) {
            pos
        } else {
            return Vec::new();
        };
        let fill = rest[..fill_end].trim();
        if fill.is_empty() {
            return Vec::new();
        }
        fills.push(fill.to_string());
        cursor = sol.len() - rest.len() + fill_end;
    }
    fills
}

/// Match a solution string (e.g. `"b)"`, `"b) Im Schlafzimmer"`, `"Im Schlafzimmer"`) onto
/// the canonical choice text in `choices`.
fn resolve_choice_answer(choices: &[String], solution_text: &str) -> Vec<String> {
    let sol = strip_trailing_parenthetical(solution_text).trim();
    if sol.is_empty() {
        return Vec::new();
    }
    let first = sol.chars().next().unwrap_or(' ');
    let after_first = &sol[first.len_utf8()..];
    if first.is_ascii_alphabetic()
        && (after_first.is_empty()
            || after_first.starts_with(')')
            || after_first.starts_with('.'))
    {
        let idx = (first.to_ascii_lowercase() as u8).wrapping_sub(b'a') as usize;
        if let Some(choice) = choices.get(idx) {
            return vec![choice.clone()];
        }
    }
    for c in choices {
        if c.eq_ignore_ascii_case(sol) || sol.to_lowercase().contains(&c.to_lowercase()) {
            return vec![c.clone()];
        }
    }
    vec![sol.to_string()]
}

/// Convert high-confidence solved worksheet exercises (`items.len() == solution.len()`, 1-to-1
/// numbered alignment, non-empty solution text) into playable Content Model v2 `Exercise`s
/// (`cloze`, `choice.single`, or `text.short`) with `grading: Key` and `origin: "tier1"`.
///
/// Ambiguous or unsolved exercises are deliberately skipped so Tier 1 never guesses an answer key.
pub fn worksheet_to_exercises(
    ws: &Worksheet,
    id_prefix: &str,
    source: &ContentSource,
    concepts: &[String],
    level: Option<&str>,
) -> Vec<Exercise> {
    let mut out = Vec::new();
    let prefix = id_prefix.trim().trim_end_matches(':');

    for (ex_idx, ex) in ws.exercises.iter().enumerate() {
        if ex.items.is_empty() || ex.items.len() != ex.solution.len() {
            continue;
        }
        // Require 1-to-1 item numbering alignment and non-empty solutions for every item.
        let aligned = ex
            .items
            .iter()
            .zip(ex.solution.iter())
            .all(|(it, sol)| it.number == sol.number && !sol.text.trim().is_empty());
        if !aligned {
            continue;
        }

        for (item, sol) in ex.items.iter().zip(ex.solution.iter()) {
            let ex_id = format!("{prefix}:ex{}_{}:i{}", ex.number, ex_idx + 1, item.number);
            let clean_sol = sol.text.trim().to_string();

            let (kind, prompt, payload, answer) = if !item.choices.is_empty() {
                let stem = prompt_before_choices(&item.text);
                let full_prompt = if ex.instruction.is_empty() {
                    stem
                } else {
                    format!("{}\n{}", ex.instruction, stem)
                };
                let correct = resolve_choice_answer(&item.choices, &clean_sol);
                (
                    "choice.single".to_string(),
                    full_prompt,
                    Some(serde_json::json!({ "options": item.choices })),
                    Some(serde_json::json!({ "correct": correct, "fullSolution": clean_sol })),
                )
            } else if item.blanks > 0 {
                let fills = extract_cloze_fills(&item.text, &clean_sol);
                let correct = if fills.len() == item.blanks {
                    fills.clone()
                } else {
                    vec![strip_trailing_parenthetical(&clean_sol).to_string()]
                };
                let full_prompt = if ex.instruction.is_empty() {
                    item.text.clone()
                } else {
                    format!("{}\n{}", ex.instruction, item.text)
                };
                (
                    "cloze".to_string(),
                    full_prompt,
                    Some(serde_json::json!({
                        "template": item.text,
                        "blanks": item.blanks,
                    })),
                    Some(serde_json::json!({
                        "correct": correct,
                        "blanks": fills,
                        "fullSolution": clean_sol,
                    })),
                )
            } else {
                let full_prompt = if ex.instruction.is_empty() {
                    item.text.clone()
                } else {
                    format!("{}\n{}", ex.instruction, item.text)
                };
                (
                    "text.short".to_string(),
                    full_prompt,
                    None,
                    Some(serde_json::json!({
                        "correct": [strip_trailing_parenthetical(&clean_sol), clean_sol],
                    })),
                )
            };

            out.push(Exercise {
                id: ex_id,
                kind,
                version: 1,
                stimulus: None,
                prompt: Some(prompt),
                payload,
                answer,
                grading: Grading::Key,
                grader: Some(Grader {
                    source: Grading::Key,
                    role: None,
                    actor_id: None,
                    feedback: None,
                    version: Some("tier1-worksheet-v1".to_string()),
                }),
                concepts: concepts.to_vec(),
                level: level.map(String::from),
                media: Vec::new(),
                source: source.clone(),
                origin: "tier1".to_string(),
            });
        }
    }

    out
}

// ---------------------------------------------------------------------------
// Tier 3 Messy PDF Worksheet Rescue (`state/worksheet-rescue/<sha256>.json`)
// ---------------------------------------------------------------------------

/// A skipped exercise block or headerless/table worksheet page queued for optional Tier 3 rescue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedWorksheetCandidate {
    pub candidate_id: String,
    pub page: usize,
    pub heading: String,
    pub raw_text: String,
    pub solution_context: String,
}

/// Structured draft returned by the opt-in Tier 3 local LLM for one recovered exercise item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Tier3RescuedItemDraft {
    pub kind: String,
    #[serde(default)]
    pub page: usize,
    pub prompt: String,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub correct: Vec<String>,
    #[serde(default)]
    pub source_quote: String,
}

/// Persisted cache of Tier 3 rescued (and learner-verified) exercises for one PDF, stored under
/// `<archive_root>/state/worksheet-rescue/<pdf_sha256>.json` (never modifying `courses/*`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RescuedWorksheetCache {
    pub schema_version: u32,
    pub course_id: String,
    pub relative_pdf_path: String,
    pub pdf_sha256: String,
    pub generated_at: String,
    pub model_id: String,
    #[serde(default)]
    pub rescued_pages: Vec<usize>,
    #[serde(default)]
    pub dismissed_ids: Vec<String>,
    #[serde(default)]
    pub exercises: Vec<Exercise>,
}

fn safe_rescue_key(raw: &str) -> String {
    let clean: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean.is_empty() {
        "unknown".to_string()
    } else {
        clean
    }
}

fn compact_ws_text(raw: &str, max_chars: usize) -> String {
    let collapsed = raw
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", head.trim_end())
    } else {
        head
    }
}

fn is_solved_by_tier1(ex: &WorksheetExercise) -> bool {
    !ex.items.is_empty()
        && ex.items.len() == ex.solution.len()
        && ex
            .items
            .iter()
            .zip(ex.solution.iter())
            .all(|(it, sol)| it.number == sol.number && !sol.text.trim().is_empty())
}

fn has_solution_keyword(text: &str) -> bool {
    let low = text.to_lowercase();
    ["solution", "lösung", "answer key", "antwort", "keys:"]
        .iter()
        .any(|k| low.contains(k))
}

fn looks_like_table_or_multicolumn(page_text: &str) -> bool {
    let mut row_hits = 0usize;
    for line in page_text.lines() {
        let t = line.trim();
        if t.len() < 4 {
            continue;
        }
        if t.contains('|') || t.contains('\t') || t.contains("   ") {
            row_hits += 1;
            if row_hits >= 3 {
                return true;
            }
        }
    }
    false
}

fn looks_like_unparsed_worksheet_page(page_text: &str) -> bool {
    let trimmed = page_text.trim();
    if trimmed.chars().count() < 45 {
        return false;
    }
    let low = trimmed.to_lowercase();
    let blanks = count_blanks(trimmed);
    let choice_cnt = choices_of(trimmed).len();
    let num_cnt = NUMBER_RE.find_iter(trimmed).count();
    let table_like = looks_like_table_or_multicolumn(trimmed);
    let has_cue_kw = [
        "übung",
        "aufgabe",
        "exercise",
        "worksheet",
        "fill in",
        "ergänzen",
        "translate",
        "übersetzen",
        "complete the",
        "match the",
        "choose the",
    ]
    .iter()
    .any(|k| low.contains(k));

    // Skip pure solution-key pages with no blanks/choices/task instructions.
    if is_pure_solution_page(trimmed) {
        return false;
    }

    blanks >= 1 || choice_cnt >= 2 || num_cnt >= 2 || table_like || has_cue_kw
}

fn is_pure_solution_page(page_text: &str) -> bool {
    let trimmed = page_text.trim();
    let first_line = trimmed.lines().next().unwrap_or("").to_lowercase();
    let low = trimmed.to_lowercase();
    has_solution_keyword(&first_line)
        && count_blanks(trimmed) == 0
        && choices_of(trimmed).len() < 2
        && !low.contains("fill in")
        && !low.contains("complete the")
        && !low.contains("translate")
}

/// Find skipped `WorksheetExercise` blocks and headerless/table worksheet pages suitable
/// for bounded Tier 3 extraction.
pub fn find_unresolved_worksheet_candidates(
    pages: &[String],
    ws: &Worksheet,
    max_candidates: usize,
) -> Vec<UnresolvedWorksheetCandidate> {
    if max_candidates == 0 || pages.is_empty() {
        return Vec::new();
    }

    let global_solution_context: String = pages
        .iter()
        .enumerate()
        .filter(|(_, p)| has_solution_keyword(p))
        .map(|(i, p)| format!("[p.{}] {}", i + 1, p.trim()))
        .collect::<Vec<_>>()
        .join("\n");
    let global_sol_trimmed = compact_ws_text(&global_solution_context, 700);

    let mut out: Vec<UnresolvedWorksheetCandidate> = Vec::new();
    let mut pages_with_exercises: HashSet<usize> = HashSet::new();

    // Pass A: Exercises discovered by heading regex that Tier 1 could not fully solve/align.
    for ex in &ws.exercises {
        pages_with_exercises.insert(ex.page);
        if is_solved_by_tier1(ex) {
            continue;
        }
        if let Some(p_txt) = pages.get(ex.page.saturating_sub(1)) {
            if is_pure_solution_page(p_txt) {
                continue;
            }
        }
        if out.len() >= max_candidates {
            break;
        }
        let mut raw_parts: Vec<String> = Vec::new();
        if !ex.instruction.trim().is_empty() {
            raw_parts.push(ex.instruction.trim().to_string());
        }
        for it in &ex.items {
            raw_parts.push(format!("{}. {}", it.number, it.text.trim()));
        }
        let reconstructed = raw_parts.join("\n");
        let raw_text = if reconstructed.chars().count() >= 20 {
            compact_ws_text(&reconstructed, 1200)
        } else {
            let page_idx = ex.page.saturating_sub(1);
            compact_ws_text(pages.get(page_idx).map(String::as_str).unwrap_or(""), 1200)
        };
        if raw_text.trim().chars().count() < 15 {
            continue;
        }
        let sol_ctx = if !ex.solution.is_empty() {
            let local = ex
                .solution
                .iter()
                .map(|s| format!("{}. {}", s.number, s.text.trim()))
                .collect::<Vec<_>>()
                .join("\n");
            compact_ws_text(&local, 700)
        } else {
            global_sol_trimmed.clone()
        };
        out.push(UnresolvedWorksheetCandidate {
            candidate_id: format!("cand_p{}_ex{}", ex.page, ex.number),
            page: ex.page,
            heading: format!("Exercise {}", ex.number),
            raw_text,
            solution_context: sol_ctx,
        });
    }

    // Pass B: Headerless / table / multi-column pages skipped by `HEADER_RE`.
    for (idx, page_text) in pages.iter().enumerate() {
        if out.len() >= max_candidates {
            break;
        }
        let page_no = idx + 1;
        if pages_with_exercises.contains(&page_no) {
            continue;
        }
        if !looks_like_unparsed_worksheet_page(page_text) {
            continue;
        }
        let heading = page_text
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| compact_ws_text(l.trim(), 72))
            .unwrap_or_else(|| format!("Page {page_no}"));
        out.push(UnresolvedWorksheetCandidate {
            candidate_id: format!("cand_p{page_no}"),
            page: page_no,
            heading,
            raw_text: compact_ws_text(page_text, 1200),
            solution_context: global_sol_trimmed.clone(),
        });
    }

    out
}

fn normalized_prompt_fp(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn content_words_of(s: &str, min_len: usize) -> HashSet<String> {
    s.split(|c: char| !c.is_alphabetic())
        .filter(|w| w.chars().count() >= min_len)
        .map(|w| w.to_lowercase())
        .collect()
}

/// Strictly validate Tier 3 rescued worksheet drafts against the PDF's own text, reject
/// ungrounded hallucinations, deduplicate against Tier 1 items, and convert to `Exercise`s.
#[allow(clippy::too_many_arguments)]
pub fn validate_and_convert_rescued_items(
    drafts: &[Tier3RescuedItemDraft],
    pages: &[String],
    existing_tier1: &[Exercise],
    id_prefix: &str,
    source: &ContentSource,
    concepts: &[String],
    level: Option<&str>,
    model_id: &str,
) -> Vec<Exercise> {
    let joined_pages = pages.join("\n");
    let pdf_words = content_words_of(&joined_pages, 4);
    let mut seen_fps: HashSet<String> = existing_tier1
        .iter()
        .filter_map(|e| e.prompt.as_deref())
        .map(normalized_prompt_fp)
        .filter(|fp| !fp.is_empty())
        .collect();
    let tier1_prompts: Vec<String> = existing_tier1
        .iter()
        .filter_map(|e| e.prompt.clone())
        .collect();

    let prefix = id_prefix.trim().trim_end_matches(':');
    let mut out: Vec<Exercise> = Vec::new();

    for draft in drafts {
        let prompt = draft
            .prompt
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let p_len = prompt.chars().count();
        if !(6..=420).contains(&p_len) {
            continue;
        }

        // Strict grounding check: draft must share real words with the PDF's own text.
        let quote = draft
            .source_quote
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if !quote.is_empty() {
            let q_words = content_words_of(&quote, 5);
            if !q_words.is_empty() {
                let hits = q_words.iter().filter(|w| pdf_words.contains(*w)).count();
                if hits * 2 < q_words.len() {
                    continue;
                }
            } else {
                let p_words = content_words_of(&prompt, 4);
                if p_words.is_empty() || !p_words.iter().any(|w| pdf_words.contains(w)) {
                    continue;
                }
            }
        } else {
            let p_words = content_words_of(&prompt, 4);
            if p_words.is_empty() || !p_words.iter().any(|w| pdf_words.contains(w)) {
                continue;
            }
        }

        // Deduplicate against Tier 1 and earlier rescued items.
        let fp = normalized_prompt_fp(&prompt);
        if fp.is_empty() || seen_fps.contains(&fp) {
            continue;
        }
        let near_dup_tier1 = tier1_prompts
            .iter()
            .any(|t1| crate::classical_ml::char_ngram_similarity(&prompt, t1) >= 88);
        if near_dup_tier1 {
            continue;
        }
        seen_fps.insert(fp);

        let clean_options: Vec<String> = draft
            .options
            .iter()
            .map(|o| o.trim().to_string())
            .filter(|o| !o.is_empty())
            .take(6)
            .collect();
        let clean_correct: Vec<String> = draft
            .correct
            .iter()
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty())
            .take(4)
            .collect();

        let blanks = count_blanks(&prompt);
        let kind = if clean_options.len() >= 2 {
            "choice.single".to_string()
        } else if blanks > 0 || prompt.contains("___") {
            "cloze".to_string()
        } else {
            "text.short".to_string()
        };

        let payload = if kind == "choice.single" {
            Some(serde_json::json!({ "options": clean_options }))
        } else if kind == "cloze" {
            Some(serde_json::json!({
                "template": prompt,
                "blanks": blanks.max(1),
            }))
        } else {
            None
        };
        let answer = if clean_correct.is_empty() {
            None
        } else {
            Some(serde_json::json!({ "correct": clean_correct }))
        };

        let hash = sha256_hex(format!("{prefix}|{}", prompt.to_lowercase()).as_bytes());
        let ex_id = format!("{prefix}:tier3:{}", &hash[..10.min(hash.len())]);
        let ex = Exercise {
            id: ex_id,
            kind,
            version: 1,
            stimulus: None,
            prompt: Some(prompt),
            payload,
            answer,
            grading: Grading::Assistant,
            grader: Some(Grader {
                source: Grading::Assistant,
                role: None,
                actor_id: None,
                feedback: if quote.is_empty() {
                    None
                } else {
                    Some(quote.chars().take(180).collect())
                },
                version: Some(format!("tier3-worksheet-v1:{model_id}")),
            }),
            concepts: concepts.to_vec(),
            level: level.map(String::from),
            media: Vec::new(),
            source: source.clone(),
            origin: "tier3".to_string(),
        };
        if ex.validate().is_ok() {
            out.push(ex);
        }
    }

    out
}

/// Directory holding non-destructive Tier 3 rescued worksheet caches (`<archive_root>/state/worksheet-rescue/`).
pub fn worksheet_rescue_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("state").join("worksheet-rescue")
}

/// Canonical cache file path for one PDF's rescued worksheet exercises.
pub fn rescued_worksheet_path(archive_root: &Path, pdf_sha256: &str) -> PathBuf {
    worksheet_rescue_dir(archive_root).join(format!("{}.json", safe_rescue_key(pdf_sha256)))
}

/// Load cached rescued worksheet exercises for `pdf_sha256`, if present and valid.
pub fn load_rescued_worksheet_cache(
    archive_root: &Path,
    pdf_sha256: &str,
) -> Option<RescuedWorksheetCache> {
    let raw = fs::read_to_string(rescued_worksheet_path(archive_root, pdf_sha256)).ok()?;
    serde_json::from_str::<RescuedWorksheetCache>(&raw).ok()
}

fn save_rescued_worksheet_cache(
    archive_root: &Path,
    cache: &RescuedWorksheetCache,
) -> Result<(), String> {
    let dir = worksheet_rescue_dir(archive_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    let path = rescued_worksheet_path(archive_root, &cache.pdf_sha256);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(cache)
        .map_err(|e| format!("Failed to serialize rescued worksheet cache: {}", e))?;
    fs::write(&tmp, json).map_err(|e| format!("Failed to write {}: {}", tmp.display(), e))?;
    fs::rename(&tmp, &path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Failed to replace {}: {}", path.display(), e)
    })
}

/// Merge fresh Tier 3 rescued exercises into `state/worksheet-rescue/<sha>.json`, strictly
/// honoring `origin_rank` (`user`/`native` > `tier3`) and skipping dismissed exercise IDs.
pub fn merge_and_save_rescued_worksheet(
    archive_root: &Path,
    course_id: &str,
    relative_pdf_path: &str,
    pdf_sha256: &str,
    model_id: &str,
    rescued_pages: &[usize],
    fresh_tier3: &[Exercise],
) -> Result<RescuedWorksheetCache, String> {
    let existing = load_rescued_worksheet_cache(archive_root, pdf_sha256);
    let dismissed_ids = existing
        .as_ref()
        .map(|c| c.dismissed_ids.clone())
        .unwrap_or_default();
    let dismissed_set: HashSet<&str> = dismissed_ids.iter().map(String::as_str).collect();
    let tier3_rank = origin_rank("tier3");

    let mut merged: Vec<Exercise> = Vec::new();
    let mut protected_ids: HashSet<String> = HashSet::new();

    if let Some(prev) = existing.as_ref() {
        for e in &prev.exercises {
            if dismissed_set.contains(e.id.as_str()) {
                continue;
            }
            if origin_rank(&e.origin) > tier3_rank {
                protected_ids.insert(e.id.clone());
                merged.push(e.clone());
            }
        }
    }
    for e in fresh_tier3 {
        if dismissed_set.contains(e.id.as_str()) || protected_ids.contains(&e.id) {
            continue;
        }
        protected_ids.insert(e.id.clone());
        merged.push(e.clone());
    }

    let mut pages_set: Vec<usize> = existing
        .as_ref()
        .map(|c| c.rescued_pages.clone())
        .unwrap_or_default();
    for &p in rescued_pages {
        if p > 0 && !pages_set.contains(&p) {
            pages_set.push(p);
        }
    }
    pages_set.sort_unstable();

    let cache = RescuedWorksheetCache {
        schema_version: WORKSHEET_RESCUE_SCHEMA_VERSION,
        course_id: course_id.to_string(),
        relative_pdf_path: relative_pdf_path.to_string(),
        pdf_sha256: pdf_sha256.to_string(),
        generated_at: crate::events::now_iso(),
        model_id: model_id.to_string(),
        rescued_pages: pages_set,
        dismissed_ids,
        exercises: merged,
    };
    save_rescued_worksheet_cache(archive_root, &cache)?;
    Ok(cache)
}

/// Promote a Tier 3 rescued exercise to `origin: "user"` (`"verify"`) or hide it permanently
/// (`"dismiss"`).
pub fn review_rescued_worksheet_exercise(
    archive_root: &Path,
    pdf_sha256: &str,
    exercise_id: &str,
    action: &str,
    updated_answer: Option<&str>,
) -> Result<RescuedWorksheetCache, String> {
    let mut cache = load_rescued_worksheet_cache(archive_root, pdf_sha256)
        .ok_or_else(|| "No rescued worksheet cache found for this PDF yet.".to_string())?;
    match action.trim().to_ascii_lowercase().as_str() {
        "verify" => {
            let Some(ex) = cache.exercises.iter_mut().find(|e| e.id == exercise_id) else {
                return Err(format!("Rescued exercise `{exercise_id}` was not found."));
            };
            if let Some(ans) = updated_answer.map(str::trim).filter(|s| !s.is_empty()) {
                ex.answer = Some(serde_json::json!({ "correct": [ans] }));
            }
            ex.origin = "user".to_string();
            ex.grading = Grading::Key;
            cache.dismissed_ids.retain(|id| id != exercise_id);
        }
        "dismiss" => {
            cache.exercises.retain(|e| e.id != exercise_id);
            if !cache.dismissed_ids.iter().any(|id| id == exercise_id) {
                cache.dismissed_ids.push(exercise_id.to_string());
            }
        }
        other => {
            return Err(format!(
                "Unknown review action `{other}` — expected `verify` or `dismiss`."
            ));
        }
    }
    cache.generated_at = crate::events::now_iso();
    save_rescued_worksheet_cache(archive_root, &cache)?;
    Ok(cache)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exercises_items_blanks_choices_and_solutions() {
        let page1 = "Exercise 1: Complete the sentences with the correct German words:1. Ich schlafe in dem __________. (bed)2. In der __________ ist Wasser. (bathtub)Exercise 2: Choose the correct answer:1. Wo schläfst du? a) Im Wohnzimmerb) Im Schlafzimmerc) In der Küche".to_string();
        let page2 = "Exercise 1 (solution):1. Ich schlafe in dem Bett. (I sleep in the bed.)2. In der Badewanne ist Wasser.".to_string();
        let ws = parse_worksheet_pages(&[page1, page2]);
        assert_eq!(ws.exercises.len(), 2);
        assert_eq!(ws.exercises[0].number, 1);
        assert_eq!(ws.exercises[0].items.len(), 2);
        assert_eq!(ws.exercises[0].items[0].blanks, 1);
        assert_eq!(ws.exercises[1].items[0].choices.len(), 3);
        assert_eq!(ws.exercises[1].page, 1);
        assert_eq!(ws.exercises[0].solution.len(), 2);
        assert!(ws.exercises[0].instruction.contains("Complete the sentences"));
    }

    #[test]
    fn no_exercises_means_empty_worksheet() {
        let ws = parse_worksheet_pages(&["just some prose".to_string()]);
        assert!(ws.exercises.is_empty());
        assert_eq!(ws.intro, "just some prose");
    }

    #[test]
    fn multi_chapter_solutions_pair_locally_and_ignore_parenthetical_hints_and_ordinals() {
        let ch1 = "Exercise 1: Fill in (as seen in exercise 1 of the intro): 1. Das ___ steht hier. (sofa) Wir feiern am 2. Mai im ___ . (tub) 2. Die Lampe ist neu.\nExercise 1 (solution): 1. Sofa / Bad 2. Die Lampe ist neu.".to_string();
        let ch2 = "Exercise 1: Second chapter: 1. Der Hund schläft. 2. Die Katze spielt. 3. Der Vogel singt.\nExercise 1 (solution): 1. schläft 2. spielt 3. singt".to_string();

        let ws = parse_worksheet_pages(&[ch1, ch2]);
        assert_eq!(ws.exercises.len(), 2);
        // Chapter 1 Exercise 1: 2 items (not split by "exercise 1" in prose or "am 2. Mai"),
        // and "(sofa) ... (tub)" must NOT be misparsed as `a)` / `b)` multiple-choice options.
        assert_eq!(ws.exercises[0].items.len(), 2);
        assert!(ws.exercises[0].items[0].choices.is_empty());
        assert_eq!(ws.exercises[0].items[0].blanks, 2);
        assert_eq!(ws.exercises[0].solution.len(), 2);

        // Chapter 2 Exercise 1 pairs with Chapter 2's 3-item solution, not Chapter 1's 2-item solution!
        assert_eq!(ws.exercises[1].items.len(), 3);
        assert_eq!(ws.exercises[1].solution.len(), 3);
        assert_eq!(ws.exercises[1].solution[2].text, "singt");

        // Glued sentence-ending period `pronouns.1.` must still parse item 1, while `1.2.` is skipped.
        let glued = "Exercise 4: Fill in the blanks with personal pronouns.1. Ich gehe (1.2. note) 2. Du gehst".to_string();
        let ws_glued = parse_worksheet_pages(&[glued]);
        assert_eq!(ws_glued.exercises[0].items.len(), 2);
    }

    #[test]
    fn high_confidence_worksheets_convert_into_valid_content_exercises() {
        let page1 = "Exercise 1: Complete the sentences: 1. Ich schlafe in dem __________. (bed) 2. In der __________ ist Wasser. (bathtub)\nExercise 2: Choose: 1. Wo schläfst du? a) Im Wohnzimmerb) Im Schlafzimmerc) In der Küche\nExercise 3: Unsolved open task: 1. Write a story.".to_string();
        let page2 = "Exercise 1 (solution): 1. Ich schlafe in dem Bett. (I sleep in the bed.) 2. In der Badewanne ist Wasser.\nExercise 2 (solution): 1. b)".to_string();
        let ws = parse_worksheet_pages(&[page1, page2]);
        let src = ContentSource {
            platform: "thinkific".into(),
            url: None,
            content_hash: None,
        };
        let converted = worksheet_to_exercises(
            &ws,
            "a1:house",
            &src,
            &["de:vocab:house".into()],
            Some("A1"),
        );
        // Exercise 1 (2 cloze items) + Exercise 2 (1 choice.single item); Exercise 3 skipped (unsolved).
        assert_eq!(converted.len(), 3);
        for ex in &converted {
            ex.validate().unwrap();
            assert_eq!(ex.origin, "tier1");
            assert_eq!(ex.grading, Grading::Key);
        }
        assert_eq!(converted[0].kind, "cloze");
        assert_eq!(
            converted[0].answer.as_ref().unwrap()["correct"],
            serde_json::json!(["Bett"])
        );
        assert_eq!(converted[1].kind, "cloze");
        assert_eq!(
            converted[1].answer.as_ref().unwrap()["correct"],
            serde_json::json!(["Badewanne"])
        );
        assert_eq!(converted[2].kind, "choice.single");
        assert_eq!(
            converted[2].answer.as_ref().unwrap()["correct"],
            serde_json::json!(["Im Schlafzimmer"])
        );
    }

    #[test]
    fn finds_unresolved_table_and_misaligned_candidates_and_rejects_hallucinated_tier3_items() {
        let p1 = "Exercise 1: Complete: 1. Ich schlafe in dem __________. (bed)\nExercise 1 (solution): 1. Ich schlafe in dem Bett.".to_string();
        let p2 = "Übung Tabelle — Artikel ergänzen\nMaskulin | Feminin | Neutrum\nder Tisch | ___ Lampe | ___ Buch\n___ Apfel | die Tür | ___ Wasser".to_string();
        let p3 = "Exercise 2: Translate these sentences:\n1. Good morning!\n2. Thank you very much.".to_string();
        let p4 = "Solutions\nExercise 2: Guten Morgen! Vielen Dank!".to_string();
        let pages = vec![p1, p2, p3, p4];
        let ws = parse_worksheet_pages(&pages);
        let cands = find_unresolved_worksheet_candidates(&pages, &ws, 6);
        assert!(cands.iter().any(|c| c.page == 3 && c.heading.contains("Exercise 2")));
        assert!(cands.iter().any(|c| c.page == 2));
        assert!(cands.iter().all(|c| c.page != 4));

        let src = ContentSource {
            platform: "pdf-worksheet".into(),
            url: None,
            content_hash: None,
        };
        let tier1 = worksheet_to_exercises(&ws, "c1:ws", &src, &["de:vocab:house".into()], Some("A1"));
        let drafts = vec![
            Tier3RescuedItemDraft {
                kind: "cloze".into(),
                page: 2,
                prompt: "der Tisch | ___ Lampe | ___ Buch".into(),
                options: Vec::new(),
                correct: vec!["die".into()],
                source_quote: "der Tisch | ___ Lampe | ___ Buch".into(),
            },
            // Hallucination: none of these words appear in the PDF.
            Tier3RescuedItemDraft {
                kind: "text.short".into(),
                page: 2,
                prompt: "Explain quantum entanglement superconductors".into(),
                options: Vec::new(),
                correct: vec!["qubits".into()],
                source_quote: "quantum entanglement superconductors".into(),
            },
            // Duplicate of Tier 1 item -> skipped.
            Tier3RescuedItemDraft {
                kind: "cloze".into(),
                page: 1,
                prompt: "Complete:\nIch schlafe in dem __________. (bed)".into(),
                options: Vec::new(),
                correct: vec!["Bett".into()],
                source_quote: "Ich schlafe in dem".into(),
            },
        ];
        let rescued = validate_and_convert_rescued_items(
            &drafts,
            &pages,
            &tier1,
            "c1:ws",
            &src,
            &["de:grammar:noun-gender".into()],
            Some("A1"),
            "qwen-test",
        );
        assert_eq!(rescued.len(), 1);
        rescued[0].validate().unwrap();
        assert_eq!(rescued[0].origin, "tier3");
        assert_eq!(rescued[0].grading, Grading::Assistant);
    }

    #[test]
    fn rescued_worksheet_cache_persists_in_state_preserves_user_edits_and_remembers_dismissals() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_ws_rescue_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let src = ContentSource {
            platform: "pdf-worksheet".into(),
            url: None,
            content_hash: None,
        };
        let mk = |id: &str, prompt: &str, origin: &str| Exercise {
            id: id.into(),
            kind: "text.short".into(),
            version: 1,
            stimulus: None,
            prompt: Some(prompt.into()),
            payload: None,
            answer: Some(serde_json::json!({ "correct": ["old"] })),
            grading: Grading::Assistant,
            grader: None,
            concepts: Vec::new(),
            level: Some("A1".into()),
            media: Vec::new(),
            source: src.clone(),
            origin: origin.into(),
        };

        let ex1 = mk("ex-1", "Translate: Good morning", "tier3");
        let ex2 = mk("ex-2", "Translate: Good evening", "tier3");
        let saved = merge_and_save_rescued_worksheet(
            &dir,
            "de-a1",
            "01_M/01_L/ws.pdf",
            "deadbeef",
            "qwen-test",
            &[2],
            &[ex1.clone(), ex2.clone()],
        )
        .unwrap();
        assert!(rescued_worksheet_path(&dir, "deadbeef").is_file());
        assert_eq!(saved.exercises.len(), 2);

        // Verify ex-1 with an updated answer -> promotes to user / Grading::Key.
        let verified = review_rescued_worksheet_exercise(
            &dir,
            "deadbeef",
            "ex-1",
            "verify",
            Some("Guten Morgen"),
        )
        .unwrap();
        let v1 = verified.exercises.iter().find(|e| e.id == "ex-1").unwrap();
        assert_eq!(v1.origin, "user");
        assert_eq!(v1.grading, Grading::Key);
        assert_eq!(v1.answer.as_ref().unwrap()["correct"], serde_json::json!(["Guten Morgen"]));

        // Dismiss ex-2.
        let after_dismiss = review_rescued_worksheet_exercise(
            &dir,
            "deadbeef",
            "ex-2",
            "dismiss",
            None,
        )
        .unwrap();
        assert!(after_dismiss.exercises.iter().all(|e| e.id != "ex-2"));
        assert!(after_dismiss.dismissed_ids.contains(&"ex-2".to_string()));

        // Re-running Tier 3 must NOT overwrite user-verified ex-1 or resurrect dismissed ex-2.
        let remerged = merge_and_save_rescued_worksheet(
            &dir,
            "de-a1",
            "01_M/01_L/ws.pdf",
            "deadbeef",
            "qwen-test-v2",
            &[2, 3],
            &[ex1, ex2],
        )
        .unwrap();
        assert_eq!(remerged.exercises.len(), 1);
        assert_eq!(remerged.exercises[0].id, "ex-1");
        assert_eq!(remerged.exercises[0].origin, "user");
        assert_eq!(
            remerged.exercises[0].answer.as_ref().unwrap()["correct"],
            serde_json::json!(["Guten Morgen"])
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
