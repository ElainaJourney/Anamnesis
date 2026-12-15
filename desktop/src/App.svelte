<script>
  /**
   * App.svelte — Unified Anamnesis Client Shell (Courses + Loci Flashcards + World + Sync).
   *
   * Everything lives in one cohesive window so learners move fluidly between
   * archived courses, character-led FSRS practice, the world of Loci, and live
   * streaks synced from the Firefox extension and Godot games.
   */
  import { onMount } from 'svelte';
  import {
    getAppConfig,
    getArchiveHealth,
    getLociWorld,
    getStreakSummary,
    listCourses,
    pickAndSetArchiveRoot,
    runArchiveAutofix,
    updateUserPreferences
  } from './lib/api.js';
  import ActionableError from './lib/ActionableError.svelte';
  import CoursesView from './lib/CoursesView.svelte';
  import PracticeView from './lib/PracticeView.svelte';
  import LociWorldView from './lib/LociWorldView.svelte';
  import SyncView from './lib/SyncView.svelte';

  let activeTab = $state('courses'); // 'courses' | 'practice' | 'loci' | 'sync'
  let theme = $state('dark');
  let config = $state(null);
  let archiveHealth = $state({ healthy: true, issues: [] });
  let dismissedIssueIds = $state({});
  let courses = $state([]);
  let lociWorld = $state({ characters: [], locations: [], storyBeats: [], vaultPath: '' });
  let streak = $state({
    currentStreak: 0,
    longestStreak: 0,
    completedLessonsCount: 0,
    completedLessonsByCourse: {},
    quizCount: 0,
    averageQuizScore: null,
    totalStudyMinutes: 0,
    totalEvents: 0
  });

  function applyTheme(nextTheme) {
    theme = nextTheme === 'light' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', theme);
  }

  async function refreshAll() {
    const [cfg, crs, world, sum, health] = await Promise.all([
      getAppConfig(),
      listCourses(),
      getLociWorld(),
      getStreakSummary(),
      getArchiveHealth().catch(() => ({ healthy: true, issues: [] }))
    ]);
    if (cfg) {
      config = cfg;
      applyTheme(cfg.theme || 'dark');
    }
    courses = crs || [];
    lociWorld = world || { characters: [], locations: [], storyBeats: [], vaultPath: '' };
    if (sum) streak = sum;
    if (health) archiveHealth = health;
  }

  async function handleArchiveAutofix(issue) {
    if (!issue || !issue.autoFixId) return '';
    const msg = await runArchiveAutofix(issue.autoFixId);
    await refreshAll();
    return msg;
  }

  function dismissHealthIssue(id) {
    dismissedIssueIds = { ...dismissedIssueIds, [id]: true };
  }

  async function toggleTheme() {
    const next = theme === 'dark' ? 'light' : 'dark';
    applyTheme(next);
    const updated = await updateUserPreferences({ theme: next }).catch(() => null);
    if (updated) config = updated;
  }

  async function confirmDefaultFolder() {
    const updated = await updateUserPreferences({ setupComplete: true }).catch(() => null);
    if (updated) config = updated;
    else if (config) config = { ...config, setupComplete: true };
  }

  async function chooseCustomFolderOnWelcome() {
    const updated = await pickAndSetArchiveRoot();
    if (updated) {
      config = updated;
      await refreshAll();
    }
  }

  onMount(() => {
    refreshAll();
    // Periodically refresh streaks so live Firefox Extension & Godot events appear automatically
    const timer = setInterval(async () => {
      const sum = await getStreakSummary().catch(() => null);
      if (sum) streak = sum;
    }, 10000);
    return () => clearInterval(timer);
  });
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark" aria-hidden="true">✦</div>
      <div>
        <h1>Anamnesis</h1>
        <div class="brand-sub">The Library of Loci · Offline Courses · FSRS</div>
      </div>
    </div>

    <nav class="nav-tabs" aria-label="Main Navigation">
      <button class:active={activeTab === 'courses'} onclick={() => (activeTab = 'courses')}>
        The Library of Loci ({courses.length})
      </button>
      <button class:active={activeTab === 'practice'} onclick={() => (activeTab = 'practice')}>
        Practice &amp; Flashcards
      </button>
      <button class:active={activeTab === 'loci'} onclick={() => (activeTab = 'loci')}>
        World of Loci
      </button>
      <button class:active={activeTab === 'sync'} onclick={() => (activeTab = 'sync')}>
        Friends &amp; Sync
      </button>
    </nav>

    <div class="topbar-right">
      <span class="badge ok">
        {streak.currentStreak > 0 ? '🔥 ' : ''}{streak.currentStreak}-day streak · {streak.completedLessonsCount} done
      </span>
      <button class="secondary small" onclick={toggleTheme}>
        {theme === 'dark' ? 'Light' : 'Dark'}
      </button>
    </div>
  </header>

  <main class="workspace">
    {#if archiveHealth && Array.isArray(archiveHealth.issues)}
      {#each archiveHealth.issues.filter((i) => !dismissedIssueIds[i.id]) as issue (issue.id)}
        <ActionableError
          title={issue.title}
          explanation={issue.explanation}
          severity={issue.severity}
          code={issue.code}
          technicalDetail={issue.technicalDetail}
          autoFixLabel={issue.autoFixLabel || ''}
          appVersion={(config && config.appVersion) || ''}
          onFix={issue.autoFixId ? () => handleArchiveAutofix(issue) : null}
          onDismiss={() => dismissHealthIssue(issue.id)}
        />
      {/each}
    {/if}

    <!-- Friendly Zero-CLI First-Launch Archive Setup -->
    {#if config && !config.setupComplete}
      <div class="card welcome-card">
        <div>
          <h3>Welcome to Anamnesis! Where should your offline library live?</h3>
          <p class="muted">
            Anamnesis reads courses, flashcards, and streaks directly from a plain folder on your
            computer. Right now it is pointing to:
            <code>{config.archiveRoot}</code>
          </p>
        </div>
        <div class="welcome-actions">
          <button onclick={confirmDefaultFolder}>Use This Folder</button>
          <button class="secondary" onclick={chooseCustomFolderOnWelcome}>
            Choose Existing / Different Folder…
          </button>
        </div>
      </div>
    {/if}

    {#if activeTab === 'courses'}
      <CoursesView
        {courses}
        {lociWorld}
        {config}
        {streak}
        onRefresh={refreshAll}
        onConfigUpdated={(updated) => (config = updated)}
      />
    {:else if activeTab === 'practice'}
      <PracticeView {lociWorld} onStreakUpdated={(s) => (streak = s)} />
    {:else if activeTab === 'loci'}
      <LociWorldView {lociWorld} {streak} />
    {:else}
      <SyncView {config} {streak} onConfigChanged={refreshAll} />
    {/if}
  </main>
</div>

<style>
  .shell {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
  }

  .topbar {
    position: sticky;
    top: 0;
    z-index: 20;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.85rem;
    padding: 0.78rem 1.4rem;
    background: var(--surface);
    backdrop-filter: blur(16px);
    -webkit-backdrop-filter: blur(16px);
    border-bottom: 1px solid var(--border);
    box-shadow: 0 2px 24px rgba(0, 0, 0, 0.28);
  }

  .topbar::after {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    background: var(--grad-bar);
    opacity: 0.9;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 0.72rem;
  }

  .brand-mark {
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--grad-brand);
    color: #fff;
    font-size: 1.15rem;
    font-weight: 800;
    display: grid;
    place-items: center;
    box-shadow: 0 0 18px rgba(204, 0, 255, 0.4), 0 0 8px rgba(23, 232, 226, 0.3);
  }

  .brand h1 {
    margin: 0;
    font-size: 1.08rem;
    letter-spacing: 0.015em;
  }

  .brand-sub {
    font-size: 0.73rem;
    color: var(--muted);
  }

  .nav-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
    padding: 0.24rem;
    border-radius: 12px;
    background: rgba(154, 134, 224, 0.08);
    border: 1px solid var(--border);
  }

  .nav-tabs button {
    background: transparent;
    color: var(--muted);
    border: 1px solid transparent;
    box-shadow: none;
    padding: 0.42rem 0.86rem;
    border-radius: 9px;
  }

  .nav-tabs button:hover {
    color: var(--text);
    background: var(--hover);
    transform: none;
    filter: none;
    box-shadow: none;
  }

  .nav-tabs button.active {
    background: linear-gradient(135deg, rgba(23, 232, 226, 0.16), rgba(204, 0, 255, 0.2));
    color: var(--text);
    border-color: var(--border-glow);
    box-shadow: 0 0 14px rgba(23, 232, 226, 0.16);
  }

  .topbar-right {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .workspace {
    flex: 1;
    padding: 1.25rem 1.5rem 2.5rem;
    max-width: 1180px;
    width: 100%;
    margin: 0 auto;
  }

  .welcome-card {
    border-color: var(--accent);
    background: var(--accent-soft);
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    margin-bottom: 1.25rem;
  }

  .welcome-card h3 {
    margin: 0 0 0.3rem;
  }

  .welcome-card p {
    margin: 0;
  }

  .welcome-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.55rem;
  }
</style>
