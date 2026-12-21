# Background Indexing, Spoken/Typed Practice & Dialogue Bridging

**Status:** Full Tier 2 & Tier 3 pipeline **implemented** — Tier 2 ONNX embeddings, Tier 3 managed `llama.cpp` sidecar, Tier 3 library/concept-graph structuring (`origin: "tier3"` + DIY-MKG review), classical diagnostics/vocab guardrails, open-response diagnostic feedback (`grading: "assistant"`), Community Bridge Pack distillation, and messy PDF worksheet rescue (`state/worksheet-rescue/`) (`core/src/practice.rs`, `core/src/analysis.rs`, `core/src/worksheet.rs`, `desktop/src-tauri/src/onnx_embed.rs`, `desktop/src-tauri/src/llm_bridge.rs`) · Idle video slide OCR next in roadmap
**Boundary:** `VISION.md` §2 (Strict Human-First Ethos, Zero-Bloat On-Demand Tool Plugins, Zero CLI for End Users) · Precedence rules: [`docs/ANALYSIS_TIERS.md`](./ANALYSIS_TIERS.md)

---

## 1. Design Principles

1. **Human creativity is the unspoken default:** Courses, lore, characters, story beats, and diagrams are authored by people. Optional local tools handle the connective tissue—indexing, transcription, OCR, pronunciation timing, retrieval, and dialogue bridging—so a patchwork of human work feels seamless.
2. **Zero bloat on fresh install:** Anamnesis ships `0 MB` of local models or inference runtimes. Both runtime engines below are listed as on-demand plugins in `core/src/plugins.rs` and install only when a learner selects them during setup or later.
3. **First-Run Setup Bundles (Suggested vs. Barebones):**
   - **Essential Local Bundle:** `org.anamnesis.runtime.onnx` — Tier 2 embeddings, idle PDF & video slide OCR, **STT**, **TTS**, and pronunciation feedback (**no** Tier 3 LLM).
   - **Full Suggested Bundle:** `org.anamnesis.runtime.onnx` + `org.anamnesis.runtime.llm` — everything in Essential (including **STT & TTS**) **plus** Tier 3 dialogue bridging, open practice, diagnostic feedback, and library structure suggestions.
   - **Barebones:** Core player + **Freenet community backbone** + the full **Classical ML & DSP engine (`0 MB` of neural models)**; skips optional voice/OCR/embedding/dialogue model bundles until you want them.
4. **Pure-Rust core (`anamnesis-core`):** `core/Cargo.toml` stays 100% pure Rust with no C++ or network crates. Runtimes plug in behind traits defined in `core/src/practice.rs`.
5. **Content stays read-only; provenance is everywhere:** Courses (`courses/*`) and world vault notes (`world/loci/*`) are never modified by the app. All derived outputs (embeddings, OCR caches, generated `.vtt` transcripts, video slide indices, practice sessions, and creator signals) live under `<archiveRoot>/state/` or `<archiveRoot>/users/<id>/state/` and carry `origin` (`native` = `user` > `tier3` > `tier2` > `tier1`, ranked solely via `core::analysis::origin_rank`).
6. **Subject-agnostic:** Everything here works across every UDC branch—languages (`811.*`), 3D/CAD, electronics, architecture, anatomy, history, and science—not only language courses.

---

## 2. Engine 1 — On-Demand ONNX Runtime Plugin (`org.anamnesis.runtime.onnx`)

A single ~20 MB on-demand plugin runtime hosts six lightweight `.onnx` workloads so the base app stays tiny and every model shares one runtime:

### Job 1 — Multilingual Text Embeddings (`~90–120 MB` int8 `.onnx`)
- Keyed by SHA-256 `contentHash` (`state/embeddings-cache.bin` / JSON index) so unchanged lessons, PDF pages, and `.vtt` clips are embedded once.
- Powers:
  1. **Tier 2 library organizing:** All-pairs cosine top-K fused via Reciprocal Rank Fusion with Tier 1 `termDf` and `candidatePairs` (catching cross-language paraphrases without dictionaries).
  2. **Open-reader & workbook alignment:** Matches unmapped workbook pages (`BookPageTextEntry`), handouts, and imported open readers (e.g. Bloom Library) to UDC branches and syllabus lessons.
  3. **Teacher-first clip retrieval:** Cosine lookup over `.vtt` `MediaClip`s and `lesson.md` paragraphs jumps straight to where the course instructor explained a rule—even when Engine 2 is disabled.
  4. **Rung-1 Beat Anchor & Community Bridge matching:** Matches free-typed/spoken learner replies to authored `Scene::Beat` anchors and synced Community Bridge Packs in `< 10 ms`.

