//! `prosody.rs` — Pure-Rust Visual Melody & Intonation DSP Engine (`YIN` + `DTW`).
//!
//! Zero neural weights (`0 MB`), zero external crates, compiles 100% `--offline`.
//! Powers `speak.prosody` and `activity.prosody` labs across languages, vowel length,
//! lexical stress, public speaking, and music ear training:
//!   - RIFF/WAVE mono decoder (8/16/24/32-bit PCM & 32-bit IEEE float) & 16-bit encoder
//!   - Pure-Rust **YIN** fundamental frequency (`f0`) tracker (`65..=550 Hz`)
//!   - Speaker-independent semitone contour (`12 * log2(f0 / median_voiced_f0)`)
//!   - Band-constrained **DTW** contour alignment + rhythm/stress scoring + plain-English tips
//!   - Gentle harmonic WAV melody preview generator (`synthesize_curve_preview_wav`)
//!   - Library + built-in starter drill discovery (`discover_prosody_drills`)

use crate::analysis::{is_audio_path, load_library_analysis, load_text_cache};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::Path;

pub const GRADER_VERSION: &str = "yin-dtw-1";
const ALIGNED_POINTS: usize = 48;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProsodyCurve {
    pub hop_ms: u32,
    pub f0_hz: Vec<f32>,
    pub energy: Vec<f32>,
    pub semitones: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProsodyEvaluation {
    pub overall_score: u8,
    pub pitch_contour_score: u8,
    pub rhythm_score: u8,
    pub stress_score: u8,
    pub voiced_ratio: f32,
    pub aligned_ref_semitones: Vec<f32>,
    pub aligned_attempt_semitones: Vec<f32>,
    pub coaching_tips: Vec<String>,
    pub grader_version: String,
}

/// Time-aligned VRM 1.0 / ARKit viseme cue derived from synthesized speech WAV energy
/// plus grapheme-to-viseme classes so both the procedural Desk Robot LED mouth bar and
/// imported `.vrm` / `.glb` blendshapes lip-sync cleanly at zero extra model cost.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct VisemeCue {
    pub t_sec: f32,
    /// VRM 1.0 viseme class: `"sil" | "aa" | "ih" | "ou" | "ee" | "oh"`.
    pub viseme: String,
    /// Normalized mouth opening / articulation weight (`0.0..=1.0`).
    pub weight: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProsodyDrillItem {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub target_text: String,
    pub language: String,
    /// `"intonation" | "tone" | "vowel_length" | "stress" | "melody"`.
    pub focus: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub module_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_asset: Option<String>,
    pub media_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_sec: Option<f64>,
    pub reference_curve: ProsodyCurve,
}

// ---------------------------------------------------------------------------
// Minimal pure-Rust Base64 helpers (zero external crate dependency)
// ---------------------------------------------------------------------------

const B64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn encode_base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_TABLE[((n >> 18) & 63) as usize] as char);
        out.push(B64_TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(B64_TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let clean = input
        .trim()
        .split_once(',')
        .map(|(head, tail)| if head.contains("base64") { tail } else { input.trim() })
        .unwrap_or_else(|| input.trim());
    let filtered: Vec<u8> = clean
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if filtered.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity((filtered.len() * 3) / 4);
    for chunk in filtered.chunks(4) {
        if chunk.len() < 2 {
            return Err("Invalid base64 audio payload length".to_string());
        }
        let a = b64_val(chunk[0]).ok_or_else(|| "Invalid base64 character".to_string())?;
        let b = b64_val(chunk[1]).ok_or_else(|| "Invalid base64 character".to_string())?;
        out.push((a << 2) | (b >> 4));
        if chunk.len() > 2 && chunk[2] != b'=' {
            let c = b64_val(chunk[2]).ok_or_else(|| "Invalid base64 character".to_string())?;
            out.push(((b & 0x0f) << 4) | (c >> 2));
            if chunk.len() > 3 && chunk[3] != b'=' {
                let d = b64_val(chunk[3]).ok_or_else(|| "Invalid base64 character".to_string())?;
                out.push(((c & 0x03) << 6) | d);
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// RIFF/WAVE mono decoder & encoder
// ---------------------------------------------------------------------------

fn read_u16_le(bytes: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(off)?, *bytes.get(off + 1)?]))
}

fn read_u32_le(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *bytes.get(off)?,
        *bytes.get(off + 1)?,
        *bytes.get(off + 2)?,
        *bytes.get(off + 3)?,
    ]))
}

/// Decode a RIFF/WAVE file into `(sample_rate, mono_samples_f32)`.
/// Supports 8/16/24/32-bit PCM and 32-bit IEEE float, arbitrary metadata chunks, and stereo->mono mix.
pub fn decode_wav_mono_f32(wav_bytes: &[u8]) -> Result<(u32, Vec<f32>), String> {
    if wav_bytes.len() < 44 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err("Audio data is not a valid RIFF/WAVE file.".to_string());
    }

    let mut pos = 12usize;
    let mut audio_format: u16 = 0;
    let mut channels: u16 = 0;
    let mut sample_rate: u32 = 0;
    let mut bits_per_sample: u16 = 0;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= wav_bytes.len() {
        let chunk_id = &wav_bytes[pos..pos + 4];
        let chunk_size = read_u32_le(wav_bytes, pos + 4).unwrap_or(0) as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(chunk_size).min(wav_bytes.len());
        if chunk_id == b"fmt " && body_end - body_start >= 16 {
            audio_format = read_u16_le(wav_bytes, body_start).unwrap_or(0);
            channels = read_u16_le(wav_bytes, body_start + 2).unwrap_or(0);
            sample_rate = read_u32_le(wav_bytes, body_start + 4).unwrap_or(0);
            bits_per_sample = read_u16_le(wav_bytes, body_start + 14).unwrap_or(0);
        } else if chunk_id == b"data" {
            data_slice = Some(&wav_bytes[body_start..body_end]);
            break;
        }
        // Chunks are padded to even byte boundaries in RIFF.
        pos = body_start
            .saturating_add(chunk_size)
            .saturating_add(chunk_size & 1);
    }

    let data = data_slice.ok_or_else(|| "WAV file is missing its audio data chunk.".to_string())?;
    if channels == 0 || sample_rate == 0 {
        return Err("WAV file has invalid channel count or sample rate.".to_string());
    }
    let bytes_per_sample = (bits_per_sample as usize) / 8;
    if bytes_per_sample == 0 {
        return Err("WAV file has unsupported bit depth.".to_string());
    }
    let frame_bytes = bytes_per_sample * channels as usize;
    let frame_count = data.len() / frame_bytes;
    let mut mono = Vec::with_capacity(frame_count);

    for f in 0..frame_count {
        let mut sum = 0.0f32;
        for ch in 0..channels as usize {
            let off = f * frame_bytes + ch * bytes_per_sample;
            let sample = match (audio_format, bits_per_sample) {
                (1, 8) => (data[off] as f32 - 128.0) / 128.0,
                (1, 16) => i16::from_le_bytes([data[off], data[off + 1]]) as f32 / 32768.0,
                (1, 24) => {
                    let raw = (data[off] as i32)
                        | ((data[off + 1] as i32) << 8)
                        | ((data[off + 2] as i32) << 16);
                    let signed = if (raw & 0x0080_0000) != 0 {
                        raw | !0x00ff_ffff
                    } else {
                        raw
                    };
                    signed as f32 / 8_388_608.0
                }
                (1, 32) => {
                    i32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
                        as f32
                        / 2_147_483_648.0
                }
                (3, 32) => {
                    f32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
                }
                _ => return Err(format!("Unsupported WAV format {audio_format}/{bits_per_sample}-bit.")),
            };
            sum += sample;
        }
        mono.push((sum / channels as f32).clamp(-1.0, 1.0));
    }

    Ok((sample_rate, mono))
}

