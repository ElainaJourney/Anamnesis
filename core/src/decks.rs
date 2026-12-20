//! `decks.rs` — Human-readable Flashcard Decks & Anki CSV/TXT Importer.
//!
//! Stores user-created and imported flashcard decks directly on disk as readable JSON
//! under `<archive_root>/decks/<deck-slug>.deck.json` ("Filesystem-as-Database").
//!
//! Supported imports right out of the box (zero CLI, zero external crates):
//!   - **Anki `.txt` Exports** (tab-separated, with `#separator:`, `#html:`, `#notetype:` headers)
//!   - **Standard 2-column CSV** (including Anki CSV exports & Anamnesis Quiz Anki CSV exports)
//!   - **Direct in-app card creation** (`add_card_to_deck`)
//!
//! Because FSRS scheduling state lives exclusively in `state/events.jsonl`, these deck
//! files stay clean, portable, and safe to share or back up!

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// A single flashcard stored inside `<archive_root>/decks/<slug>.deck.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckCard {
    pub id: String,
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// A portable, human-readable flashcard deck.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlashcardDeck {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub cards: Vec<DeckCard>,
}

fn default_schema_version() -> u32 {
    1
}

/// Summary returned when importing a deck file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckImportResult {
    pub deck_id: String,
    pub deck_title: String,
    pub imported_count: usize,
    pub total_cards_in_deck: usize,
}

/// Canonical folder for portable flashcard decks: `<archive_root>/decks/`.
pub fn decks_dir(archive_root: &Path) -> PathBuf {
    archive_root.join("decks")
}

/// Load every `*.deck.json` file from `<archive_root>/decks/`.
pub fn list_decks(archive_root: &Path) -> Result<Vec<FlashcardDeck>, String> {
    let dir = decks_dir(archive_root);
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut decks = Vec::new();
    let entries =
        fs::read_dir(&dir).map_err(|e| format!("Could not read {}: {}", dir.display(), e))?;

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.ends_with(".deck.json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(deck) = serde_json::from_str::<FlashcardDeck>(&raw) {
                decks.push(deck);
            }
        }
    }

    decks.sort_by_key(|a| a.title.to_lowercase());
    Ok(decks)
}

/// Save a `FlashcardDeck` to `<archive_root>/decks/<deck.id>.deck.json`.
pub fn save_deck(archive_root: &Path, deck: &FlashcardDeck) -> Result<PathBuf, String> {
    let dir = decks_dir(archive_root);
    fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {}", dir.display(), e))?;
    let slug = slugify(&deck.id);
    let path = dir.join(format!("{}.deck.json", slug));
    let json = serde_json::to_string_pretty(deck).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| format!("Could not write {}: {}", path.display(), e))?;
    Ok(path)
}

/// Append a single user-created flashcard to a named deck (creating the deck if new).
pub fn add_card_to_deck(
    archive_root: &Path,
    deck_title: &str,
    front: &str,
    back: &str,
    notes: &str,
) -> Result<FlashcardDeck, String> {
    let clean_title = if deck_title.trim().is_empty() {
        "My Custom Cards"
    } else {
        deck_title.trim()
    };
    let deck_id = slugify(clean_title);
    let path = decks_dir(archive_root).join(format!("{}.deck.json", deck_id));

    let mut deck = if path.is_file() {
        let raw = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        serde_json::from_str::<FlashcardDeck>(&raw).unwrap_or(FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: clean_title.to_string(),
            source: "custom".to_string(),
            cards: Vec::new(),
        })
    } else {
        FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: clean_title.to_string(),
            source: "custom".to_string(),
            cards: Vec::new(),
        }
    };

    let clean_front = front.trim();
    let clean_back = back.trim();
    let clean_notes = notes.trim();
    if let Some(existing) = deck
        .cards
        .iter_mut()
        .find(|c| c.front.trim() == clean_front && c.back.trim() == clean_back)
    {
        if existing.notes.is_empty() && !clean_notes.is_empty() {
            existing.notes = clean_notes.to_string();
            save_deck(archive_root, &deck)?;
        }
        return Ok(deck);
    }

    let next_num = deck.cards.len() + 1;
    deck.cards.push(DeckCard {
        id: format!("c-{:04}", next_num),
        front: clean_front.to_string(),
        back: clean_back.to_string(),
        notes: clean_notes.to_string(),
        tags: Vec::new(),
    });

    save_deck(archive_root, &deck)?;
    Ok(deck)
}

