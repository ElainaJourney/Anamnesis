# Content model v2 — platform-agnostic learning content

**Status:** proposal / design note. **Additive to `SPEC.md` v1.1** — existing `course.json`,
`*.quiz.json`, and the current adapters keep working; nothing here replaces them yet.

## 1. Principles

1. **Everything is data.** Content is JSON the clients render; desktop and Godot read the same shapes.
2. **Additive & versioned.** New fields default empty; every schema object carries a `schemaVersion`.
3. **Provenance everywhere.** Authored/imported/derived records carry `origin`
   (`native` = `user` > `tier3` > `tier2` > `tier1` — see `docs/ANALYSIS_TIERS.md`).
4. **Append-only events; derived progress.** The event log is the source of truth; mastery/XP is computed, never stored in content.
5. **Presentation-agnostic.** A stimulus/scene is data; whether it is rendered 2D, chat-style, or spatial in *Loci* is the client's job.

## 2. One envelope: the Node

Every piece of content — a course, unit, lesson, exercise, story, quest — is a **node**.

```json
{
  "id": "de:a1:unit-1",
  "kind": "unit",
  "title": "Noun Gender",
  "level": "A1",
  "concepts": ["de:grammar:gender"],
  "children": ["de:a1:lesson-1", "de:a1:ex-1"],
  "requires": [],
  "optional": false,
  "source": { "platform": "anamnesis", "url": null, "contentHash": "…" },
  "origin": "native",
  "payload": { }
}
```

- `kind` tells the client what the node *is* and what `payload` contains.
- `children` is the **explicit order** (and the tree hierarchy).
- `requires` is the **unlock rule** (prerequisites) — see §6.
- `source.contentHash` is the stable identity for adaptation packs (§9).

Leaf nodes (exercises, notes, clips, flashcards) have no `children`; container/composite nodes do.

## 3. Exercise envelope (leaf kinds)

```json
{
  "id": "de:a1:ex-7",
  "kind": "text.short",
  "version": 1,
  "stimulus": { "audio": { "asset": "audio.mp3", "start": 12.4, "end": 18.9 } },
  "prompt": "What did she say?",
  "payload": { "accept": ["Das Haus ist groß"], "normalize": "lower" },
  "grading": "key",
  "grader": { "source": "key", "version": "1" },
  "concepts": ["de:vocab:house"],
  "level": "A1",
  "media": [],
  "source": { "platform": "seedlang", "url": "…", "contentHash": "…" },
  "origin": "user"
}
```

`stimulus` is the modality (text / audio / image / video / clip) and is **separate from `kind`** —
"listen and type" is `text.short` with an audio stimulus, "tap the picture" is `choice.single`
with image options. This is what prevents a combinatorial explosion of kinds.

`grading` is one of:

| grading | who scores it | example |
| :--- | :--- | :--- |
| `key` | deterministic answer key / expression | multiple choice, cloze, numeric |
| `self` | the learner (Again/Hard/Good/Easy) | flashcards |
| `assistant` | local LLM, opt-in (Tier 3) | speaking, free writing, roleplay |
| `instructor` | course author or a trusted TA | essays, uploads, open work |
| `peer` | another learner | peer review |

`instructor` grading is attributable, not just "a human did it":

```json
"grader": { "source": "instructor", "role": "author", "actorId": "…", "feedback": "…" }
```

`role` is `author` or `ta` (expandable), and `actorId` points at the identity in the social/profile
layer. Every evaluation records its **grader source** (`grader.source`, `role`, `actorId`, version) —
so deterministic answer-key grading is `key`, AI feedback is `assistant`, a course author or
trusted TA is `instructor`, and a learner is `self`/`peer`. Nothing is ungradable in principle;
the grading *source* varies, and we keep that provenance.

## 4. Kind registry

Canonical `kind` names (leaf = one response shape; composite = contains other nodes).

### Leaf kinds

