<script>
  /**
   * UdcSubjectOnboarding.svelte — Front-and-center hierarchical UDC Subject Picker.
   *
   * When a learner's library is empty (or when they click "+ Explore New Subject" from the Atlas),
   * this guides them effortlessly from the 9 open UDC wings down layer by layer until they hit
   * a concrete topic (e.g. German Language `811.112.2` or 3D Design `004.92`), then surfaces
   * popular beginner Anki decks + 1-click import tagged right to that UDC branch.
   */
  import { onMount } from 'svelte';
  import {
    cancelCourseDownload,
    getBeginnerDecksForUdc,
    getCourseDownloadProgress,
    getDeckDiscoverySnapshot,
    getUdcChildren,
    importLocalDeckPath,
    installCurriculumOutline,
    installOpenCatalogDeck,
    installOpenCommonsDeck,
    listCurriculumFrameworks,
    pickAndImportDeckFile,
    searchOpenAnkiCommons,
    startFullCourseDownload
  } from './api.js';
  import PlacementTestModal from './PlacementTestModal.svelte';

  let {
    onImported = () => {},
    onOpenMap = null,
    onOpenLocalImport = null,
    onStartExpedition = null,
    onStartArcade = null,
    onClose = null
  } = $props();

  const WING_ICONS = {
    '0': '💻',
    '1': '🧠',
    '2': '🪷',
    '3': '🏛️',
    '5': '🔬',
    '6': '🛠️',
    '7': '🎨',
    '8': '🗣️',
    '9': '🧭'
  };

  let layers = $state([]); // [{ parentCode, nodes }]
  let selectionPath = $state([]); // selected UdcTreeNode per depth
  let beginnerDecks = $state([]);
  let curriculumOutlines = $state([]);
  let providerFilter = $state('all'); // 'all' | 'khan_academy' | 'mit_ocw' | 'blender_studio' | 'labs_texts' | 'anamnesis_open_spine'
  let exploreSuggestions = $state([]);
  let localApkgs = $state([]);
  let commonsQuery = $state('');
  let commonsHits = $state([]);
  let commonsLoading = $state(false);
  let commonsError = $state('');
  let commonsSeq = 0;
  let busyId = $state('');
  let statusMsg = $state('');
  let importedDeckInfo = $state(null);
  let courseDownloadsById = $state({});
  let placementTarget = $state(null);

  async function refreshDownloadProgress() {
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
      refreshDownloadProgress();
    }, 1500);
    return () => clearInterval(timer);
  });

  const activeNode = $derived(
    selectionPath.length > 0 ? selectionPath[selectionPath.length - 1] : null
  );

  const PROVIDER_LABELS = {
    khan_academy: 'Khan Academy',
    mit_ocw: 'MIT OpenCourseWare',
    blender_studio: 'Blender Foundation',
    phet_colorado: 'PhET Interactive Labs',
    openstax: 'OpenStax',
    coerll_utexas: 'COERLL UT Austin',
    anamnesis_open_spine: 'Subject Roadmap'
  };

  function providerLabel(p) {
    return PROVIDER_LABELS[p] || 'Open Course';
  }

  const filteredOutlines = $derived.by(() => {
    if (providerFilter === 'all') return curriculumOutlines;
    if (providerFilter === 'labs_texts') {
      return curriculumOutlines.filter(
        (o) =>
          o.provider === 'phet_colorado' ||
          o.provider === 'openstax' ||
          o.provider === 'coerll_utexas'
      );
    }
    return curriculumOutlines.filter((o) => o.provider === providerFilter);
  });

  const outlineFilterOptions = [
    { id: 'all', label: 'All' },
    { id: 'khan_academy', label: 'Khan Academy' },
    { id: 'mit_ocw', label: 'MIT OCW' },
    { id: 'blender_studio', label: 'Blender' },
    { id: 'labs_texts', label: 'PhET & OpenStax' },
    { id: 'anamnesis_open_spine', label: 'Roadmaps' }
  ];

  function deliveryBadgeText(source) {
    if (source === 'p2p_local_cache') return 'Loaded instantly from your local P2P pack cache';
    if (source === 'freenet_p2p') return 'Pulled directly over Freenet P2P';
    if (source === 'open_commons_https') return 'Pulled from Open Anki Commons & cached for P2P peers';
    return '';
  }

  async function runCommonsSearch(explicitQuery = null, targetNode = null) {
    const seq = ++commonsSeq;
    const node = targetNode ?? activeNode;
    const q = explicitQuery !== null ? explicitQuery : commonsQuery;
    commonsLoading = true;
    commonsError = '';
    try {
      const hits = await searchOpenAnkiCommons({
        query: q.trim(),
        udcCode: node ? node.code : null,
        udcLabel: node ? node.label : null
      });
      if (seq !== commonsSeq) return;
      commonsHits = Array.isArray(hits) ? hits : [];
    } catch (err) {
      if (seq !== commonsSeq) return;
      commonsHits = [];
      commonsError = String(err || 'Open Anki Commons search is unavailable offline right now.');
    } finally {
      if (seq === commonsSeq) commonsLoading = false;
    }
  }

  async function initRoots() {
    const [roots, disc, outlines] = await Promise.all([
      getUdcChildren(null).catch(() => []),
      getDeckDiscoverySnapshot().catch(() => null),
      listCurriculumFrameworks(null, null).catch(() => [])
    ]);
    await refreshDownloadProgress();
    layers = roots.length > 0 ? [{ parentCode: null, nodes: roots }] : [];
    curriculumOutlines = Array.isArray(outlines) ? outlines : [];
    if (disc && Array.isArray(disc.localDownloadsApkg)) {
      localApkgs = disc.localDownloadsApkg.filter((d) => !d.alreadyImported);
    }
    if (disc && Array.isArray(disc.exploreSuggestions)) {
      exploreSuggestions = disc.exploreSuggestions;
    }
  }

  async function selectNodeAtDepth(depth, node) {
    statusMsg = '';
    const nextPath = [...selectionPath.slice(0, depth), node];
    selectionPath = nextPath;

    const nextLayers = layers.slice(0, depth + 1);
    const children = node.hasChildren
      ? await getUdcChildren(node.code).catch(() => [])
      : [];
    if (children.length > 0) {
      nextLayers.push({ parentCode: node.code, nodes: children });
    }
    layers = nextLayers;

    const [decks, outlines] = await Promise.all([
      getBeginnerDecksForUdc(node.code).catch(() => []),
      listCurriculumFrameworks(node.code, null).catch(() => [])
    ]);
    beginnerDecks = decks;
    curriculumOutlines = Array.isArray(outlines) ? outlines : [];
    commonsQuery = '';
    runCommonsSearch('', node);
  }

  async function handleShelveOutline(outline, mode = null) {
    busyId = outline.id;
    statusMsg = '';
    try {
      const targetUdc = activeNode ? activeNode.code : outline.udcCode;
      const manifest = await installCurriculumOutline(outline.id, targetUdc, mode);
      if (manifest) {
        if (mode === 'full_course') {
          statusMsg = `Added "${manifest.title}" and started downloading all ${outline.topicCount} lessons offline in the background.`;
          await refreshDownloadProgress();
        } else if (mode === 'one_ahead') {
          statusMsg = `Added "${manifest.title}" in 1-Lesson-Ahead mode — Lesson 1 is downloading quietly offline.`;
        } else {
          statusMsg = `Shelved "${manifest.title}" roadmap (${outline.unitCount} units, ${outline.topicCount} topics · 0 MB).`;
        }
        curriculumOutlines = curriculumOutlines.map((o) =>
          o.id === outline.id ? { ...o, installedCourseId: manifest.id } : o
        );
        onImported({ deckId: manifest.id, deckTitle: manifest.title, importedCount: outline.topicCount, udcCode: targetUdc });
      }
    } catch (err) {
      statusMsg = `Could not shelve outline: ${err}`;
    } finally {
      busyId = '';
    }
  }

  async function handleStartFullCourse(courseId) {
    busyId = courseId;
    statusMsg = '';
    try {
      await startFullCourseDownload(courseId);
      await refreshDownloadProgress();
    } catch (err) {
      statusMsg = `Could not start full-course download: ${err}`;
    } finally {
      busyId = '';
    }
  }

  async function handleCancelFullCourse(courseId) {
    await cancelCourseDownload(courseId).catch(() => {});
    await refreshDownloadProgress();
  }

  async function handleInstallDirect(deck) {
    busyId = deck.id;
    statusMsg = '';
    try {
      const targetUdc = activeNode ? activeNode.code : deck.udcCode;
      const res = await installOpenCatalogDeck(deck.id, targetUdc);
      if (res) {
        importedDeckInfo = { ...res, udcCode: targetUdc };
        const via = deliveryBadgeText(res.deliverySource);
        statusMsg = `Added ${res.importedCount} cards from "${res.deckTitle}"!${via ? ` (${via})` : ''}`;
        if (activeNode) {
          beginnerDecks = await getBeginnerDecksForUdc(activeNode.code).catch(() => []);
        }
        onImported(res);
      }
    } catch (err) {
      statusMsg = `Could not pull deck: ${err}`;
    } finally {
      busyId = '';
    }
  }

  async function handleInstallCommons(hit) {
    busyId = hit.id;
    statusMsg = '';
    try {
      const targetUdc = activeNode ? activeNode.code : (hit.udcCode || null);
      const res = await installOpenCommonsDeck({
        repoFullName: hit.repoFullName,
        title: hit.title,
        udcCode: targetUdc,
        license: hit.license
      });
      if (res) {
        importedDeckInfo = { ...res, udcCode: targetUdc || '' };
        const via = deliveryBadgeText(res.deliverySource);
        statusMsg = `Added ${res.importedCount} cards from "${res.deckTitle}"!${via ? ` (${via})` : ''}`;
        commonsHits = commonsHits.map((h) =>
          h.id === hit.id ? { ...h, installed: true, cachedInP2p: true } : h
        );
        onImported(res);
      }
    } catch (err) {
      statusMsg = `Could not pull "${hit.title}": ${err}`;
    } finally {
      busyId = '';
    }
  }

  async function handlePickImport() {
    statusMsg = '';
    try {
      const udc = activeNode ? activeNode.code : null;
      const res = await pickAndImportDeckFile(null, udc);
      if (!res) return;
      importedDeckInfo = { ...res, udcCode: udc || '' };
      statusMsg = `Imported ${res.importedCount} cards into "${res.deckTitle}"!`;
      onImported(res);
    } catch (err) {
      statusMsg = `Import failed: ${err}`;
    }
  }

  async function handleImportLocal(item) {
    busyId = item.filePath;
    statusMsg = '';
    try {
      const udc = activeNode ? activeNode.code : null;
      const res = await importLocalDeckPath(item.filePath, null, udc);
      if (res) {
        importedDeckInfo = { ...res, udcCode: udc || '' };
        statusMsg = `Imported ${res.importedCount} cards into "${res.deckTitle}"!`;
        localApkgs = localApkgs.filter((d) => d.filePath !== item.filePath);
        onImported(res);
      }
    } catch (err) {
      statusMsg = `Import failed: ${err}`;
    } finally {
      busyId = '';
    }
  }

  onMount(initRoots);
