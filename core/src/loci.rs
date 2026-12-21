//! `loci.rs` — Human-authored *Loci* World Vault reader (`world/loci/*.md`).
//!
//! Reads Obsidian-compatible Markdown + YAML frontmatter files from:
//! - `world/loci/characters/*.md`
//! - `world/loci/locations/*.md`
//! - `world/loci/story-beats/*.md`
//!
//! Unfinished drafts whose YAML frontmatter leaves `name` / `title` empty are skipped until
//! titled by their author.
//!
//! Strictly 100% human-authored lore & art (zero AI-generated creative content).

use crate::classification::udc_branch_heading_deg;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// One structured relationship edge linking a character to another character in `world/loci/`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CharacterRelationship {
    pub target_id: String,
    #[serde(default)]
    pub target_name: String,
    #[serde(default)]
    pub bond: String,
    #[serde(default)]
    pub feelings: String,
}

/// One authored character line, optionally paired with a human-recorded voice clip.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ScriptedDialogueLine {
    pub key: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<String>,
}

/// Compact 1-hop summary of a connected character (feelings + current off-screen arc).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CharacterNeighborBrief {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub bond: String,
    #[serde(default)]
    pub feelings: String,
    #[serde(default)]
    pub current_offscreen_arc: String,
}

/// Resolved 1-hop social context for grounded conversation practice (`Batch 3`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CharacterSocialContext {
    pub character_id: String,
    pub character_name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub home_location: String,
    #[serde(default)]
    pub current_offscreen_arc: String,
    #[serde(default)]
    pub neighbors: Vec<CharacterNeighborBrief>,
    #[serde(default)]
    pub shared_beat_titles: Vec<String>,
}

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
    /// Structured character-to-character relationship edges (`target_id`, `bond`, `feelings`).
    #[serde(default)]
    pub relationship_links: Vec<CharacterRelationship>,
    /// What this character is working on off-screen right now.
    #[serde(default)]
    pub current_offscreen_arc: String,
    /// Human-authored lines from `## Dialogue` (with optional recorded audio path).
    #[serde(default)]
    pub scripted_lines: Vec<ScriptedDialogueLine>,
    /// Optional consented voice-pack ID for dynamic off-script dialogue bridges.
    #[serde(default)]
    pub voice_pack: String,
    /// Character's presenting gender identity/expression (independent of `voice_spectrum`).
    #[serde(default)]
    pub presenting_gender: String,
    /// Continuous vocal register spectrum in `[-1.0, 1.0]` (`-1.0` masculine .. `0.0` androgynous .. `+1.0` feminine),
    /// independent of `presenting_gender`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_spectrum: Option<f32>,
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
    #[serde(default)]
    pub place_archetypes: Vec<String>,
    #[serde(default)]
    pub facets: Vec<String>,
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
    #[serde(default)]
    pub trigger_concepts: Vec<String>,
    pub reward_effect: String,
    pub status: String,
    #[serde(default)]
    pub author: String,
    pub body_markdown: String,
    /// Structured scene graph parsed from `### Beat: <id>` headings in `body_markdown`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<crate::content::Activity>,
    pub is_template: bool,
}

/// One human-authored chapter blueprint inside `world/loci/story-arcs/*.md`.
/// Defines the structural slot where the Adaptive Learning Path Weaver places matching
/// courses, videos, audio lessons, book excerpts, practice drills, and story beats.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoryArcChapterBlueprint {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub udc_code: String,
    #[serde(default)]
    pub level: String,
    #[serde(default)]
    pub concepts: Vec<String>,
    #[serde(default)]
    pub modalities: Vec<String>,
    #[serde(default)]
    pub unlock_beat: String,
    #[serde(default)]
    pub notes_markdown: String,
}

/// Human-authored Obsidian Story Arc framework (`world/loci/story-arcs/*.md`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LociStoryArc {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub udc_code: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub body_markdown: String,
    #[serde(default)]
    pub chapters: Vec<StoryArcChapterBlueprint>,
    #[serde(default)]
    pub is_template: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LociWorldSnapshot {
    pub characters: Vec<LociCharacter>,
    pub locations: Vec<LociLocation>,
    pub story_beats: Vec<LociStoryBeat>,
    #[serde(default)]
    pub story_arcs: Vec<LociStoryArc>,
    pub vault_path: String,
}

/// Parse a character's vocal register spectrum from either a numeric value in `[-1.0, 1.0]`
/// or a descriptive label (`"deep-masc"`, `"masc"`, `"androgynous"`, `"fem"`, `"bright-fem"`, etc.).
/// Always independent of `presenting_gender`.
pub fn parse_voice_spectrum(raw: &str) -> Option<f32> {
    let trimmed = unquote(raw.trim());
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(v) = trimmed.parse::<f32>() {
        return v.is_finite().then(|| v.clamp(-1.0, 1.0));
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "deep-masc" | "deep_masc" | "bass" | "baritone" => Some(-0.85),
        "masc" | "masculine" | "male" | "tenor" => Some(-0.65),
        "masc-leaning" | "masc_leaning" | "andro-masc" | "andro_masc" => Some(-0.30),
        "androgynous" | "andro" | "neutral" | "mid" => Some(0.0),
        "fem-leaning" | "fem_leaning" | "andro-fem" | "andro_fem" | "contralto" | "alto" => {
            Some(0.30)
        }
        "fem" | "feminine" | "female" | "mezzo" => Some(0.65),
        "bright-fem" | "bright_fem" | "soprano" => Some(0.85),
        _ => None,
    }
}

