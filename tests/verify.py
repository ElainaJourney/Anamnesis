#!/usr/bin/env python3
"""Automated verification suite for Anamnesis Firefox Extension v2.0.0.
Uses macOS built-in JavaScriptCore (jsc) + Python + unzip -t (zero external deps).
"""

import json
import os
import re
import subprocess
import sys
import tempfile
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXT_DIR = os.path.join(ROOT, "extension")
JSC = "/System/Library/Frameworks/JavaScriptCore.framework/Versions/A/Helpers/jsc"

passed = 0


def run_test(name, fn):
    global passed
    fn()
    passed += 1
    print(f"PASS: {name}")


def run_jsc(code):
    """Run a JS harness via macOS JavaScriptCore, or Node.js (Linux/Windows CI) with
    a tiny prelude providing JSC's `print()` and global-scope `load()`."""
    use_node = os.environ.get("ANAMNESIS_FORCE_NODE") == "1" or not os.path.exists(JSC)
    if not use_node:
        proc = subprocess.run([JSC, "-e", code], capture_output=True, text=True)
    else:
        prelude = (
            "const vm=require('vm'),fs=require('fs');"
            "globalThis.print=(...a)=>console.log(a.join(' '));"
            "globalThis.load=(p)=>vm.runInThisContext(fs.readFileSync(p,'utf8'),{filename:p});"
            "vm.runInThisContext(fs.readFileSync(process.argv[1],'utf8'),{filename:'harness.js'});"
        )
        with tempfile.NamedTemporaryFile("w", suffix=".js", delete=False, encoding="utf-8") as tf:
            tf.write(code)
            harness_path = tf.name
        try:
            proc = subprocess.run(["node", "-e", prelude, harness_path], capture_output=True, text=True)
        finally:
            os.unlink(harness_path)
    if proc.returncode != 0:
        raise AssertionError(f"JS engine failed:\nSTDOUT:\n{proc.stdout}\nSTDERR:\n{proc.stderr}")
    return proc.stdout.strip()


def test_manifest_and_amo():
    manifest_path = os.path.join(EXT_DIR, "manifest.json")
    with open(manifest_path, "r", encoding="utf-8") as f:
        m = json.load(f)

    assert m["manifest_version"] == 3
    assert m["version"] == "2.1.0"
    gecko = m["browser_specific_settings"]["gecko"]
    assert gecko["id"] == "{1f57706f-8a1e-4dea-b026-f9e2b13c0782}"
    assert gecko["strict_min_version"] == "140.0"
    assert gecko["data_collection_permissions"]["required"] == ["none"]

    for hp in m.get("host_permissions", []):
        assert "<all_urls>" not in hp and hp != "*://*/*", f"Invasive host permission: {hp}"
    assert "http://127.0.0.1:47291/*" in m.get("host_permissions", []), "Missing loopback bridge host permission"

    for perm in ["storage", "activeTab", "scripting", "downloads"]:
        assert perm in m["permissions"], f"Missing permission: {perm}"

    referenced = [
        m["action"]["default_popup"],
        m["sidebar_action"]["default_panel"],
        "import/import.html",
        "import/import.css",
        "import/import.js",
        *m["icons"].values(),
        *m["action"]["default_icon"].values(),
        *m["sidebar_action"]["default_icon"].values(),
        *m["background"]["scripts"],
        *(js for cs in m["content_scripts"] for js in cs["js"]),
    ]
    for rel in referenced:
        full = os.path.join(EXT_DIR, rel)
        assert os.path.exists(full), f"Missing referenced file: {rel}"


def test_all_js_syntax():
    js_files = []
    for dirpath, _, filenames in os.walk(EXT_DIR):
        for fn in filenames:
            if fn.endswith(".js"):
                js_files.append(os.path.join(dirpath, fn))
    assert len(js_files) >= 8
    for path in sorted(js_files):
        # Use new Function() in JSC to syntax-check without executing browser APIs
        with open(path, "r", encoding="utf-8") as f:
            src = f.read()
        code = f"new Function({json.dumps(src)}); print('OK');"
        out = run_jsc(code)
        assert out == "OK", f"Syntax check failed for {path}"


def test_popup_csp():
    for rel in ["popup/popup.html", "sidebar/sidebar.html", "import/import.html"]:
        with open(os.path.join(EXT_DIR, rel), "r", encoding="utf-8") as f:
            html = f.read()
        assert not re.search(r"\son[a-z]+\s*=", html, re.I), f"Inline event handler found in {rel}"
        assert not re.search(r"<script(?![^>]*\bsrc=)[^>]*>", html, re.I), f"Inline <script> found in {rel}"


def test_firefox_sandbox_globalthis_lookup():
    """Verify content scripts read shared libs from globalThis (not only window),
    because in Firefox content scripts globalThis (sandbox) !== window (Xray)."""
    for rel in ["adapters/thinkific.js", "adapters/thinkific-tracker.js", "adapters/google-forms.js", "adapters/khan-academy.js", "popup/popup.js", "sidebar/sidebar.js", "import/import.js"]:
        with open(os.path.join(EXT_DIR, rel), "r", encoding="utf-8") as f:
            src = f.read()
        assert "globalThis.AnamnesisSpec" in src, f"{rel} must read Spec from globalThis"
        assert not re.search(r"=\s*window\.Anamnesis", src), f"{rel} reads window.Anamnesis directly without globalThis"

    # Also verify popup.js & sidebar.js use root-relative `/...` paths in scripting.executeScript
    # (Firefox resolves non-leading-slash paths relative to popup/ or sidebar/!)
    with open(os.path.join(EXT_DIR, "sidebar/sidebar.js"), "r", encoding="utf-8") as f:
        sidebar_src = f.read()
    assert "'/lib/spec.js'" in sidebar_src and "'/adapters/thinkific.js'" in sidebar_src, (
        "sidebar.js executeScript files must start with '/' for Firefox"
    )
    with open(os.path.join(EXT_DIR, "popup/popup.js"), "r", encoding="utf-8") as f:
        popup_src = f.read()
    assert "'/lib/spec.js'" in popup_src and "'/adapters/thinkific.js'" in popup_src, (
        "popup.js executeScript files must start with '/' for Firefox"
    )
    assert "https://forms.gle/*" in popup_src and "permissions.request" in popup_src, (
        "popup.js must request Firefox MV3 host_permissions for forms.gle on user gesture"
    )
    assert "resetAutoSubmitToggleAfterExport" in popup_src, (
        "popup.js must auto-uncheck auto-progress toggle after each export"
    )


