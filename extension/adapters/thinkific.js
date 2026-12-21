/**
 * adapters/thinkific.js — On-demand Thinkific course, lesson, quiz & media adapter.
 *
 * Injected into the active tab by popup.js via `activeTab` + `scripting.executeScript`
 * (avoids requesting wildcard all-sites host permissions for custom-domain Thinkific schools).
 * Depends on: lib/spec.js, lib/html-to-md.js (injected right before this script).
 *
 * Capabilities:
 *   1. Syllabus scraping via same-origin `/api/course_player/v2/courses/<slug>` (DOM fallback).
 *   2. Current lesson archiving (DOM notes -> Markdown, PDFs, linked Google Forms,
 *      same-origin video iframe inspection for Wistia IDs, `.m3u8`, and full transcripts).
 *   3. Full-course batch scanning via Thinkific's same-origin Course Player API (including
 *      native Thinkific quizzes and `/api/course_player/v2/contents/<id>/play/<vid>`).
 *   4. Strict DRM-free boundary: Widevine/FairPlay/EME streams are flagged `"drm-protected"`
 *      and never bypassed, while surrounding text/transcripts/PDFs/quizzes are still archived.
 *
 * Message API (listened to from popup.js):
 *   - THINKIFIC_INSPECT          -> detect platform, streams, Wistia IDs, transcript, PDFs, forms
 *   - THINKIFIC_SCAN_SYLLABUS    -> save course.json structure only
 *   - THINKIFIC_ARCHIVE_LESSON   -> archive currently open lesson
 *   - THINKIFIC_SCAN_FULL_COURSE -> batch scan entire course with progress updates
 *   - THINKIFIC_CANCEL_SCAN      -> cancel in-flight batch scan
 */
