# =============================================================================
# avatar_rig.gd — Open Human & Anthropomorphic Avatar Rig + 13 Accessory Sockets
#                 + Hardware-Agnostic ARKit 52 / Unified Expressions Driver
# =============================================================================
# Architecture (per SPEC.md Section 7):
#   - Supports BOTH Human and Anthropomorphic Animal avatars on one unified
#     `SkeletonProfileHumanoid`-compatible bone hierarchy + optional anthro
#     extension chains (ears, tail, muzzle).
#   - Exposes 13 portable Accessory Sockets (`head`, `face_glasses`, `ear_l`,
#     `ear_r`, `neck`, `chest`, `back`, `waist`, `tail_base`, `hand_l`,
#     `hand_r`, `foot_l`, `foot_r`) that accept Blender `.glb` accessories OR
#     built-in starter accessories.
#   - Loads custom Blender `.vrm` / `.glb` avatars seamlessly and maps ARKit 52 /
#     VRM 1.0 facial blendshapes automatically—so flat-screen test sliders work
#     today and OpenXR VR Eye/Face Tracking + Godot 4.8 IK (`TwoBoneIK3D`,
#     `FABRIK3D`, `SpringBoneSimulator3D`) snap straight in later!
# =============================================================================

@tool
class_name LociAvatarRig
extends Node3D

const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")

const STANDARD_SOCKETS: Array[String] = [
	"head",
	"face_glasses",
	"ear_l",
	"ear_r",
	"neck",
	"chest",
	"back",
	"waist",
	"tail_base",
	"hand_l",
	"hand_r",
	"foot_l",
	"foot_r",
]

const SPECIES_PRESETS: Dictionary = {
	"human": {
		"label": "Human",
		"is_anthro": false,
		"ear_len": 0.0,
		"ear_width": 0.0,
		"snout_len": 0.0,
		"tail_len": 0.0,
	},
	"anthro_fox": {
		"label": "Anthro — Fox",
		"is_anthro": true,
		"ear_len": 0.24,
		"ear_width": 0.08,
		"snout_len": 0.14,
		"tail_len": 0.78,
	},
	"anthro_wolf": {
		"label": "Anthro — Wolf",
		"is_anthro": true,
		"ear_len": 0.21,
		"ear_width": 0.09,
		"snout_len": 0.16,
		"tail_len": 0.72,
	},
	"anthro_cat": {
		"label": "Anthro — Cat",
		"is_anthro": true,
		"ear_len": 0.15,
		"ear_width": 0.08,
		"snout_len": 0.07,
		"tail_len": 0.85,
	},
	"anthro_rabbit": {
		"label": "Anthro — Rabbit",
		"is_anthro": true,
		"ear_len": 0.36,
		"ear_width": 0.07,
		"snout_len": 0.06,
		"tail_len": 0.20,
	},
}

const BUILTIN_ACCESSORIES: Dictionary = {
	"head": [
		{"id": "", "label": "None"},
		{"id": "witch_hat", "label": "Pastel-Goth Witch Hat"},
		{"id": "leaf_crown", "label": "Solarpunk Leaf Crown"},
		{"id": "scholar_beret", "label": "Cozy Library Beret"},
	],
	"face_glasses": [
		{"id": "", "label": "None"},
		{"id": "round_spectacles", "label": "Brass Round Spectacles"},
		{"id": "cyber_visor", "label": "Cyberpunk Holo Visor"},
	],
	"ear_l": [
		{"id": "", "label": "None"},
		{"id": "cyber_hearing_aid", "label": "Cyber Hearing Aid / Cochlear"},
	],
	"ear_r": [
		{"id": "", "label": "None"},
		{"id": "cyber_hearing_aid", "label": "Cyber Hearing Aid / Cochlear"},
	],
	"neck": [
		{"id": "", "label": "None"},
		{"id": "scholar_scarf", "label": "Warm Scholar Scarf"},
	],
	"back": [
		{"id": "", "label": "None"},
		{"id": "holo_satchel", "label": "Archivist Book Satchel"},
		{"id": "solar_wings", "label": "Solarpunk Dream Wings"},
	],
	"hand_r": [
		{"id": "", "label": "None"},
		{"id": "pocket_lantern", "label": "Cozy Study Lantern"},
		{"id": "guide_cane", "label": "Luminous Guide Cane"},
	],
}

const MOBILITY_PRESETS: Array = [
	{"id": "", "label": "None (Standing / Walking)"},
	{"id": "cyber_wheelchair", "label": "Futuristic Neon Wheelchair"},
	{"id": "hover_chair", "label": "Solarpunk Anti-Grav Hover Chair"},
]

# Portable `avatar.json` recipe (conforms to SPEC.md Section 7.1)
var avatar_config: Dictionary = default_config()

# Hardware-agnostic ARKit 52 / Unified Expressions state
var expressions: Dictionary = {
	"eyeBlinkLeft": 0.0,
	"eyeBlinkRight": 0.0,
	"eyeLookX": 0.0,
	"eyeLookY": 0.0,
	"jawOpen": 0.0,
	"mouthSmile": 0.25,
	"browInnerUp": 0.0,
	"earPerk": 0.15,
	"tailWag": 0.35,
}

var auto_blink_enabled: bool = true
var first_person_hide_head: bool = false

# Runtime bone / visual handles (for procedural rig AND imported VRM/GLB meshes)
var _rig_root: Node3D = null
var _sockets: Dictionary = {}              # socket_name -> Node3D (or BoneAttachment3D)
var _imported_blendshape_meshes: Array[MeshInstance3D] = []

# Procedural rig animated joints
var _hips_pivot: Node3D = null
var _chest_pivot: Node3D = null
var _head_pivot: Node3D = null
var _left_arm_pivot: Node3D = null
var _right_arm_pivot: Node3D = null
var _left_leg_pivot: Node3D = null
var _right_leg_pivot: Node3D = null
var _ear_l_pivot: Node3D = null
var _ear_r_pivot: Node3D = null
var _tail_segments: Array[Node3D] = []
var _eyelid_l: MeshInstance3D = null
var _eyelid_r: MeshInstance3D = null
var _pupil_l: MeshInstance3D = null
var _pupil_r: MeshInstance3D = null
var _brow_l: MeshInstance3D = null
var _brow_r: MeshInstance3D = null
var _mouth_mesh: MeshInstance3D = null
var _jaw_pivot: Node3D = null
var _snout_group: Node3D = null
var _mobility_root: Node3D = null
var _wheel_nodes: Array[Node3D] = []
var _head_visuals: Array[Node3D] = []

var _time: float = 0.0
var _walk_phase: float = 0.0
var _walk_speed_ratio: float = 0.0
var _blink_timer: float = 2.8
var _blink_pulse: float = 0.0


static func default_config() -> Dictionary:
	return {
		"schemaVersion": 1,
		"name": "Traveler",
		"species": "anthro_fox",
		"customModelPath": "",
		"mobilityAssist": "",
		"heightScale": 1.0,
		"buildScale": 1.0,
		"proportions": {
			"shoulderWidth": 1.0,
			"legLength": 1.0,
			"armLength": 1.0,
			"headSize": 1.0,
			"earScale": 1.0,
			"snoutScale": 1.0,
			"tailScale": 1.0,
		},
		"primaryColor": "#2a2736",
		"secondaryColor": "#f42eb1",
		"outfitColor": "#121218",
		"eyeColor": "#17e8e2",
		"accentColor": "#17e8e2",
		"accessories": {
			"head": "witch_hat",
			"face_glasses": "round_spectacles",
			"ear_l": "",
			"ear_r": "",
			"neck": "scholar_scarf",
			"back": "holo_satchel",
			"hand_r": "",
		},
		"accessoryTransforms": {},
	}


func _ready() -> void:
	rebuild_avatar()


