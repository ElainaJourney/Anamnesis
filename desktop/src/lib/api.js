/**
 * src/lib/api.js — Unified client bridge to `anamnesis-core` via Tauri v2 IPC.
 *
 * Inside the native Tauri app, calls `invoke(...)` directly against the Rust core.
 * When previewed in a regular browser (`npm run dev`), falls back cleanly to the
 * local HTTP bridge (`http://127.0.0.1:47291/api/v1/*`) if running.
 */
import { invoke, convertFileSrc } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';

export function isTauriRuntime() {
  return typeof window !== 'undefined' && Boolean(window.__TAURI_INTERNALS__);
}

/** Convert an absolute local disk file path into a playable `asset://` URL inside Tauri. */
export function toMediaUrl(absPath) {
  if (!absPath) return '';
  if (/^(https?:|data:|asset:|blob:)/i.test(absPath)) return absPath;
  return isTauriRuntime() ? convertFileSrc(absPath) : absPath;
}

export async function getAppConfig() {
  if (!isTauriRuntime()) {
    return {
      archiveRoot: '~/Downloads/Anamnesis',
      lociRoot: 'world/loci',
      bridgeUrl: 'http://127.0.0.1:47291',
      appVersion: '1.1.0-web',
      theme: 'dark',
      playbackRate: 1.0,
      setupComplete: true,
      nativeLanguage: 'en',
      prefetchNextLesson: false,
      lastOpened: null
    };
  }
  return invoke('get_app_config');
}

export async function pickAndSetArchiveRoot() {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title: 'Choose Your Anamnesis Archive Folder'
  });
  if (!selected || typeof selected !== 'string') return null;
  return invoke('set_archive_root', { newPath: selected });
}

export async function updateUserPreferences(prefs) {
  if (!isTauriRuntime()) return null;
  return invoke('update_user_preferences', {
    theme: prefs.theme ?? null,
    playbackRate: prefs.playbackRate ?? null,
    setupComplete: prefs.setupComplete ?? null,
    lastOpened: prefs.lastOpened ?? null,
    nativeLanguage: prefs.nativeLanguage ?? null,
    practiceVoiceStyle: prefs.practiceVoiceStyle ?? null,
    practiceVoiceSource: prefs.practiceVoiceSource ?? null,
    practiceOverrideInstructor: prefs.practiceOverrideInstructor ?? null,
    prefetchNextLesson: prefs.prefetchNextLesson ?? null
  });
}

export async function listCourses() {
  if (!isTauriRuntime()) return [];
  return invoke('list_courses');
}

export async function getCourse(courseId) {
  return invoke('get_course', { courseId });
}

export async function getCourseProgress(courseId) {
  if (!isTauriRuntime()) {
    return { courseId, completedLessons: [], videoPositions: {}, bestQuizScores: {} };
  }
  return invoke('get_course_progress', { courseId });
}

export async function getLessonMarkdown(courseId, moduleId, lessonId) {
  return invoke('get_lesson_markdown', { courseId, moduleId, lessonId });
}

export async function getQuiz(courseId, relativeQuizPath) {
  return invoke('get_quiz', { courseId, relativeQuizPath });
}

export async function getLessonQuizzes(courseId, moduleId, lessonId) {
  if (!isTauriRuntime()) return [];
  return invoke('get_lesson_quizzes', { courseId, moduleId, lessonId });
}

export async function getLessonMediaAssets(courseId, moduleId, lessonId) {
  if (!isTauriRuntime()) return [];
  return invoke('get_lesson_media_assets', { courseId, moduleId, lessonId });
}

export async function readBinaryAssetDataUrl(courseId, relativePath, mime) {
  if (!isTauriRuntime()) return '';
  return invoke('read_binary_asset_data_url', { courseId, relativePath, mime });
}

export async function resolveAssetPath(courseId, relativePath) {
  return invoke('resolve_asset_path', { courseId, relativePath });
}

export async function getLociWorld() {
  if (!isTauriRuntime()) {
    const resp = await fetch('http://127.0.0.1:47291/api/v1/loci').catch(() => null);
    if (resp && resp.ok) {
      const data = await resp.json();
      return data.world;
    }
    return { characters: [], locations: [], storyBeats: [], vaultPath: 'world/loci' };
  }
  return invoke('get_loci_world');
}

export async function getStreakSummary() {
  if (!isTauriRuntime()) {
    const resp = await fetch('http://127.0.0.1:47291/api/v1/summary').catch(() => null);
    if (resp && resp.ok) {
      const data = await resp.json();
      return data.summary;
    }
    return {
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
    };
  }
  return invoke('get_streak_summary');
}

export async function recordEvent(event) {
  if (!isTauriRuntime()) {
    await fetch('http://127.0.0.1:47291/api/v1/events', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ events: [event] })
    }).catch(() => {});
    return getStreakSummary();
  }
  return invoke('record_event', { event });
}

export async function addCustomFlashcard(deckTitle, front, back, notes = '') {
  if (!isTauriRuntime()) return 0;
  return invoke('add_custom_flashcard', { deckTitle, front, back, notes });
}

export async function pickAndImportDeckFile(deckTitle = null, udcCode = null) {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: false,
    multiple: false,
    title: 'Import Anki or CrowdAnki Deck (.apkg, .zip, deck.json, .csv)',
    filters: [
      {
        name: 'Anki & CrowdAnki Decks',
        extensions: ['apkg', 'colpkg', 'zip', 'json', 'txt', 'csv', 'tsv']
      }
    ]
  });
  if (!selected || typeof selected !== 'string') return null;
  return invoke('import_deck_file', { filePath: selected, deckTitle, udcCode: udcCode || null });
}