| Family | Kinds |
| :--- | :--- |
| Selection | `choice.single`, `choice.multiple`, `grid.select`, `hotspot` |
| Text | `text.short`, `text.long`, `numeric`, `expression`, `table.input` |
| Cloze | `cloze` |
| Ordering | `order.items`, `order.tokens`, `order.graphic` |
| Matching | `match.pairs`, `categorize` |
| Placement | `drag.place`, `mark.words` |
| Speech | `speak.repeat`, `speak.free`, `speak.prosody` |
| Media | `media.listen`, `media.watch` |
| Cards | `card.flashcard`, `card.cloze`, `card.occlusion` |
| Interactive | `slider`, `graph.plot`, `simulation`, `construct` |
| Open | `upload.file`, `peer.review`, `essay.rubric` |
| Game | `trace`, `crossword`, `wordsearch`, `memory`, `sort.paragraphs`, `image.sequence` |
| Non-graded | `context`, `poll` |

### Composite kinds (`activity.*`)

| Kind | What it is |
| :--- | :--- |
| `activity.story` | linear narrative with embedded questions |
| `activity.dialogue` | scripted conversation; learner picks replies |
| `activity.quest` | goal-driven scene graph (fetch quest / adventure) |
| `activity.roleplay` | open-ended spoken/typed conversation (`assistant`-graded) |
| `activity.lab` | interactive sandbox / Loci lab |
| `activity.prosody` | visual melody, pitch-contour, rhythm & intonation lab |

### Aliases

The registry includes an alias map so importers accept platform/standards names without forking
the model: `radio`→`choice.single`, `checkbox`→`choice.multiple`, `true_false`→`choice.single`,
`textEntry`→`text.short`, `extendedText`→`text.long`, `gapMatch`→`cloze`, `orderInteraction`→`order.items`,
`matchInteraction`→`match.pairs`, `hottext`/`mark_the_words`→`mark.words`, `fill_in_the_blanks`/`drag_the_words`→`cloze`,
`match_media`→`match.pairs`, `input_table`→`table.input`, `word_enter`→`text.short`,
`word_options`→`choice.single`, `highlight`→`mark.words`, `reorder`→`order.tokens`,
`drag_and_drop`→`drag.place`, `intonation`/`prosody`/`melody`/`pitch_curve`→`speak.prosody`, etc.

An **unknown kind is not an error** — clients show a "not supported in this client" fallback and
preserve the payload untouched, so older clients never corrupt newer content.

## 5. Composite & session-state model

An activity is a **scene graph** — a directed story whose steps can embed any leaf kind or another
activity:

```json
{
  "id": "de:a1:quest-market",
  "kind": "activity.quest",
  "goal": "Buy bread at the market",
  "setting": { "place": "market", "cast": [{ "id": "baker", "name": "Frau Weber" }] },
  "scenes": [
    { "id": "s1", "kind": "narration", "text": "You see the bakery…", "next": "s2" },
    { "id": "s2", "kind": "choice", "prompt": "…", "choices": [{ "text": "Guten Tag!", "next": "s3" }, { "text": "Tschüss!", "next": "end" }] },
    { "id": "s3", "kind": "exercise", "exercise": { "kind": "text.short", "…": "…" }, "next": "end" }
  ],
  "completion": { "mode": "all", "minPercent": 0 }
}
```

### Free-Input Dialogue Beats (`Scene::Beat` & `BeatAnchor`)

For real-life typing/speaking instead of forced button picking, an activity scene can also use `kind: "beat"` with intent-based `anchors` (and optional `button` fallback hints for zero-model mode). Story-beat notes in Obsidian (`world/loci/story-beats/*.md`) author these directly under `## Scene / Dialogue` using `### Beat: <id>` headings parsed by `core::loci::parse_markdown_beats`. See [`docs/PRACTICE_AND_INDEXING.md`](./PRACTICE_AND_INDEXING.md) for the full syntax, Rung-1 matcher, Community Bridge Packs, and local-first creator-signal flow.

