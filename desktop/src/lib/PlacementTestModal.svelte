<script>
  /**
   * PlacementTestModal.svelte — Optional Adaptive Placement Test ("Skip What You Already Know").
   *
   * Supports individual courses (shelved or unshelved catalog outlines) and multi-course
   * UDC curriculums. Uses 100% real archived quizzes, installed human-authored Anki decks,
   * and teacher `.vtt` clozes — falling back transparently to honest Syllabus Readiness
   * Checkpoints when a `0 MB` outline has no downloaded quizzes yet.
   */
  import { onMount } from 'svelte';
  import {
    applyPlacementResult,
    buildPlacementAssessment,
    computePlacementFrontier,
    gradeExpeditionTypedAnswer,
    installOpenCatalogDeck,
    nextPlacementStage
  } from './api.js';

  let {
    courseId = null,
    udcCode = null,
    onClose = () => {},
    onApplied = () => {}
  } = $props();

  let phase = $state('loading'); // 'loading' | 'intro' | 'running' | 'summary' | 'error'
  let errorMsg = $state('');
  let assessment = $state(null);
  let loadingDeck = $state(false);
  let deckLoadMsg = $state('');

  // Adaptive runner state
  let outcomes = $state([]); // [{ stageIndex, status: 'passed' | 'rusty' | 'failed' }]
  let activeStageIndex = $state(0);
  let qIndexInStage = $state(0);
  let selectedSingle = $state('');
  let selectedMulti = $state([]);
  let typedAnswer = $state('');
  let feedback = $state(null); // { ok, text, correctText, nextAction }
  let checking = $state(false);

  // Editable summary state
  let frontierIndex = $state(0);
  let checkedStageIndices = $state({}); // { [stageIndex]: boolean }
  let applying = $state(false);

  const activeStage = $derived(
    assessment && assessment.stages ? assessment.stages[activeStageIndex] || null : null
  );
  const activeQuestion = $derived(
    activeStage && activeStage.questions ? activeStage.questions[qIndexInStage] || null : null
  );
  const estimatedRemainingProbes = $derived.by(() => {
    if (!assessment) return 0;
    const total = assessment.stages.length;
    const maxBudget = total <= 4 ? total : Math.min(6, Math.ceil(Math.log2(total)) + 2);
    return Math.max(0, maxBudget - outcomes.length);
  });

  const recommendedStartRef = $derived.by(() => {
    if (!assessment || !assessment.stages) return null;
    for (let i = 0; i < assessment.stages.length; i++) {
      const st = assessment.stages[i];
      if (!checkedStageIndices[st.stageIndex] && st.lessons && st.lessons.length > 0) {
        return st.lessons[0];
      }
    }
    return null;
  });

  async function loadAssessment() {
    phase = 'loading';
    errorMsg = '';
    try {
      const res = await buildPlacementAssessment({ courseId, udcCode });
      assessment = res;
      outcomes = [];
      activeStageIndex = res.initialStageIndex || 0;
      qIndexInStage = 0;
      resetQuestionInputs();
      phase = 'intro';
    } catch (err) {
      errorMsg = String(err || 'Could not build a placement test right now.');
      phase = 'error';
    }
  }

  function resetQuestionInputs() {
    selectedSingle = '';
    selectedMulti = [];
    typedAnswer = '';
    feedback = null;
  }

  async function handleLoadSuggestedDeck() {
    if (!assessment || !assessment.suggestedOpenDeckId || loadingDeck) return;
    loadingDeck = true;
    deckLoadMsg = '';
    try {
      const res = await installOpenCatalogDeck(assessment.suggestedOpenDeckId, assessment.udcCode || null);
      deckLoadMsg = res
        ? `Loaded ${res.importedCount} flashcards from "${res.deckTitle}"! Refreshing test…`
        : 'Loaded deck! Refreshing test…';
      await loadAssessment();
    } catch (err) {
      deckLoadMsg = `Could not load deck right now: ${err}. You can still use the Syllabus Readiness Check below!`;
    } finally {
      loadingDeck = false;
    }
  }

  function startTest() {
    if (!assessment || !assessment.stages.length) return;
    outcomes = [];
    activeStageIndex = assessment.initialStageIndex || 0;
    qIndexInStage = 0;
    resetQuestionInputs();
    phase = 'running';
  }

  function toggleMultiOption(opt) {
    if (feedback) return;
    if (selectedMulti.includes(opt)) {
      selectedMulti = selectedMulti.filter((o) => o !== opt);
    } else {
      selectedMulti = [...selectedMulti, opt];
    }
  }

  async function recordStageOutcome(status) {
    if (!assessment) return;
    const nextOutcomes = [
      ...outcomes.filter((o) => o.stageIndex !== activeStageIndex),
      { stageIndex: activeStageIndex, status }
    ];
    outcomes = nextOutcomes;
    const nextIdx = await nextPlacementStage(assessment.stages.length, nextOutcomes).catch(() => null);
    if (nextIdx === null || nextIdx === undefined) {
      const f = await computePlacementFrontier(assessment.stages.length, nextOutcomes).catch(() => 0);
      frontierIndex = f;
      const checked = {};
      for (const st of assessment.stages) {
        checked[st.stageIndex] = st.stageIndex < f;
      }
      checkedStageIndices = checked;
      phase = 'summary';
    } else {
      activeStageIndex = nextIdx;
      qIndexInStage = 0;
      resetQuestionInputs();
    }
  }

  async function handleSubmitObjective(skipUnknown = false) {
    if (!activeStage || !activeQuestion || checking) return;
    if (skipUnknown) {
      await recordStageOutcome('failed');
      return;
    }
    checking = true;
    try {
      let ok = false;
      const expected = activeQuestion.correctOptions || [];
      if (activeQuestion.kind === 'choice.single') {
        if (!selectedSingle) return;
        ok = expected.some((c) => c.trim().toLowerCase() === selectedSingle.trim().toLowerCase());
      } else if (activeQuestion.kind === 'choice.multi') {
        if (selectedMulti.length === 0) return;
        const expSet = new Set(expected.map((c) => c.trim().toLowerCase()));
        const gotSet = new Set(selectedMulti.map((c) => c.trim().toLowerCase()));
        ok = expSet.size === gotSet.size && [...expSet].every((x) => gotSet.has(x));
      } else if (activeQuestion.kind === 'type.answer') {
        if (!typedAnswer.trim()) return;
        const expStr = expected[0] || '';
        const grade = await gradeExpeditionTypedAnswer(typedAnswer, expStr, assessment?.udcCode || '').catch(() => null);
        ok = grade ? Boolean(grade.accepted) : typedAnswer.trim().toLowerCase() === expStr.trim().toLowerCase();
      }

      if (ok) {
        const hasMoreInStage = qIndexInStage + 1 < activeStage.questions.length;
        feedback = {
          ok: true,
          text: hasMoreInStage ? 'Nice! One more quick check in this unit.' : 'Solid mastery — moving ahead.',
          correctText: '',
          nextAction: hasMoreInStage ? 'next_q' : 'pass_stage'
        };
      } else {
        feedback = {
          ok: false,
          text: "No worries — we'll keep this unit on your path so you don't miss anything.",
          correctText: expected.join(', '),
          nextAction: 'fail_stage'
        };
      }
    } finally {
      checking = false;
    }
  }

  async function advanceAfterFeedback() {
    if (!feedback) return;
    const action = feedback.nextAction;
    if (action === 'next_q') {
      qIndexInStage += 1;
      resetQuestionInputs();
    } else if (action === 'pass_stage') {
      await recordStageOutcome('passed');
    } else {
      await recordStageOutcome('failed');
    }
  }

  async function handleConfirmApply(downloadMode = null) {
    if (!assessment || applying) return;
    applying = true;
    errorMsg = '';
    try {
      const placedOutLessons = [];
      const masteredConcepts = [];
      for (const st of assessment.stages) {
        if (checkedStageIndices[st.stageIndex]) {
          placedOutLessons.push(...st.lessons);
          if (st.conceptKey) masteredConcepts.push(st.conceptKey);
        }
      }
      const report = await applyPlacementResult(
        {
          udcCode: assessment.udcCode,
          unshelvedFrameworkId: assessment.unshelvedFrameworkId || null,
          placedOutLessons,
          masteredConcepts,
          recommendedStart: recommendedStartRef
        },
        downloadMode
      );
      onApplied(report, downloadMode);
    } catch (err) {
      errorMsg = String(err || 'Could not save placement results.');
    } finally {
      applying = false;
    }
  }

  onMount(loadAssessment);
