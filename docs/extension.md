# extension/ — Firefox archiver (MV3)

Offline-first archiver for Thinkific courses and Google Forms quizzes, usable with or
without the Desktop app.

## What it does
- Scrapes courses/quizzes → human-readable archive, standalone `.quiz.html`, offline
  `index.html` (inline video + audio playback), ZIP export (`lib/exporter.js`, `lib/gform-parser.js`).
- Persists manifest/files/events in IndexedDB (`background.js:33`), queues `.mp4` downloads,
  records streaks.
- Syncs to Desktop over the Companion Bridge (`lib/desktop-bridge.js`) with an offline queue.

## Where it starts
- `manifest.json`: background page `background.js`; content script `adapters/google-forms.js`;
  popup + sidebar + import tab (`manifest.json:47-71`).

## What it depends on
- Firefox WebExtension APIs (`storage`, `downloads`, `scripting`, `activeTab`, `tabs`);
  IndexedDB. Optional `nativeMessaging` host + HTTP bridge at `127.0.0.1:47291`.

## What's stubbed / rough edges
- No filesystem read: disk truth comes from `downloads.search` + Desktop hydrate
  (`background.js:630,766`).
- Writes its events to an extension-owned `state/events.extension.jsonl` outbox (never the canonical
  log); the desktop folds it in via `core::migrate::fold_extension_events_outbox`.
- Native Messaging host is declared, but HTTP is the working fallback (`desktop-bridge.js:8-14`).
