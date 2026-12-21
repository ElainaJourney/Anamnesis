//! `profiles.rs` — Multi-User & Shared Homelab Learner Isolation.
//!
//! Multiple learners sharing the same computer or a mounted homelab/NAS share read the
//! same deduplicated `<archiveRoot>/courses/` bank while keeping personal progress
//! (`events.jsonl`, `quiz_answers.json`, FSRS memory, streaks, personal decks, `did:key`
//! identity, friends, and `iroh_node.key`) strictly separated inside:
//!   - `<archiveRoot>/users/<user-id>/state/` and `decks/`  (shared writable archive), OR
//!   - `<customStateRoot>/users/<user-id>/state/` and `decks/` (read-only homelab / NAS bank)

use crate::events::now_iso;
use crate::social::{load_or_create_identity, save_identity, LocalIdentity};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_USER_ID: &str = "default";
pub const PROFILES_SCHEMA_VERSION: u32 = 1;
pub const LEGACY_USER_STATE_FILES: &[&str] = &[
    "events.jsonl",
    "identity.json",
    "friends.json",
    "cheers.jsonl",
    "posts.jsonl",
    "network.json",
    "iroh_node.key",
    "quiz_answers.json",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UserProfile {
    pub id: String,
    pub display_name: String,
    pub avatar_emoji: String,
    pub created_at: String,
    pub last_active_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesRegistry {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub users: Vec<UserProfile>,
}

fn default_schema_version() -> u32 {
    PROFILES_SCHEMA_VERSION
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilesSnapshot {
    pub active_user_id: String,
    pub active_user: UserProfile,
    pub user_state_root: String,
    pub shared_archive_read_only: bool,
    pub using_custom_state_folder: bool,
    pub users: Vec<UserProfile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedQuizState {
    pub quiz_key: String,
    pub answers: Value,
    pub submitted: bool,
    pub updated_at: String,
}

/// Sanitize a learner profile ID strictly to safe slug characters, rejecting path traversal.
pub fn sanitize_user_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Learner profile ID cannot be empty.".to_string());
    }
    if trimmed.contains("..") || trimmed.contains('/') || trimmed.contains('\\') {
        return Err("Invalid profile ID (path separators and '..' are not allowed).".to_string());
    }
    let clean: String = trimmed
        .chars()
        .map(|c| {
            let lc = c.to_ascii_lowercase();
            if lc.is_ascii_alphanumeric() || lc == '_' || lc == '-' {
                lc
            } else {
                '-'
            }
        })
        .collect();
    let trimmed_dashes = clean.trim_matches('-').to_string();
    if trimmed_dashes.is_empty() {
        return Err("Profile ID must contain at least one letter or digit.".to_string());
    }
    Ok(trimmed_dashes)
}

fn slugify_user_name(name: &str, existing: &[UserProfile]) -> String {
    let mut base = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        let lc = ch.to_ascii_lowercase();
        if lc.is_ascii_alphanumeric() {
            base.push(lc);
            prev_dash = false;
        } else if !prev_dash && !base.is_empty() {
            base.push('-');
            prev_dash = true;
        }
    }
    let stem = base.trim_matches('-');
    let stem = if stem.is_empty() { "learner" } else { stem };

    if !existing.iter().any(|u| u.id == stem) {
        return stem.to_string();
    }
    let mut idx = 2usize;
    loop {
        let candidate = format!("{}-{}", stem, idx);
        if !existing.iter().any(|u| u.id == candidate) {
            return candidate;
        }
        idx += 1;
    }
}

pub fn ensure_user_state_layout(user_state_root: &Path) -> Result<(), String> {
    for sub in ["state", "decks"] {
        let dir = user_state_root.join(sub);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    }
    Ok(())
}

/// Resolve where a specific user's personal state lives.
pub fn resolve_user_state_root(
    archive_root: &Path,
    user_id: &str,
    state_override: Option<&str>,
) -> PathBuf {
    let clean_id = sanitize_user_id(user_id).unwrap_or_else(|_| DEFAULT_USER_ID.to_string());
    if let Some(custom) = state_override.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return PathBuf::from(custom).join("users").join(clean_id);
    }
    archive_root.join("users").join(clean_id)
}

