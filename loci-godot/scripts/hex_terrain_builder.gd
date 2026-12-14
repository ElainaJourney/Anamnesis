# =============================================================================
# hex_terrain_builder.gd — Continuous Rolling Elevation, Winding Paths &
#                          Cohesive District Grammar for 124 m Mega-Hexes
# =============================================================================
# Replaces flat game-board hex slabs with seamless, walkable hills, valleys,
# alpine ridges, and winding lantern-lit trails built from modular biome kits.
# =============================================================================

extends RefCounted

const ASSET_LOADER_SCRIPT := preload("res://scripts/asset_loader.gd")

const SQRT3: float = 1.7320508
const HEX_RADIUS: float = 62.0
const HEX_APOTHEM: float = 53.6936
const SUBDIVISIONS: int = 8
const SKIRT_DEPTH: float = 18.0
const CANOPY_ARCOLOGY_MIN_RING: int = 4

const GARDEN_HEXES: Array[Vector2i] = [
	Vector2i(0, 0),
	Vector2i(1, 0),
	Vector2i(0, 1),
]

const HEX_DIRS: Array[Vector2i] = [
	Vector2i(1, 0),
	Vector2i(1, -1),
	Vector2i(0, -1),
	Vector2i(-1, 0),
	Vector2i(-1, 1),
	Vector2i(0, 1),
]

# Original Loci district definitions + transition adjacency rules
const DISTRICTS: Dictionary = {
	"starlight_meadow": {
		"id": "starlight_meadow",
		"label": "Starlight Meadow",
		"grass_low": Color(0.13, 0.32, 0.28),
		"grass_high": Color(0.22, 0.46, 0.36),
		"path_color": Color(0.42, 0.40, 0.38),
		"trim_color": Color(0.18, 0.88, 0.72),
		"cliff_color": Color(0.16, 0.16, 0.24),
		"tree_count": 10,
		"flora_count": 10,
		"allowed_neighbors": ["starlight_meadow", "alpine_terrace", "luminous_hollow", "skybridge_pass", "prism_promenade"],
	},
	"alpine_terrace": {
		"id": "alpine_terrace",
		"label": "Alpine Solarpunk Terrace",
		"grass_low": Color(0.18, 0.38, 0.30),
		"grass_high": Color(0.32, 0.50, 0.42),
		"path_color": Color(0.48, 0.45, 0.41),
		"trim_color": Color(0.30, 0.92, 0.78),
		"cliff_color": Color(0.24, 0.23, 0.31),
		"tree_count": 12,
		"flora_count": 8,
		"allowed_neighbors": ["alpine_terrace", "starlight_meadow", "skybridge_pass"],
	},
	"luminous_hollow": {
		"id": "luminous_hollow",
		"label": "Luminous Valley Hollow",
		"grass_low": Color(0.10, 0.24, 0.32),
		"grass_high": Color(0.16, 0.36, 0.38),
		"path_color": Color(0.30, 0.40, 0.46),
		"trim_color": Color(0.80, 0.22, 0.98),
		"cliff_color": Color(0.12, 0.14, 0.24),
		"tree_count": 8,
		"flora_count": 14,
		"allowed_neighbors": ["luminous_hollow", "starlight_meadow", "skybridge_pass"],
	},
	"skybridge_pass": {
		"id": "skybridge_pass",
		"label": "Skybridge Pass",
		"min_ring": 1,
		"grass_low": Color(0.16, 0.26, 0.36),
		"grass_high": Color(0.24, 0.36, 0.46),
		"path_color": Color(0.36, 0.48, 0.54),
		"trim_color": Color(0.09, 0.91, 0.89),
		"cliff_color": Color(0.18, 0.20, 0.30),
		"tree_count": 6,
		"flora_count": 8,
		"allowed_neighbors": ["starlight_meadow", "alpine_terrace", "luminous_hollow", "skybridge_pass", "prism_promenade", "canopy_arcology"],
	},
	"prism_promenade": {
		"id": "prism_promenade",
		"label": "Prism Promenade",
		"min_ring": 2,
		"grass_low": Color(0.13, 0.14, 0.26),
		"grass_high": Color(0.20, 0.22, 0.36),
		"path_color": Color(0.22, 0.38, 0.46),
		"trim_color": Color(0.96, 0.18, 0.69),
		"cliff_color": Color(0.11, 0.11, 0.20),
		"tree_count": 5,
		"flora_count": 10,
		"allowed_neighbors": ["prism_promenade", "skybridge_pass", "starlight_meadow", "canopy_arcology"],
	},
	"canopy_arcology": {
		"id": "canopy_arcology",
		"label": "Canopy Arcology Vault",
		"min_ring": 4,
		"grass_low": Color(0.10, 0.22, 0.26),
		"grass_high": Color(0.16, 0.32, 0.34),
		"path_color": Color(0.24, 0.34, 0.40),
		"trim_color": Color(0.09, 0.91, 0.89),
		"cliff_color": Color(0.10, 0.12, 0.18),
		"tree_count": 6,
		"flora_count": 12,
		"allowed_neighbors": ["canopy_arcology", "prism_promenade", "skybridge_pass"],
	},
}

static var _noise_macro: FastNoiseLite = null
static var _noise_hills: FastNoiseLite = null
static var _noise_detail: FastNoiseLite = null


static func _ensure_noise() -> void:
	if _noise_macro != null:
		return
	_noise_macro = FastNoiseLite.new()
	_noise_macro.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
	_noise_macro.seed = 420811
	_noise_macro.frequency = 0.0028

	_noise_hills = FastNoiseLite.new()
	_noise_hills.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
	_noise_hills.seed = 918273
	_noise_hills.frequency = 0.0085

	_noise_detail = FastNoiseLite.new()
	_noise_detail.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
	_noise_detail.seed = 133709
	_noise_detail.frequency = 0.021


static func hex_to_world_xz(q: int, r: int) -> Vector3:
	var x: float = SQRT3 * HEX_RADIUS * (float(q) + float(r) * 0.5 - 0.5)
	var z: float = HEX_RADIUS * (1.5 * float(r) - 0.5)
	return Vector3(x, 0.0, z)


