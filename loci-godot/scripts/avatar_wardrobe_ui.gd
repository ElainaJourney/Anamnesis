# =============================================================================
# avatar_wardrobe_ui.gd — Tabbed Avatar Builder Studio HUD
#                         (Body Proportions, Mobility Gear, Universal Accessory
#                          Move/Tilt/Resize Fit, ARKit 52 Face Lab & .glb Export)
# =============================================================================

class_name LociAvatarWardrobeUI
extends PanelContainer

signal config_changed(new_config: Dictionary)
signal expression_changed(expr_name: String, value: float)
signal camera_preset_requested(preset_name: String)
signal closed()

const AVATAR_RIG_SCRIPT := preload("res://scripts/avatar_rig.gd")
const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")

var _config: Dictionary = {}
var _archive_root: String = ""
var _status_lbl: Label = null
var _custom_models: Array[Dictionary] = []
var _custom_accessories: Array[Dictionary] = []
var _species_opt: OptionButton = null
var _model_opt: OptionButton = null
var _mobility_opt: OptionButton = null
var _socket_opts: Dictionary = {}

# Universal Accessory Fit tweaker state
var _fit_socket_opt: OptionButton = null
var _fit_sliders: Dictionary = {}
var _updating_fit_sliders: bool = false


func setup_wardrobe(initial_config: Dictionary, archive_root: String = "") -> void:
	_config = AVATAR_RIG_SCRIPT.default_config()
	for k in initial_config.keys():
		if k in ["accessories", "proportions", "accessoryTransforms"] and initial_config[k] is Dictionary:
			var sub: Dictionary = _config[k].duplicate(true)
			for sk in initial_config[k].keys():
				sub[sk] = initial_config[k][sk]
			_config[k] = sub
		else:
			_config[k] = initial_config[k]
	_archive_root = archive_root
	_build_ui()


func set_archive_root(archive_root: String) -> void:
	_archive_root = archive_root
	_refresh_dropin_lists()


func _build_ui() -> void:
	name = "AvatarWardrobePanel"
	set_anchors_preset(Control.PRESET_LEFT_WIDE)
	offset_left = 18.0
	offset_top = 96.0
	offset_right = 432.0
	offset_bottom = -18.0
	visible = false

	var margin := MarginContainer.new()
	margin.add_theme_constant_override("margin_left", 12)
	margin.add_theme_constant_override("margin_top", 10)
	margin.add_theme_constant_override("margin_right", 12)
	margin.add_theme_constant_override("margin_bottom", 10)
	add_child(margin)

	var outer := VBoxContainer.new()
	outer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	outer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	outer.add_theme_constant_override("separation", 8)
	margin.add_child(outer)

	# --- Header + Studio Camera Presets ---
	var hdr := HBoxContainer.new()
	var title := Label.new()
	title.text = "Loci Avatar Builder Studio"
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	hdr.add_child(title)
	var close_btn := Button.new()
	close_btn.text = "Done [C]"
	close_btn.pressed.connect(func() -> void: closed.emit())
	hdr.add_child(close_btn)
	outer.add_child(hdr)

	var cam_row := HBoxContainer.new()
	for p_item in [
		{"id": "full", "label": "Full Body"},
		{"id": "face", "label": "Face Close-Up"},
		{"id": "back", "label": "Back / Tail"},
	]:
		var btn := Button.new()
		btn.text = str(p_item["label"])
		btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		var pid: String = str(p_item["id"])
		btn.pressed.connect(func() -> void: camera_preset_requested.emit(pid))
		cam_row.add_child(btn)
	outer.add_child(cam_row)

	var hint := Label.new()
	hint.text = "Drag right side of screen to spin 360° · Scroll wheel to zoom"
	hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	outer.add_child(hint)

	# --- Clean 3-Tab Studio Workspace ---
	var tabs := TabContainer.new()
	tabs.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tabs.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	outer.add_child(tabs)

	_build_body_tab(tabs)
	_build_accessories_tab(tabs)
	_build_face_tab(tabs)

	# --- Persistent Save / Export Footer ---
	var actions := HBoxContainer.new()
	var save_btn := Button.new()
	save_btn.text = "Save avatar.json"
	save_btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	save_btn.pressed.connect(_on_save_pressed)
	actions.add_child(save_btn)

	var export_btn := Button.new()
	export_btn.text = "Export .glb"
	export_btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	export_btn.pressed.connect(_on_export_pressed)
	actions.add_child(export_btn)

	var rescan_btn := Button.new()
	rescan_btn.text = "Rescan"
	rescan_btn.pressed.connect(_refresh_dropin_lists)
	actions.add_child(rescan_btn)
	outer.add_child(actions)

	_status_lbl = Label.new()
	_status_lbl.text = "Drop .vrm / .glb files in assets/models/avatars or accessories"
	_status_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	outer.add_child(_status_lbl)

	_refresh_dropin_lists()
	_load_fit_sliders_for_selected_socket()