export async function importLocalDeckPath(filePath, deckTitle = null, udcCode = null) {
  if (!isTauriRuntime()) return null;
  return invoke('import_deck_file', { filePath, deckTitle, udcCode: udcCode || null });
}

export async function getUdcChildren(parentCode = null) {
  if (!isTauriRuntime()) return [];
  return invoke('get_udc_children', { parentCode: parentCode || null });
}

export async function getBeginnerDecksForUdc(udcCode) {
  if (!isTauriRuntime()) return [];
  return invoke('get_beginner_decks_for_udc', { udcCode });
}

export async function getConceptCartographyMap(udcWing = null) {
  if (!isTauriRuntime()) {
    return { nodes: [], edges: [], totalCourses: 0, totalDecks: 0, totalCards: 0, recommendedDecks: [] };
  }
  return invoke('get_concept_cartography_map', { udcWing: udcWing || null });
}

export async function getArcadeCatalog() {
  if (!isTauriRuntime()) {
    return {
      games: [
        { id: 'nebula_breaker', title: 'Nebula Breaker', tagline: 'Aim plasma bolts at the asteroid carrying the right recall match.', genre: 'Vector Space Shooter', icon: '☄️', accentHex: '#17e8e2', isStarter: true, unlockRuleKind: 'starter', unlockTarget: 0, unlockCurrent: 0, unlockLabel: 'Starter Cabinet', earnedByProgress: true, unlockedForTesting: true, playable: true },
        { id: 'starfall_relay', title: 'Starfall Relay', tagline: 'Intercept falling prompt comets by typing or tapping shield pads.', genre: 'Comet Shield Defense', icon: '🌠', accentHex: '#f42eb1', isStarter: true, unlockRuleKind: 'starter', unlockTarget: 0, unlockCurrent: 0, unlockLabel: 'Starter Cabinet', earnedByProgress: true, unlockedForTesting: true, playable: true },
        { id: 'gantry_sorter', title: 'Gantry Sorter', tagline: 'Route library crates down the matching glowing chute before drop.', genre: 'Library Conveyor Robotics', icon: '🦾', accentHex: '#ffd166', isStarter: true, unlockRuleKind: 'starter', unlockTarget: 0, unlockCurrent: 0, unlockLabel: 'Starter Cabinet', earnedByProgress: true, unlockedForTesting: true, playable: true },
        { id: 'constellation_weaver', title: 'Constellation Weaver', tagline: 'Connect matching prompt & answer stars to weave starlight shapes.', genre: 'Starlight Pair Weaving', icon: '✨', accentHex: '#b388ff', isStarter: false, unlockRuleKind: 'reviews_count', unlockTarget: 25, unlockCurrent: 0, unlockLabel: 'Earn at 25 reviews', earnedByProgress: false, unlockedForTesting: true, playable: true },
        { id: 'echo_volley', title: 'Echo Volley', tagline: 'Slide your paddle into the matching answer lane to keep the rally alive.', genre: 'Solarpunk Paddle Rally', icon: '🏓', accentHex: '#38e8b0', isStarter: false, unlockRuleKind: 'lessons_completed', unlockTarget: 3, unlockCurrent: 0, unlockLabel: 'Earn at 3 lessons completed', earnedByProgress: false, unlockedForTesting: true, playable: true }
      ],
      totalReviews: 0,
      completedLessons: 0,
      learnFlamePct: 0,
      testingUnlockAll: true
    };
  }
  return invoke('get_arcade_catalog');
}

export async function getArcadeCards(opts = {}) {
  if (!isTauriRuntime()) return [];
  return invoke('get_arcade_cards', {
    udcWing: opts.udcWing || null,
    branchId: opts.branchId || null,
    deckId: opts.deckId || null,
    limit: opts.limit || 30
  });
}

export async function getDeckDiscoverySnapshot() {
  if (!isTauriRuntime()) {
    return {
      installedDecks: [],
      recommendedCatalog: [],
      relevantCatalog: [],
      exploreSuggestions: [],
      allCatalog: [],
      localDownloadsApkg: []
    };
  }
  return invoke('get_deck_discovery_snapshot');
}

export async function installOpenCatalogDeck(deckId, udcCode = null) {
  if (!isTauriRuntime()) return null;
  return invoke('install_open_catalog_deck', { deckId, udcCode: udcCode || null });
}

export async function searchOpenAnkiCommons({ query = '', udcCode = null, udcLabel = null } = {}) {
  if (!isTauriRuntime()) return [];
  return invoke('search_open_anki_commons', {
    query: query || null,
    udcCode: udcCode || null,
    udcLabel: udcLabel || null
  });
}