static func _pointy_hex_edge_dist(p: Vector2, radius: float) -> float:
	var apothem: float = radius * (SQRT3 * 0.5)
	var d0: float = absf(p.x)
	var d1: float = absf(0.5 * p.x + 0.8660254 * p.y)
	var d2: float = absf(-0.5 * p.x + 0.8660254 * p.y)
	return maxf(d0, maxf(d1, d2)) - apothem


## Signed distance outside the 3-Hex Trefoil Garden perimeter (`<= 0` inside garden).
static func garden_distance(wx: float, wz: float) -> float:
	var best: float = INF
	for g in GARDEN_HEXES:
		var gc: Vector3 = hex_to_world_xz(g.x, g.y)
		var d: float = _pointy_hex_edge_dist(Vector2(wx - gc.x, wz - gc.z), HEX_RADIUS)
		if d < best:
			best = d
	return best


## Continuous world heightfield shared seamlessly across every touching 124m hex!
static func sample_world_height(wx: float, wz: float) -> float:
	var d_garden: float = garden_distance(wx, wz)
	if d_garden <= 0.05:
		return 0.0
	_ensure_noise()
	var blend: float = smoothstep(0.0, 56.0, d_garden)
	var macro: float = _noise_macro.get_noise_2d(wx, wz) * 14.5 + 2.8
	var hills: float = _noise_hills.get_noise_2d(wx, wz) * 5.2
	var detail: float = _noise_detail.get_noise_2d(wx, wz) * 1.15
	return clampf((macro + hills + detail) * blend, -12.0, 22.0)


static func sample_world_normal(wx: float, wz: float) -> Vector3:
	var eps: float = 1.4
	var h_l: float = sample_world_height(wx - eps, wz)
	var h_r: float = sample_world_height(wx + eps, wz)
	var h_d: float = sample_world_height(wx, wz - eps)
	var h_u: float = sample_world_height(wx, wz + eps)
	return Vector3(h_l - h_r, 2.0 * eps, h_d - h_u).normalized()


## Returns true when an outer-ring hex (`ring >= 4`) falls inside a Canopy Arcology cluster zone.
static func is_canopy_arcology_zone(coord: Vector2i, ring_idx: int, neighbors: Array[String]) -> bool:
	if ring_idx < CANOPY_ARCOLOGY_MIN_RING:
		return false
	_ensure_noise()
	var pos: Vector3 = hex_to_world_xz(coord.x, coord.y)
	# Very low-frequency clustering so arcology vaults form connected multi-hex cities
	var cluster_score: float = _noise_macro.get_noise_2d(pos.x * 0.45 + 777.0, pos.z * 0.45 - 333.0)
	if neighbors.has("canopy_arcology"):
		return cluster_score > -0.18
	return cluster_score > 0.08


## Pick a cohesive district for `(q, r)` respecting elevation, ring depth & neighbor transition grammar!
static func pick_district_for_hex(
	coord: Vector2i,
	wing_code: String,
	ring_idx: int,
	center_height: float,
	claimed_districts: Dictionary
) -> Dictionary:
	# Gather neighboring districts already placed
	var neighbors: Array[String] = []
	for d in HEX_DIRS:
		var n_coord: Vector2i = coord + d
		var n_key: String = "%d,%d" % [n_coord.x, n_coord.y]
		if claimed_districts.has(n_key):
			var d_id: String = str(claimed_districts[n_key])
			if not neighbors.has(d_id):
				neighbors.append(d_id)

	# Build ordered preference list driven by ring depth, cluster cohesion, wing flavor & elevation
	var candidates: Array[String] = []
	if is_canopy_arcology_zone(coord, ring_idx, neighbors):
		candidates = ["canopy_arcology", "prism_promenade", "skybridge_pass"]
	elif ring_idx >= 2 and wing_code in ["0", "6", "7"] and center_height > 2.5:
		candidates = ["prism_promenade", "skybridge_pass", "starlight_meadow"]
	elif center_height >= 4.2:
		candidates = ["alpine_terrace", "starlight_meadow", "skybridge_pass"]
	elif center_height <= -2.5:
		candidates = ["luminous_hollow", "starlight_meadow", "skybridge_pass"]
	elif ring_idx >= 2 and (absi(coord.x + coord.y) % 4 == 0):
		candidates = ["skybridge_pass", "starlight_meadow"]
	else:
		candidates = ["starlight_meadow", "alpine_terrace", "skybridge_pass"]

	for cand_id in candidates:
		if _is_district_compatible(cand_id, neighbors, ring_idx):
			return DISTRICTS[cand_id]

	# Guaranteed cohesive transition buffer if strict candidate clashed with a neighbor
	if _is_district_compatible("skybridge_pass", neighbors, ring_idx):
		return DISTRICTS["skybridge_pass"]
	return DISTRICTS["starlight_meadow"]


static func _is_district_compatible(
	cand_id: String,
	neighbor_ids: Array[String],
	ring_idx: int = 1
) -> bool:
	var cand_dict: Dictionary = DISTRICTS.get(cand_id, {})
	if ring_idx < int(cand_dict.get("min_ring", 1)):
		return false
	var cand_allowed: Array = cand_dict.get("allowed_neighbors", [])
	for n_id in neighbor_ids:
		if not cand_allowed.has(n_id):
			return false
		var n_dict: Dictionary = DISTRICTS.get(n_id, {})
		var n_allowed: Array = n_dict.get("allowed_neighbors", [])
		if not n_allowed.has(cand_id):
			return false
	return true


