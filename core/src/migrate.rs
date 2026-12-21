//! `migrate.rs` — Verified Archive Library Migration, Downloads Relay & Self-Healing Health.
//!
//! Lets learners safely move their entire `<archiveRoot>` (`courses/`, `state/`, `decks/`,
//! `plugins/`, `projects/`, `world/`) to an external SSD, Documents folder, or NAS mount:
//!   1. Inspects source size & checks path safety (never copying a folder into itself).
//!   2. Copies every file across filesystems and verifies 100% file counts & byte sizes.
//!   3. Leaves a `.anamnesis-moved.json` breadcrumb in the old folder.
//!   4. Bridges Firefox's `~/Downloads` WebExtension sandbox by auto-sweeping newly
//!      downloaded course files & `state/events.jsonl` from `~/Downloads/Anamnesis` into
//!      the active migrated `archive_root`.
//!   5. Diagnoses and offers 1-click fixes for common archive error states.

use crate::events::{append_events, load_events, now_iso, parse_jsonl};
use crate::{default_archive_root, ensure_archive_layout};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const ARCHIVE_SUBDIRS: &[&str] = &["courses", "state", "users", "decks", "plugins", "projects", "world"];
pub const MOVED_POINTER_FILE: &str = ".anamnesis-moved.json";
const MIN_VALID_VIDEO_BYTES: u64 = 100 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MovedPointer {
    pub moved_to: String,
    pub moved_at: String,
    pub copied_files: usize,
    pub copied_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPlan {
    pub source_root: String,
    pub destination_root: String,
    pub total_files: usize,
    pub total_bytes: u64,
    pub courses_count: usize,
    pub destination_has_existing_data: bool,
    pub requires_downloads_relay: bool,
    pub downloads_staging_root: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub source_root: String,
    pub destination_root: String,
    pub copied_files: usize,
    pub copied_bytes: u64,
    pub verified: bool,
    pub deleted_source: bool,
    pub requires_downloads_relay: bool,
    pub downloads_staging_root: String,
    pub migrated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxSweepReport {
    pub staging_root: String,
    pub archive_root: String,
    pub moved_files: usize,
    pub moved_bytes: u64,
    pub merged_events: usize,
    pub skipped_incomplete: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthIssue {
    pub id: String,
    pub code: String,
    pub severity: String, // "error" | "warning" | "info"
    pub title: String,
    pub explanation: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_fix_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_fix_label: Option<String>,
    pub technical_detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveHealthReport {
    pub healthy: bool,
    pub archive_root: String,
    pub uses_downloads_relay: bool,
    pub downloads_staging_root: String,
    pub pending_inbox_files: usize,
    pub part_files_count: usize,
    pub issues: Vec<HealthIssue>,
}

pub fn resolve_downloads_staging_root(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        default_archive_root()
    } else {
        PathBuf::from(trimmed)
    }
}

/// Normalize a path lexically without requiring it to exist on disk.
fn normalize_lexical(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else if let Ok(cwd) = std::env::current_dir() {
        cwd.join(path)
    } else {
        path.to_path_buf()
    };

    let mut stack: Vec<Component<'_>> = Vec::new();
    for comp in abs.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(stack.last(), Some(Component::Normal(_))) {
                    stack.pop();
                } else if !matches!(stack.last(), Some(Component::RootDir | Component::Prefix(_))) {
                    stack.push(comp);
                }
            }
            _ => stack.push(comp),
        }
    }
    stack.iter().collect()
}

fn normalized_or_canonical(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let lex = normalize_lexical(path);
    // Walk up until we find an existing ancestor to canonicalize (handles macOS `/var` -> `/private/var` etc.)
    let mut suffix: Vec<std::ffi::OsString> = Vec::new();
    let mut cursor = lex.as_path();
    while !cursor.exists() {
        let Some(name) = cursor.file_name() else {
            break;
        };
        suffix.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        cursor = parent;
    }
    let mut base = if cursor.exists() {
        fs::canonicalize(cursor).unwrap_or_else(|_| cursor.to_path_buf())
    } else {
        cursor.to_path_buf()
    };
    for part in suffix.into_iter().rev() {
        base.push(part);
    }
    base
}

