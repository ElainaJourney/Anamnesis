<script>
  /**
   * SyncView.svelte — Unified Streaks, Archive Folder Picker & Companion Bridge Status.
   *
   * Zero CLI: learners pick any folder on disk via the OS GUI dialog, view their
   * unified retroactive streaks across Firefox (Thinkific + Google Forms), Desktop,
   * and Godot, and verify the live Companion Bridge (`127.0.0.1:47291`).
   */
  import { pickAndSetArchiveRoot } from './api.js';

  let { config = null, streak = {}, onConfigChanged = () => {} } = $props();
  let statusMsg = $state('');

  async function chooseFolder() {
    const updated = await pickAndSetArchiveRoot();
    if (updated) {
      statusMsg = `Archive folder updated to ${updated.archiveRoot}`;
      onConfigChanged();
    }
  }
</script>

<h2>Streaks, Archive &amp; Companion Bridge</h2>

<div class="stats-grid">
  <div class="card stat">
    <div class="stat-val">{streak.currentStreak || 0}d</div>
    <div class="muted">Current Streak (Best: {streak.longestStreak || 0}d)</div>
  </div>
  <div class="card stat">
    <div class="stat-val">{streak.completedLessonsCount || 0}</div>
    <div class="muted">Lessons Completed</div>
  </div>
  <div class="card stat">
    <div class="stat-val">
      {typeof streak.averageQuizScore === 'number'
        ? `${Math.round(streak.averageQuizScore * 100)}%`
        : '—'}
    </div>
    <div class="muted">Quiz Average ({streak.quizCount || 0} graded)</div>
  </div>
  <div class="card stat">
    <div class="stat-val">{streak.totalEvents || 0}</div>
    <div class="muted">Events in events.jsonl</div>
  </div>
</div>

<div class="card">
  <h3>Archive Location (Filesystem-as-Database)</h3>
  <p class="muted">
    Current folder: <code>{(config && config.archiveRoot) || '~/Downloads/Anamnesis'}</code>
  </p>
  <button onclick={chooseFolder}>Choose Archive Folder…</button>
  {#if statusMsg}
    <p class="muted" style="color:var(--ok); margin-top:0.5rem;">{statusMsg}</p>
  {/if}
</div>

<div class="card">
  <h3>Live Companion Bridge (Firefox Extension + Godot)</h3>
  <p class="muted">
    Listening locally on <code>{(config && config.bridgeUrl) || 'http://127.0.0.1:47291'}</code>
    (loopback-only). Click <strong>Connect Desktop App</strong> or <strong>Sync Now</strong> in the
    Firefox extension to stream live Thinkific &amp; Google Forms streaks straight into
    <code>state/events.jsonl</code>!
  </p>
  <div class="muted">
    Future transport tiers ready in <code>anamnesis-core</code>: Level 1 Personal P2P (QR/LAN/Tailscale)
    · Level 2 Freenet sidecar · Level 3 Reticulum/LXMF off-grid sync.
  </div>
</div>

<style>
  .stats-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 0.85rem;
    margin-bottom: 1rem;
  }

  .stat {
    text-align: center;
    margin-bottom: 0;
  }

  .stat-val {
    font-size: 1.75rem;
    font-weight: 800;
    color: var(--accent);
  }
</style>
