# =============================================================================
# arcade_overlay_ui.gd — In-World Starlight Arcade Overlay (All 5 Playable Games)
# =============================================================================
# Mirrors the Desktop App's Starlight Arcade 1-to-1 directly inside Godot 4.8:
#   - Big-thumbnail 5-cabinet lobby (`Starter` / `Earned` / `Playtest Unlocked`)
#   - 60 FPS custom-drawn vector arena (`Control._draw()`) supporting all 5 games:
#       1. `nebula_breaker`       — Vector Space Shooter (mouse aim/click, A/D + Space, 1–4)
#       2. `starfall_relay`       — Comet Shield Defense (type answer or 1–4 pads)
#       3. `gantry_sorter`        — Library Conveyor Robotics (1–4, A/D + Space)
#       4. `constellation_weaver` — Starlight Pair Weaving (click or 1–4 + Q/W/E/R)
#       5. `echo_volley`          — 4-Lane Solarpunk Paddle Rally (mouse, A/D, 1–4)
#   - Writes real FSRS `reviewed` events via `Anamnesis.record_fsrs_review(...)`
#     when connected to Desktop, and includes an 8-card human-authored starter deck
#     so the Garden Arcade stays playable even in Offline Mode!
# =============================================================================

class_name LociArcadeOverlayUI
extends PanelContainer

signal closed()

const DEFAULT_GAMES: Array = [
	{"id": "nebula_breaker", "title": "Nebula Breaker", "genre": "Vector Shooter", "accentHex": "#17e8e2", "isStarter": true, "earnedByProgress": true, "unlockedForTesting": true, "playable": true, "unlockLabel": "Starter Cabinet", "unlockTarget": 0, "unlockCurrent": 0},
	{"id": "starfall_relay", "title": "Starfall Relay", "genre": "Comet Defense", "accentHex": "#f42eb1", "isStarter": true, "earnedByProgress": true, "unlockedForTesting": true, "playable": true, "unlockLabel": "Starter Cabinet", "unlockTarget": 0, "unlockCurrent": 0},
	{"id": "gantry_sorter", "title": "Gantry Sorter", "genre": "Conveyor Robotics", "accentHex": "#ffd166", "isStarter": true, "earnedByProgress": true, "unlockedForTesting": true, "playable": true, "unlockLabel": "Starter Cabinet", "unlockTarget": 0, "unlockCurrent": 0},
	{"id": "constellation_weaver", "title": "Constellation Weaver", "genre": "Starlight Pairs", "accentHex": "#b388ff", "isStarter": false, "earnedByProgress": false, "unlockedForTesting": true, "playable": true, "unlockLabel": "Earn at 25 reviews", "unlockTarget": 25, "unlockCurrent": 0},
	{"id": "echo_volley", "title": "Echo Volley", "genre": "Paddle Rally", "accentHex": "#38e8b0", "isStarter": false, "earnedByProgress": false, "unlockedForTesting": true, "playable": true, "unlockLabel": "Earn at 3 lessons", "unlockTarget": 3, "unlockCurrent": 0},
]

const OFFLINE_STARTER_CARDS: Array = [
	{"cardKey": "starter/hello", "courseId": "loci-starter", "udcCode": "811.112.2", "prompt": "Guten Morgen", "answer": "Good morning", "distractors": ["Good night", "Thank you", "Excuse me"]},
	{"cardKey": "starter/bread", "courseId": "loci-starter", "udcCode": "811.112.2", "prompt": "das Brötchen", "answer": "bread roll", "distractors": ["coffee cup", "train station", "bookstore"]},
	{"cardKey": "starter/coffee", "courseId": "loci-starter", "udcCode": "811.112.2", "prompt": "der Kaffee", "answer": "coffee", "distractors": ["water", "apple", "bread"]},
	{"cardKey": "starter/library", "courseId": "loci-starter", "udcCode": "02", "prompt": "die Bibliothek", "answer": "library", "distractors": ["bakery", "meadow", "mountain"]},
	{"cardKey": "starter/blender_g", "courseId": "loci-starter", "udcCode": "004.92", "prompt": "Blender hotkey: Grab / Move", "answer": "G", "distractors": ["R", "S", "E"]},
	{"cardKey": "starter/blender_r", "courseId": "loci-starter", "udcCode": "004.92", "prompt": "Blender hotkey: Rotate", "answer": "R", "distractors": ["G", "S", "X"]},
	{"cardKey": "starter/udc8", "courseId": "loci-starter", "udcCode": "001", "prompt": "UDC Wing 8 covers…", "answer": "Languages & Literature", "distractors": ["Pure Sciences", "Arts & Music", "Geography & History"]},
	{"cardKey": "starter/udc7", "courseId": "loci-starter", "udcCode": "001", "prompt": "UDC Wing 7 covers…", "answer": "Arts, Music & Design", "distractors": ["Languages", "Philosophy", "Applied Tech"]},
]

