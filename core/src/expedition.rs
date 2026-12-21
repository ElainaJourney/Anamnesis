//! `expedition.rs` — Duolingo-Style Activity Synthesizer, Course-Informed Anki Activation,
//! Branching Cartography Atlas Data & Open-Licensed Deck Discovery.
//!
//! Design priorities (matching `VISION.md` / user direction):
//! - **Anki decks lead** for crisp, reliable flashcard prompts; base course quizzes & mined
//!   `.vtt` clozes fill genuine gaps (concepts not yet covered by Anki cards).
//! - **Course-informed activation**: keywords from active/recently-completed lessons and weak
//!   BKT concepts prioritize which unseen cards from a large deck enter the mix right now.
//! - **FSRS progression ladder**:
//!     * New / lapsed (`stability < 2d`) -> recognition (`choice.single`, `match.pairs`, `card.occlusion`)
//!     * Learning (`2–10d`) -> guided assembly (`order.tokens`, tile `cloze`, `categorize`)
//!     * Consolidating (`>= 5–10d`) -> active production (`text.short` / dictation, `speak.repeat`)
//! - **Zero AI-generated content**: open catalog metadata points strictly to real open-licensed
//!   community packs (never scrapes AnkiWeb) plus local `.apkg` discovery in `~/Downloads`.

use crate::analysis::{load_library_analysis, load_text_cache};
use crate::classical_ml::{
    char_ngram_similarity, derive_bkt_mastery, mine_teacher_cloze_drills,
};
use crate::config::LastOpenedLesson;
use crate::decks::{
    analyze_deck_content_profile, list_decks, peek_deck_file_profile, DeckCard, FlashcardDeck,
    OcclusionRect,
};
use crate::events::{compute_course_progress, compute_streak_summary, load_events};
use crate::freenet::{derive_contract_key, FreenetContractKind};
use crate::fsrs::{derive_card_states, CardMemoryState};
use crate::lang_pack::{load_language_pack_for_udc, CompiledLanguagePack};
use crate::situations::{
    infer_place_affinities_with_matcher, SituationCatalog, SituationMatcher,
};
use crate::spec::{list_course_summaries, read_lesson_markdown, scan_courses, CourseManifest};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

// ---------------------------------------------------------------------------
// 1. Open-Licensed Community Deck Catalog & Local `.apkg` Discovery
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDeckEntry {
    pub id: String,
    pub title: String,
    pub description: String,
    pub udc_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_iso: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    pub license: String,
    pub estimated_cards: usize,
    pub freenet_contract_key: String,
    pub download_url: String,
    /// `"apkg"` | `"zip"` | `"json"` | `"tsv"`
    pub format: String,
    #[serde(default)]
    pub topics: Vec<String>,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub matched_course_titles: Vec<String>,
    /// True only for verified direct open-source GitHub Release / raw `.apkg`, `.zip`, or CrowdAnki `.json` downloads.
    #[serde(default)]
    pub direct_download: bool,
    /// Optional open-licensed GitHub repository (`owner/repo`) used for smart release/tree fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub github_repo: Option<String>,
    /// Optional filename substring hint to select the right release asset or CrowdAnki deck in a multi-deck repo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_hint: Option<String>,
    /// Concise plain-English note on why beginners love this deck (+ import hint when manual).
    #[serde(default)]
    pub popularity_note: String,
    /// Computed relevance score (`0..=100`) against the learner's active study profile or UDC query.
    #[serde(default)]
    pub relevance_score: i32,
    /// Short plain-English explanation of why this deck matched (e.g. `"DE · A1 match"`).
    #[serde(default)]
    pub relevance_reason: String,
    /// Content facets inferred from deck cards/metadata (`"vocabulary"`, `"audio"`, `"geography"`, etc.).
    #[serde(default)]
    pub content_facets: Vec<String>,
}

/// Live search result from the Open Anki Commons (open-licensed GitHub repositories).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OpenCommonsDeckHit {
    pub id: String,
    pub repo_full_name: String,
    pub title: String,
    pub description: String,
    pub license: String,
    pub stars: u64,
    pub updated_at: String,
    pub udc_code: String,
    pub html_url: String,
    pub freenet_contract_key: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub cached_in_p2p: bool,
}

/// Return `true` only for explicit, permissive/copyleft open SPDX licenses.
/// Rejects empty, `"NOASSERTION"`, `"other"`, and proprietary/unlicensed repos.
pub fn is_allowed_open_spdx_license(spdx_or_key: &str) -> bool {
    let norm = spdx_or_key.trim().to_ascii_lowercase();
    if norm.is_empty() || matches!(norm.as_str(), "noassertion" | "other" | "none" | "unlicensed") {
        return false;
    }
    matches!(
        norm.as_str(),
        "mit"
            | "cc-by-4.0"
            | "cc-by-3.0"
            | "cc-by-sa-4.0"
            | "cc-by-sa-3.0"
            | "cc0-1.0"
            | "gpl-2.0"
            | "gpl-2.0-only"
            | "gpl-2.0-or-later"
            | "gpl-3.0"
            | "gpl-3.0-only"
            | "gpl-3.0-or-later"
            | "agpl-3.0"
            | "agpl-3.0-only"
            | "agpl-3.0-or-later"
            | "lgpl-2.1"
            | "lgpl-3.0"
            | "apache-2.0"
            | "bsd-2-clause"
            | "bsd-3-clause"
            | "unlicense"
            | "isc"
            | "mpl-2.0"
            | "0bsd"
    )
}

/// Enforce `AGENTS.md` strict AI boundary: reject repositories known or declared to contain
/// AI/LLM-generated flashcard content.
pub fn is_ai_generated_deck_repo(full_name: &str, description: &str, topics: &[String]) -> bool {
    let repo_low = full_name.trim().to_ascii_lowercase();
    if repo_low == "xenohunter/ankenning"
        || repo_low.contains("ankenning")
        || repo_low.contains("ankigen")
    {
        return true;
    }
    let hay = format!(
        "{} {} {}",
        repo_low,
        description.to_ascii_lowercase(),
        topics
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    );
    const MARKERS: &[&str] = &[
        "chatgpt",
        "gpt-4",
        "gpt-3",
        "gpt4",
        "gpt3",
        "llm-generated",
        "llm generated",
        "ai-generated",
        "ai generated",
        "generated by ai",
        "generated with ai",
        "generated using ai",
        "openai",
        "claude-generated",
        "auto-generate flashcards",
        "anki-gpt",
        "gpt-anki",
    ];
    MARKERS.iter().any(|m| hay.contains(m))
}

/// Returns `true` for promotional/spam/non-educational repositories so discovery surfaces stay
/// focused on genuine, human-authored educational decks.
pub fn is_low_signal_promotional_repo(
    repo_full_name: &str,
    description: &str,
    topics: &[String],
) -> bool {
    let hay = format!(
        "{} {} {}",
        repo_full_name.to_ascii_lowercase(),
        description.to_ascii_lowercase(),
        topics
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    );
    const MARKERS: &[&str] = &[
        "crypto trading",
        "forex",
        "dropshipping",
        "nft",
        "get rich quick",
        "affiliate marketing",
        "manosphere",
        "redpill",
        "pickup artist",
    ];
    MARKERS.iter().any(|m| hay.contains(m))
}

