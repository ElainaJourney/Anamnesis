# Anamnesis & The World of Loci — Vision, Architecture & Context

> This document serves two purposes: it is our human-facing north-star vision for **Anamnesis** and **The World of *Loci***, and the canonical context guide for AI coding assistants working in this repository. Normative schemas and wire formats live in [`SPEC.md`](./SPEC.md); art direction and biome rules live in [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md).

---

## 1. The Vision

***Learning as remembering. Knowledge as cartography.***

**Anamnesis** is an open-source, offline-first **"Jellyfin for Learning"** ecosystem paired with **The World of *Loci***—an open, decentralized, human-first learning and creation metaverse.

Three core ideas anchor the project's name and design:
* **Plato's *Anamnesis*** (*ἀνάμνησις*, "un-forgetting" / recollection): **learning as remembering**, reinforced through spaced repetition and lifelong personal archives.
* **Simonides of Ceos's *Method of Loci*** (recorded by Cicero): grounding knowledge inside memorable 3D places you can inhabit and revisit.
* **John Green's *Learning as Cartography*** (*"The Nerd's Guide to Learning Everything Online"*): every course you study, flashcard you master, and skill you practice maps new territory across the possibilities of your life.

Inside *Loci*, there is **never any fog**—unexplored tiles slowly fade into existence out of the cosmic nebula, descending from above and dropping gently into place as you approach mastery of the preceding concepts around your personal **Library of *Loci***. Personal homes drop into community Neighborhoods; sitting down in a home's Reading Nook transitions seamlessly into your private Library of *Loci*, while layered peer-to-peer networking lets friends visit each other's worlds, cross paths as **Digital Echoes**, or meet in shared Commons. Built to span your **watch, phone, AR glasses, computer, handheld, and full VR**—here **learning and creation *are* the play.**

We believe creative tools and educational archives belong to the public. The tools are free and interoperable; **what humans create and learn with them holds the value.**

---

## 2. Non-Negotiable Principles

* **Human-First Ethos (Strict AI Boundary):** Zero AI-generated art, 3D models, textures, music, sound effects, lore, or course content. Leave creativity to humans. AI is strictly limited to:
  1. Writing code for this project.
  2. Opt-in, local-first language conversation practice.
  3. Optional, local-first diagnostic feedback on student responses.
  4. Optional, local-first analysis of shelved courses to organize them within Loci.