## Generate a winding S-curved path crossing the 124m hex over hills & valleys.
static func compute_winding_path_points(
	hex_center: Vector3,
	dir_out: Vector3,
	path_seed: int
) -> Array[Vector3]:
	var fwd := Vector3(dir_out.x, 0.0, dir_out.z)
	if fwd.length_squared() < 0.001:
		fwd = Vector3(0.0, 0.0, -1.0)
	fwd = fwd.normalized()
	var side := Vector3(fwd.z, 0.0, -fwd.x)

	var phase_a: float = float((path_seed * 37) % 628) * 0.01
	var sign_a: float = 1.0 if (path_seed % 2 == 0) else -1.0
	var span_half: float = HEX_APOTHEM * 0.90

	var pts: Array[Vector3] = []
	var steps: int = 20
	for i in range(steps + 1):
		var t: float = float(i) / float(steps)
		var along: float = lerpf(-span_half, span_half, t)
		# Zero offset at entry/exit ends so trails line up nicely with borders, S-curve inside!
		var bell: float = sin(t * PI)
		var lateral: float = sign_a * (
			sin(t * TAU + phase_a) * 11.5 * bell
			+ cos(t * PI * 3.0) * 3.5 * bell * bell
		)
		var wx: float = hex_center.x + fwd.x * along + side.x * lateral
		var wz: float = hex_center.z + fwd.z * along + side.z * lateral
		var wy: float = sample_world_height(wx, wz)
		pts.append(Vector3(wx, wy, wz))
	return pts


static func distance_to_path_xz(wx: float, wz: float, path_pts: Array[Vector3]) -> float:
	if path_pts.size() < 2:
		return INF
	var p := Vector2(wx, wz)
	var min_dist: float = INF
	for i in range(path_pts.size() - 1):
		var a := Vector2(path_pts[i].x, path_pts[i].z)
		var b := Vector2(path_pts[i + 1].x, path_pts[i + 1].z)
		var ab: Vector2 = b - a
		var len_sq: float = ab.length_squared()
		var proj: float = 0.0 if len_sq < 0.0001 else clampf((p - a).dot(ab) / len_sq, 0.0, 1.0)
		var closest: Vector2 = a + ab * proj
		var d: float = p.distance_to(closest)
		if d < min_dist:
			min_dist = d
	return min_dist


## Add one triangle ensuring outward/upward normal points toward `+Y` (Godot CW front-face).
static func _add_upward_tri(
	st: SurfaceTool,
	p0: Vector3,
	p1: Vector3,
	p2: Vector3,
	c0: Color,
	c1: Color,
	c2: Color
) -> void:
	# Note: in Godot 4 CW front-face, (p2 - p0).cross(p1 - p0) is the outward normal.
	if (p2 - p0).cross(p1 - p0).y >= 0.0:
		st.set_color(c0)
		st.add_vertex(p0)
		st.set_color(c1)
		st.add_vertex(p1)
		st.set_color(c2)
		st.add_vertex(p2)
	else:
		st.set_color(c0)
		st.add_vertex(p0)
		st.set_color(c2)
		st.add_vertex(p2)
		st.set_color(c1)
		st.add_vertex(p1)


static func _add_outward_quad(
	st: SurfaceTool,
	tl: Vector3,
	tr: Vector3,
	bl: Vector3,
	br: Vector3,
	out_dir: Vector3,
	col_top: Color,
	col_bot: Color
) -> void:
	if (tr - tl).cross(bl - tl).dot(out_dir) >= 0.0:
		st.set_color(col_top)
		st.add_vertex(tl)
		st.set_color(col_top)
		st.add_vertex(tr)
		st.set_color(col_bot)
		st.add_vertex(bl)

		st.set_color(col_top)
		st.add_vertex(tr)
		st.set_color(col_bot)
		st.add_vertex(br)
		st.set_color(col_bot)
		st.add_vertex(bl)
	else:
		st.set_color(col_top)
		st.add_vertex(tl)
		st.set_color(col_bot)
		st.add_vertex(bl)
		st.set_color(col_top)
		st.add_vertex(tr)

		st.set_color(col_top)
		st.add_vertex(tr)
		st.set_color(col_bot)
		st.add_vertex(bl)
		st.set_color(col_bot)
		st.add_vertex(br)