# Inner custom-drawn vector CRT marquee preview widget for the thumbnail grid
class MarqueeThumb extends Control:
	var game_id: String = "nebula_breaker"
	var accent: Color = Color(0.09, 0.91, 0.89)

	func _draw() -> void:
		var sz: Vector2 = size
		draw_rect(Rect2(Vector2.ZERO, sz), Color(0.04, 0.02, 0.09, 1.0))
		for gx in range(28, int(sz.x), 28):
			draw_line(Vector2(gx, 0), Vector2(gx, sz.y), Color(accent.r, accent.g, accent.b, 0.14), 1.0)
		for gy in range(24, int(sz.y), 24):
			draw_line(Vector2(0, gy), Vector2(sz.x, gy), Color(accent.r, accent.g, accent.b, 0.14), 1.0)
		var cx: float = sz.x * 0.5
		var cy: float = sz.y * 0.5
		if game_id == "nebula_breaker":
			draw_circle(Vector2(cx - 42, cy - 16), 14.0, Color(0.12, 0.08, 0.24))
			draw_arc(Vector2(cx + 38, cy - 12), 16.0, 0.0, TAU, 7, accent, 2.2)
			draw_line(Vector2(cx, cy + 8), Vector2(cx + 26, cy - 6), Color(0.96, 0.18, 0.69), 2.5)
			var tri := PackedVector2Array([Vector2(cx - 6, cy + 16), Vector2(cx + 8, cy + 4), Vector2(cx + 2, cy + 20)])
			draw_colored_polygon(tri, accent)
		elif game_id == "starfall_relay":
			draw_line(Vector2(cx, 8), Vector2(cx, cy), Color(0.96, 0.18, 0.69, 0.5), 3.0)
			draw_circle(Vector2(cx, cy), 11.0, Color(0.96, 0.18, 0.69))
			draw_line(Vector2(cx, sz.y - 16), Vector2(cx, cy + 12), Color(0.09, 0.91, 0.89), 2.5)
			draw_line(Vector2(14, sz.y - 14), Vector2(sz.x - 14, sz.y - 14), Color(0.09, 0.91, 0.89), 3.0)
		elif game_id == "gantry_sorter":
			draw_rect(Rect2(14, 24, sz.x - 28, 8), Color(1.0, 0.82, 0.40, 0.65))
			draw_rect(Rect2(cx - 14, 10, 28, 16), accent)
			for ci in range(4):
				var bx: float = 16.0 + float(ci) * ((sz.x - 32.0) / 4.0)
				draw_rect(Rect2(bx + 2, sz.y - 26, (sz.x - 32.0) / 4.0 - 6, 18), Color(0.16, 0.11, 0.28))
		elif game_id == "constellation_weaver":
			var l1 := Vector2(28, 22)
			var l2 := Vector2(28, cy)
			var l3 := Vector2(28, sz.y - 22)
			var r1 := Vector2(sz.x - 28, 22)
			var r2 := Vector2(sz.x - 28, cy)
			var r3 := Vector2(sz.x - 28, sz.y - 22)
			draw_line(l1, r2, accent, 2.2)
			draw_line(l2, r1, Color(0.09, 0.91, 0.89), 2.2)
			draw_line(l3, r3, Color(0.96, 0.18, 0.69), 1.8)
			for pt in [l1, l2, l3, r1, r2, r3]:
				draw_circle(pt, 5.0, accent)
		else:
			for li in range(1, 4):
				var lx: float = sz.x * (float(li) / 4.0)
				draw_line(Vector2(lx, 8), Vector2(lx, sz.y - 8), Color(accent.r, accent.g, accent.b, 0.25), 1.0)
			draw_circle(Vector2(cx + 16, cy - 10), 10.0, Color(0.09, 0.91, 0.89))
			draw_rect(Rect2(cx + 2, sz.y - 18, 32, 7), accent)
		draw_rect(Rect2(Vector2.ZERO, sz), accent, false, 2.0)


# Inner 60 FPS Vector Arena Canvas for all 5 games
class GameArena extends Control:
	var owner_ui: LociArcadeOverlayUI = null

	func _draw() -> void:
		if owner_ui != null:
			owner_ui._draw_arena(self)


var _catalog_games: Array = DEFAULT_GAMES.duplicate(true)
var _cards: Array = OFFLINE_STARTER_CARDS.duplicate(true)
var _active_game_id: String = ""
var _card_idx: int = 0
var _score: int = 0
var _combo: int = 0
var _shields: int = 3
var _wave: int = 1
var _game_over: bool = false
var _hint: String = ""

# Shared UI references
var _back_btn: Button = null
var _title_lbl: Label = null
var _stats_lbl: Label = null
var _lobby_wrap: Control = null
var _lobby_grid: GridContainer = null
var _play_wrap: VBoxContainer = null
var _prompt_lbl: Label = null
var _arena: GameArena = null
var _star_input_row: HBoxContainer = null
var _star_input: LineEdit = null
var _pads_row: HBoxContainer = null
var _hint_lbl: Label = null

# Active round runtime state
var _choices: Array = []
var _ship_pos: Vector2 = Vector2(430, 175)
var _ship_angle: float = -PI * 0.5
var _asteroids: Array = []
var _bullets: Array = []
var _comet_y: float = 18.0
var _gantry_x: float = 0.0
var _selected_lane: int = 0
var _orb_y: float = 34.0
var _orb_rising: bool = false
var _weaver_left: Array = []
var _weaver_right: Array = []
var _weaver_matched: Dictionary = {}
var _weaver_sel_left: int = -1
var _next_wave_timer: float = 0.0


