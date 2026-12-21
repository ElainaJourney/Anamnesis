# =============================================================================
# npc_dialogue_ui.gd — Non-Blocking Walk-Up Voice & Subtitle HUD for 3D Loci
# =============================================================================
# Leaves ~85% of the viewport completely open and NEVER locks player movement.
# Walk up to any companion (or L-0C1 at the Central Desk) and just talk!
#   - Hands-free VAD microphone loop backed by Anamnesis Desktop's proven
#     native OS recorder (`/api/v1/speech/mic/{start,status,stop}`).
#   - Auto-pauses mic while TTS speaks to prevent echo, then resumes listening.
#   - Frame-accurate viseme lip-sync driver synced to `_tts_player` playback.
#   - `[M]` toggles Mute, `[T]` Push-to-Talk while muted, `[Enter]` opens an
#     optional single-line text box (`[Esc]` returns to 3D look!).
# =============================================================================

class_name LociNpcDialogueUI
extends PanelContainer

signal closed()
signal viseme_changed(character_id: String, viseme: String, weight: float)
signal listening_changed(character_id: String, active: bool)
signal addressee_resolved(character_id: String)
signal text_focus_changed(focused: bool)
signal language_mode_changed(mode: String)

var _all_scenarios: Array = []
var _active_scenario: Dictionary = {}
var _current_character_id: String = ""
var _current_character_name: String = ""
var _current_voice_style: String = "fem"
var _current_scene_id: String = "opening"
var _session_id: String = ""
var _mode: String = "open_practice"
var _preferred_language: String = "auto"   # "auto" | "en" | "de" | ...
var _auto_speak: bool = true
var _llm_enabled: bool = false
var _muted: bool = false
var _ptt_active: bool = false
var _mic_running: bool = false
var _mic_poll_accum: float = 0.0
var _mic_resume_delay: float = 0.0
var _transcribing: bool = false
var _thinking: bool = false
var _was_tts_playing: bool = false
var _nearby_speakers: Array = []

var _tts_player: AudioStreamPlayer = null
var _active_visemes: Array = []
var _viseme_idx: int = 0
var _speaking_char_id: String = ""

var _turn_count: int = 0
var _session_event_logged: bool = false
var _last_utterance: String = ""
var _last_reply: String = ""

var _speaker_lbl: Label = null
var _state_lbl: Label = null
var _subtitle_lbl: Label = null
var _you_lbl: Label = null
var _level_bar: ProgressBar = null
var _mode_btn: Button = null
var _lang_btn: Button = null
var _mute_btn: Button = null
var _type_btn: Button = null
var _debrief_btn: Button = null
var _input_row: HBoxContainer = null
var _input_edit: LineEdit = null
var _send_btn: Button = null


