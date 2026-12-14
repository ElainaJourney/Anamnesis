---
type: guide
id: contributing-lore
title: "Contributing Lore & Environments to Loci"
canon_status: draft
license: CC-BY-SA-4.0
---

# Contributing Lore & Environments to *Loci*

This Obsidian vault (`world/loci/`) is the **singular source of truth** for the *World of Loci*. When a community-authored location, character, story beat, or 3D environment pack is approved, it becomes part of canonical *Loci* lore and interacts with the rest of the living world.

---

## Approval Lifecycle (`canon_status`)
1. **`inbox`** — Initial idea or work-in-progress placed in `world/loci/inbox/`.
2. **`draft`** — Structured using one of the templates in `world/loci/_templates/`, with a valid open UDC coordinate.
3. **`review`** — Submitted via Pull Request for continuity, style-guide alignment, and human-authorship review.
4. **`canonical`** — Approved and moved into `locations/`, `characters/`, or `story-beats/`. Now part of the shared world!

---

## How to Propose a New Addition
1. **Check the Map First:** Open [[00_Vault_Home]] and browse existing canonical locations and characters in your target UDC branch so your addition connects naturally.
2. **Use an Official Template:** Copy the matching file from `world/loci/_templates/`:
   - `location.md`
   - `character.md`
   - `story-beat.md`
   - `udc-wing.md`
   - `environment-pack.md`
3. **Assign an Open UDC Coordinate:**
   - Anamnesis uses the open **Universal Decimal Classification (UDC, CC BY-SA)**—never proprietary DDC.
   - Start with `0, 1, 2, 3, 5, 6, 7, 8,` or `9` (class `4` is vacant in UDC; languages live under `81` / `811`, e.g., `811.112.2` German).
   - You can subdivide as deeply as needed (`811.112.2'36`) or link two disciplines with `:` (`811.112.2:78`).
4. **Follow the Style Guide:** Align visuals and atmosphere with [[STYLE_GUIDE]] (*solarpunk with a cyberpunk edge within a cozy dream*).
5. **Confirm Human Authorship:** Set `ai_generated: false`, add your `author` handle, and confirm open licensing (`CC-BY-SA-4.0`).

---

## Review Checklist (For Maintainers)
- [ ] Confirmed 100% human-authored (`ai_generated: false`, no generative AI text/art/audio)
- [ ] Valid open UDC coordinate (`udc_code` / `udc_codes`) and clean `parent_location` link
- [ ] Matches the cohesive [[STYLE_GUIDE]] tone
- [ ] Connects cleanly with existing canonical lore without contradictions
- [ ] Frontmatter parses cleanly in `anamnesis-core` (`cargo test --workspace`)
