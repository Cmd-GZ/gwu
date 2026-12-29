extends Control

const Ink := preload("res://ink.gd")
const Board := preload("res://plane.gd")
const Picker := preload("res://picker.gd")
const Formula := preload("res://formula.gd")
const LocalLink := preload("res://local_link.gd")

var link := LocalLink.new()
var picker := Picker.new()
var plane := Board.new()
var frame := Control.new()
var formula := Formula.new()
var room_button: Button
var mode_button: Button
var grid: Button
var restart: Button
var plus: Button
var minus: Button
var reset: Button
var help: Button
var book: Button
var keyboard: Button
var fire: Button
var replay: Button
var editor := LineEdit.new()
var symbols := HBoxContainer.new()
var stacked := false
var notice := Label.new()
var notice_full := ""
var notice_brief := ""
var wait := Timer.new()
var logo := TextureRect.new()
var brand := Label.new()
var rooms: Array = []
var modes: Array = []
var room := ""
var mode: Dictionary = {}
var switching := false
var submitting := false
var active_shot: Dictionary = {}
var header := 0.
var editor_rect := Rect2()
var safe := Rect2()
var ime_height := 0
var mobile := OS.has_feature("mobile")
var android_activity
var desktop_windows := false


func _ready() -> void:
	if mobile:
		var dpi := DisplayServer.screen_get_dpi()
		var shortest := minf(get_window().size.x, get_window().size.y)
		get_window().content_scale_factor = clampf(dpi / 160.0, 1, maxf(1, shortest / 340))
		if Engine.has_singleton("AndroidRuntime"):
			android_activity = Engine.get_singleton("AndroidRuntime").getActivity()
			desktop_windows = android_activity.getPackageManager().hasSystemFeature(
				"android.software.freeform_window_management")
	else:
		get_window().min_size = Vector2i(340, 320)
	theme = Theme.new()
	theme.default_font = Ink.ui_font()
	theme.default_font_size = 15
	get_window().title = "Graphwar Universe"
	_setup()
	resized.connect(_layout)
	_layout()
	link.received.connect(_response)
	link.failed.connect(_failure)
	var pack := ""
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--pack="):
			var path := arg.trim_prefix("--pack=")
			pack = FileAccess.get_file_as_string(path)
			if pack.is_empty():
				_failure("无法读取函数包 " + path)
				return
	switching = true
	_controls()
	link.open(pack)