func setup_ui() -> void:
	name = "NpcWalkUpHud"
	set_anchors_preset(Control.PRESET_CENTER_BOTTOM)
	offset_left = -360.0
	offset_top = -172.0
	offset_right = 360.0
	offset_bottom = -18.0
	visible = false

	# Soft translucent dark glass look so the 3D world breathes behind it
	var sb := StyleBoxFlat.new()
	sb.bg_color = Color(0.06, 0.05, 0.12, 0.78)
	sb.border_color = Color(0.09, 0.91, 0.89, 0.45)
	sb.set_border_width_all(1)
	sb.set_corner_radius_all(14)
	add_theme_stylebox_override("panel", sb)

	_tts_player = AudioStreamPlayer.new()
	_tts_player.name = "NpcTtsPlayer"
	add_child(_tts_player)

	var margin := MarginContainer.new()
	margin.add_theme_constant_override("margin_left", 14)
	margin.add_theme_constant_override("margin_top", 10)
	margin.add_theme_constant_override("margin_right", 14)
	margin.add_theme_constant_override("margin_bottom", 10)
	add_child(margin)

	var root := VBoxContainer.new()
	root.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	root.add_theme_constant_override("separation", 6)
	margin.add_child(root)

	# Row 1: Speaker badge + live state + compact pills
	var top := HBoxContainer.new()
	top.add_theme_constant_override("separation", 6)

	_speaker_lbl = Label.new()
	_speaker_lbl.text = "Companion"
	_speaker_lbl.modulate = Color(0.09, 0.91, 0.89)
	top.add_child(_speaker_lbl)

	_state_lbl = Label.new()
	_state_lbl.text = "· Ready"
	_state_lbl.modulate = Color(0.76, 0.80, 0.92, 0.90)
	_state_lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	top.add_child(_state_lbl)

	_lang_btn = Button.new()
	_lang_btn.text = "AUTO"
	_lang_btn.tooltip_text = "Cycle reply language (Auto / EN / DE)"
	_lang_btn.pressed.connect(cycle_preferred_language)
	top.add_child(_lang_btn)

	_mode_btn = Button.new()
	_mode_btn.text = "Open"
	_mode_btn.tooltip_text = "Toggle Open Practice vs Quest Mode"
	_mode_btn.pressed.connect(_toggle_mode)
	top.add_child(_mode_btn)

	_mute_btn = Button.new()
	_mute_btn.text = "🎙 [M]"
	_mute_btn.tooltip_text = "Mute / Unmute walk-up mic [M]"
	_mute_btn.pressed.connect(toggle_mute)
	top.add_child(_mute_btn)

	_type_btn = Button.new()
	_type_btn.text = "⌨ [Enter]"
	_type_btn.tooltip_text = "Optional text input [Enter]"
	_type_btn.pressed.connect(toggle_text_input)
	top.add_child(_type_btn)

	_debrief_btn = Button.new()
	_debrief_btn.text = "✓"
	_debrief_btn.tooltip_text = "Get session debrief"
	_debrief_btn.pressed.connect(_request_debrief)
	top.add_child(_debrief_btn)
	root.add_child(top)

	# Row 2: Slim glowing mic level bar
	_level_bar = ProgressBar.new()
	_level_bar.min_value = 0.0
	_level_bar.max_value = 1.0
	_level_bar.value = 0.0
	_level_bar.show_percentage = false
	_level_bar.custom_minimum_size = Vector2(0, 4)
	root.add_child(_level_bar)

	# Row 3: Compact live subtitle (NPC line + faint player echo)
	_subtitle_lbl = Label.new()
	_subtitle_lbl.text = ""
	_subtitle_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_subtitle_lbl.max_lines_visible = 3
	_subtitle_lbl.modulate = Color(0.95, 0.97, 1.0)
	root.add_child(_subtitle_lbl)

	_you_lbl = Label.new()
	_you_lbl.text = ""
	_you_lbl.visible = false
	_you_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_you_lbl.max_lines_visible = 1
	_you_lbl.modulate = Color(0.96, 0.45, 0.78, 0.88)
	root.add_child(_you_lbl)

	# Row 4: Optional single-line text bar (hidden until [Enter] or click)
	_input_row = HBoxContainer.new()
	_input_row.visible = false
	_input_row.add_theme_constant_override("separation", 6)

	_input_edit = LineEdit.new()
	_input_edit.placeholder_text = "Type a message (Enter to send, Esc to look around)…"
	_input_edit.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_input_edit.text_submitted.connect(func(_txt: String) -> void: _submit_text_turn())
	_input_edit.focus_entered.connect(func() -> void: text_focus_changed.emit(true))
	_input_edit.focus_exited.connect(func() -> void: text_focus_changed.emit(false))
	_input_row.add_child(_input_edit)

	_send_btn = Button.new()
	_send_btn.text = "Send"
	_send_btn.pressed.connect(_submit_text_turn)
	_input_row.add_child(_send_btn)
	root.add_child(_input_row)


