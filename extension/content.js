(function () {
  'use strict';

  if (document.getElementById('gforms-offline-quiz-btn')) return;

  const storageApi = (typeof browser !== 'undefined' && browser.storage)
    ? browser.storage.local
    : (typeof chrome !== 'undefined' && chrome.storage ? chrome.storage.local : null);

  function getFormId() {
    const m = window.location.pathname.match(/\/forms\/d\/(?:e\/)?([^\/]+)/i);
    return m ? m[1] : 'unknown_form';
  }

  const FORM_ID = getFormId();
  const CACHE_KEY = 'gform_cache_' + FORM_ID;
  const PATH = window.location.pathname;
  const IS_VIEWSCORE = /\/viewscore/i.test(PATH);
  const IS_RESPONSE = /\/formResponse/i.test(PATH);
  const IS_VIEWFORM = /\/viewform/i.test(PATH);

  const CORRECT_RE = /^(correct answer|correct answers|richtige antwort|richtige antworten|respuesta correcta|respuestas correctas|bonne réponse|bonnes réponses|réponse correcte|resposta correta|respostas corretas|risposta corretta|risposte corrette|juiste antwoord|juiste antwoorden)/i;
  const FEEDBACK_RE = /^(feedback|kommentar|comentarios|commentaire|commentaires|comentário|comentários)/i;
  const UI_NOISE_RE = /^(dropdown|choose|auswählen|elegir|choisir|···|\d*\s*\/\s*\d+|\*|required|erforderlich)$/i;

  function storageGet(key) {
    return new Promise((resolve) => {
      if (!storageApi) return resolve(null);
      try {
        const res = storageApi.get(key, (items) => {
          resolve(items ? items[key] || null : null);
        });
        if (res && typeof res.then === 'function') {
          res.then((items) => resolve(items ? items[key] || null : null)).catch(() => resolve(null));
        }
      } catch (_) {
        resolve(null);
      }
    });
  }

  function storageSet(key, val) {
    return new Promise((resolve) => {
      if (!storageApi) return resolve();
      try {
        const obj = {};
        obj[key] = val;
        const res = storageApi.set(obj, () => resolve());
        if (res && typeof res.then === 'function') {
          res.then(() => resolve()).catch(() => resolve());
        }
      } catch (_) {
        resolve();
      }
    });
  }

  async function imageToDataURI(imgEl) {
    const src = imgEl.src;
    if (!src || src.startsWith('data:')) return src;
    try {
      const resp = await fetch(src, { credentials: 'include' });
      if (!resp.ok) throw new Error('Fetch failed');
      const blob = await resp.blob();
      return await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onloadend = () => resolve(reader.result);
        reader.onerror = reject;
        reader.readAsDataURL(blob);
      });
    } catch (_) {
      try {
        const canvas = document.createElement('canvas');
        canvas.width = imgEl.naturalWidth || imgEl.width;
        canvas.height = imgEl.naturalHeight || imgEl.height;
        if (canvas.width > 0 && canvas.height > 0) {
          canvas.getContext('2d').drawImage(imgEl, 0, 0);
          return canvas.toDataURL('image/png');
        }
      } catch (__) {
        // Fallback to live URL
      }
      return src;
    }
  }

  async function extractImages(container) {
    const imgs = Array.from(container.querySelectorAll('img')).filter(
      (img) => img.src && !img.src.startsWith('data:image/svg')
    );
    const results = [];
    for (const img of imgs) {
      const dataUri = await imageToDataURI(img);
      if (dataUri) results.push(dataUri);
    }
    return results;
  }

  function getFormMeta() {
    const headings = Array.from(document.querySelectorAll('[role="heading"]'));
    const titleEl = headings.find((h) => !h.closest('div[role="listitem"]')) || headings[0];
    const title =
      titleEl?.innerText.trim() ||
      document.title.replace(/ - Google Forms$/i, '') ||
      'Offline Quiz';

    let description = '';
    if (titleEl) {
      const headerCard = titleEl.closest('div[class]')?.parentElement;
      if (headerCard && !headerCard.closest('div[role="listitem"]')) {
        const headerLines = headerCard.innerText
          .split('\n')
          .map((l) => l.trim())
          .filter(Boolean)
          .filter(
            (l) =>
              l !== title &&
              !/^(total points|gesamtpunktzahl|\d+\s*\/\s*\d+|\* indicates required question)$/i.test(l)
          );
        if (headerLines.length > 0 && headerLines.length <= 12) {
          description = headerLines.join('\n');
        }
      }
    }
    return { title, description };
  }

  function normalizeKey(text) {
    return String(text || '').replace(/\s*\*$/, '').trim().toLowerCase();
  }

  // Scrape current DOM items (works on both viewform and viewscore)
  async function scrapeVisibleItems(isGradedPage) {
    const items = Array.from(document.querySelectorAll('div[role="listitem"]'));
    const questions = [];

    for (const item of items) {
      const heading = item.querySelector('[role="heading"]');
      const images = await extractImages(item);

      if (!heading) {
        if (images.length > 0) {
          const imgLines = item.innerText.split('\n').map((l) => l.trim()).filter(Boolean);
          questions.push({
            question: imgLines[0] || 'Image',
            type: 'context',
            body: imgLines.slice(1).join('\n'),
            images
          });
        }
        continue;
      }

      const rawQText = heading.innerText.trim();
      const qText = rawQText.replace(/^\d+[.)]\s*/, '').replace(/\s*\*$/, '').trim();
      const blockText = item.innerText;
      const lines = blockText.split('\n').map((l) => l.trim()).filter(Boolean);

      const scoreMatch = isGradedPage ? blockText.match(/(\d+)\s*\/\s*(\d+)/) : null;
      const hasPointSlot = isGradedPage && (
        Boolean(scoreMatch) ||
        /(?:···|—|-)\s*\/\s*\d+/m.test(blockText) ||
        lines.some((l) => /^\/\d+$/.test(l))
      );
      const gotFullScore =
        scoreMatch && Number(scoreMatch[1]) > 0 && scoreMatch[1] === scoreMatch[2];

      let feedback = '';
      const fbIndex = isGradedPage ? lines.findIndex((l) => FEEDBACK_RE.test(l)) : -1;
      if (fbIndex !== -1) {
        feedback = lines.slice(fbIndex + 1).join('\n');
      }

      const getCorrectSectionLines = () => {
        if (!isGradedPage) return [];
        const caIndex = lines.findIndex((l) => CORRECT_RE.test(l));
        if (caIndex === -1) return [];
        const end = fbIndex !== -1 && fbIndex > caIndex ? fbIndex : lines.length;
        return lines.slice(caIndex + 1, end).filter((l) => !UI_NOISE_RE.test(l));
      };

      // 1. Multiple Choice Grid (radiogroups with aria-labels)
      const radiogroups = Array.from(item.querySelectorAll('[role="radiogroup"]'));
      const gridGroups = radiogroups.filter((g) => g.getAttribute('aria-label'));
      if (gridGroups.length > 1) {
        const rows = [];
        const colSet = new Set();

        gridGroups.forEach((group) => {
          const rowLabel = (group.getAttribute('aria-label') || '').trim();
          const cells = Array.from(group.querySelectorAll('[role="radio"]'));
          const cols = cells
            .map((c) => ({
              text: (c.getAttribute('data-value') || c.getAttribute('aria-label') || '').trim(),
              checked: c.getAttribute('aria-checked') === 'true'
            }))
            .filter((c) => c.text);

          cols.forEach((c) => colSet.add(c.text));

          const rowContainer = group.closest('div[data-field-id]') || group.parentElement;
          const rowText = rowContainer ? rowContainer.innerText : '';
          const rowScore = isGradedPage ? rowText.match(/(\d+)\s*\/\s*(\d+)/) : null;
          const rowFull = rowScore && Number(rowScore[1]) > 0 && rowScore[1] === rowScore[2];

          let rowCorrect = [];
          if (isGradedPage) {
            if (rowFull || gotFullScore) {
              rowCorrect = cols.filter((c) => c.checked).map((c) => c.text);
            } else {
              const caLines = getCorrectSectionLines();
              const matchLine = caLines.find((l) => l.startsWith(rowLabel));
              if (matchLine) {
                const remainder = matchLine.slice(rowLabel.length).replace(/^[:\-\s]+/, '');
                rowCorrect = Array.from(colSet).filter((col) => remainder.includes(col));
              }
            }
          }

          if (rowLabel && cols.length > 0) {
            rows.push({
              label: rowLabel,
              correct: [...new Set(rowCorrect)]
            });
          }
        });

        if (rows.length > 0 && colSet.size > 0) {
          questions.push({
            question: qText,
            type: 'grid-radio',
            columns: Array.from(colSet),
            rows,
            feedback,
            images
          });
          continue;
        }
      }

      // 2. Checkbox Grid
      const checkboxEls = Array.from(item.querySelectorAll('[role="checkbox"]'));
      const cbGridMatches = checkboxEls
        .map((el) => {
          const label = (el.getAttribute('aria-label') || el.getAttribute('data-value') || '').trim();
          const m = label.match(/^(.+?),\s*response for\s+(.+)$/i);
          return m ? { col: m[1].trim(), row: m[2].trim(), checked: el.getAttribute('aria-checked') === 'true' } : null;
        })
        .filter(Boolean);

      if (cbGridMatches.length > 0) {
        const colSet = new Set();
        const rowMap = new Map();
        cbGridMatches.forEach(({ col, row, checked }) => {
          colSet.add(col);
          if (!rowMap.has(row)) rowMap.set(row, []);
          if (checked && gotFullScore) rowMap.get(row).push(col);
        });

        const caLines = getCorrectSectionLines();
        const rows = Array.from(rowMap.entries()).map(([rowLabel, checkedCols]) => {
          let correct = checkedCols;
          if (isGradedPage && correct.length === 0) {
            const matchLine = caLines.find((l) => l.startsWith(rowLabel));
            if (matchLine) {
              const remainder = matchLine.slice(rowLabel.length).replace(/^[:\-\s]+/, '');
              correct = Array.from(colSet).filter((col) => remainder.includes(col));
            }
          }
          return { label: rowLabel, correct: [...new Set(correct)] };
        });

        questions.push({
          question: qText,
          type: 'grid-checkbox',
          columns: Array.from(colSet),
          rows,
          feedback,
          images
        });
        continue;
      }

      // 3. Multiple Choice / Checkboxes
      const optionEls = Array.from(item.querySelectorAll('[role="radio"], [role="checkbox"]'));
      if (optionEls.length > 0) {
        const isMulti = optionEls.some((el) => el.getAttribute('role') === 'checkbox');
        const options = optionEls
          .map((el) => ({
            text: (
              el.getAttribute('data-value') ||
              el.getAttribute('aria-label') ||
              el.closest('label')?.innerText ||
              ''
            ).trim(),
            isChecked: el.getAttribute('aria-checked') === 'true'
          }))
          .filter((o) => o.text);

        if (options.length === 0) continue;

        const uniqueOptions = [...new Set(options.map((o) => o.text))];

        let correct = [];
        if (isGradedPage) {
          if (gotFullScore) {
            correct = [...new Set(options.filter((o) => o.isChecked).map((o) => o.text))];
          } else {
            const caLines = getCorrectSectionLines();
            correct = [...new Set(caLines.filter((l) => uniqueOptions.includes(l)))];
          }
        }

        questions.push({
          question: qText,
          type: isMulti ? 'checkbox' : 'radio',
          options: uniqueOptions,
          correct,
          feedback,
          images
        });
        continue;
      }

      // 4. Dropdown (listbox)
      const listbox = item.querySelector('[role="listbox"]');
      if (listbox) {
        const optEls = Array.from(listbox.querySelectorAll('[role="option"]'));
        const uniqueOptions = [
          ...new Set(
            optEls
              .map((el) => (el.getAttribute('data-value') || el.innerText || '').trim())
              .filter((t) => t && !UI_NOISE_RE.test(t))
          )
        ];
        const selectedEl = optEls.find((el) => el.getAttribute('aria-selected') === 'true');
        const selectedVal = selectedEl
          ? (selectedEl.getAttribute('data-value') || selectedEl.innerText || '').trim()
          : '';

        let correct = [];
        if (isGradedPage) {
          if (gotFullScore && selectedVal && !UI_NOISE_RE.test(selectedVal)) {
            correct = [selectedVal];
          } else {
            const caLines = getCorrectSectionLines();
            correct = [...new Set(caLines.filter((l) => uniqueOptions.length === 0 || uniqueOptions.includes(l)))];
          }
        }

        questions.push({
          question: qText,
          type: uniqueOptions.length > 0 ? 'select' : 'text',
          options: uniqueOptions,
          correct,
          feedback,
          images
        });
        continue;
      }

      // 5. Short Answer / Text / Collapsed Dropdown on viewscore
      const textInput = item.querySelector('input[type="text"], textarea');
      const caLines = getCorrectSectionLines();

      if (textInput || caLines.length > 0 || hasPointSlot) {
        let userAnswer = textInput ? textInput.value.trim() : '';
        if (!userAnswer) {
          const selOpt = item.querySelector('[aria-selected="true"]');
          if (selOpt) {
            const selText = (selOpt.getAttribute('data-value') || selOpt.innerText || '').trim();
            if (selText && !UI_NOISE_RE.test(selText)) userAnswer = selText;
          }
        }
        if (!userAnswer && isGradedPage) {
          const qIdx = lines.indexOf(rawQText);
          if (qIdx !== -1) {
            for (let i = qIdx + 1; i < lines.length; i++) {
              const candidate = lines[i];
              if (CORRECT_RE.test(candidate) || FEEDBACK_RE.test(candidate)) break;
              if (UI_NOISE_RE.test(candidate)) continue;
              userAnswer = candidate;
              break;
            }
          }
        }

        let correct = [];
        if (isGradedPage) {
          if (gotFullScore && userAnswer) {
            correct = [userAnswer];
          } else if (caLines.length > 0) {
            correct = caLines;
          }
        }

        questions.push({
          question: qText,
          type: 'text',
          options: [],
          correct,
          feedback,
          images
        });
        continue;
      }

      // 6. Context Card / Reading Passage
      const bodyLines = lines.filter((l) => l !== rawQText && !UI_NOISE_RE.test(l));
      if (bodyLines.length > 0 || images.length > 0) {
        questions.push({
          question: qText,
          type: 'context',
          body: bodyLines.join('\n'),
          images
        });
      }
    }

    return questions;
  }

  function createFloatingButton(text, bgColor, onClick) {
    const btn = document.createElement('button');
    btn.id = 'gforms-offline-quiz-btn';
    btn.textContent = text;
    Object.assign(btn.style, {
      position: 'fixed',
      bottom: '24px',
      right: '24px',
      zIndex: '99999',
      padding: '12px 18px',
      backgroundColor: bgColor,
      color: '#ffffff',
      border: 'none',
      borderRadius: '8px',
      fontSize: '14px',
      fontWeight: '600',
      fontFamily: 'system-ui, -apple-system, sans-serif',
      boxShadow: '0 4px 12px rgba(0,0,0,0.35)',
      cursor: 'pointer',
      transition: 'opacity 0.15s ease'
    });
    btn.onmouseenter = () => (btn.style.opacity = '0.9');
    btn.onmouseleave = () => (btn.style.opacity = '1');
    btn.onclick = onClick;
    document.body.appendChild(btn);
    return btn;
  }

  function triggerDownload(payload) {
    const html = buildStandaloneHTML(payload);
    const blob = new Blob([html], { type: 'text/html;charset=utf-8' });
    const a = document.createElement('a');
    a.href = URL.createObjectURL(blob);
    a.download =
      payload.meta.title.replace(/[^a-z0-9äöüß\-_ ]/gi, '').trim().replace(/\s+/g, '_') + '.html';
    a.click();
    URL.revokeObjectURL(a.href);
  }

  // --- MODE 1: VIEWFORM (Pre-submit multi-page caching) ---
  async function initViewFormMode() {
    let btn = createFloatingButton('💾 Caching Quiz...', '#455a64', async () => {
      await snapshotCurrentPage();
      const cached = await storageGet(CACHE_KEY);
      if (!cached || !cached.questions || cached.questions.length === 0) {
        alert('No quiz items cached yet.');
        return;
      }
      triggerDownload({
        schemaVersion: 1,
        meta: {
          title: cached.title,
          description: cached.description || '',
          sourceUrl: window.location.href,
          exportedAt: new Date().toISOString(),
          graded: false
        },
        questions: cached.questions
      });
    });

    async function snapshotCurrentPage() {
      const meta = getFormMeta();
      const visible = await scrapeVisibleItems(false);
      if (visible.length === 0) return;

      const existing = (await storageGet(CACHE_KEY)) || {
        title: meta.title,
        description: meta.description,
        questions: [],
        updatedAt: Date.now()
      };

      if (meta.title && meta.title !== 'Offline Quiz') existing.title = meta.title;
      if (meta.description && !existing.description) existing.description = meta.description;

      // Upsert by normalized question text so Back/Next doesn't duplicate
      const map = new Map();
      existing.questions.forEach((q) => map.set(normalizeKey(q.question) + '::' + q.type, q));
      visible.forEach((q) => map.set(normalizeKey(q.question) + '::' + q.type, q));

      existing.questions = Array.from(map.values());
      existing.updatedAt = Date.now();
      await storageSet(CACHE_KEY, existing);
      btn.textContent = '💾 Cached (' + existing.questions.length + ' items) — Download';
    }

    // Initial snapshot after DOM settles
    setTimeout(snapshotCurrentPage, 800);

    // Re-snapshot whenever user clicks Next / Back / Submit
    document.addEventListener('click', (e) => {
      const target = e.target.closest('[role="button"], button, input[type="submit"]');
      if (target && target.id !== 'gforms-offline-quiz-btn') {
        snapshotCurrentPage();
      }
    }, true);

    window.addEventListener('pagehide', () => {
      snapshotCurrentPage();
    });
  }

  // --- MODE 2: FORM RESPONSE (Post-submit confirmation, fallback if no View Score) ---
  async function initFormResponseMode() {
    const cached = await storageGet(CACHE_KEY);
    if (!cached || !cached.questions || cached.questions.length === 0) return;

    createFloatingButton(
      '⬇ Download Cached Quiz (' + cached.questions.length + ' items, Ungraded)',
      '#546e7a',
      () => {
        triggerDownload({
          schemaVersion: 1,
          meta: {
            title: cached.title,
            description: cached.description || '',
            sourceUrl: window.location.href,
            exportedAt: new Date().toISOString(),
            graded: false
          },
          questions: cached.questions
        });
      }
    );
  }

  // --- MODE 3: VIEWSCORE (Graded page + smart merge with pre-submit cache) ---
  function initViewScoreMode() {
    const btn = createFloatingButton('⬇ Download Offline Quiz', '#673ab7', async () => {
      const originalText = btn.textContent;
      btn.textContent = '⏳ Archiving...';
      btn.disabled = true;

      try {
        const meta = getFormMeta();
        const questions = await scrapeVisibleItems(true);

        if (questions.length === 0) {
          alert('No quiz content found on this page.');
          return;
        }

        // Smart merge with pre-submit cache (restores clean Dropdown options & missed images)
        const cached = await storageGet(CACHE_KEY);
        if (cached && Array.isArray(cached.questions)) {
          const cacheByTitle = new Map();
          cached.questions.forEach((cq) => cacheByTitle.set(normalizeKey(cq.question), cq));

          questions.forEach((q) => {
            const match = cacheByTitle.get(normalizeKey(q.question));
            if (!match) return;

            // Restore Dropdown options if viewscore collapsed it to text
            if (q.type === 'text' && match.type === 'select' && match.options && match.options.length > 0) {
              q.type = 'select';
              q.options = match.options;
            }
            // Restore any images that only rendered on viewform
            if ((!q.images || q.images.length === 0) && match.images && match.images.length > 0) {
              q.images = match.images;
            }
          });

          if (!meta.description && cached.description) {
            meta.description = cached.description;
          }
        }

        triggerDownload({
          schemaVersion: 1,
          meta: {
            title: meta.title,
            description: meta.description,
            sourceUrl: window.location.href,
            exportedAt: new Date().toISOString(),
            graded: true
          },
          questions
        });
      } finally {
        btn.textContent = originalText;
        btn.disabled = false;
      }
    });
  }

  if (IS_VIEWSCORE) {
    initViewScoreMode();
  } else if (IS_RESPONSE) {
    initFormResponseMode();
  } else if (IS_VIEWFORM) {
    initViewFormMode();
  }

  function buildStandaloneHTML(payload) {
    const safeTitle = payload.meta.title.replace(/</g, '&lt;');
    const serialized = JSON.stringify(payload).replace(/<\/script>/gi, '<\\/script>');

    return [
      '<!DOCTYPE html>',
      '<html lang="en" data-theme="dark">',
      '<head>',
      '<meta charset="UTF-8">',
      '<meta name="viewport" content="width=device-width, initial-scale=1.0">',
      '<title>' + safeTitle + '</title>',
      '<style>',
      '  :root[data-theme="dark"] {',
      '    color-scheme: dark;',
      '    --bg: #121212; --card: #1e1e1e; --text: #e8eaed; --muted: #9aa0a6;',
      '    --border: #3c4043; --accent: #9575cd; --accent-text: #121212; --hover: #2c2c2c;',
      '    --ok: #81c995; --err: #f28b82; --fb-bg: #262626; --ctx-bg: #1b222c; --ctx-border: #64b5f6;',
      '  }',
      '  :root[data-theme="light"] {',
      '    color-scheme: light;',
      '    --bg: #f8f9fa; --card: #ffffff; --text: #202124; --muted: #5f6368;',
      '    --border: #dadce0; --accent: #673ab7; --accent-text: #ffffff; --hover: #f1f3f4;',
      '    --ok: #1e8e3e; --err: #d93025; --fb-bg: #f1f3f4; --ctx-bg: #eef5fc; --ctx-border: #1976d2;',
      '  }',
      '  body { font-family: system-ui, -apple-system, sans-serif; max-width: 800px; margin: 2rem auto; padding: 0 1rem; background: var(--bg); color: var(--text); line-height: 1.55; }',
      '  header { border-bottom: 3px solid var(--accent); padding-bottom: 0.85rem; margin-bottom: 1.25rem; }',
      '  .header-top { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 0.75rem; }',
      '  h1 { margin: 0; font-size: 1.55rem; }',
      '  .meta-desc { margin-top: 0.5rem; color: var(--muted); white-space: pre-wrap; font-size: 0.95rem; }',
      '  .toolbar { display: flex; gap: 0.45rem; flex-wrap: wrap; margin-top: 0.75rem; }',
      '  .card { background: var(--card); border-radius: 8px; padding: 1.25rem; margin-bottom: 1rem; box-shadow: 0 1px 4px rgba(0,0,0,0.25); border-left: 5px solid transparent; break-inside: avoid; }',
      '  .card.correct { border-left-color: var(--ok); }',
      '  .card.wrong { border-left-color: var(--err); }',
      '  .card.context { background: var(--ctx-bg); border-left-color: var(--ctx-border); }',
      '  .q-title { font-weight: 600; margin-bottom: 0.75rem; white-space: pre-wrap; }',
      '  .ctx-body { white-space: pre-wrap; font-size: 0.95rem; }',
      '  .q-img { max-width: 100%; border-radius: 6px; margin-bottom: 0.75rem; display: block; }',
      '  label { display: flex; align-items: flex-start; gap: 0.55rem; padding: 0.45rem 0.6rem; margin: 0.25rem 0; border-radius: 6px; cursor: pointer; }',
      '  label:hover { background: var(--hover); }',
      '  input[type="text"], select { width: 100%; box-sizing: border-box; padding: 0.6rem 0.75rem; font-size: 1rem; border: 1px solid var(--border); border-radius: 6px; background: var(--bg); color: var(--text); }',
      '  table.grid-table { width: 100%; border-collapse: collapse; margin-top: 0.5rem; font-size: 0.92rem; }',
      '  table.grid-table th, table.grid-table td { border: 1px solid var(--border); padding: 0.5rem; text-align: center; }',
      '  table.grid-table th:first-child, table.grid-table td:first-child { text-align: left; }',
      '  .feedback { display: none; margin-top: 0.85rem; padding: 0.75rem; background: var(--fb-bg); border-radius: 6px; font-size: 0.95rem; white-space: pre-wrap; }',
      '  .answer-key { font-weight: 600; margin-bottom: 0.3rem; }',
      '  .controls { display: flex; flex-wrap: wrap; gap: 0.75rem; align-items: center; margin: 1.5rem 0 2rem; }',
      '  button { background: var(--accent); color: var(--accent-text); border: none; padding: 0.6rem 1.15rem; border-radius: 6px; font-size: 0.92rem; font-weight: 600; cursor: pointer; }',
      '  button.secondary { background: var(--border); color: var(--text); }',
      '  button.small { padding: 0.38rem 0.72rem; font-size: 0.82rem; }',
      '  #score { font-size: 1.15rem; font-weight: 700; margin-left: auto; }',
      '  footer { font-size: 0.8rem; color: var(--muted); border-top: 1px solid var(--border); padding-top: 0.75rem; margin-bottom: 2rem; display: flex; flex-wrap: wrap; justify-content: space-between; gap: 0.5rem; }',
      '  @media print {',
      '    :root[data-theme="dark"], :root[data-theme="light"] {',
      '      --bg: #ffffff; --card: #ffffff; --text: #000000; --muted: #444444;',
      '      --border: #cccccc; --fb-bg: #f5f5f5; --ctx-bg: #f9f9f9;',
      '    }',
      '    body { margin: 0; max-width: 100%; }',
      '    .toolbar, .controls, footer { display: none !important; }',
      '    .card { box-shadow: none; border: 1px solid #ccc; border-left-width: 4px; }',
      '  }',
      '</style>',
      '</head>',
      '<body>',
      '  <header>',
      '    <div class="header-top">',
      '      <h1 id="quiz-title"></h1>',
      '      <button class="secondary small" id="theme-btn" onclick="toggleTheme()">☀ Light Mode</button>',
      '    </div>',
      '    <div id="quiz-desc" class="meta-desc"></div>',
      '    <div class="toolbar">',
      '      <button class="secondary small" onclick="shuffleAndRender()">🔀 Shuffle</button>',
      '      <button class="secondary small" onclick="resetQuiz()">↺ Reset</button>',
      '      <button class="secondary small" id="reveal-btn" onclick="toggleAnswers()">👁 Show Answers</button>',
      '      <button class="secondary small" onclick="exportJSON()">⬇ JSON</button>',
      '      <button class="secondary small" onclick="exportMarkdown()">⬇ Markdown</button>',
      '      <button class="secondary small" onclick="exportAnkiCSV()">⬇ Anki CSV</button>',
      '    </div>',
      '  </header>',
      '  <div id="quiz-container"></div>',
      '  <div class="controls">',
      '    <button onclick="gradeQuiz()">Check Answers</button>',
      '    <button id="retry-missed-btn" class="secondary" style="display:none;" onclick="retryMissed()">Retry Missed Only</button>',
      '    <span id="score"></span>',
      '  </div>',
      '  <footer id="quiz-footer"></footer>',
      '<script id="quiz-data" type="application/json">' + serialized + '</script>',
      '<script>',
      '  const NL = String.fromCharCode(10);',
      '  const archive = JSON.parse(document.getElementById("quiz-data").textContent);',
      '  let activeItems = JSON.parse(JSON.stringify(archive.questions));',
      '  let missedIndices = [];',
      '  let answersRevealed = false;',
      '',
      '  document.getElementById("quiz-title").textContent = archive.meta.title;',
      '  if (archive.meta.description) {',
      '    document.getElementById("quiz-desc").textContent = archive.meta.description;',
      '  }',
      '  const footer = document.getElementById("quiz-footer");',
      '  const dateSpan = document.createElement("span");',
      '  dateSpan.textContent = "Archived: " + new Date(archive.meta.exportedAt).toLocaleString() + (archive.meta.graded === false ? " (Ungraded)" : "");',
      '  footer.appendChild(dateSpan);',
      '',
      '  const container = document.getElementById("quiz-container");',
      '',
      '  function toggleTheme() {',
      '    const root = document.documentElement;',
      '    const isDark = root.getAttribute("data-theme") === "dark";',
      '    root.setAttribute("data-theme", isDark ? "light" : "dark");',
      '    document.getElementById("theme-btn").textContent = isDark ? "🌙 Dark Mode" : "☀ Light Mode";',
      '  }',
      '',
      '  function shuffle(arr) {',
      '    for (let i = arr.length - 1; i > 0; i--) {',
      '      const j = Math.floor(Math.random() * (i + 1));',
      '      [arr[i], arr[j]] = [arr[j], arr[i]];',
      '    }',
      '    return arr;',
      '  }',
      '',
      '  function render() {',
      '    container.textContent = "";',
      '    document.getElementById("score").textContent = "";',
      '    document.getElementById("retry-missed-btn").style.display = "none";',
      '    answersRevealed = false;',
      '    document.getElementById("reveal-btn").textContent = "👁 Show Answers";',
      '',
      '    let qNum = 0;',
      '    activeItems.forEach((q, idx) => {',
      '      const card = document.createElement("div");',
      '      card.className = q.type === "context" ? "card context" : "card";',
      '      card.id = "q-" + idx;',
      '',
      '      const qTitle = document.createElement("div");',
      '      qTitle.className = "q-title";',
      '      if (q.type === "context") {',
      '        qTitle.textContent = q.question;',
      '      } else {',
      '        qNum++;',
      '        qTitle.textContent = qNum + ". " + q.question;',
      '      }',
      '      card.appendChild(qTitle);',
      '',
      '      (q.images || []).forEach((src) => {',
      '        const img = document.createElement("img");',
      '        img.src = src;',
      '        img.className = "q-img";',
      '        card.appendChild(img);',
      '      });',
      '',
      '      if (q.type === "context") {',
      '        if (q.body) {',
      '          const bodyDiv = document.createElement("div");',
      '          bodyDiv.className = "ctx-body";',
      '          bodyDiv.textContent = q.body;',
      '          card.appendChild(bodyDiv);',
      '        }',
      '        container.appendChild(card);',
      '        return;',
      '      }',
      '',
      '      if (q.type === "text") {',
      '        const input = document.createElement("input");',
      '        input.type = "text";',
      '        input.name = "q-" + idx;',
      '        input.placeholder = "Type your answer...";',
      '        card.appendChild(input);',
      '      } else if (q.type === "select") {',
      '        const sel = document.createElement("select");',
      '        sel.name = "q-" + idx;',
      '        const blank = document.createElement("option");',
      '        blank.value = "";',
      '        blank.textContent = "-- Select an answer --";',
      '        sel.appendChild(blank);',
      '        q.options.forEach((opt) => {',
      '          const o = document.createElement("option");',
      '          o.value = opt;',
      '          o.textContent = opt;',
      '          sel.appendChild(o);',
      '        });',
      '        card.appendChild(sel);',
      '      } else if (q.type === "grid-radio" || q.type === "grid-checkbox") {',
      '        const inputType = q.type === "grid-checkbox" ? "checkbox" : "radio";',
      '        const table = document.createElement("table");',
      '        table.className = "grid-table";',
      '        const thead = document.createElement("thead");',
      '        const headRow = document.createElement("tr");',
      '        headRow.appendChild(document.createElement("th"));',
      '        q.columns.forEach((col) => {',
      '          const th = document.createElement("th");',
      '          th.textContent = col;',
      '          headRow.appendChild(th);',
      '        });',
      '        thead.appendChild(headRow);',
      '        table.appendChild(thead);',
      '',
      '        const tbody = document.createElement("tbody");',
      '        q.rows.forEach((row, rIdx) => {',
      '          const tr = document.createElement("tr");',
      '          const labelTd = document.createElement("td");',
      '          labelTd.textContent = row.label;',
      '          tr.appendChild(labelTd);',
      '          q.columns.forEach((col) => {',
      '            const td = document.createElement("td");',
      '            const input = document.createElement("input");',
      '            input.type = inputType;',
      '            input.name = "q-" + idx + "-r-" + rIdx;',
      '            input.value = col;',
      '            td.appendChild(input);',
      '            tr.appendChild(td);',
      '          });',
      '          tbody.appendChild(tr);',
      '        });',
      '        table.appendChild(tbody);',
      '        card.appendChild(table);',
      '      } else {',
      '        q.options.forEach((opt) => {',
      '          const label = document.createElement("label");',
      '          const input = document.createElement("input");',
      '          input.type = q.type;',
      '          input.name = "q-" + idx;',
      '          input.value = opt;',
      '          label.appendChild(input);',
      '          const span = document.createElement("span");',
      '          span.textContent = opt;',
      '          label.appendChild(span);',
      '          card.appendChild(label);',
      '        });',
      '      }',
      '',
      '      const fb = document.createElement("div");',
      '      fb.className = "feedback";',
      '      fb.id = "fb-" + idx;',
      '      card.appendChild(fb);',
      '      container.appendChild(card);',
      '    });',
      '  }',
      '',
      '  function formatCorrectText(q) {',
      '    if (q.type === "grid-radio" || q.type === "grid-checkbox") {',
      '      return q.rows.map((r) => r.label + ": " + (r.correct.join(", ") || "Unknown")).join(" | ");',
      '    }',
      '    return (q.correct && q.correct.length > 0) ? q.correct.join(" / ") : "Unknown";',
      '  }',
      '',
      '  function renderFeedback(fb, q, statusText) {',
      '    fb.textContent = "";',
      '    fb.style.display = "block";',
      '',
      '    const keyDiv = document.createElement("div");',
      '    keyDiv.className = "answer-key";',
      '    keyDiv.textContent = statusText;',
      '    fb.appendChild(keyDiv);',
      '',
      '    if (q.feedback) {',
      '      const notesDiv = document.createElement("div");',
      '      const strong = document.createElement("strong");',
      '      strong.textContent = "Teacher Notes: ";',
      '      notesDiv.appendChild(strong);',
      '      notesDiv.appendChild(document.createTextNode(q.feedback));',
      '      fb.appendChild(notesDiv);',
      '    }',
      '  }',
      '',
      '  function gradeQuiz() {',
      '    let score = 0;',
      '    let totalGradable = 0;',
      '    missedIndices = [];',
      '',
      '    activeItems.forEach((q, idx) => {',
      '      if (q.type === "context") return;',
      '      totalGradable++;',
      '      const card = document.getElementById("q-" + idx);',
      '      const fb = document.getElementById("fb-" + idx);',
      '      let isRight = false;',
      '',
      '      if (q.type === "text") {',
      '        const val = (card.querySelector("input[type=text]")?.value || "").trim().toLowerCase();',
      '        isRight = q.correct.some((c) => c.trim().toLowerCase() === val);',
      '      } else if (q.type === "select") {',
      '        const val = card.querySelector("select")?.value || "";',
      '        isRight = q.correct.includes(val);',
      '      } else if (q.type === "grid-radio" || q.type === "grid-checkbox") {',
      '        isRight = q.rows.every((row, rIdx) => {',
      '          const sel = Array.from(card.querySelectorAll("input[name=\\"q-" + idx + "-r-" + rIdx + "\\"]:checked")).map((i) => i.value);',
      '          return row.correct.length > 0 && sel.length === row.correct.length && sel.every((v) => row.correct.includes(v));',
      '        });',
      '      } else {',
      '        const selected = Array.from(card.querySelectorAll("input:checked")).map((i) => i.value);',
      '        isRight =',
      '          q.correct.length > 0 &&',
      '          selected.length === q.correct.length &&',
      '          selected.every((val) => q.correct.includes(val));',
      '      }',
      '',
      '      card.classList.remove("correct", "wrong");',
      '      card.classList.add(isRight ? "correct" : "wrong");',
      '      if (isRight) score++;',
      '      else missedIndices.push(idx);',
      '',
      '      const status = isRight ? "✅ Correct" : "❌ Correct answer: " + formatCorrectText(q);',
      '      renderFeedback(fb, q, status);',
      '    });',
      '',
      '    document.getElementById("score").textContent = "Score: " + score + " / " + totalGradable;',
      '    document.getElementById("retry-missed-btn").style.display = missedIndices.length > 0 ? "inline-block" : "none";',
      '  }',
      '',
      '  function toggleAnswers() {',
      '    answersRevealed = !answersRevealed;',
      '    document.getElementById("reveal-btn").textContent = answersRevealed ? "🙈 Hide Answers" : "👁 Show Answers";',
      '    activeItems.forEach((q, idx) => {',
      '      if (q.type === "context") return;',
      '      const fb = document.getElementById("fb-" + idx);',
      '      if (answersRevealed) {',
      '        renderFeedback(fb, q, "💡 Answer: " + formatCorrectText(q));',
      '      } else {',
      '        fb.style.display = "none";',
      '      }',
      '    });',
      '  }',
      '',
      '  function retryMissed() {',
      '    activeItems = missedIndices.map((i) => activeItems[i]);',
      '    render();',
      '    window.scrollTo({ top: 0, behavior: "smooth" });',
      '  }',
      '',
      '  function shuffleAndRender() {',
      '    const gradable = JSON.parse(JSON.stringify(archive.questions.filter((q) => q.type !== "context")));',
      '    activeItems = shuffle(gradable);',
      '    activeItems.forEach((q) => {',
      '      if (q.options && q.options.length > 1) q.options = shuffle(q.options);',
      '    });',
      '    render();',
      '  }',
      '',
      '  function resetQuiz() {',
      '    activeItems = JSON.parse(JSON.stringify(archive.questions));',
      '    render();',
      '  }',
      '',
      '  function downloadFile(content, filename, mime) {',
      '    const blob = new Blob([content], { type: mime });',
      '    const a = document.createElement("a");',
      '    a.href = URL.createObjectURL(blob);',
      '    a.download = filename;',
      '    a.click();',
      '    URL.revokeObjectURL(a.href);',
      '  }',
      '',
      '  function safeBaseName() {',
      '    return archive.meta.title.replace(/[^a-z0-9äöüß\\-_ ]/gi, "").trim().replace(/\\s+/g, "_");',
      '  }',
      '',
      '  function exportJSON() {',
      '    downloadFile(JSON.stringify(archive, null, 2), safeBaseName() + ".json", "application/json;charset=utf-8");',
      '  }',
      '',
      '  function exportMarkdown() {',
      '    let md = "# " + archive.meta.title + NL + NL;',
      '    if (archive.meta.description) md += archive.meta.description + NL + NL;',
      '    let n = 0;',
      '    archive.questions.forEach((q) => {',
      '      if (q.type === "context") {',
      '        md += "### " + q.question + NL + (q.body ? q.body + NL + NL : NL);',
      '        return;',
      '      }',
      '      n++;',
      '      md += "**" + n + ". " + q.question + "**" + NL;',
      '      if (q.options && q.options.length) {',
      '        q.options.forEach((o) => { md += "- " + o + NL; });',
      '      }',
      '      md += NL + "> **Answer:** " + formatCorrectText(q) + NL;',
      '      if (q.feedback) md += "> **Teacher Notes:** " + q.feedback.split(NL).join(NL + "> ") + NL;',
      '      md += NL;',
      '    });',
      '    downloadFile(md, safeBaseName() + ".md", "text/markdown;charset=utf-8");',
      '  }',
      '',
      '  function exportAnkiCSV() {',
      '    const esc = (s) => \'"\' + String(s || "").replace(/"/g, \'""\') + \'"\';',
      '    const rows = ["Front,Back"];',
      '    archive.questions.forEach((q) => {',
      '      if (q.type === "context") return;',
      '      const front = q.question + (q.options && q.options.length ? NL + NL + q.options.map((o) => "• " + o).join(NL) : "");',
      '      const back = formatCorrectText(q) + (q.feedback ? NL + NL + "Notes: " + q.feedback : "");',
      '      rows.push(esc(front) + "," + esc(back));',
      '    });',
      '    downloadFile(rows.join(NL), safeBaseName() + "_anki.csv", "text/csv;charset=utf-8");',
      '  }',
      '',
      '  render();',
      '</script>',
      '</body>',
      '</html>'
    ].join('\n');
  }
})();