func _make_scroll_tab(tabs: TabContainer, tab_title: String) -> VBoxContainer:
	var scroll := ScrollContainer.new()
	scroll.name = tab_title
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tabs.add_child(scroll)

	var pad := MarginContainer.new()
	pad.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pad.add_theme_constant_override("margin_left", 8)
	pad.add_theme_constant_override("margin_top", 8)
	pad.add_theme_constant_override("margin_right", 8)
	pad.add_theme_constant_override("margin_bottom", 8)
	scroll.add_child(pad)

	var box := VBoxContainer.new()
	box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	box.add_theme_constant_override("separation", 7)
	pad.add_child(box)
	return box


func _build_body_tab(tabs: TabContainer) -> void:
	var box := _make_scroll_tab(tabs, "Body & Chair")

	# Species selector
	var sp_row := HBoxContainer.new()
	var sp_lbl := Label.new()
	sp_lbl.text = "Species:"
	sp_lbl.custom_minimum_size = Vector2(96, 0)
	sp_row.add_child(sp_lbl)
	_species_opt = OptionButton.new()
	_species_opt.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var sp_keys: Array = AVATAR_RIG_SCRIPT.SPECIES_PRESETS.keys()
	var current_sp: String = str(_config.get("species", "anthro_fox"))
	for i in range(sp_keys.size()):
		var k: String = str(sp_keys[i])
		_species_opt.add_item(str(AVATAR_RIG_SCRIPT.SPECIES_PRESETS[k]["label"]), i)
		_species_opt.set_item_metadata(i, k)
		if k == current_sp:
			_species_opt.select(i)
	_species_opt.item_selected.connect(func(idx: int) -> void:
		_config["species"] = str(_species_opt.get_item_metadata(idx))
		_config["customModelPath"] = ""
		if _model_opt:
			_model_opt.select(0)
		config_changed.emit(_config.duplicate(true))
	)
	sp_row.add_child(_species_opt)
	box.add_child(sp_row)

	# Drop-in VRM / GLB selector
	var mod_row := HBoxContainer.new()
	var mod_lbl := Label.new()
	mod_lbl.text = "VRM / GLB:"
	mod_lbl.custom_minimum_size = Vector2(96, 0)
	mod_row.add_child(mod_lbl)
	_model_opt = OptionButton.new()
	_model_opt.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_model_opt.item_selected.connect(func(idx: int) -> void:
		_config["customModelPath"] = str(_model_opt.get_item_metadata(idx))
		config_changed.emit(_config.duplicate(true))
	)
	mod_row.add_child(_model_opt)
	box.add_child(mod_row)

	# First-Class Mobility & Assistive Gear selector!
	var mob_row := HBoxContainer.new()
	var mob_lbl := Label.new()
	mob_lbl.text = "Mobility:"
	mob_lbl.custom_minimum_size = Vector2(96, 0)
	mob_row.add_child(mob_lbl)
	_mobility_opt = OptionButton.new()
	_mobility_opt.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var cur_mob: String = str(_config.get("mobilityAssist", ""))
	for i in range(AVATAR_RIG_SCRIPT.MOBILITY_PRESETS.size()):
		var mp: Dictionary = AVATAR_RIG_SCRIPT.MOBILITY_PRESETS[i]
		_mobility_opt.add_item(str(mp["label"]), i)
		_mobility_opt.set_item_metadata(i, str(mp["id"]))
		if str(mp["id"]) == cur_mob:
			_mobility_opt.select(i)
	_mobility_opt.item_selected.connect(func(idx: int) -> void:
		_config["mobilityAssist"] = str(_mobility_opt.get_item_metadata(idx))
		config_changed.emit(_config.duplicate(true))
	)
	mob_row.add_child(_mobility_opt)
	box.add_child(mob_row)

	box.add_child(HSeparator.new())
	var prop_hdr := Label.new()
	prop_hdr.text = "Body & Anthro Proportions (Live Bone Stretch)"
	box.add_child(prop_hdr)

	_add_slider_row(box, "Height", 0.70, 1.35, 0.01, float(_config.get("heightScale", 1.0)), func(v: float) -> void:
		_config["heightScale"] = v
		config_changed.emit(_config.duplicate(true))
	)
	_add_slider_row(box, "Build", 0.75, 1.35, 0.01, float(_config.get("buildScale", 1.0)), func(v: float) -> void:
		_config["buildScale"] = v
		config_changed.emit(_config.duplicate(true))
	)

	var props: Dictionary = _config.get("proportions", {})
	var prop_defs: Array = [
		{"key": "shoulderWidth", "label": "Shoulders", "min": 0.78, "max": 1.32},
		{"key": "legLength", "label": "Leg Length", "min": 0.75, "max": 1.30},
		{"key": "armLength", "label": "Arm Length", "min": 0.80, "max": 1.25},
		{"key": "headSize", "label": "Head Size", "min": 0.78, "max": 1.30},
		{"key": "earScale", "label": "Ear Size", "min": 0.50, "max": 1.65},
		{"key": "snoutScale", "label": "Snout Len", "min": 0.30, "max": 1.60},
		{"key": "tailScale", "label": "Tail Size", "min": 0.40, "max": 1.65},
	]
	for pd in prop_defs:
		var pk: String = str(pd["key"])
		_add_slider_row(box, str(pd["label"]), float(pd["min"]), float(pd["max"]), 0.02, float(props.get(pk, 1.0)), func(v: float) -> void:
			var next_p: Dictionary = _config.get("proportions", {}).duplicate(true)
			next_p[pk] = v
			_config["proportions"] = next_p
			config_changed.emit(_config.duplicate(true))
		)

	box.add_child(HSeparator.new())
	var col_hdr := Label.new()
	col_hdr.text = "Colors (Signature Palette Ready)"
	box.add_child(col_hdr)

	var col_grid := GridContainer.new()
	col_grid.columns = 2
	col_grid.add_theme_constant_override("h_separation", 10)
	col_grid.add_theme_constant_override("v_separation", 6)
	box.add_child(col_grid)

	_add_color_picker(col_grid, "Skin / Fur", "primaryColor")
	_add_color_picker(col_grid, "Hair / Trim", "secondaryColor")
	_add_color_picker(col_grid, "Outfit", "outfitColor")
	_add_color_picker(col_grid, "Eyes", "eyeColor")
	_add_color_picker(col_grid, "Cyber Glow", "accentColor")