func _process(delta: float) -> void:
	# 1. Real-time viseme lip-sync driver synced to `_tts_player` playback clock
	var tts_playing: bool = _tts_player != null and _tts_player.playing
	if tts_playing and not _active_visemes.is_empty():
		var pos: float = _tts_player.get_playback_position()
		while _viseme_idx + 1 < _active_visemes.size():
			var nxt: Dictionary = _active_visemes[_viseme_idx + 1]
			if float(nxt.get("tSec", 0.0)) <= pos:
				_viseme_idx += 1
			else:
				break
		var cur: Dictionary = _active_visemes[_viseme_idx]
		viseme_changed.emit(
			_speaking_char_id,
			str(cur.get("viseme", "sil")),
			float(cur.get("weight", 0.0))
		)
	elif _was_tts_playing and not tts_playing:
		viseme_changed.emit(_speaking_char_id, "sil", 0.0)
		_active_visemes.clear()
		_viseme_idx = 0
		_mic_resume_delay = 0.28
		if visible and not _muted:
			_set_state_text("Listening…")
	_was_tts_playing = tts_playing

	# 2. Hands-free walk-up bridge mic loop (auto-paused during TTS & thinking to prevent echo)
	if not visible or not Anamnesis.is_connected_to_bridge:
		if _mic_running:
			_stop_bridge_mic_quiet()
		return

	if _mic_resume_delay > 0.0:
		_mic_resume_delay = maxf(0.0, _mic_resume_delay - delta)

	var want_listen: bool = (
		(not _muted or _ptt_active)
		and not tts_playing
		and not _thinking
		and not _transcribing
		and _mic_resume_delay <= 0.0
		and not is_typing_focused()
	)

	if want_listen and not _mic_running:
		_start_bridge_mic()
	elif not want_listen and _mic_running and not _ptt_active:
		_stop_bridge_mic_quiet()

	if _mic_running:
		_mic_poll_accum += delta
		if _mic_poll_accum >= 0.18:
			_mic_poll_accum = 0.0
			Anamnesis.poll_bridge_mic_status()


func set_scenarios(scenarios: Array, llm_enabled: bool) -> void:
	_all_scenarios = scenarios
	_llm_enabled = llm_enabled
	if not _current_character_id.is_empty():
		_pick_best_scenario_for_current()


func set_nearby_speakers(speakers: Array) -> void:
	_nearby_speakers = speakers


func set_preferred_language(mode: String) -> void:
	var m: String = mode.to_lower().strip_edges()
	if m not in ["auto", "en", "de"]:
		m = "auto"
	var changed: bool = (m != _preferred_language)
	_preferred_language = m
	if _lang_btn != null:
		_lang_btn.text = m.to_upper()
	_set_state_text("Voice: %s" % m.to_upper())
	if changed:
		language_mode_changed.emit(m)


func get_preferred_language() -> String:
	return _preferred_language


func cycle_preferred_language() -> void:
	var order: Array[String] = ["auto", "en", "de"]
	var idx: int = order.find(_preferred_language)
	var next_mode: String = order[(idx + 1) % order.size()]
	set_preferred_language(next_mode)


func is_typing_focused() -> bool:
	return visible and _input_row != null and _input_row.visible and _input_edit != null and _input_edit.has_focus()


func has_active_speaker() -> bool:
	return visible and not _current_character_id.is_empty()


func get_active_character_id() -> String:
	return _current_character_id


