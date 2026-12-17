# desktop/ — Anamnesis Desktop (Tauri v2 + Svelte 5)

The "hub" app: course player, FSRS practice, *Loci* view, social/sync, plugins, and the
Companion Bridge that the extension and Godot talk to.

## What it does
- Backend `src-tauri/`: `#[tauri::command]`s over `anamnesis-core` (`lib.rs`), the loopback
  Companion Bridge `127.0.0.1:47291` (`bridge_server.rs`), and an iroh P2P handle (`p2p_iroh.rs`).
- UI `src/`: Svelte 5 — Courses, Practice, Loci World, Sync, self-healing errors, gamepad
  (`App.svelte`, `lib/*.svelte`).

## Where it starts
- `src-tauri/src/main.rs::main` → `lib.rs::run` (982) → starts the bridge server
  (`bridge_server.rs:91`), iroh (`lib.rs:1020`), then the Tauri window.
- UI: `index.html` → `src/main.js` → `App.svelte`; IPC via `src/lib/api.js::invoke`.

## What it depends on
- Rust: `anamnesis-core` (`src-tauri/Cargo.toml:16`), `tauri` v2, `tiny_http` (bridge),
  `iroh` + `tokio` (P2P).
- JS: `@tauri-apps/api`, `@tauri-apps/plugin-dialog`, Svelte 5, Vite (`package.json`).

## What's stubbed / not built
- System tray, auto-updater, `.apkg` import: roadmap items, not present (`VISION.md §5`).
- Freenet/Reticulum: config + probe fields only (`lib/SyncView.svelte:783,794`).
- iroh P2P: handle is wired (`lib.rs:1020`); full multi-device QUIC/WebRTC sync is still roadmap.
