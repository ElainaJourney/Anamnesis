# =============================================================================
# heart_library.gd — The Grand Enclosed Library of Loci, Solarpunk Garden &
#                    Massive Hexagonal Mind Tiles in the Dream Nebula
# =============================================================================
# Spatial layout from the center outward:
#   1. Zone 1 (0m – 26m):  Grand Enclosed Glass-Domed Library Rotunda
#      - Curved timber & stone walls, 2-tier bookshelves, glowing glass skylight
#        dome looking up into the cosmic nebula, central reading astrolabe,
#        Social Portals (Shared Commons + Friends' Libraries), and 9 wide arched
#        doorways leading outside.
#   2. Zone 2 (26m – 48m): Lush Solarpunk Garden Ring
#      - Terraced emerald lawns surrounding the Library building, 9 radiating
#        stone walkways, stylized solarpunk trees, glowing garden lanterns,
#        planter beds, and the 9 Open UDC Wing Archways at the garden overlook.
#   3. Zone 3 (50m – 140m+): Massive Hexagonal Mind Tiles (18m across!)
#      - Huge 6-sided floating hexagonal islands extending outward into the
#        dream nebula along every UDC branch—big enough for entire cafés,
#        courtyards, and community Blender scenes!
#      - Inner hexagons are solid & connected by bridges; outer frontier
#        hexagons softly hover and fade/materialize into existence as you learn.
#   4. Digital Echoes with Progress Resonance shimmer on shared UDC hexagons!
# =============================================================================

@tool
extends Node3D

const UDC_WAYPOST_SCRIPT := preload("res://scripts/udc_waypost.gd")
const DIGITAL_ECHO_SCRIPT := preload("res://scripts/digital_echo.gd")
const COURSE_SCREEN_SCRIPT := preload("res://scripts/course_screen.gd")
const FLASHCARD_TOTEM_SCRIPT := preload("res://scripts/flashcard_totem.gd")
const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")
const AVATAR_RIG_SCRIPT := preload("res://scripts/avatar_rig.gd")
const AVATAR_WARDROBE_UI_SCRIPT := preload("res://scripts/avatar_wardrobe_ui.gd")
const HOLO_TABLET_UI_SCRIPT := preload("res://scripts/holo_tablet_ui.gd")
const NPC_COMPANION_SCRIPT := preload("res://scripts/npc_companion.gd")
const DESK_ROBOT_SCRIPT := preload("res://scripts/desk_robot.gd")
const NPC_DIALOGUE_UI_SCRIPT := preload("res://scripts/npc_dialogue_ui.gd")
const ARCADE_CABINET_SCRIPT := preload("res://scripts/arcade_cabinet.gd")
const ARCADE_OVERLAY_UI_SCRIPT := preload("res://scripts/arcade_overlay_ui.gd")
const LOCI_THEME_SCRIPT := preload("res://scripts/loci_theme.gd")
const HEX_TERRAIN_BUILDER := preload("res://scripts/hex_terrain_builder.gd")
const DREAM_NEBULA_SHADER := preload("res://shaders/dream_nebula_sky.gdshader")

# Key architectural radii & heights (100% Gapless 3-Hex Trefoil + Infinite Honeycomb!)
#   - Every tile in Loci (both the 3-Hex Solarpunk Garden AND all infinite UDC Mind Tiles)
#     shares ONE exact pointy-top axial hex grid (`rotation.y = 0`, zero gaps, zero overlaps!).
#   - `HEX_RADIUS = 62.0m` gives giant 124m-wide hexes and a sprawling garden around the 28m Library!
const SQRT3: float = 1.7320508
const LIBRARY_RADIUS: float = 28.0
const STORY_HEIGHT: float = 6.2
const LIBRARY_WALL_HEIGHT: float = 19.2    # 3 full stories!
const HEX_RADIUS: float = 62.0             # Spacious 124m corner-to-corner / 107.4m flat-to-flat Mega-Hexes!
const HEX_APOTHEM: float = 53.6936         # 62.0 * sqrt(3)/2

# The 3 mutually touching center Hexagons forming the lush Trefoil Solarpunk Garden!
# Their shared triple-vertex sits at exact world origin `(0, 0, 0)` right under the Library!
const GARDEN_HEXES: Array[Vector2i] = [
	Vector2i(0, 0),
	Vector2i(1, 0),
	Vector2i(0, 1),
]

# The 6 axial neighbor steps on a pointy-top hex grid
const HEX_DIRS: Array[Vector2i] = [
	Vector2i(1, 0),
	Vector2i(1, -1),
	Vector2i(0, -1),
	Vector2i(-1, 0),
	Vector2i(-1, 1),
	Vector2i(0, 1),
]

# The 9 active open UDC main classes mapped 1:1 onto the EXACT 9 neighbor hexes
# ringing the 3-Hex Trefoil Garden! (Angles sit within 0.9° of a perfect 40° Nonagon!)
const UDC_WINGS: Array = [
	{"code": "0", "title": "Computing & Knowledge", "deg": 0.0, "q": 1, "r": -1, "q2": 1, "r2": -2, "cove": true, "color": Color(0.35, 0.85, 0.95)},
	{"code": "1", "title": "Philosophy & Psychology", "deg": 40.893, "q": 2, "r": -1, "q2": 3, "r2": -2, "cove": false, "color": Color(0.75, 0.52, 0.96)},
	{"code": "2", "title": "Religion & Traditions", "deg": 79.107, "q": 2, "r": 0, "q2": 3, "r2": 0, "cove": false, "color": Color(0.96, 0.78, 0.36)},
	{"code": "3", "title": "Social Sciences & Law", "deg": 120.0, "q": 1, "r": 1, "q2": 2, "r2": 1, "cove": true, "color": Color(0.95, 0.56, 0.42)},
	{"code": "5", "title": "Math & Natural Sciences", "deg": 160.893, "q": 0, "r": 2, "q2": 0, "r2": 3, "cove": false, "color": Color(0.28, 0.88, 0.62)},
	{"code": "6", "title": "Applied Tech & Crafts", "deg": 199.107, "q": -1, "r": 2, "q2": -2, "r2": 3, "cove": false, "color": Color(0.94, 0.68, 0.28)},
	{"code": "7", "title": "Arts, Music & Design", "deg": 240.0, "q": -1, "r": 1, "q2": -2, "r2": 2, "cove": true, "color": Color(0.95, 0.45, 0.72)},
	{"code": "8", "title": "Languages & Literature", "deg": 280.893, "q": -1, "r": 0, "q2": -2, "r2": 0, "cove": false, "color": Color(0.49, 0.43, 0.96)},
	{"code": "9", "title": "Geography & History", "deg": 319.107, "q": 0, "r": -1, "q2": 0, "r2": -2, "cove": false, "color": Color(0.42, 0.82, 0.52)},
]


## Universal axial `(q, r)` -> 3D world center for our 100% gapless Trefoil Honeycomb!
static func hex_to_world(q: int, r: int) -> Vector3:
	var x: float = SQRT3 * HEX_RADIUS * (float(q) + float(r) * 0.5 - 0.5)
	var z: float = HEX_RADIUS * (1.5 * float(r) - 0.5)
	return Vector3(x, 0.0, z)


static func _hex_key(coord: Vector2i) -> String:
	return "%d,%d" % [coord.x, coord.y]

@onready var player: CharacterBody3D = $Player
@onready var status_label: Label = $HudLayer/TopPanel/Margin/VBox/StatusLabel
@onready var stats_label: Label = $HudLayer/TopPanel/Margin/VBox/StatsLabel
@onready var prompt_label: Label = $HudLayer/PromptLabel
@onready var inspect_panel: PanelContainer = $HudLayer/InspectPanel
@onready var inspect_title: Label = $HudLayer/InspectPanel/Margin/VBox/InspectTitle
@onready var inspect_body: Label = $HudLayer/InspectPanel/Margin/VBox/InspectBody

var _loci_locations: Array = []
var _loci_characters: Array = []
var _nebula_motes: Array = []          # Gently drifting starlight/nebula particles
var _frontier_tiles: Array = []        # Giant hex tiles fading/materializing out of the void
var _gantry_units: Array = []          # Animated robotic book-retrieval gantries on the upper rail!
var _astrolabe_rings: Array = []       # Slowly rotating holo-rings above the Central Info Desk
var _holo_pages: Array = []            # Gently drifting cyan/pink/purple holographic book ribbons!
var _echo_nodes: Array = []            # Live or preview Digital Echoes on shared UDC hexagons
var _echo_container: Node3D = null
var _course_screens_root: Node3D = null
var _totems_root: Node3D = null
var _wings_root: Node3D = null
var _cartography_hex_root: Node3D = null
var _mirror_avatar: Node3D = null
var _studio_camera: Camera3D = null
var _studio_light: OmniLight3D = null
var _studio_dist: float = 2.75
var _studio_height: float = 1.15
var _studio_dragging: bool = false
var _wardrobe_ui: PanelContainer = null
var _holo_tablet_ui: PanelContainer = null
var _npc_dialogue_ui: PanelContainer = null
var _npc_root: Node3D = null
var _desk_bot: StaticBody3D = null
var _desk_lang_label: Label3D = null
var _desk_lang_mode: String = "auto"
var _npc_nodes_by_id: Dictionary = {}
var _speaker_scan_accum: float = 0.0
var _pinned_speaker_id: String = ""
var _closing_npc_hud: bool = false
var _arcade_ui: PanelContainer = null
var _arcade_cabinets: Array = []
var _active_tablet_channel: String = "public"
var _active_totem: Node = null         # Currently open Flashcard/Quiz Totem in the HUD
var _active_card_revealed: bool = false
var _completed_lessons_total: int = 0
var _time_elapsed: float = 0.0


func _ready() -> void:
	# Clean up any previously generated preview root (prevents duplicates in `@tool` Editor mode)
	for child in get_children():
		if child.name in [
			"EnclosedLibraryBuilding",
			"SolarpunkGarden",
			"NebulaStarfield",
			"UdcWingsAndHexes",
			"SocialPortals",
			"DigitalEchoes",
			"LibraryCourseScreens",
			"HexFlashcardTotems",
			"AvatarMirrorAlcove",
		]:
			child.queue_free()

	_echo_container = Node3D.new()
	_echo_container.name = "DigitalEchoes"
	add_child(_echo_container)

	_course_screens_root = Node3D.new()
	_course_screens_root.name = "LibraryCourseScreens"
	add_child(_course_screens_root)

	_totems_root = Node3D.new()
	_totems_root.name = "HexFlashcardTotems"
	add_child(_totems_root)

	_nebula_motes.clear()
	_frontier_tiles.clear()
	_gantry_units.clear()
	_astrolabe_rings.clear()
	_holo_pages.clear()
	_arcade_cabinets.clear()

	# 0. Apply the Painterly Cosmic Dream Nebula & Starfield Sky Shader!
	_apply_dream_nebula_sky()

	# 1. Build the 3 concentric realms: Enclosed Library -> Solarpunk Garden -> Giant Hex Tiles
	_build_enclosed_library_building()
	_build_solarpunk_garden_ring()
	_spawn_nebula_starfield()
	_spawn_udc_wings_and_giant_hex_tiles()
	_spawn_social_portals()
	_spawn_library_course_screens([])
	_spawn_hex_flashcard_totems([])
	_spawn_digital_echoes([])
	_build_avatar_mirror_alcove()

	# In the Godot 3D Editor preview (`@tool`), stop here so you can fly around
	# and inspect the 3-story Library, Garden & Giant Hexes without running game HUD/network logic!
	if Engine.is_editor_hint():
		return

	# 2. Apply unified Cozy Cosmic HUD theme (matching the 2D Desktop App!) & mount Wardrobe (`C`)
	var cosmic_theme: Theme = LOCI_THEME_SCRIPT.build_cosmic_theme()
	for hud_child in $HudLayer.get_children():
		if hud_child is Control:
			(hud_child as Control).theme = cosmic_theme
	var saved_avatar_cfg: Dictionary = AVATAR_RIG_SCRIPT.load_avatar_recipe(Anamnesis.last_archive_root)
	_apply_avatar_config_everywhere(saved_avatar_cfg)
	_wardrobe_ui = AVATAR_WARDROBE_UI_SCRIPT.new()
	_wardrobe_ui.theme = cosmic_theme
	$HudLayer.add_child(_wardrobe_ui)
	_wardrobe_ui.setup_wardrobe(saved_avatar_cfg, Anamnesis.last_archive_root)
	_wardrobe_ui.config_changed.connect(_on_wardrobe_config_changed)
	_wardrobe_ui.expression_changed.connect(_on_wardrobe_expression_changed)
	_wardrobe_ui.camera_preset_requested.connect(_on_studio_camera_preset)
	_wardrobe_ui.closed.connect(_close_wardrobe)

	# 2b. Mount the In-World 2D Holo-Tablet (`Tab` key) synced 1-to-1 with 2D Desktop!
	_holo_tablet_ui = HOLO_TABLET_UI_SCRIPT.new()
	_holo_tablet_ui.theme = cosmic_theme
	$HudLayer.add_child(_holo_tablet_ui)
	_holo_tablet_ui.setup_tablet()
	_holo_tablet_ui.channel_selected.connect(func(ch_id: String) -> void:
		_active_tablet_channel = ch_id
		Anamnesis.fetch_social_posts(ch_id)
	)
	_holo_tablet_ui.post_submitted.connect(func(ch_id: String, txt: String, udc: String) -> void:
		_active_tablet_channel = ch_id
		Anamnesis.create_social_post(ch_id, txt, udc)
	)
	_holo_tablet_ui.cheer_requested.connect(func(peer_id: String) -> void:
		Anamnesis.send_cheer(peer_id)
	)
	_holo_tablet_ui.refresh_requested.connect(func() -> void:
		Anamnesis.fetch_study_data()
		Anamnesis.fetch_friends()
		Anamnesis.fetch_social_posts(_active_tablet_channel)
	)
	_holo_tablet_ui.closed.connect(_close_holo_tablet)

	# 2c. Mount the Starlight Garden Arcade Overlay (5 playable games!)
	_arcade_ui = ARCADE_OVERLAY_UI_SCRIPT.new()
	_arcade_ui.theme = cosmic_theme
	$HudLayer.add_child(_arcade_ui)
	_arcade_ui.setup_arcade()
	_arcade_ui.closed.connect(_close_arcade_ui)

	# 2d. Mount the non-blocking Walk-Up Voice & Subtitle HUD + spawn companions!
	_npc_dialogue_ui = NPC_DIALOGUE_UI_SCRIPT.new()
	_npc_dialogue_ui.theme = cosmic_theme
	$HudLayer.add_child(_npc_dialogue_ui)
	_npc_dialogue_ui.setup_ui()
	_npc_dialogue_ui.closed.connect(_close_npc_dialogue)
	_npc_dialogue_ui.viseme_changed.connect(_on_npc_viseme_changed)
	_npc_dialogue_ui.listening_changed.connect(_on_npc_listening_changed)
	_npc_dialogue_ui.addressee_resolved.connect(_on_npc_addressee_resolved)
	_npc_dialogue_ui.text_focus_changed.connect(_on_npc_text_focus_changed)
	_npc_dialogue_ui.language_mode_changed.connect(_on_npc_language_mode_changed)
	_spawn_npc_companions([])

	# 3. Wire player look/interact signals to the HUD
	player.waypost_focused.connect(_on_waypost_focused)
	player.waypost_interacted.connect(_on_waypost_interacted)
	prompt_label.visible = false
	inspect_panel.visible = false

	# 3. Connect to the live Anamnesis Desktop App bridge (127.0.0.1:47291)
	Anamnesis.connected.connect(_on_anamnesis_connected)
	Anamnesis.summary_loaded.connect(_on_summary_loaded)
	Anamnesis.loci_loaded.connect(_on_loci_loaded)
	Anamnesis.friends_loaded.connect(_on_friends_loaded)
	Anamnesis.study_data_loaded.connect(_on_study_data_loaded)
	Anamnesis.arcade_loaded.connect(_on_arcade_loaded)
	Anamnesis.cartography_loaded.connect(_on_cartography_loaded)
	Anamnesis.cheer_sent.connect(_on_cheer_sent)
	Anamnesis.social_posts_loaded.connect(_on_social_posts_loaded)
	Anamnesis.social_post_created.connect(_on_social_post_created)
	Anamnesis.dialogue_scenarios_loaded.connect(_on_dialogue_scenarios_loaded)
	Anamnesis.dialogue_turn_completed.connect(_on_dialogue_turn_completed)
	Anamnesis.dialogue_debrief_loaded.connect(_on_dialogue_debrief_loaded)
	Anamnesis.speech_tts_ready.connect(_on_speech_tts_ready)
	Anamnesis.speech_stt_ready.connect(_on_speech_stt_ready)
	Anamnesis.mic_status_updated.connect(_on_mic_status_updated)
	Anamnesis.mic_utterance_transcribed.connect(_on_mic_utterance_transcribed)
	Anamnesis.bridge_error.connect(_on_bridge_error)

	if Anamnesis.is_connected_to_bridge:
		_on_anamnesis_connected(Anamnesis.last_app_version, Anamnesis.last_archive_root)
	else:
		status_label.text = "Your Library of Loci  ·  Offline Mode (start Anamnesis Desktop for live sync)"


func _process(delta: float) -> void:
	_time_elapsed += delta

	# Gently float & shimmer materializing frontier hexagons strictly by their learning-driven `base_alpha`!
	for tile_info in _frontier_tiles:
		var node: Node3D = tile_info["node"]
		if not is_instance_valid(node):
			continue
		var mat: StandardMaterial3D = tile_info["material"]
		var rim_mat: Variant = tile_info.get("rim_material", null)
		var base_y: float = float(tile_info["base_y"])
		var base_alpha: float = float(tile_info["base_alpha"])
		var phase: float = float(tile_info["phase"])

		var target_alpha: float = clampf(base_alpha + sin(_time_elapsed * 0.8 + phase) * 0.04, 0.10, 0.95)
		var hover_amp: float = lerpf(0.45, 0.08, target_alpha)

		node.position.y = base_y + sin(_time_elapsed * 0.95 + phase) * hover_amp
		mat.albedo_color.a = target_alpha
		mat.emission_energy_multiplier = 0.18 + target_alpha * 0.35
		if rim_mat is StandardMaterial3D:
			rim_mat.albedo_color.a = clampf(target_alpha + 0.15, 0.18, 0.95)
			rim_mat.emission_energy_multiplier = 0.35 + target_alpha * 0.55

	# Subtle slow drift for nebula light motes in the cosmic void
	for mote in _nebula_motes:
		var m_node: Node3D = mote["node"]
		m_node.position.y = mote["base_y"] + sin(_time_elapsed * 0.4 + mote["phase"]) * 0.9

	# Gently rotate the holographic astrolabe above the Central Information & Discovery Desk
	for i in range(_astrolabe_rings.size()):
		var ring: Node3D = _astrolabe_rings[i]
		ring.rotate_y(delta * (0.35 if i % 2 == 0 else -0.28))
		ring.rotate_x(delta * (0.15 if i % 2 == 0 else -0.18))

	# Animate the Robotic Gantry Book Retrieval System gliding smoothly around all 3 stories!
	for g in _gantry_units:
		var pivot: Node3D = g["pivot"]
		var carriage: Node3D = g["carriage"]
		var arm: Node3D = g["arm"]
		var speed: float = g["orbit_speed"]
		var phase: float = g["phase"]

		# Smooth orbit around the circular dome track
		pivot.rotate_y(delta * speed)
		# Book-retriever shuttle glides smoothly up & down across Stories 1, 2, and 3
		var wave: float = 0.5 + 0.5 * sin(_time_elapsed * 0.55 + phase)
		carriage.position.y = lerpf(2.8, 15.2, wave)
		# Robotic picker arm gently reaches out toward shelves & retracts
		arm.position.z = lerpf(-0.9, -2.0, 0.5 + 0.5 * sin(_time_elapsed * 1.3 + phase))

	# Gently float the cyan/pink/purple holographic book ribbons inside the Library!
	for hp in _holo_pages:
		var p_node: Node3D = hp["node"]
		if is_instance_valid(p_node):
			p_node.position.y = float(hp["base_y"]) + sin(_time_elapsed * 0.85 + float(hp["phase"])) * 0.45

	# Walk-up proximity + gaze NPC speaker selection every 0.15s (zero movement lock!)
	if not Engine.is_editor_hint() and _npc_dialogue_ui != null and player != null:
		_speaker_scan_accum += delta
		if _speaker_scan_accum >= 0.15:
			_speaker_scan_accum = 0.0
			_update_walkup_speaker_focus()