func _build_accessories_tab(tabs: TabContainer) -> void:
	var box := _make_scroll_tab(tabs, "Accessories")

	var sec := Label.new()
	sec.text = "Snap-On Sockets (Built-In + Drop-In .glb)"
	box.add_child(sec)

	var socket_defs: Array = [
		{"key": "head", "label": "Head"},
		{"key": "face_glasses", "label": "Face / Eyes"},
		{"key": "ear_l", "label": "Left Ear"},
		{"key": "ear_r", "label": "Right Ear"},
		{"key": "neck", "label": "Neck"},
		{"key": "back", "label": "Back"},
		{"key": "hand_r", "label": "Right Hand"},
	]
	for sd in socket_defs:
		var sock_key: String = str(sd["key"])
		var row := HBoxContainer.new()
		var lbl := Label.new()
		lbl.text = str(sd["label"]) + ":"
		lbl.custom_minimum_size = Vector2(96, 0)
		row.add_child(lbl)
		var opt := OptionButton.new()
		opt.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		opt.item_selected.connect(func(idx: int) -> void:
			var acc: Dictionary = _config.get("accessories", {}).duplicate(true)
			acc[sock_key] = str(opt.get_item_metadata(idx))
			_config["accessories"] = acc
			config_changed.emit(_config.duplicate(true))
		)
		row.add_child(opt)
		box.add_child(row)
		_socket_opts[sock_key] = opt

	box.add_child(HSeparator.new())

	# Universal Fit Tweaker: Move / Tilt / Resize ANY accessory for ANY avatar!
	var fit_hdr := Label.new()
	fit_hdr.text = "Universal Fit Tweaker (Move · Tilt · Resize)"
	box.add_child(fit_hdr)

	var pick_row := HBoxContainer.new()
	var pick_lbl := Label.new()
	pick_lbl.text = "Adjust Slot:"
	pick_lbl.custom_minimum_size = Vector2(96, 0)
	pick_row.add_child(pick_lbl)
	_fit_socket_opt = OptionButton.new()
	_fit_socket_opt.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	for i in range(socket_defs.size()):
		_fit_socket_opt.add_item(str(socket_defs[i]["label"]), i)
		_fit_socket_opt.set_item_metadata(i, str(socket_defs[i]["key"]))
	_fit_socket_opt.select(0)
	_fit_socket_opt.item_selected.connect(func(_idx: int) -> void: _load_fit_sliders_for_selected_socket())
	pick_row.add_child(_fit_socket_opt)
	box.add_child(pick_row)

	var fit_defs: Array = [
		{"key": "posY", "label": "Up / Down", "min": -0.30, "max": 0.30, "step": 0.01, "def": 0.0},
		{"key": "posZ", "label": "Fwd / Back", "min": -0.30, "max": 0.30, "step": 0.01, "def": 0.0},
		{"key": "posX", "label": "Left / Right", "min": -0.30, "max": 0.30, "step": 0.01, "def": 0.0},
		{"key": "rotX", "label": "Tilt Angle", "min": -55.0, "max": 55.0, "step": 1.0, "def": 0.0},
		{"key": "scale", "label": "Resize", "min": 0.50, "max": 1.80, "step": 0.02, "def": 1.0},
	]
	for fd in fit_defs:
		var fk: String = str(fd["key"])
		var sl: HSlider = _add_slider_row(box, str(fd["label"]), float(fd["min"]), float(fd["max"]), float(fd["step"]), float(fd["def"]), func(v: float) -> void:
			if _updating_fit_sliders:
				return
			var target_sock: String = _current_fit_socket()
			var xf_map: Dictionary = _config.get("accessoryTransforms", {}).duplicate(true)
			var cur_xf: Dictionary = xf_map.get(target_sock, {}).duplicate(true)
			cur_xf[fk] = v
			xf_map[target_sock] = cur_xf
			_config["accessoryTransforms"] = xf_map
			config_changed.emit(_config.duplicate(true))
		)
		_fit_sliders[fk] = sl

	var reset_fit := Button.new()
	reset_fit.text = "Reset This Slot's Fit"
	reset_fit.pressed.connect(func() -> void:
		var target_sock: String = _current_fit_socket()
		var xf_map: Dictionary = _config.get("accessoryTransforms", {}).duplicate(true)
		xf_map.erase(target_sock)
		_config["accessoryTransforms"] = xf_map
		_load_fit_sliders_for_selected_socket()
		config_changed.emit(_config.duplicate(true))
	)
	box.add_child(reset_fit)


