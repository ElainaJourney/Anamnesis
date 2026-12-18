//! `examples/overlaps.rs` — print deterministic overlap candidates for an archive.
//!
//! Usage:
//!   cargo run -p anamnesis-core --example overlaps -- <archive_root>
//!   cargo run -p anamnesis-core --example overlaps -- --write <archive_root>
//!
//! Read-only by default: builds the Tier 1 catalogues (course metadata, lesson text,
//! quiz text, PDF text layer), detects course series, and prints:
//!   - courseOverlaps: ranked course-level candidate pairs
//!   - series: courses grouped by source site and ordered by CEFR level / number
//!   - lessonOverlaps: top cross-course lesson-level matches
//!
//! `--write` additionally recomputes and saves `<archive_root>/state/library-analysis.json`
//! (user-edited `origin: "user"` series are preserved).

use anamnesis_core::analysis::{
    build_catalogs, compute_book_mappings_from_sources, compute_lesson_overlaps, compute_overlaps,
    detect_series, refresh_library_analysis,
};
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!(
        "Usage: cargo run -p anamnesis-core --example overlaps -- [--write] <archive_root>"
    );
    std::process::exit(2);
}

fn main() {
    let mut write = false;
    let mut path_arg: Option<String> = None;
    for a in std::env::args().skip(1) {
        if a == "--write" {
            write = true;
        } else if path_arg.is_none() {
            path_arg = Some(a);
        } else {
            eprintln!("Unexpected argument: {}", a);
            usage();
        }
    }
    let raw = match path_arg {
        Some(v) => v,
        None => usage(),
    };
    let root = PathBuf::from(raw);
    if !root.is_dir() {
        eprintln!("Not a directory: {}", root.display());
        std::process::exit(2);
    }

    if write {
        match refresh_library_analysis(&root) {
            Ok(analysis) => {
                eprintln!(
                    "saved {} (schema {})",
                    anamnesis_core::analysis::library_analysis_path(&root).display(),
                    analysis.schema_version
                );
                println!(
                    "{}",
                    serde_json::to_string_pretty(&analysis).unwrap_or_else(|_| "{}".to_string())
                );
            }
            Err(e) => {
                eprintln!("Failed to refresh library analysis: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    let (entries, lessons, book_sources) = match build_catalogs(&root) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("Failed to build catalogues: {}", e);
            std::process::exit(1);
        }
    };
    let course_overlaps = compute_overlaps(&entries);
    let series = detect_series(&entries);
    let lesson_overlaps = compute_lesson_overlaps(&lessons);
    let book_mappings = compute_book_mappings_from_sources(&lessons, &book_sources).0;

    eprintln!(
        "courses: {}   course overlaps: {}   series: {}   lessons: {}   lesson matches: {}",
        entries.len(),
        course_overlaps.len(),
        series.len(),
        lessons.len(),
        lesson_overlaps.len()
    );

    let out = serde_json::json!({
        "courseOverlaps": course_overlaps,
        "series": series,
        "lessonOverlaps": lesson_overlaps,
        "bookMappings": book_mappings,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&out).unwrap_or_else(|_| "{}".to_string())
    );
}
