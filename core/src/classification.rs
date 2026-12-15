//! `classification.rs` — Open Universal Decimal Classification (UDC) taxonomy engine.
//!
//! Why UDC (and explicitly NOT proprietary DDC):
//!   Anamnesis standardizes on the open Universal Decimal Classification (CC BY-SA
//!   UDC Summary) rather than the trademarked/copyrighted Dewey Decimal Classification
//!   controlled by OCLC. Humanity's map of knowledge belongs in the open commons.
//!
//! Capabilities:
//!   1. `UdcClassification` struct stored optionally in `course.json` (SPEC v1.1 §6).
//!   2. Built-in searchable UDC Summary catalog covering main classes `0`–`9` (note:
//!      class `4` is officially vacant in UDC; Languages live under `8` / `81` / `811`)
//!      plus rich divisions so learners never need to memorize numbers.
//!   3. Hierarchical prefix matching (`matches_udc_branch`) so any custom decimal
//!      subdivision (e.g. `811.112.2'36` German Grammar) automatically rolls up into
//!      its parent wings (`811` → `81` → `8`).
//!   4. Deterministic *Loci* compass heading (`udc_branch_heading_deg`) so courses,
//!      decks, and community environments map to infinite radial pathways expanding
//!      outward from the central Library of *Loci*.

use serde::{Deserialize, Serialize};

/// Open UDC classification attached to a course, deck, quiz, or *Loci* environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UdcClassification {
    #[serde(default = "default_system")]
    pub system: String,
    /// Decimal call number, e.g. `"811.112.2"` (German), `"004.4"` (Programming), `"78"` (Music).
    pub code: String,
    /// Human-friendly subject label shown in the Library shelf UI.
    #[serde(default)]
    pub label: String,
    /// Optional compound UDC relations (`:` cross-links, e.g. `["78"]` for German via Music).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relations: Vec<String>,
}

fn default_system() -> String {
    "udc".to_string()
}

/// Static catalog entry from the open CC BY-SA UDC Summary.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UdcEntry {
    pub code: String,
    pub label: String,
    pub wing_code: String,
    pub wing_label: String,
    pub heading_deg: f64,
}

struct StaticUdcRow {
    code: &'static str,
    label: &'static str,
    keywords: &'static str,
}

/// Main UDC wings (`0`–`9`, with `4` officially vacant in UDC).
const UDC_WINGS: &[(&str, &str)] = &[
    ("0", "Knowledge, Computing & General"),
    ("1", "Philosophy & Psychology"),
    ("2", "Religion & Theology"),
    ("3", "Social Sciences, Law & Education"),
    ("5", "Mathematics & Natural Sciences"),
    ("6", "Applied Sciences, Tech & Crafts"),
    ("7", "Arts, Music, Design & Recreation"),
    ("8", "Languages, Linguistics & Literature"),
    ("9", "Geography, Biography & History"),
];

