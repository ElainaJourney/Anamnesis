# Related projects — what to borrow, what to avoid

**Status:** living notes. Read-only assessment from public READMEs; specifics are UNVERIFIED
until we read the source. Content from these projects is out of scope — Anamnesis imports only
human-authored, licensed content, and AI stays behind the scenes.

## Lexicommons

- **Repo:** `Imaginative-Prompting/lexicommons`
- **License:** code AGPL-3.0; content CC BY-SA 4.0 (compatible with ours).
- **Strengths:** clean code/content license split; modular "language packs / word packs"; AI is
  optional and user-chosen ("your own AI if you want one"); open books via Bloom Library.
- **Improvement opportunity:** keeping the optional-AI path genuinely optional and local is the
  hard part — watch how they scope it.
- **What we take:** license split as a stated norm (already true for us); modular packs (already in
  `ImportBundle` + mod packs); optional AI (our `assistant` grading source).

## ivankovic/language-learning

- **Repo:** `ivankovic/language-learning`
- **License:** AGPL (per the author's public post). Compatible.
- **Strengths:** privacy discipline — no server, no account, no tracking, all in-browser; three
  complementary activities (structured grammar units, SRS flashcards, daily journal writing).
- **What we take:** local-first reaffirmation; **journaling/writing as a first-class activity**.

## FreeLingo

- **Repo:** `artcc/freelingo`
- **License:** AGPL-3.0 (self-host free; hosted service paid). Compatible.
- **Strengths:** CEFR-structured study plans; AI tutor (`Lingu`) and voice conversation as
  first-class features.
- **What we take:** CEFR/level study plans (→ content graph `level` + paths); voice conversation
  (→ `speak.*` + `activity.roleplay`); AI tutor *placement* (we keep it opt-in/behind-the-scenes).

## Polyglot

- **Repo:** `Chunngai/Polyglot`
- **License:** **UNVERIFIED** — not stated in the README we saw. Verify before any code reuse.
- Multi-language phrase-review app; too thin in the search results to judge beyond that.

## DIY-MKG (bonus find)

- **Repo:** `kenantang/DIY-MKG` (paper: LLM-based polyglot vocabulary knowledge graph).
- **What we take:** the LLM proposes concept-graph **edges** (related/prerequisite words), the human
  owns the graph. This is exactly our concept-graph authorship rule: model suggests structure,
  never writes content (Tier 3, opt-in).

## Status vs our roadmap

| Idea | Status |
| :--- | :--- |
| Code/content license split | already do |
| Modular content packs | already do (`ImportBundle`, mod packs) |
| CEFR/level study plans | already do (`level`, paths) |
| Opt-in AI tutor | already on roadmap (`assistant` grading) |
| Journaling/writing first-class | **bring in** (`text.long` + prompts, instructor/assistant feedback) |
| Model-suggested concept-graph edges | **100%** (Tier 3 → concept graph) |
| Voice conversation | already on roadmap (`speak.*`, `activity.roleplay`) |
| Open reading / Bloom Library | **bring in** (see below) |

## Bloom Library → optional reading (new)

Import open, human-authored readers as optional reading:

1. Analyze each book against CEFR vocabulary lists + sentence-structure to derive a reading level.
2. Auto-label + make it searchable/filterable, and shelve it by UDC in the central Library.
3. In the desktop app, search/click downloads the (text-only) ebook instantly.
4. In *Loci*/VR, pulling the book off the shelf triggers the same download; optional Calibre
   integration forwards it to a chosen device.

This is content-side analysis (Tier 1/2) + asset delivery, not AI generation.