/// Map a continuous vocal register spectrum (`-1.0` masc .. `0.0` androgynous .. `+1.0` fem)
/// to a discrete 2-bucket fallback voice register (`"masc"` or `"fem"`).
/// Strictly derived from `voice_spectrum`, never from `presenting_gender`.
pub fn fallback_voice_register_for_spectrum(spectrum: f32) -> &'static str {
    if spectrum < 0.0 {
        "masc"
    } else {
        "fem"
    }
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

fn strip_html_comments(raw: &str) -> String {
    let mut cleaned = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("<!--") {
        cleaned.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    cleaned.push_str(rest);
    cleaned
}

fn parse_scripted_dialogue_lines(body: &str) -> Vec<ScriptedDialogueLine> {
    let cleaned = strip_html_comments(body);
    let mut lines = Vec::new();
    let mut in_dialogue = false;

    for raw in cleaned.lines() {
        let t = raw.trim();
        if let Some(h) = t.strip_prefix("## ") {
            in_dialogue = h.trim().eq_ignore_ascii_case("dialogue");
            continue;
        }
        if !in_dialogue {
            continue;
        }
        let Some((k, v)) = parse_bullet_key_value(t) else {
            continue;
        };
        let mut val = v.trim().to_string();
        let mut audio: Option<String> = None;

        // Extract optional trailing `` (`assets/audio/file.opus`) `` or `[audio](path)`.
        if let Some(open_p) = val.rfind("(`") {
            if let Some(close_p) = val[open_p..].find("`)") {
                let candidate = val[open_p + 2..open_p + close_p].trim();
                if !candidate.is_empty() {
                    audio = Some(candidate.to_string());
                }
                val = val[..open_p].trim().to_string();
            }
        } else if let Some(open_m) = val.rfind("[audio](") {
            if let Some(close_m) = val[open_m..].find(')') {
                let candidate = val[open_m + 8..open_m + close_m].trim();
                if !candidate.is_empty() {
                    audio = Some(candidate.to_string());
                }
                val = val[..open_m].trim().to_string();
            }
        }

        let clean_text = strip_backticks_and_quotes(&val);
        if !clean_text.is_empty() {
            lines.push(ScriptedDialogueLine {
                key: k.trim().to_lowercase(),
                text: clean_text,
                audio,
            });
        }
    }
    lines
}

fn parse_offscreen_arc(scalars: &HashMap<String, String>, body: &str) -> String {
    if let Some(v) = scalars
        .get("current_arc")
        .or_else(|| scalars.get("current_offscreen_arc"))
    {
        let clean = v.trim();
        if !clean.is_empty() {
            return clean.to_string();
        }
    }
    let cleaned = strip_html_comments(body);
    let mut in_arc = false;
    let mut parts: Vec<String> = Vec::new();
    for raw in cleaned.lines() {
        let t = raw.trim();
        if let Some(h) = t.strip_prefix("## ") {
            let hl = h.trim().to_ascii_lowercase();
            in_arc = hl.contains("off-screen arc") || hl.contains("current arc");
            continue;
        }
        if let Some((k, v)) = parse_bullet_key_value(t) {
            if k.eq_ignore_ascii_case("current arc") || k.eq_ignore_ascii_case("off-screen arc") {
                let val = strip_backticks_and_quotes(&v);
                if !val.is_empty() {
                    return val;
                }
            }
        }
        if in_arc && !t.is_empty() && !(t.starts_with("*(") && t.ends_with(")*")) {
            parts.push(t.to_string());
        }
    }
    parts.join(" ")
}

fn parse_relationship_entry_str(raw: &str) -> Option<CharacterRelationship> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if t.contains('|') {
        let parts: Vec<&str> = t.split('|').map(|p| p.trim()).collect();
        let target_id = strip_wikilink(parts[0]);
        if target_id.is_empty() {
            return None;
        }
        return Some(CharacterRelationship {
            target_id,
            target_name: String::new(),
            bond: parts.get(1).copied().unwrap_or("").to_string(),
            feelings: parts.get(2).copied().unwrap_or("").to_string(),
        });
    }
    if let Some((lhs, rhs)) = t.split_once(':') {
        let target_id = strip_wikilink(lhs);
        if !target_id.is_empty() {
            return Some(CharacterRelationship {
                target_id,
                target_name: String::new(),
                bond: String::new(),
                feelings: rhs.trim().to_string(),
            });
        }
    }
    let target_id = strip_wikilink(t);
    if target_id.is_empty() {
        None
    } else {
        Some(CharacterRelationship {
            target_id,
            target_name: String::new(),
            bond: String::new(),
            feelings: String::new(),
        })
    }
}

