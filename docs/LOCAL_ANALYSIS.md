# Local Course Analysis — Design Note

**Status:** Tier 1 (deterministic), Tier 2 (multilingual embeddings), and Tier 3 (opt-in local LLM) implemented (`core/src/analysis.rs`, `desktop/src-tauri/src/onnx_embed.rs`, `desktop/src-tauri/src/llm_bridge.rs`)
**Boundary:** `VISION.md` item 4 (Optional, local-first analysis of shelved courses to organize them within Loci) + `SPEC.md §5` Tier 3.

> **Normative tier rules:** [`docs/ANALYSIS_TIERS.md`](./ANALYSIS_TIERS.md) — precedence
> `native` = `user` > `tier3` > `tier2` > `tier1`, and `origin` on every generated record. Read it before
> touching `core/src/analysis.rs` or `state/library-analysis.json`.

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
- PDFs — filename + text layer via `pdf.rs` (`pdf-extract`); scanned/image-only pages need OCR (not included).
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

See [`docs/PRACTICE_AND_INDEXING.md`](./PRACTICE_AND_INDEXING.md) for the full shared local stack:
- **One** on-demand ONNX runtime plugin (`org.anamnesis.runtime.onnx`) hosting multilingual embeddings (Tier 2), quiet idle PDF + video slide/whiteboard OCR, Silero VAD, STT (live turns + background `.vtt` transcript generation), Piper TTS (real-time read-aloud + consented character voice packs), and phoneme pronunciation scoring.
- **One** opt-in, disabled-by-default local sidecar (`org.anamnesis.runtime.llm`, `llama-server` or user's existing Ollama / homelab `/v1/chat/completions` endpoint) shared across Tier 3 structure suggestions, messy worksheet rescue, diagnostic feedback, and dialogue bridging.
- Pure-Rust traits and Rung-1 contracts live in `core/src/practice.rs`.

## What exists / doesn't

| Exists | Missing |
| :--- | :--- |
| UDC classify + heading math (`classification.rs`) | anything embedding/LLM (grep confirms none) |
| Tier 1 deterministic overlap (`analysis.rs`) + PDF text (`pdf.rs`) | PDF OCR (scanned pages) |
| course/quiz `concepts` fields in schema | concept / prerequisite graph + its storage |
| lesson order, events, `unlock_concepts` | learner language setting |
| | `lociJourney` parser |

## First slice (deterministic only — implemented)

- Build a read-only **catalogue index** from existing metadata + text: course id, UDC, concepts, lesson titles/order, lesson notes/transcripts, quiz question/option/feedback text, and PDF filenames.
- Compute overlap candidates from: shared UDC prefix, shared concept tags, simple term overlap across all of the above.
- Term scoring: **IDF-weighted Jaccard similarity** (0–100) — rare shared terms count more, terms in every course are ignored. Stopwords (EN + DE), URLs, pure numbers and digit/letter glue are filtered; AppleDouble `._*` files are skipped.
- Output: a small JSON list of candidate pairs with the reason + evidence. No content writes; no model.
- Tests: a fixture where two courses share "noun gender" → the pair appears; unrelated → it doesn't.
- **Acceptance:** candidate pairs are explainable; read-only content is untouched.
- CLI: `cargo run -p anamnesis-core --example overlaps -- <archive_root>` (and `--example pdfdump -- <file.pdf>`).

**First real run (PortableSSD, 5 German courses):** no course has a UDC code or concept tags, so the structural signals were empty and only the (weak) term signal fired — top pairs A2↔B1 (17), A1↔A2 (13), A1↔B1 (8). Needs real tags before this becomes trustworthy.

**Lesson-level (implemented):** `build_lesson_catalog` + `compute_lesson_overlaps` — per-lesson term sets (title, notes/transcript, quiz, PDF text), IDF-weighted Jaccard, cross-course only, same-source-host pairs skipped. Top 200 returned.
**Series (implemented):** `detect_series` groups by `sourceUrl` host (fallback: normalized title stem) and orders by CEFR token (A1 < A2 < B1…), else trailing number, else `unknown` (alphabetical). Commands: `get_lesson_overlaps`, `get_course_series`.

**Single read pass:** `build_catalogs` does one `scan_courses` and one `collect_lesson_signals` per
lesson; that one result feeds the course catalogue, lesson catalogue, text cache, keywords and
the book page map. Book-like PDFs are read with `extract_pages` inside that same pass (returned
as `BookSource`) instead of being extracted again. `build_catalog` / `build_lesson_catalog` are
thin views over `build_catalogs`. PortableSSD refresh: ~1m48 → ~54 s cold.

**Fingerprint cache:** each lesson entry stores `sourceFingerprint` = SHA-256 of its folder's
file metadata (relative path, size, mtime; no file reads), plus `concepts`. On the next refresh,
a matching fingerprint reuses the cached `text` and re-tokenises it instead of re-reading
`lesson.md`/quizzes/PDFs. Any added/removed/resized/re-touched file changes the fingerprint and
forces a full re-extraction. Warm refresh: ~54 s → **~13 s**; cold and warm outputs are identical.
Bump `TEXT_CACHE_SCHEMA_VERSION` when the extracted text or fingerprint rules change.

**PortableSSD lesson/series result:** series → `germanyfastlane.com`: a1, a2, b1 (cefr); `learn.germanwithlaura.com`: german-foundations, unlocking-german-grammar (unknown order — no level/number). Lesson matches (top 200, same-series excluded) are all German Foundations ↔ Speedy pairs, but top hits are generic ("practice", "welcome") and the expected grammar pair (GF "What is noun gender?" ↔ A1 "Noun Genders and Articles") misses — singular/plural (`genders` vs `gender`) + boilerplate. Needs stemming/boilerplate filter or Tier 2 embeddings.

**Tuning round 2:** light plural stemming (`genders` → `gender`, `articles` → `article`) + boilerplate stopwords (welcome, bonus, practice, exam, dictation, speaking…). Re-run: still generic top hits (Welcome ↔ Speaking Exercise, 23) — the gender pair still not in top 200. Deterministic term overlap has plateaued; Tier 2 embeddings look necessary for topic-level meaning.

## Persisted analysis (editable)

`refresh_library_analysis(archive_root)` writes **`<archive_root>/state/library-analysis.json`**:

| Field | Contents |
| :--- | :--- |
| `schemaVersion`, `generatedAt` | version + timestamp |
| `series[]` | `{ key, label, orderedBy, courseIds, origin }` |
| `courses[]` | `{ courseId, title, sourceHost, cefrLevel, seriesKey, seriesPosition, seriesSize, keywords, udcAssignment: { code, label, origin }, levelHints, inferredLevel, inferredLevelScore, levelSignals, startLesson, endLesson, origin }` |
| `courseOverlaps[]`, `lessonOverlaps[]` | the ranked candidate pairs (field-weighted Ruzicka Jaccard + headline bigrams + concept tags) |
| `bookMappings[]` | `{ courseId, bookTitle, bookFile, pageCount, assignedPages, coveragePercent, lessons: [{ moduleId, lessonId, lessonTitle, ranges: [{ start, end, avgScore }] }] }` — 1-based inclusive page ranges (with monotonic syllabus continuity + 1-page gap bridging) |
| `lessonKeywords[]` | `{ courseId, moduleId, lessonId, keywords }` — top 8 TF-IDF + headline-weighted terms/bigrams per lesson |
| `lessonBookPages[]` | `{ courseId, moduleId, lessonId, bookFile, pages: [{ start, end, avgScore }] }` — flat lesson → book-page index |
| `topicIndex[]` | `{ term, lessons: [{ courseId, moduleId, lessonId, lessonTitle, rank }], origin }` — inverted keyword index from `lessonKeywords` |
| `termDf` | `{ origin, courseCount, lessonCount, course: { term: n }, lesson: { term: n } }` — document frequency per term (stable BTreeMap order) |
| `candidatePairs[]` | `{ courseAId, courseATitle, moduleAId, lessonAId, lessonATitle, …B…, score, sharedTerms[], sameCourse, origin }` — each lesson's top cross-course + same-course lexical neighbours, deduplicated |
| `conceptEdges[]` | `{ from, to, kind: "prerequisite", supportingCourses[], evidence, origin }` — transitively reduced prerequisite arrows seeded from consistent syllabus order (`origin_rank`-merged) |
| `lessonConceptLabels[]` | `{ courseId, moduleId, lessonId, familyKey, familyTitle, icon, evidence, origin }` — concept territory labels refined across `tier1` → `tier2` (semantic neighbor/prototype snap) → `tier3` (quote-grounded title polish), strictly `origin_rank`-merged (`native = user > tier3 > tier2 > tier1`) |

**Tiered provenance, higher precedence is never overwritten:**
`native` = `user` > `tier3` (LLM) > `tier2` (embeddings) > `tier1` (this deterministic pass).
Every series carries `origin: "tier1" | "tier2" | "tier3" | "user" | "native"`; a refresh only replaces
records whose `origin` rank is ≤ its own producer tier (`tier1` today).
To hand-sort: edit `courseIds` (and optionally `label`), set `"origin": "user"` (and
`"orderedBy": "user"`). Commands: `refresh_library_analysis`, `get_library_analysis`;
CLI: `cargo run -p anamnesis-core --example overlaps -- --write <archive_root>`.

**`native`** is the hand-authored value of an Anamnesis-native course (`sourcePlatform:
"anamnesis"` or `"native"`): same rank 4 band as `user`, never overwritten by a machine tier.
A user may override it, but only after a warning (`user_edit_needs_warning("native")`).

**Every generated record carries `origin` ("tier1" today)** — `courses[]`, `courseOverlaps[]`,
`lessonOverlaps[]`, `bookMappings[]`, `lessonKeywords[]`, `lessonBookPages[]`, `topicIndex[]`
(plus `candidatePairs[]` and the `termDf` object; as well as each `series`).
`inferredLevel` / `levelHints` / `keywords` fall under their
course record's `origin`. `udcAssignment.origin` is sourced as:
`user` (state/classifications.json) > `native` (native course's own label) / `course.json`
(imported course's author label) > `tier1` guess.

**Book → lesson page ranges (Tier 1):** a "book" is a PDF asset on a lesson whose title says
book/workbook (e.g. "SpeedyGerman A1 Exercise Book"). Pages are extracted with
`pdf::extract_pages`, matched to same-course lessons by IDF-weighted Jaccard, and consecutive
winning pages are merged into ranges (min page score 18). PortableSSD result: A1 book 199 pages →
46 lessons; A2 144 → 36; B1 79 → 12. Spot-check: A1 "The German Alphabet" = pages 3–4,
"Personal Pronouns (Nominative)" = 13–17, A2 "Past Tense (regular verbs)" = 3–6.
Coverage: A1 179/199 (90%), A2 128/144 (89%), B1 57/79 (72%).

**UDC assignment:** `udcAssignment` is resolved on refresh: a `user` override in
`state/classifications.json`, else the course's own `course.json` classification, else the
**lowest-priority tier1 guess** (`suggest_udc_for_course`). On PortableSSD all five courses
get the tier1 guess `811.112.2` German Language. The guess never overwrites `course.json`;
the Courses view's existing auto-suggest is the same fallback. `levelHints` = CEFR tokens
found in lesson titles (a1 `[A1]`, a2 `[A2, A1]`, b1 `[B1, A2]`). `startLesson`/`endLesson`
are first/last-lesson pointers. `avgScore` is the mean per-page similarity in a range.

**Topic index:** `topicIndex[]` inverts the top-8 `lessonKeywords` (term → lesson refs with
their keyword `rank`), sorted by number of lessons then alphabetically. Searchable topics such
as "gender" now point back at the lessons that list them. Same tier1 keyword source — noisy
in the same places (see the keyword caveat).

## Tier 2 handoff (built by Tier 1, saved on refresh)

`refresh_library_analysis` also writes **`<archive_root>/state/analysis-text-cache.json`**
(compact JSON; `load_text_cache()` reads it):

```
{ schemaVersion, generatedAt, origin,
  lessons:   [{ courseId, moduleId, lessonId, concepts, sourceFingerprint, contentHash, text }],
  bookPages: [{ courseId, bookFile, page, contentHash, text }] }
```

- `text` = lesson title + URL-stripped `lesson.md` + quiz question/option/feedback + PDF text
  (one entry per lesson); `bookPages` = cleaned text for every page of the detected books.
- `contentHash` = SHA-256 hex of that text. Reuse it to skip re-embedding unchanged lessons /
  avoid re-reading lessons, quizzes and PDFs (which is the expensive part of a refresh).
- `sourceFingerprint` = the cache key (lesson-file metadata hash, see "Fingerprint cache");
  `concepts` = quiz-derived concepts restored on a cache hit (schema v4).
- `termDf` (in `library-analysis.json`) is the document-frequency table we already compute:
  gives Tier 2 an IDF/sparse baseline without recomputation.
- `candidatePairs[]` is the Tier 1 → Tier 2 shortlist: each lesson's top-5 lexical neighbours
  (same or other course: `sameCourse`), deduplicated. Tier 2 can
  embed/rerank these instead of comparing all ~N² lesson pairs.
  PortableSSD: 1,502 pairs, 418/446 lessons covered (the 28 uncovered are mostly dictation
  lessons with no usable terms). 909 pairs are same-course (`sameCourse: true`).
  (Coverage counts use the module-aware key: `a1` repeats the lesson id
  `01_SpeedyGerman_A1_Course` in two modules.)

**Level inference (a guess, not fact):** for a course with no title level, weight courses
that have a known CEFR title by term similarity (IDF-weighted Jaccard), take the
weighted-average rank → `inferredLevel`; `inferredLevelScore` = average similarity to the
known-level courses. PortableSSD: german-foundations → **A2, score 3 (very weak)**;
unlocking-german-grammar → no signal. It does not reorder series (`orderedBy` stays
`unknown`). Needs the semantic tier to be trustworthy.

**Human-readable summary:** refresh also writes `<archive_root>/state/library-map.md`
(series order, start here, book page guide, course/lesson overlaps, level guesses).

## Open questions / UNVERIFIED

- How good are overlap/prerequisite guesses? Needs a hand-checked sample of real courses.
- Which multilingual embedding model (quality vs size) for German?
- Where do suggestions live (new `state/` file? UI placement?) and how are they reviewed?
- How do we measure "level" inference?
- Hardware thresholds for the model presets.
- Does the LLM reliably emit faithful JSON? Validate, retry, reject.

## Out of scope for now

No cloud calls, no automatic edits to `course.json`, no auto-generated lore, no new UI until the signals are proven.
