# =============================================================================
# loci_theme.gd — Unified Cozy Cosmic HUD Theme for 3D Loci (Matches 2D App!)
# =============================================================================
# Applies Anamnesis's signature palette (#17e8e2 Cyan · #f42eb1 Hot Pink ·
# #cc00ff Cosmic Purple · #0a0816 Frosted Ink) to every panel, button, tab,
# and slider inside Godot so 2D Desktop & 3D Loci feel like ONE seamless app!
# =============================================================================

class_name LociTheme
extends RefCounted

const COL_BG := Color(0.06, 0.047, 0.118, 0.88)
const COL_BG_ELEV := Color(0.11, 0.086, 0.196, 0.92)
const COL_CYAN := Color(0.09, 0.91, 0.89, 1.0)
const COL_PINK := Color(0.96, 0.18, 0.69, 1.0)
const COL_PURPLE := Color(0.80, 0.0, 1.0, 1.0)
const COL_TEXT := Color(0.95, 0.94, 0.99, 1.0)
const COL_MUTED := Color(0.68, 0.64, 0.82, 1.0)


static func build_cosmic_theme() -> Theme:
	var t := Theme.new()
	t.default_font_size = 15

	# Frosted dark cosmic-ink PanelContainer with subtle electric cyan border
	var panel_sb := _rounded_box(COL_BG, Color(0.09, 0.91, 0.89, 0.38), 1, 12)
	panel_sb.shadow_color = Color(0.0, 0.0, 0.0, 0.42)
	panel_sb.shadow_size = 10
	t.set_stylebox("panel", "PanelContainer", panel_sb)

	# Sleek Buttons (normal / hover / pressed)
	var btn_normal := _rounded_box(COL_BG_ELEV, Color(0.60, 0.50, 0.88, 0.38), 1, 8)
	btn_normal.content_margin_left = 10
	btn_normal.content_margin_right = 10
	btn_normal.content_margin_top = 5
	btn_normal.content_margin_bottom = 5

	var btn_hover := _rounded_box(Color(0.16, 0.12, 0.28, 0.96), COL_CYAN, 1, 8)
	btn_hover.content_margin_left = 10
	btn_hover.content_margin_right = 10
	btn_hover.content_margin_top = 5
	btn_hover.content_margin_bottom = 5

	var btn_pressed := _rounded_box(Color(0.24, 0.10, 0.32, 0.98), COL_PINK, 1, 8)
	btn_pressed.content_margin_left = 10
	btn_pressed.content_margin_right = 10
	btn_pressed.content_margin_top = 5
	btn_pressed.content_margin_bottom = 5

	for cls in ["Button", "OptionButton"]:
		t.set_stylebox("normal", cls, btn_normal)
		t.set_stylebox("hover", cls, btn_hover)
		t.set_stylebox("pressed", cls, btn_pressed)
		t.set_stylebox("focus", cls, btn_hover)
		t.set_color("font_color", cls, COL_TEXT)
		t.set_color("font_hover_color", cls, Color.WHITE)
		t.set_color("font_pressed_color", cls, Color.WHITE)

	# TabContainer (Avatar Studio tabs!)
	var tab_panel := _rounded_box(Color(0.05, 0.04, 0.10, 0.72), Color(0.60, 0.50, 0.88, 0.26), 1, 10)
	var tab_sel := _rounded_box(Color(0.18, 0.12, 0.32, 0.98), COL_CYAN, 1, 8)
	tab_sel.content_margin_left = 10
	tab_sel.content_margin_right = 10
	tab_sel.content_margin_top = 5
	tab_sel.content_margin_bottom = 5
	var tab_unsel := _rounded_box(Color(0.08, 0.06, 0.15, 0.75), Color(0.45, 0.38, 0.68, 0.22), 1, 8)
	tab_unsel.content_margin_left = 10
	tab_unsel.content_margin_right = 10
	tab_unsel.content_margin_top = 5
	tab_unsel.content_margin_bottom = 5
	t.set_stylebox("panel", "TabContainer", tab_panel)
	t.set_stylebox("tab_selected", "TabContainer", tab_sel)
	t.set_stylebox("tab_unselected", "TabContainer", tab_unsel)
	t.set_stylebox("tab_hovered", "TabContainer", btn_hover)
	t.set_color("font_selected_color", "TabContainer", COL_CYAN)
	t.set_color("font_unselected_color", "TabContainer", COL_MUTED)

	# HSlider (glowing cyan fill bar!)
	var sl_bg := _rounded_box(Color(0.16, 0.13, 0.26, 0.9), Color(0.55, 0.45, 0.82, 0.25), 1, 4)
	sl_bg.content_margin_top = 3
	sl_bg.content_margin_bottom = 3
	var sl_fill := _rounded_box(COL_CYAN, COL_CYAN, 0, 4)
	sl_fill.content_margin_top = 3
	sl_fill.content_margin_bottom = 3
	t.set_stylebox("slider", "HSlider", sl_bg)
	t.set_stylebox("grabber_area", "HSlider", sl_fill)
	t.set_stylebox("grabber_area_highlight", "HSlider", _rounded_box(COL_PINK, COL_PINK, 0, 4))

	# Crisp white-lavender labels
	t.set_color("font_color", "Label", COL_TEXT)
	return t


static func _rounded_box(bg: Color, border: Color, border_w: int, radius: int) -> StyleBoxFlat:
	var sb := StyleBoxFlat.new()
	sb.bg_color = bg
	sb.border_color = border
	sb.border_width_left = border_w
	sb.border_width_top = border_w
	sb.border_width_right = border_w
	sb.border_width_bottom = border_w
	sb.corner_radius_top_left = radius
	sb.corner_radius_top_right = radius
	sb.corner_radius_bottom_right = radius
	sb.corner_radius_bottom_left = radius
	return sb
