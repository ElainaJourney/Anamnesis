<script>
  /**
   * AdaptiveJourneyView.svelte — Unified Adaptive Loci Learning Path.
   *
   * Weaves every shelved course (video, audio, PDF/reading), mapped book page range,
   * weak-concept micro-refresher, and human-authored Loci Story Arc / Story Beat into
   * one seamless, live-adapting path while keeping classic course mode one click away.
   */
  import { onMount } from 'svelte';
  import {
    cancelCourseDownload,
    getAdaptiveLearningPath,
    getComplementaryCourseSuggestions,
    getCourseDownloadProgress,
    installCurriculumOutline,
    startFullCourseDownload
  } from './api.js';

  let {
    activeWingCode = '',
    onOpenLesson = null,
    onSwitchToClassic = null,
    onCourseShelved = null,
    onOpenPlacement = null
  } = $props();

  let loading = $state(true);
  let suggestions = $state([]);
  let shelvingId = $state('');
  let shelvedIds = $state({});
  let shelfMsg = $state('');
  let courseDownloadsById = $state({});

  async function refreshDownloads() {
    const list = await getCourseDownloadProgress(null).catch(() => []);
    const map = {};
    if (Array.isArray(list)) {
      for (const p of list) map[p.courseId] = p;
    }
    courseDownloadsById = map;
  }

  $effect(() => {
    const anyRunning = Object.values(courseDownloadsById).some((p) => p && p.state === 'running');
    if (!anyRunning) return;
    const timer = setInterval(() => {
      refreshDownloads();
    }, 1500);
    return () => clearInterval(timer);
  });
  let journey = $state({
    activeUdcWing: null,
    storyArcCount: 0,
    totalSteps: 0,
    completedSteps: 0,
    deduplicatedAngles: 0,
    nextStep: null,
    chapters: []
  });
  let expandedAngles = $state({});

  function modalityIcon(mod, kind) {
    if (kind === 'refresher') return '✨';
    if (kind === 'story_beat') return '🧭';
    if (kind === 'book_excerpt' || mod === 'book') return '📖';
    if (mod === 'audio') return '🎧';
    if (mod === 'video') return '🎬';
    if (mod === 'pdf') return '📄';
    return '📝';
  }

  function modalityLabel(mod, kind) {
    if (kind === 'refresher') return 'Refresher';
    if (kind === 'story_beat') return 'Loci Beat';
    if (kind === 'book_excerpt' || mod === 'book') return 'Book Excerpt';
    if (mod === 'audio') return 'Audio';
    if (mod === 'video') return 'Video';
    if (mod === 'pdf') return 'PDF';
    return 'Reading';
  }

  function toggleAngles(stepId) {
    expandedAngles = { ...expandedAngles, [stepId]: !expandedAngles[stepId] };
  }

  function launchStep(step) {
    if (!step || !step.courseId || !onOpenLesson) return;
    onOpenLesson(step.courseId, step.moduleId || null, step.lessonId || null, step.startSec ?? null);
  }

  async function refreshJourney() {
    loading = true;
    try {
      const [path, sugs] = await Promise.all([
        getAdaptiveLearningPath(activeWingCode || null),
        getComplementaryCourseSuggestions({ udcCode: activeWingCode || null, limit: 3 }).catch(() => [])
      ]);
      journey = path;
      suggestions = Array.isArray(sugs) ? sugs : [];
    } finally {
      loading = false;
    }
  }

  async function handleShelve(sug, mode = 'one_ahead') {
    if (!sug || shelvingId) return;
    shelvingId = sug.frameworkId;
    shelfMsg = '';
    try {
      const manifest = await installCurriculumOutline(sug.frameworkId, null, mode);
      if (manifest) {
        shelvedIds = { ...shelvedIds, [sug.frameworkId]: manifest.id };
        shelfMsg =
          mode === 'full_course'
            ? `Added "${manifest.title}" and started downloading all ${sug.topicCount} lessons offline.`
            : `Added "${manifest.title}" in 1-Lesson-Ahead mode — Lesson 1 is downloading offline.`;
        if (mode === 'full_course') await refreshDownloads();
        if (onCourseShelved) onCourseShelved(manifest);
        await refreshJourney();
      }
    } catch (err) {
      shelfMsg = `Could not add "${sug.title}": ${err}`;
    } finally {
      shelvingId = '';
    }
  }

  async function handleStartFull(courseId) {
    await startFullCourseDownload(courseId).catch((e) => (shelfMsg = String(e)));
    await refreshDownloads();
  }

  async function handleCancelFull(courseId) {
    await cancelCourseDownload(courseId).catch(() => {});
    await refreshDownloads();
  }

  $effect(() => {
    activeWingCode;
    refreshJourney();
  });

  onMount(refreshJourney);

  const progressPct = $derived(
    journey.totalSteps > 0 ? Math.round((journey.completedSteps / journey.totalSteps) * 100) : 0
  );