func apply_config(new_cfg: Dictionary) -> void:
	var prev_cfg: Dictionary = avatar_config.duplicate(true)
	var merged: Dictionary = default_config()
	for k in new_cfg.keys():
		if k in ["accessories", "proportions", "accessoryTransforms"] and new_cfg[k] is Dictionary:
			var sub: Dictionary = merged[k].duplicate(true)
			for ak in new_cfg[k].keys():
				sub[ak] = new_cfg[k][ak]
			merged[k] = sub
		else:
			merged[k] = new_cfg[k]
	avatar_config = merged

	# Fast path: if only proportions or accessory Move/Tilt/Resize changed, update live at 60 FPS!
	if _rig_root != null and is_instance_valid(_rig_root):
		var needs_rebuild: bool = (
			str(prev_cfg.get("species", "")) != str(merged.get("species", ""))
			or str(prev_cfg.get("customModelPath", "")) != str(merged.get("customModelPath", ""))
			or str(prev_cfg.get("mobilityAssist", "")) != str(merged.get("mobilityAssist", ""))
			or str(prev_cfg.get("primaryColor", "")) != str(merged.get("primaryColor", ""))
			or str(prev_cfg.get("secondaryColor", "")) != str(merged.get("secondaryColor", ""))
			or str(prev_cfg.get("outfitColor", "")) != str(merged.get("outfitColor", ""))
			or str(prev_cfg.get("eyeColor", "")) != str(merged.get("eyeColor", ""))
			or str(prev_cfg.get("accentColor", "")) != str(merged.get("accentColor", ""))
			or JSON.stringify(prev_cfg.get("accessories", {})) != JSON.stringify(merged.get("accessories", {}))
		)
		if not needs_rebuild:
			_apply_proportions_live()
			_apply_accessory_transforms_live()
			return

	rebuild_avatar()


func set_expression(expr_name: String, value: float) -> void:
	expressions[expr_name] = value
	_apply_expressions_now()


## Drive lip-sync mouth shapes from VRM 1.0 viseme cues (`"sil" | "aa" | "ih" | "ou" | "ee" | "oh"`).
func apply_viseme(viseme: String, weight: float) -> void:
	var w: float = clampf(weight, 0.0, 1.0)
	var v: String = viseme.to_lower()
	var jaw: float = 0.0
	var width_mul: float = 1.0
	var height_mul: float = 0.8
	var funnel: float = 0.0
	var pucker: float = 0.0
	match v:
		"aa":
			jaw = 0.92 * w
			width_mul = 1.08
			height_mul = lerpf(0.85, 3.8, w)
		"oh":
			jaw = 0.65 * w
			width_mul = lerpf(1.0, 0.68, w)
			height_mul = lerpf(0.85, 3.0, w)
			funnel = 0.8 * w
		"ou":
			jaw = 0.36 * w
			width_mul = lerpf(1.0, 0.56, w)
			height_mul = lerpf(0.85, 2.2, w)
			pucker = 0.92 * w
		"ee":
			jaw = 0.32 * w
			width_mul = lerpf(1.0, 1.48, w)
			height_mul = lerpf(0.85, 1.9, w)
		"ih":
			jaw = 0.24 * w
			width_mul = lerpf(1.0, 1.24, w)
			height_mul = lerpf(0.85, 1.45, w)
		_:
			jaw = 0.0
			width_mul = 1.0
			height_mul = 0.8

	expressions["jawOpen"] = jaw
	if _mouth_mesh:
		_mouth_mesh.scale.x = width_mul
		_mouth_mesh.scale.y = height_mul
	if _jaw_pivot:
		_jaw_pivot.rotation_degrees.x = jaw * 8.0

	if _imported_blendshape_meshes.is_empty():
		return
	var vis_weights: Dictionary = {
		"aa": w if v == "aa" else 0.0,
		"ih": w if v == "ih" else 0.0,
		"ou": w if v == "ou" else 0.0,
		"ee": w if v == "ee" else 0.0,
		"oh": w if v == "oh" else 0.0,
		"jawOpen": jaw,
		"mouthFunnel": funnel,
		"mouthPucker": pucker,
	}
	for mi in _imported_blendshape_meshes:
		if not is_instance_valid(mi):
			continue
		for bs_name in vis_weights.keys():
			var idx: int = mi.find_blend_shape_by_name(bs_name)
			if idx != -1:
				mi.set_blend_shape_value(idx, float(vis_weights[bs_name]))


func set_first_person_hidden(hide_head: bool) -> void:
	first_person_hide_head = hide_head
	for n in _head_visuals:
		if is_instance_valid(n):
			n.visible = not hide_head
	# Also hide head/glasses/ear socket accessories in 1st-person so they never clip the camera!
	for sock_name in ["head", "face_glasses", "ear_l", "ear_r"]:
		var sock: Node3D = _sockets.get(sock_name)
		if sock and is_instance_valid(sock):
			sock.visible = not hide_head


## Called by flat-screen `player.gd` (or future VR IK locomotion driver) every frame.
func set_locomotion_state(speed_ratio: float, delta: float) -> void:
	_walk_speed_ratio = clampf(speed_ratio, 0.0, 1.5)
	if _walk_speed_ratio > 0.05:
		_walk_phase += delta * (6.2 + _walk_speed_ratio * 3.8)


func get_socket(socket_name: String) -> Node3D:
	return _sockets.get(socket_name)


func rebuild_avatar() -> void:
	if _rig_root != null and is_instance_valid(_rig_root):
		remove_child(_rig_root)
		_rig_root.queue_free()

	_sockets.clear()
	_imported_blendshape_meshes.clear()
	_tail_segments.clear()
	_head_visuals.clear()
	_hips_pivot = null
	_chest_pivot = null
	_head_pivot = null
	_left_arm_pivot = null
	_right_arm_pivot = null
	_left_leg_pivot = null
	_right_leg_pivot = null
	_ear_l_pivot = null
	_ear_r_pivot = null
	_eyelid_l = null
	_eyelid_r = null
	_pupil_l = null
	_pupil_r = null
	_brow_l = null
	_brow_r = null
	_mouth_mesh = null
	_jaw_pivot = null
	_snout_group = null
	_mobility_root = null
	_wheel_nodes.clear()

	_rig_root = Node3D.new()
	_rig_root.name = "AvatarRigRoot"
	add_child(_rig_root)

	# 1. If the user selected a custom Blender `.vrm` or `.glb` avatar, load it first!
	var custom_path: String = str(avatar_config.get("customModelPath", "")).strip_edges()
	var loaded_custom: Node3D = null
	if not custom_path.is_empty():
		if custom_path.begins_with("res://"):
			loaded_custom = ASSET_LOADER_SCRIPT.try_instantiate_slot(
				custom_path.trim_prefix("res://assets/models/").get_basename()
			)
		else:
			loaded_custom = ASSET_LOADER_SCRIPT.load_external_gltf(custom_path)

	if loaded_custom != null:
		loaded_custom.name = "ImportedCustomAvatar"
		_rig_root.add_child(loaded_custom)
		_bind_imported_avatar_sockets_and_blendshapes(loaded_custom)
	else:
		_build_stylized_humanoid_or_anthro_rig(_rig_root)

	# 2. Build first-class inclusive Mobility & Assistive Chair if selected!
	_build_mobility_assist_gear(_rig_root)

	# 3. Equip all configured accessories & apply live bone proportions + universal fit offsets!
	_equip_all_accessories()
	_apply_proportions_live()
	_apply_accessory_transforms_live()
	set_first_person_hidden(first_person_hide_head)
	_apply_expressions_now()


