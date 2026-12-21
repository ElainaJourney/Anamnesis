# =============================================================================
# anamnesis_sdk.gd — Official Godot 4 SDK for Anamnesis & the World of Loci
# =============================================================================
# Drop this script into any Godot 4 project (Desktop, Meta Quest OpenXR, or
# Valve Steam Frame OpenXR) and register it as an Autoload Singleton named
# `Anamnesis` (Project -> Project Settings -> Autoload).
#
# What this gives your Godot game immediately:
#   1. Live unified streaks & due flashcard counts across the Firefox Extension,
#      Tauri Desktop App, and your Godot game (`fetch_summary()`).
#   2. Direct access to the human-authored `world/loci/` Obsidian vault
#      (characters, locations, spatial anchors, dialogue, story beats) via
#      `fetch_loci_world()`.
#   3. One-line recording of SPEC v1.1 `LearningEvent`s (`record_fsrs_review()`,
#      `record_learning_event()`) straight into `state/events.jsonl` so playing
#      inside Loci updates your real FSRS review schedule and daily streak!
#
# Standalone VR Headsets (Meta Quest / Valve Steam Frame):
#   - On Desktop or when tethered/running beside the desktop app, the default
#     `http://127.0.0.1:47291` bridge works with zero configuration.
#   - On a standalone headset on your home Wi-Fi or Tailscale, set `bridge_url`
#     to your Homelab / Desktop LAN address (e.g. `http://192.168.1.50:47291`).
#   - Later, when `anamnesis-core` is compiled as a native Godot GDExtension
#     (`.so` for Android ARM64 Quest & Linux ARM64 Steam Frame), this SDK can
#     fall back to direct offline disk reads/writes with zero code changes in
#     your game scenes!
# =============================================================================

class_name AnamnesisSDK
extends Node

## Base URL of the Anamnesis Companion Bridge (SPEC.md Section 4).
## Defaults to localhost on port 47291.
@export var bridge_url: String = "http://127.0.0.1:47291"

## Identifier stored in each `LearningEvent.client` field so you can tell which
## surface (desktop, quest-vr, steam-frame, etc.) logged the study event.
@export var client_name: String = "anamnesis-godot"

## Automatically check whether the Anamnesis bridge is reachable on startup.
@export var auto_ping_on_ready: bool = true

# --- Signals emitted to your Godot UI / NPC / VR scripts ---------------------

## Emitted after `ping()` succeeds.
signal connected(app_version: String, archive_root: String)

## Emitted after `fetch_summary()` returns live streaks + FSRS due card count.
## `summary` keys: currentStreak, longestStreak, activeDaysCount, studiedToday,
## todayEvents, completedLessonsCount, quizCount, averageQuizScore, totalEvents.
signal summary_loaded(summary: Dictionary, due_cards_count: int)

## Emitted after `fetch_loci_world()` loads human-authored Loci vault data.
## `world` keys: characters (Array), locations (Array), storyBeats (Array).
signal loci_loaded(world: Dictionary)

## Emitted after `fetch_friends()` loads paired friends' streaks & progress
## (used to render Progress-Resonance Digital Echoes on shared UDC tiles!).
signal friends_loaded(friends: Array)

## Emitted after `send_cheer()` delivers an accountability cheer to a friend.
signal cheer_sent(to_peer_id: String)

## Emitted after `fetch_social_posts()` loads the Public Study Feed & Neighborhood Channels.
signal social_posts_loaded(identity: Dictionary, did_key: String, channels: Array, posts: Array)

## Emitted after `create_social_post()` publishes a post from inside 3D Loci.
signal social_post_created(post: Dictionary)

## Emitted after `fetch_study_data()` returns archived courses (with UDC codes)
## and due FSRS flashcards/quiz items for 3D Course Screens & Hex Totems.
signal study_data_loaded(courses: Array, cards: Array)

## Emitted after `fetch_arcade_data()` loads the Starlight Arcade catalog & card pool.
signal arcade_loaded(catalog: Dictionary, cards: Array)

## Emitted after `fetch_cartography()` loads the unified 2D/3D Hex Honeycomb map.
signal cartography_loaded(cartography: Dictionary)

## Emitted after `fetch_plugins()` returns installed & available on-demand tool plugins.
signal plugins_loaded(installed_plugins: Array, catalog: Array)

