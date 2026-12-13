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
    pub known_concepts: Vec<String>,
    pub status: String,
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
    pub anchors: Vec<String>,
    pub residents: Vec<String>,
    pub unlock_concepts: Vec<String>,
    pub status: String,
    pub body_markdown: String,
    pub is_template: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LociStoryBeat {
    pub id: String,
    pub title: String,
    pub location: String,
    pub characters: Vec<String>,
    pub trigger_type: String,
    pub reward_effect: String,
    pub status: String,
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

/// Load the *Loci* World Vault from `<vault_root>` (e.g. `world/loci`).
/// When a category folder is still empty, includes the matching `_templates/*.md`
/// entry flagged `is_template: true` so the user immediately sees Marta & Bäckerei am Platz!
pub fn load_loci_world(vault_root: &Path) -> LociWorldSnapshot {
    let mut snapshot = LociWorldSnapshot {
        vault_path: vault_root.to_string_lossy().to_string(),
        ..Default::default()
    };

    // 1. Characters
    let mut char_files = read_md_files(&vault_root.join("characters"));
    let mut char_is_template = false;
    if char_files.is_empty() {
        let tpl = vault_root.join("_templates").join("character.md");
        if let Ok(raw) = fs::read_to_string(&tpl) {
            char_files.push(("character".into(), raw));
            char_is_template = true;
        }
    }
    for (stem, raw) in char_files {
        let (s, l, body) = parse_frontmatter(&raw);
        let greeting = extract_greeting(&body);
        snapshot.characters.push(LociCharacter {
            id: s.get("id").cloned().unwrap_or(stem),
            name: s.get("name").cloned().unwrap_or_else(|| "Companion".into()),
            role: s.get("role").cloned().unwrap_or_default(),
            home_location: s.get("home_location").cloned().unwrap_or_default(),
            cefr_level: s.get("cefr_level").cloned().unwrap_or_default(),
            subjects: l.get("subjects").cloned().unwrap_or_default(),
            known_concepts: l.get("known_concepts").cloned().unwrap_or_default(),
            status: s.get("status").cloned().unwrap_or_else(|| "draft".into()),
            body_markdown: body,
            greeting,
            is_template: char_is_template,
        });
    }

    // 2. Locations
    let mut loc_files = read_md_files(&vault_root.join("locations"));
    let mut loc_is_template = false;
    if loc_files.is_empty() {
        let tpl = vault_root.join("_templates").join("location.md");
        if let Ok(raw) = fs::read_to_string(&tpl) {
            loc_files.push(("location".into(), raw));
            loc_is_template = true;
        }
    }
    for (stem, raw) in loc_files {
        let (s, l, body) = parse_frontmatter(&raw);
        snapshot.locations.push(LociLocation {
            id: s.get("id").cloned().unwrap_or(stem),
            title: s.get("title").cloned().unwrap_or_else(|| "Location".into()),
            theme: s.get("theme").cloned().unwrap_or_default(),
            subject: s.get("subject").cloned().unwrap_or_default(),
            anchors: l.get("anchors").cloned().unwrap_or_default(),
            residents: l.get("residents").cloned().unwrap_or_default(),
            unlock_concepts: l.get("unlock_concepts").cloned().unwrap_or_default(),
            status: s.get("status").cloned().unwrap_or_else(|| "draft".into()),
            body_markdown: body,
            is_template: loc_is_template,
        });
    }

    // 3. Story Beats
    let mut beat_files = read_md_files(&vault_root.join("story-beats"));
    let mut beat_is_template = false;
    if beat_files.is_empty() {
        let tpl = vault_root.join("_templates").join("story-beat.md");
        if let Ok(raw) = fs::read_to_string(&tpl) {
            beat_files.push(("story-beat".into(), raw));
            beat_is_template = true;
        }
    }
    for (stem, raw) in beat_files {
        let (s, l, body) = parse_frontmatter(&raw);
        snapshot.story_beats.push(LociStoryBeat {
            id: s.get("id").cloned().unwrap_or(stem),
            title: s.get("title").cloned().unwrap_or_else(|| "Story Beat".into()),
            location: s.get("location").cloned().unwrap_or_default(),
            characters: l.get("characters").cloned().unwrap_or_default(),
            trigger_type: s.get("trigger_type").cloned().unwrap_or_default(),
            reward_effect: s.get("reward_effect").cloned().unwrap_or_default(),
            status: s.get("status").cloned().unwrap_or_else(|| "draft".into()),
            body_markdown: body,
            is_template: beat_is_template,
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