func _process(delta: float) -> void:
	_time += delta

	# Natural cozy idle blink cycle (adds on top of manual slider / future VR eye tracking)
	if auto_blink_enabled:
		_blink_timer -= delta
		if _blink_timer <= 0.0:
			_blink_pulse = 1.0
			_blink_timer = randf_range(2.6, 5.2)
		elif _blink_pulse > 0.0:
			_blink_pulse = maxf(0.0, _blink_pulse - delta * 6.5)

	var mob_id: String = str(avatar_config.get("mobilityAssist", ""))
	var is_seated: bool = not mob_id.is_empty()
	var props: Dictionary = avatar_config.get("proportions", {})
	var leg_len: float = clampf(float(props.get("legLength", 1.0)), 0.75, 1.30)

	# Animate stylized flat-screen locomotion OR seated futuristic wheelchair / hover chair!
	if _hips_pivot != null:
		var walk_amp: float = clampf(_walk_speed_ratio, 0.0, 1.2)
		if is_seated:
			var hover_bob: float = sin(_time * 2.4) * 0.045 if mob_id == "hover_chair" else 0.0
			_hips_pivot.position.y = (0.70 if mob_id == "hover_chair" else 0.58) + hover_bob
			if _mobility_root and mob_id == "hover_chair":
				_mobility_root.position.y = hover_bob
			# Cozy seated posture: legs extended forward onto footrests, arms relaxed by armrests/rims!
			if _left_leg_pivot:
				_left_leg_pivot.rotation.x = deg_to_rad(78.0)
			if _right_leg_pivot:
				_right_leg_pivot.rotation.x = deg_to_rad(78.0)
			var push_wave: float = sin(_walk_phase) * 0.35 * walk_amp if mob_id == "cyber_wheelchair" else 0.0
			if _left_arm_pivot:
				_left_arm_pivot.rotation.x = deg_to_rad(28.0) + push_wave
				_left_arm_pivot.rotation.z = deg_to_rad(14.0)
			if _right_arm_pivot:
				_right_arm_pivot.rotation.x = deg_to_rad(28.0) + push_wave
				_right_arm_pivot.rotation.z = deg_to_rad(-14.0)
			if _chest_pivot:
				_chest_pivot.rotation.y = 0.0
			# Spin glowing wheelchair wheels live as the learner rolls around Loci!
			for w_node in _wheel_nodes:
				if is_instance_valid(w_node):
					w_node.rotate_x(-_walk_speed_ratio * delta * 6.5)
		else:
			var swing: float = sin(_walk_phase) * 0.52 * walk_amp
			var bob: float = absf(sin(_walk_phase)) * 0.055 * walk_amp + sin(_time * 2.1) * 0.012
			_hips_pivot.position.y = 0.88 * leg_len + bob
			if _left_leg_pivot:
				_left_leg_pivot.rotation.x = swing
			if _right_leg_pivot:
				_right_leg_pivot.rotation.x = -swing
			if _left_arm_pivot:
				_left_arm_pivot.rotation.x = -swing * 0.78
				_left_arm_pivot.rotation.z = deg_to_rad(8.0) + sin(_time * 1.8) * 0.03
			if _right_arm_pivot:
				_right_arm_pivot.rotation.x = swing * 0.78
				_right_arm_pivot.rotation.z = deg_to_rad(-8.0) - sin(_time * 1.8) * 0.03
			if _chest_pivot:
				_chest_pivot.rotation.y = sin(_walk_phase) * 0.06 * walk_amp

	# Springy anthro tail wagging!
	var wag_strength: float = clampf(float(expressions.get("tailWag", 0.35)), 0.0, 1.0)
	for i in range(_tail_segments.size()):
		var seg: Node3D = _tail_segments[i]
		if is_instance_valid(seg):
			var phase_delay: float = float(i) * 0.55
			seg.rotation.y = sin(_time * (2.6 + wag_strength * 4.5) - phase_delay) * (0.12 + wag_strength * 0.28)

	_apply_expressions_now()


# =============================================================================
# Stylized Articulated Human & Anthro Preview Rig (100% Swappable via .vrm/.glb)
# =============================================================================