## Build the sculpted rolling-terrain hex mesh (`top_mesh` for collider + `full_mesh` for visuals).
static func build_sculpted_hex_mesh(
	hex_center: Vector3,
	accent: Color,
	district: Dictionary,
	path_pts: Array[Vector3],
	alpha: float
) -> Dictionary:
	var corners: Array[Vector3] = []
	for k in range(6):
		var ang: float = float(k) * (TAU / 6.0)
		corners.append(Vector3(sin(ang) * HEX_RADIUS, 0.0, cos(ang) * HEX_RADIUS))

	var col_low: Color = district["grass_low"]
	var col_high: Color = district["grass_high"]
	var col_path: Color = district["path_color"]
	var col_trim: Color = district["trim_color"]
	var col_cliff: Color = district["cliff_color"]

	# Blend a subtle UDC wing hint into the district terrain without losing cohesiveness
	col_low = col_low.lerp(accent, 0.10)
	col_high = col_high.lerp(accent, 0.14)

	var sample_local := func(lx: float, lz: float) -> Dictionary:
		var wx: float = hex_center.x + lx
		var wz: float = hex_center.z + lz
		var wy: float = sample_world_height(wx, wz)
		var elev_t: float = clampf((wy + 8.0) / 24.0, 0.0, 1.0)
		var c: Color = col_low.lerp(col_high, elev_t)

		var d_path: float = distance_to_path_xz(wx, wz, path_pts)
		if d_path < 4.8:
			var path_w: float = 1.0 - smoothstep(2.6, 4.8, d_path)
			c = c.lerp(col_path, path_w * 0.92)
			# Subtle bioluminescent edge highlight along the winding path border
			if d_path > 2.3 and d_path < 3.6:
				var border_w: float = sin(clampf((d_path - 2.3) / 1.3, 0.0, 1.0) * PI)
				c = c.lerp(col_trim, border_w * 0.25)

		c.a = alpha
		return {"pos": Vector3(lx, wy, lz), "col": c}

	var st_top := SurfaceTool.new()
	st_top.begin(Mesh.PRIMITIVE_TRIANGLES)

	var st_full := SurfaceTool.new()
	st_full.begin(Mesh.PRIMITIVE_TRIANGLES)

	for sec in range(6):
		var c_a: Vector3 = corners[sec]
		var c_b: Vector3 = corners[(sec + 1) % 6]

		# Barycentric grid of `(SUBDIVISIONS + 1)` rows for each equilateral hex sector
		var rows: Array = []
		for i in range(SUBDIVISIONS + 1):
			var row: Array = []
			var count: int = SUBDIVISIONS - i + 1
			for j in range(count):
				var u: float = float(i) / float(SUBDIVISIONS)
				var v: float = float(j) / float(SUBDIVISIONS)
				var lp: Vector3 = c_a * u + c_b * v
				row.append(sample_local.call(lp.x, lp.z))
			rows.append(row)

		for i in range(SUBDIVISIONS):
			var cur_row: Array = rows[i]
			var next_row: Array = rows[i + 1]
			var tris: int = next_row.size()
			for j in range(tris):
				var v0: Dictionary = cur_row[j]
				var v1: Dictionary = cur_row[j + 1]
				var v2: Dictionary = next_row[j]
				_add_upward_tri(st_top, v0["pos"], v1["pos"], v2["pos"], v0["col"], v1["col"], v2["col"])
				_add_upward_tri(st_full, v0["pos"], v1["pos"], v2["pos"], v0["col"], v1["col"], v2["col"])

				if j < tris - 1:
					var v3: Dictionary = next_row[j + 1]
					_add_upward_tri(st_top, v1["pos"], v3["pos"], v2["pos"], v1["col"], v3["col"], v2["col"])
					_add_upward_tri(st_full, v1["pos"], v3["pos"], v2["pos"], v1["col"], v3["col"], v2["col"])

		# Outer rocky cliff skirt dropping 18m down along this perimeter edge
		var edge_mid: Vector3 = (c_a + c_b) * 0.5
		var out_dir := Vector3(edge_mid.x, 0.0, edge_mid.z).normalized()
		var c_skirt_top: Color = col_cliff.lerp(accent, 0.08)
		c_skirt_top.a = alpha
		var c_skirt_bot: Color = Color(col_cliff.r * 0.55, col_cliff.g * 0.55, col_cliff.b * 0.72, alpha * 0.78)

		for e_idx in range(SUBDIVISIONS):
			var t0: float = float(e_idx) / float(SUBDIVISIONS)
			var t1: float = float(e_idx + 1) / float(SUBDIVISIONS)
			var p_top0: Vector3 = c_a.lerp(c_b, t0)
			var p_top1: Vector3 = c_a.lerp(c_b, t1)
			var h0: float = sample_world_height(hex_center.x + p_top0.x, hex_center.z + p_top0.z)
			var h1: float = sample_world_height(hex_center.x + p_top1.x, hex_center.z + p_top1.z)

			var tl := Vector3(p_top0.x, h0, p_top0.z)
			var tr := Vector3(p_top1.x, h1, p_top1.z)
			var bl := Vector3(p_top0.x * 0.94, h0 - SKIRT_DEPTH, p_top0.z * 0.94)
			var br := Vector3(p_top1.x * 0.94, h1 - SKIRT_DEPTH, p_top1.z * 0.94)
			_add_outward_quad(st_full, tl, tr, bl, br, out_dir, c_skirt_top, c_skirt_bot)

	st_top.generate_normals()
	st_full.generate_normals()
	return {
		"top_mesh": st_top.commit(),
		"full_mesh": st_full.commit(),
	}


