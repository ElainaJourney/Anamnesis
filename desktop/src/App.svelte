<script>
  /**
   * App.svelte — Unified Anamnesis Client Shell (Courses + Loci Flashcards + World + Sync).
   *
   * Everything lives in one cohesive window so learners move fluidly between
   * archived courses, character-led FSRS practice, the world of Loci, and live
   * streaks synced from the Firefox extension and Godot games.
   */
  import { onMount } from 'svelte';
  import { getAppConfig, getLociWorld, getStreakSummary, listCourses } from './lib/api.js';
  import CoursesView from './lib/CoursesView.svelte';
  import PracticeView from './lib/PracticeView.svelte';
  import LociWorldView from './lib/LociWorldView.svelte';
  import SyncView from './lib/SyncView.svelte';

  let activeTab = $state('courses'); // 'courses' | 'practice' | 'loci' | 'sync'
  let theme = $state('dark');
  let config = $state(null);
  let courses = $state([]);
  let lociWorld = $state({ characters: [], locations: [], storyBeats: [], vaultPath: '' });
  let streak = $state({
    currentStreak: 0,
    longestStreak: 0,
    completedLessonsCount: 0,
    quizCount: 0,
    averageQuizScore: null,
    totalStudyMinutes: 0,
    totalEvents: 0
  });

  async function refreshAll() {
    const [cfg, crs, world, sum] = await Promise.all([
      getAppConfig(),
      listCourses(),
      getLociWorld(),
      getStreakSummary()
    ]);
    config = cfg;
    courses = crs || [];
    lociWorld = world || { characters: [], locations: [], storyBeats: [], vaultPath: '' };
    if (sum) streak = sum;
  }

  function toggleTheme() {
    theme = theme === 'dark' ? 'light' : 'dark';
    document.documentElement.setAttribute('data-theme', theme);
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
      <div class="brand-mark">A</div>
      <div>
        <h1>Anamnesis</h1>
        <div class="brand-sub">Offline Courses · FSRS · World of Loci</div>
      </div>
    </div>

    <nav class="nav-tabs" aria-label="Main Navigation">
      <button class:active={activeTab === 'courses'} onclick={() => (activeTab = 'courses')}>
        Courses ({courses.length})
      </button>
      <button class:active={activeTab === 'practice'} onclick={() => (activeTab = 'practice')}>
        Practice &amp; Flashcards
      </button>
      <button class:active={activeTab === 'loci'} onclick={() => (activeTab = 'loci')}>
        World of Loci
      </button>
      <button class:active={activeTab === 'sync'} onclick={() => (activeTab = 'sync')}>
        Streaks &amp; Sync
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
    {#if activeTab === 'courses'}
      <CoursesView {courses} {lociWorld} onRefresh={refreshAll} />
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
    gap: 0.75rem;
    padding: 0.7rem 1.25rem;
    background: var(--surface);
    border-bottom: 2px solid var(--accent);
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 0.65rem;
  }

  .brand-mark {
    width: 32px;
    height: 32px;
    border-radius: 8px;
    background: var(--accent-strong);
    color: #fff;
    font-weight: 800;
    display: grid;
    place-items: center;
  }

  .brand h1 {
    margin: 0;
    font-size: 1.05rem;
  }

  .brand-sub {
    font-size: 0.74rem;
    color: var(--muted);
  }

  .nav-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }

  .nav-tabs button {
    background: transparent;
    color: var(--muted);
    border: 1px solid transparent;
    padding: 0.42rem 0.8rem;
  }

  .nav-tabs button:hover {
    color: var(--text);
    background: var(--hover);
  }

  .nav-tabs button.active {
    background: var(--accent-soft);
    color: var(--text);
    border-color: var(--accent);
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
</style>
