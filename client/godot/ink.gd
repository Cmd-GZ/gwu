extends RefCounted

# 在黑底上只给有数学含义的对象上色。控件共用同一种悬停与焦点反馈。
const PAPER := Color("030405")
const HAIRLINE := Color("252b2f")
const TEXT := Color("eef1f3")
const SOFT := Color("aab4bc")
const FAINT := Color("87919a")
const BLUE := Color("55c8e8")
const GOLD := Color("ffdf32")
const RED := Color("ff7052")
const GRID := Color("163e4b")
const ROMAN := preload("res://assets/cmunrm.otf")
const ITALIC := preload("res://assets/cmunti.otf")


static func ui_font() -> SystemFont:
	var font := SystemFont.new()
	font.font_names = PackedStringArray([
		"Noto Sans CJK SC", "PingFang SC", "Microsoft YaHei UI", "Droid Sans Fallback", "sans-serif"
	])
	return font


static func surface(color: Color, radius := 0, border := Color.TRANSPARENT) -> StyleBoxFlat:
	var box := StyleBoxFlat.new()
	box.bg_color = color
	box.set_corner_radius_all(radius)
	if border.a > 0.0:
		box.set_border_width_all(1)
		box.border_color = border
	return box


static func button(caption: String, hint: String, action: Callable, accent := false) -> Button:
	var b := Button.new()
	b.text = caption
	b.tooltip_text = hint
	b.accessibility_name = hint
	b.mouse_default_cursor_shape = Control.CURSOR_POINTING_HAND
	b.pressed.connect(action)
	b.add_theme_font_size_override("font_size", 16 if accent else 15)
	var idle := BLUE if accent else Color.TRANSPARENT
	b.add_theme_stylebox_override("normal", surface(idle, 4))
	b.add_theme_stylebox_override("hover", surface(Color("87def2") if accent else Color("1a2125"), 4))
	b.add_theme_stylebox_override("pressed", surface(Color("46afce") if accent else Color.TRANSPARENT, 4))
	b.add_theme_stylebox_override("focus", surface(Color.TRANSPARENT, 4, Color("8ecfe3")))
	b.add_theme_stylebox_override("disabled", surface(Color("22353c") if accent else Color.TRANSPARENT, 4))
	for state in ["font_color", "font_hover_color", "font_pressed_color", "font_focus_color"]:
		b.add_theme_color_override(state, PAPER if accent else TEXT)
	b.add_theme_color_override("font_disabled_color", FAINT)
	return b


static func icon(b: Button, name: String, right := false) -> void:
	b.draw.connect(func():
		if name == "down" and b.disabled:
			return
		var p := b.size / 2.0
		if right and not b.text.is_empty():
			p.x = b.size.x - (23 if name == "launch" else 13)
		var color := FAINT if b.disabled else (BLUE if b.is_hovered() or b.button_pressed else SOFT)
		if name == "launch":
			color = PAPER if not b.disabled else FAINT
		glyph(b, p, name, color)
	)


# 线条图标也用于窄屏，按钮的可点击区独立于图标的边长。
static func glyph(b: CanvasItem, p: Vector2, name: String, color: Color) -> void:
	b.draw_set_transform(p)
	match name:
		"down":
			b.draw_polyline(PackedVector2Array([Vector2(-4,-2), Vector2(0,2), Vector2(4,-2)]), color, 1.6, true)
		"grid":
			b.draw_rect(Rect2(-9,-9,18,18), color, false, 1.4, true)
			for a in [-3,3]:
				b.draw_line(Vector2(a,-9),Vector2(a,9),color,1.3,true)
				b.draw_line(Vector2(-9,a),Vector2(9,a),color,1.3,true)
		"add", "minus":
			b.draw_line(Vector2(-8,0),Vector2(8,0),color,1.75,true)
			if name == "add":
				b.draw_line(Vector2(0,-8),Vector2(0,8),color,1.75,true)
		"reset":
			for x in [-1,1]:
				for y in [-1,1]:
					b.draw_polyline(PackedVector2Array([Vector2(x*4,y*9),Vector2(x*9,y*9),Vector2(x*9,y*4)]),color,1.7,true)
			b.draw_circle(Vector2.ZERO,2.6,color,true,-1,true)
		"help":
			b.draw_arc(Vector2.ZERO,10,0,TAU,48,color,1.5,true)
			b.draw_string(ROMAN, Vector2(-9,6), "?", HORIZONTAL_ALIGNMENT_CENTER, 18, 19, color)
		"close":
			for s in [-1,1]:
				b.draw_line(Vector2(-6,-6*s), Vector2(6,6*s), color, 1.6, true)
		"launch":
			b.draw_line(Vector2(-8,0),Vector2(8,0),color,2,true)
			b.draw_polyline(PackedVector2Array([Vector2(1,-7),Vector2(8,0),Vector2(1,7)]),color,2,true)
		"keyboard":
			b.draw_rect(Rect2(-11,-8,22,16), color, false, 1.4, true)
			for i in [-7,-3,1,5]:
				for j in [-5,-1]:
					b.draw_rect(Rect2(i,j,2,2), color)
			b.draw_line(Vector2(-6,4),Vector2(6,4),color,1.6,true)
		"book":
			for x in [-1,1]:
				var pts := PackedVector2Array([Vector2(0,-6),Vector2(x*3,-8),Vector2(x*10,-8),
						Vector2(x*10,7),Vector2(x*4,7),Vector2(0,9),Vector2(0,-6)])
				b.draw_polyline(pts, color, 1.5, true)
		"replay":
			b.draw_arc(Vector2.ZERO,8,-PI*0.78,PI*0.98,40,color,1.6,true)
			b.draw_polyline(PackedVector2Array([Vector2(-6,-10),Vector2(-6,-4),Vector2(0,-4)]),color,1.65,true)
	b.draw_set_transform(Vector2.ZERO)