func _setup() -> void:
	add_child(link)
	wait.one_shot = true
	wait.wait_time = 0.16
	wait.timeout.connect(_preview)
	add_child(wait)
	logo.texture = preload("res://assets/orbit.svg")
	logo.expand_mode = TextureRect.EXPAND_IGNORE_SIZE
	logo.stretch_mode = TextureRect.STRETCH_KEEP_ASPECT_CENTERED
	add_child(logo)
	brand.text = "GWU"
	brand.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	brand.add_theme_font_override("font", Ink.ROMAN)
	brand.add_theme_font_size_override("font_size", 25)
	brand.add_theme_color_override("font_color", Ink.TEXT)
	add_child(brand)
	room_button = _button("down", "切换房间", _rooms)
	mode_button = _button("down", "切换函数模式", _modes)
	grid = _button("grid", "切换网格", func():
		plane.show_grid = grid.button_pressed
		plane.queue_redraw())
	grid.toggle_mode = true
	grid.button_pressed = true
	restart = Ink.button("重置地图", "恢复初始障碍和目标 (R)", _reset_map)
	add_child(restart)
	help = _button("help", "操作说明", _help)
	frame.clip_contents = true
	add_child(frame)
	frame.add_child(plane)
	plane.set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	plane.landed.connect(_landed)
	add_child(formula)
	plus = _button("add", "放大", func(): plane.zoom_at(plane.size/2, 1.32))
	minus = _button("minus", "缩小", func(): plane.zoom_at(plane.size/2, 1.0/1.32))
	reset = _button("reset", "重置视图", plane.home)
	book = _button("book", "示例与可用记法", _symbols)
	keyboard = _button("keyboard", "用系统输入法编辑", _system_edit)
	keyboard.visible = OS.has_feature("android") and DisplayServer.has_feature(DisplayServer.FEATURE_NATIVE_DIALOG_INPUT)
	replay = _button("replay", "重播本次发射", _replay)
	fire = Ink.button("发射    ", "发射", _fire, true)
	Ink.icon(fire, "launch", true)
	add_child(fire)
	add_child(editor)
	symbols.add_theme_constant_override("separation", 0)
	add_child(symbols)
	editor.placeholder_text = "输入表达式"
	editor.accessibility_name = "表达式"
	editor.keep_editing_on_text_submit = true
	# 书本、词表和快捷键都会取得焦点，插入记法时仍需要原来的选区。
	editor.deselect_on_focus_loss_enabled = false
	editor.virtual_keyboard_enabled = true
	editor.context_menu_enabled = true
	editor.shortcut_keys_enabled = true
	editor.middle_mouse_paste_enabled = true
	editor.clear_button_enabled = true
	var mono := SystemFont.new()
	mono.font_names = PackedStringArray(["JetBrains Mono", "DejaVu Sans Mono", "Consolas", "monospace"])
	editor.add_theme_font_override("font", mono)
	editor.add_theme_color_override("font_color", Ink.TEXT)
	editor.add_theme_color_override("caret_color", Ink.BLUE)
	editor.add_theme_color_override("selection_color", Color("225363"))
	editor.add_theme_color_override("clear_button_color", Ink.FAINT)
	editor.add_theme_color_override("clear_button_color_pressed", Ink.TEXT)
	for state in ["normal", "focus", "read_only"]:
		editor.add_theme_stylebox_override(state, StyleBoxEmpty.new())
	editor.text_submitted.connect(func(_text): _fire())
	editor.text_changed.connect(_edited)
	editor.focus_entered.connect(queue_redraw)
	editor.focus_exited.connect(queue_redraw)
	notice.add_theme_font_size_override("font_size", 14)
	notice.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	notice.vertical_alignment = VERTICAL_ALIGNMENT_CENTER
	notice.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	notice.max_lines_visible = 2
	notice.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	notice.clip_text = true
	notice.mouse_filter = MOUSE_FILTER_IGNORE
	notice.mouse_default_cursor_shape = CURSOR_POINTING_HAND
	notice.gui_input.connect(_notice_input)
	add_child(notice)
	add_child(picker)


func _button(icon: String, hint: String, action: Callable) -> Button:
	var button := Ink.button("", hint, action)
	if not icon.is_empty():
		Ink.icon(button, icon, icon == "down")
	add_child(button)
	return button


func _place(control: Control, left: float, top: float, width: float, height: float) -> void:
	control.position = Vector2(left, top).round()
	control.size = Vector2(maxf(0,width),maxf(0,height)).round()


func _process(_delta: float) -> void:
	if mobile:
		var height := maxi(0, DisplayServer.virtual_keyboard_get_height())
		if ime_height != height:
			ime_height = height
			_layout()


