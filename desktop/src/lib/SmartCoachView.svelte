<script>
  /**
   * SmartCoachView.svelte — Zero-LLM Classical ML Smart Coach (`0 MB` neural bloat).
   *
   * Surfaces four fast, explainable, 100% local insights over your archived library:
   *   1. Cross-Course "Aha! Micro-Refreshers" (walks `conceptEdges` -> timestamped `.vtt` clips)
   *   2. Zero-Typing Auto-Mined Teacher Video Cloze Drills (4 choices + "+ Save to Flashcards")
   *   3. Leech-Pair & Lookalike Contrast Cards (side-by-side disambiguation)
   *   4. Bayesian Knowledge Tracing (BKT) mastery bars + live Multi-Script N-Gram Tester
   */
  import { onMount } from 'svelte';
  import {
    addCustomFlashcard,
    dismissClozeDrill,
    getLlmBridgeStatus,
    getSmartCoachSnapshot,
    polishSmartCoachClozeWithLlm,
    testCharNgramMatch
  } from './api.js';

  let {
    onJumpToLesson = null,
    initialSnapshot = null,
    onSnapshotUpdated = () => {}
  } = $props();

  let loading = $state(false);
  let snapshot = $state({
    bktStates: [],
    refreshers: [],
    clozeDrills: [],
    leechPairs: [],
    goldilocks: [],
    fsrsProfile: null,
    modelSizeMb: 0
  });
  let loadError = $state('');

  $effect(() => {
    if (initialSnapshot && snapshot.goldilocks.length === 0 && snapshot.clozeDrills.length === 0 && !loading) {
      snapshot = initialSnapshot;
    }
  });

  // Cloze drill answer state: { [drillId]: chosenString }
  let clozePicks = $state({});
  let savedClozeIds = $state({});
  let saveNotice = $state('');
  let llmStatus = $state(null);
  let polishingCloze = $state(false);

  // Live Multi-Script N-Gram Tester
  let testerA = $state('Ich mochte zwei Brotchen');
  let testerB = $state('Ich möchte zwei Brötchen');
  let testerResult = $state(null);

  function fmtSec(sec) {
    const s = Math.max(0, Math.floor(sec || 0));
    const m = Math.floor(s / 60);
    const rem = s % 60;
    return `${m}:${String(rem).padStart(2, '0')}`;
  }

  function friendlyConcept(raw) {
    const s = String(raw || '');
    const parts = s.split(':');
    return (parts[parts.length - 1] || s).replace(/[-_]/g, ' ');
  }

  function statusBadgeLabel(status) {
    if (status === 'mastered') return 'Mastered';
    if (status === 'likely_slip') return 'Likely slip';
    if (status === 'needs_review') return 'Needs review';
    return 'Learning';
  }

  async function refreshCoach(forceRefresh = true) {
    loading = true;
    loadError = '';
    try {
      const next = await getSmartCoachSnapshot(forceRefresh);
      if (next) {
        snapshot = next;
        onSnapshotUpdated(next);
      }
    } catch (err) {
      loadError = String(err || 'Could not load Smart Coach data.');
    } finally {
      loading = false;
    }
  }

  async function saveClozeCard(drill) {
    saveNotice = '';
    try {
      await addCustomFlashcard(
        `Video Cloze — ${drill.courseTitle || drill.courseId}`,
        drill.promptWithBlank,
        drill.answer,
        `${drill.fullSentence} (${drill.lessonTitle} @ ${fmtSec(drill.startSec)})`
      );
      savedClozeIds = { ...savedClozeIds, [drill.id]: true };
      saveNotice = `Saved "${drill.answer}" cloze card to your flashcards!`;
    } catch (err) {
      saveNotice = `Could not save card: ${err}`;
    }
  }

  async function runTester() {
    testerResult = await testCharNgramMatch(testerA, testerB).catch(() => null);
  }

  async function skipCloze(drill) {
    await dismissClozeDrill(drill.id).catch(() => {});
    snapshot = {
      ...snapshot,
      clozeDrills: snapshot.clozeDrills.filter((d) => d.id !== drill.id)
    };
  }

  async function polishClozeWithLlm() {
    if (polishingCloze) return;
    polishingCloze = true;
    saveNotice = '';
    try {
      const kept = await polishSmartCoachClozeWithLlm();
      if (Array.isArray(kept)) {
        snapshot = { ...snapshot, clozeDrills: kept };
        saveNotice = `Polished cloze drills with local LLM (${kept.length} kept).`;
      }
    } catch (err) {
      saveNotice = `Could not polish cloze drills: ${err}`;
    } finally {
      polishingCloze = false;
    }
  }

  onMount(async () => {
    if (initialSnapshot) {
      snapshot = initialSnapshot;
      loading = false;
      getSmartCoachSnapshot(false)
        .then((next) => {
          if (next) {
            snapshot = next;
            onSnapshotUpdated(next);
          }
        })
        .catch(() => {});
    } else {
      await refreshCoach(false);
    }
    await runTester();
    llmStatus = await getLlmBridgeStatus().catch(() => null);
  });