export async function installOpenCommonsDeck({
  repoFullName = null,
  downloadUrl = null,
  assetHint = null,
  title,
  udcCode = null,
  license = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('install_open_commons_deck', {
    repoFullName: repoFullName || null,
    downloadUrl: downloadUrl || null,
    assetHint: assetHint || null,
    title,
    udcCode: udcCode || null,
    license: license || null
  });
}

export async function getCartographyAtlasBranches(udcWing = null) {
  if (!isTauriRuntime()) {
    return { branches: [], totalChartedNodes: 0, recommendedDecks: [] };
  }
  return invoke('get_cartography_atlas_branches', { udcWing: udcWing || null });
}

export async function buildPracticeExpedition(opts = {}) {
  if (!isTauriRuntime()) {
    return { sessionId: '', branchTitle: 'Daily Expedition', ankiStepCount: 0, gapFillStepCount: 0, steps: [] };
  }
  return invoke('build_practice_expedition', {
    udcWing: opts.udcWing || null,
    courseId: opts.courseId || null,
    branchId: opts.branchId || null,
    deckId: opts.deckId || null,
    maxSteps: opts.maxSteps || 10
  });
}

export async function gradeExpeditionTypedAnswer(submitted, expected, languageIso = 'en') {
  if (!isTauriRuntime()) {
    const exact = String(submitted || '').trim().toLowerCase() === String(expected || '').trim().toLowerCase();
    return { passed: exact, exact, similarity: exact ? 1 : 0, feedbackHint: exact ? 'Spot on!' : `Expected: ${expected}` };
  }
  return invoke('grade_expedition_typed_answer', { submitted, expected, languageIso });
}

export async function listPracticeCards() {
  if (!isTauriRuntime()) return [];
  return invoke('list_practice_cards');
}

// ============================================================================
// Social, Friends & Progressive Decentralization (Levels 0-3)
// ============================================================================

export async function getSocialSnapshot() {
  if (!isTauriRuntime()) {
    return {
      identity: { peerId: 'anm_preview', displayName: 'Learner', avatarEmoji: '🧭', shareStreaks: true, p2pEndpoint: '' },
      myCard: null,
      inviteCode: '',
      friends: [],
      recentCheers: []
    };
  }
  return invoke('get_social_snapshot');
}

export async function updateLocalIdentity(patch) {
  if (!isTauriRuntime()) return null;
  return invoke('update_local_identity', {
    displayName: patch.displayName ?? null,
    avatarEmoji: patch.avatarEmoji ?? null,
    shareStreaks: patch.shareStreaks ?? null,
    p2pEndpoint: patch.p2pEndpoint ?? null
  });
}

export async function addFriendByInvite(inviteCode) {
  if (!isTauriRuntime()) return null;
  return invoke('add_friend_by_invite', { inviteCode });
}

export async function removeFriendById(peerId) {
  if (!isTauriRuntime()) return null;
  return invoke('remove_friend_by_id', { peerId });
}

export async function sendFriendCheer(toPeerId, emoji = '🔥', message = 'Nice streak!') {
  if (!isTauriRuntime()) return null;
  return invoke('send_friend_cheer', { toPeerId, emoji, message });
}

export async function listSocialPosts(channel = null) {
  if (!isTauriRuntime()) return [];
  return invoke('list_social_posts', { channel });
}

export async function createSocialPost(channel, text, udcCode = '') {
  if (!isTauriRuntime()) return null;
  return invoke('create_social_post', { channel, text, udcCode });
}

export async function getNetworkStatus() {
  if (!isTauriRuntime()) {
    return {
      config: {
        activeLevel: 'freenet',
        p2pEnabled: true,
        freenetEnabled: true,
        freenetNodeUrl: 'http://127.0.0.1:7509',
        reticulumEnabled: false,
        reticulumBridgeUrl: 'http://127.0.0.1:47292',
        keepBackgroundTray: true
      },
      transports: [],
      iroh: { enabled: true, online: false, nodeId: '', relayUrl: '', lastError: null },
      freenet: {
        enabled: true,
        mode: 'localMirror',
        online: false,
        gatewayUrl: 'http://127.0.0.1:7509',
        wsUrl: 'ws://127.0.0.1:7509/v1/contract/command',
        binaryPath: null,
        pendingOutbox: 0,
        localContracts: 0,
        lastError: null
      }
    };
  }
  return invoke('get_network_status');
}

export async function saveNetworkSettings(newConfig) {
  if (!isTauriRuntime()) return null;
  return invoke('save_network_settings', { newConfig });
}

export async function syncDirectPeersNow() {
  if (!isTauriRuntime()) return { syncedPeers: 0, failedPeers: 0, receivedCheers: 0, messages: [] };
  return invoke('sync_direct_peers_now');
}

export async function getSeedBank() {
  if (!isTauriRuntime()) {
    return {
      config: { enabled: true, budgetMb: 1024, monthlyDataCapMb: null },
      totalBytes: 0,
      onDeviceSharedBytes: 0,
      pinnedBytes: 0,
      budgetBytes: 1073741824,
      uploadedBytesThisMonth: 0,
      monthlyDataCapBytes: null,
      dataCapReached: false,
      lastSeederCount: 0,
      items: []
    };
  }
  return invoke('get_seed_bank');
}

export async function setSeedBankBudget(budgetMb) {
  if (!isTauriRuntime()) return null;
  return invoke('set_seed_bank_budget', { budgetMb });
}

export async function saveSeedBankPreferences(budgetMb, monthlyDataCapMb = null) {
  if (!isTauriRuntime()) return null;
  return invoke('save_seed_bank_preferences', {
    budgetMb,
    monthlyDataCapMb: monthlyDataCapMb === null || monthlyDataCapMb === undefined ? null : Number(monthlyDataCapMb)
  });
}

export async function recordWatchedVideoSeed({
  courseId,
  courseTitle,
  relativeVideoPath,
  lessonTitle
}) {
  if (!isTauriRuntime() || !courseId || !relativeVideoPath) return null;
  return invoke('record_watched_video_seed', {
    courseId,
    courseTitle: courseTitle || courseId,
    relativeVideoPath,
    lessonTitle: lessonTitle || ''
  });
}

export async function completeOnboardingSetup({
  bundle,
  seedBudgetMb,
  monthlyDataCapMb = null,
  nativeLanguage = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('complete_onboarding_setup', {
    bundle,
    seedBudgetMb,
    monthlyDataCapMb: monthlyDataCapMb === null || monthlyDataCapMb === undefined ? null : Number(monthlyDataCapMb),
    nativeLanguage: nativeLanguage || null
  });
}

export async function checkForAppUpdate() {
  if (!isTauriRuntime()) {
    return {
      available: false,
      currentVersion: '1.1.0-web',
      latestVersion: null,
      checkedSource: 'web-preview',
      message: 'Up to date (web preview).',
      update: null
    };
  }
  return invoke('check_for_app_update');
}

export async function downloadAppUpdate(update) {
  if (!isTauriRuntime()) {
    throw new Error('Downloading installers requires the native Anamnesis Desktop app.');
  }
  return invoke('download_app_update', { update });
}

export async function toggleSeedItemPin(contentHash, pinned) {
  if (!isTauriRuntime()) return null;
  return invoke('toggle_seed_item_pin', { contentHash, pinned: Boolean(pinned) });
}

export async function flushFreenetOutboxNow() {
  if (!isTauriRuntime()) return null;
  return invoke('flush_freenet_outbox_now');
}

export async function fetchFreenetNodeBinary() {
  if (!isTauriRuntime()) return null;
  return invoke('fetch_freenet_node_binary');
}

export async function getOnnxRuntimeStatus() {
  if (!isTauriRuntime()) {
    return {
      pluginInstalled: false,
      onnxLibraryReady: false,
      onnxLibraryPath: null,
      embeddingModelReady: false,
      piperReady: false,
      whisperReady: false,
      ocrModelReady: false,
      activeTtsEngine: 'none',
      activeSttEngine: 'none',
      installedWhisperTier: null,
      installedVoiceLanguages: [],
      recommendedTier: 'balanced',
      installedVoiceLanguages: [],
      installedVoiceStylesByLanguage: {},
      hardwareSummary: '',
      downloadProgress: {
        active: false,
        stage: '',
        percent: 0,
        downloadedMb: 0,
        totalMb: null,
        speedMbps: 0,
        error: null
      },
      pendingPdfOcrCount: 0,
      pendingVideoSttCount: 0,
      cachedEmbeddingsCount: 0,
      embeddingModelId: null,
      lastMessage: 'Web preview mode — ONNX status available in desktop app.'
    };
  }
  return invoke('get_onnx_runtime_status');
}

export async function fetchOnnxRuntimeCore() {
  if (!isTauriRuntime()) return null;
  return invoke('fetch_onnx_runtime_core');
}

export async function installAndRunTier2Embeddings() {
  if (!isTauriRuntime()) return null;
  return invoke('install_and_run_tier2_embeddings');
}

export async function searchTeacherClips(query, limit = 16) {
  if (!isTauriRuntime() || !String(query || '').trim()) return [];
  return invoke('search_teacher_clips', { query: String(query), limit });
}

export async function resolveLessonCaptionsPath(courseId, moduleId, lessonId) {
  if (!isTauriRuntime() || !courseId || !moduleId || !lessonId) return null;
  return invoke('resolve_lesson_captions_path', { courseId, moduleId, lessonId });
}

export async function synthesizeReadAloud(text, voiceId = null) {
  if (!isTauriRuntime() || !String(text || '').trim()) return null;
  return invoke('synthesize_read_aloud', { text: String(text), voiceId });
}

// ============================================================================
// Universal Decimal Classification (UDC — Open CC BY-SA Library Taxonomy)
// ============================================================================

export async function getUdcWings() {
  if (!isTauriRuntime()) return [];
  return invoke('get_udc_wings');
}

export async function searchUdc(query = '') {
  if (!isTauriRuntime()) return [];
  return invoke('search_udc', { query });
}

export async function setCourseUdc(courseId, code, label = '') {
  if (!isTauriRuntime()) return null;
  return invoke('set_course_udc', { courseId, code, label });
}

// ============================================================================
// Modular On-Demand Tool Plugins (`SPEC.md` Section 9)
// ============================================================================

export async function getPluginRegistry() {
  if (!isTauriRuntime()) {
    const resp = await fetch('http://127.0.0.1:47291/api/v1/plugins').catch(() => null);
    if (resp && resp.ok) {
      const data = await resp.json();
      return data.registry;
    }
    return { pluginsRoot: 'plugins', installed: [], catalog: [], missingDependencies: [] };
  }
  return invoke('get_plugin_registry');
}

export async function installToolPlugin(pluginId) {
  if (!isTauriRuntime()) return null;
  return invoke('install_tool_plugin', { pluginId });
}

export async function installCoursePlugin(courseId, pluginId) {
  if (!isTauriRuntime()) return null;
  return invoke('install_course_plugin', { courseId, pluginId });
}

export async function uninstallToolPlugin(pluginId) {
  if (!isTauriRuntime()) return null;
  return invoke('uninstall_tool_plugin', { pluginId });
}

// ============================================================================
// Safe Library Migration, Downloads Relay & Self-Healing Health
// ============================================================================

export async function pickDirectoryForMigration(title = 'Choose New Location for Your Anamnesis Library') {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title
  });
  return typeof selected === 'string' && selected ? selected : null;
}