func _layout() -> void:
	if not is_node_ready():
		return
	safe = Rect2(Vector2.ZERO, size)
	if mobile:
		var scale_factor := get_window().content_scale_factor
		var usable := Rect2(DisplayServer.get_display_safe_area())
		if usable.has_area():
			safe = safe.intersection(Rect2(usable.position/scale_factor,usable.size/scale_factor))
		# Waydroid 最大化后仍覆盖窗口按钮，此时系统上报的标题栏高度为 0。
		if desktop_windows or (android_activity != null and android_activity.isInMultiWindowMode()):
			safe = safe.intersection(Rect2(0, 46, size.x, maxf(1, size.y-46)))
		safe.end.y = minf(safe.end.y, size.y - ime_height/scale_factor)
	var w := safe.size.x
	var h := safe.size.y
	var x := safe.position.x
	var y := safe.position.y
	var small := w < 680
	var short := h < 505
	var pad := 12. if small or short else clampf(w*0.035, 24, 56)
	var bar := 48. if small or short else 68.
	header = y + bar
	var compact := w < 390
	brand.add_theme_font_size_override("font_size", 18 if compact else 25)
	logo.visible = w >= 472
	_place(logo, x+pad, y+(bar-36)/2, 36, 36)
	_place(brand, x+pad+(44 if logo.visible else 0), y+(bar-40)/2, 46 if compact else 63, 40)
	var middle := x+w*0.5
	if w < 620:
		middle = x + (w - 94 + (44 if logo.visible else 0) + (45 if compact else 61)) / 2
	var cy := y+(bar-44)*0.5
	for button in [room_button,mode_button]:
		button.add_theme_font_size_override("font_size", 13 if compact else 15)
	_place(room_button, middle-(86 if compact else 110), cy, 72 if compact else 92, 44)
	_place(mode_button, middle-(1 if compact else 4), cy, 88 if compact else 114, 44)
	restart.visible = w >= 720 and _can_reset()
	_place(restart, x+w-pad-192, cy, 94, 44)
	_place(grid, x+w-pad-90, cy, 44, 44)
	_place(help, x+w-pad-42, cy, 44, 44)
	var dock := _layout_editor(pad, small, short)
	var notice_height := _layout_notice(x+pad, dock, w-2*pad)
	formula.visible = not short or (stacked and h >= 420)
	var math_height := (52. if small else 62.) if formula.visible else 0.
	var top := header + (math_height if formula.visible else 4.)
	var bounds: Array = plane.camera.bounds
	var aspect: float = (bounds[1]-bounds[0])/(bounds[3]-bounds[2])
	var bounded := not plane.world.is_empty()
	var reserve := notice_height + (2 if short else 12)
	var inset := 49. if small else 58.
	# 键盘弹出后，按钮放到侧面有时能为地图留出更多空间。
	var under := w < 720 and not short
	if stacked and bounded and dock-top-reserve-50 < (w-2*pad-inset*2)/aspect:
		under = false
	if under:
		inset = 0.
		reserve += 50
	var plot_height := maxf(1, dock-top-reserve)
	var plot_width := minf(w-2*pad-inset*2, plot_height * (aspect if bounded else 2.2))
	if under:
		plot_height = minf(plot_height, (plot_width / aspect + 10) if bounded else plot_width*1.34)
		top += maxf(0, (dock-reserve-top-plot_height)*0.5)
	_place(frame, x+(w-plot_width)*0.5, top, plot_width, plot_height)
	_place(formula, x+pad, top-math_height, w-2*pad, math_height)
	var tx := minf(frame.position.x+plot_width+12, x+w-48)
	var ty := frame.position.y + (plot_height-132)/2
	for i in 3:
		var key: Button = [minus,reset,plus][i] if under else [plus,minus,reset][i]
		key.visible = under or plot_height >= 135
		if under:
			_place(key, x+w/2-72+50*i, frame.position.y+plot_height+6, 44, 44)
		else:
			_place(key, tx, ty + i*44, 44, 44)
	picker.set_anchors_and_offsets_preset(PRESET_TOP_LEFT)
	_place(picker, x, y, w, h)
	queue_redraw()


func _layout_editor(pad: float, small: bool, short: bool) -> float:
	var width := minf(850, safe.size.x-2*pad)
	var x := roundf(safe.get_center().x-width/2)
	var bottom := safe.end.y-(10 if small or short else 26)
	var line := 48. if small or short else 54.
	# 窄屏按剩余高度逐步收起符号行、上方公式，最后才压缩输入框。
	stacked = safe.size.x < 530 and safe.size.y >= 360
	symbols.visible = stacked and safe.size.y >= 480 and symbols.get_child_count() > 0
	if stacked:
		# 竖屏给公式留整行。常用记法从房间词表生成，完整列表仍在书本里。
		editor_rect = Rect2(x, bottom-2*line-12, width, line)
		editor.add_theme_font_size_override("font_size", 14 if width < 345 else 16)
		_place(editor, x+4, editor_rect.position.y, width-8, line)
		_place(symbols, x, editor_rect.position.y-48, width, 44)
		_place(book, x, bottom-line, 48, line)
		_place(keyboard, x+52, bottom-line, 48, line)
		_place(replay, x+(104 if keyboard.visible else 52), bottom-line, 48, line)
		fire.text = "发射       "
		_place(fire, x+width-116, bottom-line, 116, line)
		return editor_rect.position.y-(48. if symbols.visible else 0.)
	var narrow := safe.size.x < 440
	var send_width := 52. if narrow else (90. if small else 106.)
	fire.text = "" if narrow else "发射       "
	var gap := 9. if small else 16.
	editor_rect = Rect2(x, bottom-line, width-send_width-gap, line)
	_place(fire, editor_rect.end.x+gap, bottom-line, send_width, line)
	_place(book, x+3, bottom-line, 44, line)
	_place(keyboard, x+47, bottom-line, 44, line)
	_place(replay, editor_rect.end.x-44, bottom-line, 44, line)
	editor.add_theme_font_size_override("font_size", 14 if narrow else (16 if small else 18))
	var left := (99 if keyboard.visible else 54) + (0 if small else 10)
	_place(editor, x+left, bottom-line, editor_rect.size.x-left-(46 if replay.visible else 13), line)
	return editor_rect.position.y


