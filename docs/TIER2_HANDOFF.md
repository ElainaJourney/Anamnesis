# Tier 2 handoff (embeddings)

**Purpose:** context for whoever implements Tier 2 (embeddings → nearest neighbours /
clusters) on top of the finished Tier 1 (deterministic) analysis.

## Where things stand

- Tier 1 is implemented and green: `cargo test --workspace --offline`,
  `cargo clippy --workspace --offline --all-targets` = **0 warnings**.
- Implementation: `core/src/analysis.rs` (catalogue + overlaps + series + book→lesson page
  mapping + keywords/topic index + term-df + candidate shortlist), `core/src/pdf.rs`
  (whole-file + per-page text), `core/examples/overlaps.rs` (CLI).
- No ML runtime exists yet — Tier 2 is greenfield.

## Tier 1 outputs (already generated on the archive)

Archive under test: `/Volumes/PortableSSD/Anamnesis`.

| Artifact | Contents |
| :--- | :--- |
| `state/library-analysis.json` (schema **3**) | `series`, `courses`, `courseOverlaps`, `lessonOverlaps`, `bookMappings` (book→lesson page ranges + coverage), `lessonKeywords`, `lessonBookPages`, `topicIndex`, `termDf`, `candidatePairs` |
| `state/analysis-text-cache.json` (schema **6**) | per-lesson `{ courseId, moduleId, lessonId, concepts, sourceFingerprint, contentHash, text, terms }`; per-book-page `{ courseId, bookFile, page, contentHash, text }`. **This is the embedding chunk source.** |
| `state/library-map.md` | human-readable summary |

## Non-negotiable provenance (read `docs/ANALYSIS_TIERS.md`)

```
native = user  >  tier3 (LLM)  >  tier2 (embeddings)  >  tier1 (deterministic)
  4       4        3               2                     1        (origin_rank)
```

- `origin_rank` in `core/src/analysis.rs` is the **single** precedence table; `merge_series`
  applies it. Do not re-implement it.
- Every generated record carries an `origin` field. **Tier 2 must emit `origin: "tier2"`** and
  must not overwrite `user`/`native`/`tier3` records; it may replace `tier1` results.
- A user edit to a `native` record warns first (`user_edit_needs_warning`).

## Tier 1 → Tier 2 handoff (already provided)

- `analysis-text-cache.json` — cleaned per-lesson text (title + URL-stripped `lesson.md` +
  quiz + PDF text) and per-book-page text, keyed by `contentHash` and `sourceFingerprint`.
- `candidatePairs[]` in `library-analysis.json` — each lesson's top-5 lexical neighbours
  (deduplicated). Note: use `candidatePairs` + `termDf` as a **sparse lexical signal for hybrid
  fusion (e.g. RRF)** rather than a hard candidate gate — Tier 2 should embed all unique lessons
  (keyed by `contentHash`) and run direct cosine top-K over all lesson vectors (`< 5–50 ms` on
  CPU for `500–5,000` lessons) so cross-lingual and synonym pairs with zero Tier 1 lexical
  overlap are still discovered.
- `termDf` — document-frequency table (course + lesson) for a sparse baseline.

## Pending decisions (confirm before coding)

1. **Runtime:** `fastembed-rs` (wraps ONNX Runtime via `ort`; on-demand model download +
   tokenizer) vs raw `ort` + a tokenizer crate.
2. **Model:** `intfloat/multilingual-e5-small` (covers German + English titles) vs
   `multilingual-e5-base` (bigger). SPEC nominally names English `all-MiniLM-L6-v2`; the
   design note says to swap to multilingual for German.
3. **Scope:** lesson-level first, direct all-lesson cosine top-K fused with Tier 1 lexical signals
   (`termDf` / `candidatePairs`), derive course-level as mean of lesson vectors.
4. **Packaging:** CLI/dev path first; bundle the `ort` native `.dylib` into the packaged
   desktop app later.

## Acceptance / stop condition

On the PortableSSD archive, Tier 2 must surface the known cross-series topic pair
(German Foundations "What is noun gender?" ↔ A1 "Noun Genders and Articles") **above** the
generic "welcome/practice" noise that defeated Tier 1. Must run offline/CPU on macOS arm64.

## Commands / environment

- Build/test: `cargo test --workspace --offline`, `cargo clippy --workspace --offline`.
- Re-run Tier 1: `cargo run -p anamnesis-core --example overlaps --offline -- --write "<archive_root>"`.
- Reading/writing `/Volumes/…` needs the session sandbox escalated (file policy denies it otherwise).
- Git identity for commits: `git -c user.name='Elaina' -c user.email='hi@HIs-MacBook-Pro.local' commit …`.
- `.DS_Store` is modified and intentionally left uncommitted.