func setup_arcade() -> void:
	name = "StarlightArcadeOverlay"
	set_anchors_preset(Control.PRESET_CENTER)
	offset_left = -460.0
	offset_top = -300.0
	offset_right = 460.0
	offset_bottom = 300.0
	visible = false

	var margin := MarginContainer.new()
	margin.add_theme_constant_override("margin_left", 16)
	margin.add_theme_constant_override("margin_top", 14)
	margin.add_theme_constant_override("margin_right", 16)
	margin.add_theme_constant_override("margin_bottom", 14)
	add_child(margin)

	var outer := VBoxContainer.new()
	outer.size_flags_vertical = Control.SIZE_EXPAND_FILL
	outer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	outer.add_theme_constant_override("separation", 10)
	margin.add_child(outer)

	# Header
	var hdr := HBoxContainer.new()
	hdr.add_theme_constant_override("separation", 10)

	_back_btn = Button.new()
	_back_btn.text = "← Cabinets"
	_back_btn.visible = false
	_back_btn.pressed.connect(show_lobby)
	hdr.add_child(_back_btn)

	_title_lbl = Label.new()
	_title_lbl.text = "✦ Starlight Garden Arcade"
	_title_lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	hdr.add_child(_title_lbl)

	_stats_lbl = Label.new()
	_stats_lbl.text = "Score 0 · Combo 0× · Shields ◆◆◆"
	hdr.add_child(_stats_lbl)

	var close_btn := Button.new()
	close_btn.text = "Close [ESC]"
	close_btn.pressed.connect(func() -> void: closed.emit())
	hdr.add_child(close_btn)
	outer.add_child(hdr)

	# Lobby Grid View
	_lobby_wrap = ScrollContainer.new()
	_lobby_wrap.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_lobby_wrap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	outer.add_child(_lobby_wrap)

	_lobby_grid = GridContainer.new()
	_lobby_grid.columns = 5
	_lobby_grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_lobby_grid.add_theme_constant_override("h_separation", 12)
	_lobby_grid.add_theme_constant_override("v_separation", 12)
	_lobby_wrap.add_child(_lobby_grid)

	# Active Play View
	_play_wrap = VBoxContainer.new()
	_play_wrap.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_play_wrap.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_play_wrap.add_theme_constant_override("separation", 8)
	_play_wrap.visible = false
	outer.add_child(_play_wrap)

	_prompt_lbl = Label.new()
	_prompt_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_prompt_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_play_wrap.add_child(_prompt_lbl)

	_arena = GameArena.new()
	_arena.owner_ui = self
	_arena.custom_minimum_size = Vector2(860, 345)
	_arena.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_arena.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_arena.gui_input.connect(_on_arena_gui_input)
	_play_wrap.add_child(_arena)

	_star_input_row = HBoxContainer.new()
	_star_input_row.add_theme_constant_override("separation", 8)
	_star_input = LineEdit.new()
	_star_input.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_star_input.placeholder_text = "Type the answer to intercept or click a pad below…"
	_star_input.text_submitted.connect(func(txt: String) -> void:
		if not txt.strip_edges().is_empty():
			_submit_answer(txt.strip_edges())
			_star_input.text = ""
	)
	_star_input_row.add_child(_star_input)
	var fire_btn := Button.new()
	fire_btn.text = "Fire"
	fire_btn.pressed.connect(func() -> void:
		if not _star_input.text.strip_edges().is_empty():
			_submit_answer(_star_input.text.strip_edges())
			_star_input.text = ""
	)
	_star_input_row.add_child(fire_btn)
	_play_wrap.add_child(_star_input_row)

	_pads_row = HBoxContainer.new()
	_pads_row.add_theme_constant_override("separation", 8)
	_play_wrap.add_child(_pads_row)

	_hint_lbl = Label.new()
	_hint_lbl.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_hint_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_play_wrap.add_child(_hint_lbl)

	_rebuild_lobby()


func update_arcade_data(catalog: Dictionary, cards: Array) -> void:
	var games_raw: Variant = catalog.get("games", [])
	if games_raw is Array and not (games_raw as Array).is_empty():
		_catalog_games = (games_raw as Array).duplicate(true)
	if not cards.is_empty():
		_cards = cards.duplicate(true)
	_rebuild_lobby()


func open_lobby() -> void:
	visible = true
	show_lobby()


func open_game(game_id: String) -> void:
	visible = true
	if game_id.is_empty():
		show_lobby()
	else:
		_start_game(game_id)


func show_lobby() -> void:
	_active_game_id = ""
	_game_over = false
	_back_btn.visible = false
	_title_lbl.text = "✦ Starlight Garden Arcade  ·  Choose a Cabinet"
	_stats_lbl.text = "Playtest: All 5 Cabinets Unlocked"
	_lobby_wrap.visible = true
	_play_wrap.visible = false
	_rebuild_lobby()


