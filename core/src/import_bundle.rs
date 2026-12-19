//! `import_bundle.rs` — The adapter output contract (Phase 2).
//!
//! Every platform adapter emits **one** normalised JSON bundle; `core` validates it and,
//! in a later phase, writes it into the archive. Clients never know which platform a
//! bundle came from. See `docs/ADAPTER_CONTRACT.md`.
//!
//! Rules:
//!   - Adapters extract and describe; they do **not** download — they declare a
//!     `resolver` + `url` per media item (see `docs/CONTENT_MODEL.md` §7).
//!   - Exercise kinds use `content::Exercise` and are normalised through `normalize_kind`.
//!   - `validate()` checks structure and reference integrity so a bad adapter can't write
//!     broken content.

use crate::content::{normalize_kind, Activity, Exercise};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const IMPORT_BUNDLE_SCHEMA_VERSION: u32 = 1;

/// A normalised, platform-agnostic bundle of content produced by one adapter run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportBundle {
    pub schema_version: u32,
    pub source: ImportSource,
    #[serde(default)]
    pub concepts: Vec<ImportConcept>,
    /// Ordered learning paths / units / sections. `items` are ordered item ids.
    #[serde(default)]
    pub collections: Vec<ImportCollection>,
    /// Atomic content: lessons, notes, or activities.
    #[serde(default)]
    pub items: Vec<ImportItem>,
    #[serde(default)]
    pub exercises: Vec<Exercise>,
    #[serde(default)]
    pub media: Vec<ImportMedia>,
}

/// Where a bundle came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportSource {
    pub platform: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

/// A concept discovered while importing (used to seed the concept graph).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportConcept {
    pub id: String,
    #[serde(default)]
    pub label: String,
}

/// An ordered collection of items (a course, path, unit, or section).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportCollection {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// Ordered item ids.
    #[serde(default)]
    pub items: Vec<String>,
}

/// One atomic content item.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportItem {
    pub id: String,
    /// `lesson` | `note` | `activity`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Markdown body for `lesson` / `note`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Media ids (ordered).
    #[serde(default)]
    pub media: Vec<String>,
    /// Exercise ids (ordered).
    #[serde(default)]
    pub exercises: Vec<String>,
    /// Present when `kind == "activity"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
}

/// A media item the adapter found but did not download.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ImportMedia {
    pub id: String,
    /// `video` | `audio` | `image` | `pdf`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<String>,
    /// Resolver hint (`direct` | `wistia` | `hls` | `youtube` | `drive` | `platform-api`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolver: Option<String>,
    /// The locator the resolver acts on.
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<crate::content::MediaClip>,
}

impl ImportBundle {
    /// Normalise alias names onto canonical kinds (mutates exercise kinds in place).
    pub fn normalize(&mut self) {
        for ex in &mut self.exercises {
            ex.kind = normalize_kind(&ex.kind);
        }
    }

    /// Check structural integrity and reference consistency.
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != IMPORT_BUNDLE_SCHEMA_VERSION {
            return Err(format!(
                "unsupported import bundle schema {} (expected {})",
                self.schema_version, IMPORT_BUNDLE_SCHEMA_VERSION
            ));
        }
        if self.source.platform.trim().is_empty() {
            return Err("import bundle source.platform is required".to_string());
        }

        let ids = |xs: &[&str]| -> Result<HashSet<String>, String> {
            let mut set = HashSet::with_capacity(xs.len());
            for &x in xs {
                if !set.insert(x.to_string()) {
                    return Err(format!("duplicate id: {x}"));
                }
            }
            Ok(set)
        };
        let item_ids = ids(&self.items.iter().map(|i| i.id.as_str()).collect::<Vec<_>>())?;
        let exercise_ids = ids(
            &self
                .exercises
                .iter()
                .map(|e| e.id.as_str())
                .collect::<Vec<_>>(),
        )?;
        let media_ids = ids(
            &self.media.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        )?;
        ids(
            &self
                .collections
                .iter()
                .map(|c| c.id.as_str())
                .collect::<Vec<_>>(),
        )?;

