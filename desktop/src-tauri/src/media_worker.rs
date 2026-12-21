//! `media_worker.rs` — Quiet, low-priority background media indexer.
//!
//! Drains `anamnesis_core::practice::discover_background_indexing_jobs(&archive_root)`:
//! - Transcribes uncaptioned video/audio lessons via locally installed Whisper STT into
//!   `<archiveRoot>/state/transcripts/<course>/<module>/<lesson>.vtt`.
//! - Runs optional scanned-PDF OCR via `tesseract` (+ `pdftoppm` or macOS `sips` fallback) into
//!   `<archiveRoot>/state/ocr-cache/<sha256>.json`.
//!
//! Non-negotiable boundaries:
//! - NEVER writes into read-only `courses/`.
//! - Yields cleanly whenever a speech pack download or live microphone recording is active.
//! - Runs at `1–2` threads so the learner's machine stays responsive and quiet.

use crate::onnx_runtime;
use crate::CachedCoachState;
use anamnesis_core::practice::{
    discover_background_indexing_jobs, save_cached_pdf_ocr, save_generated_vtt, OcrPageRecord,
    PendingOcrJob, PendingSttJob,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

const TARGET_SR: u32 = crate::native_audio::TARGET_STT_SAMPLE_RATE; // 16_000 Hz
const MAX_MEDIA_SAMPLES_16K: usize = TARGET_SR as usize * 60 * 60 * 2; // 2 hours
const MAX_OCR_PAGES: usize = 40;
const FAILURE_COOLDOWN: Duration = Duration::from_secs(30 * 60);
const MIN_MEDIA_BYTES: u64 = 1024;
const SILENT_CHUNK_RMS_THRESHOLD: f32 = 0.0008;
const MIN_CHUNK_SAMPLES_16K: usize = (TARGET_SR as usize * 35) / 100; // 0.35 s

fn should_yield(mic_recording: &AtomicBool, quitting: &AtomicBool) -> bool {
    quitting.load(Ordering::SeqCst)
        || mic_recording.load(Ordering::SeqCst)
        || onnx_runtime::is_speech_download_active()
}

fn file_mtime_secs(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn is_cooling_down(
    cooldowns: &HashMap<String, (u64, Instant)>,
    key: &str,
    mtime: u64,
) -> bool {
    if let Some((prev_mtime, when)) = cooldowns.get(key) {
        if *prev_mtime == mtime && when.elapsed() < FAILURE_COOLDOWN {
            return true;
        }
    }
    false
}

fn find_executable(name: &str, extra_candidates: &[&str]) -> Option<PathBuf> {
    if let Some(paths) = std::env::var_os("PATH") {
        let exe_name = if cfg!(windows) && !name.ends_with(".exe") {
            format!("{name}.exe")
        } else {
            name.to_string()
        };
        for dir in std::env::split_paths(&paths) {
            let cand = dir.join(&exe_name);
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    for raw in extra_candidates {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_ffmpeg() -> Option<PathBuf> {
    find_executable(
        "ffmpeg",
        &[
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
            "/usr/bin/ffmpeg",
        ],
    )
}

fn find_tesseract() -> Option<PathBuf> {
    find_executable(
        "tesseract",
        &[
            "/opt/homebrew/bin/tesseract",
            "/usr/local/bin/tesseract",
            "/usr/bin/tesseract",
        ],
    )
}

fn find_pdftoppm() -> Option<PathBuf> {
    find_executable(
        "pdftoppm",
        &[
            "/opt/homebrew/bin/pdftoppm",
            "/usr/local/bin/pdftoppm",
            "/usr/bin/pdftoppm",
        ],
    )
}

/// Extract audio from a local `.wav`, `.mp4`, `.m4a`, `.mp3`, `.ogg`, or `.opus` file into
/// `16 kHz` mono `f32` PCM (capped at 2 hours). Uses `ffmpeg` when installed and falls back to
/// macOS's built-in `/usr/bin/afconvert` with zero extra dependencies.
fn extract_media_to_16khz_mono(media_path: &Path) -> Result<Vec<f32>, String> {
    let meta = fs::metadata(media_path)
        .map_err(|e| format!("Could not inspect {}: {}", media_path.display(), e))?;
    if meta.len() < MIN_MEDIA_BYTES {
        return Err("Media file is too small (< 1 KB)".to_string());
    }

    let ext = media_path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if ext == "wav" {
        let bytes = fs::read(media_path)
            .map_err(|e| format!("Could not read {}: {}", media_path.display(), e))?;
        let (sr, samples) = anamnesis_core::prosody::decode_wav_mono_f32(&bytes)?;
        let mut resampled = crate::native_audio::resample_mono_to_16khz(&samples, sr);
        resampled.truncate(MAX_MEDIA_SAMPLES_16K);
        return Ok(resampled);
    }

    let tmp_wav = std::env::temp_dir().join(format!(
        "anamnesis_media_idx_{}_{}.wav",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));

    let mut converted = false;
    if let Some(ffmpeg) = find_ffmpeg() {
        let status = Command::new(ffmpeg)
            .args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"])
            .arg(media_path)
            .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "wav"])
            .arg(&tmp_wav)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|s| s.success()) && tmp_wav.is_file() {
            converted = true;
        } else {
            let _ = fs::remove_file(&tmp_wav);
        }
    }

    #[cfg(target_os = "macos")]
    if !converted {
        let afconvert = Path::new("/usr/bin/afconvert");
        if afconvert.is_file() {
            let status = Command::new(afconvert)
                .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
                .arg(media_path)
                .arg(&tmp_wav)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) && tmp_wav.is_file() {
                converted = true;
            } else {
                let _ = fs::remove_file(&tmp_wav);
            }
        }
    }

    if !converted {
        let _ = fs::remove_file(&tmp_wav);
        return Err("No compatible audio decoder found (install ffmpeg for this format)".to_string());
    }

    let bytes = fs::read(&tmp_wav);
    let _ = fs::remove_file(&tmp_wav);
    let bytes = bytes.map_err(|e| format!("Failed reading decoded WAV: {}", e))?;
    let (sr, samples) = anamnesis_core::prosody::decode_wav_mono_f32(&bytes)?;
    let mut resampled = crate::native_audio::resample_mono_to_16khz(&samples, sr);
    resampled.truncate(MAX_MEDIA_SAMPLES_16K);
    Ok(resampled)
}

/// Partition `samples` into Whisper-friendly chunks (`~24 s` target), snapping each cut to the
/// quietest `100 ms` RMS valley inside `[18 s .. 28 s]` so spoken words are rarely severed.
pub fn plan_silence_aligned_chunks(samples: &[f32], sample_rate: u32) -> Vec<(usize, usize)> {
    let n = samples.len();
    if n == 0 || sample_rate == 0 {
        return Vec::new();
    }
    let sr = sample_rate as usize;
    let target = sr * 24;
    let min_win = sr * 18;
    let max_win = sr * 28;
    let frame = (sr / 10).max(1); // 100 ms

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < n {
        let remaining = n - start;
        if remaining <= max_win {
            chunks.push((start, n));
            break;
        }
        let search_lo = start + min_win;
        let search_hi = (start + max_win).min(n);
        let mut best_cut = (start + target).min(n);
        let mut best_rms = f32::INFINITY;

        let mut pos = search_lo;
        while pos + frame <= search_hi {
            let mut sq = 0.0f32;
            for &s in &samples[pos..pos + frame] {
                sq += s * s;
            }
            let rms = (sq / frame as f32).sqrt();
            if rms < best_rms {
                best_rms = rms;
                best_cut = pos + frame / 2;
            }
            pos += frame;
        }

        if best_cut <= start {
            best_cut = (start + target).min(n);
        }
        chunks.push((start, best_cut));
        start = best_cut;
    }
    chunks
}

fn chunk_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sq: f32 = samples.iter().map(|&s| s * s).sum();
    (sq / samples.len() as f32).sqrt()
}

fn format_vtt_timestamp(sec: f64) -> String {
    let clamped = sec.max(0.0);
    let total_ms = (clamped * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let mins = (total_ms % 3_600_000) / 60_000;
    let secs = (total_ms % 60_000) / 1000;
    let ms = total_ms % 1000;
    format!("{hours:02}:{mins:02}:{secs:02}.{ms:03}")
}

/// Format timestamped cues into valid `WEBVTT`. Emits a clean `NOTE` header when no spoken
/// dialogue was detected so the file is marked indexed and not re-transcribed forever.
pub fn build_webvtt_from_cues(cues: &[(f64, f64, String)]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    let mut wrote_any = false;
    for (start, end, raw_text) in cues {
        let text = raw_text.trim();
        if text.is_empty() {
            continue;
        }
        let safe_end = (*end).max(*start + 0.1);
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            format_vtt_timestamp(*start),
            format_vtt_timestamp(safe_end),
            text
        ));
        wrote_any = true;
    }
    if !wrote_any {
        out.push_str("NOTE No spoken dialogue detected\n");
    }
    out
}