/// Returns `true` when the active archive root lives outside Firefox's default
/// Downloads staging folder, meaning Desktop should relay newly downloaded files.
pub fn archive_uses_downloads_relay(archive_root: &Path, staging_root: &Path) -> bool {
    let a = normalized_or_canonical(archive_root);
    let s = normalized_or_canonical(staging_root);
    a != s
}

fn should_skip_transfer_entry(name: &str) -> bool {
    name.starts_with("._") || name == ".DS_Store" || name == MOVED_POINTER_FILE || name == "Thumbs.db"
}

fn collect_files_recursive(dir: &Path, base: &Path, out: &mut Vec<(PathBuf, u64)>) -> Result<(), String> {
    if !dir.exists() {
        return Ok(());
    }
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("Failed to read directory {}: {}", dir.display(), e))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if should_skip_transfer_entry(&name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            collect_files_recursive(&path, base, out)?;
        } else if meta.is_file() {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| format!("Path prefix error: {}", e))?;
            out.push((rel.to_path_buf(), meta.len()));
        }
    }
    Ok(())
}

fn validate_migration_paths(source: &Path, destination: &Path) -> Result<(PathBuf, PathBuf), String> {
    if source.as_os_str().is_empty() || destination.as_os_str().is_empty() {
        return Err("Both the current library folder and the destination folder must be specified.".to_string());
    }
    let src_norm = normalized_or_canonical(source);
    let dst_norm = normalized_or_canonical(destination);
    if src_norm == dst_norm {
        return Err("The destination folder is already your current Anamnesis library folder.".to_string());
    }
    if dst_norm.starts_with(&src_norm) {
        return Err(
            "Destination folder cannot be inside the current library folder (this would create an infinite copy loop)."
                .to_string(),
        );
    }
    if src_norm.starts_with(&dst_norm) {
        return Err(
            "Current library folder cannot sit inside the chosen destination folder. Please choose a separate folder."
                .to_string(),
        );
    }
    Ok((src_norm, dst_norm))
}

fn count_courses(root: &Path) -> usize {
    let courses_dir = root.join("courses");
    let Ok(entries) = fs::read_dir(&courses_dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.path().is_dir() && e.path().join("course.json").exists())
        .count()
}

pub fn inspect_migration_plan(
    source: &Path,
    destination: &Path,
    configured_staging: &str,
) -> Result<MigrationPlan, String> {
    let (src_norm, dst_norm) = validate_migration_paths(source, destination)?;
    let staging = resolve_downloads_staging_root(configured_staging);
    let requires_relay = archive_uses_downloads_relay(&dst_norm, &staging);

    let mut files = Vec::new();
    for sub in ARCHIVE_SUBDIRS {
        collect_files_recursive(&src_norm.join(sub), &src_norm, &mut files)?;
    }
    let total_files = files.len();
    let total_bytes: u64 = files.iter().map(|(_, size)| *size).sum();
    let courses_count = count_courses(&src_norm);

    let destination_has_existing_data = dst_norm.join("courses").exists()
        && count_courses(&dst_norm) > 0
        || dst_norm.join("state").join("events.jsonl").exists();

    let mut warnings = Vec::new();
    if destination_has_existing_data {
        warnings.push(
            "The destination folder already contains existing Anamnesis data; matching files will be updated safely in place."
                .to_string(),
        );
    }
    if requires_relay {
        warnings.push(format!(
            "Firefox saves new downloads inside {}, so Anamnesis Desktop will automatically sweep new downloads into your migrated library.",
            staging.display()
        ));
    }

    Ok(MigrationPlan {
        source_root: src_norm.to_string_lossy().to_string(),
        destination_root: dst_norm.to_string_lossy().to_string(),
        total_files,
        total_bytes,
        courses_count,
        destination_has_existing_data,
        requires_downloads_relay: requires_relay,
        downloads_staging_root: staging.to_string_lossy().to_string(),
        warnings,
    })
}

