---
type: guide
id: style-guide
title: "Loci Aesthetic & Environment Style Guide"
canon_status: draft
author: ""
license: CC-BY-SA-4.0
ai_generated: false
---

# Loci Aesthetic & Environment Style Guide

> **Aesthetic Target:** *Solarpunk with a cyberpunk edge within a cozy dream.*
> **Purpose:** Keep community-created environments, characters, UI, and audio feeling like one cohesive, welcoming world as the map of *Loci* grows across every UDC branch.
> **Visual Moodboards:** See [[00_Reference_Art_Board|Reference Art & Moodboards]].

---

## 1. Core Creative Pillars
- **The Heart (Your Personal Library of the Mind):** *(Describe the core feeling of stepping into your own digital-yet-cozy Library suspended inside the dream nebula.)*
- **Cartography of Possibility (Materializing Tiles):** *(Describe how tiles slowly fade and materialize into existence out of the glowing cosmic void/nebula as you map out each UDC branch.)*
- **Visiting, Digital Echoes & The Shared Commons:** *(Describe how visiting a friend's personal Library feels distinct from stepping into the Shared Commons, and how **Digital Echoes** shimmer on shared tiles—more vivid and solid when two learners are close in progress, more ghostly and starry when further apart.)*
- **Cozy Dream Tone:** *(What makes spaces feel warm, safe, inviting, and worth returning to every day?)*

## 2. Color Palette & Lighting
- **Signature Accent Palette (Cozy Spoopy + Cyberpunk Edge):**
  - Electric Cyan: `#17e8e2` (bioluminescent foliage, holo-books, cyber trim, starlight rays)
  - Hot Neon Magenta: `#f42eb1` (balcony neon strips, hair streaks, glowing mushrooms, magical accents)
  - Vivid Cosmic Purple: `#cc00ff` (dream nebula, pastel-goth magic, potion/crystal glow)
  - Deep Ink Black: `#000000` (crisp anime character outlines, techwear fabrics, deep night-sky contrast)
- **Visual Contrast Rule (*Legend of Korra* / Painterly Anime Style):**
  - **Environments (Painterly Backgrounds):** Hand-painted textures (visible brushstrokes, rich warm/cool gradients, matte `roughness: 0.85–1.0`, colored indigo/violet shadows, NO harsh outlines) blending lush overgrown solarpunk greenery & cozy wood/stone with bioluminescent mushrooms/lotuses and floating cyan/pink holograms.
  - **Characters (Anime & Kemono Cel-Shaded):** Crisp 2–3 band toon/cel shading (`DIFFUSE_TOON` / custom toon shader) + subtle dark ink outlines + clean smooth face normals so characters pop cleanly off painterly backgrounds.
- **Void / Nebula & Materialization Rules:** Deep starry cosmic indigo-violet nebula with soft cyan/magenta stardust motes; newly unlocked mega-hexes gently fade and solidify out of the dream sky.

## 3. Architecture, Nature & Technology Blend
- **Library Motifs:** *(Recurring architectural elements that tie every UDC wing back to the central Library)*
- **Living Elements:** *(Plants, water, glasshouses, organic shapes)*
- **Digital / Cyberpunk Touches:** *(Subtle glowing interfaces, floating call-number markers, tactile futurism)*

### 3B. Rolling Terrain, Winding Paths & Modular Biome Kits
* **No Flat Game-Board Tiles:** *Loci* worlds weave gently across a continuous elevation field (hills, alpine terraces, sheltered canyons, and luminous valleys) bridged by curved, lantern-lit walking trails instead of flat slabs.
* **Cohesive Districts & Natural Buffers:** Subjects span cohesive multi-hex districts that transition smoothly between natural and futuristic zones:
  * **`starlight_meadow`** — Rolling twilight meadows, warm stone trails, lanterns, and soft glowing wildflowers (bridges cleanly to any neighboring district).
  * **`alpine_terrace`** — Elevated solarpunk mountain slopes with timber-and-stone overlooks and cozy tiered gazebos (`y > 4.5 m`; borders meadows or skybridge passes, never abrupt urban skylines).
  * **`luminous_hollow`** — Sheltered valleys and canyon glades with reflective pools and bioluminescent flora (`y < -3.0 m`; borders meadows or skybridge passes).
  * **`skybridge_pass`** — Scenic arched gateways and spanning walkways bridging elevation shifts and separating rural groves from futuristic plazas.
  * **`prism_promenade`** — Sleek cyberpunk-solarpunk terraces trimmed with `#17e8e2` / `#f42eb1` / `#cc00ff` light ribs on outer high plateaus (always buffered from mountain villages or hollows by meadows or passes).
  * **`canopy_arcology`** *(Outer Frontiers Only, Ring 4+)* — Monumental covered solarpunk city clusters spanning multiple connected hexes deep along a branch. Built with **opaque dark-metallic lattice ribs and tiered structural rings** (never sealed glass snowglobes) framing a huge **circular open-sky oculus** draped in hanging greenery, crossed by elevated sky-bridges and anchored by calm lotus reflection pools below. Always buffered from inner/rural districts by `skybridge_pass` or `prism_promenade`.
* **Foundation Skirt Rule (for Blender Artists):** Extend the stone/timber base of every building, gazebo, lamp pedestal, and shrine **`0.5–1.5 m` below local `y = 0`** (while keeping the asset's origin at ground contact `(0, 0, 0)`) so props seat snugly into hillsides with zero floating corners.
* **Drop-In Biome Kit Folders:** Artists can override or extend any district kit in `loci-godot/assets/models/biomes/<district>/` (`lantern.glb`, `tree_01.glb`, `flora_01.glb`, `landmark.glb`, plus `oculus_ring.glb` and `sky_bridge.glb` for `canopy_arcology`).

## 4. Character Design Guidelines
- **Silhouette & Proportions:** *(Style notes so community-designed characters feel native to the same world)*
- **Wardrobe & Props:** *(Recurring visual language, badges, tools)*

## 5. Soundscape & Music Direction
- **Ambient Audio:** *(Cozy room tone, rain, library quiet, gentle hums)*
- **Music Policy:** *(100% human-composed music and sound effects only)*

## 6. Technical & Multi-Device Guidelines (Godot 4.8 + Blender)
- **Units & Scale (1 Blender Meter = 1 Godot Meter):**
  - **Player eye height:** `1.55 m` (capsule height `1.75 m`)
  - **Enclosed Library Rotunda:** `28.0 m` radius (`56.0 m` diameter), 3 stories (`6.2 m` story height, `19.2 m` wall height)
  - **Solarpunk 3-Hex Trefoil Garden:** 3 mutually touching `62.0 m`-radius hexagons meeting at `(0, 0, 0)` under the Library (`62.0 m` to the 3 inner coves, `124.0 m` to the 3 outer lobes), ringed seamlessly by **exactly 9** flush-butting UDC Mega-Hexes (`0°, 40.9°, 79.1°, 120°, 160.9°, 199.1°, 240°, 280.9°, 319.1°`)
  - **Giant Hexagonal Mind Tiles (100% Gapless Infinite Grid):** `62.0 m` corner radius (`124.0 m` corner-to-corner, `107.39 m` flat-to-flat, pointy-top with `rotation.y = 0` — zero gaps, zero overlaps forever!)
- **Blender Export Rules (`.glb` / `.vrm`):**
  - Export environments & props as **glTF 2.0 Binary (`.glb`)** with `+Y Up` enabled and `Apply Modifiers` checked.
  - Place each asset's object origin (`0, 0, 0`) at its **bottom center** (where it rests on the floor/ground) facing **`-Z` in Godot** (`+Y` forward in Blender).
  - Append `-col` to any Blender mesh name (e.g., `Desk_Base-col`) for automatic static physics colliders on import in Godot 4.
  - Drop replacement models into `loci-godot/assets/models/` (`library/`, `garden/`, `tiles/`, `props/`, `avatars/`, `accessories/`)—*Loci* automatically replaces graybox placeholders whenever a matching `.glb` or `.vrm` exists.
- **Open Avatar, Anthro & Accessory Rigging (VRM 1.0 / `SkeletonProfileHumanoid`):**
  - Rig both human and anthropomorphic animal avatars to Godot 4's **`SkeletonProfileHumanoid`** bone map so all flat-screen animations and Godot 4.8 native VR IK (`TwoBoneIK3D`, `FABRIK3D`, `LookAtModifier3D`) work interchangeably.
  - Name optional anthro physics chains clearly (`ear_l`, `ear_r`, `tail_01..05`, `wing_l`, `wing_r`, `jaw`) for `SpringBoneSimulator3D`.
  - Include **ARKit 52 / Unified Expressions** facial blendshapes (`eyeBlinkLeft`, `eyeBlinkRight`, `eyeLookInLeft`, `jawOpen`, `mouthSmileLeft`, `mouthSmileRight`, `browInnerUp`, etc.) for cross-platform VR eye/face tracking and flat-screen expression controls.
  - Target the 13 standard accessory sockets (`head`, `face_glasses`, `ear_l`, `ear_r`, `neck`, `chest`, `back`, `waist`, `tail_base`, `hand_l`, `hand_r`, `foot_l`, `foot_r`) with origin at the socket attachment point.
- **Spatial Flashcard Anchors:** *(Naming conventions for `Node3D` / `Node2D` anchor points listed in `location.md`)*
- **Desktop & Handheld (Steam Deck):** *(Target frame rate, controller-friendly sightlines, readable text scale)*
- **VR / AR (Meta Quest & Steam Frame):** *(Comfort scale, lighting bake guidelines, triangle/draw-call budgets)*

## 7. Strict Human-First Art & Lore Rule
- **Zero AI-generated art, 3D models, textures, music, voice lines, or lore.**
- All contributions must set `ai_generated: false` and include human creator attribution and an open license (`CC-BY-SA-4.0` or compatible).
