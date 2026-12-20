# Adapter contract — how a platform plugs into Anamnesis

**Status:** proposal. This is the contract every platform adapter targets, so that "add a
platform" means "write one adapter" and the desktop/Godot clients never learn the platform.

The canonical output shape lives in `core/src/import_bundle.rs` (`ImportBundle`); the model it
feeds lives in `docs/CONTENT_MODEL.md`.

## One adapter does four things

1. **Detect** — decide, from the current tab URL/DOM, whether this page belongs to the platform.
2. **Extract** — walk the platform's structure (API or rendered DOM) into an `ImportBundle`.
3. **Describe media, don't download** — for each video/audio/image/pdf, emit a media item with a
   `resolver` + `url`; the download layer resolves it later (`docs/CONTENT_MODEL.md` §7).
4. **Report** — set `source` (platform/url/contentHash) and include a `concepts` list when
   discoverable.

## The ImportBundle (canonical shape)

```json
{
  "schemaVersion": 1,
  "id": "german-a1",
  "title": "German A1",
  "source": { "platform": "thinkific", "url": "…", "contentHash": "…" },
  "concepts": [ { "id": "de:grammar:gender", "label": "Noun Gender" } ],
  "collections": [ { "id": "01_Welcome", "title": "Welcome", "level": "A1", "items": ["lesson-1"] } ],
  "items": [ { "id": "lesson-1", "kind": "lesson", "title": "…", "sourceUrl": "…", "body": "…", "media": ["m1"], "exercises": ["ex-1"] } ],
  "exercises": [ { "id": "ex-1", "kind": "radio", "…": "…" } ],
  "media": [ { "id": "m1", "kind": "video", "resolver": "wistia", "url": "…", "asset": "video.mp4" } ]
}
```

- Top-level `id` and `title` identify the course/bundle as a whole (essential when a multi-module course emits one entry per module in `collections[]`; single-collection bundles may omit them and fall back to `collections[0]`).
- `collections[].items` is an **ordered** list of item ids (paths/units/sections).
- `items[].kind` is `lesson` | `note` | `activity`; an `activity` item carries `activity`.
- `exercises[]` use `content::Exercise`; aliases (`radio`, `word_enter`, …) are accepted and
  normalised to canonical kinds by `ImportBundle::normalize()`.
- `media[]` is never downloaded here — it is a locator + resolver.

`core` runs `ImportBundle::validate()` before writing; it rejects unknown schema versions,
duplicate ids, and dangling references. Exercise `kind` is preserved verbatim for unknown kinds
(no guessing), so new content from a newer adapter never breaks an older core.

## Adapter responsibilities & rules

- **No downloads in the adapter.** Resolver only.
- **DRM boundary unchanged.** Widevine/FairPlay/EME content is flagged `drm-protected` and never
  bypassed; text/transcript/PDF/quiz are still archived.
- **Provenance.** `source.platform` is required; `origin` on exercises is set by the importer
  (defaults to a machine tier, not `native`/`user`).
- **Idempotent + resumable.** Re-running the adapter on the same source should yield the same
  `contentHash`; partial extraction should be safe to retry.

## Message API (extension)

Existing adapters use `THINKIFIC_*` / `GOOGLE_FORMS` messages injected via `activeTab`. The
contract for new adapters is the same pattern with a platform-neutral result:

- `ADAPTER_DETECT` → `{ platform, supported: bool }`
- `ADAPTER_EXTRACT` → an `ImportBundle` (JSON), which the extension hands to `core` via the bridge
  or writes directly for later import.

(Names are illustrative; the extension side is the implementer's choice as long as it emits an
`ImportBundle`.)

## Testing / fixtures

- One golden fixture per adapter under `tests/fixtures/` (a recorded `ImportBundle`, redacted of
  credentials and personal data).
- `core` tests assert `validate()`/`normalize()` behaviour against those fixtures.
- The existing `python3 tests/verify.py` keeps running the extension/spec checks; adapter fixtures
  join it when an adapter lands.

## Migration

The current Thinkific and Google Forms adapters write `course.json`/`*.quiz.json` directly. They
are migrated to emit an `ImportBundle` incrementally (fixture-first), then `core` becomes the
single writer. Until then both paths coexist; nothing breaks.
