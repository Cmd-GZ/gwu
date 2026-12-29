extends Control

const Ink := preload("res://ink.gd")
const Camera := preload("res://viewport.gd")
const Terrain := preload("res://terrain.gd")
const FLIGHT_SECONDS := 1.6
const FLASH_SECONDS := 0.55

signal landed
signal view_changed

var camera := Camera.new()
var show_grid := true
var world: Array = []
var discs: Array = []
var terrain := Terrain.new()
var before_shot: Array = []
var effects: Array = []
var applied := 0
var segments: Array = []
var preview := false
var stop := ""
var duration := 0.0
var elapsed := 0.0
var playing := false
var fingers := {}
var dragging := false
var user_moved := false


func _ready() -> void:
	mouse_default_cursor_shape = CURSOR_DRAG
	resized.connect(_resize)
	set_process(false)
	_resize()


func configure(plot: Dictionary, keep_camera := false) -> void:
	# 换房或重置后以房间下发的快照为准，不把上次的命中带进新地图。
	effects = []
	show_path([], "", true)
	discs = plot.get("discs", []).duplicate()
	terrain.rebuild(discs)
	world = plot.get("world", [])
	camera.bounds = plot.get("bounds", [-5., 5., -3., 3.])
	if not keep_camera:
		home()


func _resize() -> void:
	camera.padding = _margin()
	camera.resize(size)
	fingers.clear()
	dragging = false
	queue_redraw()


func home() -> void:
	camera.padding = _margin()
	camera.reset(size, camera.bounds)
	user_moved = false
	view_changed.emit()
	queue_redraw()


func _margin() -> Vector2:
	if world.is_empty():
		return Vector2.ZERO
	# 两轴分别缓慢增加留白，避免窗口刚跨过断点时地图反向缩小。
	var horizontal := clampf((size.x - 560.0) * 0.25, 0, 35)
	var vertical := clampf((size.y - 330.0) * 0.25, 0, 19)
	return Vector2(3 + horizontal, 4 + vertical)


func map_rect() -> Rect2:
	if world.is_empty():
		return Rect2(Vector2.ZERO, size)
	var corner := camera.project(world[0], world[3])
	return Rect2(corner, camera.project(world[1], world[2]) - corner)


func zoom_at(focus: Vector2, factor: float, mask := Vector2.ONE) -> void:
	camera.zoom(focus, Vector2.ONE + mask * (factor - 1.0))
	_changed()


func _changed() -> void:
	user_moved = true
	view_changed.emit()
	queue_redraw()


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouse and event.device == InputEvent.DEVICE_ID_EMULATION:
		return
	if event is InputEventMouseButton:
		if event.button_index == MOUSE_BUTTON_LEFT:
			dragging = event.pressed
			mouse_default_cursor_shape = CURSOR_MOVE if dragging else CURSOR_DRAG
			if dragging and get_viewport().gui_get_focus_owner():
				get_viewport().gui_release_focus()
		elif event.pressed and event.button_index in [MOUSE_BUTTON_WHEEL_UP, MOUSE_BUTTON_WHEEL_DOWN]:
			var step := 1.0 if event.button_index == MOUSE_BUTTON_WHEEL_UP else -1.0
			var mask := Vector2.ONE
			if event.shift_pressed or Input.is_key_pressed(KEY_X):
				mask = Vector2.RIGHT
			elif event.alt_pressed or Input.is_key_pressed(KEY_Y):
				mask = Vector2.DOWN
			zoom_at(event.position, pow(1.18, step * (event.factor if event.factor > 0 else 1.0)), mask)
	elif event is InputEventMouseMotion and dragging:
		camera.pan(event.relative)
		_changed()
	elif event is InputEventMagnifyGesture and fingers.size() < 2:
		zoom_at(event.position, event.factor)
	elif event is InputEventPanGesture and fingers.size() < 2:
		camera.pan(-event.delta * 12.0)
		_changed()
	elif event is InputEventScreenTouch:
		if event.pressed:
			fingers[event.index] = event.position
			get_viewport().gui_release_focus()
		else:
			fingers.erase(event.index)
	elif event is InputEventScreenDrag and fingers.has(event.index):
		var old: Vector2 = fingers[event.index]
		fingers[event.index] = event.position
		if fingers.size() == 1:
			camera.pan(event.position - old)
		elif fingers.size() == 2:
			var other := fingers.keys()
			other.erase(event.index)
			var anchor: Vector2 = fingers[other[0]]
			var factor := maxf(1, anchor.distance_to(event.position)) / maxf(1, anchor.distance_to(old))
			camera.zoom((anchor + old) * 0.5, Vector2.ONE * factor)
			camera.pan((event.position - old) * 0.5)
		_changed()
	else:
		return
	accept_event()


