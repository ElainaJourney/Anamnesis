# Mozilla AMO & Chrome Web Store Reviewer Notes

Thank you for reviewing **Anamnesis Learning Archiver (`v2.0.0`)**.

This extension archives courses a learner already has access to (Thinkific Course Player v2 and Google Forms quizzes) into open, human-readable local folders following `SPEC.md` (`v1.1`). It collects **zero telemetry or personal data** (`data_collection_permissions: ["none"]`) and strictly refuses to bypass DRM.

Because we do not operate a paid Thinkific school, we include a **100% static, zero-login test fixture** inside `docs/demo/` so you can test every feature end-to-end without credentials.

---

## Option A — Live Static Demo URL (GitHub Pages)
If GitHub Pages is enabled for `docs/demo/`, open:
`https://elainajourney.github.io/Anamnesis/demo/`

## Option B — Local Zero-Dependency Test Server
From the repository root:
```bash
python3 -m http.server 8080 --directory docs/demo
```
Then open `http://127.0.0.1:8080/` in Firefox or Chrome.

---

## 4-Step Verification Walkthrough

1. **Open Lesson 1** (`1. Video, Captions, PDF & Study Notes`).
   - Confirm the page shows an HTML5 `<video>`, English `.vtt` caption track, study notes, and `field-reference.pdf`.
2. **Test Active-Tab Lesson Archive & Full-Course Scan.**
   - Click the Anamnesis extension toolbar button (uses `activeTab`, no broad login required).
   - Run **Archive Current Lesson** or **Scan Full Course**.
   - Confirm `lesson.md`, `video.mp4` (`>= 100 KB`), `video.vtt`, and `assets/field-reference.pdf` are written into the archive folder / Downloads staging directory.
3. **Verify Native Quiz Archiving** (`2. Knowledge Check: Archive Standard Quiz`).
   - Confirm the extension reads `/api/course_player/v2/quizzes/102.json` and writes both structured `quiz.json` and a standalone offline `quiz.html` (dark/light mode, shuffle, retry missed, zero external calls).
4. **Verify DRM Non-Bypass Flag** (`3. DRM Compliance Boundary Example`).
   - Confirm the lesson's `"drm_enabled": true` API payload is marked `"status": "drm-protected"` in `course.json` with zero download/decryption attempts, while the surrounding Markdown notes still archive cleanly.

---

## Optional Google Forms Quiz Capture Test
You may test the Google Forms adapter on any publicly accessible Google Form (viewform page) — click the extension popup while viewing the form and choose **Archive Quiz** to export `quiz.json` + standalone offline `quiz.html`.

---

## Build & Verification Reproduction
```bash
python3 tests/verify.py
python3 packaging/package_extension.py
```
Outputs:
- `dist-release/anamnesis-firefox-extension-v2.0.0.zip` (Firefox MV3 / AMO)
- `dist-release/anamnesis-chromium-extension-v2.0.0.zip` (Chrome, Brave, Edge, Opera MV3)
