# =============================================================================
# holo_tablet_ui.gd — In-World 2D Holo-Tablet Inside 3D Loci (Press `Tab`)
# =============================================================================
# Brings the full 2D Anamnesis experience directly into 3D Loci (flat-screen
# now, and wrist-mounted SubViewport tablet in VR later!):
#   - Tab 1: Library & Courses (live completion bars & UDC call numbers)
#   - Tab 2: Neighborhoods & Public Study Feed (read & publish live posts
#            synced 1-to-1 with the 2D Desktop App!)
#   - Tab 3: Friends & Accountability Cheers (1-click 🔥 Cheer over iroh P2P!)
#   - Tab 4: Universal Open Passport (`did:key`) & Controls
# =============================================================================

class_name LociHoloTabletUI
extends PanelContainer

signal channel_selected(channel_id: String)
signal post_submitted(channel_id: String, text: String, udc_code: String)
signal cheer_requested(peer_id: String)
signal refresh_requested()
signal closed()

var _active_channel: String = "public"
var _courses_box: VBoxContainer = null
var _channels_row: HBoxContainer = null
var _posts_box: VBoxContainer = null
var _friends_box: VBoxContainer = null
var _passport_lbl: Label = null
var _status_lbl: Label = null
var _post_input: LineEdit = null
var _udc_input: LineEdit = null


func setup_tablet() -> void:
	name = "InWorldHoloTablet"
	set_anchors_preset(Control.PRESET_CENTER)
	offset_left = -410.0
	offset_top = -275.0
	offset_right = 410.0
	offset_bottom = 275.0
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

	# Header bar
	var hdr := HBoxContainer.new()
	var title := Label.new()
	title.text = "✦ Anamnesis Holo-Tablet  ·  2D Library, Neighborhoods & Public Feed"
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	hdr.add_child(title)

	var ref_btn := Button.new()
	ref_btn.text = "Sync Now"
	ref_btn.pressed.connect(func() -> void: refresh_requested.emit())
	hdr.add_child(ref_btn)

	var close_btn := Button.new()
	close_btn.text = "Close [Tab]"
	close_btn.pressed.connect(func() -> void: closed.emit())
	hdr.add_child(close_btn)
	outer.add_child(hdr)

	var tabs := TabContainer.new()
	tabs.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tabs.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	outer.add_child(tabs)

	_build_feed_tab(tabs)
	_build_courses_tab(tabs)
	_build_friends_tab(tabs)
	_build_passport_tab(tabs)

	_status_lbl = Label.new()
	_status_lbl.text = "Synced live with Anamnesis Desktop (127.0.0.1:47291) · Press [Tab] or [ESC] to return to 3D"
	_status_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	outer.add_child(_status_lbl)


func _make_scroll_box(tabs: TabContainer, title: String) -> VBoxContainer:
	var scroll := ScrollContainer.new()
	scroll.name = title
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tabs.add_child(scroll)

	var pad := MarginContainer.new()
	pad.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	pad.add_theme_constant_override("margin_left", 10)
	pad.add_theme_constant_override("margin_top", 10)
	pad.add_theme_constant_override("margin_right", 10)
	pad.add_theme_constant_override("margin_bottom", 10)
	scroll.add_child(pad)

	var box := VBoxContainer.new()
	box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	box.add_theme_constant_override("separation", 8)
	pad.add_child(box)
	return box


func _build_feed_tab(tabs: TabContainer) -> void:
	var root := _make_scroll_box(tabs, "Feed & Neighborhoods")

	var intro := Label.new()
	intro.text = "Switch between your Bluesky-style Public Study Feed & Fluxer/River-style Neighborhood Channels:"
	intro.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	root.add_child(intro)

	_channels_row = HBoxContainer.new()
	_channels_row.add_theme_constant_override("separation", 6)
	root.add_child(_channels_row)

	# Composer row right inside 3D!
	var comp := HBoxContainer.new()
	comp.add_theme_constant_override("separation", 6)
	_post_input = LineEdit.new()
	_post_input.placeholder_text = "Share a German win, study note, or say hi from inside 3D Loci..."
	_post_input.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_post_input.text_submitted.connect(func(_t: String) -> void: _submit_post())
	comp.add_child(_post_input)

	_udc_input = LineEdit.new()
	_udc_input.placeholder_text = "UDC (e.g. 811.112.2)"
	_udc_input.custom_minimum_size = Vector2(145, 0)
	comp.add_child(_udc_input)

	var send_btn := Button.new()
	send_btn.text = "Post"
	send_btn.pressed.connect(_submit_post)
	comp.add_child(send_btn)
	root.add_child(comp)

	root.add_child(HSeparator.new())
	_posts_box = VBoxContainer.new()
	_posts_box.add_theme_constant_override("separation", 8)
	root.add_child(_posts_box)


func _build_courses_tab(tabs: TabContainer) -> void:
	_courses_box = _make_scroll_box(tabs, "Library Courses")
	var empty := Label.new()
	empty.text = "Start Anamnesis Desktop to view your archived offline courses & UDC call numbers here!"
	empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_courses_box.add_child(empty)


func _build_friends_tab(tabs: TabContainer) -> void:
	_friends_box = _make_scroll_box(tabs, "Friends & Cheers")
	var empty := Label.new()
	empty.text = "Pair study partners via Invite Codes in Anamnesis Desktop (Friends & Sync) to cheer them right from 3D!"
	empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_friends_box.add_child(empty)