func _build_face_tab(tabs: TabContainer) -> void:
	var box := _make_scroll_tab(tabs, "Face & VR")

	var sec := Label.new()
	sec.text = "Eye & Face Tracking Lab (VR-Ready ARKit 52)"
	box.add_child(sec)

	_add_slider_row(box, "Blink L", 0.0, 1.0, 0.02, 0.0, func(v: float) -> void: expression_changed.emit("eyeBlinkLeft", v))
	_add_slider_row(box, "Blink R", 0.0, 1.0, 0.02, 0.0, func(v: float) -> void: expression_changed.emit("eyeBlinkRight", v))
	_add_slider_row(box, "Eye Gaze X", -1.0, 1.0, 0.05, 0.0, func(v: float) -> void: expression_changed.emit("eyeLookX", v))
	_add_slider_row(box, "Eye Gaze Y", -1.0, 1.0, 0.05, 0.0, func(v: float) -> void: expression_changed.emit("eyeLookY", v))
	_add_slider_row(box, "Jaw Open", 0.0, 1.0, 0.02, 0.0, func(v: float) -> void: expression_changed.emit("jawOpen", v))
	_add_slider_row(box, "Smile", 0.0, 1.0, 0.02, 0.25, func(v: float) -> void: expression_changed.emit("mouthSmile", v))
	_add_slider_row(box, "Brow Raise", 0.0, 1.0, 0.02, 0.0, func(v: float) -> void: expression_changed.emit("browInnerUp", v))
	_add_slider_row(box, "Ear Perk", -1.0, 1.0, 0.05, 0.15, func(v: float) -> void: expression_changed.emit("earPerk", v))
	_add_slider_row(box, "Tail Wag", 0.0, 1.0, 0.05, 0.35, func(v: float) -> void: expression_changed.emit("tailWag", v))


func _current_fit_socket() -> String:
	if _fit_socket_opt == null or _fit_socket_opt.selected < 0:
		return "head"
	return str(_fit_socket_opt.get_item_metadata(_fit_socket_opt.selected))


