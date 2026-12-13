/**
 * lib/gform-parser.js — Headless parser for Google Forms `FB_PUBLIC_LOAD_DATA_`.
 *
 * Used by background.js when the user clicks "Auto-Fetch Pending" / "Fetch Linked Forms"
 * to pre-capture linked Google Forms without opening each tab manually.
 *
 * Note: `viewform` HTML never contains answer keys for graded quizzes, so quizzes
 * captured here are marked `graded: false`. When the user later visits `viewscore`,
 * adapters/google-forms.js automatically upgrades the saved file to `graded: true`.
 *
 * Exposes `globalThis.AnamnesisGFormParser` (and CommonJS `module.exports`).
 */
(function (root) {
  'use strict';

  /**
   * Safely extract and JSON.parse the array assigned to `var FB_PUBLIC_LOAD_DATA_ = [...]`
   * using balanced-bracket scanning (strictly no eval(), AMO-safe).
   */
  function extractPublicLoadDataJson(html) {
    const marker = 'FB_PUBLIC_LOAD_DATA_';
    const idx = html.indexOf(marker);
    if (idx === -1) return null;

    const startBracket = html.indexOf('[', idx);
    if (startBracket === -1) return null;

    let depth = 0;
    let inString = false;
    let escaped = false;

    for (let i = startBracket; i < html.length; i++) {
      const ch = html[i];
      if (inString) {
        if (escaped) {
          escaped = false;
        } else if (ch === '\\') {
          escaped = true;
        } else if (ch === '"') {
          inString = false;
        }
        continue;
      }

      if (ch === '"') {
        inString = true;
      } else if (ch === '[') {
        depth++;
      } else if (ch === ']') {
        depth--;
        if (depth === 0) {
          const jsonStr = html.slice(startBracket, i + 1);
          try {
            return JSON.parse(jsonStr);
          } catch (_) {
            return null;
          }
        }
      }
    }
    return null;
  }

  /**
   * Convert the nested Google Forms `FB_PUBLIC_LOAD_DATA_` array into a
   * SPEC.md v1.0 quiz payload (ungraded).
   *
   * Google Forms internal item type codes (`item[3]`):
   *   0 = Short answer     -> "text"
   *   1 = Paragraph        -> "text"
   *   2 = Multiple choice  -> "radio"
   *   3 = Dropdown         -> "select"
   *   4 = Checkboxes       -> "checkbox"
   *   6 = Title/Desc card  -> "context"
   *   7 = Grid             -> "grid-radio" or "grid-checkbox"
   *   8 = Section break    -> "context"
   *  11 = Standalone image -> "context"
   */
  function parsePublicLoadData(data, metaOverrides) {
    if (!Array.isArray(data) || !Array.isArray(data[1])) return null;

    const Spec = root.AnamnesisSpec || (typeof require === 'function' ? require('./spec.js') : null);
    const formBlock = data[1];
    const description = typeof formBlock[0] === 'string' ? formBlock[0].trim() : '';
    const rawItems = Array.isArray(formBlock[1]) ? formBlock[1] : [];
    const title = (typeof formBlock[8] === 'string' && formBlock[8].trim())
      || (typeof data[3] === 'string' && data[3].trim())
      || (metaOverrides && metaOverrides.title)
      || 'Offline Quiz';

    const questions = [];

    for (const item of rawItems) {
      if (!Array.isArray(item)) continue;
      const itemTitle = typeof item[1] === 'string' ? item[1].trim() : '';
      const itemDesc = typeof item[2] === 'string' ? item[2].trim() : '';
      const itemType = item[3];
      const fieldBlocks = Array.isArray(item[4]) ? item[4] : [];

      // Context cards: title/description (6), section header (8), image block (11)
      if (itemType === 6 || itemType === 8 || itemType === 11) {
        if (itemTitle || itemDesc) {
          questions.push({
            question: itemTitle || (itemType === 11 ? 'Image' : 'Section'),
            type: 'context',
            body: itemDesc,
            images: []
          });
        }
        continue;
      }

      // Grid items (multiple choice grid or checkbox grid)
      if (itemType === 7 && fieldBlocks.length > 0) {
        const colSet = new Set();
        const rows = [];
        let isCheckboxGrid = false;

        for (const rowBlock of fieldBlocks) {
          if (!Array.isArray(rowBlock)) continue;
          const rowLabel = Array.isArray(rowBlock[3]) && rowBlock[3][0]
            ? String(rowBlock[3][0]).trim()
            : '';
          const colDefs = Array.isArray(rowBlock[1]) ? rowBlock[1] : [];
          if (rowBlock[11] && rowBlock[11][0] === 1) {
            isCheckboxGrid = true;
          }
          colDefs.forEach((c) => {
            if (Array.isArray(c) && typeof c[0] === 'string' && c[0].trim()) {
              colSet.add(c[0].trim());
            }
          });
          if (rowLabel) {
            rows.push({ label: rowLabel, correct: [] });
          }
        }

        if (rows.length > 0 && colSet.size > 0) {
          questions.push({
            question: itemTitle,
            type: isCheckboxGrid ? 'grid-checkbox' : 'grid-radio',
            columns: Array.from(colSet),
            rows: rows,
            feedback: '',
            images: []
          });
        }
        continue;
      }

      // Standard question types (radio, checkbox, select, text)
      const firstField = fieldBlocks[0];
      const rawOptions = Array.isArray(firstField) && Array.isArray(firstField[1])
        ? firstField[1]
        : [];
      const options = rawOptions
        .map((opt) => (Array.isArray(opt) && typeof opt[0] === 'string' ? opt[0].trim() : ''))
        .filter(Boolean);

      let mappedType = 'text';
      if (itemType === 2) mappedType = 'radio';
      else if (itemType === 3) mappedType = 'select';
      else if (itemType === 4) mappedType = 'checkbox';
      else if (itemType === 0 || itemType === 1) mappedType = 'text';
      else if (options.length > 0) mappedType = 'radio';

      if (!itemTitle && options.length === 0) continue;

      questions.push({
        question: itemTitle + (itemDesc ? '\n' + itemDesc : ''),
        type: mappedType,
        options: mappedType === 'text' ? [] : [...new Set(options)],
        correct: [],
        feedback: '',
        images: []
      });
    }

    const meta = Object.assign(
      {
        title: title,
        description: description,
        sourcePlatform: 'google-forms',
        sourceUrl: '',
        exportedAt: new Date().toISOString(),
        graded: false
      },
      metaOverrides || {}
    );

    if (Spec && typeof Spec.buildQuizPayload === 'function') {
      return Spec.buildQuizPayload({ meta: meta, questions: questions });
    }
    return { schemaVersion: 1, meta: meta, questions: questions };
  }

  /** Convenience entry point: parse raw Google Forms HTML directly into a quiz payload. */
  function parseGoogleFormHtml(html, metaOverrides) {
    const data = extractPublicLoadDataJson(String(html || ''));
    if (!data) return null;
    return parsePublicLoadData(data, metaOverrides);
  }

  const AnamnesisGFormParser = {
    extractPublicLoadDataJson: extractPublicLoadDataJson,
    parsePublicLoadData: parsePublicLoadData,
    parseGoogleFormHtml: parseGoogleFormHtml
  };

  root.AnamnesisGFormParser = AnamnesisGFormParser;
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = AnamnesisGFormParser;
  }
})(typeof globalThis !== 'undefined' ? globalThis : this);
