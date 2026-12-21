//! `native_audio.rs` — Zero-dependency native microphone capture (`AudioToolbox` on macOS,
//! `pw-record`/`parecord`/`arecord` on Linux) + high-quality macOS `say` WAV fallback.
//!
//! Solves `WKWebView`'s missing `navigator.mediaDevices` on `tauri://localhost` with zero
//! extra crates and 100% local-only audio handling.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const TARGET_STT_SAMPLE_RATE: u32 = 16_000;
const PREROLL_SAMPLES_16K: usize = (TARGET_STT_SAMPLE_RATE as usize * 350) / 1000; // 350 ms = 5,600 samples (~11.2 KB)
const MAX_RECORDING_SAMPLES_16K: usize = TARGET_STT_SAMPLE_RATE as usize * 60; // 60 s cap
const VAD_FRAME_SAMPLES_16K: usize = (TARGET_STT_SAMPLE_RATE as usize * 20) / 1000; // 20 ms = 320 samples

/// Symmetric 15-tap Hamming-windowed sinc low-pass FIR kernel (`fc = 7.2 kHz` at `48 kHz`),
/// normalized to unit DC gain (`sum == 1.0`). Rejects > 10 kHz aliasing energy before 3:1 decimation.
const FIR_48K_TO_16K_TAPS: [f32; 15] = [
    0.001_118_295,
    -0.003_894_765,
    -0.016_034_917,
    -0.020_363_77,
    0.020_951_807,
    0.124_497_813,
    0.244_506_84,
    0.298_437_42,
    0.244_506_84,
    0.124_497_813,
    0.020_951_807,
    -0.020_363_77,
    -0.016_034_917,
    -0.003_894_765,
    0.001_118_295,
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedMicClip {
    pub wav_base64: String,
    pub duration_sec: f32,
    pub peak_amplitude: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicLiveStatus {
    pub warm: bool,
    pub recording: bool,
    pub level: f32,
    pub speech_detected: bool,
    pub trailing_silence_ms: u32,
    pub recording_ms: u32,
    pub should_auto_stop: bool,
}

/// Anti-aliased mono resampler to `16 kHz` for Whisper STT and prosody extraction.
pub fn resample_mono_to_16khz(samples: &[f32], src_rate: u32) -> Vec<f32> {
    if samples.is_empty() || src_rate == 0 || src_rate == TARGET_STT_SAMPLE_RATE {
        return samples.to_vec();
    }

    let n = samples.len();
    if src_rate == 48_000 {
        let out_len = n.div_ceil(3);
        let mut out = Vec::with_capacity(out_len);
        let half = (FIR_48K_TO_16K_TAPS.len() / 2) as isize;
        let max_idx = (n - 1) as isize;
        for out_i in 0..out_len {
            let center = (out_i * 3) as isize;
            let mut acc = 0.0f32;
            for (k, &tap) in FIR_48K_TO_16K_TAPS.iter().enumerate() {
                let idx = (center + k as isize - half).clamp(0, max_idx) as usize;
                acc += samples[idx] * tap;
            }
            out.push(acc);
        }
        return out;
    }

    let ratio = src_rate as f64 / TARGET_STT_SAMPLE_RATE as f64;
    let out_len = ((n as f64) / ratio).ceil().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);

    if src_rate > TARGET_STT_SAMPLE_RATE {
        // Dynamic 15-tap Hamming-windowed sinc low-pass kernel at `fc = 7.2 kHz / src_rate`.
        const TAPS: usize = 15;
        let m = (TAPS - 1) as f32;
        let half = (TAPS / 2) as isize;
        let cutoff = (7_200.0f32 / src_rate as f32).clamp(0.05, 0.45);
        let mut kernel = [0.0f32; TAPS];
        let mut sum = 0.0f32;
        for (i, slot) in kernel.iter_mut().enumerate() {
            let k = i as f32 - m * 0.5;
            let sinc = if k.abs() < 1e-6 {
                2.0 * cutoff
            } else {
                (2.0 * std::f32::consts::PI * cutoff * k).sin() / (std::f32::consts::PI * k)
            };
            let win = 0.54 - 0.46 * (2.0 * std::f32::consts::PI * i as f32 / m).cos();
            let v = sinc * win;
            *slot = v;
            sum += v;
        }
        if sum.abs() > 1e-6 {
            for slot in &mut kernel {
                *slot /= sum;
            }
        }
        let max_pos = (n - 1) as f32;
        for out_i in 0..out_len {
            let center = (out_i as f64 * ratio) as f32;
            let mut acc = 0.0f32;
            for (k, &tap) in kernel.iter().enumerate() {
                let p = (center + (k as isize - half) as f32).clamp(0.0, max_pos);
                let i0 = p.floor() as usize;
                let i1 = (i0 + 1).min(n - 1);
                let frac = p - i0 as f32;
                let s = samples[i0] * (1.0 - frac) + samples[i1] * frac;
                acc += s * tap;
            }
            out.push(acc);
        }
    } else {
        // Linear upsampling when source rate is already below 16 kHz.
        let max_pos = (n - 1) as f32;
        for out_i in 0..out_len {
            let p = ((out_i as f64 * ratio) as f32).clamp(0.0, max_pos);
            let i0 = p.floor() as usize;
            let i1 = (i0 + 1).min(n - 1);
            let frac = p - i0 as f32;
            out.push(samples[i0] * (1.0 - frac) + samples[i1] * frac);
        }
    }
    out
}

/// Zero-allocation streaming mic ring buffer shared across OS backends.
/// Holds a 350 ms `16 kHz` pre-roll buffer in warm standby, decimates `48 kHz` input with a
/// fixed-size 15-tap FIR ring, and tracks a 20 ms perceptual level meter + energy VAD.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
pub(crate) struct SharedMicBuffer {
    capture_rate: u32,
    fir_ring: [f32; 15],
    fir_pos: usize,
    decim_phase: u8,
    preroll: VecDeque<i16>,
    pub(crate) is_recording: bool,
    pub(crate) requeue_buffers: bool,
    active_samples: Vec<i16>,
    frame_sq_sum: f32,
    frame_count: u32,
    smoothed_level: f32,
    noise_floor_ema: f32,
    speech_frames: u32,
    speech_detected: bool,
    trailing_silence_ms: u32,
    recording_ms: u32,
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows", test))]
impl SharedMicBuffer {
    pub(crate) fn new(capture_rate: u32) -> Self {
        Self {
            capture_rate: if capture_rate == 0 {
                TARGET_STT_SAMPLE_RATE
            } else {
                capture_rate
            },
            fir_ring: [0.0; 15],
            fir_pos: 0,
            decim_phase: 0,
            preroll: VecDeque::with_capacity(PREROLL_SAMPLES_16K + 64),
            is_recording: false,
            requeue_buffers: true,
            active_samples: Vec::with_capacity(TARGET_STT_SAMPLE_RATE as usize * 8),
            frame_sq_sum: 0.0,
            frame_count: 0,
            smoothed_level: 0.0,
            noise_floor_ema: 0.004,
            speech_frames: 0,
            speech_detected: false,
            trailing_silence_ms: 0,
            recording_ms: 0,
        }
    }

    #[inline]
    fn push_sample_16k(&mut self, sample: i16) {
        if self.is_recording {
            if self.active_samples.len() < MAX_RECORDING_SAMPLES_16K {
                self.active_samples.push(sample);
            }
        } else {
            if self.preroll.len() >= PREROLL_SAMPLES_16K {
                let _ = self.preroll.pop_front();
            }
            self.preroll.push_back(sample);
        }

        let f = sample as f32 / 32768.0;
        self.frame_sq_sum += f * f;
        self.frame_count += 1;
        if self.frame_count as usize >= VAD_FRAME_SAMPLES_16K {
            let rms = (self.frame_sq_sum / self.frame_count as f32).sqrt();
            self.frame_sq_sum = 0.0;
            self.frame_count = 0;

            let target_level = (rms * 5.5).sqrt().clamp(0.0, 1.0);
            let alpha = if target_level > self.smoothed_level {
                0.55
            } else {
                0.22
            };
            self.smoothed_level += alpha * (target_level - self.smoothed_level);

            if !self.is_recording {
                if rms < 0.025 {
                    self.noise_floor_ema = 0.95 * self.noise_floor_ema + 0.05 * rms;
                }
            } else {
                self.recording_ms = self.recording_ms.saturating_add(20);
                let speech_thresh = (self.noise_floor_ema * 2.8).clamp(0.011, 0.045);
                let silence_thresh = (self.noise_floor_ema * 2.1).clamp(0.008, 0.032);

                if rms >= speech_thresh {
                    self.speech_frames = self.speech_frames.saturating_add(1);
                    if self.speech_frames >= 10 {
                        self.speech_detected = true;
                    }
                    self.trailing_silence_ms = 0;
                } else {
                    if !self.speech_detected {
                        self.speech_frames = self.speech_frames.saturating_sub(1);
                        if rms < 0.025 {
                            self.noise_floor_ema = 0.95 * self.noise_floor_ema + 0.05 * rms;
                        }
                    } else if rms < silence_thresh {
                        self.trailing_silence_ms = self.trailing_silence_ms.saturating_add(20);
                    }
                }
            }
        }
    }

    pub(crate) fn push_raw_i16(&mut self, slice: &[i16]) {
        if slice.is_empty() {
            return;
        }
        if self.capture_rate == TARGET_STT_SAMPLE_RATE {
            for &s in slice {
                self.push_sample_16k(s);
            }
        } else if self.capture_rate == 48_000 {
            for &s in slice {
                self.fir_ring[self.fir_pos] = s as f32 / 32768.0;
                self.fir_pos = (self.fir_pos + 1) % 15;
                self.decim_phase += 1;
                if self.decim_phase >= 3 {
                    self.decim_phase = 0;
                    let mut acc = 0.0f32;
                    for (k, &tap) in FIR_48K_TO_16K_TAPS.iter().enumerate() {
                        // Read oldest -> newest matching symmetric FIR tap order.
                        let idx = (self.fir_pos + k) % 15;
                        acc += self.fir_ring[idx] * tap;
                    }
                    let q = (acc.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    self.push_sample_16k(q);
                }
            }
        } else {
            let f32_in: Vec<f32> = slice.iter().map(|&s| s as f32 / 32768.0).collect();
            let resampled = resample_mono_to_16khz(&f32_in, self.capture_rate);
            for s in resampled {
                let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                self.push_sample_16k(q);
            }
        }
    }

    pub(crate) fn begin_recording(&mut self, include_preroll: bool) {
        self.active_samples.clear();
        if include_preroll {
            self.active_samples.extend(self.preroll.drain(..));
        } else {
            self.preroll.clear();
        }
        self.speech_frames = 0;
        self.speech_detected = false;
        self.trailing_silence_ms = 0;
        self.recording_ms = 0;
        self.is_recording = true;
    }

    pub(crate) fn finish_recording(&mut self) -> Vec<i16> {
        self.is_recording = false;
        self.speech_frames = 0;
        self.speech_detected = false;
        self.trailing_silence_ms = 0;
        self.recording_ms = 0;
        self.preroll.clear();
        std::mem::take(&mut self.active_samples)
    }

    pub(crate) fn live_status(&self) -> MicLiveStatus {
        let should_auto_stop = self.is_recording
            && self.speech_detected
            && self.trailing_silence_ms >= 920
            && self.recording_ms >= 1100;
        MicLiveStatus {
            warm: true,
            recording: self.is_recording,
            level: (self.smoothed_level * 1000.0).round() / 1000.0,
            speech_detected: self.speech_detected,
            trailing_silence_ms: self.trailing_silence_ms,
            recording_ms: self.recording_ms,
            should_auto_stop,
        }
    }
}

/// Recover 16-bit signed little-endian mono PCM samples from either raw `s16le` bytes OR a
/// RIFF/WAVE file whose `data` chunk length was left unflushed (`0` or `0xFFFF_FFFF`) after
/// terminating a recorder subprocess on Linux / Steam Deck.
#[cfg(any(target_os = "linux", test))]
pub fn decode_raw_or_unflushed_wav_s16le(bytes: &[u8]) -> Vec<f32> {
    let payload: &[u8] = if bytes.len() >= 44 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        let mut off = 12usize;
        let mut found: Option<&[u8]> = None;
        while off + 8 <= bytes.len() {
            let id = &bytes[off..off + 4];
            let chunk_len = u32::from_le_bytes([
                bytes[off + 4],
                bytes[off + 5],
                bytes[off + 6],
                bytes[off + 7],
            ]) as usize;
            let data_start = off + 8;
            if id == b"data" {
                if chunk_len == 0
                    || chunk_len == u32::MAX as usize
                    || data_start.saturating_add(chunk_len) > bytes.len()
                {
                    found = Some(&bytes[data_start..]);
                } else {
                    found = Some(&bytes[data_start..data_start + chunk_len]);
                }
                break;
            }
            let step = 8usize.saturating_add(chunk_len).saturating_add(chunk_len & 1);
            if step == 0 {
                break;
            }
            off = off.saturating_add(step);
        }
        found.unwrap_or(&bytes[44..])
    } else {
        bytes
    };

    payload
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[lo, hi]| i16::from_le_bytes([lo, hi]) as f32 / 32768.0)
        .collect()
}

/// Condition raw microphone samples for Whisper STT and prosody analysis:
///   1. Remove DC offset + 50 Hz 1st-order high-pass filter (desk rumble while keeping `/b/d/g/` voice bars)
///   2. Soft 18 ms raised-cosine edge fades (mute start/stop click transients)
///   3. Adaptive silence trim keeping 160 ms pre-roll & 220 ms post-roll
///   4. Gentle adaptive `2.2 kHz` high-shelf boost (`+1.2 dB` max for muffled mics only — never gates inter-word closures)
///   5. 90th-percentile active-frame leveling (plosive-immune) + soft-knee limiter
///   6. Idempotent 180 ms lead / 360 ms tail silence padding for Whisper Mel boundaries
pub fn condition_mic_samples_for_speech(raw: &[f32], sample_rate: u32) -> (Vec<f32>, f32) {
    if raw.is_empty() || sample_rate == 0 {
        return (Vec::new(), 0.0);
    }

    // 1. Subtract mean (DC removal) + 50 Hz 1st-order high-pass filter (preserves 85-160 Hz voiced stop closures).
    let mean = raw.iter().copied().sum::<f32>() / raw.len() as f32;
    let rc = 1.0 / (2.0 * std::f32::consts::PI * 50.0);
    let dt = 1.0 / sample_rate as f32;
    let alpha = rc / (rc + dt);
    let mut filtered = Vec::with_capacity(raw.len());
    let mut prev_x = 0.0f32;
    let mut prev_y = 0.0f32;
    for &s in raw {
        let x = s - mean;
        let y = alpha * (prev_y + x - prev_x);
        prev_x = x;
        prev_y = y;
        filtered.push(y);
    }

    // 2. Smooth 18 ms raised-cosine fade-in / fade-out to suppress button/spacebar tap clicks.
    let fade_len = ((sample_rate as usize * 18) / 1000).min(filtered.len() / 2);
    if fade_len > 1 {
        let denom = (fade_len - 1) as f32;
        for i in 0..fade_len {
            let t = i as f32 / denom;
            let w = 0.5 * (1.0 - (std::f32::consts::PI * t).cos());
            filtered[i] *= w;
            let tail_idx = filtered.len() - 1 - i;
            filtered[tail_idx] *= w;
        }
    }

    // 3. Adaptive silence trim using 20 ms frame RMS & 20th-percentile noise floor.
    let frame_len = ((sample_rate as usize * 20) / 1000).max(1);
    let pre_roll = (sample_rate as usize * 160) / 1000;
    let post_roll = (sample_rate as usize * 220) / 1000;
    let mut frame_rms = Vec::with_capacity(filtered.len().div_ceil(frame_len));
    for chunk in filtered.chunks(frame_len) {
        let sum_sq: f32 = chunk.iter().map(|&v| v * v).sum();
        frame_rms.push((sum_sq / chunk.len() as f32).sqrt());
    }
    let (_noise_floor, thresh, slice) = if !frame_rms.is_empty() {
        let mut sorted = frame_rms.clone();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p20_idx = (sorted.len() / 5).min(sorted.len() - 1);
        let nf = sorted[p20_idx];
        let th = (nf * 2.6).clamp(0.0045, 0.03);
        let first_active = frame_rms.iter().position(|&r| r >= th);
        let last_active = frame_rms.iter().rposition(|&r| r >= th);
        let sl = match (first_active, last_active) {
            (Some(f0), Some(f1)) => {
                let start = (f0 * frame_len).saturating_sub(pre_roll);
                let end = ((f1 + 1) * frame_len + post_roll).min(filtered.len());
                if end > start {
                    &filtered[start..end]
                } else {
                    &filtered[..]
                }
            }
            _ => &filtered[..],
        };
        (nf, th, sl)
    } else {
        (0.0, 0.0045, &filtered[..])
    };

    // 4. Gentle adaptive 2.2 kHz high-shelf (+1.2 dB max, only for genuinely muffled mics).
    //    Keep inter-word stop closures (e.g. voiced `/b/` murmur in "Brötchen") completely ungated
    //    and avoid brightening palatal `/ç/` ("möchte") toward alveolar `/s/` ("müsste").
    let rc_hs = 1.0 / (2.0 * std::f32::consts::PI * 2_200.0);
    let alpha_lp = dt / (rc_hs + dt);
    let mut hp_buf = Vec::with_capacity(slice.len());
    let mut lp_state = 0.0f32;
    let mut full_sq = 0.0f64;
    let mut hp_sq = 0.0f64;
    let mut active_count = 0usize;
    for chunk in slice.chunks(frame_len) {
        let rms = (chunk.iter().map(|&v| v * v).sum::<f32>() / chunk.len() as f32).sqrt();
        let is_active = rms >= thresh;
        for &s in chunk {
            lp_state += alpha_lp * (s - lp_state);
            let hp = s - lp_state;
            hp_buf.push(hp);
            if is_active {
                full_sq += (s * s) as f64;
                hp_sq += (hp * hp) as f64;
                active_count += 1;
            }
        }
    }
    let shelf_gain = if active_count > 0 {
        let full_rms = (full_sq / active_count as f64).sqrt() as f32;
        let hp_rms = (hp_sq / active_count as f64).sqrt() as f32;
        let hf_ratio = hp_rms / full_rms.max(1e-6);
        if hf_ratio < 0.24 {
            1.15
        } else if hf_ratio < 0.32 {
            let t = (hf_ratio - 0.24) / (0.32 - 0.24);
            1.15 - t * (1.15 - 1.0)
        } else {
            1.0
        }
    } else {
        1.0
    };
    let shelf_extra = shelf_gain - 1.0;

    let mut shaped = Vec::with_capacity(slice.len());
    for (i, &s) in slice.iter().enumerate() {
        shaped.push(s + shelf_extra * hp_buf[i]);
    }

    // 5. 90th-percentile active-frame leveling (immune to isolated plosive spikes) + soft-knee limiter.
    let trimmed_peak = shaped.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    let mut active_frame_peaks = Vec::new();
    for chunk in shaped.chunks(frame_len) {
        let sum_sq: f32 = chunk.iter().map(|&v| v * v).sum();
        let rms = (sum_sq / chunk.len() as f32).sqrt();
        if rms >= thresh {
            let fp = chunk.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
            active_frame_peaks.push(fp);
        }
    }
    let gain = if trimmed_peak >= 0.006 {
        let ref_peak = if active_frame_peaks.len() >= 4 {
            active_frame_peaks.sort_by(|a, b| a.total_cmp(b));
            let p90_idx = ((active_frame_peaks.len() * 9) / 10).min(active_frame_peaks.len() - 1);
            active_frame_peaks[p90_idx].max(0.006)
        } else {
            trimmed_peak
        };
        (0.72 / ref_peak).clamp(0.85, 9.0)
    } else {
        1.0
    };

    // 6. Idempotent Whisper Mel boundary padding (180 ms lead, 360 ms tail).
    let lead_pad = (sample_rate as usize * 180) / 1000;
    let tail_pad = (sample_rate as usize * 360) / 1000;
    let mut out = Vec::with_capacity(lead_pad + shaped.len() + tail_pad);
    out.resize(lead_pad, 0.0);
    let mut out_peak = 0.0f32;
    for &s in &shaped {
        let mut v = s * gain;
        let av = v.abs();
        if av > 0.85 {
            v = v.signum() * (0.85 + 0.13 * ((av - 0.85) / 0.13).tanh());
        }
        v = v.clamp(-0.98, 0.98);
        out_peak = out_peak.max(v.abs());
        out.push(v);
    }
    out.resize(out.len() + tail_pad, 0.0);

    (out, out_peak)
}

// ---------------------------------------------------------------------------
// macOS CoreAudio AudioQueue Input (16 kHz, 16-bit mono PCM, zero external crates)
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod macos_mic {
    use super::{MicLiveStatus, RecordedMicClip, SharedMicBuffer, TARGET_STT_SAMPLE_RATE};
    use anamnesis_core::prosody::{encode_base64, encode_wav_mono_i16};
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type OSStatus = i32;
    type AudioQueueRef = *mut c_void;
    type AudioQueueBufferRef = *mut AudioQueueBuffer;

    const PREFERRED_CAPTURE_RATE: u32 = 48_000;
    const NUM_BUFFERS: usize = 4;
    const FORMAT_LINEAR_PCM: u32 = u32::from_be_bytes(*b"lpcm");
    const FORMAT_FLAG_SIGNED_INT: u32 = 1 << 2;
    const FORMAT_FLAG_PACKED: u32 = 1 << 3;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct AudioStreamBasicDescription {
        m_sample_rate: f64,
        m_format_id: u32,
        m_format_flags: u32,
        m_bytes_per_packet: u32,
        m_frames_per_packet: u32,
        m_bytes_per_frame: u32,
        m_channels_per_frame: u32,
        m_bits_per_channel: u32,
        m_reserved: u32,
    }

    #[repr(C)]
    struct AudioQueueBuffer {
        m_audio_data_bytes_capacity: u32,
        m_audio_data: *mut c_void,
        m_audio_data_byte_size: u32,
        m_user_data: *mut c_void,
        m_packet_description_capacity: u32,
        m_packet_descriptions: *mut c_void,
        m_packet_description_count: u32,
    }

    type AudioQueueInputCallback = extern "C" fn(
        in_user_data: *mut c_void,
        in_aq: AudioQueueRef,
        in_buffer: AudioQueueBufferRef,
        in_start_time: *const c_void,
        in_num_packet_descs: u32,
        in_packet_descs: *const c_void,
    );

    #[link(name = "AudioToolbox", kind = "framework")]
    extern "C" {
        fn AudioQueueNewInput(
            in_format: *const AudioStreamBasicDescription,
            in_callback_proc: AudioQueueInputCallback,
            in_user_data: *mut c_void,
            in_callback_run_loop: *mut c_void,
            in_callback_run_loop_mode: *mut c_void,
            in_flags: u32,
            out_aq: *mut AudioQueueRef,
        ) -> OSStatus;

        fn AudioQueueAllocateBuffer(
            in_aq: AudioQueueRef,
            in_buffer_byte_size: u32,
            out_buffer: *mut AudioQueueBufferRef,
        ) -> OSStatus;

        fn AudioQueueEnqueueBuffer(
            in_aq: AudioQueueRef,
            in_buffer: AudioQueueBufferRef,
            in_num_packet_descs: u32,
            in_packet_descs: *const c_void,
        ) -> OSStatus;

        fn AudioQueueStart(in_aq: AudioQueueRef, in_start_time: *const c_void) -> OSStatus;
        fn AudioQueueStop(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
        fn AudioQueueDispose(in_aq: AudioQueueRef, in_immediate: u8) -> OSStatus;
    }

    extern "C" fn input_callback(
        in_user_data: *mut c_void,
        in_aq: AudioQueueRef,
        in_buffer: AudioQueueBufferRef,
        _in_start_time: *const c_void,
        _in_num_packet_descs: u32,
        _in_packet_descs: *const c_void,
    ) {
        if in_user_data.is_null() || in_buffer.is_null() {
            return;
        }
        unsafe {
            let shared = &*(in_user_data as *const Mutex<SharedMicBuffer>);
            let buf = &*in_buffer;
            let byte_count = buf.m_audio_data_byte_size as usize;
            let should_requeue = if let Ok(mut guard) = shared.lock() {
                if !buf.m_audio_data.is_null() && byte_count >= 2 {
                    let count = byte_count / 2;
                    let slice = std::slice::from_raw_parts(buf.m_audio_data as *const i16, count);
                    guard.push_raw_i16(slice);
                }
                guard.requeue_buffers
            } else {
                false
            };
            if should_requeue && !in_aq.is_null() {
                let _ = AudioQueueEnqueueBuffer(in_aq, in_buffer, 0, ptr::null());
            }
        }
    }

    pub struct ActiveSession {
        queue: AudioQueueRef,
        user_data_ptr: *mut Mutex<SharedMicBuffer>,
        shared: Arc<Mutex<SharedMicBuffer>>,
    }

    // SAFETY: `AudioQueueRef` is only mutated while holding the outer `Mutex<Option<ActiveSession>>`
    // and is cleanly stopped/disposed before dropping the `Arc<Mutex<SharedMicBuffer>>`.
    unsafe impl Send for ActiveSession {}

    fn try_open_at_rate(capture_rate: u32, buffer_bytes: u32) -> Result<ActiveSession, String> {
        let format = AudioStreamBasicDescription {
            m_sample_rate: capture_rate as f64,
            m_format_id: FORMAT_LINEAR_PCM,
            m_format_flags: FORMAT_FLAG_SIGNED_INT | FORMAT_FLAG_PACKED,
            m_bytes_per_packet: 2,
            m_frames_per_packet: 1,
            m_bytes_per_frame: 2,
            m_channels_per_frame: 1,
            m_bits_per_channel: 16,
            m_reserved: 0,
        };

        let shared = Arc::new(Mutex::new(SharedMicBuffer::new(capture_rate)));
        let callback_arc = Arc::clone(&shared);
        let raw_ptr = Arc::into_raw(callback_arc) as *mut Mutex<SharedMicBuffer>;

        let mut queue: AudioQueueRef = ptr::null_mut();
        let status = unsafe {
            AudioQueueNewInput(
                &format,
                input_callback,
                raw_ptr as *mut c_void,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                &mut queue,
            )
        };
        if status != 0 || queue.is_null() {
            unsafe { drop(Arc::from_raw(raw_ptr)) };
            return Err(format!(
                "macOS microphone could not open (CoreAudio status {status}). Check System Settings → Privacy & Security → Microphone."
            ));
        }

        for _ in 0..NUM_BUFFERS {
            let mut buf: AudioQueueBufferRef = ptr::null_mut();
            let alloc_status = unsafe { AudioQueueAllocateBuffer(queue, buffer_bytes, &mut buf) };
            if alloc_status != 0 || buf.is_null() {
                unsafe {
                    let _ = AudioQueueDispose(queue, 1);
                    drop(Arc::from_raw(raw_ptr));
                }
                return Err(format!("Could not allocate microphone buffer (status {alloc_status})."));
            }
            let enq_status = unsafe { AudioQueueEnqueueBuffer(queue, buf, 0, ptr::null()) };
            if enq_status != 0 {
                unsafe {
                    let _ = AudioQueueDispose(queue, 1);
                    drop(Arc::from_raw(raw_ptr));
                }
                return Err(format!("Could not queue microphone buffer (status {enq_status})."));
            }
        }

        let start_status = unsafe { AudioQueueStart(queue, ptr::null()) };
        if start_status != 0 {
            unsafe {
                let _ = AudioQueueDispose(queue, 1);
                drop(Arc::from_raw(raw_ptr));
            }
            return Err(format!(
                "macOS microphone could not start (status {start_status}). Allow Anamnesis in System Settings → Privacy & Security → Microphone."
            ));
        }

        Ok(ActiveSession {
            queue,
            user_data_ptr: raw_ptr,
            shared,
        })
    }

    pub fn warm_session() -> Result<ActiveSession, String> {
        // Prefer 48 kHz (40 ms/buffer = 3840 bytes) for anti-aliased decimation to 16 kHz;
        // fall back cleanly to 16 kHz (40 ms/buffer = 1280 bytes) if hardware rejects 48 kHz.
        try_open_at_rate(PREFERRED_CAPTURE_RATE, 3840)
            .or_else(|_| try_open_at_rate(TARGET_STT_SAMPLE_RATE, 1280))
    }

    pub fn begin_recording(session: &ActiveSession, include_preroll: bool) -> Result<(), String> {
        session
            .shared
            .lock()
            .map_err(|e| format!("Microphone lock failed: {e}"))?
            .begin_recording(include_preroll);
        Ok(())
    }

    pub fn live_status(session: &ActiveSession) -> MicLiveStatus {
        session
            .shared
            .lock()
            .map(|g| g.live_status())
            .unwrap_or_default()
    }

    pub fn stop_recording(session: &ActiveSession) -> Result<RecordedMicClip, String> {
        {
            let guard = session
                .shared
                .lock()
                .map_err(|e| format!("Microphone lock failed: {e}"))?;
            if !guard.is_recording {
                return Err("No active microphone recording.".to_string());
            }
        }
        // Let the final in-flight ~40 ms CoreAudio buffer land without tearing down the warm queue.
        std::thread::sleep(Duration::from_millis(42));
        let raw_i16 = session
            .shared
            .lock()
            .map_err(|e| format!("Microphone lock failed: {e}"))?
            .finish_recording();

        if raw_i16.is_empty() {
            return Err("No audio samples captured—check your input microphone and try speaking again.".to_string());
        }

        let f32_samples: Vec<f32> = raw_i16.iter().map(|&s| s as f32 / 32768.0).collect();
        let (conditioned, peak) =
            super::condition_mic_samples_for_speech(&f32_samples, TARGET_STT_SAMPLE_RATE);
        let duration_sec = conditioned.len() as f32 / TARGET_STT_SAMPLE_RATE as f32;
        let wav_bytes = encode_wav_mono_i16(TARGET_STT_SAMPLE_RATE, &conditioned);
        Ok(RecordedMicClip {
            wav_base64: encode_base64(&wav_bytes),
            duration_sec: (duration_sec * 100.0).round() / 100.0,
            peak_amplitude: (peak * 1000.0).round() / 1000.0,
        })
    }

    pub fn release_session(session: ActiveSession) {
        if let Ok(mut guard) = session.shared.lock() {
            guard.requeue_buffers = false;
            guard.is_recording = false;
        }
        unsafe {
            let _ = AudioQueueStop(session.queue, 1);
            let _ = AudioQueueDispose(session.queue, 1);
            drop(Arc::from_raw(session.user_data_ptr));
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_mic {
    use super::{MicLiveStatus, RecordedMicClip, SharedMicBuffer, TARGET_STT_SAMPLE_RATE};
    use anamnesis_core::prosody::{encode_base64, encode_wav_mono_i16};
    use std::io::Read;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    pub struct ActiveSession {
        child: Child,
        running: Arc<AtomicBool>,
        shared: Arc<Mutex<SharedMicBuffer>>,
        reader: Option<JoinHandle<()>>,
    }

    pub fn warm_session() -> Result<ActiveSession, String> {
        let candidates: Vec<(&str, Vec<&str>, u32)> = vec![
            (
                "parecord",
                vec!["--rate=48000", "--channels=1", "--format=s16le", "--raw"],
                48_000,
            ),
            (
                "parecord",
                vec!["--rate=16000", "--channels=1", "--format=s16le", "--raw"],
                TARGET_STT_SAMPLE_RATE,
            ),
            (
                "arecord",
                vec!["-q", "-f", "S16_LE", "-r", "48000", "-c", "1", "-t", "raw", "-"],
                48_000,
            ),
            (
                "arecord",
                vec!["-q", "-f", "S16_LE", "-r", "16000", "-c", "1", "-t", "raw", "-"],
                TARGET_STT_SAMPLE_RATE,
            ),
            (
                "pw-record",
                vec!["--rate=48000", "--channels=1", "--format=s16", "-"],
                48_000,
            ),
        ];

        for (bin, args, rate) in candidates {
            if let Ok(mut child) = Command::new(bin)
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    let _ = child.wait();
                    continue;
                };
                let running = Arc::new(AtomicBool::new(true));
                let shared = Arc::new(Mutex::new(SharedMicBuffer::new(rate)));
                let r_flag = Arc::clone(&running);
                let r_shared = Arc::clone(&shared);
                let reader = thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let mut first_chunk = true;
                    while r_flag.load(Ordering::Relaxed) {
                        match stdout.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                let slice = if first_chunk
                                    && n >= 44
                                    && &buf[0..4] == b"RIFF"
                                    && &buf[8..12] == b"WAVE"
                                {
                                    first_chunk = false;
                                    &buf[44..n]
                                } else {
                                    first_chunk = false;
                                    &buf[..n]
                                };
                                let samples: Vec<i16> = slice
                                    .chunks_exact(2)
                                    .map(|c| i16::from_le_bytes([c[0], c[1]]))
                                    .collect();
                                if let Ok(mut guard) = r_shared.lock() {
                                    guard.push_raw_i16(&samples);
                                }
                            }
                            Err(_) => break,
                        }
                    }
                });
                return Ok(ActiveSession {
                    child,
                    running,
                    shared,
                    reader: Some(reader),
                });
            }
        }
        Err("No local Linux microphone recorder found (install parecord, arecord, or pw-record).".to_string())
    }

    pub fn begin_recording(session: &ActiveSession, include_preroll: bool) -> Result<(), String> {
        session
            .shared
            .lock()
            .map_err(|e| format!("Microphone lock failed: {e}"))?
            .begin_recording(include_preroll);
        Ok(())
    }

    pub fn live_status(session: &ActiveSession) -> MicLiveStatus {
        session
            .shared
            .lock()
            .map(|g| g.live_status())
            .unwrap_or_default()
    }

    pub fn stop_recording(session: &ActiveSession) -> Result<RecordedMicClip, String> {
        {
            let guard = session
                .shared
                .lock()
                .map_err(|e| format!("Microphone lock failed: {e}"))?;
            if !guard.is_recording {
                return Err("No active microphone recording.".to_string());
            }
        }
        thread::sleep(Duration::from_millis(35));
        let raw_i16 = session
            .shared
            .lock()
            .map_err(|e| format!("Microphone lock failed: {e}"))?
            .finish_recording();
        if raw_i16.is_empty() {
            return Err(
                "No audio samples captured—check your Linux/Steam Deck input microphone and try again."
                    .to_string(),
            );
        }
        let samples: Vec<f32> = raw_i16.iter().map(|&s| s as f32 / 32768.0).collect();
        let (conditioned, peak) =
            super::condition_mic_samples_for_speech(&samples, TARGET_STT_SAMPLE_RATE);
        let dur = conditioned.len() as f32 / TARGET_STT_SAMPLE_RATE as f32;
        let wav_bytes = encode_wav_mono_i16(TARGET_STT_SAMPLE_RATE, &conditioned);
        Ok(RecordedMicClip {
            wav_base64: encode_base64(&wav_bytes),
            duration_sec: (dur * 100.0).round() / 100.0,
            peak_amplitude: (peak * 1000.0).round() / 1000.0,
        })
    }

    pub fn release_session(mut session: ActiveSession) {
        session.running.store(false, Ordering::SeqCst);
        let _ = session.child.kill();
        let _ = session.child.wait();
        if let Some(handle) = session.reader.take() {
            let _ = handle.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Windows native `winmm.dll` WaveIn capture (48 kHz -> 16 kHz, zero crates)
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod windows_mic {
    use super::{MicLiveStatus, RecordedMicClip, SharedMicBuffer, TARGET_STT_SAMPLE_RATE};
    use anamnesis_core::prosody::{encode_base64, encode_wav_mono_i16};
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;

    const PREFERRED_CAPTURE_RATE: u32 = 48_000;
    const NUM_BUFFERS: usize = 4;
    const WAVE_MAPPER: u32 = 0xFFFF_FFFF;
    const WAVE_FORMAT_PCM: u16 = 1;
    const CALLBACK_NULL: u32 = 0;
    const WHDR_DONE: u32 = 0x0000_0001;

    #[repr(C)]
    struct WaveFormatEx {
        w_format_tag: u16,
        n_channels: u16,
        n_samples_per_sec: u32,
        n_avg_bytes_per_sec: u32,
        n_block_align: u16,
        w_bits_per_sample: u16,
        cb_size: u16,
    }

    #[repr(C)]
    struct WaveHdr {
        lp_data: *mut u8,
        dw_buffer_length: u32,
        dw_bytes_recorded: u32,
        dw_user: usize,
        dw_flags: u32,
        dw_loops: u32,
        lp_next: *mut WaveHdr,
        reserved: usize,
    }

    #[link(name = "winmm")]
    extern "system" {
        fn waveInOpen(
            phwi: *mut *mut c_void,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        fn waveInPrepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInUnprepareHeader(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInAddBuffer(hwi: *mut c_void, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        fn waveInStart(hwi: *mut c_void) -> u32;
        fn waveInReset(hwi: *mut c_void) -> u32;
        fn waveInClose(hwi: *mut c_void) -> u32;
    }

    struct CaptureState {
        hwi: *mut c_void,
        buffers: Vec<Vec<u8>>,
        headers: Vec<WaveHdr>,
    }

    // SAFETY: Protected strictly by `Arc<Mutex<CaptureState>>` and closed before drop.
    unsafe impl Send for CaptureState {}

    pub struct ActiveSession {
        running: Arc<AtomicBool>,
        state: Arc<Mutex<CaptureState>>,
        shared: Arc<Mutex<SharedMicBuffer>>,
        reaper: Option<JoinHandle<()>>,
    }

    fn try_open_at_rate(capture_rate: u32, buffer_bytes: usize) -> Result<ActiveSession, String> {
        let fmt = WaveFormatEx {
            w_format_tag: WAVE_FORMAT_PCM,
            n_channels: 1,
            n_samples_per_sec: capture_rate,
            n_avg_bytes_per_sec: capture_rate * 2,
            n_block_align: 2,
            w_bits_per_sample: 16,
            cb_size: 0,
        };
        let mut hwi: *mut c_void = ptr::null_mut();
        let rc = unsafe { waveInOpen(&mut hwi, WAVE_MAPPER, &fmt, 0, 0, CALLBACK_NULL) };
        if rc != 0 || hwi.is_null() {
            return Err(format!(
                "Windows microphone could not open (winmm error {rc}). Check Settings → Privacy & security → Microphone."
            ));
        }

        let mut buffers: Vec<Vec<u8>> = (0..NUM_BUFFERS).map(|_| vec![0u8; buffer_bytes]).collect();
        let mut headers: Vec<WaveHdr> = buffers
            .iter_mut()
            .map(|b| WaveHdr {
                lp_data: b.as_mut_ptr(),
                dw_buffer_length: buffer_bytes as u32,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: ptr::null_mut(),
                reserved: 0,
            })
            .collect();

        let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
        for hdr in &mut headers {
            let prep = unsafe { waveInPrepareHeader(hwi, hdr, hdr_size) };
            if prep != 0 {
                unsafe { let _ = waveInClose(hwi); };
                return Err(format!("Could not prepare Windows mic buffer (error {prep})."));
            }
            let add = unsafe { waveInAddBuffer(hwi, hdr, hdr_size) };
            if add != 0 {
                unsafe {
                    let _ = waveInReset(hwi);
                    let _ = waveInClose(hwi);
                };
                return Err(format!("Could not queue Windows mic buffer (error {add})."));
            }
        }

        let start_rc = unsafe { waveInStart(hwi) };
        if start_rc != 0 {
            unsafe {
                let _ = waveInReset(hwi);
                for hdr in &mut headers {
                    let _ = waveInUnprepareHeader(hwi, hdr, hdr_size);
                }
                let _ = waveInClose(hwi);
            };
            return Err(format!("Windows microphone could not start (error {start_rc})."));
        }

        let running = Arc::new(AtomicBool::new(true));
        let state = Arc::new(Mutex::new(CaptureState {
            hwi,
            buffers,
            headers,
        }));
        let shared = Arc::new(Mutex::new(SharedMicBuffer::new(capture_rate)));

        let r_flag = Arc::clone(&running);
        let r_state = Arc::clone(&state);
        let r_shared = Arc::clone(&shared);
        let reaper = thread::spawn(move || {
            while r_flag.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(12));
                if let Ok(mut guard) = r_state.lock() {
                    let hwi_handle = guard.hwi;
                    let len = guard.headers.len();
                    for i in 0..len {
                        if (guard.headers[i].dw_flags & WHDR_DONE) != 0 {
                            let recorded = (guard.headers[i].dw_bytes_recorded as usize)
                                .min(guard.buffers[i].len());
                            if recorded >= 2 {
                                let slice: Vec<i16> = guard.buffers[i][..recorded]
                                    .chunks_exact(2)
                                    .map(|c| i16::from_le_bytes([c[0], c[1]]))
                                    .collect();
                                if let Ok(mut sh) = r_shared.lock() {
                                    sh.push_raw_i16(&slice);
                                }
                            }
                            guard.headers[i].dw_bytes_recorded = 0;
                            if r_flag.load(Ordering::Relaxed) {
                                let _ = unsafe {
                                    waveInAddBuffer(
                                        hwi_handle,
                                        &mut guard.headers[i],
                                        hdr_size,
                                    )
                                };
                            }
                        }
                    }
                }
            }
        });

        Ok(ActiveSession {
            running,
            state,
            shared,
            reaper: Some(reaper),
        })
    }

    pub fn warm_session() -> Result<ActiveSession, String> {
        try_open_at_rate(PREFERRED_CAPTURE_RATE, 3840)
            .or_else(|_| try_open_at_rate(TARGET_STT_SAMPLE_RATE, 1280))
    }

    pub fn begin_recording(session: &ActiveSession, include_preroll: bool) -> Result<(), String> {
        session
            .shared
            .lock()
            .map_err(|e| format!("Windows mic lock failed: {e}"))?
            .begin_recording(include_preroll);
        Ok(())
    }

    pub fn live_status(session: &ActiveSession) -> MicLiveStatus {
        session
            .shared
            .lock()
            .map(|g| g.live_status())
            .unwrap_or_default()
    }

    pub fn stop_recording(session: &ActiveSession) -> Result<RecordedMicClip, String> {
        {
            let guard = session
                .shared
                .lock()
                .map_err(|e| format!("Windows mic lock failed: {e}"))?;
            if !guard.is_recording {
                return Err("No active microphone recording.".to_string());
            }
        }
        thread::sleep(Duration::from_millis(35));
        let raw_i16 = session
            .shared
            .lock()
            .map_err(|e| format!("Windows mic lock failed: {e}"))?
            .finish_recording();

        if raw_i16.is_empty() {
            return Err("No audio samples captured—check your Windows microphone input and try again.".to_string());
        }
        let f32_samples: Vec<f32> = raw_i16.iter().map(|&s| s as f32 / 32768.0).collect();
        let (conditioned, peak) =
            super::condition_mic_samples_for_speech(&f32_samples, TARGET_STT_SAMPLE_RATE);
        let duration_sec = conditioned.len() as f32 / TARGET_STT_SAMPLE_RATE as f32;
        let wav_bytes = encode_wav_mono_i16(TARGET_STT_SAMPLE_RATE, &conditioned);
        Ok(RecordedMicClip {
            wav_base64: encode_base64(&wav_bytes),
            duration_sec: (duration_sec * 100.0).round() / 100.0,
            peak_amplitude: (peak * 1000.0).round() / 1000.0,
        })
    }

    pub fn release_session(mut session: ActiveSession) {
        session.running.store(false, Ordering::SeqCst);
        if let Some(handle) = session.reaper.take() {
            let _ = handle.join();
        }
        let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
        if let Ok(mut guard) = session.state.lock() {
            let hwi = guard.hwi;
            unsafe {
                let _ = waveInReset(hwi);
            }
            let len = guard.headers.len();
            for i in 0..len {
                guard.headers[i].dw_bytes_recorded = 0;
                unsafe {
                    let _ = waveInUnprepareHeader(hwi, &mut guard.headers[i], hdr_size);
                }
            }
            unsafe {
                let _ = waveInClose(hwi);
            }
        }
    }
}

pub struct NativeMicRecorder {
    #[cfg(target_os = "macos")]
    active: Mutex<Option<macos_mic::ActiveSession>>,
    #[cfg(target_os = "linux")]
    active: Mutex<Option<linux_mic::ActiveSession>>,
    #[cfg(target_os = "windows")]
    active: Mutex<Option<windows_mic::ActiveSession>>,
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    _active: Mutex<bool>,
    recording_flag: Arc<AtomicBool>,
}

impl Default for NativeMicRecorder {
    fn default() -> Self {
        Self {
            #[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
            active: Mutex::new(None),
            #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
            _active: Mutex::new(false),
            recording_flag: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl NativeMicRecorder {
    /// Lock-free handle indicating whether the microphone is actively recording right now.
    pub fn recording_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.recording_flag)
    }

    pub fn warm(&self) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            let mut guard = self.active.lock().map_err(|e| e.to_string())?;
            if guard.is_none() {
                *guard = Some(macos_mic::warm_session()?);
            }
            Ok(())
        }
        #[cfg(target_os = "linux")]
        {
            let mut guard = self.active.lock().map_err(|e| e.to_string())?;
            if guard.is_none() {
                *guard = Some(linux_mic::warm_session()?);
            }
            Ok(())
        }
        #[cfg(target_os = "windows")]
        {
            let mut guard = self.active.lock().map_err(|e| e.to_string())?;
            if guard.is_none() {
                *guard = Some(windows_mic::warm_session()?);
            }
            Ok(())
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            Err("Native microphone recorder is unavailable on this platform; using browser WebAudio fallback.".to_string())
        }
    }

    pub fn start(&self, include_preroll: bool) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            let mut guard = self.active.lock().map_err(|e| e.to_string())?;
            let reused = guard.is_some();
            if guard.is_none() {
                *guard = Some(macos_mic::warm_session()?);
            }
            let session = guard
                .as_ref()
                .ok_or_else(|| "Microphone session failed to open.".to_string())?;
            // Only prepend pre-roll when the stream was already warm; on a cold open it's empty anyway.
            let res = macos_mic::begin_recording(session, include_preroll && reused);
            if res.is_ok() {
                self.recording_flag.store(true, Ordering::SeqCst);
            }
            res
        }
        #[cfg(target_os = "linux")]
        {
            let mut guard = self.active.lock().map_err(|e| e.to_string())?;
            let reused = guard.is_some();
            if guard.is_none() {
                *guard = Some(linux_mic::warm_session()?);
            }
            let session = guard
                .as_ref()
                .ok_or_else(|| "Microphone session failed to open.".to_string())?;
            let res = linux_mic::begin_recording(session, include_preroll && reused);
            if res.is_ok() {
                self.recording_flag.store(true, Ordering::SeqCst);
            }
            res
        }
        #[cfg(target_os = "windows")]
        {
            let mut guard = self.active.lock().map_err(|e| e.to_string())?;
            let reused = guard.is_some();
            if guard.is_none() {
                *guard = Some(windows_mic::warm_session()?);
            }
            let session = guard
                .as_ref()
                .ok_or_else(|| "Microphone session failed to open.".to_string())?;
            let res = windows_mic::begin_recording(session, include_preroll && reused);
            if res.is_ok() {
                self.recording_flag.store(true, Ordering::SeqCst);
            }
            res
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            let _ = include_preroll;
            Err("Native microphone recorder is unavailable on this platform; using browser WebAudio fallback.".to_string())
        }
    }

    pub fn stop(&self) -> Result<RecordedMicClip, String> {
        self.recording_flag.store(false, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        {
            let guard = self.active.lock().map_err(|e| e.to_string())?;
            let session = guard
                .as_ref()
                .ok_or_else(|| "No active microphone recording.".to_string())?;
            macos_mic::stop_recording(session)
        }
        #[cfg(target_os = "linux")]
        {
            let guard = self.active.lock().map_err(|e| e.to_string())?;
            let session = guard
                .as_ref()
                .ok_or_else(|| "No active microphone recording.".to_string())?;
            linux_mic::stop_recording(session)
        }
        #[cfg(target_os = "windows")]
        {
            let guard = self.active.lock().map_err(|e| e.to_string())?;
            let session = guard
                .as_ref()
                .ok_or_else(|| "No active microphone recording.".to_string())?;
            windows_mic::stop_recording(session)
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            Err("No active native microphone recording.".to_string())
        }
    }

    pub fn release(&self) {
        self.recording_flag.store(false, Ordering::SeqCst);
        #[cfg(target_os = "macos")]
        if let Ok(mut guard) = self.active.lock() {
            if let Some(session) = guard.take() {
                macos_mic::release_session(session);
            }
        }
        #[cfg(target_os = "linux")]
        if let Ok(mut guard) = self.active.lock() {
            if let Some(session) = guard.take() {
                linux_mic::release_session(session);
            }
        }
        #[cfg(target_os = "windows")]
        if let Ok(mut guard) = self.active.lock() {
            if let Some(session) = guard.take() {
                windows_mic::release_session(session);
            }
        }
    }

    pub fn live_status(&self) -> MicLiveStatus {
        #[cfg(target_os = "macos")]
        {
            self.active
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(macos_mic::live_status))
                .unwrap_or_default()
        }
        #[cfg(target_os = "linux")]
        {
            self.active
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(linux_mic::live_status))
                .unwrap_or_default()
        }
        #[cfg(target_os = "windows")]
        {
            self.active
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(windows_mic::live_status))
                .unwrap_or_default()
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        {
            MicLiveStatus::default()
        }
    }
}

