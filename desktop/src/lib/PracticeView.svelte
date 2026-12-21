<script>
  /**
   * PracticeView.svelte — Calm Expedition Hub, Branch Explorer & Anki Deck Studio.
   *
   * Consolidates practice around 3 clear modes:
   *   1. `Expedition` (default): Duolingo-style 10-step sessions driven by Anki `.apkg`/`.csv`
   *      decks (anchored by your active course lessons) + base course gap fills, with a
   *      Branch Explorer grid to pick what excites you.
   *   2. `Conversations`: Character-led dialogue beats & Pronunciation Trainer (under Languages).
   *   3. `Decks & Coach`: Native `.apkg`/`.csv` importer, Downloads auto-discovery, Open Catalog
   *      suggestions + opt-in auto-import toggle, "+ New Card", and Smart Coach.
   */
  import { onMount } from 'svelte';
  import {
    addCustomFlashcard,
    buildPracticeExpedition,
    getCartographyAtlasBranches,
    getDeckDiscoverySnapshot,
    getSmartCoachSnapshot,
    importLocalDeckPath,
    installOpenCatalogDeck,
    installOpenCommonsDeck,
    pickAndImportDeckFile,
    searchOpenAnkiCommons,
    updateUserPreferences
  } from './api.js';
  import ArcadeMinigames from './ArcadeMinigames.svelte';
  import DialogueBeatSandbox from './DialogueBeatSandbox.svelte';
  import ExpeditionPlayer from './ExpeditionPlayer.svelte';
  import ProsodyLabView from './ProsodyLabView.svelte';
  import SmartCoachView from './SmartCoachView.svelte';

  let {
    lociWorld = { characters: [], storyBeats: [] },
    nativeLanguage = 'en',
    practiceVoiceStyle = '',
    practiceVoiceSource = '',
    practiceOverrideInstructor = false,
    autoImportOpenDecks = false,
    pendingExpedition = null,
    onClearPendingExpedition = () => {},
    pendingArcade = null,
    onClearPendingArcade = () => {},
    pendingConversation = null,
    onClearPendingConversation = () => {},
    onAddSubject = null,
    onConfigUpdated = () => {},
    onStreakUpdated = () => {},
    onJumpToLesson = null
  } = $props();

  let practiceMode = $state('expedition'); // 'expedition' | 'arcade' | 'beats' | 'melody' | 'decks'
  let subjectWing = $state(''); // '' = All Charted, or UDC wing digit
  let activeSession = $state(null);
  let arcadeScope = $state(null);
  let initialScenarioId = $state('');
  let launching = $state(false);
  let statusNotice = $state('');
  let selectedCharIdx = $state(0);

  let atlasData = $state({ branches: [], totalChartedNodes: 0, recommendedDecks: [] });
  let discovery = $state({
    installedDecks: [],
    recommendedCatalog: [],
    relevantCatalog: [],
    extendedSubjectCatalog: [],
    activeSubjects: [],
    exploreSuggestions: [],
    allCatalog: [],
    localDownloadsApkg: []
  });
  let coachSnapshot = $state(null);
  let busyDeckId = $state('');

  // "See More for Your Subject" inline explorer state
  let showMoreForSubject = $state(false);
  let selectedSubjectUdc = $state('');
  let moreTab = $state('extended'); // 'extended' | 'commons'
  let moreQuery = $state('');
  let moreCommonsHits = $state([]);
  let moreCommonsLoading = $state(false);
  let moreCommonsError = $state('');
  let moreCommonsSeq = 0;

  const activeSubjectsList = $derived(discovery.activeSubjects || []);
  const activeExplorerSubject = $derived(
    activeSubjectsList.find((s) => s.udcCode === selectedSubjectUdc) || activeSubjectsList[0] || null
  );
  const filteredExtendedCatalog = $derived.by(() => {
    const ext = discovery.extendedSubjectCatalog || [];
    if (!activeExplorerSubject) return ext;
    const targetPrefix = activeExplorerSubject.udcCode.startsWith('811.')
      ? activeExplorerSubject.udcCode
      : activeExplorerSubject.udcCode.split('.')[0];
    return ext.filter((d) => {
      const code = String(d.udcCode || '');
      if (activeExplorerSubject.udcCode.startsWith('811.')) {
        return code.startsWith(targetPrefix) || targetPrefix.startsWith(code);
      }
      return code.startsWith(targetPrefix);
    });
  });

  // Inline "+ New Card" form
  let showAddForm = $state(false);
  let newDeckTitle = $state('My Study Deck');
  let newFront = $state('');
  let newBack = $state('');
  let newNotes = $state('');

  const SUBJECT_PILLS = [
    { id: '', label: '🧭 All Charted' },
    { id: '8', label: '🗣️ Languages' },
    { id: '0', label: '🧊 Computing & 3D' },
    { id: '7', label: '🎬 Arts & Film' },
    { id: '5', label: '🔬 Science' },
    { id: '6', label: '🛠️ Tech & Health' },
    { id: '9', label: '🏛️ History & Geo' },
    { id: '2', label: '🪷 Religions' }
  ];

  const characters = $derived(
    lociWorld.characters && lociWorld.characters.length > 0
      ? lociWorld.characters
      : [{ name: 'Marta', role: 'Bakery Owner', greeting: 'Ready to explore a trail?' }]
  );
  const companion = $derived(characters[selectedCharIdx] || characters[0]);

  const wingForBeats = $derived(
    subjectWing === '8' ? 'languages' : subjectWing === '0' ? 'computing' : subjectWing === '7' ? 'arts' : 'all'
  );

  const visibleBranches = $derived((atlasData.branches || []).slice(0, 9));

  let branchFetchSeq = 0;

  async function refreshBranches() {
    const seq = ++branchFetchSeq;
    const br = await getCartographyAtlasBranches(subjectWing || null).catch(() => null);
    if (br && seq === branchFetchSeq) atlasData = br;
  }

  async function refreshDiscovery() {
    const disc = await getDeckDiscoverySnapshot().catch(() => null);
    if (disc) discovery = disc;
  }

  async function refreshHub() {
    await Promise.all([refreshBranches(), refreshDiscovery()]);
  }

  $effect(() => {
    subjectWing;
    refreshBranches();
  });

  // Launch an Expedition immediately if requested from the 2D Cartography Atlas!
  $effect(() => {
    if (pendingExpedition) {
      const opts = pendingExpedition;
      onClearPendingExpedition();
      launchExpedition(opts);
    }
  });

  // Launch an Arcade minigame immediately if requested from Concept Map or Onboarding!
  $effect(() => {
    if (pendingArcade) {
      const opts = pendingArcade;
      onClearPendingArcade();
      activeSession = null;
      arcadeScope = opts;
      practiceMode = 'arcade';
    }
  });

  // Open Conversations pre-selected to a lesson scenario when launched from a lesson header.
  $effect(() => {
    if (pendingConversation) {
      const opts = pendingConversation;
      onClearPendingConversation();
      activeSession = null;
      initialScenarioId = opts.scenarioId || '';
      if (opts.udcWing === '8' || opts.subjectWing === 'languages') {
        subjectWing = '8';
      }
      practiceMode = 'beats';
    }
  });

  async function launchExpedition(opts = {}) {
    launching = true;
    statusNotice = '';
    try {
      const session = await buildPracticeExpedition({
        udcWing: opts.udcWing ?? (subjectWing || null),
        courseId: opts.courseId || null,
        branchId: opts.branchId || null,
        deckId: opts.deckId || null,
        maxSteps: 10
      });
      if (!session || !session.steps || session.steps.length === 0) {
        statusNotice = 'No cards or quizzes ready on this branch yet — import an Anki .apkg deck below or archive a lesson!';
      } else {
        practiceMode = 'expedition';
        activeSession = session;
      }
    } catch (err) {
      statusNotice = `Could not start expedition: ${err}`;
    } finally {
      launching = false;
    }
  }

  async function handleImportDialog() {
    statusNotice = '';
    try {
      const res = await pickAndImportDeckFile();
      if (!res) return;
      statusNotice = `Imported ${res.importedCount} card(s) into "${res.deckTitle}" (${res.totalCardsInDeck} total)!`;
      await refreshHub();
    } catch (err) {
      statusNotice = `Import failed: ${err}`;
    }
  }

  async function handleImportLocal(path) {
    busyDeckId = path;
    statusNotice = '';
    try {
      const res = await importLocalDeckPath(path);
      if (res) statusNotice = `Imported ${res.importedCount} card(s) into "${res.deckTitle}"!`;
      await refreshHub();
    } catch (err) {
      statusNotice = `Import failed: ${err}`;
    } finally {
      busyDeckId = '';
    }
  }

  async function handleInstallCatalog(deckId) {
    busyDeckId = deckId;
    statusNotice = '';
    try {
      const res = await installOpenCatalogDeck(deckId);
      if (res) statusNotice = `Added ${res.importedCount} card(s) from "${res.deckTitle}"!`;
      await refreshHub();
    } catch (err) {
      statusNotice = String(err);
    } finally {
      busyDeckId = '';
    }
  }

  async function runSubjectCommonsSearch(explicitQuery = null, subj = null) {
    const target = subj || activeExplorerSubject;
    if (!target) return;
    const seq = ++moreCommonsSeq;
    moreCommonsLoading = true;
    moreCommonsError = '';
    try {
      const q = explicitQuery !== null ? explicitQuery : moreQuery;
      const hits = await searchOpenAnkiCommons({
        query: q.trim(),
        udcCode: target.udcCode,
        udcLabel: target.label
      });
      if (seq !== moreCommonsSeq) return;
      moreCommonsHits = Array.isArray(hits) ? hits : [];
    } catch (err) {
      if (seq !== moreCommonsSeq) return;
      moreCommonsHits = [];
      moreCommonsError = String(err || 'Open Anki Commons search is unavailable offline right now.');
    } finally {
      if (seq === moreCommonsSeq) moreCommonsLoading = false;
    }
  }

  function openMoreForSubject(subjUdc = null) {
    if (subjUdc) selectedSubjectUdc = subjUdc;
    else if (!selectedSubjectUdc && activeSubjectsList[0]) selectedSubjectUdc = activeSubjectsList[0].udcCode;
    showMoreForSubject = true;
    moreTab = filteredExtendedCatalog.length > 0 ? 'extended' : 'commons';
    if (moreCommonsHits.length === 0) {
      runSubjectCommonsSearch('', activeExplorerSubject);
    }
  }

  async function handleInstallCommonsHit(hit) {
    busyDeckId = hit.id;
    statusNotice = '';
    try {
      const targetUdc = activeExplorerSubject ? activeExplorerSubject.udcCode : (hit.udcCode || null);
      const res = await installOpenCommonsDeck({
        repoFullName: hit.repoFullName,
        title: hit.title,
        udcCode: targetUdc,
        license: hit.license
      });
      if (res) {
        statusNotice = `Added ${res.importedCount} card(s) from "${res.deckTitle}"!`;
        moreCommonsHits = moreCommonsHits.map((h) =>
          h.id === hit.id ? { ...h, installed: true, cachedInP2p: true } : h
        );
        await refreshHub();
      }
    } catch (err) {
      statusNotice = String(err);
    } finally {
      busyDeckId = '';
    }
  }

  async function handleToggleAutoDecks(e) {
    const updated = await updateUserPreferences({ autoImportOpenDecks: e.currentTarget.checked }).catch(() => null);
    if (updated) onConfigUpdated(updated);
  }

  async function handleAddCard(event) {
    event.preventDefault();
    if (!newFront.trim() || !newBack.trim()) return;
    try {
      const count = await addCustomFlashcard(
        newDeckTitle.trim() || 'My Study Deck',
        newFront.trim(),
        newBack.trim(),
        newNotes.trim()
      );
      statusNotice = `Saved card to "${newDeckTitle.trim() || 'My Study Deck'}" (${count} total).`;
      newFront = '';
      newBack = '';
      newNotes = '';
      showAddForm = false;
      await refreshHub();
    } catch (err) {
      statusNotice = `Could not save card: ${err}`;
    }
  }

  onMount(() => {
    refreshDiscovery();
    getSmartCoachSnapshot(false)
      .then((snap) => { if (snap) coachSnapshot = snap; })
      .catch(() => {});
  });
