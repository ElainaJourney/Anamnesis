# CURRENT_ARCHITECTURE.md — Component Map

One-page map of how the pieces fit. Read this before touching code. The normative
schemas live in [`SPEC.md`](./SPEC.md); the vision and rationale live in [`VISION.md`](./VISION.md).

> Status legend: **Implemented** = present and wired in this checkout (not a claim of production-readiness). **Data** = a data artifact, not executable code. **UNVERIFIED** = could not confirm from the provided files.

> **Tier precedence (library analysis):** every generated record carries `origin`;
> **`native` = `user` > `tier3` > `tier2` > `tier1`** — a lower tier never overwrites a higher one.
> `origin_rank` in `core/src/analysis.rs` is the single precedence table. Read
> [`docs/ANALYSIS_TIERS.md`](./docs/ANALYSIS_TIERS.md) before touching that code or data.

---

## Component Table

| Component | Responsibility | Entry point | Reads | Writes | Status |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`core/`** (`anamnesis-core`) | Platform-independent domain logic: SPEC v1.1 parsing, Content Model v2 (`Scene::Beat` / `BeatAnchor`) & `ImportBundle`, Tier 1 library analysis, PDF/worksheet/VTT extraction, language packs, `practice` indexing/voice/bridge contracts, `events.jsonl` streaks, FSRS, UDC, *Loci* vault & Obsidian beat parser, migration, network, social, plugins, profiles, config. `core/src/lib.rs::pub mod` (14–33) | `core/src/lib.rs` (crate root) | `courses/*/course.json`, `lesson.md`, `*.quiz.json` (`spec.rs::list_course_summaries`/`load_course`); `world/loci/**/*.md` (`loci.rs`); `state/events.jsonl` (`events.rs::load_events`); `state/identity.json`/`friends.json`/`cheers.jsonl`/`posts.jsonl`/`network.json` (`social.rs`, `network.rs`); `decks/*.deck.json` (`decks.rs`); `plugins/*/plugin.json` (`plugins.rs`); `users/<id>/state/creator-signals.jsonl` (`practice.rs`) | `state/events.jsonl` (`events.rs::append_events`); `state/library-analysis.json`, `state/analysis-text-cache.json`, `state/library-map.md` (`analysis.rs`); `users/<id>/state/creator-signals.jsonl` (`practice.rs`); `courses/*` via `ImportBundle::write_archive`; `config.json` (`config.rs::save_config`); `decks/*.deck.json`; `state/identity.json`/friends/cheers/posts; archive copy during migration (`migrate.rs`) | Implemented (library, no UI) |
| **`desktop/src-tauri/`** (`anamnesis-desktop`) | Thin Tauri v2 shell: exposes `core` as `#[tauri::command]`s, hosts the loopback Companion Bridge, runs the `iroh` P2P handle. | `src/main.rs::main` → `lib.rs::run` (982) → `bridge_server::start_bridge_server` (91) | Everything via `anamnesis-core` (command layer in `lib.rs`); bridge reads events/courses/loci/plugins (`bridge_server.rs`) | `state/events.jsonl` via `record_event`→`append_events` (`lib.rs::record_event`); `config.json`; plugin install/uninstall; migration; posts/cheers | Implemented |
| **`desktop/src/`** (Svelte 5 UI) | Dark-mode course player, FSRS Practice, *Loci* world view, Sync, self-healing `<ActionableError>` banners, gamepad. | `desktop/index.html` → `src/main.js::mount` → `App.svelte` | via `src/lib/api.js::invoke` (Tauri IPC) and `toMediaUrl`/`convertFileSrc` for asset URLs | via `invoke` commands (`record_event`, `update_user_preferences`, `set_archive_root`, `save_quiz_answers`, …) | Implemented |
| **`extension/`** (Firefox MV3) | Archiver for Thinkific + Google Forms: scrape, IndexedDB archive, `.zip`/standalone `.quiz.html` export, video download queue, Desktop sync. | `manifest.json` `background.scripts` → `background.js`; `content_scripts` → `adapters/google-forms.js`; popup + sidebar | Page DOM (content scripts); IndexedDB (`background.js::openDb`, stores `courses`/`files`/`events`); bridge (`lib/desktop-bridge.js`) | IndexedDB; `browser.downloads` to `<archiveFolder>/courses/…` (`background.js::writeFileToArchiveDisk`); `state/events.extension.jsonl` outbox (`background.js::writeEventsJsonlToArchiveDisk`); events via bridge `pushEvents`→`/api/v1/events` | Implemented (`v2.0.0`) |
| **`loci-godot/`** (Godot 4.8) | 3D *World of Loci* client: Heart Library, mega-hex terrain, UDC wings, avatar/wardrobe, flashcard totems, holo-tablet. | `project.godot` `run/main_scene`=`scenes/heart_library.tscn`; autoload `Anamnesis`=`scripts/anamnesis_sdk.gd` | Bridge (`anamnesis_sdk.gd::fetch_summary`/`fetch_loci_world`/`fetch_study_data`); `.glb` assets (`asset_loader.gd`); local avatar recipe (`heart_library.gd:185`) | POSTs events/posts/cheers to bridge (`anamnesis_sdk.gd::record_learning_event`/`create_social_post`/`send_cheer`) — does **not** write `events.jsonl` directly | Implemented (early preview) |
| **`sdk/godot/anamnesis_sdk.gd`** (Godot SDK) | Drop-in Godot 4 HTTP client to the Companion Bridge, for any Godot project (incl. future Quest/Steam Frame). | Register as Autoload `Anamnesis`; `class_name AnamnesisSDK extends Node` (`sdk/godot/anamnesis_sdk.gd:29`) | Bridge endpoints (`fetch_summary`, `fetch_loci_world`, `fetch_study_data`, `fetch_plugins`) | Bridge POSTs (`record_learning_event`, `create_social_post`, `send_cheer`) | Implemented |
| **`world/loci/`** (Obsidian vault) | Canonical human-authored lore, biome/art direction, templates. Not code. | `world/loci/00_Vault_Home.md` | — (read by `core::loci.rs`) | — | Data (CC-BY-SA) |