fn parse_relationship_links(fm_rels: &[String], body: &str) -> Vec<CharacterRelationship> {
    let mut out: Vec<CharacterRelationship> = Vec::new();
    let mut upsert = |rel: CharacterRelationship| {
        if let Some(existing) = out
            .iter_mut()
            .find(|r| r.target_id.eq_ignore_ascii_case(&rel.target_id))
        {
            if !rel.bond.is_empty() {
                existing.bond = rel.bond;
            }
            if !rel.feelings.is_empty() {
                existing.feelings = rel.feelings;
            }
        } else {
            out.push(rel);
        }
    };

    for entry in fm_rels {
        if let Some(rel) = parse_relationship_entry_str(entry) {
            upsert(rel);
        }
    }

    let cleaned = strip_html_comments(body);
    let mut in_rel_section = false;
    for raw in cleaned.lines() {
        let t = raw.trim();
        if let Some(h) = t.strip_prefix("## ") {
            let hl = h.trim().to_ascii_lowercase();
            in_rel_section = hl.contains("connections") || hl.contains("relationship");
            continue;
        }
        if !in_rel_section {
            continue;
        }
        let Some((k, v)) = parse_bullet_key_value(t) else {
            continue;
        };
        if !k.contains("[[") {
            continue;
        }
        let target_id = strip_wikilink(&k);
        if target_id.is_empty() {
            continue;
        }
        let bond = if let (Some(op), Some(cl)) = (k.find('('), k.rfind(')')) {
            if cl > op + 1 {
                k[op + 1..cl].trim().to_string()
            } else {
                String::new()
            }
        } else {
            String::new()
        };
        upsert(CharacterRelationship {
            target_id,
            target_name: String::new(),
            bond,
            feelings: v.trim().to_string(),
        });
    }

    out
}

