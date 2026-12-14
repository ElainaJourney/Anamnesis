# =============================================================================
# course_screen.gd — Glowing Holographic Course Terminal Inside the Library
# =============================================================================
# Stands on a cozy walnut-and-brass pedestal inside the 3-story Library rotunda
# (positioned toward its matching Open UDC Wing doorway!). Displays the live
# title, UDC call number, and completion progress of one real archived course.
# =============================================================================

@tool
extends StaticBody3D

const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")

var course_id: String = ""
var course_title: String = "Archived Course"
var udc_code: String = "811.112.2"
var udc_label: String = "German Language"
var modules_count: int = 0
var lessons_count: int = 0
var completed_lessons: int = 0
var accent_color: Color = Color(0.32, 0.90, 0.94)
var is_demo: bool = false


func setup_screen(course_data: Dictionary, accent: Color) -> void:
	course_id = str(course_data.get("id", ""))
	course_title = str(course_data.get("title", "Archived Course"))
	udc_code = str(course_data.get("udcCode", "8"))
	udc_label = str(course_data.get("udcLabel", ""))
	modules_count = int(course_data.get("modulesCount", 0))
	lessons_count = int(course_data.get("lessonsCount", 0))
	completed_lessons = int(course_data.get("completedLessons", 0))
	is_demo = bool(course_data.get("isDemo", false))
	accent_color = accent
	_build_terminal_geometry()


## Duck-typed metadata read by `player.gd` + `heart_library.gd` on Look / Interact!
func get_wing_summary() -> Dictionary:
	return {
		"kind": "course_screen",
		"course_id": course_id,
		"course_title": course_title,
		"udc_code": udc_code,
		"udc_label": udc_label,
		"modules_count": modules_count,
		"lessons_count": lessons_count,
		"completed_lessons": completed_lessons,
		"is_demo": is_demo,
	}


func _build_terminal_geometry() -> void:
	# Drop-in Blender override: drop `assets/models/props/course_screen.glb` to replace the kiosk!
	var custom_model: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("props/course_screen")
	if custom_model != null:
		add_child(custom_model)
	else:
		var wood_mat := StandardMaterial3D.new()
		wood_mat.albedo_color = Color(0.32, 0.22, 0.16)
		wood_mat.roughness = 0.72

		var brass_mat := StandardMaterial3D.new()
		brass_mat.albedo_color = Color(0.76, 0.62, 0.34)
		brass_mat.metallic = 0.72
		brass_mat.roughness = 0.28

		var screen_mat := StandardMaterial3D.new()
		screen_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		screen_mat.albedo_color = Color(0.08, 0.12, 0.20, 0.86)
		screen_mat.emission_enabled = true
		screen_mat.emission = accent_color
		screen_mat.emission_energy_multiplier = 0.42
		screen_mat.roughness = 0.15

		var border_mat := StandardMaterial3D.new()
		border_mat.albedo_color = accent_color
		border_mat.emission_enabled = true
		border_mat.emission = accent_color
		border_mat.emission_energy_multiplier = 1.8

		# Walnut + brass standing kiosk base
		var base := MeshInstance3D.new()
		var base_box := BoxMesh.new()
		base_box.size = Vector3(2.2, 0.95, 0.65)
		base.mesh = base_box
		base.material_override = wood_mat
		base.position = Vector3(0.0, 0.475, 0.0)
		add_child(base)

		var stand := MeshInstance3D.new()
		var s_cyl := CylinderMesh.new()
		s_cyl.top_radius = 0.12
		s_cyl.bottom_radius = 0.16
		s_cyl.height = 0.7
		stand.mesh = s_cyl
		stand.material_override = brass_mat
		stand.position = Vector3(0.0, 1.25, 0.0)
		add_child(stand)

		# Glowing holographic widescreen display (`-Z` faces the viewer inside the Library)
		var frame := MeshInstance3D.new()
		var f_box := BoxMesh.new()
		f_box.size = Vector3(3.15, 1.85, 0.10)
		frame.mesh = f_box
		frame.material_override = border_mat
		frame.position = Vector3(0.0, 2.35, 0.0)
		add_child(frame)

		var glass := MeshInstance3D.new()
		var g_box := BoxMesh.new()
		g_box.size = Vector3(2.98, 1.68, 0.13)
		glass.mesh = g_box
		glass.material_override = screen_mat
		glass.position = Vector3(0.0, 2.35, 0.0)
		add_child(glass)

	# Readable 3D display text right on the glowing screen!
	var pct: int = int(round((float(completed_lessons) / float(maxi(1, lessons_count))) * 100.0)) if lessons_count > 0 else 0
	var title_short: String = course_title if course_title.length() <= 30 else (course_title.substr(0, 27) + "...")
	var text_3d := Label3D.new()
	text_3d.text = "UDC %s\n%s\n%d / %d lessons (%d%%)" % [
		udc_code if udc_code != "" else "0",
		title_short,
		completed_lessons,
		lessons_count,
		pct,
	]
	text_3d.font_size = 54
	text_3d.pixel_size = 0.0026
	text_3d.outline_size = 8
	text_3d.modulate = Color(0.96, 0.98, 1.0)
	text_3d.position = Vector3(0.0, 2.38, -0.09)
	text_3d.rotation_degrees = Vector3(0.0, 180.0, 0.0)
	add_child(text_3d)

	# Interaction collider
	var col := CollisionShape3D.new()
	var shape := BoxShape3D.new()
	shape.size = Vector3(3.2, 3.2, 0.8)
	col.shape = shape
	col.position = Vector3(0.0, 1.6, 0.0)
	add_child(col)