## Emitted after `fetch_dialogue_scenarios()` returns unified Vault & Course practice scenarios.
signal dialogue_scenarios_loaded(scenarios: Array, llm_enabled: bool)

## Emitted after `send_dialogue_turn()` returns the NPC's reply + optional base64 WAV speech + visemes.
signal dialogue_turn_completed(turn: Dictionary, tts_audio_base64: String, visemes: Array)

## Emitted after `fetch_dialogue_debrief()` returns session coaching & cited teacher clips.
signal dialogue_debrief_loaded(debrief: Dictionary)

## Emitted after `synthesize_speech()` returns synthesized WAV base64 audio + visemes.
signal speech_tts_ready(audio_base64: String, engine: String, visemes: Array)

## Emitted after `transcribe_speech()` returns transcribed learner speech.
signal speech_stt_ready(transcript: String, engine: String)

## Emitted after `poll_bridge_mic_status()` checks Desktop's native microphone VAD.
signal mic_status_updated(status: Dictionary)

## Emitted after `stop_and_transcribe_bridge_mic()` returns transcript + language + addressee.
signal mic_utterance_transcribed(result: Dictionary)

## Emitted after `record_learning_event()` is persisted to `state/events.jsonl`.
signal event_recorded(accepted_ids: Array)

## Emitted whenever the bridge is unreachable or returns an error.
signal bridge_error(endpoint: String, message: String)

## Cached connection state for quick checks from game scripts.
var is_connected_to_bridge: bool = false
var last_app_version: String = ""
var last_archive_root: String = ""


func _ready() -> void:
	if auto_ping_on_ready:
		ping()


# =============================================================================
# 1. Public API — Bridge Health, Streaks, Loci Vault & Event Logging
# =============================================================================

## Check if the Anamnesis Desktop App (or Homelab server) is reachable.
func ping() -> void:
	_send_json_request("/api/v1/ping", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		is_connected_to_bridge = true
		last_app_version = str(data.get("appVersion", ""))
		last_archive_root = str(data.get("archiveRoot", ""))
		connected.emit(last_app_version, last_archive_root)
	)


## Fetch unified streaks, lesson completion counts, and FSRS due cards count.
func fetch_summary() -> void:
	_send_json_request("/api/v1/summary", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var summary: Dictionary = data.get("summary", {})
		var due_cards: int = int(data.get("dueCardsCount", 0))
		summary_loaded.emit(summary, due_cards)
	)


## Fetch human-authored Loci characters, locations, anchors, and story beats
## parsed from `world/loci/` Markdown + YAML frontmatter.
func fetch_loci_world() -> void:
	_send_json_request("/api/v1/loci", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var world: Dictionary = data.get("world", {})
		loci_loaded.emit(world)
	)


## Fetch paired friends' streak & progress snapshots from the Desktop App so
## Loci can materialize them as Progress-Resonance Digital Echoes on shared tiles.
func fetch_friends() -> void:
	_send_json_request("/api/v1/sidebar", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var friends: Array = data.get("friends", [])
		friends_loaded.emit(friends)
	)


## Fetch archived courses (with open UDC codes & progress) and due FSRS flashcards
## from the Desktop App so Loci can populate Library Course Screens & Hex Totems!
func fetch_study_data() -> void:
	_send_json_request("/api/v1/practice", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var courses: Array = data.get("courses", [])
		var cards: Array = data.get("cards", [])
		study_data_loaded.emit(courses, cards)
	)


## Fetch the cross-ecosystem Starlight Arcade catalog & live flashcard pool.
func fetch_arcade_data(udc_wing: String = "", limit: int = 36) -> void:
	var params: PackedStringArray = PackedStringArray()
	if not udc_wing.strip_edges().is_empty():
		params.append("wing=" + udc_wing.strip_edges().uri_encode())
	params.append("limit=" + str(clampi(limit, 4, 60)))
	var endpoint: String = "/api/v1/arcade?" + "&".join(params)
	_send_json_request(endpoint, HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var catalog: Dictionary = data.get("catalog", {})
		var cards: Array = data.get("cards", [])
		arcade_loaded.emit(catalog, cards)
	)


