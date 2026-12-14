# =============================================================================
# player.gd — First-Person Explorer Rig (Keyboard/Mouse + Steam Deck / Gamepad)
# =============================================================================
# Godot beginner notes:
#   - `extends CharacterBody3D` means this script controls a 3D physics body
#     that slides cleanly along floors and walls using `move_and_slide()`.
#   - `@export` variables show up in Godot's right-hand Inspector panel so you
#     can tweak speed & sensitivity without editing code!
#   - `@onready` grabs child nodes from the Scene Tree once the scene finishes
#     loading (similar to `document.getElementById()` in JavaScript).
#   - Later, for Meta Quest / Steam Frame VR, we only need to swap THIS scene
#     for an `XROrigin3D` rig — the entire Library & `Anamnesis` SDK stay identical!
# =============================================================================

extends CharacterBody3D

const AVATAR_RIG_SCRIPT := preload("res://scripts/avatar_rig.gd")

## Emitted when the player looks at (or looks away from) an interactive UDC Waypost.
signal waypost_focused(waypost: Node)
## Emitted when the player presses E (keyboard) or A/Cross (controller) on a Waypost.
signal waypost_interacted(waypost: Node)

@export var move_speed: float = 9.5
@export var sprint_speed: float = 24.0
@export var mouse_sensitivity: float = 0.0025
@export var controller_look_speed: float = 2.4
@export var gravity: float = 18.0

@onready var head: Node3D = $Head
@onready var camera: Camera3D = $Head/Camera3D
@onready var interact_ray: RayCast3D = $Head/Camera3D/InteractRay

var avatar_rig: Node3D = null
var is_third_person: bool = false
var controls_locked: bool = false
var _focused_waypost: Node = null


func _ready() -> void:
	# Allow smooth walking up spiral staircases and gentle ramps
	floor_max_angle = deg_to_rad(52.0)
	floor_snap_length = 0.35

	# Attach the portable Human / Anthro Avatar Rig right onto the Player!
	# In 1st-person mode (flat-screen or VR), the head & glasses hide automatically;
	# press `V` anytime to step into 3rd-person and watch your full avatar move!
	avatar_rig = AVATAR_RIG_SCRIPT.new()
	avatar_rig.name = "PlayerAvatarRig"
	add_child(avatar_rig)
	_apply_camera_view_mode()

	# Lock the mouse cursor into the game window for smooth first-person look.
	# Press ESC at any time to free the cursor; click the window to lock again.
	Input.set_mouse_mode(Input.MOUSE_MODE_CAPTURED)


func set_controls_locked(locked: bool) -> void:
	controls_locked = locked
	if locked:
		Input.set_mouse_mode(Input.MOUSE_MODE_VISIBLE)
	else:
		Input.set_mouse_mode(Input.MOUSE_MODE_CAPTURED)


func apply_avatar_config(cfg: Dictionary) -> void:
	if avatar_rig and avatar_rig.has_method("apply_config"):
		avatar_rig.apply_config(cfg)
		_apply_camera_view_mode()


func set_avatar_expression(expr_name: String, value: float) -> void:
	if avatar_rig and avatar_rig.has_method("set_expression"):
		avatar_rig.set_expression(expr_name, value)


func toggle_third_person() -> void:
	is_third_person = not is_third_person
	_apply_camera_view_mode()


func _apply_camera_view_mode() -> void:
	if camera:
		# Smoothly offset the camera behind the avatar in 3rd-person (`V` key)
		camera.position = Vector3(0.35, 0.35, 3.2) if is_third_person else Vector3.ZERO
	if interact_ray:
		interact_ray.target_position = Vector3(0.0, 0.0, -9.8 if is_third_person else -6.5)
	if avatar_rig and avatar_rig.has_method("set_first_person_hidden"):
		avatar_rig.set_first_person_hidden(not is_third_person)