## Handle C (Avatar Wardrobe), Space (flip flashcard), and 1-4 (FSRS recall rating)!
func _unhandled_input(event: InputEvent) -> void:
	if Engine.is_editor_hint():
		return
	if event is InputEventKey and not event.pressed and not event.echo:
		if event.keycode == KEY_T and _npc_dialogue_ui and _npc_dialogue_ui.visible:
			_npc_dialogue_ui.set_ptt_pressed(false)
			get_viewport().set_input_as_handled()
		return
	if event is InputEventKey and event.pressed and not event.echo:
		if _npc_dialogue_ui and _npc_dialogue_ui.has_method("is_typing_focused") and _npc_dialogue_ui.is_typing_focused():
			if event.keycode == KEY_ESCAPE:
				_npc_dialogue_ui.cancel_text_input()
				get_viewport().set_input_as_handled()
			return
		if _npc_dialogue_ui and _npc_dialogue_ui.visible:
			if event.keycode == KEY_M:
				_npc_dialogue_ui.toggle_mute()
				get_viewport().set_input_as_handled()
				return
			if event.keycode == KEY_T:
				_npc_dialogue_ui.set_ptt_pressed(true)
				get_viewport().set_input_as_handled()
				return
			if event.keycode == KEY_ENTER or event.keycode == KEY_KP_ENTER:
				_npc_dialogue_ui.toggle_text_input()
				get_viewport().set_input_as_handled()
				return
		if event.keycode == KEY_ESCAPE and _arcade_ui and _arcade_ui.visible:
			_close_arcade_ui()
			get_viewport().set_input_as_handled()
			return
		if _arcade_ui and _arcade_ui.visible:
			return
		if event.keycode == KEY_TAB:
			if _holo_tablet_ui and _holo_tablet_ui.visible:
				_close_holo_tablet()
			else:
				_open_holo_tablet()
			get_viewport().set_input_as_handled()
			return
		if event.keycode == KEY_ESCAPE and _holo_tablet_ui and _holo_tablet_ui.visible:
			_close_holo_tablet()
			get_viewport().set_input_as_handled()
			return
		if _holo_tablet_ui and _holo_tablet_ui.visible:
			# Let LineEdit typing inside the Holo-Tablet work without triggering C/Space hotkeys!
			return
		if event.keycode == KEY_C:
			if _wardrobe_ui and _wardrobe_ui.visible:
				_close_wardrobe()
			else:
				_open_wardrobe()
			get_viewport().set_input_as_handled()
			return
		if event.keycode == KEY_ESCAPE and _wardrobe_ui and _wardrobe_ui.visible:
			_close_wardrobe()
			get_viewport().set_input_as_handled()
			return
	# 360° Avatar Turntable Drag + Mouse Wheel Zoom while Studio Wardrobe is open!
	if _wardrobe_ui and _wardrobe_ui.visible:
		if event is InputEventMouseButton:
			var mb := event as InputEventMouseButton
			if mb.position.x > 438.0:
				if mb.button_index == MOUSE_BUTTON_LEFT or mb.button_index == MOUSE_BUTTON_RIGHT:
					_studio_dragging = mb.pressed
				elif mb.pressed and mb.button_index == MOUSE_BUTTON_WHEEL_UP:
					_studio_dist = clampf(_studio_dist - 0.18, 0.95, 4.4)
					_update_studio_camera_transform()
					get_viewport().set_input_as_handled()
				elif mb.pressed and mb.button_index == MOUSE_BUTTON_WHEEL_DOWN:
					_studio_dist = clampf(_studio_dist + 0.18, 0.95, 4.4)
					_update_studio_camera_transform()
					get_viewport().set_input_as_handled()
		elif event is InputEventMouseMotion and _studio_dragging:
			var mm := event as InputEventMouseMotion
			if _mirror_avatar and is_instance_valid(_mirror_avatar):
				_mirror_avatar.rotate_y(mm.relative.x * 0.012)
			_studio_height = clampf(_studio_height + mm.relative.y * 0.0035, 0.55, 2.05)
			_update_studio_camera_transform()
			get_viewport().set_input_as_handled()
		return
	if _active_totem == null or not inspect_panel.visible:
		return
	if event is InputEventKey and event.pressed and not event.echo:
		if event.keycode == KEY_SPACE:
			if not _active_card_revealed:
				_reveal_active_flashcard()
			get_viewport().set_input_as_handled()
		elif event.keycode == KEY_Q:
			_close_active_flashcard()
			get_viewport().set_input_as_handled()
		elif _active_card_revealed and event.keycode in [KEY_1, KEY_2, KEY_3, KEY_4]:
			var rating: int = 1
			if event.keycode == KEY_2:
				rating = 2
			elif event.keycode == KEY_3:
				rating = 3
			elif event.keycode == KEY_4:
				rating = 4
			_rate_active_flashcard(rating)
			get_viewport().set_input_as_handled()


# =============================================================================
# ZONE 1: Grand 3-Story Enclosed Library, Spiral Staircases, Central Info &
#         Discovery Desk & Robotic Gantry Book Retrieval System (0m – 28m)
# =============================================================================

func _build_enclosed_library_building() -> void:
	var lib_root := Node3D.new()
	lib_root.name = "EnclosedLibraryBuilding"
	add_child(lib_root)

	# --- Retro-Futuristic Warm Ceramic, Deep Slate Floor, Brushed Steel & Thin Neon Mats ---
	var floor_mat := StandardMaterial3D.new()
	floor_mat.albedo_color = Color(0.09, 0.14, 0.18)         # Deep polished slate-teal (Image 2)
	floor_mat.metallic = 0.14
	floor_mat.roughness = 0.30

	var ceramic_mat := StandardMaterial3D.new()
	ceramic_mat.albedo_color = Color(0.84, 0.80, 0.72)       # Warm matte retro-futuristic cream/ivory
	ceramic_mat.roughness = 0.60

	var wall_mat := StandardMaterial3D.new()
	wall_mat.albedo_color = Color(0.24, 0.23, 0.26)          # Soft dark slate architectural backing
	wall_mat.roughness = 0.82

	var timber_mat := StandardMaterial3D.new()
	timber_mat.albedo_color = Color(0.38, 0.26, 0.18)
	timber_mat.roughness = 0.70

	var steel_mat := StandardMaterial3D.new()
	steel_mat.albedo_color = Color(0.76, 0.79, 0.83)         # Brushed architectural steel rails
	steel_mat.metallic = 0.72
	steel_mat.roughness = 0.26

	var sage_cushion_mat := StandardMaterial3D.new()
	sage_cushion_mat.albedo_color = Color(0.26, 0.44, 0.34)  # Solarpunk sage nook upholstery
	sage_cushion_mat.roughness = 0.88

	var cream_cushion_mat := StandardMaterial3D.new()
	cream_cushion_mat.albedo_color = Color(0.86, 0.81, 0.70)
	cream_cushion_mat.roughness = 0.85

	var warm_glow_mat := StandardMaterial3D.new()
	warm_glow_mat.albedo_color = Color(0.99, 0.86, 0.56)
	warm_glow_mat.emission_enabled = true
	warm_glow_mat.emission = Color(0.99, 0.78, 0.42)
	warm_glow_mat.emission_energy_multiplier = 2.0

	var holo_cyan_mat := StandardMaterial3D.new()
	holo_cyan_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	holo_cyan_mat.albedo_color = Color(0.09, 0.91, 0.89, 0.82)   # Signature #17e8e2 Electric Cyan
	holo_cyan_mat.emission_enabled = true
	holo_cyan_mat.emission = Color(0.09, 0.91, 0.89)
	holo_cyan_mat.emission_energy_multiplier = 1.45

	var neon_pink_mat := StandardMaterial3D.new()
	neon_pink_mat.albedo_color = Color(0.96, 0.18, 0.69)         # Signature #f42eb1 Hot Pink
	neon_pink_mat.emission_enabled = true
	neon_pink_mat.emission = Color(0.96, 0.18, 0.69)
	neon_pink_mat.emission_energy_multiplier = 1.5

	var neon_purple_mat := StandardMaterial3D.new()
	neon_purple_mat.albedo_color = Color(0.80, 0.0, 1.0)         # Signature #cc00ff Cosmic Purple
	neon_purple_mat.emission_enabled = true
	neon_purple_mat.emission = Color(0.80, 0.0, 1.0)
	neon_purple_mat.emission_energy_multiplier = 1.35

	var glass_window_mat := StandardMaterial3D.new()
	glass_window_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	glass_window_mat.albedo_color = Color(0.42, 0.82, 0.84, 0.22)
	glass_window_mat.roughness = 0.12

	# --- 1. Grand Circular Slate-Teal Floor + Concentric Cream Guidance Rings ---
	var floor_body := StaticBody3D.new()
	var floor_mesh := MeshInstance3D.new()
	var cyl := CylinderMesh.new()
	cyl.top_radius = LIBRARY_RADIUS + 0.5
	cyl.bottom_radius = LIBRARY_RADIUS + 0.5
	cyl.height = 0.8
	cyl.radial_segments = 48
	floor_mesh.mesh = cyl
	floor_mesh.material_override = floor_mat
	floor_mesh.position = Vector3(0.0, -0.35, 0.0)
	floor_body.add_child(floor_mesh)

	for ring_r in [10.5, 20.5]:
		var floor_ring := MeshInstance3D.new()
		var fr_tor := TorusMesh.new()
		fr_tor.inner_radius = float(ring_r) - 0.28
		fr_tor.outer_radius = float(ring_r) + 0.28
		fr_tor.rings = 48
		floor_ring.mesh = fr_tor
		floor_ring.material_override = ceramic_mat
		floor_ring.position = Vector3(0.0, 0.04, 0.0)
		floor_ring.scale = Vector3(1.0, 0.08, 1.0)
		floor_body.add_child(floor_ring)

	var floor_col := CollisionShape3D.new()
	var col_shape := CylinderShape3D.new()
	col_shape.radius = LIBRARY_RADIUS + 0.5
	col_shape.height = 0.8
	floor_col.shape = col_shape
	floor_col.position = Vector3(0.0, -0.35, 0.0)
	floor_body.add_child(floor_col)
	lib_root.add_child(floor_body)

	# --- 2. Central Glowing Cyan Core & Discovery Hub (Image 1 + Image 2) ------
	_build_central_info_desk(lib_root, ceramic_mat, steel_mat, warm_glow_mat, holo_cyan_mat)

	# Warm soaring ambient lights illuminating all 3 cream ceramic gallery levels
	for light_y in [7.2, 16.0]:
		var main_light := OmniLight3D.new()
		main_light.light_color = Color(1.0, 0.90, 0.72)
		main_light.light_energy = 4.2
		main_light.omni_range = 48.0
		main_light.position = Vector3(0.0, light_y, 0.0)
		lib_root.add_child(main_light)

	# --- 3. 3-Story Retro-Futuristic Rotunda Walls & Curved Cream Galleries --
	var book_colors: Array[Color] = [
		Color(0.58, 0.24, 0.24),
		Color(0.22, 0.44, 0.36),
		Color(0.28, 0.34, 0.56),
		Color(0.66, 0.48, 0.22),
		Color(0.46, 0.28, 0.52),
	]

	for i in range(9):
		var wing: Dictionary = UDC_WINGS[i]
		var next_wing: Dictionary = UDC_WINGS[(i + 1) % 9]
		var door_deg: float = float(wing["deg"])
		var next_deg: float = float(next_wing["deg"])
		if next_deg <= door_deg:
			next_deg += 360.0
		var wall_deg: float = (door_deg + next_deg) * 0.5

		# A) Solid 3-Story Wall Bay (modular drop-in `library/wall_bay.glb` repeats 9x!)
		var wall_rad: float = deg_to_rad(wall_deg)
		var wall_dir := Vector3(sin(wall_rad), 0.0, -cos(wall_rad))
		var wall_pos: Vector3 = wall_dir * LIBRARY_RADIUS

		var wall_bay := StaticBody3D.new()
		wall_bay.name = "LibraryWallBay_%d" % i
		wall_bay.position = wall_pos
		lib_root.add_child(wall_bay)
		wall_bay.look_at(Vector3(0.0, 0.0, 0.0), Vector3.UP)

		var panel_col := CollisionShape3D.new()
		var p_shape := BoxShape3D.new()
		p_shape.size = Vector3(12.8, LIBRARY_WALL_HEIGHT, 1.0)
		panel_col.shape = p_shape
		panel_col.position = Vector3(0.0, LIBRARY_WALL_HEIGHT * 0.5, 0.0)
		wall_bay.add_child(panel_col)

		var custom_bay: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("library/wall_bay")
		if custom_bay != null:
			wall_bay.add_child(custom_bay)
		else:
			# Architectural backing wall + recessed cream pilaster columns
			var panel := MeshInstance3D.new()
			var p_box := BoxMesh.new()
			p_box.size = Vector3(12.8, LIBRARY_WALL_HEIGHT, 1.0)
			panel.mesh = p_box
			panel.material_override = wall_mat
			panel.position = Vector3(0.0, LIBRARY_WALL_HEIGHT * 0.5, 0.0)
			wall_bay.add_child(panel)

			for side_pil in [-5.85, 5.85]:
				var pil := MeshInstance3D.new()
				var pil_box := BoxMesh.new()
				pil_box.size = Vector3(1.1, LIBRARY_WALL_HEIGHT, 1.4)
				pil.mesh = pil_box
				pil.material_override = ceramic_mat
				pil.position = Vector3(side_pil, LIBRARY_WALL_HEIGHT * 0.5, -0.35)
				wall_bay.add_child(pil)

			# Three full stories of recessed warm-lit bookshelves!
			for tier in range(3):
				var base_y: float = float(tier) * STORY_HEIGHT
				var shelf_frame := MeshInstance3D.new()
				var sf_box := BoxMesh.new()
				sf_box.size = Vector3(10.4, 5.0, 0.90)
				shelf_frame.mesh = sf_box
				shelf_frame.material_override = timber_mat
				shelf_frame.position = Vector3(0.0, base_y + 2.55, -0.85)
				wall_bay.add_child(shelf_frame)

				# Thin tucked shelf accent strip along top of each alcove
				var shelf_strip := MeshInstance3D.new()
				var st_box := BoxMesh.new()
				st_box.size = Vector3(10.0, 0.045, 0.045)
				shelf_strip.mesh = st_box
				shelf_strip.material_override = warm_glow_mat if tier == 0 else (holo_cyan_mat if tier == 1 else neon_pink_mat)
				shelf_strip.position = Vector3(0.0, base_y + 5.02, -1.32)
				wall_bay.add_child(shelf_strip)

				for row in range(4):
					var book_strip := MeshInstance3D.new()
					var b_box := BoxMesh.new()
					b_box.size = Vector3(9.6, 0.68, 0.34)
					book_strip.mesh = b_box
					var b_mat := StandardMaterial3D.new()
					b_mat.albedo_color = book_colors[(i + tier * 2 + row) % book_colors.size()]
					b_mat.roughness = 0.75
					book_strip.material_override = b_mat
					book_strip.position = Vector3(0.0, base_y + 0.85 + float(row) * 1.12, -1.20)
					wall_bay.add_child(book_strip)

		# Walkable Floor 2 (`y = 6.2m`) & Floor 3 (`y = 12.4m`) Thick Rounded Cream Galleries!
		for floor_idx in [1, 2]:
			var fy: float = float(floor_idx) * STORY_HEIGHT
			var gallery_deck := MeshInstance3D.new()
			var gd_box := BoxMesh.new()
			gd_box.size = Vector3(13.2, 0.72, 4.5)
			gallery_deck.mesh = gd_box
			gallery_deck.material_override = ceramic_mat
			gallery_deck.position = Vector3(0.0, fy - 0.36, -2.65)
			wall_bay.add_child(gallery_deck)

			# Rounded retro-futuristic ceramic belly fascia along inner edge (Image 2)
			var belly := MeshInstance3D.new()
			var bl_cyl := CylinderMesh.new()
			bl_cyl.top_radius = 0.42
			bl_cyl.bottom_radius = 0.42
			bl_cyl.height = 13.2
			belly.mesh = bl_cyl
			belly.material_override = ceramic_mat
			belly.rotation.z = PI * 0.5
			belly.position = Vector3(0.0, fy - 0.38, -4.82)
			wall_bay.add_child(belly)

			var gallery_col := CollisionShape3D.new()
			var gc_shape := BoxShape3D.new()
			gc_shape.size = Vector3(13.2, 0.72, 4.5)
			gallery_col.shape = gc_shape
			gallery_col.position = Vector3(0.0, fy - 0.36, -2.65)
			wall_bay.add_child(gallery_col)

			# Sleek Twin Tubular Brushed-Steel Balustrade Rails
			for rail_h in [0.58, 1.08]:
				var rail_bar := MeshInstance3D.new()
				var rb_cyl := CylinderMesh.new()
				rb_cyl.top_radius = 0.04
				rb_cyl.bottom_radius = 0.04
				rb_cyl.height = 13.2
				rail_bar.mesh = rb_cyl
				rail_bar.material_override = steel_mat
				rail_bar.rotation.z = PI * 0.5
				rail_bar.position = Vector3(0.0, fy + float(rail_h), -4.72)
				wall_bay.add_child(rail_bar)

			for st_x in [-5.5, -1.8, 1.8, 5.5]:
				var st_post := MeshInstance3D.new()
				var sp_cyl := CylinderMesh.new()
				sp_cyl.top_radius = 0.035
				sp_cyl.bottom_radius = 0.035
				sp_cyl.height = 1.12
				st_post.mesh = sp_cyl
				st_post.material_override = steel_mat
				st_post.position = Vector3(st_x, fy + 0.56, -4.72)
				wall_bay.add_child(st_post)

			# Razor-Thin Crisp Glowing Neon Light Strip tucked under balcony fascia (Image 3 accent!)
			var neon_strip := MeshInstance3D.new()
			var ns_box := BoxMesh.new()
			ns_box.size = Vector3(13.0, 0.045, 0.045)
			neon_strip.mesh = ns_box
			neon_strip.material_override = holo_cyan_mat if floor_idx == 1 else neon_pink_mat
			neon_strip.position = Vector3(0.0, fy - 0.76, -4.85)
			wall_bay.add_child(neon_strip)

			# Warm Retro Pendant Globe Lamp suspended cozily beneath the balcony
			var sconce := MeshInstance3D.new()
			var s_sphere := SphereMesh.new()
			s_sphere.radius = 0.24
			s_sphere.height = 0.48
			sconce.mesh = s_sphere
			sconce.material_override = warm_glow_mat
			sconce.position = Vector3(0.0, fy - 0.98, -4.35)
			wall_bay.add_child(sconce)

		# B) Grand Open Ground-Floor Doorway + Bridging Upper-Story Walkways at every `door_deg`
		var door_rad: float = deg_to_rad(door_deg)
		var door_dir := Vector3(sin(door_rad), 0.0, -cos(door_rad))
		var door_frame := StaticBody3D.new()
		door_frame.name = "LibraryDoorway_%s" % wing["code"]
		door_frame.position = door_dir * LIBRARY_RADIUS
		lib_root.add_child(door_frame)
		door_frame.look_at(Vector3(0.0, 0.0, 0.0), Vector3.UP)

		var transom := MeshInstance3D.new()
		var tr_box := BoxMesh.new()
		tr_box.size = Vector3(7.6, LIBRARY_WALL_HEIGHT - 5.8, 1.1)
		transom.mesh = tr_box
		transom.material_override = wall_mat
		transom.position = Vector3(0.0, 5.8 + (LIBRARY_WALL_HEIGHT - 5.8) * 0.5, 0.0)
		door_frame.add_child(transom)

		for floor_idx in [1, 2]:
			var fy: float = float(floor_idx) * STORY_HEIGHT
			var bridge_deck := MeshInstance3D.new()
			var bd_box := BoxMesh.new()
			bd_box.size = Vector3(8.0, 0.72, 4.5)
			bridge_deck.mesh = bd_box
			bridge_deck.material_override = ceramic_mat
			bridge_deck.position = Vector3(0.0, fy - 0.36, -2.65)
			door_frame.add_child(bridge_deck)

			var bridge_belly := MeshInstance3D.new()
			var bb_cyl := CylinderMesh.new()
			bb_cyl.top_radius = 0.42
			bb_cyl.bottom_radius = 0.42
			bb_cyl.height = 8.0
			bridge_belly.mesh = bb_cyl
			bridge_belly.material_override = ceramic_mat
			bridge_belly.rotation.z = PI * 0.5
			bridge_belly.position = Vector3(0.0, fy - 0.38, -4.82)
			door_frame.add_child(bridge_belly)

			var bridge_col := CollisionShape3D.new()
			var bc_shape := BoxShape3D.new()
			bc_shape.size = Vector3(8.0, 0.72, 4.5)
			bridge_col.shape = bc_shape
			bridge_col.position = Vector3(0.0, fy - 0.36, -2.65)
			door_frame.add_child(bridge_col)

			for rail_h in [0.58, 1.08]:
				var b_rail := MeshInstance3D.new()
				var br_cyl := CylinderMesh.new()
				br_cyl.top_radius = 0.04
				br_cyl.bottom_radius = 0.04
				br_cyl.height = 8.0
				b_rail.mesh = br_cyl
				b_rail.material_override = steel_mat
				b_rail.rotation.z = PI * 0.5
				b_rail.position = Vector3(0.0, fy + float(rail_h), -4.72)
				door_frame.add_child(b_rail)

			var d_neon := MeshInstance3D.new()
			var dn_box := BoxMesh.new()
			dn_box.size = Vector3(7.9, 0.045, 0.045)
			d_neon.mesh = dn_box
			d_neon.material_override = holo_cyan_mat if floor_idx == 1 else neon_pink_mat
			d_neon.position = Vector3(0.0, fy - 0.76, -4.85)
			door_frame.add_child(d_neon)

		# Thin crisp UDC doorway accent bar inside the Library
		var door_glow := StandardMaterial3D.new()
		door_glow.albedo_color = wing["color"]
		door_glow.emission_enabled = true
		door_glow.emission = wing["color"]
		door_glow.emission_energy_multiplier = 1.6

		var door_trim := MeshInstance3D.new()
		var dt_box := BoxMesh.new()
		dt_box.size = Vector3(7.0, 0.14, 1.25)
		door_trim.mesh = dt_box
		door_trim.material_override = door_glow
		door_trim.position = Vector3(0.0, 5.75, 0.0)
		door_frame.add_child(door_trim)

		var door_sign := Label3D.new()
		door_sign.text = "WING %s · %s" % [wing["code"], wing["title"]]
		door_sign.font_size = 34
		door_sign.outline_size = 6
		door_sign.modulate = Color(0.98, 0.96, 1.0)
		door_sign.position = Vector3(0.0, 6.85, -4.85)
		door_frame.add_child(door_sign)

		# Heavy Sculpted Ceramic Structural Rib curving inward up to the Open-Sky Ceiling Oculus (Image 2!)
		var rib := MeshInstance3D.new()
		var rib_box := BoxMesh.new()
		rib_box.size = Vector3(1.15, 1.35, LIBRARY_RADIUS - 11.0)
		rib.mesh = rib_box
		rib.material_override = ceramic_mat
		rib.position = Vector3(0.0, LIBRARY_WALL_HEIGHT + 3.0, -((LIBRARY_RADIUS + 11.5) * 0.5))
		rib.rotation_degrees = Vector3(-19.0, 0.0, 0.0)
		door_frame.add_child(rib)

	# --- 3B. Three Cozy Circular Reading Nook Pods (Image 4!) along alternating bays ---
	for nook_idx in [1, 4, 7]:
		var w_a: Dictionary = UDC_WINGS[nook_idx]
		var w_b: Dictionary = UDC_WINGS[(nook_idx + 1) % 9]
		var d_a: float = float(w_a["deg"])
		var d_b: float = float(w_b["deg"])
		if d_b <= d_a:
			d_b += 360.0
		var bay_rad: float = deg_to_rad((d_a + d_b) * 0.5)
		var bay_pos := Vector3(sin(bay_rad), 0.0, -cos(bay_rad)) * (LIBRARY_RADIUS - 3.6)
		_build_circular_reading_nook(
			lib_root,
			bay_pos,
			Vector3(0.0, 0.0, 0.0),
			ceramic_mat,
			sage_cushion_mat,
			timber_mat,
			holo_cyan_mat,
			warm_glow_mat,
			glass_window_mat
		)

	# --- 3C. Retro-Futuristic Curved Cream Lounge Couches (Image 2!) ---------
	_build_lounge_couch(lib_root, Vector3(9.2, 0.0, 8.2), deg_to_rad(32.0), ceramic_mat, cream_cushion_mat, holo_cyan_mat, warm_glow_mat)
	_build_lounge_couch(lib_root, Vector3(-12.8, 0.0, 13.8), deg_to_rad(-38.0), ceramic_mat, cream_cushion_mat, holo_cyan_mat, warm_glow_mat)

	# --- 4. Two Grand Walkable Spiral Staircases (Ground -> Floor 2 -> Floor 3) -
	_build_spiral_staircase(lib_root, Vector3(19.5, 0.0, 0.0), 0.0, timber_mat, steel_mat, neon_pink_mat)
	_build_spiral_staircase(lib_root, Vector3(-19.5, 0.0, 0.0), PI, timber_mat, steel_mat, holo_cyan_mat)

	# --- 5. Articulated White-Ceramic & Cyan Robotic Book Retrieval Gantries (Image 1!) ---
	_build_robotic_gantry_system(lib_root, ceramic_mat, steel_mat, holo_cyan_mat, warm_glow_mat)

	# --- 5b. Floating Cyan / Hot-Pink / Cosmic-Purple Holographic Book Ribbons!
	var holo_mats: Array[StandardMaterial3D] = [holo_cyan_mat, neon_pink_mat, neon_purple_mat]
	for h_i in range(18):
		var h_angle: float = float(h_i) * (TAU / 18.0)
		var h_radius: float = 16.5 + (float(h_i % 3) * 1.4)
		var h_y: float = 4.2 + float(h_i % 6) * 2.2
		var holo_page := MeshInstance3D.new()
		var hp_box := BoxMesh.new()
		hp_box.size = Vector3(0.95, 1.25, 0.04)
		holo_page.mesh = hp_box
		holo_page.material_override = holo_mats[h_i % holo_mats.size()]
		holo_page.position = Vector3(sin(h_angle) * h_radius, h_y, -cos(h_angle) * h_radius)
		holo_page.rotation_degrees = Vector3(0.0, -rad_to_deg(h_angle), 8.0 if (h_i % 2 == 0) else -8.0)
		lib_root.add_child(holo_page)
		_holo_pages.append({"node": holo_page, "base_y": h_y, "phase": float(h_i) * 0.75})

	# --- 6. Grand Stepped Open-Sky Ceramic Ceiling Oculus Ring Overhead (Image 2!) ---
	var roof_apron := MeshInstance3D.new()
	var ra_tor := TorusMesh.new()
	ra_tor.inner_radius = 15.0
	ra_tor.outer_radius = LIBRARY_RADIUS + 0.6
	ra_tor.rings = 48
	ra_tor.ring_segments = 12
	roof_apron.mesh = ra_tor
	roof_apron.material_override = wall_mat
	roof_apron.position = Vector3(0.0, LIBRARY_WALL_HEIGHT + 2.4, 0.0)
	roof_apron.scale = Vector3(1.0, 0.42, 1.0)
	lib_root.add_child(roof_apron)

	var oculus_collar := MeshInstance3D.new()
	var oc_tor := TorusMesh.new()
	oc_tor.inner_radius = 11.4
	oc_tor.outer_radius = 15.4
	oc_tor.rings = 48
	oc_tor.ring_segments = 14
	oculus_collar.mesh = oc_tor
	oculus_collar.material_override = ceramic_mat
	oculus_collar.position = Vector3(0.0, LIBRARY_WALL_HEIGHT + 5.2, 0.0)
	oculus_collar.scale = Vector3(1.0, 0.72, 1.0)
	lib_root.add_child(oculus_collar)

	var oculus_rail := MeshInstance3D.new()
	var or_tor := TorusMesh.new()
	or_tor.inner_radius = 11.3
	or_tor.outer_radius = 11.45
	or_tor.rings = 48
	oculus_rail.mesh = or_tor
	oculus_rail.material_override = holo_cyan_mat
	oculus_rail.position = Vector3(0.0, LIBRARY_WALL_HEIGHT + 4.35, 0.0)
	lib_root.add_child(oculus_rail)


