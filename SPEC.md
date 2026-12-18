# Open Learning Archive Specification (`v1.1`)

## 1. Core Principles
* **Filesystem-as-Database:** Every course lives in a human-readable folder structure. Videos, PDFs, notes, images, and quizzes remain 100% usable outside the platform.
* **Client-First, Server-Optional:** Clients can run locally against disk folders (storing progress in `IndexedDB`) and flush their event log to a self-hosted server (e.g., HexOS/TrueNAS) whenever connected.
* **Content vs. State Separation:** Course folders are strictly read-only content. User progress, streaks, and FSRS memory states live in a separate append-only **Learning Event Log** (`events.jsonl`).
* **Human-First Ethos:** Zero generative AI content or art in the core spec.
* **Ability-Aware & Spatial-Ready:** Lessons, quiz items, and flashcards include optional `concepts` (skill tags) and `context` (3D/VR spatial hooks) that 2D clients safely ignore.

---

## 2. Filesystem Standard
Numeric prefixes (`01_`, `02_`) guarantee ordering even if `course.json` is omitted. Each **webpage / lesson** gets its own folder nested inside its module, and any **linked/embedded external page or quiz form** (such as a Google Form) gets its own nested folder inside that lesson:

```text
/courses/
└── german-a2-mastery/                           # Course slug (folder name)
    ├── course.json                              # Master manifest (syllabus, assets, external links)
    ├── index.html                               # Optional lightweight offline course navigator (file://)
    ├── assets/                                  # Persistent course-wide images (saved once per course)
    │   ├── logo.png                             # Course player header / school logo
    │   ├── cover.jpg                            # Course card / thumbnail image
    │   └── banner.jpg                           # Optional course banner
    ├── loci/                                    # Optional curated Loci scenes & lab configs (Anamnesis-native courses)
    │   ├── 01_workshop.glb                      # Optional custom glTF 2.0 tile scene referenced by `lociJourney`
    │   └── lab_bevel_workbench.json             # Optional declarative in-world tool workbench definition
    ├── 01_Noun_Gender/                          # Module 1
    │   ├── 01_Why_Gender_Matters/               # Lesson 1 folder (one folder per lesson/webpage)
    │   │   ├── lesson.md                        # Lesson body text, instructor notes & transcript
    │   │   ├── video.mp4                        # Lesson video
    │   │   ├── video.vtt                        # Matching subtitles
    │   │   ├── assets/                          # Lesson images & downloadable resources
    │   │   │   ├── img_01.png
    │   │   │   └── gender_rules_sheet.pdf
    │   │   ├── quiz_01/                         # Nested folder for each linked/embedded form/quiz
    │   │   │   ├── quiz.json                    # Graded quiz data (Google Forms or native)
    │   │   │   └── quiz.html                    # Standalone playable offline quiz
    │   │   └── vocab.deck.json                  # Optional FSRS flashcard deck
    │   └── 02_Gender_Rules_Review/              # Lesson 2 folder
    │       └── lesson.md
    └── 02_Accusative_Case/                      # Module 2
        └── 01_Direct_Objects/
            └── lesson.md
```

### Auto-Discovery Rules
* **Course-Level Assets (`v1.1`):** Persistent branding and course-wide images (header logo, cover thumbnail, banner) live once in `<course>/assets/` and are listed under the optional top-level `assets` array in `course.json` instead of being duplicated into every lesson folder.
* **Per-Lesson Folder (`v1.1`, recommended):** Each subfolder inside a module folder represents a single lesson. `lesson.md`, `video.mp4`, `video.vtt`, `assets/*`, and nested `quiz_*/quiz.json` (or `quiz/quiz.json`) automatically bind to that lesson view. Asset paths in `course.json` are relative to the lesson folder (`<module.id>/<lesson.id>/`).
* **Legacy Flat Grouping (`v1.0`, backward-compatible):** Clients also support files sharing the same numeric basename inside a module folder (e.g., `01_Why_Gender_Matters.mp4`, `.vtt`, `.md`, `.quiz.json`).
* **Open Courses (Khan Academy, Crash Course, etc.):** Use the exact same folder layout with `license` and `sourceUrl` populated so community-built spatial environments or decks can target them by `id`.
* **Shared Bank / Multi-User State Separation (`v1.2`):** Multiple learners sharing a computer or homelab/NAS bank read the same read-only `<archiveRoot>/courses/` folder, while `<archiveRoot>/state/profiles.json` indexes learner profiles (`<archiveRoot>/users/<user-id>/{state/events.jsonl, state/quiz_answers.json, state/identity.json, state/friends.json, decks/}`). When an archive lives on a read-only mount (or a user picks a private state override), personal progress lives cleanly under that user's chosen private state folder while still reading the shared courses bank.

---

## 3. Core Schemas

