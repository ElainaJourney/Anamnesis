# core/ — anamnesis-core

Shared, platform-independent Rust library. No UI, no app code.

## What it does
- Parses the on-disk archive: `courses/*/course.json`, `lesson.md`, `*.quiz.json` (`spec.rs`), plus Content Model v2 (`content.rs` including `Scene::Beat`/`BeatAnchor`) and `ImportBundle` (`import_bundle.rs`).
- Tier 1 deterministic library analysis (`analysis.rs`), PDF text extraction (`pdf.rs`), worksheet structure parsing (`worksheet.rs`), WebVTT caption clip parsing (`vtt.rs`), and language packs (`lang_pack.rs`).
- Pure-Rust Freenet contract mirror, outbox, and Dynamic Smart Seed Bank (`freenet.rs`), signed auto-updater contracts (`updater.rs`), plus background indexing, voice, pronunciation, community bridge pack, creator-signal, and Rung-1 beat matching contracts (`practice.rs`; see `docs/PRACTICE_AND_INDEXING.md`).
- Appends + dedupes `state/events.jsonl` and computes streaks / course progress (`events.rs`).
- FSRS-style scheduling (`fsrs.rs`), flashcard decks + Anki `.txt`/`.csv` import (`decks.rs`).
- UDC classification catalog (`classification.rs`), *Loci* vault reader & Obsidian beat parser (`loci.rs`).
- Archive migration / Downloads relay / health (`migrate.rs`), transports (`network.rs`),
  identity/friends/cheers/posts (`social.rs`), on-demand tool & runtime plugins (`plugins.rs`),
  multi-user profiles (`profiles.rs`), preferences (`config.rs`).
- Module list: `core/src/lib.rs:14-33`.

## Where it starts
- Library crate (no `main`). Entry helpers: `default_archive_root()` (`lib.rs`),
  `ensure_archive_layout()` (`lib.rs`).

## What it depends on
- `serde`, `serde_json`, `chrono`, `pdf-extract`, `regex` (`core/Cargo.toml`; `lopdf` in `[dev-dependencies]` for `examples/pdfimages.rs`). No Tauri/UI/network crates —
  `network.rs` uses `std::net::TcpStream`.

## What's stubbed / not built
- Freenet (L2): local commutative contract mirror, outbox, and Smart Seed Bank live in `freenet.rs` (wired to desktop `freenet_sidecar.rs`). Reticulum (L3) transport: reachability probe only (`network.rs`).
- `.apkg` import: `decks.rs` handles Anki `.txt`/`.csv`, not `.apkg`.
- Tier 2/3 runtime adapters (`org.anamnesis.runtime.onnx`, `org.anamnesis.runtime.llm`): contracts & Rung-1 matching live in `practice.rs`, execution plugins not yet wired.
