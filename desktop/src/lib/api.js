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
      appVersion: '0.1.0-web',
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
        activeLevel: 'directP2p',
        p2pEnabled: true,
        freenetEnabled: false,
        freenetNodeUrl: 'http://127.0.0.1:7509',
        reticulumEnabled: false,
        reticulumBridgeUrl: 'http://127.0.0.1:47292',
        keepBackgroundTray: true
      },
      transports: [],
      iroh: { enabled: true, online: false, nodeId: '', relayUrl: '', lastError: null }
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
