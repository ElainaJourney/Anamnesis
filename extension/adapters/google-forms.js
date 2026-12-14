/**
 * adapters/google-forms.js — Content script for Google Forms (`viewform`, `formResponse`, `viewscore`).
 *
 * Automatically injected by manifest.json on `https://docs.google.com/forms/*`.
 * Depends on: lib/spec.js, lib/exporter.js (loaded right before this script).
 *
 * Three operating modes:
 *   1. `viewform`     — Snapshots every page of single/multi-page quizzes into storage.local
 *                       (preserves Dropdown options & images that viewscore collapses).
 *   2. `formResponse` — Post-submit fallback for ungraded forms with no "View score" button.
 *   3. `viewscore`    — Scrapes graded answer keys + teacher feedback, smart-merges with
 *                       the pre-submit cache, and (if bridged to a Thinkific lesson)
 *                       zero-click auto-captures into the course archive.
 */
(function () {
  'use strict';

  // Guard against double injection
  if (document.getElementById('anamnesis-gforms-bar')) return;

  // IMPORTANT (Firefox): Read shared libs from `globalThis` (content-script sandbox),
  // because in Firefox `globalThis !== window` (Xray wrapper).
  const Spec = globalThis.AnamnesisSpec || window.AnamnesisSpec;
  const Events = globalThis.AnamnesisEvents || window.AnamnesisEvents;
  const Exporter = globalThis.AnamnesisExporter || window.AnamnesisExporter;
  if (!Spec || !Exporter) return;

  // ===========================================================================
  // 1. Page Mode Detection & Multi-Language Label Patterns
  // ===========================================================================

  const FORM_ID = Spec.extractGoogleFormId(window.location.href) || 'unknown_form';
  const CACHE_KEY = Spec.STORAGE_KEYS.GFORM_CACHE_PREFIX + FORM_ID;
  const PATH = window.location.pathname;
  const IS_VIEWSCORE = /\/viewscore/i.test(PATH) || /[?&]viewscore=/i.test(window.location.search || '');
  const IS_RESPONSE = !IS_VIEWSCORE && /\/formResponse/i.test(PATH);
  const IS_VIEWFORM = !IS_VIEWSCORE && !IS_RESPONSE && /\/viewform/i.test(PATH);

  // Multi-language Google Forms UI headings (EN, DE, ES, FR, PT, IT, NL)
  const CORRECT_RE = /^(correct answer|correct answers|richtige antwort|richtige antworten|respuesta correcta|respuestas correctas|bonne réponse|bonnes réponses|réponse correcte|resposta correta|respostas corretas|risposta corretta|risposte corrette|juiste antwoord|juiste antwoorden)/i;
  const CORRECT_ICON_RE = /^(correct|richtig|correcto|correcte|correto|corretto|juist)$/i;
  const INCORRECT_ICON_RE = /^(incorrect|wrong|falsch|incorrecto|incorrecte|incorreto|errato|onjuist)$/i;
  const VIEW_SCORE_BTN_RE = /(view\s*score|punktzahl\s*anzeigen|ver\s*puntuaci[oó]n|afficher\s*la\s*note|visualizza\s*punteggio|ver\s*pontua[cç][aã]o|score\s*bekijken)/i;
  const FEEDBACK_RE = /^(feedback|kommentar|comentarios|commentaire|commentaires|comentário|comentários)/i;
  const UI_NOISE_RE = /^(dropdown|choose|auswählen|elegir|choisir|···|\d*\s*\/\s*\d+|\*|required|erforderlich)$/i;

  function normWs(s) {
    return String(s || '').replace(/\s+/g, ' ').trim();
  }

  // ===========================================================================
  // 2. Image Embedding (Base64 Data URIs for 100% Offline Playback)
  // ===========================================================================

  /** Fetch an `<img>` as a Base64 data URI (with a 4s abort timeout), falling back to `<canvas>` or live URL. */
  async function imageToDataURI(imgEl) {
    const src = imgEl.src;
    if (!src || src.startsWith('data:')) return src;
    let timer = null;
    try {
      const controller = typeof AbortController !== 'undefined' ? new AbortController() : null;
      if (controller) {
        timer = setTimeout(() => controller.abort(), 4000);
      }
      const resp = await fetch(
        src,
        controller ? { credentials: 'include', signal: controller.signal } : { credentials: 'include' }
      );
      if (timer) clearTimeout(timer);
      if (!resp.ok) throw new Error('Fetch failed');
      const blob = await resp.blob();
      return await new Promise((resolve, reject) => {
        const reader = new FileReader();
        reader.onloadend = () => resolve(reader.result);
        reader.onerror = reject;
        reader.readAsDataURL(blob);
      });
    } catch (_) {
      if (timer) clearTimeout(timer);
      try {
        const canvas = document.createElement('canvas');
        canvas.width = imgEl.naturalWidth || imgEl.width;
        canvas.height = imgEl.naturalHeight || imgEl.height;
        if (canvas.width > 0 && canvas.height > 0) {
          canvas.getContext('2d').drawImage(imgEl, 0, 0);
          return canvas.toDataURL('image/png');
        }
      } catch (__) {
        // Canvas may be tainted by cross-origin headers; keep original URL
      }
      return src;
    }
  }

  /** Extract all non-SVG images inside a question card as embedded Base64 data URIs. */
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

  // ===========================================================================
  // 3. DOM Scraping (All 7 Question Types + Context/Image Cards)
  // ===========================================================================

  /** Extract the quiz title and optional header description card. */
  function getFormMeta() {
    const headings = Array.from(document.querySelectorAll('[role="heading"]'));
    const titleEl = headings.find((h) => !h.closest('div[role="listitem"]')) || headings[0];
    const title =
      (titleEl && titleEl.innerText ? titleEl.innerText.trim() : '') ||
      document.title.replace(/ - Google Forms$/i, '') ||
      'Offline Quiz';

    let description = '';
    if (titleEl) {
      const closestDiv = titleEl.closest('div[class]');
      const headerCard = closestDiv ? closestDiv.parentElement : null;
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
    return { title: title, description: description };
  }

  /**
   * Scrape all visible `div[role="listitem"]` blocks on the current Google Forms page.
   * When `isGradedPage` is true (`viewscore`), also extracts points, answer keys,
   * and teacher feedback blocks.
   */
  async function scrapeVisibleItems(isGradedPage) {
    const items = Array.from(document.querySelectorAll('div[role="listitem"]'));
    const questions = [];

    for (const item of items) {
      const heading = item.querySelector('[role="heading"]');
      const images = await extractImages(item);

      // Standalone image block without a `[role="heading"]` -> context card
      if (!heading) {
        if (images.length > 0) {
          const imgLines = item.innerText.split('\n').map((l) => l.trim()).filter(Boolean);
          questions.push({
            question: imgLines[0] || 'Image',
            type: 'context',
            body: imgLines.slice(1).join('\n'),
            images: images
          });
        }
        continue;
      }

      const rawQText = heading.innerText.trim();
      const qText = rawQText.replace(/^\d+[.)]\s*/, '').replace(/\s*\*$/, '').trim();
      const blockText = item.innerText;
      const lines = blockText.split('\n').map((l) => l.trim()).filter(Boolean);

      // Score detection on graded `viewscore` pages (e.g. "1/1", "0/1", "0/0", "···/1").
      // Prefer a standalone score line (`^\d+\s*/\s*\d+$`) before falling back to inline text
      // so fractions inside the question prompt (like "1/2") never mask the actual point score.
      const standaloneScoreLine = isGradedPage
        ? lines.find((l) => /^\d+\s*\/\s*\d+$/.test(l))
        : null;
      const scoreMatch = isGradedPage
        ? ((standaloneScoreLine && standaloneScoreLine.match(/(\d+)\s*\/\s*(\d+)/)) ||
            blockText.match(/(\d+)\s*\/\s*(\d+)/))
        : null;
      const hasPointSlot = isGradedPage && (
        Boolean(scoreMatch) ||
        /(?:···|—|-)\s*\/\s*\d+/m.test(blockText) ||
        lines.some((l) => /^\/\d+$/.test(l))
      );

      // Also inspect ARIA status badges (strictly excluding radio/checkbox/option inputs
      // themselves so German option text like "Richtig" / "Falsch" is NEVER mistaken for
      // a Google Forms grading badge!).
      const isGradingBadgeEl = (el) => {
        const role = (el.getAttribute('role') || '').toLowerCase();
        if (role === 'radio' || role === 'checkbox' || role === 'option' || role === 'radiogroup') return false;
        const tag = (el.tagName || '').toLowerCase();
        if (tag === 'input' || tag === 'label' || tag === 'textarea' || tag === 'select') return false;
        return true;
      };
      const ariaLabelsInItem = isGradedPage
        ? Array.from(item.querySelectorAll('[aria-label]'))
            .filter(isGradingBadgeEl)
            .map((el) => (el.getAttribute('aria-label') || '').trim())
        : [];
      const hasCorrectIcon = ariaLabelsInItem.some((lbl) => CORRECT_ICON_RE.test(lbl));
      const hasIncorrectIcon = ariaLabelsInItem.some((lbl) => INCORRECT_ICON_RE.test(lbl));

      const gotFullScore = Boolean(
        isGradedPage && (
          (scoreMatch && Number(scoreMatch[1]) > 0 && scoreMatch[1] === scoreMatch[2]) ||
          (hasCorrectIcon && !hasIncorrectIcon && (!scoreMatch || Number(scoreMatch[2]) === 0))
        )
      );

      // Teacher feedback block (appears after localized "Feedback" heading)
      let feedback = '';
      const fbIndex = isGradedPage ? lines.findIndex((l) => FEEDBACK_RE.test(l)) : -1;
      if (fbIndex !== -1) {
        feedback = lines.slice(fbIndex + 1).join('\n');
      }

      // Lines between "Correct answer" and "Feedback" (shown when user missed the question)
      const getCorrectSectionLines = () => {
        if (!isGradedPage) return [];
        const caIndex = lines.findIndex((l) => CORRECT_RE.test(l));
        if (caIndex === -1) return [];
        const end = fbIndex !== -1 && fbIndex > caIndex ? fbIndex : lines.length;
        const inlineRemainder = lines[caIndex].replace(CORRECT_RE, '').replace(/^[:\-\s]+/, '').trim();
        const following = lines.slice(caIndex + 1, end).filter((l) => !UI_NOISE_RE.test(l));
        return inlineRemainder ? [inlineRemainder].concat(following) : following;
      };

      // --- Type 1: Multiple Choice Grid (multiple labeled radiogroups) ---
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
            rows: rows,
            feedback: feedback,
            images: images
          });
          continue;
        }
      }

      // --- Type 2: Checkbox Grid ("<col>, response for <row>") ---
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
          rows: rows,
          feedback: feedback,
          images: images
        });
        continue;
      }

      // --- Type 3: Multiple Choice (radio) & Multi-Select (checkbox) ---
      const optionEls = Array.from(item.querySelectorAll('[role="radio"], [role="checkbox"]'));
      if (optionEls.length > 0) {
        const isMulti = optionEls.some((el) => el.getAttribute('role') === 'checkbox');
        const options = optionEls
          .map((el) => {
            const parentLabel = el.closest('label');
            const optionRow = parentLabel || el.closest('div[class]');
            const hasOptionCheckmark = Boolean(
              isGradedPage &&
              optionRow &&
              Array.from(optionRow.querySelectorAll('[aria-label]')).some((a) =>
                a !== el &&
                isGradingBadgeEl(a) &&
                CORRECT_ICON_RE.test((a.getAttribute('aria-label') || '').trim())
              )
            );
            return {
              text: (
                el.getAttribute('data-value') ||
                el.getAttribute('aria-label') ||
                (parentLabel ? parentLabel.innerText : '') ||
                ''
              ).trim(),
              isChecked: el.getAttribute('aria-checked') === 'true',
              hasCheckmark: hasOptionCheckmark
            };
          })
          .filter((o) => o.text);

        if (options.length === 0) continue;

        const uniqueOptions = [...new Set(options.map((o) => o.text))];
        // Normalized lookup map so non-breaking spaces / double spaces never break matching
        const optByNorm = new Map();
        uniqueOptions.forEach((opt) => optByNorm.set(normWs(opt).toLowerCase(), opt));

        let correct = [];
        if (isGradedPage) {
          if (gotFullScore) {
            correct = [...new Set(options.filter((o) => o.isChecked).map((o) => o.text))];
          } else {
            const caLines = getCorrectSectionLines();
            correct = [
              ...new Set(
                caLines
                  .map((l) => optByNorm.get(normWs(l).toLowerCase()))
                  .filter(Boolean)
              )
            ];
          }
          // Fallback: if Google Forms placed a green "Correct" checkmark directly on option row(s)
          if (correct.length === 0) {
            correct = [...new Set(options.filter((o) => o.hasCheckmark).map((o) => o.text))];
          }
        }

        questions.push({
          question: qText,
          type: isMulti ? 'checkbox' : 'radio',
          options: uniqueOptions,
          correct: correct,
          feedback: feedback,
          images: images
        });
        continue;
      }

      // --- Type 4: Dropdown (ARIA listbox) ---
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
          correct: correct,
          feedback: feedback,
          images: images
        });
        continue;
      }

      // --- Type 5: Short Answer / Paragraph / Collapsed Dropdown on viewscore ---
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
          correct: correct,
          feedback: feedback,
          images: images
        });
        continue;
      }

      // --- Type 6: Read-Only Context Card / Reading Passage ---
      const bodyLines = lines.filter((l) => l !== rawQText && !UI_NOISE_RE.test(l));
      if (bodyLines.length > 0 || images.length > 0) {
        questions.push({
          question: qText,
          type: 'context',
          body: bodyLines.join('\n'),
          images: images
        });
      }
    }

    return questions;
  }

  // ===========================================================================
  // 4. Smart Cache Merging & Thinkific Bridge Helpers
  // ===========================================================================

  /**
   * Merge `viewscore` items with the cached `viewform` snapshot so Dropdown options
   * (which Google Forms collapses into plain text on viewscore) and images are restored.
   */
  async function mergeWithPreSubmitCache(meta, questions) {
    const cached = await Spec.storageGet(CACHE_KEY);
    if (cached && Array.isArray(cached.questions)) {
      const cacheByTitle = new Map();
      cached.questions.forEach((cq) => cacheByTitle.set(Spec.normalizeQuestionKey(cq.question), cq));

      questions.forEach((q) => {
        const match = cacheByTitle.get(Spec.normalizeQuestionKey(q.question));
        if (!match) return;

        if (q.type === 'text' && match.type === 'select' && match.options && match.options.length > 0) {
          q.type = 'select';
          q.options = match.options;
        }
        if ((!q.images || q.images.length === 0) && match.images && match.images.length > 0) {
          q.images = match.images;
        }
      });

      if (!meta.description && cached.description) {
        meta.description = cached.description;
      }
    }
    return { meta: meta, questions: questions };
  }

  /**
   * Look up which course lesson this Google Form belongs to.
   * Always asks background.js FIRST so `openerTabId` / same-tab navigation ties the form
   * to the EXACT lesson the learner just clicked from (never matching by form title!).
   */
  async function getLinkedBridgeEntry() {
    const res = await Spec.sendRuntimeMessage({
      type: 'RESOLVE_LINK_FOR_FORM',
      formId: FORM_ID,
      url: window.location.href,
      referrer: document.referrer || ''
    });
    if (res && res.ok && res.linkEntry) return res.linkEntry;

    // Fallback to local registry cache if runtime message failed
    const registry = await Spec.getLinkRegistry();
    return registry[FORM_ID] || null;
  }

  /** Build a SPEC v1.0 quiz payload, tagging courseId/lessonId if bridged. */
  function buildPayloadWithLink(meta, questions, graded, linkEntry) {
    return Spec.buildQuizPayload({
      meta: {
        title: meta.title,
        description: meta.description || '',
        courseId: linkEntry ? linkEntry.courseId : undefined,
        lessonId: linkEntry ? linkEntry.moduleId + '/' + linkEntry.lessonId : undefined,
        sourcePlatform: 'google-forms',
        sourceUrl: window.location.href,
        exportedAt: new Date().toISOString(),
        graded: graded
      },
      questions: questions
    });
  }

  /** Persist a captured quiz directly into the bridged Thinkific course archive in background.js. */
  async function saveToLinkedCourse(payload, linkEntry) {
    if (!linkEntry) return { ok: false };
    return Spec.sendRuntimeMessage({
      type: 'CAPTURE_LINKED_QUIZ',
      formId: FORM_ID,
      linkEntry: linkEntry,
      payload: payload
    });
  }

  /**
   * Save a quiz directly into the user's Anamnesis archive folder via background.js:
   *   - Linked to a course: `Downloads/<archiveFolder>/courses/<course>/<module>/<lesson>/quiz_01/quiz.{json,html}`
   *   - Standalone quiz:    `Downloads/<archiveFolder>/quizzes/<Quiz_Title>/quiz.{html,json}`
   *
   * Never silently drops loose files into root Downloads/; if background.js reports an
   * error (e.g., extension was reloaded while this tab stayed open), surfaces the error clearly.
   */
  async function saveQuizToArchive(payload, linkEntry, format) {
    if (linkEntry) {
      const res = await saveToLinkedCourse(payload, linkEntry);
      if (res && res.ok) return res;
      return { ok: false, error: (res && res.error) || 'Could not save into course folder (try refreshing this tab).' };
    }
    const res = await Spec.sendRuntimeMessage({
      type: 'SAVE_STANDALONE_QUIZ',
      payload: payload,
      format: format || 'both'
    });
    if (res && res.ok) return res;
    return { ok: false, error: (res && res.error) || 'Could not save into archive folder (try refreshing this tab).' };
  }

  // ===========================================================================
  // 5. Floating Action Bar UI
  // ===========================================================================

  function createFloatingBar(opts) {
    const bar = document.createElement('div');
    bar.id = 'anamnesis-gforms-bar';
    Object.assign(bar.style, {
      position: 'fixed',
      bottom: '20px',
      right: '20px',
      zIndex: '99999',
      display: 'flex',
      flexDirection: 'column',
      alignItems: 'flex-end',
      gap: '6px',
      fontFamily: 'system-ui, -apple-system, sans-serif'
    });

    // Show linked course/lesson + nested quiz slot above the save buttons when bridged
    let badge = null;
    if (opts.linkEntry) {
      const slotName = String(opts.linkEntry.quizFile || 'quiz_01/quiz.json').split('/')[0];
      badge = document.createElement('div');
      badge.textContent = 'Linked: ' + opts.linkEntry.courseTitle + ' / ' + opts.linkEntry.lessonTitle + ' [' + slotName + ']';
      Object.assign(badge.style, {
        backgroundColor: '#1e1e2e',
        color: '#c7b8ea',
        border: '1px solid #4a3f6b',
        borderRadius: '6px',
        padding: '4px 10px',
        fontSize: '12px',
        fontWeight: '600',
        maxWidth: '340px',
        overflow: 'hidden',
        textOverflow: 'ellipsis',
        whiteSpace: 'nowrap',
        boxShadow: '0 2px 8px rgba(0,0,0,0.3)'
      });
      bar.appendChild(badge);
    }

    const row = document.createElement('div');
    Object.assign(row.style, { display: 'flex', gap: '6px', alignItems: 'center' });

    const primaryBtn = document.createElement('button');
    primaryBtn.id = 'gforms-offline-quiz-btn';
    primaryBtn.textContent = opts.primaryText;
    Object.assign(primaryBtn.style, {
      padding: '11px 16px',
      backgroundColor: opts.bgColor || '#673ab7',
      color: '#ffffff',
      border: 'none',
      borderRadius: '8px',
      fontSize: '13.5px',
      fontWeight: '600',
      boxShadow: '0 4px 12px rgba(0,0,0,0.35)',
      cursor: 'pointer'
    });
    primaryBtn.onclick = opts.onPrimary;
    row.appendChild(primaryBtn);

    let jsonBtn = null;
    if (opts.onJson) {
      jsonBtn = document.createElement('button');
      jsonBtn.textContent = '.quiz.json';
      Object.assign(jsonBtn.style, {
        padding: '11px 12px',
        backgroundColor: '#2c2c38',
        color: '#e8eaed',
        border: '1px solid #4a4a5e',
        borderRadius: '8px',
        fontSize: '12.5px',
        fontWeight: '600',
        boxShadow: '0 4px 12px rgba(0,0,0,0.3)',
        cursor: 'pointer'
      });
      jsonBtn.onclick = opts.onJson;
      row.appendChild(jsonBtn);
    }

    bar.appendChild(row);
    document.body.appendChild(bar);
    return { bar: bar, badge: badge, primaryBtn: primaryBtn, jsonBtn: jsonBtn };
  }

  // ===========================================================================
  // 5B. Live LearningEvent Recording (Streaks & Grades for Desktop App Sync)
  // ===========================================================================

  const START_TS_KEY = 'anamnesis_gf_start_' + FORM_ID;

  function markQuizStarted() {
    try {
      if (!sessionStorage.getItem(START_TS_KEY)) {
        sessionStorage.setItem(START_TS_KEY, String(Date.now()));
      }
    } catch (_) {}
  }

  function consumeQuizDurationSec() {
    try {
      const raw = sessionStorage.getItem(START_TS_KEY);
      if (!raw) return 0;
      const elapsedSec = Math.round((Date.now() - Number(raw)) / 1000);
      return elapsedSec > 0 && elapsedSec < 14400 ? elapsedSec : 0;
    } catch (_) {
      return 0;
    }
  }

  /**
   * Read the learner's overall score & per-question pass/fail evaluations from a
   * graded Google Forms `viewscore` page and send a SPEC v1.1 LearningEvent to
   * background.js (queued locally + synced to the Anamnesis Desktop App).
   *
   * Strictly NEVER called on background auto-submit / snapshot tabs!
   */
  async function recordGoogleFormViewScoreEvent(linkEntry, settings) {
    if (!settings || settings.trackActivityForStreaks === false) return;
    const meta = getFormMeta();
    const durationSec = consumeQuizDurationSec();

    // 1. Parse header total points (e.g. `<span class="nkOYNd">10/12</span>`)
    let pointsEarned = null;
    let pointsPossible = null;
    const totalEl = document.querySelector('.nkOYNd, [class*="totalPoints"]');
    const totalText = totalEl ? (totalEl.innerText || totalEl.textContent || '') : '';
    const totalMatch = totalText.match(/(\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)/);
    if (totalMatch) {
      pointsEarned = Number(totalMatch[1]);
      pointsPossible = Number(totalMatch[2]);
    }

    // 2. Collect per-question pass/fail evaluations from each graded listitem
    const evaluations = [];
    let earnedFallback = 0;
    let possibleFallback = 0;
    let qIdx = 0;

    document.querySelectorAll('div[role="listitem"]').forEach((item) => {
      const heading = item.querySelector('[role="heading"]');
      if (!heading) return;
      const pointEl = item.querySelector('[id^="i.points."], [aria-label*="Points" i]');
      const ptText = pointEl ? (pointEl.innerText || pointEl.textContent || '') : '';
      const m = ptText.match(/(\d+(?:\.\d+)?)\s*\/\s*(\d+(?:\.\d+)?)/);
      if (!m) return;
      qIdx++;
      const got = Number(m[1]);
      const max = Number(m[2]);
      earnedFallback += got;
      possibleFallback += max;
      const passed = max > 0 ? got >= max : got > 0;
      evaluations.push({
        itemId: 'q-' + Spec.padIndex(qIdx, 2),
        outcome: passed ? 'pass' : 'fail',
        fsrsRating: passed ? 3 : 1
      });
    });

    if (pointsPossible == null && possibleFallback > 0) {
      pointsEarned = earnedFallback;
      pointsPossible = possibleFallback;
    }

    const score = (typeof pointsEarned === 'number' && typeof pointsPossible === 'number' && pointsPossible > 0)
      ? pointsEarned / pointsPossible
      : undefined;

    // Deduplicate by Google Forms' unique `viewscore=` attempt token so refreshing the tab never double-counts!
    let attemptToken = '';
    try {
      attemptToken = new URLSearchParams(window.location.search).get('viewscore') || '';
    } catch (_) {}
    const dayKey = Events ? Events.toLocalDayKey(new Date()) : new Date().toISOString().slice(0, 10);
    const dedupeKey = attemptToken
      ? 'gform_viewscore:' + FORM_ID + ':' + attemptToken
      : 'gform_viewscore:' + FORM_ID + ':' + dayKey;

    const quizSlot = linkEntry && linkEntry.quizFile ? linkEntry.quizFile.split('/')[0] : FORM_ID;
    await Spec.sendRuntimeMessage({
      type: 'RECORD_LEARNING_EVENT',
      event: {
        verb: 'completed',
        modality: 'reading',
        target: {
          courseId: linkEntry ? linkEntry.courseId : 'standalone-quizzes',
          lessonId: linkEntry ? (linkEntry.moduleId + '/' + linkEntry.lessonId) : Spec.slugify(meta.title, FORM_ID),
          itemId: quizSlot,
          platform: 'google-forms',
          title: meta.title,
          url: window.location.href
        },
        evaluations: evaluations,
        result: {
          score: score,
          pointsEarned: pointsEarned != null ? pointsEarned : undefined,
          pointsPossible: pointsPossible != null ? pointsPossible : undefined,
          durationSec: durationSec,
          graded: true
        },
        dedupeKey: dedupeKey
      }
    });
  }

  /** Record completion of an ungraded Google Form (no View Score button) so it counts for streaks. */
  async function recordGoogleFormResponseEvent(linkEntry, settings, title) {
    if (!settings || settings.trackActivityForStreaks === false) return;
    const durationSec = consumeQuizDurationSec();
    const dayKey = Events ? Events.toLocalDayKey(new Date()) : new Date().toISOString().slice(0, 10);
    const quizSlot = linkEntry && linkEntry.quizFile ? linkEntry.quizFile.split('/')[0] : FORM_ID;

    await Spec.sendRuntimeMessage({
      type: 'RECORD_LEARNING_EVENT',
      event: {
        verb: 'completed',
        modality: 'reading',
        target: {
          courseId: linkEntry ? linkEntry.courseId : 'standalone-quizzes',
          lessonId: linkEntry ? (linkEntry.moduleId + '/' + linkEntry.lessonId) : Spec.slugify(title || FORM_ID, FORM_ID),
          itemId: quizSlot,
          platform: 'google-forms',
          title: title || 'Google Form',
          url: window.location.href
        },
        result: {
          durationSec: durationSec,
          graded: false
        },
        dedupeKey: 'gform_response:' + FORM_ID + ':' + dayKey
      }
    });
  }

  // ===========================================================================
  // 6. Mode Controllers (viewform / formResponse / viewscore)
  // ===========================================================================

  async function initViewFormMode(linkEntry) {
    async function buildCachedPayload() {
      await snapshotCurrentPage();
      const cached = await Spec.storageGet(CACHE_KEY);
      if (!cached || !cached.questions || cached.questions.length === 0) return null;
      return buildPayloadWithLink(
        { title: cached.title, description: cached.description },
        cached.questions,
        false,
        linkEntry
      );
    }

    const ui = createFloatingBar({
      linkEntry: linkEntry,
      primaryText: 'Caching Quiz...',
      bgColor: '#455a64',
      onPrimary: async () => {
        const payload = await buildCachedPayload();
        if (!payload) {
          alert('No quiz items cached yet.');
          return;
        }
        const res = await saveQuizToArchive(payload, linkEntry, 'both');
        if (res && res.ok) {
          ui.primaryBtn.textContent = linkEntry ? 'Saved to Course Folder!' : 'Saved to Anamnesis Archive!';
        }
      },
      onJson: async () => {
        const payload = await buildCachedPayload();
        if (!payload) {
          alert('No quiz items cached yet.');
          return;
        }
        const res = await saveQuizToArchive(payload, linkEntry, 'json');
        if (res && res.ok) {
          ui.jsonBtn.textContent = 'Saved!';
        }
      }
    });

    async function snapshotCurrentPage() {
      const meta = getFormMeta();
      const visible = await scrapeVisibleItems(false);
      if (visible.length === 0) return;

      const existing = (await Spec.storageGet(CACHE_KEY)) || {
        title: meta.title,
        description: meta.description,
        questions: [],
        updatedAt: Date.now()
      };

      if (meta.title && meta.title !== 'Offline Quiz') existing.title = meta.title;
      if (meta.description && !existing.description) existing.description = meta.description;

      // Upsert by normalized question key so Next/Back pagination never duplicates items
      const map = new Map();
      existing.questions.forEach((q) => map.set(Spec.normalizeQuestionKey(q.question) + '::' + q.type, q));
      visible.forEach((q) => map.set(Spec.normalizeQuestionKey(q.question) + '::' + q.type, q));

      existing.questions = Array.from(map.values());
      existing.updatedAt = Date.now();
      await Spec.storageSet(CACHE_KEY, existing);
      ui.primaryBtn.textContent = 'Cached (' + existing.questions.length + ') — Download HTML';
    }

    setTimeout(snapshotCurrentPage, 800);

    // Re-snapshot whenever the learner clicks Next / Back / Submit
    document.addEventListener('click', (e) => {
      const target = e.target.closest('[role="button"], button, input[type="submit"]');
      if (target && !target.closest('#anamnesis-gforms-bar')) {
        snapshotCurrentPage();
      }
    }, true);

    window.addEventListener('pagehide', () => {
      snapshotCurrentPage();
    });

    return { snapshotCurrentPage: snapshotCurrentPage };
  }

  async function initFormResponseMode(linkEntry, settings, opts) {
    const skipAutoCapture = Boolean(opts && opts.skipAutoCapture);
    const cached = await Spec.storageGet(CACHE_KEY);
    if (!cached || !cached.questions || cached.questions.length === 0) return;

    const payload = buildPayloadWithLink(
      { title: cached.title, description: cached.description },
      cached.questions,
      false,
      linkEntry
    );

    // Detect "View score" button via href OR localized button text so we don't prematurely
    // auto-save an ungraded copy when the learner is about to click "View score".
    const hasViewScoreLink = Boolean(
      document.querySelector('a[href*="viewscore"]') ||
      Array.from(document.querySelectorAll('a, [role="button"], button')).some((el) =>
        !el.closest('#anamnesis-gforms-bar') &&
        VIEW_SCORE_BTN_RE.test((el.innerText || el.getAttribute('aria-label') || '').trim())
      )
    );

    const ui = createFloatingBar({
      linkEntry: linkEntry,
      primaryText: 'Download Cached Quiz (' + cached.questions.length + ', Ungraded)',
      bgColor: '#546e7a',
      onPrimary: async () => {
        const res = await saveQuizToArchive(payload, linkEntry, 'both');
        if (res && res.ok) {
          ui.primaryBtn.textContent = linkEntry ? 'Saved to Course Folder!' : 'Saved to Anamnesis Archive!';
        }
      },
      onJson: async () => {
        const res = await saveQuizToArchive(payload, linkEntry, 'json');
        if (res && res.ok) ui.jsonBtn.textContent = 'Saved!';
      }
    });

    // If linked and there is no "View score" button, auto-capture the ungraded snapshot
    // (skipped when this tab is managed by a background auto-progress job to avoid duplicate writes)
    if (!skipAutoCapture && !hasViewScoreLink) {
      recordGoogleFormResponseEvent(linkEntry, settings, cached.title).catch(() => {});
    }
    if (!skipAutoCapture && linkEntry && settings.autoCaptureLinkedForms && !hasViewScoreLink) {
      const res = await saveToLinkedCourse(payload, linkEntry);
      if (res && res.ok && ui.badge) {
        ui.badge.textContent = 'Saved (Ungraded) -> ' + linkEntry.courseTitle + ' / ' + linkEntry.lessonTitle;
        ui.badge.style.color = '#81c995';
        ui.badge.style.borderColor = '#2e7d32';
      }
    }
  }

  async function initViewScoreMode(linkEntry, settings, opts) {
    const skipAutoCapture = Boolean(opts && opts.skipAutoCapture);
    async function buildGradedPayload() {
      const meta = getFormMeta();
      const questions = await scrapeVisibleItems(true);
      if (questions.length === 0) return null;
      const merged = await mergeWithPreSubmitCache(meta, questions);
      return buildPayloadWithLink(merged.meta, merged.questions, true, linkEntry);
    }

    const ui = createFloatingBar({
      linkEntry: linkEntry,
      primaryText: linkEntry ? 'Save Quiz to Course Folder' : 'Save Quiz to Archive',
      bgColor: '#673ab7',
      onPrimary: async () => {
        ui.primaryBtn.textContent = 'Saving...';
        ui.primaryBtn.disabled = true;
        try {
          // Always scrape the live viewscore DOM freshly on manual click
          const payload = await buildGradedPayload();
          if (!payload) {
            alert('No quiz content found on this page.');
            ui.primaryBtn.textContent = linkEntry ? 'Save Quiz to Course Folder' : 'Save Quiz to Archive';
            return;
          }
          const res = await saveQuizToArchive(payload, linkEntry, 'both');
          if (res && res.ok) {
            ui.primaryBtn.textContent = linkEntry ? 'Saved to Course Folder!' : 'Saved to Anamnesis/quizzes!';
          } else {
            ui.primaryBtn.textContent = 'Save Failed — Refresh Tab';
            alert('Anamnesis could not save into your archive folder:\n' + ((res && res.error) || 'Unknown error'));
          }
        } finally {
          ui.primaryBtn.disabled = false;
        }
      },
      onJson: async () => {
        const payload = await buildGradedPayload();
        if (!payload) {
          alert('No quiz content found on this page.');
          return;
        }
        const res = await saveQuizToArchive(payload, linkEntry, 'json');
        if (res && res.ok) ui.jsonBtn.textContent = 'Saved!';
      }
    });

    // Record live quiz grade + per-question evaluations into the LearningEvent log for streaks & desktop sync
    // (strictly skipped on background auto-progress tabs so only real human attempts count!)
    if (!skipAutoCapture) {
      setTimeout(() => {
        recordGoogleFormViewScoreEvent(linkEntry, settings).catch(() => {});
      }, 650);
    }

    // Zero-click auto-capture into the linked Thinkific course archive on viewscore
    // (skipped when a background auto-progress job owns this tab so it only writes once!)
    if (!skipAutoCapture && linkEntry && settings.autoCaptureLinkedForms) {
      setTimeout(async () => {
        try {
          const payload = await buildGradedPayload();
          if (!payload) return;
          const res = await saveToLinkedCourse(payload, linkEntry);
          if (res && res.ok) {
            const countTag = (typeof res.knownAnswers === 'number' && res.totalGradable > 0)
              ? ' (' + res.knownAnswers + '/' + res.totalGradable + ' answers)'
              : '';
            if (ui.badge) {
              ui.badge.textContent = 'Saved' + countTag + ' -> ' + linkEntry.courseTitle + ' / ' + linkEntry.lessonTitle;
              ui.badge.style.color = '#81c995';
              ui.badge.style.borderColor = '#2e7d32';
            }
            ui.primaryBtn.textContent = 'Saved to Course Folder' + countTag + '!';
          }
        } catch (_) {
          // Non-fatal: manual save buttons remain usable
        }
      }, 900);
    }

    return { buildGradedPayload: buildGradedPayload };
  }

  // ===========================================================================
  // 7. Opt-In Background Auto-Progress (OFF by default; authorized per-tab)
  // ===========================================================================
  //
  // Only runs when the user explicitly enabled `autoSubmitGoogleFormsForAnswers`
  // AND background.js specifically opened THIS tab for background capture.
  // Never runs on tabs opened normally by the learner.

  const NEXT_BTN_RE = /^(next|weiter|siguiente|suivant|avanti|volgende|próximo|proximo)$/i;
  const SUBMIT_BTN_RE = /^(submit|senden|abschicken|enviar|envoyer|invia|verzenden)$/i;
  const ALREADY_RESPONDED_RE = /(already responded|bereits geantwortet|ya respondiste|déjà répondu|già risposto)/i;

  function sleep(ms) {
    return new Promise((r) => setTimeout(r, ms));
  }

  /** Report live auto-progress stage to background.js so the top progress bar shows exact status. */
  function reportAutoStage(stageText) {
    Spec.sendRuntimeMessage({
      type: 'AUTO_PROGRESS_STAGE',
      formId: FORM_ID,
      stage: stageText
    }).catch(() => {});
  }

  /** Click a Google Forms radio/checkbox synchronously (no per-item sleep so background tab timer throttling never stalls!). */
  function clickChoiceSync(el, preferLabel) {
    if (!el) return;
    const target = preferLabel ? (el.closest('label') || el) : el;
    try { target.click(); } catch (_) {}
  }

  /** Set a text/email/number/date/time input safely across Firefox Xray wrappers. */
  function fillTextInputElement(input, value) {
    if (!input || input.disabled || input.readOnly) return;
    try { input.scrollIntoView({ block: 'center' }); } catch (_) {}
    try { input.focus(); } catch (_) {}
    try {
      const proto = input.tagName === 'TEXTAREA'
        ? window.HTMLTextAreaElement.prototype
        : window.HTMLInputElement.prototype;
      const setter = Object.getOwnPropertyDescriptor(proto, 'value')?.set;
      if (setter) {
        setter.call(input, value);
      } else {
        input.value = value;
      }
    } catch (_) {
      try { input.value = value; } catch (__) {}
    }
    try { input.dispatchEvent(new Event('input', { bubbles: true })); } catch (_) {}
    try { input.dispatchEvent(new Event('change', { bubbles: true })); } catch (_) {}
    try { input.blur(); } catch (_) {}
  }

  /** Choose the first real (non-"Choose") option in a Google Forms `[role="listbox"]` dropdown. */
  async function fillDropdownListbox(listbox) {
    if (!listbox) return;
    // Skip if a real option is already selected
    const alreadySelected = Array.from(listbox.querySelectorAll('[role="option"][aria-selected="true"]')).some((opt) => {
      const val = (opt.getAttribute('data-value') || opt.textContent || '').trim();
      return val && !UI_NOISE_RE.test(val);
    });
    if (alreadySelected) return;

    try { listbox.scrollIntoView({ block: 'center' }); } catch (_) {}
    try { listbox.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })); } catch (_) {}
    try { listbox.click(); } catch (_) {}
    await sleep(320);

    // Search open popup options first (preferring non-hidden, non-noise options with a real data-value)
    const allOptions = Array.from(document.querySelectorAll('[role="option"]'));
    const validOptions = allOptions.filter((opt) => {
      const val = (opt.getAttribute('data-value') || opt.textContent || '').trim();
      if (!val || UI_NOISE_RE.test(val)) return false;
      // Ignore options inside an explicitly aria-hidden container
      if (opt.closest('[aria-hidden="true"]')) return false;
      return true;
    });

    // Prefer an option belonging to the open floating menu (outside the listbox) or inside this listbox
    const popupOpt = validOptions.find((opt) => !listbox.contains(opt) && opt.getBoundingClientRect().height > 0);
    const localOpt = validOptions.find((opt) => listbox.contains(opt));
    const chosen = popupOpt || localOpt || validOptions[0];

    if (chosen) {
      try { chosen.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })); } catch (_) {}
      try { chosen.dispatchEvent(new MouseEvent('mouseup', { bubbles: true, cancelable: true })); } catch (_) {}
      try { chosen.click(); } catch (_) {}
      await sleep(220);
    } else {
      // Close dropdown cleanly if nothing matched
      try { document.body.click(); } catch (_) {}
      await sleep(100);
    }
  }

  /**
   * Fill ALL unanswered fields on the current Google Forms page in two fast passes
   * (zero per-question sleeps, avoiding Firefox's 1000ms background-tab timer clamping!).
   *
   * IMPORTANT: Filters `div[role="listitem"]` to TOP-LEVEL question cards only,
   * excluding nested checkbox option wrappers (`<div class="eBFwI" role="listitem">`)
   * so checkboxes are never clicked twice and toggled back off!
   */
  async function fillRequiredFieldsForAutoProgress() {
    // 0. Top-level required inputs outside `div[role="listitem"]` (e.g., Google Forms' "Email *" banner)
    const topInputs = Array.from(
      document.querySelectorAll('input[type="email"], input[required], input[aria-required="true"]')
    );
    for (const inp of topInputs) {
      if (inp.closest('div[role="listitem"]') || inp.closest('#anamnesis-gforms-bar')) continue;
      if (inp.type === 'hidden' || inp.value.trim()) continue;
      const val = inp.type === 'email' ? 'archive@example.com' : (inp.type === 'number' ? '1' : '.');
      fillTextInputElement(inp, val);
    }

    // ONLY top-level question cards — never nested `<div class="eBFwI" role="listitem">` checkbox rows!
    const items = Array.from(document.querySelectorAll('div[role="listitem"]')).filter(
      (el) => !el.parentElement || !el.parentElement.closest('div[role="listitem"]')
    );

    // Run Pass 1 (direct radio/checkbox click), wait ONCE for Wiz state update, then Pass 2
    // (fallback `<label>` click ONLY for any choice that is still unchecked!).
    const listboxesToFill = [];

    for (let pass = 0; pass < 2; pass++) {
      const useLabelFallback = pass === 1;
      let clickedAny = false;

      for (const item of items) {
        try {
          // 1. Multiple-choice & Multiple-Choice Grids (first radio in EACH unanswered radiogroup)
          const radioGroups = Array.from(item.querySelectorAll('[role="radiogroup"]'));
          if (radioGroups.length > 0) {
            for (const group of radioGroups) {
              const already = group.querySelector('[role="radio"][aria-checked="true"]');
              if (!already) {
                const firstRadio = group.querySelector('[role="radio"]');
                if (firstRadio) {
                  clickChoiceSync(firstRadio, useLabelFallback);
                  clickedAny = true;
                }
              }
            }
            continue;
          }

          // 1B. Fallback for radios not wrapped in `[role="radiogroup"]` (e.g. linear scales)
          const looseRadios = Array.from(item.querySelectorAll('[role="radio"]'));
          if (looseRadios.length > 0) {
            const anyRadio = looseRadios.some((r) => r.getAttribute('aria-checked') === 'true');
            if (!anyRadio) {
              clickChoiceSync(looseRadios[0], useLabelFallback);
              clickedAny = true;
            }
            continue;
          }

          // 2. Checkboxes & Checkbox Grids (first checkbox in EACH row `[role="group"]`)
          const checkboxGroups = Array.from(item.querySelectorAll('[role="group"]')).filter(
            (g) => g.querySelector('[role="checkbox"]')
          );
          if (checkboxGroups.length > 0) {
            for (const grp of checkboxGroups) {
              const cbs = Array.from(grp.querySelectorAll('[role="checkbox"]'));
              const anyChecked = cbs.some((cb) => cb.getAttribute('aria-checked') === 'true');
              if (!anyChecked && cbs.length > 0) {
                clickChoiceSync(cbs[0], useLabelFallback);
                clickedAny = true;
              }
            }
            continue;
          }

          const checkboxes = Array.from(item.querySelectorAll('[role="checkbox"]'));
          if (checkboxes.length > 0) {
            const anyChecked = checkboxes.some((cb) => cb.getAttribute('aria-checked') === 'true');
            if (!anyChecked) {
              clickChoiceSync(checkboxes[0], useLabelFallback);
              clickedAny = true;
            }
            continue;
          }

          // 3. Collect dropdown listboxes on Pass 1 (handled sequentially below)
          if (pass === 0) {
            const lbs = Array.from(item.querySelectorAll('[role="listbox"]'));
            if (lbs.length > 0) {
              lbs.forEach((lb) => listboxesToFill.push(lb));
              continue;
            }

            // 4. Text / Email / Number / URL / Date / Time inputs
            const inputs = Array.from(
              item.querySelectorAll(
                'input[type="text"], input[type="email"], input[type="number"], input[type="url"], input[type="date"], input[type="time"], textarea'
              )
            );
            for (const input of inputs) {
              if (input.value && input.value.trim()) continue;
              let placeholderVal = '.';
              if (input.type === 'email') placeholderVal = 'archive@example.com';
              else if (input.type === 'number') placeholderVal = '1';
              else if (input.type === 'url') placeholderVal = 'https://example.com';
              else if (input.type === 'date') placeholderVal = '2026-01-01';
              else if (input.type === 'time') placeholderVal = '12:00';
              fillTextInputElement(input, placeholderVal);
            }
          }
        } catch (_) {
          // Never let one unusual question DOM block the rest of the form
        }
      }

      if (pass === 0 && clickedAny) {
        // Single short beat for Wiz to apply `aria-checked="true"` across all clicked items
        await sleep(250);
      } else {
        break;
      }
    }

    // Handle any dropdowns sequentially (requires opening popup menu)
    for (const lb of listboxesToFill) {
      try {
        await fillDropdownListbox(lb);
      } catch (_) {}
    }
  }

  function findActionButton(regex) {
    const buttons = Array.from(document.querySelectorAll('[role="button"], button, input[type="submit"]'));
    return buttons.find((el) => {
      if (el.closest('#anamnesis-gforms-bar')) return false;
      const label = (el.innerText || el.value || el.getAttribute('aria-label') || '').trim();
      return regex.test(label);
    }) || null;
  }

  /**
   * Strictly READ-ONLY background snapshot mode (`mode === 'snapshot-only'`).
   * Used when background `fetch()` is blocked by CORS, `forms.gle` host permissions,
   * or cookie partitioning. Never fills answers and never clicks Next/Submit!
   */
  async function runReadOnlySnapshot(job) {
    const linkEntry = job && job.linkEntry;
    try {
      await sleep(900);
      let meta = getFormMeta();
      let questions = await scrapeVisibleItems(false);
      // Retry once if Google Forms was still hydrating the question DOM
      if (questions.length === 0) {
        await sleep(900);
        meta = getFormMeta();
        questions = await scrapeVisibleItems(false);
      }

      if (questions.length === 0 || !linkEntry) {
        await Spec.sendRuntimeMessage({
          type: 'AUTO_PROGRESS_COMPLETE',
          formId: FORM_ID,
          status: questions.length === 0 ? 'empty-or-login-required' : 'missing-link'
        });
        return;
      }

      const payload = buildPayloadWithLink(meta, questions, false, linkEntry);
      const saveRes = await saveToLinkedCourse(payload, linkEntry);
      await Spec.sendRuntimeMessage({
        type: 'AUTO_PROGRESS_COMPLETE',
        formId: FORM_ID,
        status: (saveRes && saveRes.ok) ? 'saved-snapshot' : 'save-failed',
        questions: payload.questions.length,
        error: saveRes && saveRes.error
      });
    } catch (err) {
      await Spec.sendRuntimeMessage({
        type: 'AUTO_PROGRESS_COMPLETE',
        formId: FORM_ID,
        status: 'error',
        error: err ? err.message : String(err)
      });
    }
  }

  /**
   * Advance a background-authorized Google Form tab through viewform -> formResponse -> viewscore.
   *
   * Hardened against modern Google Forms (Wiz) quirks:
   *   1. Multi-page `viewform` loops up to 8 pages in case clicking Next transitions via SPA
   *      or requires a second fill pass for newly revealed required inputs.
   *   2. `formResponse` polls up to 5 seconds for the "View score" button/link, supports BOTH
   *      `<a href*="viewscore">` links AND JS `<div role="button">` Wiz buttons (clicking them
   *      directly while `background.js` hands off any child tab opened via `openerTabId`).
   *   3. Never hangs silently — always finishes cleanly with `AUTO_PROGRESS_COMPLETE`.
   */
  async function runAuthorizedAutoProgress(job, modeHandles) {
    const linkEntry = job.linkEntry;

    if (IS_VIEWFORM) {
      // Stop safely if Google Forms reports a single-response form was already taken
      if (ALREADY_RESPONDED_RE.test(document.body.innerText || '')) {
        await Spec.sendRuntimeMessage({
          type: 'AUTO_PROGRESS_COMPLETE',
          formId: FORM_ID,
          status: 'already-responded'
        });
        return;
      }

      // SAFETY CHECK BEFORE TOUCHING ANY INPUT:
      // Never submit placeholder answers to instructor feedback, survey, evaluation, or
      // bug-report forms! Inspect the rendered title, description, link label, AND whether
      // the form is purely ungraded open-ended text/paragraph feedback.
      await sleep(900);
      const initialMeta = getFormMeta();
      const combinedMetaText = [
        initialMeta.title,
        initialMeta.description,
        linkEntry && linkEntry.linkLabel
      ].filter(Boolean).join(' ');

      const hasChoiceInputs = Boolean(
        document.querySelector('div[role="listitem"] [role="radiogroup"], div[role="listitem"] [role="checkbox"], div[role="listitem"] [role="listbox"]')
      );
      const hasParagraphFeedback = Boolean(document.querySelector('div[role="listitem"] textarea'));
      const hasPointMarkers = /\b\d+\s*(?:point|points|pt|pts|punkt|punkte|punto|puntos)\b/i.test(
        document.body.innerText || ''
      );
      const looksLikeUngradedParagraphSurvey = !hasChoiceInputs && hasParagraphFeedback && !hasPointMarkers;

      if (Spec.isFeedbackOrSurveyText(combinedMetaText) || looksLikeUngradedParagraphSurvey) {
        reportAutoStage('Skipped feedback/survey form (never auto-submitted)');
        await Spec.sendRuntimeMessage({
          type: 'AUTO_PROGRESS_COMPLETE',
          formId: FORM_ID,
          status: 'skipped-feedback-form'
        });
        return;
      }

      // Loop up to 8 pages to handle multi-page forms & SPA transitions without hanging
      let stuckSamePageCount = 0;
      for (let pageStep = 0; pageStep < 8; pageStep++) {
        await sleep(pageStep === 0 ? 300 : 800);

        // If a prior click already moved us into formResponse/viewscore via SPA, stop here
        if (/\/(formResponse|viewscore)/i.test(window.location.pathname) || /[?&]viewscore=/i.test(window.location.search || '')) {
          return;
        }

        reportAutoStage('Filling quiz questions (page ' + (pageStep + 1) + ')...');
        if (modeHandles && modeHandles.snapshotCurrentPage) {
          // Bound pre-submit snapshot to 5s so a slow image fetch can never stall auto-progress
          await Promise.race([
            modeHandles.snapshotCurrentPage().catch(() => {}),
            sleep(5000)
          ]);
        }
        await fillRequiredFieldsForAutoProgress();
        await sleep(450);

        const nextBtn = findActionButton(NEXT_BTN_RE);
        const submitBtn = findActionButton(SUBMIT_BTN_RE);
        const targetBtn = nextBtn || submitBtn;

        if (!targetBtn) {
          // Could not find Next/Submit (e.g., login gate); close gracefully
          await Spec.sendRuntimeMessage({
            type: 'AUTO_PROGRESS_COMPLETE',
            formId: FORM_ID,
            status: 'no-submit-button'
          });
          return;
        }

        reportAutoStage(nextBtn ? 'Advancing to next quiz page...' : 'Submitting quiz...');
        const beforeSig = (document.body.innerText || '').slice(0, 400);
        targetBtn.click();

        // Wait up to ~2.2 seconds for either full page navigation (unloads this script)
        // or an in-page SPA transition to the next section
        await sleep(2200);
        const afterSig = (document.body.innerText || '').slice(0, 400);
        if (afterSig === beforeSig) {
          stuckSamePageCount++;
          // Re-run filler once in case a validation alert scrolled/revealed a missed field
          await fillRequiredFieldsForAutoProgress();
          await sleep(350);
          if (submitBtn && !nextBtn) {
            const formEl = document.querySelector('form');
            if (formEl && typeof formEl.requestSubmit === 'function') {
              try {
                formEl.requestSubmit();
              } catch (_) {
                submitBtn.click();
              }
            } else {
              submitBtn.click();
            }
            await sleep(2000);
          }
          // Avoid burning 30+ seconds if custom regex validation blocks placeholder values
          if (stuckSamePageCount >= 2) {
            break;
          }
        } else {
          stuckSamePageCount = 0;
        }
      }

      // If we could not submit (e.g. strict custom validation), save cached snapshot so the quiz isn't lost!
      const cached = await Spec.storageGet(CACHE_KEY);
      if (cached && Array.isArray(cached.questions) && cached.questions.length > 0 && linkEntry) {
        const payload = buildPayloadWithLink(
          { title: cached.title, description: cached.description },
          cached.questions,
          false,
          linkEntry
        );
        await saveToLinkedCourse(payload, linkEntry);
      }
      await Spec.sendRuntimeMessage({
        type: 'AUTO_PROGRESS_COMPLETE',
        formId: FORM_ID,
        status: 'saved-ungraded',
        questions: (cached && cached.questions) ? cached.questions.length : 0
      });
      return;
    }

    if (IS_RESPONSE) {
      reportAutoStage('Opening View Score...');
      const findViewScoreTarget = () => {
        // 1. Direct `<a href*="viewscore">` or element carrying a viewscore URL attribute
        const directLink = document.querySelector('a[href*="viewscore"]');
        if (directLink && directLink.href) {
          return { href: directLink.href, el: directLink };
        }
        const dataLink = document.querySelector('[data-href*="viewscore"], [data-url*="viewscore"]');
        if (dataLink) {
          const url = dataLink.getAttribute('data-href') || dataLink.getAttribute('data-url') || '';
          if (url) return { href: new URL(url, window.location.origin).href, el: dataLink };
        }
        // 2. Match localized "View score" button text (handles Wiz `<div role="button">` too!)
        const btnMatch = Array.from(document.querySelectorAll('a, [role="button"], button')).find((el) =>
          !el.closest('#anamnesis-gforms-bar') &&
          VIEW_SCORE_BTN_RE.test((el.innerText || el.getAttribute('aria-label') || '').trim())
        );
        if (btnMatch) {
          const anchor = btnMatch.tagName === 'A' ? btnMatch : (btnMatch.closest('a') || btnMatch.querySelector('a'));
          return { href: (anchor && anchor.href) ? anchor.href : '', el: btnMatch };
        }
        return null;
      };

      // Check immediately first (0ms), then poll up to 5 times if still rendering
      let target = findViewScoreTarget();
      for (let attempt = 0; !target && attempt < 5; attempt++) {
        await sleep(350);
        target = findViewScoreTarget();
      }

      if (target) {
        if (target.href) {
          // Navigate in this SAME background tab so `tabId` remains authorized for viewscore
          window.location.href = target.href;
          return;
        }
        // Modern Wiz JS button with no `<a href>` — click it directly!
        // If Google Forms opens `viewscore` in a new child tab, background.js's
        // `tabs.onCreated` listener automatically hands off the job to that child tab.
        try {
          if (target.el.hasAttribute && target.el.hasAttribute('target')) {
            target.el.removeAttribute('target');
          }
          target.el.click();
        } catch (_) {}

        // Give Google Forms up to 6 seconds to either navigate this tab or open the child tab.
        // If the child tab handles it, background.js closes this tab automatically!
        await sleep(6000);
      }

      // No View Score button (ungraded form) or click didn't open viewscore: save cached questions & finish
      const cached = await Spec.storageGet(CACHE_KEY);
      let savedCount = 0;
      if (cached && Array.isArray(cached.questions) && cached.questions.length > 0 && linkEntry) {
        const payload = buildPayloadWithLink(
          { title: cached.title, description: cached.description },
          cached.questions,
          false,
          linkEntry
        );
        await saveToLinkedCourse(payload, linkEntry);
        savedCount = payload.questions.length;
      }
      await Spec.sendRuntimeMessage({
        type: 'AUTO_PROGRESS_COMPLETE',
        formId: FORM_ID,
        status: 'saved-ungraded',
        questions: savedCount
      });
      return;
    }

    if (IS_VIEWSCORE) {
      reportAutoStage('Scraping answer key & teacher notes...');
      await sleep(900);
      try {
        let payload = modeHandles && modeHandles.buildGradedPayload
          ? await modeHandles.buildGradedPayload()
          : null;
        // Retry once if Google Forms was still rendering graded items
        if (!payload && modeHandles && modeHandles.buildGradedPayload) {
          await sleep(900);
          payload = await modeHandles.buildGradedPayload();
        }
        if (payload && linkEntry) {
          await saveToLinkedCourse(payload, linkEntry);
        }
        await Spec.sendRuntimeMessage({
          type: 'AUTO_PROGRESS_COMPLETE',
          formId: FORM_ID,
          status: payload ? 'saved-graded' : 'empty',
          questions: payload ? payload.questions.length : 0
        });
      } catch (err) {
        await Spec.sendRuntimeMessage({
          type: 'AUTO_PROGRESS_COMPLETE',
          formId: FORM_ID,
          status: 'error',
          error: err ? err.message : String(err)
        });
      }
    }
  }

  // ===========================================================================
  // 8. Popup Status Messaging & Bootstrap
  // ===========================================================================

  if (Spec.extApi && Spec.extApi.runtime && Spec.extApi.runtime.onMessage) {
    Spec.extApi.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
      if (!msg || !msg.type) return;
      if (msg.type === 'GFORMS_GET_STATUS') {
        getLinkedBridgeEntry().then((linkEntry) => {
          sendResponse({
            ok: true,
            platform: 'google-forms',
            formId: FORM_ID,
            mode: IS_VIEWSCORE ? 'viewscore' : (IS_RESPONSE ? 'formResponse' : 'viewform'),
            title: getFormMeta().title,
            linkEntry: linkEntry
          });
        });
        return true;
      }
    });
  }

  async function bootstrap() {
    const [linkEntry, settings, autoJob] = await Promise.all([
      getLinkedBridgeEntry(),
      Spec.getSettings(),
      Spec.sendRuntimeMessage({ type: 'CHECK_AUTO_PROGRESS_TAB', formId: FORM_ID })
    ]);

    const effectiveLink = (autoJob && autoJob.active && autoJob.linkEntry) || linkEntry;
    const isManagedBackgroundTab = Boolean(autoJob && autoJob.active);
    let modeHandles = null;

    if (IS_VIEWSCORE) {
      modeHandles = await initViewScoreMode(effectiveLink, settings, { skipAutoCapture: isManagedBackgroundTab });
    } else if (IS_RESPONSE) {
      await initFormResponseMode(effectiveLink, settings, { skipAutoCapture: isManagedBackgroundTab });
    } else if (IS_VIEWFORM) {
      if (!isManagedBackgroundTab) markQuizStarted();
      modeHandles = await initViewFormMode(effectiveLink);
    }

    // Handle background-authorized tabs opened by background.js:
    //   1. `snapshot-only`: strictly read-only DOM scrape (never clicks Submit!)
    //   2. `auto-submit`: authorized per-tab by background.js at export time (still works
    //      even after the popup immediately auto-resets the checkbox to OFF!)
    if (autoJob && autoJob.active) {
      if (autoJob.mode === 'snapshot-only') {
        runReadOnlySnapshot(autoJob);
      } else if (autoJob.mode === 'auto-submit') {
        runAuthorizedAutoProgress(autoJob, modeHandles).catch((err) => {
          Spec.sendRuntimeMessage({
            type: 'AUTO_PROGRESS_COMPLETE',
            formId: FORM_ID,
            status: 'error',
            error: err ? err.message : String(err)
          }).catch(() => {});
        });
      }
    }
  }

  bootstrap();
})();