## Build one Circular Cozy Reading Nook Pod (Image 4; swappable via `library/reading_nook.glb`).
func _build_circular_reading_nook(
	parent: Node3D,
	pos: Vector3,
	look_target: Vector3,
	ceramic_mat: StandardMaterial3D,
	sage_mat: StandardMaterial3D,
	timber_mat: StandardMaterial3D,
	cyan_mat: StandardMaterial3D,
	warm_mat: StandardMaterial3D,
	glass_mat: StandardMaterial3D
) -> void:
	var nook := Node3D.new()
	nook.name = "ReadingNookPod"
	nook.position = pos
	parent.add_child(nook)
	nook.look_at(look_target, Vector3.UP)

	var custom_nook: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("library/reading_nook")
	if custom_nook != null:
		nook.add_child(custom_nook)
		return

	# Thick rounded ceramic outer portal shell ring standing upright facing center (`-Z`)
	var front_ring := MeshInstance3D.new()
	var fr_tor := TorusMesh.new()
	fr_tor.inner_radius = 2.05
	fr_tor.outer_radius = 2.55
	fr_tor.rings = 32
	fr_tor.ring_segments = 14
	front_ring.mesh = fr_tor
	front_ring.material_override = ceramic_mat
	front_ring.position = Vector3(0.0, 2.55, 0.0)
	front_ring.rotation_degrees = Vector3(90.0, 0.0, 0.0)
	nook.add_child(front_ring)

	# Thin glowing mint/cyan inner rim accents
	for side_s in [-1.0, 1.0]:
		var glow_bar := MeshInstance3D.new()
		var gb_box := BoxMesh.new()
		gb_box.size = Vector3(0.08, 1.4, 0.25)
		glow_bar.mesh = gb_box
		glow_bar.material_override = cyan_mat
		glow_bar.position = Vector3(side_s * 1.98, 2.35, -0.22)
		nook.add_child(glow_bar)

	# Cozy deep floor & curved sage-green cushion benches
	var rug := MeshInstance3D.new()
	var rg_box := BoxMesh.new()
	rg_box.size = Vector3(3.1, 0.14, 2.8)
	rug.mesh = rg_box
	rug.material_override = timber_mat
	rug.position = Vector3(0.0, 0.07, 1.1)
	nook.add_child(rug)

	for seat_x in [-1.25, 1.25]:
		var bench := MeshInstance3D.new()
		var bn_box := BoxMesh.new()
		bn_box.size = Vector3(0.75, 0.52, 2.2)
		bench.mesh = bn_box
		bench.material_override = sage_mat
		bench.position = Vector3(seat_x, 0.36, 1.15)
		nook.add_child(bench)

	# Potted cozy foliage tucked inside the left rim (`height = radius * 2.0`)
	var bush := MeshInstance3D.new()
	var b_sph := SphereMesh.new()
	b_sph.radius = 0.42
	b_sph.height = 0.84
	bush.mesh = b_sph
	bush.material_override = sage_mat
	bush.position = Vector3(-1.32, 1.02, 0.65)
	nook.add_child(bush)

	# Circular garden window & warm desk light inside the back of the pod
	var back_win := MeshInstance3D.new()
	var bw_cyl := CylinderMesh.new()
	bw_cyl.top_radius = 1.25
	bw_cyl.bottom_radius = 1.25
	bw_cyl.height = 0.08
	back_win.mesh = bw_cyl
	back_win.material_override = glass_mat
	back_win.position = Vector3(0.0, 2.45, 2.35)
	back_win.rotation_degrees = Vector3(90.0, 0.0, 0.0)
	nook.add_child(back_win)

	var warm_lamp := MeshInstance3D.new()
	var wl_sph := SphereMesh.new()
	wl_sph.radius = 0.18
	wl_sph.height = 0.36
	warm_lamp.mesh = wl_sph
	warm_lamp.material_override = warm_mat
	warm_lamp.position = Vector3(0.95, 1.15, 1.65)
	nook.add_child(warm_lamp)


## Build one Retro-Futuristic Curved Cream Lounge Couch (Image 2; swappable via `library/lounge_couch.glb`).
func _build_lounge_couch(
	parent: Node3D,
	pos: Vector3,
	rot_y: float,
	ceramic_mat: StandardMaterial3D,
	cushion_mat: StandardMaterial3D,
	cyan_mat: StandardMaterial3D,
	warm_mat: StandardMaterial3D
) -> void:
	var couch := Node3D.new()
	couch.name = "LoungeCouch"
	couch.position = pos
	couch.rotation.y = rot_y
	parent.add_child(couch)

	var custom_couch: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("library/lounge_couch")
	if custom_couch != null:
		couch.add_child(custom_couch)
		return

	var base := MeshInstance3D.new()
	var b_box := BoxMesh.new()
	b_box.size = Vector3(4.2, 0.56, 1.55)
	base.mesh = b_box
	base.material_override = ceramic_mat
	base.position = Vector3(0.0, 0.28, 0.0)
	couch.add_child(base)

	var cushion := MeshInstance3D.new()
	var c_box := BoxMesh.new()
	c_box.size = Vector3(3.75, 0.26, 1.15)
	cushion.mesh = c_box
	cushion.material_override = cushion_mat
	cushion.position = Vector3(0.0, 0.66, -0.06)
	couch.add_child(cushion)

	var backrest := MeshInstance3D.new()
	var br_box := BoxMesh.new()
	br_box.size = Vector3(4.1, 0.85, 0.34)
	backrest.mesh = br_box
	backrest.material_override = ceramic_mat
	backrest.position = Vector3(0.0, 0.92, 0.58)
	couch.add_child(backrest)

	# Rounded corner arm bolsters + low monitor desk behind the couch
	for arm_x in [-2.05, 2.05]:
		var arm := MeshInstance3D.new()
		var a_cyl := CylinderMesh.new()
		a_cyl.top_radius = 0.42
		a_cyl.bottom_radius = 0.42
		a_cyl.height = 1.52
		arm.mesh = a_cyl
		arm.material_override = ceramic_mat
		arm.position = Vector3(arm_x, 0.58, 0.0)
		arm.rotation_degrees = Vector3(90.0, 0.0, 0.0)
		couch.add_child(arm)

	var under_strip := MeshInstance3D.new()
	var us_box := BoxMesh.new()
	us_box.size = Vector3(4.1, 0.04, 0.04)
	under_strip.mesh = us_box
	under_strip.material_override = cyan_mat
	under_strip.position = Vector3(0.0, 0.06, -0.78)
	couch.add_child(under_strip)

	var monitor := MeshInstance3D.new()
	var m_box := BoxMesh.new()
	m_box.size = Vector3(1.15, 0.68, 0.06)
	monitor.mesh = m_box
	monitor.material_override = warm_mat
	monitor.position = Vector3(-0.6, 1.48, 0.72)
	monitor.rotation_degrees = Vector3(-12.0, 0.0, 0.0)
	couch.add_child(monitor)


