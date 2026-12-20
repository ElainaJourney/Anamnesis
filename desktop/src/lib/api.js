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
    lastOpened: prefs.lastOpened ?? null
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
      totalEvents: 0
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

export async function pickAndImportDeckFile(deckTitle = null) {
  if (!isTauriRuntime()) return null;
  const selected = await openDialog({
    directory: false,
    multiple: false,
    title: 'Import Anki Export (.txt / .csv) Flashcard Deck',
    filters: [{ name: 'Anki / CSV Decks', extensions: ['txt', 'csv', 'tsv'] }]
  });
  if (!selected || typeof selected !== 'string') return null;
  return invoke('import_deck_file', { filePath: selected, deckTitle });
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

export async function completeOnboardingSetup({ bundle, seedBudgetMb, monthlyDataCapMb = null }) {
  if (!isTauriRuntime()) return null;
  return invoke('complete_onboarding_setup', {
    bundle,
    seedBudgetMb,
    monthlyDataCapMb: monthlyDataCapMb === null || monthlyDataCapMb === undefined ? null : Number(monthlyDataCapMb)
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
    return { totalExercises: 0, solvedExercises: 0, exercises: [] };
  }
  return invoke('extract_pdf_worksheet_exercises', { courseId, relativePdfPath });
}

export async function evaluateBeatUtterance(utterance, anchors, bridges = []) {
  if (!isTauriRuntime()) {
    return { kind: 'needsBridge', nextScene: null, anchorIndex: null, reply: null, score: 0, origin: null };
  }
  return invoke('evaluate_beat_utterance', { utterance, anchors, bridges });
}

export async function listCreatorSignals() {
  if (!isTauriRuntime()) return [];
  return invoke('list_creator_signals');
}

export async function logCreatorSignal(kind, subjectId, activityId, topic) {
  if (!isTauriRuntime()) return false;
  return invoke('log_creator_signal', { kind, subjectId, activityId, topic });
}
