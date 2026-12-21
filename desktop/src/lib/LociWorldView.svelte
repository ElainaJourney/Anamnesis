<script>
  /**
   * LociWorldView.svelte — Human-Authored *Loci* World Hub, Tool Plugins & Godot Bridge.
   *
   * Displays characters, locations, and story beats directly from `world/loci/*.md`
   * (zero AI-generated art or lore!) plus on-demand open-source Tool Plugins
   * (zero pre-installed bloat; courses share installed toolkits & companion bridges).
   */
  import { onMount } from 'svelte';
  import {
    getPluginRegistry,
    getSituationalAtlas,
    installToolPlugin,
    installCoursePlugin,
    uninstallToolPlugin
  } from './api.js';

  let {
    lociWorld = { characters: [], locations: [], storyBeats: [], vaultPath: '' },
    streak = { currentStreak: 0, completedLessonsCount: 0 },
    onJumpToLesson = null
  } = $props();

  let worldTab = $state('places'); // 'places' | 'lore' | 'plugins'
  let sitAtlas = $state({ levelFilter: null, totalMappedLessons: 0, totalMappedClips: 0, places: [] });
  let sitLevelFilter = $state('all');
  let selectedPlaceId = $state('grocery_store');
  let sitLoading = $state(false);

  const LEVEL_FILTERS = ['all', 'A1', 'A2', 'B1', 'B2+'];
  const activePlace = $derived(
    (sitAtlas.places || []).find((p) => p.id === selectedPlaceId) || (sitAtlas.places && sitAtlas.places[0]) || null
  );

  function fmtSec(sec) {
    const s = Math.max(0, Math.floor(sec || 0));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  }

  function placeShortName(id) {
    const found = (sitAtlas.places || []).find((p) => p.id === id);
    return found ? `${found.icon} ${found.title}` : id.replace(/_/g, ' ');
  }

  async function refreshSituations() {
    sitLoading = true;
    try {
      const res = await getSituationalAtlas(sitLevelFilter === 'all' ? null : sitLevelFilter).catch(() => null);
      if (res) {
        sitAtlas = res;
        if (res.places && res.places.length > 0 && !res.places.some((p) => p.id === selectedPlaceId)) {
          const withItems = res.places.find((p) => p.totalItems > 0);
          selectedPlaceId = (withItems || res.places[0]).id;
        }
      }
    } finally {
      sitLoading = false;
    }
  }

  let pluginRegistry = $state({ pluginsRoot: '', installed: [], catalog: [], missingDependencies: [] });
  let pluginBusyId = $state('');
  let pluginStatusMsg = $state('');
  let pluginCategory = $state('all');
  let pluginSearch = $state('');

  const PLUGIN_CATEGORIES = [
    { id: 'all', label: 'All Tools' },
    { id: 'installed', label: 'Installed' },
    { id: '3d-creative', label: '3D & Art' },
    { id: 'engineering', label: 'Engineering & 3D Print' },
    { id: 'architecture', label: 'Architecture' },
    { id: 'sewing', label: 'Sewing & Patterns' },
    { id: 'music', label: 'Music' },
    { id: 'cartography', label: 'OSM Cartography' },
    { id: 'science', label: 'Science & Anatomy' },
    { id: 'code-media', label: 'Code, UI & Media' },
    { id: 'indexing-voice', label: 'Indexing & Voice' }
  ];

  const filteredPlugins = $derived.by(() => {
    const q = pluginSearch.trim().toLowerCase();
    return (pluginRegistry.catalog || []).filter((item) => {
      if (pluginCategory === 'installed' && !item.installed) return false;
      if (pluginCategory !== 'all' && pluginCategory !== 'installed' && item.manifest.category !== pluginCategory) {
        return false;
      }
      if (!q) return true;
      const hay = [
        item.manifest.name,
        item.manifest.toolApp,
        item.manifest.description,
        item.manifest.udcCode,
        ...(item.manifest.capabilities || []),
        ...(item.manifest.handoffFormats || [])
      ]
        .join(' ')
        .toLowerCase();
      return hay.includes(q);
    });
  });

  function shortToolLabel(pluginId) {
    const found = (pluginRegistry.catalog || []).find((c) => c.manifest.id === pluginId);
    return found ? found.manifest.toolApp || found.manifest.name : pluginId;
  }

  async function refreshPlugins() {
    const res = await getPluginRegistry().catch(() => null);
    if (res) pluginRegistry = res;
  }

  async function handleInstallCatalog(pluginId) {
    pluginBusyId = pluginId;
    pluginStatusMsg = '';
    try {
      const rec = await installToolPlugin(pluginId);
      pluginStatusMsg = rec
        ? `Installed ${rec.manifest.name} on demand into ${rec.installDir}.`
        : 'Plugin installed.';
      await refreshPlugins();
    } catch (err) {
      pluginStatusMsg = `Install failed: ${err}`;
    } finally {
      pluginBusyId = '';
    }
  }

  async function handleInstallFromCourse(courseId, pluginId) {
    pluginBusyId = pluginId;
    pluginStatusMsg = '';
    try {
      const rec = await installCoursePlugin(courseId, pluginId);
      pluginStatusMsg = rec
        ? `Promoted ${rec.manifest.name} from course '${courseId}' for shared & standalone use.`
        : 'Plugin promoted.';
      await refreshPlugins();
    } catch (err) {
      pluginStatusMsg = `Install failed: ${err}`;
    } finally {
      pluginBusyId = '';
    }
  }

  async function handleUninstall(pluginId) {
    pluginBusyId = pluginId;
    pluginStatusMsg = '';
    try {
      await uninstallToolPlugin(pluginId);
      pluginStatusMsg = `Removed plugin ${pluginId}.`;
      await refreshPlugins();
    } catch (err) {
      pluginStatusMsg = `Uninstall failed: ${err}`;
    } finally {
      pluginBusyId = '';
    }
  }

  onMount(() => {
    refreshPlugins();
    refreshSituations();
  });
