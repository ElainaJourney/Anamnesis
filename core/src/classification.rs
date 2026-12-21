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
    StaticUdcRow { code: "001", label: "Research, Study Skills & General Knowledge", keywords: "research study skills logic general trivia methodology" },
    StaticUdcRow { code: "004", label: "Computer Science & Digital Creation", keywords: "computer science cs computing tech it systems" },
    StaticUdcRow { code: "004.056", label: "Computer Security & Cryptography", keywords: "security cryptography encryption privacy infosec cybersecurity" },
    StaticUdcRow { code: "004.4", label: "Software & Programming", keywords: "programming coding software git version control dev" },
    StaticUdcRow { code: "004.42", label: "Algorithms & Data Structures", keywords: "algorithms data structures complexity sorting graphs trees" },
    StaticUdcRow { code: "004.43", label: "Programming Languages & Systems", keywords: "rust python javascript typescript c cpp go compilers" },
    StaticUdcRow { code: "004.45", label: "Linux & Operating Systems", keywords: "linux unix operating systems kernel bash shell sysadmin" },
    StaticUdcRow { code: "004.65", label: "Databases & Data Engineering", keywords: "databases sql sqlite postgres data modeling nosql" },
    StaticUdcRow { code: "004.7", label: "Computer Networks & Decentralized Systems", keywords: "networking p2p freenet internet protocols webrtc mesh quic" },
    StaticUdcRow { code: "004.738.5", label: "Web Development & Open Standards", keywords: "web html css svelte react frontend backend http api" },
    StaticUdcRow { code: "004.8", label: "Machine Learning & Data Science", keywords: "ml machine learning embeddings neural statistics data science" },
    StaticUdcRow { code: "004.9", label: "3D Graphics, Design & Game Engines", keywords: "3d graphics design game dev vr ar xr shaders" },
    StaticUdcRow { code: "004.92", label: "3D Design & Modeling (Blender & CAD)", keywords: "blender 3d modeling sculpting mesh cad rigging animation" },
    StaticUdcRow { code: "004.94", label: "Game Engines & XR Worlds (Godot)", keywords: "godot gdscript game engine xr vr openxr unity unreal" },
    StaticUdcRow { code: "02", label: "Library & Archival Science", keywords: "library archive cataloging metadata classification udc curation" },
    StaticUdcRow { code: "070", label: "Media Literacy & Open Journalism", keywords: "journalism media literacy open publishing news reporting" },
    // 1 — Philosophy, Logic & Psychology
    StaticUdcRow { code: "1", label: "Philosophy & Psychology", keywords: "philosophy thinking ethics logic mind" },
    StaticUdcRow { code: "11", label: "Epistemology & Philosophy of Science", keywords: "epistemology metaphysics ontology scientific method knowledge" },
    StaticUdcRow { code: "141", label: "Dialectics & Systems Philosophy", keywords: "dialectics materialism systems theory phenomenology existentialism" },
    StaticUdcRow { code: "159.9", label: "Psychology & Cognitive Science", keywords: "psychology cognition learning habits perception mind" },
    StaticUdcRow { code: "159.922", label: "Developmental & Social Psychology", keywords: "developmental social psychology empathy group dynamics behavior" },
    StaticUdcRow { code: "159.95", label: "Memory, Attention & Mnemonics", keywords: "memory mnemonics loci recall spaced repetition fsrs attention" },
    StaticUdcRow { code: "16", label: "Logic & Critical Thinking", keywords: "logic reasoning critical thinking argument fallacies" },
    StaticUdcRow { code: "164", label: "Formal & Symbolic Logic", keywords: "symbolic logic propositional predicate proof truth tables" },
    StaticUdcRow { code: "17", label: "Ethics & Moral Philosophy", keywords: "ethics morality values virtue consequentialism deontology" },
    StaticUdcRow { code: "172", label: "Social Ethics & Mutual Aid", keywords: "social ethics mutual aid solidarity justice community" },
    // 2 — Religion & World Traditions (equal-footing; never auto-suggested outside Wing 2)
    StaticUdcRow { code: "2", label: "Religion, Theology & World Traditions", keywords: "religion theology mythology spirituality" },
    StaticUdcRow { code: "21", label: "Comparative Religion & Mythology", keywords: "comparative religion mythology folklore world traditions" },
    StaticUdcRow { code: "22", label: "Daoism & East Asian Traditions", keywords: "daoism taoism confucianism shinto east asian traditions" },
    StaticUdcRow { code: "233", label: "Dharmic Traditions (Hinduism, Jainism & Sikhism)", keywords: "hinduism jainism sikhism dharmic vedas gita" },
    StaticUdcRow { code: "24", label: "Buddhism & Contemplative Traditions", keywords: "buddhism zen theravada mahayana contemplative meditation" },
    StaticUdcRow { code: "25", label: "Indigenous & Earth Traditions", keywords: "indigenous animism earth traditions oral mythology" },
    StaticUdcRow { code: "26", label: "Judaism", keywords: "judaism torah talmud hebrew jewish tradition" },
    StaticUdcRow { code: "27", label: "Christianity", keywords: "christianity bible gospel church history tradition" },
    StaticUdcRow { code: "28", label: "Islam", keywords: "islam quran hadith islamic history tradition" },
    StaticUdcRow { code: "299", label: "Secular Humanism & Freethought", keywords: "secular humanism agnosticism atheism freethought" },
    // 3 — Social Sciences, Commons, Law & Education
    StaticUdcRow { code: "3", label: "Social Sciences", keywords: "society culture civic sociology" },
    StaticUdcRow { code: "304", label: "Social Ecology & Community Life", keywords: "social ecology community resilience municipalism civic life" },
    StaticUdcRow { code: "314", label: "Demography & Population Studies", keywords: "demography population migration census urbanization" },
    StaticUdcRow { code: "316", label: "Sociology, Social Movements & Civic Systems", keywords: "sociology culture social movements institutions inequality" },
    StaticUdcRow { code: "32", label: "Political Science & Public Governance", keywords: "politics governance democracy policy federalism civics" },
    StaticUdcRow { code: "33", label: "Political Economy & Resource Systems", keywords: "political economy economics systems distribution planning" },
    StaticUdcRow { code: "330.1", label: "Ecological & Resource-Based Economics", keywords: "ecological economics resource based economy rbe sustainability degrowth steady state" },
    StaticUdcRow { code: "331", label: "Labor Studies, Unions & Workplace Democracy", keywords: "labor unions worker cooperatives organizing wages workplace" },
    StaticUdcRow { code: "334", label: "Cooperatives, Commons Governance & Mutual Aid", keywords: "cooperatives commons ostrom solidarity economy mutual aid" },
    StaticUdcRow { code: "336", label: "Public Finance, Accounting & Bookkeeping", keywords: "public finance taxation budgeting accounting bookkeeping ledger" },
    StaticUdcRow { code: "338", label: "Production, Infrastructure & Supply Systems", keywords: "production logistics infrastructure public goods supply chains" },
    StaticUdcRow { code: "34", label: "Law & Legal Systems", keywords: "law legal jurisprudence courts contracts" },
    StaticUdcRow { code: "342", label: "Constitutional Law & Human Rights", keywords: "human rights civil liberties constitutional law treaties" },
    StaticUdcRow { code: "364", label: "Public Welfare & Community Care", keywords: "social work public welfare housing community care" },
    StaticUdcRow { code: "37", label: "Open Pedagogy & Education", keywords: "education teaching pedagogy curriculum literacy learning theory" },
    StaticUdcRow { code: "39", label: "Cultural Anthropology & Ethnography", keywords: "anthropology ethnography kinship folklore cultural studies" },
    // 5 — Mathematics & Natural Sciences
    StaticUdcRow { code: "5", label: "Mathematics & Natural Sciences", keywords: "science stem nature" },
    StaticUdcRow { code: "51", label: "Mathematics", keywords: "math mathematics discrete proofs" },
    StaticUdcRow { code: "511", label: "Arithmetic & Number Theory", keywords: "arithmetic number theory primes divisibility modular" },
    StaticUdcRow { code: "512", label: "Algebra & Linear Algebra", keywords: "algebra linear equations matrices vectors eigenvalues" },
    StaticUdcRow { code: "514", label: "Geometry, Trigonometry & Topology", keywords: "geometry trigonometry euclidean topology manifolds" },
    StaticUdcRow { code: "517", label: "Calculus & Differential Equations", keywords: "calculus derivatives integrals differential equations analysis" },
    StaticUdcRow { code: "519.2", label: "Probability & Statistics", keywords: "probability statistics inference bayesian regression distributions" },
    StaticUdcRow { code: "52", label: "Astronomy & Astrophysics", keywords: "astronomy space planets cosmos stars orbital astrophysics" },
    StaticUdcRow { code: "53", label: "Physics", keywords: "physics mechanics waves energy lab" },
    StaticUdcRow { code: "531", label: "Classical Mechanics & Thermodynamics", keywords: "mechanics kinematics newton thermodynamics entropy heat" },
    StaticUdcRow { code: "537", label: "Electromagnetism & Optics", keywords: "electromagnetism maxwell magnetism light optics lenses" },
    StaticUdcRow { code: "539", label: "Quantum & Modern Physics", keywords: "quantum relativity atomic nuclear particle physics" },
    StaticUdcRow { code: "54", label: "Chemistry", keywords: "chemistry periodic table molecules elements stoichiometry" },
    StaticUdcRow { code: "546", label: "Inorganic & Physical Chemistry", keywords: "inorganic physical chemistry acids bases reactions" },
    StaticUdcRow { code: "547", label: "Organic Chemistry & Biochemistry", keywords: "organic chemistry biochemistry functional groups proteins dna" },
    StaticUdcRow { code: "55", label: "Earth Sciences & Geology", keywords: "geology rocks minerals tectonics earth" },
    StaticUdcRow { code: "551", label: "Meteorology, Oceanography & Climate Science", keywords: "meteorology weather oceanography climate atmosphere hydrology" },
    StaticUdcRow { code: "56", label: "Paleontology", keywords: "paleontology fossils dinosaurs geological eras" },
    StaticUdcRow { code: "57", label: "Biology & Life Sciences", keywords: "biology cell organism life science" },
    StaticUdcRow { code: "574", label: "Ecology, Ecosystems & Biosphere", keywords: "ecology ecosystems biodiversity conservation biosphere food web" },
    StaticUdcRow { code: "575", label: "Genetics & Evolution", keywords: "genetics evolution dna inheritance natural selection" },
    StaticUdcRow { code: "58", label: "Botany & Plant Science", keywords: "botany plants taxonomy flora fungi physiology" },
    StaticUdcRow { code: "59", label: "Zoology & Animal Science", keywords: "zoology animals wildlife marine biology ethology" },
    // 6 — Applied Sciences, Medicine, Engineering & Practical Crafts
    StaticUdcRow { code: "6", label: "Applied Sciences, Medicine & Technology", keywords: "technology engineering craft maker practical" },
    StaticUdcRow { code: "61", label: "Medicine & Clinical Health", keywords: "medicine health clinical diagnosis fitness" },
    StaticUdcRow { code: "611", label: "Human Anatomy", keywords: "anatomy bones muscles skeleton organs z-anatomy" },
    StaticUdcRow { code: "612", label: "Human Physiology", keywords: "physiology metabolism nervous cardiovascular respiratory" },
    StaticUdcRow { code: "614", label: "First Aid, Public Health & Epidemiology", keywords: "first aid cpr public health epidemiology sanitation" },
    StaticUdcRow { code: "615", label: "Pharmacology & Toxicology", keywords: "pharmacology medications drugs toxicology dosing" },
    StaticUdcRow { code: "616", label: "Nursing & Pathology", keywords: "nursing pathology clinical care patient assessment" },
    StaticUdcRow { code: "62", label: "Engineering & Hardware", keywords: "engineering hardware cad freecad robotics" },
    StaticUdcRow { code: "620.9", label: "Renewable Energy & Solar Engineering", keywords: "renewable solar wind hydro battery microgrid energy" },
    StaticUdcRow { code: "621", label: "Mechanical Engineering & Machinery", keywords: "mechanical machines gears statics dynamics freecad" },
    StaticUdcRow { code: "621.3", label: "Electrical Engineering & Circuits", keywords: "electronics circuits ohm arduino soldering kicad simulide" },
    StaticUdcRow { code: "621.38", label: "Embedded Electronics & PCB Design", keywords: "pcb kicad microcontrollers sensors digital logic embedded" },
    StaticUdcRow { code: "621.7", label: "3D Printing, Fabrication & Manufacturing", keywords: "3d printing slicer orcaslicer prusaslicer cnc laser fabrication" },
    StaticUdcRow { code: "621.791", label: "Welding & Metalworking", keywords: "welding machining lathe mill metallurgy fabrication" },
    StaticUdcRow { code: "624", label: "Civil & Structural Engineering", keywords: "civil structural bridges concrete materials surveying" },
    StaticUdcRow { code: "63", label: "Agroecology & Farming", keywords: "agriculture farming soil agroecology composting" },
    StaticUdcRow { code: "635", label: "Gardening & Permaculture", keywords: "gardening horticulture permaculture seeds vegetables" },
    StaticUdcRow { code: "641", label: "Cooking, Baking & Nutrition", keywords: "cooking baking culinary food recipes fermentation nutrition" },
    StaticUdcRow { code: "655", label: "Printmaking, Typography & Book Arts", keywords: "typography printmaking bookbinding letterpress publishing" },
    StaticUdcRow { code: "674", label: "Woodworking & Carpentry", keywords: "woodworking carpentry furniture timber joinery" },
    StaticUdcRow { code: "68", label: "Crafts, Leatherwork & Making", keywords: "crafts leatherwork repair making tinkering" },
    StaticUdcRow { code: "687.016", label: "Pattern Making, Sewing & Garment Design", keywords: "sewing pattern drafting garment cloth fashion tailoring seamly2d draping" },
    StaticUdcRow { code: "69", label: "Sustainable Building & Construction Trades", keywords: "construction plumbing electrical wiring insulation masonry passive house" },
    // 7 — Arts, Architecture, Music, Film & Recreation
    StaticUdcRow { code: "7", label: "The Arts, Recreation & Sports", keywords: "art creative design craft" },
    StaticUdcRow { code: "71", label: "Urbanism & Landscape Design", keywords: "urban planning transit bikeable cities landscape design" },
    StaticUdcRow { code: "72", label: "Architecture & Spatial Design (Bonsai BIM)", keywords: "architecture buildings bim bonsai ifc interior spatial" },
    StaticUdcRow { code: "73", label: "Sculpture, Ceramics & Pottery", keywords: "sculpture ceramics pottery clay carving" },
    StaticUdcRow { code: "74", label: "Drawing, Illustration & Concept Art", keywords: "drawing sketching illustration anatomy perspective krita" },
    StaticUdcRow { code: "744", label: "Graphic & UI/UX Design", keywords: "graphic design ui ux layout vector inkscape accessibility" },
    StaticUdcRow { code: "75", label: "Painting & Color Theory", keywords: "painting watercolor oil acrylic gouache color theory" },
    StaticUdcRow { code: "77", label: "Photography & Optics", keywords: "photography camera exposure composition darkroom" },
    StaticUdcRow { code: "78", label: "Music & Composition", keywords: "music composition songwriting orchestration" },
    StaticUdcRow { code: "781", label: "Music Theory, Harmony & Ear Training", keywords: "music theory intervals chords scales harmony rhythm ear training" },
    StaticUdcRow { code: "781.6", label: "Sound Design & Digital Audio (Ardour)", keywords: "audio mixing mastering synthesis ardour acoustics sound" },
    StaticUdcRow { code: "786", label: "Piano & Keyboard", keywords: "piano keyboard sight reading chords" },
    StaticUdcRow { code: "787", label: "Guitar, Bass & Strings", keywords: "guitar bass violin cello strings fretboard" },
    StaticUdcRow { code: "79", label: "Performing Arts, Games & Recreation", keywords: "performing arts recreation games" },
    StaticUdcRow { code: "791", label: "Cinema, Filmmaking & Editing", keywords: "cinema film filmmaking cinematography camera lighting kdenlive documentary" },
    StaticUdcRow { code: "792", label: "Theater, Acting & Stagecraft", keywords: "theater acting stagecraft voice directing" },
    StaticUdcRow { code: "794", label: "Strategy & Board Games (Chess & Go)", keywords: "chess go boardgames tactics endgame strategy" },
    StaticUdcRow { code: "796", label: "Athletics, Movement & Outdoor Skills", keywords: "sports athletics climbing hiking yoga mobility" },
    // 8 — Language, Linguistics & Literature (UDC keeps class 4 vacant; languages live under 81!)
    StaticUdcRow { code: "8", label: "Languages, Linguistics & Literature", keywords: "language linguistics literature writing" },
    StaticUdcRow { code: "808", label: "Rhetoric, Debate & Academic Writing", keywords: "rhetoric essay academic writing debate technical writing" },
    StaticUdcRow { code: "81", label: "Linguistics & World Languages", keywords: "linguistics grammar vocabulary phonetics language learning" },
    StaticUdcRow { code: "81'34", label: "Phonetics, Phonology & IPA", keywords: "phonetics phonology ipa articulation prosody linguistics" },
    StaticUdcRow { code: "811.111", label: "English Language", keywords: "english grammar esl writing" },
    StaticUdcRow { code: "811.112.2", label: "German Language", keywords: "german deutsch a1 a2 b1 b2 grammar noun gender laura fastlane" },
    StaticUdcRow { code: "811.112.5", label: "Dutch Language", keywords: "dutch nederlands" },
    StaticUdcRow { code: "811.113.4", label: "Danish Language", keywords: "danish dansk" },
    StaticUdcRow { code: "811.113.5", label: "Norwegian Language", keywords: "norwegian norsk bokmal" },
    StaticUdcRow { code: "811.113.6", label: "Swedish Language", keywords: "swedish svenska" },
    StaticUdcRow { code: "811.124", label: "Classical Latin", keywords: "latin classical roman declension conjugation" },
    StaticUdcRow { code: "811.131.1", label: "Italian Language", keywords: "italian italiano" },
    StaticUdcRow { code: "811.133.1", label: "French Language", keywords: "french francais" },
    StaticUdcRow { code: "811.134.2", label: "Spanish Language", keywords: "spanish espanol" },
    StaticUdcRow { code: "811.134.3", label: "Portuguese Language", keywords: "portuguese portugues" },
    StaticUdcRow { code: "811.14'02", label: "Classical Greek", keywords: "ancient classical greek attic koine" },
    StaticUdcRow { code: "811.14'06", label: "Modern Greek", keywords: "modern greek hellenic ellinika" },
    StaticUdcRow { code: "811.161.1", label: "Russian Language", keywords: "russian cyrillic" },
    StaticUdcRow { code: "811.161.2", label: "Ukrainian Language", keywords: "ukrainian" },
    StaticUdcRow { code: "811.162.1", label: "Polish Language", keywords: "polish polski" },
    StaticUdcRow { code: "811.162.3", label: "Czech Language", keywords: "czech cesky" },
    StaticUdcRow { code: "811.214", label: "Hindi & Urdu", keywords: "hindi urdu devanagari hindustani" },
    StaticUdcRow { code: "811.219", label: "Sign Languages (ASL & International)", keywords: "asl sign language deaf fingerspelling bsl" },
    StaticUdcRow { code: "811.222.1", label: "Persian (Farsi)", keywords: "persian farsi dari" },
    StaticUdcRow { code: "811.411.16", label: "Hebrew Language", keywords: "hebrew ivrit" },
    StaticUdcRow { code: "811.411.21", label: "Arabic Language", keywords: "arabic fusha" },
    StaticUdcRow { code: "811.432.875", label: "Swahili Language", keywords: "swahili kiswahili" },
    StaticUdcRow { code: "811.512.161", label: "Turkish Language", keywords: "turkish turkce" },
    StaticUdcRow { code: "811.521", label: "Japanese Language", keywords: "japanese nihongo kanji hiragana katakana jlpt" },
    StaticUdcRow { code: "811.531", label: "Korean Language", keywords: "korean hangul topik" },
    StaticUdcRow { code: "811.581", label: "Chinese Language (Mandarin)", keywords: "chinese mandarin hsk hanzi pinyin" },
    StaticUdcRow { code: "811.612.91", label: "Vietnamese Language", keywords: "vietnamese tieng viet" },
    StaticUdcRow { code: "811.621.25", label: "Indonesian Language", keywords: "indonesian bahasa indonesia" },
    StaticUdcRow { code: "82", label: "Literature, Poetry & Screenwriting", keywords: "literature novels poetry creative writing storytelling worldbuilding screenplay" },
    // 9 — Geography, Archaeology & World History
    StaticUdcRow { code: "9", label: "Geography, Biography & History", keywords: "history geography cartography maps" },
    StaticUdcRow { code: "902", label: "Archaeology & Material Culture", keywords: "archaeology excavation artifacts ancient material culture" },
    StaticUdcRow { code: "91", label: "Geography, Cartography & OpenStreetMap", keywords: "geography maps cartography osm openstreetmap gis qgis surveying travel" },
    StaticUdcRow { code: "911", label: "World Countries, Capitals & Biomes", keywords: "countries capitals flags world map biomes geography" },
    StaticUdcRow { code: "930", label: "Historiography & Primary Sources", keywords: "historiography primary sources archival research historical method" },
    StaticUdcRow { code: "930.85", label: "Social, Labor & Cultural World History", keywords: "social history labor history cultural history civilizations world history" },
    StaticUdcRow { code: "931", label: "Ancient Civilizations", keywords: "ancient history mesopotamia egypt greece rome indus" },
    StaticUdcRow { code: "94", label: "Modern & European Social History", keywords: "european modern history revolutions industrialization labor movements" },
    StaticUdcRow { code: "95", label: "Asian History", keywords: "asian history east south southeast asia silk road" },
    StaticUdcRow { code: "96", label: "African History", keywords: "african history kingdoms decolonization continent" },
    StaticUdcRow { code: "97", label: "Indigenous & Americas History", keywords: "indigenous history americas latin america north america" },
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