## Fetch the canonical unified 2D/3D Hex Honeycomb Concept Cartography map so Godot
## renders the exact same `(hexQ, hexR)` tiles & `lessonsAway` materialization as Desktop!
func fetch_cartography() -> void:
	_send_json_request("/api/v1/cartography", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var cart: Dictionary = data.get("cartography", {})
		cartography_loaded.emit(cart)
	)


## Send a 1-click accountability cheer to a paired friend (delivered over iroh P2P
## automatically if their Desktop App is online!).
func send_cheer(to_peer_id: String, emoji: String = "🔥", message: String = "Met your echo in Loci — keep going!") -> void:
	var body: Dictionary = {
		"toPeerId": to_peer_id,
		"emoji": emoji,
		"message": message,
	}
	_send_json_request("/api/v1/social/cheer", HTTPClient.METHOD_POST, body, func(_data: Dictionary) -> void:
		cheer_sent.emit(to_peer_id)
	)


## Fetch the Public Study Feed & Neighborhood Channels from `127.0.0.1:47291`.
func fetch_social_posts(channel: String = "public") -> void:
	var q: String = ""
	if not channel.strip_edges().is_empty():
		q = "?channel=" + channel.strip_edges().replace("#", "%23").replace(" ", "%20")
	_send_json_request("/api/v1/social/posts" + q, HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var identity: Dictionary = data.get("identity", {})
		var did_key: String = str(data.get("didKey", ""))
		var channels: Array = data.get("channels", [])
		var posts: Array = data.get("posts", [])
		social_posts_loaded.emit(identity, did_key, channels, posts)
	)


## Publish a new Public Feed post or Neighborhood Channel message directly from 3D Loci!
func create_social_post(channel: String, text: String, udc_code: String = "") -> void:
	var body: Dictionary = {
		"channel": channel,
		"text": text,
		"udcCode": udc_code,
	}
	_send_json_request("/api/v1/social/posts", HTTPClient.METHOD_POST, body, func(data: Dictionary) -> void:
		var post: Dictionary = data.get("post", {})
		social_post_created.emit(post)
	)


## Fetch installed & available on-demand tool plugins (`SPEC.md` Section 9).
func fetch_plugins() -> void:
	_send_json_request("/api/v1/plugins", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var reg: Dictionary = data.get("registry", {})
		var installed_list: Array = reg.get("installed", [])
		var catalog_list: Array = reg.get("catalog", [])
		plugins_loaded.emit(installed_list, catalog_list)
	)


## Fetch Vault & active course-anchored conversation practice scenarios.
func fetch_dialogue_scenarios() -> void:
	_send_json_request("/api/v1/dialogue/scenarios", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var list: Array = data.get("scenarios", [])
		var llm_on: bool = bool(data.get("llmEnabled", false))
		dialogue_scenarios_loaded.emit(list, llm_on)
	, 20.0)


## Send one free-typed or spoken learner turn to a 3D Loci companion.
func send_dialogue_turn(payload: Dictionary) -> void:
	_send_json_request("/api/v1/dialogue/turn", HTTPClient.METHOD_POST, payload, func(data: Dictionary) -> void:
		var turn: Dictionary = data.get("turn", {})
		var tts_b64: String = str(data.get("ttsAudioBase64", ""))
		var visemes: Array = data.get("visemes", [])
		if data.has("addressedCharacterId"):
			turn["addressedCharacterId"] = str(data.get("addressedCharacterId", ""))
		if data.has("detectedLanguage"):
			turn["detectedLanguage"] = str(data.get("detectedLanguage", ""))
		dialogue_turn_completed.emit(turn, tts_b64, visemes)
	, 45.0)


## Request a post-session coaching debrief + cited teacher clips.
func fetch_dialogue_debrief(payload: Dictionary) -> void:
	_send_json_request("/api/v1/dialogue/debrief", HTTPClient.METHOD_POST, payload, func(data: Dictionary) -> void:
		var debrief: Dictionary = data.get("debrief", {})
		dialogue_debrief_loaded.emit(debrief)
	, 45.0)