export async function previewArchiveMigration(destinationPath) {
  if (!isTauriRuntime()) {
    throw new Error('Library migration requires the native Anamnesis Desktop app.');
  }
  return invoke('preview_archive_migration', { destinationPath });
}

export async function migrateArchiveRoot(destinationPath, deleteSourceAfterVerify = false) {
  if (!isTauriRuntime()) {
    throw new Error('Library migration requires the native Anamnesis Desktop app.');
  }
  return invoke('migrate_archive_root', {
    destinationPath,
    deleteSourceAfterVerify: Boolean(deleteSourceAfterVerify)
  });
}

export async function getArchiveHealth() {
  if (!isTauriRuntime()) {
    return {
      healthy: true,
      archiveRoot: '',
      usesDownloadsRelay: false,
      downloadsStagingRoot: '',
      pendingInboxFiles: 0,
      partFilesCount: 0,
      issues: []
    };
  }
  return invoke('get_archive_health');
}

export async function runArchiveAutofix(fixId) {
  if (!isTauriRuntime()) return '';
  return invoke('run_archive_autofix', { fixId });
}

export async function sweepDownloadsInboxNow() {
  if (!isTauriRuntime()) {
    return { movedFiles: 0, movedBytes: 0, mergedEvents: 0, skippedIncomplete: 0 };
  }
  return invoke('sweep_downloads_inbox_now');
}