func focus_speaker(info: Dictionary, speak_greeting: bool = false) -> void:
	var next_id: String = str(info.get("character_id", ""))
	if next_id.is_empty():
		return
	var changed: bool = (next_id != _current_character_id) or not visible
	if changed and not _current_character_id.is_empty():
		listening_changed.emit(_current_character_id, false)

	_current_character_id = next_id
	_current_character_name = str(info.get("character_name", next_id.capitalize()))
	_current_voice_style = str(info.get("voice_style", "fem"))
	_speaker_lbl.text = _current_character_name
	visible = true

	if changed:
		_pick_best_scenario_for_current(str(info.get("default_scenario_id", "")))
		_session_id = "godot-%s-%d" % [_current_character_id, int(Time.get_unix_time_from_system())]
		_turn_count = 0
		_session_event_logged = false
		var is_bot: bool = bool(info.get("is_desk_bot", false))
		_mode = "open_practice" if is_bot else "open_practice"
		_mode_btn.text = "Open"
		_you_lbl.visible = false
		if not Anamnesis.is_connected_to_bridge:
			_subtitle_lbl.text = "Start Anamnesis Desktop to chat live with %s." % _current_character_name
			_set_state_text("Offline")
		elif speak_greeting:
			var greet: String = _pick_opening_line(is_bot)
			_subtitle_lbl.text = greet
			_last_reply = greet
			if _auto_speak:
				_speaking_char_id = _current_character_id
				Anamnesis.synthesize_speech(greet, _preferred_language, _current_voice_style, _current_character_id)
			_set_state_text("Listening…" if not _muted else "Muted [M]")
		else:
			if _subtitle_lbl.text.is_empty() or changed:
				_subtitle_lbl.text = "Walk-up voice active — just speak, or press [Enter] to type."
			_set_state_text("Listening…" if not _muted else "Muted [M]")
		listening_changed.emit(_current_character_id, not _muted)


func dismiss_hud() -> void:
	if _mic_running:
		_stop_bridge_mic_quiet()
	if not _current_character_id.is_empty():
		listening_changed.emit(_current_character_id, false)
	if _tts_player != null and _tts_player.playing:
		_tts_player.stop()
	viseme_changed.emit(_speaking_char_id, "sil", 0.0)
	if _input_row != null:
		_input_row.visible = false
	if _input_edit != null and _input_edit.has_focus():
		_input_edit.release_focus()
	visible = false
	_current_character_id = ""
	text_focus_changed.emit(false)
	closed.emit()


func toggle_mute() -> void:
	_muted = not _muted
	_mute_btn.text = "🔇 [M]" if _muted else "🎙 [M]"
	if _muted and _mic_running:
		_stop_bridge_mic_quiet()
	listening_changed.emit(_current_character_id, not _muted and visible)
	_set_state_text("Muted [M]" if _muted else "Listening…")


func set_ptt_pressed(pressed: bool) -> void:
	if not visible or not Anamnesis.is_connected_to_bridge:
		return
	if pressed and not _ptt_active:
		_ptt_active = true
		_start_bridge_mic()
	elif not pressed and _ptt_active:
		_ptt_active = false
		if _mic_running:
			_stop_and_transcribe_bridge_mic()


func toggle_text_input() -> void:
	if not visible or _input_row == null:
		return
	if _input_row.visible and _input_edit.has_focus():
		cancel_text_input()
		return
	_input_row.visible = true
	_input_edit.grab_focus()
	if _mic_running:
		_stop_bridge_mic_quiet()
	_set_state_text("Typing… [Esc] back")


func cancel_text_input() -> void:
	if _input_edit != null and _input_edit.has_focus():
		_input_edit.release_focus()
	if _input_row != null:
		_input_row.visible = false
	text_focus_changed.emit(false)
	_set_state_text("Listening…" if not _muted else "Muted [M]")


func handle_mic_status(status: Dictionary) -> void:
	if _level_bar != null:
		_level_bar.value = float(status.get("level", 0.0))
	if not _mic_running:
		return
	if bool(status.get("speechDetected", false)):
		_set_state_text("Hearing you…")
	if bool(status.get("shouldAutoStop", false)) and not _ptt_active:
		_stop_and_transcribe_bridge_mic()


func handle_mic_transcribed(result: Dictionary) -> void:
	_transcribing = false
	var tx: String = str(result.get("transcript", "")).strip_edges()
	var addressed: String = str(result.get("addressedCharacterId", ""))
	if not addressed.is_empty() and addressed != _current_character_id:
		addressee_resolved.emit(addressed)
	if tx.is_empty():
		if bool(result.get("needsSttInstall", false)):
			_set_state_text("Whisper not installed")
		else:
			_set_state_text("Listening…" if not _muted else "Muted [M]")
		_mic_resume_delay = 0.35
		return
	var det_lang: String = str(result.get("detectedLanguage", ""))
	_send_utterance(tx, det_lang)