/// Resolve a character's 1-hop social context (relationship feelings, neighbor off-screen arcs,
/// co-residents of the same `home_location`, and shared story-beat titles).
pub fn build_character_social_context(
    world: &LociWorldSnapshot,
    character_id: &str,
) -> Option<CharacterSocialContext> {
    let ch = world.characters.iter().find(|c| {
        c.id.eq_ignore_ascii_case(character_id) || c.name.eq_ignore_ascii_case(character_id)
    })?;

    let mut neighbors: Vec<CharacterNeighborBrief> = Vec::new();
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    seen_ids.insert(ch.id.to_ascii_lowercase());

    for rel in &ch.relationship_links {
        let low = rel.target_id.to_ascii_lowercase();
        if !seen_ids.insert(low) {
            continue;
        }
        let neighbor = world
            .characters
            .iter()
            .find(|other| other.id.eq_ignore_ascii_case(&rel.target_id));
        neighbors.push(CharacterNeighborBrief {
            id: neighbor
                .map(|n| n.id.clone())
                .unwrap_or_else(|| rel.target_id.clone()),
            name: neighbor
                .map(|n| n.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    if rel.target_name.is_empty() {
                        rel.target_id.clone()
                    } else {
                        rel.target_name.clone()
                    }
                }),
            role: neighbor.map(|n| n.role.clone()).unwrap_or_default(),
            bond: rel.bond.clone(),
            feelings: rel.feelings.clone(),
            current_offscreen_arc: neighbor
                .map(|n| n.current_offscreen_arc.clone())
                .unwrap_or_default(),
        });
    }

    if !ch.home_location.trim().is_empty() {
        for other in &world.characters {
            if other.home_location.eq_ignore_ascii_case(&ch.home_location)
                && seen_ids.insert(other.id.to_ascii_lowercase())
            {
                neighbors.push(CharacterNeighborBrief {
                    id: other.id.clone(),
                    name: other.name.clone(),
                    role: other.role.clone(),
                    bond: "Neighbor".to_string(),
                    feelings: String::new(),
                    current_offscreen_arc: other.current_offscreen_arc.clone(),
                });
            }
        }
    }

    let shared_beat_titles: Vec<String> = world
        .story_beats
        .iter()
        .filter(|b| {
            b.characters.iter().any(|cid| {
                let clean = strip_wikilink(cid);
                clean.eq_ignore_ascii_case(&ch.id) || clean.eq_ignore_ascii_case(&ch.name)
            })
        })
        .map(|b| b.title.clone())
        .collect();

    Some(CharacterSocialContext {
        character_id: ch.id.clone(),
        character_name: ch.name.clone(),
        role: ch.role.clone(),
        home_location: ch.home_location.clone(),
        current_offscreen_arc: ch.current_offscreen_arc.clone(),
        neighbors,
        shared_beat_titles,
    })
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
        let scripted_lines = parse_scripted_dialogue_lines(&body);
        let greeting = scripted_lines
            .iter()
            .find(|line| line.key.contains("greeting"))
            .map(|line| line.text.clone())
            .unwrap_or_else(|| extract_greeting(&body));
        let fm_rels = l.get("relationships").cloned().unwrap_or_default();
        let relationship_links = parse_relationship_links(&fm_rels, &body);
        let current_offscreen_arc = parse_offscreen_arc(&s, &body);
        snapshot.characters.push(LociCharacter {
            id: s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem),
            name,
            role: s.get("role").cloned().unwrap_or_default(),
            home_location: s.get("home_location").cloned().unwrap_or_default(),
            cefr_level: s.get("cefr_level").cloned().unwrap_or_default(),
            subjects: l.get("subjects").cloned().unwrap_or_default(),
            udc_codes: l.get("udc_codes").cloned().unwrap_or_default(),
            known_concepts: l.get("known_concepts").cloned().unwrap_or_default(),
            relationships: fm_rels,
            relationship_links,
            current_offscreen_arc,
            scripted_lines,
            voice_pack: s.get("voice_pack").cloned().unwrap_or_default(),
            presenting_gender: s
                .get("presenting_gender")
                .or_else(|| s.get("gender"))
                .cloned()
                .unwrap_or_default(),
            voice_spectrum: s
                .get("voice_spectrum")
                .or_else(|| s.get("voice_register"))
                .or_else(|| s.get("voice_gender"))
                .and_then(|v| parse_voice_spectrum(v)),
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

        let id = s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem);
        let mut place_archetypes = l.get("place_archetypes").cloned().unwrap_or_default();
        if place_archetypes.is_empty() {
            place_archetypes = match id.as_str() {
                "home" => vec!["apartment".to_string()],
                "the-garden" => vec!["park".to_string(), "picnic".to_string()],
                "library-of-loci" | "reading-nook" => vec!["library".to_string()],
                _ => Vec::new(),
            };
        }
        snapshot.locations.push(LociLocation {
            id,
            title,
            theme: s.get("theme").cloned().unwrap_or_default(),
            place_archetypes,
            facets: l.get("facets").cloned().unwrap_or_default(),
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
        let id = s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem);
        let udc_code = s.get("udc_code").cloned().unwrap_or_default();
        let trigger_concepts = l.get("trigger_concepts").cloned().unwrap_or_default();
        let activity = parse_markdown_beats(&id, &udc_code, &trigger_concepts, &body);
        snapshot.story_beats.push(LociStoryBeat {
            id,
            title,
            udc_code,
            location: s.get("location").cloned().unwrap_or_default(),
            characters: l.get("characters").cloned().unwrap_or_default(),
            trigger_type: s.get("trigger_type").cloned().unwrap_or_default(),
            trigger_concepts,
            reward_effect: s.get("reward_effect").cloned().unwrap_or_default(),
            status: read_canon_status(&s),
            author: s.get("author").cloned().unwrap_or_default(),
            body_markdown: body,
            activity,
            is_template: false,
        });
    }

    // 4. Story Arcs (human-authored learning-path blueprints)
    for (stem, raw) in read_md_files(&vault_root.join("story-arcs")) {
        let (s, _l, body) = parse_frontmatter(&raw);
        let title = s.get("title").cloned().unwrap_or_default();
        if title.trim().is_empty() {
            continue;
        }
        let id = s.get("id").filter(|v| !v.is_empty()).cloned().unwrap_or(stem);
        let udc_code = s.get("udc_code").cloned().unwrap_or_default();
        let chapters = parse_markdown_story_arc_chapters(&body, &udc_code);
        snapshot.story_arcs.push(LociStoryArc {
            id,
            title,
            udc_code,
            status: read_canon_status(&s),
            author: s.get("author").cloned().unwrap_or_default(),
            body_markdown: body,
            chapters,
            is_template: false,
        });
    }

    snapshot
}