/// Import an Anki `.txt` (TSV) or `.csv` deck file directly into `<archive_root>/decks/`.
///
/// Handles:
///   - Anki 2.1.54+ metadata comments (`#separator:tab`, `#html:true`, `#tags column:3`)
///   - Quoted multiline RFC-4180 CSV cells (including Anamnesis's own Anki CSV quiz exports!)
///   - Optional header row (`Front,Back` or `Question,Answer`)
///   - Light HTML cleanup (`<br>` -> newline, stripping `<b>`/`<div>` tags)
pub fn import_anki_text_file(
    archive_root: &Path,
    source_path: &Path,
    custom_title: Option<&str>,
) -> Result<DeckImportResult, String> {
    let raw = fs::read_to_string(source_path)
        .map_err(|e| format!("Could not read {}: {}", source_path.display(), e))?;

    let derived_title = custom_title
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            source_path
                .file_stem()
                .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
                .unwrap_or_else(|| "Imported Deck".to_string())
        });

    let deck_id = slugify(&derived_title);
    let parsed_cards = parse_anki_delimited_text(&raw);
    if parsed_cards.is_empty() {
        return Err("No flashcards found in this file. Expected 2 columns (Front and Back) separated by tabs or commas.".to_string());
    }

    let path = decks_dir(archive_root).join(format!("{}.deck.json", deck_id));
    let mut deck = if path.is_file() {
        let existing_raw = fs::read_to_string(&path).unwrap_or_default();
        serde_json::from_str::<FlashcardDeck>(&existing_raw).unwrap_or(FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "anki-import".to_string(),
            cards: Vec::new(),
        })
    } else {
        FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "anki-import".to_string(),
            cards: Vec::new(),
        }
    };

    // Deduplicate against existing fronts so re-importing the same file won't double cards
    let mut seen_fronts: std::collections::HashSet<String> = deck
        .cards
        .iter()
        .map(|c| c.front.trim().to_lowercase())
        .collect();

    let mut imported_count = 0usize;
    for mut card in parsed_cards {
        let key = card.front.trim().to_lowercase();
        if key.is_empty() || card.back.trim().is_empty() || seen_fronts.contains(&key) {
            continue;
        }
        seen_fronts.insert(key);
        let idx = deck.cards.len() + 1;
        card.id = format!("imp-{:04}", idx);
        deck.cards.push(card);
        imported_count += 1;
    }

    save_deck(archive_root, &deck)?;

    Ok(DeckImportResult {
        deck_id: deck.id,
        deck_title: deck.title,
        imported_count,
        total_cards_in_deck: deck.cards.len(),
    })
}