func _unhandled_input(event: InputEvent) -> void:
	# Toggle 1st-Person <-> 3rd-Person Avatar View with `V`
	if event is InputEventKey and event.pressed and not event.echo and event.keycode == KEY_V:
		if not controls_locked:
			toggle_third_person()
			get_viewport().set_input_as_handled()
			return

	if controls_locked:
		return

	# 1. Toggle mouse lock with ESC, or recapture when clicking back into the window
	if event.is_action_pressed("ui_cancel"):
		if Input.get_mouse_mode() == Input.MOUSE_MODE_CAPTURED:
			Input.set_mouse_mode(Input.MOUSE_MODE_VISIBLE)
		else:
			Input.set_mouse_mode(Input.MOUSE_MODE_CAPTURED)
		return

	if event is InputEventMouseButton and event.pressed:
		if Input.get_mouse_mode() != Input.MOUSE_MODE_CAPTURED:
			Input.set_mouse_mode(Input.MOUSE_MODE_CAPTURED)
			return

	# 2. Mouse Look: horizontal movement rotates the body (left/right),
	#    vertical movement tilts only the `Head` node (up/down, clamped so you can't flip).
	if event is InputEventMouseMotion and Input.get_mouse_mode() == Input.MOUSE_MODE_CAPTURED:
		rotate_y(-event.relative.x * mouse_sensitivity)
		head.rotate_x(-event.relative.y * mouse_sensitivity)
		head.rotation.x = clampf(head.rotation.x, deg_to_rad(-75.0), deg_to_rad(75.0))

	# 3. Interact button (E on keyboard, South/A button on Steam Deck & gamepads)
	if event.is_action_pressed("interact") and _focused_waypost != null:
		waypost_interacted.emit(_focused_waypost)


func _physics_process(delta: float) -> void:
	if controls_locked:
		velocity.x = move_toward(velocity.x, 0.0, move_speed * 8.0 * delta)
		velocity.z = move_toward(velocity.z, 0.0, move_speed * 8.0 * delta)
		if not is_on_floor():
			velocity.y -= gravity * delta
		else:
			velocity.y = 0.0
		move_and_slide()
		if avatar_rig and avatar_rig.has_method("set_locomotion_state"):
			avatar_rig.set_locomotion_state(0.0, delta)
		return

	# --- A. Controller Right-Stick Look (Steam Deck / Xbox / PlayStation) ----
	var look_x: float = Input.get_joy_axis(0, JOY_AXIS_RIGHT_X)
	var look_y: float = Input.get_joy_axis(0, JOY_AXIS_RIGHT_Y)
	if absf(look_x) > 0.18:
		rotate_y(-look_x * controller_look_speed * delta)
	if absf(look_y) > 0.18:
		head.rotate_x(-look_y * controller_look_speed * delta)
		head.rotation.x = clampf(head.rotation.x, deg_to_rad(-75.0), deg_to_rad(75.0))

	# --- B. Horizontal Walking + Sprint (Shift or Controller Left-Stick Click) ---
	var is_sprinting: bool = Input.is_key_pressed(KEY_SHIFT) or Input.is_joy_button_pressed(0, JOY_BUTTON_LEFT_STICK)
	var active_speed: float = sprint_speed if is_sprinting else move_speed
	var input_dir: Vector2 = Input.get_vector("move_left", "move_right", "move_forward", "move_backward")
	var move_dir: Vector3 = (transform.basis * Vector3(input_dir.x, 0.0, input_dir.y)).normalized()

	if move_dir != Vector3.ZERO:
		velocity.x = move_dir.x * active_speed
		velocity.z = move_dir.z * active_speed
	else:
		# Smoothly come to a cozy stop instead of halting abruptly
		velocity.x = move_toward(velocity.x, 0.0, active_speed * 8.0 * delta)
		velocity.z = move_toward(velocity.z, 0.0, active_speed * 8.0 * delta)

	# --- C. Simple Gravity ---------------------------------------------------
	if not is_on_floor():
		velocity.y -= gravity * delta
	else:
		velocity.y = 0.0

	move_and_slide()

	# Drive flat-screen avatar walk/sprint arm & leg animation smoothly!
	var horiz_speed: float = Vector2(velocity.x, velocity.z).length()
	if avatar_rig and avatar_rig.has_method("set_locomotion_state"):
		avatar_rig.set_locomotion_state(horiz_speed / move_speed, delta)

	# --- D. Check if we are looking at a UDC Wing Waypost --------------------
	_update_interaction_ray()


func _update_interaction_ray() -> void:
	var hit_waypost: Node = null
	if interact_ray.is_colliding():
		var collider: Object = interact_ray.get_collider()
		if collider is Node and collider.has_method("get_wing_summary"):
			hit_waypost = collider

	if hit_waypost != _focused_waypost:
		_focused_waypost = hit_waypost
		waypost_focused.emit(_focused_waypost)