fn process_pending_stt_job(
    archive_root: &Path,
    job: &PendingSttJob,
    course_lang_map: &HashMap<String, String>,
    mic_recording: &AtomicBool,
    quitting: &AtomicBool,
) -> Result<bool, String> {
    let media_path = anamnesis_core::spec::resolve_course_file(
        archive_root,
        &job.course_id,
        &job.relative_media_path,
    )?;
    let samples = extract_media_to_16khz_mono(&media_path)?;
    let chunks = plan_silence_aligned_chunks(&samples, TARGET_SR);
    if chunks.is_empty() {
        let vtt = build_webvtt_from_cues(&[]);
        save_generated_vtt(archive_root, &job.course_id, &job.module_id, &job.lesson_id, &vtt)?;
        return Ok(true);
    }

    let lang_iso = course_lang_map
        .get(&job.course_id)
        .map(String::as_str)
        .unwrap_or("auto");

    let mut cues: Vec<(f64, f64, String)> = Vec::new();
    for (start, end) in chunks {
        if should_yield(mic_recording, quitting) {
            return Ok(false);
        }
        let slice = &samples[start..end];
        if slice.len() < MIN_CHUNK_SAMPLES_16K || chunk_rms(slice) < SILENT_CHUNK_RMS_THRESHOLD {
            continue;
        }
        let wav_bytes = anamnesis_core::prosody::encode_wav_mono_i16(TARGET_SR, slice);
        if let Some(text) =
            onnx_runtime::transcribe_speech_wav_bytes_background(archive_root, &wav_bytes, lang_iso)?
        {
            let clean = text.trim();
            if !clean.is_empty() {
                let t0 = start as f64 / TARGET_SR as f64;
                let t1 = end as f64 / TARGET_SR as f64;
                cues.push((t0, t1, clean.to_string()));
            }
        }
    }

    let vtt = build_webvtt_from_cues(&cues);
    save_generated_vtt(
        archive_root,
        &job.course_id,
        &job.module_id,
        &job.lesson_id,
        &vtt,
    )?;
    Ok(true)
}