func _load_fit_sliders_for_selected_socket() -> void:
	_updating_fit_sliders = true
	var sock: String = _current_fit_socket()
	var xf_map: Dictionary = _config.get("accessoryTransforms", {})
	var cur_xf: Dictionary = xf_map.get(sock, {})
	if _fit_sliders.has("posX"):
		(_fit_sliders["posX"] as HSlider).value = float(cur_xf.get("posX", 0.0))
	if _fit_sliders.has("posY"):
		(_fit_sliders["posY"] as HSlider).value = float(cur_xf.get("posY", 0.0))
	if _fit_sliders.has("posZ"):
		(_fit_sliders["posZ"] as HSlider).value = float(cur_xf.get("posZ", 0.0))
	if _fit_sliders.has("rotX"):
		(_fit_sliders["rotX"] as HSlider).value = float(cur_xf.get("rotX", 0.0))
	if _fit_sliders.has("scale"):
		(_fit_sliders["scale"] as HSlider).value = float(cur_xf.get("scale", 1.0))
	_updating_fit_sliders = false


func _refresh_dropin_lists() -> void:
	if _model_opt == null:
		return
	_custom_models = ASSET_LOADER_SCRIPT.list_dropin_files("avatars", _archive_root)
	_custom_accessories = ASSET_LOADER_SCRIPT.list_dropin_files("accessories", _archive_root)

	_model_opt.clear()
	_model_opt.add_item("Built-In Stylized Rig", 0)
	_model_opt.set_item_metadata(0, "")
	var cur_model: String = str(_config.get("customModelPath", ""))
	var sel_idx: int = 0
	for i in range(_custom_models.size()):
		var m: Dictionary = _custom_models[i]
		_model_opt.add_item(str(m["filename"]), i + 1)
		_model_opt.set_item_metadata(i + 1, str(m["path"]))
		if str(m["path"]) == cur_model:
			sel_idx = i + 1
	_model_opt.select(sel_idx)

	var acc_map: Dictionary = _config.get("accessories", {})
	for sock_key in _socket_opts.keys():
		var opt: OptionButton = _socket_opts[sock_key]
		opt.clear()
		var cur_val: String = str(acc_map.get(sock_key, ""))
		var pick_idx: int = 0
		var idx: int = 0
		for item in AVATAR_RIG_SCRIPT.BUILTIN_ACCESSORIES.get(sock_key, []):
			opt.add_item(str(item["label"]), idx)
			opt.set_item_metadata(idx, str(item["id"]))
			if str(item["id"]) == cur_val:
				pick_idx = idx
			idx += 1
		for ca in _custom_accessories:
			var fname: String = str(ca["filename"])
			opt.add_item("GLB: " + fname, idx)
			opt.set_item_metadata(idx, str(ca["path"]))
			if str(ca["path"]) == cur_val:
				pick_idx = idx
			idx += 1
		opt.select(pick_idx)


func _add_slider_row(
	parent: VBoxContainer,
	label_text: String,
	min_v: float,
	max_v: float,
	step_v: float,
	init_v: float,
	cb: Callable
) -> HSlider:
	var row := HBoxContainer.new()
	var lbl := Label.new()
	lbl.text = label_text
	lbl.custom_minimum_size = Vector2(96, 0)
	row.add_child(lbl)

	var slider := HSlider.new()
	slider.min_value = min_v
	slider.max_value = max_v
	slider.step = step_v
	slider.value = init_v
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	slider.value_changed.connect(cb)
	row.add_child(slider)
	parent.add_child(row)
	return slider


func _add_color_picker(grid: GridContainer, label_text: String, cfg_key: String) -> void:
	var row := HBoxContainer.new()
	var lbl := Label.new()
	lbl.text = label_text
	lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(lbl)

	var cp := ColorPickerButton.new()
	cp.custom_minimum_size = Vector2(44, 24)
	cp.color = Color.from_string(str(_config.get(cfg_key, "#ffffff")), Color.WHITE)
	cp.color_changed.connect(func(c: Color) -> void:
		_config[cfg_key] = "#" + c.to_html(false)
		config_changed.emit(_config.duplicate(true))
	)
	row.add_child(cp)
	grid.add_child(row)


func _on_save_pressed() -> void:
	var saved_path: String = ""
	if get_parent() and get_parent().get_parent() and get_parent().get_parent().has_method("save_current_avatar"):
		saved_path = str(get_parent().get_parent().call("save_current_avatar"))
	if _status_lbl:
		_status_lbl.text = ("✓ Saved: " + saved_path) if not saved_path.is_empty() else "Could not write avatar.json"


func _on_export_pressed() -> void:
	var out_path: String = ""
	if get_parent() and get_parent().get_parent() and get_parent().get_parent().has_method("export_current_avatar_glb"):
		out_path = str(get_parent().get_parent().call("export_current_avatar_glb"))
	if _status_lbl:
		_status_lbl.text = ("✓ Exported portable .glb: " + out_path) if not out_path.is_empty() else "GLB export failed"
