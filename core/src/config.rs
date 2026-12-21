//! `config.rs` — Persistent user preferences for the Anamnesis Client App.
//!
//! Stores lightweight UI & folder preferences in the OS standard application
//! config directory (separate from the read-only course archive):
//!   - macOS:   `~/Library/Application Support/org.anamnesis.app/config.json`
//!   - Linux:   `$XDG_CONFIG_HOME/anamnesis/config.json` (or `~/.config/anamnesis/config.json`)
//!   - Windows: `%APPDATA%\Anamnesis\config.json`
//!
//! Zero external crates required — pure Rust stdlib + `serde_json`.

use crate::default_archive_root;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Remembers the learner's most recent course/lesson so the home screen can
/// show a one-click "Continue Learning" button on launch.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LastOpenedLesson {
    pub course_id: String,
    pub course_title: String,
    pub module_id: String,
    pub lesson_id: String,
    pub lesson_title: String,
}

/// Persisted desktop/client preferences saved across restarts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserConfig {
    /// Path to the user's SPEC v1.1 archive root (`courses/`, `state/`, `decks/`).
    pub archive_root: String,
    /// `"dark"` or `"light"`.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Preferred video playback rate (e.g. `1.0`, `1.25`, `1.5`).
    #[serde(default = "default_playback_rate")]
    pub playback_rate: f64,
    /// True once the user confirms or chooses their archive folder on first launch.
    #[serde(default)]
    pub setup_complete: bool,
    /// Previous archive root paths remembered after library migrations so any
    /// moved pointer breadcrumbs or stray `.part` files can still be located.
    #[serde(default)]
    pub previous_archive_roots: Vec<String>,
    /// Optional override for the Firefox extension's Downloads staging folder
    /// (defaults to `~/Downloads/Anamnesis` when empty).
    #[serde(default)]
    pub downloads_staging_folder: String,
    /// ISO-8601 timestamp of the most recent verified library migration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_migrated_at: Option<String>,
    /// Most recently active learner profile ID sharing this course bank.
    #[serde(default = "default_user_id")]
    pub active_user_id: String,
    /// Optional private per-user state directory (for shared/read-only homelab course banks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_state_root_override: Option<String>,
    /// Most recently viewed lesson for instant one-click resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_opened: Option<LastOpenedLesson>,
    /// Learner's primary/native ISO-639-1 language code (e.g. `"en"`, `"de"`, `"es"`)
    /// used for NPC mentors and general read-aloud across all subjects.
    #[serde(default = "default_native_language")]
    pub native_language: String,
    /// True only when the learner explicitly chose Barebones to opt out of automatic
    /// background speech/voice model downloads.
    #[serde(default)]
    pub speech_auto_download_disabled: bool,
    /// Preferred listen-and-repeat reference voice register (`""`, `"fem"`, or `"masc"`).
    #[serde(default)]
    pub practice_voice_style: String,
    /// Preferred reference voice source in Pronunciation Trainer (`""`, `"fem"`, `"masc"`, or `"char:<id>"`).
    /// Never stores `"instructor"`, so toggling instructor override never forgets your generated voice default.
    #[serde(default)]
    pub practice_voice_source: String,
    /// When true, use the learner's chosen TTS/character voice even on drills that have
    /// an instructor recording, until switched back to `Instructor Recording`.
    #[serde(default)]
    pub practice_override_instructor: bool,
    /// Opt-in: automatically fetch matching open-licensed Anki decks when new courses appear.
    #[serde(default)]
    pub auto_import_open_decks: bool,
    /// Opt-in: quietly download 1 lesson ahead for offline study (never streams remotely).
    #[serde(default)]
    pub prefetch_next_lesson: bool,
}

/// Normalize a listen-and-repeat voice register preference (`"fem"` | `"masc"` | `""`).
pub fn normalize_practice_voice_style(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "fem" | "feminine" | "female" => "fem".to_string(),
        "masc" | "masculine" | "male" => "masc".to_string(),
        _ => String::new(),
    }
}

/// Normalize a Pronunciation Trainer default generated/character voice (`"fem"`, `"masc"`, `"char:<id>"`, or `""`).
/// Maps `"instructor"` and unknown values to `""` so `practice_override_instructor` tracks instructor override independently.
pub fn normalize_practice_voice_source(raw: &str) -> String {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "fem" | "feminine" | "female" => "fem".to_string(),
        "masc" | "masculine" | "male" => "masc".to_string(),
        _ => {
            if let Some(rest) = trimmed
                .strip_prefix("char:")
                .or_else(|| trimmed.strip_prefix("CHAR:"))
            {
                let id = rest.trim();
                if id.is_empty() {
                    String::new()
                } else {
                    format!("char:{id}")
                }
            } else {
                String::new()
            }
        }
    }
}

