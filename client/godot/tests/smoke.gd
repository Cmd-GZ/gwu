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
	while not ui.link.pending.is_empty() or not ui.wait.is_stopped() or ui.submitting:
		if Time.get_ticks_msec() > limit:
			push_error("等待房间响应超时 " + ui.notice.text)
			quit(1)
			return
		await process_frame


func _run() -> void:
	ui = SCENE.instantiate()
	var startup := []
	var record := func(request, _reply): startup.append(request.type)
	ui.link.received.connect(record)
	root.add_child(ui)
	await settle()
	ui.link.received.disconnect(record)
	check(ui.room_label.text == "Local Room" and ui.brand.text == "GWU", "本地房间名称")
	var ids: Array = ui.modes.map(func(mode): return mode.id)
	ids.sort()
	check(ids == ["map", "normal", "velocity"] and ui.mode.id == "normal", "默认普通模式")
	check(not ui.plane.preview and not startup.has("preview") and not startup.has("submit"), "首次进入不预览、不发射")
	check(ui.editor.text.is_empty() and ui.fire.disabled and not ui.replay.visible
			and ui.active_shot.is_empty() and ui.plane.segments.is_empty(), "首次进入输入和画布为空")
	check(ui.plane.world.is_empty(), "本地房间没有固定边界")
	await _normal()
	await _selection_checks()
	await _errors()
	await _complex_modes()
	_segments()
	await _external_pack()
	ui.queue_free()
	await process_frame
	if failures == 0:
		print("GWU_SMOKE_OK")
	quit(0 if failures == 0 else 1)


# 检查画布实际采用的完整点列，折返和静止时也按参数顺序核对。
func _matches(expected: Callable) -> bool:
	if ui.plane.segments.size() != 1 or ui.plane.segments[0].size() != 129:
		return false
	var path: Array = ui.plane.segments[0]
	for i in path.size():
		var t := i / 128.0
		var p: Dictionary = path[i]
		if not is_equal_approx(p.t, t) or not Vector2(p.x, p.y).is_equal_approx(expected.call(t)):
			return false
	return true


func _normal() -> void:
	ui._set_expression("2x^2+3")
	await settle()
	var curve := func(t): return Vector2(t, 2*t*t)
	check(ui.plane.preview and _matches(curve) and ui.active_shot.is_empty(), "隐乘、乘方和起点校正")
	ui.fire.pressed.emit()
	await settle()
	check(ui.active_shot.id == 1 and ui.active_shot.stop == "ParameterLimit"
			and not ui.plane.preview and _matches(curve), "第一发与预览一致")
	var shot: Dictionary = ui.active_shot.duplicate(true)
	await _view_checks()
	ui.plane._process(2.2)
	check(not ui.plane.playing and ui.replay.visible, "发射结束后可重播")
	ui.replay.pressed.emit()
	check(ui.plane.playing and ui.active_shot == shot and ui.link.pending.is_empty(), "调整视图与重播不重新发射")
	ui.plane._process(2.2)
	check(not ui.plane.playing and "1.000" in ui.notice_full and "2.000" in ui.notice_full, "显示终点")
	ui.editor.text_submitted.emit(ui.editor.text)
	await settle()
	check(ui.active_shot.id == 2, "回车发射，重播不占编号")
	# 旧提交、旧预览都不得覆盖后来输入的内容。
	ui._fire()
	ui._set_expression("3x")
	await settle()
	check(ui.active_shot.is_empty() and ui.plane.preview and _matches(func(t): return Vector2(t, 3*t)),
			"提交后立即改字，只显示新预览")
	ui._set_expression("sin(")
	ui._set_expression("")
	await settle()
	check(ui.notice.text.is_empty() and ui.plane.segments.is_empty(), "清空后忽略过期预览错误")
	ui._set_expression("　2^3^2 x")
	await settle()
	check(ui.formula.levels == PackedInt32Array([0,0,-1,1,-1,2,0,0])
			and _matches(func(t): return Vector2(t, 512*t)), "右结合指数保留空白下标，视图外继续采样")
	ui._set_expression("(2^3)^2")
	await settle()
	check(ui.formula.levels == PackedInt32Array([0,0,-1,1,0,-1,1]), "显式括号改为两个并列上标")
	ui._set_expression("x^2^2^2")
	await settle()
	check(ui.formula.levels.is_empty() and ui.formula.expression == "x^2^2^2", "三级上标回退为原文")