## Decorate a solid hex with winding stone pavers, alternating lanterns,
## a district-specific hero landmark, trees, and bioluminescent flora!
static func populate_hex_biome_props(
	hex_body: Node3D,
	hex_center: Vector3,
	coord: Vector2i,
	accent: Color,
	district: Dictionary,
	path_pts: Array[Vector3],
	wing_code: String
) -> void:
	var props_root := Node3D.new()
	props_root.name = "BiomeProps"
	hex_body.add_child(props_root)

	var d_id: String = str(district["id"])
	var seed_val: int = absi(coord.x * 73856093 ^ coord.y * 19349663)
	var rng := RandomNumberGenerator.new()
	rng.seed = seed_val

	var stone_mat := StandardMaterial3D.new()
	stone_mat.albedo_color = Color(0.40, 0.39, 0.44)
	stone_mat.roughness = 0.92

	var timber_mat := StandardMaterial3D.new()
	timber_mat.albedo_color = Color(0.30, 0.20, 0.14)
	timber_mat.roughness = 0.88

	var trunk_mat := StandardMaterial3D.new()
	trunk_mat.albedo_color = Color(0.28, 0.20, 0.14)
	trunk_mat.roughness = 0.90

	var canopy_mat := StandardMaterial3D.new()
	canopy_mat.albedo_color = district["grass_high"].lerp(Color(0.22, 0.62, 0.38), 0.55)
	canopy_mat.roughness = 0.86

	var glow_color: Color = district["trim_color"]
	var glow_mat := StandardMaterial3D.new()
	glow_mat.albedo_color = glow_color
	glow_mat.emission_enabled = true
	glow_mat.emission = glow_color
	glow_mat.emission_energy_multiplier = 1.9

	var warm_lantern_mat := StandardMaterial3D.new()
	warm_lantern_mat.albedo_color = Color(1.0, 0.88, 0.54)
	warm_lantern_mat.emission_enabled = true
	warm_lantern_mat.emission = Color(1.0, 0.80, 0.42)
	warm_lantern_mat.emission_energy_multiplier = 2.2

	# 1. Stepped Winding Stone Pavers along `path_pts` (anchored with downward skirt)
	var paver_mesh := CylinderMesh.new()
	paver_mesh.top_radius = 1.65
	paver_mesh.bottom_radius = 1.85
	paver_mesh.height = 0.45
	paver_mesh.radial_segments = 6

	for p_idx in range(1, path_pts.size() - 1, 2):
		var wp: Vector3 = path_pts[p_idx]
		var next_wp: Vector3 = path_pts[mini(path_pts.size() - 1, p_idx + 1)]
		var tang := Vector3(next_wp.x - wp.x, 0.0, next_wp.z - wp.z)
		if tang.length_squared() < 0.01:
			tang = Vector3(0.0, 0.0, -1.0)
		else:
			tang = tang.normalized()
		var side_p := Vector3(tang.z, 0.0, -tang.x)
		var jitter_lat: float = (-0.55 if (p_idx % 4 == 1) else 0.55)

		var paver := MeshInstance3D.new()
		paver.mesh = paver_mesh
		paver.material_override = stone_mat
		paver.position = Vector3(
			wp.x - hex_center.x + side_p.x * jitter_lat,
			wp.y - 0.14,
			wp.z - hex_center.z + side_p.z * jitter_lat
		)
		var nrm: Vector3 = sample_world_normal(wp.x, wp.z)
		paver.basis = Basis(nrm.cross(tang).normalized(), nrm, tang)
		props_root.add_child(paver)

	# 2. Alternating Cozy Path Lanterns winding along both edges of the trail!
	for l_idx in range(2, path_pts.size() - 1, 3):
		var wp: Vector3 = path_pts[l_idx]
		var next_wp: Vector3 = path_pts[mini(path_pts.size() - 1, l_idx + 1)]
		var tang := Vector3(next_wp.x - wp.x, 0.0, next_wp.z - wp.z)
		tang = tang.normalized() if tang.length_squared() > 0.01 else Vector3(0.0, 0.0, -1.0)
		var side_p := Vector3(tang.z, 0.0, -tang.x)
		var side_sign: float = 1.0 if ((l_idx / 3) % 2 == 0) else -1.0
		var lx: float = wp.x + side_p.x * side_sign * 4.4
		var lz: float = wp.z + side_p.z * side_sign * 4.4
		var ly: float = sample_world_height(lx, lz)
		var local_pos := Vector3(lx - hex_center.x, ly, lz - hex_center.z)

		var custom_lantern: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("biomes/%s/lantern" % d_id)
		if custom_lantern == null:
			custom_lantern = ASSET_LOADER_SCRIPT.try_instantiate_slot("garden/lantern")
		if custom_lantern != null:
			custom_lantern.position = local_pos - Vector3(0.0, 0.2, 0.0)
			props_root.add_child(custom_lantern)
		else:
			_spawn_lantern_placeholder(props_root, local_pos, timber_mat, warm_lantern_mat, stone_mat)

	# 3. Hero District Landmark (grounded with a stone plinth skirt; arcologies span the hex!)
	var mid_pt: Vector3 = path_pts[path_pts.size() / 2]
	var prev_mid: Vector3 = path_pts[maxi(0, path_pts.size() / 2 - 1)]
	var mid_tan := Vector3(mid_pt.x - prev_mid.x, 0.0, mid_pt.z - prev_mid.z)
	mid_tan = mid_tan.normalized() if mid_tan.length_squared() > 0.01 else Vector3(0.0, 0.0, -1.0)
	var mid_side := Vector3(mid_tan.z, 0.0, -mid_tan.x)
	var lm_wx: float = hex_center.x if d_id == "canopy_arcology" else (hex_center.x + mid_side.x * 16.5)
	var lm_wz: float = hex_center.z if d_id == "canopy_arcology" else (hex_center.z + mid_side.z * 16.5)
	var lm_wy: float = sample_world_height(lm_wx, lm_wz)
	var lm_local := Vector3(lm_wx - hex_center.x, lm_wy, lm_wz - hex_center.z)

	var custom_lm: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("biomes/%s/landmark" % d_id)
	if custom_lm != null:
		custom_lm.position = lm_local
		props_root.add_child(custom_lm)
	elif d_id == "canopy_arcology":
		_spawn_canopy_arcology_vault(
			props_root,
			hex_center,
			lm_wy,
			accent,
			stone_mat,
			canopy_mat,
			glow_mat,
			warm_lantern_mat
		)
	else:
		_spawn_district_landmark(
			props_root,
			d_id,
			lm_local,
			mid_pt - hex_center,
			accent,
			stone_mat,
			timber_mat,
			glow_mat,
			warm_lantern_mat
		)

	# 4. Solarpunk Trees & Bioluminescent Flora scattered outside the winding path
	var tree_target: int = int(district.get("tree_count", 8))
	var spawned_trees: int = 0
	var lm_keepout: float = 15.0 if d_id == "canopy_arcology" else 9.5
	for _attempt in range(tree_target * 4):
		if spawned_trees >= tree_target:
			break
		var ang: float = rng.randf_range(0.0, TAU)
		var rad: float = rng.randf_range(10.0, HEX_RADIUS * 0.80)
		var lx: float = cos(ang) * rad
		var lz: float = sin(ang) * rad
		var wx: float = hex_center.x + lx
		var wz: float = hex_center.z + lz
		if distance_to_path_xz(wx, wz, path_pts) < 6.4:
			continue
		if Vector2(lx - lm_local.x, lz - lm_local.z).length() < lm_keepout:
			continue
		var wy: float = sample_world_height(wx, wz)
		var tree_h: float = rng.randf_range(5.6, 8.8)
		var crown_r: float = rng.randf_range(2.6, 4.0)
		var t_pos := Vector3(lx, wy - 0.35, lz)

		var custom_tree: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("biomes/%s/tree_01" % d_id)
		if custom_tree == null:
			custom_tree = ASSET_LOADER_SCRIPT.try_instantiate_slot("garden/tree_01")
		if custom_tree != null:
			custom_tree.position = t_pos
			props_root.add_child(custom_tree)
		else:
			_spawn_tree_placeholder(props_root, t_pos, tree_h, crown_r, trunk_mat, canopy_mat)
		spawned_trees += 1

	# 5. Glowing Bioluminescent Mushroom / Wildflower Clusters in signature colors!
	var flora_colors: Array[Color] = [
		Color(0.09, 0.91, 0.89),
		Color(0.96, 0.18, 0.69),
		Color(0.80, 0.00, 1.00),
		accent,
	]
	var flora_target: int = int(district.get("flora_count", 8))
	for f_idx in range(flora_target):
		var ang_f: float = rng.randf_range(0.0, TAU)
		var rad_f: float = rng.randf_range(6.0, HEX_RADIUS * 0.82)
		var lx_f: float = cos(ang_f) * rad_f
		var lz_f: float = sin(ang_f) * rad_f
		var wx_f: float = hex_center.x + lx_f
		var wz_f: float = hex_center.z + lz_f
		if distance_to_path_xz(wx_f, wz_f, path_pts) < 3.8:
			continue
		var wy_f: float = sample_world_height(wx_f, wz_f)
		var f_pos := Vector3(lx_f, wy_f - 0.15, lz_f)
		var col: Color = flora_colors[(f_idx + wing_code.unicode_at(0)) % flora_colors.size()]
		_spawn_biolum_cluster(props_root, f_pos, col, stone_mat)