fn dir_is_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".anamnesis_write_probe_{}", std::process::id()));
    if fs::write(&probe, b"ok").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn resolve_registry_base(
    archive_root: &Path,
    state_override: Option<&str>,
    fallback_local_base: &Path,
) -> (PathBuf, bool, bool) {
    if let Some(custom) = state_override.map(|s| s.trim()).filter(|s| !s.is_empty()) {
        return (PathBuf::from(custom), false, true);
    }
    if dir_is_writable(&archive_root.join("state")) && dir_is_writable(&archive_root.join("users")) {
        (archive_root.to_path_buf(), false, false)
    } else {
        (fallback_local_base.to_path_buf(), true, false)
    }
}

fn profiles_registry_path(base: &Path) -> PathBuf {
    base.join("state").join("profiles.json")
}

fn read_registry(path: &Path) -> Option<ProfilesRegistry> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str::<ProfilesRegistry>(&raw).ok()
}

fn write_registry(path: &Path, reg: &ProfilesRegistry) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let json = serde_json::to_string_pretty(reg)
        .map_err(|e| format!("Failed to serialize profiles registry: {}", e))?;
    fs::write(path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}

fn copy_and_verify_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    let expected_len = fs::metadata(src)
        .map_err(|e| format!("Failed to inspect {}: {}", src.display(), e))?
        .len();
    fs::copy(src, dst)
        .map_err(|e| format!("Failed to copy {} -> {}: {}", src.display(), dst.display(), e))?;
    let actual_len = fs::metadata(dst)
        .map_err(|e| format!("Failed to verify {}: {}", dst.display(), e))?
        .len();
    if actual_len != expected_len {
        return Err(format!(
            "Verification mismatch moving {} ({} vs {})",
            src.display(),
            actual_len,
            expected_len
        ));
    }
    Ok(())
}

