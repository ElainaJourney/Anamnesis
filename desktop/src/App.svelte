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
    getLlmDownloadProgress,
    getLociWorld,
    getProfilesSnapshot,
    getSpeechDownloadProgress,
    getStreakSummary,
    installLocalLlmPreset,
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
  import { VOICE_LANGUAGES } from './lib/languages.js';

  const TAB_ORDER = ['courses', 'practice', 'loci', 'sync'];
  let activeTab = $state('courses'); // 'courses' | 'practice' | 'loci' | 'sync'
  let pendingLessonJump = $state(null);
  let pendingExpedition = $state(null);
  let pendingArcade = $state(null);
  let pendingConversation = $state(null);
  let pendingOpenSubjectExplorer = $state(false);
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
  let flameMenuOpen = $state(false);
  let quickGuideOpen = $state(false);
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
  let speechProgress = $state(null);
  let speechPollTimer = null;
  let llmProgress = $state(null);
  let llmErrorDismissed = $state(false);
  let llmPollTimer = null;

  function ensureSpeechPoll() {
    if (speechPollTimer) return;
    speechPollTimer = setInterval(async () => {
      const p = await getSpeechDownloadProgress().catch(() => null);
      speechProgress = p;
      if (!p || !p.active) {
        clearInterval(speechPollTimer);
        speechPollTimer = null;
      }
    }, 600);
  }

  async function checkSpeechProgressNow() {
    const p = await getSpeechDownloadProgress().catch(() => null);
    speechProgress = p;
    if (p && p.active) ensureSpeechPoll();
  }

  function ensureLlmPoll() {
    if (llmPollTimer) return;
    llmPollTimer = setInterval(async () => {
      const p = await getLlmDownloadProgress().catch(() => null);
      llmProgress = p;
      if (p && p.active) llmErrorDismissed = false;
      if (!p || !p.active) {
        clearInterval(llmPollTimer);
        llmPollTimer = null;
      }
    }, 800);
  }

  async function checkLlmProgressNow() {
    const p = await getLlmDownloadProgress().catch(() => null);
    llmProgress = p;
    if (p && p.active) {
      llmErrorDismissed = false;
      ensureLlmPoll();
    }
  }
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
    totalEvents: 0,
    flame: {
      studyPct: 0,
      craftPct: 0,
      givePct: 0,
      combinedPct: 0,
      restBufferActive: false,
      restBufferHoursLeft: 0,
      rekindlingBoostActive: false,
      emberFloorPct: 12,
      statusLabel: 'Unlit hearth · Start a lesson or review to spark your Loci Flame'
    }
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
    checkSpeechProgressNow();
    checkLlmProgressNow();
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
    // Periodically refresh streaks, newly added courses & background voice download status
    const timer = setInterval(async () => {
      checkSpeechProgressNow();
      checkLlmProgressNow();
      const [sum, nextCourses] = await Promise.all([
        getStreakSummary().catch(() => null),
        listCourses().catch(() => null)
      ]);
      if (sum) streak = sum;
      if (
        nextCourses &&
        (nextCourses.length !== courses.length ||
          nextCourses.some((c, i) => c.id !== courses[i]?.id))
      ) {
        courses = nextCourses;
      }
    }, 6000);
    return () => {
      stopGamepad();
      document.removeEventListener('fullscreenchange', onFsChange);
      clearInterval(timer);
      if (speechPollTimer) clearInterval(speechPollTimer);
      if (llmPollTimer) clearInterval(llmPollTimer);
    };
  });
</script>