// ---------------------------------------------------------------------------
// macOS `/usr/bin/say` WAV synthesis fallback (clean PCM for contour shaping)
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
fn installed_macos_voices() -> &'static Vec<(String, String)> {
    static VOICES: std::sync::OnceLock<Vec<(String, String)>> = std::sync::OnceLock::new();
    VOICES.get_or_init(|| {
        let Ok(output) = std::process::Command::new("/usr/bin/say")
            .args(["-v", "?"])
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut parsed = Vec::new();
        for line in stdout.lines() {
            let head = line.split('#').next().unwrap_or("").trim();
            if head.is_empty() {
                continue;
            }
            let mut parts = head.split_whitespace().rev();
            let Some(locale) = parts.next() else {
                continue;
            };
            if let Some(pos) = head.rfind(locale) {
                let name = head[..pos].trim().to_string();
                if !name.is_empty() {
                    parsed.push((name, locale.to_string()));
                }
            }
        }
        parsed
    })
}

#[cfg(target_os = "macos")]
fn macos_voice_gender(name_low: &str) -> Option<&'static str> {
    if name_low.contains("female") {
        return Some("fem");
    }
    if name_low.contains("male") {
        return Some("masc");
    }
    const FEM: &[&str] = &[
        "samantha", "anna", "petra", "helena", "karen", "moira", "tessa", "serena", "amelie",
        "amélie", "audrey", "aurelie", "aurélie", "marie", "monica", "mónica", "paulina",
        "marisol", "alice", "federica", "luciana", "joana", "claire", "ellen", "milena", "katya",
        "tingting", "ting-ting", "meijia", "zosia", "alva", "klara", "lesya",
    ];
    const MASC: &[&str] = &[
        "daniel", "rishi", "oliver", "arthur", "markus", "yannick", "martin", "thomas", "nicolas",
        "jorge", "juan", "carlos", "diego", "luca", "felipe", "joaquim", "xander", "yuri", "sinji",
        "krzysztof", "oskar",
    ];
    let base = name_low
        .split(['(', ','])
        .next()
        .unwrap_or(name_low)
        .trim();
    if FEM.contains(&base) {
        Some("fem")
    } else if MASC.contains(&base) {
        Some("masc")
    } else {
        None
    }
}