func _build_stylized_humanoid_or_anthro_rig(root: Node3D) -> void:
	var species_key: String = str(avatar_config.get("species", "anthro_fox"))
	var preset: Dictionary = SPECIES_PRESETS.get(species_key, SPECIES_PRESETS["human"])
	var is_anthro: bool = bool(preset.get("is_anthro", false))

	var primary_col := Color.from_string(str(avatar_config.get("primaryColor", "#d97a45")), Color(0.85, 0.48, 0.27))
	var secondary_col := Color.from_string(str(avatar_config.get("secondaryColor", "#f4ebd6")), Color(0.95, 0.92, 0.84))
	var outfit_col := Color.from_string(str(avatar_config.get("outfitColor", "#2d3b4e")), Color(0.18, 0.23, 0.31))
	var eye_col := Color.from_string(str(avatar_config.get("eyeColor", "#3cdbb2")), Color(0.24, 0.86, 0.70))
	var accent_col := Color.from_string(str(avatar_config.get("accentColor", "#53e0c2")), Color(0.32, 0.88, 0.76))

	var skin_mat := _make_mat(primary_col, 0.72)
	var trim_fur_mat := _make_mat(secondary_col, 0.78)
	var outfit_mat := _make_mat(outfit_col, 0.68)
	var accent_mat := _make_mat(accent_col, 0.25, true, 1.3)
	var eye_white_mat := _make_mat(Color(0.97, 0.98, 1.0), 0.18)
	var pupil_mat := _make_mat(eye_col, 0.12, true, 0.85)
	var dark_mat := _make_mat(Color(0.10, 0.10, 0.14), 0.45)

	# --- HIPS & WAIST ---
	_hips_pivot = Node3D.new()
	_hips_pivot.name = "Hips"
	_hips_pivot.position = Vector3(0.0, 0.88, 0.0)
	root.add_child(_hips_pivot)

	var pelvis := MeshInstance3D.new()
	var pel_cyl := CylinderMesh.new()
	pel_cyl.top_radius = 0.145
	pel_cyl.bottom_radius = 0.135
	pel_cyl.height = 0.18
	pelvis.mesh = pel_cyl
	pelvis.material_override = outfit_mat
	_hips_pivot.add_child(pelvis)

	_register_socket("waist", _hips_pivot, Vector3(0.0, 0.02, 0.0))

	# --- LEGS & FEET (Full articulated limbs!) ---
	_left_leg_pivot = _build_limb(_hips_pivot, "LeftLeg", Vector3(-0.095, -0.06, 0.0), 0.42, 0.40, 0.055, outfit_mat, skin_mat, "foot_l")
	_right_leg_pivot = _build_limb(_hips_pivot, "RightLeg", Vector3(0.095, -0.06, 0.0), 0.42, 0.40, 0.055, outfit_mat, skin_mat, "foot_r")

	# --- CHEST & SPINE ---
	_chest_pivot = Node3D.new()
	_chest_pivot.name = "Chest"
	_chest_pivot.position = Vector3(0.0, 0.10, 0.0)
	_hips_pivot.add_child(_chest_pivot)

	var torso := MeshInstance3D.new()
	var tor_cap := CapsuleMesh.new()
	tor_cap.radius = 0.155
	tor_cap.height = 0.48
	torso.mesh = tor_cap
	torso.material_override = outfit_mat
	torso.position = Vector3(0.0, 0.24, 0.0)
	_chest_pivot.add_child(torso)

	# Glowing cyberpunk-solarpunk chest trim badge
	var chest_stripe := MeshInstance3D.new()
	var cs_box := BoxMesh.new()
	cs_box.size = Vector3(0.14, 0.025, 0.03)
	chest_stripe.mesh = cs_box
	chest_stripe.material_override = accent_mat
	chest_stripe.position = Vector3(0.0, 0.30, -0.148)
	_chest_pivot.add_child(chest_stripe)

	_register_socket("chest", _chest_pivot, Vector3(0.0, 0.28, -0.155))
	_register_socket("back", _chest_pivot, Vector3(0.0, 0.29, 0.155))
	_register_socket("neck", _chest_pivot, Vector3(0.0, 0.47, 0.0))

	# --- ARMS & HANDS (Full articulated limbs!) ---
	_left_arm_pivot = _build_arm(_chest_pivot, "LeftArm", Vector3(-0.20, 0.42, 0.0), outfit_mat, skin_mat, "hand_l")
	_right_arm_pivot = _build_arm(_chest_pivot, "RightArm", Vector3(0.20, 0.42, 0.0), outfit_mat, skin_mat, "hand_r")

	# --- NECK & HEAD ---
	var neck_mesh := MeshInstance3D.new()
	var nk_cyl := CylinderMesh.new()
	nk_cyl.top_radius = 0.052
	nk_cyl.bottom_radius = 0.058
	nk_cyl.height = 0.10
	neck_mesh.mesh = nk_cyl
	neck_mesh.material_override = skin_mat
	neck_mesh.position = Vector3(0.0, 0.49, 0.0)
	_chest_pivot.add_child(neck_mesh)

	_head_pivot = Node3D.new()
	_head_pivot.name = "Head"
	_head_pivot.position = Vector3(0.0, 0.56, 0.0)
	_chest_pivot.add_child(_head_pivot)

	var cranium := MeshInstance3D.new()
	var cr_sph := SphereMesh.new()
	cr_sph.radius = 0.145
	cr_sph.height = 0.30
	cranium.mesh = cr_sph
	cranium.material_override = skin_mat
	cranium.position = Vector3(0.0, 0.13, 0.0)
	_head_pivot.add_child(cranium)
	_head_visuals.append(cranium)

	# Hair tuft / human hair cap OR fluffy anthro cheek tufts!
	var hair_cap := MeshInstance3D.new()
	var hc_sph := SphereMesh.new()
	hc_sph.radius = 0.152
	hc_sph.height = 0.18
	hc_sph.is_hemisphere = true
	hair_cap.mesh = hc_sph
	hair_cap.material_override = trim_fur_mat
	hair_cap.position = Vector3(0.0, 0.17, 0.015)
	_head_pivot.add_child(hair_cap)
	_head_visuals.append(hair_cap)

	# Expressive Eyes + Pupils + Eyelids + Brows (faces `-Z` forward!)
	for side_idx in [-1.0, 1.0]:
		var eye_x: float = side_idx * 0.054
		var eye_bg := MeshInstance3D.new()
		var eb_sph := SphereMesh.new()
		eb_sph.radius = 0.028
		eb_sph.height = 0.056
		eye_bg.mesh = eb_sph
		eye_bg.material_override = eye_white_mat
		eye_bg.position = Vector3(eye_x, 0.145, -0.125)
		eye_bg.scale = Vector3(1.0, 1.15, 0.55)
		_head_pivot.add_child(eye_bg)
		_head_visuals.append(eye_bg)

		var pupil := MeshInstance3D.new()
		var pu_sph := SphereMesh.new()
		pu_sph.radius = 0.016
		pu_sph.height = 0.032
		pupil.mesh = pu_sph
		pupil.material_override = pupil_mat
		pupil.position = Vector3(eye_x, 0.145, -0.138)
		pupil.scale = Vector3(1.0, 1.15, 0.45)
		_head_pivot.add_child(pupil)
		_head_visuals.append(pupil)

		var lid := MeshInstance3D.new()
		var lid_box := BoxMesh.new()
		lid_box.size = Vector3(0.062, 0.066, 0.025)
		lid.mesh = lid_box
		lid.material_override = skin_mat
		lid.position = Vector3(eye_x, 0.178, -0.136)
		lid.scale = Vector3(1.0, 0.05, 1.0)
		_head_pivot.add_child(lid)
		_head_visuals.append(lid)

		var brow := MeshInstance3D.new()
		var br_box := BoxMesh.new()
		br_box.size = Vector3(0.056, 0.013, 0.016)
		brow.mesh = br_box
		brow.material_override = trim_fur_mat
		brow.position = Vector3(eye_x, 0.192, -0.134)
		_head_pivot.add_child(brow)
		_head_visuals.append(brow)

		if side_idx < 0.0:
			_pupil_l = pupil
			_eyelid_l = lid
			_brow_l = brow
		else:
			_pupil_r = pupil
			_eyelid_r = lid
			_brow_r = brow

	# Anthro Muzzle + Nose OR Human Mouth/Jaw
	var snout_len: float = float(preset.get("snout_len", 0.0))
	_jaw_pivot = Node3D.new()
	_jaw_pivot.name = "Jaw"
	_jaw_pivot.position = Vector3(0.0, 0.085, -0.115)
	_head_pivot.add_child(_jaw_pivot)
	_head_visuals.append(_jaw_pivot)

	if is_anthro and snout_len > 0.01:
		_snout_group = Node3D.new()
		_snout_group.name = "AnthroSnout"
		_snout_group.position = Vector3(0.0, 0.105, -0.12)
		_head_pivot.add_child(_snout_group)
		_head_visuals.append(_snout_group)

		var snout := MeshInstance3D.new()
		var sn_box := BoxMesh.new()
		sn_box.size = Vector3(0.085, 0.062, snout_len)
		snout.mesh = sn_box
		snout.material_override = trim_fur_mat
		snout.position = Vector3(0.0, 0.0, -snout_len * 0.45)
		_snout_group.add_child(snout)

		var nose := MeshInstance3D.new()
		var n_sph := SphereMesh.new()
		n_sph.radius = 0.020
		n_sph.height = 0.040
		nose.mesh = n_sph
		nose.material_override = dark_mat
		nose.position = Vector3(0.0, 0.013, -snout_len * 0.92)
		_snout_group.add_child(nose)

	_mouth_mesh = MeshInstance3D.new()
	var m_box := BoxMesh.new()
	m_box.size = Vector3(0.062, 0.014, 0.020)
	_mouth_mesh.mesh = m_box
	_mouth_mesh.material_override = dark_mat
	_mouth_mesh.position = Vector3(0.0, -0.012, -snout_len * 0.65 - 0.018)
	_jaw_pivot.add_child(_mouth_mesh)

	# Anthro Articulated Ears OR Human Side Ears
	var ear_len: float = float(preset.get("ear_len", 0.0))
	var ear_w: float = float(preset.get("ear_width", 0.07))
	if is_anthro and ear_len > 0.01:
		for s in [-1.0, 1.0]:
			var ep := Node3D.new()
			ep.position = Vector3(s * 0.085, 0.245, 0.0)
			ep.rotation_degrees = Vector3(6.0, 0.0, -s * 16.0)
			_head_pivot.add_child(ep)
			_head_visuals.append(ep)

			var ear_outer := MeshInstance3D.new()
			var eo_cyl := CylinderMesh.new()
			eo_cyl.top_radius = 0.012
			eo_cyl.bottom_radius = ear_w
			eo_cyl.height = ear_len
			ear_outer.mesh = eo_cyl
			ear_outer.material_override = skin_mat
			ear_outer.position = Vector3(0.0, ear_len * 0.48, 0.0)
			ep.add_child(ear_outer)

			var ear_inner := MeshInstance3D.new()
			var ei_cyl := CylinderMesh.new()
			ei_cyl.top_radius = 0.008
			ei_cyl.bottom_radius = ear_w * 0.58
			ei_cyl.height = ear_len * 0.78
			ear_inner.mesh = ei_cyl
			ear_inner.material_override = trim_fur_mat
			ear_inner.position = Vector3(0.0, ear_len * 0.44, -ear_w * 0.35)
			ep.add_child(ear_inner)

			if s < 0.0:
				_ear_l_pivot = ep
				_register_socket("ear_l", ep, Vector3(0.0, ear_len * 0.35, 0.0))
			else:
				_ear_r_pivot = ep
				_register_socket("ear_r", ep, Vector3(0.0, ear_len * 0.35, 0.0))
	else:
		_register_socket("ear_l", _head_pivot, Vector3(-0.145, 0.135, 0.0))
		_register_socket("ear_r", _head_pivot, Vector3(0.145, 0.135, 0.0))

	_register_socket("head", _head_pivot, Vector3(0.0, 0.275, 0.0))
	_register_socket("face_glasses", _head_pivot, Vector3(0.0, 0.145, -0.142))

	# Anthro Segmented Spring Tail!
	_register_socket("tail_base", _hips_pivot, Vector3(0.0, 0.0, 0.145))
	var tail_len: float = float(preset.get("tail_len", 0.0))
	if is_anthro and tail_len > 0.05:
		var tail_parent: Node3D = _sockets["tail_base"]
		var seg_count: int = 3 if tail_len > 0.3 else 1
		var seg_len: float = tail_len / float(seg_count)
		for seg_i in range(seg_count):
			var seg_pivot := Node3D.new()
			seg_pivot.position = Vector3(0.0, 0.0, seg_len * 0.85 if seg_i > 0 else 0.02)
			seg_pivot.rotation_degrees = Vector3(14.0 if seg_i == 0 else 8.0, 0.0, 0.0)
			tail_parent.add_child(seg_pivot)
			_tail_segments.append(seg_pivot)

			var t_mesh := MeshInstance3D.new()
			var t_cap := CapsuleMesh.new()
			t_cap.radius = 0.072 if seg_i < seg_count - 1 else 0.062
			t_cap.height = seg_len + 0.08
			t_mesh.mesh = t_cap
			t_mesh.material_override = trim_fur_mat if seg_i == seg_count - 1 else skin_mat
			t_mesh.rotation_degrees = Vector3(90.0, 0.0, 0.0)
			t_mesh.position = Vector3(0.0, 0.0, seg_len * 0.45)
			seg_pivot.add_child(t_mesh)
			tail_parent = seg_pivot