func _build_passport_tab(tabs: TabContainer) -> void:
	var box := _make_scroll_box(tabs, "Open Passport")
	_passport_lbl = Label.new()
	_passport_lbl.text = (
		"Universal Portable Identity (Ed25519 · W3C did:key)\n\n"
		+ "Start Anamnesis Desktop to view your portable did:key passport.\n\n"
		+ "Controls inside 3D Loci:\n"
		+ "  • WASD / Shift — Walk & Sprint across the 124m Mega-Hexes\n"
		+ "  • E / Controller A — Inspect Courses, Flashcard Totems, Mirror & Echoes\n"
		+ "  • C — Open 360° Avatar Builder Studio (Human / Anthro / Wheelchairs)\n"
		+ "  • V — Toggle 1st-Person <-> 3rd-Person\n"
		+ "  • Tab — Open / Close this In-World 2D Holo-Tablet"
	)
	_passport_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	box.add_child(_passport_lbl)


func _submit_post() -> void:
	if _post_input == null:
		return
	var txt: String = _post_input.text.strip_edges()
	if txt.is_empty():
		return
	var udc: String = _udc_input.text.strip_edges() if _udc_input else ""
	_post_input.text = ""
	post_submitted.emit(_active_channel, txt, udc)
	if _status_lbl:
		_status_lbl.text = "Publishing to %s..." % _active_channel


func set_status_message(msg: String) -> void:
	if _status_lbl:
		_status_lbl.text = msg


func update_courses(courses: Array) -> void:
	if _courses_box == null:
		return
	for c in _courses_box.get_children():
		c.queue_free()
	if courses.is_empty():
		var empty := Label.new()
		empty.text = "No archived courses loaded yet. Archive courses with the Firefox extension or open Anamnesis Desktop!"
		empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_courses_box.add_child(empty)
		return

	for item in courses:
		var title: String = str(item.get("title", "Course"))
		var udc: String = str(item.get("udcCode", "0"))
		var done: int = int(item.get("completedLessons", 0))
		var total: int = int(item.get("lessonsCount", 0))
		var pct: int = int(round((float(done) / float(maxi(1, total))) * 100.0)) if total > 0 else 0

		var row := HBoxContainer.new()
		var lbl := Label.new()
		lbl.text = "[UDC %s]  %s  —  %d / %d lessons (%d%%)" % [udc, title, done, total, pct]
		lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		row.add_child(lbl)
		_courses_box.add_child(row)


func update_friends(friends: Array) -> void:
	if _friends_box == null:
		return
	for c in _friends_box.get_children():
		c.queue_free()
	if friends.is_empty():
		var empty := Label.new()
		empty.text = "No paired friends yet — share your Invite Code in Anamnesis Desktop to see friends & Digital Echoes here!"
		empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		_friends_box.add_child(empty)
		return

	for f in friends:
		var row := HBoxContainer.new()
		var lbl := Label.new()
		lbl.text = "%s  %s  ·  🔥 %d-day streak  ·  %s" % [
			str(f.get("avatarEmoji", "🧭")),
			str(f.get("displayName", "Friend")),
			int(f.get("currentStreak", 0)),
			str(f.get("statusText", "Ready to study")),
		]
		lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		row.add_child(lbl)

		var peer_id: String = str(f.get("peerId", ""))
		if not peer_id.is_empty():
			var btn := Button.new()
			btn.text = "🔥 Cheer"
			btn.pressed.connect(func() -> void: cheer_requested.emit(peer_id))
			row.add_child(btn)
		_friends_box.add_child(row)


func update_social_feed(identity: Dictionary, did_key: String, channels: Array, posts: Array) -> void:
	if _passport_lbl and not did_key.is_empty():
		var dname: String = str(identity.get("displayName", "Learner"))
		var avatar: String = str(identity.get("avatarEmoji", "🧭"))
		_passport_lbl.text = (
			"%s  %s\n\n"
			+ "Universal Open Passport (W3C did:key · Ed25519):\n%s\n\n"
			+ "One portable root identity bridging 2D Desktop, 3D Loci, iroh P2P, Freenet, Reticulum, and AT-Proto-compatible apps.\n\n"
			+ "Controls inside 3D Loci:\n"
			+ "  • WASD / Shift — Walk & Sprint\n"
			+ "  • E / Controller A — Inspect & Study Flashcards\n"
			+ "  • C — 360° Avatar Builder Studio\n"
			+ "  • V — 1st-Person <-> 3rd-Person\n"
			+ "  • Tab — Open / Close this In-World 2D Holo-Tablet"
		) % [avatar, dname, did_key]

	if _channels_row:
		for c in _channels_row.get_children():
			c.queue_free()
		for ch in channels:
			var ch_id: String = str(ch.get("id", "public"))
			var btn := Button.new()
			btn.text = ("★ " + str(ch.get("label", ch_id))) if ch_id == _active_channel else str(ch.get("label", ch_id))
			btn.pressed.connect(func() -> void:
				_active_channel = ch_id
				channel_selected.emit(ch_id)
			)
			_channels_row.add_child(btn)

	if _posts_box:
		for c in _posts_box.get_children():
			c.queue_free()
		if posts.is_empty():
			var empty := Label.new()
			empty.text = "No posts in %s yet — write the first one above and it will appear in your 2D Desktop App too!" % _active_channel
			empty.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
			_posts_box.add_child(empty)
			return

		for p in posts:
			var udc_str: String = str(p.get("udcCode", ""))
			var tag_part: String = ("  [UDC %s]" % udc_str) if not udc_str.is_empty() else ""
			var item := Label.new()
			item.text = "%s %s%s\n%s" % [
				str(p.get("authorAvatar", "🧭")),
				str(p.get("authorName", "Learner")),
				tag_part,
				str(p.get("text", "")),
			]
			item.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
			_posts_box.add_child(item)
			_posts_box.add_child(HSeparator.new())
