extends SceneTree

# 在无窗口的 Godot 中加载正式场景和本机 GDExtension。
const SCENE := preload("res://main.tscn")
var ui
var failures := 0


func _initialize() -> void:
	_run.call_deferred()


func check(ok: bool, explanation: String) -> void:
	if not ok:
		failures += 1
		push_error(explanation)


func settle() -> void:
	var limit := Time.get_ticks_msec() + 3000
	await process_frame
	while not ui.link.pending.is_empty() or not ui.wait.is_stopped() or ui.submitting or ui.switching:
		if Time.get_ticks_msec() > limit:
			push_error("等待房间响应超时 " + ui.notice.text)
			quit(1)
			return
		await process_frame


func _run() -> void:
	ui = SCENE.instantiate()
	root.add_child(ui)
	await settle()
	check(ui.rooms.has("A") and ui.rooms.has("B") and ui.room == "练习场", "本地房间目录")
	check(ui.brand.text == "GWU", "左上角显示短名称")
	check(ui.plane.discs.size() == 6, "两个标记和四个障碍")
	check(ui.plane.preview and ui.active_shot.is_empty(), "初始示例只预览")
	ui.fire.pressed.emit()
	await settle()
	check(ui.active_shot.stop == "OutOfBounds" and ui.active_shot.id == 1, "第一发出界")
	check(ui.active_shot.effects[0].type == "target_hit" and ui.active_shot.events[-1].x == 25.,
			"命中目标是途中事件，弹道继续到边界")
	var shot: Dictionary = ui.active_shot.duplicate(true)
	await _view_checks()
	ui.replay.pressed.emit()
	check(ui.active_shot == shot and ui.link.pending.is_empty(), "缩放、旋转窗口和重播都不重新发射")
	ui.plane._process(1.2)
	check(_count("target") == 1, "命中前目标仍可见")
	ui.plane._process(0.1)
	check(_count("target") == 0 and ui.plane.playing, "命中后目标消失，弹道仍在继续")
	ui.plane._process(1.0)
	check("命中目标" in ui.notice.text and "0.791" in ui.notice.text and "飞出边界" in ui.notice.text,
			"同时显示命中参数和结束原因")
	var full_hit: String = ui.notice.text
	ui.size = Vector2(340, 320)
	await process_frame
	check("命中目标" in ui.notice.text and "0.791" in ui.notice.text and "飞出边界" in ui.notice.text,
			"缩小窗口后保留命中参数和结束原因")
	check(ui.notice.get_line_count() == 1 and ui.notice_full == full_hit, "窄屏命中提示可读，保留完整坐标")
	ui.size = Vector2(1280, 800)
	await process_frame
	check("(" in full_hit and ui.notice.text == full_hit, "放大窗口后恢复完整坐标")

	ui.book.pressed.emit()
	check(ui.picker.visible and ui.picker.rows.size() >= 2, "示例菜单")
	ui.picker.rows[1].pressed.emit()
	await settle()
	check(ui.editor.text == "0.25*x" and ui.plane.preview, "替换表达式")
	ui._fire()
	await settle()
	check(ui.active_shot.stop == "ObstacleHit" and ui.active_shot.id == 2, "重播不占编号")
	await _terrain_checks()
	await _selection_checks()
	ui._set_expression("")
	check(ui.symbols.visible and ui.fire.disabled, "竖屏空输入栏与常用符号键")
	for key in [0, 1, 6, 0]:
		ui.symbols.get_child(key).pressed.emit()
	await settle()
	check(ui.editor.text == "x+sin(x)" and ui.formula.expression == ui.editor.text,
			"连续点按符号会配对括号，同步更新公式")
	check(not ui.fire.disabled and not ui.plane.segments.is_empty(), "从空框插入后能预览和发射")
	ui._set_expression("sin(")
	await settle()
	check("解析失败" in ui.notice.text and ui.plane.segments.is_empty(), "错误后清除旧轨迹")
	ui._set_expression("a".repeat(120))
	await settle()
	ui.size = Vector2(340, 320)
	await process_frame
	check("解析失败" in ui.notice.text and ui.notice.size.y >= 48, "长错误占用两行")
	check(not ui.notice.get_rect().intersects(ui.frame.get_rect()) and
			not ui.notice.get_rect().intersects(ui.editor.get_rect()), "长错误不遮挡画布和输入")
	var click := InputEventMouseButton.new()
	click.button_index = MOUSE_BUTTON_LEFT
	click.pressed = true
	ui.notice.gui_input.emit(click)
	check(ui.picker.visible and ui.picker.list.get_child(0).get_child(0).text == ui.notice_full,
			"点按错误提示可阅读完整原文")
	ui.picker.dismiss()
	ui._set_expression("(-1)^.5")
	ui._fire()
	await settle()
	check(ui.active_shot.stop == "NonFinite" and not ui.plane.playing, "空轨迹结束")
	ui._replay()
	check(not ui.replay.visible and "无定义" in ui.notice.text and ui.link.pending.is_empty(),
			"空轨迹没有重播按钮，重播请求不会清掉错误")
	await _other_rooms()
	_segments()
	await _external_pack()
	ui.queue_free()
	await process_frame
	if failures == 0:
		print("GWU_SMOKE_OK")
	quit(0 if failures == 0 else 1)


