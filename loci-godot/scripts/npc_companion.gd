# =============================================================================
# npc_companion.gd — Interactive 3D Companion Character Inside The World of Loci
# =============================================================================
# Renders a stylized VRM-ready avatar rig with a floating nameplate and soft
# cyan/pink ground ring. Looking at them and pressing [E / A] opens the cozy
# in-world Dialogue & Voice Overlay backed by the live Anamnesis Desktop bridge.
# =============================================================================

class_name LociNpcCompanion
extends StaticBody3D

const AVATAR_RIG_SCRIPT := preload("res://scripts/avatar_rig.gd")

@export var character_id: String = "companion"
@export var character_name: String = "Companion"
@export var role_summary: String = "Study Companion"
@export var voice_style: String = "fem"
@export var default_scenario_id: String = ""
@export var accent_color: Color = Color(0.09, 0.91, 0.89)

var _avatar_rig: Node3D = null
var _phase: float = 0.0
var _base_ring: MeshInstance3D = null
var _ring_mat: StandardMaterial3D = null
var _name_label: Label3D = null
var _listening: bool = false


func configure(
	p_char_id: String,
	p_char_name: String,
	p_role: String,
	p_voice_style: String,
	p_scenario_id: String,
	p_accent: Color,
	p_phase: float = 0.0
) -> void:
	character_id = p_char_id
	character_name = p_char_name
	role_summary = p_role
	voice_style = p_voice_style
	default_scenario_id = p_scenario_id
	accent_color = p_accent
	_phase = p_phase


func _ready() -> void:
	collision_layer = 1
	collision_mask = 0

	var col := CollisionShape3D.new()
	var cap := CapsuleShape3D.new()
	cap.radius = 0.42
	cap.height = 1.75
	col.shape = cap
	col.position = Vector3(0.0, 0.88, 0.0)
	add_child(col)

	# Stylized glowing pedestal ring beneath the companion
	var ring := MeshInstance3D.new()
	var torus := TorusMesh.new()
	torus.inner_radius = 0.62
	torus.outer_radius = 0.72
	ring.mesh = torus
	var ring_mat := StandardMaterial3D.new()
	ring_mat.albedo_color = Color(accent_color.r, accent_color.g, accent_color.b, 0.75)
	ring_mat.emission_enabled = true
	ring_mat.emission = accent_color
	ring_mat.emission_energy_multiplier = 1.25
	ring_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	ring.material_override = ring_mat
	ring.position = Vector3(0.0, 0.04, 0.0)
	add_child(ring)
	_base_ring = ring
	_ring_mat = ring_mat

	# Stylized VRM-ready avatar rig
	var rig: Node3D = AVATAR_RIG_SCRIPT.new()
	rig.name = "NpcAvatarRig"
	add_child(rig)
	_avatar_rig = rig
	if rig.has_method("apply_config"):
		var preset_cfg: Dictionary = _build_character_palette(character_id, accent_color)
		rig.apply_config(preset_cfg)

	# Compact distance-faded nameplate (never blows up across the screen up close!)
	var label := Label3D.new()
	label.text = character_name
	label.font_size = 22
	label.outline_size = 6
	label.pixel_size = 0.0020
	label.modulate = Color(0.95, 0.98, 1.0, 0.95)
	label.outline_modulate = Color(0.08, 0.06, 0.16, 0.92)
	label.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	label.position = Vector3(0.0, 2.08, 0.0)
	add_child(label)
	_name_label = label


func _process(delta: float) -> void:
	_phase += delta
	if _base_ring != null and is_instance_valid(_base_ring):
		var pulse_rate: float = 4.6 if _listening else 1.4
		var pulse_amp: float = 0.06 if _listening else 0.03
		var s: float = 1.0 + sin(_phase * pulse_rate) * pulse_amp
		_base_ring.scale = Vector3(s, 1.0, s)
	if _ring_mat != null:
		var c: Color = Color(0.96, 0.35, 0.72) if _listening else accent_color
		_ring_mat.emission = c
		_ring_mat.albedo_color = Color(c.r, c.g, c.b, 0.85 if _listening else 0.72)
		_ring_mat.emission_energy_multiplier = 2.4 if _listening else 1.25
	if _name_label != null and is_instance_valid(_name_label):
		var cam: Camera3D = get_viewport().get_camera_3d()
		if cam != null:
			var d: float = cam.global_position.distance_to(global_position + Vector3(0.0, 1.4, 0.0))
			var near_fade: float = clampf((d - 2.25) / 1.5, 0.0, 1.0)
			var far_fade: float = clampf((16.0 - d) / 4.5, 0.0, 1.0)
			var a: float = near_fade * far_fade
			_name_label.modulate.a = a
			_name_label.outline_modulate.a = a * 0.92
	if _avatar_rig != null and is_instance_valid(_avatar_rig) and _avatar_rig.has_method("set_locomotion_state"):
		_avatar_rig.set_locomotion_state(0.0, delta)


func apply_viseme(viseme: String, weight: float) -> void:
	if _avatar_rig != null and is_instance_valid(_avatar_rig) and _avatar_rig.has_method("apply_viseme"):
		_avatar_rig.apply_viseme(viseme, weight)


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
	}


func _build_character_palette(cid: String, accent: Color) -> Dictionary:
	var low: String = cid.to_lower()
	var hair_hex: String = "#3c284f"
	var outfit_hex: String = "#1e3a4c"
	if low.find("marta") >= 0:
		hair_hex = "#5c3424"
		outfit_hex = "#2d5a58"
	elif low.find("kira") >= 0:
		hair_hex = "#2b1d52"
		outfit_hex = "#36235e"
	elif low.find("lukas") >= 0:
		hair_hex = "#2c313c"
		outfit_hex = "#26394d"
	return {
		"accentColor": accent.to_html(false),
		"hairColor": hair_hex,
		"outfitColor": outfit_hex,
		"species": "human",
	}