fn split_csv_wikilinks(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(strip_wikilink)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Parse `### Chapter: <id>` blueprints out of a human-authored `world/loci/story-arcs/*.md` note.
/// Safely ignores HTML comments (`<!-- ... -->`) so blank templates never emit phantom chapters.
pub fn parse_markdown_story_arc_chapters(
    body_markdown: &str,
    default_udc: &str,
) -> Vec<StoryArcChapterBlueprint> {
    let mut cleaned = String::with_capacity(body_markdown.len());
    let mut rest = body_markdown;
    while let Some(start) = rest.find("<!--") {
        cleaned.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    cleaned.push_str(rest);

    let mut chapters: Vec<StoryArcChapterBlueprint> = Vec::new();
    let mut current: Option<StoryArcChapterBlueprint> = None;

    for raw_line in cleaned.lines() {
        let trimmed = raw_line.trim();
        if let Some(ch_id) = trimmed
            .strip_prefix("### Chapter:")
            .or_else(|| trimmed.strip_prefix("### chapter:"))
        {
            if let Some(done) = current.take() {
                if !done.id.is_empty() {
                    chapters.push(done);
                }
            }
            let id = strip_backticks_and_quotes(ch_id);
            current = Some(StoryArcChapterBlueprint {
                id: id.clone(),
                title: id.replace(['-', '_'], " "),
                udc_code: default_udc.to_string(),
                ..Default::default()
            });
            continue;
        }

        let Some(ref mut ch) = current else {
            continue;
        };

        if let Some((k, v)) = parse_bullet_key_value(trimmed) {
            match k.to_ascii_lowercase().as_str() {
                "title" => {
                    let t = strip_backticks_and_quotes(&v);
                    if !t.is_empty() {
                        ch.title = t;
                    }
                }
                "location" => ch.location = strip_wikilink(&v),
                "characters" | "cast" => ch.characters = split_csv_wikilinks(&v),
                "udc" | "udc_code" => {
                    let u = strip_backticks_and_quotes(&v);
                    if !u.is_empty() {
                        ch.udc_code = u;
                    }
                }
                "level" | "cefr" => ch.level = strip_backticks_and_quotes(&v),
                "concepts" => ch.concepts = split_csv_wikilinks(&v),
                "modalities" => ch.modalities = split_csv_wikilinks(&v),
                "unlock beat" | "unlock_beat" | "beat" => ch.unlock_beat = strip_wikilink(&v),
                _ => {}
            }
        } else if !trimmed.is_empty() && !trimmed.starts_with("## ") {
            if !ch.notes_markdown.is_empty() {
                ch.notes_markdown.push('\n');
            }
            ch.notes_markdown.push_str(trimmed);
        }
    }

    if let Some(done) = current.take() {
        if !done.id.is_empty() {
            chapters.push(done);
        }
    }

    chapters
}

fn strip_backticks_and_quotes(s: &str) -> String {
    let mut t = s.trim();
    loop {
        let next = if (t.starts_with('`') && t.ends_with('`') && t.len() >= 2)
            || (t.starts_with('"') && t.ends_with('"') && t.len() >= 2)
            || (t.starts_with('\'') && t.ends_with('\'') && t.len() >= 2)
        {
            t[1..t.len() - 1].trim()
        } else {
            break;
        };
        t = next;
    }
    t.to_string()
}

fn strip_wikilink(s: &str) -> String {
    let t = s.trim();
    if let (Some(start), Some(end)) = (t.find("[["), t.find("]]")) {
        if end > start + 2 {
            let inner = &t[start + 2..end];
            return inner
                .split('|')
                .next()
                .unwrap_or(inner)
                .trim()
                .to_string();
        }
    }
    strip_backticks_and_quotes(t)
}

fn parse_bullet_key_value(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_prefix("- ")?.trim();
    if let Some(after_open) = body.strip_prefix("**") {
        let close = after_open.find("**")?;
        let key_raw = after_open[..close].trim().trim_end_matches(':').trim();
        let after_bold = after_open[close + 2..].trim();
        let val = after_bold.strip_prefix(':').unwrap_or(after_bold).trim();
        return Some((key_raw.to_string(), val.to_string()));
    }
    let (k, v) = body.split_once(':')?;
    Some((k.trim().to_string(), v.trim().to_string()))
}

fn parse_anchor_target(key: &str) -> Option<String> {
    let rest = key
        .strip_prefix("Anchor")
        .or_else(|| key.strip_prefix("anchor"))?
        .trim();
    let target = rest
        .strip_prefix("->")
        .or_else(|| rest.strip_prefix('→'))?
        .trim();
    let clean = strip_backticks_and_quotes(target);
    if clean.is_empty() {
        None
    } else {
        Some(clean)
    }
}

/// Parse Obsidian `### Beat: <beat_id>` sections in a story-beat Markdown note into a validated
/// `content::Activity` (`kind: "activity.quest"`, `origin: "native"`).
///
/// Supports `[[character-id]]` wikilinks (with optional `|Alias`), `Audio:` paths, `Anchor -> \`id\`:`
/// blocks with `Intent`, `Examples` (`|`-separated), `Button`, and `Condition`, plus linear `Next:`.
/// Beats without explicit `Anchor` or `Next` default to `next: "end"`.
pub fn parse_markdown_beats(
    beat_doc_id: &str,
    udc_code: &str,
    trigger_concepts: &[String],
    body_markdown: &str,
) -> Option<crate::content::Activity> {
    use crate::content::{Activity, ActivityCast, ActivitySetting, BeatAnchor, ContentSource, Scene};

    struct DraftBeat {
        id: String,
        speaker: Option<String>,
        line: String,
        audio: Option<String>,
        anchors: Vec<BeatAnchor>,
        next: Option<String>,
    }

    let mut drafts: Vec<DraftBeat> = Vec::new();
    let mut current: Option<DraftBeat> = None;
    let mut in_comment = false;

    for raw_line in body_markdown.lines() {
        let trimmed = raw_line.trim();
        if trimmed.contains("<!--") {
            in_comment = true;
        }
        if in_comment {
            if trimmed.contains("-->") {
                in_comment = false;
            }
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix("### ") {
            let heading = rest.trim();
            if let Some(beat_id_raw) = heading
                .strip_prefix("Beat:")
                .or_else(|| heading.strip_prefix("beat:"))
            {
                if let Some(prev) = current.take() {
                    drafts.push(prev);
                }
                let id = strip_backticks_and_quotes(beat_id_raw);
                if !id.is_empty() {
                    current = Some(DraftBeat {
                        id,
                        speaker: None,
                        line: String::new(),
                        audio: None,
                        anchors: Vec::new(),
                        next: None,
                    });
                }
                continue;
            }
        } else if trimmed.starts_with("## ") {
            if let Some(prev) = current.take() {
                drafts.push(prev);
            }
            continue;
        }

        let Some(beat) = current.as_mut() else {
            continue;
        };

        let leading_spaces = raw_line.len() - raw_line.trim_start_matches([' ', '\t']).len();
        let Some((key, val)) = parse_bullet_key_value(raw_line) else {
            continue;
        };

        if leading_spaces >= 2 {
            if let Some(anchor) = beat.anchors.last_mut() {
                match key.to_ascii_lowercase().as_str() {
                    "intent" => anchor.intent = strip_backticks_and_quotes(&val),
                    "examples" => {
                        anchor.examples = val
                            .split('|')
                            .map(strip_backticks_and_quotes)
                            .filter(|s| !s.is_empty())
                            .collect();
                    }
                    "button" | "button fallback" => {
                        let clean = strip_backticks_and_quotes(&val);
                        if !clean.is_empty() {
                            anchor.button = Some(clean);
                        }
                    }
                    "condition" => {
                        let clean = strip_backticks_and_quotes(&val);
                        if !clean.is_empty() {
                            anchor.condition = Some(clean);
                        }
                    }
                    _ => {}
                }
            }
            continue;
        }

        if let Some(target) = parse_anchor_target(&key) {
            beat.anchors.push(BeatAnchor {
                next: target,
                intent: String::new(),
                examples: Vec::new(),
                button: None,
                condition: None,
            });
            continue;
        }

        match key.to_ascii_lowercase().as_str() {
            "speaker" => {
                let clean = strip_wikilink(&val);
                if !clean.is_empty() {
                    beat.speaker = Some(clean);
                }
            }
            "line" => beat.line = strip_backticks_and_quotes(&val),
            "audio" => {
                let clean = strip_backticks_and_quotes(&val);
                if !clean.is_empty() {
                    beat.audio = Some(clean);
                }
            }
            "next" => {
                let clean = strip_backticks_and_quotes(&val);
                if !clean.is_empty() {
                    beat.next = Some(clean);
                }
            }
            _ => {}
        }
    }

    if let Some(last) = current.take() {
        drafts.push(last);
    }
    if drafts.is_empty() {
        return None;
    }

    let mut cast: Vec<ActivityCast> = Vec::new();
    let mut seen_speakers = std::collections::HashSet::new();
    let mut defined_ids = std::collections::HashSet::new();
    let mut references_end = false;

    let mut scenes: Vec<Scene> = Vec::with_capacity(drafts.len() + 1);
    for mut d in drafts {
        defined_ids.insert(d.id.clone());
        if let Some(sp) = &d.speaker {
            if seen_speakers.insert(sp.clone()) {
                cast.push(ActivityCast {
                    id: sp.clone(),
                    name: sp.clone(),
                });
            }
        }
        if d.anchors.is_empty() && d.next.is_none() {
            d.next = Some("end".to_string());
        }
        if d.next.as_deref() == Some("end") || d.anchors.iter().any(|a| a.next == "end") {
            references_end = true;
        }
        scenes.push(Scene::Beat {
            id: d.id,
            speaker: d.speaker,
            line: d.line,
            audio: d.audio,
            anchors: d.anchors,
            next: d.next,
        });
    }

    if references_end && !defined_ids.contains("end") {
        scenes.push(Scene::End {
            id: "end".to_string(),
        });
    }

    let activity = Activity {
        id: beat_doc_id.to_string(),
        kind: "activity.quest".to_string(),
        version: 1,
        goal: None,
        setting: if cast.is_empty() {
            None
        } else {
            Some(ActivitySetting {
                place: (!udc_code.trim().is_empty()).then(|| udc_code.trim().to_string()),
                cast,
            })
        },
        scenes,
        completion: Default::default(),
        concepts: trigger_concepts.to_vec(),
        level: None,
        source: ContentSource {
            platform: "anamnesis".to_string(),
            url: None,
            content_hash: None,
        },
        origin: "native".to_string(),
    };

    activity.validate().ok().map(|()| activity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_character_frontmatter_and_greeting() {
        let sample = "---\ntype: character\nid: marta-the-baker\nname: \"Marta\"\nrole: \"Bakery Owner\"\nvoice_pack: \"de-marta-v1\"\nknown_concepts:\n  - de:vocab:broetchen\n---\n\n# Marta\n- **Greeting:** \"Morgen! Was darf es heute sein?\"\n";
        let (s, l, body) = parse_frontmatter(sample);
        assert_eq!(s.get("name").map(String::as_str), Some("Marta"));
        assert_eq!(s.get("voice_pack").map(String::as_str), Some("de-marta-v1"));
        assert_eq!(l.get("known_concepts").unwrap()[0], "de:vocab:broetchen");
        assert_eq!(extract_greeting(&body), "Morgen! Was darf es heute sein?");
    }

    #[test]
    fn parses_obsidian_markdown_beats_into_valid_activity() {
        let md = r#"
# Morning at the Bakery

## Scene / Dialogue

### Beat: opening
- **Speaker:** [[frau-weber|Frau Weber]]
- **Line:** "Guten Morgen! Was darf es heute sein?"
- **Audio:** `assets/audio/weber_opening.opus`
- **Anchor -> `ask-quantity`:**
  - **Intent:** Greet and ask to buy bread or rolls
  - **Examples:** "Ich hätte gern Brötchen." | "Zwei Brote, bitte."
  - **Button:** "Ich hätte gern frische Brötchen, bitte."
- **Anchor → `just-browsing`:**
  - **Intent:** Politely say they are just looking
  - **Examples:** "Ich schaue nur, danke."
  - **Button:** "Ich schaue mich nur um, danke!"

### Beat: ask-quantity
- **Speaker:** [[frau-weber]]
- **Line:** "Wie viele darf ich einpacken?"

### Beat: just-browsing
- **Speaker:** [[frau-weber]]
- **Line:** "Kein Problem—sag einfach Bescheid!"
- **Next:** `end`
"#;
        let concepts = vec!["de:vocab:bakery".to_string()];
        let act = parse_markdown_beats("bakery-morning", "811.112.2", &concepts, md)
            .expect("should parse valid activity");
        act.validate().unwrap();
        assert_eq!(act.kind, "activity.quest");
        assert_eq!(act.origin, "native");
        assert_eq!(act.concepts, concepts);
        assert_eq!(act.setting.as_ref().unwrap().cast.len(), 1);
        assert_eq!(act.setting.as_ref().unwrap().cast[0].id, "frau-weber");
        // 3 beats + implicit end
        assert_eq!(act.scenes.len(), 4);

        match &act.scenes[0] {
            crate::content::Scene::Beat {
                id,
                speaker,
                line,
                audio,
                anchors,
                next,
            } => {
                assert_eq!(id, "opening");
                assert_eq!(speaker.as_deref(), Some("frau-weber"));
                assert_eq!(line, "Guten Morgen! Was darf es heute sein?");
                assert_eq!(audio.as_deref(), Some("assets/audio/weber_opening.opus"));
                assert!(next.is_none());
                assert_eq!(anchors.len(), 2);
                assert_eq!(anchors[0].next, "ask-quantity");
                assert_eq!(anchors[0].examples.len(), 2);
                assert_eq!(
                    anchors[0].button.as_deref(),
                    Some("Ich hätte gern frische Brötchen, bitte.")
                );
                assert_eq!(anchors[1].next, "just-browsing");
            }
            other => panic!("expected beat scene, got {:?}", other),
        }
        // Commented-out template examples must be ignored.
        let commented = "<!--\n### Beat: fake\n- **Line:** \"ignore\"\n-->\n";
        assert!(parse_markdown_beats("none", "", &[], commented).is_none());
    }

    #[test]
    fn parses_obsidian_story_arc_chapters() {
        let md = r#"
<!--
### Chapter: ignored-template
- **Title:** Should not parse
-->

### Chapter: arrival-basics
- **Title:** Arrival & Noun Gender
- **Location:** [[library-of-loci]]
- **Characters:** [[guide-1]], [[guide-2|Guide Two]]
- **UDC:** 811.112.2
- **Level:** A1
- **Concepts:** de:grammar:noun-gender, de:vocab:greetings
- **Modalities:** video, audio, book_excerpt, practice, story_beat
- **Unlock Beat:** [[first-market-visit]]
Welcome to the first chapter of your journey.
"#;
        let chapters = parse_markdown_story_arc_chapters(md, "");
        assert_eq!(chapters.len(), 1);
        let ch = &chapters[0];
        assert_eq!(ch.id, "arrival-basics");
        assert_eq!(ch.title, "Arrival & Noun Gender");
        assert_eq!(ch.location, "library-of-loci");
        assert_eq!(ch.characters, vec!["guide-1", "guide-2"]);
        assert_eq!(ch.udc_code, "811.112.2");
        assert_eq!(ch.level, "A1");
        assert_eq!(ch.concepts.len(), 2);
        assert_eq!(ch.modalities.len(), 5);
        assert_eq!(ch.unlock_beat, "first-market-visit");
        assert!(ch.notes_markdown.contains("first chapter"));
    }

    #[test]
    fn parses_character_relationships_offscreen_arc_scripted_audio_and_1hop_social_context() {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_loci_social_{}_{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let chars_dir = dir.join("characters");
        let beats_dir = dir.join("story-beats");
        fs::create_dir_all(&chars_dir).unwrap();
        fs::create_dir_all(&beats_dir).unwrap();

        fs::write(
            chars_dir.join("marta.md"),
            r#"---
type: character
id: marta
name: Marta
role: Baker
home_location: terrace-bakery
relationships:
  - "[[lukas]] | Sibling | Proud of his studio work"
current_arc: Preparing a sourdough showcase for the weekend market
---

## Dialogue
- **Greeting:** "Guten Morgen! Frisch aus dem Ofen!" (`assets/audio/marta_greeting.opus`)
- **Encouraging Prompt:** "Immer mit der Ruhe, versuch es noch einmal."

## Connections & Lore Hooks
- **[[lukas]] (Brother):** Proud of his music mixes, worries he skips sleep.
"#,
        )
        .unwrap();

        fs::write(
            chars_dir.join("lukas.md"),
            r#"---
type: character
id: lukas
name: Lukas
role: Sound Designer
home_location: prism-studio
---

## Current Off-Screen Arc
Recording rain-garden ambiance for an open film short.
"#,
        )
        .unwrap();

        fs::write(
            beats_dir.join("bakery-intro.md"),
            r#"---
type: story-beat
id: bakery-intro
title: Morning at the Bakery
characters:
  - marta
---
"#,
        )
        .unwrap();

        let world = load_loci_world(&dir);
        let marta = world.characters.iter().find(|c| c.id == "marta").unwrap();
        assert_eq!(marta.greeting, "Guten Morgen! Frisch aus dem Ofen!");
        assert_eq!(marta.scripted_lines.len(), 2);
        assert_eq!(
            marta.scripted_lines[0].audio.as_deref(),
            Some("assets/audio/marta_greeting.opus")
        );
        assert!(marta.current_offscreen_arc.contains("sourdough"));
        assert_eq!(marta.relationship_links.len(), 1);
        assert_eq!(marta.relationship_links[0].bond, "Brother");
        assert!(marta.relationship_links[0].feelings.contains("sleep"));

        let ctx = build_character_social_context(&world, "marta").unwrap();
        assert_eq!(ctx.neighbors.len(), 1);
        assert_eq!(ctx.neighbors[0].name, "Lukas");
        assert!(ctx.neighbors[0].current_offscreen_arc.contains("rain-garden"));
        assert_eq!(ctx.shared_beat_titles, vec!["Morning at the Bakery"]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_voice_spectrum_independently_of_presenting_gender() {
        assert_eq!(parse_voice_spectrum("0.75"), Some(0.75));
        assert_eq!(parse_voice_spectrum("-2.5"), Some(-1.0));
        assert_eq!(parse_voice_spectrum("1.8"), Some(1.0));
        assert_eq!(parse_voice_spectrum("androgynous"), Some(0.0));
        assert_eq!(parse_voice_spectrum("deep-masc"), Some(-0.85));
        assert_eq!(parse_voice_spectrum("fem-leaning"), Some(0.30));
        assert_eq!(parse_voice_spectrum(""), None);
        assert_eq!(parse_voice_spectrum("nan"), None);

        assert_eq!(fallback_voice_register_for_spectrum(-0.4), "masc");
        assert_eq!(fallback_voice_register_for_spectrum(0.0), "fem");
        assert_eq!(fallback_voice_register_for_spectrum(0.65), "fem");

        let dir = std::env::temp_dir().join(format!(
            "anamnesis_loci_voice_spec_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let chars_dir = dir.join("characters");
        fs::create_dir_all(&chars_dir).unwrap();

        fs::write(
            chars_dir.join("aria.md"),
            r#"---
type: character
id: aria
name: Aria
presenting_gender: woman
voice_spectrum: -0.4
---
"#,
        )
        .unwrap();

        fs::write(
            chars_dir.join("sol.md"),
            r#"---
type: character
id: sol
name: Sol
presenting_gender: non-binary
voice_register: androgynous
---
"#,
        )
        .unwrap();

        fs::write(
            chars_dir.join("theo.md"),
            r#"---
type: character
id: theo
name: Theo
presenting_gender: man
voice_spectrum: 0.75
---
"#,
        )
        .unwrap();

        let world = load_loci_world(&dir);
        let aria = world.characters.iter().find(|c| c.id == "aria").unwrap();
        assert_eq!(aria.presenting_gender, "woman");
        assert_eq!(aria.voice_spectrum, Some(-0.4));
        assert_eq!(
            fallback_voice_register_for_spectrum(aria.voice_spectrum.unwrap()),
            "masc"
        );

        let sol = world.characters.iter().find(|c| c.id == "sol").unwrap();
        assert_eq!(sol.presenting_gender, "non-binary");
        assert_eq!(sol.voice_spectrum, Some(0.0));
        assert_eq!(
            fallback_voice_register_for_spectrum(sol.voice_spectrum.unwrap()),
            "fem"
        );

        let theo = world.characters.iter().find(|c| c.id == "theo").unwrap();
        assert_eq!(theo.presenting_gender, "man");
        assert_eq!(theo.voice_spectrum, Some(0.75));
        assert_eq!(
            fallback_voice_register_for_spectrum(theo.voice_spectrum.unwrap()),
            "fem"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