/// Normalize a locale or language tag (e.g. `"en_US.UTF-8"`, `"de-AT"`) into a lowercase
/// 2–3 letter ISO language code (`"en"`, `"de"`). Returns `""` for invalid/generic tags.
pub fn normalize_language_iso(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let no_enc = trimmed.split(['.', '@']).next().unwrap_or("");
    let primary = no_enc
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if primary.is_empty()
        || matches!(primary.as_str(), "c" | "posix" | "auto")
        || !(2..=3).contains(&primary.len())
        || !primary.bytes().all(|b| b.is_ascii_alphabetic())
    {
        return String::new();
    }
    primary
}

/// Detect the OS display/preferred language as a normalized ISO-639-1 code (cached once per run).
pub fn detect_os_native_language() -> String {
    static DETECTED: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DETECTED
        .get_or_init(|| {
            for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
                if let Ok(val) = std::env::var(key) {
                    let norm = normalize_language_iso(&val);
                    if !norm.is_empty() {
                        return norm;
                    }
                }
            }
            #[cfg(target_os = "macos")]
            {
                use std::process::{Command, Stdio};
                if let Ok(out) = Command::new("/usr/bin/defaults")
                    .args(["read", "-g", "AppleLocale"])
                    .stdin(Stdio::null())
                    .stderr(Stdio::null())
                    .output()
                {
                    if out.status.success() {
                        let raw = String::from_utf8_lossy(&out.stdout);
                        let norm = normalize_language_iso(&raw);
                        if !norm.is_empty() {
                            return norm;
                        }
                    }
                }
            }
            "en".to_string()
        })
        .clone()
}

fn default_native_language() -> String {
    detect_os_native_language()
}

fn default_theme() -> String {
    "dark".to_string()
}

fn default_playback_rate() -> f64 {
    1.0
}

fn default_user_id() -> String {
    "default".to_string()
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            archive_root: default_archive_root().to_string_lossy().to_string(),
            theme: default_theme(),
            playback_rate: default_playback_rate(),
            setup_complete: false,
            previous_archive_roots: Vec::new(),
            downloads_staging_folder: String::new(),
            last_migrated_at: None,
            active_user_id: default_user_id(),
            user_state_root_override: None,
            last_opened: None,
            native_language: default_native_language(),
            speech_auto_download_disabled: false,
            practice_voice_style: String::new(),
            practice_voice_source: String::new(),
            practice_override_instructor: false,
            auto_import_open_decks: false,
            prefetch_next_lesson: false,
        }
    }
}

/// Resolve the OS-native path for Anamnesis's `config.json`.
pub fn default_config_path() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("org.anamnesis.app")
                .join("config.json");
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("Anamnesis").join("config.json");
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("anamnesis").join("config.json");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("anamnesis")
                .join("config.json");
        }
    }

    PathBuf::from("anamnesis-config.json")
}

/// Load `UserConfig` from disk, falling back cleanly to defaults if not created yet.
pub fn load_config(path: &Path) -> UserConfig {
    let Ok(raw) = fs::read_to_string(path) else {
        return UserConfig::default();
    };
    let mut cfg = serde_json::from_str::<UserConfig>(&raw).unwrap_or_default();
    if cfg.archive_root.trim().is_empty() {
        cfg.archive_root = default_archive_root().to_string_lossy().to_string();
    }
    if !(0.5..=3.0).contains(&cfg.playback_rate) {
        cfg.playback_rate = 1.0;
    }
    let norm_lang = normalize_language_iso(&cfg.native_language);
    cfg.native_language = if norm_lang.is_empty() {
        detect_os_native_language()
    } else {
        norm_lang
    };
    cfg.practice_voice_style = normalize_practice_voice_style(&cfg.practice_voice_style);
    cfg.practice_voice_source = normalize_practice_voice_source(&cfg.practice_voice_source);
    cfg
}