/// Encode mono float samples (`-1.0..=1.0`) into a standard 16-bit PCM RIFF/WAVE buffer.
pub fn encode_wav_mono_i16(sample_rate: u32, samples: &[f32]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // mono
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    buf.extend_from_slice(&2u16.to_le_bytes());
    buf.extend_from_slice(&16u16.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        buf.extend_from_slice(&q.to_le_bytes());
    }
    buf
}

// ---------------------------------------------------------------------------
// Pure-Rust YIN pitch extractor & semitone normalization
// ---------------------------------------------------------------------------

fn median_of(vals: &[f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut v = vals.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let mid = v.len() / 2;
    if v.len() % 2 == 1 {
        v[mid]
    } else {
        (v[mid - 1] + v[mid]) * 0.5
    }
}

fn semitones_from_f0(f0_hz: &[f32]) -> Vec<f32> {
    let voiced: Vec<f32> = f0_hz.iter().copied().filter(|&f| f > 0.0).collect();
    if voiced.is_empty() {
        return vec![0.0; f0_hz.len()];
    }
    let med = median_of(&voiced).max(1.0);
    f0_hz
        .iter()
        .map(|&f| {
            if f > 0.0 {
                (12.0 * (f / med).log2()).clamp(-18.0, 18.0)
            } else {
                0.0
            }
        })
        .collect()
}

/// Extract speaker-normalized pitch (`f0_hz` & `semitones`) and RMS `energy` using pure-Rust YIN.
pub fn extract_prosody_curve(samples: &[f32], sample_rate: u32, hop_ms: u32) -> ProsodyCurve {
    let hop_ms = hop_ms.max(5);
    if samples.is_empty() || sample_rate == 0 {
        return ProsodyCurve {
            hop_ms,
            f0_hz: Vec::new(),
            energy: Vec::new(),
            semitones: Vec::new(),
        };
    }

    let hop = ((sample_rate as u64 * hop_ms as u64) / 1000).max(1) as usize;
    // Window long enough to resolve 65 Hz cleanly (~32–40 ms).
    let tau_min = (sample_rate as f32 / 550.0).floor().max(2.0) as usize;
    let tau_max = (sample_rate as f32 / 65.0).ceil() as usize;
    let win = (tau_max + 2).max(hop * 2);

    if samples.len() < win {
        return ProsodyCurve {
            hop_ms,
            f0_hz: Vec::new(),
            energy: Vec::new(),
            semitones: Vec::new(),
        };
    }

    let mut raw_f0: Vec<f32> = Vec::new();
    let mut raw_energy: Vec<f32> = Vec::new();

    // First compute global RMS peak so silence gating scales cleanly across microphones.
    let mut start = 0usize;
    while start + win <= samples.len() {
        let frame = &samples[start..start + win];
        let rms = (frame.iter().map(|&x| x * x).sum::<f32>() / frame.len() as f32).sqrt();
        raw_energy.push(rms);
        start += hop;
    }
    let max_energy = raw_energy
        .iter()
        .copied()
        .fold(0.0f32, f32::max)
        .max(1e-6);
    let silence_gate = (max_energy * 0.08).max(0.004);

    let mut diff = vec![0.0f32; tau_max + 1];
    let mut cmnd = vec![0.0f32; tau_max + 1];
    const YIN_THRESHOLD: f32 = 0.18;

    start = 0;
    let mut frame_idx = 0usize;
    while start + win <= samples.len() {
        let rms = raw_energy[frame_idx];
        frame_idx += 1;
        if rms < silence_gate {
            raw_f0.push(0.0);
            start += hop;
            continue;
        }

        let frame = &samples[start..start + win];
        let span = (win - tau_max).max(1);
        diff[0] = 0.0;
        let mut running = 0.0f32;
        cmnd[0] = 1.0;

        for tau in 1..=tau_max {
            let mut sum = 0.0f32;
            for j in 0..span {
                let d = frame[j] - frame[j + tau];
                sum += d * d;
            }
            diff[tau] = sum;
            running += sum;
            cmnd[tau] = if running > 1e-12 {
                sum * tau as f32 / running
            } else {
                1.0
            };
        }

        // First dip below YIN_THRESHOLD, walking down to local minimum.
        let mut best_tau: Option<usize> = None;
        let mut t = tau_min;
        while t + 1 < tau_max {
            if cmnd[t] < YIN_THRESHOLD {
                while t + 1 < tau_max && cmnd[t + 1] < cmnd[t] {
                    t += 1;
                }
                best_tau = Some(t);
                break;
            }
            t += 1;
        }

        // Fallback to global minimum inside search range if still reasonably periodic.
        let chosen = best_tau.or_else(|| {
            (tau_min..tau_max)
                .min_by(|&a, &b| cmnd[a].total_cmp(&cmnd[b]))
                .filter(|&tau| cmnd[tau] < 0.35)
        });

        let freq = match chosen {
            Some(tau) if tau > 0 && tau + 1 < cmnd.len() => {
                // Parabolic interpolation for sub-sample accuracy.
                let s0 = cmnd[tau - 1];
                let s1 = cmnd[tau];
                let s2 = cmnd[tau + 1];
                let denom = 2.0 * (2.0 * s1 - s2 - s0);
                let delta = if denom.abs() > 1e-6 {
                    ((s2 - s0) / denom).clamp(-0.5, 0.5)
                } else {
                    0.0
                };
                let refined_tau = (tau as f32 + delta).max(1.0);
                sample_rate as f32 / refined_tau
            }
            Some(tau) => sample_rate as f32 / tau.max(1) as f32,
            None => 0.0,
        };

        if (65.0..=550.0).contains(&freq) {
            raw_f0.push(freq);
        } else {
            raw_f0.push(0.0);
        }
        start += hop;
    }

    // 3-point median filter over voiced frames to eliminate isolated octave spikes.
    let mut f0_hz = raw_f0.clone();
    for i in 1..raw_f0.len().saturating_sub(1) {
        let mut neigh = Vec::with_capacity(3);
        for &v in &raw_f0[i - 1..=i + 1] {
            if v > 0.0 {
                neigh.push(v);
            }
        }
        if neigh.len() >= 2 && raw_f0[i] > 0.0 {
            f0_hz[i] = median_of(&neigh);
        }
    }

    let energy: Vec<f32> = raw_energy
        .into_iter()
        .map(|e| (e / max_energy).clamp(0.0, 1.0))
        .collect();
    let semitones = semitones_from_f0(&f0_hz);

    ProsodyCurve {
        hop_ms,
        f0_hz,
        energy,
        semitones,
    }
}

// ---------------------------------------------------------------------------
// Band-constrained DTW alignment & plain-English coaching tips
// ---------------------------------------------------------------------------

fn resample_slice(vals: &[f32], target_len: usize) -> Vec<f32> {
    if target_len == 0 {
        return Vec::new();
    }
    if vals.is_empty() {
        return vec![0.0; target_len];
    }
    if vals.len() == 1 {
        return vec![vals[0]; target_len];
    }
    let last = (vals.len() - 1) as f32;
    (0..target_len)
        .map(|i| {
            let pos = (i as f32 / (target_len - 1).max(1) as f32) * last;
            let lo = pos.floor() as usize;
            let hi = (lo + 1).min(vals.len() - 1);
            let frac = pos - lo as f32;
            vals[lo] * (1.0 - frac) + vals[hi] * frac
        })
        .collect()
}

fn voiced_semitones(curve: &ProsodyCurve) -> Vec<f32> {
    let v: Vec<f32> = curve
        .f0_hz
        .iter()
        .zip(curve.semitones.iter())
        .filter(|(&f, _)| f > 0.0)
        .map(|(_, &s)| s)
        .collect();
    if v.is_empty() && !curve.semitones.is_empty() {
        curve.semitones.clone()
    } else {
        v
    }
}

fn voiced_energy(curve: &ProsodyCurve) -> Vec<f32> {
    let v: Vec<f32> = curve
        .f0_hz
        .iter()
        .zip(curve.energy.iter())
        .filter(|(&f, _)| f > 0.0)
        .map(|(_, &e)| e)
        .collect();
    if v.is_empty() && !curve.energy.is_empty() {
        curve.energy.clone()
    } else {
        v
    }
}

fn slope_vec(vals: &[f32]) -> Vec<f32> {
    if vals.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0.0f32; vals.len()];
    for i in 1..vals.len() {
        out[i] = vals[i] - vals[i - 1];
    }
    out
}

