//! `loci.rs` — Human-authored *Loci* World Vault reader (`world/loci/*.md`).
//!
//! Reads Obsidian-compatible Markdown + YAML frontmatter files from:
//!   - `world/loci/characters/*.md`
//!   - `world/loci/locations/*.md`
//!   - `world/loci/story-beats/*.md`
//!   (and falls back to `world/loci/_templates/*.md` marked `is_template: true`
//!    so the app displays your starter world like Marta & Bäckerei am Platz right away!)
//!
//! Strictly 100% human-authored lore & art (zero AI-generated creative content).

use crate::classification::udc_branch_heading_deg;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LociCharacter {
    pub id: String,
    pub name: String,
    pub role: String,
    pub home_location: String,
    pub cefr_level: String,
    pub subjects: Vec<String>,
    /// Open UDC branches this character guides (e.g. `["811.112.2"]`).
    #[serde(default)]
    pub udc_codes: Vec<String>,
    pub known_concepts: Vec<String>,
    #[serde(default)]
    pub relationships: Vec<String>,
    pub status: String,
    #[serde(default)]
    pub author: String,
    pub body_markdown: String,
    pub greeting: String,
    pub is_template: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LociLocation {
    pub id: String,
    pub title: String,
    pub theme: String,
    pub subject: String,
    /// Open UDC decimal coordinate on the infinite map of Loci (e.g. `"811.112.2"`).
    #[serde(default)]
    pub udc_code: String,
    #[serde(default)]
    pub udc_relations: Vec<String>,
    /// Distance outward from the central Library (`0` = Heart Library, `1` = Inner Wing, `2+` = Branches).
    #[serde(default)]
    pub map_depth: u32,
    /// Deterministic radial compass angle (0°–360°) derived from `udc_code`.
    #[serde(default)]
    pub heading_deg: f64,
    #[serde(default)]
    pub parent_location: String,
    #[serde(default)]
    pub connected_locations: Vec<String>,
    pub anchors: Vec<String>,
    pub residents: Vec<String>,
    pub unlock_concepts: Vec<String>,
    pub status: String,
    #[serde(default)]
    pub author: String,
    pub body_markdown: String,
    pub is_template: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LociStoryBeat {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub udc_code: String,
    pub location: String,
    pub characters: Vec<String>,
    pub trigger_type: String,
    pub reward_effect: String,
    pub status: String,
    #[serde(default)]
    pub author: String,
    pub body_markdown: String,
    pub is_template: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LociWorldSnapshot {
    pub characters: Vec<LociCharacter>,
    pub locations: Vec<LociLocation>,
    pub story_beats: Vec<LociStoryBeat>,
    pub vault_path: String,
}

/// Minimal zero-dependency YAML frontmatter parser tailored for `world/loci/*.md`
/// (supports `key: value` scalars and indented `- item` lists).
fn parse_frontmatter(raw: &str) -> (HashMap<String, String>, HashMap<String, Vec<String>>, String) {
    let mut scalars = HashMap::new();
    let mut lists: HashMap<String, Vec<String>> = HashMap::new();

    let trimmed = raw.trim_start_matches('\u{feff}');
    if !trimmed.starts_with("---") {
        return (scalars, lists, raw.to_string());
    }

    let rest = &trimmed[3..];
    let Some(end_idx) = rest.find("\n---") else {
        return (scalars, lists, raw.to_string());
    };

    let fm_block = &rest[..end_idx];
    let body = rest[end_idx + 4..].trim().to_string();
    let mut current_list_key: Option<String> = None;

    for line in fm_block.lines() {
        let clean = line.split('#').next().unwrap_or("").trim_end();
        let trimmed_line = clean.trim();
        if trimmed_line.is_empty() {
            continue;
        }
        if let Some(item) = trimmed_line.strip_prefix("- ") {
            if let Some(key) = &current_list_key {
                lists
                    .entry(key.clone())
                    .or_default()
                    .push(unquote(item.trim()));
            }
            continue;
        }
        if let Some((k, v)) = trimmed_line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim();
            if val.is_empty() {
                current_list_key = Some(key);
            } else if val.starts_with('[') && val.ends_with(']') {
                // Support inline YAML lists like `udc_codes: ["811.112.2", "78"]` or `[]`
                current_list_key = None;
                let inner = val[1..val.len() - 1].trim();
                let parsed: Vec<String> = if inner.is_empty() {
                    Vec::new()
                } else {
                    inner
                        .split(',')
                        .map(|part| unquote(part.trim()))
                        .filter(|part| !part.is_empty())
                        .collect()
                };
                lists.insert(key, parsed);
            } else {
                current_list_key = None;
                scalars.insert(key, unquote(val));
            }
        }
    }

    (scalars, lists, body)
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    if (t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')) {
        t[1..t.len() - 1].to_string()
    } else {
        t.to_string()
    }
}

fn extract_greeting(body: &str) -> String {
    for line in body.lines() {
        let lower = line.to_lowercase();
        if lower.contains("greeting") {
            if let Some((_, rhs)) = line.split_once(':') {
                let clean = rhs.trim().trim_start_matches("**").trim().trim_matches('"');
                if !clean.is_empty() {
                    return clean.to_string();
                }
            }
        }
    }
    String::new()
}

fn read_md_files(dir: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if !dir.exists() {
        return out;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("md") {
                if let Ok(raw) = fs::read_to_string(&p) {
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("item")
                        .to_string();
                    out.push((stem, raw));
                }
            }
        }
    }
    out
}

/// Helper to read `canon_status` (v1.1 UDC template) or fall back to legacy `status`.
fn read_canon_status(s: &HashMap<String, String>) -> String {
    s.get("canon_status")
        .or_else(|| s.get("status"))
        .cloned()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "draft".into())
}

