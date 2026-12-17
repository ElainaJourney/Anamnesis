# loci-godot/ — The World of Loci (Godot 4.8)

3D learning world: the Heart Library and infinite UDC terrain, synced live with the Desktop app.

## What it does
- Builds the 3-story Heart Library, solarpunk garden, and rolling mega-hex terrain
  (`scripts/heart_library.gd`, `scripts/hex_terrain_builder.gd`).
- Avatar rig/wardrobe, flashcard totems, digital echoes, holo-tablet (`scripts/*.gd`).
- Talks to Desktop over HTTP via the `Anamnesis` SDK autoload (`scripts/anamnesis_sdk.gd`).

## Where it starts
- `project.godot` main scene `scenes/heart_library.tscn`; autoload `Anamnesis`
  (`project.godot:15,21`). `heart_library.gd::_ready` assembles the world.

## What it depends on
- Godot 4.8, GL Compatibility (`project.godot:16`).
- Desktop Companion Bridge (`anamnesis_sdk.gd:34`, `bridge_url`).
- Drop-in `.glb` assets (`asset_loader.gd`); human-authored art slots under `assets/models/`.

## What's stubbed / not built
- Human-authored `.glb` art: current props are graybox primitives (`udc_waypost.gd:7`,
  `assets/models/*/.gitkeep`).
- OpenXR/VR: flat-screen only; VR rig is future (`README.md §4`).
- SDK is a byte-identical duplicate of `sdk/godot/anamnesis_sdk.gd` (drift risk).
