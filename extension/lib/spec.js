/**
 * lib/spec.js — Shared Open Learning Archive SPEC v1.0 helpers & browser API wrappers.
 *
 * Loaded in:
 *   - Background script (manifest.json -> background.scripts)
 *   - Google Forms content script (manifest.json -> content_scripts)
 *   - Thinkific content script (injected on-demand via popup.js -> scripting.executeScript)
 *   - Popup UI (popup/popup.html)
 *
 * Exposes `globalThis.AnamnesisSpec` (and CommonJS `module.exports` for tests).
 */
(function (root) {
  'use strict';

  // ===========================================================================
  // 1. Constants & SPEC v1.0 Enums
  // ===========================================================================

  const SCHEMA_VERSION = 1;
  // Internal extension archive format stamp (separate from SPEC `schemaVersion: 1`).
  // Bumping this automatically reconciles/migrates legacy cached records in IndexedDB
  // before any download action so stale pre-v1.1 or buggy data never lingers.
  const ARCHIVE_FORMAT_VERSION = 2;

  // Valid `status` values for course.json lesson assets (see SPEC.md Section 3A)
  const VALID_ASSET_STATUSES = ['archived', 'expected', 'pending', 'drm-protected'];

  // Valid `type` values for *.quiz.json items (see SPEC.md Section 3B)
  const VALID_QUESTION_TYPES = [
    'context',
    'radio',
    'checkbox',
    'select',
    'text',
    'grid-radio',
    'grid-checkbox'
  ];

  // Keys stored in browser.storage.local (lightweight metadata, caches, settings).
  // Large course files & binary PDFs live in IndexedDB inside background.js.
  const STORAGE_KEYS = {
    LINK_REGISTRY: 'anamnesis_link_registry', // formId -> Thinkific lesson bridge map
    SETTINGS: 'anamnesis_settings',           // User toggle preferences from popup
    GFORM_CACHE_PREFIX: 'gform_cache_',       // Pre-submit multi-page Google Forms cache
    TRACKED_SITES: 'anamnesis_tracked_sites'  // Opt-in Thinkific origins for automatic streak tracking
  };

  const DEFAULT_SETTINGS = {
    archiveSetupComplete: false,          // Triggers friendly first-launch onboarding screen
    archiveFolder: 'Anamnesis',           // Subfolder inside browser Downloads (e.g. Downloads/Anamnesis/courses/...)
    autoCaptureLinkedForms: true,         // Zero-click save into course folder when landing on viewscore
    autoSubmitGoogleFormsForAnswers: false, // OFF by default: auto-submits linked forms in background to reach viewscore
    downloadVideosAutomatically: true,    // Automatically download non-DRM .mp4 videos into SPEC folder
    bundlePdfsInZip: true,                // Fetch & store PDF binaries
    includeHtmlQuizzesInZip: true,        // Also emit standalone interactive .quiz.html alongside .quiz.json
    trackActivityForStreaks: true,        // Record LearningEvents (streaks, grades, completions) locally & for desktop sync
    syncEventsToDiskFile: true,           // Keep `<archiveFolder>/state/events.extension.jsonl` (extension-owned outbox) updated on disk
    desktopSyncMode: 'auto',              // 'auto' (native -> http) | 'native' | 'http' | 'off'
    desktopBridgeUrl: 'http://127.0.0.1:47291'
  };

  // IMPORTANT (Firefox vs Chrome):
  // Firefox's `browser.*` API is strictly Promise-based and throws a TypeError if
  // given a Chrome-style callback as the final argument. Detect which API we have
  // once here and branch cleanly in storage/messaging wrappers below.
  const isBrowserPromiseApi = typeof browser !== 'undefined' && Boolean(browser.runtime);
  const extApi = isBrowserPromiseApi
    ? browser
    : (typeof chrome !== 'undefined' && chrome.runtime ? chrome : null);

  // ===========================================================================
  // 2. Naming, Slugs & URL Parsing Helpers
  // ===========================================================================

  /**
   * Convert a human course title into a URL/folder-safe lowercase slug
   * (e.g., "German A2: Brötchen!" -> "german-a2-brotchen").
   */
  function slugify(text, fallback) {
    const base = String(text || '')
      .normalize('NFKD')
      .replace(/[\u0300-\u036f]/g, '')
      .replace(/ß/g, 'ss')
      .replace(/[^a-zA-Z0-9\s-_]/g, '')
      .trim()
      .toLowerCase()
      .replace(/[\s_]+/g, '-')
      .replace(/-+/g, '-')
      .replace(/^-|-$/g, '');
    return base || (fallback || 'untitled');
  }

  /**
   * Clean a module/lesson title into a cross-platform filesystem-safe name segment.
   * Strips emojis (both surrogate-pair and BMP dingbats like ✏️), trademarks (®, ™),
   * commas, illegal OS path characters, and leading/trailing dots.
   */
  function safeFileSegment(text, fallback) {
    const cleaned = String(text || '')
      .replace(/[\uD800-\uDFFF]/g, '')              // Surrogate-pair emojis (👋, 📝, 🎉)
      .replace(/[\u2600-\u27BF\uFE0F]/g, '')        // BMP symbols & dingbats (✏️, ✅)
      .replace(/[®™©,;!\u2018\u2019#%]/g, '')       // Trademark symbols, commas, `#` & `%` (which break URL/asset paths!)
      .replace(/[<>:"/\\|?*\x00-\x1f]/g, '')        // OS-illegal path chars
      .replace(/\s+/g, '_')
      .replace(/_+/g, '_')
      .replace(/^[._]+|[._]+$/g, '')                // Never start/end with dot or underscore
      .slice(0, 72);
    return cleaned || (fallback || 'Untitled');
  }

  /**
   * Sanitize a multi-segment relative path for `browser.downloads.download`,
   * cleaning each path component individually and rejecting `.` / `..` segments.
   */
  function sanitizeRelativePath(relPath) {
    return String(relPath || '')
      .replace(/\\/g, '/')
      .split('/')
      .map((seg) =>
        seg
          .replace(/[\uD800-\uDFFF]/g, '')
          .replace(/[<>:"|?*\x00-\x1f]/g, '')
          .trim()
          .replace(/^\.+|\.+$/g, '')
      )
      .filter((seg) => seg && seg !== '.' && seg !== '..')
      .join('/');
  }

  /**
   * Sanitize a user-chosen archive folder path (relative to the browser Downloads directory).
   * Strips leading slashes, `..` traversal segments, and illegal filesystem characters.
   */
  function sanitizeArchiveFolder(folder) {
    const clean = sanitizeRelativePath(folder || 'Anamnesis');
    return clean || 'Anamnesis';
  }

  /**
   * Build the full Downloads-relative path for a file inside the SPEC v1.1 archive:
   *   `<archiveFolder>/courses/<courseId>/<relativePath>`
   */
  function buildArchiveDiskPath(archiveFolder, courseId, relativePath) {
    const rootDir = sanitizeArchiveFolder(archiveFolder);
    const cleanCourse = slugify(courseId, 'archived-course');
    const cleanRel = sanitizeRelativePath(relativePath);
    return rootDir + '/courses/' + cleanCourse + (cleanRel ? '/' + cleanRel : '');
  }

  /** Zero-pad numeric prefixes ("01", "02", ...) so folders sort naturally on disk. */
  function padIndex(num, width) {
    return String(num).padStart(width || 2, '0');
  }

  /** Build a SPEC.md ordered folder/file ID (e.g., "01_Why_Gender_Matters"). */
  function formatOrderedId(index1Based, title, fallbackPrefix) {
    return padIndex(index1Based, 2) + '_' + safeFileSegment(title, fallbackPrefix || 'Item');
  }

  /**
   * Extract a stable Google Forms ID from any Google Forms URL format, including:
   *   - `https://docs.google.com/forms/d/e/<id>/viewform`
   *   - `https://docs.google.com/forms/u/0/d/e/<id>/viewscore` (multi-account Google login!)
   *   - `https://docs.google.com/forms/d/<id>/viewform`
   *   - `https://forms.gle/<shortId>` (prefixed with "short_" until resolved)
   */
  function extractGoogleFormId(url) {
    if (!url) return null;
    const FORM_PATH_RE = /\/forms\/(?:u\/\d+\/)?d\/(?:e\/)?([^/?#]+)/i;
    try {
      const parsed = new URL(url, 'https://docs.google.com');
      const m = parsed.pathname.match(FORM_PATH_RE);
      if (m) return m[1];
      if (/forms\.gle$/i.test(parsed.hostname)) {
        const seg = parsed.pathname.replace(/^\/+|\/+$/g, '');
        return seg ? 'short_' + seg : null;
      }
      return null;
    } catch (_) {
      // Fallback regex when `URL` is unavailable or input is malformed
      const m = String(url).match(FORM_PATH_RE);
      if (m) return m[1];
      const sm = String(url).match(/https?:\/\/forms\.gle\/([^/?#]+)/i);
      return sm ? 'short_' + sm[1] : null;
    }
  }

  /** True if the URL points to Google Forms (full or forms.gle short link). */
  function isGoogleFormsUrl(url) {
    if (!url) return false;
    return /^https?:\/\/(docs\.google\.com\/forms\/|forms\.gle\/)/i.test(String(url).trim());
  }

  /** True if the URL points to Khan Academy (any language subdomain). */
  function isKhanAcademyUrl(url) {
    if (!url) return false;
    return /^https?:\/\/([a-z0-9-]+\.)?khanacademy\.org(\/|$)/i.test(String(url).trim());
  }

  /**
   * Detect feedback, survey, evaluation, testimonial, or bug-report forms across
   * EN/DE/ES/FR/IT/PT/NL so opt-in auto-progress NEVER submits placeholder answers
   * to an instructor's feedback form!
   */
  const FEEDBACK_SURVEY_RE = /\b(feedback|survey|evaluation|course\s+review|lesson\s+review|rate\s+this|tell\s+us\s+what\s+you\s+think|how\s+did\s+we\s+do|share\s+your\s+thoughts|suggestions?|testimonials?|report\s+(?:a\s+)?(?:bug|problem|issue|typo|mistake)|contact\s+us|umfrage|r[uü]ckmeldung|bewertung|encuesta|comentarios|sondage)\b/i;

  function isFeedbackOrSurveyText(text) {
    return FEEDBACK_SURVEY_RE.test(String(text || ''));
  }

  /** Normalize a question title for fuzzy matching between viewform cache and viewscore. */
  function normalizeQuestionKey(text) {
    return String(text || '').replace(/\s*\*$/, '').trim().toLowerCase();
  }

  // ===========================================================================
  // 3. SPEC v1.0 Schema Builders (Quiz & Course Manifest)
  // ===========================================================================

  /**
   * Normalize a single scraped question object into the SPEC.md v1.0 shape,
   * assigning a stable ID (`q-01` for gradable items, `ctx-01` for reading cards).
   */
  function normalizeQuestion(q, index1Based) {
    const type = VALID_QUESTION_TYPES.includes(q.type) ? q.type : 'text';
    const prefix = type === 'context' ? 'ctx-' : 'q-';
    const id = q.id || (prefix + padIndex(index1Based, 2));

    const base = {
      id: id,
      question: String(q.question || ''),
      type: type
    };

    if (type === 'context') {
      base.body = String(q.body || '');
      base.images = Array.isArray(q.images) ? q.images : [];
    } else if (type === 'grid-radio' || type === 'grid-checkbox') {
      base.columns = Array.isArray(q.columns) ? q.columns : [];
      base.rows = Array.isArray(q.rows)
        ? q.rows.map((r) => ({
            label: String(r.label || ''),
            correct: Array.isArray(r.correct) ? r.correct : []
          }))
        : [];
      base.feedback = String(q.feedback || '');
      base.images = Array.isArray(q.images) ? q.images : [];
    } else {
      base.options = Array.isArray(q.options) ? q.options : [];
      base.correct = Array.isArray(q.correct) ? q.correct : [];
      base.feedback = String(q.feedback || '');
      base.images = Array.isArray(q.images) ? q.images : [];
    }

    // Preserve optional spatial/concept-graph metadata if supplied
    if (Array.isArray(q.concepts) && q.concepts.length > 0) {
      base.concepts = q.concepts;
    }
    if (q.context && typeof q.context === 'object' && Object.keys(q.context).length > 0) {
      base.context = q.context;
    }

    return base;
  }

  /** Build a complete SPEC.md v1.0 `*.quiz.json` payload. */
  function buildQuizPayload(options) {
    const opts = options || {};
    const meta = opts.meta || {};
    const rawQuestions = Array.isArray(opts.questions) ? opts.questions : [];

    let qCounter = 0;
    let ctxCounter = 0;
    const questions = rawQuestions.map((q) => {
      if (q.type === 'context') {
        ctxCounter++;
        return normalizeQuestion(q, ctxCounter);
      }
      qCounter++;
      return normalizeQuestion(q, qCounter);
    });

    const normalizedMeta = {
      title: String(meta.title || 'Offline Quiz'),
      description: String(meta.description || ''),
      sourcePlatform: String(meta.sourcePlatform || 'google-forms'),
      sourceUrl: String(meta.sourceUrl || ''),
      exportedAt: meta.exportedAt || new Date().toISOString(),
      graded: Boolean(meta.graded)
    };

    // Only attach course/lesson links when bridged to a parent course
    if (meta.courseId) normalizedMeta.courseId = String(meta.courseId);
    if (meta.lessonId) normalizedMeta.lessonId = String(meta.lessonId);

    return {
      schemaVersion: SCHEMA_VERSION,
      meta: normalizedMeta,
      questions: questions
    };
  }

  /**
   * Count how many gradable questions in a quiz payload have captured answer keys.
   * Returns `{ known, total }` (context/reading cards are excluded).
   */
  function countKnownAnswers(payload) {
    let known = 0;
    let total = 0;
    const questions = (payload && Array.isArray(payload.questions)) ? payload.questions : [];
    for (const q of questions) {
      if (!q || q.type === 'context') continue;
      total++;
      if (q.type === 'grid-radio' || q.type === 'grid-checkbox') {
        const rows = Array.isArray(q.rows) ? q.rows : [];
        if (rows.length > 0 && rows.every((r) => Array.isArray(r.correct) && r.correct.length > 0)) {
          known++;
        }
      } else if (Array.isArray(q.correct) && q.correct.length > 0) {
        known++;
      }
    }
    return { known: known, total: total };
  }

  /**
   * Smart-merge an incoming quiz capture with an existing archived quiz for the same slot.
   *
   * Why this matters: Some instructors turn OFF Google Forms' "Show correct answers" setting
   * on missed questions, so `viewscore` only confirms answers you got right (`1/1`). Merging
   * across attempts preserves every previously captured answer key, teacher note, dropdown
   * option list, and embedded image while filling in newly discovered answers!
   */
  function mergeQuizPayloads(existingPayload, incomingPayload) {
    if (!existingPayload || !Array.isArray(existingPayload.questions)) return incomingPayload;
    if (!incomingPayload || !Array.isArray(incomingPayload.questions)) return existingPayload;

    const existingByTypedKey = new Map();
    const existingByTitleKey = new Map();
    existingPayload.questions.forEach((eq) => {
      if (!eq) return;
      const tKey = normalizeQuestionKey(eq.question);
      existingByTypedKey.set(tKey + '::' + eq.type, eq);
      if (!existingByTitleKey.has(tKey)) existingByTitleKey.set(tKey, eq);
    });

    const mergedQuestions = incomingPayload.questions.map((iq) => {
      const tKey = normalizeQuestionKey(iq.question);
      const prev = existingByTypedKey.get(tKey + '::' + iq.type) || existingByTitleKey.get(tKey);
      if (!prev) return iq;

      const merged = Object.assign({}, iq);
      if (iq.type === 'grid-radio' || iq.type === 'grid-checkbox') {
        const prevRowMap = new Map();
        (prev.rows || []).forEach((r) => prevRowMap.set(normalizeQuestionKey(r.label), r));
        merged.rows = (iq.rows || []).map((row) => {
          const prevRow = prevRowMap.get(normalizeQuestionKey(row.label));
          const hasNew = Array.isArray(row.correct) && row.correct.length > 0;
          const hasOld = prevRow && Array.isArray(prevRow.correct) && prevRow.correct.length > 0;
          return {
            label: row.label,
            correct: hasNew ? row.correct : (hasOld ? prevRow.correct : [])
          };
        });
      } else if (iq.type !== 'context') {
        const hasNewCorrect = Array.isArray(iq.correct) && iq.correct.length > 0;
        const hasOldCorrect = Array.isArray(prev.correct) && prev.correct.length > 0;
        if (!hasNewCorrect && hasOldCorrect) {
          merged.correct = prev.correct.slice();
        }
        if ((!iq.options || iq.options.length === 0) && Array.isArray(prev.options) && prev.options.length > 0) {
          merged.options = prev.options.slice();
          if (iq.type === 'text' && prev.type === 'select') merged.type = 'select';
        }
      }

      if (!merged.feedback && prev.feedback) merged.feedback = prev.feedback;
      if ((!merged.images || merged.images.length === 0) && Array.isArray(prev.images) && prev.images.length > 0) {
        merged.images = prev.images.slice();
      }
      return merged;
    });

    const mergedMeta = Object.assign({}, existingPayload.meta || {}, incomingPayload.meta || {}, {
      graded: Boolean((existingPayload.meta && existingPayload.meta.graded) || (incomingPayload.meta && incomingPayload.meta.graded)),
      exportedAt: (incomingPayload.meta && incomingPayload.meta.exportedAt) || new Date().toISOString()
    });
    if (!mergedMeta.description && existingPayload.meta && existingPayload.meta.description) {
      mergedMeta.description = existingPayload.meta.description;
    }

    return buildQuizPayload({ meta: mergedMeta, questions: mergedQuestions });
  }

  /** Build a complete SPEC.md v1.0 `course.json` manifest. */
  function buildCourseManifest(options) {
    const opts = options || {};
    const id = slugify(opts.id || opts.slug || opts.title, 'archived-course');
    const manifest = {
      schemaVersion: SCHEMA_VERSION,
      id: id,
      title: String(opts.title || 'Archived Course'),
      instructor: String(opts.instructor || ''),
      subject: String(opts.subject || ''),
      license: String(opts.license || 'personal-archive'),
      sourcePlatform: String(opts.sourcePlatform || 'thinkific'),
      sourceUrl: String(opts.sourceUrl || ''),
      archivedAt: opts.archivedAt || new Date().toISOString(),
      concepts: Array.isArray(opts.concepts) ? opts.concepts : [],
      modules: Array.isArray(opts.modules) ? opts.modules : []
    };
    if (Array.isArray(opts.assets) && opts.assets.length > 0) {
      manifest.assets = opts.assets;
    }
    if (opts.context && typeof opts.context === 'object') {
      manifest.context = opts.context;
    }
    return manifest;
  }

  /**
   * Self-healing pre-flight manifest reconciler (SPEC v1.1).
   *
   * Inspects an existing `course.json` against actual disk files (`diskPaths`) and
   * IndexedDB records (`idbPaths`) and automatically repairs stale or legacy state:
   *   1. Deduplicates lessons that share the same source URL or Thinkific `/lessons/<id>`
   *      (e.g., when folder sanitization changed `02_M1,_L1_...` -> `02_M1_L1_...`).
   *   2. Removes legacy pre-v1.1 flat lesson assets (`<lessonId>.md`, `.mp4`, `.quiz.json`, etc.)
   *      and stray Thinkific header logos (`/course-player-logos/`) mistakenly placed in lessons.
   *   3. Collapses duplicate quiz slots inside a lesson that point to the exact same canonical
   *      Google Form ID (keeping the best archived/lowest-numbered slot).
   *   4. Reconciles `status: "archived"` against disk + IndexedDB reality: if a file was
   *      deleted from disk (and isn't backed up in IndexedDB), resets its status to
   *      `expected` (video) or `pending` (notes/quiz/PDF/image) so the next download repairs it!
   */
  function reconcileCourseManifest(manifest, opts) {
    const stats = {
      mergedDuplicateLessons: 0,
      removedLegacyAssets: 0,
      collapsedDuplicateQuizzes: 0,
      repairedMissingOnDisk: 0
    };
    const obsoleteFilePaths = [];
    const missingOnDiskButInIdb = [];
    const remappedLessonKeys = {}; // old "<mod>/<lesson>" -> new "<mod>/<lesson>"

    if (!manifest || !Array.isArray(manifest.modules)) {
      return { manifest: manifest, stats: stats, obsoleteFilePaths: obsoleteFilePaths, missingOnDiskButInIdb: missingOnDiskButInIdb, remappedLessonKeys: remappedLessonKeys };
    }

    const diskPaths = (opts && opts.diskPaths instanceof Set) ? opts.diskPaths : new Set();
    const idbPaths = (opts && opts.idbPaths instanceof Set) ? opts.idbPaths : new Set();
    const verifyDisk = Boolean(opts && opts.verifyDisk);

    const STATUS_RANK = { pending: 1, expected: 2, 'drm-protected': 3, archived: 4 };

    // Identify SPEC v1.1 nested lesson asset filenames vs legacy v1.0 flat filenames
    const isSpecV11LessonAssetFile = (file) => {
      if (!file) return true;
      const f = String(file);
      return (
        f === 'lesson.md' ||
        f === 'video.mp4' ||
        /^video(?:_[^/]+)?\.vtt$/i.test(f) ||
        /^assets\/.+$/i.test(f) ||
        /^quiz_(?:\d+|native)\/quiz\.json$/i.test(f) ||
        /^[^/]+\.deck\.json$/i.test(f)
      );
    };

    const lessonIdentityKey = (lesson) => {
      const url = String((lesson && lesson.sourceUrl) || '').split('?')[0].replace(/\/+$/, '');
      const numMatch = url.match(/\/(?:lessons|quizzes|pdfs|downloads|audios|videos|presentations|surveys|multimedia|assignments|texts|html_items|discussions|exams)\/(\d+)/i);
      if (numMatch) return 'lesson_num:' + numMatch[1];
      if (url) return 'url:' + url.toLowerCase();
      return 'id:' + String((lesson && lesson.id) || '');
    };

    const hasNoisyChars = (id) => /[,\u2600-\u27BF\uD800-\uDFFF®™©!;]/.test(String(id || ''));

    const clone = JSON.parse(JSON.stringify(manifest));

    // 1. Reconcile top-level course assets (`assets/logo.png`, `assets/cover.jpg`, etc.)
    if (Array.isArray(clone.assets)) {
      const seenCourseAssetFiles = new Set();
      clone.assets = clone.assets.filter((a) => {
        if (!a || !a.file) return false;
        if (seenCourseAssetFiles.has(a.file)) return false;
        seenCourseAssetFiles.add(a.file);
        if (verifyDisk && a.status === 'archived' && !diskPaths.has(a.file)) {
          if (idbPaths.has(a.file)) {
            missingOnDiskButInIdb.push(a.file);
          } else {
            a.status = 'pending';
            stats.repairedMissingOnDisk++;
          }
        }
        return true;
      });
    }

    // 1B. Auto-heal synthetic ghost modules (e.g., stray `27_Module_27` or `01_Course_Lessons`
    //     created by an earlier DOM fallback) by folding duplicate lessons back into the real module
    const isGhostModuleId = (id) =>
      /^\d+_Module_\d+$/i.test(String(id || '')) ||
      /^01_(?:Lessons|Course_Lessons)$/i.test(String(id || ''));

    const realLessonsByKey = new Map();
    (clone.modules || []).forEach((mod) => {
      if (!mod || isGhostModuleId(mod.id)) return;
      (mod.lessons || []).forEach((lesson) => {
        if (!lesson) return;
        const idKey = lessonIdentityKey(lesson);
        if (idKey && !realLessonsByKey.has(idKey)) {
          realLessonsByKey.set(idKey, { mod: mod, lesson: lesson });
        }
      });
    });

    if (realLessonsByKey.size > 0) {
      clone.modules = (clone.modules || []).filter((mod) => {
        if (!mod || !isGhostModuleId(mod.id)) return true;
        const remaining = [];
        (mod.lessons || []).forEach((lesson) => {
          if (!lesson) return;
          const idKey = lessonIdentityKey(lesson);
          const realTarget = idKey ? realLessonsByKey.get(idKey) : null;
          if (!realTarget) {
            remaining.push(lesson);
            return;
          }
          stats.mergedDuplicateLessons++;
          remappedLessonKeys[mod.id + '/' + lesson.id] =
            realTarget.mod.id + '/' + realTarget.lesson.id;
          realTarget.lesson.sourceUrl = realTarget.lesson.sourceUrl || lesson.sourceUrl;
          realTarget.lesson.assets = (realTarget.lesson.assets || []).concat(lesson.assets || []);
        });
        mod.lessons = remaining;
        return remaining.length > 0;
      });
    }

    // 2. Reconcile every module & lesson
    clone.modules = (clone.modules || []).map((mod) => {
      const dedupedLessons = [];
      const byIdentity = new Map();

      (mod.lessons || []).forEach((lesson) => {
        if (!lesson) return;
        const idKey = lessonIdentityKey(lesson);
        const existing = byIdentity.get(idKey);
        if (!existing) {
          byIdentity.set(idKey, lesson);
          dedupedLessons.push(lesson);
          return;
        }
        // Merge duplicate lessons (preferring the cleaner sanitized folder ID)
        stats.mergedDuplicateLessons++;
        const keepNewId = hasNoisyChars(existing.id) && !hasNoisyChars(lesson.id);
        const oldId = keepNewId ? existing.id : lesson.id;
        const winnerId = keepNewId ? lesson.id : existing.id;
        if (oldId !== winnerId) {
          remappedLessonKeys[mod.id + '/' + oldId] = mod.id + '/' + winnerId;
        }
        existing.id = winnerId;
        existing.title = lesson.title || existing.title;
        existing.sourceUrl = lesson.sourceUrl || existing.sourceUrl;
        existing.assets = (existing.assets || []).concat(lesson.assets || []);
      });

      mod.lessons = dedupedLessons.map((lesson) => {
        const cleanedAssets = [];
        const seenAssetKey = new Map();
        const quizByCanonicalFormId = new Map();

        (lesson.assets || []).forEach((rawAsset) => {
          if (!rawAsset) return;
          const a = Object.assign({}, rawAsset);

          // Strip stray macOS exFAT AppleDouble sidecars (`._*`) if any ever entered a manifest
          if (a.file && /(?:^|\/)\._/.test(String(a.file))) {
            stats.removedLegacyAssets++;
            return;
          }

          // Drop phantom empty-stream DRM video entries fabricated on non-video lessons by older builds
          if (
            a.type === 'video' &&
            a.status === 'drm-protected' &&
            (!Array.isArray(a.streams) || a.streams.length === 0)
          ) {
            stats.removedLegacyAssets++;
            return;
          }

          // Strip stray course-header logos from lesson assets (they belong in `<course>/assets/logo.*`)
          if (a.type === 'image' && a.externalUrl && /\/course-player-logos\//i.test(a.externalUrl)) {
            stats.removedLegacyAssets++;
            if (a.file) obsoleteFilePaths.push(mod.id + '/' + lesson.id + '/' + a.file);
            return;
          }

          // Strip legacy pre-v1.1 flat lesson asset names (e.g. `02_M1,_L1_....md` / `.quiz.json`)
          if (a.file && !isSpecV11LessonAssetFile(a.file)) {
            stats.removedLegacyAssets++;
            obsoleteFilePaths.push(mod.id + '/' + lesson.id + '/' + a.file);
            obsoleteFilePaths.push(mod.id + '/' + a.file);
            return;
          }

          // Deduplicate quiz slots sharing the exact same canonical Google Form ID
          if (a.type === 'quiz') {
            const fid = extractGoogleFormId(a.externalUrl);
            if (fid && !fid.startsWith('short_')) {
              const prevQuiz = quizByCanonicalFormId.get(fid);
              if (prevQuiz) {
                stats.collapsedDuplicateQuizzes++;
                const prevRank = STATUS_RANK[prevQuiz.status] || 0;
                const curRank = STATUS_RANK[a.status] || 0;
                if (curRank > prevRank) prevQuiz.status = a.status;
                if (a.externalUrl && /\/viewscore/i.test(a.externalUrl)) {
                  prevQuiz.externalUrl = a.externalUrl;
                }
                if (a.file && a.file !== prevQuiz.file) {
                  obsoleteFilePaths.push(mod.id + '/' + lesson.id + '/' + a.file);
                }
                return;
              }
              quizByCanonicalFormId.set(fid, a);
            }
          }

          // Deduplicate identical `(type, file)` asset entries (keeping higher status)
          const ak = (a.type || '') + '::' + (a.file || a.externalUrl || '');
          const prev = seenAssetKey.get(ak);
          if (prev) {
            if ((STATUS_RANK[a.status] || 0) > (STATUS_RANK[prev.status] || 0)) {
              prev.status = a.status;
            }
            if (a.externalUrl && (!prev.externalUrl || /forms\.gle\//i.test(prev.externalUrl))) {
              prev.externalUrl = a.externalUrl;
            }
            if (Array.isArray(a.streams) && a.streams.length > (prev.streams || []).length) {
              prev.streams = a.streams;
            }
            return;
          }
          seenAssetKey.set(ak, a);
          cleanedAssets.push(a);
        });

        // Reconcile each asset's `archived` status against real disk + IndexedDB presence,
        // and heal legacy false-positive `drm-protected` flags (e.g. from the word "license"
        // in lesson text or "drm" inside an S3 query signature hash).
        const REAL_DRM_URL_RE = /(?:\bwidevine\b|\bfairplay\b|\bplayready\b|\bvdocipher\b|\binkrypt\b|[/_.-](?:drm|cenc)(?:[/_.-]|$)|drm[-_.]?license)/i;
        const isUrlActuallyDrm = (rawUrl) => {
          const s = String(rawUrl || '');
          if (!s) return false;
          const withoutQuery = s.split('?')[0].split('#')[0];
          return REAL_DRM_URL_RE.test(withoutQuery);
        };
        cleanedAssets.forEach((a) => {
          if (
            a.type === 'video' &&
            a.status === 'drm-protected' &&
            Array.isArray(a.streams) &&
            a.streams.length > 0
          ) {
            const hasPlayableMp4OrWistia = a.streams.some((s) => s && (s.kind === 'mp4' || s.kind === 'wistia'));
            const hasExplicitDrmStream = a.streams.some(
              (s) => s && (isUrlActuallyDrm(s.url) || /\.mpd(\?|$|#)/i.test(String(s.url || '')))
            );
            if (hasPlayableMp4OrWistia || !hasExplicitDrmStream) {
              a.streams.forEach((s) => {
                if (s) s.drmProtected = false;
              });
              const relVidPath = mod.id + '/' + lesson.id + '/' + (a.file || 'video.mp4');
              a.status = verifyDisk && diskPaths.has(relVidPath) ? 'archived' : 'expected';
              stats.repairedMissingOnDisk++;
            }
          }
          if (!verifyDisk || a.status !== 'archived' || !a.file) return;
          const relPath = mod.id + '/' + lesson.id + '/' + a.file;
          if (a.type === 'video') {
            if (!diskPaths.has(relPath)) {
              a.status = 'expected';
              stats.repairedMissingOnDisk++;
            }
          } else {
            const onDisk = diskPaths.has(relPath);
            const inIdb = idbPaths.has(relPath);
            if (!onDisk && !inIdb) {
              a.status = 'pending';
              stats.repairedMissingOnDisk++;
            } else if (!onDisk && inIdb) {
              missingOnDiskButInIdb.push(relPath);
            }
          }
        });

        lesson.assets = cleanedAssets;
        return lesson;
      });

      return mod;
    });

    return {
      manifest: clone,
      stats: stats,
      obsoleteFilePaths: [...new Set(obsoleteFilePaths)],
      missingOnDiskButInIdb: [...new Set(missingOnDiskButInIdb)],
      remappedLessonKeys: remappedLessonKeys
    };
  }

  // ===========================================================================
  // 4. Cross-Browser Storage & Messaging Wrappers
  // ===========================================================================

  /** Read a single key from `storage.local` (returns null if missing). */
  async function storageGet(key) {
    const area = extApi && extApi.storage ? extApi.storage.local : null;
    if (!area) return null;
    try {
      if (isBrowserPromiseApi) {
        const items = await area.get(key);
        return items && items[key] !== undefined ? items[key] : null;
      }
      return await new Promise((resolve) => {
        area.get(key, (items) => {
          resolve(items && items[key] !== undefined ? items[key] : null);
        });
      });
    } catch (_) {
      return null;
    }
  }

  /** Write a single key/value pair to `storage.local`. */
  async function storageSet(key, value) {
    const area = extApi && extApi.storage ? extApi.storage.local : null;
    if (!area) return;
    const obj = {};
    obj[key] = value;
    try {
      if (isBrowserPromiseApi) {
        await area.set(obj);
        return;
      }
      await new Promise((resolve) => {
        area.set(obj, () => resolve());
      });
    } catch (_) {
      // Ignore storage errors gracefully
    }
  }

  /** Send a message to `background.js` and await its JSON response. */
  async function sendRuntimeMessage(message) {
    if (!extApi || !extApi.runtime || !extApi.runtime.sendMessage) {
      return { ok: false, error: 'Runtime messaging unavailable' };
    }
    try {
      if (isBrowserPromiseApi) {
        const reply = await extApi.runtime.sendMessage(message);
        return reply || { ok: false, error: 'No response' };
      }
      return await new Promise((resolve) => {
        extApi.runtime.sendMessage(message, (reply) => {
          if (extApi.runtime.lastError) {
            resolve({ ok: false, error: extApi.runtime.lastError.message });
          } else {
            resolve(reply || { ok: false, error: 'No response' });
          }
        });
      });
    } catch (err) {
      return { ok: false, error: err ? err.message : String(err) };
    }
  }

  /** Load merged user settings (defaults + saved overrides). */
  async function getSettings() {
    const saved = await storageGet(STORAGE_KEYS.SETTINGS);
    return Object.assign({}, DEFAULT_SETTINGS, saved || {});
  }

  /** Load the Google Form ID -> Thinkific Lesson bridge registry. */
  async function getLinkRegistry() {
    return (await storageGet(STORAGE_KEYS.LINK_REGISTRY)) || {};
  }

  // ===========================================================================
  // 5. Public Exports
  // ===========================================================================

  const AnamnesisSpec = {
    SCHEMA_VERSION: SCHEMA_VERSION,
    ARCHIVE_FORMAT_VERSION: ARCHIVE_FORMAT_VERSION,
    VALID_ASSET_STATUSES: VALID_ASSET_STATUSES,
    VALID_QUESTION_TYPES: VALID_QUESTION_TYPES,
    STORAGE_KEYS: STORAGE_KEYS,
    DEFAULT_SETTINGS: DEFAULT_SETTINGS,
    extApi: extApi,
    isBrowserPromiseApi: isBrowserPromiseApi,
    slugify: slugify,
    safeFileSegment: safeFileSegment,
    sanitizeRelativePath: sanitizeRelativePath,
    sanitizeArchiveFolder: sanitizeArchiveFolder,
    buildArchiveDiskPath: buildArchiveDiskPath,
    padIndex: padIndex,
    formatOrderedId: formatOrderedId,
    extractGoogleFormId: extractGoogleFormId,
    isGoogleFormsUrl: isGoogleFormsUrl,
    isKhanAcademyUrl: isKhanAcademyUrl,
    isFeedbackOrSurveyText: isFeedbackOrSurveyText,
    normalizeQuestionKey: normalizeQuestionKey,
    normalizeQuestion: normalizeQuestion,
    buildQuizPayload: buildQuizPayload,
    countKnownAnswers: countKnownAnswers,
    mergeQuizPayloads: mergeQuizPayloads,
    buildCourseManifest: buildCourseManifest,
    reconcileCourseManifest: reconcileCourseManifest,
    storageGet: storageGet,
    storageSet: storageSet,
    sendRuntimeMessage: sendRuntimeMessage,
    getSettings: getSettings,
    getLinkRegistry: getLinkRegistry
  };

  root.AnamnesisSpec = AnamnesisSpec;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = AnamnesisSpec;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