func handle_turn_response(turn: Dictionary, tts_b64: String, visemes: Array = []) -> void:
	_thinking = false
	if _send_btn != null:
		_send_btn.disabled = false
	var addressed: String = str(turn.get("addressedCharacterId", ""))
	if not addressed.is_empty() and addressed != _current_character_id:
		addressee_resolved.emit(addressed)

	var engine_lbl: String = str(turn.get("engineLabel", ""))
	var reply_txt: String = str(turn.get("reply", ""))
	var next_scene: String = str(turn.get("nextScene", ""))
	var kind: String = str(turn.get("kind", ""))

	if kind == "directAnchor" and not next_scene.is_empty():
		_advance_to_scene(next_scene, engine_lbl)
	elif not reply_txt.is_empty():
		_last_reply = reply_txt
		_subtitle_lbl.text = reply_txt
		if _auto_speak and not tts_b64.is_empty():
			play_wav_base64(tts_b64, visemes, _current_character_id)
		elif _auto_speak and Anamnesis.is_connected_to_bridge:
			_speaking_char_id = _current_character_id
			Anamnesis.synthesize_speech(reply_txt, _preferred_language, _current_voice_style, _current_character_id)
		if not next_scene.is_empty():
			_current_scene_id = next_scene
			if next_scene == "end":
				_log_practice_event()
	else:
		_subtitle_lbl.text = "Try saying that another way or press ✓ for notes."

	_set_state_text("Speaking…" if (_tts_player != null and _tts_player.playing) else engine_lbl)


func handle_debrief_response(debrief: Dictionary) -> void:
	var summary: String = str(debrief.get("summary", ""))
	var notes: Array = debrief.get("coachingNotes", [])
	var msg: String = summary
	if not notes.is_empty():
		msg += "  →  " + "; ".join(PackedStringArray(notes))
	_subtitle_lbl.text = msg
	_set_state_text("Debrief saved")
	_log_practice_event()


func handle_tts_ready(audio_b64: String, engine: String, visemes: Array = []) -> void:
	if not audio_b64.is_empty():
		play_wav_base64(audio_b64, visemes, _current_character_id)
		_set_state_text("Speaking · %s" % engine)


func handle_stt_ready(transcript: String, _engine: String) -> void:
	var clean: String = transcript.strip_edges()
	if not clean.is_empty():
		_send_utterance(clean, "")


func _pick_best_scenario_for_current(prefer_id: String = "") -> void:
	var chosen: Dictionary = {}
	for sc_var in _all_scenarios:
		if not (sc_var is Dictionary):
			continue
		var sc: Dictionary = sc_var
		if not prefer_id.is_empty() and str(sc.get("id", "")) == prefer_id:
			chosen = sc
			break
		if str(sc.get("characterId", "")).to_lower() == _current_character_id.to_lower() and chosen.is_empty():
			chosen = sc
	if chosen.is_empty() and not _all_scenarios.is_empty() and _all_scenarios[0] is Dictionary:
		chosen = _all_scenarios[0]
	_active_scenario = chosen
	if not chosen.is_empty():
		var act: Dictionary = chosen.get("activity", {})
		var scenes: Array = act.get("scenes", [])
		if not scenes.is_empty() and scenes[0] is Dictionary:
			_current_scene_id = str(scenes[0].get("id", "opening"))


func _pick_opening_line(is_bot: bool) -> String:
	if is_bot:
		if _preferred_language == "de":
			return "Hallo! Ich bin L-0C1. Frag mich etwas auf Deutsch oder Englisch!"
		return "Hi! I'm L-0C1 at the desk. Just talk—or flip the language switch beside me!"
	if not _active_scenario.is_empty():
		var act: Dictionary = _active_scenario.get("activity", {})
		var scenes: Array = act.get("scenes", [])
		if not scenes.is_empty() and scenes[0] is Dictionary:
			var l: String = str(scenes[0].get("line", ""))
			if not l.is_empty():
				return l
	return "Hey! Go ahead and say whatever is on your mind."


