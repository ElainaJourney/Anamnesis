<script>
  /**
   * DialogueBeatSandbox.svelte — Interactive Rung-1 Dialogue Beat & Creator Signal Tester.
   *
   * Lets learners test free-typed dialogue against either parsed Obsidian story beats
   * (`world/loci/story-beats/*.md`) or a built-in clearly labeled UI test fixture,
   * exercising `match_utterance_to_beat` (Direct Anchor, 0-LLM Community Bridge, or
   * Needs Bridge) and local-first `creator-signals.jsonl` logging.
   */
  import { onMount } from 'svelte';
  import {
    evaluateBeatUtterance,
    listCreatorSignals,
    logCreatorSignal
  } from './api.js';

  let { lociWorld = { storyBeats: [], characters: [] }, onStreakUpdated = () => {} } = $props();

  const TEST_FIXTURE = {
    id: 'fixture-terrace-bakery',
    label: '[UI Test Fixture] Terrace Bakery (A1 German)',
    isFixture: true,
    activity: {
      id: 'fixture-terrace-bakery',
      kind: 'activity.quest',
      scenes: [
        {
          kind: 'beat',
          id: 'opening',
          speaker: 'Baker',
          line: 'Guten Morgen! Willkommen in der Bäckerei. Was darf es heute sein?',
          anchors: [
            {
              next: 'ask-quantity',
              intent: 'Greet and ask to buy bread or rolls',
              examples: ['Ich hätte gern Brötchen.', 'Zwei Brote, bitte.', 'Hallo, ich möchte Brot kaufen.'],
              button: 'Ich hätte gern frische Brötchen, bitte.'
            },
            {
              next: 'just-browsing',
              intent: 'Politely say they are just looking or leaving',
              examples: ['Ich schaue nur, danke.', 'Nur gucken, danke.', 'Tschüss!'],
              button: 'Ich schaue mich nur um, danke!'
            }
          ]
        },
        {
          kind: 'beat',
          id: 'ask-quantity',
          speaker: 'Baker',
          line: 'Sehr gern—frisch aus dem Ofen! Wie viele Brötchen darf ich einpacken?',
          anchors: [
            {
              next: 'end',
              intent: 'Order a number of rolls and thank the baker',
              examples: ['Drei Brötchen, bitte.', 'Vier Stück, danke!', 'Zwei bitte.'],
              button: 'Drei Brötchen, bitte. Danke schön!'
            }
          ]
        },
        {
          kind: 'beat',
          id: 'just-browsing',
          speaker: 'Baker',
          line: 'Kein Problem! Nimm dir Zeit und sag einfach Bescheid, wenn du etwas brauchst.',
          next: 'end'
        },
        {
          kind: 'end',
          id: 'end'
        }
      ]
    },
    bridges: [
      {
        sceneId: 'opening',
        detourIntent: 'Ask if card payment is accepted',
        sampleUtterances: ['Kann ich mit Karte zahlen?', 'Akzeptieren Sie Karte?', 'Geht Kartenzahlung?'],
        embeddingQ8: [],
        reply: 'Natürlich, Karte geht ohne Problem! Welche Brötchen darf ich dir einpacken?',
        nextScene: 'ask-quantity',
        author: 'ui-fixture',
        origin: 'user'
      }
    ]
  };

  const scenarios = $derived.by(() => {
    const out = [];
    for (const beat of lociWorld.storyBeats || []) {
      if (beat && beat.activity && Array.isArray(beat.activity.scenes) && beat.activity.scenes.length > 0) {
        out.push({
          id: beat.id,
          label: `${beat.title} (Vault)`,
          isFixture: false,
          activity: beat.activity,
          bridges: []
        });
      }
    }
    out.push(TEST_FIXTURE);
    return out;
  });

  let selectedScenarioId = $state(TEST_FIXTURE.id);
  let currentSceneId = $state('opening');
  let transcript = $state([]);
  let inputText = $state('');
  let showHints = $state(false);
  let showSignals = $state(false);
  let busy = $state(false);
  let lastDetour = $state(null); // { utterance, score, nextScene }
  let creatorSignals = $state([]);
  let signalStatus = $state('');

  const activeScenario = $derived(
    scenarios.find((s) => s.id === selectedScenarioId) || scenarios[0]
  );

  const scenesById = $derived.by(() => {
    const map = new Map();
    for (const s of (activeScenario && activeScenario.activity.scenes) || []) {
      map.set(s.id, s);
    }
    return map;
  });

  const currentScene = $derived(scenesById.get(currentSceneId) || null);
  const isEnded = $derived(!currentScene || currentScene.kind === 'end');
  const activeBridges = $derived(
    ((activeScenario && activeScenario.bridges) || []).filter(
      (b) => b.sceneId === currentSceneId
    )
  );

  function startScenario(scenario) {
    const first = scenario && scenario.activity && scenario.activity.scenes[0];
    currentSceneId = first ? first.id : 'end';
    lastDetour = null;
    signalStatus = '';
    inputText = '';
    transcript = first && first.kind === 'beat'
      ? [
          {
            role: 'character',
            speaker: first.speaker || 'Companion',
            text: first.line,
            badge: scenario.isFixture ? 'Fixture Opening' : 'Vault Beat'
          }
        ]
      : [];
  }

  async function refreshSignals() {
    creatorSignals = (await listCreatorSignals().catch(() => [])) || [];
  }

  function handleScenarioChange() {
    startScenario(activeScenario);
  }

  async function sendUtterance(rawText) {
    const text = String(rawText || '').trim();
    if (!text || !currentScene || currentScene.kind !== 'beat' || busy) return;
    busy = true;
    signalStatus = '';
    lastDetour = null;
    transcript = [...transcript, { role: 'learner', speaker: 'You', text, badge: '' }];
    inputText = '';

    try {
      const anchors = currentScene.anchors || [];
      const res = await evaluateBeatUtterance(text, anchors, activeBridges);

      if (res.kind === 'directAnchor') {
        const nextId = res.nextScene || currentScene.next || 'end';
        const nextScene = scenesById.get(nextId);
        currentSceneId = nextId;
        const badge = `Direct Anchor · ${res.score}%`;
        if (nextScene && nextScene.kind === 'beat') {
          transcript = [
            ...transcript,
            {
              role: 'character',
              speaker: nextScene.speaker || 'Companion',
              text: nextScene.line,
              badge
            }
          ];
          // Auto-advance linear beat that has no anchors
          if ((!nextScene.anchors || nextScene.anchors.length === 0) && nextScene.next === 'end') {
            currentSceneId = 'end';
            onStreakUpdated();
          }
        } else {
          transcript = [
            ...transcript,
            { role: 'system', speaker: 'Scene Complete', text: 'You reached the end of this beat!', badge }
          ];
          onStreakUpdated();
        }
      } else if (res.kind === 'communityBridge') {
        const nextId = res.nextScene || currentScene.next || 'end';
        currentSceneId = nextId;
        transcript = [
          ...transcript,
          {
            role: 'character',
            speaker: currentScene.speaker || 'Companion',
            text: res.reply || '',
            badge: `Community Bridge (0 LLM) · ${res.score}%`
          }
        ];
        if (nextId === 'end') {
          onStreakUpdated();
        }
      } else {
        lastDetour = {
          utterance: text,
          score: res.score || 0,
          nextScene: res.nextScene || null
        };
        transcript = [
          ...transcript,
          {
            role: 'system',
            speaker: 'Off-Script Detour',
            text: `No direct anchor matched (best Rung-1 score: ${res.score || 0}%). With Engine 2 enabled, the character would steer naturally back to this beat without inventing canon.`,
            badge: `Needs Bridge · ${res.score || 0}%`
          }
        ];
      }
    } finally {
      busy = false;
    }
  }

  async function handleFormSubmit(event) {
    event.preventDefault();
    await sendUtterance(inputText);
  }

  async function flagCurrentDetour() {
    if (!lastDetour || !currentScene) return;
    const added = await logCreatorSignal(
      'character_lore',
      currentScene.speaker || 'companion',
      activeScenario.id,
      lastDetour.utterance
    ).catch(() => false);
    signalStatus = added
      ? 'Logged locally to creator-signals.jsonl (private by default, shareApproved: false).'
      : 'That topic is already in your local creator-signals.jsonl inbox (deduplicated).';
    showSignals = true;
    await refreshSignals();
  }

  onMount(() => {
    startScenario(activeScenario);
    refreshSignals();
  });
