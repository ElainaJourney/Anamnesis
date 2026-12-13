/**
 * adapters/thinkific-tracker.js — Lightweight, read-only live activity tracker for Thinkific sites.
 *
 * Automatically injected ONLY on user-approved custom course origins via Firefox MV3
 * `scripting.registerContentScripts` (zero wildcard all-sites host permissions!).
 *
 * Watches what the learner does on the original Thinkific course site and logs SPEC v1.1
 * `LearningEvent`s into `background.js` (queued locally in IndexedDB, mirrored to
 * `state/events.jsonl`, and synced to the Anamnesis Desktop App):
 *   1. Lesson completions ("Complete & Continue" / "Mark Complete" clicks + initial
 *      retroactive sync of already-completed lessons from Thinkific's Course Player API).
 *   2. Video watching (`<video>` playback ticks + ended/pagehide -> `watched` / `listening`).
 *   3. Text/notes studying (active visible dwell >= 25s -> `practiced` / `reading`).
 *   4. Native Thinkific quiz completions (score % -> graded `completed` event).
 *   5. Also reports active lesson context (`REGISTER_TAB_LESSON`) so clicking a linked
 *      Google Form from Thinkific ALWAYS ties the quiz to the exact lesson even if the
 *      learner never opened the extension popup!
 */
