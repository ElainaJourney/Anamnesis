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
    true_false: 'choice.single', truefalse: 'choice.single', word_options: 'choice.single',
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
    intonation: 'speak.prosody', prosody: 'speak.prosody', melody: 'speak.prosody',
    pitch_curve: 'speak.prosody', 'pitch-curve': 'speak.prosody',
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

  function safeSegment(raw) {
    const out = String(raw || '')
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-+|-+$/g, '');
    return out || 'item';
  }

  /** Build a bundle with safe defaults from a partial adapter result. */
  function buildImportBundle(partial) {
    const p = partial || {};
    const out = {
      schemaVersion: SCHEMA_VERSION,
      source: Object.assign({ platform: '' }, p.source || {}),
      concepts: Array.isArray(p.concepts) ? p.concepts : [],
      collections: Array.isArray(p.collections) ? p.collections : [],
      items: Array.isArray(p.items) ? p.items : [],
      exercises: Array.isArray(p.exercises) ? p.exercises : [],
      media: Array.isArray(p.media) ? p.media : []
    };
    if (p.id != null && String(p.id).trim()) out.id = String(p.id).trim();
    if (p.title != null && String(p.title).trim()) out.title = String(p.title).trim();
    return out;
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
      if (item.activity) {
        validateActivityInto(item.activity, errors);
      }
    }

    for (const ex of exercises) {
      validateExerciseInto(ex, errors);
    }

    return { ok: errors.length === 0, errors };
  }

  function validateExerciseInto(ex, errors) {
    if (!ex || typeof ex !== 'object') {
      errors.push('exercise must be an object');
      return;
    }
    const id = String(ex.id || '').trim();
    if (!id) errors.push('exercise id must not be empty');
    if (!String(ex.kind || '').trim()) errors.push('exercise ' + (id || '?') + ' has an empty kind');
    if (ex.grading === 'instructor') {
      if (!ex.grader) {
        errors.push('exercise ' + id + ': instructor grading requires a grader');
      } else {
        if (ex.grader.source !== 'instructor') {
          errors.push('exercise ' + id + ': instructor grading but grader.source is not instructor');
        }
        if (!ex.grader.role) {
          errors.push('exercise ' + id + ': instructor grader is missing a role');
        }
      }
    }
  }

  function validateActivityInto(act, errors) {
    const aid = String((act && act.id) || '').trim();
    if (!aid) errors.push('activity id must not be empty');
    if (!String((act && act.kind) || '').trim()) errors.push('activity ' + (aid || '?') + ' has an empty kind');
    const scenes = (act && Array.isArray(act.scenes)) ? act.scenes : [];
    if (scenes.length === 0) {
      errors.push('activity ' + aid + ' has no scenes');
      return;
    }
    if (
      act.completion &&
      act.completion.mode === 'minPercent' &&
      Number(act.completion.minPercent) > 100
    ) {
      errors.push('activity ' + aid + ' has minPercent > 100');
    }
    const sceneIds = new Set();
    for (const sc of scenes) {
      const sid = String((sc && sc.id) || '').trim();
      if (!sid) {
        errors.push('activity ' + aid + ' has a scene with an empty id');
        continue;
      }
      if (sceneIds.has(sid)) errors.push('activity ' + aid + ' has duplicate scene id ' + sid);
      sceneIds.add(sid);
    }
    for (const sc of scenes) {
      if (!sc) continue;
      if (sc.kind === 'choice') {
        const choices = Array.isArray(sc.choices) ? sc.choices : [];
        if (choices.length === 0) {
          errors.push('activity ' + aid + ' choice scene ' + sc.id + ' has no choices');
        }
        for (const ch of choices) {
          if (ch && ch.next && !sceneIds.has(ch.next)) {
            errors.push('activity ' + aid + ' references unknown scene ' + ch.next);
          }
        }
      } else if (sc.kind === 'beat') {
        const anchors = Array.isArray(sc.anchors) ? sc.anchors : [];
        const hasNext = typeof sc.next === 'string' && sc.next.trim().length > 0;
        if (anchors.length === 0 && !hasNext) {
          errors.push('activity ' + aid + ' beat scene ' + sc.id + ' has no anchors or next target');
        }
        for (const a of anchors) {
          const target = a && typeof a.next === 'string' ? a.next.trim() : '';
          if (!target) {
            errors.push('activity ' + aid + ' beat scene ' + sc.id + ' has an anchor with an empty next target');
          } else if (!sceneIds.has(target)) {
            errors.push('activity ' + aid + ' references unknown scene ' + target);
          }
        }
        if (hasNext && !sceneIds.has(sc.next.trim())) {
          errors.push('activity ' + aid + ' references unknown scene ' + sc.next.trim());
        }
      } else if ((sc.kind === 'narration' || sc.kind === 'exercise') && sc.next) {
        if (!sceneIds.has(sc.next)) {
          errors.push('activity ' + aid + ' references unknown scene ' + sc.next);
        }
      }
      if (sc.kind === 'exercise' && sc.exercise) {
        validateExerciseInto(sc.exercise, errors);
      }
    }
  }

  /** Map a content-model Exercise onto a SPEC quiz question (best-effort, common kinds). */
  function exerciseToQuizQuestion(exercise) {
    const ex = exercise || {};
    const payload = ex.payload || {};
    const answer = ex.answer || {};
    const kind = normalizeKind(ex.kind || '');
    const q = { question: ex.prompt || '' };
    if (ex.id) q.id = String(ex.id);
    if (Array.isArray(ex.concepts) && ex.concepts.length) q.concepts = ex.concepts.slice();

    switch (kind) {
      case 'choice.single':
        q.type = 'radio';
        q.options = Array.isArray(payload.options) ? payload.options.slice() : [];
        q.correct = Array.isArray(answer.correct) ? answer.correct.slice() : [];
        break;
      case 'choice.multiple':
        q.type = 'checkbox';
        q.options = Array.isArray(payload.options) ? payload.options.slice() : [];
        q.correct = Array.isArray(answer.correct) ? answer.correct.slice() : [];
        break;
      case 'text.short':
        q.type = 'text';
        q.correct = Array.isArray(answer.correct) ? answer.correct.slice() : [];
        break;
      case 'context':
        q.type = 'context';
        q.body = ex.prompt || '';
        break;
      default:
        q.type = 'context';
        q.body = '[' + (kind || 'unknown') + ' not yet converted]' + (ex.prompt ? ': ' + ex.prompt : '');
    }
    return q;
  }

  /**
   * Convert an ImportBundle into a SPEC course manifest: collections→modules, items→lessons,
   * media→lesson assets. Uses `Spec.buildCourseManifest` when `Spec` (or `AnamnesisSpec`) is
   * available; otherwise returns the raw options. Quiz *payloads* are produced separately via
   * `exerciseToQuizQuestion`.
   */
  function importBundleToCourse(bundle, Spec) {
    const S = Spec || (typeof globalThis !== 'undefined' ? globalThis.AnamnesisSpec : null);
    const first = (bundle.collections && bundle.collections[0]) || {};
    const rawCourseId =
      (bundle.id && String(bundle.id).trim()) ||
      first.id ||
      (bundle.source && bundle.source.platform) ||
      'archived-course';
    const courseId = safeSegment(rawCourseId) === 'item' ? 'archived-course' : safeSegment(rawCourseId);
    const courseTitle =
      (bundle.title && String(bundle.title).trim()) ||
      first.title ||
      (bundle.source && bundle.source.platform) ||
      'Archived Course';

    const modules = (bundle.collections || []).map((col, mi) => {
      const usedIds = new Set();
      const lessons = (col.items || []).map((itemId) => {
        const item = (bundle.items || []).find((i) => i && i.id === itemId) || {};
        let baseId = safeSegment(item.id || itemId);
        let lessonId = baseId;
        let suffix = 2;
        while (usedIds.has(lessonId)) {
          lessonId = baseId + '-' + suffix++;
        }
        usedIds.add(lessonId);

        const lesson = {
          id: lessonId,
          title: item.title || itemId,
          sourceUrl: item.sourceUrl || '',
          assets: []
        };
        if (item.body) {
          lesson.assets.push({ type: 'notes', file: 'lesson.md', status: 'archived' });
        }
        for (const mid of item.media || []) {
          const m = (bundle.media || []).find((x) => x && x.id === mid);
          if (m) {
            const file = m.asset || ('media/' + safeSegment(m.id));
            lesson.assets.push({
              type: m.kind,
              file: file,
              externalUrl: m.url || undefined,
              status: 'pending'
            });
          }
        }
        const hasQuiz = (item.exercises || []).some((eid) =>
          (bundle.exercises || []).some((e) => e && e.id === eid)
        );
        if (hasQuiz) {
          lesson.assets.push({ type: 'quiz', file: 'quiz_01/quiz.json', status: 'pending' });
        }
        return lesson;
      });
      return { id: 'Module_' + (mi + 1), title: col.title, lessons };
    });

    const options = {
      id: courseId,
      title: courseTitle,
      sourcePlatform: bundle.source.platform,
      sourceUrl: (bundle.source && bundle.source.url) || '',
      concepts: (bundle.concepts || []).map((c) => c.id),
      modules
    };
    return S ? S.buildCourseManifest(options) : options;
  }

  /** Map a SPEC quiz question back onto a content-model Exercise (common kinds). */
  function specQuestionToExercise(q, index) {
    const ex = {
      id: (q && q.id) || ('q_' + (index + 1)),
      kind: 'context',
      version: 1,
      prompt: (q && (q.question || '')) || '',
      concepts: (q && Array.isArray(q.concepts)) ? q.concepts.slice() : []
    };
    const correct = (q && Array.isArray(q.correct)) ? q.correct.slice() : [];
    switch (q && q.type) {
      case 'radio':
        ex.kind = 'choice.single';
        ex.payload = { options: (q && Array.isArray(q.options)) ? q.options.slice() : [] };
        ex.answer = { correct: correct };
        break;
      case 'checkbox':
        ex.kind = 'choice.multiple';
        ex.payload = { options: (q && Array.isArray(q.options)) ? q.options.slice() : [] };
        ex.answer = { correct: correct };
        break;
      case 'text':
        ex.kind = 'text.short';
        ex.answer = { correct: correct };
        break;
      case 'context':
        ex.kind = 'context';
        ex.prompt = (q && (q.body || q.question || '')) || '';
        break;
      default:
        ex.kind = 'context';
        ex.prompt = (q && (q.body || q.question || '')) || ('[' + (q && q.type) + ' not yet converted]');
    }
    return ex;
  }

  /** Convert a SPEC quiz payload's questions into content-model exercises. */
  function specQuizToExercises(payload) {
    const qs = (payload && Array.isArray(payload.questions)) ? payload.questions : [];
    return qs.map((q, i) => specQuestionToExercise(q, i));
  }

  function classifyStreamMediaKind(stream) {
    const k = String((stream && stream.kind) || '').toLowerCase();
    if (k === 'captions') return 'captions';
    if (/audio/.test(k)) return 'audio';
    return 'video';
  }

  /** Map a video/audio/caption stream onto an ImportMedia entry (resolver hint, no download). */
  function streamToMedia(stream, index, allStreams) {
    const s = stream || {};
    const idx = typeof index === 'number' ? index : 0;
    const kind = String(s.kind || '').toLowerCase();
    const mediaKind = classifyStreamMediaKind(s);
    let resolver = 'direct';
    if (s.wistiaId) resolver = 'wistia';
    else if (kind === 'hls' || kind === 'dash') resolver = 'hls';

    // Number duplicate streams per-kind (`video.mp4`, `video_2.mp4`; `video.vtt`, `video_2.vtt`)
    // rather than using the mixed-stream array index.
    let sameKindOrd = 0;
    if (Array.isArray(allStreams)) {
      for (let i = 0; i < idx && i < allStreams.length; i++) {
        if (classifyStreamMediaKind(allStreams[i]) === mediaKind) sameKindOrd++;
      }
    }

    const base = mediaKind === 'video' ? 'video' : (mediaKind === 'audio' ? 'audio' : 'video');
    const ext = mediaKind === 'video' ? '.mp4' : (mediaKind === 'audio' ? '.mp3' : '.vtt');
    const asset = sameKindOrd > 0 ? (base + '_' + (sameKindOrd + 1) + ext) : (base + ext);

    return {
      id: 'media_' + (idx + 1),
      kind: mediaKind,
      asset: asset,
      resolver: resolver,
      url: s.url || '',
      clip: null
    };
  }

  const api = {
    SCHEMA_VERSION,
    normalizeKind,
    buildImportBundle,
    normalizeImportBundle,
    validateImportBundle,
    exerciseToQuizQuestion,
    importBundleToCourse,
    specQuestionToExercise,
    specQuizToExercises,
    streamToMedia
  };

  root.AnamnesisImportBundle = api;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = api;
  }
})(typeof globalThis !== 'undefined' ? globalThis : (typeof window !== 'undefined' ? window : this));