/// Curated open UDC Summary catalog for instant search, shelf browsing & auto-suggestions.
const UDC_CATALOG: &[StaticUdcRow] = &[
    // 0 — Knowledge, Computer Science, Information
    StaticUdcRow { code: "0", label: "Science, Knowledge & Computing", keywords: "general knowledge information library research" },
    StaticUdcRow { code: "004", label: "Computer Science & Technology", keywords: "computer science cs computing tech it systems" },
    StaticUdcRow { code: "004.4", label: "Software & Programming", keywords: "programming coding software rust python javascript svelte web dev" },
    StaticUdcRow { code: "004.7", label: "Computer Networks & Decentralized Systems", keywords: "networking p2p freenet internet protocols webrtc mesh" },
    StaticUdcRow { code: "004.8", label: "Artificial Intelligence & Machine Learning", keywords: "ai ml machine learning embeddings neural" },
    StaticUdcRow { code: "004.9", label: "Computer Graphics, 3D & Game Engines", keywords: "godot blender 3d graphics game dev vr ar xr shaders" },
    // 1 — Philosophy & Psychology
    StaticUdcRow { code: "1", label: "Philosophy & Psychology", keywords: "philosophy thinking ethics logic mind" },
    StaticUdcRow { code: "159.9", label: "Psychology & Cognitive Science", keywords: "psychology memory cognition learning habits mind" },
    StaticUdcRow { code: "16", label: "Logic & Critical Thinking", keywords: "logic reasoning critical thinking argument" },
    StaticUdcRow { code: "17", label: "Ethics & Moral Philosophy", keywords: "ethics morality values philosophy" },
    // 2 — Religion & Mythology
    StaticUdcRow { code: "2", label: "Religion, Theology & World Traditions", keywords: "religion theology mythology spirituality" },
    // 3 — Social Sciences
    StaticUdcRow { code: "3", label: "Social Sciences", keywords: "society culture politics sociology" },
    StaticUdcRow { code: "33", label: "Economics & Personal Finance", keywords: "economics finance money accounting investing" },
    StaticUdcRow { code: "34", label: "Law & Civics", keywords: "law legal rights civics" },
    StaticUdcRow { code: "37", label: "Education & Pedagogy", keywords: "education teaching study skills pedagogy" },
    // 5 — Mathematics & Natural Sciences
    StaticUdcRow { code: "5", label: "Mathematics & Natural Sciences", keywords: "science stem nature" },
    StaticUdcRow { code: "51", label: "Mathematics", keywords: "math mathematics algebra calculus geometry statistics" },
    StaticUdcRow { code: "52", label: "Astronomy & Astrophysics", keywords: "astronomy space planets cosmos stars" },
    StaticUdcRow { code: "53", label: "Physics", keywords: "physics mechanics optics quantum electronics" },
    StaticUdcRow { code: "54", label: "Chemistry", keywords: "chemistry organic molecules elements lab" },
    StaticUdcRow { code: "55", label: "Earth Sciences & Geology", keywords: "geology weather climate earth" },
    StaticUdcRow { code: "57", label: "Biology & Ecology", keywords: "biology ecology genetics evolution botany" },
    // 6 — Applied Sciences, Medicine, Engineering & Practical Crafts
    StaticUdcRow { code: "6", label: "Applied Sciences, Medicine & Technology", keywords: "technology engineering craft maker practical" },
    StaticUdcRow { code: "61", label: "Medicine, Anatomy & Health", keywords: "medicine anatomy health fitness nutrition first aid" },
    StaticUdcRow { code: "611", label: "Human Anatomy & Physiology", keywords: "anatomy bones muscles skeleton medical z-anatomy figure" },
    StaticUdcRow { code: "62", label: "Engineering & Hardware", keywords: "engineering mechanical cad freecad robotics" },
    StaticUdcRow { code: "621.3", label: "Electrical Engineering & Electronics", keywords: "electronics circuits arduino soldering electrical kicad simulide pcb" },
    StaticUdcRow { code: "621.7", label: "3D Printing, Fabrication & Manufacturing", keywords: "3d printing slicer orcaslicer prusaslicer cnc laser fabrication" },
    StaticUdcRow { code: "63", label: "Agriculture, Gardening & Permaculture", keywords: "gardening plants farming permaculture solarpunk" },
    StaticUdcRow { code: "641", label: "Cooking & Culinary Arts", keywords: "cooking baking culinary food recipes kitchen" },
    StaticUdcRow { code: "674", label: "Woodworking & Carpentry", keywords: "woodworking carpentry furniture timber joinery" },
    StaticUdcRow { code: "68", label: "Crafts, Sewing & Making", keywords: "sewing knitting leathercraft bookbinding making" },
    StaticUdcRow { code: "687.016", label: "Pattern Making, Sewing & Garment Design", keywords: "sewing pattern drafting garment cloth fashion tailoring marvelous ac9 seamly2d draping" },
    // 7 — Arts, Architecture, Music & Recreation
    StaticUdcRow { code: "7", label: "The Arts, Recreation & Sports", keywords: "art creative design craft" },
    StaticUdcRow { code: "72", label: "Architecture & Spatial Design", keywords: "architecture buildings urbanism interior" },
    StaticUdcRow { code: "74", label: "Drawing, Illustration & Design", keywords: "drawing sketching illustration graphic design ui ux" },
    StaticUdcRow { code: "75", label: "Painting & Color", keywords: "painting watercolor oil acrylic color" },
    StaticUdcRow { code: "77", label: "Photography & Cinematography", keywords: "photography camera photo video film" },
    StaticUdcRow { code: "78", label: "Music & Music Theory", keywords: "music theory ear training piano guitar violin composition" },
    StaticUdcRow { code: "79", label: "Games, Film, Theater & Sports", keywords: "games chess boardgames theater sports martial arts" },
    // 8 — Language, Linguistics & Literature (UDC moved languages from 4 -> 81!)
    StaticUdcRow { code: "8", label: "Languages, Linguistics & Literature", keywords: "language linguistics literature writing" },
    StaticUdcRow { code: "81", label: "Linguistics & World Languages", keywords: "linguistics grammar vocabulary phonetics language learning" },
    StaticUdcRow { code: "811.111", label: "English Language", keywords: "english grammar esl writing" },
    StaticUdcRow { code: "811.112.2", label: "German Language", keywords: "german deutsch a1 a2 b1 b2 grammar noun gender laura fastlane" },
    StaticUdcRow { code: "811.112.5", label: "Dutch Language", keywords: "dutch nederlands" },
    StaticUdcRow { code: "811.131.1", label: "Italian Language", keywords: "italian italiano" },
    StaticUdcRow { code: "811.133.1", label: "French Language", keywords: "french francais" },
    StaticUdcRow { code: "811.134.2", label: "Spanish Language", keywords: "spanish espanol" },
    StaticUdcRow { code: "811.134.3", label: "Portuguese Language", keywords: "portuguese portugues" },
    StaticUdcRow { code: "811.161.1", label: "Russian Language", keywords: "russian cyrillic" },
    StaticUdcRow { code: "811.411.21", label: "Arabic Language", keywords: "arabic" },
    StaticUdcRow { code: "811.521", label: "Japanese Language", keywords: "japanese nihongo kanji hiragana katakana jlpt" },
    StaticUdcRow { code: "811.531", label: "Korean Language", keywords: "korean hangul topik" },
    StaticUdcRow { code: "811.581", label: "Chinese Language", keywords: "chinese mandarin hsk hanzi" },
    StaticUdcRow { code: "82", label: "Literature & Creative Writing", keywords: "literature novels poetry creative writing storytelling worldbuilding" },
    // 9 — Geography, Biography & History
    StaticUdcRow { code: "9", label: "Geography, Biography & History", keywords: "history geography cartography maps" },
    StaticUdcRow { code: "91", label: "Geography, Cartography & OpenStreetMap", keywords: "geography maps cartography osm openstreetmap gis qgis surveying travel" },
    StaticUdcRow { code: "93", label: "History & World Civilizations", keywords: "history ancient medieval modern world history" },
];

