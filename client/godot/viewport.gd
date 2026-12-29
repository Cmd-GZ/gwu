extends RefCounted

# 世界坐标保留为双精度，最后才转换为 Godot 的屏幕向量。
var center_x := 0.0
var center_y := 0.0
var scale := Vector2.ONE
var rect := Rect2()
var bounds := [-5., 5., -3., 3.]
var magnification := Vector2.ONE
var padding := Vector2.ZERO


func reset(area: Vector2, limits: Array) -> void:
	bounds = limits.duplicate()
	center_x = (bounds[0] + bounds[1]) / 2.0
	center_y = (bounds[2] + bounds[3]) / 2.0
	magnification = Vector2.ONE
	resize(area)


func resize(area: Vector2) -> void:
	var width: float = bounds[1] - bounds[0]
	var height: float = bounds[3] - bounds[2]
	var inner := area - 2 * padding
	var base := maxf(0.01, minf(inner.x / width, inner.y / height))
	rect = Rect2(Vector2.ZERO, area)
	scale = magnification * base


func project(x: float, y: float) -> Vector2:
	# 防止合法但特别大的函数值溢出单精度屏幕坐标。
	return rect.get_center() + Vector2(clampf((x - center_x) * scale.x, -1e7, 1e7),
			clampf((center_y - y) * scale.y, -1e7, 1e7))


func pan(delta: Vector2) -> void:
	center_x -= delta.x / scale.x
	center_y += delta.y / scale.y


func zoom(focus: Vector2, factor: Vector2) -> void:
	var before := scale
	magnification = (magnification * factor).clampf(0.125, 256.0)
	resize(rect.size)
	# 调整中心，保持指针下的世界坐标不变。
	pan((focus - rect.get_center()) * (Vector2.ONE - scale / before))


static func grid_step(unit: float, preferred: float) -> float:
	var raw := preferred / unit
	var decade := pow(10.0, floor(log(raw) / log(10.0)))
	for step in [1., 2., 5., 10.]:
		if step * decade >= raw * 0.999:
			return step * decade
	return 10.0 * decade