### A. `course.json` (Course Manifest)
```json
{
  "schemaVersion": 1,
  "id": "german-a2-mastery",
  "title": "German A2 Mastery",
  "instructor": "Course Creator",
  "subject": "language:de",
  "classification": {
    "system": "udc",
    "code": "811.112.2",
    "label": "German Language",
    "relations": ["811.112.2'36"]
  },
  "license": "personal-archive",
  "sourcePlatform": "thinkific",
  "sourceUrl": "https://courses.example.com/courses/take/german-a2",
  "archivedAt": "2026-12-12T15:00:00Z",
  "assets": [
    { "type": "logo", "file": "assets/logo.png", "status": "archived" },
    { "type": "cover", "file": "assets/cover.jpg", "status": "archived" }
  ],
  "concepts": ["de:grammar:noun-gender", "de:grammar:accusative"],
  "context": {
    "defaultEnvironment": "cafe"
  },
  "modules": [
    {
      "id": "01_Noun_Gender",
      "title": "Noun Gender",
      "lessons": [
        {
          "id": "01_Why_Gender_Matters",
          "title": "Why Noun Gender Matters",
          "sourceUrl": "https://courses.example.com/courses/take/german-a2/lessons/12345",
          "assets": [
            { "type": "notes", "file": "lesson.md", "status": "archived" },
            { "type": "video", "file": "video.mp4", "status": "expected" },
            { "type": "captions", "file": "video.vtt", "status": "archived" },
            { "type": "image", "file": "assets/img_01.png", "status": "archived" },
            {
              "type": "quiz",
              "file": "quiz_01/quiz.json",
              "htmlFile": "quiz_01/quiz.html",
              "sourcePlatform": "google-forms",
              "externalUrl": "https://docs.google.com/forms/d/e/1FAIpQL.../viewform",
              "status": "pending"
            }
          ]
        }
      ]
    }
  ]
}
```
* **Asset `status` values:** `archived`, `expected`, `pending`, `drm-protected`.

---

### B. `*.quiz.json` (Quiz Schema)
Directly compatible with the `schemaVersion: 1` JSON exported by the Firefox extension:

```json
{
  "schemaVersion": 1,
  "meta": {
    "title": "Why Noun Gender Matters",
    "description": "",
    "courseId": "german-a2-mastery",
    "lessonId": "01_Noun_Gender/01_Why_Gender_Matters",
    "sourcePlatform": "google-forms",
    "sourceUrl": "https://docs.google.com/forms/d/e/.../viewscore?...",
    "exportedAt": "2026-12-12T15:10:00Z",
    "graded": true
  },
  "questions": [
    {
      "id": "q-01",
      "question": "Welcher Artikel passt zu \"Brötchen\"?",
      "type": "radio",
      "options": ["der", "die", "das"],
      "correct": ["das"],
      "feedback": "Nouns ending in -chen are always neuter (das).",
      "images": [],
      "concepts": ["de:grammar:noun-gender", "de:vocab:broetchen"],
      "context": {
        "theme": "cafe",
        "anchor": "bakery_counter"
      }
    }
  ]
}
```
* **Supported `type` values:** `context`, `radio`, `checkbox`, `select`, `text`, `grid-radio`, `grid-checkbox`.
* **Grid items** replace `options`/`correct` with `columns: [...]` and `rows: [{ "label": "...", "correct": [...] }]`.

---

### C. `events.jsonl` (Learning Event Log & Open API)
Append-only JSON Lines (one event per line). Used for offline mobile sync, retroactive streak computation, FSRS scheduling, and third-party tool integrations (FreeCAD, Blender, music trainers, VR clients).

```json
{
  "id": "0193c1a2-7b30-7000-8000-000000000002",
  "timestamp": "2026-12-12T15:30:00Z",
  "client": "web-mvp",
  "verb": "answered",
  "modality": "reading",
  "target": {
    "courseId": "german-a2-mastery",
    "lessonId": "01_Noun_Gender/01_Why_Gender_Matters",
    "itemId": "q-01"
  },
  "evaluations": [
    { "concept": "de:grammar:noun-gender", "outcome": "pass", "fsrsRating": 3 }
  ],
  "result": { "score": 1.0, "durationSec": 45, "positionSec": 0 }
}
```
* **Valid `verb` values:** `watched`, `completed`, `answered`, `reviewed`, `practiced`, `produced`.
* **Valid `modality` values:** `reading`, `listening`, `writing`, `speaking`, `practical`.
* **Retroactive Streaks:** Never stored as a mutable counter; computed dynamically by grouping `LearningEvent` timestamps by local calendar day so offline queues merge with zero conflicts.

---

## 4. Desktop Companion Bridge Protocol (`v1`)
Browser extensions remain 100% offline-first (buffering `LearningEvent`s locally in IndexedDB and optionally mirroring `<archiveFolder>/state/events.jsonl` on disk) and flush queued events to the Anamnesis Desktop Companion App (Tauri) whenever available using either of two pluggable local transports:

1. **Native Messaging (Primary, Zero-Port):** Host ID `org.anamnesis.companion` (`optional_permissions: ["nativeMessaging"]`).
2. **Local Companion HTTP Bridge (Optional):** `http://127.0.0.1:47291/api/v1/{ping,events}`.

### Message Envelope
* **Health check (`PING` -> `PONG`):**
  * Request: `{ "protocolVersion": 1, "type": "PING", "client": "firefox-extension", "sentAt": "..." }`
  * Response: `{ "ok": true, "protocolVersion": 1, "type": "PONG", "appVersion": "0.1.0", "archiveRoot": "/path/to/Anamnesis" }`
* **Event batch flush (`APPEND_EVENTS` -> `ACK_EVENTS`):**
  * Request: `{ "protocolVersion": 1, "type": "APPEND_EVENTS", "client": "firefox-extension", "sentAt": "...", "events": [ /* LearningEvent[] */ ] }`
  * Response: `{ "ok": true, "protocolVersion": 1, "type": "ACK_EVENTS", "acceptedIds": ["0193c1a2-..."] }`