pub fn migrate_archive(
    source: &Path,
    destination: &Path,
    configured_staging: &str,
    delete_source_after_verify: bool,
) -> Result<MigrationReport, String> {
    let (src_norm, dst_norm) = validate_migration_paths(source, destination)?;
    let staging = resolve_downloads_staging_root(configured_staging);
    let requires_relay = archive_uses_downloads_relay(&dst_norm, &staging);

    ensure_archive_layout(&dst_norm)?;

    let mut files = Vec::new();
    for sub in ARCHIVE_SUBDIRS {
        collect_files_recursive(&src_norm.join(sub), &src_norm, &mut files)?;
    }

    let expected_files = files.len();
    let expected_bytes: u64 = files.iter().map(|(_, len)| *len).sum();

    for (rel, _) in &files {
        let src_file = src_norm.join(rel);
        let dst_file = dst_norm.join(rel);
        if let Some(parent) = dst_file.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "Could not create folder {} during migration: {}",
                    parent.display(),
                    e
                )
            })?;
        }
        fs::copy(&src_file, &dst_file).map_err(|e| {
            format!(
                "Could not copy {} to {}: {}",
                src_file.display(),
                dst_file.display(),
                e
            )
        })?;
    }

    // Strict post-copy byte-for-byte metadata verification before any pointer/cleanup writes
    let mut verified_files = 0usize;
    let mut verified_bytes = 0u64;
    for (rel, expected_len) in &files {
        let dst_file = dst_norm.join(rel);
        let meta = fs::metadata(&dst_file).map_err(|e| {
            format!(
                "Migration verification failed — {} missing at destination: {}",
                dst_file.display(),
                e
            )
        })?;
        if meta.len() != *expected_len {
            return Err(format!(
                "Migration verification failed — {} size mismatch ({} bytes vs expected {} bytes). Original files were left untouched.",
                dst_file.display(),
                meta.len(),
                expected_len
            ));
        }
        verified_files += 1;
        verified_bytes += meta.len();
    }

    if verified_files != expected_files || verified_bytes != expected_bytes {
        return Err(format!(
            "Migration verification count mismatch ({}/{} files, {}/{} bytes). Original files were left untouched.",
            verified_files, expected_files, verified_bytes, expected_bytes
        ));
    }

    let migrated_at = now_iso();
    let pointer = MovedPointer {
        moved_to: dst_norm.to_string_lossy().to_string(),
        moved_at: migrated_at.clone(),
        copied_files: verified_files,
        copied_bytes: verified_bytes,
    };
    if src_norm.exists() {
        let pointer_json = serde_json::to_string_pretty(&pointer)
            .map_err(|e| format!("Failed to serialize moved pointer: {}", e))?;
        let _ = fs::write(src_norm.join(MOVED_POINTER_FILE), pointer_json);
    }

    let mut deleted_source = false;
    if delete_source_after_verify {
        let mut all_removed = true;
        for sub in ARCHIVE_SUBDIRS {
            let sub_dir = src_norm.join(sub);
            if sub_dir.exists() && fs::remove_dir_all(&sub_dir).is_err() {
                all_removed = false;
            }
        }
        deleted_source = all_removed;
    }

    Ok(MigrationReport {
        source_root: src_norm.to_string_lossy().to_string(),
        destination_root: dst_norm.to_string_lossy().to_string(),
        copied_files: verified_files,
        copied_bytes: verified_bytes,
        verified: true,
        deleted_source,
        requires_downloads_relay: requires_relay,
        downloads_staging_root: staging.to_string_lossy().to_string(),
        migrated_at,
    })
}

fn is_incomplete_download_file(path: &Path, size: u64) -> bool {
    let lower = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower.ends_with(".part") || lower.ends_with(".crdownload") || lower.ends_with(".tmp") {
        return true;
    }
    if (lower.ends_with(".mp4") || lower.ends_with(".m4v") || lower.ends_with(".webm"))
        && size < MIN_VALID_VIDEO_BYTES
    {
        return true;
    }
    false
}

fn prune_empty_dirs(dir: &Path, stop_at: &Path) {
    if dir == stop_at || !dir.starts_with(stop_at) {
        return;
    }
    if let Ok(mut entries) = fs::read_dir(dir) {
        if entries.next().is_none() {
            let _ = fs::remove_dir(dir);
            if let Some(parent) = dir.parent() {
                prune_empty_dirs(parent, stop_at);
            }
        }
    }
}