func _build_limb(
	parent: Node3D,
	limb_name: String,
	pos: Vector3,
	upper_len: float,
	lower_len: float,
	radius: float,
	upper_mat: StandardMaterial3D,
	shoe_mat: StandardMaterial3D,
	foot_socket_name: String
) -> Node3D:
	var pivot := Node3D.new()
	pivot.name = limb_name
	pivot.position = pos
	parent.add_child(pivot)

	var leg_mesh := MeshInstance3D.new()
	var cap := CapsuleMesh.new()
	cap.radius = radius
	cap.height = upper_len + lower_len
	leg_mesh.mesh = cap
	leg_mesh.material_override = upper_mat
	leg_mesh.position = Vector3(0.0, -(upper_len + lower_len) * 0.48, 0.0)
	pivot.add_child(leg_mesh)

	var foot := MeshInstance3D.new()
	var f_box := BoxMesh.new()
	f_box.size = Vector3(0.095, 0.065, 0.19)
	foot.mesh = f_box
	foot.material_override = shoe_mat
	foot.position = Vector3(0.0, -(upper_len + lower_len) + 0.03, -0.04)
	pivot.add_child(foot)

	_register_socket(foot_socket_name, pivot, Vector3(0.0, -(upper_len + lower_len) + 0.04, -0.02))
	return pivot


func _build_arm(
	parent: Node3D,
	arm_name: String,
	pos: Vector3,
	sleeve_mat: StandardMaterial3D,
	hand_mat: StandardMaterial3D,
	hand_socket_name: String
) -> Node3D:
	var pivot := Node3D.new()
	pivot.name = arm_name
	pivot.position = pos
	parent.add_child(pivot)

	var arm_mesh := MeshInstance3D.new()
	var cap := CapsuleMesh.new()
	cap.radius = 0.044
	cap.height = 0.56
	arm_mesh.mesh = cap
	arm_mesh.material_override = sleeve_mat
	arm_mesh.position = Vector3(0.0, -0.26, 0.0)
	pivot.add_child(arm_mesh)

	var hand := MeshInstance3D.new()
	var h_sph := SphereMesh.new()
	h_sph.radius = 0.048
	h_sph.height = 0.096
	hand.mesh = h_sph
	hand.material_override = hand_mat
	hand.position = Vector3(0.0, -0.56, 0.0)
	pivot.add_child(hand)

	_register_socket(hand_socket_name, pivot, Vector3(0.0, -0.56, -0.04))
	return pivot


func _register_socket(socket_name: String, parent: Node3D, local_pos: Vector3) -> void:
	var sock := Node3D.new()
	sock.name = "socket_" + socket_name
	sock.position = local_pos
	parent.add_child(sock)
	_sockets[socket_name] = sock


# =============================================================================
# Imported Blender `.vrm` / `.glb` Auto-Binding (Skeleton + ARKit Blendshapes!)
# =============================================================================

func _bind_imported_avatar_sockets_and_blendshapes(imported_root: Node3D) -> void:
	var skel: Skeleton3D = _find_first_skeleton(imported_root)
	_collect_blendshape_meshes(imported_root)

	# Map our 13 standard sockets onto matching `SkeletonProfileHumanoid` bones!
	var bone_candidates: Dictionary = {
		"head": ["Head", "head", "J_Bip_C_Head"],
		"face_glasses": ["Head", "head", "J_Bip_C_Head"],
		"ear_l": ["Head", "head", "J_Bip_C_Head"],
		"ear_r": ["Head", "head", "J_Bip_C_Head"],
		"neck": ["Neck", "neck", "J_Bip_C_Neck"],
		"chest": ["UpperChest", "Chest", "chest", "J_Bip_C_UpperChest", "J_Bip_C_Chest"],
		"back": ["UpperChest", "Chest", "chest", "J_Bip_C_UpperChest", "J_Bip_C_Chest"],
		"waist": ["Hips", "hips", "J_Bip_C_Hips"],
		"tail_base": ["Hips", "hips", "J_Bip_C_Hips"],
		"hand_l": ["LeftHand", "left_hand", "J_Bip_L_Hand"],
		"hand_r": ["RightHand", "right_hand", "J_Bip_R_Hand"],
		"foot_l": ["LeftFoot", "left_foot", "J_Bip_L_Foot"],
		"foot_r": ["RightFoot", "right_foot", "J_Bip_R_Foot"],
	}

	for sock_name in STANDARD_SOCKETS:
		if skel != null:
			var matched_bone: String = ""
			for cand in bone_candidates.get(sock_name, []):
				if skel.find_bone(cand) != -1:
					matched_bone = cand
					break
			if matched_bone != "":
				var attach := BoneAttachment3D.new()
				attach.name = "socket_" + sock_name
				attach.bone_name = matched_bone
				skel.add_child(attach)
				_sockets[sock_name] = attach
				continue
		# Fallback socket anchored to root if the custom `.glb` isn't rigged yet
		_register_socket(sock_name, imported_root, Vector3(0.0, 1.45 if sock_name == "head" else 1.0, 0.0))


func _find_first_skeleton(node: Node) -> Skeleton3D:
	if node is Skeleton3D:
		return node as Skeleton3D
	for child in node.get_children():
		var found: Skeleton3D = _find_first_skeleton(child)
		if found != null:
			return found
	return null


func _collect_blendshape_meshes(node: Node) -> void:
	if node is MeshInstance3D:
		var mi := node as MeshInstance3D
		if mi.get_blend_shape_count() > 0:
			_imported_blendshape_meshes.append(mi)
	for child in node.get_children():
		_collect_blendshape_meshes(child)


# =============================================================================
# Modular Accessory Equipping (Drop-In `.glb` OR Starter Procedural Props)
# =============================================================================

func _equip_all_accessories() -> void:
	var acc_map: Dictionary = avatar_config.get("accessories", {})
	var accent_col := Color.from_string(str(avatar_config.get("accentColor", "#53e0c2")), Color(0.32, 0.88, 0.76))

	for sock_name in _sockets.keys():
		var sock: Node3D = _sockets[sock_name]
		for child in sock.get_children():
			if child.name.begins_with("EquippedAccessory_"):
				sock.remove_child(child)
				child.queue_free()

		var acc_id: String = str(acc_map.get(sock_name, "")).strip_edges()
		if acc_id.is_empty():
			continue

		var acc_node: Node3D = null
		# 1. Check if `acc_id` is an external `.glb` path or project drop-in file
		if acc_id.ends_with(".glb") or acc_id.ends_with(".gltf") or acc_id.ends_with(".vrm"):
			if FileAccess.file_exists(acc_id):
				acc_node = ASSET_LOADER_SCRIPT.load_external_gltf(acc_id)
		else:
			# Check `res://assets/models/accessories/<sock>_<id>.glb` first!
			acc_node = ASSET_LOADER_SCRIPT.try_instantiate_slot("accessories/%s_%s" % [sock_name, acc_id])
			if acc_node == null:
				acc_node = ASSET_LOADER_SCRIPT.try_instantiate_slot("accessories/%s" % acc_id)

		# 2. Fallback to starter built-in geometric accessory so user can test immediately
		if acc_node == null:
			acc_node = _build_starter_accessory(acc_id, accent_col)

		if acc_node != null:
			acc_node.name = "EquippedAccessory_" + sock_name
			sock.add_child(acc_node)


