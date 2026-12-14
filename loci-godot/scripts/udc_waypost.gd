# =============================================================================
# udc_waypost.gd — Interactive Open UDC Wing Archway inside the Library of Loci
# =============================================================================
# Each archway marks one of the 9 active open UDC Wings (0, 1, 2, 3, 5, 6, 7, 8, 9;
# class 4 is officially vacant in UDC) radiating outward from the central Library.
#
# Built with clean geometric primitives (graybox placeholders) so you or community
# artists can later drop in real Blender `.glb` models without changing any logic!
# =============================================================================

@tool
extends StaticBody3D

@export var udc_code: String = "8"
@export var wing_title: String = "Languages, Linguistics & Literature"
@export var compass_deg: float = 280.0
@export var accent_color: Color = Color(0.49, 0.43, 0.94)


func setup_archway(code: String, title: String, heading_deg: float, accent: Color) -> void:
	udc_code = code
	wing_title = title
	compass_deg = heading_deg
	accent_color = accent
	_build_graybox_geometry()


## Return structured wing metadata when the player inspects this archway.
func get_wing_summary() -> Dictionary:
	return {
		"udc_code": udc_code,
		"wing_title": wing_title,
		"compass_deg": compass_deg,
	}


func _build_graybox_geometry() -> void:
	# Clean warm-timber material for the pillars (Solarpunk warmth)
	var wood_mat := StandardMaterial3D.new()
	wood_mat.albedo_color = Color(0.34, 0.25, 0.20)
	wood_mat.roughness = 0.75

	# Subtle glowing cyberpunk-edge accent material for the archway trim & beacon
	var glow_mat := StandardMaterial3D.new()
	glow_mat.albedo_color = accent_color
	glow_mat.emission_enabled = true
	glow_mat.emission = accent_color
	glow_mat.emission_energy_multiplier = 1.6

	# Left & right pillars
	for side in [-1.0, 1.0]:
		var pillar := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(0.45, 4.2, 0.45)
		pillar.mesh = box
		pillar.material_override = wood_mat
		pillar.position = Vector3(side * 1.9, 2.1, 0.0)
		add_child(pillar)

		# Thin glowing fiber-optic strip running up the inner face of each pillar
		var strip := MeshInstance3D.new()
		var strip_mesh := BoxMesh.new()
		strip_mesh.size = Vector3(0.08, 3.8, 0.12)
		strip.mesh = strip_mesh
		strip.material_override = glow_mat
		strip.position = Vector3(side * 1.65, 2.0, 0.0)
		add_child(strip)

	# Top arch lintel connecting the two pillars
	var lintel := MeshInstance3D.new()
	var lintel_mesh := BoxMesh.new()
	lintel_mesh.size = Vector3(4.4, 0.45, 0.6)
	lintel.mesh = lintel_mesh
	lintel.material_override = wood_mat
	lintel.position = Vector3(0.0, 4.35, 0.0)
	add_child(lintel)

	# Floating 3D sign displaying either an Open UDC Wing number or a Social Portal title
	var label := Label3D.new()
	if udc_code.is_valid_int():
		label.text = "UDC WING %s\n%s" % [udc_code, wing_title]
	else:
		label.text = "%s\n%s" % [udc_code, wing_title]
	label.font_size = 42
	label.outline_size = 8
	label.modulate = Color(0.96, 0.96, 1.0)
	label.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	label.position = Vector3(0.0, 5.3, 0.0)
	add_child(label)

	# Invisible interaction collision box spanning the doorway so the player's
	# RayCast3D can detect when they are looking at this UDC wing!
	var col := CollisionShape3D.new()
	var shape := BoxShape3D.new()
	shape.size = Vector3(3.6, 4.0, 0.8)
	col.shape = shape
	col.position = Vector3(0.0, 2.0, 0.0)
	add_child(col)
