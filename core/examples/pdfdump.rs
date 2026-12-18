//! `examples/pdfdump.rs` — print a PDF's extracted text (for checking `pdf.rs`).
//!
//! Usage:
//!   cargo run -p anamnesis-core --example pdfdump -- <file.pdf>

use anamnesis_core::pdf::extract_text;
use std::path::PathBuf;

fn main() {
    let raw = match std::env::args().nth(1) {
        Some(v) => v,
        None => {
            eprintln!("Usage: cargo run -p anamnesis-core --example pdfdump -- <file.pdf>");
            std::process::exit(2);
        }
    };
    let path = PathBuf::from(raw);
    let text = extract_text(&path);
    eprintln!("chars: {}", text.chars().count());
    println!("{}", text);
}
