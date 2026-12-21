//! `lang_pack.rs` — Language-scoped, P2P-first concept & CEFR vocabulary pack engine.
//!
//! Design principles:
//!   1. **Zero bloat & strict language scoping:** Only loads/applies a language pack when a
//!      course's resolved UDC code belongs to that language branch (e.g. `811.112.2` -> `de`).
//!      A Woodworking (`674`) or Blender (`004.9`) course never loads language packs.
//!   2. **P2P-first resolution ladder:** Packs live on disk at `<archive_root>/packs/lang-<iso>/pack.json`,
//!      content-addressed by SHA-256 (`contentHash`) so connected `iroh` P2P peers / Study Commons
//!      friends / Freenet contracts serve them first, with signed HTTPS static packs as fallback.
//!   3. **Archive-harvested boost:** Any CEFR vocabulary list already shelved inside the learner's
//!      own archive (e.g. `"Complete A1 Vocabulary List"`) can merge its lemmas into the active
//!      session profile automatically with zero network calls.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

pub const LANGUAGE_PACK_SCHEMA_VERSION: u32 = 1;

/// Network/storage resolution priority for on-demand language packs.
pub const PACK_RESOLUTION_LADDER: &[&str] = &[
    "local-archive",
    "iroh-p2p",
    "freenet-contract",
    "https-fallback",
];

/// One deterministic cross-lingual concept tagging rule inside a language pack.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConceptPattern {
    /// Canonical concept ID (e.g. `"de:grammar:noun-gender"`).
    pub id: String,
    pub label: String,
    /// Typical CEFR band where this concept is first introduced (`"A1"`..`"C2"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cefr_level: Option<String>,
    /// Case-insensitive phrases or distinctive keywords (in either the target language or
    /// instruction language) whose presence tags a lesson with this concept.
    pub phrases: Vec<String>,
}

/// On-disk / P2P-distributable language pack (`<archive_root>/packs/lang-<iso>/pack.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguagePack {
    pub schema_version: u32,
    /// Reverse-DNS pack ID (e.g. `"org.anamnesis.lang.de"`).
    pub id: String,
    /// ISO 639-1 language code (e.g. `"de"`).
    pub language: String,
    /// UDC prefix this pack applies to (e.g. `"811.112.2"` for German).
    pub udc_prefix: String,
    pub license: String,
    /// Optional SHA-256 hex digest of the canonical payload for P2P verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
    /// Preferred acquisition order (`local-archive` -> `iroh-p2p` -> `freenet-contract` -> `https-fallback`).
    #[serde(default = "default_resolution_ladder")]
    pub resolution_ladder: Vec<String>,
    /// Deterministic grammar/topic concept rules.
    #[serde(default)]
    pub concepts: Vec<ConceptPattern>,
    /// CEFR level (`"A1"`, `"A2"`, `"B1"`, `"B2"`, `"C1"`) -> lowercase indicator words/lemmas.
    #[serde(default)]
    pub cefr_vocab: BTreeMap<String, Vec<String>>,
}

fn default_resolution_ladder() -> Vec<String> {
    PACK_RESOLUTION_LADDER.iter().map(|s| (*s).to_string()).collect()
}

/// Vocabulary + sentence-complexity CEFR estimate produced by a language pack.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VocabLevelEstimate {
    pub level: String,
    /// Confidence 0..=100 based on how many known CEFR-banded tokens matched.
    pub confidence: u32,
    pub matched_tokens: usize,
    pub avg_sentence_words: f64,
    /// Per-band hit counts (`A1`..`C1`) for transparent inspection.
    pub band_hits: BTreeMap<String, usize>,
}

/// Map a UDC code under the `811.*` Languages wing to an ISO language code when known.
pub fn language_iso_for_udc(udc_code: &str) -> Option<&'static str> {
    let code = udc_code.trim();
    if code.starts_with("811.112.2") {
        Some("de")
    } else if code.starts_with("811.133.1") {
        Some("fr")
    } else if code.starts_with("811.134.2") {
        Some("es")
    } else if code.starts_with("811.131.1") {
        Some("it")
    } else if code.starts_with("811.134.3") {
        Some("pt")
    } else if code.starts_with("811.112.5") {
        Some("nl")
    } else if code.starts_with("811.113.6") {
        Some("sv")
    } else if code.starts_with("811.161.1") {
        Some("ru")
    } else if code.starts_with("811.161.2") {
        Some("uk")
    } else if code.starts_with("811.162.1") {
        Some("pl")
    } else if code.starts_with("811.411.21") {
        Some("ar")
    } else if code.starts_with("811.521") {
        Some("ja")
    } else if code.starts_with("811.581") {
        Some("zh")
    } else if code.starts_with("811.531") {
        Some("ko")
    } else if code.starts_with("811.111") {
        Some("en")
    } else {
        None
    }
}

/// Disk path where an on-demand / P2P-fetched language pack lives:
/// `<archive_root>/packs/lang-<iso>/pack.json`.
pub fn language_pack_path(archive_root: &Path, iso: &str) -> PathBuf {
    archive_root
        .join("packs")
        .join(format!("lang-{}", iso.trim().to_ascii_lowercase()))
        .join("pack.json")
}