/// Load the *Loci* World Vault from `<vault_root>` (e.g. `world/loci`).
/// Reads all human-authored Markdown notes in `characters/`, `locations/`, and `story-beats/`
/// (ignoring empty blank templates).
pub fn load_loci_world(vault_root: &Path) -> LociWorldSnapshot {
    let mut snapshot = LociWorldSnapshot {
        vault_path: vault_root.to_string_lossy().to_string(),
        ..Default::default()
    };

    // 1. Characters
    for (stem, raw) in read_md_files(&vault_root.join("characters")) {
        let (s, l, body) = parse_frontmatter(&raw);
        let name = s.get("name").cloned().unwrap_or_default();
        if name.trim().is_empty() {
            continue;
        }
        let greeting = extract_greeting(&body);
        snapshot.characters.push(LociCharacter {
            id: s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem),
            name,
            role: s.get("role").cloned().unwrap_or_default(),
            home_location: s.get("home_location").cloned().unwrap_or_default(),
            cefr_level: s.get("cefr_level").cloned().unwrap_or_default(),
            subjects: l.get("subjects").cloned().unwrap_or_default(),
            udc_codes: l.get("udc_codes").cloned().unwrap_or_default(),
            known_concepts: l.get("known_concepts").cloned().unwrap_or_default(),
            relationships: l.get("relationships").cloned().unwrap_or_default(),
            status: read_canon_status(&s),
            author: s.get("author").cloned().unwrap_or_default(),
            body_markdown: body,
            greeting,
            is_template: false,
        });
    }

    // 2. Locations
    for (stem, raw) in read_md_files(&vault_root.join("locations")) {
        let (s, l, body) = parse_frontmatter(&raw);
        let title = s.get("title").cloned().unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        let udc_code = s.get("udc_code").cloned().unwrap_or_default();
        let heading_deg = if udc_code.is_empty() {
            0.0
        } else {
            udc_branch_heading_deg(&udc_code)
        };
        let map_depth = s
            .get("map_depth")
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(1);

        snapshot.locations.push(LociLocation {
            id: s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem),
            title,
            theme: s.get("theme").cloned().unwrap_or_default(),
            subject: s.get("subject").cloned().unwrap_or_default(),
            udc_code,
            udc_relations: l.get("udc_relations").cloned().unwrap_or_default(),
            map_depth,
            heading_deg,
            parent_location: s.get("parent_location").cloned().unwrap_or_default(),
            connected_locations: l.get("connected_locations").cloned().unwrap_or_default(),
            anchors: l.get("anchors").cloned().unwrap_or_default(),
            residents: l.get("residents").cloned().unwrap_or_default(),
            unlock_concepts: l.get("unlock_concepts").cloned().unwrap_or_default(),
            status: read_canon_status(&s),
            author: s.get("author").cloned().unwrap_or_default(),
            body_markdown: body,
            is_template: false,
        });
    }

    // 3. Story Beats
    for (stem, raw) in read_md_files(&vault_root.join("story-beats")) {
        let (s, l, body) = parse_frontmatter(&raw);
        let title = s.get("title").cloned().unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        snapshot.story_beats.push(LociStoryBeat {
            id: s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem),
            title,
            udc_code: s.get("udc_code").cloned().unwrap_or_default(),
            location: s.get("location").cloned().unwrap_or_default(),
            characters: l.get("characters").cloned().unwrap_or_default(),
            trigger_type: s.get("trigger_type").cloned().unwrap_or_default(),
            reward_effect: s.get("reward_effect").cloned().unwrap_or_default(),
            status: read_canon_status(&s),
            author: s.get("author").cloned().unwrap_or_default(),
            body_markdown: body,
            is_template: false,
        });
    }

    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_character_frontmatter_and_greeting() {
        let sample = "---\ntype: character\nid: marta-the-baker\nname: \"Marta\"\nrole: \"Bakery Owner\"\nknown_concepts:\n  - de:vocab:broetchen\n---\n\n# Marta\n- **Greeting:** \"Morgen! Was darf es heute sein?\"\n";
        let (s, l, body) = parse_frontmatter(sample);
        assert_eq!(s.get("name").map(String::as_str), Some("Marta"));
        assert_eq!(l.get("known_concepts").unwrap()[0], "de:vocab:broetchen");
        assert_eq!(extract_greeting(&body), "Morgen! Was darf es heute sein?");
    }
}
