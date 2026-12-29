extends SceneTree

# 边界和路径由测试显式提供。读取渲染缓冲区，不受窗口遮挡影响。
const BOUNDS := [-5., 5., -3., 3.]
var ui
var failed := false


func _initialize() -> void:
	_run.call_deferred()


func check(condition: bool, message: String) -> void:
	if not condition:
		failed = true
		push_error(message)


func frame() -> Image:
	for i in 3:
		await process_frame
	await RenderingServer.frame_post_draw
	return root.get_texture().get_image()


func check_border(label: String) -> void:
	var image := await frame()
	var box: Rect2 = ui.plane.map_rect()
	check(Rect2(Vector2.ZERO, ui.plane.size).encloses(box.grow(1)), label + " 完整显示边界")
	box.position += ui.plane.global_position
	var start := Vector2i(box.position.round())
	var span := Vector2i(box.end.round()) - start
	check(span.x > 0 and span.y > 0, "投影尺寸")
	for side in 4:
		var direction := Vector2i.RIGHT if side < 2 else Vector2i.DOWN
		var origin := start
		if side == 1:
			origin.y += span.y
		if side == 3:
			origin.x += span.x
		var length := span.x if side < 2 else span.y
		var count := 0
		for i in length:
			var c := image.get_pixelv(origin + i*direction)
			if c.r >= 0.54 and c.g >= 0.60 and c.b > 0.65:
				count += 1
		check(count >= length*0.995, "%s 第 %d 条边界不连续" % [label, side+1])


func check_projection() -> void:
	var plane = ui.plane
	plane.configure({"bounds": BOUNDS, "world": BOUNDS})
	ui._layout()
	await check_border("有界视图")
	var box: Rect2 = plane.map_rect()
	check(box.position.is_equal_approx(plane.camera.project(-5., 3.)), "投影左上角")
	check(box.end.is_equal_approx(plane.camera.project(5., -3.)), "投影右下角")
	plane.show_grid = false
	plane.zoom_at(plane.size * 0.35, 0.73)
	var center: Vector2 = plane.map_rect().get_center()
	var delta := Vector2(37, 18)
	plane.camera.pan(delta)
	check(plane.map_rect().get_center().is_equal_approx(center + delta), "平移同步移动边界")
	await check_border("关闭网格、缩放、平移")
	plane.home()
	plane.zoom_at(plane.size / 2, 0.62, Vector2.RIGHT)
	check(plane.map_rect().size.is_equal_approx(box.size * Vector2(0.62, 1.)), "仅缩放横轴")
	await check_border("单独缩放横轴")
	plane.home()
	plane.zoom_at(plane.size / 2, 2.0)
	var image := await frame()
	var bright := 0
	for i in int(plane.size.x):
		if image.get_pixelv(Vector2i(plane.global_position) + Vector2i(i, 0)).r > 0.45:
			bright += 1
	check(bright < plane.size.x*0.1, "画布裁剪处不应出现假边界")
	plane.home()
	root.size = Vector2i(747,1080)
	await check_border("轴端留白前")
	var width := float(plane.map_rect().size.x)
	root.size = Vector2i(748,1080)
	await check_border("轴端留白后")
	check(plane.map_rect().size.x >= width, "加宽窗口后边界不应收缩")
	for resolution in [Vector2i(390,844), Vector2i(844,390), Vector2i(360,640), Vector2i(1280,800)]:
		root.size = resolution
		await check_border(str(resolution))


func has_curve(image: Image, x: float, y: float) -> bool:
	var p := Vector2i((ui.plane.global_position + ui.plane.camera.project(x, y)).round())
	for dy in range(-2, 3):
		var c := image.get_pixelv(p + Vector2i(0, dy))
		if c.b - c.r > 0.35 and c.g > 0.55:
			return true
	return false


func check_paths() -> void:
	var plane = ui.plane
	plane.configure({"bounds": BOUNDS})
	ui._layout()
	check(plane.world.is_empty(), "移除可选边界")
	# 取样间距比虚线间隙小，逐段重新起笔会错误地连成实线。
	var events := []
	for i in 257:
		events.append({"type":"point", "x":i/64.0-2., "y":0.5, "t":i/256.0})
	plane.show_path(events, true)
	var image := await frame()
	var visible := 0
	for i in 200:
		if has_curve(image, -1.9 + 3.8*i/200., 0.5):
			visible += 1
	check(visible > 60 and visible < 180, "密集取样的预览仍是虚线")
	plane.show_path([
		{"type":"point","x":-2.2,"y":0.5,"t":0.0},
		{"type":"point","x":-1.1,"y":0.5,"t":0.3},
		{"type":"break"},
		{"type":"point","x":1.2,"y":0.5,"t":0.6},
		{"type":"point","x":2.1,"y":0.5,"t":1.0},
	], false)
	plane._process(2.5)
	image = await frame()
	check(has_curve(image, -1.6, 0.5) and has_curve(image, 1.5, 0.5), "断点左右都有曲线")
	check(not has_curve(image, 0, 0.5), "断点处不连线")
	plane.show_path([], false)
	image = await frame()
	check(not has_curve(image, -1.6, 0.5), "清空路径后不残留线段")


func _run() -> void:
	ui = load("res://main.tscn").instantiate()
	root.add_child(ui)
	while not ui.link.pending.is_empty():
		await process_frame
	if ui.mode.is_empty():
		push_error("未能加入本地绘图房间 " + ui.notice.text)
		quit(1)
		return
	await check_projection()
	await check_paths()
	if not failed:
		print("GWU_RENDER_OK")
	quit(1 if failed else 0)
