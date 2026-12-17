# core/ — anamnesis-core

Shared, platform-independent Rust library. No UI, no app code.

## What it does
- Parses the on-disk archive: `courses/*/course.json`, `lesson.md`, `*.quiz.json` (`spec.rs`).
- Appends + dedupes `state/events.jsonl` and computes streaks / course progress (`events.rs`).
- FSRS-style scheduling (`fsrs.rs`), flashcard decks + Anki `.txt`/`.csv` import (`decks.rs`).
- UDC classification catalog (`classification.rs`), *Loci* vault reader (`loci.rs`).
- Archive migration / Downloads relay / health (`migrate.rs`), transports (`network.rs`),
  identity/friends/cheers/posts (`social.rs`), on-demand tool plugins (`plugins.rs`),
  multi-user profiles (`profiles.rs`), preferences (`config.rs`).
- Module list: `core/src/lib.rs:14-25`.

## Where it starts
- Library crate (no `main`). Entry helpers: `default_archive_root()` (`lib.rs:32`),
  `ensure_archive_layout()` (`lib.rs:40`).

## What it depends on
- `serde`, `serde_json`, `chrono` only (`core/Cargo.toml:8-13`). No Tauri/UI/network crates —
  `network.rs` uses `std::net::TcpStream`.

## What's stubbed / not built
- Freenet (L2) and Reticulum (L3) transports: reachability probe only (`network.rs:206,242`).
- `.apkg` import: `decks.rs` handles Anki `.txt`/`.csv`, not `.apkg`.
- Tier 2/3 analysis (local embeddings / optional LLM, `SPEC.md §5`): no code in `core/`.