### Job 2 — Quiet Idle Background OCR (`~14 MB` RapidOCR / PaddleOCR v4 `.onnx`)
- **Stage A — Scanned PDFs:** Low-priority background worker processes image-only PDFs one page at a time while idle, storing `OcrPageRecord` entries in `state/ocr-cache/<pdfContentHash>.json` (`origin: "tier2"`). Once cached, search, `worksheet.rs` exercise conversion, and `bookMappings` light up automatically without touching `courses/*`.
- **Stage B — Video Slideshows, Whiteboards & Diagram Crops:** A pure-Rust perceptual frame-stability detector (`dHash` / pixel-diff after scene cuts) picks settled slide or whiteboard keyframes from `.mp4` lessons, runs the same 14 MB OCR model to index unspoken slide/whiteboard text as timestamped jump-points, and records candidate `DiagramCrop` regions (`{ crop: [x, y, w, h], caption }`) in `state/video-slides/<course>/<module>/<lesson>.json` (`origin: "tier2"`) without duplicating video files.

### Job 3 — Voice Activity Detection (`~1.8 MB` Silero VAD `.onnx`)
- Detects natural speech start/end boundaries for spoken practice turns and live VRM character calls.

### Job 4 — Speech-to-Text (`whisper` / `moonshine` `.onnx`, `~27–75 MB`)
- Reused for two workflows:
  1. **Live learner speech input:** Produces the same plain-text turn stream as typing so speaking and typing share one dialogue pipeline.
  2. **Quiet background `.vtt` transcript generation:** Generates `state/transcripts/<course>/<module>/<lesson>.vtt` (`origin: "tier2"`) for archived videos and audio lessons missing captions, feeding straight into `core::vtt::cues_to_media_clips` and Engine 1 clip search.

### Job 5 — Real-Time Neural Text-to-Speech (Piper `.onnx` voices)
- Footprint: `~20–60 MB` per standalone voice, or `< 1 MB` per extra speaker vector on a shared `~70 MB` multi-speaker language base. Runs `10×–30×` faster than real time on modest CPUs.
- **Character dialogue:** Recorded `.opus` audio referenced by a beat always plays first (`native` priority). Dynamic off-script bridges synthesize speech using consented contributor voice packs (30–60 min phonetic recordings submitted under an explicit open voice contributor license and credited in `CONTRIBUTORS.md`—never unconsented voice scraping or cloning).
- **Real-time Read-Aloud:** Streams `lesson.md`, extracted PDF text, open readers, and flashcards aloud on demand with zero pre-rendered audio disk bloat.

### Job 6 — Phoneme Pronunciation Feedback (`~50–110 MB` Wav2Vec2 CTC aligner `.onnx` + IPA lexicon)
- STT alone auto-corrects heavy accents into clean words. Pairing STT (*what the learner meant*) with a lightweight phoneme aligner produces syllable-level Goodness of Pronunciation (GOP) feedback (`PronunciationReport`: `token`, `expectedIpa`, `observedIpa`, `score`) and links directly to a matching teacher `.vtt` `MediaClip`.

---

## 3. Engine 2 — Opt-In Local Practice & Bridging Sidecar (`org.anamnesis.runtime.llm`)

Disabled by default. Runs as an isolated loopback helper process (`llama-server` from `llama.cpp`) so GPU driver hiccups never crash the desktop player or Godot *Loci* window, and unloads from RAM after an idle timeout.

- **Hardware Presets:**
  - **Tiny / Mobile:** `0.6–1.5B` quantized GGUF (`~0.5–1 GB`)
  - **Light:** `3–4B` (`~2.5–3.5 GB`)
  - **Balanced:** `7–9B` (`~5–7 GB`)
  - **High:** `14–32B+` (`~10–24 GB+`)
- **Power-User & Homelab Escape Hatch:** Because the sidecar speaks standard local `/v1/chat/completions`, users already running Ollama, LM Studio, or a home desktop / HexOS server on their LAN (or paired via Level 1 Personal P2P `iroh`) can point Anamnesis at that single endpoint instead of duplicating model files.