/// Persist `UserConfig` atomically (creating parent directories if needed).
pub fn save_config(path: &Path, cfg: &UserConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create config dir {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| format!("Failed to serialize config: {}", e))?;
    fs::write(path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_user_config_and_last_opened() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_cfg_test_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);

        let cfg = UserConfig {
            archive_root: "/tmp/my-archive".to_string(),
            theme: "light".to_string(),
            playback_rate: 1.5,
            setup_complete: true,
            previous_archive_roots: vec!["/tmp/old-archive".to_string()],
            downloads_staging_folder: "/tmp/downloads-anamnesis".to_string(),
            last_migrated_at: Some("2026-12-15T09:00:00Z".to_string()),
            active_user_id: "elaina".to_string(),
            user_state_root_override: Some("/tmp/elaina-state".to_string()),
            last_opened: Some(LastOpenedLesson {
                course_id: "german-foundations".to_string(),
                course_title: "German Foundations".to_string(),
                module_id: "02_M1_Noun_Gender".to_string(),
                lesson_id: "02_M1_L1_What_is_noun_gender".to_string(),
                lesson_title: "What is noun gender?".to_string(),
            }),
            native_language: "en".to_string(),
            speech_auto_download_disabled: true,
            practice_voice_style: "fem".to_string(),
            practice_voice_source: "fem".to_string(),
            practice_override_instructor: true,
            auto_import_open_decks: false,
            prefetch_next_lesson: true,
        };

        save_config(&tmp, &cfg).unwrap();
        let loaded = load_config(&tmp);
        let _ = fs::remove_file(&tmp);

        assert_eq!(loaded.archive_root, "/tmp/my-archive");
        assert_eq!(loaded.theme, "light");
        assert_eq!(loaded.playback_rate, 1.5);
        assert!(loaded.setup_complete);
        assert_eq!(loaded.last_opened, cfg.last_opened);
        assert_eq!(loaded.native_language, "en");
        assert!(loaded.speech_auto_download_disabled);
        assert_eq!(loaded.practice_voice_style, "fem");
        assert_eq!(loaded.practice_voice_source, "fem");
        assert!(loaded.practice_override_instructor);
        assert!(loaded.prefetch_next_lesson);
    }

    #[test]
    fn normalizes_practice_voice_source_values() {
        assert_eq!(normalize_practice_voice_source("Instructor"), "");
        assert_eq!(normalize_practice_voice_source("  fem "), "fem");
        assert_eq!(normalize_practice_voice_source("Masculine"), "masc");
        assert_eq!(normalize_practice_voice_source("char: marta "), "char:marta");
        assert_eq!(normalize_practice_voice_source("char:"), "");
        assert_eq!(normalize_practice_voice_source("tts"), "");
        assert_eq!(normalize_practice_voice_source("auto"), "");
    }

    #[test]
    fn normalizes_practice_voice_style_values() {
        assert_eq!(normalize_practice_voice_style("fem"), "fem");
        assert_eq!(normalize_practice_voice_style("Feminine"), "fem");
        assert_eq!(normalize_practice_voice_style("female"), "fem");
        assert_eq!(normalize_practice_voice_style("masc"), "masc");
        assert_eq!(normalize_practice_voice_style("Masculine"), "masc");
        assert_eq!(normalize_practice_voice_style("male"), "masc");
        assert_eq!(normalize_practice_voice_style("instructor"), "");
        assert_eq!(normalize_practice_voice_style(""), "");
    }

    #[test]
    fn legacy_config_defaults_speech_auto_download_enabled() {
        let tmp = std::env::temp_dir().join(format!(
            "anamnesis_cfg_legacy_{}.json",
            std::process::id()
        ));
        fs::write(&tmp, r#"{"archiveRoot":"/tmp/legacy","theme":"dark","playbackRate":1.0}"#).unwrap();
        let loaded = load_config(&tmp);
        let _ = fs::remove_file(&tmp);
        assert!(!loaded.speech_auto_download_disabled);
        assert_eq!(loaded.practice_voice_style, "");
        assert_eq!(loaded.practice_voice_source, "");
        assert!(!loaded.practice_override_instructor);
        assert!(!loaded.prefetch_next_lesson);
    }

    #[test]
    fn normalizes_locale_strings_into_iso_codes() {
        assert_eq!(normalize_language_iso("en_US.UTF-8"), "en");
        assert_eq!(normalize_language_iso("de-AT"), "de");
        assert_eq!(normalize_language_iso("fr_FR@euro"), "fr");
        assert_eq!(normalize_language_iso("C.UTF-8"), "");
        assert_eq!(normalize_language_iso("POSIX"), "");
        assert_eq!(normalize_language_iso("auto"), "");
        assert_eq!(normalize_language_iso(""), "");
    }
}
