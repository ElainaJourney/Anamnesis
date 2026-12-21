//! `situations.rs` — Many-to-Many Situational Context & Place Mapping Engine.
//!
//! Grounds concepts, words, flashcards, `.vtt` audio/video clips, and lessons inside real-world
//! **places** alongside UDC subject classification and CEFR level:
//!   `Concept / Text <-> Situational Facets <-> Place Archetypes / Loci Locations`
//!
//! Key properties:
//!   - **Zero AI-generated lore & zero bloat:** 100% pure Rust over a compact multilingual seed
//!     (`EN`, `DE`, `ES`, `FR`, `IT`, `PT`, `NL`, `JA`, `ZH`, `KO`), optionally extended via
//!     `<archive_root>/packs/situations/pack.json`.
//!   - **Many-to-many by design:** Transactional concepts (`money`, `pay`, `card`, `Geld`,
//!     `zahlen`, `Karte`, `Preis`) automatically appear in *every* transactional place
//!     (`grocery_store`, `convenience_store`, `market`, `restaurant`) — and NOT in non-transactional
//!     places like `picnic`, `park`, `apartment`, or `library`.
//!   - **Intersection places:** `picnic` (child of `park`) boosts automatically when outdoor
//!     nature cues combine with food/drink cues!
//!   - **Strict provenance & religious neutrality:** Every emitted `PlaceAffinity` carries an
//!     `origin` (`"tier1"` today) merged via `crate::analysis::origin_rank`, and global Atlas
//!     views exclude UDC Wing `2` (Religions) unless explicitly requested.

