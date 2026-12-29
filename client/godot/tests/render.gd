extends SceneTree

# 从实际渲染缓冲区取像素。窗口被其他应用遮挡也不会读取到其他应用的画面。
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
	box.position += ui.frame.global_position
	var start := Vector2i(box.position.round())
	var span := Vector2i(box.end.round()) - start
	check(span.x > 0 and span.y > 0, "地图尺寸")
	var counts := []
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
		counts.append(count)
		check(count >= length*0.995, "%s  第 %d 条边界不连续" % [label, side+1])
	print(label, "  ", span, "  上、下、左、右 ", counts)


func has_curve(image: Image, x: float, y: float) -> bool:
	var p := Vector2i((ui.frame.global_position + ui.plane.camera.project(x, y)).round())
	for dx in range(-2, 3):
		for dy in range(-2, 3):
			var c := image.get_pixelv(p + Vector2i(dx, dy))
			if c.b - c.r > 0.35 and c.g > 0.55:
				return true
	return false


func pixel(image: Image, x: float, y: float) -> Color:
	var screen: Vector2 = ui.frame.global_position + ui.plane.camera.project(x, y)
	return image.get_pixelv(Vector2i(screen.round()))


func settle() -> void:
	await process_frame
	while not ui.link.pending.is_empty():
		await process_frame


func check_impacts() -> void:
	var image := await frame()
	check(pixel(image, 16.5, 8.6).r > 0.8, "击中前目标为红色")
	ui._fire()
	await settle()
	ui.plane._process(2.6)
	image = await frame()
	check(pixel(image, 16.5, 8.6).r < 0.5, "击中后目标消失")
	var beyond: Dictionary = ui.active_shot.events[-32]
	check(beyond.x > 20 and has_curve(image, beyond.x, beyond.y), "轨迹经过目标后仍清晰可见")
	ui._reset_map()
	await settle()
	ui._set_expression("0.25x")
	await settle()
	image = await frame()
	check(pixel(image, -4.85, -0.47).r > 0.08, "碰撞前的障碍实心像素")
	for i in 7:
		ui._fire()
		await settle()
		ui.plane._process(2.6)
		image = await frame()
		check(pixel(image, -4.85, -0.47).r < 0.04, "弹坑处露出背景")
		if i == 0:
			ui._replay()
			ui.plane.set_process(false)
			image = await frame()
			check(pixel(image, -4.85, -0.47).r > 0.08, "重播从第一发之前的完整地形开始")
			ui.plane._process(2.6)
	check(pixel(image, -2, 1.45).r < 0.04, "重叠弹坑穿过圆心")
	check(pixel(image, -2, -1).r > 0.08, "坑外的障碍仍然存在")
	check(has_curve(image, 10., 3.75), "第七发的实线穿出圆盘右侧")
	ui.plane.zoom_at(ui.plane.size / 2, 1.5, Vector2.RIGHT)
	image = await frame()
	check(pixel(image, -2, 1.45).r < 0.04, "单轴缩放后弹坑跟随地形")
	ui._reset_map()
	await settle()
	ui.plane.home()
	image = await frame()
	check(pixel(image, -4.85, -0.47).r > 0.08 and pixel(image, 16.5, 8.6).r > 0.8,
			"重置地图恢复地形和目标")


func _run() -> void:
	ui = load("res://main.tscn").instantiate()
	root.add_child(ui)
	await settle()
	check(not ui.plane.world.is_empty(), "练习场有边界")
	await check_border("初始视图")
	ui.plane.show_grid = false
	ui.plane.zoom_at(ui.plane.size * 0.35, 0.73)
	ui.plane.camera.pan(Vector2(37, 18))
	await check_border("关闭网格、缩放、平移")
	ui.plane.home()
	ui.plane.zoom_at(ui.plane.size / 2, 0.62, Vector2.RIGHT)
	await check_border("单独缩放横轴")
	ui.plane.home()
	ui.plane.zoom_at(ui.plane.size / 2, 2.0)
	var image := await frame()
	var bright := 0
	for i in int(ui.frame.size.x):
		if image.get_pixelv(Vector2i(ui.frame.position) + Vector2i(i, 0)).r > 0.45:
			bright += 1
	check(bright < ui.frame.size.x*0.1, "画布裁剪处不应出现假边界")
	ui.plane.home()
	root.size = Vector2i(747,1080)
	await check_border("轴端留白前")
	var map_width := float(ui.plane.map_rect().size.x)
	root.size = Vector2i(748,1080)
	await check_border("轴端留白后")
	check(ui.plane.map_rect().size.x >= map_width, "加宽窗口时不应因轴端留白缩小地图")
	for resolution in [Vector2i(390,844), Vector2i(844,390), Vector2i(360,640), Vector2i(1280,800)]:
		root.size = resolution
		await check_border(str(root.size))
	await check_impacts()
	ui._join("B")
	await settle()
	ui.plane.show_path([
		{"type":"point","x":-2.2,"y":0.5,"t":0.0},
		{"type":"point","x":-1.1,"y":0.5,"t":0.3},
		{"type":"break"},
		{"type":"point","x":1.2,"y":0.5,"t":0.6},
		{"type":"point","x":2.1,"y":0.5,"t":1.0},
	], "ParameterLimit", false)
	ui.plane._process(2.5)
	image = await frame()
	check(has_curve(image, -1.6, 0.5) and has_curve(image, 1.5, 0.5), "断点左右都有曲线")
	check(not has_curve(image, 0, 0.5), "断点处不连线")
	if not failed:
		print("GWU_RENDER_OK")
	quit(1 if failed else 0)
