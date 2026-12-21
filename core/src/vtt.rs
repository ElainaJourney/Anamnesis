//! `vtt.rs` — Deterministic WebVTT (`.vtt`) caption parser and `MediaClip` builder.
//!
//! Turns archived `video.vtt` subtitle tracks into:
//!   1. Clean transcript text for Tier 1 indexing when `lesson.md` has no inline transcript.
//!   2. Self-contained, sentence-aligned `content::MediaClip`s (`{ asset, start, end, text }`)
//!      so topic search can jump to the exact second in a lesson video and higher tiers can
//!      reuse playable native-speaker clips for listening/dictation/dialogue practice.

use crate::content::MediaClip;
use serde::{Deserialize, Serialize};

/// One parsed raw cue from a WebVTT file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VttCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

/// Target duration bounds (in seconds) when merging raw 2-second caption fragments into
/// coherent sentence/thought clips.
const MIN_CLIP_DURATION_SEC: f64 = 6.0;
const MAX_CLIP_DURATION_SEC: f64 = 22.0;
const MAX_SILENCE_GAP_SEC: f64 = 1.8;

/// Parse a WebVTT timestamp (`HH:MM:SS.mmm`, `MM:SS.mmm`, or comma-decimal `,mmm`) into seconds.
pub fn parse_vtt_timestamp(raw: &str) -> Option<f64> {
    let token = raw.split_whitespace().next()?.trim();
    let normalized = token.replace(',', ".");
    let parts: Vec<&str> = normalized.split(':').collect();
    match parts.as_slice() {
        [hh, mm, ss] => {
            let h: f64 = hh.parse().ok()?;
            let m: f64 = mm.parse().ok()?;
            let s: f64 = ss.parse().ok()?;
            if h < 0.0 || m < 0.0 || m >= 60.0 || s < 0.0 || s >= 60.0 {
                return None;
            }
            Some(h * 3600.0 + m * 60.0 + s)
        }
        [mm, ss] => {
            let m: f64 = mm.parse().ok()?;
            let s: f64 = ss.parse().ok()?;
            if m < 0.0 || s < 0.0 || s >= 60.0 {
                return None;
            }
            Some(m * 60.0 + s)
        }
        _ => None,
    }
}

/// Strip inline WebVTT/HTML tags (`<v Speaker>`, `<c.color>`, `<i>`, `<00:01.200>`) and decode
/// common HTML entities.
fn clean_cue_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_tag = false;
    for ch in line.chars() {
        if ch == '<' {
            in_tag = true;
        } else if ch == '>' && in_tag {
            in_tag = false;
        } else if !in_tag {
            out.push(ch);
        }
    }
    let cleaned = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    crate::text_hygiene::sanitize_text_encoding(&cleaned)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse a `.vtt` file into clean, non-empty `VttCue`s, collapsing consecutive duplicate
/// rolling-caption lines automatically.
pub fn parse_vtt_cues(raw: &str) -> Vec<VttCue> {
    let cleaned_bom = raw.trim_start_matches('\u{feff}');
    let mut cues: Vec<VttCue> = Vec::new();
    let lines: Vec<&str> = cleaned_bom.lines().collect();
    let mut i = 0usize;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() || trimmed.starts_with("WEBVTT") {
            i += 1;
            continue;
        }
        // Skip NOTE / STYLE / REGION metadata blocks until the next blank line.
        if trimmed.starts_with("NOTE")
            || trimmed.starts_with("STYLE")
            || trimmed.starts_with("REGION")
        {
            i += 1;
            while i < lines.len() && !lines[i].trim().is_empty() {
                i += 1;
            }
            continue;
        }

        if let Some((lhs, rhs)) = trimmed.split_once("-->") {
            let start = parse_vtt_timestamp(lhs.trim());
            let end = parse_vtt_timestamp(rhs.trim());
            i += 1;
            let mut text_parts: Vec<String> = Vec::new();
            while i < lines.len() && !lines[i].trim().is_empty() {
                // Guard against malformed VTT files missing blank lines between cues.
                if lines[i].contains("-->") {
                    break;
                }
                let clean = clean_cue_line(lines[i]);
                if !clean.is_empty() && text_parts.last() != Some(&clean) {
                    text_parts.push(clean);
                }
                i += 1;
            }
            if let (Some(st), Some(en)) = (start, end) {
                let text = text_parts.join(" ");
                if !text.is_empty() && en >= st {
                    // Deduplicate rolling two-line captions where a cue repeats the previous text.
                    if let Some(prev) = cues.last_mut() {
                        if prev.text == text && (st - prev.end).abs() <= 0.25 {
                            prev.end = en.max(prev.end);
                            continue;
                        }
                    }
                    cues.push(VttCue {
                        start: (st * 100.0).round() / 100.0,
                        end: (en * 100.0).round() / 100.0,
                        text,
                    });
                }
            }
        } else {
            i += 1;
        }
    }

    cues
}

