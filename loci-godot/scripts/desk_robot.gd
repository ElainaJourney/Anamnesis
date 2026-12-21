# =============================================================================
# desk_robot.gd — L-0C1 Central Desk Placeholder Companion Robot
# =============================================================================
# Lightweight retro-futuristic helper perched on the Central Information Desk
# so learners can walk up and immediately test freeform conversation, voice
# language switching (Auto / EN / DE), and real-time viseme mouth animation.
# =============================================================================

class_name LociDeskRobot
extends StaticBody3D

@export var character_id: String = "loci_bot"
@export var character_name: String = "L-0C1"
@export var role_summary: String = "Desk Practice Bot"
@export var voice_style: String = "fem"
@export var default_scenario_id: String = ""
@export var accent_color: Color = Color(0.09, 0.91, 0.89)

var _body_pivot: Node3D = null
var _head_pivot: Node3D = null
var _base_ring: MeshInstance3D = null
var _ring_mat: StandardMaterial3D = null
var _name_label: Label3D = null
var _led_bars: Array[MeshInstance3D] = []
var _led_mats: Array[StandardMaterial3D] = []
var _phase: float = 0.0
var _listening: bool = false
var _mouth_open: float = 0.0
var _mouth_width: float = 0.5


func configure(
	p_accent: Color = Color(0.09, 0.91, 0.89),
	p_default_scenario_id: String = ""
) -> void:
	accent_color = p_accent
	default_scenario_id = p_default_scenario_id


func _ready() -> void:
	collision_layer = 1
	collision_mask = 0

	var col := CollisionShape3D.new()
	var cap := CapsuleShape3D.new()
	cap.radius = 0.34
	cap.height = 1.35
	col.shape = cap
	col.position = Vector3(0.0, 0.72, 0.0)
	add_child(col)

	var cream_mat := StandardMaterial3D.new()
	cream_mat.albedo_color = Color(0.92, 0.90, 0.87)
	cream_mat.roughness = 0.42
	cream_mat.metallic = 0.08

	var steel_mat := StandardMaterial3D.new()
	steel_mat.albedo_color = Color(0.26, 0.31, 0.38)
	steel_mat.roughness = 0.35
	steel_mat.metallic = 0.72

	var screen_mat := StandardMaterial3D.new()
	screen_mat.albedo_color = Color(0.05, 0.07, 0.12)
	screen_mat.roughness = 0.18
	screen_mat.metallic = 0.25

	var eye_mat := StandardMaterial3D.new()
	eye_mat.albedo_color = accent_color
	eye_mat.emission_enabled = true
	eye_mat.emission = accent_color
	eye_mat.emission_energy_multiplier = 2.4

	_ring_mat = StandardMaterial3D.new()
	_ring_mat.albedo_color = Color(accent_color.r, accent_color.g, accent_color.b, 0.78)
	_ring_mat.emission_enabled = true
	_ring_mat.emission = accent_color
	_ring_mat.emission_energy_multiplier = 1.4
	_ring_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA

	# Pedestal ring on desk plinth
	_base_ring = MeshInstance3D.new()
	var torus := TorusMesh.new()
	torus.inner_radius = 0.42
	torus.outer_radius = 0.49
	_base_ring.mesh = torus
	_base_ring.material_override = _ring_mat
	_base_ring.position = Vector3(0.0, 0.03, 0.0)
	add_child(_base_ring)

	_body_pivot = Node3D.new()
	_body_pivot.name = "RobotBody"
	add_child(_body_pivot)

	# Rounded ceramic torso pedestal
	var base := MeshInstance3D.new()
	var base_cyl := CylinderMesh.new()
	base_cyl.top_radius = 0.24
	base_cyl.bottom_radius = 0.32
	base_cyl.height = 0.56
	base_cyl.radial_segments = 24
	base.mesh = base_cyl
	base.material_override = cream_mat
	base.position = Vector3(0.0, 0.32, 0.0)
	_body_pivot.add_child(base)

	var collar := MeshInstance3D.new()
	var col_cyl := CylinderMesh.new()
	col_cyl.top_radius = 0.14
	col_cyl.bottom_radius = 0.18
	col_cyl.height = 0.14
	collar.mesh = col_cyl
	collar.material_override = steel_mat
	collar.position = Vector3(0.0, 0.65, 0.0)
	_body_pivot.add_child(collar)

	# Chest accent strip
	var strip := MeshInstance3D.new()
	var st_box := BoxMesh.new()
	st_box.size = Vector3(0.28, 0.03, 0.03)
	strip.mesh = st_box
	strip.material_override = eye_mat
	strip.position = Vector3(0.0, 0.42, -0.255)
	_body_pivot.add_child(strip)

	# Expressive floating head pod
	_head_pivot = Node3D.new()
	_head_pivot.name = "RobotHead"
	_head_pivot.position = Vector3(0.0, 0.96, 0.0)
	_body_pivot.add_child(_head_pivot)

	var head := MeshInstance3D.new()
	var h_box := BoxMesh.new()
	h_box.size = Vector3(0.56, 0.36, 0.34)
	head.mesh = h_box
	head.material_override = cream_mat
	_head_pivot.add_child(head)

	var visor := MeshInstance3D.new()
	var v_box := BoxMesh.new()
	v_box.size = Vector3(0.46, 0.24, 0.04)
	visor.mesh = v_box
	visor.material_override = screen_mat
	visor.position = Vector3(0.0, 0.0, -0.16)
	_head_pivot.add_child(visor)

	# Glowing optic eyes (SphereMesh invariant: height = radius * 2.0)
	for side in [-1.0, 1.0]:
		var eye := MeshInstance3D.new()
		var es := SphereMesh.new()
		es.radius = 0.036
		es.height = es.radius * 2.0
		eye.mesh = es
		eye.material_override = eye_mat
		eye.position = Vector3(side * 0.115, 0.042, -0.184)
		_head_pivot.add_child(eye)

	# Antenna mast + glowing tip bulb
	var mast := MeshInstance3D.new()
	var m_cyl := CylinderMesh.new()
	m_cyl.top_radius = 0.012
	m_cyl.bottom_radius = 0.016
	m_cyl.height = 0.20
	mast.mesh = m_cyl
	mast.material_override = steel_mat
	mast.position = Vector3(0.0, 0.27, 0.0)
	_head_pivot.add_child(mast)

	var bulb := MeshInstance3D.new()
	var b_sp := SphereMesh.new()
	b_sp.radius = 0.032
	b_sp.height = b_sp.radius * 2.0
	bulb.mesh = b_sp
	bulb.material_override = eye_mat
	bulb.position = Vector3(0.0, 0.39, 0.0)
	_head_pivot.add_child(bulb)

	# 5-segment LED viseme mouth equalizer bar
	_led_bars.clear()
	_led_mats.clear()
	for i in range(5):
		var bar := MeshInstance3D.new()
		var bm := BoxMesh.new()
		bm.size = Vector3(0.042, 0.018, 0.02)
		bar.mesh = bm
		var mat := StandardMaterial3D.new()
		mat.albedo_color = accent_color
		mat.emission_enabled = true
		mat.emission = accent_color
		mat.emission_energy_multiplier = 1.6
		bar.material_override = mat
		var x_off: float = (float(i) - 2.0) * 0.056
		bar.position = Vector3(x_off, -0.055, -0.185)
		_head_pivot.add_child(bar)
		_led_bars.append(bar)
		_led_mats.append(mat)

	# Compact distance-faded nameplate (never blows up up close!)
	_name_label = Label3D.new()
	_name_label.text = "L-0C1  ·  Desk Bot"
	_name_label.font_size = 20
	_name_label.outline_size = 6
	_name_label.pixel_size = 0.0018
	_name_label.modulate = Color(0.92, 0.98, 1.0, 0.95)
	_name_label.outline_modulate = Color(0.07, 0.06, 0.14, 0.92)
	_name_label.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	_name_label.position = Vector3(0.0, 1.56, 0.0)
	add_child(_name_label)