```json
{
  "id": "opening",
  "kind": "beat",
  "speaker": "frau-weber",
  "line": "Guten Morgen! Was darf es heute sein?",
  "audio": "assets/audio/weber_opening.opus",
  "anchors": [
    {
      "next": "ask-quantity",
      "intent": "Greet and ask to buy bread or rolls",
      "examples": ["Ich hätte gern Brötchen.", "Zwei Brote, bitte."],
      "button": "Ich hätte gern frische Brötchen, bitte."
    }
  ]
}
```

### Visual Melody & Intonation Curves (`speak.prosody` & `activity.prosody`)

For zero-LLM visual pitch, tone, vowel-length, rhythm, public-speaking, and music ear-training labs, native courses can embed `speak.prosody` leaves (individually or inside an `activity.prosody` composite lab). Pitch and energy contours are compared locally using classical `YIN` pitch extraction and Dynamic Time Warping (`DTW`) alignment — zero neural models required:

```json
{
  "id": "de:prosody:stadt-vs-staat",
  "kind": "speak.prosody",
  "version": 1,
  "stimulus": { "audio": { "asset": "audio/staat.opus", "start": 0.0, "end": 1.4, "text": "Staat" } },
  "prompt": "Match the long vowel and falling sentence melody.",
  "payload": {
    "targetText": "Staat",
    "language": "de",
    "focus": "vowel_length",
    "referenceCurve": {
      "hopMs": 10,
      "f0Hz": [210.0, 204.0, 188.0],
      "energy": [0.4, 0.9, 0.3]
    }
  },
  "grading": "key",
  "grader": { "source": "key", "version": "yin-dtw-1" }
}
```

- `focus`: `"intonation" | "tone" | "vowel_length" | "stress" | "melody"`.
- `referenceCurve` is optional: when omitted, clients extract the reference contour directly from `stimulus.audio` (or the linked teacher `.vtt` clip) with `YIN` DSP at playback time.

Because a quest has **state** (current scene, flags, inventory, branch history), it needs a
**session** separate from the content:

```json
{ "activityId": "de:a1:quest-market", "currentScene": "s2", "flags": { "hasBread": false }, "updatedAt": "…" }
```

Session is per-learner, resumable, and recoverable; the **event log** records the durable history
(`quest.started`, `quest.step`, `quest.completed`) while the session is a lightweight cursor.

**Composite grading is a rollup:** completion = a rule over its scenes (all / minPercent / explicit),
and the composite score is derived from the leaf exercises' outcomes. That keeps "what counts as
finishing a quest" explicit instead of implicit.

## 6. Two graphs (the "harmony" model)

### A. Content graph (structure & order)

- Nodes form a **DAG**: `children` (ordered) for sequence/tree, `requires` for prerequisites.
- **Multiple parents allowed** (a lesson can appear in several paths). Cycles are invalid.
- **Order is explicit** (`children` array). It is *never* inferred from the DAG.
- `requires` is a small predicate:
  `none | allOf:[ids] | anyOf:[ids] | concept(id, >= p%) | completed(id)`
- `optional: false` means the node counts toward the parent's completion; `optional: true` does not.
- A **path** is a named, ordered view of nodes (`{ id, title, nodes: [ids] }`) — a subset/sequence over the graph, not a separate copy.

So: course outline = tree (`children`); Seedlang Learning Path = an ordered path view; Duolingo
skill tree = concept graph with `requires`; Brilliant sequence = ordered `children`. One model.

### B. Concept graph (what is learned)

- Concept nodes with `id` (stable, e.g. `de:grammar:gender`), `label`, `difficulty`, and edges:
  `prerequisite`, `related`.
- Content nodes link to concepts via `teaches: [conceptIds]` (or the existing `concepts` list).
- **Mastery** (per-concept %) is derived from event evaluations — never stored in the content.
- Edges carry `origin` (most will be `tier1`/`tier2` guesses or `native` authoring, later `user`).

