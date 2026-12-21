/**
 * adapters/khan-academy.js — On-demand Khan Academy Course, Article, Transcript & CS Challenge Adapter.
 *
 * Injected into the active tab by popup.js/sidebar.js via `activeTab` + `scripting.executeScript`.
 * Depends on: lib/spec.js, lib/html-to-md.js.
 *
 * Strictly DRM-free & CC BY-NC-SA 4.0 compliant:
 *   - Never scrapes YouTube streams; attaches `sourcePlatform: "kolibri:c9d7f950ab6b5a1199e3d6c10d7f0103"`
 *     so Anamnesis Desktop hydrates CC-licensed MP4s, VTTs & Perseus exercises from P2P / Freenet / Kolibri Studio.
 *   - Preserves the required attribution notice:
 *     "Note: All Khan Academy content is available for free at www.khanacademy.org"
 *   - Converts KaTeX `<annotation encoding="application/x-tex">` into clean Markdown math (`$...$` / `$$...$$`).
 *   - Extracts visible CS coding scratchpad starter code & instructions into `challenge.json`.
 */
(function () {
  'use strict';

  const KHAN_KOLIBRI_TAG = 'kolibri:c9d7f950ab6b5a1199e3d6c10d7f0103';
  const KHAN_LICENSE = 'CC-BY-NC-SA-4.0';
  const KHAN_NOTICE = 'Note: All Khan Academy content is available for free at www.khanacademy.org';

  const Spec = globalThis.AnamnesisSpec;
  const Md = globalThis.AnamnesisMarkdown;

  /**
   * Convert a raw HTML snippet containing KaTeX `<annotation encoding="application/x-tex">...</annotation>`
   * blocks into clean `$...$` / `$$...$$` math before DOM-to-Markdown conversion.
   */
  function normalizeKatexAnnotationsInHtml(html) {
    let out = String(html || '');
    // Display math blocks (`katex-display`)
    out = out.replace(
      /<span[^>]*class=["'][^"']*katex-display[^"']*["'][^>]*>[\s\S]*?<annotation[^>]*encoding=["']application\/x-tex["'][^>]*>([\s\S]*?)<\/annotation>[\s\S]*?<\/span>(?:\s*<\/span>)?/gi,
      (_, tex) => '$$' + String(tex || '').trim() + '$$'
    );
    // Inline math spans (`katex`)
    out = out.replace(
      /<span[^>]*class=["'][^"']*katex[^"']*["'][^>]*>[\s\S]*?<annotation[^>]*encoding=["']application\/x-tex["'][^>]*>([\s\S]*?)<\/annotation>[\s\S]*?<\/span>(?:\s*<\/span>)?/gi,
      (_, tex) => '$' + String(tex || '').trim() + '$'
    );
    // Standalone MathML annotation fallback
    out = out.replace(
      /<math[^>]*>[\s\S]*?<annotation[^>]*encoding=["']application\/x-tex["'][^>]*>([\s\S]*?)<\/annotation>[\s\S]*?<\/math>/gi,
      (_, tex) => '$' + String(tex || '').trim() + '$'
    );
    return out;
  }

  /** Format timestamped transcript cue pairs (`[{ time: "0:05", text: "..." }]`) as WebVTT. */
  function transcriptCuesToVtt(cues) {
    const list = Array.isArray(cues) ? cues : [];
    function parseSec(raw) {
      const parts = String(raw || '').trim().split(':').map((n) => Number(n));
      if (parts.some((n) => !Number.isFinite(n))) return 0;
      if (parts.length === 2) return parts[0] * 60 + parts[1];
      if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2];
      return 0;
    }
    function fmt(sec) {
      const s = Math.max(0, Math.floor(sec));
      const hh = String(Math.floor(s / 3600)).padStart(2, '0');
      const mm = String(Math.floor((s % 3600) / 60)).padStart(2, '0');
      const ss = String(s % 60).padStart(2, '0');
      return hh + ':' + mm + ':' + ss + '.000';
    }
    const lines = ['WEBVTT', ''];
    for (let i = 0; i < list.length; i++) {
      const txt = String(list[i].text || '').trim();
      if (!txt) continue;
      const start = parseSec(list[i].time);
      const nextStart = i + 1 < list.length ? parseSec(list[i + 1].time) : start + 5;
      const end = nextStart > start ? nextStart : start + 4;
      lines.push(String(i + 1));
      lines.push(fmt(start) + ' --> ' + fmt(end));
      lines.push(txt);
      lines.push('');
    }
    return lines.length > 2 ? lines.join('\n') : '';
  }

  /** Build a SPEC CodingChallenge object from scraped CS scratchpad fields. */
  function buildChallengePayload(meta) {
    const starter = String((meta && meta.starterCode) || '').trim();
    if (!starter) return null;
    const rawUrl = String((meta && meta.url) || '').toLowerCase();
    const lang = rawUrl.includes('/sql')
      ? 'sql'
      : rawUrl.includes('/html-css')
        ? 'html_css'
        : rawUrl.includes('/computer-programming')
          ? 'pjs_canvas'
          : 'javascript';
    const title = String((meta && meta.title) || 'Khan Academy Coding Challenge').trim();
    const idSlug = Spec && Spec.slugify ? Spec.slugify(title) : title.toLowerCase().replace(/[^a-z0-9]+/g, '-');
    return {
      id: 'ka-ext-' + idSlug,
      title: title,
      language: lang,
      instructionsMd: String((meta && meta.instructions) || 'Complete the interactive coding challenge offline.').trim(),
      starterCode: starter,
      solutionCode: '',
      hints: Array.isArray(meta && meta.hints) ? meta.hints : [],
      steps: [
        {
          id: 'manual-check',
          description: 'Run your code offline and verify your output matches the prompt',
          testExpr: 'true'
        }
      ],
      concepts: []
    };
  }

  // Expose pure helpers for tests/verify.py (JSC / Node).
  globalThis.AnamnesisKhanAdapter = {
    KHAN_KOLIBRI_TAG: KHAN_KOLIBRI_TAG,
    KHAN_LICENSE: KHAN_LICENSE,
    KHAN_NOTICE: KHAN_NOTICE,
    normalizeKatexAnnotationsInHtml: normalizeKatexAnnotationsInHtml,
    transcriptCuesToVtt: transcriptCuesToVtt,
    buildChallengePayload: buildChallengePayload
  };

  if (typeof document === 'undefined' || !Spec || !Md) return;
  if (globalThis.__ANAMNESIS_KHAN_LOADED__) return;
  globalThis.__ANAMNESIS_KHAN_LOADED__ = true;

  let batchCancelled = false;

  function detectKhanPage() {
    const url = (typeof window !== 'undefined' && window.location && window.location.href) || '';
    const crumbs = Array.from(document.querySelectorAll('nav[aria-label*="breadcrumb" i] a, [data-test-id*="breadcrumb"] a'))
      .map((a) => (a.textContent || '').trim())
      .filter(Boolean);
    const headingEl = document.querySelector('h1');
    const title = (headingEl && headingEl.textContent ? headingEl.textContent.trim() : '') ||
      String(document.title || '').replace(/\s*[|\-–]\s*Khan Academy.*$/i, '').trim() ||
      'Khan Academy Lesson';
    const courseTitle = crumbs[1] || crumbs[0] || 'Khan Academy Course';
    const unitTitle = crumbs[2] || 'Unit 1';
    const isVideo = /\/v\//i.test(url) || Boolean(document.querySelector('[data-test-id*="video"], iframe[src*="youtube"]'));
    const isExercise = /\/e\//i.test(url) || Boolean(document.querySelector('.perseus-renderer, [data-test-id*="exercise"]'));
    const isArticle = /\/a\//i.test(url) || Boolean(document.querySelector('article, .perseus-article'));
    const isChallenge = /\/(p|pc|pt|pp)\//i.test(url) || Boolean(document.querySelector('.ace_editor, .cm-content, [data-test-id*="scratchpad"]'));
    return {
      url: url,
      title: title,
      courseTitle: courseTitle,
      unitTitle: unitTitle,
      isKhan: Spec.isKhanAcademyUrl ? Spec.isKhanAcademyUrl(url) : /khanacademy\.org/i.test(url),
      isVideo: isVideo,
      isExercise: isExercise,
      isArticle: isArticle,
      isChallenge: isChallenge
    };
  }

  function extractArticleMarkdown() {
    const container = document.querySelector('[data-test-id*="article"], article, .perseus-article, main');
    if (!container) return '';
    const cleanedHtml = normalizeKatexAnnotationsInHtml(container.innerHTML || '');
    const tmp = document.createElement('div');
    tmp.innerHTML = cleanedHtml;
    tmp.querySelectorAll('nav, button, script, style, svg.katex-svg').forEach((n) => n.remove());
    if (Md.htmlToMarkdown) {
      return Md.htmlToMarkdown(tmp.innerHTML || '').trim();
    }
    return (tmp.textContent || '').trim();
  }

  function extractTranscriptCues() {
    const rows = Array.from(document.querySelectorAll('[data-test-id*="transcript"] li, .transcript-cue, [role="listitem"]'));
    const cues = [];
    for (const row of rows) {
      const text = (row.textContent || '').replace(/\s+/g, ' ').trim();
      const m = text.match(/^(\d{1,2}:\d{2}(?::\d{2})?)\s+(.+)$/);
      if (m) cues.push({ time: m[1], text: m[2] });
    }
    return cues;
  }

  function extractScratchpadChallenge(info) {
    const ace = document.querySelector('.ace_content');
    const cm = document.querySelector('.cm-content');
    const pre = document.querySelector('[data-test-id*="scratchpad"] pre, [data-test-id*="code-editor"] textarea');
    let starter = '';
    if (pre && 'value' in pre && pre.value) starter = String(pre.value);
    else if (cm) starter = String(cm.textContent || '');
    else if (ace) starter = String(ace.textContent || '');
    else if (pre) starter = String(pre.textContent || '');
    if (!starter.trim()) return null;
    const promptEl = document.querySelector('[data-test-id*="instructions"], [data-test-id*="challenge-step"], .scratchpad-instructions');
    return buildChallengePayload({
      url: info.url,
      title: info.title,
      instructions: promptEl ? (promptEl.textContent || '').trim() : '',
      starterCode: starter
    });
  }

  function collectUnitLinks(info) {
    const seen = new Set();
    const lessons = [];
    const anchors = Array.from(document.querySelectorAll('a[href*="/v/"], a[href*="/a/"], a[href*="/e/"], a[href*="/pc/"], a[href*="/pp/"]'));
    for (const a of anchors) {
      const href = a.href || '';
      if (!href || seen.has(href)) continue;
      seen.add(href);
      const t = (a.textContent || '').replace(/\s+/g, ' ').trim();
      if (!t || t.length > 160) continue;
      lessons.push({ title: t, url: href });
    }
    if (lessons.length === 0) {
      lessons.push({ title: info.title, url: info.url });
    }
    return lessons;
  }

  function buildKhanManifest(info, lessonItems) {
    const courseSlug = 'ka-ext-' + Spec.slugify(info.courseTitle);
    const modId = 'u1-' + Spec.slugify(info.unitTitle);
    const lessons = lessonItems.map((it, idx) => {
      const lid = Spec.formatOrderedId ? Spec.formatOrderedId(idx + 1, it.title, 'l') : ('l' + (idx + 1));
      return {
        id: lid,
        title: it.title,
        sourceUrl: it.url,
        assets: [
          {
            type: 'video',
            file: 'video.mp4',
            sourcePlatform: KHAN_KOLIBRI_TAG,
            externalUrl: it.url,
            status: 'outline'
          }
        ]
      };
    });
    return Spec.buildCourseManifest({
      id: courseSlug,
      title: info.courseTitle,
      instructor: 'Khan Academy',
      license: KHAN_LICENSE,
      sourcePlatform: 'khan-academy-outline',
      sourceUrl: info.url,
      modules: [
        {
          id: modId,
          title: info.unitTitle,
          lessons: lessons
        }
      ]
    });
  }

  async function archiveCurrentKhanLesson(opts) {
    const info = detectKhanPage();
    const manifest = buildKhanManifest(info, [{ title: info.title, url: info.url }]);
    const mod = manifest.modules[0];
    const lesson = mod.lessons[0];
    const lessonDir = 'courses/' + manifest.id + '/' + mod.id + '/' + lesson.id;
    const files = [];
    const assets = [];

    const bodyMd = extractArticleMarkdown();
    const mdLines = [
      '# ' + info.title,
      '',
      bodyMd || 'Open this lesson in Anamnesis Desktop and click **Download Lesson Media** to fetch the offline video, captions, and interactive Perseus exercises.',
      '',
      '## License & Attribution',
      '',
      '> **' + KHAN_NOTICE + '**',
      '> Sourced from [Khan Academy](' + info.url + ') under **' + KHAN_LICENSE + '** (Non-Commercial).',
      '> Independent open-source player — not affiliated with, sponsored, or endorsed by Khan Academy.'
    ];
    files.push({ path: lessonDir + '/lesson.md', mime: 'text/markdown;charset=utf-8', text: mdLines.join('\n') });
    assets.push({ type: 'notes', file: 'lesson.md', status: 'archived' });

    const cues = extractTranscriptCues();
    const vtt = transcriptCuesToVtt(cues);
    if (vtt) {
      files.push({ path: lessonDir + '/captions.vtt', mime: 'text/vtt;charset=utf-8', text: vtt });
      assets.push({ type: 'captions', file: 'captions.vtt', status: 'archived' });
    }

    const challenge = extractScratchpadChallenge(info);
    if (challenge) {
      files.push({
        path: lessonDir + '/challenge.json',
        mime: 'application/json;charset=utf-8',
        text: JSON.stringify(challenge, null, 2)
      });
      assets.push({
        type: 'challenge',
        file: 'challenge.json',
        sourcePlatform: 'khan-academy-scratchpad',
        externalUrl: info.url,
        status: 'archived'
      });
    }

    assets.push({
      type: 'video',
      file: 'video.mp4',
      sourcePlatform: KHAN_KOLIBRI_TAG,
      externalUrl: info.url,
      status: 'outline'
    });
    lesson.assets = assets;

    const saveRes = await Spec.sendRuntimeMessage({
      type: 'SAVE_COURSE_BATCH',
      manifest: manifest,
      files: files,
      directDownloads: [],
      linkEntries: [],
      streamsByLesson: {},
      singleLesson: true,
      writeToDisk: !(opts && opts.writeToDisk === false)
    });

    return {
      ok: Boolean(saveRes && saveRes.ok),
      courseId: manifest.id,
      courseTitle: manifest.title,
      moduleId: mod.id,
      lessonId: lesson.id,
      lessonTitle: lesson.title,
      filesSaved: files.length,
      hasTranscript: Boolean(vtt),
      hasChallenge: Boolean(challenge),
      diskPath: saveRes && saveRes.diskPath ? saveRes.diskPath : ''
    };
  }

  if (Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.onMessage) {
    Spec.extApi.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (!msg || !msg.type) return false;
      if (msg.type === 'KHAN_INSPECT') {
        const info = detectKhanPage();
        sendResponse({
          ok: true,
          info: info,
          hasTranscript: extractTranscriptCues().length > 0,
          hasChallenge: Boolean(extractScratchpadChallenge(info))
        });
        return false;
      }
      if (msg.type === 'KHAN_SCAN_SYLLABUS') {
        const info = detectKhanPage();
        const items = collectUnitLinks(info);
        const manifest = buildKhanManifest(info, items);
        Spec.sendRuntimeMessage({
          type: 'SAVE_COURSE_BATCH',
          manifest: manifest,
          files: [],
          directDownloads: [],
          linkEntries: [],
          streamsByLesson: {}
        }).then((saveRes) => {
          sendResponse({
            ok: Boolean(saveRes && saveRes.ok),
            courseId: manifest.id,
            courseTitle: manifest.title,
            modulesCount: manifest.modules.length,
            lessonsCount: items.length
          });
        }).catch((err) => sendResponse({ ok: false, error: err ? err.message : String(err) }));
        return true;
      }
      if (msg.type === 'KHAN_ARCHIVE_LESSON' || msg.type === 'KHAN_SCAN_FULL_COURSE') {
        batchCancelled = false;
        archiveCurrentKhanLesson(msg.options || {})
          .then((res) => sendResponse(res))
          .catch((err) => sendResponse({ ok: false, error: err ? err.message : String(err) }));
        return true;
      }
      if (msg.type === 'KHAN_CANCEL_SCAN') {
        batchCancelled = true;
        sendResponse({ ok: true, cancelled: batchCancelled });
        return false;
      }
      return false;
    });
  }
})();