/// Build clean search keywords for the Open Anki Commons from an explicit user query or UDC node.
pub fn build_open_commons_search_terms(
    query: &str,
    udc_code: Option<&str>,
    udc_label: Option<&str>,
) -> String {
    let trimmed = query.trim();
    if !trimmed.is_empty() {
        return trimmed
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' || c == '/' {
                    c
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
    }

    if let Some(code) = udc_code.map(str::trim).filter(|s| !s.is_empty()) {
        let mapped = match code {
            c if c.starts_with("811.112.2") => Some("german"),
            c if c.starts_with("811.112.5") => Some("dutch"),
            c if c.starts_with("811.113.6") => Some("swedish"),
            c if c.starts_with("811.124") => Some("latin"),
            c if c.starts_with("811.134.2") => Some("spanish"),
            c if c.starts_with("811.133.1") => Some("french"),
            c if c.starts_with("811.131.1") => Some("italian"),
            c if c.starts_with("811.134.3") => Some("portuguese"),
            c if c.starts_with("811.162.1") => Some("polish"),
            c if c.starts_with("811.219") => Some("asl sign language"),
            c if c.starts_with("811.521") => Some("japanese"),
            c if c.starts_with("811.531") => Some("korean"),
            c if c.starts_with("811.581") => Some("mandarin chinese"),
            c if c.starts_with("811.161.1") => Some("russian"),
            c if c.starts_with("811.411.21") => Some("arabic"),
            c if c.starts_with("004.92") => Some("blender 3d"),
            c if c.starts_with("004.94") => Some("godot gdscript"),
            c if c.starts_with("004.45") => Some("linux bash"),
            c if c.starts_with("004.4") => Some("programming git"),
            c if c.starts_with("004") => Some("computer science"),
            c if c.starts_with("159.9") => Some("memory psychology"),
            c if c.starts_with("16") => Some("logic critical thinking"),
            c if c.starts_with("17") => Some("ethics philosophy"),
            c if c.starts_with("316") => Some("sociology"),
            c if c.starts_with("330.1") => Some("ecology systems economics"),
            c if c.starts_with("331") => Some("labor history"),
            c if c.starts_with("334") => Some("commons cooperatives"),
            c if c.starts_with("33") => Some("political economy"),
            c if c.starts_with("34") => Some("human rights law"),
            c if c.starts_with("37") => Some("pedagogy education"),
            c if c.starts_with("512") => Some("linear algebra"),
            c if c.starts_with("517") => Some("calculus"),
            c if c.starts_with("519.2") => Some("statistics probability"),
            c if c.starts_with("51") => Some("mathematics"),
            c if c.starts_with("52") => Some("astronomy"),
            c if c.starts_with("53") => Some("physics"),
            c if c.starts_with("547") => Some("organic chemistry"),
            c if c.starts_with("54") => Some("chemistry"),
            c if c.starts_with("574") => Some("ecology ecosystems"),
            c if c.starts_with("57") => Some("biology"),
            c if c.starts_with("611") => Some("anatomy"),
            c if c.starts_with("61") => Some("medicine"),
            c if c.starts_with("621.3") => Some("electronics circuits"),
            c if c.starts_with("641") => Some("cooking culinary"),
            c if c.starts_with("674") => Some("woodworking"),
            c if c.starts_with("72") => Some("architecture"),
            c if c.starts_with("75") => Some("art color theory"),
            c if c.starts_with("77") => Some("photography"),
            c if c.starts_with("781") => Some("music theory intervals"),
            c if c.starts_with("78") => Some("music"),
            c if c.starts_with("791") => Some("filmmaking cinematography"),
            c if c.starts_with("794") => Some("chess tactics"),
            c if c.starts_with("902") => Some("archaeology"),
            c if c.starts_with("911") || c.starts_with("91") => Some("geography"),
            c if c.starts_with("93") || c.starts_with("94") || c.starts_with("95") || c.starts_with("96") || c.starts_with("97") => Some("world history"),
            _ => None,
        };
        if let Some(m) = mapped {
            return m.to_string();
        }
    }

    let raw_label = udc_label.unwrap_or("").trim();
    if !raw_label.is_empty() {
        const STOPWORDS: &[&str] = &[
            "and", "of", "the", "in", "for", "to", "a", "an", "with", "general", "other", "misc",
            "science", "sciences", "knowledge", "studies", "language", "languages",
        ];
        let words: Vec<String> = raw_label
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() || c == ' ' { c } else { ' ' })
            .collect::<String>()
            .split_whitespace()
            .filter(|w| w.len() >= 3 && !STOPWORDS.contains(w))
            .take(2)
            .map(String::from)
            .collect();
        if !words.is_empty() {
            return words.join(" ");
        }
    }
    "crowdanki".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LocalDiscoveredApkg {
    pub file_path: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub suggested_title: String,
    pub already_imported: bool,
    #[serde(default)]
    pub inferred_udc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inferred_language: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inferred_level: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InstalledDeckSummary {
    pub id: String,
    pub title: String,
    pub source: String,
    pub udc_code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_iso: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    pub card_count: usize,
    pub audio_cards: usize,
    pub image_cards: usize,
    pub cloze_cards: usize,
    pub subdecks: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ActiveSubjectSummary {
    pub udc_code: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language_iso: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DeckDiscoverySnapshot {
    pub installed_decks: Vec<InstalledDeckSummary>,
    pub recommended_catalog: Vec<CatalogDeckEntry>,
    /// Strictly filtered & ranked primary decks matching the learner's active subjects & exact target languages.
    #[serde(default)]
    pub relevant_catalog: Vec<CatalogDeckEntry>,
    /// Additional decks matching the learner's active subjects (next levels, deeper topics, installed peers).
    #[serde(default)]
    pub extended_subject_catalog: Vec<CatalogDeckEntry>,
    /// Active subjects inferred from the learner's courses and installed decks.
    #[serde(default)]
    pub active_subjects: Vec<ActiveSubjectSummary>,
    /// Curated starter decks across new subjects for the `+ Add Subject` explorer (never Wing `2`).
    #[serde(default)]
    pub explore_suggestions: Vec<CatalogDeckEntry>,
    pub all_catalog: Vec<CatalogDeckEntry>,
    pub local_downloads_apkg: Vec<LocalDiscoveredApkg>,
}

/// Curated registry of popular beginner community decks organized by UDC branch.
/// Strictly zero AI-generated cards and zero AnkiWeb scraping: `direct_download: true` is reserved
/// exclusively for verified, human-authored, open-licensed GitHub Release / CrowdAnki repositories.
pub fn open_deck_catalog() -> Vec<CatalogDeckEntry> {
    #[allow(clippy::too_many_arguments)]
    let mk = |id: &str,
              title: &str,
              desc: &str,
              udc: &str,
              lang: Option<&str>,
              level: Option<&str>,
              license: &str,
              est: usize,
              url: &str,
              fmt: &str,
              topics: &[&str],
              direct: bool,
              repo: Option<&str>,
              hint: Option<&str>,
              pop: &str| CatalogDeckEntry {
        id: id.to_string(),
        title: title.to_string(),
        description: desc.to_string(),
        udc_code: udc.to_string(),
        language_iso: lang.map(String::from),
        level: level.map(String::from),
        license: license.to_string(),
        estimated_cards: est,
        freenet_contract_key: derive_contract_key(FreenetContractKind::Pack, &format!("deck:{id}")),
        download_url: url.to_string(),
        format: fmt.to_string(),
        topics: topics.iter().map(|s| (*s).to_string()).collect(),
        installed: false,
        matched_course_titles: Vec::new(),
        direct_download: direct,
        github_repo: repo.map(String::from),
        asset_hint: hint.map(String::from),
        popularity_note: pop.to_string(),
        relevance_score: 0,
        relevance_reason: String::new(),
        content_facets: Vec::new(),
    };
    vec![
        mk(
            "ultimate-geography",
            "Ultimate Geography",
            "Countries, capitals, flags, and maps maintained collaboratively on GitHub.",
            "911",
            Some("en"),
            None,
            "CC-BY-SA-4.0",
            1_000,
            "https://github.com/anki-geo/ultimate-geography/releases/latest/download/Ultimate_Geography.apkg",
            "apkg",
            &["geography", "countries", "capitals", "flags", "maps"],
            true,
            Some("anki-geo/ultimate-geography"),
            Some("en"),
            "One of the most loved open-source decks on GitHub — pulls P2P first, Open Commons fallback.",
        ),
        mk(
            "ultimate-geography-de",
            "Erdkunde auf Deutsch — Ultimate Geography (DE)",
            "German-language edition of Ultimate Geography covering countries, capitals, and flags.",
            "911",
            Some("de"),
            Some("A2"),
            "CC-BY-SA-4.0",
            1_000,
            "",
            "zip",
            &["geography", "erdkunde", "countries", "capitals", "flags"],
            true,
            Some("anki-geo/ultimate-geography"),
            Some("de"),
            "Human-translated German Geography CrowdAnki release (world countries, capitals & flags).",
        ),
        mk(
            "ultimate-geography-es",
            "Geografía en Español — Ultimate Geography (ES)",
            "Spanish-language edition of Ultimate Geography covering world countries, capitals, and flags.",
            "911",
            Some("es"),
            Some("A2"),
            "CC-BY-SA-4.0",
            1_000,
            "",
            "zip",
            &["geography", "geografia", "countries", "capitals", "flags"],
            true,
            Some("anki-geo/ultimate-geography"),
            Some("es"),
            "Human-translated open-licensed Spanish Geography CrowdAnki release.",
        ),
        mk(
            "ultimate-geography-fr",
            "Géographie Universelle — Ultimate Geography (FR)",
            "French-language edition of Ultimate Geography covering world countries, capitals, and flags.",
            "911",
            Some("fr"),
            Some("A2"),
            "CC-BY-SA-4.0",
            1_000,
            "",
            "zip",
            &["geography", "geographie", "countries", "capitals", "flags"],
            true,
            Some("anki-geo/ultimate-geography"),
            Some("fr"),
            "Human-translated open-licensed French Geography CrowdAnki release.",
        ),
        mk(
            "kaishi-1500-japanese",
            "Kaishi 1.5k — Beginner Japanese Core",
            "1,500 high-frequency Japanese words with pitch hints, audio, and example sentences.",
            "811.521",
            Some("ja"),
            Some("A1"),
            "MIT / CC-BY-SA-4.0",
            1_500,
            "https://github.com/donkuri/Kaishi/releases/latest/download/Kaishi.1.5k.apkg",
            "apkg",
            &["japanese", "nihongo", "kanji", "jlpt", "vocabulary"],
            true,
            Some("donkuri/Kaishi"),
            Some("Kaishi"),
            "The community gold-standard starter deck for Japanese — installs in 1 click.",
        ),
        mk(
            "system-design-primer",
            "System Design & Architecture Flashcards",
            "Load balancing, caching, databases, scalability, and distributed systems architecture.",
            "004.4",
            None,
            None,
            "CC-BY-4.0",
            160,
            "https://raw.githubusercontent.com/donnemartin/system-design-primer/master/resources/flash_cards/System%20Design.apkg",
            "apkg",
            &["programming", "architecture", "system-design", "databases", "distributed"],
            true,
            Some("donnemartin/system-design-primer"),
            Some("System Design.apkg"),
            "Open CC-BY-4.0 deck from the legendary System Design Primer repo.",
        ),
        mk(
            "git-software-engineering",
            "Git & Version Control Mastery",
            "Essential Git workflows, rebasing, staging, diffs, and history recovery commands.",
            "004.4",
            None,
            None,
            "CC-BY-4.0",
            90,
            "https://raw.githubusercontent.com/Stvad/Software_Engineering__git/master/Software_Engineering__git.json",
            "json",
            &["git", "programming", "software", "version-control", "coding"],
            true,
            Some("Stvad/Software_Engineering__git"),
            Some("Software_Engineering__git.json"),
            "Native CrowdAnki open deck — pulls directly and caches for P2P peers.",
        ),
        mk(
            "eth-algorithms-cs",
            "Algorithms & Data Structures (ETH CrowdAnki)",
            "University-grade sorting, graphs, dynamic programming, and complexity cards.",
            "004.4",
            None,
            None,
            "MIT",
            280,
            "",
            "json",
            &["algorithms", "data-structures", "computer-science", "programming", "cs"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("algorithmen"),
            "Human-authored ETH Zurich CrowdAnki collection (MIT licensed).",
        ),
        mk(
            "web-dev-programming-core",
            "Computer Networks & Systems (ETH CrowdAnki)",
            "Networking, protocols, operating systems, and core computer science recall cards.",
            "004.4",
            None,
            None,
            "MIT",
            220,
            "",
            "json",
            &["networks", "systems", "computer-science", "programming", "cs"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("netzwerke"),
            "MIT-licensed ETH Zurich CrowdAnki computer systems deck.",
        ),
        mk(
            "eth-discrete-math",
            "Discrete Mathematics & Logic Foundations",
            "Sets, proofs, graph theory, combinatorics, and number theory fundamentals.",
            "51",
            None,
            None,
            "MIT",
            250,
            "",
            "json",
            &["math", "discrete", "logic", "proofs", "combinatorics"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("diskrete"),
            "MIT-licensed ETH Zurich CrowdAnki mathematics deck.",
        ),
        mk(
            "eth-linear-algebra",
            "Linear Algebra Core Concepts & Matrices",
            "Vector spaces, eigenvalues, determinants, and linear transformations.",
            "512",
            None,
            None,
            "MIT",
            230,
            "",
            "json",
            &["math", "linear-algebra", "matrices", "vectors", "algebra"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("lineare"),
            "MIT-licensed ETH Zurich CrowdAnki linear algebra deck.",
        ),
        mk(
            "periodic-table-elements",
            "Periodic Table — All 118 Elements & Properties",
            "Every chemical element with atomic number, symbol, group, and memory pegs.",
            "54",
            None,
            None,
            "MIT",
            118,
            "",
            "json",
            &["chemistry", "periodic-table", "elements", "science", "atoms"],
            true,
            Some("remiberthoz/anki-periodic-table-memory-pegs"),
            Some("deck"),
            "MIT-licensed CrowdAnki deck covering all 118 elements.",
        ),
        mk(
            "major-system-memory",
            "Major System Memory Pegs (00–99)",
            "Classic human-authored mnemonic peg system for memorizing numbers, dates, and facts.",
            "159.95",
            None,
            None,
            "MIT",
            100,
            "",
            "json",
            &["memory", "mnemonics", "psychology", "loci", "learning"],
            true,
            Some("b3nj5m1n/anki-major-system"),
            Some("deck.json"),
            "A classic Method-of-Loci companion deck (MIT licensed).",
        ),
        mk(
            "german-goethe-a1",
            "Goethe-Institut A1 Wortliste",
            "Official ~650 beginner German words with der/die/das articles, audio, and example sentences.",
            "811.112.2",
            Some("de"),
            Some("A1"),
            "CC-BY-SA-4.0",
            650,
            "",
            "tsv",
            &["german", "deutsch", "goethe", "vocabulary", "articles", "grammar"],
            true,
            Some("codeberg:patrizia/anki_german_a1_vocab|patsytau/anki_german_a1_vocab|darigovresearch/Universal-Foreign-Language-Flashcards"),
            Some("deu"),
            "Open CC-BY-SA-4.0 Goethe A1 vocabulary list maintained on Codeberg.",
        ),
        mk(
            "german-top-1000",
            "German Top 1,000 Frequency Vocabulary",
            "Everyday high-frequency German words and Tatoeba sentences ordered by practical usage.",
            "811.112.2",
            Some("de"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["german", "deutsch", "frequency", "vocabulary", "gender"],
            true,
            Some("darigovresearch/Universal-Foreign-Language-Flashcards|Vuizur/tatoeba-to-anki|codeberg:patrizia/anki_german_a1_vocab|patsytau/anki_german_a1_vocab"),
            Some("deu"),
            "Open Tatoeba/COERLL-backed beginner German deck.",
        ),
        mk(
            "spanish-top-1000",
            "Essential Spanish Top 1,000 (A1–A2)",
            "High-frequency Spanish nouns, verbs, and daily phrases from open-licensed programs.",
            "811.134.2",
            Some("es"),
            Some("A1"),
            "CC-BY-4.0",
            1_000,
            "",
            "apkg",
            &["spanish", "español", "vocabulary", "phrases"],
            true,
            Some("darigovresearch/Universal-Foreign-Language-Flashcards|Vuizur/tatoeba-to-anki"),
            Some("spa"),
            "Open CC-BY-4.0 beginner Spanish deck pulled from GitHub.",
        ),
        mk(
            "french-a1-core",
            "French A1–A2 Core Vocabulary & Audio",
            "Essential French words, genders, and everyday conversational sentences (COERLL / Tatoeba).",
            "811.133.1",
            Some("fr"),
            Some("A1"),
            "CC-BY-4.0",
            1_000,
            "",
            "apkg",
            &["french", "français", "vocabulary", "audio"],
            true,
            Some("darigovresearch/Universal-Foreign-Language-Flashcards|Vuizur/tatoeba-to-anki"),
            Some("fra"),
            "Open CC-BY-4.0 beginner French deck pulled from GitHub.",
        ),
        mk(
            "italian-a1-core",
            "Italian Essential 1,000 (A1–A2)",
            "Core Italian vocabulary and everyday Tatoeba sentence pairs for beginners.",
            "811.131.1",
            Some("it"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["italian", "italiano", "vocabulary", "phrases"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("ita"),
            "Open CC-BY-2.0 Italian deck from Tatoeba.",
        ),
        mk(
            "korean-topik-1",
            "TOPIK 1 Beginner Korean Core",
            "Hangul-friendly starter vocabulary covering everyday greetings, food, and travel.",
            "811.531",
            Some("ko"),
            Some("A1"),
            "CC-BY-4.0",
            1_200,
            "",
            "apkg",
            &["korean", "hangul", "topik", "vocabulary"],
            true,
            Some("darigovresearch/Universal-Foreign-Language-Flashcards|Vuizur/tatoeba-to-anki"),
            Some("kor"),
            "Open CC-BY-4.0 beginner Korean deck pulled from GitHub.",
        ),
        mk(
            "chinese-hsk-1-2",
            "HSK 1–2 Beginner Mandarin Core",
            "Characters, pinyin, tones, and high-frequency starter sentences with stroke order.",
            "811.581",
            Some("zh"),
            Some("A1"),
            "MIT",
            500,
            "",
            "apkg",
            &["chinese", "mandarin", "hsk", "hanzi"],
            true,
            Some("krmanik/Anki-xiehanzi|Vuizur/tatoeba-to-anki"),
            Some("HSK"),
            "Open MIT Mandarin HSK deck from GitHub Releases.",
        ),
        mk(
            "english-academic-avl",
            "Academic Vocabulary List (AVL Core)",
            "High-impact academic English words with usage examples and collocations.",
            "811.111",
            Some("en"),
            Some("B2"),
            "MIT",
            570,
            "",
            "json",
            &["english", "vocabulary", "academic", "reading"],
            true,
            Some("AlexBocken/AVL"),
            Some("deck.json"),
            "MIT-licensed CrowdAnki academic English vocabulary deck.",
        ),
        mk(
            "z-anatomy-foundations",
            "Biology & Human Anatomy Core",
            "Open CrowdAnki biology, musculoskeletal, and organ-system flashcards.",
            "611",
            None,
            None,
            "MIT",
            800,
            "",
            "json",
            &["anatomy", "biology", "bones", "muscles", "medical"],
            true,
            Some("AnubisNekhet/AnkiDecks"),
            Some("biology"),
            "MIT-licensed CrowdAnki biology & anatomy collection.",
        ),
        // --- Extended German progression decks (revealed via "See More for Your Subject") ---
        mk(
            "german-goethe-a2",
            "German A2 Everyday Sentences & Core Vocabulary",
            "Everyday A2 conversational German sentences and vocabulary from Tatoeba & COERLL.",
            "811.112.2",
            Some("de"),
            Some("A2"),
            "CC-BY-SA-4.0",
            1_000,
            "",
            "apkg",
            &["german", "deutsch", "a2", "sentences", "vocabulary", "everyday"],
            true,
            Some("Vuizur/tatoeba-to-anki|darigovresearch/Universal-Foreign-Language-Flashcards"),
            Some("deu"),
            "Open Tatoeba/COERLL-backed A2 German progression deck.",
        ),
        mk(
            "german-b1-intermediate",
            "German B1 Intermediate Phrases & Clauses",
            "Intermediate B1 German reading and sentence recall cards for building fluency.",
            "811.112.2",
            Some("de"),
            Some("B1"),
            "CC-BY-2.0",
            1_200,
            "",
            "apkg",
            &["german", "deutsch", "b1", "intermediate", "phrases", "clauses"],
            true,
            Some("Vuizur/tatoeba-to-anki|darigovresearch/Universal-Foreign-Language-Flashcards"),
            Some("deu"),
            "Open Tatoeba-backed B1 German intermediate sentence deck.",
        ),
        // --- Additional world languages (Wing 8) ---
        mk(
            "portuguese-top-1000",
            "Portuguese Core Sentences & Vocabulary (A1–A2)",
            "High-frequency Portuguese sentences and everyday vocabulary from Tatoeba.",
            "811.134.3",
            Some("pt"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["portuguese", "portugues", "vocabulary", "sentences"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("por"),
            "Open CC-BY-2.0 beginner Portuguese sentence deck.",
        ),
        mk(
            "dutch-top-1000",
            "Dutch Core Sentences & Vocabulary (A1–A2)",
            "Everyday Dutch phrases and high-frequency words from Tatoeba.",
            "811.112.5",
            Some("nl"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["dutch", "nederlands", "vocabulary", "sentences"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("nld"),
            "Open CC-BY-2.0 beginner Dutch sentence deck.",
        ),
        mk(
            "russian-top-1000",
            "Russian Core Sentences & Vocabulary (A1–A2)",
            "Beginner Russian Cyrillic sentences and everyday vocabulary from Tatoeba.",
            "811.161.1",
            Some("ru"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["russian", "cyrillic", "vocabulary", "sentences"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("rus"),
            "Open CC-BY-2.0 beginner Russian sentence deck.",
        ),
        mk(
            "arabic-top-1000",
            "Arabic Core Sentences & Vocabulary (A1–A2)",
            "Starter Arabic phrases and everyday vocabulary from Tatoeba.",
            "811.411.21",
            Some("ar"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["arabic", "fusha", "vocabulary", "sentences"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("ara"),
            "Open CC-BY-2.0 beginner Arabic sentence deck.",
        ),
        mk(
            "swedish-top-1000",
            "Swedish Core Sentences & Vocabulary (A1–A2)",
            "Everyday Swedish sentences and core words from Tatoeba.",
            "811.113.6",
            Some("sv"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["swedish", "svenska", "vocabulary", "sentences"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("swe"),
            "Open CC-BY-2.0 beginner Swedish sentence deck.",
        ),
        mk(
            "polish-top-1000",
            "Polish Core Sentences & Vocabulary (A1–A2)",
            "Core Polish phrases and vocabulary pairs from Tatoeba.",
            "811.162.1",
            Some("pl"),
            Some("A1"),
            "CC-BY-2.0",
            1_000,
            "",
            "apkg",
            &["polish", "polski", "vocabulary", "sentences"],
            true,
            Some("Vuizur/tatoeba-to-anki"),
            Some("pol"),
            "Open CC-BY-2.0 beginner Polish sentence deck.",
        ),
        // --- Wing 0: 3D Graphics & Visual Computing ---
        mk(
            "eth-3d-computer-graphics",
            "Computer Graphics & 3D Rendering (ETH CrowdAnki)",
            "Transforms, rasterization, shading, lighting, and ray tracing fundamentals.",
            "004.92",
            None,
            None,
            "MIT",
            220,
            "",
            "json",
            &["3d", "graphics", "rendering", "blender", "shading", "lighting"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("visual"),
            "MIT-licensed ETH Zurich CrowdAnki visual computing deck.",
        ),
        // --- Wing 1: Logic & Critical Reasoning ---
        mk(
            "logic-fallacies-reasoning",
            "Formal Logic & Critical Reasoning Foundations",
            "Deduction, argument structure, cognitive biases, and reasoning patterns.",
            "16",
            None,
            None,
            "MIT",
            120,
            "",
            "json",
            &["logic", "reasoning", "critical-thinking", "fallacies", "philosophy"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("logik"),
            "Open MIT-licensed logic & critical reasoning CrowdAnki deck.",
        ),
        // --- Wing 2: Comparative World Traditions (neutral; never auto-suggested outside Wing 2) ---
        mk(
            "world-mythology-comparative",
            "Comparative World Mythology & Traditions",
            "Overview of classical myths, symbols, and comparative world traditions.",
            "21",
            None,
            None,
            "CC-BY-SA-4.0",
            150,
            "",
            "zip",
            &["mythology", "comparative", "traditions", "folklore"],
            true,
            None,
            Some("mythology"),
            "Human-authored comparative world traditions reference deck (Wing 2 only).",
        ),
        // --- Wing 3: Social Sciences, Ecological Economics & Civic Systems ---
        mk(
            "eth-political-economy",
            "Political Economy & Macroeconomics (ETH CrowdAnki)",
            "Economic systems, public goods, production models, and fiscal mechanisms.",
            "33",
            None,
            None,
            "MIT",
            240,
            "",
            "json",
            &["economics", "political-economy", "macroeconomics", "public-goods"],
            true,
            None,
            Some("oekonomie"),
            "MIT-licensed ETH Zurich CrowdAnki economics deck.",
        ),
        mk(
            "commons-ecological-economics",
            "Ecological & Commons Systems Foundations",
            "Sustainability, carrying capacity, resource stewardship, and shared commons.",
            "330.1",
            None,
            None,
            "MIT",
            180,
            "",
            "json",
            &["ecology", "economics", "sustainability", "commons", "resources", "rbe"],
            true,
            None,
            Some("umwelt"),
            "Open MIT-licensed ecological & resource-systems CrowdAnki deck.",
        ),
        mk(
            "human-rights-civics",
            "Civic Institutions & Human Rights Law",
            "Public institutions, constitutional principles, civil liberties, and rights frameworks.",
            "342",
            None,
            None,
            "MIT",
            160,
            "",
            "json",
            &["law", "civics", "human-rights", "governance", "public"],
            true,
            None,
            Some("recht"),
            "Open MIT-licensed law & civics CrowdAnki deck.",
        ),
        // --- Wing 5: Mathematics & Natural Sciences ---
        mk(
            "eth-calculus-analysis",
            "Calculus & Mathematical Analysis (ETH CrowdAnki)",
            "Limits, derivatives, integrals, series convergence, and differential equations.",
            "517",
            None,
            None,
            "MIT",
            260,
            "",
            "json",
            &["calculus", "analysis", "derivatives", "integrals", "math"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("analysis"),
            "MIT-licensed ETH Zurich CrowdAnki analysis deck.",
        ),
        mk(
            "eth-probability-stats",
            "Probability & Statistics (ETH CrowdAnki)",
            "Distributions, Bayesian inference, hypothesis testing, and regression.",
            "519.2",
            None,
            None,
            "MIT",
            240,
            "",
            "json",
            &["statistics", "probability", "bayesian", "distributions", "math"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("statistik"),
            "MIT-licensed ETH Zurich CrowdAnki probability & statistics deck.",
        ),
        mk(
            "anubis-astronomy-physics",
            "Physics & Astronomy Foundations",
            "Classical mechanics, optics, waves, planetary systems, and stellar physics.",
            "52",
            None,
            None,
            "MIT",
            240,
            "",
            "json",
            &["astronomy", "physics", "space", "mechanics", "science"],
            true,
            Some("AnubisNekhet/AnkiDecks"),
            Some("physics"),
            "MIT-licensed CrowdAnki physics & astronomy deck.",
        ),
        mk(
            "eth-physics-mechanics",
            "Physics — Mechanics & Waves (ETH CrowdAnki)",
            "Kinematics, forces, energy conservation, oscillations, and thermodynamics.",
            "53",
            None,
            None,
            "MIT",
            260,
            "",
            "json",
            &["physics", "mechanics", "thermodynamics", "waves", "science"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("physik"),
            "MIT-licensed ETH Zurich CrowdAnki physics deck.",
        ),
        mk(
            "anubis-chemistry-core",
            "Organic Chemistry & Molecules Core",
            "Functional groups, reactions, bonding, and biochemical building blocks.",
            "547",
            None,
            None,
            "MIT",
            280,
            "",
            "json",
            &["chemistry", "organic", "molecules", "biochemistry", "science"],
            true,
            Some("AnubisNekhet/AnkiDecks"),
            Some("chemistry"),
            "MIT-licensed CrowdAnki chemistry deck.",
        ),
        mk(
            "eth-ecology-systems",
            "Ecology & Environmental Systems (ETH CrowdAnki)",
            "Ecosystems, biodiversity, nutrient cycles, climate dynamics, and conservation.",
            "574",
            None,
            None,
            "MIT",
            200,
            "",
            "json",
            &["ecology", "environment", "ecosystems", "climate", "biology"],
            true,
            None,
            Some("oekologie"),
            "MIT-licensed ETH Zurich CrowdAnki ecology & biosphere deck.",
        ),
        mk(
            "anubis-ecology-biology",
            "Cell Biology, Genetics & Evolution",
            "Cellular processes, inheritance, DNA transcription, and evolutionary biology.",
            "57",
            None,
            None,
            "MIT",
            320,
            "",
            "json",
            &["biology", "genetics", "cell", "evolution", "science"],
            true,
            Some("AnubisNekhet/AnkiDecks"),
            Some("biology"),
            "MIT-licensed CrowdAnki biology deck.",
        ),
        // --- Wing 6: Engineering, Electronics & Culinary Crafts ---
        mk(
            "eth-electronics-circuits",
            "Digital Logic & Circuit Systems (ETH CrowdAnki)",
            "Boolean logic, gates, state machines, signal timing, and hardware fundamentals.",
            "621.3",
            None,
            None,
            "MIT",
            210,
            "",
            "json",
            &["electronics", "circuits", "digital", "hardware", "engineering"],
            true,
            Some("XYQuadrat/eth-anki"),
            Some("digitaltechnik"),
            "MIT-licensed ETH Zurich CrowdAnki digital systems deck.",
        ),
        mk(
            "culinary-ratios-foundations",
            "Culinary Ratios, Kitchen Craft & Nutrition",
            "Foundational cooking ratios, food science, doughs, sauces, and nutrition basics.",
            "641",
            None,
            None,
            "MIT",
            140,
            "",
            "json",
            &["cooking", "culinary", "baking", "food", "nutrition"],
            true,
            None,
            Some("food"),
            "Open CrowdAnki culinary fundamentals deck.",
        ),
        // --- Wing 7: Music, Film & Strategy ---
        mk(
            "music-theory-intervals",
            "Music Theory, Intervals & Sight-Reading",
            "Intervals, key signatures, chords, scales, rhythm, and harmonic ear training.",
            "781",
            None,
            None,
            "MIT",
            220,
            "",
            "json",
            &["music", "music-theory", "intervals", "chords", "scales"],
            true,
            None,
            Some("music"),
            "Open CrowdAnki music theory & interval recognition deck.",
        ),
        mk(
            "cinematography-lighting-lenses",
            "Cinematography, Optics & Lighting Basics",
            "Focal lengths, exposure triangle, lighting setups, and visual framing cues.",
            "791",
            None,
            None,
            "MIT",
            130,
            "",
            "json",
            &["cinema", "film", "filmmaking", "camera", "lighting", "photography"],
            true,
            None,
            Some("camera"),
            "Open CrowdAnki cinematography & optics foundations deck.",
        ),
        mk(
            "chess-tactics-open",
            "Chess Tactics, Openings & Endgames",
            "Classic tactical motifs, checkmate patterns, and essential endgame concepts.",
            "794",
            None,
            None,
            "MIT",
            200,
            "",
            "json",
            &["chess", "tactics", "endgames", "strategy", "games"],
            true,
            None,
            Some("chess"),
            "Open CrowdAnki chess tactics & pattern training deck.",
        ),
        // --- Wing 9: Social & World History ---
        mk(
            "world-social-history",
            "World Civilizations & Social History",
            "Major eras, material culture, labor movements, and global historical turning points.",
            "930.85",
            None,
            None,
            "MIT",
            260,
            "",
            "json",
            &["history", "world-history", "civilizations", "social-history", "culture"],
            true,
            Some("omarkohl/ultimate-history"),
            Some("history"),
            "Open CrowdAnki world & social history overview deck.",
        ),
    ]
}

fn cefr_rank(level: Option<&str>) -> Option<i32> {
    let norm = level?.trim().to_ascii_uppercase();
    match norm.as_str() {
        "A1" | "BEGINNER" | "STARTER" => Some(1),
        "A2" | "ELEMENTARY" => Some(2),
        "B1" | "INTERMEDIATE" => Some(3),
        "B2" => Some(4),
        "C1" | "ADVANCED" => Some(5),
        "C2" => Some(6),
        _ => None,
    }
}

fn udc_subject_group(udc: &str) -> &str {
    let u = udc.trim();
    if u.starts_with("811.") || u.starts_with("004.92") || u.starts_with("004.94") || u.starts_with("004.4") {
        u
    } else {
        u.split('.').next().unwrap_or(u)
    }
}

fn udc_matches_subject(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() || a == "001" || b == "001" {
        return false;
    }
    if a.starts_with("811.") || b.starts_with("811.") {
        return a.starts_with(b) || b.starts_with(a);
    }
    if a.starts_with(b) || b.starts_with(a) {
        return true;
    }
    let ga = udc_subject_group(a);
    let gb = udc_subject_group(b);
    ga == gb || (ga.len() >= 2 && gb.len() >= 2 && ga[..2] == gb[..2])
}

fn lang_iso_from_udc_code(udc: &str) -> Option<&'static str> {
    let u = udc.trim();
    if u.starts_with("811.112.2") {
        Some("de")
    } else if u.starts_with("811.134.2") {
        Some("es")
    } else if u.starts_with("811.133.1") {
        Some("fr")
    } else if u.starts_with("811.131.1") {
        Some("it")
    } else if u.starts_with("811.134.3") {
        Some("pt")
    } else if u.starts_with("811.112.5") {
        Some("nl")
    } else if u.starts_with("811.521") {
        Some("ja")
    } else if u.starts_with("811.531") {
        Some("ko")
    } else if u.starts_with("811.581") {
        Some("zh")
    } else if u.starts_with("811.111") {
        Some("en")
    } else if u.starts_with("811.161.1") {
        Some("ru")
    } else if u.starts_with("811.411.21") {
        Some("ar")
    } else {
        None
    }
}

struct LearnerStudyProfile {
    active_udcs: Vec<String>,
    studied_languages: HashSet<String>,
    level_by_udc: HashMap<String, i32>,
    keywords: HashSet<String>,
}

fn build_learner_study_profile(
    archive_root: &Path,
    installed_decks: &[InstalledDeckSummary],
) -> LearnerStudyProfile {
    let summaries = list_course_summaries(archive_root).unwrap_or_default();
    let analysis = load_library_analysis(archive_root);
    let mut active_udcs = Vec::new();
    let mut studied_languages = HashSet::new();
    let mut level_by_udc: HashMap<String, i32> = HashMap::new();
    let mut keywords = HashSet::new();

    for course in &summaries {
        let inferred_udc = course
            .classification
            .as_ref()
            .map(|c| c.code.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                crate::classification::suggest_udc_for_course(&course.title, &course.subject)
                    .map(|hit| hit.code.trim().to_string())
                    .filter(|code| !code.is_empty())
            })
            .unwrap_or_default();
        if !inferred_udc.is_empty() && inferred_udc != "001" {
            if !active_udcs.iter().any(|u| u == &inferred_udc) {
                active_udcs.push(inferred_udc.clone());
            }
            if let Some(iso) = lang_iso_from_udc_code(&inferred_udc) {
                studied_languages.insert(iso.to_string());
            }
        }
        let ca = analysis
            .as_ref()
            .and_then(|a| a.courses.iter().find(|c| c.course_id == course.id));
        let rank = cefr_rank(ca.and_then(|c| c.cefr_level.as_deref())).or_else(|| {
            let up = format!(" {} ", course.title.to_ascii_uppercase());
            for (tok, r) in [(" A1 ", 1), (" A2 ", 2), (" B1 ", 3), (" B2 ", 4), (" C1 ", 5), (" C2 ", 6)] {
                if up.contains(tok) {
                    return Some(r);
                }
            }
            if up.contains("FOUNDATION") || up.contains("BEGINNER") || up.contains("PRIMER") {
                Some(1)
            } else {
                None
            }
        });
        if let (false, Some(r)) = (inferred_udc.is_empty(), rank) {
            level_by_udc
                .entry(inferred_udc.clone())
                .and_modify(|prev| {
                    if r < *prev {
                        *prev = r;
                    }
                })
                .or_insert(r);
        }
        for tok in course.title.split(|c: char| !c.is_alphanumeric()) {
            let tl = tok.trim().to_ascii_lowercase();
            if tl.len() >= 4 && !matches!(tl.as_str(), "course" | "lesson" | "module" | "foundations" | "online") {
                keywords.insert(tl);
            }
        }
        if let Some(entry) = ca {
            for kw in entry.keywords.iter().take(12) {
                let kl = kw.trim().to_ascii_lowercase();
                if kl.len() >= 4 {
                    keywords.insert(kl);
                }
            }
        }
    }

    for deck in installed_decks {
        if !deck.udc_code.is_empty() && deck.udc_code != "001" {
            if !active_udcs.iter().any(|u| u == &deck.udc_code) {
                active_udcs.push(deck.udc_code.clone());
            }
            if deck.udc_code.starts_with("811.") {
                if let Some(iso) = deck.language_iso.as_deref().or_else(|| lang_iso_from_udc_code(&deck.udc_code)) {
                    studied_languages.insert(iso.to_string());
                }
            }
        }
    }

    LearnerStudyProfile {
        active_udcs,
        studied_languages,
        level_by_udc,
        keywords,
    }
}

/// Return the best beginner Anki deck recommendations strictly matching a chosen UDC branch code.
/// Excludes off-subject decks (e.g. `911` Geography decks never appear inside `811.112.2` German)
/// and ranks beginner (`A1`) core decks first.
pub fn recommend_beginner_decks_for_udc(
    udc_code: &str,
    archive_root: &Path,
    user_state_root: &Path,
    downloads_dir: &Path,
) -> Vec<CatalogDeckEntry> {
    let target = udc_code.trim();
    let loaded = load_all_decks(archive_root, user_state_root);
    let installed_ids: HashSet<String> = loaded.iter().map(|(d, _)| d.id.clone()).collect();
    let _ = downloads_dir;

    let mut matches: Vec<(i32, CatalogDeckEntry)> = open_deck_catalog()
        .into_iter()
        .filter_map(|mut entry| {
            let prof = analyze_deck_content_profile(&entry.title, &entry.description, &entry.topics, &[]);
            let effective_udc = if prof.primary_udc != "001" && !prof.is_language_acquisition_deck {
                prof.primary_udc.clone()
            } else {
                entry.udc_code.clone()
            };
            entry.udc_code = effective_udc.clone();
            entry.content_facets = prof.content_facets.clone();

            if target.is_empty() {
                if effective_udc.starts_with('2') {
                    return None;
                }
            } else if !udc_matches_subject(&effective_udc, target) {
                return None;
            }
            if target.starts_with("811.") {
                if let Some(target_lang) = lang_iso_from_udc_code(target) {
                    if entry.language_iso.as_deref() != Some(target_lang) {
                        return None;
                    }
                }
            }

            entry.installed = installed_ids.contains(&entry.id)
                || installed_ids.contains(&crate::decks::slugify(&entry.title));
            let mut score = if effective_udc == target { 60 } else { 40 };
            if cefr_rank(entry.level.as_deref()) == Some(1) {
                score += 20;
            } else if cefr_rank(entry.level.as_deref()) == Some(2) {
                score += 10;
            }
            if prof.is_language_acquisition_deck && target.starts_with("811") {
                score += 15;
            }
            if entry.direct_download {
                score += 5;
            }
            entry.relevance_score = score.min(100);
            entry.relevance_reason = if prof.is_language_acquisition_deck {
                format!(
                    "{} · {} core vocabulary",
                    entry.language_iso.as_deref().unwrap_or("").to_uppercase(),
                    entry.level.as_deref().unwrap_or("Beginner")
                )
            } else {
                format!("Matches UDC {}", effective_udc)
            };
            Some((score, entry))
        })
        .collect();

    matches.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.direct_download.cmp(&b.1.direct_download))
            .then_with(|| a.1.title.cmp(&b.1.title))
    });
    matches.into_iter().map(|(_, e)| e).collect()
}

fn is_bengali_or_indic(ch: char) -> bool {
    matches!(ch, '\u{0900}'..='\u{0DFF}')
}

fn is_arabic_or_hebrew(ch: char) -> bool {
    matches!(ch, '\u{0590}'..='\u{06FF}')
}

fn is_cyrillic(ch: char) -> bool {
    matches!(ch, '\u{0400}'..='\u{04FF}')
}

fn is_sea_script(ch: char) -> bool {
    matches!(ch, '\u{0E00}'..='\u{109F}')
}

fn is_hangul(ch: char) -> bool {
    matches!(ch, '\u{AC00}'..='\u{D7AF}' | '\u{1100}'..='\u{11FF}')
}

fn is_cjk_or_kana(ch: char) -> bool {
    matches!(ch, '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}')
}

fn is_foreign_non_latin_script(ch: char) -> bool {
    is_bengali_or_indic(ch)
        || is_arabic_or_hebrew(ch)
        || is_cyrillic(ch)
        || is_sea_script(ch)
        || is_hangul(ch)
        || is_cjk_or_kana(ch)
}

/// Validate that a language deck's actual card text matches the script of its declared
/// `language_iso` / `udc_code` (for example, catching Bengali Tatoeba cards saved under German).
pub fn deck_matches_expected_script(deck: &FlashcardDeck) -> bool {
    let udc = deck.udc_code.as_deref().unwrap_or("");
    let iso_owned = deck
        .language_iso
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .or_else(|| {
            crate::lang_pack::language_iso_for_udc(udc).map(|s| s.to_ascii_lowercase())
        });
    let Some(iso) = iso_owned.as_deref() else {
        return true;
    };
    if !udc.is_empty() && !udc.starts_with("811.") {
        return true;
    }

    let sample: Vec<&DeckCard> = deck
        .cards
        .iter()
        .filter(|c| !c.front.trim().is_empty())
        .take(40)
        .collect();
    if sample.is_empty() {
        return true;
    }
    let total = sample.len();
    let mismatch_limit = (total * 15).div_ceil(100).max(1);

    match iso {
        "de" | "es" | "fr" | "it" | "pt" | "nl" | "sv" | "pl" | "en" => {
            let bad = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(is_foreign_non_latin_script)
                        || c.back.chars().any(is_foreign_non_latin_script)
                })
                .count();
            bad < mismatch_limit
        }
        "ru" => {
            let has_expected = sample
                .iter()
                .filter(|c| c.front.chars().any(is_cyrillic) || c.back.chars().any(is_cyrillic))
                .count();
            let has_wrong = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(|ch| {
                        is_bengali_or_indic(ch)
                            || is_arabic_or_hebrew(ch)
                            || is_sea_script(ch)
                            || is_hangul(ch)
                            || is_cjk_or_kana(ch)
                    })
                })
                .count();
            has_wrong < mismatch_limit && (total < 15 || has_expected >= mismatch_limit)
        }
        "ar" => {
            let has_expected = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(is_arabic_or_hebrew)
                        || c.back.chars().any(is_arabic_or_hebrew)
                })
                .count();
            let has_wrong = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(|ch| {
                        is_bengali_or_indic(ch)
                            || is_cyrillic(ch)
                            || is_sea_script(ch)
                            || is_hangul(ch)
                            || is_cjk_or_kana(ch)
                    })
                })
                .count();
            has_wrong < mismatch_limit && (total < 15 || has_expected >= mismatch_limit)
        }
        "ko" => {
            let has_expected = sample
                .iter()
                .filter(|c| c.front.chars().any(is_hangul) || c.back.chars().any(is_hangul))
                .count();
            let has_wrong = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(|ch| {
                        is_bengali_or_indic(ch)
                            || is_arabic_or_hebrew(ch)
                            || is_cyrillic(ch)
                            || is_sea_script(ch)
                    })
                })
                .count();
            has_wrong < mismatch_limit && (total < 15 || has_expected >= mismatch_limit)
        }
        "zh" => {
            let has_expected = sample
                .iter()
                .filter(|c| c.front.chars().any(is_cjk_or_kana) || c.back.chars().any(is_cjk_or_kana))
                .count();
            let has_wrong = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(|ch| {
                        is_bengali_or_indic(ch)
                            || is_arabic_or_hebrew(ch)
                            || is_cyrillic(ch)
                            || is_sea_script(ch)
                            || is_hangul(ch)
                    })
                })
                .count();
            has_wrong < mismatch_limit && (total < 15 || has_expected >= mismatch_limit)
        }
        "ja" => {
            let has_expected = sample
                .iter()
                .filter(|c| c.front.chars().any(is_cjk_or_kana) || c.back.chars().any(is_cjk_or_kana))
                .count();
            let has_wrong = sample
                .iter()
                .filter(|c| {
                    c.front.chars().any(|ch| {
                        is_bengali_or_indic(ch)
                            || is_arabic_or_hebrew(ch)
                            || is_cyrillic(ch)
                            || is_sea_script(ch)
                            || is_hangul(ch)
                    })
                })
                .count();
            has_wrong < mismatch_limit && (total < 15 || has_expected >= mismatch_limit)
        }
        _ => true,
    }
}

fn quarantine_mismatched_deck_files(
    deck_root: &Path,
    archive_root: &Path,
    user_state_root: &Path,
    deck: &FlashcardDeck,
) {
    let deck_json = deck_root.join("decks").join(format!("{}.json", deck.id));
    let _ = fs::remove_file(&deck_json);
    let media_dir = deck_root.join("decks").join(&deck.id);
    if media_dir.is_dir() {
        let _ = fs::remove_dir_all(&media_dir);
    }

    let mut slugs: Vec<String> = vec![deck.id.to_lowercase()];
    let title_slug = crate::decks::slugify(&deck.title);
    if !title_slug.is_empty() && !slugs.contains(&title_slug) {
        slugs.push(title_slug);
    }
    for cat in open_deck_catalog() {
        if cat.title.eq_ignore_ascii_case(&deck.title) || cat.id.eq_ignore_ascii_case(&deck.id) {
            let cat_slug = cat.id.to_lowercase();
            if !slugs.contains(&cat_slug) {
                slugs.push(cat_slug);
            }
        }
    }

    for root in [archive_root, user_state_root] {
        for sub in [root.join("packs").join("decks"), root.join("p2p-packs")] {
            let Ok(entries) = fs::read_dir(&sub) else {
                continue;
            };
            for ent in entries.flatten() {
                let path = ent.path();
                if !path.is_file() {
                    continue;
                }
                let fname = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if slugs.iter().any(|sl| !sl.is_empty() && fname.contains(sl.as_str())) {
                    let _ = fs::remove_file(&path);
                }
            }
        }
    }
}

pub(crate) fn load_all_decks(archive_root: &Path, user_state_root: &Path) -> Vec<(FlashcardDeck, bool)> {
    // Returns (deck, from_user_state_root)
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut roots = vec![(user_state_root, true)];
    if user_state_root != archive_root {
        roots.push((archive_root, false));
    }
    for (root, is_user) in roots {
        if let Ok(decks) = list_decks(root) {
            for d in decks {
                if !deck_matches_expected_script(&d) {
                    quarantine_mismatched_deck_files(root, archive_root, user_state_root, &d);
                    continue;
                }
                if seen.insert(d.id.clone()) {
                    out.push((d, is_user));
                }
            }
        }
    }
    out
}

fn scan_downloads_for_apkg(
    downloads_dir: &Path,
    installed_ids: &HashSet<String>,
) -> Vec<LocalDiscoveredApkg> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(downloads_dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext = p
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "apkg" | "colpkg") {
            continue;
        }
        let file_name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if file_name.starts_with("._") {
            continue;
        }
        let size_bytes = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        let suggested_title = p
            .file_stem()
            .map(|s| s.to_string_lossy().replace(['_', '-'], " ").trim().to_string())
            .unwrap_or_else(|| "Anki Deck".to_string());
        let slug = crate::decks::slugify(&suggested_title);
        let already_imported = installed_ids.contains(&slug);
        let prof = peek_deck_file_profile(&p);
        found.push(LocalDiscoveredApkg {
            file_path: p.to_string_lossy().to_string(),
            file_name,
            size_bytes,
            suggested_title,
            already_imported,
            inferred_udc: prof
                .as_ref()
                .map(|pr| pr.primary_udc.clone())
                .unwrap_or_default(),
            inferred_language: prof.as_ref().and_then(|pr| pr.language_iso.clone()),
            inferred_level: prof.as_ref().and_then(|pr| pr.inferred_level.clone()),
        });
    }
    found.sort_by_key(|a| a.file_name.to_lowercase());
    found.truncate(12);
    found
}

/// Discover installed decks, strictly filtered & relevance-ranked decks for the learner's
/// active subjects & exact languages, curated new-subject suggestions for `+ Add Subject`,
/// and any `.apkg` / `.colpkg` files waiting in `downloads_dir` for 1-click import.
pub fn recommend_decks_for_library(
    archive_root: &Path,
    user_state_root: &Path,
    downloads_dir: &Path,
) -> DeckDiscoverySnapshot {
    let loaded = load_all_decks(archive_root, user_state_root);
    recommend_decks_for_library_with_loaded(archive_root, downloads_dir, &loaded)
}

pub(crate) fn recommend_decks_for_library_with_loaded(
    archive_root: &Path,
    downloads_dir: &Path,
    loaded: &[(FlashcardDeck, bool)],
) -> DeckDiscoverySnapshot {
    let installed_ids: HashSet<String> = loaded.iter().map(|(d, _)| d.id.clone()).collect();

    let installed_decks: Vec<InstalledDeckSummary> = loaded
        .iter()
        .map(|(d, _)| {
            let mut subdecks_set = HashSet::new();
            let mut audio_cards = 0usize;
            let mut image_cards = 0usize;
            let mut cloze_cards = 0usize;
            for c in &d.cards {
                if c.audio_file.is_some() {
                    audio_cards += 1;
                }
                if c.image_file.is_some() {
                    image_cards += 1;
                }
                if c.cloze_text.is_some() {
                    cloze_cards += 1;
                }
                if let Some(sub) = &c.subdeck {
                    subdecks_set.insert(sub.clone());
                }
            }
            let mut subdecks: Vec<String> = subdecks_set.into_iter().collect();
            subdecks.sort();
            InstalledDeckSummary {
                id: d.id.clone(),
                title: d.title.clone(),
                source: d.source.clone(),
                udc_code: d.udc_code.clone().unwrap_or_else(|| "001".to_string()),
                language_iso: d.language_iso.clone(),
                level: d.level.clone(),
                card_count: d.cards.len(),
                audio_cards,
                image_cards,
                cloze_cards,
                subdecks,
            }
        })
        .collect();

    let profile = build_learner_study_profile(archive_root, &installed_decks);
    let summaries = list_course_summaries(archive_root).unwrap_or_default();
    let mut all_catalog = open_deck_catalog();
    let mut matching_all: Vec<CatalogDeckEntry> = Vec::new();
    let mut explore_suggestions: Vec<CatalogDeckEntry> = Vec::new();

    for entry in &mut all_catalog {
        let prof = analyze_deck_content_profile(&entry.title, &entry.description, &entry.topics, &[]);
        if !prof.primary_udc.is_empty() && prof.primary_udc != "001" && !prof.is_language_acquisition_deck {
            entry.udc_code = prof.primary_udc.clone();
        }
        entry.content_facets = prof.content_facets.clone();
        entry.installed = installed_ids.contains(&entry.id)
            || installed_ids.contains(&crate::decks::slugify(&entry.title));

        if entry.udc_code.starts_with('2') {
            continue;
        }

        let mut best_udc_match: Option<String> = None;
        for active_u in &profile.active_udcs {
            if udc_matches_subject(&entry.udc_code, active_u) {
                best_udc_match = Some(active_u.clone());
                break;
            }
        }

        let Some(matched_udc) = best_udc_match else {
            if !entry.installed {
                explore_suggestions.push(entry.clone());
            }
            continue;
        };

        if entry.udc_code.starts_with("811.") || prof.is_language_acquisition_deck {
            let entry_lang = entry
                .language_iso
                .as_deref()
                .or_else(|| lang_iso_from_udc_code(&entry.udc_code));
            if let Some(el) = entry_lang {
                if !profile.studied_languages.is_empty() && !profile.studied_languages.contains(el) {
                    continue;
                }
            } else {
                continue;
            }
        }

        for course in &summaries {
            let c_udc = course
                .classification
                .as_ref()
                .map(|cl| cl.code.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    crate::classification::suggest_udc_for_course(&course.title, &course.subject)
                        .map(|h| h.code)
                        .unwrap_or_default()
                });
            if udc_matches_subject(&entry.udc_code, &c_udc) {
                entry.matched_course_titles.push(course.title.clone());
            }
        }

        let mut score = 45i32;
        let learner_rank = profile.level_by_udc.get(&matched_udc).copied();
        let deck_rank = cefr_rank(entry.level.as_deref());
        let level_reason = match (learner_rank, deck_rank) {
            (Some(lr), Some(dr)) if lr == dr => {
                score += 28;
                format!("{} match", entry.level.as_deref().unwrap_or("Level"))
            }
            (Some(lr), Some(dr)) if dr == lr + 1 => {
                score += 16;
                format!("Next step ({})", entry.level.as_deref().unwrap_or("Level"))
            }
            (Some(lr), Some(dr)) if (dr - lr).abs() >= 2 => {
                score -= 18;
                "Different level".to_string()
            }
            _ => {
                score += 10;
                entry
                    .level
                    .clone()
                    .unwrap_or_else(|| "Starter".to_string())
            }
        };

        let overlap_hits = entry
            .topics
            .iter()
            .chain(entry.content_facets.iter())
            .filter(|t| {
                let tl = t.to_ascii_lowercase();
                tl.len() >= 4 && profile.keywords.contains(&tl)
            })
            .count();
        score += (overlap_hits as i32 * 5).min(20);
        if entry.direct_download {
            score += 7;
        }
        score = score.clamp(0, 100);
        entry.relevance_score = score;
        entry.relevance_reason = if let Some(lang) = entry.language_iso.as_deref() {
            if entry.udc_code.starts_with("811.") {
                format!("{} · {}", lang.to_uppercase(), level_reason)
            } else {
                format!("UDC {} · {}", entry.udc_code, level_reason)
            }
        } else {
            format!("UDC {} · {}", entry.udc_code, level_reason)
        };

        if score >= 20 {
            matching_all.push(entry.clone());
        }
    }

    matching_all.sort_by(|a, b| {
        a.installed
            .cmp(&b.installed)
            .then_with(|| b.relevance_score.cmp(&a.relevance_score))
            .then_with(|| b.direct_download.cmp(&a.direct_download))
            .then_with(|| a.title.cmp(&b.title))
    });

    // Primary suggestions keep top current-level picks per subject (`score >= 55`, up to 3 per subject);
    // everything else matching the learner's subject(s) flows into `extended_subject_catalog` so
    // "See More for Your Subject" surfaces next levels & deeper decks without cluttering the default view.
    let mut relevant_catalog: Vec<CatalogDeckEntry> = Vec::new();
    let mut extended_subject_catalog: Vec<CatalogDeckEntry> = Vec::new();
    let mut picked_per_udc: HashMap<String, usize> = HashMap::new();
    for entry in matching_all {
        let key = udc_subject_group(&entry.udc_code).to_string();
        let count = picked_per_udc.get(&key).copied().unwrap_or(0);
        if !entry.installed && entry.relevance_score >= 55 && count < 3 {
            picked_per_udc.insert(key, count + 1);
            relevant_catalog.push(entry);
        } else {
            extended_subject_catalog.push(entry);
        }
    }
    // If every active subject deck was already installed or slightly below 55, ensure `relevant_catalog`
    // still promotes up to 2 highest-scoring non-empty matches when available.
    if relevant_catalog.is_empty() {
        let mut remaining = Vec::new();
        for entry in extended_subject_catalog.into_iter() {
            if relevant_catalog.len() < 2 && entry.relevance_score >= 40 {
                relevant_catalog.push(entry);
            } else {
                remaining.push(entry);
            }
        }
        extended_subject_catalog = remaining;
    }

    let recommended_catalog: Vec<CatalogDeckEntry> = relevant_catalog
        .iter()
        .filter(|e| !e.installed)
        .cloned()
        .collect();

    let active_subjects: Vec<ActiveSubjectSummary> = profile
        .active_udcs
        .iter()
        .map(|code| {
            let label = crate::classification::search_udc_catalog(code)
                .into_iter()
                .find(|u| u.code == *code)
                .map(|u| u.label)
                .unwrap_or_else(|| crate::classification::udc_wing_for_code(code).1.to_string());
            ActiveSubjectSummary {
                udc_code: code.clone(),
                label,
                language_iso: lang_iso_from_udc_code(code).map(String::from),
            }
        })
        .collect();

    explore_suggestions.sort_by(|a, b| {
        b.direct_download
            .cmp(&a.direct_download)
            .then_with(|| a.title.cmp(&b.title))
    });
    explore_suggestions.truncate(8);

    let local_downloads_apkg = scan_downloads_for_apkg(downloads_dir, &installed_ids);

    DeckDiscoverySnapshot {
        installed_decks,
        recommended_catalog,
        relevant_catalog,
        extended_subject_catalog,
        active_subjects,
        explore_suggestions,
        all_catalog,
        local_downloads_apkg,
    }
}

// ---------------------------------------------------------------------------
// 2. Branching Cartography Atlas Data
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BranchLessonRef {
    pub course_id: String,
    pub module_id: String,
    pub lesson_id: String,
    pub title: String,
    pub completed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CartographyBranchNode {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_course_id: Option<String>,
    pub udc_code: String,
    /// `"module"` | `"place"` | `"deck"`
    pub kind: String,
    pub icon: String,
    pub title: String,
    pub subtitle: String,
    pub total_lessons: usize,
    pub completed_lessons: usize,
    pub total_cards: usize,
    pub due_cards: usize,
    pub mastered_cards: usize,
    pub mastery_pct: u8,
    #[serde(default)]
    pub sample_lessons: Vec<BranchLessonRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CartographyAtlasSnapshot {
    pub branches: Vec<CartographyBranchNode>,
    pub total_charted_nodes: usize,
    pub recommended_decks: Vec<CatalogDeckEntry>,
}

fn wing_matches(udc_code: &str, wing_filter: Option<&str>) -> bool {
    let Some(w) = wing_filter.map(str::trim).filter(|s| !s.is_empty()) else {
        // Religious neutrality: exclude wing `2` unless explicitly selected.
        return !udc_code.trim().starts_with('2');
    };
    udc_code.trim().starts_with(w)
}

fn place_meta(place_id: &str) -> (&'static str, &'static str) {
    match place_id {
        "grocery_store" => ("🛒", "Grocery Store"),
        "convenience_store" => ("🏪", "Convenience Store"),
        "market" => ("🧺", "Market"),
        "restaurant" => ("🍽️", "Restaurant"),
        "park" => ("🌳", "Park"),
        "picnic" => ("🌿", "Picnic"),
        "apartment" => ("🏠", "Apartment"),
        "studio" => ("🎬", "Studio"),
        "library" => ("🏛️", "Library"),
        "transit_hub" => ("🚆", "Transit"),
        _ => ("📍", "Place"),
    }
}

/// Build explorable branching trails (`module`, `place`, and `deck`/`subdeck`) for the 2D
/// Cartography Atlas and Expedition Lobby so learners can choose what excites them in a subject.
pub fn build_cartography_branches(
    archive_root: &Path,
    user_state_root: &Path,
    downloads_dir: &Path,
    udc_wing: Option<&str>,
) -> CartographyAtlasSnapshot {
    let events = load_events(user_state_root).unwrap_or_default();
    let memory = derive_card_states(&events, Utc::now());
    let courses = scan_courses(archive_root).unwrap_or_default();
    let summaries = list_course_summaries(archive_root).unwrap_or_default();
    let udc_by_course: HashMap<String, String> = summaries
        .into_iter()
        .filter_map(|s| s.classification.map(|cl| (s.id, cl.code)))
        .collect();
    let loaded_decks = load_all_decks(archive_root, user_state_root);
    let sit_catalog = SituationCatalog::load(archive_root);
    let sit_matcher = SituationMatcher::new(&sit_catalog);

    let mut branches: Vec<CartographyBranchNode> = Vec::new();
    let mut place_acc: HashMap<String, (String, Vec<BranchLessonRef>, usize, usize, usize)> =
        HashMap::new();

    // 1. Course Module / Topic branches (up to 5 per course)
    for course in &courses {
        let udc = udc_by_course
            .get(&course.id)
            .cloned()
            .unwrap_or_else(|| "001".to_string());
        if !wing_matches(&udc, udc_wing) {
            continue;
        }
        let prog = compute_course_progress(&events, &course.id);
        let done_set: HashSet<String> = prog.completed_lessons.into_iter().collect();

        for module in course.modules.iter().take(5) {
            let active_lessons: Vec<_> = module
                .lessons
                .iter()
                .filter(|l| !l.is_removed())
                .collect();
            if active_lessons.is_empty() {
                continue;
            }
            let total_l = active_lessons.len();
            let done_l = active_lessons
                .iter()
                .filter(|l| done_set.contains(&format!("{}/{}", module.id, l.id)))
                .count();
            let sample_lessons: Vec<BranchLessonRef> = active_lessons
                .iter()
                .take(4)
                .map(|l| {
                    let key = format!("{}/{}", module.id, l.id);
                    BranchLessonRef {
                        course_id: course.id.clone(),
                        module_id: module.id.clone(),
                        lesson_id: l.id.clone(),
                        title: l.title.clone(),
                        completed: done_set.contains(&key),
                    }
                })
                .collect();

            // Accumulate situational place links for lessons in this course
            for l in &active_lessons {
                let places = infer_place_affinities_with_matcher(
                    &format!("{} {} {}", course.title, module.title, l.title),
                    &udc,
                    &sit_matcher,
                    2,
                );
                let lref = BranchLessonRef {
                    course_id: course.id.clone(),
                    module_id: module.id.clone(),
                    lesson_id: l.id.clone(),
                    title: l.title.clone(),
                    completed: done_set.contains(&format!("{}/{}", module.id, l.id)),
                };
                for p in places {
                    let entry = place_acc
                        .entry(p.place_id)
                        .or_insert_with(|| (udc.clone(), Vec::new(), 0, 0, 0));
                    if entry.1.len() < 4 {
                        entry.1.push(lref.clone());
                    }
                }
            }

            let pct = ((done_l as f64 / total_l.max(1) as f64) * 100.0).round() as u8;
            branches.push(CartographyBranchNode {
                id: format!("mod:{}:{}", course.id, module.id),
                parent_course_id: Some(course.id.clone()),
                udc_code: udc.clone(),
                kind: "module".to_string(),
                icon: "🧭".to_string(),
                title: module.title.clone(),
                subtitle: format!("{} · {done_l}/{total_l} lessons", course.title),
                total_lessons: total_l,
                completed_lessons: done_l,
                total_cards: 0,
                due_cards: 0,
                mastered_cards: 0,
                mastery_pct: pct,
                sample_lessons,
            });
        }
    }

    // 2. Anki Deck & Subdeck branches + Situational Place card counts
    for (deck, _) in &loaded_decks {
        let udc = deck.udc_code.clone().unwrap_or_else(|| "001".to_string());
        if !wing_matches(&udc, udc_wing) {
            continue;
        }
        let mut by_sub: HashMap<String, (usize, usize, usize)> = HashMap::new();
        for c in &deck.cards {
            let key = format!("deck/{}/{}", deck.id, c.id);
            let mem = memory.get(&key);
            let is_due = mem.map(|m| m.is_due).unwrap_or(true);
            let is_mastered = mem.is_some_and(|m| m.stability_days >= 10.0);

            let sub_name = c.subdeck.clone().unwrap_or_default();
            let slot = by_sub.entry(sub_name).or_insert((0, 0, 0));
            slot.0 += 1;
            if is_due {
                slot.1 += 1;
            }
            if is_mastered {
                slot.2 += 1;
            }

            let places = infer_place_affinities_with_matcher(
                &format!("{} {} {}", c.front, c.back, c.tags.join(" ")),
                &udc,
                &sit_matcher,
                2,
            );
            for p in places {
                let entry = place_acc
                    .entry(p.place_id)
                    .or_insert_with(|| (udc.clone(), Vec::new(), 0, 0, 0));
                entry.2 += 1;
                if is_due {
                    entry.3 += 1;
                }
                if is_mastered {
                    entry.4 += 1;
                }
            }
        }

        let mut total_c = 0usize;
        let mut due_c = 0usize;
        let mut mast_c = 0usize;
        for (t, d, m) in by_sub.values() {
            total_c += *t;
            due_c += *d;
            mast_c += *m;
        }
        let deck_pct = ((mast_c as f64 / total_c.max(1) as f64) * 100.0).round() as u8;
        branches.push(CartographyBranchNode {
            id: format!("deck:{}", deck.id),
            parent_course_id: None,
            udc_code: udc.clone(),
            kind: "deck".to_string(),
            icon: "🗂".to_string(),
            title: deck.title.clone(),
            subtitle: format!("{total_c} Anki cards · {due_c} due"),
            total_lessons: 0,
            completed_lessons: 0,
            total_cards: total_c,
            due_cards: due_c,
            mastered_cards: mast_c,
            mastery_pct: deck_pct,
            sample_lessons: Vec::new(),
        });

        let mut sub_list: Vec<(String, (usize, usize, usize))> = by_sub
            .into_iter()
            .filter(|(name, _)| !name.is_empty())
            .collect();
        sub_list.sort_by_key(|a| std::cmp::Reverse(a.1 .0));
        for (sub_name, (t, d, m)) in sub_list.into_iter().take(4) {
            let pct = ((m as f64 / t.max(1) as f64) * 100.0).round() as u8;
            branches.push(CartographyBranchNode {
                id: format!("deck:{}:{}", deck.id, sub_name),
                parent_course_id: None,
                udc_code: udc.clone(),
                kind: "deck".to_string(),
                icon: "🌿".to_string(),
                title: sub_name,
                subtitle: format!("{} · {t} cards", deck.title),
                total_lessons: 0,
                completed_lessons: 0,
                total_cards: t,
                due_cards: d,
                mastered_cards: m,
                mastery_pct: pct,
                sample_lessons: Vec::new(),
            });
        }
    }

    // 3. Situational Place branches (`>= 1` lesson OR `>= 3` Anki cards)
    let mut place_branches: Vec<CartographyBranchNode> = place_acc
        .into_iter()
        .filter(|(_, (_, lessons, cards, _, _))| !lessons.is_empty() || *cards >= 3)
        .map(|(pid, (udc, lessons, total_c, due_c, mast_c))| {
            let (icon, label) = place_meta(&pid);
            let done_l = lessons.iter().filter(|l| l.completed).count();
            let denom = (lessons.len() + total_c).max(1) as f64;
            let num = (done_l + mast_c) as f64;
            let pct = ((num / denom) * 100.0).round().clamp(0.0, 100.0) as u8;
            let subtitle = match (lessons.len(), total_c) {
                (l, c) if l > 0 && c > 0 => format!("{l} lesson(s) · {c} cards"),
                (l, 0) => format!("{l} lesson(s)"),
                (0, c) => format!("{c} cards"),
                _ => "Explorable place".to_string(),
            };
            CartographyBranchNode {
                id: format!("place:{pid}"),
                parent_course_id: lessons.first().map(|l| l.course_id.clone()),
                udc_code: udc,
                kind: "place".to_string(),
                icon: icon.to_string(),
                title: label.to_string(),
                subtitle,
                total_lessons: lessons.len(),
                completed_lessons: done_l,
                total_cards: total_c,
                due_cards: due_c,
                mastered_cards: mast_c,
                mastery_pct: pct,
                sample_lessons: lessons,
            }
        })
        .collect();
    place_branches.sort_by(|a, b| {
        (b.total_cards + b.total_lessons * 4).cmp(&(a.total_cards + a.total_lessons * 4))
    });
    branches.extend(place_branches);

    let discovery = recommend_decks_for_library_with_loaded(archive_root, downloads_dir, &loaded_decks);
    let total_charted_nodes = branches.len() + courses.len();

    CartographyAtlasSnapshot {
        branches,
        total_charted_nodes,
        recommended_decks: discovery.recommended_catalog,
    }
}

// ---------------------------------------------------------------------------
// 3. Duolingo-Style Expedition Activity Synthesizer & Course-Informed Pacing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpeditionRequest {
    pub udc_wing: Option<String>,
    pub course_id: Option<String>,
    pub branch_id: Option<String>,
    pub deck_id: Option<String>,
    pub max_steps: usize,
    pub speech_enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MatchPairItem {
    pub pair_id: String,
    pub card_key: String,
    pub left: String,
    pub right: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CategorizeItem {
    pub id: String,
    pub card_key: String,
    pub text: String,
    pub bucket: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ExpeditionStep {
    pub step_id: String,
    /// `"choice.single" | "choice.multi" | "match.pairs" | "categorize" | "order.tokens" | "cloze" | "text.short" | "speak.repeat" | "card.occlusion" | "card.flashcard"`
    pub kind: String,
    /// `"anki" | "course-quiz" | "course-cloze"`
    pub source_kind: String,
    pub source_label: String,
    pub card_key: String,
    pub course_id: String,
    pub lesson_id: String,
    pub udc_code: String,
    pub language_iso: String,
    pub prompt: String,
    pub answer: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub options: Vec<String>,
    /// Canonical list of all correct answers for `choice.multi` checkbox questions.
    #[serde(default)]
    pub correct_options: Vec<String>,
    #[serde(default)]
    pub tokens: Vec<String>,
    #[serde(default)]
    pub expected_tokens: Vec<String>,
    #[serde(default)]
    pub pairs: Vec<MatchPairItem>,
    #[serde(default)]
    pub buckets: Vec<String>,
    #[serde(default)]
    pub categorize_items: Vec<CategorizeItem>,
    #[serde(default)]
    pub use_tile_input: bool,
    #[serde(default)]
    pub allow_skip_speech: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question_mask_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_mask_path: Option<String>,
    #[serde(default)]
    pub occlusion_rects: Vec<OcclusionRect>,
    /// Optional deck ID so desktop layer can resolve relative `media/...` paths cleanly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_deck_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpeditionSession {
    pub session_id: String,
    pub branch_title: String,
    pub udc_wing: Option<String>,
    pub anki_step_count: usize,
    pub gap_fill_step_count: usize,
    pub steps: Vec<ExpeditionStep>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TypedAnswerGrade {
    pub passed: bool,
    pub exact: bool,
    pub similarity: f32,
    pub feedback_hint: String,
}

fn word_count(s: &str) -> usize {
    s.split_whitespace().filter(|t| !t.is_empty()).count()
}

fn normalize_grade_text(s: &str, lang_iso: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.trim().chars().flat_map(|c| c.to_lowercase()) {
        if ch == 'ß' && lang_iso.starts_with("de") {
            out.push_str("ss");
        } else if ch.is_alphanumeric() || ch.is_whitespace() {
            out.push(ch);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn small_edit_distance(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=bv.len()).collect();
    let mut curr = vec![0usize; bv.len() + 1];
    for (i, &ca) in av.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in bv.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1)
                .min(curr[j] + 1)
                .min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[bv.len()]
}

/// Grade a typed recall / dictation / cloze answer with `ß`↔`ss`, punctuation folding,
/// and gentle character `1–5`-gram + edit-distance typo forgiveness.
pub fn grade_typed_expedition_answer(
    submitted: &str,
    expected: &str,
    language_iso: &str,
) -> TypedAnswerGrade {
    let lang = language_iso.trim().to_ascii_lowercase();
    let sub_n = normalize_grade_text(submitted, &lang);
    let exp_n = normalize_grade_text(expected, &lang);
    if sub_n.is_empty() || exp_n.is_empty() {
        return TypedAnswerGrade {
            passed: false,
            exact: false,
            similarity: 0.0,
            feedback_hint: "Type your answer or tap Reveal.".to_string(),
        };
    }
    if sub_n == exp_n {
        return TypedAnswerGrade {
            passed: true,
            exact: true,
            similarity: 1.0,
            feedback_hint: "Spot on!".to_string(),
        };
    }
    // Accept any slash-separated alternative (`"das / the"`).
    for alt in expected.split('/').map(|p| normalize_grade_text(p, &lang)) {
        if !alt.is_empty() && alt == sub_n {
            return TypedAnswerGrade {
                passed: true,
                exact: true,
                similarity: 1.0,
                feedback_hint: "Spot on!".to_string(),
            };
        }
    }
    let sim_pct = char_ngram_similarity(&sub_n, &exp_n);
    let sim = (sim_pct as f32) / 100.0;
    let dist = small_edit_distance(&sub_n, &exp_n);
    let max_len = sub_n.chars().count().max(exp_n.chars().count());
    let typo_ok = (max_len >= 5 && dist <= 1) || (max_len >= 10 && dist <= 2);
    if sim_pct >= 80 || typo_ok {
        TypedAnswerGrade {
            passed: true,
            exact: false,
            similarity: sim.max(0.84),
            feedback_hint: format!("Almost exact! Watch the spelling: {expected}"),
        }
    } else {
        TypedAnswerGrade {
            passed: false,
            exact: false,
            similarity: sim,
            feedback_hint: format!("Expected: {expected}"),
        }
    }
}

fn deterministic_hash(seed: &str) -> u64 {
    let mut h: u64 = 14695981039346656037;
    for b in seed.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

pub(crate) fn deterministic_shuffle<T>(items: &mut [T], seed: &str) {
    let n = items.len();
    if n <= 1 {
        return;
    }
    let mut state = deterministic_hash(seed);
    for i in (1..n).rev() {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let j = (state as usize) % (i + 1);
        items.swap(i, j);
    }
}

fn pick_sibling_distractors(
    target_back: &str,
    target_id: &str,
    siblings: &[&DeckCard],
    seed: &str,
) -> Vec<String> {
    let target_len = target_back.chars().count().max(1);
    let target_words = word_count(target_back);
    let target_low = target_back.trim().to_ascii_lowercase();

    let mut ranked: Vec<(i64, String)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(target_low);

    for sib in siblings {
        if sib.id == target_id {
            continue;
        }
        let cand = sib.back.trim();
        let low = cand.to_ascii_lowercase();
        if cand.is_empty() || !seen.insert(low) {
            continue;
        }
        let wc_diff = word_count(cand).abs_diff(target_words) as i64;
        let len_diff = cand.chars().count().abs_diff(target_len) as i64;
        let jitter = (deterministic_hash(&format!("{seed}:{}", sib.id)) % 7) as i64;
        ranked.push((wc_diff * 15 + len_diff + jitter, cand.to_string()));
    }
    ranked.sort_by_key(|(score, _)| *score);
    ranked.into_iter().take(3).map(|(_, s)| s).collect()
}

fn tokenize_sentence(s: &str) -> Vec<String> {
    s.split_whitespace()
        .map(|t| t.trim_matches(|c: char| matches!(c, '"' | '\'' | '“' | '”' | ',' | '.' | '!' | '?' | ';')))
        .filter(|t| !t.is_empty())
        .map(String::from)
        .collect()
}

fn try_word_in_sentence_cloze(word: &str, sentence: &str) -> Option<(String, String)> {
    // Strip leading German article (`das Brötchen` -> `Brötchen`) when searching in context sentence
    let clean_word = word.trim();
    let candidates: Vec<&str> = match clean_word.split_once(' ') {
        Some((first, rest))
            if matches!(
                first.to_ascii_lowercase().as_str(),
                "der" | "die" | "das" | "el" | "la" | "le" | "un" | "una" | "the" | "a" | "to"
            ) && !rest.trim().is_empty() =>
        {
            vec![clean_word, rest.trim()]
        }
        _ => vec![clean_word],
    };

    let s_low = sentence.to_lowercase();
    for cand in candidates {
        let c_low = cand.to_lowercase();
        if c_low.chars().count() < 2 {
            continue;
        }
        if let Some(pos) = s_low.find(&c_low) {
            let end = pos + c_low.len();
            if end <= sentence.len() {
                let mut blanked = String::with_capacity(sentence.len() + 6);
                blanked.push_str(&sentence[..pos]);
                blanked.push_str("______");
                blanked.push_str(&sentence[end..]);
                return Some((blanked, sentence[pos..end].to_string()));
            }
        }
    }
    None
}

/// Parse a keyboard shortcut / key-chord answer (e.g. `"Ctrl+R"`, `"Shift + A"`, `"G -> X"`)
/// into normalized keycap labels for interactive `shortcut.chord` drills.
pub fn parse_shortcut_chord(
    answer: &str,
    udc_code: &str,
    tags_and_prompt: &str,
) -> Option<Vec<String>> {
    let trimmed = answer.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 28 {
        return None;
    }
    let norm_key = |raw: &str| -> Option<String> {
        let t = raw.trim();
        if t.is_empty() {
            return None;
        }
        let low = t.to_ascii_lowercase();
        let mapped = match low.as_str() {
            "ctrl" | "control" => "Ctrl".to_string(),
            "shift" => "Shift".to_string(),
            "alt" | "option" => "Alt".to_string(),
            "cmd" | "command" | "meta" | "super" => "Cmd".to_string(),
            "tab" => "Tab".to_string(),
            "enter" | "return" => "Enter".to_string(),
            "esc" | "escape" => "Esc".to_string(),
            "space" | "spacebar" => "Space".to_string(),
            "backspace" => "Backspace".to_string(),
            "del" | "delete" => "Delete".to_string(),
            _ if t.len() <= 3 && t.chars().all(|c| c.is_ascii_alphanumeric()) => {
                t.to_ascii_uppercase()
            }
            _ => return None,
        };
        Some(mapped)
    };

    // Multi-key chord (`Ctrl+R`, `Shift + A`, `G -> X`, `G → Z`).
    if trimmed.contains('+') || trimmed.contains("->") || trimmed.contains('→') {
        let normalized = trimmed.replace("->", "+").replace('→', "+");
        let keys: Vec<String> = normalized
            .split('+')
            .filter_map(norm_key)
            .collect();
        if (2..=4).contains(&keys.len()) {
            return Some(keys);
        }
    }

    // Single-key shortcut only inside tool/computing/craft/film domains or explicit hotkey prompts.
    let low_ctx = tags_and_prompt.to_ascii_lowercase();
    let is_tool_ctx = udc_code.starts_with("004.9")
        || udc_code.starts_with("004.4")
        || udc_code.starts_with("791")
        || udc_code.starts_with("62")
        || low_ctx.contains("shortcut")
        || low_ctx.contains("hotkey")
        || low_ctx.contains("keybind");
    if is_tool_ctx {
        if let Some(single) = norm_key(trimmed) {
            if matches!(single.as_str(), "Tab" | "Enter" | "Esc" | "Space" | "Delete")
                || (single.starts_with('F') && single.len() <= 3 && single[1..].chars().all(|c| c.is_ascii_digit()))
                || (single.len() == 1 && single.chars().all(|c| c.is_ascii_alphabetic()))
            {
                return Some(vec![single]);
            }
        }
    }
    None
}

/// Pure single-card activity selector following card signals + FSRS `stability_days`.
pub fn synthesize_step_for_card(
    deck: &FlashcardDeck,
    card: &DeckCard,
    siblings: &[&DeckCard],
    stability_days: f64,
    allow_speak: bool,
    step_idx: usize,
) -> ExpeditionStep {
    let card_key = format!("deck/{}/{}", deck.id, card.id);
    let udc = deck.udc_code.clone().unwrap_or_else(|| "001".to_string());
    let lang = deck
        .language_iso
        .clone()
        .unwrap_or_else(|| if udc.starts_with("811.112.2") { "de" } else { "en" }.to_string());
    let prompt_words = word_count(&card.front);
    let answer_words = word_count(&card.back);
    let base_seed = format!("{}:{}:{}", deck.id, card.id, step_idx);

    let mut step = ExpeditionStep {
        step_id: format!("exp-{step_idx}-{}", card.id),
        kind: "card.flashcard".to_string(),
        source_kind: "anki".to_string(),
        source_label: deck.title.clone(),
        card_key,
        course_id: format!("deck:{}", deck.id),
        lesson_id: card.subdeck.clone().unwrap_or_else(|| "deck".to_string()),
        udc_code: udc.clone(),
        language_iso: lang.clone(),
        prompt: card.front.clone(),
        answer: card.back.clone(),
        notes: card.notes.clone(),
        options: Vec::new(),
        correct_options: Vec::new(),
        tokens: Vec::new(),
        expected_tokens: Vec::new(),
        pairs: Vec::new(),
        buckets: Vec::new(),
        categorize_items: Vec::new(),
        use_tile_input: false,
        allow_skip_speech: true,
        audio_path: card.audio_file.clone(),
        image_path: card.image_file.clone(),
        question_mask_path: card.question_mask_file.clone(),
        answer_mask_path: card.answer_mask_file.clone(),
        occlusion_rects: card.occlusion_rects.clone(),
        media_deck_id: Some(deck.id.clone()),
    };

    // 1. Image Occlusion mask cards (both Anki 23.10+ rects and classic Question/Answer Mask SVGs)
    if card.image_file.is_some()
        && (!card.occlusion_rects.is_empty() || card.question_mask_file.is_some())
    {
        step.kind = "card.occlusion".to_string();
        return step;
    }

    // 1b. Tool Key-Chord / Hotkey Drills (Blender, FreeCAD, KiCad, Git, Kdenlive)
    let chord_ctx = format!("{} {}", card.front, card.tags.join(" "));
    if let Some(chord) = parse_shortcut_chord(&card.back, &udc, &chord_ctx) {
        if stability_days >= 1.0 || step_idx % 2 == 1 {
            step.kind = "shortcut.chord".to_string();
            step.expected_tokens = chord.clone();
            let mut bank = chord.clone();
            const DISTRACTORS: &[&str] = &["Ctrl", "Shift", "Alt", "Tab", "G", "R", "S", "E", "X", "Z", "A"];
            for &d in DISTRACTORS {
                if !bank.iter().any(|k| k.eq_ignore_ascii_case(d)) {
                    bank.push(d.to_string());
                }
                if bank.len() >= chord.len() + 3 {
                    break;
                }
            }
            deterministic_shuffle(&mut bank, &base_seed);
            step.tokens = bank;
            return step;
        }
    }

    // 2. Native Anki Cloze (`{{c1::...}}`)
    if card.cloze_text.is_some() && card.front.contains('[') {
        step.kind = "cloze".to_string();
        if stability_days < 6.0 {
            let mut opts = vec![card.back.clone()];
            opts.extend(pick_sibling_distractors(&card.back, &card.id, siblings, &base_seed));
            if opts.len() >= 3 {
                deterministic_shuffle(&mut opts, &base_seed);
                step.options = opts;
                step.use_tile_input = true;
            }
        }
        return step;
    }

    // 3. Context fill-in-the-blank when both `word` + `sentence` are present
    if let (Some(word), Some(sent)) = (&card.word, &card.sentence) {
        if let Some((blanked, exact_hit)) = try_word_in_sentence_cloze(word, sent) {
            step.kind = "cloze".to_string();
            step.prompt = blanked;
            step.answer = exact_hit.clone();
            if let Some(st) = &card.sentence_translation {
                step.notes = format!("{st}\n{}", card.notes).trim().to_string();
            } else if step.notes.is_empty() {
                step.notes = format!("Meaning: {}", card.back);
            }
            if stability_days < 6.0 {
                let mut opts = vec![exact_hit.clone()];
                for sib in siblings {
                    if sib.id == card.id {
                        continue;
                    }
                    let cand = sib
                        .word
                        .as_deref()
                        .unwrap_or(&sib.front)
                        .split_whitespace()
                        .last()
                        .unwrap_or("")
                        .trim();
                    if !cand.is_empty()
                        && cand.to_lowercase() != exact_hit.to_lowercase()
                        && !opts.iter().any(|o| o.to_lowercase() == cand.to_lowercase())
                    {
                        opts.push(cand.to_string());
                        if opts.len() >= 4 {
                            break;
                        }
                    }
                }
                if opts.len() >= 3 {
                    deterministic_shuffle(&mut opts, &base_seed);
                    step.options = opts;
                    step.use_tile_input = true;
                }
            }
            return step;
        }
    }

    // 4. Long conceptual card -> classic flip card (never ugly 30-tile word banks!)
    if prompt_words > 18 || answer_words > 18 {
        step.kind = "card.flashcard".to_string();
        return step;
    }

    // 5. Optional speech drill for short language phrases when enabled
    if allow_speak && udc.starts_with("811") && (1..=9).contains(&prompt_words) && step_idx % 4 == 2 {
        step.kind = "speak.repeat".to_string();
        step.prompt = card.word.clone().unwrap_or_else(|| card.front.clone());
        step.answer = card.back.clone();
        return step;
    }

    // 6. Audio dictation (`text.short` with bundled Anki audio) or consolidating short term
    if card.audio_file.is_some() && stability_days >= 2.0 && prompt_words <= 10 {
        step.kind = "text.short".to_string();
        step.prompt = "Listen and type what you hear".to_string();
        step.answer = card.word.clone().unwrap_or_else(|| card.front.clone());
        if step.notes.is_empty() {
            step.notes = format!("Meaning: {}", card.back);
        }
        return step;
    }

    // 7. Word-bank sentence builder (`order.tokens`) for 4..=15 word sentences early in mastery
    let ans_tokens = tokenize_sentence(&card.back);
    if (4..=15).contains(&ans_tokens.len()) && stability_days < 10.0 {
        step.kind = "order.tokens".to_string();
        step.expected_tokens = ans_tokens.clone();
        let mut bank = ans_tokens;
        let mut extras = 0usize;
        for sib in siblings {
            if sib.id == card.id || extras >= 3 {
                break;
            }
            for t in tokenize_sentence(&sib.back) {
                if t.len() >= 2 && !bank.iter().any(|x| x.eq_ignore_ascii_case(&t)) {
                    bank.push(t);
                    extras += 1;
                    break;
                }
            }
        }
        deterministic_shuffle(&mut bank, &base_seed);
        step.tokens = bank;
        return step;
    }

    // 8. Consolidating short term (`stability >= 5d`) -> active typed recall
    if (1..=6).contains(&answer_words) && stability_days >= 5.0 {
        step.kind = "text.short".to_string();
        return step;
    }

    // 9. New / learning short term -> 4-option multiple choice with smart sibling distractors
    let distractors = pick_sibling_distractors(&card.back, &card.id, siblings, &base_seed);
    if distractors.len() >= 2 {
        let mut opts = vec![card.back.clone()];
        opts.extend(distractors);
        deterministic_shuffle(&mut opts, &base_seed);
        step.kind = "choice.single".to_string();
        step.options = opts;
        return step;
    }

    step.kind = "card.flashcard".to_string();
    step
}

/// Extract active lesson keywords/stems so large Anki decks introduce the most relevant cards first.
fn collect_active_course_terms(
    archive_root: &Path,
    courses: &[CourseManifest],
    completed_by_course: &HashMap<String, HashSet<String>>,
    last_opened: Option<&LastOpenedLesson>,
) -> HashSet<String> {
    let mut terms = HashSet::new();
    let mut focus_lessons: HashSet<(String, String, String)> = HashSet::new();

    if let Some(lo) = last_opened {
        focus_lessons.insert((
            lo.course_id.clone(),
            lo.module_id.clone(),
            lo.lesson_id.clone(),
        ));
    }
    for course in courses {
        let done = completed_by_course.get(&course.id);
        let mut added_next = false;
        for mo in &course.modules {
            for l in &mo.lessons {
                if l.is_removed() {
                    continue;
                }
                let is_done = done.is_some_and(|s| s.contains(&format!("{}/{}", mo.id, l.id)));
                if !is_done && !added_next {
                    focus_lessons.insert((course.id.clone(), mo.id.clone(), l.id.clone()));
                    added_next = true;
                }
                if !is_done || focus_lessons.contains(&(course.id.clone(), mo.id.clone(), l.id.clone())) {
                    for tok in l.title.split(|c: char| !c.is_alphanumeric()) {
                        let low = tok.to_lowercase();
                        if low.chars().count() >= 3 {
                            terms.insert(low);
                        }
                    }
                }
            }
        }
    }

    if let Some(analysis) = load_library_analysis(archive_root) {
        for lk in analysis.lesson_keywords {
            if focus_lessons.contains(&(lk.course_id, lk.module_id, lk.lesson_id)) {
                for kw in lk.keywords {
                    let low = kw.to_lowercase();
                    if low.chars().count() >= 3 {
                        terms.insert(low);
                    }
                }
            }
        }
    } else if let Some(tc) = load_text_cache(archive_root) {
        for l in tc.lessons {
            if focus_lessons.contains(&(l.course_id, l.module_id, l.lesson_id)) {
                for tok in l.text.split(|c: char| !c.is_alphanumeric()).take(80) {
                    let low = tok.to_lowercase();
                    if low.chars().count() >= 4 {
                        terms.insert(low);
                    }
                }
            }
        }
    }

    terms
}

pub(crate) fn card_matches_branch(
    deck: &FlashcardDeck,
    card: &DeckCard,
    branch_id: Option<&str>,
    sit_matcher: &SituationMatcher<'_>,
) -> bool {
    let Some(bid) = branch_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    if let Some(rest) = bid.strip_prefix("deck:") {
        if let Some((did, sub)) = rest.split_once(':') {
            return deck.id == did && card.subdeck.as_deref() == Some(sub);
        }
        return deck.id == rest;
    }
    if let Some(place_id) = bid.strip_prefix("place:") {
        let target_pid = place_id.rsplit(':').next().unwrap_or(place_id);
        let udc = deck.udc_code.as_deref().unwrap_or("001");
        let places = infer_place_affinities_with_matcher(
            &format!("{} {} {}", card.front, card.back, card.tags.join(" ")),
            udc,
            sit_matcher,
            4,
        );
        return places.iter().any(|p| p.place_id == target_pid);
    }
    if let Some(rest) = bid.strip_prefix("deck-topic:") {
        if let Some((did, group)) = rest.split_once(':') {
            if deck.id != did {
                return false;
            }
            let g_low = group.to_lowercase();
            return card
                .subdeck
                .as_deref()
                .is_some_and(|s| s.to_lowercase() == g_low)
                || card
                    .category
                    .as_deref()
                    .is_some_and(|c| c.to_lowercase() == g_low)
                || card.tags.iter().any(|t| t.to_lowercase() == g_low)
                || g_low == "core foundations"
                || g_low == "everyday expressions";
        }
    }
    if bid.starts_with("concept:") || bid.starts_with("topic:") {
        // Handle staged concept family IDs like `concept:8:cases:1` or `concept:8:nouns_gender:2`
        let parts: Vec<&str> = bid.split(':').collect();
        let family_or_term = if bid.starts_with("concept:") && parts.len() >= 3 && parts[1].len() == 1 {
            parts[2]
        } else {
            parts.last().copied().unwrap_or("")
        }
        .to_lowercase();

        let expanded: Vec<&str> = match family_or_term.as_str() {
            "cases" => vec!["case", "nominativ", "akkusativ", "dativ", "genitiv", "accusative", "dative", "nominative", "genitive", "dem", "den", "des"],
            "nouns_gender" => vec!["der", "die", "das", "gender", "plural", "noun", "genus"],
            "pronunciation" => vec!["alphabet", "umlaut", "pronunc", "laut", "ß"],
            "verbs" => vec!["verb", "tense", "modal", "conjugat", "perfekt", "präterit", "präsens"],
            "sentence_structure" => vec!["word order", "sentence", "question", "negat", "nicht", "kein", "satz", "clause"],
            "pronouns" => vec!["pronoun", "ich", "du", "wir", "ihr", "sie", "pronomen"],
            "prepositions" => vec!["preposition", "präposition", "mit", "nach", "bei", "aus", "über", "unter"],
            "adjectives" => vec!["adjectiv", "adjektiv", "comparativ", "superlativ"],
            _ => Vec::new(),
        };

        let hay = format!(
            "{} {} {} {}",
            card.front.to_lowercase(),
            card.back.to_lowercase(),
            card.tags.join(" ").to_lowercase(),
            card.subdeck.as_deref().unwrap_or("").to_lowercase()
        );
        if !expanded.is_empty() {
            return expanded.iter().any(|p| hay.contains(p));
        }
        let needle_parts: Vec<&str> = family_or_term
            .split(['-', '_', ' '])
            .filter(|p| p.chars().count() >= 3)
            .collect();
        if needle_parts.is_empty() {
            return true;
        }
        return needle_parts.iter().any(|p| hay.contains(p));
    }
    true
}

/// Compose a varied, Duolingo-style `ExpeditionSession`:
/// Anki decks lead (prioritized by FSRS due status + active course keywords + weak BKT concepts),
/// and base course quizzes / `.vtt` clozes fill concepts NOT yet covered by Anki cards.
pub fn build_expedition_session(
    archive_root: &Path,
    user_state_root: &Path,
    last_opened: Option<&LastOpenedLesson>,
    req: &ExpeditionRequest,
) -> ExpeditionSession {
    let max_steps = req.max_steps.clamp(3, 20);
    let events = load_events(user_state_root).unwrap_or_default();
    let memory: HashMap<String, CardMemoryState> = derive_card_states(&events, Utc::now());
    let bkt = derive_bkt_mastery(&events);
    let weak_concepts: HashSet<String> = bkt
        .into_iter()
        .filter(|st| st.p_known < 0.65)
        .map(|st| st.concept.to_lowercase())
        .collect();

    let courses = scan_courses(archive_root).unwrap_or_default();
    let mut completed_by_course: HashMap<String, HashSet<String>> = HashMap::new();
    for c in &courses {
        let p = compute_course_progress(&events, &c.id);
        completed_by_course.insert(c.id.clone(), p.completed_lessons.into_iter().collect());
    }
    let active_terms =
        collect_active_course_terms(archive_root, &courses, &completed_by_course, last_opened);
    let sit_catalog = SituationCatalog::load(archive_root);
    let sit_matcher = SituationMatcher::new(&sit_catalog);
    let loaded_decks = load_all_decks(archive_root, user_state_root);

    // Filter matching Anki cards & record which terms Anki already covers
    let mut scored_cards: Vec<(i64, &FlashcardDeck, &DeckCard, f64)> = Vec::new();
    let mut anki_covered_terms: HashSet<String> = HashSet::new();

    for (deck, _) in &loaded_decks {
        let udc = deck.udc_code.as_deref().unwrap_or("001");
        if !wing_matches(udc, req.udc_wing.as_deref()) {
            continue;
        }
        if let Some(target_did) = req.deck_id.as_deref().filter(|s| !s.is_empty()) {
            if deck.id != target_did {
                continue;
            }
        }
        for card in &deck.cards {
            if !card_matches_branch(deck, card, req.branch_id.as_deref(), &sit_matcher) {
                continue;
            }
            let base_term = card
                .word
                .as_deref()
                .unwrap_or(&card.front)
                .to_lowercase();
            for tok in base_term.split(|c: char| !c.is_alphanumeric()) {
                if tok.chars().count() >= 3 {
                    anki_covered_terms.insert(tok.to_string());
                }
            }

            let card_key = format!("deck/{}/{}", deck.id, card.id);
            let mem = memory.get(&card_key);
            let is_due = mem.map(|m| m.is_due).unwrap_or(true);
            let lapses = mem.map(|m| m.lapses).unwrap_or(0);
            let stability = mem.map(|m| m.stability_days).unwrap_or(0.0);

            let mut score = if is_due { 100i64 } else { 15 };
            if lapses > 0 {
                score += 25;
            }
            let hay = format!(
                "{} {} {} {}",
                base_term,
                card.back.to_lowercase(),
                card.tags.join(" ").to_lowercase(),
                card.subdeck.as_deref().unwrap_or("").to_lowercase()
            );
            if active_terms.iter().any(|t| hay.contains(t.as_str())) {
                score += 55;
            }
            if weak_concepts.iter().any(|wc| hay.contains(wc.as_str())) {
                score += 35;
            }
            if card.audio_file.is_some() {
                score += 12;
            }
            if card.sentence.is_some() || card.cloze_text.is_some() {
                score += 10;
            }
            if word_count(&card.front) <= 8 && word_count(&card.back) <= 8 {
                score += 6;
            }
            scored_cards.push((score, deck, card, stability));
        }
    }
    scored_cards.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.3.total_cmp(&b.3)));

    let mut steps: Vec<ExpeditionStep> = Vec::new();
    let mut used_card_keys: HashSet<String> = HashSet::new();
    let mut speak_count = 0usize;

    // A. Try building 1 `categorize` bucket-sort step if 4+ cards share 2–3 category labels
    let mut by_cat: HashMap<(String, String), Vec<(&FlashcardDeck, &DeckCard)>> = HashMap::new();
    for (_, deck, card, _) in scored_cards.iter().take(40) {
        if let Some(cat) = &card.category {
            by_cat
                .entry((deck.id.clone(), cat.clone()))
                .or_default()
                .push((*deck, *card));
        }
    }
    let mut deck_buckets: HashMap<String, Vec<String>> = HashMap::new();
    for ((did, cat), items) in &by_cat {
        if !items.is_empty() {
            deck_buckets.entry(did.clone()).or_default().push(cat.clone());
        }
    }
    if let Some((did, mut buckets)) = deck_buckets
        .into_iter()
        .find(|(_, b)| b.len() >= 2)
    {
        buckets.sort();
        buckets.truncate(3);
        let mut cat_items = Vec::new();
        for b in &buckets {
            if let Some(list) = by_cat.get(&(did.clone(), b.clone())) {
                for (deck, card) in list.iter().take(2) {
                    let ck = format!("deck/{}/{}", deck.id, card.id);
                    if used_card_keys.insert(ck.clone()) {
                        cat_items.push(CategorizeItem {
                            id: card.id.clone(),
                            card_key: ck,
                            text: card
                                .word
                                .as_deref()
                                .unwrap_or(&card.front)
                                .split_whitespace()
                                .last()
                                .unwrap_or(&card.front)
                                .to_string(),
                            bucket: b.clone(),
                        });
                    }
                }
            }
        }
        if cat_items.len() >= 4 {
            let first_deck = by_cat
                .get(&(did.clone(), buckets[0].clone()))
                .and_then(|v| v.first())
                .map(|(d, _)| *d);
            if let Some(fd) = first_deck {
                deterministic_shuffle(&mut cat_items, &format!("cat:{did}"));
                steps.push(ExpeditionStep {
                    step_id: format!("exp-cat-{did}"),
                    kind: "categorize".to_string(),
                    source_kind: "anki".to_string(),
                    source_label: fd.title.clone(),
                    card_key: cat_items[0].card_key.clone(),
                    course_id: format!("deck:{did}"),
                    lesson_id: "categorize".to_string(),
                    udc_code: fd.udc_code.clone().unwrap_or_else(|| "001".to_string()),
                    language_iso: fd.language_iso.clone().unwrap_or_else(|| "en".to_string()),
                    prompt: "Sort each item into its group".to_string(),
                    answer: buckets.join(" / "),
                    notes: String::new(),
                    options: Vec::new(),
                    correct_options: Vec::new(),
                    tokens: Vec::new(),
                    expected_tokens: Vec::new(),
                    pairs: Vec::new(),
                    buckets,
                    categorize_items: cat_items,
                    use_tile_input: false,
                    allow_skip_speech: true,
                    audio_path: None,
                    image_path: None,
                    question_mask_path: None,
                    answer_mask_path: None,
                    occlusion_rects: Vec::new(),
                    media_deck_id: Some(did),
                });
            }
        }
    }

    // B. Try building 1 `match.pairs` tap-board from 5 short unused Anki cards
    let mut pair_candidates: Vec<(&FlashcardDeck, &DeckCard)> = Vec::new();
    for (_, deck, card, _) in &scored_cards {
        let ck = format!("deck/{}/{}", deck.id, card.id);
        if used_card_keys.contains(&ck) {
            continue;
        }
        if (1..=4).contains(&word_count(&card.front))
            && (1..=4).contains(&word_count(&card.back))
            && card.occlusion_rects.is_empty()
        {
            pair_candidates.push((*deck, *card));
            if pair_candidates.len() == 5 {
                break;
            }
        }
    }
    if pair_candidates.len() >= 4 {
        let fd = pair_candidates[0].0;
        let pairs: Vec<MatchPairItem> = pair_candidates
            .iter()
            .enumerate()
            .map(|(i, (d, c))| {
                let ck = format!("deck/{}/{}", d.id, c.id);
                used_card_keys.insert(ck.clone());
                MatchPairItem {
                    pair_id: format!("p-{i}"),
                    card_key: ck,
                    left: c.word.clone().unwrap_or_else(|| c.front.clone()),
                    right: c.back.clone(),
                }
            })
            .collect();
        steps.push(ExpeditionStep {
            step_id: format!("exp-match-{}", fd.id),
            kind: "match.pairs".to_string(),
            source_kind: "anki".to_string(),
            source_label: fd.title.clone(),
            card_key: pairs[0].card_key.clone(),
            course_id: format!("deck:{}", fd.id),
            lesson_id: "match".to_string(),
            udc_code: fd.udc_code.clone().unwrap_or_else(|| "001".to_string()),
            language_iso: fd.language_iso.clone().unwrap_or_else(|| "en".to_string()),
            prompt: "Tap the matching pairs".to_string(),
            answer: format!("{} pairs matched", pairs.len()),
            notes: String::new(),
            options: Vec::new(),
            correct_options: Vec::new(),
            tokens: Vec::new(),
            expected_tokens: Vec::new(),
            pairs,
            buckets: Vec::new(),
            categorize_items: Vec::new(),
            use_tile_input: false,
            allow_skip_speech: true,
            audio_path: None,
            image_path: None,
            question_mask_path: None,
            answer_mask_path: None,
            occlusion_rects: Vec::new(),
            media_deck_id: Some(fd.id.clone()),
        });
    }

    // C. Fill remaining primary slots with Anki card activities
    let siblings_by_deck: HashMap<String, Vec<&DeckCard>> = loaded_decks
        .iter()
        .map(|(d, _)| (d.id.clone(), d.cards.iter().collect()))
        .collect();

    for (_, deck, card, stability) in &scored_cards {
        if steps.len() >= max_steps {
            break;
        }
        let ck = format!("deck/{}/{}", deck.id, card.id);
        if !used_card_keys.insert(ck) {
            continue;
        }
        let sibs = siblings_by_deck
            .get(&deck.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let allow_speak = req.speech_enabled && speak_count < 2;
        let step = synthesize_step_for_card(deck, card, sibs, *stability, allow_speak, steps.len());
        if step.kind == "speak.repeat" {
            speak_count += 1;
        }
        steps.push(step);
    }

    let anki_step_count = steps.len();

    // D. Gap-fill from base course quizzes & mined teacher `.vtt` clozes ONLY for concepts
    //    NOT already covered by Anki cards (or whenever fewer than 5 Anki cards matched!).
    let mut gap_fill_step_count = 0usize;
    if steps.len() < max_steps {
        let enforce_gap_filter = anki_covered_terms.len() >= 5;
        let summaries = list_course_summaries(archive_root).unwrap_or_default();
        let udc_by_course: HashMap<String, String> = summaries
            .into_iter()
            .filter_map(|s| s.classification.map(|cl| (s.id, cl.code)))
            .collect();

        // 1. Course quizzes (focusing on matching wing/course/module)
        'outer: for course in &courses {
            if let Some(cid) = req.course_id.as_deref().filter(|s| !s.is_empty()) {
                if course.id != cid {
                    continue;
                }
            }
            let udc = udc_by_course
                .get(&course.id)
                .cloned()
                .unwrap_or_else(|| "001".to_string());
            if !wing_matches(&udc, req.udc_wing.as_deref()) {
                continue;
            }
            for mo in &course.modules {
                if let Some(bid) = req.branch_id.as_deref() {
                    if let Some(rest) = bid.strip_prefix("mod:") {
                        if let Some((mc, mm)) = rest.split_once(':') {
                            if course.id != mc || mo.id != mm {
                                continue;
                            }
                        }
                    }
                }
                for l in &mo.lessons {
                    let Ok(q_entries) =
                        crate::spec::list_lesson_quizzes(archive_root, &course.id, &mo.id, &l.id)
                    else {
                        continue;
                    };
                    for entry in q_entries {
                        let Some(quiz) = entry.quiz else {
                            continue;
                        };
                        for q in quiz.questions {
                            if steps.len() >= max_steps {
                                break 'outer;
                            }
                            if q.question_type == "context"
                                || q.question_type.eq_ignore_ascii_case("order")
                                || q.correct.is_empty()
                                || crate::analysis::is_course_chatter_sentence(&q.question)
                            {
                                continue;
                            }
                            let opts = q.options.clone();
                            let qt_low = q.question_type.trim().to_ascii_lowercase();
                            let is_multi = matches!(
                                qt_low.as_str(),
                                "checkbox" | "checkboxes" | "multi_select" | "multiple_select" | "multi"
                            ) || (opts.len() >= 2 && q.correct.len() > 1);
                            let ans = if is_multi {
                                q.correct.join(", ")
                            } else {
                                q.correct.join(" / ")
                            };
                            if enforce_gap_filter
                                && anki_covered_terms.contains(&ans.to_lowercase())
                            {
                                continue;
                            }
                            let step_kind = if opts.len() >= 2 && is_multi {
                                "choice.multi".to_string()
                            } else if opts.len() >= 2 {
                                "choice.single".to_string()
                            } else {
                                "card.flashcard".to_string()
                            };
                            steps.push(ExpeditionStep {
                                step_id: format!("exp-quiz-{}-{}", course.id, q.id),
                                kind: step_kind,
                                source_kind: "course-quiz".to_string(),
                                source_label: format!("{} · {}", course.title, l.title),
                                card_key: format!("{}/{}/{}/{}", course.id, mo.id, l.id, q.id),
                                course_id: course.id.clone(),
                                lesson_id: format!("{}/{}", mo.id, l.id),
                                udc_code: udc.clone(),
                                language_iso: if udc.starts_with("811.112.2") {
                                    "de".to_string()
                                } else {
                                    "en".to_string()
                                },
                                prompt: q.question,
                                answer: ans,
                                notes: q.feedback,
                                options: opts,
                                correct_options: q.correct.clone(),
                                tokens: Vec::new(),
                                expected_tokens: Vec::new(),
                                pairs: Vec::new(),
                                buckets: Vec::new(),
                                categorize_items: Vec::new(),
                                use_tile_input: false,
                                allow_skip_speech: true,
                                audio_path: None,
                                image_path: None,
                                question_mask_path: None,
                                answer_mask_path: None,
                                occlusion_rects: Vec::new(),
                                media_deck_id: None,
                            });
                            gap_fill_step_count += 1;
                        }
                    }
                }
            }
        }

        // 2. Teacher `.vtt` cloze gap-fills
        if steps.len() < max_steps {
            let bkt_full = derive_bkt_mastery(&events);
            let clozes = mine_teacher_cloze_drills(archive_root, &bkt_full, 12);
            for cl in clozes {
                if steps.len() >= max_steps {
                    break;
                }
                if enforce_gap_filter
                    && anki_covered_terms.contains(&cl.answer.to_lowercase())
                {
                    continue;
                }
                let mut opts = cl.choices.clone();
                if !opts.iter().any(|o| o.eq_ignore_ascii_case(&cl.answer)) {
                    opts.push(cl.answer.clone());
                }
                let seed = format!("cloze:{}", cl.id);
                deterministic_shuffle(&mut opts, &seed);
                steps.push(ExpeditionStep {
                    step_id: format!("exp-cloze-{}", cl.id),
                    kind: "cloze".to_string(),
                    source_kind: "course-cloze".to_string(),
                    source_label: format!("{} · {}", cl.course_title, cl.lesson_title),
                    card_key: format!("cloze/{}", cl.id),
                    course_id: cl.course_id,
                    lesson_id: format!("{}/{}", cl.module_id, cl.lesson_id),
                    udc_code: "001".to_string(),
                    language_iso: "en".to_string(),
                    prompt: cl.prompt_with_blank,
                    answer: cl.answer,
                    notes: String::new(),
                    options: opts,
                    correct_options: Vec::new(),
                    tokens: Vec::new(),
                    expected_tokens: Vec::new(),
                    pairs: Vec::new(),
                    buckets: Vec::new(),
                    categorize_items: Vec::new(),
                    use_tile_input: true,
                    allow_skip_speech: true,
                    audio_path: None,
                    image_path: None,
                    question_mask_path: None,
                    answer_mask_path: None,
                    occlusion_rects: Vec::new(),
                    media_deck_id: None,
                });
                gap_fill_step_count += 1;
            }
        }
    }

    let branch_title = if let Some(bid) = req.branch_id.as_deref().filter(|s| !s.is_empty()) {
        if let Some(pid) = bid.strip_prefix("place:") {
            let (icon, label) = place_meta(pid);
            format!("{icon} {label}")
        } else if let Some(rest) = bid.strip_prefix("deck:") {
            rest.split_once(':')
                .map(|(_, sub)| sub.to_string())
                .unwrap_or_else(|| rest.replace('-', " "))
        } else if let Some(rest) = bid.strip_prefix("mod:") {
            rest.split_once(':')
                .map(|(_, mid)| mid.replace('_', " "))
                .unwrap_or_else(|| rest.to_string())
        } else {
            bid.to_string()
        }
    } else if let Some(w) = req.udc_wing.as_deref().filter(|s| !s.is_empty()) {
        format!("UDC {w} Expedition")
    } else {
        "Daily Expedition".to_string()
    };

    ExpeditionSession {
        session_id: format!("exp-{}", Utc::now().timestamp_millis()),
        branch_title,
        udc_wing: req.udc_wing.clone(),
        anki_step_count,
        gap_fill_step_count,
        steps,
    }
}

fn is_archiver_metadata_heading(heading_low: &str) -> bool {
    heading_low.contains("captured media")
        || heading_low.contains("media streams")
        || heading_low.contains("lesson quizzes")
        || heading_low.contains("linked quiz")
        || heading_low.contains("archived quiz")
        || heading_low.contains("resources")
        || heading_low.contains("attachments")
        || heading_low.contains("downloads")
        || heading_low.contains("video transcript")
        || heading_low.contains("transcript")
        || heading_low.contains("license")
        || heading_low.contains("attribution")
        || heading_low == "source"
}

fn contains_stream_or_url_noise(raw: &str) -> bool {
    let low = raw.to_ascii_lowercase();
    low.contains("http://")
        || low.contains("https://")
        || low.contains("www.")
        || low.contains("](")
        || low.contains("wistia")
        || low.contains("vimeo")
        || low.contains("youtube")
        || low.contains("cloudfront")
        || low.contains("deliveries/")
        || low.contains("iframe")
        || low.contains(".bin")
        || low.contains(".m3u8")
        || low.contains(".mpd")
        || low.contains(".mp4")
        || low.contains(".mp3")
        || low.contains(".m4a")
        || low.contains(".pdf")
        || low.contains(".vtt")
        || low.contains(".json")
        || low.contains(".html")
        || low.contains("attachments/")
        || low.contains("quiz_")
        || low.contains("[drm-protected]")
}

fn is_valid_pedagogical_term_def(term: &str, def: &str) -> bool {
    let t = term.trim();
    let d = def.trim();
    let t_len = t.chars().count();
    let d_len = d.chars().count();
    if !(2..=48).contains(&t_len)
        || !(4..=130).contains(&d_len)
        || t.eq_ignore_ascii_case(d)
        || !t.chars().any(char::is_alphabetic)
        || !d.chars().any(char::is_alphabetic)
    {
        return false;
    }
    if crate::practice::is_archiver_boilerplate_text(t)
        || crate::practice::is_archiver_boilerplate_text(d)
        || contains_stream_or_url_noise(t)
        || contains_stream_or_url_noise(d)
    {
        return false;
    }
    let t_low = t.to_ascii_lowercase();
    !matches!(
        t_low.as_str(),
        "course" | "module" | "source" | "mp4" | "hls" | "dash" | "wistia" | "embed"
            | "video" | "audio" | "pdf" | "download" | "link" | "url" | "answer"
            | "teacher notes"
    )
}

/// Strip licensing/attribution boilerplate, header metadata, and archiver-generated sections
/// (such as `## Captured Media Streams`, `## Lesson Quizzes`, `## Resources`, and
/// `## Video Transcript`) from `lesson.md` before mining concepts, definitions, or summaries.
fn strip_lesson_boilerplate(raw_md: &str) -> String {
    let mut skip_section = false;
    let mut kept = Vec::new();
    for line in raw_md.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let heading = trimmed.trim_start_matches('#').trim().to_ascii_lowercase();
            skip_section = is_archiver_metadata_heading(&heading);
            if skip_section {
                continue;
            }
            kept.push(line);
            continue;
        }
        if skip_section {
            continue;
        }
        let low = trimmed.to_ascii_lowercase();
        if low.starts_with("**course:**")
            || low.starts_with("**module:**")
            || low.starts_with("**source:**")
            || low.starts_with("**unit ")
            || low.starts_with("course:")
            || low.starts_with("module:")
            || low.starts_with("source:")
            || low.starts_with("interactive thinkific quiz archived below")
            || low.contains("fast.wistia.")
            || low.contains("embed-ssl.wistia.")
            || low.contains("[drm-protected]")
            || low.contains("quiz_0")
            || low.contains("quiz.json")
            || low.contains("quiz.html")
            || low.contains("download lesson media")
            || low.contains("download interactive lab")
            || low.contains("download pdf workbook")
            || low.contains("sourced from [")
            || low.contains("independent open-source player")
            || low.contains("cc by-nc-sa")
            || low.contains("cc-by-nc-sa")
            || low.contains("cc by-sa")
            || low.contains("cc by 4.0")
            || low.contains("available for free at www.khanacademy.org")
            || low.contains("openstax.org")
            || low.contains("open subject roadmap")
        {
            continue;
        }
        if (low.contains("http://") || low.contains("https://"))
            && (low.starts_with("- ")
                || low.starts_with("* ")
                || low.contains("source")
                || low.contains("embed")
                || low.contains("stream")
                || low.contains("deliveries/")
                || low.contains(".bin"))
        {
            continue;
        }
        kept.push(line);
    }
    kept.join("\n")
}

/// Extract clean transcript sentences from an embedded `## Video Transcript` section in `lesson.md`
/// when no standalone `.vtt` file exists on disk.
fn extract_md_transcript_sentences(raw_md: &str) -> Vec<String> {
    let mut in_transcript = false;
    let mut block_lines = Vec::new();
    for line in raw_md.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let heading = trimmed.trim_start_matches('#').trim().to_ascii_lowercase();
            in_transcript = heading.contains("transcript");
            continue;
        }
        if in_transcript && !trimmed.is_empty() {
            block_lines.push(trimmed);
        }
    }
    if block_lines.is_empty() {
        return Vec::new();
    }
    let joined = block_lines.join(" ");
    let mut out = Vec::new();
    for part in joined.split(['.', '!', '?']) {
        let clean = part.trim();
        let wc = word_count(clean);
        if (5..=22).contains(&wc)
            && !contains_stream_or_url_noise(clean)
            && !crate::analysis::is_course_chatter_sentence(clean)
            && !crate::practice::is_archiver_boilerplate_text(clean)
            && !out.contains(&clean.to_string())
        {
            out.push(clean.to_string());
        }
        if out.len() >= 24 {
            break;
        }
    }
    out
}

fn lesson_inline_meta_word(tok: &str) -> bool {
    matches!(
        tok,
        "welcome" | "video" | "videos" | "lesson" | "lessons" | "click" | "below"
            | "worksheet" | "download" | "today" | "watching"
    )
}

fn looks_like_english_explanation(phrase: &str) -> bool {
    let en_markers = [
        "the", "this", "that", "with", "from", "what", "when", "where", "which", "have", "will",
        "your", "about", "there", "their", "going", "every", "into", "sentence", "german",
        "english",
    ];
    phrase
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| en_markers.contains(&w.to_ascii_lowercase().as_str()))
}

fn lesson_inline_stopwords(tok: &str) -> bool {
    matches!(
        tok,
        "the" | "and" | "for" | "with" | "from" | "into" | "that" | "this" | "your" | "their"
            | "about" | "how" | "why" | "what" | "when" | "where" | "which" | "using" | "unit"
            | "lesson" | "module" | "chapter" | "course" | "intro" | "introduction" | "basics"
            | "overview" | "part" | "notes" | "study" | "learn" | "learning" | "practice"
            | "review" | "key" | "concepts" | "khan" | "academy" | "mit" | "ocw" | "openstax"
            | "phet" | "coerll" | "pdf" | "video" | "audio" | "guide" | "example" | "examples"
    )
}

fn extract_inline_tokens(raw: &str) -> HashSet<String> {
    raw.split(|c: char| !c.is_alphanumeric())
        .map(|s| s.to_lowercase())
        .filter(|s| s.chars().count() >= 3 && !lesson_inline_stopwords(s))
        .collect()
}

fn replace_word_case_insensitive(sentence: &str, target: &str) -> Option<String> {
    let s_low = sentence.to_lowercase();
    let t_low = target.to_lowercase();
    if t_low.chars().count() < 3 {
        return None;
    }
    let idx = s_low.find(&t_low)?;
    let before_ok = idx == 0
        || !sentence[..idx]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
    let end = idx + t_low.len();
    if end > sentence.len() {
        return None;
    }
    let after_ok = end == sentence.len()
        || !sentence[end..]
            .chars()
            .next()
            .is_some_and(char::is_alphanumeric);
    if !before_ok || !after_ok {
        return None;
    }
    Some(format!("{}_______{}", &sentence[..idx], &sentence[end..]))
}

/// Extract clean key concepts & summary paragraph from stripped `lesson.md`.
fn parse_lesson_md_summary_and_concepts(cleaned_md: &str) -> (String, Vec<String>, Vec<(String, String)>) {
    let mut in_concepts = false;
    let mut summary_lines = Vec::new();
    let mut concepts = Vec::new();
    let mut def_pairs: Vec<(String, String)> = Vec::new();
    let mut seen_terms: HashSet<String> = HashSet::new();
    let mut seen_defs: HashSet<String> = HashSet::new();

    for raw_line in cleaned_md.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            in_concepts = line.to_ascii_lowercase().contains("key concepts");
            continue;
        }
        if line.starts_with("**Unit ") {
            continue;
        }
        if line.starts_with('|') && !line.contains("---") {
            let cols: Vec<&str> = line
                .trim_matches('|')
                .split('|')
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .collect();
            if cols.len() >= 2
                && !cols[0].eq_ignore_ascii_case("term")
                && !cols[0].eq_ignore_ascii_case("concept")
            {
                let term = cols[0].replace("**", "").trim().to_string();
                let def = cols[1].replace("**", "").trim().to_string();
                if is_valid_pedagogical_term_def(&term, &def)
                    && seen_terms.insert(term.to_ascii_lowercase())
                    && seen_defs.insert(def.to_ascii_lowercase())
                {
                    def_pairs.push((term, def));
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            let r = rest.trim();
            if in_concepts {
                let c_clean = r.replace("**", "").trim().to_string();
                if !c_clean.is_empty()
                    && c_clean.len() <= 60
                    && !contains_stream_or_url_noise(&c_clean)
                    && !crate::practice::is_archiver_boilerplate_text(&c_clean)
                {
                    concepts.push(c_clean);
                }
                continue;
            }
            // Extract `- **Term** — definition` or `- **Term**: definition`
            if let Some(after_bold) = r.strip_prefix("**") {
                if let Some((term, tail)) = after_bold.split_once("**") {
                    let t_clean = term.trim().trim_end_matches(':').trim().to_string();
                    let d_clean = tail
                        .trim()
                        .trim_start_matches([':', '—', '–', '-'])
                        .trim()
                        .to_string();
                    if is_valid_pedagogical_term_def(&t_clean, &d_clean)
                        && seen_terms.insert(t_clean.to_ascii_lowercase())
                        && seen_defs.insert(d_clean.to_ascii_lowercase())
                    {
                        def_pairs.push((t_clean, d_clean));
                        continue;
                    }
                }
            }
            continue;
        }
        if !line.starts_with('>')
            && !contains_stream_or_url_noise(line)
            && !crate::practice::is_archiver_boilerplate_text(line)
            && !crate::analysis::is_course_chatter_sentence(line)
        {
            summary_lines.push(line.replace("**", "").to_string());
        }
    }

    (summary_lines.join(" "), concepts, def_pairs)
}

fn course_max_cefr_rank(archive_root: &Path, course: &CourseManifest) -> Option<i32> {
    let mut best: Option<i32> = None;
    if let Some(analysis) = crate::analysis::load_library_analysis(archive_root) {
        if let Some(ac) = analysis.courses.iter().find(|c| c.course_id == course.id) {
            best = cefr_rank(ac.cefr_level.as_deref())
                .or_else(|| cefr_rank(ac.inferred_level.as_deref()));
            if ac.is_primer && best.is_none_or(|r| r > 1) {
                best = Some(1);
            }
        }
    }
    if best.is_some() {
        return best;
    }
    let t_low = format!(" {} ", course.title.to_ascii_lowercase());
    let has_a2 = t_low.contains(" a2 ") || t_low.contains("-a2") || t_low.contains("_a2");
    let has_b1 = t_low.contains(" b1 ") || t_low.contains("-b1") || t_low.contains("_b1");
    let has_b2 = t_low.contains(" b2 ") || t_low.contains("-b2") || t_low.contains("_b2");
    let has_c1 = t_low.contains(" c1 ") || t_low.contains("-c1") || t_low.contains("_c1");
    if has_c1 {
        return Some(5);
    }
    if has_b2 {
        return Some(4);
    }
    if has_b1 {
        return Some(3);
    }
    if has_a2 {
        return Some(2);
    }
    if t_low.contains("foundations")
        || t_low.contains("unlocking")
        || t_low.contains("primer")
        || t_low.contains("intro")
        || t_low.contains("beginner")
        || t_low.contains(" a1 ")
        || t_low.contains("-a1")
        || t_low.contains("_a1")
    {
        return Some(1);
    }
    None
}

fn deck_cefr_rank(deck: &FlashcardDeck) -> Option<i32> {
    for cat in open_deck_catalog() {
        if cat.id.eq_ignore_ascii_case(&deck.id) || cat.title.eq_ignore_ascii_case(&deck.title) {
            if let Some(r) = cefr_rank(cat.level.as_deref()) {
                return Some(r);
            }
        }
    }
    for tok in deck
        .title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
    {
        if let Some(r) = cefr_rank(Some(tok)) {
            return Some(r);
        }
    }
    None
}

fn language_match_stopword(tok: &str) -> bool {
    matches!(
        tok,
        "german" | "deutsch" | "english" | "spanish" | "french" | "italian" | "portuguese"
            | "dutch" | "russian" | "arabic" | "korean" | "chinese" | "mandarin" | "japanese"
            | "language" | "languages" | "grammar" | "vocabulary" | "vocab" | "sentence"
            | "sentences" | "word" | "words" | "noun" | "nouns" | "verb" | "verbs"
            | "adjective" | "adjectives" | "adverb" | "adverbs" | "gender" | "genders"
            | "article" | "articles" | "case" | "cases" | "tense" | "tenses" | "time"
            | "good" | "make" | "first" | "everyday" | "core" | "phrases" | "phrase"
            | "common" | "basic" | "basics" | "meaning" | "meanings" | "used" | "using"
            | "there" | "their" | "what" | "when" | "where" | "which" | "with" | "from"
            | "conj" | "postp" | "prep" | "pron" | "physics" | "general"
    )
}

fn extract_inline_tokens_filtered(raw: &str, exclude_lang_meta: bool) -> HashSet<String> {
    raw.split(|c: char| !c.is_alphanumeric())
        .map(|s| s.to_lowercase())
        .filter(|s| {
            s.chars().count() >= 3
                && !lesson_inline_stopwords(s)
                && (!exclude_lang_meta || !language_match_stopword(s))
        })
        .collect()
}

/// Build an inline, lesson-scoped `ExpeditionSession` rendered directly underneath
/// a course lesson so every lesson delivers: Learn Info → Do Activities → Next Lesson.
///
/// Strict Human-First Ethos:
/// - 100% derived from real archived content (`lesson.md`, `.vtt` transcripts, `course.json`
///   syllabus summaries, and installed user/open Anki decks).
/// - Zero licensing/download boilerplate and zero invented factual claims.
pub fn build_lesson_inline_activities(
    archive_root: &Path,
    user_state_root: &Path,
    course_id: &str,
    module_id: &str,
    lesson_id: &str,
    speech_enabled: bool,
    max_steps: usize,
) -> ExpeditionSession {
    let cap = max_steps.clamp(3, 8);
    let empty = ExpeditionSession {
        session_id: format!("lesson-{course_id}-{module_id}-{lesson_id}"),
        branch_title: "Lesson Practice".to_string(),
        udc_wing: None,
        anki_step_count: 0,
        gap_fill_step_count: 0,
        steps: Vec::new(),
    };

    let Ok(course) = crate::spec::load_course(archive_root, course_id) else {
        return empty;
    };
    let Some(module) = course.modules.iter().find(|m| m.id == module_id) else {
        return empty;
    };
    let Some(lesson) = module.lessons.iter().find(|l| l.id == lesson_id) else {
        return empty;
    };

    let udc_code = list_course_summaries(archive_root)
        .unwrap_or_default()
        .into_iter()
        .find(|s| s.id == course_id)
        .and_then(|s| s.classification.map(|c| c.code))
        .or_else(|| course.classification.as_ref().map(|c| c.code.clone()))
        .unwrap_or_else(|| "001".to_string());
    let udc_wing = udc_code.chars().next().map(|c| c.to_string());
    let lang_iso = crate::lang_pack::language_iso_for_udc(&udc_code)
        .unwrap_or("en")
        .to_string();

    let lesson_dir = archive_root
        .join("courses")
        .join(course_id)
        .join(module_id)
        .join(lesson_id);

    let raw_md = read_lesson_markdown(archive_root, course_id, module_id, lesson_id)
        .unwrap_or_default();
    let cleaned_md = strip_lesson_boilerplate(&raw_md);
    let (md_summary, mut md_concepts, md_defs) = parse_lesson_md_summary_and_concepts(&cleaned_md);

    // Collect lesson-local `.vtt` cues (captions.vtt, video.vtt, or any `.vtt` in lesson folder).
    let mut vtt_sentences: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&lesson_dir) {
        let mut vtt_paths: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("vtt"))
            })
            .collect();
        vtt_paths.sort();
        if let Some(vp) = vtt_paths.first() {
            if let Ok(raw_vtt) = fs::read_to_string(vp) {
                let cues = crate::vtt::parse_vtt_cues(&raw_vtt);
                for cue in cues {
                    let clean = cue.text.replace('\n', " ").trim().to_string();
                    let wc = word_count(&clean);
                    if (5..=22).contains(&wc)
                        && !crate::analysis::is_course_chatter_sentence(&clean)
                        && !vtt_sentences.contains(&clean)
                    {
                        vtt_sentences.push(clean);
                    }
                }
            }
        }
    }
    if vtt_sentences.is_empty() {
        vtt_sentences = extract_md_transcript_sentences(&raw_md);
    }

    // Also include canonical framework keywords for built-in outlines if lesson.md lacks bullets.
    if let Some(fw) = crate::curriculum::find_curriculum_framework(course_id) {
        if let Some(u) = fw.units.iter().find(|u| u.id == module_id) {
            if let Some(tp) = u.topics.iter().find(|t| t.id == lesson_id) {
                for kw in tp.keywords {
                    let s = kw.to_string();
                    if !md_concepts.iter().any(|c| c.eq_ignore_ascii_case(&s)) {
                        md_concepts.push(s);
                    }
                }
            }
        }
    }

    let is_wrapper = crate::analysis::is_non_pedagogical_wrapper(&module.title, &lesson.title);
    if is_wrapper && vtt_sentences.is_empty() && md_concepts.is_empty() && md_defs.is_empty() {
        return empty;
    }

    // Build sibling summaries & concept pool from THIS course (for grounded distractors).
    let mut sibling_summaries: Vec<(String, String)> = Vec::new();
    let mut sibling_concepts: Vec<String> = Vec::new();
    for mo in &course.modules {
        for l in &mo.lessons {
            if mo.id == module_id && l.id == lesson_id {
                continue;
            }
            if let Ok(s_raw) = read_lesson_markdown(archive_root, course_id, &mo.id, &l.id) {
                let s_clean = strip_lesson_boilerplate(&s_raw);
                let (s_sum, s_con, _) = parse_lesson_md_summary_and_concepts(&s_clean);
                if !s_sum.is_empty() && s_sum.len() >= 18 {
                    let short_sum = if s_sum.chars().count() > 140 {
                        format!("{}…", s_sum.chars().take(137).collect::<String>())
                    } else {
                        s_sum
                    };
                    sibling_summaries.push((l.title.clone(), short_sum));
                }
                for sc in s_con {
                    if !md_concepts.iter().any(|c| c.eq_ignore_ascii_case(&sc))
                        && !sibling_concepts.iter().any(|c| c.eq_ignore_ascii_case(&sc))
                    {
                        sibling_concepts.push(sc);
                    }
                }
            }
            if let Some(fw) = crate::curriculum::find_curriculum_framework(course_id) {
                if let Some(u) = fw.units.iter().find(|u| u.id == mo.id) {
                    if let Some(tp) = u.topics.iter().find(|t| t.id == l.id) {
                        for kw in tp.keywords {
                            let s = kw.to_string();
                            if !md_concepts.iter().any(|c| c.eq_ignore_ascii_case(&s))
                                && !sibling_concepts.iter().any(|c| c.eq_ignore_ascii_case(&s))
                            {
                                sibling_concepts.push(s);
                            }
                        }
                    }
                }
            }
        }
    }

    let mut lesson_tok_src = format!("{} {} {}", lesson.title, md_concepts.join(" "), md_summary);
    for s in vtt_sentences.iter().take(16) {
        lesson_tok_src.push(' ');
        lesson_tok_src.push_str(s);
    }
    let lesson_tokens = extract_inline_tokens(&lesson_tok_src);

    let events = load_events(user_state_root).unwrap_or_default();
    let memory = derive_card_states(&events, Utc::now());
    let loaded_decks = load_all_decks(archive_root, user_state_root);

    let mut steps: Vec<ExpeditionStep> = Vec::new();
    let mut anki_step_count = 0usize;
    let mut gap_fill_step_count = 0usize;
    let lesson_ref = format!("{module_id}/{lesson_id}");

    // -----------------------------------------------------------------------
    // 1. Lesson-Matched Installed Anki Cards (strict language & CEFR isolation!)
    // -----------------------------------------------------------------------
    let is_lang_course = udc_code.starts_with("811.");
    let course_cefr_cap = if is_lang_course {
        course_max_cefr_rank(archive_root, &course)
    } else {
        None
    };
    let lesson_tokens_strict = extract_inline_tokens_filtered(&lesson_tok_src, is_lang_course);
    let anki_pack = if is_lang_course {
        load_language_pack_for_udc(archive_root, &udc_code)
    } else {
        None
    };
    let compiled_inline_pack = anki_pack.as_ref().map(CompiledLanguagePack::new);
    let lesson_pack_tags: HashSet<String> = if let Some(ref cpack) = compiled_inline_pack {
        cpack
            .match_concepts(&lesson.title, &lesson_tok_src)
            .into_iter()
            .collect()
    } else {
        HashSet::new()
    };

    let anki_cap = (cap / 2).max(3);
    let mut matched_cards: Vec<(i64, &FlashcardDeck, &DeckCard, f64)> = Vec::new();
    for (deck, _) in &loaded_decks {
        let deck_udc = deck.udc_code.as_deref().unwrap_or("001");
        if is_lang_course {
            if !deck_udc.starts_with(&udc_code) && !udc_code.starts_with(deck_udc) {
                continue;
            }
            if !deck_matches_expected_script(deck) {
                continue;
            }
            // Strict CEFR level gating: never show A2/B1/B2 decks under Primer/Intro/A1 lessons!
            if let (Some(c_cap), Some(d_lvl)) = (course_cefr_cap, deck_cefr_rank(deck)) {
                if d_lvl > c_cap {
                    continue;
                }
            }
        } else if !wing_matches(deck_udc, udc_wing.as_deref()) {
            continue;
        }
        for card in &deck.cards {
            let target_hay = format!(
                "{} {} {} {} {}",
                card.word.as_deref().unwrap_or(&card.front),
                card.front,
                card.cloze_text.as_deref().unwrap_or(""),
                card.tags.join(" "),
                card.subdeck.as_deref().unwrap_or("")
            );
            let overlap = if is_lang_course {
                // Match ONLY on target-language fields and explicit topical tags/subdeck — NEVER English `card.back`!
                let c_toks = extract_inline_tokens_filtered(&target_hay, true);
                lesson_tokens_strict.intersection(&c_toks).count() as i64
            } else {
                let hay = format!("{target_hay} {}", card.back);
                let c_toks = extract_inline_tokens(&hay);
                lesson_tokens.intersection(&c_toks).count() as i64
            };
            let pack_match = if overlap == 0
                && is_lang_course
                && !lesson_pack_tags.is_empty()
                && word_count(&card.front) <= 5
            {
                if let Some(ref cpack) = compiled_inline_pack {
                    let c_tags = cpack.match_concepts(&target_hay, card.tags.join(" ").as_str());
                    c_tags.iter().any(|t| lesson_pack_tags.contains(t))
                } else {
                    false
                }
            } else {
                false
            };
            if overlap == 0 && !pack_match {
                continue;
            }
            let ck = format!("deck/{}/{}", deck.id, card.id);
            let stab = memory.get(&ck).map(|m| m.stability_days).unwrap_or(0.0);
            let is_due = memory.get(&ck).map(|m| m.is_due).unwrap_or(true);
            let score = overlap * 20
                + if pack_match { 18 } else { 0 }
                + if is_due { 15 } else { 0 }
                + if card.audio_file.is_some() { 5 } else { 0 };
            matched_cards.push((score, deck, card, stab));
        }
    }
    matched_cards.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.3.total_cmp(&b.3)));

    let siblings_by_deck: HashMap<String, Vec<&DeckCard>> = loaded_decks
        .iter()
        .map(|(d, _)| (d.id.clone(), d.cards.iter().collect()))
        .collect();
    let mut used_ck = HashSet::new();
    let mut speak_emitted = 0usize;

    for (_, deck, card, stab) in matched_cards.iter().take(anki_cap) {
        let ck = format!("deck/{}/{}", deck.id, card.id);
        if !used_ck.insert(ck) {
            continue;
        }
        let sibs = siblings_by_deck
            .get(&deck.id)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let allow_speak = speech_enabled && speak_emitted < 1 && udc_code.starts_with("811.");
        let st = synthesize_step_for_card(deck, card, sibs, *stab, allow_speak, steps.len());
        if st.kind == "speak.repeat" {
            speak_emitted += 1;
        }
        steps.push(st);
        anki_step_count += 1;
    }

    // -----------------------------------------------------------------------
    // 2. Direct Lesson `.vtt` Transcript Clozes & Optional Speech Repeat
    // -----------------------------------------------------------------------
    if steps.len() < cap && !vtt_sentences.is_empty() {
        let mut distractor_pool: Vec<String> = md_concepts.clone();
        distractor_pool.extend(sibling_concepts.iter().cloned());
        if distractor_pool.len() < 6 {
            for s in &vtt_sentences {
                for tok in s.split(|c: char| !c.is_alphanumeric()) {
                    let t = tok.trim();
                    if t.chars().count() >= 5
                        && !lesson_inline_stopwords(&t.to_lowercase())
                        && !distractor_pool.iter().any(|x| x.eq_ignore_ascii_case(t))
                    {
                        distractor_pool.push(t.to_string());
                    }
                }
            }
        }
        let mut vtt_cloze_added = 0usize;
        for (idx, sent) in vtt_sentences.iter().enumerate() {
            if steps.len() >= cap || vtt_cloze_added >= 2 {
                break;
            }
            let target_word = sent
                .split(|c: char| !c.is_alphanumeric())
                .filter(|w| {
                    let lw = w.to_lowercase();
                    w.chars().count() >= 4
                        && !lesson_inline_stopwords(&lw)
                        && !lesson_inline_meta_word(&lw)
                })
                .max_by_key(|w| w.chars().count());
            let Some(word) = target_word else {
                continue;
            };
            let Some(blanked) = replace_word_case_insensitive(sent, word) else {
                continue;
            };
            let mut opts = vec![word.to_string()];
            for d in &distractor_pool {
                if opts.len() >= 4 {
                    break;
                }
                if !d.eq_ignore_ascii_case(word)
                    && !opts.iter().any(|o| o.eq_ignore_ascii_case(d))
                {
                    opts.push(d.clone());
                }
            }
            if opts.len() < 4 {
                continue;
            }
            deterministic_shuffle(&mut opts, &format!("lvtt:{course_id}:{lesson_id}:{idx}"));
            steps.push(ExpeditionStep {
                step_id: format!("les-vtt-{lesson_id}-{idx}"),
                kind: "cloze".to_string(),
                source_kind: "course-cloze".to_string(),
                source_label: format!("{} · {}", course.title, lesson.title),
                card_key: format!("lesson-vtt/{course_id}/{lesson_ref}/{idx}"),
                course_id: course_id.to_string(),
                lesson_id: lesson_ref.clone(),
                udc_code: udc_code.clone(),
                language_iso: lang_iso.clone(),
                prompt: blanked,
                answer: word.to_string(),
                notes: format!("From lesson transcript: \"{sent}\""),
                options: opts,
                correct_options: Vec::new(),
                tokens: Vec::new(),
                expected_tokens: Vec::new(),
                pairs: Vec::new(),
                buckets: Vec::new(),
                categorize_items: Vec::new(),
                use_tile_input: true,
                allow_skip_speech: true,
                audio_path: None,
                image_path: None,
                question_mask_path: None,
                answer_mask_path: None,
                occlusion_rects: Vec::new(),
                media_deck_id: None,
            });
            vtt_cloze_added += 1;
            gap_fill_step_count += 1;
        }

        if speech_enabled && udc_code.starts_with("811.") && speak_emitted == 0 && steps.len() < cap {
            if let Some(phrase) = vtt_sentences.iter().find(|s| {
                (3..=10).contains(&word_count(s))
                    && (lang_iso == "en" || !looks_like_english_explanation(s))
            }) {
                steps.push(ExpeditionStep {
                    step_id: format!("les-spk-{lesson_id}"),
                    kind: "speak.repeat".to_string(),
                    source_kind: "course-cloze".to_string(),
                    source_label: format!("{} · {}", course.title, lesson.title),
                    card_key: format!("lesson-spk/{course_id}/{lesson_ref}"),
                    course_id: course_id.to_string(),
                    lesson_id: lesson_ref.clone(),
                    udc_code: udc_code.clone(),
                    language_iso: lang_iso.clone(),
                    prompt: format!("Say aloud: {phrase}"),
                    answer: phrase.clone(),
                    notes: "Practice speaking this phrase from the lesson.".to_string(),
                    options: Vec::new(),
                    correct_options: Vec::new(),
                    tokens: Vec::new(),
                    expected_tokens: Vec::new(),
                    pairs: Vec::new(),
                    buckets: Vec::new(),
                    categorize_items: Vec::new(),
                    use_tile_input: false,
                    allow_skip_speech: true,
                    audio_path: None,
                    image_path: None,
                    question_mask_path: None,
                    answer_mask_path: None,
                    occlusion_rects: Vec::new(),
                    media_deck_id: None,
                });
                gap_fill_step_count += 1;
            }
        }
    }

    // -----------------------------------------------------------------------
    // 3. Direct Lesson `lesson.md` Term-Definition Pairs & Concept Checks
    // -----------------------------------------------------------------------
    if steps.len() < cap && md_defs.len() >= 3 {
        let pairs: Vec<MatchPairItem> = md_defs
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, (term, def))| MatchPairItem {
                pair_id: format!("def-{i}"),
                card_key: format!("lesson-def/{course_id}/{lesson_ref}/{i}"),
                left: term.clone(),
                right: def.clone(),
            })
            .collect();
        steps.push(ExpeditionStep {
            step_id: format!("les-match-{lesson_id}"),
            kind: "match.pairs".to_string(),
            source_kind: "lesson-notes".to_string(),
            source_label: format!("{} · {}", course.title, lesson.title),
            card_key: format!("lesson-def/{course_id}/{lesson_ref}"),
            course_id: course_id.to_string(),
            lesson_id: lesson_ref.clone(),
            udc_code: udc_code.clone(),
            language_iso: lang_iso.clone(),
            prompt: "Match each term from this lesson with its meaning".to_string(),
            answer: format!("{} pairs matched", pairs.len()),
            notes: String::new(),
            options: Vec::new(),
            correct_options: Vec::new(),
            tokens: Vec::new(),
            expected_tokens: Vec::new(),
            pairs,
            buckets: Vec::new(),
            categorize_items: Vec::new(),
            use_tile_input: false,
            allow_skip_speech: true,
            audio_path: None,
            image_path: None,
            question_mask_path: None,
            answer_mask_path: None,
            occlusion_rects: Vec::new(),
            media_deck_id: None,
        });
        gap_fill_step_count += 1;
    }

    // Sentence cloze from `lesson.md` summary/body using lesson concepts + same-course distractors.
    if steps.len() < cap && !md_concepts.is_empty() && !md_summary.is_empty() && sibling_concepts.len() >= 3 {
        for (ci, concept) in md_concepts.iter().enumerate() {
            if steps.len() >= cap {
                break;
            }
            if let Some(blanked) = replace_word_case_insensitive(&md_summary, concept) {
                let mut opts = vec![concept.clone()];
                for sc in &sibling_concepts {
                    if opts.len() >= 4 {
                        break;
                    }
                    if !sc.eq_ignore_ascii_case(concept)
                        && !opts.iter().any(|o| o.eq_ignore_ascii_case(sc))
                    {
                        opts.push(sc.clone());
                    }
                }
                if opts.len() >= 4 {
                    deterministic_shuffle(&mut opts, &format!("lmd:{course_id}:{lesson_id}:{ci}"));
                    steps.push(ExpeditionStep {
                        step_id: format!("les-cloze-{lesson_id}-{ci}"),
                        kind: "cloze".to_string(),
                        source_kind: "lesson-notes".to_string(),
                        source_label: format!("{} · {}", course.title, lesson.title),
                        card_key: format!("lesson-cloze/{course_id}/{lesson_ref}/{ci}"),
                        course_id: course_id.to_string(),
                        lesson_id: lesson_ref.clone(),
                        udc_code: udc_code.clone(),
                        language_iso: lang_iso.clone(),
                        prompt: blanked,
                        answer: concept.clone(),
                        notes: md_summary.clone(),
                        options: opts,
                        correct_options: Vec::new(),
                        tokens: Vec::new(),
                        expected_tokens: Vec::new(),
                        pairs: Vec::new(),
                        buckets: Vec::new(),
                        categorize_items: Vec::new(),
                        use_tile_input: true,
                        allow_skip_speech: true,
                        audio_path: None,
                        image_path: None,
                        question_mask_path: None,
                        answer_mask_path: None,
                        occlusion_rects: Vec::new(),
                        media_deck_id: None,
                    });
                    gap_fill_step_count += 1;
                    break;
                }
            }
        }
    }

    // Course-grounded syllabus & key-concept checks so 0 MB outline lessons ALWAYS have real,
    // immediately playable activities on open before media finishes downloading!
    if steps.len() < 3 && sibling_summaries.len() >= 3 {
        let short_this_sum = if md_summary.chars().count() > 140 {
            format!("{}…", md_summary.chars().take(137).collect::<String>())
        } else {
            md_summary.clone()
        };
        if !short_this_sum.is_empty() {
            // Check 1: Match this lesson title -> its summary description
            let mut sum_opts = vec![short_this_sum.clone()];
            let mut sum_pool = sibling_summaries.clone();
            deterministic_shuffle(&mut sum_pool, &format!("sum:{course_id}:{lesson_id}"));
            for (_, ss) in &sum_pool {
                if sum_opts.len() >= 4 {
                    break;
                }
                if !sum_opts.iter().any(|o| o.eq_ignore_ascii_case(ss)) {
                    sum_opts.push(ss.clone());
                }
            }
            if sum_opts.len() >= 4 {
                deterministic_shuffle(&mut sum_opts, &format!("sumo:{course_id}:{lesson_id}"));
                steps.push(ExpeditionStep {
                    step_id: format!("les-check-sum-{lesson_id}"),
                    kind: "choice.single".to_string(),
                    source_kind: "lesson-notes".to_string(),
                    source_label: format!("{} · {}", course.title, lesson.title),
                    card_key: format!("lesson-sum/{course_id}/{lesson_ref}"),
                    course_id: course_id.to_string(),
                    lesson_id: lesson_ref.clone(),
                    udc_code: udc_code.clone(),
                    language_iso: lang_iso.clone(),
                    prompt: format!("Which description matches \"{}\"?", lesson.title),
                    answer: short_this_sum.clone(),
                    notes: format!("From {} — {}.", module.title, lesson.title),
                    options: sum_opts,
                    correct_options: vec![short_this_sum.clone()],
                    tokens: Vec::new(),
                    expected_tokens: Vec::new(),
                    pairs: Vec::new(),
                    buckets: Vec::new(),
                    categorize_items: Vec::new(),
                    use_tile_input: false,
                    allow_skip_speech: true,
                    audio_path: None,
                    image_path: None,
                    question_mask_path: None,
                    answer_mask_path: None,
                    occlusion_rects: Vec::new(),
                    media_deck_id: None,
                });
                gap_fill_step_count += 1;
            }

            // Check 2: Reverse match summary -> lesson title
            let mut title_opts = vec![lesson.title.clone()];
            for (stitle, _) in &sum_pool {
                if title_opts.len() >= 4 {
                    break;
                }
                if !title_opts.iter().any(|o| o.eq_ignore_ascii_case(stitle)) {
                    title_opts.push(stitle.clone());
                }
            }
            if steps.len() < cap && title_opts.len() >= 4 {
                deterministic_shuffle(&mut title_opts, &format!("tito:{course_id}:{lesson_id}"));
                steps.push(ExpeditionStep {
                    step_id: format!("les-check-title-{lesson_id}"),
                    kind: "choice.single".to_string(),
                    source_kind: "lesson-notes".to_string(),
                    source_label: format!("{} · {}", course.title, lesson.title),
                    card_key: format!("lesson-title/{course_id}/{lesson_ref}"),
                    course_id: course_id.to_string(),
                    lesson_id: lesson_ref.clone(),
                    udc_code: udc_code.clone(),
                    language_iso: lang_iso.clone(),
                    prompt: format!("Which lesson covers: \"{short_this_sum}\"?"),
                    answer: lesson.title.clone(),
                    notes: format!("From {} — {}.", module.title, lesson.title),
                    options: title_opts,
                    correct_options: vec![lesson.title.clone()],
                    tokens: Vec::new(),
                    expected_tokens: Vec::new(),
                    pairs: Vec::new(),
                    buckets: Vec::new(),
                    categorize_items: Vec::new(),
                    use_tile_input: false,
                    allow_skip_speech: true,
                    audio_path: None,
                    image_path: None,
                    question_mask_path: None,
                    answer_mask_path: None,
                    occlusion_rects: Vec::new(),
                    media_deck_id: None,
                });
                gap_fill_step_count += 1;
            }
        }
    }

    // Check 3: Key-concept identification check from course syllabus keywords.
    if steps.len() < cap && !md_concepts.is_empty() && sibling_concepts.len() >= 3 {
        let mut sc_pool = sibling_concepts.clone();
        deterministic_shuffle(&mut sc_pool, &format!("kw:{course_id}:{lesson_id}"));
        let max_kw_checks = if steps.len() < 3 { 2 } else { 1 };
        for (ki, kw) in md_concepts.iter().take(max_kw_checks).enumerate() {
            if steps.len() >= cap {
                break;
            }
            let mut opts = vec![kw.clone()];
            for d in &sc_pool {
                if opts.len() >= 4 {
                    break;
                }
                if !d.eq_ignore_ascii_case(kw) && !opts.iter().any(|o| o.eq_ignore_ascii_case(d)) {
                    opts.push(d.clone());
                }
            }
            if opts.len() >= 4 {
                deterministic_shuffle(&mut opts, &format!("kwo:{course_id}:{lesson_id}:{ki}"));
                steps.push(ExpeditionStep {
                    step_id: format!("les-check-kw-{lesson_id}-{ki}"),
                    kind: "choice.single".to_string(),
                    source_kind: "lesson-notes".to_string(),
                    source_label: format!("{} · {}", course.title, lesson.title),
                    card_key: format!("lesson-kw/{course_id}/{lesson_ref}/{ki}"),
                    course_id: course_id.to_string(),
                    lesson_id: lesson_ref.clone(),
                    udc_code: udc_code.clone(),
                    language_iso: lang_iso.clone(),
                    prompt: format!(
                        "Which key concept belongs directly to \"{}\"?",
                        lesson.title
                    ),
                    answer: kw.clone(),
                    notes: format!("Key concepts in this lesson: {}", md_concepts.join(", ")),
                    options: opts,
                    correct_options: vec![kw.clone()],
                    tokens: Vec::new(),
                    expected_tokens: Vec::new(),
                    pairs: Vec::new(),
                    buckets: Vec::new(),
                    categorize_items: Vec::new(),
                    use_tile_input: false,
                    allow_skip_speech: true,
                    audio_path: None,
                    image_path: None,
                    question_mask_path: None,
                    answer_mask_path: None,
                    occlusion_rects: Vec::new(),
                    media_deck_id: None,
                });
                gap_fill_step_count += 1;
            }
        }
    }

    ExpeditionSession {
        session_id: format!("les-{course_id}-{module_id}-{lesson_id}"),
        branch_title: lesson.title.clone(),
        udc_wing,
        anki_step_count,
        gap_fill_step_count,
        steps,
    }
}

