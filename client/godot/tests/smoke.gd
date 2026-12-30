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
	var record := func(_action, _text, preview, _curve, _reason): startup.append(preview)
	ui.link.evaluated.connect(record)
	root.add_child(ui)
	await settle()
	ui.link.evaluated.disconnect(record)
	if ui.mode.is_empty():
		push_error("未能加入本地绘图房间 " + ui.notice.text)
		quit(1)
		return
	check(ui.room_label.text == "Local Room" and ui.brand.text == "GWU", "本地房间名称")
	var ids: Array = ui.modes.map(func(mode): return mode.id)
	ids.sort()
	check(ids == ["map", "normal", "velocity"] and ui.mode.id == "normal", "默认普通模式")
	check(not ui.plane.preview and startup.is_empty(), "首次进入不预览、不发射")
	check(ui.editor.text.is_empty() and ui.fire.disabled and not ui.replay.visible
			and ui.active_shot.is_empty() and ui.plane.segments.is_empty(), "首次进入输入和画布为空")
	check(ui.plane.world.is_empty(), "本地房间没有固定边界")
	await _normal()
	await _selection_checks()
	await _errors()
	await _complex_modes()
	_segments()
	await _external_pack()
	_action_formats()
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
	check(not ui.active_shot.is_empty()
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
	check(ui.submitting and ui.link.pending.size() == 1, "回车发射一次")
	await settle()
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
	for text in ["x", "+", "x"]:
		_button(ui.symbols.get_children(), text).pressed.emit()
	await settle()
	check(ui.editor.text == "x+x" and ui.formula.expression == ui.editor.text,
			"连续点按符号同步更新公式")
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
	check(ui.editor.text == "2+sin+3" and ui.formula.expression == ui.editor.text,
			"只用记法原文替换选区，不从用法说明猜测语法")
	ui.editor.select(2, 5)
	var shortcut := _button(ui.symbols.get_children(), "(")
	shortcut.grab_focus()
	shortcut.pressed.emit()
	await settle()
	check(ui.editor.text == "2+(+3", "快捷键仅插入声明的符号，不推断配对")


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
	check(not ui.active_shot.stop.is_empty() and not ui.plane.playing, "空轨迹结束")
	ui._replay()
	check(not ui.replay.visible and ui.notice_full == ui.active_shot.stop and ui.link.pending.is_empty(),
			"空轨迹不能重播，保留房间原始终止原因")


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
	check(not ui.active_shot.is_empty() and _matches(func(t): return Vector2(0, 2*t)), "常量速度场")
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
	var bundle := [{"id":"test", "names":["test_gwu"], "expression":"3*z", "description":"测试函数"}]
	ui.link.open(JSON.stringify(bundle))
	await settle()
	await _switch("velocity")
	check(ui.mode.symbols.any(func(s): return s.text == "test_gwu"), "显式加载函数包")
	ui._set_expression("test_gwu(")
	ui._fire()
	await settle()
	check("解析失败" in ui.notice.text and not ui.fire.disabled, "拒绝提交后可继续输入")
	ui._set_expression("test_gwu(i)")
	ui._fire()
	await settle()
	check(not ui.active_shot.is_empty() and _matches(func(t): return Vector2(0, 3*t)),
			"新会话拒绝无效输入后可直接使用新函数")


func _action_formats() -> void:
	# 从真实绘图会话切换到独立的协议样例。新会话才能重新从提交 1 开始。
	ui.link.close()
	# 即使有熟悉的名称或可绘图的元数据，也必须同时匹配两种格式。
	var meta := {"title": "测试", "symbols": []}
	var actions := [
		{"id":"normal", "input":"other/v1", "output":"gwu.curve/v1", "preview":true, "meta":meta},
		{"id":"map", "input":"gwu.formula/v1", "output":"other/v1", "preview":true, "meta":meta},
		{"id":"custom", "input":"gwu.formula/v1", "output":"gwu.curve/v1", "preview":false, "meta":meta},
	]
	var join := {"type":"join", "room":"R"}
	var joined := {"type":"joined", "room":"R", "actions":actions}
	ui.link._receive(join, joined)
	check(ui.modes.size() == 1 and ui.mode.id == "custom", "按输入和输出格式筛选绘图动作")
	ui._set_expression("x")
	check(ui.link.pending.is_empty() and ui.wait.is_stopped() and not ui.fire.disabled,
			"禁用预览仍可提交，不需要可选的视口描述")
	var submit := {"type":"submit", "action":"custom", "payload":{"expression":"x"}}
	var accepted := {"type":"accepted", "room":"R", "action":"custom", "id":1,
			"payload":{"events":[], "stop":"墨尽"}}
	ui.link._receive(submit, accepted)
	check(ui.notice_full == "墨尽" and ui.active_shot == {"events":[], "stop":"墨尽"},
			"展示房间终止原因，曲线不混入信封字段")
	ui.link._receive({"type":"submit", "action":"map", "payload":[2, 3]},
			{"type":"accepted", "room":"R", "action":"map", "id":2, "payload":null})
	check(ui.notice_full == "墨尽" and ui.active_shot.stop == "墨尽", "绘图适配器不接管其他动作")
	accepted.id = JSON.parse_string("9007199254740993")
	ui.link._receive(submit, accepted)
	check(ui.mode.is_empty() and "提交编号" in ui.notice_full, "拒绝无法精确表示的提交编号")
	accepted.id = 1
	ui.link._receive(join, joined)
	accepted.room = "other"
	ui.link._receive(submit, accepted)
	check(ui.active_shot.is_empty() and "其他房间" in ui.notice_full, "丢弃其他房间的结果")
	ui.link._receive({"type":"join", "room":"other"}, joined)
	check(ui.mode.is_empty() and "其他房间" in ui.notice_full, "核对加入的房间名称")
	joined.streams = [{"id":"clock", "output":"time/v1"}]
	ui.link._receive(join, joined)
	check(ui.mode.is_empty() and "一问一答" in ui.notice_full, "有主动推送的房间无法接入")
	joined.streams = []
	ui.link._receive(join, joined)
	check(not ui.mode.is_empty(), "允许空推送列表")
	ui.link._dispatch({"type":"update", "room":"R", "tick":1, "stream":"clock", "payload":1})
	check(ui.mode.is_empty() and "未声明" in ui.notice_full, "意外主动推送不能当作提交回复")
	actions.pop_back()
	ui.link._receive(join, joined)
	check(ui.mode.is_empty() and ui.fire.disabled and not ui.editor.editable
			and "没有可用的绘图模式" in ui.notice_full, "没有绘图动作时停用输入")