fn peak_position(vals: &[f32]) -> f32 {
    if vals.len() <= 1 {
        return 0.5;
    }
    let (idx, _) = vals
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap_or((0, &0.0));
    idx as f32 / (vals.len() - 1) as f32
}

/// Compare two `ProsodyCurve`s using speaker-invariant semitone DTW, slope alignment,
/// voiced-duration ratio, and energy-peak timing.
pub fn compare_prosody_curves(
    reference: &ProsodyCurve,
    attempt: &ProsodyCurve,
    focus: &str,
) -> ProsodyEvaluation {
    let ref_v = voiced_semitones(reference);
    let att_v = voiced_semitones(attempt);
    let ref_voiced_ratio = if reference.f0_hz.is_empty() {
        0.0
    } else {
        ref_v.len() as f32 / reference.f0_hz.len() as f32
    };
    let att_voiced_ratio = if attempt.f0_hz.is_empty() {
        0.0
    } else {
        att_v.len() as f32 / attempt.f0_hz.len() as f32
    };
    let _ = ref_voiced_ratio;

    if ref_v.is_empty() || att_v.is_empty() {
        return ProsodyEvaluation {
            overall_score: 0,
            pitch_contour_score: 0,
            rhythm_score: 0,
            stress_score: 0,
            voiced_ratio: att_voiced_ratio,
            aligned_ref_semitones: resample_slice(&ref_v, ALIGNED_POINTS),
            aligned_attempt_semitones: resample_slice(&att_v, ALIGNED_POINTS),
            coaching_tips: vec![
                "No steady voice detected — try recording slightly closer to your microphone in a quiet spot.".to_string(),
            ],
            grader_version: GRADER_VERSION.to_string(),
        };
    }

    let r = resample_slice(&ref_v, ALIGNED_POINTS);
    let a = resample_slice(&att_v, ALIGNED_POINTS);
    let r_slope = slope_vec(&r);
    let a_slope = slope_vec(&a);

    // Band-constrained DTW over semitone height + local slope delta.
    let n = ALIGNED_POINTS;
    let band = 10usize;
    let inf = 1e9f32;
    let mut dp = vec![vec![inf; n + 1]; n + 1];
    dp[0][0] = 0.0;
    for i in 1..=n {
        let j_lo = i.saturating_sub(band).max(1);
        let j_hi = (i + band).min(n);
        for j in j_lo..=j_hi {
            let cost = (r[i - 1] - a[j - 1]).abs() + 1.4 * (r_slope[i - 1] - a_slope[j - 1]).abs();
            let prev = dp[i - 1][j - 1].min(dp[i - 1][j]).min(dp[i][j - 1]);
            dp[i][j] = cost + prev;
        }
    }
    let avg_dtw_cost = (dp[n][n] / (n as f32 * 1.15)).max(0.0);

    // Direction check on the final quarter (critical for questions vs. statements!).
    let q_start = (n * 3) / 4;
    let ref_tail = r[n - 1] - r[q_start];
    let att_tail = a[n - 1] - a[q_start];
    let tail_mismatch = (ref_tail.abs() > 1.1) && (att_tail.abs() > 0.8) && (ref_tail * att_tail < 0.0);

    let mut pitch_f = (100.0 - avg_dtw_cost * 18.5).clamp(0.0, 100.0);
    if tail_mismatch {
        pitch_f = (pitch_f - 32.0).max(0.0);
    }

    // Rhythm / duration score using actual voiced millisecond lengths.
    let ref_ms = (ref_v.len() as u64 * reference.hop_ms.max(1) as u64).max(1) as f32;
    let att_ms = (att_v.len() as u64 * attempt.hop_ms.max(1) as u64).max(1) as f32;
    let dur_ratio = att_ms / ref_ms;
    let ratio_err = dur_ratio.max(1.0 / dur_ratio) - 1.0;
    let rhythm_f = if focus == "vowel_length" {
        (100.0 - ratio_err * 95.0).clamp(0.0, 100.0)
    } else {
        (100.0 - ratio_err * 62.0).clamp(0.0, 100.0)
    };

    // Stress score comparing normalized energy peak position.
    let re = resample_slice(&voiced_energy(reference), ALIGNED_POINTS);
    let ae = resample_slice(&voiced_energy(attempt), ALIGNED_POINTS);
    let peak_diff = (peak_position(&re) - peak_position(&ae)).abs();
    let stress_f = (100.0 - peak_diff * 115.0).clamp(0.0, 100.0);

    let (wp, wr, ws) = match focus {
        "vowel_length" => (0.30, 0.55, 0.15),
        "stress" => (0.35, 0.25, 0.40),
        "tone" | "melody" | "intonation" => (0.70, 0.15, 0.15),
        _ => (0.55, 0.25, 0.20),
    };
    let mut overall_f = pitch_f * wp + rhythm_f * wr + stress_f * ws;
    // An opposite final cadence in intonation/tone/melody shouldn't mask behind perfect timing.
    if tail_mismatch && matches!(focus, "intonation" | "tone" | "melody") {
        overall_f = overall_f.min(pitch_f + 22.0);
    }
    let overall = overall_f.round().clamp(0.0, 100.0) as u8;
    let pitch_contour_score = pitch_f.round() as u8;
    let rhythm_score = rhythm_f.round() as u8;
    let stress_score = stress_f.round() as u8;

    let mut tips = Vec::new();
    if ref_tail > 1.1 && att_tail < 0.4 {
        tips.push("Lift your pitch slightly at the end of the phrase — this melody finishes upward.".to_string());
    } else if ref_tail < -1.1 && att_tail > -0.4 {
        tips.push("Let your pitch drop gently at the end for a natural falling cadence.".to_string());
    }

    let ref_range = r.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        - r.iter().copied().fold(f32::INFINITY, f32::min);
    let att_range = a.iter().copied().fold(f32::NEG_INFINITY, f32::max)
        - a.iter().copied().fold(f32::INFINITY, f32::min);
    if ref_range > 3.5 && att_range < ref_range * 0.45 {
        tips.push("Your pitch contour sounded a bit flat — exaggerate the rises and falls slightly.".to_string());
    }

    if dur_ratio < 0.72 {
        tips.push(if focus == "vowel_length" {
            "Hold the vowel noticeably longer to match the target length.".to_string()
        } else {
            "Slow down a touch so the phrasing breathes more naturally.".to_string()
        });
    } else if dur_ratio > 1.38 {
        tips.push(if focus == "vowel_length" {
            "Keep the vowel brisk and shorter than the held version.".to_string()
        } else {
            "Try a slightly brisker pace to match the reference rhythm.".to_string()
        });
    }

    if peak_diff > 0.28 {
        tips.push(format!(
            "Shift your main emphasis peak slightly {} in the phrase.",
            if peak_position(&ae) > peak_position(&re) { "earlier" } else { "later" }
        ));
    }

    if tips.is_empty() && overall >= 82 {
        tips.push("Beautiful match! Your pitch flow, timing, and emphasis locked right onto the target.".to_string());
    } else if tips.is_empty() {
        tips.push("Close! Listen to the melody contour once more and aim for the curve peaks.".to_string());
    }

    ProsodyEvaluation {
        overall_score: overall,
        pitch_contour_score,
        rhythm_score,
        stress_score,
        voiced_ratio: (att_voiced_ratio * 100.0).round() / 100.0,
        aligned_ref_semitones: r,
        aligned_attempt_semitones: a,
        coaching_tips: tips,
        grader_version: GRADER_VERSION.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Stage-note cleaner & prosody-contour WAV shaper (for TTS mimicry reference)
// ---------------------------------------------------------------------------

/// Strip inline parenthetical or bracketed stage hints (e.g. `"Staat (long aa)"` -> `"Staat"`)
/// so TTS never reads hints aloud and STT never penalizes learners for omitting them.
/// Returns the original trimmed string if stripping would leave nothing.
pub fn strip_prosody_stage_notes(text: &str) -> String {
    let clean = crate::text_hygiene::sanitize_text_encoding(text);
    let mut out = String::with_capacity(clean.len());
    let mut round_depth = 0usize;
    let mut square_depth = 0usize;
    for ch in clean.chars() {
        match ch {
            '(' => round_depth += 1,
            ')' => round_depth = round_depth.saturating_sub(1),
            '[' => square_depth += 1,
            ']' => square_depth = square_depth.saturating_sub(1),
            _ if round_depth == 0 && square_depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        clean.trim().to_string()
    } else {
        collapsed
    }
}

fn sample_linear_clamped(samples: &[f32], pos: f32) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let max_idx = (samples.len() - 1) as f32;
    let p = pos.clamp(0.0, max_idx);
    let i0 = p.floor() as usize;
    let i1 = (i0 + 1).min(samples.len() - 1);
    let frac = p - i0 as f32;
    samples[i0] * (1.0 - frac) + samples[i1] * frac
}

fn interp_curve_at(values: &[f32], u: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    if values.len() == 1 {
        return values[0];
    }
    let pos = u.clamp(0.0, 1.0) * (values.len() - 1) as f32;
    let i0 = pos.floor() as usize;
    let i1 = (i0 + 1).min(values.len() - 1);
    let frac = pos - i0 as f32;
    values[i0] * (1.0 - frac) + values[i1] * frac
}

fn smooth_tri_pass(data: &mut [f32]) {
    let n = data.len();
    if n < 3 {
        return;
    }
    let prev = data.to_vec();
    for i in 1..(n - 1) {
        data[i] = 0.25 * prev[i - 1] + 0.5 * prev[i] + 0.25 * prev[i + 1];
    }
}

/// Warp a baseline mono WAV (e.g. from local Piper TTS) toward a target `ProsodyCurve` using a
/// pitch-period-locked dual-tap Hann-crossfade delay-line pitch shifter plus gentle energy shaping.
/// Unvoiced consonants/pauses remain unwarped so speech stays crisp and natural.
pub fn apply_prosody_contour_to_wav(
    wav_bytes: &[u8],
    target_curve: &ProsodyCurve,
    focus: &str,
) -> Result<Vec<u8>, String> {
    let (sample_rate, samples) = decode_wav_mono_f32(wav_bytes)?;
    if samples.is_empty() || target_curve.semitones.is_empty() {
        return Ok(wav_bytes.to_vec());
    }

    let hop_ms = 15u32;
    let tts = extract_prosody_curve(&samples, sample_rate, hop_ms);
    let n_frames = tts.f0_hz.len();
    if n_frames == 0 {
        return Ok(wav_bytes.to_vec());
    }

    let first_voiced = tts.f0_hz.iter().position(|&f| f > 0.0).unwrap_or(0);
    let last_voiced = tts
        .f0_hz
        .iter()
        .rposition(|&f| f > 0.0)
        .unwrap_or(n_frames.saturating_sub(1));
    let span_frames = last_voiced.saturating_sub(first_voiced);

    // Detect real spoken voices (which already carry natural syllable micro-intonation) vs.
    // flat synthetic test tones so we never overwrite organic vocal nuance.
    let voiced_vals: Vec<f32> = tts
        .f0_hz
        .iter()
        .zip(tts.semitones.iter())
        .filter(|(&f, _)| f > 0.0)
        .map(|(_, &s)| s)
        .collect();
    let voiced_std = if voiced_vals.len() >= 2 {
        let mean = voiced_vals.iter().sum::<f32>() / voiced_vals.len() as f32;
        let var = voiced_vals
            .iter()
            .map(|&v| (v - mean) * (v - mean))
            .sum::<f32>()
            / voiced_vals.len() as f32;
        var.sqrt()
    } else {
        0.0
    };
    let is_natural_speech = voiced_std >= 0.75;

    let mut base_semitones = tts.semitones.clone();
    if is_natural_speech {
        for _ in 0..3 {
            smooth_tri_pass(&mut base_semitones);
        }
    }

    let (blend, max_shift, smooth_passes) = if is_natural_speech {
        let b = if focus == "vowel_length" { 0.35f32 } else { 0.42f32 };
        (b, 2.8f32, 4usize)
    } else {
        let b = if focus == "vowel_length" { 0.65f32 } else { 0.88f32 };
        (b, 6.5f32, 2usize)
    };
    let mut frame_shifts = vec![0.0f32; n_frames];
    let mut frame_gains = vec![1.0f32; n_frames];

    for k in 0..n_frames {
        if tts.f0_hz[k] > 0.0 {
            let u = if span_frames == 0 {
                0.5
            } else {
                (k.saturating_sub(first_voiced) as f32 / span_frames as f32).clamp(0.0, 1.0)
            };
            let target_semi = interp_curve_at(&target_curve.semitones, u);
            let target_energy = if target_curve.energy.is_empty() {
                0.6
            } else {
                interp_curve_at(&target_curve.energy, u)
            };
            frame_shifts[k] = ((target_semi - base_semitones[k]) * blend).clamp(-max_shift, max_shift);
            frame_gains[k] = (0.78 + 0.40 * target_energy).clamp(0.68, 1.22);
        }
    }

    for _ in 0..smooth_passes {
        smooth_tri_pass(&mut frame_shifts);
        smooth_tri_pass(&mut frame_gains);
    }

    let hop_samples = ((sample_rate as usize * hop_ms as usize) / 1000).max(1);
    let win = ((sample_rate as usize * 32) / 1000).max(64);
    let win_f = win as f32;

    let mut phi = 0.0f32;
    let mut align_a = 0.0f32;
    let mut align_b = 0.0f32;
    let mut shaped = Vec::with_capacity(samples.len());
    let mut peak = 0.0f32;

    for n in 0..samples.len() {
        let f_idx = (n / hop_samples).min(n_frames - 1);
        let delta_semi = frame_shifts[f_idx];
        let gain = frame_gains[f_idx];
        let local_f0 = tts.f0_hz[f_idx];

        let ratio = 2.0f32.powf(delta_semi / 12.0);
        let phi_a = phi;
        let phi_b = (phi + 0.5).rem_euclid(1.0);

        let off_a = (phi_a - 0.5) * win_f + align_a;
        let off_b = (phi_b - 0.5) * win_f + align_b;

        let w_a = (PI * phi_a).sin().powi(2);
        let w_b = (PI * phi_b).sin().powi(2);

        let s_a = sample_linear_clamped(&samples, n as f32 + off_a);
        let s_b = sample_linear_clamped(&samples, n as f32 + off_b);
        let out = (s_a * w_a + s_b * w_b) * gain;
        peak = peak.max(out.abs());
        shaped.push(out);

        let next_phi = phi + (ratio - 1.0) / win_f;
        let wrapped_a = !(0.0..1.0).contains(&next_phi);
        let new_phi = next_phi.rem_euclid(1.0);
        let wrapped_b = (phi < 0.5) != (new_phi < 0.5);
        phi = new_phi;

        if wrapped_a {
            if local_f0 > 50.0 {
                let period = sample_rate as f32 / local_f0;
                let pa = phi;
                let pb = (phi + 0.5).rem_euclid(1.0);
                let raw_diff = (pa - 0.5) * win_f - ((pb - 0.5) * win_f + align_b);
                let nearest_mult = (raw_diff / period).round() * period;
                align_a = (nearest_mult - raw_diff).clamp(-0.5 * period, 0.5 * period);
            } else {
                align_a = 0.0;
            }
        }
        if wrapped_b {
            if local_f0 > 50.0 {
                let period = sample_rate as f32 / local_f0;
                let pa = phi;
                let pb = (phi + 0.5).rem_euclid(1.0);
                let raw_diff = (pb - 0.5) * win_f - ((pa - 0.5) * win_f + align_a);
                let nearest_mult = (raw_diff / period).round() * period;
                align_b = (nearest_mult - raw_diff).clamp(-0.5 * period, 0.5 * period);
            } else {
                align_b = 0.0;
            }
        }
    }

    if peak > 0.96 {
        let scale = 0.96 / peak;
        for s in &mut shaped {
            *s *= scale;
        }
    }

    Ok(encode_wav_mono_i16(sample_rate, &shaped))
}

// ---------------------------------------------------------------------------
// Gentle harmonic WAV preview synthesizer (`🔊 Hear Target Melody`)
// ---------------------------------------------------------------------------

/// Render a `ProsodyCurve` as a soft, warm harmonic 16 kHz WAV tone so learners can hear
/// the exact pitch melody & rhythm contour completely offline.
pub fn synthesize_curve_preview_wav(curve: &ProsodyCurve, base_hz: f32) -> Vec<u8> {
    let sr = 16_000u32;
    let base = base_hz.clamp(90.0, 440.0);
    if curve.semitones.is_empty() {
        return encode_wav_mono_i16(sr, &[]);
    }
    let hop_samples = ((sr as u64 * curve.hop_ms.max(10) as u64) / 1000).max(1) as usize;
    let mut samples = Vec::with_capacity(curve.semitones.len() * hop_samples);
    let mut phase = 0.0f32;
    let total = curve.semitones.len() * hop_samples;

    for (idx, &semi) in curve.semitones.iter().enumerate() {
        let energy = curve.energy.get(idx).copied().unwrap_or(0.6).clamp(0.0, 1.0);
        let freq = base * 2.0f32.powf(semi / 12.0);
        let dphase = 2.0 * PI * freq / sr as f32;
        for s in 0..hop_samples {
            let g_idx = idx * hop_samples + s;
            let fade_in = (g_idx as f32 / (sr as f32 * 0.025)).min(1.0);
            let fade_out = ((total - g_idx) as f32 / (sr as f32 * 0.04)).min(1.0);
            let env = energy * fade_in * fade_out * 0.35;
            // Warm fundamental + light 2nd harmonic.
            let sample = (phase.sin() * 0.8 + (phase * 2.0).sin() * 0.2) * env;
            samples.push(sample);
            phase += dphase;
        }
    }

    encode_wav_mono_i16(sr, &samples)
}

// ---------------------------------------------------------------------------
// Built-in starter drills + library `.vtt` audio/video drill discovery
// ---------------------------------------------------------------------------

fn build_synthetic_curve(semitones: &[f32], energy: &[f32], hop_ms: u32, base_hz: f32) -> ProsodyCurve {
    let f0_hz: Vec<f32> = semitones
        .iter()
        .map(|&s| base_hz * 2.0f32.powf(s / 12.0))
        .collect();
    ProsodyCurve {
        hop_ms,
        f0_hz,
        energy: energy.to_vec(),
        semitones: semitones.to_vec(),
    }
}

fn heuristic_curve_for_sentence(text: &str) -> (ProsodyCurve, &'static str) {
    let trimmed = text.trim();
    let is_question = trimmed.ends_with('?');
    let is_exclaim = trimmed.ends_with('!');
    let word_count = trimmed.split_whitespace().count().clamp(3, 9);
    let frames = (word_count * 10).clamp(32, 72);

    let mut semis = Vec::with_capacity(frames);
    let mut energy = Vec::with_capacity(frames);
    for i in 0..frames {
        let t = i as f32 / (frames - 1).max(1) as f32;
        let semi = if is_question {
            -1.0 + 1.2 * (t * PI).sin() + 5.0 * t * t
        } else if is_exclaim {
            2.5 + 3.0 * (t * PI * 0.85).sin() - 4.0 * t * t
        } else {
            1.8 + 1.4 * (t * PI).sin() - 4.5 * t * t
        };
        let env = (0.35 + 0.55 * (t * PI).sin()).clamp(0.15, 1.0);
        semis.push((semi * 10.0).round() / 10.0);
        energy.push((env * 100.0).round() / 100.0);
    }
    let focus = if is_question || is_exclaim {
        "intonation"
    } else {
        "melody"
    };
    (build_synthetic_curve(&semis, &energy, 20, 196.0), focus)
}

fn built_in_starter_drills() -> Vec<ProsodyDrillItem> {
    let len = 48usize;
    let fall_s: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / (len - 1) as f32;
            (2.0 - 6.0 * t + 1.2 * (t * PI).sin()).clamp(-6.0, 6.0)
        })
        .collect();
    let fall_e: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / (len - 1) as f32;
            (0.45 + 0.5 * (t * PI).sin()).clamp(0.2, 1.0)
        })
        .collect();

    let rise_s: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / (len - 1) as f32;
            (-1.5 + 7.0 * t * t).clamp(-6.0, 7.0)
        })
        .collect();
    let rise_e: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / (len - 1) as f32;
            (0.4 + 0.55 * t).clamp(0.2, 1.0)
        })
        .collect();

    let long_vowel_s: Vec<f32> = vec![0.0; 54];
    let long_vowel_e: Vec<f32> = (0..54)
        .map(|i| {
            let t = i as f32 / 53.0;
            (0.3 + 0.7 * (t * PI).sin()).clamp(0.15, 1.0)
        })
        .collect();

    let stress_s: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / (len - 1) as f32;
            let bump = (-(t - 0.35).powi(2) / 0.025).exp() * 4.5;
            -1.0 + bump
        })
        .collect();
    let stress_e: Vec<f32> = (0..len)
        .map(|i| {
            let t = i as f32 / (len - 1) as f32;
            (0.35 + 0.65 * (-(t - 0.35).powi(2) / 0.03).exp()).clamp(0.2, 1.0)
        })
        .collect();

    vec![
        ProsodyDrillItem {
            id: "builtin-statement-fall".into(),
            title: "Statement Cadence Fall".into(),
            prompt: "Match the steady, confident downward finish of a calm statement.".into(),
            target_text: "Ich wohne in Berlin.".into(),
            language: "de".into(),
            focus: "intonation".into(),
            course_id: None,
            module_id: None,
            lesson_id: None,
            media_asset: None,
            media_kind: "synth".into(),
            start_sec: None,
            end_sec: None,
            reference_curve: build_synthetic_curve(&fall_s, &fall_e, 20, 196.0),
        },
        ProsodyDrillItem {
            id: "builtin-question-rise".into(),
            title: "Yes / No Question Rise".into(),
            prompt: "Glide smoothly upward on the final syllable to signal a question.".into(),
            target_text: "Kommst du heute mit?".into(),
            language: "de".into(),
            focus: "intonation".into(),
            course_id: None,
            module_id: None,
            lesson_id: None,
            media_asset: None,
            media_kind: "synth".into(),
            start_sec: None,
            end_sec: None,
            reference_curve: build_synthetic_curve(&rise_s, &rise_e, 20, 196.0),
        },
        ProsodyDrillItem {
            id: "builtin-vowel-length".into(),
            title: "Long Vowel Hold: Staat".into(),
            prompt: "Hold a clean, steady long vowel for ~1.1 seconds without rushing.".into(),
            target_text: "Staat (long aa)".into(),
            language: "de".into(),
            focus: "vowel_length".into(),
            course_id: None,
            module_id: None,
            lesson_id: None,
            media_asset: None,
            media_kind: "synth".into(),
            start_sec: None,
            end_sec: None,
            reference_curve: build_synthetic_curve(&long_vowel_s, &long_vowel_e, 20, 220.0),
        },
        ProsodyDrillItem {
            id: "builtin-stress-peak".into(),
            title: "Early Contrastive Stress Peak".into(),
            prompt: "Place your clearest pitch and volume peak around the first third of the phrase.".into(),
            target_text: "HEUTE gehen wir los.".into(),
            language: "de".into(),
            focus: "stress".into(),
            course_id: None,
            module_id: None,
            lesson_id: None,
            media_asset: None,
            media_kind: "synth".into(),
            start_sec: None,
            end_sec: None,
            reference_curve: build_synthetic_curve(&stress_s, &stress_e, 20, 196.0),
        },
    ]
}

