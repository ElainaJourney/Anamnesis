# Changelog

All notable changes to **Anamnesis** (Desktop & Core) and the **Anamnesis Archiver** browser extension are documented in this file.

## [1.1.0] - 2026-12-21

### Desktop & Core (`anamnesis-core` / `anamnesis-desktop`)
- **Anki `.apkg` / CrowdAnki Import:** Native `.apkg`, `.colpkg`, and CrowdAnki archive import with media extraction and classic image-occlusion support (`core/src/anki_apkg.rs`).
- **Zero-LLM Classical ML & Adaptive Learning:** Character n-gram matching, BKT/Elo skill tracking, auto-mined `.vtt` cloze drills, adaptive curriculum/journey view (`AdaptiveJourneyView.svelte`), placement testing (`PlacementTestModal.svelte`), UDC subject onboarding (`UdcSubjectOnboarding.svelte`), situational atlas, and interactive expeditions (`ExpeditionPlayer.svelte`).
- **Local Speech, Prosody & Audio:** Native microphone capture and OS system TTS fallback across macOS, Linux, and Windows (`native_audio.rs`), background media decoding with silence-aligned chunking (`media_worker.rs`), on-demand ONNX Runtime / Whisper / Piper / Kokoro management (`onnx_runtime.rs`), and interactive prosody training (`ProsodyLabView.svelte`, `core/src/prosody.rs`).
- **Tiered Local Library Analysis & Optional Local LLM:** Tier 1 deterministic indexing & overlap detection, Tier 2 hybrid local ONNX embeddings (`onnx_embed.rs`) with teacher-first clip search, and optional Tier 3 local `llama-server` sidecar (`llm_bridge.rs`) — strictly honoring `native = user > tier3 > tier2 > tier1` precedence.
- **Freenet Backbone & Smart Seed Bank:** Local commutative contract mirror (`anm.{feed,pack,profile,video,release}.v1`), managed Freenet sidecar with WebSocket flush and verified binary fetcher (`freenet_sidecar.rs`), and default Smart Seed Bank with hard data cap and last-seeder guard.
- **Signed Auto-Updater & First-Run Onboarding:** Freenet-first / GitHub Releases fallback update checker and downloader with SHA-256 and optional Ed25519 signature verification (`updater_service.rs`, `core/src/updater.rs`), plus first-run setup wizard (`OnboardingWizard.svelte`).
- **System Tray & Window Lifecycle Polish:** Native background tray icon keeps the `:47291` Companion Bridge, `iroh` P2P, and Freenet Seed Bank alive when closing the window; guards hide-to-tray behind tray availability (so desktops without a StatusNotifier/AppIndicator close cleanly), handles macOS dock reopen, and cleanly stops the local LLM sidecar on exit.
- **Smart Coach & Arcade:** Smart Coach dashboard (`SmartCoachView.svelte`), non-toxic learning arcade minigames (`ArcadeMinigames.svelte`), expanded dialogue beat sandbox, and improved 2D Loci Atlas.

### Browser Extensions (`v2.0.0`)
- **Cross-Browser MV3 Packaging:** Single `extension/` source builds both Firefox AMO (`anamnesis-firefox-extension-v2.0.0.zip`) and Chromium MV3 (`anamnesis-chromium-extension-v2.0.0.zip` for Chrome, Brave, Edge, and Opera) via `packaging/package_extension.py`.
- **Thinkific Reliability:** Improved audio lesson detection, retry/checkpoint download handling, markdown audio preservation, and quiz decoding.
- **Reviewer Demo Fixture:** Added static zero-login demo fixture and reviewer walkthrough under `docs/demo/`.
- **Manifest Metadata:** Updated `extension/manifest.json` description to reference `SPEC v1.1` (version remains `2.0.0`).

### *The World of Loci* (`loci-godot/` — Godot 4.8)
- Added NPC companions and dialogue UI (`npc_companion.gd`, `npc_dialogue_ui.gd`), desk robot companion (`desk_robot.gd`), interactive arcade cabinets and overlay UI (`arcade_cabinet.gd`, `arcade_overlay_ui.gd`), and expanded Heart Library, avatar rig, and Companion Bridge SDK parity (`sdk/godot/anamnesis_sdk.gd`).

### Packaging & CI
- Updated `.github/workflows/release.yml` to build and attach both Firefox and Chromium extension ZIPs and generate `latest.json` (with optional Ed25519 signing via `ANAMNESIS_RELEASE_SIGNING_KEY_HEX` / `ANAMNESIS_RELEASE_PUBKEY_HEX`).
- Added `--talk-name=org.kde.StatusNotifierWatcher` to `packaging/flatpak/org.anamnesis.desktop.yml` for Linux/SteamOS tray support.
- Updated `packaging/flatpak/org.anamnesis.desktop.metainfo.xml` release entry for `1.1.0` (`2026-12-21`) with summary notes and aligned `desktop/package-lock.json` root version to `1.1.0`.

## [1.0.1] - 2026-12-15
- Allowed moved archive asset protocol scope dynamically on desktop.
- Added Thinkific course audio file download support.
- Aligned versions across `core`, `desktop`, and Flatpak metainfo.

## [1.0.0] - 2026-12-15
- Initial public release: Tauri v2 + Svelte 5 desktop player, `anamnesis-core` Rust engine, P2P subject/course chats via `iroh`, Big Screen controller mode, Linux Flatpak / macOS `.dmg` / Windows installers, Firefox MV3 archiver extension, and Godot 4.8 *World of Loci* early preview.