## Build the Central Cyan Core & Holographic Discovery Hub (Image 1 + Image 2).
func _build_central_info_desk(
	parent: Node3D,
	ceramic_mat: StandardMaterial3D,
	steel_mat: StandardMaterial3D,
	warm_glow_mat: StandardMaterial3D,
	holo_cyan_mat: StandardMaterial3D
) -> void:
	var desk_body: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
	desk_body.name = "CentralInfoDesk"
	desk_body.position = Vector3(0.0, 0.0, 0.0)
	parent.add_child(desk_body)
	desk_body.set("udc_code", "INFO_DESK")
	desk_body.set("wing_title", "Central Information & Discovery Desk")
	desk_body.set("compass_deg", 0.0)

	# Drop-in Blender override: drop `assets/models/library/info_desk.glb` to replace the desk!
	var custom_desk: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("library/info_desk")
	if custom_desk != null:
		desk_body.add_child(custom_desk)
	else:
		# Stepped cream ceramic pedestal & thin cyan glow ring (Image 1!)
		var plinth := MeshInstance3D.new()
		var pl_cyl := CylinderMesh.new()
		pl_cyl.top_radius = 4.6
		pl_cyl.bottom_radius = 4.9
		pl_cyl.height = 0.28
		pl_cyl.radial_segments = 32
		plinth.mesh = pl_cyl
		plinth.material_override = ceramic_mat
		plinth.position = Vector3(0.0, 0.14, 0.0)
		desk_body.add_child(plinth)

		var floor_glow := MeshInstance3D.new()
		var fg_tor := TorusMesh.new()
		fg_tor.inner_radius = 4.55
		fg_tor.outer_radius = 4.65
		fg_tor.rings = 40
		floor_glow.mesh = fg_tor
		floor_glow.material_override = holo_cyan_mat
		floor_glow.position = Vector3(0.0, 0.28, 0.0)
		desk_body.add_child(floor_glow)

		# Sleek circular reception counter ring (outer radius 4.1m)
		var counter := MeshInstance3D.new()
		var c_cyl := CylinderMesh.new()
		c_cyl.top_radius = 4.1
		c_cyl.bottom_radius = 3.9
		c_cyl.height = 1.05
		c_cyl.radial_segments = 32
		counter.mesh = c_cyl
		counter.material_override = ceramic_mat
		counter.position = Vector3(0.0, 0.72, 0.0)
		desk_body.add_child(counter)

		# Central Translucent Cyan Glass Archive Core Cylinder (Image 1!)
		var core_glass := MeshInstance3D.new()
		var cg_cyl := CylinderMesh.new()
		cg_cyl.top_radius = 1.55
		cg_cyl.bottom_radius = 1.55
		cg_cyl.height = 3.4
		cg_cyl.radial_segments = 28
		core_glass.mesh = cg_cyl
		core_glass.material_override = holo_cyan_mat
		core_glass.position = Vector3(0.0, 2.75, 0.0)
		desk_body.add_child(core_glass)

		var core_cap := MeshInstance3D.new()
		var cc_cyl := CylinderMesh.new()
		cc_cyl.top_radius = 1.72
		cc_cyl.bottom_radius = 1.72
		cc_cyl.height = 0.42
		cc_cyl.radial_segments = 28
		core_cap.mesh = cc_cyl
		core_cap.material_override = ceramic_mat
		core_cap.position = Vector3(0.0, 4.55, 0.0)
		desk_body.add_child(core_cap)

		for strut_k in range(4):
			var sa: float = float(strut_k) * (TAU / 4.0)
			var strut := MeshInstance3D.new()
			var st_box := BoxMesh.new()
			st_box.size = Vector3(0.18, 3.6, 0.22)
			strut.mesh = st_box
			strut.material_override = steel_mat
			strut.position = Vector3(cos(sa) * 1.65, 2.75, sin(sa) * 1.65)
			strut.rotation.y = -sa
			desk_body.add_child(strut)

		# 4 Glowing Holographic UDC Discovery Screens angled around the circular desk
		for k in range(4):
			var a: float = float(k) * (TAU / 4.0) + (PI * 0.25)
			var screen := MeshInstance3D.new()
			var s_box := BoxMesh.new()
			s_box.size = Vector3(1.45, 0.85, 0.06)
			screen.mesh = s_box
			screen.material_override = holo_cyan_mat
			var s_pos := Vector3(sin(a) * 3.55, 1.72, -cos(a) * 3.55)
			screen.position = s_pos
			desk_body.add_child(screen)
			screen.look_at(s_pos + Vector3(sin(a), 0.25, -cos(a)), Vector3.UP)

	# Floating glowing Astrolabe Orb & rotating holo-rings rising above the cyan core!
	var orb := MeshInstance3D.new()
	var sph := SphereMesh.new()
	sph.radius = 0.65
	sph.height = 1.30
	orb.mesh = sph
	orb.material_override = warm_glow_mat
	orb.position = Vector3(0.0, 5.5, 0.0)
	desk_body.add_child(orb)

	for r_idx in range(2):
		var r_mesh := MeshInstance3D.new()
		var r_tor := TorusMesh.new()
		r_tor.inner_radius = 1.15 + float(r_idx) * 0.35
		r_tor.outer_radius = 1.24 + float(r_idx) * 0.35
		r_mesh.mesh = r_tor
		r_mesh.material_override = holo_cyan_mat if r_idx == 1 else warm_glow_mat
		r_mesh.position = Vector3(0.0, 5.5, 0.0)
		r_mesh.rotation_degrees = Vector3(28.0 * (r_idx + 1), 35.0 * r_idx, 18.0)
		desk_body.add_child(r_mesh)
		_astrolabe_rings.append(r_mesh)

	var desk_label := Label3D.new()
	desk_label.text = "INFORMATION & DISCOVERY CORE\nOpen UDC Catalog · Book Retrieval"
	desk_label.font_size = 32
	desk_label.outline_size = 6
	desk_label.modulate = Color(0.96, 0.98, 1.0)
	desk_label.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	desk_label.position = Vector3(0.0, 7.1, 0.0)
	desk_body.add_child(desk_label)

	var col := CollisionShape3D.new()
	var shape := CylinderShape3D.new()
	shape.radius = 4.6
	shape.height = 2.0
	col.shape = shape
	col.position = Vector3(0.0, 1.0, 0.0)
	desk_body.add_child(col)

	# L-0C1 Central Desk Placeholder Companion Robot (walk up & just talk!)
	var bot: StaticBody3D = DESK_ROBOT_SCRIPT.new()
	bot.name = "LociDeskBot"
	bot.configure(Color(0.09, 0.91, 0.89), "")
	bot.position = Vector3(0.0, 0.0, 5.15)
	parent.add_child(bot)
	bot.rotation.y = PI
	_desk_bot = bot
	_npc_nodes_by_id["loci_bot"] = bot

	# Tactile 3D Desk Language Switch right beside L-0C1 (cycles AUTO -> EN -> DE)
	var sw_body: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
	sw_body.name = "DeskLanguageSwitch"
	sw_body.position = Vector3(1.55, 0.0, 4.95)
	parent.add_child(sw_body)
	sw_body.set("udc_code", "DESK_LANG_SWITCH")
	sw_body.set("wing_title", "Voice Language Switch")
	sw_body.set("compass_deg", 0.0)

	var sw_ped := MeshInstance3D.new()
	var sw_cyl := CylinderMesh.new()
	sw_cyl.top_radius = 0.22
	sw_cyl.bottom_radius = 0.28
	sw_cyl.height = 1.08
	sw_ped.mesh = sw_cyl
	sw_ped.material_override = ceramic_mat
	sw_ped.position = Vector3(0.0, 0.54, 0.0)
	sw_body.add_child(sw_ped)

	var sw_cap := MeshInstance3D.new()
	var sw_box := BoxMesh.new()
	sw_box.size = Vector3(0.56, 0.22, 0.14)
	sw_cap.mesh = sw_box
	sw_cap.material_override = holo_cyan_mat
	sw_cap.position = Vector3(0.0, 1.16, 0.0)
	sw_cap.rotation_degrees = Vector3(-22.0, 0.0, 0.0)
	sw_body.add_child(sw_cap)

	_desk_lang_label = Label3D.new()
	_desk_lang_label.text = "Voice: AUTO\n(EN ⇄ DE)"
	_desk_lang_label.font_size = 22
	_desk_lang_label.outline_size = 6
	_desk_lang_label.pixel_size = 0.0020
	_desk_lang_label.modulate = Color(0.95, 0.99, 1.0)
	_desk_lang_label.outline_modulate = Color(0.06, 0.06, 0.14, 0.92)
	_desk_lang_label.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	_desk_lang_label.position = Vector3(0.0, 1.62, 0.0)
	sw_body.add_child(_desk_lang_label)

	var sw_col := CollisionShape3D.new()
	var sw_shape := CylinderShape3D.new()
	sw_shape.radius = 0.36
	sw_shape.height = 1.4
	sw_col.shape = sw_shape
	sw_col.position = Vector3(0.0, 0.7, 0.0)
	sw_body.add_child(sw_col)


## Build a smooth, walkable 2-turn Spiral Staircase ascending Ground -> Floor 2 -> Floor 3!
func _build_spiral_staircase(
	parent: Node3D,
	center_pos: Vector3,
	start_angle: float,
	timber_mat: StandardMaterial3D,
	steel_mat: StandardMaterial3D,
	strip_mat: StandardMaterial3D
) -> void:
	var stair_body := StaticBody3D.new()
	stair_body.name = "SpiralStaircase"
	stair_body.position = center_pos
	parent.add_child(stair_body)

	var total_height: float = STORY_HEIGHT * 2.0 # Reaches Floor 3 (`12.4m`)!
	var step_count: int = 56
	var stair_radius: float = 2.85
	var turns: float = 2.0

	# Central brushed-steel spiral spine column
	var spine := MeshInstance3D.new()
	var s_cyl := CylinderMesh.new()
	s_cyl.top_radius = 0.42
	s_cyl.bottom_radius = 0.48
	s_cyl.height = total_height + 1.4
	spine.mesh = s_cyl
	spine.material_override = steel_mat
	spine.position = Vector3(0.0, (total_height + 1.4) * 0.5, 0.0)
	stair_body.add_child(spine)

	var spine_col := CollisionShape3D.new()
	var sp_shape := CylinderShape3D.new()
	sp_shape.radius = 0.48
	sp_shape.height = total_height + 1.4
	spine_col.shape = sp_shape
	spine_col.position = Vector3(0.0, (total_height + 1.4) * 0.5, 0.0)
	stair_body.add_child(spine_col)

	# 56 gentle treads (`0.22m` rise each) with thin glowing step-edge strips & smooth colliders!
	for s in range(step_count):
		var t: float = float(s) / float(step_count)
		var angle: float = start_angle + t * TAU * turns
		var y: float = (float(s) + 0.5) * (total_height / float(step_count))
		var radial := Vector3(cos(angle), 0.0, sin(angle))
		var step_pos := radial * (stair_radius * 0.58) + Vector3(0.0, y, 0.0)

		var tread := MeshInstance3D.new()
		var box := BoxMesh.new()
		box.size = Vector3(stair_radius * 0.92, 0.14, 0.85)
		tread.mesh = box
		tread.material_override = timber_mat
		tread.position = step_pos
		tread.rotation.y = -angle
		stair_body.add_child(tread)

		# Thin glowing light strip tracing the outer nose of every 2nd step
		if s % 2 == 0:
			var step_glow := MeshInstance3D.new()
			var sg_box := BoxMesh.new()
			sg_box.size = Vector3(stair_radius * 0.88, 0.035, 0.035)
			step_glow.mesh = sg_box
			step_glow.material_override = strip_mat
			step_glow.position = step_pos + Vector3(0.0, -0.05, 0.0)
			step_glow.rotation.y = -angle
			stair_body.add_child(step_glow)

		var col := CollisionShape3D.new()
		var shape := BoxShape3D.new()
		shape.size = Vector3(stair_radius * 0.92, 0.18, 0.98)
		col.shape = shape
		col.position = step_pos
		col.rotation = Vector3(deg_to_rad(-16.0), -angle, 0.0)
		stair_body.add_child(col)

		if s % 2 == 0:
			var post := MeshInstance3D.new()
			var p_cyl := CylinderMesh.new()
			p_cyl.top_radius = 0.04
			p_cyl.bottom_radius = 0.04
			p_cyl.height = 1.05
			post.mesh = p_cyl
			post.material_override = steel_mat
			post.position = radial * (stair_radius * 0.96) + Vector3(0.0, y + 0.52, 0.0)
			stair_body.add_child(post)

	var outward: Vector3 = Vector3(center_pos.x, 0.0, center_pos.z).normalized()
	for fy in [STORY_HEIGHT, STORY_HEIGHT * 2.0]:
		var landing := MeshInstance3D.new()
		var l_box := BoxMesh.new()
		l_box.size = Vector3(4.2, 0.32, 3.6)
		landing.mesh = l_box
		landing.material_override = timber_mat
		var l_pos: Vector3 = outward * 3.2 + Vector3(0.0, fy - 0.16, 0.0)
		landing.position = l_pos
		stair_body.add_child(landing)
		landing.look_at(center_pos + l_pos + outward, Vector3.UP)

		var l_col := CollisionShape3D.new()
		var lc_shape := BoxShape3D.new()
		lc_shape.size = Vector3(4.2, 0.32, 3.6)
		l_col.shape = lc_shape
		l_col.position = l_pos
		l_col.rotation = landing.rotation
		stair_body.add_child(l_col)


## Build the Overhead Articulated White-Ceramic & Steel Robotic Book Gantry System (Image 1!).
func _build_robotic_gantry_system(
	parent: Node3D,
	ceramic_mat: StandardMaterial3D,
	steel_mat: StandardMaterial3D,
	holo_cyan_mat: StandardMaterial3D,
	warm_glow_mat: StandardMaterial3D
) -> void:
	var gantry_root := Node3D.new()
	gantry_root.name = "RoboticBookGantrySystem"
	parent.add_child(gantry_root)

	var track_radius: float = LIBRARY_RADIUS - 5.2
	var track_y: float = LIBRARY_WALL_HEIGHT - 1.2

	# Sleek circular overhead white-ceramic + glowing track ring
	var track := MeshInstance3D.new()
	var t_ring := TorusMesh.new()
	t_ring.inner_radius = track_radius - 0.22
	t_ring.outer_radius = track_radius + 0.22
	t_ring.rings = 64
	track.mesh = t_ring
	track.material_override = ceramic_mat
	track.position = Vector3(0.0, track_y, 0.0)
	gantry_root.add_child(track)

	var track_glow := MeshInstance3D.new()
	var tg_ring := TorusMesh.new()
	tg_ring.inner_radius = track_radius - 0.05
	tg_ring.outer_radius = track_radius + 0.05
	tg_ring.rings = 64
	track_glow.mesh = tg_ring
	track_glow.material_override = warm_glow_mat
	track_glow.position = Vector3(0.0, track_y - 0.22, 0.0)
	gantry_root.add_child(track_glow)

	# Spawn 2 Articulated White-Ceramic & Cyan Jointed Gantry Cranes gliding around the rotunda!
	var configs: Array = [
		{"start_rot": 0.4, "speed": 0.14, "phase": 0.0},
		{"start_rot": 3.5, "speed": -0.11, "phase": 2.4},
	]
	for idx in range(configs.size()):
		var cfg: Dictionary = configs[idx]
		var pivot := Node3D.new()
		pivot.name = "GantryCrane_%d" % idx
		pivot.rotation.y = float(cfg["start_rot"])
		gantry_root.add_child(pivot)

		var trolley := MeshInstance3D.new()
		var tr_box := BoxMesh.new()
		tr_box.size = Vector3(1.7, 0.72, 1.2)
		trolley.mesh = tr_box
		trolley.material_override = ceramic_mat
		trolley.position = Vector3(0.0, track_y, track_radius)
		pivot.add_child(trolley)

		var mast := MeshInstance3D.new()
		var m_cyl := CylinderMesh.new()
		m_cyl.top_radius = 0.15
		m_cyl.bottom_radius = 0.15
		m_cyl.height = 15.2
		mast.mesh = m_cyl
		mast.material_override = steel_mat
		mast.position = Vector3(0.0, track_y - 7.6, track_radius)
		pivot.add_child(mast)

		var carriage := Node3D.new()
		carriage.position = Vector3(0.0, 9.0, track_radius)
		pivot.add_child(carriage)

		var pod := MeshInstance3D.new()
		var pod_box := BoxMesh.new()
		pod_box.size = Vector3(1.25, 0.95, 1.15)
		pod.mesh = pod_box
		pod.material_override = ceramic_mat
		carriage.add_child(pod)

		var joint_ring := MeshInstance3D.new()
		var jr_cyl := CylinderMesh.new()
		jr_cyl.top_radius = 0.56
		jr_cyl.bottom_radius = 0.56
		jr_cyl.height = 0.24
		joint_ring.mesh = jr_cyl
		joint_ring.material_override = holo_cyan_mat
		joint_ring.rotation.z = PI * 0.5
		carriage.add_child(joint_ring)

		var arm := Node3D.new()
		arm.position = Vector3(0.0, 0.0, -1.2)
		carriage.add_child(arm)

		var boom := MeshInstance3D.new()
		var bm_cyl := CylinderMesh.new()
		bm_cyl.top_radius = 0.13
		bm_cyl.bottom_radius = 0.16
		bm_cyl.height = 2.4
		boom.mesh = bm_cyl
		boom.material_override = ceramic_mat
		boom.rotation.x = PI * 0.5
		boom.position = Vector3(0.0, 0.0, 0.6)
		arm.add_child(boom)

		var carried_book := MeshInstance3D.new()
		var bk_box := BoxMesh.new()
		bk_box.size = Vector3(0.45, 0.62, 0.16)
		carried_book.mesh = bk_box
		carried_book.material_override = warm_glow_mat
		carried_book.position = Vector3(0.0, 0.05, -0.55)
		arm.add_child(carried_book)

		_gantry_units.append({
			"pivot": pivot,
			"carriage": carriage,
			"arm": arm,
			"orbit_speed": float(cfg["speed"]),
			"phase": float(cfg["phase"]),
		})


# =============================================================================
# ZONE 2: Lush 3-Hex Trefoil Solarpunk Garden Surrounding the Library
#         (3 giant merged 124m Hexagons -> EXACTLY 9 flush neighbor UDC Hexes!)
# =============================================================================