func _button(buttons: Array, caption: String) -> Button:
	for button in buttons:
		if button.text.strip_edges() == caption or button.tooltip_text.begins_with(caption + " "):
			return button
	check(false, "找不到按钮 " + caption)
	return null


func _selection_checks() -> void:
	ui.size = Vector2(390, 844)
	var example: String = ui.mode.plot.examples.front()
	ui.book.pressed.emit()
	_button(ui.picker.rows, example).pressed.emit()
	await settle()
	check(ui.editor.text == example and ui.plane.preview, "手选示例后替换输入并预览")
	ui._set_expression("")
	check(ui.symbols.visible and ui.fire.disabled, "竖屏空输入栏与常用符号键")
	for text in ["x", "+", "( )", "x"]:
		_button(ui.symbols.get_children(), text).pressed.emit()
	await settle()
	check(ui.editor.text == "x+(x)" and ui.formula.expression == ui.editor.text,
			"连续点按符号会配对括号，同步更新公式")
	check(not ui.fire.disabled and not ui.plane.segments.is_empty(), "从空框插入后能预览和发射")
	ui._set_expression("2+x+3")
	ui.editor.grab_focus()
	ui.editor.edit()
	ui.editor.select(2, 3)
	ui.book.grab_focus()
	ui.book.pressed.emit()
	var row := _button(ui.picker.rows, "sin(x)")
	row.grab_focus()
	await process_frame
	check(row.has_focus() and ui.editor.get_selected_text() == "x", "切换到词表后保留原选区")
	row.pressed.emit()
	await settle()
	check(ui.editor.text == "2+sin(x)+3" and ui.formula.expression == ui.editor.text,
			"用词表函数包裹中间选区并刷新")
	ui.editor.select(6, 7)
	var shortcut := _button(ui.symbols.get_children(), "( )")
	shortcut.grab_focus()
	shortcut.pressed.emit()
	await settle()
	check(ui.editor.text == "2+sin((x))+3", "快捷键抢焦点后仍能包裹选区")


func _errors() -> void:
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
	var labels: Array = ui.picker.list.find_children("*", "Label", true, false)
	check(ui.picker.visible and labels.any(func(label): return label.text == ui.notice_full),
			"点按错误提示可阅读完整原文")
	ui.picker.dismiss()
	ui._set_expression("(-1)^.5")
	ui._fire()
	await settle()
	check(ui.active_shot.stop == "NonFinite" and not ui.plane.playing, "空轨迹结束")
	ui._replay()
	check(not ui.replay.visible and "无定义" in ui.notice.text and ui.link.pending.is_empty(),
			"空轨迹不能重播，重播请求不清除错误")


func _view_checks() -> void:
	ui.size = Vector2(1280, 800)
	await process_frame
	var plane = ui.plane
	var camera = plane.camera
	var before: Vector2 = camera.scale
	var center: Vector2 = camera.project(0, 0)
	var focus: Vector2 = camera.project(0.75, 0.25)
	plane.zoom_at(focus, 1.4, Vector2.RIGHT)
	check(camera.scale.x > before.x and camera.scale.y == before.y, "仅缩放横轴")
	check(camera.project(0.75, 0.25).distance_to(focus) < 0.001, "缩放焦点不漂移")
	plane.home()
	for i in 2:
		var tap := InputEventScreenTouch.new()
		tap.index = i
		tap.pressed = true
		tap.position = Vector2(180 + 80*i, 110)
		plane._gui_input(tap)
	var drag := InputEventScreenDrag.new()
	drag.index = 1
	drag.position = Vector2(340, 110)
	plane._gui_input(drag)
	check(camera.scale.is_equal_approx(before * 2) and plane.fingers.size() == 2, "双指间距翻倍")
	var had_keyboard: bool = ui.keyboard.visible
	ui.keyboard.visible = true
	for resolution in [Vector2i(340,320), Vector2i(360,640), Vector2i(390,844),
			Vector2i(390,504), Vector2i(390,420), Vector2i(390,360),
			Vector2i(844,390), Vector2i(1280,800)]:
		ui.size = resolution
		await process_frame
		check(ui.size == Vector2(resolution), "实际窗口尺寸 " + str(resolution))
		for node in [ui.frame, ui.editor, ui.fire, ui.help, ui.room_label, ui.mode_button, ui.keyboard]:
			check(ui.safe.encloses(node.get_rect()), str(resolution) + " 控件越界 " + str(node))
		check(not ui.editor.get_rect().intersects(ui.fire.get_rect()), "输入框与发射键不能重叠")
		if resolution.x == 390:
			check(ui.editor.size.x >= 350, "软键盘挤占高度时保留整行输入")
			check(ui.formula.visible == (resolution.y >= 420), "公式根据剩余高度独立显示")
			check(ui.symbols.visible == (resolution.y >= 480), "剩余空间足够时保留符号行")
			check(ui.frame.size.y >= 135 and ui.reset.visible, "编辑时仍能查看和复位视图")
		check(plane.fingers.is_empty(), "改变尺寸后释放触点")
	ui.keyboard.visible = had_keyboard
	ui._layout()
	ui.reset.pressed.emit()
	check(camera.magnification == Vector2.ONE and camera.project(0, 0).is_equal_approx(center), "重置视图")
	var key := InputEventKey.new()
	key.pressed = true
	key.keycode = KEY_G
	var initial_grid: bool = plane.show_grid
	ui._unhandled_key_input(key)
	check(plane.show_grid != initial_grid and ui.grid.button_pressed == plane.show_grid, "G 键切换网格")
	ui._unhandled_key_input(key)


