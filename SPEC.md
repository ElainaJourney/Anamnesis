# Open Learning Archive Specification (`v1.0`)

## 1. Core Principles
* **Filesystem-as-Database:** Every course lives in a human-readable folder structure. Videos, PDFs, notes, and quizzes remain 100% usable outside the platform.
* **Client-First, Server-Optional:** Clients can run locally against disk folders (storing progress in `IndexedDB`) and flush their event log to a self-hosted server (e.g., HexOS/TrueNAS) whenever connected.
* **Content vs. State Separation:** Course folders are strictly read-only content. User progress, streaks, and FSRS memory states live in a separate append-only **Learning Event Log** (`events.jsonl`).
* **Human-First Ethos:** Zero generative AI content or art in the core spec.
* **Ability-Aware & Spatial-Ready:** Lessons, quiz items, and flashcards include optional `concepts` (skill tags) and `context` (3D/VR spatial hooks) that 2D clients safely ignore.

---

## 2. Filesystem Standard
Numeric prefixes (`01_`, `02_`) guarantee ordering even if `course.json` is omitted.

```text
/courses/
└── german-a2-mastery/                      # Course slug (folder name)
    ├── course.json                         # Master manifest (syllabus, assets, external links)
    ├── cover.jpg                           # Optional thumbnail
    ├── 01_Noun_Gender/                     # Module 1
    │   ├── 01_Why_Gender_Matters.md        # Lesson body text / instructor notes
    │   ├── 01_Why_Gender_Matters.mp4       # Lesson video
    │   ├── 01_Why_Gender_Matters.vtt       # Matching subtitles (same basename)
    │   ├── 01_Why_Gender_Matters.quiz.json # Graded quiz (Google Forms or native)
    │   ├── 02_Gender_Rules_Sheet.pdf       # Attached downloadable resource
    │   └── 03_Vocab_Deck.deck.json         # Optional FSRS flashcard deck
    └── 02_Accusative_Case/                 # Module 2
        └── 01_Direct_Objects.md
```

### Auto-Discovery Rules
* **Lesson Grouping:** Files sharing the same basename inside a module folder (e.g., `01_Why_Gender_Matters.mp4`, `.vtt`, `.md`, `.quiz.json`) automatically bind to the same lesson view.
* **Open Courses (Khan Academy, Crash Course, etc.):** Use the exact same folder layout with `license` and `sourceUrl` populated so community-built spatial environments or decks can target them by `id`.

---

## 3. Core Schemas

### A. `course.json` (Course Manifest)
```json
{
  "schemaVersion": 1,
  "id": "german-a2-mastery",
  "title": "German A2 Mastery",
  "instructor": "Course Creator",
  "subject": "language:de",
  "license": "personal-archive",
  "sourcePlatform": "thinkific",
  "sourceUrl": "https://courses.example.com/courses/take/german-a2",
  "archivedAt": "2026-12-12T15:00:00Z",
  "concepts": ["de:grammar:noun-gender", "de:grammar:accusative"],
  "context": {
    "defaultEnvironment": "cafe"
  },
  "modules": [
    {
      "id": "01_Noun_Gender",
      "title": "Noun Gender",
      "lessons": [
        {
          "id": "01_Why_Gender_Matters",
          "title": "Why Noun Gender Matters",
          "sourceUrl": "https://courses.example.com/courses/take/german-a2/lessons/12345",
          "assets": [
            { "type": "notes", "file": "01_Why_Gender_Matters.md", "status": "archived" },
            { "type": "video", "file": "01_Why_Gender_Matters.mp4", "status": "expected" },
            {
              "type": "quiz",
              "file": "01_Why_Gender_Matters.quiz.json",
              "sourcePlatform": "google-forms",
              "externalUrl": "https://docs.google.com/forms/d/e/1FAIpQL.../viewform",
              "status": "pending"
            }
          ]
        }
      ]
    }
  ]
}
```
* **Asset `status` values:** `archived`, `expected`, `pending`, `drm-protected`.

---

### B. `*.quiz.json` (Quiz Schema)
Directly compatible with the `schemaVersion: 1` JSON exported by the Firefox extension:

```json
{
  "schemaVersion": 1,
  "meta": {
    "title": "Why Noun Gender Matters",
    "description": "",
    "courseId": "german-a2-mastery",
    "lessonId": "01_Noun_Gender/01_Why_Gender_Matters",
    "sourcePlatform": "google-forms",
    "sourceUrl": "https://docs.google.com/forms/d/e/.../viewscore?...",
    "exportedAt": "2026-12-12T15:10:00Z",
    "graded": true
  },
  "questions": [
    {
      "id": "q-01",
      "question": "Welcher Artikel passt zu \"Brötchen\"?",
      "type": "radio",
      "options": ["der", "die", "das"],
      "correct": ["das"],
      "feedback": "Nouns ending in -chen are always neuter (das).",
      "images": [],
      "concepts": ["de:grammar:noun-gender", "de:vocab:broetchen"],
      "context": {
        "theme": "cafe",
        "anchor": "bakery_counter"
      }
    }
  ]
}
```
* **Supported `type` values:** `context`, `radio`, `checkbox`, `select`, `text`, `grid-radio`, `grid-checkbox`.
* **Grid items** replace `options`/`correct` with `columns: [...]` and `rows: [{ "label": "...", "correct": [...] }]`.

---

### C. `events.jsonl` (Learning Event Log & Open API)
Append-only JSON Lines (one event per line). Used for offline mobile sync, retroactive streak computation, FSRS scheduling, and third-party tool integrations (FreeCAD, Blender, music trainers, VR clients).

```json
{
  "id": "0193c1a2-7b30-7000-8000-000000000002",
  "timestamp": "2026-12-12T15:30:00Z",
  "client": "web-mvp",
  "verb": "answered",
  "modality": "reading",
  "target": {
    "courseId": "german-a2-mastery",
    "lessonId": "01_Noun_Gender/01_Why_Gender_Matters",
    "itemId": "q-01"
  },
  "evaluations": [
    { "concept": "de:grammar:noun-gender", "outcome": "pass", "fsrsRating": 3 }
  ],
  "result": { "score": 1.0, "durationSec": 45, "positionSec": 0 }
}
```
* **Valid `verb` values:** `watched`, `completed`, `answered`, `reviewed`, `practiced`, `produced`.
* **Valid `modality` values:** `reading`, `listening`, `writing`, `speaking`, `practical`.
* **Retroactive Streaks:** Never stored as a mutable counter; computed dynamically by grouping `LearningEvent` timestamps by local calendar day so offline queues merge with zero conflicts.

---

## 4. Tiered Local Knowledge & Response Analysis
To build a unified inventory of things known (tracking both **receptive/passive** and **productive/active** mastery):
1. **Tier 1 (Deterministic, Zero-AI):** Exact/fuzzy matching, lemma/glossary tagging (e.g., Goethe A1–B1 lists), mechanical error detection.
2. **Tier 2 (Tiny Local Embeddings, ~30–90 MB):** CPU-only semantic similarity (`all-MiniLM-L6-v2` / ONNX) to bridge synonyms across courses and grade near-miss short answers.
3. **Tier 3 (Opt-In Local LLM):** Strictly optional, disabled-by-default local adapter (Ollama / `llama.cpp`) for free-form writing/speaking diagnostics and ability-aware conversation practice.