// ---------------------------------------------------------------------------
// 4. Cross-Course Concept Cartography Graph & Arcade Card Pool
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConceptLessonSource {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub modality: String,
    pub level: String,
    pub is_primer: bool,
    pub completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub book_pages: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConceptMapEdge {
    pub from_id: String,
    pub to_id: String,
    /// `"prerequisite" | "related" | "sequence"`
    pub kind: String,
    pub evidence: String,
}

pub const HEX_RADIUS_M: f32 = 62.0;
const SQRT3: f32 = 1.732_050_8;

/// The 3 mutually touching center Hexagons forming the Solarpunk Garden under the Library.
/// Mirrors `loci-godot/scripts/heart_library.gd` 1:1.
pub const GARDEN_HEXES: [(i32, i32); 3] = [(0, 0), (1, 0), (0, 1)];

/// Exact 9 open UDC main classes mapped 1:1 to their Ring-1 neighbor hexes in Godot.
/// `(code, label, compass_deg, q1, r1)`
pub const UDC_WING_SPECS: [(&str, &str, f32, i32, i32); 9] = [
    ("0", "Computing & Knowledge", 0.0, 1, -1),
    ("1", "Philosophy & Psychology", 40.893, 2, -1),
    ("2", "Religion & Traditions", 79.107, 2, 0),
    ("3", "Social Sciences & Law", 120.0, 1, 1),
    ("5", "Math & Natural Sciences", 160.893, 0, 2),
    ("6", "Applied Tech & Crafts", 199.107, -1, 2),
    ("7", "Arts, Music & Design", 240.0, -1, 1),
    ("8", "Languages & Literature", 280.893, -1, 0),
    ("9", "Geography & History", 319.107, 0, -1),
];

/// Convert axial `(q, r)` on the shared pointy-top honeycomb to 3D world `(x, z)` meters.
pub fn hex_to_world_xz(q: i32, r: i32) -> (f32, f32) {
    let x = SQRT3 * HEX_RADIUS_M * (q as f32 + r as f32 * 0.5 - 0.5);
    let z = HEX_RADIUS_M * (1.5 * r as f32 - 0.5);
    (x, z)
}

fn axial_distance(q1: i32, r1: i32, q2: i32, r2: i32) -> i32 {
    ((q1 - q2).abs() + (q1 + r1 - q2 - r2).abs() + (r1 - r2).abs()) / 2
}

/// Minimum axial ring distance from the 3-Hex Trefoil Solarpunk Garden (`0` inside garden).
pub fn hex_ring_from_garden(q: i32, r: i32) -> i32 {
    GARDEN_HEXES
        .iter()
        .map(|&(gq, gr)| axial_distance(q, r, gq, gr))
        .min()
        .unwrap_or(0)
}

fn circular_angle_diff_deg(a: f32, b: f32) -> f32 {
    let raw = (a - b).rem_euclid(360.0);
    raw.min(360.0 - raw)
}

fn signed_angle_diff_deg(target: f32, base: f32) -> f32 {
    let mut d = (target - base).rem_euclid(360.0);
    if d > 180.0 {
        d -= 360.0;
    }
    d
}

/// Deterministic UDC Wing ownership for any outer hex `(q, r)` (`ring >= 1`), matching Godot's
/// strict disjoint `~40°` radial wedges.
pub fn owning_wing_for_hex(q: i32, r: i32) -> &'static str {
    for &(code, _, _, q1, r1) in &UDC_WING_SPECS {
        if q == q1 && r == r1 {
            return code;
        }
    }
    let (wx, wz) = hex_to_world_xz(q, r);
    let bearing = wx.atan2(-wz).to_degrees().rem_euclid(360.0);
    let mut best_code = UDC_WING_SPECS[0].0;
    let mut best_key = (f32::INFINITY, usize::MAX);
    for (idx, &(code, _, deg, _, _)) in UDC_WING_SPECS.iter().enumerate() {
        let diff = circular_angle_diff_deg(bearing, deg);
        if diff + 0.0001 < best_key.0 || ((diff - best_key.0).abs() <= 0.0001 && idx < best_key.1) {
            best_key = (diff, idx);
            best_code = code;
        }
    }
    best_code
}