func _build_solarpunk_garden_ring() -> void:
	var garden_root := Node3D.new()
	garden_root.name = "SolarpunkGarden"
	add_child(garden_root)

	var grass_mat := StandardMaterial3D.new()
	grass_mat.albedo_color = Color(0.17, 0.42, 0.25)
	grass_mat.roughness = 0.92

	var rim_mat := StandardMaterial3D.new()
	rim_mat.albedo_color = Color(0.09, 0.91, 0.89)               # Signature #17e8e2 Bioluminescent Cyan
	rim_mat.emission_enabled = true
	rim_mat.emission = Color(0.09, 0.91, 0.89)
	rim_mat.emission_energy_multiplier = 0.85

	# Build the 3 mutually touching 124m-wide Garden Hexagons (zero gaps, zero overlap!)
	for g_coord in GARDEN_HEXES:
		var g_pos: Vector3 = hex_to_world(g_coord.x, g_coord.y)

		var lawn_body := StaticBody3D.new()
		lawn_body.name = "GardenHex_%d_%d" % [g_coord.x, g_coord.y]
		lawn_body.position = g_pos
		garden_root.add_child(lawn_body)

		var lawn_mesh := MeshInstance3D.new()
		var hex_cyl := CylinderMesh.new()
		hex_cyl.top_radius = HEX_RADIUS
		hex_cyl.bottom_radius = HEX_RADIUS * 0.94
		hex_cyl.height = 1.4
		hex_cyl.radial_segments = 6
		hex_cyl.rings = 1
		lawn_mesh.mesh = hex_cyl
		lawn_mesh.material_override = grass_mat
		lawn_mesh.position = Vector3(0.0, -0.70, 0.0)
		lawn_body.add_child(lawn_mesh)

		# Exact flat-edge 6-sided collider so stepping between Garden & UDC Hexes is 100% seamless!
		var lawn_col := CollisionShape3D.new()
		lawn_col.shape = hex_cyl.create_convex_shape()
		lawn_col.position = Vector3(0.0, -0.70, 0.0)
		lawn_body.add_child(lawn_col)

		# Glowing emerald perimeter trim tucked safely underneath (-0.22) so grass stays lush green!
		var rim_mesh := MeshInstance3D.new()
		var rim_cyl := CylinderMesh.new()
		rim_cyl.top_radius = HEX_RADIUS + 0.35
		rim_cyl.bottom_radius = HEX_RADIUS + 0.25
		rim_cyl.height = 0.22
		rim_cyl.radial_segments = 6
		rim_cyl.rings = 1
		rim_mesh.mesh = rim_cyl
		rim_mesh.material_override = rim_mat
		rim_mesh.position = Vector3(0.0, -0.22, 0.0)
		lawn_body.add_child(rim_mesh)

	# Shared garden materials (warm stone walkways, wooden trunks, lush foliage, glowing lanterns)
	var path_mat := StandardMaterial3D.new()
	path_mat.albedo_color = Color(0.56, 0.50, 0.42)
	path_mat.roughness = 0.85

	var trunk_mat := StandardMaterial3D.new()
	trunk_mat.albedo_color = Color(0.32, 0.22, 0.15)
	trunk_mat.roughness = 0.88

	var canopy_mats: Array[StandardMaterial3D] = []
	for col in [Color(0.20, 0.56, 0.32), Color(0.28, 0.66, 0.38), Color(0.16, 0.48, 0.34)]:
		var cm := StandardMaterial3D.new()
		cm.albedo_color = col
		cm.roughness = 0.82
		canopy_mats.append(cm)

	var lantern_mat := StandardMaterial3D.new()
	lantern_mat.albedo_color = Color(1.0, 0.88, 0.52)
	lantern_mat.emission_enabled = true
	lantern_mat.emission = Color(1.0, 0.82, 0.42)
	lantern_mat.emission_energy_multiplier = 2.4

	var flower_colors: Array[Color] = [
		Color(0.09, 0.91, 0.89), # Signature #17e8e2 Electric Cyan bioluminescence
		Color(0.96, 0.18, 0.69), # Signature #f42eb1 Hot Neon Pink
		Color(0.80, 0.00, 1.00), # Signature #cc00ff Cosmic Purple
		Color(0.32, 0.95, 0.68), # Solarpunk Emerald-Mint
	]

	# 9 Radiating Stone Garden Walkways connecting each Library Doorway directly onto its
	# matching UDC Mega-Hex (`62m` for the 3 cove wings, `109.4m` for the 6 shoulder wings!)
	for i in range(9):
		var wing: Dictionary = UDC_WINGS[i]
		var deg: float = float(wing["deg"])
		var rad: float = deg_to_rad(deg)
		var dir := Vector3(sin(rad), 0.0, -cos(rad))
		var side := Vector3(dir.z, 0.0, -dir.x)
		var is_cove: bool = bool(wing["cove"])
		var border_dist: float = HEX_RADIUS if is_cove else (hex_to_world(int(wing["q"]), int(wing["r"])).length() * (2.0 / 3.0))

		# Stone walkway extending cleanly from Library doorway (28m) right across the garden edge!
		var path_len: float = border_dist - LIBRARY_RADIUS + 5.5
		var path_mesh := MeshInstance3D.new()
		var p_box := BoxMesh.new()
		p_box.size = Vector3(6.8, 0.14, path_len)
		path_mesh.mesh = p_box
		path_mesh.material_override = path_mat
		var mid_dist: float = LIBRARY_RADIUS + path_len * 0.5 - 1.0
		path_mesh.position = dir * mid_dist + Vector3(0.0, -0.01, 0.0)
		garden_root.add_child(path_mesh)
		path_mesh.look_at(path_mesh.position + dir, Vector3.UP)

		# Warm glowing garden lanterns spaced cozily along each walkway
		var lantern_steps: Array = [42.0] if is_cove else [44.0, 74.0, 98.0]
		for l_dist_raw in lantern_steps:
			var l_dist: float = float(l_dist_raw)
			for s_sign in [-1.0, 1.0]:
				var post_pos: Vector3 = dir * l_dist + side * (s_sign * 4.6)
				var custom_lantern: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("garden/lantern")
				if custom_lantern != null:
					custom_lantern.position = post_pos
					garden_root.add_child(custom_lantern)
				else:
					var post := MeshInstance3D.new()
					var post_cyl := CylinderMesh.new()
					post_cyl.top_radius = 0.10
					post_cyl.bottom_radius = 0.14
					post_cyl.height = 3.6
					post.mesh = post_cyl
					post.material_override = trunk_mat
					post.position = post_pos + Vector3(0.0, 1.8, 0.0)
					garden_root.add_child(post)

					var bulb := MeshInstance3D.new()
					var b_sph := SphereMesh.new()
					b_sph.radius = 0.30
					b_sph.height = 0.60
					bulb.mesh = b_sph
					bulb.material_override = lantern_mat
					bulb.position = post_pos + Vector3(0.0, 3.75, 0.0)
					garden_root.add_child(bulb)

	# Lush Solarpunk Groves & Hex Flower Beds across all 3 giant Trefoil Garden lobes!
	for g_idx in range(GARDEN_HEXES.size()):
		var g_center: Vector3 = hex_to_world(GARDEN_HEXES[g_idx].x, GARDEN_HEXES[g_idx].y)
		var out_dir: Vector3 = g_center.normalized()
		var out_side := Vector3(out_dir.z, 0.0, -out_dir.x)

		# Spacious central solarpunk meadow + 12 layered trees per lobe (36 lush trees total!)
		var lobe_trees: Array = [
			{"fwd": -8.0, "lat": -26.0, "h": 6.4, "r": 3.4},
			{"fwd": -8.0, "lat": 26.0, "h": 6.8, "r": 3.6},
			{"fwd": 4.0, "lat": -16.0, "h": 8.0, "r": 4.2},
			{"fwd": 4.0, "lat": 16.0, "h": 7.4, "r": 3.8},
			{"fwd": 12.0, "lat": 0.0, "h": 9.2, "r": 4.8},
			{"fwd": 20.0, "lat": -32.0, "h": 6.2, "r": 3.3},
			{"fwd": 20.0, "lat": 32.0, "h": 6.6, "r": 3.5},
			{"fwd": 28.0, "lat": -14.0, "h": 7.6, "r": 4.0},
			{"fwd": 28.0, "lat": 14.0, "h": 7.2, "r": 3.7},
			{"fwd": 42.0, "lat": -6.0, "h": 6.8, "r": 3.5},
			{"fwd": 42.0, "lat": 6.0, "h": 6.0, "r": 3.2},
			{"fwd": 36.0, "lat": 0.0, "h": 8.2, "r": 4.3},
		]
		for t_idx in range(lobe_trees.size()):
			var td: Dictionary = lobe_trees[t_idx]
			var t_pos: Vector3 = g_center + out_dir * float(td["fwd"]) + out_side * float(td["lat"])
			if t_pos.length() < LIBRARY_RADIUS + 8.5:
				continue
			_spawn_solarpunk_tree(
				garden_root,
				t_pos,
				float(td["h"]),
				float(td["r"]),
				trunk_mat,
				canopy_mats[(g_idx + t_idx) % canopy_mats.size()]
			)

		# 3 Raised Hexagonal Flower/Herb Beds per garden lobe (9 beds total!)
		for b_i in range(3):
			var b_lat: float = (-18.0 + float(b_i) * 18.0)
			var b_fwd: float = 18.0 if b_i != 1 else -4.0
			var bed_pos: Vector3 = g_center + out_dir * b_fwd + out_side * b_lat
			if bed_pos.length() < LIBRARY_RADIUS + 8.0:
				continue
			var bed := MeshInstance3D.new()
			var bed_cyl := CylinderMesh.new()
			bed_cyl.top_radius = 3.2
			bed_cyl.bottom_radius = 3.5
			bed_cyl.height = 0.48
			bed_cyl.radial_segments = 6
			bed.mesh = bed_cyl
			bed.material_override = path_mat
			bed.position = bed_pos + Vector3(0.0, 0.20, 0.0)
			garden_root.add_child(bed)

			var fcol: Color = flower_colors[(g_idx * 3 + b_i) % flower_colors.size()]
			var bloom_mat := StandardMaterial3D.new()
			bloom_mat.albedo_color = fcol
			bloom_mat.emission_enabled = true
			bloom_mat.emission = fcol
			bloom_mat.emission_energy_multiplier = 0.75
			# Bioluminescent glowing mushroom / lotus clusters in signature cyan, pink & purple!
			for f_i in range(6):
				var fa: float = float(f_i) * (TAU / 6.0)
				var stem_h: float = 0.75 + float(f_i % 3) * 0.42
				var stem := MeshInstance3D.new()
				var st_cyl := CylinderMesh.new()
				st_cyl.top_radius = 0.08
				st_cyl.bottom_radius = 0.12
				st_cyl.height = stem_h
				stem.mesh = st_cyl
				stem.material_override = path_mat
				stem.position = bed_pos + Vector3(cos(fa) * 1.55, 0.42 + stem_h * 0.5, sin(fa) * 1.55)
				garden_root.add_child(stem)

				var cap := MeshInstance3D.new()
				var cap_sph := SphereMesh.new()
				cap_sph.radius = 0.46 + float(f_i % 2) * 0.18
				cap_sph.height = 0.44
				cap_sph.is_hemisphere = true
				cap.mesh = cap_sph
				cap.material_override = bloom_mat
				cap.position = bed_pos + Vector3(cos(fa) * 1.55, 0.42 + stem_h, sin(fa) * 1.55)
				garden_root.add_child(cap)

	# Build the open-air Starlight Garden Arcade Pavilion housing all 5 interactive cabinets!
	_build_garden_arcade_pavilion(garden_root, path_mat)


func _build_garden_arcade_pavilion(garden_root: Node3D, path_mat: StandardMaterial3D) -> void:
	var pav_pos := Vector3(14.5, 0.0, -38.9)
	var pav := Node3D.new()
	pav.name = "StarlightGardenArcade"
	pav.position = pav_pos
	garden_root.add_child(pav)

	# Short stone spur walkway joining the 0° front garden walkway directly to the pavilion
	var spur := MeshInstance3D.new()
	var sp_box := BoxMesh.new()
	sp_box.size = Vector3(14.0, 0.14, 4.2)
	spur.mesh = sp_box
	spur.material_override = path_mat
	spur.position = Vector3(-7.0, -0.01, 0.0)
	pav.add_child(spur)

	# Circular slate-teal platform with `-0.5m` foundation skirt
	var deck_mat := StandardMaterial3D.new()
	deck_mat.albedo_color = Color(0.11, 0.16, 0.22)
	deck_mat.roughness = 0.46
	var deck_body := StaticBody3D.new()
	pav.add_child(deck_body)
	var deck_mesh := MeshInstance3D.new()
	var d_cyl := CylinderMesh.new()
	d_cyl.top_radius = 6.8
	d_cyl.bottom_radius = 7.2
	d_cyl.height = 0.72
	d_cyl.radial_segments = 12
	deck_mesh.mesh = d_cyl
	deck_mesh.material_override = deck_mat
	deck_mesh.position = Vector3(0.0, -0.18, 0.0)
	deck_body.add_child(deck_mesh)
	var deck_col := CollisionShape3D.new()
	deck_col.shape = d_cyl.create_convex_shape()
	deck_col.position = Vector3(0.0, -0.18, 0.0)
	deck_body.add_child(deck_col)

	# Glowing cyan & pink open-oculus canopy rings (never sealed snowglobes!)
	var cyan_mat := StandardMaterial3D.new()
	cyan_mat.albedo_color = Color(0.09, 0.91, 0.89)
	cyan_mat.emission_enabled = true
	cyan_mat.emission = Color(0.09, 0.91, 0.89)
	cyan_mat.emission_energy_multiplier = 1.8

	var pink_mat := StandardMaterial3D.new()
	pink_mat.albedo_color = Color(0.96, 0.18, 0.69)
	pink_mat.emission_enabled = true
	pink_mat.emission = Color(0.96, 0.18, 0.69)
	pink_mat.emission_energy_multiplier = 1.6

	var cream_mat := StandardMaterial3D.new()
	cream_mat.albedo_color = Color(0.84, 0.80, 0.72)
	cream_mat.roughness = 0.58

	for pi in range(6):
		var pa: float = float(pi) * (TAU / 6.0) + (PI / 6.0)
		var pillar := MeshInstance3D.new()
		var p_cyl := CylinderMesh.new()
		p_cyl.top_radius = 0.18
		p_cyl.bottom_radius = 0.24
		p_cyl.height = 4.6
		pillar.mesh = p_cyl
		pillar.material_override = cream_mat
		pillar.position = Vector3(cos(pa) * 6.0, 2.3, sin(pa) * 6.0)
		pav.add_child(pillar)

	var outer_ring := MeshInstance3D.new()
	var or_tor := TorusMesh.new()
	or_tor.inner_radius = 5.6
	or_tor.outer_radius = 6.2
	outer_ring.mesh = or_tor
	outer_ring.material_override = cream_mat
	outer_ring.position = Vector3(0.0, 4.55, 0.0)
	pav.add_child(outer_ring)

	var glow_ring := MeshInstance3D.new()
	var gr_tor := TorusMesh.new()
	gr_tor.inner_radius = 5.42
	gr_tor.outer_radius = 5.56
	glow_ring.mesh = gr_tor
	glow_ring.material_override = cyan_mat
	glow_ring.position = Vector3(0.0, 4.46, 0.0)
	pav.add_child(glow_ring)

	var top_pink := MeshInstance3D.new()
	var tp_tor := TorusMesh.new()
	tp_tor.inner_radius = 6.22
	tp_tor.outer_radius = 6.32
	top_pink.mesh = tp_tor
	top_pink.material_override = pink_mat
	top_pink.position = Vector3(0.0, 4.64, 0.0)
	pav.add_child(top_pink)

	# Overhead Pavilion Sign facing west toward the main garden walkway
	var sign_lbl := Label3D.new()
	sign_lbl.text = "STARLIGHT GARDEN ARCADE\nWalk up & press [E] to play!"
	sign_lbl.font_size = 34
	sign_lbl.outline_size = 6
	sign_lbl.modulate = Color(0.98, 0.97, 1.0)
	sign_lbl.position = Vector3(-5.8, 5.4, 0.0)
	sign_lbl.rotation_degrees = Vector3(0.0, -90.0, 0.0)
	pav.add_child(sign_lbl)

	# Spawn all 5 interactive Arcade Cabinets in a welcoming semicircle facing the center!
	var cab_entries: Array = ARCADE_OVERLAY_UI_SCRIPT.DEFAULT_GAMES
	for ci in range(cab_entries.size()):
		var entry: Dictionary = cab_entries[ci]
		var ang_deg: float = -72.0 + float(ci) * 36.0
		var ang_rad: float = deg_to_rad(ang_deg)
		var cab: StaticBody3D = ARCADE_CABINET_SCRIPT.new()
		cab.name = "ArcadeCabinet_" + str(entry["id"])
		cab.position = Vector3(cos(ang_rad) * 4.2, 0.18, sin(ang_rad) * 4.2)
		pav.add_child(cab)
		cab.look_at(pav.global_position + Vector3(-1.2, 0.18, 0.0), Vector3.UP)
		cab.setup_cabinet(entry)
		_arcade_cabinets.append(cab)


func _spawn_solarpunk_tree(
	parent: Node3D,
	pos: Vector3,
	height: float,
	canopy_radius: float,
	trunk_mat: StandardMaterial3D,
	canopy_mat: StandardMaterial3D
) -> void:
	var tree := Node3D.new()
	tree.position = pos
	parent.add_child(tree)

	# Drop-in Blender override: `garden/tree_01.glb`, `tree_02.glb`, or `tree_03.glb`
	var variant_idx: int = (absi(int(round(pos.x + pos.z))) % 3) + 1
	var custom_tree: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("garden/tree_0%d" % variant_idx)
	if custom_tree == null:
		custom_tree = ASSET_LOADER_SCRIPT.try_instantiate_slot("garden/tree_01")
	if custom_tree != null:
		tree.add_child(custom_tree)
		return

	var trunk := MeshInstance3D.new()
	var t_cyl := CylinderMesh.new()
	t_cyl.top_radius = 0.28
	t_cyl.bottom_radius = 0.52
	t_cyl.height = height
	trunk.mesh = t_cyl
	trunk.material_override = trunk_mat
	trunk.position = Vector3(0.0, height * 0.5, 0.0)
	tree.add_child(trunk)

	# Layered leafy crown spheres for a warm, organic solarpunk silhouette
	var crown_main := MeshInstance3D.new()
	var sph := SphereMesh.new()
	sph.radius = canopy_radius
	sph.height = canopy_radius * 2.0
	sph.radial_segments = 12
	sph.rings = 8
	crown_main.mesh = sph
	crown_main.material_override = canopy_mat
	crown_main.position = Vector3(0.0, height + canopy_radius * 0.45, 0.0)
	crown_main.scale = Vector3(1.15, 0.78, 1.15)
	tree.add_child(crown_main)

	var crown_top := MeshInstance3D.new()
	var sph2 := SphereMesh.new()
	sph2.radius = canopy_radius * 0.68
	sph2.height = canopy_radius * 1.36
	sph2.radial_segments = 10
	sph2.rings = 6
	crown_top.mesh = sph2
	crown_top.material_override = canopy_mat
	crown_top.position = Vector3(canopy_radius * 0.35, height + canopy_radius * 0.95, -canopy_radius * 0.2)
	tree.add_child(crown_top)


# =============================================================================
# ZONE 3: Cosmic Nebula Starfield & MASSIVE Hexagonal Mind Tiles (50m – 140m+)
# =============================================================================

func _spawn_nebula_starfield() -> void:
	var star_root := Node3D.new()
	star_root.name = "NebulaStarfield"
	add_child(star_root)

	var rng := RandomNumberGenerator.new()
	rng.seed = 420811

	var palette: Array[Color] = [
		Color(0.98, 0.84, 0.48), # Warm lantern gold
		Color(0.35, 0.90, 0.74), # Solarpunk emerald
		Color(0.62, 0.48, 0.98), # Dream nebula violet
		Color(0.96, 0.52, 0.76), # Twilight rose
		Color(0.42, 0.84, 0.98), # Cyberpunk cyan
	]

	var mote_mesh := SphereMesh.new()
	mote_mesh.radius = 0.24
	mote_mesh.height = 0.48
	mote_mesh.radial_segments = 8
	mote_mesh.rings = 4

	for i in range(180):
		var angle: float = rng.randf_range(0.0, TAU)
		var radius: float = rng.randf_range(280.0, 620.0)
		var height: float = rng.randf_range(-55.0, 145.0)
		var col: Color = palette[i % palette.size()]

		var inst := MeshInstance3D.new()
		inst.mesh = mote_mesh
		var s: float = rng.randf_range(0.7, 3.0)
		inst.scale = Vector3(s, s, s)
		inst.position = Vector3(cos(angle) * radius, height, sin(angle) * radius)

		var mat := StandardMaterial3D.new()
		mat.albedo_color = col
		mat.emission_enabled = true
		mat.emission = col
		mat.emission_energy_multiplier = rng.randf_range(1.4, 3.4)
		inst.material_override = mat
		star_root.add_child(inst)

		_nebula_motes.append({
			"node": inst,
			"base_y": height,
			"phase": rng.randf_range(0.0, TAU),
		})