</script>

<div class="loci-header">
  <div>
    <h2>World of Loci</h2>
  </div>
  <div class="world-tabs" role="tablist" aria-label="World view">
    <button
      type="button"
      class={worldTab === 'places' ? 'small' : 'secondary small'}
      onclick={() => (worldTab = 'places')}
    >
      📍 Places
    </button>
    <button
      type="button"
      class={worldTab === 'lore' ? 'small' : 'secondary small'}
      onclick={() => (worldTab = 'lore')}
    >
      🏛️ Lore Vault
    </button>
    <button
      type="button"
      class={worldTab === 'plugins' ? 'small' : 'secondary small'}
      onclick={() => (worldTab = 'plugins')}
    >
      🧰 Tool Plugins
    </button>
  </div>
</div>

{#if worldTab === 'places'}
  <section class="card places-card">
    <div class="places-toolbar">
      <div class="places-meta">
        <strong>Explore by Real-World Place</strong>
        <span class="muted" style="font-size:0.82rem;">
          {sitAtlas.totalMappedLessons} lesson(s) · {sitAtlas.totalMappedClips} audio/video clip(s) mapped across places (many-to-many).
        </span>
      </div>
      <div class="level-filter-row">
        {#each LEVEL_FILTERS as lvl}
          <button
            type="button"
            class={sitLevelFilter === lvl ? 'small' : 'secondary small'}
            onclick={() => {
              sitLevelFilter = lvl;
              refreshSituations();
            }}
          >
            {lvl === 'all' ? 'All Levels' : lvl}
          </button>
        {/each}
      </div>
    </div>

    <div class="place-chip-grid">
      {#each sitAtlas.places || [] as p (p.id)}
        <button
          type="button"
          class="place-chip"
          class:active={activePlace && activePlace.id === p.id}
          onclick={() => (selectedPlaceId = p.id)}
        >
          <span>{p.icon} {p.title}</span>
          <span class="muted" style="font-size:0.75rem;">{p.totalItems}</span>
        </button>
      {/each}
    </div>

    {#if sitLoading}
      <p class="muted">Mapping courses &amp; clips into places…</p>
    {:else if activePlace}
      <div class="active-place-panel">
        <div class="active-place-head">
          <div>
            <h3 style="margin:0;">{activePlace.icon} {activePlace.title}</h3>
            <div class="tag-row" style="margin-top:0.35rem;">
              {#if activePlace.parentPlace}
                <span class="badge">Inside {placeShortName(activePlace.parentPlace)}</span>
              {/if}
              {#each activePlace.linkedLociLocations || [] as locId}
                <span class="badge ok">📍 {locId}</span>
              {/each}
              {#each activePlace.facetLabels || [] as fl}
                <span class="badge">{fl}</span>
              {/each}
            </div>
          </div>
          <button type="button" class="secondary small" onclick={refreshSituations}>↻ Refresh</button>
        </div>

        {#if activePlace.totalItems === 0}
          <p class="muted" style="margin:0.75rem 0 0;">
            No archived lessons or clips match <strong>{activePlace.title}</strong> at this level filter yet.
            Add a course or run <strong>Library → Insights → Refresh Analysis</strong> to populate it automatically!
          </p>
        {:else}
          {#if activePlace.lessons.length > 0}
            <h4 class="sub-head">Lessons ({activePlace.lessons.length})</h4>
            <div class="sit-list">
              {#each activePlace.lessons as les}
                <div class="sit-row">
                  <div>
                    <div class="sit-title">
                      {les.primaryModality === 'audio' ? '🎧' : les.primaryModality === 'video' ? '🎬' : les.primaryModality === 'pdf' ? '📄' : '📝'}
                      {les.lessonTitle}
                      {#if les.level}<span class="badge">{les.level}</span>{/if}
                    </div>
                    <div class="muted" style="font-size:0.8rem;">
                      {les.courseTitle}
                      {#if les.alsoInPlaces && les.alsoInPlaces.length > 0}
                        · Also in: {les.alsoInPlaces.map(placeShortName).join(', ')}
                      {/if}
                    </div>
                  </div>
                  {#if onJumpToLesson}
                    <button
                      type="button"
                      class="small"
                      onclick={() =>
                        onJumpToLesson({
                          courseId: les.courseId,
                          moduleId: les.moduleId,
                          lessonId: les.lessonId,
                          startSec: null
                        })
                      }
                    >
                      {les.primaryModality === 'audio' ? 'Listen' : 'Open'}
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}

          {#if activePlace.clips.length > 0}
            <h4 class="sub-head">Timestamped Audio &amp; Video Clips ({activePlace.clips.length})</h4>
            <div class="sit-list">
              {#each activePlace.clips as cl}
                <div class="sit-row">
                  <div>
                    <div class="sit-title">
                      {cl.mediaKind === 'audio' ? '🎧' : '🎬'} "{cl.snippet}"
                    </div>
                    <div class="muted" style="font-size:0.8rem;">
                      {cl.courseTitle} · {cl.lessonTitle} @ {fmtSec(cl.startSec)}
                      {#if cl.alsoInPlaces && cl.alsoInPlaces.length > 0}
                        · Also in: {cl.alsoInPlaces.map(placeShortName).join(', ')}
                      {/if}
                    </div>
                  </div>
                  {#if onJumpToLesson}
                    <button
                      type="button"
                      class="secondary small"
                      onclick={() =>
                        onJumpToLesson({
                          courseId: cl.courseId,
                          moduleId: cl.moduleId,
                          lessonId: cl.lessonId,
                          startSec: cl.startSec
                        })
                      }
                    >
                      {cl.mediaKind === 'audio' ? '🎧' : '▶'} {fmtSec(cl.startSec)}
                    </button>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        {/if}
      </div>
    {/if}
  </section>
{:else if worldTab === 'lore'}
<div class="loci-grid">
  <section class="card">
    <h3>Companions ({lociWorld.characters.length})</h3>
    {#if lociWorld.characters.length === 0}
      <p class="muted">
        No characters authored yet. Open <code>world/loci</code> in Obsidian and create a note in
        <code>characters/</code> using the <code>_templates/character.md</code> template.
      </p>
    {:else}
      {#each lociWorld.characters as ch}
        <div class="entity">
          <div class="entity-top">
            <strong>{ch.name}</strong>
            {#if ch.role}<span class="badge">{ch.role}</span>{/if}
            {#each (ch.udcCodes || []) as code}
              <span class="badge ok">UDC {code}</span>
            {/each}
            {#if ch.status && ch.status !== 'canonical'}
              <span class="badge warn">{ch.status}</span>
            {/if}
          </div>
          {#if ch.greeting}
            <p class="muted">"{ch.greeting}"</p>
          {/if}
          {#if ch.knownConcepts && ch.knownConcepts.length > 0}
            <div class="tag-row">
              {#each ch.knownConcepts as concept}
                <span class="badge">{concept}</span>
              {/each}
            </div>
          {/if}
        </div>
      {/each}
    {/if}
  </section>

  <section class="card">
    <h3>Mapped Locations ({lociWorld.locations.length})</h3>
    {#if lociWorld.locations.length === 0}
      <p class="muted">
        No locations mapped yet. Create your first note in <code>locations/</code> using
        <code>_templates/location.md</code> (start with <code>map_depth: 0</code> for the central Library of Loci!).
      </p>
    {:else}
      {#each lociWorld.locations as loc}
        <div class="entity">
          <div class="entity-top">
            <strong>{loc.title}</strong>
            {#if loc.udcCode}
              <span class="badge ok">UDC {loc.udcCode}</span>
            {/if}
            {#if loc.theme}
              <span class="badge">{loc.theme}</span>
            {/if}
            <span class="badge">Depth {loc.mapDepth ?? 1}</span>
            {#if loc.status && loc.status !== 'canonical'}
              <span class="badge warn">{loc.status}</span>
            {/if}
          </div>
          {#if loc.anchors && loc.anchors.length > 0}
            <p class="muted">Spatial anchors (2D/VR): {loc.anchors.join(', ')}</p>
          {/if}
        </div>
      {/each}
    {/if}
  </section>
</div>

<section class="card">
  <h3>Story Beats &amp; Unlocks ({lociWorld.storyBeats.length})</h3>
  {#if lociWorld.storyBeats.length === 0}
    <p class="muted">
      No story beats yet. Add notes in <code>story-beats/</code> using <code>_templates/story-beat.md</code>.
    </p>
  {:else}
    {#each lociWorld.storyBeats as beat}
      <div class="entity">
        <div class="entity-top">
          <strong>{beat.title}</strong>
          {#if beat.udcCode}
            <span class="badge ok">UDC {beat.udcCode}</span>
          {/if}
          <span class="badge">{beat.triggerType || 'unlock'}</span>
          {#if beat.status && beat.status !== 'canonical'}
            <span class="badge warn">{beat.status}</span>
          {/if}
        </div>
        {#if beat.rewardEffect}
          <p class="muted">Reward: {beat.rewardEffect}</p>
        {/if}
      </div>
    {/each}
  {/if}

  <div class="godot-callout">
    <strong>Godot 4 Integration Ready:</strong> Drop <code>sdk/godot/anamnesis_sdk.gd</code> into
    any Godot 4 game (Desktop, Meta Quest, or Valve Steam Frame) to fetch these locations,
    companions, and due FSRS cards live from <code>http://127.0.0.1:47291/api/v1/loci</code> and
    post gameplay events straight back to your Loci Flame (Study &amp; Craft)!
  </div>
</section>
{:else}
<section class="card plugins-card">
  <div class="loci-header" style="margin-bottom: 0.65rem;">
    <div>
      <h3 style="margin: 0 0 0.25rem;">Tool Plugins ({pluginRegistry.installed.length} installed)</h3>
      <p class="muted" style="margin: 0;">
        Zero tools installed by default to keep Anamnesis tiny. Install a toolkit on demand (or promote from a course) to unlock spatial workbenches, shared course dependencies, and standalone use.
      </p>
    </div>
    <button class="small secondary" onclick={refreshPlugins}>Refresh Plugins</button>
  </div>

  {#if pluginStatusMsg}
    <p class="plugin-status">{pluginStatusMsg}</p>
  {/if}

  {#if pluginRegistry.missingDependencies && pluginRegistry.missingDependencies.length > 0}
    <div class="dep-alert">
      <strong>Course Tool Dependencies Needed:</strong>
      {#each pluginRegistry.missingDependencies as dep}
        <div class="dep-row">
          <span>
            <code>{dep.courseTitle || dep.courseId}</code> uses <code>{dep.pluginId}</code>
          </span>
          {#if dep.bundledInCourse}
            <button
              class="small"
              disabled={pluginBusyId === dep.pluginId}
              onclick={() => handleInstallFromCourse(dep.courseId, dep.pluginId)}
            >
              Promote from Course
            </button>
          {:else}
            <button
              class="small"
              disabled={pluginBusyId === dep.pluginId}
              onclick={() => handleInstallCatalog(dep.pluginId)}
            >
              Install Shared Dependency
            </button>
          {/if}
        </div>
      {/each}
    </div>
  {/if}

  <div class="plugin-controls">
    <input
      type="text"
      class="plugin-search"
      placeholder="Search tools, formats (.glb, .ifc, .3mf, .musicxml, .osm), or UDC…"
      bind:value={pluginSearch}
    />
    <div class="cat-pills">
      {#each PLUGIN_CATEGORIES as cat}
        <button
          type="button"
          class="small secondary"
          class:cat-active={pluginCategory === cat.id}
          onclick={() => (pluginCategory = cat.id)}
        >
          {cat.label}
        </button>
      {/each}
    </div>
  </div>

  <div class="plugin-list">
    {#each filteredPlugins as item (item.manifest.id)}
      <div class="entity">
        <div class="entity-top" style="justify-content: space-between;">
          <div class="entity-top" style="margin-bottom: 0;">
            <strong>{item.manifest.name}</strong>
            {#if item.manifest.preferred}
              <span class="badge ok">★ Primary</span>
            {/if}
            <span class="badge">{item.manifest.toolApp}</span>
            {#if item.manifest.udcCode}
              <span class="badge">UDC {item.manifest.udcCode}</span>
            {/if}
            {#if item.manifest.vrStrategy === 'native-vr-workbench'}
              <span class="badge ok">Native VR Target</span>
            {:else}
              <span class="badge">VR Window Fallback</span>
            {/if}
            {#if item.manifest.hardwareRequirement}
              <span class="badge">{item.manifest.hardwareRequirement}</span>
            {/if}
            {#if item.installed}
              <span class="badge ok">Installed · Standalone Ready</span>
            {:else}
              <span class="badge">Not Installed (On-Demand)</span>
            {/if}
          </div>
          <div>
            {#if item.installed}
              <button
                class="small secondary"
                disabled={pluginBusyId === item.manifest.id}
                onclick={() => handleUninstall(item.manifest.id)}
              >
                Uninstall
              </button>
            {:else}
              <button
                class="small"
                disabled={pluginBusyId === item.manifest.id}
                onclick={() => handleInstallCatalog(item.manifest.id)}
              >
                {pluginBusyId === item.manifest.id ? 'Installing...' : 'Install Plugin'}
              </button>
            {/if}
          </div>
        </div>
        <p class="muted" style="margin: 0.25rem 0;">{item.manifest.description}</p>
        {#if item.compatibilityNote}
          <div class="dep-row" style="margin: 0.3rem 0;">
            <span class="muted" style="font-size: 0.82rem;">{item.compatibilityNote}</span>
            {#if !item.compatibleWithHost && item.manifest.fallbackPluginId && !item.installed}
              <button
                class="small secondary"
                disabled={pluginBusyId === item.manifest.fallbackPluginId}
                onclick={() => handleInstallCatalog(item.manifest.fallbackPluginId)}
              >
                Install Cross-Platform Fallback
              </button>
            {/if}
          </div>
        {/if}
        <div class="tag-row">
          {#each (item.manifest.modes || []) as mode}
            <span class="badge">{mode}</span>
          {/each}
          {#each (item.manifest.handoffFormats || []) as fmt}
            <span class="badge">{fmt}</span>
          {/each}
          {#if item.manifest.handoffTargets && item.manifest.handoffTargets.length > 0}
            <span class="badge">
              Handoff → {item.manifest.handoffTargets.map(shortToolLabel).join(', ')}
            </span>
          {/if}
          {#if item.usedByCourses && item.usedByCourses.length > 0}
            <span class="badge ok">Shared by: {item.usedByCourses.join(', ')}</span>
          {/if}
        </div>
        {#if item.installed && item.companionAddonPath}
          <p class="muted" style="margin: 0.35rem 0 0; font-size: 0.82rem;">
            Companion Add-on ready (install in Blender Preferences -> Add-ons): <code>{item.companionAddonPath}</code>
          </p>
        {/if}
      </div>
    {/each}
  </div>
</section>
{/if}

<style>
  .loci-header {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 1rem;
  }

  .loci-header h2 {
    margin: 0;
  }

  .world-tabs {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 0.3rem;
    padding: 0.2rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--card-bg);
  }

  .places-toolbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
    margin-bottom: 0.85rem;
  }

  .places-meta {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
  }

  .level-filter-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.3rem;
  }

  .place-chip-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(175px, 1fr));
    gap: 0.45rem;
    margin-bottom: 1rem;
  }

  .place-chip {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.45rem;
    padding: 0.55rem 0.75rem;
    border-radius: 9px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    box-shadow: none;
    cursor: pointer;
    font-size: 0.86rem;
    font-weight: 600;
  }

  .place-chip.active {
    border-color: var(--cyan);
    background: rgba(23, 232, 226, 0.12);
    color: var(--cyan);
  }

  .active-place-panel {
    border-top: 1px solid var(--border);
    padding-top: 0.9rem;
  }

  .active-place-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .sub-head {
    margin: 0.95rem 0 0.45rem;
    font-size: 0.9rem;
    color: var(--cyan);
  }

  .sit-list {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .sit-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    padding: 0.6rem 0.75rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .sit-title {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    flex-wrap: wrap;
    font-weight: 600;
    font-size: 0.9rem;
  }

  .loci-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(320px, 1fr));
    gap: 1rem;
  }

  .entity {
    padding: 0.7rem 0;
    border-bottom: 1px solid var(--border);
  }

  .entity:last-child {
    border-bottom: none;
  }

  .entity-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.45rem;
    margin-bottom: 0.25rem;
  }

  .tag-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    margin-top: 0.35rem;
  }

  .godot-callout {
    margin-top: 0.85rem;
    padding: 0.8rem 1rem;
    border-radius: 8px;
    background: var(--accent-soft);
    border: 1px solid var(--accent);
    font-size: 0.88rem;
  }

  .plugins-card {
    margin-top: 1rem;
  }

  .plugin-controls {
    display: flex;
    flex-direction: column;
    gap: 0.55rem;
    margin-bottom: 0.75rem;
  }

  .plugin-search {
    width: 100%;
    padding: 0.48rem 0.72rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 0.88rem;
  }

  .cat-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .cat-pills button.cat-active {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--text);
  }

  .plugin-status {
    padding: 0.55rem 0.75rem;
    border-radius: 8px;
    background: var(--accent-soft);
    border: 1px solid var(--accent);
    font-size: 0.85rem;
  }

  .dep-alert {
    padding: 0.7rem 0.85rem;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: rgba(244, 46, 177, 0.08);
    margin-bottom: 0.6rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .dep-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
  }
</style>