use crate::analysis::{is_audio_path, load_library_analysis, load_text_cache};
use crate::classical_ml::fold_unicode_for_ngrams;
use crate::loci::LociWorldSnapshot;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const SITUATIONS_SCHEMA_VERSION: u32 = 1;
const MIN_PLACE_SCORE: u32 = 28;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SituationFacetDef {
    pub id: String,
    pub label: String,
    pub cues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FacetWeight {
    pub facet_id: String,
    pub weight: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SituationalPlaceDef {
    pub id: String,
    pub title: String,
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_place: Option<String>,
    #[serde(default)]
    pub default_loci_locations: Vec<String>,
    #[serde(default)]
    pub udc_prefixes: Vec<String>,
    #[serde(default)]
    pub facet_weights: Vec<FacetWeight>,
    #[serde(default)]
    pub direct_cues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SituationCatalog {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    pub facets: Vec<SituationFacetDef>,
    pub places: Vec<SituationalPlaceDef>,
}

fn default_schema_version() -> u32 {
    SITUATIONS_SCHEMA_VERSION
}

fn default_tier1_origin() -> String {
    "tier1".to_string()
}

/// One scored mapping from a word/card/clip/lesson to a real-world situational place.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlaceAffinity {
    pub place_id: String,
    pub score: u32,
    #[serde(default)]
    pub matched_facets: Vec<String>,
    #[serde(default)]
    pub matched_cues: Vec<String>,
    #[serde(default = "default_tier1_origin")]
    pub origin: String,
}

// ---------------------------------------------------------------------------
// Built-in multilingual seed catalog + optional disk pack override
// ---------------------------------------------------------------------------

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn fw(facet_id: &str, weight: f32) -> FacetWeight {
    FacetWeight {
        facet_id: facet_id.to_string(),
        weight,
    }
}

impl SituationCatalog {
    /// Load `<archive_root>/packs/situations/pack.json` if present, merging onto the built-in seed.
    pub fn load(archive_root: &Path) -> Self {
        let mut catalog = Self::builtin_seed();
        let pack_path = archive_root
            .join("packs")
            .join("situations")
            .join("pack.json");
        if let Ok(raw) = std::fs::read_to_string(pack_path) {
            if let Ok(ext) = serde_json::from_str::<SituationCatalog>(&raw) {
                for ef in ext.facets {
                    if let Some(existing) = catalog.facets.iter_mut().find(|f| f.id == ef.id) {
                        for c in ef.cues {
                            if !existing.cues.contains(&c) {
                                existing.cues.push(c);
                            }
                        }
                    } else {
                        catalog.facets.push(ef);
                    }
                }
                for ep in ext.places {
                    if let Some(existing) = catalog.places.iter_mut().find(|p| p.id == ep.id) {
                        for c in ep.direct_cues {
                            if !existing.direct_cues.contains(&c) {
                                existing.direct_cues.push(c);
                            }
                        }
                        for loc in ep.default_loci_locations {
                            if !existing.default_loci_locations.contains(&loc) {
                                existing.default_loci_locations.push(loc);
                            }
                        }
                    } else {
                        catalog.places.push(ep);
                    }
                }
            }
        }
        catalog
    }

    pub fn builtin_seed() -> Self {
        let facets = vec![
            SituationFacetDef {
                id: "transactional".into(),
                label: "Money & Paying".into(),
                cues: svec(&[
                    "money", "pay", "payment", "price", "cost", "costs", "how much", "cash",
                    "card", "credit", "debit", "receipt", "change", "wallet", "euro", "dollar",
                    "cent", "coin", "checkout", "register", "cashier", "buy", "purchase", "bill",
                    "tip", "discount", "expensive", "cheap", "total", "banknote",
                    // DE
                    "geld", "bezahlen", "zahlen", "preis", "kosten", "kostet", "wie viel", "bar",
                    "karte", "kasse", "quittung", "wechselgeld", "kaufen", "rechnung", "trinkgeld",
                    "teuer", "billig", "muenze", "portemonnaie", "bezahlung",
                    // ES/FR/IT/PT/NL
                    "dinero", "pagar", "precio", "tarjeta", "efectivo", "cuenta", "argent",
                    "payer", "prix", "carte", "especes", "caisse", "soldi", "prezzo", "contanti",
                    "dinheiro", "cartao", "geld", "betalen", "prijs", "contant",
                    // JA/ZH/KO
                    "お金", "払う", "値段", "いくら", "現金", "カード", "レジ", "レシート",
                    "钱", "付钱", "价格", "多少钱", "现金", "刷卡", "收据", "돈", "계산", "가격", "현금", "카드",
                ]),
            },
            SituationFacetDef {
                id: "culinary_fresh".into(),
                label: "Groceries & Fresh Food".into(),
                cues: svec(&[
                    "bread", "roll", "rolls", "cheese", "milk", "egg", "eggs", "butter", "fruit",
                    "apple", "banana", "berry", "vegetable", "tomato", "potato", "onion", "salad",
                    "flour", "sugar", "salt", "meat", "fish", "produce", "bakery", "water", "juice",
                    "fresh", "grocery", "groceries", "ingredients", "bag", "basket",
                    // DE
                    "brot", "brotchen", "kase", "milch", "eier", "butter", "obst", "apfel",
                    "gemuse", "tomate", "kartoffel", "zwiebel", "salat", "mehl", "zucker", "salz",
                    "fleisch", "fisch", "wasser", "saft", "frisch", "zutaten", "korb", "tute",
                    // ES/FR/IT/PT/NL
                    "pan", "queso", "leche", "fruta", "verdura", "agua", "pain", "fromage", "lait",
                    "pomme", "legume", "pane", "formaggio", "frutta", "pao", "brood", "kaas",
                    // JA/ZH/KO
                    "パン", "チーズ", "牛乳", "果物", "野菜", "水", "面包", "奶酪", "水果", "蔬菜", "빵", "치즈", "우유", "과일",
                ]),
            },
            SituationFacetDef {
                id: "prepared_food_drink".into(),
                label: "Dining & Drinks".into(),
                cues: svec(&[
                    "menu", "order", "waiter", "waitress", "table", "coffee", "tea", "soup",
                    "meal", "lunch", "dinner", "breakfast", "sandwich", "cake", "plate", "cup",
                    "fork", "knife", "spoon", "delicious", "hungry", "thirsty", "reservation",
                    "serve", "dessert", "snack", "drinks",
                    // DE
                    "speisekarte", "bestellen", "kellner", "tisch", "kaffee", "tee", "suppe",
                    "mittagessen", "abendessen", "fruhstuck", "kuchen", "teller", "tasse",
                    "gabel", "messer", "loffel", "lecker", "hunger", "durst", "reservieren",
                    "vorspeise", "nachtisch", "snack", "getrank",
                    // ES/FR/IT/PT/NL
                    "comida", "restaurante", "cafe", "mesa", "menu", "repas", "serveur", "manger",
                    "pranzo", "cena", "tavolo", "almoco", "jantar", "eten", "tafel", "koffie",
                    // JA/ZH/KO
                    "注文", "メニュー", "コーヒー", "お茶", "朝ごはん", "昼ごはん", "点菜", "菜单", "咖啡", "주문", "메뉴", "커피",
                ]),
            },
            SituationFacetDef {
                id: "outdoors_nature".into(),
                label: "Outdoors & Nature".into(),
                cues: svec(&[
                    "park", "garden", "tree", "trees", "grass", "lawn", "meadow", "flower",
                    "flowers", "sun", "sunny", "breeze", "bench", "path", "trail", "pond",
                    "bird", "birds", "sky", "outdoor", "outdoors", "outside", "nature", "walk",
                    "blanket", "shade", "picnic",
                    // DE
                    "park", "garten", "baum", "baume", "gras", "wiese", "blume", "blumen",
                    "sonne", "sonnig", "bank", "weg", "teich", "vogel", "himmel", "natur",
                    "draussen", "spaziergang", "spazieren", "decke", "schatten", "picknick",
                    // ES/FR/IT/PT/NL
                    "parque", "jardin", "arbol", "naturaleza", "fleur", "soleil", "promenade",
                    "parco", "albero", "jardim", "tuin", "boom", "bloemen",
                    // JA/ZH/KO
                    "公園", "木", "花", "自然", "散歩", "公园", "花园", "散步", "공원", "나무", "꽃", "산책",
                ]),
            },
            SituationFacetDef {
                id: "domestic_living".into(),
                label: "Home & Living".into(),
                cues: svec(&[
                    "apartment", "flat", "home", "house", "room", "bedroom", "living room",
                    "kitchen", "bathroom", "sofa", "couch", "chair", "lamp", "bed", "window",
                    "door", "key", "keys", "rent", "neighbor", "fridge", "stove", "clean", "laundry",
                    // DE
                    "wohnung", "zuhause", "haus", "zimmer", "schlafzimmer", "wohnzimmer", "kuche",
                    "bad", "badezimmer", "sofa", "stuhl", "lampe", "bett", "fenster", "tur",
                    "schlussel", "miete", "nachbar", "kuhlschrank", "herd", "putzen", "wasche",
                    // ES/FR/IT/PT/NL
                    "apartamento", "casa", "cocina", "habitacion", "appartement", "maison", "cuisine",
                    "chambre", "cucina", "stanza", "cozinha", "woning", "keuken",
                    // JA/ZH/KO
                    "部屋", "家", "キッチン", "鍵", "窓", "家", "公寓", "厨房", "钥匙", "집", "방", "부엌", "열쇠",
                ]),
            },
            SituationFacetDef {
                id: "study_archive".into(),
                label: "Books & Reading Room".into(),
                cues: svec(&[
                    "book", "books", "library", "bookshelf", "shelf", "read", "reading", "chapter",
                    "page", "dictionary", "notebook", "archive", "quiet", "desk", "pen", "paper",
                    "research", "reference", "reading nook",
                    // DE
                    "buch", "bucher", "bibliothek", "regal", "lesen", "kapitel", "seite",
                    "worterbuch", "heft", "schreibtisch", "stift", "papier", "lesesaal",
                    // ES/FR/IT/PT/NL
                    "libro", "biblioteca", "livre", "bibliotheque", "boek", "bibliotheek",
                    // JA/ZH/KO
                    "本", "図書館", "ノート", "书", "图书馆", "책", "도서관",
                ]),
            },
            SituationFacetDef {
                id: "creative_studio".into(),
                label: "Creating & Studio Tools".into(),
                cues: svec(&[
                    "studio", "blender", "camera", "lens", "lighting", "aperture", "shutter",
                    "frame", "render", "mesh", "vertex", "sculpt", "shader", "rig", "timeline",
                    "edit", "editing", "audio track", "microphone", "storyboard", "script",
                    "circuit", "solder", "cad", "sketch", "canvas", "brush", "color", "music",
                    "melody", "chord", "instrument", "rehearse", "paint", "sewing", "pattern",
                    "workbench", "workshop", "3d print", "godot", "freecad", "kicad", "kdenlive",
                ]),
            },
            SituationFacetDef {
                id: "social_greeting".into(),
                label: "Greetings & Polite Phrases".into(),
                cues: svec(&[
                    "hello", "hi", "good morning", "good evening", "please", "thank you",
                    "thanks", "excuse me", "sorry", "goodbye", "nice to meet", "welcome",
                    // DE
                    "hallo", "guten morgen", "guten tag", "guten abend", "bitte", "danke",
                    "entschuldigung", "tschuss", "auf wiedersehen", "willkommen", "gern",
                ]),
            },
            SituationFacetDef {
                id: "quick_errand".into(),
                label: "Quick Errands & Basics".into(),
                cues: svec(&[
                    "quick", "open late", "battery", "batteries", "stamp", "stamps", "bottle",
                    "gum", "newspaper", "magazine", "umbrella", "charger", "tissue", "snack",
                    "convenience", "kiosk", "corner shop", "midnight", "grab",
                    // DE
                    "spati", "kiosk", "batterie", "briefmarke", "flasche", "zeitung", "zeitschrift",
                    "regenschirm", "taschentuch", "ladegerat", "schnell",
                ]),
            },
            SituationFacetDef {
                id: "navigation_transit".into(),
                label: "Directions & Transit".into(),
                cues: svec(&[
                    "train", "bus", "subway", "metro", "tram", "station", "platform", "ticket",
                    "map", "left", "right", "straight", "street", "corner", "stop", "exit",
                    "airport", "bicycle", "bike", "schedule", "departure", "arrival", "fare",
                    // DE
                    "zug", "bus", "u-bahn", "s-bahn", "straßenbahn", "bahnhof", "gleis",
                    "fahrkarte", "ticket", "karte", "links", "rechts", "geradeaus", "strasse",
                    "ecke", "haltestelle", "ausgang", "flughafen", "fahrrad", "fahrplan", "abfahrt",
                ]),
            },
        ];

        let places = vec![
            SituationalPlaceDef {
                id: "grocery_store".into(),
                title: "Grocery Store".into(),
                icon: "🛒".into(),
                parent_place: None,
                default_loci_locations: vec![],
                udc_prefixes: vec![],
                facet_weights: vec![
                    fw("transactional", 34.0),
                    fw("culinary_fresh", 30.0),
                    fw("quick_errand", 10.0),
                ],
                direct_cues: svec(&[
                    "grocery", "supermarket", "supermarkt", "aisle", "cart", "einkaufswagen",
                    "checkout", "kasse", "bag", "tute", "produce", "lebensmittel", "supermercado",
                    "supermarche", "スーパー", "超市", "마트",
                ]),
            },
            SituationalPlaceDef {
                id: "convenience_store".into(),
                title: "Convenience Store".into(),
                icon: "🏪".into(),
                parent_place: None,
                default_loci_locations: vec![],
                udc_prefixes: vec![],
                facet_weights: vec![
                    fw("transactional", 32.0),
                    fw("quick_errand", 32.0),
                    fw("prepared_food_drink", 14.0),
                ],
                direct_cues: svec(&[
                    "convenience store", "corner shop", "kiosk", "spati", "bodega", "konbini",
                    "コンビニ", "便利店", "편의점", "tante emma",
                ]),
            },
            SituationalPlaceDef {
                id: "market".into(),
                title: "Market".into(),
                icon: "🧺".into(),
                parent_place: None,
                default_loci_locations: vec![],
                udc_prefixes: vec![],
                facet_weights: vec![
                    fw("transactional", 32.0),
                    fw("culinary_fresh", 34.0),
                    fw("social_greeting", 8.0),
                ],
                direct_cues: svec(&[
                    "market", "markt", "wochenmarkt", "bakery", "backerei", "stall", "stand",
                    "vendor", "fresh", "frisch", "mercado", "marche", "mercato", "市場", "市场", "시장",
                ]),
            },
            SituationalPlaceDef {
                id: "restaurant".into(),
                title: "Restaurant & Café".into(),
                icon: "🍽️".into(),
                parent_place: None,
                default_loci_locations: vec![],
                udc_prefixes: vec![],
                facet_weights: vec![
                    fw("transactional", 30.0),
                    fw("prepared_food_drink", 38.0),
                    fw("culinary_fresh", 16.0),
                    fw("social_greeting", 8.0),
                ],
                direct_cues: svec(&[
                    "restaurant", "cafe", "coffee shop", "bistro", "diner", "gaststatte",
                    "kaffeehaus", "speisekarte", "kellner", "trinkgeld", "レストラン", "餐厅", "식당",
                ]),
            },
            SituationalPlaceDef {
                id: "park".into(),
                title: "Park & Garden".into(),
                icon: "🌳".into(),
                parent_place: None,
                default_loci_locations: svec(&["the-garden"]),
                udc_prefixes: svec(&["58", "635", "712"]),
                facet_weights: vec![fw("outdoors_nature", 42.0)],
                direct_cues: svec(&[
                    "park", "garden", "garten", "meadow", "wiese", "bench", "parkbank",
                    "trail", "spaziergang", "pond", "teich", "parque", "jardin", "公園", "公园", "공원",
                ]),
            },
            SituationalPlaceDef {
                id: "picnic".into(),
                title: "Picnic in the Park".into(),
                icon: "🧺🌿".into(),
                parent_place: Some("park".into()),
                default_loci_locations: svec(&["the-garden"]),
                udc_prefixes: vec![],
                facet_weights: vec![
                    fw("outdoors_nature", 28.0),
                    fw("culinary_fresh", 28.0),
                    fw("prepared_food_drink", 20.0),
                ],
                direct_cues: svec(&[
                    "picnic", "picknick", "blanket", "decke", "picnic basket", "picknickkorb",
                    "korb", "basket", "sandwiches", "thermos", "lawn", "wiese", "ピクニック", "野餐", "소풍",
                ]),
            },
            SituationalPlaceDef {
                id: "apartment".into(),
                title: "Apartment & Home".into(),
                icon: "🏠".into(),
                parent_place: None,
                default_loci_locations: svec(&["home", "reading-nook"]),
                udc_prefixes: svec(&["64"]),
                facet_weights: vec![fw("domestic_living", 44.0)],
                direct_cues: svec(&[
                    "apartment", "wohnung", "home", "zuhause", "kitchen", "kuche", "bedroom",
                    "schlafzimmer", "living room", "wohnzimmer", "sofa", "couch", "key", "schlussel",
                    "house", "haus", "rent", "miete",
                ]),
            },
            SituationalPlaceDef {
                id: "studio".into(),
                title: "Studio & Workbench".into(),
                icon: "🎬".into(),
                parent_place: None,
                default_loci_locations: vec![],
                udc_prefixes: vec![
                    "004.9".into(),
                    "791".into(),
                    "77".into(),
                    "78".into(),
                    "74".into(),
                    "73".into(),
                    "75".into(),
                    "621.38".into(),
                ],
                facet_weights: vec![fw("creative_studio", 46.0)],
                direct_cues: svec(&[
                    "studio", "workbench", "blender", "camera", "lighting", "filmmaking",
                    "sculpt", "render", "editing", "freecad", "kicad", "godot", "kdenlive",
                ]),
            },
            SituationalPlaceDef {
                id: "library".into(),
                title: "Library & Study".into(),
                icon: "🏛️".into(),
                parent_place: None,
                default_loci_locations: svec(&["library-of-loci", "reading-nook"]),
                udc_prefixes: svec(&["02", "03"]),
                facet_weights: vec![fw("study_archive", 44.0)],
                direct_cues: svec(&[
                    "library", "bibliothek", "bookshelf", "regal", "book", "buch", "chapter",
                    "kapitel", "dictionary", "worterbuch", "archive", "archiv", "reading nook",
                ]),
            },
            SituationalPlaceDef {
                id: "transit_hub".into(),
                title: "Street & Transit".into(),
                icon: "🚆".into(),
                parent_place: None,
                default_loci_locations: vec![],
                udc_prefixes: svec(&["656"]),
                facet_weights: vec![
                    fw("navigation_transit", 42.0),
                    fw("transactional", 10.0),
                ],
                direct_cues: svec(&[
                    "station", "bahnhof", "subway", "u-bahn", "s-bahn", "train", "zug",
                    "platform", "gleis", "ticket", "fahrkarte", "bus", "airport", "flughafen",
                ]),
            },
        ];

        Self {
            schema_version: SITUATIONS_SCHEMA_VERSION,
            facets,
            places,
        }
    }
}

// ---------------------------------------------------------------------------
// Cue matcher & many-to-many Place Affinity scorer
// ---------------------------------------------------------------------------

fn cue_matches(folded_text: &str, tokens: &[&str], raw_cue: &str) -> bool {
    let cue = fold_unicode_for_ngrams(raw_cue);
    if cue.is_empty() {
        return false;
    }
    if cue.contains(' ') {
        return folded_text.contains(&cue);
    }
    // Spaceless CJK/Thai cues match as substring.
    if cue.chars().any(|c| {
        let u = c as u32;
        matches!(u, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0x0E00..=0x0E7F)
    }) {
        return folded_text.contains(&cue);
    }
    let cue_len = cue.chars().count();
    for &tok in tokens {
        if tok == cue {
            return true;
        }
        // Gentle prefix match for inflected words >= 5 chars (e.g. `bezahl` / `brotchen` / `supermarkt`).
        if cue_len >= 5 && tok.chars().count() >= cue_len && tok.starts_with(&cue) {
            return true;
        }
    }
    false
}

/// Pre-compiled cue index over a [`SituationCatalog`] so repeated calls to
/// [`infer_place_affinities_with_matcher`] (across thousands of Anki cards or VTT clips)
/// avoid re-folding ~650 Unicode cues per item while producing identical results.
#[derive(Debug, Clone)]
enum CueTarget {
    Facet { facet_idx: usize, cue_idx: usize },
    PlaceDirect { place_idx: usize, cue_idx: usize },
}

#[derive(Debug, Clone)]
pub struct SituationMatcher<'a> {
    catalog: &'a SituationCatalog,
    exact_token_map: HashMap<String, Vec<CueTarget>>,
    prefix4_map: HashMap<String, Vec<(String, CueTarget)>>,
    substring_cues: Vec<(String, CueTarget)>,
}

fn is_substring_cue(folded_cue: &str) -> bool {
    folded_cue.contains(' ')
        || folded_cue.chars().any(|c| {
            let u = c as u32;
            matches!(u, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0x0E00..=0x0E7F)
        })
}

fn first_four_chars(s: &str) -> Option<&str> {
    let mut chars = s.char_indices();
    chars.next()?;
    chars.next()?;
    chars.next()?;
    chars.next()?;
    if let Some((byte_idx, _)) = chars.next() {
        Some(&s[..byte_idx])
    } else {
        Some(s)
    }
}

impl<'a> SituationMatcher<'a> {
    pub fn new(catalog: &'a SituationCatalog) -> Self {
        let mut exact_token_map: HashMap<String, Vec<CueTarget>> = HashMap::new();
        let mut prefix4_map: HashMap<String, Vec<(String, CueTarget)>> = HashMap::new();
        let mut substring_cues: Vec<(String, CueTarget)> = Vec::new();

        let mut register = |raw_cue: &str, target: CueTarget| {
            let cue = fold_unicode_for_ngrams(raw_cue);
            if cue.is_empty() {
                return;
            }
            if is_substring_cue(&cue) {
                substring_cues.push((cue, target));
                return;
            }
            if cue.chars().count() >= 5 {
                if let Some(p4) = first_four_chars(&cue) {
                    prefix4_map
                        .entry(p4.to_string())
                        .or_default()
                        .push((cue.clone(), target.clone()));
                }
            }
            exact_token_map.entry(cue).or_default().push(target);
        };

        for (facet_idx, facet) in catalog.facets.iter().enumerate() {
            for (cue_idx, raw_cue) in facet.cues.iter().enumerate() {
                register(raw_cue, CueTarget::Facet { facet_idx, cue_idx });
            }
        }
        for (place_idx, place) in catalog.places.iter().enumerate() {
            for (cue_idx, raw_cue) in place.direct_cues.iter().enumerate() {
                register(raw_cue, CueTarget::PlaceDirect { place_idx, cue_idx });
            }
        }

        Self {
            catalog,
            exact_token_map,
            prefix4_map,
            substring_cues,
        }
    }
}

/// Fast indexed variant of [`infer_place_affinities`] using a pre-compiled [`SituationMatcher`].
pub fn infer_place_affinities_with_matcher(
    text: &str,
    udc_code: &str,
    matcher: &SituationMatcher<'_>,
    max_places: usize,
) -> Vec<PlaceAffinity> {
    if max_places == 0 {
        return Vec::new();
    }
    let catalog = matcher.catalog;
    let folded = fold_unicode_for_ngrams(text);
    let udc = udc_code.trim();

    let mut matched_facet_cues: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut matched_place_cues: HashMap<usize, Vec<usize>> = HashMap::new();

    if !folded.is_empty() {
        let mut record_target = |target: &CueTarget| match *target {
            CueTarget::Facet { facet_idx, cue_idx } => {
                matched_facet_cues.entry(facet_idx).or_default().push(cue_idx);
            }
            CueTarget::PlaceDirect { place_idx, cue_idx } => {
                matched_place_cues.entry(place_idx).or_default().push(cue_idx);
            }
        };

        let mut seen_tokens: HashSet<&str> = HashSet::new();
        for tok in folded.split_whitespace() {
            if !seen_tokens.insert(tok) {
                continue;
            }
            if let Some(targets) = matcher.exact_token_map.get(tok) {
                for t in targets {
                    record_target(t);
                }
            }
            if tok.len() >= 5 && tok.chars().nth(4).is_some() {
                if let Some(p4) = first_four_chars(tok) {
                    if let Some(cands) = matcher.prefix4_map.get(p4) {
                        for (cue, target) in cands {
                            if tok.starts_with(cue.as_str()) {
                                record_target(target);
                            }
                        }
                    }
                }
            }
        }

        for (cue, target) in &matcher.substring_cues {
            if folded.contains(cue.as_str()) {
                record_target(target);
            }
        }
    }

    // 1. Score every matched facet once (preserving original cue order & case-insensitive dedup).
    let mut facet_hits: HashMap<&str, (usize, Vec<String>)> = HashMap::new();
    for (facet_idx, mut cue_indices) in matched_facet_cues {
        cue_indices.sort_unstable();
        cue_indices.dedup();
        let facet = &catalog.facets[facet_idx];
        let mut matched: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for cue_idx in cue_indices {
            let cue = &facet.cues[cue_idx];
            if seen.insert(cue.to_lowercase()) {
                matched.push(cue.clone());
            }
        }
        if !matched.is_empty() {
            facet_hits.insert(facet.id.as_str(), (matched.len(), matched));
        }
    }

    // 2. Project facets + direct cues + UDC prefixes onto every place archetype.
    let has_outdoors = facet_hits.contains_key("outdoors_nature");
    let has_food = facet_hits.contains_key("culinary_fresh")
        || facet_hits.contains_key("prepared_food_drink");

    let mut out: Vec<PlaceAffinity> = Vec::new();
    for (place_idx, place) in catalog.places.iter().enumerate() {
        let mut raw_score = 0.0f32;
        let mut matched_facets: Vec<String> = Vec::new();
        let mut matched_cues: Vec<String> = Vec::new();
        let mut seen_cues: HashSet<String> = HashSet::new();

        for fw in &place.facet_weights {
            if let Some((count, cues)) = facet_hits.get(fw.facet_id.as_str()) {
                let strength = 1.0 + ((*count - 1).min(4) as f32) * 0.22;
                raw_score += fw.weight * strength;
                matched_facets.push(fw.facet_id.clone());
                for c in cues {
                    if matched_cues.len() < 5 && seen_cues.insert(c.to_lowercase()) {
                        matched_cues.push(c.clone());
                    }
                }
            }
        }

        let mut direct_hit_count = 0usize;
        if let Some(mut cue_indices) = matched_place_cues.remove(&place_idx) {
            cue_indices.sort_unstable();
            cue_indices.dedup();
            direct_hit_count = cue_indices.len();
            for cue_idx in cue_indices {
                let cue = &place.direct_cues[cue_idx];
                if matched_cues.len() < 5 && seen_cues.insert(cue.to_lowercase()) {
                    matched_cues.push(cue.clone());
                }
            }
        }
        if direct_hit_count > 0 {
            raw_score += 24.0 + ((direct_hit_count - 1).min(4) as f32) * 10.0;
        }

        if !udc.is_empty()
            && place
                .udc_prefixes
                .iter()
                .any(|pref| !pref.is_empty() && udc.starts_with(pref))
        {
            raw_score += 32.0;
        }

        if place.id == "picnic" {
            if has_outdoors && has_food {
                raw_score += 18.0;
            } else if direct_hit_count == 0 && !has_outdoors {
                raw_score *= 0.65;
            }
        }

        let score = raw_score.round().clamp(0.0, 100.0) as u32;
        if score >= MIN_PLACE_SCORE {
            out.push(PlaceAffinity {
                place_id: place.id.clone(),
                score,
                matched_facets,
                matched_cues,
                origin: "tier1".to_string(),
            });
        }
    }

    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.place_id.cmp(&b.place_id)));
    out.truncate(max_places);
    out
}