func _toggle_mode() -> void:
	if _mode == "quest_railroad":
		_mode = "open_practice"
		_mode_btn.text = "Open"
	else:
		_mode = "quest_railroad"
		_mode_btn.text = "Quest"
	_set_state_text("Mode: %s" % _mode_btn.text)


func _submit_text_turn() -> void:
	var txt: String = _input_edit.text.strip_edges()
	if txt.is_empty():
		cancel_text_input()
		return
	_input_edit.text = ""
	cancel_text_input()
	_send_utterance(txt, "")


func _send_utterance(txt: String, detected_lang: String) -> void:
	if not Anamnesis.is_connected_to_bridge:
		_set_state_text("Desktop bridge offline")
		return
	_last_utterance = txt
	_turn_count += 1
	_you_lbl.text = "You: %s" % txt
	_you_lbl.visible = true
	_thinking = true
	if _send_btn != null:
		_send_btn.disabled = true
	_set_state_text("Thinking…")

	var act: Dictionary = _active_scenario.get("activity", {})
	var scenes: Array = act.get("scenes", [])
	var cur_scene: Dictionary = {}
	var valid_ids: Array = []
	for s_var in scenes:
		if not (s_var is Dictionary):
			continue
		var s: Dictionary = s_var
		valid_ids.append(str(s.get("id", "")))
		if str(s.get("id", "")) == _current_scene_id:
			cur_scene = s

	var lang_to_send: String = _preferred_language
	if lang_to_send == "auto" and not detected_lang.is_empty():
		lang_to_send = detected_lang

	var payload: Dictionary = {
		"sessionId": _session_id,
		"mode": _mode,
		"activityId": str(_active_scenario.get("id", "freeform-" + _current_character_id)),
		"characterId": _current_character_id,
		"characterSummary": str(_active_scenario.get("characterSummary", "Warm library study companion.")),
		"subjectUdc": str(_active_scenario.get("udcCode", "")),
		"vocabLevel": _active_scenario.get("level", ""),
		"allowedConcepts": _active_scenario.get("concepts", []),
		"currentSceneId": _current_scene_id,
		"currentLine": str(cur_scene.get("line", "")),
		"anchors": cur_scene.get("anchors", []),
		"bridges": _active_scenario.get("bridges", []),
		"validSceneIds": valid_ids,
		"utterance": txt,
		"synthesizeVoice": _auto_speak,
		"language": lang_to_send,
		"preferredLanguage": _preferred_language,
		"voiceStyle": _current_voice_style,
		"nearbyCharacters": _nearby_speakers,
		"currentTargetId": _current_character_id,
	}
	Anamnesis.send_dialogue_turn(payload)


func _advance_to_scene(next_id: String, badge: String) -> void:
	_current_scene_id = next_id
	var act: Dictionary = _active_scenario.get("activity", {})
	var scenes: Array = act.get("scenes", [])
	for s_var in scenes:
		if not (s_var is Dictionary):
			continue
		var s: Dictionary = s_var
		if str(s.get("id", "")) == next_id:
			if str(s.get("kind", "")) == "end":
				_subtitle_lbl.text = "Scene complete! Press ✓ for coaching notes."
				_log_practice_event()
			else:
				var line: String = str(s.get("line", ""))
				if not line.is_empty():
					_subtitle_lbl.text = line
					if _auto_speak and Anamnesis.is_connected_to_bridge:
						_speaking_char_id = _current_character_id
						Anamnesis.synthesize_speech(line, _preferred_language, _current_voice_style, _current_character_id)
			_set_state_text(badge)
			return


func _request_debrief() -> void:
	if not Anamnesis.is_connected_to_bridge or _session_id.is_empty():
		return
	_set_state_text("Building debrief…")
	Anamnesis.fetch_dialogue_debrief({
		"sessionId": _session_id,
		"targetConcepts": _active_scenario.get("concepts", []),
		"flaggedGaps": [],
		"subjectUdc": str(_active_scenario.get("udcCode", "")),
		"vocabLevel": str(_active_scenario.get("level", "")),
	})