func _rebuild_lobby() -> void:
	if _lobby_grid == null:
		return
	for ch in _lobby_grid.get_children():
		ch.queue_free()
	var vp_w: float = get_viewport_rect().size.x
	_lobby_grid.columns = 5 if vp_w >= 960.0 else 3

	for g_var in _catalog_games:
		var g: Dictionary = g_var
		var gid: String = str(g.get("id", "nebula_breaker"))
		var title: String = str(g.get("title", "Cabinet"))
		var genre: String = str(g.get("genre", "Arcade"))
		var hex_str: String = str(g.get("accentHex", "#17e8e2"))
		var accent: Color = Color.html(hex_str) if hex_str.begins_with("#") else Color(0.09, 0.91, 0.89)
		var is_starter: bool = bool(g.get("isStarter", false))
		var earned: bool = bool(g.get("earnedByProgress", false))
		var badge: String = "STARTER" if is_starter else ("EARNED" if earned else "PLAYTEST")
		var unlock_txt: String = str(g.get("unlockLabel", "Starter Cabinet"))
		var cur_v: int = int(g.get("unlockCurrent", 0))
		var tgt_v: int = int(g.get("unlockTarget", 0))

		var card := PanelContainer.new()
		card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		var vb := VBoxContainer.new()
		vb.add_theme_constant_override("separation", 6)
		var pad := MarginContainer.new()
		pad.add_theme_constant_override("margin_left", 8)
		pad.add_theme_constant_override("margin_top", 8)
		pad.add_theme_constant_override("margin_right", 8)
		pad.add_theme_constant_override("margin_bottom", 8)
		pad.add_child(vb)
		card.add_child(pad)

		var thumb := MarqueeThumb.new()
		thumb.game_id = gid
		thumb.accent = accent
		thumb.custom_minimum_size = Vector2(140, 92)
		vb.add_child(thumb)

		var t_lbl := Label.new()
		t_lbl.text = title
		t_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		vb.add_child(t_lbl)

		var g_lbl := Label.new()
		g_lbl.text = "%s · %s" % [badge, genre]
		g_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		vb.add_child(g_lbl)

		if not is_starter and tgt_v > 0:
			var bar := ProgressBar.new()
			bar.max_value = float(tgt_v)
			bar.value = float(mini(cur_v, tgt_v))
			bar.show_percentage = false
			bar.custom_minimum_size = Vector2(0, 8)
			vb.add_child(bar)
			var ul := Label.new()
			ul.text = "%s (%d/%d)" % [unlock_txt, mini(cur_v, tgt_v), tgt_v]
			ul.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
			vb.add_child(ul)

		var play_btn := Button.new()
		play_btn.text = "Play"
		play_btn.pressed.connect(_start_game.bind(gid))
		vb.add_child(play_btn)

		_lobby_grid.add_child(card)


func _current_card() -> Dictionary:
	if _cards.is_empty():
		return OFFLINE_STARTER_CARDS[0]
	return _cards[_card_idx % _cards.size()]


func _start_game(game_id: String) -> void:
	_active_game_id = game_id
	_score = 0
	_combo = 0
	_shields = 3
	_wave = 1
	_game_over = false
	_hint = ""
	_next_wave_timer = 0.0
	_card_idx = randi() % maxi(1, _cards.size())
	_back_btn.visible = true
	_lobby_wrap.visible = false
	_play_wrap.visible = true
	_title_lbl.text = "🕹️ " + game_id.replace("_", " ").capitalize()
	_star_input_row.visible = (game_id == "starfall_relay")
	_start_round()
	_refresh_stats()


func _start_round() -> void:
	var card: Dictionary = _current_card()
	var ans: String = str(card.get("answer", ""))
	var dists_raw: Variant = card.get("distractors", [])
	_choices.clear()
	_choices.append(ans)
	if dists_raw is Array:
		for d in (dists_raw as Array):
			if _choices.size() < 4:
				_choices.append(str(d))
	while _choices.size() < 4:
		_choices.append("—")
	_choices.shuffle()

	_comet_y = 28.0
	_gantry_x = 0.0
	_orb_y = 38.0
	_orb_rising = false
	_selected_lane = clampi(_selected_lane, 0, 3)

	if _active_game_id == "nebula_breaker":
		_ship_pos = _arena.size * 0.5
		if _ship_pos.x < 10.0:
			_ship_pos = Vector2(430, 175)
		_bullets.clear()
		_asteroids.clear()
		var corners: Array[Vector2] = [Vector2(140, 82), Vector2(720, 82), Vector2(140, 265), Vector2(720, 265)]
		for i in range(4):
			var c_txt: String = str(_choices[i])
			var vel := Vector2(randf_range(-28.0, 28.0), randf_range(-22.0, 22.0))
			_asteroids.append({
				"pos": corners[i],
				"vel": vel,
				"r": 46.0,
				"text": c_txt,
				"correct": c_txt.to_lower() == ans.to_lower(),
				"alive": true,
			})
		_prompt_lbl.text = "Shoot the matching asteroid:   %s" % str(card.get("prompt", ""))
		_hint = "Aim Mouse + Click · A/D + Space · or quick-fire keys 1–4"
	elif _active_game_id == "starfall_relay":
		_prompt_lbl.text = "Intercept incoming comet:   %s" % str(card.get("prompt", ""))
		_hint = "Type answer + Enter or tap shield pad 1–4"
	elif _active_game_id == "gantry_sorter":
		_prompt_lbl.text = "Route library crate:   %s" % str(card.get("prompt", ""))
		_hint = "Press 1–4 or A/D + Space before crate drops!"
	elif _active_game_id == "constellation_weaver":
		_weaver_left.clear()
		_weaver_right.clear()
		_weaver_matched.clear()
		_weaver_sel_left = -1
		var cnt: int = mini(4, _cards.size())
		for i in range(cnt):
			var c_item: Dictionary = _cards[(_card_idx + i) % _cards.size()]
			_weaver_left.append({"id": i, "card": c_item, "text": str(c_item.get("prompt", ""))})
			_weaver_right.append({"id": i, "card": c_item, "text": str(c_item.get("answer", ""))})
		_weaver_right.shuffle()
		_prompt_lbl.text = "Weave matching constellations: click Left then Right (or 1–4 then Q/W/E/R)"
	elif _active_game_id == "echo_volley":
		_prompt_lbl.text = "Slide paddle into the answer lane:   %s" % str(card.get("prompt", ""))
		_hint = "Move Mouse, A/D, or lane keys 1–4"

	_rebuild_pads()
	_hint_lbl.text = _hint
	_arena.queue_redraw()