Four structured modes share the same model weights:
1. **Tier 3 library & concept-graph structuring (`origin: "tier3"`):** Resolves ambiguous Tier 2 lesson pairs (duplicate vs. prerequisite vs. continuation) and proposes DIY-MKG-style `conceptEdges` for human review.
2. **Messy PDF worksheet rescue (`origin: "tier3"`):** Drafts `content::Exercise` entries in `state/` for tables/multi-column pages skipped by deterministic regex in `worksheet.rs`.
3. **Diagnostic response feedback (`grading: "assistant"`):** Evaluates open `text.short`, translation, or journal responses against the prompt/rubric and Engine 1-retrieved course snippets, citing teacher `.vtt` clips or workbook pages.
4. **Quest GM railroading, open-ended practice & post-session debriefs:** Described in §4.

---

## 4. Dialogue Architecture, Community Bridge Packs & Compute Ladder

Every conversation accepts **free typing or free speaking**—no forced dialogue-option picking as the primary interaction.

### Mode A — Scripted Quests ("Tabletop GM Railroading")
1. Incoming learner utterance is checked against the active `Scene::Beat`'s `anchors` (examples, button hint, intent) and any synced **Community Bridge Pack** via Rung-1 matching (`core::practice::match_utterance_to_beat`).
2. Direct matches trigger the authored next beat immediately—even when Engine 2 is disabled.
3. Unmatched detours invoke Engine 2 for 1–2 bounded turns: reply in character using only the quest's authored facts and steer the learner smoothly back to the active beat goal.
4. Learners who prefer zero local models can type freely (matched deterministically / via embeddings) or tap the optional `button` fallback hint.

### Mode B — Open-Ended Character & Subject Practice
Before responding, `anamnesis-core` builds a compact grounding packet from local files:
- Character profile & prose from `world/loci/characters/<id>.md` (retrieved by Engine 1)
- Active/completed quests and rapport (`closeness`) derived from `events.jsonl`
- Learner competence envelope: completed `concepts`, FSRS stability, and (for `811.*` languages) `vocabLevel` from `lang-<iso>` packs—speaking A1 German to an A1 learner, or sticking to beginner mesh topology with a Chapter 1 Blender learner.

### Unknown Lore Deflection & Local-First `creator-signals.jsonl`
Every Engine 2 turn returns structured JSON (`BridgeTurnResponse`):

```json
{
  "reply": "Ha, that's a story for another evening—tell me how your market trip went first!",
  "routedNextScene": null,
  "knowledgeGap": {
    "kind": "character_lore",
    "subjectId": "frau-weber",
    "topic": "childhood hometown"
  }
}
```

- The model **never invents new character canon, world lore, or out-of-scope facts**. It deflects gracefully in character and records a deduplicated `CreatorSignal` in `users/<id>/state/creator-signals.jsonl` with `shareApproved: false`.
- Signals stay **100% local by default**. An explicit opt-in review screen lets learners submit anonymized topic/lore gaps to course authors or *Loci* Cartographers so real humans fill the gap.