fn migrate_legacy_root_state_to_default(archive_root: &Path, default_user_root: &Path) -> Result<(String, String), String> {
    ensure_user_state_layout(default_user_root)?;
    let legacy_state_dir = archive_root.join("state");
    let target_state_dir = default_user_root.join("state");

    let mut display_name = "Learner".to_string();
    let mut avatar_emoji = "🧭".to_string();
    if let Ok(raw_id) = fs::read_to_string(legacy_state_dir.join("identity.json")) {
        if let Ok(parsed) = serde_json::from_str::<LocalIdentity>(&raw_id) {
            if !parsed.display_name.trim().is_empty() {
                display_name = parsed.display_name;
            }
            if !parsed.avatar_emoji.trim().is_empty() {
                avatar_emoji = parsed.avatar_emoji;
            }
        }
    }

    for file_name in LEGACY_USER_STATE_FILES {
        let src = legacy_state_dir.join(file_name);
        if !src.is_file() {
            continue;
        }
        let dst = target_state_dir.join(file_name);
        if !dst.exists() {
            copy_and_verify_file(&src, &dst)?;
        }
        let _ = fs::remove_file(&src);
    }

    // Also copy personal decks from legacy `<archiveRoot>/decks` only if default user has none yet
    let legacy_decks = archive_root.join("decks");
    let target_decks = default_user_root.join("decks");
    if legacy_decks.is_dir() {
        if let Ok(entries) = fs::read_dir(&legacy_decks) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let dst = target_decks.join(entry.file_name());
                    if !dst.exists() {
                        copy_and_verify_file(&p, &dst)?;
                    }
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    Ok((display_name, avatar_emoji))
}

/// Ensure multi-user `profiles.json` and active user state folders exist (auto-migrating
/// any legacy single-user `state/*` files cleanly into `users/default/` with zero data loss).
pub fn ensure_profiles_initialized(
    archive_root: &Path,
    active_user_id: &str,
    state_override: Option<&str>,
    fallback_local_base: &Path,
) -> Result<ProfilesSnapshot, String> {
    let (base, shared_ro, using_custom) =
        resolve_registry_base(archive_root, state_override, fallback_local_base);
    let reg_path = profiles_registry_path(&base);

    let mut reg = if let Some(existing) = read_registry(&reg_path) {
        existing
    } else {
        let default_root = base.join("users").join(DEFAULT_USER_ID);
        let (display_name, avatar_emoji) = if !shared_ro && !using_custom {
            migrate_legacy_root_state_to_default(archive_root, &default_root)?
        } else {
            ensure_user_state_layout(&default_root)?;
            ("Learner".to_string(), "🧭".to_string())
        };
        let now = now_iso();
        let initial = ProfilesRegistry {
            schema_version: PROFILES_SCHEMA_VERSION,
            users: vec![UserProfile {
                id: DEFAULT_USER_ID.to_string(),
                display_name,
                avatar_emoji,
                created_at: now.clone(),
                last_active_at: now,
            }],
        };
        write_registry(&reg_path, &initial)?;
        initial
    };

    if reg.users.is_empty() {
        let now = now_iso();
        reg.users.push(UserProfile {
            id: DEFAULT_USER_ID.to_string(),
            display_name: "Learner".to_string(),
            avatar_emoji: "🧭".to_string(),
            created_at: now.clone(),
            last_active_at: now,
        });
        write_registry(&reg_path, &reg)?;
    }

    let wanted = sanitize_user_id(active_user_id).unwrap_or_else(|_| DEFAULT_USER_ID.to_string());
    let active_idx = reg
        .users
        .iter()
        .position(|u| u.id == wanted)
        .unwrap_or(0);
    let active_user = reg.users[active_idx].clone();
    let user_state_root = base.join("users").join(&active_user.id);
    ensure_user_state_layout(&user_state_root)?;

    Ok(ProfilesSnapshot {
        active_user_id: active_user.id.clone(),
        active_user,
        user_state_root: user_state_root.to_string_lossy().to_string(),
        shared_archive_read_only: shared_ro,
        using_custom_state_folder: using_custom,
        users: reg.users,
    })
}

/// Create a brand-new isolated learner profile sharing the same `<archiveRoot>/courses/` bank.
pub fn create_user_profile(
    archive_root: &Path,
    display_name: &str,
    avatar_emoji: &str,
    state_override: Option<&str>,
    fallback_local_base: &Path,
) -> Result<ProfilesSnapshot, String> {
    let clean_name = display_name.trim();
    if clean_name.is_empty() {
        return Err("Please enter a display name for the new learner profile.".to_string());
    }
    let clean_emoji = if avatar_emoji.trim().is_empty() {
        "🧭".to_string()
    } else {
        avatar_emoji.trim().to_string()
    };

    let init = ensure_profiles_initialized(archive_root, DEFAULT_USER_ID, state_override, fallback_local_base)?;
    let (base, shared_ro, using_custom) =
        resolve_registry_base(archive_root, state_override, fallback_local_base);
    let reg_path = profiles_registry_path(&base);
    let mut reg = ProfilesRegistry {
        schema_version: PROFILES_SCHEMA_VERSION,
        users: init.users,
    };

    let new_id = slugify_user_name(clean_name, &reg.users);
    let now = now_iso();
    let new_profile = UserProfile {
        id: new_id.clone(),
        display_name: clean_name.to_string(),
        avatar_emoji: clean_emoji.clone(),
        created_at: now.clone(),
        last_active_at: now,
    };

    let new_user_root = base.join("users").join(&new_id);
    ensure_user_state_layout(&new_user_root)?;
    let mut identity = load_or_create_identity(&new_user_root)?;
    identity.display_name = clean_name.to_string();
    identity.avatar_emoji = clean_emoji;
    identity.updated_at = now_iso();
    save_identity(&new_user_root, &identity)?;

    reg.users.push(new_profile.clone());
    write_registry(&reg_path, &reg)?;

    Ok(ProfilesSnapshot {
        active_user_id: new_id,
        active_user: new_profile,
        user_state_root: new_user_root.to_string_lossy().to_string(),
        shared_archive_read_only: shared_ro,
        using_custom_state_folder: using_custom,
        users: reg.users,
    })
}

/// Update `profiles.json` display name & avatar when a learner edits their identity card.
pub fn sync_profile_metadata(
    archive_root: &Path,
    user_id: &str,
    display_name: &str,
    avatar_emoji: &str,
    state_override: Option<&str>,
    fallback_local_base: &Path,
) {
    let (base, _, _) = resolve_registry_base(archive_root, state_override, fallback_local_base);
    let reg_path = profiles_registry_path(&base);
    let Some(mut reg) = read_registry(&reg_path) else {
        return;
    };
    let clean_id = sanitize_user_id(user_id).unwrap_or_else(|_| DEFAULT_USER_ID.to_string());
    if let Some(profile) = reg.users.iter_mut().find(|u| u.id == clean_id) {
        if !display_name.trim().is_empty() {
            profile.display_name = display_name.trim().to_string();
        }
        if !avatar_emoji.trim().is_empty() {
            profile.avatar_emoji = avatar_emoji.trim().to_string();
        }
        profile.last_active_at = now_iso();
        let _ = write_registry(&reg_path, &reg);
    }
}

/// Read public list of learner profiles registered in `<archive_root>/state/profiles.json`
/// (used by companion bridge `GET /api/v1/users`).
pub fn list_registered_users(
    archive_root: &Path,
    state_override: Option<&str>,
    fallback_local_base: &Path,
) -> Vec<UserProfile> {
    let (base, _, _) = resolve_registry_base(archive_root, state_override, fallback_local_base);
    read_registry(&profiles_registry_path(&base))
        .map(|r| r.users)
        .unwrap_or_default()
}

fn quiz_answers_path(user_state_root: &Path) -> PathBuf {
    user_state_root.join("state").join("quiz_answers.json")
}

pub fn load_saved_quiz_state(user_state_root: &Path, quiz_key: &str) -> Option<SavedQuizState> {
    let raw = fs::read_to_string(quiz_answers_path(user_state_root)).ok()?;
    let map = serde_json::from_str::<BTreeMap<String, SavedQuizState>>(&raw).ok()?;
    map.get(quiz_key).cloned()
}

pub fn save_quiz_state(
    user_state_root: &Path,
    quiz_key: &str,
    answers: Value,
    submitted: bool,
) -> Result<SavedQuizState, String> {
    ensure_user_state_layout(user_state_root)?;
    let path = quiz_answers_path(user_state_root);
    let mut map: BTreeMap<String, SavedQuizState> = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let entry = SavedQuizState {
        quiz_key: quiz_key.to_string(),
        answers,
        submitted,
        updated_at: now_iso(),
    };
    map.insert(quiz_key.to_string(), entry.clone());
    let json = serde_json::to_string_pretty(&map)
        .map_err(|e| format!("Failed to serialize quiz answers: {}", e))?;
    fs::write(&path, json).map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(entry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{append_events, compute_course_progress, load_events, EventResult, EventTarget, LearningEvent};

    fn temp_dir(name: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_profiles_test_{}_{}_{}_{}",
            name,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn migrates_legacy_single_user_state_into_default_profile_without_data_loss() {
        let root = temp_dir("legacy_mig");
        let fallback = root.join("fallback");
        fs::create_dir_all(root.join("state")).unwrap();
        fs::create_dir_all(root.join("courses")).unwrap();

        let legacy_events = "{\"id\":\"ev_legacy\",\"timestamp\":\"2026-12-10T10:00:00Z\",\"client\":\"desktop\",\"verb\":\"completed\",\"modality\":\"reading\",\"target\":{\"courseId\":\"german-a1\",\"lessonId\":\"01_M1/01_Intro\"},\"evaluations\":[],\"result\":{\"progress\":1.0}}\n";
        fs::write(root.join("state").join("events.jsonl"), legacy_events).unwrap();
        fs::write(
            root.join("state").join("identity.json"),
            r#"{"peerId":"anm_old","displayName":"Elaina","avatarEmoji":"🦊","shareStreaks":true,"createdAt":"2026-12-01T00:00:00Z","updatedAt":"2026-12-01T00:00:00Z"}"#,
        )
        .unwrap();
        fs::write(root.join("state").join("classifications.json"), r#"{"german-a1":{"system":"udc","code":"811.112.2","label":"German","relations":[]}}"#).unwrap();

        let snap = ensure_profiles_initialized(&root, "default", None, &fallback).unwrap();
        assert_eq!(snap.active_user_id, "default");
        assert_eq!(snap.active_user.display_name, "Elaina");
        assert_eq!(snap.active_user.avatar_emoji, "🦊");

        // Shared classifications remain at shared archive root; personal events moved safely
        assert!(root.join("state/classifications.json").exists());
        assert!(!root.join("state/events.jsonl").exists());
        assert!(root.join("users/default/state/events.jsonl").exists());
        let evs = load_events(Path::new(&snap.user_state_root)).unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].id, "ev_legacy");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn two_users_share_course_bank_with_isolated_progress_and_quiz_answers() {
        let root = temp_dir("multi_user");
        let fallback = root.join("fallback");
        let course_dir = root.join("courses").join("blender-101");
        fs::create_dir_all(&course_dir).unwrap();
        fs::write(
            course_dir.join("course.json"),
            r#"{"schemaVersion":1,"id":"blender-101","title":"Blender 101","modules":[]}"#,
        )
        .unwrap();

        let user1 = ensure_profiles_initialized(&root, "default", None, &fallback).unwrap();
        let user2 = create_user_profile(&root, "Alex", "🦉", None, &fallback).unwrap();
        assert_ne!(user1.user_state_root, user2.user_state_root);
        assert_eq!(user2.active_user_id, "alex");

        // Only Alex completes Lesson 1 and saves quiz answer "Bevel"
        append_events(
            Path::new(&user2.user_state_root),
            &[LearningEvent {
                id: "ev_alex".to_string(),
                timestamp: "2026-12-15T12:00:00Z".to_string(),
                client: "desktop".to_string(),
                verb: "completed".to_string(),
                modality: "reading".to_string(),
                target: EventTarget {
                    course_id: Some("blender-101".to_string()),
                    lesson_id: Some("01_M1/01_Intro".to_string()),
                    ..EventTarget::default()
                },
                evaluations: Vec::new(),
                result: EventResult {
                    progress: Some(1.0),
                    ..EventResult::default()
                },
                dedupe_key: None,
            }],
        )
        .unwrap();
        save_quiz_state(
            Path::new(&user2.user_state_root),
            "blender-101/01_M1/01_Intro/Quiz",
            serde_json::json!({ "q1": "Bevel" }),
            true,
        )
        .unwrap();

        // Both read the exact same shared course bank, while User 1 has 0 progress and no quiz answers
        let courses = crate::spec::scan_courses(&root).unwrap();
        assert_eq!(courses.len(), 1);
        let p1 = compute_course_progress(&load_events(Path::new(&user1.user_state_root)).unwrap(), "blender-101");
        let p2 = compute_course_progress(&load_events(Path::new(&user2.user_state_root)).unwrap(), "blender-101");
        assert!(p1.completed_lessons.is_empty());
        assert!(p2.completed_lessons.contains(&"01_M1/01_Intro".to_string()));
        assert!(load_saved_quiz_state(Path::new(&user1.user_state_root), "blender-101/01_M1/01_Intro/Quiz").is_none());
        let saved = load_saved_quiz_state(Path::new(&user2.user_state_root), "blender-101/01_M1/01_Intro/Quiz").unwrap();
        assert_eq!(saved.answers["q1"], "Bevel");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_path_traversal_user_ids() {
        assert!(sanitize_user_id("../etc").is_err());
        assert!(sanitize_user_id("foo/bar").is_err());
        assert!(sanitize_user_id("...").is_err());
        assert_eq!(sanitize_user_id("Elaina_01").unwrap(), "elaina_01");
    }

    #[test]
    fn custom_state_override_isolates_user_progress_from_shared_bank() {
        let root = temp_dir("homelab_override");
        let shared_nas = root.join("nas_courses");
        let private_local = root.join("my_private_state");
        let fallback = root.join("fallback");
        fs::create_dir_all(&shared_nas).unwrap();

        let snap = ensure_profiles_initialized(
            &shared_nas,
            "default",
            Some(private_local.to_str().unwrap()),
            &fallback,
        )
        .unwrap();
        assert!(snap.using_custom_state_folder);
        assert!(PathBuf::from(&snap.user_state_root).starts_with(&private_local));
        assert!(!shared_nas.join("users").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