/// Score a piece of text (word, flashcard, clip, or lesson) against every real-world place
/// archetype in `catalog`. Returns `0..=max_places` matches sorted strongest-first.
pub fn infer_place_affinities(
    text: &str,
    udc_code: &str,
    catalog: &SituationCatalog,
    max_places: usize,
) -> Vec<PlaceAffinity> {
    if max_places == 0 {
        return Vec::new();
    }
    let folded = fold_unicode_for_ngrams(text);
    let tokens: Vec<&str> = folded.split_whitespace().collect();
    let udc = udc_code.trim();

    // 1. Score every facet once.
    let mut facet_hits: HashMap<&str, (usize, Vec<String>)> = HashMap::new();
    if !folded.is_empty() {
        for facet in &catalog.facets {
            let mut matched: Vec<String> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            for cue in &facet.cues {
                if cue_matches(&folded, &tokens, cue) && seen.insert(cue.to_lowercase()) {
                    matched.push(cue.clone());
                }
            }
            if !matched.is_empty() {
                facet_hits.insert(facet.id.as_str(), (matched.len(), matched));
            }
        }
    }

    // 2. Project facets + direct cues + UDC prefixes onto every place archetype.
    let has_outdoors = facet_hits.contains_key("outdoors_nature");
    let has_food = facet_hits.contains_key("culinary_fresh")
        || facet_hits.contains_key("prepared_food_drink");

    let mut out: Vec<PlaceAffinity> = Vec::new();
    for place in &catalog.places {
        let mut raw_score = 0.0f32;
        let mut matched_facets: Vec<String> = Vec::new();
        let mut matched_cues: Vec<String> = Vec::new();
        let mut seen_cues: HashSet<String> = HashSet::new();

        for fw in &place.facet_weights {
            if let Some((count, cues)) = facet_hits.get(fw.facet_id.as_str()) {
                // Diminishing bonus for multiple cues within the same facet.
                let strength = 1.0 + ((*count - 1).min(4) as f32) * 0.22;
                raw_score += fw.weight * strength;
                matched_facets.push(fw.facet_id.clone());
                for c in cues {
                    if matched_cues.len() < 5 && seen_cues.insert(c.to_lowercase()) {
                        matched_cues.push(c.clone());
                    }
                }
            }
        }

        let mut direct_hit_count = 0usize;
        if !folded.is_empty() {
            for cue in &place.direct_cues {
                if cue_matches(&folded, &tokens, cue) {
                    direct_hit_count += 1;
                    if matched_cues.len() < 5 && seen_cues.insert(cue.to_lowercase()) {
                        matched_cues.push(cue.clone());
                    }
                }
            }
        }
        if direct_hit_count > 0 {
            raw_score += 24.0 + ((direct_hit_count - 1).min(4) as f32) * 10.0;
        }

        if !udc.is_empty()
            && place
                .udc_prefixes
                .iter()
                .any(|pref| !pref.is_empty() && udc.starts_with(pref))
        {
            raw_score += 32.0;
        }

        // Intersection synergy: `picnic` shines when outdoors + food meet!
        if place.id == "picnic" {
            if has_outdoors && has_food {
                raw_score += 18.0;
            } else if direct_hit_count == 0 && !has_outdoors {
                // Plain grocery/restaurant items without picnic or outdoor cues stay focused there.
                raw_score *= 0.65;
            }
        }

        let score = raw_score.round().clamp(0.0, 100.0) as u32;
        if score >= MIN_PLACE_SCORE {
            out.push(PlaceAffinity {
                place_id: place.id.clone(),
                score,
                matched_facets,
                matched_cues,
                origin: "tier1".to_string(),
            });
        }
    }

    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.place_id.cmp(&b.place_id)));
    out.truncate(max_places);
    out
}

