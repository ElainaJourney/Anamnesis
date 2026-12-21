# =============================================================================
# arcade_cabinet.gd — Interactive 3D Starlight Arcade Cabinet (Solarpunk Garden)
# =============================================================================
# Walk up to any cabinet in the Starlight Garden Arcade Pavilion and press
# `[E / A]` to launch that game inside Godot — synced 1-to-1 with Anamnesis
# Desktop & `state/events.jsonl`!
#
# Drop-in Blender override: drop `assets/models/props/arcade_cabinet.glb`
# to automatically replace the procedural cabinet chassis.
# Front faces local `-Z` so `look_at()` after `add_child()` points the screen
# directly toward the player.
# =============================================================================

@tool
extends StaticBody3D

const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")

@export var game_id: String = "nebula_breaker"
@export var game_title: String = "Nebula Breaker"
@export var accent_color: Color = Color(0.09, 0.91, 0.89)
@export var status_badge: String = "STARTER"
@export var unlock_label: String = "Starter Cabinet"
@export var playable: bool = true

var _screen_mat: StandardMaterial3D = null
var _marquee_lbl: Label3D = null


func setup_cabinet(entry: Dictionary) -> void:
	game_id = str(entry.get("id", "nebula_breaker"))
	game_title = str(entry.get("title", "Arcade Cabinet"))
	var hex_str: String = str(entry.get("accentHex", "#17e8e2"))
	accent_color = Color.html(hex_str) if hex_str.begins_with("#") else Color(0.09, 0.91, 0.89)
	unlock_label = str(entry.get("unlockLabel", "Starter Cabinet"))
	playable = bool(entry.get("playable", true))
	var is_starter: bool = bool(entry.get("isStarter", false))
	var earned: bool = bool(entry.get("earnedByProgress", false))
	if is_starter:
		status_badge = "STARTER"
	elif earned:
		status_badge = "EARNED"
	elif playable:
		status_badge = "PLAYTEST UNLOCKED"
	else:
		status_badge = "LOCKED"
	_build_cabinet_geometry()


func update_unlock_state(entry: Dictionary) -> void:
	unlock_label = str(entry.get("unlockLabel", unlock_label))
	playable = bool(entry.get("playable", true))
	var is_starter: bool = bool(entry.get("isStarter", false))
	var earned: bool = bool(entry.get("earnedByProgress", false))
	if is_starter:
		status_badge = "STARTER"
	elif earned:
		status_badge = "EARNED"
	elif playable:
		status_badge = "PLAYTEST UNLOCKED"
	else:
		status_badge = "LOCKED"
	if _marquee_lbl != null and is_instance_valid(_marquee_lbl):
		_marquee_lbl.text = "%s\n[%s]" % [game_title.to_upper(), status_badge]


func get_wing_summary() -> Dictionary:
	return {
		"kind": "arcade_cabinet",
		"game_id": game_id,
		"title": game_title,
		"status_badge": status_badge,
		"unlock_label": unlock_label,
		"playable": playable,
	}


