# NEXT.md — Next Actions

Open issues and rough edges, each with exactly one next action. This is the file for a 20-minute work session.

> Derived from the current checkout. A source scan found **no inline `TODO` / `FIXME` / `HACK` markers**; the items below are gaps identified from code paths, not from author notes. Confidence legend: HIGH / MEDIUM / LOW.

| # | Issue / rough edge | Confidence | Single next action |
| :--- | :--- | :--- | :--- |
| 1 | **Duplicated Godot SDK (drift-guarded).** `sdk/godot/anamnesis_sdk.gd` and `loci-godot/scripts/anamnesis_sdk.gd` remain copies, now strictly verified byte-for-byte in `tests/verify.py`. | HIGH | Eventually generate/copy from one canonical file during packaging. |
| 2 | **Brand fonts referenced but not shipped.** `"Inter"` / `"Plus Jakarta Sans"` appear in `desktop/src/app.css:72` and the generated HTML (`extension/lib/exporter.js:112,601`), but no `.woff/.ttf` or `@font-face` exists in the repo, so it silently falls back to `system-ui`. | HIGH | Bundle the webfonts or remove the named fonts — coordinate with the planned font pass. |
| 3 | **Reticulum (L3) is a preview probe stub.** Freenet (L2) now runs a managed sidecar + local commutative contract mirror by default (`core/src/freenet.rs`, `desktop/src-tauri/src/freenet_sidecar.rs`), while Reticulum/LXMF stays clearly labeled Preview in `SyncView.svelte`. | HIGH | Implement the Reticulum/LXMF packet adapter when ready, and bundle/fetch the signed `freenet` binary inside `org.anamnesis.network.freenet`. |