* **Zero CLI for End Users:** Every workflow for non-technical learners must be simple and visual—GUI installers, one-click browser handoffs, zero-click archive hydration, and QR/invite pairing. Never require terminal commands, manual Tailscale/WireGuard setup, router port forwarding, or exposed raw crypto hashes.
* **Ruthless Default Path, Generous Escape Hatches:** Do not cut power—sequence it. The first screen keeps the default path effortless (one active course, one deck, one avatar, one clear action), while every advanced capability (P2P transports, verified library migration, raw UDC codes, plugin telemetry, JSON export) remains one click away in clean secondary escape hatches.
* **Self-Explaining & Self-Healing Error States:** Errors can never simply fail silently or show raw system codes. Every error explains what happened and why in plain English, offers a 1-click auto-fix for common issues (`.part` cleanup, moved/relayed archive recovery, bridge wake-up, plugin install), and tucks technical diagnostics into a copyable escape hatch.
* **Filesystem-as-Database & Content vs. State Separation:** Course folders on disk stay read-only and 100% human-readable (usable even if every Anamnesis app disappears). User progress, streaks, and FSRS spaced-repetition states live separately in an append-only `state/events.jsonl` log.
* **Anti-Fragmentation & Universal Open Taxonomy (UDC):** Every course, quiz, flashcard deck, external tool workbench, and *Loci* world branch reads/writes the same concept graph and event log, organized using the open **Universal Decimal Classification (UDC)** (CC BY-SA Summary—explicitly avoiding proprietary/trademarked DDC) so subjects subdivide infinitely without running out of space.
* **Zero-Bloat On-Demand Tool Plugins, VR-First Parity & Unified Ecosystem:** Ship **zero** pre-installed external toolsets (Blender, FreeCAD, OrcaSlicer, Bonsai BIM, KiCad, AC9/Seamly2D, fee[dB]ack, OpenStreetMap, Godot, Z-Anatomy, VSCodium). Tools install strictly **on demand** (bundled inside a downloaded course or installed manually), promote once to `<archiveRoot>/plugins/<id>/`, serve as shared dependencies across courses and standalone outside courses, mirror upstream modes, iconography, hotkeys, and toolbar order, **always target full native VR implementations inside *Loci* first** (floating desktop windows only as a temporary fallback), and form a seamless unified ecosystem—sharing one learner identity, `events.jsonl` streak, and 1-click cross-app open project handoffs (`.glb`, `.step`, `.3mf`, `.ifc`, `.dxf`, `.musicxml`, `.osm`) between desktop apps and VR.
* **Single-Asset Cross-Platform Guarantee (Zero Platform Fracture):** Maintain one universal `.glb` / `.vrm` / JSON asset pipeline shared across PC, Mac, Steam Deck, Quest VR, and Mobile via runtime quality tiers—never separate platform-split asset builds.
* **Progressive Decentralization & Portable Identity (`did:key` + Ed25519):** Keep payloads content-addressed and transport-agnostic beneath one portable Ed25519 **Root Identity** (`did:key`) shared seamlessly across protocols:
  * **Level 0 — Local & Solo:** Offline disk / IndexedDB usage with zero network setup (`0 ms`).
  * **Level 1 — Personal P2P:** Zero-config encrypted **`iroh`** QUIC NAT traversal + **WebRTC** (QR/invite pairing) for device sync and live 30–90 Hz spatial voice/VR hangouts.
  * **Level 2 — Freenet Backbone (+ Always-On Homelab / PeerTube Relay):** Bundled/managed **Freenet** sidecar for serverless hosting & discovery of *Loci* World Packs, Avatar/Accessory Packs, River/Fluxer-style Neighborhoods, AT-Proto-style public feeds, persistent lore, and session rendezvous (handing off real-time voice/VR movement to direct `iroh` / WebRTC), paired with lightweight homelab/community seedboxes and **PeerTube / ActivityPub** open video federation so mobile-first friends' posts never vanish into the ether when phones sleep.
  * **Level 3 — Reticulum / LXMF:** Optional off-grid & LoRa transport for lightweight lessons, flashcards, quizzes, streaks, and text feeds when global internet is unavailable.
* **Open Interoperable Avatars (VRM 1.0 / glTF 2.0):** Deep, inclusive customization supporting humans, anthropomorphic animals, flexible body proportions, and mobility/disability accessories (such as futuristic wheelchairs), built on a unified `SkeletonProfileHumanoid` rig (full-body VR IK + flat-screen animations), modular `BoneAttachment3D` accessory slots, hardware-agnostic ARKit 52 / Unified Expressions face & eye tracking, and full open export.
* **Open Presence Enhancers, Semantic Haptics & Non-Toxic Play:** Learning and creation *are* the play across watch, phone, AR glasses, desktop, handhelds, and VR. Presence inputs (**SlimeVR**, **FluxPose**, optical/`OpenGloves` finger tracking, **KAT VR**, **Omni One**) and semantic haptics (**LucidVR** force-feedback gloves, **bHaptics**, opt-in safety-capped **OWO** EMS suits, and **Woojer / ButtKicker** sub-bass LFE channels) plug into one hardware-agnostic bus. Streaks, costumes, accessories, *Loci* props, unlockable locations, and minigames are **100% non-toxic and non-purchasable**—never gated behind RNG loot-box gambling, always guaranteed when you reach real learning milestones.
* **Original *Loci* Aesthetic & Lore Sovereignty:** Target look is **retro-futuristic cozy solarpunk with a cyberpunk edge within a cozy dream**—painterly environments paired with stylized anime-inspired characters, cosmic deep-purple skies, electric cyan (`#17e8e2`), hot pink (`#f42eb1`), and matte-cream & slate-teal architecture accented with thin glowing light strips. All worldbuilding and approved community lore live canonically in `world/loci/` with 100% original naming (never copying external brand or event names).
* **Religious Neutrality in Recommendations:** Never auto-suggest religious texts or materials; they surface only when the learner explicitly seeks them out in the Religions wing (UDC `2`). Every religion is a first-class citizen — the Library shows no preference among them and downplays all of them equally by default.