func _count(kind: String) -> int:
	return ui.plane.discs.filter(func(d): return d.kind == kind).size()


func _selection_checks() -> void:
	ui._set_expression("2+x+3")
	ui.editor.grab_focus()
	ui.editor.edit()
	ui.editor.select(2, 3)
	ui.book.grab_focus()
	ui.book.pressed.emit()
	var row: Button = ui.picker.rows.filter(func(item): return item.tooltip_text.begins_with("sin("))[0]
	row.grab_focus()
	await process_frame
	check(row.has_focus() and ui.editor.get_selected_text() == "x", "切换到词表后保留原选区")
	row.pressed.emit()
	await settle()
	check(ui.editor.text == "2+sin(x)+3" and ui.formula.expression == ui.editor.text,
			"用词表函数包裹中间选区并刷新")
	ui.size = Vector2(390, 844)
	ui.editor.select(6, 7)
	var shortcut: Button = ui.symbols.get_child(6)
	shortcut.grab_focus()
	shortcut.pressed.emit()
	await settle()
	check(ui.editor.text == "2+sin(sin(x))+3", "快捷键抢焦点后仍能包裹选区")


func _terrain_checks() -> void:
	var first: float = ui.active_shot.events[-1].x
	ui.plane._process(2.2)
	check(_count("hole") == 1 and _count("target") == 0, "首次撞击产生一个弹坑，目标不复活")
	ui._replay()
	check(_count("hole") == 0 and _count("target") == 0, "重播从本发之前的状态开始")
	ui.plane._process(2.2)
	check(_count("hole") == 1 and ui.link.pending.is_empty(), "重播不会重复挖洞")
	ui._fire()
	await settle()
	check(ui.active_shot.id == 3 and ui.active_shot.events[-1].x > first+1., "同一条直线穿过旧弹坑")
	ui._set_expression("(1+(2.718281828)^(-99(x-1.5)))^(-1)")
	await settle()
	check(_count("hole") == 2, "中止动画不吞掉房间已经结算的弹坑")
	check(ui.notice.text.is_empty() and ui.plane.segments[0][-1].y == -2.5, "嵌套指数预览完整")
	check(ui.formula.levels.count(-1) == 2 and ui.formula.levels[-2] == 1,
			"两处乘方按房间给出的区间显示上标")
	ui._fire()
	ui._set_expression("2x")
	await settle()
	check(_count("hole") == 3 and ui.plane.preview, "提交回包前改字仍接收场景变化")
	ui.plane.zoom_at(ui.plane.size / 2.0, 1.5)
	ui.reset.pressed.emit()
	check(_count("hole") == 3, "镜头复位不重置地图")
	ui.plane.zoom_at(ui.plane.size / 2.0, 1.5)
	ui.room_button.pressed.emit()
	ui.picker.rows[-1].pressed.emit()
	await settle()
	check(_count("hole") == 0 and _count("target") == 1, "房间菜单恢复初始地图")
	check(ui.editor.text == "2x" and ui.plane.camera.magnification.x == 1.5, "重置地图保留镜头和输入")
	ui._set_expression("　2^3^2 x")
	await settle()
	check(ui.formula.levels == PackedInt32Array([0,0,-1,1,-1,2,0,0]),
			"右结合指数嵌套两层，保留原文空白下标")
	ui._set_expression("(2^3)^2")
	await settle()
	check(ui.formula.levels == PackedInt32Array([0,0,-1,1,0,-1,1]), "显式括号改为两个并列上标")
	ui._set_expression("x^2^2^2")
	await settle()
	check(ui.formula.levels.is_empty() and ui.formula.expression == "x^2^2^2", "三级上标回退为原文")
	ui.plane.home()


