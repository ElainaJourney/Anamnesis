# The Loop — reward & progression design

**Status:** design note. One loop, flavoured per wing, always rewarding the learner *and* the
world they live in.

## One core loop (same direction in every wing)

```
Learn  →  Practice  →  Create  →  Contribute  →  The world grows  →  Learn deeper
```

- **Learn** — a lesson, a reading, a lab, a conversation.
- **Practice** — FSRS review + activities; mastery % rises.
- **Create** — write/journal, make something (native content, an art asset, a deck, a port).
- **Contribute** — share it (community port, answer a peer, help a character/quest).
- **The world grows** — tiles materialize out of the nebula, shelves fill, characters advance,
  the shared world improves.
- **Learn deeper** — the next subdivision of the UDC branch unlocks.

Mastery is already the engine (FSRS + events + UDC + Loci materialization). The loop is what
makes *why* you're doing it legible at every step.

## Three beneficiaries, every time

Every meaningful action should pay **all three**, not just the player:

| Who | What they gain |
| :--- | :--- |
| **Player** | mastery-gated unlocks, cosmetics (non-purchasable), tools/abilities, reading access, streak |
| **Characters** | they grow alongside you; you help them (quests); they remember and teach you back |
| **Society** | the shared world improves — authored content, ports, tutoring, and maps accumulate into public value |

"Society" is the differentiator: a learner's contributions literally build the Library, the
neighbourhoods, the shelves. Learning is a civic act, not a personal score.

## Shared base structure (all wings)

1. **Compass / Home** — the wing's UDC heading; one clear entry point.
2. **A Path** — the UDC branch; deeper subdivisions as you master.
3. **Milestones** — nodes on the path, mastery-gated.
4. **Growth = world** — tiles descend and lock into place as mastery grows (existing no-fog rule).
5. **Contribution slots** — explicit ways to give back (port, deck, journal, answer).
6. **Companions** — authored *Loci* characters with their own arc.
7. **Society state** — shared, opt-in P2P; your contributions appear in everyone's world.

## Per-wing flavour (9 usable UDC wings; 4 is vacant)

| Wing | Flavour | Unique reward shape |
| :--- | :--- | :--- |
| 0 — General / Information | cartography, indexing | new maps / reference shelves |
| 1 — Philosophy / Psychology | dialogue, mental models | new ways of seeing; companion insight |
| 2 — Religion | ethics & history (neutral, downplayed, no suggestion) | historical/ethical context only |
| 3 — Social sciences | civics, community | society-building; neighbourhoods |
| 5 — Natural sciences | lab, garden, experiment | new specimens / garden plots |
| 6 — Applied / Technology | workshop, tools | new tool unlocks / workbenches |
| 7 — Arts | studio, create | new studios / gallery space |
| 8 — Language / Literature | Study Commons, reading, stories, journal | new books on shelves, reading nooks |
| 9 — Geography / History | expedition, timeline | new regions / historical scenes |

Same loop, different skin; a learner can move between wings and the loop still reads.

## Reward guardrails

- **Non-toxic & non-purchasable** (existing principle) — rewards are earned at milestones,
  never RNG loot-boxes, never paid.
- **Everything is a real unlock** — a tool, an ability, access to reading, a cosmetic, a place.
- **AI stays behind the scenes** — no AI-generated reward art, lore, or content.
- **Religious neutrality** — nothing religious is suggested; only surfaced when sought, equally
  across faiths (see `VISION.md`).
- **Society progress is substance, not a leaderboard** — contributions are first-class items
  others can see, use, and improve, not just points.

## Immediate hooks already in the codebase

- FSRS (`core/src/fsrs.rs`) + `events.jsonl` = the practice/mastery engine.
- UDC (`core/src/classification.rs`) = the 9 wings + branches.
- Loci materialization (tiles descend as mastery grows) = "growth is world".
- Concept graph + `ImportBundle` + adaptation/mod-packs = "create & contribute".
- Study Commons + Bloom reading + journaling (roadmap) = wing-8 flavour already planned.
