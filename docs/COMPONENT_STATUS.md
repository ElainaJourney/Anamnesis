# COMPONENT_STATUS.md — Current Status of Every Component

Legend: **implemented** = present and wired; **partial** = some paths work, some stubbed;
**stub** = declared / UI-exposed but no real logic; **aspirational** = documented but no code;
**data** = content, not code.

## Top-level

| Component | Status |
| :--- | :--- |
| `core/` (anamnesis-core) | implemented |
| `desktop/` (Tauri + Svelte) | implemented |
| `extension/` (Firefox MV3) | implemented |
| `loci-godot/` (Godot client) | implemented |
| `sdk/godot/` | implemented |
| `world/loci/` | data |
| `tests/` | implemented |
| `packaging/` | implemented |

## core/ modules

| Module | Status | Note |
| :--- | :--- | :--- |
| `analysis` (catalogue & overlap) | implemented | Tier 1 deterministic, read-only |
| `pdf` (text extraction) | implemented | text-layer PDFs; OCR out of scope |
| `spec` (course/quiz/markdown) | implemented | read-only content reader |
| `events` (events.jsonl, streaks, progress) | implemented | deduped append |
| `fsrs` | implemented | lightweight FSRS-inspired |
| `decks` | implemented | Anki `.txt`/`.csv`; `.apkg` aspirational |
| `classification` (UDC) | implemented | |
| `loci` (vault reader) | implemented | |
| `migrate` (migration/relay/health) | implemented | |
| `network` L0/L1 | implemented | config + direct TCP |
| `network` L2 Freenet | stub | reachability probe only |
| `network` L3 Reticulum | stub | reachability probe only |
| `social` (identity/friends/cheers/posts) | implemented | did:key + JSONL |
| `plugins` (registry/install/uninstall) | implemented | native VR workbenches aspirational |
| `profiles` | implemented | multi-user |
| `config` | implemented | OS app-config dir |

## desktop/

| Area | Status | Note |
| :--- | :--- | :--- |
| Backend (Tauri commands) | implemented | |
| Companion Bridge | implemented | `127.0.0.1:47291` |
| Svelte UI | implemented | |
| iroh P2P | partial | wired; full sync roadmap |
| System tray | aspirational | |
| Auto-updater | aspirational | |
| `.apkg` import | aspirational | |

## loci-godot/

| Area | Status | Note |
| :--- | :--- | :--- |
| Heart Library / terrain / HUD | implemented | procedural |
| Avatar / wardrobe / totems / tablet | implemented | |
| Human-authored `.glb` art | aspirational | graybox placeholders today |
| OpenXR/VR | aspirational | flat-screen only |

## Known rough edges (cross-component)

See `NEXT.md`: extension events outbox (residual error-fallback), duplicated Godot SDK, unbundled fonts,
Freenet/Reticulum probe stubs.
