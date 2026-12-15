extends Node
## PresenceHaptics (`SPEC.md` Section 7.3)
## Hardware-agnostic semantic presence input & haptic output bus.
##
## Tools, lessons, and Loci tiles emit semantic events (`tile_materialize_thump`,
## `edge_snap`, `surface_texture`, `fabric_tension`, `note_strum`, `mastery_pulse`),
## and optional device adapters (SlimeVR, FluxPose, KAT VR, Omni One, LucidVR gloves,
## bHaptics, safety-capped OWO EMS, Woojer / ButtKicker LFE bass) subscribe cleanly.

signal haptic_cue_emitted(cue_id: String, intensity: float, zone: String, metadata: Dictionary)
signal presence_input_updated(source_id: String, payload: Dictionary)
signal emergency_mute_changed(muted: bool)

@export var haptics_enabled: bool = true
@export var ems_opt_in: bool = false
@export var ems_max_intensity: float = 0.35
@export var lfe_subbass_gain: float = 0.80

var emergency_mute: bool = false
var _haptic_adapters: Dictionary = {} # adapter_id -> Callable(cue_id, intensity, zone, meta)
var _tracker_sources: Dictionary = {} # source_id -> Dictionary capability info


func _ready() -> void:
	# Pre-register hardware-agnostic capability slots (zero bloat until connected!)
	register_tracker_source("openxr_hand_tracking", {"kind": "fingers", "active": false})
	register_tracker_source("slimevr_fluxpose_osc", {"kind": "full_body", "active": false})
	register_tracker_source("treadmill_locomotion", {"kind": "locomotion", "active": false})


func register_haptic_adapter(adapter_id: String, handler: Callable) -> void:
	var clean := adapter_id.strip_edges().to_lower()
	if clean.is_empty():
		return
	_haptic_adapters[clean] = handler


func unregister_haptic_adapter(adapter_id: String) -> void:
	_haptic_adapters.erase(adapter_id.strip_edges().to_lower())


func register_tracker_source(source_id: String, info: Dictionary) -> void:
	var clean := source_id.strip_edges().to_lower()
	if clean.is_empty():
		return
	_tracker_sources[clean] = info.duplicate(true)


func report_presence_input(source_id: String, payload: Dictionary) -> void:
	var clean := source_id.strip_edges().to_lower()
	if clean.is_empty():
		return
	presence_input_updated.emit(clean, payload)


func list_registered_sources() -> Array[String]:
	var out: Array[String] = []
	for key in _tracker_sources.keys():
		out.append(str(key))
	out.sort()
	return out


func list_registered_adapters() -> Array[String]:
	var out: Array[String] = []
	for key in _haptic_adapters.keys():
		out.append(str(key))
	out.sort()
	return out


func trigger_emergency_mute(muted: bool = true) -> void:
	emergency_mute = muted
	emergency_mute_changed.emit(emergency_mute)


## Emit a semantic haptic cue across all active adapters with strict safety gating.
## `channel` metadata may mark `"ems": true` (blocked unless `ems_opt_in == true`,
## and always clamped to `ems_max_intensity`) or `"lfe": true` (scaled by `lfe_subbass_gain`).
func emit_cue(
	cue_id: String,
	intensity: float = 0.5,
	zone: String = "hands",
	metadata: Dictionary = {}
) -> bool:
	if not haptics_enabled or emergency_mute:
		return false

	var clamped: float = clampf(intensity, 0.0, 1.0)
	if clamped <= 0.0:
		return false

	var is_ems := bool(metadata.get("ems", false))
	if is_ems:
		if not ems_opt_in:
			return false
		clamped = minf(clamped, clampf(ems_max_intensity, 0.0, 0.65))

	if bool(metadata.get("lfe", false)):
		clamped = clampf(clamped * clampf(lfe_subbass_gain, 0.0, 1.5), 0.0, 1.0)

	haptic_cue_emitted.emit(cue_id, clamped, zone, metadata)

	for adapter_id in _haptic_adapters.keys():
		var cb: Variant = _haptic_adapters[adapter_id]
		if cb is Callable and cb.is_valid():
			cb.call(cue_id, clamped, zone, metadata)

	return true
