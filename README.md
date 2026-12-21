# Anamnesis & The World of *Loci*

***Learning as remembering. Knowledge as cartography.***

An open-source, offline-first **"Jellyfin for Learning"** paired with a cozy, human-first 3D learning and creation world.

> **Early Development Preview:** Anamnesis is actively being built in the open. Core archiving, the Desktop player, FSRS spaced repetition, and the early *World of Loci* 3D client already run today—and artists, learners, educators, and developers are warmly invited to help shape what comes next.

[Download](https://github.com/ElainaJourney/Anamnesis/releases/latest) · [Vision & Roadmap](./VISION.md) · [Technical Specification](./SPEC.md) · [Contribute (No Git Needed)](./CONTRIBUTING.md) · [Governance](./GOVERNANCE.md) · [Hall of Cartographers](./CONTRIBUTORS.md) · [*Loci* Style Guide](./world/loci/STYLE_GUIDE.md) · [Code License (`AGPL-3.0-or-later`)](./LICENSE) · [Lore & Art License (`CC-BY-SA-4.0`)](./world/loci/LICENSE.md)

---

## Download

Get the latest installers from **[GitHub Releases](https://github.com/ElainaJourney/Anamnesis/releases/latest)**:

| Platform | What to Download | Notes |
| :--- | :--- | :--- |
| **Windows** | `Anamnesis_*_x64-setup.exe` (or `.msi`) | Unsigned preview — if SmartScreen appears, click **More info → Run anyway**. |
| **macOS** | `Anamnesis_*_aarch64.dmg` (Apple Silicon) or `x64.dmg` (Intel) | Unsigned preview — right-click the app and choose **Open** the first time. |
| **Linux / Steam Deck** | `Anamnesis-*.flatpak` (recommended), or `.deb` / `.rpm` | Double-click `.flatpak` to install via GNOME Software / KDE Discover; includes video codecs and Big Screen controller support. |
| **Firefox Extension** | `anamnesis-firefox-extension-*.zip` | Course & quiz archiver companion for Anamnesis Desktop. |
| **Chromium Extension (Chrome, Brave, Edge, Opera)** | `anamnesis-chromium-extension-*.zip` | Cross-browser MV3 course & quiz archiver companion. |

---

## What Is Anamnesis?

Right now, your education is scattered across a dozen websites, expiring subscriptions, walled-off apps, and ad-driven platforms. If a site shuts down or changes its pricing, your notes, videos, and progress can vanish overnight. Meanwhile, mainstream virtual worlds often chase corporate lock-in instead of community and creativity.

**Anamnesis flips that model.** Creative and educational tools should belong to the public, be free and interoperable, and stay completely under your control—while **what humans learn and create with them holds the value.**

### The Ideas Behind the Name

* **Anamnesis — Plato:** Named after Plato's concept of *anamnesis* (*ἀνάμνησις*, "un-forgetting" or recollection): the idea of **learning as remembering**, keeping what you study vivid and alive instead of losing it to scattered tabs and forgotten accounts.
* **Loci — Simonides of Ceos:** Named after the ancient **Method of Loci** (memory palaces), traditionally credited to the Greek poet **Simonides of Ceos** (and later recorded by Cicero): tying knowledge to memorable *places* you can literally walk through.
* **Cartography — John Green:** Inspired by **John Green**'s reflection on **learning as the act of cartography** (from his TED talk *"The Nerd's Guide to Learning Everything Online"*): every subject you explore maps new territory across the possibilities of your life.

### Key Ideas at a Glance

* **Own Your Learning Archive:** Save courses, videos, subtitles, notes, PDFs, quizzes, and flashcards in plain, human-readable folders on your own computer or home server. Your archive works 100% offline and stays readable even if Anamnesis disappears.
* **Strictly Human-First Creativity:** Anamnesis contains **zero AI-generated art, 3D models, textures, music, sound effects, lore, or course content**. Human craft comes first. Optional local-first AI features are strictly opt-in for interactive study help (like language conversation practice or optional feedback on your answers).
* **Learning as Cartography (*The World of Loci*):** Step inside your personal **Library of *Loci***—a retro-futuristic, cozy solarpunk sanctuary surrounded by a deep cosmic nebula. There is no fog here: as you approach mastery of preceding concepts, new landscapes slowly fade into existence out of the nebula, descend from above, and drop gently into place along infinite branching territories organized using the open **Universal Decimal Classification (UDC)** (so subjects can grow forever without hitting proprietary library walls).
* **Zero Bloat, Free Creative Tools On Demand:** Anamnesis doesn't weigh your device down with gigabytes of pre-installed software. Need Blender for a 3D modeling course or FreeCAD for engineering? Tools install only when you want them, can be reused across courses or on their own, and round-trip projects cleanly between an in-world practice bench and full desktop apps.
* **Private by Default, Social on Your Terms:** No corporate accounts, subscriptions, or terminal commands required for everyday learners. Study solo offline, sync devices or invite close friends directly peer-to-peer with a simple invite, drop personal homes into community **Neighborhoods**, sit in your Reading Nook to return to your private Library, or cross paths with fellow learners as **Digital Echoes**.
* **Avatars That Actually Represent You:** Built on open **VRM / glTF** standards supporting humans, anthropomorphic animals, flexible body proportions, and mobility/disability accessories (like futuristic wheelchairs)—using one universal asset pipeline across desktop, handhelds, mobile, and future VR headsets.
* **Learning & Creation *Are* the Play (Watch to Full VR + Presence Gear):** Designed as an open, joyful alternative to corporate metaverses that fits your watch, phone, AR glasses, computer, or full VR setup—with open support for full-body trackers (SlimeVR, FluxPose), finger tracking, VR treadmills (KAT VR, Omni One), force/vibro/EMS haptics (LucidVR gloves, bHaptics, opt-in OWO), and Woojer / ButtKicker sub-bass feedback.

---

## What Works Today

* **Browser Archiver Extension — Firefox & Chromium MV3 ([`extension/`](./extension)):** Archives Thinkific courses (lesson notes, PDFs, audio, subtitles, videos with retry/checkpoint recovery) and Google Forms quizzes into portable offline folders and standalone, interactive `.quiz.html` files you can open in any browser.
* **Anamnesis Desktop App — *The Library of Loci* ([`desktop/`](./desktop)):** Dark-mode course player for videos, Markdown lessons, PDFs, and quizzes, combined with built-in **FSRS** spaced-repetition practice, Anki `.apkg` / CrowdAnki import, local speech & prosody practice, adaptive journey & placement tests, Freenet sidecar + Smart Seed Bank, signed auto-updater, background system tray, on-demand tool plugin management, and a peer-to-peer & social hub.
* **The World of *Loci* 3D Client ([`loci-godot/`](./loci-godot)):** Explore a 3-story Heart Library rotunda and surrounding 3-Hex Solarpunk Garden, walk across continuous rolling hills and winding paver trails, inspect **Flashcard Totems** and **Digital Echoes**, meet NPC companions, play arcade minigames, customize a VRM-ready avatar in the Wardrobe, and open your **In-World 2D Holo-Tablet** (`Tab`) synced live with the Desktop app.
* **Canonical World Vault ([`world/loci/`](./world/loci)):** An Obsidian worldbuilding vault containing the *World of Loci* lore templates, biome direction, and community contribution rules.

---

## Get Involved (Coders & Non-Coders Welcome!)

You do **not** have to be a programmer or know how to use Git to help build Anamnesis and *The World of Loci*! **Art, 3D modeling, music, lore, and courses are 100% equal to code** and receive full credit in GitHub's Contributors graph and [`CONTRIBUTORS.md`](./CONTRIBUTORS.md) — start with our 2-minute drag-and-drop submission guide in [**`CONTRIBUTING.md`**](./CONTRIBUTING.md).

* **3D Modelers (Blender / FreeCAD):** Replace early placeholder geometry with human-crafted `.glb` props, architectural bays, lanterns, and avatar accessories following [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md).
* **Illustrators, Texture Painters & UI Artists:** Help bring our painterly, cozy solarpunk + cyberpunk-edge dream palette to life.
* **Musicians & Sound Designers:** Contribute original ambient tracks and gentle spatial soundscapes.
* **Writers & Worldbuilders:** Submit locations, characters, and story beats in plain English (no Git or YAML required!) — see [`CONTRIBUTING.md`](./CONTRIBUTING.md) or [`world/loci/CONTRIBUTING_LORE.md`](./world/loci/CONTRIBUTING_LORE.md).
* **Educators & Course Creators:** Design open courses, flashcard decks, or native interactive labs for any subject.
* **Learners & Testers:** Try the Desktop app, Firefox extension, and Godot 3D client, report rough edges, and share how it feels for real daily study.
* **Developers:** Help build out FSRS deck importers, real-time `iroh` / WebRTC / Freenet / Reticulum networking, Godot spatial workbenches, and OpenXR VR support.

---

## For Technical Users & Developers

If you want schemas, architecture, or build instructions, jump straight to the technical docs:

| Document | What's Inside |
| :--- | :--- |
| [**`VISION.md`**](./VISION.md) | Full project vision, non-negotiable principles, architecture, roadmap & LLM context |
| [**`SPEC.md`**](./SPEC.md) | Open Learning Archive Specification (`v1.1` / `v1.2`): schemas, companion bridge, UDC, P2P, avatars & tool plugins |
| [**`GOVERNANCE.md`**](./GOVERNANCE.md) | Immutable charter, equal-domain Stewardship Council & post-founder continuity protocol |
| [**`CONTRIBUTING.md`**](./CONTRIBUTING.md) | Zero-Git creative intake forms + developer & PR guidelines |
| [**`CONTRIBUTORS.md`**](./CONTRIBUTORS.md) | Equal-status Hall of Cartographers across art, lore, audio, courses & code |
| [**`AGENTS.md`**](./AGENTS.md) | Entry point & guardrails for AI coding assistants working in the repo |
| [**`docs/LOCAL_ANALYSIS.md`**](./docs/LOCAL_ANALYSIS.md) | Tier 1 local course analysis: deterministic overlap candidates, series, book→lesson page mapping, topic index |
| [**`docs/ANALYSIS_TIERS.md`**](./docs/ANALYSIS_TIERS.md) | Normative analysis-tier precedence: `native` = `user` > `tier3` > `tier2` > `tier1` |
| [**`docs/TIER2_HANDOFF.md`**](./docs/TIER2_HANDOFF.md) | Tier 2 (embeddings) handoff: what Tier 1 provides + pending decisions |
| [**`loci-godot/README.md`**](./loci-godot/README.md) | Controls, setup, and live-sync instructions for the Godot 4.8 3D client |
| [**`world/loci/00_Vault_Home.md`**](./world/loci/00_Vault_Home.md) | Home note for the Obsidian lore & worldbuilding vault |

<details>
<summary><strong>Repository Layout & Local Dev / Verification Commands</strong></summary>

* [`core/`](./core) — Shared `anamnesis-core` Rust library (`SPEC` parser, `events.jsonl` streaks, FSRS, UDC, *Loci*, P2P, social, on-demand tool plugins)
* [`desktop/`](./desktop) — Tauri v2 + Svelte 5 Desktop app & local Companion Bridge (`127.0.0.1:47291`)
* [`extension/`](./extension) — Firefox MV3 course & quiz archiver (`v2.0.0`)
* [`loci-godot/`](./loci-godot) — Godot 4.8 3D *World of Loci* client
* [`sdk/`](./sdk) — Client SDK helpers (e.g., GDScript live bridge SDK)
* [`world/loci/`](./world/loci) — Canonical Obsidian world vault & environment style guide
* [`tests/`](./tests) — Automated extension & spec regression suite

```bash
# Run extension & specification checks
python3 tests/verify.py

# Run Rust core & desktop backend tests
cargo test --workspace --offline

# Launch the Desktop app in dev mode (after `npm --prefix desktop install`)
npm --prefix desktop run tauri dev

# Headless Godot 4.8 scene/script check (macOS path)
/Applications/Godot.app/Contents/MacOS/Godot --headless --path loci-godot --quit
```

</details>

---

## Licensing — Free Tools, Creators Own Their Work

Copyright (C) 2026 Elaina Journey Rowan (ElainaJourney) and Anamnesis Contributors

* **Software Codebase:** Licensed under the **GNU Affero General Public License v3.0 or later ([`AGPL-3.0-or-later`](./LICENSE))** — ensuring both the client apps and any hosted server deployments stay open source.
* **Canonical Lore, Art & Documentation:** Licensed under **Creative Commons Attribution-ShareAlike 4.0 International ([`CC-BY-SA-4.0`](./world/loci/LICENSE.md))**.
* **Independent Courses & Creator Works:** Courses, flashcard decks, avatars, and original worlds created *for* Anamnesis remain **100% owned by their creators** and may be shared freely or sold under any license.