func _rebuild_pads() -> void:
	for ch in _pads_row.get_children():
		ch.queue_free()
	if _active_game_id in ["starfall_relay", "gantry_sorter", "echo_volley"]:
		for i in range(_choices.size()):
			var btn := Button.new()
			btn.text = "%d. %s" % [i + 1, str(_choices[i])]
			btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
			var idx: int = i
			btn.pressed.connect(func() -> void:
				if _active_game_id == "echo_volley":
					_selected_lane = idx
				else:
					_submit_answer(str(_choices[idx]))
			)
			_pads_row.add_child(btn)


func _refresh_stats() -> void:
	var shield_str: String = "◆".repeat(_shields) + "◇".repeat(maxi(0, 3 - _shields))
	_stats_lbl.text = "Score %d · Combo %d× · Shields %s" % [_score, _combo, shield_str]


func _record_review(card: Dictionary, passed: bool) -> void:
	if Anamnesis.is_connected_to_bridge:
		Anamnesis.record_fsrs_review(
			str(card.get("cardKey", "arcade")),
			str(card.get("udcCode", "001")),
			3 if passed else 1,
			str(card.get("courseId", "loci-arcade")),
			str(card.get("prompt", "")),
			"arcade"
		)


func _submit_answer(chosen: String) -> void:
	if _game_over or _active_game_id.is_empty():
		return
	var card: Dictionary = _current_card()
	var ans: String = str(card.get("answer", ""))
	var passed: bool = chosen.strip_edges().to_lower() == ans.strip_edges().to_lower()
	_record_review(card, passed)
	if passed:
		_combo += 1
		_score += 100 + _combo * 25
		_hint = "Hit! +%d" % (100 + _combo * 25)
	else:
		_combo = 0
		_shields = maxi(0, _shields - 1)
		_hint = "Answer: \"%s\"" % ans
		if _shields <= 0:
			_game_over = true
	_refresh_stats()
	_hint_lbl.text = _hint
	if not _game_over:
		_card_idx = (_card_idx + 1) % maxi(1, _cards.size())
		_wave += 1
		_start_round()
	else:
		_arena.queue_redraw()