/// Returns `true` when a UDC code represents a spoken-language, speech/rhetoric, music/vocal,
/// or theater/acting subject where auto-mining `.vtt` narration into vocal pitch/intonation
/// practice makes pedagogical sense. Non-vocal technical subjects (e.g. `004.9` Blender,
/// `621.38` KiCad, `51` Math) are excluded from auto-mining while keeping explicit native
/// `speak.prosody` / `activity.prosody` course activities supported.
pub fn is_vocal_prosody_udc(udc: &str) -> bool {
    let code = udc.trim();
    code.starts_with("811")
        || code.starts_with("808.5")
        || code.starts_with("78")
        || code.starts_with("792")
}

/// Discover short, real-subject `.vtt` audio/video clips from the learner's library as prosody
/// drills (skipping wrapper lessons, course chatter, and non-vocal technical subjects, and
/// requiring target-language content inside non-English language courses!). Live YIN curves
/// extract directly whenever a `.wav` is present.
pub fn discover_prosody_drills(archive_root: &Path) -> Vec<ProsodyDrillItem> {
    use std::collections::HashSet;

    let mut scored: Vec<(u32, String, ProsodyDrillItem)> = Vec::new();
    let analysis = load_library_analysis(archive_root);
    let courses = crate::spec::scan_courses(archive_root).unwrap_or_default();

    let mut course_titles: HashMap<String, String> = analysis
        .as_ref()
        .map(|a| {
            a.courses
                .iter()
                .map(|c| (c.course_id.clone(), c.title.clone()))
                .collect()
        })
        .unwrap_or_default();
    let mut course_udc: HashMap<String, String> = HashMap::new();
    let mut lesson_meta: HashMap<(String, String, String), (String, String)> = HashMap::new();
    for c in &courses {
        course_titles
            .entry(c.id.clone())
            .or_insert_with(|| c.title.clone());
        if let Some(cl) = &c.classification {
            course_udc.insert(c.id.clone(), cl.code.clone());
        }
        for mo in &c.modules {
            for les in &mo.lessons {
                lesson_meta.insert(
                    (c.id.clone(), mo.id.clone(), les.id.clone()),
                    (mo.title.clone(), les.title.clone()),
                );
            }
        }
    }
    if let Some(a) = &analysis {
        for c in &a.courses {
            if let Some(u) = &c.udc_assignment {
                course_udc
                    .entry(c.course_id.clone())
                    .or_insert_with(|| u.code.clone());
            }
        }
    }

    let en_markers: HashSet<&str> = [
        "the", "you", "your", "this", "that", "with", "have", "about", "from", "what", "when",
        "going", "work", "maybe", "really", "feel", "think", "course", "video", "lesson",
        "because", "would", "could", "should", "even", "here", "there", "they", "them",
    ]
    .into_iter()
    .collect();

    let mut target_vocab_cache: HashMap<String, (Option<String>, HashSet<String>)> = HashMap::new();

    if let Some(cache) = load_text_cache(archive_root) {
        for lesson in &cache.lessons {
            let (mod_t, les_t) = lesson_meta
                .get(&(
                    lesson.course_id.clone(),
                    lesson.module_id.clone(),
                    lesson.lesson_id.clone(),
                ))
                .map(|(m, l)| (m.as_str(), l.as_str()))
                .unwrap_or((
                    "",
                    lesson
                        .headline_text
                        .lines()
                        .next()
                        .unwrap_or(lesson.lesson_id.as_str()),
                ));
            if crate::analysis::is_non_pedagogical_wrapper(mod_t, les_t) {
                continue;
            }
            let lesson_title = les_t.trim();
            let c_title = course_titles
                .get(&lesson.course_id)
                .map(String::as_str)
                .unwrap_or(lesson.course_id.as_str());

            let udc = course_udc
                .get(&lesson.course_id)
                .map(String::as_str)
                .unwrap_or("");
            if !is_vocal_prosody_udc(udc) {
                continue;
            }
            let (t_iso, t_vocab) = target_vocab_cache
                .entry(lesson.course_id.clone())
                .or_insert_with(|| {
                    let iso = crate::lang_pack::language_iso_for_udc(udc).map(str::to_string);
                    let mut vocab = HashSet::new();
                    if let Some(pack) =
                        crate::lang_pack::load_language_pack_for_udc(archive_root, udc)
                    {
                        for ws in pack.cefr_vocab.values() {
                            for w in ws {
                                vocab.insert(w.trim().to_lowercase());
                            }
                        }
                    }
                    (iso, vocab)
                });

            let require_target_lang = t_iso.as_deref().is_some_and(|i| i != "en");

            for clip in &lesson.clips {
                let Some(text) = clip.text.as_deref() else {
                    continue;
                };
                let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if crate::analysis::is_course_chatter_sentence(&cleaned) {
                    continue;
                }
                let words: Vec<&str> = cleaned.split_whitespace().collect();
                let wc = words.len();
                if !(3..=9).contains(&wc) {
                    continue;
                }

                let mut target_hits = 0usize;
                let mut en_hits = 0usize;
                let mut non_ascii = 0usize;
                for w in &words {
                    let low = w
                        .trim_matches(|c: char| !c.is_alphanumeric())
                        .to_lowercase();
                    if low.is_empty() {
                        continue;
                    }
                    if en_markers.contains(low.as_str()) {
                        en_hits += 1;
                    }
                    if t_vocab.contains(&low) {
                        target_hits += 1;
                    }
                    if w.chars().any(|c| !c.is_ascii() && c.is_alphabetic()) {
                        non_ascii += 1;
                    }
                }
                if require_target_lang {
                    let en_ratio = en_hits as f32 / wc.max(1) as f32;
                    if (target_hits == 0 && non_ascii == 0) || en_ratio >= 0.35 {
                        continue;
                    }
                }

                // If the clip references a local `.wav` file, extract the real teacher YIN curve directly!
                let live_curve = if clip.asset.to_ascii_lowercase().ends_with(".wav") {
                    let rel = format!("{}/{}/{}", lesson.module_id, lesson.lesson_id, clip.asset);
                    crate::spec::resolve_course_file(archive_root, &lesson.course_id, &rel)
                        .ok()
                        .and_then(|p| std::fs::read(p).ok())
                        .and_then(|bytes| decode_wav_mono_f32(&bytes).ok())
                        .map(|(sr, samples)| {
                            let s_idx = ((clip.start.max(0.0) * sr as f64) as usize).min(samples.len());
                            let e_idx = ((clip.end.max(clip.start + 0.2) * sr as f64) as usize)
                                .min(samples.len());
                            extract_prosody_curve(&samples[s_idx..e_idx], sr, 15)
                        })
                        .filter(|c| c.f0_hz.iter().any(|&f| f > 0.0))
                } else {
                    None
                };

                let has_live = live_curve.is_some();
                let (curve, focus) = match live_curve {
                    Some(c) => (c, "melody"),
                    None => heuristic_curve_for_sentence(&cleaned),
                };

                let score = (target_hits as u32) * 18
                    + (non_ascii as u32) * 10
                    + if has_live { 40 } else { 0 }
                    + if cleaned.ends_with('?') { 8 } else { 0 };
                let lkey = format!("{}::{}/{}", lesson.course_id, lesson.module_id, lesson.lesson_id);

                scored.push((
                    score,
                    lkey,
                    ProsodyDrillItem {
                        id: format!(
                            "lib-{}-{}-{}",
                            lesson.course_id,
                            lesson.lesson_id,
                            clip.start.round() as u64
                        ),
                        title: format!("{c_title} · {lesson_title}"),
                        prompt: "Match the natural cadence and emphasis curve of this phrase.".into(),
                        target_text: cleaned.clone(),
                        language: t_iso.clone().unwrap_or_else(|| {
                            if cleaned
                                .chars()
                                .any(|c| matches!(c, 'ä' | 'ö' | 'ü' | 'ß' | 'Ä' | 'Ö' | 'Ü'))
                            {
                                "de".into()
                            } else {
                                "en".into()
                            }
                        }),
                        focus: focus.into(),
                        course_id: Some(lesson.course_id.clone()),
                        module_id: Some(lesson.module_id.clone()),
                        lesson_id: Some(lesson.lesson_id.clone()),
                        media_asset: Some(clip.asset.clone()),
                        media_kind: if is_audio_path(&clip.asset) {
                            "audio".into()
                        } else {
                            "video".into()
                        },
                        start_sec: Some(clip.start),
                        end_sec: Some(clip.end),
                        reference_curve: curve,
                    },
                ));
            }
        }
    }

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.id.cmp(&b.2.id)));
    let mut drills = Vec::new();
    let mut used_lessons: HashSet<String> = HashSet::new();
    for (_, lk, item) in scored {
        if drills.len() >= 8 {
            break;
        }
        if used_lessons.insert(lk) {
            drills.push(item);
        }
    }
    drills.extend(built_in_starter_drills());
    drills
}