func _spawn_udc_wings_and_giant_hex_tiles() -> void:
	_wings_root = Node3D.new()
	_wings_root.name = "UdcWingsAndHexes"
	add_child(_wings_root)

	_cartography_hex_root = Node3D.new()
	_cartography_hex_root.name = "CartographyHexRoot"
	_wings_root.add_child(_cartography_hex_root)

	# Always spawn the 9 glowing UDC Wing Archways right on the 3-Hex Garden border
	for wing in UDC_WINGS:
		var angle_rad: float = deg_to_rad(float(wing["deg"]))
		var dir := Vector3(sin(angle_rad), 0.0, -cos(angle_rad))
		var r1 := Vector2i(int(wing["q"]), int(wing["r"]))
		var is_cove: bool = bool(wing["cove"])
		var border_dist: float = (HEX_RADIUS - 2.0) if is_cove else (hex_to_world(r1.x, r1.y).length() * (2.0 / 3.0) - 2.0)
		var arch_pos: Vector3 = dir * border_dist

		var waypost: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
		waypost.name = "UdcWing_%s" % wing["code"]
		waypost.position = arch_pos
		_wings_root.add_child(waypost)
		waypost.look_at(Vector3(0.0, 0.0, 0.0), Vector3.UP)
		waypost.setup_archway(wing["code"], wing["title"], float(wing["deg"]), wing["color"])

	# Offline Wing-8 starter preview matching Desktop 2D map until Anamnesis Desktop connects!
	var offline_preview: Array = [
		{"id": "offline:pron", "title": "Pronunciation & Alphabet", "udcCode": "811.112.2", "level": "A1", "hexQ": -1, "hexR": 0, "hexRing": 1, "lessonsAway": 0, "materialization": 1.0, "sourceCourses": ["Starter Preview"], "relatedConcepts": ["Alphabet & Sounds"], "whyOrderedHere": "Ring 1 foundation — solid & walkable"},
		{"id": "offline:nouns", "title": "Nouns & Gender 1", "udcCode": "811.112.2", "level": "A1", "hexQ": -2, "hexR": 0, "hexRing": 2, "lessonsAway": 1, "materialization": 0.75, "sourceCourses": ["Starter Preview"], "relatedConcepts": ["Noun Gender"], "whyOrderedHere": "1 lesson away — descending from the nebula"},
		{"id": "offline:cases1", "title": "Cases 1", "udcCode": "811.112.2", "level": "A1", "hexQ": -1, "hexR": -1, "hexRing": 2, "lessonsAway": 2, "materialization": 0.45, "sourceCourses": ["Starter Preview"], "relatedConcepts": ["Case Structure", "Nominative Case", "Accusative Case"], "whyOrderedHere": "2 lessons away — faint silhouette"},
	]
	_rebuild_hexes_from_cartography(offline_preview)


## Rebuild the 3D hexagonal world 1:1 from Desktop's canonical `(hexQ, hexR)` & `materialization` map!
func _rebuild_hexes_from_cartography(nodes: Array) -> void:
	if _cartography_hex_root == null or not is_instance_valid(_cartography_hex_root):
		return
	for child in _cartography_hex_root.get_children():
		child.queue_free()
	_frontier_tiles.clear()

	var claimed_districts: Dictionary = {}
	for g in GARDEN_HEXES:
		claimed_districts[_hex_key(g)] = "starlight_meadow"

	var wings_with_hexes: Dictionary = {}
	for n_var in nodes:
		var n: Dictionary = n_var
		var mat_val: float = float(n.get("materialization", 1.0))
		var away: int = int(n.get("lessonsAway", 0))
		if mat_val <= 0.0 and away > 3:
			continue # Unrevealed deep horizon — pure starry nebula (zero fog!)

		var q: int = int(n.get("hexQ", -1))
		var r: int = int(n.get("hexR", 0))
		var ring_idx: int = maxi(1, int(n.get("hexRing", 1)))
		var udc: String = str(n.get("udcCode", "8"))
		var wing_code: String = udc.substr(0, 1) if udc.length() > 0 else "8"
		wings_with_hexes[wing_code] = true
		var wing_info: Dictionary = _wing_dict_for_udc(wing_code)
		var accent: Color = wing_info["color"]
		var wpos: Vector3 = hex_to_world(q, r)
		var out_dir: Vector3 = wpos.normalized() if wpos.length_squared() > 0.1 else Vector3(0.0, 0.0, -1.0)
		var is_solid: bool = (away == 0 or mat_val >= 0.99)
		var base_alpha: float = 1.0 if is_solid else clampf(mat_val, 0.16, 0.85)
		var hover_y: float = 0.0 if is_solid else (1.0 - mat_val) * 6.5

		_spawn_giant_hex_tile(_cartography_hex_root, Vector2i(q, r), accent, ring_idx, is_solid, wing_code, out_dir, claimed_districts, base_alpha, hover_y)
		_spawn_concept_territory_marker(_cartography_hex_root, n, wpos, hover_y, accent, is_solid, away)

	# For any wing with 0 materialized concepts yet, leave 1 subtle Ring-1 beckoning frontier hex
	for wing in UDC_WINGS:
		var wc: String = str(wing["code"])
		if wings_with_hexes.has(wc):
			continue
		var r1 := Vector2i(int(wing["q"]), int(wing["r"]))
		var angle_rad: float = deg_to_rad(float(wing["deg"]))
		var dir := Vector3(sin(angle_rad), 0.0, -cos(angle_rad))
		_spawn_giant_hex_tile(_cartography_hex_root, r1, wing["color"], 1, false, wc, dir, claimed_districts, 0.16, 4.2)


func _spawn_concept_territory_marker(
	parent: Node3D,
	node_data: Dictionary,
	hex_pos: Vector3,
	hover_y: float,
	accent: Color,
	is_solid: bool,
	lessons_away: int
) -> void:
	var title: String = str(node_data.get("title", "Concept"))
	var level: String = str(node_data.get("level", ""))
	var courses_raw: Variant = node_data.get("sourceCourses", [])
	var c_count: int = (courses_raw as Array).size() if courses_raw is Array else 0

	var marker: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
	marker.name = "ConceptHex_" + str(node_data.get("id", title)).replace(":", "_")
	var ground_y: float = (HEX_TERRAIN_BUILDER.sample_world_height(hex_pos.x, hex_pos.z) if is_solid else hex_pos.y + hover_y)
	marker.position = Vector3(hex_pos.x, ground_y, hex_pos.z)
	parent.add_child(marker)
	marker.set("udc_code", "CONCEPT_HEX")
	marker.set("wing_title", title)
	marker.set("compass_deg", 0.0)
	marker.set_meta("concept_data", node_data)

	var plinth := MeshInstance3D.new()
	var p_cyl := CylinderMesh.new()
	p_cyl.top_radius = 1.25
	p_cyl.bottom_radius = 1.55
	p_cyl.height = 1.15
	p_cyl.radial_segments = 6
	plinth.mesh = p_cyl
	var p_mat := StandardMaterial3D.new()
	p_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA if not is_solid else BaseMaterial3D.TRANSPARENCY_DISABLED
	p_mat.albedo_color = Color(accent.r, accent.g, accent.b, 0.92 if is_solid else 0.45)
	p_mat.emission_enabled = true
	p_mat.emission = accent
	p_mat.emission_energy_multiplier = 0.7 if is_solid else 0.4
	plinth.material_override = p_mat
	plinth.position = Vector3(0.0, 0.55, 0.0)
	marker.add_child(plinth)

	var lbl := Label3D.new()
	var sub_line: String = (
		("%d Courses · Solidified" % c_count if c_count >= 2 else "Solidified · [E] Inspect")
		if is_solid
		else ("Materializing · %d %s away" % [lessons_away, "lesson" if lessons_away == 1 else "lessons"])
	)
	var head_line: String = title.to_upper() if level.is_empty() else ("%s · %s" % [title.to_upper(), level])
	lbl.text = "%s\n%s" % [head_line, sub_line]
	lbl.font_size = 44 if is_solid else 36
	lbl.outline_size = 8
	lbl.billboard = BaseMaterial3D.BILLBOARD_FIXED_Y
	lbl.modulate = Color(0.98, 0.97, 1.0, 1.0 if is_solid else 0.72)
	lbl.position = Vector3(0.0, 3.8, 0.0)
	marker.add_child(lbl)

	if is_solid:
		var col := CollisionShape3D.new()
		var shape := CylinderShape3D.new()
		shape.radius = 1.65
		shape.height = 3.2
		col.shape = shape
		col.position = Vector3(0.0, 1.6, 0.0)
		marker.add_child(col)


func _nearest_wing_for_world_pos(world_pos: Vector3) -> Dictionary:
	var best_wing: Dictionary = UDC_WINGS[0]
	var best_d: float = INF
	for w in UDC_WINGS:
		var wc: Vector3 = hex_to_world(int(w["q"]), int(w["r"]))
		var d: float = world_pos.distance_squared_to(wc)
		if d < best_d:
			best_d = d
			best_wing = w
	return best_wing


func _spawn_giant_hex_tile(
	parent: Node3D,
	coord: Vector2i,
	accent: Color,
	ring_idx: int,
	is_solid: bool,
	wing_code: String,
	out_dir: Vector3,
	claimed_districts: Dictionary,
	custom_alpha: float = -1.0,
	hover_y_offset: float = 0.0
) -> void:
	var pos: Vector3 = hex_to_world(coord.x, coord.y)
	var hex_body := StaticBody3D.new()
	hex_body.name = "HexTile_%s_%d_%d" % [wing_code, coord.x, coord.y]
	hex_body.position = Vector3(pos.x, pos.y + hover_y_offset, pos.z)
	parent.add_child(hex_body)

	# Select a cohesive Loci district respecting both local terrain elevation & neighbor transition grammar!
	var center_h: float = HEX_TERRAIN_BUILDER.sample_world_height(pos.x, pos.z)
	var district: Dictionary = HEX_TERRAIN_BUILDER.pick_district_for_hex(
		coord,
		wing_code,
		ring_idx,
		center_h,
		claimed_districts
	)
	claimed_districts[_hex_key(coord)] = str(district["id"])

	# True pointy-top 124m-wide Mega-Hexagon (`rotation.y = 0`)
	# Locking 100% FLUSH against the 3-Hex Garden and every single neighbor hex with ZERO gaps!
	# Drop-in Blender override: drop `tiles/wing_<code_0_9>_hex.glb` or `tiles/hex_tile.glb`!
	var custom_hex: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("tiles/wing_%s_hex" % wing_code)
	if custom_hex == null:
		custom_hex = ASSET_LOADER_SCRIPT.try_instantiate_slot("tiles/hex_tile")
	if custom_hex != null:
		hex_body.add_child(custom_hex)
		return

	var base_alpha: float = custom_alpha if custom_alpha >= 0.0 else (1.0 if is_solid else (0.56 if ring_idx == 2 else 0.28))
	var path_seed: int = absi(coord.x * 131 + coord.y * 977 + wing_code.unicode_at(0))
	var path_pts: Array[Vector3] = HEX_TERRAIN_BUILDER.compute_winding_path_points(pos, out_dir, path_seed)
	var built: Dictionary = HEX_TERRAIN_BUILDER.build_sculpted_hex_mesh(
		pos,
		accent,
		district,
		path_pts,
		1.0
	)

	var mesh_inst := MeshInstance3D.new()
	mesh_inst.mesh = built["full_mesh"] if is_solid else built["top_mesh"]

	var mat := StandardMaterial3D.new()
	mat.vertex_color_use_as_albedo = true
	if not is_solid:
		mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
		mat.albedo_color = Color(1.0, 1.0, 1.0, base_alpha)
		mat.emission_enabled = true
		mat.emission = accent
		mat.emission_energy_multiplier = 0.22
	mat.roughness = 0.92
	mesh_inst.material_override = mat
	hex_body.add_child(mesh_inst)

	if is_solid:
		# Exact smooth trimesh collider so walking hills, valleys & winding trails feels natural!
		var col := CollisionShape3D.new()
		col.shape = built["top_mesh"].create_trimesh_shape()
		hex_body.add_child(col)

		# Populate winding pavers, alternating lanterns, district landmark, trees & glowing flora!
		HEX_TERRAIN_BUILDER.populate_hex_biome_props(
			hex_body,
			pos,
			coord,
			accent,
			district,
			path_pts,
			wing_code
		)
	else:
		_frontier_tiles.append({
			"node": hex_body,
			"material": mat,
			"rim_material": null,
			"base_y": pos.y + hover_y_offset,
			"base_alpha": base_alpha,
			"phase": float(coord.x) * 1.1 + float(coord.y) * 1.7,
		})


func _spawn_social_portals() -> void:
	var portals_root := Node3D.new()
	portals_root.name = "SocialPortals"
	add_child(portals_root)

	# Positioned gracefully inside the grand enclosed Library rotunda near the central astrolabe
	var commons_gate: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
	commons_gate.name = "SharedCommonsGate"
	commons_gate.position = Vector3(-9.5, 0.0, -4.5)
	portals_root.add_child(commons_gate)
	commons_gate.look_at(Vector3(0.0, 0.0, 11.5), Vector3.UP)
	commons_gate.setup_archway(
		"COMMONS",
		"Shared Plaza & Resource Discovery",
		0.0,
		Color(0.26, 0.92, 0.72)
	)

	var friends_gate: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
	friends_gate.name = "FriendsLibrariesGate"
	friends_gate.position = Vector3(9.5, 0.0, -4.5)
	portals_root.add_child(friends_gate)
	friends_gate.look_at(Vector3(0.0, 0.0, 11.5), Vector3.UP)
	friends_gate.setup_archway(
		"FRIENDS",
		"Visit Friends' Libraries (P2P / Freenet)",
		0.0,
		Color(0.98, 0.72, 0.34)
	)


## Spawn glowing Holographic Course Screens inside the 3-story Library rotunda!
func _spawn_library_course_screens(courses: Array) -> void:
	for child in _course_screens_root.get_children():
		child.queue_free()

	var list: Array = courses.duplicate()
	if list.is_empty():
		# Friendly offline preview screens until Anamnesis Desktop connects
		list = [
			{
				"id": "demo-german",
				"title": "Start Anamnesis Desktop for Live Courses",
				"udcCode": "811.112.2",
				"udcLabel": "German Language",
				"modulesCount": 8,
				"lessonsCount": 42,
				"completedLessons": 12,
				"isDemo": true,
			},
			{
				"id": "demo-cs",
				"title": "Open UDC Discovery Terminal",
				"udcCode": "004.4",
				"udcLabel": "Software & Programming",
				"modulesCount": 4,
				"lessonsCount": 18,
				"completedLessons": 6,
				"isDemo": true,
			},
		]

	# Arrange up to 8 Course Terminal Screens in a cozy viewing arc around the Central Info Desk!
	var count: int = mini(list.size(), 8)
	var arc_radius: float = 12.2
	for i in range(count):
		var c: Dictionary = list[i]
		var udc: String = str(c.get("udcCode", "8"))
		var accent: Color = _color_for_udc(udc)
		# Fan screens neatly across the northern/western arc facing the center desk
		var spread: float = deg_to_rad(-110.0 + float(i) * (220.0 / float(maxi(1, count))))
		var pos := Vector3(sin(spread) * arc_radius, 0.0, -cos(spread) * arc_radius)

		var screen: StaticBody3D = COURSE_SCREEN_SCRIPT.new()
		screen.name = "CourseScreen_%d" % i
		screen.position = pos
		_course_screens_root.add_child(screen)
		screen.look_at(Vector3(0.0, 0.0, 0.0), Vector3.UP)
		screen.setup_screen(c, accent)


## Spawn interactive 3D Flashcard & Quiz Totems out on the Giant Hexagonal Mind Tiles!
func _spawn_hex_flashcard_totems(cards: Array) -> void:
	for child in _totems_root.get_children():
		child.queue_free()

	var list: Array = cards.duplicate()
	if list.is_empty():
		# Offline sample totems on Wing 8's giant Hex Tile 1 so you can test the 3D FSRS loop immediately!
		list = [
			{
				"cardKey": "demo/de/01",
				"courseId": "demo-german",
				"courseTitle": "Preview Flashcard (Start Desktop App for Your Real Cards)",
				"udcCode": "811.112.2",
				"sourceType": "quiz",
				"question": "Which article always goes with German nouns ending in -chen (like Brötchen)?",
				"answer": "das (neuter)",
				"feedback": "Diminutives ending in -chen or -lein are always neuter (das)!",
				"isDue": true,
				"isDemo": true,
			},
			{
				"cardKey": "demo/de/02",
				"courseId": "demo-german",
				"courseTitle": "Preview Flashcard",
				"udcCode": "811.112.2",
				"sourceType": "quiz",
				"question": "In a German yes/no question, where does the conjugated verb go?",
				"answer": "Position 1 (the very beginning of the sentence)",
				"feedback": "Declarative statements put the verb in position 2; yes/no questions move it to position 1.",
				"isDue": true,
				"isDemo": true,
			},
			{
				"cardKey": "demo/de/03",
				"courseId": "demo-german",
				"courseTitle": "Preview Flashcard",
				"udcCode": "811.112.2",
				"sourceType": "deck",
				"question": "What does 'und / aber / oder' mean in German?",
				"answer": "and / but / or",
				"feedback": "These three coordinating conjunctions keep normal word order (position 0).",
				"isDue": true,
				"isDemo": true,
			},
		]

	# Group cards by their top-level UDC Wing (`0`..`9`) and place up to 6 totems
	# per wing onto Giant Hex Tile 1 (`61m`) and Giant Hex Tile 2 (`80.5m`)!
	var per_wing_counts: Dictionary = {}
	for i in range(mini(list.size(), 24)):
		var card: Dictionary = list[i]
		var udc: String = str(card.get("udcCode", "8"))
		var wing_digit: String = udc.substr(0, 1) if udc.length() > 0 else "8"
		var wing_idx: int = int(per_wing_counts.get(wing_digit, 0))
		if wing_idx >= 6:
			continue
		per_wing_counts[wing_digit] = wing_idx + 1

		var wing_deg: float = _heading_for_udc(wing_digit)
		var accent: Color = _color_for_udc(wing_digit)
		var angle_rad: float = deg_to_rad(wing_deg)
		var dir := Vector3(sin(angle_rad), 0.0, -cos(angle_rad))
		var side := Vector3(dir.z, 0.0, -dir.x)

		# First 3 totems go onto Giant 124m Ring-1 Mega-Hex; next 3 go onto Ring-2 Mega-Hex!
		var wing_info: Dictionary = _wing_dict_for_udc(wing_digit)
		var hex_center: Vector3 = (
			hex_to_world(int(wing_info["q"]), int(wing_info["r"]))
			if wing_idx < 3
			else hex_to_world(int(wing_info["q2"]), int(wing_info["r2"]))
		)
		var slot: int = wing_idx % 3
		var local_offsets: Array[Vector3] = [
			side * -14.0 + dir * -7.0,
			side * 14.0 + dir * -7.0,
			dir * 13.0,
		]
		var totem_pos: Vector3 = hex_center + local_offsets[slot]
		totem_pos.y = HEX_TERRAIN_BUILDER.sample_world_height(totem_pos.x, totem_pos.z)

		var totem: StaticBody3D = FLASHCARD_TOTEM_SCRIPT.new()
		totem.name = "Totem_%s_%d" % [wing_digit, wing_idx]
		totem.position = totem_pos
		_totems_root.add_child(totem)
		totem.setup_totem(card, accent, float(i) * 1.1)


func _wing_dict_for_udc(code: String) -> Dictionary:
	var first: String = code.substr(0, 1) if code.length() > 0 else "8"
	for w in UDC_WINGS:
		if str(w["code"]) == first:
			return w
	return UDC_WINGS[7]


func _heading_for_udc(code: String) -> float:
	return float(_wing_dict_for_udc(code)["deg"])


func _color_for_udc(code: String) -> Color:
	var first: String = code.substr(0, 1) if code.length() > 0 else "8"
	for w in UDC_WINGS:
		if str(w["code"]) == first:
			return w["color"]
	return Color(0.49, 0.43, 0.96)


