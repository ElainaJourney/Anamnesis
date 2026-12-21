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
    cancelCourseDownload,
    evaluateOpenResponseFeedback,
    extractPdfWorksheetExercises,
    getAdaptiveLearningPath,
    getAppConfig,
    getComplementaryCourseSuggestions,
    getCourse,
    getCourseDownloadProgress,
    getCourseProgress,
    getDeckDiscoverySnapshot,
    getLessonChallenge,
    getLessonInlineActivities,
    getLessonMarkdown,
    getLessonMediaAssets,
    getLessonQuizzes,
    getLessonSimulationHtml,
    getLibraryAnalysis,
    getUdcWings,
    hydrateOutlineLessonMedia,
    installCurriculumOutline,
    startFullCourseDownload,
    pickAndImportLocalCourseFolder,
    pickAndImportLocalCoursePdf,
    readBinaryAssetDataUrl,
    recordEvent,
    recordWatchedVideoSeed,
    refreshLibraryAnalysis,
    rescuePdfWorksheetWithLlm,
    resolveAssetPath,
    resolveLessonCaptionsPath,
    reviewRescuedWorksheetItem,
    searchUdc,
    setCourseUdc,
    synthesizeReadAloud,
    toMediaUrl,
    updateUserPreferences
  } from './api.js';
  import {
    extractRelativeImagePaths,
    renderLessonMarkdown,
    stripCapturedMediaStreams
  } from './markdown.js';
  import AdaptiveJourneyView from './AdaptiveJourneyView.svelte';
  import ArcadeMinigames from './ArcadeMinigames.svelte';
  import CodeChallengeRunner from './CodeChallengeRunner.svelte';
  import ExpeditionPlayer from './ExpeditionPlayer.svelte';
  import LibraryInsightsView from './LibraryInsightsView.svelte';
  import LociAtlas2D from './LociAtlas2D.svelte';
  import PlacementTestModal from './PlacementTestModal.svelte';
  import QuizPlayer from './QuizPlayer.svelte';
  import UdcSubjectOnboarding from './UdcSubjectOnboarding.svelte';

  let {
    courses = [],
    lociWorld = { characters: [] },
    config = null,
    streak = {},
    initialJump = null,
    onClearInitialJump = () => {},
    openSubjectExplorerRequested = false,
    onClearOpenSubjectExplorer = () => {},
    onStartExpedition = null,
    onStartArcade = null,
    onStartConversation = null,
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
  let audioEl = $state(null);
  let audioCues = $state([]);
  let activeAudioCueIdx = $state(-1);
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
  let lessonSimulationHtml = $state('');
  let simulationOpen = $state(true);
  let lessonChallenge = $state(null);
  let lessonActivities = $state(null);
  let lessonArcadeOpen = $state(false);
  let mediaEndedPrompt = $state(false);
  let activitiesSectionEl = $state(null);
  let nextJourneyStep = $state(null); // kept null/unused outside Path view
  const autoHydrateAttempted = new Set();

  let lessonQuizzes = $state([]);
  let activeQuizIndex = $state(0);
  let quizExpanded = $state(true);
  let statusBanner = $state('');
  let quizSectionEl = $state(null);

  // Open UDC (Universal Decimal Classification) Library Shelf filtering & picker state
  let libraryViewMode = $state('atlas'); // 'atlas' | 'journey' | 'list' | 'insights'
  let showWingsDrawer = $state(false);
  let showLibraryToolsMenu = $state(false);
  let hydratingLessonMedia = $state(false);
  let hydrationError = $state('');
  let prefetchingNextTitle = $state('');
  let prefetchedNextReadyTitle = $state('');
  const attemptedPrefetchKeys = new Set();
  let shelfSuggestions = $state([]);
  let courseSuggestions = $state([]);
  let shelvingSuggestionId = $state('');
  let shelvedSuggestionIds = $state({});
  let sugBanner = $state('');
  let courseDownloadsById = $state({});
  let placementTarget = $state(null); // { courseId, udcCode }
  let hasAnyDecks = $state(false);
  let showSubjectExplorer = $state(false);
  let showLocalImportModal = $state(false);
  let localImportTitle = $state('');
  let localImportUdc = $state('');
  let localImportBusy = $state(false);
  let localImportStatus = $state('');
  let localImportError = $state('');

  $effect(() => {
    if (openSubjectExplorerRequested) {
      selectedCourse = null;
      showSubjectExplorer = true;
      onClearOpenSubjectExplorer();
    }
  });
  let libraryAnalysis = $state(null);
  let analysisRefreshing = $state(false);
  let analysisError = $state('');

  // Inline PDF Worksheet Drill state
  let worksheetDrill = $state(null); // { title, relativePath, pdfSha256, totalExercises, solvedExercises, unresolvedCandidateCount, rescuedCount, usedOcrCache, exercises }
  let worksheetLoading = $state(false);
  let rescuingWorksheet = $state(false);
  let worksheetError = $state('');
  let worksheetAnswers = $state({}); // { [exId]: string }
  let worksheetChecked = $state(false);
  let worksheetFlashcardNotice = $state('');
  let wsDiagByEx = $state({});
  let wsDiagBusyEx = $state('');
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

  async function refreshDeckPresence() {
    const disc = await getDeckDiscoverySnapshot().catch(() => null);
    hasAnyDecks = Boolean(disc && Array.isArray(disc.installedDecks) && disc.installedDecks.length > 0);
  }

  onMount(async () => {
    const [wings, analysis, disc] = await Promise.all([
      getUdcWings().catch(() => []),
      getLibraryAnalysis().catch(() => null),
      getDeckDiscoverySnapshot().catch(() => null)
    ]);
    udcWings = wings;
    libraryAnalysis = analysis;
    hasAnyDecks = Boolean(disc && Array.isArray(disc.installedDecks) && disc.installedDecks.length > 0);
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

  function applyWorksheetPayload(title, relativePath, res) {
    worksheetDrill = {
      title,
      relativePath,
      pdfSha256: res.pdfSha256 || '',
      totalExercises: res.totalExercises || 0,
      solvedExercises: res.solvedExercises || 0,
      unresolvedCandidateCount: res.unresolvedCandidateCount || 0,
      rescuedCount: res.rescuedCount || 0,
      usedOcrCache: Boolean(res.usedOcrCache),
      exercises: res.exercises || []
    };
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
    wsDiagByEx = {};
    try {
      const res = await extractPdfWorksheetExercises(selectedCourse.id, pdf.relativePath);
      applyWorksheetPayload(pdf.title, pdf.relativePath, res);
    } catch (err) {
      worksheetError = String(err || 'Could not extract exercises from this PDF.');
      worksheetDrill = null;
    } finally {
      worksheetLoading = false;
    }
  }

  async function handleRescueWorksheet() {
    if (!selectedCourse || !worksheetDrill || rescuingWorksheet) return;
    rescuingWorksheet = true;
    worksheetError = '';
    try {
      const res = await rescuePdfWorksheetWithLlm(selectedCourse.id, worksheetDrill.relativePath);
      if (res) {
        applyWorksheetPayload(worksheetDrill.title, worksheetDrill.relativePath, res);
      }
    } catch (err) {
      worksheetError = String(err || 'Could not rescue skipped exercises from this PDF.');
    } finally {
      rescuingWorksheet = false;
    }
  }

  async function handleReviewRescuedItem(ex, action) {
    if (!selectedCourse || !worksheetDrill) return;
    worksheetError = '';
    try {
      const typed = String(worksheetAnswers[ex.id] || '').trim();
      const updatedAnswer =
        action === 'verify'
          ? typed || expectedAnswersOf(ex)[0] || null
          : null;
      const res = await reviewRescuedWorksheetItem({
        courseId: selectedCourse.id,
        relativePdfPath: worksheetDrill.relativePath,
        exerciseId: ex.id,
        action,
        updatedAnswer
      });
      if (res) {
        applyWorksheetPayload(worksheetDrill.title, worksheetDrill.relativePath, res);
      }
    } catch (err) {
      worksheetError = String(err || 'Could not update rescued item.');
    }
  }

  async function handleWsDiagnostic(ex) {
    const typed = String(worksheetAnswers[ex.id] || '').trim();
    if (!typed || !selectedCourse) return;
    wsDiagBusyEx = ex.id;
    try {
      const expected = expectedAnswersOf(ex);
      const fb = await evaluateOpenResponseFeedback({
        courseId: selectedCourse.id,
        subjectUdc: selectedCourse.classification?.code || '',
        prompt: ex.prompt || '',
        learnerResponse: typed,
        expectedAnswer: expected[0] || null,
        teacherNotes: ex.grader?.feedback || null
      });
      if (fb) wsDiagByEx = { ...wsDiagByEx, [ex.id]: fb };
    } catch (err) {
      worksheetError = String(err || 'Could not check response.');
    } finally {
      wsDiagBusyEx = '';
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
    const gradable = worksheetDrill.exercises.filter((ex) => expectedAnswersOf(ex).length > 0);
    const total = gradable.length;
    if (total === 0) return;
    const correctCount = gradable.filter((ex) => isWorksheetItemCorrect(ex)).length;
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

  $effect(() => {
    if (initialJump && initialJump.courseId) {
      const target = initialJump;
      onClearInitialJump();
      openCourse(
        target.courseId,
        target.moduleId || null,
        target.lessonId || null,
        typeof target.startSec === 'number' ? target.startSec : null
      );
    }
  });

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
  const activeOutlineMediaAsset = $derived.by(() => {
    if (!activeLesson || !Array.isArray(activeLesson.assets)) return null;
    const outlineAssets = activeLesson.assets.filter((a) => a && a.status === 'outline');
    for (const a of outlineAssets) {
      const kind = a.assetType || a.type || '';
      if (kind === 'simulation' && !lessonSimulationHtml) return a;
      if (kind === 'video' && !videoUrl) return a;
      if (kind === 'pdf' && !lessonPdfs.some((p) => p && p.url)) return a;
    }
    return null;
  });

  function outlineOriginLabel(asset) {
    const src = String((asset && asset.sourcePlatform) || '').toLowerCase();
    if (src.startsWith('ia:')) return 'Internet Archive (MIT OpenCourseWare)';
    if (src.startsWith('peertube:')) return 'Blender Foundation PeerTube (video.blender.org)';
    if (src.startsWith('phet:')) return 'PhET Interactive Simulations (CU Boulder)';
    if (src.startsWith('dib_kap:')) return 'COERLL Deutsch im Blick (UT Austin)';
    if (src.startsWith('pdf:')) return 'Open Textbook PDF origin';
    return 'Kolibri Studio open storage';
  }

  const courseAttribution = $derived.by(() => {
    if (!selectedCourse) return null;
    const lic = String(selectedCourse.license || '').toUpperCase();
    const plat = String(selectedCourse.sourcePlatform || '').toLowerCase();
    const inst = selectedCourse.instructor || '';
    const url = selectedCourse.sourceUrl || '';
    if (plat.includes('mit-ocw')) {
      return {
        badge: 'CC BY-NC-SA 4.0 (Non-Commercial)',
        text: `${inst ? `${inst}, ` : ''}${selectedCourse.title}, Massachusetts Institute of Technology: MIT OpenCourseWare (`,
        linkText: 'ocw.mit.edu',
        linkUrl: url || 'https://ocw.mit.edu',
        tail: '). Independent open player — not affiliated with or endorsed by MIT.'
      };
    }
    if (plat.includes('blender-studio')) {
      return {
        badge: 'CC BY 4.0',
        text: `Official open training by ${inst || 'Blender Foundation'} (`,
        linkText: 'video.blender.org',
        linkUrl: url || 'https://video.blender.org',
        tail: '). Optional companion tool: Blender 4.x Bridge plugin.'
      };
    }
    if (plat.includes('phet-labs')) {
      return {
        badge: 'CC BY 4.0',
        text: 'Interactive HTML5 simulations by PhET Interactive Simulations, University of Colorado Boulder (',
        linkText: 'phet.colorado.edu',
        linkUrl: url || 'https://phet.colorado.edu',
        tail: '). Runs 100% offline once downloaded.'
      };
    }
    if (plat.includes('openstax')) {
      return {
        badge: 'CC BY 4.0',
        text: 'Access for free at ',
        linkText: 'openstax.org',
        linkUrl: url || 'https://openstax.org',
        tail: ' — Peer-reviewed open textbook from Rice University.'
      };
    }
    if (plat.includes('coerll')) {
      return {
        badge: 'CC BY 4.0',
        text: 'Deutsch im Blick open German course by COERLL, University of Texas at Austin (',
        linkText: 'coerll.utexas.edu/dib',
        linkUrl: url || 'https://coerll.utexas.edu/dib/',
        tail: ').'
      };
    }
    if (lic === 'CC-BY-NC-SA-4.0' || plat.includes('khan')) {
      return {
        badge: 'CC BY-NC-SA 4.0 (Non-Commercial)',
        text: 'Note: All Khan Academy content is available for free at ',
        linkText: 'www.khanacademy.org',
        linkUrl: 'https://www.khanacademy.org',
        tail: '. Independent open player — not affiliated with or endorsed by Khan Academy.'
      };
    }
    return null;
  });

  const courseHasOutlineLessons = $derived.by(() => {
    if (!selectedCourse || !Array.isArray(selectedCourse.modules)) return false;
    const prefixRe = /^(kolibri|ia|peertube|phet|pdf|dib_kap):/i;
    for (const m of selectedCourse.modules) {
      for (const l of activeLessonsOf(m)) {
        if (Array.isArray(l.assets) && l.assets.some((a) => a && prefixRe.test(String(a.sourcePlatform || '')))) {
          return true;
        }
      }
    }
    return false;
  });

  const hasUrgentCourseSuggestion = $derived(
    courseSuggestions.some((s) => s.reasonKind === 'struggle_support' || s.reasonKind === 'course_ending')
  );

  function outlineAssetExpectedFile(asset) {
    const kind = (asset && (asset.assetType || asset.type)) || '';
    if (kind === 'simulation') return 'simulation.html';
    if (kind === 'pdf') return 'document.pdf';
    return 'video.mp4';
  }

  async function refreshShelfSuggestions() {
    if (courses.length === 0 && !hasAnyDecks) {
      shelfSuggestions = [];
      return;
    }
    const list = await getComplementaryCourseSuggestions({
      udcCode: activeWingCode || null,
      limit: 3
    }).catch(() => []);
    shelfSuggestions = Array.isArray(list) ? list : [];
  }

  async function refreshCourseSuggestions(courseId) {
    if (!courseId) {
      courseSuggestions = [];
      return;
    }
    const list = await getComplementaryCourseSuggestions({
      focusCourseId: courseId,
      limit: 3
    }).catch(() => []);
    courseSuggestions = Array.isArray(list) ? list : [];
  }

  async function refreshCourseDownloads() {
    const prevRunningForSelected =
      selectedCourse && courseDownloadsById[selectedCourse.id]?.state === 'running';
    const list = await getCourseDownloadProgress(null).catch(() => []);
    const map = {};
    if (Array.isArray(list)) {
      for (const p of list) map[p.courseId] = p;
    }
    courseDownloadsById = map;
    if (
      prevRunningForSelected &&
      selectedCourse &&
      map[selectedCourse.id] &&
      map[selectedCourse.id].state !== 'running'
    ) {
      const targetId = selectedCourse.id;
      // Silently refresh metadata only — never interrupt active <video> playback!
      const refreshed = await getCourse(targetId).catch(() => null);
      if (refreshed && selectedCourse && selectedCourse.id === targetId) {
        selectedCourse = refreshed;
      }
    }
  }

  $effect(() => {
    const anyRunning = Object.values(courseDownloadsById).some((p) => p && p.state === 'running');
    if (!anyRunning) return;
    const timer = setInterval(() => {
      refreshCourseDownloads();
    }, 1500);
    return () => clearInterval(timer);
  });

  async function handleShelveSuggestedCourse(sug, mode = 'one_ahead') {
    if (!sug || !sug.frameworkId || shelvingSuggestionId) return;
    shelvingSuggestionId = sug.frameworkId;
    sugBanner = '';
    try {
      const manifest = await installCurriculumOutline(sug.frameworkId, null, mode);
      if (manifest) {
        shelvedSuggestionIds = { ...shelvedSuggestionIds, [sug.frameworkId]: manifest.id };
        if (mode === 'full_course') {
          sugBanner = `Added "${manifest.title}" and started downloading all ${sug.topicCount} lessons offline in the background.`;
          await refreshCourseDownloads();
        } else {
          sugBanner = `Added "${manifest.title}" in 1-Lesson-Ahead mode — Lesson 1 is downloading quietly offline.`;
          getAppConfig().then((c) => c && onConfigUpdated(c)).catch(() => {});
        }
        onRefresh();
      }
    } catch (err) {
      sugBanner = `Could not add "${sug.title}": ${err}`;
    } finally {
      shelvingSuggestionId = '';
    }
  }

  async function handleStartFullCourseDownload(courseId) {
    if (!courseId) return;
    sugBanner = '';
    hydrationError = '';
    try {
      await startFullCourseDownload(courseId);
      await refreshCourseDownloads();
    } catch (err) {
      hydrationError = String(err || 'Could not start full-course download.');
      sugBanner = hydrationError;
    }
  }

  async function handleCancelFullCourseDownload(courseId) {
    if (!courseId) return;
    await cancelCourseDownload(courseId).catch(() => {});
    await refreshCourseDownloads();
  }

  async function handlePlacementApplied(report) {
    placementTarget = null;
    if (report && report.message) {
      statusBanner = report.message;
      sugBanner = report.message;
    }
    getAppConfig().then((c) => c && onConfigUpdated(c)).catch(() => {});
    onRefresh();
    if (report && report.recommendedStart) {
      const rs = report.recommendedStart;
      await openCourse(rs.courseId, rs.moduleId, rs.lessonId);
    } else if (selectedCourse) {
      await openCourse(selectedCourse.id, activeMod?.id || null, activeLesson?.id || null);
    }
  }

  async function togglePrefetchNextLesson(checked) {
    const updated = await updateUserPreferences({ prefetchNextLesson: Boolean(checked) }).catch(() => null);
    if (updated) onConfigUpdated(updated);
    if (checked) {
      maybePrefetchOneLessonAhead();
    } else {
      prefetchingNextTitle = '';
      prefetchedNextReadyTitle = '';
    }
  }

  async function maybePrefetchOneLessonAhead() {
    if (!config || !config.prefetchNextLesson) return;
    if (!selectedCourse || currentFlatIndex < 0 || hydratingLessonMedia || prefetchingNextTitle) return;
    const nextItem = flatLessons[currentFlatIndex + 1];
    if (!nextItem || !nextItem.mod || !nextItem.lesson) return;
    const outlineAsset = (nextItem.lesson.assets || []).find((a) => a && a.status === 'outline');
    if (!outlineAsset) return;

    const targetCourseId = selectedCourse.id;
    const targetModId = nextItem.mod.id;
    const targetLessonId = nextItem.lesson.id;
    const targetTitle = nextItem.lesson.title;
    const key = `${targetCourseId}/${targetModId}/${targetLessonId}`;
    if (attemptedPrefetchKeys.has(key)) return;

    // Skip if already present on disk.
    const expectedFile = outlineAssetExpectedFile(outlineAsset);
    const existingAbs = await resolveAssetPath(targetCourseId, `${targetModId}/${targetLessonId}/${expectedFile}`).catch(() => '');
    if (existingAbs) {
      prefetchedNextReadyTitle = targetTitle;
      attemptedPrefetchKeys.add(key);
      return;
    }

    attemptedPrefetchKeys.add(key);
    prefetchingNextTitle = targetTitle;
    try {
      const rep = await hydrateOutlineLessonMedia(targetCourseId, targetModId, targetLessonId);
      if (rep && selectedCourse && selectedCourse.id === targetCourseId) {
        // Silently refresh course metadata only — never interrupt active <video> playback!
        const refreshed = await getCourse(targetCourseId).catch(() => null);
        if (refreshed && selectedCourse && selectedCourse.id === targetCourseId) {
          selectedCourse = refreshed;
        }
        prefetchedNextReadyTitle = targetTitle;
      }
    } catch (_) {
      // Quiet best-effort prefetch: learner can still download manually on the next lesson.
    } finally {
      if (prefetchingNextTitle === targetTitle) prefetchingNextTitle = '';
    }
  }

  const nextFlatLesson = $derived(
    currentFlatIndex >= 0 && currentFlatIndex < flatLessons.length - 1
      ? flatLessons[currentFlatIndex + 1]
      : null
  );

  const lessonArcadeCards = $derived.by(() => {
    const out = [];
    const seen = new Set();
    const wingUdc = (selectedCourse && selectedCourse.classification && selectedCourse.classification.code) || '001';
    const langIso = String(wingUdc).startsWith('811.112.2') ? 'de' : 'en';
    const steps = (lessonActivities && Array.isArray(lessonActivities.steps)) ? lessonActivities.steps : [];
    for (const s of steps) {
      if ((s.kind === 'choice.single' || s.kind === 'cloze') && Array.isArray(s.options) && s.options.length >= 4 && s.answer) {
        const key = s.cardKey || s.prompt;
        if (seen.has(key)) continue;
        seen.add(key);
        const distractors = s.options.filter((o) => String(o).toLowerCase() !== String(s.answer).toLowerCase()).slice(0, 3);
        if (distractors.length >= 3) {
          out.push({
            cardKey: key,
            courseId: selectedCourse?.id || '',
            lessonId: activeMod && activeLesson ? `${activeMod.id}/${activeLesson.id}` : '',
            udcCode: wingUdc,
            languageIso: langIso,
            prompt: s.prompt,
            answer: s.answer,
            distractors,
            audioPath: s.audioPath || null,
            mediaDeckId: s.mediaDeckId || null
          });
        }
      }
    }
    for (const entry of archivedQuizzes) {
      for (const q of (entry.quiz && entry.quiz.questions) || []) {
        if (q.type === 'radio' && Array.isArray(q.options) && q.options.length >= 4 && Array.isArray(q.correct) && q.correct.length === 1) {
          const ans = q.correct[0];
          const key = `${selectedCourse?.id}/${q.id}`;
          if (seen.has(key)) continue;
          seen.add(key);
          const distractors = q.options.filter((o) => String(o).toLowerCase() !== String(ans).toLowerCase()).slice(0, 3);
          if (distractors.length >= 3) {
            out.push({
              cardKey: key,
              courseId: selectedCourse?.id || '',
              lessonId: activeMod && activeLesson ? `${activeMod.id}/${activeLesson.id}` : '',
              udcCode: wingUdc,
              languageIso: langIso,
              prompt: q.question,
              answer: ans,
              distractors,
              audioPath: null,
              mediaDeckId: null
            });
          }
        }
      }
    }
    return out;
  });

  const totalActivityCount = $derived(
    ((lessonActivities && lessonActivities.steps) ? lessonActivities.steps.length : 0) +
      archivedQuizzes.length +
      (lessonChallenge ? 1 : 0)
  );

  function scrollToLessonActivities() {
    if (activitiesSectionEl) {
      activitiesSectionEl.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }
  }

  $effect(() => {
    courses.length;
    activeWingCode;
    hasAnyDecks;
    if (!selectedCourse) {
      refreshShelfSuggestions();
    }
  });

  async function handleHydrateOutlineMedia() {
    if (!selectedCourse || !activeMod || !activeLesson || hydratingLessonMedia) return;
    hydratingLessonMedia = true;
    hydrationError = '';
    statusBanner = '';
    try {
      const rep = await hydrateOutlineLessonMedia(
        selectedCourse.id,
        activeMod.id,
        activeLesson.id
      );
      if (rep) {
        statusBanner = rep.message || 'Lesson media downloaded and ready offline.';
        // Reload manifest & current lesson so the new video/captions mount immediately!
        await openCourse(selectedCourse.id, activeMod.id, activeLesson.id);
      }
    } catch (err) {
      hydrationError = String(err || 'Could not download lesson media right now.');
    } finally {
      hydratingLessonMedia = false;
      maybePrefetchOneLessonAhead();
    }
  }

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
    refreshCourseSuggestions(courseId);
    refreshCourseDownloads();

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
    audioCues = [];
    activeAudioCueIdx = -1;
    openPdfUrl = '';
    lessonSimulationHtml = '';
    simulationOpen = true;
    lessonChallenge = null;
    lessonActivities = null;
    lessonArcadeOpen = false;
    mediaEndedPrompt = false;
    lessonQuizzes = [];
    activeQuizIndex = 0;
    quizExpanded = true;
    statusBanner = '';
    hydrationError = '';
    hydratingLessonMedia = false;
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
      'audio.vtt',
      'captions.vtt',
      'transcript.vtt',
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

    // 2. PDF worksheets / slides & archived audio files (Filesystem-as-Database discovery +
    //    automatic magic-byte rescue for legacy `.pdf`-named audio downloads!)
    const audioExtRe = /\.(mp3|m4a|wav|ogg|oga|flac|opus|aac|weba)$/i;
    const resolvedPdfs = [];
    const resolvedAudios = [];

    const discoveredMedia = await getLessonMediaAssets(courseId, mod.id, lesson.id).catch(() => []);
    if (Array.isArray(discoveredMedia) && discoveredMedia.length > 0) {
      for (const item of discoveredMedia) {
        if (!item) continue;
        if (item.kind === 'audio') {
          let srcUrl = '';
          if (item.misnamedAudioMime && item.courseRelativePath) {
            srcUrl = await readBinaryAssetDataUrl(
              courseId,
              item.courseRelativePath,
              item.misnamedAudioMime
            ).catch(() => '');
          }
          if (!srcUrl && item.absolutePath) {
            srcUrl = toMediaUrl(item.absolutePath);
          }
          if (srcUrl) {
            resolvedAudios.push({
              title: item.title || item.relativeFile.split('/').pop() || 'Audio',
              url: srcUrl,
              relativePath: item.courseRelativePath || '',
              lessonRelativeFile: item.relativeFile || ''
            });
          }
        } else if (item.kind === 'pdf') {
          if (item.absolutePath) {
            resolvedPdfs.push({
              title: item.title || item.relativeFile.split('/').pop() || 'Worksheet.pdf',
              url: toMediaUrl(item.absolutePath),
              relativePath: item.courseRelativePath || '',
              externalUrl: item.externalUrl || ''
            });
          } else if (item.externalUrl) {
            resolvedPdfs.push({
              title: item.title || 'Worksheet.pdf',
              url: '',
              externalUrl: item.externalUrl
            });
          }
        }
      }
    } else {
      // Fallback for web preview mode (when Tauri IPC is unavailable)
      const pdfAssets = assets.filter(
        (a) =>
          (a.type === 'pdf' || (a.file && a.file.toLowerCase().endsWith('.pdf'))) &&
          (a.file || a.externalUrl)
      );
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

      const audioAssets = assets.filter(
        (a) => (a.type === 'audio' || audioExtRe.test(a.file || '')) && a.file
      );
      for (const a of audioAssets) {
        const res = await resolveLessonFileWithRel(a.file, []);
        if (res.abs) {
          resolvedAudios.push({
            title: a.file.split('/').pop() || 'Audio',
            url: toMediaUrl(res.abs),
            relativePath: res.rel,
            lessonRelativeFile: a.file
          });
        }
      }
      if (resolvedAudios.length === 0) {
        const fallbackAudio = await resolveLessonFileWithRel('', [
          'audio.mp3',
          'audio.m4a',
          'audio.ogg',
          'audio.wav',
          'audio.opus',
          'lesson.mp3',
          'podcast.mp3'
        ]);
        if (fallbackAudio.abs) {
          resolvedAudios.push({
            title: fallbackAudio.rel.split('/').pop() || 'Audio',
            url: toMediaUrl(fallbackAudio.abs),
            relativePath: fallbackAudio.rel,
            lessonRelativeFile: fallbackAudio.rel.split('/').pop() || ''
          });
        }
      }
    }
    lessonPdfs = resolvedPdfs;
    lessonAudios = resolvedAudios;

    // Load clickable `.vtt` transcript cues for standalone audio lessons.
    if (!videoUrl && resolvedAudios.length > 0 && captionUrl) {
      fetch(captionUrl)
        .then((r) => (r.ok ? r.text() : ''))
        .then((raw) => {
          if (raw) audioCues = parseInlineVttCues(raw);
        })
        .catch(() => {});
    }

    // 3. Discover ALL quizzes on disk (even if course.json status was stale), lesson notes, offline simulation HTML, coding challenges, and inline lesson activities
    const [notesText, quizzes, simHtml, chData, inlineAct] = await Promise.all([
      getLessonMarkdown(courseId, mod.id, lesson.id).catch(() => ''),
      getLessonQuizzes(courseId, mod.id, lesson.id).catch(() => []),
      getLessonSimulationHtml(courseId, mod.id, lesson.id).catch(() => null),
      getLessonChallenge(courseId, mod.id, lesson.id).catch(() => null),
      getLessonInlineActivities(courseId, mod.id, lesson.id, 6).catch(() => null)
    ]);

    lessonQuizzes = quizzes || [];
    lessonNotes = notesText || '';
    lessonSimulationHtml = simHtml || '';
    lessonChallenge = chData || null;
    lessonActivities = inlineAct || null;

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

    if (!activeOutlineMediaAsset) {
      maybePrefetchOneLessonAhead();
    } else {
      const autoKey = `${courseId}/${mod.id}/${lesson.id}`;
      if (!autoHydrateAttempted.has(autoKey) && !hydratingLessonMedia) {
        autoHydrateAttempted.add(autoKey);
        handleHydrateOutlineMedia();
      }
    }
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
    const plain = stripCapturedMediaStreams(lessonNotes)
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

  function parseVttTimeSec(raw) {
    const token = String(raw || '').trim().split(/\s+/)[0].replace(',', '.');
    const parts = token.split(':').map(Number);
    if (parts.some((n) => !Number.isFinite(n) || n < 0)) return null;
    if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2];
    if (parts.length === 2) return parts[0] * 60 + parts[1];
    return null;
  }

  function parseInlineVttCues(raw) {
    const lines = String(raw || '').replace(/^\uFEFF/, '').split(/\r?\n/);
    const cues = [];
    for (let i = 0; i < lines.length; i++) {
      const line = lines[i].trim();
      const arrow = line.indexOf('-->');
      if (arrow === -1) continue;
      const start = parseVttTimeSec(line.slice(0, arrow));
      const end = parseVttTimeSec(line.slice(arrow + 3));
      const textParts = [];
      while (i + 1 < lines.length && lines[i + 1].trim() !== '') {
        i++;
        textParts.push(lines[i].replace(/<[^>]+>/g, '').trim());
      }
      const text = textParts.join(' ').trim();
      if (start !== null && end !== null && text) {
        cues.push({ start, end, text });
      }
    }
    return cues;
  }

  function handleAudioMetadata() {
    if (!audioEl || !activeMod || !activeLesson || videoUrl) return;
    audioEl.playbackRate = playbackRate;
    const lessonKey = `${activeMod.id}/${activeLesson.id}`;
    const savedPos = (courseProgress.videoPositions && courseProgress.videoPositions[lessonKey]) || 0;
    const duration = Number.isFinite(audioEl.duration) ? audioEl.duration : 0;
    if (pendingJumpSec !== null) {
      const target = Math.max(0, pendingJumpSec);
      pendingJumpSec = null;
      audioEl.currentTime = duration > 0 ? Math.min(duration, target) : target;
      lastSavedSecond = target;
      resumeHint = `Jumped to ${formatSeconds(target)}`;
    } else if (savedPos > 5 && (duration === 0 || savedPos < duration - 5)) {
      audioEl.currentTime = savedPos;
      lastSavedSecond = savedPos;
      resumeHint = `Resumed at ${formatSeconds(savedPos)}`;
    }
  }

  function handleAudioTimeUpdate() {
    if (!audioEl || videoUrl) return;
    const t = audioEl.currentTime || 0;
    if (audioCues.length > 0) {
      const idx = audioCues.findIndex((c) => t >= c.start && t <= c.end + 0.25);
      if (idx !== activeAudioCueIdx) activeAudioCueIdx = idx;
    }
    const nowSec = Math.floor(t);
    if (nowSec > 5 && Math.abs(nowSec - lastSavedSecond) >= 15) {
      saveMediaPosition(nowSec, false, 'audio');
    }
  }

  async function handleAudioEnded(audio) {
    if (!selectedCourse || !activeMod || !activeLesson) return;
    const duration = audioEl && Number.isFinite(audioEl.duration) ? Math.floor(audioEl.duration) : 0;
    if (duration > 0 && !videoUrl) {
      await saveMediaPosition(duration, true, 'audio');
    }
    if (audio && audio.relativePath) {
      recordWatchedVideoSeed({
        courseId: selectedCourse.id,
        courseTitle: selectedCourse.title,
        relativeVideoPath: audio.relativePath,
        lessonTitle: activeLesson.title
      }).catch(() => {});
    }
    if (!videoUrl && !isLessonCompleted(activeMod, activeLesson)) {
      await markLessonComplete(true);
    }
    mediaEndedPrompt = true;
  }

  function seekAudioCue(sec) {
    if (!audioEl) return;
    audioEl.currentTime = Math.max(0, sec);
    audioEl.play().catch(() => {});
  }

  async function saveVideoPosition(positionSec, force = false) {
    return saveMediaPosition(positionSec, force, 'video');
  }

  async function saveMediaPosition(positionSec, force = false, mediaModality = 'video') {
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

    const el = mediaModality === 'audio' ? audioEl : videoEl;
    const duration = el && Number.isFinite(el.duration) ? el.duration : 0;
    const progress = duration > 0 ? Math.min(1, Number((positionSec / duration).toFixed(3))) : null;

    await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: mediaModality === 'audio' ? 'listened' : 'watched',
      modality: mediaModality,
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
    mediaEndedPrompt = true;
  }

  async function setSpeed(rate) {
    playbackRate = rate;
    if (videoEl) {
      videoEl.playbackRate = rate;
    }
    if (audioEl) {
      audioEl.playbackRate = rate;
    }
    const updated = await updateUserPreferences({ playbackRate: rate }).catch(() => null);
    if (updated) onConfigUpdated(updated);
  }

  /** Keyboard shortcuts while watching or listening to a lesson (Space play/pause, ←/→ seek ±10s). */
  function handleKeydown(event) {
    const mediaEl = videoEl || audioEl;
    if (!selectedCourse || !mediaEl) return;
    const tag = (event.target && event.target.tagName) || '';
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || tag === 'BUTTON') return;

    if (event.code === 'Space') {
      event.preventDefault();
      if (mediaEl.paused) mediaEl.play().catch(() => {});
      else mediaEl.pause();
    } else if (event.code === 'ArrowLeft') {
      event.preventDefault();
      mediaEl.currentTime = Math.max(0, (mediaEl.currentTime || 0) - 10);
    } else if (event.code === 'ArrowRight') {
      event.preventDefault();
      const maxT = Number.isFinite(mediaEl.duration) ? mediaEl.duration : Infinity;
      mediaEl.currentTime = Math.min(maxT, (mediaEl.currentTime || 0) + 10);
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
      const lowerCourseRel = courseRel.toLowerCase();
      const lowerRaw = rawHref.replace(/^\.\//, '').toLowerCase();

      // Match audio player track first (also catches legacy misnamed `.pdf` files detected as audio!)
      const audioIdx = lessonAudios.findIndex((a) => {
        const rel = String(a.relativePath || '').toLowerCase();
        const lRel = String(a.lessonRelativeFile || '').toLowerCase();
        const titleLower = String(a.title || '').toLowerCase();
        return (
          (rel && rel === lowerCourseRel) ||
          (lRel && lRel === lowerRaw) ||
          (titleLower && lowerRaw.endsWith('/' + titleLower)) ||
          (titleLower && lowerRaw === titleLower)
        );
      });
      if (audioIdx >= 0) {
        requestAnimationFrame(() => {
          const targetEl = document.querySelector(`audio[data-audio-idx="${audioIdx}"]`);
          if (targetEl) {
            targetEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
            targetEl.play().catch(() => {});
          }
        });
        return;
      }

      const abs = await resolveAssetPath(selectedCourse.id, courseRel).catch(() => '');
      if (abs && /\.(mp3|m4a|wav|ogg|oga|flac|opus|aac|weba)(\?|$|#)/i.test(rawHref)) {
        const nextIdx = lessonAudios.length;
        lessonAudios = [
          ...lessonAudios,
          {
            title: rawHref.split('/').pop() || 'Audio',
            url: toMediaUrl(abs),
            relativePath: courseRel,
            lessonRelativeFile: rawHref.replace(/^\.\//, '')
          }
        ];
        requestAnimationFrame(() => {
          const targetEl = document.querySelector(`audio[data-audio-idx="${nextIdx}"]`);
          if (targetEl) {
            targetEl.scrollIntoView({ behavior: 'smooth', block: 'center' });
            targetEl.play().catch(() => {});
          }
        });
      } else if (abs && rawHref.toLowerCase().endsWith('.pdf')) {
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

  async function handleQuizCompleted(autoCompleteLesson = false) {
    if (autoCompleteLesson && selectedCourse && activeMod && activeLesson && !isLessonCompleted(activeMod, activeLesson)) {
      await markLessonComplete(false);
      return;
    }
    if (selectedCourse) {
      await refreshCourseProgress(selectedCourse.id);
    }
    onRefresh();
  }

  async function completeAndAdvanceLesson() {
    if (selectedCourse && activeMod && activeLesson && !isLessonCompleted(activeMod, activeLesson)) {
      await markLessonComplete(false);
    }
    if (nextFlatLesson) {
      await goToRelativeLesson(1);
    }
  }

  function lessonHasQuizAsset(lesson) {
    return (lesson.assets || []).some((a) => a.type === 'quiz');
  }

  function lessonHasChallengeAsset(lesson) {
    return (lesson.assets || []).some((a) => a.type === 'challenge' || a.assetType === 'challenge');
  }

  function courseCompletedCount(courseId) {
    return (streak.completedLessonsByCourse && streak.completedLessonsByCourse[courseId]) || 0;
  }

  function openCoursesShelfFromAtlas() {
    showSubjectExplorer = false;
    if (activeWingCode && filteredCourses.length === 0) {
      activeWingCode = '';
    }
    libraryViewMode = 'list';
  }

  async function runLocalCourseImport(mode) {
    if (localImportBusy) return;
    localImportBusy = true;
    localImportError = '';
    localImportStatus = '';
    try {
      const titleArg = localImportTitle.trim() || null;
      const udcArg = localImportUdc.trim() || null;
      const rep =
        mode === 'pdf'
          ? await pickAndImportLocalCoursePdf(titleArg, udcArg)
          : await pickAndImportLocalCourseFolder(titleArg, udcArg);
      if (!rep) {
        localImportBusy = false;
        return;
      }
      localImportStatus = `Imported "${rep.title}" (${rep.lessonsCount} lesson${rep.lessonsCount === 1 ? '' : 's'}, UDC ${rep.udcCode}). Assessing automatically in the background…`;
      localImportTitle = '';
      localImportUdc = '';
      onRefresh();
    } catch (err) {
      localImportError = String(err || 'Could not import local course.');
    } finally {
      localImportBusy = false;
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if !selectedCourse}
  <div class="library-header">
    <div>
      <h2>The Library of Loci</h2>
    </div>
    <div style="display: flex; gap: 0.45rem; flex-wrap: wrap; align-items: center;">
      <div class="seg-group" role="tablist" aria-label="Learn view">
        <button
          type="button"
          class={libraryViewMode === 'atlas' ? 'small' : 'secondary small'}
          onclick={() => (libraryViewMode = 'atlas')}
        >
          🗺️ Map
        </button>
        <button
          type="button"
          class={libraryViewMode === 'journey' ? 'small' : 'secondary small'}
          onclick={() => (libraryViewMode = 'journey')}
        >
          🧭 Path
        </button>
        <button
          type="button"
          class={libraryViewMode === 'list' ? 'small' : 'secondary small'}
          onclick={() => (libraryViewMode = 'list')}
        >
          📚 Courses
        </button>
      </div>
      <div class="tools-menu-wrap">
        <button
          type="button"
          class={showLibraryToolsMenu || activeWingCode || libraryViewMode === 'insights' ? 'small' : 'secondary small'}
          onclick={() => (showLibraryToolsMenu = !showLibraryToolsMenu)}
          title="Library tools: filter wings, import files, and insights"
        >
          ⋯ {activeWingCode ? `UDC ${activeWingCode}` : libraryViewMode === 'insights' ? 'Insights' : 'Tools'}
        </button>
        {#if showLibraryToolsMenu}
          <div class="tools-popover card">
            <button
              type="button"
              class="tools-item"
              onclick={() => {
                showLibraryToolsMenu = false;
                showWingsDrawer = !showWingsDrawer;
              }}
            >
              🏷 {showWingsDrawer ? 'Hide UDC Wings' : 'Filter by UDC Wing'}
            </button>
            <button
              type="button"
              class="tools-item"
              onclick={() => {
                showLibraryToolsMenu = false;
                showLocalImportModal = true;
                localImportError = '';
                localImportStatus = '';
              }}
            >
              📥 Import Local Folder / PDF
            </button>
            <button
              type="button"
              class="tools-item"
              onclick={() => {
                showLibraryToolsMenu = false;
                libraryViewMode = libraryViewMode === 'insights' ? 'atlas' : 'insights';
              }}
            >
              ◈ {libraryViewMode === 'insights' ? 'Back to Concept Map' : 'Library Insights'}
            </button>
            {#if courses.length > 0}
              <button
                type="button"
                class="tools-item"
                onclick={() => {
                  showLibraryToolsMenu = false;
                  const udc = activeWingCode || orderedCourses[0]?.classification?.code || null;
                  placementTarget = { courseId: null, udcCode: udc };
                }}
              >
                🎯 Subject Placement Test
              </button>
            {/if}
          </div>
        {/if}
      </div>
      <button
        type="button"
        class={showSubjectExplorer ? 'secondary small' : 'small'}
        onclick={() => {
          showLibraryToolsMenu = false;
          showSubjectExplorer = !showSubjectExplorer;
        }}
      >
        {showSubjectExplorer ? '✕ Close' : '+ Add / Import'}
      </button>
    </div>
  </div>

  {#if showLocalImportModal}
    <div class="card" style="display:flex;flex-direction:column;gap:0.65rem;border-color:var(--border-glow);">
      <div style="display:flex;justify-content:space-between;align-items:center;gap:0.5rem;flex-wrap:wrap;">
        <div>
          <strong>Import Local Lectures, Notes, or PDF Textbook</strong>
          <div class="muted" style="font-size:0.84rem;">
            Pick any folder of videos/audio/PDFs/Markdown/captions (or a single PDF book). Anamnesis automatically indexes and places it into your map &amp; study flow.
          </div>
        </div>
        <button type="button" class="secondary small" onclick={() => (showLocalImportModal = false)}>Close</button>
      </div>
      <div style="display:flex;gap:0.5rem;flex-wrap:wrap;">
        <input
          type="text"
          bind:value={localImportTitle}
          placeholder="Optional title (auto-detected from folder/file name)"
          style="flex:1;min-width:220px;"
        />
        <input
          type="text"
          bind:value={localImportUdc}
          placeholder="Optional UDC code (e.g. 53, 781, 811.112.2)"
          style="width:220px;"
        />
      </div>
      <div style="display:flex;gap:0.5rem;flex-wrap:wrap;">
        <button type="button" class="small" disabled={localImportBusy} onclick={() => runLocalCourseImport('folder')}>
          {localImportBusy ? 'Importing…' : '📁 Import Lecture Folder'}
        </button>
        <button type="button" class="secondary small" disabled={localImportBusy} onclick={() => runLocalCourseImport('pdf')}>
          {localImportBusy ? 'Importing…' : '📄 Import PDF Textbook'}
        </button>
      </div>
      {#if localImportStatus}
        <div class="badge ok" style="align-self:flex-start;">{localImportStatus}</div>
      {/if}
      {#if localImportError}
        <div class="muted" style="color:#ff7b9f;font-size:0.84rem;">{localImportError}</div>
      {/if}
    </div>
  {/if}

  <!-- Keep the Map first and neutral: never assume which subject the learner wants to study -->
  {#if companion && !showSubjectExplorer && libraryViewMode !== 'atlas'}
    <div class="card companion-strip">
      <strong>{companion.name}</strong>
      <span class="muted">"{companion.greeting || 'Ready to learn something new today?'}"</span>
    </div>
  {/if}

  {#if (courses.length === 0 && !hasAnyDecks) || showSubjectExplorer}
    <UdcSubjectOnboarding
      onImported={async () => {
        hasAnyDecks = true;
        await refreshDeckPresence();
        onRefresh();
      }}
      onOpenLocalImport={() => {
        showSubjectExplorer = false;
        showLocalImportModal = true;
        localImportError = '';
        localImportStatus = '';
      }}
      onOpenMap={() => {
        showSubjectExplorer = false;
        libraryViewMode = 'atlas';
      }}
      onStartExpedition={onStartExpedition
        ? (opts) => {
            showSubjectExplorer = false;
            onStartExpedition(opts);
          }
        : null}
      onStartArcade={onStartArcade
        ? (opts) => {
            showSubjectExplorer = false;
            onStartArcade(opts);
          }
        : null}
      onClose={courses.length > 0 || hasAnyDecks ? () => (showSubjectExplorer = false) : null}
    />
  {:else if courses.length === 0 && hasAnyDecks && libraryViewMode === 'atlas'}
    <LociAtlas2D
      courses={orderedCourses}
      {udcWings}
      {activeWingCode}
      {streak}
      onSelectWing={(code) => (activeWingCode = code)}
      onBrowseCourses={openCoursesShelfFromAtlas}
      onOpenCourse={(id, modId, lesId) => openCourse(id, modId, lesId)}
      {onStartExpedition}
      {onStartArcade}
      onExploreNewSubject={() => (showSubjectExplorer = true)}
    />
  {:else}
    <!-- Collapsible Open UDC Library Wing Drawer (clean default screen, 1 click away) -->
    {#if showWingsDrawer || activeWingCode || editingUdcCourse}
      <div class="card udc-shelf-bar">
        <div class="udc-shelf-head">
          <strong>Library Wings (Open UDC)</strong>
          <div style="display:flex;gap:0.4rem;align-items:center;">
            <button type="button" class="secondary small" onclick={onRefresh}>↻ Refresh Shelves</button>
            {#if !editingUdcCourse}
              <button type="button" class="secondary small" onclick={() => (showWingsDrawer = false)}>Hide</button>
            {/if}
          </div>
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
    {/if}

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
        onAnalysisUpdated={(updated) => {
          if (updated) libraryAnalysis = updated;
        }}
        onOpenLesson={(cId, mId, lId, jumpSec = null) => openCourse(cId, mId, lId, jumpSec)}
      />
    {:else if libraryViewMode === 'journey'}
      <AdaptiveJourneyView
        {activeWingCode}
        onOpenLesson={(cId, mId, lId, jumpSec = null) => openCourse(cId, mId, lId, jumpSec)}
        onSwitchToClassic={() => (libraryViewMode = 'list')}
        onCourseShelved={() => onRefresh()}
        onOpenPlacement={(udc) => (placementTarget = { courseId: null, udcCode: udc })}
      />
    {:else if libraryViewMode === 'atlas'}
      <LociAtlas2D
        courses={orderedCourses}
        {udcWings}
        {activeWingCode}
        {streak}
        onSelectWing={(code) => (activeWingCode = code)}
        onBrowseCourses={openCoursesShelfFromAtlas}
        onOpenCourse={(id, modId, lesId) => openCourse(id, modId, lesId)}
        {onStartExpedition}
        {onStartArcade}
        onExploreNewSubject={() => (showSubjectExplorer = true)}
        onCourseShelved={() => onRefresh()}
        onOpenPlacement={(udc) => (placementTarget = { courseId: null, udcCode: udc })}
      />
    {:else}
      {#if courses.length === 0}
        <div class="card" style="text-align:center;padding:2rem 1.25rem;">
          <h3 style="margin:0 0 0.4rem;">No individual courses shelved yet</h3>
          <p class="muted" style="margin:0 0 1rem;max-width:48ch;margin-inline:auto;">
            Courses archived from the browser extension appear here automatically. Your flashcard decks are ready on the map or in Practice.
          </p>
          <div style="display:flex;gap:0.5rem;justify-content:center;flex-wrap:wrap;">
            <button type="button" class="secondary small" onclick={() => (libraryViewMode = 'atlas')}>← Back to Map</button>
            <button type="button" class="secondary small" onclick={() => (showLocalImportModal = true)}>📥 Import Folder / PDF</button>
            <button type="button" class="small" onclick={() => (showSubjectExplorer = true)}>+ Add Subject</button>
          </div>
        </div>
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

      {#if courses.length > 0 && shelfSuggestions.length > 0}
        <section class="card" style="margin-top:1.1rem;">
          <div class="udc-shelf-head" style="margin-bottom:0.55rem;">
            <div>
              <strong>🧭 Suggested Complementary Courses</strong>
              <span class="muted" style="font-size:0.84rem;margin-left:0.4rem;">
                Gap fills, extra support &amp; next paths · 0 MB upfront
              </span>
            </div>
          </div>
          {#if sugBanner}
            <div class="status-ok" style="margin-bottom:0.55rem;">{sugBanner}</div>
          {/if}
          <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(240px,1fr));gap:0.75rem;">
            {#each shelfSuggestions as sug (sug.frameworkId)}
              {@const addedId = shelvedSuggestionIds[sug.frameworkId]}
              <div style="border:1px solid var(--border);border-radius:10px;padding:0.75rem;display:flex;flex-direction:column;gap:0.35rem;background:rgba(255,255,255,0.02);">
                <div style="display:flex;gap:0.35rem;flex-wrap:wrap;align-items:center;">
                  <span class="badge" class:ok={sug.reasonKind === 'struggle_support' || sug.reasonKind === 'course_ending'}>{sug.reasonBadge}</span>
                  <span class="badge">{sug.udcCode}</span>
                  <span class="badge ok">{sug.license}</span>
                </div>
                <strong style="font-size:0.95rem;">{sug.title}</strong>
                <div class="muted" style="font-size:0.8rem;">{sug.unitCount} units · {sug.topicCount} lessons</div>
                <p class="muted" style="font-size:0.83rem;margin:0;flex:1;">{sug.reason}</p>
                <div style="display:flex;flex-direction:column;gap:0.35rem;margin-top:0.25rem;">
                  {#if courseDownloadsById[sug.frameworkId]?.state === 'running'}
                    {@const dl = courseDownloadsById[sug.frameworkId]}
                    <div style="display:flex;justify-content:space-between;align-items:center;gap:0.35rem;">
                      <span class="muted" style="font-size:0.78rem;">Downloading {dl.completedLessons}/{dl.totalLessons}…</span>
                      <button type="button" class="secondary small" onclick={() => handleCancelFullCourseDownload(dl.courseId)}>✕ Stop</button>
                    </div>
                    <div style="height:5px;border-radius:999px;background:rgba(255,255,255,0.12);overflow:hidden;">
                      <div style={`height:100%;background:var(--cyan,#17e8e2);width:${dl.totalLessons > 0 ? Math.round((dl.completedLessons / dl.totalLessons) * 100) : 0}%`}></div>
                    </div>
                  {:else if addedId}
                    <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                      <button type="button" class="secondary small" onclick={() => openCourse(addedId)}>
                        ✓ On Shelf — Open →
                      </button>
                      {#if courseDownloadsById[addedId]?.state !== 'completed'}
                        <button type="button" class="secondary small" onclick={() => handleStartFullCourseDownload(addedId)}>
                          ⬇ Full Course
                        </button>
                      {/if}
                    </div>
                  {:else}
                    <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                      <button
                        type="button"
                        class="small"
                        disabled={shelvingSuggestionId === sug.frameworkId}
                        onclick={() => handleShelveSuggestedCourse(sug, 'one_ahead')}
                      >
                        {shelvingSuggestionId === sug.frameworkId ? 'Adding…' : '+ 1 Lesson Ahead'}
                      </button>
                      <button
                        type="button"
                        class="secondary small"
                        disabled={shelvingSuggestionId === sug.frameworkId}
                        onclick={() => handleShelveSuggestedCourse(sug, 'full_course')}
                      >
                        ⬇ Full Course
                      </button>
                    </div>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        </section>
      {/if}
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
      {#if flatLessons.length >= 2}
        <button
          type="button"
          class="secondary small"
          onclick={() => (placementTarget = { courseId: selectedCourse.id, udcCode: null })}
          title="Optional adaptive placement test — skip units you already know"
        >
          🎯 Placement
        </button>
      {/if}
      {#if activeLesson}
        {@const alreadyDone = isLessonCompleted(activeMod, activeLesson)}
        {#if onStartConversation && selectedCourse}
          <button
            class="secondary small"
            onclick={() =>
              onStartConversation({
                scenarioId: `course:${selectedCourse.id}:${activeLesson.id}`,
                udcWing: (selectedCourse.classification?.code || selectedCourse.classification?.udcCode || '').startsWith('8') ? '8' : ''
              })}
            title="Practice this lesson with a Loci companion"
          >
            💬 Practice
          </button>
        {/if}
        <button class="small" class:secondary={alreadyDone} onclick={() => markLessonComplete(false)}>
          {alreadyDone ? '✓ Completed' : '✓ Mark Complete'}
        </button>
      {/if}
    </div>
  </div>

  {#if statusBanner}
    <div class="card status-ok">{statusBanner}</div>
  {/if}

  {#if activeCourseCompletedCount === 0 && flatLessons.length >= 3}
    <div class="card" style="display:flex;justify-content:space-between;align-items:center;gap:0.65rem;flex-wrap:wrap;padding:0.6rem 0.9rem;border-left:3px solid var(--cyan);">
      <span class="muted" style="font-size:0.86rem;">
        Already know some of <strong>{selectedCourse.title}</strong>? Take a 2-minute placement check to jump right to your starting unit.
      </span>
      <button
        type="button"
        class="secondary small"
        onclick={() => (placementTarget = { courseId: selectedCourse.id, udcCode: null })}
      >
        🎯 Find My Starting Point
      </button>
    </div>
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
              {#if lessonHasChallengeAsset(lesson)}
                <span class="quiz-dot" title="Includes coding challenge">💻</span>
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

        <!-- Guided 3-Step Lesson Flow Strip -->
        <div class="lesson-flow-strip" aria-label="Lesson flow steps">
          <span class="flow-pill active">① Learn</span>
          <span class="flow-arrow">→</span>
          <button
            type="button"
            class="flow-pill"
            class:done={totalActivityCount > 0}
            onclick={scrollToLessonActivities}
          >
            ② Activities ({totalActivityCount})
          </button>
          <span class="flow-arrow">→</span>
          <button
            type="button"
            class="flow-pill"
            onclick={completeAndAdvanceLesson}
          >
            ③ {nextFlatLesson ? 'Next Lesson →' : 'Finish'}
          </button>
        </div>

        {#if mediaEndedPrompt && totalActivityCount > 0}
          <div class="card status-ok" style="display:flex;justify-content:space-between;align-items:center;gap:0.65rem;flex-wrap:wrap;">
            <strong>✓ Finished! Ready to practice what you just learned?</strong>
            <button type="button" class="small" onclick={scrollToLessonActivities}>
              Start ② Lesson Activities ({totalActivityCount}) ↓
            </button>
          </div>
        {/if}

        {#if courseAttribution}
          <div class="card attribution-bar">
            <div>
              <strong>{courseAttribution.badge}</strong>
              <span class="muted">
                · {courseAttribution.text}<a href={courseAttribution.linkUrl} target="_blank" rel="noopener noreferrer">{courseAttribution.linkText}</a>{courseAttribution.tail}
              </span>
            </div>
          </div>
        {/if}

        {#if activeOutlineMediaAsset}
          <div class="card outline-media-card">
            <div>
              <strong>On-Demand Lesson Media</strong>
              <div class="muted" style="font-size:0.86rem;margin-top:0.2rem;">
                This starter outline takes 0 MB until you need a lesson. Download checks your local P2P cache &amp; Freenet first, then falls back to {outlineOriginLabel(activeOutlineMediaAsset)}.
              </div>
              {#if hydrationError}
                <div class="ws-error" style="margin-top:0.4rem;">{hydrationError}</div>
              {/if}
            </div>
            <div style="display:flex;gap:0.45rem;flex-wrap:wrap;align-items:center;">
              <button
                type="button"
                class="small"
                disabled={hydratingLessonMedia}
                onclick={handleHydrateOutlineMedia}
              >
                {hydratingLessonMedia
                  ? 'Downloading…'
                  : (activeOutlineMediaAsset.assetType || activeOutlineMediaAsset.type) === 'simulation'
                    ? '⬇ Download Interactive Lab (P2P → Origin)'
                    : (activeOutlineMediaAsset.assetType || activeOutlineMediaAsset.type) === 'pdf'
                      ? '⬇ Download PDF Workbook (P2P → Origin)'
                      : '⬇ Download Lesson Media (P2P → Origin)'}
              </button>
              {#if activeOutlineMediaAsset.externalUrl || activeLesson.sourceUrl}
                <a
                  class="pdf-ext-pill"
                  href={activeOutlineMediaAsset.externalUrl || activeLesson.sourceUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                >
                  Open Source Lesson ↗
                </a>
              {/if}
            </div>
            <div style="display:flex;align-items:center;justify-content:space-between;gap:0.65rem;flex-wrap:wrap;margin-top:0.55rem;">
              <label class="muted" style="display:flex;align-items:center;gap:0.4rem;font-size:0.82rem;cursor:pointer;">
                <input
                  type="checkbox"
                  checked={Boolean(config && config.prefetchNextLesson)}
                  onchange={(e) => togglePrefetchNextLesson(e.currentTarget.checked)}
                />
                <span>Automatically download 1 lesson ahead for offline study</span>
              </label>
              {#if selectedCourse && courseDownloadsById[selectedCourse.id]?.state === 'running'}
                {@const dl = courseDownloadsById[selectedCourse.id]}
                <div style="display:flex;align-items:center;gap:0.45rem;">
                  <span class="badge">⬇ {dl.completedLessons}/{dl.totalLessons} lessons</span>
                  <button type="button" class="secondary small" onclick={() => handleCancelFullCourseDownload(selectedCourse.id)}>✕ Stop</button>
                </div>
              {:else if selectedCourse && courseDownloadsById[selectedCourse.id]?.state === 'completed'}
                <span class="badge ok">✓ Full course offline</span>
              {:else if selectedCourse}
                <button type="button" class="secondary small" onclick={() => handleStartFullCourseDownload(selectedCourse.id)}>
                  ⬇ Download Full Course
                </button>
              {/if}
            </div>
          </div>
        {:else if courseHasOutlineLessons}
          <div class="card" style="padding:0.55rem 0.85rem;display:flex;align-items:center;justify-content:space-between;gap:0.65rem;flex-wrap:wrap;font-size:0.83rem;">
            <label class="muted" style="display:flex;align-items:center;gap:0.45rem;cursor:pointer;">
              <input
                type="checkbox"
                checked={Boolean(config && config.prefetchNextLesson)}
                onchange={(e) => togglePrefetchNextLesson(e.currentTarget.checked)}
              />
              <span>Automatically download 1 lesson ahead for offline study</span>
            </label>
            <div style="display:flex;align-items:center;gap:0.45rem;flex-wrap:wrap;">
              {#if prefetchingNextTitle}
                <span class="badge">Downloading next: {prefetchingNextTitle}…</span>
              {:else if prefetchedNextReadyTitle}
                <span class="badge ok">✓ Next lesson ready offline</span>
              {/if}
              {#if selectedCourse && courseDownloadsById[selectedCourse.id]?.state === 'running'}
                {@const dl = courseDownloadsById[selectedCourse.id]}
                <span class="badge">⬇ {dl.completedLessons}/{dl.totalLessons} lessons</span>
                <button type="button" class="secondary small" onclick={() => handleCancelFullCourseDownload(selectedCourse.id)}>✕ Stop</button>
              {:else if selectedCourse && courseDownloadsById[selectedCourse.id]?.state === 'completed'}
                <span class="badge ok">✓ Full course offline</span>
              {:else if selectedCourse}
                <button type="button" class="secondary small" onclick={() => handleStartFullCourseDownload(selectedCourse.id)}>
                  ⬇ Download Full Course
                </button>
              {/if}
            </div>
          </div>
        {/if}

        {#if lessonSimulationHtml}
          <div class="card">
            <div class="pdf-head">
              <h3>🔬 Interactive Lab Simulation (Offline HTML5)</h3>
              <button
                type="button"
                class="secondary small"
                onclick={() => (simulationOpen = !simulationOpen)}
              >
                {simulationOpen ? 'Collapse Lab' : 'Open Lab'}
              </button>
            </div>
            {#if simulationOpen}
              <iframe
                class="pdf-frame"
                style="height: 620px; background: #fff;"
                sandbox="allow-scripts"
                srcdoc={lessonSimulationHtml}
                title={`Interactive Simulation: ${activeLesson.title}`}
              ></iframe>
            {/if}
          </div>
        {/if}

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
          <div class="card lesson-audio-card">
            <h3>Lesson Audio</h3>
            {#each lessonAudios as audio, i}
              <div class="audio-row">
                <div class="audio-label">🎧 {audio.title}</div>
                {#if i === 0}
                  <audio
                    bind:this={audioEl}
                    data-audio-idx={i}
                    controls
                    preload="metadata"
                    src={audio.url}
                    onloadedmetadata={handleAudioMetadata}
                    ontimeupdate={handleAudioTimeUpdate}
                    onpause={() => audioEl && !videoUrl && saveMediaPosition(Math.floor(audioEl.currentTime || 0), true, 'audio')}
                    onended={() => handleAudioEnded(audio)}
                  ></audio>
                {:else}
                  <audio
                    data-audio-idx={i}
                    controls
                    preload="metadata"
                    src={audio.url}
                    onended={() => handleAudioEnded(audio)}
                  ></audio>
                {/if}
              </div>
            {/each}
            {#if !videoUrl}
              <div class="video-controls-bar" style="margin-top:0.55rem;">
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
              {#if audioCues.length > 0}
                <div class="audio-transcript-box">
                  <div class="muted" style="font-size:0.78rem;margin-bottom:0.35rem;">
                    Interactive Transcript (click any line to jump)
                  </div>
                  {#each audioCues as cue, cIdx}
                    <button
                      type="button"
                      class="cue-line"
                      class:cue-active={cIdx === activeAudioCueIdx}
                      onclick={() => seekAudioCue(cue.start)}
                    >
                      <span class="cue-ts">{formatSeconds(cue.start)}</span>
                      <span>{cue.text}</span>
                    </button>
                  {/each}
                </div>
              {/if}
            {/if}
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
                    <div class="muted ws-sub" title="Analysis provenance: automatic extraction with optional local review">
                      {worksheetDrill.exercises.length} playable item(s) · {worksheetDrill.solvedExercises}/{worksheetDrill.totalExercises} auto-detected{#if worksheetDrill.rescuedCount > 0} · {worksheetDrill.rescuedCount} recovered{/if}{#if worksheetDrill.usedOcrCache} · OCR{/if}
                    </div>
                  </div>
                  <div style="display:flex;gap:0.4rem;flex-wrap:wrap;align-items:center;">
                    {#if worksheetDrill.unresolvedCandidateCount > 0}
                      <button
                        type="button"
                        class="small"
                        disabled={rescuingWorksheet}
                        onclick={handleRescueWorksheet}
                        title="Uses your optional local assistant to recover skipped worksheet items"
                      >
                        {#if rescuingWorksheet}
                          Extracting…
                        {:else if worksheetDrill.rescuedCount > 0}
                          ↻ Re-check Additional Items
                        {:else}
                          ✨ Extract {worksheetDrill.unresolvedCandidateCount} Additional Exercise(s)
                        {/if}
                      </button>
                    {/if}
                    <button type="button" class="secondary small" onclick={() => (worksheetDrill = null)}>
                      Close Drill
                    </button>
                  </div>
                </div>

                {#if worksheetDrill.exercises.length === 0}
                  <p class="muted ws-status">
                    {#if worksheetDrill.unresolvedCandidateCount > 0}
                      Click <strong>Extract Additional Exercise(s)</strong> above to recover exercises that couldn’t be matched automatically.
                    {:else}
                      No 1-to-1 solved exercises were detected in this PDF (it may be a vocab list, handout, or scanned image PDF).
                    {/if}
                  </p>
                {:else}
                  <div class="ws-items">
                    {#each worksheetDrill.exercises.slice(0, 30) as ex, idx}
                      {@const expected = expectedAnswersOf(ex)}
                      {@const hasKey = expected.length > 0}
                      {@const ok = worksheetChecked && hasKey && isWorksheetItemCorrect(ex)}
                      {@const bad = worksheetChecked && hasKey && !ok}
                      <div class="ws-item" class:ws-ok={ok} class:ws-bad={bad}>
                        <div class="ws-prompt" style="justify-content:space-between;flex-wrap:wrap;">
                          <div style="display:flex;gap:0.45rem;align-items:center;flex-wrap:wrap;">
                            <span class="badge">{idx + 1} · {ex.kind}</span>
                            {#if ex.origin === 'user'}
                              <span class="badge ok">✓ Verified</span>
                            {:else if ex.origin === 'tier3'}
                              <span class="badge" title="Recovered automatically — verify or dismiss">Draft — verify</span>
                            {/if}
                            <span>{ex.prompt}</span>
                          </div>
                          {#if ex.origin === 'tier3'}
                            <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                              <button
                                type="button"
                                class="small"
                                onclick={() => handleReviewRescuedItem(ex, 'verify')}
                              >
                                ✓ Verify
                              </button>
                              <button
                                type="button"
                                class="secondary small"
                                onclick={() => handleReviewRescuedItem(ex, 'dismiss')}
                              >
                                ✕ Dismiss
                              </button>
                            </div>
                          {/if}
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
                        {#if (!hasKey || ex.origin === 'tier3') && String(worksheetAnswers[ex.id] || '').trim().length > 0}
                          <div style="margin-top:0.35rem;">
                            <button
                              type="button"
                              class="secondary small"
                              disabled={wsDiagBusyEx === ex.id}
                              onclick={() => handleWsDiagnostic(ex)}
                            >
                              {wsDiagBusyEx === ex.id ? 'Checking…' : '🩺 Diagnostic Feedback'}
                            </button>
                          </div>
                        {/if}
                        {#if wsDiagByEx[ex.id]}
                          <div class="muted ws-sub" style="margin-top:0.3rem;">
                            <strong>{wsDiagByEx[ex.id].headline}:</strong> {wsDiagByEx[ex.id].explanation}
                          </div>
                        {/if}
                        {#if worksheetChecked}
                          <div class="ws-feedback">
                            {#if !hasKey}
                              <span class="muted">Self-check / open item (no key in PDF)</span>
                            {:else if ok}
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

        <!-- Unified ② Lesson Activities Section (always directly beneath the lesson!) -->
        <section id="lesson-activities-section" class="activities-section" bind:this={activitiesSectionEl}>
          {#if totalActivityCount > 0}
            <div class="activities-head">
              <div>
                <h3 style="margin:0;">② Lesson Activities — Practice What You Just Learned</h3>
                <div class="muted" style="font-size:0.84rem;">
                  Built-in interactive practice tied straight to <strong>{activeLesson.title}</strong>.
                </div>
              </div>
              {#if lessonArcadeCards.length >= 3}
                <button
                  type="button"
                  class={lessonArcadeOpen ? 'secondary small' : 'small'}
                  onclick={() => (lessonArcadeOpen = !lessonArcadeOpen)}
                >
                  🕹️ {lessonArcadeOpen ? 'Hide Minigame' : 'Play Lesson Minigame'}
                </button>
              {/if}
            </div>
          {/if}

          {#if lessonArcadeOpen && lessonArcadeCards.length >= 3}
            <div class="card">
              <ArcadeMinigames
                preloadedCards={lessonArcadeCards}
                initialScope={{
                  udcWing: String(selectedCourse.classification?.code || '').slice(0, 1) || null,
                  title: activeLesson.title
                }}
                onExit={() => (lessonArcadeOpen = false)}
                onStreakUpdated={() => handleQuizCompleted(false)}
              />
            </div>
          {/if}

          {#if lessonChallenge}
            <CodeChallengeRunner
              challenge={lessonChallenge}
              courseId={selectedCourse.id}
              lessonId={`${activeMod.id}/${activeLesson.id}`}
              platform={selectedCourse.sourcePlatform || 'khan-academy-outline'}
              onCompleted={() => handleQuizCompleted(true)}
            />
          {/if}

          {#if lessonActivities && lessonActivities.steps && lessonActivities.steps.length > 0}
            <ExpeditionPlayer
              session={lessonActivities}
              {companion}
              inlineLessonMode={true}
              nextLessonTitle={nextFlatLesson?.lesson?.title || ''}
              onNextLesson={nextFlatLesson ? completeAndAdvanceLesson : null}
              onSessionFinished={() => handleQuizCompleted(true)}
              onOpenLessonArcade={lessonArcadeCards.length >= 3 ? () => (lessonArcadeOpen = true) : null}
              onStreakUpdated={() => handleQuizCompleted(false)}
            />
          {/if}

          <!-- Interactive In-Lesson Quiz Player (Perseus / Course Quizzes) -->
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
                  subjectUdc={selectedCourse.classification?.code || ''}
                  platform={selectedCourse.sourcePlatform || 'local'}
                  onCompleted={() => handleQuizCompleted(true)}
                  onJumpToLesson={(cId, mId, lId, sec = null) => openCourse(cId, mId, lId, sec)}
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

          <!-- Clear Next-Lesson Footer CTA on EVERY Lesson -->
          <div class="card next-lesson-footer">
            <div>
              <div class="resume-kicker">③ {nextFlatLesson ? 'Up Next' : 'Final Lesson'}</div>
              <strong>{nextFlatLesson ? nextFlatLesson.lesson.title : selectedCourse.title}</strong>
            </div>
            <button type="button" onclick={completeAndAdvanceLesson}>
              {nextFlatLesson
                ? `✓ Complete & Next Lesson →`
                : isLessonCompleted(activeMod, activeLesson)
                  ? '✓ Lesson Completed!'
                  : '✓ Complete Final Lesson'}
            </button>
          </div>
        </section>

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

        {#if courseSuggestions.length > 0}
          <details class="card" open={hasUrgentCourseSuggestion} style="margin-top:0.35rem;">
            <summary style="cursor:pointer;font-weight:650;display:flex;align-items:center;gap:0.5rem;flex-wrap:wrap;">
              <span>🧭 Complementary &amp; Next Courses ({courseSuggestions.length})</span>
              {#if hasUrgentCourseSuggestion}
                <span class="badge ok">{courseSuggestions[0].reasonBadge}</span>
              {/if}
            </summary>
            {#if sugBanner}
              <div class="status-ok" style="margin-top:0.6rem;">{sugBanner}</div>
            {/if}
            <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:0.7rem;margin-top:0.7rem;">
              {#each courseSuggestions as sug (sug.frameworkId)}
                {@const addedId = shelvedSuggestionIds[sug.frameworkId]}
                <div style="border:1px solid var(--border);border-radius:10px;padding:0.7rem;display:flex;flex-direction:column;gap:0.32rem;background:rgba(255,255,255,0.02);">
                  <div style="display:flex;gap:0.35rem;flex-wrap:wrap;align-items:center;">
                    <span class="badge" class:ok={sug.reasonKind === 'struggle_support' || sug.reasonKind === 'course_ending'}>{sug.reasonBadge}</span>
                    <span class="badge">{sug.udcCode}</span>
                  </div>
                  <strong style="font-size:0.92rem;">{sug.title}</strong>
                  <p class="muted" style="font-size:0.82rem;margin:0;flex:1;">{sug.reason}</p>
                  <div style="margin-top:0.2rem;display:flex;flex-direction:column;gap:0.3rem;">
                    {#if courseDownloadsById[sug.frameworkId]?.state === 'running'}
                      {@const dl = courseDownloadsById[sug.frameworkId]}
                      <div style="display:flex;justify-content:space-between;align-items:center;gap:0.35rem;">
                        <span class="muted" style="font-size:0.78rem;">Downloading {dl.completedLessons}/{dl.totalLessons}…</span>
                        <button type="button" class="secondary small" onclick={() => handleCancelFullCourseDownload(dl.courseId)}>✕ Stop</button>
                      </div>
                      <div style="height:5px;border-radius:999px;background:rgba(255,255,255,0.12);overflow:hidden;">
                        <div style={`height:100%;background:var(--cyan,#17e8e2);width:${dl.totalLessons > 0 ? Math.round((dl.completedLessons / dl.totalLessons) * 100) : 0}%`}></div>
                      </div>
                    {:else if addedId}
                      <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                        <button type="button" class="secondary small" onclick={() => openCourse(addedId)}>
                          ✓ On Shelf — Open →
                        </button>
                        {#if courseDownloadsById[addedId]?.state !== 'completed'}
                          <button type="button" class="secondary small" onclick={() => handleStartFullCourseDownload(addedId)}>
                            ⬇ Full Course
                          </button>
                        {/if}
                      </div>
                    {:else}
                      <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                        <button
                          type="button"
                          class="small"
                          disabled={shelvingSuggestionId === sug.frameworkId}
                          onclick={() => handleShelveSuggestedCourse(sug, 'one_ahead')}
                        >
                          {shelvingSuggestionId === sug.frameworkId ? 'Adding…' : '+ 1 Lesson Ahead'}
                        </button>
                        <button
                          type="button"
                          class="secondary small"
                          disabled={shelvingSuggestionId === sug.frameworkId}
                          onclick={() => handleShelveSuggestedCourse(sug, 'full_course')}
                        >
                          ⬇ Full Course
                        </button>
                      </div>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          </details>
        {/if}
      {/if}
    </section>
  </div>
{/if}

{#if placementTarget}
  <PlacementTestModal
    courseId={placementTarget.courseId}
    udcCode={placementTarget.udcCode}
    onClose={() => (placementTarget = null)}
    onApplied={handlePlacementApplied}
  />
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

  .lesson-flow-strip {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex-wrap: wrap;
    margin: -0.2rem 0 0.35rem;
  }

  .flow-pill {
    font-size: 0.8rem;
    font-weight: 600;
    padding: 0.28rem 0.68rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--hover);
    color: var(--text);
  }

  .flow-pill.active,
  .flow-pill.done {
    border-color: rgba(23, 232, 226, 0.45);
    background: rgba(23, 232, 226, 0.12);
  }

  .flow-arrow {
    color: var(--muted);
    font-size: 0.82rem;
  }

  .activities-section {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    margin-top: 0.35rem;
    padding-top: 0.65rem;
    border-top: 1px solid rgba(23, 232, 226, 0.22);
  }

  .activities-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .next-lesson-footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
    border-left: 3px solid var(--cyan, #17e8e2);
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

  .audio-transcript-box {
    margin-top: 0.7rem;
    padding: 0.65rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    max-height: 220px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .cue-line {
    display: flex;
    align-items: baseline;
    gap: 0.55rem;
    text-align: left;
    padding: 0.35rem 0.5rem;
    border-radius: 6px;
    background: transparent;
    border: 1px solid transparent;
    color: var(--text);
    font-size: 0.88rem;
    font-weight: 400;
    cursor: pointer;
  }

  .cue-line:hover {
    background: rgba(23, 232, 226, 0.08);
  }

  .cue-active {
    background: rgba(23, 232, 226, 0.14);
    border-color: rgba(23, 232, 226, 0.38);
    color: var(--cyan);
  }

  .cue-ts {
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.76rem;
    color: var(--cyan);
    min-width: 2.8rem;
    flex-shrink: 0;
  }

  .seg-group {
    display: inline-flex;
    gap: 0.25rem;
    padding: 0.18rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--card-bg);
  }

  .tools-menu-wrap {
    position: relative;
  }

  .tools-popover {
    position: absolute;
    right: 0;
    top: calc(100% + 0.4rem);
    min-width: 220px;
    z-index: 35;
    padding: 0.4rem;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.42);
  }

  .tools-item {
    text-align: left;
    background: transparent;
    color: var(--text);
    border: 1px solid transparent;
    box-shadow: none;
    padding: 0.48rem 0.65rem;
    border-radius: 8px;
    font-size: 0.86rem;
    font-weight: 550;
  }

  .tools-item:hover {
    background: rgba(23, 232, 226, 0.12);
    border-color: var(--border);
  }

  .attribution-bar {
    padding: 0.6rem 0.9rem;
    font-size: 0.83rem;
    line-height: 1.4;
    border-left: 3px solid var(--cyan);
  }

  .outline-media-card {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.85rem;
    flex-wrap: wrap;
    border-color: var(--border-glow);
    background: linear-gradient(135deg, rgba(23, 232, 226, 0.07), rgba(204, 0, 255, 0.06));
  }
</style>