</script>

<div class="pl-backdrop" role="dialog" aria-modal="true" aria-label="Optional Placement Test">
  <div class="pl-modal card">
    <div class="pl-head">
      <div>
        <div class="pl-kicker">Optional Placement Test · Adaptive Bracketing</div>
        <h3 style="margin:0.1rem 0 0;">{assessment ? assessment.title : 'Preparing placement test…'}</h3>
      </div>
      <button type="button" class="secondary small" onclick={onClose}>✕ Close</button>
    </div>

    {#if phase === 'loading'}
      <p class="muted" style="margin:1rem 0;">Scanning real quizzes, installed flashcards, and syllabus stages…</p>
    {:else if phase === 'error'}
      <div class="pl-err">{errorMsg}</div>
      <div class="pl-actions">
        <button type="button" class="secondary small" onclick={onClose}>Close</button>
      </div>
    {:else if phase === 'intro' && assessment}
      <p class="muted" style="margin:0.35rem 0 0.75rem;">{assessment.subtitle}</p>
      <div class="pl-stats">
        <span class="badge">{assessment.stages.length} units</span>
        <span class="badge">{assessment.totalLessons} lessons</span>
        <span class="badge ok">
          {assessment.objectiveQuestionCount > 0
            ? `${assessment.objectiveQuestionCount} real quiz/card item(s)`
            : 'Syllabus readiness checkpoints'}
        </span>
      </div>
      <p class="muted" style="font-size:0.86rem;margin:0.65rem 0;">
        Instead of testing every lesson, this jumps to the middle of the syllabus and brackets your exact starting point in a few quick checks. You can review and edit every unit before anything is marked complete.
      </p>

      {#if assessment.suggestedOpenDeckId && assessment.suggestedOpenDeckTitle}
        <div class="pl-deck-hint">
          <div>
            <strong style="font-size:0.88rem;">Want scored quiz questions instead of self-checks?</strong>
            <div class="muted" style="font-size:0.8rem;">
              Load the open human-authored <em>{assessment.suggestedOpenDeckTitle}</em> flashcards first.
            </div>
          </div>
          <button type="button" class="secondary small" disabled={loadingDeck} onclick={handleLoadSuggestedDeck}>
            {loadingDeck ? 'Loading…' : '⬇ Load Flashcards'}
          </button>
        </div>
      {/if}
      {#if deckLoadMsg}
        <p class="muted" style="font-size:0.82rem;margin:0.3rem 0;">{deckLoadMsg}</p>
      {/if}

      <div class="pl-actions">
        <button type="button" onclick={startTest}>🎯 Start Placement Test →</button>
        <button type="button" class="secondary" onclick={onClose}>Skip — Start from Lesson 1</button>
      </div>
    {:else if phase === 'running' && activeStage && activeQuestion}
      <div class="pl-progress-row">
        <span class="badge">Unit {activeStage.stageNumber} of {assessment.stages.length}: {activeStage.title}</span>
        <span class="muted" style="font-size:0.8rem;">
          {outcomes.length} checked · ~{estimatedRemainingProbes} left
        </span>
      </div>
      <div class="pl-bar">
        <div
          class="pl-bar-fill"
          style={`width:${Math.min(100, Math.max(10, Math.round((outcomes.length / Math.max(1, outcomes.length + estimatedRemainingProbes)) * 100)))}%`}
        ></div>
      </div>

      <div class="pl-question-box">
        <div class="muted" style="font-size:0.78rem;margin-bottom:0.35rem;">
          Source: {activeQuestion.sourceLabel}
          {#if activeQuestion.kind === 'choice.multi'} · Select all that apply{/if}
        </div>
        <h4 style="margin:0 0 0.7rem;font-size:1.05rem;">{activeQuestion.prompt}</h4>

        {#if activeQuestion.kind === 'self.assess'}
          {#if activeQuestion.checkpointTopics && activeQuestion.checkpointTopics.length > 0}
            <ul class="pl-topics">
              {#each activeQuestion.checkpointTopics as topic}
                <li>{topic}</li>
              {/each}
            </ul>
          {/if}
          {#if activeQuestion.explanation}
            <p class="muted" style="font-size:0.84rem;margin:0 0 0.8rem;">{activeQuestion.explanation}</p>
          {/if}
          <div class="pl-self-btns">
            <button type="button" onclick={() => recordStageOutcome('passed')}>
              ✓ Know this well — skip past
            </button>
            <button type="button" class="secondary" onclick={() => recordStageOutcome('rusty')}>
              ◐ Rusty — start me here
            </button>
            <button type="button" class="secondary" onclick={() => recordStageOutcome('failed')}>
              ○ New to me — start me earlier
            </button>
          </div>
        {:else if activeQuestion.kind === 'choice.single'}
          <div class="pl-options">
            {#each activeQuestion.options as opt}
              <button
                type="button"
                class="pl-opt"
                class:picked={selectedSingle === opt}
                disabled={Boolean(feedback)}
                onclick={() => (selectedSingle = opt)}
              >
                {opt}
              </button>
            {/each}
          </div>
        {:else if activeQuestion.kind === 'choice.multi'}
          <div class="pl-options">
            {#each activeQuestion.options as opt}
              {@const picked = selectedMulti.includes(opt)}
              <button
                type="button"
                class="pl-opt"
                class:picked
                disabled={Boolean(feedback)}
                onclick={() => toggleMultiOption(opt)}
              >
                <span style="margin-right:0.4rem;">{picked ? '☑' : '☐'}</span>{opt}
              </button>
            {/each}
          </div>
        {:else}
          <input
            type="text"
            class="pl-input"
            bind:value={typedAnswer}
            disabled={Boolean(feedback)}
            placeholder="Type your answer…"
            onkeydown={(e) => {
              if (e.key === 'Enter' && !feedback) handleSubmitObjective(false);
            }}
          />
        {/if}

        {#if feedback}
          <div class="pl-feedback" class:ok={feedback.ok} class:miss={!feedback.ok}>
            <strong>{feedback.ok ? '✓' : '○'} {feedback.text}</strong>
            {#if !feedback.ok && feedback.correctText}
              <div class="muted" style="font-size:0.84rem;margin-top:0.2rem;">
                Answer: {feedback.correctText}
              </div>
            {/if}
          </div>
        {/if}
      </div>

      {#if activeQuestion.kind !== 'self.assess'}
        <div class="pl-actions">
          {#if feedback}
            <button type="button" onclick={advanceAfterFeedback}>Continue →</button>
          {:else}
            <button
              type="button"
              disabled={checking || (activeQuestion.kind === 'choice.single' ? !selectedSingle : activeQuestion.kind === 'choice.multi' ? selectedMulti.length === 0 : !typedAnswer.trim())}
              onclick={() => handleSubmitObjective(false)}
            >
              Check Answer
            </button>
            <button type="button" class="secondary" onclick={() => handleSubmitObjective(true)}>
              I haven’t learned this yet →
            </button>
          {/if}
        </div>
      {/if}
    {:else if phase === 'summary' && assessment}
      <div class="pl-summary-hero">
        <div class="pl-kicker">Recommended Starting Point</div>
        {#if recommendedStartRef}
          <h4 style="margin:0.15rem 0 0;">{recommendedStartRef.lessonTitle}</h4>
          <div class="muted" style="font-size:0.84rem;">
            {recommendedStartRef.courseTitle} · Uncheck any earlier unit below if you still want to review it.
          </div>
        {:else}
          <h4 style="margin:0.15rem 0 0;">🎉 You placed out of all units in this scope!</h4>
          <div class="muted" style="font-size:0.84rem;">
            We can mark these lessons complete and unlock your next complementary course.
          </div>
        {/if}
      </div>

      <div class="pl-stage-list">
        {#each assessment.stages as st (st.id)}
          {@const isChecked = Boolean(checkedStageIndices[st.stageIndex])}
          <label class="pl-stage-row" class:is-frontier={recommendedStartRef && st.lessons.some((l) => l.lessonId === recommendedStartRef.lessonId && l.moduleId === recommendedStartRef.moduleId)}>
            <input
              type="checkbox"
              checked={isChecked}
              onchange={(e) => {
                checkedStageIndices = { ...checkedStageIndices, [st.stageIndex]: e.currentTarget.checked };
              }}
            />
            <span style="flex:1;">
              <strong>Unit {st.stageNumber}: {st.title}</strong>
              <span class="muted" style="display:block;font-size:0.78rem;">{st.lessons.length} lesson(s)</span>
            </span>
            <span class="badge" class:ok={isChecked}>
              {isChecked ? 'Skip (mark mastered)' : 'Study here'}
            </span>
          </label>
        {/each}
      </div>

      {#if errorMsg}
        <div class="pl-err">{errorMsg}</div>
      {/if}

      <div class="pl-actions">
        {#if assessment.unshelvedFrameworkId}
          <button type="button" disabled={applying} onclick={() => handleConfirmApply('one_ahead')}>
            {applying ? 'Applying…' : '✓ Apply & Start (1 Lesson Ahead)'}
          </button>
          <button type="button" class="secondary" disabled={applying} onclick={() => handleConfirmApply('full_course')}>
            ⬇ Apply &amp; Download Full Course
          </button>
        {:else}
          <button type="button" disabled={applying} onclick={() => handleConfirmApply(null)}>
            {applying
              ? 'Saving…'
              : recommendedStartRef
                ? '✓ Apply Placement & Jump to Lesson →'
                : '✓ Mark Material Complete'}
          </button>
        {/if}
        <button type="button" class="secondary" disabled={applying} onclick={startTest}>Retake</button>
      </div>
    {/if}
  </div>
</div>

<style>
  .pl-backdrop {
    position: fixed;
    inset: 0;
    z-index: 90;
    background: rgba(7, 6, 13, 0.78);
    backdrop-filter: blur(6px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
  }

  .pl-modal {
    width: min(680px, 100%);
    max-height: 90vh;
    overflow-y: auto;
    border: 1px solid var(--border-glow);
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .pl-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
  }

  .pl-kicker {
    font-size: 0.72rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--cyan);
    font-weight: 800;
  }

  .pl-stats,
  .pl-actions,
  .pl-self-btns {
    display: flex;
    gap: 0.45rem;
    flex-wrap: wrap;
    align-items: center;
  }

  .pl-progress-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .pl-bar {
    height: 6px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
    overflow: hidden;
  }

  .pl-bar-fill {
    height: 100%;
    background: var(--grad-bar, var(--cyan));
    transition: width 0.25s ease;
  }

  .pl-question-box {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.9rem;
    background: rgba(255, 255, 255, 0.025);
  }

  .pl-topics {
    margin: 0 0 0.7rem;
    padding-left: 1.2rem;
    font-size: 0.88rem;
  }

  .pl-options {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .pl-opt {
    text-align: left;
    justify-content: flex-start;
    background: rgba(255, 255, 255, 0.04);
    color: var(--text);
    border: 1px solid var(--border);
    padding: 0.55rem 0.75rem;
    border-radius: 8px;
    cursor: pointer;
  }

  .pl-opt.picked {
    border-color: var(--cyan);
    background: rgba(23, 232, 226, 0.14);
  }

  .pl-input {
    width: 100%;
    box-sizing: border-box;
  }

  .pl-feedback {
    margin-top: 0.7rem;
    padding: 0.6rem 0.75rem;
    border-radius: 8px;
    border: 1px solid var(--border);
  }

  .pl-feedback.ok {
    border-color: rgba(56, 232, 176, 0.55);
    background: rgba(56, 232, 176, 0.1);
  }

  .pl-feedback.miss {
    border-color: rgba(255, 209, 102, 0.5);
    background: rgba(255, 209, 102, 0.09);
  }

  .pl-deck-hint {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
    padding: 0.65rem 0.8rem;
    border-radius: 9px;
    border: 1px dashed var(--border-glow);
    background: rgba(23, 232, 226, 0.06);
  }

  .pl-summary-hero {
    padding: 0.75rem 0.85rem;
    border-radius: 10px;
    border-left: 4px solid var(--cyan);
    background: rgba(23, 232, 226, 0.08);
  }

  .pl-stage-list {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    max-height: 280px;
    overflow-y: auto;
  }

  .pl-stage-row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.45rem 0.65rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    cursor: pointer;
  }

  .pl-stage-row.is-frontier {
    border-color: var(--cyan);
    background: rgba(23, 232, 226, 0.08);
  }

  .pl-err {
    color: var(--err, #ff6b9d);
    font-size: 0.88rem;
  }
</style>
