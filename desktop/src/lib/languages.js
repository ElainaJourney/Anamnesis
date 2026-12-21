/**
 * languages.js — Shared voice-pack language metadata and locale helpers.
 *
 * Used by OnboardingWizard, Studio Preferences (App.svelte), Conversations (DialogueBeatSandbox),
 * and Pronunciation Trainer (ProsodyLabView) so every subject shares one consistent list.
 */

export const VOICE_LANGUAGES = [
  { iso: 'en', label: 'English', bcp47: 'en-US' },
  { iso: 'de', label: 'Deutsch', bcp47: 'de-DE' },
  { iso: 'es', label: 'Español', bcp47: 'es-ES' },
  { iso: 'fr', label: 'Français', bcp47: 'fr-FR' },
  { iso: 'it', label: 'Italiano', bcp47: 'it-IT' },
  { iso: 'pt', label: 'Português', bcp47: 'pt-BR' },
  { iso: 'nl', label: 'Nederlands', bcp47: 'nl-NL' },
  { iso: 'pl', label: 'Polski', bcp47: 'pl-PL' },
  { iso: 'sv', label: 'Svenska', bcp47: 'sv-SE' },
  { iso: 'uk', label: 'Українська', bcp47: 'uk-UA' },
  { iso: 'ru', label: 'Русский', bcp47: 'ru-RU' },
  { iso: 'zh', label: '中文', bcp47: 'zh-CN' }
];

const EXTRA_BCP47 = {
  ja: 'ja-JP',
  ko: 'ko-KR'
};

export function normalizeLangIso(raw, fallback = '') {
  const clean = String(raw || '').trim().toLowerCase();
  if (!clean || clean === 'auto' || clean === 'c' || clean === 'posix') return fallback;
  const primary = clean.split(/[._-]/)[0];
  if (!/^[a-z]{2,3}$/.test(primary)) return fallback;
  return primary;
}

export function detectBrowserLanguageIso(fallback = 'en') {
  if (typeof navigator === 'undefined') return fallback;
  const nav = navigator.language || (navigator.languages && navigator.languages[0]) || '';
  return normalizeLangIso(nav, fallback);
}

export function toBcp47(iso, fallback = 'en-US') {
  const clean = normalizeLangIso(iso, '');
  if (!clean) return fallback;
  const entry = VOICE_LANGUAGES.find((l) => l.iso === clean);
  if (entry) return entry.bcp47;
  return EXTRA_BCP47[clean] || clean;
}

export function languageIsoFromUdc(udcCode, fallbackIso = 'en') {
  const code = String(udcCode || '').trim();
  if (code.startsWith('811.112.2')) return 'de';
  if (code.startsWith('811.133.1')) return 'fr';
  if (code.startsWith('811.134.2')) return 'es';
  if (code.startsWith('811.131.1')) return 'it';
  if (code.startsWith('811.134.3')) return 'pt';
  if (code.startsWith('811.112.5')) return 'nl';
  if (code.startsWith('811.521')) return 'ja';
  if (code.startsWith('811.581')) return 'zh';
  if (code.startsWith('811.531')) return 'ko';
  if (code.startsWith('811.111')) return 'en';
  return normalizeLangIso(fallbackIso, 'en');
}
