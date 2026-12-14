# Drop-In Blender Models (`loci-godot/assets/models/`)

Export your Blender models as **glTF 2.0 Binary (`.glb`)** (or **VRM 1.0 `.vrm`** for avatars) and drop them into the matching folder below. *Loci* automatically swaps out the graybox placeholder as soon as a file with that name exists—no code edits required!

## Blender Export Settings (Quick Reference)
- **Scale:** 1 Blender meter = 1 Godot meter (`Apply Scale` with `Ctrl+A` before exporting).
- **Origin / Pivot:** Bottom center (`0, 0, 0` where the object touches the floor/socket), facing `+Y` in Blender (`-Z` in Godot).
- **Collisions:** Add `-col` to any mesh name in Blender (e.g. `InfoDesk-col`) so Godot auto-generates its solid physics collider.
- **Format:** `glTF Binary (.glb)` with `+Y Up` and `Apply Modifiers` checked.

## Active Drop-In Slots
| Folder | Drop-in Filename | Replaces |
| :--- | :--- | :--- |
| `library/` | `info_desk.glb` | Central Information & Discovery Desk (radius ~4.5 m) |
| `library/` | `bookshelf.glb` | Curved wall bookshelf bay (~5.4 m wide × 5.2 m tall) |
| `garden/` | `tree_01.glb`, `tree_02.glb`, `tree_03.glb` | Solarpunk garden trees (~5–8 m tall) |
| `garden/` | `lantern.glb` | Glowing solarpunk garden lantern post (~3.4 m tall) |
| `tiles/` | `hex_tile.glb` | Default 124 m Mega-Hex Mind Tile (`62 m` corner radius, pointy-top `rotation.y = 0`, 107.39 m flat-to-flat) |
| `tiles/` | `wing_0_hex.glb` … `wing_9_hex.glb` | Per-UDC-wing themed 124 m Mega-Hex override (e.g. `wing_8_hex.glb` for Languages) |
| `props/` | `course_screen.glb` | Holographic Course Terminal inside the Library |
| `props/` | `flashcard_totem.glb` | Floating Flashcard / Quiz Totem on Hex Tiles |
| `avatars/` | `<any_name>.vrm` or `<any_name>.glb` | Custom Human or Anthro Avatar (`SkeletonProfileHumanoid` + ARKit 52 blendshapes) |
| `accessories/` | `<socket>_<name>.glb` | Modular accessory snapping to one of the 13 standard avatar sockets (e.g. `head_wizard_hat.glb`, `back_jetpack.glb`, `face_glasses_round.glb`) |