func _build_starter_accessory(acc_id: String, accent_col: Color) -> Node3D:
	var root := Node3D.new()
	var brass := _make_mat(Color(0.80, 0.64, 0.32), 0.28)
	brass.metallic = 0.75
	var leaf_mat := _make_mat(Color(0.24, 0.78, 0.46), 0.55)
	var glow := _make_mat(accent_col, 0.18, true, 1.8)
	var fabric := _make_mat(Color(0.54, 0.24, 0.34), 0.85)
	var leather := _make_mat(Color(0.42, 0.26, 0.16), 0.72)

	match acc_id:
		"witch_hat":
			var hat_mat := _make_mat(Color(0.28, 0.18, 0.42), 0.72)
			var brim := MeshInstance3D.new()
			var br_cyl := CylinderMesh.new()
			br_cyl.top_radius = 0.25
			br_cyl.bottom_radius = 0.27
			br_cyl.height = 0.025
			brim.mesh = br_cyl
			brim.material_override = hat_mat
			brim.position = Vector3(0.0, 0.0, 0.0)
			root.add_child(brim)
			var ribbon := MeshInstance3D.new()
			var rb_cyl := CylinderMesh.new()
			rb_cyl.top_radius = 0.135
			rb_cyl.bottom_radius = 0.145
			rb_cyl.height = 0.055
			ribbon.mesh = rb_cyl
			ribbon.material_override = glow
			ribbon.position = Vector3(0.0, 0.035, 0.0)
			root.add_child(ribbon)
			var cone := MeshInstance3D.new()
			var cn_cyl := CylinderMesh.new()
			cn_cyl.top_radius = 0.012
			cn_cyl.bottom_radius = 0.132
			cn_cyl.height = 0.34
			cone.mesh = cn_cyl
			cone.material_override = hat_mat
			cone.position = Vector3(0.0, 0.21, 0.03)
			cone.rotation_degrees = Vector3(-14.0, 0.0, 5.0)
			root.add_child(cone)
		"leaf_crown":
			var band := MeshInstance3D.new()
			var tor := TorusMesh.new()
			tor.inner_radius = 0.115
			tor.outer_radius = 0.138
			band.mesh = tor
			band.material_override = brass
			band.position = Vector3(0.0, -0.02, 0.0)
			root.add_child(band)
			for i in range(6):
				var a: float = float(i) * (TAU / 6.0)
				var leaf := MeshInstance3D.new()
				var sph := SphereMesh.new()
				sph.radius = 0.036
				sph.height = 0.072
				leaf.mesh = sph
				leaf.material_override = leaf_mat
				leaf.position = Vector3(sin(a) * 0.135, 0.015, -cos(a) * 0.135)
				leaf.scale = Vector3(0.65, 1.4, 0.35)
				leaf.rotation.y = a
				root.add_child(leaf)
		"scholar_beret":
			var cap := MeshInstance3D.new()
			var cyl := CylinderMesh.new()
			cyl.top_radius = 0.165
			cyl.bottom_radius = 0.13
			cyl.height = 0.075
			cap.mesh = cyl
			cap.material_override = fabric
			cap.position = Vector3(0.02, 0.01, 0.01)
			cap.rotation_degrees = Vector3(0.0, 0.0, -10.0)
			root.add_child(cap)
		"round_spectacles":
			for s in [-1.0, 1.0]:
				var rim := MeshInstance3D.new()
				var r_tor := TorusMesh.new()
				r_tor.inner_radius = 0.028
				r_tor.outer_radius = 0.035
				rim.mesh = r_tor
				rim.material_override = brass
				rim.rotation_degrees = Vector3(90.0, 0.0, 0.0)
				rim.position = Vector3(s * 0.054, 0.0, -0.012)
				root.add_child(rim)
			var bridge := MeshInstance3D.new()
			var br := BoxMesh.new()
			br.size = Vector3(0.044, 0.008, 0.008)
			bridge.mesh = br
			bridge.material_override = brass
			bridge.position = Vector3(0.0, 0.004, -0.012)
			root.add_child(bridge)
		"cyber_visor":
			var visor := MeshInstance3D.new()
			var v_box := BoxMesh.new()
			v_box.size = Vector3(0.24, 0.064, 0.05)
			visor.mesh = v_box
			var v_mat := _make_mat(Color(accent_col.r, accent_col.g, accent_col.b, 0.72), 0.12, true, 1.6)
			v_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			visor.material_override = v_mat
			visor.position = Vector3(0.0, 0.0, -0.01)
			root.add_child(visor)
		"scholar_scarf":
			var scarf_ring := MeshInstance3D.new()
			var w_tor := TorusMesh.new()
			w_tor.inner_radius = 0.075
			w_tor.outer_radius = 0.125
			scarf_ring.mesh = w_tor
			scarf_ring.material_override = fabric
			root.add_child(scarf_ring)
			var tail := MeshInstance3D.new()
			var t_box := BoxMesh.new()
			t_box.size = Vector3(0.085, 0.26, 0.024)
			tail.mesh = t_box
			tail.material_override = fabric
			tail.position = Vector3(0.06, -0.14, -0.12)
			tail.rotation_degrees = Vector3(-12.0, 0.0, 6.0)
			root.add_child(tail)
		"holo_satchel":
			var pack := MeshInstance3D.new()
			var p_box := BoxMesh.new()
			p_box.size = Vector3(0.24, 0.28, 0.11)
			pack.mesh = p_box
			pack.material_override = leather
			pack.position = Vector3(0.0, -0.02, 0.055)
			root.add_child(pack)
			var clasp := MeshInstance3D.new()
			var c_box := BoxMesh.new()
			c_box.size = Vector3(0.10, 0.035, 0.025)
			clasp.mesh = c_box
			clasp.material_override = glow
			clasp.position = Vector3(0.0, 0.02, 0.112)
			root.add_child(clasp)
		"solar_wings":
			var w_mat := _make_mat(Color(accent_col.r, accent_col.g, accent_col.b, 0.48), 0.15, true, 1.35)
			w_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
			for s in [-1.0, 1.0]:
				var wing := MeshInstance3D.new()
				var wb := BoxMesh.new()
				wb.size = Vector3(0.46, 0.28, 0.018)
				wing.mesh = wb
				wing.material_override = w_mat
				wing.position = Vector3(s * 0.28, 0.06, 0.09)
				wing.rotation_degrees = Vector3(0.0, s * -28.0, s * 16.0)
				root.add_child(wing)
		"pocket_lantern":
			var lan := MeshInstance3D.new()
			var l_cyl := CylinderMesh.new()
			l_cyl.top_radius = 0.048
			l_cyl.bottom_radius = 0.048
			l_cyl.height = 0.14
			lan.mesh = l_cyl
			lan.material_override = _make_mat(Color(1.0, 0.85, 0.45), 0.15, true, 2.2)
			lan.position = Vector3(0.0, -0.09, -0.04)
			root.add_child(lan)
		"guide_cane":
			var shaft := MeshInstance3D.new()
			var sh_cyl := CylinderMesh.new()
			sh_cyl.top_radius = 0.012
			sh_cyl.bottom_radius = 0.010
			sh_cyl.height = 1.15
			shaft.mesh = sh_cyl
			shaft.material_override = _make_mat(Color(0.95, 0.96, 1.0), 0.25)
			shaft.position = Vector3(0.0, -0.42, -0.35)
			shaft.rotation_degrees = Vector3(-35.0, 0.0, 0.0)
			root.add_child(shaft)
			var tip := MeshInstance3D.new()
			var tp_sph := SphereMesh.new()
			tp_sph.radius = 0.024
			tp_sph.height = 0.048
			tip.mesh = tp_sph
			tip.material_override = glow
			tip.position = Vector3(0.0, -0.88, -0.68)
			root.add_child(tip)
		"cyber_hearing_aid":
			var pod := MeshInstance3D.new()
			var pd_cap := CapsuleMesh.new()
			pd_cap.radius = 0.014
			pd_cap.height = 0.052
			pod.mesh = pd_cap
			pod.material_override = glow
			pod.position = Vector3(0.0, -0.01, 0.012)
			pod.rotation_degrees = Vector3(22.0, 0.0, 0.0)
			root.add_child(pod)
		_:
			root.queue_free()
			return null

	return root


# =============================================================================
# Live Bone Proportions, Universal Accessory Fit & Inclusive Mobility Chairs
# =============================================================================