func _open_flashcard_totem(totem: Node) -> void:
	_active_totem = totem
	_active_card_revealed = false
	var card: Dictionary = totem.get("card_data")
	var course_title: String = str(card.get("courseTitle", "Flashcard"))
	var udc: String = str(card.get("udcCode", "8"))
	inspect_title.text = "Hex Flashcard · UDC %s (%s)" % [udc, course_title]
	inspect_body.text = (
		"QUESTION:\n%s\n\n"
		+ "[Press SPACE or E to Reveal Answer · Q to Close]"
	) % str(card.get("question", ""))
	inspect_panel.visible = true


func _reveal_active_flashcard() -> void:
	if _active_totem == null:
		return
	_active_card_revealed = true
	var card: Dictionary = _active_totem.get("card_data")
	var feedback: String = str(card.get("feedback", "")).strip_edges()
	var note_line: String = ("\nNote: " + feedback) if feedback != "" else ""
	inspect_body.text = (
		"QUESTION:\n%s\n\n"
		+ "ANSWER:\n%s%s\n\n"
		+ "Rate your recall (logs to Anamnesis FSRS + Streak!):\n"
		+ "[1] Again   [2] Hard   [3] Good   [4] Easy   [Q] Close"
	) % [str(card.get("question", "")), str(card.get("answer", "")), note_line]


func _rate_active_flashcard(rating: int) -> void:
	if _active_totem == null:
		return
	var card: Dictionary = _active_totem.get("card_data")
	var passed: bool = rating >= 2
	if _active_totem.has_method("mark_reviewed"):
		_active_totem.mark_reviewed(passed)

	if not bool(card.get("isDemo", false)) and Anamnesis.is_connected_to_bridge:
		Anamnesis.record_fsrs_review(
			str(card.get("cardKey", "totem")),
			"udc:" + str(card.get("udcCode", "8")),
			rating,
			str(card.get("courseId", "loci-world")),
			str(card.get("question", "")).substr(0, 48),
			"spatial"
		)
		Anamnesis.fetch_summary()

	var labels: Array[String] = ["", "Again", "Hard", "Good", "Easy"]
	inspect_body.text = (
		"✓ Rated '%s' — %s!\n\n"
		+ "Walk to the next glowing Hex Totem to continue studying."
	) % [
		labels[clampi(rating, 1, 4)],
		"Synced live to your Anamnesis FSRS & streak" if not bool(card.get("isDemo", false)) else "Preview complete (start Desktop App to sync live)",
	]
	_active_totem = null
	_active_card_revealed = false


func _close_active_flashcard() -> void:
	_active_totem = null
	_active_card_revealed = false
	inspect_panel.visible = false


func _spawn_digital_echoes(friends: Array) -> void:
	for child in _echo_container.get_children():
		child.queue_free()
	_echo_nodes.clear()

	var source_list: Array = friends.duplicate()
	# Preview echoes on Wing 8's massive Hex Tile 1 & Hex Tile 2 until you pair friends!
	if source_list.is_empty():
		source_list = [
			{
				"peerId": "",
				"displayName": "Nearby Echo (Preview)",
				"udcWing": "8",
				"currentStreak": 5,
				"completedLessonsCount": _completed_lessons_total + 1,
				"statusText": "Close to your progress — appears vivid & warm",
				"isDemo": true,
			},
			{
				"peerId": "",
				"displayName": "Distant Echo (Preview)",
				"udcWing": "8",
				"currentStreak": 42,
				"completedLessonsCount": _completed_lessons_total + 26,
				"statusText": "Further ahead on this branch — appears starry & translucent",
				"isDemo": true,
			},
		]

	for i in range(source_list.size()):
		var f: Dictionary = source_list[i]
		var wing_code: String = str(f.get("udcWing", "8"))
		var wing_info: Dictionary = _wing_dict_for_udc(wing_code)
		var angle_rad: float = deg_to_rad(float(wing_info["deg"]))
		var dir := Vector3(sin(angle_rad), 0.0, -cos(angle_rad))
		var side := Vector3(dir.z, 0.0, -dir.x)
		# Place echoes right onto the massive 124m walkable Ring-1 & Ring-2 Mega-Hexes!
		var hex_center: Vector3 = (
			hex_to_world(int(wing_info["q"]), int(wing_info["r"]))
			if (i % 2 == 0)
			else hex_to_world(int(wing_info["q2"]), int(wing_info["r2"]))
		)
		var lateral: float = -10.0 if (i % 2 == 0) else 10.0
		var echo_pos: Vector3 = hex_center + side * lateral
		echo_pos.y = HEX_TERRAIN_BUILDER.sample_world_height(echo_pos.x, echo_pos.z)

		var echo: StaticBody3D = DIGITAL_ECHO_SCRIPT.new()
		echo.name = "Echo_%d" % i
		echo.position = echo_pos
		_echo_container.add_child(echo)
		echo.look_at(Vector3(0.0, echo_pos.y, 0.0), Vector3.UP)
		echo.setup_echo(f, _completed_lessons_total, float(i) * 1.7)
		_echo_nodes.append(echo)


# =============================================================================
# Live Anamnesis Desktop Bridge Callbacks
# =============================================================================

func _on_anamnesis_connected(app_version: String, archive_root: String) -> void:
	status_label.text = "Your Library of Loci  ·  Connected to Anamnesis Desktop v%s" % app_version
	if _wardrobe_ui and _wardrobe_ui.has_method("set_archive_root"):
		_wardrobe_ui.set_archive_root(archive_root)
	var saved_cfg: Dictionary = AVATAR_RIG_SCRIPT.load_avatar_recipe(archive_root)
	_apply_avatar_config_everywhere(saved_cfg)
	Anamnesis.fetch_summary()
	Anamnesis.fetch_loci_world()
	Anamnesis.fetch_friends()
	Anamnesis.fetch_study_data()
	Anamnesis.fetch_arcade_data()
	Anamnesis.fetch_cartography()
	Anamnesis.fetch_social_posts(_active_tablet_channel)
	Anamnesis.fetch_dialogue_scenarios()


func _on_cartography_loaded(cartography: Dictionary) -> void:
	var nodes_raw: Variant = cartography.get("nodes", [])
	if nodes_raw is Array and not (nodes_raw as Array).is_empty():
		_rebuild_hexes_from_cartography(nodes_raw as Array)


func _on_arcade_loaded(catalog: Dictionary, cards: Array) -> void:
	if _arcade_ui and _arcade_ui.has_method("update_arcade_data"):
		_arcade_ui.update_arcade_data(catalog, cards)
	var games_raw: Variant = catalog.get("games", [])
	if games_raw is Array:
		for g_var in (games_raw as Array):
			var g: Dictionary = g_var
			var gid: String = str(g.get("id", ""))
			for cab in _arcade_cabinets:
				if str(cab.get("game_id")) == gid and cab.has_method("update_unlock_state"):
					cab.update_unlock_state(g)


func _on_study_data_loaded(courses: Array, cards: Array) -> void:
	if not courses.is_empty():
		_spawn_library_course_screens(courses)
		if _holo_tablet_ui and _holo_tablet_ui.has_method("update_courses"):
			_holo_tablet_ui.update_courses(courses)
	if not cards.is_empty():
		_spawn_hex_flashcard_totems(cards)


func _on_summary_loaded(summary: Dictionary, due_cards_count: int) -> void:
	var streak_days: int = int(summary.get("currentStreak", 0))
	_completed_lessons_total = int(summary.get("completedLessonsCount", 0))
	stats_label.text = "Streak: %d days  ·  %d lessons materialized  ·  %d FSRS cards due" % [
		streak_days,
		_completed_lessons_total,
		due_cards_count,
	]

	var mastery_boost: float = minf(0.45, float(_completed_lessons_total) * 0.015)
	for tile_info in _frontier_tiles:
		tile_info["base_alpha"] = clampf(float(tile_info["base_alpha"]) + mastery_boost, 0.14, 0.92)
	for echo in _echo_nodes:
		if is_instance_valid(echo) and echo.has_method("update_resonance"):
			echo.update_resonance(_completed_lessons_total)


func _on_friends_loaded(friends: Array) -> void:
	if _holo_tablet_ui and _holo_tablet_ui.has_method("update_friends"):
		_holo_tablet_ui.update_friends(friends)
	if not friends.is_empty():
		_spawn_digital_echoes(friends)


func _on_cheer_sent(_to_peer_id: String) -> void:
	inspect_body.text += "\n\n🔥 Cheer sent over Anamnesis!"
	if _holo_tablet_ui and _holo_tablet_ui.has_method("set_status_message"):
		_holo_tablet_ui.set_status_message("🔥 Cheer sent over Anamnesis!")


func _on_social_posts_loaded(identity: Dictionary, did_key: String, channels: Array, posts: Array) -> void:
	if _holo_tablet_ui and _holo_tablet_ui.has_method("update_social_feed"):
		_holo_tablet_ui.update_social_feed(identity, did_key, channels, posts)


func _on_social_post_created(_post: Dictionary) -> void:
	if _holo_tablet_ui and _holo_tablet_ui.has_method("set_status_message"):
		_holo_tablet_ui.set_status_message("✓ Published to %s (live in 2D Desktop too!)" % _active_tablet_channel)
	Anamnesis.fetch_social_posts(_active_tablet_channel)


func _on_loci_loaded(world: Dictionary) -> void:
	_loci_locations = world.get("locations", [])
	_loci_characters = world.get("characters", [])
	var loc_count: int = _loci_locations.size()
	var char_count: int = _loci_characters.size()
	if loc_count > 0 or char_count > 0:
		stats_label.text += "  ·  Vault: %d locations, %d characters" % [loc_count, char_count]


func _on_dialogue_scenarios_loaded(scenarios: Array, llm_enabled: bool) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("set_scenarios"):
		_npc_dialogue_ui.set_scenarios(scenarios, llm_enabled)
	_spawn_npc_companions(scenarios)


func _on_dialogue_turn_completed(turn: Dictionary, tts_audio_base64: String, visemes: Array = []) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("handle_turn_response"):
		_npc_dialogue_ui.handle_turn_response(turn, tts_audio_base64, visemes)


func _on_dialogue_debrief_loaded(debrief: Dictionary) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("handle_debrief_response"):
		_npc_dialogue_ui.handle_debrief_response(debrief)


func _on_speech_tts_ready(audio_base64: String, engine: String, visemes: Array = []) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("handle_tts_ready"):
		_npc_dialogue_ui.handle_tts_ready(audio_base64, engine, visemes)


func _on_speech_stt_ready(transcript: String, engine: String) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("handle_stt_ready"):
		_npc_dialogue_ui.handle_stt_ready(transcript, engine)


func _on_mic_status_updated(status: Dictionary) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("handle_mic_status"):
		_npc_dialogue_ui.handle_mic_status(status)


func _on_mic_utterance_transcribed(result: Dictionary) -> void:
	if _npc_dialogue_ui and _npc_dialogue_ui.has_method("handle_mic_transcribed"):
		_npc_dialogue_ui.handle_mic_transcribed(result)


func _on_npc_viseme_changed(character_id: String, viseme: String, weight: float) -> void:
	var target: Node = _npc_nodes_by_id.get(character_id, null)
	if target != null and is_instance_valid(target) and target.has_method("apply_viseme"):
		target.apply_viseme(viseme, weight)


func _on_npc_listening_changed(character_id: String, active: bool) -> void:
	var target: Node = _npc_nodes_by_id.get(character_id, null)
	if target != null and is_instance_valid(target) and target.has_method("set_listening"):
		target.set_listening(active)


func _on_npc_addressee_resolved(character_id: String) -> void:
	var target: Node = _npc_nodes_by_id.get(character_id, null)
	if target != null and is_instance_valid(target) and target.has_method("get_wing_summary"):
		_pinned_speaker_id = character_id
		_npc_dialogue_ui.focus_speaker(target.get_wing_summary(), false)


func _on_npc_text_focus_changed(focused: bool) -> void:
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(focused)


func _update_walkup_speaker_focus() -> void:
	if _npc_dialogue_ui == null:
		return
	if (_arcade_ui and _arcade_ui.visible) or (_wardrobe_ui and _wardrobe_ui.visible) or (_holo_tablet_ui and _holo_tablet_ui.visible):
		return
	var cam: Camera3D = get_viewport().get_camera_3d()
	var p_pos: Vector3 = player.global_position
	var cam_fwd: Vector3 = -cam.global_transform.basis.z if cam != null else Vector3.FORWARD
	var max_dist: float = 6.2
	var best_node: Node = null
	var best_score: float = -999.0
	var nearby_list: Array = []
	var pinned_still_near: bool = false

	for cid_key in _npc_nodes_by_id.keys():
		var node: Node3D = _npc_nodes_by_id[cid_key]
		if node == null or not is_instance_valid(node):
			continue
		var d: float = p_pos.distance_to(node.global_position)
		if d > max_dist:
			continue
		var info: Dictionary = node.get_wing_summary()
		nearby_list.append({
			"id": str(info.get("character_id", cid_key)),
			"name": str(info.get("character_name", cid_key)),
		})
		if str(cid_key) == _pinned_speaker_id:
			pinned_still_near = true
		var to_npc: Vector3 = (node.global_position + Vector3(0.0, 1.2, 0.0) - (cam.global_position if cam != null else p_pos)).normalized()
		var gaze_dot: float = maxf(0.0, cam_fwd.dot(to_npc))
		var score: float = (max_dist - d) * 0.45 + gaze_dot * 1.15
		if score > best_score:
			best_score = score
			best_node = node

	_npc_dialogue_ui.set_nearby_speakers(nearby_list)

	if not pinned_still_near:
		_pinned_speaker_id = ""
	if best_node == null:
		if _npc_dialogue_ui.visible:
			_npc_dialogue_ui.dismiss_hud()
		return
	var chosen_node: Node = best_node
	if not _pinned_speaker_id.is_empty():
		var pinned_node: Node = _npc_nodes_by_id.get(_pinned_speaker_id, null)
		if pinned_node != null and is_instance_valid(pinned_node):
			chosen_node = pinned_node
	if chosen_node.has_method("get_wing_summary"):
		_npc_dialogue_ui.focus_speaker(chosen_node.get_wing_summary(), false)


func _spawn_npc_companions(scenarios: Array) -> void:
	if _npc_root != null and is_instance_valid(_npc_root):
		_npc_root.queue_free()
	_npc_root = Node3D.new()
	_npc_root.name = "NpcCompanions"
	add_child(_npc_root)

	# Keep L-0C1 registered across scenario reloads
	_npc_nodes_by_id.clear()
	if _desk_bot != null and is_instance_valid(_desk_bot):
		_npc_nodes_by_id["loci_bot"] = _desk_bot

	var spots: Array = [
		Vector3(-9.5, 0.0, -7.5),
		Vector3(9.5, 0.0, -8.5),
		Vector3(-12.5, 0.0, 9.0),
		Vector3(12.0, 0.0, 8.5),
	]
	var colors: Array = [
		Color(0.09, 0.91, 0.89),
		Color(0.96, 0.35, 0.72),
		Color(0.55, 0.45, 0.96),
		Color(0.32, 0.88, 0.65),
	]
	var seen: Dictionary = {}
	var roster: Array = []
	for sc_var in scenarios:
		if not (sc_var is Dictionary):
			continue
		var sc: Dictionary = sc_var
		var cid: String = str(sc.get("characterId", "")).strip_edges()
		if cid.is_empty() or seen.has(cid.to_lower()):
			continue
		seen[cid.to_lower()] = true
		roster.append({
			"character_id": cid,
			"character_name": str(sc.get("characterName", cid.capitalize())),
			"role": str(sc.get("characterSummary", "Study Companion")),
			"voice_style": str(sc.get("voiceStyle", "fem")),
			"default_scenario_id": str(sc.get("id", "")),
		})
		if roster.size() >= 4:
			break

	if roster.is_empty():
		roster = [
			{
				"character_id": "marta",
				"character_name": "Marta",
				"role": "Language & Conversation Mentor",
				"voice_style": "fem",
				"default_scenario_id": "",
			},
			{
				"character_id": "kira",
				"character_name": "Kira",
				"role": "3D & Creative Workbench Mentor",
				"voice_style": "fem",
				"default_scenario_id": "",
			},
		]

	for i in range(roster.size()):
		var entry: Dictionary = roster[i]
		var npc: StaticBody3D = NPC_COMPANION_SCRIPT.new()
		var pos: Vector3 = spots[i % spots.size()]
		var accent: Color = colors[i % colors.size()]
		npc.configure(
			str(entry["character_id"]),
			str(entry["character_name"]),
			str(entry["role"]),
			str(entry["voice_style"]),
			str(entry["default_scenario_id"]),
			accent,
			float(i) * 1.1
		)
		npc.position = pos
		_npc_root.add_child(npc)
		npc.look_at(Vector3(0.0, pos.y, 0.0), Vector3.UP)
		npc.rotate_y(PI)
		_npc_nodes_by_id[str(entry["character_id"])] = npc


func _on_bridge_error(endpoint: String, message: String) -> void:
	if not Anamnesis.is_connected_to_bridge:
		status_label.text = "Your Library of Loci  ·  Offline Mode (start Anamnesis Desktop for live sync)"
	else:
		push_warning("[Anamnesis Bridge] %s -> %s" % [endpoint, message])
		if _holo_tablet_ui and _holo_tablet_ui.has_method("set_status_message"):
			_holo_tablet_ui.set_status_message("Sync note (%s): %s" % [endpoint, message])


# =============================================================================
# Waypost, Social Portal & Digital Echo Look/Inspect Handlers
# =============================================================================

func _on_waypost_focused(waypost: Node) -> void:
	if waypost == null:
		prompt_label.visible = false
		return
	var info: Dictionary = waypost.get_wing_summary()
	var kind: String = str(info.get("kind", ""))
	if kind == "course_screen":
		prompt_label.text = "[E / A] Open Course Screen: %s (UDC %s)" % [
			str(info.get("course_title", "Course")),
			str(info.get("udc_code", "0")),
		]
		prompt_label.visible = true
		return
	if kind == "flashcard_totem":
		var badge: String = "Review Again" if bool(info.get("reviewed", false)) else "Study Flashcard"
		prompt_label.text = "[E / A] %s on this Hex Tile" % badge
		prompt_label.visible = true
		return
	if kind == "arcade_cabinet":
		prompt_label.text = "[E / A] Play %s (%s)" % [str(info.get("title", "Arcade")), str(info.get("status_badge", "STARTER"))]
		prompt_label.visible = true
		return
	if kind == "npc_companion":
		prompt_label.text = "[E / A] Talk with %s — %s" % [str(info.get("character_name", "Companion")), str(info.get("role", "Study Companion"))]
		prompt_label.visible = true
		return
	if kind == "echo":
		var pct: int = int(round(float(info.get("resonance", 0.5)) * 100.0))
		var action_hint: String = "Inspect" if bool(info.get("is_demo", false)) else "Greet & Cheer"
		prompt_label.text = "[E / A] %s %s (Resonance %d%%)" % [action_hint, str(info.get("display_name", "Echo")), pct]
		prompt_label.visible = true
		return
	var code: String = str(info["udc_code"])
	if code == "CONCEPT_HEX":
		prompt_label.text = "[E / A] Inspect Concept Territory — %s" % str(info.get("wing_title", "Concept"))
		prompt_label.visible = true
		return
	if code == "DESK_LANG_SWITCH":
		prompt_label.text = "[E / A] Switch Desk Voice Language (Now: %s)" % _desk_lang_mode.to_upper()
		prompt_label.visible = true
		return
	if code == "AVATAR_MIRROR":
		prompt_label.text = "[E / A or C] Open Avatar Wardrobe, Accessory Sockets & Expression Lab"
	elif code == "INFO_DESK":
		prompt_label.text = "[E / A] Open Central Information & Discovery Desk (UDC Catalog)"
	elif code == "COMMONS":
		prompt_label.text = "[E / A] Enter The Shared Commons (Social & Resource Discovery)"
	elif code == "FRIENDS":
		prompt_label.text = "[E / A] Open Friends' Libraries Portal (iroh P2P / Freenet)"
	else:
		prompt_label.text = "[E / A] Inspect UDC Wing %s — %s" % [code, info["wing_title"]]
	prompt_label.visible = true