// ============================================================================
// Multi-User & Shared Homelab Course Bank Profiles
// ============================================================================

export async function getProfilesSnapshot() {
  if (!isTauriRuntime()) {
    return {
      activeUserId: 'default',
      activeUser: { id: 'default', displayName: 'Learner', avatarEmoji: '🧭', createdAt: '', lastActiveAt: '' },
      userStateRoot: '~/Downloads/Anamnesis/users/default',
      sharedArchiveReadOnly: false,
      usingCustomStateFolder: false,
      users: [{ id: 'default', displayName: 'Learner', avatarEmoji: '🧭', createdAt: '', lastActiveAt: '' }]
    };
  }
  return invoke('get_profiles_snapshot');
}

export async function createLearnerProfile(displayName, avatarEmoji = '🧭') {
  if (!isTauriRuntime()) return null;
  return invoke('create_learner_profile', { displayName, avatarEmoji });
}

export async function switchLearnerProfile(userId) {
  if (!isTauriRuntime()) return null;
  return invoke('switch_learner_profile', { userId });
}

export async function pickAndSetPersonalStateFolder() {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title: 'Choose Private Folder for Your Progress (Homelab / Shared Bank Mode)'
  });
  if (!selected || typeof selected !== 'string') return null;
  return invoke('set_personal_state_folder', { customPath: selected });
}

export async function resetPersonalStateFolder() {
  if (!isTauriRuntime()) return null;
  return invoke('set_personal_state_folder', { customPath: null });
}

export async function getSavedQuizAnswers(quizKey) {
  if (!isTauriRuntime() || !quizKey) return null;
  return invoke('get_saved_quiz_answers', { quizKey });
}

export async function saveQuizAnswers(quizKey, answers, submitted) {
  if (!isTauriRuntime() || !quizKey) return null;
  return invoke('save_quiz_answers', { quizKey, answers, submitted: Boolean(submitted) });
}

// ============================================================================
// Library Analysis Insights, PDF Worksheet Practice & Dialogue Beats Sandbox
// ============================================================================

export async function getLibraryAnalysis() {
  if (!isTauriRuntime()) return null;
  return invoke('get_library_analysis');
}

export async function refreshLibraryAnalysis() {
  if (!isTauriRuntime()) {
    throw new Error('Library analysis requires the native Anamnesis Desktop app.');
  }
  return invoke('refresh_library_analysis');
}

export async function extractPdfWorksheetExercises(courseId, relativePdfPath) {
  if (!isTauriRuntime()) {
    return {
      pdfSha256: '',
      totalExercises: 0,
      solvedExercises: 0,
      unresolvedCandidateCount: 0,
      rescuedCount: 0,
      usedOcrCache: false,
      exercises: []
    };
  }
  return invoke('extract_pdf_worksheet_exercises', { courseId, relativePdfPath });
}

export async function rescuePdfWorksheetWithLlm(courseId, relativePdfPath) {
  if (!isTauriRuntime()) return null;
  return invoke('rescue_pdf_worksheet_with_llm', { courseId, relativePdfPath });
}