---

## 3. Current Project State

* **Specification (`SPEC.md` `v1.1` / `v1.2` sections):** Locks down the Filesystem Standard, `course.json`, `*.quiz.json`, `events.jsonl`, Companion Bridge protocol (`127.0.0.1:47291`), Tiered Local Analysis, UDC + continuous *Loci* terrain & curated `lociJourney` labs, Open Portable Avatars & Layered P2P Networking, Universal Portable Identity / Neighborhoods / Feeds, and Modular On-Demand Tool Plugins (`9.1`–`9.3`).
* **Shared Rust Core (`core/` — `anamnesis-core`):** Platform-independent domain modules (`spec.rs`, `events.rs`, `fsrs.rs`, `decks.rs`, `classification.rs`, `loci.rs`, `migrate.rs`, `network.rs`, `social.rs`, `plugins.rs` including the on-demand Blender 4.x add-on generator `anamnesis_blender_bridge.py`, and `config.rs`).
* **Desktop App (`desktop/` — Tauri v2 + Svelte 5):** Dark-mode course player (**The Library of *Loci***) supporting video, Markdown, PDF, and interactive quizzes; FSRS spaced-repetition practice (`PracticeView.svelte`); P2P, portable identity, Neighborhoods, verified library migration & Firefox Downloads auto-relay (`SyncView.svelte`), self-healing `<ActionableError>` health banners (`App.svelte`), *Loci* world & on-demand tool plugin manager (`LociWorldView.svelte`), and the loopback HTTP Companion Bridge (`127.0.0.1:47291`) serving extension hydration, Downloads inbox ingestion, Godot live sync, and plugin telemetry.
* **Firefox Extension (`extension/` `v2.0.0`):**
  * Gecko ID `{1f57706f-8a1e-4dea-b026-f9e2b13c0782}`, `strict_min_version: 140.0`, `data_collection_permissions: ["none"]`.
  * Modular `adapters/google-forms.js` and `adapters/thinkific.js`, shared `lib/exporter.js`, `lib/spec.js`, and `lib/desktop-bridge.js`; `activeTab` popup, companion sidebar, and dedicated `import/` folder-hydration tab.
  * Bounded 2-concurrent `.mp4` download queue with `< 100 KB` stub rejection, `.part` cleanup, single-lesson forced re-download, and **"Repair / Get Missing Videos"**.
  * 3-layer fresh-install library hydration (zero-click Desktop Bridge -> Firefox Downloads discovery -> 1-click folder import), existing-manifest syllabus anchoring, and ghost-module auto-healing.
  * Standalone interactive offline `.quiz.html` generator (dark/light mode, print CSS, shuffle, retry missed, Base64 images, JSON/Markdown/Anki CSV exports, and multi-language EN/DE/ES/FR/PT/IT/NL label detection).
* **The World of *Loci* 3D Client (`loci-godot/` — Godot 4.8):**
  * Retro-futuristic 3-story Heart Library rotunda (matte-cream balconies, brushed-steel double rails, stepped ceiling ribs + open-sky circular oculus, thin cyan/pink glowing strips, central glowing archive core, robotic gantry arms, circular Reading Nook pods, curved lounge couches, live course screens) framed by a 3-Hex Solarpunk Garden.
  * Continuous multi-octave rolling mega-hex terrain (`hex_terrain_builder.gd`) with bounded slope (`<= 18 m` per 124 m hex), S-curved paver trails, and 6 original mutually compatible districts (`starlight_meadow`, `alpine_terrace`, `luminous_hollow`, `skybridge_pass`, `prism_promenade`, and outer-ring `canopy_arcology`).
  * Drop-in Blender `.glb` asset loader (`asset_loader.gd`), grounded Flashcard Totems & Digital Echoes, VRM-ready Avatar Rig + Wardrobe UI, and In-World 2D Holo-Tablet (`Tab`) synced live with Anamnesis Desktop.