/// Load a language pack strictly when `udc_code` belongs to a supported language branch.
/// Prefers an on-disk / P2P-synced `<archive_root>/packs/lang-<iso>/pack.json` (merging on top
/// of the lightweight built-in seed when available). Returns `None` for non-language UDCs.
pub fn load_language_pack_for_udc(archive_root: &Path, udc_code: &str) -> Option<LanguagePack> {
    let iso = language_iso_for_udc(udc_code)?;
    let mut base = builtin_seed_pack(iso);
    let disk_path = language_pack_path(archive_root, iso);
    if let Ok(raw) = std::fs::read_to_string(&disk_path) {
        if let Ok(disk_pack) = serde_json::from_str::<LanguagePack>(&raw) {
            if disk_pack.language.eq_ignore_ascii_case(iso) {
                base = match base {
                    Some(mut seed) => {
                        merge_pack_into(&mut seed, disk_pack);
                        Some(seed)
                    }
                    None => Some(disk_pack),
                };
            }
        }
    }
    base
}

fn merge_pack_into(target: &mut LanguagePack, extra: LanguagePack) {
    if extra.content_hash.is_some() {
        target.content_hash = extra.content_hash;
    }
    let existing_ids: HashSet<String> = target.concepts.iter().map(|c| c.id.clone()).collect();
    for c in extra.concepts {
        if !existing_ids.contains(&c.id) {
            target.concepts.push(c);
        }
    }
    for (band, words) in extra.cefr_vocab {
        let slot = target.cefr_vocab.entry(band).or_default();
        let mut seen: HashSet<String> = slot.iter().cloned().collect();
        for w in words {
            let clean = w.trim().to_lowercase();
            if !clean.is_empty() && seen.insert(clean.clone()) {
                slot.push(clean);
            }
        }
    }
}

impl LanguagePack {
    /// Enrich this runtime pack with target-language words harvested from explicit CEFR
    /// vocabulary-list lessons already present inside the user's local archive (e.g.
    /// `"Complete A1 Vocabulary List"`), keeping earlier (lower-CEFR) bands exclusive.
    pub fn harvest_archive_vocab_lesson(&mut self, lesson_title: &str, text: &str) {
        let lower_title = lesson_title.to_lowercase();
        let is_vocab_list = lower_title.contains("vocabulary list")
            || lower_title.contains("word list")
            || lower_title.contains("wortliste")
            || lower_title.contains("wortschatz")
            || lower_title.contains("verb list");
        if !is_vocab_list {
            return;
        }
        let band = ["A1", "A2", "B1", "B2", "C1"].into_iter().find(|b| {
            lower_title
                .split(|c: char| !c.is_alphanumeric())
                .any(|tok| tok.eq_ignore_ascii_case(b))
        });
        let Some(band) = band else {
            return;
        };

        let mut already_in_other_bands: HashSet<String> = HashSet::new();
        for (k, vs) in &self.cefr_vocab {
            if k != band {
                for v in vs {
                    already_in_other_bands.insert(v.clone());
                }
            }
        }
        let slot = self.cefr_vocab.entry(band.to_string()).or_default();
        let mut seen: HashSet<String> = slot.iter().cloned().collect();
        for tok in text.split(|c: char| !c.is_alphabetic()) {
            let w = tok.to_lowercase();
            if w.chars().count() >= 4
                && !already_in_other_bands.contains(&w)
                && seen.insert(w.clone())
            {
                slot.push(w);
            }
        }
    }

    /// Deterministically match concept tags in a lesson's title/heading + body text.
    ///
    /// To prevent passing mentions (e.g. a 3-row `Nom/Akk/Dat` chart inside an unrelated 2,500-word
    /// lesson) from over-tagging unrelated lessons, a concept matches when:
    ///   - any of its phrases appears in `headline_text` (lesson title, module title, quiz title,
    ///     PDF filename, or Markdown `#`/`##` headings), OR
    ///   - its phrases occur with sustained density across `body_text` (`>= 5` hits, scaling with
    ///     transcript length up to `16` hits).
    pub fn match_concepts(&self, headline_text: &str, body_text: &str) -> Vec<String> {
        let head = normalize_phrase_haystack(headline_text);
        let has_body = !body_text.trim().is_empty();
        let body = if has_body {
            normalize_phrase_haystack(body_text)
        } else {
            String::new()
        };
        let min_body_hits = if has_body {
            (body.split_whitespace().count() / 220).clamp(5, 16)
        } else {
            usize::MAX
        };
        let mut matched = Vec::new();

        for pattern in &self.concepts {
            let mut body_hits = 0usize;
            let mut hit_head = false;
            for phrase in &pattern.phrases {
                let needle = normalize_phrase_haystack(phrase);
                if needle.trim().is_empty() {
                    continue;
                }
                if contains_whole_phrase(&head, &needle) {
                    hit_head = true;
                    break;
                }
                if has_body {
                    body_hits += count_whole_phrase(&body, &needle);
                    if body_hits >= min_body_hits {
                        break;
                    }
                }
            }
            if hit_head || (has_body && body_hits >= min_body_hits) {
                matched.push(pattern.id.clone());
            }
        }
        matched
    }

