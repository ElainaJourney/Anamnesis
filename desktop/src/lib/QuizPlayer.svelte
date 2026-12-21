<script>
  /**
   * QuizPlayer.svelte — Interactive Offline SPEC v1.1 Quiz Runner.
   *
   * Renders archived `quiz.json` files directly inside `CoursesView.svelte` so learners
   * can take lesson quizzes without leaving the app or hitting broken `file://` links.
   *
   * Supported SPEC v1.1 question types:
   *   - `context` (read-only reading passage / instructions)
   *   - `radio` (multiple choice)
   *   - `checkbox` (multiple selection)
   *   - `select` (dropdown)
   *   - `text` (short answer)
   *   - `grid-radio` & `grid-checkbox` (matrix grids)
   *
   * Grading rules (matching offline `quiz.html`):
   *   - Questions with known `correct` answers are graded green/red with feedback.
   *   - Questions where the instructor hid the answer key (`correct` is empty) are
   *     graded NEUTRALLY ("Self-check / Notes only") — never marked wrong!
   *   - Submitting logs a SPEC v1.1 `LearningEvent` into `state/events.jsonl` so
   *     streaks, quiz averages, and FSRS cards update immediately.
   */
  import { renderStudyRichText } from './markdown.js';
  import {
    addCustomFlashcard,
    evaluateOpenResponseFeedback,
    getSavedQuizAnswers,
    recordEvent,
    saveQuizAnswers
  } from './api.js';

  let {
    quiz,
    courseId = '',
    courseTitle = '',
    lessonId = '',
    subjectUdc = '',
    platform = 'local',
    onCompleted = () => {},
    onJumpToLesson = null
  } = $props();

  // Displayed question order (can be shuffled or filtered to missed-only)
  let visibleQuestions = $state([]);
  // Map of questionId -> user answer (string for radio/select/text, string[] for checkbox, Record<rowIdx, string[]> for grids)
  let answers = $state({});
  let submitted = $state(false);
  let showAnswers = $state(false);
  let retryMissedMode = $state(false);
  let scoreSummary = $state(null);
  let savedMessage = $state('');
  let flashcardNotice = $state('');
  let diagByQ = $state({});
  let diagBusyQ = $state('');
  let diagErrByQ = $state({});
  let revealedHints = $state({});
  let loggedSelfCheckQ = new Set();

  let loadSeq = 0;

  function buildQuizKey() {
    const title = (quiz && quiz.meta && quiz.meta.title) || 'quiz';
    return `${courseId}/${lessonId}/${title}`;
  }

  // Restore this active learner's saved answers & score whenever a quiz opens
  $effect(() => {
    const qs = (quiz && quiz.questions) ? [...quiz.questions] : [];
    const qKey = buildQuizKey();
    const seq = ++loadSeq;
    visibleQuestions = qs;
    answers = {};
    submitted = false;
    showAnswers = false;
    retryMissedMode = false;
    scoreSummary = null;
    savedMessage = '';

    getSavedQuizAnswers(qKey)
      .then((saved) => {
        if (seq !== loadSeq || !saved) return;
        const restoredAnswers =
          saved.answers && typeof saved.answers === 'object' ? saved.answers : {};
        answers = restoredAnswers;
        submitted = Boolean(saved.submitted);
        if (submitted) {
          scoreSummary = computeScoreSummaryFromMap(qs, restoredAnswers);
        }
      })
      .catch(() => {});
  });

  function gradeQuestionWithMap(q, ansMap) {
    if (q.type === 'context') return 'context';
    if (!hasKnownAnswer(q)) return 'unknown';

    const userAns = ansMap[q.id];

    if (q.type === 'radio' || q.type === 'select') {
      const picked = norm(userAns);
      return q.correct.some((c) => norm(c) === picked) ? 'correct' : 'incorrect';
    }

    if (q.type === 'text') {
      const typed = norm(userAns);
      if (!typed) return 'incorrect';
      if (q.correct.some((c) => norm(c) === typed)) return 'correct';
      return q.correct.some((c) => numericEquivalent(userAns, c, q.numericTolerance ?? 1e-5))
        ? 'correct'
        : 'incorrect';
    }

    if (q.type === 'numeric') {
      const tol = typeof q.numericTolerance === 'number' ? q.numericTolerance : 1e-5;
      return q.correct.some((c) => numericEquivalent(userAns, c, tol)) ? 'correct' : 'incorrect';
    }

    if (q.type === 'expression') {
      return q.correct.some((c) => expressionEquivalent(userAns, c)) ? 'correct' : 'incorrect';
    }

    if (q.type === 'order') {
      const seq = Array.isArray(ansMap[q.id]) ? ansMap[q.id] : (q.options || []);
      const exp = q.correct || [];
      return seq.length === exp.length && seq.every((v, i) => norm(v) === norm(exp[i]))
        ? 'correct'
        : 'incorrect';
    }

    if (q.type === 'checkbox') {
      const picked = Array.isArray(userAns) ? userAns.map(norm).sort() : [];
      const expected = q.correct.map(norm).sort();
      return (
        picked.length === expected.length &&
        picked.every((val, i) => val === expected[i])
      )
        ? 'correct'
        : 'incorrect';
    }

    if (q.type === 'grid-radio' || q.type === 'grid-checkbox') {
      const gridAns = (userAns && typeof userAns === 'object') ? userAns : {};
      const rows = q.rows || [];
      let anyChecked = false;
      for (let rIdx = 0; rIdx < rows.length; rIdx++) {
        const expected = (rows[rIdx].correct || []).map(norm).sort();
        if (expected.length === 0) continue;
        anyChecked = true;
        const pickedRaw = Array.isArray(gridAns[rIdx]) ? gridAns[rIdx] : [];
        const picked = pickedRaw.map(norm).sort();
        if (picked.length !== expected.length || !picked.every((v, i) => v === expected[i])) {
          return 'incorrect';
        }
      }
      return anyChecked ? 'correct' : 'unknown';
    }

    return 'unknown';
  }

  function computeScoreSummaryFromMap(qs, ansMap) {
    let earned = 0;
    let possible = 0;
    let unknownCount = 0;
    for (const q of qs) {
      const verdict = gradeQuestionWithMap(q, ansMap);
      if (verdict === 'context') continue;
      if (verdict === 'unknown') {
        unknownCount++;
        continue;
      }
      possible++;
      if (verdict === 'correct') earned++;
    }
    const pct = possible > 0 ? Math.round((earned / possible) * 100) : null;
    return { earned, possible, unknownCount, pct };
  }

  /** Normalize strings for forgiving short-answer comparison (case/whitespace insensitive). */
  function norm(str) {
    return String(str || '').trim().toLowerCase().replace(/\s+/g, ' ');
  }

  /** Safe eval-free TeX-aware recursive-descent math parser for Perseus numeric & expression grading. */
  function normalizeMathText(raw) {
    let s = String(raw || '').trim();
    s = s.replace(/^\$+|\$+$/g, '').replace(/\\left|\\right/g, '');
    s = s.replace(/\\(?:d|t)?frac\{([^{}]+)\}\{([^{}]+)\}/g, '(($1)/($2))');
    s = s.replace(/\\sqrt\{([^{}]+)\}/g, 'sqrt($1)');
    s = s.replace(/\\(?:cdot|times)/g, '*').replace(/\\div/g, '/');
    s = s.replace(/\\pi\b|π/g, 'pi').replace(/−/g, '-').replace(/×/g, '*').replace(/÷/g, '/');
    s = s.replace(/\^\{([^{}]+)\}/g, '^($1)');
    s = s.replace(/(\d+)\s+(\d+)\/(\d+)/g, '($1+($2/$3))');
    s = s.replace(/%/g, '/100');
    s = s.replace(/\s+/g, '');
    // Insert implicit multiplication: 2x, 2(x), )x, )(, x(
    s = s.replace(/(\d)([a-zA-Z(])/g, '$1*$2');
    s = s.replace(/(\))(\d|[a-zA-Z(])/g, '$1*$2');
    return s.toLowerCase();
  }

  function tokenizeMath(expr) {
    const out = [];
    let i = 0;
    while (i < expr.length) {
      const ch = expr[i];
      if (/\d|\./.test(ch)) {
        let j = i;
        while (j < expr.length && /[\d.]/.test(expr[j])) j++;
        if (expr[j] === 'e' && /[+-]?\d/.test(expr.slice(j + 1))) {
          j++;
          if (expr[j] === '+' || expr[j] === '-') j++;
          while (j < expr.length && /\d/.test(expr[j])) j++;
        }
        out.push({ t: 'num', v: Number(expr.slice(i, j)) });
        i = j;
      } else if (/[a-z]/.test(ch)) {
        let j = i;
        while (j < expr.length && /[a-z]/.test(expr[j])) j++;
        out.push({ t: 'id', v: expr.slice(i, j) });
        i = j;
      } else if ('+-*/^()'.includes(ch)) {
        out.push({ t: ch, v: ch });
        i++;
      } else {
        return null;
      }
    }
    return out;
  }

  function evalMathExpr(raw, vars = {}) {
    const cleaned = normalizeMathText(raw);
    if (!cleaned) return NaN;
    const tokens = tokenizeMath(cleaned);
    if (!tokens || tokens.length === 0) return NaN;
    let pos = 0;
    const peek = () => tokens[pos];
    const consume = () => tokens[pos++];

    function parseAdd() {
      let left = parseMul();
      while (peek() && (peek().t === '+' || peek().t === '-')) {
        const op = consume().t;
        const right = parseMul();
        left = op === '+' ? left + right : left - right;
      }
      return left;
    }
    function parseMul() {
      let left = parsePow();
      while (peek() && (peek().t === '*' || peek().t === '/')) {
        const op = consume().t;
        const right = parsePow();
        left = op === '*' ? left * right : left / right;
      }
      return left;
    }
    function parsePow() {
      const base = parseUnary();
      if (peek() && peek().t === '^') {
        consume();
        return Math.pow(base, parsePow());
      }
      return base;
    }
    function parseUnary() {
      if (peek() && peek().t === '-') { consume(); return -parseUnary(); }
      if (peek() && peek().t === '+') { consume(); return parseUnary(); }
      return parsePrimary();
    }
    function parsePrimary() {
      const tok = consume();
      if (!tok) return NaN;
      if (tok.t === 'num') return tok.v;
      if (tok.t === '(') {
        const v = parseAdd();
        if (!peek() || consume().t !== ')') return NaN;
        return v;
      }
      if (tok.t === 'id') {
        if (tok.v === 'pi') return Math.PI;
        if (tok.v === 'e' && !(peek() && peek().t === '(')) return Math.E;
        if (peek() && peek().t === '(') {
          consume();
          const arg = parseAdd();
          if (!peek() || consume().t !== ')') return NaN;
          if (tok.v === 'sqrt') return Math.sqrt(arg);
          if (tok.v === 'abs') return Math.abs(arg);
          if (tok.v === 'sin') return Math.sin(arg);
          if (tok.v === 'cos') return Math.cos(arg);
          if (tok.v === 'tan') return Math.tan(arg);
          if (tok.v === 'ln') return Math.log(arg);
          if (tok.v === 'log') return Math.log10(arg);
          return NaN;
        }
        if (Object.prototype.hasOwnProperty.call(vars, tok.v)) return vars[tok.v];
        return NaN;
      }
      return NaN;
    }
    const res = parseAdd();
    return pos === tokens.length && Number.isFinite(res) ? res : NaN;
  }

  function numericEquivalent(userRaw, expectedRaw, tolerance = 1e-5) {
    const u = evalMathExpr(userRaw);
    const e = evalMathExpr(expectedRaw);
    if (!Number.isFinite(u) || !Number.isFinite(e)) return false;
    return Math.abs(u - e) <= Math.max(tolerance, 1e-6 * Math.abs(e));
  }

  function expressionEquivalent(userRaw, expectedRaw) {
    const uStr = String(userRaw || '').trim();
    const eStr = String(expectedRaw || '').trim();
    if (!uStr || !eStr) return false;
    if (norm(uStr) === norm(eStr)) return true;
    const eqU = uStr.split('=');
    const eqE = eStr.split('=');
    const rhsU = eqU.length === 2 ? eqU[1] : uStr;
    const rhsE = eqE.length === 2 ? eqE[1] : eStr;
    const samples = [
      { x: 1.7, y: 2.3, n: 3.1, t: 1.4, a: 2.2, b: 1.9 },
      { x: 2.9, y: 1.3, n: 2.7, t: 2.6, a: 1.5, b: 3.4 },
      { x: -1.6, y: 3.1, n: 4.3, t: -0.9, a: 3.2, b: 0.7 },
      { x: 0.7, y: -1.8, n: 1.5, t: 3.3, a: 0.8, b: 2.5 }
    ];
    let okCount = 0;
    for (const vars of samples) {
      const uv = evalMathExpr(rhsU, vars);
      const ev = evalMathExpr(rhsE, vars);
      if (!Number.isFinite(uv) || !Number.isFinite(ev)) return false;
      if (Math.abs(uv - ev) > Math.max(1e-4, 1e-4 * Math.abs(ev))) return false;
      okCount++;
    }
    return okCount >= 3;
  }

  function moveOrderItem(q, index, delta) {
    const cur = Array.isArray(answers[q.id]) ? [...answers[q.id]] : [...(q.options || [])];
    const next = index + delta;
    if (next < 0 || next >= cur.length) return;
    [cur[index], cur[next]] = [cur[next], cur[index]];
    answers = { ...answers, [q.id]: cur };
  }

  function revealNextHint(qId, total) {
    const cur = revealedHints[qId] || 0;
    if (cur < total) {
      revealedHints = { ...revealedHints, [qId]: cur + 1 };
    }
  }

  /** Determine if a question has a known answer key (or is self-check / unknown). */
  function hasKnownAnswer(q) {
    if (q.type === 'grid-radio' || q.type === 'grid-checkbox') {
      return (q.rows || []).some((r) => r.correct && r.correct.length > 0);
    }
    return Array.isArray(q.correct) && q.correct.length > 0;
  }

  /**
   * Grade a single question:
   *   returns `'context' | 'unknown' | 'correct' | 'incorrect'`
   */
  function gradeQuestion(q) {
    if (q.type === 'context') return 'context';
    if (!hasKnownAnswer(q)) return 'unknown';

    const userAns = answers[q.id];

    if (q.type === 'radio' || q.type === 'select') {
      const picked = norm(userAns);
      return q.correct.some((c) => norm(c) === picked) ? 'correct' : 'incorrect';
    }

    if (q.type === 'text') {
      const typed = norm(userAns);
      if (!typed) return 'incorrect';
      if (q.correct.some((c) => norm(c) === typed)) return 'correct';
      return q.correct.some((c) => numericEquivalent(userAns, c, q.numericTolerance ?? 1e-5))
        ? 'correct'
        : 'incorrect';
    }

    if (q.type === 'numeric') {
      const tol = typeof q.numericTolerance === 'number' ? q.numericTolerance : 1e-5;
      return q.correct.some((c) => numericEquivalent(userAns, c, tol)) ? 'correct' : 'incorrect';
    }

    if (q.type === 'expression') {
      return q.correct.some((c) => expressionEquivalent(userAns, c)) ? 'correct' : 'incorrect';
    }

    if (q.type === 'order') {
      const seq = Array.isArray(answers[q.id]) ? answers[q.id] : (q.options || []);
      const exp = q.correct || [];
      return seq.length === exp.length && seq.every((v, i) => norm(v) === norm(exp[i]))
        ? 'correct'
        : 'incorrect';
    }

    if (q.type === 'checkbox') {
      const picked = Array.isArray(userAns) ? userAns.map(norm).sort() : [];
      const expected = q.correct.map(norm).sort();
      return (
        picked.length === expected.length &&
        picked.every((val, i) => val === expected[i])
      )
        ? 'correct'
        : 'incorrect';
    }

    if (q.type === 'grid-radio' || q.type === 'grid-checkbox') {
      const gridAns = (userAns && typeof userAns === 'object') ? userAns : {};
      const gradableRows = (q.rows || [])
        .map((r, idx) => ({ r, idx }))
        .filter(({ r }) => r.correct && r.correct.length > 0);
      if (gradableRows.length === 0) return 'unknown';

      const allMatch = gradableRows.every(({ r, idx }) => {
        const picked = Array.isArray(gridAns[idx]) ? gridAns[idx].map(norm).sort() : [];
        const expected = r.correct.map(norm).sort();
        return (
          picked.length === expected.length &&
          picked.every((val, i) => val === expected[i])
        );
      });
      return allMatch ? 'correct' : 'incorrect';
    }

    return 'unknown';
  }

  function setSingleAnswer(qId, value) {
    answers = { ...answers, [qId]: value };
  }

  function toggleCheckboxAnswer(qId, option) {
    const current = Array.isArray(answers[qId]) ? [...answers[qId]] : [];
    const idx = current.indexOf(option);
    if (idx >= 0) {
      current.splice(idx, 1);
    } else {
      current.push(option);
    }
    answers = { ...answers, [qId]: current };
  }

  function setGridRadio(qId, rowIdx, col) {
    const prev = (answers[qId] && typeof answers[qId] === 'object') ? { ...answers[qId] } : {};
    prev[rowIdx] = [col];
    answers = { ...answers, [qId]: prev };
  }

  function toggleGridCheckbox(qId, rowIdx, col) {
    const prev = (answers[qId] && typeof answers[qId] === 'object') ? { ...answers[qId] } : {};
    const rowArr = Array.isArray(prev[rowIdx]) ? [...prev[rowIdx]] : [];
    const idx = rowArr.indexOf(col);
    if (idx >= 0) rowArr.splice(idx, 1);
    else rowArr.push(col);
    prev[rowIdx] = rowArr;
    answers = { ...answers, [qId]: prev };
  }

  async function submitQuiz() {
    submitted = true;
    let earned = 0;
    let possible = 0;
    let unknownCount = 0;
    const evaluations = [];

    for (const q of visibleQuestions) {
      const verdict = gradeQuestion(q);
      if (verdict === 'context') continue;

      if (verdict === 'unknown') {
        unknownCount++;
        continue;
      }

      possible++;
      if (verdict === 'correct') earned++;

      evaluations.push({
        concept: (q.concepts && q.concepts[0]) || (quiz.meta && quiz.meta.title) || 'quiz',
        itemId: `${courseId}/${lessonId}/${q.id}`,
        outcome: verdict,
        fsrsRating: verdict === 'correct' ? 3 : 1
      });
    }

    const pct = possible > 0 ? Math.round((earned / possible) * 100) : null;
    scoreSummary = { earned, possible, unknownCount, pct };
    saveQuizAnswers(buildQuizKey(), answers, true).catch(() => {});

    // Record SPEC v1.1 LearningEvent so streaks, grades & FSRS states update immediately
    try {
      await recordEvent({
        id: '',
        timestamp: '',
        client: 'anamnesis-desktop',
        verb: 'completed',
        modality: 'reading',
        target: {
          courseId,
          lessonId,
          itemId: (quiz.meta && quiz.meta.title) || 'quiz',
          platform: (quiz.meta && quiz.meta.sourcePlatform) || platform,
          title: (quiz.meta && quiz.meta.title) || 'Lesson Quiz'
        },
        evaluations,
        result: {
          score: possible > 0 ? earned / possible : null,
          pointsEarned: earned,
          pointsPossible: possible,
          graded: possible > 0
        }
      });
      savedMessage = 'Score & streak saved!';
      onCompleted();
    } catch (_) {
      savedMessage = '';
    }
  }

  function resetQuiz() {
    visibleQuestions = (quiz && quiz.questions) ? [...quiz.questions] : [];
    answers = {};
    submitted = false;
    retryMissedMode = false;
    scoreSummary = null;
    savedMessage = '';
    saveQuizAnswers(buildQuizKey(), {}, false).catch(() => {});
  }

  function shuffleQuestions() {
    const arr = [...visibleQuestions];
    for (let i = arr.length - 1; i > 0; i--) {
      // Keep context cards in place if desired, or shuffle all non-context items
      const j = Math.floor(Math.random() * (i + 1));
      [arr[i], arr[j]] = [arr[j], arr[i]];
    }
    visibleQuestions = arr;
    answers = {};
    submitted = false;
    scoreSummary = null;
    savedMessage = '';
  }

  function retryMissedOnly() {
    const missed = visibleQuestions.filter((q) => gradeQuestion(q) === 'incorrect');
    if (missed.length === 0) return;
    visibleQuestions = missed;
    answers = {};
    submitted = false;
    retryMissedMode = true;
    scoreSummary = null;
    savedMessage = '';
  }

  function formatCorrectSummary(q) {
    if (q.type === 'grid-radio' || q.type === 'grid-checkbox') {
      return (q.rows || [])
        .map((r) => `${r.label}: ${r.correct && r.correct.length ? r.correct.join(', ') : 'Self-check'}`)
        .join(' · ');
    }
    return q.correct && q.correct.length ? q.correct.join(' / ') : '';
  }

  function reviewDeckTitle() {
    return `${courseTitle || courseId || 'Course'} — Review`;
  }

  async function promoteQuestionToFlashcard(q) {
    const back = formatCorrectSummary(q);
    if (!q || !q.question || !back) return;
    await addCustomFlashcard(reviewDeckTitle(), q.question, back, q.feedback || '').catch(() => {});
    flashcardNotice = `Saved to "${reviewDeckTitle()}"`;
  }

  async function requestDiagnosticFeedback(q) {
    const typed = String(answers[q.id] || '').trim();
    if (!typed) return;
    diagBusyQ = q.id;
    diagErrByQ = { ...diagErrByQ, [q.id]: '' };
    try {
      const fb = await evaluateOpenResponseFeedback({
        courseId: courseId || null,
        subjectUdc: subjectUdc || '',
        prompt: q.question || '',
        learnerResponse: typed,
        expectedAnswer: hasKnownAnswer(q) ? formatCorrectSummary(q) : null,
        teacherNotes: q.feedback || null
      });
      if (fb) {
        diagByQ = { ...diagByQ, [q.id]: fb };
        if (!hasKnownAnswer(q) && !loggedSelfCheckQ.has(q.id)) {
          loggedSelfCheckQ.add(q.id);
          await recordEvent({
            id: '',
            timestamp: '',
            client: 'anamnesis-desktop',
            verb: 'practiced',
            modality: 'reading',
            target: {
              courseId,
              lessonId,
              itemId: `${courseId}/${lessonId}/${q.id}`,
              platform,
              title: q.question || 'Open response'
            },
            evaluations: [],
            result: {
              graded: false,
              gradingSource: fb.gradingSource || 'self'
            }
          }).catch(() => {});
        }
      }
    } catch (err) {
      diagErrByQ = { ...diagErrByQ, [q.id]: String(err || 'Could not evaluate response.') };
    } finally {
      diagBusyQ = '';
    }
  }

  async function promoteMissedToFlashcards() {
    const missed = visibleQuestions.filter(
      (q) => gradeQuestion(q) === 'incorrect' && formatCorrectSummary(q)
    );
    if (missed.length === 0) return;
    for (const q of missed) {
      await addCustomFlashcard(
        reviewDeckTitle(),
        q.question,
        formatCorrectSummary(q),
        q.feedback || ''
      ).catch(() => {});
    }
    flashcardNotice = `Saved ${missed.length} missed item(s) to Flashcards!`;
  }

  const gradableCount = $derived(
    visibleQuestions.filter((q) => q.type !== 'context').length
  );
  const missedCount = $derived(
    submitted ? visibleQuestions.filter((q) => gradeQuestion(q) === 'incorrect').length : 0
  );
</script>

<div class="quiz-shell">
  <div class="quiz-header">
    <div>
      <h3>{(quiz && quiz.meta && quiz.meta.title) || 'Lesson Quiz'}</h3>
      {#if quiz && quiz.meta && quiz.meta.description}
        <p class="muted quiz-desc">{quiz.meta.description}</p>
      {/if}
      <p class="muted quiz-meta-line">
        {gradableCount} question{gradableCount === 1 ? '' : 's'}
        {#if retryMissedMode}· <strong>Retrying missed questions</strong>{/if}
      </p>
    </div>

    <div class="quiz-toolbar">
      <button type="button" class="secondary small" onclick={shuffleQuestions}>Shuffle</button>
      <button type="button" class="secondary small" onclick={() => (showAnswers = !showAnswers)}>
        {showAnswers ? 'Hide Answers' : 'Show Answers'}
      </button>
      <button type="button" class="secondary small" onclick={resetQuiz}>Reset</button>
    </div>
  </div>

  {#if submitted && scoreSummary}
    <div class="score-banner" class:perfect={scoreSummary.possible > 0 && scoreSummary.earned === scoreSummary.possible}>
      <div>
        {#if scoreSummary.possible > 0}
          <strong>Score: {scoreSummary.earned} / {scoreSummary.possible} ({scoreSummary.pct}%)</strong>
        {:else}
          <strong>Submitted — Review Teacher Notes Below</strong>
        {/if}
        {#if scoreSummary.unknownCount > 0}
          <span class="muted">
            · {scoreSummary.unknownCount} self-check item{scoreSummary.unknownCount === 1 ? '' : 's'} (not marked wrong)
          </span>
        {/if}
        {#if savedMessage}
          <span class="saved-pill">✓ {savedMessage}</span>
        {/if}
      </div>

      {#if missedCount > 0}
        <div class="score-actions">
          <button type="button" class="small secondary" onclick={promoteMissedToFlashcards}>
            + Save {missedCount} Missed to Flashcards
          </button>
          <button type="button" class="small" onclick={retryMissedOnly}>
            Retry {missedCount} Missed
          </button>
        </div>
      {/if}
    </div>
  {/if}
  {#if flashcardNotice}
    <p class="saved-pill" style="margin:0;">✓ {flashcardNotice}</p>
  {/if}

  <div class="question-list">
    {#each visibleQuestions as q, idx (q.id + '-' + idx)}
      {@const verdict = submitted ? gradeQuestion(q) : null}

      {#if q.type === 'context'}
        <div class="q-card q-context">
          <h4>{@html renderStudyRichText(q.question)}</h4>
          {#if q.body}
            <p class="q-body">{@html renderStudyRichText(q.body)}</p>
          {/if}
          {#each q.images || [] as img}
            <img class="q-img" src={img} alt="Quiz reference" />
          {/each}
        </div>
      {:else}
        <div
          class="q-card"
          class:q-correct={verdict === 'correct'}
          class:q-incorrect={verdict === 'incorrect'}
          class:q-neutral={verdict === 'unknown'}
        >
          <div class="q-prompt-row">
            <span class="q-num">Q{idx + 1}</span>
            <div class="q-prompt">{@html renderStudyRichText(q.question)}</div>
            {#if verdict === 'correct'}
              <span class="badge ok">✓ Correct</span>
            {:else if verdict === 'incorrect'}
              <span class="badge bad">✗ Review</span>
            {:else if verdict === 'unknown'}
              <span class="badge neutral">ℹ Self-Check</span>
            {/if}
          </div>

          {#each q.images || [] as img}
            <img class="q-img" src={img} alt="Question illustration" />
          {/each}

          <!-- Multiple Choice (radio) -->
          {#if q.type === 'radio'}
            <div class="opt-list">
              {#each q.options || [] as opt}
                <label class="opt-row">
                  <input
                    type="radio"
                    name={`q-${q.id}-${idx}`}
                    value={opt}
                    checked={answers[q.id] === opt}
                    onchange={() => setSingleAnswer(q.id, opt)}
                  />
                  <span>{@html renderStudyRichText(opt)}</span>
                </label>
              {/each}
            </div>

          <!-- Checkboxes (multi-select) -->
          {:else if q.type === 'checkbox'}
            <div class="opt-list">
              {#each q.options || [] as opt}
                <label class="opt-row">
                  <input
                    type="checkbox"
                    checked={Array.isArray(answers[q.id]) && answers[q.id].includes(opt)}
                    onchange={() => toggleCheckboxAnswer(q.id, opt)}
                  />
                  <span>{@html renderStudyRichText(opt)}</span>
                </label>
              {/each}
            </div>

          <!-- Dropdown (select) -->
          {:else if q.type === 'select'}
            <select
              class="q-select"
              value={answers[q.id] || ''}
              onchange={(e) => setSingleAnswer(q.id, e.currentTarget.value)}
            >
              <option value="">-- Choose an answer --</option>
              {#each q.options || [] as opt}
                <option value={opt}>{opt}</option>
              {/each}
            </select>

          <!-- Short Answer / Numeric / Math Expression -->
          {:else if q.type === 'text' || q.type === 'numeric' || q.type === 'expression'}
            <input
              type="text"
              class="q-input"
              placeholder={q.type === 'numeric' ? 'Enter number or fraction (e.g. 3/4, 4.5)…' : q.type === 'expression' ? 'Enter math expression (e.g. 2x + 3)…' : 'Type your answer...'}
              value={answers[q.id] || ''}
              oninput={(e) => setSingleAnswer(q.id, e.currentTarget.value)}
            />
            {#if (submitted || !hasKnownAnswer(q)) && String(answers[q.id] || '').trim().length > 0}
              <div class="diag-action-row">
                <button
                  type="button"
                  class="secondary small"
                  disabled={diagBusyQ === q.id}
                  onclick={() => requestDiagnosticFeedback(q)}
                >
                  {diagBusyQ === q.id ? 'Checking…' : '🩺 Diagnostic Feedback'}
                </button>
              </div>
            {/if}
            {#if diagErrByQ[q.id]}
              <div class="diag-err">{diagErrByQ[q.id]}</div>
            {/if}
            {#if diagByQ[q.id]}
              {@const fb = diagByQ[q.id]}
              <div class="diag-card" class:strong={fb.verdict === 'strong'} class:partial={fb.verdict === 'partial'}>
                <div class="diag-head">
                  <strong>{fb.headline}</strong>
                  <span class="diag-badge">{fb.gradingSource} · {fb.origin}</span>
                </div>
                <div class="diag-body">{fb.explanation}</div>
                {#if fb.nextTip}
                  <div class="diag-tip"><strong>Tip:</strong> {fb.nextTip}</div>
                {/if}
                {#if fb.clipHits?.length}
                  <div class="diag-clips">
                    {#each fb.clipHits as hit}
                      <div class="diag-clip-row">
                        <span>
                          <strong>{hit.courseTitle}:</strong> {hit.lessonTitle}
                          {#if hit.startSec !== null && hit.startSec !== undefined}
                            ({Math.round(hit.startSec)}s)
                          {:else if hit.page}
                            (p. {hit.page})
                          {/if}
                        </span>
                        {#if onJumpToLesson && hit.courseId}
                          <button
                            type="button"
                            class="secondary small"
                            onclick={() => onJumpToLesson(hit.courseId, hit.moduleId || '', hit.lessonId || '', hit.startSec ?? null)}
                          >
                            Open
                          </button>
                        {/if}
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}

          <!-- Step Ordering (orderer / sorter) -->
          {:else if q.type === 'order'}
            {@const orderedItems = Array.isArray(answers[q.id]) ? answers[q.id] : (q.options || [])}
            <div class="order-list">
              {#each orderedItems as item, oIdx}
                <div class="order-row">
                  <span class="order-idx">{oIdx + 1}.</span>
                  <span class="order-text">{@html renderStudyRichText(item)}</span>
                  <div class="order-btns">
                    <button
                      type="button"
                      class="secondary small"
                      disabled={oIdx === 0}
                      onclick={() => moveOrderItem(q, oIdx, -1)}
                      aria-label="Move step up"
                    >↑</button>
                    <button
                      type="button"
                      class="secondary small"
                      disabled={oIdx === orderedItems.length - 1}
                      onclick={() => moveOrderItem(q, oIdx, 1)}
                      aria-label="Move step down"
                    >↓</button>
                  </div>
                </div>
              {/each}
            </div>

          <!-- Grid Questions (grid-radio / grid-checkbox) -->
          {:else if q.type === 'grid-radio' || q.type === 'grid-checkbox'}
            <div class="grid-wrap">
              <table class="q-grid">
                <thead>
                  <tr>
                    <th></th>
                    {#each q.columns || [] as col}
                      <th>{@html renderStudyRichText(col)}</th>
                    {/each}
                  </tr>
                </thead>
                <tbody>
                  {#each q.rows || [] as row, rIdx}
                    <tr>
                      <td class="row-label">{@html renderStudyRichText(row.label)}</td>
                      {#each q.columns || [] as col}
                        {@const selected = Array.isArray(answers[q.id]?.[rIdx]) && answers[q.id][rIdx].includes(col)}
                        <td class="grid-cell">
                          {#if q.type === 'grid-radio'}
                            <input
                              type="radio"
                              name={`grid-${q.id}-${rIdx}`}
                              checked={selected}
                              onchange={() => setGridRadio(q.id, rIdx, col)}
                            />
                          {:else}
                            <input
                              type="checkbox"
                              checked={selected}
                              onchange={() => toggleGridCheckbox(q.id, rIdx, col)}
                            />
                          {/if}
                        </td>
                      {/each}
                    </tr>
                  {/each}
                </tbody>
              </table>
            </div>
          {/if}

          <!-- Progressive Step-by-Step Hints (Perseus) -->
          {#if q.hints && q.hints.length > 0 && !submitted}
            {@const shown = revealedHints[q.id] || 0}
            <div class="hint-wrap">
              {#if shown < q.hints.length}
                <button
                  type="button"
                  class="secondary small"
                  onclick={() => revealNextHint(q.id, q.hints.length)}
                >
                  💡 {shown === 0 ? 'Show Hint' : 'Next Hint'} ({shown}/{q.hints.length})
                </button>
              {/if}
              {#each q.hints.slice(0, shown) as h, hi}
                <div class="hint-card">
                  <strong>Hint {hi + 1}:</strong> {@html renderStudyRichText(h)}
                </div>
              {/each}
            </div>
          {/if}

          <!-- Revealed Answer Key & Teacher Notes -->
          {#if submitted || showAnswers}
            {@const answerText = formatCorrectSummary(q)}
            {#if answerText || q.feedback}
              <div class="q-feedback">
                {#if answerText}
                  <div><strong>Answer:</strong> {answerText}</div>
                {/if}
                {#if q.feedback}
                  <div class="teacher-note"><strong>Teacher Notes:</strong> {q.feedback}</div>
                {/if}
                {#if answerText && hasKnownAnswer(q)}
                  <div class="fc-inline-row">
                    <button
                      type="button"
                      class="secondary small"
                      onclick={() => promoteQuestionToFlashcard(q)}
                    >
                      + Flashcard
                    </button>
                  </div>
                {/if}
              </div>
            {/if}
          {/if}
        </div>
      {/if}
    {/each}
  </div>

  <div class="quiz-footer">
    <button type="button" onclick={submitQuiz}>
      {submitted ? 'Re-Check Answers' : 'Check Answers'}
    </button>
    {#if submitted}
      <button type="button" class="secondary" onclick={resetQuiz}>Try Again</button>
    {/if}
  </div>
</div>

<style>
  .quiz-shell {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
  }

  .diag-action-row {
    margin-top: 0.45rem;
  }

  .diag-err {
    margin-top: 0.35rem;
    font-size: 0.82rem;
    color: var(--err);
  }

  .diag-card {
    margin-top: 0.5rem;
    padding: 0.65rem 0.8rem;
    border-radius: 8px;
    border: 1px solid rgba(244, 46, 177, 0.45);
    background: rgba(244, 46, 177, 0.06);
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: 0.86rem;
  }

  .diag-card.strong {
    border-color: rgba(23, 232, 226, 0.5);
    background: rgba(23, 232, 226, 0.08);
  }

  .diag-card.partial {
    border-color: rgba(255, 196, 86, 0.5);
    background: rgba(255, 196, 86, 0.07);
  }

  .diag-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .diag-badge {
    font-size: 0.72rem;
    padding: 0.08rem 0.4rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--muted);
    text-transform: uppercase;
  }

  .diag-tip {
    font-size: 0.82rem;
    color: var(--cyan);
  }

  .diag-clips {
    display: flex;
    flex-direction: column;
    gap: 0.28rem;
    margin-top: 0.2rem;
  }

  .diag-clip-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.8rem;
    padding: 0.25rem 0.45rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .quiz-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    flex-wrap: wrap;
    gap: 0.75rem;
  }

  .quiz-header h3 {
    margin: 0 0 0.25rem;
  }

  .quiz-desc,
  .quiz-meta-line {
    margin: 0.15rem 0;
  }

  .quiz-toolbar {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .score-banner {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.75rem;
    padding: 0.8rem 1rem;
    border-radius: 8px;
    border: 1px solid var(--accent);
    background: var(--accent-soft);
  }

  .score-banner.perfect {
    border-color: var(--ok);
  }

  .saved-pill {
    display: inline-block;
    margin-left: 0.5rem;
    color: var(--ok);
    font-size: 0.85rem;
    font-weight: 600;
  }

  .score-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    align-items: center;
  }

  .fc-inline-row {
    margin-top: 0.45rem;
    display: flex;
    justify-content: flex-end;
  }

  .question-list {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .q-card {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.95rem 1.05rem;
  }

  .q-context {
    border-left: 4px solid var(--accent);
  }

  .q-context h4 {
    margin: 0 0 0.35rem;
  }

  .q-body {
    margin: 0;
    white-space: pre-wrap;
  }

  .q-correct {
    border-color: var(--ok);
  }

  .q-incorrect {
    border-color: var(--bad, #ef4444);
  }

  .q-neutral {
    border-color: var(--accent);
  }

  .q-prompt-row {
    display: flex;
    align-items: flex-start;
    gap: 0.55rem;
    margin-bottom: 0.65rem;
  }

  .q-num {
    font-size: 0.78rem;
    font-weight: 700;
    padding: 0.12rem 0.45rem;
    border-radius: 999px;
    background: var(--hover);
    color: var(--muted);
    flex-shrink: 0;
  }

  .q-prompt {
    font-weight: 600;
    flex: 1;
    line-height: 1.4;
  }

  .badge {
    font-size: 0.76rem;
    font-weight: 700;
    padding: 0.15rem 0.5rem;
    border-radius: 999px;
    flex-shrink: 0;
  }

  .badge.ok {
    background: rgba(34, 197, 94, 0.16);
    color: var(--ok);
  }

  .badge.bad {
    background: rgba(239, 68, 68, 0.16);
    color: #ef4444;
  }

  .badge.neutral {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .q-img {
    max-width: 100%;
    max-height: 280px;
    border-radius: 6px;
    margin: 0.4rem 0 0.7rem;
    display: block;
  }

  .opt-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .opt-row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.45rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    cursor: pointer;
  }

  .opt-row:hover {
    background: var(--hover);
  }

  .q-select,
  .q-input {
    width: 100%;
    max-width: 420px;
    padding: 0.5rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--text);
    font-size: 0.92rem;
  }

  .grid-wrap {
    overflow-x: auto;
  }

  .q-grid {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.88rem;
  }

  .q-grid th,
  .q-grid td {
    padding: 0.45rem 0.55rem;
    border-bottom: 1px solid var(--border);
  }

  .grid-cell {
    text-align: center;
  }

  .q-feedback {
    margin-top: 0.75rem;
    padding: 0.65rem 0.8rem;
    border-radius: 6px;
    background: var(--hover);
    font-size: 0.88rem;
    line-height: 1.45;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .teacher-note {
    white-space: pre-wrap;
  }

  .quiz-footer {
    display: flex;
    gap: 0.6rem;
    align-items: center;
  }

  .order-list {
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
    margin-top: 0.35rem;
  }

  .order-row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.45rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--card);
  }

  .order-idx {
    font-weight: 700;
    color: var(--accent, #17e8e2);
    min-width: 1.4rem;
  }

  .order-text {
    flex: 1;
  }

  .order-btns {
    display: flex;
    gap: 0.25rem;
  }

  .hint-wrap {
    margin-top: 0.55rem;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    align-items: flex-start;
  }

  .hint-card {
    width: 100%;
    box-sizing: border-box;
    padding: 0.5rem 0.7rem;
    border-radius: 6px;
    background: rgba(23, 232, 226, 0.08);
    border: 1px solid rgba(23, 232, 226, 0.25);
    font-size: 0.86rem;
    line-height: 1.45;
  }
</style>