func _process(delta: float) -> void:
	_phase += delta
	if _body_pivot != null:
		_body_pivot.position.y = sin(_phase * 1.9) * 0.028
	if _head_pivot != null:
		_head_pivot.rotation.z = sin(_phase * 1.2) * 0.035

	if _ring_mat != null:
		var pulse_speed: float = 5.2 if _listening else 1.8
		var base_e: float = 2.6 if _listening else 1.25
		_ring_mat.emission_energy_multiplier = base_e + sin(_phase * pulse_speed) * 0.45
		var ring_col: Color = Color(0.96, 0.35, 0.72, 0.85) if _listening else Color(accent_color.r, accent_color.g, accent_color.b, 0.75)
		_ring_mat.albedo_color = ring_col
		_ring_mat.emission = Color(ring_col.r, ring_col.g, ring_col.b)

	# Smoothly decay LED mouth bar back toward idle glow
	_mouth_open = lerpf(_mouth_open, 0.0, minf(1.0, delta * 10.0))
	for i in range(_led_bars.size()):
		var dist: float = absf(float(i) - 2.0) / 2.0
		var shape_mul: float = maxf(0.18, 1.0 - dist * (1.1 - _mouth_width))
		var h: float = lerpf(0.75, 4.4 * shape_mul, _mouth_open)
		_led_bars[i].scale.y = h
		_led_mats[i].emission_energy_multiplier = lerpf(1.1, 3.6, _mouth_open * shape_mul)

	# Distance-fade nameplate so it stays tidy at close range and disappears when far
	if _name_label != null:
		var cam: Camera3D = get_viewport().get_camera_3d()
		if cam != null:
			var d: float = cam.global_position.distance_to(global_position + Vector3(0.0, 1.0, 0.0))
			var near_fade: float = clampf((d - 1.7) / 1.4, 0.0, 1.0)
			var far_fade: float = clampf((14.0 - d) / 4.0, 0.0, 1.0)
			var alpha: float = near_fade * far_fade
			_name_label.modulate.a = alpha
			_name_label.outline_modulate.a = alpha * 0.92


func apply_viseme(viseme: String, weight: float) -> void:
	var w: float = clampf(weight, 0.0, 1.0)
	match viseme.to_lower():
		"aa":
			_mouth_open = maxf(_mouth_open, 0.96 * w)
			_mouth_width = 0.72
		"oh":
			_mouth_open = maxf(_mouth_open, 0.78 * w)
			_mouth_width = 0.32
		"ou":
			_mouth_open = maxf(_mouth_open, 0.52 * w)
			_mouth_width = 0.16
		"ee":
			_mouth_open = maxf(_mouth_open, 0.48 * w)
			_mouth_width = 0.95
		"ih":
			_mouth_open = maxf(_mouth_open, 0.38 * w)
			_mouth_width = 0.65
		_:
			_mouth_open = minf(_mouth_open, 0.08)


func set_listening(active: bool) -> void:
	_listening = active


func get_wing_summary() -> Dictionary:
	return {
		"kind": "npc_companion",
		"character_id": character_id,
		"character_name": character_name,
		"role": role_summary,
		"voice_style": voice_style,
		"default_scenario_id": default_scenario_id,
		"is_desk_bot": true,
	}