/// A node inside the hierarchical UDC drill-down browser.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UdcTreeNode {
    pub code: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_code: Option<String>,
    pub has_children: bool,
    pub heading_deg: f64,
}

/// True when `child` is a strict hierarchical UDC descendant of `parent`
/// (e.g. `"611"` under `"61"`, `"004.92"` under `"004.9"`, `"811.112.2"` under `"81"`,
/// while `"82"` is NOT under `"81"`).
pub fn is_strict_udc_descendant(child: &str, parent: &str) -> bool {
    let c = child.trim();
    let p = parent.trim();
    !p.is_empty() && c != p && c.starts_with(p)
}

/// Return the immediate child nodes beneath `parent_code` (or the 9 top-level wings when `None`).
pub fn list_udc_children(parent_code: Option<&str>) -> Vec<UdcTreeNode> {
    let parent = parent_code.map(str::trim).filter(|s| !s.is_empty());
    match parent {
        None => UDC_WINGS
            .iter()
            .map(|(code, label)| UdcTreeNode {
                code: (*code).to_string(),
                label: (*label).to_string(),
                parent_code: None,
                has_children: UDC_CATALOG
                    .iter()
                    .any(|r| is_strict_udc_descendant(r.code, code)),
                heading_deg: udc_branch_heading_deg(code),
            })
            .collect(),
        Some(p) => {
            let mut nodes: Vec<UdcTreeNode> = UDC_CATALOG
                .iter()
                .filter(|row| is_strict_udc_descendant(row.code, p))
                .filter(|row| {
                    !UDC_CATALOG.iter().any(|mid| {
                        is_strict_udc_descendant(mid.code, p)
                            && is_strict_udc_descendant(row.code, mid.code)
                    })
                })
                .map(|row| UdcTreeNode {
                    code: row.code.to_string(),
                    label: row.label.to_string(),
                    parent_code: Some(p.to_string()),
                    has_children: UDC_CATALOG
                        .iter()
                        .any(|r| is_strict_udc_descendant(r.code, row.code)),
                    heading_deg: udc_branch_heading_deg(row.code),
                })
                .collect();
            nodes.sort_by(|a, b| a.code.cmp(&b.code));
            nodes
        }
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

    #[test]
    fn udc_tree_drills_down_from_wings_to_german_and_3d_design() {
        let wings = list_udc_children(None);
        assert_eq!(wings.len(), 9);
        assert!(wings.iter().all(|w| w.has_children));

        let lang_l1 = list_udc_children(Some("8"));
        assert!(lang_l1.iter().any(|n| n.code == "81" && n.has_children));
        assert!(lang_l1.iter().any(|n| n.code == "82"));
        assert!(!lang_l1.iter().any(|n| n.code == "811.112.2"));

        let lang_l2 = list_udc_children(Some("81"));
        assert!(lang_l2.iter().any(|n| n.code == "811.112.2" && n.label.contains("German")));

        let cs_l1 = list_udc_children(Some("0"));
        assert!(cs_l1.iter().any(|n| n.code == "004" && n.has_children));
        let cs_l2 = list_udc_children(Some("004"));
        assert!(cs_l2.iter().any(|n| n.code == "004.9" && n.has_children));
        let cs_l3 = list_udc_children(Some("004.9"));
        assert!(cs_l3.iter().any(|n| n.code == "004.92" && n.label.contains("3D Design")));
    }

    #[test]
    fn expanded_catalog_covers_all_nine_wings_with_rich_subdivisions() {
        assert!(
            UDC_CATALOG.len() >= 150,
            "expected >= 150 UDC catalog entries, found {}",
            UDC_CATALOG.len()
        );
        for wing in ["0", "1", "2", "3", "5", "6", "7", "8", "9"] {
            let children = list_udc_children(Some(wing));
            assert!(
                children.len() >= 3,
                "wing {wing} should have rich direct subdivisions, got {}",
                children.len()
            );
        }
        assert_eq!(suggest_udc_for_course("Resource-Based Economics", "").unwrap().code, "330.1");
        assert_eq!(suggest_udc_for_course("Cooperatives & Commons", "").unwrap().code, "334");
        assert_eq!(suggest_udc_for_course("Labor Studies & Unions", "").unwrap().code, "331");
        assert_eq!(suggest_udc_for_course("Labor History", "").unwrap().code, "930.85");
        assert_eq!(suggest_udc_for_course("Classical Latin", "").unwrap().code, "811.124");
    }
}