export async function reviewRescuedWorksheetItem({
  courseId,
  relativePdfPath,
  exerciseId,
  action,
  updatedAnswer = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('review_rescued_worksheet_item', {
    courseId,
    relativePdfPath,
    exerciseId,
    action,
    updatedAnswer: updatedAnswer || null
  });
}

export async function evaluateBeatUtterance(utterance, anchors, bridges = []) {
  if (!isTauriRuntime()) {
    return { kind: 'needsBridge', nextScene: null, anchorIndex: null, reply: null, score: 0, origin: null };
  }
  return invoke('evaluate_beat_utterance', { utterance, anchors, bridges });
}

export async function listPracticeScenarios() {
  if (!isTauriRuntime()) return [];
  return invoke('list_practice_scenarios');
}

export async function listCreatorSignals() {
  if (!isTauriRuntime()) return [];
  return invoke('list_creator_signals');
}

export async function logCreatorSignal(kind, subjectId, activityId, topic) {
  if (!isTauriRuntime()) return false;
  return invoke('log_creator_signal', { kind, subjectId, activityId, topic });
}

export async function toggleCreatorSignalShare(signalId, approved) {
  if (!isTauriRuntime()) return [];
  return invoke('toggle_creator_signal_share', { signalId, approved: Boolean(approved) });
}

export async function createObsidianStubFromSignal(signalId) {
  if (!isTauriRuntime()) return '';
  return invoke('create_obsidian_stub_from_signal', { signalId });
}

export async function syncCommunityBridgePacks() {
  if (!isTauriRuntime()) return 0;
  return invoke('sync_community_bridge_packs');
}

// ============================================================================
// Zero-LLM Classical ML Smart Coach (BKT, Micro-Refreshers, Cloze, Contrast, CUSUM)
// ============================================================================

export async function getSmartCoachSnapshot(forceRefresh = false) {
  if (!isTauriRuntime()) {
    return {
      bktStates: [],
      refreshers: [],
      clozeDrills: [],
      leechPairs: [],
      goldilocks: [],
      fsrsProfile: {
        reviewPairs: 0,
        observedRetention: 0.9,
        stabilityMultiplier: 1.0,
        recommendedRetention: 0.9,
        calibrated: false,
        summary: 'Balanced default spacing.'
      },
      modelSizeMb: 0
    };
  }
  return invoke('get_smart_coach_snapshot', { forceRefresh });
}

export async function listProsodyDrills() {
  if (!isTauriRuntime()) return [];
  return invoke('list_prosody_drills');
}

export async function evaluateProsodyRecording(wavBase64, referenceCurve, focus) {
  if (!isTauriRuntime()) return null;
  return invoke('evaluate_prosody_recording', { wavBase64, referenceCurve, focus });
}

export async function evaluatePronunciationAttempt({
  wavBase64,
  referenceCurve,
  focus,
  expectedText,
  languageIso,
  courseId = null,
  fallbackTranscript = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('evaluate_pronunciation_attempt', {
    wavBase64,
    referenceCurve,
    focus,
    expectedText,
    languageIso,
    courseId,
    fallbackTranscript
  });
}

export async function getProsodyReferenceAudio({
  text,
  languageIso,
  focus,
  referenceCurve,
  courseId = null,
  moduleId = null,
  lessonId = null,
  mediaAsset = null,
  voiceStyle = null,
  characterId = null,
  preferTts = false,
  sceneAudio = null
}) {
  if (!isTauriRuntime()) {
    return { source: 'web_speech_fallback', filePath: null, wavDataUrl: null, spokenText: text };
  }
  return invoke('get_prosody_reference_audio', {
    text,
    languageIso,
    focus,
    referenceCurve,
    courseId,
    moduleId,
    lessonId,
    mediaAsset,
    voiceStyle,
    characterId,
    preferTts,
    sceneAudio
  });
}

export async function transcribeConversationAudio({
  wavBase64,
  languageIso,
  fallbackTranscript = null,
  vocabHints = null
}) {
  if (!isTauriRuntime()) {
    return {
      transcript: fallbackTranscript || '',
      sttSource: fallbackTranscript ? 'web_speech' : 'stt_unavailable',
      engineLabel: fallbackTranscript ? 'Browser Speech Recognition' : 'Offline Whisper Requires Desktop App',
      needsSttInstall: !fallbackTranscript
    };
  }
  return invoke('transcribe_conversation_audio', {
    wavBase64,
    languageIso,
    fallbackTranscript,
    vocabHints
  });
}

export async function evaluatePronunciation({ spokenText, expectedText, languageIso, courseId = null }) {
  if (!isTauriRuntime()) return null;
  return invoke('evaluate_pronunciation', { spokenText, expectedText, languageIso, courseId });
}

export async function warmNativeMic() {
  if (!isTauriRuntime()) return null;
  return invoke('warm_native_mic');
}

export async function startNativeMicRecording(includePreroll = true) {
  if (!isTauriRuntime()) return null;
  return invoke('start_native_mic_recording', { includePreroll: Boolean(includePreroll) });
}

export async function stopNativeMicRecording() {
  if (!isTauriRuntime()) return null;
  return invoke('stop_native_mic_recording');
}

export async function releaseNativeMic() {
  if (!isTauriRuntime()) return null;
  return invoke('release_native_mic');
}

export async function getNativeMicLiveStatus() {
  if (!isTauriRuntime()) {
    return {
      warm: false,
      recording: false,
      level: 0,
      speechDetected: false,
      trailingSilenceMs: 0,
      recordingMs: 0,
      shouldAutoStop: false
    };
  }
  return invoke('get_native_mic_live_status');
}

export async function warmSpeechRuntime() {
  if (!isTauriRuntime()) return null;
  return invoke('warm_speech_runtime');
}

export async function installLocalSpeechPack(
  languageIso = null,
  qualityTier = 'auto',
  voiceStyle = null
) {
  if (!isTauriRuntime()) return null;
  return invoke('install_local_speech_pack', { languageIso, qualityTier, voiceStyle });
}

export async function getSpeechDownloadProgress() {
  if (!isTauriRuntime()) {
    return {
      active: false,
      stage: '',
      percent: 0,
      downloadedMb: 0,
      totalMb: null,
      speedMbps: 0,
      error: null
    };
  }
  return invoke('get_speech_download_progress');
}

export async function dismissClozeDrill(drillId) {
  if (!isTauriRuntime() || !drillId) return;
  return invoke('dismiss_cloze_drill', { drillId });
}

export async function polishSmartCoachClozeWithLlm() {
  if (!isTauriRuntime()) return null;
  return invoke('polish_smart_coach_cloze_with_llm');
}

export async function getLlmBridgeStatus() {
  if (!isTauriRuntime()) {
    return {
      config: {
        enabled: false,
        providerMode: 'auto',
        selectedPreset: 'auto',
        idleUnloadSecs: 300,
        endpointUrl: 'http://127.0.0.1:11434/v1/chat/completions',
        model: 'auto'
      },
      reachable: false,
      detectedModels: [],
      activeModel: null,
      activeProvider: 'none',
      sidecarInstalled: false,
      sidecarRunning: false,
      installedGgufs: [],
      recommendedPreset: 'tiny',
      hardwareSummary: '',
      presets: [],
      downloadProgress: {
        active: false,
        stage: '',
        percent: 0,
        downloadedMb: 0,
        totalMb: null,
        speedMbps: 0,
        error: null
      },
      message: 'Preview mode (no local LLM).'
    };
  }
  return invoke('get_llm_bridge_status');
}

export async function saveLlmBridgeSettings({
  enabled,
  endpointUrl,
  model,
  providerMode = null,
  selectedPreset = null,
  idleUnloadSecs = null,
  allowPairedComputeBorrow = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('save_llm_bridge_settings', {
    enabled,
    endpointUrl,
    model,
    providerMode: providerMode || null,
    selectedPreset: selectedPreset || null,
    idleUnloadSecs: idleUnloadSecs === null ? null : Number(idleUnloadSecs),
    allowPairedComputeBorrow:
      allowPairedComputeBorrow === null ? null : Boolean(allowPairedComputeBorrow)
  });
}

export async function installLocalLlmPreset(presetId = 'auto') {
  if (!isTauriRuntime()) return null;
  return invoke('install_local_llm_preset', { presetId: presetId || 'auto' });
}

export async function getLlmDownloadProgress() {
  if (!isTauriRuntime()) {
    return {
      active: false,
      stage: '',
      percent: 0,
      downloadedMb: 0,
      totalMb: null,
      speedMbps: 0,
      error: null
    };
  }
  return invoke('get_llm_download_progress');
}

export async function stopLocalLlmSidecar() {
  if (!isTauriRuntime()) return null;
  return invoke('stop_local_llm_sidecar');
}

export async function runTier3LibraryPass() {
  if (!isTauriRuntime()) return null;
  return invoke('run_tier3_library_pass');
}

export async function reviewLibraryConceptEdge({ from, to, action, forceOverrideNative = false }) {
  if (!isTauriRuntime()) return null;
  return invoke('review_library_concept_edge', { from, to, action, forceOverrideNative });
}

export async function addCustomConceptEdge({
  from,
  to,
  kind = 'prerequisite',
  evidence = '',
  forceOverrideNative = false
}) {
  if (!isTauriRuntime()) return null;
  return invoke('add_custom_concept_edge', { from, to, kind, evidence, forceOverrideNative });
}

export async function getCharacterSocialContext(characterId) {
  if (!isTauriRuntime() || !characterId) return null;
  return invoke('get_character_social_context', { characterId });
}

export async function runConversationTurn(payload) {
  if (!isTauriRuntime()) return null;
  return invoke('run_conversation_turn', payload);
}

export async function finishConversationDebrief({
  sessionId,
  targetConcepts = [],
  flaggedGaps = [],
  subjectUdc = '',
  vocabLevel = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('finish_conversation_debrief', {
    sessionId,
    targetConcepts,
    flaggedGaps,
    subjectUdc: subjectUdc || null,
    vocabLevel: vocabLevel || null
  });
}

export async function getCommunityBridgePack(activityId) {
  if (!isTauriRuntime() || !activityId) return null;
  return invoke('get_community_bridge_pack', { activityId });
}

export async function promoteDetourToCommunityBridge({
  activityId,
  udcCode = '',
  sceneId,
  detourIntent = '',
  learnerUtterance,
  reply,
  nextScene
}) {
  if (!isTauriRuntime()) return null;
  return invoke('promote_detour_to_community_bridge', {
    activityId,
    udcCode: udcCode || null,
    sceneId,
    detourIntent: detourIntent || null,
    learnerUtterance,
    reply,
    nextScene
  });
}

export async function evaluateOpenResponseFeedback({
  courseId = null,
  subjectUdc = '',
  prompt,
  learnerResponse,
  expectedAnswer = null,
  teacherNotes = null
}) {
  if (!isTauriRuntime()) return null;
  return invoke('evaluate_open_response_feedback', {
    courseId: courseId || null,
    subjectUdc: subjectUdc || null,
    prompt,
    learnerResponse,
    expectedAnswer: expectedAnswer || null,
    teacherNotes: teacherNotes || null
  });
}

export async function previewProsodyCurveWav(referenceCurve, baseHz = 196.0) {
  if (!isTauriRuntime()) return null;
  return invoke('preview_prosody_curve_wav', { referenceCurve, baseHz });
}

export async function getAdaptiveLearningPath(udcWing = null) {
  if (!isTauriRuntime()) {
    return {
      activeUdcWing: udcWing,
      storyArcCount: 0,
      totalSteps: 0,
      completedSteps: 0,
      deduplicatedAngles: 0,
      nextStep: null,
      chapters: []
    };
  }
  return invoke('get_adaptive_learning_path', { udcWing });
}

export async function getSituationalAtlas(levelFilter = null) {
  if (!isTauriRuntime()) {
    return {
      levelFilter,
      totalMappedLessons: 0,
      totalMappedClips: 0,
      places: []
    };
  }
  return invoke('get_situational_atlas', { levelFilter });
}

export async function checkSessionPacing(samples) {
  if (!isTauriRuntime()) {
    return {
      shouldPause: false,
      sampleCount: 0,
      baselineMs: 0,
      recentAvgMs: 0,
      latencyRatio: 1,
      recentAccuracy: 1,
      cusumScore: 0,
      message: ''
    };
  }
  return invoke('check_session_pacing', { samples });
}

export async function testCharNgramMatch(a, b) {
  if (!isTauriRuntime()) {
    return { similarity: 0, foldedA: a || '', foldedB: b || '' };
  }
  return invoke('test_char_ngram_match', { a, b });
}

export async function pickAndImportLocalCourseFolder(titleOverride = null, udcCode = null) {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: true,
    multiple: false,
    title: 'Select a Course or Lecture Folder (Videos, Audio, PDFs, Notes)'
  });
  if (!selected || Array.isArray(selected)) return null;
  return invoke('import_local_course_source_cmd', {
    sourcePath: selected,
    titleOverride: titleOverride || null,
    udcCode: udcCode || null
  });
}

export async function pickAndImportLocalCoursePdf(titleOverride = null, udcCode = null) {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: false,
    multiple: false,
    title: 'Select a PDF Textbook or Workbook to Import as a Course',
    filters: [{ name: 'PDF Textbook / Workbook', extensions: ['pdf'] }]
  });
  if (!selected || Array.isArray(selected)) return null;
  return invoke('import_local_course_source_cmd', {
    sourcePath: selected,
    titleOverride: titleOverride || null,
    udcCode: udcCode || null
  });
}

