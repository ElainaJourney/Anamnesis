# Local Course Analysis — Design Note

**Status:** proposal · no code written yet
**Boundary:** `VISION.md` item 4 (Optional, local-first analysis of shelved courses to organize them within Loci) + `SPEC.md §5` Tier 3.

## Goal

After a learner shelves courses, help them see how the material relates:

- which courses and lessons overlap;
- how they could be studied together, or in what order;
- where that belongs on the World of Loci map;
- level matters — e.g. German noun gender and plurals come before the cases; nominative before accusative.

Constraint: opt-in, local-first, and it **organizes human material — never authors or replaces it**.

## Three tiers (do the cheap thing first)

| Tier | What it does | Needs a model? | Output |
| :--- | :--- | :--- | :--- |
| 1 — deterministic | shared UDC branch, shared `concepts` tags, lesson order | no | exact links + ordering seeds |
| 2 — embeddings | chunk text → vectors → nearest neighbours / clusters | one small multilingual embedding model | candidate overlaps |
| 3 — local LLM | read top candidates, extract structure: concepts taught, assumed prerequisites, level, with quotes | one multilingual instruct model, opt-in | reviewed suggestions |

Rule: **Tier 1 → Tier 2 → Tier 3.** The LLM is for nuance and explanation, not bulk comparison.

## Sources already in the archive

- `course.json` — `classification` (UDC code), course-level `concepts` (`core/src/spec.rs:38`), module → lesson order.
- `quiz.json` — question text, options, per-question `concepts` (`core/src/spec.rs:154`).
- `lesson.md` — notes; `## Video Transcript`; `## Resources` (`extension/lib/html-to-md.js:289-305`).
- PDFs — text extraction does not exist yet (new step).
- `state/events.jsonl` — what the learner has actually studied (optional signal).

**Gap:** the Thinkific scraper does not write `concepts` tags today (no `concepts` in `adapters/thinkific.js`), so Tier 1 may start sparse on existing archives.

## How "level" could be handled

1. **Order gives edges.** If lesson 1 teaches concept A and lesson 2 teaches B, propose `A → B`.
2. **Similarity clusters** merge the same idea across courses.
3. **LLM proposes prerequisites from the text**, with evidence:
   `{ "from": "de:grammar:nominative", "to": "de:grammar:accusative", "evidence": "…quote…" }`
4. Human confirms → stored as a **prerequisite graph** (concept → required concepts) in **state**, never by editing course content.
5. The map can then honour it: place the later concept further along the UDC branch and gate it (the location schema already has `unlock_concepts`, `core/src/loci.rs:65`).

**German example:** noun gender + plural first → nominative → accusative → dative → genitive. The graph is what lets the app say "accusative builds on nominative".

> Note: `lociJourney` is described in `SPEC.md §6` but no code parses it yet (grep finds no `.rs/.js/.gd/.svelte` reference) — mapping onto curated journeys is future work.

## Model & language

- **One** multilingual instruct model for all LLM tasks (extraction, suggestions, practice/feedback). Size preset by hardware (Light / Balanced / Quality), user override. Must cover the learner's language + the course language(s).
- **One** small multilingual embedding model for Tier 2. SPEC's `all-MiniLM-L6-v2` is English-centric — swap for a multilingual model if Tier 2 is built.
- Download on demand, **disabled by default** (SPEC Tier 3), one local adapter (Ollama / llama.cpp).
- The app has no language preference stored today (checked `config.rs`, `profiles.rs`, `App.svelte`) — a small setting would be needed.

## What exists / doesn't

| Exists | Missing |
| :--- | :--- |
| UDC classify + heading math (`classification.rs`) | anything embedding/LLM (grep confirms none) |
| course/quiz `concepts` fields in schema | PDF text extraction |
| lesson order, events, `unlock_concepts` | concept / prerequisite graph + its storage |
| | learner language setting |
| | `lociJourney` parser |

## First slice (deterministic only — safe to build)

- Build a read-only **catalogue index** from existing metadata: course id, UDC, concepts, lesson titles/order.
- Compute overlap candidates from: shared UDC prefix, shared concept tags, simple title/term overlap.
- Output: a small JSON list of candidate pairs with the reason + evidence. No content writes; no model.
- Tests: a fixture where two courses share "noun gender" → the pair appears; unrelated → it doesn't.
- **Acceptance:** candidate pairs are explainable; read-only content is untouched.

## Open questions / UNVERIFIED

- How good are overlap/prerequisite guesses? Needs a hand-checked sample of real courses.
- Which multilingual embedding model (quality vs size) for German?
- Where do suggestions live (new `state/` file? UI placement?) and how are they reviewed?
- How do we measure "level" inference?
- Hardware thresholds for the model presets.
- Does the LLM reliably emit faithful JSON? Validate, retry, reject.

## Out of scope for now

No cloud calls, no automatic edits to `course.json`, no auto-generated lore, no new UI until the signals are proven.
