extends ColorRect

const Ink := preload("res://ink.gd")
var sheet := PanelContainer.new()
var list := VBoxContainer.new()
var heading := Label.new()
var scroll := ScrollContainer.new()
var rows: Array[Button] = []
var close_button: Button
var return_focus: Control


func _ready() -> void:
	set_anchors_and_offsets_preset(PRESET_FULL_RECT)
	color = Color(0,0,0,0.5)
	sheet.add_theme_stylebox_override("panel", Ink.surface(Color("101417"), 8, Ink.HAIRLINE))
	sheet.mouse_filter = MOUSE_FILTER_STOP
	add_child(sheet)
	var margin := MarginContainer.new()
	for side in ["left", "top", "right", "bottom"]:
		margin.add_theme_constant_override("margin_" + side, 12)
	sheet.add_child(margin)
	var column := VBoxContainer.new()
	margin.add_child(column)
	var title := HBoxContainer.new()
	column.add_child(title)
	heading.size_flags_horizontal = SIZE_EXPAND_FILL
	heading.add_theme_font_size_override("font_size", 18)
	title.add_child(heading)
	close_button = Ink.button("", "关闭", dismiss)
	close_button.custom_minimum_size = Vector2(44,44)
	Ink.icon(close_button, "close")
	title.add_child(close_button)
	scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	scroll.size_flags_vertical = SIZE_EXPAND_FILL
	scroll.follow_focus = true
	column.add_child(scroll)
	list.size_flags_horizontal = SIZE_EXPAND_FILL
	list.add_theme_constant_override("separation", 1)
	scroll.add_child(list)
	resized.connect(_layout)
	hide()


func begin(title: String) -> void:
	return_focus = get_viewport().gui_get_focus_owner()
	heading.text = "  " + title
	for item in list.get_children():
		list.remove_child(item)
		item.queue_free()
	rows.clear()


func note(text: String, highlight := false) -> void:
	var label := Label.new()
	label.text = text
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	label.add_theme_color_override("font_color", Ink.BLUE if highlight else Ink.SOFT)
	label.add_theme_font_size_override("font_size", 14)
	label.add_theme_stylebox_override("normal", StyleBoxEmpty.new())
	var margin := MarginContainer.new()
	for side in ["left", "top", "right", "bottom"]:
		margin.add_theme_constant_override("margin_" + side, 9)
	margin.add_child(label)
	list.add_child(margin)


func choice(caption: String, action: Callable, selected := false) -> void:
	var pick := Ink.button("  " + caption, caption, func():
		dismiss()
		action.call()
	)
	pick.alignment = HORIZONTAL_ALIGNMENT_LEFT
	pick.clip_text = true
	pick.custom_minimum_size.y = 48
	if selected:
		pick.add_theme_color_override("font_color", Ink.BLUE)
		pick.add_theme_stylebox_override("normal", Ink.surface(Color("14272e"), 4))
	rows.append(pick)
	list.add_child(pick)


func present() -> void:
	show()
	scroll.scroll_vertical = 0
	_layout()
	if rows.is_empty():
		close_button.grab_focus()
	else:
		rows[0].grab_focus()
	call_deferred("_layout")


func _layout() -> void:
	if not visible:
		return
	var width := minf(442, size.x - 24)
	var wanted := maxf(132, list.get_combined_minimum_size().y + 74)
	sheet.size = Vector2(width, minf(size.y - 24, wanted))
	sheet.position = ((size - sheet.size) / 2.0).round()


func dismiss() -> void:
	hide()
	if is_instance_valid(return_focus) and return_focus.is_visible_in_tree():
		return_focus.grab_focus()


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed:
		dismiss()
		accept_event()


func _input(event: InputEvent) -> void:
	if visible and event.is_action_pressed("ui_cancel"):
		dismiss()
		get_viewport().set_input_as_handled()
