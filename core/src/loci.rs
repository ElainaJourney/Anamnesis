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
    /// Optional consented voice-pack ID for dynamic off-script dialogue bridges.
    #[serde(default)]
    pub voice_pack: String,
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
            voice_pack: s.get("voice_pack").cloned().unwrap_or_default(),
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

    snapshot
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
}
