# =============================================================================
# asset_loader.gd — Blender .glb / .vrm Drop-In Loader & Exporter (Godot 4.8)
# =============================================================================
# Lets you (and community artists!) replace ANY graybox shape in Loci simply by
# exporting a `.glb` (or `.vrm` / `.tscn`) from Blender and dropping it into:
#   - `res://assets/models/<slot>.glb`   (inside this Godot project)
#   - OR `<archiveRoot>/avatars/...` / `<archiveRoot>/accessories/...` at runtime!
#
# If no custom model exists yet for a slot, `try_instantiate_slot(...)` returns
# `null` and Loci seamlessly falls back to its built-in graybox geometry so the
# world never breaks while art is still in progress.
#
# Bonus: `export_node_to_glb(...)` uses Godot 4's built-in `GLTFDocument` to
# export a customized Avatar + equipped accessories straight out to `.glb` so
# you can open it in Blender or other open-source apps!
# =============================================================================

@tool
class_name LociAssetLoader
extends RefCounted

const MODELS_BASE_RES: String = "res://assets/models/"
const SUPPORTED_EXTS: Array[String] = [".tscn", ".scn", ".glb", ".gltf", ".vrm"]


## Try to load and instantiate a drop-in model for `slot_rel_path` (without extension),
## e.g. `"garden/tree_01"`, `"library/info_desk"`, `"tiles/wing_8_hex"`, `"tiles/hex_tile"`.
## Returns `null` if no custom Blender asset has been dropped in yet.
static func try_instantiate_slot(slot_rel_path: String) -> Node3D:
	var clean_rel: String = slot_rel_path.trim_prefix("/").trim_suffix("/")
	if clean_rel.is_empty():
		return null

	for ext in SUPPORTED_EXTS:
		var res_path: String = MODELS_BASE_RES + clean_rel + ext
		if ResourceLoader.exists(res_path):
			var loaded: Resource = ResourceLoader.load(res_path)
			if loaded is PackedScene:
				var inst: Node = (loaded as PackedScene).instantiate()
				if inst is Node3D:
					return inst as Node3D
				if inst != null:
					inst.queue_free()
		# Runtime fallback: if a `.glb`/`.vrm` exists on disk inside `assets/models/`
		# before Godot has imported it, load it live via GLTFDocument!
		if ext in [".glb", ".gltf", ".vrm"]:
			var abs_path: String = ProjectSettings.globalize_path(res_path)
			if FileAccess.file_exists(abs_path):
				var runtime_node: Node3D = load_external_gltf(abs_path)
				if runtime_node != null:
					return runtime_node

	return null


## Load any `.glb`, `.gltf`, or `.vrm` file straight from disk at runtime
## (works for user `<archiveRoot>/avatars/` and `<archiveRoot>/accessories/`!).
static func load_external_gltf(abs_path: String) -> Node3D:
	if abs_path.is_empty() or not FileAccess.file_exists(abs_path):
		return null
	var gltf_doc := GLTFDocument.new()
	var gltf_state := GLTFState.new()
	var err: Error = gltf_doc.append_from_file(abs_path, gltf_state)
	if err != OK:
		push_warning("[LociAssetLoader] Failed to parse glTF/VRM at %s (err %d)" % [abs_path, err])
		return null
	var root: Node = gltf_doc.generate_scene(gltf_state)
	if root is Node3D:
		return root as Node3D
	if root != null:
		var wrapper := Node3D.new()
		wrapper.add_child(root)
		return wrapper
	return null


## Export any Node3D hierarchy (such as your customized Avatar + equipped accessories!)
## to a standard portable `.glb` file usable in Blender and other open software.
static func export_node_to_glb(root_node: Node, abs_out_path: String) -> Error:
	if root_node == null or abs_out_path.is_empty():
		return ERR_INVALID_PARAMETER
	var dir_path: String = abs_out_path.get_base_dir()
	if not dir_path.is_empty():
		DirAccess.make_dir_recursive_absolute(dir_path)

	var gltf_doc := GLTFDocument.new()
	var gltf_state := GLTFState.new()
	var append_err: Error = gltf_doc.append_from_scene(root_node, gltf_state)
	if append_err != OK:
		return append_err
	return gltf_doc.write_to_filesystem(gltf_state, abs_out_path)


## Discover all drop-in `.glb` / `.gltf` / `.vrm` / `.tscn` files inside a
## `res://assets/models/<subfolder>` folder AND optional `<archive_root>/<subfolder>`.
static func list_dropin_files(subfolder: String, archive_root: String = "") -> Array[Dictionary]:
	var results: Array[Dictionary] = []
	var seen: Dictionary = {}

	var dirs_to_scan: Array[String] = [ProjectSettings.globalize_path(MODELS_BASE_RES + subfolder)]
	if not archive_root.is_empty():
		dirs_to_scan.append(archive_root.path_join(subfolder))

	for dir_path in dirs_to_scan:
		if not DirAccess.dir_exists_absolute(dir_path):
			continue
		var d: DirAccess = DirAccess.open(dir_path)
		if d == null:
			continue
		d.list_dir_begin()
		var entry: String = d.get_next()
		while entry != "":
			if not d.current_is_dir() and not entry.begins_with("."):
				var lower: String = entry.to_lower()
				for ext in SUPPORTED_EXTS:
					if lower.ends_with(ext):
						var full_path: String = dir_path.path_join(entry)
						if not seen.has(full_path):
							seen[full_path] = true
							results.append({
								"name": entry.get_basename(),
								"filename": entry,
								"path": full_path,
								"is_project_asset": dir_path.begins_with(ProjectSettings.globalize_path(MODELS_BASE_RES)),
							})
						break
			entry = d.get_next()
		d.list_dir_end()

	return results