def test_spec_exporter_markdown_parser_in_jsc():
    js_harness = f"""
    // Minimal TextEncoder polyfill for JSC CLI if absent
    if (typeof TextEncoder === 'undefined') {{
      globalThis.TextEncoder = function TextEncoder() {{}};
      TextEncoder.prototype.encode = function(str) {{
        const utf8 = unescape(encodeURIComponent(str));
        const arr = new Uint8Array(utf8.length);
        for (let i = 0; i < utf8.length; i++) arr[i] = utf8.charCodeAt(i);
        return arr;
      }};
    }}

    load({json.dumps(os.path.join(EXT_DIR, 'lib/spec.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/events.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/desktop-bridge.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/html-to-md.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/zip.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/exporter.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/gform-parser.js'))});

    function assertEq(a, b, msg) {{
      if (JSON.stringify(a) !== JSON.stringify(b)) {{
        throw new Error((msg || 'Mismatch') + ': got ' + JSON.stringify(a) + ', expected ' + JSON.stringify(b));
      }}
    }}

    const Spec = globalThis.AnamnesisSpec;
    const Md = globalThis.AnamnesisMarkdown;
    const Zip = globalThis.AnamnesisZip;
    const Exp = globalThis.AnamnesisExporter;
    const Parser = globalThis.AnamnesisGFormParser;

    // 1. Spec tests
    assertEq(Spec.slugify('German A2: Brötchen & Straße!'), 'german-a2-brotchen-strasse', 'slugify');
    assertEq(Spec.formatOrderedId(1, 'M1: 👋 Why Gender Matters?'), '01_M1_Why_Gender_Matters', 'formatOrderedId');
    assertEq(
      Spec.formatOrderedId(2, 'M1, L1: ✏️ German® Noun Gender!'),
      '02_M1_L1_German_Noun_Gender',
      'formatOrderedId strips dingbats, trademarks, and commas'
    );
    assertEq(Spec.sanitizeArchiveFolder('/../My Learning/Anamnesis//'), 'My Learning/Anamnesis', 'sanitizeArchiveFolder');
    assertEq(
      Spec.buildArchiveDiskPath('Anamnesis', 'German Foundations', '01_M1/01_Lesson/quiz_01/quiz.json'),
      'Anamnesis/courses/german-foundations/01_M1/01_Lesson/quiz_01/quiz.json',
      'buildArchiveDiskPath'
    );
    assertEq(Spec.DEFAULT_SETTINGS.autoSubmitGoogleFormsForAnswers, false, 'auto-submit must default OFF');
    assertEq(Spec.DEFAULT_SETTINGS.archiveSetupComplete, false, 'onboarding must trigger on first launch');
    assertEq(
      Spec.extractGoogleFormId('https://docs.google.com/forms/d/e/1FAIpQLSfTest123/viewscore?viewscore=abc'),
      '1FAIpQLSfTest123',
      'extractGoogleFormId'
    );
    assertEq(
      Spec.extractGoogleFormId('https://docs.google.com/forms/u/0/d/e/1FAIpQLSfMultiAcct/viewscore?viewscore=xyz'),
      '1FAIpQLSfMultiAcct',
      'extractGoogleFormId with /u/0/'
    );
    assertEq(Spec.extractGoogleFormId('https://forms.gle/ShortKey99'), 'short_ShortKey99', 'short form id');

    const quiz = Spec.buildQuizPayload({{
      meta: {{
        title: 'German <Test> "Quiz"',
        description: 'Line 1\\nLine 2',
        courseId: 'german-a2-mastery',
        lessonId: '01_Noun_Gender/01_Why_Gender_Matters',
        sourcePlatform: 'google-forms',
        sourceUrl: 'https://docs.google.com/forms/d/e/123/viewscore',
        graded: true
      }},
      questions: [
        {{ question: 'Reading Note', type: 'context', body: 'Read carefully.', images: [] }},
        {{
          question: 'Welcher Artikel passt zu "Brötchen"?',
          type: 'radio',
          options: ['der', 'die', 'das'],
          correct: ['das'],
          feedback: 'Line A\\nLine B'
        }}
      ]
    }});

    assertEq(quiz.schemaVersion, 1, 'schemaVersion');
    assertEq(quiz.questions[0].id, 'ctx-01', 'ctx id');
    assertEq(quiz.questions[1].id, 'q-01', 'q id');

    // 1B. Smart answer-key merging across quiz attempts (when a form hides missed answers)
    const attempt1 = Spec.buildQuizPayload({{
      meta: {{ title: 'Merge Quiz', graded: true }},
      questions: [
        {{ question: 'Q1', type: 'radio', options: ['a', 'b'], correct: ['a'], feedback: 'Nice!' }},
        {{ question: 'Q2', type: 'radio', options: ['x', 'y'], correct: [], feedback: '' }}
      ]
    }});
    const attempt2 = Spec.buildQuizPayload({{
      meta: {{ title: 'Merge Quiz', graded: true }},
      questions: [
        {{ question: 'Q1', type: 'radio', options: ['a', 'b'], correct: [], feedback: '' }},
        {{ question: 'Q2', type: 'radio', options: ['x', 'y'], correct: ['y'], feedback: 'Got it!' }}
      ]
    }});
    const mergedQuiz = Spec.mergeQuizPayloads(attempt1, attempt2);
    assertEq(mergedQuiz.questions[0].correct, ['a'], 'merge preserves Q1 answer from attempt 1');
    assertEq(mergedQuiz.questions[0].feedback, 'Nice!', 'merge preserves Q1 feedback');
    assertEq(mergedQuiz.questions[1].correct, ['y'], 'merge adds Q2 answer from attempt 2');
    assertEq(Spec.countKnownAnswers(mergedQuiz), {{ known: 2, total: 2 }}, 'countKnownAnswers');

    // 2. Standalone HTML exporter & embedded JS syntax validation
    const html = Exp.buildStandaloneQuizHTML(quiz);
    const dataMatch = html.match(/<script id="quiz-data" type="application\\/json">([\\s\\S]*?)<\\/script>/);
    if (!dataMatch) throw new Error('Missing quiz-data script');
    const embedded = JSON.parse(dataMatch[1]);
    assertEq(embedded.questions[1].correct, ['das'], 'embedded JSON');

    const scriptMatch = html.match(/<script>([\\s\\S]*?)<\\/script>/);
    if (!scriptMatch) throw new Error('Missing inline player script');
    new Function(scriptMatch[1]); // Must parse cleanly without newline-escape bugs!
    if (!scriptMatch[1].includes('questionHasAnswerKey') || !html.includes('.card.ungraded')) {{
      throw new Error('Standalone quiz HTML must handle unknown answers neutrally without marking wrong');
    }}

    const qMd = Exp.buildQuizMarkdown(quiz);
    if (!qMd.includes('> **Answer:** das')) throw new Error('Quiz markdown missing answer');
    const qCsv = Exp.buildQuizAnkiCSV(quiz);
    if (!qCsv.startsWith('Front,Back\\n')) throw new Error('Anki CSV header wrong');

    // 3. HTML -> Markdown lesson builder (including local Google Forms & image link rewriting)
    const lessonMd = Md.buildLessonMarkdown({{
      title: 'Why Noun Gender Matters',
      courseTitle: 'German A2 Mastery',
      moduleTitle: 'Noun Gender',
      sourceUrl: 'https://courses.example.com/courses/take/german-a2/lessons/12345',
      bodyHtml: '<h2>Key Rule</h2><p>Words ending in <strong>-chen</strong> are <em>neuter</em>. <a href="https://docs.google.com/forms/d/e/1FAIpQLTest/viewform">Take the quiz</a></p><ul><li>das Brötchen</li></ul>',
      urlMap: {{ 'https://docs.google.com/forms/d/e/1FAIpQLTest/viewform': './01_Why_Gender_Matters.quiz.html' }},
      quizzes: [{{ label: 'Lesson Quiz', htmlFile: './01_Why_Gender_Matters.quiz.html', jsonFile: './01_Why_Gender_Matters.quiz.json' }}],
      transcript: 'Hallo Studenten, welcome to German noun gender.',
      resources: [{{ label: 'Gender Rules Sheet', file: './01_Why_Gender_Matters.pdf', url: 'https://courses.example.com/rules.pdf' }}],
      streams: [{{ kind: 'hls', url: 'https://cdn.example.com/video.m3u8', drmProtected: true }}]
    }});
    if (
      !lessonMd.includes('## Key Rule') ||
      !lessonMd.includes('**-chen**') ||
      !lessonMd.includes('[Take the quiz](./01_Why_Gender_Matters.quiz.html)') ||
      !lessonMd.includes('## Video Transcript') ||
      !lessonMd.includes('## Lesson Quizzes') ||
      !lessonMd.includes('[DRM-PROTECTED]')
    ) {{
      throw new Error('Lesson markdown output invalid: ' + lessonMd);
    }}

    // 4. Google Forms FB_PUBLIC_LOAD_DATA_ parser
    const sampleData = [
      null,
      [
        'Form description text',
        [
          [1, 'Reading Passage', 'Read this first.', 6, null],
          [2, 'Welcher Artikel?', '', 2, [[101, [['der'], ['die'], ['das']]]]],
          [3, 'Select all nouns', '', 4, [[102, [['Haus'], ['laufen'], ['Katze']]]]],
          [4, 'Choose verb', '', 3, [[103, [['gehen'], ['sehen']]]]],
          [5, 'Write translation', '', 0, [[104, null]]],
          [
            6, 'Match articles', '', 7,
            [
              [201, [['der'], ['die'], ['das']], 0, ['Tisch'], null, null, null, null, null, null, null, [0]],
              [202, [['der'], ['die'], ['das']], 0, ['Lampe'], null, null, null, null, null, null, null, [0]]
            ]
          ]
        ],
        null, null, null, null, null, null,
        'A2 Grammar Quiz'
      ]
    ];
    const formHtml = '<html><script>var FB_PUBLIC_LOAD_DATA_ = ' + JSON.stringify(sampleData) + ';</script></html>';
    const parsed = Parser.parseGoogleFormHtml(formHtml, {{
      courseId: 'german-a2-mastery',
      lessonId: '01_Noun_Gender/01_Why_Gender_Matters'
    }});
    assertEq(parsed.meta.title, 'A2 Grammar Quiz', 'parsed title');
    assertEq(parsed.questions.length, 6, 'parsed count');
    assertEq(parsed.questions[1].type, 'radio', 'parsed radio');
    assertEq(parsed.questions[2].type, 'checkbox', 'parsed checkbox');
    assertEq(parsed.questions[3].type, 'select', 'parsed select');
    assertEq(parsed.questions[4].type, 'text', 'parsed text');
    assertEq(parsed.questions[5].type, 'grid-radio', 'parsed grid-radio');

    // 5. ZIP binary generation (output hex so Python can verify with zipfile + unzip -t)
    const course = Spec.buildCourseManifest({{
      id: 'german-a2-mastery',
      title: 'German A2 Mastery',
      assets: [{{ type: 'logo', file: 'assets/logo.png', status: 'archived' }}],
      modules: [{{
        id: '01_Noun_Gender',
        title: 'Noun Gender',
        lessons: [{{
          id: '01_Why_Gender_Matters',
          title: 'Why Gender Matters',
          assets: [{{ type: 'notes', file: '01_Why_Gender_Matters.md', status: 'archived' }}]
        }}]
      }}]
    }});
    assertEq(course.assets[0].file, 'assets/logo.png', 'course-level assets preserved');

    // 5B. Standalone offline course navigator (`index.html`) integrity & syntax validation
    const courseHtml = Exp.buildStandaloneCourseHTML(course, {{
      '01_Noun_Gender/01_Why_Gender_Matters': '# Why Gender Matters\\n\\nWords ending in **-chen** are neuter.\\n- [Quiz](./quiz_01/quiz.html)'
    }});
    if (courseHtml.length > 30000) throw new Error('index.html unexpectedly bloated: ' + courseHtml.length);
    const courseDataMatch = courseHtml.match(/<script id="course-data" type="application\\/json">([\\s\\S]*?)<\\/script>/);
    if (!courseDataMatch) throw new Error('Missing course-data script in index.html');
    const embeddedCourseBundle = JSON.parse(courseDataMatch[1]);
    assertEq(embeddedCourseBundle.course.id, 'german-a2-mastery', 'embedded course id');
    const courseScriptMatch = courseHtml.match(/<script>([\\s\\S]*?)<\\/script>/);
    if (!courseScriptMatch) throw new Error('Missing inline script in index.html');
    new Function(courseScriptMatch[1]); // Must parse cleanly without newline-escape bugs!

    // 5C. Pre-flight self-healing manifest reconciliation tests
    const messyManifest = Spec.buildCourseManifest({{
      id: 'german-foundations',
      title: 'German Foundations',
      assets: [{{ type: 'logo', file: 'assets/logo.png', status: 'archived' }}],
      modules: [{{
        id: '02_M1_Noun_Gender',
        title: 'M1: Noun Gender',
        lessons: [
          {{
            id: '02_M1,_L1_What_is_noun_gender',
            title: 'M1, L1: What is noun gender?',
            sourceUrl: 'https://learn.example.com/courses/take/gf/lessons/37123092',
            assets: [
              {{ type: 'notes', file: '02_M1,_L1_What_is_noun_gender.md', status: 'archived' }},
              {{ type: 'image', file: 'assets/img_01.png', externalUrl: 'https://s3.amazonaws.com/556829/course-player-logos/logo.png', status: 'archived' }},
              {{ type: 'quiz', file: 'quiz_02/quiz.json', externalUrl: 'https://docs.google.com/forms/d/e/1FAIpQLSame/viewform', status: 'archived' }}
            ]
          }},
          {{
            id: '02_M1_L1_What_is_noun_gender',
            title: 'M1, L1: What is noun gender?',
            sourceUrl: 'https://learn.example.com/courses/take/gf/lessons/37123092',
            assets: [
              {{ type: 'notes', file: 'lesson.md', status: 'archived' }},
              {{ type: 'video', file: 'video.mp4', status: 'archived' }},
              {{ type: 'quiz', file: 'quiz_03/quiz.json', externalUrl: 'https://docs.google.com/forms/u/0/d/e/1FAIpQLSame/viewscore', status: 'archived' }}
            ]
          }}
        ]
      }}]
    }});
    const rec = Spec.reconcileCourseManifest(messyManifest, {{
      diskPaths: new Set(['02_M1_Noun_Gender/02_M1_L1_What_is_noun_gender/lesson.md']),
      idbPaths: new Set(['02_M1_Noun_Gender/02_M1_L1_What_is_noun_gender/lesson.md']),
      verifyDisk: true
    }});
    assertEq(rec.manifest.modules[0].lessons.length, 1, 'duplicate comma lesson merged');
    assertEq(rec.manifest.modules[0].lessons[0].id, '02_M1_L1_What_is_noun_gender', 'clean lesson ID kept');
    assertEq(rec.manifest.assets[0].status, 'pending', 'missing logo on disk reset to pending');
    const healedAssets = rec.manifest.modules[0].lessons[0].assets;
    if (healedAssets.some((a) => a.file === '02_M1,_L1_What_is_noun_gender.md')) throw new Error('legacy flat md not removed');
    if (healedAssets.some((a) => a.externalUrl && a.externalUrl.includes('course-player-logos'))) throw new Error('stray lesson logo not removed');
    const healedQuizzes = healedAssets.filter((a) => a.type === 'quiz');
    assertEq(healedQuizzes.length, 1, 'duplicate quizzes for same form collapsed');
    const healedVideo = healedAssets.find((a) => a.type === 'video');
    assertEq(healedVideo.status, 'expected', 'deleted video on disk reset to expected');

    // 5C-2. Cross-module synthetic ghost module (`27_Module_27`) collapses into owning real module
    const ghostManifest = Spec.buildCourseManifest({{
      id: 'german-foundations',
      title: 'German Foundations',
      modules: [
        {{
          id: '02_M1_Noun_Gender',
          title: 'M1: Noun Gender',
          lessons: [{{
            id: '02_M1_L1_What_is_noun_gender',
            title: 'M1, L1: What is noun gender?',
            sourceUrl: 'https://learn.example.com/courses/take/gf/lessons/37123092',
            assets: [{{ type: 'notes', file: 'lesson.md', status: 'archived' }}]
          }}]
        }},
        {{
          id: '27_Module_27',
          title: 'Module 27',
          lessons: [{{
            id: '01_Lesson_1',
            title: 'M1, L1: What is noun gender?',
            sourceUrl: 'https://learn.example.com/courses/take/gf/lessons/37123092',
            assets: [{{ type: 'quiz', file: 'quiz_01/quiz.json', sourcePlatform: 'thinkific', status: 'archived' }}]
          }}]
        }}
      ]
    }});
    const healedGhost = Spec.reconcileCourseManifest(ghostManifest, {{
      diskPaths: new Set([
        '02_M1_Noun_Gender/02_M1_L1_What_is_noun_gender/lesson.md',
        '02_M1_Noun_Gender/02_M1_L1_What_is_noun_gender/quiz_01/quiz.json'
      ]),
      idbPaths: new Set(['02_M1_Noun_Gender/02_M1_L1_What_is_noun_gender/lesson.md']),
      verifyDisk: true
    }});
    assertEq(healedGhost.manifest.modules.length, 1, 'ghost module 27_Module_27 collapsed');
    assertEq(healedGhost.manifest.modules[0].id, '02_M1_Noun_Gender', 'real module kept');
    assertEq(
      healedGhost.remappedLessonKeys['27_Module_27/01_Lesson_1'],
      '02_M1_Noun_Gender/02_M1_L1_What_is_noun_gender',
      'ghost lesson key remapped'
    );
    if (!healedGhost.manifest.modules[0].lessons[0].assets.some((a) => a.type === 'quiz' && a.status === 'archived')) {{
      throw new Error('Archived quiz asset from ghost module was not merged back onto real module');
    }}

    // 5D. SPEC v1.1 LearningEvent log, retroactive streaks, and Desktop Bridge protocol tests
    const Ev = globalThis.AnamnesisEvents;
    const Bridge = globalThis.AnamnesisDesktopBridge;
    const e1 = Ev.buildLearningEvent({{
      verb: 'watched',
      modality: 'listening',
      timestamp: new Date(2026, 11, 11, 10, 0, 0).toISOString(),
      target: {{ courseId: 'german-foundations', lessonId: '02_M1/01_L1', platform: 'thinkific' }},
      result: {{ durationSec: 180, positionSec: 180, progress: 0.5 }}
    }});
    const e2 = Ev.buildLearningEvent({{
      verb: 'completed',
      modality: 'reading',
      timestamp: new Date(2026, 11, 12, 11, 0, 0).toISOString(),
      target: {{ courseId: 'german-foundations', lessonId: '02_M1/01_L1', platform: 'thinkific' }},
      result: {{ durationSec: 120 }}
    }});
    const e3 = Ev.buildLearningEvent({{
      verb: 'completed',
      modality: 'reading',
      timestamp: new Date(2026, 11, 13, 14, 0, 0).toISOString(),
      target: {{ courseId: 'german-foundations', lessonId: '02_M1/01_L1', itemId: 'quiz_01', platform: 'google-forms' }},
      evaluations: [{{ itemId: 'q-01', outcome: 'pass', fsrsRating: 3 }}],
      result: {{ score: 0.85, pointsEarned: 10.2, pointsPossible: 12, durationSec: 90, graded: true }}
    }});
    const eRetro = Ev.buildLearningEvent({{
      verb: 'completed',
      modality: 'reading',
      timestamp: new Date(2026, 11, 13, 14, 5, 0).toISOString(),
      target: {{ courseId: 'german-foundations', lessonId: '01_Intro/01_Welcome', platform: 'thinkific' }},
      result: {{ retroactive: true }}
    }});
    const jsonl = Ev.serializeEventsJsonl([e3, e1, e2, eRetro]);
    const reparsed = Ev.parseEventsJsonl(jsonl);
    assertEq(reparsed.length, 4, 'events.jsonl round-trip count');
    const streak = Ev.computeStreakStats(reparsed, new Date(2026, 11, 13, 16, 0, 0));
    assertEq(streak.currentStreak, 3, '3-day consecutive streak');
    assertEq(streak.longestStreak, 3, 'longest streak');
    assertEq(streak.completedLessonsCount, 2, '2 completed lessons including retroactive');
    assertEq(streak.quizCount, 1, '1 graded quiz');
    assertEq(streak.averageQuizScore, 0.85, 'quiz average');
    assertEq(Bridge.sanitizeLoopbackBaseUrl('https://evil.example.com/steal'), 'http://127.0.0.1:47291', 'bridge enforces loopback only');
    assertEq(Bridge.buildEnvelope('PING').protocolVersion, 1, 'bridge protocol version');
    if (typeof Bridge.fetchArchiveHydration !== 'function') {{
      throw new Error('Missing AnamnesisDesktopBridge.fetchArchiveHydration');
    }}
    const zipBytes = Zip.buildZip([
      {{ name: 'german-a2-mastery/course.json', data: JSON.stringify(course, null, 2) }},
      {{ name: 'german-a2-mastery/01_Noun_Gender/01_Brötchen.md', data: '# Brötchen\\nDas Brötchen ist lecker.\\n' }},
      {{ name: 'german-a2-mastery/01_Noun_Gender/02_Sample.pdf', data: new Uint8Array([0x25, 0x50, 0x44, 0x46, 0x2d, 0x31, 0x2e, 0x34]) }}
    ]);
    let hex = '';
    for (let i = 0; i < zipBytes.length; i++) {{
      hex += zipBytes[i].toString(16).padStart(2, '0');
    }}
    // 6. Verify Firefox browser.* Promise API calls never pass a callback arg
    let seenArgs = null;
    globalThis.browser = {{
      runtime: {{
        sendMessage: function() {{
          seenArgs = Array.from(arguments);
          return Promise.resolve({{ ok: true }});
        }}
      }},
      storage: {{
        local: {{
          get: function() {{
            seenArgs = Array.from(arguments);
            return Promise.resolve({{ testKey: 42 }});
          }},
          set: function() {{
            seenArgs = Array.from(arguments);
            return Promise.resolve();
          }}
        }}
      }}
    }};
    // Re-load spec.js with mock Firefox browser global
    load({json.dumps(os.path.join(EXT_DIR, 'lib/spec.js'))});
    if (!globalThis.AnamnesisSpec.isBrowserPromiseApi) {{
      throw new Error('Expected isBrowserPromiseApi to be true when browser global exists');
    }}
    globalThis.AnamnesisSpec.storageGet('testKey');
    if (!seenArgs || seenArgs.length !== 1) {{
      throw new Error('Firefox browser.storage.local.get received unexpected callback arg: ' + (seenArgs && seenArgs.length));
    }}
    globalThis.AnamnesisSpec.sendRuntimeMessage({{ type: 'PING' }});
    if (!seenArgs || seenArgs.length !== 1) {{
      throw new Error('Firefox browser.runtime.sendMessage received unexpected callback arg: ' + (seenArgs && seenArgs.length));
    }}

    print(hex);
    """
    hex_out = run_jsc(js_harness)
    zip_bytes = bytes.fromhex(hex_out)

    with tempfile.NamedTemporaryFile(suffix=".zip", delete=False) as tf:
        tf.write(zip_bytes)
        tmp_path = tf.name

    try:
        # Verify via Python zipfile
        with zipfile.ZipFile(tmp_path, "r") as zf:
            bad = zf.testzip()
            assert bad is None, f"Corrupt ZIP entry: {bad}"
            names = zf.namelist()
            assert "german-a2-mastery/course.json" in names
            assert "german-a2-mastery/01_Noun_Gender/01_Brötchen.md" in names
            assert "german-a2-mastery/01_Noun_Gender/02_Sample.pdf" in names
            assert zf.read("german-a2-mastery/01_Noun_Gender/02_Sample.pdf") == b"%PDF-1.4"

        # Verify via system unzip -t
        proc = subprocess.run(["/usr/bin/unzip", "-t", tmp_path], capture_output=True)
        out_text = proc.stdout.decode("utf-8", errors="replace")
        err_text = proc.stderr.decode("utf-8", errors="replace")
        assert proc.returncode == 0, f"unzip -t failed: {out_text}\n{err_text}"
        assert "No errors detected" in out_text
    finally:
        os.unlink(tmp_path)