func _apply_proportions_live() -> void:
	if _rig_root == null or not is_instance_valid(_rig_root):
		return
	var h_scale: float = clampf(float(avatar_config.get("heightScale", 1.0)), 0.70, 1.35)
	var b_scale: float = clampf(float(avatar_config.get("buildScale", 1.0)), 0.75, 1.35)
	_rig_root.scale = Vector3(b_scale, h_scale, b_scale)

	var props: Dictionary = avatar_config.get("proportions", {})
	var shoulder_w: float = clampf(float(props.get("shoulderWidth", 1.0)), 0.78, 1.32)
	var leg_len: float = clampf(float(props.get("legLength", 1.0)), 0.75, 1.30)
	var arm_len: float = clampf(float(props.get("armLength", 1.0)), 0.80, 1.25)
	var head_sz: float = clampf(float(props.get("headSize", 1.0)), 0.78, 1.30)
	var ear_sz: float = clampf(float(props.get("earScale", 1.0)), 0.50, 1.65)
	var snout_sz: float = clampf(float(props.get("snoutScale", 1.0)), 0.30, 1.60)
	var tail_sz: float = clampf(float(props.get("tailScale", 1.0)), 0.40, 1.65)

	if _chest_pivot:
		_chest_pivot.scale = Vector3(shoulder_w, 1.0, 1.0)
	if _left_arm_pivot:
		_left_arm_pivot.position.x = -0.20 * shoulder_w
		_left_arm_pivot.scale = Vector3(1.0 / shoulder_w, arm_len, 1.0)
	if _right_arm_pivot:
		_right_arm_pivot.position.x = 0.20 * shoulder_w
		_right_arm_pivot.scale = Vector3(1.0 / shoulder_w, arm_len, 1.0)
	if _left_leg_pivot:
		_left_leg_pivot.scale = Vector3(1.0, leg_len, 1.0)
	if _right_leg_pivot:
		_right_leg_pivot.scale = Vector3(1.0, leg_len, 1.0)
	if _head_pivot:
		_head_pivot.scale = Vector3(head_sz / shoulder_w, head_sz, head_sz)
	if _ear_l_pivot:
		_ear_l_pivot.scale = Vector3(ear_sz, ear_sz, ear_sz)
	if _ear_r_pivot:
		_ear_r_pivot.scale = Vector3(ear_sz, ear_sz, ear_sz)
	if _snout_group:
		_snout_group.scale = Vector3(1.0, 1.0, snout_sz)
	var tail_sock: Node3D = _sockets.get("tail_base")
	if tail_sock and is_instance_valid(tail_sock):
		tail_sock.scale = Vector3(tail_sz, tail_sz, tail_sz)


func _apply_accessory_transforms_live() -> void:
	var xf_map: Dictionary = avatar_config.get("accessoryTransforms", {})
	for sock_name in _sockets.keys():
		var sock: Node3D = _sockets[sock_name]
		if sock == null or not is_instance_valid(sock):
			continue
		var acc_node: Node = sock.get_node_or_null("EquippedAccessory_" + sock_name)
		if acc_node == null or not (acc_node is Node3D):
			continue
		var xf: Dictionary = xf_map.get(sock_name, {})
		var px: float = clampf(float(xf.get("posX", 0.0)), -0.35, 0.35)
		var py: float = clampf(float(xf.get("posY", 0.0)), -0.35, 0.35)
		var pz: float = clampf(float(xf.get("posZ", 0.0)), -0.35, 0.35)
		var rx: float = clampf(float(xf.get("rotX", 0.0)), -60.0, 60.0)
		var sc: float = clampf(float(xf.get("scale", 1.0)), 0.45, 1.85)
		(acc_node as Node3D).position = Vector3(px, py, pz)
		(acc_node as Node3D).rotation_degrees = Vector3(rx, 0.0, 0.0)
		(acc_node as Node3D).scale = Vector3(sc, sc, sc)


func _build_mobility_assist_gear(root: Node3D) -> void:
	var mob_id: String = str(avatar_config.get("mobilityAssist", "")).strip_edges()
	if mob_id.is_empty():
		return

	_mobility_root = Node3D.new()
	_mobility_root.name = "MobilityAssistGear"
	root.add_child(_mobility_root)

	# Drop-in Blender override: drop `assets/models/accessories/mobility_cyber_wheelchair.glb` etc.!
	var custom_mob: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("accessories/mobility_" + mob_id)
	if custom_mob != null:
		_mobility_root.add_child(custom_mob)
		return

	var accent_col := Color.from_string(str(avatar_config.get("accentColor", "#17e8e2")), Color(0.09, 0.91, 0.89))
	var pink_col := Color.from_string(str(avatar_config.get("secondaryColor", "#f42eb1")), Color(0.96, 0.18, 0.69))
	var frame_mat := _make_mat(Color(0.09, 0.09, 0.13), 0.32)
	frame_mat.metallic = 0.65
	var cushion_mat := _make_mat(Color(0.20, 0.18, 0.28), 0.78)
	var cyan_glow := _make_mat(accent_col, 0.18, true, 1.5)
	var pink_glow := _make_mat(pink_col, 0.18, true, 1.35)

	if mob_id == "cyber_wheelchair":
		# Sleek futuristic matte-black & glowing cyan/pink sport wheelchair!
		var seat := MeshInstance3D.new()
		var s_box := BoxMesh.new()
		s_box.size = Vector3(0.48, 0.08, 0.44)
		seat.mesh = s_box
		seat.material_override = cushion_mat
		seat.position = Vector3(0.0, 0.48, -0.02)
		_mobility_root.add_child(seat)

		var backrest := MeshInstance3D.new()
		var br_box := BoxMesh.new()
		br_box.size = Vector3(0.46, 0.56, 0.07)
		backrest.mesh = br_box
		backrest.material_override = frame_mat
		backrest.position = Vector3(0.0, 0.78, 0.18)
		backrest.rotation_degrees = Vector3(8.0, 0.0, 0.0)
		_mobility_root.add_child(backrest)

		var back_neon := MeshInstance3D.new()
		var bn_box := BoxMesh.new()
		bn_box.size = Vector3(0.38, 0.04, 0.08)
		back_neon.mesh = bn_box
		back_neon.material_override = pink_glow
		back_neon.position = Vector3(0.0, 0.96, 0.20)
		_mobility_root.add_child(back_neon)

		# Sleek glowing footrest bar
		var foot_bar := MeshInstance3D.new()
		var fb_box := BoxMesh.new()
		fb_box.size = Vector3(0.40, 0.04, 0.18)
		foot_bar.mesh = fb_box
		foot_bar.material_override = frame_mat
		foot_bar.position = Vector3(0.0, 0.22, -0.36)
		_mobility_root.add_child(foot_bar)

		# Dual futuristic angled sport wheels with spinning neon cyan & pink rims!
		for s in [-1.0, 1.0]:
			var wheel_pivot := Node3D.new()
			wheel_pivot.position = Vector3(s * 0.32, 0.36, 0.02)
			wheel_pivot.rotation_degrees = Vector3(0.0, 0.0, s * -6.0)
			_mobility_root.add_child(wheel_pivot)
			_wheel_nodes.append(wheel_pivot)

			var tire := MeshInstance3D.new()
			var t_tor := TorusMesh.new()
			t_tor.inner_radius = 0.30
			t_tor.outer_radius = 0.36
			tire.mesh = t_tor
			tire.material_override = frame_mat
			tire.rotation_degrees = Vector3(0.0, 0.0, 90.0)
			wheel_pivot.add_child(tire)

			var neon_rim := MeshInstance3D.new()
			var nr_tor := TorusMesh.new()
			nr_tor.inner_radius = 0.25
			nr_tor.outer_radius = 0.29
			neon_rim.mesh = nr_tor
			neon_rim.material_override = cyan_glow
			neon_rim.rotation_degrees = Vector3(0.0, 0.0, 90.0)
			wheel_pivot.add_child(neon_rim)

			for sp_i in range(3):
				var spoke := MeshInstance3D.new()
				var sp_box := BoxMesh.new()
				sp_box.size = Vector3(0.03, 0.54, 0.03)
				spoke.mesh = sp_box
				spoke.material_override = pink_glow if sp_i == 0 else frame_mat
				spoke.rotation_degrees = Vector3(float(sp_i) * 60.0, 0.0, 0.0)
				wheel_pivot.add_child(spoke)

	elif mob_id == "hover_chair":
		# Cozy Solarpunk-Cyberpunk Anti-Gravity Floating Chair Pod!
		var base_pod := MeshInstance3D.new()
		var bp_cyl := CylinderMesh.new()
		bp_cyl.top_radius = 0.42
		bp_cyl.bottom_radius = 0.32
		bp_cyl.height = 0.24
		base_pod.mesh = bp_cyl
		base_pod.material_override = frame_mat
		base_pod.position = Vector3(0.0, 0.48, 0.0)
		_mobility_root.add_child(base_pod)

		var hover_ring := MeshInstance3D.new()
		var hr_tor := TorusMesh.new()
		hr_tor.inner_radius = 0.34
		hr_tor.outer_radius = 0.42
		hover_ring.mesh = hr_tor
		hover_ring.material_override = cyan_glow
		hover_ring.position = Vector3(0.0, 0.30, 0.0)
		_mobility_root.add_child(hover_ring)

		var outer_ring := MeshInstance3D.new()
		var or_tor := TorusMesh.new()
		or_tor.inner_radius = 0.48
		or_tor.outer_radius = 0.52
		outer_ring.mesh = or_tor
		outer_ring.material_override = pink_glow
		outer_ring.position = Vector3(0.0, 0.44, 0.0)
		_mobility_root.add_child(outer_ring)

		var shell := MeshInstance3D.new()
		var sh_box := BoxMesh.new()
		sh_box.size = Vector3(0.56, 0.68, 0.12)
		shell.mesh = sh_box
		shell.material_override = cushion_mat
		shell.position = Vector3(0.0, 0.88, 0.24)
		shell.rotation_degrees = Vector3(10.0, 0.0, 0.0)
		_mobility_root.add_child(shell)


