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

  // Heuristic URL markers for DRM-encrypted streams (never bypassed; flagged in course.json)
  const DRM_URL_RE = /(widevine|fairplay|playready|drm|license|cenc|vdocipher|inkrypt)/i;

  const STREAM_PATTERNS = [
    { kind: 'hls', re: /\.m3u8(\?|$|#)/i },
    { kind: 'dash', re: /\.mpd(\?|$|#)/i },
    { kind: 'mp4', re: /\.(mp4|m4v|webm)(\?|$|#)/i },
    { kind: 'captions', re: /\.(vtt|srt)(\?|$|#)/i },
    { kind: 'pdf', re: /\.pdf(\?|$|#)/i },
    { kind: 'embed', re: /(fast\.wistia\.(net|com)\/embed|player\.vimeo\.com\/video|youtube\.com\/embed|youtu\.be\/|video-player\.thinkific\.com|videodelivery\.net|iframe\.mediadelivery\.net)/i }
  ];

  // Runtime state for passive stream sniffing & batch scan cancellation
  const capturedStreams = new Map();
  let drmDetectedOnCurrentPage = false;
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
          drmProtected: DRM_URL_RE.test(url)
        };
      }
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
              drmProtected: DRM_URL_RE.test(item.contentUrl),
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
    const currentBase = window.location.href.split('?')[0].split('#')[0];
    const allStreams = Array.from(capturedStreams.values()).filter((s) => {
      const sBase = String(s.lessonUrl || '').split('?')[0].split('#')[0];
      return !sBase || sBase === currentBase;
    });

    return {
      streams: allStreams,
      wistiaIds: Array.from(wistiaIds),
      transcript: transcript,
      drmDetected: drmDetectedOnCurrentPage || drmFlags.length > 0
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

  /** Perform an authenticated same-origin JSON fetch using the learner's Thinkific session. */
  async function fetchJsonSameOrigin(pathOrUrl) {
    const resp = await fetch(pathOrUrl, {
      credentials: 'include',
      headers: {
        Accept: 'application/json, text/plain, */*',
        'X-Requested-With': 'XMLHttpRequest'
      }
    });
    if (!resp.ok) throw new Error('HTTP ' + resp.status);
    return resp.json();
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

  /** Find all PDF or attachment download URLs inside lesson HTML and/or DOM. */
  function extractPdfsFromHtmlAndDom(htmlString, domRoot, baseUrl) {
    const found = new Map();

    const addPdf = (rawUrl, label) => {
      if (!rawUrl) return;
      let abs = rawUrl;
      try {
        abs = new URL(rawUrl, baseUrl || window.location.href).href;
      } catch (_) {}
      if (!/\.pdf(\?|$|#)/i.test(abs) && !/\/downloads?\//i.test(abs)) return;
      if (!found.has(abs)) {
        const cleanLabel = (label || '').trim() || decodeURIComponent(abs.split('/').pop().split('?')[0] || 'document.pdf');
        found.set(abs, { url: abs, label: cleanLabel });
      }
    };

    if (htmlString) {
      const pdfRe = /https?:\/\/[^\s"'<>)]+\.pdf(?:\?[^\s"'<>)]*)?/gi;
      let m;
      while ((m = pdfRe.exec(htmlString)) !== null) addPdf(m[0], '');
    }

    if (domRoot) {
      domRoot.querySelectorAll('a[href], iframe[src], embed[src], object[data]').forEach((el) => {
        const u = el.getAttribute('href') || el.getAttribute('src') || el.getAttribute('data') || '';
        const isDownload = el.hasAttribute('download') || /\.pdf(\?|$|#)/i.test(u);
        if (isDownload) addPdf(u, el.textContent || el.getAttribute('title') || '');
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
      if (fetched) {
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
        const cType = String(content.contentable_type || content.type || 'Lesson');
        const takeUrl = content.take_url
          ? new URL(content.take_url, window.location.origin).href
          : window.location.origin + '/courses/take/' + (courseObj.slug || courseSlug) + '/lessons/' + content.id;

        const assets = [];
        const lowerType = cType.toLowerCase();
        if (lowerType.includes('video')) {
          assets.push({ type: 'video', file: 'video.mp4', status: 'expected' });
        } else if (lowerType.includes('pdf')) {
          assets.push({ type: 'pdf', file: 'assets/document.pdf', status: 'pending' });
        } else if (lowerType.includes('quiz') || lowerType.includes('survey')) {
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
          contentableId: content.contentable_id || content.id,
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
      sourceUrl: window.location.origin + '/courses/take/' + (courseObj.slug || courseSlug),
      modules: modules
    });

    return {
      manifest: manifest,
      internalLessons: internalLessonMap,
      courseImages: extractCourseLevelImages(apiData),
      source: 'api'
    };
  }

  /** Fallback syllabus scraper reading chapters & lesson links directly from the sidebar DOM. */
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

    const chapterEls = Array.from(
      document.querySelectorAll(
        '[class*="chapter-item"], [data-qa*="chapter"], .course-player__chapters-menu > li, .course-curriculum__chapter'
      )
    );

    if (chapterEls.length > 0) {
      chapterEls.forEach((chEl, chIdx) => {
        const chHeading =
          chEl.querySelector('h2, h3, [class*="chapter-title"], [class*="chapter__title"], button');
        const chTitle = (chHeading && chHeading.textContent ? chHeading.textContent.trim() : '') || ('Module ' + (chIdx + 1));
        const moduleId = Spec.formatOrderedId(chIdx + 1, chTitle, 'Module');

        const lessonLinks = Array.from(
          chEl.querySelectorAll('a[href*="/courses/take/"], [class*="content-item"] a, li[class*="content-item"]')
        );
        const seenUrls = new Set();
        const lessons = [];

        lessonLinks.forEach((el) => {
          const anchor = el.tagName === 'A' ? el : el.querySelector('a');
          const href = anchor ? anchor.getAttribute('href') : '';
          const absUrl = href ? new URL(href, window.location.origin).href : window.location.href;
          if (href && seenUrls.has(absUrl)) return;
          if (href) seenUrls.add(absUrl);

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
          assets: [{ type: 'notes', file: lessonId + '.md', status: 'pending' }]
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
      internalLessons: internalLessons,
      courseImages: extractCourseLevelImages(null),
      source: 'dom'
    };
  }

  /** Try Thinkific's same-origin Course Player API first, falling back to DOM scraping. */
  async function scanSyllabus() {
    const info = detectThinkific();
    if (info.courseSlug) {
      try {
        const apiData = await fetchJsonSameOrigin('/api/course_player/v2/courses/' + encodeURIComponent(info.courseSlug));
        if (apiData && (apiData.chapters || apiData.course || apiData.contents)) {
          return parseThinkificApiSyllabus(apiData, info.courseSlug);
        }
      } catch (_) {
        // Fall through to DOM scraper
      }
    }
    return scrapeDomSyllabus(info.courseSlug);
  }

  // ===========================================================================
  // 5. Native Thinkific Quiz & Lesson API Helpers
  // ===========================================================================

  /** Convert a Thinkific `/api/course_player/v2/quizzes/<id>` response into SPEC v1.0 `*.quiz.json`. */
  function parseThinkificQuizPayload(quizData, meta) {
    const questionsRaw =
      (quizData && (quizData.questions || (quizData.quiz && quizData.quiz.questions))) || [];
    if (!Array.isArray(questionsRaw) || questionsRaw.length === 0) return null;

    const choicesAll = Array.isArray(quizData.choices) ? quizData.choices : [];
    const questions = questionsRaw.map((q) => {
      const qChoices = Array.isArray(q.choices)
        ? q.choices
        : choicesAll.filter((c) => String(c.question_id) === String(q.id));

      const options = qChoices
        .map((c) => Md.htmlToMarkdown(c.text || c.body || c.label || ''))
        .filter(Boolean);
      const correct = qChoices
        .filter((c) => c.correct === true || c.is_correct === true)
        .map((c) => Md.htmlToMarkdown(c.text || c.body || c.label || ''))
        .filter(Boolean);

      const isMulti =
        q.question_type === 'multiple_response' ||
        q.multi_select === true ||
        correct.length > 1;

      return {
        question: Md.htmlToMarkdown(q.prompt || q.text || q.body || q.title || ''),
        type: options.length > 0 ? (isMulti ? 'checkbox' : 'radio') : 'text',
        options: options,
        correct: correct,
        feedback: Md.htmlToMarkdown(q.explanation || q.feedback || ''),
        images: []
      };
    });

    const hasAnyCorrect = questions.some((q) => q.correct && q.correct.length > 0);
    return Spec.buildQuizPayload({
      meta: Object.assign({ sourcePlatform: 'thinkific', graded: hasAnyCorrect }, meta),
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
    if (/"drm_enabled"\s*:\s*true|"widevine"\s*:\s*true|"protected"\s*:\s*true/i.test(serialized) || DRM_URL_RE.test(serialized)) {
      drmProtected = true;
    }

    // Collect Thinkific video IDs so we can fetch `/api/course_player/v2/contents/<cid>/play/<vid>`
    const videoIds = new Set();
    const collectVideoObjs = (obj) => {
      if (!obj || typeof obj !== 'object') return;
      if (Array.isArray(obj)) {
        obj.forEach(collectVideoObjs);
        return;
      }
      if (obj.video_id) videoIds.add(String(obj.video_id));
      if (obj.identifier && typeof obj.identifier === 'string' && /^[a-zA-Z0-9]{8,16}$/.test(obj.identifier)) {
        wistiaIds.add(obj.identifier);
      }
      if (Array.isArray(obj.videos)) {
        obj.videos.forEach((v) => {
          if (v && v.id) videoIds.add(String(v.id));
          if (v && v.identifier) wistiaIds.add(String(v.identifier));
        });
      }
      if (obj.lesson) collectVideoObjs(obj.lesson);
      if (obj.content) collectVideoObjs(obj.content);
      if (obj.video) {
        if (obj.video.id) videoIds.add(String(obj.video.id));
        if (obj.video.identifier) wistiaIds.add(String(obj.video.identifier));
      }
    };
    collectVideoObjs(payload);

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
        streams.push({
          url: u,
          kind: info.kind,
          wistiaId: wm ? wm[1] : undefined,
          drmProtected: info.drmProtected || drmProtected,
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
          drmProtected: drmProtected,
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

  /** Fetch Thinkific's same-origin video iframe HTML to extract Wistia ID, HLS, and full transcript. */
  async function fetchThinkificPlayPageWistia(contentId, videoId, lessonUrl) {
    if (!contentId || !videoId) return null;
    try {
      const url = '/api/course_player/v2/contents/' + encodeURIComponent(contentId) + '/play/' + encodeURIComponent(videoId);
      const resp = await fetch(url, { credentials: 'include' });
      if (!resp.ok) return null;
      const html = await resp.text();
      return extractWistiaFromDocumentOrHtml(null, html, lessonUrl);
    } catch (_) {
      return null;
    }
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

    // Thinkific lesson URLs look like `/lessons/37123092-m1-l1-what-is-noun-gender`
    const idMatch = normCurrent.match(/\/lessons\/(\d+)/);
    if (idMatch) {
      for (const mod of (manifest.modules || [])) {
        for (const lesson of (mod.lessons || [])) {
          if (lesson.sourceUrl && lesson.sourceUrl.includes('/lessons/' + idMatch[1])) {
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

  /** Fetch a PDF or binary attachment in-page and encode as Base64 for runtime messaging. */
  async function tryFetchBinaryAsBase64(url) {
    try {
      const resp = await fetch(url, { credentials: credentialsForUrl(url) });
      if (!resp.ok) return null;
      const contentType = resp.headers.get('content-type') || 'application/octet-stream';
      const buf = await resp.arrayBuffer();
      if (buf.byteLength === 0 || buf.byteLength > 25 * 1024 * 1024) return null;
      const bytes = new Uint8Array(buf);
      let binary = '';
      const chunk = 0x8000;
      for (let i = 0; i < bytes.length; i += chunk) {
        binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunk));
      }
      return { base64: btoa(binary), mime: contentType, size: buf.byteLength };
    } catch (_) {
      return null;
    }
  }

  async function tryFetchText(url) {
    try {
      const resp = await fetch(url, { credentials: credentialsForUrl(url) });
      if (!resp.ok) return null;
      return await resp.text();
    } catch (_) {
      return null;
    }
  }

  /**
   * Locate the main lesson content wrapper (preferring the outer `.course-player__content`
   * so text/quiz links placed below an embedded video player are always included).
   */
  function findActiveLessonDomContainer() {
    const selectors = [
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
      if (el && (el.innerText || '').trim().length > 20) return el;
    }
    return document.body;
  }

  /** Ask background.js to resolve Wistia media IDs into direct MP4 URLs and WebVTT captions. */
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

    // Scan BOTH the lesson DOM container AND the non-chrome body (skipping sidebar/footer)
    // so quiz links placed in sibling lesson sections below the video player are always caught!
    const gforms = extractGoogleFormsFromHtmlAndDom(container.innerHTML || '', document.body, window.location.href);
    const pdfs = extractPdfsFromHtmlAndDom(container.innerHTML || '', container, window.location.href);
    const images = extractImagesFromHtmlAndDom(container.innerHTML || '', container, window.location.href);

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

      if (fetched) {
        files.push({ path: lessonDir + '/' + imgRel, mime: fetched.mime || 'image/png', base64: fetched.base64 });
        assets.push({ type: 'image', file: imgRel, status: 'archived' });
      } else if (!img.url.startsWith('data:')) {
        directDownloads.push({ url: img.url, path: lessonDir + '/' + imgRel, kind: 'image' });
        assets.push({ type: 'image', file: imgRel, externalUrl: img.url, status: 'archived' });
      }
    }

    // 2. Download & map PDFs into `<lessonDir>/assets/<name>.pdf`
    const mdResources = [];
    for (let i = 0; i < pdfs.length; i++) {
      const pdf = pdfs[i];
      const pdfBase = Spec.safeFileSegment(pdf.label.replace(/\.pdf$/i, ''), 'document_' + Spec.padIndex(i + 1, 2));
      const pdfRel = 'assets/' + pdfBase + '.pdf';
      urlMap[pdf.url] = './' + pdfRel;
      mdResources.push({ label: pdf.label, file: './' + pdfRel, url: pdf.url });

      let fetched = null;
      if (opts.bundlePdfs !== false) fetched = await tryFetchBinaryAsBase64(pdf.url);
      if (fetched) {
        files.push({ path: lessonDir + '/' + pdfRel, mime: 'application/pdf', base64: fetched.base64 });
        assets.push({ type: 'pdf', file: pdfRel, externalUrl: pdf.url, status: 'archived' });
      } else {
        directDownloads.push({ url: pdf.url, path: lessonDir + '/' + pdfRel, kind: 'pdf' });
        assets.push({ type: 'pdf', file: pdfRel, externalUrl: pdf.url, status: 'archived' });
      }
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
        status: 'pending'
      });
    });

    // 4. Lesson Markdown (`<lessonDir>/lesson.md`) with local links + optional Wistia transcript
    const bodyMd = Md.elementToMarkdown(container, {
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

    // 5. Video (`<lessonDir>/video.mp4`) + DRM boundary
    const videoStreams = pageStreams.filter((s) => ['mp4', 'hls', 'dash', 'wistia', 'embed'].includes(s.kind));
    const mp4Stream = videoStreams.find((s) => s.kind === 'mp4' && !s.drmProtected);
    if (videoStreams.length > 0 || mediaSnapshot.drmDetected) {
      const isDrm = mediaSnapshot.drmDetected || videoStreams.some((s) => s.drmProtected);
      const willDownloadMp4 = !isDrm && Boolean(mp4Stream) && opts.downloadVideos !== false;
      if (willDownloadMp4) {
        directDownloads.push({ url: mp4Stream.url, path: lessonDir + '/video.mp4', kind: 'video' });
      }
      assets.push({
        type: 'video',
        file: 'video.mp4',
        status: isDrm ? 'drm-protected' : (willDownloadMp4 ? 'archived' : 'expected'),
        streams: videoStreams.map((s) => ({
          kind: s.kind,
          url: s.url,
          wistiaId: s.wistiaId,
          drmProtected: s.drmProtected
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
      writeToDisk: opts.writeToDisk !== false,
      autoSubmitForms: Boolean(opts.autoSubmitForms)
    });

    return {
      ok: Boolean(saveRes && saveRes.ok),
      courseId: manifest.id,
      courseTitle: manifest.title,
      moduleId: mod.id,
      lessonId: lesson.id,
      lessonTitle: lesson.title,
      filesSaved: files.length,
      imagesSaved: images.length,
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
    const cid = lessonMeta.contentableId || lessonMeta.contentId;
    const candidates = [];

    if (type.includes('quiz')) candidates.push('/api/course_player/v2/quizzes/' + cid);
    if (type.includes('pdf')) candidates.push('/api/course_player/v2/pdfs/' + cid);
    if (type.includes('download')) candidates.push('/api/course_player/v2/downloads/' + cid);
    if (type.includes('multimedia')) candidates.push('/api/course_player/v2/multimedia/' + cid);
    if (type.includes('video')) candidates.push('/api/course_player/v2/videos/' + cid);
    if (type.includes('text') || type.includes('lesson')) candidates.push('/api/course_player/v2/lessons/' + cid);
    if (lessonMeta.contentId) candidates.push('/api/course_player/v2/contents/' + lessonMeta.contentId);

    for (const endpoint of [...new Set(candidates)]) {
      try {
        const data = await fetchJsonSameOrigin(endpoint);
        if (data) return data;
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
    let drmCount = 0;
    let transcriptsSaved = 0;
    let imagesSaved = 0;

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

    for (let i = 0; i < total; i++) {
      if (batchScanCancelled) break;
      const meta = lessonsMeta[i];
      notifyProgress(i + 1, total, meta.lessonTitle);

      const mod = manifest.modules.find((m) => m.id === meta.moduleId);
      const lesson = mod ? mod.lessons.find((l) => l.id === meta.lessonId) : null;
      if (!mod || !lesson) continue;

      let apiPayload = null;
      if (meta.contentId || meta.contentableId) {
        apiPayload = await fetchThinkificLessonApi(meta);
      }

      const lessonDir = mod.id + '/' + lesson.id;
      const lessonObj =
        (apiPayload && (apiPayload.lesson || apiPayload.content || apiPayload.pdf || apiPayload.download || apiPayload.multimedia || apiPayload.video || apiPayload)) ||
        {};
      const htmlBody =
        lessonObj.html_text ||
        lessonObj.html_content ||
        lessonObj.content_html ||
        lessonObj.body_html ||
        lessonObj.description_html ||
        lessonObj.body ||
        lessonObj.description ||
        lessonObj.text ||
        (apiPayload && apiPayload.content && (apiPayload.content.html_text || apiPayload.content.description)) ||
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
        htmlBody + ' ' + externalSourceUrl + ' ' + JSON.stringify(lessonObj.download_files || lessonObj.attachments || []),
        null,
        meta.sourceUrl
      );
      const images = extractImagesFromHtmlAndDom(htmlBody, null, meta.sourceUrl);
      const mediaInfo = extractMediaFromApiPayload(apiPayload, meta.sourceUrl);
      let nonPdfStreams = mediaInfo.streams.filter((s) => s.kind !== 'pdf');
      const allWistiaIds = new Set(mediaInfo.wistiaIds);
      let lessonTranscript = '';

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

      // 1. Download & map lesson images into `<lessonDir>/assets/img_01.<ext>`
      for (let imgIdx = 0; imgIdx < images.length; imgIdx++) {
        const img = images[imgIdx];
        let fetched = null;
        if (!img.url.startsWith('data:')) fetched = await tryFetchBinaryAsBase64(img.url);
        const ext = guessImageExtension(img.url, fetched ? fetched.mime : '');
        const imgRel = 'assets/img_' + Spec.padIndex(imgIdx + 1, 2) + ext;
        imageMap[img.url] = './' + imgRel;
        imagesSaved++;

        if (fetched) {
          files.push({ path: lessonDir + '/' + imgRel, mime: fetched.mime || 'image/png', base64: fetched.base64 });
          assets.push({ type: 'image', file: imgRel, status: 'archived' });
        } else if (!img.url.startsWith('data:')) {
          directDownloads.push({ url: img.url, path: lessonDir + '/' + imgRel, kind: 'image' });
          assets.push({ type: 'image', file: imgRel, externalUrl: img.url, status: 'archived' });
        }
      }

      // 2. Download & map PDFs into `<lessonDir>/assets/<name>.pdf`
      for (let pIdx = 0; pIdx < pdfs.length; pIdx++) {
        const pdf = pdfs[pIdx];
        const pdfBase = Spec.safeFileSegment(pdf.label.replace(/\.pdf$/i, ''), 'document_' + Spec.padIndex(pIdx + 1, 2));
        const pdfRel = 'assets/' + pdfBase + '.pdf';
        urlMap[pdf.url] = './' + pdfRel;
        mdResources.push({ label: pdf.label, file: './' + pdfRel, url: pdf.url });

        let fetched = null;
        if (opts.bundlePdfs !== false) fetched = await tryFetchBinaryAsBase64(pdf.url);
        if (fetched) {
          files.push({ path: lessonDir + '/' + pdfRel, mime: 'application/pdf', base64: fetched.base64 });
          assets.push({ type: 'pdf', file: pdfRel, externalUrl: pdf.url, status: 'archived' });
        } else {
          directDownloads.push({ url: pdf.url, path: lessonDir + '/' + pdfRel, kind: 'pdf' });
          assets.push({ type: 'pdf', file: pdfRel, externalUrl: pdf.url, status: 'archived' });
        }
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
          status: 'pending'
        });
      });

      // 4. Native Thinkific Quiz (`<lessonDir>/quiz_native/quiz.json`)
      if (String(meta.contentableType || '').toLowerCase().includes('quiz') && apiPayload) {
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
        }
      }

      // 5. Markdown notes (`<lessonDir>/lesson.md`) + transcript
      const bodyMd = htmlBody
        ? Md.htmlToMarkdown(htmlBody, { baseUrl: meta.sourceUrl, linkMap: urlMap, imageMap: imageMap })
        : '';
      if (lessonTranscript) transcriptsSaved++;
      if (bodyMd || lessonTranscript || pdfs.length > 0 || nonPdfStreams.length > 0 || gforms.length > 0 || quizMdList.length > 0) {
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

      // 6. Video (`<lessonDir>/video.mp4`) + DRM boundary
      const videoStreams = nonPdfStreams.filter((s) => ['mp4', 'hls', 'dash', 'wistia', 'embed'].includes(s.kind));
      const mp4Stream = videoStreams.find((s) => s.kind === 'mp4' && !s.drmProtected);
      const isVideoLesson = String(meta.contentableType || '').toLowerCase().includes('video');
      if (videoStreams.length > 0 || isVideoLesson || mediaInfo.drmProtected) {
        if (mediaInfo.drmProtected) drmCount++;
        const willDownloadMp4 = !mediaInfo.drmProtected && Boolean(mp4Stream) && opts.downloadVideos !== false;
        if (willDownloadMp4) {
          directDownloads.push({ url: mp4Stream.url, path: lessonDir + '/video.mp4', kind: 'video' });
        }
        assets.push({
          type: 'video',
          file: 'video.mp4',
          status: mediaInfo.drmProtected ? 'drm-protected' : (willDownloadMp4 ? 'archived' : 'expected'),
          streams: videoStreams.map((s) => ({
            kind: s.kind,
            url: s.url,
            wistiaId: s.wistiaId,
            drmProtected: s.drmProtected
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
      }

      if (i + 1 < total) await new Promise((r) => setTimeout(r, 150));
    }

    const saveRes = await Spec.sendRuntimeMessage({
      type: 'SAVE_COURSE_BATCH',
      manifest: manifest,
      files: files,
      directDownloads: directDownloads,
      linkEntries: linkEntries,
      streamsByLesson: streamsByLesson,
      writeToDisk: opts.writeToDisk !== false,
      autoSubmitForms: Boolean(opts.autoSubmitForms)
    });

    return {
      ok: Boolean(saveRes && saveRes.ok),
      courseId: manifest.id,
      courseTitle: manifest.title,
      modulesCount: manifest.modules.length,
      lessonsTotal: total,
      lessonsArchived: lessonsArchived,
      filesSaved: files.length,
      imagesSaved: imagesSaved,
      videosQueued: directDownloads.filter((d) => d.kind === 'video').length,
      transcriptsSaved: transcriptsSaved,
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
  // 8. Initialization & Popup Message Router
  // ===========================================================================

  startStreamObserver();
  startActiveLessonTracker();

  if (Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.onMessage) {
    Spec.extApi.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (!msg || !msg.type) return;

      if (msg.type === 'THINKIFIC_INSPECT') {
        try {
          reportActiveLessonContext(true);
          const info = detectThinkific();
          const media = sniffDomMedia();
          const gforms = extractGoogleFormsFromHtmlAndDom('', document.body, window.location.href);
          const pdfs = extractPdfsFromHtmlAndDom('', document.body, window.location.href);
          sendResponse({
            ok: true,
            platform: 'thinkific',
            info: info,
            streams: media.streams,
            wistiaIds: media.wistiaIds,
            hasTranscript: Boolean(media.transcript),
            drmDetected: media.drmDetected,
            gformsOnPage: gforms,
            pdfsOnPage: pdfs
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

      if (msg.type === 'THINKIFIC_ARCHIVE_LESSON') {
        scrapeCurrentLesson(msg.options)
          .then((res) => sendResponse(res))
          .catch((err) => sendResponse({ ok: false, error: err ? err.message : String(err) }));
        return true;
      }

      if (msg.type === 'THINKIFIC_SCAN_FULL_COURSE') {
        scanFullCourse(msg.options)
          .then((res) => sendResponse(res))
          .catch((err) => sendResponse({ ok: false, error: err ? err.message : String(err) }));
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