(function () {
  'use strict';

  // Idempotent guard on `globalThis` (isolated per extension load in Firefox)
  if (globalThis.__ANAMNESIS_THINKIFIC_LOADED__) return;
  globalThis.__ANAMNESIS_THINKIFIC_LOADED__ = true;

  // IMPORTANT (Firefox): Read shared libs from `globalThis` (sandbox global), not only `window`
  const Spec = globalThis.AnamnesisSpec || window.AnamnesisSpec;
  const Md = globalThis.AnamnesisMarkdown || window.AnamnesisMarkdown;
  if (!Spec || !Md) return;

  // ===========================================================================
  // 1. Media Stream & DRM Detection Rules
  // ===========================================================================

  // Strict DRM markers for encrypted video streams (never matches prose like "license" or S3 query hashes!)
  const DRM_URL_RE = /(?:\bwidevine\b|\bfairplay\b|\bplayready\b|\bvdocipher\b|\binkrypt\b|[/_.-](?:drm|cenc)(?:[/_.-]|$)|drm[-_.]?license)/i;

  function isDrmProtectedUrl(rawUrl) {
    if (!rawUrl || typeof rawUrl !== 'string') return false;
    try {
      const base = (typeof window !== 'undefined' && window.location && window.location.href) || 'https://example.invalid/';
      const parsed = new URL(rawUrl, base);
      if (DRM_URL_RE.test(parsed.hostname + parsed.pathname)) return true;
      for (const k of ['encryption', 'drm', 'key_system']) {
        const val = parsed.searchParams.get(k);
        if (val && DRM_URL_RE.test(val)) return true;
      }
      return false;
    } catch (_) {
      return DRM_URL_RE.test(String(rawUrl).split('?')[0].split('#')[0]);
    }
  }

  const STREAM_PATTERNS = [
    { kind: 'hls', re: /\.m3u8(\?|$|#)/i },
    { kind: 'dash', re: /\.mpd(\?|$|#)/i },
    { kind: 'mp4', re: /\.(mp4|m4v|webm)(\?|$|#)/i },
    { kind: 'audio', re: /\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(\?|$|#)/i },
    { kind: 'captions', re: /\.(vtt|srt)(\?|$|#)/i },
    { kind: 'pdf', re: /\.pdf(\?|$|#)/i },
    { kind: 'embed', re: /(fast\.wistia\.(net|com)\/embed|player\.vimeo\.com\/video|youtube\.com\/embed|youtu\.be\/|video-player\.thinkific\.com|videodelivery\.net|iframe\.mediadelivery\.net)/i }
  ];

  // Runtime state for passive stream sniffing & batch scan cancellation
  const capturedStreams = new Map();
  let drmDetectedOnCurrentPage = false;
  let lastDrmLessonBaseUrl = '';
  let batchScanCancelled = false;

  /** Classify a resource URL into a known media/asset kind, or null if unrelated. */
  function classifyResourceUrl(url) {
    if (!url || typeof url !== 'string') return null;
    if (url.startsWith('data:') || url.startsWith('blob:')) return null;
    for (const pat of STREAM_PATTERNS) {
      if (pat.re.test(url)) {
        return {
          url: url,
          kind: pat.kind,
          drmProtected: isDrmProtectedUrl(url)
        };
      }
    }
    if (inferAudioExtFromHints(url, '', '', '')) {
      return {
        url: url,
        kind: 'audio',
        drmProtected: isDrmProtectedUrl(url)
      };
    }
    if (inferPdfFromUrlHints(url)) {
      return {
        url: url,
        kind: 'pdf',
        drmProtected: false
      };
    }
    return null;
  }

  /** Record a discovered stream URL into `capturedStreams`, deduplicating by URL. */
  function recordStream(url, extra) {
    const info = classifyResourceUrl(url);
    if (!info && !(extra && extra.kind)) return;
    const finalUrl = url;
    const kind = (extra && extra.kind) || (info && info.kind) || 'media';
    const drmProtected = Boolean((extra && extra.drmProtected) || (info && info.drmProtected));
    if (drmProtected) drmDetectedOnCurrentPage = true;

    const existing = capturedStreams.get(finalUrl);
    if (existing) {
      existing.drmProtected = existing.drmProtected || drmProtected;
      if (extra && extra.wistiaId && !existing.wistiaId) existing.wistiaId = extra.wistiaId;
      return;
    }
    const entry = {
      url: finalUrl,
      kind: kind,
      label: (extra && extra.label) || '',
      drmProtected: drmProtected,
      source: (extra && extra.source) || 'sniffer',
      lessonUrl: (extra && extra.lessonUrl) || window.location.href,
      capturedAt: new Date().toISOString()
    };
    if (extra && extra.wistiaId) entry.wistiaId = extra.wistiaId;
    capturedStreams.set(finalUrl, entry);
  }

  /** Scan already-loaded browser network entries via the Performance Resource Timing API. */
  function sniffPerformanceEntries(win) {
    try {
      const perf = (win || window).performance;
      const entries = (perf && perf.getEntriesByType('resource')) || [];
      for (const entry of entries) {
        if (entry && entry.name) {
          recordStream(entry.name, { source: 'performance' });
        }
      }
    } catch (_) {
      // Ignore if restricted
    }
  }

  /** Observe future network loads as the learner navigates inside Thinkific's SPA. */
  function startStreamObserver() {
    sniffPerformanceEntries(window);
    if (typeof PerformanceObserver !== 'undefined') {
      try {
        const obs = new PerformanceObserver((list) => {
          for (const entry of list.getEntries()) {
            if (entry && entry.name) {
              recordStream(entry.name, { source: 'observer' });
            }
          }
        });
        obs.observe({ type: 'resource', buffered: true });
      } catch (_) {
        // Ignore unsupported observer options
      }
    }
  }

  // ===========================================================================
  // 2. Wistia & Same-Origin Video Iframe Extraction
  // ===========================================================================

  /**
   * Extract Wistia metadata (wistiaId, HLS contentUrl, full transcript, thumbnail)
   * from either a live DOM Document (including Thinkific's same-origin `/play/` iframe)
   * or a raw HTML string fetched during full-course scan.
   */
  function extractWistiaFromDocumentOrHtml(doc, rawHtml, lessonUrl) {
    const result = {
      wistiaIds: new Set(),
      streams: [],
      transcript: '',
      thumbnailUrl: '',
      duration: ''
    };

    const addWistiaId = (id) => {
      if (id && /^[a-zA-Z0-9]{8,16}$/.test(id)) {
        result.wistiaIds.add(id);
      }
    };

    // Parse Wistia's `<script class="w-json-ld" type="application/ld+json">` VideoObject
    const parseJsonLdString = (jsonStr) => {
      try {
        const obj = JSON.parse(jsonStr);
        const items = Array.isArray(obj) ? obj : [obj];
        for (const item of items) {
          if (!item || typeof item !== 'object') continue;
          const idUrl = item.embedUrl || item['@id'] || '';
          const wm = String(idUrl).match(/wistia\.(?:net|com)\/embed\/iframe\/([a-zA-Z0-9]+)/i);
          if (wm) addWistiaId(wm[1]);

          if (item.contentUrl) {
            result.streams.push({
              url: item.contentUrl,
              kind: /\.m3u8(\?|$)/i.test(item.contentUrl) ? 'hls' : 'mp4',
              label: item.name || 'Wistia Video',
              wistiaId: wm ? wm[1] : undefined,
              drmProtected: isDrmProtectedUrl(item.contentUrl),
              source: 'wistia-json-ld',
              lessonUrl: lessonUrl || window.location.href,
              capturedAt: new Date().toISOString()
            });
          }
          if (item.transcript && typeof item.transcript === 'string' && item.transcript.trim().length > result.transcript.length) {
            result.transcript = item.transcript.trim();
          }
          if (item.thumbnailUrl && !result.thumbnailUrl) result.thumbnailUrl = item.thumbnailUrl;
          if (item.duration && !result.duration) result.duration = item.duration;
        }
      } catch (_) {
        // Ignore malformed JSON-LD
      }
    };

    if (doc) {
      doc.querySelectorAll('script[type="application/ld+json"]').forEach((s) => {
        if (s.textContent) parseJsonLdString(s.textContent);
      });
      doc.querySelectorAll('[class*="wistia_async_"], [data-wistia-id]').forEach((el) => {
        const dataId = el.getAttribute('data-wistia-id');
        if (dataId) addWistiaId(dataId);
        const clsMatch = String(el.className || '').match(/wistia_async_([a-zA-Z0-9]+)/);
        if (clsMatch) addWistiaId(clsMatch[1]);
      });
      doc.querySelectorAll('script').forEach((s) => {
        const txt = s.textContent || '';
        const m1 = txt.match(/_wq\.push\(\s*\{\s*id\s*:\s*['"]([a-zA-Z0-9]+)['"]/);
        if (m1) addWistiaId(m1[1]);
        const src = s.getAttribute('src') || '';
        const m2 = src.match(/\/medias\/([a-zA-Z0-9]+)\.jsonp/i);
        if (m2) addWistiaId(m2[1]);
      });
    }

    if (rawHtml) {
      const ldRe = /<script[^>]*type=["']application\/ld\+json["'][^>]*>([\s\S]*?)<\/script>/gi;
      let lm;
      while ((lm = ldRe.exec(rawHtml)) !== null) parseJsonLdString(lm[1]);

      const wqRe = /_wq\.push\(\s*\{\s*id\s*:\s*['"]([a-zA-Z0-9]+)['"]/g;
      let wm;
      while ((wm = wqRe.exec(rawHtml)) !== null) addWistiaId(wm[1]);

      const asyncRe = /wistia_async_([a-zA-Z0-9]+)/g;
      let am;
      while ((am = asyncRe.exec(rawHtml)) !== null) addWistiaId(am[1]);

      const jsonpRe = /fast\.wistia\.(?:com|net)\/embed\/medias\/([a-zA-Z0-9]+)\.jsonp/gi;
      let jm;
      while ((jm = jsonpRe.exec(rawHtml)) !== null) addWistiaId(jm[1]);
    }

    result.wistiaIds.forEach((wid) => {
      result.streams.push({
        url: 'https://fast.wistia.net/embed/iframe/' + wid,
        kind: 'wistia',
        wistiaId: wid,
        label: 'Wistia Video (' + wid + ')',
        drmProtected: false,
        source: 'wistia-id',
        lessonUrl: lessonUrl || window.location.href,
        capturedAt: new Date().toISOString()
      });
    });

    return {
      wistiaIds: Array.from(result.wistiaIds),
      streams: result.streams,
      transcript: result.transcript,
      thumbnailUrl: result.thumbnailUrl,
      duration: result.duration
    };
  }

  /** Inspect `<video>`, `<audio>`, `<track>`, and Wistia embeds within a single Document. */
  function inspectDocumentMedia(doc, win) {
    const drmFlags = [];
    let transcript = '';
    const wistiaIds = new Set();

    doc.querySelectorAll('video, audio').forEach((media) => {
      // Detect EME / Widevine DRM without attempting bypass
      if (media.mediaKeys) {
        drmDetectedOnCurrentPage = true;
        drmFlags.push('mediaKeys');
      }
      if (!media.__anamnesisDrmBound) {
        media.__anamnesisDrmBound = true;
        media.addEventListener('encrypted', () => {
          drmDetectedOnCurrentPage = true;
        });
      }
      if (media.currentSrc) recordStream(media.currentSrc, { source: 'dom-video' });
      if (media.src) recordStream(media.src, { source: 'dom-video' });

      media.querySelectorAll('source').forEach((srcEl) => {
        if (srcEl.src) recordStream(srcEl.src, { source: 'dom-source' });
      });

      media.querySelectorAll('track').forEach((trackEl) => {
        if (trackEl.src && !trackEl.src.startsWith('data:')) {
          recordStream(trackEl.src, {
            kind: 'captions',
            label: trackEl.label || trackEl.srclang || 'subtitles',
            source: 'dom-track'
          });
        }
      });
    });

    const wistia = extractWistiaFromDocumentOrHtml(doc, null, window.location.href);
    wistia.wistiaIds.forEach((id) => wistiaIds.add(id));
    wistia.streams.forEach((s) => recordStream(s.url, s));
    if (wistia.transcript && wistia.transcript.length > transcript.length) {
      transcript = wistia.transcript;
    }

    if (win) sniffPerformanceEntries(win);

    return { drmFlags: drmFlags, transcript: transcript, wistiaIds: Array.from(wistiaIds) };
  }

  /** Inspect both the top-level document and any same-origin child iframes (e.g. Thinkific `/play/`). */
  function sniffDomMedia() {
    const currentBase = window.location.href.split('?')[0].split('#')[0];
    if (lastDrmLessonBaseUrl && lastDrmLessonBaseUrl !== currentBase) {
      drmDetectedOnCurrentPage = false;
    }
    lastDrmLessonBaseUrl = currentBase;

    const topRes = inspectDocumentMedia(document, window);
    let transcript = topRes.transcript;
    const wistiaIds = new Set(topRes.wistiaIds);
    const drmFlags = topRes.drmFlags.slice();

    document.querySelectorAll('iframe, embed, object').forEach((el) => {
      const src = el.getAttribute('src') || el.getAttribute('data') || '';
      if (src) {
        let absUrl = src;
        try {
          absUrl = new URL(src, window.location.href).href;
        } catch (_) {}
        recordStream(absUrl, { source: 'dom-iframe' });
      }

      // Thinkific serves its Wistia video player inside a same-origin iframe
      // (`/api/course_player/v2/contents/<id>/play/<vid>`), so we can read it directly!
      if (el.tagName === 'IFRAME') {
        try {
          const childDoc = el.contentDocument;
          const childWin = el.contentWindow;
          if (childDoc && childDoc.documentElement) {
            const childRes = inspectDocumentMedia(childDoc, childWin);
            childRes.wistiaIds.forEach((id) => wistiaIds.add(id));
            childRes.drmFlags.forEach((f) => drmFlags.push(f));
            if (childRes.transcript && childRes.transcript.length > transcript.length) {
              transcript = childRes.transcript;
            }
          }
        } catch (_) {
          // Cross-origin iframe — silently skip DOM access
        }
      }
    });

    // Keep streams scoped to the currently open lesson URL
    const allStreams = Array.from(capturedStreams.values()).filter((s) => {
      const sBase = String(s.lessonUrl || '').split('?')[0].split('#')[0];
      return !sBase || sBase === currentBase;
    });

    return {
      streams: allStreams,
      wistiaIds: Array.from(wistiaIds),
      transcript: transcript,
      drmDetected: drmFlags.length > 0 || allStreams.some((s) => Boolean(s.drmProtected))
    };
  }

  // ===========================================================================
  // 3. Site Detection & Link Extractors (Google Forms, PDFs)
  // ===========================================================================

  /** Detect whether the active page is a Thinkific site or Course Player. */
  function detectThinkific() {
    const path = window.location.pathname || '';
    const takeMatch = path.match(/\/courses\/take\/([^/?#]+)/i);
    const courseMatch = path.match(/\/courses\/([^/?#]+)/i);

    const hasThinkificMeta = Boolean(
      document.querySelector('meta[name="generator"][content*="Thinkific" i]') ||
      document.querySelector('script[src*="thinkific" i], link[href*="thinkific" i]') ||
      document.querySelector('[class*="course-player"], [data-qa*="course-player"], #course-player')
    );

    const hasGlobal = Boolean(
      window.Thinkific ||
      window.thinkific ||
      window.__THINKIFIC__ ||
      /thinkific\.com$/i.test(window.location.hostname)
    );

    const isCoursePlayer = Boolean(takeMatch || document.querySelector('[class*="course-player"]'));
    const courseSlug = takeMatch ? takeMatch[1] : (courseMatch ? courseMatch[1] : '');

    return {
      isThinkific: Boolean(hasThinkificMeta || hasGlobal || takeMatch),
      isCoursePlayer: isCoursePlayer,
      courseSlug: courseSlug,
      url: window.location.href,
      title: document.title
    };
  }

  /** Return any subpath prefix preceding `/courses/take/` (e.g. `"/Anamnesis/demo"` on static demos). */
  function thinkificBasePrefix() {
    const path = window.location.pathname || '';
    const idx = path.toLowerCase().indexOf('/courses/take/');
    return idx > 0 ? path.slice(0, idx) : '';
  }

  /** Prefix root-relative Thinkific API/player paths when hosted under a static demo subpath. */
  function resolveThinkificPath(pathOrUrl) {
    const raw = String(pathOrUrl || '');
    if (!raw.startsWith('/')) return raw;
    const prefix = thinkificBasePrefix();
    if (!prefix || raw === prefix || raw.startsWith(prefix + '/')) return raw;
    return prefix + raw;
  }

  /** Sleep for up to `ms`, aborting early if a batch scan is cancelled. */
  async function sleepInterruptible(ms) {
    const end = Date.now() + Math.max(0, ms);
    while (Date.now() < end) {
      if (batchScanCancelled) return;
      await new Promise((r) => setTimeout(r, Math.min(200, end - Date.now())));
    }
  }

  /** Parse numeric `Retry-After` seconds (clamped 1s..20s), or return null. */
  function parseRetryAfterMs(headerVal) {
    if (!headerVal) return null;
    const secs = Number(String(headerVal).trim());
    if (Number.isFinite(secs) && secs >= 0) {
      return Math.max(1000, Math.min(20000, Math.round(secs * 1000)));
    }
    return null;
  }

  /** Perform an authenticated same-origin JSON fetch using the learner's Thinkific session (with 429/5xx backoff). */
  async function fetchJsonSameOrigin(pathOrUrl) {
    const resolved = resolveThinkificPath(pathOrUrl);
    const reqOpts = {
      credentials: 'include',
      headers: {
        Accept: 'application/json, text/plain, */*',
        'X-Requested-With': 'XMLHttpRequest'
      }
    };
    const isStaticDemo =
      Boolean(thinkificBasePrefix()) ||
      Boolean(document.querySelector('meta[name="anamnesis-static-demo"]'));
    const maxRetries = 4;
    let lastErr = null;

    for (let attempt = 0; attempt <= maxRetries; attempt++) {
      if (batchScanCancelled) throw new Error('Scan cancelled');
      try {
        let resp = await fetch(resolved, reqOpts);
        if (resp.status === 404 && isStaticDemo && !/\.json(\?|$|#)/i.test(resolved)) {
          const jsonUrl = resolved.replace(/\/+$/, '') + '.json';
          resp = await fetch(jsonUrl, reqOpts);
        }
        if (resp.ok) {
          return await resp.json();
        }
        if (resp.status === 401 || resp.status === 403 || resp.status === 404) {
          throw new Error('HTTP ' + resp.status);
        }
        const retryable = resp.status === 429 || resp.status === 408 || (resp.status >= 500 && resp.status <= 599);
        if (retryable && attempt < maxRetries) {
          const retryMs = parseRetryAfterMs(resp.headers && resp.headers.get('retry-after')) ||
            Math.min(10000, 1200 * Math.pow(2, attempt));
          await sleepInterruptible(retryMs);
          continue;
        }
        throw new Error('HTTP ' + resp.status);
      } catch (err) {
        lastErr = err;
        const msg = err && err.message ? err.message : String(err);
        if (/^HTTP (401|403|404)$/.test(msg) || msg === 'Scan cancelled') {
          throw err;
        }
        if (attempt < maxRetries) {
          await sleepInterruptible(Math.min(10000, 1200 * Math.pow(2, attempt)));
          continue;
        }
        throw err;
      }
    }
    throw lastErr || new Error('Request failed');
  }

  /**
   * Find all Google Forms links or iframes inside lesson HTML, JSON API payloads,
   * and/or DOM (including same-origin iframes). Unescapes JSON `\/` and HTML `&amp;`.
   */
  function extractGoogleFormsFromHtmlAndDom(htmlString, domRoot, baseUrl) {
    const found = new Map();

    const addUrl = (rawUrl, label) => {
      if (!rawUrl) return;
      const cleaned = String(rawUrl)
        .replace(/\\\//g, '/')
        .replace(/&amp;/g, '&')
        .trim();
      let abs = cleaned;
      try {
        abs = new URL(cleaned, baseUrl || window.location.href).href;
      } catch (_) {}
      if (!Spec.isGoogleFormsUrl(abs)) return;
      const formId = Spec.extractGoogleFormId(abs);
      if (!formId) return;
      if (!found.has(formId)) {
        found.set(formId, { formId: formId, url: abs, label: label || '' });
      }
    };

    if (htmlString) {
      const normalized = String(htmlString).replace(/\\\//g, '/').replace(/&amp;/g, '&');
      const urlRe = /https?:\/\/(?:docs\.google\.com\/forms\/[^\s"'<>\\)]+|forms\.gle\/[^\s"'<>\\)]+)/gi;
      let m;
      while ((m = urlRe.exec(normalized)) !== null) {
        addUrl(m[0].replace(/[.,;]+$/, ''), '');
      }
    }

    const scanDoc = (docNode) => {
      if (!docNode || !docNode.querySelectorAll) return;
      docNode.querySelectorAll('a[href], iframe[src]').forEach((el) => {
        // Ignore site-wide chrome/footer/sidebar links so global feedback links
        // don't hijack `quiz_01` on every single lesson
        if (el.closest('footer, nav, [class*="chapters-menu"], [class*="sidebar"], [class*="course-player__footer"]')) {
          return;
        }
        const u = el.getAttribute('href') || el.getAttribute('src') || '';
        const lbl = (el.textContent || el.getAttribute('title') || '').trim();
        addUrl(u, lbl);
        if (el.tagName === 'IFRAME') {
          try {
            if (el.contentDocument && el.contentDocument.body) {
              scanDoc(el.contentDocument.body);
            }
          } catch (_) {
            // Cross-origin iframe (already captured by its src above if it's a Google Form)
          }
        }
      });
    };

    if (domRoot) scanDoc(domRoot);

    return Array.from(found.values());
  }

  const AUDIO_EXT_RE = /\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(\?|$|#)/i;

  /** Infer an audio file extension from MIME type, Content-Disposition, URL/query params, or label. */
  function inferAudioExtFromHints(url, label, contentDisp, mime) {
    const audioExtFromMime = (rawMime) => {
      const m = String(rawMime || '').toLowerCase();
      if (m.includes('audio/mpeg') || m.includes('audio/mp3')) return 'mp3';
      if (m.includes('audio/mp4') || m.includes('audio/x-m4a') || m.includes('audio/m4a') || m.includes('audio/aac')) return 'm4a';
      if (m.includes('audio/wav') || m.includes('audio/x-wav') || m.includes('audio/wave')) return 'wav';
      if (m.includes('audio/opus')) return 'opus';
      if (m.includes('audio/ogg') || m.includes('audio/vorbis')) return 'ogg';
      if (m.includes('audio/flac') || m.includes('audio/x-flac')) return 'flac';
      if (m.includes('audio/webm')) return 'weba';
      return '';
    };

    const directMimeExt = audioExtFromMime(mime);
    if (directMimeExt) return directMimeExt;

    const cdRaw = String(contentDisp || '');
    if (cdRaw) {
      let decodedCd = cdRaw;
      try { decodedCd = decodeURIComponent(cdRaw); } catch (_) {}
      const cdMatch = decodedCd.match(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(?:["'\s;]|$)/i);
      if (cdMatch) return cdMatch[1].toLowerCase();
    }

    const rawUrl = String(url || '');
    if (rawUrl) {
      try {
        const base = (typeof window !== 'undefined' && window.location && window.location.href) || 'https://example.invalid/';
        const parsed = new URL(rawUrl, base);
        let decodedPath = parsed.pathname;
        try { decodedPath = decodeURIComponent(parsed.pathname); } catch (_) {}
        const pathMatch = decodedPath.match(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i);
        if (pathMatch) return pathMatch[1].toLowerCase();
        for (const mimeKey of ['response-content-type', 'content-type', 'mime', 'type']) {
          const mv = parsed.searchParams.get(mimeKey);
          if (mv) {
            let decMime = mv;
            try { decMime = decodeURIComponent(mv); } catch (_) {}
            const extFromParam = audioExtFromMime(decMime);
            if (extFromParam) return extFromParam;
          }
        }
        for (const paramKey of ['response-content-disposition', 'filename', 'file', 'key']) {
          const val = parsed.searchParams.get(paramKey);
          if (val) {
            let dec = val;
            try { dec = decodeURIComponent(val); } catch (_) {}
            const pm = dec.match(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(?:["'\s;&#]|$)/i);
            if (pm) return pm[1].toLowerCase();
          }
        }
      } catch (_) {
        const um = rawUrl.match(AUDIO_EXT_RE);
        if (um) return um[1].toLowerCase();
      }
    }

    const lblMatch = String(label || '').match(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)\b/i);
    if (lblMatch) return lblMatch[1].toLowerCase();

    return '';
  }

  /** Detect PDF URLs including S3 presigned query params (`response-content-type=application/pdf`, `filename=...pdf`). */
  function inferPdfFromUrlHints(rawUrl) {
    if (!rawUrl || typeof rawUrl !== 'string') return false;
    if (/\.pdf(\?|$|#)/i.test(rawUrl)) return true;
    try {
      const base = (typeof window !== 'undefined' && window.location && window.location.href) || 'https://example.invalid/';
      const parsed = new URL(rawUrl, base);
      let decodedPath = parsed.pathname;
      try { decodedPath = decodeURIComponent(parsed.pathname); } catch (_) {}
      if (/\.pdf$/i.test(decodedPath)) return true;
      for (const mimeKey of ['response-content-type', 'content-type', 'mime']) {
        const mv = parsed.searchParams.get(mimeKey);
        if (mv && /application\/pdf/i.test(mv)) return true;
      }
      for (const paramKey of ['response-content-disposition', 'filename', 'file', 'key']) {
        const val = parsed.searchParams.get(paramKey);
        if (val) {
          let dec = val;
          try { dec = decodeURIComponent(val); } catch (_) {}
          if (/\.pdf(?:["'\s;&#]|$)/i.test(dec)) return true;
        }
      }
    } catch (_) {}
    return false;
  }

  /**
   * Find all PDF, audio, or attachment download URLs inside lesson HTML, serialized API JSON,
   * structured Thinkific attachment objects, and/or the live DOM.
   */
  function extractPdfsFromHtmlAndDom(htmlString, domRoot, baseUrl, apiPayload) {
    const found = new Map();

    const addPdf = (rawUrl, label, forceAccept, forceKind) => {
      if (!rawUrl || typeof rawUrl !== 'string') return;
      const cleaned = rawUrl.replace(/\\\//g, '/').replace(/&amp;/g, '&').trim();
      if (!cleaned || cleaned.startsWith('javascript:') || cleaned.startsWith('mailto:') || cleaned.startsWith('data:') || cleaned.startsWith('blob:')) return;
      let abs = cleaned;
      try {
        abs = new URL(cleaned, baseUrl || window.location.href).href;
      } catch (_) {}

      // Unwrap PDF.js viewer iframes (e.g. `viewer.html?file=https%3A%2F%2F...%2Fworksheet.pdf`)
      try {
        const parsed = new URL(abs);
        const embeddedFile = parsed.searchParams.get('file');
        if (embeddedFile && /^https?:\/\//i.test(embeddedFile)) {
          abs = embeddedFile;
        }
      } catch (_) {}

      const hintedAudioExt = inferAudioExtFromHints(abs, label, '', '');
      const hintedPdf = inferPdfFromUrlHints(abs);
      const looksLikePdfOrDownload =
        Boolean(forceAccept) ||
        Boolean(forceKind) ||
        Boolean(hintedAudioExt) ||
        hintedPdf ||
        /\/downloads?\//i.test(abs) ||
        /\/file_uploads\//i.test(abs) ||
        /\/attachments\//i.test(abs);
      if (!looksLikePdfOrDownload) return;
      // Ignore images/videos/captions that happen to live under `/file_uploads/`
      if (/\.(png|jpe?g|webp|gif|svg|mp4|m4v|webm|m3u8|vtt|srt|js|css)(\?|$|#)/i.test(abs)) return;

      const isAudio = forceKind === 'audio' || (forceKind !== 'pdf' && Boolean(hintedAudioExt));
      const audioExt = isAudio ? (hintedAudioExt || 'mp3') : '';

      const existing = found.get(abs);
      if (existing) {
        if (isAudio && existing.kind !== 'audio') {
          existing.kind = 'audio';
          existing.ext = audioExt;
        }
        return;
      }

      const defaultName = isAudio ? ('audio.' + audioExt) : 'document.pdf';
      let fallbackName = defaultName;
      try {
        fallbackName = decodeURIComponent(new URL(abs).pathname.split('/').pop() || defaultName);
      } catch (_) {}
      const rawLabel = String(label || '').trim();
      // If anchor text is generic ("Click here to download the workbook"), prefer the real filename from the URL
      const isGenericLabel = !rawLabel || /^(click\s+here|download(\s+the|\s+this|\s+here|\s+now)?|here|link|pdf|audio|mp3|workbook|worksheet)\b/i.test(rawLabel);
      const hasRealExt = /\.(pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i.test(fallbackName);
      const cleanLabel = (!isGenericLabel ? rawLabel : (hasRealExt ? fallbackName : (rawLabel || fallbackName)));
      found.set(abs, {
        url: abs,
        label: cleanLabel,
        kind: isAudio ? 'audio' : 'pdf',
        ext: isAudio ? audioExt : 'pdf'
      });
    };

    // 1. Recursively inspect structured Thinkific API payloads (Classic + New Course Builder blocks,
    //    `audios[]`, `audio_files[]`, `presentation_items[]`, `slides[]`, `signed_url`, `origin_filename`, etc.)
    if (apiPayload && typeof apiPayload === 'object') {
      const visited = new WeakSet();
      const AUDIO_KEY_RE = /^(?:audio|audios|audio_files|voiceover|voiceovers|tracks)$/i;
      const PDF_OR_ATTACH_KEY_RE = /^(?:pdf|pdfs|presentation|download|downloads|download_files|downloadable_files|downloadables|attachments|files|resources)$/i;
      const EXPLICIT_AUDIO_URL_KEYS = ['audio_url', 'mp3_url', 'audio_file_url', 'voiceover_url'];
      const EXPLICIT_PDF_URL_KEYS = ['pdf_url', 'presentation_url', 'slides_url'];
      const MEDIA_URL_KEYS = [
        'signed_url', 'download_url', 'file_url', 'stream_url', 'media_url',
        'asset_url', 'content_url', 'original_url', 's3_url', 'source_url', 'url', 'src', 'link'
      ];

      const walkApi = (node, parentKey, depth, inAudioCtx, inAttachCtx) => {
        if (node == null || depth > 12) return;
        if (typeof node === 'string') {
          if (/^https?:\/\//i.test(node)) {
            if (inferAudioExtFromHints(node, '', '', '')) {
              addPdf(node, '', true, 'audio');
            } else if (inferPdfFromUrlHints(node) || /(?:files|import)\.cdn\.thinkific\.com\/file_uploads\//i.test(node)) {
              addPdf(node, '', false);
            } else if (inAudioCtx) {
              addPdf(node, '', true, 'audio');
            } else if (inAttachCtx) {
              addPdf(node, '', true);
            }
          }
          return;
        }
        if (typeof node !== 'object') return;
        if (visited.has(node)) return;
        visited.add(node);

        if (Array.isArray(node)) {
          for (const item of node) {
            walkApi(item, parentKey, depth + 1, inAudioCtx, inAttachCtx);
          }
          return;
        }

        const kindStr = String(node.type || node.block_type || node.contentable_type || node.kind || node.media_type || '');
        const mimeStr = String(node.content_type || node.mime_type || '');
        const isAudioNode =
          inAudioCtx ||
          AUDIO_KEY_RE.test(parentKey) ||
          /audio|voiceover|podcast/i.test(kindStr) ||
          /^audio\//i.test(mimeStr);
        const isAttachNode =
          inAttachCtx ||
          PDF_OR_ATTACH_KEY_RE.test(parentKey) ||
          /^(?:pdf|presentation|download|file|attachment)$/i.test(kindStr) ||
          /application\/pdf/i.test(mimeStr);

        const lbl =
          node.origin_filename ||
          node.original_filename ||
          node.file_name ||
          node.filename ||
          node.label ||
          node.title ||
          node.name ||
          '';

        for (const k of EXPLICIT_AUDIO_URL_KEYS) {
          if (typeof node[k] === 'string' && node[k].trim()) {
            addPdf(node[k], lbl || 'audio.mp3', true, 'audio');
          }
        }
        for (const k of EXPLICIT_PDF_URL_KEYS) {
          if (typeof node[k] === 'string' && node[k].trim()) {
            addPdf(node[k], lbl || 'document.pdf', true, 'pdf');
          }
        }
        if (isAudioNode || isAttachNode) {
          for (const k of MEDIA_URL_KEYS) {
            const val = node[k];
            if (typeof val === 'string' && val.trim() && !/\/courses\/take\//i.test(val)) {
              if (k === 'content_url' && !/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba|pdf)(\?|$|#)/i.test(val) && !/cdn\.thinkific\.com|amazonaws\.com|cloudfront\.net|signed/i.test(val)) {
                continue;
              }
              addPdf(
                val,
                lbl || (isAudioNode ? 'audio.mp3' : 'document.pdf'),
                true,
                isAudioNode ? 'audio' : undefined
              );
            }
          }
        }

        for (const [key, val] of Object.entries(node)) {
          if (!val || (typeof val !== 'object' && typeof val !== 'string')) continue;
          const nextAudioCtx = isAudioNode || AUDIO_KEY_RE.test(key);
          const nextAttachCtx = isAttachNode || PDF_OR_ATTACH_KEY_RE.test(key);
          walkApi(val, key, depth + 1, nextAudioCtx, nextAttachCtx);
        }
      };

      walkApi(apiPayload, '', 0, false, false);
    }

    // 2. Scan raw HTML / serialized API JSON (unescaping `\/` slashes & `&amp;`)
    if (htmlString) {
      const normalized = String(htmlString).replace(/\\\//g, '/').replace(/&amp;/g, '&');
      const pdfRe = /https?:\/\/[^\s"'<>\\)]+(?:\.(?:pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)|\/file_uploads\/[^\s"'<>\\)]+|\/downloads\/[^\s"'<>\\)]+)(?:\?[^\s"'<>\\)]*)?/gi;
      let m;
      while ((m = pdfRe.exec(normalized)) !== null) {
        addPdf(m[0].replace(/[.,;]+$/, ''), '', false);
      }
      // Explicitly catch `<audio src="...">` and `<audio><source src="..."></audio>` even if URL lacks extension
      const audioTagRe = /<(?:audio|source)\b[^>]*\bsrc\s*=\s*["']([^"'<>]+)["'][^>]*>/gi;
      let audioTagMatch;
      while ((audioTagMatch = audioTagRe.exec(normalized)) !== null) {
        const tagStr = audioTagMatch[0];
        const rawSrc = String(audioTagMatch[1] || '').trim();
        if (!rawSrc || /^(?:javascript:|mailto:|data:|blob:|#)/i.test(rawSrc)) continue;
        const isExplicitAudioTag = /^<audio\b/i.test(tagStr) || /type\s*=\s*["']audio\//i.test(tagStr) || AUDIO_EXT_RE.test(rawSrc);
        if (isExplicitAudioTag) {
          addPdf(rawSrc, '', true, 'audio');
        }
      }
      // Also catch relative href/src/data links during batch course scans (where domRoot is null)
      const attrRe = /(?:href|src|data)\s*=\s*["']([^"'<>]+)["']/gi;
      let am;
      while ((am = attrRe.exec(normalized)) !== null) {
        const rawUrl = String(am[1] || '').trim();
        if (!rawUrl || /^(?:javascript:|mailto:|data:|blob:|#)/i.test(rawUrl)) continue;
        if (
          /\.(?:pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(\?|$|#)/i.test(rawUrl) ||
          /\/downloads?\//i.test(rawUrl) ||
          /\/file_uploads\//i.test(rawUrl) ||
          /[?&]file=[^&]+\.pdf/i.test(rawUrl)
        ) {
          addPdf(rawUrl, '', false);
        }
      }
    }

    // 3. Scan live DOM links, download buttons, and embedded PDF/PDF.js viewers (skipping sidebar/footer chrome)
    if (domRoot) {
      domRoot.querySelectorAll('a[href], iframe[src], embed[src], object[data], audio[src], audio source[src]').forEach((el) => {
        if (el.closest('footer, nav, [class*="chapters-menu"], [class*="sidebar"], [class*="course-player__footer"]')) {
          return;
        }
        const u = el.getAttribute('href') || el.getAttribute('src') || el.getAttribute('data') || '';
        const isAudioEl = el.tagName === 'AUDIO' || (el.tagName === 'SOURCE' && el.closest('audio'));
        const isDownload =
          isAudioEl ||
          el.hasAttribute('download') ||
          /\.(pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)(\?|$|#)/i.test(u) ||
          /\/downloads?\//i.test(u) ||
          /\/file_uploads\//i.test(u) ||
          /[?&]file=[^&]+\.(pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)/i.test(u);
        if (isDownload) {
          addPdf(
            u,
            el.textContent || el.getAttribute('title') || el.getAttribute('download') || '',
            el.hasAttribute('download') || isAudioEl,
            isAudioEl ? 'audio' : undefined
          );
        }
      });
    }

    return Array.from(found.values());
  }

  /** Infer a safe image file extension from a URL or MIME type. */
  function guessImageExtension(url, mime) {
    const m = String(mime || '').toLowerCase();
    if (m.includes('png')) return '.png';
    if (m.includes('webp')) return '.webp';
    if (m.includes('gif')) return '.gif';
    if (m.includes('jpeg') || m.includes('jpg')) return '.jpg';
    const pathPart = String(url || '').split('?')[0].split('#')[0];
    const extMatch = pathPart.match(/\.(png|jpe?g|webp|gif|avif)$/i);
    if (extMatch) return '.' + extMatch[1].toLowerCase().replace('jpeg', 'jpg');
    return '.png';
  }

  /**
   * Extract content images from lesson HTML and/or DOM, skipping inline SVGs,
   * Wistia player UI chrome (`blank.gif`), and tiny 1px tracking pixels.
   */
  function extractImagesFromHtmlAndDom(htmlString, domRoot, baseUrl) {
    const found = new Map();

    const addImg = (rawUrl, alt) => {
      if (!rawUrl || rawUrl.startsWith('data:image/svg')) return;
      if (/fast\.wistia\.com\/assets\/images\/blank\.gif/i.test(rawUrl)) return;
      if (/\/course-player-logos\//i.test(rawUrl)) return;
      let abs = rawUrl;
      if (!rawUrl.startsWith('data:')) {
        try {
          abs = new URL(rawUrl, baseUrl || window.location.href).href;
        } catch (_) {}
      }
      if (!found.has(abs)) {
        found.set(abs, { url: abs, alt: (alt || '').trim() });
      }
    };

    if (domRoot) {
      domRoot.querySelectorAll('img').forEach((img) => {
        // Ignore site logos, player headers, video overlays, and hidden 1x1 pixels
        if (img.closest('#wistia_video, .w-chrome, .course-player__video-wrapper, header, nav, [class*="course-player__header"], [class*="logo"]')) return;
        const w = img.naturalWidth || img.width || 0;
        const h = img.naturalHeight || img.height || 0;
        if ((w > 0 && w < 16) && (h > 0 && h < 16)) return;
        const src = img.getAttribute('src') || img.currentSrc || '';
        addImg(src, img.getAttribute('alt') || '');
      });
    }

    if (htmlString) {
      const imgRe = /<img[^>]+src=["']([^"']+)["'][^>]*>/gi;
      let m;
      while ((m = imgRe.exec(htmlString)) !== null) {
        addImg(m[1], '');
      }
    }

    return Array.from(found.values());
  }

  /**
   * Extract persistent course-wide images (header logo, cover thumbnail, banner,
   * and any school/course chrome imagery) so they are archived ONCE in the
   * course-level `assets/` folder (`<course>/assets/logo.png`, `cover.jpg`, etc.)
   * instead of being duplicated inside every lesson folder.
   */
  function extractCourseLevelImages(apiData) {
    const found = new Map(); // normalized URL -> { url, role, alt }

    const addCourseImg = (rawUrl, role, alt) => {
      if (!rawUrl || typeof rawUrl !== 'string') return;
      const trimmed = rawUrl.trim();
      if (!trimmed || trimmed.startsWith('data:image/svg')) return;
      if (/fast\.wistia\.com\/assets\/images\/blank\.gif/i.test(trimmed)) return;
      let abs = trimmed;
      if (!trimmed.startsWith('data:')) {
        try {
          abs = new URL(trimmed, window.location.href).href;
        } catch (_) {
          return;
        }
      }
      if (!found.has(abs)) {
        found.set(abs, { url: abs, role: role || 'image', alt: (alt || '').trim() });
      }
    };

    // 1. Course Player API fields (logo, cover/card image, banner)
    const courseObj = (apiData && (apiData.course || apiData.data || apiData)) || null;
    const siteObj = (apiData && apiData.site) || null;
    if (courseObj && typeof courseObj === 'object') {
      addCourseImg(courseObj.course_player_logo_url || courseObj.logo_url || (siteObj && siteObj.logo_url), 'logo', 'Course Logo');
      addCourseImg(
        courseObj.course_card_image_url || courseObj.card_image_url || courseObj.thumbnail_url || courseObj.image_url,
        'cover',
        'Course Cover'
      );
      addCourseImg(courseObj.banner_image_url || courseObj.banner_url || courseObj.hero_image_url, 'banner', 'Course Banner');
    }

    // 2. Persistent DOM chrome images (course header logo, sidebar/nav branding)
    document
      .querySelectorAll('img[src*="/course-player-logos/"], header img, nav img, [class*="course-player__header"] img, [class*="logo"] img')
      .forEach((img) => {
        if (img.closest('#wistia_video, .w-chrome, .course-player__video-wrapper')) return;
        const w = img.naturalWidth || img.width || 0;
        const h = img.naturalHeight || img.height || 0;
        if ((w > 0 && w < 16) && (h > 0 && h < 16)) return;
        const src = img.getAttribute('src') || img.currentSrc || '';
        const isLogo =
          /logo/i.test(src) ||
          /logo/i.test(img.className || '') ||
          Boolean(img.closest('[class*="logo"], header, [class*="course-player__header"]'));
        addCourseImg(src, isLogo ? 'logo' : 'image', img.getAttribute('alt') || '');
      });

    // 3. OpenGraph / Twitter social preview image as a fallback course cover
    const ogImg = document.querySelector('meta[property="og:image"], meta[name="twitter:image"]');
    if (ogImg) {
      addCourseImg(ogImg.getAttribute('content') || '', 'cover', 'Course Cover');
    }

    return Array.from(found.values());
  }

  /**
   * Package persistent course-level images into `<course>/assets/<role>.<ext>`
   * (`assets/logo.png`, `assets/cover.jpg`, `assets/banner.jpg`, `assets/shared_01.png`)
   * and attach them to `manifest.assets`. background.js deduplicates these so they are
   * only written to disk once per course.
   */
  async function collectCourseLevelAssets(courseImages, manifest, files, directDownloads) {
    if (!Array.isArray(courseImages) || courseImages.length === 0) return;

    const usedNames = new Set();
    let sharedCounter = 0;
    const courseAssets = Array.isArray(manifest.assets) ? manifest.assets.slice() : [];

    for (const img of courseImages) {
      if (!img || !img.url) continue;
      let fetched = null;
      if (!img.url.startsWith('data:')) {
        fetched = await tryFetchBinaryAsBase64(img.url);
      }
      const ext = guessImageExtension(img.url, fetched ? fetched.mime : '');

      // Pick a clean semantic filename (`logo.png`, `cover.jpg`, `banner.jpg`, or `shared_01.png`)
      let baseName = '';
      if (['logo', 'cover', 'banner'].includes(img.role) && !usedNames.has(img.role)) {
        baseName = img.role;
      } else {
        sharedCounter++;
        baseName = 'shared_' + Spec.padIndex(sharedCounter, 2);
      }
      usedNames.add(baseName);

      const relPath = 'assets/' + baseName + ext;
      if (fetched && fetched.base64) {
        files.push({
          path: relPath,
          mime: fetched.mime || 'image/png',
          base64: fetched.base64,
          courseLevel: true,
          externalUrl: img.url
        });
      } else if (!img.url.startsWith('data:')) {
        directDownloads.push({
          url: img.url,
          path: relPath,
          kind: 'course-image',
          courseLevel: true
        });
      } else {
        continue;
      }

      courseAssets.push({
        type: ['logo', 'cover', 'banner'].includes(img.role) ? img.role : 'image',
        file: relPath,
        externalUrl: img.url,
        status: 'archived'
      });
    }

    if (courseAssets.length > 0) {
      manifest.assets = courseAssets;
    }
  }

  // ===========================================================================
  // 4. Syllabus Parsing (Thinkific API First, DOM Sidebar Fallback)
  // ===========================================================================

  /** Extract Ember/Rails polymorphic contentable ID (`contentable_id`, `contentable`, or `contentable.id`). */
  function extractPolymorphicId(obj) {
    if (!obj || typeof obj !== 'object') return null;
    if (obj.contentable_id != null && obj.contentable_id !== '') return obj.contentable_id;
    if (typeof obj.contentable === 'number' || (typeof obj.contentable === 'string' && obj.contentable.trim())) {
      return obj.contentable;
    }
    if (obj.contentable && typeof obj.contentable === 'object' && obj.contentable.id != null && obj.contentable.id !== '') {
      return obj.contentable.id;
    }
    for (const k of ['audio_id', 'pdf_id', 'quiz_id', 'presentation_id']) {
      if (obj[k] != null && obj[k] !== '') return obj[k];
    }
    return null;
  }

  /** Extract Ember/Rails polymorphic contentable type (`contentable_type`, `contentable.type`, icon hint, or `type`). */
  function extractPolymorphicType(obj) {
    if (!obj || typeof obj !== 'object') return 'Lesson';
    return String(
      obj.contentable_type ||
      (obj.contentable && typeof obj.contentable === 'object' && obj.contentable.type) ||
      obj.default_lesson_type_icon ||
      obj.type ||
      'Lesson'
    );
  }

  /** Collect rich-text HTML from nested New Course Builder content blocks when top-level body fields are empty. */
  function extractNestedBlocksHtml(apiPayload) {
    if (!apiPayload || typeof apiPayload !== 'object') return '';
    const chunks = [];
    const seen = new WeakSet();
    const walk = (node, depth) => {
      if (!node || typeof node !== 'object' || depth > 8 || seen.has(node)) return;
      seen.add(node);
      if (Array.isArray(node)) {
        for (const item of node) walk(item, depth + 1);
        return;
      }
      for (const listKey of ['blocks', 'content_blocks', 'items', 'lesson_blocks', 'presentation_items']) {
        if (Array.isArray(node[listKey])) {
          for (const b of node[listKey]) {
            if (b && typeof b === 'object') {
              const h = b.html_text || b.html_content || b.html || b.body_html || b.content_html || b.text || b.body;
              if (typeof h === 'string' && h.trim()) chunks.push(h.trim());
              walk(b, depth + 1);
            }
          }
        }
      }
      for (const key of ['lesson', 'content', 'structured_lesson', 'custom_lesson', 'text', 'html_item', 'presentation']) {
        if (node[key] && typeof node[key] === 'object') walk(node[key], depth + 1);
      }
    };
    walk(apiPayload, 0);
    return chunks.join('\n\n');
  }

  /**
   * Convert `/api/course_player/v2/courses/<slug>` JSON into a SPEC v1.0 manifest
   * plus an internal lesson list (holding Thinkific contentable IDs for batch scanning).
   */
  function parseThinkificApiSyllabus(apiData, courseSlug) {
    const courseObj = apiData.course || apiData.data || apiData;
    const courseTitle =
      courseObj.name ||
      courseObj.title ||
      document.title.replace(/\s*[-|]\s*.*$/, '').trim() ||
      courseSlug ||
      'Thinkific Course';
    const instructor =
      (apiData.instructor && (apiData.instructor.full_name || apiData.instructor.name)) ||
      (courseObj.instructor && (courseObj.instructor.full_name || courseObj.instructor.name)) ||
      courseObj.instructor_name ||
      '';

    // Handle both sideloaded (`{ chapters, contents }`) and nested (`course.chapters[].contents`) shapes
    const rawChapters = Array.isArray(apiData.chapters)
      ? apiData.chapters
      : (Array.isArray(courseObj.chapters) ? courseObj.chapters : []);
    const rawContents = Array.isArray(apiData.contents)
      ? apiData.contents
      : (Array.isArray(courseObj.contents) ? courseObj.contents : []);

    const contentById = new Map();
    rawContents.forEach((c) => {
      if (c && c.id != null) contentById.set(String(c.id), c);
    });

    const sortedChapters = rawChapters.slice().sort((a, b) => (a.position || 0) - (b.position || 0));
    const modules = [];
    const internalLessonMap = [];

    sortedChapters.forEach((ch, chIdx) => {
      const chTitle = ch.name || ch.title || ('Module ' + (chIdx + 1));
      const moduleId = Spec.formatOrderedId(chIdx + 1, chTitle, 'Module');

      let chContents = [];
      if (Array.isArray(ch.contents) && ch.contents.length > 0) {
        chContents = ch.contents;
      } else if (Array.isArray(ch.content_ids) && ch.content_ids.length > 0) {
        chContents = ch.content_ids.map((cid) => contentById.get(String(cid))).filter(Boolean);
      } else {
        chContents = rawContents.filter((c) => String(c.chapter_id) === String(ch.id));
      }
      chContents.sort((a, b) => (a.position || 0) - (b.position || 0));

      const lessons = [];
      chContents.forEach((content, lIdx) => {
        const lTitle = content.name || content.title || ('Lesson ' + (lIdx + 1));
        const lessonId = Spec.formatOrderedId(lIdx + 1, lTitle, 'Lesson');
        const cType = extractPolymorphicType(content);
        const takeUrl = content.take_url
          ? new URL(resolveThinkificPath(content.take_url), window.location.origin).href
          : window.location.origin + resolveThinkificPath('/courses/take/' + (courseObj.slug || courseSlug) + '/lessons/' + content.id);

        const assets = [];
        const lowerType = cType.toLowerCase();
        if (lowerType.includes('video')) {
          assets.push({ type: 'video', file: 'video.mp4', status: 'expected' });
        } else if (lowerType.includes('audio')) {
          assets.push({ type: 'audio', file: 'assets/audio_01.mp3', status: 'pending' });
        } else if (lowerType.includes('presentation')) {
          assets.push({ type: 'pdf', file: 'assets/presentation.pdf', status: 'pending' });
        } else if (lowerType.includes('pdf')) {
          assets.push({ type: 'pdf', file: 'assets/document.pdf', status: 'pending' });
        } else if (lowerType.includes('quiz') || lowerType.includes('survey') || lowerType.includes('exam')) {
          assets.push({
            type: 'quiz',
            file: 'quiz_01/quiz.json',
            htmlFile: 'quiz_01/quiz.html',
            sourcePlatform: 'thinkific',
            status: 'pending'
          });
        } else {
          assets.push({ type: 'notes', file: 'lesson.md', status: 'pending' });
        }

        lessons.push({ id: lessonId, title: lTitle, sourceUrl: takeUrl, assets: assets });

        internalLessonMap.push({
          moduleId: moduleId,
          moduleTitle: chTitle,
          lessonId: lessonId,
          lessonTitle: lTitle,
          sourceUrl: takeUrl,
          contentId: content.id,
          contentableId: extractPolymorphicId(content) || content.id,
          contentableType: cType,
          contentUrl: content.content_url || content.url || ''
        });
      });

      modules.push({ id: moduleId, title: chTitle, lessons: lessons });
    });

    const manifest = Spec.buildCourseManifest({
      id: courseObj.slug || courseSlug || courseTitle,
      title: courseTitle,
      instructor: instructor,
      sourcePlatform: 'thinkific',
      sourceUrl: window.location.origin + resolveThinkificPath('/courses/take/' + (courseObj.slug || courseSlug)),
      modules: modules
    });

    return {
      manifest: manifest,
      importBundle: buildImportBundleFromSyllabus({
        id: manifest.id,
        title: manifest.title,
        platform: 'thinkific',
        url: window.location.origin + resolveThinkificPath('/courses/take/' + (courseObj.slug || courseSlug)),
        modules: modules
      }),
      internalLessons: internalLessonMap,
      courseImages: extractCourseLevelImages(apiData),
      source: 'api'
    };
  }

  /**
   * Build a structure-only ImportBundle from an already-parsed syllabus (Phase 2 seam).
   * Media and exercises are populated later, during per-lesson archive, because their
   * locators (Wistia id, quiz payload) are not known at syllabus time.
   */
  function buildImportBundleFromSyllabus(opts) {
    const modules = Array.isArray(opts.modules) ? opts.modules : [];
    const items = [];
    const seenItemIds = new Set();
    const collections = modules.map((mod) => {
      const lessonIds = (mod.lessons || []).map((lesson) => {
        const rawId = String(lesson.id || 'lesson');
        let itemId = seenItemIds.has(rawId) ? (mod.id + '__' + rawId) : rawId;
        let suffix = 2;
        while (seenItemIds.has(itemId)) {
          itemId = mod.id + '__' + rawId + '_' + suffix++;
        }
        seenItemIds.add(itemId);
        items.push({
          id: itemId,
          kind: 'lesson',
          title: lesson.title || rawId,
          sourceUrl: lesson.sourceUrl || null,
          body: null,
          media: [],
          exercises: [],
          activity: null
        });
        return itemId;
      });
      return { id: mod.id, title: mod.title, level: null, items: lessonIds };
    });
    const out = {
      schemaVersion: 1,
      source: { platform: opts.platform || 'thinkific', url: opts.url || '', contentHash: null },
      concepts: [],
      collections: collections,
      items: items,
      exercises: [],
      media: []
    };
    if (opts.id) out.id = String(opts.id);
    if (opts.title) out.title = String(opts.title);
    return out;
  }

  /** Identify synthetic/ghost module IDs created by fallback DOM scrapes (e.g. `27_Module_27`). */
  function isSyntheticGhostModuleId(modId) {
    return /^\d+_Module_\d+$/i.test(String(modId || '')) || /^01_(?:Lessons|Course_Lessons)$/i.test(String(modId || ''));
  }

  function thinkificLessonIdentityKey(sourceUrl) {
    const clean = String(sourceUrl || '').split('?')[0].replace(/\/+$/, '').toLowerCase();
    const numId = extractThinkificContentIdFromUrl(clean);
    if (numId) return 'lesson_num:' + numId;
    return clean ? 'url:' + clean : '';
  }

  function normalizeTitleMatchKey(text) {
    return String(text || '')
      .replace(/^\d+_\s*/, '')
      .toLowerCase()
      .replace(/[^\p{L}\p{N}]+/gu, ' ')
      .trim();
  }

  /** Ask background.js if an archived/hydrated course already exists for this Thinkific URL/slug. */
  async function fetchExistingArchivedCourse(courseSlug) {
    try {
      const res = await Spec.sendRuntimeMessage({
        type: 'FIND_EXISTING_COURSE_FOR_URL',
        courseSlug: courseSlug || '',
        pageUrl: window.location.href
      });
      return res && res.ok && res.course ? res.course : null;
    } catch (_) {
      return null;
    }
  }

  /**
   * Anchor a freshly scraped Thinkific syllabus onto an existing archived/hydrated
   * course manifest so updates build on the exact existing module/lesson folder names
   * on disk instead of inventing new folders!
   */
  function alignSyllabusWithExistingManifest(syllabusResult, existingRecord) {
    if (!syllabusResult || !syllabusResult.manifest || !existingRecord || !existingRecord.manifest) {
      return syllabusResult;
    }
    const existingManifest = existingRecord.manifest;
    const incomingManifest = syllabusResult.manifest;

    const existingLessonByKey = new Map();
    const existingModByTitle = new Map();

    // First pass: real modules take precedence over any legacy synthetic ghost modules
    for (const passGhost of [false, true]) {
      for (const mod of (existingManifest.modules || [])) {
        if (!mod || !mod.id) continue;
        const isGhost = isSyntheticGhostModuleId(mod.id);
        if (isGhost !== passGhost) continue;

        if (!isGhost && mod.title) {
          const mKey = normalizeTitleMatchKey(mod.title);
          if (mKey && !existingModByTitle.has(mKey)) {
            existingModByTitle.set(mKey, { modId: mod.id, modTitle: mod.title });
          }
        }
        for (const l of (mod.lessons || [])) {
          if (!l || !l.id) continue;
          const idKey = thinkificLessonIdentityKey(l.sourceUrl);
          if (idKey && !existingLessonByKey.has(idKey)) {
            existingLessonByKey.set(idKey, {
              modId: mod.id,
              modTitle: mod.title,
              lessonId: l.id,
              lessonTitle: l.title
            });
          }
        }
      }
    }

    if (existingManifest.id) {
      incomingManifest.id = existingManifest.id;
    }

    const oldToNewMod = new Map();
    const oldToNewLessonKey = new Map();

    for (const mod of (incomingManifest.modules || [])) {
      if (!mod) continue;
      const oldModId = mod.id;
      const votes = new Map();
      for (const l of (mod.lessons || [])) {
        const match = existingLessonByKey.get(thinkificLessonIdentityKey(l && l.sourceUrl));
        if (match && !isSyntheticGhostModuleId(match.modId)) {
          votes.set(match.modId, (votes.get(match.modId) || 0) + 1);
        }
      }

      let targetModId = '';
      if (votes.size > 0) {
        let bestCount = -1;
        for (const [mId, cnt] of votes.entries()) {
          if (cnt > bestCount) {
            bestCount = cnt;
            targetModId = mId;
          }
        }
      } else if (mod.title) {
        const byTitle = existingModByTitle.get(normalizeTitleMatchKey(mod.title));
        if (byTitle) targetModId = byTitle.modId;
      }

      if (targetModId && targetModId !== oldModId) {
        mod.id = targetModId;
      }
      oldToNewMod.set(oldModId, mod.id);

      for (const l of (mod.lessons || [])) {
        if (!l) continue;
        const oldLessonId = l.id;
        const match = existingLessonByKey.get(thinkificLessonIdentityKey(l.sourceUrl));
        if (match && (!isSyntheticGhostModuleId(match.modId) || match.modId === mod.id)) {
          l.id = match.lessonId;
          oldToNewLessonKey.set(oldModId + '/' + oldLessonId, mod.id + '/' + match.lessonId);
        } else if (oldModId !== mod.id) {
          oldToNewLessonKey.set(oldModId + '/' + oldLessonId, mod.id + '/' + l.id);
        }
      }
    }

    for (const item of (syllabusResult.internalLessons || [])) {
      if (!item) continue;
      const remapped = oldToNewLessonKey.get(item.moduleId + '/' + item.lessonId);
      if (remapped) {
        const parts = remapped.split('/');
        item.moduleId = parts[0];
        item.lessonId = parts[1];
      } else if (oldToNewMod.has(item.moduleId)) {
        item.moduleId = oldToNewMod.get(item.moduleId);
      }
    }

    return syllabusResult;
  }

  /** Build a syllabus result directly from an already-archived manifest when Thinkific's API is unavailable. */
  function buildSyllabusResultFromCachedArchive(existingRecord) {
    const manifestClone = JSON.parse(JSON.stringify(existingRecord.manifest));
    const hasRealMods = (manifestClone.modules || []).some((m) => m && !isSyntheticGhostModuleId(m.id));
    if (hasRealMods) {
      manifestClone.modules = (manifestClone.modules || []).filter(
        (m) => m && (!isSyntheticGhostModuleId(m.id) || (m.lessons && m.lessons.length > 0))
      );
    }

    const internalLessons = [];
    for (const mod of (manifestClone.modules || [])) {
      for (const lesson of (mod.lessons || [])) {
        const contentId = extractThinkificContentIdFromUrl(lesson.sourceUrl);
        const lowerUrl = String(lesson.sourceUrl || '').toLowerCase();
        let inferredType = 'Lesson';
        if (lowerUrl.includes('/quizzes/') || lowerUrl.includes('/surveys/') || lowerUrl.includes('/exams/')) {
          inferredType = 'Quiz';
        } else if (lowerUrl.includes('/audios/')) {
          inferredType = 'Audio';
        } else if (lowerUrl.includes('/presentations/')) {
          inferredType = 'Presentation';
        } else if (lowerUrl.includes('/pdfs/')) {
          inferredType = 'Pdf';
        } else if (lowerUrl.includes('/downloads/')) {
          inferredType = 'Download';
        } else if (lowerUrl.includes('/multimedia/')) {
          inferredType = 'Multimedia';
        } else if (lowerUrl.includes('/videos/')) {
          inferredType = 'Video';
        } else if (lowerUrl.includes('/texts/') || lowerUrl.includes('/html_items/')) {
          inferredType = 'Text';
        }
        internalLessons.push({
          moduleId: mod.id,
          moduleTitle: mod.title || mod.id,
          lessonId: lesson.id,
          lessonTitle: lesson.title || lesson.id,
          sourceUrl: lesson.sourceUrl || '',
          contentId: contentId || '',
          contentableId: contentId || '',
          contentableType: inferredType,
          contentUrl: ''
        });
      }
    }

    return {
      manifest: manifestClone,
      internalLessons: internalLessons,
      courseImages: extractCourseLevelImages(null),
      source: 'cached-archive'
    };
  }

  /** Fallback syllabus scraper reading top-level chapters & lesson links from the sidebar DOM. */
  function scrapeDomSyllabus(courseSlug) {
    const titleEl =
      document.querySelector('[class*="course-player__course-title"], [data-qa="course-title"], .course-progress__title, h1');
    const courseTitle =
      (titleEl && titleEl.textContent ? titleEl.textContent.trim() : '') ||
      document.title.replace(/\s*[-|]\s*.*$/, '').trim() ||
      courseSlug ||
      'Thinkific Course';

    const modules = [];
    const internalLessons = [];
    const seenGlobalUrls = new Set();

    // Query chapter containers in strict specificity order so nested inner wrappers
    // inside a chapter never spawn bogus `27_Module_27` folders!
    const hasLessonLink = (el) => Boolean(el && el.querySelector('a[href*="/courses/take/"]'));
    let chapterEls = [];
    const specificSelectors = [
      '.course-player__chapters-menu > li',
      '.course-curriculum__chapter',
      'li[class*="chapter-item"]',
      '[data-qa="chapter-item"]'
    ];
    for (const sel of specificSelectors) {
      const found = Array.from(document.querySelectorAll(sel)).filter(hasLessonLink);
      if (found.length > 0) {
        chapterEls = found;
        break;
      }
    }
    if (chapterEls.length === 0) {
      const candidates = Array.from(
        document.querySelectorAll('[class*="chapter-item"], [data-qa*="chapter"]')
      ).filter(hasLessonLink);
      // Keep only outermost containers so child divs are never treated as extra modules
      chapterEls = candidates.filter((el) => !candidates.some((other) => other !== el && other.contains(el)));
    }

    if (chapterEls.length > 0) {
      chapterEls.forEach((chEl, chIdx) => {
        const chHeading = chEl.querySelector(
          'h2, h3, [class*="chapter-title"], [class*="chapter__title"], [class*="chapter-name"], button'
        );
        const rawHeading = (chHeading && chHeading.textContent ? chHeading.textContent : '')
          .replace(/\s+/g, ' ')
          .replace(/\s*\d+\s*\/\s*\d+\s*$/, '')
          .trim();
        const chTitle = rawHeading || ('Module ' + (chIdx + 1));
        const moduleId = Spec.formatOrderedId(modules.length + 1, chTitle, 'Module');

        const lessonLinks = Array.from(
          chEl.querySelectorAll('a[href*="/courses/take/"], [class*="content-item"] a, li[class*="content-item"]')
        );
        const lessons = [];

        lessonLinks.forEach((el) => {
          const anchor = el.tagName === 'A' ? el : el.querySelector('a');
          const href = anchor ? anchor.getAttribute('href') : '';
          const absUrl = href ? new URL(href, window.location.origin).href : window.location.href;
          const normUrl = absUrl.split('?')[0].replace(/\/+$/, '');
          if (href && seenGlobalUrls.has(normUrl)) return;
          if (href) seenGlobalUrls.add(normUrl);

          const rawText = (el.textContent || '').replace(/\s+/g, ' ').trim();
          if (!rawText) return;
          const lessonId = Spec.formatOrderedId(lessons.length + 1, rawText, 'Lesson');
          lessons.push({
            id: lessonId,
            title: rawText,
            sourceUrl: absUrl,
            assets: [{ type: 'notes', file: 'lesson.md', status: 'pending' }]
          });
          internalLessons.push({
            moduleId: moduleId,
            moduleTitle: chTitle,
            lessonId: lessonId,
            lessonTitle: rawText,
            sourceUrl: absUrl,
            contentableType: 'Lesson'
          });
        });

        if (lessons.length > 0) {
          modules.push({ id: moduleId, title: chTitle, lessons: lessons });
        }
      });
    }

    // Flat link fallback when chapter wrappers use custom theme classes
    if (modules.length === 0) {
      const links = Array.from(document.querySelectorAll('a[href*="/courses/take/"]'));
      const seen = new Set();
      const lessons = [];
      links.forEach((a) => {
        const absUrl = new URL(a.getAttribute('href'), window.location.origin).href;
        if (seen.has(absUrl)) return;
        seen.add(absUrl);
        const text = (a.textContent || '').replace(/\s+/g, ' ').trim();
        if (!text) return;
        const lessonId = Spec.formatOrderedId(lessons.length + 1, text, 'Lesson');
        lessons.push({
          id: lessonId,
          title: text,
          sourceUrl: absUrl,
          assets: [{ type: 'notes', file: 'lesson.md', status: 'pending' }]
        });
        internalLessons.push({
          moduleId: '01_Course_Lessons',
          moduleTitle: 'Course Lessons',
          lessonId: lessonId,
          lessonTitle: text,
          sourceUrl: absUrl,
          contentableType: 'Lesson'
        });
      });

      if (lessons.length > 0) {
        modules.push({ id: '01_Course_Lessons', title: 'Course Lessons', lessons: lessons });
      }
    }

    const manifest = Spec.buildCourseManifest({
      id: courseSlug || courseTitle,
      title: courseTitle,
      sourcePlatform: 'thinkific',
      sourceUrl: window.location.href,
      modules: modules
    });

    return {
      manifest: manifest,
      importBundle: buildImportBundleFromSyllabus({
        id: manifest.id,
        title: manifest.title,
        platform: 'thinkific',
        url: window.location.href,
        modules: modules
      }),
      internalLessons: internalLessons,
      courseImages: extractCourseLevelImages(null),
      source: 'dom'
    };
  }

  /**
   * Try Thinkific's same-origin Course Player API first (retrying once on transient failure),
   * aligning against any existing archived/hydrated course manifest; fall back to cached
   * archive structure before ever scraping DOM chapter wrappers.
   */
  async function scanSyllabus() {
    const info = detectThinkific();
    const existingRecord = await fetchExistingArchivedCourse(info.courseSlug);

    if (info.courseSlug) {
      for (let attempt = 0; attempt < 2; attempt++) {
        try {
          const apiData = await fetchJsonSameOrigin('/api/course_player/v2/courses/' + encodeURIComponent(info.courseSlug));
          if (apiData && (apiData.chapters || apiData.course || apiData.contents)) {
            const apiSyllabus = parseThinkificApiSyllabus(apiData, info.courseSlug);
            return alignSyllabusWithExistingManifest(apiSyllabus, existingRecord);
          }
        } catch (_) {
          if (attempt === 0) {
            await new Promise((r) => setTimeout(r, 300));
          }
        }
      }
    }

    if (
      existingRecord &&
      existingRecord.manifest &&
      Array.isArray(existingRecord.manifest.modules) &&
      existingRecord.manifest.modules.length > 0
    ) {
      return buildSyllabusResultFromCachedArchive(existingRecord);
    }

    const domSyllabus = scrapeDomSyllabus(info.courseSlug);
    return alignSyllabusWithExistingManifest(domSyllabus, existingRecord);
  }

  // ===========================================================================
  // 5. Native Thinkific Quiz & Lesson API Helpers
  // ===========================================================================

  /**
   * Determine whether a Thinkific quiz choice is marked correct in the API payload.
   * Thinkific's Course Player v2 API returns one of:
   *   - Boolean `correct` / `is_correct` / `credited`
   *   - Matching ID inside `question.correct_choice_ids`
   *   - Base64-encoded `choice.credited` token wrapping `"true"`/`"false"` in random
   *     digits (e.g., `atob("ODl0cnVlNzI=") -> "89true72"`, `atob("NDlmYWxzZTIy") -> "49false22"`).
   */
  function isThinkificChoiceCorrect(choice, correctIdSet) {
    if (!choice) return false;
    if (choice.correct === true || choice.is_correct === true || choice.credited === true) {
      return true;
    }
    if (correctIdSet && correctIdSet.has(String(choice.id))) {
      return true;
    }
    if (typeof choice.credited === 'string' && choice.credited.trim()) {
      const raw = choice.credited.trim();
      if (/^\d*true\d*$/i.test(raw)) return true;
      if (/^\d*false\d*$/i.test(raw)) return false;
      try {
        const decoded = atob(raw).trim();
        if (/^\d*true\d*$/i.test(decoded)) return true;
        if (/^\d*false\d*$/i.test(decoded)) return false;
      } catch (_) {
        // Ignore malformed Base64 strings
      }
    }
    return false;
  }

  /** Convert a Thinkific `/api/course_player/v2/quizzes/<id>` response into SPEC v1.1 `quiz.json`. */
  function parseThinkificQuizPayload(quizData, meta) {
    if (!quizData || typeof quizData !== 'object') return null;

    const questionsRaw =
      quizData.questions ||
      (quizData.quiz && quizData.quiz.questions) ||
      (quizData.survey && quizData.survey.questions) ||
      [];
    if (!Array.isArray(questionsRaw) || questionsRaw.length === 0) return null;

    const choicesAll = Array.isArray(quizData.choices)
      ? quizData.choices
      : (Array.isArray(quizData.answers) ? quizData.answers : []);
    const choiceById = new Map();
    choicesAll.forEach((c) => {
      if (c && c.id != null) choiceById.set(String(c.id), c);
    });

    // Respect `quiz.question_ids` ordering if present, else `position`
    const sortedQuestions = [...questionsRaw];
    const orderIds = quizData.quiz && Array.isArray(quizData.quiz.question_ids)
      ? quizData.quiz.question_ids.map(String)
      : null;
    if (orderIds && orderIds.length > 0) {
      sortedQuestions.sort((a, b) => {
        const ia = orderIds.indexOf(String(a.id));
        const ib = orderIds.indexOf(String(b.id));
        return (ia === -1 ? 9999 : ia) - (ib === -1 ? 9999 : ib);
      });
    } else {
      sortedQuestions.sort((a, b) => (a.position || 0) - (b.position || 0));
    }

    const extractChoiceText = (c) =>
      Md.htmlToMarkdown(c.text || c.body || c.label || c.answer || c.content || c.title || '');

    const questions = sortedQuestions.map((q) => {
      let qChoices = [];
      if (Array.isArray(q.choices) && q.choices.length > 0) {
        qChoices = q.choices;
      } else if (Array.isArray(q.answers) && q.answers.length > 0) {
        qChoices = q.answers;
      } else if (Array.isArray(q.choice_ids) && q.choice_ids.length > 0) {
        qChoices = q.choice_ids.map((cid) => choiceById.get(String(cid))).filter(Boolean);
      } else {
        qChoices = choicesAll
          .filter((c) => String(c.question_id) === String(q.id))
          .sort((a, b) => (a.position || 0) - (b.position || 0));
      }

      const correctIdSet = new Set(
        (Array.isArray(q.correct_choice_ids) ? q.correct_choice_ids : []).map(String)
      );

      const options = qChoices.map(extractChoiceText).filter(Boolean);
      let correct = qChoices
        .filter((c) => isThinkificChoiceCorrect(c, correctIdSet))
        .map(extractChoiceText)
        .filter(Boolean);

      if (correct.length === 0 && typeof q.correct_answer === 'string' && q.correct_answer.trim()) {
        correct = [Md.htmlToMarkdown(q.correct_answer)];
      }

      const isMulti =
        q.display_type === 'checkbox' ||
        q.question_type === 'multiple_response' ||
        q.type === 'multiple_response' ||
        q.multi_select === true ||
        q.allow_multiple === true ||
        correct.length > 1;

      // Thinkific Course Player v2 stores teacher explanations in `text_explanation`
      const feedbackParts = [
        q.text_explanation,
        q.explanation,
        q.explanation_text,
        q.feedback,
        q.answer_explanation
      ]
        .map((s) => Md.htmlToMarkdown(s || ''))
        .filter(Boolean);

      const sourceQId = q.id != null ? String(q.id) : '';
      const qMd = Md.htmlToMarkdown(q.prompt || q.question || q.text || q.body || q.title || '');
      const sessionHit =
        (sourceQId && sessionCapturedNativeAnswers.get('id:' + sourceQId)) ||
        sessionCapturedNativeAnswers.get('txt:' + qMd.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim()) ||
        null;

      let finalCorrect = correct;
      if (finalCorrect.length === 0 && sessionHit && Array.isArray(sessionHit.correctAnswers) && sessionHit.correctAnswers.length > 0) {
        finalCorrect = sessionHit.correctAnswers.slice();
      }
      let finalFeedback = feedbackParts.join('\n\n');
      if (sessionHit && sessionHit.explanation && sessionHit.explanation.length > finalFeedback.length) {
        finalFeedback = sessionHit.explanation;
      }

      return {
        question: qMd,
        type: options.length > 0 ? (isMulti ? 'checkbox' : 'radio') : 'text',
        options: options,
        correct: finalCorrect,
        feedback: finalFeedback,
        images: [],
        // Preserve Thinkific's numeric question ID (`div#question-<id>`) so passive
        // answer capture matches 100% deterministically even with rich Markdown prompts!
        context: sourceQId ? { sourceQuestionId: sourceQId } : undefined
      };
    });

    const hasAnyCorrect = questions.some((q) => q.correct && q.correct.length > 0);
    const quizTitle =
      (quizData.quiz && (quizData.quiz.name || quizData.quiz.title)) ||
      (meta && meta.title) ||
      'Thinkific Quiz';

    return Spec.buildQuizPayload({
      meta: Object.assign({ sourcePlatform: 'thinkific', graded: hasAnyCorrect }, meta, { title: quizTitle }),
      questions: questions
    });
  }

  /** Extract media URLs, Wistia IDs, Thinkific video IDs, and DRM flags from an API lesson payload. */
  function extractMediaFromApiPayload(payload, lessonUrl) {
    const streams = [];
    const wistiaIds = new Set();
    let drmProtected = false;
    if (!payload || typeof payload !== 'object') {
      return { streams: streams, wistiaIds: [], drmProtected: false, videoIds: [] };
    }

    const serialized = JSON.stringify(payload);
    // Only trust explicit DRM boolean fields — never match prose words like "license" or S3 signature hashes!
    const lessonDrmFlag = /"(?:drm_enabled|widevine_enabled|fairplay_enabled|eme_enabled)"\s*:\s*true/i.test(serialized);
    if (lessonDrmFlag) {
      drmProtected = true;
    }

    // Recursively collect Thinkific video IDs & Wistia identifiers across `audio`, `audios`, `blocks`, `slides`, `multimedia`, etc.
    const videoIds = new Set();
    const visited = new WeakSet();
    const collectVideoObjs = (obj, depth) => {
      if (!obj || typeof obj !== 'object' || depth > 10 || visited.has(obj)) return;
      visited.add(obj);
      if (Array.isArray(obj)) {
        for (const item of obj) collectVideoObjs(item, depth + 1);
        return;
      }
      if (obj.video_id) videoIds.add(String(obj.video_id));
      if (obj.wistia_id && typeof obj.wistia_id === 'string' && /^[a-zA-Z0-9]{8,16}$/.test(obj.wistia_id)) {
        wistiaIds.add(obj.wistia_id);
      }
      if (obj.identifier && typeof obj.identifier === 'string' && /^[a-zA-Z0-9]{8,16}$/.test(obj.identifier)) {
        wistiaIds.add(obj.identifier);
      }
      if (Array.isArray(obj.videos)) {
        obj.videos.forEach((v) => {
          if (v && v.id) videoIds.add(String(v.id));
          if (v && v.identifier) wistiaIds.add(String(v.identifier));
          if (v && v.wistia_id) wistiaIds.add(String(v.wistia_id));
        });
      }
      if (obj.video && typeof obj.video === 'object') {
        if (obj.video.id) videoIds.add(String(obj.video.id));
        if (obj.video.identifier) wistiaIds.add(String(obj.video.identifier));
      }
      for (const val of Object.values(obj)) {
        if (val && typeof val === 'object') collectVideoObjs(val, depth + 1);
      }
    };
    collectVideoObjs(payload, 0);

    const urlRe = /https?:\/\/[^\s"'<>\\]+/gi;
    const seen = new Set();
    let m;
    while ((m = urlRe.exec(serialized)) !== null) {
      const u = m[0];
      if (seen.has(u)) continue;
      seen.add(u);
      const wm = u.match(/wistia\.(?:net|com)\/embed\/(?:iframe|medias)\/([a-zA-Z0-9]+)/i);
      if (wm) wistiaIds.add(wm[1]);
      const info = classifyResourceUrl(u);
      if (info) {
        if (info.drmProtected) drmProtected = true;
        const isVideoKind = ['mp4', 'hls', 'dash', 'wistia', 'embed'].includes(info.kind);
        streams.push({
          url: u,
          kind: info.kind,
          wistiaId: wm ? wm[1] : undefined,
          // Never stamp lesson-level DRM onto audio/pdf/caption streams unless that URL itself is DRM!
          drmProtected: isVideoKind ? (info.drmProtected || lessonDrmFlag) : info.drmProtected,
          source: 'thinkific-api',
          lessonUrl: lessonUrl,
          capturedAt: new Date().toISOString()
        });
      }
    }

    wistiaIds.forEach((wid) => {
      const embedUrl = 'https://fast.wistia.net/embed/iframe/' + wid;
      if (!seen.has(embedUrl)) {
        seen.add(embedUrl);
        streams.push({
          url: embedUrl,
          kind: 'wistia',
          wistiaId: wid,
          label: 'Wistia Video (' + wid + ')',
          drmProtected: lessonDrmFlag,
          source: 'thinkific-api',
          lessonUrl: lessonUrl,
          capturedAt: new Date().toISOString()
        });
      }
    });

    return {
      streams: streams,
      wistiaIds: Array.from(wistiaIds),
      videoIds: Array.from(videoIds),
      drmProtected: drmProtected
    };
  }

  /** Fetch same-origin `/contents/<contentId>/play` or `contentUrl` HTML to discover embedded `<audio>` / Wistia players. */
  async function fetchThinkificContentPlayHtml(contentId, extraUrl) {
    const urls = [];
    if (contentId) {
      urls.push(resolveThinkificPath('/api/course_player/v2/contents/' + encodeURIComponent(contentId) + '/play'));
    }
    if (extraUrl && typeof extraUrl === 'string') {
      try {
        const parsed = new URL(extraUrl, window.location.href);
        if (parsed.origin === window.location.origin) urls.push(parsed.href);
      } catch (_) {}
    }
    for (const u of [...new Set(urls)]) {
      try {
        const resp = await fetch(u, { credentials: 'include' });
        if (resp.ok) {
          const ct = String(resp.headers.get('content-type') || '');
          if (/html|text/i.test(ct) || !ct) {
            return await resp.text();
          }
        }
      } catch (_) {}
    }
    return '';
  }

  /** Fetch Thinkific's same-origin video iframe HTML to extract Wistia ID, HLS, and full transcript. */
  async function fetchThinkificPlayPageWistia(contentId, videoId, lessonUrl) {
    if (!contentId || !videoId) return null;
    const url = resolveThinkificPath('/api/course_player/v2/contents/' + encodeURIComponent(contentId) + '/play/' + encodeURIComponent(videoId));
    const maxRetries = 3;
    for (let attempt = 0; attempt <= maxRetries; attempt++) {
      if (batchScanCancelled) return null;
      try {
        const resp = await fetch(url, { credentials: 'include' });
        if (resp.ok) {
          const html = await resp.text();
          return extractWistiaFromDocumentOrHtml(null, html, lessonUrl);
        }
        if (resp.status === 401 || resp.status === 403 || resp.status === 404) return null;
        const retryable = resp.status === 429 || resp.status === 408 || (resp.status >= 500 && resp.status <= 599);
        if (retryable && attempt < maxRetries) {
          const retryMs = parseRetryAfterMs(resp.headers && resp.headers.get('retry-after')) ||
            Math.min(10000, 1200 * Math.pow(2, attempt));
          await sleepInterruptible(retryMs);
          continue;
        }
        return null;
      } catch (_) {
        if (attempt < maxRetries) {
          await sleepInterruptible(Math.min(10000, 1200 * Math.pow(2, attempt)));
          continue;
        }
        return null;
      }
    }
    return null;
  }

  /** Extract Thinkific's numeric content ID from ANY player route (`/lessons/`, `/quizzes/`, `/pdfs/`, `/audios/`, etc.). */
  function extractThinkificContentIdFromUrl(url) {
    const m = String(url || '').match(
      /\/(?:lessons|quizzes|pdfs|downloads|audios|videos|presentations|surveys|multimedia|assignments|texts|html_items|discussions|exams)\/(\d+)/i
    );
    return m ? m[1] : null;
  }

  /** Match the active browser URL to its module/lesson slot inside a scanned manifest. */
  function locateLessonInManifest(manifest, currentUrl) {
    const normCurrent = String(currentUrl || '').split('?')[0].replace(/\/+$/, '');
    for (const mod of (manifest.modules || [])) {
      for (const lesson of (mod.lessons || [])) {
        const normLesson = String(lesson.sourceUrl || '').split('?')[0].replace(/\/+$/, '');
        if (normLesson && normCurrent === normLesson) return { module: mod, lesson: lesson };
      }
    }

    // Thinkific URLs use `/lessons/<id>`, `/quizzes/<id>`, `/pdfs/<id>`, `/downloads/<id>`, etc.
    const currentContentId = extractThinkificContentIdFromUrl(normCurrent);
    if (currentContentId) {
      for (const mod of (manifest.modules || [])) {
        for (const lesson of (mod.lessons || [])) {
          const lessonContentId = extractThinkificContentIdFromUrl(lesson.sourceUrl);
          if (lessonContentId && lessonContentId === currentContentId) {
            return { module: mod, lesson: lesson };
          }
        }
      }
    }
    return null;
  }

  /** Return 'include' for same-origin fetches, or 'omit' for cross-origin CDNs (avoids CORS '*' errors). */
  function credentialsForUrl(url) {
    try {
      const target = new URL(url, window.location.href);
      return target.origin === window.location.origin ? 'include' : 'omit';
    } catch (_) {
      return 'omit';
    }
  }

  /** Fetch a PDF, audio, or binary attachment in-page and encode as Base64 for runtime messaging. */
  async function tryFetchBinaryAsBase64(url, opts) {
    const maxBytes = (opts && Number.isFinite(opts.maxBytes)) ? opts.maxBytes : 25 * 1024 * 1024;
    const ctrl = typeof AbortController !== 'undefined' ? new AbortController() : null;
    try {
      const fetchOpts = { credentials: credentialsForUrl(url) };
      if (ctrl) fetchOpts.signal = ctrl.signal;
      const resp = await fetch(url, fetchOpts);
      if (!resp.ok) return null;
      const contentType = resp.headers.get('content-type') || 'application/octet-stream';
      const contentDisposition = resp.headers.get('content-disposition') || '';
      if (/^text\/html/i.test(contentType)) {
        if (ctrl) ctrl.abort();
        return { isHtml: true, mime: contentType, contentDisposition: contentDisposition };
      }
      const declaredLen = Number(resp.headers.get('content-length') || 0);
      if (declaredLen > maxBytes) {
        if (ctrl) ctrl.abort();
        return { tooLarge: true, mime: contentType, contentDisposition: contentDisposition, size: declaredLen };
      }
      const buf = await resp.arrayBuffer();
      if (buf.byteLength === 0) return null;
      if (buf.byteLength > maxBytes) {
        return { tooLarge: true, mime: contentType, contentDisposition: contentDisposition, size: buf.byteLength };
      }
      const bytes = new Uint8Array(buf);
      let binary = '';
      const chunk = 0x8000;
      for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
      }
      return {
        base64: btoa(binary),
        mime: contentType,
        contentDisposition: contentDisposition,
        size: buf.byteLength
      };
    } catch (_) {
      return null;
    }
  }

  async function tryFetchText(url) {
    try {
      const resp = await fetch(url, { credentials: credentialsForUrl(url) });
      if (!resp.ok) return null;
      const buf = await resp.arrayBuffer();
      try {
        return new TextDecoder('utf-8', { fatal: true }).decode(buf);
      } catch (_) {
        return new TextDecoder('windows-1252').decode(buf);
      }
    } catch (_) {
      return null;
    }
  }

  /**
   * Locate the main lesson content wrapper (preferring the outer `.course-player__content`
   * so text/quiz links placed below an embedded video player are always included).
   */
  const TRACKER_PIXEL_RE = /(deadlinefunnel\.com\/pixel|\/pixel\/|facebook\.com\/tr\b|doubleclick\.net|google-analytics\.com|googletagmanager\.com|bat\.bing\.com|px\.ads\.linkedin)/i;

  function findActiveLessonDomContainer() {
    const selectors = [
      '.content-surface',
      '[class*="content-surface"]',
      '.course-player__content',
      '[class*="take-lesson"]',
      '.course-player__content-inner',
      '.fr-view',
      'main article',
      'main',
      'article'
    ];
    for (const sel of selectors) {
      const el = document.querySelector(sel);
      if (el && (el.innerText || '').trim().length > 10) return el;
    }
    return document.body;
  }

  /** Ask background.js to resolve Wistia media IDs into direct MP4/audio URLs and WebVTT captions. */
  async function resolveWistiaStreamsViaBackground(wistiaIds) {
    const resolvedStreams = [];
    const captions = [];
    for (const wid of (wistiaIds || [])) {
      const res = await Spec.sendRuntimeMessage({ type: 'RESOLVE_WISTIA_MEDIA', wistiaId: wid });
      if (res && res.ok) {
        if (res.mp4Url) {
          resolvedStreams.push({
            url: res.mp4Url,
            kind: 'mp4',
            wistiaId: wid,
            label: res.label || ('Wistia MP4 (' + (res.height || 'HD') + 'p)'),
            drmProtected: false,
            source: 'wistia-json',
            lessonUrl: window.location.href,
            capturedAt: new Date().toISOString()
          });
        } else if (res.isAudio && res.audioUrl) {
          resolvedStreams.push({
            url: res.audioUrl,
            kind: 'audio',
            ext: res.audioExt || 'mp3',
            wistiaId: wid,
            label: res.name || 'Lesson Audio',
            drmProtected: false,
            source: 'wistia-audio',
            lessonUrl: window.location.href,
            capturedAt: new Date().toISOString()
          });
        }
        if (Array.isArray(res.captions)) {
          res.captions.forEach((c) => captions.push(c));
        }
      }
    }
    return { streams: resolvedStreams, captions: captions };
  }

  // ===========================================================================
  // 6. Single-Lesson & Full-Course Archiving Flows
  // ===========================================================================

  /** Archive the currently open Thinkific lesson (DOM notes, transcript, VTT, PDFs, bridged forms). */
  async function scrapeCurrentLesson(options) {
    const opts = options || {};
    const syllabusResult = await scanSyllabus();
    const manifest = syllabusResult.manifest;
    const matched = locateLessonInManifest(manifest, window.location.href);

    let mod = matched ? matched.module : null;
    let lesson = matched ? matched.lesson : null;

    if (!mod || !lesson) {
      const heading = document.querySelector('.course-player__content h1, .course-player__content h2, main h1, h1');
      const lessonTitle = (heading && heading.textContent ? heading.textContent.trim() : '') || document.title || 'Current Lesson';
      const lessonId = Spec.formatOrderedId(1, lessonTitle, 'Lesson');
      mod = manifest.modules[0] || { id: '01_Lessons', title: 'Lessons', lessons: [] };
      if (manifest.modules.length === 0) manifest.modules.push(mod);
      lesson = { id: lessonId, title: lessonTitle, sourceUrl: window.location.href, assets: [] };
      mod.lessons.push(lesson);
    }

    // SPEC v1.1 nested lesson folder: `<moduleId>/<lessonId>/`
    const lessonDir = mod.id + '/' + lesson.id;
    const container = findActiveLessonDomContainer();
    const mediaSnapshot = sniffDomMedia();
    const wistiaResolved = await resolveWistiaStreamsViaBackground(mediaSnapshot.wistiaIds);
    const pageStreams = mediaSnapshot.streams
      .filter((s) => s.kind !== 'pdf')
      .concat(wistiaResolved.streams);

    // Also query Thinkific's same-origin lesson/quiz API when available so native Thinkific
    // quizzes, PDF lessons, and Downloads-tab attachments are always captured completely!
    let currentApiPayload = null;
    const matchedMeta = (syllabusResult.internalLessons || []).find(
      (m) => m.moduleId === mod.id && m.lessonId === lesson.id
    );
    if (matchedMeta && (matchedMeta.contentId || matchedMeta.contentableId)) {
      currentApiPayload = await fetchThinkificLessonApi(matchedMeta).catch(() => null);
    } else {
      const urlContentId = extractThinkificContentIdFromUrl(window.location.href);
      if (urlContentId) {
        const lowerPath = String(window.location.pathname || '').toLowerCase();
        let routeType = 'Lesson';
        if (/\/(?:quizzes|surveys|exams)\//.test(lowerPath)) routeType = 'Quiz';
        else if (/\/audios\//.test(lowerPath)) routeType = 'Audio';
        else if (/\/pdfs\//.test(lowerPath)) routeType = 'Pdf';
        else if (/\/presentations\//.test(lowerPath)) routeType = 'Presentation';
        else if (/\/downloads\//.test(lowerPath)) routeType = 'Download';
        else if (/\/multimedia\//.test(lowerPath)) routeType = 'Multimedia';
        else if (/\/videos\//.test(lowerPath)) routeType = 'Video';
        else if (/\/(?:texts|html_items)\//.test(lowerPath)) routeType = 'Text';
        currentApiPayload = await fetchThinkificLessonApi({
          contentId: urlContentId,
          contentableId: urlContentId,
          contentableType: routeType
        }).catch(() => null);
      }
    }
    const currentApiJson = currentApiPayload ? JSON.stringify(currentApiPayload) : '';

    // Scan BOTH the lesson DOM container AND the non-chrome body/API payload
    // so quiz links & PDF attachments placed in sibling lesson sections are always caught!
    const gforms = extractGoogleFormsFromHtmlAndDom(
      (container.innerHTML || '') + ' ' + currentApiJson,
      document.body,
      window.location.href
    );
    const pdfs = extractPdfsFromHtmlAndDom(
      (container.innerHTML || '') + ' ' + currentApiJson,
      document.body,
      window.location.href,
      currentApiPayload
    );
    const images = extractImagesFromHtmlAndDom(container.innerHTML || '', container, window.location.href)
      .filter((img) => img && img.url && !TRACKER_PIXEL_RE.test(img.url));

    const files = [];
    const directDownloads = []; // URLs downloaded directly by background.js into SPEC v1.1 folders
    const linkEntries = [];
    const assets = [];

    // 0. Persistent course-wide images (header logo, cover, banner) -> `<course>/assets/`
    //    Deduplicated by background.js so they are only downloaded once per course!
    await collectCourseLevelAssets(syllabusResult.courseImages, manifest, files, directDownloads);

    // Maps used to rewrite external URLs inside `lesson.md` to local relative SPEC v1.1 paths
    const urlMap = {};
    const imageMap = {};
    const quizMdList = [];

    // 1. Download & map lesson images into `<lessonDir>/assets/img_01.<ext>`
    for (let i = 0; i < images.length; i++) {
      const img = images[i];
      let fetched = null;
      if (!img.url.startsWith('data:')) {
        fetched = await tryFetchBinaryAsBase64(img.url);
      }
      const ext = guessImageExtension(img.url, fetched ? fetched.mime : '');
      const imgRel = 'assets/img_' + Spec.padIndex(i + 1, 2) + ext;
      imageMap[img.url] = './' + imgRel;

      if (fetched && fetched.base64) {
        files.push({ path: lessonDir + '/' + imgRel, mime: fetched.mime || 'image/png', base64: fetched.base64 });
        assets.push({ type: 'image', file: imgRel, status: 'archived' });
      } else if (!img.url.startsWith('data:')) {
        directDownloads.push({ url: img.url, path: lessonDir + '/' + imgRel, kind: 'image' });
        assets.push({ type: 'image', file: imgRel, externalUrl: img.url, status: 'archived' });
      }
    }

    // 2. Download & map PDFs and audio files into `<lessonDir>/assets/<name>.<ext>`
    const mdResources = [];
    const seenAssetUrls = new Set();
    let pdfsCount = 0;
    let audiosCount = 0;
    for (let i = 0; i < pdfs.length; i++) {
      const pdf = pdfs[i];
      seenAssetUrls.add(pdf.url);
      let isAudio = pdf.kind === 'audio' || Boolean(inferAudioExtFromHints(pdf.url, pdf.label, '', ''));
      let fetched = null;
      if (isAudio || opts.bundlePdfs !== false) fetched = await tryFetchBinaryAsBase64(pdf.url);
      const hintedExt = inferAudioExtFromHints(
        pdf.url,
        pdf.label,
        fetched ? fetched.contentDisposition : '',
        fetched ? fetched.mime : ''
      );
      if (fetched && /^audio\//i.test(fetched.mime || '')) isAudio = true;
      else if (hintedExt) isAudio = true;

      const assetExt = isAudio ? (hintedExt || (pdf.ext && pdf.kind === 'audio' ? String(pdf.ext).toLowerCase() : 'mp3')) : 'pdf';
      const assetType = isAudio ? 'audio' : 'pdf';
      if (isAudio) audiosCount++;
      else pdfsCount++;
      const defaultMime = isAudio
        ? (assetExt === 'mp3' ? 'audio/mpeg' : assetExt === 'm4a' ? 'audio/mp4' : 'audio/' + assetExt)
        : 'application/pdf';
      const cleanStem = String(pdf.label || '').replace(/\.(pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i, '');
      const pdfBase = Spec.safeFileSegment(cleanStem, (isAudio ? 'audio_' : 'document_') + Spec.padIndex(i + 1, 2));
      const pdfRel = 'assets/' + pdfBase + '.' + assetExt;
      urlMap[pdf.url] = './' + pdfRel;
      mdResources.push({ label: pdf.label, file: './' + pdfRel, url: pdf.url });

      if (fetched && fetched.base64 && !fetched.isHtml) {
        files.push({ path: lessonDir + '/' + pdfRel, mime: fetched.mime || defaultMime, base64: fetched.base64 });
        assets.push({ type: assetType, file: pdfRel, externalUrl: pdf.url, status: 'archived' });
      } else {
        directDownloads.push({ url: pdf.url, path: lessonDir + '/' + pdfRel, kind: assetType });
        assets.push({ type: assetType, file: pdfRel, externalUrl: pdf.url, status: 'archived' });
      }
    }

    // 2B. Archive any non-DRM `kind === 'audio'` streams (e.g. Wistia audio-only embeds) not yet mapped
    let extraAudioIdx = pdfs.length;
    for (const s of pageStreams) {
      if (!s || s.kind !== 'audio' || s.drmProtected || !s.url || seenAssetUrls.has(s.url) || urlMap[s.url]) continue;
      seenAssetUrls.add(s.url);
      extraAudioIdx++;
      const audioExt = (s.ext && String(s.ext).toLowerCase()) || inferAudioExtFromHints(s.url, s.label, '', '') || 'mp3';
      const cleanStem = String(s.label || '').replace(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i, '');
      const audioBase = Spec.safeFileSegment(cleanStem, 'audio_' + Spec.padIndex(extraAudioIdx, 2));
      const audioRel = 'assets/' + audioBase + '.' + audioExt;
      urlMap[s.url] = './' + audioRel;
      mdResources.push({ label: s.label || ('Audio ' + extraAudioIdx), file: './' + audioRel, url: s.url });
      const fetched = await tryFetchBinaryAsBase64(s.url);
      const defaultMime = audioExt === 'mp3' ? 'audio/mpeg' : audioExt === 'm4a' ? 'audio/mp4' : 'audio/' + audioExt;
      if (fetched && fetched.base64 && !fetched.isHtml) {
        files.push({ path: lessonDir + '/' + audioRel, mime: fetched.mime || defaultMime, base64: fetched.base64 });
      } else {
        directDownloads.push({ url: s.url, path: lessonDir + '/' + audioRel, kind: 'audio' });
      }
      assets.push({ type: 'audio', file: audioRel, externalUrl: s.url, status: 'archived' });
      audiosCount++;
    }

    // 3. Map & register bridged Google Forms into nested `<lessonDir>/quiz_01/quiz.{json,html}`
    gforms.forEach((gf, idx) => {
      const quizFolder = 'quiz_' + Spec.padIndex(idx + 1, 2);
      const quizFile = quizFolder + '/quiz.json';
      const quizHtmlFile = quizFolder + '/quiz.html';
      urlMap[gf.url] = './' + quizHtmlFile;
      quizMdList.push({
        label: gf.label || (lesson.title + ' — Quiz'),
        htmlFile: './' + quizHtmlFile,
        jsonFile: './' + quizFile
      });
      assets.push({
        type: 'quiz',
        file: quizFile,
        htmlFile: quizHtmlFile,
        sourcePlatform: 'google-forms',
        externalUrl: gf.url,
        status: 'pending'
      });
      linkEntries.push({
        formId: gf.formId,
        courseId: manifest.id,
        courseTitle: manifest.title,
        moduleId: mod.id,
        moduleTitle: mod.title,
        lessonId: lesson.id,
        lessonTitle: lesson.title,
        quizFile: quizFile,
        externalUrl: gf.url,
        linkLabel: gf.label || '',
        isFeedback: Spec.isFeedbackOrSurveyText(gf.label || ''),
        status: 'pending'
      });
    });

    // 3B. Native Thinkific Quiz (`<lessonDir>/quiz_01/quiz.{json,html}`)
    let nativeQuizzesSaved = 0;
    if (currentApiPayload) {
      const nativeQuizPayload = parseThinkificQuizPayload(currentApiPayload, {
        title: lesson.title,
        courseId: manifest.id,
        lessonId: mod.id + '/' + lesson.id,
        sourceUrl: window.location.href
      });
      if (nativeQuizPayload && nativeQuizPayload.questions.length > 0) {
        const qFolder = gforms.length === 0 ? 'quiz_01' : 'quiz_native';
        const qFile = qFolder + '/quiz.json';
        const qHtmlFile = qFolder + '/quiz.html';
        files.push({
          path: lessonDir + '/' + qFile,
          mime: 'application/json;charset=utf-8',
          text: JSON.stringify(nativeQuizPayload, null, 2)
        });
        quizMdList.push({
          label: nativeQuizPayload.meta.title || (lesson.title + ' — Quiz'),
          htmlFile: './' + qHtmlFile,
          jsonFile: './' + qFile
        });
        assets.push({
          type: 'quiz',
          file: qFile,
          htmlFile: qHtmlFile,
          sourcePlatform: 'thinkific',
          status: 'archived'
        });
        nativeQuizzesSaved++;
      }
    }

    // 4. Lesson Markdown (`<lessonDir>/lesson.md`) with local links + optional Wistia transcript
    //    For native Thinkific quiz pages where we archived the full interactive quiz above,
    //    keep `lesson.md` clean instead of dumping a single currently-displayed question fragment.
    const bodyMd = nativeQuizzesSaved > 0
      ? ('Interactive Thinkific quiz archived below (' + lesson.title + ').')
      : Md.elementToMarkdown(container, {
          baseUrl: window.location.href,
          linkMap: urlMap,
          imageMap: imageMap
        });
    const fullMd = Md.buildLessonMarkdown({
      title: lesson.title,
      courseTitle: manifest.title,
      moduleTitle: mod.title,
      sourceUrl: window.location.href,
      bodyMarkdown: bodyMd,
      urlMap: urlMap,
      imageMap: imageMap,
      quizzes: quizMdList,
      transcript: mediaSnapshot.transcript,
      resources: mdResources,
      streams: pageStreams
    });
    files.push({ path: lessonDir + '/lesson.md', mime: 'text/markdown;charset=utf-8', text: fullMd });
    assets.push({ type: 'notes', file: 'lesson.md', status: 'archived' });

    // 5. Video (`<lessonDir>/video.mp4`) — ALWAYS try downloading if a playable MP4 exists;
    //    only mark `drm-protected` when no playable MP4 exists AND real DRM markers are present.
    const videoStreams = pageStreams.filter((s) => ['mp4', 'hls', 'dash', 'wistia', 'embed'].includes(s.kind));
    const mp4Stream = videoStreams.find((s) => s.kind === 'mp4');
    const wistiaStream = videoStreams.find((s) => s.wistiaId);
    if (videoStreams.length > 0 || mediaSnapshot.drmDetected) {
      const willDownloadMp4 = Boolean(mp4Stream) && opts.downloadVideos !== false;
      const isDrm = !mp4Stream && (mediaSnapshot.drmDetected || videoStreams.some((s) => s.drmProtected));
      if (willDownloadMp4) {
        directDownloads.push({
          url: mp4Stream.url,
          wistiaId: mp4Stream.wistiaId || (wistiaStream && wistiaStream.wistiaId) || '',
          path: lessonDir + '/video.mp4',
          kind: 'video'
        });
      }
      assets.push({
        type: 'video',
        file: 'video.mp4',
        status: isDrm ? 'drm-protected' : (willDownloadMp4 ? 'archived' : 'expected'),
        streams: videoStreams.map((s) => ({
          kind: s.kind,
          url: s.url,
          wistiaId: s.wistiaId,
          drmProtected: mp4Stream ? false : Boolean(s.drmProtected)
        }))
      });
    }

    // 6. Captions (`<lessonDir>/video.vtt`)
    const fetchedCaptionUrls = new Set();
    const captionStreams = pageStreams.filter((s) => s.kind === 'captions');
    for (let i = 0; i < wistiaResolved.captions.length; i++) {
      const cap = wistiaResolved.captions[i];
      const capFile = wistiaResolved.captions.length === 1
        ? 'video.vtt'
        : 'video_' + (cap.lang || (i + 1)) + '.vtt';
      if (cap.vtt) {
        if (cap.url) fetchedCaptionUrls.add(cap.url);
        files.push({ path: lessonDir + '/' + capFile, mime: 'text/vtt;charset=utf-8', text: cap.vtt });
        assets.push({ type: 'captions', file: capFile, status: 'archived' });
      }
    }
    for (let i = 0; i < captionStreams.length; i++) {
      const cap = captionStreams[i];
      if (fetchedCaptionUrls.has(cap.url)) continue;
      const capFile = captionStreams.length === 1 && wistiaResolved.captions.length === 0
        ? 'video.vtt'
        : 'video_track_' + (i + 1) + '.vtt';
      const capText = await tryFetchText(cap.url);
      if (capText) {
        files.push({ path: lessonDir + '/' + capFile, mime: 'text/vtt;charset=utf-8', text: capText });
        assets.push({ type: 'captions', file: capFile, status: 'archived' });
      } else {
        assets.push({ type: 'captions', file: capFile, externalUrl: cap.url, status: 'expected' });
      }
    }

    lesson.assets = assets;

    const saveRes = await Spec.sendRuntimeMessage({
      type: 'SAVE_COURSE_BATCH',
      manifest: manifest,
      files: files,
      directDownloads: directDownloads,
      linkEntries: linkEntries,
      streamsByLesson: { [mod.id + '/' + lesson.id]: pageStreams },
      singleLesson: true,
      writeToDisk: opts.writeToDisk !== false,
      autoSubmitForms: Boolean(opts.autoSubmitForms)
    });

    // If a native Thinkific `#explanation` is already visible on screen right now,
    // reset the capture signature and merge it immediately into the freshly saved quiz!
    if (saveRes && saveRes.ok && nativeQuizzesSaved > 0) {
      lastNativeQuizCaptureSig = '';
      setTimeout(() => {
        inspectNativeThinkificExplanation().catch(() => {});
      }, 200);
    }

    return {
      ok: Boolean(saveRes && saveRes.ok),
      courseId: manifest.id,
      courseTitle: manifest.title,
      moduleId: mod.id,
      lessonId: lesson.id,
      lessonTitle: lesson.title,
      filesSaved: files.length,
      pdfsSaved: pdfsCount,
      audiosSaved: audiosCount,
      imagesSaved: images.length,
      nativeQuizzesSaved: nativeQuizzesSaved,
      videosQueued: directDownloads.filter((d) => d.kind === 'video').length,
      gformsLinked: linkEntries.length,
      streamsFound: pageStreams.length,
      hasTranscript: Boolean(mediaSnapshot.transcript),
      mp4Url: mp4Stream ? mp4Stream.url : null,
      drmDetected: mediaSnapshot.drmDetected,
      quizFetch: saveRes && saveRes.quizFetch,
      diskPath: saveRes && saveRes.diskRoot,
      error: saveRes && saveRes.error
    };
  }

  /** Try Thinkific's same-origin content endpoints for a given syllabus lesson item. */
  async function fetchThinkificLessonApi(lessonMeta) {
    const type = String(lessonMeta.contentableType || '').toLowerCase();
    const srcUrl = String(lessonMeta.sourceUrl || '').toLowerCase();
    const cid = lessonMeta.contentableId || lessonMeta.contentId;
    const altId =
      lessonMeta.contentId && String(lessonMeta.contentId) !== String(cid)
        ? lessonMeta.contentId
        : null;
    const candidates = [];

    const pushFor = (prefix, id) => {
      if (id) candidates.push(prefix + id);
    };

    const isQuiz = type.includes('quiz') || type.includes('survey') || type.includes('exam') || srcUrl.includes('/quizzes/') || srcUrl.includes('/exams/');
    const isPdf = type.includes('pdf') || srcUrl.includes('/pdfs/');
    const isPresentation = type.includes('presentation') || srcUrl.includes('/presentations/');
    const isAudio = type.includes('audio') || srcUrl.includes('/audios/');
    const isDownload = type.includes('download') || srcUrl.includes('/downloads/');
    const isMultimedia = type.includes('multimedia') || srcUrl.includes('/multimedia/');
    const isVideo = type.includes('video') || srcUrl.includes('/videos/');
    const isAssignment = type.includes('assignment') || srcUrl.includes('/assignments/');
    const isText =
      type.includes('text') ||
      type.includes('html') ||
      srcUrl.includes('/texts/') ||
      srcUrl.includes('/html_items/');
    const isStructured =
      type.includes('structured') ||
      type.includes('custom') ||
      type.includes('blank') ||
      type.includes('block');
    const isLesson = type.includes('lesson') || srcUrl.includes('/lessons/');

    if (isQuiz) {
      pushFor('/api/course_player/v2/quizzes/', cid);
      pushFor('/api/course_player/v2/quizzes/', altId);
    }
    if (isAudio) {
      pushFor('/api/course_player/v2/audios/', cid);
      pushFor('/api/course_player/v2/audios/', altId);
      pushFor('/api/course_player/v2/audio/', cid);
      pushFor('/api/course_player/v2/audio/', altId);
      pushFor('/api/course_player/v2/audio_files/', cid);
      pushFor('/api/course_player/v2/audio_files/', altId);
    }
    if (isPresentation) {
      pushFor('/api/course_player/v2/presentations/', cid);
      pushFor('/api/course_player/v2/presentations/', altId);
    }
    if (isPdf) {
      pushFor('/api/course_player/v2/pdfs/', cid);
      pushFor('/api/course_player/v2/pdfs/', altId);
    }
    if (isDownload) {
      pushFor('/api/course_player/v2/downloads/', cid);
      pushFor('/api/course_player/v2/downloads/', altId);
    }
    if (isMultimedia) {
      pushFor('/api/course_player/v2/multimedia/', cid);
      pushFor('/api/course_player/v2/multimedia/', altId);
    }
    if (isVideo) {
      pushFor('/api/course_player/v2/videos/', cid);
      pushFor('/api/course_player/v2/videos/', altId);
    }
    if (isAssignment) {
      pushFor('/api/course_player/v2/assignments/', cid);
      pushFor('/api/course_player/v2/assignments/', altId);
    }
    if (isText) {
      pushFor('/api/course_player/v2/texts/', cid);
      pushFor('/api/course_player/v2/texts/', altId);
      pushFor('/api/course_player/v2/html_items/', cid);
      pushFor('/api/course_player/v2/html_items/', altId);
    }
    if (isLesson || isText || isStructured) {
      pushFor('/api/course_player/v2/lessons/', cid);
      pushFor('/api/course_player/v2/lessons/', altId);
      pushFor('/api/course_player/v2/structured_lessons/', cid);
      pushFor('/api/course_player/v2/structured_lessons/', altId);
      pushFor('/api/course_player/v2/custom_lessons/', cid);
      pushFor('/api/course_player/v2/custom_lessons/', altId);
    }
    if (lessonMeta.contentId) candidates.push('/api/course_player/v2/contents/' + lessonMeta.contentId);

    for (const endpoint of [...new Set(candidates)]) {
      try {
        const data = await fetchJsonSameOrigin(endpoint);
        if (data) {
          // If `/contents/<id>` returned a content envelope pointing to a polymorphic contentable,
          // follow it to the concrete resource endpoint for ALL Thinkific lesson types,
          // merging envelope-level attachments/fields with the resolved payload.
          const innerContent = data.content || data;
          const targetId = extractPolymorphicId(innerContent);
          if (endpoint.includes('/contents/') && innerContent && targetId) {
            const innerType = extractPolymorphicType(innerContent).toLowerCase();
            const followUps = [];
            if (innerType.includes('quiz') || innerType.includes('survey') || innerType.includes('exam')) {
              followUps.push('/api/course_player/v2/quizzes/' + targetId);
            } else if (innerType.includes('audio')) {
              followUps.push('/api/course_player/v2/audios/' + targetId);
              followUps.push('/api/course_player/v2/audio/' + targetId);
              followUps.push('/api/course_player/v2/audio_files/' + targetId);
            } else if (innerType.includes('presentation')) {
              followUps.push('/api/course_player/v2/presentations/' + targetId);
            } else if (innerType.includes('text') || innerType.includes('html')) {
              followUps.push('/api/course_player/v2/texts/' + targetId);
              followUps.push('/api/course_player/v2/html_items/' + targetId);
            } else if (innerType.includes('pdf')) {
              followUps.push('/api/course_player/v2/pdfs/' + targetId);
            } else if (innerType.includes('download')) {
              followUps.push('/api/course_player/v2/downloads/' + targetId);
            } else if (innerType.includes('multimedia')) {
              followUps.push('/api/course_player/v2/multimedia/' + targetId);
            } else if (innerType.includes('video')) {
              followUps.push('/api/course_player/v2/videos/' + targetId);
            } else if (innerType.includes('assignment')) {
              followUps.push('/api/course_player/v2/assignments/' + targetId);
            } else if (innerType.includes('structured') || innerType.includes('custom') || innerType.includes('blank') || innerType.includes('block')) {
              followUps.push('/api/course_player/v2/structured_lessons/' + targetId);
              followUps.push('/api/course_player/v2/custom_lessons/' + targetId);
              followUps.push('/api/course_player/v2/lessons/' + targetId);
            } else if (innerType.includes('lesson')) {
              followUps.push('/api/course_player/v2/lessons/' + targetId);
              followUps.push('/api/course_player/v2/structured_lessons/' + targetId);
              followUps.push('/api/course_player/v2/custom_lessons/' + targetId);
            }
            for (const followUrl of followUps) {
              const resolved = await fetchJsonSameOrigin(followUrl).catch(() => null);
              if (resolved && typeof resolved === 'object') {
                return Object.assign({}, data, resolved);
              }
            }
          }
          return data;
        }
      } catch (_) {
        // Try next candidate endpoint
      }
    }
    return null;
  }

  /**
   * Walk every lesson in the syllabus via Thinkific's same-origin Course Player API,
   * politely paced at 150ms per lesson, archiving notes, transcripts, captions,
   * native Thinkific quizzes, PDFs, stream URLs, and Google Form bridge links.
   */
  async function scanFullCourse(options) {
    const opts = options || {};
    batchScanCancelled = false;

    const syllabus = await scanSyllabus();
    const manifest = syllabus.manifest;
    const lessonsMeta = syllabus.internalLessons || [];

    const files = [];
    const directDownloads = [];
    const linkEntries = [];
    const streamsByLesson = {};
    let lessonsArchived = 0;
    let totalFilesSaved = 0;
    let totalVideosQueued = 0;
    let drmCount = 0;
    let transcriptsSaved = 0;
    let imagesSaved = 0;
    let pdfsSaved = 0;
    let audiosSaved = 0;
    let nativeQuizzesSaved = 0;
    let inlineBytesInBatch = 0;
    const MAX_SCAN_INLINE_FILE_BYTES = 1.5 * 1024 * 1024;
    const MAX_SCAN_CHECKPOINT_BYTES = 10 * 1024 * 1024;
    const CHECKPOINT_EVERY_LESSONS = 25;
    let archivedSinceCheckpoint = 0;
    let lastSaveRes = null;

    const flushBatch = async (isFinal) => {
      const videosInBatch = directDownloads.filter((d) => d.kind === 'video').length;
      const filesInBatch = files.length;
      if (!isFinal && filesInBatch === 0 && directDownloads.length === 0) {
        return null;
      }
      const res = await Spec.sendRuntimeMessage({
        type: 'SAVE_COURSE_BATCH',
        manifest: manifest,
        files: files,
        directDownloads: directDownloads,
        linkEntries: isFinal ? linkEntries : [],
        streamsByLesson: streamsByLesson,
        checkpointOnly: !isFinal,
        writeToDisk: opts.writeToDisk !== false,
        autoSubmitForms: isFinal ? Boolean(opts.autoSubmitForms) : false
      });
      if (res && res.ok) {
        lastSaveRes = res;
        totalFilesSaved += filesInBatch;
        totalVideosQueued += videosInBatch;
        files.length = 0;
        directDownloads.length = 0;
        inlineBytesInBatch = 0;
        archivedSinceCheckpoint = 0;
      } else if (isFinal && res) {
        lastSaveRes = res;
      }
      return res;
    };

    // 0. Persistent course-wide images (header logo, cover, banner) -> `<course>/assets/` (saved once!)
    await collectCourseLevelAssets(syllabus.courseImages, manifest, files, directDownloads);

    const notifyProgress = (current, total, title) => {
      Spec.sendRuntimeMessage({
        type: 'SCAN_PROGRESS',
        courseId: manifest.id,
        current: current,
        total: total,
        lessonTitle: title
      });
    };

    const total = lessonsMeta.length;
    const retryMetas = [];

    const archiveSingleMeta = async (meta, isRetryPass) => {
      const mod = manifest.modules.find((m) => m.id === meta.moduleId);
      const lesson = mod ? mod.lessons.find((l) => l.id === meta.lessonId) : null;
      if (!mod || !lesson) return;

      let apiPayload = null;
      if (meta.contentId || meta.contentableId) {
        apiPayload = await fetchThinkificLessonApi(meta);
        if (!apiPayload && !isRetryPass && !batchScanCancelled) {
          retryMetas.push(meta);
          return;
        }
      }

      const lessonDir = mod.id + '/' + lesson.id;
      const lessonObj =
        (apiPayload && (apiPayload.lesson || apiPayload.content || apiPayload.text || apiPayload.html_item || apiPayload.assignment || apiPayload.pdf || apiPayload.presentation || apiPayload.audio || apiPayload.download || apiPayload.multimedia || apiPayload.video || apiPayload.quiz || apiPayload)) ||
        {};
      const htmlBody =
        lessonObj.html_text ||
        lessonObj.html_content ||
        lessonObj.content_html ||
        lessonObj.content_text ||
        lessonObj.body_html ||
        lessonObj.description_html ||
        lessonObj.body ||
        lessonObj.description ||
        lessonObj.text ||
        (apiPayload && apiPayload.text && (apiPayload.text.html_text || apiPayload.text.html_content || apiPayload.text.body)) ||
        (apiPayload && apiPayload.content && (apiPayload.content.html_text || apiPayload.content.description)) ||
        extractNestedBlocksHtml(apiPayload) ||
        '';
      const externalSourceUrl = lessonObj.source_url || lessonObj.url || meta.contentUrl || '';
      const rawApiJson = apiPayload ? JSON.stringify(apiPayload) : '';

      const assets = [];
      // Scan the ENTIRE serialized API payload (not just htmlBody) so Google Form links
      // tucked into any Thinkific lesson/multimedia/description field are always caught!
      const gforms = extractGoogleFormsFromHtmlAndDom(
        htmlBody + ' ' + externalSourceUrl + ' ' + rawApiJson,
        null,
        meta.sourceUrl
      );
      const pdfs = extractPdfsFromHtmlAndDom(
        htmlBody + ' ' + externalSourceUrl + ' ' + rawApiJson,
        null,
        meta.sourceUrl,
        apiPayload
      );
      const images = extractImagesFromHtmlAndDom(htmlBody, null, meta.sourceUrl)
        .filter((img) => img && img.url && !TRACKER_PIXEL_RE.test(img.url));
      const mediaInfo = extractMediaFromApiPayload(apiPayload, meta.sourceUrl);
      let nonPdfStreams = mediaInfo.streams.filter((s) => s.kind !== 'pdf');
      const allWistiaIds = new Set(mediaInfo.wistiaIds);
      let lessonTranscript = '';

      // If an Audio/Multimedia lesson (or lesson with `contentUrl`) yielded zero audio/video from JSON,
      // inspect same-origin `/contents/<contentId>/play` HTML for embedded `<audio>` / Wistia players.
      const lowerMetaType = String(meta.contentableType || '').toLowerCase();
      const hasMediaSoFar =
        pdfs.some((p) => p && p.kind === 'audio') ||
        nonPdfStreams.some((s) => ['audio', 'mp4', 'hls', 'dash', 'wistia', 'embed'].includes(s.kind)) ||
        allWistiaIds.size > 0;
      if (!hasMediaSoFar && (lowerMetaType.includes('audio') || lowerMetaType.includes('multimedia') || meta.contentUrl)) {
        const playHtml = await fetchThinkificContentPlayHtml(meta.contentId, meta.contentUrl);
        if (playHtml) {
          const playPdfs = extractPdfsFromHtmlAndDom(playHtml, null, meta.sourceUrl, null);
          for (const item of playPdfs) {
            if (item && item.url && !pdfs.some((p) => p.url === item.url)) pdfs.push(item);
          }
          const playWistia = extractWistiaFromDocumentOrHtml(null, playHtml, meta.sourceUrl);
          playWistia.wistiaIds.forEach((id) => allWistiaIds.add(id));
          playWistia.streams.forEach((s) => nonPdfStreams.push(s));
          if (playWistia.transcript && playWistia.transcript.length > lessonTranscript.length) {
            lessonTranscript = playWistia.transcript;
          }
        }
      }
      const rawTranscriptField =
        lessonObj.transcript ||
        lessonObj.transcript_text ||
        lessonObj.transcript_html ||
        (apiPayload && apiPayload.audio && (apiPayload.audio.transcript || apiPayload.audio.transcript_text || apiPayload.audio.transcript_html)) ||
        '';
      if (rawTranscriptField && typeof rawTranscriptField === 'string') {
        lessonTranscript = /<[a-z][\s\S]*>/i.test(rawTranscriptField)
          ? Md.htmlToMarkdown(rawTranscriptField, { baseUrl: meta.sourceUrl })
          : rawTranscriptField.trim();
      }

      // Fetch Thinkific's same-origin `/play/` iframe HTML for video lessons to grab Wistia ID + transcript
      const candidateVideoIds = mediaInfo.videoIds.slice();
      if (candidateVideoIds.length === 0 && String(meta.contentableType || '').toLowerCase().includes('video') && meta.contentableId) {
        candidateVideoIds.push(String(meta.contentableId));
      }
      for (const vid of candidateVideoIds) {
        const playWistia = await fetchThinkificPlayPageWistia(meta.contentId, vid, meta.sourceUrl);
        if (playWistia) {
          playWistia.wistiaIds.forEach((id) => allWistiaIds.add(id));
          playWistia.streams.forEach((s) => nonPdfStreams.push(s));
          if (playWistia.transcript && playWistia.transcript.length > lessonTranscript.length) {
            lessonTranscript = playWistia.transcript;
          }
        }
      }

      const wistiaResolved = await resolveWistiaStreamsViaBackground(Array.from(allWistiaIds));
      if (wistiaResolved.streams.length > 0) {
        nonPdfStreams = nonPdfStreams.concat(wistiaResolved.streams);
      }

      if (nonPdfStreams.length > 0) {
        streamsByLesson[mod.id + '/' + lesson.id] = nonPdfStreams;
      }

      const urlMap = {};
      const imageMap = {};
      const quizMdList = [];
      const mdResources = [];
      const seenAssetUrls = new Set();

      // 1. Download & map lesson images into `<lessonDir>/assets/img_01.<ext>`
      for (let imgIdx = 0; imgIdx < images.length; imgIdx++) {
        const img = images[imgIdx];
        let fetched = null;
        if (!img.url.startsWith('data:') && inlineBytesInBatch < MAX_SCAN_CHECKPOINT_BYTES) {
          fetched = await tryFetchBinaryAsBase64(img.url, { maxBytes: MAX_SCAN_INLINE_FILE_BYTES });
        }
        const ext = guessImageExtension(img.url, fetched ? fetched.mime : '');
        const imgRel = 'assets/img_' + Spec.padIndex(imgIdx + 1, 2) + ext;
        imageMap[img.url] = './' + imgRel;
        imagesSaved++;

        if (fetched && fetched.base64 && !fetched.isHtml) {
          inlineBytesInBatch += fetched.size || 0;
          files.push({ path: lessonDir + '/' + imgRel, mime: fetched.mime || 'image/png', base64: fetched.base64 });
          assets.push({ type: 'image', file: imgRel, status: 'archived' });
        } else if (!img.url.startsWith('data:')) {
          directDownloads.push({ url: img.url, path: lessonDir + '/' + imgRel, kind: 'image' });
          assets.push({ type: 'image', file: imgRel, externalUrl: img.url, status: 'archived' });
        }
      }

      // 2. Download & map PDFs and audio files into `<lessonDir>/assets/<name>.<ext>`
      for (let pIdx = 0; pIdx < pdfs.length; pIdx++) {
        const pdf = pdfs[pIdx];
        seenAssetUrls.add(pdf.url);
        let isAudio = pdf.kind === 'audio' || Boolean(inferAudioExtFromHints(pdf.url, pdf.label, '', ''));
        let fetched = null;
        if (isAudio || opts.bundlePdfs !== false) {
          const remainingBudget = Math.max(0, MAX_SCAN_CHECKPOINT_BYTES - inlineBytesInBatch);
          const cap = remainingBudget > 0 ? Math.min(MAX_SCAN_INLINE_FILE_BYTES, remainingBudget) : 0;
          fetched = await tryFetchBinaryAsBase64(pdf.url, { maxBytes: cap });
        }
        const hintedExt = inferAudioExtFromHints(
          pdf.url,
          pdf.label,
          fetched ? fetched.contentDisposition : '',
          fetched ? fetched.mime : ''
        );
        if (fetched && /^audio\//i.test(fetched.mime || '')) isAudio = true;
        else if (hintedExt) isAudio = true;

        const assetExt = isAudio ? (hintedExt || (pdf.ext && pdf.kind === 'audio' ? String(pdf.ext).toLowerCase() : 'mp3')) : 'pdf';
        const assetType = isAudio ? 'audio' : 'pdf';
        if (isAudio) audiosSaved++;
        else pdfsSaved++;
        const defaultMime = isAudio
          ? (assetExt === 'mp3' ? 'audio/mpeg' : assetExt === 'm4a' ? 'audio/mp4' : 'audio/' + assetExt)
          : 'application/pdf';
        const cleanStem = String(pdf.label || '').replace(/\.(pdf|mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i, '');
        const pdfBase = Spec.safeFileSegment(cleanStem, (isAudio ? 'audio_' : 'document_') + Spec.padIndex(pIdx + 1, 2));
        const pdfRel = 'assets/' + pdfBase + '.' + assetExt;
        urlMap[pdf.url] = './' + pdfRel;
        mdResources.push({ label: pdf.label, file: './' + pdfRel, url: pdf.url });

        if (fetched && fetched.base64 && !fetched.isHtml) {
          inlineBytesInBatch += fetched.size || 0;
          files.push({ path: lessonDir + '/' + pdfRel, mime: fetched.mime || defaultMime, base64: fetched.base64 });
          assets.push({ type: assetType, file: pdfRel, externalUrl: pdf.url, status: 'archived' });
        } else {
          directDownloads.push({ url: pdf.url, path: lessonDir + '/' + pdfRel, kind: assetType });
          assets.push({ type: assetType, file: pdfRel, externalUrl: pdf.url, status: 'archived' });
        }
      }

      // 2B. Archive any non-DRM `kind === 'audio'` streams (e.g. Wistia audio-only embeds) not yet mapped
      let extraAudioIdx = pdfs.length;
      for (const s of nonPdfStreams) {
        if (!s || s.kind !== 'audio' || s.drmProtected || !s.url || seenAssetUrls.has(s.url) || urlMap[s.url]) continue;
        seenAssetUrls.add(s.url);
        extraAudioIdx++;
        const audioExt = (s.ext && String(s.ext).toLowerCase()) || inferAudioExtFromHints(s.url, s.label, '', '') || 'mp3';
        const cleanStem = String(s.label || '').replace(/\.(mp3|m4a|wav|ogg|oga|flac|aac|opus|weba)$/i, '');
        const audioBase = Spec.safeFileSegment(cleanStem, 'audio_' + Spec.padIndex(extraAudioIdx, 2));
        const audioRel = 'assets/' + audioBase + '.' + audioExt;
        urlMap[s.url] = './' + audioRel;
        mdResources.push({ label: s.label || ('Audio ' + extraAudioIdx), file: './' + audioRel, url: s.url });
        const remainingBudget = Math.max(0, MAX_SCAN_CHECKPOINT_BYTES - inlineBytesInBatch);
        const cap = remainingBudget > 0 ? Math.min(MAX_SCAN_INLINE_FILE_BYTES, remainingBudget) : 0;
        const fetched = cap > 0 ? await tryFetchBinaryAsBase64(s.url, { maxBytes: cap }) : null;
        const defaultMime = audioExt === 'mp3' ? 'audio/mpeg' : audioExt === 'm4a' ? 'audio/mp4' : 'audio/' + audioExt;
        if (fetched && fetched.base64 && !fetched.isHtml) {
          inlineBytesInBatch += fetched.size || 0;
          files.push({ path: lessonDir + '/' + audioRel, mime: fetched.mime || defaultMime, base64: fetched.base64 });
        } else {
          directDownloads.push({ url: s.url, path: lessonDir + '/' + audioRel, kind: 'audio' });
        }
        assets.push({ type: 'audio', file: audioRel, externalUrl: s.url, status: 'archived' });
        audiosSaved++;
      }

      // 3. Map & register bridged Google Forms into nested `<lessonDir>/quiz_01/quiz.{json,html}`
      gforms.forEach((gf, gIdx) => {
        const quizFolder = 'quiz_' + Spec.padIndex(gIdx + 1, 2);
        const qFile = quizFolder + '/quiz.json';
        const qHtmlFile = quizFolder + '/quiz.html';
        urlMap[gf.url] = './' + qHtmlFile;
        quizMdList.push({
          label: gf.label || (lesson.title + ' — Quiz'),
          htmlFile: './' + qHtmlFile,
          jsonFile: './' + qFile
        });
        assets.push({
          type: 'quiz',
          file: qFile,
          htmlFile: qHtmlFile,
          sourcePlatform: 'google-forms',
          externalUrl: gf.url,
          status: 'pending'
        });
        linkEntries.push({
          formId: gf.formId,
          courseId: manifest.id,
          courseTitle: manifest.title,
          moduleId: mod.id,
          moduleTitle: mod.title,
          lessonId: lesson.id,
          lessonTitle: lesson.title,
          quizFile: qFile,
          externalUrl: gf.url,
          linkLabel: gf.label || '',
          isFeedback: Spec.isFeedbackOrSurveyText(gf.label || ''),
          status: 'pending'
        });
      });

      // 4. Native Thinkific Quiz (`<lessonDir>/quiz_01/quiz.{json,html}`)
      //    Includes decoded answer keys (`choice.credited`) & full explanations (`q.text_explanation`)
      //    read-only from Thinkific's API — zero quiz submissions and zero impact on course scores!
      if (
        apiPayload &&
        (String(meta.contentableType || '').toLowerCase().includes('quiz') ||
          String(meta.contentableType || '').toLowerCase().includes('survey') ||
          String(meta.contentableType || '').toLowerCase().includes('exam') ||
          Array.isArray(apiPayload.questions))
      ) {
        const quizPayload = parseThinkificQuizPayload(apiPayload, {
          title: lesson.title,
          courseId: manifest.id,
          lessonId: mod.id + '/' + lesson.id,
          sourceUrl: meta.sourceUrl
        });
        if (quizPayload && quizPayload.questions.length > 0) {
          const qFolder = gforms.length === 0 ? 'quiz_01' : 'quiz_native';
          const qFile = qFolder + '/quiz.json';
          const qHtmlFile = qFolder + '/quiz.html';
          files.push({
            path: lessonDir + '/' + qFile,
            mime: 'application/json;charset=utf-8',
            text: JSON.stringify(quizPayload, null, 2)
          });
          quizMdList.push({ label: lesson.title + ' — Quiz', htmlFile: './' + qHtmlFile, jsonFile: './' + qFile });
          assets.push({ type: 'quiz', file: qFile, htmlFile: qHtmlFile, sourcePlatform: 'thinkific', status: 'archived' });
          nativeQuizzesSaved++;
        }
      }

      // 5. Markdown notes (`<lessonDir>/lesson.md`) + transcript
      const bodyMd = htmlBody
        ? Md.htmlToMarkdown(htmlBody, { baseUrl: meta.sourceUrl, linkMap: urlMap, imageMap: imageMap })
        : '';
      if (lessonTranscript) transcriptsSaved++;
      if (bodyMd || lessonTranscript || pdfs.length > 0 || nonPdfStreams.length > 0 || gforms.length > 0 || quizMdList.length > 0 || assets.some((a) => a.type === 'audio')) {
        const mdDoc = Md.buildLessonMarkdown({
          title: lesson.title,
          courseTitle: manifest.title,
          moduleTitle: mod.title,
          sourceUrl: meta.sourceUrl,
          bodyMarkdown: bodyMd,
          urlMap: urlMap,
          imageMap: imageMap,
          quizzes: quizMdList,
          transcript: lessonTranscript,
          resources: mdResources,
          streams: nonPdfStreams
        });
        files.push({ path: lessonDir + '/lesson.md', mime: 'text/markdown;charset=utf-8', text: mdDoc });
        assets.push({ type: 'notes', file: 'lesson.md', status: 'archived' });
      }

      // 6. Video (`<lessonDir>/video.mp4`) — ALWAYS try downloading if a playable MP4 exists;
      //    only mark `drm-protected` when no playable MP4 exists AND real DRM markers are present.
      const videoStreams = nonPdfStreams.filter((s) => ['mp4', 'hls', 'dash', 'wistia', 'embed'].includes(s.kind));
      const mp4Stream = videoStreams.find((s) => s.kind === 'mp4');
      const wistiaStream = videoStreams.find((s) => s.wistiaId);
      const isVideoLesson = String(meta.contentableType || '').toLowerCase().includes('video');
      if (videoStreams.length > 0 || isVideoLesson) {
        const willDownloadMp4 = Boolean(mp4Stream) && opts.downloadVideos !== false;
        const isDrm = !mp4Stream && (mediaInfo.drmProtected || videoStreams.some((s) => s.drmProtected));
        if (isDrm) drmCount++;
        if (willDownloadMp4) {
          directDownloads.push({
            url: mp4Stream.url,
            wistiaId: mp4Stream.wistiaId || (wistiaStream && wistiaStream.wistiaId) || '',
            path: lessonDir + '/video.mp4',
            kind: 'video'
          });
        }
        assets.push({
          type: 'video',
          file: 'video.mp4',
          status: isDrm ? 'drm-protected' : (willDownloadMp4 ? 'archived' : 'expected'),
          streams: videoStreams.map((s) => ({
            kind: s.kind,
            url: s.url,
            wistiaId: s.wistiaId,
            drmProtected: mp4Stream ? false : Boolean(s.drmProtected)
          }))
        });
      }

      // 7. Captions (`<lessonDir>/video.vtt`)
      const fetchedCapUrls = new Set();
      for (let cIdx = 0; cIdx < wistiaResolved.captions.length; cIdx++) {
        const cap = wistiaResolved.captions[cIdx];
        const capFile = wistiaResolved.captions.length === 1
          ? 'video.vtt'
          : 'video_' + (cap.lang || (cIdx + 1)) + '.vtt';
        if (cap.vtt) {
          if (cap.url) fetchedCapUrls.add(cap.url);
          files.push({ path: lessonDir + '/' + capFile, mime: 'text/vtt;charset=utf-8', text: cap.vtt });
          assets.push({ type: 'captions', file: capFile, status: 'archived' });
        }
      }
      const capStreams = nonPdfStreams.filter((s) => s.kind === 'captions');
      for (let cIdx = 0; cIdx < capStreams.length; cIdx++) {
        const cap = capStreams[cIdx];
        if (fetchedCapUrls.has(cap.url)) continue;
        const capFile = capStreams.length === 1 && wistiaResolved.captions.length === 0
          ? 'video.vtt'
          : 'video_track_' + (cIdx + 1) + '.vtt';
        const capText = await tryFetchText(cap.url);
        if (capText) {
          files.push({ path: lessonDir + '/' + capFile, mime: 'text/vtt;charset=utf-8', text: capText });
          assets.push({ type: 'captions', file: capFile, status: 'archived' });
        } else {
          assets.push({ type: 'captions', file: capFile, externalUrl: cap.url, status: 'expected' });
        }
      }

      if (assets.length > 0) {
        lesson.assets = assets;
        lessonsArchived++;
        archivedSinceCheckpoint++;
      }

      if (archivedSinceCheckpoint >= CHECKPOINT_EVERY_LESSONS || inlineBytesInBatch >= MAX_SCAN_CHECKPOINT_BYTES) {
        await flushBatch(false);
      }
    };

    for (let i = 0; i < total; i++) {
      if (batchScanCancelled) break;
      const meta = lessonsMeta[i];
      notifyProgress(i + 1, total, meta.lessonTitle);
      await archiveSingleMeta(meta, false);
      if (i + 1 < total && !batchScanCancelled) await sleepInterruptible(150);
    }

    // Second-chance retry pass for lessons that hit transient API errors/429s on pass 1
    if (!batchScanCancelled && retryMetas.length > 0) {
      await sleepInterruptible(2000);
      for (let rIdx = 0; rIdx < retryMetas.length; rIdx++) {
        if (batchScanCancelled) break;
        const meta = retryMetas[rIdx];
        notifyProgress(total, total, 'Retrying: ' + meta.lessonTitle);
        await archiveSingleMeta(meta, true);
        if (rIdx + 1 < retryMetas.length && !batchScanCancelled) await sleepInterruptible(400);
      }
    }

    const saveRes = (await flushBatch(true)) || lastSaveRes;

    return {
      ok: Boolean(saveRes && saveRes.ok),
      courseId: manifest.id,
      courseTitle: manifest.title,
      modulesCount: manifest.modules.length,
      lessonsTotal: total,
      lessonsArchived: lessonsArchived,
      filesSaved: totalFilesSaved,
      pdfsSaved: pdfsSaved,
      audiosSaved: audiosSaved,
      imagesSaved: imagesSaved,
      videosQueued: totalVideosQueued,
      transcriptsSaved: transcriptsSaved,
      nativeQuizzesSaved: nativeQuizzesSaved,
      gformsLinked: linkEntries.length,
      drmCount: drmCount,
      diskPath: saveRes && saveRes.diskRoot,
      cancelled: batchScanCancelled,
      error: saveRes && saveRes.error
    };
  }

  // ===========================================================================
  // 7. Active Lesson Context Tracker (SPA Navigation & Link-Click Attribution)
  // ===========================================================================
  //
  // Thinkific is a Single-Page App (SPA) and adds `rel="noopener noreferrer"` to
  // external quiz links, which strips `document.referrer` on the Google Forms tab.
  // To tie any opened form to the EXACT lesson the learner just came from (never
  // guessing by form title!), we keep background.js updated with this tab's live
  // `{ courseId, moduleId, lessonId, lessonUrl }` as the learner moves through lessons.

  let cachedSyllabusManifest = null;
  let lastReportedLessonUrl = '';

  async function reportActiveLessonContext(forceRefresh) {
    const currentUrl = window.location.href;
    if (!forceRefresh && currentUrl === lastReportedLessonUrl) return;

    try {
      if (!cachedSyllabusManifest) {
        const syl = await scanSyllabus();
        if (syl && syl.manifest) cachedSyllabusManifest = syl.manifest;
      }
      if (!cachedSyllabusManifest) return;

      const matched = locateLessonInManifest(cachedSyllabusManifest, currentUrl);
      if (!matched || !matched.module || !matched.lesson) return;

      lastReportedLessonUrl = currentUrl;
      await Spec.sendRuntimeMessage({
        type: 'REGISTER_TAB_LESSON',
        lessonContext: {
          courseId: cachedSyllabusManifest.id,
          courseTitle: cachedSyllabusManifest.title,
          moduleId: matched.module.id,
          moduleTitle: matched.module.title,
          lessonId: matched.lesson.id,
          lessonTitle: matched.lesson.title,
          lessonUrl: currentUrl
        }
      });
    } catch (_) {
      // Non-fatal: manual archive still works
    }
  }

  function startActiveLessonTracker() {
    reportActiveLessonContext(true);

    // Update immediately when the learner clicks any link (e.g., opening a quiz in a new tab)
    document.addEventListener('click', (e) => {
      const link = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (link) {
        reportActiveLessonContext(true);
      } else {
        setTimeout(() => reportActiveLessonContext(false), 350);
      }
    }, true);

    window.addEventListener('popstate', () => {
      setTimeout(() => reportActiveLessonContext(false), 250);
    });

    // Lightweight SPA URL watcher (catches Thinkific router pushState transitions)
    setInterval(() => {
      if (window.location.href !== lastReportedLessonUrl) {
        reportActiveLessonContext(false);
      }
    }, 1000);
  }

  // ===========================================================================
  // 7B. Passive Native Thinkific Quiz Answer & Explanation Capturer
  // ===========================================================================
  //
  // Thinkific's GET `/api/course_player/v2/quizzes/<id>` intentionally omits
  // `correct` flags and explanations until you answer a question. Watching
  // `p#explanation` (plus remembering whichever choice you clicked right before
  // hitting Confirm) lets us merge revealed answer keys & teacher explanations
  // directly into `quiz_01/quiz.{json,html}` as you naturally take the quiz!

  let lastNativeQuizCaptureSig = '';
  let nativeQuizMergeInFlight = false;
  // Session memory of answers revealed before clicking "Download Current Lesson"
  const sessionCapturedNativeAnswers = new Map();
  // Click-tracked selections per question ID so we still know what the learner
  // picked even if Thinkific uses custom CSS-Module classes after Confirm.
  const lastSelectedByQuestionKey = new Map();

  function cleanThinkificChoiceLabel(raw) {
    return String(raw || '')
      .replace(/\b(correct|incorrect|your answer|selected)\b/gi, '')
      .replace(/^\s*[A-F]\s*(?:[.)]|\n+)\s*/i, '')
      .replace(/\s+/g, ' ')
      .trim();
  }

  /**
   * Read the clean choice label from a Thinkific choice row, preferring
   * `.course-player__interactive-checkbox__choice-text` so the A/B/C/D badge
   * is cleanly excluded before normalizing.
   */
  function readChoiceItemText(item) {
    if (!item) return '';
    const textSpan = item.querySelector && item.querySelector(
      '.course-player__interactive-checkbox__choice-text, [class*="choice-text"]'
    );
    if (textSpan) {
      return cleanThinkificChoiceLabel(textSpan.innerText || textSpan.textContent || '');
    }
    return cleanThinkificChoiceLabel(item.innerText || item.textContent || '');
  }

  /** Resolve the linked `<input>` for a choice element (supports both nested inputs and sibling `label[for="..."]`). */
  function findLinkedChoiceInput(el) {
    if (!el) return null;
    if (el.matches && el.matches('input[type="radio"], input[type="checkbox"]')) return el;
    const nested = el.querySelector ? el.querySelector('input[type="radio"], input[type="checkbox"]') : null;
    if (nested) return nested;
    const labelEl = el.tagName === 'LABEL' ? el : (el.querySelector ? el.querySelector('label[for]') : null);
    const forId = labelEl ? labelEl.getAttribute('for') : '';
    if (forId) {
      const byId = document.getElementById(forId);
      if (byId && (byId.type === 'radio' || byId.type === 'checkbox')) return byId;
    }
    return null;
  }

  /** Read human choice text for a checked `<input>` even when `<label for="...">` is a sibling! */
  function readTextForChoiceInput(inp) {
    if (!inp) return '';
    if (inp.id) {
      const linkedLabel = document.querySelector('label[for="' + CSS.escape(inp.id) + '"]');
      if (linkedLabel) {
        const t = cleanThinkificChoiceLabel(linkedLabel.innerText || linkedLabel.textContent || '');
        if (t) return t;
      }
    }
    const holder = inp.closest('label, li, [class*="choice"]') || inp.parentElement;
    return cleanThinkificChoiceLabel(holder ? (holder.innerText || holder.textContent || '') : '');
  }

  /** Find the ordered list of individual choice containers inside `.course-player__quiz__choices`. */
  function getThinkificChoiceItems(choicesRoot) {
    if (!choicesRoot) return [];
    const candidates = Array.from(
      choicesRoot.querySelectorAll('li, label, [role="radio"], [role="checkbox"], [class*="quiz__choice"], [class*="_choice_"], [class*="__choice"]')
    ).filter((el) => {
      if (el === choicesRoot) return false;
      // Skip wrapper containers that enclose multiple choice rows
      const nestedChoices = el.querySelectorAll('input[type="radio"], input[type="checkbox"]');
      return nestedChoices.length <= 1 && (el.innerText || el.textContent || '').trim().length > 0;
    });
    if (candidates.length > 0) {
      // Keep top-most non-nested items (avoid returning both <li> and its child <label>)
      return candidates.filter((el) => !candidates.some((other) => other !== el && other.contains(el)));
    }
    return Array.from(choicesRoot.children).filter((el) => (el.innerText || el.textContent || '').trim().length > 0);
  }

  /** Show a subtle, auto-fading confirmation pill on the quiz page when an answer is saved. */
  function showNativeQuizToast(text) {
    try {
      let el = document.getElementById('anamnesis-native-quiz-toast');
      if (!el) {
        el = document.createElement('div');
        el.id = 'anamnesis-native-quiz-toast';
        el.style.cssText =
          'position:fixed;right:18px;bottom:18px;z-index:2147483647;' +
          'background:#1a1b26;color:#e5e7eb;border:1px solid #6366f1;' +
          'border-radius:10px;padding:9px 14px;font:500 13px/1.3 system-ui,-apple-system,sans-serif;' +
          'box-shadow:0 8px 24px rgba(0,0,0,0.35);transition:opacity 0.25s ease;pointer-events:none;';
        document.body.appendChild(el);
      }
      el.textContent = text;
      el.style.opacity = '1';
      clearTimeout(el.__hideTimer);
      el.__hideTimer = setTimeout(() => {
        el.style.opacity = '0';
      }, 3200);
    } catch (_) {}
  }

  /** Remember whichever choice(s) the learner clicks inside a Thinkific quiz question. */
  function snapshotSelectedThinkificChoices(targetEl) {
    const choicesRoot = targetEl && targetEl.closest ? targetEl.closest('[class*="quiz__choices"]') : null;
    if (!choicesRoot) return;
    const quizRoot = choicesRoot.closest('[class*="quiz-inner"], .course-player__quiz, main') || document;
    const qEl = quizRoot.querySelector('div[id^="question-"], [class*="quiz__question"]');
    const qId = qEl && qEl.id ? qEl.id.replace(/^question-/i, '').trim() : '';
    const qTxt = qEl ? (qEl.innerText || qEl.textContent || '').replace(/\s+/g, ' ').trim() : '';
    const qKey = qId || qTxt;
    if (!qKey) return;

    const items = getThinkificChoiceItems(choicesRoot);
    const labels = [];
    const indices = [];

    // 1. Direct scan of checked `<input>` elements (handles sibling `<input>` + `<label for="...">`!)
    const allInputs = Array.from(choicesRoot.querySelectorAll('input[type="radio"], input[type="checkbox"]'));
    allInputs.forEach((inp, idx) => {
      if (inp.checked) {
        const txt = readTextForChoiceInput(inp);
        if (txt && !labels.includes(txt)) labels.push(txt);
        if (!indices.includes(idx)) indices.push(idx);
      }
    });

    // 2. Read checked items via linked input or ARIA/selected classes
    if (labels.length === 0) {
      items.forEach((item, idx) => {
        const inp = findLinkedChoiceInput(item);
        const isChecked = Boolean(
          (inp && inp.checked) ||
          item.getAttribute('aria-checked') === 'true' ||
          item.getAttribute('aria-pressed') === 'true' ||
          /--selected(?:[^a-z]|$)/i.test(String(item.className || ''))
        );
        if (isChecked) {
          const txt = cleanThinkificChoiceLabel(item.innerText || item.textContent || '');
          if (txt && !labels.includes(txt)) labels.push(txt);
          if (!indices.includes(idx)) indices.push(idx);
        }
      });
    }

    // 3. Fallback: the exact choice row the user just clicked
    if (labels.length === 0 && targetEl) {
      const clickedIdx = items.findIndex((item) => item === targetEl || item.contains(targetEl));
      if (clickedIdx >= 0) {
        const txt = cleanThinkificChoiceLabel(items[clickedIdx].innerText || items[clickedIdx].textContent || '');
        if (txt) labels.push(txt);
        indices.push(clickedIdx);
      }
    }

    if (labels.length > 0 || indices.length > 0) {
      lastSelectedByQuestionKey.set(qKey, { labels: labels, indices: indices });
    }
  }

  async function inspectNativeThinkificExplanation() {
    if (nativeQuizMergeInFlight) return;
    const explanationEl = document.querySelector('p#explanation, [class*="quiz__explanation"]');
    if (!explanationEl) return;

    const quizRoot = explanationEl.closest('[class*="quiz-inner"], .course-player__quiz, main') || document;
    const qEl = quizRoot.querySelector('div[id^="question-"], [class*="quiz__question"]');
    const questionId = qEl && qEl.id ? qEl.id.replace(/^question-/i, '').trim() : '';
    const questionText = qEl ? (qEl.innerText || qEl.textContent || '').replace(/\s+/g, ' ').trim() : '';
    if (!questionText && !questionId) return;

    const expTextEl = explanationEl.querySelector('[class*="quiz__explanation-text"]') || explanationEl;
    const explanation = Md.elementToMarkdown
      ? Md.elementToMarkdown(expTextEl, { baseUrl: window.location.href })
      : (expTextEl.innerText || '').trim();

    const resultEl = explanationEl.querySelector('[class*="quiz__result"]');
    const resultClasses = resultEl ? String(resultEl.className || '') : '';
    const resultText = resultEl ? (resultEl.innerText || '').trim() : '';
    // Note: Thinkific CSS Modules appends a hash like `_quiz__result--correct_1ut282`.
    // Because `_` is a regex word character, avoid `\b` after `correct`!
    const answeredCorrectly =
      /--correct(?:[^a-z]|$)/i.test(resultClasses) ||
      /^(correct|richtig|right|✓)/i.test(resultText);

    // Collect revealed correct choices:
    //   1) Any choice explicitly styled `--correct` / `is-correct` / `data-correct="true"`
    //   2) If the learner got it right (`answeredCorrectly`), direct checked `<input>`s
    //      (handling sibling `<input id>` + `<label for>`) and selected choice rows
    //   3) Click-tracked selection recorded right before the learner clicked Confirm
    const choicesRoot = quizRoot.querySelector('[class*="quiz__choices"]');
    const items = getThinkificChoiceItems(choicesRoot);
    const correctAnswers = [];
    const correctIndices = [];

    if (choicesRoot) {
      items.forEach((item, idx) => {
        const cls = String(item.className || '');
        const hasExplicitCorrect =
          /--correct(?:[^a-z]|$)/i.test(cls) ||
          /is-correct/i.test(cls) ||
          item.getAttribute('data-correct') === 'true' ||
          Boolean(item.querySelector('[class*="--correct"], [class*="is-correct"], [data-correct="true"]'));
        if (hasExplicitCorrect) {
          const txt = readChoiceItemText(item);
          if (txt && !correctAnswers.includes(txt)) correctAnswers.push(txt);
          if (!correctIndices.includes(idx)) correctIndices.push(idx);
        }
      });

      if (correctAnswers.length === 0 && answeredCorrectly) {
        const allInputs = Array.from(choicesRoot.querySelectorAll('input[type="radio"], input[type="checkbox"]'));
        allInputs.forEach((inp, idx) => {
          if (inp.checked) {
            const txt = readTextForChoiceInput(inp);
            if (txt && !correctAnswers.includes(txt)) correctAnswers.push(txt);
            if (!correctIndices.includes(idx)) correctIndices.push(idx);
          }
        });
      }

      if (correctAnswers.length === 0 && answeredCorrectly) {
        items.forEach((item, idx) => {
          const inp = findLinkedChoiceInput(item);
          const isSelected = Boolean(
            (inp && inp.checked) ||
            item.getAttribute('aria-checked') === 'true' ||
            item.getAttribute('aria-pressed') === 'true' ||
            /--selected(?:[^a-z]|$)/i.test(String(item.className || '')) ||
            item.querySelector('input:checked, [aria-checked="true"], [class*="--selected"]')
          );
          if (isSelected) {
            const txt = readChoiceItemText(item);
            if (txt && !correctAnswers.includes(txt)) correctAnswers.push(txt);
            if (!correctIndices.includes(idx)) correctIndices.push(idx);
          }
        });
      }

      // 3) Fallback to whatever choice(s) the user clicked right before hitting Confirm
      if (correctAnswers.length === 0 && answeredCorrectly) {
        const tracked =
          (questionId && lastSelectedByQuestionKey.get(questionId)) ||
          lastSelectedByQuestionKey.get(questionText) ||
          null;
        if (tracked) {
          (tracked.labels || []).forEach((t) => {
            if (t && !correctAnswers.includes(t)) correctAnswers.push(t);
          });
          (tracked.indices || []).forEach((i) => {
            if (!correctIndices.includes(i)) correctIndices.push(i);
          });
        }
      }
    }

    if (correctAnswers.length === 0 && !explanation) return;

    // Cache in session memory so answering BEFORE clicking "Download Current Lesson" still works!
    const cacheObj = { correctAnswers: correctAnswers.slice(), explanation: explanation };
    if (questionId) sessionCapturedNativeAnswers.set('id:' + questionId, cacheObj);
    if (questionText) {
      sessionCapturedNativeAnswers.set(
        'txt:' + questionText.toLowerCase().replace(/[^a-z0-9]+/g, ' ').trim(),
        cacheObj
      );
    }

    const sig = (questionId || questionText) + '||' + correctAnswers.join('|') + '||' + explanation.slice(0, 60);
    if (sig === lastNativeQuizCaptureSig) return;

    if (!cachedSyllabusManifest) {
      try {
        const syllabus = await scanSyllabus();
        if (syllabus && syllabus.manifest) cachedSyllabusManifest = syllabus.manifest;
      } catch (_) {}
    }
    const courseInfo = detectThinkific();
    const courseId = (cachedSyllabusManifest && cachedSyllabusManifest.id) || courseInfo.courseSlug || '';
    if (!courseId) return;
    const matched = cachedSyllabusManifest ? locateLessonInManifest(cachedSyllabusManifest, window.location.href) : null;

    nativeQuizMergeInFlight = true;
    let mergeRes = null;
    try {
      mergeRes = await Spec.sendRuntimeMessage({
        type: 'MERGE_NATIVE_QUIZ_ANSWER',
        courseId: courseId,
        moduleId: matched && matched.module ? matched.module.id : '',
        lessonId: matched && matched.lesson ? matched.lesson.id : '',
        quizFile: 'quiz_01/quiz.json',
        questionId: questionId,
        questionText: questionText,
        correctAnswers: correctAnswers,
        correctIndices: correctIndices,
        explanation: explanation
      }).catch((err) => ({ ok: false, error: err ? err.message : String(err) }));
    } finally {
      nativeQuizMergeInFlight = false;
    }

    try {
      console.info('[Anamnesis Native Quiz]', {
        questionId: questionId,
        answeredCorrectly: answeredCorrectly,
        correctAnswers: correctAnswers,
        correctIndices: correctIndices,
        explanationLen: explanation.length,
        mergeRes: mergeRes
      });
    } catch (_) {}

    // Only remember `sig` once the merge actually succeeded so we automatically retry
    // after the user clicks "Download Current Lesson"!
    if (mergeRes && mergeRes.ok) {
      lastNativeQuizCaptureSig = sig;
      if (mergeRes.changed) {
        const label = mergeRes.capturedAnswer
          ? 'Anamnesis: Saved answer & explanation (' + mergeRes.knownAnswers + '/' + mergeRes.totalGradable + ')'
          : 'Anamnesis: Saved explanation (' + mergeRes.knownAnswers + '/' + mergeRes.totalGradable + ' answers)';
        showNativeQuizToast(label);
      }
    }
  }

  function startNativeQuizAnswerObserver() {
    let debounceTimer = null;
    const schedule = () => {
      if (!/\/(?:quizzes|surveys)\//i.test(window.location.pathname || '')) return;
      clearTimeout(debounceTimer);
      debounceTimer = setTimeout(() => {
        inspectNativeThinkificExplanation().catch(() => {});
      }, 250);
    };

    // Track clicks/changes inside `.course-player__quiz__choices` before the learner hits Confirm
    document.addEventListener('click', (e) => {
      if (!/\/(?:quizzes|surveys)\//i.test(window.location.pathname || '')) return;
      snapshotSelectedThinkificChoices(e.target);
      setTimeout(() => snapshotSelectedThinkificChoices(e.target), 50);
    }, true);
    document.addEventListener('change', (e) => {
      if (!/\/(?:quizzes|surveys)\//i.test(window.location.pathname || '')) return;
      snapshotSelectedThinkificChoices(e.target);
    }, true);

    try {
      const obs = new MutationObserver(schedule);
      if (document.body) {
        obs.observe(document.body, {
          childList: true,
          subtree: true,
          attributes: true,
          attributeFilter: ['class', 'aria-checked', 'aria-pressed', 'checked'],
          characterData: true
        });
      }
    } catch (_) {}

    // Lightweight 1.5s fallback poll while on a Thinkific quiz page
    setInterval(() => {
      if (/\/(?:quizzes|surveys)\//i.test(window.location.pathname || '')) {
        inspectNativeThinkificExplanation().catch(() => {});
      }
    }, 1500);
    schedule();
  }

  // ===========================================================================
  // 8. Initialization & Popup Message Router
  // ===========================================================================

  startStreamObserver();
  startActiveLessonTracker();
  startNativeQuizAnswerObserver();

  if (Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.onMessage) {
    Spec.extApi.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (!msg || !msg.type) return;

      if (msg.type === 'THINKIFIC_INSPECT') {
        try {
          reportActiveLessonContext(true);
          const info = detectThinkific();
          const media = sniffDomMedia();
          const gforms = extractGoogleFormsFromHtmlAndDom('', document.body, window.location.href);
          const allAttach = extractPdfsFromHtmlAndDom('', document.body, window.location.href);
          const pdfs = allAttach.filter((a) => a && a.kind !== 'audio');
          const audios = allAttach.filter((a) => a && a.kind === 'audio').concat(
            (media.streams || []).filter((s) => s && s.kind === 'audio' && !allAttach.some((a) => a.url === s.url))
          );
          sendResponse({
            ok: true,
            platform: 'thinkific',
            info: info,
            streams: media.streams,
            wistiaIds: media.wistiaIds,
            hasTranscript: Boolean(media.transcript),
            drmDetected: media.drmDetected,
            gformsOnPage: gforms,
            pdfsOnPage: pdfs,
            audiosOnPage: audios
          });
        } catch (err) {
          sendResponse({ ok: false, error: err ? err.message : String(err) });
        }
        return false;
      }

      if (msg.type === 'THINKIFIC_SCAN_SYLLABUS') {
        scanSyllabus()
          .then(async (res) => {
            const files = [];
            const directDownloads = [];
            await collectCourseLevelAssets(res.courseImages, res.manifest, files, directDownloads);
            const saveRes = await Spec.sendRuntimeMessage({
              type: 'SAVE_COURSE_BATCH',
              manifest: res.manifest,
              files: files,
              directDownloads: directDownloads,
              linkEntries: [],
              streamsByLesson: {}
            });
            sendResponse({
              ok: Boolean(saveRes && saveRes.ok),
              courseId: res.manifest.id,
              courseTitle: res.manifest.title,
              modulesCount: res.manifest.modules.length,
              lessonsCount: res.internalLessons.length,
              source: res.source
            });
          })
          .catch((err) => sendResponse({ ok: false, error: err ? err.message : String(err) }));
        return true;
      }

      // In-tab mutex prevents accidental double downloads if the user re-opens the popup
      if (msg.type === 'THINKIFIC_ARCHIVE_LESSON') {
        if (globalThis.__ANAMNESIS_DOWNLOAD_LOCK__) {
          sendResponse({ ok: false, alreadyRunning: true, error: 'A download is already in progress.' });
          return false;
        }
        globalThis.__ANAMNESIS_DOWNLOAD_LOCK__ = true;
        const pageInfo = detectThinkific();
        Spec.sendRuntimeMessage({
          type: 'START_DOWNLOAD_JOB',
          job: {
            kind: 'lesson',
            courseTitle: pageInfo.title || '',
            label: 'Downloading current lesson...',
            statusText: 'Saving lesson files, video & linked quizzes...'
          }
        })
          .then(async (lockRes) => {
            if (lockRes && lockRes.alreadyRunning) {
              globalThis.__ANAMNESIS_DOWNLOAD_LOCK__ = false;
              sendResponse({ ok: false, alreadyRunning: true, error: 'A download is already running in the background.' });
              return;
            }
            try {
              const res = await scrapeCurrentLesson(msg.options);
              if (res && res.ok) {
                const parts = [];
                if (res.videosQueued) parts.push(res.videosQueued + ' video');
                if (res.audiosSaved) parts.push(res.audiosSaved + ' audio(s)');
                if (res.pdfsSaved) parts.push(res.pdfsSaved + ' PDF(s)');
                if (res.imagesSaved) parts.push(res.imagesSaved + ' image(s)');
                if (res.hasTranscript) parts.push('transcript');
                if (res.nativeQuizzesSaved) parts.push(res.nativeQuizzesSaved + ' Thinkific quiz(zes)');
                if (res.gformsLinked) {
                  const qf = res.quizFetch;
                  if (qf && qf.queuedAutoSubmit) parts.push(qf.queuedAutoSubmit + ' quiz(zes) capturing in background');
                  else if (qf && qf.gradedFetched > 0) parts.push(qf.gradedFetched + '/' + qf.total + ' quiz(zes) with answers');
                  else if (qf && qf.fetched > 0) parts.push(qf.fetched + '/' + qf.total + ' quiz(zes) saved');
                }
                const summary =
                  'Saved "' + res.lessonTitle + '" to Downloads/' + (res.diskPath || '') +
                  (parts.length ? ' (' + parts.join(', ') + ')' : '') + '.';
                await Spec.sendRuntimeMessage({ type: 'FINISH_DOWNLOAD_JOB', resultText: summary, isError: false });
              } else {
                await Spec.sendRuntimeMessage({
                  type: 'FINISH_DOWNLOAD_JOB',
                  resultText: 'Download failed: ' + ((res && res.error) || 'Unknown error'),
                  isError: true
                });
              }
              sendResponse(res);
            } catch (err) {
              const msgText = 'Download failed: ' + (err ? err.message : String(err));
              await Spec.sendRuntimeMessage({ type: 'FINISH_DOWNLOAD_JOB', resultText: msgText, isError: true });
              sendResponse({ ok: false, error: err ? err.message : String(err) });
            } finally {
              globalThis.__ANAMNESIS_DOWNLOAD_LOCK__ = false;
            }
          });
        return true;
      }

      if (msg.type === 'THINKIFIC_SCAN_FULL_COURSE') {
        if (globalThis.__ANAMNESIS_DOWNLOAD_LOCK__) {
          sendResponse({ ok: false, alreadyRunning: true, error: 'A course download is already in progress.' });
          return false;
        }
        globalThis.__ANAMNESIS_DOWNLOAD_LOCK__ = true;
        const pageInfo = detectThinkific();
        Spec.sendRuntimeMessage({
          type: 'START_DOWNLOAD_JOB',
          job: {
            kind: 'course',
            courseTitle: pageInfo.title || '',
            label: 'Downloading full course...',
            statusText: 'Reading course outline...'
          }
        })
          .then(async (lockRes) => {
            if (lockRes && lockRes.alreadyRunning) {
              globalThis.__ANAMNESIS_DOWNLOAD_LOCK__ = false;
              sendResponse({ ok: false, alreadyRunning: true, error: 'A download is already running in the background.' });
              return;
            }
            try {
              const res = await scanFullCourse(msg.options);
              if (res && res.ok) {
                const summary =
                  (res.cancelled ? 'Stopped early: ' : 'Course downloaded to Downloads/' + (res.diskPath || '') + ': ') +
                  res.lessonsArchived + '/' + res.lessonsTotal + ' lessons, ' +
                  res.videosQueued + ' video(s), ' +
                  (res.audiosSaved ? res.audiosSaved + ' audio(s), ' : '') +
                  (res.pdfsSaved ? res.pdfsSaved + ' PDF(s), ' : '') +
                  res.imagesSaved + ' image(s), ' +
                  (res.nativeQuizzesSaved ? res.nativeQuizzesSaved + ' Thinkific quiz(zes), ' : '') +
                  res.gformsLinked + ' linked quiz(zes)' +
                  (res.drmCount ? ' (' + res.drmCount + ' DRM video skipped)' : '') + '.';
                await Spec.sendRuntimeMessage({ type: 'FINISH_DOWNLOAD_JOB', resultText: summary, isError: false });
              } else {
                await Spec.sendRuntimeMessage({
                  type: 'FINISH_DOWNLOAD_JOB',
                  resultText: 'Course download failed: ' + ((res && res.error) || 'Unknown error'),
                  isError: true
                });
              }
              sendResponse(res);
            } catch (err) {
              const msgText = 'Course download failed: ' + (err ? err.message : String(err));
              await Spec.sendRuntimeMessage({ type: 'FINISH_DOWNLOAD_JOB', resultText: msgText, isError: true });
              sendResponse({ ok: false, error: err ? err.message : String(err) });
            } finally {
              globalThis.__ANAMNESIS_DOWNLOAD_LOCK__ = false;
            }
          });
        return true;
      }

      if (msg.type === 'THINKIFIC_CANCEL_SCAN') {
        batchScanCancelled = true;
        sendResponse({ ok: true });
        return false;
      }
    });
  }
})();