# =============================================================================
# Hardware-Agnostic ARKit 52 / Unified Expressions Application
# =============================================================================

func _apply_expressions_now() -> void:
	var blink_l: float = clampf(float(expressions.get("eyeBlinkLeft", 0.0)) + _blink_pulse, 0.0, 1.0)
	var blink_r: float = clampf(float(expressions.get("eyeBlinkRight", 0.0)) + _blink_pulse, 0.0, 1.0)
	var look_x: float = clampf(float(expressions.get("eyeLookX", 0.0)), -1.0, 1.0)
	var look_y: float = clampf(float(expressions.get("eyeLookY", 0.0)), -1.0, 1.0)
	var jaw: float = clampf(float(expressions.get("jawOpen", 0.0)), 0.0, 1.0)
	var smile: float = clampf(float(expressions.get("mouthSmile", 0.0)), 0.0, 1.0)
	var brow: float = clampf(float(expressions.get("browInnerUp", 0.0)), 0.0, 1.0)
	var ear_perk: float = clampf(float(expressions.get("earPerk", 0.0)), -1.0, 1.0)

	# 1. Drive stylized preview rig face & ears visibly right now on flat-screen!
	if _eyelid_l:
		_eyelid_l.scale.y = lerpf(0.05, 1.02, blink_l)
		_eyelid_l.position.y = lerpf(0.178, 0.146, blink_l)
	if _eyelid_r:
		_eyelid_r.scale.y = lerpf(0.05, 1.02, blink_r)
		_eyelid_r.position.y = lerpf(0.178, 0.146, blink_r)
	if _pupil_l:
		_pupil_l.position.x = -0.054 + look_x * 0.014
		_pupil_l.position.y = 0.145 + look_y * 0.014
	if _pupil_r:
		_pupil_r.position.x = 0.054 + look_x * 0.014
		_pupil_r.position.y = 0.145 + look_y * 0.014
	if _brow_l:
		_brow_l.position.y = 0.192 + brow * 0.022
		_brow_l.rotation_degrees.z = -brow * 14.0
	if _brow_r:
		_brow_r.position.y = 0.192 + brow * 0.022
		_brow_r.rotation_degrees.z = brow * 14.0
	if _mouth_mesh:
		_mouth_mesh.scale.x = lerpf(0.95, 1.45, smile)
		_mouth_mesh.scale.y = lerpf(0.8, 3.6, jaw)
	if _ear_l_pivot:
		_ear_l_pivot.rotation_degrees.z = lerpf(42.0, 6.0, (ear_perk + 1.0) * 0.5)
	if _ear_r_pivot:
		_ear_r_pivot.rotation_degrees.z = -lerpf(42.0, 6.0, (ear_perk + 1.0) * 0.5)

	# 2. Drive real ARKit 52 / VRM 1.0 blendshapes on ANY imported Blender `.vrm`/`.glb`!
	if _imported_blendshape_meshes.is_empty():
		return
	var bs_weights: Dictionary = {
		"eyeBlinkLeft": blink_l,
		"blinkLeft": blink_l,
		"eyeBlinkRight": blink_r,
		"blinkRight": blink_r,
		"jawOpen": jaw,
		"aa": jaw,
		"mouthSmileLeft": smile,
		"mouthSmileRight": smile,
		"happy": smile,
		"browInnerUp": brow,
		"eyeLookInLeft": maxf(0.0, look_x),
		"eyeLookOutLeft": maxf(0.0, -look_x),
		"eyeLookOutRight": maxf(0.0, look_x),
		"eyeLookInRight": maxf(0.0, -look_x),
		"eyeLookUpLeft": maxf(0.0, look_y),
		"eyeLookUpRight": maxf(0.0, look_y),
		"eyeLookDownLeft": maxf(0.0, -look_y),
		"eyeLookDownRight": maxf(0.0, -look_y),
	}
	for mi in _imported_blendshape_meshes:
		if not is_instance_valid(mi):
			continue
		for bs_name in bs_weights.keys():
			var idx: int = mi.find_blend_shape_by_name(bs_name)
			if idx != -1:
				mi.set_blend_shape_value(idx, float(bs_weights[bs_name]))


# =============================================================================
# Portable Save / Load (`avatar.json`) & Export (`.glb`)
# =============================================================================

static func resolve_avatar_dir(archive_root: String) -> String:
	if not archive_root.strip_edges().is_empty():
		return archive_root.path_join("avatars").path_join("default")
	return ProjectSettings.globalize_path("user://avatars/default")


func save_avatar_recipe(archive_root: String = "") -> String:
	var dir_path: String = resolve_avatar_dir(archive_root)
	DirAccess.make_dir_recursive_absolute(dir_path)
	var file_path: String = dir_path.path_join("avatar.json")
	var f: FileAccess = FileAccess.open(file_path, FileAccess.WRITE)
	if f == null:
		return ""
	f.store_string(JSON.stringify(avatar_config, "  "))
	f.close()
	return file_path


static func load_avatar_recipe(archive_root: String = "") -> Dictionary:
	var file_path: String = resolve_avatar_dir(archive_root).path_join("avatar.json")
	if not FileAccess.file_exists(file_path):
		return default_config()
	var f: FileAccess = FileAccess.open(file_path, FileAccess.READ)
	if f == null:
		return default_config()
	var parsed: Variant = JSON.parse_string(f.get_as_text())
	f.close()
	if parsed is Dictionary:
		return parsed as Dictionary
	return default_config()


func export_avatar_glb(archive_root: String = "") -> String:
	var out_path: String = resolve_avatar_dir(archive_root).path_join("exported_avatar.glb")
	# Temporarily ensure head & sockets are visible so the exported `.glb` is complete!
	var prev_hidden: bool = first_person_hide_head
	set_first_person_hidden(false)
	var err: Error = ASSET_LOADER_SCRIPT.export_node_to_glb(_rig_root, out_path)
	set_first_person_hidden(prev_hidden)
	if err != OK:
		return ""
	return out_path


func _make_mat(
	col: Color,
	roughness: float = 0.7,
	emissive: bool = false,
	energy: float = 1.0
) -> StandardMaterial3D:
	var m := StandardMaterial3D.new()
	m.albedo_color = col
	m.roughness = roughness
	# Crisp Legend of Korra / anime cel-shading on avatars so characters pop off painterly backgrounds!
	m.diffuse_mode = BaseMaterial3D.DIFFUSE_TOON
	m.specular_mode = BaseMaterial3D.SPECULAR_TOON
	if emissive:
		m.emission_enabled = true
		m.emission = col
		m.emission_energy_multiplier = energy
	return m