func _view_checks() -> void:
	# 无窗口模式下初始尺寸可能恰好是 340×320。先固定一个不同的起点。
	ui.size = Vector2(1280, 800)
	await process_frame
	var plane = ui.plane
	var camera = plane.camera
	check(plane.world == [-25., 25., -15., 15.], "房间明确提供世界边界")
	var world: Rect2 = plane.map_rect()
	check(world.position.is_equal_approx(camera.project(-25, 15)), "地图左上角")
	check(world.end.is_equal_approx(camera.project(25, -15)), "地图右下角")
	plane.zoom_at(plane.size / 2, 0.5)
	check(plane.map_rect().size.is_equal_approx(world.size / 2), "边界随地图同比例缩放")
	camera.pan(Vector2(20, -8))
	check(plane.map_rect().get_center().is_equal_approx(world.get_center() + Vector2(20, -8)),
			"平移保持边界与障碍的相对位置")
	plane.home()
	var before: Vector2 = camera.scale
	var focus: Vector2 = camera.project(1.5, -2.)
	plane.zoom_at(focus, 1.4, Vector2.RIGHT)
	check(camera.scale.x > before.x and camera.scale.y == before.y, "仅缩放横轴")
	check(plane.map_rect().size.is_equal_approx(world.size * Vector2(1.4, 1)), "单轴缩放边界")
	check(camera.project(1.5, -2.).distance_to(focus) < 0.001, "缩放焦点不漂移")
	plane.home()
	var center := Vector2(180, 110)
	for i in 2:
		var tap := InputEventScreenTouch.new()
		tap.index = i
		tap.pressed = true
		tap.position = center + Vector2(80*i, 0)
		plane._gui_input(tap)
	var drag := InputEventScreenDrag.new()
	drag.index = 1
	drag.position = center + Vector2(160, 0)
	plane._gui_input(drag)
	check(camera.scale.is_equal_approx(before * 2), "双指间距翻倍")
	check(plane.fingers.size() == 2, "缩放时保留两个触点")
	plane.home()
	var had_keyboard: bool = ui.keyboard.visible
	ui.keyboard.visible = true
	for resolution in [Vector2i(340,320), Vector2i(360,640), Vector2i(390,844),
			Vector2i(390,504), Vector2i(390,420), Vector2i(390,360),
			Vector2i(844,390), Vector2i(1280,800)]:
		ui.size = resolution
		await process_frame
		check(ui.size == Vector2(resolution), "实际窗口尺寸 " + str(resolution))
		check(Rect2(Vector2.ZERO, plane.size).encloses(plane.map_rect().grow(1)),
				str(resolution) + " 默认视图完整显示四条边界")
		for node in [ui.frame, ui.editor, ui.fire, ui.help, ui.room_button, ui.mode_button, ui.keyboard]:
			check(ui.safe.encloses(node.get_rect()), str(resolution) + " 控件越界 " + str(node))
		check(not ui.editor.get_rect().intersects(ui.fire.get_rect()), "输入框与发射键不能重叠")
		if resolution.x == 390:
			check(ui.editor.size.x >= 350, "软键盘挤占高度时保留整行输入")
			check(ui.formula.visible == (resolution.y >= 420), "公式根据剩余高度独立显示")
			check(ui.symbols.visible == (resolution.y >= 480), "剩余空间足够时保留符号行")
			check(ui.frame.size.y >= 135 and ui.reset.visible, "编辑时仍能查看和复位地图")
		check(plane.fingers.is_empty(), "改变尺寸后释放触点")
	ui.keyboard.visible = had_keyboard
	ui._layout()
	ui.reset.pressed.emit()
	check(camera.magnification == Vector2.ONE and camera.center_x == 0, "重置视图")


