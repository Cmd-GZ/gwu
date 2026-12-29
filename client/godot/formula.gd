extends Control

# 排版纯文本，指数的分组由房间解析器给出，不在客户端重做语法分析。
const Ink := preload("res://ink.gd")
var notation := ""
var expression := ""
var levels := PackedInt32Array()


func display(left: String, right: String, powers: Array = []) -> void:
	notation = left
	expression = right
	levels = script_levels(right, powers)
	queue_redraw()


# -1 隐藏已排版的 ^。两层以上的指数保留原文，避免字号过小或改变结合顺序。
static func script_levels(source: String, powers: Array) -> PackedInt32Array:
	var result := PackedInt32Array()
	if powers.is_empty() or source.length() > 512:
		return result
	result.resize(source.length())
	for power in powers:
		var start := int(power.caret)
		var end := int(power.end)
		if start < 0 or end > source.length() or end <= start+1 or source[start] != "^":
			return PackedInt32Array()
		for i in range(start+1, end):
			result[i] += 1
			if result[i] > 2:
				return PackedInt32Array()
	for power in powers:
		result[int(power.caret)] = -1
	return result


static func _letter(c: String) -> bool:
	return c.to_lower() != c.to_upper()


func _draw() -> void:
	if expression.is_empty() or size.x <= 0:
		return
	var prefix := notation + " = "
	var text := prefix + expression.strip_edges()
	var offset := prefix.length() - (expression.length() - expression.strip_edges(true, false).length())
	var available := size.x - 6.0
	# 编辑栏始终保留星号。排版中把数字系数后面的乘号改成薄空格。
	var letters := PackedStringArray()
	var fonts: Array[Font] = []
	var scripts := PackedInt32Array()
	for i in mini(512, text.length()):
		var level := levels[i-offset] if i >= prefix.length() and not levels.is_empty() else 0
		if level < 0:
			continue
		var c := text[i]
		var prev := text[i-1] if i else ""
		var next := text[i+1] if i+1 < text.length() else ""
		if c == "*":
			c = " " if prev.is_valid_int() and (_letter(next) or next == "(") else "·"
		if c == "-":
			c = "−"
		letters.append(c)
		scripts.append(level)
		fonts.append(Ink.ITALIC if _letter(c) and not _letter(prev) and not _letter(next) else Ink.ROMAN)
	var font_size := 30 if size.x > 780 else 23
	var total := 0.0
	var widths := PackedFloat32Array()
	var sizes := PackedInt32Array()
	while font_size >= 14:
		total = 0
		widths.clear()
		sizes = PackedInt32Array([font_size, maxi(11, roundi(font_size*0.72)), maxi(9, roundi(font_size*0.54))])
		for i in letters.size():
			var px := sizes[scripts[i]]
			var w := fonts[i].get_string_size(letters[i], HORIZONTAL_ALIGNMENT_LEFT, -1, px).x
			if i+1 < letters.size() and scripts[i+1] != scripts[i]:
				w += 1.5
			widths.append(w)
			total += w
		if total <= available or font_size == 14:
			break
		font_size -= 1
	if total > available:
		while not widths.is_empty() and total + font_size > available:
			total -= widths[-1]
			widths.resize(widths.size()-1)
		letters.resize(widths.size())
		scripts.resize(widths.size())
		letters.append("…")
		scripts.append(0)
		widths.append(font_size)
		total += font_size
	var rise := PackedFloat32Array([0., roundf(font_size * 0.45), roundf(font_size * 0.80)])
	var baseline := 0.30 if levels.is_empty() else 0.42
	var pos := Vector2((size.x - total)*0.5, size.y*0.5 + font_size*baseline).round()
	for i in letters.size():
		var level := scripts[i]
		draw_string(fonts[i], (pos - Vector2(0, rise[level])).round(), letters[i],
				HORIZONTAL_ALIGNMENT_LEFT, -1, sizes[level], Ink.BLUE)
		pos.x += widths[i]