</script>

<div class="beats-wrap">
  <div class="card beats-topbar">
    <div class="beats-select-group">
      <label class="muted tiny" for="beat-scenario-select">Scenario</label>
      <select
        id="beat-scenario-select"
        class="scenario-select"
        bind:value={selectedScenarioId}
        onchange={handleScenarioChange}
      >
        {#each scenarios as sc}
          <option value={sc.id}>{sc.label}</option>
        {/each}
      </select>
    </div>
    <div class="beats-actions">
      <button type="button" class="secondary small" onclick={() => startScenario(activeScenario)}>
        ↻ Restart
      </button>
      <button type="button" class="secondary small" onclick={() => (showSignals = !showSignals)}>
        {showSignals ? 'Hide Inbox' : `Creator Inbox (${creatorSignals.length})`}
      </button>
    </div>
  </div>

  {#if activeScenario && activeScenario.isFixture}
    <div class="card fixture-note">
      <strong>Test Fixture Active:</strong> Your <code>world/loci/story-beats/</code> folder has no authored beats yet.
      Try typing <code>Zwei Brote, bitte</code> (Direct Anchor), <code>Kann ich mit Karte zahlen?</code> (0-LLM Community Bridge),
      or an unauthored question like <code>Where did you grow up?</code> (Needs Bridge → Creator Signal).
    </div>
  {/if}

  <div class="card transcript-card">
    <div class="transcript-list">
      {#each transcript as turn}
        <div
          class="turn-bubble"
          class:learner={turn.role === 'learner'}
          class:system={turn.role === 'system'}
        >
          <div class="turn-meta">
            <strong>{turn.speaker}</strong>
            {#if turn.badge}
              <span
                class="turn-badge"
                class:bridge={turn.badge.includes('Community Bridge')}
                class:needs={turn.badge.includes('Needs Bridge')}
              >
                {turn.badge}
              </span>
            {/if}
          </div>
          <div class="turn-text">{turn.text}</div>
        </div>
      {/each}
    </div>

    {#if lastDetour}
      <div class="detour-bar">
        <button type="button" class="secondary small" onclick={flagCurrentDetour}>
          ⚑ Flag Topic Gap to Local Creator Inbox
        </button>
        {#if signalStatus}
          <span class="muted tiny">{signalStatus}</span>
        {/if}
      </div>
    {/if}

    {#if !isEnded}
      <form class="reply-form" onsubmit={handleFormSubmit}>
        <input
          type="text"
          class="reply-input"
          bind:value={inputText}
          placeholder="Type freely as you would speak…"
          disabled={busy}
        />
        <button type="submit" disabled={busy || !inputText.trim()}>
          {busy ? 'Matching…' : 'Send'}
        </button>
      </form>

      {#if currentScene && currentScene.anchors && currentScene.anchors.some((a) => a.button)}
        <div class="hint-section">
          <button
            type="button"
            class="secondary small"
            onclick={() => (showHints = !showHints)}
          >
            {showHints ? 'Hide reply ideas' : 'Show reply ideas'}
          </button>
          {#if showHints}
            <div class="hint-buttons">
              {#each currentScene.anchors as anchor}
                {#if anchor.button}
                  <button
                    type="button"
                    class="small secondary"
                    onclick={() => sendUtterance(anchor.button)}
                  >
                    {anchor.button}
                  </button>
                {/if}
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    {:else}
      <div class="ended-row">
        <span class="badge ok">Beat Complete</span>
        <button type="button" class="small" onclick={() => startScenario(activeScenario)}>
          Play Again
        </button>
      </div>
    {/if}
  </div>

  {#if showSignals}
    <div class="card signals-card">
      <div class="signals-head">
        <div>
          <h4>Local Creator Signals Inbox (<code>creator-signals.jsonl</code>)</h4>
          <p class="muted tiny">
            100% local &amp; private by default — nothing leaves your device unless you explicitly approve sharing.
          </p>
        </div>
        <button type="button" class="secondary small" onclick={refreshSignals}>↻ Refresh</button>
      </div>
      {#if creatorSignals.length === 0}
        <p class="muted tiny">No topic or lore gaps flagged yet.</p>
      {:else}
        <div class="signals-list">
          {#each creatorSignals as sig}
            <div class="signal-item">
              <div class="sig-top">
                <span class="badge">{sig.kind}</span>
                <strong>{sig.subjectId}</strong>
                <span class="badge ok">
                  {sig.shareApproved ? 'Share Opted In' : 'Local Only (Private)'}
                </span>
              </div>
              <div class="sig-topic">{sig.topic}</div>
              <div class="muted tiny">Activity: {sig.activityId || '—'} · {new Date(sig.createdAt).toLocaleString()}</div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .beats-wrap {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
  }

  .beats-topbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.7rem;
  }

  .beats-select-group,
  .beats-actions {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .scenario-select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 0.38rem 0.6rem;
    font-size: 0.88rem;
  }

  .fixture-note {
    border-left: 3px solid var(--warn);
    font-size: 0.86rem;
    line-height: 1.45;
  }

  .transcript-list {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
    max-height: 360px;
    overflow-y: auto;
    margin-bottom: 0.85rem;
    padding-right: 0.2rem;
  }

  .turn-bubble {
    background: var(--bg);
    border: 1px solid var(--border);
    border-left: 3px solid var(--cyan);
    border-radius: 10px;
    padding: 0.65rem 0.85rem;
  }

  .turn-bubble.learner {
    border-left-color: var(--pink);
    margin-left: 2rem;
  }

  .turn-bubble.system {
    border-left-color: var(--warn);
    font-size: 0.88rem;
  }

  .turn-meta {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.5rem;
    margin-bottom: 0.25rem;
    font-size: 0.82rem;
  }

  .turn-badge {
    font-size: 0.72rem;
    padding: 0.12rem 0.45rem;
    border-radius: 999px;
    border: 1px solid rgba(23, 232, 226, 0.35);
    color: var(--cyan);
  }

  .turn-badge.bridge {
    border-color: rgba(46, 224, 152, 0.45);
    color: var(--ok);
  }

  .turn-badge.needs {
    border-color: rgba(255, 209, 102, 0.45);
    color: var(--warn);
  }

  .turn-text {
    line-height: 1.45;
  }

  .detour-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.6rem;
    margin-bottom: 0.75rem;
  }

  .reply-form {
    display: flex;
    gap: 0.5rem;
  }

  .reply-input {
    flex: 1;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.55rem 0.75rem;
    font-size: 0.94rem;
  }

  .hint-section {
    margin-top: 0.65rem;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.45rem;
  }

  .hint-buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.45rem;
  }

  .ended-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
  }

  .signals-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    margin-bottom: 0.65rem;
  }

  .signals-head h4,
  .signals-head p {
    margin: 0;
  }

  .signals-list {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .signal-item {
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--bg);
    padding: 0.55rem 0.75rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
  }

  .sig-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.45rem;
    font-size: 0.84rem;
  }

  .sig-topic {
    font-weight: 600;
  }

  .tiny {
    font-size: 0.78rem;
  }
</style>
