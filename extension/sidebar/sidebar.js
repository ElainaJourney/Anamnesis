/**
 * sidebar/sidebar.js — Live controller for the Firefox Native Sidebar (`sidebar_action`).
 *
 * Displays:
 *   1. Persistent active download monitor (stays visible while switching tabs).
 *   2. Unified study stats (streaks, lessons completed, quiz average, due FSRS cards)
 *      pulled from the Anamnesis Desktop App (`127.0.0.1:47291`) when running, or
 *      gracefully falling back to local extension IndexedDB data when offline.
 *   3. Quick Tools for the active browser tab (1-click sync, events.jsonl export,
 *      and direct lesson download on user-approved course origins).
 *   4. Friends & Accountability cards (ready for Level 1 P2P & Level 2 Freenet sync).
 *   5. My Archived Courses list with live completion progress bars.
 */
(function () {
  'use strict';

  const Spec = globalThis.AnamnesisSpec;
  const ext = Spec ? Spec.extApi : null;
  if (!Spec || !ext) return;

  // ===========================================================================
  // 1. DOM Element References
  // ===========================================================================

  const $ = (id) => document.getElementById(id);

  const elConnPill = $('connection-pill');
  const elBtnRefresh = $('btn-refresh');
  const elJobBanner = $('job-banner');
  const elJobText = $('job-text');
  const elJobFill = $('job-fill');
  const elBtnStopJob = $('btn-stop-job');

  const elTodayBadge = $('today-badge');
  const elStatStreak = $('stat-streak');
  const elStatBest = $('stat-best');
  const elStatLessons = $('stat-lessons');
  const elStatMinutes = $('stat-minutes');
  const elStatQuizAvg = $('stat-quiz-avg');
  const elStatQuizCount = $('stat-quiz-count');
  const elStatFourthLabel = $('stat-fourth-label');
  const elStatFourthValue = $('stat-fourth-value');
  const elStatFourthSub = $('stat-fourth-sub');
  const elCompanionStrip = $('companion-strip');
  const elCompanionText = $('companion-text');

  const elSyncQueueBadge = $('sync-queue-badge');
  const elActivePageTitle = $('active-page-title');
  const elActivePageHint = $('active-page-hint');
  const elBtnDownloadLesson = $('btn-download-lesson');
  const elBtnSyncDesktop = $('btn-sync-desktop');
  const elBtnExportEvents = $('btn-export-events');
  const elBtnImportFolder = $('btn-import-folder');
  const elToolsToast = $('tools-toast');

  const elFriendsCount = $('friends-count-badge');
  const elFriendsList = $('friends-list');
  const elFriendsEmpty = $('friends-empty');

  const elCoursesCount = $('courses-count-badge');
  const elCoursesList = $('courses-list');
  const elCoursesEmpty = $('courses-empty');

  const elFooterPath = $('archive-path-footer');
  const elFooterSource = $('source-footer');

  // Track the currently active Firefox tab so Quick Tools stay context-aware
  let currentActiveTab = null;
  let currentTabHasOriginPermission = false;
  let toastTimer = null;

  // ===========================================================================
  // 2. UI Helpers
  // ===========================================================================

  function showToolsToast(message, isError) {
    if (!elToolsToast) return;
    elToolsToast.textContent = String(message || '');
    elToolsToast.classList.remove('hidden', 'error');
    if (isError) elToolsToast.classList.add('error');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      elToolsToast.classList.add('hidden');
    }, 4500);
  }

  /** Render the sticky active download job banner whenever a course/lesson/quiz job is running. */
  function renderActiveJob(job) {
    if (!job || !job.active) {
      elJobBanner.classList.add('hidden');
      return;
    }
    elJobBanner.classList.remove('hidden');
    elJobText.textContent = job.statusText || job.label || 'Archiving in progress...';
    const pct = typeof job.percent === 'number' ? Math.max(4, Math.min(100, job.percent)) : 12;
    elJobFill.style.width = pct + '%';
  }

  /** Render the Desktop App vs Local Mode stats snapshot into all 4 sidebar cards. */
  function renderSnapshot(snap) {
    if (!snap || !snap.ok) return;

    // 1. Connection status pill & footer
    if (snap.desktopConnected) {
      elConnPill.textContent = 'Desktop Connected';
      elConnPill.className = 'conn-pill connected';
      elFooterSource.textContent = snap.appVersion ? ('Desktop v' + snap.appVersion) : 'Desktop Sync';
    } else {
      elConnPill.textContent = 'Local Mode';
      elConnPill.className = 'conn-pill offline';
      elFooterSource.textContent = 'Local Archive';
    }
    elFooterPath.textContent = snap.archiveRoot || ('Downloads/' + (snap.archiveFolder || 'Anamnesis'));
    elFooterPath.title = elFooterPath.textContent;

    // 2. Study stats (unified schema shared by Rust `StreakSummary` & JS `computeStreakStats`)
    const stats = snap.stats || {};
    const curStreak = Number(stats.currentStreak || 0);
    const bestStreak = Number(stats.longestStreak || 0);
    const lessonsDone = Number(stats.completedLessonsCount || 0);
    const studyMin = Number(stats.totalStudyMinutes || 0);
    const quizCount = Number(stats.quizCount || 0);
    const avgScore = typeof stats.averageQuizScore === 'number' ? stats.averageQuizScore : null;
    const studiedToday = Boolean(stats.studiedToday);

    elStatStreak.textContent = curStreak + (curStreak === 1 ? ' day' : ' days');
    elStatBest.textContent = 'Best: ' + bestStreak + 'd';
    elStatLessons.textContent = String(lessonsDone);
    elStatMinutes.textContent = studyMin > 0 ? (studyMin + ' min logged') : 'Active across devices';
    elStatQuizAvg.textContent = avgScore !== null ? (Math.round(avgScore * 100) + '%') : '—';
    elStatQuizCount.textContent = quizCount + (quizCount === 1 ? ' quiz' : ' quizzes');

    if (studiedToday) {
      elTodayBadge.textContent = 'Studied today';
      elTodayBadge.className = 'pill good';
    } else if (curStreak > 0) {
      elTodayBadge.textContent = 'Keep streak alive';
      elTodayBadge.className = 'pill warn';
    } else {
      elTodayBadge.textContent = 'Ready to study';
      elTodayBadge.className = 'pill muted';
    }

    // Fourth tile adapts gracefully: live FSRS Due Cards when Desktop is connected,
    // or pending Google Form quizzes when running extension-only!
    if (snap.desktopConnected && typeof snap.dueCardsCount === 'number') {
      elStatFourthLabel.textContent = 'Due Cards';
      elStatFourthValue.textContent = String(snap.dueCardsCount);
      const totalCards = Number(snap.totalCardsCount || 0);
      elStatFourthSub.textContent = totalCards > 0
        ? (totalCards + ' cards tracked')
        : 'Ready for FSRS practice';
    } else {
      elStatFourthLabel.textContent = 'Quizzes Left';
      elStatFourthValue.textContent = String(snap.pendingQuizzesCount || 0);
      elStatFourthSub.textContent = (snap.pendingQuizzesCount || 0) > 0
        ? 'Waiting for answer keys'
        : 'All archived quizzes synced';
    }

    // Optional Loci companion note when Desktop App exposes a character from `world/loci/`
    if (snap.companion && snap.companion.name) {
      elCompanionStrip.classList.remove('hidden');
      const role = snap.companion.role ? (' (' + snap.companion.role + ')') : '';
      elCompanionText.textContent = snap.companion.name + role + ' is ready in Loci.';
    } else {
      elCompanionStrip.classList.add('hidden');
    }

    // Pending sync queue badge
    const pendingSync = Number(snap.pendingDesktopSync || 0);
    elSyncQueueBadge.textContent = pendingSync === 0 ? 'All synced' : (pendingSync + ' queued');
    elSyncQueueBadge.className = pendingSync === 0 ? 'pill good' : 'pill warn';

    // 3. Friends & Accountability cards
    renderFriends(snap.friends || []);

    // 4. Archived Courses list
    renderCourses(snap.courses || []);

    // 5. Sticky active job monitor
    renderActiveJob(snap.activeJob);
  }

  /** Render friends' streaks & activity safely via DOM APIs (zero innerHTML injection). */
  function renderFriends(friends) {
    elFriendsList.textContent = '';
    const list = Array.isArray(friends) ? friends : [];
    elFriendsCount.textContent = list.length + ' active';
    elFriendsCount.className = list.length > 0 ? 'pill good' : 'pill muted';

    if (list.length === 0) {
      elFriendsEmpty.classList.remove('hidden');
      return;
    }
    elFriendsEmpty.classList.add('hidden');

    for (const f of list) {
      const row = document.createElement('div');
      row.className = 'friend-row';

      const meta = document.createElement('div');
      meta.className = 'friend-meta';

      const name = document.createElement('div');
      name.className = 'friend-name';
      name.textContent = (f.avatarEmoji ? (f.avatarEmoji + ' ') : '') + (f.displayName || f.name || 'Study Partner');

      const status = document.createElement('div');
      status.className = 'friend-status';
      status.textContent = f.statusText || (f.studiedToday ? 'Studied today' : 'Offline');

      meta.appendChild(name);
      meta.appendChild(status);

      const rightBox = document.createElement('div');
      rightBox.className = 'friend-right';

      const streak = document.createElement('div');
      streak.className = 'friend-streak';
      const days = Number(f.currentStreak || 0);
      streak.textContent = days + 'd';

      rightBox.appendChild(streak);

      if (f.peerId) {
        const cheerBtn = document.createElement('button');
        cheerBtn.className = 'btn tiny secondary cheer-btn';
        cheerBtn.textContent = '🔥';
        cheerBtn.title = 'Send a streak cheer to ' + (f.displayName || 'friend');
        cheerBtn.addEventListener('click', async () => {
          cheerBtn.disabled = true;
          try {
            const res = await Spec.sendRuntimeMessage({
              type: 'SEND_FRIEND_CHEER',
              toPeerId: f.peerId,
              emoji: '🔥',
              message: 'Awesome streak — keep it going!'
            });
            if (res && res.ok) {
              showToolsToast('Sent 🔥 cheer to ' + (f.displayName || 'friend') + '!', false);
            } else {
              showToolsToast('Open the Desktop App to deliver cheers.', true);
            }
          } finally {
            cheerBtn.disabled = false;
          }
        });
        rightBox.appendChild(cheerBtn);
      }

      row.appendChild(meta);
      row.appendChild(rightBox);
      elFriendsList.appendChild(row);
    }
  }

  /** Render archived courses with module/lesson counts and completion progress bars. */
  function renderCourses(courses) {
    elCoursesList.textContent = '';
    const list = Array.isArray(courses) ? courses : [];
    elCoursesCount.textContent = String(list.length);

    if (list.length === 0) {
      elCoursesEmpty.classList.remove('hidden');
      return;
    }
    elCoursesEmpty.classList.add('hidden');

    for (const c of list) {
      const item = document.createElement('div');
      item.className = 'course-item';

      const totalLessons = Number(c.lessonsCount || 0);
      const completed = Math.min(totalLessons || 9999, Number(c.completedLessons || 0));
      const pct = totalLessons > 0 ? Math.round((completed / totalLessons) * 100) : 0;

      const top = document.createElement('div');
      top.className = 'course-top';

      const title = document.createElement('div');
      title.className = 'course-title';
      title.textContent = c.title || c.id || 'Untitled Course';
      title.title = title.textContent;

      const pctEl = document.createElement('div');
      pctEl.className = 'course-pct';
      pctEl.textContent = totalLessons > 0 ? (pct + '%') : '';

      top.appendChild(title);
      top.appendChild(pctEl);

      const meta = document.createElement('div');
      meta.className = 'course-meta';
      const modCount = Number(c.modulesCount || 0);
      meta.textContent =
        completed + '/' + totalLessons + ' lessons' +
        (modCount > 0 ? (' · ' + modCount + ' modules') : '');

      const barTrack = document.createElement('div');
      barTrack.className = 'course-bar-track';

      const barFill = document.createElement('div');
      barFill.className = 'course-bar-fill';
      barFill.style.width = pct + '%';
      barTrack.appendChild(barFill);

      item.appendChild(top);
      item.appendChild(meta);
      item.appendChild(barTrack);
      elCoursesList.appendChild(item);
    }
  }

  // ===========================================================================
  // 3. Active Tab Inspection (Context-Aware Quick Tools)
  // ===========================================================================

  async function inspectActiveTab() {
    try {
      const tabs = await ext.tabs.query({ active: true, currentWindow: true });
      const tab = tabs && tabs[0] ? tabs[0] : null;
      currentActiveTab = tab;
      currentTabHasOriginPermission = false;

      if (!tab || !tab.url || !/^https?:/i.test(tab.url)) {
        elActivePageTitle.textContent = 'Browser page';
        elActivePageHint.textContent = 'Open a Thinkific course or Google Form to archive lessons and quizzes.';
        elBtnDownloadLesson.classList.add('hidden');
        return;
      }

      const url = new URL(tab.url);
      const isThinkificPath = /\/courses\/take\//i.test(url.pathname);
      const isGForm = Spec.isGoogleFormsUrl(tab.url);

      if (isThinkificPath) {
        elActivePageTitle.textContent = tab.title || url.hostname;
        // Check if the user has already granted optional host permission for this course site
        if (ext.permissions && ext.permissions.contains) {
          currentTabHasOriginPermission = await ext.permissions
            .contains({ origins: [url.origin + '/*'] })
            .catch(() => false);
        }
        if (currentTabHasOriginPermission) {
          elActivePageHint.textContent = 'Thinkific course ready on ' + url.hostname + '.';
          elBtnDownloadLesson.classList.remove('hidden');
        } else {
          elActivePageHint.textContent = 'Click the Anamnesis toolbar icon to download this course (or enable site tracking for 1-click sidebar downloads).';
          elBtnDownloadLesson.classList.add('hidden');
        }
      } else if (isGForm) {
        elActivePageTitle.textContent = tab.title || 'Google Forms Quiz';
        elActivePageHint.textContent = 'Google Form detected — viewing your score automatically saves it into your course folder.';
        elBtnDownloadLesson.classList.add('hidden');
      } else {
        elActivePageTitle.textContent = url.hostname;
        elActivePageHint.textContent = 'Your streaks, courses, and Desktop App sync stay live right here.';
        elBtnDownloadLesson.classList.add('hidden');
      }
    } catch (_) {
      elActivePageTitle.textContent = 'Anamnesis Companion';
      elActivePageHint.textContent = 'Ready to sync and monitor downloads.';
      elBtnDownloadLesson.classList.add('hidden');
    }
  }

  // ===========================================================================
  // 4. Data Refresh & Button Actions
  // ===========================================================================

  async function refreshAll() {
    elBtnRefresh.disabled = true;
    try {
      const [snap] = await Promise.all([
        Spec.sendRuntimeMessage({ type: 'GET_SIDEBAR_SNAPSHOT' }).catch(() => null),
        inspectActiveTab()
      ]);
      if (snap && snap.ok) {
        renderSnapshot(snap);
      }
    } finally {
      elBtnRefresh.disabled = false;
    }
  }

  elBtnRefresh.addEventListener('click', async () => {
    await Spec.sendRuntimeMessage({ type: 'HYDRATE_ARCHIVE_LIBRARY', reason: 'sidebar-refresh' }).catch(() => null);
    refreshAll();
  });

  if (elBtnImportFolder) {
    elBtnImportFolder.addEventListener('click', () => {
      if (ext && ext.tabs && ext.tabs.create && ext.runtime && ext.runtime.getURL) {
        ext.tabs.create({ url: ext.runtime.getURL('import/import.html') });
      }
    });
  }

  elBtnStopJob.addEventListener('click', async () => {
    elBtnStopJob.disabled = true;
    try {
      await Spec.sendRuntimeMessage({ type: 'CANCEL_DOWNLOAD_JOB' });
      showToolsToast('Stopped active download.', false);
    } finally {
      elBtnStopJob.disabled = false;
      refreshAll();
    }
  });

  elBtnSyncDesktop.addEventListener('click', async () => {
    elBtnSyncDesktop.disabled = true;
    try {
      const res = await Spec.sendRuntimeMessage({ type: 'FLUSH_EVENTS_TO_DESKTOP' });
      if (res && res.ok) {
        const count = Number(res.synced || 0);
        showToolsToast(
          count > 0 ? ('Synced ' + count + ' event(s) to Desktop App!') : 'Desktop App connected — everything is up to date!',
          false
        );
      } else {
        showToolsToast('Desktop App is offline — your progress stays queued locally.', false);
      }
      await refreshAll();
    } finally {
      elBtnSyncDesktop.disabled = false;
    }
  });

  elBtnExportEvents.addEventListener('click', async () => {
    elBtnExportEvents.disabled = true;
    try {
      const res = await Spec.sendRuntimeMessage({ type: 'EXPORT_EVENTS_JSONL' });
      if (res && res.ok) {
        const count = res.count != null ? res.count : (res.eventsCount || 0);
        const dest = res.filename ? ('Downloads/' + res.filename) : 'state/events.extension.jsonl';
        showToolsToast('Saved ' + count + ' event(s) to ' + dest + '.', false);
      } else {
        showToolsToast('Could not export events log: ' + ((res && res.error) || 'Unknown error'), true);
      }
    } finally {
      elBtnExportEvents.disabled = false;
    }
  });

  elBtnDownloadLesson.addEventListener('click', async () => {
    if (!currentActiveTab || !currentActiveTab.id || !currentTabHasOriginPermission) return;
    elBtnDownloadLesson.disabled = true;
    try {
      const isKhan = Boolean(Spec.isKhanAcademyUrl && Spec.isKhanAcademyUrl(currentActiveTab.url));
      // Root-relative paths ('/...') are required in Firefox when calling executeScript from sidebar/
      await ext.scripting.executeScript({
        target: { tabId: currentActiveTab.id },
        files: isKhan
          ? ['/lib/spec.js', '/lib/html-to-md.js', '/adapters/khan-academy.js']
          : ['/lib/spec.js', '/lib/html-to-md.js', '/adapters/thinkific.js']
      });
      const settings = await Spec.getSettings();
      const res = await ext.tabs.sendMessage(currentActiveTab.id, {
        type: isKhan ? 'KHAN_ARCHIVE_LESSON' : 'THINKIFIC_ARCHIVE_LESSON',
        options: {
          writeToDisk: true,
          downloadVideos: settings.downloadVideosAutomatically !== false,
          bundlePdfs: settings.bundlePdfsInZip !== false,
          autoSubmitForms: false
        }
      });
      if (res && res.ok) {
        showToolsToast('Archived "' + (res.lessonTitle || 'lesson') + '"!', false);
      } else if (res && res.alreadyRunning) {
        showToolsToast('A download is already running in the background.', true);
      } else {
        showToolsToast('Download failed: ' + ((res && res.error) || 'Open the toolbar popup to retry.'), true);
      }
      await refreshAll();
    } catch (err) {
      showToolsToast('Open the toolbar popup once to download this page.', true);
    } finally {
      elBtnDownloadLesson.disabled = false;
    }
  });

  // ===========================================================================
  // 5. Live Background Event Listeners & Lightweight Polling
  // ===========================================================================

  if (ext.runtime && ext.runtime.onMessage) {
    ext.runtime.onMessage.addListener((msg) => {
      if (!msg || !msg.type) return;
      if (msg.type === 'JOB_STATE_UPDATED' || msg.type === 'DOWNLOAD_JOB_UPDATE') {
        renderActiveJob(msg.job || null);
        if (msg.job && !msg.job.active) {
          refreshAll();
        }
      } else if (msg.type === 'LIBRARY_HYDRATED') {
        refreshAll();
      } else if (msg.type === 'SCAN_PROGRESS') {
        const pct = msg.total > 0 ? Math.round((msg.current / msg.total) * 100) : 10;
        renderActiveJob({
          active: true,
          percent: Math.max(5, Math.min(99, pct)),
          statusText:
            'Lesson ' + (msg.current || 0) + ' of ' + (msg.total || 0) +
            (msg.lessonTitle ? ': ' + msg.lessonTitle : '')
        });
      }
    });
  }

  // Keep active-tab context fresh as the user switches tabs or navigates
  if (ext.tabs && ext.tabs.onActivated) {
    ext.tabs.onActivated.addListener(() => {
      inspectActiveTab();
    });
  }
  if (ext.tabs && ext.tabs.onUpdated) {
    ext.tabs.onUpdated.addListener((tabId, changeInfo) => {
      if (currentActiveTab && tabId === currentActiveTab.id && (changeInfo.url || changeInfo.status === 'complete')) {
        inspectActiveTab();
      }
    });
  }

  // Initial load + gentle 15-second background sync check so Desktop App & streaks stay live
  refreshAll();
  setInterval(() => {
    if (document.visibilityState === 'visible') {
      refreshAll();
    }
  }, 15000);
})();
