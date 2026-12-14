---
type: environment-pack
id: ""                      # Unique pack slug (e.g. "env-811-112-2-courtyard")
title: ""                   # Environment pack title
udc_code: ""                # Open UDC decimal coordinate this 3D/2D environment maps to
location_id: ""             # Canonical location ID in `locations/` that this pack realizes
godot_scene_path: ""        # Entry scene inside the pack (e.g. "res://packs/courtyard/main.tscn")
anchor_nodes: []            # Godot Node3D/Node2D anchor paths for spatial flashcards & companion placement
performance_targets:        # Supported hardware profiles
  - desktop
  - handheld-steam-deck
  - quest-vr
style_guide_compliant: true # Follows the cohesive Solarpunk + Cyberpunk Cozy Dream style guide
canon_status: inbox         # Workflow: inbox | draft | review | canonical
author: ""                  # Human creator / artist name or handle
license: CC-BY-SA-4.0
ai_generated: false         # Required: 100% human-authored 3D/2D art & audio only
---

# {{title}}

## Environment Overview
*(What UDC location does this pack bring to life, and what makes it cozy and memorable?)*

## Spatial Anchors & Interactive Props
*(Map each anchor node in Godot to the learning modality or flashcard behavior it supports.)*

## Optimization & Controller / VR Notes
*(Draw call / triangle budget, Steam Deck controller navigation comfort, Quest/Steam Frame locomotion notes.)*