func _process(delta: float) -> void:
	if not visible or _active_game_id.is_empty() or _game_over:
		return
	if _next_wave_timer > 0.0:
		_next_wave_timer -= delta
		if _next_wave_timer <= 0.0:
			_card_idx = (_card_idx + 1) % maxi(1, _cards.size())
			_wave += 1
			_start_round()
		_arena.queue_redraw()
		return

	var sz: Vector2 = _arena.size
	if sz.x < 100.0:
		return

	if _active_game_id == "nebula_breaker":
		if Input.is_key_pressed(KEY_A) or Input.is_key_pressed(KEY_LEFT):
			_ship_angle -= 3.2 * delta
		if Input.is_key_pressed(KEY_D) or Input.is_key_pressed(KEY_RIGHT):
			_ship_angle += 3.2 * delta
		for a_var in _asteroids:
			var a: Dictionary = a_var
			if not bool(a["alive"]):
				continue
			var p: Vector2 = a["pos"] + (a["vel"] as Vector2) * delta
			var r: float = float(a["r"])
			var v: Vector2 = a["vel"]
			if p.x < r + 8.0: p.x = r + 8.0; v.x = absf(v.x)
			if p.x > sz.x - r - 8.0: p.x = sz.x - r - 8.0; v.x = -absf(v.x)
			if p.y < r + 8.0: p.y = r + 8.0; v.y = absf(v.y)
			if p.y > sz.y - r - 8.0: p.y = sz.y - r - 8.0; v.y = -absf(v.y)
			a["pos"] = p
			a["vel"] = v
		var i: int = _bullets.size() - 1
		while i >= 0:
			var b: Dictionary = _bullets[i]
			var bp: Vector2 = b["pos"] + (b["vel"] as Vector2) * delta
			b["pos"] = bp
			b["life"] = float(b["life"]) - delta
			var removed: bool = float(b["life"]) <= 0.0 or bp.x < 0.0 or bp.x > sz.x or bp.y < 0.0 or bp.y > sz.y
			if not removed:
				for a_var in _asteroids:
					var a: Dictionary = a_var
					if bool(a["alive"]) and bp.distance_to(a["pos"]) <= float(a["r"]):
						a["alive"] = false
						removed = true
						_submit_answer(str(a["text"]))
						break
			if removed:
				_bullets.remove_at(i)
			i -= 1
	elif _active_game_id == "starfall_relay":
		_comet_y += (26.0 + minf(28.0, float(_wave) * 2.5)) * delta
		if _comet_y >= sz.y - 36.0:
			_submit_answer("")
	elif _active_game_id == "gantry_sorter":
		_gantry_x += (0.14 + minf(0.16, float(_wave) * 0.012)) * delta
		if _gantry_x >= 1.0:
			_submit_answer(str(_choices[_selected_lane]))
	elif _active_game_id == "echo_volley":
		var paddle_y: float = sz.y - 54.0
		if _orb_rising:
			_orb_y -= 320.0 * delta
			if _orb_y <= 26.0:
				_card_idx = (_card_idx + 1) % maxi(1, _cards.size())
				_wave += 1
				_start_round()
		else:
			_orb_y += (64.0 + minf(90.0, float(_wave) * 6.0)) * delta
			if _orb_y >= paddle_y - 10.0:
				var chosen_v: String = str(_choices[_selected_lane])
				var ans_v: String = str(_current_card().get("answer", ""))
				if chosen_v.to_lower() == ans_v.to_lower():
					_combo += 1
					_score += 120 + _combo * 25
					_record_review(_current_card(), true)
					_orb_rising = true
					_hint = "Volley returned!"
					_refresh_stats()
					_hint_lbl.text = _hint
				else:
					_submit_answer(chosen_v)

	_arena.queue_redraw()


func _fire_plasma(angle: float) -> void:
	_ship_angle = angle
	_bullets.append({
		"pos": _ship_pos + Vector2.from_angle(angle) * 20.0,
		"vel": Vector2.from_angle(angle) * 520.0,
		"life": 1.2,
	})


func _on_arena_gui_input(event: InputEvent) -> void:
	if _game_over or _active_game_id.is_empty():
		return
	var sz: Vector2 = _arena.size
	if event is InputEventMouseMotion:
		var mm := event as InputEventMouseMotion
		if _active_game_id == "nebula_breaker":
			_ship_angle = (mm.position - _ship_pos).angle()
		elif _active_game_id == "echo_volley" and sz.x > 1.0:
			_selected_lane = clampi(int(mm.position.x / (sz.x / 4.0)), 0, 3)
	elif event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		var mb := event as InputEventMouseButton
		if _active_game_id == "nebula_breaker":
			_fire_plasma((mb.position - _ship_pos).angle())
		elif _active_game_id == "constellation_weaver":
			var row_h: float = (sz.y - 36.0) / float(maxi(1, _weaver_left.size()))
			var row_idx: int = clampi(int((mb.position.y - 18.0) / maxf(1.0, row_h)), 0, _weaver_left.size() - 1)
			if mb.position.x < sz.x * 0.42:
				var lid: int = int(_weaver_left[row_idx]["id"])
				if not _weaver_matched.has(lid):
					_weaver_sel_left = lid
			elif mb.position.x > sz.x * 0.58 and _weaver_sel_left >= 0:
				_try_link_weaver(row_idx)


func _try_link_weaver(right_row_idx: int) -> void:
	if right_row_idx < 0 or right_row_idx >= _weaver_right.size() or _weaver_sel_left < 0:
		return
	var r_entry: Dictionary = _weaver_right[right_row_idx]
	var rid: int = int(r_entry["id"])
	if _weaver_matched.has(rid):
		return
	if rid == _weaver_sel_left:
		_weaver_matched[rid] = true
		_weaver_sel_left = -1
		_combo += 1
		_score += 120 + _combo * 20
		_record_review(r_entry["card"], true)
		_hint = "Constellation linked!"
		if _weaver_matched.size() >= _weaver_left.size():
			_next_wave_timer = 0.45
	else:
		_combo = 0
		_shields = maxi(0, _shields - 1)
		_record_review(r_entry["card"], false)
		_hint = "Not a match — try another star!"
		if _shields <= 0:
			_game_over = true
	_refresh_stats()
	_hint_lbl.text = _hint


