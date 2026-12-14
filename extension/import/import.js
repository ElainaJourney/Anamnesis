/**
 * import/import.js — Standalone folder-import controller (Layer 3 Hydration).
 *
 * Hosted in a full extension tab (never inside the popup!) because macOS Firefox
 * immediately closes toolbar popups whenever an OS directory picker opens.
 *
 * Strictly zero-CLI, zero-HTML-injection (`createElement` + `textContent`), and
 * zero binary memory overhead (only checks `.size` on MP4/PDF/image files).
 */
(function () {
  'use strict';

  const Spec = globalThis.AnamnesisSpec;
  if (!Spec) return;

  const MIN_VALID_VIDEO_BYTES = 100 * 1024;
  const MAX_TEXT_BYTES = 4 * 1024 * 1024;

  const $ = (id) => document.getElementById(id);

  const elFolderInput = $('folder-input');
  const elBtnChoose = $('btn-choose-folder');
  const elBtnSyncDesktop = $('btn-sync-desktop');
  const elProgressCard = $('progress-card');
  const elProgressTitle = $('progress-title');
  const elProgressCount = $('progress-count');
  const elProgressFill = $('progress-fill');
  const elProgressDetail = $('progress-detail');
  const elSummaryCard = $('summary-card');
  const elSummaryHeading = $('summary-heading');
  const elSummaryStats = $('summary-stats');
  const elSummaryWarnings = $('summary-warnings');
  const elSummaryCourses = $('summary-courses');
  const elBtnCloseTab = $('btn-close-tab');
  const elBtnImportAnother = $('btn-import-another');
  const elToast = $('status-toast');

  function showToast(msg, isError) {
    if (!elToast) return;
    elToast.textContent = String(msg || '');
    elToast.classList.remove('hidden', 'error');
    if (isError) elToast.classList.add('error');
  }

  function hideToast() {
    if (elToast) elToast.classList.add('hidden');
  }

  function setProgress(pct, title, detail) {
    if (!elProgressCard) return;
    elProgressCard.classList.remove('hidden');
    const clamped = Math.max(2, Math.min(100, Math.round(Number(pct || 0))));
    if (elProgressTitle && title) elProgressTitle.textContent = title;
    if (elProgressCount) elProgressCount.textContent = clamped + '%';
    if (elProgressFill) elProgressFill.style.width = clamped + '%';
    if (elProgressDetail && detail != null) elProgressDetail.textContent = detail;
  }

  function isVideoPath(relLower) {
    return relLower.endsWith('.mp4') || relLower.endsWith('.m4v') || relLower.endsWith('.webm');
  }

  function isQuizJsonPath(relLower) {
    return relLower === 'quiz.json' || relLower.endsWith('/quiz.json') || relLower.endsWith('.quiz.json');
  }

  function isTextCandidatePath(relLower) {
    return (
      relLower === 'lesson.md' ||
      relLower.endsWith('/lesson.md') ||
      relLower.endsWith('.vtt') ||
      isQuizJsonPath(relLower)
    );
  }

  function summarizeQuizPayload(parsed) {
    const meta = parsed && parsed.meta ? parsed.meta : {};
    const questions = Array.isArray(parsed && parsed.questions) ? parsed.questions : [];
    const counts = Spec.countKnownAnswers(parsed);
    return {
      title: String(meta.title || ''),
      sourcePlatform: String(meta.sourcePlatform || ''),
      sourceUrl: String(meta.sourceUrl || ''),
      graded: Boolean(meta.graded || counts.known > 0),
      questionCount: questions.length,
      knownAnswers: counts.known,
      totalGradable: counts.total
    };
  }

  function makeStatBox(valueText, labelText) {
    const box = document.createElement('div');
    box.className = 'stat-box';
    const val = document.createElement('div');
    val.className = 'stat-val';
    val.textContent = String(valueText);
    const lbl = document.createElement('div');
    lbl.className = 'stat-lbl';
    lbl.textContent = String(labelText);
    box.appendChild(val);
    box.appendChild(lbl);
    return box;
  }

  function renderSummary(result, suggestedArchiveFolder) {
    if (!elSummaryCard) return;
    elSummaryCard.classList.remove('hidden');
    elSummaryHeading.textContent =
      result.coursesCount > 0
        ? ('Restored ' + result.coursesCount + ' Course(s) into Firefox')
        : 'No Archived Courses Found';

    elSummaryStats.textContent = '';
    elSummaryStats.appendChild(makeStatBox(result.coursesCount || 0, 'Courses'));
    elSummaryStats.appendChild(makeStatBox(result.restoredLessons || 0, 'Lessons'));
    elSummaryStats.appendChild(makeStatBox(result.restoredValidVideos || 0, 'Valid Videos'));
    elSummaryStats.appendChild(makeStatBox(result.restoredGradedQuizzes || 0, 'Graded Quizzes'));

    if (result.partFilesCount > 0) {
      elSummaryWarnings.classList.remove('hidden');
      elSummaryWarnings.textContent =
        'Detected ' + result.partFilesCount + ' incomplete .part download file(s) on disk. ' +
        'Open the Anamnesis popup -> My Courses -> "Repair / Get Missing Videos" to clean them up and re-download.';
    } else if (suggestedArchiveFolder) {
      elSummaryWarnings.classList.add('hidden');
    } else {
      elSummaryWarnings.classList.add('hidden');
    }

    elSummaryCourses.textContent = '';
    for (const c of (result.courses || [])) {
      const li = document.createElement('li');
      li.className = 'course-item';

      const left = document.createElement('div');
      const strong = document.createElement('strong');
      strong.textContent = c.title || c.id;
      const meta = document.createElement('div');
      meta.className = 'course-item-meta';
      meta.textContent =
        (c.lessonsCount || 0) + ' lessons · ' +
        (c.validVideos || 0) + ' valid video(s)' +
        (c.partFiles > 0 ? (' · ' + c.partFiles + ' incomplete .part') : '');
      left.appendChild(strong);
      left.appendChild(meta);
      li.appendChild(left);

      elSummaryCourses.appendChild(li);
    }
  }

  async function processSelectedFiles(fileList) {
    const files = Array.from(fileList || []);
    if (files.length === 0) return;

    hideToast();
    elSummaryCard.classList.add('hidden');
    elBtnChoose.disabled = true;
    elBtnSyncDesktop.disabled = true;
    setProgress(5, 'Locating course.json manifests...', 'Scanning ' + files.length + ' item(s)...');

    try {
      // Discover every directory containing a `course.json` at its root
      const manifestEntries = [];
      let suggestedArchiveFolder = '';

      for (const file of files) {
        const rawRel = String(file.webkitRelativePath || file.name || '').replace(/\\/g, '/');
        if (!rawRel) continue;
        const lower = rawRel.toLowerCase();
        if (lower === 'course.json' || lower.endsWith('/course.json')) {
          const prefix = lower === 'course.json' ? '' : rawRel.slice(0, rawRel.length - 'course.json'.length);
          manifestEntries.push({ prefix: prefix, file: file, rawRel: rawRel });

          if (!suggestedArchiveFolder) {
            const cIdx = lower.indexOf('/courses/');
            if (cIdx > 0) {
              suggestedArchiveFolder = Spec.sanitizeArchiveFolder(rawRel.slice(0, cIdx));
            }
          }
        }
      }

      if (manifestEntries.length === 0) {
        elProgressCard.classList.add('hidden');
        showToast(
          'No course.json files found inside that folder. Pick your "Anamnesis" or "courses" folder (or an individual course folder).',
          true
        );
        return;
      }

      // Group files by course prefix using most-specific prefix match
      manifestEntries.sort((a, b) => b.prefix.length - a.prefix.length);
      const buckets = new Map();
      for (const me of manifestEntries) {
        buckets.set(me.prefix, {
          prefix: me.prefix,
          manifestFile: me.file,
          files: []
        });
      }

      for (const file of files) {
        const rawRel = String(file.webkitRelativePath || file.name || '').replace(/\\/g, '/');
        if (!rawRel) continue;
        for (const me of manifestEntries) {
          if (rawRel.startsWith(me.prefix)) {
            const relInside = rawRel.slice(me.prefix.length);
            if (relInside) buckets.get(me.prefix).files.push({ relPath: relInside, file: file });
            break;
          }
        }
      }

      const courseBuckets = Array.from(buckets.values());
      const aggregate = {
        coursesCount: 0,
        restoredLessons: 0,
        restoredValidVideos: 0,
        restoredQuizzes: 0,
        restoredGradedQuizzes: 0,
        partFilesCount: 0,
        courses: []
      };

      for (let idx = 0; idx < courseBuckets.length; idx++) {
        const bucket = courseBuckets[idx];
        const pctBase = 10 + Math.round((idx / courseBuckets.length) * 85);

        let manifest = null;
        try {
          manifest = JSON.parse(await bucket.manifestFile.text());
        } catch (_) {
          continue;
        }
        if (!manifest || typeof manifest !== 'object') continue;

        const dirParts = bucket.prefix.replace(/\/+$/, '').split('/').filter(Boolean);
        const dirName = dirParts.length > 0 ? dirParts[dirParts.length - 1] : '';
        const courseId = Spec.slugify(manifest.id || dirName, 'archived-course');

        setProgress(
          pctBase,
          'Importing ' + (idx + 1) + ' of ' + courseBuckets.length + ': ' + (manifest.title || courseId),
          'Checking ' + bucket.files.length + ' file(s)...'
        );

        const diskFiles = [];
        const partFiles = [];
        const textFiles = [];
        const quizSummaries = {};

        for (const item of bucket.files) {
          const rel = item.relPath;
          const lower = rel.toLowerCase();
          const baseName = rel.split('/').pop() || '';
          if (!baseName || baseName === '.DS_Store' || baseName.toLowerCase() === 'thumbs.db') continue;

          if (lower.endsWith('.part')) {
            partFiles.push(rel);
            continue;
          }

          const size = Number(item.file.size || 0);
          const valid = isVideoPath(lower) ? size >= MIN_VALID_VIDEO_BYTES : size > 0;
          diskFiles.push({ path: rel, size: size, valid: valid });

          if (isTextCandidatePath(lower) && size <= MAX_TEXT_BYTES) {
            try {
              const content = await item.file.text();
              if (isQuizJsonPath(lower)) {
                const parsedQuiz = JSON.parse(content);
                quizSummaries[rel] = summarizeQuizPayload(parsedQuiz);
                textFiles.push({
                  path: rel,
                  mime: 'application/json;charset=utf-8',
                  content: content
                });
              } else {
                textFiles.push({
                  path: rel,
                  mime: lower.endsWith('.vtt')
                    ? 'text/vtt;charset=utf-8'
                    : 'text/markdown;charset=utf-8',
                  content: content
                });
              }
            } catch (_) {
              // Skip unreadable/corrupt text file gracefully
            }
          }
        }

        const res = await Spec.sendRuntimeMessage({
          type: 'IMPORT_LOCAL_LIBRARY_COURSES',
          suggestedArchiveFolder: suggestedArchiveFolder,
          courses: [{
            id: courseId,
            dirName: dirName,
            manifest: manifest,
            diskFiles: diskFiles,
            partFiles: partFiles,
            textFiles: textFiles,
            quizSummaries: quizSummaries
          }]
        });

        if (res && res.ok) {
          aggregate.coursesCount += Number(res.coursesCount || 0);
          aggregate.restoredLessons += Number(res.restoredLessons || 0);
          aggregate.restoredValidVideos += Number(res.restoredValidVideos || 0);
          aggregate.restoredQuizzes += Number(res.restoredQuizzes || 0);
          aggregate.restoredGradedQuizzes += Number(res.restoredGradedQuizzes || 0);
          aggregate.partFilesCount += Number(res.partFilesCount || 0);
          if (Array.isArray(res.courses)) {
            aggregate.courses.push(...res.courses);
          }
        }
      }

      setProgress(100, 'Import complete!', 'Your extension index is now up to date.');
      renderSummary(aggregate, suggestedArchiveFolder);
    } finally {
      elBtnChoose.disabled = false;
      elBtnSyncDesktop.disabled = false;
      if (elFolderInput) elFolderInput.value = '';
    }
  }

  if (elBtnChoose && elFolderInput) {
    elBtnChoose.addEventListener('click', () => {
      elFolderInput.click();
    });
    elFolderInput.addEventListener('change', (ev) => {
      const files = ev && ev.target ? ev.target.files : null;
      if (files && files.length > 0) {
        processSelectedFiles(files);
      }
    });
  }

  if (elBtnSyncDesktop) {
    elBtnSyncDesktop.addEventListener('click', async () => {
      hideToast();
      elBtnChoose.disabled = true;
      elBtnSyncDesktop.disabled = true;
      setProgress(25, 'Contacting Anamnesis Desktop App...', 'Checking http://127.0.0.1:47291/api/v1/archive/hydrate');
      try {
        const res = await Spec.sendRuntimeMessage({ type: 'HYDRATE_ARCHIVE_LIBRARY', reason: 'import-page' });
        if (res && res.ok && res.desktopConnected) {
          setProgress(100, 'Synced from Desktop App!', 'All archived courses restored.');
          renderSummary({
            coursesCount: res.hydratedCount || 0,
            restoredLessons: res.restoredLessons || 0,
            restoredValidVideos: res.restoredValidVideos || 0,
            restoredQuizzes: res.restoredQuizzes || 0,
            restoredGradedQuizzes: res.restoredGradedQuizzes || 0,
            partFilesCount: res.partFilesCount || 0,
            courses: []
          }, '');
          showToast(
            'Synced ' + (res.hydratedCount || 0) + ' course(s) from the Anamnesis Desktop App!'
          );
        } else {
          elProgressCard.classList.add('hidden');
          showToast(
            'Anamnesis Desktop App is not running right now. Click "Choose Anamnesis Courses Folder" above to import directly from disk.',
            true
          );
        }
      } finally {
        elBtnChoose.disabled = false;
        elBtnSyncDesktop.disabled = false;
      }
    });
  }

  if (elBtnCloseTab) {
    elBtnCloseTab.addEventListener('click', () => {
      window.close();
    });
  }

  if (elBtnImportAnother && elFolderInput) {
    elBtnImportAnother.addEventListener('click', () => {
      elFolderInput.click();
    });
  }
})();
