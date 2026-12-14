/**
 * src/lib/markdown.js — Lightweight, XSS-safe Markdown renderer for `lesson.md`.
 *
 * Why a dedicated renderer instead of raw `<pre>`?
 *   - Lesson notes archived from Thinkific/other platforms contain headings,
 *     lists, callouts, embedded images, and rewritten quiz links such as:
 *       `[take the lesson quiz here.](./quiz_01/quiz.html)`
 *   - Clicking a relative `.html` link inside a Tauri webview fails because the
 *     webview origin is `tauri://localhost`, NOT `file://.../lesson/`.
 *   - This renderer intercepts local quiz links (and Google Forms links that have
 *     a matching archived quiz) and marks them with `data-quiz-link="..."` so
 *     `CoursesView.svelte` opens the interactive in-app Quiz Player directly!
 */

/** Escape HTML special characters so raw markup in notes can never execute scripts. */
export function escapeHtml(str) {
  return String(str || '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

/** Check whether a link href points to a local archived quiz file (`quiz_01/quiz.html`, `*.quiz.json`, etc.). */
export function isLocalQuizHref(href) {
  const clean = String(href || '').trim().split('#')[0].split('?')[0];
  return (
    /(^|\/)quiz_\d+\/quiz\.(html|json)$/i.test(clean) ||
    /\.quiz\.(html|json)$/i.test(clean)
  );
}

/** Check whether a link href is a Google Forms URL (which may match an archived quiz's externalUrl). */
export function isGoogleFormHref(href) {
  return /^https?:\/\/(docs\.google\.com\/forms\/|forms\.gle\/)/i.test(String(href || '').trim());
}

/**
 * Extract all relative image paths referenced in Markdown (`![alt](path)`) so
 * `CoursesView.svelte` can pre-resolve them to playable `asset://` URLs.
 */
export function extractRelativeImagePaths(markdown) {
  const paths = new Set();
  const re = /!\[[^\]]*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g;
  let m;
  while ((m = re.exec(String(markdown || ''))) !== null) {
    const src = m[1].trim();
    if (src && !/^(https?:|data:|asset:|blob:)/i.test(src)) {
      paths.add(src);
    }
  }
  return Array.from(paths);
}

/**
 * Render inline Markdown (images, links, code spans, bold, italic).
 * Expects already-escaped HTML text.
 */
function renderInline(escapedText, options) {
  const imageMap = (options && options.imageMap) || {};
  const archivedExternalUrls = (options && options.archivedExternalUrls) || new Set();

  let out = escapedText;

  // 1. Inline code spans (`code`) — protected first using placeholders
  const codeSpans = [];
  out = out.replace(/`([^`]+)`/g, (_, code) => {
    const idx = codeSpans.length;
    codeSpans.push(`<code>${code}</code>`);
    return `\u0000CODE${idx}\u0000`;
  });

  // 2. Images: ![alt](src)
  out = out.replace(/!\[([^\]]*)\]\(([^)\s]+)(?:\s+&quot;[^&]*&quot;)?\)/g, (_, alt, rawSrc) => {
    const src = rawSrc.replace(/&amp;/g, '&').trim();
    const resolved = imageMap[src] || src;
    if (!/^(https?:|data:|asset:|blob:)/i.test(resolved)) {
      return '';
    }
    return `<img class="md-img" src="${escapeHtml(resolved)}" alt="${alt}" loading="lazy" />`;
  });

  // 3. Links: [label](href)
  out = out.replace(/\[([^\]]+)\]\(([^)\s]+)(?:\s+&quot;[^&]*&quot;)?\)/g, (_, label, rawHref) => {
    const href = rawHref.replace(/&amp;/g, '&').trim();

    // Local quiz link -> render as an in-app action button that opens QuizPlayer!
    if (isLocalQuizHref(href)) {
      return `<button type="button" class="md-quiz-link" data-quiz-href="${escapeHtml(href)}">📝 ${label} (Open Quiz)</button>`;
    }

    // Google Form link that we ALREADY archived locally -> route straight to our offline quiz!
    if (isGoogleFormHref(href) && archivedExternalUrls.has(href.toLowerCase())) {
      return `<button type="button" class="md-quiz-link" data-quiz-href="${escapeHtml(href)}">📝 ${label} (Open Offline Quiz)</button>`;
    }

    // Standard external web link
    if (/^https?:\/\//i.test(href)) {
      return `<a class="md-ext-link" href="${escapeHtml(href)}" target="_blank" rel="noopener noreferrer">${label} ↗</a>`;
    }

    // Other relative local asset link (e.g., PDF or attachment)
    return `<button type="button" class="md-asset-link" data-asset-href="${escapeHtml(href)}">📎 ${label}</button>`;
  });

  // 4. Bold (**text** or __text__) and Italic (*text* or _text_)
  out = out.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
  out = out.replace(/__([^_]+)__/g, '<strong>$1</strong>');
  out = out.replace(/(^|[^*])\*([^*]+)\*(?!\*)/g, '$1<em>$2</em>');

  // 5. Restore inline code placeholders
  out = out.replace(/\u0000CODE(\d+)\u0000/g, (_, idx) => codeSpans[Number(idx)] || '');

  return out;
}

/**
 * Convert SPEC v1.1 `lesson.md` text into safe, styled HTML.
 *
 * @param {string} markdown
 * @param {{ imageMap?: Record<string, string>, archivedExternalUrls?: Set<string> }} [options]
 * @returns {string}
 */
export function renderLessonMarkdown(markdown, options = {}) {
  const lines = String(markdown || '').replace(/\r\n/g, '\n').split('\n');
  const html = [];
  let inCodeFence = false;
  let codeLines = [];
  let listType = null; // 'ul' | 'ol' | null
  let paragraphLines = [];

  function flushParagraph() {
    if (paragraphLines.length === 0) return;
    const joined = paragraphLines.map((l) => renderInline(escapeHtml(l), options)).join('<br />');
    html.push(`<p>${joined}</p>`);
    paragraphLines = [];
  }

  function closeList() {
    if (!listType) return;
    html.push(`</${listType}>`);
    listType = null;
  }

  for (const line of lines) {
    // Fenced code blocks (```)
    if (/^\s*```/.test(line)) {
      flushParagraph();
      closeList();
      if (!inCodeFence) {
        inCodeFence = true;
        codeLines = [];
      } else {
        html.push(`<pre class="md-code"><code>${escapeHtml(codeLines.join('\n'))}</code></pre>`);
        inCodeFence = false;
      }
      continue;
    }

    if (inCodeFence) {
      codeLines.push(line);
      continue;
    }

    const trimmed = line.trim();

    // Blank line ends paragraph & list
    if (!trimmed) {
      flushParagraph();
      closeList();
      continue;
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(trimmed)) {
      flushParagraph();
      closeList();
      html.push('<hr />');
      continue;
    }

    // Headings (# through ####)
    const headingMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
    if (headingMatch) {
      flushParagraph();
      closeList();
      const level = Math.min(4, headingMatch[1].length + 1); // shift down 1 level inside lesson card
      html.push(`<h${level}>${renderInline(escapeHtml(headingMatch[2]), options)}</h${level}>`);
      continue;
    }

    // Blockquote
    if (trimmed.startsWith('>')) {
      flushParagraph();
      closeList();
      const quoteText = trimmed.replace(/^>\s?/, '');
      html.push(`<blockquote>${renderInline(escapeHtml(quoteText), options)}</blockquote>`);
      continue;
    }

    // Unordered list item (- or *)
    const ulMatch = line.match(/^\s*[-*+]\s+(.+)$/);
    if (ulMatch) {
      flushParagraph();
      if (listType !== 'ul') {
        closeList();
        html.push('<ul>');
        listType = 'ul';
      }
      html.push(`<li>${renderInline(escapeHtml(ulMatch[1]), options)}</li>`);
      continue;
    }

    // Ordered list item (1. ...)
    const olMatch = line.match(/^\s*\d+\.\s+(.+)$/);
    if (olMatch) {
      flushParagraph();
      if (listType !== 'ol') {
        closeList();
        html.push('<ol>');
        listType = 'ol';
      }
      html.push(`<li>${renderInline(escapeHtml(olMatch[1]), options)}</li>`);
      continue;
    }

    // Regular text line inside a paragraph
    closeList();
    paragraphLines.push(trimmed);
  }

  flushParagraph();
  closeList();
  if (inCodeFence && codeLines.length > 0) {
    html.push(`<pre class="md-code"><code>${escapeHtml(codeLines.join('\n'))}</code></pre>`);
  }

  return html.join('\n');
}
