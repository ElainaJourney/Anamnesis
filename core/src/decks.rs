//! `decks.rs` — Human-readable Flashcard Decks & Anki CSV/TXT Importer.
//!
//! Stores user-created and imported flashcard decks directly on disk as readable JSON
//! under `<archive_root>/decks/<deck-slug>.deck.json` ("Filesystem-as-Database").
//!
//! Supported imports right out of the box (zero CLI):
//!   - **Native Anki `.apkg` / `.colpkg` packages** (pure-Rust ZIP + SQLite3 + media extraction)
//!   - **Anki `.txt` Exports** (tab-separated, with `#separator:`, `#html:`, `#notetype:` headers)
//!   - **Standard 2-column CSV** (including Anki CSV exports & Anamnesis Quiz Anki CSV exports)
//!   - **Direct in-app card creation** (`add_card_to_deck`)
//!
//! Because FSRS scheduling state lives exclusively in `state/events.jsonl`, these deck
//! files stay clean, portable, and safe to share or back up!

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Normalized image-occlusion rectangle (`0.0..=1.0` coordinates when provided by Anki).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OcclusionRect {
    pub id: String,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

/// A single flashcard stored inside `<archive_root>/decks/<slug>.deck.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeckCard {
    pub id: String,
    pub front: String,
    pub back: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sentence_translation: Option<String>,
    /// Relative path inside `<decks_root>/decks/<deck_id>/` (e.g. `"media/greet.mp3"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_file: Option<String>,
    /// Relative path inside `<decks_root>/decks/<deck_id>/` (e.g. `"media/diagram.png"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_file: Option<String>,
    /// Optional classic Image Occlusion Enhanced question mask SVG/PNG path (relative to deck dir).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_mask_file: Option<String>,
    /// Optional classic Image Occlusion Enhanced answer mask SVG/PNG path (relative to deck dir).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_mask_file: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub occlusion_rects: Vec<OcclusionRect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloze_text: Option<String>,
    /// Discrete bucket label (e.g. `"der"` / `"die"` / `"das"` or tool mode `"Edit Mode"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Leaf subdeck name extracted from Anki `"Parent::Child::Topic"` hierarchy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdeck: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_type: Option<String>,
}

/// A portable, human-readable flashcard deck.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlashcardDeck {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub udc_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_iso: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivery_source: Option<String>,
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
        if name.starts_with("._") || !name.ends_with(".deck.json") {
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
            ..Default::default()
        })
    } else {
        FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: clean_title.to_string(),
            source: "custom".to_string(),
            ..Default::default()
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
            enrich_deck_metadata(&mut deck);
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
        ..Default::default()
    });

    enrich_deck_metadata(&mut deck);
    save_deck(archive_root, &deck)?;
    Ok(deck)
}

/// Safely resolve a relative deck media file (`"media/foo.mp3"`) inside
/// `<decks_root>/decks/<deck_id>/`, rejecting any `..` path traversal.
pub fn resolve_deck_media_path(
    decks_root: &Path,
    deck_id: &str,
    rel_media: &str,
) -> Option<PathBuf> {
    let trimmed = rel_media.trim().trim_start_matches('/').trim_start_matches("./");
    if trimmed.is_empty() || trimmed.contains("..") || trimmed.contains('\\') {
        return None;
    }
    let deck_folder = decks_dir(decks_root).join(slugify(deck_id));
    let candidate = deck_folder.join(trimmed);
    if candidate.is_file() {
        Some(candidate)
    } else {
        None
    }
}

/// Content-aware structural profile derived from a deck's title, description, topics,
/// and (when available) actual card fronts/backs/tags/subdecks.
/// Separates **what subject the deck teaches** (`primary_udc`) from **what language it is written in**
/// (`language_iso`), so a German-language Geography deck maps to `911` (`de`) instead of `811.112.2`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeckContentProfile {
    pub primary_udc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_iso: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inferred_level: Option<String>,
    pub is_language_acquisition_deck: bool,
    #[serde(default)]
    pub content_facets: Vec<String>,
    #[serde(default)]
    pub sample_concepts: Vec<String>,
}

fn contains_any_word_or_phrase(hay: &str, patterns: &[&str]) -> bool {
    patterns.iter().any(|pat| {
        if pat.contains(' ') || pat.contains('-') {
            hay.contains(pat)
        } else {
            hay.split(|c: char| !c.is_alphanumeric())
                .any(|tok| tok == *pat)
        }
    })
}

