# Browser Store Submission & Cross-Browser Porting Guide

This guide covers:
1. Passing **Firefox Add-ons (AMO)** review when you do not own Thinkific.
2. Publishing the exact same extension across **Chrome, Edge, Brave, Opera**, and **Safari**.

---

## 1. Solving Firefox AMO's "Test Login" Requirement (Without Owning Thinkific)

AMO reviewers need to verify that your extension works as described. Because Thinkific courses usually sit behind a login, **never share a personal login to someone else's paid course** (that violates creator terms of service and exposes your account).

Instead, use the same approach LMS extension authors (Canvas, Teachable, Thinkific, Notion, Patreon) use — **without paying for a creator plan**:

> **Note:** Thinkific discontinued its permanent `$0` *Creator* Free Plan (new creator schools only get a 30-day trial before paid tiers). Do **not** build a creator trial school for reviewer testing, because it will expire before future extension updates.

1. **Create a dedicated `$0/forever` reviewer student account on Thinkific Academy** (`https://academy.thinkific.com` — Thinkific's own official public training hub):
   - Use a **brand-new dedicated email** (e.g., `anamnesis.amo.test@proton.me`) — never your personal email or any paid course account.
   - Click **"Enroll for free"** on a free public course (such as *The Thinkific Fast Track* or another free catalog course).
   - Confirm it opens the real production Thinkific Course Player (`/courses/take/...`) with **no credit card** and **no 30-day trial expiration**.
2. **Pair it with a 15-second zero-login test path:** give the reviewer the direct URL of a **public Google Form quiz** you own so they can test standalone `.quiz.html` / `quiz.json` export even before signing into Thinkific.
3. **Optional:** include a 60-second unlisted screen-recording walkthrough link showing a lesson download, quiz export, and offline `.quiz.html` opening.

### Copy-Paste "Notes to Reviewer" Template

```text
Thank you for reviewing Anamnesis Archiver!

1. SOURCE CODE:
   All JavaScript files are unminified, human-written ES2020 source with no bundler,
   transpiler, or minification step.

2. QUICK ZERO-LOGIN TEST (Google Forms — ~15 seconds):
   - Open this public demo Google Form I own:
     https://docs.google.com/forms/d/e/<YOUR_PUBLIC_DEMO_FORM_ID>/viewform
   - Open the extension popup and export the quiz to standalone HTML / JSON.

3. THINKIFIC TEST LOGIN (Free Public Course on Thinkific Academy):
   - Course URL: https://academy.thinkific.com/courses/take/<free-course-slug>
   - Email: <anamnesis.amo.test@your-dedicated-email.example>
   - Password: <REVIEWER_PASSWORD>
   - Steps: Sign in -> open the free course -> click the Anamnesis toolbar icon -> approve
     the host permission prompt -> click "Download Current Lesson". Files save to
     Downloads/Anamnesis/courses/...
   (Thinkific no longer offers a free creator tier, so this dedicated free student account
   is enrolled in Thinkific's own free public academy course.)

4. DRM & PRIVACY GUARANTEES:
   - data_collection_permissions.required is ["none"] — zero telemetry or remote servers.
   - Widevine / DRM-protected video streams are strictly skipped and marked
     `"status": "drm-protected"` while archiving text, PDFs, and quizzes.
   - `http://127.0.0.1:47291/*` is an optional local loopback bridge to the open-source
     Anamnesis Desktop app; the extension works standalone when the desktop app is not running.
   - The opt-in Google Forms background auto-submit toggle is OFF by default and resets after each export.
```

---

## 2. Building & Publishing Across All 6 Browsers

The single `extension/` source tree targets **both** Firefox MV3 and Chromium MV3 via `packaging/package_extension.py`:

```bash
python3 packaging/package_extension.py
```

This produces:
- `dist-release/anamnesis-firefox-extension-v2.0.0.zip` — AMO-ready Firefox MV3 bundle (`background.scripts`, `sidebar_action`, `browser_specific_settings.gecko`, excludes `service-worker.js`).
- `dist-release/anamnesis-chromium-extension-v2.0.0.zip` — Chromium MV3 bundle (`background.service_worker: "service-worker.js"`, `side_panel`, `"sidePanel"` permission, strips `browser_specific_settings`).

### What Changed for Chromium MV3 Compatibility
Because `extension/lib/spec.js` already abstracts Promise (`browser.*`) vs callback (`chrome.*`) APIs and `background.js` avoids `DOMParser`, the only changes needed were:
- `extension/service-worker.js` loading the shared libraries with `importScripts(...)`.
- A `data:`-URL fallback in `triggerBrowserDownload` (`extension/background.js`) because `URL.createObjectURL(blob)` is unavailable inside MV3 Service Workers.
- Mapping `sidebar_action` → `side_panel` (+ `"sidePanel"` permission) during packaging.

### Store Targets

| Browser | Package to Upload / Load | Notes |
| :--- | :--- | :--- |
| **Firefox** | `anamnesis-firefox-extension-v2.0.0.zip` | Submit on AMO (<https://addons.mozilla.org/developers/>). Use the template above. |
| **Chrome** | `anamnesis-chromium-extension-v2.0.0.zip` | One-time \$5 Chrome Web Store developer registration. Reuse the same reviewer sandbox login. |
| **Brave** | Chrome Web Store listing | Brave installs directly from the Chrome Web Store with no separate submission required. |
| **Edge** | `anamnesis-chromium-extension-v2.0.0.zip` | Microsoft Edge Add-ons is free (\$0) and accepts the exact Chromium ZIP. |
| **Opera** | `anamnesis-chromium-extension-v2.0.0.zip` | Submit free to Opera Add-ons, or users install directly from the Chrome Web Store via Opera's extension installer. |
| **Safari (macOS/iOS)** | `xcrun safari-web-extension-converter extension/` | Requires one Apple Developer Program membership (\$99/yr — deferred until ready for Apple releases). That single membership covers **all** Apple targets together: macOS notarization / Mac App Store, iOS & iPadOS builds (Tauri v2 + Godot 4.8), and the Safari Web Extension for both macOS and iOS/iPadOS (which can ship bundled inside the main iOS/iPadOS app). Safari MV3 supports `background.scripts` natively; its restricted `downloads.download()` subfolder behavior is bypassed by the Desktop Companion Bridge (`127.0.0.1:47291`) or `.zip` export. |

### Quick Local Load (No Store Needed)
- **Firefox:** `about:debugging` → *This Firefox* → *Load Temporary Add-on…* → select `extension/manifest.json`.
- **Chrome / Edge / Brave / Opera:** unzip `dist-release/anamnesis-chromium-extension-v2.0.0.zip` → open `chrome://extensions` (or `edge://extensions`) → enable **Developer mode** → **Load unpacked**.