    /// Deterministically match concept tags in a lesson's title/heading + body text, ranked by
    /// match strength (headline hits before body hits, longer specific phrase matches before
    /// short ones, specific concepts before broad `noun-gender`/`present-conjugation` fallbacks).
    pub fn match_concepts_ranked(&self, headline_text: &str, body_text: &str) -> Vec<String> {
        let head = normalize_phrase_haystack(headline_text);
        let has_body = !body_text.trim().is_empty();
        let body = if has_body {
            normalize_phrase_haystack(body_text)
        } else {
            String::new()
        };
        let min_body_hits = if has_body {
            (body.split_whitespace().count() / 220).clamp(5, 16)
        } else {
            usize::MAX
        };
        // (is_head, score, specificity_bonus, orig_idx, id)
        let mut ranked: Vec<(bool, usize, u8, usize, &str)> = Vec::new();

        for (idx, pattern) in self.concepts.iter().enumerate() {
            let tail = pattern.id.rsplit(':').next().unwrap_or(pattern.id.as_str());
            let specificity = if matches!(tail, "noun-gender" | "present-conjugation") {
                0u8
            } else {
                1u8
            };
            let mut best_head_len = 0usize;
            let mut body_hits = 0usize;
            for phrase in &pattern.phrases {
                let needle = normalize_phrase_haystack(phrase);
                if needle.trim().is_empty() {
                    continue;
                }
                if contains_whole_phrase(&head, &needle) {
                    let len = needle.chars().count();
                    if len > best_head_len {
                        best_head_len = len;
                    }
                } else if has_body && best_head_len == 0 {
                    body_hits += count_whole_phrase(&body, &needle);
                }
            }
            if best_head_len > 0 {
                ranked.push((true, best_head_len, specificity, idx, pattern.id.as_str()));
            } else if has_body && body_hits >= min_body_hits {
                ranked.push((false, body_hits, specificity, idx, pattern.id.as_str()));
            }
        }
        ranked.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| b.2.cmp(&a.2))
                .then_with(|| a.3.cmp(&b.3))
        });
        ranked.into_iter().map(|(_, _, _, _, id)| id.to_string()).collect()
    }

    /// Pre-compile normalized concept phrases once for fast matching across many cards/lessons.
    pub fn compile(&self) -> CompiledLanguagePack<'_> {
        CompiledLanguagePack::new(self)
    }

    /// Score a text's CEFR vocabulary & sentence-length profile.
    pub fn estimate_vocab_level(&self, text: &str) -> Option<VocabLevelEstimate> {
        if self.cefr_vocab.is_empty() {
            return None;
        }
        let mut word_to_band: HashMap<&str, (&str, f64)> = HashMap::new();
        for (band, rank) in [("A1", 0.0), ("A2", 1.0), ("B1", 2.0), ("B2", 3.0), ("C1", 4.0)] {
            if let Some(words) = self.cefr_vocab.get(band) {
                for w in words {
                    word_to_band.entry(w.as_str()).or_insert((band, rank));
                }
            }
        }
        if word_to_band.is_empty() {
            return None;
        }

        let mut band_hits: BTreeMap<String, usize> = BTreeMap::new();
        let mut total_matched = 0usize;
        let mut upper_weight_sum = 0.0f64;
        let mut weight_total = 0.0f64;

        let mut total_words = 0usize;
        for raw in text.split(|c: char| !c.is_alphabetic()) {
            if raw.chars().count() < 3 {
                continue;
            }
            total_words += 1;
            let low = raw.to_lowercase();
            if let Some(&(band, rank)) = word_to_band.get(low.as_str()) {
                *band_hits.entry(band.to_string()).or_insert(0) += 1;
                total_matched += 1;
                // Higher-level words carry slightly higher diagnostic weight because B1/B2 texts
                // naturally still contain 60-70% A1/A2 core vocabulary.
                let w = 1.0 + rank * 0.85;
                upper_weight_sum += rank * w;
                weight_total += w;
            }
        }

        if total_matched < 5 || weight_total <= 0.0 {
            return None;
        }

        let sentence_count = text
            .chars()
            .filter(|c| matches!(c, '.' | '?' | '!'))
            .count()
            .max(1);
        let avg_sentence_words =
            ((total_words as f64 / sentence_count as f64) * 10.0).round() / 10.0;

        // Gentle sentence-length nudge (+/- 0.25 band): <9 words/sentence leans A1, >18 leans B1+.
        let sentence_nudge = if avg_sentence_words < 9.0 {
            -0.2
        } else if avg_sentence_words > 18.0 {
            0.25
        } else {
            0.0
        };

        let mean_rank = ((upper_weight_sum / weight_total) + sentence_nudge).clamp(0.0, 4.0);
        // Calibrated thresholds: even B1 material uses many A1 base words, so a weighted rank
        // around ~0.55 is already A2 and ~1.15+ is B1.
        let idx = if mean_rank < 0.50 {
            0
        } else if mean_rank < 1.15 {
            1
        } else if mean_rank < 1.95 {
            2
        } else if mean_rank < 2.75 {
            3
        } else {
            4
        };
        let names = ["A1", "A2", "B1", "B2", "C1"];
        let confidence = ((total_matched.min(80) as f64 / 80.0) * 100.0).round() as u32;

        Some(VocabLevelEstimate {
            level: names[idx].to_string(),
            confidence,
            matched_tokens: total_matched,
            avg_sentence_words,
            band_hits,
        })
    }
}

/// Pre-compiled concept matcher for a [`LanguagePack`] that normalizes phrases once instead of
/// re-normalizing them for every card or lesson.
pub struct CompiledLanguagePack<'a> {
    concepts: Vec<(&'a str, Vec<String>)>,
}

impl<'a> CompiledLanguagePack<'a> {
    pub fn new(pack: &'a LanguagePack) -> Self {
        let concepts = pack
            .concepts
            .iter()
            .map(|pat| {
                let phrases = pat
                    .phrases
                    .iter()
                    .map(|p| normalize_phrase_haystack(p))
                    .filter(|n| !n.trim().is_empty())
                    .collect();
                (pat.id.as_str(), phrases)
            })
            .collect();
        Self { concepts }
    }

