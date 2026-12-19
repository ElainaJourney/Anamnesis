/**
 * `import_bundle.js` — the adapter output contract (JS side).
 *
 * Mirrors `core/src/import_bundle.rs` so an adapter can emit one normalised JSON bundle that
 * the desktop validates and, in a later phase, writes into the archive. Exposes
 * `globalThis.AnamnesisImportBundle` (and CommonJS `module.exports` for tests).
 *
 * Rules (see `docs/ADAPTER_CONTRACT.md`):
 *   - adapters describe media, they do not download (resolver + url only);
 *   - exercise kinds are normalised onto canonical names via `normalizeKind`;
 *   - `validateImportBundle` checks structure + reference integrity.
 */
(function (root) {
  'use strict';

  const SCHEMA_VERSION = 1;

  // Mirrors `normalize_kind` in core/src/content.rs. Unknown names pass through unchanged.
  const KIND_ALIASES = {
    radio: 'choice.single', multiple_choice: 'choice.single', mc: 'choice.single',
    true_false: 'choice.single', truefalse: 'choice.single',
    checkbox: 'choice.multiple', multiple_select: 'choice.multiple', multiselect: 'choice.multiple',
    grid_radio: 'grid.select', grid_checkbox: 'grid.select',
    textentry: 'text.short', shortanswer: 'text.short', word_enter: 'text.short',
    sentence_enter: 'text.short', dictation: 'text.short',
    extendedtext: 'text.long', longanswer: 'text.long', essay: 'text.long',
    input_table: 'table.input', formula: 'expression',
    gapmatch: 'cloze', fill_in_the_blanks: 'cloze', fillintheblanks: 'cloze', drag_the_words: 'cloze',
    orderinteraction: 'order.items', sequence: 'order.items', puzzle: 'order.items',
    wordbank: 'order.tokens', tap_the_words: 'order.tokens', reorder: 'order.tokens',
    matchinteraction: 'match.pairs', match_media: 'match.pairs', match_text: 'match.pairs', pairing: 'match.pairs',
    associateinteraction: 'categorize', sort: 'categorize',
    drag_and_drop: 'drag.place', dropzone: 'drag.place',
    hottext: 'mark.words', mark_the_words: 'mark.words', highlight: 'mark.words',
    speak: 'speak.repeat', pronunciation: 'speak.repeat',
    flashcard: 'card.flashcard',
    sliderinteraction: 'slider',
    drawinginteraction: 'construct',
    uploadinteraction: 'upload.file', file_upload: 'upload.file',
    context: 'context', information: 'context', instruction: 'context'
  };

  /** Map a platform / standards / historical kind name onto a canonical kind. */
  function normalizeKind(raw) {
    if (typeof raw !== 'string') return raw;
    const k = raw.trim().toLowerCase();
    return Object.prototype.hasOwnProperty.call(KIND_ALIASES, k) ? KIND_ALIASES[k] : raw;
  }

  /** Build a bundle with safe defaults from a partial adapter result. */
  function buildImportBundle(partial) {
    const p = partial || {};
    return {
      schemaVersion: SCHEMA_VERSION,
      source: Object.assign({ platform: '' }, p.source || {}),
      concepts: Array.isArray(p.concepts) ? p.concepts : [],
      collections: Array.isArray(p.collections) ? p.collections : [],
      items: Array.isArray(p.items) ? p.items : [],
      exercises: Array.isArray(p.exercises) ? p.exercises : [],
      media: Array.isArray(p.media) ? p.media : []
    };
  }

  /** Normalise alias kinds in place. */
  function normalizeImportBundle(bundle) {
    for (const ex of bundle.exercises || []) {
      if (ex && typeof ex.kind === 'string') ex.kind = normalizeKind(ex.kind);
    }
    return bundle;
  }

  /** Validate structure + reference integrity. Returns `{ ok, errors: [] }`. */
  function validateImportBundle(bundle) {
    const errors = [];
    if (!bundle || bundle.schemaVersion !== SCHEMA_VERSION) {
      errors.push('unsupported import bundle schema version');
      return { ok: false, errors };
    }
    if (!bundle.source || !String(bundle.source.platform || '').trim()) {
      errors.push('source.platform is required');
    }

    const items = bundle.items || [];
    const exercises = bundle.exercises || [];
    const media = bundle.media || [];
    const collections = bundle.collections || [];

    function uniqueIds(list, label) {
      const seen = new Set();
      for (const entry of list) {
        const id = String((entry && entry.id) || '').trim();
        if (!id) { errors.push(label + ' id must not be empty'); continue; }
        if (seen.has(id)) errors.push('duplicate ' + label + ' id: ' + id);
        seen.add(id);
      }
      return seen;
    }

    const itemIds = uniqueIds(items, 'item');
    const exerciseIds = uniqueIds(exercises, 'exercise');
    const mediaIds = uniqueIds(media, 'media');
    uniqueIds(collections, 'collection');

    for (const c of collections) {
      for (const id of c.items || []) {
        if (!itemIds.has(id)) errors.push('collection ' + c.id + ' references unknown item ' + id);
      }
    }
    for (const item of items) {
      if (!item) continue;
      const kind = item.kind;
      if (kind === 'activity') {
        if (!item.activity) errors.push('activity item ' + item.id + ' has no activity');
      } else if (kind !== 'lesson' && kind !== 'note') {
        errors.push('item ' + item.id + ' has unknown kind ' + kind);
      }
      for (const id of item.media || []) {
        if (!mediaIds.has(id)) errors.push('item ' + item.id + ' references unknown media ' + id);
      }
      for (const id of item.exercises || []) {
        if (!exerciseIds.has(id)) errors.push('item ' + item.id + ' references unknown exercise ' + id);
      }
    }

    return { ok: errors.length === 0, errors };
  }

  const api = {
    SCHEMA_VERSION,
    normalizeKind,
    buildImportBundle,
    normalizeImportBundle,
    validateImportBundle
  };

  root.AnamnesisImportBundle = api;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : (typeof window !== 'undefined' ? window : this));