// ---------------------------------------------------------------------------
// Situational Atlas Builder (for Desktop `World → Places` & Godot `:47291`)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SituationalLessonHit {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub primary_modality: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    pub score: u32,
    #[serde(default)]
    pub matched_cues: Vec<String>,
    #[serde(default)]
    pub also_in_places: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SituationalClipHit {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
    pub media_kind: String,
    pub start_sec: f64,
    pub end_sec: f64,
    pub snippet: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    pub score: u32,
    #[serde(default)]
    pub also_in_places: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SituationalPlaceSummary {
    pub id: String,
    pub title: String,
    pub icon: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_place: Option<String>,
    #[serde(default)]
    pub linked_loci_locations: Vec<String>,
    #[serde(default)]
    pub facet_labels: Vec<String>,
    pub total_items: usize,
    #[serde(default)]
    pub lessons: Vec<SituationalLessonHit>,
    #[serde(default)]
    pub clips: Vec<SituationalClipHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SituationalAtlasSnapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_filter: Option<String>,
    pub total_mapped_lessons: usize,
    pub total_mapped_clips: usize,
    pub places: Vec<SituationalPlaceSummary>,
}

fn is_religion_udc(code: &str) -> bool {
    let t = code.trim();
    t == "2" || t.starts_with("2.") || (t.starts_with('2') && !t.chars().nth(1).is_some_and(|c| c.is_ascii_alphanumeric()))
}

fn level_matches_filter(item_level: Option<&str>, filter: Option<&str>) -> bool {
    let Some(f) = filter.map(str::trim).filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all")) else {
        return true;
    };
    let Some(lvl) = item_level.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    if f.eq_ignore_ascii_case("B2+") {
        matches!(lvl.to_ascii_uppercase().as_str(), "B2" | "C1" | "C2")
    } else {
        lvl.eq_ignore_ascii_case(f)
    }
}

