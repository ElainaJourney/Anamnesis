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
    installToolPlugin,
    installCoursePlugin,
    uninstallToolPlugin
  } from './api.js';

  let {
    lociWorld = { characters: [], locations: [], storyBeats: [], vaultPath: '' },
    streak = { currentStreak: 0, completedLessonsCount: 0 }
  } = $props();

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
  });
</script>

<div class="loci-header">
  <div>
    <h2>World of Loci</h2>
    <p class="muted">
      Human-authored locations, companions, and story beats loaded live from
      <code>{lociWorld.vaultPath || 'world/loci'}</code>.
    </p>
  </div>
  <span class="badge ok">Godot 4 + OpenXR Bridge Ready (127.0.0.1:47291)</span>
</div>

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
    post gameplay events straight back to your {streak.currentStreak}-day streak!
  </div>
</section>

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
