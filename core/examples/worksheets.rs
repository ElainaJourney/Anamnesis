//! `examples/worksheets.rs` — prototype: scan exercise PDFs and measure the parse.
//!
//! Usage:
//!   cargo run -p anamnesis-core --example worksheets -- <file.pdf>
//!   cargo run -p anamnesis-core --example worksheets -- --scan <archive_root>
//!
//! A single file prints the parsed worksheet JSON. `--scan` walks every PDF under the
//! archive and prints coverage statistics (how many parsed into exercises/items/blanks).

use anamnesis_core::content::ContentSource;
use anamnesis_core::pdf::extract_pages;
use anamnesis_core::worksheet::{parse_worksheet_pages, worksheet_to_exercises};
use std::path::{Path, PathBuf};

fn collect_pdfs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with("._") {
            continue;
        }
        if path.is_dir() {
            collect_pdfs(&path, out);
        } else if name.to_ascii_lowercase().ends_with(".pdf") {
            out.push(path);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: worksheets -- <file.pdf> | --scan <archive_root>");
        std::process::exit(2);
    }

    if args[0] == "--scan" {
        let root = Path::new(&args[1]);
        let mut pdfs = Vec::new();
        collect_pdfs(root, &mut pdfs);
        pdfs.sort();

        let mut parsed_any = 0usize;
        let mut with_exercises = 0usize;
        let mut exercises = 0usize;
        let mut items = 0usize;
        let mut blank_items = 0usize;
        let mut choice_items = 0usize;
        let mut exercises_with_solution = 0usize;
        let mut exercises_fully_solved = 0usize;
        let mut instruction_only = 0usize;
        let mut converted_cloze = 0usize;
        let mut converted_choice = 0usize;
        let mut converted_short = 0usize;
        let mut no_exercises: Vec<String> = Vec::new();
        let mut mismatch_samples: Vec<String> = Vec::new();
        let mut mismatch_by_file: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

        for pdf in &pdfs {
            let pages = extract_pages(pdf);
            if pages.is_empty() {
                continue;
            }
            let ws = parse_worksheet_pages(&pages);
            parsed_any += 1;
            if ws.exercises.is_empty() {
                no_exercises.push(pdf.display().to_string());
                continue;
            }
            let converted = worksheet_to_exercises(
                &ws,
                "scan",
                &ContentSource::default(),
                &[],
                None,
            );
            for c in &converted {
                match c.kind.as_str() {
                    "cloze" => converted_cloze += 1,
                    "choice.single" => converted_choice += 1,
                    _ => converted_short += 1,
                }
            }
            with_exercises += 1;
            exercises += ws.exercises.len();
            for ex in &ws.exercises {
                items += ex.items.len();
                if ex.items.is_empty() {
                    instruction_only += 1;
                }
                blank_items += ex.items.iter().filter(|i| i.blanks > 0).count();
                choice_items += ex.items.iter().filter(|i| !i.choices.is_empty()).count();
                if !ex.solution.is_empty() {
                    exercises_with_solution += 1;
                    if ex.solution.len() == ex.items.len() {
                        exercises_fully_solved += 1;
                    } else {
                        let short: String = pdf
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        *mismatch_by_file.entry(short.clone()).or_default() += 1;
                        if mismatch_samples.len() < 12 {
                            mismatch_samples.push(format!(
                                "{short} | ex {} | items {} | sol {} | {}",
                                ex.number,
                                ex.items.len(),
                                ex.solution.len(),
                                ex.instruction.chars().take(60).collect::<String>()
                            ));
                        }
                    }
                }
            }
        }

        println!("pdfs scanned: {}", pdfs.len());
        println!("pdfs with a text layer: {parsed_any}");
        println!("pdfs with >=1 exercise: {with_exercises}");
        println!("exercises: {exercises}");
        println!("items: {items}");
        println!("  items with blanks: {blank_items}");
        println!("  items with choices: {choice_items}");
        println!("exercises with a solution block: {exercises_with_solution}");
        println!("  ...of which solution count == item count: {exercises_fully_solved}");
        println!(
            "playable content::Exercise items emitted (high-confidence): {} (cloze: {}, choice.single: {}, text.short: {})",
            converted_cloze + converted_choice + converted_short,
            converted_cloze,
            converted_choice,
            converted_short
        );
        println!("exercises with no numbered items (instruction-only): {instruction_only}");
        println!("pdfs with a text layer but no exercises ({}):", no_exercises.len());
        for p in no_exercises.iter().take(12) {
            println!("  {p}");
        }
        println!("solution-count mismatch samples:");
        for m in &mismatch_samples {
            println!("  {m}");
        }
        println!("mismatch by file (top 10):");
        let mut mf: Vec<(&String, &usize)> = mismatch_by_file.iter().collect();
        mf.sort_by(|a, b| b.1.cmp(a.1));
        for (name, count) in mf.iter().take(10) {
            println!("  {name}: {count}");
        }
    } else {
        let path = Path::new(&args[0]);
        let pages = extract_pages(path);
        eprintln!("pages: {}", pages.len());
        let ws = parse_worksheet_pages(&pages);
        println!(
            "{}",
            serde_json::to_string_pretty(&ws).unwrap_or_else(|_| "{}".to_string())
        );
    }
}