* **Idempotency:** Both `id` and optional `dedupeKey` guarantee at-least-once delivery from offline queues never double-counts grades, lesson completions, or streaks.

---

## 5. Tiered Local Knowledge & Response Analysis
To build a unified inventory of things known (tracking both **receptive/passive** and **productive/active** mastery):
1. **Tier 1 (Deterministic, Zero-AI):** Exact/fuzzy matching, lemma/glossary tagging (e.g., Goethe A1–B1 lists), mechanical error detection.
2. **Tier 2 (Tiny Local Embeddings, ~30–90 MB):** CPU-only semantic similarity (`all-MiniLM-L6-v2` / ONNX) to bridge synonyms across courses and grade near-miss short answers.
3. **Tier 3 (Opt-In Local LLM):** Strictly optional, disabled-by-default local adapter (Ollama / `llama.cpp`) for free-form writing/speaking diagnostics, ability-aware conversation practice, and optional analysis of shelved courses to organize them within Loci.

---

## 6. Universal Decimal Classification (UDC) & *Loci* Spatial Cartography

### Why UDC (Instead of Proprietary DDC)
Anamnesis intentionally standardizes on the **Universal Decimal Classification (UDC)** (backed by the openly licensed **CC BY-SA UDC Summary**) rather than the Dewey Decimal Classification (DDC), whose name and full schedules are restricted under trademark and copyright by OCLC. Just like open file formats and open learning archives, humanity's map of knowledge should remain an open commons—never locked behind Pantone-style licensing walls.

