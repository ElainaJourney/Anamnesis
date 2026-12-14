# =============================================================================
# flashcard_totem.gd — Interactive 3D Flashcard / Quiz Totem on Giant Hex Tiles
# =============================================================================
# Floats gently above your giant 18m Hexagonal Mind Tiles along each UDC branch!
#   - Glows warm violet/amber while Due for FSRS review.
#   - Aim at it & press E (or Controller A) to open the Flashcard Study Card,
#     flip for the answer & teacher explanation, and rate 1-4 (FSRS)!
#   - Rating Good/Easy writes a REAL `LearningEvent` into `state/events.jsonl`
#     via `Anamnesis.record_fsrs_review(...)` and turns the totem Solarpunk Emerald!
# =============================================================================

@tool
extends StaticBody3D

const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")

var card_data: Dictionary = {}
var accent_color: Color = Color(0.62, 0.48, 0.98)
var is_reviewed_now: bool = false

var _float_root: Node3D = null
var _crystal_mat: StandardMaterial3D = null
var _ring_mat: StandardMaterial3D = null
var _label_3d: Label3D = null
var _time: float = 0.0
var _phase: float = 0.0


func setup_totem(data: Dictionary, accent: Color, phase_offset: float = 0.0) -> void:
	card_data = data
	accent_color = accent
	_phase = phase_offset
	_build_totem_geometry()


func get_wing_summary() -> Dictionary:
	return {
		"kind": "flashcard_totem",
		"totem": self,
		"card": card_data,
		"reviewed": is_reviewed_now,
	}


## Called right after the learner completes an FSRS review on this totem!
func mark_reviewed(passed: bool) -> void:
	is_reviewed_now = true
	var next_col: Color = Color(0.24, 0.92, 0.62) if passed else Color(0.98, 0.62, 0.28)
	if _crystal_mat:
		_crystal_mat.albedo_color = Color(next_col.r, next_col.g, next_col.b, 0.88)
		_crystal_mat.emission = next_col
		_crystal_mat.emission_energy_multiplier = 2.0
	if _ring_mat:
		_ring_mat.albedo_color = next_col
		_ring_mat.emission = next_col
	if _label_3d:
		var badge: String = "✓ MASTERED" if passed else "↻ REVIEW AGAIN"
		_label_3d.text = "%s\n%s" % [badge, _short_question()]


func _short_question() -> String:
	var q: String = str(card_data.get("question", "Flashcard")).strip_edges().replace("\n", " ")
	if q.length() > 38:
		return q.substr(0, 35) + "..."
	return q


func _process(delta: float) -> void:
	_time += delta
	if _float_root:
		_float_root.position.y = 1.65 + sin(_time * 1.7 + _phase) * 0.16
		_float_root.rotate_y(delta * 0.55)


func _build_totem_geometry() -> void:
	# Floating rotating root
	_float_root = Node3D.new()
	_float_root.position = Vector3(0.0, 1.65, 0.0)
	add_child(_float_root)

	# Drop-in Blender override: drop `assets/models/props/flashcard_totem.glb` to replace the totem!
	var custom_totem: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("props/flashcard_totem")
	if custom_totem != null:
		_float_root.add_child(custom_totem)
	else:
		# Small stone hex plinth anchored to the giant Hexagon tile
		var plinth := MeshInstance3D.new()
		var p_cyl := CylinderMesh.new()
		p_cyl.top_radius = 0.72
		p_cyl.bottom_radius = 0.86
		p_cyl.height = 0.35
		p_cyl.radial_segments = 6
		plinth.mesh = p_cyl
		var p_mat := StandardMaterial3D.new()
		p_mat.albedo_color = Color(0.24, 0.22, 0.28)
		p_mat.roughness = 0.65
		plinth.material_override = p_mat
		plinth.position = Vector3(0.0, 0.175, 0.0)
		add_child(plinth)

		var is_due: bool = bool(card_data.get("isDue", true))
		var base_col: Color = accent_color if is_due else Color(0.28, 0.85, 0.62)

		_crystal_mat = StandardMaterial3D.new()
		_crystal_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		_crystal_mat.albedo_color = Color(base_col.r, base_col.g, base_col.b, 0.82)
		_crystal_mat.emission_enabled = true
		_crystal_mat.emission = base_col
		_crystal_mat.emission_energy_multiplier = 1.5
		_crystal_mat.roughness = 0.15

		var holo_card := MeshInstance3D.new()
		var c_box := BoxMesh.new()
		c_box.size = Vector3(0.95, 1.32, 0.10)
		holo_card.mesh = c_box
		holo_card.material_override = _crystal_mat
		_float_root.add_child(holo_card)

		_ring_mat = StandardMaterial3D.new()
		_ring_mat.albedo_color = Color(0.99, 0.84, 0.44)
		_ring_mat.emission_enabled = true
		_ring_mat.emission = Color(0.99, 0.80, 0.38)
		_ring_mat.emission_energy_multiplier = 1.8

		var ring := MeshInstance3D.new()
		var r_tor := TorusMesh.new()
		r_tor.inner_radius = 0.78
		r_tor.outer_radius = 0.84
		ring.mesh = r_tor
		ring.material_override = _ring_mat
		ring.rotation_degrees = Vector3(72.0, 0.0, 20.0)
		_float_root.add_child(ring)

	# Readable 3D prompt label floating cleanly above the spinning holo-card
	_label_3d = Label3D.new()
	var kind_label: String = "QUIZ TOTEM" if str(card_data.get("sourceType", "quiz")) == "quiz" else "FLASHCARD"
	_label_3d.text = "%s\n%s" % [kind_label, _short_question()]
	_label_3d.font_size = 26
	_label_3d.outline_size = 5
	_label_3d.modulate = Color(0.98, 0.98, 1.0)
	_label_3d.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	_label_3d.position = Vector3(0.0, 2.95, 0.0)
	add_child(_label_3d)

	# Raycast collision cylinder
	var col := CollisionShape3D.new()
	var shape := CylinderShape3D.new()
	shape.radius = 0.9
	shape.height = 2.6
	col.shape = shape
	col.position = Vector3(0.0, 1.3, 0.0)
	add_child(col)