static func _spawn_lantern_placeholder(
	parent: Node3D,
	local_pos: Vector3,
	timber_mat: StandardMaterial3D,
	warm_lantern_mat: StandardMaterial3D,
	stone_mat: StandardMaterial3D
) -> void:
	var plinth := MeshInstance3D.new()
	var pl_cyl := CylinderMesh.new()
	pl_cyl.top_radius = 0.28
	pl_cyl.bottom_radius = 0.36
	pl_cyl.height = 1.1
	plinth.mesh = pl_cyl
	plinth.material_override = stone_mat
	plinth.position = local_pos + Vector3(0.0, -0.35, 0.0)
	parent.add_child(plinth)

	var post := MeshInstance3D.new()
	var p_cyl := CylinderMesh.new()
	p_cyl.top_radius = 0.09
	p_cyl.bottom_radius = 0.13
	p_cyl.height = 3.2
	post.mesh = p_cyl
	post.material_override = timber_mat
	post.position = local_pos + Vector3(0.0, 1.6, 0.0)
	parent.add_child(post)

	var bulb := MeshInstance3D.new()
	var sph := SphereMesh.new()
	sph.radius = 0.28
	sph.height = 0.56
	bulb.mesh = sph
	bulb.material_override = warm_lantern_mat
	bulb.position = local_pos + Vector3(0.0, 3.35, 0.0)
	parent.add_child(bulb)


static func _spawn_tree_placeholder(
	parent: Node3D,
	local_pos: Vector3,
	tree_h: float,
	crown_r: float,
	trunk_mat: StandardMaterial3D,
	canopy_mat: StandardMaterial3D
) -> void:
	var trunk := MeshInstance3D.new()
	var t_cyl := CylinderMesh.new()
	t_cyl.top_radius = 0.24
	t_cyl.bottom_radius = 0.48
	t_cyl.height = tree_h
	trunk.mesh = t_cyl
	trunk.material_override = trunk_mat
	trunk.position = local_pos + Vector3(0.0, tree_h * 0.5, 0.0)
	parent.add_child(trunk)

	var c1 := MeshInstance3D.new()
	var s1 := SphereMesh.new()
	s1.radius = crown_r
	s1.height = crown_r * 2.0
	s1.radial_segments = 10
	s1.rings = 6
	c1.mesh = s1
	c1.material_override = canopy_mat
	c1.position = local_pos + Vector3(0.0, tree_h + crown_r * 0.35, 0.0)
	c1.scale = Vector3(1.15, 0.78, 1.15)
	parent.add_child(c1)

	var c2 := MeshInstance3D.new()
	var s2 := SphereMesh.new()
	s2.radius = crown_r * 0.66
	s2.height = crown_r * 1.32
	s2.radial_segments = 8
	s2.rings = 5
	c2.mesh = s2
	c2.material_override = canopy_mat
	c2.position = local_pos + Vector3(crown_r * 0.32, tree_h + crown_r * 0.85, -crown_r * 0.18)
	parent.add_child(c2)


static func _spawn_biolum_cluster(
	parent: Node3D,
	local_pos: Vector3,
	col: Color,
	stem_mat: StandardMaterial3D
) -> void:
	var bloom_mat := StandardMaterial3D.new()
	bloom_mat.albedo_color = col
	bloom_mat.emission_enabled = true
	bloom_mat.emission = col
	bloom_mat.emission_energy_multiplier = 1.25

	for k in range(3):
		var a: float = float(k) * (TAU / 3.0)
		var h: float = 0.65 + float(k) * 0.25
		var off := Vector3(cos(a) * 0.55, 0.0, sin(a) * 0.55)

		var stem := MeshInstance3D.new()
		var st_cyl := CylinderMesh.new()
		st_cyl.top_radius = 0.06
		st_cyl.bottom_radius = 0.10
		st_cyl.height = h
		stem.mesh = st_cyl
		stem.material_override = stem_mat
		stem.position = local_pos + off + Vector3(0.0, h * 0.5, 0.0)
		parent.add_child(stem)

		var cap := MeshInstance3D.new()
		var cap_sph := SphereMesh.new()
		cap_sph.radius = 0.36 + float(k % 2) * 0.14
		cap_sph.height = 0.36
		cap_sph.is_hemisphere = true
		cap.mesh = cap_sph
		cap.material_override = bloom_mat
		cap.position = local_pos + off + Vector3(0.0, h, 0.0)
		parent.add_child(cap)