/// Return the top-level UDC wing (`0`..`9`, skipping vacant `4`) for any UDC code.
pub fn udc_wing_for_code(code: &str) -> (&'static str, &'static str) {
    let first = code.trim().chars().next().unwrap_or('0');
    for (wing_code, wing_label) in UDC_WINGS {
        if wing_code.starts_with(first) {
            return (wing_code, wing_label);
        }
    }
    ("0", "Knowledge, Computing & General")
}

/// Deterministic radial compass angle (0°–360°) for a UDC code radiating outward from
/// the central **Library of Loci**. The 9 active UDC wings occupy equal 40° sectors,
/// and deeper decimal digits smoothly fan paths inside each sector so the map scales
/// to arbitrary precision without collisions!
pub fn udc_branch_heading_deg(code: &str) -> f64 {
    let clean = code.trim();
    let wing_idx = UDC_WINGS
        .iter()
        .position(|(w, _)| clean.starts_with(*w))
        .unwrap_or(0) as f64;
    let sector_start = wing_idx * 40.0;

    // Fan subsequent digits smoothly inside [sector_start + 4°, sector_start + 36°]
    let mut sub_fraction = 0.5_f64;
    let extra_digits: Vec<u32> = clean
        .chars()
        .skip(1)
        .filter_map(|c| c.to_digit(10))
        .take(6)
        .collect();
    if !extra_digits.is_empty() {
        let mut acc = 0.0_f64;
        let mut weight = 0.1_f64;
        for d in extra_digits {
            acc += (d as f64) * weight;
            weight *= 0.1;
        }
        sub_fraction = acc.clamp(0.0, 0.999999);
    }
    sector_start + 4.0 + sub_fraction * 32.0
}

fn to_udc_entry(row: &StaticUdcRow) -> UdcEntry {
    let (wing_code, wing_label) = udc_wing_for_code(row.code);
    UdcEntry {
        code: row.code.to_string(),
        label: row.label.to_string(),
        wing_code: wing_code.to_string(),
        wing_label: wing_label.to_string(),
        heading_deg: udc_branch_heading_deg(row.code),
    }
}

/// Return all 9 top-level UDC Library Wings for the visual shelf / cartography browser.
pub fn list_udc_wings() -> Vec<UdcEntry> {
    UDC_WINGS
        .iter()
        .map(|(code, label)| UdcEntry {
            code: (*code).to_string(),
            label: (*label).to_string(),
            wing_code: (*code).to_string(),
            wing_label: (*label).to_string(),
            heading_deg: udc_branch_heading_deg(code),
        })
        .collect()
}

