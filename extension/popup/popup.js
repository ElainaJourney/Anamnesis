/**
 * popup/popup.js — Toolbar popup controller for Anamnesis Archiver.
 *
 * Designed for non-technical learners ("Zero CLI"):
 *   - First launch: Friendly archive folder setup (create new or point to existing folder).
 *   - Tab 1 (Download): Two simple hero buttons — "Download Current Lesson" and
 *     "Download Full Course" — saving notes, videos, captions, images, PDFs, and quizzes
 *     into one unified SPEC v1.0 folder (`Downloads/<archiveFolder>/courses/<slug>/`).
 *   - Tab 2 (My Courses): Review archived courses, download any missing videos, fetch
 *     pending quizzes, or export a portable `.zip` backup.
 *   - Tab 3 (Quizzes & Settings): Manage bridged Google Forms, archive folder path, and
 *     opt-in settings (including the OFF-by-default background auto-submit toggle).
 *
 * AMO/CSP note: All DOM nodes are built via `createElement` + `textContent` (no `innerHTML`),
 * and no inline event handlers exist in popup.html.
 */
(function () {
  'use strict';

  const Spec = globalThis.AnamnesisSpec || window.AnamnesisSpec;
  const ext = Spec.extApi;

  // In Firefox MV3, manifest `host_permissions` start opt-in/ungranted unless
  // requested from a direct user click gesture (with zero prior `await`s).
  // Requesting these origins once lets background.js follow `forms.gle` short
  // links, fetch Google Form questions, and resolve Wistia MP4/VTT streams.
  const REQUIRED_HOST_ORIGINS = [
    'https://forms.gle/*',
    'https://docs.google.com/forms/*',
    'https://fast.wistia.com/*',
    'https://fast.wistia.net/*'
  ];

  let activeTab = null;
  let activeOrigin = '';
  let hasRequiredHostPermissions = false;

  /** Check on popup open whether Firefox has already granted our host origins. */
  async function refreshHostPermissionStatus() {
    if (!ext || !ext.permissions || !ext.permissions.contains) {
      hasRequiredHostPermissions = true;
      return true;
    }
    try {
      const granted = await ext.permissions.contains({ origins: REQUIRED_HOST_ORIGINS });
      hasRequiredHostPermissions = Boolean(granted);
    } catch (_) {
      hasRequiredHostPermissions = false;
    }
    return hasRequiredHostPermissions;
  }

  /**
   * Request host permissions synchronously inside a button click handler so Firefox
   * honors the user-input gesture. Non-fatal if declined (notes/local media still save).
   */
  async function ensureHostPermissionsOnGesture() {
    if (hasRequiredHostPermissions) return true;
    if (!ext || !ext.permissions || !ext.permissions.request) {
      hasRequiredHostPermissions = true;
      return true;
    }
    try {
      const granted = await ext.permissions.request({ origins: REQUIRED_HOST_ORIGINS });
      hasRequiredHostPermissions = Boolean(granted);
      return hasRequiredHostPermissions;
    } catch (_) {
      return false;
    }
  }

  // ===========================================================================
  // 1. Small DOM, Settings & Tab Messaging Helpers
  // ===========================================================================

  function $(id) {
    return document.getElementById(id);
  }

  function showToast(elId, message, isError) {
    const el = $(elId);
    if (!el) return;
    el.textContent = message;
    el.classList.remove('hidden', 'error');
    if (isError) el.classList.add('error');
  }

  function makeBadge(text, variant) {
    const span = document.createElement('span');
    span.className = 'badge' + (variant ? ' ' + variant : '');
    span.textContent = text;
    return span;
  }

  function updatePathPreviews(folderValue) {
    const clean = Spec.sanitizeArchiveFolder(folderValue);
    const preview = 'Downloads/' + clean + '/courses/';
    if ($('onboarding-path-preview')) $('onboarding-path-preview').textContent = preview;
    if ($('settings-path-preview')) $('settings-path-preview').textContent = preview;
    if ($('archive-strip-path')) $('archive-strip-path').textContent = 'Saving to: ' + preview;
  }

  /**
   * Send a message to a content script in `tabId`.
   * Uses Firefox's Promise API when available (never passing a callback arg to `browser.*`).
   */
  async function sendTabMessage(tabId, message) {
    try {
      if (Spec.isBrowserPromiseApi) {
        const reply = await ext.tabs.sendMessage(tabId, message);
        return reply || { ok: false, error: 'Empty response from content script' };
      }
      return await new Promise((resolve) => {
        ext.tabs.sendMessage(tabId, message, (reply) => {
          if (ext.runtime.lastError) {
            resolve({ ok: false, error: ext.runtime.lastError.message });
          } else {
            resolve(reply || { ok: false, error: 'Empty response from content script' });
          }
        });
      });
    } catch (err) {
      return { ok: false, error: err ? err.message : String(err) };
    }
  }

  async function getActiveTab() {
    const tabs = await ext.tabs.query({ active: true, currentWindow: true });
    return tabs && tabs[0] ? tabs[0] : null;
  }

  /**
   * Inject shared libs + Thinkific adapter on-demand using `activeTab` permission.
   * IMPORTANT (Firefox): Leading `/` is required because `scripting.executeScript`
   * resolves relative paths against the calling page (`popup/popup.html`), NOT
   * the extension root!
   */
  async function injectThinkificAdapter(tabId) {
    await ext.scripting.executeScript({
      target: { tabId: tabId },
      files: ['/lib/spec.js', '/lib/html-to-md.js', '/adapters/thinkific.js']
    });
  }

  async function injectKhanAcademyAdapter(tabId) {
    await ext.scripting.executeScript({
      target: { tabId: tabId },
      files: ['/lib/spec.js', '/lib/html-to-md.js', '/adapters/khan-academy.js']
    });
  }

  async function savePartialSettings(patch) {
    const current = await Spec.getSettings();
    const merged = Object.assign({}, current, patch);
    await Spec.storageSet(Spec.STORAGE_KEYS.SETTINGS, merged);
    updatePathPreviews(merged.archiveFolder);
    return merged;
  }

  // ===========================================================================
  // 2. First-Launch Onboarding & Tab Navigation
  // ===========================================================================

  function openImportFolderTab() {
    if (ext && ext.tabs && ext.tabs.create && ext.runtime && ext.runtime.getURL) {
      ext.tabs.create({ url: ext.runtime.getURL('import/import.html') });
      window.close();
    }
  }

  function formatDiscoveredCourseNames(list) {
    const names = (Array.isArray(list) ? list : []).slice(0, 4).map((c) => c.id);
    return names.join(', ') + (list.length > 4 ? (' (+' + (list.length - 4) + ' more)') : '');
  }

  function showOnboarding(currentFolder, discoveryState) {
    $('onboarding-view').classList.remove('hidden');
    $('main-view').classList.add('hidden');
    $('onboarding-folder-input').value = Spec.sanitizeArchiveFolder(currentFolder);
    updatePathPreviews(currentFolder);

    const box = $('onboarding-discovery-box');
    const unindexed = discoveryState && Array.isArray(discoveryState.unindexedCourses)
      ? discoveryState.unindexedCourses
      : [];
    if (box && unindexed.length > 0) {
      box.classList.remove('hidden');
      if ($('onboarding-discovery-title')) {
        $('onboarding-discovery-title').textContent =
          'Found ' + unindexed.length + ' existing course(s) in Downloads!';
      }
      if ($('onboarding-discovery-copy')) {
        $('onboarding-discovery-copy').textContent =
          'Detected: ' + formatDiscoveredCourseNames(unindexed) +
          '. Import your folder to restore syllabus, video status & saved quiz answers.';
      }
    } else if (box) {
      box.classList.add('hidden');
    }
  }

  function showMainView(currentFolder) {
    $('onboarding-view').classList.add('hidden');
    $('main-view').classList.remove('hidden');
    updatePathPreviews(currentFolder);
  }

  function bindOnboarding() {
    const input = $('onboarding-folder-input');
    input.addEventListener('input', () => updatePathPreviews(input.value));

    if ($('btn-onboarding-import')) {
      $('btn-onboarding-import').addEventListener('click', openImportFolderTab);
    }

    $('btn-complete-onboarding').addEventListener('click', async () => {
      // Request host permissions on the very first onboarding click while user gesture is active
      await ensureHostPermissionsOnGesture();
      const folder = Spec.sanitizeArchiveFolder(input.value);
      await savePartialSettings({ archiveSetupComplete: true, archiveFolder: folder });
      showMainView(folder);
      inspectCurrentTab();
    });

    $('btn-change-folder').addEventListener('click', () => {
      // Jump straight to the Archive Folder section in Quizzes & Settings
      switchTab('bridge');
      $('settings-folder-input').focus();
    });

    if ($('btn-desktop-pill')) {
      $('btn-desktop-pill').addEventListener('click', () => switchTab('bridge'));
    }
  }

  /** Fetch live retroactive streak & desktop queue status from background.js and update header strip. */
  async function refreshStreakStrip() {
    const res = await Spec.sendRuntimeMessage({ type: 'GET_STREAK_SUMMARY' });
    if (!res || !res.ok || !res.stats) return null;
    const s = res.stats;
    const parts = [
      (s.currentStreak > 0 ? '🔥 ' : '') + s.currentStreak + '-day streak',
      s.completedLessonsCount + ' lesson' + (s.completedLessonsCount === 1 ? '' : 's')
    ];
    if (typeof s.averageQuizScore === 'number') {
      parts.push(Math.round(s.averageQuizScore * 100) + '% quiz avg');
    }
    if ($('streak-strip-text')) {
      $('streak-strip-text').textContent = parts.join(' · ');
    }
    if ($('btn-desktop-pill')) {
      const desktop = res.desktop || {};
      if (desktop.connected) {
        $('btn-desktop-pill').textContent = 'Desktop: Synced ✓';
      } else if (res.pendingDesktopSync > 0) {
        $('btn-desktop-pill').textContent = 'Desktop Queue (' + res.pendingDesktopSync + ')';
      } else {
        $('btn-desktop-pill').textContent = 'Desktop Sync';
      }
    }
    return res;
  }

  function switchTab(target) {
    document.querySelectorAll('.tab-btn').forEach((b) => {
      b.classList.toggle('active', b.getAttribute('data-tab') === target);
    });
    document.querySelectorAll('.tab-panel').forEach((panel) => {
      panel.classList.toggle('active', panel.id === 'tab-' + target);
    });
    if (target === 'archive') renderCoursesTab();
    if (target === 'bridge') renderBridgeTab();
  }

  function initTabs() {
    document.querySelectorAll('.tab-btn').forEach((btn) => {
      btn.addEventListener('click', () => switchTab(btn.getAttribute('data-tab')));
    });
  }

  // ===========================================================================
  // 3. Tab 1: Download (Current Page Inspection & One-Click Actions)
  // ===========================================================================

  function renderStreamsList(streams) {
    const card = $('page-streams-card');
    const list = $('page-streams-list');
    list.textContent = '';

    if (!streams || streams.length === 0) {
      card.classList.add('hidden');
      return;
    }

    card.classList.remove('hidden');
    streams.forEach((s) => {
      const li = document.createElement('li');
      const prefix = '[' + String(s.kind || 'media').toUpperCase() + (s.drmProtected ? ' · DRM' : '') + '] ';
      li.textContent = prefix + s.url;
      list.appendChild(li);
    });
  }

  async function inspectCurrentTab() {
    activeTab = await getActiveTab();
    const platformLabel = $('page-platform-label');
    const urlLabel = $('page-url-label');
    const badges = $('page-badges');
    badges.textContent = '';
    $('thinkific-actions').classList.add('hidden');
    $('gforms-actions').classList.add('hidden');
    $('unsupported-actions').classList.add('hidden');

    if (!activeTab || !activeTab.url || !/^https?:\/\//i.test(activeTab.url)) {
      platformLabel.textContent = 'Open a Course Page to Begin';
      urlLabel.textContent = '';
      $('unsupported-actions').classList.remove('hidden');
      return;
    }

    // Case A: Google Forms quiz
    if (Spec.isGoogleFormsUrl(activeTab.url)) {
      platformLabel.textContent = 'Google Forms Quiz';
      urlLabel.textContent = activeTab.title || activeTab.url;
      $('gforms-actions').classList.remove('hidden');
      const status = await sendTabMessage(activeTab.id, { type: 'GFORMS_GET_STATUS' });
      if (status && status.ok) {
        if (status.title) urlLabel.textContent = status.title;
        const modeLabel = status.mode === 'viewscore'
          ? 'Answer Key Ready'
          : (status.mode === 'formResponse' ? 'Submitted' : 'Taking Quiz');
        badges.appendChild(makeBadge(modeLabel, status.mode === 'viewscore' ? 'ok' : ''));
        if (status.linkEntry) {
          badges.appendChild(makeBadge('Part of: ' + status.linkEntry.courseTitle, 'ok'));
          $('gforms-info-text').textContent =
            'Linked to "' + status.linkEntry.lessonTitle + '" in "' + status.linkEntry.courseTitle +
            '". Viewing your score automatically saves this quiz straight into that lesson\'s folder.';
        } else {
          badges.appendChild(makeBadge('Standalone Quiz', ''));
        }
      }
      return;
    }

    // Case A2: Khan Academy course / video / article / exercise / CS challenge
    if (Spec.isKhanAcademyUrl && Spec.isKhanAcademyUrl(activeTab.url)) {
      try {
        await injectKhanAcademyAdapter(activeTab.id);
        const res = await sendTabMessage(activeTab.id, { type: 'KHAN_INSPECT' });
        if (res && res.ok && res.info) {
          platformLabel.textContent = res.info.title || 'Khan Academy Lesson';
          urlLabel.textContent = 'Khan Academy Ready (CC BY-NC-SA 4.0)';
          badges.appendChild(makeBadge('Khan Academy', 'ok'));
          if (res.info.isVideo) badges.appendChild(makeBadge('Kolibri Offline Video', 'ok'));
          if (res.info.isExercise) badges.appendChild(makeBadge('Perseus Exercises', 'ok'));
          if (res.info.isChallenge || res.hasChallenge) badges.appendChild(makeBadge('Coding Challenge', 'ok'));
          if (res.hasTranscript) badges.appendChild(makeBadge('Transcript', 'ok'));
          $('thinkific-actions').classList.remove('hidden');
          return;
        }
      } catch (err) {
        platformLabel.textContent = 'Could Not Inspect Khan Academy Page';
        urlLabel.textContent = err ? err.message : String(err);
        $('unsupported-actions').classList.remove('hidden');
        return;
      }
    }

    // Case B: Any http/https course page (inject Thinkific adapter via activeTab)
    try {
      await injectThinkificAdapter(activeTab.id);
      const res = await sendTabMessage(activeTab.id, { type: 'THINKIFIC_INSPECT' });

      if (res && res.ok && res.info) {
        platformLabel.textContent = res.info.title || (res.info.isThinkific ? 'Thinkific Course' : 'Course Page');
        urlLabel.textContent = res.info.isThinkific ? 'Thinkific Course Ready to Save' : activeTab.url;

        if (res.info.isThinkific) badges.appendChild(makeBadge('Thinkific Course', 'ok'));
        if (res.drmDetected) badges.appendChild(makeBadge('DRM Video (Text & Quiz Only)', 'err'));
        else if ((res.wistiaIds && res.wistiaIds.length > 0) || (res.streams || []).some((s) => ['mp4', 'hls'].includes(s.kind))) {
          badges.appendChild(makeBadge('Video Included', 'ok'));
        }
        if (res.hasTranscript) badges.appendChild(makeBadge('Transcript', 'ok'));
        if (res.gformsOnPage && res.gformsOnPage.length > 0) {
          badges.appendChild(makeBadge(res.gformsOnPage.length + ' Linked Quiz(zes)', 'ok'));
        }
        if (res.pdfsOnPage && res.pdfsOnPage.length > 0) {
          badges.appendChild(makeBadge(res.pdfsOnPage.length + ' PDF(s)', ''));
        }
        if (res.audiosOnPage && res.audiosOnPage.length > 0) {
          badges.appendChild(makeBadge(res.audiosOnPage.length + ' Audio(s)', 'ok'));
        }

        $('thinkific-actions').classList.remove('hidden');
        renderStreamsList(res.streams || []);

        // Show per-site automatic streak tracking toggle for this Thinkific origin
        try {
          activeOrigin = new URL(activeTab.url).origin;
          const host = new URL(activeTab.url).hostname;
          const trackedRes = await Spec.sendRuntimeMessage({ type: 'GET_TRACKED_SITES' });
          const tracked = (trackedRes && trackedRes.ok && Array.isArray(trackedRes.trackedSites))
            ? trackedRes.trackedSites
            : [];
          if ($('track-site-host')) $('track-site-host').textContent = host;
          if ($('opt-track-current-site')) $('opt-track-current-site').checked = tracked.includes(activeOrigin);
          if ($('site-tracking-card')) $('site-tracking-card').classList.remove('hidden');
        } catch (_) {}
      } else {
        platformLabel.textContent = 'Could Not Inspect Page';
        urlLabel.textContent = activeTab.url;
        if (res && res.error) badges.appendChild(makeBadge(res.error, 'err'));
        $('unsupported-actions').classList.remove('hidden');
      }
    } catch (err) {
      platformLabel.textContent = 'Cannot Archive This Page';
      urlLabel.textContent = err ? err.message : String(err);
      $('unsupported-actions').classList.remove('hidden');
    }
  }

  function setThinkificButtonsDisabled(disabled) {
    if ($('btn-archive-lesson')) $('btn-archive-lesson').disabled = disabled;
    if ($('btn-scan-full')) $('btn-scan-full').disabled = disabled;
    if ($('btn-scan-syllabus')) $('btn-scan-syllabus').disabled = disabled;
  }

  /**
   * Synchronize the popup progress box & download buttons with `background.js`'s
   * persistent `activeDownloadJob` so closing and reopening the popup NEVER hides
   * active work or lets the learner accidentally trigger a duplicate download!
   */
  function applyActiveJobUi(job, showRecentCompletion) {
    const box = $('scan-progress-box');
    const txt = $('scan-progress-text');
    const fill = $('scan-progress-fill');

    if (job && job.active) {
      setThinkificButtonsDisabled(true);
      if (box) box.classList.remove('hidden');
      if (txt) txt.textContent = job.statusText || job.label || 'Working in background...';
      if (fill) fill.style.width = Math.max(5, Math.min(99, Number(job.percent || 10))) + '%';
      return;
    }

    setThinkificButtonsDisabled(false);
    if (box) box.classList.add('hidden');
    if (
      showRecentCompletion &&
      job &&
      !job.active &&
      job.resultText &&
      job.finishedAt &&
      Date.now() - Number(job.finishedAt) < 5 * 60 * 1000
    ) {
      showToast('page-toast', job.resultText, Boolean(job.isError));
    }
  }

  async function syncActiveJobFromBackground(showRecentCompletion) {
    const res = await Spec.sendRuntimeMessage({ type: 'GET_ACTIVE_JOB' });
    if (res && res.ok) {
      applyActiveJobUi(res.job || null, showRecentCompletion);
    }
  }

  let autoSubmitArmed = false;

  /** Keep both Auto-Progress checkboxes & the Resume button synced in memory (never left armed across sessions!). */
  function setAutoSubmitArmed(armed) {
    autoSubmitArmed = Boolean(armed);
    if ($('opt-auto-submit-quick')) $('opt-auto-submit-quick').checked = autoSubmitArmed;
    if ($('opt-auto-submit')) $('opt-auto-submit').checked = autoSubmitArmed;
    if ($('btn-auto-submit-forms')) $('btn-auto-submit-forms').classList.toggle('hidden', !autoSubmitArmed);
  }

  /** Reset the opt-in View Score auto-progress toggle back to OFF after an export so nobody leaves it on by mistake. */
  async function resetAutoSubmitToggleAfterExport() {
    setAutoSubmitArmed(false);
    await savePartialSettings({ autoSubmitGoogleFormsForAnswers: false });
  }

  function bindThinkificButtons() {
    // Hero Button 1: Download Current Lesson (notes + images + video + captions + PDFs + quiz links)
    // Note: Do NOT call `permissions.request()` here — in Firefox, opening a permission
    // doorhanger immediately closes the popup window before the download starts!
    // background.js handles ungranted `forms.gle` permissions seamlessly via its
    // read-only hidden-tab fallback.
    $('btn-archive-lesson').addEventListener('click', async () => {
      if (!activeTab) return;
      setThinkificButtonsDisabled(true);
      showToast('page-toast', 'Downloading lesson files & linked quizzes into your archive folder...');
      try {
        const settings = await Spec.getSettings();
        const useAutoSubmit = Boolean(autoSubmitArmed);
        // Immediately auto-reset the checkbox back to OFF for safety after capturing the flag
        if (useAutoSubmit) {
          await resetAutoSubmitToggleAfterExport();
        }
        const isKhan = Boolean(Spec.isKhanAcademyUrl && Spec.isKhanAcademyUrl(activeTab.url));
        const res = await sendTabMessage(activeTab.id, {
          type: isKhan ? 'KHAN_ARCHIVE_LESSON' : 'THINKIFIC_ARCHIVE_LESSON',
          options: {
            writeToDisk: true,
            downloadVideos: settings.downloadVideosAutomatically,
            bundlePdfs: settings.bundlePdfsInZip,
            autoSubmitForms: useAutoSubmit
          }
        });
        if (res && res.ok) {
          const parts = [];
          if (res.videosQueued) parts.push(res.videosQueued + ' video');
          if (res.audiosSaved) parts.push(res.audiosSaved + ' audio(s)');
          if (res.pdfsSaved) parts.push(res.pdfsSaved + ' PDF(s)');
          if (res.nativeQuizzesSaved) parts.push(res.nativeQuizzesSaved + ' native quiz(zes)');
          if (res.imagesSaved) parts.push(res.imagesSaved + ' image(s)');
          if (res.hasTranscript) parts.push('transcript');
          if (res.gformsLinked) {
            const qf = res.quizFetch;
            if (qf && qf.queuedAutoSubmit) {
              parts.push(qf.queuedAutoSubmit + ' quiz(zes) auto-capturing in background');
            } else if (qf && qf.gradedFetched > 0) {
              parts.push(qf.gradedFetched + '/' + qf.total + ' quiz(zes) saved with answer key');
            } else if (qf && qf.fetched > 0) {
              parts.push(qf.fetched + '/' + qf.total + ' quiz(zes) saved');
            } else if (qf && qf.failed > 0) {
              const firstErr = (qf.details && qf.details[0] && (qf.details[0].error || qf.details[0].status)) || 'could not load';
              parts.push('0/' + qf.total + ' quiz saved (' + firstErr + ')');
            } else {
              parts.push(res.gformsLinked + ' linked quiz(zes) already synced');
            }
          }
          showToast(
            'page-toast',
            'Saved "' + res.lessonTitle + '" to Downloads/' + (res.diskPath || '') +
              (parts.length ? ' (' + parts.join(', ') + ')' : '') + '.'
          );
        } else {
          showToast('page-toast', 'Download failed: ' + ((res && res.error) || 'Unknown error'), true);
        }
      } finally {
        await syncActiveJobFromBackground(false);
      }
    });

    // Hero Button 2: Download Full Course (entire syllabus + all lesson files & videos into SPEC tree)
    $('btn-scan-full').addEventListener('click', async () => {
      if (!activeTab) return;
      setThinkificButtonsDisabled(true);
      $('scan-progress-box').classList.remove('hidden');
      $('scan-progress-text').textContent = 'Reading course outline...';
      $('scan-progress-fill').style.width = '5%';

      try {
        const settings = await Spec.getSettings();
        const useAutoSubmit = Boolean(autoSubmitArmed);
        // Immediately auto-reset the checkbox back to OFF for safety after capturing the flag
        if (useAutoSubmit) {
          await resetAutoSubmitToggleAfterExport();
        }
        const isKhan = Boolean(Spec.isKhanAcademyUrl && Spec.isKhanAcademyUrl(activeTab.url));
        const res = await sendTabMessage(activeTab.id, {
          type: isKhan ? 'KHAN_SCAN_FULL_COURSE' : 'THINKIFIC_SCAN_FULL_COURSE',
          options: {
            writeToDisk: true,
            downloadVideos: settings.downloadVideosAutomatically,
            bundlePdfs: settings.bundlePdfsInZip,
            autoSubmitForms: useAutoSubmit
          }
        });
        if (res && res.ok) {
          showToast(
            'page-toast',
            (res.cancelled ? 'Stopped early: ' : 'Course downloaded to Downloads/' + (res.diskPath || '') + ': ') +
              res.lessonsArchived + '/' + res.lessonsTotal + ' lessons, ' +
              res.videosQueued + ' video(s), ' +
              (res.audiosSaved ? res.audiosSaved + ' audio(s), ' : '') +
              (res.pdfsSaved ? res.pdfsSaved + ' PDF(s), ' : '') +
              res.imagesSaved + ' image(s), ' +
              (res.nativeQuizzesSaved ? res.nativeQuizzesSaved + ' Thinkific quiz(zes), ' : '') +
              res.gformsLinked + ' linked quiz(zes)' +
              (res.drmCount ? ' (' + res.drmCount + ' DRM video skipped)' : '') + '.'
          );
        } else {
          showToast('page-toast', 'Course download failed: ' + ((res && res.error) || 'Unknown error'), true);
        }
      } finally {
        await syncActiveJobFromBackground(false);
      }
    });

    // Advanced: Save Course Outline Only
    $('btn-scan-syllabus').addEventListener('click', async () => {
      if (!activeTab) return;
      setThinkificButtonsDisabled(true);
      showToast('page-toast', 'Saving course outline (course.json)...');
      try {
        const isKhan = Boolean(Spec.isKhanAcademyUrl && Spec.isKhanAcademyUrl(activeTab.url));
        const res = await sendTabMessage(activeTab.id, { type: isKhan ? 'KHAN_SCAN_SYLLABUS' : 'THINKIFIC_SCAN_SYLLABUS' });
        if (res && res.ok) {
          showToast(
            'page-toast',
            'Outline saved: "' + res.courseTitle + '" (' + res.modulesCount + ' modules, ' + res.lessonsCount + ' lessons).'
          );
        } else {
          showToast('page-toast', 'Outline scan failed: ' + ((res && res.error) || 'Unknown error'), true);
        }
      } finally {
        setThinkificButtonsDisabled(false);
      }
    });

    $('btn-cancel-scan').addEventListener('click', async () => {
      if ($('scan-progress-text')) $('scan-progress-text').textContent = 'Stopping...';
      await Spec.sendRuntimeMessage({
        type: 'CANCEL_DOWNLOAD_JOB',
        tabId: activeTab ? activeTab.id : null
      });
    });

    // Per-site opt-in automatic streak & completion tracking (requests permission ONLY for this origin!)
    if ($('opt-track-current-site')) {
      $('opt-track-current-site').addEventListener('change', async () => {
        const checkbox = $('opt-track-current-site');
        if (!activeOrigin || !activeTab) return;
        const wantEnable = checkbox.checked;
        if (wantEnable) {
          let granted = true;
          if (ext && ext.permissions && ext.permissions.request) {
            try {
              granted = await ext.permissions.request({ origins: [activeOrigin + '/*'] });
            } catch (_) {
              granted = false;
            }
          }
          if (!granted) {
            checkbox.checked = false;
            showToast('page-toast', 'Site permission was declined — automatic streak tracking stays off.', true);
            return;
          }
          await Spec.sendRuntimeMessage({ type: 'SET_SITE_TRACKING', origin: activeOrigin, enabled: true });
          // Inject the lightweight tracker immediately into the active tab so tracking begins right away
          try {
            await ext.scripting.executeScript({
              target: { tabId: activeTab.id },
              files: ['/lib/spec.js', '/lib/events.js', '/adapters/thinkific-tracker.js']
            });
          } catch (_) {}
          showToast('page-toast', 'Automatic streak & progress tracking enabled for ' + new URL(activeOrigin).hostname + '!');
        } else {
          await Spec.sendRuntimeMessage({ type: 'SET_SITE_TRACKING', origin: activeOrigin, enabled: false });
          showToast('page-toast', 'Automatic tracking disabled for ' + new URL(activeOrigin).hostname + '.');
        }
        refreshStreakStrip();
      });
    }
  }

  // ===========================================================================
  // 4. Tab 2: My Courses
  // ===========================================================================

  async function renderCoursesTab() {
    const list = $('courses-list');
    const empty = $('courses-empty');
    list.textContent = '';

    const [res, scanState] = await Promise.all([
      Spec.sendRuntimeMessage({ type: 'LIST_COURSES' }),
      Spec.sendRuntimeMessage({ type: 'GET_LIBRARY_SCAN_STATE' }).catch(() => null)
    ]);
    const courses = (res && res.ok && Array.isArray(res.courses)) ? res.courses : [];

    // Show Layer 2 disk discovery banner if existing course folders weren't imported yet
    const banner = $('disk-discovery-banner');
    const unindexed = scanState && Array.isArray(scanState.unindexedCourses)
      ? scanState.unindexedCourses
      : [];
    if (banner && unindexed.length > 0) {
      banner.classList.remove('hidden');
      if ($('disk-discovery-title')) {
        $('disk-discovery-title').textContent =
          'Found ' + unindexed.length + ' existing course folder(s) on disk';
      }
      if ($('disk-discovery-copy')) {
        $('disk-discovery-copy').textContent =
          'Not yet indexed in this Firefox profile: ' + formatDiscoveredCourseNames(unindexed) +
          '. Import your folder to restore quizzes & skip re-downloading videos.';
      }
    } else if (banner) {
      banner.classList.add('hidden');
    }

    if (courses.length === 0) {
      empty.classList.remove('hidden');
      return;
    }
    empty.classList.add('hidden');

    courses.forEach((c) => {
      const card = document.createElement('div');
      card.className = 'card';

      const title = document.createElement('div');
      title.className = 'card-title';
      title.textContent = c.title;
      card.appendChild(title);

      const meta = document.createElement('div');
      meta.className = 'card-meta';
      meta.textContent = c.modulesCount + ' modules · ' + c.lessonsCount + ' lessons · ' + c.filesCount + ' saved files';
      card.appendChild(meta);

      const badges = document.createElement('div');
      badges.className = 'badge-row';
      if (c.pendingQuizzes > 0) badges.appendChild(makeBadge(c.pendingQuizzes + ' quiz(zes) waiting', 'warn'));
      else badges.appendChild(makeBadge('All quizzes synced', 'ok'));
      if (c.drmAssets > 0) badges.appendChild(makeBadge(c.drmAssets + ' DRM video(s)', 'err'));
      card.appendChild(badges);

      const btnRow = document.createElement('div');
      btnRow.className = 'btn-row';

      const zipBtn = document.createElement('button');
      zipBtn.className = 'btn tiny primary';
      zipBtn.textContent = 'Export Backup (.zip)';
      zipBtn.addEventListener('click', async () => {
        zipBtn.disabled = true;
        showToast('archive-toast', 'Building portable ZIP backup...');
        const exp = await Spec.sendRuntimeMessage({ type: 'EXPORT_COURSE_ZIP', courseId: c.id });
        zipBtn.disabled = false;
        if (exp && exp.ok) {
          showToast('archive-toast', 'Saved backup: ' + exp.filename + ' (' + exp.entryCount + ' files).');
        } else {
          showToast('archive-toast', 'Backup failed: ' + ((exp && exp.error) || 'Unknown error'), true);
        }
      });
      btnRow.appendChild(zipBtn);

      if (c.streamCount > 0) {
        const vidBtn = document.createElement('button');
        vidBtn.className = 'btn tiny secondary';
        vidBtn.textContent = 'Repair / Get Missing Videos';
        vidBtn.addEventListener('click', async () => {
          vidBtn.disabled = true;
          showToast('archive-toast', 'Scanning for missing or broken videos...');
          const vRes = await Spec.sendRuntimeMessage({ type: 'DOWNLOAD_COURSE_VIDEOS', courseId: c.id });
          vidBtn.disabled = false;
          if (vRes && vRes.ok) {
            if (vRes.started === 0) {
              showToast(
                'archive-toast',
                'All ' + (vRes.skippedValid || 0) + ' video(s) already valid on disk' +
                  (vRes.pdfsRepaired ? ' (backfilled ' + vRes.pdfsRepaired + ' PDF/audio file(s))' : '') +
                  (vRes.cleanedBroken ? ' (cleaned ' + vRes.cleanedBroken + ' broken stub)' : '') +
                  (vRes.skippedDrm ? ' (' + vRes.skippedDrm + ' DRM skipped)' : '') + '.'
              );
            } else {
              const notes = [];
              if (vRes.pdfsRepaired) notes.push('backfilled ' + vRes.pdfsRepaired + ' PDF/audio');
              if (vRes.cleanedBroken) notes.push('cleaned ' + vRes.cleanedBroken + ' broken');
              if (vRes.skippedValid) notes.push(vRes.skippedValid + ' already valid');
              if (vRes.skippedDrm) notes.push(vRes.skippedDrm + ' DRM skipped');
              showToast(
                'archive-toast',
                'Queued ' + vRes.started + ' missing/broken video(s) (2 at a time)' +
                  (notes.length ? ' — ' + notes.join(', ') : '') + '.'
              );
            }
          } else {
            showToast('archive-toast', 'Video download failed.', true);
          }
        });
        btnRow.appendChild(vidBtn);
      }

      if (c.pendingQuizzes > 0) {
        const fetchBtn = document.createElement('button');
        fetchBtn.className = 'btn tiny accent';
        fetchBtn.textContent = 'Fetch Pending Quizzes';
        fetchBtn.addEventListener('click', async () => {
          await ensureHostPermissionsOnGesture();
          fetchBtn.disabled = true;
          showToast('archive-toast', 'Fetching linked Google Forms...');
          const fRes = await Spec.sendRuntimeMessage({ type: 'AUTO_FETCH_LINKED_FORMS', courseId: c.id });
          fetchBtn.disabled = false;
          if (fRes && fRes.ok && fRes.results) {
            showToast(
              'archive-toast',
              'Saved ' + fRes.results.fetched + '/' + fRes.results.total + ' quiz(zes) into your course folder.'
            );
            renderCoursesTab();
          } else {
            showToast('archive-toast', 'Fetch failed.', true);
          }
        });
        btnRow.appendChild(fetchBtn);
      }

      const delBtn = document.createElement('button');
      delBtn.className = 'btn tiny danger';
      delBtn.textContent = 'Remove';
      delBtn.addEventListener('click', async () => {
        await Spec.sendRuntimeMessage({ type: 'DELETE_COURSE', courseId: c.id });
        renderCoursesTab();
        showToast('archive-toast', 'Removed "' + c.title + '" from extension index (files on disk are untouched).');
      });
      btnRow.appendChild(delBtn);

      card.appendChild(btnRow);
      list.appendChild(card);
    });
  }

  // ===========================================================================
  // 5. Tab 3: Linked Quizzes & Settings
  // ===========================================================================

  async function renderBridgeTab() {
    const list = $('bridge-list');
    const empty = $('bridge-empty');
    list.textContent = '';

    const [registry, settings, streakRes, trackedRes] = await Promise.all([
      Spec.getLinkRegistry(),
      Spec.getSettings(),
      refreshStreakStrip(),
      Spec.sendRuntimeMessage({ type: 'GET_TRACKED_SITES' })
    ]);

    $('settings-folder-input').value = Spec.sanitizeArchiveFolder(settings.archiveFolder);
    updatePathPreviews(settings.archiveFolder);
    $('opt-download-videos').checked = Boolean(settings.downloadVideosAutomatically);
    $('opt-auto-capture').checked = Boolean(settings.autoCaptureLinkedForms);
    $('opt-bundle-pdfs').checked = Boolean(settings.bundlePdfsInZip);
    $('opt-include-html').checked = Boolean(settings.includeHtmlQuizzesInZip);
    if ($('opt-track-streaks')) $('opt-track-streaks').checked = settings.trackActivityForStreaks !== false;
    if ($('opt-sync-events-disk')) $('opt-sync-events-disk').checked = settings.syncEventsToDiskFile !== false;
    setAutoSubmitArmed(autoSubmitArmed);

    // Render Desktop App & Streak Sync summary
    if (streakRes && streakRes.stats && $('desktop-stats-summary') && $('desktop-badges')) {
      const s = streakRes.stats;
      const summaryParts = [
        'Current streak: ' + s.currentStreak + 'd (best: ' + s.longestStreak + 'd)',
        s.completedLessonsCount + ' completed lesson(s)',
        s.quizCount + ' graded quiz(zes)' + (typeof s.averageQuizScore === 'number' ? ' (' + Math.round(s.averageQuizScore * 100) + '% avg)' : ''),
        s.totalEvents + ' total event(s)'
      ];
      $('desktop-stats-summary').textContent = summaryParts.join(' · ');

      const dbadges = $('desktop-badges');
      dbadges.textContent = '';
      const d = streakRes.desktop || {};
      if (d.connected) {
        dbadges.appendChild(makeBadge('Desktop Connected (' + (d.channel || 'bridge') + ')', 'ok'));
        if (d.activeUser && d.activeUser.displayName) {
          dbadges.appendChild(
            makeBadge('Profile: ' + (d.activeUser.avatarEmoji || '') + ' ' + d.activeUser.displayName, 'ok')
          );
        }
        if (d.usesDownloadsRelay) {
          dbadges.appendChild(makeBadge('Auto-Relaying Downloads -> Migrated Library', 'ok'));
        }
      } else {
        dbadges.appendChild(makeBadge('Desktop Offline (Events Queued Safely Locally)', 'warn'));
      }
      if (streakRes.pendingDesktopSync > 0) {
        dbadges.appendChild(makeBadge(streakRes.pendingDesktopSync + ' pending sync', ''));
      } else {
        dbadges.appendChild(makeBadge('Queue synced', 'ok'));
      }
    }

    // Render list of user-approved tracked Thinkific sites
    const trackedSites = (trackedRes && trackedRes.ok && Array.isArray(trackedRes.trackedSites))
      ? trackedRes.trackedSites
      : [];
    if ($('tracked-sites-wrap') && $('tracked-sites-list')) {
      $('tracked-sites-list').textContent = '';
      $('tracked-sites-wrap').classList.toggle('hidden', trackedSites.length === 0);
      trackedSites.forEach((origin) => {
        const pill = document.createElement('button');
        pill.className = 'btn tiny secondary';
        pill.textContent = origin.replace(/^https?:\/\//i, '') + ' ×';
        pill.title = 'Stop automatic streak tracking on ' + origin;
        pill.addEventListener('click', async () => {
          await Spec.sendRuntimeMessage({ type: 'SET_SITE_TRACKING', origin: origin, enabled: false });
          renderBridgeTab();
          showToast('bridge-toast', 'Stopped tracking ' + origin + '.');
        });
        $('tracked-sites-list').appendChild(pill);
      });
    }

    // Deduplicate alias keys (e.g. `short_*` + canonical `1FAIpQL*` pointing to the exact same quiz slot)
    const bySlot = new Map();
    Object.values(registry || {}).forEach((entry) => {
      if (!entry || !entry.courseId) return;
      const slotKey = entry.courseId + '/' + entry.moduleId + '/' + entry.lessonId + '/' + (entry.quizFile || 'quiz_01/quiz.json');
      const prev = bySlot.get(slotKey);
      if (!prev || (entry.graded && !prev.graded) || (entry.status === 'archived' && prev.status !== 'archived')) {
        bySlot.set(slotKey, entry);
      }
    });

    const entries = Array.from(bySlot.values());
    if (entries.length === 0) {
      empty.classList.remove('hidden');
      return;
    }
    empty.classList.add('hidden');

    entries.forEach((entry) => {
      const card = document.createElement('div');
      card.className = 'card';

      const title = document.createElement('div');
      title.className = 'card-title';
      title.textContent = entry.lessonTitle;
      card.appendChild(title);

      const meta = document.createElement('div');
      meta.className = 'card-meta';
      meta.textContent = entry.courseTitle + ' · ' + entry.moduleId + '/' + entry.lessonId + '/' + (entry.quizFile || 'quiz_01/quiz.json');
      card.appendChild(meta);

      const badges = document.createElement('div');
      badges.className = 'badge-row';
      if (entry.status === 'archived' && entry.graded) {
        badges.appendChild(makeBadge('Answers Saved', 'ok'));
      } else if (entry.isFeedback) {
        badges.appendChild(makeBadge('Feedback / Survey (Skipped)', ''));
      } else if (entry.status === 'archived' && entry.ungradedForm) {
        badges.appendChild(makeBadge('Saved (Ungraded Form)', 'ok'));
      } else if (entry.status === 'archived') {
        badges.appendChild(makeBadge('Questions Saved (Take for Answers)', 'warn'));
      } else {
        badges.appendChild(makeBadge('Waiting for Quiz', 'warn'));
      }
      if (entry.questionCount) badges.appendChild(makeBadge(entry.questionCount + ' questions', ''));
      card.appendChild(badges);

      if (entry.externalUrl) {
        const row = document.createElement('div');
        row.className = 'btn-row';
        const openBtn = document.createElement('button');
        openBtn.className = 'btn tiny secondary';
        openBtn.textContent = 'Open Quiz';
        openBtn.addEventListener('click', () => ext.tabs.create({ url: entry.externalUrl }));
        row.appendChild(openBtn);
        card.appendChild(row);
      }

      list.appendChild(card);
    });
  }

  function bindBridgeAndSettings() {
    $('btn-fetch-all-forms').addEventListener('click', async () => {
      await ensureHostPermissionsOnGesture();
      const btn = $('btn-fetch-all-forms');
      btn.disabled = true;
      showToast('bridge-toast', 'Fetching linked quiz questions...');
      const res = await Spec.sendRuntimeMessage({ type: 'AUTO_FETCH_LINKED_FORMS' });
      btn.disabled = false;
      if (res && res.ok && res.results) {
        showToast(
          'bridge-toast',
          'Saved ' + res.results.fetched + '/' + res.results.total + ' quiz(zes) into your course folder.'
        );
        renderBridgeTab();
      } else {
        showToast('bridge-toast', 'Fetch failed.', true);
      }
    });

    $('btn-auto-submit-forms').addEventListener('click', async () => {
      if (!autoSubmitArmed) return;
      await resetAutoSubmitToggleAfterExport();
      const res = await Spec.sendRuntimeMessage({ type: 'RUN_AUTO_PROGRESS_FORMS', authorized: true });
      if (res && res.ok) {
        await syncActiveJobFromBackground(false);
        const skippedNote = res.skippedAlreadyDone > 0 ? ' (skipped ' + res.skippedAlreadyDone + ' already done)' : '';
        showToast(
          'bridge-toast',
          res.queued > 0
            ? 'Resuming answer capture for ' + res.queued + ' remaining quiz(zes)' + skippedNote + '...'
            : 'All linked quizzes already have answers saved!'
        );
      } else {
        showToast('bridge-toast', (res && res.error) || 'Could not start auto-capture.', true);
      }
    });

    $('settings-folder-input').addEventListener('input', () => {
      updatePathPreviews($('settings-folder-input').value);
    });

    $('btn-save-folder').addEventListener('click', async () => {
      const folder = Spec.sanitizeArchiveFolder($('settings-folder-input').value);
      $('settings-folder-input').value = folder;
      await savePartialSettings({ archiveFolder: folder, archiveSetupComplete: true });
      showToast('bridge-toast', 'Archive folder updated to Downloads/' + folder + '/courses/');
    });

    const syncAutoSubmitToggle = (enabled, toastElId) => {
      setAutoSubmitArmed(Boolean(enabled));
      if (toastElId) {
        showToast(
          toastElId,
          autoSubmitArmed
            ? 'Auto-progress armed for your next action (will auto-reset to OFF immediately after).'
            : 'Auto-progress to View Score turned off (read-only quiz capture).'
        );
      }
    };

    const saveToggles = async () => {
      await savePartialSettings({
        downloadVideosAutomatically: $('opt-download-videos').checked,
        autoCaptureLinkedForms: $('opt-auto-capture').checked,
        bundlePdfsInZip: $('opt-bundle-pdfs').checked,
        includeHtmlQuizzesInZip: $('opt-include-html').checked,
        trackActivityForStreaks: $('opt-track-streaks') ? $('opt-track-streaks').checked : true,
        syncEventsToDiskFile: $('opt-sync-events-disk') ? $('opt-sync-events-disk').checked : true,
        // Never persist auto-submit as true across popup sessions!
        autoSubmitGoogleFormsForAnswers: false
      });
      showToast('bridge-toast', 'Settings saved.');
    };

    $('opt-download-videos').addEventListener('change', saveToggles);
    $('opt-auto-capture').addEventListener('change', saveToggles);
    $('opt-bundle-pdfs').addEventListener('change', saveToggles);
    $('opt-include-html').addEventListener('change', saveToggles);
    if ($('opt-track-streaks')) $('opt-track-streaks').addEventListener('change', saveToggles);
    if ($('opt-sync-events-disk')) $('opt-sync-events-disk').addEventListener('change', saveToggles);
    $('opt-auto-submit').addEventListener('change', () => {
      syncAutoSubmitToggle($('opt-auto-submit').checked, 'bridge-toast');
    });
    if ($('opt-auto-submit-quick')) {
      $('opt-auto-submit-quick').addEventListener('change', () => {
        syncAutoSubmitToggle($('opt-auto-submit-quick').checked, 'page-toast');
      });
    }

    // Desktop App Bridge controls (Native Messaging permission + sync + JSONL export)
    if ($('btn-connect-desktop')) {
      $('btn-connect-desktop').addEventListener('click', async () => {
        if (ext && ext.permissions && ext.permissions.request) {
          try {
            await ext.permissions.request({ permissions: ['nativeMessaging'] });
          } catch (_) {}
        }
        showToast('bridge-toast', 'Checking for Anamnesis Desktop App...');
        const ping = await Spec.sendRuntimeMessage({ type: 'PING_DESKTOP_APP' });
        if (ping && ping.connected) {
          const relaySuffix = ping.usesDownloadsRelay && ping.archiveRoot
            ? ' Auto-relaying new downloads to ' + ping.archiveRoot + '.'
            : '';
          showToast('bridge-toast', 'Connected to Anamnesis Desktop App (' + ping.channel + ')!' + relaySuffix);
          await Spec.sendRuntimeMessage({ type: 'FLUSH_EVENTS_TO_DESKTOP' });
        } else {
          showToast(
            'bridge-toast',
            'Desktop App is not running yet — open Anamnesis Desktop so events & migrated library paths sync automatically. Everything stays safely queued locally.'
          );
        }
        renderBridgeTab();
      });
    }

    if ($('btn-sync-desktop')) {
      $('btn-sync-desktop').addEventListener('click', async () => {
        showToast('bridge-toast', 'Syncing queued learning events to Desktop App...');
        const syncRes = await Spec.sendRuntimeMessage({ type: 'FLUSH_EVENTS_TO_DESKTOP' });
        if (syncRes && syncRes.ok) {
          showToast('bridge-toast', 'Synced ' + syncRes.synced + ' event(s) to Desktop App (' + (syncRes.channel || 'bridge') + ').');
        } else {
          showToast(
            'bridge-toast',
            'Desktop App offline (' + ((syncRes && syncRes.pending) || 0) + ' event(s) safely queued locally).'
          );
        }
        renderBridgeTab();
      });
    }

    if ($('btn-export-events')) {
      $('btn-export-events').addEventListener('click', async () => {
        const exp = await Spec.sendRuntimeMessage({ type: 'EXPORT_EVENTS_JSONL' });
        if (exp && exp.ok) {
          showToast('bridge-toast', 'Exported ' + exp.count + ' event(s) to Downloads/' + exp.filename);
        } else {
          showToast('bridge-toast', 'Export failed: ' + ((exp && exp.error) || 'Unknown error'), true);
        }
      });
    }

    // My Courses header & discovery controls
    if ($('btn-import-folder')) {
      $('btn-import-folder').addEventListener('click', openImportFolderTab);
    }
    if ($('btn-discovery-import')) {
      $('btn-discovery-import').addEventListener('click', openImportFolderTab);
    }
    if ($('btn-hydrate-desktop')) {
      $('btn-hydrate-desktop').addEventListener('click', async () => {
        const btn = $('btn-hydrate-desktop');
        btn.disabled = true;
        showToast('archive-toast', 'Scanning Anamnesis Desktop library folder...');
        const hRes = await Spec.sendRuntimeMessage({ type: 'HYDRATE_ARCHIVE_LIBRARY', reason: 'manual-archive-tab' });
        btn.disabled = false;
        if (hRes && hRes.ok && hRes.desktopConnected) {
          showToast(
            'archive-toast',
            'Synced ' + (hRes.hydratedCount || 0) + ' course(s) from Desktop (' +
              (hRes.restoredValidVideos || 0) + ' videos, ' +
              (hRes.restoredGradedQuizzes || 0) + ' graded quizzes).'
          );
          renderCoursesTab();
        } else {
          showToast(
            'archive-toast',
            'Anamnesis Desktop App is not running. Use "Import Folder" to scan directly from disk.',
            true
          );
        }
      });
    }

    // One-click Firefox Native Sidebar toggle in the popup header
    if ($('btn-open-sidebar')) {
      $('btn-open-sidebar').addEventListener('click', async () => {
        try {
          if (ext && ext.sidebarAction && ext.sidebarAction.toggle) {
            await ext.sidebarAction.toggle();
            window.close();
          } else if (ext && ext.sidebarAction && ext.sidebarAction.open) {
            await ext.sidebarAction.open();
            window.close();
          }
        } catch (_) {
          // Non-fatal if browser doesn't expose sidebarAction
        }
      });
    }
  }

  // ===========================================================================
  // 6. Live Scan Progress Listener & Bootstrap
  // ===========================================================================

  if (ext && ext.runtime && ext.runtime.onMessage) {
    ext.runtime.onMessage.addListener((msg) => {
      if (!msg) return;
      if (msg.type === 'JOB_STATE_UPDATED') {
        applyActiveJobUi(msg.job || null, true);
      } else if (msg.type === 'LIBRARY_HYDRATED') {
        refreshStreakStrip();
        renderCoursesTab();
        renderBridgeTab();
      } else if (msg.type === 'SCAN_PROGRESS') {
        const pct = msg.total > 0 ? Math.round((msg.current / msg.total) * 100) : 0;
        if ($('scan-progress-box')) $('scan-progress-box').classList.remove('hidden');
        if ($('scan-progress-text')) {
          $('scan-progress-text').textContent =
            'Lesson ' + msg.current + ' of ' + msg.total + ': ' + (msg.lessonTitle || '');
        }
        if ($('scan-progress-fill')) $('scan-progress-fill').style.width = pct + '%';
      }
    });
  }

  async function bootstrap() {
    initTabs();
    bindOnboarding();
    bindThinkificButtons();
    bindBridgeAndSettings();

    // Check host permission state in the background (no prompt until a user clicks)
    const [settings] = await Promise.all([
      Spec.getSettings(),
      refreshHostPermissionStatus()
    ]);
    // Safety: always start with Auto-Progress UNCHECKED when opening the popup
    setAutoSubmitArmed(false);
    if (settings.autoSubmitGoogleFormsForAnswers) {
      await savePartialSettings({ autoSubmitGoogleFormsForAnswers: false });
    }
    let effectiveSettings = settings;
    let hydrateBannerText = '';
    let discoveryState = null;

    // On a fresh install, try zero-click Desktop Bridge hydration + Downloads scan right away!
    if (!effectiveSettings.archiveSetupComplete) {
      const hydrateRes = await Spec.sendRuntimeMessage({
        type: 'HYDRATE_ARCHIVE_LIBRARY',
        reason: 'popup-onboarding'
      }).catch(() => null);
      if (hydrateRes && hydrateRes.ok) {
        discoveryState = hydrateRes;
        if (hydrateRes.hydratedCount > 0) {
          effectiveSettings = await Spec.getSettings();
          hydrateBannerText =
            'Welcome back! Synced ' + hydrateRes.hydratedCount +
            ' existing course(s) from Anamnesis Desktop.';
        }
      }
    }

    if (!effectiveSettings.archiveSetupComplete) {
      showOnboarding(effectiveSettings.archiveFolder, discoveryState);
    } else {
      showMainView(effectiveSettings.archiveFolder);
      refreshStreakStrip();
      await inspectCurrentTab();
      // Restore any in-flight or just-finished background download after inspecting the tab
      await syncActiveJobFromBackground(true);
      if (hydrateBannerText) {
        showToast('page-toast', hydrateBannerText, false);
      }
    }
  }

  bootstrap();
})();
