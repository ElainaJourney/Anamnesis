<script>
  /**
   * LibraryInsightsView.svelte — Interactive Tier 1 / Tier 2 Library Analysis Inspector,
   * Teacher-First Clip Search & On-Demand ONNX Runtime Status Panel.
   *
   * Reads `state/library-analysis.json` (100% offline, deterministic, zero cloud)
   * and lets learners search timestamped video clips, explore course series,
   * 3-vote level signals, cross-course lesson matches, prerequisite chains,
   * workbook page guides, and manage `org.anamnesis.runtime.onnx`.
   */
  import { onDestroy, onMount } from 'svelte';
  import {
    addCustomConceptEdge,
    fetchOnnxRuntimeCore,
    getLibraryAnalysis,
    getLlmBridgeStatus,
    getLlmDownloadProgress,
    getOnnxRuntimeStatus,
    installAndRunTier2Embeddings,
    installLocalLlmPreset,
    reviewLibraryConceptEdge,
    runTier3LibraryPass,
    saveLlmBridgeSettings,
    searchTeacherClips,
    stopLocalLlmSidecar
  } from './api.js';

  let {
    analysis = null,
    refreshing = false,
    error = '',
    onRefreshAnalysis = () => {},
    onAnalysisUpdated = (_updated) => {},
    onOpenLesson = (_courseId, _moduleId, _lessonId, _jumpToSec = null) => {}
  } = $props();

  let overlapFilter = $state('');
  let clipQuery = $state('');
  let clipHits = $state([]);
  let searchingClips = $state(false);
  let onnxStatus = $state(null);
  let llmStatus = $state(null);
  let llmPreset = $state('auto');
  let llmProviderMode = $state('auto');
  let llmAllowComputeBorrow = $state(true);
  let installingLlm = $state(false);
  let runningTier3 = $state(false);
  let tier3Notice = $state('');
  let llmProgress = $state(null);
  let llmErr = $state('');
  let llmPollTimer = null;
  let fetchingOnnx = $state(false);
  let runningTier2 = $state(false);
  let tier2Notice = $state('');
  let onnxErr = $state('');
  let edgeBusyKey = $state('');
  let edgeErr = $state('');
  let newEdgeFrom = $state('');
  let newEdgeTo = $state('');
  let newEdgeNote = $state('');
  let addingEdge = $state(false);

  const hasTier2Active = $derived(
    Boolean(
      (onnxStatus && onnxStatus.cachedEmbeddingsCount > 0) ||
        (analysis && (analysis.lessonOverlaps || []).some((o) => o.origin === 'tier2'))
    )
  );

  const hasTier3Active = $derived(
    Boolean(
      analysis &&
        ((analysis.courses || []).some((c) => c.origin === 'tier3' || c.origin === 'user') ||
          (analysis.lessonOverlaps || []).some((o) => o.origin === 'tier3' || o.origin === 'user') ||
          (analysis.conceptEdges || []).some((e) => e.origin === 'tier3' || e.origin === 'user'))
    )
  );

  const canRunTier3 = $derived(
    Boolean(
      llmStatus &&
        ((llmStatus.sidecarInstalled && (llmStatus.installedGgufs || []).length > 0) ||
          llmStatus.reachable)
    )
  );

  onMount(async () => {
    const [o, l] = await Promise.all([
      getOnnxRuntimeStatus().catch(() => null),
      getLlmBridgeStatus().catch(() => null)
    ]);
    onnxStatus = o;
    if (l) {
      llmStatus = l;
      llmPreset = l.config?.selectedPreset || 'auto';
      llmProviderMode = l.config?.providerMode || 'auto';
      llmAllowComputeBorrow = l.config?.allowPairedComputeBorrow ?? true;
      if (l.downloadProgress?.active) {
        llmProgress = l.downloadProgress;
        startLlmPoll();
      }
    }
  });

  onDestroy(() => {
    if (llmPollTimer) clearInterval(llmPollTimer);
  });

  function startLlmPoll() {
    if (llmPollTimer) return;
    llmPollTimer = setInterval(async () => {
      const p = await getLlmDownloadProgress().catch(() => null);
      llmProgress = p;
      if (!p || !p.active) {
        clearInterval(llmPollTimer);
        llmPollTimer = null;
        llmStatus = await getLlmBridgeStatus().catch(() => llmStatus);
      }
    }, 500);
  }

  async function handleInstallLlm() {
    installingLlm = true;
    llmErr = '';
    startLlmPoll();
    try {
      llmStatus = await installLocalLlmPreset(llmPreset || 'auto');
    } catch (err) {
      llmErr = String(err || 'Could not install local Tier 3 sidecar.');
    } finally {
      installingLlm = false;
      if (llmPollTimer) {
        clearInterval(llmPollTimer);
        llmPollTimer = null;
      }
      llmProgress = null;
    }
  }

  async function handleSleepLlm() {
    llmStatus = (await stopLocalLlmSidecar().catch(() => null)) || llmStatus;
  }

  async function handleToggleLlmEnabled() {
    if (!llmStatus?.config) return;
    llmErr = '';
    try {
      llmStatus = await saveLlmBridgeSettings({
        enabled: !llmStatus.config.enabled,
        endpointUrl: llmStatus.config.endpointUrl,
        model: llmStatus.config.model,
        providerMode: llmStatus.config.providerMode,
        selectedPreset: llmStatus.config.selectedPreset,
        idleUnloadSecs: llmStatus.config.idleUnloadSecs
      });
    } catch (err) {
      llmErr = String(err || 'Could not update local assistant settings.');
    }
  }

  async function handleRunTier3Pass() {
    runningTier3 = true;
    llmErr = '';
    tier3Notice = '';
    try {
      const rep = await runTier3LibraryPass();
      llmStatus = await getLlmBridgeStatus().catch(() => llmStatus);
      const refreshed = await getLibraryAnalysis().catch(() => null);
      if (refreshed) {
        onAnalysisUpdated(refreshed);
      }
      if (rep) {
        tier3Notice = `Reviewed ${rep.pairsReviewed} lesson pair(s) · Upgraded ${rep.overlapsUpgraded} connection(s) · Filtered ${rep.noisyOverlapsSuppressed} noisy match(es) · Proposed ${rep.proposedEdgesAdded} prerequisite link(s) · Refined ${rep.coursesLeveled} course level(s).`;
      }
    } catch (err) {
      llmErr = String(err || 'Could not run Tier 3 structure pass.');
    } finally {
      runningTier3 = false;
    }
  }

  async function handleReviewEdge(edge, action, forceOverrideNative = false) {
    const key = `${edge.from}=>${edge.to}`;
    edgeBusyKey = key;
    edgeErr = '';
    try {
      const updated = await reviewLibraryConceptEdge({
        from: edge.from,
        to: edge.to,
        action,
        forceOverrideNative
      });
      if (updated) onAnalysisUpdated(updated);
    } catch (err) {
      const msg = String(err || '');
      if (msg.includes('NATIVE_WARNING:') && !forceOverrideNative) {
        const cleanMsg = msg.replace(/^.*NATIVE_WARNING:\s*/, '');
        if (window.confirm(cleanMsg)) {
          await handleReviewEdge(edge, action, true);
          return;
        }
      } else {
        edgeErr = msg || 'Could not update concept edge.';
      }
    } finally {
      edgeBusyKey = '';
    }
  }

  async function handleAddEdge(event, forceOverrideNative = false) {
    if (event) event.preventDefault();
    const from = newEdgeFrom.trim();
    const to = newEdgeTo.trim();
    if (!from || !to) return;
    addingEdge = true;
    edgeErr = '';
    try {
      const updated = await addCustomConceptEdge({
        from,
        to,
        kind: 'prerequisite',
        evidence: newEdgeNote.trim(),
        forceOverrideNative
      });
      if (updated) onAnalysisUpdated(updated);
      newEdgeFrom = '';
      newEdgeTo = '';
      newEdgeNote = '';
    } catch (err) {
      const msg = String(err || '');
      if (msg.includes('NATIVE_WARNING:') && !forceOverrideNative) {
        const cleanMsg = msg.replace(/^.*NATIVE_WARNING:\s*/, '');
        if (window.confirm(cleanMsg)) {
          await handleAddEdge(null, true);
          return;
        }
      } else {
        edgeErr = msg || 'Could not add prerequisite link.';
      }
    } finally {
      addingEdge = false;
    }
  }

  async function handleSearchClips(event) {
    if (event) event.preventDefault();
    const q = clipQuery.trim();
    if (!q) {
      clipHits = [];
      return;
    }
    searchingClips = true;
    try {
      clipHits = (await searchTeacherClips(q, 16)) || [];
    } catch (_) {
      clipHits = [];
    } finally {
      searchingClips = false;
    }
  }

  async function handleFetchOnnx() {
    fetchingOnnx = true;
    onnxErr = '';
    try {
      onnxStatus = await fetchOnnxRuntimeCore();
    } catch (err) {
      onnxErr = String(err || 'Could not download ONNX Runtime.');
    } finally {
      fetchingOnnx = false;
    }
  }

  async function handleRunTier2Embeddings() {
    runningTier2 = true;
    onnxErr = '';
    tier2Notice = '';
    try {
      const rep = await installAndRunTier2Embeddings();
      onnxStatus = await getOnnxRuntimeStatus().catch(() => onnxStatus);
      if (rep) {
        tier2Notice = `Embedded ${rep.newlyEmbedded} new item(s) · ${rep.totalCachedVectors} cached vectors · ${rep.upgradedLessonOverlaps} cross-course lesson matches upgraded.`;
      }
      const updated = await getLibraryAnalysis().catch(() => null);
      if (updated) {
        onAnalysisUpdated(updated);
      } else {
        await onRefreshAnalysis();
      }
    } catch (err) {
      onnxErr = String(err || 'Could not run Tier 2 semantic embeddings.');
    } finally {
      runningTier2 = false;
    }
  }

  function formatSec(sec) {
    const s = Math.max(0, Math.floor(Number(sec || 0)));
    const m = Math.floor(s / 60);
    const r = s % 60;
    return `${String(m).padStart(2, '0')}:${String(r).padStart(2, '0')}`;
  }

  const filteredOverlaps = $derived.by(() => {
    const list = (analysis && analysis.lessonOverlaps) || [];
    const q = overlapFilter.trim().toLowerCase();
    if (!q) return list.slice(0, 40);
    return list
      .filter((o) => {
        const hay = [
          o.courseATitle,
          o.lessonATitle,
          o.courseBTitle,
          o.lessonBTitle,
          ...(o.reasons || []).map((r) => r.detail)
        ]
          .join(' ')
          .toLowerCase();
        return hay.includes(q);
      })
      .slice(0, 40);
  });

  function formatRanges(ranges) {
    if (!ranges || ranges.length === 0) return '';
    return ranges
      .map((r) => (r.start === r.end ? `p. ${r.start}` : `pp. ${r.start}–${r.end}`))
      .join(', ');
  }

  function courseTitleById(courseId) {
    const found = ((analysis && analysis.courses) || []).find((c) => c.courseId === courseId);
    return found ? found.title : courseId;
  }