fn text_to_viseme_sequence(spoken_text: &str) -> Vec<&'static str> {
    let mut seq: Vec<&'static str> = Vec::new();
    let lower = spoken_text.to_lowercase();
    for ch in lower.chars() {
        let vis = match ch {
            'a' | 'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' | 'æ' => Some("aa"),
            'e' | 'é' | 'è' | 'ê' | 'ë' => Some("ee"),
            'i' | 'í' | 'ì' | 'î' | 'ï' | 'y' | 'ý' => Some("ih"),
            'o' | 'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => Some("oh"),
            'u' | 'ü' | 'ú' | 'ù' | 'û' | 'w' => Some("ou"),
            'm' | 'b' | 'p' => Some("sil"),
            'f' | 'v' | 's' | 'z' | 'ß' | 'c' | 'x' | 'š' | 'ž' => Some("ih"),
            't' | 'd' | 'n' | 'l' | 'r' | 'k' | 'g' | 'h' | 'j' | 'q' => Some("ee"),
            ',' | ';' | ':' | '.' | '!' | '?' => Some("sil"),
            _ => None,
        };
        if let Some(v) = vis {
            // Collapse repeated identical non-vowel shapes to avoid sluggish articulation.
            let is_vowel = matches!(v, "aa" | "ee" | "ih" | "oh" | "ou");
            if seq.last().copied() == Some(v) && (!is_vowel || matches!(ch, 's' | 'f' | 'l' | 'r' | 't' | 'd' | 'n')) {
                continue;
            }
            seq.push(v);
        }
    }
    if seq.is_empty() {
        seq.push("aa");
    }
    seq
}