### Community Bridge Packs & 3-Rung Compute Ladder
When a common detour is answered by a human creator (or verified and promoted as an overlay patch per [`docs/CONTENT_MODEL.md §9`](./CONTENT_MODEL.md#9-provenance--adaptations)), what gets shared is tiny: text plus a quantized 384-byte `i8` embedding (`embeddingQ8`)—`< 1 KB` per detour (`10,000` detours `< 8 MB`). Over time, synced bridge packs turn repeated detours into zero-LLM lookups.

For live VRM character calls on constrained hardware (e.g. an older phone):
1. **Rung 1 — Local Beat Anchor + Community Bridge Match (`0` LLM compute, `< 10 ms`):** `match_utterance_to_beat` using token/bigram overlap + Engine 1 cosine similarity.
2. **Rung 2 — Personal P2P / Homelab Borrow (`iroh` QUIC):** Sends an encrypted ~2 KB turn request to a paired awake desktop, laptop, or home seedbox (`did:key` network) and streams the reply back.
3. **Rung 3 — Light On-Device Fallback:** Uses the tiny mobile GGUF preset if installed, or a gentle authored in-character nudge back to the active beat when completely off-grid.

### Uninterrupted Flow → Post-Session Debrief
- Zero red-pen interruptions mid-conversation. Turns append locally to `users/<id>/state/practice-sessions/<sessionId>.jsonl`.
- After the session ends, a `PracticeSessionDebrief` summarizes strengths, recurring grammar or subject misconceptions, links directly to teacher `.vtt` `MediaClip`s / workbook pages, proposes 1-click FSRS cards, and emits an `events.jsonl` `LearningEvent` (`gradingSource: "assistant"`).

---

## 5. Obsidian-Native `## Scene / Dialogue` Authoring Syntax

Story-beat writers author branching scenes directly in `world/loci/story-beats/*.md`—no raw JSON required. `core::loci::parse_markdown_beats` parses `### Beat: <id>` headings into a validated `content::Activity` (`kind: "activity.quest"`, `origin: "native"`):

```markdown
## Scene / Dialogue

### Beat: opening
- **Speaker:** [[frau-weber]]
- **Line:** "Guten Morgen! Was darf es heute sein?"
- **Audio:** `assets/audio/weber_opening.opus`
- **Anchor -> `ask-quantity`:**
  - **Intent:** Greet and ask to buy bread or rolls
  - **Examples:** "Ich hätte gern Brötchen." | "Zwei Brote, bitte."
  - **Button:** "Ich hätte gern frische Brötchen, bitte."
- **Anchor -> `just-browsing`:**
  - **Intent:** Politely say they are just looking or leaving
  - **Examples:** "Ich schaue nur, danke." | "Tschüss!"
  - **Button:** "Ich schaue mich nur um, danke!"

### Beat: ask-quantity
- **Speaker:** [[frau-weber]]
- **Line:** "Sehr gern—frisch aus dem Ofen! Wie viele darf ich einpacken?"
- **Next:** `end`
```

- `[[character-id]]` and `[[character-id|Alias]]` wikilinks work cleanly with Obsidian Graph View; `parse_markdown_beats` strips the brackets into `speaker`.
- Both `->` and `→` are accepted inside `Anchor -> \`target-id\`:`.
- If a beat has neither `Anchor` nor `Next`, it defaults to `next: "end"`, and an implicit `Scene::End { id: "end" }` node is appended whenever `"end"` is referenced.
- If a character has a `voice_pack:` frontmatter field in `world/loci/characters/<id>.md`, dynamic off-script bridges use that consented voice pack while beat `Audio:` files always play first.

---

## 6. Classical ML & Signal-Processing Exoskeleton (Zero-LLM & LLM Force Multiplier)

**Build order:** Ship the **Classical ML & DSP layer first** (before wiring the optional Tier 3 LLM sidecar). It delivers immediate magic to **100% of learners** — including older hardware, Barebones setups, and people who prefer zero LLMs on their device — while serving as a high-precision exoskeleton when an opt-in local LLM *is* enabled.

### A. Universal Cross-Language & Cross-Subject Foundation
1. **Unicode Normalization + Sliding Character `1–5`-Grams:** Works identically across every human script without heavy neural tokenizers — absorbing typos and missing diacritics on alphabetic/syllabic scripts (Latin, Cyrillic, Arabic, Devanagari, Greek, decomposed Hangul jamo) and matching compound words on spaceless scripts (Mandarin/Cantonese, Japanese Kanji/Kana, Thai).
2. **Data-Driven `< 500 KB` Language & Subject Packs:** Rather than hardcoding rules in Rust, `lang-<iso>` packs supply frequency lists, grapheme-to-IPA tables, and common beginner error patterns; tool/subject packs supply hotkey synonym tables and structural checks (Blender, filmmaking, CAD, electronics, math).
3. **Bayesian Knowledge Tracing (BKT) / Elo Skill-vs-Difficulty Tracking:** Subject-agnostic probability math over `events.jsonl` concept tags (`de:grammar:dative`, `3d:blender:bevel`, `film:lighting:three-point`, `elec:kicad:schematic`), distinguishing a one-off slip from a genuine conceptual gap.
4. **Deterministic Misconception Inspectors:** Zero-hallucination checkers catching real beginner pitfalls before any model runs — grammar morphology (`die Tisch` → `der Tisch`), Blender unapplied scale / non-manifold edges, filmmaking 180° axis / shutter mismatches, or math/electronics unit errors (`kΩ` vs `Ω`).

### B. The 5 Force-Multiplier Loops for Optional Local LLMs (`1B–4B`)
1. **85–90% Compute Shield:** Classical n-grams, TF-IDF, and Community Bridge Packs resolve most quest turns and searches in `< 5 ms` with near-zero CPU/battery draw; the LLM only wakes up for genuinely novel detours or open-ended dialogue.
2. **Surgical `~250`-Token Micro-Prompts:** BM25 + embeddings retrieve only the top 2 relevant lore lines and top 2 teacher `.vtt` quotes, letting a small local model run `10–15×` faster with far fewer hallucinations.
3. **Pre-Computed Verified Diagnostics:** Deterministic morphology/unit/tool checks run *first* (`0.2 ms`) and pass verified facts + exact teacher clip citations *into* the LLM so debriefs explain real mistakes instead of inventing fake corrections.
4. **Post-Generation Classical Guardrail:** A `0.1 ms` vocab/concept scorer checks LLM draft replies before display (e.g., catching `C1` vocabulary leaking into an `A1` scene) and requests simpler phrasing when needed.
5. **The Distillation Flywheel:** Human-verified detours (`origin: "user"`) and approved `conceptEdges` condense back into `< 1 KB` **Community Bridge Packs** with n-gram/vector signatures — making **Zero-LLM Barebones** smarter over time for everyone.

### C. The 7 Zero-LLM Magical Capabilities
1. **Cross-Course "Aha! Micro-Refreshers":** Prerequisite-graph belief propagation walks backward along `conceptEdges` whenever a learner misses consecutive items or replays the same clip, surfacing the exact 30–45 second building-block clip from an *earlier* course.
2. **Zero-Typing Auto-Mined Audio/Video Cloze Cards:** TF-IDF salience + morphological distractor mining turns real teacher `.vtt` `MediaClip`s into multimedia cloze flashcards with the real instructor's voice on the back — zero manual typing and zero AI-authored sentences.
3. **"Leech Pair" Detection & Contrast Cards (+ *Loci* Separation):** Pairwise confusion-matrix tracking spots mixed-up pairs (`kennen` vs. `wissen`, `der` vs. `das`, `Bevel` vs. `Chamfer`, `Aperture` vs. `Shutter`), surfacing side-by-side 2D Contrast Cards and placing confused concepts on distinct spatial landmarks in *Loci*.
4. **Unified Pronunciation & Intonation Trainer (`speak.prosody` / `activity.prosody`):** Combines pure DSP (`YIN` pitch extraction + Dynamic Time Warping `DTW` alignment — `0 MB` models) with local/browser speech-recognition word & phoneme alignment to score both *what* you said and *how* it sounded in one attempt, paired with a 4-rung mimicry reference chain: Human Teacher slice → Prosody-Shaped Piper TTS → OS TTS → Harmonic Curve Hum. First-class content kinds are registered in `core/src/content.rs` and `docs/CONTENT_MODEL.md`.
5. **Smart Video Timeline (Auto-Chapters, Silence Trim & Whiteboard Cleanup):** Perceptual `64-bit dHash` frame change detection adds chapter ticks to unchaptered lectures; audio RMS/VAD glides over dead air during board erasures; Sauvola adaptive thresholding turns dim board frames into crisp study diagrams.
6. **Personalized Memory Half-Life & Anti-Burnout "Peak Stop" Pacing:** Fits personal FSRS decay weights after ~150–200 reviews and uses CUSUM response-latency drift detection to gently suggest stopping when working memory saturates (anti-toxic, never farming empty streaks).
7. **"Goldilocks (`95–98%` Known)" Story & Open-Video Matcher:** Intersects imported open readers (Bloom Library / Gutenberg) and Open Video transcripts against the learner's live FSRS concept graph to highlight comprehensible-input media right in the sweet spot.

### D. Audio-File Parity & Adaptive *Loci* Journey Weaver
- **Full Video + Audio Parity:** Every capability that reads audio from a video — `.vtt` clip extraction (`audio.mp3`, `audio.m4a`, `audio.ogg`, `audio.wav`, `audio.opus`, `podcast.mp3`, `lesson.mp3` + `<stem>.vtt` / `audio.vtt` / `transcript.vtt`), background STT job discovery, Teacher Clip Search (`audio_clip` & `video_clip`), Smart Coach refreshers & cloze drills, Visual Melody `YIN`/`DTW` prosody drills, clickable transcript seeking, playback speed (`0.75×–2×`), progress resume, and Seed Bank seeding — applies identically to standalone audio files.
- **Human-Authored Story Arcs + ML Journey Weaver (`world/loci/_templates/story-arc.md` & `core/src/classical_ml.rs::weave_adaptive_learning_path`):** Humans author narrative arc frameworks in Obsidian (`world/loci/story-arcs/*.md` with `### Chapter: <id>` blueprints specifying `location`, `characters`, `udc_code`, `level`, `concepts`, `modalities`, and `unlock_beat`). The pure-Rust weaver dynamically slots every shelved course, video, audio lesson, mapped book page range, practice checkpoint, and `LociStoryBeat` quest into those chapters, collapses cross-course `lessonOverlaps` (`score ≥ 45`) into expandable **Alternate Teacher Angles**, injects prerequisite micro-refreshers ahead of weak BKT skills, respects UDC `2` religious neutrality, and automatically re-weaves whenever new content is added. Classic course-by-course study (`Shelf List` / `Atlas Map`) stays one click away.