fn detect_deck_language_iso(sample: &str, title_low: &str) -> Option<&'static str> {
    if sample.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c))
        || contains_any_word_or_phrase(title_low, &["japanese", "nihongo", "kanji", "jlpt", "kaishi"])
    {
        return Some("ja");
    }
    if sample.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c))
        || contains_any_word_or_phrase(title_low, &["korean", "hangul", "topik"])
    {
        return Some("ko");
    }
    if sample.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
        || contains_any_word_or_phrase(title_low, &["chinese", "mandarin", "hsk", "hanzi", "pinyin"])
    {
        return Some("zh");
    }
    if sample.chars().any(|c| ('\u{0400}'..='\u{04ff}').contains(&c))
        || contains_any_word_or_phrase(title_low, &["russian", "cyrillic"])
    {
        return Some("ru");
    }
    if contains_any_word_or_phrase(title_low, &["german", "deutsch", "erdkunde", "wortliste", "goethe"])
        || sample.chars().any(|c| matches!(c, 'ß' | 'ä' | 'ö' | 'ü' | 'Ä' | 'Ö' | 'Ü'))
    {
        return Some("de");
    }
    if contains_any_word_or_phrase(title_low, &["spanish", "español", "espanol", "geografía", "geografia"])
        || sample.chars().any(|c| matches!(c, 'ñ' | '¿' | '¡'))
    {
        return Some("es");
    }
    if contains_any_word_or_phrase(title_low, &["french", "français", "francais", "géographie", "universelle"])
        || sample.chars().any(|c| matches!(c, 'œ' | 'ç' | 'à' | 'è' | 'ê'))
    {
        return Some("fr");
    }
    if contains_any_word_or_phrase(title_low, &["italian", "italiano"]) {
        return Some("it");
    }
    if contains_any_word_or_phrase(title_low, &["portuguese", "português", "portugues"]) {
        return Some("pt");
    }
    if contains_any_word_or_phrase(title_low, &["dutch", "nederlands"]) {
        return Some("nl");
    }
    if contains_any_word_or_phrase(title_low, &["arabic", "العربية"])
        || sample.chars().any(|c| ('\u{0600}'..='\u{06ff}').contains(&c))
    {
        return Some("ar");
    }
    None
}

fn lang_iso_to_udc(lang: &str) -> &'static str {
    match lang {
        "de" => "811.112.2",
        "es" => "811.134.2",
        "fr" => "811.133.1",
        "it" => "811.131.1",
        "pt" => "811.134.3",
        "nl" => "811.112.5",
        "ja" => "811.521",
        "ko" => "811.531",
        "zh" => "811.581",
        "ru" => "811.161.1",
        "ar" => "811.411.21",
        "en" => "811.111",
        _ => "811",
    }
}

fn infer_deck_cefr_or_level(hay_low: &str, cards: &[DeckCard]) -> Option<String> {
    let padded = format!(
        " {} ",
        hay_low
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect::<String>()
    );
    for lvl in ["a1", "a2", "b1", "b2", "c1", "c2"] {
        if padded.contains(&format!(" {lvl} ")) {
            return Some(lvl.to_ascii_uppercase());
        }
    }
    if padded.contains(" n5 ") || padded.contains(" hsk 1 ") || padded.contains(" hsk1 ") || padded.contains(" topik 1 ") {
        return Some("A1".to_string());
    }
    if padded.contains(" n4 ") || padded.contains(" hsk 2 ") || padded.contains(" hsk2 ") {
        return Some("A2".to_string());
    }
    if padded.contains(" n3 ") || padded.contains(" hsk 3 ") {
        return Some("B1".to_string());
    }
    if padded.contains(" beginner ") || padded.contains(" starter ") || padded.contains(" foundation ") || padded.contains(" foundations ") {
        return Some("Beginner".to_string());
    }
    if padded.contains(" intermediate ") {
        return Some("Intermediate".to_string());
    }
    if padded.contains(" advanced ") {
        return Some("Advanced".to_string());
    }
    if !cards.is_empty() {
        let sample = cards.iter().take(40).collect::<Vec<_>>();
        let avg_words: f32 = sample
            .iter()
            .map(|c| c.front.split_whitespace().count() as f32)
            .sum::<f32>()
            / sample.len() as f32;
        if avg_words <= 4.5 {
            return Some("A1".to_string());
        } else if avg_words <= 8.5 {
            return Some("A2".to_string());
        }
    }
    None
}