func _log_practice_event() -> void:
	if _session_event_logged or not Anamnesis.is_connected_to_bridge:
		return
	_session_event_logged = true
	var cid: String = str(_active_scenario.get("courseId", "loci-world"))
	if cid.is_empty():
		cid = "loci-world"
	var lid: String = str(_active_scenario.get("lessonId", _active_scenario.get("id", "")))
	Anamnesis.record_learning_event(
		"practiced",
		"dialogue",
		{
			"courseId": cid,
			"lessonId": lid,
			"itemId": _session_id,
			"platform": "godot",
			"title": "%s (3D Loci Voice)" % _current_character_name,
		},
		[],
		{"durationSec": max(15, _turn_count * 12), "graded": false},
		"godot_dialogue:" + _session_id
	)


func _start_bridge_mic() -> void:
	if not Anamnesis.is_connected_to_bridge or _mic_running:
		return
	_mic_running = true
	_mic_poll_accum = 0.0
	_set_state_text("Listening…")
	Anamnesis.start_bridge_mic(true)


func _stop_bridge_mic_quiet() -> void:
	if not _mic_running:
		return
	_mic_running = false
	if _level_bar != null:
		_level_bar.value = 0.0
	if Anamnesis.is_connected_to_bridge:
		Anamnesis.cancel_bridge_mic()


func _stop_and_transcribe_bridge_mic() -> void:
	if not _mic_running:
		return
	_mic_running = false
	_transcribing = true
	if _level_bar != null:
		_level_bar.value = 0.0
	_set_state_text("Transcribing…")
	var hints: Array = _active_scenario.get("concepts", [])
	Anamnesis.stop_and_transcribe_bridge_mic({
		"language": _preferred_language,
		"expectedPhrases": hints,
		"nearbyCharacters": _nearby_speakers,
		"currentTargetId": _current_character_id,
	})


func _set_state_text(txt: String) -> void:
	if _state_lbl != null:
		_state_lbl.text = "· " + txt


func play_wav_base64(wav_b64: String, visemes: Array = [], char_id: String = "") -> void:
	var raw: PackedByteArray = Marshalls.base64_to_raw(wav_b64)
	var stream: AudioStreamWAV = _decode_wav_to_stream(raw)
	if stream != null and _tts_player != null:
		_speaking_char_id = char_id if not char_id.is_empty() else _current_character_id
		_active_visemes = visemes.duplicate()
		_viseme_idx = 0
		_tts_player.stream = stream
		_tts_player.play()
		_was_tts_playing = true
		_set_state_text("Speaking…")


func _decode_wav_to_stream(bytes: PackedByteArray) -> AudioStreamWAV:
	if bytes.size() < 44:
		return null
	if bytes.slice(0, 4).get_string_from_ascii() != "RIFF":
		return null
	var offset: int = 12
	var sample_rate: int = 22050
	var channels: int = 1
	var bits: int = 16
	var pcm_data := PackedByteArray()
	while offset + 8 <= bytes.size():
		var chunk_id: String = bytes.slice(offset, offset + 4).get_string_from_ascii()
		var chunk_size: int = bytes.decode_u32(offset + 4)
		var data_start: int = offset + 8
		var data_end: int = mini(bytes.size(), data_start + chunk_size)
		if chunk_id == "fmt " and chunk_size >= 16:
			channels = bytes.decode_u16(data_start + 2)
			sample_rate = bytes.decode_u32(data_start + 4)
			bits = bytes.decode_u16(data_start + 14)
		elif chunk_id == "data":
			pcm_data = bytes.slice(data_start, data_end)
			break
		offset = data_start + chunk_size + (chunk_size & 1)
	if pcm_data.is_empty():
		return null
	var wav := AudioStreamWAV.new()
	wav.mix_rate = sample_rate
	wav.stereo = (channels >= 2)
	wav.format = AudioStreamWAV.FORMAT_16_BITS if bits == 16 else AudioStreamWAV.FORMAT_8_BITS
	wav.data = pcm_data
	return wav