func _build_cabinet_geometry() -> void:
	var custom_cab: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("props/arcade_cabinet")
	if custom_cab != null:
		add_child(custom_cab)
	else:
		var slate_mat := StandardMaterial3D.new()
		slate_mat.albedo_color = Color(0.11, 0.16, 0.22)
		slate_mat.roughness = 0.52
		slate_mat.metallic = 0.18

		var cream_mat := StandardMaterial3D.new()
		cream_mat.albedo_color = Color(0.84, 0.80, 0.72)
		cream_mat.roughness = 0.60

		var wood_mat := StandardMaterial3D.new()
		wood_mat.albedo_color = Color(0.32, 0.21, 0.15)
		wood_mat.roughness = 0.74

		var trim_mat := StandardMaterial3D.new()
		trim_mat.albedo_color = accent_color
		trim_mat.emission_enabled = true
		trim_mat.emission = accent_color
		trim_mat.emission_energy_multiplier = 1.9

		# Main cabinet base with `-0.15m` foundation skirt so it seats snugly on the pavilion floor
		var base := MeshInstance3D.new()
		var base_box := BoxMesh.new()
		base_box.size = Vector3(1.06, 2.25, 0.88)
		base.mesh = base_box
		base.material_override = slate_mat
		base.position = Vector3(0.0, 0.975, 0.05)
		add_child(base)

		# Warm timber side cheeks (cozy retro-futuristic solarpunk edge!)
		for s_x in [-0.55, 0.55]:
			var side := MeshInstance3D.new()
			var s_box := BoxMesh.new()
			s_box.size = Vector3(0.08, 2.22, 0.98)
			side.mesh = s_box
			side.material_override = wood_mat
			side.position = Vector3(s_x, 0.99, 0.02)
			add_child(side)

			var neon_strip := MeshInstance3D.new()
			var n_box := BoxMesh.new()
			n_box.size = Vector3(0.03, 2.08, 0.04)
			neon_strip.mesh = n_box
			neon_strip.material_override = trim_mat
			neon_strip.position = Vector3(s_x, 1.02, -0.46)
			add_child(neon_strip)

		# Cream upper marquee hood facing `-Z`
		var hood := MeshInstance3D.new()
		var h_box := BoxMesh.new()
		h_box.size = Vector3(1.12, 0.36, 0.52)
		hood.mesh = h_box
		hood.material_override = cream_mat
		hood.position = Vector3(0.0, 2.06, -0.18)
		add_child(hood)

		var marquee_bar := MeshInstance3D.new()
		var m_box := BoxMesh.new()
		m_box.size = Vector3(0.98, 0.24, 0.05)
		marquee_bar.mesh = m_box
		marquee_bar.material_override = trim_mat
		marquee_bar.position = Vector3(0.0, 2.06, -0.44)
		add_child(marquee_bar)

		# Angled glowing CRT screen facing `-Z`
		_screen_mat = StandardMaterial3D.new()
		_screen_mat.albedo_color = accent_color.darkened(0.55)
		_screen_mat.emission_enabled = true
		_screen_mat.emission = accent_color
		_screen_mat.emission_energy_multiplier = 1.45
		_screen_mat.roughness = 0.12

		var screen := MeshInstance3D.new()
		var sc_box := BoxMesh.new()
		sc_box.size = Vector3(0.86, 0.62, 0.06)
		screen.mesh = sc_box
		screen.material_override = _screen_mat
		screen.position = Vector3(0.0, 1.46, -0.34)
		screen.rotation_degrees = Vector3(-16.0, 0.0, 0.0)
		add_child(screen)

		# Control deck protruding toward `-Z`
		var deck := MeshInstance3D.new()
		var d_box := BoxMesh.new()
		d_box.size = Vector3(1.02, 0.14, 0.42)
		deck.mesh = d_box
		deck.material_override = cream_mat
		deck.position = Vector3(0.0, 1.00, -0.48)
		deck.rotation_degrees = Vector3(8.0, 0.0, 0.0)
		add_child(deck)

		# Joystick shaft + top ball (`SphereMesh.height = radius * 2.0` invariant!)
		var stick := MeshInstance3D.new()
		var st_cyl := CylinderMesh.new()
		st_cyl.top_radius = 0.02
		st_cyl.bottom_radius = 0.022
		st_cyl.height = 0.14
		stick.mesh = st_cyl
		stick.material_override = slate_mat
		stick.position = Vector3(-0.24, 1.12, -0.50)
		add_child(stick)

		var ball := MeshInstance3D.new()
		var b_sph := SphereMesh.new()
		b_sph.radius = 0.045
		b_sph.height = 0.09
		ball.mesh = b_sph
		ball.material_override = trim_mat
		ball.position = Vector3(-0.24, 1.20, -0.50)
		add_child(ball)

		# 4 arcade buttons (`1–4`)
		var btn_colors: Array[Color] = [
			Color(0.09, 0.91, 0.89),
			Color(0.96, 0.18, 0.69),
			Color(1.00, 0.82, 0.40),
			Color(0.22, 0.91, 0.69),
		]
		for bi in range(4):
			var btn := MeshInstance3D.new()
			var b_cyl := CylinderMesh.new()
			b_cyl.top_radius = 0.032
			b_cyl.bottom_radius = 0.035
			b_cyl.height = 0.045
			btn.mesh = b_cyl
			var bm := StandardMaterial3D.new()
			bm.albedo_color = btn_colors[bi]
			bm.emission_enabled = true
			bm.emission = btn_colors[bi]
			bm.emission_energy_multiplier = 1.2
			btn.material_override = bm
			btn.position = Vector3(0.06 + float(bi % 2) * 0.14, 1.08, -0.46 - float(bi / 2) * 0.12)
			add_child(btn)

	# Readable overhead marquee sign (faces `-Z`, so rotate 180° around Y!)
	_marquee_lbl = Label3D.new()
	_marquee_lbl.text = "%s\n[%s]" % [game_title.to_upper(), status_badge]
	_marquee_lbl.font_size = 24
	_marquee_lbl.outline_size = 5
	_marquee_lbl.modulate = Color(0.98, 0.97, 1.0)
	_marquee_lbl.position = Vector3(0.0, 2.66, -0.32)
	_marquee_lbl.rotation_degrees = Vector3(0.0, 180.0, 0.0)
	add_child(_marquee_lbl)

	# Interaction collider covering the full cabinet
	var col := CollisionShape3D.new()
	var shape := BoxShape3D.new()
	shape.size = Vector3(1.22, 2.3, 1.25)
	col.shape = shape
	col.position = Vector3(0.0, 1.15, -0.1)
	add_child(col)
