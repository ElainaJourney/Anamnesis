//! `examples/pdfimages.rs` — list the image XObjects embedded in a PDF.
//!
//! Usage:
//!   cargo run -p anamnesis-core --example pdfimages -- <file.pdf>
//!
//! A quick check for the worksheet prototype: does this PDF carry raster images at all?

use lopdf::{Document, Object};

fn main() {
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            eprintln!("Usage: cargo run -p anamnesis-core --example pdfimages -- <file.pdf>");
            std::process::exit(2);
        }
    };
    let doc = match Document::load(&path) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("load failed: {e}");
            std::process::exit(1);
        }
    };
    let mut total = 0usize;
    for (id, obj) in &doc.objects {
        if let Object::Stream(stream) = obj {
            let is_image =
                matches!(stream.dict.get(b"Subtype"), Ok(Object::Name(n)) if n.as_slice() == b"Image");
            if !is_image {
                continue;
            }
            total += 1;
            let w = stream
                .dict
                .get(b"Width")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            let h = stream
                .dict
                .get(b"Height")
                .ok()
                .and_then(|o| o.as_i64().ok())
                .unwrap_or(0);
            let filter = stream
                .dict
                .get(b"Filter")
                .map(|f| format!("{f:?}"))
                .unwrap_or_default();
            println!(
                "{id:?} {w}x{h} filter={filter} {}B",
                stream.content.len()
            );
        }
    }
    println!("images: {total}");
}