</script>

<div class="journey-wrap">
  <div class="card journey-header">
    <div>
      <div class="title-row">
        <h3>✨ Adaptive Loci Journey</h3>
        <span class="badge ok">{progressPct}% complete</span>
        {#if journey.deduplicatedAngles > 0}
          <span class="badge">{journey.deduplicatedAngles} overlap(s) merged</span>
        {/if}
        {#if journey.storyArcCount > 0}
          <span class="badge">{journey.storyArcCount} Story Arc(s)</span>
        {/if}
      </div>
      <p class="muted" style="margin:0.35rem 0 0;">
        Automatically weaves your courses, videos, audio lessons, book excerpts, and human-authored <em>Loci</em> Story Arcs into one cohesive path — adapting whenever you finish a step or add new content.
      </p>
    </div>
    <div class="head-actions">
      {#if onOpenPlacement}
        <button type="button" class="secondary small" onclick={() => onOpenPlacement(activeWingCode || null)}>
          🎯 Placement Test
        </button>
      {/if}
      {#if onSwitchToClassic}
        <button type="button" class="secondary small" onclick={onSwitchToClassic}>
          ☰ Prefer Classic Courses?
        </button>
      {/if}
      <button type="button" class="secondary small" disabled={loading} onclick={refreshJourney}>
        {loading ? 'Weaving…' : '↻ Re-weave'}
      </button>
    </div>
  </div>

  {#if loading}
    <div class="card muted">Weaving your courses, audio, books, and Loci story arcs…</div>
  {:else if journey.chapters.length === 0}
    <div class="card">
      <h4>Nothing woven for this wing yet</h4>
      <p class="muted">
        Archive courses or switch UDC wings above to weave a learning path. (Religions under UDC <code>2</code> only appear when you explicitly select wing <code>2</code>.)
      </p>
    </div>
  {:else}
    {#if journey.nextStep}
      {@const ns = journey.nextStep}
      <div class="card next-hero">
        <div>
          <div class="kicker">Recommended Next Step</div>
          <h4 class="hero-title">{modalityIcon(ns.modality, ns.stepKind)} {ns.title}</h4>
          <div class="muted small-txt">{ns.subtitle} · {ns.reason}</div>
        </div>
        {#if ns.courseId && onOpenLesson}
          <button type="button" onclick={() => launchStep(ns)}>
            {ns.modality === 'audio' ? '🎧 Listen Now →' : ns.modality === 'book' ? '📖 Open Reading →' : '▶ Continue →'}
          </button>
        {/if}
      </div>
    {/if}

    {#each journey.chapters as ch (ch.id)}
      <section class="card chapter-card">
        <div class="chapter-head">
          <div>
            <h4>{ch.title}</h4>
            <div class="chapter-meta">
              {#if ch.sourceKind === 'story_arc'}
                <span class="badge ok">Authored Story Arc</span>
              {:else}
                <span class="badge">Auto-Woven UDC</span>
              {/if}
              {#if ch.locationId}
                <span class="badge">📍 {ch.locationId}</span>
              {/if}
              {#if ch.level}
                <span class="badge">{ch.level}</span>
              {/if}
            </div>
          </div>
          <span class="muted small-txt">{ch.steps.length} step(s)</span>
        </div>
        {#if ch.narrativeNote}
          <p class="narrative-note muted">{ch.narrativeNote}</p>
        {/if}

        <div class="steps-list">
          {#each ch.steps as step (step.id)}
            <div
              class="step-row"
              class:step-done={step.status === 'completed'}
              class:step-next={step.status === 'next_up'}
            >
              <div class="step-main">
                <div class="step-title-line">
                  <span class="status-dot">
                    {step.status === 'completed' ? '✓' : step.status === 'next_up' ? '●' : '○'}
                  </span>
                  <span class="step-title">{modalityIcon(step.modality, step.stepKind)} {step.title}</span>
                  <span class="badge">{modalityLabel(step.modality, step.stepKind)}</span>
                </div>
                <div class="muted small-txt" style="margin-left:1.5rem;">
                  {step.subtitle} · {step.reason}
                </div>
                {#if step.alternateAngles && step.alternateAngles.length > 0}
                  <div class="angles-wrap">
                    <button
                      type="button"
                      class="angles-toggle"
                      onclick={() => toggleAngles(step.id)}
                    >
                      {expandedAngles[step.id] ? '▾' : '▸'} {step.alternateAngles.length} alternate teacher angle(s)
                    </button>
                    {#if expandedAngles[step.id]}
                      <div class="angles-list">
                        {#each step.alternateAngles as alt}
                          <div class="angle-item">
                            <span>
                              {modalityIcon(alt.primaryModality, 'lesson')} <strong>{alt.courseTitle}</strong>: {alt.lessonTitle}
                              <span class="muted">({alt.overlapScore}% overlap)</span>
                            </span>
                            {#if onOpenLesson}
                              <button
                                type="button"
                                class="secondary small"
                                onclick={() => onOpenLesson(alt.courseId, alt.moduleId, alt.lessonId, null)}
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
              </div>
              {#if step.courseId && onOpenLesson}
                <button
                  type="button"
                  class={step.status === 'next_up' ? 'small' : 'secondary small'}
                  onclick={() => launchStep(step)}
                >
                  {step.modality === 'audio' ? 'Listen' : step.modality === 'book' ? 'Read' : 'Open'}
                </button>
              {/if}
            </div>
          {/each}
        </div>
      </section>
    {/each}
  {/if}

  {#if suggestions.length > 0}
    <section class="card chapter-card">
      <div class="chapter-head">
        <div>
          <h4>🧭 Branch Off or Fill Gaps (1-Click Add to Shelf)</h4>
          <div class="muted small-txt">0 MB upfront — download lessons individually whenever you’re ready.</div>
        </div>
      </div>
      {#if shelfMsg}
        <p class="muted small-txt" style="margin:0.35rem 0;">{shelfMsg}</p>
      {/if}
      <div style="display:grid;grid-template-columns:repeat(auto-fit,minmax(230px,1fr));gap:0.7rem;margin-top:0.55rem;">
        {#each suggestions as sug (sug.frameworkId)}
          {@const addedId = shelvedIds[sug.frameworkId]}
          <div style="border:1px solid var(--border);border-radius:10px;padding:0.7rem;display:flex;flex-direction:column;gap:0.3rem;background:rgba(255,255,255,0.02);">
            <div style="display:flex;gap:0.35rem;flex-wrap:wrap;align-items:center;">
              <span class="badge" class:ok={sug.reasonKind === 'struggle_support' || sug.reasonKind === 'course_ending'}>{sug.reasonBadge}</span>
              <span class="badge">{sug.udcCode}</span>
            </div>
            <strong style="font-size:0.92rem;">{sug.title}</strong>
            <p class="muted small-txt" style="margin:0;flex:1;">{sug.reason}</p>
            <div style="margin-top:0.2rem;display:flex;flex-direction:column;gap:0.3rem;">
              {#if courseDownloadsById[sug.frameworkId]?.state === 'running'}
                {@const dl = courseDownloadsById[sug.frameworkId]}
                <div style="display:flex;justify-content:space-between;align-items:center;gap:0.35rem;">
                  <span class="muted small-txt">Downloading {dl.completedLessons}/{dl.totalLessons}…</span>
                  <button type="button" class="secondary small" onclick={() => handleCancelFull(dl.courseId)}>✕ Stop</button>
                </div>
                <div style="height:5px;border-radius:999px;background:rgba(255,255,255,0.12);overflow:hidden;">
                  <div style={`height:100%;background:var(--cyan,#17e8e2);width:${dl.totalLessons > 0 ? Math.round((dl.completedLessons / dl.totalLessons) * 100) : 0}%`}></div>
                </div>
              {:else if addedId && onOpenLesson}
                <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                  <button type="button" class="secondary small" onclick={() => onOpenLesson(addedId, null, null, null)}>
                    ✓ On Shelf — Open →
                  </button>
                  {#if courseDownloadsById[addedId]?.state !== 'completed'}
                    <button type="button" class="secondary small" onclick={() => handleStartFull(addedId)}>
                      ⬇ Full Course
                    </button>
                  {/if}
                </div>
              {:else}
                <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                  <button
                    type="button"
                    class="small"
                    disabled={shelvingId === sug.frameworkId}
                    onclick={() => handleShelve(sug, 'one_ahead')}
                  >
                    {shelvingId === sug.frameworkId ? 'Adding…' : '+ 1 Lesson Ahead'}
                  </button>
                  <button
                    type="button"
                    class="secondary small"
                    disabled={shelvingId === sug.frameworkId}
                    onclick={() => handleShelve(sug, 'full_course')}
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
</div>

<style>
  .journey-wrap {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .journey-header {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 1rem;
    flex-wrap: wrap;
  }

  .title-row,
  .head-actions,
  .chapter-meta {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .title-row h3,
  .chapter-head h4,
  .hero-title {
    margin: 0;
  }

  .next-hero {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    flex-wrap: wrap;
    border-left: 4px solid var(--cyan);
    background: rgba(23, 232, 226, 0.08);
  }

  .kicker {
    font-size: 0.74rem;
    text-transform: uppercase;
    letter-spacing: 0.08em;
    color: var(--cyan);
    font-weight: 800;
    margin-bottom: 0.25rem;
  }

  .chapter-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    flex-wrap: wrap;
    margin-bottom: 0.55rem;
  }

  .chapter-meta {
    margin-top: 0.3rem;
  }

  .narrative-note {
    margin: 0 0 0.7rem;
    font-size: 0.88rem;
    font-style: italic;
  }

  .steps-list {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .step-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding: 0.65rem 0.8rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .step-next {
    border-color: var(--cyan);
    background: rgba(23, 232, 226, 0.06);
  }

  .step-done {
    opacity: 0.78;
  }

  .step-main {
    flex: 1;
    min-width: 0;
  }

  .step-title-line {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    flex-wrap: wrap;
  }

  .status-dot {
    font-weight: 800;
    color: var(--cyan);
    width: 1rem;
    display: inline-block;
    text-align: center;
  }

  .step-title {
    font-weight: 650;
  }

  .angles-wrap {
    margin-left: 1.5rem;
    margin-top: 0.35rem;
  }

  .angles-toggle {
    background: transparent;
    border: none;
    padding: 0;
    color: var(--cyan);
    font-size: 0.8rem;
    font-weight: 600;
    cursor: pointer;
  }

  .angles-list {
    margin-top: 0.35rem;
    padding-left: 0.75rem;
    border-left: 2px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
  }

  .angle-item {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.83rem;
  }

  .small-txt {
    font-size: 0.8rem;
  }
</style>