/// Sweep completed files downloaded by Firefox into `staging_root` (`~/Downloads/Anamnesis`)
/// into the active shared `archive_root`, merging staged learning events into `user_state_root`.
pub fn sweep_downloads_inbox_for_user(
    staging_root: &Path,
    archive_root: &Path,
    user_state_root: &Path,
) -> Result<InboxSweepReport, String> {
    let s = normalized_or_canonical(staging_root);
    let a = normalized_or_canonical(archive_root);
    let u = normalized_or_canonical(user_state_root);

    let mut report = InboxSweepReport {
        staging_root: s.to_string_lossy().to_string(),
        archive_root: a.to_string_lossy().to_string(),
        moved_files: 0,
        moved_bytes: 0,
        merged_events: 0,
        skipped_incomplete: 0,
    };

    if !s.exists() {
        return Ok(report);
    }

    if s != a {
        let staged_courses = s.join("courses");
        if staged_courses.exists() {
            let mut files = Vec::new();
            collect_files_recursive(&staged_courses, &s, &mut files)?;
            for (rel, len) in files {
                let src_file = s.join(&rel);
                if is_incomplete_download_file(&src_file, len) {
                    report.skipped_incomplete += 1;
                    continue;
                }
                let dst_file = a.join(&rel);
                if let Some(parent) = dst_file.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
                }
                fs::copy(&src_file, &dst_file).map_err(|e| {
                    format!("Failed to move {} -> {}: {}", src_file.display(), dst_file.display(), e)
                })?;
                let meta = fs::metadata(&dst_file)
                    .map_err(|e| format!("Verification failed for {}: {}", dst_file.display(), e))?;
                if meta.len() != len {
                    return Err(format!(
                        "Size mismatch while relaying {} ({} vs {})",
                        dst_file.display(),
                        meta.len(),
                        len
                    ));
                }
                let _ = fs::remove_file(&src_file);
                if let Some(parent) = src_file.parent() {
                    prune_empty_dirs(parent, &staged_courses);
                }
                report.moved_files += 1;
                report.moved_bytes += len;
            }
        }
    }

    if s != u {
        let staged_events = s.join("state").join("events.jsonl");
        if staged_events.exists() {
            let events = load_events(&s)?;
            if !events.is_empty() {
                let accepted = append_events(&u, &events)?;
                report.merged_events = accepted.len();
            }
            let _ = fs::remove_file(&staged_events);
            prune_empty_dirs(&s.join("state"), &s);
        }
    }

    // Fold the Firefox extension's outbox into the active user's canonical events log
    // (works both when the archive is the Downloads folder itself and when it was migrated
    // elsewhere and the Downloads folder acts as a staging relay).
    report.merged_events += fold_extension_events_outbox(&s, &u)?;

    Ok(report)
}

/// Filename of the Firefox extension's outbox inside `<staging_root>/state/`.
///
/// The extension owns this file exclusively and rewrites it from its IndexedDB store
/// (a browser can only write whole files, never append), so it is safe for the extension
/// to replace it — no other process writes it.
pub const EXTENSION_EVENTS_OUTBOX: &str = "events.extension.jsonl";
const EXTENSION_EVENTS_FOLDING: &str = "events.extension.folding.jsonl";

fn fold_single_outbox_file(path: &Path, user_state_root: &Path) -> Result<usize, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    if raw.trim().is_empty() {
        let _ = fs::remove_file(path);
        return Ok(0);
    }
    let events = parse_jsonl(&raw);
    if events.is_empty() {
        return Err(format!(
            "Refusing to delete non-empty outbox {} that parsed 0 valid events.",
            path.display()
        ));
    }
    let accepted = append_events(user_state_root, &events)?;
    let _ = fs::remove_file(path);
    Ok(accepted.len())
}