/// Build the unified Situational Atlas across all shelved courses, `.vtt` audio/video clips,
/// and human-authored *Loci* locations. Strictly honors UDC `2` religious neutrality unless
/// `include_udc_religion` is explicitly true.
pub fn build_situational_atlas(
    archive_root: &Path,
    loci_world: &LociWorldSnapshot,
    level_filter: Option<&str>,
    include_udc_religion: bool,
) -> SituationalAtlasSnapshot {
    let catalog = SituationCatalog::load(archive_root);
    let matcher = SituationMatcher::new(&catalog);
    let analysis = load_library_analysis(archive_root);
    let text_cache = load_text_cache(archive_root);
    let courses = crate::spec::scan_courses(archive_root).unwrap_or_default();

    let facet_label_by_id: HashMap<&str, &str> = catalog
        .facets
        .iter()
        .map(|f| (f.id.as_str(), f.label.as_str()))
        .collect();

    let mut summaries: Vec<SituationalPlaceSummary> = catalog
        .places
        .iter()
        .map(|p| {
            let mut linked = p.default_loci_locations.clone();
            for loc in &loci_world.locations {
                if loc.place_archetypes.iter().any(|a| a == &p.id) && !linked.contains(&loc.id) {
                    linked.push(loc.id.clone());
                }
            }
            let facet_labels: Vec<String> = p
                .facet_weights
                .iter()
                .filter_map(|fw| facet_label_by_id.get(fw.facet_id.as_str()).map(|s| (*s).to_string()))
                .collect();
            SituationalPlaceSummary {
                id: p.id.clone(),
                title: p.title.clone(),
                icon: p.icon.clone(),
                parent_place: p.parent_place.clone(),
                linked_loci_locations: linked,
                facet_labels,
                total_items: 0,
                lessons: Vec::new(),
                clips: Vec::new(),
            }
        })
        .collect();

    let idx_by_place: HashMap<String, usize> = summaries
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id.clone(), i))
        .collect();

    // Index course metadata & levels.
    let mut course_title_map: HashMap<String, String> = HashMap::new();
    let mut course_udc_map: HashMap<String, String> = HashMap::new();
    let mut course_level_map: HashMap<String, Option<String>> = HashMap::new();
    let mut lesson_info_map: HashMap<(String, String, String), (String, String, String)> = HashMap::new();

    for c in &courses {
        course_title_map.insert(c.id.clone(), c.title.clone());
        let udc = c
            .classification
            .as_ref()
            .map(|cl| cl.code.clone())
            .unwrap_or_default();
        course_udc_map.insert(c.id.clone(), udc);
        for mo in &c.modules {
            for les in &mo.lessons {
                if les.is_removed() {
                    continue;
                }
                let modality = if les.assets.iter().any(|a| a.asset_type == "video") {
                    "video"
                } else if les.assets.iter().any(|a| a.asset_type == "audio" || is_audio_path(&a.file)) {
                    "audio"
                } else if les.assets.iter().any(|a| a.asset_type == "pdf") {
                    "pdf"
                } else {
                    "reading"
                };
                lesson_info_map.insert(
                    (c.id.clone(), mo.id.clone(), les.id.clone()),
                    (mo.title.clone(), les.title.clone(), modality.to_string()),
                );
            }
        }
    }

    if let Some(a) = &analysis {
        for ac in &a.courses {
            if let Some(u) = &ac.udc_assignment {
                course_udc_map.entry(ac.course_id.clone()).or_insert_with(|| u.code.clone());
                if course_udc_map.get(&ac.course_id).is_some_and(String::is_empty) {
                    course_udc_map.insert(ac.course_id.clone(), u.code.clone());
                }
            }
            course_level_map.insert(
                ac.course_id.clone(),
                ac.cefr_level.clone().or_else(|| ac.inferred_level.clone()),
            );
        }
    }

    // 1. Lessons: use persisted `LibraryAnalysis.lesson_situations` (respecting user/native edits!).
    let mut total_mapped_lessons = 0usize;
    let persisted = analysis
        .as_ref()
        .map(|a| a.lesson_situations.as_slice())
        .unwrap_or(&[]);

    if !persisted.is_empty() {
        for entry in persisted {
            let udc = course_udc_map.get(&entry.course_id).map(String::as_str).unwrap_or("");
            if !include_udc_religion && is_religion_udc(udc) {
                continue;
            }
            let lvl = entry
                .level
                .as_deref()
                .or_else(|| course_level_map.get(&entry.course_id).and_then(|o| o.as_deref()));
            if !level_matches_filter(lvl, level_filter) || entry.places.is_empty() {
                continue;
            }
            let Some((mod_title, les_title, modality)) =
                lesson_info_map.get(&(entry.course_id.clone(), entry.module_id.clone(), entry.lesson_id.clone()))
            else {
                continue;
            };
            if crate::analysis::is_non_pedagogical_wrapper(mod_title, les_title) {
                continue;
            }
            total_mapped_lessons += 1;
            let c_title = course_title_map
                .get(&entry.course_id)
                .cloned()
                .unwrap_or_else(|| entry.course_id.clone());

            for aff in &entry.places {
                let Some(&si) = idx_by_place.get(&aff.place_id) else {
                    continue;
                };
                let also_in_places: Vec<String> = entry
                    .places
                    .iter()
                    .filter(|o| o.place_id != aff.place_id)
                    .map(|o| o.place_id.clone())
                    .collect();
                summaries[si].lessons.push(SituationalLessonHit {
                    course_id: entry.course_id.clone(),
                    course_title: c_title.clone(),
                    module_id: entry.module_id.clone(),
                    lesson_id: entry.lesson_id.clone(),
                    lesson_title: les_title.clone(),
                    primary_modality: modality.clone(),
                    level: lvl.map(str::to_string),
                    score: aff.score,
                    matched_cues: aff.matched_cues.clone(),
                    also_in_places,
                });
            }
        }
    } else if let Some(tc) = &text_cache {
        for l in &tc.lessons {
            let udc = course_udc_map.get(&l.course_id).map(String::as_str).unwrap_or("");
            if !include_udc_religion && is_religion_udc(udc) {
                continue;
            }
            let lvl = course_level_map.get(&l.course_id).and_then(|o| o.as_deref());
            if !level_matches_filter(lvl, level_filter) {
                continue;
            }
            let affs = infer_place_affinities_with_matcher(&format!("{}\n{}", l.headline_text, l.text), udc, &matcher, 5);
            if affs.is_empty() {
                continue;
            }
            let (mod_title, les_title, modality) = lesson_info_map
                .get(&(l.course_id.clone(), l.module_id.clone(), l.lesson_id.clone()))
                .cloned()
                .unwrap_or_else(|| (String::new(), l.lesson_id.clone(), "reading".to_string()));
            if crate::analysis::is_non_pedagogical_wrapper(&mod_title, &les_title) {
                continue;
            }
            total_mapped_lessons += 1;
            let c_title = course_title_map
                .get(&l.course_id)
                .cloned()
                .unwrap_or_else(|| l.course_id.clone());
            for aff in &affs {
                if let Some(&si) = idx_by_place.get(&aff.place_id) {
                    let also_in_places: Vec<String> = affs
                        .iter()
                        .filter(|o| o.place_id != aff.place_id)
                        .map(|o| o.place_id.clone())
                        .collect();
                    summaries[si].lessons.push(SituationalLessonHit {
                        course_id: l.course_id.clone(),
                        course_title: c_title.clone(),
                        module_id: l.module_id.clone(),
                        lesson_id: l.lesson_id.clone(),
                        lesson_title: les_title.clone(),
                        primary_modality: modality.clone(),
                        level: lvl.map(str::to_string),
                        score: aff.score,
                        matched_cues: aff.matched_cues.clone(),
                        also_in_places,
                    });
                }
            }
        }
    }

    // 2. Timestamped `.vtt` audio & video clips directly scored for situational relevance.
    let mut total_mapped_clips = 0usize;
    if let Some(tc) = &text_cache {
        for l in &tc.lessons {
            let udc = course_udc_map.get(&l.course_id).map(String::as_str).unwrap_or("");
            if !include_udc_religion && is_religion_udc(udc) {
                continue;
            }
            let lvl = course_level_map.get(&l.course_id).and_then(|o| o.as_deref());
            if !level_matches_filter(lvl, level_filter) {
                continue;
            }
            let c_title = course_title_map
                .get(&l.course_id)
                .cloned()
                .unwrap_or_else(|| l.course_id.clone());
            let (mod_title, les_title) = lesson_info_map
                .get(&(l.course_id.clone(), l.module_id.clone(), l.lesson_id.clone()))
                .map(|(m, t, _)| (m.as_str(), t.clone()))
                .unwrap_or(("", l.lesson_id.clone()));
            if crate::analysis::is_non_pedagogical_wrapper(mod_title, &les_title) {
                continue;
            }

            for clip in &l.clips {
                let Some(text) = clip.text.as_deref() else {
                    continue;
                };
                if crate::analysis::is_course_chatter_sentence(text) {
                    continue;
                }
                // Score strictly on clip text (not course UDC) so clips only land in true matching places!
                let affs = infer_place_affinities_with_matcher(text, "", &matcher, 4);
                if affs.is_empty() {
                    continue;
                }
                total_mapped_clips += 1;
                let media_kind = if is_audio_path(&clip.asset) {
                    "audio"
                } else {
                    "video"
                };
                for aff in &affs {
                    if let Some(&si) = idx_by_place.get(&aff.place_id) {
                        if summaries[si].clips.len() >= 18 {
                            continue;
                        }
                        let also_in_places: Vec<String> = affs
                            .iter()
                            .filter(|o| o.place_id != aff.place_id)
                            .map(|o| o.place_id.clone())
                            .collect();
                        summaries[si].clips.push(SituationalClipHit {
                            course_id: l.course_id.clone(),
                            course_title: c_title.clone(),
                            module_id: l.module_id.clone(),
                            lesson_id: l.lesson_id.clone(),
                            lesson_title: les_title.clone(),
                            media_kind: media_kind.to_string(),
                            start_sec: clip.start,
                            end_sec: clip.end,
                            snippet: text.chars().take(180).collect(),
                            level: lvl.map(str::to_string),
                            score: aff.score,
                            also_in_places,
                        });
                    }
                }
            }
        }
    }

    for s in &mut summaries {
        s.lessons.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.lesson_title.cmp(&b.lesson_title)));
        s.lessons.truncate(24);
        s.clips.sort_by_key(|a| std::cmp::Reverse(a.score));
        s.clips.truncate(16);
        s.total_items = s.lessons.len() + s.clips.len();
    }

    SituationalAtlasSnapshot {
        level_filter: level_filter.map(str::to_string),
        total_mapped_lessons,
        total_mapped_clips,
        places: summaries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_payment_maps_to_all_transactional_places_and_not_picnic_or_apartment() {
        let cat = SituationCatalog::builtin_seed();
        let affs = infer_place_affinities(
            "Kann ich bar oder mit Karte bezahlen? Was kostet das Geld?",
            "811.112.2",
            &cat,
            8,
        );
        let ids: Vec<&str> = affs.iter().map(|a| a.place_id.as_str()).collect();
        for expected in ["grocery_store", "convenience_store", "market", "restaurant"] {
            assert!(ids.contains(&expected), "expected {expected} in {:?}", ids);
        }
        for excluded in ["picnic", "park", "apartment", "library", "studio"] {
            assert!(!ids.contains(&excluded), "did not expect {excluded} in {:?}", ids);
        }
    }

    #[test]
    fn food_items_map_across_grocery_market_restaurant_and_picnic() {
        let cat = SituationCatalog::builtin_seed();
        let affs = infer_place_affinities("Frisches Brot, Käse, Obst und Wasser im Korb", "", &cat, 8);
        let ids: Vec<&str> = affs.iter().map(|a| a.place_id.as_str()).collect();
        for expected in ["grocery_store", "market", "picnic"] {
            assert!(ids.contains(&expected), "expected {expected} in {:?}", ids);
        }
    }

    #[test]
    fn picnic_blanket_in_park_ranks_picnic_and_park_at_top() {
        let cat = SituationCatalog::builtin_seed();
        let affs = infer_place_affinities("Picknick auf der Wiese im Park mit Decke und Obst", "", &cat, 6);
        let top2: Vec<&str> = affs.iter().take(2).map(|a| a.place_id.as_str()).collect();
        assert!(top2.contains(&"picnic"), "expected picnic in top 2, got {:?}", affs);
        assert!(top2.contains(&"park"), "expected park in top 2, got {:?}", affs);
    }

    #[test]
    fn studio_apartment_and_library_cues_route_accurately() {
        let cat = SituationCatalog::builtin_seed();
        let studio = infer_place_affinities("Adjust camera aperture, lighting, and Blender mesh", "791", &cat, 4);
        assert_eq!(studio[0].place_id, "studio");

        let home = infer_place_affinities("Die neue Wohnung hat eine helle Küche und ein Sofa", "", &cat, 4);
        assert_eq!(home[0].place_id, "apartment");

        let lib = infer_place_affinities("Read chapter three of the grammar book in the library", "", &cat, 4);
        assert_eq!(lib[0].place_id, "library");
    }

    #[test]
    fn situation_matcher_matches_infer_place_affinities_exactly() {
        let cat = SituationCatalog::builtin_seed();
        let matcher = SituationMatcher::new(&cat);
        let samples = [
            ("Kann ich bar oder mit Karte bezahlen? Was kostet das Geld?", "811.112.2", 8),
            ("Frisches Brötchen, Käse, Obst und Wasser im Supermarkt", "", 8),
            ("Picknick auf der Wiese im Park mit Decke und Obst", "", 6),
            ("Adjust camera aperture, lighting, and Blender mesh", "791", 4),
            ("Die neue Wohnung hat eine helle Küche und ein Sofa", "", 4),
            ("Read chapter three of the grammar book in the library", "", 4),
            ("スーパーマーケットでお金を払います", "811.521", 6),
            ("", "641", 5),
            ("   ", "", 5),
        ];
        for (text, udc, max_places) in samples {
            let expected = infer_place_affinities(text, udc, &cat, max_places);
            let actual = infer_place_affinities_with_matcher(text, udc, &matcher, max_places);
            assert_eq!(actual, expected, "mismatch for text={text:?} udc={udc:?}");
        }
    }
}
