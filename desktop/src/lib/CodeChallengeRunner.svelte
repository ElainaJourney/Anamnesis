<script>
  /**
   * CodeChallengeRunner.svelte — Interactive Offline Coding Workbench for Khan Academy CS, Web & SQL.
   *
   * Executes code inside a locked `<iframe sandbox="allow-scripts">` using
   * `challenge_sandbox.js` so learners get live ProcessingJS graphics, HTML/CSS previews,
   * JavaScript tests, and relational SQL query tables 100% offline.
   */
  import { onDestroy, onMount } from 'svelte';
  import { buildChallengeSandboxSrcdoc } from './challenge_sandbox.js';
  import { renderStudyRichText } from './markdown.js';
  import { recordEvent } from './api.js';

  let {
    challenge,
    courseId = '',
    lessonId = '',
    platform = 'khan-academy-outline',
    onCompleted = () => {}
  } = $props();

  let code = $state('');
  let sandboxHtml = $state('');
  let stepStatus = $state({});
  let logs = $state([]);
  let runtimeError = $state('');
  let attempts = $state(0);
  let hintsShown = $state(0);
  let showSolution = $state(false);
  let completionSaved = $state(false);
  let currentRunId = '';
  let loggedId = '';

  $effect(() => {
    const ch = challenge;
    code = (ch && ch.starterCode) || '';
    stepStatus = {};
    logs = [];
    runtimeError = '';
    attempts = 0;
    hintsShown = 0;
    showSolution = false;
    completionSaved = false;
    loggedId = '';
    if (ch) {
      runCode(false);
    }
  });

  function runCode(countAttempt = true) {
    if (!challenge) return;
    if (countAttempt) attempts += 1;
    currentRunId = `${challenge.id}-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    runtimeError = '';
    sandboxHtml = buildChallengeSandboxSrcdoc(challenge, code, currentRunId);
  }

  function handleSandboxMessage(ev) {
    const d = ev && ev.data;
    if (!d || d.source !== 'anamnesis-challenge' || d.runId !== currentRunId) return;
    logs = Array.isArray(d.logs) ? d.logs : [];
    runtimeError = d.runtimeError || '';
    const map = {};
    for (const r of d.stepResults || []) {
      map[r.id] = Boolean(r.passed);
    }
    stepStatus = map;

    const steps = (challenge && challenge.steps) || [];
    const passedAll = steps.length > 0 && steps.every((s) => map[s.id]);
    if (passedAll && attempts > 0 && challenge && loggedId !== challenge.id) {
      loggedId = challenge.id;
      recordEvent({
        id: '',
        timestamp: '',
        client: 'anamnesis-desktop',
        verb: 'completed',
        modality: 'interactive',
        target: {
          courseId,
          lessonId,
          itemId: challenge.id,
          platform,
          title: challenge.title
        },
        evaluations: (challenge.concepts || []).map((c) => ({
          concept: c,
          itemId: challenge.id,
          outcome: 'correct',
          fsrsRating: 3
        })),
        result: { score: 1, pointsEarned: steps.length, pointsPossible: steps.length, graded: true }
      })
        .then(() => {
          completionSaved = true;
          onCompleted();
        })
        .catch(() => {});
    }
  }

  function handleEditorKeydown(e) {
    if ((e.metaKey || e.ctrlKey) && e.key === 'Enter') {
      e.preventDefault();
      runCode(true);
      return;
    }
    if (e.key === 'Tab') {
      e.preventDefault();
      const el = e.currentTarget;
      const start = el.selectionStart;
      const end = el.selectionEnd;
      code = code.slice(0, start) + '  ' + code.slice(end);
      requestAnimationFrame(() => {
        el.selectionStart = el.selectionEnd = start + 2;
      });
    }
  }

  function resetCode() {
    code = (challenge && challenge.starterCode) || '';
    runCode(false);
  }

  function langLabel(lang) {
    if (lang === 'pjs_canvas') return 'ProcessingJS Canvas';
    if (lang === 'html_css') return 'HTML / CSS';
    if (lang === 'sql') return 'SQL';
    return 'JavaScript';
  }

  const allPassed = $derived(
    Boolean(challenge && challenge.steps?.length && challenge.steps.every((s) => stepStatus[s.id]))
  );

  onMount(() => {
    window.addEventListener('message', handleSandboxMessage);
  });
  onDestroy(() => {
    window.removeEventListener('message', handleSandboxMessage);
  });
</script>

{#if challenge}
  <div class="card challenge-card">
    <div class="ch-head">
      <div>
        <h3>💻 {challenge.title}</h3>
        <span class="badge">{langLabel(challenge.language)}</span>
        {#if allPassed}
          <span class="badge ok">✓ All Steps Passed{completionSaved ? ' · Saved' : ''}</span>
        {/if}
      </div>
      <div class="ch-actions">
        <button type="button" class="small" onclick={() => runCode(true)}>▶ Run &amp; Check</button>
        <button type="button" class="secondary small" onclick={resetCode}>↺ Reset</button>
        {#if challenge.hints?.length}
          <button
            type="button"
            class="secondary small"
            onclick={() => (hintsShown = Math.min(challenge.hints.length, hintsShown + 1))}
          >
            💡 Hint ({hintsShown}/{challenge.hints.length})
          </button>
        {/if}
        {#if attempts >= 1}
          <button
            type="button"
            class="secondary small"
            onclick={() => (showSolution = !showSolution)}
          >
            {showSolution ? 'Hide Solution' : 'Show Solution'}
          </button>
        {/if}
      </div>
    </div>

    <div class="ch-instructions">{@html renderStudyRichText(challenge.instructionsMd)}</div>

    {#if hintsShown > 0}
      <div class="ch-hints">
        {#each challenge.hints.slice(0, hintsShown) as hint, i}
          <div class="ch-hint-row"><strong>Hint {i + 1}:</strong> {@html renderStudyRichText(hint)}</div>
        {/each}
      </div>
    {/if}

    <div class="ch-steps">
      {#each challenge.steps || [] as st (st.id)}
        <div class="ch-step" class:passed={Boolean(stepStatus[st.id])}>
          <span>{stepStatus[st.id] ? '✓' : '○'}</span>
          <span>{st.description}</span>
        </div>
      {/each}
    </div>

    <div class="ch-grid">
      <div class="ch-editor-col">
        <label class="muted ch-label" for={`ch-ed-${challenge.id}`}>
          Code Editor <span class="muted">(Tab indents · Cmd/Ctrl+Enter runs)</span>
        </label>
        <textarea
          id={`ch-ed-${challenge.id}`}
          class="ch-editor"
          spellcheck="false"
          bind:value={code}
          onkeydown={handleEditorKeydown}
        ></textarea>
        {#if showSolution && challenge.solutionCode}
          <div class="ch-solution">
            <div class="ch-sol-head">
              <strong>Reference Solution</strong>
              <button
                type="button"
                class="secondary small"
                onclick={() => {
                  code = challenge.solutionCode;
                  runCode(true);
                }}
              >
                Load Into Editor
              </button>
            </div>
            <pre>{challenge.solutionCode}</pre>
          </div>
        {/if}
      </div>

      <div class="ch-preview-col">
        <div class="muted ch-label">Live Sandboxed Output (Offline)</div>
        <iframe
          class="ch-iframe"
          sandbox="allow-scripts"
          srcdoc={sandboxHtml}
          title={`Challenge Preview: ${challenge.title}`}
        ></iframe>
        {#if runtimeError}
          <div class="ch-error">⚠️ {runtimeError}</div>
        {/if}
        {#if logs.length > 0 && challenge.language !== 'javascript'}
          <pre class="ch-logs">{logs.join('\n')}</pre>
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .challenge-card {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    border: 1px solid rgba(23, 232, 226, 0.3);
  }
  .ch-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    flex-wrap: wrap;
  }
  .ch-head h3 {
    margin: 0 0 0.25rem 0;
  }
  .ch-actions {
    display: flex;
    gap: 0.4rem;
    flex-wrap: wrap;
  }
  .ch-instructions {
    font-size: 0.9rem;
    line-height: 1.5;
    white-space: pre-wrap;
  }
  .ch-hints {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.55rem 0.75rem;
    border-radius: 8px;
    background: rgba(23, 232, 226, 0.08);
    border: 1px solid rgba(23, 232, 226, 0.22);
    font-size: 0.85rem;
  }
  .ch-steps {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }
  .ch-step {
    display: flex;
    gap: 0.5rem;
    align-items: center;
    font-size: 0.85rem;
    padding: 0.32rem 0.55rem;
    border-radius: 6px;
    background: var(--hover);
  }
  .ch-step.passed {
    background: rgba(23, 232, 226, 0.14);
    color: #9ffcf8;
  }
  .ch-grid {
    display: grid;
    grid-template-columns: minmax(260px, 1fr) minmax(280px, 1fr);
    gap: 0.85rem;
  }
  @media (max-width: 860px) {
    .ch-grid {
      grid-template-columns: 1fr;
    }
  }
  .ch-label {
    display: block;
    font-size: 0.8rem;
    margin-bottom: 0.3rem;
  }
  .ch-editor {
    width: 100%;
    min-height: 320px;
    box-sizing: border-box;
    padding: 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: #0d0a1a;
    color: #eef4ff;
    font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
    font-size: 0.85rem;
    line-height: 1.48;
    resize: vertical;
  }
  .ch-iframe {
    width: 100%;
    height: 430px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: #100d20;
  }
  .ch-error {
    margin-top: 0.4rem;
    padding: 0.45rem 0.6rem;
    border-radius: 6px;
    background: rgba(244, 46, 177, 0.14);
    border: 1px solid rgba(244, 46, 177, 0.38);
    font-size: 0.83rem;
  }
  .ch-logs {
    margin: 0.4rem 0 0 0;
    padding: 0.5rem 0.65rem;
    border-radius: 6px;
    background: #0d0a1a;
    color: #b7f5d8;
    font-size: 0.8rem;
    overflow-x: auto;
  }
  .ch-solution {
    margin-top: 0.55rem;
    padding: 0.55rem 0.65rem;
    border-radius: 8px;
    background: var(--hover);
    border: 1px solid var(--border);
  }
  .ch-sol-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 0.35rem;
    font-size: 0.83rem;
  }
  .ch-solution pre {
    margin: 0;
    font-size: 0.78rem;
    overflow-x: auto;
    white-space: pre-wrap;
  }
</style>