</script>

<section class="udc-onboard">
  <div class="hero-card card">
    <div class="hero-head">
      <div>
        <div class="kicker">Open Universal Decimal Classification (UDC)</div>
        <h2>What do you want to learn?</h2>
        <p class="muted" style="margin:0.25rem 0 0;">
          Pick a broad compass wing below, then follow the layers down to your exact topic — we’ll suggest beginner Anki decks that fit right away.
        </p>
      </div>
      {#if onClose}
        <button type="button" class="secondary small" onclick={onClose}>Close</button>
      {/if}
    </div>

    {#if selectionPath.length > 0}
      <div class="crumbs" aria-label="Selected subject path">
        {#each selectionPath as node, i (node.code)}
          {#if i > 0}<span class="muted">→</span>{/if}
          <button
            type="button"
            class="crumb-chip"
            class:current={i === selectionPath.length - 1}
            onclick={() => selectNodeAtDepth(i, node)}
          >
            <span class="muted tiny">{node.code}</span> {node.label}
          </button>
        {/each}
      </div>
    {/if}

    <form
      style="display:flex; gap:0.45rem; flex-wrap:wrap; margin-top:0.75rem;"
      onsubmit={(e) => {
        e.preventDefault();
        runCommonsSearch(commonsQuery, activeNode);
      }}
    >
      <input
        type="text"
        bind:value={commonsQuery}
        placeholder="Search any topic or GitHub Anki deck (e.g. German, Blender, Anatomy)…"
        style="flex:1; min-width:220px;"
      />
      <button type="submit" class="small" disabled={commonsLoading}>
        {commonsLoading ? 'Searching…' : 'Search Decks'}
      </button>
      {#if onOpenLocalImport}
        <button type="button" class="secondary small" onclick={onOpenLocalImport}>
          📥 Local Folder / PDF
        </button>
      {/if}
    </form>
  </div>

  {#if !activeNode && curriculumOutlines.length > 0 && commonsHits.length === 0}
    <div class="card">
      <div class="layer-label" style="display:flex;justify-content:space-between;align-items:center;gap:0.5rem;flex-wrap:wrap;">
        <span>Starter Course Outlines (Khan Academy, MIT OCW, Blender &amp; More · 0 MB Upfront)</span>
        {#if curriculumOutlines.length > 4}
          <div style="display:flex;gap:0.3rem;flex-wrap:wrap;">
            {#each outlineFilterOptions as opt (opt.id)}
              <button
                type="button"
                class="small"
                class:secondary={providerFilter !== opt.id}
                onclick={() => (providerFilter = opt.id)}
              >
                {opt.label}
              </button>
            {/each}
          </div>
        {/if}
      </div>
      <div class="deck-grid">
        {#each filteredOutlines.slice(0, 12) as outline (outline.id)}
          <div class="deck-card">
            <div class="deck-top">
              <span class="badge">{outline.udcCode}</span>
              <span class="badge ok">{outline.license}</span>
              {#if outline.requiresPluginId === 'org.anamnesis.tool.blender'}
                <span class="badge" title="Pairs with the optional on-demand Blender 4.x bridge plugin">🧩 Blender Bridge</span>
              {/if}
            </div>
            <strong>{outline.title}</strong>
            <div class="muted tiny">
              {providerLabel(outline.provider)}{outline.instructor && outline.instructor !== providerLabel(outline.provider) ? ` · ${outline.instructor}` : ''} · {outline.unitCount} units · {outline.topicCount} lessons
            </div>
            <p class="muted tiny" style="margin:0;">{outline.summary}</p>
            <div class="deck-cta" style="flex-direction:column;align-items:stretch;gap:0.35rem;">
              {#if outline.hasDownloadableMedia}
                {@const dl = courseDownloadsById[outline.installedCourseId || outline.id]}
                {#if dl && dl.state === 'running'}
                  <div style="display:flex;justify-content:space-between;align-items:center;gap:0.4rem;">
                    <span class="muted tiny">Downloading {dl.completedLessons}/{dl.totalLessons}…</span>
                    <button type="button" class="secondary small" onclick={() => handleCancelFullCourse(dl.courseId)}>✕ Stop</button>
                  </div>
                  <div style="height:5px;border-radius:999px;background:rgba(255,255,255,0.12);overflow:hidden;">
                    <div style={`height:100%;background:var(--cyan,#17e8e2);width:${dl.totalLessons > 0 ? Math.round((dl.completedLessons / dl.totalLessons) * 100) : 0}%`}></div>
                  </div>
                {:else if dl && dl.state === 'completed'}
                  <span class="badge ok">✓ Full Course Offline</span>
                {:else if outline.installedCourseId}
                  <div style="display:flex;gap:0.35rem;flex-wrap:wrap;align-items:center;">
                    <span class="badge ok">✓ Shelved</span>
                    <button type="button" class="secondary small" disabled={busyId === outline.installedCourseId} onclick={() => handleStartFullCourse(outline.installedCourseId)}>
                      ⬇ Full Course
                    </button>
                  </div>
                {:else}
                  <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                    <button type="button" class="small" disabled={busyId === outline.id} onclick={() => handleShelveOutline(outline, 'one_ahead')}>
                      {busyId === outline.id ? 'Adding…' : '+ 1 Lesson Ahead'}
                    </button>
                    <button type="button" class="secondary small" disabled={busyId === outline.id} onclick={() => handleShelveOutline(outline, 'full_course')}>
                      ⬇ Full Course
                    </button>
                    <button type="button" class="secondary small" onclick={() => (placementTarget = { courseId: outline.id, udcCode: null })} title="Optional placement test before starting">
                      🎯 Place Me
                    </button>
                  </div>
                {/if}
              {:else if outline.installedCourseId}
                <span class="badge ok">✓ Shelved</span>
              {:else}
                <button type="button" class="small" disabled={busyId === outline.id} onclick={() => handleShelveOutline(outline, null)}>
                  {busyId === outline.id ? 'Shelving…' : '📚 Add Roadmap'}
                </button>
              {/if}
            </div>
          </div>
        {/each}
      </div>
      {#if filteredOutlines.length === 0}
        <p class="muted tiny" style="margin:0.5rem 0 0;">No outlines match this filter yet — try "All" or narrow into a Knowledge Wing below.</p>
      {/if}
      {#if filteredOutlines.some((o) => o.provider === 'khan_academy')}
        <p class="muted tiny" style="margin:0.65rem 0 0;">
          Note: All Khan Academy content is available for free at <a href="https://www.khanacademy.org" target="_blank" rel="noopener noreferrer">www.khanacademy.org</a>. Independent open player — not affiliated with or endorsed by Khan Academy.
        </p>
      {/if}
      {#if filteredOutlines.some((o) => o.provider === 'mit_ocw')}
        <p class="muted tiny" style="margin:0.35rem 0 0;">
          MIT OpenCourseWare lectures are available for free under CC BY-NC-SA 4.0 at <a href="https://ocw.mit.edu" target="_blank" rel="noopener noreferrer">ocw.mit.edu</a>. Independent open player — not endorsed by MIT.
        </p>
      {/if}
    </div>
  {/if}

  {#if !activeNode && exploreSuggestions.length > 0 && commonsHits.length === 0}
    <div class="card">
      <div class="layer-label">Starter Subjects You Might Like</div>
      <div class="deck-grid">
        {#each exploreSuggestions.slice(0, 4) as deck (deck.id)}
          <div class="deck-card">
            <strong>{deck.title}</strong>
            <div class="muted tiny">{deck.estimatedCards} cards · {deck.license} · UDC {deck.udcCode}</div>
            <button
              type="button"
              class="small"
              disabled={deck.installed || busyId === deck.id}
              onclick={() => handleInstallDirect(deck)}
            >
              {deck.installed ? 'Installed' : busyId === deck.id ? 'Fetching…' : 'Add Subject Deck'}
            </button>
          </div>
        {/each}
      </div>
    </div>
  {/if}

  {#if !activeNode && commonsHits.length > 0}
    <div class="card">
      <div class="layer-label">Open Anki Commons Results</div>
      <div class="deck-grid">
        {#each commonsHits as hit (hit.id)}
          <div class="deck-card">
            <strong>{hit.title}</strong>
            <div class="muted tiny">{hit.license} · ★ {hit.stars} · UDC {hit.udcCode || '001'}</div>
            <button
              type="button"
              class="small"
              disabled={hit.installed || busyId === hit.id}
              onclick={() => handleInstallCommons(hit)}
            >
              {hit.installed ? 'Installed' : busyId === hit.id ? 'Fetching…' : 'Install Deck'}
            </button>
          </div>
        {/each}
      </div>
    </div>
  {/if}

  <!-- Layer-by-layer progressive UDC drill-down -->
  {#each layers as layer, depth (layer.parentCode || 'root')}
    <div class="layer-block card">
      <div class="layer-label">
        {#if depth === 0}
          1. Choose a Knowledge Wing (9 Open UDC Branches)
        {:else}
          {depth + 1}. Narrow down {selectionPath[depth - 1]?.label || ''}
        {/if}
      </div>
      <div class={depth === 0 ? 'wing-grid' : 'sub-grid'}>
        {#each layer.nodes as node (node.code)}
          {@const selected = selectionPath[depth]?.code === node.code}
          <button
            type="button"
            class={depth === 0 ? 'udc-tile wing-tile' : 'udc-tile sub-tile'}
            class:selected
            onclick={() => selectNodeAtDepth(depth, node)}
          >
            <div class="tile-top">
              {#if depth === 0}
                <span class="wing-ico">{WING_ICONS[node.code] || '🧭'}</span>
              {/if}
              <span class="udc-num">{node.code}</span>
              {#if node.hasChildren}
                <span class="arrow">▾</span>
              {/if}
            </div>
            <span class="tile-label">{node.label}</span>
          </button>
        {/each}
      </div>
    </div>
  {/each}

  <!-- Matched Beginner Anki Decks & Import Panel -->
  {#if activeNode}
    <div class="card decks-panel">
      <div class="decks-head">
        <div>
          <div class="kicker">Starter Decks for {activeNode.code} · {activeNode.label}</div>
          <h3 style="margin:0.15rem 0 0;">Popular Beginner Anki Decks</h3>
        </div>
        <div style="display:flex;gap:0.4rem;flex-wrap:wrap;">
          <button type="button" class="secondary small" onclick={() => (placementTarget = { courseId: null, udcCode: activeNode.code })}>
            🎯 Placement Test
          </button>
          <button type="button" onclick={handlePickImport}>
            📂 Import .apkg / deck.json / .csv…
          </button>
        </div>
      </div>

      {#if statusMsg}
        <div class="status-ok">{statusMsg}</div>
      {/if}

      {#if curriculumOutlines.length > 0}
        <div class="local-strip">
          <div class="layer-label" style="display:flex;justify-content:space-between;align-items:center;gap:0.5rem;flex-wrap:wrap;">
            <span>Starter Course Outlines (P2P → Origin On-Demand · 0 MB Upfront)</span>
            {#if curriculumOutlines.length > 4}
              <div style="display:flex;gap:0.3rem;flex-wrap:wrap;">
                {#each outlineFilterOptions as opt (opt.id)}
                  <button
                    type="button"
                    class="small"
                    class:secondary={providerFilter !== opt.id}
                    onclick={() => (providerFilter = opt.id)}
                  >
                    {opt.label}
                  </button>
                {/each}
              </div>
            {/if}
          </div>
          <div class="deck-grid">
            {#each filteredOutlines as outline (outline.id)}
              <div class="deck-card">
                <div class="deck-top">
                  <span class="badge">{outline.udcCode}</span>
                  <span class="badge ok">{outline.license}</span>
                  {#if outline.requiresPluginId === 'org.anamnesis.tool.blender'}
                    <span class="badge" title="Pairs with the optional on-demand Blender 4.x bridge plugin">🧩 Blender Bridge</span>
                  {/if}
                </div>
                <strong>{outline.title}</strong>
                <div class="muted tiny">
                  {providerLabel(outline.provider)}{outline.instructor && outline.instructor !== providerLabel(outline.provider) ? ` · ${outline.instructor}` : ''} · {outline.unitCount} units · {outline.topicCount} lessons
                </div>
                <p class="muted tiny" style="margin:0;">{outline.summary}</p>
                <div class="deck-cta" style="flex-direction:column;align-items:stretch;gap:0.35rem;">
                  {#if outline.hasDownloadableMedia}
                    {@const dl = courseDownloadsById[outline.installedCourseId || outline.id]}
                    {#if dl && dl.state === 'running'}
                      <div style="display:flex;justify-content:space-between;align-items:center;gap:0.4rem;">
                        <span class="muted tiny">Downloading {dl.completedLessons}/{dl.totalLessons}…</span>
                        <button type="button" class="secondary small" onclick={() => handleCancelFullCourse(dl.courseId)}>✕ Stop</button>
                      </div>
                      <div style="height:5px;border-radius:999px;background:rgba(255,255,255,0.12);overflow:hidden;">
                        <div style={`height:100%;background:var(--cyan,#17e8e2);width:${dl.totalLessons > 0 ? Math.round((dl.completedLessons / dl.totalLessons) * 100) : 0}%`}></div>
                      </div>
                    {:else if dl && dl.state === 'completed'}
                      <span class="badge ok">✓ Full Course Offline</span>
                    {:else if outline.installedCourseId}
                      <div style="display:flex;gap:0.35rem;flex-wrap:wrap;align-items:center;">
                        <span class="badge ok">✓ Shelved</span>
                        <button type="button" class="secondary small" disabled={busyId === outline.installedCourseId} onclick={() => handleStartFullCourse(outline.installedCourseId)}>
                          ⬇ Full Course
                        </button>
                      </div>
                    {:else}
                      <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                        <button type="button" class="small" disabled={busyId === outline.id} onclick={() => handleShelveOutline(outline, 'one_ahead')}>
                          {busyId === outline.id ? 'Adding…' : '+ 1 Lesson Ahead'}
                        </button>
                        <button type="button" class="secondary small" disabled={busyId === outline.id} onclick={() => handleShelveOutline(outline, 'full_course')}>
                          ⬇ Full Course
                        </button>
                        <button type="button" class="secondary small" onclick={() => (placementTarget = { courseId: outline.id, udcCode: null })} title="Optional placement test before starting">
                          🎯 Place Me
                        </button>
                      </div>
                    {/if}
                  {:else if outline.installedCourseId}
                    <span class="badge ok">✓ Shelved</span>
                  {:else}
                    <button type="button" class="small" disabled={busyId === outline.id} onclick={() => handleShelveOutline(outline, null)}>
                      {busyId === outline.id ? 'Shelving…' : '📚 Add Roadmap'}
                    </button>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
          {#if filteredOutlines.some((o) => o.provider === 'khan_academy')}
            <p class="muted tiny" style="margin:0.5rem 0 0;">
              Note: All Khan Academy content is available for free at <a href="https://www.khanacademy.org" target="_blank" rel="noopener noreferrer">www.khanacademy.org</a>. Independent open player — not affiliated with or endorsed by Khan Academy.
            </p>
          {/if}
          {#if filteredOutlines.some((o) => o.provider === 'mit_ocw')}
            <p class="muted tiny" style="margin:0.35rem 0 0;">
              MIT OpenCourseWare lectures are available for free under CC BY-NC-SA 4.0 at <a href="https://ocw.mit.edu" target="_blank" rel="noopener noreferrer">ocw.mit.edu</a>. Independent open player — not endorsed by MIT.
            </p>
          {/if}
        </div>
      {/if}

      {#if importedDeckInfo}
        <div class="ready-bar">
          <strong>🎉 Ready to explore "{importedDeckInfo.deckTitle}"!</strong>
          <div class="ready-actions">
            {#if onOpenMap}
              <button type="button" onclick={() => onOpenMap(importedDeckInfo.udcCode)}>
                🗺️ Open Concept Map
              </button>
            {/if}
            {#if onStartExpedition}
              <button
                type="button"
                class="secondary"
                onclick={() => onStartExpedition({ udcWing: (importedDeckInfo.udcCode || '').slice(0, 1) || null, deckId: importedDeckInfo.deckId })}
              >
                ⚡ Start Expedition
              </button>
            {/if}
            {#if onStartArcade}
              <button
                type="button"
                class="secondary"
                onclick={() => onStartArcade({ udcWing: (importedDeckInfo.udcCode || '').slice(0, 1) || null, deckId: importedDeckInfo.deckId })}
              >
                ☄️ Play Nebula Breaker
              </button>
            {/if}
          </div>
        </div>
      {/if}

      {#if localApkgs.length > 0}
        <div class="local-strip">
          <div class="layer-label">Already in your Downloads folder (1-click import)</div>
          <div class="deck-grid">
            {#each localApkgs.slice(0, 4) as item (item.filePath)}
              <div class="deck-card">
                <strong>{item.suggestedTitle}</strong>
                <div class="muted tiny">{item.fileName} · {(item.sizeBytes / (1024 * 1024)).toFixed(1)} MB</div>
                <button
                  type="button"
                  class="small"
                  disabled={busyId === item.filePath}
                  onclick={() => handleImportLocal(item)}
                >
                  {busyId === item.filePath ? 'Importing…' : `Import into ${activeNode.code}`}
                </button>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      {#if beginnerDecks.length > 0}
        <div class="deck-grid">
          {#each beginnerDecks as deck (deck.id)}
            <div class="deck-card">
              <div class="deck-top">
                <span class="badge">{deck.udcCode}</span>
                {#if deck.directDownload}
                  <span class="badge ok">1-Click Open Deck</span>
                {:else}
                  <span class="badge">Recommended</span>
                {/if}
              </div>
              <strong>{deck.title}</strong>
              <p class="muted tiny" style="margin:0;">{deck.description}</p>
              <div class="muted tiny">{deck.estimatedCards} cards · {deck.license}</div>
              {#if deck.popularityNote}
                <div class="pop-note">{deck.popularityNote}</div>
              {/if}
              <div class="deck-cta">
                {#if deck.installed}
                  <span class="badge ok">✓ Installed</span>
                {:else if deck.directDownload}
                  <button
                    type="button"
                    class="small"
                    disabled={busyId === deck.id}
                    onclick={() => handleInstallDirect(deck)}
                  >
                    {busyId === deck.id ? 'Pulling…' : '⬇ Pull Deck (P2P → Commons)'}
                  </button>
                {:else}
                  <button
                    type="button"
                    class="secondary small"
                    onclick={handlePickImport}
                  >
                    📂 Import Saved .apkg
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {:else}
        <p class="muted" style="margin:0;">
          No curated starter deck pinned for <strong>{activeNode.label}</strong> yet — check the Open Anki Commons below or import any local <code>.apkg</code>, CrowdAnki <code>deck.json</code>, or <code>.csv</code> file!
        </p>
      {/if}

      <!-- Live Open Anki Commons Library (P2P First -> Open-Licensed GitHub Fallback) -->
      <div class="commons-section">
        <div class="commons-head">
          <div>
            <div class="layer-label" style="margin-bottom:0.15rem;">
              Open Anki Commons Library (P2P Default → Open-Source Fallback)
            </div>
            <p class="muted tiny" style="margin:0;">
              Checks your local P2P pack cache &amp; Freenet peers first, then pulls strictly human-authored, open-licensed (MIT / CC-BY / CC-BY-SA / GPL) decks and caches them for future peers.
            </p>
          </div>
        </div>

        <form
          class="commons-search"
          onsubmit={(e) => {
            e.preventDefault();
            runCommonsSearch(commonsQuery, activeNode);
          }}
        >
          <input
            type="text"
            bind:value={commonsQuery}
            placeholder="Search any topic or GitHub repo (e.g. Spanish verbs, Rust, Organic Chemistry, owner/repo)…"
          />
          <button type="submit" class="secondary small" disabled={commonsLoading}>
            {commonsLoading ? 'Searching…' : 'Search Commons'}
          </button>
        </form>

        {#if commonsError}
          <div class="commons-note">{commonsError}</div>
        {:else if commonsLoading}
          <div class="muted tiny">Checking Open Anki Commons for open-licensed decks…</div>
        {:else if commonsHits.length > 0}
          <div class="deck-grid">
            {#each commonsHits as hit (hit.id)}
              <div class="deck-card">
                <div class="deck-top">
                  <span class="badge ok">{hit.license}</span>
                  {#if hit.cachedInP2p}
                    <span class="badge">P2P Cached</span>
                  {/if}
                  {#if hit.stars > 0}
                    <span class="muted tiny">★ {hit.stars}</span>
                  {/if}
                </div>
                <strong>{hit.title}</strong>
                <div class="muted tiny">{hit.repoFullName}{hit.updatedAt ? ` · ${hit.updatedAt}` : ''}</div>
                {#if hit.description}
                  <p class="muted tiny" style="margin:0;">{hit.description}</p>
                {/if}
                <div class="deck-cta">
                  {#if hit.installed}
                    <span class="badge ok">✓ Installed</span>
                  {:else}
                    <button
                      type="button"
                      class="small"
                      disabled={busyId === hit.id}
                      onclick={() => handleInstallCommons(hit)}
                    >
                      {busyId === hit.id ? 'Pulling…' : `⬇ Pull into ${activeNode.code}`}
                    </button>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        {:else}
          <div class="muted tiny">
            No matching open-licensed GitHub repositories found for this query — try a broader keyword or paste a repo like <code>anki-geo/ultimate-geography</code>.
          </div>
        {/if}
      </div>
    </div>
  {/if}
</section>

{#if placementTarget}
  <PlacementTestModal
    courseId={placementTarget.courseId}
    udcCode={placementTarget.udcCode}
    onClose={() => (placementTarget = null)}
    onApplied={async (report, mode) => {
      const targetId = (report && (report.shelvedCourseId || report.recommendedStart?.courseId)) || '';
      placementTarget = null;
      if (report && report.message) statusMsg = report.message;
      if (targetId) {
        curriculumOutlines = curriculumOutlines.map((o) =>
          o.id === targetId ? { ...o, installedCourseId: targetId } : o
        );
      }
      if (mode === 'full_course') await refreshDownloadProgress();
      onImported({
        deckId: targetId,
        deckTitle: report?.recommendedStart?.courseTitle || 'Placed Course',
        importedCount: report?.lessonsMarkedCompleted || 0,
        udcCode: activeNode ? activeNode.code : ''
      });
    }}
  />
{/if}

<style>
  .udc-onboard { display: flex; flex-direction: column; gap: 0.9rem; max-width: 980px; margin: 0 auto; }
  .hero-card { border-color: var(--border-glow); background: linear-gradient(135deg, rgba(23, 232, 226, 0.08), rgba(204, 0, 255, 0.07)); margin-bottom: 0; }
  .hero-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 1rem; flex-wrap: wrap; }
  .hero-head h2 { margin: 0.15rem 0 0; font-size: 1.55rem; }
  .kicker { font-size: 0.72rem; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; color: var(--cyan); }
  .crumbs { display: flex; flex-wrap: wrap; gap: 0.35rem; align-items: center; margin-top: 0.85rem; }
  .crumb-chip { background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; padding: 0.22rem 0.6rem; font-size: 0.8rem; border-radius: 999px; }
  .crumb-chip.current { border-color: var(--cyan); background: rgba(23, 232, 226, 0.14); }
  .layer-block { margin-bottom: 0; }
  .layer-label { font-size: 0.75rem; font-weight: 800; letter-spacing: 0.06em; text-transform: uppercase; color: var(--muted); margin-bottom: 0.65rem; }
  .wing-grid { display: grid; grid-template-columns: repeat(auto-fit, minmax(220px, 1fr)); gap: 0.6rem; }
  .sub-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(195px, 1fr)); gap: 0.5rem; }
  .udc-tile { display: flex; flex-direction: column; align-items: flex-start; gap: 0.3rem; text-align: left; background: var(--bg); color: var(--text); border: 1px solid var(--border); box-shadow: none; border-radius: 11px; padding: 0.8rem 0.9rem; }
  .udc-tile:hover { border-color: var(--cyan); }
  .udc-tile.selected { border-color: var(--pink); background: rgba(244, 46, 177, 0.13); box-shadow: 0 0 14px rgba(244, 46, 177, 0.18); }
  .tile-top { display: flex; align-items: center; gap: 0.45rem; width: 100%; }
  .wing-ico { font-size: 1.25rem; }
  .udc-num { font-size: 0.76rem; font-weight: 800; color: var(--cyan); }
  .arrow { margin-left: auto; font-size: 0.78rem; color: var(--muted); }
  .tile-label { font-size: 0.92rem; font-weight: 650; line-height: 1.28; }
  .decks-panel { border-color: var(--border-glow); display: flex; flex-direction: column; gap: 0.85rem; margin-bottom: 0; }
  .decks-head { display: flex; justify-content: space-between; align-items: center; gap: 0.8rem; flex-wrap: wrap; }
  .status-ok { padding: 0.55rem 0.85rem; border-radius: 9px; background: rgba(56, 232, 176, 0.12); border: 1px solid rgba(56, 232, 176, 0.4); font-size: 0.88rem; }
  .ready-bar { padding: 0.85rem 1rem; border-radius: 11px; background: rgba(23, 232, 226, 0.1); border: 1px solid var(--cyan); display: flex; justify-content: space-between; align-items: center; gap: 0.75rem; flex-wrap: wrap; }
  .ready-actions { display: flex; gap: 0.45rem; flex-wrap: wrap; }
  .local-strip { padding-top: 0.35rem; }
  .deck-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(250px, 1fr)); gap: 0.65rem; }
  .deck-card { display: flex; flex-direction: column; gap: 0.4rem; padding: 0.9rem; border-radius: 11px; border: 1px solid var(--border); background: var(--bg); }
  .deck-top { display: flex; justify-content: space-between; align-items: center; gap: 0.35rem; flex-wrap: wrap; }
  .pop-note { font-size: 0.78rem; color: var(--text); opacity: 0.82; line-height: 1.35; }
  .commons-section { border-top: 1px solid var(--border); padding-top: 0.85rem; margin-top: 0.25rem; display: flex; flex-direction: column; gap: 0.65rem; }
  .commons-search { display: flex; gap: 0.5rem; flex-wrap: wrap; align-items: center; }
  .commons-search input { flex: 1 1 280px; }
  .commons-note { font-size: 0.82rem; color: var(--muted); padding: 0.5rem 0.75rem; border-radius: 9px; border: 1px solid var(--border); background: rgba(255, 255, 255, 0.03); }
  .deck-cta { margin-top: auto; padding-top: 0.25rem; }
  .tiny { font-size: 0.76rem; }
</style>
