# =============================================================================
# digital_echo.gd — Luminous "Digital Ghost" of Another Learner on Shared Tiles
# =============================================================================
# Progress Resonance Mechanic:
#   - `resonance` ranges from 0.15 (very distant in progress -> ghostly, starry,
#     ultra-translucent hologram) to 0.95 (right alongside you in progress ->
#     warm, vivid, near-solid fellow traveler!).
#   - Built from clean glowing geometric shapes (floating lantern-cloaked figure
#     + halo ring) so community 3D character artists can replace the mesh later
#     while keeping the exact same Progress Resonance shader/opacity behavior!
# =============================================================================

@tool
extends StaticBody3D

@export var peer_id: String = ""
@export var display_name: String = "Fellow Traveler"
@export var udc_wing: String = "8"
@export var streak_days: int = 0
@export var completed_lessons: int = 0
@export var status_text: String = ""
@export var is_demo_echo: bool = false

## 0.15 = faint starry ghost (distant progress) ... 0.95 = vivid fellow traveler (close progress)
var resonance: float = 0.55

var _body_mat: StandardMaterial3D = null
var _halo_mat: StandardMaterial3D = null
var _visual_root: Node3D = null
var _label_3d: Label3D = null
var _time: float = 0.0
var _phase: float = 0.0


func setup_echo(data: Dictionary, my_completed_lessons: int, phase_offset: float = 0.0) -> void:
	peer_id = str(data.get("peerId", ""))
	display_name = str(data.get("displayName", "Fellow Traveler"))
	udc_wing = str(data.get("udcWing", "8"))
	streak_days = int(data.get("currentStreak", 0))
	completed_lessons = int(data.get("completedLessonsCount", 0))
	status_text = str(data.get("statusText", "Studying along this branch"))
	is_demo_echo = bool(data.get("isDemo", false))
	_phase = phase_offset

	_build_ghost_figure()
	update_resonance(my_completed_lessons)


## Recompute how ghostly vs solid this echo appears based on closeness in progress!
func update_resonance(my_completed_lessons: int) -> void:
	var gap: float = absf(float(completed_lessons - my_completed_lessons))
	# Within ~0-3 lessons -> ~0.92 (vivid & warm); 25+ lessons apart -> ~0.18 (ethereal ghost)
	resonance = clampf(1.0 - (gap / 28.0), 0.18, 0.92)

	if _body_mat:
		# Blend from cool ethereal cyan-violet (distant) -> warm golden-emerald (close!)
		var distant_col := Color(0.55, 0.72, 1.0)
		var close_col := Color(0.98, 0.80, 0.48)
		var blended: Color = distant_col.lerp(close_col, resonance)
		_body_mat.albedo_color = Color(blended.r, blended.g, blended.b, lerpf(0.16, 0.86, resonance))
		_body_mat.emission = blended
		_body_mat.emission_energy_multiplier = lerpf(0.65, 1.9, resonance)

	if _halo_mat:
		_halo_mat.albedo_color = Color(0.45, 0.92, 0.82, lerpf(0.22, 0.88, resonance))
		_halo_mat.emission_energy_multiplier = lerpf(0.8, 2.2, resonance)

	if _label_3d:
		var pct: int = int(round(resonance * 100.0))
		_label_3d.text = "%s\nResonance %d%% · %dd streak" % [display_name, pct, streak_days]
		_label_3d.modulate = Color(0.96, 0.96, 1.0, lerpf(0.42, 0.98, resonance))


## Same duck-typed interface used by `player.gd`'s interaction raycast!
func get_wing_summary() -> Dictionary:
	return {
		"kind": "echo",
		"peer_id": peer_id,
		"display_name": display_name,
		"udc_wing": udc_wing,
		"streak_days": streak_days,
		"completed_lessons": completed_lessons,
		"status_text": status_text,
		"resonance": resonance,
		"is_demo": is_demo_echo,
	}


func _process(delta: float) -> void:
	_time += delta
	if _visual_root:
		# Distant ghosts drift more ethereally; high-resonance travelers feel more grounded!
		var bob_amp: float = lerpf(0.18, 0.04, resonance)
		_visual_root.position.y = sin(_time * 1.4 + _phase) * bob_amp


func _build_ghost_figure() -> void:
	_visual_root = Node3D.new()
	add_child(_visual_root)

	_body_mat = StandardMaterial3D.new()
	_body_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	_body_mat.emission_enabled = true
	_body_mat.roughness = 0.25

	_halo_mat = StandardMaterial3D.new()
	_halo_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	_halo_mat.emission_enabled = true
	_halo_mat.emission = Color(0.42, 0.90, 0.80)

	# Stylized hovering traveler silhouette (cloak capsule + luminous head orb + compass halo)
	var cloak := MeshInstance3D.new()
	var cap := CapsuleMesh.new()
	cap.radius = 0.30
	cap.height = 1.15
	cloak.mesh = cap
	cloak.material_override = _body_mat
	cloak.position = Vector3(0.0, 0.85, 0.0)
	_visual_root.add_child(cloak)

	var head := MeshInstance3D.new()
	var sphere := SphereMesh.new()
	sphere.radius = 0.23
	sphere.height = 0.46
	head.mesh = sphere
	head.material_override = _body_mat
	head.position = Vector3(0.0, 1.66, 0.0)
	_visual_root.add_child(head)

	var halo := MeshInstance3D.new()
	var ring := TorusMesh.new()
	ring.inner_radius = 0.36
	ring.outer_radius = 0.42
	halo.mesh = ring
	halo.material_override = _halo_mat
	halo.position = Vector3(0.0, 1.72, 0.0)
	halo.rotation_degrees = Vector3(16.0, 0.0, 0.0)
	_visual_root.add_child(halo)

	_label_3d = Label3D.new()
	_label_3d.font_size = 30
	_label_3d.outline_size = 6
	_label_3d.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	_label_3d.position = Vector3(0.0, 2.35, 0.0)
	_visual_root.add_child(_label_3d)

	# Collision cylinder so the player's interaction raycast can focus & cheer this echo!
	var col := CollisionShape3D.new()
	var shape := CapsuleShape3D.new()
	shape.radius = 0.45
	shape.height = 1.9
	col.shape = shape
	col.position = Vector3(0.0, 1.0, 0.0)
	add_child(col)
