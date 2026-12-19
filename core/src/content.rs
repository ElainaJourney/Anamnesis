//! `content.rs` — Platform-agnostic learning content model (Phase 1: exercise envelope).
//!
//! This is the code side of `docs/CONTENT_MODEL.md`. It intentionally models the *leaf*
//! exercise shape first: `kind` + stimulus + payload + grading, with provenance. The
//! composite `activity.*` scene graph, content/concept graphs, and adaptation layer come
//! in later phases — this module is where their leaves plug in.
//!
//! Design rules (see the doc):
//!   - `kind` is a `String`, never an enum — unknown kinds must round-trip unchanged so an
//!     older client can preserve newer content and degrade gracefully.
//!   - grading carries its *source* (auto / self / assistant / instructor / peer).
//!   - stimulus (text/audio/image/video/clip) is separate from `kind`, so "listen and type"
//!     is `text.short` with an audio stimulus, not a new kind.

use serde::{Deserialize, Serialize};

/// Leaf exercise kinds (one response shape each).
pub const LEAF_KINDS: &[&str] = &[
    // selection
    "choice.single",
    "choice.multiple",
    "grid.select",
    "hotspot",
    // text
    "text.short",
    "text.long",
    "numeric",
    "expression",
    "table.input",
    // cloze
    "cloze",
    // ordering
    "order.items",
    "order.tokens",
    "order.graphic",
    // matching
    "match.pairs",
    "categorize",
    // placement
    "drag.place",
    "mark.words",
    // speech
    "speak.repeat",
    "speak.free",
    // media
    "media.listen",
    "media.watch",
    // cards
    "card.flashcard",
    "card.cloze",
    "card.occlusion",
    // interactive
    "slider",
    "graph.plot",
    "simulation",
    "construct",
    // open
    "upload.file",
    "peer.review",
    "essay.rubric",
    // game
    "trace",
    "crossword",
    "wordsearch",
    "memory",
    "sort.paragraphs",
    "image.sequence",
    // non-graded
    "context",
    "poll",
];

/// Composite kinds (contain other nodes; added in a later phase, listed here for `is_known_kind`).
pub const COMPOSITE_KINDS: &[&str] = &[
    "activity.story",
    "activity.dialogue",
    "activity.quest",
    "activity.roleplay",
    "activity.lab",
];

/// True when `kind` is a leaf or composite kind we know about.
pub fn is_known_kind(kind: &str) -> bool {
    LEAF_KINDS.contains(&kind) || COMPOSITE_KINDS.contains(&kind)
}

/// Map a platform / standards / historical name onto a canonical kind.
///
/// Unknown names are returned unchanged: normalisation is best-effort and must never turn
/// an unknown kind into a wrong one (the client falls back on unknown, it doesn't guess).
pub fn normalize_kind(raw: &str) -> String {
    let k = raw.trim().to_ascii_lowercase();
    let canonical = match k.as_str() {
        // selection
        "radio" | "multiple_choice" | "mc" | "true_false" | "truefalse" => "choice.single",
        "checkbox" | "multiple_select" | "multiselect" => "choice.multiple",
        "grid_radio" | "grid_checkbox" => "grid.select",
        // text
        "textentry" | "shortanswer" | "word_enter" | "sentence_enter" | "dictation" => "text.short",
        "extendedtext" | "longanswer" | "essay" => "text.long",
        "input_table" => "table.input",
        "formula" => "expression",
        // cloze
        "gapmatch" | "fill_in_the_blanks" | "fillintheblanks" | "drag_the_words" => "cloze",
        // ordering
        "orderinteraction" | "sequence" | "puzzle" => "order.items",
        "wordbank" | "tap_the_words" | "reorder" => "order.tokens",
        // matching
        "matchinteraction" | "match_media" | "match_text" | "pairing" => "match.pairs",
        "associateinteraction" | "sort" => "categorize",
        // placement
        "drag_and_drop" | "dropzone" => "drag.place",
        "hottext" | "mark_the_words" | "highlight" => "mark.words",
        // speech
        "speak" | "pronunciation" => "speak.repeat",
        // cards
        "flashcard" => "card.flashcard",
        // interactive
        "sliderinteraction" => "slider",
        "drawinginteraction" => "construct",
        "uploadinteraction" | "file_upload" => "upload.file",
        // non-graded
        "context" | "information" | "instruction" => "context",
        _ => return raw.to_string(),
    };
    canonical.to_string()
}

/// Where a grade comes from. `instructor` covers a course author or a trusted TA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grading {
    #[default]
    Auto,
    #[serde(rename = "self")]
    SelfGraded,
    Assistant,
    Instructor,
    Peer,
}