/// Parse Anki `.txt` (tab/semicolon) or `.csv` (comma) text into `DeckCard`s.
pub fn parse_anki_delimited_text(raw: &str) -> Vec<DeckCard> {
    let mut delimiter: Option<char> = None;
    let mut body_lines: Vec<&str> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#separator:") {
            let spec = rest.trim().to_lowercase();
            delimiter = match spec.as_str() {
                "tab" | "\\t" => Some('\t'),
                "comma" | "," => Some(','),
                "semicolon" | ";" => Some(';'),
                "pipe" | "|" => Some('|'),
                _ => delimiter,
            };
            continue;
        }
        if trimmed.starts_with('#') && body_lines.is_empty() {
            // Skip Anki header directives (#html:true, #notetype:Basic, #deck:...)
            continue;
        }
        body_lines.push(line);
    }

    let body = body_lines.join("\n");
    if body.trim().is_empty() {
        return Vec::new();
    }

    // Auto-detect delimiter from first non-empty line if `#separator:` wasn't declared
    let delim = delimiter.unwrap_or_else(|| {
        let sample = body_lines
            .iter()
            .find(|l| !l.trim().is_empty())
            .copied()
            .unwrap_or("");
        if sample.contains('\t') {
            '\t'
        } else if sample.contains(';') && !sample.contains(',') {
            ';'
        } else {
            ','
        }
    });

    let rows = parse_delimited_rows(&body, delim);
    let mut cards = Vec::new();

    for (row_idx, cols) in rows.into_iter().enumerate() {
        if cols.len() < 2 {
            continue;
        }
        let front = clean_anki_html(&cols[0]);
        let back = clean_anki_html(&cols[1]);
        let notes = if cols.len() >= 3 {
            clean_anki_html(&cols[2])
        } else {
            String::new()
        };

        // Skip standard CSV header row (`Front,Back` / `Question,Answer`)
        if row_idx == 0 {
            let f_low = front.to_lowercase();
            let b_low = back.to_lowercase();
            if (f_low == "front" && b_low == "back") || (f_low == "question" && b_low == "answer") {
                continue;
            }
        }

        if !front.is_empty() && !back.is_empty() {
            cards.push(DeckCard {
                id: format!("row-{}", row_idx + 1),
                front,
                back,
                notes,
                tags: Vec::new(),
            });
        }
    }

    cards
}

/// Minimal RFC-4180 delimited parser supporting quoted multiline fields & `""` escapes.
fn parse_delimited_rows(input: &str, delim: char) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(ch);
            }
        } else if ch == '"' && field.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            row.push(std::mem::take(&mut field));
        } else if ch == '\n' {
            row.push(std::mem::take(&mut field));
            if row.iter().any(|c| !c.trim().is_empty()) {
                rows.push(std::mem::take(&mut row));
            } else {
                row.clear();
            }
        } else if ch != '\r' {
            field.push(ch);
        }
    }

    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        if row.iter().any(|c| !c.trim().is_empty()) {
            rows.push(row);
        }
    }

    rows
}

/// Strip simple Anki HTML formatting (`<br>`, `<div>`, `<b>`, `&nbsp;`) into clean text.
fn clean_anki_html(raw: &str) -> String {
    let pre = raw
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</div>", "\n")
        .replace("</p>", "\n")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"");

    let mut out = String::with_capacity(pre.len());
    let mut in_tag = false;
    for ch in pre.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.trim().to_string()
}

fn slugify(text: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in text.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "custom-deck".to_string()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_anki_tsv_and_quoted_csv_decks() {
        let anki_tsv = "#separator:tab\n#html:true\nder Hund\tthe dog<br><i>masculine</i>\tAnimals\ndie Katze\tthe cat\n";
        let cards = parse_anki_delimited_text(anki_tsv);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].front, "der Hund");
        assert_eq!(cards[0].back, "the dog\nmasculine");
        assert_eq!(cards[0].notes, "Animals");

        let anamnesis_csv = "Front,Back\n\"What is 'the' (neuter)?\",\"das\n\nNotes: e.g. das Brot\"\n";
        let csv_cards = parse_anki_delimited_text(anamnesis_csv);
        assert_eq!(csv_cards.len(), 1);
        assert_eq!(csv_cards[0].front, "What is 'the' (neuter)?");
        assert!(csv_cards[0].back.contains("das"));
    }

    #[test]
    fn add_card_to_deck_is_idempotent_for_duplicate_front_back() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_deck_dedupe_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let d1 = add_card_to_deck(&dir, "German — Review", "der Tisch", "the table", "").unwrap();
        assert_eq!(d1.cards.len(), 1);
        let d2 = add_card_to_deck(
            &dir,
            "German — Review",
            " der Tisch ",
            "the table",
            "Masculine noun",
        )
        .unwrap();
        assert_eq!(d2.cards.len(), 1);
        assert_eq!(d2.cards[0].notes, "Masculine noun");

        let _ = fs::remove_dir_all(&dir);
    }
}