<div class="shell">
  <header class="topbar">
    <div class="brand">
      <div class="brand-mark" aria-hidden="true">✦</div>
      <h1>Anamnesis</h1>
    </div>

    <nav class="nav-tabs" aria-label="Main Navigation">
      <button class:active={activeTab === 'courses'} onclick={() => (activeTab = 'courses')}>
        📚 Learn ({courses.length})
      </button>
      <button class:active={activeTab === 'practice'} onclick={() => (activeTab = 'practice')}>
        ⚡ Review &amp; Arcade
      </button>
      <button class:active={activeTab === 'loci'} onclick={() => (activeTab = 'loci')}>
        🏛️ World
      </button>
      <button class:active={activeTab === 'sync'} onclick={() => (activeTab = 'sync')}>
        🌐 Sync
      </button>
    </nav>

    <div class="topbar-right">
      <div class="flame-menu-wrap">
        <button
          type="button"
          class="flame-pill"
          onclick={() => {
            flameMenuOpen = !flameMenuOpen;
            if (flameMenuOpen) {
              profileMenuOpen = false;
              quickGuideOpen = false;
            }
          }}
          title="Open Loci Flame (Learn)"
        >
          <span aria-hidden="true">🔥</span>
          <span class="mini-meter">
            <span class="mini-meter-label">Learn</span>
            <span class="mini-track"><span class="mini-fill study" style={`width:${(streak.flame && streak.flame.studyPct) || 0}%`}></span></span>
          </span>
        </button>
        {#if flameMenuOpen}
          {@const fl = streak.flame || { studyPct: 0, craftPct: 0, givePct: 0, emberFloorPct: 12, statusLabel: 'Unlit hearth' }}
          <div class="profile-popover card flame-popover">
            <div class="popover-head">
              <strong>Loci Flame</strong>
              <span class="badge ok">{fl.rekindlingBoostActive ? '2× Rekindle' : `${streak.completedLessonsCount || 0} done`}</span>
            </div>
            <div class="flame-detail-row">
              <div class="flame-detail-label">
                <span>Learn</span>
                <strong>{fl.studyPct || 0}%</strong>
              </div>
              <div class="flame-track"><div class="mini-fill study" style={`width:${fl.studyPct || 0}%`}></div></div>
            </div>
            <div class="muted small-note" style="margin-top:0.45rem;">{fl.statusLabel}</div>
            <div class="muted small-note" style="margin-top:0.35rem;line-height:1.35;">
              72-hour rest buffer loses zero charge. Long breaks cool gently to a warm ember ({fl.emberFloorPct || 12}%), never to zero.
            </div>
          </div>
        {/if}
      </div>
      <div class="profile-menu-wrap">
        <button
          class="secondary small"
          type="button"
          onclick={() => {
            quickGuideOpen = !quickGuideOpen;
            if (quickGuideOpen) {
              profileMenuOpen = false;
              flameMenuOpen = false;
            }
          }}
          title="Quick guide to Anamnesis"
          aria-label="Quick guide"
        >
          ?
        </button>
      </div>
      <div class="profile-menu-wrap">
        <button
          class="secondary small profile-pill"
          type="button"
          onclick={() => {
            profileMenuOpen = !profileMenuOpen;
            if (profileMenuOpen) {
              flameMenuOpen = false;
              quickGuideOpen = false;
            }
          }}
          title="Learner profile & studio preferences"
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
            <div class="studio-prefs">
              <div class="muted small-note">Studio Preferences</div>
              <div class="studio-pref-row">
                <button type="button" class="secondary small" onclick={toggleTheme}>
                  {theme === 'dark' ? '☀ Light' : '☾ Dark'}
                </button>
                <button
                  type="button"
                  class="secondary small"
                  onclick={() => setBigScreenMode(!bigScreenMode)}
                >
                  {bigScreenMode ? '🎮 Big Screen On' : '🎮 Big Screen'}
                </button>
                <button
                  type="button"
                  class="secondary small"
                  onclick={() => {
                    profileMenuOpen = false;
                    showOnboardingModal = true;
                  }}
                >
                  ⚙ Setup
                </button>
              </div>
              <label class="native-lang-pref">
                <span class="muted small-note">Native Language</span>
                <select
                  class="native-lang-select"
                  value={(config && config.nativeLanguage) || 'en'}
                  onchange={async (e) => {
                    const updated = await updateUserPreferences({
                      nativeLanguage: e.currentTarget.value
                    }).catch(() => null);
                    if (updated) {
                      config = updated;
                      setTimeout(checkSpeechProgressNow, 350);
                    }
                  }}
                >
                  {#each VOICE_LANGUAGES as lang}
                    <option value={lang.iso}>{lang.label}</option>
                  {/each}
                </select>
              </label>
            </div>
          </div>
        {/if}
      </div>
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

    {#if speechProgress && speechProgress.active}
      <div class="card speech-progress-banner">
        <div class="sp-row">
          <strong>⬇ Preparing Offline Voice &amp; Speech</strong>
          <span class="muted" style="font-size:0.84rem;">
            {speechProgress.stage}
            {#if speechProgress.totalMb}
              · {speechProgress.downloadedMb} / {speechProgress.totalMb} MB
            {:else if speechProgress.downloadedMb > 0}
              · {speechProgress.downloadedMb} MB
            {/if}
            {#if speechProgress.speedMbps > 0}
              · {speechProgress.speedMbps} MB/s
            {/if}
          </span>
          <strong style="margin-left:auto;color:var(--cyan);">{speechProgress.percent}%</strong>
        </div>
        <div class="sp-bar">
          <div class="sp-fill" style={`width:${speechProgress.percent}%`}></div>
        </div>
      </div>
    {/if}

    {#if llmProgress && llmProgress.active}
      <div class="card speech-progress-banner">
        <div class="sp-row">
          <strong>⬇ Preparing Optional Local Assistant</strong>
          <span class="muted" style="font-size:0.84rem;">
            {llmProgress.stage}
            {#if llmProgress.totalMb}
              · {Math.round(llmProgress.downloadedMb)} / {Math.round(llmProgress.totalMb)} MB
            {:else if llmProgress.downloadedMb > 0}
              · {Math.round(llmProgress.downloadedMb)} MB
            {/if}
            {#if llmProgress.speedMbps > 0}
              · {llmProgress.speedMbps.toFixed(1)} MB/s
            {/if}
          </span>
          <strong style="margin-left:auto;color:var(--cyan);">{llmProgress.percent}%</strong>
        </div>
        <div class="sp-bar">
          <div class="sp-fill" style={`width:${llmProgress.percent}%`}></div>
        </div>
      </div>
    {:else if llmProgress && !llmProgress.active && llmProgress.error && !llmErrorDismissed}
      <ActionableError
        title="Optional Local Assistant Download Needs Attention"
        explanation={llmProgress.error}
        severity="warning"
        code="LLM_DOWNLOAD_PAUSED"
        technicalDetail={llmProgress.error}
        autoFixLabel="Retry Assistant Download"
        appVersion={(config && config.appVersion) || ''}
        onFix={async () => {
          llmErrorDismissed = false;
          installLocalLlmPreset('auto').catch(() => {});
          setTimeout(checkLlmProgressNow, 250);
          return 'Retrying download in background…';
        }}
        onDismiss={() => (llmErrorDismissed = true)}
      />
    {/if}

    <!-- Friendly Zero-CLI First-Launch Setup Wizard (Library + 2 Bundles/Barebones + Seeding/Data Limit) -->
    {#if (config && !config.setupComplete) || showOnboardingModal}
      <OnboardingWizard
        {config}
        onConfigUpdated={(updated) => (config = updated)}
        onCompleted={async () => {
          showOnboardingModal = false;
          await refreshAll();
          setTimeout(checkSpeechProgressNow, 400);
          setTimeout(checkLlmProgressNow, 500);
        }}
        onClose={config && config.setupComplete ? () => (showOnboardingModal = false) : null}
      />
    {/if}

    {#if quickGuideOpen}
      <div class="card quick-guide-card">
        <div class="qg-head">
          <div>
            <strong>How Anamnesis Works</strong>
            <div class="muted small-note">Offline-first learning, zero lock-in, everything on your own disk.</div>
          </div>
          <button type="button" class="secondary small" onclick={() => (quickGuideOpen = false)}>Close</button>
        </div>
        <div class="qg-grid">
          <div class="qg-item">
            <strong>🗺️ Atlas &amp; Outlines</strong>
            <p class="muted small-note">Explore concepts on the hex map, shelve 0 MB Khan Academy &amp; open outlines, or import local lecture folders and PDFs.</p>
          </div>
          <div class="qg-item">
            <strong>⚡ Practice &amp; Arcade</strong>
            <p class="muted small-note">Study spaced-repetition Expeditions, Anki decks, interactive pronunciation labs, and reward-free arcade games.</p>
          </div>
          <div class="qg-item">
            <strong>🏛️ World of Loci</strong>
            <p class="muted small-note">Anchor ideas to real-world places, browse human-crafted lore, and install open-source tool plugins strictly on demand.</p>
          </div>
          <div class="qg-item">
            <strong>🌱 P2P &amp; Seed Bank</strong>
            <p class="muted small-note">Sync with friends via Invite Codes and donate spare space/bandwidth to replace energy-heavy data centers.</p>
          </div>
        </div>
        <div class="welcome-actions" style="margin-top:0.75rem;">
          <button
            type="button"
            class="small"
            onclick={() => {
              quickGuideOpen = false;
              pendingOpenSubjectExplorer = true;
              activeTab = 'courses';
            }}
          >
            + Add Subject / Outline
          </button>
          <button
            type="button"
            class="secondary small"
            onclick={() => {
              quickGuideOpen = false;
              showOnboardingModal = true;
            }}
          >
            ⚙ Re-run Setup Wizard
          </button>
        </div>
      </div>
    {/if}

    {#key profiles.activeUserId || 'default'}
      {#if activeTab === 'courses'}
        <CoursesView
          {courses}
          {lociWorld}
          {config}
          {streak}
          initialJump={pendingLessonJump}
          onClearInitialJump={() => (pendingLessonJump = null)}
          openSubjectExplorerRequested={pendingOpenSubjectExplorer}
          onClearOpenSubjectExplorer={() => (pendingOpenSubjectExplorer = false)}
          onStartExpedition={(opts) => {
            pendingExpedition = opts || {};
            activeTab = 'practice';
          }}
          onStartArcade={(opts) => {
            pendingArcade = opts || {};
            activeTab = 'practice';
          }}
          onStartConversation={(opts) => {
            pendingConversation = opts || {};
            activeTab = 'practice';
          }}
          onRefresh={refreshAll}
          onConfigUpdated={(updated) => (config = updated)}
        />
      {:else if activeTab === 'practice'}
        <PracticeView
          {lociWorld}
          nativeLanguage={(config && config.nativeLanguage) || 'en'}
          practiceVoiceStyle={(config && config.practiceVoiceStyle) || ''}
          practiceVoiceSource={(config && config.practiceVoiceSource) || ''}
          practiceOverrideInstructor={Boolean(config?.practiceOverrideInstructor)}
          autoImportOpenDecks={Boolean(config?.autoImportOpenDecks)}
          {pendingExpedition}
          onClearPendingExpedition={() => (pendingExpedition = null)}
          {pendingArcade}
          onClearPendingArcade={() => (pendingArcade = null)}
          {pendingConversation}
          onClearPendingConversation={() => (pendingConversation = null)}
          onAddSubject={() => {
            pendingOpenSubjectExplorer = true;
            activeTab = 'courses';
          }}
          onConfigUpdated={(updated) => (config = updated)}
          onStreakUpdated={(s) => {
            if (s) streak = s;
          }}
          onJumpToLesson={(target) => {
            pendingLessonJump = target;
            activeTab = 'courses';
          }}
        />
      {:else if activeTab === 'loci'}
        <LociWorldView
          {lociWorld}
          {streak}
          onJumpToLesson={(target) => {
            pendingLessonJump = target;
            activeTab = 'courses';
          }}
        />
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

  .speech-progress-banner {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    padding: 0.7rem 0.95rem;
    border-left: 4px solid var(--cyan);
  }

  .sp-row {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    flex-wrap: wrap;
    font-size: 0.88rem;
  }

  .sp-bar {
    height: 7px;
    border-radius: 999px;
    background: var(--border);
    overflow: hidden;
  }

  .sp-fill {
    height: 100%;
    border-radius: 999px;
    background: var(--cyan);
    transition: width 0.25s ease;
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
    max-width: 1360px;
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

  .studio-prefs {
    border-top: 1px solid var(--border);
    margin-top: 0.65rem;
    padding-top: 0.6rem;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .studio-pref-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.35rem;
  }

  .native-lang-pref {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    margin-top: 0.2rem;
  }

  .native-lang-select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 7px;
    padding: 0.32rem 0.5rem;
    font: inherit;
    font-size: 0.82rem;
  }

  .flame-menu-wrap {
    position: relative;
  }

  .flame-pill {
    display: inline-flex;
    align-items: center;
    gap: 0.55rem;
    padding: 0.32rem 0.7rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--card-bg);
    color: var(--text);
    box-shadow: none;
    cursor: pointer;
    font-size: 0.78rem;
  }

  .flame-pill:hover {
    border-color: var(--cyan);
  }

  .mini-meter {
    display: inline-flex;
    align-items: center;
    gap: 0.3rem;
  }

  .mini-meter-label {
    font-size: 0.72rem;
    font-weight: 700;
    color: var(--muted);
  }

  .mini-track {
    width: 34px;
    height: 6px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.14);
    overflow: hidden;
    display: inline-block;
  }

  .flame-track {
    width: 100%;
    height: 9px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
    overflow: hidden;
  }

  .mini-fill {
    display: block;
    height: 100%;
    border-radius: 999px;
    transition: width 0.25s ease;
  }

  .mini-fill.study {
    background: #17e8e2;
  }

  .flame-popover {
    width: 280px;
  }

  .flame-detail-row {
    margin-top: 0.45rem;
  }

  .flame-detail-label {
    display: flex;
    justify-content: space-between;
    font-size: 0.82rem;
    margin-bottom: 0.22rem;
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

  .quick-guide-card {
    border-color: var(--border-glow);
    margin-bottom: 1rem;
  }

  .qg-head {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 0.75rem;
    margin-bottom: 0.75rem;
  }

  .qg-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 0.65rem;
  }

  .qg-item {
    padding: 0.7rem 0.85rem;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .qg-item p {
    margin: 0.3rem 0 0;
    line-height: 1.4;
  }
</style>
