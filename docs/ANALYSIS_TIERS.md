# Analysis tiers & provenance — normative

**Read this before touching `core/src/analysis.rs` or any field in `state/library-analysis.json`.**

The library analysis is a ladder of cheap-to-expensive producers. Every record it writes carries an
`origin` saying **who made that assessment**. Precedence is non-negotiable:

```
native = user  >  tier3 (local LLM)  >  tier2 (embeddings)  >  tier1 (deterministic)
    4      4          3                     2                     1              (origin_rank)
```

| Tier | Producer | Needs a model? | Status today |
| :--- | :--- | :--- | :--- |
| `tier1` | deterministic: shared UDC branch, concept tags, term overlap, series tokens, book page text | no | **implemented** (`core/src/analysis.rs`) |
| `tier2` | embeddings: chunk → vector → nearest neighbours | small multilingual embedding model | **implemented** (`core/src/analysis.rs` + `desktop/src-tauri/src/onnx_embed.rs`) |
| `tier3` | local LLM: read top candidates, propose prerequisites/levels with quotes | local instruct model, opt-in | **implemented** (`core/src/analysis.rs` + `desktop/src-tauri/src/llm_bridge.rs`) |
| `user` | a hand edit by the learner | — | always allowed |
| `native` | the course's own hand-authored value, shipped with an Anamnesis-native course (`sourcePlatform: "anamnesis"` or `"native"`) | — | same top band as `user`; mechanism ready, no native course in the PortableSSD archive |

**`native` vs `user`:** both have rank 4. A user may still modify a `native` record, but the UI
must show a warning first (`user_edit_needs_warning(origin) == true` for `native`) because the
change replaces shipped author content. All other origins need no warning. `native` data is never
overwritten by a machine tier; tier1 sees rank 4 > 1 and keeps it verbatim.

## The rule (never break it)

**A producer may replace a record only when its own rank is >= the existing record's rank.**

- existing rank **>** producer rank → keep the existing record **verbatim** (order, label, members).
- existing rank **<=** producer rank → the fresh record may replace it.
- Same rank = refresh: re-running tier 1 replaces tier-1 output.
- Unknown/missing `origin` ranks 0 (weakest) — never treat it as `user`.
- Legacy `"machine"` is read as tier1 (`origin_rank`); the current writer emits `"tier1"`.
- `origin_rank` is case-insensitive; the canonical strings are lowercase.

The single implementation is **`origin_rank`** in `core/src/analysis.rs` (the only precedence
table) and **`merge_series`** (applies it to `series[]`). Do not re-implement the ranking elsewhere
— call these.

### Where origin lives

Every generated record has an `origin` field:

- `series[]`, `conceptEdges[]`, `lessonSituations[]`, and `lessonConceptLabels[]` — record types with an `origin_rank`-gated merge step
- `courses[]`, `courseOverlaps[]`, `lessonOverlaps[]`, `bookMappings[]`
- `lessonKeywords[]`, `lessonBookPages[]`, `topicIndex[]`, `candidatePairs[]`, `termDf`

Nested items (`lessons`/`ranges` inside a `BookMapping`) inherit their parent's origin.

`udcAssignment` has its own source ladder and uses `origin` too:
**`user` (state/classifications.json) → `native` (native course's own course.json classification)
/ `course.json` (an imported course's author label) → `tier1` guess.**
The tier1 UDC guess is applied only when no earlier label exists. It never edits `course.json`.

`inferredLevel`, `levelSignals`, `levelHints` and `keywords` live inside the course record and inherit its
`origin` (`tier1` today). `cefrLevel` is a title token parse, also recorded under that origin.

## Hand-sorting / user edits

Edit `state/library-analysis.json` and set the record's `"origin": "user"` (a hand-sorted series
also sets `"orderedBy": "user"`). A refresh keeps every `origin: "user"` series exactly as written
and discards the fresh machine result for that `key`. Anything not marked `user` is refreshed.

If the record you are about to change has `origin: "native"`, the UI must warn first (the value
is hand-authored course content). `user_edit_needs_warning("native")` is the check.

## Adding a new producer (checklist)

1. Give the record `origin: "tier2"` (or `tier3`).
2. Merge via the existing precedence check — never overwrite a record whose `origin_rank` is
   higher than yours. If you add a new record type, route it through an `origin_rank`-based merge.
3. Do not copy fields from a higher-ranked record and call the result your tier.
4. Add a test proving a lower tier cannot overwrite a higher one (see the tests below).
5. Update this file and `docs/LOCAL_ANALYSIS.md` if the data shape changes.

## Tests that pin this (don't delete them)

- `user_sorted_series_are_never_overwritten_by_machine`
- `higher_tier_machine_sorting_is_not_overwritten_by_lower_tier`
- `udc_assignment_priority_is_user_then_course_then_tier1`
- `origin_precedence_table` (rank order itself)
- `refresh_writes_analysis_and_preserves_user_series` (end-to-end: write → user edit → refresh)

## Related

**Tier 1 → Tier 2 handoff:** `state/analysis-text-cache.json` (cleaned text + SHA-256
`contentHash` per lesson/book page), `termDf` (document frequency per term) and
`candidatePairs[]` (top-5 lexical neighbour shortlist) in `state/library-analysis.json`.
Details in [`docs/LOCAL_ANALYSIS.md`](./LOCAL_ANALYSIS.md) §"Tier 2 handoff".

- `state/rejected-concept-edges.json` — normalized `(from, to)` pairs rejected by the learner; machine tiers (`tier1`–`tier3`) skip these during merge so noisy proposals never return.
- `state/tier3-suppressed-overlaps.json` — lesson pairs marked `"unrelated"` by Tier 3 (or higher) with quoted evidence; prevents lower-rank Tier 1 / Tier 2 refreshes from resurrecting suppressed noise.
- `tier3_structuring_applies_edges_overlaps_levels_and_suppressions_without_overwriting_user_or_native`
- `diy_mkg_confirm_reject_and_add_concept_edge_persists_and_guards_native`
- `lesson_concept_labels_honor_origin_precedence_and_warn_on_native`
- `tier2_and_tier3_polish_concept_territory_labels_without_hallucinating_containers`
- `docs/LOCAL_ANALYSIS.md` — design note: what each tier does and the Tier 1 outputs.
- `core/src/analysis.rs` — implementation; its module header repeats this warning.
- `CURRENT_ARCHITECTURE.md` — component map / shared data artifacts.
- `AGENTS.md` — pointer for anyone (human or agent) touching this code.