#[cfg(target_os = "macos")]
fn pick_macos_voice(language_iso: &str, voice_style: Option<&str>) -> Option<String> {
    let lang = language_iso.trim().to_ascii_lowercase();
    let prefix = if lang.is_empty() || lang == "auto" {
        "en"
    } else {
        lang.split(['-', '_']).next().unwrap_or("en")
    };
    let req_gender = match voice_style.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("fem" | "feminine" | "female") => Some("fem"),
        Some("masc" | "masculine" | "male") => Some("masc"),
        _ => None,
    };
    const NOVELTY_VOICES: &[&str] = &[
        "albert",
        "bad news",
        "bahh",
        "bells",
        "boing",
        "bubbles",
        "cellos",
        "fred",
        "good news",
        "jester",
        "junior",
        "kathy",
        "organ",
        "ralph",
        "superstar",
        "trinoids",
        "whisper",
        "wobble",
        "zarvox",
    ];
    const PREFERRED_VOICES: &[&str] = &[
        "samantha", "daniel", "karen", "moira", "anna", "petra", "markus", "yannick", "thomas",
        "mónica", "paulina", "alice",
    ];
    let mut matches: Vec<(u8, u8, String)> = Vec::new();
    for (name, locale) in installed_macos_voices() {
        let loc_low = locale.to_ascii_lowercase();
        if loc_low.starts_with(prefix) {
            let n_low = name.to_ascii_lowercase();
            let quality_rank = if n_low.contains("premium") {
                5
            } else if n_low.contains("enhanced") {
                4
            } else if n_low.contains("siri") {
                3
            } else if PREFERRED_VOICES.iter().any(|p| n_low == *p) {
                2
            } else if NOVELTY_VOICES.iter().any(|nv| n_low == *nv) {
                0
            } else {
                1
            };
            let gender_rank = match req_gender {
                None => 1,
                Some(want) => {
                    if quality_rank == 0 {
                        0
                    } else {
                        match macos_voice_gender(&n_low) {
                            Some(got) if got == want => 2,
                            None => 1,
                            Some(_) => 0,
                        }
                    }
                }
            };
            matches.push((gender_rank, quality_rank, name.clone()));
        }
    }
    matches.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)).then_with(|| a.2.cmp(&b.2)));
    matches.into_iter().next().map(|(_, _, name)| name)
}