def test_import_bundle_in_jsc():
    fixture_path = os.path.join(ROOT, "tests", "fixtures", "thinkific.import-bundle.json")
    with open(fixture_path, encoding="utf-8") as f:
        fixture_json = f.read()

    js_harness = f"""
    load({json.dumps(os.path.join(EXT_DIR, 'lib/spec.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/import_bundle.js'))});

    function assertOk(cond, msg) {{
      if (!cond) throw new Error(msg);
    }}

    const IB = globalThis.AnamnesisImportBundle;
    const fixture = JSON.parse({json.dumps(fixture_json)});

    // Even BEFORE normalizeImportBundle mutates the fixture, exerciseToQuizQuestion must
    // normalise aliases (`radio` -> `choice.single` -> SPEC `radio`) and preserve `id`.
    const qRaw = IB.exerciseToQuizQuestion(fixture.exercises[0]);
    assertOk(qRaw.id === 'ex-gender', 'exercise id preserved');
    assertOk(qRaw.type === 'radio', 'un-normalized radio alias still maps to SPEC radio');
    assertOk(JSON.stringify(qRaw.correct) === JSON.stringify(['das']), 'raw correct preserved');
    assertOk(IB.normalizeKind('word_options') === 'choice.single', 'word_options alias mapped');

    const v = IB.validateImportBundle(fixture);
    assertOk(v.ok, 'fixture should validate: ' + JSON.stringify(v.errors));

    IB.normalizeImportBundle(fixture);
    assertOk(fixture.exercises[0].kind === 'choice.single', 'normalize should map radio -> choice.single');

    const broken = JSON.parse(JSON.stringify(fixture));
    broken.items[0].media = ['missing'];
    const bv = IB.validateImportBundle(broken);
    assertOk(!bv.ok, 'broken bundle should fail validation');

    // Exercise + Activity validation parity with Rust core
    const badInstructor = JSON.parse(JSON.stringify(fixture));
    badInstructor.exercises[0].grading = 'instructor';
    assertOk(!IB.validateImportBundle(badInstructor).ok, 'instructor without grader rejected');

    const badActivity = IB.buildImportBundle({{
      source: {{ platform: 'anamnesis' }},
      collections: [{{ id: 'c1', title: 'C', items: ['act-1'] }}],
      items: [{{
        id: 'act-1',
        kind: 'activity',
        activity: {{
          id: 'q1',
          kind: 'activity.quest',
          scenes: [{{ kind: 'narration', id: 's1', text: 'hi', next: 'dangling' }}]
        }}
      }}]
    }});
    assertOk(!IB.validateImportBundle(badActivity).ok, 'dangling activity scene rejected');

    const validBeatActivity = IB.buildImportBundle({{
      source: {{ platform: 'anamnesis' }},
      collections: [{{ id: 'c1', title: 'C', items: ['act-beat'] }}],
      items: [{{
        id: 'act-beat',
        kind: 'activity',
        activity: {{
          id: 'q-beat',
          kind: 'activity.quest',
          scenes: [
            {{
              kind: 'beat',
              id: 'opening',
              speaker: 'frau-weber',
              line: 'Guten Morgen!',
              anchors: [{{ next: 'end', intent: 'Ask for bread', examples: ['Zwei Brötchen'], button: 'Brötchen, bitte.' }}]
            }},
            {{ kind: 'end', id: 'end' }}
          ]
        }}
      }}]
    }});
    assertOk(IB.validateImportBundle(validBeatActivity).ok, 'valid beat scene passes validation');

    const badBeatActivity = IB.buildImportBundle({{
      source: {{ platform: 'anamnesis' }},
      collections: [{{ id: 'c1', title: 'C', items: ['act-beat-bad'] }}],
      items: [{{
        id: 'act-beat-bad',
        kind: 'activity',
        activity: {{
          id: 'q-beat-bad',
          kind: 'activity.quest',
          scenes: [
            {{ kind: 'beat', id: 'opening', line: 'Hi', anchors: [{{ next: 'ghost', intent: 'go' }}] }}
          ]
        }}
      }}]
    }});
    assertOk(!IB.validateImportBundle(badBeatActivity).ok, 'dangling beat anchor rejected');

    const manifest = IB.importBundleToCourse(fixture);
    assertOk(manifest.id === 'course-german-a1', 'course id');
    assertOk(manifest.modules.length === 1, 'one module');
    assertOk(manifest.modules[0].lessons.length === 1, 'one lesson');
    assertOk(manifest.modules[0].lessons[0].id === 'lesson-noun-gender', 'lesson id matches Rust safe_segment');
    const assets = manifest.modules[0].lessons[0].assets;
    assertOk(assets.some(a => a.type === 'notes'), 'notes asset present');
    assertOk(assets.some(a => a.type === 'video'), 'video asset present');
    assertOk(assets.some(a => a.type === 'quiz'), 'quiz asset present');

    // Multi-module bundle with top-level id/title must not inherit Module 1's id/title
    const multiMod = IB.buildImportBundle({{
      id: 'speedy-a1',
      title: 'SpeedyGerman A1',
      source: {{ platform: 'thinkific' }},
      collections: [
        {{ id: '01_Welcome', title: 'Welcome', items: ['01_Intro'] }},
        {{ id: '02_Pronouns', title: 'Pronouns', items: ['01_Pronouns'] }}
      ],
      items: [
        {{ id: '01_Intro', kind: 'lesson', title: 'Intro', sourceUrl: 'https://x/1' }},
        {{ id: '01_Pronouns', kind: 'lesson', title: 'Pronouns', sourceUrl: 'https://x/2' }}
      ]
    }});
    assertOk(IB.validateImportBundle(multiMod).ok, 'multi-module bundle validates');
    const multiManifest = IB.importBundleToCourse(multiMod);
    assertOk(multiManifest.id === 'speedy-a1', 'top-level bundle id wins');
    assertOk(multiManifest.title === 'SpeedyGerman A1', 'top-level bundle title wins');
    assertOk(multiManifest.modules.length === 2, 'two modules preserved');

    const q = IB.exerciseToQuizQuestion(fixture.exercises[0]);
    assertOk(q.type === 'radio', 'exercise maps to radio question');
    assertOk(JSON.stringify(q.correct) === JSON.stringify(['das']), 'correct answer preserved');

    const exercises = IB.specQuizToExercises({{
      questions: [
        {{ type: 'radio', question: 'Which?', options: ['a', 'b'], correct: ['a'] }},
        {{ type: 'text', question: 'Type it', correct: ['hello'] }}
      ]
    }});
    assertOk(exercises[0].kind === 'choice.single', 'radio -> choice.single');
    assertOk(JSON.stringify(exercises[0].answer.correct) === JSON.stringify(['a']), 'quiz correct preserved');
    assertOk(exercises[1].kind === 'text.short', 'text -> text.short');

    const mixedStreams = [
      {{ kind: 'mp4', url: 'https://x/v1.mp4' }},
      {{ kind: 'captions', url: 'https://x/c1.vtt' }},
      {{ kind: 'mp4', url: 'https://x/v2.mp4' }},
      {{ kind: 'captions', url: 'https://x/c2.vtt' }}
    ].map(IB.streamToMedia);
    assertOk(mixedStreams[0].asset === 'video.mp4', 'first video');
    assertOk(mixedStreams[1].asset === 'video.vtt', 'first caption stays video.vtt even at index 1');
    assertOk(mixedStreams[2].asset === 'video_2.mp4', 'second video numbered');
    assertOk(mixedStreams[3].asset === 'video_2.vtt', 'second caption numbered');

    const mediaDirect = IB.streamToMedia({{ kind: 'mp4', url: 'https://x/v.mp4' }}, 0);
    assertOk(mediaDirect.resolver === 'direct', 'mp4 -> direct');
    const mediaWistia = IB.streamToMedia({{ kind: 'wistia', wistiaId: 'abc', url: 'u' }}, 0);
    assertOk(mediaWistia.resolver === 'wistia', 'wistia -> wistia');
    const mediaHls = IB.streamToMedia({{ kind: 'hls', url: 'u' }}, 0);
    assertOk(mediaHls.resolver === 'hls', 'hls -> hls');

    print('import bundle ok');
    """
    out = run_jsc(js_harness)
    assert out == "import bundle ok", out