func _unhandled_input(event: InputEvent) -> void:
	if not visible or _active_game_id.is_empty() or _game_over:
		return
	if event is InputEventKey and event.pressed and not event.echo:
		if _star_input.has_focus():
			return
		var kc: int = event.keycode
		if _active_game_id == "nebula_breaker":
			if kc == KEY_SPACE:
				_fire_plasma(_ship_angle)
				get_viewport().set_input_as_handled()
			elif kc in [KEY_1, KEY_2, KEY_3, KEY_4]:
				var idx: int = kc - KEY_1
				if idx < _asteroids.size() and bool(_asteroids[idx]["alive"]):
					_fire_plasma((( _asteroids[idx]["pos"] as Vector2) - _ship_pos).angle())
					get_viewport().set_input_as_handled()
		elif _active_game_id in ["starfall_relay", "gantry_sorter"]:
			if kc in [KEY_1, KEY_2, KEY_3, KEY_4]:
				_submit_answer(str(_choices[kc - KEY_1]))
				get_viewport().set_input_as_handled()
			elif _active_game_id == "gantry_sorter" and kc in [KEY_A, KEY_LEFT]:
				_selected_lane = (_selected_lane + 3) % 4
			elif _active_game_id == "gantry_sorter" and kc in [KEY_D, KEY_RIGHT]:
				_selected_lane = (_selected_lane + 1) % 4
			elif _active_game_id == "gantry_sorter" and kc == KEY_SPACE:
				_submit_answer(str(_choices[_selected_lane]))
		elif _active_game_id == "constellation_weaver":
			if kc in [KEY_1, KEY_2, KEY_3, KEY_4]:
				var li: int = kc - KEY_1
				if li < _weaver_left.size():
					_weaver_sel_left = int(_weaver_left[li]["id"])
			elif kc in [KEY_Q, KEY_W, KEY_E, KEY_R]:
				var r_map: Array[int] = [KEY_Q, KEY_W, KEY_E, KEY_R]
				_try_link_weaver(r_map.find(kc))
		elif _active_game_id == "echo_volley":
			if kc in [KEY_1, KEY_2, KEY_3, KEY_4]:
				_selected_lane = kc - KEY_1
			elif kc in [KEY_A, KEY_LEFT]:
				_selected_lane = maxi(0, _selected_lane - 1)
			elif kc in [KEY_D, KEY_RIGHT]:
				_selected_lane = mini(3, _selected_lane + 1)