### Flexible Library-Grade Taxonomy
* **Infinite Decimal Growth:** Every course, deck, quiz, or community *Loci* environment may declare an optional `classification` object (`{ "system": "udc", "code": "811.112.2", "label": "German Language", "relations": [] }`). Any subject—including niche or future disciplines not yet anticipated by the software—slots cleanly into UDC's decimal hierarchy (`0`–`9`), subdivides infinitely (`8` → `81` → `811` → `811.112.2` → `811.112.2'36`), and links interdisciplinary topics via UDC colons (`811.112.2:78` = German through Music).
* **Filesystem Stability:** Course folders remain flat at `/courses/<course-slug>/` so re-classifying a course never breaks disk paths, offline links, or `events.jsonl` history.
* **Language-Agnostic Discovery:** UDC codes mean the exact same subject in every human language, enabling zero-friction decentralized search across Freenet and community exchanges.

### The Cartography of *Loci*
* **Learning as Cartography (The Library of the Mind):** Taking inspiration from the idea that learning is the process of mapping the possibilities in your life, each learner has their own personal **Library of Loci**—a futuristic digital yet deeply cozy Library suspended inside a luminous **cosmic void / nebula**.
* **Aesthetic Target:** **Solarpunk with a cyberpunk edge within a cozy dream**—human-authored environments governed by a cohesive community style guide (strictly zero AI-generated art, music, or lore).
* **Materializing Tiles Along Infinite UDC Branches:** Pathways radiate outward from the central Library into the nebula along UDC decimal branches. Rather than flat fog, **individual tiles slowly fade and materialize into existence** in the void as a learner builds mastery in that branch (tracked in `events.jsonl`), giving every person a one-of-a-kind Library of the Mind that never runs out of space.
* **Visiting Friends, Digital Echoes & The Shared Commons:** Learners can visit one another's personal Libraries (over Level 1 `iroh` P2P / Level 2 Freenet) to explore what friends have built, and step through a portal into a **Shared Commons**—a social hub for studying together, chatting (WebRTC voice/VR), and discovering new courses, decks, and environments to bring back and materialize inside their own *Loci*. Even while studying solo on shared UDC tiles, opted-in peers may shimmer softly as **Digital Echoes** (luminous ghostly silhouettes whose visual clarity reflects **Progress Resonance**—appearing more vivid and solid the closer your progress is along that branch, and more ethereal/translucent the further apart you are).
* **Single Source of Truth:** The Obsidian World Vault (`world/loci/`) is the canonical source of truth for *Loci* lore. Community-submitted environments and lore entries attach to UDC coordinates; once reviewed and approved into the vault, they become part of the living world and interact with surrounding lore.

### Continuous Terrain, Winding Paths & Cohesive District Grammar
* **Shared Continuous Heightfield + Bounded Slope Per Hex:** Instead of forcing flat tile borders, every 124 m Mega-Hex samples a single continuous world elevation field (combining macro mountain/canyon waves with gentle rolling hills). Touching hexes read the exact same border heights so terrain stitches with zero seams while steadily rising across multiple hexes into alpine ridges or descending into sheltered valleys. A bounded elevation delta per hex (target `<= 18 m` across 124 m) preserves VR and walking comfort and lets winding paths switchback naturally across hills.
* **Zero-Seam Heart Transition:** Elevation blends smoothly from `y = 0.0` around the central 3-Hex Trefoil Garden outward across Ring 1, keeping the Heart Library & Garden level while surrounding UDC branches unfold organically into rolling terrain.
* **Modular Human-Authored Biome Kits (Zero AI):** Community artists author reusable glTF 2.0 (`.glb`) biome pieces—lanterns, trees, bioluminescent flora, stone pavers, and landmarks with grounded **foundation skirts** extending below `y = 0` so buildings seat cleanly on sloped hills without floating corners. Deterministic assembly (seeded by learner ID, UDC branch, and mastery progress) causes each tile to bloom as lessons complete while syncing across P2P/Freenet in a few kilobytes.
* **Cohesive Multi-Hex Districts & Transition Rules (Adjacency Grammar):** A single UDC subject can naturally span multiple contrasting environments—such as an elevated solarpunk mountain hamlet in one area and a luminous futuristic skyline district deeper along the branch—while enforcing neighbor adjacency rules so mismatched biomes never collide abruptly (`alpine_terrace` ↔ `starlight_meadow` / `skybridge_pass` ↔ `prism_promenade`, weaving natural pass/meadow buffers between rural slopes and urban plazas).
* **Outer-Ring Canopy Arcologies (Opaque Lattice Vault Cities, Ring 4+):** Much further out along deep UDC branches (`ring >= 4`, keeping the Heart Library and inner rings wide open to the dream sky), clusters of neighboring hexes may form multi-tier covered arcology cities. Instead of sealed shiny glass snowglobes, these use **opaque structural lattice vaults** pierced by massive **circular open-sky oculi** draped in cascading vines framing the cosmic nebula above, with elevated sky-bridges, warm-lit tiered galleries, and calm reflective lotus pools below. Adjacency rules buffer `canopy_arcology` clusters with `skybridge_pass` or `prism_promenade` transitions so they never abut alpine villages or wilderness hollows without a natural threshold.

### Curated Course Journeys (`lociJourney`) & Interactive In-World Labs
Anamnesis supports both **100% procedural worlds** (for archived third-party courses) and **ordered, hand-crafted journeys with live interactive tool sandboxes** (for courses built natively for Anamnesis, such as Blender modeling workshops or Godot scene/physics courses) using a strict **3-tier tile priority rule**:
1. **Tier 1 — Course-Curated Ordered Sequence (`course.json -> lociJourney`):** When an Anamnesis-native course defines a `lociJourney` array, those hexes materialize in exact sequential order along the course's UDC branch using bundled `<course>/loci/` `.glb` scenes and interactive **Labs**—while allowing authors to omit `scene` on transitional steps so procedural terrain seamlessly fills any gaps.
2. **Tier 2 — Community UDC Biome Kit:** When a course omits `lociJourney`, *Loci* falls back to the community-authored Biome Kit registered for the course's UDC classification code.
3. **Tier 3 — Procedural Rolling Terrain + Neighbor Adjacency Grammar:** Every surrounding hex around a curated path is procedurally sculpted and automatically reads neighboring curated `district` values so surrounding hills and transition buffers (`skybridge_pass`, `starlight_meadow`) stitch seamlessly onto curated tiles.

```json
"lociJourney": [
  {
    "step": 1,
    "moduleId": "01_Mesh_Fundamentals",
    "district": "alpine_terrace",
    "scene": "loci/01_atelier_courtyard.glb",
    "labs": [
      {
        "id": "lab-extrude-bevel",
        "kind": "blender-mesh-sandbox",
        "title": "Live Extrude, Loop Cut & Bevel Bench",
        "anchor": "Workbench_01",
        "tools": ["extrude", "inset", "bevel", "subdivide"],
        "concepts": ["3d:blender:bevel", "3d:blender:topology"],
        "goal": { "minBevelSegments": 2, "targetManifold": true }
      }
    ]
  },
  {
    "step": 2,
    "moduleId": "02_Shaders_And_Materials",
    "district": "skybridge_pass"
  },
  {
    "step": 3,
    "moduleId": "03_Godot_Physics_And_Lighting",
    "district": "prism_promenade",
    "scene": "loci/03_godot_sandbox_plaza.glb",
    "labs": [
      {
        "id": "lab-scene-physics",
        "kind": "godot-scene-sandbox",
        "title": "Live Node Transform, Light & Collider Rig",
        "anchor": "TestBay_01",
        "tools": ["gizmo-translate", "gizmo-rotate", "collider-shape", "omni-light", "material-roughness"],
        "concepts": ["3d:godot:nodes", "3d:godot:physics"]
      }
    ]
  }
]
```

* **Built-In Portable In-World Labs (Zero Platform-Split Binaries):** Hands-on 3D tool sandboxes (live mesh manipulators, UV/shader roughness sliders, node transform gizmos, lighting & collider testers, or future domain tools) run using *Loci*'s built-in interactive primitives, declarative JSON rules, or sandboxed WebAssembly so the exact same course folder works across Mac, Windows, Linux, Steam Deck, and VR headsets.
* **Unified Progress & Clean 2D Degradation:** Completing a curated in-world lab emits a standard `LearningEvent` (`"verb": "completed"`, `"modality": "spatial"`, `"evaluations": [...]`) into `state/events.jsonl`, updating the same streak and FSRS memory graph—while 2D desktop/mobile clients safely ignore `lociJourney` and `labs` without errors.

---

## 7. Open Portable Avatars, Accessories & Interconnected P2P Metaverse (`v1.2`)

Anamnesis and *Loci* are designed as an **open, non-corporate, peer-to-peer spatial learning & social ecosystem** that operates identically offline, in private friend sessions, and in public community worlds—never dependent on corporate servers or walled gardens.

### 7.1 Open Portable Avatar & Accessory Standard
* **Interoperable Base Format & Open Ecosystem:** Avatars standardize on **VRM 1.0 (`.vrm`) / glTF 2.0 (`.glb`)**—the open cross-platform avatar standard supported by Godot (`godot-vrm`), Blender, VRoid Studio, Warudo, VSeeFace, WebXR, and open converters—so learners can bring their existing personal identity into *Loci* and **export** portable `.vrm`/`.glb` files anywhere else. Community base meshes may build on open `CC0` foundations such as **MakeHuman / MPFB2** and **Blender Studio Base Meshes**.
* **Unified Human + Anthro Skeleton:** Both human and anthropomorphic animal avatars target Godot 4's `SkeletonProfileHumanoid` bone hierarchy (hips, spine, chest, neck, head, arms, hands, full fingers, legs, feet) so animations and full-body VR IK share one codebase. Anthropomorphic species extend this with optional bone chains (`ear_l`, `ear_r`, `tail_01..05`, `jaw`, `wing_l`, `wing_r`, digitigrade ankle offsets) animated by native `SpringBoneSimulator3D` physics and blendshapes.
* **Inclusive Representation & Assistive Gear (First-Class Slots):** Every learner should be able to represent themselves authentically—including disability, body diversity, and assistive tech. Standard avatar recipes support deep bone/morph proportions (`height`, `build`, `shoulders`, `limbs`, `head`, `ears`, `snout`, `tail`), per-accessory universal fit offsets (`position`, `rotation`, `scale`), and first-class **`mobilityAssist`** (e.g., futuristic sport wheelchairs, solarpunk hover chairs with seated/rolling animation states) and sensory/prosthetic accessory slots (`ear_l`/`ear_r` hearing aids & cochlear implants, guide canes, customizable prosthetics).
* **Future Local-First Photo/Scan-to-Sliders:** Planned on-device landmark estimation (100% offline, zero cloud upload, zero AI-generated art) may map a user's optional photo/scan into starting slider values on *Loci*'s human-sculpted parametric avatar meshes.
* **Standard Accessory Sockets (`BoneAttachment3D`):** Every conforming avatar exposes 13 portable attachment sockets:
  `head`, `face_glasses`, `ear_l`, `ear_r`, `neck`, `chest`, `back`, `waist`, `tail_base`, `hand_l`, `hand_r`, `foot_l`, `foot_r` (plus root `mobility_assist`).
* **Filesystem Layout (`<archiveRoot>/avatars/` & `<archiveRoot>/accessories/`):**
  ```text
  /avatars/<avatar-slug>/
    ├── avatar.json             # Portable avatar recipe (species, colors, blendshapes, equipped accessories)
    └── model.vrm (or .glb)     # Optional custom Blender / VRM base mesh
  /accessories/<accessory-slug>/
    ├── accessory.json          # Target socket, transform offsets, tintable slots, author & license
    └── mesh.glb                # Human-authored glTF 2.0 3D asset
  ```
* **Motion Driver Decoupling (Flat-Screen + Full-Body VR IK):**
  * **Flat-Screen / Handheld (Steam Deck):** Drives `SkeletonProfileHumanoid` via `AnimationTree` locomotion + smooth head/eye `LookAtModifier3D`.
  * **VR (Meta Quest / Steam Frame via OpenXR):** Drives the identical skeleton via Godot 4.8 native core IK (`TwoBoneIK3D`, `FABRIK3D`, `LookAtModifier3D`) for full arms, elbows, shoulders, spine lean, and procedural/tracked legs & feet, hiding only the local first-person head mesh while preserving mirrors and remote visibility.
* **Hardware-Agnostic Eye & Face Tracking:** Facial morph targets standardize on **ARKit 52 / Unified Expressions** (covering gaze, blinks, mouth visemes, brows, cheeks, plus optional anthro ear/muzzle expressions). A single `FaceExpressionDriver` interface accepts live sliders/procedural blink/mic lip-sync on flat-screen and OpenXR face/eye tracking on VR headsets with zero changes to avatar files.

### 7.1b Single-Asset Cross-Platform Guarantee (Zero Platform-Split Uploads)
To avoid the fragmented PC vs. Android/Quest vs. iOS build split seen in legacy AssetBundle-based platforms, every *Loci* avatar, accessory, and world pack ships as **one canonical platform-neutral file** (`.vrm` / `.glb` + JSON manifest) whose Freenet content hash is identical across every OS and headset:
1. **Engine-Provided Cross-Platform Shader Library:** User assets declare standard material properties (base color, brushstroke texture, glow mask, outline tint) rather than platform-locked compiled shaders; the *Loci* client renders them via built-in cross-platform shaders (`LociToon`, `LociPainterly`, `LociHolo`, `LociFoliage`, `LociWater`) maintained across Mac, Windows, Linux, Steam Deck, Quest/Android, iOS, Apple TV, and Web.
2. **Universal Textures & Receiver-Side Quality Scaling:** Assets use universal open textures (PNG/WebP or **KTX2 / Basis Universal**). Each client selects a hardware quality tier (`Desktop High`, `Balanced / Handheld`, `Mobile / Standalone VR`) that automatically scales texture resolution, applies mesh LOD simplification, and adjusts shadows/bloom/distant SpringBones from the same source file.
3. **Portable Interactivity:** World triggers, doors, reading nook portals, and mini-games use declarative JSON rules or sandboxed WebAssembly—never OS-specific native binaries.
4. **Friendly Performance Badges (No Platform Walls):** Assets display lightweight **Light / Standard / Heavy** metrics (triangle count and texture memory) so lower-power devices can auto-scale smoothly without splitting users into separate PC-only vs. mobile-only rooms.

### 7.2 Layered P2P Metaverse Networking (Offline -> Private -> Public)
Every layer uses the right transport for its latency budget while keeping all user data content-addressed and transport-agnostic:
1. **Layer 0 — Offline / Local Disk (0 ms):** Personal Heart Library, UDC Mind Tiles, courses, flashcards, avatars, accessories, and cached community worlds run 100% offline.
2. **Layer 1 — Freenet Backbone (Decentralized Persistence & Discovery):** Serverless hosting and discovery for community UDC Environment Packs, Avatar/Accessory Packs, public Commons directories, async world state/lore, and session rendezvous tickets—staying online even when individual peers shut down.
3. **Layer 2 — Real-Time Direct P2P (`iroh` QUIC & WebRTC, 20–60 ms):** Once peers connect for a **Private Invite-Only Session** (enforced by mutual Ed25519 allowlists) or an opt-in **Public Commons Session** (discovered via Freenet), real-time 30–90 Hz full-body IK/pose deltas, eye/face tracking weights, Opus spatial voice chat, and synced study objects stream directly peer-to-peer.
4. **Layer 3 — Reticulum / LXMF (Off-Grid / Resilient Mode):** Lightweight text/progress/profile-card sync over local mesh or LoRa links when global internet is unavailable.
5. **Sovereign Safety & Moderation:** Private sessions reject unpaired peers cryptographically; public sessions rely on client-side controls (instant mute/block, safe fallback avatar toggle, and opt-in community-curated portal directories) with zero corporate gatekeepers.

### 7.3 Open Presence Enhancers, Semantic Haptics & Multi-Surface Continuum
Anamnesis & *Loci* are built as an open **Oasis for learning and creation**—where **learning and creation *are* the play**—running naturally across every device a learner carries while embracing full-immersion presence hardware:
* **Hardware-Agnostic Presence Input Layer:**
  * **Full-Body Tracking (FBT):** Native OpenXR tracker roles + open **OSC tracker streams** supporting **SlimeVR**, **FluxPose**, Vive/Tundra, and DIY IMU/magnetic trackers mapped cleanly to `SkeletonProfileHumanoid`.
  * **Hand & Finger Tracking:** Native `XR_EXT_hand_tracking`, optical headset hand tracking, Index controllers, and **OpenGloves / LucidVR** finger curl & splay streams.
  * **Omnidirectional Locomotion:** Pluggable `LocomotionInputDriver` supporting **KAT VR**, **Virtuix Omni One**, natural arm-swing, wheelchair push-rim gestures, and standard controller/WASD movement.
* **Semantic Haptic & Tactile Event Bus (`HapticEvent`):**
  * Tools, lessons, and *Loci* world events emit hardware-agnostic semantic cues (`tile_materialize_thump`, `edge_snap`, `surface_texture`, `fabric_tension`, `note_strum`, `mastery_pulse`, `ambient_rain`, `impact_cue`) translated on demand by optional device drivers:
    * **Force-Feedback / Finger Haptics:** **LucidVR / OpenGloves** (feel Blender bevel edges, CAD snap detents, sewing fabric tension, `fee[dB]ack` strings, anatomy layers).
    * **Vibrotactile Suits:** **bHaptics** (vest, sleeves, gloves, and visor spatial cues & celebration pulses).
    * **EMS Sensation Suits:** **OWO** (surface textures, wind/rain, or opt-in tactile/pain cues — strictly gated by explicit user opt-in, per-zone intensity ceilings, and an instant emergency kill-switch).
    * **Audio-Tactile Sub-Bass Channel (LFE Bus):** Dedicated 20–120 Hz tactile audio bus for **Woojer** vests/straps and **ButtKicker / bass shakers** so desktop, VR, and seated/wheelchair learners physically feel *Loci* tiles descending into place, the Heart Library core, and live music.
* **Multi-Surface Continuum (Watch → Phone → AR Glasses → Desktop → Full VR):**
  * **Watch:** Glanceable 15-second FSRS micro-cards, streak ring, and gentle wrist haptic study reminders.
  * **Phone:** Offline micro-study, pronunciation practice, photo-to-flashcard capture, and OpenStreetMap field surveys.
  * **AR Glasses / Passthrough XR:** Real-world spatial flashcards & creation overlays (language labels on physical objects, sewing seam allowances on fabric, breadboard pinout labels).
  * **Desktop / Handheld (Steam Deck):** Full 2D Library of *Loci* + 3D explorer + companion bridges + Woojer/ButtKicker sub-bass haptics.
  * **Full VR + Presence Gear:** Embodied open metaverse where curiosity, mastery, and creation feel deeply playful, tactile, and addictive for all the right reasons.

---

## 8. Universal Portable Identity, Neighborhoods & Public Feeds (`v1.2`)

To build a truly user-friendly open ecosystem across **2D GUIs**, **3D *Loci***, **Freenet**, and **Reticulum**, identity and social data stay completely decoupled from any single server or client app:

### 8.1 One Portable Root Identity (`did:key` + Ed25519)
* Because **W3C `did:key` (AT Protocol / Bluesky)**, **`iroh`**, **Freenet**, and **Reticulum / LXMF** all share **Ed25519** cryptography, each learner holds one local **Root Identity** backed up via a human-friendly recovery phrase or QR code (never exposing raw crypto hashes in everyday UI).
* One profile (`displayName`, `bio`, `avatarRef`, `udcInterests`, optional verified `@handle` links to Bluesky / Fediverse) travels seamlessly across every compliant Freenet, Reticulum, and *Loci* app.

### 8.2 Neighborhood Servers (River/Fluxer-Style) & Public Feeds (AT-Proto-Inspired)
* **Portable Signed Social Records (`<archiveRoot>/state/posts.jsonl`):** Append-only JSONL records modeled after AT Protocol Lexicons (`"collection": "org.anamnesis.feed.post"` for public Bluesky-style timeline posts, `"collection": "org.anamnesis.neighborhood.message"` for Fluxer/Discord/River-style community channel messages):
  ```json
  {
    "id": "post_0193...",
    "collection": "org.anamnesis.feed.post",
    "channel": "public",
    "authorDid": "did:key:z6Mk...",
    "authorName": "Elaina",
    "udcCode": "811.112.2",
    "text": "Just finished M1 Noun Gender in German Foundations!",
    "createdAt": "2026-12-14T14:15:00Z"
  }
  ```
* **Decentralized Transport Mapping:**
  * **Public Feeds:** Hosted serverlessly as signed personal repositories on **Freenet** contracts and mirrored as lightweight text over **Reticulum LXMF** off-grid.
  * **Neighborhood Servers:** Hosted as **River-style Freenet WebAssembly room contracts** (channels, threads, invites, zero hosting bills) with live voice/VR presence handed off directly to **`iroh` QUIC / WebRTC**.
* **Homes → Reading Nook → Library of Loci:** Personal homes can drop into community Neighborhoods; sitting in a home's Reading Nook transitions seamlessly into the learner's private **Library of Loci** while keeping their **In-World 2D Holo-Tablet** (`Tab` / VR wrist gesture) synced live with the 2D Desktop App.

---

## 9. Modular On-Demand Tool Plugins & Companion Bridges (`v1.2`)

Anamnesis keeps the base installer lightweight and zero-bloat by shipping **zero pre-installed external creative/engineering toolsets**. Tools like Blender, Godot, FreeCAD, Krita, or VSCodium are packaged as portable, shared plugins installed strictly **on demand** (either bundled inside a downloaded course or installed manually by the learner):

### 9.1 Zero-Bloat Layout & Shared Course Dependencies
```text
<archiveRoot>/
├── plugins/                                    # Empty on fresh install; populated only on demand
│   └── org.anamnesis.tool.blender/
│       ├── plugin.json                         # Plugin manifest (modes, capabilities, license)
│       └── anamnesis_blender_bridge.py         # Optional companion add-on for external Blender 4.x
└── courses/<course-slug>/
    ├── course.json                             # Declares optional `"requiresPlugins": [...]`
    └── plugins/<plugin-id>/                    # Optional course-bundled plugin promoted once to root `plugins/`