fn process_pending_ocr_job(
    archive_root: &Path,
    job: &PendingOcrJob,
    tesseract: &Path,
    pdftoppm: Option<&Path>,
    mic_recording: &AtomicBool,
    quitting: &AtomicBool,
) -> Result<bool, String> {
    let pdf_path = anamnesis_core::spec::resolve_course_file(
        archive_root,
        &job.course_id,
        &job.relative_pdf_path,
    )?;
    let tmp_dir = std::env::temp_dir().join(format!(
        "anamnesis_ocr_{}_{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    fs::create_dir_all(&tmp_dir)
        .map_err(|e| format!("Failed creating OCR temp dir: {}", e))?;

    let mut page_pngs: Vec<PathBuf> = Vec::new();
    if let Some(ppm) = pdftoppm {
        let prefix = tmp_dir.join("page");
        let status = Command::new(ppm)
            .args(["-png", "-r", "180", "-l"])
            .arg(MAX_OCR_PAGES.to_string())
            .arg(&pdf_path)
            .arg(&prefix)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok_and(|s| s.success()) {
            if let Ok(entries) = fs::read_dir(&tmp_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
                    {
                        page_pngs.push(p);
                    }
                }
                page_pngs.sort();
            }
        }
    }

    #[cfg(target_os = "macos")]
    if page_pngs.is_empty() {
        let sips = Path::new("/usr/bin/sips");
        if sips.is_file() {
            let out_png = tmp_dir.join("page-001.png");
            let status = Command::new(sips)
                .args(["-s", "format", "png"])
                .arg(&pdf_path)
                .args(["--out"])
                .arg(&out_png)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) && out_png.is_file() {
                page_pngs.push(out_png);
            }
        }
    }

    if page_pngs.is_empty() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err("No PDF rasterizer available (install poppler/pdftoppm)".to_string());
    }

    let mut records: Vec<OcrPageRecord> = Vec::new();
    for (idx, png_path) in page_pngs.iter().enumerate() {
        if should_yield(mic_recording, quitting) {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Ok(false);
        }
        let out = Command::new(tesseract)
            .arg(png_path)
            .arg("stdout")
            .args(["--oem", "1"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(output) = out {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !text.is_empty() {
                    records.push(OcrPageRecord {
                        page: idx + 1,
                        text,
                        origin: "tier2".to_string(),
                    });
                }
            }
        }
    }

    let _ = fs::remove_dir_all(&tmp_dir);
    save_cached_pdf_ocr(archive_root, &job.pdf_sha256, &records)?;
    Ok(true)
}