func _draw_arena(canvas: Control) -> void:
	var sz: Vector2 = canvas.size
	var fnt: Font = ThemeDB.fallback_font
	canvas.draw_rect(Rect2(Vector2.ZERO, sz), Color(0.03, 0.02, 0.08, 1.0))

	if _game_over:
		canvas.draw_string(fnt, Vector2(sz.x * 0.5 - 120, sz.y * 0.5), "RUN COMPLETE · SCORE %d" % _score, HORIZONTAL_ALIGNMENT_LEFT, -1, 20, Color(0.09, 0.91, 0.89))
		return

	if _active_game_id == "nebula_breaker":
		for a_var in _asteroids:
			var a: Dictionary = a_var
			if not bool(a["alive"]):
				continue
			var p: Vector2 = a["pos"]
			var r: float = float(a["r"])
			canvas.draw_circle(p, r, Color(0.11, 0.07, 0.22))
			canvas.draw_arc(p, r, 0.0, TAU, 10, Color(0.09, 0.91, 0.89), 2.0)
			canvas.draw_string(fnt, p + Vector2(-r + 10, 5), str(a["text"]).left(16), HORIZONTAL_ALIGNMENT_CENTER, int(r * 2.0 - 20), 13, Color.WHITE)
		for b_var in _bullets:
			var b: Dictionary = b_var
			canvas.draw_circle(b["pos"], 4.5, Color(0.96, 0.18, 0.69))
		var fwd := Vector2.from_angle(_ship_angle)
		var right := fwd.rotated(PI * 0.5)
		var ship_poly := PackedVector2Array([_ship_pos + fwd * 20.0, _ship_pos - fwd * 14.0 - right * 11.0, _ship_pos - fwd * 14.0 + right * 11.0])
		canvas.draw_colored_polygon(ship_poly, Color(0.09, 0.91, 0.89, 0.78))
	elif _active_game_id == "starfall_relay":
		canvas.draw_rect(Rect2(0, sz.y - 28, sz.x, 28), Color(0.09, 0.91, 0.89, 0.18))
		canvas.draw_line(Vector2(0, sz.y - 28), Vector2(sz.x, sz.y - 28), Color(0.09, 0.91, 0.89), 2.5)
		var cp := Vector2(sz.x * 0.5, _comet_y)
		canvas.draw_circle(cp, 24.0, Color(0.96, 0.18, 0.69, 0.82))
		canvas.draw_string(fnt, cp + Vector2(-180, 44), str(_current_card().get("prompt", "")).left(42), HORIZONTAL_ALIGNMENT_CENTER, 360, 15, Color.WHITE)
	elif _active_game_id == "gantry_sorter":
		canvas.draw_rect(Rect2(24, 52, sz.x - 48, 22), Color(0.18, 0.22, 0.28))
		var cx: float = 48.0 + _gantry_x * (sz.x - 160.0)
		canvas.draw_rect(Rect2(cx, 26, 112, 42), Color(1.0, 0.82, 0.40, 0.35))
		canvas.draw_rect(Rect2(cx, 26, 112, 42), Color(1.0, 0.82, 0.40), false, 2.0)
		canvas.draw_string(fnt, Vector2(cx + 6, 52), str(_current_card().get("prompt", "")).left(14), HORIZONTAL_ALIGNMENT_CENTER, 100, 13, Color.WHITE)
		var lw: float = (sz.x - 48.0) / 4.0
		for i in range(4):
			var lx: float = 24.0 + float(i) * lw
			var col: Color = Color(1.0, 0.82, 0.40) if i == _selected_lane else Color(0.45, 0.38, 0.68)
			canvas.draw_rect(Rect2(lx + 6, sz.y - 94, lw - 12, 68), Color(col.r, col.g, col.b, 0.16))
			canvas.draw_rect(Rect2(lx + 6, sz.y - 94, lw - 12, 68), col, false, 2.0)
			canvas.draw_string(fnt, Vector2(lx + 12, sz.y - 54), "%d. %s" % [i + 1, str(_choices[i]).left(16)], HORIZONTAL_ALIGNMENT_CENTER, int(lw - 24), 13, Color.WHITE)
	elif _active_game_id == "constellation_weaver":
		var cnt: int = maxi(1, _weaver_left.size())
		var row_h: float = (sz.y - 36.0) / float(cnt)
		for li in range(_weaver_left.size()):
			var lp_d: Dictionary = _weaver_left[li]
			var lid: int = int(lp_d["id"])
			var ly: float = 18.0 + (float(li) + 0.5) * row_h
			var l_col: Color = Color(0.22, 0.91, 0.69) if _weaver_matched.has(lid) else (Color(0.70, 0.53, 1.0) if _weaver_sel_left == lid else Color(0.45, 0.38, 0.68))
			canvas.draw_rect(Rect2(20, ly - 22, sz.x * 0.38, 44), Color(l_col.r, l_col.g, l_col.b, 0.16))
			canvas.draw_rect(Rect2(20, ly - 22, sz.x * 0.38, 44), l_col, false, 1.8)
			canvas.draw_string(fnt, Vector2(30, ly + 5), "%d. %s" % [li + 1, str(lp_d["text"]).left(24)], HORIZONTAL_ALIGNMENT_LEFT, int(sz.x * 0.34), 13, Color.WHITE)
			if _weaver_matched.has(lid):
				for ri in range(_weaver_right.size()):
					if int(_weaver_right[ri]["id"]) == lid:
						var ry: float = 18.0 + (float(ri) + 0.5) * row_h
						canvas.draw_line(Vector2(20 + sz.x * 0.38, ly), Vector2(sz.x * 0.62 - 20, ry), Color(0.70, 0.53, 1.0), 2.8)
		var r_keys: Array[String] = ["Q", "W", "E", "R"]
		for ri in range(_weaver_right.size()):
			var rp_d: Dictionary = _weaver_right[ri]
			var rid: int = int(rp_d["id"])
			var ry: float = 18.0 + (float(ri) + 0.5) * row_h
			var r_col: Color = Color(0.22, 0.91, 0.69) if _weaver_matched.has(rid) else Color(0.45, 0.38, 0.68)
			canvas.draw_rect(Rect2(sz.x * 0.62 - 20, ry - 22, sz.x * 0.38, 44), Color(r_col.r, r_col.g, r_col.b, 0.16))
			canvas.draw_rect(Rect2(sz.x * 0.62 - 20, ry - 22, sz.x * 0.38, 44), r_col, false, 1.8)
			canvas.draw_string(fnt, Vector2(sz.x * 0.62 - 8, ry + 5), "%s. %s" % [r_keys[ri], str(rp_d["text"]).left(24)], HORIZONTAL_ALIGNMENT_LEFT, int(sz.x * 0.34), 13, Color.WHITE)
	elif _active_game_id == "echo_volley":
		var lw: float = sz.x / 4.0
		var py: float = sz.y - 54.0
		for i in range(4):
			var lx: float = float(i) * lw
			var active: bool = (i == _selected_lane)
			var lc: Color = Color(0.22, 0.91, 0.69) if active else Color(0.42, 0.35, 0.62)
			canvas.draw_rect(Rect2(lx + 5, 10, lw - 10, sz.y - 20), Color(lc.r, lc.g, lc.b, 0.08 if active else 0.03))
			canvas.draw_rect(Rect2(lx + 5, 10, lw - 10, sz.y - 20), lc, false, 2.0 if active else 1.0)
			canvas.draw_string(fnt, Vector2(lx + 10, py + 30), "%d. %s" % [i + 1, str(_choices[i]).left(18)], HORIZONTAL_ALIGNMENT_CENTER, int(lw - 20), 13, Color.WHITE)
		canvas.draw_rect(Rect2(float(_selected_lane) * lw + 12, py, lw - 24, 10), Color(0.22, 0.91, 0.69))
		var ox: float = (float(_selected_lane) * lw + lw * 0.5) if _orb_rising else (sz.x * 0.5)
		canvas.draw_circle(Vector2(ox, _orb_y), 14.0, Color(0.09, 0.91, 0.89))
		canvas.draw_string(fnt, Vector2(sz.x * 0.5 - 160, maxf(24.0, _orb_y - 22.0)), str(_current_card().get("prompt", "")).left(38), HORIZONTAL_ALIGNMENT_CENTER, 320, 14, Color.WHITE)