## Synthesize spoken dialogue audio (local neural TTS -> OS voice fallback) as base64 WAV + visemes.
func synthesize_speech(text: String, language: String = "auto", voice_style: String = "fem", character_id: String = "") -> void:
	var body: Dictionary = {
		"text": text,
		"language": language,
		"voiceStyle": voice_style,
		"characterId": character_id,
	}
	_send_json_request("/api/v1/speech/tts", HTTPClient.METHOD_POST, body, func(data: Dictionary) -> void:
		var b64: String = str(data.get("audioBase64", ""))
		var eng: String = str(data.get("engine", ""))
		var visemes: Array = data.get("visemes", [])
		speech_tts_ready.emit(b64, eng, visemes)
	, 30.0)


## Start Desktop's proven cross-OS native microphone capture for hands-free walk-up talk.
func start_bridge_mic(include_preroll: bool = true) -> void:
	_send_json_request("/api/v1/speech/mic/start", HTTPClient.METHOD_POST, {"includePreroll": include_preroll}, func(_data: Dictionary) -> void:
		pass
	, 8.0)


## Poll Desktop's live microphone VAD / level status.
func poll_bridge_mic_status() -> void:
	_send_json_request("/api/v1/speech/mic/status", HTTPClient.METHOD_GET, {}, func(data: Dictionary) -> void:
		var st: Dictionary = data.get("status", {})
		mic_status_updated.emit(st)
	, 6.0)


## Stop Desktop's native microphone recording, transcribe via local Whisper, and detect language/addressee.
func stop_and_transcribe_bridge_mic(payload: Dictionary = {}) -> void:
	_send_json_request("/api/v1/speech/mic/stop", HTTPClient.METHOD_POST, payload, func(data: Dictionary) -> void:
		mic_utterance_transcribed.emit(data)
	, 45.0)


## Quietly stop Desktop's native microphone recording without running Whisper transcription.
func cancel_bridge_mic() -> void:
	_send_json_request("/api/v1/speech/mic/stop", HTTPClient.METHOD_POST, {"transcribe": false}, func(_data: Dictionary) -> void:
		pass
	, 8.0)


## Transcribe a recorded 16-bit PCM WAV clip (base64) using local offline Whisper.
func transcribe_speech(wav_base64: String, language: String = "en", expected_phrases: Array = []) -> void:
	var body: Dictionary = {
		"wavBase64": wav_base64,
		"language": language,
		"expectedPhrases": expected_phrases,
	}
	_send_json_request("/api/v1/speech/stt", HTTPClient.METHOD_POST, body, func(data: Dictionary) -> void:
		var tx: String = str(data.get("transcript", ""))
		var eng: String = str(data.get("engine", ""))
		speech_stt_ready.emit(tx, eng)
	, 45.0)


## Convenience helper for in-world FSRS flashcards (e.g. talking to Marta at
## the bakery or grabbing a floating vocabulary object in VR!).
##
## `fsrs_rating`:
##   1 = Again (forgot)
##   2 = Hard
##   3 = Good
##   4 = Easy
func record_fsrs_review(
	item_id: String,
	concept: String,
	fsrs_rating: int,
	course_id: String = "loci-world",
	title: String = "",
	modality: String = "spatial"
) -> void:
	var clamped_rating: int = clampi(fsrs_rating, 1, 4)
	var outcome: String = "incorrect" if clamped_rating == 1 else "correct"

	var target: Dictionary = {
		"courseId": course_id,
		"itemId": item_id,
		"platform": "godot",
		"title": title if title != "" else item_id,
	}

	var evaluation: Dictionary = {
		"concept": concept,
		"itemId": item_id,
		"outcome": outcome,
		"fsrsRating": clamped_rating,
	}

	var result: Dictionary = {
		"score": 0.0 if clamped_rating == 1 else 1.0,
		"graded": true,
	}

	record_learning_event("reviewed", modality, target, [evaluation], result)


## Convenience helper for unlocking or completing a Loci story beat / scene.
func record_story_beat(
	story_beat_id: String,
	location_id: String,
	concepts: Array = [],
	title: String = ""
) -> void:
	var target: Dictionary = {
		"courseId": "loci-world",
		"lessonId": location_id,
		"itemId": story_beat_id,
		"platform": "godot",
		"title": title if title != "" else story_beat_id,
	}

	var evals: Array = []
	for concept in concepts:
		evals.append({
			"concept": str(concept),
			"itemId": story_beat_id,
			"outcome": "correct",
		})

	# Dedupe key prevents double-logging the same story beat unlock
	var dedupe: String = "story_beat:" + story_beat_id
	record_learning_event("completed", "spatial", target, evals, {"progress": 1.0}, dedupe)