/// Inspect title, description, topics, and actual card contents to infer a deck's true subject
/// UDC, written language, difficulty level, and content facets.
/// Always prioritizes concrete subject domains (`911` geography, `51` math, `004` CS, etc.)
/// over the deck's language so a German-language Geography deck never masquerades as `811.112.2`.
pub fn analyze_deck_content_profile(
    title: &str,
    description: &str,
    topics: &[String],
    cards: &[DeckCard],
) -> DeckContentProfile {
    let title_low = title.to_ascii_lowercase();
    let mut sample = String::new();
    sample.push_str(title);
    sample.push(' ');
    sample.push_str(description);
    for t in topics {
        sample.push(' ');
        sample.push_str(t);
    }
    let mut concepts = Vec::new();
    let mut seen_concepts = std::collections::HashSet::new();
    let mut has_articles_or_grammar = false;
    let mut has_audio = false;
    let mut has_image = false;
    let mut has_cloze = false;

    for c in cards.iter().take(60) {
        sample.push(' ');
        sample.push_str(&c.front);
        sample.push(' ');
        sample.push_str(&c.back);
        if let Some(sub) = &c.subdeck {
            sample.push(' ');
            sample.push_str(sub);
        }
        for t in &c.tags {
            sample.push(' ');
            sample.push_str(t);
        }
        if c.audio_file.is_some() {
            has_audio = true;
        }
        if c.image_file.is_some() {
            has_image = true;
        }
        if c.cloze_text.is_some() {
            has_cloze = true;
        }
        let target = c.word.as_deref().unwrap_or(&c.front).trim();
        let mut parts = target.split_whitespace();
        if let (Some(art), Some(noun)) = (parts.next(), parts.next()) {
            let art_low = art.to_ascii_lowercase();
            if matches!(art_low.as_str(), "der" | "die" | "das" | "le" | "la" | "el" | "los" | "las" | "un" | "una")
                && !noun.is_empty()
            {
                has_articles_or_grammar = true;
            }
        }
        if concepts.len() < 8 {
            let clean = target
                .trim_matches(|ch: char| !ch.is_alphanumeric() && ch != ' ')
                .trim();
            if clean.len() >= 3 && clean.len() <= 32 {
                let key = clean.to_lowercase();
                if seen_concepts.insert(key) {
                    concepts.push(clean.to_string());
                }
            }
        }
    }

    let low = sample.to_lowercase();
    let header_low = format!(
        "{} {} {}",
        title_low,
        description.to_ascii_lowercase(),
        topics
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    );

    let language_iso = detect_deck_language_iso(&sample, &header_low).map(String::from);

    // 1. Domain-first classification: check non-language subjects BEFORE falling back to `811.*`.
    const DOMAINS: &[(&str, &str, &[&str])] = &[
        (
            "911",
            "geography",
            &[
                "geography", "erdkunde", "geographie", "geografía", "geografia",
                "countries", "capitals", "capital", "flags", "hauptstadt", "länder",
                "continents", "maps", "sovereign", "atlas", "flagge", "weltkarte",
            ],
        ),
        (
            "004.92",
            "3d-design",
            &["blender", "freecad", "3d", "modeling", "viewport", "sculpt", "topology", "modifier", "bevel", "shader"],
        ),
        (
            "004.94",
            "gamedev",
            &["godot", "gdscript", "gamedev", "scenetree", "node3d"],
        ),
        (
            "004.4",
            "programming",
            &[
                "programming", "coding", "git", "version-control", "algorithms", "data-structures",
                "system-design", "databases", "distributed", "html", "css", "javascript",
                "unix", "python", "rust", "linux", "vim", "software", "computer-science", "big-o",
            ],
        ),
        (
            "611",
            "anatomy",
            &["anatomy", "z-anatomy", "bones", "muscles", "musculoskeletal", "medical", "organ"],
        ),
        (
            "621.3",
            "electronics",
            &["electronics", "circuits", "kicad", "pcb", "schematic", "op-amp", "resistor"],
        ),
        (
            "512",
            "linear-algebra",
            &["linear-algebra", "matrices", "matrix", "eigenvalues", "determinants", "vector space"],
        ),
        (
            "51",
            "mathematics",
            &["math", "mathematics", "discrete", "logic", "proofs", "combinatorics", "algebra", "calculus", "geometry", "mathematik"],
        ),
        (
            "52",
            "astronomy",
            &["astronomy", "constellations", "planets", "messier", "spectral", "solar system", "night-sky"],
        ),
        (
            "54",
            "chemistry",
            &["chemistry", "periodic-table", "periodic table", "elements", "atoms", "molecules", "chemie"],
        ),
        (
            "781",
            "music-theory",
            &["music theory", "chords", "intervals", "key signatures", "circle of fifths", "piano", "guitar", "musik"],
        ),
        (
            "791",
            "filmmaking",
            &["film", "cinema", "cinematography", "filmmaking", "shot sizes", "lenses", "3-point lighting"],
        ),
        (
            "93",
            "history",
            &["history", "civilizations", "treaties", "timeline", "geschichte"],
        ),
        (
            "33",
            "economics",
            &["economics", "personal finance", "inflation", "compound interest", "supply", "demand", "investing"],
        ),
        (
            "159.95",
            "memory",
            &["memory pegs", "mnemonics", "major system", "spaced repetition"],
        ),
        (
            "159.9",
            "psychology",
            &["psychology", "cognition", "cognitive science", "perception", "biases"],
        ),
    ];

    let mut matched_domain: Option<(&'static str, &'static str, i32)> = None;
    for &(udc, facet, keywords) in DOMAINS {
        let mut score = 0i32;
        for kw in keywords {
            if contains_any_word_or_phrase(&header_low, &[kw]) {
                score += 4;
            } else if contains_any_word_or_phrase(&low, &[kw]) {
                score += 1;
            }
        }
        if score >= 3
            && matched_domain
                .as_ref()
                .map(|(_, _, best)| score > *best)
                .unwrap_or(true)
        {
            matched_domain = Some((udc, facet, score));
        }
    }

    let lang_acq_markers = [
        "vocabulary", "vocab", "wortliste", "wortschatz", "frequency", "core", "phrases",
        "grammar", "grammatik", "conjugation", "goethe", "jlpt", "hsk", "topik", "hangul",
        "kanji", "pinyin", "artikel", "articles", "gender", "genders", "sentences",
    ];
    let has_lang_acq_header = contains_any_word_or_phrase(&header_low, &lang_acq_markers);

    let mut content_facets: Vec<String> = Vec::new();
    if has_audio {
        content_facets.push("audio".to_string());
    }
    if has_image {
        content_facets.push("visual".to_string());
    }
    if has_cloze {
        content_facets.push("cloze".to_string());
    }
    if has_articles_or_grammar {
        content_facets.push("grammar-articles".to_string());
    }
    for t in topics {
        let tl = t.trim().to_ascii_lowercase();
        if !tl.is_empty()
            && !matches!(tl.as_str(), "a1" | "a2" | "b1" | "b2" | "c1" | "c2" | "n5" | "n4")
            && !content_facets.iter().any(|x| x == &tl)
        {
            content_facets.push(tl);
        }
    }

    let (primary_udc, is_language_acquisition_deck) = if let Some((dom_udc, facet, _)) = matched_domain {
        if !content_facets.iter().any(|x| x == facet) {
            content_facets.insert(0, facet.to_string());
        }
        (dom_udc.to_string(), false)
    } else if let Some(ref lang) = language_iso {
        if has_lang_acq_header || has_articles_or_grammar || !cards.is_empty() {
            if !content_facets.iter().any(|x| x == "vocabulary") {
                content_facets.insert(0, "vocabulary".to_string());
            }
            (lang_iso_to_udc(lang).to_string(), true)
        } else {
            (lang_iso_to_udc(lang).to_string(), true)
        }
    } else if let Some(hit) = crate::classification::search_udc_catalog(title)
        .into_iter()
        .next()
    {
        let is_lang = hit.code.starts_with("81");
        (hit.code, is_lang)
    } else {
        ("001".to_string(), false)
    };

    let inferred_level = infer_deck_cefr_or_level(&header_low, cards);

    DeckContentProfile {
        primary_udc,
        language_iso,
        inferred_level,
        is_language_acquisition_deck,
        content_facets,
        sample_concepts: concepts,
    }
}

