<script>
  /**
   * CoursesView.svelte — Offline SPEC v1.1 Course Library & Daily-Driver Lesson Player.
   *
   * Phase 1 UX features:
   *   - "Continue Learning" one-click resume banner & per-course completion progress bars
   *   - Live green ✓ completion checkmarks in the sidebar (unified across Desktop & Firefox Extension)
   *   - Video playback auto-resume (`positionSec`), persisted speed selector (0.75x–2x),
   *     auto-complete on video finish, and keyboard shortcuts (Space play/pause, ←/→ seek ±10s)
   *   - Rendered Markdown notes (`lesson.md`) with clickable quiz & attachment links
   *   - Inline PDF / worksheet viewer for archived `.pdf` files
   *   - Full interactive in-lesson `QuizPlayer` with disk-first quiz discovery
   */
  import { onMount } from 'svelte';
  import {
    addCustomFlashcard,
    extractPdfWorksheetExercises,
    getCourse,
    getCourseProgress,
    getLessonMarkdown,
    getLessonQuizzes,
    getLibraryAnalysis,
    getUdcWings,
    recordEvent,
    recordWatchedVideoSeed,
    refreshLibraryAnalysis,
    resolveAssetPath,
    resolveLessonCaptionsPath,
    searchUdc,
    setCourseUdc,
    synthesizeReadAloud,
    toMediaUrl,
    updateUserPreferences
  } from './api.js';
  import {
    extractRelativeImagePaths,
    renderLessonMarkdown
  } from './markdown.js';
  import LibraryInsightsView from './LibraryInsightsView.svelte';
  import LociAtlas2D from './LociAtlas2D.svelte';
  import QuizPlayer from './QuizPlayer.svelte';

  let {
    courses = [],
    lociWorld = { characters: [] },
    config = null,
    streak = {},
    onRefresh = () => {},
    onConfigUpdated = () => {}
  } = $props();

  const SPEED_OPTIONS = [0.75, 1, 1.25, 1.5, 2];

  let selectedCourse = $state(null);
  let courseProgress = $state({ completedLessons: [], videoPositions: {}, bestQuizScores: {} });
  let activeMod = $state(null);
  let activeLesson = $state(null);

  let videoUrl = $state('');
  let activeVideoRelPath = $state('');
  let captionUrl = $state('');
  let videoEl = $state(null);
  let playbackRate = $state(1.0);
  let resumeHint = $state('');
  let pendingJumpSec = $state(null);
  let readingAloud = $state(false);
  let activeTtsAudio = null;
  let lastSavedSecond = 0;

  let lessonNotes = $state('');
  let renderedNotesHtml = $state('');
  let lessonPdfs = $state([]); // [{ title, url }]
  let lessonAudios = $state([]); // [{ title, url }]
  let openPdfUrl = $state('');

  let lessonQuizzes = $state([]);
  let activeQuizIndex = $state(0);
  let quizExpanded = $state(true);
  let statusBanner = $state('');
  let quizSectionEl = $state(null);

  // Open UDC (Universal Decimal Classification) Library Shelf filtering & picker state
  let libraryViewMode = $state('atlas'); // 'atlas' | 'list' | 'insights'
  let libraryAnalysis = $state(null);
  let analysisRefreshing = $state(false);
  let analysisError = $state('');

  // Inline PDF Worksheet Drill state
  let worksheetDrill = $state(null); // { title, relativePath, totalExercises, solvedExercises, exercises }
  let worksheetLoading = $state(false);
  let worksheetError = $state('');
  let worksheetAnswers = $state({}); // { [exId]: string }
  let worksheetChecked = $state(false);
  let worksheetFlashcardNotice = $state('');
  let udcWings = $state([]);
  let activeWingCode = $state(''); // '' = All Wings, or '0'..'9'
  let editingUdcCourse = $state(null);
  let udcSearchQuery = $state('');
  let udcSuggestions = $state([]);
  let udcCustomCode = $state('');
  let udcCustomLabel = $state('');
  let udcError = $state('');

  const CEFR_ORDER = { A1: 0, A2: 1, B1: 2, B2: 3, C1: 4, C2: 5 };

  function cefrOrderOf(levelStr) {
    if (!levelStr) return 99;
    const key = String(levelStr).trim().toUpperCase();
    return Object.prototype.hasOwnProperty.call(CEFR_ORDER, key) ? CEFR_ORDER[key] : 99;
  }

  const analysisByCourseId = $derived.by(() => {
    const map = new Map();
    for (const ac of (libraryAnalysis && libraryAnalysis.courses) || []) {
      map.set(ac.courseId, ac);
    }
    return map;
  });

  const orderedCourses = $derived.by(() => {
    if (analysisByCourseId.size === 0) return courses;
    // Build a stable anchor title per series (non-primer member at lowest series position)
    // so multi-part series stay contiguous while primers always sort first in their level band.
    const seriesAnchor = new Map();
    for (const c of courses) {
      const ac = analysisByCourseId.get(c.id);
      if (!ac || !ac.seriesKey || ac.isPrimer) continue;
      const cur = seriesAnchor.get(ac.seriesKey);
      const pos = ac.seriesPosition ?? 99;
      if (!cur || pos < cur.pos) {
        seriesAnchor.set(ac.seriesKey, { pos, title: String(c.title || '').toLowerCase() });
      }
    }
    return [...courses].sort((a, b) => {
      const aa = analysisByCourseId.get(a.id);
      const ab = analysisByCourseId.get(b.id);
      const lvlA = cefrOrderOf((aa && (aa.cefrLevel || aa.inferredLevel)) || '');
      const lvlB = cefrOrderOf((ab && (ab.cefrLevel || ab.inferredLevel)) || '');
      if (lvlA !== lvlB) return lvlA - lvlB;
      const pA = aa && aa.isPrimer ? 0 : 1;
      const pB = ab && ab.isPrimer ? 0 : 1;
      if (pA !== pB) return pA - pB;
      const anchorA =
        (aa && aa.seriesKey && seriesAnchor.get(aa.seriesKey)?.title) ||
        String(a.title || '').toLowerCase();
      const anchorB =
        (ab && ab.seriesKey && seriesAnchor.get(ab.seriesKey)?.title) ||
        String(b.title || '').toLowerCase();
      if (anchorA !== anchorB) return anchorA.localeCompare(anchorB);
      const posA = (aa && aa.seriesPosition) ?? 999;
      const posB = (ab && ab.seriesPosition) ?? 999;
      if (posA !== posB) return posA - posB;
      return String(a.title || '').toLowerCase().localeCompare(String(b.title || '').toLowerCase());
    });
  });

  const filteredCourses = $derived.by(() => {
    if (!activeWingCode) return orderedCourses;
    return orderedCourses.filter(
      (c) => c.classification && String(c.classification.code || '').startsWith(activeWingCode)
    );
  });

  const activeLessonBookPages = $derived.by(() => {
    if (!libraryAnalysis || !selectedCourse || !activeMod || !activeLesson) return [];
    return (libraryAnalysis.lessonBookPages || []).filter(
      (bp) =>
        bp.courseId === selectedCourse.id &&
        bp.moduleId === activeMod.id &&
        bp.lessonId === activeLesson.id
    );
  });

  const activeLessonRelated = $derived.by(() => {
    if (!libraryAnalysis || !selectedCourse || !activeMod || !activeLesson) return [];
    const matches = [];
    for (const o of libraryAnalysis.lessonOverlaps || []) {
      if (
        o.courseAId === selectedCourse.id &&
        o.moduleAId === activeMod.id &&
        o.lessonAId === activeLesson.id
      ) {
        matches.push({
          score: o.score,
          courseId: o.courseBId,
          courseTitle: o.courseBTitle,
          moduleId: o.moduleBId,
          lessonId: o.lessonBId,
          lessonTitle: o.lessonBTitle
        });
      } else if (
        o.courseBId === selectedCourse.id &&
        o.moduleBId === activeMod.id &&
        o.lessonBId === activeLesson.id
      ) {
        matches.push({
          score: o.score,
          courseId: o.courseAId,
          courseTitle: o.courseATitle,
          moduleId: o.moduleAId,
          lessonId: o.lessonAId,
          lessonTitle: o.lessonATitle
        });
      }
      if (matches.length >= 4) break;
    }
    return matches;
  });

  onMount(async () => {
    const [wings, analysis] = await Promise.all([
      getUdcWings().catch(() => []),
      getLibraryAnalysis().catch(() => null)
    ]);
    udcWings = wings;
    libraryAnalysis = analysis;
  });

  async function handleRefreshAnalysis() {
    analysisRefreshing = true;
    analysisError = '';
    try {
      libraryAnalysis = await refreshLibraryAnalysis();
    } catch (err) {
      analysisError = String(err || 'Could not refresh library analysis.');
    } finally {
      analysisRefreshing = false;
    }
  }

  function formatPageRanges(ranges) {
    if (!ranges || ranges.length === 0) return '';
    return ranges
      .map((r) => (r.start === r.end ? `p. ${r.start}` : `pp. ${r.start}–${r.end}`))
      .join(', ');
  }

  async function openBookAtRange(entry) {
    if (!selectedCourse || !entry || !entry.bookFile) return;
    const abs = await resolveAssetPath(selectedCourse.id, entry.bookFile).catch(() => '');
    if (!abs) return;
    const firstStart = (entry.pages && entry.pages[0] && entry.pages[0].start) || 1;
    openPdfUrl = `${toMediaUrl(abs)}#page=${firstStart}`;
  }

  async function openWorksheetDrill(pdf) {
    if (!selectedCourse || !pdf || !pdf.relativePath) return;
    if (worksheetDrill && worksheetDrill.relativePath === pdf.relativePath) {
      worksheetDrill = null;
      return;
    }
    worksheetLoading = true;
    worksheetError = '';
    worksheetAnswers = {};
    worksheetChecked = false;
    worksheetFlashcardNotice = '';
    try {
      const res = await extractPdfWorksheetExercises(selectedCourse.id, pdf.relativePath);
      worksheetDrill = {
        title: pdf.title,
        relativePath: pdf.relativePath,
        totalExercises: res.totalExercises || 0,
        solvedExercises: res.solvedExercises || 0,
        exercises: res.exercises || []
      };
    } catch (err) {
      worksheetError = String(err || 'Could not extract exercises from this PDF.');
      worksheetDrill = null;
    } finally {
      worksheetLoading = false;
    }
  }

  function normalizeWsAnswer(val) {
    return String(val || '')
      .trim()
      .toLowerCase()
      .replace(/[.,!?;:"'()]/g, '')
      .replace(/\s+/g, ' ');
  }

  function expectedAnswersOf(ex) {
    if (!ex || !ex.answer) return [];
    const out = [];
    if (Array.isArray(ex.answer.correct)) out.push(...ex.answer.correct);
    if (Array.isArray(ex.answer.blanks) && ex.answer.blanks.length > 0) {
      out.push(ex.answer.blanks.join(' '));
    }
    if (Array.isArray(ex.answer.accept)) out.push(...ex.answer.accept);
    if (typeof ex.answer.fullSolution === 'string' && ex.answer.fullSolution.trim()) {
      out.push(ex.answer.fullSolution);
    }
    return [...new Set(out.map((s) => String(s || '').trim()).filter(Boolean))];
  }

  function isWorksheetItemCorrect(ex) {
    const user = normalizeWsAnswer(worksheetAnswers[ex.id]);
    if (!user) return false;
    return expectedAnswersOf(ex).some((cand) => normalizeWsAnswer(cand) === user);
  }

  async function checkWorksheetAnswers() {
    if (!worksheetDrill || !selectedCourse || !activeMod || !activeLesson) return;
    worksheetChecked = true;
    const total = worksheetDrill.exercises.length;
    if (total === 0) return;
    const correctCount = worksheetDrill.exercises.filter((ex) => isWorksheetItemCorrect(ex)).length;
    const pct = Math.round((correctCount / total) * 100);
    await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'attempted',
      modality: 'reading',
      target: {
        courseId: selectedCourse.id,
        lessonId: `${activeMod.id}/${activeLesson.id}`,
        itemId: worksheetDrill.relativePath,
        platform: 'pdf-worksheet',
        title: `Worksheet: ${worksheetDrill.title}`
      },
      evaluations: [],
      result: { score: pct, correct: correctCount, total },
      dedupeKey: `ws_drill:${selectedCourse.id}/${worksheetDrill.relativePath}:${new Date().toISOString().slice(0, 16)}`
    }).catch(() => {});
    statusBanner = `Checked worksheet "${worksheetDrill.title}": ${correctCount}/${total} (${pct}%)`;
    onRefresh();
  }

  async function openUdcPicker(course, event) {
    if (event) event.stopPropagation();
    editingUdcCourse = course;
    udcSearchQuery = course.classification?.label || course.title || '';
    udcCustomCode = course.classification?.code || '';
    udcCustomLabel = course.classification?.label || '';
    udcError = '';
    udcSuggestions = await searchUdc(udcSearchQuery).catch(() => []);
  }

  async function handleUdcSearchInput() {
    udcSuggestions = await searchUdc(udcSearchQuery).catch(() => []);
  }

  async function applyUdcToCourse(code, label) {
    if (!editingUdcCourse) return;
    udcError = '';
    try {
      await setCourseUdc(editingUdcCourse.id, code, label);
      editingUdcCourse = null;
      onRefresh();
    } catch (err) {
      udcError = String(err || 'Invalid UDC code');
    }
  }

  // Sync persisted playback rate from app config when loaded
  $effect(() => {
    if (config && typeof config.playbackRate === 'number' && config.playbackRate >= 0.5) {
      playbackRate = config.playbackRate;
      if (videoEl) {
        videoEl.playbackRate = playbackRate;
      }
    }
  });

  const companion = $derived((lociWorld.characters && lociWorld.characters[0]) || null);
  const archivedQuizzes = $derived(lessonQuizzes.filter((q) => q.status === 'archived' && q.quiz));
  const pendingQuizzes = $derived(lessonQuizzes.filter((q) => q.status !== 'archived' || !q.quiz));
  const activeQuizEntry = $derived(archivedQuizzes[activeQuizIndex] || null);

  const completedTokenSet = $derived(new Set(courseProgress.completedLessons || []));

  function activeLessonsOf(mod) {
    return ((mod && mod.lessons) || []).filter((l) => l && l.status !== 'removed');
  }

  const visibleModules = $derived.by(() => {
    if (!selectedCourse || !selectedCourse.modules) return [];
    return selectedCourse.modules.filter(
      (mod) => activeLessonsOf(mod).length > 0 || (mod.lessons || []).length === 0
    );
  });

  // Flattened lesson list for Previous / Next navigation (excludes tombstoned lessons)
  const flatLessons = $derived.by(() => {
    const list = [];
    for (const mod of visibleModules) {
      for (const lesson of activeLessonsOf(mod)) {
        list.push({ mod, lesson });
      }
    }
    return list;
  });

  const currentFlatIndex = $derived.by(() => {
    if (!activeMod || !activeLesson) return -1;
    return flatLessons.findIndex(
      (item) => item.mod.id === activeMod.id && item.lesson.id === activeLesson.id
    );
  });

  const activeCourseCompletedCount = $derived.by(() => {
    if (!selectedCourse) return 0;
    return flatLessons.filter(({ mod, lesson }) => isLessonCompleted(mod, lesson)).length;
  });

  function isLessonCompleted(mod, lesson) {
    if (!mod || !lesson) return false;
    const composite = `${mod.id}/${lesson.id}`;
    if (completedTokenSet.has(composite) || completedTokenSet.has(lesson.id)) return true;
    if (lesson.sourceUrl && completedTokenSet.has(lesson.sourceUrl.trim())) return true;
    if (lesson.title && completedTokenSet.has(`title:${lesson.title.trim().toLowerCase()}`)) {
      return true;
    }
    return false;
  }

  function formatSeconds(sec) {
    const s = Math.max(0, Math.floor(sec || 0));
    const mins = Math.floor(s / 60);
    const rem = s % 60;
    return `${mins}:${String(rem).padStart(2, '0')}`;
  }

  async function refreshCourseProgress(courseId) {
    const prog = await getCourseProgress(courseId).catch(() => null);
    if (prog) courseProgress = prog;
  }

  async function openCourse(courseId, targetModuleId = null, targetLessonId = null, jumpToSec = null) {
    statusBanner = '';
    const [manifest, prog] = await Promise.all([
      getCourse(courseId),
      getCourseProgress(courseId).catch(() => ({
        courseId,
        completedLessons: [],
        videoPositions: {},
        bestQuizScores: {}
      }))
    ]);

    selectedCourse = manifest;
    courseProgress = prog;

    // Jump straight to target lesson (from "Continue Learning") or first active lesson
    let chosenMod = null;
    let chosenLesson = null;
    for (const mod of manifest.modules || []) {
      const firstActive = activeLessonsOf(mod)[0];
      if (firstActive) {
        chosenMod = mod;
        chosenLesson = firstActive;
        break;
      }
    }

    if (targetModuleId && targetLessonId && manifest.modules) {
      const m = manifest.modules.find((mod) => mod.id === targetModuleId);
      const l = m && activeLessonsOf(m).find((les) => les.id === targetLessonId);
      if (m && l) {
        chosenMod = m;
        chosenLesson = l;
      }
    }

    if (chosenMod && chosenLesson) {
      await selectLesson(chosenMod, chosenLesson, jumpToSec);
    }
  }

  /**
   * Resolve a relative path referenced inside `lesson.md` (handles both lesson-relative
   * like `./assets/img.png` and course-root-relative like `../../assets/logo.png`).
   */
  function normalizeRelativeFromLesson(base, rawPath) {
    const clean = String(rawPath || '').replace(/\\/g, '/').trim();
    const parts = base.split('/').filter(Boolean);
    for (const seg of clean.split('/')) {
      if (!seg || seg === '.') continue;
      if (seg === '..') {
        parts.pop();
      } else {
        parts.push(seg);
      }
    }
    return parts.join('/');
  }

  async function selectLesson(mod, lesson, jumpToSec = null) {
    stopReadAloud();
    // Save current video timestamp before leaving the previous lesson
    if (videoEl && selectedCourse && activeMod && activeLesson && videoEl.currentTime > 5) {
      saveVideoPosition(Math.floor(videoEl.currentTime), true);
    }

    activeMod = mod;
    activeLesson = lesson;
    videoUrl = '';
    activeVideoRelPath = '';
    captionUrl = '';
    resumeHint = '';
    pendingJumpSec = typeof jumpToSec === 'number' && Number.isFinite(jumpToSec) ? jumpToSec : null;
    lastSavedSecond = 0;
    lessonNotes = '';
    renderedNotesHtml = '';
    lessonPdfs = [];
    lessonAudios = [];
    openPdfUrl = '';
    lessonQuizzes = [];
    activeQuizIndex = 0;
    quizExpanded = true;
    statusBanner = '';
    worksheetDrill = null;
    worksheetError = '';
    worksheetAnswers = {};
    worksheetChecked = false;
    worksheetFlashcardNotice = '';

    const courseId = selectedCourse.id;
    const base = `${mod.id}/${lesson.id}`;
    const assets = lesson.assets || [];

    // Persist "last opened" for one-click Continue Learning on next launch
    updateUserPreferences({
      lastOpened: {
        courseId,
        courseTitle: selectedCourse.title,
        moduleId: mod.id,
        lessonId: lesson.id,
        lessonTitle: lesson.title
      }
    })
      .then((updated) => {
        if (updated) onConfigUpdated(updated);
      })
      .catch(() => {});

    // Helper: resolve a manifest file hint (whether lesson-relative OR course-relative)
    // AND fall back to direct disk-first Filesystem-as-Database discovery!
    async function resolveLessonFileWithRel(fileHint, fallbackNames = []) {
      const candidates = [];
      if (fileHint) {
        const cleanHint = String(fileHint).replace(/^\/+/, '');
        candidates.push(normalizeRelativeFromLesson(base, cleanHint));
        if (cleanHint.includes('/')) {
          candidates.push(cleanHint);
        }
      }
      for (const name of fallbackNames) {
        candidates.push(`${base}/${name}`);
      }
      for (const rel of candidates) {
        if (!rel) continue;
        const abs = await resolveAssetPath(courseId, rel).catch(() => '');
        if (abs) return { abs, rel };
      }
      return { abs: '', rel: '' };
    }

    async function resolveLessonFile(fileHint, fallbackNames = []) {
      return (await resolveLessonFileWithRel(fileHint, fallbackNames)).abs;
    }

    // 1. Video & captions (disk-first fallback so videos ALWAYS play even if course.json is stale!)
    const vid =
      assets.find((a) => a.type === 'video' && a.status === 'archived' && a.file) ||
      assets.find((a) => a.type === 'video' && a.file);
    const vidRes = await resolveLessonFileWithRel(vid ? vid.file : '', [
      'video.mp4',
      'video.webm',
      'video.m4v',
      'lesson.mp4'
    ]);
    if (vidRes.abs) {
      videoUrl = toMediaUrl(vidRes.abs);
      activeVideoRelPath = vidRes.rel;
    }

    const cap =
      assets.find((a) => a.type === 'captions' && a.status === 'archived' && a.file) ||
      assets.find((a) => a.type === 'captions' && a.file);
    const capAbs = await resolveLessonFile(cap ? cap.file : '', [
      'video.vtt',
      'captions.vtt',
      'subtitles.vtt'
    ]);
    if (capAbs) {
      captionUrl = toMediaUrl(capAbs);
    } else {
      const genCapAbs = await resolveLessonCaptionsPath(courseId, mod.id, lesson.id).catch(() => null);
      if (genCapAbs) {
        captionUrl = toMediaUrl(genCapAbs);
      }
    }

    // 2. PDF worksheets / slides (link every PDF; fall back to its source URL when not yet downloaded)
    const pdfAssets = assets.filter(
      (a) =>
        (a.type === 'pdf' || (a.file && a.file.toLowerCase().endsWith('.pdf'))) &&
        (a.file || a.externalUrl)
    );
    const resolvedPdfs = [];
    for (const p of pdfAssets) {
      const abs = p.file ? await resolveLessonFile(p.file, []) : '';
      if (abs) {
        const cleanHint = String(p.file).replace(/^\/+/, '');
        const relPath = cleanHint.includes('/')
          ? cleanHint
          : normalizeRelativeFromLesson(base, cleanHint);
        resolvedPdfs.push({
          title: p.file.split('/').pop() || 'Worksheet.pdf',
          url: toMediaUrl(abs),
          relativePath: relPath,
          externalUrl: p.externalUrl || ''
        });
      } else if (p.externalUrl) {
        resolvedPdfs.push({
          title: (p.file ? p.file.split('/').pop() : '') || 'Worksheet.pdf',
          url: '',
          externalUrl: p.externalUrl
        });
      }
    }
    lessonPdfs = resolvedPdfs;

    // Archived audio files (podcasts, listen-along audio) rendered with an inline player
    const audioAssets = assets.filter((a) => a.type === 'audio' && a.file);
    const resolvedAudios = [];
    for (const a of audioAssets) {
      const abs = await resolveLessonFile(a.file, []);
      if (abs) {
        resolvedAudios.push({
          title: a.file.split('/').pop() || 'Audio',
          url: toMediaUrl(abs)
        });
      }
    }
    lessonAudios = resolvedAudios;

    // 3. Discover ALL quizzes on disk (even if course.json status was stale) + lesson notes
    const [notesText, quizzes] = await Promise.all([
      getLessonMarkdown(courseId, mod.id, lesson.id).catch(() => ''),
      getLessonQuizzes(courseId, mod.id, lesson.id).catch(() => [])
    ]);

    lessonQuizzes = quizzes || [];
    lessonNotes = notesText || '';

    // 4. Resolve local images referenced inside `lesson.md` & render clickable Markdown
    const relImgs = extractRelativeImagePaths(lessonNotes);
    const imageMap = {};
    for (const rel of relImgs) {
      const courseRel = normalizeRelativeFromLesson(base, rel);
      const abs = await resolveAssetPath(courseId, courseRel).catch(() => '');
      if (abs) {
        imageMap[rel] = toMediaUrl(abs);
      }
    }

    const archivedExternalUrls = new Set(
      lessonQuizzes
        .filter((q) => q.status === 'archived' && q.externalUrl)
        .map((q) => q.externalUrl.trim().toLowerCase())
    );

    renderedNotesHtml = renderLessonMarkdown(lessonNotes, {
      imageMap,
      archivedExternalUrls
    });
  }

  /** Restore saved playback position & preferred playback speed once video metadata loads. */
  function handleVideoMetadata() {
    if (!videoEl || !activeMod || !activeLesson) return;
    videoEl.playbackRate = playbackRate;

    const lessonKey = `${activeMod.id}/${activeLesson.id}`;
    const savedPos = (courseProgress.videoPositions && courseProgress.videoPositions[lessonKey]) || 0;
    const duration = Number.isFinite(videoEl.duration) ? videoEl.duration : 0;

    if (pendingJumpSec !== null) {
      const target = Math.max(0, pendingJumpSec);
      pendingJumpSec = null;
      videoEl.currentTime = duration > 0 ? Math.min(duration, target) : target;
      lastSavedSecond = target;
      resumeHint = `Jumped to ${formatSeconds(target)}`;
    } else if (savedPos > 5 && (duration === 0 || savedPos < duration - 5)) {
      videoEl.currentTime = savedPos;
      lastSavedSecond = savedPos;
      resumeHint = `Resumed at ${formatSeconds(savedPos)}`;
    }
  }

  function stopReadAloud() {
    readingAloud = false;
    if (activeTtsAudio) {
      try {
        activeTtsAudio.pause();
      } catch (_) {}
      activeTtsAudio = null;
    }
    if (typeof window !== 'undefined' && window.speechSynthesis) {
      try {
        window.speechSynthesis.cancel();
      } catch (_) {}
    }
  }

  async function toggleReadAloud() {
    if (readingAloud) {
      stopReadAloud();
      return;
    }
    const plain = String(lessonNotes || '')
      .replace(/```[\s\S]*?```/g, ' ')
      .replace(/[#>*_`[\]()]/g, ' ')
      .replace(/\s+/g, ' ')
      .trim()
      .slice(0, 4000);
    if (!plain) return;
    readingAloud = true;
    // Prefer local Piper TTS (.onnx voice pack) when installed; fall back seamlessly to Web Speech.
    const wavDataUrl = await synthesizeReadAloud(plain, null).catch(() => null);
    if (wavDataUrl && readingAloud) {
      activeTtsAudio = new Audio(wavDataUrl);
      activeTtsAudio.onended = () => stopReadAloud();
      activeTtsAudio.onerror = () => stopReadAloud();
      activeTtsAudio.play().catch(() => stopReadAloud());
      return;
    }
    if (typeof window !== 'undefined' && window.speechSynthesis && readingAloud) {
      const utt = new SpeechSynthesisUtterance(plain);
      utt.onend = () => stopReadAloud();
      utt.onerror = () => stopReadAloud();
      window.speechSynthesis.speak(utt);
    } else {
      stopReadAloud();
    }
  }

  /** Periodically save video position into `events.jsonl` (throttled to every ~15s or on pause). */
  function handleVideoTimeUpdate() {
    if (!videoEl) return;
    const nowSec = Math.floor(videoEl.currentTime || 0);
    if (nowSec > 5 && Math.abs(nowSec - lastSavedSecond) >= 15) {
      saveVideoPosition(nowSec, false);
    }
  }

  async function saveVideoPosition(positionSec, force = false) {
    if (!selectedCourse || !activeMod || !activeLesson) return;
    if (!force && Math.abs(positionSec - lastSavedSecond) < 10) return;

    const lessonKey = `${activeMod.id}/${activeLesson.id}`;
    const delta = Math.max(0, positionSec - lastSavedSecond);
    lastSavedSecond = positionSec;

    // Update local progress map immediately so switching back resumes smoothly
    courseProgress = {
      ...courseProgress,
      videoPositions: {
        ...(courseProgress.videoPositions || {}),
        [lessonKey]: positionSec
      }
    };

    const duration = videoEl && Number.isFinite(videoEl.duration) ? videoEl.duration : 0;
    const progress = duration > 0 ? Math.min(1, Number((positionSec / duration).toFixed(3))) : null;

    await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'watched',
      modality: 'video',
      target: {
        courseId: selectedCourse.id,
        lessonId: lessonKey,
        platform: selectedCourse.sourcePlatform || 'local',
        title: activeLesson.title
      },
      evaluations: [],
      result: {
        positionSec,
        durationSec: delta > 0 && delta < 300 ? delta : undefined,
        progress
      }
    }).catch(() => {});
  }

  async function handleVideoEnded() {
    if (!selectedCourse || !activeMod || !activeLesson) return;
    const duration = videoEl && Number.isFinite(videoEl.duration) ? Math.floor(videoEl.duration) : 0;
    if (duration > 0) {
      await saveVideoPosition(duration, true);
    }
    if (activeVideoRelPath) {
      recordWatchedVideoSeed({
        courseId: selectedCourse.id,
        courseTitle: selectedCourse.title,
        relativeVideoPath: activeVideoRelPath,
        lessonTitle: activeLesson.title
      }).catch(() => {});
    }
    if (!isLessonCompleted(activeMod, activeLesson)) {
      await markLessonComplete(true);
    }
  }

  async function setSpeed(rate) {
    playbackRate = rate;
    if (videoEl) {
      videoEl.playbackRate = rate;
    }
    const updated = await updateUserPreferences({ playbackRate: rate }).catch(() => null);
    if (updated) onConfigUpdated(updated);
  }

  /** Keyboard shortcuts while watching a lesson (Space play/pause, ←/→ seek ±10s). */
  function handleKeydown(event) {
    if (!selectedCourse || !videoEl) return;
    const tag = (event.target && event.target.tagName) || '';
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON') return;

    if (event.code === 'Space') {
      event.preventDefault();
      if (videoEl.paused) videoEl.play().catch(() => {});
      else videoEl.pause();
    } else if (event.code === 'ArrowLeft') {
      event.preventDefault();
      videoEl.currentTime = Math.max(0, (videoEl.currentTime || 0) - 10);
    } else if (event.code === 'ArrowRight') {
      event.preventDefault();
      const maxT = Number.isFinite(videoEl.duration) ? videoEl.duration : Infinity;
      videoEl.currentTime = Math.min(maxT, (videoEl.currentTime || 0) + 10);
    }
  }

  /** Svelte action attaching delegated link click handling without triggering a11y warnings on static containers. */
  function delegateNotesClicks(node) {
    node.addEventListener('click', handleNotesClick);
    return {
      destroy() {
        node.removeEventListener('click', handleNotesClick);
      }
    };
  }

  /**
   * Handle clicks inside rendered lesson Markdown:
   *   - Routes local quiz links (`./quiz_01/quiz.html`, `quiz_01/quiz.json`, or matched
   *     Google Form URLs) straight into the embedded `QuizPlayer`.
   *   - Routes local `.pdf` links into the inline PDF previewer!
   */
  async function handleNotesClick(event) {
    if (!(event.target instanceof HTMLElement)) return;

    const quizBtn = event.target.closest('[data-quiz-href]');
    if (quizBtn) {
      event.preventDefault();
      const rawHref = (quizBtn.getAttribute('data-quiz-href') || '').trim();
      const cleanHref = rawHref.replace(/^\.\//, '').toLowerCase();

      let matchedIdx = archivedQuizzes.findIndex((entry) => {
        const relJson = (entry.relativeFile || '').replace(/^\.\//, '').toLowerCase();
        const relHtml = (entry.htmlFile || '').replace(/^\.\//, '').toLowerCase();
        const extUrl = (entry.externalUrl || '').trim().toLowerCase();
        const folderPrefix = relJson.includes('/') ? relJson.split('/')[0] + '/' : '';
        return (
          cleanHref === relJson ||
          (relHtml && cleanHref === relHtml) ||
          (extUrl && cleanHref === extUrl) ||
          (folderPrefix && cleanHref.startsWith(folderPrefix))
        );
      });

      if (matchedIdx < 0 && archivedQuizzes.length > 0) {
        matchedIdx = 0;
      }

      if (matchedIdx >= 0) {
        activeQuizIndex = matchedIdx;
        quizExpanded = true;
        statusBanner = '';
        requestAnimationFrame(() => {
          if (quizSectionEl) {
            quizSectionEl.scrollIntoView({ behavior: 'smooth', block: 'start' });
          }
        });
      } else {
        statusBanner =
          'This quiz link has not been archived to disk yet. Open the lesson in Firefox and click "Download Current Lesson" (or visit the quiz once) to archive it!';
      }
      return;
    }

    const assetBtn = event.target.closest('[data-asset-href]');
    if (assetBtn && selectedCourse && activeMod && activeLesson) {
      event.preventDefault();
      const rawHref = (assetBtn.getAttribute('data-asset-href') || '').trim();
      const base = `${activeMod.id}/${activeLesson.id}`;
      const courseRel = normalizeRelativeFromLesson(base, rawHref);
      const abs = await resolveAssetPath(selectedCourse.id, courseRel).catch(() => '');
      if (abs && rawHref.toLowerCase().endsWith('.pdf')) {
        openPdfUrl = toMediaUrl(abs);
      } else if (abs) {
        statusBanner = `Local attachment resolved: ${abs}`;
      }
    }
  }

  async function goToRelativeLesson(delta) {
    const nextIdx = currentFlatIndex + delta;
    if (nextIdx < 0 || nextIdx >= flatLessons.length) return;
    const item = flatLessons[nextIdx];
    await selectLesson(item.mod, item.lesson);
  }

  async function markLessonComplete(autoFromVideo = false) {
    if (!selectedCourse || !activeMod || !activeLesson) return;
    await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'completed',
      modality: autoFromVideo ? 'video' : 'reading',
      target: {
        courseId: selectedCourse.id,
        lessonId: `${activeMod.id}/${activeLesson.id}`,
        platform: selectedCourse.sourcePlatform || 'local',
        title: activeLesson.title,
        url: activeLesson.sourceUrl || undefined
      },
      evaluations: [],
      result: { durationSec: 60 },
      dedupeKey: `desktop_complete:${selectedCourse.id}/${activeMod.id}/${activeLesson.id}:${new Date().toISOString().slice(0, 10)}`
    });
    statusBanner = autoFromVideo
      ? `Finished video — marked "${activeLesson.title}" complete!`
      : `Marked "${activeLesson.title}" complete — streak updated!`;
    await refreshCourseProgress(selectedCourse.id);
    onRefresh();
  }

  async function handleQuizCompleted() {
    if (selectedCourse) {
      await refreshCourseProgress(selectedCourse.id);
    }
    onRefresh();
  }

  function lessonHasQuizAsset(lesson) {
    return (lesson.assets || []).some((a) => a.type === 'quiz');
  }

  function courseCompletedCount(courseId) {
    return (streak.completedLessonsByCourse && streak.completedLessonsByCourse[courseId]) || 0;
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if !selectedCourse}
  <div class="library-header">
    <div>
      <h2>The Library of Loci</h2>
      <p class="muted">
        Your offline courses, mapped across the open UDC branches of your World of <em>Loci</em>.
      </p>
    </div>
    <div style="display: flex; gap: 0.45rem; flex-wrap: wrap; align-items: center;">
      <button
        type="button"
        class={libraryViewMode === 'atlas' ? 'small' : 'secondary small'}
        onclick={() => (libraryViewMode = 'atlas')}
      >
        ✦ Atlas Map
      </button>
      <button
        type="button"
        class={libraryViewMode === 'list' ? 'small' : 'secondary small'}
        onclick={() => (libraryViewMode = 'list')}
      >
        ☰ Shelf List
      </button>
      <button
        type="button"
        class={libraryViewMode === 'insights' ? 'small' : 'secondary small'}
        onclick={() => (libraryViewMode = 'insights')}
      >
        ◈ Library Insights
      </button>
      <button class="secondary small" onclick={onRefresh}>Refresh Shelves</button>
    </div>
  </div>

  <!-- One-click Continue Learning banner -->
  {#if config && config.lastOpened && courses.some((c) => c.id === config.lastOpened.courseId)}
    <div class="card resume-card">
      <div>
        <div class="resume-kicker">Continue Learning</div>
        <strong>{config.lastOpened.courseTitle}</strong>
        <span class="muted"> · {config.lastOpened.lessonTitle}</span>
      </div>
      <button
        onclick={() =>
          openCourse(
            config.lastOpened.courseId,
            config.lastOpened.moduleId,
            config.lastOpened.lessonId
          )}
      >
        Resume Lesson →
      </button>
    </div>
  {/if}

  {#if companion}
    <div class="card companion-strip">
      <strong>{companion.name}</strong> ({companion.role}):
      <span class="muted">"{companion.greeting || 'Ready to learn something new today?'}"</span>
    </div>
  {/if}

  {#if courses.length === 0}
    <div class="card">
      <h3>The Library shelves are empty</h3>
      <p class="muted">
        Download any Thinkific lesson or course with the Firefox extension, or point Anamnesis to your
        existing archive folder in the <strong>Friends &amp; Sync</strong> tab.
      </p>
    </div>
  {:else}
    <!-- Open UDC (Universal Decimal Classification) Library Wing Shelf Bar -->
    <div class="card udc-shelf-bar">
      <div class="udc-shelf-head">
        <strong>Library Wings (Open UDC)</strong>
        <span class="muted udc-note">
          Organized with the open Universal Decimal Classification (CC BY-SA) — infinite decimal branches for your map of <em>Loci</em>.
        </span>
      </div>
      <div class="udc-wings-row">
        <button
          class="wing-chip"
          class:active={activeWingCode === ''}
          onclick={() => (activeWingCode = '')}
        >
          All ({courses.length})
        </button>
        {#each udcWings as w}
          {@const count = courses.filter((c) => c.classification && String(c.classification.code || '').startsWith(w.code)).length}
          <button
            class="wing-chip"
            class:active={activeWingCode === w.code}
            class:dim={count === 0}
            onclick={() => (activeWingCode = activeWingCode === w.code ? '' : w.code)}
            title={`UDC Wing ${w.code}: ${w.label}`}
          >
            {w.code} · {w.label.split(',')[0]}{count > 0 ? ` (${count})` : ''}
          </button>
        {/each}
      </div>
    </div>

    <!-- Inline UDC Shelf Picker when re-shelving a course -->
    {#if editingUdcCourse}
      <div class="card udc-picker-card">
        <div class="udc-picker-head">
          <div>
            <strong>Shelve "{editingUdcCourse.title}" in the Library (UDC)</strong>
            <div class="muted udc-note">Search any subject keyword or enter any custom UDC decimal (e.g. <code>811.112.2'36</code> or <code>811.112.2:78</code>).</div>
          </div>
          <button class="secondary small" onclick={() => (editingUdcCourse = null)}>Close</button>
        </div>

        <div class="udc-search-row">
          <input
            type="text"
            bind:value={udcSearchQuery}
            oninput={handleUdcSearchInput}
            placeholder="Search subjects (German, Music, Woodworking, Godot, 811...)"
          />
        </div>

        {#if udcSuggestions.length > 0}
          <div class="udc-suggestion-list">
            {#each udcSuggestions.slice(0, 8) as s}
              <button
                type="button"
                class="udc-suggestion-chip"
                onclick={() => applyUdcToCourse(s.code, s.label)}
              >
                <code>UDC {s.code}</code> · {s.label}
              </button>
            {/each}
          </div>
        {/if}

        <div class="udc-custom-row">
          <input type="text" bind:value={udcCustomCode} placeholder="Custom UDC code (e.g. 811.112.2)" />
          <input type="text" bind:value={udcCustomLabel} placeholder="Subject label (optional)" />
          <button onclick={() => applyUdcToCourse(udcCustomCode, udcCustomLabel)}>Save Call Number</button>
        </div>
        {#if udcError}
          <p class="udc-error">{udcError}</p>
        {/if}
      </div>
    {/if}

    {#if libraryViewMode === 'insights'}
      <LibraryInsightsView
        analysis={libraryAnalysis}
        refreshing={analysisRefreshing}
        error={analysisError}
        onRefreshAnalysis={handleRefreshAnalysis}
        onOpenLesson={(cId, mId, lId, jumpSec = null) => openCourse(cId, mId, lId, jumpSec)}
      />
    {:else if libraryViewMode === 'atlas'}
      <LociAtlas2D
        courses={orderedCourses}
        {filteredCourses}
        {udcWings}
        {activeWingCode}
        {streak}
        lastOpened={config && config.lastOpened}
        onSelectWing={(code) => (activeWingCode = code)}
        onOpenCourse={(id, modId, lesId) => openCourse(id, modId, lesId)}
        onChangeUdc={(course, ev) => openUdcPicker(course, ev)}
      />
    {:else}
      <div class="course-grid">
        {#each filteredCourses as c}
          {@const done = Math.min(c.lessonsCount, courseCompletedCount(c.id))}
          {@const pct = c.lessonsCount > 0 ? Math.round((done / c.lessonsCount) * 100) : 0}
          {@const ac = analysisByCourseId.get(c.id)}
          <div class="course-card-wrap">
            <button class="course-card" onclick={() => openCourse(c.id)}>
              {#if c.logoPath}
                <img class="course-logo" src={toMediaUrl(c.logoPath)} alt={c.title} />
              {/if}
              <div class="course-title">{c.title}</div>
              <div class="muted">{c.modulesCount} modules · {c.lessonsCount} lessons</div>
              {#if ac && (ac.isPrimer || ac.cefrLevel || ac.inferredLevel || (ac.seriesPosition && ac.seriesSize))}
                <div class="udc-badge-row">
                  {#if ac.isPrimer}
                    <span class="badge ok">Primer · Start Here</span>
                  {/if}
                  {#if ac.cefrLevel}
                    <span class="badge">{ac.cefrLevel}</span>
                  {:else if ac.inferredLevel}
                    <span class="badge">~{ac.inferredLevel}</span>
                  {/if}
                  {#if ac.seriesPosition && ac.seriesSize}
                    <span class="badge">Step {ac.seriesPosition} of {ac.seriesSize}</span>
                  {/if}
                </div>
              {/if}
              {#if c.classification}
                <div class="udc-badge-row">
                  <span class="udc-badge">
                    UDC {c.classification.code} · {c.classification.label}
                  </span>
                </div>
              {/if}
              <div class="progress-wrap">
                <div class="progress-bar">
                  <div class="progress-fill" style={`width:${pct}%`}></div>
                </div>
                <span class="progress-label">{done}/{c.lessonsCount} done ({pct}%)</span>
              </div>
            </button>
            <button
              type="button"
              class="shelve-btn secondary small"
              onclick={(e) => openUdcPicker(c, e)}
              title="Assign or change this course's UDC Library call number"
            >
              {c.classification ? 'Change UDC' : '+ Assign UDC'}
            </button>
          </div>
        {/each}
      </div>
    {/if}
  {/if}
{:else}
  <div class="player-topbar">
    <button class="secondary small" onclick={() => (selectedCourse = null)}>← The Library of Loci</button>
    <div class="course-head-title">
      <strong>{selectedCourse.title}</strong>
      <span class="muted small-meta">
        {activeCourseCompletedCount}/{flatLessons.length} completed
      </span>
    </div>
    <div class="topbar-actions">
      <button
        class="secondary small"
        disabled={currentFlatIndex <= 0}
        onclick={() => goToRelativeLesson(-1)}
      >
        ← Prev
      </button>
      <button
        class="secondary small"
        disabled={currentFlatIndex < 0 || currentFlatIndex >= flatLessons.length - 1}
        onclick={() => goToRelativeLesson(1)}
      >
        Next →
      </button>
      {#if activeLesson}
        {@const alreadyDone = isLessonCompleted(activeMod, activeLesson)}
        <button class="small" class:secondary={alreadyDone} onclick={() => markLessonComplete(false)}>
          {alreadyDone ? '✓ Completed' : '✓ Mark Complete'}
        </button>
      {/if}
    </div>
  </div>

  {#if statusBanner}
    <div class="card status-ok">{statusBanner}</div>
  {/if}

  <div class="player-layout">
    <aside class="sidebar">
      {#each visibleModules as mod}
        {@const modLessons = activeLessonsOf(mod)}
        {@const modDone = modLessons.filter((l) => isLessonCompleted(mod, l)).length}
        <details class="mod-box" open>
          <summary>
            <span>{mod.title}</span>
            <span class="mod-count">{modDone}/{modLessons.length}</span>
          </summary>
          {#each modLessons as lesson}
            {@const done = isLessonCompleted(mod, lesson)}
            <button
              class="lesson-row"
              class:active={activeLesson && activeLesson.id === lesson.id}
              class:completed={done}
              onclick={() => selectLesson(mod, lesson)}
            >
              <span class="check-dot" aria-label={done ? 'Completed' : 'Not completed'}>
                {done ? '✓' : '○'}
              </span>
              <span class="lesson-row-title">{lesson.title}</span>
              {#if lessonHasQuizAsset(lesson)}
                <span class="quiz-dot" title="Includes quiz">📝</span>
              {/if}
            </button>
          {/each}
        </details>
      {/each}
    </aside>

    <section class="lesson-pane">
      {#if activeLesson}
        <div class="lesson-title-row">
          <h2>{activeLesson.title}</h2>
          {#if resumeHint}
            <span class="badge ok">{resumeHint}</span>
          {/if}
        </div>

        {#if activeLessonBookPages.length > 0 || activeLessonRelated.length > 0}
          <div class="card context-links-card">
            {#if activeLessonBookPages.length > 0}
              <div class="ctx-row">
                <span class="ctx-label">Workbook Pages</span>
                <div class="ctx-chips">
                  {#each activeLessonBookPages as bp}
                    <button
                      type="button"
                      class="secondary small"
                      onclick={() => openBookAtRange(bp)}
                    >
                      📖 {bp.bookFile.split('/').pop()} · {formatPageRanges(bp.pages)}
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
            {#if activeLessonRelated.length > 0}
              <div class="ctx-row">
                <span class="ctx-label">Related Lessons</span>
                <div class="ctx-chips">
                  {#each activeLessonRelated as rel}
                    <button
                      type="button"
                      class="secondary small"
                      onclick={() => openCourse(rel.courseId, rel.moduleId, rel.lessonId)}
                    >
                      ↔ {rel.courseTitle}: {rel.lessonTitle} <span class="muted">({rel.score})</span>
                    </button>
                  {/each}
                </div>
              </div>
            {/if}
          </div>
        {/if}

        {#if videoUrl}
          <div class="card">
            <video
              bind:this={videoEl}
              controls
              playsinline
              src={videoUrl}
              onloadedmetadata={handleVideoMetadata}
              ontimeupdate={handleVideoTimeUpdate}
              onpause={() => videoEl && saveVideoPosition(Math.floor(videoEl.currentTime || 0), true)}
              onended={handleVideoEnded}
            >
              <track kind="captions" label="Subtitles" src={captionUrl || ''} default={Boolean(captionUrl)} />
            </video>
            <div class="video-controls-bar">
              <div class="speed-group">
                <span class="muted">Speed:</span>
                {#each SPEED_OPTIONS as spd}
                  <button
                    type="button"
                    class="small"
                    class:secondary={playbackRate !== spd}
                    onclick={() => setSpeed(spd)}
                  >
                    {spd}x
                  </button>
                {/each}
              </div>
              <span class="muted shortcut-hint">Space: Play/Pause · ←/→: ±10s</span>
            </div>
          </div>
        {/if}

        {#if lessonAudios.length > 0}
          <div class="card">
            <h3>Lesson Audio</h3>
            {#each lessonAudios as audio}
              <div class="audio-row">
                <div class="audio-label">{audio.title}</div>
                <audio controls preload="metadata" src={audio.url}></audio>
              </div>
            {/each}
          </div>
        {/if}

        <!-- Inline PDF / Worksheet Viewer -->
        {#if lessonPdfs.length > 0 || openPdfUrl}
          <div class="card">
            <div class="pdf-head">
              <h3>Worksheets &amp; PDFs</h3>
              <div class="pdf-pills">
                {#each lessonPdfs as pdf}
                  {#if pdf.url}
                    <div class="pdf-pill-group">
                      <button
                        type="button"
                        class="small"
                        class:secondary={openPdfUrl !== pdf.url && !openPdfUrl.startsWith(pdf.url + '#')}
                        onclick={() => (openPdfUrl = openPdfUrl === pdf.url || openPdfUrl.startsWith(pdf.url + '#') ? '' : pdf.url)}
                      >
                        📄 {pdf.title}
                      </button>
                      {#if pdf.relativePath}
                        <button
                          type="button"
                          class="small"
                          class:secondary={!(worksheetDrill && worksheetDrill.relativePath === pdf.relativePath)}
                          onclick={() => openWorksheetDrill(pdf)}
                          title="Extract and practice solved exercises from this PDF"
                        >
                          ✎ Practice
                        </button>
                      {/if}
                    </div>
                  {:else if pdf.externalUrl}
                    <a
                      class="pdf-ext-pill"
                      href={pdf.externalUrl}
                      target="_blank"
                      rel="noopener noreferrer"
                    >
                      🔗 {pdf.title} ↗
                    </a>
                  {/if}
                {/each}
                {#if openPdfUrl}
                  <button type="button" class="secondary small" onclick={() => (openPdfUrl = '')}>
                    Close PDF
                  </button>
                {/if}
              </div>
            </div>
            {#if openPdfUrl}
              <iframe class="pdf-frame" src={openPdfUrl} title="Lesson PDF Worksheet"></iframe>
            {/if}
            {#if worksheetLoading}
              <p class="muted ws-status">Extracting solvable exercises from PDF…</p>
            {/if}
            {#if worksheetError}
              <p class="ws-error">{worksheetError}</p>
            {/if}
            {#if worksheetDrill}
              <div class="ws-drill-card">
                <div class="ws-drill-head">
                  <div>
                    <strong>Interactive Worksheet Drill: {worksheetDrill.title}</strong>
                    <div class="muted ws-sub">
                      {worksheetDrill.exercises.length} playable items from {worksheetDrill.solvedExercises}/{worksheetDrill.totalExercises} matched exercises (origin: tier1)
                    </div>
                  </div>
                  <button type="button" class="secondary small" onclick={() => (worksheetDrill = null)}>
                    Close Drill
                  </button>
                </div>

                {#if worksheetDrill.exercises.length === 0}
                  <p class="muted ws-status">
                    No 1-to-1 solved exercises were detected in this PDF (it may be a vocab list, handout, or scanned image PDF).
                  </p>
                {:else}
                  <div class="ws-items">
                    {#each worksheetDrill.exercises.slice(0, 30) as ex, idx}
                      {@const expected = expectedAnswersOf(ex)}
                      {@const ok = worksheetChecked && isWorksheetItemCorrect(ex)}
                      {@const bad = worksheetChecked && !ok}
                      <div class="ws-item" class:ws-ok={ok} class:ws-bad={bad}>
                        <div class="ws-prompt">
                          <span class="badge">{idx + 1} · {ex.kind}</span>
                          <span>{ex.prompt}</span>
                        </div>
                        {#if ex.kind === 'choice.single' && ex.payload && Array.isArray(ex.payload.options)}
                          <div class="ws-choices">
                            {#each ex.payload.options as opt}
                              <button
                                type="button"
                                class="small"
                                class:secondary={worksheetAnswers[ex.id] !== opt}
                                onclick={() => {
                                  worksheetAnswers = { ...worksheetAnswers, [ex.id]: opt };
                                }}
                              >
                                {opt}
                              </button>
                            {/each}
                          </div>
                        {:else}
                          <input
                            type="text"
                            class="ws-input"
                            placeholder={ex.kind === 'cloze' ? 'Fill in the blank(s)…' : 'Type your answer…'}
                            value={worksheetAnswers[ex.id] || ''}
                            oninput={(e) => {
                              worksheetAnswers = { ...worksheetAnswers, [ex.id]: e.currentTarget.value };
                            }}
                          />
                        {/if}
                        {#if worksheetChecked}
                          <div class="ws-feedback">
                            {#if ok}
                              <span class="ws-ok-text">✓ Correct</span>
                            {:else}
                              <span class="ws-bad-text">✗ Answer: {expected[0] || '—'}</span>
                            {/if}
                          </div>
                        {/if}
                      </div>
                    {/each}
                  </div>
                  <div class="ws-actions">
                    <button type="button" onclick={checkWorksheetAnswers}>Check Answers</button>
                    {#if worksheetChecked}
                      {@const missedWs = worksheetDrill.exercises
                        .slice(0, 30)
                        .filter((ex) => !isWorksheetItemCorrect(ex) && expectedAnswersOf(ex).length > 0)}
                      {#if missedWs.length > 0}
                        <button
                          type="button"
                          class="secondary small"
                          onclick={async () => {
                            const deck = `${selectedCourse.title || selectedCourse.id} — Review`;
                            for (const ex of missedWs) {
                              await addCustomFlashcard(
                                deck,
                                ex.prompt,
                                expectedAnswersOf(ex)[0],
                                worksheetDrill.title || ''
                              ).catch(() => {});
                            }
                            worksheetFlashcardNotice = `Saved ${missedWs.length} missed item(s) to "${deck}"!`;
                          }}
                        >
                          + Save {missedWs.length} Missed to Flashcards
                        </button>
                      {/if}
                    {/if}
                    <button
                      type="button"
                      class="secondary small"
                      onclick={() => {
                        worksheetAnswers = {};
                        worksheetChecked = false;
                        worksheetFlashcardNotice = '';
                      }}
                    >
                      Reset
                    </button>
                  </div>
                  {#if worksheetFlashcardNotice}
                    <p class="muted ws-status" style="color: var(--ok, #22c55e);">{worksheetFlashcardNotice}</p>
                  {/if}
                {/if}
              </div>
            {/if}
          </div>
        {/if}

        {#if renderedNotesHtml}
          <div class="card">
            <div class="pdf-head">
              <h3>Lesson Notes</h3>
              <button
                type="button"
                class="small"
                class:secondary={!readingAloud}
                onclick={toggleReadAloud}
              >
                {readingAloud ? '⏹ Stop Reading' : '🔊 Read Aloud'}
              </button>
            </div>
            <div class="notes-md" use:delegateNotesClicks>
              {@html renderedNotesHtml}
            </div>
          </div>
        {/if}

        <!-- Interactive In-Lesson Quiz Player -->
        {#if archivedQuizzes.length > 0}
          {@const done = isLessonCompleted(activeMod, activeLesson)}
          <div class="card quiz-card" id="lesson-quiz-section" bind:this={quizSectionEl}>
            <div class="quiz-section-head">
              <div class="quiz-tabs">
                {#each archivedQuizzes as entry, i}
                  <button
                    type="button"
                    class="small"
                    class:secondary={i !== activeQuizIndex}
                    onclick={() => {
                      activeQuizIndex = i;
                      quizExpanded = true;
                    }}
                  >
                    📝 {entry.quiz.meta.title || `Quiz ${i + 1}`}
                  </button>
                {/each}
              </div>
              <button
                type="button"
                class="secondary small"
                onclick={() => (quizExpanded = !quizExpanded)}
              >
                {quizExpanded ? 'Hide Quiz' : 'Take Quiz'}
              </button>
            </div>

            {#if quizExpanded && activeQuizEntry}
              <QuizPlayer
                quiz={activeQuizEntry.quiz}
                courseId={selectedCourse.id}
                courseTitle={selectedCourse.title}
                lessonId={`${activeMod.id}/${activeLesson.id}`}
                platform={selectedCourse.sourcePlatform || 'local'}
                onCompleted={handleQuizCompleted}
              />
            {/if}
            <div class="quiz-complete-row">
              <button
                type="button"
                class="small"
                class:secondary={done}
                onclick={() => markLessonComplete(false)}
              >
                {done ? '✓ Completed' : '✓ Mark Complete'}
              </button>
            </div>
          </div>
        {/if}

        <!-- Pending quizzes (not downloaded yet) shown clearly instead of broken links -->
        {#if pendingQuizzes.length > 0}
          <div class="card pending-quiz-card">
            <h3>{pendingQuizzes.length === 1 ? 'Quiz Not Yet Shelved' : 'Quizzes Not Yet Shelved'}</h3>
            <p class="muted">
              This lesson points to {pendingQuizzes.length === 1 ? 'a quiz' : `${pendingQuizzes.length} quizzes`} that
              {pendingQuizzes.length === 1 ? " hasn't" : " haven't"} been shelved in your Library yet. Open the quiz in Firefox with
              the Anamnesis extension active to archive it automatically into this lesson:
            </p>
            <ul class="pending-list">
              {#each pendingQuizzes as pq}
                <li>
                  {#if pq.externalUrl}
                    <a href={pq.externalUrl} target="_blank" rel="noopener noreferrer">
                      {pq.externalUrl} ↗
                    </a>
                  {:else}
                    <span>{pq.relativeFile}</span>
                  {/if}
                </li>
              {/each}
            </ul>
          </div>
        {/if}
      {/if}
    </section>
  </div>
{/if}

<style>
  .library-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 1rem;
  }

  .library-header h2 {
    margin: 0;
  }

  .resume-card {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.85rem;
    border-color: var(--border-glow);
    background: linear-gradient(135deg, rgba(23, 232, 226, 0.12), rgba(204, 0, 255, 0.14), rgba(244, 46, 177, 0.1));
    box-shadow: 0 8px 26px rgba(204, 0, 255, 0.15);
  }

  .resume-kicker {
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.09em;
    color: var(--cyan);
    font-weight: 800;
    margin-bottom: 0.2rem;
  }

  .companion-strip {
    border-left: 3px solid var(--pink);
  }

  .context-links-card {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
    border-left: 3px solid var(--cyan);
  }

  .ctx-row {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .ctx-label {
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.07em;
    font-weight: 800;
    color: var(--cyan);
  }

  .ctx-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .pdf-pill-group {
    display: inline-flex;
    gap: 0.25rem;
    align-items: center;
  }

  .ws-status,
  .ws-sub {
    font-size: 0.84rem;
    margin: 0.5rem 0 0 0;
  }

  .ws-error {
    color: var(--err);
    margin: 0.5rem 0 0 0;
  }

  .ws-drill-card {
    margin-top: 0.9rem;
    padding: 0.9rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .ws-drill-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    margin-bottom: 0.75rem;
  }

  .ws-items {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .ws-item {
    padding: 0.65rem 0.75rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--card);
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .ws-item.ws-ok {
    border-color: rgba(46, 224, 152, 0.55);
  }

  .ws-item.ws-bad {
    border-color: rgba(255, 107, 157, 0.55);
  }

  .ws-prompt {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    align-items: center;
    white-space: pre-wrap;
    font-size: 0.92rem;
  }

  .ws-choices {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .ws-input {
    width: 100%;
    max-width: 460px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 0.42rem 0.65rem;
    font-size: 0.9rem;
  }

  .ws-feedback {
    font-size: 0.84rem;
    font-weight: 700;
  }

  .ws-ok-text {
    color: var(--ok);
  }

  .ws-bad-text {
    color: var(--err);
  }

  .ws-actions {
    margin-top: 0.85rem;
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }

  .course-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(280px, 1fr));
    gap: 1.1rem;
  }

  .course-card {
    position: relative;
    overflow: hidden;
    text-align: left;
    background: var(--card);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 1.15rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    box-shadow: var(--shadow-card);
  }

  .course-card::before {
    content: '';
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 3px;
    background: var(--grad-bar);
    opacity: 0.72;
    transition: opacity 0.18s ease;
  }

  .course-card:hover {
    border-color: var(--border-glow);
    transform: translateY(-3px);
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.34), 0 0 18px rgba(23, 232, 226, 0.16);
    filter: none;
  }

  .course-card:hover::before {
    opacity: 1;
  }

  .course-logo {
    max-height: 44px;
    max-width: 168px;
    object-fit: contain;
    margin-bottom: 0.25rem;
    border-radius: 6px;
  }

  .course-title {
    font-size: 1.04rem;
    font-weight: 750;
    letter-spacing: -0.01em;
  }

  .progress-wrap {
    margin-top: 0.45rem;
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .progress-bar {
    height: 7px;
    width: 100%;
    border-radius: 999px;
    background: rgba(154, 134, 224, 0.18);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    background: var(--grad-bar);
    border-radius: 999px;
    transition: width 0.3s ease;
  }

  .progress-label {
    font-size: 0.76rem;
    color: var(--muted);
  }

  .player-topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
    margin-bottom: 1rem;
  }

  .course-head-title {
    display: flex;
    align-items: baseline;
    gap: 0.6rem;
    flex-wrap: wrap;
  }

  .small-meta {
    font-size: 0.82rem;
  }

  .topbar-actions {
    display: flex;
    gap: 0.45rem;
    align-items: center;
  }

  .status-ok {
    border-color: var(--ok);
    color: var(--ok);
  }

  .player-layout {
    display: grid;
    grid-template-columns: 290px 1fr;
    gap: 1.25rem;
  }

  .sidebar {
    max-height: 75vh;
    overflow-y: auto;
  }

  .mod-box {
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 8px;
    margin-bottom: 0.65rem;
    padding: 0.4rem;
  }

  .mod-box summary {
    cursor: pointer;
    font-weight: 600;
    padding: 0.35rem 0.5rem;
    font-size: 0.88rem;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.4rem;
  }

  .mod-count {
    font-size: 0.75rem;
    color: var(--muted);
    font-weight: 500;
  }

  .lesson-row {
    width: 100%;
    text-align: left;
    background: transparent;
    color: var(--text);
    padding: 0.48rem 0.65rem;
    font-weight: 450;
    font-size: 0.85rem;
    border-radius: 8px;
    border: 1px solid transparent;
    box-shadow: none;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.45rem;
  }

  .check-dot {
    font-size: 0.82rem;
    color: var(--muted);
    flex-shrink: 0;
  }

  .lesson-row.completed .check-dot {
    color: var(--ok);
    font-weight: 800;
  }

  .lesson-row-title {
    flex: 1;
  }

  .quiz-dot {
    font-size: 0.78rem;
    opacity: 0.85;
  }

  .lesson-row:hover {
    background: var(--hover);
    transform: none;
    filter: none;
    box-shadow: none;
  }

  .lesson-row.active {
    background: linear-gradient(90deg, rgba(23, 232, 226, 0.16), rgba(204, 0, 255, 0.14));
    border-color: var(--border-glow);
    font-weight: 650;
  }

  .lesson-title-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    flex-wrap: wrap;
    margin-bottom: 0.5rem;
  }

  .lesson-title-row h2 {
    margin: 0;
  }

  video {
    width: 100%;
    max-height: 480px;
    border-radius: 6px;
    background: #000;
  }

  .video-controls-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem;
    margin-top: 0.6rem;
  }

  .speed-group {
    display: flex;
    align-items: center;
    gap: 0.35rem;
    flex-wrap: wrap;
    font-size: 0.84rem;
  }

  .shortcut-hint {
    font-size: 0.78rem;
  }

  .pdf-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem;
  }

  .pdf-head h3 {
    margin: 0;
  }

  .pdf-pills {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
    align-items: center;
  }

  .pdf-ext-pill {
    display: inline-flex;
    align-items: center;
    background: var(--hover);
    color: var(--text);
    border: 1px solid var(--border);
    padding: 0.36rem 0.76rem;
    font-size: 0.8rem;
    font-weight: 650;
    border-radius: 7px;
    text-decoration: none;
    transition: border-color 0.16s ease, background 0.16s ease, box-shadow 0.16s ease;
  }

  .pdf-ext-pill:hover {
    border-color: var(--border-glow);
    background: rgba(23, 232, 226, 0.1);
    box-shadow: 0 0 12px rgba(23, 232, 226, 0.14);
    text-decoration: none;
  }

  .pdf-frame {
    width: 100%;
    height: 540px;
    border: 1px solid var(--border);
    border-radius: 6px;
    margin-top: 0.75rem;
    background: #fff;
  }

  .audio-row {
    margin-top: 0.6rem;
  }

  .audio-label {
    font-size: 0.9rem;
    color: var(--muted);
    margin-bottom: 0.3rem;
  }

  .audio-row audio {
    width: 100%;
  }

  .notes-md {
    font-size: 0.94rem;
    line-height: 1.6;
  }

  .notes-md :global(h2),
  .notes-md :global(h3),
  .notes-md :global(h4) {
    margin: 0.9rem 0 0.4rem;
  }

  .notes-md :global(p) {
    margin: 0.5rem 0;
  }

  .notes-md :global(ul),
  .notes-md :global(ol) {
    padding-left: 1.4rem;
    margin: 0.5rem 0;
  }

  .notes-md :global(blockquote) {
    margin: 0.6rem 0;
    padding: 0.45rem 0.85rem;
    border-left: 3px solid var(--accent);
    background: var(--hover);
    border-radius: 0 6px 6px 0;
  }

  .notes-md :global(.md-img) {
    max-width: 100%;
    border-radius: 6px;
    margin: 0.5rem 0;
    display: block;
  }

  .notes-md :global(.md-quiz-link) {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    padding: 0.25rem 0.65rem;
    margin: 0.15rem 0;
    font-size: 0.88rem;
    border-radius: 6px;
    background: var(--accent);
    color: #fff;
    border: none;
    cursor: pointer;
  }

  .notes-md :global(.md-asset-link) {
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
    padding: 0.2rem 0.55rem;
    font-size: 0.85rem;
    border-radius: 6px;
    background: var(--hover);
    color: var(--text);
    border: 1px solid var(--border);
    cursor: pointer;
  }

  .notes-md :global(.md-ext-link) {
    color: var(--accent);
    text-decoration: underline;
  }

  .notes-md :global(.md-code) {
    background: var(--bg);
    padding: 0.7rem;
    border-radius: 6px;
    overflow-x: auto;
  }

  .quiz-card {
    border-color: var(--accent);
  }

  .quiz-section-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.6rem;
    margin-bottom: 0.9rem;
    padding-bottom: 0.65rem;
    border-bottom: 1px solid var(--border);
  }

  .quiz-tabs {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .quiz-complete-row {
    margin-top: 0.9rem;
    display: flex;
    justify-content: flex-end;
  }

  .pending-quiz-card {
    border-style: dashed;
  }

  .pending-list {
    margin: 0.5rem 0 0;
    padding-left: 1.25rem;
  }

  .pending-list a {
    color: var(--accent);
    word-break: break-all;
  }

  /* Open UDC Library Shelf Bar & Picker */
  .udc-shelf-bar {
    margin-bottom: 1rem;
  }

  .udc-shelf-head {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: 0.5rem;
    margin-bottom: 0.6rem;
  }

  .udc-note {
    font-size: 0.82rem;
  }

  .udc-wings-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .wing-chip {
    padding: 0.34rem 0.72rem;
    font-size: 0.8rem;
    border-radius: 999px;
    background: var(--hover);
    color: var(--text);
    border: 1px solid var(--border);
    box-shadow: none;
  }

  .wing-chip.active {
    background: var(--grad-brand);
    color: #fff;
    border-color: transparent;
    box-shadow: 0 3px 12px rgba(204, 0, 255, 0.3);
  }

  .wing-chip.dim {
    opacity: 0.5;
  }

  .udc-picker-card {
    margin-bottom: 1rem;
    border-color: var(--accent);
  }

  .udc-picker-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    margin-bottom: 0.7rem;
  }

  .udc-search-row input,
  .udc-custom-row input {
    width: 100%;
    padding: 0.48rem 0.65rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 0.88rem;
  }

  .udc-suggestion-list {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    margin: 0.65rem 0;
  }

  .udc-suggestion-chip {
    padding: 0.32rem 0.6rem;
    font-size: 0.82rem;
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
  }

  .udc-suggestion-chip:hover {
    border-color: var(--accent);
  }

  .udc-custom-row {
    display: grid;
    grid-template-columns: 1fr 1.2fr auto;
    gap: 0.5rem;
    margin-top: 0.6rem;
  }

  .udc-error {
    color: #f28b82;
    font-size: 0.85rem;
    margin: 0.5rem 0 0;
  }

  .course-card-wrap {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .course-card-wrap .course-card {
    flex: 1;
  }

  .udc-badge-row {
    margin-top: 0.45rem;
  }

  .udc-badge {
    display: inline-block;
    font-size: 0.74rem;
    font-weight: 650;
    padding: 0.2rem 0.58rem;
    border-radius: 999px;
    background: rgba(23, 232, 226, 0.12);
    border: 1px solid rgba(23, 232, 226, 0.36);
    color: var(--cyan);
  }

  .shelve-btn {
    align-self: flex-end;
  }
</style>
