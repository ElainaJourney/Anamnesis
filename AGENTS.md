# Agent Instructions — Anamnesis & The World of Loci

Before making changes in this repository, read the project's vision, principles, architecture, and engineering guidelines in:

@[Anamnesis Vision & Architecture](./VISION.md)

Also consult [`SPEC.md`](./SPEC.md) for normative data schemas/protocols and [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md) for *Loci* art direction and biome rules.

Non-negotiable summary: zero AI-generated creative assets or course content, zero bloat/CLI friction for end users, and zero copied external brand/event names.

## Library-analysis tiers (mandatory)

Before touching `core/src/analysis.rs` or `state/library-analysis.json`, read
[`docs/ANALYSIS_TIERS.md`](./docs/ANALYSIS_TIERS.md).

Precedence is **`native` = `user` > `tier3` > `tier2` > `tier1`** — a lower tier never
overwrites a higher one. `native` is the course's own hand-authored value and sits in the
user band: a user edit to a `native` record must warn first (`user_edit_needs_warning`).
`origin_rank` in `core/src/analysis.rs` is the single precedence table; every generated
record carries an `origin`. Do not re-implement the ranking.