def test_version_alignment_and_godot_sdk_parity():
    def read_toml_version(rel_path):
        full = os.path.join(ROOT, rel_path)
        with open(full, "r", encoding="utf-8") as f:
            txt = f.read()
        m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', txt)
        assert m, f"Missing version in {rel_path}"
        return m.group(1)

    with open(os.path.join(ROOT, "desktop/src-tauri/tauri.conf.json"), "r", encoding="utf-8") as f:
        tauri_ver = json.load(f)["version"]
    with open(os.path.join(ROOT, "desktop/package.json"), "r", encoding="utf-8") as f:
        pkg_ver = json.load(f)["version"]
    with open(
        os.path.join(ROOT, "packaging/flatpak/org.anamnesis.desktop.metainfo.xml"),
        "r",
        encoding="utf-8",
    ) as f:
        meta_xml = f.read()
    m_meta = re.search(r'<release\s+version="([^"]+)"', meta_xml)
    assert m_meta, "Missing <release> in metainfo.xml"
    meta_ver = m_meta.group(1)

    versions = {
        "core/Cargo.toml": read_toml_version("core/Cargo.toml"),
        "desktop/src-tauri/Cargo.toml": read_toml_version("desktop/src-tauri/Cargo.toml"),
        "desktop/src-tauri/tauri.conf.json": tauri_ver,
        "desktop/package.json": pkg_ver,
        "packaging/flatpak/org.anamnesis.desktop.metainfo.xml": meta_ver,
    }
    assert len(set(versions.values())) == 1, f"Version mismatch across manifests: {versions}"

    sdk_a = os.path.join(ROOT, "sdk/godot/anamnesis_sdk.gd")
    sdk_b = os.path.join(ROOT, "loci-godot/scripts/anamnesis_sdk.gd")
    with open(sdk_a, "rb") as fa, open(sdk_b, "rb") as fb:
        assert fa.read() == fb.read(), "Godot SDK copies drifted: sync sdk/godot/anamnesis_sdk.gd and loci-godot/scripts/anamnesis_sdk.gd"