/// Fast non-destructive peek at a local deck file in `~/Downloads` (`.deck.json`, `.csv`, `.txt`,
/// or CrowdAnki `.json`) to infer its true subject, language, and level before importing.
/// For large binary `.apkg`/`.colpkg` archives, falls back safely to filename metadata.
pub fn peek_deck_file_profile(path: &Path) -> Option<DeckContentProfile> {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().replace(['_', '-'], " ").trim().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let sample_cards: Vec<DeckCard> = if ext == "csv" || ext == "txt" {
        fs::read_to_string(path)
            .ok()
            .map(|raw| parse_anki_delimited_text(&raw).into_iter().take(40).collect())
            .unwrap_or_default()
    } else if ext == "json" {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<FlashcardDeck>(&raw).ok())
            .map(|d| d.cards.into_iter().take(40).collect())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Some(analyze_deck_content_profile(&stem, "", &[], &sample_cards))
}

/// Infer missing `udc_code`, `language_iso`, CEFR `level`, and per-card `category` buckets
/// (e.g. German `der`/`die`/`das` or Blender modes) deterministically with zero LLM.
/// Always classifies subject domain first so non-language decks written in German (e.g. Geography
/// or Math) receive their true subject UDC instead of `811.112.2`.
pub fn enrich_deck_metadata(deck: &mut FlashcardDeck) {
    let title_low = deck.title.to_ascii_lowercase();
    let profile = analyze_deck_content_profile(&deck.title, "", &[], &deck.cards);

    if deck.language_iso.as_deref().is_none_or(|s| s.trim().is_empty()) {
        if let Some(code) = profile.language_iso {
            deck.language_iso = Some(code);
        }
    }

    if deck.level.as_deref().is_none_or(|s| s.trim().is_empty()) {
        if let Some(lvl) = profile.inferred_level {
            deck.level = Some(lvl);
        }
    }

    if deck.udc_code.as_deref().is_none_or(|s| s.trim().is_empty()) {
        set_udc_and_enrich_cards(deck, &profile.primary_udc, &title_low);
    } else {
        let udc = deck.udc_code.clone().unwrap_or_default();
        set_udc_and_enrich_cards(deck, &udc, &title_low);
    }
}

