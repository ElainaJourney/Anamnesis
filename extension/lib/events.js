/**
 * lib/events.js — Open Learning Archive SPEC v1.1 LearningEvent builder & retroactive streak engine.
 *
 * Conforms strictly to `SPEC.md` Section 3C (`events.jsonl`):
 *   - Append-only JSON Lines (one event per line), transport-agnostic (Levels 0–3).
 *   - Retroactive streaks are NEVER stored as a mutable counter; they are computed
 *     dynamically by grouping `LearningEvent` timestamps by local calendar day (`YYYY-MM-DD`)
 *     so offline queues from Firefox, mobile, and desktop merge with zero conflicts.
 *
 * Exposes `globalThis.AnamnesisEvents` (and CommonJS `module.exports`).
 */
(function (root) {
  'use strict';

  const VALID_VERBS = ['watched', 'completed', 'answered', 'reviewed', 'practiced', 'produced'];
  const VALID_MODALITIES = ['reading', 'listening', 'writing', 'speaking', 'practical'];

  // ===========================================================================
  // 1. Unique ID & Local Calendar Day Helpers
  // ===========================================================================

  /**
   * Generate a time-sortable unique event ID (UUIDv7-style hex string) without
   * requiring external dependencies so events sort chronologically and never collide.
   */
  function generateEventId(nowMs) {
    const ts = typeof nowMs === 'number' ? nowMs : Date.now();
    const tsHex = ts.toString(16).padStart(12, '0');
    let randHex = '';
    if (typeof crypto !== 'undefined' && typeof crypto.getRandomValues === 'function') {
      const bytes = new Uint8Array(10);
      crypto.getRandomValues(bytes);
      for (let i = 0; i < bytes.length; i++) {
        randHex += bytes[i].toString(16).padStart(2, '0');
      }
    } else {
      for (let i = 0; i < 20; i++) {
        randHex += Math.floor(Math.random() * 16).toString(16);
      }
    }
    return (
      tsHex.slice(0, 8) + '-' +
      tsHex.slice(8, 12) + '-' +
      '7' + randHex.slice(0, 3) + '-' +
      '8' + randHex.slice(3, 6) + '-' +
      randHex.slice(6, 18)
    );
  }

  /** Format a Date or ISO timestamp into the user's local calendar day (`YYYY-MM-DD`). */
  function toLocalDayKey(dateOrIso) {
    const d = dateOrIso instanceof Date ? dateOrIso : new Date(dateOrIso);
    if (Number.isNaN(d.getTime())) return null;
    const y = d.getFullYear();
    const m = String(d.getMonth() + 1).padStart(2, '0');
    const day = String(d.getDate()).padStart(2, '0');
    return y + '-' + m + '-' + day;
  }

  /** Shift a `YYYY-MM-DD` local day key by `deltaDays` (e.g. -1 for yesterday). */
  function shiftLocalDayKey(dayKey, deltaDays) {
    const parts = String(dayKey || '').split('-').map(Number);
    if (parts.length !== 3 || parts.some(Number.isNaN)) return null;
    const d = new Date(parts[0], parts[1] - 1, parts[2] + deltaDays);
    return toLocalDayKey(d);
  }

  // ===========================================================================
  // 2. SPEC v1.1 LearningEvent Builder & JSONL Serialization
  // ===========================================================================

  /**
   * Build a clean, SPEC.md Section 3C compliant `LearningEvent` object.
   *
   * @param {object} opts
   * @param {string} opts.verb        - One of: watched, completed, answered, reviewed, practiced, produced
   * @param {string} opts.modality    - One of: reading, listening, writing, speaking, practical
   * @param {object} opts.target      - `{ courseId, lessonId, itemId, platform, title, url }`
   * @param {Array}  opts.evaluations - Optional `[{ concept, outcome, fsrsRating, itemId }]`
   * @param {object} opts.result      - Optional `{ score, pointsEarned, pointsPossible, durationSec, positionSec, progress, graded }`
   * @param {string} opts.client      - Defaults to `"firefox-extension"`
   * @param {string} opts.timestamp   - ISO-8601 UTC string (defaults to now)
   * @param {string} opts.dedupeKey   - Optional deterministic key to prevent duplicate logging on page refresh
   */
  function buildLearningEvent(opts) {
    const o = opts || {};
    const verb = VALID_VERBS.includes(o.verb) ? o.verb : 'practiced';
    const modality = VALID_MODALITIES.includes(o.modality) ? o.modality : 'reading';
    const timestamp = o.timestamp || new Date().toISOString();
    const tsMs = Date.parse(timestamp);

    const rawTarget = o.target || {};
    const target = {};
    if (rawTarget.courseId) target.courseId = String(rawTarget.courseId);
    if (rawTarget.lessonId) target.lessonId = String(rawTarget.lessonId);
    if (rawTarget.itemId) target.itemId = String(rawTarget.itemId);
    if (rawTarget.platform) target.platform = String(rawTarget.platform);
    if (rawTarget.title) target.title = String(rawTarget.title);
    if (rawTarget.url) target.url = String(rawTarget.url);

    const evaluations = Array.isArray(o.evaluations)
      ? o.evaluations
          .filter((ev) => ev && typeof ev === 'object')
          .map((ev) => {
            const out = {
              outcome: ev.outcome === 'pass' ? 'pass' : (ev.outcome === 'fail' ? 'fail' : 'unknown')
            };
            if (ev.concept) out.concept = String(ev.concept);
            if (ev.itemId) out.itemId = String(ev.itemId);
            if (typeof ev.fsrsRating === 'number') out.fsrsRating = ev.fsrsRating;
            return out;
          })
      : [];

    const rawRes = o.result || {};
    const result = {};
    if (typeof rawRes.score === 'number' && !Number.isNaN(rawRes.score)) {
      result.score = Math.max(0, Math.min(1, Math.round(rawRes.score * 10000) / 10000));
    }
    if (typeof rawRes.pointsEarned === 'number') result.pointsEarned = rawRes.pointsEarned;
    if (typeof rawRes.pointsPossible === 'number') result.pointsPossible = rawRes.pointsPossible;
    if (typeof rawRes.durationSec === 'number' && rawRes.durationSec >= 0) {
      result.durationSec = Math.round(rawRes.durationSec);
    }
    if (typeof rawRes.positionSec === 'number' && rawRes.positionSec >= 0) {
      result.positionSec = Math.round(rawRes.positionSec);
    }
    if (typeof rawRes.progress === 'number' && !Number.isNaN(rawRes.progress)) {
      result.progress = Math.max(0, Math.min(1, Math.round(rawRes.progress * 1000) / 1000));
    }
    if (typeof rawRes.graded === 'boolean') result.graded = rawRes.graded;
    if (typeof rawRes.retroactive === 'boolean') result.retroactive = rawRes.retroactive;

    const event = {
      id: o.id || generateEventId(Number.isNaN(tsMs) ? Date.now() : tsMs),
      timestamp: timestamp,
      client: String(o.client || 'firefox-extension'),
      verb: verb,
      modality: modality,
      target: target,
      evaluations: evaluations,
      result: result
    };

    if (o.dedupeKey) {
      event.dedupeKey = String(o.dedupeKey);
    }
    return event;
  }

  /**
   * Strip internal sync wrapper fields (like `syncState` / `syncedAt`) before exporting
   * to pure SPEC v1.1 `events.jsonl` or sending to the desktop app.
   */
  function stripInternalSyncFields(ev) {
    if (!ev || typeof ev !== 'object') return null;
    const clean = {
      id: ev.id,
      timestamp: ev.timestamp,
      client: ev.client,
      verb: ev.verb,
      modality: ev.modality,
      target: ev.target || {},
      evaluations: Array.isArray(ev.evaluations) ? ev.evaluations : [],
      result: ev.result || {}
    };
    if (ev.dedupeKey) clean.dedupeKey = ev.dedupeKey;
    return clean;
  }

  /** Serialize an array of LearningEvents into append-only JSON Lines (`events.jsonl`). */
  function serializeEventsJsonl(events) {
    const sorted = (events || [])
      .map(stripInternalSyncFields)
      .filter(Boolean)
      .sort((a, b) => String(a.timestamp || '').localeCompare(String(b.timestamp || '')));
    return sorted.map((ev) => JSON.stringify(ev)).join('\n') + (sorted.length > 0 ? '\n' : '');
  }

  /** Parse an `events.jsonl` string safely, skipping blank or malformed lines. */
  function parseEventsJsonl(text) {
    const out = [];
    const lines = String(text || '').split(/\r?\n/);
    for (const raw of lines) {
      const line = raw.trim();
      if (!line) continue;
      try {
        const parsed = JSON.parse(line);
        if (parsed && parsed.id && parsed.timestamp) out.push(parsed);
      } catch (_) {
        // Ignore corrupt/partial line gracefully
      }
    }
    return out;
  }

  // ===========================================================================
  // 3. Retroactive Streak & Progress Computation (SPEC Section 3C)
  // ===========================================================================

  /**
   * Compute retroactive daily study streaks, lesson completions, and quiz grade stats
   * directly from the append-only `LearningEvent` log.
   *
   * Note: Events flagged `result.retroactive === true` (initial import of historically
   * completed Thinkific lessons without real completion dates) count toward
   * `completedLessonsCount`, while NOT inflating today's daily streak unless real activity
   * also occurred!
   */
  function computeStreakStats(events, referenceDate) {
    const ref = referenceDate instanceof Date ? referenceDate : new Date(referenceDate || Date.now());
    const todayKey = toLocalDayKey(ref);
    const yesterdayKey = shiftLocalDayKey(todayKey, -1);

    const activeDaySet = new Set();
    const completedLessons = new Set();
    const quizScores = [];
    let todayEvents = 0;
    let totalDurationSec = 0;
    let lastActivityAt = '';

    for (const ev of (events || [])) {
      if (!ev || !ev.timestamp) continue;
      const isRetroImport = Boolean(ev.result && ev.result.retroactive === true);
      const dayKey = toLocalDayKey(ev.timestamp);

      if (!isRetroImport && dayKey) {
        activeDaySet.add(dayKey);
        if (dayKey === todayKey) todayEvents++;
        if (!lastActivityAt || ev.timestamp > lastActivityAt) {
          lastActivityAt = ev.timestamp;
        }
      }

      if (ev.result && typeof ev.result.durationSec === 'number' && ev.result.durationSec > 0) {
        totalDurationSec += ev.result.durationSec;
      }

      // Count completed course lessons (excluding quiz-only item completions unless no itemId)
      if (ev.verb === 'completed' && ev.target && ev.target.lessonId && !ev.target.itemId) {
        const lKey = (ev.target.courseId || 'course') + '/' + ev.target.lessonId;
        completedLessons.add(lKey);
      }

      // Collect graded quiz scores (`result.score` between 0..1)
      if (
        ev.verb === 'completed' &&
        ev.result &&
        typeof ev.result.score === 'number' &&
        !Number.isNaN(ev.result.score) &&
        ev.result.graded !== false
      ) {
        quizScores.push(ev.result.score);
      }
    }

    // Sort unique local days ascending to compute longest & current streaks
    const sortedDays = Array.from(activeDaySet).sort();

    let longestStreak = 0;
    let run = 0;
    let prevDay = null;
    for (const day of sortedDays) {
      if (prevDay && shiftLocalDayKey(prevDay, 1) === day) {
        run++;
      } else {
        run = 1;
      }
      if (run > longestStreak) longestStreak = run;
      prevDay = day;
    }

    // Current streak stays alive if the learner studied today OR yesterday
    let currentStreak = 0;
    let cursor = activeDaySet.has(todayKey)
      ? todayKey
      : (activeDaySet.has(yesterdayKey) ? yesterdayKey : null);
    while (cursor && activeDaySet.has(cursor)) {
      currentStreak++;
      cursor = shiftLocalDayKey(cursor, -1);
    }

    const avgScore = quizScores.length > 0
      ? Math.round((quizScores.reduce((a, b) => a + b, 0) / quizScores.length) * 1000) / 1000
      : null;

    return {
      currentStreak: currentStreak,
      longestStreak: longestStreak,
      activeDaysCount: sortedDays.length,
      studiedToday: activeDaySet.has(todayKey),
      todayEvents: todayEvents,
      completedLessonsCount: completedLessons.size,
      quizCount: quizScores.length,
      averageQuizScore: avgScore,
      totalStudyMinutes: Math.round(totalDurationSec / 60),
      totalEvents: (events || []).length,
      lastActivityAt: lastActivityAt
    };
  }

  const AnamnesisEvents = {
    VALID_VERBS: VALID_VERBS,
    VALID_MODALITIES: VALID_MODALITIES,
    generateEventId: generateEventId,
    toLocalDayKey: toLocalDayKey,
    shiftLocalDayKey: shiftLocalDayKey,
    buildLearningEvent: buildLearningEvent,
    stripInternalSyncFields: stripInternalSyncFields,
    serializeEventsJsonl: serializeEventsJsonl,
    parseEventsJsonl: parseEventsJsonl,
    computeStreakStats: computeStreakStats
  };

  root.AnamnesisEvents = AnamnesisEvents;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = AnamnesisEvents;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
