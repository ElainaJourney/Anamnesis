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
      appVersion: '0.1.0-web'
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

export async function listCourses() {
  if (!isTauriRuntime()) return [];
  return invoke('list_courses');
}

export async function getCourse(courseId) {
  return invoke('get_course', { courseId });
}

export async function getLessonMarkdown(courseId, moduleId, lessonId) {
  return invoke('get_lesson_markdown', { courseId, moduleId, lessonId });
}

export async function getQuiz(courseId, relativeQuizPath) {
  return invoke('get_quiz', { courseId, relativeQuizPath });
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

export async function listPracticeCards() {
  if (!isTauriRuntime()) return [];
  return invoke('list_practice_cards');
}