</script>

<div class="coach-wrap">
  <div class="card coach-header">
    <div>
      <div class="coach-title-row">
        <h3>✨ Smart Coach</h3>
      </div>
      <p class="muted" style="margin:0.35rem 0 0;">
        Offline review suggestions, prerequisite bridges, and practice drills built from your library.
      </p>
    </div>
    <button type="button" class="secondary small" disabled={loading} onclick={() => refreshCoach(true)}>
      {loading ? 'Refreshing…' : '↻ Refresh'}
    </button>
  </div>

  {#if loadError}
    <div class="card coach-error">{loadError}</div>
  {/if}
  {#if saveNotice}
    <div class="card coach-notice">{saveNotice}</div>
  {/if}

  {#if loading}
    <div class="card muted">Computing BKT mastery, prerequisite bridges, teacher cloze drills, and leech pairs…</div>
  {:else}
    <!-- 1. Goldilocks Sweet-Spot Picks (Hero Row) -->
    <section class="card coach-section">
      <div class="section-head">
        <h4>🎯 Goldilocks Sweet-Spot Picks</h4>
        <span class="muted small-txt">{(snapshot.goldilocks && snapshot.goldilocks.length) || 0} pick(s) · 92–98% zone</span>
      </div>
      {#if !snapshot.goldilocks || snapshot.goldilocks.length === 0}
        <p class="muted">
          Archive courses or complete a lesson to surface next picks tuned to your known concepts.
        </p>
      {:else}
        <div class="coach-list">
          {#each snapshot.goldilocks as g}
            <div class="coach-item">
              <div class="item-top">
                <span class="badge ok">
                  {g.primaryModality === 'audio' ? '🎧' : g.primaryModality === 'video' ? '🎬' : g.primaryModality === 'pdf' ? '📄' : '📝'}
                  {g.familiarityPct}% familiar · {g.zone}
                </span>
                {#if onJumpToLesson}
                  <button
                    type="button"
                    class="small"
                    onclick={() =>
                      onJumpToLesson({
                        courseId: g.courseId,
                        moduleId: g.moduleId,
                        lessonId: g.lessonId,
                        startSec: null
                      })
                    }
                  >
                    {g.primaryModality === 'audio' ? 'Listen' : 'Open'}
                  </button>
                {/if}
              </div>
              <div style="font-weight:650;">{g.lessonTitle}</div>
              <div class="muted small-txt">{g.courseTitle} — {g.reason}</div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 2. Cross-Course Micro-Refreshers -->
    <section class="card coach-section">
      <div class="section-head">
        <h4>🧭 Cross-Course Micro-Refreshers</h4>
        <span class="muted small-txt">{snapshot.refreshers.length} bridge(s)</span>
      </div>
      {#if snapshot.refreshers.length === 0}
        <p class="muted">
          No prerequisite chains indexed yet. Run <strong>Library Insights → Refresh Analysis</strong> after archiving two or more lessons to unlock automatic prerequisite bridges.
        </p>
      {:else}
        <div class="coach-list">
          {#each snapshot.refreshers as ref}
            <div class="coach-item">
              <div class="item-top">
                <div class="chain-pills">
                  <span class="badge ok">{friendlyConcept(ref.prerequisiteConcept)}</span>
                  <span class="muted">→</span>
                  <span class="badge">{friendlyConcept(ref.targetConcept)}</span>
                  {#if ref.isDayOnePreview}
                    <span class="badge">Preview</span>
                  {/if}
                </div>
                {#if ref.courseId && ref.moduleId && ref.lessonId && onJumpToLesson}
                  <button
                    type="button"
                    class="small"
                    onclick={() =>
                      onJumpToLesson({
                        courseId: ref.courseId,
                        moduleId: ref.moduleId,
                        lessonId: ref.lessonId,
                        startSec: ref.startSec ?? 0
                      })
                    }
                  >
                    {ref.mediaKind === 'audio' ? '🎧 Listen' : '▶ Watch Clip'}{ref.startSec !== null ? ` @ ${fmtSec(ref.startSec)}` : ''}
                  </button>
                {/if}
              </div>
              <div class="item-reason muted">{ref.reason}</div>
              <div class="item-snippet">"{ref.snippet}"</div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- 3. Auto-Mined Teacher Cloze Drills (Collapsible Drawer) -->
    <details class="card coach-drawer" open={snapshot.clozeDrills.length > 0}>
      <summary class="drawer-summary">
        <span>🎬 Auto-Mined Teacher Cloze Drills</span>
        <span class="muted small-txt">{snapshot.clozeDrills.length} ready · context-gated</span>
      </summary>
      <div class="drawer-body">
      {#if llmStatus?.config?.enabled && llmStatus?.reachable && snapshot.clozeDrills.length > 0}
        <div style="display:flex;justify-content:flex-end;margin-bottom:0.55rem;">
          <button type="button" class="secondary small" disabled={polishingCloze} onclick={polishClozeWithLlm}>
            {polishingCloze ? '✨ Reviewing…' : '✨ Weed with Local LLM'}
          </button>
        </div>
      {/if}
      {#if snapshot.clozeDrills.length === 0}
        <p class="muted">
          Archive a video lesson with <code>.vtt</code> captions (or run background STT) to auto-mine real-teacher fill-in-the-blank drills here.
        </p>
      {:else}
        <div class="coach-list">
          {#each snapshot.clozeDrills as drill (drill.id)}
            {@const picked = clozePicks[drill.id]}
            <div class="coach-item">
              <div class="item-top">
                <span class="badge">{drill.courseTitle} · {drill.lessonTitle}</span>
                <div class="row-actions">
                  {#if onJumpToLesson}
                    <button
                      type="button"
                      class="secondary small"
                      onclick={() =>
                        onJumpToLesson({
                          courseId: drill.courseId,
                          moduleId: drill.moduleId,
                          lessonId: drill.lessonId,
                          startSec: drill.startSec
                        })
                      }
                    >
                      {drill.mediaKind === 'audio' ? '🎧' : '▶'} @ {fmtSec(drill.startSec)}
                    </button>
                  {/if}
                  <button
                    type="button"
                    class="secondary small"
                    disabled={Boolean(savedClozeIds[drill.id])}
                    onclick={() => saveClozeCard(drill)}
                  >
                    {savedClozeIds[drill.id] ? '✓ Saved' : '+ Save to Flashcards'}
                  </button>
                  <button
                    type="button"
                    class="secondary small"
                    title="Skip weak drill"
                    onclick={() => skipCloze(drill)}
                  >
                    ✕ Skip
                  </button>
                </div>
              </div>
              <div class="cloze-prompt">{drill.promptWithBlank}</div>
              <div class="choice-grid">
                {#each drill.choices as ch}
                  {@const isChosen = picked === ch}
                  {@const isCorrect = ch === drill.answer}
                  <button
                    type="button"
                    class="choice-btn secondary"
                    class:choice-right={picked && isCorrect}
                    class:choice-wrong={picked && isChosen && !isCorrect}
                    onclick={() => (clozePicks = { ...clozePicks, [drill.id]: ch })}
                  >
                    {ch}
                  </button>
                {/each}
              </div>
              {#if picked}
                <div class="item-reason" style="margin-top:0.45rem;">
                  {#if picked === drill.answer}
                    <span class="ok-txt">Spot on!</span>
                  {:else}
                    <span class="warn-txt">Answer: <strong>{drill.answer}</strong></span>
                  {/if}
                  <span class="muted"> — "{drill.fullSentence}"</span>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
      </div>
    </details>

    <!-- 4. Leech-Pair Contrast Cards (Collapsible Drawer) -->
    <details class="card coach-drawer">
      <summary class="drawer-summary">
        <span>🪞 Leech-Pair &amp; Lookalike Contrast Cards</span>
        <span class="muted small-txt">{snapshot.leechPairs.length} pair(s)</span>
      </summary>
      <div class="drawer-body">
      {#if snapshot.leechPairs.length === 0}
        <p class="muted">
          No confusable card pairs detected yet. As your deck grows, Anamnesis automatically highlights lookalike prompts side by side so they stop blurring together.
        </p>
      {:else}
        <div class="coach-list">
          {#each snapshot.leechPairs as pair}
            <div class="coach-item">
              <div class="item-top">
                <span class="badge" class:warn-badge={pair.isLeech}>
                  {pair.isLeech ? 'Leech Pair' : 'Lookalike'} · {pair.similarity}% similar
                </span>
                <span class="muted small-txt">{pair.reason}</span>
              </div>
              <div class="contrast-grid">
                <div class="contrast-card">
                  <div class="contrast-front">{pair.cardA.front}</div>
                  <div class="contrast-back">{pair.cardA.back}</div>
                  <div class="muted small-txt">
                    {pair.cardA.courseTitle} · {pair.cardA.lapses} lapse(s)
                  </div>
                </div>
                <div class="contrast-card">
                  <div class="contrast-front">{pair.cardB.front}</div>
                  <div class="contrast-back">{pair.cardB.back}</div>
                  <div class="muted small-txt">
                    {pair.cardB.courseTitle} · {pair.cardB.lapses} lapse(s)
                  </div>
                </div>
              </div>
            </div>
          {/each}
        </div>
      {/if}
      </div>
    </details>

    <!-- 5. Personal Forgetting Curve, BKT Mastery & Multi-Script Matcher (Collapsible Drawer) -->
    <details class="card coach-drawer">
      <summary class="drawer-summary">
        <span>📊 Mastery, Forgetting Curve &amp; Multi-Script Tester</span>
        <span class="muted small-txt">{snapshot.bktStates.length} tracked · diagnostics</span>
      </summary>
      <div class="drawer-body">
        {#if snapshot.fsrsProfile}
          <div class="coach-item" style="margin-bottom:0.85rem;">
            <div class="item-top">
              <strong>⏱ Personal Forgetting-Curve Profile</strong>
              <span class="badge" class:ok={snapshot.fsrsProfile.calibrated}>
                {snapshot.fsrsProfile.calibrated ? 'Calibrated' : 'Defaults'}
              </span>
            </div>
            <div class="contrast-grid" style="margin:0.45rem 0;">
              <div class="contrast-card">
                <div class="muted small-txt">Spacing Multiplier</div>
                <div style="font-size:1.35rem;font-weight:800;color:var(--cyan);">
                  {snapshot.fsrsProfile.stabilityMultiplier.toFixed(2)}×
                </div>
              </div>
              <div class="contrast-card">
                <div class="muted small-txt">Target Retention</div>
                <div style="font-size:1.35rem;font-weight:800;color:var(--cyan);">
                  {Math.round(snapshot.fsrsProfile.recommendedRetention * 100)}%
                </div>
              </div>
            </div>
            <p class="muted small-txt" style="margin:0;">{snapshot.fsrsProfile.summary}</p>
          </div>
        {/if}

        <div class="two-col">
      <section class="card coach-section">
        <div class="section-head">
          <h4>📊 BKT Mastery (Slips vs. Gaps)</h4>
          <span class="muted small-txt">{snapshot.bktStates.length} tracked</span>
        </div>
        {#if snapshot.bktStates.length === 0}
          <p class="muted">Review a few flashcards to see Bayesian mastery estimates and slip detection.</p>
        {:else}
          <div class="bkt-list">
            {#each snapshot.bktStates.slice(0, 12) as st}
              <div class="bkt-row">
                <div class="bkt-meta">
                  <span class="bkt-name" title={st.concept}>{st.concept}</span>
                  <span class="badge" class:ok={st.status === 'mastered'} class:warn-badge={st.status === 'needs_review'}>
                    {statusBadgeLabel(st.status)} · {Math.round(st.pKnown * 100)}%
                  </span>
                </div>
                <div class="bkt-bar-track">
                  <div
                    class="bkt-bar-fill"
                    class:fill-ok={st.status === 'mastered'}
                    class:fill-slip={st.status === 'likely_slip'}
                    class:fill-warn={st.status === 'needs_review'}
                    style={`width: ${Math.max(4, Math.round(st.pKnown * 100))}%`}
                  ></div>
                </div>
                <div class="muted small-txt">
                  {st.correctCount}/{st.attempts} right{#if st.slipCount > 0} · {st.slipCount} likely slip(s){/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <section class="card coach-section">
        <div class="section-head">
          <h4>🔤 Multi-Script N-Gram Matcher</h4>
          <span class="badge">Live Test</span>
        </div>
        <p class="muted small-txt" style="margin-top:0;">
          Try missing umlauts, Blender hotkey typos, Hangul Jamo, or spaceless Japanese/Chinese/Thai:
        </p>
        <div class="tester-fields">
          <input type="text" bind:value={testerA} oninput={runTester} placeholder="Typed utterance or query…" />
          <input type="text" bind:value={testerB} oninput={runTester} placeholder="Expected phrase or clip…" />
        </div>
        {#if testerResult}
          <div class="tester-out">
            <div class="tester-score">
              <strong>{testerResult.similarity}%</strong>
              <span class="muted">character n-gram match</span>
            </div>
            <div class="muted small-txt">Folded A: <code>{testerResult.foldedA}</code></div>
            <div class="muted small-txt">Folded B: <code>{testerResult.foldedB}</code></div>
          </div>
        {/if}
      </section>
        </div>
      </div>
    </details>
  {/if}
</div>

<style>
  .coach-wrap {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .coach-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .coach-title-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .coach-title-row h3 {
    margin: 0;
  }

  .coach-error {
    border-left: 4px solid var(--err);
    color: var(--err);
  }

  .coach-notice {
    border-left: 4px solid var(--cyan);
    color: var(--cyan);
  }

  .coach-section h4 {
    margin: 0;
  }

  .section-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-bottom: 0.75rem;
  }

  .coach-list {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .coach-item {
    padding: 0.85rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .item-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
    margin-bottom: 0.45rem;
  }

  .chain-pills,
  .row-actions {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    flex-wrap: wrap;
  }

  .item-reason {
    font-size: 0.84rem;
    margin-bottom: 0.3rem;
  }

  .item-snippet {
    font-style: italic;
    font-size: 0.94rem;
  }

  .cloze-prompt {
    font-size: 1.05rem;
    font-weight: 600;
    margin: 0.45rem 0 0.65rem;
  }

  .choice-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 0.45rem;
  }

  .choice-btn {
    text-align: center;
    font-size: 0.9rem;
    padding: 0.48rem 0.65rem;
  }

  .choice-right {
    border-color: var(--cyan) !important;
    background: rgba(23, 232, 226, 0.16) !important;
    color: var(--cyan) !important;
  }

  .choice-wrong {
    border-color: var(--err) !important;
    background: rgba(255, 107, 157, 0.16) !important;
    color: var(--err) !important;
  }

  .contrast-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 0.65rem;
  }

  .contrast-card {
    padding: 0.7rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--card-bg);
  }

  .contrast-front {
    font-weight: 700;
    font-size: 0.98rem;
  }

  .contrast-back {
    color: var(--cyan);
    font-size: 0.9rem;
    margin: 0.25rem 0;
  }

  .two-col {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: 1rem;
  }

  .bkt-list {
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }

  .bkt-row {
    display: flex;
    flex-direction: column;
    gap: 0.22rem;
  }

  .bkt-meta {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
  }

  .bkt-name {
    font-size: 0.85rem;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .bkt-bar-track {
    width: 100%;
    height: 7px;
    border-radius: 99px;
    background: var(--border);
    overflow: hidden;
  }

  .bkt-bar-fill {
    height: 100%;
    background: var(--purple);
    border-radius: 99px;
  }

  .fill-ok {
    background: var(--cyan);
  }

  .fill-slip {
    background: var(--warn);
  }

  .fill-warn {
    background: var(--err);
  }

  .tester-fields {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .tester-fields input {
    width: 100%;
    padding: 0.48rem 0.65rem;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font-family: inherit;
    font-size: 0.9rem;
  }

  .tester-out {
    margin-top: 0.65rem;
    padding: 0.65rem;
    border-radius: 8px;
    background: var(--bg);
    border: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  .tester-score {
    display: flex;
    align-items: baseline;
    gap: 0.45rem;
  }

  .tester-score strong {
    font-size: 1.35rem;
    color: var(--cyan);
  }

  .small-txt {
    font-size: 0.8rem;
  }

  .ok-txt {
    color: var(--cyan);
    font-weight: 700;
  }

  .warn-txt {
    color: var(--warn);
  }

  .warn-badge {
    border-color: rgba(255, 209, 102, 0.45);
    color: var(--warn);
  }

  .coach-drawer {
    padding: 0;
    overflow: hidden;
  }

  .drawer-summary {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding: 0.9rem 1.15rem;
    font-weight: 700;
    cursor: pointer;
    list-style: none;
  }

  .drawer-summary::-webkit-details-marker {
    display: none;
  }

  .drawer-summary:hover {
    background: rgba(23, 232, 226, 0.05);
  }

  .drawer-body {
    padding: 0 1.15rem 1.1rem;
    border-top: 1px solid var(--border);
    padding-top: 0.85rem;
  }
</style>