</script>

<div class="insights-wrap">
  <div class="card insights-topbar">
    <div>
      <h3>
        {hasTier3Active
          ? 'Library Insights (Offline Tier 1 + 2 + 3 Structure)'
          : hasTier2Active
            ? 'Library Insights (Offline Tier 1 + Tier 2 Semantic)'
            : 'Library Insights (Offline Tier 1)'}
      </h3>
      <p class="muted small-text">
        {#if analysis}
          Schema v{analysis.schemaVersion} · Generated {new Date(analysis.generatedAt).toLocaleString()} ·
          <strong>{(analysis.courses || []).length}</strong> courses ·
          <strong>{(analysis.series || []).length}</strong> series ·
          <strong>{(analysis.lessonOverlaps || []).length}</strong> lesson matches ·
          <strong>{(analysis.bookMappings || []).length}</strong> workbooks ·
          <strong>{(analysis.conceptEdges || []).length}</strong> concept edges
        {:else}
          Deterministic scan over your shelved courses, transcripts, quizzes, and PDFs. Zero cloud, zero models.
        {/if}
      </p>
    </div>
    <button type="button" class="small" disabled={refreshing} onclick={onRefreshAnalysis}>
      {refreshing ? 'Scanning Archive…' : analysis ? '↻ Refresh Analysis' : 'Run Library Analysis'}
    </button>
  </div>

  {#if error}
    <div class="card error-strip">{error}</div>
  {/if}

  <!-- Teacher-First Clip & Workbook Search -->
  <div class="card">
    <div class="section-head wrap">
      <div>
        <h4>Search Teacher Clips &amp; Workbook Pages</h4>
        <span class="muted small-text">
          Jump straight to exact `.vtt` video timestamps, OCR-indexed PDFs, or lesson notes across your library.
        </span>
      </div>
    </div>
    <form class="clip-search-row" onsubmit={handleSearchClips}>
      <input
        type="text"
        class="clip-search-input"
        placeholder="Search any concept, phrase, or tool hotkey (e.g. accusative, noun gender, bevel)…"
        bind:value={clipQuery}
      />
      <button type="submit" class="small" disabled={searchingClips}>
        {searchingClips ? 'Searching…' : 'Search'}
      </button>
    </form>
    {#if clipHits.length > 0}
      <div class="clip-hits-list">
        {#each clipHits as hit}
          <button
            type="button"
            class="clip-hit-row"
            onclick={() => onOpenLesson(hit.courseId, hit.moduleId, hit.lessonId, hit.startSec ?? null)}
          >
            <div class="clip-hit-top">
              <strong>
                {hit.kind === 'video_clip' ? '🎬' : hit.kind === 'audio_clip' ? '🎧' : hit.kind === 'workbook_page' ? '📖' : '📝'}
                {hit.courseTitle}: {hit.lessonTitle}
              </strong>
              <span class="badge ok">
                {#if (hit.kind === 'video_clip' || hit.kind === 'audio_clip') && hit.startSec !== null && hit.startSec !== undefined}
                  {formatSec(hit.startSec)}
                {:else if hit.kind === 'workbook_page' && hit.page}
                  p. {hit.page}
                {:else}
                  Note
                {/if}
                · {hit.origin}
              </span>
            </div>
            {#if hit.snippet}
              <div class="muted tiny">{hit.snippet}</div>
            {/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>

  <!-- On-Demand Shared ONNX Runtime Status -->
  {#if onnxStatus}
    <div class="card insights-topbar">
      <div>
        <h4>Shared ONNX Indexing, OCR &amp; Voice Engine</h4>
        <p class="muted small-text">
          {onnxStatus.onnxLibraryReady ? 'Runtime ready' : 'Not yet downloaded (0 MB extra)'} ·
          <strong>{onnxStatus.cachedEmbeddingsCount}</strong> cached vectors ·
          <strong>{onnxStatus.pendingPdfOcrCount}</strong> scanned PDF(s) queued for OCR ·
          <strong>{onnxStatus.pendingVideoSttCount}</strong> uncaptioned video(s) queued for transcripts
        </p>
        {#if tier2Notice}
          <p class="muted small-text" style="margin:0.35rem 0 0 0;color:var(--cyan);">{tier2Notice}</p>
        {/if}
        {#if onnxErr}
          <p class="error-strip" style="margin:0.35rem 0 0 0;">{onnxErr}</p>
        {/if}
      </div>
      <div style="display:flex;gap:0.45rem;flex-wrap:wrap;align-items:center;">
        {#if !onnxStatus.onnxLibraryReady}
          <button type="button" class="small secondary" disabled={fetchingOnnx || runningTier2} onclick={handleFetchOnnx}>
            {fetchingOnnx ? 'Downloading…' : 'Download ONNX Runtime'}
          </button>
        {/if}
        <button type="button" class="small" disabled={runningTier2} onclick={handleRunTier2Embeddings}>
          {#if runningTier2}
            {onnxStatus.embeddingModelReady ? 'Running Semantic Pass…' : 'Enabling & Indexing…'}
          {:else if onnxStatus.embeddingModelReady}
            ↻ Run Tier 2 Semantic Pass
          {:else}
            ⚡ Enable &amp; Run Tier 2 Semantic Embeddings
          {/if}
        </button>
      </div>
    </div>
  {/if}

  <!-- Optional Tier 3 Local Sidecar Status -->
  {#if llmStatus}
    <div class="card insights-topbar">
      <div style="flex:1 1 320px;">
        <h4>Optional Tier 3 Local Assistant (llama.cpp)</h4>
        <p class="muted small-text" style="margin:0.2rem 0 0 0;">
          {llmStatus.message}
        </p>
        {#if llmStatus.hardwareSummary}
          <p class="muted tiny" style="margin:0.2rem 0 0 0;">{llmStatus.hardwareSummary}</p>
        {/if}
        {#if llmProgress?.active}
          <p class="muted tiny" style="margin:0.35rem 0 0 0;color:var(--cyan);">
            {llmProgress.stage} · {llmProgress.percent ?? 0}%
            {#if llmProgress.totalMb}
              ({llmProgress.downloadedMb.toFixed(0)} / {llmProgress.totalMb.toFixed(0)} MB)
            {/if}
          </p>
        {/if}
        {#if tier3Notice}
          <p class="muted small-text" style="margin:0.35rem 0 0 0;color:var(--cyan);">{tier3Notice}</p>
        {/if}
        {#if llmErr}
          <p class="error-strip" style="margin:0.35rem 0 0 0;">{llmErr}</p>
        {/if}
      </div>
      <div style="display:flex;gap:0.45rem;flex-wrap:wrap;align-items:center;">
        <select
          class="small"
          aria-label="Tier 3 provider mode"
          bind:value={llmProviderMode}
          disabled={installingLlm || runningTier3}
          onchange={async () => {
            if (!llmStatus?.config) return;
            llmStatus = await saveLlmBridgeSettings({
              enabled: llmStatus.config.enabled,
              endpointUrl: llmStatus.config.endpointUrl,
              model: llmStatus.config.model,
              providerMode: llmProviderMode,
              selectedPreset: llmPreset,
              allowPairedComputeBorrow: llmAllowComputeBorrow
            }).catch(() => llmStatus);
          }}
        >
          <option value="auto">Auto (Local → P2P → External)</option>
          <option value="managed">Managed Local</option>
          <option value="paired_p2p">Paired Device / Homelab (iroh P2P)</option>
          <option value="external">External</option>
        </select>
        <select
          class="small"
          aria-label="Tier 3 preset"
          bind:value={llmPreset}
          disabled={installingLlm || runningTier3}
        >
          <option value="auto">✨ Auto ({llmStatus.recommendedPreset || 'tiny'})</option>
          {#each llmStatus.presets || [] as preset (preset.id)}
            <option value={preset.id}>
              {preset.installed ? '✓ ' : ''}{preset.label}
            </option>
          {/each}
        </select>
        <button type="button" class="small secondary" disabled={installingLlm || runningTier3} onclick={handleInstallLlm}>
          {installingLlm ? 'Installing…' : llmStatus.sidecarInstalled && llmStatus.installedGgufs?.length ? 'Switch / Install' : '⬇ Install Sidecar'}
        </button>
        {#if llmStatus.reachable}
          <button type="button" class="small secondary" disabled={runningTier3} onclick={handleToggleLlmEnabled}>
            {llmStatus.config?.enabled ? 'Disable' : 'Enable'}
          </button>
        {/if}
        {#if canRunTier3}
          <button type="button" class="small" disabled={installingLlm || runningTier3} onclick={handleRunTier3Pass}>
            {runningTier3 ? 'Reviewing Pairs & Prerequisites…' : '🧠 Run Tier 3 Structure Pass'}
          </button>
        {/if}
        {#if llmStatus.sidecarRunning}
          <button type="button" class="small secondary" onclick={handleSleepLlm}>
            💤 Free RAM
          </button>
        {/if}
      </div>
      {#if llmStatus.pairedComputeHosts?.length}
        <div class="muted small-text" style="margin-top:0.25rem; color:var(--cyan);">
          Online paired compute host(s): {llmStatus.pairedComputeHosts.join(' · ')}
        </div>
      {/if}
      <label class="muted small-text" style="display:inline-flex; gap:0.35rem; align-items:center; margin-top:0.25rem;">
        <input
          type="checkbox"
          bind:checked={llmAllowComputeBorrow}
          onchange={async () => {
            if (!llmStatus?.config) return;
            llmStatus = await saveLlmBridgeSettings({
              enabled: llmStatus.config.enabled,
              endpointUrl: llmStatus.config.endpointUrl,
              model: llmStatus.config.model,
              providerMode: llmProviderMode,
              selectedPreset: llmPreset,
              allowPairedComputeBorrow: llmAllowComputeBorrow
            }).catch(() => llmStatus);
          }}
        />
        Let paired devices borrow this machine's local assistant over encrypted P2P
      </label>
    </div>
  {/if}

  {#if !analysis}
    <div class="card empty-card">
      <h4>No library analysis cached yet</h4>
      <p class="muted">
        Click <strong>Run Library Analysis</strong> above to map cross-course lesson connections,
        estimate CEFR levels, extract course keywords, link workbook pages to lessons, and seed
        prerequisite concept chains into <code>state/library-analysis.json</code>.
      </p>
    </div>
  {:else}
    <!-- Course Series -->
    {#if (analysis.series || []).length > 0}
      <div class="card">
        <div class="section-head">
          <h4>Course Series</h4>
          <span class="muted small-text">Grouped by source school &amp; UDC branch</span>
        </div>
        <div class="series-grid">
          {#each analysis.series as ser}
            <div class="series-box">
              <div class="series-title-row">
                <strong>{ser.label}</strong>
                <span class="badge">{ser.orderedBy}</span>
              </div>
              <div class="series-chain">
                {#each ser.courseIds as cid, idx}
                  <span class="pill-chip">{courseTitleById(cid)}</span>
                  {#if idx < ser.courseIds.length - 1}
                    <span class="arrow">→</span>
                  {/if}
                {/each}
              </div>
            </div>
          {/each}
        </div>
      </div>
    {/if}

    <!-- Courses: Level Signals & Keywords -->
    <div class="card">
      <div class="section-head">
        <h4>Courses, Level Signals &amp; Keywords</h4>
        <span class="muted small-text">3-vote ensemble: title + cross-course neighbor + language-pack vocab</span>
      </div>
      <div class="courses-grid">
        {#each analysis.courses || [] as c}
          <div class="course-insight-card">
            <div class="ci-head">
              <strong>{c.title}</strong>
              {#if c.isPrimer}
                <span class="badge ok">Primer</span>
              {/if}
              {#if c.cefrLevel}
                <span class="badge ok">{c.cefrLevel}</span>
              {:else if c.inferredLevel}
                <span class="badge warn" title="Estimated by 3-vote ensemble or Tier 3 quote review">
                  ~{c.inferredLevel} ({c.inferredLevelScore}%)
                </span>
                {#if c.origin === 'tier3' || c.origin === 'user'}
                  <span class="origin-tag" class:tier3={c.origin === 'tier3'}>{c.origin}</span>
                {/if}
              {/if}
            </div>
            {#if c.levelSignals?.tier3Evidence}
              <div class="muted tiny quote-line">“{c.levelSignals.tier3Evidence}”</div>
            {/if}
            {#if c.udcAssignment}
              <div class="muted tiny">
                UDC {c.udcAssignment.code} · {c.udcAssignment.label}
                <span class="origin-tag">{c.udcAssignment.origin}</span>
              </div>
            {/if}
            {#if c.levelSignals}
              <div class="signal-row">
                {#if c.levelSignals.isPrimer}
                  <span class="sig-chip">Primer scope / handoff</span>
                {/if}
                {#if c.levelSignals.titleLevel}
                  <span class="sig-chip">Title: {c.levelSignals.titleLevel}</span>
                {/if}
                {#if c.levelSignals.neighborLevel}
                  <span class="sig-chip">
                    Neighbor: {c.levelSignals.neighborLevel} ({c.levelSignals.neighborScore ?? 0}%)
                  </span>
                {/if}
                {#if c.levelSignals.vocabLevel}
                  <span class="sig-chip">
                    Vocab: {c.levelSignals.vocabLevel} ({c.levelSignals.vocabScore ?? 0}%)
                  </span>
                {/if}
                {#if c.levelSignals.avgSentenceWords}
                  <span class="sig-chip">Avg {c.levelSignals.avgSentenceWords.toFixed(1)} w/sent</span>
                {/if}
              </div>
            {/if}
            {#if (c.keywords || []).length > 0}
              <div class="kw-row">
                {#each c.keywords.slice(0, 10) as kw}
                  <span class="kw-pill">{kw}</span>
                {/each}
              </div>
            {/if}
          </div>
        {/each}
      </div>
    </div>

    <!-- Cross-Course Lesson Connections -->
    <div class="card">
      <div class="section-head wrap">
        <div>
          <h4>Cross-Course Lesson Connections</h4>
          <span class="muted small-text">
            Showing {filteredOverlaps.length} of {(analysis.lessonOverlaps || []).length} matches — click either lesson to jump right in.
          </span>
        </div>
        <input
          type="search"
          class="filter-input"
          bind:value={overlapFilter}
          placeholder="Filter lesson matches (e.g. gender, preposition, verbs)…"
        />
      </div>

      {#if filteredOverlaps.length === 0}
        <p class="muted small-text">No lesson matches match that filter.</p>
      {:else}
        <div class="overlap-list">
          {#each filteredOverlaps as o}
            <div class="overlap-row">
              <span class="score-pill">{o.score}</span>
              <div class="overlap-body">
                <div class="overlap-links">
                  <button
                    type="button"
                    class="lesson-jump secondary small"
                    onclick={() => onOpenLesson(o.courseAId, o.moduleAId, o.lessonAId)}
                  >
                    <span class="jump-course">{o.courseATitle}:</span> {o.lessonATitle}
                  </button>
                  <span class="arrow">↔</span>
                  <button
                    type="button"
                    class="lesson-jump secondary small"
                    onclick={() => onOpenLesson(o.courseBId, o.moduleBId, o.lessonBId)}
                  >
                    <span class="jump-course">{o.courseBTitle}:</span> {o.lessonBTitle}
                  </button>
                </div>
                {#if (o.reasons || []).length > 0 || (o.origin && o.origin !== 'tier1')}
                  <div class="reason-row">
                    {#if o.origin && o.origin !== 'tier1'}
                      <span class="origin-tag" class:tier3={o.origin === 'tier3'}>{o.origin}</span>
                    {/if}
                    {#each (o.reasons || []).slice(0, 6) as r}
                      <span class="reason-chip" class:concept={r.kind === 'sharedConcept'}>
                        {r.detail}
                      </span>
                    {/each}
                  </div>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Concept Prerequisite Graph (Human-Owned DIY-MKG Review) -->
    <div class="card">
      <div class="section-head wrap">
        <div>
          <h4>Concept Prerequisite Graph</h4>
          <span class="muted small-text">
            {(analysis.conceptEdges || []).length} link(s) — models suggest structure, humans own the graph. Confirm useful links or reject noisy ones so they never return.
          </span>
        </div>
      </div>

      {#if edgeErr}
        <p class="error-strip" style="margin:0 0 0.65rem 0;">{edgeErr}</p>
      {/if}

      <form class="add-edge-form" onsubmit={handleAddEdge}>
        <input
          type="text"
          class="edge-input"
          bind:value={newEdgeFrom}
          placeholder="Prerequisite concept (e.g. noun-gender)"
        />
        <span class="arrow">→</span>
        <input
          type="text"
          class="edge-input"
          bind:value={newEdgeTo}
          placeholder="Unlocks concept (e.g. accusative)"
        />
        <input
          type="text"
          class="edge-input note"
          bind:value={newEdgeNote}
          placeholder="Why / note (optional)"
        />
        <button type="submit" class="small" disabled={addingEdge || !newEdgeFrom.trim() || !newEdgeTo.trim()}>
          {addingEdge ? 'Saving…' : '+ Add Link'}
        </button>
      </form>

      {#if (analysis.conceptEdges || []).length === 0}
        <p class="muted small-text" style="margin-top:0.65rem;">
          No prerequisite links yet — add one above or run a Tier 3 structure pass to propose links from your courses.
        </p>
      {:else}
        <div class="edges-list" style="margin-top:0.7rem;">
          {#each analysis.conceptEdges as edge (`${edge.from}=>${edge.to}`)}
            {@const confirmed = edge.origin === 'user' || edge.origin === 'native'}
            {@const busy = edgeBusyKey === `${edge.from}=>${edge.to}`}
            <div class="edge-row" class:confirmed={confirmed}>
              <div class="edge-top-row">
                <div class="edge-pair">
                  <code>{edge.from}</code>
                  <span class="arrow">→</span>
                  <code>{edge.to}</code>
                </div>
                <div class="edge-actions">
                  {#if confirmed}
                    <span class="badge ok">✓ Confirmed · {edge.origin}</span>
                  {:else}
                    <span class="origin-tag" class:tier3={edge.origin === 'tier3'}>
                      Proposed · {edge.origin}
                    </span>
                    <button
                      type="button"
                      class="small"
                      disabled={busy}
                      onclick={() => handleReviewEdge(edge, 'confirm')}
                    >
                      ✓ Confirm
                    </button>
                  {/if}
                  <button
                    type="button"
                    class="small secondary"
                    disabled={busy}
                    onclick={() => handleReviewEdge(edge, 'reject')}
                  >
                    ✕ Reject
                  </button>
                </div>
              </div>
              <div class="edge-meta">
                {#each edge.supportingCourses || [] as cid}
                  <span class="sig-chip">{cid}</span>
                {/each}
              </div>
              {#if edge.evidence}
                <div class="muted tiny">{edge.evidence}</div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- Workbook Page Guides -->
    {#if (analysis.bookMappings || []).length > 0}
      <div class="card">
        <div class="section-head">
          <h4>Workbook Page Guides</h4>
          <span class="muted small-text">Automatic syllabus-continuous PDF page alignment</span>
        </div>
        <div class="books-list">
          {#each analysis.bookMappings as bm}
            <details class="book-box">
              <summary class="book-summary">
                <div class="book-title-col">
                  <strong>{bm.bookTitle}</strong>
                  <span class="muted tiny">
                    {bm.assignedPages} / {bm.pageCount} pages mapped ({bm.coveragePercent}%) · {(bm.lessons || []).length} lessons
                  </span>
                </div>
                <div class="book-bar">
                  <div class="book-fill" style={`width:${Math.min(100, bm.coveragePercent || 0)}%`}></div>
                </div>
              </summary>
              <div class="book-lessons">
                {#each bm.lessons || [] as l}
                  <button
                    type="button"
                    class="book-lesson-chip secondary small"
                    onclick={() => onOpenLesson(bm.courseId, l.moduleId, l.lessonId)}
                  >
                    <span>{l.lessonTitle}</span>
                    <span class="page-tag">{formatRanges(l.ranges)}</span>
                  </button>
                {/each}
              </div>
            </details>
          {/each}
        </div>
      </div>
    {/if}
  {/if}
</div>

<style>
  .insights-wrap {
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .insights-topbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.75rem;
  }

  .insights-topbar h3,
  .section-head h4,
  .empty-card h4 {
    margin: 0 0 0.2rem 0;
  }

  .small-text {
    font-size: 0.86rem;
    margin: 0;
  }

  .tiny {
    font-size: 0.78rem;
  }

  .error-strip {
    border-color: rgba(255, 107, 157, 0.55);
    color: var(--err);
  }

  .section-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 0.75rem;
    margin-bottom: 0.85rem;
  }

  .section-head.wrap {
    flex-wrap: wrap;
    align-items: center;
  }

  .filter-input {
    min-width: 260px;
    flex: 0 1 360px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.42rem 0.7rem;
    font-size: 0.85rem;
  }

  .series-grid,
  .courses-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(280px, 1fr));
    gap: 0.75rem;
  }

  .series-box,
  .course-insight-card {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.8rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .series-title-row,
  .ci-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
  }

  .series-chain,
  .signal-row,
  .kw-row,
  .reason-row,
  .edge-meta {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    align-items: center;
  }

  .pill-chip,
  .sig-chip,
  .kw-pill,
  .reason-chip {
    font-size: 0.75rem;
    padding: 0.16rem 0.48rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--text);
  }

  .kw-pill {
    color: var(--cyan);
    border-color: rgba(23, 232, 226, 0.32);
  }

  .reason-chip.concept {
    color: var(--pink);
    border-color: rgba(244, 46, 177, 0.4);
  }

  .origin-tag {
    font-size: 0.68rem;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    padding: 0.08rem 0.36rem;
    border-radius: 4px;
    border: 1px solid var(--border);
    color: var(--muted);
    margin-left: 0.25rem;
  }

  .arrow {
    color: var(--muted);
    font-size: 0.85rem;
  }

  .overlap-list,
  .edges-list,
  .books-list {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
  }

  .overlap-row {
    display: flex;
    gap: 0.65rem;
    align-items: flex-start;
    padding: 0.6rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
  }

  .score-pill {
    min-width: 2.35rem;
    text-align: center;
    font-weight: 800;
    font-size: 0.84rem;
    padding: 0.25rem 0.4rem;
    border-radius: 8px;
    background: rgba(23, 232, 226, 0.14);
    color: var(--cyan);
    border: 1px solid rgba(23, 232, 226, 0.35);
  }

  .overlap-body {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 0.38rem;
  }

  .overlap-links {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    align-items: center;
  }

  .lesson-jump {
    text-align: left;
  }

  .jump-course {
    color: var(--muted);
    font-weight: 600;
  }

  .edge-row {
    padding: 0.55rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .edge-pair {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    align-items: center;
  }

  .book-box {
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    padding: 0.6rem 0.75rem;
  }

  .book-summary {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 1rem;
    cursor: pointer;
    list-style: none;
  }

  .book-title-col {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .book-bar {
    width: 140px;
    height: 8px;
    border-radius: 999px;
    background: var(--card);
    border: 1px solid var(--border);
    overflow: hidden;
    flex-shrink: 0;
  }

  .book-fill {
    height: 100%;
    background: var(--grad-bar);
  }

  .book-lessons {
    margin-top: 0.7rem;
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .book-lesson-chip {
    display: inline-flex;
    align-items: center;
    gap: 0.45rem;
  }

  .clip-search-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-top: 0.55rem;
  }

  .clip-search-input {
    flex: 1;
    min-width: 220px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.45rem 0.7rem;
    font-size: 0.9rem;
  }

  .clip-hits-list {
    margin-top: 0.65rem;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .clip-hit-row {
    width: 100%;
    text-align: left;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.55rem 0.75rem;
    cursor: pointer;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  .clip-hit-row:hover {
    border-color: var(--cyan);
  }

  .clip-hit-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .page-tag {
    font-size: 0.72rem;
    color: var(--cyan);
    font-weight: 700;
  }

  .origin-tag.tier3 {
    color: var(--cyan);
    border-color: rgba(23, 232, 226, 0.45);
  }

  .quote-line {
    font-style: italic;
    opacity: 0.9;
  }

  .add-edge-form {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
    align-items: center;
  }

  .edge-input {
    flex: 1 1 160px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.38rem 0.65rem;
    font-size: 0.84rem;
  }

  .edge-input.note {
    flex: 1.2 1 180px;
  }

  .edge-row.confirmed {
    border-color: rgba(23, 232, 226, 0.42);
  }

  .edge-top-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  .edge-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    align-items: center;
  }
</style>