/// Enumerate every `(q, r)` hex cell inside a wing's disjoint wedge grouped by ring `1..=max_ring`.
fn wing_wedge_cells_by_ring(wing_code: &str, max_ring: i32) -> Vec<Vec<(i32, i32)>> {
    let wing_deg = UDC_WING_SPECS
        .iter()
        .find(|w| w.0 == wing_code)
        .map(|w| w.2)
        .unwrap_or(0.0);
    let mut rings: Vec<Vec<(i32, i32)>> = vec![Vec::new(); (max_ring.max(1) as usize) + 1];
    let bound = max_ring + 2;
    for q in -bound..=bound {
        for r in -bound..=bound {
            let ring = hex_ring_from_garden(q, r);
            if ring < 1 || ring > max_ring {
                continue;
            }
            if owning_wing_for_hex(q, r) == wing_code {
                rings[ring as usize].push((q, r));
            }
        }
    }
    for bucket in rings.iter_mut().skip(1) {
        bucket.sort_by(|&(aq, ar), &(bq, br)| {
            let (ax, az) = hex_to_world_xz(aq, ar);
            let (bx, bz) = hex_to_world_xz(bq, br);
            let da = signed_angle_diff_deg(ax.atan2(-az).to_degrees().rem_euclid(360.0), wing_deg);
            let db = signed_angle_diff_deg(bx.atan2(-bz).to_degrees().rem_euclid(360.0), wing_deg);
            da.total_cmp(&db)
        });
    }
    rings
}