def test_cross_browser_packaging():
    pkg_script = os.path.join(ROOT, "packaging/package_extension.py")
    proc = subprocess.run([sys.executable, pkg_script], capture_output=True, text=True)
    assert proc.returncode == 0, f"package_extension.py failed:\n{proc.stdout}\n{proc.stderr}"

    fx_zip = os.path.join(ROOT, "dist-release/anamnesis-firefox-extension-v2.1.0.zip")
    cr_zip = os.path.join(ROOT, "dist-release/anamnesis-chromium-extension-v2.1.0.zip")
    assert os.path.isfile(fx_zip), f"Missing Firefox ZIP: {fx_zip}"
    assert os.path.isfile(cr_zip), f"Missing Chromium ZIP: {cr_zip}"

    with zipfile.ZipFile(fx_zip, "r") as zf:
        names = set(zf.namelist())
        assert "service-worker.js" not in names, "Firefox ZIP should exclude service-worker.js"
        fx_manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
        assert fx_manifest["browser_specific_settings"]["gecko"]["id"] == "{1f57706f-8a1e-4dea-b026-f9e2b13c0782}"
        assert "scripts" in fx_manifest["background"]

    with zipfile.ZipFile(cr_zip, "r") as zf:
        names = set(zf.namelist())
        assert "service-worker.js" in names, "Chromium ZIP must include service-worker.js"
        cr_manifest = json.loads(zf.read("manifest.json").decode("utf-8"))
        assert cr_manifest["background"]["service_worker"] == "service-worker.js"
        assert cr_manifest["side_panel"]["default_path"] == "sidebar/sidebar.html"
        assert "sidePanel" in cr_manifest["permissions"]
        assert "browser_specific_settings" not in cr_manifest
        assert "sidebar_action" not in cr_manifest


