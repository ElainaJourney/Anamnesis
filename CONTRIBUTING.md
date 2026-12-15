# Contributing to Anamnesis & The World of *Loci*

**3D art, textures, music, sound effects, lore, courses, translations, and bug reports are 100% equal to code here.**

You do **not** need to know Git, branches, pull requests, or the command line to contribute and get **real credit on GitHub** (plus a permanent spot in [`CONTRIBUTORS.md`](./CONTRIBUTORS.md) and the in-world *Hall of Cartographers*).

> **Strict Human-First Rule:** Every creative contribution (3D models, textures, music, SFX, lore, courses) **must be 100% human-created** (`ai_generated: false`) using original *World of Loci* names. Read [`VISION.md`](./VISION.md) and [`GOVERNANCE.md`](./GOVERNANCE.md) to learn why this matters.

---

## Choose Your Contribution Path

### Path 1: 2-Minute Web Form (Zero Git Knowledge Required!)

Have a **free GitHub account**, even if you've never touched Git? Use our guided drag-and-drop submission forms right in your browser:

1. Open the **[New Submission Page](../../issues/new/choose)** and pick what you made:
   * **Submit 3D Model or Art Asset** (`.glb`, `.blend`, `.png` textures — see [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md) and [`loci-godot/assets/models/README.md`](./loci-godot/assets/models/README.md))
   * **Submit World of *Loci* Lore** (a Location, Character, or Story Beat in plain text — no YAML formatting required!)
   * **Submit Original Music or Sound Effects** (`.ogg`, `.wav`, `.flac`)
   * **Report a Bug or Suggest an Idea**
2. Drag and drop your file(s), write how you want to be credited, and check the human-made + license boxes.
3. **How you get full GitHub credit automatically:** When a maintainer adds your work to the repository, our workflow generates the exact `Co-authored-by:` commit header tied to your GitHub account—so **your profile appears in GitHub's official Contributors graph alongside coders**, as well as [`CONTRIBUTORS.md`](./CONTRIBUTORS.md).

---

### Path 2: No GitHub Account? No Problem!

Don't want a GitHub account at all? You can share your `.glb`, artwork, audio, or lore text directly with the project maintainers along with:
1. **Your chosen credit name** (handle, pseudonym, or real name + optional link/website).
2. Confirmation that it is **100% human-made** (`ai_generated: false`) and licensed under **`CC-BY-SA-4.0`** (or **`CC0`** for audio/SFX if preferred).

Maintainers will format it into [`world/loci/`](./world/loci/CONTRIBUTING_LORE.md) or [`loci-godot/assets/`](./loci-godot/assets/models/README.md), include your `Co-authored-by:` trailer in the commit history, and add your badge to [`CONTRIBUTORS.md`](./CONTRIBUTORS.md).

---

### Path 3: Developers, Course Spec Contributors & Git Users

If you're comfortable with Git and want to submit code, tests, schema improvements, or pre-formatted lore PRs:

1. Read [`VISION.md`](./VISION.md), [`SPEC.md`](./SPEC.md), and [`AGENTS.md`](./AGENTS.md) before making changes.
2. Follow our engineering guardrails:
   * Code contributions are licensed under **`AGPL-3.0-or-later`** ([`LICENSE`](./LICENSE)); lore/art/docs are **`CC-BY-SA-4.0`** ([`world/loci/LICENSE.md`](./world/loci/LICENSE.md)).
   * Keep the default user path dead simple (**"Ruthless default path, generous escape hatches"**) and never require end users to use a terminal.
   * Keep `<archiveRoot>/plugins/` empty on fresh install (external tool plugins install strictly on demand).
   * Keep errors self-explaining (plain-English cause + auto-fix where possible + expandable technical details).
3. Run the verification checks before opening a Pull Request:
   ```bash
   python3 tests/verify.py
   cargo test --workspace --offline
   npm --prefix desktop run build
   ```
   *(If Godot 4.8 is installed locally: `/Applications/Godot.app/Contents/MacOS/Godot --headless --path loci-godot --quit`)*

---

## Creative Guidelines & Quick Links

* **Style Guide (Colors, Solarpunk + Cyberpunk Edge, District Rules):** [`world/loci/STYLE_GUIDE.md`](./world/loci/STYLE_GUIDE.md)
* **Obsidian Lore Vault Rules & Templates:** [`world/loci/CONTRIBUTING_LORE.md`](./world/loci/CONTRIBUTING_LORE.md)
* **Priority 3D Slots Waiting for Human Art (`lantern.glb`, `wall_bay.glb`, etc.):** [`loci-godot/assets/models/README.md`](./loci-godot/assets/models/README.md)
* **Governance & Founder Succession Constitution:** [`GOVERNANCE.md`](./GOVERNANCE.md)
