//! `pdf.rs` — Best-effort text extraction from PDF files for local analysis.
//!
//! Uses `pdf-extract` (a thin wrapper over `lopdf`) to pull the text layer out of a
//! PDF. This works for PDFs that already contain text; scanned/image-only PDFs need
//! OCR, which is intentionally out of scope.

use std::path::Path;

/// Extract a PDF's text layer, returning an empty string on any failure.
///
/// Failures are treated as "no text" rather than errors so a single unreadable PDF
/// never breaks catalogue building.
pub fn extract_text(path: &Path) -> String {
    pdf_extract::extract_text(path).unwrap_or_default()
}

/// Extract a PDF's text layer page by page (1 page = 1 `String`). Empty on failure.
///
/// Used to map pages of a course textbook/workbook to individual lessons.
pub fn extract_pages(path: &Path) -> Vec<String> {
    pdf_extract::extract_text_by_pages(path).unwrap_or_default()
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
}