fn build_course_language_map(archive_root: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    if let Ok(courses) = anamnesis_core::spec::scan_courses(archive_root) {
        for course in courses {
            let (_, iso_opt) = crate::infer_manifest_language_course(&course);
            if let Some(iso) = iso_opt {
                map.insert(course.id, iso);
            }
        }
    }
    map
}

fn refresh_caches_after_indexing(
    archive_root: &Path,
    user_root: &Path,
    coach_cache: &Arc<RwLock<Option<CachedCoachState>>>,
    coach_warming: &Arc<AtomicBool>,
) {
    let _ = anamnesis_core::analysis::refresh_library_analysis(archive_root);
    let _ = crate::onnx_embed::try_run_tier2_pass(archive_root);
    crate::spawn_background_coach_warm(
        archive_root.to_path_buf(),
        user_root.to_path_buf(),
        Arc::clone(coach_cache),
        Arc::clone(coach_warming),
    );
}

/// Spawn the quiet background media indexing thread (auto-`.vtt` captions & optional PDF OCR).
pub fn spawn_background_media_worker(
    archive_root: Arc<RwLock<PathBuf>>,
    user_state_root: Arc<RwLock<PathBuf>>,
    mic_recording: Arc<AtomicBool>,
    coach_cache: Arc<RwLock<Option<CachedCoachState>>>,
    coach_warming: Arc<AtomicBool>,
    quitting: Arc<AtomicBool>,
) {
    std::thread::Builder::new()
        .name("anamnesis-media-worker".to_string())
        .spawn(move || {
            let mut cooldowns: HashMap<String, (u64, Instant)> = HashMap::new();
            // Let startup settle (coach warm, tray, UI) before probing media files.
            for _ in 0..8 {
                if quitting.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }

            loop {
                if quitting.load(Ordering::SeqCst) {
                    break;
                }
                if should_yield(&mic_recording, &quitting) {
                    std::thread::sleep(Duration::from_secs(3));
                    continue;
                }

                let (ar, ur) = match (
                    archive_root.read().ok().map(|g| g.clone()),
                    user_state_root.read().ok().map(|g| g.clone()),
                ) {
                    (Some(a), Some(u)) => (a, u),
                    _ => {
                        std::thread::sleep(Duration::from_secs(5));
                        continue;
                    }
                };

                let stt_ready = onnx_runtime::has_local_stt_installed(&ar);
                let tesseract = find_tesseract();
                let pdftoppm = find_pdftoppm();
                let ocr_ready = tesseract.is_some()
                    && (pdftoppm.is_some()
                        || (cfg!(target_os = "macos") && Path::new("/usr/bin/sips").is_file()));

                if !stt_ready && !ocr_ready {
                    std::thread::sleep(Duration::from_secs(20));
                    continue;
                }

                let (ocr_jobs, stt_jobs) = discover_background_indexing_jobs(&ar);
                let course_lang_map = if stt_ready && !stt_jobs.is_empty() {
                    build_course_language_map(&ar)
                } else {
                    HashMap::new()
                };

                let mut completed_since_refresh = 0usize;
                let mut total_completed_sweep = 0usize;

                if stt_ready {
                    for job in stt_jobs {
                        if should_yield(&mic_recording, &quitting) {
                            break;
                        }
                        let key = format!(
                            "stt:{}/{}/{}:{}",
                            job.course_id, job.module_id, job.lesson_id, job.relative_media_path
                        );
                        let mtime = anamnesis_core::spec::resolve_course_file(
                            &ar,
                            &job.course_id,
                            &job.relative_media_path,
                        )
                        .map(|p| file_mtime_secs(&p))
                        .unwrap_or(0);
                        if is_cooling_down(&cooldowns, &key, mtime) {
                            continue;
                        }
                        match process_pending_stt_job(
                            &ar,
                            &job,
                            &course_lang_map,
                            &mic_recording,
                            &quitting,
                        ) {
                            Ok(true) => {
                                cooldowns.remove(&key);
                                completed_since_refresh += 1;
                                total_completed_sweep += 1;
                                if completed_since_refresh >= 3 {
                                    refresh_caches_after_indexing(
                                        &ar,
                                        &ur,
                                        &coach_cache,
                                        &coach_warming,
                                    );
                                    completed_since_refresh = 0;
                                }
                            }
                            Ok(false) => break, // Yielded mid-job
                            Err(_) => {
                                cooldowns.insert(key, (mtime, Instant::now()));
                            }
                        }
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }

                if ocr_ready && !should_yield(&mic_recording, &quitting) {
                    if let Some(ref tess) = tesseract {
                        for job in ocr_jobs {
                            if should_yield(&mic_recording, &quitting) {
                                break;
                            }
                            let key = format!("ocr:{}", job.pdf_sha256);
                            let mtime = anamnesis_core::spec::resolve_course_file(
                                &ar,
                                &job.course_id,
                                &job.relative_pdf_path,
                            )
                            .map(|p| file_mtime_secs(&p))
                            .unwrap_or(0);
                            if is_cooling_down(&cooldowns, &key, mtime) {
                                continue;
                            }
                            match process_pending_ocr_job(
                                &ar,
                                &job,
                                tess,
                                pdftoppm.as_deref(),
                                &mic_recording,
                                &quitting,
                            ) {
                                Ok(true) => {
                                    cooldowns.remove(&key);
                                    completed_since_refresh += 1;
                                    total_completed_sweep += 1;
                                    if completed_since_refresh >= 3 {
                                        refresh_caches_after_indexing(
                                            &ar,
                                            &ur,
                                            &coach_cache,
                                            &coach_warming,
                                        );
                                        completed_since_refresh = 0;
                                    }
                                }
                                Ok(false) => break, // Yielded mid-job
                                Err(_) => {
                                    cooldowns.insert(key, (mtime, Instant::now()));
                                }
                            }
                            std::thread::sleep(Duration::from_millis(500));
                        }
                    }
                }

                if completed_since_refresh > 0 {
                    refresh_caches_after_indexing(&ar, &ur, &coach_cache, &coach_warming);
                }

                let sleep_secs = if total_completed_sweep > 0 { 8 } else { 30 };
                for _ in 0..sleep_secs {
                    if quitting.load(Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_aligned_chunks_cut_inside_quiet_valleys() {
        let sr = 16_000usize;
        let total = sr * 55;
        let mut samples = vec![0.25f32; total];
        // Carve clear silence valleys at ~22.5 s and ~45.0 s.
        for s in &mut samples[(sr * 22)..(sr * 23)] {
            *s = 0.0;
        }
        for s in &mut samples[(sr * 44 + sr / 2)..(sr * 45 + sr / 2)] {
            *s = 0.0;
        }

        let chunks = plan_silence_aligned_chunks(&samples, sr as u32);
        assert_eq!(chunks.len(), 3, "expected 3 chunks for 55s buffer: {chunks:?}");
        assert_eq!(chunks[0].0, 0);
        assert!(
            chunks[0].1 >= sr * 22 && chunks[0].1 <= sr * 23,
            "first cut should land inside 22..23s silence valley, got {}",
            chunks[0].1 as f64 / sr as f64
        );
        assert_eq!(chunks[1].0, chunks[0].1);
        assert!(
            chunks[1].1 >= sr * 44 + sr / 2 && chunks[1].1 <= sr * 45 + sr / 2,
            "second cut should land inside 44.5..45.5s silence valley, got {}",
            chunks[1].1 as f64 / sr as f64
        );
        assert_eq!(chunks[2].0, chunks[1].1);
        assert_eq!(chunks[2].1, total);
    }

    #[test]
    fn webvtt_builder_formats_timestamps_and_empty_clips() {
        let empty = build_webvtt_from_cues(&[]);
        assert!(empty.starts_with("WEBVTT\n\n"));
        assert!(empty.contains("NOTE No spoken dialogue detected"));

        let vtt = build_webvtt_from_cues(&[
            (0.0, 2.5, "Guten Morgen!".to_string()),
            (3661.25, 3665.0, "Weiter geht's.".to_string()),
        ]);
        assert!(vtt.contains("00:00:00.000 --> 00:00:02.500\nGuten Morgen!\n"));
        assert!(vtt.contains("01:01:01.250 --> 01:01:05.000\nWeiter geht's.\n"));
    }
}
