//! `anamnesis-core` — Shared, zero-UI Rust core for the Anamnesis ecosystem.
//!
//! Used by:
//!   1. `desktop/src-tauri` — Unified Tauri v2 Desktop & Mobile App
//!   2. Future `server/`    — Headless HexOS / TrueNAS Homelab Docker server
//!   3. Future Godot GDExtension — Native Meta Quest & Steam Frame VR builds
//!
//! All data stays 100% human-readable on disk (`SPEC.md` v1.1):
//!   <archive_root>/
//!   ├── courses/<course-slug>/course.json
//!   ├── world/loci/{characters,locations,story-beats}/*.md
//!   └── state/events.jsonl

pub mod analysis;
pub mod anki_apkg;
pub mod challenges;
pub mod classical_ml;
pub mod classification;
pub mod config;
pub mod content;
pub mod curriculum;
pub mod decks;
pub mod events;
pub mod expedition;
pub mod freenet;
pub mod fsrs;
pub mod import_bundle;
pub mod lang_pack;
pub mod local_import;
pub mod loci;
pub mod migrate;
pub mod network;
pub mod pdf;
pub mod perseus;
pub mod placement;
pub mod plugins;
pub mod practice;
pub mod profiles;
pub mod prosody;
pub mod situations;
pub mod social;
pub mod spec;
pub mod text_hygiene;
pub mod updater;
pub mod vtt;
pub mod worksheet;

use std::path::{Path, PathBuf};

/// Resolve the default Anamnesis archive root (`~/Downloads/Anamnesis`) so the
/// Desktop App automatically discovers courses & `state/events.jsonl` saved by
/// the Firefox extension with zero manual setup!
pub fn default_archive_root() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join("Downloads").join("Anamnesis");
    }
    PathBuf::from("Anamnesis")
}

/// Ensure the standard SPEC v1.1 root folders exist (`courses/`, `state/`, `quizzes/`, `decks/`).
pub fn ensure_archive_layout(archive_root: &Path) -> Result<(), String> {
    for sub in ["courses", "state", "quizzes", "decks"] {
        let dir = archive_root.join(sub);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Failed to create {}: {}", dir.display(), e))?;
    }
    Ok(())
}