The content graph answers "what do I see and in what order"; the concept graph answers "what do I
know and what builds on what". Keeping them separate is what lets imported and native content
interleave without conflict.

## 7. Media: clips & resolvers

### Clip reference

```json
{ "asset": "video.mp4", "start": 12.4, "end": 18.9, "text": "optional transcript of this clip" }
```

Exercises' `stimulus`/`media` can reference either a whole asset or a clip. Clips can be generated
from `video.vtt` caption cues, which also yields a structured `transcript: [{ start, end, text }]`.

### Resolver registry (the download boundary)

Adapters never download; they only **declare** a source and which resolver handles it:

```json
{ "resolver": "youtube", "url": "https://youtube.com/watch?v=…" }
```

Resolver kinds: `direct`, `wistia`, `hls`, `youtube` (desktop `yt-dlp` via the bridge), `drive`,
`platform-api` (the platform's own signed URLs).

**Boundary rule:** each resolver is a small, versioned, fixture-tested module that turns *one kind
of locator* into downloadable files. Platform adapters only emit `{resolver, url}`. That way a
YouTube fix benefits every platform that links YouTube, adapters stay readable, and the fragile /
externally-dependent code lives in one auditable place. Where a resolver runs (page context,
background, or desktop bridge) is declared explicitly per resolver.

## 8. Progress & session model (futureproof)

Keep the append-only `events.jsonl` as the **single source of truth** and extend the existing
`LearningEvent` (see `core/src/events.rs`) rather than adding parallel stores:

- `target` already identifies `courseId`/`lessonId`/`itemId`/`platform`.
- `evaluations[]` already carries `concept`, `itemId`, `outcome`, `fsrsRating`.
- Add to the result: `gradingSource` (from §3) and, for open kinds, a `response` blob (text/audio
  ref) so an `assistant`/`manual`/`peer` grade can be attached later without rewriting history.
- Add verbs: `attempted`, `answered`, and activity ones `quest.started` / `quest.step` / `quest.completed`.
- Mastery is **derived**: concept mastery % from evaluations; FSRS memory keyed by (`itemId`, `concept`).

Futureproofing rules:

1. Append-only; never mutate past events.
2. Every event is versioned (`schemaVersion`, `clientVersion`, `specVersion`).
3. Unknown verbs/kinds/fields are **preserved**, not dropped — so older code round-trips newer data.
4. No derived state in content; derived state lives under the user's state folder.

## 9. Provenance & adaptations

- Reuse the existing tier ladder for `origin` — do not invent a parallel "who changed this".
- A **patch** is a small change set: `{ appliesTo: { platform, courseId, contentHash }, ops: [...], author, license, version }`.
- A **mod pack** bundles patches: `{ patches: [{ patchId, version }], dependsOn, conflictsWith }`.
- Application order = local edits > chosen packs; conflicts are shown, one wins; nothing is auto-applied.
- **Community preference** (installs, ratings, "community favourite") is a local-first index and
  advisory only.

The archive course folder stays read-only; all adaptation is an overlay. This is what lets a
non-technical person re-theme/repair an imported course and share it, without forking the source.

## 10. Spec versioning & in-app conversion

- All changes are additive; each object carries `schemaVersion`.
- Ship an **in-app converter** that upgrades an archive to the latest schema on load.
- Record the converter version that produced a file, so a mismatched extension ↔ desktop pair can
  each read/convert safely instead of failing.

## 11. Capability negotiation & phases

Each client ships `capabilities.json`: `{ supportedKinds: [...], maxSchema: N }`. Unknown kinds and
higher schemas degrade gracefully.

Implementation order (agreed):

1. **Schema pass** — this doc into JSON schemas + validation tests (no UI).
2. **ImportBundle + adapter contract** — migrate Thinkific/Google Forms adapters, with golden fixtures.
3. **Core graphs + events** — content graph, concept graph, session/step events.
4. **One client renders a small kind set end-to-end** — desktop first, Godot parity later.
5. **Editor + mod packs** — built on the stable schema.