        for c in &self.collections {
            for item in &c.items {
                if !item_ids.contains(item.as_str()) {
                    return Err(format!("collection {} references unknown item {item}", c.id));
                }
            }
        }
        for item in &self.items {
            if item.id.trim().is_empty() {
                return Err("item id must not be empty".to_string());
            }
            match item.kind.as_str() {
                "activity" => {
                    if item.activity.is_none() {
                        return Err(format!("activity item {} has no activity", item.id));
                    }
                }
                "lesson" | "note" => {}
                _ => return Err(format!("item {} has unknown kind {}", item.id, item.kind)),
            }
            for m in &item.media {
                if !media_ids.contains(m.as_str()) {
                    return Err(format!("item {} references unknown media {m}", item.id));
                }
            }
            for e in &item.exercises {
                if !exercise_ids.contains(e.as_str()) {
                    return Err(format!("item {} references unknown exercise {e}", item.id));
                }
            }
        }
        for exercise in &self.exercises {
            exercise.validate()?;
        }
        for item in &self.items {
            if let Some(activity) = &item.activity {
                activity.validate()?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_bundle() -> ImportBundle {
        ImportBundle {
            schema_version: IMPORT_BUNDLE_SCHEMA_VERSION,
            source: ImportSource {
                platform: "thinkific".to_string(),
                url: Some("https://school.com/courses/x".to_string()),
                fetched_at: None,
                content_hash: None,
            },
            concepts: vec![ImportConcept {
                id: "de:grammar:gender".to_string(),
                label: "Noun Gender".to_string(),
            }],
            collections: vec![ImportCollection {
                id: "c1".to_string(),
                title: "German A1".to_string(),
                level: Some("A1".to_string()),
                items: vec!["lesson-1".to_string()],
            }],
            items: vec![ImportItem {
                id: "lesson-1".to_string(),
                kind: "lesson".to_string(),
                title: Some("Noun gender".to_string()),
                body: Some("Nouns have gender.".to_string()),
                media: vec!["m1".to_string()],
                exercises: vec!["ex-1".to_string()],
                activity: None,
            }],
            exercises: vec![serde_json::from_value(serde_json::json!({
                "id": "ex-1",
                "kind": "radio"
            }))
            .unwrap()],
            media: vec![ImportMedia {
                id: "m1".to_string(),
                kind: "video".to_string(),
                asset: Some("video.mp4".to_string()),
                resolver: Some("wistia".to_string()),
                url: "https://fast.wistia.com/…".to_string(),
                clip: None,
            }],
        }
    }

    #[test]
    fn bundle_round_trips_and_validates() {
        let bundle = sample_bundle();
        bundle.validate().unwrap();
        let json = serde_json::to_string(&bundle).unwrap();
        let back: ImportBundle = serde_json::from_str(&json).unwrap();
        assert_eq!(back, bundle);
    }

    #[test]
    fn validate_rejects_dangling_media_and_exercise_refs() {
        let mut bundle = sample_bundle();
        bundle.items[0].media = vec!["missing-media".to_string()];
        assert!(bundle.validate().is_err());

        let mut bundle = sample_bundle();
        bundle.items[0].exercises = vec!["missing-exercise".to_string()];
        assert!(bundle.validate().is_err());
    }

    #[test]
    fn validate_rejects_unknown_schema_version() {
        let mut bundle = sample_bundle();
        bundle.schema_version = 99;
        assert!(bundle.validate().unwrap_err().contains("unsupported import bundle schema"));
    }

    #[test]
    fn normalize_maps_aliases() {
        let mut bundle = sample_bundle();
        bundle.normalize();
        assert_eq!(bundle.exercises[0].kind, "choice.single");
    }
}