func _draw() -> void:
	draw_rect(Rect2(Vector2.ZERO,size), Ink.PAPER)
	draw_line(Vector2(safe.position.x,header),Vector2(safe.end.x,header), Ink.HAIRLINE)
	var divider_x := room_button.position.x + room_button.size.x + 8.
	draw_line(Vector2(divider_x,room_button.position.y+14), Vector2(divider_x,room_button.position.y+30), Ink.HAIRLINE)
	draw_line(Vector2(editor_rect.position.x,editor_rect.end.y), editor_rect.end,
			Ink.BLUE if editor.has_focus() else Color("56636a"), 2.0 if editor.has_focus() else 1.0)
	if not stacked:
		var sx := editor_rect.position.x+(91. if keyboard.visible else 47.)
		draw_line(Vector2(sx,editor_rect.position.y+13),Vector2(sx,editor_rect.end.y-13), Color("343b42"))


func _controls() -> void:
	room_button.disabled = switching or submitting or rooms.is_empty()
	mode_button.disabled = switching or submitting or modes.size() < 2
	restart.disabled = switching or submitting
	book.disabled = switching or submitting or mode.is_empty()
	keyboard.disabled = book.disabled
	for button in symbols.get_children():
		button.disabled = book.disabled
	fire.disabled = switching or submitting or mode.is_empty() or editor.text.strip_edges().is_empty()
	replay.visible = _can_replay()
	_layout()


func _message(message: String, color := Ink.SOFT, brief := "") -> void:
	notice_full = message
	notice_brief = brief
	notice.add_theme_color_override("font_color", color)
	_layout()


func _layout_notice(left: float, dock: float, width: float) -> float:
	# 每次布局都从全文开始。长错误可以换行，点按可读完整内容。
	var font := notice.get_theme_font("font")
	var px := notice.get_theme_font_size("font_size")
	var long_text := font.get_string_size(notice_full, HORIZONTAL_ALIGNMENT_LEFT, -1, px).x > floorf(width)
	notice.text = notice_brief if long_text and not notice_brief.is_empty() else notice_full
	notice.mouse_filter = MOUSE_FILTER_STOP if long_text else MOUSE_FILTER_IGNORE
	notice.tooltip_text = notice_full if long_text else ""
	var height := 26.
	if long_text and font.get_string_size(notice.text, HORIZONTAL_ALIGNMENT_LEFT, -1, px).x > floorf(width):
		height = 50.
	_place(notice, left, dock-height-2, width, height)
	return height


func _notice_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed and event.button_index == MOUSE_BUTTON_LEFT:
		notice.accept_event()
		picker.begin("详情")
		picker.note(notice_full)
		picker.present()


func _failure(reason: String) -> void:
	wait.stop()
	_message(reason, Ink.RED)
	switching = true
	_controls()


func _join(name_of_room: String) -> void:
	switching = true
	wait.stop()
	_controls()
	link.send({"type":"join","room":name_of_room})


func _can_reset() -> bool:
	return mode.get("plot", {}).get("can_reset", false)


func _reset_map() -> void:
	if not _can_reset() or switching or submitting:
		return
	switching = true
	wait.stop()
	_controls()
	link.send({"type":"reset"})


func _select(index: int) -> void:
	wait.stop()
	mode = modes[index]
	_shortcuts()
	mode_button.text = mode.title + ("     " if modes.size() > 1 else "")
	var plot: Dictionary = mode.get("plot", {})
	plane.configure(plot)
	var examples: Array = plot.get("examples", [])
	_set_expression("" if examples.is_empty() else examples[0])


