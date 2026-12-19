//! `worksheet.rs` — Tier 1 worksheet prototype: deterministic structure extraction from
//! exercise PDFs.
//!
//! Reads the flat per-page text produced by `pdf::extract_pages` and recovers the regular
//! `Exercise N:` / numbered items / `___` blanks / `a) b) c)` options / `(solution)` blocks
//! the SpeedyGerman PDFs use. Prompt text is kept verbatim; nothing is rewritten.
//!
//! Prototype scope: correctness depends on a regular PDF text layer. Layout, images and
//! tables are not recovered, and no confidence threshold is enforced yet.

use regex::Regex;
use serde::{Deserialize, Serialize};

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

    let header_re =
        Regex::new(r"(?i)exercise\s+(\d+)\s*(\(\s*solution\s*\))?\s*[:.\-]?\s*").unwrap();

    struct Header<'a> {
        start: usize,
        end: usize,
        number: u32,
        is_solution: bool,
        page: usize,
        _text: &'a str,
    }
    let headers: Vec<Header> = header_re
        .captures_iter(&joined)
        .filter_map(|cap| {
            let number: u32 = cap[1].parse().ok()?;
            let whole = cap.get(0)?;
            Some(Header {
                start: whole.start(),
                end: whole.end(),
                number,
                is_solution: cap.get(2).is_some(),
                page: page_of(whole.start()),
                _text: "",
            })
        })
        .collect();

    let mut tasks: Vec<(u32, usize, String)> = Vec::new();
    let mut solutions: Vec<(u32, String)> = Vec::new();
    for (i, h) in headers.iter().enumerate() {
        let block_end = headers.get(i + 1).map(|n| n.start).unwrap_or(joined.len());
        if h.end > block_end {
            continue;
        }
        let block = joined[h.end..block_end].trim();
        if h.is_solution {
            solutions.push((h.number, block.to_string()));
        } else {
            tasks.push((h.number, h.page, block.to_string()));
        }
    }

    let mut exercises = Vec::new();
    for (number, page, block) in &tasks {
        let (instruction, numbered_items) = split_numbered_items(block);
        let items: Vec<WorksheetItem> = numbered_items
            .into_iter()
            .map(|(num, text)| WorksheetItem {
                number: num,
                blanks: count_blanks(&text),
                choices: choices_of(&text),
                text,
            })
            .collect();
        let solution = solutions
            .iter()
            .find(|(n, _)| n == number)
            .map(|(_, block)| {
                split_numbered_items(block)
                    .1
                    .into_iter()
                    .map(|(num, text)| WorksheetSolutionItem { number: num, text })
                    .collect()
            })
            .unwrap_or_default();
        exercises.push(WorksheetExercise {
            number: *number,
            page: *page,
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
    let number_re = Regex::new(r"(?m)(\d+)\.\s*").unwrap();
    let mut selected: Vec<(usize, usize, u32)> = Vec::new();
    let mut expected = 1u32;
    for cap in number_re.captures_iter(s) {
        let n: u32 = match cap[1].parse() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let whole = cap.get(0).unwrap();
        // Skip decimals like `3.14` (the next char after the dot is a digit).
        if s[whole.end()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
        {
            continue;
        }
        if n == expected {
            selected.push((cap.get(1).unwrap().start(), whole.end(), n));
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
    Regex::new(r"_{2,}").unwrap().find_iter(s).count()
}

/// Extract multiple-choice options if consecutive `a)`, `b)`, `c)` markers exist.
fn choices_of(s: &str) -> Vec<String> {
    let re = Regex::new(r"([a-eA-E])\)").unwrap();
    let mut selected: Vec<(usize, usize)> = Vec::new();
    let mut expected = b'a';
    for m in re.find_iter(s) {
        let ch = s.as_bytes().get(m.start()).copied().unwrap_or(0) as char;
        if ch.to_ascii_lowercase() as u8 == expected {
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
}