def test_reviewer_demo_and_update_manifest():
    demo_root = os.path.join(ROOT, "docs/demo")
    mp4_path = os.path.join(demo_root, "media/sample-lesson.mp4")
    vtt_path = os.path.join(demo_root, "media/sample-lesson.vtt")
    pdf_path = os.path.join(demo_root, "media/field-reference.pdf")
    assert os.path.isfile(mp4_path), f"Missing demo video: {mp4_path}"
    assert os.path.getsize(mp4_path) >= 100 * 1024, (
        f"Demo video too small ({os.path.getsize(mp4_path)} bytes); must be >= 102400 bytes"
    )
    with open(vtt_path, "r", encoding="utf-8") as f:
        assert f.read().startswith("WEBVTT"), "sample-lesson.vtt must start with WEBVTT"
    with open(pdf_path, "rb") as f:
        assert f.read(5) == b"%PDF-", "field-reference.pdf must be a valid PDF"

    api_root = os.path.join(demo_root, "api/course_player/v2")
    for rel in [
        "courses/open-cartography-demo.json",
        "lessons/101.json",
        "quizzes/102.json",
        "lessons/103.json",
    ]:
        p = os.path.join(api_root, rel)
        assert os.path.isfile(p), f"Missing static demo API payload: {p}"
        with open(p, "r", encoding="utf-8") as f:
            payload = json.load(f)
        if rel.endswith("quizzes/102.json"):
            assert len(payload["questions"]) == 3, "Demo quiz must have 3 questions"
        if rel.endswith("lessons/103.json"):
            assert payload["lesson"]["drm_enabled"] is True, "Lesson 103 must declare drm_enabled: true"

    assert os.path.isfile(os.path.join(demo_root, "AMO_REVIEWER_NOTES.md"))

    # Verify update manifest target priority selection (deterministic best payload per OS/arch).
    with tempfile.TemporaryDirectory() as tmpdir:
        for fname in [
            "Anamnesis_1.2.0_amd64.deb",
            "Anamnesis_1.2.0_amd64.AppImage",
            "Anamnesis_1.2.0_aarch64.app.tar.gz",
            "Anamnesis_1.2.0_aarch64.dmg",
            "Anamnesis_1.2.0_x64_en-US.msi",
            "Anamnesis_1.2.0_x64-setup.exe",
        ]:
            with open(os.path.join(tmpdir, fname), "wb") as f:
                f.write(b"fake-installer-" + fname.encode("utf-8"))
        out_json = os.path.join(tmpdir, "latest.json")
        gen_script = os.path.join(ROOT, "packaging/generate_update_manifest.py")
        proc = subprocess.run(
            [sys.executable, gen_script, "v1.2.0", tmpdir, "https://example.invalid/rel", out_json],
            capture_output=True,
            text=True,
            env={**os.environ, "ANAMNESIS_RELEASE_SIGNING_KEY_HEX": ""},
        )
        assert proc.returncode == 0, f"generate_update_manifest.py failed:\n{proc.stderr}"
        with open(out_json, "r", encoding="utf-8") as f:
            manifest = json.load(f)
        assert manifest["version"] == "1.2.0"
        assert manifest["platforms"]["linux-x86_64"]["url"].endswith(".AppImage")
        assert manifest["platforms"]["darwin-aarch64"]["url"].endswith(".dmg")
        assert manifest["platforms"]["windows-x86_64"]["url"].endswith(".exe")
        assert len(manifest["platforms"]["linux-x86_64"]["sha256"]) == 64