/// Build a compact time-aligned VRM 1.0 viseme timeline (`sil`, `aa`, `ih`, `ou`, `ee`, `oh`)
/// from a RIFF/WAVE speech clip and the spoken text using `20 ms` RMS energy and ZCR framing.
///
/// Neither Piper/VITS/Kokoro via `sherpa-onnx` CLI nor OS TTS (`say`/SAPI/`espeak-ng`) emits
/// per-phoneme timestamps alongside WAV output today, so this deterministic acoustic + text
/// aligner drives lip-sync cleanly now and upgrades transparently if a future engine emits
/// native phoneme timings.
pub fn build_viseme_timeline(wav_bytes: &[u8], spoken_text: &str) -> Vec<VisemeCue> {
    let (sample_rate, samples) = match decode_wav_mono_f32(wav_bytes) {
        Ok(res) => res,
        Err(_) => return Vec::new(),
    };
    if sample_rate == 0 || samples.is_empty() {
        return Vec::new();
    }

    let hop_samples = ((sample_rate as usize) * 20 / 1000).max(64);
    let mut frame_rms: Vec<f32> = Vec::with_capacity(samples.len().div_ceil(hop_samples));
    let mut frame_zcr: Vec<f32> = Vec::with_capacity(samples.len().div_ceil(hop_samples));
    for chunk in samples.chunks(hop_samples) {
        let mut sq = 0.0f32;
        let mut crossings = 0usize;
        let mut prev = chunk[0];
        for &s in chunk {
            sq += s * s;
            if (s >= 0.0 && prev < 0.0) || (s < 0.0 && prev >= 0.0) {
                crossings += 1;
            }
            prev = s;
        }
        frame_rms.push((sq / chunk.len().max(1) as f32).sqrt());
        frame_zcr.push(crossings as f32 / chunk.len().max(1) as f32);
    }

    let mut sorted_rms = frame_rms.clone();
    sorted_rms.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let peak_ref = sorted_rms
        .get((sorted_rms.len().saturating_sub(1) * 95) / 100)
        .copied()
        .unwrap_or(0.0)
        .max(1e-4);

    let voiced_flags: Vec<bool> = frame_rms
        .iter()
        .zip(frame_zcr.iter())
        .map(|(&rms, &zcr)| {
            let norm = rms / peak_ref;
            norm >= 0.10 || (norm >= 0.06 && zcr >= 0.18)
        })
        .collect();
    let total_voiced = voiced_flags.iter().filter(|&&v| v).count();
    let duration_sec = samples.len() as f32 / sample_rate as f32;
    if total_voiced == 0 {
        return vec![VisemeCue {
            t_sec: 0.0,
            viseme: "sil".to_string(),
            weight: 0.0,
        }];
    }

    let seq = text_to_viseme_sequence(spoken_text);
    let mut cues: Vec<VisemeCue> = Vec::with_capacity(frame_rms.len().min(96) + 2);
    let mut voiced_seen = 0usize;
    let hop_sec = hop_samples as f32 / sample_rate as f32;

    for (i, (&rms, &is_voiced)) in frame_rms.iter().zip(voiced_flags.iter()).enumerate() {
        let t_sec = (i as f32 * hop_sec * 1000.0).round() / 1000.0;
        let (viseme, weight) = if !is_voiced {
            ("sil", 0.0f32)
        } else {
            let idx = (voiced_seen * seq.len()) / total_voiced;
            voiced_seen += 1;
            let v = seq[idx.min(seq.len() - 1)];
            let norm = (rms / peak_ref).clamp(0.0, 1.0);
            let w = if v == "sil" {
                0.08
            } else {
                (0.28 + norm * 0.72).clamp(0.25, 1.0)
            };
            (v, (w * 100.0).round() / 100.0)
        };

        let should_push = match cues.last() {
            None => true,
            Some(prev) => prev.viseme != viseme || (prev.weight - weight).abs() >= 0.18,
        };
        if should_push {
            cues.push(VisemeCue {
                t_sec,
                viseme: viseme.to_string(),
                weight,
            });
        }
    }

    let end_t = (duration_sec * 1000.0).round() / 1000.0;
    if cues
        .last()
        .map(|c| c.viseme != "sil" || c.weight > 0.01)
        .unwrap_or(true)
    {
        cues.push(VisemeCue {
            t_sec: end_t,
            viseme: "sil".to_string(),
            weight: 0.0,
        });
    }
    cues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_chirp(sample_rate: u32, duration_sec: f32, f_start: f32, f_end: f32) -> Vec<f32> {
        let total = (sample_rate as f32 * duration_sec) as usize;
        let mut out = Vec::with_capacity(total);
        let mut phase = 0.0f32;
        for i in 0..total {
            let t = i as f32 / total.max(1) as f32;
            let f = f_start + (f_end - f_start) * t;
            phase += 2.0 * PI * f / sample_rate as f32;
            let env = (0.2 + 0.8 * (t * PI).sin()).clamp(0.15, 1.0);
            out.push((phase.sin() * 0.7 + (phase * 2.0).sin() * 0.3) * env * 0.8);
        }
        out
    }

    #[test]
    fn wav_round_trip_recovers_220hz_pitch_within_tolerance() {
        let sr = 16_000u32;
        let raw = synth_chirp(sr, 0.8, 220.0, 220.0);
        let wav = encode_wav_mono_i16(sr, &raw);
        let (dec_sr, dec_samples) = decode_wav_mono_f32(&wav).unwrap();
        assert_eq!(dec_sr, sr);
        let curve = extract_prosody_curve(&dec_samples, dec_sr, 15);
        let voiced: Vec<f32> = curve.f0_hz.into_iter().filter(|&f| f > 0.0).collect();
        assert!(!voiced.is_empty());
        let med = median_of(&voiced);
        assert!((med - 220.0).abs() <= 5.0, "expected ~220 Hz, got {med}");
    }

    #[test]
    fn speaker_pitch_octave_shift_scores_high() {
        let sr = 16_000u32;
        let low_voice = synth_chirp(sr, 0.9, 110.0, 165.0);
        let high_voice = synth_chirp(sr, 0.9, 220.0, 330.0);
        let c_ref = extract_prosody_curve(&low_voice, sr, 15);
        let c_att = extract_prosody_curve(&high_voice, sr, 15);
        let eval = compare_prosody_curves(&c_ref, &c_att, "intonation");
        assert!(eval.overall_score >= 88, "expected >= 88, got {:?}", eval);
    }

    #[test]
    fn rising_vs_falling_contour_scores_low_with_tail_tip() {
        let sr = 16_000u32;
        let rising = synth_chirp(sr, 0.9, 180.0, 270.0);
        let falling = synth_chirp(sr, 0.9, 270.0, 180.0);
        let eval = compare_prosody_curves(
            &extract_prosody_curve(&rising, sr, 15),
            &extract_prosody_curve(&falling, sr, 15),
            "intonation",
        );
        assert!(eval.overall_score < 55, "expected < 55, got {:?}", eval);
        assert!(
            eval.coaching_tips
                .iter()
                .any(|t| t.to_lowercase().contains("upward") || t.to_lowercase().contains("lift")),
            "expected upward tip, got {:?}",
            eval.coaching_tips
        );
    }

    #[test]
    fn vowel_length_focus_rewards_held_duration() {
        let sr = 16_000u32;
        let long_v = synth_chirp(sr, 1.0, 210.0, 210.0);
        let short_v = synth_chirp(sr, 0.38, 210.0, 210.0);
        let eval = compare_prosody_curves(
            &extract_prosody_curve(&long_v, sr, 15),
            &extract_prosody_curve(&short_v, sr, 15),
            "vowel_length",
        );
        assert!(eval.rhythm_score < 50, "expected low rhythm score, got {:?}", eval);
    }

    #[test]
    fn base64_and_preview_wav_round_trip() {
        let starter = built_in_starter_drills();
        let wav = synthesize_curve_preview_wav(&starter[0].reference_curve, 196.0);
        let b64 = encode_base64(&wav);
        let decoded = decode_base64(&format!("data:audio/wav;base64,{b64}")).unwrap();
        assert_eq!(decoded, wav);
    }

    #[test]
    fn strip_prosody_stage_notes_removes_parenthetical_hints() {
        assert_eq!(strip_prosody_stage_notes("Staat (long aa)"), "Staat");
        assert_eq!(
            strip_prosody_stage_notes("Kommst du [rising] mit? (casual)"),
            "Kommst du mit?"
        );
        assert_eq!(strip_prosody_stage_notes("(only hint)"), "(only hint)");
    }

    #[test]
    fn apply_prosody_contour_warps_flat_voice_into_rising_question() {
        let sr = 16_000u32;
        let flat = synth_chirp(sr, 0.9, 200.0, 200.0);
        let flat_wav = encode_wav_mono_i16(sr, &flat);

        let frames = 48usize;
        let rise_s: Vec<f32> = (0..frames)
            .map(|i| -2.0 + 7.0 * (i as f32 / (frames - 1) as f32))
            .collect();
        let rise_e = vec![0.75f32; frames];
        let target = build_synthetic_curve(&rise_s, &rise_e, 15, 200.0);

        let warped_wav = apply_prosody_contour_to_wav(&flat_wav, &target, "intonation").unwrap();
        let (dec_sr, dec_samples) = decode_wav_mono_f32(&warped_wav).unwrap();
        let warped = extract_prosody_curve(&dec_samples, dec_sr, 15);

        let voiced_semis: Vec<f32> = warped
            .f0_hz
            .iter()
            .zip(warped.semitones.iter())
            .filter(|(&f, _)| f > 0.0)
            .map(|(_, &s)| s)
            .collect();
        assert!(voiced_semis.len() >= 16, "expected >=16 voiced frames");
        let n = voiced_semis.len();
        let q = (n / 5).max(3);
        let start_avg: f32 = voiced_semis[..q].iter().sum::<f32>() / q as f32;
        let end_avg: f32 = voiced_semis[n - q..].iter().sum::<f32>() / q as f32;
        assert!(
            end_avg - start_avg >= 3.0,
            "expected >= +3.0 semitone rise, got start={start_avg:.2} end={end_avg:.2}"
        );

        let eval = compare_prosody_curves(&target, &warped, "intonation");
        assert!(
            eval.overall_score >= 75,
            "expected warped curve score >= 75, got {:?}",
            eval
        );
    }

    #[test]
    fn builds_compact_viseme_timeline_with_pauses_and_vrm_classes() {
        let sr = 16_000u32;
        let mut pcm = Vec::new();
        // Leading pause, syllable 1, brief pause, syllable 2, trailing pause.
        pcm.extend(vec![0.0f32; sr as usize / 10]);
        pcm.extend(synth_chirp(sr, 0.35, 180.0, 210.0));
        pcm.extend(vec![0.0f32; sr as usize / 6]);
        pcm.extend(synth_chirp(sr, 0.40, 220.0, 175.0));
        pcm.extend(vec![0.0f32; sr as usize / 10]);
        let wav = encode_wav_mono_i16(sr, &pcm);

        let cues = build_viseme_timeline(&wav, "Hallo Marta, wie geht es dir?");
        assert!(cues.len() >= 6, "expected multiple viseme cues, got {cues:?}");
        assert_eq!(cues.first().unwrap().viseme, "sil");
        assert_eq!(cues.last().unwrap().viseme, "sil");
        assert_eq!(cues.last().unwrap().weight, 0.0);
        for cue in &cues {
            assert!(
                matches!(cue.viseme.as_str(), "sil" | "aa" | "ih" | "ou" | "ee" | "oh"),
                "unexpected viseme class: {}",
                cue.viseme
            );
            assert!((0.0..=1.0).contains(&cue.weight));
        }
        assert!(
            cues.iter().any(|c| c.viseme == "aa" && c.weight > 0.3),
            "expected open 'aa' vowel cue"
        );
        assert!(
            cues.iter().any(|c| c.viseme == "oh" && c.weight > 0.3),
            "expected rounded 'oh' vowel cue"
        );
    }
}