static func _spawn_district_landmark(
	parent: Node3D,
	district_id: String,
	local_pos: Vector3,
	path_mid_local: Vector3,
	accent: Color,
	stone_mat: StandardMaterial3D,
	timber_mat: StandardMaterial3D,
	glow_mat: StandardMaterial3D,
	warm_lantern_mat: StandardMaterial3D
) -> void:
	# Grounded stone foundation skirt extending 2.4m below terrain surface
	var skirt := MeshInstance3D.new()
	var sk_cyl := CylinderMesh.new()
	sk_cyl.top_radius = 5.4
	sk_cyl.bottom_radius = 6.0
	sk_cyl.height = 2.6
	sk_cyl.radial_segments = 6 if district_id == "prism_promenade" else 12
	skirt.mesh = sk_cyl
	skirt.material_override = stone_mat
	skirt.position = local_pos + Vector3(0.0, -1.1, 0.0)
	parent.add_child(skirt)

	if district_id == "luminous_hollow":
		# Glowing mirror pool rimmed by tall bioluminescent crystal spires
		var pool := MeshInstance3D.new()
		var p_cyl := CylinderMesh.new()
		p_cyl.top_radius = 4.6
		p_cyl.bottom_radius = 4.6
		p_cyl.height = 0.18
		pool.mesh = p_cyl
		pool.material_override = glow_mat
		pool.position = local_pos + Vector3(0.0, 0.22, 0.0)
		parent.add_child(pool)
	elif district_id == "prism_promenade":
		# Sleek neon study pavilion spires angled inward over a study platform
		for k in range(3):
			var ang: float = float(k) * (TAU / 3.0)
			var arch := MeshInstance3D.new()
			var b := BoxMesh.new()
			b.size = Vector3(0.45, 7.2, 0.45)
			arch.mesh = b
			arch.material_override = glow_mat
			arch.position = local_pos + Vector3(cos(ang) * 3.8, 3.2, sin(ang) * 3.8)
			arch.rotation = Vector3(0.0, -ang, deg_to_rad(16.0))
			parent.add_child(arch)
	elif district_id == "skybridge_pass":
		# Scenic arched sky-gateway spanning over the middle of the winding path
		var gate_pos := Vector3(path_mid_local.x, path_mid_local.y, path_mid_local.z)
		for side_s in [-1.0, 1.0]:
			var pil := MeshInstance3D.new()
			var p_box := BoxMesh.new()
			p_box.size = Vector3(0.95, 7.4, 0.95)
			pil.mesh = p_box
			pil.material_override = stone_mat
			pil.position = gate_pos + Vector3(side_s * 4.6, 2.8, 0.0)
			parent.add_child(pil)
		var lintel := MeshInstance3D.new()
		var l_box := BoxMesh.new()
		l_box.size = Vector3(10.6, 0.65, 1.1)
		lintel.mesh = l_box
		lintel.material_override = glow_mat
		lintel.position = gate_pos + Vector3(0.0, 6.4, 0.0)
		parent.add_child(lintel)
	else:
		# Alpine Solarpunk Gazebo / Meadow Overlook Pavilion
		for k in range(4):
			var ang: float = float(k) * (TAU / 4.0) + (PI * 0.25)
			var col := MeshInstance3D.new()
			var c_cyl := CylinderMesh.new()
			c_cyl.top_radius = 0.22
			c_cyl.bottom_radius = 0.28
			c_cyl.height = 4.0
			col.mesh = c_cyl
			col.material_override = timber_mat
			col.position = local_pos + Vector3(cos(ang) * 3.4, 2.0, sin(ang) * 3.4)
			parent.add_child(col)

		var roof := MeshInstance3D.new()
		var r_cyl := CylinderMesh.new()
		r_cyl.top_radius = 0.4
		r_cyl.bottom_radius = 5.4
		r_cyl.height = 2.2
		r_cyl.radial_segments = 6
		roof.mesh = r_cyl
		var roof_mat := StandardMaterial3D.new()
		roof_mat.albedo_color = accent.lerp(Color(0.22, 0.34, 0.32), 0.72)
		roof_mat.roughness = 0.84
		roof.material_override = roof_mat
		roof.position = local_pos + Vector3(0.0, 5.0, 0.0)
		parent.add_child(roof)

		var hang_orb := MeshInstance3D.new()
		var ho_sph := SphereMesh.new()
		ho_sph.radius = 0.42
		ho_sph.height = 0.84
		hang_orb.mesh = ho_sph
		hang_orb.material_override = warm_lantern_mat
		hang_orb.position = local_pos + Vector3(0.0, 3.65, 0.0)
		parent.add_child(hang_orb)


