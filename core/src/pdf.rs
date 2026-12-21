//! `pdf.rs` — Best-effort text extraction from PDF files for local analysis.
//!
//! Uses `pdf-extract` (a thin wrapper over `lopdf`) to pull the text layer out of a
//! PDF. This works for PDFs that already contain text; scanned/image-only PDFs need
//! OCR, which is intentionally out of scope.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;

/// Extract a PDF's text layer, returning an empty string on any error or library panic.
///
/// Failures (including upstream `pdf-extract` panics on malformed CMap/font tables) are
/// treated as "no text" rather than fatal crashes so a single unreadable PDF never breaks
/// catalogue building.
pub fn extract_text(path: &Path) -> String {
    let raw = catch_unwind(AssertUnwindSafe(|| pdf_extract::extract_text(path)))
        .ok()
        .and_then(|res| res.ok())
        .unwrap_or_default();
    crate::text_hygiene::sanitize_text_encoding(&raw)
}

/// Extract a PDF's text layer page by page (1 page = 1 `String`). Empty on error or panic.
///
/// Used to map pages of a course textbook/workbook to individual lessons.
pub fn extract_pages(path: &Path) -> Vec<String> {
    catch_unwind(AssertUnwindSafe(|| pdf_extract::extract_text_by_pages(path)))
        .ok()
        .and_then(|res| res.ok())
        .unwrap_or_default()
        .into_iter()
        .map(|p| crate::text_hygiene::sanitize_text_encoding(&p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_pdf_returns_empty_string_instead_of_panicking() {
        let text = extract_text(Path::new("definitely-does-not-exist.pdf"));
        assert!(text.is_empty());
    }

    #[test]
    fn missing_pdf_returns_no_pages() {
        assert!(extract_pages(Path::new("definitely-does-not-exist.pdf")).is_empty());
    }

    #[test]
    fn corrupt_non_pdf_bytes_return_empty_without_panicking() {
        let path = std::env::temp_dir().join(format!("anamnesis_corrupt_test_{}.pdf", std::process::id()));
        std::fs::write(&path, b"%PDF-1.4\n1 0 obj\n<< /Broken /Stream >>\n%%EOF").unwrap();
        assert!(extract_text(&path).is_empty());
        assert!(extract_pages(&path).is_empty());
        let _ = std::fs::remove_file(&path);
    }
}
