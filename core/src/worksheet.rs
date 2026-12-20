//! `worksheet.rs` — Tier 1 worksheet prototype: deterministic structure extraction from
//! exercise PDFs.
//!
//! Reads the flat per-page text produced by `pdf::extract_pages` and recovers the regular
//! `Exercise N:` / numbered items / `___` blanks / `a) b) c)` options / `(solution)` blocks
//! the SpeedyGerman PDFs use. Prompt text is kept verbatim; nothing is rewritten.
//!
//! Prototype scope: correctness depends on a regular PDF text layer. Layout, images and
//! tables are not recovered, and no confidence threshold is enforced yet.

use crate::content::{ContentSource, Exercise, Grader, Grading};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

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
}
