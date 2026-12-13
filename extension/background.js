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
  // (tabId -> { formId, linkEntry, timerId, finish }). Never affects normal user tabs.
  const autoProgressTabs = new Map();
  let autoProgressQueueRunning = false;
  const pendingAutoProgressQueue = [];

  // Tracks which course lesson each open course tab is currently viewing
  // (tabId -> { courseId, courseTitle, moduleId, moduleTitle, lessonId, lessonTitle, lessonUrl }).
  // Used with `sender.tab.openerTabId` to tie newly opened Google Forms to the EXACT lesson
  // the learner just clicked from—even when `rel="noopener noreferrer"` strips `document.referrer`!
  const activeLessonByTab = new Map();

  // Locks a Google Forms tab to its resolved lesson across viewform -> formResponse -> viewscore
  const tabLessonBindings = new Map();

  if (Spec && Spec.extApi && Spec.extApi.tabs && Spec.extApi.tabs.onRemoved) {
    Spec.extApi.tabs.onRemoved.addListener((tabId) => {
      activeLessonByTab.delete(tabId);
      tabLessonBindings.delete(tabId);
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
      if (prevRank > incRank) merged.status = prev.status;
      byKey.set(k, merged);
    });

    return Array.from(byKey.values());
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
          mergedLessons.push(
            Object.assign({}, prevLesson, incLesson, {
              assets: mergeAssetLists(prevLesson.assets, incLesson.assets)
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
    return triggerBrowserDownload(blob, filename);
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
   * Strictly gated behind `settings.autoSubmitGoogleFormsForAnswers === true` (OFF by default).
   */
  function enqueueAutoProgressForms(entries) {
    if (!Array.isArray(entries) || entries.length === 0) return;
    for (const entry of entries) {
      if (!entry || !entry.externalUrl || !Spec.isGoogleFormsUrl(entry.externalUrl)) continue;
      const alreadyQueued = pendingAutoProgressQueue.some((e) => e.formId === entry.formId);
      if (!alreadyQueued) pendingAutoProgressQueue.push(entry);
    }
    if (!autoProgressQueueRunning) {
      drainAutoProgressQueue();
    }
  }

  async function drainAutoProgressQueue() {
    autoProgressQueueRunning = true;
    try {
      while (pendingAutoProgressQueue.length > 0) {
        // Items in `pendingAutoProgressQueue` were explicitly authorized by the user at
        // export time, so finish the queued batch even after the UI checkbox auto-resets!
        const entry = pendingAutoProgressQueue.shift();
        await runSingleAutoProgressTab(entry, 'auto-submit');
        await new Promise((r) => setTimeout(r, 500));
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
    const timeoutMs = effectiveMode === 'snapshot-only' ? 18000 : 45000;

    return new Promise(async (resolve) => {
      const ext = Spec.extApi;
      if (!ext || !ext.tabs || !ext.tabs.create) return resolve({ ok: false, status: 'tabs-api-unavailable' });

      let tabId = null;
      let settled = false;
      const cleanup = async (status, extra) => {
        if (settled) return;
        settled = true;
        if (tabId != null && autoProgressTabs.has(tabId)) {
          const job = autoProgressTabs.get(tabId);
          clearTimeout(job.timerId);
          autoProgressTabs.delete(tabId);
          try {
            await ext.tabs.remove(tabId);
          } catch (_) {
            // Tab may already be closed by the user
          }
        }
        resolve(Object.assign({ ok: true, status: status }, extra || {}));
      };

      try {
        const tab = await ext.tabs.create({ url: entry.externalUrl, active: false });
        tabId = tab.id;
        const timerId = setTimeout(() => cleanup('timeout'), timeoutMs);
        autoProgressTabs.set(tabId, {
          mode: effectiveMode,
          formId: entry.formId,
          linkEntry: entry,
          timerId: timerId,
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

  /**
   * Query Firefox's Downloads index for files that STILL exist on disk under
   * `<archiveFolder>/courses/<courseId>/`, returning course-relative paths.
   */
  async function scanExistingDiskPathsForCourse(archiveFolder, courseId) {
    const diskPaths = new Set();
    let verifyDisk = false;
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.search) {
      return { verifyDisk: false, diskPaths: diskPaths };
    }
    try {
      const coursePrefix = Spec.buildArchiveDiskPath(archiveFolder, courseId, '') + '/';
      const needle = '/' + coursePrefix;
      const completed = await ext.downloads.search({ state: 'complete', exists: true });
      verifyDisk = true;
      for (const d of (completed || [])) {
        if (!d || !d.filename) continue;
        const norm = String(d.filename).replace(/\\/g, '/');
        const idx = norm.lastIndexOf(needle);
        if (idx !== -1) {
          diskPaths.add(norm.slice(idx + needle.length));
        } else if (norm.startsWith(coursePrefix)) {
          diskPaths.add(norm.slice(coursePrefix.length));
        }
      }
    } catch (_) {
      verifyDisk = false;
    }
    return { verifyDisk: verifyDisk, diskPaths: diskPaths };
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
    const [record, storedFiles, diskScan] = await Promise.all([
      idbGet(STORE_COURSES, cleanCourseId),
      idbGetFilesByCourse(cleanCourseId),
      scanExistingDiskPathsForCourse(archiveFolder, cleanCourseId)
    ]);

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
      const qFile = entry.quizFile || 'quiz_01/quiz.json';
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
  // 3. Course Archiving & Google Forms Bridge Operations
  // ===========================================================================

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
      const content = f.base64 ? base64ToUint8Array(f.base64) : (f.text || '');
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
          prev.quizFile
            ? prev.quizFile
            : entry.quizFile;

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
        await new Promise((r) => setTimeout(r, 80));
        const indexHtml = await buildCourseIndexHtml(courseId, mergedManifest);
        await writeFileToArchiveDisk(archiveFolder, courseId, 'index.html', indexHtml, 'text/html;charset=utf-8');
      } catch (_) {}

      // 2. Lesson notes (lesson.md), images, PDFs, captions (video.vtt), native quizzes (quiz.json + quiz.html)
      for (const rec of fileRecords) {
        try {
          await writeFileToArchiveDisk(archiveFolder, courseId, rec.path, rec.content, rec.mime);
          if (settings.includeHtmlQuizzesInZip && /(?:^|\/)quiz\.json$|\.quiz\.json$/i.test(rec.path) && typeof rec.content === 'string') {
            const parsedQuiz = JSON.parse(rec.content);
            const html = Exporter.buildStandaloneQuizHTML(parsedQuiz);
            const htmlPath = rec.path.replace(/\.json$/i, '.html');
            await writeFileToArchiveDisk(archiveFolder, courseId, htmlPath, html, 'text/html;charset=utf-8');
          }
        } catch (_) {}
      }

      // 3. Direct URL downloads (non-DRM .mp4 videos, cross-origin PDFs/images, course-level branding)
      const directList = Array.isArray(msg.directDownloads) ? msg.directDownloads : [];
      for (const item of directList) {
        if (!item || !item.url || !item.path) continue;
        // Skip re-downloading course-level assets (logo, cover, banner) once already archived
        if (isAlreadySavedCourseAsset(item.path, item.url, item.courseLevel)) continue;
        try {
          await downloadDirectUrlToArchiveDisk(archiveFolder, courseId, item.path, item.url);
          // Polite stagger so Firefox never drops back-to-back downloads
          await new Promise((r) => setTimeout(r, item.kind === 'video' ? 250 : 80));
        } catch (_) {}
      }
    }

    // 4. Linked Google Forms capture & re-export:
    //    - First check IndexedDB for each linked quiz slot:
    //      * If a quiz is already saved in IndexedDB (e.g., user deleted the folder on disk
    //        and clicked Download Lesson / Full Course again), re-write its `quiz.json` and
    //        `quiz.html` to disk so the folder is ALWAYS complete!
    //      * Queue capture if no quiz is saved yet, OR if opt-in auto-submit was enabled
    //        and the saved copy is still ungraded or missing some answer keys (`known < total`).
    //    - `msg.autoSubmitForms` is honored directly (authorized by the user's click before
    //      the popup auto-resets the checkbox back to OFF for safety).
    let quizFetch = null;
    if (resolvedLinkEntries.length > 0 && msg.writeToDisk !== false) {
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

        const needsCapture = !storedPayload || (useAutoSubmit && !hasFullAnswers);
        if (needsCapture) {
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
    const quizFile = linkEntry.quizFile || 'quiz_01/quiz.json';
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

    // 1. Reuse existing slot if this exact formId is already registered for this lesson
    const existingForForm = hasRealFormId && registry[formId];
    if (
      existingForForm &&
      existingForForm.courseId === lessonCtx.courseId &&
      existingForForm.moduleId === lessonCtx.moduleId &&
      existingForForm.lessonId === lessonCtx.lessonId &&
      existingForForm.quizFile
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
          if (a && a.type === 'quiz' && a.file) {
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
            const idMatch = refLessonIdMatch && normLesson.includes('/lessons/' + refLessonIdMatch[1]);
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

  async function triggerBrowserDownload(blob, filename) {
    const ext = Spec.extApi;
    if (!ext || !ext.downloads || !ext.downloads.download) {
      throw new Error('Downloads API unavailable');
    }
    const url = URL.createObjectURL(blob);
    try {
      const downloadId = await ext.downloads.download({
        url: url,
        filename: filename,
        conflictAction: 'overwrite',
        saveAs: false
      });
      setTimeout(() => URL.revokeObjectURL(url), 60000);
      return downloadId;
    } catch (err) {
      URL.revokeObjectURL(url);
      throw err;
    }
  }

  /**
   * Resolve a Wistia video ID (e.g. "1l9ggtdkvc") via Wistia's public embed JSON
   * into the best playable non-DRM MP4 URL and WebVTT caption tracks.
   *
   * Note: Wistia serves MP4 streams with `.bin` URLs — saving them with a `.mp4`
   * filename produces a standard playable MP4 video file.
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
      const assets = Array.isArray(media.assets) ? media.assets : [];

      const mp4Candidates = assets.filter((a) => {
        if (!a || !a.url) return false;
        const type = String(a.type || '').toLowerCase();
        const ext = String(a.ext || '').toLowerCase();
        const container = String(a.container || '').toLowerCase();
        const isVideo =
          type.includes('mp4') ||
          type === 'original' ||
          ext === 'mp4' ||
          ext === 'm4v' ||
          container === 'mp4';
        const isNotHls = !type.includes('m3u8') && !String(a.url).includes('.m3u8');
        const isNotThumb = !type.includes('still') && !type.includes('storyboard') && !type.includes('thumb');
        return isVideo && isNotHls && isNotThumb;
      });

      // Prefer explicit MP4 encodings first, then highest vertical resolution
      mp4Candidates.sort((a, b) => {
        const aIsMp4 = String(a.type || '').includes('mp4') ? 1 : 0;
        const bIsMp4 = String(b.type || '').includes('mp4') ? 1 : 0;
        if (aIsMp4 !== bIsMp4) return bIsMp4 - aIsMp4;
        return (b.height || 0) - (a.height || 0);
      });

      const best = mp4Candidates[0] || null;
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
            const vtt = await capResp.text();
            if (vtt && vtt.trim().startsWith('WEBVTT')) {
              captions.push({ lang: lang, url: capUrl, vtt: vtt });
            }
          }
        } catch (_) {
          // Caption fetch is optional
        }
      }

      return {
        ok: true,
        wistiaId: wistiaId,
        name: media.name || '',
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
    return ext.downloads.download({
      url: url,
      filename: cleanFilename,
      conflictAction: 'overwrite',
      saveAs: false
    });
  }

  /** Queue non-DRM MP4 downloads for every captured video lesson in an archived course. */
  async function downloadCourseVideos(courseId) {
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const preflight = await reconcileCourseArchive(courseId, archiveFolder);
    const record = preflight.record;
    if (!record || !record.manifest) {
      return { ok: false, error: 'Course not found' };
    }
    let started = 0;
    let skippedDrm = 0;
    let skippedNoMp4 = 0;

    for (const mod of (record.manifest.modules || [])) {
      for (const lesson of (mod.lessons || [])) {
        const key = mod.id + '/' + lesson.id;
        const streams = (record.streamsByLesson && record.streamsByLesson[key]) || [];
        const videoAsset = (lesson.assets || []).find((a) => a.type === 'video');

        if ((videoAsset && videoAsset.status === 'drm-protected') || streams.some((s) => s.drmProtected)) {
          skippedDrm++;
          continue;
        }

        let mp4Stream = streams.find((s) => s.kind === 'mp4' && !s.drmProtected);
        if (!mp4Stream) {
          const wistiaStream = streams.find((s) => s.wistiaId);
          if (wistiaStream) {
            const resolved = await resolveWistiaMedia(wistiaStream.wistiaId);
            if (resolved && resolved.ok && resolved.mp4Url) {
              mp4Stream = { url: resolved.mp4Url, kind: 'mp4' };
            }
          }
        }

        if (!mp4Stream || !mp4Stream.url) {
          if (videoAsset) skippedNoMp4++;
          continue;
        }

        try {
          await downloadDirectUrlToArchiveDisk(
            archiveFolder,
            record.manifest.id,
            mod.id + '/' + lesson.id + '/video.mp4',
            mp4Stream.url
          );
          started++;
          await new Promise((r) => setTimeout(r, 350));
        } catch (_) {
          skippedNoMp4++;
        }
      }
    }

    return { ok: true, started: started, skippedDrm: skippedDrm, skippedNoMp4: skippedNoMp4 };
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

  /** Build lightweight summary cards for the popup's "Courses" tab. */
  async function listCoursesSummary() {
    const all = await idbGetAll(STORE_COURSES);
    const summaries = [];
    for (const rec of all) {
      const files = await idbGetFilesByCourse(rec.id);
      const manifest = rec.manifest || {};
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

  let diskEventsWriteTimer = null;
  let lastDesktopStatus = { connected: false, channel: 'offline', checkedAt: '' };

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
   * Write the append-only SPEC v1.1 `events.jsonl` file into `<archiveFolder>/state/events.jsonl`
   * so both the upcoming Tauri Desktop App and standalone local players can read live streaks,
   * grades, and lesson completions even when no live socket/native host is open.
   */
  async function writeEventsJsonlToArchiveDisk() {
    const settings = await Spec.getSettings();
    const archiveFolder = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    const allEvents = await idbGetAll(STORE_EVENTS);
    const jsonl = Events.serializeEventsJsonl(allEvents);
    const filename = archiveFolder + '/state/events.jsonl';
    const blob = new Blob([jsonl], { type: 'application/x-ndjson;charset=utf-8' });
    await triggerBrowserDownload(blob, filename);
    return { ok: true, filename: filename, count: allEvents.length };
  }

  /** Debounce writing `state/events.jsonl` on disk so rapid bursts only write once. */
  function scheduleDiskEventsMirror() {
    if (diskEventsWriteTimer) clearTimeout(diskEventsWriteTimer);
    diskEventsWriteTimer = setTimeout(async () => {
      diskEventsWriteTimer = null;
      try {
        const settings = await Spec.getSettings();
        if (settings.syncEventsToDiskFile) {
          await writeEventsJsonlToArchiveDisk();
        }
      } catch (_) {
        // Non-fatal: IndexedDB event log remains source of truth
      }
    }, 1500);
  }

  /**
   * Append one or more `LearningEvent`s into IndexedDB (deduplicated by `dedupeKey`),
   * mirror to `<archiveFolder>/state/events.jsonl`, and flush to the Desktop App if connected.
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
              if (!settings.autoSubmitGoogleFormsForAnswers) {
                return { ok: false, error: 'Enable "Auto-submit quizzes in background" in Settings first.' };
              }
              const registry = await Spec.getLinkRegistry();
              const pending = Object.values(registry).filter(
                (e) => (!msg.courseId || e.courseId === msg.courseId) && !e.graded
              );
              enqueueAutoProgressForms(pending);
              return { ok: true, queued: pending.length };
            })()
          );
        case 'LIST_COURSES':
          return handleAsync(listCoursesSummary().then((courses) => ({ ok: true, courses: courses })));
        case 'GET_COURSE':
          return handleAsync(idbGet(STORE_COURSES, msg.courseId).then((rec) => ({ ok: true, course: rec })));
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
        case 'FLUSH_EVENTS_TO_DESKTOP':
          return handleAsync(flushEventsToDesktop());
        case 'PING_DESKTOP_APP':
          return handleAsync(
            Spec.getSettings().then(async (settings) => {
              const res = await DesktopBridge.pingDesktop(settings);
              lastDesktopStatus = Object.assign({ checkedAt: new Date().toISOString() }, res);
              return Object.assign({ ok: true }, res);
            })
          );
        case 'EXPORT_EVENTS_JSONL':
          return handleAsync(writeEventsJsonlToArchiveDisk());
        case 'GET_TRACKED_SITES':
          return handleAsync(getTrackedSites().then((sites) => ({ ok: true, trackedSites: sites })));
        case 'SET_SITE_TRACKING':
          return handleAsync(setSiteTracking(msg.origin, Boolean(msg.enabled)));
        default:
          return false;
      }
    });
  }
})();