/// Fold the Firefox extension's outbox into the active user's canonical `events.jsonl`.
///
/// When the Desktop App is offline, the extension writes its pending events to
/// `<staging_root>/state/events.extension.jsonl` (its own file, never the canonical log).
/// We atomically rename the outbox to a `.folding.jsonl` file *before* reading so a
/// concurrent Firefox write right after `read_to_string` is never deleted unread, append
/// idempotently (deduped by `id` and `dedupeKey`) into `<user_state_root>/state/events.jsonl`,
/// and remove the `.folding.jsonl` file only after `append_events` succeeds.
///
/// Returns the number of accepted IDs (0 when no outbox exists).
pub fn fold_extension_events_outbox(
    staging_root: &Path,
    user_state_root: &Path,
) -> Result<usize, String> {
    let state_dir = staging_root.join("state");
    let outbox = state_dir.join(EXTENSION_EVENTS_OUTBOX);
    let folding = state_dir.join(EXTENSION_EVENTS_FOLDING);

    let mut total_accepted = 0usize;

    // Recover any interrupted `.folding.jsonl` left over from a prior crash first.
    if folding.is_file() {
        total_accepted += fold_single_outbox_file(&folding, user_state_root)?;
    }

    if outbox.is_file() {
        let target = if fs::rename(&outbox, &folding).is_ok() {
            folding.as_path()
        } else {
            outbox.as_path()
        };
        total_accepted += fold_single_outbox_file(target, user_state_root)?;
    }

    if total_accepted > 0
        && normalized_or_canonical(staging_root) != normalized_or_canonical(user_state_root)
    {
        prune_empty_dirs(&state_dir, staging_root);
    }

    Ok(total_accepted)
}

/// Sweep completed files downloaded by Firefox into `staging_root` (`~/Downloads/Anamnesis`)
/// into the active migrated `archive_root`, leaving incomplete `.part` downloads in place.
pub fn sweep_downloads_inbox(staging_root: &Path, archive_root: &Path) -> Result<InboxSweepReport, String> {
    sweep_downloads_inbox_for_user(staging_root, archive_root, archive_root)
}

pub fn read_moved_pointer(dir: &Path) -> Option<MovedPointer> {
    let raw = fs::read_to_string(dir.join(MOVED_POINTER_FILE)).ok()?;
    serde_json::from_str::<MovedPointer>(&raw).ok()
}

fn count_part_files_in_dir(dir: &Path) -> usize {
    let mut count = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            count += count_part_files_in_dir(&path);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("part") {
                count += 1;
            }
        }
    }
    count
}