func _other_rooms() -> void:
	# 在尚有旧预览排队时切换到另一个 normal 模式。
	ui._set_expression("0.25*x")
	ui.room_button.pressed.emit()
	ui.picker.rows[1].pressed.emit()
	await settle()
	check(ui.room == "A" and ui.plane.discs.is_empty() and ui.plane.world.is_empty(),
			"切换房间后清除练习场几何和边界")
	ui._fire()
	await settle()
	var end: Dictionary = ui.active_shot.events[-1]
	check(end.x == 2 and end.y == 5 and ui.active_shot.id == 1, "普通模式的起点校正")
	ui._join("B")
	await settle()
	var path: Array = ui.plane.segments[0]
	check(path[0].x > path[64].x and path[-1].x > path[64].x, "按参数顺序保留折返")
	ui._set_expression("i")
	ui._fire()
	await settle()
	check(ui.active_shot.events.size() == 129 and ui.active_shot.events[-1].y == 0, "静止轨迹")
	ui.plane._process(2.2)
	check(not ui.plane.playing, "静止点能结束动画")
	ui.mode_button.pressed.emit()
	ui.picker.rows[1].pressed.emit()
	await settle()
	for expression in ["i", "twice(i)"]:
		ui._set_expression(expression)
		ui._fire()
		await settle()
		end = ui.active_shot.events[-1]
		check(end.x == 0 and end.y == (1 if expression == "i" else 2), "速度场 " + expression)


func _segments() -> void:
	var gap := {"type": "break"}
	var a := {"type":"point", "t":0., "x":3., "y":1.}
	var b := {"type":"point", "t":0.2, "x":-2., "y":2.}
	var c := {"type":"point", "t":1., "x":1., "y":3.}
	ui.plane.show_path([gap, a, b, gap, gap, c, gap], "ParameterLimit", false)
	check(ui.plane.segments == [[a, b], [c]], "断点两侧不相连")
	ui.plane.show_path([gap], "NonFinite", false)
	check(ui.plane.segments.is_empty() and not ui.plane.playing, "纯断点没有弹头")


func _external_pack() -> void:
	var connection = ClassDB.instantiate("GwuLocal")
	var bundle := [{"id":"test", "names":["test_gwu"], "expression":"3*z", "description":"测试函数"}]
	check(connection.open(JSON.stringify(bundle)) == "", "创建独立桥接会话")
	for req in [{"type":"join","room":"B"}, {"type":"submit","mode":"velocity","expression":"test_gwu(i)"}]:
		check(connection.request(JSON.stringify(req)), "桥接请求 " + req.type)
		var reply: String = connection.poll()
		while reply.is_empty():
			await process_frame
			reply = connection.poll()
		var parsed = JSON.parse_string(reply)
		if req.type == "join":
			check("test_gwu" in reply and not "twice" in reply, "自定义函数已出现在房间词表")
		else:
			check(parsed.events[-1].y == 3., "新函数无需重编客户端")
	connection.close()
