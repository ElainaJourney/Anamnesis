// =============================================================================
// dream_nebula_sky.gdshader — Painterly Cosmic Dream Nebula & Twinkling Stars
// =============================================================================
// Crafted in Anamnesis / Loci's signature palette:
//   - Deep Ink Night Sky (#060410)
//   - Cosmic Purple Nebula (#cc00ff)
//   - Hot Pastel Magenta Ribbons (#f42eb1)
//   - Electric Cyan Stardust & Aurora (#17e8e2)
// Runs at full speed in GL Compatibility (Mac, Steam Deck, Quest VR, Linux, Win)!
// =============================================================================

shader_type sky;

uniform vec3 sky_deep : source_color = vec3(0.025, 0.015, 0.065);
uniform vec3 sky_horizon : source_color = vec3(0.18, 0.055, 0.28);
uniform vec3 nebula_purple : source_color = vec3(0.55, 0.08, 0.78);
uniform vec3 nebula_pink : source_color = vec3(0.95, 0.18, 0.69);
uniform vec3 nebula_cyan : source_color = vec3(0.09, 0.91, 0.89);

float hash31(vec3 p) {
	p = fract(p * vec3(443.897, 441.423, 437.195));
	p += dot(p, p.yzx + 19.19);
	return fract((p.x + p.y) * p.z);
}

float noise3(vec3 p) {
	vec3 i = floor(p);
	vec3 f = fract(p);
	f = f * f * (3.0 - 2.0 * f);

	float n000 = hash31(i + vec3(0.0, 0.0, 0.0));
	float n100 = hash31(i + vec3(1.0, 0.0, 0.0));
	float n010 = hash31(i + vec3(0.0, 1.0, 0.0));
	float n110 = hash31(i + vec3(1.0, 1.0, 0.0));
	float n001 = hash31(i + vec3(0.0, 0.0, 1.0));
	float n101 = hash31(i + vec3(1.0, 0.0, 1.0));
	float n011 = hash31(i + vec3(0.0, 1.0, 1.0));
	float n111 = hash31(i + vec3(1.0, 1.0, 1.0));

	float nx00 = mix(n000, n100, f.x);
	float nx10 = mix(n010, n110, f.x);
	float nx01 = mix(n001, n101, f.x);
	float nx11 = mix(n011, n111, f.x);
	float nxy0 = mix(nx00, nx10, f.y);
	float nxy1 = mix(nx01, nx11, f.y);
	return mix(nxy0, nxy1, f.z);
}

float fbm(vec3 p) {
	float v = 0.0;
	float a = 0.52;
	for (int i = 0; i < 4; i++) {
		v += a * noise3(p);
		p = p * 2.05 + vec3(1.7, 9.2, 4.3);
		a *= 0.5;
	}
	return v;
}

void sky() {
	vec3 d = normalize(EYEDIR);

	// 1. Cozy twilight-to-cosmic base gradient
	float h_curve = pow(1.0 - abs(d.y), 2.4);
	vec3 col = mix(sky_deep, sky_horizon, h_curve * 0.85);

	// 2. Swirling painterly nebula ribbons drifting slowly across the dream sky
	vec3 q = d * 2.6 + vec3(TIME * 0.004, TIME * 0.002, -TIME * 0.003);
	float n1 = fbm(q);
	float n2 = fbm(q * 1.45 + vec3(n1 * 1.8, -n1 * 1.2, 2.4));

	float band = smoothstep(0.36, 0.82, n2);
	float pink_wisp = smoothstep(0.54, 0.86, n1 * n2 * 1.65);
	float cyan_ribbon = smoothstep(0.58, 0.90, fbm(d * 3.8 + vec3(n2 * 1.5, TIME * 0.006, 5.1)));

	// Keep the lower void calmer so giant floating hexes stand out cleanly
	float upper_mask = smoothstep(-0.35, 0.35, d.y);
	col += nebula_purple * band * 0.42 * (0.45 + 0.55 * upper_mask);
	col += nebula_pink * pink_wisp * 0.38 * upper_mask;
	col += nebula_cyan * cyan_ribbon * 0.28 * upper_mask;

	// 3. Soft glowing dream moon high in the northwest nebula
	vec3 moon_dir = normalize(vec3(-0.42, 0.52, -0.74));
	float m_dot = max(dot(d, moon_dir), 0.0);
	float moon_halo = pow(m_dot, 18.0) * 0.32 + pow(m_dot, 140.0) * 0.55;
	float moon_disc = smoothstep(0.9982, 0.9989, m_dot);
	col += mix(nebula_cyan, vec3(0.95, 0.96, 1.0), 0.72) * moon_halo;
	col = mix(col, vec3(0.94, 0.99, 1.0), moon_disc * 0.92);

	// 4. Crisp twinkling starfield across the entire cosmic dome
	vec3 star_cell = floor(d * 195.0);
	float s_rnd = hash31(star_cell);
	if (s_rnd > 0.986) {
		vec3 cell_center = normalize(star_cell + vec3(0.5));
		float dist = length(d - cell_center) * 195.0;
		float star_pt = smoothstep(0.36, 0.05, dist);
		float twinkle = 0.65 + 0.35 * sin(TIME * (1.8 + fract(s_rnd * 91.7) * 3.5) + s_rnd * 100.0);
		vec3 star_tint = mix(vec3(1.0, 0.95, 1.0), mix(nebula_cyan, nebula_pink, fract(s_rnd * 37.3)), 0.38);
		col += star_tint * star_pt * twinkle * 1.15;
	}

	COLOR = col;
}
