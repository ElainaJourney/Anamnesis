# Project Context & Agent Instructions (`GEMINI.md`)

## 1. Project Vision & Ethos
We are building an open-source, offline-first **"Jellyfin for Learning"** ecosystem—a unified, ability-aware learning platform that archives purchased and free courses (e.g., Thinkific, Udemy, Google Forms, Khan Academy, Crash Course) onto local storage (laptop or HexOS/TrueNAS homelab) and unifies progress across tools and devices.

### Non-Negotiable Principles
* **Human-First Ethos (Strict AI Boundary):** Zero AI-generated art, music, or course content. Leave creativity to humans. AI is strictly limited to:
  1. Writing code for this project.
  2. Opt-in, local-first language conversation practice.
  3. Optional, local-first diagnostic feedback on student responses.
* **Zero CLI for End Users:** The final user experience must be dead simple for non-technical learners (GUI installers, one-click browser handoff, no terminal commands required).
* **Filesystem-as-Database:** Course folders on disk must remain 100% human-readable and usable even if the player app disappears.
* **Content vs. State Separation:** Course folders are read-only content. Progress, streaks, and FSRS spaced-repetition states live in a separate append-only `LearningEvent` log (`events.jsonl`).
* **Anti-Fragmentation:** Every course, quiz, flashcard, and external tool (FreeCAD, Blender, music trainers, VR/AR spatial memory palaces) reads/writes to the same concept graph and event log.
* **Progressive Decentralization & Pluggable Transport:** Keep all data payloads transport-agnostic (`events.jsonl`, content-addressed JSON/Markdown) so users can scale seamlessly without terminal setup or exposed raw hashes/keys:
  * **Level 0 — Local & Solo:** Offline disk/IndexedDB usage with zero network setup.
  * **Level 1 — Personal P2P:** Direct peer-to-peer sync across a user's own devices (e.g., QR pairing, local/Tailscale/HexOS).
  * **Level 2 — Freenet (One-Click Community):** Bundled/managed Freenet sidecar for decentralized sharing of *Loci* World Packs, co-op study parties, and community exchanges.
  * **Level 3 — Reticulum (Off-Grid / Resilient Mode):** Optional Reticulum/LXMF transport adapter for syncing lightweight payloads (text lessons, flashcards, quizzes, streaks, and *Loci* unlocks) over local mesh, community hubs, or LoRa links. Real-time voice/VR hangouts use direct P2P (such as WebRTC) with Freenet used for discovery/state rather than high-latency streaming.

---

## 2. Current Project State
* **Specification:** `SPEC.md` (`Open Learning Archive Specification v1.0`) is locked.
* **World Vault (`world/loci/`):** Obsidian-based Markdown + YAML frontmatter world-building layout (`_templates/`, `inbox/`, `locations/`, `characters/`, `story-beats/`, `assets/`) to power *Loci* lore, spatial anchors, and co-op/narrative progression.
* **Firefox Extension (`v1.3.0`):**
  * **Gecko ID:** `{1f57706f-8a1e-4dea-b026-f9e2b13c0782}` (`strict_min_version: 140.0`, `data_collection_permissions: ["none"]`).
  * **Capabilities:**
    * Scrapes Google Forms `viewscore` pages into standalone, interactive offline `.html` files (dark/light mode, print CSS, shuffle, retry missed, show/hide answers, and built-in **JSON**, **Markdown**, and **Anki CSV** exports).
    * Embeds images as Base64 data URIs (including standalone image blocks without `[role="heading"]`).
    * Supports Multiple Choice, Checkboxes, Dropdowns, Short Answer, Multiple Choice Grids, Checkbox Grids, and Read-Only Context Cards / Reading Passages.
    * Multi-language label detection (EN, DE, ES, FR, PT, IT, NL).
    * Pre-submit multi-page caching on `viewform`, ungraded fallback on `formResponse`, and smart cache merging on `viewscore` (restores clean Dropdown options and images).
    * Stores decoupled `schemaVersion: 1` JSON inside `<script id="quiz-data" type="application/json">`.

---

## 3. Roadmap & Active Priorities
1. **Current Focus — Thinkific + Google Forms Archiver (Extension v2.0):**
   * Refactor extension into a modular adapter architecture (`adapters/google-forms.js`, `adapters/thinkific.js`, shared `exporter.js`).
   * Use `activeTab` toolbar popup for custom-domain Thinkific sites (avoiding invasive `*://*/*` permissions for AMO compliance).
   * Scrape Thinkific syllabus into `course.json`, lesson text into `.md`, PDFs, and sniff `.mp4`/`.m3u8`/`.vtt` streams.
   * Bridge Thinkific lessons that link to external Google Forms (auto-mapping `Google Form URL -> Lesson Slot`, with optional background auto-fetch or safe zero-click auto-capture).
2. **Next Milestone — Client-First MVP Player (Web / PWA):**
   * Udemy/Thinkific-style dark-mode player that opens local `/courses` folders directly in the browser (no server required while away from homelab).
   * Plays videos with resume tracking, renders `.md`/`.pdf`, runs `.quiz.json`, and logs `LearningEvent`s to `IndexedDB` with `events.jsonl` export/import.
3. **Future Phases:**
   * Companion Desktop App (**Tauri** bundling `yt-dlp`/`ffmpeg` and optional Freenet/Reticulum sidecars behind simple toggles + QR/invite UX) + **HexOS/TrueNAS Docker container** (headless API + SQLite).
   * Built-in **FSRS** spaced-repetition deck runner (`.apkg` + quiz-to-card import) and unified retroactive streaks.
   * Multi-surface clients: Mobile PWA (offline IndexedDB queue syncing P2P/over Tailscale), TV, and **VR/AR spatial flashcards** (Noun Town-style memory palaces inside *Loci*).
   * Tiered local concept/response analysis (Tier 1 deterministic -> Tier 2 tiny local embeddings -> Tier 3 opt-in local LLM).

---

## 4. Coding & Architecture Guidelines
* Always conform to `SPEC.md` when generating or modifying manifests, quizzes, or events.
* Keep transport layers decoupled from data schemas and event logs so Level 0–3 transports can be swapped without schema migrations.
* Keep the public AMO Firefox extension strictly DRM-free; flag Widevine streams as `"status": "drm-protected"` while archiving all surrounding text, transcripts, PDFs, and quizzes.
* Avoid template-literal newline-escaping bugs when generating standalone HTML strings in JS (prefer array `.join('\n')` and `String.fromCharCode(10)` inside embedded scripts).