* **Canonical World Vault (`world/loci/`):** Obsidian vault (`00_Vault_Home.md`, `STYLE_GUIDE.md`, `CONTRIBUTING_LORE.md`, `_templates/`, `inbox/`, `locations/`, `characters/`, `story-beats/`, `assets/`).

---

## 4. Repository Map

| Path | Purpose |
| :--- | :--- |
| [`VISION.md`](./VISION.md) | Human north-star vision & canonical LLM project context |
| [`AGENTS.md`](./AGENTS.md) | Vendor-neutral coding-agent entry point loading `VISION.md` |
| [`SPEC.md`](./SPEC.md) | Open Learning Archive Specification (`v1.1` / `v1.2`) |
| [`GOVERNANCE.md`](./GOVERNANCE.md) | Immutable core charter, balanced council & founder succession protocol |
| [`CONTRIBUTING.md`](./CONTRIBUTING.md) | Zero-GitHub creative intake & developer contribution guide |
| [`CONTRIBUTORS.md`](./CONTRIBUTORS.md) | Equal-status Hall of Cartographers across art, lore, audio, courses & code |
| [`core/`](./core) | Shared `anamnesis-core` Rust library (specs, FSRS, UDC, Loci, P2P, plugins) |
| [`desktop/`](./desktop) | Tauri v2 + Svelte 5 desktop player & Companion Bridge server (`:47291`) |
| [`extension/`](./extension) | Firefox MV3 archiver extension (`v2.0.0`) for Thinkific & Google Forms |
| [`loci-godot/`](./loci-godot) | Godot 4.8 3D *World of Loci* client (desktop + future OpenXR VR) |
| [`sdk/`](./sdk) | Drop-in client SDKs (e.g., `sdk/godot/anamnesis_sdk.gd`) |
| [`world/loci/`](./world/loci) | Canonical Obsidian lore vault & environment style guide |
| [`packaging/`](./packaging) | Packaging & distribution helpers |
| [`tests/`](./tests) | Automated extension, spec, and regression tests (`verify.py`) |

---

## 5. Roadmap & Active Priorities

1. **Active Focus — Native Open-Tool Courses & Human-Crafted *Loci* Art:**
   * Build the first **Anamnesis-Native Blender Course** (starter fundamentals + deep follow-up using `requiresPlugins: ["org.anamnesis.tool.blender"]`, interactive hotkey FSRS decks, and curated `lociJourney` labs) plus an initial in-world Blender-parity `spatial-workbench` prototype in `loci-godot/`.
   * Swap procedural Godot placeholders with human-made Blender `.glb` art (starting with `garden/lantern.glb` and modular `library/wall_bay.glb` bays) following `world/loci/STYLE_GUIDE.md`.
   * **Three-Bar *Loci* Flame (`Study`, `Craft`, and a 3rd Giving / Acts of Service Flame — name TBD):** Refine what counts toward **`Craft`** (creative output, open-tool workbenches, journaling, course/deck authoring) and add a **3rd energy bar for Giving / Acts of Service** (donating Seed Bank storage & bandwidth over Freenet/`iroh`, contributing consented human voices, Community Bridges, *Loci* lore/art, and open-reader curation), preserving the non-toxic 72-hour rest buffer, FSRS-stability cooling, warm ember floor, and 2× Rekindling boost across all three flames.
   * Refine daily 2D Desktop & 3D *Loci* study flows (video/quiz/FSRS integration, retroactive streaks, real-world language study).
