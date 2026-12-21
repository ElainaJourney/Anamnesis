/**
 * background.js — Extension event page (IndexedDB archive store, bridge, downloads).
 *
 * Loaded by manifest.json -> `background.scripts` after:
 *   lib/spec.js, lib/zip.js, lib/exporter.js, lib/gform-parser.js
 *
 * Why IndexedDB here instead of `browser.storage.local`?
 *   - `storage.local` has a small default quota (~5-10MB) and JSON-serializes everything.
 *   - IndexedDB inside the extension origin holds gigabytes of binary PDFs, Markdown
 *     files, and Base64-rich quizzes with zero extra permission prompts.
 *
 * Responsibilities:
 *   1. Persist & smart-merge `course.json` manifests + archived lesson files in IndexedDB.
 *   2. Maintain the Google Forms <-> Thinkific Lesson bridge (including `forms.gle` redirect resolution).
 *   3. Auto-fetch ungraded linked Google Forms in the background (`FB_PUBLIC_LOAD_DATA_`).
 *   4. Resolve Wistia media IDs into direct non-DRM `.mp4` URLs + WebVTT captions.
 *   5. Build SPEC v1.0 `.zip` archives and queue direct `.mp4` downloads via `browser.downloads`.
 */
(function () {
  'use strict';

  const Spec = globalThis.AnamnesisSpec;
  const Events = globalThis.AnamnesisEvents;
  const DesktopBridge = globalThis.AnamnesisDesktopBridge;
  const Zip = globalThis.AnamnesisZip;
  const Exporter = globalThis.AnamnesisExporter;
  const GFormParser = globalThis.AnamnesisGFormParser;

  // ===========================================================================
  // 1. IndexedDB Archive Store (`courses` + `files` + `events`)
  // ===========================================================================

  const DB_NAME = 'anamnesis_archiver_db';
  const DB_VERSION = 2;
  const STORE_COURSES = 'courses'; // keyPath: "id" (course slug)
  const STORE_FILES = 'files';     // keyPath: "key" ("<courseId>/<relativePath>")
  const STORE_EVENTS = 'events';   // keyPath: "id" (append-only SPEC v1.1 LearningEvent log)

  // Tracks tabs explicitly opened by background.js for opt-in Google Forms auto-progress
  // (tabId -> job). Supports child tabs opened when Google Forms' "View score" button
  // spawns a new tab via `window.open` / `target="_blank"`. Never affects normal user tabs.
  const autoProgressTabs = new Map();
  let autoProgressQueueRunning = false;
  const pendingAutoProgressQueue = [];

  // Persistent background download job state (survives popup close/reopen so learners
  // can always see active progress and never accidentally trigger duplicate downloads).
  const ACTIVE_JOB_STORAGE_KEY = 'anamnesis_active_job';
  let activeDownloadJob = null;

  function broadcastJobState() {
    if (Spec && Spec.storageSet) {
      Spec.storageSet(ACTIVE_JOB_STORAGE_KEY, activeDownloadJob).catch(() => {});
    }
    if (Spec && Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.sendMessage) {
      try {
        const p = Spec.extApi.runtime.sendMessage({
          type: 'JOB_STATE_UPDATED',
          job: activeDownloadJob
        });
        if (p && typeof p.catch === 'function') p.catch(() => {});
      } catch (_) {}
    }
  }

  function isJobStale(job) {
    if (!job || !job.active) return true;
    const ageMs = Date.now() - Number(job.updatedAt || job.startedAt || 0);
    return ageMs > 20 * 60 * 1000; // Auto-expire after 20 minutes of zero updates
  }

  function startDownloadJob(meta) {
    if (activeDownloadJob && activeDownloadJob.active && !isJobStale(activeDownloadJob)) {
      return { ok: false, alreadyRunning: true, job: activeDownloadJob };
    }
    const now = Date.now();
    activeDownloadJob = {
      id: 'job_' + now,
      active: true,
      kind: (meta && meta.kind) || 'lesson',
      tabId: meta && meta.tabId != null ? meta.tabId : null,
      courseTitle: (meta && meta.courseTitle) || '',
      label: (meta && meta.label) || 'Downloading...',
      current: 0,
      total: (meta && meta.total) || 0,
      percent: 5,
      statusText: (meta && meta.statusText) || 'Starting download...',
      startedAt: now,
      updatedAt: now,
      finishedAt: null,
      resultText: '',
      isError: false
    };
    broadcastJobState();
    return { ok: true, job: activeDownloadJob };
  }

  function updateDownloadJob(patch) {
    if (!activeDownloadJob || !activeDownloadJob.active) return;
    Object.assign(activeDownloadJob, patch || {}, { updatedAt: Date.now() });
    broadcastJobState();
  }

  function finishDownloadJob(resultText, isError) {
    if (!activeDownloadJob) return;
    activeDownloadJob.active = false;
    activeDownloadJob.percent = isError ? activeDownloadJob.percent : 100;
    activeDownloadJob.finishedAt = Date.now();
    activeDownloadJob.updatedAt = Date.now();
    activeDownloadJob.resultText = resultText || activeDownloadJob.statusText || 'Finished.';
    activeDownloadJob.isError = Boolean(isError);
    broadcastJobState();
  }

  /**
   * Enforce SPEC v1.1 nested quiz folder layout (`quiz_01/quiz.json`, `quiz_02/quiz.json`, ...).
   * Heals any legacy flat quiz filename (like `02_M1_L1_...quiz.json` or loose `quiz.json`)
   * so quizzes NEVER land directly loose inside a lesson folder!
   */
  function normalizeNestedQuizFile(rawFile, fallbackSlot) {
    const clean = String(rawFile || '').trim().replace(/\\/g, '/').replace(/^\.\//, '');
    if (/^quiz_[a-z0-9_-]+\/quiz\.json$/i.test(clean)) {
      return clean;
    }
    return fallbackSlot || 'quiz_01/quiz.json';
  }

  // Tracks which course lesson each open course tab is currently viewing
  // (tabId -> { courseId, courseTitle, moduleId, moduleTitle, lessonId, lessonTitle, lessonUrl }).
  // Used with `sender.tab.openerTabId` to tie newly opened Google Forms to the EXACT lesson
  // the learner just clicked from—even when `rel="noopener noreferrer"` strips `document.referrer`!
  const activeLessonByTab = new Map();

  // Locks a Google Forms tab to its resolved lesson across viewform -> formResponse -> viewscore
  const tabLessonBindings = new Map();

  // If a Google Forms "View score" button inside an auto-progress tab spawns a child tab,
  // automatically authorize that child tab under the exact same job so it scrapes & closes cleanly!
  if (Spec && Spec.extApi && Spec.extApi.tabs && Spec.extApi.tabs.onCreated) {
    Spec.extApi.tabs.onCreated.addListener((tab) => {
      if (!tab || tab.id == null || tab.openerTabId == null) return;
      const parentJob = autoProgressTabs.get(tab.openerTabId);
      if (parentJob) {
        parentJob.tabIds.add(tab.id);
        autoProgressTabs.set(tab.id, parentJob);
      }
    });
  }

  if (Spec && Spec.extApi && Spec.extApi.tabs && Spec.extApi.tabs.onRemoved) {
    Spec.extApi.tabs.onRemoved.addListener((tabId) => {
      activeLessonByTab.delete(tabId);
      tabLessonBindings.delete(tabId);
      const job = autoProgressTabs.get(tabId);
      if (job) {
        autoProgressTabs.delete(tabId);
        job.tabIds.delete(tabId);
        // Only resolve early if ALL tabs belonging to this job have been closed
        if (job.tabIds.size === 0 && typeof job.finish === 'function') {
          job.finish('tab-closed');
        }
      }
    });
  }

  // Higher rank wins during manifest merges so re-scanning never downgrades archived assets
  const STATUS_RANK = {
    pending: 1,
    expected: 2,
    'drm-protected': 3,
    archived: 4
  };

  let dbPromise = null;

  function openDb() {
    if (dbPromise) return dbPromise;
    dbPromise = new Promise((resolve, reject) => {
      const req = indexedDB.open(DB_NAME, DB_VERSION);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(STORE_COURSES)) {
          db.createObjectStore(STORE_COURSES, { keyPath: 'id' });
        }
        if (!db.objectStoreNames.contains(STORE_FILES)) {
          const fileStore = db.createObjectStore(STORE_FILES, { keyPath: 'key' });
          fileStore.createIndex('courseId', 'courseId', { unique: false });
        }
        if (!db.objectStoreNames.contains(STORE_EVENTS)) {
          const evStore = db.createObjectStore(STORE_EVENTS, { keyPath: 'id' });
          evStore.createIndex('timestamp', 'timestamp', { unique: false });
          evStore.createIndex('syncState', 'syncState', { unique: false });
          evStore.createIndex('dedupeKey', 'dedupeKey', { unique: false });
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
    return dbPromise;
  }

  async function idbGet(storeName, key) {
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(storeName, 'readonly');
      const req = tx.objectStore(storeName).get(key);
      req.onsuccess = () => resolve(req.result || null);
      req.onerror = () => reject(req.error);
    });
  }

  async function idbGetAll(storeName) {
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(storeName, 'readonly');
      const req = tx.objectStore(storeName).getAll();
      req.onsuccess = () => resolve(req.result || []);
      req.onerror = () => reject(req.error);
    });
  }

  async function idbGetFilesByCourse(courseId) {
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(STORE_FILES, 'readonly');
      const idx = tx.objectStore(STORE_FILES).index('courseId');
      const req = idx.getAll(courseId);
      req.onsuccess = () => resolve(req.result || []);
      req.onerror = () => reject(req.error);
    });
  }

  async function idbPut(storeName, value) {
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(storeName, 'readwrite');
      tx.objectStore(storeName).put(value);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }

  async function idbPutMany(storeName, values) {
    if (!values || values.length === 0) return;
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(storeName, 'readwrite');
      const store = tx.objectStore(storeName);
      for (const val of values) store.put(val);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }

  async function idbDeleteFileKeys(keys) {
    if (!Array.isArray(keys) || keys.length === 0) return;
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(STORE_FILES, 'readwrite');
      const store = tx.objectStore(STORE_FILES);
      for (const k of keys) store.delete(k);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }

  async function idbDeleteCourse(courseId) {
    const db = await openDb();
    const files = await idbGetFilesByCourse(courseId);
    return new Promise((resolve, reject) => {
      const tx = db.transaction([STORE_COURSES, STORE_FILES], 'readwrite');
      tx.objectStore(STORE_COURSES).delete(courseId);
      const fileStore = tx.objectStore(STORE_FILES);
      for (const f of files) fileStore.delete(f.key);
      tx.oncomplete = () => resolve();
      tx.onerror = () => reject(tx.error);
    });
  }

  function base64ToUint8Array(base64) {
    const binary = atob(base64);
    const bytes = new Uint8Array(binary.length);
    for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
    return bytes;
  }

  // ===========================================================================
  // 2. Status-Preserving Course Manifest Merging
  // ===========================================================================

  /**
   * Merge two lesson asset arrays without losing previously captured statuses
   * (e.g., an already-`archived` Google Form quiz stays `archived` if the course is re-scanned).
   */
  function mergeAssetLists(existingAssets, incomingAssets) {
    const byKey = new Map();
    const keyOf = (a) => (a.file || a.externalUrl || a.type || '') + '::' + (a.type || '');

    (existingAssets || []).forEach((a) => byKey.set(keyOf(a), Object.assign({}, a)));

    (incomingAssets || []).forEach((inc) => {
      const k = keyOf(inc);
      const prev = byKey.get(k);
      if (!prev) {
        byKey.set(k, Object.assign({}, inc));
        return;
      }
      const prevRank = STATUS_RANK[prev.status] || 0;
      const incRank = STATUS_RANK[inc.status] || 0;
      const merged = Object.assign({}, prev, inc);
      // Never lock a stale false-positive `drm-protected` status over a clean re-scan!
      if (prev.status === 'drm-protected' && inc.status && inc.status !== 'drm-protected') {
        merged.status = inc.status;
      } else if (prevRank > incRank) {
        merged.status = prev.status;
      }
      byKey.set(k, merged);
    });

    const mergedList = Array.from(byKey.values());
    const hasRealAudio = mergedList.some((a) => a && a.type === 'audio' && (a.externalUrl || a.status === 'archived') && !/^assets\/audio_01\.mp3$/i.test(a.file || ''));
    const hasRealPdf = mergedList.some((a) => a && a.type === 'pdf' && (a.externalUrl || a.status === 'archived') && !/^assets\/(?:document|presentation)\.pdf$/i.test(a.file || ''));
    return mergedList.filter((a) => {
      if (!a || a.status !== 'pending' || a.externalUrl) return true;
      if (hasRealAudio && a.type === 'audio' && /^assets\/audio_01\.mp3$/i.test(a.file || '')) return false;
      if (hasRealPdf && a.type === 'pdf' && /^assets\/(?:document|presentation)\.pdf$/i.test(a.file || '')) return false;
      return true;
    });
  }

  /** Merge an incoming course manifest into an existing archived course record. */
  function mergeCourseManifests(existingManifest, incomingManifest) {
    if (!existingManifest) return incomingManifest;

    const merged = Object.assign({}, existingManifest, incomingManifest);
    merged.archivedAt = new Date().toISOString();
    if (!incomingManifest.instructor && existingManifest.instructor) {
      merged.instructor = existingManifest.instructor;
    }

    // Merge persistent course-level assets (header logo, cover image, banner, etc.)
    const mergedCourseAssets = mergeAssetLists(existingManifest.assets, incomingManifest.assets);
    if (mergedCourseAssets.length > 0) {
      merged.assets = mergedCourseAssets;
    }

    const existingModMap = new Map();
    (existingManifest.modules || []).forEach((m) => existingModMap.set(m.id, m));

    const mergedModules = [];
    const seenModIds = new Set();

    (incomingManifest.modules || []).forEach((incMod) => {
      seenModIds.add(incMod.id);
      const prevMod = existingModMap.get(incMod.id);
      if (!prevMod) {
        mergedModules.push(incMod);
        return;
      }

      const prevLessonMap = new Map();
      (prevMod.lessons || []).forEach((l) => prevLessonMap.set(l.id, l));
      const mergedLessons = [];
      const seenLessonIds = new Set();

      (incMod.lessons || []).forEach((incLesson) => {
        seenLessonIds.add(incLesson.id);
        const prevLesson = prevLessonMap.get(incLesson.id);
        if (!prevLesson) {
          mergedLessons.push(incLesson);
        } else {
          // Drop stale phantom `drm-protected` video entries when a fresh scan sees this lesson has no video
          const incHasVideo = Array.isArray(incLesson.assets) && incLesson.assets.some((a) => a && a.type === 'video');
          const cleanedPrevAssets = (Array.isArray(incLesson.assets) && incLesson.assets.length > 0 && !incHasVideo)
            ? (prevLesson.assets || []).filter((a) => !(a && a.type === 'video' && a.status === 'drm-protected'))
            : prevLesson.assets;
          mergedLessons.push(
            Object.assign({}, prevLesson, incLesson, {
              assets: mergeAssetLists(cleanedPrevAssets, incLesson.assets)
            })
          );
        }
      });

      (prevMod.lessons || []).forEach((prevLesson) => {
        if (!seenLessonIds.has(prevLesson.id)) mergedLessons.push(prevLesson);
      });

      mergedModules.push(Object.assign({}, prevMod, incMod, { lessons: mergedLessons }));
    });

    (existingManifest.modules || []).forEach((prevMod) => {
      if (!seenModIds.has(prevMod.id)) mergedModules.push(prevMod);
    });

    merged.modules = mergedModules;
    return merged;
  }

  /**
   * Build the lightweight offline `index.html` course navigator by collecting all stored
   * `lesson.md` notes for `courseId` from IndexedDB so notes render cleanly over `file://`.
   */
  async function buildCourseIndexHtml(courseId, manifest, prefetchedFiles) {
    const files = Array.isArray(prefetchedFiles) ? prefetchedFiles : (await idbGetFilesByCourse(courseId));
    const notesByKey = {};
    for (const f of files) {
      if (!f || typeof f.content !== 'string' || !f.path) continue;
      // Match SPEC v1.1 `<moduleId>/<lessonId>/lesson.md`
      const nestedMatch = f.path.match(/^([^/]+)\/([^/]+)\/lesson\.md$/i);
      if (nestedMatch) {
        notesByKey[nestedMatch[1] + '/' + nestedMatch[2]] = f.content;
        continue;
      }
      // Match legacy v1.0 `<moduleId>/<lessonId>.md`
      const flatMatch = f.path.match(/^([^/]+)\/([^/]+)\.md$/i);
      if (flatMatch && !notesByKey[flatMatch[1] + '/' + flatMatch[2]]) {
        notesByKey[flatMatch[1] + '/' + flatMatch[2]] = f.content;
      }
    }
    return Exporter.buildStandaloneCourseHTML(manifest, notesByKey);
  }

  /** Write a generated string or binary buffer directly into the user's unified
   * SPEC v1.0 archive folder inside Downloads (`<archiveFolder>/courses/<courseId>/<relPath>`),
   * using `conflictAction: 'overwrite'` so re-scans update files cleanly in place.
   */
  async function writeFileToArchiveDisk(archiveFolder, courseId, relativePath, content, mime) {
    const filename = Spec.buildArchiveDiskPath(archiveFolder, courseId, relativePath);
    const blob = content instanceof Blob
      ? content
      : new Blob([content], { type: mime || 'application/octet-stream' });
    const id = await triggerBrowserDownload(blob, filename);
    scheduleDesktopInboxRelay();
    return id;
  }

  /**
   * Download an external file URL (e.g., Wistia MP4, cross-origin image, or PDF)
   * directly into `<archiveFolder>/courses/<courseId>/<relPath>`.
   */
  async function downloadDirectUrlToArchiveDisk(archiveFolder, courseId, relativePath, url) {
    const filename = Spec.buildArchiveDiskPath(archiveFolder, courseId, relativePath);
    return downloadDirectUrl(url, filename);
  }

  // ===========================================================================
  // 3B. Opt-In Background Auto-Progress Queue for Linked Google Forms
  // ===========================================================================

  /**
   * Enqueue linked Google Forms for background auto-progress (`viewform` -> `viewscore`).
   * Deduplicates by quiz slot (`courseId/moduleId/lessonId/quizFile`) so alias keys never
   * open the same form twice.
   */
  function enqueueAutoProgressForms(entries) {
    if (!Array.isArray(entries) || entries.length === 0) return 0;
    let added = 0;
    for (const entry of entries) {
      if (!entry || !entry.externalUrl || !Spec.isGoogleFormsUrl(entry.externalUrl)) continue;
      // Never auto-submit feedback, survey, or bug-report forms!
      if (entry.isFeedback || Spec.isFeedbackOrSurveyText(entry.linkLabel || '')) continue;
      const slotKey =
        entry.courseId + '/' + entry.moduleId + '/' + entry.lessonId + '/' + normalizeNestedQuizFile(entry.quizFile);
      const alreadyQueued = pendingAutoProgressQueue.some(
        (e) =>
          e.formId === entry.formId ||
          (e.courseId + '/' + e.moduleId + '/' + e.lessonId + '/' + normalizeNestedQuizFile(e.quizFile)) === slotKey
      );
      if (!alreadyQueued) {
        pendingAutoProgressQueue.push(Object.assign({}, entry, { quizFile: normalizeNestedQuizFile(entry.quizFile) }));
        added++;
      }
    }
    if (!autoProgressQueueRunning && pendingAutoProgressQueue.length > 0) {
      drainAutoProgressQueue();
    }
    return added;
  }

  async function drainAutoProgressQueue() {
    autoProgressQueueRunning = true;
    const ownsJob = !(activeDownloadJob && activeDownloadJob.active);
    let processed = 0;
    let gradedCount = 0;
    let totalInitial = pendingAutoProgressQueue.length;

    if (ownsJob && totalInitial > 0) {
      startDownloadJob({
        kind: 'quizzes',
        label: 'Resuming quiz answer capture...',
        total: totalInitial,
        statusText: 'Starting quiz capture (0/' + totalInitial + ')...'
      });
    }

    try {
      while (pendingAutoProgressQueue.length > 0) {
        // Items in `pendingAutoProgressQueue` were explicitly authorized by the user at
        // export/resume time, so finish the queued batch even after the checkbox auto-resets!
        const entry = pendingAutoProgressQueue.shift();
        processed++;
        const totalNow = Math.max(totalInitial, processed + pendingAutoProgressQueue.length);
        const pct = totalNow > 0 ? Math.round(((processed - 0.5) / totalNow) * 100) : 50;
        updateDownloadJob({
          current: processed,
          total: totalNow,
          percent: Math.max(5, Math.min(98, pct)),
          label: 'Quiz ' + processed + ' of ' + totalNow + ': ' + (entry.lessonTitle || 'Google Form'),
          statusText:
            'Quiz ' + processed + ' of ' + totalNow + ': ' + (entry.lessonTitle || 'Google Form') + ' (loading form...)'
        });

        const res = await runSingleAutoProgressTab(entry, 'auto-submit');
        if (res && res.status === 'saved-graded') gradedCount++;
        if (res && (res.status === 'skipped-feedback-form' || res.status === 'saved-ungraded')) {
          // Remember in LINK_REGISTRY so feedback & ungraded forms show clear badges and aren't retried endlessly
          const reg = await Spec.getLinkRegistry();
          let changed = false;
          for (const [k, item] of Object.entries(reg)) {
            if (
              item &&
              item.courseId === entry.courseId &&
              item.moduleId === entry.moduleId &&
              item.lessonId === entry.lessonId &&
              normalizeNestedQuizFile(item.quizFile) === normalizeNestedQuizFile(entry.quizFile)
            ) {
              if (res.status === 'skipped-feedback-form') item.isFeedback = true;
              if (res.status === 'saved-ungraded') item.ungradedForm = true;
              reg[k] = item;
              changed = true;
            }
          }
          if (changed) await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, reg);
        }
        if (res && res.status === 'cancelled') break;
        await new Promise((r) => setTimeout(r, 400));
      }
      if (ownsJob && activeDownloadJob && activeDownloadJob.active) {
        finishDownloadJob(
          'Quiz capture finished: ' + gradedCount + '/' + processed + ' quiz(zes) saved with answer keys.',
          false
        );
      }
    } finally {
      autoProgressQueueRunning = false;
    }
  }

  /**
   * Open a hidden background tab for a single linked Google Form:
   *   - `mode === 'snapshot-only'`: Strictly READ-ONLY (never clicks Next or Submit!).
   *     Used as a reliable fallback when background `fetch()` is blocked by CORS,
   *     `forms.gle` permissions, or cookie partitioning — Firefox follows `forms.gle`
   *     redirects natively and scrapes the rendered `viewform` DOM with images.
   *   - `mode === 'auto-submit'`: Opt-in only (gated behind `autoSubmitGoogleFormsForAnswers`),
   *     advances through `viewform -> formResponse -> viewscore` to capture answer keys.
   */
  function runSingleAutoProgressTab(entry, mode) {
    const effectiveMode = mode || 'auto-submit';
    const timeoutMs = effectiveMode === 'snapshot-only' ? 25000 : 90000;
    const normalizedEntry = Object.assign({}, entry, {
      quizFile: normalizeNestedQuizFile(entry && entry.quizFile)
    });

    return new Promise(async (resolve) => {
      const ext = Spec.extApi;
      if (!ext || !ext.tabs || !ext.tabs.create) return resolve({ ok: false, status: 'tabs-api-unavailable' });

      const tabIds = new Set();
      let settled = false;
      let timerId = null;

      const resetWatchdog = () => {
        if (settled) return;
        clearTimeout(timerId);
        timerId = setTimeout(() => cleanup('timeout'), timeoutMs);
      };

      const cleanup = async (status, extra) => {
        if (settled) return;
        settled = true;
        clearTimeout(timerId);
        const toClose = Array.from(tabIds);
        tabIds.clear();
        for (const tid of toClose) {
          autoProgressTabs.delete(tid);
          try {
            await ext.tabs.remove(tid);
          } catch (_) {
            // Tab may already be closed
          }
        }
        resolve(Object.assign({ ok: true, status: status }, extra || {}));
      };

      try {
        if (activeDownloadJob && activeDownloadJob.active) {
          updateDownloadJob({
            statusText:
              (activeDownloadJob.label ? activeDownloadJob.label + ' — ' : '') +
              (effectiveMode === 'auto-submit'
                ? 'Loading Google Form...'
                : 'Reading linked quiz...')
          });
        }
        const tab = await ext.tabs.create({ url: normalizedEntry.externalUrl, active: false });
        tabIds.add(tab.id);
        resetWatchdog();
        autoProgressTabs.set(tab.id, {
          mode: effectiveMode,
          formId: normalizedEntry.formId,
          linkEntry: normalizedEntry,
          tabIds: tabIds,
          timerId: timerId,
          resetWatchdog: resetWatchdog,
          finish: cleanup
        });
      } catch (err) {
        resolve({ ok: false, status: 'tab-create-failed', error: err ? err.message : String(err) });
      }
    });
  }

  // ===========================================================================
  // 2B. Pre-Flight Archive Self-Healing & Disk Reconciliation
  // ===========================================================================

  const MIN_VALID_VIDEO_BYTES = 100 * 1024; // Reject 0-byte stubs or tiny HTML error pages (<100 KB)
  const VIDEO_MAX_CONCURRENT = 2;           // Cap concurrent MP4s so Firefox/CDNs don't drop connections
  const VIDEO_MAX_RETRIES = 2;
  const LIBRARY_SCAN_STORAGE_KEY = 'anamnesis_library_scan_state';

  function extractRelCoursePath(filename, coursePrefix, needle) {
    if (!filename) return '';
    const norm = String(filename).replace(/\\/g, '/');
    const idx = norm.lastIndexOf(needle);
    if (idx !== -1) return norm.slice(idx + needle.length);
    if (norm.startsWith(coursePrefix)) return norm.slice(coursePrefix.length);
    return '';
  }

  /**
   * Query Firefox's Downloads index for VALID files that STILL exist on disk under
   * `<archiveFolder>/courses/<courseId>/`, returning course-relative paths plus any
   * broken/interrupted download IDs that need cleanup.
   */
  async function scanExistingDiskPathsForCourse(archiveFolder, courseId) {
    const diskPaths = new Set();
    const interruptedPaths = new Set();
    const interruptedDownloadIds = [];
    const corruptDownloadIds = [];
    let verifyDisk = false;
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.search) {
      return {
        verifyDisk: false,
        diskPaths: diskPaths,
        interruptedPaths: interruptedPaths,
        interruptedDownloadIds: interruptedDownloadIds,
        corruptDownloadIds: corruptDownloadIds
      };
    }
    try {
      const coursePrefix = Spec.buildArchiveDiskPath(archiveFolder, courseId, '') + '/';
      const needle = '/' + coursePrefix;
      const [completed, interrupted] = await Promise.all([
        ext.downloads.search({ state: 'complete', exists: true }),
        ext.downloads.search({ state: 'interrupted' }).catch(() => [])
      ]);
      verifyDisk = true;

      for (const d of (completed || [])) {
        if (!d || !d.filename) continue;
        const rel = extractRelCoursePath(d.filename, coursePrefix, needle);
        if (!rel) continue;
        if (/\.part$/i.test(rel)) {
          corruptDownloadIds.push(d.id);
          continue;
        }
        if (/\.(mp4|m4v|webm)$/i.test(rel)) {
          const sz = Number(d.fileSize || d.bytesReceived || 0);
          if (sz < MIN_VALID_VIDEO_BYTES) {
            corruptDownloadIds.push(d.id);
            continue;
          }
        }
        diskPaths.add(rel);
      }

      for (const d of (interrupted || [])) {
        if (!d || !d.filename) continue;
        const rawRel = extractRelCoursePath(d.filename, coursePrefix, needle);
        if (!rawRel) continue;
        const cleanRel = rawRel.replace(/\.part$/i, '');
        interruptedPaths.add(cleanRel);
        interruptedDownloadIds.push(d.id);
      }
    } catch (_) {
      verifyDisk = false;
    }
    return {
      verifyDisk: verifyDisk,
      diskPaths: diskPaths,
      interruptedPaths: interruptedPaths,
      interruptedDownloadIds: interruptedDownloadIds,
      corruptDownloadIds: corruptDownloadIds
    };
  }

  /**
   * Remove leftover `.part` / 0-byte stubs and stale Firefox Download Manager entries
   * matching `<archiveFolder>/courses/<courseId>/<relPath>` before starting a fresh download.
   */
  async function cleanupDownloadEntriesForPath(archiveFolder, courseId, relPath) {
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.search) return 0;
    let cleaned = 0;
    try {
      const coursePrefix = Spec.buildArchiveDiskPath(archiveFolder, courseId, '') + '/';
      const needle = '/' + coursePrefix;
      const target = String(relPath || '').replace(/^\/+/, '');
      const all = await ext.downloads.search({});
      for (const d of (all || [])) {
        if (!d || !d.filename) continue;
        const rel = extractRelCoursePath(d.filename, coursePrefix, needle);
        if (!rel) continue;
        if (rel === target || rel === target + '.part') {
          if (d.state === 'in_progress' && ext.downloads.cancel) {
            await ext.downloads.cancel(d.id).catch(() => {});
          }
          if (ext.downloads.removeFile && (d.exists || d.state !== 'complete')) {
            await ext.downloads.removeFile(d.id).catch(() => {});
          }
          if (ext.downloads.erase) {
            await ext.downloads.erase({ id: d.id }).catch(() => {});
          }
          cleaned++;
        }
      }
    } catch (_) {}
    return cleaned;
  }

  /** Delete & erase specific broken/interrupted download IDs from Firefox's index + disk. */
  async function cleanupDownloadIds(ids) {
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !Array.isArray(ids) || ids.length === 0) return 0;
    let count = 0;
    for (const id of ids) {
      if (id == null) continue;
      if (ext.downloads.removeFile) {
        await ext.downloads.removeFile(id).catch(() => {});
      }
      if (ext.downloads.erase) {
        await ext.downloads.erase({ id: id }).catch(() => {});
      }
      count++;
    }
    return count;
  }

  /**
   * Automatic pre-flight integrity check & self-healing reconciliation run before
   * ANY download, quiz capture, video download, auto-fetch, or ZIP export action.
   *
   * Repairs:
   *   1. Stale pre-v2 quiz caches from older buggy builds (`formatVersion < ARCHIVE_FORMAT_VERSION`).
   *   2. Legacy pre-v1.1 flat lesson assets & stray course header logos inside lessons.
   *   3. Duplicate lessons after folder-name sanitization (e.g. `02_M1,_L1_...` -> `02_M1_L1_...`).
   *   4. Duplicate quiz slots sharing the same canonical Google Form ID.
   *   5. Manifest/registry `archived` flags pointing to files deleted from disk.
   */
  async function reconcileCourseArchive(courseId, archiveFolder) {
    const cleanCourseId = Spec.slugify(courseId, 'archived-course');
    const settings = await Spec.getSettings();
    const [record, storedFiles, diskScan] = await Promise.all([
      idbGet(STORE_COURSES, cleanCourseId),
      idbGetFilesByCourse(cleanCourseId),
      scanExistingDiskPathsForCourse(archiveFolder, cleanCourseId)
    ]);

    // Prefer live Desktop Companion Bridge disk truth when available (handles fresh
    // Firefox profiles or manually copied course folders whose downloads.search is empty!)
    if (
      record &&
      DesktopBridge &&
      typeof DesktopBridge.fetchArchiveHydration === 'function' &&
      (settings.desktopSyncMode || 'auto') !== 'off'
    ) {
      const liveDisk = await DesktopBridge.fetchArchiveHydration(settings, {
        course: cleanCourseId,
        metadataOnly: true
      }).catch(() => null);
      const liveCourse =
        liveDisk && liveDisk.ok && Array.isArray(liveDisk.courses)
          ? liveDisk.courses.find((c) => Spec.slugify(c.id || c.dirName, '') === cleanCourseId)
          : null;
      if (liveCourse && Array.isArray(liveCourse.diskFiles)) {
        const livePaths = [];
        diskScan.diskPaths.clear();
        for (const f of liveCourse.diskFiles) {
          if (!f || !f.path || f.valid === false) continue;
          if (/\.part$/i.test(f.path)) continue;
          if (/\.(mp4|m4v|webm)$/i.test(f.path) && Number(f.size || 0) < MIN_VALID_VIDEO_BYTES) continue;
          diskScan.diskPaths.add(f.path);
          livePaths.push(f.path);
        }
        diskScan.verifyDisk = true;
        record.verifiedDiskPaths = livePaths;
        record.verifiedDiskSource = 'desktop';
        record.verifiedDiskAt = new Date().toISOString();
      }
    }

    // Fallback for fresh Firefox profiles where Download Manager history is empty:
    // preserve `verifiedDiskPaths` captured from Desktop Hydration or Folder Import
    // so valid pre-existing videos are NOT erroneously downgraded or re-downloaded.
    if (
      record &&
      diskScan.verifyDisk &&
      diskScan.diskPaths.size === 0 &&
      Array.isArray(record.verifiedDiskPaths) &&
      record.verifiedDiskPaths.length > 0
    ) {
      for (const rel of record.verifiedDiskPaths) {
        if (rel && !/\.part$/i.test(rel)) {
          diskScan.diskPaths.add(rel);
        }
      }
    }

    if (!record || !record.manifest) {
      return {
        record: null,
        diskPaths: diskScan.diskPaths,
        verifyDisk: diskScan.verifyDisk,
        idbPaths: new Set(),
        stats: null
      };
    }

    const keysToDelete = new Set();
    const idbPaths = new Set();
    const needsFormatUpgrade = Number(record.formatVersion || 0) < Spec.ARCHIVE_FORMAT_VERSION;
    let purgedStaleQuizzes = 0;

    for (const f of storedFiles) {
      if (!f || !f.path) continue;
      // On extension archive format upgrade, purge unversioned quiz caches so old buggy
      // quiz data (e.g. pre-fix German "Richtig" bug) never poisons fresh captures or merges.
      const isQuizJson = /(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(f.path);
      if (needsFormatUpgrade && isQuizJson && Number(f.scraperVersion || 0) < Spec.ARCHIVE_FORMAT_VERSION) {
        keysToDelete.add(f.key);
        purgedStaleQuizzes++;
        continue;
      }
      idbPaths.add(f.path);
    }

    const recResult = Spec.reconcileCourseManifest(record.manifest, {
      diskPaths: diskScan.diskPaths,
      idbPaths: idbPaths,
      verifyDisk: diskScan.verifyDisk
    });

    for (const obsPath of recResult.obsoleteFilePaths) {
      keysToDelete.add(cleanCourseId + '/' + obsPath);
      idbPaths.delete(obsPath);
    }

    if (keysToDelete.size > 0) {
      await idbDeleteFileKeys(Array.from(keysToDelete));
    }

    // Migrate `streamsByLesson` keys if any lesson folder IDs were sanitized/deduped
    const streamsByLesson = Object.assign({}, record.streamsByLesson || {});
    for (const [oldKey, newKey] of Object.entries(recResult.remappedLessonKeys || {})) {
      if (streamsByLesson[oldKey] && !streamsByLesson[newKey]) {
        streamsByLesson[newKey] = streamsByLesson[oldKey];
      }
      delete streamsByLesson[oldKey];
    }

    // Build set of valid `<moduleId>/<lessonId>` pairs in the healed manifest
    const validLessonKeys = new Set();
    for (const mod of (recResult.manifest.modules || [])) {
      for (const lesson of (mod.lessons || [])) {
        validLessonKeys.add(mod.id + '/' + lesson.id);
      }
    }

    // Reconcile `LINK_REGISTRY` entries for this course against healed lessons & files
    const registry = await Spec.getLinkRegistry();
    let registryChanged = false;
    for (const [fid, entry] of Object.entries(registry)) {
      if (!entry || entry.courseId !== cleanCourseId) continue;
      const oldLessonKey = entry.moduleId + '/' + entry.lessonId;
      if (recResult.remappedLessonKeys && recResult.remappedLessonKeys[oldLessonKey]) {
        const [newModId, newLessonId] = recResult.remappedLessonKeys[oldLessonKey].split('/');
        entry.moduleId = newModId;
        entry.lessonId = newLessonId;
        registryChanged = true;
      }
      const curLessonKey = entry.moduleId + '/' + entry.lessonId;
      if (!validLessonKeys.has(curLessonKey)) {
        delete registry[fid];
        registryChanged = true;
        continue;
      }
      const normalizedQuizFile = normalizeNestedQuizFile(entry.quizFile);
      if (entry.quizFile !== normalizedQuizFile) {
        entry.quizFile = normalizedQuizFile;
        registryChanged = true;
      }
      const qFile = normalizedQuizFile;
      const relQuizPath = curLessonKey + '/' + qFile;
      if (entry.status === 'archived' && !idbPaths.has(relQuizPath) && (!diskScan.verifyDisk || !diskScan.diskPaths.has(relQuizPath))) {
        entry.status = 'pending';
        entry.graded = false;
        delete entry.knownAnswers;
        delete entry.totalGradable;
        registryChanged = true;
      }
      if (needsFormatUpgrade && purgedStaleQuizzes > 0 && !idbPaths.has(relQuizPath)) {
        entry.status = 'pending';
        entry.graded = false;
        delete entry.knownAnswers;
        delete entry.totalGradable;
        registryChanged = true;
      }
    }
    // Deduplicate leftover duplicate registry slots for the exact same lesson + externalUrl
    // (keeping the graded/archived copy and pruning older ungraded duplicates like stale quiz_03)
    const bestByLessonUrl = new Map();
    for (const [fid, entry] of Object.entries(registry)) {
      if (!entry || entry.courseId !== courseId || !entry.externalUrl) continue;
      const urlKey = entry.moduleId + '/' + entry.lessonId + '::' + entry.externalUrl.trim().toLowerCase();
      const prev = bestByLessonUrl.get(urlKey);
      if (!prev) {
        bestByLessonUrl.set(urlKey, { fid: fid, entry: entry });
      } else {
        const curScore = (entry.graded ? 4 : 0) + (entry.status === 'archived' ? 2 : 0) + (entry.quizFile === 'quiz_01/quiz.json' ? 1 : 0);
        const prevScore = (prev.entry.graded ? 4 : 0) + (prev.entry.status === 'archived' ? 2 : 0) + (prev.entry.quizFile === 'quiz_01/quiz.json' ? 1 : 0);
        if (curScore > prevScore) {
          delete registry[prev.fid];
          bestByLessonUrl.set(urlKey, { fid: fid, entry: entry });
          registryChanged = true;
        } else if (entry.quizFile !== prev.entry.quizFile) {
          delete registry[fid];
          registryChanged = true;
        }
      }
    }

    if (registryChanged) {
      await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);
    }

    const healedRecord = Object.assign({}, record, {
      id: cleanCourseId,
      formatVersion: Spec.ARCHIVE_FORMAT_VERSION,
      manifest: recResult.manifest,
      streamsByLesson: streamsByLesson,
      updatedAt: new Date().toISOString()
    });
    await idbPut(STORE_COURSES, healedRecord);

    const stats = Object.assign({}, recResult.stats, { purgedStaleQuizzes: purgedStaleQuizzes });
    return {
      record: healedRecord,
      diskPaths: diskScan.diskPaths,
      verifyDisk: diskScan.verifyDisk,
      idbPaths: idbPaths,
      missingOnDiskButInIdb: recResult.missingOnDiskButInIdb,
      stats: stats
    };
  }

  // ===========================================================================
  // 2C. 3-Layer Fresh-Install Library Hydration & Disk Discovery
  // ===========================================================================

  let activeHydrationPromise = null;

  /**
   * Extract Wistia / MP4 / HLS stream descriptors from a saved `lesson.md`'s
   * `## Captured Media Streams` section so hydrated courses immediately know
   * where to repair or re-download missing videos on a fresh install.
   */
  function parseStreamsFromLessonMarkdown(mdText) {
    const streams = [];
    if (!mdText || typeof mdText !== 'string') return streams;
    const seen = new Set();
    const lines = mdText.split(/\r?\n/);
    for (const line of lines) {
      const m = line.match(/^\s*-\s*(WISTIA|MP4|HLS|AUDIO)\s*:\s*(https?:\/\/\S+)/i);
      if (!m) continue;
      const kindRaw = m[1].toLowerCase();
      const url = m[2].replace(/[)>.,;]+$/, '');
      const drmProtected = /\[DRM-PROTECTED\]/i.test(line);
      let wistiaId = '';
      const wm = url.match(/fast\.wistia\.(?:net|com)\/embed\/(?:iframe|medias)\/([a-z0-9]+)/i);
      if (wm) wistiaId = wm[1];
      const key = kindRaw + '::' + url;
      if (seen.has(key)) continue;
      seen.add(key);
      const entry = {
        kind: kindRaw === 'wistia' ? 'wistia' : kindRaw,
        url: url,
        drmProtected: drmProtected
      };
      if (wistiaId) entry.wistiaId = wistiaId;
      streams.push(entry);
    }
    return streams;
  }

  /**
   * Merge newly discovered on-disk courses (from Desktop Companion Bridge or the
   * 1-click Folder Import page) into IndexedDB (`STORE_COURSES`, `STORE_FILES`)
   * and `LINK_REGISTRY` without ever downgrading existing captures or answer keys.
   */
  async function ingestHydratedCourses(coursesPayload, options) {
    const list = Array.isArray(coursesPayload) ? coursesPayload : [];
    const opts = options || {};
    const source = opts.source || 'desktop';
    const settings = await Spec.getSettings();
    const registry = await Spec.getLinkRegistry();
    const nowIso = new Date().toISOString();

    let hydratedCount = 0;
    let restoredLessons = 0;
    let restoredValidVideos = 0;
    let restoredQuizzes = 0;
    let restoredGradedQuizzes = 0;
    let partFilesCount = 0;
    let registryChanged = false;
    const restoredCourseSummaries = [];

    for (const item of list) {
      if (!item || !item.manifest || typeof item.manifest !== 'object') continue;
      const courseId = Spec.slugify(item.manifest.id || item.id || item.dirName, 'archived-course');
      const incomingManifest = Object.assign({}, item.manifest, { id: courseId });

      const diskFiles = Array.isArray(item.diskFiles) ? item.diskFiles : [];
      const textFiles = Array.isArray(item.textFiles) ? item.textFiles : [];
      const quizSummaries = item.quizSummaries && typeof item.quizSummaries === 'object'
        ? item.quizSummaries
        : {};
      const partFiles = Array.isArray(item.partFiles) ? item.partFiles : [];
      partFilesCount += partFiles.length;

      const validDiskPaths = new Set();
      const allScannedPaths = new Set();
      for (const f of diskFiles) {
        if (!f || !f.path) continue;
        const cleanPath = String(f.path).replace(/\\/g, '/').replace(/^\/+/, '');
        if (!cleanPath || /\.part$/i.test(cleanPath)) continue;
        allScannedPaths.add(cleanPath);
        const isVid = /\.(mp4|m4v|webm)$/i.test(cleanPath);
        const size = Number(f.size || 0);
        const valid = f.valid !== false && (isVid ? size >= MIN_VALID_VIDEO_BYTES : size > 0);
        if (valid) {
          validDiskPaths.add(cleanPath);
          if (isVid) restoredValidVideos++;
        }
      }

      const existingRecord = await idbGet(STORE_COURSES, courseId);
      const rawMerged = mergeCourseManifests(
        existingRecord ? existingRecord.manifest : null,
        incomingManifest
      );

      // Reconcile manifest asset statuses strictly against authoritative on-disk paths
      const textFileByPath = new Map();
      for (const tf of textFiles) {
        if (!tf || !tf.path || typeof tf.content !== 'string') continue;
        const cleanPath = String(tf.path).replace(/\\/g, '/').replace(/^\/+/, '');
        if (cleanPath) textFileByPath.set(cleanPath, tf);
      }

      const streamsByLesson = Object.assign({}, existingRecord ? existingRecord.streamsByLesson : {});
      let courseLessonsCount = 0;

      for (const mod of (rawMerged.modules || [])) {
        for (const lesson of (mod.lessons || [])) {
          courseLessonsCount++;
          const lessonKey = mod.id + '/' + lesson.id;
          const mdEntry = textFileByPath.get(lessonKey + '/lesson.md');
          const parsedStreams = mdEntry ? parseStreamsFromLessonMarkdown(mdEntry.content) : [];

          for (const asset of (lesson.assets || [])) {
            if (!asset) continue;
            if (asset.file) {
              const relAssetPath = asset.file.startsWith(lessonKey + '/')
                ? asset.file
                : (lessonKey + '/' + asset.file);
              if (validDiskPaths.has(relAssetPath) && asset.status !== 'drm-protected') {
                asset.status = 'archived';
              } else if (
                allScannedPaths.size > 0 &&
                asset.type === 'video' &&
                !validDiskPaths.has(relAssetPath) &&
                asset.status === 'archived'
              ) {
                asset.status = 'pending';
              }
            }
            if (asset.type === 'video' && Array.isArray(asset.streams)) {
              for (const s of asset.streams) {
                if (s && s.url && !parsedStreams.some((x) => x.url === s.url)) {
                  parsedStreams.push(s);
                }
              }
            }
          }

          if (parsedStreams.length > 0) {
            const existingStreams = Array.isArray(streamsByLesson[lessonKey]) ? streamsByLesson[lessonKey] : [];
            const combined = existingStreams.slice();
            for (const s of parsedStreams) {
              if (!combined.some((x) => x && x.url === s.url)) {
                combined.push(s);
              }
            }
            streamsByLesson[lessonKey] = combined;
          }
        }
      }

      // Store text files (`lesson.md`, `*.vtt`, `quiz.json`) in IndexedDB without downgrading answers
      const filesToPut = [];
      for (const [cleanPath, tf] of textFileByPath.entries()) {
        let content = tf.content;
        const isQuizJson = /(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(cleanPath);
        if (isQuizJson) {
          try {
            const incomingQuiz = JSON.parse(content);
            const prevStored = await idbGet(STORE_FILES, courseId + '/' + cleanPath);
            if (prevStored && typeof prevStored.content === 'string') {
              const mergedQuiz = preserveCapturedQuizAnswers(incomingQuiz, JSON.parse(prevStored.content));
              content = JSON.stringify(mergedQuiz, null, 2);
            }
          } catch (_) {}
        }
        filesToPut.push({
          key: courseId + '/' + cleanPath,
          courseId: courseId,
          path: cleanPath,
          mime: tf.mime || (isQuizJson ? 'application/json;charset=utf-8' : 'text/plain;charset=utf-8'),
          isBinary: false,
          scraperVersion: Spec.ARCHIVE_FORMAT_VERSION,
          content: content,
          updatedAt: nowIso
        });
      }
      if (filesToPut.length > 0) {
        await idbPutMany(STORE_FILES, filesToPut);
      }

      // Rebuild/merge Google Forms LINK_REGISTRY entries from quiz assets + quizSummaries
      for (const mod of (rawMerged.modules || [])) {
        for (const lesson of (mod.lessons || [])) {
          for (const asset of (lesson.assets || [])) {
            if (!asset || asset.type !== 'quiz' || !asset.externalUrl) continue;
            if (!Spec.isGoogleFormsUrl(asset.externalUrl)) continue;
            const formId = Spec.extractGoogleFormId(asset.externalUrl);
            if (!formId) continue;

            const qFile = normalizeNestedQuizFile(asset.file);
            const relQuizPath = mod.id + '/' + lesson.id + '/' + qFile;
            let qSum = quizSummaries[relQuizPath] || null;
            if (!qSum && textFileByPath.has(relQuizPath)) {
              try {
                const parsedQ = JSON.parse(textFileByPath.get(relQuizPath).content);
                const counts = Spec.countKnownAnswers(parsedQ);
                qSum = {
                  title: (parsedQ.meta && parsedQ.meta.title) || '',
                  graded: Boolean((parsedQ.meta && parsedQ.meta.graded) || counts.known > 0),
                  questionCount: Array.isArray(parsedQ.questions) ? parsedQ.questions.length : 0,
                  knownAnswers: counts.known,
                  totalGradable: counts.total
                };
              } catch (_) {}
            }

            const onDiskOrText = validDiskPaths.has(relQuizPath) || textFileByPath.has(relQuizPath);
            if (qSum || onDiskOrText) restoredQuizzes++;
            const prevReg = registry[formId];
            const isGraded = Boolean((prevReg && prevReg.graded) || (qSum && qSum.graded));
            if (isGraded) restoredGradedQuizzes++;

            const statusVal =
              (prevReg && prevReg.status === 'archived') || onDiskOrText || asset.status === 'archived'
                ? 'archived'
                : (asset.status || 'pending');

            const nextEntry = Object.assign({}, prevReg || {}, {
              formId: formId,
              courseId: courseId,
              courseTitle: rawMerged.title || courseId,
              moduleId: mod.id,
              moduleTitle: mod.title || mod.id,
              lessonId: lesson.id,
              lessonTitle: lesson.title || lesson.id,
              quizFile: qFile,
              externalUrl: asset.externalUrl,
              isFeedback: Boolean(
                (prevReg && prevReg.isFeedback) ||
                Spec.isFeedbackOrSurveyText((qSum && qSum.title) || lesson.title || '')
              ),
              status: statusVal,
              graded: isGraded,
              questionCount: (qSum && qSum.questionCount) || (prevReg && prevReg.questionCount) || 0,
              knownAnswers: Math.max((qSum && qSum.knownAnswers) || 0, (prevReg && prevReg.knownAnswers) || 0),
              totalGradable: (qSum && qSum.totalGradable) || (prevReg && prevReg.totalGradable) || 0,
              updatedAt: nowIso
            });
            registry[formId] = nextEntry;
            registryChanged = true;
          }
        }
      }

      const idbFilesNow = await idbGetFilesByCourse(courseId);
      const idbPathsNow = new Set(idbFilesNow.map((f) => f && f.path).filter(Boolean));
      const finalRec = Spec.reconcileCourseManifest(rawMerged, {
        diskPaths: validDiskPaths,
        idbPaths: idbPathsNow,
        verifyDisk: validDiskPaths.size > 0 || allScannedPaths.size > 0
      });

      await idbPut(STORE_COURSES, {
        id: courseId,
        formatVersion: Spec.ARCHIVE_FORMAT_VERSION,
        manifest: finalRec.manifest,
        streamsByLesson: streamsByLesson,
        verifiedDiskPaths: Array.from(validDiskPaths),
        verifiedDiskSource: source,
        verifiedDiskAt: nowIso,
        partFiles: partFiles,
        updatedAt: nowIso
      });

      hydratedCount++;
      restoredLessons += courseLessonsCount;
      restoredCourseSummaries.push({
        id: courseId,
        title: finalRec.manifest.title || courseId,
        lessonsCount: courseLessonsCount,
        validVideos: Array.from(validDiskPaths).filter((p) => /\.(mp4|m4v|webm)$/i.test(p)).length,
        partFiles: partFiles.length
      });
    }

    if (registryChanged) {
      await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);
    }

    // Zero-click onboarding completion when pre-existing library courses were hydrated!
    if (opts.autoCompleteOnboarding && hydratedCount > 0 && !settings.archiveSetupComplete) {
      const nextSettings = Object.assign({}, settings, { archiveSetupComplete: true });
      if (
        opts.suggestedArchiveFolder &&
        (!settings.archiveFolder || settings.archiveFolder === 'Anamnesis')
      ) {
        nextSettings.archiveFolder = Spec.sanitizeArchiveFolder(opts.suggestedArchiveFolder);
      }
      await Spec.storageSet(Spec.STORAGE_KEYS.SETTINGS, nextSettings);
    }

    if (hydratedCount > 0 && Spec && Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.sendMessage) {
      try {
        const p = Spec.extApi.runtime.sendMessage({
          type: 'LIBRARY_HYDRATED',
          source: source,
          coursesCount: hydratedCount,
          restoredLessons: restoredLessons,
          restoredValidVideos: restoredValidVideos,
          restoredQuizzes: restoredQuizzes,
          restoredGradedQuizzes: restoredGradedQuizzes,
          partFilesCount: partFilesCount
        });
        if (p && typeof p.catch === 'function') p.catch(() => {});
      } catch (_) {}
    }

    return {
      ok: true,
      source: source,
      coursesCount: hydratedCount,
      restoredLessons: restoredLessons,
      restoredValidVideos: restoredValidVideos,
      restoredQuizzes: restoredQuizzes,
      restoredGradedQuizzes: restoredGradedQuizzes,
      partFilesCount: partFilesCount,
      courses: restoredCourseSummaries
    };
  }

  /**
   * Layer 2 (Standalone / Offline): Inspect Firefox Downloads history for existing
   * `<archiveFolder>/courses/<slug>/...` files on disk so a fresh install knows
   * courses already exist even before the Desktop App is opened.
   */
  async function scanDownloadsHistoryLibrary(archiveFolder) {
    const discoveredCourses = [];
    const unindexedCourses = [];
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.search) {
      return { ok: true, discoveredCourses: discoveredCourses, unindexedCourses: unindexedCourses };
    }

    try {
      const rootFolder = Spec.sanitizeArchiveFolder(archiveFolder);
      const coursesSegment = rootFolder + '/courses/';
      const needle = '/' + coursesSegment;
      const [completed, indexedCourses] = await Promise.all([
        ext.downloads.search({ state: 'complete', exists: true }),
        idbGetAll(STORE_COURSES)
      ]);

      const indexedIds = new Set((indexedCourses || []).map((c) => c && c.id).filter(Boolean));
      const bySlug = new Map();

      for (const d of (completed || [])) {
        if (!d || !d.filename) continue;
        const norm = String(d.filename).replace(/\\/g, '/');
        let tail = '';
        const idx = norm.lastIndexOf(needle);
        if (idx !== -1) tail = norm.slice(idx + needle.length);
        else if (norm.startsWith(coursesSegment)) tail = norm.slice(coursesSegment.length);
        if (!tail) continue;

        const slashIdx = tail.indexOf('/');
        if (slashIdx <= 0) continue;
        const slug = Spec.slugify(tail.slice(0, slashIdx), '');
        const relPath = tail.slice(slashIdx + 1);
        if (!slug || !relPath || /\.part$/i.test(relPath)) continue;

        let bucket = bySlug.get(slug);
        if (!bucket) {
          bucket = {
            id: slug,
            filesCount: 0,
            validVideos: 0,
            quizzes: 0,
            lessons: 0,
            hasCourseJson: false
          };
          bySlug.set(slug, bucket);
        }
        bucket.filesCount++;
        if (relPath === 'course.json') bucket.hasCourseJson = true;
        else if (/(?:^|\/)lesson\.md$/i.test(relPath)) bucket.lessons++;
        else if (/(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(relPath)) bucket.quizzes++;
        else if (/\.(mp4|m4v|webm)$/i.test(relPath)) {
          if (Number(d.fileSize || d.bytesReceived || 0) >= MIN_VALID_VIDEO_BYTES) {
            bucket.validVideos++;
          }
        }
      }

      for (const bucket of bySlug.values()) {
        discoveredCourses.push(bucket);
        if (!indexedIds.has(bucket.id)) {
          unindexedCourses.push(bucket);
        }
      }
      discoveredCourses.sort((a, b) => a.id.localeCompare(b.id));
      unindexedCourses.sort((a, b) => a.id.localeCompare(b.id));
    } catch (_) {}

    return { ok: true, discoveredCourses: discoveredCourses, unindexedCourses: unindexedCourses };
  }

  /**
   * Look up an existing archived/hydrated course in `STORE_COURSES` matching a
   * Thinkific course slug or page URL so saving/scanning reuses the exact
   * on-disk folder layout instead of creating duplicate modules or course folders.
   */
  async function findExistingCourseForPage(msg) {
    let all = await idbGetAll(STORE_COURSES);
    if (!all || all.length === 0) {
      await hydrateArchiveLibrary({ reason: 'course-lookup' }).catch(() => null);
      all = await idbGetAll(STORE_COURSES);
    }
    if (!all || all.length === 0) {
      return { ok: true, course: null };
    }

    const rawSlug = msg && msg.courseSlug ? String(msg.courseSlug) : '';
    const targetSlug = rawSlug ? Spec.slugify(rawSlug, '') : '';
    const rawPageUrl = msg && msg.pageUrl ? String(msg.pageUrl) : '';
    const normPageUrl = rawPageUrl.split('?')[0].replace(/\/+$/, '').toLowerCase();
    const contentMatch = normPageUrl.match(
      /\/(?:lessons|quizzes|pdfs|downloads|surveys|multimedia|assignments|texts|discussions)\/(\d+)/i
    );
    const pageContentId = contentMatch ? contentMatch[1] : '';

    let pageTakePrefix = '';
    try {
      if (rawPageUrl) {
        const u = new URL(rawPageUrl);
        const takeM = u.pathname.match(/^(\/courses\/take\/[^/?#]+)/i);
        if (takeM) pageTakePrefix = (u.origin + takeM[1]).toLowerCase();
      }
    } catch (_) {}

    // 1. Exact course slug match
    if (targetSlug) {
      const exact = all.find((rec) => {
        if (!rec) return false;
        const mId = rec.manifest && rec.manifest.id ? Spec.slugify(rec.manifest.id, '') : '';
        return Spec.slugify(rec.id || '', '') === targetSlug || mId === targetSlug;
      });
      if (exact) return { ok: true, course: exact };
    }

    // 2. Lesson sourceUrl or Thinkific numeric content ID match
    if (normPageUrl || pageContentId) {
      for (const rec of all) {
        const mods = rec && rec.manifest && Array.isArray(rec.manifest.modules) ? rec.manifest.modules : [];
        for (const mod of mods) {
          for (const l of (mod.lessons || [])) {
            const lUrl = String((l && l.sourceUrl) || '').split('?')[0].replace(/\/+$/, '').toLowerCase();
            if (!lUrl) continue;
            if (normPageUrl && lUrl === normPageUrl) return { ok: true, course: rec };
            if (pageContentId) {
              const lm = lUrl.match(
                /\/(?:lessons|quizzes|pdfs|downloads|surveys|multimedia|assignments|texts|discussions)\/(\d+)/i
              );
              if (lm && lm[1] === pageContentId) return { ok: true, course: rec };
            }
          }
        }
      }
    }

    // 3. Same origin + `/courses/take/<slug>` prefix match
    if (pageTakePrefix) {
      const byPrefix = all.find((rec) => {
        const sUrl = String((rec && rec.manifest && rec.manifest.sourceUrl) || '').toLowerCase();
        return sUrl && sUrl.startsWith(pageTakePrefix);
      });
      if (byPrefix) return { ok: true, course: byPrefix };
    }

    return { ok: true, course: null };
  }

  /**
   * Run Layer 1 (Desktop Bridge Zero-Click Hydration) + Layer 2 (Firefox Downloads
   * history detection) and cache the scan summary for Popup & Sidebar UIs.
   */
  async function hydrateArchiveLibrary(opts) {
    if (activeHydrationPromise && !(opts && opts.force)) {
      return activeHydrationPromise;
    }

    const runner = (async () => {
      const settings = await Spec.getSettings();
      const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
      let desktopConnected = false;
      let source = 'none';
      let ingestResult = {
        coursesCount: 0,
        restoredLessons: 0,
        restoredValidVideos: 0,
        restoredQuizzes: 0,
        restoredGradedQuizzes: 0,
        partFilesCount: 0,
        courses: []
      };

      if (
        DesktopBridge &&
        typeof DesktopBridge.fetchArchiveHydration === 'function' &&
        (settings.desktopSyncMode || 'auto') !== 'off'
      ) {
        const res = await DesktopBridge.fetchArchiveHydration(settings).catch(() => null);
        if (res && res.ok && Array.isArray(res.courses)) {
          desktopConnected = true;
          source = 'desktop';
          lastDesktopStatus = Object.assign(
            {
              connected: true,
              channel: res.channel || 'http',
              archiveRoot: res.archiveRoot || '',
              lastMigratedAt: res.lastMigratedAt || null,
              usesDownloadsRelay: Boolean(res.usesDownloadsRelay),
              downloadsStagingRoot: res.downloadsStagingRoot || '',
              checkedAt: new Date().toISOString()
            }
          );
          if (res.archiveRoot && Spec && Spec.storageSet) {
            Spec.storageSet(DESKTOP_ARCHIVE_META_KEY, {
              archiveRoot: res.archiveRoot,
              lastMigratedAt: res.lastMigratedAt || null,
              usesDownloadsRelay: Boolean(res.usesDownloadsRelay)
            }).catch(() => {});
          }
          if (res.courses.length > 0) {
            ingestResult = await ingestHydratedCourses(res.courses, {
              source: 'desktop',
              suggestedArchiveFolder: res.suggestedArchiveFolder,
              autoCompleteOnboarding: true
            });
          }
        }
      }

      const historyScan = await scanDownloadsHistoryLibrary(archiveFolder);
      if (!desktopConnected && historyScan.unindexedCourses.length > 0) {
        source = 'downloads-history';
      }

      const state = {
        ok: true,
        source: source,
        desktopConnected: desktopConnected,
        archiveRoot: (lastDesktopStatus && lastDesktopStatus.archiveRoot) || '',
        usesDownloadsRelay: Boolean(lastDesktopStatus && lastDesktopStatus.usesDownloadsRelay),
        lastMigratedAt: (lastDesktopStatus && lastDesktopStatus.lastMigratedAt) || null,
        hydratedCount: ingestResult.coursesCount,
        restoredLessons: ingestResult.restoredLessons,
        restoredValidVideos: ingestResult.restoredValidVideos,
        restoredQuizzes: ingestResult.restoredQuizzes,
        restoredGradedQuizzes: ingestResult.restoredGradedQuizzes,
        partFilesCount: ingestResult.partFilesCount,
        discoveredCourses: historyScan.discoveredCourses,
        unindexedCourses: historyScan.unindexedCourses,
        checkedAt: new Date().toISOString()
      };
      await Spec.storageSet(LIBRARY_SCAN_STORAGE_KEY, state);
      return state;
    })();

    activeHydrationPromise = runner;
    try {
      return await runner;
    } finally {
      if (activeHydrationPromise === runner) {
        activeHydrationPromise = null;
      }
    }
  }

  /**
   * Save a batch of course metadata, files, direct media downloads, and Google Form
   * bridge mappings sent from a platform adapter (e.g. adapters/thinkific.js).
   *
   * When `msg.writeToDisk !== false`, writes ALL files (`course.json`, `.md`, `.vtt`,
   * images, PDFs, `.quiz.json`, `.quiz.html`, and `.mp4` videos) directly into the
   * user's unified SPEC v1.0 archive folder (`Downloads/<archiveFolder>/courses/<id>/`).
   */
  async function saveCourseBatch(msg) {
    const incomingManifest = msg.manifest;
    if (!incomingManifest || !incomingManifest.id) {
      return { ok: false, error: 'Invalid course manifest' };
    }

    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const courseId = incomingManifest.id;

    // Pre-flight check: reconcile existing manifest, IndexedDB files, link registry, and
    // real files on disk BEFORE merging so stale/legacy data can never confuse this download!
    const preflight = await reconcileCourseArchive(courseId, archiveFolder);
    const existingRecord = preflight.record;
    const existingDiskPaths = preflight.diskPaths;

    const isAlreadySavedCourseAsset = (path, _externalUrl, isCourseLevelFlag) => {
      const isCourseLevel = Boolean(isCourseLevelFlag || /^assets\/[^/]+$/i.test(String(path || '')));
      if (!isCourseLevel || !path) return false;
      return existingDiskPaths.has(path);
    };

    const rawMergedManifest = mergeCourseManifests(
      existingRecord ? existingRecord.manifest : null,
      incomingManifest
    );
    // Run a fast pass over the newly merged manifest too so duplicate lessons/legacy paths
    // are collapsed immediately before saving to IndexedDB and disk.
    const mergedManifest = Spec.reconcileCourseManifest(rawMergedManifest, {
      diskPaths: existingDiskPaths,
      idbPaths: preflight.idbPaths,
      verifyDisk: false
    }).manifest;

    const streamsByLesson = Object.assign(
      {},
      existingRecord ? existingRecord.streamsByLesson : {},
      msg.streamsByLesson || {}
    );

    await idbPut(STORE_COURSES, {
      id: courseId,
      formatVersion: Spec.ARCHIVE_FORMAT_VERSION,
      manifest: mergedManifest,
      streamsByLesson: streamsByLesson,
      updatedAt: new Date().toISOString()
    });

    const fileRecords = [];
    for (const f of (msg.files || [])) {
      // Skip re-saving persistent course-level images that already exist on disk
      if (isAlreadySavedCourseAsset(f.path, f.externalUrl, f.courseLevel)) continue;
      let content = f.base64 ? base64ToUint8Array(f.base64) : (f.text || '');

      // Never wipe previously captured answers/explanations if the learner re-downloads
      // a native Thinkific quiz whose GET API omits answer keys!
      if (!f.base64 && /(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(f.path) && typeof content === 'string') {
        try {
          const prevStored = await idbGet(STORE_FILES, courseId + '/' + f.path);
          if (prevStored && typeof prevStored.content === 'string') {
            const mergedQuiz = preserveCapturedQuizAnswers(JSON.parse(content), JSON.parse(prevStored.content));
            content = JSON.stringify(mergedQuiz, null, 2);
          }
        } catch (_) {
          // Keep incoming content if previous file was unreadable
        }
      }

      fileRecords.push({
        key: courseId + '/' + f.path,
        courseId: courseId,
        path: f.path,
        mime: f.mime || 'application/octet-stream',
        isBinary: Boolean(f.base64),
        scraperVersion: Spec.ARCHIVE_FORMAT_VERSION,
        content: content,
        updatedAt: new Date().toISOString()
      });
    }
    await idbPutMany(STORE_FILES, fileRecords);

    // Update Google Forms <-> Lesson bridge registry (and resolve `forms.gle` short links
    // BEFORE persisting `course.json` so the manifest stores canonical Google Forms URLs!)
    const resolvedLinkEntries = [];
    let manifestUpdatedByResolve = false;
    if (Array.isArray(msg.linkEntries) && msg.linkEntries.length > 0) {
      const registry = await Spec.getLinkRegistry();
      for (const rawEntry of msg.linkEntries) {
        if (!rawEntry || !rawEntry.formId) continue;
        const entry = Object.assign({}, rawEntry);

        // Resolve BOTH `forms.gle` short links AND `/forms/d/<id>` (non-`/d/e/`) redirects
        // so `linkRegistry` always indexes the canonical `/d/e/1FAIpQL...` formId that
        // Google Forms loads on `viewform` and `viewscore`.
        const originalFormId = entry.formId;
        const needsRedirectResolve =
          entry.externalUrl &&
          (entry.formId.startsWith('short_') || !/\/forms\/(?:u\/\d+\/)?d\/e\//i.test(entry.externalUrl));

        if (needsRedirectResolve) {
          // Try `credentials: 'omit'` first (public `forms.gle` redirects work cleanly
          // without sending cookies), then fall back to `credentials: 'include'`.
          for (const credMode of ['omit', 'include']) {
            try {
              const resp = await fetch(entry.externalUrl, {
                method: 'GET',
                redirect: 'follow',
                credentials: credMode
              });
              const resolvedId = Spec.extractGoogleFormId(resp.url);
              if (resolvedId && !resolvedId.startsWith('short_')) {
                entry.originalFormId = originalFormId;
                entry.formId = resolvedId;
                entry.externalUrl = resp.url;
                break;
              }
            } catch (_) {
              // Try next credential mode or keep original ID if offline/unpermitted
            }
          }
        }

        // If a short link resolved to a canonical URL, update the matching quiz asset inside
        // `mergedManifest` so `course.json` on disk has the real canonical Google Forms URL.
        if (originalFormId !== entry.formId) {
          const mod = (mergedManifest.modules || []).find((m) => m.id === entry.moduleId);
          const lesson = mod ? (mod.lessons || []).find((l) => l.id === entry.lessonId) : null;
          if (lesson && Array.isArray(lesson.assets)) {
            const matchingAsset = lesson.assets.find(
              (a) => a.type === 'quiz' && (a.file === entry.quizFile || a.externalUrl === rawEntry.externalUrl)
            );
            if (matchingAsset) {
              matchingAsset.externalUrl = entry.externalUrl;
              manifestUpdatedByResolve = true;
            }
          }
        }

        const prev = registry[entry.formId] || registry[originalFormId];
        const preservedStatus = prev && prev.status === 'archived' ? 'archived' : (entry.status || 'pending');
        const preservedGraded = prev ? Boolean(prev.graded) : false;
        const sameLessonPrevSlot =
          prev &&
          prev.courseId === entry.courseId &&
          prev.moduleId === entry.moduleId &&
          prev.lessonId === entry.lessonId &&
          prev.quizFile &&
          /^quiz_[a-z0-9_-]+\/quiz\.json$/i.test(String(prev.quizFile))
            ? prev.quizFile
            : normalizeNestedQuizFile(entry.quizFile);

        const mergedEntry = Object.assign({}, prev || {}, entry, {
          quizFile: sameLessonPrevSlot,
          status: preservedStatus,
          graded: preservedGraded,
          updatedAt: new Date().toISOString()
        });
        registry[entry.formId] = mergedEntry;
        // Also keep alias under originalFormId if redirected so either URL shape matches
        if (originalFormId !== entry.formId) {
          registry[originalFormId] = mergedEntry;
        }
        resolvedLinkEntries.push(mergedEntry);
      }
      await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);

      if (manifestUpdatedByResolve) {
        await idbPut(STORE_COURSES, {
          id: courseId,
          formatVersion: Spec.ARCHIVE_FORMAT_VERSION,
          manifest: mergedManifest,
          streamsByLesson: streamsByLesson,
          updatedAt: new Date().toISOString()
        });
      }
    }

    // Write every file directly into the unified SPEC v1.1 folder on disk
    const isCheckpoint = Boolean(msg.checkpointOnly);
    const diskRoot = Spec.buildArchiveDiskPath(archiveFolder, courseId, '');
    if (msg.writeToDisk !== false) {
      // 1. Master course manifest (`course.json`) + lightweight offline navigator (`index.html`)
      try {
        await writeFileToArchiveDisk(
          archiveFolder,
          courseId,
          'course.json',
          JSON.stringify(mergedManifest, null, 2),
          'application/json;charset=utf-8'
        );
        if (!isCheckpoint) {
          await new Promise((r) => setTimeout(r, 80));
          const indexHtml = await buildCourseIndexHtml(courseId, mergedManifest);
          await writeFileToArchiveDisk(archiveFolder, courseId, 'index.html', indexHtml, 'text/html;charset=utf-8');
        }
      } catch (_) {}

      // 2. Lesson notes (lesson.md), images, PDFs, audio, captions (video.vtt), native quizzes (quiz.json + quiz.html)
      //    Stagger writes gently so Firefox never drops queued downloads on 150+ lesson courses.
      for (let rIdx = 0; rIdx < fileRecords.length; rIdx++) {
        const rec = fileRecords[rIdx];
        const writeWithRetry = async (rel, body, mime) => {
          for (let attempt = 0; attempt < 2; attempt++) {
            try {
              await writeFileToArchiveDisk(archiveFolder, courseId, rel, body, mime);
              return true;
            } catch (_) {
              if (attempt === 0) await new Promise((r) => setTimeout(r, 250));
            }
          }
          return false;
        };
        await writeWithRetry(rec.path, rec.content, rec.mime);
        if (settings.includeHtmlQuizzesInZip !== false && /(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(rec.path) && typeof rec.content === 'string') {
          try {
            const parsedQuiz = JSON.parse(rec.content);
            const html = Exporter.buildStandaloneQuizHTML(parsedQuiz);
            const htmlPath = rec.path.replace(/\.json$/i, '.html');
            await new Promise((r) => setTimeout(r, 30));
            await writeWithRetry(htmlPath, html, 'text/html;charset=utf-8');
          } catch (_) {}
        }
        if ((rIdx + 1) % 20 === 0) {
          await new Promise((r) => setTimeout(r, 120));
        } else {
          await new Promise((r) => setTimeout(r, 30));
        }
      }

      // 3. Direct URL downloads:
      //    - Images, audio & PDFs download immediately (lightweight).
      //    - Videos (`kind === 'video'`) go through our bounded-concurrency Video Download Queue
      //      (max 2 concurrent, .part/stub cleanup, and automatic Wistia re-resolve retries!).
      const directList = Array.isArray(msg.directDownloads) ? msg.directDownloads : [];
      const nonVideoDownloads = [];
      const videoQueueItems = [];
      for (const item of directList) {
        if (!item || !item.url || !item.path) continue;
        if (item.kind === 'video') {
          const alreadyValidOnDisk = Boolean(
            !msg.singleLesson && preflight.verifyDisk && preflight.diskPaths.has(item.path)
          );
          if (!alreadyValidOnDisk) {
            videoQueueItems.push({
              archiveFolder: archiveFolder,
              courseId: courseId,
              path: item.path,
              url: item.url,
              wistiaId: item.wistiaId || '',
              force: Boolean(msg.singleLesson),
              attempt: 0,
              needsResolve: false
            });
          }
        } else {
          nonVideoDownloads.push(item);
        }
      }

      for (const item of nonVideoDownloads) {
        // Skip re-downloading course-level assets (logo, cover, banner) once already archived
        if (isAlreadySavedCourseAsset(item.path, item.url, item.courseLevel)) continue;
        // Skip re-downloading PDFs/images/audio already present on disk from a previous run
        if (!msg.singleLesson && preflight.verifyDisk && preflight.diskPaths.has(item.path)) continue;
        for (let attempt = 0; attempt < 2; attempt++) {
          try {
            const downloadId = await downloadDirectUrlToArchiveDisk(archiveFolder, courseId, item.path, item.url);
            if (downloadId != null) {
              activeAssetDownloads.set(downloadId, {
                archiveFolder: archiveFolder,
                courseId: courseId,
                path: item.path,
                url: item.url,
                kind: item.kind || 'asset',
                attempt: 0
              });
            }
            scheduleDesktopInboxRelay();
            break;
          } catch (_) {
            if (attempt === 0) await new Promise((r) => setTimeout(r, 400));
          }
        }
        await new Promise((r) => setTimeout(r, 80));
      }

      if (videoQueueItems.length > 0) {
        enqueueVideoDownloads(videoQueueItems);
      }
    }

    // 4. Linked Google Forms capture & re-export (deferred until final save when checkpointOnly === true):
    //    - First check IndexedDB for each linked quiz slot:
    //      * If a quiz is already saved in IndexedDB (e.g., user deleted the folder on disk
    //        and clicked Download Lesson / Full Course again), re-write its `quiz.json` and
    //        `quiz.html` to disk so the folder is ALWAYS complete!
    //      * Queue capture if no quiz is saved yet, OR if opt-in auto-submit was enabled
    //        and the saved copy is still ungraded or missing some answer keys (`known < total`).
    //    - `msg.autoSubmitForms` is honored directly (authorized by the user's click before
    //      the popup auto-resets the checkbox back to OFF for safety).
    let quizFetch = null;
    if (!isCheckpoint && resolvedLinkEntries.length > 0 && msg.writeToDisk !== false) {
      const useAutoSubmit = Boolean(msg.autoSubmitForms);
      const entriesToCapture = [];
      let reexportedCount = 0;

      for (const entry of resolvedLinkEntries) {
        const qFile = entry.quizFile || 'quiz_01/quiz.json';
        const relPath = entry.moduleId + '/' + entry.lessonId + '/' + qFile;
        const stored = await idbGet(STORE_FILES, courseId + '/' + relPath);
        let storedPayload = null;
        if (stored && typeof stored.content === 'string') {
          try {
            storedPayload = JSON.parse(stored.content);
          } catch (_) {
            storedPayload = null;
          }
        }

        const counts = storedPayload ? Spec.countKnownAnswers(storedPayload) : { known: 0, total: 0 };
        const hasFullAnswers = Boolean(
          storedPayload && storedPayload.meta && storedPayload.meta.graded && counts.total > 0 && counts.known >= counts.total
        );

        const isFeedbackEntry = Boolean(entry.isFeedback || Spec.isFeedbackOrSurveyText(entry.linkLabel || ''));
        const needsCapture = !storedPayload || (useAutoSubmit && !hasFullAnswers && !isFeedbackEntry);
        if (needsCapture && !(useAutoSubmit && isFeedbackEntry)) {
          entriesToCapture.push(entry);
        } else if (storedPayload) {
          // Already captured in IndexedDB -> ensure `quiz.json` + `quiz.html` exist on disk too!
          try {
            await writeFileToArchiveDisk(
              archiveFolder,
              courseId,
              relPath,
              JSON.stringify(storedPayload, null, 2),
              'application/json;charset=utf-8'
            );
            if (settings.includeHtmlQuizzesInZip !== false) {
              await new Promise((r) => setTimeout(r, 80));
              await writeFileToArchiveDisk(
                archiveFolder,
                courseId,
                relPath.replace(/\.json$/i, '.html'),
                Exporter.buildStandaloneQuizHTML(storedPayload),
                'text/html;charset=utf-8'
              );
            }
            reexportedCount++;
          } catch (_) {}
        }
      }

      if (entriesToCapture.length > 0) {
        if (useAutoSubmit) {
          if (entriesToCapture.length <= 3) {
            // Single-lesson download: await auto-progress to View Score so the MV3 event page
            // stays alive and the popup reports exact answer-key capture feedback!
            const autoResults = {
              total: entriesToCapture.length + reexportedCount,
              fetched: reexportedCount,
              gradedFetched: reexportedCount,
              failed: 0,
              details: []
            };
            for (const entry of entriesToCapture) {
              const tabRes = await runSingleAutoProgressTab(entry, 'auto-submit');
              if (tabRes && tabRes.ok && tabRes.status === 'saved-graded') {
                autoResults.fetched++;
                autoResults.gradedFetched++;
                autoResults.details.push({ formId: entry.formId, status: 'saved-graded', questions: tabRes.questions || 0 });
              } else if (tabRes && tabRes.ok && tabRes.status === 'saved-ungraded') {
                autoResults.fetched++;
                autoResults.details.push({ formId: entry.formId, status: 'saved-ungraded', questions: tabRes.questions || 0 });
              } else {
                autoResults.failed++;
                autoResults.details.push({
                  formId: entry.formId,
                  status: (tabRes && tabRes.status) || 'failed',
                  error: tabRes && tabRes.error
                });
              }
            }
            quizFetch = autoResults;
          } else {
            // Full-course download: run sequentially in the background queue
            enqueueAutoProgressForms(entriesToCapture);
            quizFetch = {
              total: entriesToCapture.length + reexportedCount,
              fetched: reexportedCount,
              queuedAutoSubmit: entriesToCapture.length
            };
          }
        } else if (entriesToCapture.length <= 3) {
          try {
            const fetchRes = await autoFetchSpecificFormEntries(entriesToCapture);
            quizFetch = fetchRes && fetchRes.results ? fetchRes.results : null;
            if (quizFetch && reexportedCount > 0) {
              quizFetch.total += reexportedCount;
              quizFetch.fetched += reexportedCount;
            }
          } catch (err) {
            quizFetch = {
              total: entriesToCapture.length + reexportedCount,
              fetched: reexportedCount,
              failed: entriesToCapture.length,
              details: [{ status: 'error', error: err ? err.message : String(err) }]
            };
          }
        } else {
          // Larger full-course batches run non-blocking in the background
          autoFetchSpecificFormEntries(entriesToCapture).catch(() => {});
          quizFetch = {
            total: entriesToCapture.length + reexportedCount,
            fetched: reexportedCount,
            backgroundQueued: entriesToCapture.length
          };
        }
      } else if (reexportedCount > 0) {
        quizFetch = { total: reexportedCount, fetched: reexportedCount, gradedFetched: reexportedCount, failed: 0 };
      }
    }

    return { ok: true, courseId: courseId, diskRoot: diskRoot, quizFetch: quizFetch };
  }

  /**
   * Save a Google Form quiz captured by adapters/google-forms.js (or background auto-fetch)
   * directly into its bridged course slot (both IndexedDB AND the SPEC folder on disk)
   * and flip its `course.json` status to `archived`.
   */
  async function captureLinkedQuiz(msg) {
    const { formId, linkEntry, payload } = msg;
    if (!linkEntry || !linkEntry.courseId || !payload) {
      return { ok: false, error: 'Missing linkEntry or quiz payload' };
    }

    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const courseId = linkEntry.courseId;
    // Pre-flight check: heal stale manifest/cache BEFORE merging or writing this quiz
    const preflight = await reconcileCourseArchive(courseId, archiveFolder);
    const record = preflight.record || (await idbGet(STORE_COURSES, courseId));
    // SPEC v1.1 nested lesson layout: `<moduleId>/<lessonId>/<quiz_01/quiz.json>`
    const quizFile = normalizeNestedQuizFile(linkEntry.quizFile);
    const relPath = linkEntry.moduleId + '/' + linkEntry.lessonId + '/' + quizFile;
    const htmlRelPath = relPath.replace(/\.json$/i, '.html');
    const incomingGraded = Boolean(payload.meta && payload.meta.graded);

    // Inspect any previously archived copy at this exact quiz slot:
    //   1. Downgrade guard: never let an ungraded snapshot overwrite a graded quiz.
    //   2. Answer-key merge: when a form hides correct answers on missed questions,
    //      merging across attempts keeps every previously discovered answer key!
    let existingPayload = null;
    const existingFile = await idbGet(STORE_FILES, courseId + '/' + relPath);
    if (existingFile && typeof existingFile.content === 'string') {
      try {
        existingPayload = JSON.parse(existingFile.content);
      } catch (_) {
        existingPayload = null;
      }
    }

    if (!incomingGraded && existingPayload && existingPayload.meta && existingPayload.meta.graded === true) {
      return {
        ok: true,
        skippedDowngrade: true,
        courseId: courseId,
        path: relPath,
        diskPath: Spec.buildArchiveDiskPath(archiveFolder, courseId, relPath)
      };
    }

    const effectivePayload = existingPayload
      ? Spec.mergeQuizPayloads(existingPayload, payload)
      : payload;
    const answerCounts = Spec.countKnownAnswers(effectivePayload);
    const jsonText = JSON.stringify(effectivePayload, null, 2);

    await idbPut(STORE_FILES, {
      key: courseId + '/' + relPath,
      courseId: courseId,
      path: relPath,
      mime: 'application/json;charset=utf-8',
      isBinary: false,
      scraperVersion: Spec.ARCHIVE_FORMAT_VERSION,
      content: jsonText,
      updatedAt: new Date().toISOString()
    });

    const canonicalUrl =
      (effectivePayload.meta && effectivePayload.meta.sourceUrl) ||
      linkEntry.externalUrl ||
      '';

    if (record && record.manifest) {
      const mod = (record.manifest.modules || []).find((m) => m.id === linkEntry.moduleId);
      const lesson = mod ? (mod.lessons || []).find((l) => l.id === linkEntry.lessonId) : null;
      if (lesson) {
        // Match primarily by exact `file` slot (`quiz_01/quiz.json`) so claiming a
        // pending `forms.gle` slot updates it in place instead of appending a duplicate!
        const asset = (lesson.assets || []).find(
          (a) => a.type === 'quiz' && a.file === quizFile
        ) || (lesson.assets || []).find(
          (a) => a.type === 'quiz' && linkEntry.externalUrl && a.externalUrl === linkEntry.externalUrl
        );
        if (asset) {
          asset.status = 'archived';
          if (canonicalUrl && /docs\.google\.com\/forms\//i.test(canonicalUrl)) {
            asset.externalUrl = canonicalUrl;
          }
        } else {
          lesson.assets = lesson.assets || [];
          lesson.assets.push({
            type: 'quiz',
            file: quizFile,
            htmlFile: quizFile.replace(/\.json$/i, '.html'),
            sourcePlatform: 'google-forms',
            externalUrl: canonicalUrl,
            status: 'archived'
          });
        }
        record.manifest.archivedAt = new Date().toISOString();
        record.updatedAt = new Date().toISOString();
        await idbPut(STORE_COURSES, record);
      }
    }

    // Update the link registry entry AND any alias entries pointing to the same quiz slot
    // (such as an unresolved `short_*` alias for `quiz_01/quiz.json`).
    const registry = await Spec.getLinkRegistry();
    let registryChanged = false;
    const nowIso = new Date().toISOString();
    const qCount = Array.isArray(effectivePayload.questions) ? effectivePayload.questions.length : 0;

    if (formId && formId !== 'unknown_form') {
      // Upsert canonical `formId` into the registry even if it was originally only indexed
      // under a `short_*` key — guarantees future `viewscore` visits map straight to `quiz_01`!
      const baseEntry = registry[formId] || Object.assign({}, linkEntry, { formId: formId, quizFile: quizFile });
      baseEntry.status = 'archived';
      baseEntry.graded = Boolean(baseEntry.graded || incomingGraded);
      baseEntry.questionCount = qCount;
      baseEntry.knownAnswers = answerCounts.known;
      baseEntry.totalGradable = answerCounts.total;
      baseEntry.capturedAt = nowIso;
      if (canonicalUrl && /docs\.google\.com\/forms\//i.test(canonicalUrl)) {
        baseEntry.externalUrl = canonicalUrl;
      }
      registry[formId] = baseEntry;
      registryChanged = true;
    }

    for (const [key, entry] of Object.entries(registry)) {
      if (
        entry &&
        entry.courseId === courseId &&
        entry.moduleId === linkEntry.moduleId &&
        entry.lessonId === linkEntry.lessonId &&
        entry.quizFile === quizFile
      ) {
        entry.status = 'archived';
        entry.graded = Boolean(entry.graded || incomingGraded);
        entry.questionCount = qCount;
        entry.knownAnswers = answerCounts.known;
        entry.totalGradable = answerCounts.total;
        entry.capturedAt = nowIso;
        if (canonicalUrl && /docs\.google\.com\/forms\//i.test(canonicalUrl)) {
          entry.externalUrl = canonicalUrl;
        }
        registry[key] = entry;
        registryChanged = true;
      }
    }
    // Deduplicate leftover duplicate registry slots for the exact same lesson + externalUrl
    // (keeping the graded/archived copy and pruning older ungraded duplicates like stale quiz_03)
    const bestByLessonUrl = new Map();
    for (const [fid, entry] of Object.entries(registry)) {
      if (!entry || entry.courseId !== courseId || !entry.externalUrl) continue;
      const urlKey = entry.moduleId + '/' + entry.lessonId + '::' + entry.externalUrl.trim().toLowerCase();
      const prev = bestByLessonUrl.get(urlKey);
      if (!prev) {
        bestByLessonUrl.set(urlKey, { fid: fid, entry: entry });
      } else {
        const curScore = (entry.graded ? 4 : 0) + (entry.status === 'archived' ? 2 : 0) + (entry.quizFile === 'quiz_01/quiz.json' ? 1 : 0);
        const prevScore = (prev.entry.graded ? 4 : 0) + (prev.entry.status === 'archived' ? 2 : 0) + (prev.entry.quizFile === 'quiz_01/quiz.json' ? 1 : 0);
        if (curScore > prevScore) {
          delete registry[prev.fid];
          bestByLessonUrl.set(urlKey, { fid: fid, entry: entry });
          registryChanged = true;
        } else if (entry.quizFile !== prev.entry.quizFile) {
          delete registry[fid];
          registryChanged = true;
        }
      }
    }

    if (registryChanged) {
      await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);
    }

    // Automatically write `quiz.json`, standalone `quiz.html`, and updated `course.json`
    // straight into `<archiveFolder>/courses/<courseId>/<moduleId>/<lessonId>/<quiz_01>/`!
    // Small 80ms stagger between browser.downloads calls prevents Firefox from dropping
    // back-to-back Blob downloads with `conflictAction: 'overwrite'`.
    const diskPath = Spec.buildArchiveDiskPath(archiveFolder, courseId, relPath);
    try {
      await writeFileToArchiveDisk(archiveFolder, courseId, relPath, jsonText, 'application/json;charset=utf-8');
      if (settings.includeHtmlQuizzesInZip !== false) {
        await new Promise((r) => setTimeout(r, 80));
        const htmlText = Exporter.buildStandaloneQuizHTML(effectivePayload);
        await writeFileToArchiveDisk(archiveFolder, courseId, htmlRelPath, htmlText, 'text/html;charset=utf-8');
      }
      if (record && record.manifest) {
        await new Promise((r) => setTimeout(r, 80));
        await writeFileToArchiveDisk(
          archiveFolder,
          courseId,
          'course.json',
          JSON.stringify(record.manifest, null, 2),
          'application/json;charset=utf-8'
        );
        await new Promise((r) => setTimeout(r, 80));
        const indexHtml = await buildCourseIndexHtml(courseId, record.manifest);
        await writeFileToArchiveDisk(archiveFolder, courseId, 'index.html', indexHtml, 'text/html;charset=utf-8');
      }
    } catch (err) {
      return { ok: false, error: 'Disk write failed: ' + (err ? err.message : String(err)) };
    }

    return {
      ok: true,
      courseId: courseId,
      path: relPath,
      diskPath: diskPath,
      knownAnswers: answerCounts.known,
      totalGradable: answerCounts.total
    };
  }

  /**
   * Strip Markdown formatting (`**bold**`, `*italic*`, `` `code` ``), leading option
   * labels (`A. `, `B) `), and collapse whitespace/punctuation so DOM `innerText`
   * reliably matches Markdown-formatted strings stored inside `quiz.json`.
   */
  function normalizePlainMatchText(text) {
    return String(text || '')
      .replace(/[*_`~#>]/g, ' ')
      .replace(/^\s*[A-F]\s*[.)]\s+/i, '')
      .replace(/\s+/g, ' ')
      .replace(/[^\p{L}\p{N}\s]/gu, '')
      .trim()
      .toLowerCase();
  }

  /**
   * Match an incoming native quiz question against a `quiz.json` question array,
   * trying Thinkific's exact `sourceQuestionId` first, then Markdown-stripped text.
   */
  function findMatchingQuizQuestion(questions, questionId, questionText) {
    const list = Array.isArray(questions) ? questions : [];
    const wantedId = String(questionId || '').trim();
    if (wantedId) {
      const byId = list.find(
        (q) => q && q.context && String(q.context.sourceQuestionId || '') === wantedId
      );
      if (byId) return byId;
    }

    const rawKey = Spec.normalizeQuestionKey(questionText);
    const plainKey = normalizePlainMatchText(questionText);
    if (!plainKey && !rawKey) return null;

    return list.find((q) => {
      if (!q || q.type === 'context') return false;
      const qRaw = Spec.normalizeQuestionKey(q.question);
      const qPlain = normalizePlainMatchText(q.question);
      if (rawKey && qRaw === rawKey) return true;
      if (plainKey && qPlain === plainKey) return true;
      if (plainKey.length >= 10 && qPlain.length >= 10 && (qPlain.includes(plainKey) || plainKey.includes(qPlain))) {
        return true;
      }
      return false;
    }) || null;
  }

  /**
   * Snap captured DOM answer labels onto the exact option strings in `match.options`
   * (so `quiz.html` and the Desktop `QuizPlayer` recognize them even if Markdown
   * formatting or leading letter badges differed). Falls back to 0-based indices.
   */
  function resolveCanonicalCorrectAnswers(match, rawAnswers, rawIndices) {
    const options = Array.isArray(match && match.options) ? match.options : [];
    const resolved = [];
    const addUnique = (val) => {
      const clean = String(val || '').trim();
      if (clean && !resolved.includes(clean)) resolved.push(clean);
    };

    const incoming = Array.isArray(rawAnswers) ? rawAnswers : [];
    for (const ans of incoming) {
      const trimmed = String(ans || '').trim();
      if (!trimmed) continue;
      if (options.includes(trimmed)) {
        addUnique(trimmed);
        continue;
      }
      const normAns = normalizePlainMatchText(trimmed);
      const exactOpt = options.find((opt) => normalizePlainMatchText(opt) === normAns);
      if (exactOpt) {
        addUnique(exactOpt);
        continue;
      }
      const partialOpt = normAns.length >= 3
        ? options.find((opt) => {
            const normOpt = normalizePlainMatchText(opt);
            return normOpt && (normOpt.includes(normAns) || normAns.includes(normOpt));
          })
        : null;
      addUnique(partialOpt || trimmed);
    }

    // Fallback: if DOM text had unexpected badge noise, use the 0-based choice index
    if (resolved.length === 0 && Array.isArray(rawIndices) && options.length > 0) {
      for (const idx of rawIndices) {
        if (typeof idx === 'number' && idx >= 0 && idx < options.length) {
          addUnique(options[idx]);
        }
      }
    }

    return resolved;
  }

  /**
   * Preserve previously captured answers & teacher explanations when re-saving a
   * quiz payload (e.g., clicking "Download Current Lesson" again on a Thinkific quiz).
   */
  function preserveCapturedQuizAnswers(incomingPayload, prevPayload) {
    if (!incomingPayload || !Array.isArray(incomingPayload.questions) || !prevPayload || !Array.isArray(prevPayload.questions)) {
      return incomingPayload;
    }
    for (const q of incomingPayload.questions) {
      if (!q || q.type === 'context') continue;
      const qId = q.context && q.context.sourceQuestionId ? q.context.sourceQuestionId : '';
      const prevQ = findMatchingQuizQuestion(prevPayload.questions, qId, q.question);
      if (!prevQ) continue;
      if ((!Array.isArray(q.correct) || q.correct.length === 0) && Array.isArray(prevQ.correct) && prevQ.correct.length > 0) {
        q.correct = resolveCanonicalCorrectAnswers(q, prevQ.correct, []);
      }
      if (String(prevQ.feedback || '').trim().length > String(q.feedback || '').trim().length) {
        q.feedback = prevQ.feedback;
      }
    }
    const counts = Spec.countKnownAnswers(incomingPayload);
    if (counts.known > 0 && incomingPayload.meta) {
      incomingPayload.meta.graded = true;
    }
    return incomingPayload;
  }

  /**
   * Merge a single revealed answer key + explanation from a native Thinkific quiz question
   * (`#explanation` in the Thinkific Course Player DOM) directly into the archived
   * `quiz_01/quiz.json` & `quiz_01/quiz.html` on disk!
   */
  async function mergeNativeQuizAnswer(msg) {
    if (!msg || !msg.courseId || (!msg.questionText && !msg.questionId)) {
      return { ok: false, error: 'Missing course or question context' };
    }
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const courseId = Spec.slugify(msg.courseId, msg.courseId);
    const quizFile = normalizeNestedQuizFile(msg.quizFile || 'quiz_01/quiz.json');
    let relPath = (msg.moduleId && msg.lessonId) ? (msg.moduleId + '/' + msg.lessonId + '/' + quizFile) : '';

    let stored = relPath ? await idbGet(STORE_FILES, courseId + '/' + relPath) : null;
    let payload = null;
    let match = null;

    if (stored && typeof stored.content === 'string') {
      try {
        payload = JSON.parse(stored.content);
        match = findMatchingQuizQuestion(payload.questions, msg.questionId, msg.questionText);
      } catch (_) {
        payload = null;
      }
    }

    // Fallback: if the exact module/lesson folder key changed (e.g. legacy `#` in folder name),
    // search all archived `quiz.json` files inside this course for the matching question!
    if (!match) {
      const courseFiles = await idbGetFilesByCourse(courseId);
      for (const rec of (courseFiles || [])) {
        if (!rec || typeof rec.content !== 'string' || !/(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(rec.path || '')) {
          continue;
        }
        try {
          const parsed = JSON.parse(rec.content);
          const candidate = findMatchingQuizQuestion(parsed.questions, msg.questionId, msg.questionText);
          if (candidate) {
            stored = rec;
            relPath = rec.path;
            payload = parsed;
            match = candidate;
            break;
          }
        } catch (_) {}
      }
    }

    if (!stored || !payload) {
      return { ok: false, skipped: true, reason: 'quiz-not-archived-yet' };
    }
    if (!match) {
      return { ok: false, skipped: true, reason: 'question-not-found' };
    }

    const htmlRelPath = relPath.replace(/\.json$/i, '.html');
    let changed = false;

    const canonicalCorrect = resolveCanonicalCorrectAnswers(match, msg.correctAnswers, msg.correctIndices);
    if (canonicalCorrect.length > 0) {
      const prevSet = new Set((match.correct || []).map((s) => String(s).trim().toLowerCase()));
      const nextSet = new Set(canonicalCorrect.map((s) => s.toLowerCase()));
      const same = prevSet.size === nextSet.size && Array.from(nextSet).every((v) => prevSet.has(v));
      if (!same) {
        match.correct = canonicalCorrect;
        changed = true;
      }
    }

    const incomingExplanation = String(msg.explanation || '').trim();
    if (incomingExplanation && incomingExplanation.length > String(match.feedback || '').trim().length) {
      match.feedback = incomingExplanation;
      changed = true;
    }

    const counts = Spec.countKnownAnswers(payload);
    if (counts.known > 0 && payload.meta && !payload.meta.graded) {
      payload.meta.graded = true;
      changed = true;
    }

    if (!changed) {
      return {
        ok: true,
        changed: false,
        knownAnswers: counts.known,
        totalGradable: counts.total,
        capturedAnswer: canonicalCorrect.length > 0,
        capturedExplanation: Boolean(incomingExplanation)
      };
    }

    const jsonText = JSON.stringify(payload, null, 2);
    await idbPut(STORE_FILES, Object.assign({}, stored, {
      content: jsonText,
      scraperVersion: Spec.ARCHIVE_FORMAT_VERSION,
      updatedAt: new Date().toISOString()
    }));

    try {
      await writeFileToArchiveDisk(archiveFolder, courseId, relPath, jsonText, 'application/json;charset=utf-8');
      if (settings.includeHtmlQuizzesInZip !== false) {
        await new Promise((r) => setTimeout(r, 80));
        await writeFileToArchiveDisk(
          archiveFolder,
          courseId,
          htmlRelPath,
          Exporter.buildStandaloneQuizHTML(payload),
          'text/html;charset=utf-8'
        );
      }
    } catch (_) {}

    return {
      ok: true,
      changed: true,
      knownAnswers: counts.known,
      totalGradable: counts.total,
      capturedAnswer: canonicalCorrect.length > 0,
      capturedExplanation: Boolean(incomingExplanation)
    };
  }

  /**
   * Fetch a specific array of linked Google Form entries in the background using a
   * two-stage pipeline:
   *   Stage 1 (Fast headless `fetch`): Parses `FB_PUBLIC_LOAD_DATA_` directly.
   *     Tries both `omit` and `include` credentials and only accepts HTML that actually
   *     contains `FB_PUBLIC_LOAD_DATA_` (never stopping early on a Google Sign-In page).
   *   Stage 2 (Read-only hidden-tab fallback): If Stage 1 fails (e.g. `forms.gle` CORS,
   *     ungranted host permission, or Firefox Total Cookie Protection), opens a hidden
   *     tab in strictly read-only `snapshot-only` mode (NEVER clicks Next/Submit!).
   */
  async function autoFetchSpecificFormEntries(entries) {
    const results = { total: entries.length, fetched: 0, skipped: 0, failed: 0, details: [] };

    for (const entry of entries) {
      if (!entry || !entry.externalUrl || !Spec.isGoogleFormsUrl(entry.externalUrl)) {
        results.skipped++;
        continue;
      }

      let stage1Err = null;
      let capturedViaFetch = false;

      // --- Stage 1: Headless `fetch()` + `FB_PUBLIC_LOAD_DATA_` parser ---
      try {
        const isShortLink = /forms\.gle\//i.test(entry.externalUrl);
        const credOrder = isShortLink ? ['omit', 'include'] : ['include', 'omit'];
        let matchedHtml = '';
        let resolvedUrl = entry.externalUrl;

        for (const credMode of credOrder) {
          try {
            const candidate = await fetch(entry.externalUrl, { credentials: credMode, redirect: 'follow' });
            if (!candidate.ok) {
              stage1Err = new Error('HTTP ' + candidate.status);
              continue;
            }
            const text = await candidate.text();
            if (text && text.includes('FB_PUBLIC_LOAD_DATA_')) {
              matchedHtml = text;
              resolvedUrl = candidate.url || entry.externalUrl;
              break;
            }
            // If `forms.gle` returned an interstitial HTML redirect, follow the embedded docs.google.com link
            const embeddedFormMatch = text.match(/https:\/\/docs\.google\.com\/forms\/[^\s"'<>\\]+/i);
            if (embeddedFormMatch) {
              const targetUrl = embeddedFormMatch[0].replace(/&amp;/g, '&');
              const resp2 = await fetch(targetUrl, { credentials: credMode, redirect: 'follow' });
              if (resp2.ok) {
                const text2 = await resp2.text();
                if (text2 && text2.includes('FB_PUBLIC_LOAD_DATA_')) {
                  matchedHtml = text2;
                  resolvedUrl = resp2.url || targetUrl;
                  break;
                }
              }
            }
            stage1Err = new Error('No FB_PUBLIC_LOAD_DATA_ (may require Google sign-in)');
          } catch (e) {
            stage1Err = e;
          }
        }

        if (matchedHtml) {
          const resolvedId = Spec.extractGoogleFormId(resolvedUrl);
          const effectiveFormId = (resolvedId && !resolvedId.startsWith('short_')) ? resolvedId : entry.formId;
          const effectiveEntry = Object.assign({}, entry, {
            formId: effectiveFormId,
            externalUrl: resolvedUrl
          });

          const payload = GFormParser.parseGoogleFormHtml(matchedHtml, {
            courseId: effectiveEntry.courseId,
            lessonId: effectiveEntry.moduleId + '/' + effectiveEntry.lessonId,
            sourceUrl: resolvedUrl,
            graded: false
          });

          if (payload && payload.questions && payload.questions.length > 0) {
            await captureLinkedQuiz({ formId: effectiveFormId, linkEntry: effectiveEntry, payload: payload });
            capturedViaFetch = true;
            results.fetched++;
            results.details.push({
              formId: effectiveFormId,
              lesson: entry.lessonTitle,
              status: 'fetched',
              questions: payload.questions.length
            });
          }
        }
      } catch (err) {
        stage1Err = err;
      }

      if (capturedViaFetch) continue;

      // --- Stage 2: Read-only hidden tab fallback (follows forms.gle & uses real browser cookies) ---
      try {
        const tabRes = await runSingleAutoProgressTab(entry, 'snapshot-only');
        if (tabRes && tabRes.ok && tabRes.status === 'saved-snapshot') {
          results.fetched++;
          results.details.push({
            formId: entry.formId,
            lesson: entry.lessonTitle,
            status: 'fetched-via-tab',
            questions: tabRes.questions || 0
          });
        } else {
          results.failed++;
          results.details.push({
            formId: entry.formId,
            lesson: entry.lessonTitle,
            status: (tabRes && tabRes.status) || 'fetch-failed',
            error: (stage1Err && stage1Err.message) || (tabRes && tabRes.error) || 'Could not load quiz'
          });
        }
      } catch (err) {
        results.failed++;
        results.details.push({
          formId: entry.formId,
          lesson: entry.lessonTitle,
          status: 'error',
          error: (err && err.message) || (stage1Err && stage1Err.message) || String(err)
        });
      }
    }

    return { ok: true, results: results };
  }

  /**
   * Fetch pending (ungraded) bridged Google Forms in the background by parsing
   * `FB_PUBLIC_LOAD_DATA_` from their `viewform` HTML.
   */
  async function autoFetchLinkedGoogleForms(courseId) {
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    if (courseId) {
      await reconcileCourseArchive(courseId, archiveFolder);
    } else {
      const allCourses = await idbGetAll(STORE_COURSES);
      for (const rec of allCourses) {
        if (rec && rec.id) await reconcileCourseArchive(rec.id, archiveFolder);
      }
    }

    const registry = await Spec.getLinkRegistry();
    // Deduplicate alias entries pointing to the same course+lesson+quizFile
    const seen = new Set();
    const entries = Object.values(registry).filter((e) => {
      if (!e || (courseId && e.courseId !== courseId) || e.graded) return false;
      const k = e.courseId + '/' + e.moduleId + '/' + (e.quizFile || e.lessonId);
      if (seen.has(k)) return false;
      seen.add(k);
      return true;
    });
    return autoFetchSpecificFormEntries(entries);
  }

  /**
   * Allocate a collision-free nested quiz folder (`quiz_01/quiz.json`, `quiz_02/quiz.json`, ...)
   * inside a specific lesson so multiple forms from the same lesson (e.g., lesson quiz + feedback form)
   * never overwrite each other. Reuses the existing slot if this `formId` is already bound there.
   */
  async function allocateQuizSlotForLesson(registry, lessonCtx, formId) {
    const hasRealFormId = Boolean(formId && formId !== 'unknown_form');

    // 1. Reuse existing nested slot if this exact formId is already registered for this lesson
    const existingForForm = hasRealFormId && registry[formId];
    if (
      existingForForm &&
      existingForForm.courseId === lessonCtx.courseId &&
      existingForForm.moduleId === lessonCtx.moduleId &&
      existingForForm.lessonId === lessonCtx.lessonId &&
      existingForForm.quizFile &&
      /^quiz_[a-z0-9_-]+\/quiz\.json$/i.test(String(existingForForm.quizFile))
    ) {
      return existingForForm.quizFile;
    }

    const usedSlots = new Set();
    // Track unclaimed pending `forms.gle` short-link slots (e.g. `quiz_01/quiz.json`) on this
    // lesson: if the short link wasn't resolved during lesson scan, opening it manually should
    // CLAIM `quiz_01/quiz.json` instead of leaving `quiz_01` pending and spawning `quiz_02`!
    const pendingShortSlots = [];
    const archivedSlots = new Set();

    Object.values(registry || {}).forEach((e) => {
      if (
        e &&
        e.courseId === lessonCtx.courseId &&
        e.moduleId === lessonCtx.moduleId &&
        e.lessonId === lessonCtx.lessonId &&
        e.quizFile
      ) {
        if (hasRealFormId && e.externalUrl && e.externalUrl.includes(formId)) {
          // Same form found under an alias key (e.g. short link) -> reuse its slot!
          usedSlots.matchedExisting = e.quizFile;
        }
        usedSlots.add(e.quizFile);
        if (e.status === 'archived') {
          archivedSlots.add(e.quizFile);
        } else if (
          /^quiz_\d+\/quiz\.json$/i.test(e.quizFile) &&
          ((e.formId && String(e.formId).startsWith('short_')) ||
            (e.externalUrl && /forms\.gle\//i.test(e.externalUrl)))
        ) {
          pendingShortSlots.push(e.quizFile);
        }
      }
    });
    if (usedSlots.matchedExisting) return usedSlots.matchedExisting;

    // 2. Also inspect the archived course manifest's assets for this lesson
    const rec = await idbGet(STORE_COURSES, lessonCtx.courseId);
    if (rec && rec.manifest) {
      const mod = (rec.manifest.modules || []).find((m) => m.id === lessonCtx.moduleId);
      const lesson = mod ? (mod.lessons || []).find((l) => l.id === lessonCtx.lessonId) : null;
      if (lesson) {
        for (const a of (lesson.assets || [])) {
          if (a && a.type === 'quiz' && a.file && /^quiz_[a-z0-9_-]+\/quiz\.json$/i.test(String(a.file))) {
            if (hasRealFormId && a.externalUrl && a.externalUrl.includes(formId)) {
              return a.file;
            }
            usedSlots.add(a.file);
            if (a.status === 'archived') {
              archivedSlots.add(a.file);
            } else if (
              /^quiz_\d+\/quiz\.json$/i.test(a.file) &&
              a.externalUrl &&
              /forms\.gle\//i.test(a.externalUrl)
            ) {
              pendingShortSlots.push(a.file);
            }
          }
        }
      }
    }

    // 3. If this lesson has an unclaimed pending `forms.gle` slot (e.g. `quiz_01/quiz.json`),
    // claim it now so the manually opened form fills `quiz_01` instead of creating `quiz_02`!
    const claimableShortSlot = pendingShortSlots.find((slot) => !archivedSlots.has(slot));
    if (claimableShortSlot) {
      return claimableShortSlot;
    }

    for (let idx = 1; idx <= 99; idx++) {
      const candidate = 'quiz_' + Spec.padIndex(idx, 2) + '/quiz.json';
      if (!usedSlots.has(candidate)) return candidate;
    }
    return 'quiz_' + Date.now() + '/quiz.json';
  }

  /**
   * Bind a Google Form to the EXACT lesson the learner just came from — NEVER guessing by
   * matching form title to lesson title!
   *
   * Resolution priority:
   *   1. This exact tab's existing binding (`tabLessonBindings`, preserves link across viewform -> formResponse)
   *   2. Opener Google Forms tab's binding (`tabLessonBindings.get(openerTabId)`) — when "View score"
   *      opens in a new tab from `formResponse`, inherit the EXACT SAME quiz folder so it overwrites!
   *   3. Opener course tab's live lesson (`activeLessonByTab.get(openerTabId)`)
   *      — works even when Thinkific adds `rel="noopener noreferrer"` and strips `document.referrer`!
   *   4. Same-tab navigation (`activeLessonByTab.get(senderTabId)`)
   *   5. Existing `linkRegistry[formId]` or exact URL match
   *   6. `document.referrer` URL match against archived course lessons
   */
  async function resolveLinkForForm(msg, sender) {
    const { formId, url, referrer } = msg || {};
    const hasRealFormId = Boolean(formId && formId !== 'unknown_form');
    const senderTab = sender && sender.tab ? sender.tab : null;
    const senderTabId = senderTab ? senderTab.id : null;
    const openerTabId = senderTab && typeof senderTab.openerTabId === 'number' ? senderTab.openerTabId : null;
    const registry = await Spec.getLinkRegistry();

    // Helper: persist a confirmed lesson context for this formId + tabId
    const bindToLessonContext = async (lessonCtx, discoveredVia, forcedQuizFile) => {
      const quizFile = forcedQuizFile || (await allocateQuizSlotForLesson(registry, lessonCtx, formId));
      const prev = hasRealFormId ? registry[formId] : null;
      const boundEntry = Object.assign({}, prev || {}, {
        formId: formId,
        courseId: lessonCtx.courseId,
        courseTitle: lessonCtx.courseTitle,
        moduleId: lessonCtx.moduleId,
        moduleTitle: lessonCtx.moduleTitle,
        lessonId: lessonCtx.lessonId,
        lessonTitle: lessonCtx.lessonTitle,
        quizFile: quizFile,
        externalUrl: url || (prev && prev.externalUrl) || '',
        status: (prev && prev.status === 'archived') ? 'archived' : 'pending',
        graded: Boolean(prev && prev.graded),
        discoveredVia: discoveredVia,
        updatedAt: new Date().toISOString()
      });
      if (hasRealFormId) {
        registry[formId] = boundEntry;
        await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);
      }
      if (senderTabId != null) {
        tabLessonBindings.set(senderTabId, boundEntry);
      }
      return { ok: true, linkEntry: boundEntry };
    };

    // Priority 1: Already bound on this exact Google Forms tab (e.g. moved from viewform -> formResponse)
    if (senderTabId != null && tabLessonBindings.has(senderTabId)) {
      const existingTabBinding = tabLessonBindings.get(senderTabId);
      if (!hasRealFormId || !existingTabBinding.formId || existingTabBinding.formId === formId) {
        return { ok: true, linkEntry: existingTabBinding };
      }
    }

    // Priority 2: Opened in a new tab FROM another Google Forms tab (e.g. clicking "View score"!)
    // Always inherit the exact same lesson AND exact same quiz folder (`quizFile`) so viewscore overwrites!
    if (openerTabId != null && tabLessonBindings.has(openerTabId)) {
      const openerBinding = tabLessonBindings.get(openerTabId);
      const sameForm = !hasRealFormId || !openerBinding.formId || openerBinding.formId === formId;
      if (sameForm) {
        return bindToLessonContext(openerBinding, 'opener-form-tab', openerBinding.quizFile);
      }
    }

    // Priority 3: Learner clicked a link in a course tab that opened this new tab (`openerTabId`)
    if (openerTabId != null && activeLessonByTab.has(openerTabId)) {
      return bindToLessonContext(activeLessonByTab.get(openerTabId), 'opener-tab');
    }

    // Priority 4: Learner navigated in the SAME tab from a course lesson straight to this form
    if (senderTabId != null && activeLessonByTab.has(senderTabId)) {
      const sameTabLesson = activeLessonByTab.get(senderTabId);
      activeLessonByTab.delete(senderTabId);
      return bindToLessonContext(sameTabLesson, 'same-tab-navigation');
    }

    // Priority 5: Known formId / externalUrl in linkRegistry
    if (hasRealFormId && registry[formId]) {
      if (senderTabId != null) tabLessonBindings.set(senderTabId, registry[formId]);
      return { ok: true, linkEntry: registry[formId] };
    }
    if (url || hasRealFormId) {
      const match = Object.values(registry).find(
        (e) => e && ((hasRealFormId && e.externalUrl && e.externalUrl.includes(formId)) || (url && e.externalUrl === url))
      );
      if (match) {
        if (hasRealFormId) {
          registry[formId] = Object.assign({}, match, { formId: formId });
          await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);
        }
        if (senderTabId != null) tabLessonBindings.set(senderTabId, match);
        return { ok: true, linkEntry: match };
      }
    }

    // Priority 5: `document.referrer` fallback (when referrer wasn't stripped by `noreferrer`)
    if (referrer && /^https?:\/\//i.test(referrer)) {
      const normRef = referrer.split('?')[0].replace(/\/+$/, '');
      const refLessonIdMatch = normRef.match(/\/lessons\/(\d+)/);
      const courses = await idbGetAll(STORE_COURSES);
      for (const rec of courses) {
        const manifest = rec && rec.manifest;
        if (!manifest) continue;
        for (const mod of (manifest.modules || [])) {
          for (const lesson of (mod.lessons || [])) {
            const normLesson = String(lesson.sourceUrl || '').split('?')[0].replace(/\/+$/, '');
            const exactMatch = normLesson && normLesson === normRef;
            const idMatch = refLessonIdMatch && normLesson.match(/\/(?:lessons|quizzes|pdfs|downloads|audios|videos|presentations|surveys|multimedia|assignments|texts|html_items|discussions|exams)\/(\d+)/i)?.[1] === refLessonIdMatch[1];
            if (exactMatch || idMatch) {
              return bindToLessonContext(
                {
                  courseId: manifest.id,
                  courseTitle: manifest.title,
                  moduleId: mod.id,
                  moduleTitle: mod.title,
                  lessonId: lesson.id,
                  lessonTitle: lesson.title,
                  lessonUrl: lesson.sourceUrl
                },
                'referrer'
              );
            }
          }
        }
      }
    }

    return { ok: true, linkEntry: null };
  }

  /**
   * Save a standalone (unlinked) Google Form quiz in its own nested folder inside
   * the user's Anamnesis archive (`Downloads/<archiveFolder>/quizzes/<Quiz_Title>/quiz.{html,json}`)
   * instead of dropping loose files in the root Downloads directory.
   */
  async function saveStandaloneQuiz(msg) {
    const { payload, format } = msg || {};
    if (!payload) return { ok: false, error: 'Missing quiz payload' };

    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const quizDirName = Spec.safeFileSegment(payload.meta && payload.meta.title, 'Offline_Quiz');
    const dir = archiveFolder + '/quizzes/' + quizDirName;

    if (format === 'json' || format === 'both') {
      const jsonBlob = new Blob([JSON.stringify(payload, null, 2)], { type: 'application/json;charset=utf-8' });
      await triggerBrowserDownload(jsonBlob, dir + '/quiz.json');
      if (format !== 'json') await new Promise((r) => setTimeout(r, 80));
    }
    if (format !== 'json') {
      const htmlBlob = new Blob([Exporter.buildStandaloneQuizHTML(payload)], { type: 'text/html;charset=utf-8' });
      await triggerBrowserDownload(htmlBlob, dir + '/quiz.html');
    }

    return { ok: true, path: dir, diskPath: dir + '/quiz.html' };
  }

  // ===========================================================================
  // 4. Wistia Media Resolution & Direct MP4 / ZIP Downloads
  // ===========================================================================

  async function blobToDataUrl(blob) {
    const buf = await blob.arrayBuffer();
    const bytes = new Uint8Array(buf);
    const chunkSize = 0x8000;
    const chunks = [];
    for (let i = 0; i < bytes.length; i += chunkSize) {
      chunks.push(String.fromCharCode.apply(null, bytes.subarray(i, i + chunkSize)));
    }
    const mime = (blob && blob.type) || 'application/octet-stream';
    return 'data:' + mime + ';base64,' + btoa(chunks.join(''));
  }

  function downloadWithOptions(ext, opts) {
    if (Spec && Spec.isBrowserPromiseApi) {
      return ext.downloads.download(opts);
    }
    return new Promise((resolve, reject) => {
      try {
        const maybePromise = ext.downloads.download(opts, (downloadId) => {
          if (ext.runtime && ext.runtime.lastError) {
            reject(new Error(ext.runtime.lastError.message));
          } else {
            resolve(downloadId);
          }
        });
        if (maybePromise && typeof maybePromise.then === 'function') {
          maybePromise.then(resolve, reject);
        }
      } catch (err) {
        reject(err);
      }
    });
  }

  const pendingBlobObjectUrls = new Map(); // downloadId -> blob object URL

  function revokePendingBlobUrl(downloadId) {
    const objUrl = pendingBlobObjectUrls.get(downloadId);
    if (!objUrl) return;
    pendingBlobObjectUrls.delete(downloadId);
    try {
      URL.revokeObjectURL(objUrl);
    } catch (_) {}
  }

  async function triggerBrowserDownload(blob, filename) {
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.download) {
      throw new Error('Downloads API unavailable');
    }
    const hasObjectUrl = typeof URL !== 'undefined' && typeof URL.createObjectURL === 'function';
    if (hasObjectUrl) {
      const url = URL.createObjectURL(blob);
      try {
        const downloadId = await downloadWithOptions(ext, {
          url: url,
          filename: filename,
          conflictAction: 'overwrite',
          saveAs: false
        });
        pendingBlobObjectUrls.set(downloadId, url);
        // 10-minute safety fallback in case Firefox never fires onChanged for a completed blob write
        setTimeout(() => revokePendingBlobUrl(downloadId), 10 * 60 * 1000);
        return downloadId;
      } catch (err) {
        URL.revokeObjectURL(url);
        throw err;
      }
    }
    // Chromium MV3 Service Workers do not expose URL.createObjectURL(); use a base64 data URL.
    const dataUrl = await blobToDataUrl(blob);
    return downloadWithOptions(ext, {
      url: dataUrl,
      filename: filename,
      conflictAction: 'overwrite',
      saveAs: false
    });
  }

  /**
   * Resolve a Wistia video or audio ID (e.g. "1l9ggtdkvc") via Wistia's public embed JSON
   * into the best playable non-DRM MP4 or audio URL and WebVTT caption tracks.
   *
   * Note: Wistia serves media streams with `.bin` URLs — saving them with a `.mp4` / `.mp3`
   * filename produces a standard playable file.
   */
  async function resolveWistiaMedia(wistiaId) {
    if (!wistiaId || !/^[a-zA-Z0-9]{6,20}$/.test(wistiaId)) {
      return { ok: false, error: 'Invalid Wistia ID' };
    }
    try {
      const resp = await fetch('https://fast.wistia.com/embed/medias/' + encodeURIComponent(wistiaId) + '.json');
      if (!resp.ok) return { ok: false, error: 'Wistia metadata HTTP ' + resp.status };
      const data = await resp.json();
      const media = (data && data.media) || {};
      const mediaIsAudio = String(media.type || '').toLowerCase() === 'audio';
      const assets = Array.isArray(media.assets) ? media.assets : [];

      const audioExts = new Set(['mp3', 'm4a', 'wav', 'ogg', 'oga', 'flac', 'aac', 'opus', 'weba']);
      const isThumbOrHls = (a) => {
        const type = String(a.type || '').toLowerCase();
        return (
          type.includes('m3u8') ||
          String(a.url || '').includes('.m3u8') ||
          type.includes('still') ||
          type.includes('storyboard') ||
          type.includes('thumb')
        );
      };

      const audioCandidates = assets.filter((a) => {
        if (!a || !a.url || isThumbOrHls(a)) return false;
        const type = String(a.type || '').toLowerCase();
        const ext = String(a.ext || '').toLowerCase();
        const cType = String(a.contentType || a.content_type || '').toLowerCase();
        return (
          type.includes('audio') ||
          audioExts.has(ext) ||
          cType.startsWith('audio/') ||
          (type === 'original' && (mediaIsAudio || !(Number(a.height || 0) > 0)))
        );
      });

      const videoCandidates = mediaIsAudio
        ? []
        : assets.filter((a) => {
            if (!a || !a.url || isThumbOrHls(a)) return false;
            const type = String(a.type || '').toLowerCase();
            const ext = String(a.ext || '').toLowerCase();
            const container = String(a.container || '').toLowerCase();
            if (type.includes('audio') || audioExts.has(ext)) return false;
            return (
              type.includes('mp4') ||
              ext === 'mp4' ||
              ext === 'm4v' ||
              container === 'mp4' ||
              (type === 'original' && Number(a.height || 0) > 0)
            );
          });

      // Prefer explicit MP4 encodings first, then highest vertical resolution
      videoCandidates.sort((a, b) => {
        const aIsMp4 = String(a.type || '').includes('mp4') ? 1 : 0;
        const bIsMp4 = String(b.type || '').includes('mp4') ? 1 : 0;
        if (aIsMp4 !== bIsMp4) return bIsMp4 - aIsMp4;
        return (b.height || 0) - (a.height || 0);
      });

      // Prefer explicit MP3/M4A audio encodings first, then highest bitrate/size
      audioCandidates.sort((a, b) => {
        const aPref = ['mp3', 'm4a'].includes(String(a.ext || '').toLowerCase()) ? 1 : 0;
        const bPref = ['mp3', 'm4a'].includes(String(b.ext || '').toLowerCase()) ? 1 : 0;
        if (aPref !== bPref) return bPref - aPref;
        return (b.size || 0) - (a.size || 0);
      });

      const best = videoCandidates[0] || null;
      const bestAudio = (videoCandidates.length === 0 || mediaIsAudio) ? (audioCandidates[0] || null) : null;
      const inferWistiaAudioExt = (a) => {
        if (!a) return 'mp3';
        const ext = String(a.ext || '').toLowerCase();
        if (audioExts.has(ext)) return ext;
        const cType = String(a.contentType || a.content_type || '').toLowerCase();
        if (cType.includes('mp4') || cType.includes('m4a') || cType.includes('aac')) return 'm4a';
        if (cType.includes('ogg')) return 'ogg';
        if (cType.includes('wav')) return 'wav';
        if (cType.includes('flac')) return 'flac';
        return 'mp3';
      };
      const captions = [];

      const rawCaptions = Array.isArray(media.captions) ? media.captions : [];
      const captionLangs = rawCaptions.length > 0
        ? rawCaptions.map((c) => c.language || 'eng')
        : ['eng'];

      for (const lang of [...new Set(captionLangs)].slice(0, 3)) {
        try {
          const capUrl =
            'https://fast.wistia.net/embed/captions/' +
            encodeURIComponent(wistiaId) +
            '.vtt?language=' +
            encodeURIComponent(lang);
          const capResp = await fetch(capUrl);
          if (capResp.ok) {
            const capBuf = await capResp.arrayBuffer();
            let vtt = '';
            try {
              vtt = new TextDecoder('utf-8', { fatal: true }).decode(capBuf);
            } catch (_) {
              vtt = new TextDecoder('windows-1252').decode(capBuf);
            }
            if (vtt && vtt.trim().startsWith('WEBVTT')) {
              captions.push({ lang: lang, url: capUrl, vtt: vtt });
            }
          }
        } catch (_) {
          // Caption fetch is optional
        }
      }

      if (bestAudio) {
        return {
          ok: true,
          wistiaId: wistiaId,
          name: media.name || '',
          isAudio: true,
          audioUrl: bestAudio.url,
          audioExt: inferWistiaAudioExt(bestAudio),
          mp4Url: null,
          size: bestAudio.size || null,
          label: media.name || 'Wistia Audio',
          captions: captions
        };
      }

      return {
        ok: true,
        wistiaId: wistiaId,
        name: media.name || '',
        isAudio: false,
        mp4Url: best ? best.url : null,
        width: best ? best.width : null,
        height: best ? best.height : null,
        size: best ? best.size : null,
        label: best ? ('Wistia MP4 ' + (best.height ? best.height + 'p' : '')) : '',
        captions: captions
      };
    } catch (err) {
      return { ok: false, error: err ? err.message : String(err) };
    }
  }

  /** Queue a direct URL download into the user's Downloads folder under a relative path. */
  async function downloadDirectUrl(url, filename) {
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.download) {
      throw new Error('Downloads API unavailable');
    }
    const cleanFilename = String(filename || 'video.mp4')
      .replace(/^\/+/, '')
      .replace(/[<>:"|?*\x00-\x1f]/g, '_');
    return downloadWithOptions(ext, {
      url: url,
      filename: cleanFilename,
      conflictAction: 'overwrite',
      saveAs: false
    });
  }

  /** Queue non-DRM MP4 downloads via our bounded-concurrency queue + broken-file cleanup. */
  const videoDownloadQueue = [];
  const activeVideoDownloads = new Map(); // downloadId -> queueItem
  const activeAssetDownloads = new Map(); // downloadId -> { archiveFolder, courseId, path, url, kind, attempt }
  let videoQueueCancelled = false;
  let videoQueuePumping = false;
  let videoQueueStats = { total: 0, completed: 0, failed: 0 };

  function syncVideoQueueJobUi() {
    if (!activeDownloadJob || !activeDownloadJob.active) return;
    const total = Math.max(1, videoQueueStats.total);
    const done = videoQueueStats.completed + videoQueueStats.failed;
    const pct = Math.max(5, Math.min(99, Math.round((done / total) * 100)));
    updateDownloadJob({
      current: done,
      total: total,
      percent: pct,
      waitingForVideos: true,
      statusText:
        'Downloading videos (' + done + '/' + total + ' done, ' +
        activeVideoDownloads.size + ' active, max ' + VIDEO_MAX_CONCURRENT + ')...'
    });
  }

  function finishPendingVideoJobIfDrained() {
    if (videoQueuePumping || videoDownloadQueue.length > 0 || activeVideoDownloads.size > 0) return;
    if (activeDownloadJob && activeDownloadJob.active && activeDownloadJob.waitingForVideos) {
      const baseText = activeDownloadJob.pendingVideoBaseResult
        ? activeDownloadJob.pendingVideoBaseResult + ' '
        : '';
      const summary =
        baseText +
        'Videos complete: ' + videoQueueStats.completed + '/' + videoQueueStats.total + ' saved' +
        (videoQueueStats.failed ? ' (' + videoQueueStats.failed + ' failed after retries).' : '.');
      finishDownloadJob(summary, false);
    }
    videoQueueStats = { total: 0, completed: 0, failed: 0 };
  }

  function enqueueVideoDownloads(items) {
    if (!Array.isArray(items) || items.length === 0) return 0;
    videoQueueCancelled = false;
    if (videoDownloadQueue.length === 0 && activeVideoDownloads.size === 0) {
      videoQueueStats = { total: 0, completed: 0, failed: 0 };
    }
    const pendingPaths = new Set(videoDownloadQueue.map((x) => x.courseId + '/' + x.path));
    for (const activeItem of activeVideoDownloads.values()) {
      pendingPaths.add(activeItem.courseId + '/' + activeItem.path);
    }
    let added = 0;
    for (const raw of items) {
      if (!raw || !raw.path || (!raw.url && !raw.wistiaId)) continue;
      const key = raw.courseId + '/' + raw.path;
      if (pendingPaths.has(key)) continue;
      pendingPaths.add(key);
      videoDownloadQueue.push(Object.assign({ attempt: 0, needsResolve: false }, raw));
      videoQueueStats.total++;
      added++;
    }
    if (added > 0) {
      syncVideoQueueJobUi();
      pumpVideoDownloadQueue().catch(() => {});
    }
    return added;
  }

  async function pumpVideoDownloadQueue() {
    if (videoQueuePumping) return;
    videoQueuePumping = true;
    try {
      while (
        !videoQueueCancelled &&
        activeVideoDownloads.size < VIDEO_MAX_CONCURRENT &&
        videoDownloadQueue.length > 0
      ) {
        const item = videoDownloadQueue.shift();
        if (!item) continue;

        try {
          await cleanupDownloadEntriesForPath(item.archiveFolder, item.courseId, item.path);

          let targetUrl = item.url;
          if ((item.needsResolve || !targetUrl) && item.wistiaId) {
            const resolved = await resolveWistiaMedia(item.wistiaId);
            if (resolved && resolved.ok && resolved.mp4Url) {
              targetUrl = resolved.mp4Url;
              item.url = targetUrl;
            }
          }

          if (!targetUrl) {
            videoQueueStats.failed++;
            continue;
          }

          const downloadId = await downloadDirectUrlToArchiveDisk(
            item.archiveFolder,
            item.courseId,
            item.path,
            targetUrl
          );
          if (videoQueueCancelled) {
            await cleanupDownloadIds([downloadId]);
            continue;
          }
          item.downloadId = downloadId;
          activeVideoDownloads.set(downloadId, item);
          syncVideoQueueJobUi();
          await new Promise((r) => setTimeout(r, 150));
        } catch (_) {
          if (!videoQueueCancelled && item.attempt < VIDEO_MAX_RETRIES) {
            item.attempt++;
            item.needsResolve = Boolean(item.wistiaId);
            setTimeout(() => {
              if (!videoQueueCancelled) {
                videoDownloadQueue.push(item);
                pumpVideoDownloadQueue().catch(() => {});
              }
            }, 1500 * item.attempt);
          } else {
            videoQueueStats.failed++;
          }
        }
      }
    } finally {
      videoQueuePumping = false;
      finishPendingVideoJobIfDrained();
    }
  }

  async function cancelVideoDownloadQueue() {
    videoQueueCancelled = true;
    videoDownloadQueue.length = 0;
    const ext = Spec.extApi;
    const activeIds = Array.from(activeVideoDownloads.keys());
    activeVideoDownloads.clear();
    for (const id of activeIds) {
      if (ext && ext.downloads && ext.downloads.cancel) {
        await ext.downloads.cancel(id).catch(() => {});
      }
      await cleanupDownloadIds([id]);
    }
    videoQueueStats = { total: 0, completed: 0, failed: 0 };
  }

  function audioExtFromMime(rawMime) {
    const m = String(rawMime || '').toLowerCase();
    if (m.includes('audio/mpeg') || m.includes('audio/mp3')) return 'mp3';
    if (m.includes('audio/mp4') || m.includes('audio/x-m4a') || m.includes('audio/m4a') || m.includes('audio/aac')) return 'm4a';
    if (m.includes('audio/wav') || m.includes('audio/x-wav') || m.includes('audio/wave')) return 'wav';
    if (m.includes('audio/opus')) return 'opus';
    if (m.includes('audio/ogg') || m.includes('audio/vorbis')) return 'ogg';
    if (m.includes('audio/flac') || m.includes('audio/x-flac')) return 'flac';
    if (m.includes('audio/webm')) return 'weba';
    return '';
  }

  async function healMisnamedPdfAudioOnDisk(item, info, oldDownloadId) {
    const newExt = audioExtFromMime(info && info.mime);
    if (!newExt || !item || !item.path || !item.url) return;
    const newPath = item.path.replace(/\.pdf$/i, '.' + newExt);
    if (newPath === item.path) return;
    try {
      const replacementId = await downloadDirectUrlToArchiveDisk(item.archiveFolder, item.courseId, newPath, item.url);
      if (replacementId != null) {
        activeAssetDownloads.set(replacementId, Object.assign({}, item, { path: newPath, kind: 'audio', attempt: 1 }));
      }
      await cleanupDownloadIds([oldDownloadId]);
      // Update STORE_COURSES + course.json so Desktop & future scans know this is audio!
      const record = await idbGet(STORE_COURSES, item.courseId);
      if (record && record.manifest && Array.isArray(record.manifest.modules)) {
        const parts = newPath.split('/');
        if (parts.length >= 3) {
          const modId = parts[0];
          const lessonId = parts[1];
          const oldFileRel = item.path.slice(modId.length + lessonId.length + 2);
          const newFileRel = parts.slice(2).join('/');
          const mod = record.manifest.modules.find((m) => m.id === modId);
          const lesson = mod ? (mod.lessons || []).find((l) => l.id === lessonId) : null;
          if (lesson && Array.isArray(lesson.assets)) {
            let changed = false;
            for (const a of lesson.assets) {
              if (a && a.file === oldFileRel) {
                a.type = 'audio';
                a.file = newFileRel;
                a.status = 'archived';
                changed = true;
              }
            }
            if (changed) {
              await idbPut(STORE_COURSES, record);
              await writeFileToArchiveDisk(
                item.archiveFolder,
                item.courseId,
                'course.json',
                JSON.stringify(record.manifest, null, 2),
                'application/json;charset=utf-8'
              ).catch(() => {});
            }
          }
        }
      }
    } catch (_) {}
  }

  async function markVideoDrmOnlyIfEncryptedStreams(courseId, relVideoPath) {
    try {
      const record = await idbGet(STORE_COURSES, courseId);
      if (!record || !record.manifest) return;
      const parts = String(relVideoPath || '').split('/');
      if (parts.length < 3) return;
      const modId = parts[0];
      const lessonId = parts[1];
      const key = modId + '/' + lessonId;
      const streams = (record.streamsByLesson && record.streamsByLesson[key]) || [];
      const hasOnlyEncryptedStreams =
        streams.length > 0 &&
        !streams.some((s) => s && s.kind === 'mp4') &&
        streams.some(
          (s) =>
            s &&
            (s.drmProtected ||
              /\.mpd(\?|$|#)/i.test(String(s.url || '')) ||
              /(?:\bwidevine\b|\bfairplay\b|\bplayready\b|\bvdocipher\b|\binkrypt\b|[/_.-](?:drm|cenc)(?:[/_.-]|$))/i.test(
                String(s.url || '').split('?')[0]
              ))
        );
      if (!hasOnlyEncryptedStreams) return;
      const mod = (record.manifest.modules || []).find((m) => m.id === modId);
      const lesson = mod ? (mod.lessons || []).find((l) => l.id === lessonId) : null;
      const videoAsset = lesson ? (lesson.assets || []).find((a) => a && a.type === 'video') : null;
      if (videoAsset) {
        videoAsset.status = 'drm-protected';
        await idbPut(STORE_COURSES, record);
      }
    } catch (_) {}
  }

  if (Spec && Spec.extApi && Spec.extApi.downloads && Spec.extApi.downloads.onChanged) {
    Spec.extApi.downloads.onChanged.addListener((delta) => {
      if (!delta || delta.id == null) return;
      if (delta.state && (delta.state.current === 'complete' || delta.state.current === 'interrupted')) {
        revokePendingBlobUrl(delta.id);
      }
      if (activeAssetDownloads.has(delta.id)) {
        const assetItem = activeAssetDownloads.get(delta.id);
        const nextState = delta.state && delta.state.current;
        if (nextState === 'complete') {
          activeAssetDownloads.delete(delta.id);
          (async () => {
            try {
              const found = await Spec.extApi.downloads.search({ id: delta.id });
              const info = found && found[0];
              if (
                assetItem.kind === 'pdf' &&
                /\.pdf$/i.test(assetItem.path || '') &&
                info &&
                /^audio\//i.test(info.mime || '')
              ) {
                await healMisnamedPdfAudioOnDisk(assetItem, info, delta.id);
                return;
              }
            } catch (_) {}
            scheduleDesktopInboxRelay();
          })().catch(() => {});
        } else if (nextState === 'interrupted') {
          activeAssetDownloads.delete(delta.id);
          (async () => {
            await cleanupDownloadIds([delta.id]);
            if (assetItem.attempt < 1 && assetItem.url) {
              setTimeout(() => {
                downloadDirectUrlToArchiveDisk(
                  assetItem.archiveFolder,
                  assetItem.courseId,
                  assetItem.path,
                  assetItem.url
                )
                  .then((retryId) => {
                    if (retryId != null) {
                      activeAssetDownloads.set(retryId, Object.assign({}, assetItem, { attempt: assetItem.attempt + 1 }));
                    }
                  })
                  .catch(() => {});
              }, 1000);
            }
          })().catch(() => {});
        }
        return;
      }
      if (!activeVideoDownloads.has(delta.id)) return;
      const item = activeVideoDownloads.get(delta.id);
      if (!delta.state || !delta.state.current) return;
      const nextState = delta.state.current;

      if (nextState === 'complete') {
        activeVideoDownloads.delete(delta.id);
        (async () => {
          let isValidVideo = true;
          try {
            const found = await Spec.extApi.downloads.search({ id: delta.id });
            const info = found && found[0];
            if (info && Number(info.fileSize || info.bytesReceived || 0) < MIN_VALID_VIDEO_BYTES) {
              isValidVideo = false;
            }
          } catch (_) {}

          if (isValidVideo) {
            videoQueueStats.completed++;
            syncVideoQueueJobUi();
            scheduleDesktopInboxRelay();
            pumpVideoDownloadQueue().catch(() => {});
            return;
          }

          await cleanupDownloadIds([delta.id]);
          if (!videoQueueCancelled && item.attempt < VIDEO_MAX_RETRIES) {
            item.attempt++;
            item.needsResolve = Boolean(item.wistiaId);
            setTimeout(() => {
              if (!videoQueueCancelled) {
                videoDownloadQueue.push(item);
                pumpVideoDownloadQueue().catch(() => {});
              }
            }, 1500 * item.attempt);
          } else {
            videoQueueStats.failed++;
            await markVideoDrmOnlyIfEncryptedStreams(item.courseId, item.path);
            syncVideoQueueJobUi();
            pumpVideoDownloadQueue().catch(() => {});
          }
        })().catch(() => {});
      } else if (nextState === 'interrupted') {
        activeVideoDownloads.delete(delta.id);
        (async () => {
          await cleanupDownloadIds([delta.id]);
          if (!videoQueueCancelled && item.attempt < VIDEO_MAX_RETRIES) {
            item.attempt++;
            item.needsResolve = Boolean(item.wistiaId);
            setTimeout(() => {
              if (!videoQueueCancelled) {
                videoDownloadQueue.push(item);
                pumpVideoDownloadQueue().catch(() => {});
              }
            }, 1500 * item.attempt);
          } else {
            videoQueueStats.failed++;
            await markVideoDrmOnlyIfEncryptedStreams(item.courseId, item.path);
            syncVideoQueueJobUi();
            pumpVideoDownloadQueue().catch(() => {});
          }
        })().catch(() => {});
      }
    });
  }

  /** Repair broken/missing non-DRM MP4 downloads for an archived course (cleans .part & stubs first!). */
  async function downloadCourseVideos(courseId) {
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const preflight = await reconcileCourseArchive(courseId, archiveFolder);
    const record = preflight.record;
    if (!record || !record.manifest) {
      return { ok: false, error: 'Course not found' };
    }

    // Clean up any leftover `.part`, interrupted, or 0-byte downloads first
    const cleanedBroken =
      (await cleanupDownloadIds(preflight.interruptedDownloadIds || [])) +
      (await cleanupDownloadIds(preflight.corruptDownloadIds || []));

    let skippedDrm = 0;
    let skippedNoMp4 = 0;
    let skippedValid = 0;
    const itemsToQueue = [];

    let pdfsRepaired = 0;
    for (const mod of (record.manifest.modules || [])) {
      for (const lesson of (mod.lessons || [])) {
        const key = mod.id + '/' + lesson.id;
        // Backfill any missing archived PDF or audio assets that carry an `externalUrl`
        for (const a of (lesson.assets || [])) {
          if (!a || (a.type !== 'pdf' && a.type !== 'audio') || !a.file || !a.externalUrl) continue;
          const relAssetPath = key + '/' + String(a.file).replace(/^\.\//, '');
          if (preflight.verifyDisk && preflight.diskPaths.has(relAssetPath)) continue;
          try {
            const downloadId = await downloadDirectUrlToArchiveDisk(archiveFolder, record.manifest.id, relAssetPath, a.externalUrl);
            if (downloadId != null) {
              activeAssetDownloads.set(downloadId, {
                archiveFolder: archiveFolder,
                courseId: record.manifest.id,
                path: relAssetPath,
                url: a.externalUrl,
                kind: a.type,
                attempt: 0
              });
            }
            pdfsRepaired++;
            await new Promise((r) => setTimeout(r, 80));
          } catch (_) {}
        }
        const streams = (record.streamsByLesson && record.streamsByLesson[key]) || [];
        // Also repair missing audio streams recorded in `streamsByLesson` when no on-disk audio exists yet
        const hasAudioOnDisk = preflight.verifyDisk && Array.from(preflight.diskPaths).some(
          (p) => p.startsWith(key + '/') && /\.(mp3|m4a|wav|ogg|oga|flac|opus|aac|weba)$/i.test(p)
        );
        if (!hasAudioOnDisk) {
          let repairAudioIdx = 0;
          for (const st of streams) {
            if (!st || st.kind !== 'audio' || st.drmProtected || !st.url) continue;
            repairAudioIdx++;
            const extMatch = (st.ext && String(st.ext).toLowerCase()) || ((String(st.url).match(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(\?|$|#)/i) || [])[1] || 'mp3').toLowerCase();
            const relAudioPath = key + '/assets/' + Spec.safeFileSegment(String(st.label || '').replace(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i, ''), 'audio_' + Spec.padIndex(repairAudioIdx, 2)) + '.' + extMatch;
            if (preflight.verifyDisk && preflight.diskPaths.has(relAudioPath)) continue;
            try {
              const downloadId = await downloadDirectUrlToArchiveDisk(archiveFolder, record.manifest.id, relAudioPath, st.url);
              if (downloadId != null) {
                activeAssetDownloads.set(downloadId, {
                  archiveFolder: archiveFolder,
                  courseId: record.manifest.id,
                  path: relAudioPath,
                  url: st.url,
                  kind: 'audio',
                  attempt: 0
                });
              }
              pdfsRepaired++;
              await new Promise((r) => setTimeout(r, 80));
            } catch (_) {}
          }
        }
        const relVideoPath = key + '/video.mp4';
        const videoAsset = (lesson.assets || []).find((a) => a.type === 'video');

        // Skip only if a VALID (>= 100 KB) video file already exists on disk!
        if (preflight.verifyDisk && preflight.diskPaths.has(relVideoPath)) {
          skippedValid++;
          continue;
        }

        // Always try resolving a playable MP4 FIRST before checking DRM status!
        const wistiaStream =
          streams.find((s) => s.wistiaId) ||
          ((videoAsset && Array.isArray(videoAsset.streams)) ? videoAsset.streams.find((s) => s.wistiaId) : null);
        const mp4Stream =
          streams.find((s) => s.kind === 'mp4') ||
          ((videoAsset && Array.isArray(videoAsset.streams)) ? videoAsset.streams.find((s) => s.kind === 'mp4') : null);

        let freshUrl = mp4Stream ? mp4Stream.url : '';
        if (wistiaStream && wistiaStream.wistiaId) {
          const resolved = await resolveWistiaMedia(wistiaStream.wistiaId);
          if (resolved && resolved.ok && resolved.mp4Url) {
            freshUrl = resolved.mp4Url;
          }
        }

        if (freshUrl && videoAsset && videoAsset.status === 'drm-protected') {
          videoAsset.status = 'expected';
          if (Array.isArray(videoAsset.streams)) {
            videoAsset.streams.forEach((s) => {
              if (s) s.drmProtected = false;
            });
          }
        }

        if (!freshUrl && !(wistiaStream && wistiaStream.wistiaId)) {
          if ((videoAsset && videoAsset.status === 'drm-protected') || streams.some((s) => s.drmProtected)) {
            skippedDrm++;
          } else if (videoAsset) {
            skippedNoMp4++;
          }
          continue;
        }

        itemsToQueue.push({
          archiveFolder: archiveFolder,
          courseId: record.manifest.id,
          path: relVideoPath,
          url: freshUrl,
          wistiaId: wistiaStream ? wistiaStream.wistiaId : '',
          force: true,
          attempt: 0,
          needsResolve: !freshUrl && Boolean(wistiaStream && wistiaStream.wistiaId)
        });
      }
    }

    if (itemsToQueue.length > 0) {
      if (!activeDownloadJob || !activeDownloadJob.active) {
        startDownloadJob({
          kind: 'videos',
          courseTitle: record.manifest.title || courseId,
          label: 'Downloading missing videos...',
          total: itemsToQueue.length,
          statusText: 'Starting video repair queue...'
        });
      }
      enqueueVideoDownloads(itemsToQueue);
    }

    return {
      ok: true,
      started: itemsToQueue.length,
      skippedValid: skippedValid,
      cleanedBroken: cleanedBroken,
      skippedDrm: skippedDrm,
      skippedNoMp4: skippedNoMp4,
      pdfsRepaired: pdfsRepaired
    };
  }

  /**
   * Package an archived course from IndexedDB into a SPEC v1.0 `.zip` file:
   *   <course-slug>/course.json
   *   <course-slug>/<module>/<lesson>.md / .quiz.json / .quiz.html / .vtt / .pdf
   *   <course-slug>/_streams.json (if media streams were captured)
   */
  async function exportCourseZip(courseId) {
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const preflight = await reconcileCourseArchive(courseId, archiveFolder);
    const record = preflight.record;
    if (!record || !record.manifest) {
      return { ok: false, error: 'Course not found in archive' };
    }

    const files = await idbGetFilesByCourse(courseId);
    const rootFolder = record.manifest.id;
    const zipEntries = [];

    zipEntries.push({
      name: rootFolder + '/course.json',
      data: JSON.stringify(record.manifest, null, 2)
    });

    try {
      const indexHtml = await buildCourseIndexHtml(courseId, record.manifest, files);
      zipEntries.push({
        name: rootFolder + '/index.html',
        data: indexHtml
      });
    } catch (_) {}

    for (const f of files) {
      zipEntries.push({ name: rootFolder + '/' + f.path, data: f.content });

      if (settings.includeHtmlQuizzesInZip && /(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(f.path) && typeof f.content === 'string') {
        try {
          const parsedQuiz = JSON.parse(f.content);
          const html = Exporter.buildStandaloneQuizHTML(parsedQuiz);
          const htmlPath = f.path.replace(/\.json$/i, '.html');
          zipEntries.push({ name: rootFolder + '/' + htmlPath, data: html });
        } catch (_) {
          // Skip invalid JSON
        }
      }
    }

    const streamsManifest = Exporter.buildMediaStreamsManifest(record.manifest, record.streamsByLesson);
    if (streamsManifest.lessons.length > 0) {
      zipEntries.push({
        name: rootFolder + '/_streams.json',
        data: JSON.stringify(streamsManifest, null, 2)
      });
    }

    const zipBytes = Zip.buildZip(zipEntries);
    const blob = new Blob([zipBytes], { type: 'application/zip' });
    await triggerBrowserDownload(blob, rootFolder + '.zip');

    return { ok: true, filename: rootFolder + '.zip', entryCount: zipEntries.length };
  }

  async function exportCourseManifestOnly(courseId) {
    const record = await idbGet(STORE_COURSES, courseId);
    if (!record || !record.manifest) {
      return { ok: false, error: 'Course not found' };
    }
    const blob = new Blob([JSON.stringify(record.manifest, null, 2)], {
      type: 'application/json;charset=utf-8'
    });
    await triggerBrowserDownload(blob, record.manifest.id + '_course.json');
    return { ok: true, filename: record.manifest.id + '_course.json' };
  }

  /** Build lightweight summary cards for the popup's "Courses" tab (auto-healing phantom DRM entries). */
  async function listCoursesSummary() {
    const all = await idbGetAll(STORE_COURSES);
    const settings = await Spec.getSettings().catch(() => ({}));
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const summaries = [];
    for (const rec of all) {
      const files = await idbGetFilesByCourse(rec.id);
      let manifest = rec.manifest || {};
      if (manifest && Array.isArray(manifest.modules)) {
        const recCheck = Spec.reconcileCourseManifest(manifest, { verifyDisk: false });
        if (
          recCheck &&
          recCheck.stats &&
          (recCheck.stats.removedLegacyAssets > 0 || recCheck.stats.repairedMissingOnDisk > 0)
        ) {
          manifest = recCheck.manifest;
          rec.manifest = manifest;
          await idbPut(STORE_COURSES, rec).catch(() => {});
          writeFileToArchiveDisk(
            archiveFolder,
            rec.id,
            'course.json',
            JSON.stringify(manifest, null, 2),
            'application/json;charset=utf-8'
          ).catch(() => {});
        }
      }
      let totalLessons = 0;
      let archivedAssets = 0;
      let pendingQuizzes = 0;
      let drmAssets = 0;

      for (const mod of (manifest.modules || [])) {
        for (const l of (mod.lessons || [])) {
          totalLessons++;
          for (const a of (l.assets || [])) {
            if (a.status === 'archived') archivedAssets++;
            if (a.type === 'quiz' && a.status === 'pending') pendingQuizzes++;
            if (a.status === 'drm-protected') drmAssets++;
          }
        }
      }

      const streamCount = Object.values(rec.streamsByLesson || {}).reduce(
        (acc, arr) => acc + (Array.isArray(arr) ? arr.length : 0),
        0
      );

      summaries.push({
        id: rec.id,
        title: manifest.title || rec.id,
        sourceUrl: manifest.sourceUrl || '',
        updatedAt: rec.updatedAt,
        modulesCount: (manifest.modules || []).length,
        lessonsCount: totalLessons,
        filesCount: files.length,
        archivedAssets: archivedAssets,
        pendingQuizzes: pendingQuizzes,
        drmAssets: drmAssets,
        streamCount: streamCount
      });
    }
    summaries.sort((a, b) => String(b.updatedAt || '').localeCompare(String(a.updatedAt || '')));
    return summaries;
  }

  // ===========================================================================
  // 4B. Learning Event Log (`events.jsonl`), Retroactive Streaks & Desktop Sync
  // ===========================================================================

  const DESKTOP_ARCHIVE_META_KEY = 'anamnesis_desktop_archive_meta';
  let diskEventsWriteTimer = null;
  let desktopRelayTimer = null;
  let lastDesktopStatus = {
    connected: false,
    channel: 'offline',
    archiveRoot: '',
    lastMigratedAt: null,
    usesDownloadsRelay: false,
    downloadsStagingRoot: '',
    checkedAt: ''
  };

  /**
   * Detect when Desktop migrated `archiveRoot` to a new folder and re-hydrate so
   * the extension always knows every downloaded course & lesson at the new path.
   */
  async function updateDesktopStatusAndCheckMigration(statusObj, triggerHydrateOnChange) {
    lastDesktopStatus = Object.assign({ checkedAt: new Date().toISOString() }, statusObj || {});
    if (!lastDesktopStatus.connected || !lastDesktopStatus.archiveRoot || !Spec || !Spec.storageGet) {
      return false;
    }
    const prev = await Spec.storageGet(DESKTOP_ARCHIVE_META_KEY).catch(() => null);
    const nextRoot = lastDesktopStatus.archiveRoot;
    const nextMig = lastDesktopStatus.lastMigratedAt || null;
    const changed = Boolean(prev && prev.archiveRoot && (prev.archiveRoot !== nextRoot || prev.lastMigratedAt !== nextMig));
    await Spec.storageSet(DESKTOP_ARCHIVE_META_KEY, {
      archiveRoot: nextRoot,
      lastMigratedAt: nextMig,
      usesDownloadsRelay: Boolean(lastDesktopStatus.usesDownloadsRelay)
    }).catch(() => {});
    if (changed && triggerHydrateOnChange !== false) {
      hydrateArchiveLibrary({ force: true, reason: 'desktop-archive-migrated' }).catch(() => {});
    }
    return changed;
  }

  /** Debounced relay trigger when Desktop's active archive sits outside ~/Downloads/. */
  function scheduleDesktopInboxRelay() {
    if (!DesktopBridge || typeof DesktopBridge.triggerDesktopArchiveIngest !== 'function') return;
    if (desktopRelayTimer) clearTimeout(desktopRelayTimer);
    desktopRelayTimer = setTimeout(async () => {
      desktopRelayTimer = null;
      try {
        const settings = await Spec.getSettings();
        if ((settings.desktopSyncMode || 'auto') === 'off') return;
        const ping = lastDesktopStatus && lastDesktopStatus.connected
          ? lastDesktopStatus
          : await DesktopBridge.pingDesktop(settings);
        if (!ping || !ping.connected || !ping.usesDownloadsRelay) return;
        const res = await DesktopBridge.triggerDesktopArchiveIngest(settings);
        if (res && res.ok && res.movedFiles > 0) {
          hydrateArchiveLibrary({ force: true, reason: 'inbox-relayed' }).catch(() => {});
        }
      } catch (_) {}
    }, 1500);
  }

  async function idbGetEventByDedupeKey(dedupeKey) {
    if (!dedupeKey) return null;
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(STORE_EVENTS, 'readonly');
      const idx = tx.objectStore(STORE_EVENTS).index('dedupeKey');
      const req = idx.get(dedupeKey);
      req.onsuccess = () => resolve(req.result || null);
      req.onerror = () => reject(req.error);
    });
  }

  async function idbGetPendingEvents() {
    const db = await openDb();
    return new Promise((resolve, reject) => {
      const tx = db.transaction(STORE_EVENTS, 'readonly');
      const idx = tx.objectStore(STORE_EVENTS).index('syncState');
      const req = idx.getAll('pending');
      req.onsuccess = () => resolve(req.result || []);
      req.onerror = () => reject(req.error);
    });
  }

  /**
   * Write the extension's OWN outbox file (`<archiveFolder>/state/events.extension.jsonl`)
   * rather than the canonical `state/events.jsonl`.
   *
   * Why a separate file: the Desktop App owns `users/<user-id>/state/events.jsonl` and
   * appends to it. A browser extension cannot append to an existing file (only whole-file
   * downloads), so if we wrote the canonical file we would replace it and drop the Desktop's
   * events. Writing a distinct, extension-owned file is safe — only this extension writes it —
   * and the Desktop App later folds it into the canonical log via `append_events` and deletes it.
   */
  async function writeEventsJsonlToArchiveDisk(opts) {
    const options = opts || {};
    const pendingOnly = Boolean(options.pendingOnly);
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const sourceEvents = pendingOnly
      ? await idbGetPendingEvents()
      : await idbGetAll(STORE_EVENTS);
    if (pendingOnly && sourceEvents.length === 0) {
      return { ok: true, skipped: true, filename: '', count: 0 };
    }
    const jsonl = Events.serializeEventsJsonl(sourceEvents);
    const filename = archiveFolder + '/state/events.extension.jsonl';
    const blob = new Blob([jsonl], { type: 'application/x-ndjson;charset=utf-8' });
    await triggerBrowserDownload(blob, filename);
    return { ok: true, filename: filename, count: sourceEvents.length };
  }

  /**
   * Debounce writing the extension's `events.extension.jsonl` outbox so rapid bursts only write once.
   * When the live Desktop bridge already ACKed all queued events (`pending === 0`), we skip the
   * browser download completely to avoid unnecessary file churn and Downloads-history clutter.
   */
  function scheduleDiskEventsMirror() {
    if (diskEventsWriteTimer) clearTimeout(diskEventsWriteTimer);
    diskEventsWriteTimer = setTimeout(async () => {
      diskEventsWriteTimer = null;
      try {
        const settings = await Spec.getSettings();
        if (settings.syncEventsToDiskFile) {
          const res = await writeEventsJsonlToArchiveDisk({ pendingOnly: true });
          if (res && !res.skipped) {
            scheduleDesktopInboxRelay();
          }
        }
      } catch (_) {
        // Non-fatal: IndexedDB event log remains source of truth
      }
    }, 1500);
  }

  /**
   * Append one or more `LearningEvent`s into IndexedDB (deduplicated by `dedupeKey`),
   * mirror to `<archiveFolder>/state/events.extension.jsonl`, and flush to the Desktop App if connected.
   */
  async function recordLearningEventsBatch(rawList) {
    const settings = await Spec.getSettings();
    if (settings.trackActivityForStreaks === false) {
      return { ok: true, skipped: true, recorded: 0 };
    }
    const list = Array.isArray(rawList) ? rawList : [];
    const toInsert = [];
    const seenDedupeInBatch = new Set();

    for (const raw of list) {
      if (!raw || !raw.verb) continue;
      const ev = Events.buildLearningEvent(raw);
      if (ev.dedupeKey) {
        if (seenDedupeInBatch.has(ev.dedupeKey)) continue;
        const existing = await idbGetEventByDedupeKey(ev.dedupeKey);
        if (existing) continue;
        seenDedupeInBatch.add(ev.dedupeKey);
      }
      toInsert.push(Object.assign({}, ev, {
        syncState: 'pending',
        recordedAt: new Date().toISOString()
      }));
    }

    if (toInsert.length > 0) {
      await idbPutMany(STORE_EVENTS, toInsert);
      if (settings.syncEventsToDiskFile) {
        scheduleDiskEventsMirror();
      }
      // Best-effort non-blocking flush to the Desktop Companion App
      flushEventsToDesktop().catch(() => {});
    }

    return { ok: true, recorded: toInsert.length };
  }

  /** Flush all queued (`syncState === 'pending'`) events to the Desktop App via DesktopBridge. */
  async function flushEventsToDesktop() {
    if (!DesktopBridge || !Events) return { ok: false, error: 'Bridge unavailable' };
    const settings = await Spec.getSettings();
    const pending = await idbGetPendingEvents();
    if (pending.length === 0) {
      const ping = await DesktopBridge.pingDesktop(settings);
      lastDesktopStatus = Object.assign({ checkedAt: new Date().toISOString() }, ping);
      return { ok: Boolean(ping.ok), synced: 0, pending: 0, desktop: lastDesktopStatus };
    }

    const cleanBatch = pending.map(Events.stripInternalSyncFields).filter(Boolean);
    const res = await DesktopBridge.pushEvents(cleanBatch, settings);
    lastDesktopStatus = {
      connected: Boolean(res && res.ok),
      channel: (res && res.channel) || 'offline',
      error: res && res.error,
      checkedAt: new Date().toISOString()
    };

    if (res && res.ok && Array.isArray(res.acceptedIds) && res.acceptedIds.length > 0) {
      const acceptedSet = new Set(res.acceptedIds);
      const nowIso = new Date().toISOString();
      const updated = pending
        .filter((ev) => acceptedSet.has(ev.id))
        .map((ev) => Object.assign({}, ev, { syncState: 'synced', syncedAt: nowIso }));
      await idbPutMany(STORE_EVENTS, updated);
      return {
        ok: true,
        synced: updated.length,
        pending: pending.length - updated.length,
        channel: res.channel,
        desktop: lastDesktopStatus
      };
    }

    return {
      ok: false,
      synced: 0,
      pending: pending.length,
      channel: lastDesktopStatus.channel,
      error: res && res.error,
      desktop: lastDesktopStatus
    };
  }

  /** Compute live retroactive streaks, lesson completions, quiz averages, and desktop sync queue. */
  async function getStreakSummary() {
    const [allEvents, pendingEvents] = await Promise.all([
      idbGetAll(STORE_EVENTS),
      idbGetPendingEvents()
    ]);
    const stats = Events.computeStreakStats(allEvents);
    return {
      ok: true,
      stats: stats,
      pendingDesktopSync: pendingEvents.length,
      desktop: lastDesktopStatus
    };
  }

  /**
   * Build the unified data snapshot for the Firefox Native Sidebar (`sidebar/sidebar.html`).
   * Pulls full live stats, due FSRS flashcards, courses, Loci companion, and friends'
   * accountability cards from the Desktop App (`127.0.0.1:47291`) when it is running,
   * and falls back seamlessly to local extension IndexedDB data when offline!
   */
  async function getSidebarSnapshot() {
    const [settings, localSummary, localCourses, registry] = await Promise.all([
      Spec.getSettings(),
      getStreakSummary(),
      listCoursesSummary(),
      Spec.getLinkRegistry()
    ]);

    // Count ungraded Google Form quiz slots still waiting for answer keys
    const seenSlots = new Set();
    let pendingQuizzesCount = 0;
    for (const entry of Object.values(registry || {})) {
      if (!entry || !entry.courseId || entry.isFeedback || entry.ungradedForm) continue;
      const slot = entry.courseId + '/' + entry.moduleId + '/' + entry.lessonId + '/' + normalizeNestedQuizFile(entry.quizFile);
      if (seenSlots.has(slot)) continue;
      seenSlots.add(slot);
      if (!entry.graded) pendingQuizzesCount++;
    }

    // Probe the Desktop App for unified stats + due cards + friends (non-fatal if offline)
    let desktopSnap = null;
    if (DesktopBridge && typeof DesktopBridge.fetchSidebarSnapshot === 'function') {
      const res = await DesktopBridge.fetchSidebarSnapshot(settings).catch(() => null);
      if (res && res.ok && res.summary) {
        desktopSnap = res;
        lastDesktopStatus = {
          connected: true,
          channel: res.channel || 'http',
          appVersion: res.appVersion || '',
          archiveRoot: res.archiveRoot || '',
          checkedAt: new Date().toISOString()
        };
      } else {
        lastDesktopStatus = Object.assign({}, lastDesktopStatus || {}, {
          connected: false,
          channel: 'offline',
          checkedAt: new Date().toISOString()
        });
      }
    }

    const completedByCourse = (localSummary.stats && localSummary.stats.completedLessonsByCourse) || {};
    const fallbackCourses = (localCourses || []).map((c) => ({
      id: c.id,
      title: c.title,
      modulesCount: c.modulesCount || 0,
      lessonsCount: c.lessonsCount || 0,
      completedLessons: completedByCourse[c.id] || 0,
      source: 'local'
    }));

    // Merge desktop courses (authoritative on disk) with any extension-only entries
    let courses = fallbackCourses;
    if (desktopSnap && Array.isArray(desktopSnap.courses) && desktopSnap.courses.length > 0) {
      const desktopIds = new Set(desktopSnap.courses.map((c) => c.id));
      courses = desktopSnap.courses.concat(fallbackCourses.filter((c) => !desktopIds.has(c.id)));
    }

    return {
      ok: true,
      source: desktopSnap ? 'desktop' : 'local',
      desktopConnected: Boolean(desktopSnap),
      appVersion: (desktopSnap && desktopSnap.appVersion) || '',
      archiveFolder: Spec.sanitizeArchiveFolder(settings.archiveFolder),
      archiveRoot: (desktopSnap && desktopSnap.archiveRoot) || ('Downloads/' + Spec.sanitizeArchiveFolder(settings.archiveFolder)),
      stats: (desktopSnap && desktopSnap.summary) || localSummary.stats,
      dueCardsCount: desktopSnap ? (desktopSnap.dueCardsCount || 0) : null,
      totalCardsCount: desktopSnap ? (desktopSnap.totalCardsCount || 0) : null,
      pendingDesktopSync: localSummary.pendingDesktopSync || 0,
      pendingQuizzesCount: pendingQuizzesCount,
      courses: courses,
      friends: (desktopSnap && Array.isArray(desktopSnap.friends)) ? desktopSnap.friends : [],
      companion: (desktopSnap && desktopSnap.companion) || null,
      activeJob: activeDownloadJob && !isJobStale(activeDownloadJob) ? activeDownloadJob : null
    };
  }

  // ===========================================================================
  // 4C. Dynamic Per-Site Opt-In Tracker Registration (Zero `*://*/*` Required!)
  // ===========================================================================

  const TRACKER_SCRIPT_ID = 'anamnesis-thinkific-auto-tracker';

  async function getTrackedSites() {
    const saved = await Spec.storageGet(Spec.STORAGE_KEYS.TRACKED_SITES);
    return Array.isArray(saved) ? saved : [];
  }

  /**
   * Register `adapters/thinkific-tracker.js` ONLY on user-approved custom course origins
   * (e.g. `https://learn.germanwithlaura.com/*`) using Firefox MV3 `scripting.registerContentScripts`.
   */
  async function syncTrackedSitesContentScripts() {
    const ext = Spec.extApi;
    if (!ext || !ext.scripting || !ext.scripting.registerContentScripts) return;
    const origins = await getTrackedSites();
    const matches = origins
      .map((o) => String(o || '').replace(/\/+$/, '') + '/*')
      .filter((m) => /^https?:\/\/[^/]+\/\*$/i.test(m));

    try {
      await ext.scripting.unregisterContentScripts({ ids: [TRACKER_SCRIPT_ID] });
    } catch (_) {
      // Not previously registered
    }

    if (matches.length === 0) return;

    try {
      await ext.scripting.registerContentScripts([
        {
          id: TRACKER_SCRIPT_ID,
          matches: matches,
          js: ['lib/spec.js', 'lib/events.js', 'adapters/thinkific-tracker.js'],
          runAt: 'document_idle',
          persistAcrossSessions: true
        }
      ]);
    } catch (_) {
      // Non-fatal if origin permission was revoked
    }
  }

  async function setSiteTracking(origin, enabled) {
    const cleanOrigin = String(origin || '').replace(/\/+$/, '');
    if (!/^https?:\/\/[^/]+$/i.test(cleanOrigin)) {
      return { ok: false, error: 'Invalid site origin' };
    }
    const list = await getTrackedSites();
    const set = new Set(list);
    if (enabled) set.add(cleanOrigin);
    else set.delete(cleanOrigin);
    const updated = Array.from(set).sort();
    await Spec.storageSet(Spec.STORAGE_KEYS.TRACKED_SITES, updated);
    await syncTrackedSitesContentScripts();
    return { ok: true, trackedSites: updated };
  }

  // Re-sync registered auto-tracker scripts whenever the background event page wakes up
  syncTrackedSitesContentScripts().catch(() => {});

  // ===========================================================================
  // 5. Runtime Message Router (Popup & Content Scripts -> Background)
  // ===========================================================================

  if (Spec && Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.onMessage) {
    Spec.extApi.runtime.onMessage.addListener((msg, sender, sendResponse) => {
      if (!msg || !msg.type) return;

      const handleAsync = (promise) => {
        promise
          .then((res) => sendResponse(res))
          .catch((err) => sendResponse({ ok: false, error: err ? err.message : String(err) }));
        return true;
      };

      switch (msg.type) {
        case 'SAVE_COURSE_BATCH':
          return handleAsync(saveCourseBatch(msg));
        case 'REGISTER_TAB_LESSON': {
          const tabId = sender && sender.tab ? sender.tab.id : null;
          if (tabId != null && msg.lessonContext && msg.lessonContext.courseId && msg.lessonContext.lessonId) {
            activeLessonByTab.set(tabId, Object.assign({}, msg.lessonContext, { updatedAt: Date.now() }));
          }
          sendResponse({ ok: true });
          return false;
        }
        case 'CAPTURE_LINKED_QUIZ':
          return handleAsync(captureLinkedQuiz(msg));
        case 'MERGE_NATIVE_QUIZ_ANSWER':
          return handleAsync(mergeNativeQuizAnswer(msg));
        case 'RESOLVE_LINK_FOR_FORM':
          return handleAsync(resolveLinkForForm(msg, sender));
        case 'SAVE_STANDALONE_QUIZ':
          return handleAsync(saveStandaloneQuiz(msg));
        case 'CHECK_AUTO_PROGRESS_TAB': {
          const tabId = sender && sender.tab ? sender.tab.id : null;
          const job = tabId != null ? autoProgressTabs.get(tabId) : null;
          sendResponse(
            job
              ? { active: true, mode: job.mode || 'auto-submit', formId: job.formId, linkEntry: job.linkEntry }
              : { active: false }
          );
          return false;
        }
        case 'AUTO_PROGRESS_STAGE': {
          const tabId = sender && sender.tab ? sender.tab.id : null;
          const job = tabId != null ? autoProgressTabs.get(tabId) : null;
          if (job && typeof job.resetWatchdog === 'function') {
            job.resetWatchdog();
          }
          if (activeDownloadJob && activeDownloadJob.active && msg.stage) {
            const prefix = activeDownloadJob.label ? activeDownloadJob.label + ' — ' : '';
            updateDownloadJob({ statusText: prefix + msg.stage });
          }
          sendResponse({ ok: true });
          return false;
        }
        case 'AUTO_PROGRESS_COMPLETE': {
          const tabId = sender && sender.tab ? sender.tab.id : null;
          const job = tabId != null ? autoProgressTabs.get(tabId) : null;
          if (job && typeof job.finish === 'function') {
            job.finish(msg.status || 'done', { questions: msg.questions || 0, error: msg.error });
          }
          sendResponse({ ok: true });
          return false;
        }
        case 'RUN_AUTO_PROGRESS_FORMS':
          return handleAsync(
            (async () => {
              const settings = await Spec.getSettings();
              if (!msg.authorized && !settings.autoSubmitGoogleFormsForAnswers) {
                return { ok: false, error: 'Check "Auto-progress to View Score" first.' };
              }
              if (activeDownloadJob && activeDownloadJob.active && !isJobStale(activeDownloadJob)) {
                return { ok: false, alreadyRunning: true, error: 'A download or quiz capture job is already running.' };
              }

              // Pre-flight reconcile affected course(s) against disk so we only fetch
              // quizzes that are genuinely still missing answers on disk!
              const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
              const rawRegistry = await Spec.getLinkRegistry();
              const courseIds = new Set();
              Object.values(rawRegistry).forEach((e) => {
                if (e && e.courseId && (!msg.courseId || e.courseId === msg.courseId)) {
                  courseIds.add(e.courseId);
                }
              });
              for (const cid of courseIds) {
                await reconcileCourseArchive(cid, archiveFolder);
              }

              // Reload healed registry and deduplicate by quiz slot so alias keys never double-run
              const registry = await Spec.getLinkRegistry();
              const bySlot = new Map();
              for (const entry of Object.values(registry)) {
                if (!entry || !entry.courseId || !entry.externalUrl) continue;
                if (msg.courseId && entry.courseId !== msg.courseId) continue;
                if (!Spec.isGoogleFormsUrl(entry.externalUrl)) continue;
                const qFile = normalizeNestedQuizFile(entry.quizFile);
                const slotKey = entry.courseId + '/' + entry.moduleId + '/' + entry.lessonId + '/' + qFile;
                const prev = bySlot.get(slotKey);
                // Prefer canonical docs.google.com URL or already-graded record when collapsing aliases
                if (!prev || (entry.graded && !prev.graded) || (/docs\.google\.com/i.test(entry.externalUrl) && !/docs\.google\.com/i.test(prev.externalUrl || ''))) {
                  bySlot.set(slotKey, Object.assign({}, entry, { quizFile: qFile }));
                }
              }

              // Filter strictly to real quizzes still missing graded answer keys
              // (skip feedback/survey forms and already-confirmed ungraded forms!)
              const pending = Array.from(bySlot.values()).filter(
                (e) =>
                  !e.graded &&
                  !e.isFeedback &&
                  !e.ungradedForm &&
                  !Spec.isFeedbackOrSurveyText(e.linkLabel || '')
              );
              const skippedAlreadyDone = bySlot.size - pending.length;

              // Auto-reset the opt-in toggle back to OFF for safety now that this batch is authorized
              await Spec.storageSet(
                Spec.STORAGE_KEYS.SETTINGS,
                Object.assign({}, settings, { autoSubmitGoogleFormsForAnswers: false })
              );

              const queued = enqueueAutoProgressForms(pending);
              return { ok: true, queued: queued, skippedAlreadyDone: skippedAlreadyDone };
            })()
          );
        case 'LIST_COURSES':
          return handleAsync(listCoursesSummary().then((courses) => ({ ok: true, courses: courses })));
        case 'GET_COURSE':
          return handleAsync(idbGet(STORE_COURSES, msg.courseId).then((rec) => ({ ok: true, course: rec })));
        case 'FIND_EXISTING_COURSE_FOR_URL':
          return handleAsync(findExistingCourseForPage(msg));
        case 'DELETE_COURSE':
          return handleAsync(
            idbDeleteCourse(msg.courseId).then(async () => {
              const registry = await Spec.getLinkRegistry();
              for (const [fid, entry] of Object.entries(registry)) {
                if (entry.courseId === msg.courseId) delete registry[fid];
              }
              await Spec.storageSet(Spec.STORAGE_KEYS.LINK_REGISTRY, registry);
              return { ok: true };
            })
          );
        case 'EXPORT_COURSE_ZIP':
          return handleAsync(exportCourseZip(msg.courseId));
        case 'EXPORT_COURSE_MANIFEST':
          return handleAsync(exportCourseManifestOnly(msg.courseId));
        case 'AUTO_FETCH_LINKED_FORMS':
          return handleAsync(autoFetchLinkedGoogleForms(msg.courseId));
        case 'RESOLVE_WISTIA_MEDIA':
          return handleAsync(resolveWistiaMedia(msg.wistiaId));
        case 'DOWNLOAD_DIRECT_VIDEO':
          return handleAsync(
            (async () => {
              let targetUrl = msg.url;
              if (!targetUrl && msg.wistiaId) {
                const resolved = await resolveWistiaMedia(msg.wistiaId);
                if (!resolved || !resolved.ok || !resolved.mp4Url) {
                  return { ok: false, error: (resolved && resolved.error) || 'No MP4 stream found for Wistia video' };
                }
                targetUrl = resolved.mp4Url;
              }
              if (!targetUrl) return { ok: false, error: 'No downloadable MP4 URL available' };
              await downloadDirectUrl(targetUrl, msg.filename || 'Anamnesis/lesson.mp4');
              return { ok: true, filename: msg.filename || 'Anamnesis/lesson.mp4' };
            })()
          );
        case 'DOWNLOAD_COURSE_VIDEOS':
          return handleAsync(downloadCourseVideos(msg.courseId));
        case 'RECORD_LEARNING_EVENT':
          return handleAsync(recordLearningEventsBatch(msg.event ? [msg.event] : []));
        case 'RECORD_LEARNING_EVENTS_BATCH':
          return handleAsync(recordLearningEventsBatch(msg.events || []));
        case 'GET_STREAK_SUMMARY':
          return handleAsync(getStreakSummary());
        case 'GET_SIDEBAR_SNAPSHOT':
          return handleAsync(getSidebarSnapshot());
        case 'SEND_FRIEND_CHEER':
          return handleAsync(
            Spec.getSettings().then((settings) =>
              DesktopBridge.sendFriendCheer(msg.toPeerId, msg.emoji, msg.message, settings)
            )
          );
        case 'FLUSH_EVENTS_TO_DESKTOP':
          return handleAsync(flushEventsToDesktop());
        case 'PING_DESKTOP_APP':
          return handleAsync(
            Spec.getSettings().then(async (settings) => {
              const res = await DesktopBridge.pingDesktop(settings);
              const migrated = await updateDesktopStatusAndCheckMigration(res, true);
              return Object.assign({ ok: true, migrationDetected: migrated }, res);
            })
          );
        case 'EXPORT_EVENTS_JSONL':
          return handleAsync(writeEventsJsonlToArchiveDisk());
        case 'GET_ACTIVE_JOB':
          return handleAsync(
            (async () => {
              if (!activeDownloadJob && Spec && Spec.storageGet) {
                const stored = await Spec.storageGet(ACTIVE_JOB_STORAGE_KEY).catch(() => null);
                if (stored && !isJobStale(stored)) {
                  activeDownloadJob = stored;
                }
              }
              if (activeDownloadJob && activeDownloadJob.active && isJobStale(activeDownloadJob)) {
                activeDownloadJob.active = false;
              }
              return {
                ok: true,
                job: activeDownloadJob,
                autoProgressPending: pendingAutoProgressQueue.length + (autoProgressTabs.size > 0 ? 1 : 0)
              };
            })()
          );
        case 'START_DOWNLOAD_JOB': {
          const tabId = msg.tabId != null ? msg.tabId : (sender && sender.tab ? sender.tab.id : null);
          const started = startDownloadJob(Object.assign({}, msg.job || {}, { tabId: tabId }));
          sendResponse(started);
          return false;
        }
        case 'UPDATE_DOWNLOAD_JOB': {
          updateDownloadJob(msg.patch || {});
          sendResponse({ ok: true });
          return false;
        }
        case 'SCAN_PROGRESS': {
          const pct = msg.total > 0 ? Math.round((msg.current / msg.total) * 100) : 10;
          updateDownloadJob({
            current: msg.current || 0,
            total: msg.total || 0,
            percent: Math.max(5, Math.min(99, pct)),
            statusText:
              'Lesson ' + (msg.current || 0) + ' of ' + (msg.total || 0) +
              (msg.lessonTitle ? ': ' + msg.lessonTitle : '')
          });
          return false;
        }
        case 'FINISH_DOWNLOAD_JOB': {
          if (!msg.isError && (videoQueuePumping || videoDownloadQueue.length > 0 || activeVideoDownloads.size > 0)) {
            if (activeDownloadJob && activeDownloadJob.active) {
              activeDownloadJob.pendingVideoBaseResult = msg.resultText || '';
              syncVideoQueueJobUi();
            }
          } else {
            finishDownloadJob(msg.resultText, Boolean(msg.isError));
          }
          sendResponse({ ok: true, job: activeDownloadJob });
          return false;
        }
        case 'CANCEL_DOWNLOAD_JOB':
          return handleAsync(
            (async () => {
              // 1. Cancel any active Thinkific tab scan
              const targetTabId = (activeDownloadJob && activeDownloadJob.tabId) || msg.tabId;
              if (targetTabId != null && Spec.extApi && Spec.extApi.tabs && Spec.extApi.tabs.sendMessage) {
                try {
                  await Spec.extApi.tabs.sendMessage(targetTabId, { type: 'THINKIFIC_CANCEL_SCAN' });
                } catch (_) {}
              }
              // 2. Cancel queued/active video downloads & clean up `.part` stubs
              await cancelVideoDownloadQueue();
              // 3. Drain queued Google Forms auto-progress tabs too
              pendingAutoProgressQueue.length = 0;
              const activeJobs = new Set(autoProgressTabs.values());
              for (const j of activeJobs) {
                if (j && typeof j.finish === 'function') {
                  j.finish('cancelled');
                }
              }
              if (activeDownloadJob && activeDownloadJob.active) {
                finishDownloadJob('Download cancelled.', false);
              }
              return { ok: true };
            })()
          );
        case 'GET_TRACKED_SITES':
          return handleAsync(getTrackedSites().then((sites) => ({ ok: true, trackedSites: sites })));
        case 'SET_SITE_TRACKING':
          return handleAsync(setSiteTracking(msg.origin, Boolean(msg.enabled)));
        case 'HYDRATE_ARCHIVE_LIBRARY':
          return handleAsync(hydrateArchiveLibrary({ force: true, reason: msg.reason || 'manual' }));
        case 'GET_LIBRARY_SCAN_STATE':
          return handleAsync(
            (async () => {
              const settings = await Spec.getSettings();
              const cached = await Spec.storageGet(LIBRARY_SCAN_STORAGE_KEY);
              const historyScan = await scanDownloadsHistoryLibrary(settings.archiveFolder);
              return Object.assign({}, cached || {}, {
                ok: true,
                discoveredCourses: historyScan.discoveredCourses,
                unindexedCourses: historyScan.unindexedCourses
              });
            })()
          );
        case 'IMPORT_LOCAL_LIBRARY_COURSES':
          return handleAsync(
            ingestHydratedCourses(msg.courses || [], {
              source: 'folder-import',
              suggestedArchiveFolder: msg.suggestedArchiveFolder,
              autoCompleteOnboarding: true
            }).then(async (res) => {
              const settings = await Spec.getSettings();
              const historyScan = await scanDownloadsHistoryLibrary(settings.archiveFolder);
              await Spec.storageSet(LIBRARY_SCAN_STORAGE_KEY, {
                ok: true,
                source: 'folder-import',
                desktopConnected: Boolean(lastDesktopStatus && lastDesktopStatus.connected),
                hydratedCount: res.coursesCount,
                discoveredCourses: historyScan.discoveredCourses,
                unindexedCourses: historyScan.unindexedCourses,
                checkedAt: new Date().toISOString()
              });
              return res;
            })
          );
        default:
          return false;
      }
    });
  }

  // Zero-click fresh-install hydration hooks
  if (Spec && Spec.extApi && Spec.extApi.runtime) {
    if (Spec.extApi.runtime.onInstalled) {
      Spec.extApi.runtime.onInstalled.addListener(() => {
        hydrateArchiveLibrary({ reason: 'onInstalled' }).catch(() => {});
      });
    }
    if (Spec.extApi.runtime.onStartup) {
      Spec.extApi.runtime.onStartup.addListener(() => {
        hydrateArchiveLibrary({ reason: 'onStartup' }).catch(() => {});
      });
    }
  }

  // Gentle auto-hydrate if background script initializes with an empty course store
  idbGetAll(STORE_COURSES)
    .then((existing) => {
      if (!existing || existing.length === 0) {
        return hydrateArchiveLibrary({ reason: 'empty-store-init' });
      }
    })
    .catch(() => {});
})();