// ============================================================================
// Canonical Subject Curriculum Outlines & P2P-First Kolibri/Open Hydration
// ============================================================================

export async function listCurriculumFrameworks(udcCode = null, query = null) {
  if (!isTauriRuntime()) return [];
  return invoke('list_curriculum_frameworks_cmd', {
    udcCode: udcCode || null,
    query: query || null
  });
}

export async function getComplementaryCourseSuggestions({
  focusCourseId = null,
  udcCode = null,
  limit = 3
} = {}) {
  if (!isTauriRuntime()) return [];
  return invoke('get_complementary_course_suggestions_cmd', {
    focusCourseId: focusCourseId || null,
    udcCode: udcCode || null,
    limit
  });
}

export async function installCurriculumOutline(frameworkId, udcCode = null, downloadMode = null) {
  if (!isTauriRuntime()) {
    throw new Error('Shelving course outlines requires the Anamnesis Desktop app.');
  }
  return invoke('install_curriculum_outline_cmd', {
    frameworkId,
    udcCode: udcCode || null,
    downloadMode: downloadMode || null
  });
}

export async function startFullCourseDownload(courseId) {
  if (!isTauriRuntime()) {
    throw new Error('Downloading full courses requires the Anamnesis Desktop app.');
  }
  return invoke('start_full_course_download_cmd', { courseId });
}

