# The World of Loci — Godot 4 Starter Project (`loci-godot/`)

Welcome! This project is built specifically to be friendly if you are **100% new to Godot** (especially coming from JavaScript or Python).

---

## 1. Install Godot (2 Minutes, Zero Terminal)
1. Go to [godotengine.org/download](https://godotengine.org/download).
2. Download **Godot Engine 4.8+ (Standard Edition)** — *you do NOT need the ".NET" version; GDScript is Python-like and built right in!*
3. On macOS, unzip it and drag `Godot.app` into your `Applications` folder.

---

## 2. Open This Project
1. Launch **Godot**.
2. Click **Import** (top-left of the Project Manager).
3. Browse to `Anamnesis/loci-godot/project.godot`, click **Open**, then **Import & Edit**.

---

## 3. Your 60-Second Tour of the Godot Editor
Once the editor opens, you'll see 4 main panels:
- **Top-Left (`Scene` tab):** The **Scene Tree** — think of it like the HTML DOM (`<div>`, `<button>`), except for 3D objects (`Node3D`, `Camera3D`, `DirectionalLight3D`, `Label`).
- **Bottom-Left (`FileSystem` tab):** Your project files (`scenes/` and `scripts/`).
- **Center:** The **3D Viewport** (right-click + drag to look around in the editor; scroll wheel to zoom). Click **Script** at the top-center to read/edit GDScript code (it looks almost just like Python!).
- **Right (`Inspector` tab):** Properties of whichever node you selected (position, colors, `@export` variables like `move_speed`!).

---

## 4. Press Play!
1. Click the **Play (`▶`)** button in the top-right corner (or press `Cmd + B` on Mac / `F5` on Windows/Linux).
2. You'll spawn inside the **Heart Library of Loci** surrounded by all **9 Open UDC Wing Archways** (`0` through `9`, skipping vacant UDC class `4`)!
3. **Controls:**
   - **Move:** `W A S D` / Arrow Keys / **Steam Deck & Gamepad Left Stick**
   - **Look:** Mouse / **Gamepad Right Stick**
   - **Inspect a UDC Wing:** Walk up to any archway, aim at it, and press **`E`** (or **Controller `A` / Cross**)
   - **Free / Lock Mouse Cursor:** Press **`Esc`** (click back into the window to lock again)

### Live Connection to Your Anamnesis Desktop App
- If your **Anamnesis Desktop App** is running in the background (`http://127.0.0.1:47291`), the top HUD automatically connects via the `Anamnesis` Autoload ([scripts/anamnesis_sdk.gd](scripts/anamnesis_sdk.gd)):
  - Displays your real **streak**, **lessons materialized**, and **FSRS due cards**.
  - Brightens and solidifies the **frontier Mind Tiles** fading into existence out of the surrounding cosmic nebula along your UDC wings!
  - Lists any human-authored locations from your `world/loci/` Obsidian vault when you inspect their UDC Wing archway, plus previews the **Shared Commons Gate** and **Friends' Libraries Portal**!
- If the Desktop App isn't running, Loci still runs **100% offline**.

---

## 5. How the Project Files Fit Together
- `scenes/heart_library.tscn` + `scripts/heart_library.gd` — Builds the central circular Library hall, warm lighting, dream fog, HUD, and spawns the 9 UDC Wing archways at their exact 40° compass angles.
- `scenes/player.tscn` + `scripts/player.gd` — First-person explorer rig with WASD, Mouse, Gamepad/Steam Deck support, and interaction raycast. *(Later, for Meta Quest / Steam Frame VR, we only swap this scene for an `XROrigin3D` rig!)*
- `scripts/udc_waypost.gd` — Each interactive UDC Wing archway (built from graybox primitives today; ready to swap for human-made Blender `.glb` meshes later!).
- `scripts/anamnesis_sdk.gd` — Registered as the `Anamnesis` Autoload singleton so any scene can call `Anamnesis.fetch_summary()`, `Anamnesis.fetch_loci_world()`, or `Anamnesis.record_fsrs_review(...)`.
