//! `content.rs` — Platform-agnostic learning content model (Phase 1: exercise envelope).
//!
//! This is the code side of `docs/CONTENT_MODEL.md`. It models the *leaf* exercise shape
//! (`kind` + stimulus + payload + grading, with provenance) and the composite `activity.*`
//! scene graph + per-learner session. The content/concept graphs and adaptation layer come
//! in later phases — this module is where their leaves plug in.
//!
//! Design rules (see the doc):
//!   - `kind` is a `String`, never an enum — unknown kinds must round-trip unchanged so an
//!     older client can preserve newer content and degrade gracefully.
//!   - grading carries its *source* (key / self / assistant / instructor / peer).
//!   - stimulus (text/audio/image/video/clip) is separate from `kind`, so "listen and type"
//!     is `text.short` with an audio stimulus, not a new kind.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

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
    "speak.prosody",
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
    "activity.prosody",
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
        "radio" | "multiple_choice" | "mc" | "true_false" | "truefalse" | "word_options" => {
            "choice.single"
        }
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
        "intonation" | "prosody" | "melody" | "pitch_curve" | "pitch-curve" => "speak.prosody",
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
    Key,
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
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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

/// A single step inside a composite `activity.*`.
///
/// Scenes form a directed story graph: `narration` (text + `next`), `choice` (learner picks a
/// reply that points to the next scene), `beat` (free-typed/spoken dialogue turn with semantic
/// `anchors` and optional `button` fallback hints), `exercise` (embeds any leaf `Exercise`),
/// and `end`. Conditional routing (`condition`) is reserved but not evaluated yet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Scene {
    Narration {
        id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    Choice {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prompt: Option<String>,
        choices: Vec<SceneChoice>,
    },
    Beat {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speaker: Option<String>,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audio: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        anchors: Vec<BeatAnchor>,
        /// Optional linear transition when a beat needs no learner reply.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    Exercise {
        id: String,
        exercise: Box<Exercise>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        next: Option<String>,
    },
    End { id: String },
}

/// An intent-based transition out of a `Scene::Beat` for free-typed/spoken dialogue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BeatAnchor {
    pub next: String,
    /// Author's description of the learner move that triggers this transition (used by Tier 2 embeddings & Tier 3 GM railroading).
    #[serde(default)]
    pub intent: String,
    /// Example free-typed/spoken utterances matching this anchor.
    #[serde(default)]
    pub examples: Vec<String>,
    /// Optional 1-click button / hint text for zero-model mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub button: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

/// One option in a `choice` scene.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SceneChoice {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Optional flag-expression gate (future: quest state). Not evaluated yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

/// Who/where an activity takes place (presentation-agnostic; 2D renders it, VR lives it).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActivitySetting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default)]
    pub cast: Vec<ActivityCast>,
}

/// A character in an activity's setting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActivityCast {
    pub id: String,
    pub name: String,
}

/// How a composite activity is considered "complete".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(tag = "mode", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Completion {
    #[default]
    All,
    MinPercent { min_percent: u8 },
}

/// A composite activity (story / dialogue / quest / roleplay / lab).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: String,
    /// `activity.story` | `activity.dialogue` | `activity.quest` | `activity.roleplay` | `activity.lab`.
    pub kind: String,
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting: Option<ActivitySetting>,
    #[serde(default)]
    pub scenes: Vec<Scene>,
    #[serde(default)]
    pub completion: Completion,
    #[serde(default)]
    pub concepts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    #[serde(default)]
    pub source: ContentSource,
    #[serde(default)]
    pub origin: String,
}