func _shortcuts() -> void:
	for old in symbols.get_children():
		symbols.remove_child(old)
		old.queue_free()
	for entry in mode.symbols:
		if entry.text.length() > 3:
			continue
		var caption := str({"*":"×", "-":"−", "(":"( )"}.get(entry.text, entry.text))
		var key := Ink.button(caption, entry.description, _insert.bind(entry))
		key.size_flags_horizontal = SIZE_EXPAND_FILL
		key.add_theme_font_override("font", Ink.ROMAN)
		key.add_theme_font_size_override("font_size", 20)
		symbols.add_child(key)
		if symbols.get_child_count() == 7:
			break


func _set_expression(text: String) -> void:
	editor.deselect()
	editor.text = text
	editor.caret_column = text.length()
	_edited(text)
	wait.stop()
	_preview()


func _edited(text: String) -> void:
	active_shot = {}
	wait.stop()
	plane.show_path([], "", true)
	formula.display(mode.get("plot", {}).get("notation", ""), text)
	_message("")
	_controls()
	if not text.strip_edges().is_empty() and not switching and not submitting:
		wait.start()


func _preview() -> void:
	if not switching and not submitting and not editor.text.strip_edges().is_empty():
		link.send({"type":"preview", "mode":mode.id, "expression":editor.text})


func _fire() -> void:
	if fire.disabled or submitting or picker.visible:
		return
	wait.stop()
	submitting = true
	_controls()
	_message("")
	link.send({"type":"submit", "mode":mode.id, "expression":editor.text})
	if mobile:
		editor.release_focus()


func _response(request: Dictionary, reply: Dictionary) -> void:
	if request.type == "preview" and (switching or submitting or request.mode != mode.id or request.expression != editor.text):
		return
	if request.type == "submit":
		submitting = false
		if request.expression != editor.text:
			# 异步等待期间输入已变更。跳过旧弹道动画，但接收已生效的命中。
			if reply.type == "shot":
				plane.show_path(reply.events, reply.stop, false, reply.get("effects", []))
			_edited(editor.text)
			return
	if request.type in ["join", "reset"]:
		switching = false
	match reply.type:
		"rooms":
			rooms = reply.rooms
			if rooms.is_empty():
				_failure("没有可加入的房间")
			else:
				_join(rooms[0])
		"joined":
			room = reply.room
			room_button.text = (room if room.length() > 1 else "房间 " + room) + "    "
			modes = reply.modes
			if modes.is_empty():
				_failure("房间没有可用模式")
			elif request.type == "reset":
				mode = modes[0]
				plane.configure(mode.plot, true)
				_set_expression(editor.text)
			else:
				_select(0)
		"rejected":
			if request.type == "rooms":
				_failure(reply.reason)
			else:
				_message(reply.reason, Ink.RED)
		"preview":
			formula.display(mode.get("plot", {}).get("notation", ""), editor.text, reply.get("powers", []))
			plane.show_path(reply.events, reply.stop, true)
			if reply.stop != "ParameterLimit":
				_message(_reason(reply.stop), Ink.RED)
		"shot":
			active_shot = reply
			formula.display(mode.get("plot", {}).get("notation", ""), editor.text, reply.get("powers", []))
			plane.show_path(reply.events, reply.stop, false, reply.get("effects", []))
			if not plane.playing:
				_landed()
	_controls()


func _can_replay() -> bool:
	return (not switching and not submitting and not active_shot.is_empty()
			and not plane.preview and not plane.segments.is_empty())


func _replay() -> void:
	if _can_replay():
		_message("")
		plane.replay()


func _reason(code: String) -> String:
	return {
		"ObstacleHit": "撞到障碍", "OutOfBounds": "飞出边界",
		"ParameterLimit": "到达参数上限", "NonFinite": "函数值无定义或超出数值范围",
		"StepMismatch": "采样未达到所需精度，轨迹已截断",
	}.get(code, code)


