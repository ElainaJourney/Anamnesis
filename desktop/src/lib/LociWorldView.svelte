<script>
  /**
   * LociWorldView.svelte — Human-Authored *Loci* World Hub & Godot Launcher Bridge.
   *
   * Displays characters, locations, and story beats directly from `world/loci/*.md`
   * (zero AI-generated art or lore!) and connects directly to upcoming Godot 4
   * 2D/3D/OpenXR (Desktop, Steam Frame, Meta Quest) builds via `anamnesis_sdk.gd`.
   */
  let {
    lociWorld = { characters: [], locations: [], storyBeats: [], vaultPath: '' },
    streak = { currentStreak: 0, completedLessonsCount: 0 }
  } = $props();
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
</style>