## Monumental Outer-Ring Canopy Arcology: opaque dark-metallic lattice vaults framing
## a giant circular open-sky oculus draped in cascading foliage, elevated sky-bridges,
## warm city terraces, and a calm lotus reflection pool below.
static func _spawn_canopy_arcology_vault(
	parent: Node3D,
	hex_center: Vector3,
	center_y: float,
	accent: Color,
	stone_mat: StandardMaterial3D,
	foliage_mat: StandardMaterial3D,
	glow_mat: StandardMaterial3D,
	warm_lantern_mat: StandardMaterial3D
) -> void:
	var metal_mat := StandardMaterial3D.new()
	metal_mat.albedo_color = Color(0.14, 0.16, 0.22)
	metal_mat.metallic = 0.45
	metal_mat.roughness = 0.68

	var pool_mat := StandardMaterial3D.new()
	pool_mat.albedo_color = Color(0.06, 0.24, 0.34, 0.92)
	pool_mat.roughness = 0.12
	pool_mat.metallic = 0.25
	pool_mat.emission_enabled = true
	pool_mat.emission = Color(0.08, 0.42, 0.56)
	pool_mat.emission_energy_multiplier = 0.55

	# 1. Serene Ground Reflective Lotus Pool + Carved Stone Basin Skirt
	var basin := MeshInstance3D.new()
	var b_cyl := CylinderMesh.new()
	b_cyl.top_radius = 12.2
	b_cyl.bottom_radius = 13.0
	b_cyl.height = 2.6
	b_cyl.radial_segments = 24
	basin.mesh = b_cyl
	basin.material_override = stone_mat
	basin.position = Vector3(0.0, center_y - 1.0, 0.0)
	parent.add_child(basin)

	var water := MeshInstance3D.new()
	var w_cyl := CylinderMesh.new()
	w_cyl.top_radius = 11.2
	w_cyl.bottom_radius = 11.2
	w_cyl.height = 0.16
	w_cyl.radial_segments = 24
	water.mesh = w_cyl
	water.material_override = pool_mat
	water.position = Vector3(0.0, center_y + 0.32, 0.0)
	parent.add_child(water)

	# 3 Floating Solarpunk Lotus Pads on the calm pool
	for p_i in range(3):
		var pa: float = float(p_i) * (TAU / 3.0) + 0.5
		var pad := MeshInstance3D.new()
		var pad_cyl := CylinderMesh.new()
		pad_cyl.top_radius = 1.65 - float(p_i) * 0.2
		pad_cyl.bottom_radius = 1.55 - float(p_i) * 0.2
		pad_cyl.height = 0.10
		pad.mesh = pad_cyl
		pad.material_override = foliage_mat
		pad.position = Vector3(cos(pa) * 5.2, center_y + 0.44, sin(pa) * 5.2)
		parent.add_child(pad)

	# 2. Overhead Massive Open-Sky Circular Oculus Ring (or drop-in Blender override)
	var oculus_y: float = center_y + 34.0
	var custom_oculus: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("biomes/canopy_arcology/oculus_ring")
	if custom_oculus != null:
		custom_oculus.position = Vector3(0.0, oculus_y, 0.0)
		parent.add_child(custom_oculus)
	else:
		# Outer structural ring (opening radius ~19m wide straight to the cosmic sky!)
		var inner_ring := MeshInstance3D.new()
		var ir_tor := TorusMesh.new()
		ir_tor.inner_radius = 19.0
		ir_tor.outer_radius = 23.0
		ir_tor.rings = 32
		ir_tor.ring_segments = 12
		inner_ring.mesh = ir_tor
		inner_ring.material_override = metal_mat
		inner_ring.position = Vector3(0.0, oculus_y, 0.0)
		inner_ring.scale = Vector3(1.0, 2.2, 1.0)
		parent.add_child(inner_ring)

		var outer_ring := MeshInstance3D.new()
		var or_tor := TorusMesh.new()
		or_tor.inner_radius = 29.0
		or_tor.outer_radius = 33.5
		or_tor.rings = 32
		or_tor.ring_segments = 12
		outer_ring.mesh = or_tor
		outer_ring.material_override = metal_mat
		outer_ring.position = Vector3(0.0, oculus_y - 2.0, 0.0)
		outer_ring.scale = Vector3(1.0, 2.0, 1.0)
		parent.add_child(outer_ring)

		# Subtle cyan/warm rim lighting under the oculus opening
		var glow_rim := MeshInstance3D.new()
		var gr_tor := TorusMesh.new()
		gr_tor.inner_radius = 18.6
		gr_tor.outer_radius = 19.2
		gr_tor.rings = 32
		glow_rim.mesh = gr_tor
		glow_rim.material_override = glow_mat
		glow_rim.position = Vector3(0.0, oculus_y - 0.8, 0.0)
		parent.add_child(glow_rim)

	# 3. 6 Opaque Lattice Vault Ribs buttressed cleanly into perimeter hills + Cascading Greenery
	for k in range(6):
		var ang: float = float(k) * (TAU / 6.0) + (PI / 6.0)
		var dir_xz := Vector3(cos(ang), 0.0, sin(ang))
		var base_xz := dir_xz * 47.0
		var base_h: float = sample_world_height(hex_center.x + base_xz.x, hex_center.z + base_xz.z)

		# Buttress tower with deep 6m foundation skirt
		var pillar := MeshInstance3D.new()
		var p_box := BoxMesh.new()
		p_box.size = Vector3(3.2, 22.0, 4.2)
		pillar.mesh = p_box
		pillar.material_override = metal_mat
		pillar.position = Vector3(base_xz.x, base_h + 7.5, base_xz.z)
		pillar.rotation.y = -ang
		parent.add_child(pillar)

		# Sweeping lattice rib bridging from top of buttress up to the overhead oculus ring
		var p_start := Vector3(base_xz.x, base_h + 17.5, base_xz.z)
		var p_end := dir_xz * 21.0 + Vector3(0.0, oculus_y - 0.4, 0.0)
		var span: Vector3 = p_end - p_start
		var rib := MeshInstance3D.new()
		var r_box := BoxMesh.new()
		r_box.size = Vector3(2.2, 1.4, span.length())
		rib.mesh = r_box
		rib.material_override = metal_mat
		rib.position = (p_start + p_end) * 0.5
		rib.basis = Basis.looking_at(span.normalized(), Vector3.UP)
		parent.add_child(rib)

		# Warm city-window balcony tiers along each buttress column
		for tier_i in range(2):
			var lit := MeshInstance3D.new()
			var l_box := BoxMesh.new()
			l_box.size = Vector3(3.5, 0.55, 4.4)
			lit.mesh = l_box
			lit.material_override = warm_lantern_mat
			lit.position = Vector3(base_xz.x, base_h + 4.5 + float(tier_i) * 5.2, base_xz.z)
			lit.rotation.y = -ang
			parent.add_child(lit)

		# Cascading hanging greenery spilling over the oculus lip (`height = radius * 2.0`!)
		var vine := MeshInstance3D.new()
		var v_sph := SphereMesh.new()
		v_sph.radius = 2.6
		v_sph.height = 5.2
		v_sph.radial_segments = 10
		v_sph.rings = 6
		vine.mesh = v_sph
		vine.material_override = foliage_mat
		vine.position = dir_xz * 19.6 + Vector3(0.0, oculus_y - 2.6, 0.0)
		vine.scale = Vector3(1.1, 1.8, 1.1)
		parent.add_child(vine)

	# 4. Elevated Sweeping Sky-Bridge crossing the arcology atrium
	var bridge_y: float = center_y + 13.5
	var custom_bridge: Node3D = ASSET_LOADER_SCRIPT.try_instantiate_slot("biomes/canopy_arcology/sky_bridge")
	if custom_bridge != null:
		custom_bridge.position = Vector3(0.0, bridge_y, 0.0)
		parent.add_child(custom_bridge)
	else:
		var bridge := MeshInstance3D.new()
		var br_box := BoxMesh.new()
		br_box.size = Vector3(5.2, 0.9, 68.0)
		bridge.mesh = br_box
		bridge.material_override = metal_mat
		bridge.position = Vector3(0.0, bridge_y, 0.0)
		bridge.rotation.y = deg_to_rad(32.0)
		parent.add_child(bridge)

		var trim_b := MeshInstance3D.new()
		var tb_box := BoxMesh.new()
		tb_box.size = Vector3(5.4, 0.20, 68.0)
		trim_b.mesh = tb_box
		trim_b.material_override = glow_mat
		trim_b.position = Vector3(0.0, bridge_y - 0.50, 0.0)
		trim_b.rotation.y = deg_to_rad(32.0)
		parent.add_child(trim_b)

		var bush_b := MeshInstance3D.new()
		var bb_sph := SphereMesh.new()
		bb_sph.radius = 1.9
		bb_sph.height = 3.8
		bush_b.mesh = bb_sph
		bush_b.material_override = foliage_mat
		bush_b.position = Vector3(2.8, bridge_y + 0.6, -9.0)
		parent.add_child(bush_b)