(function () {
  'use strict';

  if (globalThis.__ANAMNESIS_THINKIFIC_TRACKER_LOADED__) return;
  globalThis.__ANAMNESIS_THINKIFIC_TRACKER_LOADED__ = true;

  const Spec = globalThis.AnamnesisSpec || window.AnamnesisSpec;
  const Events = globalThis.AnamnesisEvents || window.AnamnesisEvents;
  if (!Spec || !Events) return;

  // Only run on Thinkific Course Player pages (`/courses/take/<slug>/...`)
  function getCourseSlugFromPath() {
    const m = (window.location.pathname || '').match(/\/courses\/take\/([^/?#]+)/i);
    return m ? m[1] : '';
  }

  // ===========================================================================
  // 1. Course Syllabus & Active Lesson Resolution (Cached per SPA Course)
  // ===========================================================================

  let cachedCourseSlug = '';
  let cachedCourseInfo = null; // { courseId, courseTitle, lessonsById, lessonsByUrl, completedEntries }
  let initialCompletionSyncedForSlug = '';

  async function loadCourseContext(courseSlug) {
    if (!courseSlug) return null;
    if (cachedCourseInfo && cachedCourseSlug === courseSlug) return cachedCourseInfo;

    try {
      const resp = await fetch('/api/course_player/v2/courses/' + encodeURIComponent(courseSlug), {
        credentials: 'include',
        headers: { Accept: 'application/json', 'X-Requested-With': 'XMLHttpRequest' }
      });
      if (!resp.ok) return null;
      const apiData = await resp.json();
      const courseObj = apiData.course || apiData.data || apiData || {};
      const courseId = Spec.slugify(courseObj.slug || courseSlug, courseSlug);
      const courseTitle = courseObj.name || courseObj.title || courseSlug;

      const rawChapters = Array.isArray(apiData.chapters)
        ? apiData.chapters
        : (Array.isArray(courseObj.chapters) ? courseObj.chapters : []);
      const rawContents = Array.isArray(apiData.contents)
        ? apiData.contents
        : (Array.isArray(courseObj.contents) ? courseObj.contents : []);

      const contentById = new Map();
      rawContents.forEach((c) => {
        if (c && c.id != null) contentById.set(String(c.id), c);
      });

      const lessonsByNumericId = new Map();
      const lessonsByUrl = new Map();
      const completedEntries = [];

      const sortedChapters = rawChapters.slice().sort((a, b) => (a.position || 0) - (b.position || 0));
      sortedChapters.forEach((ch, chIdx) => {
        const chTitle = ch.name || ch.title || ('Module ' + (chIdx + 1));
        const moduleId = Spec.formatOrderedId(chIdx + 1, chTitle, 'Module');
        let chContents = [];
        if (Array.isArray(ch.contents) && ch.contents.length > 0) chContents = ch.contents;
        else if (Array.isArray(ch.content_ids) && ch.content_ids.length > 0) {
          chContents = ch.content_ids.map((cid) => contentById.get(String(cid))).filter(Boolean);
        } else {
          chContents = rawContents.filter((c) => String(c.chapter_id) === String(ch.id));
        }
        chContents.sort((a, b) => (a.position || 0) - (b.position || 0));

        chContents.forEach((c, lIdx) => {
          const lTitle = c.name || c.title || ('Lesson ' + (lIdx + 1));
          const lessonId = Spec.formatOrderedId(lIdx + 1, lTitle, 'Lesson');
          const takeUrl = c.take_url
            ? new URL(c.take_url, window.location.origin).href
            : window.location.origin + '/courses/take/' + (courseObj.slug || courseSlug) + '/lessons/' + c.id;

          const ctx = {
            courseId: courseId,
            courseTitle: courseTitle,
            moduleId: moduleId,
            moduleTitle: chTitle,
            lessonId: lessonId,
            lessonTitle: lTitle,
            lessonUrl: takeUrl,
            contentId: String(c.id || '')
          };
          if (c.id != null) lessonsByNumericId.set(String(c.id), ctx);
          lessonsByUrl.set(takeUrl.split('?')[0].replace(/\/+$/, ''), ctx);

          // Check Thinkific completion status fields (`completed`, `is_completed`, `completed_at`)
          const isCompleted = Boolean(c.completed === true || c.is_completed === true || c.completed_at);
          if (isCompleted) {
            completedEntries.push({
              ctx: ctx,
              completedAt: c.completed_at || null
            });
          }
        });
      });

      cachedCourseSlug = courseSlug;
      cachedCourseInfo = {
        courseId: courseId,
        courseTitle: courseTitle,
        lessonsByNumericId: lessonsByNumericId,
        lessonsByUrl: lessonsByUrl,
        completedEntries: completedEntries
      };
      return cachedCourseInfo;
    } catch (_) {
      return null;
    }
  }

  async function resolveActiveLessonContext() {
    const slug = getCourseSlugFromPath();
    if (!slug) return null;
    const info = await loadCourseContext(slug);
    const normUrl = window.location.href.split('?')[0].replace(/\/+$/, '');
    const idMatch = normUrl.match(/\/lessons\/(\d+)/);

    if (info) {
      if (info.lessonsByUrl.has(normUrl)) return info.lessonsByUrl.get(normUrl);
      if (idMatch && info.lessonsByNumericId.has(idMatch[1])) return info.lessonsByNumericId.get(idMatch[1]);
    }

    // Fallback when API is unavailable
    const heading = document.querySelector('.course-player__content h1, .course-player__content h2, main h1, h1');
    const title = (heading && heading.textContent ? heading.textContent.trim() : '') || document.title || 'Lesson';
    return {
      courseId: Spec.slugify(slug, 'thinkific-course'),
      courseTitle: slug,
      moduleId: '01_Lessons',
      moduleTitle: 'Lessons',
      lessonId: Spec.formatOrderedId(1, title, 'Lesson'),
      lessonTitle: title,
      lessonUrl: window.location.href
    };
  }

  // ===========================================================================
  // 2. Initial Sync of Already-Completed Thinkific Lessons (Deduplicated!)
  // ===========================================================================

  async function syncCompletedLessonsFromThinkific() {
    const slug = getCourseSlugFromPath();
    if (!slug || initialCompletionSyncedForSlug === slug) return;
    const info = await loadCourseContext(slug);
    if (!info) return;
    initialCompletionSyncedForSlug = slug;

    const events = [];
    for (const item of (info.completedEntries || [])) {
      const ctx = item.ctx;
      const hasRealDate = Boolean(item.completedAt && !Number.isNaN(Date.parse(item.completedAt)));
      events.push({
        verb: 'completed',
        modality: 'reading',
        timestamp: hasRealDate ? new Date(item.completedAt).toISOString() : new Date().toISOString(),
        target: {
          courseId: ctx.courseId,
          lessonId: ctx.moduleId + '/' + ctx.lessonId,
          platform: 'thinkific',
          title: ctx.lessonTitle,
          url: ctx.lessonUrl
        },
        result: {
          // If Thinkific did not expose an exact completion timestamp, flag `retroactive: true`
          // so lesson completion totals stay accurate without falsely inflating today's streak!
          retroactive: !hasRealDate
        },
        dedupeKey: 'thinkific_complete:' + ctx.courseId + '/' + ctx.moduleId + '/' + ctx.lessonId
      });
    }

    if (events.length > 0) {
      await Spec.sendRuntimeMessage({ type: 'RECORD_LEARNING_EVENTS_BATCH', events: events });
    }
  }

  // ===========================================================================
  // 3. Live Event Observers (Completions, Video Watch Time, Reading Dwell, Native Quiz)
  // ===========================================================================

  const COMPLETE_BTN_RE = /(complete\s*(&|and)\s*continue|mark\s*complete|finish\s*lesson)/i;
  let currentLessonCtx = null;
  let currentLessonUrl = '';
  let dwellStartedAt = Date.now();
  let dwellRecordedForUrl = '';

  // Video watch tracking state
  const boundVideos = new WeakSet();
  let watchedSecondsBuffer = 0;
  let lastVideoTickAt = 0;
  let lastVideoPosSec = 0;
  let lastVideoDurationSec = 0;

  async function emitEvent(ev) {
    try {
      await Spec.sendRuntimeMessage({ type: 'RECORD_LEARNING_EVENT', event: ev });
    } catch (_) {
      // Non-fatal
    }
  }

  async function flushVideoWatchBuffer(reason) {
    if (!currentLessonCtx || watchedSecondsBuffer < 8) return;
    const durationSec = Math.round(watchedSecondsBuffer);
    watchedSecondsBuffer = 0;
    const progress = lastVideoDurationSec > 0
      ? Math.min(1, lastVideoPosSec / lastVideoDurationSec)
      : undefined;

    await emitEvent({
      verb: 'watched',
      modality: 'listening',
      target: {
        courseId: currentLessonCtx.courseId,
        lessonId: currentLessonCtx.moduleId + '/' + currentLessonCtx.lessonId,
        platform: 'thinkific',
        title: currentLessonCtx.lessonTitle,
        url: currentLessonCtx.lessonUrl
      },
      result: {
        durationSec: durationSec,
        positionSec: Math.round(lastVideoPosSec),
        progress: progress
      },
      // Allow multiple distinct watch sessions, deduplicating only rapid double-flushes
      dedupeKey: 'thinkific_watch:' + currentLessonCtx.courseId + '/' + currentLessonCtx.lessonId + ':' + Math.floor(Date.now() / 15000) + ':' + (reason || 'tick')
    });
  }

  function bindVideoElement(video) {
    if (!video || boundVideos.has(video)) return;
    boundVideos.add(video);

    video.addEventListener('play', () => {
      lastVideoTickAt = Date.now();
    });

    video.addEventListener('timeupdate', () => {
      if (video.paused || video.ended) return;
      const now = Date.now();
      if (lastVideoTickAt > 0) {
        const dt = (now - lastVideoTickAt) / 1000;
        if (dt > 0 && dt < 5) watchedSecondsBuffer += dt;
      }
      lastVideoTickAt = now;
      lastVideoPosSec = video.currentTime || 0;
      lastVideoDurationSec = Number.isFinite(video.duration) ? video.duration : 0;

      // Flush every 30 seconds of active video playback
      if (watchedSecondsBuffer >= 30) {
        flushVideoWatchBuffer('tick');
      }
    });

    video.addEventListener('pause', () => {
      lastVideoTickAt = 0;
      flushVideoWatchBuffer('pause');
    });

    video.addEventListener('ended', () => {
      lastVideoTickAt = 0;
      lastVideoPosSec = Number.isFinite(video.duration) ? video.duration : lastVideoPosSec;
      flushVideoWatchBuffer('ended');
    });
  }

  function scanAndBindVideos() {
    document.querySelectorAll('video').forEach(bindVideoElement);
    // Also inspect same-origin Thinkific `/play/` video iframes
    document.querySelectorAll('iframe').forEach((frame) => {
      try {
        if (frame.contentDocument) {
          frame.contentDocument.querySelectorAll('video').forEach(bindVideoElement);
        }
      } catch (_) {
        // Cross-origin iframe — skip
      }
    });
  }

  /** Detect Thinkific's native quiz results card (e.g. "You scored 80%" / "4/5"). */
  function checkNativeQuizCompletion() {
    if (!currentLessonCtx) return;
    const quizResultEl = document.querySelector('[class*="quiz-results"], [data-qa*="quiz-results"], [class*="quiz__results"]');
    if (!quizResultEl) return;
    const text = (quizResultEl.innerText || '').trim();
    if (!text) return;

    let score = undefined;
    const pctMatch = text.match(/(\d+(?:\.\d+)?)\s*%/);
    const fracMatch = text.match(/(\d+)\s*(?:\/|out\s+of)\s*(\d+)/i);
    if (pctMatch) {
      score = Number(pctMatch[1]) / 100;
    } else if (fracMatch && Number(fracMatch[2]) > 0) {
      score = Number(fracMatch[1]) / Number(fracMatch[2]);
    }
    if (typeof score !== 'number' || Number.isNaN(score)) return;

    const dayKey = Events.toLocalDayKey(new Date());
    emitEvent({
      verb: 'completed',
      modality: 'reading',
      target: {
        courseId: currentLessonCtx.courseId,
        lessonId: currentLessonCtx.moduleId + '/' + currentLessonCtx.lessonId,
        itemId: 'quiz_native',
        platform: 'thinkific',
        title: currentLessonCtx.lessonTitle,
        url: currentLessonCtx.lessonUrl
      },
      result: {
        score: score,
        graded: true
      },
      dedupeKey: 'thinkific_quiz:' + currentLessonCtx.courseId + '/' + currentLessonCtx.lessonId + ':' + dayKey + ':' + Math.round(score * 100)
    });
  }

  async function onLessonChanged() {
    await flushVideoWatchBuffer('navigate');
    currentLessonUrl = window.location.href;
    dwellStartedAt = Date.now();
    dwellRecordedForUrl = '';
    currentLessonCtx = await resolveActiveLessonContext();

    if (currentLessonCtx) {
      // Keep background.js updated so clicking a Google Form link from this lesson ALWAYS binds!
      Spec.sendRuntimeMessage({
        type: 'REGISTER_TAB_LESSON',
        lessonContext: currentLessonCtx
      }).catch(() => {});
    }

    syncCompletedLessonsFromThinkific().catch(() => {});
    setTimeout(scanAndBindVideos, 800);
  }

  // Listen for "Complete & Continue" / "Mark Complete" button clicks
  document.addEventListener('click', (e) => {
    const btn = e.target && e.target.closest ? e.target.closest('button, a, [role="button"]') : null;
    if (!btn) return;
    const label = (btn.innerText || btn.getAttribute('aria-label') || btn.getAttribute('data-qa') || '').trim();
    if (!COMPLETE_BTN_RE.test(label) || /incomplete/i.test(label)) return;

    const ctx = currentLessonCtx;
    if (!ctx) return;
    const dwellSec = Math.max(0, Math.round((Date.now() - dwellStartedAt) / 1000));
    emitEvent({
      verb: 'completed',
      modality: 'reading',
      target: {
        courseId: ctx.courseId,
        lessonId: ctx.moduleId + '/' + ctx.lessonId,
        platform: 'thinkific',
        title: ctx.lessonTitle,
        url: ctx.lessonUrl
      },
      result: {
        durationSec: dwellSec < 14400 ? dwellSec : 0
      },
      // Live completion uses a daily dedupe key (not retroactive!) so today's streak increments!
      dedupeKey: 'thinkific_complete_live:' + ctx.courseId + '/' + ctx.moduleId + '/' + ctx.lessonId + ':' + Events.toLocalDayKey(new Date())
    });
  }, true);

  // Flush video watch time when closing/leaving the tab
  window.addEventListener('pagehide', () => {
    flushVideoWatchBuffer('pagehide');
  });

  // Periodic lightweight watcher for SPA navigation, dynamically mounted iframes,
  // native quiz results, and active reading dwell (>= 25s on a visible lesson)
  setInterval(() => {
    if (!getCourseSlugFromPath()) return;
    if (window.location.href !== currentLessonUrl) {
      onLessonChanged();
      return;
    }
    scanAndBindVideos();
    checkNativeQuizCompletion();

    if (
      currentLessonCtx &&
      document.visibilityState === 'visible' &&
      dwellRecordedForUrl !== currentLessonUrl &&
      (Date.now() - dwellStartedAt) >= 25000
    ) {
      dwellRecordedForUrl = currentLessonUrl;
      const dayKey = Events.toLocalDayKey(new Date());
      emitEvent({
        verb: 'practiced',
        modality: 'reading',
        target: {
          courseId: currentLessonCtx.courseId,
          lessonId: currentLessonCtx.moduleId + '/' + currentLessonCtx.lessonId,
          platform: 'thinkific',
          title: currentLessonCtx.lessonTitle,
          url: currentLessonCtx.lessonUrl
        },
        result: { durationSec: 25 },
        dedupeKey: 'thinkific_read:' + currentLessonCtx.courseId + '/' + currentLessonCtx.lessonId + ':' + dayKey
      });
    }
  }, 2000);

  if (getCourseSlugFromPath()) {
    onLessonChanged();
  }
})();
