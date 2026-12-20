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
    checkForAppUpdate,
    createLearnerProfile,
    downloadAppUpdate,
    getAppConfig,
    getArchiveHealth,
    getLociWorld,
    getProfilesSnapshot,
    getStreakSummary,
    listCourses,
    runArchiveAutofix,
    switchLearnerProfile,
    updateUserPreferences
  } from './lib/api.js';
  import ActionableError from './lib/ActionableError.svelte';
  import CoursesView from './lib/CoursesView.svelte';
  import OnboardingWizard from './lib/OnboardingWizard.svelte';
  import PracticeView from './lib/PracticeView.svelte';
  import LociWorldView from './lib/LociWorldView.svelte';
  import SyncView from './lib/SyncView.svelte';
  import { startGamepadController } from './lib/gamepad.js';

  const TAB_ORDER = ['courses', 'practice', 'loci', 'sync'];
  let activeTab = $state('courses'); // 'courses' | 'practice' | 'loci' | 'sync'
  let theme = $state('dark');
  let bigScreenMode = $state(false);
  let controllerName = $state('');
  let isFullscreen = $state(false);
  let config = $state(null);
  let profiles = $state({
    activeUserId: 'default',
    activeUser: { id: 'default', displayName: 'Learner', avatarEmoji: '🧭' },
    users: []
  });
  let profileMenuOpen = $state(false);
  let newProfileName = $state('');
  let newProfileAvatar = $state('🧭');
  let creatingProfile = $state(false);
  let profileError = $state('');
  const PROFILE_AVATARS = ['🧭', '🦊', '🦉', '🌿', '⚡', '🚀', '📚', '🎵'];
  let archiveHealth = $state({ healthy: true, issues: [] });
  let dismissedIssueIds = $state({});
  let showOnboardingModal = $state(false);
  let updateReport = $state(null);
  let downloadingUpdate = $state(false);
  let updateDownloadMsg = $state('');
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

  function setBigScreenMode(next) {
    bigScreenMode = Boolean(next);
    document.documentElement.setAttribute('data-bigscreen', bigScreenMode ? 'true' : 'false');
  }

  async function toggleFullscreen() {
    try {
      if (document.fullscreenElement) {
        await document.exitFullscreen();
        isFullscreen = false;
      } else {
        await document.documentElement.requestFullscreen();
        isFullscreen = true;
      }
    } catch (_) {
      isFullscreen = Boolean(document.fullscreenElement);
    }
  }

  async function refreshAll() {
    const [cfg, crs, world, sum, health, profs] = await Promise.all([
      getAppConfig(),
      listCourses(),
      getLociWorld(),
      getStreakSummary(),
      getArchiveHealth().catch(() => ({ healthy: true, issues: [] })),
      getProfilesSnapshot().catch(() => null)
    ]);
    if (cfg) {
      config = cfg;
      applyTheme(cfg.theme || 'dark');
    }
    courses = crs || [];
    lociWorld = world || { characters: [], locations: [], storyBeats: [], vaultPath: '' };
    if (sum) streak = sum;
    if (health) archiveHealth = health;
    if (profs) profiles = profs;
  }

  async function handleSwitchProfile(userId) {
    profileError = '';
    try {
      const updated = await switchLearnerProfile(userId);
      if (updated) profiles = updated;
      profileMenuOpen = false;
      dismissedIssueIds = {};
      await refreshAll();
    } catch (err) {
      profileError = String(err || 'Could not switch learner profile.');
    }
  }

  async function handleCreateProfile() {
    const trimmed = newProfileName.trim();
    if (!trimmed || creatingProfile) return;
    creatingProfile = true;
    profileError = '';
    try {
      const updated = await createLearnerProfile(trimmed, newProfileAvatar);
      if (updated) profiles = updated;
      newProfileName = '';
      profileMenuOpen = false;
      dismissedIssueIds = {};
      await refreshAll();
    } catch (err) {
      profileError = String(err || 'Could not create learner profile.');
    } finally {
      creatingProfile = false;
    }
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

  async function handleDownloadBannerUpdate() {
    if (!updateReport || !updateReport.update || downloadingUpdate) return;
    downloadingUpdate = true;
    updateDownloadMsg = '';
    try {
      const savedPath = await downloadAppUpdate(updateReport.update);
      updateDownloadMsg = `Verified installer saved to ${savedPath}`;
    } catch (err) {
      updateDownloadMsg = `Update download failed: ${err}`;
    } finally {
      downloadingUpdate = false;
    }
  }

  onMount(() => {
    refreshAll();
    checkForAppUpdate()
      .then((rep) => {
        if (rep && rep.available) updateReport = rep;
      })
      .catch(() => {});
    const stopGamepad = startGamepadController({
      onActivate: (name) => {
        controllerName = name || 'Controller';
        setBigScreenMode(true);
      },
      onSwitchTab: (delta) => {
        const idx = TAB_ORDER.indexOf(activeTab);
        const nextIdx = (idx + delta + TAB_ORDER.length) % TAB_ORDER.length;
        activeTab = TAB_ORDER[nextIdx];
      },
      onToggleFullscreen: () => {
        toggleFullscreen();
      },
      onBack: () => {
        if (profileMenuOpen) {
          profileMenuOpen = false;
          return;
        }
        const backBtn = document.querySelector('[data-gp-back="true"]');
        if (backBtn && typeof backBtn.click === 'function') {
          backBtn.click();
          return;
        }
        if (document.activeElement && typeof document.activeElement.blur === 'function') {
          document.activeElement.blur();
        }
      }
    });
    const onFsChange = () => {
      isFullscreen = Boolean(document.fullscreenElement);
    };
    document.addEventListener('fullscreenchange', onFsChange);
    // Periodically refresh streaks so live Firefox Extension & Godot events appear automatically
    const timer = setInterval(async () => {
      const sum = await getStreakSummary().catch(() => null);
      if (sum) streak = sum;
    }, 10000);
    return () => {
      stopGamepad();
      document.removeEventListener('fullscreenchange', onFsChange);
      clearInterval(timer);
    };
  });
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark" aria-hidden="true">✦</div>
      <div>
        <h1>Anamnesis</h1>
        <div class="brand-sub">The Library of Loci · Offline Courses · Spaced Repetition</div>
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
      <div class="profile-menu-wrap">
        <button
          class="secondary small profile-pill"
          type="button"
          onclick={() => (profileMenuOpen = !profileMenuOpen)}
          title="Switch or add learner profiles sharing this course bank"
        >
          <span>{(profiles.activeUser && profiles.activeUser.avatarEmoji) || '🧭'}</span>
          <span>{(profiles.activeUser && profiles.activeUser.displayName) || 'Learner'}</span>
          <span aria-hidden="true">▾</span>
        </button>
        {#if profileMenuOpen}
          <div class="profile-popover card">
            <div class="popover-head">
              <strong>Learners on this Library</strong>
              <span class="muted small-note">Shared courses · Private progress</span>
            </div>
            <div class="profile-list">
              {#each profiles.users || [] as u (u.id)}
                <button
                  type="button"
                  class="profile-item"
                  class:active={u.id === profiles.activeUserId}
                  onclick={() => handleSwitchProfile(u.id)}
                >
                  <span>{u.avatarEmoji || '🧭'} {u.displayName}</span>
                  {#if u.id === profiles.activeUserId}
                    <span class="badge ok">Active</span>
                  {/if}
                </button>
              {/each}
            </div>
            <div class="profile-create">
              <div class="muted small-note">Add another learner:</div>
              <div class="avatar-row">
                {#each PROFILE_AVATARS as emo}
                  <button
                    type="button"
                    class="avatar-chip"
                    class:selected={newProfileAvatar === emo}
                    onclick={() => (newProfileAvatar = emo)}
                  >
                    {emo}
                  </button>
                {/each}
              </div>
              <div class="profile-input-row">
                <input
                  type="text"
                  placeholder="Learner name…"
                  bind:value={newProfileName}
                  onkeydown={(e) => e.key === 'Enter' && handleCreateProfile()}
                />
                <button class="small" type="button" disabled={creatingProfile || !newProfileName.trim()} onclick={handleCreateProfile}>
                  {creatingProfile ? '…' : 'Add'}
                </button>
              </div>
              {#if profileError}
                <div class="small-err">{profileError}</div>
              {/if}
            </div>
          </div>
        {/if}
      </div>
      <button
        class="secondary small"
        type="button"
        onclick={() => setBigScreenMode(!bigScreenMode)}
        title="Toggle Big Screen / Steam Deck / Controller UI mode"
      >
        {bigScreenMode ? '🎮 Big Screen On' : '🎮 Big Screen'}
      </button>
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

    {#if updateReport && updateReport.available}
      <div class="card update-banner">
        <div>
          <strong>Anamnesis v{updateReport.latestVersion} is available</strong>
          <span class="muted"> · {updateReport.message}</span>
          {#if updateDownloadMsg}
            <div class="muted" style="font-size:0.84rem;margin-top:0.2rem;">{updateDownloadMsg}</div>
          {/if}
        </div>
        <div class="welcome-actions">
          <button type="button" class="small" disabled={downloadingUpdate} onclick={handleDownloadBannerUpdate}>
            {downloadingUpdate ? 'Downloading…' : `Download Verified Update (v${updateReport.latestVersion})`}
          </button>
          <button type="button" class="secondary small" onclick={() => (updateReport = null)}>Dismiss</button>
        </div>
      </div>
    {/if}

    <!-- Friendly Zero-CLI First-Launch Setup Wizard (Library + 2 Bundles/Barebones + Seeding/Data Limit) -->
    {#if (config && !config.setupComplete) || showOnboardingModal}
      <OnboardingWizard
        {config}
        onConfigUpdated={(updated) => (config = updated)}
        onCompleted={async () => {
          showOnboardingModal = false;
          await refreshAll();
        }}
        onClose={config && config.setupComplete ? () => (showOnboardingModal = false) : null}
      />
    {/if}

    {#key profiles.activeUserId || 'default'}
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
        <SyncView {config} {streak} {courses} onConfigChanged={refreshAll} />
      {/if}
    {/key}
  </main>

  {#if bigScreenMode}
    <aside class="controller-bar" aria-label="Controller and Big Screen Bar">
      <div class="controller-hints">
        <span class="badge ok">🎮 {controllerName || 'Big Screen Mode'}</span>
        <span><strong>D-Pad</strong> Move</span>
        <span><strong>A</strong> Select</span>
        <span><strong>B</strong> Back</span>
        <span><strong>LB / RB</strong> Tabs</span>
        {#if activeTab === 'practice'}
          <span><strong>X</strong> Again · <strong>Y</strong> Good</span>
        {/if}
        <span><strong>Start</strong> Fullscreen</span>
      </div>
      <div class="controller-actions">
        <button type="button" class="secondary small" onclick={toggleFullscreen}>
          {isFullscreen ? 'Exit Fullscreen' : '⛶ Fullscreen'}
        </button>
        <button type="button" class="secondary small" onclick={() => setBigScreenMode(false)}>
          Exit Big Screen
        </button>
      </div>
    </aside>
  {/if}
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

  .welcome-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.55rem;
  }

  .profile-menu-wrap {
    position: relative;
  }

  .profile-pill {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }

  .profile-popover {
    position: absolute;
    right: 0;
    top: calc(100% + 0.45rem);
    width: 280px;
    z-index: 40;
    padding: 0.85rem;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
  }

  .popover-head {
    display: flex;
    flex-direction: column;
    gap: 0.15rem;
    margin-bottom: 0.6rem;
  }

  .small-note {
    font-size: 0.76rem;
  }

  .profile-list {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    margin-bottom: 0.7rem;
  }

  .profile-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    width: 100%;
    padding: 0.42rem 0.6rem;
    border-radius: 8px;
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    box-shadow: none;
    text-align: left;
  }

  .profile-item.active {
    border-color: var(--accent);
  }

  .profile-create {
    border-top: 1px solid var(--border);
    padding-top: 0.6rem;
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
  }

  .avatar-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem;
  }

  .avatar-chip {
    width: 28px;
    height: 28px;
    padding: 0;
    font-size: 0.9rem;
    border-radius: 7px;
    background: var(--bg);
    border: 1px solid var(--border);
    box-shadow: none;
  }

  .avatar-chip.selected {
    border-color: var(--accent);
  }

  .profile-input-row {
    display: flex;
    gap: 0.35rem;
  }

  .profile-input-row input {
    flex: 1;
    min-width: 0;
    padding: 0.35rem 0.55rem;
    border-radius: 7px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    font: inherit;
    font-size: 0.85rem;
  }

  .small-err {
    font-size: 0.78rem;
    color: #f42eb1;
  }

  .controller-bar {
    position: fixed;
    left: 0;
    right: 0;
    bottom: 0;
    z-index: 50;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding: 0.65rem 1.25rem;
    background: var(--surface);
    border-top: 2px solid var(--accent);
    backdrop-filter: blur(14px);
    -webkit-backdrop-filter: blur(14px);
    box-shadow: 0 -6px 24px rgba(0, 0, 0, 0.45);
  }

  .controller-hints {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.85rem;
    font-size: 0.86rem;
  }

  .update-banner {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
    border-left: 4px solid var(--cyan);
  }

  .controller-actions {
    display: flex;
    gap: 0.5rem;
  }
</style>
