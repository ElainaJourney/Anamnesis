<script>
  /**
   * ExpeditionPlayer.svelte — Distraction-Free Duolingo-Style Expedition Session Player.
   *
   * Renders every activity synthesized by `core/src/expedition.rs` from Anki `.apkg`/`.csv`
   * decks (and base-course gap fills):
   *   - `choice.single`   (4-option card grid, keys 1–4)
   *   - `match.pairs`     (2-column 5-pair tap-to-match board)
   *   - `categorize`      (rapid-fire bucket sort, e.g. der/die/das or tool modes)
   *   - `order.tokens`    (word-bank sentence builder)
   *   - `cloze`           (context blank — tile bank early, typed later)
   *   - `text.short`      (active typed recall & audio dictation with typo forgiveness)
   *   - `speak.repeat`    (native mic pronunciation check + "Can't speak now" skip)
   *   - `card.occlusion`  (image-occlusion SVG mask reveal)
   *   - `card.flashcard`  (classic flip card with 1–4 FSRS ratings)
   *
   * Every step writes real FSRS `reviewed` events to `state/events.jsonl` so the Learn Flame
   * and spaced-repetition scheduler stay unified across Desktop, 3D Loci, and VR.
   */
  import { onDestroy } from 'svelte';
  import { renderStudyRichText } from './markdown.js';
  import {
    evaluatePronunciationAttempt,
    getNativeMicLiveStatus,
    gradeExpeditionTypedAnswer,
    recordEvent,
    startNativeMicRecording,
    stopNativeMicRecording,
    synthesizeReadAloud,
    toMediaUrl
  } from './api.js';

  let {
    session = null,
    companion = { name: 'Marta' },
    practiceVoiceStyle = '',
    inlineLessonMode = false,
    nextLessonTitle = '',
    onNextLesson = null,
    onSessionFinished = () => {},
    onOpenLessonArcade = null,
    onExit = () => {},
    onStartAnother = () => {},
    onStreakUpdated = () => {}
  } = $props();

  let focusedWithin = $state(false);
  let completionFiredForSession = '';

  let queue = $state([]);
  let totalPlanned = $state(1);
  let currentIdx = $state(0);
  let completedCount = $state(0);
  let missedOnce = $state(new Set());
  let correctFirstTry = $state(0);
  let finished = $state(false);

  // Per-step interactive state
  let selectedChoice = $state('');
  let selectedChoices = $state([]);
  let typedInput = $state('');
  let assembledTokens = $state([]); // [{ idx, text }]
  let revealed = $state(false);
  let phase = $state('answering'); // 'answering' | 'feedback'
  let lastResult = $state(null); // { passed, title, detail, rating }

  // Match pairs state
  let matchLeftItems = $state([]);
  let matchRightItems = $state([]);
  let pickedLeft = $state('');
  let pickedRight = $state('');
  let matchedIds = $state(new Set());
  let wrongFlashPair = $state(false);

  // Categorize state
  let catCursor = $state(0);
  let catWrongMsg = $state('');
  let catMistakes = $state(0);

  // Audio & Mic state
  let activeAudio = null;
  let playingAudio = $state(false);
  let micRecording = $state(false);
  let micLevel = $state(0);
  let micBusy = $state(false);
  let micPoll = null;
  let spokenReport = $state(null);

  // Shortcut key-chord state
  let pressedChord = $state([]);

  const activeStep = $derived(queue[currentIdx] || null);
  const progressPct = $derived(
    totalPlanned > 0 ? Math.min(100, Math.round((completedCount / totalPlanned) * 100)) : 0
  );

  function shuffleCopy(arr, seed = 1) {
    const out = [...arr];
    let s = seed;
    for (let i = out.length - 1; i > 0; i--) {
      s = (s * 1664525 + 1013904223) >>> 0;
      const j = s % (i + 1);
      [out[i], out[j]] = [out[j], out[i]];
    }
    return out;
  }

  function resetStepState(step) {
    stopAudio();
    selectedChoice = '';
    selectedChoices = [];
    typedInput = '';
    assembledTokens = [];
    revealed = false;
    phase = 'answering';
    lastResult = null;
    pickedLeft = '';
    pickedRight = '';
    matchedIds = new Set();
    wrongFlashPair = false;
    catCursor = 0;
    catWrongMsg = '';
    catMistakes = 0;
    spokenReport = null;
    pressedChord = [];

    if (step && step.kind === 'match.pairs') {
      matchLeftItems = shuffleCopy(step.pairs || [], currentIdx * 31 + 7);
      matchRightItems = shuffleCopy(step.pairs || [], currentIdx * 47 + 13);
    } else {
      matchLeftItems = [];
      matchRightItems = [];
    }
  }

  function replayInlineSession() {
    const steps = (session && session.steps) || [];
    queue = [...steps];
    totalPlanned = Math.max(1, steps.length);
    currentIdx = 0;
    completedCount = 0;
    missedOnce = new Set();
    correctFirstTry = 0;
    finished = steps.length === 0;
    completionFiredForSession = '';
    resetStepState(steps[0] || null);
  }

  $effect(() => {
    const steps = (session && session.steps) || [];
    queue = [...steps];
    totalPlanned = Math.max(1, steps.length);
    currentIdx = 0;
    completedCount = 0;
    missedOnce = new Set();
    correctFirstTry = 0;
    finished = steps.length === 0;
    completionFiredForSession = '';
    resetStepState(steps[0] || null);
  });

  $effect(() => {
    const steps = (session && session.steps) || [];
    const sid = (session && session.sessionId) || 'default';
    if (finished && steps.length > 0 && completionFiredForSession !== sid) {
      completionFiredForSession = sid;
      onSessionFinished();
    }
  });

  function stopAudio() {
    if (activeAudio) {
      try {
        activeAudio.pause();
      } catch (_) {}
      activeAudio = null;
    }
    playingAudio = false;
    if (micPoll) {
      clearInterval(micPoll);
      micPoll = null;
    }
  }

  onDestroy(() => {
    stopAudio();
  });

  async function playStepAudio() {
    if (!activeStep) return;
    stopAudio();
    playingAudio = true;
    try {
      let src = '';
      if (activeStep.audioPath) {
        src = toMediaUrl(activeStep.audioPath);
      } else {
        const textToSpeak =
          activeStep.kind === 'text.short' && activeStep.prompt.toLowerCase().includes('listen')
            ? activeStep.answer
            : activeStep.prompt.replace(/______|\[.*?\]/g, activeStep.answer);
        const res = await synthesizeReadAloud(
          textToSpeak,
          activeStep.languageIso || 'en',
          practiceVoiceStyle || null
        );
        if (res && res.audioBase64) {
          src = `data:${res.mime || 'audio/wav'};base64,${res.audioBase64}`;
        }
      }
      if (!src) {
        playingAudio = false;
        return;
      }
      const audio = new Audio(src);
      activeAudio = audio;
      audio.onended = () => {
        playingAudio = false;
      };
      audio.onerror = () => {
        playingAudio = false;
      };
      await audio.play();
    } catch (_) {
      playingAudio = false;
    }
  }

  async function logCardReview(cardKey, courseId, lessonId, title, rating) {
    if (!cardKey) return;
    const outcome = rating >= 3 ? 'pass' : 'fail';
    const updated = await recordEvent({
      id: '',
      timestamp: '',
      client: 'anamnesis-desktop',
      verb: 'reviewed',
      modality: activeStep?.kind === 'speak.repeat' ? 'speaking' : 'reading',
      target: {
        courseId: courseId || 'deck',
        lessonId: lessonId || 'expedition',
        itemId: cardKey,
        platform: 'anamnesis-expedition',
        title: title || ''
      },
      evaluations: [{ concept: cardKey, outcome, fsrsRating: rating }],
      result: { score: outcome === 'pass' ? 1.0 : 0.0, durationSec: 12, graded: true }
    }).catch(() => null);
    if (updated) onStreakUpdated(updated);
  }

  async function finishStep(passed, title, detail, rating = passed ? 3 : 1, logDirect = true) {
    if (!activeStep || phase === 'feedback') return;
    phase = 'feedback';
    lastResult = { passed, title, detail, rating };

    if (logDirect) {
      await logCardReview(
        activeStep.cardKey,
        activeStep.courseId,
        activeStep.lessonId,
        activeStep.prompt,
        rating
      );
    }

    if (passed) {
      if (!missedOnce.has(activeStep.stepId)) {
        correctFirstTry += 1;
      }
    } else if (!missedOnce.has(activeStep.stepId)) {
      const nextSet = new Set(missedOnce);
      nextSet.add(activeStep.stepId);
      missedOnce = nextSet;
      queue = [...queue, { ...activeStep, stepId: `${activeStep.stepId}-retry` }];
    }
  }

  function advanceNext() {
    if (!lastResult) return;
    if (lastResult.passed) {
      completedCount = Math.min(totalPlanned, completedCount + 1);
    }
    if (currentIdx < queue.length - 1) {
      currentIdx += 1;
      resetStepState(queue[currentIdx]);
    } else {
      completedCount = totalPlanned;
      finished = true;
      stopAudio();
    }
  }

  function handleCheckChoice() {
    if (!activeStep || !selectedChoice) return;
    const norm = (s) => String(s || '').trim().toLowerCase();
    const expected = norm(activeStep.answer);
    const chosen = norm(selectedChoice);
    const passed =
      chosen === expected ||
      expected.split('/').some((alt) => norm(alt) === chosen);
    finishStep(
      passed,
      passed ? 'Nice work!' : 'Not quite — we’ll loop this one back',
      passed ? activeStep.notes || '' : `Correct answer: ${activeStep.answer}${activeStep.notes ? `\n${activeStep.notes}` : ''}`,
      passed ? 3 : 1
    );
  }

  function toggleMultiChoice(opt) {
    if (phase !== 'answering') return;
    if (selectedChoices.includes(opt)) {
      selectedChoices = selectedChoices.filter((x) => x !== opt);
    } else {
      selectedChoices = [...selectedChoices, opt];
    }
  }

  function handleCheckMultiChoice() {
    if (!activeStep || selectedChoices.length === 0) return;
    const norm = (s) => String(s || '').trim().toLowerCase().replace(/\s+/g, ' ');
    const expectedArr =
      Array.isArray(activeStep.correctOptions) && activeStep.correctOptions.length > 0
        ? activeStep.correctOptions
        : String(activeStep.answer || '').split(/\s*[,/]\s*/).filter(Boolean);
    const pickedSet = new Set(selectedChoices.map(norm));
    const expectedSet = new Set(expectedArr.map(norm));
    const passed =
      pickedSet.size === expectedSet.size && [...expectedSet].every((v) => pickedSet.has(v));
    finishStep(
      passed,
      passed ? 'Nice work — got all of them!' : 'Not quite — check all matching answers',
      passed
        ? activeStep.notes || ''
        : `Correct answers: ${expectedArr.join(', ')}${activeStep.notes ? `\n${activeStep.notes}` : ''}`,
      passed ? 3 : 1
    );
  }

  async function handleCheckTyped() {
    if (!activeStep || !typedInput.trim()) return;
    const g = await gradeExpeditionTypedAnswer(
      typedInput.trim(),
      activeStep.answer,
      activeStep.languageIso || 'en'
    );
    finishStep(
      g.passed,
      g.passed ? (g.exact ? 'Spot on!' : 'Close enough!') : 'Let’s revisit that one',
      g.feedbackHint + (activeStep.notes ? `\n${activeStep.notes}` : ''),
      g.passed ? (g.exact ? 4 : 3) : 1
    );
  }

  function toggleBankToken(idx, text) {
    if (phase !== 'answering') return;
    if (assembledTokens.some((t) => t.idx === idx)) return;
    assembledTokens = [...assembledTokens, { idx, text }];
  }

  function removeAssembledToken(idx) {
    if (phase !== 'answering') return;
    assembledTokens = assembledTokens.filter((t) => t.idx !== idx);
  }

  function handleCheckOrderTokens() {
    if (!activeStep || assembledTokens.length === 0) return;
    const got = assembledTokens.map((t) => t.text.trim().toLowerCase()).join(' ');
    const exp = (activeStep.expectedTokens || []).map((t) => t.trim().toLowerCase()).join(' ');
    const passed = got === exp;
    finishStep(
      passed,
      passed ? 'Great sentence!' : 'Check the word order',
      passed ? activeStep.notes || '' : `Expected: ${(activeStep.expectedTokens || []).join(' ')}`,
      passed ? 3 : 1
    );
  }

  function handlePickPair(side, item) {
    if (phase !== 'answering' || matchedIds.has(item.pairId)) return;
    if (side === 'left') pickedLeft = item.pairId;
    if (side === 'right') pickedRight = item.pairId;

    if (pickedLeft && pickedRight) {
      if (pickedLeft === pickedRight) {
        const nextMatched = new Set(matchedIds);
        nextMatched.add(item.pairId);
        matchedIds = nextMatched;
        logCardReview(item.cardKey, activeStep.courseId, activeStep.lessonId, item.left, 3);
        pickedLeft = '';
        pickedRight = '';
        if (nextMatched.size >= (activeStep.pairs || []).length) {
          finishStep(true, 'All pairs matched!', 'Every card scheduled in FSRS.', 3, false);
        }
      } else {
        wrongFlashPair = true;
        setTimeout(() => {
          wrongFlashPair = false;
          pickedLeft = '';
          pickedRight = '';
        }, 420);
      }
    }
  }

  function handlePickBucket(bucket) {
    if (!activeStep || phase !== 'answering') return;
    const items = activeStep.categorizeItems || [];
    const cur = items[catCursor];
    if (!cur) return;
    if (cur.bucket === bucket) {
      catWrongMsg = '';
      logCardReview(cur.cardKey, activeStep.courseId, activeStep.lessonId, cur.text, 3);
      if (catCursor >= items.length - 1) {
        const passed = catMistakes <= 1;
        finishStep(
          passed,
          passed ? 'Clean sort!' : 'Good practice — we’ll sharpen those groups',
          `Sorted ${items.length} items across ${(activeStep.buckets || []).join(', ')}.`,
          passed ? 3 : 2,
          false
        );
      } else {
        catCursor += 1;
      }
    } else {
      catMistakes += 1;
      catWrongMsg = `Try again — "${cur.text}" belongs in ${cur.bucket}.`;
      logCardReview(cur.cardKey, activeStep.courseId, activeStep.lessonId, cur.text, 1);
    }
  }

  async function toggleSpeakRecord() {
    if (!activeStep || micBusy) return;
    if (!micRecording) {
      micBusy = true;
      spokenReport = null;
      try {
        await startNativeMicRecording(false);
        micRecording = true;
        micPoll = setInterval(async () => {
          const st = await getNativeMicLiveStatus().catch(() => null);
          if (st) micLevel = st.level || 0;
        }, 100);
      } catch (err) {
        spokenReport = { error: String(err) };
      } finally {
        micBusy = false;
      }
    } else {
      micBusy = true;
      if (micPoll) {
        clearInterval(micPoll);
        micPoll = null;
      }
      try {
        const clip = await stopNativeMicRecording();
        micRecording = false;
        micLevel = 0;
        const rep = await evaluatePronunciationAttempt({
          wavBase64: clip.wavBase64,
          expectedText: activeStep.prompt,
          languageIso: activeStep.languageIso || 'de'
        });
        spokenReport = rep;
        const passed = Boolean(rep && (rep.accuracyPct ?? 0) >= 65);
        finishStep(
          passed,
          passed ? `Clear pronunciation (${rep.accuracyPct}%)!` : `Heard: "${rep?.heardText || '…'}" (${rep?.accuracyPct ?? 0}%)`,
          passed ? activeStep.answer : `Target: ${activeStep.prompt}`,
          passed ? 3 : 2
        );
      } catch (err) {
        micRecording = false;
        spokenReport = { error: String(err) };
      } finally {
        micBusy = false;
      }
    }
  }

  function handleSkipSpeech() {
    if (!activeStep) return;
    if (currentIdx < queue.length - 1) {
      currentIdx += 1;
      resetStepState(queue[currentIdx]);
    } else {
      finished = true;
    }
  }

  function toggleChordKey(keyLabel) {
    if (phase !== 'answering') return;
    if (pressedChord.includes(keyLabel)) {
      pressedChord = pressedChord.filter((k) => k !== keyLabel);
    } else {
      pressedChord = [...pressedChord, keyLabel];
    }
  }

  function handleCheckShortcutChord() {
    if (!activeStep || pressedChord.length === 0) return;
    const norm = (k) => String(k || '').trim().toLowerCase();
    const expected = (activeStep.expectedTokens || []).map(norm);
    const actual = pressedChord.map(norm);
    const passed =
      expected.length === actual.length &&
      expected.every((k, i) => actual[i] === k || (expected.length >= 2 && actual.includes(k) && expected.includes('ctrl') === actual.includes('ctrl') && expected.includes('shift') === actual.includes('shift') && expected.includes('alt') === actual.includes('alt')));
    finishStep(
      passed,
      passed ? 'Shortcut locked in!' : 'Not quite that key combo',
      passed ? (activeStep.notes || activeStep.answer) : `Expected: ${activeStep.answer}${activeStep.notes ? `\n${activeStep.notes}` : ''}`,
      passed ? 3 : 1
    );
  }

  function handleKeydown(e) {
    if (!activeStep || finished) return;
    if (inlineLessonMode && !focusedWithin) return;
    const tag = (e.target && e.target.tagName) || '';
    const inInput = tag === 'INPUT' || tag === 'TEXTAREA';

    if (phase === 'feedback' && e.key === 'Enter') {
      e.preventDefault();
      advanceNext();
      return;
    }
    if (inInput) return;

    if (activeStep.kind === 'choice.multi' && phase === 'answering') {
      const k = parseInt(e.key, 10);
      if (k >= 1 && k <= 9 && activeStep.options && activeStep.options[k - 1]) {
        toggleMultiChoice(activeStep.options[k - 1]);
      } else if (e.key === 'Enter' && selectedChoices.length > 0) {
        e.preventDefault();
        handleCheckMultiChoice();
      }
    } else if ((activeStep.kind === 'choice.single' || (activeStep.kind === 'cloze' && activeStep.useTileInput)) && phase === 'answering') {
      const k = parseInt(e.key, 10);
      if (k >= 1 && k <= 9 && activeStep.options && activeStep.options[k - 1]) {
        selectedChoice = activeStep.options[k - 1];
      } else if (e.key === 'Enter' && selectedChoice) {
        e.preventDefault();
        handleCheckChoice();
      }
    } else if (activeStep.kind === 'shortcut.chord' && phase === 'answering') {
      e.preventDefault();
      e.stopPropagation();
      const mapKey = (ev) => {
        if (ev.key === 'Control') return 'Ctrl';
        if (ev.key === 'Shift') return 'Shift';
        if (ev.key === 'Alt') return 'Alt';
        if (ev.key === 'Meta') return 'Cmd';
        if (ev.key === ' ') return 'Space';
        if (ev.key === 'Escape') return 'Esc';
        if (ev.key === 'Tab') return 'Tab';
        if (ev.key === 'Enter') return 'Enter';
        if (ev.key === 'Backspace') return 'Backspace';
        if (ev.key === 'Delete') return 'Delete';
        return ev.key.length === 1 ? ev.key.toUpperCase() : ev.key;
      };
      if (e.key === 'Enter' && pressedChord.length > 0 && !(activeStep.expectedTokens || []).includes('Enter')) {
        handleCheckShortcutChord();
        return;
      }
      if (e.key === 'Backspace' && pressedChord.length > 0 && !(activeStep.expectedTokens || []).includes('Backspace')) {
        pressedChord = pressedChord.slice(0, -1);
        return;
      }
      const nextKeys = [];
      if (e.ctrlKey && e.key !== 'Control') nextKeys.push('Ctrl');
      if (e.shiftKey && e.key !== 'Shift') nextKeys.push('Shift');
      if (e.altKey && e.key !== 'Alt') nextKeys.push('Alt');
      if (e.metaKey && e.key !== 'Meta') nextKeys.push('Cmd');
      const mainKey = mapKey(e);
      if (mainKey && !nextKeys.includes(mainKey)) nextKeys.push(mainKey);
      if (nextKeys.length >= 2) {
        pressedChord = nextKeys;
      } else if (pressedChord.length < (activeStep.expectedTokens || []).length) {
        if (!pressedChord.includes(mainKey)) {
          pressedChord = [...pressedChord, mainKey];
        }
      }
    } else if ((activeStep.kind === 'card.flashcard' || activeStep.kind === 'card.occlusion') && phase === 'answering') {
      if (!revealed && (e.code === 'Space' || e.key === 'Enter')) {
        e.preventDefault();
        revealed = true;
      } else if (revealed) {
        if (e.key === '1') finishStep(false, 'Scheduled soon', activeStep.notes || '', 1);
        else if (e.key === '2') finishStep(true, 'Marked Hard', activeStep.notes || '', 2);
        else if (e.key === '3') finishStep(true, 'Good recall!', activeStep.notes || '', 3);
        else if (e.key === '4') finishStep(true, 'Easy recall!', activeStep.notes || '', 4);
      }
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div
  class="exp-shell"
  class:inline-mode={inlineLessonMode}
  role="region"
  aria-label={inlineLessonMode ? 'Interactive Lesson Practice' : 'Expedition Practice'}
  onpointerdown={() => (focusedWithin = true)}
  onfocusin={() => (focusedWithin = true)}
  onfocusout={(e) => {
    if (!e.currentTarget.contains(e.relatedTarget)) focusedWithin = false;
  }}
>
  <!-- Minimalist Session Progress Header -->
  <header class="exp-topbar">
    {#if inlineLessonMode}
      <span class="badge ok">🎯 Lesson Practice</span>
    {:else}
      <button type="button" class="secondary small" onclick={onExit}>✕ Exit</button>
    {/if}
    <div class="exp-progress-track" aria-label="Expedition progress">
      <div class="exp-progress-fill" style={`width:${progressPct}%`}></div>
    </div>
    <span class="badge">
      {inlineLessonMode ? `Step ${Math.min(completedCount + 1, totalPlanned)} / ${totalPlanned}` : ((session && session.branchTitle) || 'Expedition')}
    </span>
  </header>

  {#if finished}
    <section class="card exp-summary">
      <div class="summary-kicker">{inlineLessonMode ? 'Lesson Practice Complete' : 'Territory Charted'}</div>
      <h2>{inlineLessonMode ? '✓ Lesson Activities Complete!' : 'Expedition Complete!'}</h2>
      <p class="muted">
        {correctFirstTry} of {totalPlanned} cleared on the first try.
        {#if session && session.ankiStepCount > 0}
          Powered by {session.ankiStepCount} Anki step{session.ankiStepCount === 1 ? '' : 's'}
          {#if session.gapFillStepCount > 0}
            + {session.gapFillStepCount} lesson check{session.gapFillStepCount === 1 ? '' : 's'}
          {/if}.
        {/if}
      </p>
      <div class="summary-actions">
        {#if inlineLessonMode}
          {#if onNextLesson}
            <button type="button" onclick={onNextLesson}>
              {nextLessonTitle ? `Next Lesson: ${nextLessonTitle} →` : 'Next Lesson →'}
            </button>
          {/if}
          {#if onOpenLessonArcade}
            <button type="button" class="secondary" onclick={onOpenLessonArcade}>
              🕹️ Play Lesson Minigame
            </button>
          {/if}
          <button type="button" class="secondary" onclick={replayInlineSession}>
            ↻ Practice Again
          </button>
        {:else}
          <button type="button" onclick={onStartAnother}>Continue Next Trail ⚡</button>
          <button type="button" class="secondary" onclick={onExit}>Pick Another Branch 🗺️</button>
        {/if}
      </div>
    </section>
  {:else if activeStep}
    <section class="card exp-stage">
      <div class="exp-meta">
        <span class="badge ok">
          {activeStep.sourceKind === 'anki'
            ? '🗂 Anki'
            : activeStep.sourceKind === 'course-cloze'
              ? '✨ Transcript Fill'
              : activeStep.sourceKind === 'lesson-notes'
                ? '📚 Lesson Check'
                : '📚 Course Quiz'}
          · {activeStep.sourceLabel}
        </span>
        <span class="muted small-txt">Step {Math.min(completedCount + 1, totalPlanned)} / {totalPlanned}</span>
      </div>

      <!-- 1. Multiple Choice / Tile Cloze -->
      {#if activeStep.kind === 'choice.single' || (activeStep.kind === 'cloze' && activeStep.useTileInput)}
        <h2 class="exp-prompt">{@html renderStudyRichText(activeStep.prompt)}</h2>
        {#if activeStep.audioPath}
          <button type="button" class="secondary small audio-btn" onclick={playStepAudio}>
            {playingAudio ? '🔊 Playing…' : '🔊 Listen'}
          </button>
        {/if}
        <div class="choice-grid">
          {#each activeStep.options || [] as opt, i}
            <button
              type="button"
              class="choice-card"
              class:selected={selectedChoice === opt}
              disabled={phase === 'feedback'}
              onclick={() => (selectedChoice = opt)}
            >
              <span class="choice-num">{i + 1}</span>
              <span>{@html renderStudyRichText(opt)}</span>
            </button>
          {/each}
        </div>
        {#if phase === 'answering'}
          <div class="exp-action-row">
            <button type="button" disabled={!selectedChoice} onclick={handleCheckChoice}>Check Answer</button>
          </div>
        {/if}

      <!-- 1b. Multi-Select Checkbox Choice -->
      {:else if activeStep.kind === 'choice.multi'}
        <div class="exp-kicker">Select all that apply</div>
        <h2 class="exp-prompt">{@html renderStudyRichText(activeStep.prompt)}</h2>
        <div class="choice-grid">
          {#each activeStep.options || [] as opt, i}
            {@const checked = selectedChoices.includes(opt)}
            <button
              type="button"
              class="choice-card"
              class:selected={checked}
              aria-pressed={checked}
              disabled={phase === 'feedback'}
              onclick={() => toggleMultiChoice(opt)}
            >
              <span aria-hidden="true">{checked ? '☑' : '☐'}</span>
              <span class="choice-num">{i + 1}</span>
              <span>{@html renderStudyRichText(opt)}</span>
            </button>
          {/each}
        </div>
        {#if phase === 'answering'}
          <div class="exp-action-row">
            <button type="button" disabled={selectedChoices.length === 0} onclick={handleCheckMultiChoice}>Check Answer</button>
          </div>
        {/if}

      <!-- 1c. Tool Key-Chord / Shortcut Drill -->
      {:else if activeStep.kind === 'shortcut.chord'}
        <div class="exp-kicker">Press or tap the keyboard shortcut</div>
        <h2 class="exp-prompt">{@html renderStudyRichText(activeStep.prompt)}</h2>
        <div class="assembly-tray">
          {#if pressedChord.length === 0}
            <span class="muted">Press keys on your keyboard or tap keycaps below…</span>
          {:else}
            {#each pressedChord as k, ki}
              {#if ki > 0}<span class="muted" style="font-weight:700;">+</span>{/if}
              <kbd class="keycap placed">{k}</kbd>
            {/each}
          {/if}
        </div>
        <div class="token-bank">
          {#each activeStep.tokens || [] as k}
            {@const used = pressedChord.includes(k)}
            <button
              type="button"
              class="keycap-btn"
              class:used
              disabled={phase === 'feedback'}
              onclick={() => toggleChordKey(k)}
            >
              {k}
            </button>
          {/each}
        </div>
        {#if phase === 'answering'}
          <div class="exp-action-row">
            <button type="button" disabled={pressedChord.length === 0} onclick={handleCheckShortcutChord}>Check Shortcut</button>
            <button type="button" class="secondary small" onclick={() => (pressedChord = [])}>Clear</button>
          </div>
        {/if}

      <!-- 2. Word-Bank Sentence Builder -->
      {:else if activeStep.kind === 'order.tokens'}
        <div class="exp-kicker">Build the translation</div>
        <h2 class="exp-prompt">{activeStep.prompt}</h2>
        <div class="assembly-tray">
          {#if assembledTokens.length === 0}
            <span class="muted">Tap word tiles below in order…</span>
          {:else}
            {#each assembledTokens as t (t.idx)}
              <button
                type="button"
                class="word-tile placed"
                onclick={() => removeAssembledToken(t.idx)}
              >
                {t.text}
              </button>
            {/each}
          {/if}
        </div>
        <div class="token-bank">
          {#each activeStep.tokens || [] as tok, i}
            {@const used = assembledTokens.some((t) => t.idx === i)}
            <button
              type="button"
              class="word-tile"
              class:used
              disabled={used || phase === 'feedback'}
              onclick={() => toggleBankToken(i, tok)}
            >
              {tok}
            </button>
          {/each}
        </div>
        {#if phase === 'answering'}
          <div class="exp-action-row">
            <button type="button" disabled={assembledTokens.length === 0} onclick={handleCheckOrderTokens}>Check Order</button>
            <button type="button" class="secondary small" onclick={() => (assembledTokens = [])}>Clear</button>
          </div>
        {/if}

      <!-- 3. Match Pairs Board -->
      {:else if activeStep.kind === 'match.pairs'}
        <div class="exp-kicker">Tap the matching pairs</div>
        <h2 class="exp-prompt">{activeStep.prompt}</h2>
        <div class="match-grid" class:shake={wrongFlashPair}>
          <div class="match-col">
            {#each matchLeftItems as item (item.pairId)}
              <button
                type="button"
                class="pair-tile"
                class:picked={pickedLeft === item.pairId}
                class:matched={matchedIds.has(item.pairId)}
                disabled={matchedIds.has(item.pairId)}
                onclick={() => handlePickPair('left', item)}
              >
                {item.left}
              </button>
            {/each}
          </div>
          <div class="match-col">
            {#each matchRightItems as item (item.pairId)}
              <button
                type="button"
                class="pair-tile"
                class:picked={pickedRight === item.pairId}
                class:matched={matchedIds.has(item.pairId)}
                disabled={matchedIds.has(item.pairId)}
                onclick={() => handlePickPair('right', item)}
              >
                {item.right}
              </button>
            {/each}
          </div>
        </div>

      <!-- 4. Bucket Categorize Sort (e.g. der / die / das or Blender Modes) -->
      {:else if activeStep.kind === 'categorize'}
        {@const curItem = (activeStep.categorizeItems || [])[catCursor]}
        <div class="exp-kicker">Sort each item ({catCursor + 1} / {(activeStep.categorizeItems || []).length})</div>
        {#if curItem}
          <h2 class="exp-prompt center">{curItem.text}</h2>
          {#if catWrongMsg}
            <div class="cat-hint">{catWrongMsg}</div>
          {/if}
          <div class="bucket-row">
            {#each activeStep.buckets || [] as b}
              <button
                type="button"
                class="bucket-btn"
                disabled={phase === 'feedback'}
                onclick={() => handlePickBucket(b)}
              >
                {b}
              </button>
            {/each}
          </div>
        {/if}

      <!-- 5. Typed Recall / Dictation / Typed Cloze -->
      {:else if activeStep.kind === 'text.short' || activeStep.kind === 'cloze'}
        <div class="exp-kicker">{activeStep.audioPath ? 'Listen & type' : 'Recall & type'}</div>
        <h2 class="exp-prompt">{activeStep.prompt}</h2>
        {#if activeStep.audioPath || activeStep.languageIso}
          <button type="button" class="secondary small audio-btn" onclick={playStepAudio}>
            {playingAudio ? '🔊 Playing…' : '🔊 Play Audio'}
          </button>
        {/if}
        <form
          onsubmit={(e) => {
            e.preventDefault();
            handleCheckTyped();
          }}
        >
          <input
            class="typed-input"
            type="text"
            bind:value={typedInput}
            placeholder="Type your answer…"
            disabled={phase === 'feedback'}
          />
          {#if phase === 'answering'}
            <div class="exp-action-row">
              <button type="submit" disabled={!typedInput.trim()}>Check Answer</button>
              <button
                type="button"
                class="secondary small"
                onclick={() => finishStep(false, 'No worries!', `Answer: ${activeStep.answer}`, 1)}
              >
                Reveal
              </button>
            </div>
          {/if}
        </form>

      <!-- 6. Speak & Repeat -->
      {:else if activeStep.kind === 'speak.repeat'}
        <div class="exp-kicker">Speak this phrase aloud</div>
        <h2 class="exp-prompt">{activeStep.prompt}</h2>
        <div class="muted" style="margin-bottom:0.85rem;">{activeStep.answer}</div>
        <div class="speak-controls">
          <button type="button" class="secondary small" onclick={playStepAudio}>
            {playingAudio ? '🔊 Playing…' : '🔊 Hear Model'}
          </button>
          <button
            type="button"
            class={micRecording ? 'mic-live' : ''}
            disabled={micBusy || phase === 'feedback'}
            onclick={toggleSpeakRecord}
          >
            {micRecording ? '■ Stop & Check' : '🎙 Record'}
          </button>
          {#if micRecording}
            <span class="meter-bars" aria-hidden="true">
              {#each [0.18, 0.36, 0.56, 0.78] as thresh}
                <span class="meter-bar" class:lit={micLevel >= thresh}></span>
              {/each}
            </span>
          {/if}
          {#if activeStep.allowSkipSpeech && phase === 'answering'}
            <button type="button" class="secondary small" onclick={handleSkipSpeech}>
              Can’t speak right now
            </button>
          {/if}
        </div>
        {#if spokenReport && spokenReport.error}
          <div class="cat-hint">{spokenReport.error}</div>
        {/if}

      <!-- 7. Image Occlusion / Classic Flashcard -->
      {:else}
        <h2 class="exp-prompt">{@html renderStudyRichText(activeStep.prompt)}</h2>
        {#if activeStep.imagePath}
          <div class="occ-wrap">
            <img src={toMediaUrl(activeStep.imagePath)} alt={activeStep.prompt} />
            {#if !revealed && activeStep.questionMaskPath}
              <img class="occ-overlay" src={toMediaUrl(activeStep.questionMaskPath)} alt="" aria-hidden="true" />
            {:else if revealed && activeStep.answerMaskPath}
              <img class="occ-overlay" src={toMediaUrl(activeStep.answerMaskPath)} alt="" aria-hidden="true" />
            {/if}
            {#if !revealed && activeStep.occlusionRects && activeStep.occlusionRects.length > 0}
              <svg class="occ-overlay" viewBox="0 0 1 1" preserveAspectRatio="none">
                {#each activeStep.occlusionRects as r}
                  <rect
                    x={r.left}
                    y={r.top}
                    width={r.width}
                    height={r.height}
                    fill="#f42eb1"
                    fill-opacity="0.88"
                    stroke="#ffffff"
                    stroke-width="0.008"
                  />
                {/each}
              </svg>
            {/if}
          </div>
        {/if}
        {#if !revealed}
          <div class="exp-action-row">
            <button type="button" onclick={() => (revealed = true)}>Reveal Answer</button>
            <span class="muted small-txt">Press Space</span>
          </div>
        {:else if phase === 'answering'}
          <div class="answer-box">
            <div class="exp-kicker">Answer</div>
            <div class="answer-val">{@html renderStudyRichText(activeStep.answer)}</div>
            {#if activeStep.notes}
              <div class="muted" style="margin-top:0.35rem;">{@html renderStudyRichText(activeStep.notes)}</div>
            {/if}
          </div>
          <div class="exp-action-row">
            <button type="button" class="secondary" onclick={() => finishStep(false, 'Scheduled soon', '', 1)}>1 · Again</button>
            <button type="button" class="secondary" onclick={() => finishStep(true, 'Marked Hard', '', 2)}>2 · Hard</button>
            <button type="button" onclick={() => finishStep(true, 'Good recall!', '', 3)}>3 · Good</button>
            <button type="button" class="secondary" onclick={() => finishStep(true, 'Easy recall!', '', 4)}>4 · Easy</button>
          </div>
        {/if}
      {/if}
    </section>

    <!-- Bottom Feedback Banner -->
    {#if phase === 'feedback' && lastResult}
      <div class="card exp-feedback" class:fb-ok={lastResult.passed} class:fb-err={!lastResult.passed}>
        <div>
          <strong>{lastResult.passed ? '✓ ' : '↻ '}{lastResult.title}</strong>
          <span class="muted companion-quip"> · {companion.name}</span>
          {#if lastResult.detail}
            <div class="fb-detail">{lastResult.detail}</div>
          {/if}
        </div>
        <button type="button" onclick={advanceNext}>Continue →</button>
      </div>
    {/if}
  {/if}
</div>

<style>
  .exp-shell { max-width: 760px; margin: 0 auto; display: flex; flex-direction: column; gap: 1rem; }
  .exp-topbar { display: flex; align-items: center; gap: 0.85rem; }
  .exp-progress-track { flex: 1; height: 10px; border-radius: 999px; background: rgba(154, 134, 224, 0.2); overflow: hidden; }
  .exp-progress-fill { height: 100%; border-radius: 999px; background: linear-gradient(90deg, #17e8e2, #f42eb1); transition: width 0.28s ease; }
  .exp-stage { padding: 1.6rem; border-color: var(--border-glow); }
  .exp-meta { display: flex; justify-content: space-between; align-items: center; gap: 0.5rem; flex-wrap: wrap; margin-bottom: 1.15rem; }
  .exp-kicker { font-size: 0.75rem; font-weight: 800; text-transform: uppercase; letter-spacing: 0.08em; color: var(--cyan); margin-bottom: 0.35rem; }
  .exp-prompt { margin: 0 0 1.25rem; font-size: 1.38rem; line-height: 1.4; white-space: pre-wrap; }
  .exp-prompt.center { text-align: center; font-size: 1.7rem; }
  .small-txt { font-size: 0.82rem; }
  .audio-btn { margin-bottom: 1rem; }
  .choice-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 0.65rem; }
  .choice-card { display: flex; align-items: center; gap: 0.65rem; text-align: left; background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.85rem 1rem; border-radius: 11px; }
  .choice-card.selected { border-color: var(--cyan); background: rgba(23, 232, 226, 0.14); }
  .choice-num { width: 24px; height: 24px; border-radius: 6px; display: grid; place-items: center; font-size: 0.78rem; font-weight: 750; background: var(--hover); color: var(--muted); flex-shrink: 0; }
  .assembly-tray { min-height: 60px; padding: 0.7rem; border-radius: 11px; border: 1px dashed var(--border-glow); background: rgba(23, 232, 226, 0.04); display: flex; flex-wrap: wrap; gap: 0.45rem; align-items: center; margin-bottom: 0.9rem; }
  .token-bank { display: flex; flex-wrap: wrap; gap: 0.45rem; }
  .word-tile { background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.48rem 0.85rem; border-radius: 9px; font-weight: 600; }
  .word-tile.placed { border-color: var(--cyan); background: rgba(23, 232, 226, 0.14); }
  .word-tile.used { opacity: 0.28; }
  .keycap, .keycap-btn { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-weight: 800; font-size: 0.92rem; padding: 0.48rem 0.85rem; border-radius: 8px; border: 1px solid var(--border); border-bottom-width: 3px; background: var(--bg); color: var(--text); box-shadow: none; }
  .keycap.placed, .keycap-btn.used { border-color: var(--cyan); background: rgba(23, 232, 226, 0.16); color: #eafffd; }
  .match-grid { display: grid; grid-template-columns: 1fr 1fr; gap: 0.85rem; }
  .match-col { display: flex; flex-direction: column; gap: 0.55rem; }
  .pair-tile { background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.75rem 0.9rem; border-radius: 10px; font-weight: 600; }
  .pair-tile.picked { border-color: var(--pink); background: rgba(244, 46, 177, 0.15); }
  .pair-tile.matched { border-color: var(--cyan); background: rgba(23, 232, 226, 0.16); opacity: 0.65; }
  .match-grid.shake { animation: exp-shake 0.3s ease; }
  @keyframes exp-shake { 0%,100%{transform:translateX(0)} 25%{transform:translateX(-5px)} 75%{transform:translateX(5px)} }
  .bucket-row { display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 0.65rem; }
  .bucket-btn { background: var(--bg); color: var(--text); border: 2px solid var(--border); box-shadow: none; padding: 1rem; font-size: 1.05rem; font-weight: 800; border-radius: 12px; }
  .bucket-btn:hover:not(:disabled) { border-color: var(--cyan); }
  .cat-hint { color: var(--warn); font-size: 0.86rem; text-align: center; margin-bottom: 0.8rem; }
  .typed-input { width: 100%; padding: 0.8rem 0.95rem; font-size: 1.05rem; border-radius: 10px; border: 1px solid var(--border); background: var(--bg); color: var(--text); }
  .speak-controls { display: flex; align-items: center; gap: 0.65rem; flex-wrap: wrap; }
  .mic-live { background: #e03e7f; }
  .meter-bars { display: inline-flex; gap: 3px; align-items: flex-end; height: 18px; }
  .meter-bar { width: 4px; height: 8px; border-radius: 2px; background: var(--border); }
  .meter-bar:nth-child(2) { height: 11px; }
  .meter-bar:nth-child(3) { height: 14px; }
  .meter-bar:nth-child(4) { height: 18px; }
  .meter-bar.lit { background: var(--cyan); }
  .occ-wrap { position: relative; display: inline-block; max-width: 100%; margin-bottom: 1rem; border-radius: 10px; overflow: hidden; border: 1px solid var(--border); }
  .occ-wrap img { display: block; max-width: 100%; max-height: 360px; }
  .occ-overlay { position: absolute; inset: 0; width: 100%; height: 100%; pointer-events: none; }
  .answer-box { background: rgba(23, 232, 226, 0.08); border: 1px solid rgba(23, 232, 226, 0.3); border-left: 4px solid var(--cyan); border-radius: 10px; padding: 0.95rem 1.1rem; margin-bottom: 1rem; }
  .answer-val { font-size: 1.2rem; font-weight: 750; }
  .exp-action-row { display: flex; align-items: center; gap: 0.65rem; flex-wrap: wrap; margin-top: 1.2rem; }
  .exp-feedback { display: flex; justify-content: space-between; align-items: center; gap: 1rem; flex-wrap: wrap; border-left: 5px solid var(--cyan); }
  .exp-feedback.fb-ok { background: rgba(56, 232, 176, 0.12); border-color: var(--ok); }
  .exp-feedback.fb-err { background: rgba(255, 107, 157, 0.12); border-color: var(--err); }
  .fb-detail { margin-top: 0.25rem; font-size: 0.88rem; white-space: pre-wrap; color: var(--muted); }
  .companion-quip { font-size: 0.82rem; }
  .exp-summary { text-align: center; padding: 2.25rem 1.5rem; }
  .summary-kicker { color: var(--cyan); font-weight: 800; text-transform: uppercase; letter-spacing: 0.09em; font-size: 0.78rem; }
  .exp-summary h2 { margin: 0.35rem 0 0.65rem; font-size: 1.85rem; }
  .summary-actions { display: flex; gap: 0.7rem; justify-content: center; flex-wrap: wrap; margin-top: 1.4rem; }
</style>