    pub fn match_concepts(&self, headline_text: &str, body_text: &str) -> Vec<String> {
        let head = normalize_phrase_haystack(headline_text);
        let has_body = !body_text.trim().is_empty();
        let body = if has_body {
            normalize_phrase_haystack(body_text)
        } else {
            String::new()
        };
        let min_body_hits = if has_body {
            (body.split_whitespace().count() / 220).clamp(5, 16)
        } else {
            usize::MAX
        };
        let mut matched = Vec::new();

        for (id, phrases) in &self.concepts {
            let mut body_hits = 0usize;
            let mut hit_head = false;
            for needle in phrases {
                if contains_whole_phrase(&head, needle) {
                    hit_head = true;
                    break;
                }
                if has_body {
                    body_hits += count_whole_phrase(&body, needle);
                    if body_hits >= min_body_hits {
                        break;
                    }
                }
            }
            if hit_head || (has_body && body_hits >= min_body_hits) {
                matched.push((*id).to_string());
            }
        }
        matched
    }
}

/// Pad alphanumeric tokens with single spaces on both sides so whole-phrase matching is exact
/// and O(n) without regex backtracking.
fn normalize_phrase_haystack(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push(' ');
    let mut last_space = true;
    for c in s.chars() {
        if c.is_alphanumeric() {
            for low in c.to_lowercase() {
                out.push(low);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if !last_space {
        out.push(' ');
    }
    out
}

fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
    haystack.contains(needle)
}

fn count_whole_phrase(haystack: &str, needle: &str) -> usize {
    if needle.len() <= 2 {
        return 0;
    }
    haystack.matches(needle).count()
}

/// Shared conversational & thematic concept patterns applicable across any `811.*` language
/// course (EN instruction cues plus common DE/ES/FR/IT/PT/NL headings).
fn universal_thematic_patterns(iso: &str) -> Vec<ConceptPattern> {
    vec![
        ConceptPattern {
            id: format!("{iso}:theme:greetings-introductions"),
            label: "Greetings & Introductions".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "greetings".into(),
                "greeting".into(),
                "saying hello".into(),
                "saying goodbye".into(),
                "goodbye".into(),
                "introducing yourself".into(),
                "introduce yourself".into(),
                "introductions".into(),
                "polite phrases".into(),
                "courtesy".into(),
                // DE
                "begrüßung".into(),
                "sich vorstellen".into(),
                "abschied".into(),
                "hallo und tschüss".into(),
                "höflichkeit".into(),
                "guten tag".into(),
                "guten morgen".into(),
                "auf wiedersehen".into(),
                // ES/FR/IT/PT/NL
                "saludos".into(),
                "presentarse".into(),
                "despedidas".into(),
                "salutations".into(),
                "se présenter".into(),
                "saluti".into(),
                "presentarsi".into(),
                "cumprimentos".into(),
                "begroeting".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:numbers-time-dates"),
            label: "Numbers, Time & Dates".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "numbers".into(),
                "counting".into(),
                "telling time".into(),
                "clock".into(),
                "days of the week".into(),
                "weekdays".into(),
                "months".into(),
                "dates".into(),
                "calendar".into(),
                // DE
                "zahlen".into(),
                "zählen".into(),
                "uhrzeit".into(),
                "wie spät".into(),
                "wochentage".into(),
                "monate".into(),
                "datum".into(),
                "kalender".into(),
                // ES/FR/IT
                "números".into(),
                "la hora".into(),
                "días de la semana".into(),
                "nombres".into(),
                "quelle heure".into(),
                "jours de la semaine".into(),
                "numeri".into(),
                "che ora".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:food-dining-cafe"),
            label: "Food, Drink & Café".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "ordering food".into(),
                "ordering coffee".into(),
                "at the restaurant".into(),
                "restaurant".into(),
                "at the cafe".into(),
                "at the café".into(),
                "coffee shop".into(),
                "at the bakery".into(),
                "bakery".into(),
                "food and drink".into(),
                "food drink".into(),
                "drinks".into(),
                "breakfast".into(),
                "dinner".into(),
                "lunch".into(),
                "menu".into(),
                // DE
                "im restaurant".into(),
                "im café".into(),
                "im cafe".into(),
                "bäckerei".into(),
                "essen und trinken".into(),
                "essen trinken".into(),
                "speisekarte".into(),
                "frühstück".into(),
                "mittagessen".into(),
                "abendessen".into(),
                "bestellen".into(),
                // ES/FR/IT
                "en el restaurante".into(),
                "comida y bebida".into(),
                "au restaurant".into(),
                "nourriture".into(),
                "al ristorante".into(),
                "cibo".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:shopping-money"),
            label: "Shopping & Money".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "shopping".into(),
                "at the supermarket".into(),
                "supermarket".into(),
                "grocery store".into(),
                "groceries".into(),
                "buying".into(),
                "prices".into(),
                "paying".into(),
                "money".into(),
                "currency".into(),
                // DE
                "einkaufen".into(),
                "supermarkt".into(),
                "im geschäft".into(),
                "bezahlen".into(),
                "preise".into(),
                "lebensmittel".into(),
                "geld".into(),
                "wie viel kostet".into(),
                // ES/FR/IT
                "compras".into(),
                "supermercado".into(),
                "faire les courses".into(),
                "argent".into(),
                "spesa".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:travel-directions"),
            label: "Travel & Directions".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "asking for directions".into(),
                "directions".into(),
                "public transit".into(),
                "public transport".into(),
                "train station".into(),
                "at the station".into(),
                "at the airport".into(),
                "airport".into(),
                "hotel".into(),
                "travel".into(),
                "transportation".into(),
                "getting around".into(),
                // DE
                "wegbeschreibung".into(),
                "nach dem weg".into(),
                "am bahnhof".into(),
                "bahnhof".into(),
                "flughafen".into(),
                "reisen".into(),
                "verkehrsmittel".into(),
                "unterwegs".into(),
                "fahrkarte".into(),
                // ES/FR/IT
                "direcciones".into(),
                "viajes".into(),
                "transporte".into(),
                "voyage".into(),
                "itinéraire".into(),
                "viaggio".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:home-daily-routine"),
            label: "Home & Daily Life".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "daily routine".into(),
                "everyday life".into(),
                "at home".into(),
                "apartment".into(),
                "rooms".into(),
                "furniture".into(),
                "household".into(),
                "free time".into(),
                "hobbies".into(),
                // DE
                "alltag".into(),
                "tagesablauf".into(),
                "wohnung".into(),
                "möbel".into(),
                "zu hause".into(),
                "freizeit".into(),
                "hobbys".into(),
                "haushalt".into(),
                // ES/FR/IT
                "rutina diaria".into(),
                "casa".into(),
                "quotidien".into(),
                "maison".into(),
                "vita quotidiana".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:family-people"),
            label: "Family & Relationships".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "family".into(),
                "family members".into(),
                "relatives".into(),
                "friends".into(),
                "describing people".into(),
                "relationships".into(),
                // DE
                "familie".into(),
                "verwandte".into(),
                "freunde".into(),
                "personen beschreiben".into(),
                // ES/FR/IT
                "familia".into(),
                "amigos".into(),
                "famille".into(),
                "amis".into(),
                "famiglia".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:work-study"),
            label: "Work & Study".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "professions".into(),
                "jobs".into(),
                "at work".into(),
                "workplace".into(),
                "office".into(),
                "university".into(),
                "school".into(),
                "career".into(),
                // DE
                "berufe".into(),
                "arbeit".into(),
                "im büro".into(),
                "büro".into(),
                "studium".into(),
                "schule".into(),
                "universität".into(),
                // ES/FR/IT
                "trabajo".into(),
                "profesiones".into(),
                "travail".into(),
                "métiers".into(),
                "lavoro".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:weather-nature"),
            label: "Weather & Seasons".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "weather".into(),
                "seasons".into(),
                "climate".into(),
                "nature".into(),
                "forecast".into(),
                // DE
                "wetter".into(),
                "jahreszeiten".into(),
                "klima".into(),
                "natur".into(),
                // ES/FR/IT
                "el tiempo".into(),
                "estaciones".into(),
                "météo".into(),
                "saisons".into(),
                "meteo".into(),
                "stagioni".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:theme:health-body"),
            label: "Health & Wellness".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "at the doctor".into(),
                "doctor".into(),
                "health".into(),
                "body parts".into(),
                "pharmacy".into(),
                "illness".into(),
                "symptoms".into(),
                // DE
                "beim arzt".into(),
                "arzt".into(),
                "gesundheit".into(),
                "körper".into(),
                "körperteile".into(),
                "apotheke".into(),
                "krankheit".into(),
                // ES/FR/IT
                "salud".into(),
                "médico".into(),
                "cuerpo".into(),
                "santé".into(),
                "médecin".into(),
                "salute".into(),
            ],
        },
    ]
}

/// Shared grammar concept patterns for non-German `811.*` language courses so Spanish, French,
/// Italian, Japanese, Korean, Mandarin, etc. also receive clean Tier 1 branches offline.
fn universal_grammar_patterns(iso: &str) -> Vec<ConceptPattern> {
    vec![
        ConceptPattern {
            id: format!("{iso}:grammar:alphabet-pronunciation"),
            label: "Alphabet & Pronunciation".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "alphabet".into(),
                "pronunciation".into(),
                "phonetics".into(),
                "writing system".into(),
                "accents".into(),
                "tones".into(),
                "vowels".into(),
                "consonants".into(),
                "hiragana".into(),
                "katakana".into(),
                "hangul".into(),
                "pinyin".into(),
                "cyrillic".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:noun-gender"),
            label: "Nouns & Gender".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "noun gender".into(),
                "grammatical gender".into(),
                "masculine feminine".into(),
                "articles".into(),
                "definite article".into(),
                "indefinite article".into(),
                "noun plurals".into(),
                "plural forms".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:cases-overview"),
            label: "Grammatical Cases".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "grammatical cases".into(),
                "case system".into(),
                "case structure".into(),
                "four cases".into(),
                "the cases".into(),
                "cases".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:personal-pronouns"),
            label: "Personal Pronouns".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "personal pronoun".into(),
                "personal pronouns".into(),
                "subject pronouns".into(),
                "object pronouns".into(),
                "possessive pronouns".into(),
                "possessive pronoun".into(),
                "demonstrative pronouns".into(),
                "indefinite pronouns".into(),
                "pronouns".into(),
                "pronoun".into(),
                "pronomen".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:declensions"),
            label: "Declension Patterns".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "declension patterns".into(),
                "declension pattern".into(),
                "declensions".into(),
                "declension".into(),
                "strong declension".into(),
                "weak declension".into(),
                "mixed declension".into(),
                "strong endings".into(),
                "weak endings".into(),
                "mixed endings".into(),
                "der words".into(),
                "ein words".into(),
                "determiners".into(),
                "determiner".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:present-conjugation"),
            label: "Present Tense Conjugation".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "verb conjugation".into(),
                "conjugating verbs".into(),
                "present tense".into(),
                "regular verbs".into(),
                "irregular verbs".into(),
                "conjugation".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:past-tense"),
            label: "Past Tense".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "past tense".into(),
                "preterite".into(),
                "imperfect".into(),
                "passé composé".into(),
                "imparfait".into(),
                "perfect tense".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:modal-verbs"),
            label: "Modal Verbs".into(),
            cefr_level: Some("A1".into()),
            phrases: vec!["modal verb".into(), "modal verbs".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:reflexive-verbs"),
            label: "Reflexive Verbs".into(),
            cefr_level: Some("A2".into()),
            phrases: vec!["reflexive verb".into(), "reflexive verbs".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:word-order"),
            label: "Word Order & Sentence Structure".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "word order".into(),
                "sentence structure".into(),
                "particles".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:questions"),
            label: "Question Words & Questions".into(),
            cefr_level: Some("A1".into()),
            phrases: vec!["question words".into(), "asking questions".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:negation"),
            label: "Negation".into(),
            cefr_level: Some("A1".into()),
            phrases: vec!["negation".into(), "negative sentences".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:prepositions"),
            label: "Prepositions".into(),
            cefr_level: Some("A2".into()),
            phrases: vec!["prepositions".into(), "preposition".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:adjective-endings"),
            label: "Adjectives & Agreement".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "adjective agreement".into(),
                "adjective endings".into(),
                "adjectives".into(),
                "adjektive".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:comparative-superlative"),
            label: "Comparative & Superlative".into(),
            cefr_level: Some("A2".into()),
            phrases: vec!["comparative".into(), "superlative".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:subordinate-clauses"),
            label: "Conjunctions & Clauses".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "subordinate clause".into(),
                "conjunctions".into(),
                "connecting sentences".into(),
            ],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:relative-clauses"),
            label: "Relative Clauses".into(),
            cefr_level: Some("B1".into()),
            phrases: vec!["relative clause".into(), "relative pronouns".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:passive-voice"),
            label: "Passive Voice".into(),
            cefr_level: Some("B1".into()),
            phrases: vec!["passive voice".into()],
        },
        ConceptPattern {
            id: format!("{iso}:grammar:subjunctive-konjunktiv"),
            label: "Subjunctive & Polite Requests".into(),
            cefr_level: Some("B1".into()),
            phrases: vec![
                "subjunctive".into(),
                "conditional".into(),
                "polite requests".into(),
            ],
        },
    ]
}

/// Compact built-in starter pack for German (`811.112.2`) and universal grammar/thematic starter
/// packs for all other mapped `811.*` language courses so deterministic concept tagging works out
/// of the box offline, and extends seamlessly when `<archive_root>/packs/lang-<iso>/pack.json` is
/// installed via P2P.
fn builtin_seed_pack(iso: &str) -> Option<LanguagePack> {
    if iso != "de" {
        let supported = matches!(
            iso,
            "en" | "es"
                | "fr"
                | "it"
                | "pt"
                | "nl"
                | "ru"
                | "uk"
                | "pl"
                | "sv"
                | "zh"
                | "ja"
                | "ko"
                | "ar"
        );
        if !supported {
            return None;
        }
        let udc_prefix = match iso {
            "en" => "811.111",
            "es" => "811.134.2",
            "fr" => "811.133.1",
            "it" => "811.131.1",
            "pt" => "811.134.3",
            "nl" => "811.112.5",
            "ru" => "811.161.1",
            "uk" => "811.161.2",
            "pl" => "811.162.1",
            "sv" => "811.113.6",
            "zh" => "811.581",
            "ja" => "811.521",
            "ko" => "811.531",
            "ar" => "811.411.21",
            _ => "811",
        };
        let mut concepts = universal_grammar_patterns(iso);
        concepts.extend(universal_thematic_patterns(iso));
        return Some(LanguagePack {
            schema_version: LANGUAGE_PACK_SCHEMA_VERSION,
            id: format!("org.anamnesis.lang.{iso}"),
            language: iso.to_string(),
            udc_prefix: udc_prefix.to_string(),
            license: "CC-BY-SA-4.0".into(),
            content_hash: None,
            resolution_ladder: default_resolution_ladder(),
            concepts,
            cefr_vocab: BTreeMap::new(),
        });
    }
    let mut concepts = vec![
        ConceptPattern {
            id: "de:grammar:alphabet-pronunciation".into(),
            label: "Alphabet & Pronunciation".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "german alphabet".into(),
                "pronunciation".into(),
                "aussprache".into(),
                "umlauts".into(),
                "umlaute".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:noun-gender".into(),
            label: "Noun Gender (Genus)".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "noun gender".into(),
                "noun genders".into(),
                "grammatical gender".into(),
                "gender hierarchy".into(),
                "gender rules".into(),
                "der die das".into(),
                "masculine feminine".into(),
                "maskulin feminin".into(),
                "feminine noun endings".into(),
                "masculine noun endings".into(),
                "neuter noun endings".into(),
                "combined endings".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:noun-plurals".into(),
            label: "Noun Plurals".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "noun plural".into(),
                "noun plurals".into(),
                "plural endings".into(),
                "plural forms".into(),
                "pluralbildung".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:personal-pronouns".into(),
            label: "Personal Pronouns".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "personal pronoun".into(),
                "personal pronouns".into(),
                "possessive pronouns".into(),
                "possessive pronoun".into(),
                "demonstrative pronouns".into(),
                "indefinite pronouns".into(),
                "possessivpronomen".into(),
                "personalpronomen".into(),
                "pronouns".into(),
                "pronoun".into(),
                "pronomen".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:declensions".into(),
            label: "Declension Patterns".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "declension patterns".into(),
                "declension pattern".into(),
                "declensions".into(),
                "declension".into(),
                "deklination".into(),
                "strong declension".into(),
                "weak declension".into(),
                "mixed declension".into(),
                "strong endings".into(),
                "weak endings".into(),
                "mixed endings".into(),
                "der words".into(),
                "ein words".into(),
                "determiners".into(),
                "determiner".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:present-conjugation".into(),
            label: "Present Tense Verb Conjugation".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "verb conjugation".into(),
                "conjugating verbs".into(),
                "present tense".into(),
                "regular verbs".into(),
                "irregular verbs".into(),
                "stem changing verbs".into(),
                "konjugation".into(),
                "präsens".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:cases-overview".into(),
            label: "Case Structure & Four Cases".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "german cases".into(),
                "four cases".into(),
                "4 cases".into(),
                "case system".into(),
                "case structure".into(),
                "understanding cases".into(),
                "the cases".into(),
                "cases".into(),
                "kasus".into(),
                "vier fälle".into(),
                "4 fälle".into(),
                "fällen".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:nominative".into(),
            label: "Nominative Case".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "nominative case".into(),
                "nominative".into(),
                "nominativ".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:accusative".into(),
            label: "Accusative Case".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "accusative case".into(),
                "accusative".into(),
                "akkusativ".into(),
                "direct object".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:dative".into(),
            label: "Dative Case".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "dative case".into(),
                "dative".into(),
                "dativ".into(),
                "indirect object".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:genitive".into(),
            label: "Genitive Case".into(),
            cefr_level: Some("B1".into()),
            phrases: vec![
                "genitive case".into(),
                "genitive".into(),
                "genitiv".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:word-order".into(),
            label: "Word Order & Sentence Structure".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "word order".into(),
                "sentence structure".into(),
                "verb position".into(),
                "satzbau".into(),
                "wortstellung".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:negation".into(),
            label: "Negation (nicht & kein)".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "negation".into(),
                "negations".into(),
                "nicht kein".into(),
                "verneinung".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:questions".into(),
            label: "Question Words & Yes/No Questions".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "question words".into(),
                "asking questions".into(),
                "w fragen".into(),
                "fragewörter".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:modal-verbs".into(),
            label: "Modal Verbs".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "modal verb".into(),
                "modal verbs".into(),
                "modalverben".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:separable-verbs".into(),
            label: "Separable & Inseparable Verbs".into(),
            cefr_level: Some("A1".into()),
            phrases: vec![
                "separable verb".into(),
                "separable verbs".into(),
                "inseparable verbs".into(),
                "trennbare verben".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:prepositions".into(),
            label: "Prepositions & Two-Way Prepositions".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "two way prepositions".into(),
                "wechselpräpositionen".into(),
                "accusative prepositions".into(),
                "dative prepositions".into(),
                "prepositions".into(),
                "preposition".into(),
                "präpositionen".into(),
                "präposition".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:past-tense".into(),
            label: "Past Tense (Perfekt & Präteritum)".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "past tense".into(),
                "present perfect".into(),
                "simple past".into(),
                "perfekt".into(),
                "präteritum".into(),
                "partizip".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:reflexive-verbs".into(),
            label: "Reflexive Verbs".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "reflexive verb".into(),
                "reflexive verbs".into(),
                "reflexive pronouns".into(),
                "reflexive verben".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:adjective-endings".into(),
            label: "Adjective Declension & Endings".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "adjective endings".into(),
                "adjective declension".into(),
                "adjektivdeklination".into(),
                "adjectives".into(),
                "adjektive".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:comparative-superlative".into(),
            label: "Comparative & Superlative".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "comparative".into(),
                "superlative".into(),
                "komparativ".into(),
                "superlativ".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:subordinate-clauses".into(),
            label: "Conjunctions & Subordinate Clauses".into(),
            cefr_level: Some("A2".into()),
            phrases: vec![
                "subordinate clause".into(),
                "subordinate clauses".into(),
                "subordinating conjunctions".into(),
                "nebensatz".into(),
                "nebensätze".into(),
                "konjunktionen".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:relative-clauses".into(),
            label: "Relative Clauses".into(),
            cefr_level: Some("B1".into()),
            phrases: vec![
                "relative clause".into(),
                "relative clauses".into(),
                "relative pronouns".into(),
                "relativsatz".into(),
                "relativsätze".into(),
            ],
        },
        ConceptPattern {
            id: "de:grammar:passive-voice".into(),
            label: "Passive Voice".into(),
            cefr_level: Some("B1".into()),
            phrases: vec!["passive voice".into(), "passiv".into()],
        },
        ConceptPattern {
            id: "de:grammar:subjunctive-konjunktiv".into(),
            label: "Subjunctive (Konjunktiv II)".into(),
            cefr_level: Some("B1".into()),
            phrases: vec![
                "subjunctive".into(),
                "konjunktiv".into(),
                "polite requests".into(),
            ],
        },
    ];
    concepts.extend(universal_thematic_patterns("de"));

    // Compact CC0 / public-domain core German CEFR indicator words (seeded from standard basic
    // everyday domains; automatically expanded when `packs/lang-de/pack.json` or shelved vocab
    // lists are present).
    let mut cefr_vocab: BTreeMap<String, Vec<String>> = BTreeMap::new();
    cefr_vocab.insert(
        "A1".into(),
        [
            "hallo", "guten", "morgen", "abend", "danke", "bitte", "heiße", "name", "wohne",
            "komme", "haus", "wohnung", "zimmer", "küche", "bett", "tisch", "stuhl", "wasser",
            "brot", "kaffee", "apfel", "essen", "trinken", "schlafen", "gehen", "kommen", "machen",
            "spielen", "lernen", "sprechen", "kaufen", "mutter", "vater", "kind", "kinder",
            "bruder", "schwester", "freund", "schule", "stadt", "straße", "bahnhof", "heute",
            "morgen", "gestern", "uhr", "jahr", "tag", "woche", "groß", "klein", "gut", "schön",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
    );
    cefr_vocab.insert(
        "A2".into(),
        [
            "urlaub", "reise", "gepäck", "flugzeug", "hotel", "termin", "arzt", "gesundheit",
            "krankenhaus", "medikament", "wetter", "regen", "schnee", "erfahrung", "beruf",
            "kollege", "bewerbung", "nachricht", "einladung", "geschenk", "hochzeit", "feiern",
            "erinnern", "vergessen", "entscheiden", "versuchen", "erklären", "bedeuten", "obwohl",
            "trotzdem", "deshalb", "während", "bevor", "nachdem", "vergangenheit", "zukunft",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
    );
    cefr_vocab.insert(
        "B1".into(),
        [
            "umwelt", "klimawandel", "gesellschaft", "regierung", "wirtschaft", "verantwortung",
            "gerechtigkeit", "wissenschaft", "forschung", "entwicklung", "technologie",
            "beschwerde", "voraussetzung", "entscheidung", "zusammenhang", "überzeugen",
            "begründen", "vermeiden", "verursachen", "beeinflussen", "stattdessen", "einerseits",
            "andererseits", "infolgedessen", "vorausgesetzt", "konjunktiv", "relativsatz",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
    );

    Some(LanguagePack {
        schema_version: LANGUAGE_PACK_SCHEMA_VERSION,
        id: "org.anamnesis.lang.de".into(),
        language: "de".into(),
        udc_prefix: "811.112.2".into(),
        license: "CC-BY-SA-4.0".into(),
        content_hash: None,
        resolution_ladder: default_resolution_ladder(),
        concepts,
        cefr_vocab,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_all_supported_language_udc_prefixes_to_iso_codes() {
        let cases = [
            ("811.112.2", Some("de")),
            ("811.111", Some("en")),
            ("811.134.2", Some("es")),
            ("811.133.1", Some("fr")),
            ("811.131.1", Some("it")),
            ("811.134.3", Some("pt")),
            ("811.112.5", Some("nl")),
            ("811.161.1", Some("ru")),
            ("811.161.2", Some("uk")),
            ("811.162.1", Some("pl")),
            ("811.113.6", Some("sv")),
            ("811.581", Some("zh")),
            ("811.521", Some("ja")),
            ("811.531", Some("ko")),
            ("811.411.21", Some("ar")),
            ("004.9", None),
            ("674", None),
        ];
        for (code, expected) in cases {
            assert_eq!(language_iso_for_udc(code), expected, "code={code}");
        }
    }

    #[test]
    fn non_language_udc_never_loads_a_language_pack() {
        let tmp = std::env::temp_dir();
        assert!(load_language_pack_for_udc(&tmp, "674").is_none());
        assert!(load_language_pack_for_udc(&tmp, "004.9").is_none());
        assert!(load_language_pack_for_udc(&tmp, "811.112.2").is_some());
    }

    #[test]
    fn cross_lingual_german_concept_matching_tags_both_english_and_german_lessons() {
        let pack = builtin_seed_pack("de").unwrap();
        let en = pack.match_concepts("M1, L1: What is noun gender?", "");
        let de = pack.match_concepts("Noun Genders and Articles", "");
        assert!(en.contains(&"de:grammar:noun-gender".to_string()));
        assert!(de.contains(&"de:grammar:noun-gender".to_string()));

        // A single passing mention in body text does NOT false-tag the lesson.
        let passing = pack.match_concepts("Travel Vocabulary", "Once we saw accusative.");
        assert!(!passing.contains(&"de:grammar:accusative".to_string()));
    }

    #[test]
    fn vocab_level_estimator_distinguishes_a1_from_b1_text() {
        let pack = builtin_seed_pack("de").unwrap();
        let a1_text = "Hallo! Ich heiße Anna. Ich wohne in Berlin. Mein Haus ist klein. Ich trinke Wasser und Kaffee. Meine Mutter und mein Vater kommen heute.";
        let b1_text = "Die Verantwortung der Gesellschaft für Umwelt und Klimawandel beeinflusst die Wirtschaft. Einerseits erfordert Forschung neue Technologie, andererseits müssen wir Ursachen vermeiden und Entscheidungen begründen.";
        let est_a1 = pack.estimate_vocab_level(a1_text).unwrap();
        let est_b1 = pack.estimate_vocab_level(b1_text).unwrap();
        assert_eq!(est_a1.level, "A1");
        assert!(matches!(est_b1.level.as_str(), "B1" | "B2"));
    }
}