func _notification(what: int) -> void:
	if what == NOTIFICATION_APPLICATION_FOCUS_OUT:
		fingers.clear()
		dragging = false


# 使用接收顺序分段，绝不以 x 排序。静止点、连续断点和空结果都合法。
func show_path(events: Array, reason: String, is_preview: bool, changes: Array = []) -> void:
	# 编辑或连发可以打断动画，但不能撤销房间已结算的场景变化。
	_apply_until(INF)
	effects = changes
	applied = 0
	before_shot = [] if effects.is_empty() else discs.duplicate()
	segments.clear()
	var part: Array = []
	duration = 0.0
	for event in events:
		if event.type == "point":
			if part.is_empty():
				segments.append(part)
			part.append(event)
			duration = event.t
		else:
			part = []
	stop = reason
	preview = is_preview
	elapsed = 0.0
	playing = not preview and not segments.is_empty()
	set_process(playing)
	queue_redraw()


func replay() -> void:
	if segments.is_empty() or preview:
		return
	if not effects.is_empty():
		discs = before_shot.duplicate()
		terrain.rebuild(discs)
		applied = 0
	playing = true
	elapsed = 0
	set_process(true)
	queue_redraw()


func _playhead() -> float:
	return duration * (elapsed / FLIGHT_SECONDS) if playing and elapsed < FLIGHT_SECONDS else INF


func _apply_until(t: float) -> void:
	while applied < effects.size() and effects[applied].t <= t:
		var change: Dictionary = effects[applied]
		match change.type:
			"target_hit":
				discs.remove_at(int(change.target))
			"crater":
				var hole := {"kind":"hole", "x":change.x, "y":change.y, "radius":change.radius}
				discs.append(hole)
				terrain.cut(hole)
		applied += 1


func _process(delta: float) -> void:
	elapsed += delta
	_apply_until(_playhead())
	if playing and elapsed >= FLIGHT_SECONDS:
		playing = false
		landed.emit()
	if elapsed > FLIGHT_SECONDS + FLASH_SECONDS:
		set_process(false)
	queue_redraw()


func _draw() -> void:
	if size.x < 5 or size.y < 5:
		return
	var area := map_rect()
	var visible_area := area.intersection(Rect2(Vector2.ZERO, size))
	if not visible_area.has_area():
		return
	if not world.is_empty():
		draw_rect(visible_area, Color("05090c"))
	_draw_grid(visible_area)
	terrain.draw(self, camera)
	var head := _curve()
	for disc in discs:
		if disc.kind in ["origin", "target"]:
			_marker(disc)
	if not segments.is_empty() and not preview:
		if playing:
			draw_circle(head, 5, Ink.TEXT, true, -1, true)
		for i in applied:
			var change: Dictionary = effects[i]
			var time := FLIGHT_SECONDS * float(change.t) / duration if duration > 0.0 else 0.0
			var ink := Ink.GOLD if change.type == "target_hit" else Ink.RED
			_impact(camera.project(change.x, change.y), (elapsed - time) / FLASH_SECONDS, ink)
	if not world.is_empty():
		_draw_border(area)


func _draw_border(area: Rect2) -> void:
	# 画原始投影的四条边，交给画布裁切。用交集描边会凭空出现新的边界。
	var border := Color("a1b6bf")
	var bounds := Rect2(area.position.round(), area.end.round() - area.position.round())
	draw_rect(bounds, border, false, 2.0)
	var zero := camera.project(0, 0)
	var compact := camera.padding.x < 36 or camera.padding.y < 22
	var font_size := 13 if compact else 17
	for i in 4:
		var label := String.num(world[i], 5).trim_suffix(".0").replace("-", "−")
		var w := Ink.ROMAN.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
		var pos: Vector2
		if i < 2:
			if zero.y < area.position.y or zero.y > area.end.y:
				continue
			var side := area.position.x if i == 0 else area.end.x
			pos = Vector2(side, zero.y) + (Vector2(5 if i == 0 else -w-5, -5)
					if compact else Vector2(-w-7 if i == 0 else 7, 5))
		else:
			if zero.x < area.position.x or zero.x > area.end.x:
				continue
			var side := area.end.y if i == 2 else area.position.y
			pos = Vector2(zero.x, side) + (Vector2(5, -6 if i == 2 else font_size+4)
					if compact else Vector2(-w*0.5, font_size+3 if i == 2 else -7))
		if pos.x >= 0 and pos.x + w <= size.x and pos.y >= font_size*0.8 and pos.y < size.y:
			draw_string_outline(Ink.ROMAN, pos.round(), label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, 3, Ink.PAPER)
			draw_string(Ink.ROMAN, pos.round(), label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, Ink.TEXT)