/// Search the open UDC Summary catalog by keyword OR decimal prefix (e.g. `"german"`, `"811"`, `"music"`).
pub fn search_udc_catalog(query: &str) -> Vec<UdcEntry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return UDC_CATALOG.iter().map(to_udc_entry).collect();
    }

    let tokens: Vec<&str> = q.split_whitespace().collect();
    let mut scored: Vec<(i32, &StaticUdcRow)> = Vec::new();
    for row in UDC_CATALOG {
        let code_l = row.code.to_lowercase();
        let label_l = row.label.to_lowercase();
        let kw_l = row.keywords.to_lowercase();

        let mut score = 0;
        if code_l == q {
            score += 120;
        } else if code_l.starts_with(&q) {
            score += 80;
        }
        if label_l.contains(&q) {
            score += 60;
        }
        for tok in &tokens {
            if tok.len() < 2 && !tok.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if code_l.starts_with(tok) {
                score += 30;
            }
            if label_l.contains(tok) {
                score += 25;
            }
            if kw_l.split_whitespace().any(|k| k == *tok) {
                score += 35;
            } else if kw_l.contains(tok) {
                score += 15;
            }
        }
        if score > 0 {
            scored.push((score, row));
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.code.cmp(b.1.code)));
    scored.into_iter().take(15).map(|(_, r)| to_udc_entry(r)).collect()
}

/// Auto-suggest the best UDC classification for a course title/subject when none is assigned yet.
pub fn suggest_udc_for_course(title: &str, subject: &str) -> Option<UdcClassification> {
    let combined = format!("{} {}", title, subject);
    let matches = search_udc_catalog(&combined);
    let best = matches.into_iter().next()?;
    Some(UdcClassification {
        system: "udc".to_string(),
        code: best.code,
        label: best.label,
        relations: Vec::new(),
    })
}

/// Hierarchical UDC prefix match: `8` matches `811.112.2`, `81` matches `811.112.2` (not `82`),
/// and `811.112.2` matches `811.112.2'36`.
pub fn matches_udc_branch(course_code: &str, branch_prefix: &str) -> bool {
    let c = course_code.trim();
    let p = branch_prefix.trim();
    if p.is_empty() {
        return true;
    }
    if c.is_empty() {
        return false;
    }
    c.starts_with(p)
}

/// Validate and normalize a user-entered UDC code (allows digits, `.`, `'`, `:`, `-`, `/`, `()`).
pub fn normalize_udc_code(raw: &str) -> Result<String, String> {
    let cleaned = raw.trim();
    if cleaned.is_empty() {
        return Err("UDC code cannot be empty".to_string());
    }
    let first = cleaned.chars().next().unwrap_or(' ');
    if !first.is_ascii_digit() || first == '4' {
        return Err("UDC codes start with 0, 1, 2, 3, 5, 6, 7, 8, or 9 (class 4 is vacant in UDC; languages live under 81 / 811)".to_string());
    }
    if !cleaned
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | ':' | '\'' | '-' | '/' | '(' | ')' | '=' | '+'))
    {
        return Err("UDC code contains unsupported characters".to_string());
    }
    Ok(cleaned.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_german_udc_811_112_2_for_german_courses() {
        let suggested = suggest_udc_for_course("German Foundations®", "").expect("should suggest");
        assert_eq!(suggested.code, "811.112.2");
        assert_eq!(suggested.system, "udc");
        assert!(matches_udc_branch(&suggested.code, "8"));
        assert!(matches_udc_branch(&suggested.code, "81"));
        assert!(!matches_udc_branch(&suggested.code, "82"));
    }

    #[test]
    fn validates_udc_codes_and_computes_distinct_loci_headings() {
        assert!(normalize_udc_code("811.112.2'36").is_ok());
        assert!(normalize_udc_code("811.112.2:78").is_ok());
        assert!(normalize_udc_code("430").is_err()); // Class 4 is vacant in UDC!

        let h_cs = udc_branch_heading_deg("004.4");
        let h_de = udc_branch_heading_deg("811.112.2");
        let h_jp = udc_branch_heading_deg("811.521");
        assert!(h_cs < 40.0);
        assert!(h_de > 280.0 && h_de < 320.0);
        assert!(h_jp > h_de); // Sub-branches fan cleanly inside Wing 8!
    }
}