2. **Next Milestones — Freenet Backbone, First-Run Setup, Auto-Updater & P2P:**
   * **Freenet default infrastructure (`Level 2` backbone):** Move Freenet from a probe stub to a real sidecar/client layer so shared packs (Language Packs, Community Bridge Packs, *Loci* World/Avatar Packs), Neighborhood feeds, and session rendezvous default to Freenet (with HTTPS fallback), while live voice/VR/compute-borrow uses direct `iroh` QUIC.
   * **First-Run 2-Bundle Setup Wizard:** Let new learners choose **Essential Local Bundle** (Tier 2 indexing/OCR + STT/TTS + Freenet), **Full Suggested Bundle** (Tier 2 + STT/TTS + Tier 3 bridging/feedback + Freenet), or **Barebones** (core player + Freenet; skips optional local indexing/voice/dialogue models; add individually anytime).
   * Built-in `.apkg` import, quiz-to-card conversion, and unified retroactive streaks.
   * Lightweight **System Tray** mode for Desktop (keeps the extension bridge and optional Freenet/Reticulum sidecars running cleanly when minimized).
   * Built-in **Auto-Updater** (Tauri v2 updater plugin pulling signed releases from GitHub Releases) plus aligned versions across `core`, `desktop`, and `packaging` **before the next release**.
   * **Multi-Channel Human-Made Tutorials:** Friendly, zero-jargon guides and walkthroughs published **in-app**, on **PeerTube** (mirrored over Freenet Open Video), on **GitHub**, and on **YouTube** so every learner can get help wherever they already hang out.
   * Real `iroh` QUIC / WebRTC P2P sync plus River/Fluxer-style Neighborhoods and AT-Proto-style public feeds.
   * **Interactive STEM & CS Challenges (Khan Academy Perseus & Offline Code Sandboxes):** Ingest Kolibri `kind == "exercise"` (`.perseus` JSON widget bundles) into native Anamnesis exercises/quizzes and add an offline sandboxed JS/HTML/SQL challenge runner (`<iframe sandbox="allow-scripts">`) so Khan Academy Computer Science coding challenges carry over alongside video, document, and audio lessons.
3. **Future Phases:**
   * **HexOS / TrueNAS Docker container** (headless API + SQLite).
   * Multi-surface clients: Watch micro-cards, Mobile PWA & AR Glasses spatial overlays, Big-Screen / Steam Deck controller-first GUI, TV / Apple TV, and OpenXR VR/AR spatial learning & creation with SlimeVR/FluxPose FBT and LucidVR/bHaptics/OWO/Woojer/ButtKicker presence gear.
   * Tiered local concept & response analysis (Tier 1 deterministic -> Tier 2 tiny local embeddings -> Tier 3 opt-in local LLM).
   * **Zero-LLM Classical ML & DSP Exoskeleton + Unified Pronunciation & Intonation Trainer (`speak.prosody` / `activity.prosody`):** Built **before** Tier 3 LLM wiring so 100% of learners (including Barebones & older hardware) get immediate magic at `0 MB` neural bloat—universal multi-script char `1–5`-grams, data-driven `lang-<iso>` / tool rule packs, BKT/Elo skill tracking, cross-course `conceptEdges` micro-refreshers, zero-typing auto-mined teacher `.vtt` cloze cards, confusion-matrix leech contrast cards, a unified **Pronunciation & Intonation Trainer** (`YIN`+`DTW` pitch/rhythm/stress curves + speech-recognition phoneme/word clarity + prosody-shaped TTS mimicry reference, backed by new `speak.prosody` & `activity.prosody` kinds), `dHash` video auto-chapters & Sauvola whiteboard cleanup, personal FSRS weights + CUSUM anti-burnout pacing, and Goldilocks `95–98%` reader/video matching—all acting as a force-multiplier exoskeleton (compute shield, surgical micro-prompts, pre-verified diagnostics, level guardrails, and bridge distillation) when an optional local LLM *is* enabled.
   * **The Study Commons (body doubling):** a co-present study area in *Loci* where learners "body double" — sit and work alongside authored *Loci* characters (NPCs) or alongside other users over P2P — sharing ambient presence, focus timers, streaks, and quiet parallel-work cues, so solitary review becomes a shared ritual.
   * **Open Reading & Bloom Library:** import open, human-authored readers (e.g. Bloom Library) as optional reading; derive each book's reading level from CEFR vocabulary lists + sentence-structure analysis; auto-label, search/filter, and shelve them by UDC in the central Library. In *Loci*/VR, pulling a book off the shelf downloads the (text-only) ebook, with optional **Calibre** integration to forward it to a chosen device.
   * **First-class Journaling & Writing:** daily writing/journal prompts as a long-form production activity, with opt-in `instructor`/`assistant` feedback and streak integration.
   * **Human-owned concept graph, model-suggested edges (DIY-MKG-style):** Tier 3 proposes concept-graph edges (related / prerequisite words) for review; the learner/author confirms or rejects — the model suggests *structure*, never writes content.
   * **VR Film Studio & Open-Source Filmmaking Suite (UDC `791`):** Interactive virtual film studio inside `loci-godot/` with real & historical camera/lens physics (focal length, aperture/DoF, shutter, dolly/crane/Steadicam/handheld rigs, live studio monitors, silent/Technicolor/noir/16mm documentary/modern lighting & LUT labs, VRM actor blocking), paired with on-demand open-source tools from idea to distribution (Fountain scripts in Obsidian, Krita/Blender Grease Pencil storyboards, Blender previs, OpenStreetMap scouting, OBS Studio, Ardour sound, Kdenlive editing, Natron/Blender VFX & color, Aegisub subtitles, PeerTube/Freenet open distribution).
   * **Effortless Open Video (Freenet + `iroh-blobs` + PeerTube/ActivityPub + Reticulum):** TikTok/YouTube-simple 1-click capture, auto-captioning (`.vtt` via ONNX STT), and sharing from *Loci* VR/flatscreen & web viewer—hosting channels, discovery feeds, transcripts, and manifests on Freenet, streaming HLS chunks over P2P `iroh-blobs` with a PeerTube/ActivityPub federation bridge, and delivering transcripts/audio-slides over slow Reticulum/LXMF links.