def test_thinkific_audio_retry_and_quiz_decoding():
    js_harness = f"""
    load({json.dumps(os.path.join(EXT_DIR, 'lib/spec.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/html-to-md.js'))});

    function assertOk(cond, msg) {{
      if (!cond) throw new Error(msg);
    }}

    const Spec = globalThis.AnamnesisSpec;
    const Md = globalThis.AnamnesisMarkdown;

    // 1. reconcileCourseManifest preserves distinct /audios/<id>, /quizzes/<id>, /pdfs/<id>, /presentations/<id> lessons
    const rawManifest = Spec.buildCourseManifest({{
      id: 'speedy-audio-test',
      title: 'Speedy Audio Test',
      modules: [{{
        id: '01_Unit_1',
        title: 'Unit 1',
        lessons: [
          {{
            id: '01_Audio_A',
            title: 'Dialogue A',
            sourceUrl: 'https://school.example/courses/take/a1/audios/1001-dialogue-a',
            assets: [{{ type: 'audio', file: 'assets/dialogue_a.mp3', status: 'archived' }}]
          }},
          {{
            id: '02_Audio_B',
            title: 'Dialogue B',
            sourceUrl: 'https://school.example/courses/take/a1/audios/1002-dialogue-b',
            assets: [{{ type: 'audio', file: 'assets/dialogue_b.mp3', status: 'archived' }}]
          }},
          {{
            id: '03_Quiz_A',
            title: 'Quiz A',
            sourceUrl: 'https://school.example/courses/take/a1/quizzes/1003-quiz-a',
            assets: [{{ type: 'quiz', file: 'quiz_01/quiz.json', status: 'archived' }}]
          }},
          {{
            id: '04_Slides_A',
            title: 'Slides A',
            sourceUrl: 'https://school.example/courses/take/a1/presentations/1004-slides-a',
            assets: [{{ type: 'pdf', file: 'assets/slides.pdf', status: 'archived' }}]
          }},
          {{
            id: '02_Audio_B_dup',
            title: 'Dialogue B Dup',
            sourceUrl: 'https://school.example/courses/take/a1/audios/1002-dialogue-b?auto_play=true',
            assets: [{{ type: 'notes', file: 'lesson.md', status: 'archived' }}]
          }}
        ]
      }}]
    }});
    const rec = Spec.reconcileCourseManifest(rawManifest, {{ verifyDisk: false }});
    const lessons = rec.manifest.modules[0].lessons;
    assertOk(lessons.length === 4, 'expected 4 deduped lessons, got ' + lessons.length);
    assertOk(lessons[0].assets.some(a => a.type === 'audio' && a.file === 'assets/dialogue_a.mp3'), 'audio_a preserved');
    assertOk(lessons[1].assets.some(a => a.type === 'audio' && a.file === 'assets/dialogue_b.mp3'), 'audio_b preserved');
    assertOk(lessons[1].assets.some(a => a.type === 'notes' && a.file === 'lesson.md'), 'dup audio lesson merged');
    assertOk(rec.stats.mergedDuplicateLessons === 1, 'exactly 1 duplicate audio lesson merged');

    // 2. htmlToMarkdown preserves <audio src="..."> and <audio><source src="..."></audio> with linkMap rewriting
    const md1 = Md.htmlToMarkdown(
      '<p>Listen:</p><audio controls src="https://cdn.example/dl/123?x=1"></audio>',
      {{ linkMap: {{ 'https://cdn.example/dl/123?x=1': './assets/track_01.mp3' }} }}
    );
    assertOk(md1.includes('[🔊 Lesson Audio](./assets/track_01.mp3)'), 'direct audio tag not rewritten: ' + md1);

    const md2 = Md.htmlToMarkdown(
      '<audio controls><source src="https://cdn.example/audio/greet.m4a" type="audio/mp4"></audio>',
      {{ linkMap: {{ 'https://cdn.example/audio/greet.m4a': './assets/greet.m4a' }} }}
    );
    assertOk(md2.includes('[🔊 Lesson Audio](./assets/greet.m4a)'), 'source audio tag not rewritten: ' + md2);

    // 3. reconcileCourseManifest heals false-positive drm-protected Wistia/MP4 video assets
    //    while preserving genuine Widevine/VdoCipher DRM streams.
    const drmManifest = Spec.buildCourseManifest({{
      id: 'drm-heal-test',
      title: 'DRM Heal Test',
      modules: [{{
        id: '01_Unit',
        title: 'Unit 1',
        lessons: [
          {{
            id: '01_False_Pos',
            title: 'Driver License Vocab',
            sourceUrl: 'https://school.example/courses/take/a1/lessons/101',
            assets: [{{
              type: 'video',
              file: 'video.mp4',
              status: 'drm-protected',
              streams: [{{ kind: 'wistia', url: 'https://fast.wistia.net/embed/iframe/abc12345', drmProtected: true }}]
            }}]
          }},
          {{
            id: '02_True_Drm',
            title: 'Protected Video',
            sourceUrl: 'https://school.example/courses/take/a1/lessons/102',
            assets: [{{
              type: 'video',
              file: 'video.mp4',
              status: 'drm-protected',
              streams: [{{ kind: 'dash', url: 'https://demo.invalid/protected/manifest.mpd', drmProtected: true }}]
            }}]
          }},
          {{
            id: '03_Phantom_Drm',
            title: 'Text Only Lesson',
            sourceUrl: 'https://school.example/courses/take/a1/lessons/103',
            assets: [
              {{ type: 'notes', file: 'lesson.md', status: 'archived' }},
              {{ type: 'video', file: 'video.mp4', status: 'drm-protected', streams: [] }}
            ]
          }}
        ]
      }}]
    }});
    const drmRec = Spec.reconcileCourseManifest(drmManifest, {{ verifyDisk: false }});
    const fpAsset = drmRec.manifest.modules[0].lessons[0].assets[0];
    const tpAsset = drmRec.manifest.modules[0].lessons[1].assets[0];
    const phantomAssets = drmRec.manifest.modules[0].lessons[2].assets;
    assertOk(fpAsset.status === 'expected', 'false-positive DRM should heal to expected, got ' + fpAsset.status);
    assertOk(fpAsset.streams[0].drmProtected === false, 'false-positive stream flag should clear');
    assertOk(tpAsset.status === 'drm-protected', 'real DASH/DRM stream with no MP4 must stay drm-protected');
    assertOk(!phantomAssets.some(a => a.type === 'video'), 'phantom empty-stream DRM video must be removed');

    print('thinkific audio/md ok');
    """
    out = run_jsc(js_harness)
    assert out == "thinkific audio/md ok", out

    with open(os.path.join(EXT_DIR, "adapters/thinkific.js"), "r", encoding="utf-8") as f:
        thinkific_src = f.read()
    for needle in [
        "/api/course_player/v2/audios/",
        "/api/course_player/v2/audio/",
        "/api/course_player/v2/audio_files/",
        "/api/course_player/v2/structured_lessons/",
        "/api/course_player/v2/presentations/",
        "inferAudioExtFromHints",
        "inferPdfFromUrlHints",
        "extractPolymorphicId",
        "extractPolymorphicType",
        "isDrmProtectedUrl",
        "fetchThinkificContentPlayHtml",
        "parseRetryAfterMs",
        "checkpointOnly: !isFinal",
        "innerType.includes('audio')",
        "res.isAudio && res.audioUrl",
        "audiosSaved",
    ]:
        assert needle in thinkific_src, f"Missing expected Thinkific safeguard: {needle}"

    # 4. Run real DRM / polymorphic / recursive audio extractor logic from thinkific.js in JSC
    def extract_js_decl(src, marker):
        start = src.index(marker)
        brace_open = src.index("{", start)
        depth = 0
        for idx in range(brace_open, len(src)):
            if src[idx] == "{":
                depth += 1
            elif src[idx] == "}":
                depth -= 1
                if depth == 0:
                    return src[start : idx + 1]
        raise AssertionError(f"Unclosed block for {marker}")

    drm_re_line = next(line for line in thinkific_src.splitlines() if line.strip().startswith("const DRM_URL_RE ="))
    audio_re_line = next(line for line in thinkific_src.splitlines() if line.strip().startswith("const AUDIO_EXT_RE ="))
    stream_pats = extract_js_decl(thinkific_src, "const STREAM_PATTERNS =").replace("{", "")  # unused; build array via lines
    sp_start = thinkific_src.index("const STREAM_PATTERNS = [")
    sp_end = thinkific_src.index("];", sp_start) + 2
    stream_pats_src = thinkific_src[sp_start:sp_end]

    thinkific_fn_harness = f"""
    const window = {{ location: {{ href: 'https://school.example/courses/take/a1/lessons/101' }} }};
    const capturedStreams = new Map();
    {drm_re_line}
    {audio_re_line}
    {stream_pats_src}
    {extract_js_decl(thinkific_src, "function isDrmProtectedUrl(")}
    {extract_js_decl(thinkific_src, "function inferAudioExtFromHints(")}
    {extract_js_decl(thinkific_src, "function inferPdfFromUrlHints(")}
    {extract_js_decl(thinkific_src, "function classifyResourceUrl(")}
    {extract_js_decl(thinkific_src, "function extractPolymorphicId(")}
    {extract_js_decl(thinkific_src, "function extractPolymorphicType(")}
    {extract_js_decl(thinkific_src, "function extractPdfsFromHtmlAndDom(")}
    {extract_js_decl(thinkific_src, "function extractMediaFromApiPayload(")}

    function assertOk(cond, msg) {{
      if (!cond) throw new Error(msg);
    }}

    // A. DRM false-positive checks
    assertOk(!isDrmProtectedUrl('https://cdn.example/video.mp4?X-Amz-Signature=a8dRm9licencecenc00'), 'S3 sig hash must NOT trigger DRM');
    assertOk(!isDrmProtectedUrl('https://school.example/lessons/drivers-license-vocabulary'), 'prose "license" must NOT trigger DRM');
    assertOk(isDrmProtectedUrl('https://cdn.example/widevine/master.m3u8'), 'widevine URL MUST trigger DRM');
    assertOk(isDrmProtectedUrl('https://player.vdocipher.com/v2/embed'), 'vdocipher URL MUST trigger DRM');

    // B. Polymorphic contentable extraction
    assertOk(extractPolymorphicId({{ id: 1, contentable: 998877 }}) === 998877, 'integer contentable ID');
    assertOk(extractPolymorphicId({{ id: 1, contentable: {{ id: 4455, type: 'Audio' }} }}) === 4455, 'object contentable ID');
    assertOk(extractPolymorphicType({{ contentable: {{ id: 4455, type: 'Audio' }} }}) === 'Audio', 'object contentable type');

    // C. Recursive audio extraction (audio_files[], signed_url, origin_filename, S3 query params)
    const samplePayload = {{
      lesson: {{
        title: 'Driver License Dialogue',
        body: '<p>We talk about your driver license and licence innocence.</p>',
        protected: true
      }},
      audio_files: [
        {{
          origin_filename: 'dialogue_01.mp3',
          signed_url: 'https://s3.example/blob/abc123?response-content-disposition=attachment%3B%20filename%3D%22dialogue_01.mp3%22&X-Amz-Signature=deadbeefdrm01'
        }}
      ],
      blocks: [
        {{
          type: 'audio',
          title: 'Pronunciation Drill',
          url: 'https://s3.example/opaque/999?response-content-type=audio%2Fmpeg'
        }}
      ]
    }};
    const extracted = extractPdfsFromHtmlAndDom('', null, 'https://school.example/courses/take/a1/audios/99', samplePayload);
    assertOk(extracted.length === 2, 'expected 2 extracted audio assets, got ' + extracted.length);
    assertOk(extracted.every(x => x.kind === 'audio' && x.ext === 'mp3'), 'both assets must be mp3 audio: ' + JSON.stringify(extracted));

    const media = extractMediaFromApiPayload(samplePayload, 'https://school.example/courses/take/a1/audios/99');
    assertOk(media.drmProtected === false, 'prose "license" / "protected": true / S3 signature MUST NOT set drmProtected');

    // D. Demo Lesson 103 explicit `"drm_enabled": true` MUST still flag DRM!
    const drmLesson = extractMediaFromApiPayload({{ lesson: {{ drm_enabled: true }} }}, 'https://school.example/courses/take/demo/lessons/103');
    assertOk(drmLesson.drmProtected === true, 'explicit drm_enabled: true must still set drmProtected');

    print('thinkific real-fn ok');
    """
    fn_out = run_jsc(thinkific_fn_harness)
    assert fn_out == "thinkific real-fn ok", fn_out

    with open(os.path.join(EXT_DIR, "adapters/thinkific-tracker.js"), "r", encoding="utf-8") as f:
        tracker_src = f.read()
    assert "audios|videos|presentations" in tracker_src, "Tracker missing audio/video/presentation route IDs"

    with open(os.path.join(EXT_DIR, "background.js"), "r", encoding="utf-8") as f:
        bg_src = f.read()
    for needle in [
        "mediaIsAudio",
        "bestAudio",
        "pendingBlobObjectUrls",
        "revokePendingBlobUrl",
        "activeAssetDownloads",
        "healMisnamedPdfAudioOnDisk",
        "const isCheckpoint = Boolean(msg.checkpointOnly);",
        "settings.includeHtmlQuizzesInZip !== false",
        "WISTIA|MP4|HLS|AUDIO",
    ]:
        assert needle in bg_src, f"Missing expected background.js safeguard: {needle}"
    cap_start = bg_src.index("async function captureLinkedQuiz(")
    cap_end = bg_src.index("function normalizePlainMatchText(")
    assert "cleanCourseId" not in bg_src[cap_start:cap_end], "Stray cleanCourseId typo in captureLinkedQuiz!"


