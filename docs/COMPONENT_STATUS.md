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
| `analysis` (catalogue & overlap) | implemented | Tier 1 deterministic + Tier 2 hybrid embedding fusion (`run_tier2_embedding_pass`, `EmbeddingsCache`), teacher-first clip search (`search_library_clips`), provenance tiers |
| `content` (Content Model v2) | implemented | exercise envelope, kind registry, activity scene graph (`Scene::Beat` & `BeatAnchor`) |
| `import_bundle` (adapter contract) | implemented | validation + merge-aware SPEC writer |
| `pdf` (text extraction) | implemented | panic-isolated text-layer PDFs; OCR out of scope |
| `worksheet` (PDF exercise parser) | partial | Tier 1 prototype (exercises, items, blanks, choices, solutions) |
| `spec` (course/quiz/markdown) | implemented | read-only content reader + lesson tombstones |
| `events` (events.jsonl, streaks, progress) | implemented | deduped append |
| `fsrs` | implemented | lightweight FSRS-inspired |
| `decks` | implemented | Anki `.txt`/`.csv` + native `.apkg`/CrowdAnki & image occlusion (`anki_apkg.rs`) |
| `anki_apkg` | implemented | native `.apkg` / `.colpkg` & CrowdAnki ZIP importer with media & image occlusion |
| `classical_ml` | implemented | zero-LLM char n-grams, BKT/Elo tracking, auto-cloze mining & refreshers |
| `curriculum` | implemented | adaptive curriculum sequencing and milestone mapping |
| `expedition` | implemented | guided interactive expedition sessions & branching scenarios |
| `local_import` | implemented | local folder / deck ingestion helpers |
| `placement` | implemented | adaptive placement assessment & initial level calibration |
| `prosody` | implemented | WAV codec, YIN/DTW pitch/rhythm/stress prosody trainer & scoring |
| `situations` | implemented | situational atlas & real-world scenario grouping |
| `text_hygiene` | implemented | shared text normalization & cleanup utilities |
| `classification` (UDC) | implemented | |
| `loci` (vault reader & beat parser) | implemented | `parse_markdown_beats` (`## Scene / Dialogue` → `Activity`) |
| `practice` (indexing & dialogue contracts) | implemented | pure-Rust runtime traits, Rung-1 matcher, `CreatorSignal` log, bridge packs, OCR/VTT caches, background job discovery, grapheme-to-IPA pronunciation scorer |
| `migrate` (migration/relay/health) | implemented | |
| `network` L0/L1 | implemented | config + direct TCP |
| `network` L2 Freenet | implemented | default enabled (`freenet.rs` commutative contract mirror + outbox + Smart Seed Bank; `freenet_sidecar.rs` managed sidecar + WS flush + verified binary fetcher) |
| `freenet` (contracts & seed bank) | implemented | `anm.{feed,pack,profile,video,release}.v1` mirror/outbox + 1 GB / Unlimited default Seed Bank w/ hard data cap, on-device exemption & last-seeder guard |
| `updater` (signed update contracts) | implemented | Freenet-first + GitHub Releases `latest.json`, SemVer + SHA-256 + Ed25519 verification |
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
| System tray | implemented | native `tray-icon` background tray honoring `keepBackgroundTray` (keeps `:47291` bridge, `iroh` P2P & Freenet Seed Bank alive on close) |
| ONNX Runtime Manager | implemented | `onnx_runtime.rs` (on-demand verified `libonnxruntime` fetcher, background OCR/STT queue status, Piper TTS read-aloud w/ Web Speech fallback) |
| Auto-updater | implemented | `updater_service.rs` (Freenet-first + HTTPS GitHub fallback, SHA-256/Ed25519 verified `.part` download) |
| `.apkg` import | implemented | native `.apkg` / `.colpkg` & CrowdAnki via `core/src/anki_apkg.rs` |
| `llm_bridge` | implemented | optional local `llama-server` sidecar manager & verified binary fetcher |
| `media_worker` | implemented | background media decoding, silence-aligned chunking & OCR/STT queue |
| `native_audio` | implemented | OS-native microphone capture & system TTS fallback (macOS/Linux/Windows) |
| `onnx_embed` | implemented | local ONNX embedding runtime loader & tokenizer for Tier 2 analysis |

## loci-godot/

| Area | Status | Note |
| :--- | :--- | :--- |
| Heart Library / terrain / HUD | implemented | procedural |
| Avatar / wardrobe / totems / tablet | implemented | |
| Human-authored `.glb` art | aspirational | graybox placeholders today |
| OpenXR/VR | aspirational | flat-screen only |

## Known rough edges (cross-component)

See `NEXT.md`: duplicated Godot SDK, unbundled fonts, Freenet/Reticulum probe stubs.
