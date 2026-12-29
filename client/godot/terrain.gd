extends RefCounted

# 仅供绘制。圆盘和弹坑都以世界坐标保存，缩放只改变投影。
# 练习场的每个坑都从实心地形的边缘开口，贯通时可能切出多块。
var pieces: Array[PackedVector2Array] = []


static func _circle(disc: Dictionary, steps: int) -> PackedVector2Array:
	var points := PackedVector2Array()
	var center := Vector2(disc.x, disc.y)
	for i in steps:
		points.append(center + float(disc.radius) * Vector2.from_angle(TAU * i / steps))
	return points


func rebuild(discs: Array) -> void:
	pieces.clear()
	for disc in discs:
		if disc.kind == "obstacle":
			pieces.append(_circle(disc, 192))
	for disc in discs:
		if disc.kind == "hole":
			cut(disc)


func cut(hole: Dictionary) -> void:
	var circle := _circle(hole, 96)
	var next: Array[PackedVector2Array] = []
	for piece in pieces:
		next.append_array(Geometry2D.clip_polygons(piece, circle))
	pieces = next


func draw(canvas: Control, camera: RefCounted) -> void:
	for piece in pieces:
		var screen := PackedVector2Array()
		for point in piece:
			screen.append(camera.project(point.x, point.y))
		canvas.draw_colored_polygon(screen, Color("1a2025"))
		screen.append(screen[0])
		canvas.draw_polyline(screen, Color("bbc2c7"), 1.35, true)