export async function getCourseDownloadProgress(courseId = null) {
  if (!isTauriRuntime()) return [];
  return invoke('get_course_download_progress_cmd', { courseId: courseId || null });
}

export async function cancelCourseDownload(courseId) {
  if (!isTauriRuntime()) return false;
  return invoke('cancel_course_download_cmd', { courseId });
}

export async function buildPlacementAssessment({ courseId = null, udcCode = null } = {}) {
  if (!isTauriRuntime()) {
    throw new Error('Placement tests require the Anamnesis Desktop app.');
  }
  return invoke('build_placement_assessment_cmd', {
    courseId: courseId || null,
    udcCode: udcCode || null
  });
}

export async function nextPlacementStage(totalStages, outcomes) {
  if (!isTauriRuntime()) return null;
  return invoke('next_placement_stage_cmd', { totalStages, outcomes });
}

export async function computePlacementFrontier(totalStages, outcomes) {
  if (!isTauriRuntime()) return 0;
  return invoke('compute_placement_frontier_cmd', { totalStages, outcomes });
}

export async function applyPlacementResult(request, downloadMode = null) {
  if (!isTauriRuntime()) {
    throw new Error('Saving placement results requires the Anamnesis Desktop app.');
  }
  return invoke('apply_placement_result_cmd', {
    request,
    downloadMode: downloadMode || null
  });
}

export async function hydrateOutlineLessonMedia(courseId, moduleId, lessonId) {
  if (!isTauriRuntime()) {
    throw new Error('Downloading outline lesson media requires the Anamnesis Desktop app.');
  }
  return invoke('hydrate_outline_lesson_media_cmd', {
    courseId,
    moduleId,
    lessonId
  });
}

export async function getLessonSimulationHtml(courseId, moduleId, lessonId) {
  if (!isTauriRuntime()) return null;
  return invoke('get_lesson_simulation_html', {
    courseId,
    moduleId,
    lessonId
  });
}

export async function getLessonChallenge(courseId, moduleId, lessonId) {
  if (!isTauriRuntime()) return null;
  return invoke('get_lesson_challenge', {
    courseId,
    moduleId,
    lessonId
  });
}

export async function getLessonInlineActivities(courseId, moduleId, lessonId, maxSteps = 6) {
  if (!isTauriRuntime()) {
    return { sessionId: '', branchTitle: 'Lesson Practice', ankiStepCount: 0, gapFillStepCount: 0, steps: [] };
  }
  return invoke('get_lesson_inline_activities', {
    courseId,
    moduleId,
    lessonId,
    maxSteps
  });
}
