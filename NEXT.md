# NEXT.md — Next Actions

Open issues and rough edges, each with exactly one next action. This is the file for a 20-minute work session.

> Derived from the current checkout. A source scan found **no inline `TODO` / `FIXME` / `HACK` markers**; the items below are gaps identified from code paths, not from author notes. Confidence legend: HIGH / MEDIUM / LOW.

| # | Issue / rough edge | Confidence | Single next action |
| :--- | :--- | :--- | :--- |
| 1 | **Events writer ownership — resolved, one residual edge.** Option C is implemented: the extension writes its own `state/events.extension.jsonl` outbox and the desktop folds it into `users/<id>/state/events.jsonl` (`core::migrate::fold_extension_events_outbox`). Remaining edge: if `ensure_profiles_initialized` fails at startup, `run()` falls back to `user_state_root = archive_root` (`lib.rs:1003`), which would put the desktop back on the legacy path the extension used to write — rare, worth hardening later. | MEDIUM | Harden the `run()` error-fallback so a profiles failure never silently reuses the archive-root state path. |
| 2 | **Duplicated Godot SDK.** `sdk/godot/anamnesis_sdk.gd` and `loci-godot/scripts/anamnesis_sdk.gd` are byte-identical copies (diff-verified) that must be kept in sync by hand. | HIGH | Pick one canonical file and make the other a copy/symlink step (or document the sync rule) so they cannot drift. |
| 3 | **Brand fonts referenced but not shipped.** `"Inter"` / `"Plus Jakarta Sans"` appear in `desktop/src/app.css:72` and the generated HTML (`extension/lib/exporter.js:112,601`), but no `.woff/.ttf` or `@font-face` exists in the repo, so it silently falls back to `system-ui`. | HIGH | Bundle the webfonts or remove the named fonts — coordinate with the planned font pass. |
| 4 | **Freenet (L2) and Reticulum (L3) are probe-only stubs.** `FreenetTransport` / `ReticulumTransport::probe_status` only check gateway reachability (`core/src/network.rs:206,242`); the sole real transport is Level 1 direct TCP (`sync_with_direct_peer`, `network.rs:434`). The Sync UI still exposes `freenetNodeUrl` / `reticulumBridgeUrl` (`desktop/src/lib/SyncView.svelte:783,794`). | HIGH | Either implement the Freenet/LXMF transport layer, or mark those controls "coming soon" so they don't imply working sync. |
