/**
 * lib/html-to-md.js — Dependency-free HTML-to-Markdown converter for lesson notes.
 *
 * Used by platform adapters (e.g. adapters/thinkific.js) to turn rich-text lesson
 * bodies, tables, lists, links, transcripts, and resource lists into clean,
 * human-readable `.md` files matching SPEC.md.
 *
 * Exposes `globalThis.AnamnesisMarkdown` (and CommonJS `module.exports`).
 */
(function (root) {
  'use strict';

  // Use String.fromCharCode(10) for consistency and zero newline-escaping issues
  const NL = String.fromCharCode(10);

  function collapseInlineWhitespace(text) {
    return String(text || '').replace(/\s+/g, ' ');
  }

  function escapeMarkdownInline(text) {
    return String(text || '').replace(/([\\`*_[\]])/g, '\\$1');
  }

  /** Resolve relative href/src links against the lesson's page URL. */
  function resolveUrl(href, baseUrl) {
    if (!href) return '';
    try {
      return new URL(href, baseUrl || (typeof location !== 'undefined' ? location.href : 'https://example.com')).href;
    } catch (_) {
      return href;
    }
  }

  /**
   * Recursively walk a DOM subtree and emit Markdown text.
   * Strips non-content elements (scripts, styles, nav buttons, inline SVGs).
   */
  function convertNode(node, ctx) {
    if (!node) return '';

    // Text node
    if (node.nodeType === 3) {
      const raw = node.nodeValue || '';
      if (ctx.inPre) return raw;
      return collapseInlineWhitespace(raw);
    }

    // Ignore comments, document fragments, etc.
    if (node.nodeType !== 1) return '';

    const tag = String(node.tagName || '').toLowerCase();
    if (['script', 'style', 'noscript', 'template', 'svg', 'button', 'nav'].includes(tag)) {
      return '';
    }

    const childrenMd = (nextCtx) => {
      const merged = Object.assign({}, ctx, nextCtx || {});
      return Array.from(node.childNodes || [])
        .map((child) => convertNode(child, merged))
        .join('');
    };

    // Headings (h1..h6)
    if (/^h[1-6]$/.test(tag)) {
      const level = Number(tag.charAt(1));
      const text = childrenMd().trim();
      if (!text) return '';
      return NL + NL + '#'.repeat(level) + ' ' + text + NL + NL;
    }

    // Block containers
    if (tag === 'p' || tag === 'section' || tag === 'article') {
      const text = childrenMd().trim();
      if (!text) return '';
      return NL + NL + text + NL + NL;
    }

    if (tag === 'div') {
      const text = childrenMd().trim();
      if (!text) return '';
      return NL + text + NL;
    }

    if (tag === 'br') return '  ' + NL;
    if (tag === 'hr') return NL + NL + '---' + NL + NL;

    // Inline formatting
    if (tag === 'strong' || tag === 'b') {
      const text = childrenMd().trim();
      return text ? '**' + text + '**' : '';
    }

    if (tag === 'em' || tag === 'i') {
      const text = childrenMd().trim();
      return text ? '*' + text + '*' : '';
    }

    if (tag === 'del' || tag === 's') {
      const text = childrenMd().trim();
      return text ? '~~' + text + '~~' : '';
    }

    // Inline code & fenced code blocks
    if (tag === 'code') {
      const text = node.textContent || '';
      if (ctx.inPre) return text;
      const cleaned = text.replace(/`/g, '\\`');
      return cleaned ? '`' + cleaned + '`' : '';
    }

    if (tag === 'pre') {
      const codeEl = node.querySelector ? node.querySelector('code') : null;
      const langClass = codeEl ? (codeEl.className || '') : (node.className || '');
      const langMatch = langClass.match(/language-([a-z0-9_-]+)/i);
      const lang = langMatch ? langMatch[1] : '';
      const raw = (codeEl ? codeEl.textContent : node.textContent) || '';
      return NL + NL + '```' + lang + NL + raw.replace(/\n+$/, '') + NL + '```' + NL + NL;
    }

    // Blockquotes
    if (tag === 'blockquote') {
      const inner = childrenMd().trim();
      if (!inner) return '';
      const quoted = inner
        .split(NL)
        .map((line) => '> ' + line)
        .join(NL);
      return NL + NL + quoted + NL + NL;
    }

    // Links & images (supports optional linkMap/imageMap to rewrite external URLs to local SPEC files)
    if (tag === 'a') {
      const resolvedHref = resolveUrl(node.getAttribute('href'), ctx.baseUrl);
      const mappedHref = (ctx.linkMap && ctx.linkMap[resolvedHref]) || resolvedHref;
      const label = childrenMd().trim();
      if (!mappedHref || /^javascript:/i.test(mappedHref)) return label;
      if (!label) return '<' + mappedHref + '>';
      return '[' + label + '](' + mappedHref + ')';
    }

    if (tag === 'img') {
      const resolvedSrc = resolveUrl(node.getAttribute('src'), ctx.baseUrl);
      const mappedSrc = (ctx.imageMap && ctx.imageMap[resolvedSrc]) || resolvedSrc;
      const alt = escapeMarkdownInline(node.getAttribute('alt') || '');
      if (!mappedSrc || mappedSrc.startsWith('data:image/svg')) return '';
      return '![' + alt + '](' + mappedSrc + ')';
    }

    if (tag === 'audio') {
      const sourceEl = node.querySelector ? node.querySelector('source[src]') : null;
      const rawSrc = node.getAttribute('src') || (sourceEl ? sourceEl.getAttribute('src') : '');
      if (!rawSrc) return '';
      const resolvedSrc = resolveUrl(rawSrc, ctx.baseUrl);
      const mappedSrc = (ctx.linkMap && (ctx.linkMap[resolvedSrc] || ctx.linkMap[rawSrc])) || resolvedSrc;
      if (!mappedSrc || /^javascript:/i.test(mappedSrc)) return '';
      const label = (node.getAttribute('title') || node.getAttribute('aria-label') || 'Lesson Audio').trim();
      return NL + NL + '[🔊 ' + escapeMarkdownInline(label) + '](' + mappedSrc + ')' + NL + NL;
    }

    // Ordered & unordered lists (with nesting indentation)
    if (tag === 'ul' || tag === 'ol') {
      const isOrdered = tag === 'ol';
      const depth = ctx.listDepth || 0;
      const indent = '  '.repeat(depth);
      const items = Array.from(node.children || []).filter(
        (c) => String(c.tagName || '').toLowerCase() === 'li'
      );
      if (items.length === 0) return '';
      const lines = items.map((li, idx) => {
        const marker = isOrdered ? (idx + 1) + '. ' : '- ';
        const body = convertNode(li, Object.assign({}, ctx, { listDepth: depth + 1 }))
          .trim()
          .replace(/\n+/g, NL + indent + '  ');
        return indent + marker + body;
      });
      return NL + NL + lines.join(NL) + NL + NL;
    }

    if (tag === 'li') return childrenMd();

    // Tables -> GitHub-Flavored Markdown tables
    if (tag === 'table') {
      const rows = Array.from(node.querySelectorAll('tr'));
      if (rows.length === 0) return '';
      const matrix = rows.map((tr) =>
        Array.from(tr.querySelectorAll('th, td')).map((cell) =>
          convertNode(cell, ctx).replace(/\n+/g, ' ').replace(/\|/g, '\\|').trim()
        )
      );
      const maxCols = Math.max.apply(null, matrix.map((r) => r.length));
      if (maxCols === 0) return '';
      const normalized = matrix.map((r) => {
        while (r.length < maxCols) r.push('');
        return r;
      });
      const header = '| ' + normalized[0].join(' | ') + ' |';
      const sep = '| ' + normalized[0].map(() => '---').join(' | ') + ' |';
      const body = normalized.slice(1).map((r) => '| ' + r.join(' | ') + ' |');
      return NL + NL + [header, sep].concat(body).join(NL) + NL + NL;
    }

    return childrenMd();
  }

  /** Normalize line endings and collapse excessive blank lines. */
  function cleanMarkdown(md) {
    return String(md || '')
      .replace(/\r\n/g, NL)
      .replace(/[ \t]+\n/g, NL)
      .replace(/\n{3,}/g, NL + NL)
      .trim();
  }

  /** Convert an existing DOM Element into clean Markdown. */
  function elementToMarkdown(el, options) {
    if (!el) return '';
    const opts = options || {};
    const raw = convertNode(el, {
      baseUrl: opts.baseUrl || '',
      linkMap: opts.linkMap || null,
      imageMap: opts.imageMap || null,
      listDepth: 0,
      inPre: false
    });
    return cleanMarkdown(raw);
  }

  /**
   * Rewrite any external URLs in an already-rendered Markdown string using a
   * `{ externalUrl: localRelativePath }` map (handles both `[label](url)` and bare URLs).
   */
  function rewriteMarkdownUrls(md, urlMap) {
    let out = String(md || '');
    if (!urlMap) return out;
    for (const [origUrl, localPath] of Object.entries(urlMap)) {
      if (!origUrl || !localPath) continue;
      out = out.split(origUrl).join(localPath);
    }
    return out;
  }

  /**
   * Convert an HTML string into Markdown (uses DOMParser in browser contexts,
   * with a lightweight regex fallback for headless CLI tests).
   */
  function htmlToMarkdown(html, options) {
    const str = String(html || '').trim();
    if (!str) return '';
    if (typeof DOMParser !== 'undefined') {
      const parser = new DOMParser();
      const doc = parser.parseFromString(str, 'text/html');
      return elementToMarkdown(doc.body, options);
    }
    const linkMap = (options && options.linkMap) || null;
    const baseUrl = (options && options.baseUrl) || '';
    const mapAudioHref = (rawSrc) => {
      const resolved = resolveUrl(rawSrc, baseUrl);
      return (linkMap && (linkMap[resolved] || linkMap[rawSrc])) || resolved || rawSrc;
    };
    return cleanMarkdown(
      str
        .replace(/<audio[^>]*\bsrc=["']([^"']+)["'][^>]*>[\s\S]*?<\/audio>/gi, (_, src) => NL + NL + '[🔊 Lesson Audio](' + mapAudioHref(src) + ')' + NL + NL)
        .replace(/<audio[^>]*>[\s\S]*?<source[^>]*\bsrc=["']([^"']+)["'][^>]*>[\s\S]*?<\/audio>/gi, (_, src) => NL + NL + '[🔊 Lesson Audio](' + mapAudioHref(src) + ')' + NL + NL)
        .replace(/<h([1-6])[^>]*>([\s\S]*?)<\/h\1>/gi, (_, lvl, inner) => NL + NL + '#'.repeat(Number(lvl)) + ' ' + inner.replace(/<[^>]+>/g, '').trim() + NL + NL)
        .replace(/<(strong|b)[^>]*>([\s\S]*?)<\/\1>/gi, '**$2**')
        .replace(/<(em|i)[^>]*>([\s\S]*?)<\/\1>/gi, '*$2*')
        .replace(/<a[^>]*href="([^"]+)"[^>]*>([\s\S]*?)<\/a>/gi, '[$2]($1)')
        .replace(/<li[^>]*>([\s\S]*?)<\/li>/gi, '- $1' + NL)
        .replace(/<br\s*\/?>/gi, '  ' + NL)
        .replace(/<\/(p|div|blockquote|ul|ol)>/gi, NL + NL)
        .replace(/<[^>]+>/g, '')
        .replace(/&nbsp;/g, ' ')
        .replace(/&amp;/g, '&')
        .replace(/&lt;/g, '<')
        .replace(/&gt;/g, '>')
        .replace(/&quot;/g, '"')
    );
  }

  /**
   * Assemble a complete lesson `.md` document with title, metadata header,
   * lesson body, optional video transcript, downloadable resources, and streams.
   */
  function buildLessonMarkdown(opts) {
    const o = opts || {};
    const parts = [];

    if (o.title) parts.push('# ' + o.title);

    const metaLines = [];
    if (o.courseTitle) metaLines.push('**Course:** ' + o.courseTitle);
    if (o.moduleTitle) metaLines.push('**Module:** ' + o.moduleTitle);
    if (o.sourceUrl) metaLines.push('**Source:** ' + o.sourceUrl);
    if (metaLines.length > 0) parts.push(metaLines.join('  ' + NL));

    if (o.bodyMarkdown) {
      parts.push(rewriteMarkdownUrls(o.bodyMarkdown, o.urlMap));
    } else if (o.bodyHtml) {
      const md = htmlToMarkdown(o.bodyHtml, {
        baseUrl: o.sourceUrl,
        linkMap: o.urlMap,
        imageMap: o.imageMap
      });
      if (md) parts.push(rewriteMarkdownUrls(md, o.urlMap));
    }

    if (Array.isArray(o.quizzes) && o.quizzes.length > 0) {
      const quizLines = ['## Lesson Quizzes'].concat(
        o.quizzes.map((q) => {
          const htmlLink = q.htmlFile ? '[' + (q.label || 'Open Interactive Quiz') + '](' + q.htmlFile + ')' : '';
          const jsonLink = q.jsonFile ? '([Quiz Data](' + q.jsonFile + '))' : '';
          return '- ' + [htmlLink, jsonLink].filter(Boolean).join(' ');
        })
      );
      parts.push(quizLines.join(NL));
    }

    if (o.transcript && String(o.transcript).trim()) {
      parts.push('## Video Transcript' + NL + NL + String(o.transcript).trim());
    }

    if (Array.isArray(o.resources) && o.resources.length > 0) {
      const resLines = ['## Resources'].concat(
        o.resources.map((r) => '- [' + (r.label || r.file || r.url) + '](' + (r.file || r.url) + ')')
      );
      parts.push(resLines.join(NL));
    }

    if (Array.isArray(o.streams) && o.streams.length > 0) {
      const streamLines = ['## Captured Media Streams'].concat(
        o.streams.map((s) => {
          const badge = s.drmProtected ? ' [DRM-PROTECTED]' : '';
          return '- **' + (s.kind || 'media').toUpperCase() + '**' + badge + ': ' + s.url;
        })
      );
      parts.push(streamLines.join(NL));
    }

    return cleanMarkdown(parts.join(NL + NL)) + NL;
  }

  const AnamnesisMarkdown = {
    elementToMarkdown: elementToMarkdown,
    htmlToMarkdown: htmlToMarkdown,
    rewriteMarkdownUrls: rewriteMarkdownUrls,
    buildLessonMarkdown: buildLessonMarkdown,
    cleanMarkdown: cleanMarkdown
  };

  root.AnamnesisMarkdown = AnamnesisMarkdown;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = AnamnesisMarkdown;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