fn set_udc_and_enrich_cards(deck: &mut FlashcardDeck, udc: &str, title_low: &str) {
    if deck.udc_code.as_deref().is_none_or(|s| s.trim().is_empty()) {
        deck.udc_code = Some(udc.to_string());
    }
    if deck.level.as_deref().is_none_or(|s| s.trim().is_empty()) {
        for lvl in ["a1", "a2", "b1", "b2", "c1", "c2"] {
            let padded = format!(" {lvl} ");
            let hay = format!(
                " {} ",
                title_low
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { ' ' })
                    .collect::<String>()
            );
            if hay.contains(&padded) {
                deck.level = Some(lvl.to_ascii_uppercase());
                break;
            }
        }
    }

    let is_german = deck.language_iso.as_deref() == Some("de") || udc.starts_with("811.112.2");
    for card in &mut deck.cards {
        if card.category.is_some() {
            continue;
        }
        if is_german {
            let target = card.word.as_deref().unwrap_or(&card.front).trim();
            let mut parts = target.split_whitespace();
            if let (Some(art), Some(noun), None) = (parts.next(), parts.next(), parts.next()) {
                let art_low = art.to_ascii_lowercase();
                if matches!(art_low.as_str(), "der" | "die" | "das")
                    && noun.chars().next().is_some_and(|c| c.is_uppercase())
                {
                    card.category = Some(art_low);
                    continue;
                }
            }
        }
        let ctx_low = format!(
            "{} {} {}",
            card.subdeck.as_deref().unwrap_or(""),
            card.tags.join(" "),
            card.notes
        )
        .to_ascii_lowercase();
        for mode in ["object mode", "edit mode", "sculpt mode", "pose mode"] {
            if ctx_low.contains(mode) {
                let label = match mode {
                    "object mode" => "Object Mode",
                    "edit mode" => "Edit Mode",
                    "sculpt mode" => "Sculpt Mode",
                    _ => "Pose Mode",
                };
                card.category = Some(label.to_string());
                break;
            }
        }
    }
}

/// Unified deck importer: automatically dispatches `.apkg` / `.colpkg` / `.zip` (or PKZIP magic)
/// to the pure-Rust Anki/CrowdAnki archive importer, CrowdAnki `deck.json` to the JSON importer,
/// and `.txt` / `.csv` / `.tsv` to the delimited importer.
pub fn import_deck_any_file(
    archive_root: &Path,
    source_path: &Path,
    custom_title: Option<&str>,
) -> Result<DeckImportResult, String> {
    let ext = source_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_zip_magic = {
        use std::io::Read;
        fs::File::open(source_path)
            .ok()
            .and_then(|mut f| {
                let mut magic = [0u8; 4];
                f.read_exact(&mut magic)
                    .ok()
                    .map(|_| magic == [0x50, 0x4B, 0x03, 0x04])
            })
            .unwrap_or(false)
    };
    if matches!(ext.as_str(), "apkg" | "colpkg" | "zip") || is_zip_magic {
        crate::anki_apkg::import_apkg_file(archive_root, source_path, custom_title)
    } else if ext == "json" {
        crate::anki_apkg::import_crowdanki_json_file(archive_root, source_path, custom_title)
    } else {
        if let Ok(raw) = crate::text_hygiene::read_text_smart(source_path) {
            if raw.trim_start().starts_with('{') && crate::anki_apkg::is_crowdanki_json_str(&raw) {
                return crate::anki_apkg::import_crowdanki_json_file(
                    archive_root,
                    source_path,
                    custom_title,
                );
            }
        }
        import_anki_text_file(archive_root, source_path, custom_title)
    }
}

/// Stamp an optional UDC code and SPDX license onto an imported deck on disk.
pub fn stamp_deck_udc_and_license(
    archive_root: &Path,
    deck_id: &str,
    udc_override: Option<&str>,
    license_override: Option<&str>,
) {
    let has_udc = udc_override.map(str::trim).is_some_and(|s| !s.is_empty());
    let has_lic = license_override.map(str::trim).is_some_and(|s| !s.is_empty());
    if !has_udc && !has_lic {
        return;
    }
    let path = decks_dir(archive_root).join(format!("{}.deck.json", slugify(deck_id)));
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(mut deck) = serde_json::from_str::<FlashcardDeck>(&raw) {
            if let Some(raw_udc) = udc_override.map(str::trim).filter(|s| !s.is_empty()) {
                if let Ok(valid_udc) = crate::classification::normalize_udc_code(raw_udc) {
                    deck.udc_code = Some(valid_udc);
                }
            }
            if let Some(lic) = license_override.map(str::trim).filter(|s| !s.is_empty()) {
                deck.license = Some(lic.to_string());
            }
            enrich_deck_metadata(&mut deck);
            let _ = save_deck(archive_root, &deck);
        }
    }
}