/// Render a clean 22.05 kHz mono PCM WAV via macOS `/usr/bin/say` when neural Piper TTS isn't
/// installed yet, returning `(wav_bytes, voice_name)`. Always returns `None` off macOS.
pub fn synthesize_macos_system_wav(
    text: &str,
    language_iso: &str,
    focus: &str,
    voice_style: Option<&str>,
) -> Option<(Vec<u8>, String)> {
    #[cfg(target_os = "macos")]
    {
        let clean = text.trim();
        if clean.is_empty() {
            return None;
        }
        let voice = pick_macos_voice(language_iso, voice_style)?;
        let rate = if focus == "vowel_length" { "145" } else { "168" };
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_say_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let status = std::process::Command::new("/usr/bin/say")
            .args([
                "-v",
                &voice,
                "-r",
                rate,
                "--data-format=LEI16@22050",
                "-o",
                tmp_wav.to_str()?,
                clean,
            ])
            .status()
            .ok()?;
        if !status.success() || !tmp_wav.is_file() {
            let _ = std::fs::remove_file(&tmp_wav);
            return None;
        }
        let bytes = std::fs::read(&tmp_wav).ok()?;
        let _ = std::fs::remove_file(&tmp_wav);
        if bytes.is_empty() {
            None
        } else {
            Some((bytes, voice))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (text, language_iso, focus, voice_style);
        None
    }
}

/// Render a zero-download mono PCM WAV using the operating system's built-in voice engine:
///   - macOS: `/usr/bin/say` (prefers Premium/Enhanced/Siri voices matching requested register)
///   - Windows: built-in `System.Speech.Synthesis.SpeechSynthesizer` (hidden PowerShell window)
/// - Linux / Steam Deck: `espeak-ng` or `espeak` if present on `PATH`
///
/// Returns `(wav_bytes, human_readable_engine_label)`.
pub fn synthesize_os_system_wav(
    text: &str,
    language_iso: &str,
    focus: &str,
    voice_style: Option<&str>,
) -> Option<(Vec<u8>, String)> {
    #[cfg(target_os = "macos")]
    {
        synthesize_macos_system_wav(text, language_iso, focus, voice_style)
            .map(|(bytes, voice)| (bytes, format!("macOS System Voice · {voice}")))
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let clean = text.trim();
        if clean.is_empty() {
            return None;
        }
        let lang_prefix = language_iso
            .trim()
            .to_ascii_lowercase()
            .split(['-', '_'])
            .next()
            .unwrap_or("en")
            .to_string();
        let gender = match voice_style.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("fem" | "feminine" | "female") => "Female",
            Some("masc" | "masculine" | "male") => "Male",
            _ => "",
        };
        let rate = if focus == "vowel_length" { "-2" } else { "0" };
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_wintts_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let script = r#"
Add-Type -AssemblyName System.Speech
$s = New-Object System.Speech.Synthesis.SpeechSynthesizer
$lang = $env:ANAM_TTS_LANG
$gender = $env:ANAM_TTS_GENDER
if ($lang -and $lang -ne 'auto') {
  $pool = $s.GetInstalledVoices() | Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.TwoLetterISOLanguageName -eq $lang }
  $match = $null
  if ($gender) {
    $match = $pool | Where-Object { $_.VoiceInfo.Gender.ToString() -eq $gender } | Select-Object -First 1
  }
  if (-not $match) { $match = $pool | Select-Object -First 1 }
  if ($match) { $s.SelectVoice($match.VoiceInfo.Name) }
}
$s.Rate = [int]$env:ANAM_TTS_RATE
$s.SetOutputToWaveFile($env:ANAM_TTS_WAV)
$s.Speak($env:ANAM_TTS_TEXT)
$voiceName = $s.Voice.Name
$s.Dispose()
Write-Output $voiceName
"#;
        let out = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                script,
            ])
            .env("ANAM_TTS_TEXT", clean)
            .env("ANAM_TTS_WAV", &tmp_wav)
            .env("ANAM_TTS_LANG", &lang_prefix)
            .env("ANAM_TTS_GENDER", gender)
            .env("ANAM_TTS_RATE", rate)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !out.status.success() || !tmp_wav.is_file() {
            let _ = std::fs::remove_file(&tmp_wav);
            return None;
        }
        let bytes = std::fs::read(&tmp_wav).ok()?;
        let _ = std::fs::remove_file(&tmp_wav);
        if bytes.is_empty() {
            return None;
        }
        let vname = String::from_utf8_lossy(&out.stdout)
            .lines()
            .last()
            .unwrap_or("SAPI")
            .trim()
            .to_string();
        let label = if vname.is_empty() {
            "Windows System Voice".to_string()
        } else {
            format!("Windows System Voice · {vname}")
        };
        Some((bytes, label))
    }
    #[cfg(target_os = "linux")]
    {
        let clean = text.trim();
        if clean.is_empty() {
            return None;
        }
        let lang_prefix = {
            let p = language_iso
                .trim()
                .to_ascii_lowercase()
                .split(['-', '_'])
                .next()
                .unwrap_or("en")
                .to_string();
            if p.is_empty() || p == "auto" {
                "en".to_string()
            } else {
                p
            }
        };
        let voice_arg = match voice_style.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("fem" | "feminine" | "female") => format!("{lang_prefix}+f3"),
            Some("masc" | "masculine" | "male") => format!("{lang_prefix}+m3"),
            _ => lang_prefix.clone(),
        };
        let speed = if focus == "vowel_length" { "130" } else { "155" };
        let tmp_wav = std::env::temp_dir().join(format!(
            "anamnesis_lintts_{}_{}.wav",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        for bin in ["espeak-ng", "espeak"] {
            if let Ok(status) = std::process::Command::new(bin)
                .args([
                    "-v",
                    &voice_arg,
                    "-s",
                    speed,
                    "-w",
                    tmp_wav.to_str()?,
                    "--",
                    clean,
                ])
                .status()
            {
                if status.success() && tmp_wav.is_file() {
                    let bytes = std::fs::read(&tmp_wav).ok()?;
                    let _ = std::fs::remove_file(&tmp_wav);
                    if !bytes.is_empty() {
                        return Some((bytes, format!("Linux System Voice · {bin} ({voice_arg})")));
                    }
                }
            }
        }
        let _ = std::fs::remove_file(&tmp_wav);
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (text, language_iso, focus, voice_style);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_raw_s16le_pcm_and_unflushed_wav_header() {
        let mut raw_pcm = Vec::new();
        for s in [0i16, 16384, -16384, 32767] {
            raw_pcm.extend_from_slice(&s.to_le_bytes());
        }
        let decoded_raw = decode_raw_or_unflushed_wav_s16le(&raw_pcm);
        assert_eq!(decoded_raw.len(), 4);
        assert!((decoded_raw[1] - 0.5).abs() < 0.001);
        assert!((decoded_raw[2] + 0.5).abs() < 0.001);

        // Simulate a SIGKILL-truncated RIFF/WAVE header where `data` size is left at 0.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&0u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&16000u32.to_le_bytes());
        wav.extend_from_slice(&32000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&0u32.to_le_bytes());
        wav.extend_from_slice(&raw_pcm);

        let decoded_wav = decode_raw_or_unflushed_wav_s16le(&wav);
        assert_eq!(decoded_wav.len(), 4);
        assert!((decoded_wav[1] - 0.5).abs() < 0.001);
    }

    #[test]
    fn condition_mic_removes_dc_boosts_quiet_speech_and_preserves_silence() {
        let sr = 16_000u32;
        // 1. Quiet 440 Hz tone + DC offset wrapped in dead air.
        let mut raw = vec![0.25f32; sr as usize]; // 1s lead DC silence
        for i in 0..(sr as usize / 2) {
            let t = i as f32 / sr as f32;
            raw.push(0.25 + 0.08 * (2.0 * std::f32::consts::PI * 440.0 * t).sin());
        }
        raw.extend(std::iter::repeat_n(0.25f32, sr as usize)); // 1s tail DC silence

        let (cond, peak) = condition_mic_samples_for_speech(&raw, sr);
        assert!(
            peak > 0.65 && peak <= 0.98,
            "expected quiet speech boosted near 0.72, got peak={peak}"
        );
        let mean: f32 = cond.iter().copied().sum::<f32>() / cond.len() as f32;
        assert!(mean.abs() < 0.02, "expected DC removed, got mean={mean}");
        // Should trim most of the 2s dead air while keeping lead+tail pads (~1.42s total).
        assert!(
            cond.len() < (sr as usize * 2),
            "expected dead air trimmed, got {} samples",
            cond.len()
        );
        // Lead and tail edges must be silent pads.
        assert!(cond[..200].iter().all(|&s| s == 0.0));
        assert!(cond[cond.len() - 200..].iter().all(|&s| s == 0.0));

        // 2. Near-silence must NOT be amplified into loud hiss.
        let quiet_noise: Vec<f32> = (0..sr as usize)
            .map(|i| if i % 2 == 0 { 0.0002 } else { -0.0002 })
            .collect();
        let (_, noise_peak) = condition_mic_samples_for_speech(&quiet_noise, sr);
        assert!(
            noise_peak < 0.01,
            "expected silence left unamplified, got {noise_peak}"
        );

        // 3. Running conditioning a second time keeps peak stable (idempotent).
        let (cond2, peak2) = condition_mic_samples_for_speech(&cond, sr);
        assert!(
            (peak2 - peak).abs() < 0.08,
            "expected idempotent peak (p1={peak}, p2={peak2})"
        );
        assert!(
            (cond2.len() as i64 - cond.len() as i64).abs() < (sr as i64 / 2),
            "expected idempotent length (l1={}, l2={})",
            cond.len(),
            cond2.len()
        );
    }

    #[test]
    fn resample_48k_to_16k_attenuates_high_frequency_alias() {
        let sr = 48_000u32;
        // 16 kHz tone @ 48 kHz would alias to DC if naively decimated by 3!
        let hf: Vec<f32> = (0..4800)
            .map(|i| (2.0 * std::f32::consts::PI * 16_000.0 * (i as f32 / sr as f32)).sin() * 0.8)
            .collect();
        let down = resample_mono_to_16khz(&hf, sr);
        assert_eq!(down.len(), 1600);
        let hf_rms = (down.iter().skip(30).take(1500).map(|&s| s * s).sum::<f32>() / 1500.0).sqrt();
        assert!(hf_rms < 0.02, "expected 16 kHz alias suppressed, got rms={hf_rms}");

        // 1 kHz voice tone should pass cleanly with near-unity amplitude.
        let voice: Vec<f32> = (0..4800)
            .map(|i| (2.0 * std::f32::consts::PI * 1_000.0 * (i as f32 / sr as f32)).sin() * 0.6)
            .collect();
        let voice_down = resample_mono_to_16khz(&voice, sr);
        let voice_rms =
            (voice_down.iter().skip(30).take(1500).map(|&s| s * s).sum::<f32>() / 1500.0).sqrt();
        assert!(voice_rms > 0.38, "expected 1 kHz tone preserved, got rms={voice_rms}");

        // 44.1 kHz arbitrary rate resampler produces expected length.
        let from_44k = vec![0.25f32; 4410];
        let out_44k = resample_mono_to_16khz(&from_44k, 44_100);
        assert!((out_44k.len() as i32 - 1600).abs() <= 2);
    }

    #[test]
    fn condition_mic_plosive_spike_still_boosts_soft_speech() {
        let sr = 16_000u32;
        let mut raw = vec![0.0f32; sr as usize]; // 1s soft tone @ 0.07 peak
        for (i, s) in raw.iter_mut().enumerate() {
            let t = i as f32 / sr as f32;
            *s = 0.07 * (2.0 * std::f32::consts::PI * 300.0 * t).sin();
        }
        // Inject a single loud plosive spike (0.85) in the middle.
        raw[sr as usize / 2] = 0.85;
        raw[sr as usize / 2 + 1] = -0.82;

        let (cond, _peak) = condition_mic_samples_for_speech(&raw, sr);
        // Check RMS of the body away from the spike — 90th-percentile leveling should boost it far above 0.05!
        let lead = (sr as usize * 250) / 1000;
        let body = &cond[lead..lead + (sr as usize / 5)];
        let rms = (body.iter().map(|&s| s * s).sum::<f32>() / body.len() as f32).sqrt();
        assert!(
            rms > 0.32,
            "expected soft speech boosted despite plosive spike, got body rms={rms}"
        );
    }

    #[test]
    fn shared_mic_buffer_preroll_and_auto_stop_vad() {
        let mut buf = SharedMicBuffer::new(16_000);
        // Push 500 ms of quiet audio while warm in standby (should cap pre-roll at 350 ms = 5,600 samples).
        let quiet = vec![40i16; 8000];
        buf.push_raw_i16(&quiet);
        assert_eq!(buf.preroll.len(), PREROLL_SAMPLES_16K);

        // Start recording with pre-roll enabled -> drains 5,600 samples immediately.
        buf.begin_recording(true);
        assert_eq!(buf.active_samples.len(), PREROLL_SAMPLES_16K);

        // Feed 400 ms of clear speech (amplitude ~4000 => RMS ~0.086).
        let mut speech = Vec::with_capacity(6400);
        for i in 0..6400 {
            let s = ((i as f32 * 0.12).sin() * 4500.0) as i16;
            speech.push(s);
        }
        buf.push_raw_i16(&speech);
        let mid = buf.live_status();
        assert!(mid.speech_detected);
        assert!(!mid.should_auto_stop);
        assert!(mid.level > 0.35);

        // Feed 1000 ms of silence -> triggers `should_auto_stop`.
        let silence = vec![10i16; 16_000];
        buf.push_raw_i16(&silence);
        let end = buf.live_status();
        assert!(end.should_auto_stop, "expected auto-stop after pause, got {end:?}");

        let taken = buf.finish_recording();
        assert_eq!(taken.len(), PREROLL_SAMPLES_16K + 6400 + 16_000);
        assert!(!buf.live_status().recording);

        // Interrupting TTS: `include_preroll = false` clears standby buffer.
        buf.push_raw_i16(&quiet);
        buf.begin_recording(false);
        assert!(buf.active_samples.is_empty());
    }

    #[test]
    fn condition_mic_preserves_voiced_stop_closure_murmur() {
        let sr = 16_000u32;
        let vowel_len = (sr as usize * 300) / 1000;
        let closure_len = (sr as usize * 50) / 1000; // 50 ms voiced `/b/` lip closure
        let mut raw = Vec::with_capacity(vowel_len * 2 + closure_len);
        for i in 0..vowel_len {
            let t = i as f32 / sr as f32;
            raw.push(0.14 * (2.0 * std::f32::consts::PI * 300.0 * t).sin());
        }
        for i in 0..closure_len {
            let t = i as f32 / sr as f32;
            raw.push(0.015 * (2.0 * std::f32::consts::PI * 120.0 * t).sin());
        }
        for i in 0..vowel_len {
            let t = i as f32 / sr as f32;
            raw.push(0.14 * (2.0 * std::f32::consts::PI * 300.0 * t).sin());
        }

        let (cond, _) = condition_mic_samples_for_speech(&raw, sr);
        let lead = (sr as usize * 180) / 1000;
        let v_seg = &cond[lead + 1200..lead + 3200];
        let c_seg = &cond[lead + vowel_len + 160..lead + vowel_len + closure_len - 160];
        let v_rms = (v_seg.iter().map(|&s| s * s).sum::<f32>() / v_seg.len() as f32).sqrt();
        let c_rms = (c_seg.iter().map(|&s| s * s).sum::<f32>() / c_seg.len() as f32).sqrt();
        let ratio = c_rms / v_rms.max(1e-6);
        let orig_ratio = 0.015f32 / 0.14f32;
        assert!(
            ratio >= orig_ratio * 0.78,
            "expected voiced /b/ murmur preserved (orig_ratio={orig_ratio:.3}, got {ratio:.3})"
        );
    }
}