func _on_waypost_interacted(waypost: Node) -> void:
	if waypost == null:
		return
	var info: Dictionary = waypost.get_wing_summary()
	var kind: String = str(info.get("kind", ""))
	if kind == "course_screen":
		_active_totem = null
		var title: String = str(info.get("course_title", "Course"))
		var udc: String = str(info.get("udc_code", "0"))
		var done: int = int(info.get("completed_lessons", 0))
		var total: int = int(info.get("lessons_count", 0))
		var mods: int = int(info.get("modules_count", 0))
		inspect_title.text = "Library Course Screen · %s" % title
		inspect_body.text = (
			"Open UDC Call Number: UDC %s\n"
			+ "Progress: %d / %d lessons across %d modules\n\n"
			+ "Walk out Doorway %s through the Solarpunk Garden onto the Giant Hexagons "
			+ "to practice this course's glowing Flashcard & Quiz Totems!"
		) % [udc, done, total, mods, udc.substr(0, 1) if udc.length() > 0 else "8"]
		inspect_panel.visible = true
		return
	if kind == "flashcard_totem":
		var totem_node: Node = info.get("totem")
		if _active_totem == totem_node and not _active_card_revealed:
			_reveal_active_flashcard()
		else:
			_open_flashcard_totem(totem_node)
		return
	if kind == "arcade_cabinet":
		_open_arcade_ui(str(info.get("game_id", "")))
		return
	if kind == "npc_companion":
		_open_npc_dialogue(info)
		return
	_active_totem = null
	if kind == "echo":
		var echo_name: String = str(info.get("display_name", "Fellow Traveler"))
		var pct: int = int(round(float(info.get("resonance", 0.5)) * 100.0))
		var peer_id: String = str(info.get("peer_id", ""))
		inspect_title.text = "Digital Echo · %s (Resonance %d%%)" % [echo_name, pct]
		inspect_body.text = (
			"%s\nStreak: %d days  ·  %d lessons materialized\n"
			+ "Clarity reflects how close your journeys are on this UDC branch."
		) % [str(info.get("status_text", "")), int(info.get("streak_days", 0)), int(info.get("completed_lessons", 0))]
		if peer_id != "" and not bool(info.get("is_demo", false)):
			Anamnesis.send_cheer(peer_id)
		inspect_panel.visible = true
		return
	var code: String = str(info["udc_code"])

	if code == "DESK_LANG_SWITCH":
		_cycle_desk_language_switch()
		return
	if code == "CONCEPT_HEX":
		var cdata: Dictionary = waypost.get_meta("concept_data", {})
		var c_title: String = str(cdata.get("title", info.get("wing_title", "Concept")))
		var c_udc: String = str(cdata.get("udcCode", "8"))
		var c_lvl: String = str(cdata.get("level", ""))
		var c_away: int = int(cdata.get("lessonsAway", 0))
		var c_why: String = str(cdata.get("whyOrderedHere", ""))
		var lines: PackedStringArray = PackedStringArray()
		lines.append("UDC %s%s · Hex (%d, %d)" % [c_udc, (" · " + c_lvl if not c_lvl.is_empty() else ""), int(cdata.get("hexQ", 0)), int(cdata.get("hexR", 0))])
		if c_away == 0:
			lines.append("Status: Solidified & walkable in Loci")
		else:
			lines.append("Status: Materializing (%d %s away)" % [c_away, "lesson" if c_away == 1 else "lessons"])
		if not c_why.is_empty():
			lines.append(c_why)
		var l_raw: Variant = cdata.get("lessons", [])
		if l_raw is Array and not (l_raw as Array).is_empty():
			lines.append("")
			lines.append("Cross-course lessons:")
			for lv in (l_raw as Array):
				var ld: Dictionary = lv
				lines.append("• %s (%s)" % [str(ld.get("lessonTitle", "Lesson")), str(ld.get("courseTitle", "Course"))])
		inspect_title.text = "Concept Territory · %s" % c_title
		inspect_body.text = "\n".join(lines)
		inspect_panel.visible = true
		return

	if code == "AVATAR_MIRROR":
		_open_wardrobe()
		return

	if code == "INFO_DESK":
		inspect_title.text = "Central Information & Discovery Desk · Open UDC Hub"
		inspect_body.text = (
			"Welcome to the heart of your Library of the Mind!\n"
			+ "• Robotic gantries overhead retrieve archived courses & flashcards across all 3 stories\n"
			+ "• Climb either spiral staircase to explore the upper balconies\n"
			+ "• Step out any of the 9 UDC doorways into the Solarpunk Garden & Giant Hex Tiles!"
		)
		inspect_panel.visible = true
		return

	if code == "COMMONS":
		inspect_title.text = "The Shared Commons · Community Nexus"
		inspect_body.text = (
			"A shared social space outside your personal Library of the Mind.\n"
			+ "• Hang out & study together (WebRTC voice / VR co-op)\n"
			+ "• Discover community courses, decks & Loci hex-tile packs (Freenet)\n"
			+ "• Bring resources back to materialize new hex tiles in your own Loci!"
		)
		inspect_panel.visible = true
		return

	if code == "FRIENDS":
		inspect_title.text = "Friends' Libraries · Encrypted P2P Visits"
		inspect_body.text = (
			"Every learner's Library is uniquely shaped by the hex tiles they have materialized.\n"
			+ "Pair friends in Anamnesis Desktop (Friends & Sync) via Invite Codes to visit "
			+ "their Libraries over zero-config encrypted iroh P2P!"
		)
		inspect_panel.visible = true
		return

	inspect_title.text = "UDC Wing %s · %s (Heading %d°)" % [code, info["wing_title"], int(info["compass_deg"])]

	var matching_names: PackedStringArray = PackedStringArray()
	for loc in _loci_locations:
		var loc_udc: String = str(loc.get("udcCode", ""))
		if loc_udc.begins_with(code):
			matching_names.append("• %s (UDC %s)" % [str(loc.get("title", "Unnamed")), loc_udc])

	if matching_names.size() > 0:
		inspect_body.text = "Materialized landmarks from your world/loci vault:\n" + "\n".join(matching_names)
	else:
		inspect_body.text = (
			"Massive hexagonal frontier tiles are shimmering into existence along UDC Wing %s.\n"
			+ "Add a note in world/loci/locations/ with `udc_code: \"%s...\"` to anchor a landmark here!"
		) % [code, code]

	inspect_panel.visible = true


# =============================================================================
# Library Avatar Mirror Alcove & Live Wardrobe / Expression Test Lab
# =============================================================================

func _build_avatar_mirror_alcove() -> void:
	var alcove: StaticBody3D = UDC_WAYPOST_SCRIPT.new()
	alcove.name = "AvatarMirrorAlcove"
	alcove.position = Vector3(-7.6, 0.0, 8.2)
	add_child(alcove)
	alcove.look_at(Vector3(0.0, 0.0, 11.5), Vector3.UP)
	alcove.set("udc_code", "AVATAR_MIRROR")
	alcove.set("wing_title", "Avatar Mirror & Wardrobe")
	alcove.set("compass_deg", 0.0)

	var wood_mat := StandardMaterial3D.new()
	wood_mat.albedo_color = Color(0.32, 0.21, 0.15)
	wood_mat.roughness = 0.72

	var brass_mat := StandardMaterial3D.new()
	brass_mat.albedo_color = Color(0.80, 0.65, 0.34)
	brass_mat.metallic = 0.75
	brass_mat.roughness = 0.26

	var glass_mat := StandardMaterial3D.new()
	glass_mat.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	glass_mat.albedo_color = Color(0.34, 0.68, 0.86, 0.28)
	glass_mat.emission_enabled = true
	glass_mat.emission = Color(0.24, 0.78, 0.74)
	glass_mat.emission_energy_multiplier = 0.65
	glass_mat.roughness = 0.06
	glass_mat.metallic = 0.45

	# Circular walnut-and-brass Avatar Pedestal
	var dais := MeshInstance3D.new()
	var d_cyl := CylinderMesh.new()
	d_cyl.top_radius = 1.65
	d_cyl.bottom_radius = 1.80
	d_cyl.height = 0.18
	dais.mesh = d_cyl
	dais.material_override = wood_mat
	dais.position = Vector3(0.0, 0.09, 0.0)
	alcove.add_child(dais)

	var rim := MeshInstance3D.new()
	var r_tor := TorusMesh.new()
	r_tor.inner_radius = 1.60
	r_tor.outer_radius = 1.72
	rim.mesh = r_tor
	rim.material_override = brass_mat
	rim.position = Vector3(0.0, 0.18, 0.0)
	alcove.add_child(rim)

	# Full-length backlit brass Mirror Arch behind the pedestal
	var back_frame := MeshInstance3D.new()
	var bf_box := BoxMesh.new()
	bf_box.size = Vector3(2.35, 3.15, 0.12)
	back_frame.mesh = bf_box
	back_frame.material_override = brass_mat
	back_frame.position = Vector3(0.0, 1.75, 0.78)
	alcove.add_child(back_frame)

	var mirror_pane := MeshInstance3D.new()
	var mp_box := BoxMesh.new()
	mp_box.size = Vector3(2.12, 2.92, 0.15)
	mirror_pane.mesh = mp_box
	mirror_pane.material_override = glass_mat
	mirror_pane.position = Vector3(0.0, 1.75, 0.78)
	alcove.add_child(mirror_pane)

	# Overhead signage (`-Z` faces the player!)
	var sign_lbl := Label3D.new()
	sign_lbl.text = "AVATAR MIRROR & WARDROBE\n[E] or [C] Customize · [V] 3rd-Person"
	sign_lbl.font_size = 28
	sign_lbl.outline_size = 5
	sign_lbl.modulate = Color(0.98, 0.96, 1.0)
	sign_lbl.position = Vector3(0.0, 3.95, 0.45)
	sign_lbl.rotation_degrees = Vector3(0.0, 180.0, 0.0)
	alcove.add_child(sign_lbl)

	# Live Full-Body Preview Avatar standing on the pedestal facing outward toward the player!
	_mirror_avatar = AVATAR_RIG_SCRIPT.new()
	_mirror_avatar.name = "MirrorPreviewAvatar"
	_mirror_avatar.position = Vector3(0.0, 0.18, 0.0)
	alcove.add_child(_mirror_avatar)

	# Dedicated Avatar Studio Camera + cozy soft key light (activated when pressing `C` / Mirror `E`!)
	_studio_camera = Camera3D.new()
	_studio_camera.name = "AvatarStudioCamera"
	_studio_camera.fov = 45.0
	alcove.add_child(_studio_camera)
	_update_studio_camera_transform()

	_studio_light = OmniLight3D.new()
	_studio_light.light_color = Color(1.0, 0.96, 0.98)
	_studio_light.light_energy = 1.6
	_studio_light.omni_range = 6.5
	_studio_light.position = Vector3(-0.6, 2.1, -2.0)
	alcove.add_child(_studio_light)

	# Interaction collider so aiming at the Mirror & pressing E opens the Wardrobe!
	var col := CollisionShape3D.new()
	var shape := BoxShape3D.new()
	shape.size = Vector3(2.6, 3.4, 1.8)
	col.shape = shape
	col.position = Vector3(0.0, 1.7, 0.25)
	alcove.add_child(col)


func _update_studio_camera_transform() -> void:
	if _studio_camera == null or not is_instance_valid(_studio_camera):
		return
	# Offset slightly to +X in alcove-local space so the Avatar sits framed to the right of the left-side UI!
	var side_offset: float = lerpf(0.22, 0.52, clampf((_studio_dist - 1.0) / 3.0, 0.0, 1.0))
	_studio_camera.position = Vector3(side_offset, _studio_height, -_studio_dist)
	# Default Camera3D looks along -Z; rotating 180° around Y looks straight +Z at the avatar & mirror!
	_studio_camera.rotation_degrees = Vector3(-2.5, 180.0, 0.0)


func _on_studio_camera_preset(preset_name: String) -> void:
	if preset_name == "face":
		_studio_dist = 1.15
		_studio_height = 1.64
		if _mirror_avatar:
			_mirror_avatar.rotation.y = 0.0
	elif preset_name == "back":
		_studio_dist = 2.75
		_studio_height = 1.15
		if _mirror_avatar:
			_mirror_avatar.rotation.y = PI
	else:
		_studio_dist = 2.85
		_studio_height = 1.12
		if _mirror_avatar:
			_mirror_avatar.rotation.y = 0.0
	_update_studio_camera_transform()


func _open_wardrobe() -> void:
	if _wardrobe_ui == null:
		return
	if _holo_tablet_ui and _holo_tablet_ui.visible:
		_holo_tablet_ui.visible = false
	inspect_panel.visible = false
	prompt_label.visible = false
	_wardrobe_ui.visible = true
	_studio_dragging = false
	_on_studio_camera_preset("full")
	if _studio_camera:
		_studio_camera.current = true
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(true)


func _close_wardrobe() -> void:
	if _wardrobe_ui == null:
		return
	_wardrobe_ui.visible = false
	_studio_dragging = false
	if _mirror_avatar:
		_mirror_avatar.rotation.y = 0.0
	if player and player.get("camera"):
		(player.get("camera") as Camera3D).current = true
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(false)


func _apply_avatar_config_everywhere(cfg: Dictionary) -> void:
	if _mirror_avatar and _mirror_avatar.has_method("apply_config"):
		_mirror_avatar.apply_config(cfg)
	if player and player.has_method("apply_avatar_config"):
		player.apply_avatar_config(cfg)


func _on_wardrobe_config_changed(new_cfg: Dictionary) -> void:
	_apply_avatar_config_everywhere(new_cfg)


func _on_wardrobe_expression_changed(expr_name: String, value: float) -> void:
	if _mirror_avatar and _mirror_avatar.has_method("set_expression"):
		_mirror_avatar.set_expression(expr_name, value)
	if player and player.has_method("set_avatar_expression"):
		player.set_avatar_expression(expr_name, value)


func save_current_avatar() -> String:
	if _mirror_avatar and _mirror_avatar.has_method("save_avatar_recipe"):
		return str(_mirror_avatar.save_avatar_recipe(Anamnesis.last_archive_root))
	return ""


func export_current_avatar_glb() -> String:
	if _mirror_avatar and _mirror_avatar.has_method("export_avatar_glb"):
		return str(_mirror_avatar.export_avatar_glb(Anamnesis.last_archive_root))
	return ""


func _open_holo_tablet() -> void:
	if _holo_tablet_ui == null:
		return
	if _wardrobe_ui and _wardrobe_ui.visible:
		_close_wardrobe()
	inspect_panel.visible = false
	prompt_label.visible = false
	_holo_tablet_ui.visible = true
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(true)
	if Anamnesis.is_connected_to_bridge:
		Anamnesis.fetch_social_posts(_active_tablet_channel)
		Anamnesis.fetch_friends()
		Anamnesis.fetch_study_data()


func _close_holo_tablet() -> void:
	if _holo_tablet_ui == null:
		return
	_holo_tablet_ui.visible = false
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(false)


func _open_arcade_ui(game_id: String = "") -> void:
	if _arcade_ui == null:
		return
	if _wardrobe_ui and _wardrobe_ui.visible:
		_close_wardrobe()
	if _holo_tablet_ui and _holo_tablet_ui.visible:
		_holo_tablet_ui.visible = false
	inspect_panel.visible = false
	prompt_label.visible = false
	if _arcade_ui.has_method("open_game"):
		_arcade_ui.open_game(game_id)
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(true)
	if Anamnesis.is_connected_to_bridge:
		Anamnesis.fetch_arcade_data()


func _close_arcade_ui() -> void:
	if _arcade_ui == null:
		return
	_arcade_ui.visible = false
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(false)


func _open_npc_dialogue(info: Dictionary) -> void:
	if _npc_dialogue_ui == null:
		return
	if _wardrobe_ui and _wardrobe_ui.visible:
		_close_wardrobe()
	if _holo_tablet_ui and _holo_tablet_ui.visible:
		_holo_tablet_ui.visible = false
	if _arcade_ui and _arcade_ui.visible:
		_arcade_ui.visible = false
	inspect_panel.visible = false
	prompt_label.visible = false
	_pinned_speaker_id = str(info.get("character_id", ""))
	if _npc_dialogue_ui.has_method("focus_speaker"):
		_npc_dialogue_ui.focus_speaker(info, true)
	# Never lock player controls for walk-up voice conversation!
	if Anamnesis.is_connected_to_bridge:
		Anamnesis.fetch_dialogue_scenarios()


func _close_npc_dialogue() -> void:
	if _closing_npc_hud or _npc_dialogue_ui == null:
		return
	_closing_npc_hud = true
	if _npc_dialogue_ui.visible and _npc_dialogue_ui.has_method("dismiss_hud"):
		_npc_dialogue_ui.dismiss_hud()
	_closing_npc_hud = false
	_pinned_speaker_id = ""
	if player and player.has_method("set_controls_locked"):
		player.set_controls_locked(false)


func _on_npc_language_mode_changed(mode: String) -> void:
	_apply_desk_language_label(mode)


func _apply_desk_language_label(mode: String) -> void:
	_desk_lang_mode = mode
	if _desk_lang_label != null:
		match _desk_lang_mode:
			"en":
				_desk_lang_label.text = "Voice: ENGLISH\n(EN)"
			"de":
				_desk_lang_label.text = "Voice: DEUTSCH\n(DE)"
			_:
				_desk_lang_label.text = "Voice: AUTO\n(EN ⇄ DE)"


func _cycle_desk_language_switch() -> void:
	var order: Array[String] = ["auto", "en", "de"]
	var idx: int = order.find(_desk_lang_mode)
	var next_mode: String = order[(idx + 1) % order.size()]
	_apply_desk_language_label(next_mode)
	if _npc_dialogue_ui != null and _npc_dialogue_ui.has_method("set_preferred_language"):
		_npc_dialogue_ui.set_preferred_language(next_mode)


func _apply_dream_nebula_sky() -> void:
	var we: WorldEnvironment = get_node_or_null("WorldEnvironment") as WorldEnvironment
	if we == null or we.environment == null:
		return
	var sky_mat := ShaderMaterial.new()
	sky_mat.shader = DREAM_NEBULA_SHADER
	var sky_res := Sky.new()
	sky_res.sky_material = sky_mat
	we.environment.background_mode = Environment.BG_SKY
	we.environment.sky = sky_res