</script>

<div class="practice-wrap" class:wide={practiceMode === 'arcade'}>
  {#if activeSession}
    <ExpeditionPlayer
      session={activeSession}
      {companion}
      {practiceVoiceStyle}
      onExit={() => {
        activeSession = null;
        refreshHub();
      }}
      onStartAnother={() => launchExpedition({ udcWing: activeSession?.udcWing || null })}
      {onStreakUpdated}
    />
  {:else}
    <div class="muted" style="font-size:0.84rem;padding:0.1rem 0.15rem 0;">
      Spaced-repetition daily review, freeform conversations, Anki deck studio &amp; Arcade across everything you&apos;ve unlocked in your courses.
    </div>
    <!-- Calm 3-Mode Studio Bar -->
    <div class="practice-unified-bar">
      <div class="practice-mode-bar">
        <button
          type="button"
          class={practiceMode === 'expedition' ? 'small' : 'secondary small'}
          onclick={() => (practiceMode = 'expedition')}
        >
          ⚡ Expedition
        </button>
        <button
          type="button"
          class={practiceMode === 'arcade' ? 'small' : 'secondary small'}
          onclick={() => {
            arcadeScope = { udcWing: subjectWing || null };
            practiceMode = 'arcade';
          }}
        >
          🕹️ Arcade
        </button>
        <button
          type="button"
          class={practiceMode === 'beats' ? 'small' : 'secondary small'}
          onclick={() => (practiceMode = 'beats')}
        >
          💬 Conversations
        </button>
        <button
          type="button"
          class={practiceMode === 'decks' ? 'small' : 'secondary small'}
          onclick={() => (practiceMode = 'decks')}
        >
          🗂 Decks &amp; Coach
        </button>
      </div>

      <div class="companion-pill">
        <div class="avatar-sm">{companion.name.slice(0, 1)}</div>
        {#if characters.length > 1}
          <select class="char-select" aria-label="Choose Loci Companion" bind:value={selectedCharIdx}>
            {#each characters as ch, i}
              <option value={i}>{ch.name}</option>
            {/each}
          </select>
        {:else}
          <strong style="font-size:0.84rem;">{companion.name}</strong>
        {/if}
      </div>
    </div>

    <!-- Subject Filter Pills (Pronunciation nested strictly under Languages) -->
    <div class="subject-row">
      <div class="wing-pills">
        {#each SUBJECT_PILLS as pill (pill.id)}
          <button
            type="button"
            class={subjectWing === pill.id ? 'wing-pill active' : 'wing-pill'}
            onclick={() => {
              subjectWing = pill.id;
              if (pill.id !== '8' && practiceMode === 'melody') practiceMode = 'expedition';
            }}
          >
            {pill.label}
          </button>
        {/each}
      </div>
      {#if subjectWing === '8'}
        <button
          type="button"
          class={practiceMode === 'melody' ? 'small' : 'secondary small'}
          onclick={() => (practiceMode = practiceMode === 'melody' ? 'expedition' : 'melody')}
        >
          🎙 Pronunciation Trainer
        </button>
      {/if}
      {#if onAddSubject}
        <button type="button" class="small" onclick={onAddSubject}>
          + Add Subject
        </button>
      {/if}
    </div>

    {#if statusNotice}
      <div class="card notice-banner">{statusNotice}</div>
    {/if}

    {#if practiceMode === 'arcade'}
      <ArcadeMinigames
        initialScope={arcadeScope}
        {practiceVoiceStyle}
        {onStreakUpdated}
        onExit={() => (practiceMode = 'expedition')}
      />
    {:else if practiceMode === 'beats'}
      <DialogueBeatSandbox
        {lociWorld}
        {nativeLanguage}
        {onStreakUpdated}
        {onJumpToLesson}
        {initialScenarioId}
        subjectFilter={wingForBeats}
      />
    {:else if practiceMode === 'melody' && subjectWing === '8'}
      <ProsodyLabView
        characters={lociWorld?.characters || []}
        {nativeLanguage}
        {practiceVoiceStyle}
        {practiceVoiceSource}
        {practiceOverrideInstructor}
        {onConfigUpdated}
        {onStreakUpdated}
        {onJumpToLesson}
      />
    {:else if practiceMode === 'decks'}
      <!-- Full Anki .apkg / .csv Importer, Auto-Fetch Toggle & Open Catalog -->
      <section class="card deck-mgr">
        <div class="mgr-head">
          <div>
            <h3>Anki Decks &amp; Smart Discovery</h3>
            <p class="muted" style="margin:0.2rem 0 0;">
              Drop in native <code>.apkg</code> / <code>.colpkg</code> packages (with audio, images, clozes &amp; subdecks) or <code>.csv</code>/<code>.txt</code> exports.
            </p>
          </div>
          <div class="mgr-actions">
            {#if onAddSubject}
              <button type="button" class="small" onclick={onAddSubject}>+ Add Subject</button>
            {/if}
            <button type="button" class="secondary small" onclick={handleImportDialog}>Import .apkg / deck.json…</button>
            <button type="button" class="secondary small" onclick={() => (showAddForm = !showAddForm)}>
              {showAddForm ? 'Close' : '+ New Card'}
            </button>
          </div>
        </div>

        <label class="auto-deck-toggle">
          <input type="checkbox" checked={autoImportOpenDecks} onchange={handleToggleAutoDecks} />
          <span>Automatically suggest &amp; fetch open-licensed decks for new courses</span>
        </label>

        {#if showAddForm}
          <form class="add-form" onsubmit={handleAddCard}>
            <input type="text" bind:value={newDeckTitle} placeholder="Deck name" required />
            <textarea rows="2" bind:value={newFront} placeholder="Front (prompt)" required></textarea>
            <textarea rows="2" bind:value={newBack} placeholder="Back (answer)" required></textarea>
            <input type="text" bind:value={newNotes} placeholder="Notes (optional)" />
            <div style="display:flex;gap:0.5rem;">
              <button type="submit" class="small">Save Card</button>
              <button type="button" class="secondary small" onclick={() => (showAddForm = false)}>Cancel</button>
            </div>
          </form>
        {/if}

        {#if discovery.localDownloadsApkg && discovery.localDownloadsApkg.some((d) => !d.alreadyImported)}
          <div class="sub-section">
            <div class="sub-title">Found in Downloads (1-Click Import)</div>
            <div class="deck-grid">
              {#each discovery.localDownloadsApkg.filter((d) => !d.alreadyImported) as local (local.filePath)}
                <div class="deck-card">
                  <strong>{local.suggestedTitle}</strong>
                  <div class="muted tiny">{local.fileName} · {(local.sizeBytes / (1024 * 1024)).toFixed(1)} MB</div>
                  <button
                    type="button"
                    class="small"
                    disabled={busyDeckId === local.filePath}
                    onclick={() => handleImportLocal(local.filePath)}
                  >
                    {busyDeckId === local.filePath ? 'Importing…' : 'Import Now'}
                  </button>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if discovery.installedDecks && discovery.installedDecks.length > 0}
          <div class="sub-section">
            <div class="sub-title">Installed Decks ({discovery.installedDecks.length})</div>
            <div class="deck-grid">
              {#each discovery.installedDecks as d (d.id)}
                <div class="deck-card">
                  <strong>{d.title}</strong>
                  <div class="muted tiny">
                    {d.cardCount} cards · UDC {d.udcCode}
                    {#if d.audioCards > 0} · 🔊 {d.audioCards}{/if}
                    {#if d.imageCards > 0} · 🖼 {d.imageCards}{/if}
                  </div>
                  <button
                    type="button"
                    class="secondary small"
                    onclick={() => launchExpedition({ deckId: d.id, udcWing: String(d.udcCode || '').slice(0, 1) })}
                  >
                    ⚡ Practice Deck
                  </button>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if (discovery.relevantCatalog && discovery.relevantCatalog.length > 0) || activeSubjectsList.length > 0}
          <div class="sub-section">
            <div class="sub-title">Relevant Decks for Your Current Subjects</div>
            <div class="deck-grid">
              {#each discovery.relevantCatalog || [] as cat (cat.id)}
                <div class="deck-card">
                  <strong>{cat.title}</strong>
                  <div class="muted tiny">
                    {cat.estimatedCards} cards · {cat.license} · UDC {cat.udcCode}
                    {#if cat.level} · {cat.level}{/if}
                  </div>
                  {#if cat.relevanceReason}
                    <div class="badge ok" style="align-self:flex-start;">{cat.relevanceReason}</div>
                  {:else if cat.matchedCourseTitles && cat.matchedCourseTitles.length > 0}
                    <div class="badge ok" style="align-self:flex-start;">Matches {cat.matchedCourseTitles[0]}</div>
                  {/if}
                  <button
                    type="button"
                    class={cat.installed ? 'secondary small' : 'small'}
                    disabled={cat.installed || busyDeckId === cat.id}
                    onclick={() => handleInstallCatalog(cat.id)}
                  >
                    {cat.installed ? 'Installed' : busyDeckId === cat.id ? 'Fetching…' : 'Add Deck'}
                  </button>
                </div>
              {/each}

              {#if activeSubjectsList.length > 0}
                <button
                  type="button"
                  class="deck-card see-more-card"
                  onclick={() => {
                    if (showMoreForSubject) showMoreForSubject = false;
                    else openMoreForSubject();
                  }}
                >
                  <strong>{showMoreForSubject ? 'Hide Extra Subject Decks' : 'See Others for Your Subject →'}</strong>
                  <div class="muted tiny">
                    {activeExplorerSubject ? `More ${activeExplorerSubject.label} decks` : 'Next levels & deeper topics'}
                    {#if (discovery.extendedSubjectCatalog || []).length > 0}
                      · {(discovery.extendedSubjectCatalog || []).length} more ready
                    {/if}
                  </div>
                  <span class="badge" style="align-self:flex-start;">Next levels &amp; Open Commons</span>
                </button>
              {/if}
            </div>

            {#if showMoreForSubject && activeExplorerSubject}
              <div class="more-subject-panel">
                <div class="more-head">
                  <div style="display:flex;flex-wrap:wrap;gap:0.35rem;align-items:center;">
                    {#each activeSubjectsList as subj (subj.udcCode)}
                      <button
                        type="button"
                        class={activeExplorerSubject.udcCode === subj.udcCode ? 'wing-pill active' : 'wing-pill'}
                        onclick={() => {
                          selectedSubjectUdc = subj.udcCode;
                          runSubjectCommonsSearch(moreQuery, subj);
                        }}
                      >
                        {subj.label}
                      </button>
                    {/each}
                  </div>
                  <div style="display:flex;gap:0.35rem;flex-wrap:wrap;">
                    <button type="button" class={moreTab === 'extended' ? 'small' : 'secondary small'} onclick={() => (moreTab = 'extended')}>
                      Next Level &amp; Extended ({filteredExtendedCatalog.length})
                    </button>
                    <button
                      type="button"
                      class={moreTab === 'commons' ? 'small' : 'secondary small'}
                      onclick={() => {
                        moreTab = 'commons';
                        if (moreCommonsHits.length === 0) runSubjectCommonsSearch(moreQuery, activeExplorerSubject);
                      }}
                    >
                      Community Commons
                    </button>
                    {#if onAddSubject}
                      <button type="button" class="secondary small" onclick={onAddSubject}>Browse All Subjects</button>
                    {/if}
                  </div>
                </div>

                {#if moreTab === 'extended'}
                  {#if filteredExtendedCatalog.length > 0}
                    <div class="deck-grid">
                      {#each filteredExtendedCatalog as cat (cat.id)}
                        <div class="deck-card">
                          <strong>{cat.title}</strong>
                          <div class="muted tiny">
                            {cat.estimatedCards} cards · {cat.license} · UDC {cat.udcCode}
                            {#if cat.level} · {cat.level}{/if}
                          </div>
                          {#if cat.relevanceReason}
                            <div class="badge" style="align-self:flex-start;">{cat.relevanceReason}</div>
                          {/if}
                          <button
                            type="button"
                            class={cat.installed ? 'secondary small' : 'small'}
                            disabled={cat.installed || busyDeckId === cat.id}
                            onclick={() => handleInstallCatalog(cat.id)}
                          >
                            {cat.installed ? 'Installed' : busyDeckId === cat.id ? 'Fetching…' : 'Add Deck'}
                          </button>
                        </div>
                      {/each}
                    </div>
                  {:else}
                    <div class="muted tiny">
                      All curated decks for <strong>{activeExplorerSubject.label}</strong> are already shown or installed. Try <strong>Community Commons</strong> to search further!
                    </div>
                  {/if}
                {:else}
                  <form
                    class="more-search-row"
                    onsubmit={(e) => {
                      e.preventDefault();
                      runSubjectCommonsSearch(moreQuery, activeExplorerSubject);
                    }}
                  >
                    <input
                      type="text"
                      bind:value={moreQuery}
                      placeholder={`Search more ${activeExplorerSubject.label} decks (GitHub & Codeberg)…`}
                    />
                    <button type="submit" class="small" disabled={moreCommonsLoading}>
                      {moreCommonsLoading ? 'Searching…' : 'Search'}
                    </button>
                  </form>
                  {#if moreCommonsError}
                    <div class="muted tiny">{moreCommonsError}</div>
                  {:else if moreCommonsLoading}
                    <div class="muted tiny">Searching Open Anki Commons for {activeExplorerSubject.label}…</div>
                  {:else if moreCommonsHits.length > 0}
                    <div class="deck-grid">
                      {#each moreCommonsHits as hit (hit.id)}
                        <div class="deck-card">
                          <strong>{hit.title}</strong>
                          <div class="muted tiny">{hit.license} · {hit.stars ?? 0} ★</div>
                          {#if hit.description}
                            <div class="muted tiny">{hit.description}</div>
                          {/if}
                          <button
                            type="button"
                            class={hit.installed ? 'secondary small' : 'small'}
                            disabled={hit.installed || busyDeckId === hit.id}
                            onclick={() => handleInstallCommonsHit(hit)}
                          >
                            {hit.installed ? 'Installed' : busyDeckId === hit.id ? 'Fetching…' : 'Add Deck'}
                          </button>
                        </div>
                      {/each}
                    </div>
                  {:else}
                    <div class="muted tiny">No extra open decks matched that search yet. Try a broader term or paste a GitHub/Codeberg repo name.</div>
                  {/if}
                {/if}
              </div>
            {/if}
          </div>
        {:else if onAddSubject}
          <div class="sub-section">
            <div class="muted tiny">
              No additional matching decks for your current subjects right now. Explore new subjects or search Open Anki Commons anytime with <strong>+ Add Subject</strong> above.
            </div>
          </div>
        {/if}
      </section>

      <SmartCoachView
        {onJumpToLesson}
        initialSnapshot={coachSnapshot}
        onSnapshotUpdated={(snap) => (coachSnapshot = snap)}
      />
    {:else}
      <!-- DEFAULT EXPEDITION LOBBY -->
      <section class="card hero-exp">
        <div>
          <div class="hero-kicker">Interactive Mixed Session</div>
          <h2>Start a 10-Step Expedition</h2>
          <p class="muted" style="margin:0.25rem 0 0;">
            Blends matching pairs, word banks, bucket sorting, audio dictation, and speaking drills — led by your Anki decks and filled seamlessly from your courses.
          </p>
        </div>
        <button type="button" disabled={launching} onclick={() => launchExpedition({})}>
          {launching ? 'Charting Trail…' : 'Start Expedition ⚡'}
        </button>
      </section>

      <!-- Suggested Local / Open Decks Banner (non-intrusive) -->
      {#if (discovery.localDownloadsApkg || []).some((d) => !d.alreadyImported) || (discovery.recommendedCatalog || []).length > 0}
        <section class="card suggest-strip">
          <div class="suggest-head">
            <strong>Suggested Decks for What You’re Learning</strong>
            <button type="button" class="secondary small" onclick={handleImportDialog}>Import .apkg / .csv…</button>
          </div>
          <div class="suggest-chips">
            {#each (discovery.localDownloadsApkg || []).filter((d) => !d.alreadyImported).slice(0, 2) as local (local.filePath)}
              <button
                type="button"
                class="secondary small"
                disabled={busyDeckId === local.filePath}
                onclick={() => handleImportLocal(local.filePath)}
              >
                📥 Import "{local.suggestedTitle}"
              </button>
            {/each}
            {#each (discovery.recommendedCatalog || []).slice(0, 2) as cat (cat.id)}
              <button
                type="button"
                class="secondary small"
                disabled={busyDeckId === cat.id}
                onclick={() => handleInstallCatalog(cat.id)}
              >
                + {cat.title}
              </button>
            {/each}
            {#if activeSubjectsList.length > 0}
              <button
                type="button"
                class="secondary small"
                onclick={() => {
                  practiceMode = 'decks';
                  openMoreForSubject();
                }}
              >
                See more for your subject →
              </button>
            {/if}
          </div>
        </section>
      {/if}

      <!-- Branch Explorer Grid -->
      <div class="branch-grid-head">
        <h3>Choose a Branch to Explore</h3>
        <button type="button" class="secondary small" onclick={() => (practiceMode = 'decks')}>
          Manage Decks ({(discovery.installedDecks || []).length})
        </button>
      </div>

      {#if visibleBranches.length === 0}
        <div class="card">
          <h4>Ready to map your first branch</h4>
          <p class="muted">
            Import any Anki <code>.apkg</code> / <code>.csv</code> deck or archive a course lesson, then launch an interactive Expedition!
          </p>
          <button type="button" onclick={handleImportDialog}>Import Anki .apkg / .csv…</button>
        </div>
      {:else}
        <div class="branch-grid">
          {#each visibleBranches as br (br.id)}
            <button
              type="button"
              class="card branch-card"
              onclick={() => launchExpedition({
                udcWing: String(br.udcCode || '').slice(0, 1),
                courseId: br.parentCourseId || null,
                branchId: br.id,
                deckId: br.kind === 'deck' ? br.id.replace(/^deck:/, '').split(':')[0] : null
              })}
            >
              <div class="bc-top">
                <span class="bc-icon">{br.icon}</span>
                <span class="badge">{br.masteryPct}%</span>
              </div>
              <strong class="bc-title">{br.title}</strong>
              <span class="muted tiny">{br.subtitle}</span>
              <div class="bc-bar"><div class="bc-fill" style={`width:${br.masteryPct}%`}></div></div>
            </button>
          {/each}
        </div>
      {/if}
    {/if}
  {/if}
</div>

<style>
  .practice-wrap { max-width: 900px; margin: 0 auto; }
  .practice-wrap.wide { max-width: 1320px; }
  .practice-unified-bar { display: flex; justify-content: space-between; align-items: center; gap: 0.75rem; flex-wrap: wrap; margin-bottom: 0.65rem; }
  .practice-mode-bar { display: inline-flex; flex-wrap: wrap; gap: 0.3rem; padding: 0.22rem; border-radius: 10px; border: 1px solid var(--border); background: var(--card); }
  .companion-pill { display: inline-flex; align-items: center; gap: 0.4rem; padding: 0.24rem 0.55rem; border-radius: 999px; border: 1px solid var(--border); background: var(--card); }
  .avatar-sm { width: 24px; height: 24px; border-radius: 50%; background: var(--accent-strong); color: #fff; font-size: 0.76rem; font-weight: 800; display: grid; place-items: center; }
  .char-select { background: transparent; color: var(--text); border: none; font-size: 0.84rem; }
  .subject-row { display: flex; justify-content: space-between; align-items: center; gap: 0.6rem; flex-wrap: wrap; margin-bottom: 0.9rem; }
  .wing-pills { display: flex; flex-wrap: wrap; gap: 0.32rem; }
  .wing-pill { background: var(--card); color: var(--muted); border: 1px solid var(--border); box-shadow: none; border-radius: 999px; padding: 0.24rem 0.65rem; font-size: 0.78rem; font-weight: 600; }
  .wing-pill.active { color: var(--text); border-color: var(--cyan); background: rgba(23, 232, 226, 0.12); }
  .notice-banner { border-left: 4px solid var(--cyan); padding: 0.75rem 1rem; font-size: 0.88rem; }

  .hero-exp { display: flex; justify-content: space-between; align-items: center; gap: 1rem; flex-wrap: wrap; border-color: var(--border-glow); background: linear-gradient(135deg, rgba(23, 232, 226, 0.1), rgba(204, 0, 255, 0.08)); }
  .hero-kicker { font-size: 0.74rem; font-weight: 800; letter-spacing: 0.08em; text-transform: uppercase; color: var(--cyan); margin-bottom: 0.25rem; }
  .hero-exp h2 { margin: 0; font-size: 1.38rem; }

  .suggest-strip { display: flex; flex-direction: column; gap: 0.55rem; padding: 0.9rem 1.1rem; }
  .suggest-head { display: flex; justify-content: space-between; align-items: center; gap: 0.5rem; flex-wrap: wrap; font-size: 0.9rem; }
  .suggest-chips { display: flex; flex-wrap: wrap; gap: 0.45rem; }

  .branch-grid-head { display: flex; justify-content: space-between; align-items: center; margin: 1.1rem 0 0.6rem; }
  .branch-grid-head h3 { margin: 0; font-size: 1.05rem; }
  .branch-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(235px, 1fr)); gap: 0.75rem; }
  .branch-card { display: flex; flex-direction: column; align-items: stretch; gap: 0.35rem; text-align: left; color: var(--text); margin-bottom: 0; padding: 1rem; box-shadow: none; }
  .branch-card:hover { border-color: var(--cyan); }
  .bc-top { display: flex; justify-content: space-between; align-items: center; }
  .bc-icon { font-size: 1.25rem; }
  .bc-title { font-size: 0.98rem; }
  .bc-bar { height: 5px; border-radius: 999px; background: rgba(154, 134, 224, 0.2); overflow: hidden; margin-top: 0.35rem; }
  .bc-fill { height: 100%; border-radius: 999px; background: linear-gradient(90deg, #17e8e2, #f42eb1); }

  .deck-mgr { display: flex; flex-direction: column; gap: 0.95rem; }
  .mgr-head { display: flex; justify-content: space-between; align-items: flex-start; gap: 1rem; flex-wrap: wrap; }
  .mgr-head h3 { margin: 0; }
  .mgr-actions { display: flex; gap: 0.45rem; flex-wrap: wrap; }
  .auto-deck-toggle { display: inline-flex; align-items: center; gap: 0.5rem; font-size: 0.86rem; cursor: pointer; }
  .add-form { display: flex; flex-direction: column; gap: 0.5rem; padding: 0.85rem; border-radius: 10px; border: 1px solid var(--border); background: var(--bg); }
  .add-form input, .add-form textarea { width: 100%; padding: 0.5rem 0.65rem; border-radius: 7px; border: 1px solid var(--border); background: var(--card-solid); color: var(--text); font-family: inherit; }
  .sub-section { display: flex; flex-direction: column; gap: 0.45rem; }
  .sub-title { font-size: 0.74rem; font-weight: 800; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); }
  .deck-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(230px, 1fr)); gap: 0.6rem; }
  .deck-card { display: flex; flex-direction: column; gap: 0.35rem; padding: 0.8rem; border-radius: 10px; border: 1px solid var(--border); background: var(--bg); }
  .see-more-card { text-align: left; justify-content: center; border-style: dashed; border-color: rgba(23, 232, 226, 0.45); background: rgba(23, 232, 226, 0.05); color: var(--text); cursor: pointer; box-shadow: none; }
  .see-more-card:hover { border-color: var(--cyan); background: rgba(23, 232, 226, 0.11); }
  .more-subject-panel { display: flex; flex-direction: column; gap: 0.7rem; padding: 0.9rem; border-radius: 11px; border: 1px solid rgba(23, 232, 226, 0.28); background: rgba(14, 10, 28, 0.55); margin-top: 0.35rem; }
  .more-head { display: flex; justify-content: space-between; align-items: center; gap: 0.5rem; flex-wrap: wrap; }
  .more-search-row { display: flex; gap: 0.45rem; flex-wrap: wrap; }
  .more-search-row input { flex: 1; min-width: 220px; padding: 0.45rem 0.65rem; border-radius: 8px; border: 1px solid var(--border); background: var(--card-solid); color: var(--text); font-family: inherit; }
  .tiny { font-size: 0.78rem; }
</style>