```
* **Course Promotion & Cross-Course Reuse:** When a learner downloads a course carrying `<course>/plugins/<plugin-id>/` or declares `"requiresPlugins": [{ "id": "org.anamnesis.tool.blender", "minVersion": "1.0.0", "optional": false }]`, Anamnesis promotes the plugin once into `<archiveRoot>/plugins/<plugin-id>/`. Other courses reuse that shared installation without duplicating assets, and learners can launch installed plugins **standalone** outside any course.
* **Two-Mode Hybrid Architecture:**
  * **`spatial-workbench`:** Native Godot 4 / OpenXR interactive 3D practice benches inside *Loci* (for tactile VR & flat-screen manipulation without platform-split builds).
  * **`companion-bridge`:** Loopback telemetry & asset hot-reload bridge (`POST http://127.0.0.1:47291/api/v1/plugins/telemetry`) connecting external full-power desktop software (such as Blender, FreeCAD, Krita, or VSCodium) straight to `state/events.jsonl` and `loci-godot/assets/models/`.

### 9.2 1-to-1 Tool Parity & VR Ergonomics Standard
Every `spatial-workbench` plugin inside *Loci* MUST preserve **1-to-1 muscle memory** with its upstream open-source desktop software so learners can move effortlessly between in-world spatial learning and full external desktop tools:
* **Identical Mode Hierarchy & Terminology:** Keep upstream mode names and mental models verbatim (e.g., Blender's `Object`, `Edit`, `Sculpt`, and `Texture Paint` modes; `Vertex` / `Edge` / `Face` selection; `Extrude`, `Inset`, `Bevel`, `Loop Cut`, and `Knife`).
* **Matching Iconography & Toolbar Ordering:** Reuse or faithfully mirror upstream tool icons (honoring upstream open licenses such as GPL/CC-BY-SA where applicable) and preserve the general left-to-right / top-to-bottom ordering of tools so learners recognize every control immediately when opening the desktop app.
* **Upstream Hotkeys on Flat-Screen + Spatial Ergonomics in VR:** Support upstream keyboard shortcuts on desktop/flat-screen (e.g., `G` Grab, `R` Rotate, `S` Scale, `E` Extrude, `I` Inset, `Ctrl+B` Bevel, `Ctrl+R` Loop Cut, `K` Knife, `Tab` Edit Mode toggle), while adapting spatial layout for VR and handheld controllers (floating curved tool racks, wrist/hand radial palettes, two-handed scale/orbit, and direct tactile grab/pull handles) rather than cramming flat 2D desktop menus into 3D.
* **VR-First Implementation Rule (`native-vr-workbench` vs. `spatial-window-fallback`):** Anamnesis rejects lazy "floating rectangle in VR" ports wherever true 3D/tactile interaction is possible. Every spatial, creative, musical (`fee[dB]ack`), CAD/BIM (`FreeCAD`, `Bonsai`, `KiCad`, `OrcaSlicer`), OpenStreetMap cartography, sewing (`AC9` / `Seamly2D`), or science (`Z-Anatomy`, `Avogadro`, `Stellarium`) plugin targets a full **native VR implementation (`vrStrategy: "native-vr-workbench"`)** inside *Loci*. Floating desktop windows (`vrStrategy: "spatial-window-fallback"`) are strictly temporary fallbacks for tools whose native VR workbench is not yet built or for purely 2D/text utilities.

### 9.3 Seamless Round-Trip Project File Sharing (Zero Platform Fracture)
To let projects move seamlessly between *Loci*'s in-world `spatial-workbench` (across PC, Mac, Steam Deck, Quest VR, and mobile) and full external desktop software without splitting mobile vs. desktop builds:
* **Open Universal Project Bundles:** Because binary desktop formats like `.blend` are tightly coupled to internal C memory structures and specific software versions, `spatial-workbench` plugins save human-readable, cross-platform open project bundles inside `<archiveRoot>/projects/<project-slug>/`:
  * **3D Modeling (Blender parity):** `<project>.glb` (universal glTF 2.0 mesh, materials, armature, animations) paired with `<project>.modifiers.json` sidecar storing non-destructive modifier stacks (`Mirror`, `Bevel`, `Subdivision`, `Array`, `Solidify`), object collections, pivot origins, and material slot metadata.
  * **CAD / Parametric (FreeCAD parity):** `<project>.step` + `<project>.glb` preview + `<project>.params.json` sketch/constraint parameters.
  * **2D / Texture Painting (Krita parity):** `<project>.kra` / layered `.png` textures + `<project>.layers.json`.
  * **Garment & Pattern Drafting (`UDC 687.016` — AC9 Cloth Sim / Seamly2D / Blender parity):** `<project>.dxf` / `<project>.svg` (2D sewing pattern pieces, seam allowances, grainlines, darts ready for real-world cutting or cross-tool import) + `<project>.glb` (draped 3D garment mesh wearable on *Loci* VRM avatars) + `<project>.fabric.json` (fabric weight/stretch/bending presets, stitch seam pairs, and measurement profile).
  * **Game / Scene Authoring (Godot parity):** Native `.tscn` / `.gd` / `.tres` text resources directly shareable with desktop Godot.
* **Capability-Aware Fallbacks:** Tool plugins may declare optional `supportedOs`, `hardwareRequirement`, and `fallbackPluginId` (for instance, `org.anamnesis.tool.ac9-cloth` requiring Windows + NVIDIA CUDA points macOS/Linux/CPU learners to cross-platform `org.anamnesis.tool.seamly2d` operating on the exact same open `.dxf` + `.glb` pattern bundle).

### 9.4 Unified Open-Source Ecosystem (Single Account & Cross-App Project Handoff)
To give free and open-source software a seamless, connected experience across apps and devices without corporate lock-in:
* **One Unified Identity & Streak Across Every Tool:** Companion add-ons query `GET http://127.0.0.1:47291/api/v1/ecosystem/handoff` to share the active learner's profile, portable `did:key` identity, and `events.jsonl` streak with zero separate logins.
* **1-Click Cross-App Project Handoffs:** Both desktop companion plugins and *Loci* VR workbenches advertise open `handoffFormats` and `handoffTargets` so a project flows directly from app to app in 1 click:
  * **Engineering & 3D Printing:** `KiCad` (`.step`/`.glb`) → `FreeCAD` / `OpenSCAD` (`.3mf`/`.step`) → **`OrcaSlicer`** (preferred) or `PrusaSlicer`.
  * **Architecture & Accessibility:** `LibreCAD` (`.dxf`) → `Bonsai` OpenBIM (`.ifc` + `.glb`) / `Sweet Home 3D` → **1:1 Human-Scale & Wheelchair-Clearance VR Walkthrough** inside *Loci*.
  * **Sewing & Wearable Avatars:** `Seamly2D` / `Inkscape` (`.dxf`/`.svg`) → **`AC9 Cloth Sim`** or Blender Sewing Springs (`.glb` + `.fabric.json`) → *Loci* VRM Avatar Wardrobe & IRL pattern printing.
  * **Music & Performance:** `MuseScore` (`.musicxml`/`.mid`) ↔ **`fee[dB]ack`** (3D VR note highways & live MIDI/audio detection) ↔ `Ardour`.
  * **Cartography & Worldbuilding:** **`OpenStreetMap`** + JOSM (`.osm`/`.geojson`/`.gpx`) ↔ `QGIS` (`.glb` terrain) → *Loci* 3D Cartography Table & `Blender`.
  * **Sciences & Open Anatomy:** **`Z-Anatomy`** (`.glb`), `Avogadro 2` (`.mol`/`.glb`), `Stellarium`, and `Manim` rendering directly in room-scale VR with spatial FSRS flashcards.
* **1-Click Two-Way Companion Sync:** When a learner opens a project on desktop via the `companion-bridge` add-on (e.g., `anamnesis_blender_bridge.py`), the bridge imports `<project>.glb` and reconstructs its non-destructive modifiers, collections, and origins from `<project>.modifiers.json`. Saving in the desktop app updates both the native file (e.g., `.blend`) and the synced `.glb` + sidecar bundle so the exact same project immediately hot-reloads in *Loci* across desktop, handheld, and standalone VR headsets.