**Support (not in the table above):** `tests/verify.py` (extension + spec checks, `VISION.md:116`), `packaging/` (Flatpak + `package_extension.py`), `sdk/` (client SDK helpers). `desktop/src-tauri/src/p2p_iroh.rs` is the `iroh` P2P handle, started in `lib.rs::run` (1020); its internals were not inspected beyond that usage (UNVERIFIED).

> UNVERIFIED: `sdk/godot/anamnesis_sdk.gd` and `loci-godot/scripts/anamnesis_sdk.gd` have identical headers (`class_name AnamnesisSDK extends Node`) but were not byte-diffed for full equality.

---

## Shared Data Artifacts

| Artifact | Writers | Readers | Notes |
| :--- | :--- | :--- | :--- |
| `users/<id>/state/events.jsonl` (canonical) | Desktop via `core::events::append_events` (`record_event`, bridge `/api/v1/events`) | `core::events::load_events` (streaks/progress); extension + Godot via bridge | Single writer (desktop). Append-only JSONL (SPEC §3C). |
| `state/events.extension.jsonl` (extension outbox) | Firefox extension (`background.js::writeEventsJsonlToArchiveDisk`) | Desktop `core::migrate::fold_extension_events_outbox` (folds + deletes) | Extension-owned; rewritten from IndexedDB; never the canonical log. |
| `courses/<slug>/` | Extension (writes downloaded files into it) | `core::spec.rs` (read-only per header) | Content vs state split (VISION §2). |
| `world/loci/**/*.md` | Humans (lore contributors) | `core::loci.rs` | Read-only; zero app writes. |
| `config.json` | `core::config.rs::save_config` | `core::config.rs::load_config` | OS app-config dir, not the archive (config.rs:95). |
| `state/library-analysis.json` | `core::analysis::refresh_library_analysis` (Tauri `refresh_library_analysis`) | `get_library_analysis`; future analysis tiers | Tier 1 derived data + `origin` provenance (schema v3) + `termDf` + `candidatePairs`. Precedence: `docs/ANALYSIS_TIERS.md`. |
| `state/analysis-text-cache.json` | `core::analysis::refresh_library_analysis` | Tier 2 (via `core::analysis::load_text_cache`) | Per-lesson cleaned text + SHA-256 `contentHash`; per book page text. Tier 1 → Tier 2 handoff. |
| `state/library-map.md` | `core::analysis::refresh_library_analysis` | humans | Generated readable summary; overwritten every refresh. |
| `users/<id>/state/creator-signals.jsonl` | `core::practice::append_creator_signal` | `core::practice::load_creator_signals` | Local-first lore/course gap inbox (`shareApproved: false` by default). See `docs/PRACTICE_AND_INDEXING.md`. |
| `users/<id>/state/freenet/` | `core::freenet` / `desktop/src-tauri/src/freenet_sidecar.rs` | `SyncView.svelte` / Freenet node / `updater_service.rs` | Default Level 2 commutative contract mirror (`contracts/`), `outbox.jsonl`, and Dynamic Smart Seed Bank (`seed-bank.json`: 1 GB / Unlimited default, hard data cap, active on-device exemption, last-seeder guard). |