func _draw_grid(area: Rect2) -> void:
	var origin := camera.project(0, 0)
	var compact := size.x < 580 or size.y < 300
	var preferred := 30.0 if compact else 57.0
	var step_x := Camera.grid_step(camera.scale.x, preferred)
	var step_y := Camera.grid_step(camera.scale.y, preferred)
	var font_size := 13 if compact else 16
	var tick_color := Color("a2acb5")
	var axis_color := Color("aab4b9")
	for axis in 2:
		var step := step_x if axis == 0 else step_y
		var pixels := step * camera.scale[axis]
		var start := int(ceil((area.position[axis] - origin[axis]) / pixels))
		var end := int(floor((area.end[axis] - origin[axis]) / pixels))
		for index in range(start, end + 1):
			if index == 0:
				continue
			var at := floorf(origin[axis] + index * pixels) + 0.5
			var a := Vector2(at, area.position.y) if axis == 0 else Vector2(area.position.x, at)
			var span := Vector2(0, area.size.y) if axis == 0 else Vector2(area.size.x, 0)
			if show_grid:
				draw_line(a, a + span, Ink.GRID, 1)
			if origin[1-axis] < area.position[1-axis] or origin[1-axis] > area.end[1-axis]:
				continue
			var normal := Vector2.DOWN if axis == 0 else Vector2.RIGHT
			var cross_point := a + normal * (origin[1-axis] - area.position[1-axis])
			draw_line(cross_point - 3.5 * normal, cross_point + 3.5 * normal, axis_color, 1, true)
			if not world.is_empty() and camera.magnification[axis] <= 1.0:
				continue
			var value: float = index * step * (1 if axis == 0 else -1)
			var label := String.num(value, 6).trim_suffix(".0").replace("-", "−")
			var w := Ink.ROMAN.get_string_size(label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
			var pos := cross_point + (Vector2(-w/2, font_size + 6) if axis == 0 else Vector2(-w-9, font_size/3.0))
			if area.encloses(Rect2(pos - Vector2(0, font_size), Vector2(w, font_size + 2))):
				if _clear_of_discs(pos + Vector2(w/2, -font_size/2.0), w/2):
					draw_string_outline(Ink.ROMAN, pos.round(), label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, 3, Ink.PAPER)
					draw_string(Ink.ROMAN, pos.round(), label, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, tick_color)
	if origin.x >= area.position.x and origin.x <= area.end.x:
		draw_line(Vector2(origin.x,area.position.y), Vector2(origin.x,area.end.y), axis_color, 1.15, true)
	if origin.y >= area.position.y and origin.y <= area.end.y:
		draw_line(Vector2(area.position.x,origin.y), Vector2(area.end.x,origin.y), axis_color, 1.15, true)


func _clear_of_discs(p: Vector2, padding: float) -> bool:
	for disc in discs:
		if disc.kind == "hole":
			continue
		var distance: Vector2 = (p - camera.project(disc.x, disc.y)) / (camera.scale * float(disc.radius) + Vector2.ONE * (padding+4.))
		if distance.length_squared() < 1:
			return false
	return true


func _marker(disc: Dictionary) -> void:
	var p := camera.project(disc.x, disc.y)
	var radius: Vector2 = camera.scale * float(disc.radius)
	if not Rect2(p - radius, 2 * radius).grow(40).intersects(Rect2(Vector2.ZERO, size)):
		return
	var ink := Ink.GOLD if disc.kind == "origin" else Ink.RED
	# 椭圆外缘始终按世界半径投影，单轴拉伸时描边仍保持像素宽度。
	var outline := PackedVector2Array()
	var count := clampi(int(radius.length() * 1.25), 48, 256)
	for i in count:
		outline.append(p + radius * Vector2.from_angle(TAU * i / count))
	draw_colored_polygon(outline, Ink.PAPER)
	outline.append(outline[0])
	draw_polyline(outline, ink, 2.2, true)
	# 内点用屏幕空间描边，避免缩放抗锯齿边缘导致发虚。
	var dot := PackedVector2Array()
	for i in 36:
		dot.append(p + radius * 0.46 * Vector2.from_angle(TAU * i / 36))
	draw_colored_polygon(dot, ink)
	dot.append(dot[0])
	draw_polyline(dot, ink, 0.9, true)
	var label_size := 16 if size.x < 580 or size.y < 300 else 22
	var label_pos := p + Vector2(-60, radius.y + label_size + 2)
	draw_string_outline(Ink.ROMAN, label_pos, disc.label, HORIZONTAL_ALIGNMENT_CENTER, 120, label_size, 4, Ink.PAPER)
	draw_string(Ink.ROMAN, label_pos, disc.label, HORIZONTAL_ALIGNMENT_CENTER, 120, label_size, ink)


func _curve() -> Vector2:
	var until := _playhead()
	var head := Vector2.ZERO
	var width := 2.4 if size.y < 300 else 3.1
	for part in segments:
		var points := PackedVector2Array()
		var previous: Dictionary = {}
		for e in part:
			var p: Vector2 = camera.project(e.x, e.y)
			if e.t > until:
				if not previous.is_empty() and e.t > previous.t:
					var fraction: float = (until - previous.t) / (e.t - previous.t)
					head = head.lerp(p, fraction)
					if head != points[-1]:
						points.append(head)
				break
			if points.is_empty() or points[-1] != p:
				points.append(p)
			previous = e
			head = p
		if points.size() > 1:
			if preview:
				_preview_line(points, width * 0.78)
			else:
				draw_polyline(points, Ink.BLUE, width, true)
		elif points.size() == 1:
			draw_circle(points[0], 4, Ink.BLUE, true, -1, true)
	if not segments.is_empty() and discs.is_empty():
		var first: Dictionary = segments[0][0]
		var launch: Vector2 = camera.project(first.x, first.y)
		draw_circle(launch, 7, Ink.GOLD, false, 1.8, true)
		draw_circle(launch, 3.5, Ink.GOLD, true, -1, true)
		draw_circle(head, 4, Ink.BLUE, true, -1, true)
	return head


# 按屏幕弧长划虚线，密集取样不会让每个短线段重新起笔。
# 先裁掉画布外的部分，避免把极大函数值拆成数百万段虚线。
func _preview_line(points: PackedVector2Array, width: float) -> void:
	var area := PackedVector2Array([Vector2.ZERO, Vector2(size.x,0), size, Vector2(0,size.y)])
	for piece in Geometry2D.intersect_polyline_with_polygon(points, area):
		_dashes(piece, width)


func _dashes(points: PackedVector2Array, width: float) -> void:
	var dash := 8.0 if size.x < 580 else 12.0
	var gap := dash * 0.56
	var visible_part := true
	var remaining := dash
	var stroke := PackedVector2Array()
	for i in range(1, points.size()):
		var a := points[i-1]
		var b := points[i]
		var length := a.distance_to(b)
		var pos := 0.0
		while pos < length:
			var end := minf(length, pos + remaining)
			if visible_part:
				if stroke.is_empty():
					stroke.append(a.lerp(b, pos / length))
				stroke.append(a.lerp(b, end / length))
			remaining -= end - pos
			pos = end
			if remaining < 0.001:
				if visible_part:
					draw_polyline(stroke, Ink.BLUE, width, true)
					stroke.clear()
				visible_part = not visible_part
				remaining = dash if visible_part else gap
	if not stroke.is_empty():
		draw_polyline(stroke, Ink.BLUE, width, true)


func _impact(head: Vector2, fraction: float, ink: Color) -> void:
	if fraction < 0 or fraction >= 1:
		return
	draw_circle(head, 5.0 * (1.0-fraction), ink, true, -1, true)
	for i in 12:
		var ray := Vector2.from_angle(i * TAU / 12)
		var length := 36 if i % 2 == 0 else 25
		draw_line(head + ray * (6 + 14 * fraction), head + ray * (length + 12 * fraction),
				Color(ink, 1.0 - fraction), 2.0, true)