/// Same as `import_deck_any_file`, optionally stamping a user-chosen UDC branch code onto the
/// imported deck (used when importing directly from the UDC Subject Explorer).
pub fn import_deck_any_file_with_udc(
    archive_root: &Path,
    source_path: &Path,
    custom_title: Option<&str>,
    udc_override: Option<&str>,
) -> Result<DeckImportResult, String> {
    let res = import_deck_any_file(archive_root, source_path, custom_title)?;
    stamp_deck_udc_and_license(archive_root, &res.deck_id, udc_override, None);
    Ok(res)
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
    let raw = crate::text_hygiene::read_text_smart(source_path)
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
            ..Default::default()
        })
    } else {
        FlashcardDeck {
            schema_version: 1,
            id: deck_id.clone(),
            title: derived_title.clone(),
            source: "anki-import".to_string(),
            ..Default::default()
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

    enrich_deck_metadata(&mut deck);
    save_deck(archive_root, &deck)?;

    Ok(DeckImportResult {
        deck_id: deck.id,
        deck_title: deck.title,
        imported_count,
        total_cards_in_deck: deck.cards.len(),
        delivery_source: None,
    })
}

/// Parse Anki `.txt` (tab/pipe/semicolon) or `.csv` (comma) text into `DeckCard`s.
pub fn parse_anki_delimited_text(raw: &str) -> Vec<DeckCard> {
    let mut delimiter: Option<char> = None;
    let mut guid_col: Option<usize> = None;
    let mut notetype_col: Option<usize> = None;
    let mut deck_col: Option<usize> = None;
    let mut tags_col: Option<usize> = None;
    let mut body_lines: Vec<&str> = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        let low = trimmed.to_ascii_lowercase();
        if let Some(rest) = low.strip_prefix("#separator:") {
            let spec = rest.trim();
            delimiter = match spec {
                "tab" | "\\t" => Some('\t'),
                "comma" | "," => Some(','),
                "semicolon" | ";" => Some(';'),
                "pipe" | "|" => Some('|'),
                _ => delimiter,
            };
            continue;
        }
        if body_lines.is_empty() && trimmed.starts_with('#') {
            if let Some(n) = low
                .strip_prefix("#guid column:")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|&n| n >= 1)
            {
                guid_col = Some(n - 1);
            } else if let Some(n) = low
                .strip_prefix("#notetype column:")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|&n| n >= 1)
            {
                notetype_col = Some(n - 1);
            } else if let Some(n) = low
                .strip_prefix("#deck column:")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|&n| n >= 1)
            {
                deck_col = Some(n - 1);
            } else if let Some(n) = low
                .strip_prefix("#tags column:")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .filter(|&n| n >= 1)
            {
                tags_col = Some(n - 1);
            }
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
        } else if sample.contains('|') {
            '|'
        } else if sample.contains(';') && !sample.contains(',') {
            ';'
        } else {
            ','
        }
    });

    let rows = parse_delimited_rows(&body, delim);
    if rows.is_empty() {
        return Vec::new();
    }

    let is_meta_col = |i: usize| -> bool {
        guid_col == Some(i) || notetype_col == Some(i) || deck_col == Some(i) || tags_col == Some(i)
    };

    // Detect explicit header row names (e.g. `ID, Word, Example, Translation, Notes`).
    let mut header_front: Option<usize> = None;
    let mut header_back: Option<usize> = None;
    let mut header_example: Option<usize> = None;
    let mut header_notes: Option<usize> = None;
    let mut header_tags: Option<usize> = None;
    let mut skip_first_row = false;

    let first_low: Vec<String> = rows[0]
        .iter()
        .map(|c| clean_anki_html(c).to_ascii_lowercase())
        .collect();
    for (i, col) in first_low.iter().enumerate() {
        if is_meta_col(i) {
            continue;
        }
        match col.as_str() {
            "front" | "question" | "word" | "german" | "deutsch" | "spanish" | "french"
            | "term"
                if header_front.is_none() =>
            {
                header_front = Some(i);
            }
            "back" | "answer" | "english" | "translation" | "meaning"
                if header_back.is_none() =>
            {
                header_back = Some(i);
            }
            "example" | "sentence" if header_example.is_none() => {
                header_example = Some(i);
            }
            "notes" | "note" if header_notes.is_none() => {
                header_notes = Some(i);
            }
            "tags" | "tag" if header_tags.is_none() => {
                header_tags = Some(i);
            }
            _ => {}
        }
    }
    if header_front.is_some() && header_back.is_some() {
        skip_first_row = true;
    }

    // Heuristic for headerless multi-column TSVs (such as Goethe `wordlist.tsv`: `[ID, Word, Example, Translation, Notes?]`).
    let sample_rows: Vec<Vec<String>> = rows
        .iter()
        .skip(usize::from(skip_first_row))
        .take(10)
        .map(|r| {
            r.iter()
                .enumerate()
                .filter(|(i, _)| !is_meta_col(*i))
                .map(|(_, v)| clean_anki_html(v))
                .collect::<Vec<_>>()
        })
        .collect();
    let drop_leading_id = !skip_first_row
        && !sample_rows.is_empty()
        && sample_rows.iter().all(|c| c.len() >= 3)
        && sample_rows
            .iter()
            .filter(|c| !c[0].is_empty() && c[0].chars().all(|ch| ch.is_ascii_digit()))
            .count()
            * 5
            >= sample_rows.len() * 4;
    let is_word_example_translation = !skip_first_row
        && !sample_rows.is_empty()
        && {
            let mut matched = 0usize;
            let mut checked = 0usize;
            for cols in &sample_rows {
                let start = usize::from(drop_leading_id);
                if cols.len() >= start + 3 {
                    checked += 1;
                    let w_len = cols[start].chars().count();
                    let ex = &cols[start + 1];
                    let ex_len = ex.chars().count();
                    let tr_len = cols[start + 2].chars().count();
                    let looks_like_sentence = !ex.contains('\n')
                        && ex.split_whitespace().count() >= 4
                        && (ex.ends_with('.') || ex.ends_with('!') || ex.ends_with('?'));
                    if w_len > 0 && w_len <= 42 && tr_len > 0 && ex_len > w_len + 8 && looks_like_sentence {
                        matched += 1;
                    }
                }
            }
            checked > 0 && matched * 5 >= checked * 3
        };

    let mut cards = Vec::new();

    for (row_idx, cols) in rows.into_iter().enumerate() {
        if skip_first_row && row_idx == 0 {
            continue;
        }
        if cols.len() < 2 {
            continue;
        }

        let subdeck = deck_col
            .and_then(|i| cols.get(i))
            .map(|s| clean_anki_html(s))
            .filter(|s| !s.is_empty());
        let mut tags: Vec<String> = tags_col
            .or(header_tags)
            .and_then(|i| cols.get(i))
            .map(|s| {
                clean_anki_html(s)
                    .split_whitespace()
                    .filter(|t| !t.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();

        let (front, back, notes) = if let (Some(fi), Some(bi)) = (header_front, header_back) {
            let f = cols.get(fi).map(|s| clean_anki_html(s)).unwrap_or_default();
            let b = cols.get(bi).map(|s| clean_anki_html(s)).unwrap_or_default();
            let mut note_parts = Vec::new();
            if let Some(ei) = header_example {
                let ex = cols.get(ei).map(|s| clean_anki_html(s)).unwrap_or_default();
                if !ex.is_empty() {
                    note_parts.push(ex);
                }
            }
            if let Some(ni) = header_notes {
                let nt = cols.get(ni).map(|s| clean_anki_html(s)).unwrap_or_default();
                if !nt.is_empty() {
                    note_parts.push(nt);
                }
            }
            (f, b, note_parts.join(" · "))
        } else {
            let content_cols: Vec<String> = cols
                .iter()
                .enumerate()
                .filter(|(i, _)| !is_meta_col(*i))
                .map(|(_, v)| clean_anki_html(v))
                .collect();
            let start = usize::from(drop_leading_id && content_cols.len() >= 3);
            let slice = &content_cols[start..];
            if slice.len() < 2 {
                continue;
            }
            if is_word_example_translation && slice.len() >= 3 {
                let mut note_parts = Vec::new();
                if !slice[1].is_empty() {
                    note_parts.push(slice[1].clone());
                }
                for extra in &slice[3..] {
                    if !extra.is_empty() {
                        note_parts.push(extra.clone());
                    }
                }
                (slice[0].clone(), slice[2].clone(), note_parts.join(" · "))
            } else {
                let nt = slice.get(2).cloned().unwrap_or_default();
                (slice[0].clone(), slice[1].clone(), nt)
            }
        };

        if !front.is_empty() && !back.is_empty() {
            tags.dedup();
            cards.push(DeckCard {
                id: format!("row-{}", row_idx + 1),
                front,
                back,
                notes,
                subdeck,
                tags,
                ..Default::default()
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

/// Strip Anki HTML formatting (`<style>`, `<script>`, `<br>`, `<div>`, `<b>`, entities) into clean text.
pub(crate) fn clean_anki_html(raw: &str) -> String {
    // Strip `<style>...</style>` and `<script>...</script>` blocks cleanly first.
    let mut without_blocks = raw.to_string();
    for tag in ["style", "script"] {
        loop {
            let low = without_blocks.to_ascii_lowercase();
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            let Some(start) = low.find(&open) else {
                break;
            };
            if let Some(end_rel) = low[start..].find(&close) {
                without_blocks.replace_range(start..start + end_rel + close.len(), "");
            } else {
                without_blocks.truncate(start);
                break;
            }
        }
    }

    let pre = without_blocks
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<BR>", "\n")
        .replace("<BR/>", "\n")
        .replace("<BR />", "\n")
        .replace("<hr>", "\n")
        .replace("<hr/>", "\n")
        .replace("<hr />", "\n")
        .replace("</div>", "\n")
        .replace("</DIV>", "\n")
        .replace("</p>", "\n")
        .replace("</P>", "\n")
        .replace("</tr>", "\n")
        .replace("</TR>", "\n")
        .replace("</li>", "\n")
        .replace("</LI>", "\n")
        .replace("</table>", "\n")
        .replace("</TABLE>", "\n")
        .replace("</td>", " ")
        .replace("</TD>", " ")
        .replace("</th>", " ")
        .replace("</TH>", " ")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&auml;", "ä")
        .replace("&ouml;", "ö")
        .replace("&uuml;", "ü")
        .replace("&Auml;", "Ä")
        .replace("&Ouml;", "Ö")
        .replace("&Uuml;", "Ü")
        .replace("&szlig;", "ß");

    let mut stripped = String::with_capacity(pre.len());
    let mut in_tag = false;
    for ch in pre.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    decode_numeric_html_entities(&stripped)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn decode_numeric_html_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if ch == '&' {
            if let Some(rest) = s[i + 1..].strip_prefix('#') {
                if let Some(semi) = rest.find(';') {
                    if semi > 0 && semi <= 8 {
                        let code_str = &rest[..semi];
                        let parsed = if let Some(hex) = code_str
                            .strip_prefix('x')
                            .or_else(|| code_str.strip_prefix('X'))
                        {
                            u32::from_str_radix(hex, 16).ok()
                        } else {
                            code_str.parse::<u32>().ok()
                        };
                        if let Some(cp) = parsed.and_then(char::from_u32) {
                            out.push(cp);
                            for _ in 0..=semi + 1 {
                                let _ = chars.next();
                            }
                            continue;
                        }
                    }
                }
            }
        }
        out.push(ch);
    }
    out
}

pub(crate) fn slugify(text: &str) -> String {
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

    #[test]
    fn enriches_german_geography_and_math_decks_by_subject_not_language() {
        let mut geo = FlashcardDeck {
            id: "erdkunde".to_string(),
            title: "Erdkunde auf Deutsch — Länder & Hauptstädte".to_string(),
            cards: vec![DeckCard {
                id: "1".to_string(),
                front: "Hauptstadt von Deutschland".to_string(),
                back: "Berlin".to_string(),
                tags: vec!["geography".to_string(), "capitals".to_string()],
                ..DeckCard::default()
            }],
            ..FlashcardDeck::default()
        };
        enrich_deck_metadata(&mut geo);
        assert_eq!(geo.udc_code.as_deref(), Some("911"));
        assert_eq!(geo.language_iso.as_deref(), Some("de"));

        let mut math = FlashcardDeck {
            id: "mathe".to_string(),
            title: "Mathematik Grundlagen — Algebra".to_string(),
            cards: vec![DeckCard {
                id: "1".to_string(),
                front: "Löse nach x auf: 2x + 4 = 10".to_string(),
                back: "x = 3".to_string(),
                tags: vec!["algebra".to_string(), "math".to_string()],
                ..DeckCard::default()
            }],
            ..FlashcardDeck::default()
        };
        enrich_deck_metadata(&mut math);
        assert_eq!(math.udc_code.as_deref(), Some("51"));
        assert_eq!(math.language_iso.as_deref(), Some("de"));
    }

    #[test]
    fn parses_goethe_style_id_word_example_translation_tsv_and_pipe_files() {
        let tsv = "\
101\tder Bahnhof\tDer Zug fährt in den Bahnhof ein.\ttrain station\tplural: die Bahnhöfe
102\tdas Brot\tIch kaufe frisches Brot beim Bäcker.\tbread\tneuter noun
103\tdie Arbeit\tDie Arbeit beginnt um acht Uhr.\twork\tfeminine noun
";
        let cards = parse_anki_delimited_text(tsv);
        assert_eq!(cards.len(), 3);
        assert_eq!(cards[0].front, "der Bahnhof");
        assert_eq!(cards[0].back, "train station");
        assert!(cards[0].notes.contains("Der Zug fährt in den Bahnhof ein."));
        assert!(cards[0].notes.contains("plural: die Bahnhöfe"));

        let pipe = "\
#deck column:1
#tags column:4
Français::Ch1|bonjour|hello|greeting basic
Français::Ch1|merci|thank you|polite basic
";
        let pipe_cards = parse_anki_delimited_text(pipe);
        assert_eq!(pipe_cards.len(), 2);
        assert_eq!(pipe_cards[0].front, "bonjour");
        assert_eq!(pipe_cards[0].back, "hello");
        assert_eq!(pipe_cards[0].subdeck.as_deref(), Some("Français::Ch1"));
        assert_eq!(pipe_cards[0].tags, vec!["greeting", "basic"]);
    }
}