---

## Dependency-Direction Rules

1. **`core/` is a leaf.** It has no dependency on any app. Its external crates are `serde`, `serde_json`, `chrono`, `pdf-extract`, and `regex` (`core/Cargo.toml`). Direction: apps → core only, never core → app.

2. **Only `desktop/src-tauri` links `anamnesis-core`.** Declared in `desktop/src-tauri/Cargo.toml:16`. The Svelte UI (`desktop/src`) and the Companion Bridge (`bridge_server.rs`) both sit *above* that Rust boundary.

3. **Clients never import/link server code.** The Firefox extension (JS) and Godot client (GDScript) reach the desktop only over HTTP at `127.0.0.1:47291` (`extension/lib/desktop-bridge.js`; `loci-godot/scripts/anamnesis_sdk.gd`). The Svelte UI reaches `core` via Tauri `invoke` (`desktop/src/lib/api.js:8`) and falls back to the same HTTP bridge in a plain browser (`api.js:4–7`). No JS/GDScript code compiles or imports the Rust crate.

4. **One process owns the canonical `events.jsonl`; the extension owns a separate outbox.** The desktop's `core::events::append_events` is the only writer of the canonical log, which lives at `users/<id>/state/events.jsonl` after profile migration (`core/src/profiles.rs::ensure_profiles_initialized`). The Firefox extension writes only its own `state/events.extension.jsonl` outbox (`background.js::writeEventsJsonlToArchiveDisk`) and pushes live events over `/api/v1/events`. The desktop folds the outbox into the canonical log via `core::migrate::fold_extension_events_outbox` (idempotent append + delete). Godot never writes a log file directly — it POSTs to `/api/v1/events` (`anamnesis_sdk.gd::record_learning_event`).

5. **Content and lore are read-only; state is writable.** Course folders are "strictly read-only" (`core/src/spec.rs:4`) and the *Loci* vault is read-only (`core/src/loci.rs`). Mutable state lives under `state/`, `decks/`, `plugins/`, `projects/`, `users/` (migrated subdirs, `core/src/migrate.rs::ARCHIVE_SUBDIRS`).

6. **Analysis tiers are ordered and provenance is never dropped.** `native` = `user` > `tier3` > `tier2` > `tier1`; a producer may only replace a record of equal or lower rank. A user edit of a `native` record warns first. See [`docs/ANALYSIS_TIERS.md`](./docs/ANALYSIS_TIERS.md) and `core/src/analysis.rs::origin_rank`.