/// Join parsed cues into clean transcript prose.
pub fn cues_to_transcript(cues: &[VttCue]) -> String {
    cues.iter()
        .map(|c| c.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Merge fine-grained caption cues into playable sentence/window `MediaClip`s.
pub fn cues_to_media_clips(cues: &[VttCue], media_asset: &str) -> Vec<MediaClip> {
    if cues.is_empty() {
        return Vec::new();
    }
    let mut clips: Vec<MediaClip> = Vec::new();
    let mut cur_start = cues[0].start;
    let mut cur_parts: Vec<&str> = Vec::new();

    for (idx, cue) in cues.iter().enumerate() {
        if cur_parts.is_empty() {
            cur_start = cue.start;
        }
        let cur_end = cue.end.max(cur_start);
        cur_parts.push(cue.text.as_str());

        let duration = cur_end - cur_start;
        let ends_sentence = cue
            .text
            .trim_end()
            .chars()
            .next_back()
            .is_some_and(|c| matches!(c, '.' | '?' | '!'));
        let large_gap_next = cues
            .get(idx + 1)
            .is_some_and(|next| (next.start - cur_end) > MAX_SILENCE_GAP_SEC);
        let would_exceed_max = cues
            .get(idx + 1)
            .is_some_and(|next| (next.end - cur_start) > MAX_CLIP_DURATION_SEC);

        if (duration >= MIN_CLIP_DURATION_SEC && (ends_sentence || large_gap_next))
            || duration >= MAX_CLIP_DURATION_SEC
            || would_exceed_max
            || idx + 1 == cues.len()
        {
            clips.push(MediaClip {
                asset: media_asset.to_string(),
                start: (cur_start * 100.0).round() / 100.0,
                end: (cur_end * 100.0).round() / 100.0,
                text: Some(cur_parts.join(" ")),
            });
            cur_parts.clear();
        }
    }

    clips
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timestamps_strips_tags_and_merges_sentence_clips() {
        let sample = "\u{feff}WEBVTT\n\nNOTE intro track\n\n1\n00:00:01.500 --> 00:00:04.200\n<v Laura>Welcome to <i>Noun Gender</i>\n\n2\n00:00:04.300 --> 00:00:08.600\nin German grammar.\n\n3\n00:00:11.000 --> 00:00:18.000\nEvery noun is masculine, feminine, or neuter.\n";
        let cues = parse_vtt_cues(sample);
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0].start, 1.5);
        assert_eq!(cues[0].text, "Welcome to Noun Gender");

        let clips = cues_to_media_clips(&cues, "video.mp4");
        assert_eq!(clips.len(), 2);
        assert_eq!(clips[0].asset, "video.mp4");
        assert_eq!(clips[0].start, 1.5);
        assert_eq!(clips[0].end, 8.6);
        assert_eq!(
            clips[0].text.as_deref(),
            Some("Welcome to Noun Gender in German grammar.")
        );
        assert_eq!(clips[1].start, 11.0);
    }
}