---

## 6. Engineering & Agent Guidelines

* **Spec, Style & No-Fog Materialization:** Always conform to [`SPEC.md`](./SPEC.md) and [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md). *Loci* tiles **never** use fog—they fade into existence out of the cosmic nebula, descending from above and dropping smoothly into place as preceding concept mastery grows.
* **Transport Decoupling:** Keep schemas and `events.jsonl` strictly independent of Level 0–3 network transports so adapters can swap without migrations.
* **Zero-Bloat Plugin Rule:** Keep `<archiveRoot>/plugins/` empty on fresh install; install and promote tool plugins strictly on demand.
* **AMO & DRM Compliance:** Keep the Firefox extension strictly DRM-free; flag Widevine streams as `"status": "drm-protected"` while archiving text, transcripts, PDFs, and quizzes.
* **Asset & IP Discipline:** Never commit AI-generated creative assets, external copyrighted reference images, or copied external brand/event names.
* **JS Standalone HTML Generation:** Avoid template-literal newline-escaping bugs inside generated HTML strings (prefer array `.join('\n')` and `String.fromCharCode(10)` inside embedded `<script>` blocks).
* **Godot 4.8 Invariants:** Always set `SphereMesh.height = radius * 2.0`, never call `look_at()` before `add_child()`, and avoid typed-array ternaries in GDScript 4.
* **Verification Commands:**
  * Extension & spec checks: `python3 tests/verify.py`
  * Rust workspace & bridge tests: `cargo test --workspace --offline`
  * Desktop UI build: `npm --prefix desktop run build`
  * Godot 4.8 headless check: `/Applications/Godot.app/Contents/MacOS/Godot --headless --path loci-godot --quit`

---

## 7. Licensing

Copyright (C) 2026 Elaina (ElainaJourney) and Anamnesis Contributors

* **Software Codebase (`core/`, `desktop/`, `extension/`, `loci-godot/`, `sdk/`, `tests/`, `packaging/`):** Licensed under the **GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)** — see [`LICENSE`](./LICENSE).
* **Canonical Lore, Art & Documentation (`world/loci/`, `SPEC.md`, `VISION.md`):** Licensed under **Creative Commons Attribution-ShareAlike 4.0 International (`CC-BY-SA-4.0`)** — see [`world/loci/LICENSE.md`](./world/loci/LICENSE.md).
* **Independent Courses & Creator Works:** Courses, flashcard decks, avatars, and original worlds created *for* Anamnesis remain 100% owned by their creators and may be shared freely or sold under any license.