def test_khan_academy_adapter_in_jsc():
    harness = f"""
    load({json.dumps(os.path.join(EXT_DIR, 'lib/spec.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'lib/html-to-md.js'))});
    load({json.dumps(os.path.join(EXT_DIR, 'adapters/khan-academy.js'))});

    function assertOk(cond, msg) {{ if (!cond) throw new Error(msg); }}
    const Spec = globalThis.AnamnesisSpec;
    const KA = globalThis.AnamnesisKhanAdapter;

    assertOk(Spec.isKhanAcademyUrl('https://www.khanacademy.org/computing/computer-science/algorithms'), 'should match www.khanacademy.org');
    assertOk(Spec.isKhanAcademyUrl('https://es.khanacademy.org/math/algebra'), 'should match localized subdomain');
    assertOk(!Spec.isKhanAcademyUrl('https://evil.example/khanacademy.org'), 'must reject spoofed path');

    const katexHtml = '<p>Slope is <span class="katex"><annotation encoding="application/x-tex">\\\\frac{{dy}}{{dx}}</annotation></span> and display <span class="katex-display"><span class="katex"><annotation encoding="application/x-tex">E = mc^2</annotation></span></span>.</p>';
    const norm = KA.normalizeKatexAnnotationsInHtml(katexHtml);
    assertOk(norm.includes('$\\\\frac{{dy}}{{dx}}$'), 'inline KaTeX annotation missing: ' + norm);
    assertOk(norm.includes('$$E = mc^2$$'), 'display KaTeX annotation missing: ' + norm);

    const vtt = KA.transcriptCuesToVtt([
      {{ time: '0:05', text: 'Welcome to binary search.' }},
      {{ time: '0:12', text: 'Cut the range in half.' }}
    ]);
    assertOk(vtt.startsWith('WEBVTT'), 'VTT header missing');
    assertOk(vtt.includes('00:00:05.000 --> 00:00:12.000'), 'VTT cue timing missing: ' + vtt);
    assertOk(vtt.includes('Cut the range in half.'), 'VTT cue text missing');

    const sqlCh = KA.buildChallengePayload({{
      url: 'https://www.khanacademy.org/computing/computer-programming/sql/sql-basics',
      title: 'Store Inventory',
      instructions: 'Select all items.',
      starterCode: 'SELECT * FROM store;'
    }});
    assertOk(sqlCh && sqlCh.language === 'sql', 'SQL language inference failed');
    const pjsCh = KA.buildChallengePayload({{
      url: 'https://www.khanacademy.org/computing/computer-programming/programming/drawing-basics',
      title: 'Draw a Snowman',
      instructions: 'Draw circles.',
      starterCode: 'ellipse(200, 200, 50, 50);'
    }});
    assertOk(pjsCh && pjsCh.language === 'pjs_canvas', 'ProcessingJS language inference failed');

    print('khan adapter ok');
    """
    out = run_jsc(harness)
    assert out == "khan adapter ok", out


if __name__ == "__main__":
    run_test("manifest.json MV3 + AMO compliance & file references", test_manifest_and_amo)
    run_test("all extension JS files parse cleanly (JSC syntax check)", test_all_js_syntax)
    run_test("popup/popup.html MV3 CSP compliance", test_popup_csp)
    run_test("Firefox content-script globalThis sandbox compatibility", test_firefox_sandbox_globalthis_lookup)
    run_test("Spec, Exporter, HtmlToMd, GFormParser, and ZIP archive integrity", test_spec_exporter_markdown_parser_in_jsc)
    run_test("ImportBundle adapter contract (JSC)", test_import_bundle_in_jsc)
    run_test("Version alignment (1.2.0) and Godot SDK byte parity", test_version_alignment_and_godot_sdk_parity)
    run_test("Cross-browser packaging (Firefox AMO + Chromium MV3)", test_cross_browser_packaging)
    run_test("Reviewer demo fixture & update manifest priority", test_reviewer_demo_and_update_manifest)
    run_test("Thinkific audio, retry/checkpoint, and markdown audio preservation", test_thinkific_audio_retry_and_quiz_decoding)
    run_test("Khan Academy adapter (URL matching, KaTeX, VTT, CS challenges)", test_khan_academy_adapter_in_jsc)
    print(f"\nAll {passed} verification suites passed!")
