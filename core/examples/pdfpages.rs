//! `examples/pdfpages.rs` — dump per-page text of a PDF (for checking page mapping).
//!
//! Usage:
//!   cargo run -p anamnesis-core --example pdfpages -- <file.pdf> [pages-to-print]

use anamnesis_core::pdf::extract_pages;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let raw = match args.next() {
        Some(v) => v,
        None => {
            eprintln!("Usage: cargo run -p anamnesis-core --example pdfpages -- <file.pdf> [pages]");
            std::process::exit(2);
        }
    };
    let show: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(3);
    let pages = extract_pages(&PathBuf::from(raw));
    eprintln!("pages: {}", pages.len());
    for (i, p) in pages.iter().take(show).enumerate() {
        let snippet: String = p.chars().take(600).collect();
        println!("=== page {} ===\n{}", i + 1, snippet);
    }
}