func _switch(id: String) -> void:
	ui.mode_button.pressed.emit()
	for mode in ui.modes:
		if mode.id == id:
			_button(ui.picker.rows, mode.title).pressed.emit()
			break
	await settle()
	check(ui.mode.id == id and ui.editor.text.is_empty() and ui.fire.disabled and not ui.plane.preview
			and ui.plane.segments.is_empty() and ui.active_shot.is_empty(), "切换到空白模式 " + id)


func _complex_modes() -> void:
	ui._set_expression("x+1")
	await _switch("map")
	ui._set_expression("4*z*(z-1)+i*z")
	await settle()
	check(ui.plane.preview and _matches(func(t): return Vector2(4*t*(t-1), t)), "位移场按采样顺序折返")
	ui._set_expression("i")
	ui._fire()
	await settle()
	check(_matches(func(_t): return Vector2.ZERO), "常量映射静止在原点")
	ui.plane._process(2.2)
	check(not ui.plane.playing, "静止点能结束动画")
	await _switch("velocity")
	check(not ui.mode.symbols.any(func(s): return s.text == "twice"), "默认不加载示例函数包")
	ui._set_expression("2i")
	await settle()
	check("解析失败" in ui.notice.text and ui.plane.segments.is_empty(), "复数模式需要显式乘号")
	ui._set_expression("2*i")
	ui._fire()
	await settle()
	check(ui.active_shot.mode == "velocity" and _matches(func(t): return Vector2(0, 2*t)), "常量速度场")
	await _switch("normal")


func _segments() -> void:
	var gap := {"type": "break"}
	var a := {"type":"point", "t":0., "x":3., "y":1.}
	var b := {"type":"point", "t":0.2, "x":-2., "y":2.}
	var c := {"type":"point", "t":1., "x":1., "y":3.}
	ui.plane.show_path([gap, a, b, gap, gap, c, gap], false)
	check(ui.plane.segments == [[a, b], [c]], "断点两侧不相连")
	ui.plane.show_path([gap], false)
	check(ui.plane.segments.is_empty() and not ui.plane.playing, "纯断点没有弹头")


func _external_pack() -> void:
	var connection = ClassDB.instantiate("GwuLocal")
	var bundle := [{"id":"test", "names":["test_gwu"], "expression":"3*z", "description":"测试函数"}]
	check(connection.open(JSON.stringify(bundle)) == "", "创建独立桥接会话")
	for req in [{"type":"rooms"}, {"type":"join","room":"Local Room"},
			{"type":"submit","mode":"velocity","expression":"test_gwu(i)"}]:
		check(connection.request(JSON.stringify(req)), "桥接请求 " + req.type)
		var reply: String = connection.poll()
		var limit := Time.get_ticks_msec() + 3000
		while reply.is_empty() and Time.get_ticks_msec() < limit:
			await process_frame
			reply = connection.poll()
		if reply.is_empty():
			check(false, "桥接响应超时 " + req.type)
			break
		var parsed = JSON.parse_string(reply)
		match req.type:
			"rooms":
				check(parsed.rooms == ["Local Room"], "目录仅有一个本地房间")
			"join":
				check("test_gwu" in reply and not "twice" in reply, "显式加载函数包")
			"submit":
				check(parsed.type == "shot" and parsed.events[-1].y == 3., "新函数无需重编客户端")
	connection.close()