/// Per-learner resumable cursor for one activity (quest state lives here, not in content).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ActivitySession {
    pub activity_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_scene: Option<String>,
    #[serde(default)]
    pub flags: std::collections::HashMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl Exercise {
    /// Check structural invariants. Unknown kinds are allowed and kept verbatim.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("exercise id must not be empty".to_string());
        }
        if self.kind.trim().is_empty() {
            return Err(format!("exercise {} has an empty kind", self.id));
        }
        // Instructor grading must be attributable to a real instructor/TA.
        if self.grading == Grading::Instructor {
            match &self.grader {
                None => {
                    return Err(format!(
                        "exercise {}: instructor grading requires a grader",
                        self.id
                    ))
                }
                Some(g) => {
                    if g.source != Grading::Instructor {
                        return Err(format!(
                            "exercise {}: instructor grading but grader.source is not instructor",
                            self.id
                        ));
                    }
                    if g.role.is_none() {
                        return Err(format!(
                            "exercise {}: instructor grader is missing a role",
                            self.id
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

impl Activity {
    /// Validate the scene graph: unique scene ids, resolvable `next`/choice targets,
    /// and that embedded exercises validate.
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("activity id must not be empty".to_string());
        }
        if self.kind.trim().is_empty() {
            return Err(format!("activity {} has an empty kind", self.id));
        }
        if self.scenes.is_empty() {
            return Err(format!("activity {} has no scenes", self.id));
        }
        if let Completion::MinPercent { min_percent } = self.completion {
            if min_percent > 100 {
                return Err(format!(
                    "activity {} has minPercent {} > 100",
                    self.id, min_percent
                ));
            }
        }

        fn scene_id(s: &Scene) -> &str {
            match s {
                Scene::Narration { id, .. }
                | Scene::Choice { id, .. }
                | Scene::Beat { id, .. }
                | Scene::Exercise { id, .. }
                | Scene::End { id } => id,
            }
        }
        let mut ids: HashSet<&str> = HashSet::new();
        for s in &self.scenes {
            let id = scene_id(s);
            if id.trim().is_empty() {
                return Err(format!("activity {} has a scene with an empty id", self.id));
            }
            if !ids.insert(id) {
                return Err(format!(
                    "activity {} has duplicate scene id {id}",
                    self.id
                ));
            }
        }

        for s in &self.scenes {
            if let Scene::Choice { id, choices, .. } = s {
                if choices.is_empty() {
                    return Err(format!(
                        "activity {} choice scene {id} has no choices",
                        self.id
                    ));
                }
            }
            if let Scene::Beat {
                id, anchors, next, ..
            } = s
            {
                if anchors.is_empty() && next.as_deref().unwrap_or("").trim().is_empty() {
                    return Err(format!(
                        "activity {} beat scene {id} has no anchors or next target",
                        self.id
                    ));
                }
                for a in anchors {
                    if a.next.trim().is_empty() {
                        return Err(format!(
                            "activity {} beat scene {id} has an anchor with an empty next target",
                            self.id
                        ));
                    }
                }
            }
            let targets: Vec<&str> = match s {
                Scene::Narration { next, .. } => next.iter().map(String::as_str).collect(),
                Scene::Choice { choices, .. } => {
                    choices.iter().filter_map(|c| c.next.as_deref()).collect()
                }
                Scene::Beat { anchors, next, .. } => anchors
                    .iter()
                    .map(|a| a.next.as_str())
                    .chain(next.iter().map(String::as_str))
                    .collect(),
                Scene::Exercise { next, .. } => next.iter().map(String::as_str).collect(),
                Scene::End { .. } => Vec::new(),
            };
            for target in targets {
                if !ids.contains(target) {
                    return Err(format!(
                        "activity {} references unknown scene {target}",
                        self.id
                    ));
                }
            }
            if let Scene::Exercise { exercise, .. } = s {
                exercise.validate()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grading_round_trips_all_sources() {
        for (json, expected) in [
            (r#""key""#, Grading::Key),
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
        assert_eq!(normalize_kind("word_options"), "choice.single");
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

    #[test]
    fn quest_scene_graph_round_trips() {
        let json = r#"{
            "id": "de:a1:quest-market",
            "kind": "activity.quest",
            "goal": "Buy bread",
            "setting": { "place": "market", "cast": [{ "id": "baker", "name": "Frau Weber" }] },
            "scenes": [
                { "kind": "narration", "id": "s1", "text": "You see the bakery", "next": "s2" },
                { "kind": "choice", "id": "s2", "prompt": "Greet?", "choices": [
                    { "text": "Guten Tag!", "next": "s3" },
                    { "text": "Tschüss!", "next": "end" }
                ] },
                { "kind": "exercise", "id": "s3", "exercise": { "id": "ex1", "kind": "text.short" }, "next": "end" },
                { "kind": "end", "id": "end" }
            ],
            "completion": { "mode": "all" }
        }"#;
        let activity: Activity = serde_json::from_str(json).unwrap();
        assert_eq!(activity.kind, "activity.quest");
        assert_eq!(activity.scenes.len(), 4);
        assert!(matches!(&activity.scenes[0], Scene::Narration { .. }));
        assert!(matches!(&activity.scenes[1], Scene::Choice { .. }));
        assert!(matches!(&activity.scenes[2], Scene::Exercise { .. }));
        assert!(matches!(&activity.scenes[3], Scene::End { .. }));
        assert_eq!(activity.completion, Completion::All);
        assert_eq!(activity.setting.unwrap().cast[0].name, "Frau Weber");
    }

    #[test]
    fn session_flags_round_trip() {
        let json = r#"{
            "activityId": "de:a1:quest-market",
            "currentScene": "s2",
            "flags": { "hasBread": false, "coins": 3 }
        }"#;
        let session: ActivitySession = serde_json::from_str(json).unwrap();
        assert_eq!(session.current_scene.as_deref(), Some("s2"));
        assert_eq!(session.flags["coins"], 3);
    }

    #[test]
    fn exercise_validate_rejects_empty_id_and_instructor_without_grader() {
        let empty_id: Exercise = serde_json::from_str(r#"{"id":"","kind":"text.short"}"#).unwrap();
        assert!(empty_id.validate().unwrap_err().contains("id must not be empty"));

        let no_grader: Exercise =
            serde_json::from_str(r#"{"id":"e","kind":"text.long","grading":"instructor"}"#).unwrap();
        assert!(no_grader
            .validate()
            .unwrap_err()
            .contains("instructor grading requires a grader"));

        let wrong_source: Exercise = serde_json::from_str(
            r#"{"id":"e","kind":"text.long","grading":"instructor","grader":{"source":"key"}}"#,
        )
        .unwrap();
        assert!(wrong_source
            .validate()
            .unwrap_err()
            .contains("grader.source is not instructor"));
    }

    #[test]
    fn activity_validate_rejects_duplicate_scenes_and_dangling_next() {
        let dangling: Activity = serde_json::from_str(
            r#"{"id":"a","kind":"activity.quest","scenes":[
                {"kind":"narration","id":"s1","text":"hi","next":"nope"}
            ]}"#,
        )
        .unwrap();
        assert!(dangling
            .validate()
            .unwrap_err()
            .contains("unknown scene"));

        let dup: Activity = serde_json::from_str(
            r#"{"id":"a","kind":"activity.quest","scenes":[
                {"kind":"narration","id":"s1","text":"hi"},
                {"kind":"end","id":"s1"}
            ]}"#,
        )
        .unwrap();
        assert!(dup.validate().unwrap_err().contains("duplicate scene id"));

        let empty_choice: Activity = serde_json::from_str(
            r#"{"id":"a","kind":"activity.dialogue","scenes":[
                {"kind":"choice","id":"s1","choices":[]}
            ]}"#,
        )
        .unwrap();
        assert!(empty_choice.validate().unwrap_err().contains("no choices"));

        let bad_pct: Activity = serde_json::from_str(
            r#"{"id":"a","kind":"activity.quest","scenes":[{"kind":"end","id":"s1"}],
                "completion":{"mode":"minPercent","minPercent":120}}"#,
        )
        .unwrap();
        assert!(bad_pct.validate().unwrap_err().contains("> 100"));
    }

    #[test]
    fn beat_scene_round_trips_and_validates_anchors() {
        let valid: Activity = serde_json::from_str(
            r#"{
                "id":"de:quest:bakery",
                "kind":"activity.quest",
                "scenes":[
                    {
                        "kind":"beat",
                        "id":"opening",
                        "speaker":"frau-weber",
                        "line":"Guten Morgen!",
                        "audio":"assets/audio/weber_opening.opus",
                        "anchors":[
                            {
                                "next":"end",
                                "intent":"Greet and ask for bread",
                                "examples":["Zwei Brötchen, bitte."],
                                "button":"Ich hätte gern Brötchen, bitte."
                            }
                        ]
                    },
                    {"kind":"end","id":"end"}
                ]
            }"#,
        )
        .unwrap();
        valid.validate().unwrap();
        let json = serde_json::to_string(&valid).unwrap();
        assert!(json.contains(r#""kind":"beat""#));
        let back: Activity = serde_json::from_str(&json).unwrap();
        assert_eq!(back, valid);

        let no_exit: Activity = serde_json::from_str(
            r#"{"id":"a","kind":"activity.quest","scenes":[
                {"kind":"beat","id":"b1","line":"Hi"}
            ]}"#,
        )
        .unwrap();
        assert!(no_exit
            .validate()
            .unwrap_err()
            .contains("no anchors or next target"));

        let dangling_anchor: Activity = serde_json::from_str(
            r#"{"id":"a","kind":"activity.quest","scenes":[
                {"kind":"beat","id":"b1","line":"Hi","anchors":[{"next":"missing","intent":"go"}]}
            ]}"#,
        )
        .unwrap();
        assert!(dangling_anchor
            .validate()
            .unwrap_err()
            .contains("unknown scene missing"));
    }

    #[test]
    fn prosody_leaf_and_activity_kinds_are_known_and_normalized() {
        assert!(is_known_kind("speak.prosody"));
        assert!(is_known_kind("activity.prosody"));
        assert_eq!(normalize_kind("intonation"), "speak.prosody");
        assert_eq!(normalize_kind("prosody"), "speak.prosody");
        assert_eq!(normalize_kind("melody"), "speak.prosody");
        assert_eq!(normalize_kind("pitch_curve"), "speak.prosody");
        assert_eq!(normalize_kind("pitch-curve"), "speak.prosody");

        let ex: Exercise = serde_json::from_str(
            r#"{
                "id":"de:prosody:stadt-vs-staat",
                "kind":"speak.prosody",
                "version":1,
                "stimulus":{"audio":{"asset":"audio/staat.opus","start":0.0,"end":1.4,"text":"Staat"}},
                "prompt":"Match the vowel length and falling melody.",
                "payload":{
                    "targetText":"Staat",
                    "language":"de",
                    "focus":"vowel_length",
                    "referenceCurve":{"hopMs":10,"f0Hz":[210.0,204.0,188.0],"energy":[0.4,0.9,0.3]}
                },
                "grading":"key",
                "grader":{"source":"key","version":"yin-dtw-1"}
            }"#,
        )
        .unwrap();
        ex.validate().unwrap();
        let ex_json = serde_json::to_string(&ex).unwrap();
        let ex_back: Exercise = serde_json::from_str(&ex_json).unwrap();
        assert_eq!(ex_back.kind, "speak.prosody");
        assert_eq!(ex_back.grading, Grading::Key);

        let act: Activity = serde_json::from_str(
            r#"{
                "id":"de:lab:intonation-1",
                "kind":"activity.prosody",
                "scenes":[
                    {
                        "kind":"exercise",
                        "id":"s1",
                        "exercise":{
                            "id":"de:prosody:stadt-vs-staat",
                            "kind":"speak.prosody",
                            "version":1,
                            "prompt":"Match the vowel length and falling melody.",
                            "grading":"key"
                        },
                        "next":"end"
                    },
                    {"kind":"end","id":"end"}
                ]
            }"#,
        )
        .unwrap();
        act.validate().unwrap();
        let act_json = serde_json::to_string(&act).unwrap();
        let act_back: Activity = serde_json::from_str(&act_json).unwrap();
        assert_eq!(act_back.kind, "activity.prosody");
    }
}