## Record any raw SPEC v1.1 `LearningEvent` into `state/events.jsonl`.
##
## Parameters follow `SPEC.md` Section 3C:
##   - `verb`: "completed", "reviewed", "answered", "watched", "practiced", etc.
##   - `modality`: "spatial", "speaking", "listening", "reading", "typing", etc.
##   - `target`: Dictionary with optional courseId, lessonId, itemId, platform, title, url
##   - `evaluations`: Array of { concept, itemId, outcome, fsrsRating }
##   - `result`: Dictionary with optional score, durationSec, progress, graded
##   - `dedupe_key`: Optional string to prevent duplicate writes if re-sent
func record_learning_event(
	verb: String,
	modality: String,
	target: Dictionary = {},
	evaluations: Array = [],
	result: Dictionary = {},
	dedupe_key: String = ""
) -> void:
	var event_obj: Dictionary = {
		"id": _make_event_id(),
		"timestamp": _utc_iso8601_now(),
		"client": client_name,
		"verb": verb,
		"modality": modality,
		"target": target,
		"evaluations": evaluations,
		"result": result,
	}
	if dedupe_key != "":
		event_obj["dedupeKey"] = dedupe_key

	var payload: Dictionary = {
		"events": [event_obj]
	}

	_send_json_request("/api/v1/events", HTTPClient.METHOD_POST, payload, func(data: Dictionary) -> void:
		var accepted: Array = data.get("acceptedIds", [])
		event_recorded.emit(accepted)
	)


# =============================================================================
# 2. Internal HTTP & Utility Helpers
# =============================================================================

## Spawns a dedicated short-lived `HTTPRequest` node for each call so multiple
## requests (e.g., `fetch_summary()` and `fetch_loci_world()` at scene startup)
## run cleanly in parallel without interrupting each other.
func _send_json_request(
	endpoint: String,
	method: int,
	body_dict: Dictionary,
	on_success: Callable,
	timeout_sec: float = 12.0
) -> void:
	var req := HTTPRequest.new()
	req.timeout = timeout_sec
	add_child(req)

	var url: String = bridge_url.trim_suffix("/") + endpoint
	var headers := PackedStringArray(["Content-Type: application/json"])
	var body_str: String = JSON.stringify(body_dict) if method == HTTPClient.METHOD_POST else ""

	req.request_completed.connect(func(
		result_code: int,
		response_code: int,
		_resp_headers: PackedStringArray,
		resp_body: PackedByteArray
	) -> void:
		# Always free the temporary HTTPRequest node once it completes
		req.queue_free()

		if result_code != HTTPRequest.RESULT_SUCCESS:
			if endpoint == "/api/v1/ping":
				is_connected_to_bridge = false
			bridge_error.emit(endpoint, "Bridge unreachable (HTTPRequest result %d)" % result_code)
			return

		var text: String = resp_body.get_string_from_utf8()
		var parsed: Variant = JSON.parse_string(text)
		if typeof(parsed) != TYPE_DICTIONARY:
			bridge_error.emit(endpoint, "Invalid JSON response (HTTP %d)" % response_code)
			return

		var data: Dictionary = parsed
		if response_code < 200 or response_code >= 300 or not bool(data.get("ok", false)):
			var err_msg: String = str(data.get("error", "HTTP %d" % response_code))
			bridge_error.emit(endpoint, err_msg)
			return

		on_success.call(data)
	)

	var err: int = req.request(url, headers, method, body_str)
	if err != OK:
		req.queue_free()
		bridge_error.emit(endpoint, "Failed to start request (Godot Error %d)" % err)


## Build a unique, time-sortable event ID (no external UUID plugin required).
func _make_event_id() -> String:
	var unix_ms: int = int(Time.get_unix_time_from_system() * 1000.0)
	var rand_part: int = randi() & 0xFFFFFF
	return "evt_godot_%d_%06x" % [unix_ms, rand_part]


## Return the current UTC timestamp in ISO-8601 format (`YYYY-MM-DDTHH:MM:SSZ`).
func _utc_iso8601_now() -> String:
	return Time.get_datetime_string_from_system(true, false) + "Z"