fn remove_part_files_in_dir(dir: &Path) -> usize {
    let mut removed = 0usize;
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            removed += remove_part_files_in_dir(&path);
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            if ext.eq_ignore_ascii_case("part") && fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

pub fn diagnose_archive_health(
    archive_root: &Path,
    previous_roots: &[String],
    configured_staging: &str,
) -> ArchiveHealthReport {
    let staging = resolve_downloads_staging_root(configured_staging);
    let uses_relay = archive_uses_downloads_relay(archive_root, &staging);
    let mut issues = Vec::new();
    let mut part_files_count = 0usize;
    let mut pending_inbox_files = 0usize;

    if !archive_root.exists() {
        let pointer = read_moved_pointer(archive_root).or_else(|| {
            previous_roots
                .iter()
                .find_map(|p| read_moved_pointer(Path::new(p)))
        });
        if let Some(ptr) = pointer.filter(|p| Path::new(&p.moved_to).exists()) {
            issues.push(HealthIssue {
                id: "archive_moved_pointer".to_string(),
                code: "archive_moved_pointer".to_string(),
                severity: "warning".to_string(),
                title: "Your Anamnesis library was moved to a new folder".to_string(),
                explanation: format!(
                    "This folder has a forwarding marker pointing to {}. Switch to the migrated folder in one click.",
                    ptr.moved_to
                ),
                auto_fix_id: Some("follow_moved_pointer".to_string()),
                auto_fix_label: Some("Switch to Migrated Library".to_string()),
                technical_detail: format!("archiveRoot={} movedTo={}", archive_root.display(), ptr.moved_to),
            });
        } else {
            issues.push(HealthIssue {
                id: "archive_missing".to_string(),
                code: "archive_missing".to_string(),
                severity: "error".to_string(),
                title: "Library folder is currently unreachable".to_string(),
                explanation: format!(
                    "Anamnesis could not find {}. If your library lives on an external drive or USB disk, reconnect it, or create a fresh folder layout here.",
                    archive_root.display()
                ),
                auto_fix_id: Some("ensure_layout".to_string()),
                auto_fix_label: Some("Initialize Library Folders Here".to_string()),
                technical_detail: format!("Missing archive_root path: {}", archive_root.display()),
            });
        }
    } else {
        if let Some(ptr) = read_moved_pointer(archive_root) {
            let target = PathBuf::from(&ptr.moved_to);
            if target.exists() && normalized_or_canonical(&target) != normalized_or_canonical(archive_root) {
                issues.push(HealthIssue {
                    id: "archive_moved_pointer".to_string(),
                    code: "archive_moved_pointer".to_string(),
                    severity: "warning".to_string(),
                    title: "This folder was previously migrated to another location".to_string(),
                    explanation: format!(
                        "A newer migrated library exists at {} (moved {}). Switch to it so you don't split your progress.",
                        ptr.moved_to, ptr.moved_at
                    ),
                    auto_fix_id: Some("follow_moved_pointer".to_string()),
                    auto_fix_label: Some("Open Migrated Library".to_string()),
                    technical_detail: format!("archiveRoot={} movedTo={}", archive_root.display(), ptr.moved_to),
                });
            }
        }

        part_files_count = count_part_files_in_dir(&archive_root.join("courses"));
        if part_files_count > 0 {
            issues.push(HealthIssue {
                id: "stale_part_files".to_string(),
                code: "stale_part_files".to_string(),
                severity: "warning".to_string(),
                title: format!("Found {} incomplete .part download file(s)", part_files_count),
                explanation: "An interrupted browser download left temporary .part files behind. Cleaning them lets Anamnesis and the Firefox extension re-download those lessons cleanly.".to_string(),
                auto_fix_id: Some("clean_part_files".to_string()),
                auto_fix_label: Some("Clean Incomplete .part Files".to_string()),
                technical_detail: format!("{} .part file(s) under {}", part_files_count, archive_root.join("courses").display()),
            });
        }

        if uses_relay && staging.join("courses").exists() {
            let mut staged = Vec::new();
            if collect_files_recursive(&staging.join("courses"), &staging, &mut staged).is_ok() {
                pending_inbox_files = staged
                    .into_iter()
                    .filter(|(rel, len)| !is_incomplete_download_file(rel, *len))
                    .count();
            }
        }
        let has_pending_outbox = staging.join("state").join(EXTENSION_EVENTS_OUTBOX).is_file()
            || staging.join("state").join(EXTENSION_EVENTS_FOLDING).is_file();
        if has_pending_outbox {
            pending_inbox_files += 1;
        }
        if pending_inbox_files > 0 {
            let (title, explanation, label) = if !uses_relay && has_pending_outbox {
                (
                    "Offline Firefox learning events ready to merge".to_string(),
                    "Firefox recorded new learning activity while the Desktop App was offline. Merge it into your profile in one click.".to_string(),
                    "Merge Offline Learning Events".to_string(),
                )
            } else {
                (
                    format!("{} newly downloaded file(s) waiting in Firefox Downloads", pending_inbox_files),
                    format!(
                        "Firefox saved new course files or learning events into {}. Move them into your library in one click.",
                        staging.display()
                    ),
                    "Move Downloaded Files Into Library".to_string(),
                )
            };
            issues.push(HealthIssue {
                id: "pending_downloads_inbox".to_string(),
                code: "pending_downloads_inbox".to_string(),
                severity: "info".to_string(),
                title,
                explanation,
                auto_fix_id: Some("sweep_downloads_inbox".to_string()),
                auto_fix_label: Some(label),
                technical_detail: format!("staging={} target={}", staging.display(), archive_root.display()),
            });
        }
    }

    ArchiveHealthReport {
        healthy: issues.is_empty(),
        archive_root: archive_root.to_string_lossy().to_string(),
        uses_downloads_relay: uses_relay,
        downloads_staging_root: staging.to_string_lossy().to_string(),
        pending_inbox_files,
        part_files_count,
        issues,
    }
}

pub fn repair_archive_issue(
    archive_root: &Path,
    configured_staging: &str,
    fix_id: &str,
) -> Result<String, String> {
    repair_archive_issue_for_user(archive_root, archive_root, configured_staging, fix_id)
}

pub fn repair_archive_issue_for_user(
    archive_root: &Path,
    user_state_root: &Path,
    configured_staging: &str,
    fix_id: &str,
) -> Result<String, String> {
    match fix_id {
        "clean_part_files" => {
            let removed = remove_part_files_in_dir(&archive_root.join("courses"));
            Ok(format!("Removed {} incomplete .part file(s).", removed))
        }
        "sweep_downloads_inbox" => {
            let staging = resolve_downloads_staging_root(configured_staging);
            let res = sweep_downloads_inbox_for_user(&staging, archive_root, user_state_root)?;
            Ok(format!(
                "Moved {} file(s) and merged {} learning event(s) into your library.",
                res.moved_files, res.merged_events
            ))
        }
        "ensure_layout" => {
            ensure_archive_layout(archive_root)?;
            Ok(format!("Initialized Anamnesis folders at {}.", archive_root.display()))
        }
        _ => Err(format!("Unknown auto-fix action '{}'.", fix_id)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "anamnesis_migrate_test_{}_{}_{}",
            name,
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn migrate_copies_verifies_writes_pointer_and_optionally_cleans_source() {
        let root = temp_dir("copy_verify");
        let src = root.join("Downloads").join("Anamnesis");
        let dst = root.join("SSD").join("Anamnesis");
        let lesson = src.join("courses").join("german-a1").join("01_M1").join("01_Intro");
        fs::create_dir_all(&lesson).unwrap();
        fs::create_dir_all(src.join("state")).unwrap();
        fs::write(
            src.join("courses").join("german-a1").join("course.json"),
            r#"{"schemaVersion":1,"id":"german-a1","title":"German A1","modules":[]}"#,
        )
        .unwrap();
        fs::write(lesson.join("lesson.md"), "# Hallo Welt").unwrap();
        fs::write(lesson.join("video.mp4"), vec![7u8; 120_000]).unwrap();
        fs::write(src.join("state").join("events.jsonl"), "{\"id\":\"ev1\"}\n").unwrap();

        let staging_str = src.to_string_lossy().to_string();
        let plan = inspect_migration_plan(&src, &dst, &staging_str).unwrap();
        assert_eq!(plan.courses_count, 1);
        assert_eq!(plan.total_files, 4);
        assert!(plan.requires_downloads_relay);

        let report = migrate_archive(&src, &dst, &staging_str, true).unwrap();
        assert!(report.verified);
        assert!(report.deleted_source);
        assert_eq!(report.copied_files, 4);
        assert!(dst.join("courses/german-a1/01_M1/01_Intro/video.mp4").exists());
        assert!(dst.join("state/events.jsonl").exists());
        assert!(src.join(MOVED_POINTER_FILE).exists());
        assert!(!src.join("courses").exists());

        let ptr = read_moved_pointer(&src).unwrap();
        assert_eq!(PathBuf::from(ptr.moved_to), normalized_or_canonical(&dst));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn migrate_rejects_destination_inside_source() {
        let root = temp_dir("nested_reject");
        let src = root.join("Anamnesis");
        let nested_dst = src.join("courses").join("sub");
        fs::create_dir_all(&src).unwrap();
        let err = inspect_migration_plan(&src, &nested_dst, "").unwrap_err();
        assert!(err.contains("inside"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn sweep_downloads_inbox_moves_completed_and_skips_part_and_stub_videos() {
        let root = temp_dir("inbox_sweep");
        let staging = root.join("Downloads").join("Anamnesis");
        let archive = root.join("Documents").join("Anamnesis");
        let staged_lesson = staging.join("courses").join("german-a1").join("01_M1");
        fs::create_dir_all(&staged_lesson).unwrap();
        fs::create_dir_all(&archive).unwrap();

        fs::write(staged_lesson.join("lesson.md"), "# Notes").unwrap();
        fs::write(staged_lesson.join("video.mp4"), vec![3u8; 130_000]).unwrap();
        fs::write(staged_lesson.join("pending.mp4.part"), vec![1u8; 512]).unwrap();
        fs::write(staged_lesson.join("tiny_stub.mp4"), vec![2u8; 1024]).unwrap();

        let report = sweep_downloads_inbox(&staging, &archive).unwrap();
        assert_eq!(report.moved_files, 2);
        assert_eq!(report.skipped_incomplete, 2);
        assert!(archive.join("courses/german-a1/01_M1/lesson.md").exists());
        assert!(archive.join("courses/german-a1/01_M1/video.mp4").exists());
        assert!(staged_lesson.join("pending.mp4.part").exists());
        assert!(staged_lesson.join("tiny_stub.mp4").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn fold_extension_events_outbox_merges_dedupes_and_removes() {
        let root = temp_dir("fold_outbox");
        let staging = root.join("Downloads").join("Anamnesis");
        let user = root.join("Documents").join("Anamnesis").join("users").join("default");
        fs::create_dir_all(staging.join("state")).unwrap();
        fs::create_dir_all(user.join("state")).unwrap();

        // Canonical log already has one desktop event.
        fs::write(
            user.join("state").join("events.jsonl"),
            "{\"id\":\"desktop-1\",\"timestamp\":\"2026-12-18T10:00:00Z\",\"client\":\"desktop\",\"verb\":\"completed\",\"modality\":\"reading\",\"target\":{},\"evaluations\":[],\"result\":{}}\n",
        )
        .unwrap();

        // Outbox has one brand-new extension event and one duplicate of the desktop event.
        fs::write(
            staging.join("state").join(EXTENSION_EVENTS_OUTBOX),
            "{\"id\":\"ext-1\",\"timestamp\":\"2026-12-18T11:00:00Z\",\"client\":\"firefox-extension\",\"verb\":\"watched\",\"modality\":\"reading\",\"target\":{},\"evaluations\":[],\"result\":{}}\n{\"id\":\"desktop-1\",\"timestamp\":\"2026-12-18T10:00:00Z\",\"client\":\"desktop\",\"verb\":\"completed\",\"modality\":\"reading\",\"target\":{},\"evaluations\":[],\"result\":{}}\n",
        )
        .unwrap();

        let accepted = fold_extension_events_outbox(&staging, &user).unwrap();
        assert_eq!(accepted, 2); // both IDs are ACKed even though the duplicate is skipped on disk
        assert!(!staging.join("state").join(EXTENSION_EVENTS_OUTBOX).exists());

        let events = load_events(&user).unwrap();
        assert_eq!(events.len(), 2); // desktop-1 + ext-1, duplicate deduped away

        // Also verify 1-click `repair_archive_issue_for_user` routes outbox events to `user`
        // (and never strand-writes them into `archive/state/events.jsonl`).
        let archive = root.join("Documents").join("Anamnesis");
        fs::create_dir_all(archive.join("courses")).unwrap();
        fs::create_dir_all(staging.join("state")).unwrap();
        fs::write(
            staging.join("state").join(EXTENSION_EVENTS_OUTBOX),
            "{\"id\":\"ext-2\",\"timestamp\":\"2026-12-18T12:00:00Z\",\"client\":\"firefox-extension\",\"verb\":\"completed\",\"modality\":\"reading\",\"target\":{},\"evaluations\":[],\"result\":{}}\n",
        )
        .unwrap();
        let msg = repair_archive_issue_for_user(
            &archive,
            &user,
            &staging.to_string_lossy(),
            "sweep_downloads_inbox",
        )
        .unwrap();
        assert!(msg.contains("merged 1 learning event(s)"), "msg was: {msg}");
        assert!(!archive.join("state").join("events.jsonl").exists());
        assert_eq!(load_events(&user).unwrap().len(), 3);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn diagnose_archive_health_detects_part_files_and_cleans_them() {
        let root = temp_dir("health");
        let archive = root.join("Anamnesis");
        let lesson = archive.join("courses").join("blender").join("01_M1");
        fs::create_dir_all(&lesson).unwrap();
        fs::write(lesson.join("clip.mp4.part"), b"partial").unwrap();

        let staging_str = archive.to_string_lossy().to_string();
        let health = diagnose_archive_health(&archive, &[], &staging_str);
        assert!(!health.healthy);
        assert_eq!(health.part_files_count, 1);
        assert!(health.issues.iter().any(|i| i.code == "stale_part_files"));

        let msg = repair_archive_issue(&archive, &staging_str, "clean_part_files").unwrap();
        assert!(msg.contains("1"));
        let health_after = diagnose_archive_health(&archive, &[], &staging_str);
        assert!(health_after.healthy);

        let _ = fs::remove_dir_all(&root);
    }
}