func _landed() -> void:
	if active_shot.is_empty():
		return
	var summary := _reason(active_shot.stop)
	for effect in active_shot.get("effects", []):
		if effect.type == "target_hit":
			var hit := "命中目标    (%.3f, %.3f)    t = %.3f" % [effect.x, effect.y, effect.t]
			var brief := "命中目标    t = %.3f" % effect.t
			_message(hit + "    ·    " + summary, Ink.GOLD, brief + "    ·    " + summary)
			return
	var events: Array = active_shot.events
	if not events.is_empty() and events[-1].type == "point":
		var e: Dictionary = events[-1]
		_message(summary + "    (%.3f, %.3f)    t = %.3f" % [e.x, e.y, e.t],
				Ink.SOFT, summary + "    t = %.3f" % e.t)
		return
	_message(summary)


func _rooms() -> void:
	picker.begin("本地房间")
	for id in rooms:
		picker.choice("房间 " + id if id.length() == 1 else id, _join.bind(id), room == id)
	if _can_reset():
		picker.choice("重置地图", _reset_map)
	picker.present()


func _modes() -> void:
	picker.begin("函数模式")
	for i in modes.size():
		picker.choice(modes[i].title, _select.bind(i), modes[i].id == mode.id)
	picker.present()


func _symbols() -> void:
	picker.begin("表达式")
	var examples: Array = mode.get("plot", {}).get("examples", [])
	if not examples.is_empty():
		picker.note("示例　替换当前输入", true)
		for example in examples:
			picker.choice(example, _set_expression.bind(example))
	picker.note("房间词表　插入到光标处", true)
	for entry in mode.symbols:
		picker.choice(entry.usage + "      " + entry.description, _insert.bind(entry))
	picker.present()


func _insert(entry: Dictionary) -> void:
	editor.grab_focus()
	editor.edit()
	var call_like: bool = entry.usage.begins_with(entry.text+"(") and entry.usage.ends_with(")")
	var token: String = entry.text
	if call_like:
		token += "("
	var selection := editor.get_selected_text()
	if editor.has_selection():
		var start := editor.get_selection_from_column()
		editor.delete_text(start, editor.get_selection_to_column())
		editor.deselect()
		editor.caret_column = start
	var paired := token.ends_with("(")
	editor.insert_text_at_caret(token + (selection + ")" if paired else ""))
	if paired and selection.is_empty():
		editor.caret_column -= 1
	# 单纯的 insert_text_at_caret 不保证发出 text_changed。
	_edited(editor.text)


func _system_edit() -> void:
	# Android 有实体键盘时，普通 LineEdit 可能不显示软键盘。
	# 原生编辑框仍支持系统输入法、长按选区和剪贴板操作。
	editor.release_focus()
	var error := DisplayServer.dialog_input_text("表达式", "", editor.text, _set_expression)
	if error != OK:
		_message("无法打开系统编辑器，请使用下方输入框", Ink.RED)


func _help() -> void:
	picker.begin("操作说明")
	picker.note("表达式", true)
	picker.note("点书本查看示例和房间词表。编辑时显示预览，按回车或点发射查看实际结果。重播不会重复提交。")
	picker.note("选中文字后点函数名，可用函数包裹选区。点按缩短的结果或错误提示可查看全文。")
	if keyboard.visible:
		picker.note("点键盘按钮打开系统编辑器，点入文字即可使用输入法。长按可选择文字和粘贴。")
	if _can_reset():
		picker.note("击中红色目标后弹道仍会继续。撞到灰色障碍会炸开一个洞，下一发可以从洞里穿过。打开房间菜单选「重置地图」可恢复目标和地形。")
	picker.note("视图", true)
	picker.note("拖动画布平移，滚轮或双指缩放。按住 X 或 Y 滚动可以只缩放一根轴。用四角按钮重置视图。")
	picker.present()


func _unhandled_key_input(event: InputEvent) -> void:
	if not event.pressed or event.echo or picker.visible or editor.has_focus():
		return
	match event.keycode:
		KEY_ENTER, KEY_KP_ENTER:
			_fire()
		KEY_0:
			plane.home()
		KEY_R:
			_reset_map()
		KEY_G:
			grid.button_pressed = not grid.button_pressed
			plane.show_grid = grid.button_pressed
			plane.queue_redraw()
		KEY_SLASH:
			editor.grab_focus()
			editor.edit()
			editor.select_all()
		_:
			return
	get_viewport().set_input_as_handled()