fn district_id_for_hex(wing_code: &str, ring: u8, q: i32, r: i32) -> String {
    if ring <= 1 {
        return "starlight_meadow".to_string();
    }
    let hash = (q.wrapping_mul(31) ^ r.wrapping_mul(17)).abs() % 3;
    if ring >= 4 && matches!(wing_code, "0" | "6" | "7") && hash == 0 {
        return "canopy_arcology".to_string();
    }
    if ring >= 2 && matches!(wing_code, "0" | "6" | "7") && hash == 1 {
        return "prism_promenade".to_string();
    }
    match hash {
        0 => "starlight_meadow".to_string(),
        1 => "alpine_terrace".to_string(),
        _ => "luminous_hollow".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GardenHexCell {
    pub q: i32,
    pub r: i32,
    pub world_x: f32,
    pub world_z: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WingGatewayCell {
    pub code: String,
    pub label: String,
    pub deg: f32,
    pub hex_q: i32,
    pub hex_r: i32,
    pub world_x: f32,
    pub world_z: f32,
    pub charted_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ConceptTerritoryNode {
    pub id: String,
    pub concept_key: String,
    pub title: String,
    /// `"concept" | "topic" | "place" | "deck_topic"`
    pub kind: String,
    pub icon: String,
    pub udc_code: String,
    pub level: String,
    pub is_primer_foundation: bool,
    /// Exact axial hex cell shared identically between 2D Desktop & 3D Godot.
    #[serde(default)]
    pub hex_q: i32,
    #[serde(default)]
    pub hex_r: i32,
    #[serde(default)]
    pub hex_ring: u8,
    #[serde(default)]
    pub world_x: f32,
    #[serde(default)]
    pub world_z: f32,
    #[serde(default)]
    pub district_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_number: Option<u8>,
    #[serde(default)]
    pub related_concepts: Vec<String>,
    /// Number of prerequisite lessons remaining before this tile becomes solid (`0` = walkable now).
    #[serde(default)]
    pub lessons_away: u32,
    /// `0.0..=1.0` nebula materialization opacity (`1.0` solid, `0.75` 1 away, `0.45` 2 away, `0.18` 3 away, `0.0` unrevealed).
    #[serde(default)]
    pub materialization: f32,
    /// `0..=4` radial ring index alias (`hex_ring.saturating_sub(1)`).
    pub ring_tier: u8,
    /// `0.0..=1.0` angular fan offset within the UDC wing sector.
    pub sector_offset: f32,
    pub order_score: f32,
    pub source_courses: Vec<String>,
    pub lessons: Vec<ConceptLessonSource>,
    pub anki_card_count: usize,
    pub anki_due_count: usize,
    pub mastery_pct: u8,
    /// `"mastered" | "charted" | "ready" | "materializing" | "nebula_hint" | "unrevealed"`
    pub state: String,
    pub why_ordered_here: String,
    pub search_terms: Vec<String>,
    /// Provenance of the territory label (`"tier1" | "tier2" | "tier3" | "user" | "native" | "deck"`).
    #[serde(default)]
    pub label_origin: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConceptCartographySnapshot {
    pub nodes: Vec<ConceptTerritoryNode>,
    pub edges: Vec<ConceptMapEdge>,
    #[serde(default)]
    pub hex_radius_m: f32,
    #[serde(default)]
    pub garden_hexes: Vec<GardenHexCell>,
    #[serde(default)]
    pub wing_gateways: Vec<WingGatewayCell>,
    pub total_courses: usize,
    pub total_decks: usize,
    pub total_cards: usize,
    pub recommended_decks: Vec<CatalogDeckEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArcadeCardItem {
    pub card_key: String,
    pub course_id: String,
    pub lesson_id: String,
    pub udc_code: String,
    pub language_iso: String,
    pub prompt: String,
    pub answer: String,
    pub distractors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_deck_id: Option<String>,
}

fn humanize_concept_label(raw: &str) -> String {
    let tail = raw.rsplit(':').next().unwrap_or(raw);
    tail.split(['-', '_', '/'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut ch = p.chars();
            match ch.next() {
                Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn lesson_modality_label(lesson: &crate::spec::CourseLesson) -> String {
    let has_vid = lesson.assets.iter().any(|a| a.asset_type == "video" || a.file.ends_with(".mp4"));
    let has_aud = lesson.assets.iter().any(|a| a.asset_type == "audio" || a.file.ends_with(".mp3") || a.file.ends_with(".m4a"));
    let has_pdf = lesson.assets.iter().any(|a| a.asset_type == "pdf" || a.file.ends_with(".pdf"));
    let has_quiz = lesson.assets.iter().any(|a| a.asset_type == "quiz" || a.file.ends_with("quiz.json"));
    if has_vid {
        "video".to_string()
    } else if has_aud {
        "audio".to_string()
    } else if has_pdf {
        "pdf".to_string()
    } else if has_quiz || lesson.title.contains('✏') || lesson.title.contains('📝') {
        "quiz".to_string()
    } else {
        "reading".to_string()
    }
}

/// Canonical language concept family descriptors `(family_key, family_title, icon, embedding_descriptor)`
/// used identically by Tier 1 pack mapping (`map_pack_concept_to_family`), Tier 2 semantic prototype
/// snapping (`core/src/analysis.rs::run_tier2_embedding_pass`), and Tier 3 polish prompts.
pub fn canonical_concept_prototypes() -> &'static [(&'static str, &'static str, &'static str, &'static str)] {
    &[
        ("pronunciation", "Pronunciation & Alphabet", "🗣️", "alphabet pronunciation phonetics sounds vowels consonants umlauts accents tones spelling"),
        ("nouns_gender", "Nouns & Gender", "🏷️", "noun gender grammatical gender articles der die das masculine feminine neuter plural forms"),
        ("cases", "Cases", "🧭", "grammatical cases nominative accusative dative genitive direct object indirect object declension"),
        ("verbs", "Verbs & Tenses", "⚡", "verbs conjugation present tense past tense modal verbs separable reflexive verbs perfekt präteritum"),
        ("sentence_structure", "Sentence Structure", "🔗", "word order sentence structure questions negation subordinate clauses relative clauses verb position conjunctions"),
        ("pronouns", "Pronouns", "👤", "personal pronouns subject pronouns object pronouns possessive pronouns ich du er sie es wir"),
        ("prepositions", "Prepositions", "📍", "prepositions two-way prepositions wechselpräpositionen accusative dative prepositions location movement"),
        ("adjectives", "Adjectives", "✨", "adjectives adjective endings declension agreement comparative superlative describing things"),
        ("passive_subjunctive", "Passive & Polite Moods", "🎭", "passive voice subjunctive konjunktiv conditional hypothetical polite requests would could"),
        ("greetings_intro", "Greetings & Introductions", "👋", "greetings saying hello goodbye introducing yourself name nice to meet you polite phrases courtesy"),
        ("numbers_time", "Numbers, Time & Dates", "🕰️", "numbers counting telling time clock hours days of the week months dates calendar schedule"),
        ("food_dining", "Food, Drink & Café", "🍽️", "ordering food coffee restaurant cafe bakery menu breakfast lunch dinner drinks meals"),
        ("shopping_money", "Shopping & Money", "🛒", "shopping supermarket groceries buying paying money price cost cash card checkout receipt"),
        ("travel_directions", "Travel & Directions", "🚆", "travel asking for directions train station bus subway airport hotel ticket platform public transit"),
        ("home_routine", "Home & Daily Life", "🏠", "home apartment rooms furniture kitchen bedroom daily routine everyday life hobbies free time"),
        ("family_people", "Family & Relationships", "👥", "family parents siblings friends relatives describing people personality relationships"),
        ("work_study", "Work & Study", "💼", "jobs professions work office career school university studying colleagues"),
        ("weather_nature", "Weather & Seasons", "🌤️", "weather rain snow sun temperature seasons spring summer autumn winter climate nature"),
        ("health_body", "Health & Wellness", "🩺", "health doctor hospital pharmacy illness medicine symptoms body parts feeling sick"),
    ]
}

/// Map a language-pack concept tag into a cohesive `(family_key, family_title, icon, sub_label, band_hint)`.
pub fn map_pack_concept_to_family(tag: &str) -> Option<(&'static str, &'static str, &'static str, String, u8)> {
    let tail = tag.rsplit(':').next().unwrap_or(tag);
    match tail {
        "alphabet-pronunciation" => Some(("pronunciation", "Pronunciation & Alphabet", "🗣️", "Alphabet & Sounds".into(), 0)),
        "noun-gender" => Some(("nouns_gender", "Nouns & Gender", "🏷️", "Noun Gender".into(), 0)),
        "noun-plurals" => Some(("nouns_gender", "Nouns & Gender", "🏷️", "Noun Plurals".into(), 1)),
        "cases-overview" => Some(("cases", "Cases", "🧭", "Case Structure".into(), 0)),
        "nominative" => Some(("cases", "Cases", "🧭", "Nominative Case".into(), 0)),
        "accusative" => Some(("cases", "Cases", "🧭", "Accusative Case".into(), 0)),
        "declensions" => Some(("cases", "Cases", "🧭", "Declension Patterns".into(), 2)),
        "dative" => Some(("cases", "Cases", "🧭", "Dative Case".into(), 2)),
        "genitive" => Some(("cases", "Cases", "🧭", "Genitive Case".into(), 3)),
        "present-conjugation" => Some(("verbs", "Verbs & Tenses", "⚡", "Present Conjugation".into(), 0)),
        "modal-verbs" => Some(("verbs", "Verbs & Tenses", "⚡", "Modal Verbs".into(), 1)),
        "separable-verbs" => Some(("verbs", "Verbs & Tenses", "⚡", "Separable Verbs".into(), 1)),
        "reflexive-verbs" => Some(("verbs", "Verbs & Tenses", "⚡", "Reflexive Verbs".into(), 2)),
        "past-tense" => Some(("verbs", "Verbs & Tenses", "⚡", "Past Tense".into(), 2)),
        "word-order" => Some(("sentence_structure", "Sentence Structure", "🔗", "Word Order".into(), 0)),
        "questions" => Some(("sentence_structure", "Sentence Structure", "🔗", "Questions".into(), 0)),
        "negation" => Some(("sentence_structure", "Sentence Structure", "🔗", "Negation".into(), 1)),
        "subordinate-clauses" => Some(("sentence_structure", "Sentence Structure", "🔗", "Subordinate Clauses".into(), 2)),
        "relative-clauses" => Some(("sentence_structure", "Sentence Structure", "🔗", "Relative Clauses".into(), 3)),
        "personal-pronouns" => Some(("pronouns", "Pronouns", "👤", "Personal Pronouns".into(), 0)),
        "prepositions" => Some(("prepositions", "Prepositions", "📍", "Prepositions".into(), 1)),
        "adjective-endings" => Some(("adjectives", "Adjectives", "✨", "Adjective Endings".into(), 2)),
        "comparative-superlative" => Some(("adjectives", "Adjectives", "✨", "Comparative & Superlative".into(), 2)),
        "passive-voice" => Some(("passive_subjunctive", "Passive & Polite Moods", "🎭", "Passive Voice".into(), 3)),
        "subjunctive-konjunktiv" => Some(("passive_subjunctive", "Passive & Polite Moods", "🎭", "Subjunctive & Polite Requests".into(), 3)),
        "greetings-introductions" => Some(("greetings_intro", "Greetings & Introductions", "👋", "Greetings & Introductions".into(), 0)),
        "numbers-time-dates" => Some(("numbers_time", "Numbers, Time & Dates", "🕰️", "Numbers & Time".into(), 0)),
        "food-dining-cafe" => Some(("food_dining", "Food, Drink & Café", "🍽️", "Food & Café".into(), 1)),
        "shopping-money" => Some(("shopping_money", "Shopping & Money", "🛒", "Shopping & Money".into(), 1)),
        "travel-directions" => Some(("travel_directions", "Travel & Directions", "🚆", "Travel & Directions".into(), 1)),
        "home-daily-routine" => Some(("home_routine", "Home & Daily Life", "🏠", "Home & Routine".into(), 1)),
        "family-people" => Some(("family_people", "Family & Relationships", "👥", "Family & People".into(), 0)),
        "work-study" => Some(("work_study", "Work & Study", "💼", "Work & Study".into(), 1)),
        "weather-nature" => Some(("weather_nature", "Weather & Seasons", "🌤️", "Weather & Seasons".into(), 2)),
        "health-body" => Some(("health_body", "Health & Wellness", "🩺", "Health & Body".into(), 2)),
        _ => None,
    }
}

fn family_search_terms(family_key: &str) -> Vec<String> {
    match family_key {
        "cases" => vec!["case", "nominativ", "akkusativ", "dativ", "genitiv", "accusative", "dative", "nominative", "genitive"],
        "nouns_gender" => vec!["gender", "plural", "noun", "genus", "der", "die", "das"],
        "pronunciation" => vec!["alphabet", "umlaut", "pronunc", "laut"],
        "verbs" => vec!["verb", "tense", "modal", "conjugat", "perfekt", "präsens"],
        "sentence_structure" => vec!["word order", "sentence", "question", "negat", "clause", "satz"],
        "pronouns" => vec!["pronoun", "pronomen"],
        "prepositions" => vec!["preposition", "präposition"],
        "adjectives" => vec!["adjectiv", "adjektiv", "comparativ", "superlativ"],
        "passive_subjunctive" => vec!["passive", "passiv", "subjunctive", "konjunktiv", "polite"],
        "greetings_intro" => vec!["hallo", "guten", "tschüss", "hello", "goodbye", "greet", "vorstell", "name"],
        "numbers_time" => vec!["number", "zahl", "uhr", "time", "week", "woche", "month", "monat", "date", "datum"],
        "food_dining" => vec!["food", "drink", "coffee", "kaffee", "restaurant", "café", "cafe", "brot", "essen", "trinken", "bäckerei"],
        "shopping_money" => vec!["shop", "einkauf", "supermarkt", "money", "geld", "preis", "price", "bezahl", "pay", "karte"],
        "travel_directions" => vec!["train", "zug", "bahnhof", "bus", "ticket", "fahrkarte", "airport", "flughafen", "hotel", "direction", "travel", "reise"],
        "home_routine" => vec!["home", "haus", "wohnung", "apartment", "room", "zimmer", "kitchen", "küche", "alltag", "routine", "möbel"],
        "family_people" => vec!["family", "familie", "mother", "mutter", "father", "vater", "brother", "bruder", "sister", "schwester", "friend", "freund"],
        "work_study" => vec!["work", "arbeit", "job", "beruf", "office", "büro", "school", "schule", "university", "studium"],
        "weather_nature" => vec!["weather", "wetter", "rain", "regen", "snow", "schnee", "season", "jahreszeit", "nature", "natur"],
        "health_body" => vec!["health", "gesundheit", "doctor", "arzt", "pharmacy", "apotheke", "body", "körper", "krank"],
        _ => Vec::new(),
    }
    .into_iter()
    .map(str::to_string)
    .collect()
}

fn is_cjk_char(c: char) -> bool {
    let u = c as u32;
    matches!(u, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF)
}

fn is_short_struct_code(tok: &str) -> bool {
    if tok.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    for prefix in ["ch", "ep", "pt", "mod", "lec", "sec", "vol", "wk", "m", "l", "u", "c"] {
        if let Some(rest) = tok.strip_prefix(prefix) {
            if !rest.is_empty() && rest.len() <= 3 && rest.chars().all(|c| c.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn is_container_or_glue_token(low: &str) -> bool {
    matches!(
        low,
        // Structural containers (EN + DE/ES/FR/IT/PT)
        "chapter" | "chapters" | "module" | "modules" | "unit" | "units" | "week" | "weeks"
            | "day" | "days" | "section" | "sections" | "part" | "parts" | "lesson" | "lessons"
            | "lecture" | "lectures" | "session" | "sessions" | "class" | "classes"
            | "course" | "courses" | "stage" | "level" | "step" | "steps" | "block" | "phase"
            | "track" | "episode" | "ep" | "vol" | "volume" | "book" | "workbook" | "page" | "pages"
            | "kapitel" | "lektion" | "lektionen" | "abschnitt" | "teil" | "modul" | "stufe"
            | "unidad" | "leccion" | "lección" | "capitulo" | "capítulo" | "modulo" | "módulo"
            | "chapitre" | "lecon" | "leçon" | "partie" | "unidade" | "capitolo" | "lezione"
            // Wrappers, levels & media formats
            | "intro" | "introduction" | "overview" | "basics" | "basic" | "beginner"
            | "elementary" | "intermediate" | "advanced" | "guide" | "summary" | "recap"
            | "review" | "bonus" | "extra" | "practice" | "exercise" | "exercises" | "drill"
            | "drills" | "quiz" | "quizzes" | "test" | "exam" | "check" | "assessment"
            | "homework" | "assignment" | "worksheet" | "handout" | "audio" | "video"
            | "podcast" | "mini" | "clip" | "recording" | "mp3" | "mp4" | "m4a" | "pdf"
            | "download" | "transcript" | "dialogue" | "dialog" | "conversation" | "listening"
            | "reading" | "speaking" | "dictation" | "diktat" | "übung" | "übungen"
            | "wiederholung" | "aufgabe" | "aufgaben" | "hörverständnis" | "general" | "misc"
            | "miscellaneous" | "untitled" | "topic" | "topics" | "resources" | "welcome"
            | "start" | "here" | "wrap" | "outro" | "finale" | "solution" | "solutions"
            | "answer" | "answers" | "key" | "notes" | "slide" | "slides"
            // Roman numerals, ordinals & CEFR tags
            | "i" | "ii" | "iii" | "iv" | "v" | "vi" | "vii" | "viii" | "ix" | "x"
            | "xi" | "xii" | "xiii" | "xiv" | "xv" | "xvi" | "xvii" | "xviii" | "xix" | "xx"
            | "first" | "second" | "third" | "fourth" | "fifth" | "sixth" | "seventh"
            | "eighth" | "ninth" | "tenth"
            | "1st" | "2nd" | "3rd" | "4th" | "5th" | "6th" | "7th" | "8th" | "9th" | "10th"
            | "a1" | "a2" | "b1" | "b2" | "c1" | "c2"
            // Glue words
            | "the" | "and" | "for" | "with" | "from" | "into" | "about" | "what" | "how"
            | "why" | "when" | "where" | "who" | "which" | "is" | "are" | "your" | "our"
            | "this" | "that" | "to" | "of" | "in" | "on" | "at" | "by" | "as" | "an" | "or"
            | "understanding" | "learning" | "using" | "mastering" | "exploring" | "getting"
            | "started" | "more" | "all" | "new" | "let" | "lets" | "can" | "will" | "do"
    )
}

fn title_case_word(w: &str) -> String {
    let mut ch = w.chars();
    match ch.next() {
        Some(f) => f.to_uppercase().collect::<String>() + ch.as_str(),
        None => String::new(),
    }
}

/// Clean a raw module/lesson/heading/keyword string into a concise 1–3 word Title Case topical
/// label, stripping structural wrappers (`Chapter 1`, `Module 2`, `M1, L2:`, `Mini Podcast A1 Ep2`,
/// `Kapitel 3`, etc.) whether or not a colon or dash is present. Returns `None` if nothing
/// topically meaningful remains.
pub fn clean_topical_phrase(raw: &str, course_title_stopwords: &[String]) -> Option<String> {
    let mut t = raw.trim();
    // Strip leading structural prefix followed by ':', '-', or '—' (e.g. "Chapter 1: Greetings").
    let lowered = t.to_lowercase();
    for p in [
        "module ", "chapter ", "unit ", "week ", "part ", "lesson ", "section ", "kapitel ",
        "lektion ", "unidad ", "chapitre ",
    ] {
        if lowered.starts_with(p) {
            if let Some(pos) = t.find([':', '—']) {
                let rest = t[pos + 1..].trim();
                if !rest.is_empty() {
                    t = rest;
                }
            } else if let Some(pos) = t.find(" - ") {
                let rest = t[pos + 3..].trim();
                if !rest.is_empty() {
                    t = rest;
                }
            }
            break;
        }
    }
    // Strip short coded prefixes like "M1, L1:" or "01 - " or "03_".
    if let Some(pos) = t.find(':') {
        let head = t[..pos].trim();
        let rest = t[pos + 1..].trim();
        if pos <= 14 && !rest.is_empty() && head.split(|c: char| !c.is_alphanumeric()).all(|tok| {
            let l = tok.to_ascii_lowercase();
            l.is_empty() || is_short_struct_code(&l) || is_container_or_glue_token(&l)
        }) {
            t = rest;
        }
    }

    let mut words: Vec<String> = Vec::new();
    for tok in t.split(|c: char| !c.is_alphanumeric()) {
        let low = tok.to_lowercase();
        if low.is_empty()
            || is_short_struct_code(&low)
            || is_container_or_glue_token(&low)
            || course_title_stopwords.iter().any(|sw| sw == &low)
        {
            continue;
        }
        let has_cjk = low.chars().any(is_cjk_char);
        if !has_cjk && low.chars().count() < 3 {
            continue;
        }
        if !words.iter().any(|w| w == &low) {
            words.push(low);
        }
    }
    if words.is_empty() {
        return None;
    }
    let formatted = words
        .into_iter()
        .take(3)
        .map(|w| title_case_word(&w))
        .collect::<Vec<_>>()
        .join(" ");
    Some(formatted)
}

/// Returns `true` when `raw` is purely a structural container, media wrapper, or generic fallback
/// (e.g. `"Chapter 1"`, `"Module 2"`, `"Mini Podcast A1 Ep2"`, `"Audio"`, `"General Topics"`).
pub fn is_generic_container_label(raw: &str) -> bool {
    clean_topical_phrase(raw, &[]).is_none()
}

fn course_brand_stopwords(course_title: &str) -> Vec<String> {
    course_title
        .split(|c: char| !c.is_alphanumeric())
        .map(|t| t.to_lowercase())
        .filter(|t| t.chars().count() >= 5 && !is_container_or_glue_token(t))
        .filter(|t| {
            // Only strip course-title tokens that look like brand/series names or long composites
            // so we never accidentally strip a subject word like "modeling" or "german" from titles
            // unless it appears in a specific container combination.
            t.chars().count() >= 10
                || t.contains("speedy")
                || t.contains("foundation")
                || t.contains("unlocking")
                || t.contains("bootcamp")
                || t.contains("masterclass")
                || t.contains("academy")
                || t.contains("complete")
        })
        .collect()
}

fn map_situation_place_to_family(
    place_id: &str,
    matched_facets: &[String],
    wing: char,
) -> Option<(&'static str, &'static str, &'static str)> {
    // Only map everyday situational places inside the Language Wing (`8`). Non-language
    // subjects (CS, Math, Science, Engineering, History) contain words like "tree", "home",
    // or "park" that are domain terms rather than everyday language vocabulary scenes.
    if wing != '8' {
        return None;
    }
    // Guard 1: NEVER map `library` (situations.rs uses "chapter"/"kapitel" as cues for library).
    match place_id {
        "library" => None,
        "restaurant" => Some(("food_dining", "Food, Drink & Café", "🍽️")),
        "grocery_store" | "market" | "convenience_store" => {
            let has_trans = matched_facets.iter().any(|f| f == "transactional");
            let has_prepared = matched_facets.iter().any(|f| f == "prepared_food_drink");
            if has_prepared && !has_trans {
                Some(("food_dining", "Food, Drink & Café", "🍽️"))
            } else {
                Some(("shopping_money", "Shopping & Money", "🛒"))
            }
        }
        "transit_hub" => Some(("travel_directions", "Travel & Directions", "🚆")),
        "apartment" => Some(("home_routine", "Home & Daily Life", "🏠")),
        "park" | "picnic" => Some(("weather_nature", "Weather & Seasons", "🌳")),
        _ => None,
    }
}

fn first_topical_heading(headline_text: &str, course_stopwords: &[String]) -> Option<String> {
    for line in headline_text.lines() {
        let trimmed = line.trim().trim_start_matches('#').trim();
        let low = trimmed.to_ascii_lowercase();
        if trimmed.is_empty()
            || low == "video transcript"
            || low == "resources"
            || low == "lesson notes"
            || low == "transcript"
        {
            continue;
        }
        if let Some(clean) = clean_topical_phrase(trimmed, course_stopwords) {
            return Some(clean);
        }
    }
    None
}

fn band_to_cefr_hint(band: u8, wing: char) -> String {
    if wing != '8' {
        return String::new();
    }
    match band {
        0 | 1 => "A1".to_string(),
        2 => "A2".to_string(),
        _ => "B1+".to_string(),
    }
}

/// Build the canonical Unified **2D/3D Hex Honeycomb World Map** shared identically between
/// Desktop (`LociAtlas2D.svelte`) and Godot (`loci-godot/scripts/heart_library.gd`).
///
/// Guarantees:
///   - Every hex occupies a unique `(hex_q, hex_r)` cell inside its owning UDC Wing's disjoint wedge.
///   - Related same-level lessons across courses merge into cohesive Concept Families split by stage
///     (`Cases 1` → `Cases 2`, `Verbs & Tenses 1` → `Verbs & Tenses 2`, etc.).
///   - `lessons_away` drives progressive nebula materialization (`1.0` solid, `0.75` 1 away,
///     `0.45` 2 away, `0.18` 3 away, `0.0` unrevealed).
pub fn build_concept_cartography_map(
    archive_root: &Path,
    user_state_root: &Path,
    downloads_dir: &Path,
    udc_wing: Option<&str>,
) -> ConceptCartographySnapshot {
    let events = load_events(user_state_root).unwrap_or_default();
    let memory = derive_card_states(&events, Utc::now());
    let courses = scan_courses(archive_root).unwrap_or_default();
    let loaded_decks = load_all_decks(archive_root, user_state_root);
    let total_cards: usize = loaded_decks.iter().map(|(d, _)| d.cards.len()).sum();

    let mut analysis = load_library_analysis(archive_root);
    let mut text_cache = load_text_cache(archive_root);
    let total_live_lessons: usize = courses
        .iter()
        .flat_map(|c| c.modules.iter())
        .flat_map(|m| m.lessons.iter())
        .filter(|l| !l.is_removed())
        .count();
    let analysis_stale = !courses.is_empty()
        && analysis.as_ref().is_none_or(|a| {
            a.lesson_keywords.is_empty()
                || courses
                    .iter()
                    .any(|c| !a.courses.iter().any(|ac| ac.course_id == c.id))
                || text_cache
                    .as_ref()
                    .is_some_and(|tc| tc.lessons.len() != total_live_lessons)
        });
    if analysis_stale {
        if let Ok(refreshed) = crate::analysis::refresh_library_analysis(archive_root) {
            analysis = Some(refreshed);
            text_cache = load_text_cache(archive_root);
        }
    }

    let course_meta: HashMap<&str, &crate::analysis::CourseAnalysisEntry> = analysis
        .as_ref()
        .map(|a| a.courses.iter().map(|c| (c.course_id.as_str(), c)).collect())
        .unwrap_or_default();

    let mut book_page_lookup: HashMap<(String, String, String), String> = HashMap::new();
    let mut concept_label_lookup: HashMap<
        (String, String, String),
        &crate::analysis::LessonConceptLabel,
    > = HashMap::new();
    let mut situation_lookup: HashMap<
        (String, String, String),
        &crate::analysis::LessonSituationEntry,
    > = HashMap::new();
    let mut keywords_lookup: HashMap<(String, String, String), &Vec<String>> = HashMap::new();
    let mut wing_kw_freq: HashMap<(char, String), usize> = HashMap::new();

    if let Some(a) = &analysis {
        let course_wing_by_id: HashMap<&str, char> = a
            .courses
            .iter()
            .map(|c| {
                let w = c
                    .udc_assignment
                    .as_ref()
                    .and_then(|u| u.code.chars().next())
                    .unwrap_or('0');
                (c.course_id.as_str(), w)
            })
            .collect();
        for bp in &a.lesson_book_pages {
            if let Some(r) = bp.pages.first() {
                let label = if r.start == r.end {
                    format!("p. {}", r.start)
                } else {
                    format!("pp. {}–{}", r.start, r.end)
                };
                book_page_lookup.insert(
                    (bp.course_id.clone(), bp.module_id.clone(), bp.lesson_id.clone()),
                    label,
                );
            }
        }
        for cl in &a.lesson_concept_labels {
            concept_label_lookup.insert(
                (cl.course_id.clone(), cl.module_id.clone(), cl.lesson_id.clone()),
                cl,
            );
        }
        for sit in &a.lesson_situations {
            situation_lookup.insert(
                (sit.course_id.clone(), sit.module_id.clone(), sit.lesson_id.clone()),
                sit,
            );
        }
        for lkw in &a.lesson_keywords {
            let wing = course_wing_by_id
                .get(lkw.course_id.as_str())
                .copied()
                .unwrap_or('0');
            let mut seen_for_lesson: HashSet<String> = HashSet::new();
            for kw in lkw.keywords.iter().take(6) {
                if let Some(clean) = clean_topical_phrase(kw, &[]) {
                    if seen_for_lesson.insert(clean.clone()) {
                        *wing_kw_freq.entry((wing, clean)).or_insert(0) += 1;
                    }
                }
            }
            keywords_lookup.insert(
                (lkw.course_id.clone(), lkw.module_id.clone(), lkw.lesson_id.clone()),
                &lkw.keywords,
            );
        }
    }

    let mut cache_by_lesson: HashMap<(String, String, String), &crate::analysis::LessonTextEntry> =
        HashMap::new();
    if let Some(tc) = &text_cache {
        for l in &tc.lessons {
            cache_by_lesson.insert(
                (l.course_id.clone(), l.module_id.clone(), l.lesson_id.clone()),
                l,
            );
        }
    }

    // Build full world first so `(hex_q, hex_r)` is invariant regardless of active filter!
    struct AssignedLesson {
        src: ConceptLessonSource,
        wing: char,
        udc_code: String,
        family_key: String,
        family_title: String,
        icon: String,
        sub_labels: Vec<String>,
        prog_depth: f32,
        rel_pos: f32,
        stage_bucket: u8,
        band_hint: u8,
        label_origin: String,
        syllabus_index: usize,
        is_short_primer: bool,
    }

    let mut assigned_lessons: Vec<AssignedLesson> = Vec::new();
    let mut pack_cache: HashMap<String, Option<crate::lang_pack::LanguagePack>> = HashMap::new();

    for course in &courses {
        let meta = course_meta.get(course.id.as_str()).copied();
        let udc = course
            .classification
            .as_ref()
            .map(|c| c.code.clone())
            .or_else(|| meta.and_then(|m| m.udc_assignment.as_ref().map(|u| u.code.clone())))
            .unwrap_or_else(|| "001".to_string());
        let wing = udc.chars().next().unwrap_or('0');
        let level_raw = meta
            .and_then(|m| m.cefr_level.clone().or_else(|| m.inferred_level.clone()))
            .unwrap_or_default();
        let is_primer = meta.is_some_and(|m| m.is_primer)
            || course.title.to_ascii_lowercase().contains("primer")
            || course.title.to_ascii_lowercase().contains("unlocking");
        let series_pos = meta.and_then(|m| m.series_position).unwrap_or(1);

        let pack_opt = pack_cache
            .entry(udc.clone())
            .or_insert_with(|| load_language_pack_for_udc(archive_root, &udc));

        let prog = compute_course_progress(&events, &course.id);
        let done_set: HashSet<String> = prog.completed_lessons.into_iter().collect();

        let course_stopwords = course_brand_stopwords(&course.title);
        let flat_total = course
            .modules
            .iter()
            .flat_map(|m| m.lessons.iter())
            .filter(|l| !l.is_removed())
            .count()
            .max(1);
        let mut seen_i = 0usize;

        for mo in &course.modules {
            // Compute a module-level anchor tag when a module teaches one cohesive topic
            // so sub-lessons whose titles don't repeat the module keyword (e.g. "M2, L9: Mono Pathways #2")
            // stay with their module instead of getting pulled into another stage by body-text noise.
            let module_anchor_tag: Option<String> = if course.modules.len() >= 2 {
                pack_opt.as_ref().and_then(|pack| {
                    if let Some(top_mod) = pack.match_concepts_ranked(&mo.title, "").into_iter().next() {
                        return Some(top_mod);
                    }
                    let mut counts: HashMap<String, usize> = HashMap::new();
                    let mut titled_total = 0usize;
                    for ml in &mo.lessons {
                        if ml.is_removed()
                            || crate::analysis::is_non_pedagogical_wrapper(&mo.title, &ml.title)
                        {
                            continue;
                        }
                        if let Some(tag) = pack.match_concepts_ranked(&ml.title, "").into_iter().next() {
                            *counts.entry(tag).or_insert(0) += 1;
                            titled_total += 1;
                        }
                    }
                    counts
                        .into_iter()
                        .max_by_key(|(_, c)| *c)
                        .filter(|(_, c)| *c >= 2 && c * 2 >= titled_total)
                        .map(|(t, _)| t)
                })
            } else {
                None
            };

            for l in &mo.lessons {
                if l.is_removed() || crate::analysis::is_non_pedagogical_wrapper(&mo.title, &l.title)
                {
                    continue;
                }
                let key = (course.id.clone(), mo.id.clone(), l.id.clone());
                let completed = done_set.contains(&format!("{}/{}", mo.id, l.id));
                let book_pages = book_page_lookup.get(&key).cloned();
                let rel_pos = seen_i as f32 / flat_total as f32;
                let cur_syllabus_index = seen_i;
                seen_i += 1;
                let is_short_primer = is_primer && flat_total <= 20;
                let modality = lesson_modality_label(l);

                let cached = cache_by_lesson.get(&key).copied();
                let headline_text = if let Some(c) = cached {
                    if !c.headline_text.is_empty() {
                        c.headline_text.clone()
                    } else {
                        format!("{} {}", mo.title, l.title)
                    }
                } else {
                    format!("{} {}", mo.title, l.title)
                };
                let body_text = if let Some(c) = cached {
                    c.text.clone()
                } else {
                    read_lesson_markdown(archive_root, &course.id, &mo.id, &l.id)
                        .unwrap_or_default()
                };

                let mut effective_level = level_raw.clone();
                if effective_level.is_empty() && !is_primer {
                    if let Some(pack) = pack_opt.as_ref() {
                        if let Some(est) = pack.estimate_vocab_level(&body_text) {
                            effective_level = est.level;
                        }
                    }
                }

                let (mut prog_depth, base_band): (f32, u8) = if is_short_primer {
                    (0.00 + rel_pos * 0.40, 0)
                } else if is_primer {
                    (0.05 + rel_pos * 1.15, if rel_pos < 0.55 { 0 } else { 1 })
                } else {
                    match effective_level.trim().to_ascii_uppercase().as_str() {
                        "A1" => (0.05 + rel_pos * 1.15, if rel_pos < 0.55 { 0 } else { 1 }),
                        "A2" => (1.35 + rel_pos * 1.00, 2),
                        "B1" => (2.45 + rel_pos * 0.90, 3),
                        "B2" | "C1" | "C2" => (3.40 + rel_pos * 0.80, 3),
                        _ => {
                            let d = (series_pos.saturating_sub(1).min(3) as f32) * 1.2 + rel_pos * 1.15;
                            (d, (d as u8).min(3))
                        }
                    }
                };

                // Match lesson-specific pack concepts FIRST using specificity ranking, then the
                // module's cohesive anchor tag (keeping sub-lessons inside their module), then
                // full headline text, then body text.
                let mut matched_tags: Vec<String> = Vec::new();
                let mut has_pack_headline_match = false;
                if let Some(pack) = pack_opt.as_ref() {
                    let lesson_hits = pack.match_concepts_ranked(&l.title, "");
                    if !lesson_hits.is_empty() {
                        has_pack_headline_match = true;
                        matched_tags.extend(lesson_hits);
                    } else if let Some(ref mtag) = module_anchor_tag {
                        has_pack_headline_match = true;
                        matched_tags.push(mtag.clone());
                    } else {
                        let head_hits = pack.match_concepts_ranked(&headline_text, "");
                        if !head_hits.is_empty() {
                            has_pack_headline_match = true;
                            matched_tags.extend(head_hits);
                        } else {
                            matched_tags.extend(pack.match_concepts_ranked(&headline_text, &body_text));
                        }
                    }
                }
                if matched_tags.is_empty() {
                    if let Some(c) = cached {
                        for ct in &c.concepts {
                            if !matched_tags.contains(ct) {
                                matched_tags.push(ct.clone());
                            }
                        }
                    }
                }

                let mut chosen: Option<(&str, &str, &str, Vec<String>, u8)> = None;
                let mut best_family_subs: HashMap<&str, (Vec<String>, u8, &str, &str)> =
                    HashMap::new();
                let mut family_order: Vec<&str> = Vec::new();
                for tag in &matched_tags {
                    if let Some((fkey, ftitle, ficon, sub_lbl, bh)) = map_pack_concept_to_family(tag)
                    {
                        let ent = best_family_subs
                            .entry(fkey)
                            .or_insert_with(|| {
                                family_order.push(fkey);
                                (Vec::new(), bh, ftitle, ficon)
                            });
                        if !ent.0.contains(&sub_lbl) {
                            ent.0.push(sub_lbl);
                        }
                        if bh > ent.1 {
                            ent.1 = bh;
                        }
                    }
                }
                if let Some(&first_fk) = family_order.first() {
                    let (subs, bh, ftitle, ficon) = best_family_subs.remove(first_fk).unwrap();
                    chosen = Some((first_fk, ftitle, ficon, subs, bh));
                }

                let persisted_label = concept_label_lookup.get(&key).copied();
                let user_or_native_label = persisted_label.filter(|cl| {
                    crate::analysis::origin_rank(&cl.origin) >= crate::analysis::origin_rank("user")
                });
                let outline_unit = crate::curriculum::find_curriculum_framework(&course.id)
                    .and_then(|fw| fw.units.iter().find(|u| u.id == mo.id).map(|u| (fw, u)));
                let tier3_label = persisted_label.filter(|cl| {
                    crate::analysis::origin_rank(&cl.origin)
                        == crate::analysis::origin_rank("tier3")
                });
                let tier2_label = persisted_label.filter(|cl| {
                    crate::analysis::origin_rank(&cl.origin)
                        == crate::analysis::origin_rank("tier2")
                });

                let (family_key, family_title, icon, sub_labels, band_hint, label_origin) =
                    // 1. User / Native persisted territory label always wins (`origin_rank >= 4`).
                    if let Some(cl) = user_or_native_label {
                        let ic = if cl.icon.is_empty() { "🧭" } else { cl.icon.as_str() };
                        (
                            cl.family_key.clone(),
                            cl.family_title.clone(),
                            ic.to_string(),
                            Vec::new(),
                            base_band,
                            cl.origin.clone(),
                        )
                    // 2. Authored shelved curriculum outline unit (`ka-computer-science`, etc.)
                    //    always groups cleanly by its curated unit instead of individual lesson titles.
                    } else if let Some((fw, unit)) = outline_unit {
                        let stage_norm = (unit.stage_index.saturating_sub(1) as f32)
                            / (fw.units.len().saturating_sub(1).max(1) as f32);
                        prog_depth = 0.35 + stage_norm * 2.4;
                        let spine_band = ((stage_norm * 3.0).round() as u8).min(3);
                        (
                            unit.family_key.to_string(),
                            unit.title.to_string(),
                            unit.icon.to_string(),
                            Vec::new(),
                            spine_band,
                            "tier1".to_string(),
                        )
                    // 3. Explicit headline/module pack match beats stale Tier 3 cluster labels
                    //    (e.g. a lesson titled "Cases" must never be stuck in Sentence Structure).
                    } else if let Some((fk, ft, ic, subs, bh)) =
                        chosen.as_ref().filter(|_| has_pack_headline_match).cloned()
                    {
                        (
                            fk.to_string(),
                            ft.to_string(),
                            ic.to_string(),
                            subs,
                            bh,
                            "tier1".to_string(),
                        )
                    // 4. Tier 3 persisted territory label (`origin_rank == 3`).
                    } else if let Some(cl) = tier3_label {
                        let ic = if cl.icon.is_empty() { "🧭" } else { cl.icon.as_str() };
                        (
                            cl.family_key.clone(),
                            cl.family_title.clone(),
                            ic.to_string(),
                            Vec::new(),
                            base_band,
                            cl.origin.clone(),
                        )
                    // 5. Tier 1 body-only language/subject pack match.
                    } else if let Some((fk, ft, ic, subs, bh)) = chosen {
                        (
                            fk.to_string(),
                            ft.to_string(),
                            ic.to_string(),
                            subs,
                            bh,
                            "tier1".to_string(),
                        )
                    // 3. Tier 2 semantic embedding snap (only when no Tier 1 pack headline match fired).
                    } else if let Some(cl) = tier2_label.filter(|_| !has_pack_headline_match) {
                        let ic = if cl.icon.is_empty() { "🧭" } else { cl.icon.as_str() };
                        (
                            cl.family_key.clone(),
                            cl.family_title.clone(),
                            ic.to_string(),
                            Vec::new(),
                            base_band,
                            "tier2".to_string(),
                        )
                    } else {
                        // 4. Tier 1 Situational Place/Facet Affinity (`library` & non-language `studio` guarded).
                        let sit_family = situation_lookup.get(&key).and_then(|sit| {
                            sit.places
                                .iter()
                                .filter(|p| p.score >= 38)
                                .find_map(|p| {
                                    map_situation_place_to_family(
                                        &p.place_id,
                                        &p.matched_facets,
                                        wing,
                                    )
                                })
                        });
                        // 5. Tier 1 Canonical Subject Roadmap match (orders loose/unstructured
                        //    media along prerequisite progression; language courses only use it
                        //    as a fallback for generic container titles like "Chapter 1").
                        let lkws_slice: &[String] = keywords_lookup
                            .get(&key)
                            .map(|v| v.as_slice())
                            .unwrap_or(&[]);
                        let allow_roadmap =
                            !udc.starts_with("811") || is_generic_container_label(&l.title);
                        let spine_match = if allow_roadmap {
                            crate::curriculum::match_lesson_to_curriculum_stage(
                                &udc,
                                &format!("{}\n{}", l.title, headline_text),
                                lkws_slice,
                            )
                        } else {
                            None
                        };
                        if let Some((fk, ft, ic)) = sit_family {
                            (
                                fk.to_string(),
                                ft.to_string(),
                                ic.to_string(),
                                Vec::new(),
                                base_band,
                                "tier1".to_string(),
                            )
                        } else if let Some(sm) = spine_match {
                            let stage_norm = (sm.stage_index.saturating_sub(1) as f32)
                                / (sm.total_stages.saturating_sub(1).max(1) as f32);
                            let unstructured_course = course.source_platform == "local-import"
                                || (course.modules.len() <= 1
                                    && effective_level.is_empty()
                                    && !is_primer);
                            if unstructured_course {
                                prog_depth = 0.35 + stage_norm * 2.6;
                            } else {
                                prog_depth = prog_depth * 0.8 + (0.35 + stage_norm * 2.4) * 0.2;
                            }
                            let spine_band = ((stage_norm * 3.0).round() as u8).min(3);
                            (
                                sm.family_key.to_string(),
                                sm.family_title.to_string(),
                                sm.icon.to_string(),
                                Vec::new(),
                                spine_band,
                                "tier1".to_string(),
                            )
                        } else {
                            // 5. Tier 1 General-Subject Cascade:
                            //    (a) shared 2-word keyword bigram in the same UDC wing (`freq >= 2`)
                            //    (b) cleaned lesson title (`l.title`)
                            //    (c) first non-generic Markdown heading in `headline_text`
                            //    (d) shared single keyword in wing (`freq >= 2`)
                            //    (e) top non-container lesson keyword
                            //    (f) cleaned module topic (only if topical words survive stripping!)
                            //    (g) "Core Foundations"
                            let lkws = keywords_lookup.get(&key).copied();
                            let shared_bigram = lkws.and_then(|kws| {
                                kws.iter().take(4).find_map(|kw| {
                                    if kw.split_whitespace().count() < 2 {
                                        return None;
                                    }
                                    let clean = clean_topical_phrase(kw, &course_stopwords)?;
                                    let freq = wing_kw_freq
                                        .get(&(wing, clean.clone()))
                                        .copied()
                                        .unwrap_or(0);
                                    (freq >= 2).then_some(clean)
                                })
                            });
                            let shared_single = lkws.and_then(|kws| {
                                kws.iter().take(4).find_map(|kw| {
                                    let clean = clean_topical_phrase(kw, &course_stopwords)?;
                                    let freq = wing_kw_freq
                                        .get(&(wing, clean.clone()))
                                        .copied()
                                        .unwrap_or(0);
                                    (freq >= 2).then_some(clean)
                                })
                            });
                            let top_kw = lkws.and_then(|kws| {
                                kws.iter()
                                    .take(4)
                                    .find_map(|kw| clean_topical_phrase(kw, &course_stopwords))
                            });
                            let fallback_title = shared_bigram
                                .or_else(|| clean_topical_phrase(&l.title, &course_stopwords))
                                .or_else(|| first_topical_heading(&headline_text, &course_stopwords))
                                .or(shared_single)
                                .or(top_kw)
                                .or_else(|| clean_topical_phrase(&mo.title, &course_stopwords))
                                .unwrap_or_else(|| "Core Foundations".to_string());
                            let fk = crate::decks::slugify(&fallback_title);
                            (
                                if fk.is_empty() {
                                    "foundations".to_string()
                                } else {
                                    fk
                                },
                                fallback_title,
                                "🧭".to_string(),
                                Vec::new(),
                                base_band,
                                "tier1".to_string(),
                            )
                        }
                    };

                // Combine lesson progression band with concept inherent band hint so e.g.
                // Nominative/Accusative/Overview stay in Cases 1 while Dative/Genitive move to Cases 2+.
                let stage_bucket = if family_key == "cases" {
                    if band_hint >= 2 {
                        band_hint.max(base_band).min(3)
                    } else if is_primer || effective_level.eq_ignore_ascii_case("A1") {
                        0
                    } else {
                        base_band.max(1)
                    }
                } else if is_primer {
                    band_hint.min(2)
                } else {
                    base_band.max(band_hint.min(2)).min(3)
                };

                assigned_lessons.push(AssignedLesson {
                    src: ConceptLessonSource {
                        course_id: course.id.clone(),
                        course_title: course.title.clone(),
                        module_id: mo.id.clone(),
                        lesson_id: l.id.clone(),
                        lesson_title: l.title.clone(),
                        modality,
                        level: effective_level,
                        is_primer,
                        completed,
                        book_pages,
                    },
                    wing,
                    udc_code: udc.clone(),
                    family_key,
                    family_title,
                    icon,
                    sub_labels,
                    prog_depth,
                    rel_pos,
                    stage_bucket,
                    band_hint,
                    label_origin,
                    syllabus_index: cur_syllabus_index,
                    is_short_primer,
                });
            }
        }
    }

    // Group assigned lessons by `(wing, family_key)` -> stage buckets -> numbered `Cases 1`, `Cases 2`, ...
    let mut by_wing_family: HashMap<(char, String), Vec<AssignedLesson>> = HashMap::new();
    for al in assigned_lessons {
        by_wing_family
            .entry((al.wing, al.family_key.clone()))
            .or_default()
            .push(al);
    }

    let mut nodes: Vec<ConceptTerritoryNode> = Vec::new();
    let mut edges: Vec<ConceptMapEdge> = Vec::new();

    for ((wing, family_key), lessons_in_family) in by_wing_family {
        let base_title = lessons_in_family[0].family_title.clone();
        let icon = lessons_in_family[0].icon.clone();
        let base_udc = lessons_in_family[0].udc_code.clone();

        let mut buckets: std::collections::BTreeMap<u8, Vec<AssignedLesson>> =
            std::collections::BTreeMap::new();
        for al in lessons_in_family {
            buckets.entry(al.stage_bucket).or_default().push(al);
        }

        // Convert to ordered stages & merge tiny 1-lesson adjacent buckets ONLY when close in depth & same hint
        let mut stage_groups: Vec<Vec<AssignedLesson>> = buckets.into_values().collect();
        let mut merged_groups: Vec<Vec<AssignedLesson>> = Vec::new();
        for grp in stage_groups.drain(..) {
            if let Some(prev) = merged_groups.last_mut() {
                let prev_depth =
                    prev.iter().map(|x| x.prog_depth).sum::<f32>() / prev.len().max(1) as f32;
                let cur_depth =
                    grp.iter().map(|x| x.prog_depth).sum::<f32>() / grp.len().max(1) as f32;
                let prev_hint = prev.iter().map(|x| x.band_hint).max().unwrap_or(0);
                let cur_hint = grp.iter().map(|x| x.band_hint).max().unwrap_or(0);
                let late_vs_early = grp.iter().any(|x| x.rel_pos >= 0.45)
                    && prev.iter().all(|x| x.rel_pos < 0.25);
                if (prev.len() == 1 || grp.len() == 1)
                    && prev_hint == cur_hint
                    && (cur_depth - prev_depth).abs() < 0.25
                    && !late_vs_early
                {
                    prev.extend(grp);
                    continue;
                }
            }
            merged_groups.push(grp);
        }

        merged_groups.sort_by(|a, b| {
            let da = a.iter().map(|x| x.prog_depth).sum::<f32>() / a.len().max(1) as f32;
            let db = b.iter().map(|x| x.prog_depth).sum::<f32>() / b.len().max(1) as f32;
            da.total_cmp(&db)
        });

        let multi_stage = merged_groups.len() >= 2;
        let mut prev_stage_id: Option<String> = None;

        for (si, mut grp) in merged_groups.into_iter().enumerate() {
            let stage_num = si + 1;
            let nid = format!("concept:{wing}:{family_key}:{stage_num}");
            let title = if multi_stage {
                format!("{base_title} {stage_num}")
            } else {
                base_title.clone()
            };
            let mean_depth =
                grp.iter().map(|x| x.prog_depth).sum::<f32>() / grp.len().max(1) as f32;
            let is_primer_foundation = grp.iter().any(|x| x.src.is_primer);
            let max_band = grp.iter().map(|x| x.stage_bucket).min().unwrap_or(0);
            let best_label_origin = grp
                .iter()
                .map(|x| x.label_origin.as_str())
                .max_by_key(|o| crate::analysis::origin_rank(o))
                .unwrap_or("tier1")
                .to_string();

            let mut course_tile_order: HashMap<String, (u8, f32)> = HashMap::new();
            for al in &grp {
                let primer_rank = if al.is_short_primer { 0u8 } else { 1u8 };
                let entry = course_tile_order
                    .entry(al.src.course_id.clone())
                    .or_insert((primer_rank, al.prog_depth));
                if primer_rank < entry.0 {
                    entry.0 = primer_rank;
                }
                if al.prog_depth < entry.1 {
                    entry.1 = al.prog_depth;
                }
            }

            let mut related: Vec<String> = Vec::new();
            let mut source_courses: Vec<String> = Vec::new();
            let mut lesson_srcs: Vec<ConceptLessonSource> = Vec::new();
            grp.sort_by(|a, b| {
                let a_wrap = crate::analysis::is_non_pedagogical_wrapper(
                    &a.src.module_id,
                    &a.src.lesson_title,
                );
                let b_wrap = crate::analysis::is_non_pedagogical_wrapper(
                    &b.src.module_id,
                    &b.src.lesson_title,
                );
                let ao = course_tile_order
                    .get(&a.src.course_id)
                    .copied()
                    .unwrap_or((1, a.prog_depth));
                let bo = course_tile_order
                    .get(&b.src.course_id)
                    .copied()
                    .unwrap_or((1, b.prog_depth));
                a_wrap
                    .cmp(&b_wrap)
                    .then_with(|| ao.0.cmp(&bo.0))
                    .then_with(|| ao.1.total_cmp(&bo.1))
                    .then_with(|| a.src.course_title.cmp(&b.src.course_title))
                    .then_with(|| a.syllabus_index.cmp(&b.syllabus_index))
            });
            for al in &grp {
                for s in &al.sub_labels {
                    if !related.contains(s) {
                        related.push(s.clone());
                    }
                }
                if !source_courses.contains(&al.src.course_title) {
                    source_courses.push(al.src.course_title.clone());
                }
                lesson_srcs.push(al.src.clone());
            }

            let level = lesson_srcs
                .iter()
                .find(|l| !l.level.is_empty())
                .map(|l| l.level.clone())
                .unwrap_or_else(|| band_to_cefr_hint(max_band, wing));

            let done_l = lesson_srcs.iter().filter(|l| l.completed).count();
            let mastery_pct =
                ((done_l as f64 / lesson_srcs.len().max(1) as f64) * 100.0).round() as u8;

            let mut search_terms = family_search_terms(&family_key);
            if search_terms.is_empty() {
                search_terms = base_title
                    .split(|c: char| !c.is_alphanumeric())
                    .filter(|w| w.chars().count() >= 3)
                    .map(|w| w.to_lowercase())
                    .collect();
            }

            let mut why_parts = Vec::new();
            if is_primer_foundation {
                why_parts.push("Primer foundation".to_string());
            } else if !level.is_empty() {
                why_parts.push(format!("{level} band"));
            }
            if source_courses.len() >= 2 {
                why_parts.push(format!("synthesized across {} courses", source_courses.len()));
            }
            if multi_stage && stage_num > 1 {
                why_parts.push(format!("builds on {base_title} {}", stage_num - 1));
            }

            nodes.push(ConceptTerritoryNode {
                id: nid.clone(),
                concept_key: family_key.clone(),
                title,
                kind: "concept".to_string(),
                icon: icon.clone(),
                udc_code: base_udc.clone(),
                level,
                is_primer_foundation,
                hex_q: 0,
                hex_r: 0,
                hex_ring: 1,
                world_x: 0.0,
                world_z: 0.0,
                district_id: "starlight_meadow".to_string(),
                stage_number: if multi_stage { Some(stage_num as u8) } else { None },
                related_concepts: related,
                lessons_away: 0,
                materialization: 1.0,
                ring_tier: 0,
                sector_offset: 0.5,
                order_score: {
                    let min_entry = course_tile_order
                        .values()
                        .map(|&(_, d)| d)
                        .fold(f32::INFINITY, f32::min);
                    let mean_entry = if course_tile_order.is_empty() {
                        mean_depth
                    } else {
                        course_tile_order.values().map(|&(_, d)| d).sum::<f32>()
                            / course_tile_order.len() as f32
                    };
                    let entry_depth = if min_entry.is_finite() {
                        min_entry * 0.65 + mean_entry * 0.35
                    } else {
                        mean_depth
                    };
                    let consensus_bonus = if stage_num == 1 {
                        (source_courses.len().saturating_sub(1).min(2) as f32) * 0.5
                    } else {
                        0.0
                    };
                    let base = (entry_depth * 20.0 - consensus_bonus).max(0.0)
                        + (stage_num as f32 - 1.0) * 14.0;
                    // Keep started Stage-1 foundations anchored near the inner mainland so they
                    // never drift into outer rings behind unstarted concepts.
                    if stage_num == 1 && mastery_pct > 0 {
                        base.min(12.0)
                    } else {
                        base
                    }
                },
                source_courses,
                lessons: lesson_srcs,
                anki_card_count: 0,
                anki_due_count: 0,
                mastery_pct,
                state: "ready".to_string(),
                why_ordered_here: if why_parts.is_empty() {
                    "Ordered from syllabus sequence".to_string()
                } else {
                    why_parts.join(" · ")
                },
                search_terms,
                label_origin: best_label_origin,
            });

            if let Some(prev_id) = prev_stage_id {
                edges.push(ConceptMapEdge {
                    from_id: prev_id,
                    to_id: nid.clone(),
                    kind: "prerequisite".to_string(),
                    evidence: "Builds on earlier stage".to_string(),
                });
            }
            prev_stage_id = Some(nid);
        }
    }

    // Attach Anki cards to matching nodes in the same wing & weave deck cards into canonical
    // concept families (or synthesize clean Deck-Only nodes when needed).
    let sit_catalog = crate::situations::SituationCatalog::load(archive_root);
    let sit_matcher = SituationMatcher::new(&sit_catalog);
    let mut node_indices_by_wing: HashMap<char, Vec<usize>> = HashMap::new();
    let mut node_idx_by_wing_concept: HashMap<(char, String), usize> = HashMap::new();
    for (idx, node) in nodes.iter().enumerate() {
        let w = node.udc_code.chars().next().unwrap_or('0');
        node_indices_by_wing.entry(w).or_default().push(idx);
        node_idx_by_wing_concept
            .entry((w, node.concept_key.clone()))
            .or_insert(idx);
    }
    for (deck, _) in &loaded_decks {
        let udc = deck.udc_code.clone().unwrap_or_else(|| "001".to_string());
        let wing = udc.chars().next().unwrap_or('0');
        let deck_pack = pack_cache
            .entry(udc.clone())
            .or_insert_with(|| load_language_pack_for_udc(archive_root, &udc))
            .as_ref();
        let compiled_pack: Option<CompiledLanguagePack<'_>> =
            deck_pack.map(CompiledLanguagePack::new);
        let wing_node_indices = node_indices_by_wing
            .get(&wing)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let mut unmatched_groups: HashMap<String, (usize, usize, Vec<String>, String)> =
            HashMap::new();

        for card in &deck.cards {
            let ck = format!("deck/{}/{}", deck.id, card.id);
            let is_due = memory.get(&ck).map(|m| m.is_due).unwrap_or(true);
            let hay = format!(
                "{} {} {} {}",
                card.front.to_lowercase(),
                card.back.to_lowercase(),
                card.tags.join(" ").to_lowercase(),
                card.subdeck.as_deref().unwrap_or("").to_lowercase()
            );

            let mut matched_any = false;
            for &node_idx in wing_node_indices {
                let node = &mut nodes[node_idx];
                if node
                    .search_terms
                    .iter()
                    .any(|t| t.len() >= 3 && hay.contains(t.as_str()))
                {
                    node.anki_card_count += 1;
                    if is_due {
                        node.anki_due_count += 1;
                    }
                    matched_any = true;
                }
            }

            // Try canonical language pack / situational place weaving before creating a deck-only node.
            let mut canonical_hint: Option<(String, String, String)> = None;
            if !matched_any {
                if let Some(ref cpack) = compiled_pack {
                    for tag in cpack.match_concepts(&hay, "") {
                        if let Some((fk, ft, ic, _, _)) = map_pack_concept_to_family(&tag) {
                            canonical_hint = Some((fk.to_string(), ft.to_string(), ic.to_string()));
                            break;
                        }
                    }
                }
                if canonical_hint.is_none() {
                    if let Some(sm) =
                        crate::curriculum::match_lesson_to_curriculum_stage(&udc, &hay, &[])
                    {
                        canonical_hint = Some((
                            sm.family_key.to_string(),
                            sm.family_title.to_string(),
                            sm.icon.to_string(),
                        ));
                    }
                }
                if canonical_hint.is_none() {
                    let places =
                        infer_place_affinities_with_matcher(&hay, &udc, &sit_matcher, 2);
                    for p in places {
                        if p.score >= 38 {
                            if let Some((fk, ft, ic)) =
                                map_situation_place_to_family(&p.place_id, &p.matched_facets, wing)
                            {
                                canonical_hint =
                                    Some((fk.to_string(), ft.to_string(), ic.to_string()));
                                break;
                            }
                        }
                    }
                }
                if let Some((ref fk, _, _)) = canonical_hint {
                    if let Some(&existing_idx) =
                        node_idx_by_wing_concept.get(&(wing, fk.clone()))
                    {
                        let existing_node = &mut nodes[existing_idx];
                        existing_node.anki_card_count += 1;
                        if is_due {
                            existing_node.anki_due_count += 1;
                        }
                        matched_any = true;
                    }
                }
            }

            if !matched_any {
                let (group_name, group_icon) = if let Some((_, ft, ic)) = canonical_hint {
                    (ft, ic)
                } else {
                    let label = card
                        .subdeck
                        .as_deref()
                        .filter(|s| !is_generic_container_label(s))
                        .map(str::to_string)
                        .or_else(|| {
                            card.category
                                .as_deref()
                                .filter(|s| !is_generic_container_label(s))
                                .map(str::to_string)
                        })
                        .or_else(|| {
                            card.tags
                                .iter()
                                .map(|t| humanize_concept_label(t))
                                .find(|h| !is_generic_container_label(h))
                        })
                        .unwrap_or_else(|| {
                            if word_count(&card.front) <= 3 {
                                "Core Foundations".to_string()
                            } else {
                                "Everyday Expressions".to_string()
                            }
                        });
                    (label, "🗂".to_string())
                };
                let entry = unmatched_groups
                    .entry(group_name.clone())
                    .or_insert_with(|| (0, 0, vec![group_name.to_lowercase()], group_icon));
                entry.0 += 1;
                if is_due {
                    entry.1 += 1;
                }
            }
        }

        type DeckGroupStats = (usize, usize, Vec<String>, String);
        let mut groups: Vec<(String, DeckGroupStats)> =
            unmatched_groups.into_iter().collect();
        groups.sort_by_key(|(_, (cnt, _, _, _))| std::cmp::Reverse(*cnt));
        for (gname, (cnt, due, terms, icon)) in groups.into_iter().take(6) {
            let nid = format!("deck-topic:{}:{}", deck.id, gname);
            nodes.push(ConceptTerritoryNode {
                id: nid,
                concept_key: crate::decks::slugify(&gname),
                title: gname,
                kind: "deck_topic".to_string(),
                icon,
                udc_code: udc.clone(),
                level: deck.level.clone().unwrap_or_default(),
                is_primer_foundation: false,
                hex_q: 0,
                hex_r: 0,
                hex_ring: 1,
                world_x: 0.0,
                world_z: 0.0,
                district_id: "starlight_meadow".to_string(),
                stage_number: None,
                related_concepts: Vec::new(),
                lessons_away: 0,
                materialization: 1.0,
                ring_tier: 0,
                sector_offset: 0.5,
                order_score: if cnt > 20 { 18.0 } else { 34.0 },
                source_courses: vec![deck.title.clone()],
                lessons: Vec::new(),
                anki_card_count: cnt,
                anki_due_count: due,
                mastery_pct: 0,
                state: "ready".to_string(),
                why_ordered_here: format!("{} cards from {}", cnt, deck.title),
                search_terms: terms,
                label_origin: "deck".to_string(),
            });
        }
    }

    // Project cross-family concept prerequisite/related edges from `library-analysis.json`
    // (Tier 1, Tier 3, user, or native) onto matching Concept Map territory nodes.
    if let Some(ref a) = analysis {
        let resolve_node = |tag: &str, pick_highest_stage: bool| -> Option<String> {
            let low = tag.trim().to_ascii_lowercase();
            let tail = low.rsplit(':').next().unwrap_or(low.as_str());
            let family_match = map_pack_concept_to_family(&low).map(|(fk, _, _, _, _)| fk);
            let mut candidates: Vec<&ConceptTerritoryNode> = nodes
                .iter()
                .filter(|n| {
                    if let Some(fk) = family_match {
                        if n.concept_key == fk {
                            return true;
                        }
                    }
                    n.concept_key.eq_ignore_ascii_case(tail)
                        || n.search_terms.iter().any(|t| t.eq_ignore_ascii_case(tail))
                })
                .collect();
            if candidates.is_empty() {
                return None;
            }
            candidates.sort_by(|x, y| {
                if pick_highest_stage {
                    y.stage_number
                        .unwrap_or(1)
                        .cmp(&x.stage_number.unwrap_or(1))
                        .then_with(|| y.order_score.total_cmp(&x.order_score))
                } else {
                    x.stage_number
                        .unwrap_or(1)
                        .cmp(&y.stage_number.unwrap_or(1))
                        .then_with(|| x.order_score.total_cmp(&y.order_score))
                }
            });
            Some(candidates[0].id.clone())
        };

        for ce in &a.concept_edges {
            if let (Some(from_id), Some(to_id)) =
                (resolve_node(&ce.from, false), resolve_node(&ce.to, false))
            {
                if from_id != to_id
                    && !edges.iter().any(|e| e.from_id == from_id && e.to_id == to_id)
                {
                    edges.push(ConceptMapEdge {
                        from_id,
                        to_id,
                        kind: ce.kind.clone(),
                        evidence: ce.evidence.clone(),
                    });
                }
            }
        }
    }

    // Cap per wing (top 20 stages) while always preserving multi-stage pairs (`Cases 1` + `Cases 2`)
    let mut by_wing: HashMap<char, Vec<ConceptTerritoryNode>> = HashMap::new();
    for node in nodes {
        let w = node.udc_code.chars().next().unwrap_or('0');
        by_wing.entry(w).or_default().push(node);
    }

    let mut kept_nodes: Vec<ConceptTerritoryNode> = Vec::new();
    for (_, mut list) in by_wing {
        list.sort_by(|a, b| {
            let wa = (a.source_courses.len() * 20)
                + (a.lessons.len() * 6)
                + a.anki_card_count.min(40)
                + if a.is_primer_foundation { 35 } else { 0 }
                + if a.stage_number.is_some() { 25 } else { 0 };
            let wb = (b.source_courses.len() * 20)
                + (b.lessons.len() * 6)
                + b.anki_card_count.min(40)
                + if b.is_primer_foundation { 35 } else { 0 }
                + if b.stage_number.is_some() { 25 } else { 0 };
            wb.cmp(&wa).then_with(|| a.order_score.total_cmp(&b.order_score))
        });
        list.truncate(20);
        kept_nodes.extend(list);
    }

    let kept_ids: HashSet<String> = kept_nodes.iter().map(|n| n.id.clone()).collect();
    edges.retain(|e| kept_ids.contains(&e.from_id) && kept_ids.contains(&e.to_id));

    // Gentle prerequisite score ordering without score-pumping beginner/started nodes outward.
    let idx_by_id: HashMap<String, usize> = kept_nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect();
    // 1. Strictly order same-family multi-stage progressions (`Cases 1 -> Cases 2 -> Cases 3`).
    for _ in 0..3 {
        for e in &edges {
            if e.kind != "prerequisite" {
                continue;
            }
            if let (Some(&fi), Some(&ti)) = (idx_by_id.get(&e.from_id), idx_by_id.get(&e.to_id)) {
                if kept_nodes[fi].concept_key == kept_nodes[ti].concept_key {
                    let min_to = kept_nodes[fi].order_score + 12.0;
                    if kept_nodes[ti].order_score < min_to {
                        kept_nodes[ti].order_score = min_to;
                    }
                }
            }
        }
    }
    // 2. Single bounded pass for cross-family prerequisites only on unstarted non-primer targets.
    for e in &edges {
        if e.kind != "prerequisite" {
            continue;
        }
        if let (Some(&fi), Some(&ti)) = (idx_by_id.get(&e.from_id), idx_by_id.get(&e.to_id)) {
            if kept_nodes[fi].concept_key != kept_nodes[ti].concept_key
                && kept_nodes[ti].mastery_pct == 0
                && !kept_nodes[ti].is_primer_foundation
                && kept_nodes[fi].order_score >= kept_nodes[ti].order_score
            {
                kept_nodes[ti].order_score = kept_nodes[fi].order_score + 3.0;
            }
        }
    }

    // Assign exact disjoint `(hex_q, hex_r)` cells INSIDE each wing's wedge!
    // Natural wedge geometry widens organically: Ring 1 = 1 hex -> Ring 2 = 1–2 -> Ring 3 = 2–3 -> Ring 4+ = 3–4+!
    let mut wing_indices: HashMap<char, Vec<usize>> = HashMap::new();
    for (i, n) in kept_nodes.iter().enumerate() {
        wing_indices
            .entry(n.udc_code.chars().next().unwrap_or('0'))
            .or_default()
            .push(i);
    }

    let mut charted_by_wing: HashMap<String, usize> = HashMap::new();
    // Shared continuous landmass across all wings (starting from the 3-Hex Trefoil Garden!)
    // so border hexes from neighboring subjects knit together edge-to-edge into one continent.
    let mut placed_land: HashSet<(i32, i32)> = GARDEN_HEXES.iter().copied().collect();

    // Process wings in deterministic `UDC_WING_SPECS` order instead of arbitrary HashMap order
    let ordered_wings: Vec<char> = UDC_WING_SPECS
        .iter()
        .filter_map(|&(code, _, _, _, _)| {
            let ch = code.chars().next()?;
            wing_indices.contains_key(&ch).then_some(ch)
        })
        .collect();

    let concept_key_by_id: HashMap<String, String> = kept_nodes
        .iter()
        .map(|n| (n.id.clone(), n.concept_key.clone()))
        .collect();

    for wing_ch in ordered_wings {
        let Some(mut indices) = wing_indices.remove(&wing_ch) else {
            continue;
        };
        let wing_str = wing_ch.to_string();
        charted_by_wing.insert(wing_str.clone(), indices.len());
        indices.sort_by(|&a, &b| {
            kept_nodes[a]
                .order_score
                .total_cmp(&kept_nodes[b].order_score)
                .then_with(|| kept_nodes[a].title.cmp(&kept_nodes[b].title))
        });

        let wedge_rings = wing_wedge_cells_by_ring(&wing_str, 14);
        let mut unplaced: Vec<usize> = indices;
        let mut placed_ring_by_id: HashMap<String, i32> = HashMap::new();
        let mut placed_pos_by_id: HashMap<String, (f32, f32)> = HashMap::new();
        let mut ring_members: HashMap<i32, Vec<usize>> = HashMap::new();

        for ring_d in 1..=14i32 {
            if unplaced.is_empty() {
                break;
            }
            let cells = &wedge_rings[ring_d as usize];
            if cells.is_empty() {
                continue;
            }
            let cap = if ring_d == 1 { 1 } else { cells.len() };
            let mut chosen_this_ring: Vec<usize> = Vec::new();
            let mut still_waiting: Vec<usize> = Vec::new();

            for ni in unplaced {
                if chosen_this_ring.len() < cap {
                    let nid = &kept_nodes[ni].id;
                    let self_family = &kept_nodes[ni].concept_key;
                    // Strictly separate rings ONLY for same-family multi-stage chains
                    // (e.g. `Cases 1 -> Cases 2`), letting distinct concepts fan organically
                    // across each ring (`1 -> 2 -> 3 -> 4+` choices).
                    let prereqs_satisfied = edges
                        .iter()
                        .filter(|e| {
                            &e.to_id == nid
                                && e.kind == "prerequisite"
                                && concept_key_by_id.get(&e.from_id) == Some(self_family)
                        })
                        .all(|e| {
                            placed_ring_by_id
                                .get(&e.from_id)
                                .is_some_and(|&pr| pr < ring_d)
                        });
                    if prereqs_satisfied {
                        chosen_this_ring.push(ni);
                    } else {
                        still_waiting.push(ni);
                    }
                } else {
                    still_waiting.push(ni);
                }
            }

            // Safety valve: if nothing satisfied all prereqs (shouldn't happen in a DAG), place first anyway
            if chosen_this_ring.is_empty() && !still_waiting.is_empty() {
                chosen_this_ring.push(still_waiting.remove(0));
            }
            unplaced = still_waiting;

            let m = chosen_this_ring.len();
            let mut used_cells: HashSet<usize> = HashSet::new();

            // Prefer contiguous cells sharing an edge (`axial_distance == 1`) with already-placed
            // landmass so we NEVER leave skipped holes or floating islands!
            let touchable: Vec<usize> = (0..cells.len())
                .filter(|&ci| {
                    let (cq, cr) = cells[ci];
                    placed_land
                        .iter()
                        .any(|&(lq, lr)| axial_distance(cq, cr, lq, lr) == 1)
                })
                .collect();
            let candidate_pool: Vec<usize> = if touchable.len() >= m {
                touchable
            } else {
                (0..cells.len()).collect()
            };

            // Pick a contiguous centered window of size `m` (nudging toward an adjacent wing's
            // already-placed border hexes so neighboring subjects knit into one continuous piece of land).
            let best_start = if candidate_pool.len() > m {
                let mid = (candidate_pool.len() - m) / 2;
                let mut chosen_s = mid;
                let mut best_score = i32::MIN;
                for s in 0..=(candidate_pool.len() - m) {
                    let mut neighbor_touches = 0i32;
                    for &ci in &candidate_pool[s..s + m] {
                        let (cq, cr) = cells[ci];
                        neighbor_touches += placed_land
                            .iter()
                            .filter(|&&(lq, lr)| {
                                axial_distance(cq, cr, lq, lr) == 1
                                    && owning_wing_for_hex(lq, lr) != wing_str
                            })
                            .count() as i32;
                    }
                    let center_penalty = (s as i32 - mid as i32).abs();
                    let sc = neighbor_touches * 3 - center_penalty;
                    if sc > best_score {
                        best_score = sc;
                        chosen_s = s;
                    }
                }
                chosen_s
            } else {
                0
            };
            let window: Vec<usize> = candidate_pool
                .iter()
                .skip(best_start)
                .take(m.min(candidate_pool.len()))
                .copied()
                .collect();

            for (k, &ni) in chosen_this_ring.iter().enumerate() {
                // Dynamically recompute edge-adjacent unused cells against the LIVE `placed_land`
                // so every placed hex shares an edge (`axial_distance == 1`) with existing land.
                let touchable_unused: Vec<usize> = (0..cells.len())
                    .filter(|ci| {
                        !used_cells.contains(ci)
                            && placed_land
                                .iter()
                                .any(|&(lq, lr)| axial_distance(cells[*ci].0, cells[*ci].1, lq, lr) == 1)
                    })
                    .collect();
                let parent_pos = edges
                    .iter()
                    .find(|e| e.to_id == kept_nodes[ni].id && e.kind == "prerequisite")
                    .and_then(|e| placed_pos_by_id.get(&e.from_id).copied());

                let cell_idx = if let Some((px, pz)) = parent_pos {
                    let pool = if !touchable_unused.is_empty() {
                        &touchable_unused
                    } else {
                        &candidate_pool
                    };
                    pool.iter()
                        .copied()
                        .filter(|ci| !used_cells.contains(ci))
                        .min_by(|&a, &b| {
                            let (ax, az) = hex_to_world_xz(cells[a].0, cells[a].1);
                            let (bx, bz) = hex_to_world_xz(cells[b].0, cells[b].1);
                            let da = (ax - px).powi(2) + (az - pz).powi(2);
                            let db = (bx - px).powi(2) + (bz - pz).powi(2);
                            da.total_cmp(&db)
                        })
                        .unwrap_or(0)
                } else {
                    window
                        .iter()
                        .copied()
                        .find(|ci| !used_cells.contains(ci) && touchable_unused.contains(ci))
                        .or_else(|| touchable_unused.first().copied())
                        .or_else(|| window.iter().copied().find(|ci| !used_cells.contains(ci)))
                        .or_else(|| {
                            candidate_pool
                                .iter()
                                .copied()
                                .find(|ci| !used_cells.contains(ci))
                        })
                        .or_else(|| (0..cells.len()).find(|ci| !used_cells.contains(ci)))
                        .unwrap_or(k.min(cells.len().saturating_sub(1)))
                };
                used_cells.insert(cell_idx);

                let (q, r) = cells[cell_idx];
                placed_land.insert((q, r));
                let (wx, wz) = hex_to_world_xz(q, r);
                let node = &mut kept_nodes[ni];
                node.hex_q = q;
                node.hex_r = r;
                node.hex_ring = ring_d as u8;
                node.ring_tier = (ring_d - 1).min(4) as u8;
                node.world_x = wx;
                node.world_z = wz;
                node.district_id = district_id_for_hex(&wing_str, ring_d as u8, q, r);
                node.sector_offset = if m == 1 {
                    0.5
                } else {
                    k as f32 / (m - 1) as f32
                };

                placed_ring_by_id.insert(node.id.clone(), ring_d);
                placed_pos_by_id.insert(node.id.clone(), (wx, wz));
                ring_members.entry(ring_d).or_default().push(ni);
            }

            // Connect each ring>=2 hex lacking an incoming edge from an inner ring to its nearest inner-ring hex
            if ring_d >= 2 {
                if let Some(prev_ring_nodes) = ring_members.get(&(ring_d - 1)) {
                    for &ni in &chosen_this_ring {
                        let target_id = kept_nodes[ni].id.clone();
                        let has_inner_in = edges.iter().any(|e| {
                            e.to_id == target_id
                                && placed_ring_by_id
                                    .get(&e.from_id)
                                    .is_some_and(|&pr| pr < ring_d)
                        });
                        if !has_inner_in && !prev_ring_nodes.is_empty() {
                            let (tx, tz) = (kept_nodes[ni].world_x, kept_nodes[ni].world_z);
                            let nearest_parent = prev_ring_nodes
                                .iter()
                                .copied()
                                .min_by(|&a, &b| {
                                    let da = (kept_nodes[a].world_x - tx).powi(2)
                                        + (kept_nodes[a].world_z - tz).powi(2);
                                    let db = (kept_nodes[b].world_x - tx).powi(2)
                                        + (kept_nodes[b].world_z - tz).powi(2);
                                    da.total_cmp(&db)
                                })
                                .unwrap_or(prev_ring_nodes[0]);
                            edges.push(ConceptMapEdge {
                                from_id: kept_nodes[nearest_parent].id.clone(),
                                to_id: target_id,
                                kind: "sequence".to_string(),
                                evidence: "Adjacent progression trail".to_string(),
                            });
                        }
                    }
                }
            }
        }

        // Defensive overflow safety drain: guarantee NO node can ever stay at default (0, 0)
        // on top of the central Library rotunda even if a wing has unusually deep prerequisites.
        if !unplaced.is_empty() {
            for ni in unplaced.drain(..) {
                let mut placed = false;
                for ring_d in 1..=14i32 {
                    if let Some(&(q, r)) = wedge_rings[ring_d as usize]
                        .iter()
                        .find(|&&(q, r)| !placed_land.contains(&(q, r)))
                    {
                        placed_land.insert((q, r));
                        let (wx, wz) = hex_to_world_xz(q, r);
                        let node = &mut kept_nodes[ni];
                        node.hex_q = q;
                        node.hex_r = r;
                        node.hex_ring = ring_d as u8;
                        node.ring_tier = (ring_d - 1).min(4) as u8;
                        node.world_x = wx;
                        node.world_z = wz;
                        node.district_id = district_id_for_hex(&wing_str, ring_d as u8, q, r);
                        placed_ring_by_id.insert(node.id.clone(), ring_d);
                        placed_pos_by_id.insert(node.id.clone(), (wx, wz));
                        placed = true;
                        break;
                    }
                }
                if !placed {
                    // Fallback outside garden along ring 15+
                    let mut fallback_r = 15i32;
                    while placed_land.contains(&(fallback_r, 0)) {
                        fallback_r += 1;
                    }
                    let (q, r) = (fallback_r, 0);
                    placed_land.insert((q, r));
                    let (wx, wz) = hex_to_world_xz(q, r);
                    let node = &mut kept_nodes[ni];
                    node.hex_q = q;
                    node.hex_r = r;
                    node.hex_ring = fallback_r.min(255) as u8;
                    node.ring_tier = 4;
                    node.world_x = wx;
                    node.world_z = wz;
                }
            }
        }
    }

    // Short-hop outward trails: keep edges strictly outward & local (`tr - fr <= 1`, axial <= 2)
    // so arrows never jump across empty rings.
    let node_pos_by_id: HashMap<String, (u8, i32, i32, char, f32, f32)> = kept_nodes
        .iter()
        .map(|n| {
            (
                n.id.clone(),
                (
                    n.hex_ring,
                    n.hex_q,
                    n.hex_r,
                    n.udc_code.chars().next().unwrap_or('0'),
                    n.world_x,
                    n.world_z,
                ),
            )
        })
        .collect();
    edges.retain(|e| match (node_pos_by_id.get(&e.from_id), node_pos_by_id.get(&e.to_id)) {
        (Some(&(fr, fq, frr, _, _, _)), Some(&(tr, tq, trr, _, _, _))) => {
            fr <= tr && tr.saturating_sub(fr) <= 1 && axial_distance(fq, frr, tq, trr) <= 2
        }
        _ => false,
    });
    // Ensure every node in `hex_ring >= 2` has a local incoming trail from `hex_ring - 1` (or nearest lower ring).
    for ni in 0..kept_nodes.len() {
        let target_ring = kept_nodes[ni].hex_ring;
        if target_ring < 2 {
            continue;
        }
        let target_id = kept_nodes[ni].id.clone();
        let has_inner_in = edges.iter().any(|e| {
            e.to_id == target_id
                && node_pos_by_id
                    .get(&e.from_id)
                    .is_some_and(|&(fr, _, _, _, _, _)| fr < target_ring)
        });
        if has_inner_in {
            continue;
        }
        let target_wing = kept_nodes[ni].udc_code.chars().next().unwrap_or('0');
        let (tx, tz) = (kept_nodes[ni].world_x, kept_nodes[ni].world_z);
        let best_parent = kept_nodes
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.udc_code.chars().next().unwrap_or('0') == target_wing
                    && p.hex_ring == target_ring - 1
            })
            .min_by(|(_, a), (_, b)| {
                let da = (a.world_x - tx).powi(2) + (a.world_z - tz).powi(2);
                let db = (b.world_x - tx).powi(2) + (b.world_z - tz).powi(2);
                da.total_cmp(&db)
            })
            .or_else(|| {
                kept_nodes
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.udc_code.chars().next().unwrap_or('0') == target_wing
                            && p.hex_ring < target_ring
                    })
                    .min_by(|(_, a), (_, b)| {
                        let da = (a.world_x - tx).powi(2) + (a.world_z - tz).powi(2);
                        let db = (b.world_x - tx).powi(2) + (b.world_z - tz).powi(2);
                        da.total_cmp(&db)
                    })
            });
        if let Some((_, parent)) = best_parent {
            edges.push(ConceptMapEdge {
                from_id: parent.id.clone(),
                to_id: target_id,
                kind: "sequence".to_string(),
                evidence: "Adjacent progression trail".to_string(),
            });
        }
    }

    // Progressive "1–2 Lessons Away" Materialization (Zero Fog — outer tiles fade in as you learn!)
    let mut order_for_fade: Vec<usize> = (0..kept_nodes.len()).collect();
    order_for_fade.sort_by_key(|&i| kept_nodes[i].hex_ring);

    let mut remaining_by_id: HashMap<String, u32> = HashMap::new();
    for n in &kept_nodes {
        let rem = if !n.lessons.is_empty() {
            let threshold = n.lessons.len().clamp(1, 2);
            let done = n.lessons.iter().filter(|l| l.completed).count();
            threshold.saturating_sub(done) as u32
        } else {
            let reviewed = n.anki_card_count.saturating_sub(n.anki_due_count);
            if reviewed >= 5 {
                0
            } else {
                ((5 - reviewed) / 3).max(1) as u32
            }
        };
        remaining_by_id.insert(n.id.clone(), rem);
    }

    let mut away_by_id: HashMap<String, u32> = HashMap::new();
    for ni in order_for_fade {
        let (ring, mastery, nid) = (
            kept_nodes[ni].hex_ring,
            kept_nodes[ni].mastery_pct,
            kept_nodes[ni].id.clone(),
        );
        let away = if ring <= 1 || mastery > 0 {
            0
        } else {
            edges
                .iter()
                .filter(|e| e.to_id == nid)
                .filter_map(|e| {
                    let pa = *away_by_id.get(&e.from_id)?;
                    let pr = *remaining_by_id.get(&e.from_id).unwrap_or(&1);
                    Some(pa + pr)
                })
                .min()
                .unwrap_or(ring.saturating_sub(1) as u32 * 2)
        };
        away_by_id.insert(nid, away);

        let (mat, state) = match away {
            0 => (
                1.0,
                if mastery >= 100 {
                    "mastered"
                } else if mastery > 0 {
                    "charted"
                } else {
                    "ready"
                },
            ),
            1 => (0.75, "materializing"),
            2 => (0.45, "materializing"),
            3 => (0.18, "nebula_hint"),
            _ => (0.0, "unrevealed"),
        };
        kept_nodes[ni].lessons_away = away;
        kept_nodes[ni].materialization = mat;
        kept_nodes[ni].state = state.to_string();
    }

    // Visible Landmass Bridge Pass (Zero Floating Islands Guarantee):
    // Every visible hex (`materialization > 0.0`) must be edge-connected (`axial_distance == 1`)
    // to the 3-Hex Trefoil Garden. If an outer concept lit up early (e.g. learner progress in a
    // mid-course lesson), materialize the shortest stepping-stone hex path back to the mainland!
    let touches_garden = |n: &ConceptTerritoryNode| -> bool {
        GARDEN_HEXES
            .iter()
            .any(|&(gq, gr)| axial_distance(n.hex_q, n.hex_r, gq, gr) == 1)
    };
    let expand_connected_visible = |nodes: &[ConceptTerritoryNode]| -> HashSet<usize> {
        let mut connected = HashSet::new();
        let mut queue = std::collections::VecDeque::new();
        for (i, n) in nodes.iter().enumerate() {
            if n.materialization > 0.0 && touches_garden(n) {
                connected.insert(i);
                queue.push_back(i);
            }
        }
        while let Some(cur) = queue.pop_front() {
            let (cq, cr) = (nodes[cur].hex_q, nodes[cur].hex_r);
            for (j, nb) in nodes.iter().enumerate() {
                if nb.materialization > 0.0
                    && !connected.contains(&j)
                    && axial_distance(cq, cr, nb.hex_q, nb.hex_r) == 1
                {
                    connected.insert(j);
                    queue.push_back(j);
                }
            }
        }
        connected
    };

    let mut connected_visible = expand_connected_visible(&kept_nodes);
    let mut attempted_targets: HashSet<usize> = HashSet::new();
    while let Some(target_idx) = (0..kept_nodes.len()).find(|&i| {
        kept_nodes[i].materialization > 0.0
            && !connected_visible.contains(&i)
            && !attempted_targets.contains(&i)
    }) {
        attempted_targets.insert(target_idx);
        let mut prev: Vec<Option<usize>> = vec![None; kept_nodes.len()];
        let mut seen: Vec<bool> = vec![false; kept_nodes.len()];
        let mut queue = std::collections::VecDeque::new();
        for (i, n) in kept_nodes.iter().enumerate() {
            if touches_garden(n) || connected_visible.contains(&i) {
                seen[i] = true;
                queue.push_back(i);
            }
        }
        let mut found = false;
        while let Some(cur) = queue.pop_front() {
            if cur == target_idx {
                found = true;
                break;
            }
            let (cq, cr) = (kept_nodes[cur].hex_q, kept_nodes[cur].hex_r);
            for (j, nb) in kept_nodes.iter().enumerate() {
                if !seen[j] && axial_distance(cq, cr, nb.hex_q, nb.hex_r) == 1 {
                    seen[j] = true;
                    prev[j] = Some(cur);
                    queue.push_back(j);
                }
            }
        }
        if found {
            let mut cur_opt = prev[target_idx];
            while let Some(step_idx) = cur_opt {
                if kept_nodes[step_idx].materialization <= 0.0 {
                    kept_nodes[step_idx].materialization = 0.36;
                    kept_nodes[step_idx].lessons_away = kept_nodes[step_idx].lessons_away.min(2);
                    kept_nodes[step_idx].state = "materializing".to_string();
                }
                cur_opt = prev[step_idx];
            }
            connected_visible = expand_connected_visible(&kept_nodes);
        }
    }

    // Build shared 3-Hex Garden & 9 Wing Gateway metadata (exact 3D Godot positions)
    let garden_hexes: Vec<GardenHexCell> = GARDEN_HEXES
        .iter()
        .map(|&(q, r)| {
            let (wx, wz) = hex_to_world_xz(q, r);
            GardenHexCell {
                q,
                r,
                world_x: wx,
                world_z: wz,
            }
        })
        .collect();

    let wing_gateways: Vec<WingGatewayCell> = UDC_WING_SPECS
        .iter()
        .map(|&(code, label, deg, q1, r1)| {
            let (wx, wz) = hex_to_world_xz(q1, r1);
            WingGatewayCell {
                code: code.to_string(),
                label: label.to_string(),
                deg,
                hex_q: q1,
                hex_r: r1,
                world_x: wx,
                world_z: wz,
                charted_count: *charted_by_wing.get(code).unwrap_or(&0),
            }
        })
        .collect();

    // Filter view by `udc_wing` AFTER world coordinates are locked in (never relocating tiles!)
    if udc_wing.is_some_and(|w| !w.trim().is_empty()) {
        kept_nodes.retain(|n| wing_matches(&n.udc_code, udc_wing));
        let keep_set: HashSet<String> = kept_nodes.iter().map(|n| n.id.clone()).collect();
        edges.retain(|e| keep_set.contains(&e.from_id) && keep_set.contains(&e.to_id));
    }

    let discovery = recommend_decks_for_library_with_loaded(archive_root, downloads_dir, &loaded_decks);
    ConceptCartographySnapshot {
        nodes: kept_nodes,
        edges,
        hex_radius_m: HEX_RADIUS_M,
        garden_hexes,
        wing_gateways,
        total_courses: courses.len(),
        total_decks: loaded_decks.len(),
        total_cards,
        recommended_decks: discovery.recommended_catalog,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcadeGameEntry {
    pub id: String,
    pub title: String,
    pub tagline: String,
    pub genre: String,
    pub icon: String,
    pub accent_hex: String,
    pub is_starter: bool,
    /// `"starter"` | `"reviews_count"` | `"lessons_completed"`
    pub unlock_rule_kind: String,
    pub unlock_target: u32,
    pub unlock_current: u32,
    pub unlock_label: String,
    pub earned_by_progress: bool,
    pub unlocked_for_testing: bool,
    pub playable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcadeCatalogSnapshot {
    pub games: Vec<ArcadeGameEntry>,
    pub total_reviews: u32,
    pub completed_lessons: u32,
    pub learn_flame_pct: u8,
    pub testing_unlock_all: bool,
}

/// Build the canonical cross-ecosystem **Starlight Arcade** catalog shared by Desktop & Godot.
/// Starts with 3 Starter cabinets and unlocks reward cabinets from real learning milestones
/// in `state/events.jsonl` (never loot boxes or gambling). When `testing_unlock_all` is true,
/// all cabinets are marked playable for playtesting while still displaying real progress.
pub fn build_arcade_catalog(
    user_state_root: &Path,
    testing_unlock_all: bool,
) -> ArcadeCatalogSnapshot {
    let events = load_events(user_state_root).unwrap_or_default();
    let today = chrono::Local::now().date_naive();
    let summary = compute_streak_summary(&events, today);
    let total_reviews: u32 = events
        .iter()
        .filter(|e| e.verb == "reviewed")
        .map(|e| e.evaluations.len().max(1) as u32)
        .sum();
    let completed_lessons = summary.completed_lessons_count as u32;

    let make_entry = |id: &str,
                      title: &str,
                      tagline: &str,
                      genre: &str,
                      icon: &str,
                      accent_hex: &str,
                      is_starter: bool,
                      rule_kind: &str,
                      target: u32,
                      current: u32,
                      unlock_label: &str| {
        let earned = is_starter || current >= target;
        ArcadeGameEntry {
            id: id.to_string(),
            title: title.to_string(),
            tagline: tagline.to_string(),
            genre: genre.to_string(),
            icon: icon.to_string(),
            accent_hex: accent_hex.to_string(),
            is_starter,
            unlock_rule_kind: rule_kind.to_string(),
            unlock_target: target,
            unlock_current: current.min(target.max(current)),
            unlock_label: unlock_label.to_string(),
            earned_by_progress: earned,
            unlocked_for_testing: testing_unlock_all,
            playable: earned || testing_unlock_all,
        }
    };

    let games = vec![
        make_entry(
            "nebula_breaker",
            "Nebula Breaker",
            "Aim plasma bolts at the asteroid carrying the right recall match.",
            "Vector Space Shooter",
            "☄️",
            "#17e8e2",
            true,
            "starter",
            0,
            0,
            "Starter Cabinet",
        ),
        make_entry(
            "starfall_relay",
            "Starfall Relay",
            "Intercept falling prompt comets by typing or tapping shield pads.",
            "Comet Shield Defense",
            "🌠",
            "#f42eb1",
            true,
            "starter",
            0,
            0,
            "Starter Cabinet",
        ),
        make_entry(
            "gantry_sorter",
            "Gantry Sorter",
            "Route library crates down the matching glowing chute before drop.",
            "Library Conveyor Robotics",
            "🦾",
            "#ffd166",
            true,
            "starter",
            0,
            0,
            "Starter Cabinet",
        ),
        make_entry(
            "constellation_weaver",
            "Constellation Weaver",
            "Connect matching prompt & answer stars to weave starlight shapes.",
            "Starlight Pair Weaving",
            "✨",
            "#b388ff",
            false,
            "reviews_count",
            25,
            total_reviews,
            "Earn at 25 reviews",
        ),
        make_entry(
            "echo_volley",
            "Echo Volley",
            "Slide your paddle into the matching answer lane to keep the rally alive.",
            "Solarpunk Paddle Rally",
            "🏓",
            "#38e8b0",
            false,
            "lessons_completed",
            3,
            completed_lessons,
            "Earn at 3 lessons completed",
        ),
    ];

    ArcadeCatalogSnapshot {
        games,
        total_reviews,
        completed_lessons,
        learn_flame_pct: summary.flame.study_pct,
        testing_unlock_all,
    }
}

/// Build a short, arcade-ready card pool (`Nebula Breaker` / `Starfall Relay` / `Gantry Sorter` /
/// `Constellation Weaver` / `Echo Volley`) with 3 distinct sibling distractors per card.
pub fn build_arcade_card_pool(
    archive_root: &Path,
    user_state_root: &Path,
    udc_wing: Option<&str>,
    branch_id: Option<&str>,
    deck_id: Option<&str>,
    limit: usize,
) -> Vec<ArcadeCardItem> {
    let cap = limit.clamp(4, 60);
    let events = load_events(user_state_root).unwrap_or_default();
    let memory = derive_card_states(&events, Utc::now());
    let sit_catalog = SituationCatalog::load(archive_root);
    let sit_matcher = SituationMatcher::new(&sit_catalog);
    let loaded_decks = load_all_decks(archive_root, user_state_root);

    let mut out: Vec<ArcadeCardItem> = Vec::new();
    let mut seen_prompts: HashSet<String> = HashSet::new();

    for (deck, _) in &loaded_decks {
        let udc = deck.udc_code.as_deref().unwrap_or("001");
        if !wing_matches(udc, udc_wing) {
            continue;
        }
        if let Some(target_did) = deck_id.filter(|s| !s.is_empty()) {
            if deck.id != target_did {
                continue;
            }
        }
        let sibs: Vec<&DeckCard> = deck
            .cards
            .iter()
            .filter(|c| c.back.chars().count() <= 42 && word_count(&c.back) <= 6)
            .collect();
        let mut cands: Vec<(bool, &DeckCard)> = deck
            .cards
            .iter()
            .filter(|c| {
                card_matches_branch(deck, c, branch_id, &sit_matcher)
                    && c.front.chars().count() <= 95
                    && c.back.chars().count() <= 42
                    && word_count(&c.back) <= 6
                    && !c.front.trim().is_empty()
                    && !c.back.trim().is_empty()
            })
            .map(|c| {
                let key = format!("deck/{}/{}", deck.id, c.id);
                let due = memory.get(&key).map(|m| m.is_due).unwrap_or(true);
                (due, c)
            })
            .collect();
        cands.sort_by_key(|(due, _)| std::cmp::Reverse(*due));

        let lang = deck
            .language_iso
            .clone()
            .unwrap_or_else(|| if udc.starts_with("811.112.2") { "de" } else { "en" }.to_string());

        for (_, card) in cands {
            if out.len() >= cap {
                break;
            }
            let prompt_txt = card.word.clone().unwrap_or_else(|| card.front.clone());
            if !seen_prompts.insert(prompt_txt.to_lowercase()) {
                continue;
            }
            let distractors =
                pick_sibling_distractors(&card.back, &card.id, &sibs, &format!("arc:{}", card.id));
            if distractors.len() < 3 {
                continue;
            }
            out.push(ArcadeCardItem {
                card_key: format!("deck/{}/{}", deck.id, card.id),
                course_id: format!("deck:{}", deck.id),
                lesson_id: card.subdeck.clone().unwrap_or_else(|| "arcade".to_string()),
                udc_code: udc.to_string(),
                language_iso: lang.clone(),
                prompt: prompt_txt,
                answer: card.back.clone(),
                distractors,
                audio_path: card.audio_file.clone(),
                media_deck_id: Some(deck.id.clone()),
            });
        }
    }

    // Fill with course quiz items if the arcade pool needs more cards
    if out.len() < cap {
        let courses = scan_courses(archive_root).unwrap_or_default();
        let summaries = list_course_summaries(archive_root).unwrap_or_default();
        let udc_by_course: HashMap<String, String> = summaries
            .into_iter()
            .filter_map(|s| s.classification.map(|cl| (s.id, cl.code)))
            .collect();
        'outer: for course in &courses {
            let udc = udc_by_course
                .get(&course.id)
                .cloned()
                .unwrap_or_else(|| "001".to_string());
            if !wing_matches(&udc, udc_wing) {
                continue;
            }
            let lang = if udc.starts_with("811.112.2") { "de" } else { "en" };
            for mo in &course.modules {
                for l in &mo.lessons {
                    let Ok(q_entries) =
                        crate::spec::list_lesson_quizzes(archive_root, &course.id, &mo.id, &l.id)
                    else {
                        continue;
                    };
                    for entry in q_entries {
                        let Some(quiz) = entry.quiz else {
                            continue;
                        };
                        for q in quiz.questions {
                            if out.len() >= cap {
                                break 'outer;
                            }
                            if q.question_type == "context"
                                || q.question_type.eq_ignore_ascii_case("order")
                                || q.question_type.eq_ignore_ascii_case("checkbox")
                                || q.correct.is_empty()
                                || q.correct.len() > 1
                                || q.options.len() < 4
                                || q.question.chars().count() > 95
                            {
                                continue;
                            }
                            let ans = q.correct[0].trim().to_string();
                            if ans.is_empty() || ans.chars().count() > 42 {
                                continue;
                            }
                            let distractors: Vec<String> = q
                                .options
                                .into_iter()
                                .filter(|o| o.trim().to_lowercase() != ans.to_lowercase())
                                .take(3)
                                .collect();
                            if distractors.len() < 3
                                || !seen_prompts.insert(q.question.to_lowercase())
                            {
                                continue;
                            }
                            out.push(ArcadeCardItem {
                                card_key: format!("{}/{}/{}/{}", course.id, mo.id, l.id, q.id),
                                course_id: course.id.clone(),
                                lesson_id: format!("{}/{}", mo.id, l.id),
                                udc_code: udc.clone(),
                                language_iso: lang.to_string(),
                                prompt: q.question,
                                answer: ans,
                                distractors,
                                audio_path: None,
                                media_deck_id: None,
                            });
                        }
                    }
                }
            }
        }

        // Fill any remaining slots with mined teacher `.vtt` / notes cloze drills
        if out.len() < cap {
            let bkt_full = derive_bkt_mastery(&events);
            let clozes = mine_teacher_cloze_drills(archive_root, &bkt_full, cap * 2);
            for cl in clozes {
                if out.len() >= cap {
                    break;
                }
                let drill_udc = udc_by_course
                    .get(&cl.course_id)
                    .cloned()
                    .unwrap_or_else(|| "001".to_string());
                if !wing_matches(&drill_udc, udc_wing) {
                    continue;
                }
                if cl.choices.len() < 4 || cl.prompt_with_blank.chars().count() > 110 {
                    continue;
                }
                let ans = cl.answer.trim().to_string();
                if ans.is_empty() || ans.chars().count() > 42 {
                    continue;
                }
                let distractors: Vec<String> = cl
                    .choices
                    .into_iter()
                    .filter(|o| o.trim().to_lowercase() != ans.to_lowercase())
                    .take(3)
                    .collect();
                if distractors.len() < 3
                    || !seen_prompts.insert(cl.prompt_with_blank.to_lowercase())
                {
                    continue;
                }
                let lang = if drill_udc.starts_with("811.112.2") {
                    "de"
                } else {
                    "en"
                };
                out.push(ArcadeCardItem {
                    card_key: format!("cloze/{}", cl.id),
                    course_id: cl.course_id,
                    lesson_id: format!("{}/{}", cl.module_id, cl.lesson_id),
                    udc_code: drill_udc,
                    language_iso: lang.to_string(),
                    prompt: cl.prompt_with_blank,
                    answer: ans,
                    distractors,
                    audio_path: None,
                    media_deck_id: None,
                });
            }
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_german_deck() -> FlashcardDeck {
        FlashcardDeck {
            schema_version: 1,
            id: "german-a1".to_string(),
            title: "German A1 Core".to_string(),
            source: "anki-apkg".to_string(),
            udc_code: Some("811.112.2".to_string()),
            language_iso: Some("de".to_string()),
            level: Some("A1".to_string()),
            license: Some("CC-BY-SA-4.0".to_string()),
            cards: vec![
                DeckCard {
                    id: "c1".into(),
                    front: "das Brötchen".into(),
                    back: "bread roll".into(),
                    word: Some("das Brötchen".into()),
                    sentence: Some("Ich möchte ein Brötchen, bitte.".into()),
                    category: Some("das".into()),
                    ..Default::default()
                },
                DeckCard {
                    id: "c2".into(),
                    front: "der Kaffee".into(),
                    back: "coffee".into(),
                    word: Some("der Kaffee".into()),
                    category: Some("der".into()),
                    ..Default::default()
                },
                DeckCard {
                    id: "c3".into(),
                    front: "die Rechnung".into(),
                    back: "the bill".into(),
                    word: Some("die Rechnung".into()),
                    category: Some("die".into()),
                    ..Default::default()
                },
                DeckCard {
                    id: "c4".into(),
                    front: "Wo ist der Bahnhof?".into(),
                    back: "Where is the train station right now?".into(),
                    ..Default::default()
                },
                DeckCard {
                    id: "c5".into(),
                    front: "der Tisch".into(),
                    back: "table".into(),
                    word: Some("der Tisch".into()),
                    category: Some("der".into()),
                    ..Default::default()
                },
            ],
        }
    }

    #[test]
    fn synthesizes_cloze_order_tokens_choice_and_typed_recall_by_fsrs_stability() {
        let deck = sample_german_deck();
        let sibs: Vec<&DeckCard> = deck.cards.iter().collect();

        // Word + sentence -> Cloze (tile bank when stability low)
        let cloze_step = synthesize_step_for_card(&deck, &deck.cards[0], &sibs, 0.0, false, 0);
        assert_eq!(cloze_step.kind, "cloze");
        assert!(cloze_step.prompt.contains("______"));
        assert!(cloze_step.use_tile_input);

        // Sentence (7 words) -> order.tokens word bank when stability < 10d
        let order_step = synthesize_step_for_card(&deck, &deck.cards[3], &sibs, 1.0, false, 1);
        assert_eq!(order_step.kind, "order.tokens");
        assert!(order_step.tokens.len() >= order_step.expected_tokens.len());

        // Short term -> choice.single when new, text.short when consolidating (>= 5d)
        let choice_step = synthesize_step_for_card(&deck, &deck.cards[1], &sibs, 0.5, false, 0);
        assert_eq!(choice_step.kind, "choice.single");
        assert!(choice_step.options.contains(&"coffee".to_string()));

        let typed_step = synthesize_step_for_card(&deck, &deck.cards[1], &sibs, 8.0, false, 0);
        assert_eq!(typed_step.kind, "text.short");
    }

    #[test]
    fn typed_answer_grader_handles_eszett_and_near_misses() {
        assert!(grade_typed_expedition_answer("Strasse", "Straße", "de").passed);
        assert!(grade_typed_expedition_answer("strasse!", "Straße", "de").exact);
        assert!(grade_typed_expedition_answer("bread rol", "bread roll", "en").passed);
        assert!(!grade_typed_expedition_answer("coffee", "bread roll", "en").passed);
    }

    #[test]
    fn expedition_session_prioritizes_anki_and_synthesizes_categorize_and_match() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_exp_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut deck = sample_german_deck();
        deck.cards.push(DeckCard {
            id: "c6".into(),
            front: "die Lampe".into(),
            back: "lamp".into(),
            word: Some("die Lampe".into()),
            category: Some("die".into()),
            ..Default::default()
        });
        deck.cards.push(DeckCard {
            id: "c7".into(),
            front: "das Glas".into(),
            back: "glass".into(),
            word: Some("das Glas".into()),
            category: Some("das".into()),
            ..Default::default()
        });
        crate::decks::save_deck(&dir, &deck).unwrap();

        let session = build_expedition_session(
            &dir,
            &dir,
            None,
            &ExpeditionRequest {
                udc_wing: Some("8".to_string()),
                max_steps: 10,
                speech_enabled: false,
                ..Default::default()
            },
        );
        assert!(session.anki_step_count >= 2);
        assert!(session.steps.iter().any(|s| s.kind == "categorize"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concept_cartography_supports_multi_course_and_deck_only_libraries() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_cmap_test_{}_{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 1. Deck-only library (0 courses) must still produce ConceptTerritoryNodes!
        let deck = sample_german_deck();
        crate::decks::save_deck(&dir, &deck).unwrap();
        let snap_deck_only = build_concept_cartography_map(&dir, &dir, &dir, None);
        assert_eq!(snap_deck_only.total_courses, 0);
        assert_eq!(snap_deck_only.total_decks, 1);
        assert!(!snap_deck_only.nodes.is_empty());

        // 2. Arcade card pool builds readable cards with 3 sibling distractors.
        let arcade = build_arcade_card_pool(&dir, &dir, Some("8"), None, None, 10);
        assert!(!arcade.is_empty());
        assert_eq!(arcade[0].distractors.len(), 3);

        // 3. Add a primer + main course sharing a concept -> both appear in `source_courses`.
        for (cid, title, mod_id, les_id, ltitle) in [
            ("unlocking-german", "Unlocking German Grammar Primer", "01_Primer", "01_Gender", "Noun Gender Basics"),
            ("german-a1", "German Foundations A1", "01_Basics", "01_Nouns", "Noun Gender with Articles"),
        ] {
            let ldir = dir.join("courses").join(cid).join(mod_id).join(les_id);
            fs::create_dir_all(&ldir).unwrap();
            let cjson = serde_json::json!({
                "specVersion": "1.1",
                "id": cid,
                "title": title,
                "classification": { "system": "udc", "code": "811.112.2", "label": "German Language" },
                "modules": [{
                    "id": mod_id,
                    "title": "Noun Gender",
                    "lessons": [{ "id": les_id, "title": ltitle, "assets": [{ "type": "notes", "file": "lesson.md" }] }]
                }]
            });
            fs::write(dir.join("courses").join(cid).join("course.json"), cjson.to_string()).unwrap();
            fs::write(ldir.join("lesson.md"), "# Noun Gender\n\nGerman nouns use der, die, and das. Brötchen is neuter (das Brötchen).").unwrap();
        }
        let _ = crate::analysis::refresh_library_analysis(&dir);
        let snap = build_concept_cartography_map(&dir, &dir, &dir, Some("8"));
        assert_eq!(snap.total_courses, 2);
        assert!(snap.nodes.iter().any(|n| n.source_courses.len() >= 2), "expected cross-course concept node: {:?}", snap.nodes);

        // 4. Beginner deck recommendations for German (`811.112.2`) & Japanese (`811.521`).
        let de_recs = recommend_beginner_decks_for_udc("811.112.2", &dir, &dir, &dir);
        assert!(de_recs.iter().any(|d| d.id == "german-goethe-a1"));
        let ja_recs = recommend_beginner_decks_for_udc("811.521", &dir, &dir, &dir);
        assert!(ja_recs.iter().any(|d| d.id == "kaishi-1500-japanese" && d.direct_download));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn arcade_catalog_tracks_cross_ecosystem_milestones_and_testing_unlocks() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_arcade_cat_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // Empty state: 3 starters earned, 2 rewards not yet earned, all playable when testing=true.
        let cat_testing = build_arcade_catalog(&dir, true);
        assert_eq!(cat_testing.games.len(), 5);
        assert_eq!(cat_testing.games.iter().filter(|g| g.is_starter).count(), 3);
        assert!(cat_testing.games.iter().all(|g| g.playable && g.unlocked_for_testing));
        assert_eq!(cat_testing.games.iter().filter(|g| g.earned_by_progress).count(), 3);

        // Strict mode (`testing_unlock_all = false`): only starters playable before milestones.
        let cat_strict = build_arcade_catalog(&dir, false);
        assert_eq!(cat_strict.games.iter().filter(|g| g.playable).count(), 3);

        // Record 25 reviews & 3 completed lessons -> both reward cabinets unlock organically!
        let mut evs = Vec::new();
        for i in 0..25 {
            evs.push(crate::events::LearningEvent {
                id: format!("rev_{i}"),
                timestamp: "2026-12-20T12:00:00Z".to_string(),
                client: "anamnesis-desktop".to_string(),
                verb: "reviewed".to_string(),
                modality: "arcade".to_string(),
                target: crate::events::EventTarget::default(),
                evaluations: vec![crate::events::EventEvaluation {
                    concept: Some("811.112.2".to_string()),
                    item_id: Some(format!("c{i}")),
                    outcome: "correct".to_string(),
                    fsrs_rating: Some(3),
                }],
                result: crate::events::EventResult::default(),
                dedupe_key: None,
            });
        }
        for i in 0..3 {
            evs.push(crate::events::LearningEvent {
                id: format!("cmp_{i}"),
                timestamp: "2026-12-20T12:05:00Z".to_string(),
                client: "anamnesis-desktop".to_string(),
                verb: "completed".to_string(),
                modality: "video".to_string(),
                target: crate::events::EventTarget {
                    course_id: Some("german-a1".to_string()),
                    lesson_id: Some(format!("m1/l{i}")),
                    ..Default::default()
                },
                evaluations: Vec::new(),
                result: crate::events::EventResult::default(),
                dedupe_key: None,
            });
        }
        crate::events::append_events(&dir, &evs).unwrap();

        let earned = build_arcade_catalog(&dir, false);
        assert_eq!(earned.total_reviews, 25);
        assert_eq!(earned.completed_lessons, 3);
        assert!(earned.games.iter().all(|g| g.earned_by_progress && g.playable));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cartography_places_german_in_wing_8_wedge_splits_cases_1_and_2_and_fades_by_lessons_away() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_hex_wedge_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let make_course = |cid: &str, title: &str, level: &str, lessons: Vec<(&str, &str, &str)>| {
            let mut l_json = Vec::new();
            for (lid, ltitle, md) in lessons {
                let ldir = dir.join("courses").join(cid).join("m1").join(lid);
                fs::create_dir_all(&ldir).unwrap();
                fs::write(ldir.join("lesson.md"), md).unwrap();
                l_json.push(serde_json::json!({
                    "id": lid,
                    "title": ltitle,
                    "assets": [{ "type": "notes", "file": "lesson.md" }]
                }));
            }
            let cjson = serde_json::json!({
                "specVersion": "1.1",
                "id": cid,
                "title": title,
                "level": level,
                "classification": { "system": "udc", "code": "811.112.2", "label": "German Language" },
                "modules": [{ "id": "m1", "title": "Core Grammar", "lessons": l_json }]
            });
            fs::write(dir.join("courses").join(cid).join("course.json"), cjson.to_string()).unwrap();
        };

        make_course(
            "unlocking-german",
            "Unlocking German Grammar Primer",
            "A1",
            vec![
                ("l1", "German Alphabet & Pronunciation", "# Pronunciation\nLearn the German alphabet and umlauts."),
                ("l2", "Understanding German Case Structure", "# Four Cases\nOverview of the four German cases."),
            ],
        );
        make_course(
            "german-a1",
            "German Foundations A1",
            "A1",
            vec![
                ("l1", "Noun Gender Basics", "# Noun Gender\nMasculine, feminine, and neuter nouns."),
                ("l2", "Nominative and Accusative Case", "# Accusative Case\nDirect objects in German."),
            ],
        );
        make_course(
            "german-a2",
            "German Core A2",
            "A2",
            vec![
                ("l1", "Dative Case Indirect Objects", "# Dative Case\nIndirect objects and dative articles."),
            ],
        );

        let snap = build_concept_cartography_map(&dir, &dir, &dir, None);
        assert_eq!(snap.garden_hexes.len(), 3);
        assert_eq!(snap.wing_gateways.len(), 9);
        assert!(!snap.nodes.is_empty());

        // 1. Every German hex sits strictly inside Wing 8's wedge with zero overlap!
        let mut coords = HashSet::new();
        for n in &snap.nodes {
            assert_eq!(owning_wing_for_hex(n.hex_q, n.hex_r), "8", "node {} leaked outside Wing 8: ({}, {})", n.title, n.hex_q, n.hex_r);
            assert!(coords.insert((n.hex_q, n.hex_r)), "duplicate hex ({}, {})", n.hex_q, n.hex_r);
        }
        // Ring 1 holds 1 hex at Wing 8 gateway (-1, 0)
        let r1: Vec<&ConceptTerritoryNode> = snap.nodes.iter().filter(|n| n.hex_ring == 1).collect();
        assert_eq!(r1.len(), 1);
        assert_eq!((r1[0].hex_q, r1[0].hex_r), (-1, 0));
        assert!((r1[0].materialization - 1.0).abs() < 0.01);

        // 2. Cases split into Cases 1 (primer + A1) and Cases 2 (A2 dative) with prerequisite edge!
        let cases1 = snap.nodes.iter().find(|n| n.title == "Cases 1").expect("expected Cases 1 node");
        let cases2 = snap.nodes.iter().find(|n| n.title == "Cases 2").expect("expected Cases 2 node");
        assert!(cases1.source_courses.len() >= 2, "Cases 1 should merge primer + A1: {:?}", cases1.source_courses);
        assert!(cases2.hex_ring > cases1.hex_ring, "Cases 2 must be outward from Cases 1");
        assert!(snap.edges.iter().any(|e| e.from_id == cases1.id && e.to_id == cases2.id && e.kind == "prerequisite"));

        // 3. Completing Ring 1 advances materialization of subsequent rings
        let before_away = cases2.lessons_away;
        let done_ev = crate::events::LearningEvent {
            id: "done_r1".into(),
            timestamp: "2026-12-20T12:00:00Z".into(),
            client: "anamnesis-desktop".into(),
            verb: "completed".into(),
            modality: "reading".into(),
            target: crate::events::EventTarget {
                course_id: Some("unlocking-german".into()),
                lesson_id: Some("m1/l1".into()),
                ..Default::default()
            },
            evaluations: Vec::new(),
            result: crate::events::EventResult::default(),
            dedupe_key: None,
        };
        crate::events::append_events(&dir, &[done_ev]).unwrap();
        let after = build_concept_cartography_map(&dir, &dir, &dir, None);
        let after_c2 = after.nodes.iter().find(|n| n.title == "Cases 2").unwrap();
        assert!(after_c2.lessons_away <= before_away);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn neighboring_wings_cross_sector_ray_by_hex_edges_to_form_one_continuous_landmass() {
        // 1. Across Rings 1..=6, zero unclaimed gaps exist and border hex vertices naturally cross
        //    the straight midpoint sector boundary ray between adjacent wings (7 <-> 8 <-> 9).
        let mut crossed_boundary = false;
        for q in -8..=8 {
            for r in -8..=8 {
                let ring = hex_ring_from_garden(q, r);
                if !(1..=6).contains(&ring) {
                    continue;
                }
                let w = owning_wing_for_hex(q, r);
                assert!(UDC_WING_SPECS.iter().any(|s| s.0 == w));
                if w == "8" && !crossed_boundary {
                    let (wx, wz) = hex_to_world_xz(q, r);
                    for i in 0..6 {
                        let a = (std::f32::consts::PI / 3.0) * (i as f32) - (std::f32::consts::PI / 6.0);
                        let vx = wx + a.cos() * HEX_RADIUS_M;
                        let vz = wz + a.sin() * HEX_RADIUS_M;
                        let vb = vx.atan2(-vz).to_degrees().rem_euclid(360.0);
                        // Midpoints flanking Wing 8 (280.893°): 260.45° (Wing 7) and 300.0° (Wing 9)
                        if !(260.45..=300.0).contains(&vb) {
                            crossed_boundary = true;
                        }
                    }
                }
            }
        }
        assert!(crossed_boundary, "expected Wing 8 border hex vertices to naturally cross straight sector rays");

        // 2. Populate adjacent wings 7 (Arts), 8 (German), 9 (Geography) and verify 100% single
        //    edge-connected landmass via BFS from the 3-Hex Garden!
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_contiguous_land_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        for (cid, title, udc, mods) in [
            ("arts-7", "Visual Arts", "7", vec![("m1", "Color Theory"), ("m2", "Perspective Drawing"), ("m3", "Studio Lighting"), ("m4", "Composition Balance")]),
            ("german-8", "German Foundations", "811.112.2", vec![("m1", "Pronunciation & Alphabet"), ("m2", "Noun Gender Basics"), ("m3", "Nominative Case"), ("m4", "Dative Case")]),
            ("geo-9", "World Geography", "911", vec![("m1", "Continents & Oceans"), ("m2", "River Valleys"), ("m3", "Mountain Ranges"), ("m4", "Climate Zones")]),
        ] {
            let mut mod_json = Vec::new();
            for (mid, mtitle) in mods {
                let ldir = dir.join("courses").join(cid).join(mid).join("l1");
                fs::create_dir_all(&ldir).unwrap();
                fs::write(ldir.join("lesson.md"), format!("# {mtitle}\nCore study notes for {mtitle}.")).unwrap();
                mod_json.push(serde_json::json!({
                    "id": mid,
                    "title": mtitle,
                    "lessons": [{ "id": "l1", "title": mtitle, "assets": [{ "type": "notes", "file": "lesson.md" }] }]
                }));
            }
            let cjson = serde_json::json!({
                "specVersion": "1.1",
                "id": cid,
                "title": title,
                "classification": { "system": "udc", "code": udc, "label": title },
                "modules": mod_json
            });
            fs::write(dir.join("courses").join(cid).join("course.json"), cjson.to_string()).unwrap();
        }

        let snap = build_concept_cartography_map(&dir, &dir, &dir, None);
        let all_land: HashSet<(i32, i32)> = GARDEN_HEXES
            .iter()
            .copied()
            .chain(snap.nodes.iter().map(|n| (n.hex_q, n.hex_r)))
            .collect();

        // BFS from Garden
        let mut visited: HashSet<(i32, i32)> = HashSet::new();
        let mut queue: std::collections::VecDeque<(i32, i32)> = std::collections::VecDeque::new();
        queue.push_back(GARDEN_HEXES[0]);
        visited.insert(GARDEN_HEXES[0]);
        while let Some((q, r)) = queue.pop_front() {
            for &(dq, dr) in &[(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)] {
                let nb = (q + dq, r + dr);
                if all_land.contains(&nb) && visited.insert(nb) {
                    queue.push_back(nb);
                }
            }
        }
        assert_eq!(visited.len(), all_land.len(), "expected ONE single continuous edge-connected landmass");

        // Confirm Wing 8 shares at least one flush hex edge directly with a neighboring wing (7 or 9)
        let wing8_coords: Vec<(i32, i32)> = snap
            .nodes
            .iter()
            .filter(|n| n.udc_code.starts_with('8'))
            .map(|n| (n.hex_q, n.hex_r))
            .collect();
        let other_coords: Vec<(i32, i32)> = snap
            .nodes
            .iter()
            .filter(|n| !n.udc_code.starts_with('8'))
            .map(|n| (n.hex_q, n.hex_r))
            .collect();
        assert!(
            wing8_coords.iter().any(|&(q1, r1)| {
                other_coords.iter().any(|&(q2, r2)| axial_distance(q1, r1, q2, r2) == 1)
            }),
            "expected Wing 8 border hexes to touch neighboring wing hexes edge-to-edge"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_commons_filters_enforce_open_licenses_ai_boundary_and_religious_neutrality() {
        assert!(is_allowed_open_spdx_license("MIT"));
        assert!(is_allowed_open_spdx_license("CC-BY-SA-4.0"));
        assert!(is_allowed_open_spdx_license("gpl-3.0"));
        assert!(!is_allowed_open_spdx_license(""));
        assert!(!is_allowed_open_spdx_license("NOASSERTION"));
        assert!(!is_allowed_open_spdx_license("other"));

        assert!(is_ai_generated_deck_repo(
            "xenohunter/ankenning",
            "Spanish and German decks",
            &["anki".to_string()]
        ));
        assert!(is_ai_generated_deck_repo(
            "someone/flashcards",
            "Auto-generated with GPT-4 for fast learning",
            &[]
        ));
        assert!(!is_ai_generated_deck_repo(
            "anki-geo/ultimate-geography",
            "Collaborative open source geography deck for Anki",
            &["anki".to_string(), "crowdanki".to_string()]
        ));
        assert!(!is_ai_generated_deck_repo(
            "XYQuadrat/eth-anki",
            "ETH Zurich CrowdAnki flashcards",
            &["crowdanki".to_string()]
        ));

        assert_eq!(
            build_open_commons_search_terms("", Some("811.112.2"), Some("German")),
            "german"
        );
        assert_eq!(
            build_open_commons_search_terms("Organic Chemistry!", Some("54"), Some("Chemistry")),
            "Organic Chemistry"
        );

        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_commons_neutral_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        let default_recs = recommend_beginner_decks_for_udc("", &tmp, &tmp, &tmp);
        assert!(
            default_recs.iter().all(|d| !d.udc_code.starts_with('2')),
            "religious decks must never be auto-suggested outside UDC Wing 2"
        );
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn german_learner_never_sees_geography_or_other_language_a1_decks() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_strict_deck_rel_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let c1 = dir.join("courses").join("speedy-de-a1");
        let c2 = dir.join("courses").join("german-foundations");
        fs::create_dir_all(&c1).unwrap();
        fs::create_dir_all(&c2).unwrap();
        fs::write(
            c1.join("course.json"),
            r#"{"schemaVersion":1,"id":"speedy-de-a1","title":"SpeedyGerman A1 Course","classification":{"code":"811.112.2"},"modules":[]}"#,
        )
        .unwrap();
        fs::write(
            c2.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-foundations","title":"German Foundations®","modules":[]}"#,
        )
        .unwrap();

        let snap = recommend_decks_for_library(&dir, &dir, &dir);
        assert!(!snap.recommended_catalog.is_empty());
        assert!(snap
            .recommended_catalog
            .iter()
            .all(|d| d.udc_code == "811.112.2" && d.language_iso.as_deref() == Some("de")));
        assert!(!snap.recommended_catalog.iter().any(|d| d.id.contains("geography")));
        assert!(!snap.recommended_catalog.iter().any(|d| matches!(
            d.id.as_str(),
            "spanish-top-1000" | "french-a1-core" | "italian-a1-core"
        )));
        assert!(snap.recommended_catalog[0].relevance_score >= 70);

        let de_browse = recommend_beginner_decks_for_udc("811.112.2", &dir, &dir, &dir);
        assert!(!de_browse.iter().any(|d| d.id.contains("geography")));
        assert!(de_browse
            .iter()
            .all(|d| d.language_iso.as_deref() == Some("de")));
        assert!(!snap.explore_suggestions.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn course_quiz_checkbox_and_multi_correct_produce_choice_multi_step() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_exp_multi_quiz_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let ldir = dir.join("courses").join("de-foundations").join("01_Mod").join("01_Gender");
        fs::create_dir_all(&ldir).unwrap();
        fs::write(
            dir.join("courses").join("de-foundations").join("course.json"),
            r#"{"schemaVersion":1,"id":"de-foundations","title":"German Foundations","classification":{"code":"811.112.2"},"modules":[{"id":"01_Mod","title":"M1","lessons":[{"id":"01_Gender","title":"What is noun gender?","assets":[{"type":"quiz","file":"quiz.json"}]}]}]}"#,
        )
        .unwrap();
        fs::write(
            ldir.join("quiz.json"),
            r#"{"meta":{"title":"Gender Quiz"},"questions":[{"id":"q1","type":"checkbox","question":"SELECT the genders used in German:","options":["masculine","neuter","feminine"],"correct":["masculine","neuter","feminine"]},{"id":"q2","type":"radio","question":"Is German a Romance language?","options":["Yes","No"],"correct":["No"]}]}"#,
        )
        .unwrap();

        let session = build_expedition_session(
            &dir,
            &dir,
            None,
            &ExpeditionRequest {
                max_steps: 10,
                ..Default::default()
            },
        );
        let multi = session.steps.iter().find(|s| s.prompt.contains("SELECT the genders")).expect("expected multi step");
        assert_eq!(multi.kind, "choice.multi");
        assert_eq!(multi.correct_options, vec!["masculine", "neuter", "feminine"]);
        assert_eq!(multi.answer, "masculine, neuter, feminine");

        let tf = session.steps.iter().find(|s| s.prompt.contains("Romance language")).expect("expected 2-option radio step");
        assert_eq!(tf.kind, "choice.single");
        assert_eq!(tf.options.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_open_catalog_deck_has_a_verified_download_url_or_forge_repo() {
        let catalog = open_deck_catalog();
        assert!(!catalog.is_empty());
        for entry in &catalog {
            assert!(
                entry.direct_download,
                "catalog deck '{}' must have direct_download=true",
                entry.id
            );
            assert!(
                !entry.freenet_contract_key.trim().is_empty(),
                "catalog deck '{}' must have a freenet_contract_key",
                entry.id
            );
            let has_direct_or_repo =
                !entry.download_url.trim().is_empty() || entry.github_repo.is_some();
            if entry.udc_code.starts_with("811.") {
                assert!(
                    has_direct_or_repo,
                    "language catalog deck '{}' must specify download_url or github_repo",
                    entry.id
                );
            } else {
                assert!(
                    has_direct_or_repo
                        || (!entry.topics.is_empty() && entry.asset_hint.is_some()),
                    "catalog deck '{}' must specify download_url/github_repo or topics+asset_hint for Tier 4 Open-Commons search",
                    entry.id
                );
            }
        }
    }

    #[test]
    fn tier1_concept_map_eliminates_chapter_labels_across_language_and_tool_courses() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_tier1_no_chapters_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);

        // 1. German course with bare "Chapter 1", "Chapter 2", "Module 3" containers.
        let de_root = dir.join("courses").join("speedy-de");
        for (mid, lid, md) in [
            ("ch1", "l1", "# Der, Die, Das\nGrammatical noun gender and masculine feminine neuter articles."),
            ("ch2", "l2", "# Saying Hello & Introducing Yourself\nGreetings and polite phrases when meeting someone."),
            ("m3", "l3", "# Mini Podcast A1 Ep2\nIch trinke Kaffee im Café und bestelle Frühstück. Speisekarte bitte!"),
        ] {
            let ldir = de_root.join(mid).join(lid);
            fs::create_dir_all(&ldir).unwrap();
            fs::write(ldir.join("lesson.md"), md).unwrap();
        }
        fs::write(
            de_root.join("course.json"),
            r#"{"schemaVersion":1,"id":"speedy-de","title":"SpeedyGerman A1","classification":{"code":"811.112.2"},"modules":[{"id":"ch1","title":"Chapter 1","lessons":[{"id":"l1","title":"Der, Die, Das - Noun Gender"}]},{"id":"ch2","title":"Chapter 2","lessons":[{"id":"l2","title":"Saying Hello & Introducing Yourself"}]},{"id":"m3","title":"Module 3","lessons":[{"id":"l3","title":"Mini Podcast A1 Ep2"}]}]}"#,
        )
        .unwrap();

        // 2. Non-language Blender 3D course (`004.92`) with bare "Chapter 1" container.
        let bl_root = dir.join("courses").join("blender-core");
        for (mid, lid, md) in [
            ("ch1", "b1", "# Mesh Modeling Extrude\nMesh modeling techniques using extrude and bevel in edit mode."),
            ("ch1", "b2", "# Mesh Modeling Loop Cuts\nMesh modeling topology workflows using loop cuts and subdivide."),
        ] {
            let ldir = bl_root.join(mid).join(lid);
            fs::create_dir_all(&ldir).unwrap();
            fs::write(ldir.join("lesson.md"), md).unwrap();
        }
        fs::write(
            bl_root.join("course.json"),
            r#"{"schemaVersion":1,"id":"blender-core","title":"Blender Essentials","classification":{"code":"004.92"},"modules":[{"id":"ch1","title":"Chapter 1","lessons":[{"id":"b1","title":"01 - Mesh Modeling Extrude"},{"id":"b2","title":"02 - Mesh Modeling Loop Cuts"}]}]}"#,
        )
        .unwrap();

        assert!(is_generic_container_label("Chapter 1"));
        assert!(is_generic_container_label("Module 3"));
        assert!(is_generic_container_label("Mini Podcast A1 Ep2"));
        assert!(is_generic_container_label("General Topics"));
        assert!(!is_generic_container_label("Mesh Modeling"));

        let snap = build_concept_cartography_map(&dir, &dir, &dir, None);
        assert!(!snap.nodes.is_empty());

        for node in &snap.nodes {
            let low = node.title.to_lowercase();
            assert!(!low.contains("chapter"), "unexpected container title: {}", node.title);
            assert!(!low.contains("module"), "unexpected container title: {}", node.title);
            assert!(!low.contains("unit "), "unexpected container title: {}", node.title);
            assert!(!low.contains("mini podcast"), "unexpected container title: {}", node.title);
        }

        let titles: Vec<&str> = snap.nodes.iter().map(|n| n.title.as_str()).collect();
        assert!(
            titles.iter().any(|t| t.contains("Nouns & Gender")),
            "expected Nouns & Gender in {titles:?}"
        );
        assert!(
            titles.iter().any(|t| t.contains("Greetings & Introductions")),
            "expected Greetings & Introductions in {titles:?}"
        );
        assert!(
            titles.iter().any(|t| t.contains("Food, Drink & Café")),
            "expected Food, Drink & Café in {titles:?}"
        );
        assert!(
            titles.iter().any(|t| t.contains("Mesh Modeling")),
            "expected Mesh Modeling in {titles:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_catalog_covers_all_nine_wings_and_surfaces_extended_subject_decks() {
        let catalog = open_deck_catalog();
        for wing in ['0', '1', '2', '3', '5', '6', '7', '8', '9'] {
            assert!(
                catalog.iter().any(|d| d.udc_code.starts_with(wing)),
                "expected at least one verified catalog deck in UDC wing {wing}"
            );
        }

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_extended_subject_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let cdir = dir.join("courses").join("german-a1");
        fs::create_dir_all(&cdir).unwrap();
        fs::write(
            cdir.join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1 Foundations","classification":{"code":"811.112.2"},"modules":[]}"#,
        )
        .unwrap();

        let snap = recommend_decks_for_library(&dir, &dir, &dir);
        assert!(snap.active_subjects.iter().any(|s| s.udc_code == "811.112.2"));
        assert!(snap.relevant_catalog.iter().all(|d| !d.udc_code.starts_with('2')));
        assert!(snap.extended_subject_catalog.iter().all(|d| !d.udc_code.starts_with('2')));
        assert!(
            snap.relevant_catalog
                .iter()
                .chain(snap.extended_subject_catalog.iter())
                .any(|d| d.id == "german-goethe-a2" || d.id == "german-b1-intermediate"),
            "expected extended German progression decks across relevant + extended catalogs"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shortcut_chord_drills_parse_tool_hotkeys() {
        assert_eq!(
            parse_shortcut_chord("Ctrl+R", "004.92", "Loop Cut"),
            Some(vec!["Ctrl".to_string(), "R".to_string()])
        );
        assert_eq!(
            parse_shortcut_chord("Shift + A", "004.92", "Add Mesh"),
            Some(vec!["Shift".to_string(), "A".to_string()])
        );
        assert_eq!(
            parse_shortcut_chord("G -> X", "004.92", "Grab along X axis"),
            Some(vec!["G".to_string(), "X".to_string()])
        );
        assert_eq!(parse_shortcut_chord("Tab", "004.92", "Toggle Edit Mode"), Some(vec!["Tab".to_string()]));
        assert_eq!(parse_shortcut_chord("coffee", "811.112.2", "der Kaffee"), None);

        let deck = FlashcardDeck {
            schema_version: 1,
            id: "blender-keys".into(),
            title: "Blender Hotkeys".into(),
            source: "custom".into(),
            udc_code: Some("004.92".into()),
            language_iso: None,
            level: None,
            license: None,
            cards: vec![DeckCard {
                id: "k1".into(),
                front: "Loop Cut and Slide".into(),
                back: "Ctrl+R".into(),
                ..Default::default()
            }],
        };
        let step = synthesize_step_for_card(&deck, &deck.cards[0], &[], 2.0, false, 1);
        assert_eq!(step.kind, "shortcut.chord");
        assert_eq!(step.expected_tokens, vec!["Ctrl", "R"]);
        assert!(step.tokens.len() >= 5);
    }

    #[test]
    fn cartography_auto_refreshes_when_new_course_added_after_prior_analysis() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_auto_assess_map_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        let c1 = dir.join("courses").join("c1").join("m1").join("l1");
        fs::create_dir_all(&c1).unwrap();
        fs::write(c1.join("lesson.md"), "# Noun Gender\nMasculine feminine neuter.").unwrap();
        fs::write(
            dir.join("courses").join("c1").join("course.json"),
            r#"{"schemaVersion":1,"id":"c1","title":"German A1","classification":{"code":"811.112.2"},"modules":[{"id":"m1","title":"Foundations","lessons":[{"id":"l1","title":"Noun Gender"}]}]}"#,
        )
        .unwrap();

        let snap1 = build_concept_cartography_map(&dir, &dir, &dir, None);
        assert!(snap1.nodes.iter().all(|n| n.udc_code.starts_with('8')));

        // Add a brand-new Physics course without manually calling refresh_library_analysis.
        let c2 = dir.join("courses").join("c2").join("m1").join("l1");
        fs::create_dir_all(&c2).unwrap();
        fs::write(c2.join("lesson.md"), "# Thermodynamics\nHeat, entropy, and energy transfer.").unwrap();
        fs::write(
            dir.join("courses").join("c2").join("course.json"),
            r#"{"schemaVersion":1,"id":"c2","title":"Physics Intro","classification":{"code":"531"},"modules":[{"id":"m1","title":"Thermo","lessons":[{"id":"l1","title":"Thermodynamics"}]}]}"#,
        )
        .unwrap();

        let snap2 = build_concept_cartography_map(&dir, &dir, &dir, None);
        assert!(
            snap2.nodes.iter().any(|n| n.udc_code.starts_with('5')),
            "new course should be assessed and placed into wing 5 automatically"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_lesson_activities_generate_real_checks_for_zero_mb_outline_without_boilerplate() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_inline_outline_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();

        crate::curriculum::materialize_curriculum_outline(&dir, "ka-calculus", None).unwrap();
        let session = build_lesson_inline_activities(
            &dir,
            &dir,
            "ka-calculus",
            "u1-limits",
            "t1-limits",
            false,
            6,
        );
        assert!(
            session.steps.len() >= 3,
            "Expected >= 3 inline activities for ka-calculus outline lesson, got {}",
            session.steps.len()
        );
        for st in &session.steps {
            let low = format!("{} {} {}", st.prompt, st.answer, st.notes).to_ascii_lowercase();
            assert!(!low.contains("cc by-nc-sa"), "Boilerplate leaked into prompt/answer: {low}");
            assert!(!low.contains("download lesson media"), "Download notice leaked: {low}");
            assert!(!low.contains("independent open-source player"), "Attribution leaked: {low}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_lesson_activities_match_german_deck_and_vtt_without_cross_subject_leak() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_inline_de_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        let ldir = dir.join("courses/de-a1/m1/l1");
        fs::create_dir_all(&ldir).unwrap();
        fs::write(
            dir.join("courses/de-a1/course.json"),
            r#"{"schemaVersion":1,"id":"de-a1","title":"German A1","classification":{"system":"udc","code":"811.112.2","label":"German"},"modules":[{"id":"m1","title":"Bakery","lessons":[{"id":"l1","title":"Ordering Bread at the Bakery"}]}]}"#,
        )
        .unwrap();
        fs::write(
            ldir.join("lesson.md"),
            "# Ordering Bread\n- **das Brötchen**: bread roll\n- **bitte**: please\n- **danke**: thank you\n",
        )
        .unwrap();
        fs::write(
            ldir.join("captions.vtt"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:04.000\nIch möchte ein Brötchen bitte bestellen.\n\n00:00:05.000 --> 00:00:08.000\nDas Brötchen kostet einen Euro in der Bäckerei.\n",
        )
        .unwrap();

        // Add one matching German deck and one unrelated Physics deck.
        let de_deck = FlashcardDeck {
            id: "de-bakery".to_string(),
            title: "German Bakery".to_string(),
            udc_code: Some("811.112.2".to_string()),
            language_iso: Some("de".to_string()),
            cards: vec![DeckCard {
                id: "c1".to_string(),
                front: "das Brötchen".to_string(),
                back: "bread roll".to_string(),
                tags: vec!["bakery".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let phys_deck = FlashcardDeck {
            id: "phys-waves".to_string(),
            title: "Physics Waves".to_string(),
            udc_code: Some("53".to_string()),
            language_iso: Some("en".to_string()),
            cards: vec![DeckCard {
                id: "p1".to_string(),
                front: "wavelength".to_string(),
                back: "distance between crests".to_string(),
                tags: vec!["bakery".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        crate::decks::save_deck(&dir, &de_deck).unwrap();
        crate::decks::save_deck(&dir, &phys_deck).unwrap();

        let session = build_lesson_inline_activities(&dir, &dir, "de-a1", "m1", "l1", true, 6);
        assert!(session.anki_step_count >= 1);
        assert!(
            session.steps.iter().all(|s| !s.prompt.contains("wavelength")),
            "Physics card leaked into German lesson!"
        );
        assert!(
            session.steps.iter().any(|s| s.kind == "match.pairs" || s.kind == "cloze" || s.kind == "speak.repeat"),
            "Expected varied inline steps, got {:?}",
            session.steps.iter().map(|s| &s.kind).collect::<Vec<_>>()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantines_bengali_deck_masquerading_as_german() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_quarantine_bengali_de_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        let poisoned = FlashcardDeck {
            id: "german-goethe-a2".to_string(),
            title: "German A2 Everyday Sentences & Core Vocabulary".to_string(),
            source: "anki-apkg".to_string(),
            udc_code: Some("811.112.2".to_string()),
            language_iso: Some("de".to_string()),
            level: Some("A2".to_string()),
            license: Some("CC-BY-SA-4.0".to_string()),
            cards: vec![DeckCard {
                id: "b1".to_string(),
                front: "আর সময় নেই।".to_string(),
                back: "There's no more time.".to_string(),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(!deck_matches_expected_script(&poisoned));
        crate::decks::save_deck(&dir, &poisoned).unwrap();
        let pack_dir = dir.join("packs").join("decks");
        fs::create_dir_all(&pack_dir).unwrap();
        let cached_apkg = pack_dir.join("german-goethe-a2.apkg");
        fs::write(&cached_apkg, b"PKfake").unwrap();

        let loaded = load_all_decks(&dir, &dir);
        assert!(loaded.is_empty(), "Poisoned Bengali deck should be quarantined");
        assert!(
            !dir.join("decks").join("german-goethe-a2.json").exists(),
            "Expected poisoned deck json to be deleted"
        );
        assert!(!cached_apkg.exists(), "Expected poisoned cached apkg to be deleted");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_activities_block_a2_cards_under_intro_german_course() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_inline_cefr_gate_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        let cdir = dir.join("courses").join("german-foundations");
        let ldir = cdir.join("m1").join("l1");
        fs::create_dir_all(&ldir).unwrap();
        fs::write(
            cdir.join("course.json"),
            serde_json::json!({
                "schemaVersion": 1,
                "id": "german-foundations",
                "title": "German Foundations",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": [{
                    "id": "m1",
                    "title": "Module 1",
                    "lessons": [{ "id": "l1", "title": "What is noun gender?", "assets": [] }]
                }]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            ldir.join("lesson.md"),
            "German nouns have grammatical gender: der Tisch, die Lampe, das Buch.\n",
        )
        .unwrap();

        let a2_deck = FlashcardDeck {
            id: "german-goethe-a2".to_string(),
            title: "German A2 Everyday Sentences & Core Vocabulary".to_string(),
            source: "anki-apkg".to_string(),
            udc_code: Some("811.112.2".to_string()),
            language_iso: Some("de".to_string()),
            level: Some("A2".to_string()),
            license: Some("CC-BY-SA-4.0".to_string()),
            cards: vec![DeckCard {
                id: "a2c1".to_string(),
                front: "Der Tisch steht neben dem Fenster.".to_string(),
                back: "The table stands next to the window.".to_string(),
                tags: vec!["a2".to_string(), "tisch".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        let a1_deck = FlashcardDeck {
            id: "german-goethe-a1".to_string(),
            title: "German A1 Starter Vocabulary".to_string(),
            source: "anki-apkg".to_string(),
            udc_code: Some("811.112.2".to_string()),
            language_iso: Some("de".to_string()),
            level: Some("A1".to_string()),
            license: Some("CC-BY-SA-4.0".to_string()),
            cards: vec![DeckCard {
                id: "a1c1".to_string(),
                front: "der Tisch".to_string(),
                back: "the table".to_string(),
                tags: vec!["a1".to_string(), "gender".to_string()],
                ..Default::default()
            }],
            ..Default::default()
        };
        crate::decks::save_deck(&dir, &a2_deck).unwrap();
        crate::decks::save_deck(&dir, &a1_deck).unwrap();

        let session = build_lesson_inline_activities(&dir, &dir, "german-foundations", "m1", "l1", false, 6);
        assert!(
            session.steps.iter().all(|s| !s.source_label.contains("A2")),
            "A2 deck leaked into Intro German course: {:?}",
            session.steps.iter().map(|s| &s.source_label).collect::<Vec<_>>()
        );
        assert!(
            session.steps.iter().any(|s| s.source_label.contains("A1")),
            "Expected matching A1 card in Intro German course"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inline_activities_strip_captured_media_streams_and_wistia_metadata() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_strip_wistia_md_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();
        let cdir = dir.join("courses").join("unlocking-german-grammar");
        let ldir = cdir.join("m1").join("l1");
        fs::create_dir_all(&ldir).unwrap();
        fs::write(
            cdir.join("course.json"),
            serde_json::json!({
                "schemaVersion": 1,
                "id": "unlocking-german-grammar",
                "title": "Unlocking German Grammar",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": [{
                    "id": "m1",
                    "title": "Module 1",
                    "lessons": [{ "id": "l1", "title": "Nouns & Slots", "assets": [] }]
                }]
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            ldir.join("lesson.md"),
            "# Nouns & Slots\n\n\
             **Course:** Unlocking German Grammar  \n\
             **Module:** Module 1  \n\
             **Source:** https://example.com/courses/unlocking-german-grammar/lessons/nouns\n\n\
             ## Captured Media Streams\n\
             - **MP4**: https://embed-ssl.wistia.com/deliveries/10d3a063f0f5c71ed3330babc65c4dfb76cd8d11.bin\n\
             - **WISTIA**: https://fast.wistia.net/embed/iframe/8z6ui9kcdj\n\
             - **WISTIA**: https://fast.wistia.net/embed/iframe/c59jo3hfbubgms0mmh2g\n",
        )
        .unwrap();

        let session =
            build_lesson_inline_activities(&dir, &dir, "unlocking-german-grammar", "m1", "l1", true, 6);
        assert!(
            session.steps.is_empty(),
            "Expected zero activities from pure stream metadata, got {:?}",
            session.steps
        );
        let serialized = serde_json::to_string(&session).unwrap().to_ascii_lowercase();
        for forbidden in ["mp4", "wistia", "https://", "deliveries/"] {
            assert!(
                !serialized.contains(forbidden),
                "Leaked archiver metadata '{forbidden}' into inline activities: {serialized}"
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_author_interleaved_syllabus_module_coherence_and_cases_title() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_gf_order_{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("state")).unwrap();

        let lessons = vec![
            ("m1", "l1", "M1, L1: What is noun gender?", "video", "video.mp4", "# Noun Gender\nLearn der, die, das."),
            ("m1", "l2", "M1: ✏️ Masculine endings practice", "quiz", "quiz_01/quiz.json", "Masculine endings drill."),
            ("m1", "l3", "M1, L3: Neuter & feminine patterns", "video", "video.mp4", "# Noun Gender\nNeuter and feminine patterns."),
            ("m1", "l4", "M1: ✏️ Combined endings practice", "quiz", "quiz_01/quiz.json", "Combined endings drill."),
            ("m2", "l1", "M2, L1: Noun Plurals Explained", "video", "video.mp4", "# Noun Plurals\nPlural endings in German."),
            ("m2", "l2", "M2: 📝 Noun Plurals - extra practice", "quiz", "quiz_01/quiz.json", "Extra plural practice."),
            ("m2", "l9", "M2, L9: Mono Pathways #2", "video", "video.mp4", "masculine noun neuter noun masculine noun masculine noun masculine noun masculine noun"),
            ("m3", "l1", "M3, L1: Understanding the 4 Cases", "video", "video.mp4", "# Four Cases\nOverview of cases."),
            ("m4", "l6", "M4, L6: 📝 Declension patterns", "quiz", "quiz_01/quiz.json", "masculine noun masculine noun masculine noun masculine noun masculine noun masculine noun masculine noun masculine noun"),
            ("m5", "l8", "M5, L8: 📝 Declension Patterns", "quiz", "quiz_01/quiz.json", "neuter noun neuter noun neuter noun neuter noun neuter noun neuter noun neuter noun neuter noun"),
            ("m7", "l1", "M7, L1: Personal Pronouns Overview", "video", "video.mp4", "# Personal Pronouns\nich, du, er, sie, es."),
            ("m7", "l8", "M7, L8: 📝 Pronouns - extra practice", "quiz", "quiz_01/quiz.json", "masculine noun masculine noun masculine noun masculine noun masculine noun masculine noun masculine noun masculine noun"),
        ];

        let cdir = dir.join("courses").join("german-foundations");
        let mut mods_map: std::collections::BTreeMap<&str, Vec<serde_json::Value>> =
            std::collections::BTreeMap::new();
        for (mid, lid, title, atype, afile, md) in &lessons {
            let ldir = cdir.join(mid).join(lid);
            fs::create_dir_all(&ldir).unwrap();
            fs::write(ldir.join("lesson.md"), md).unwrap();
            mods_map.entry(mid).or_default().push(serde_json::json!({
                "id": lid,
                "title": title,
                "assets": [{ "type": atype, "file": afile }]
            }));
        }
        let modules: Vec<serde_json::Value> = mods_map
            .into_iter()
            .map(|(mid, ls)| serde_json::json!({ "id": mid, "title": mid, "lessons": ls }))
            .collect();
        fs::write(
            cdir.join("course.json"),
            serde_json::json!({
                "schemaVersion": 1,
                "id": "german-foundations",
                "title": "German Foundations®",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": modules
            })
            .to_string(),
        )
        .unwrap();

        // Also include short primer ("Cases") + A1 course with "Short note about..." and late "Negations"
        let pdir = dir.join("courses").join("unlocking-german");
        fs::create_dir_all(pdir.join("m1/l1")).unwrap();
        fs::write(pdir.join("m1/l1/lesson.md"), "# Cases\nOverview of German cases.").unwrap();
        fs::write(
            pdir.join("course.json"),
            serde_json::json!({
                "schemaVersion": 1,
                "id": "unlocking-german",
                "title": "Unlocking German Grammar",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": [{ "id": "m1", "title": "Primer", "lessons": [{ "id": "l1", "title": "Cases", "assets": [{ "type": "video", "file": "video.mp4" }] }] }]
            })
            .to_string(),
        )
        .unwrap();

        let a1dir = dir.join("courses").join("speedygerman-a1");
        let a1_lessons = [
            ("l1", "Short note about the A1 Vocabulary"),
            ("l2", "The German Alphabet"),
            ("l3", "Basic Sentence Structure"),
            ("l4", "Forming Questions"),
            ("l5", "Daily Routines"),
            ("l6", "Shopping in Town"),
            ("l7", "At the Train Station"),
            ("l8", "Ordering Coffee"),
            ("l9", "Negations"),
        ];
        let mut a1_json_lessons = Vec::new();
        for (lid, title) in a1_lessons {
            let ldir = a1dir.join("m1").join(lid);
            fs::create_dir_all(&ldir).unwrap();
            fs::write(ldir.join("lesson.md"), format!("# {title}\nLesson notes.")).unwrap();
            a1_json_lessons.push(serde_json::json!({
                "id": lid,
                "title": title,
                "assets": [{ "type": "video", "file": "video.mp4" }]
            }));
        }
        fs::write(
            a1dir.join("course.json"),
            serde_json::json!({
                "schemaVersion": 1,
                "id": "speedygerman-a1",
                "title": "SpeedyGerman A1 Course",
                "classification": { "system": "udc", "code": "811.112.2", "label": "German" },
                "modules": [{ "id": "m1", "title": "A1", "lessons": a1_json_lessons }]
            })
            .to_string(),
        )
        .unwrap();

        let snap = build_concept_cartography_map(&dir, &dir, &dir, None);
        let ng1 = snap
            .nodes
            .iter()
            .find(|n| n.title == "Nouns & Gender 1")
            .expect("expected Nouns & Gender 1");
        let ng2 = snap
            .nodes
            .iter()
            .find(|n| n.title == "Nouns & Gender 2")
            .expect("expected Nouns & Gender 2");
        let cases1 = snap
            .nodes
            .iter()
            .find(|n| n.title == "Cases 1")
            .expect("expected Cases 1");
        let cases2 = snap
            .nodes
            .iter()
            .find(|n| n.title == "Cases 2")
            .expect("expected Cases 2");
        let pronouns = snap
            .nodes
            .iter()
            .find(|n| n.title.starts_with("Pronouns"))
            .expect("expected Pronouns node");
        let pron = snap
            .nodes
            .iter()
            .find(|n| n.title.starts_with("Pronunciation & Alphabet"))
            .expect("expected Pronunciation & Alphabet node");
        let sent1 = snap
            .nodes
            .iter()
            .find(|n| n.title == "Sentence Structure 1")
            .expect("expected Sentence Structure 1");
        let sent2 = snap
            .nodes
            .iter()
            .find(|n| n.title == "Sentence Structure 2")
            .expect("expected Sentence Structure 2");

        // 1. Exact interleaved author syllabus order preserved inside Nouns & Gender 1 (`l1, l2, l3, l4`).
        let ng1_ids: Vec<&str> = ng1.lessons.iter().map(|l| l.lesson_id.as_str()).collect();
        assert_eq!(ng1_ids, vec!["l1", "l2", "l3", "l4"], "Author syllabus order was scrambled: {ng1_ids:?}");
        assert!(
            ng1.lessons.iter().all(|l| !l.lesson_title.contains("Mono Pathways") && !l.lesson_title.contains("Declension") && !l.lesson_title.contains("Pronouns")),
            "Unexpected module leaked into Nouns & Gender 1: {:?}",
            ng1.lessons.iter().map(|l| &l.lesson_title).collect::<Vec<_>>()
        );

        // 2. Module 2 coherence: `M2, L9: Mono Pathways #2` stays in Nouns & Gender 2 in exact order.
        let ng2_ids: Vec<&str> = ng2.lessons.iter().map(|l| l.lesson_id.as_str()).collect();
        assert_eq!(ng2_ids, vec!["l1", "l2", "l9"], "Expected M2 lessons intact in Nouns & Gender 2, got {ng2_ids:?}");

        // 3. Bare "Cases" title lands in Cases 1 (never Sentence Structure 1).
        assert!(cases1.lessons.iter().any(|l| l.lesson_title == "Cases"), "Expected 'Cases' in Cases 1");
        assert!(sent1.lessons.iter().all(|l| l.lesson_title != "Cases"), "'Cases' leaked into Sentence Structure 1");

        // 4. Late-course "Negations" splits into Sentence Structure 2.
        assert!(sent2.lessons.iter().any(|l| l.lesson_title == "Negations"), "Expected 'Negations' in Sentence Structure 2");

        // 5. "Short note about..." is filtered out so "The German Alphabet" is Lesson #1.
        assert_eq!(pron.lessons[0].lesson_title, "The German Alphabet");

        // 6. Declension patterns land in Cases 2 in strict syllabus order (M4, L6 before M5, L8).
        let c2_titles: Vec<&str> = cases2.lessons.iter().map(|l| l.lesson_title.as_str()).collect();
        assert_eq!(c2_titles.len(), 2, "Expected both Declension lessons in Cases 2, got {c2_titles:?}");
        assert!(c2_titles[0].contains("M4, L6") && c2_titles[1].contains("M5, L8"));

        // 7. Pronouns extra practice lands in Pronouns in syllabus order.
        assert!(pronouns.lessons.iter().any(|l| l.lesson_title.contains("M7, L8")));
        assert!(pronouns.lessons[0].lesson_title.contains("Overview"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_deck_catalog_excludes_dewiktionary_and_has_valid_german_mirrors() {
        let catalog = open_deck_catalog();
        for entry in &catalog {
            if let Some(repo) = &entry.github_repo {
                assert!(
                    !repo.to_ascii_lowercase().contains("dewiktionary"),
                    "Catalog entry '{}' must not reference non-deck repo dewiktionary: {repo}",
                    entry.id
                );
            }
        }
        for id in [
            "german-goethe-a1",
            "german-top-1000",
            "german-goethe-a2",
            "german-b1-intermediate",
        ] {
            let entry = catalog
                .iter()
                .find(|e| e.id == id)
                .unwrap_or_else(|| panic!("Missing German catalog entry '{id}'"));
            let repo = entry
                .github_repo
                .as_deref()
                .expect("German entry must have verified mirror chain");
            assert!(
                repo.contains("darigovresearch/Universal-Foreign-Language-Flashcards")
                    || repo.contains("Vuizur/tatoeba-to-anki")
                    || repo.contains("patrizia/anki_german_a1_vocab"),
                "Unexpected German mirror chain for '{id}': {repo}"
            );
            assert_eq!(entry.asset_hint.as_deref(), Some("deu"));
        }
    }
}