/// Attribution of a grade: source + role + actor, so every grade is auditable.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Grader {
    pub source: Grading,
    /// "author" | "ta" | … (instructor grading). Expandable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// A sub-range of an asset (e.g. one sentence of a podcast), plus its transcript text.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MediaClip {
    pub asset: String,
    #[serde(default)]
    pub start: f64,
    #[serde(default)]
    pub end: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// The stimulus of an exercise, kept separate from `kind` (modality is not the response shape).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Stimulus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<MediaClip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<MediaClip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<MediaClip>,
}

/// Source attribution + identity of a content item (for adaptation packs).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContentSource {
    #[serde(default)]
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// A leaf exercise (a single response shape). `payload`/`answer` are deliberately
/// `serde_json::Value` so each kind can evolve its own schema without touching this envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Exercise {
    pub id: String,
    /// Canonical kind (or an unknown name preserved verbatim).
    pub kind: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stimulus: Option<Stimulus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<serde_json::Value>,
    #[serde(default)]
    pub grading: Grading,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grader: Option<Grader>,
    #[serde(default)]
    pub concepts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default)]
    pub media: Vec<MediaClip>,
    #[serde(default)]
    pub source: ContentSource,
    /// Provenance: "native" | "user" | "tier1" | "tier2" | "tier3".
    #[serde(default)]
    pub origin: String,
}

fn default_version() -> u32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grading_round_trips_all_sources() {
        for (json, expected) in [
            (r#""auto""#, Grading::Auto),
            (r#""self""#, Grading::SelfGraded),
            (r#""assistant""#, Grading::Assistant),
            (r#""instructor""#, Grading::Instructor),
            (r#""peer""#, Grading::Peer),
        ] {
            let g: Grading = serde_json::from_str(json).unwrap();
            assert_eq!(g, expected);
            assert_eq!(serde_json::to_string(&g).unwrap(), json);
        }
    }

    #[test]
    fn normalize_kind_maps_platform_and_standards_names() {
        assert_eq!(normalize_kind("radio"), "choice.single");
        assert_eq!(normalize_kind("TRUE_FALSE"), "choice.single");
        assert_eq!(normalize_kind("checkbox"), "choice.multiple");
        assert_eq!(normalize_kind("textEntry"), "text.short");
        assert_eq!(normalize_kind("word_enter"), "text.short");
        assert_eq!(normalize_kind("highlight"), "mark.words");
        assert_eq!(normalize_kind("gapMatch"), "cloze");
        assert_eq!(normalize_kind("match_media"), "match.pairs");
        assert_eq!(normalize_kind("input_table"), "table.input");
        assert_eq!(normalize_kind("reorder"), "order.tokens");
        assert_eq!(normalize_kind("orderInteraction"), "order.items");
        // already-canonical and unknown names pass through unchanged
        assert_eq!(normalize_kind("choice.single"), "choice.single");
        assert_eq!(normalize_kind("activity.quest"), "activity.quest");
        assert_eq!(normalize_kind("custom.future.kind"), "custom.future.kind");
    }

    #[test]
    fn unknown_kind_round_trips_without_loss() {
        let json = r#"{
            "id": "ex-1",
            "kind": "custom.future.kind",
            "payload": { "magic": 42 },
            "grading": "assistant",
            "grader": { "source": "instructor", "role": "ta", "actorId": "u-7" }
        }"#;
        let ex: Exercise = serde_json::from_str(json).unwrap();
        assert_eq!(ex.kind, "custom.future.kind");
        assert!(!is_known_kind(&ex.kind));
        assert_eq!(ex.grading, Grading::Assistant);
        assert_eq!(ex.grader.as_ref().unwrap().role.as_deref(), Some("ta"));
        // payload and grader survive a round-trip
        let back: serde_json::Value = serde_json::to_value(&ex).unwrap();
        assert_eq!(back["payload"]["magic"], 42);
        assert_eq!(back["grader"]["actorId"], "u-7");
    }

    #[test]
    fn stimulus_is_separate_from_kind() {
        let ex: Exercise = serde_json::from_str(
            r#"{"id":"e","kind":"text.short","stimulus":{"audio":{"asset":"a.mp3","start":1.0,"end":2.0}}}"#,
        )
        .unwrap();
        assert_eq!(ex.kind, "text.short");
        let clip = ex.stimulus.unwrap().audio.unwrap();
        assert_eq!(clip.asset, "a.mp3");
        assert_eq!(clip.start, 1.0);
    }
}
