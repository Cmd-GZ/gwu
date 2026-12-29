extends "res://local_link.gd"

# 仅此绘图适配器理解公式、曲线格式和自定义函数包。
const INPUT := "gwu.formula/v1"
const OUTPUT := "gwu.curve/v1"

signal joined(room: String, modes: Array)
signal evaluated(action: String, expression: String, preview: bool, curve: Dictionary, reason: String)
var _plots := {}


func _init() -> void:
	room_received.connect(_plot_actions)
	answered.connect(_plot_reply)


func open(pack: String) -> void:
	if not ClassDB.class_exists("GwuLocal"):
		_fail("本地适配库未加载，请先运行 client/run.py")
		return
	var native = ClassDB.instantiate("GwuLocal")
	var error: String = native.open(pack)
	if not error.is_empty():
		_fail(error)
		return
	start(native)


func evaluate(action: String, expression: String, preview: bool) -> void:
	send_action(action, {"expression": expression}, preview)


func _plot_actions(room: String, actions: Array, streams: Array) -> void:
	_plots.clear()
	if not streams.is_empty():
		_fail("当前绘图界面仅支持一问一答，无法接收房间主动推送")
		return
	var modes := []
	for action in actions:
		if not action is Dictionary or action.get("input") != INPUT or action.get("output") != OUTPUT:
			continue
		var meta = action.get("meta")
		if (not action.get("id") is String or not action.get("preview") is bool
				or not meta is Dictionary or not meta.get("title") is String or not meta.get("symbols") is Array):
			continue
		_plots[action.id] = true
		modes.append({"id": action.id, "preview": action.preview, "title": meta.title,
				"symbols": meta.symbols, "plot": meta.plot if meta.get("plot") is Dictionary else {}})
	if modes.is_empty():
		_fail("房间没有可用的绘图模式")
	else:
		joined.emit(room, modes)


func _plot_reply(request: Dictionary, reply: Dictionary) -> void:
	if not _plots.has(request.action):
		return
	var preview: bool = request.type == "preview"
	var text: String = request.payload.expression
	if reply.type == "rejected":
		evaluated.emit(request.action, text, preview, {}, reply.reason)
		return
	var curve = reply.payload
	if not curve is Dictionary or not curve.get("events") is Array or not curve.get("stop") is String:
		_fail("无法读取绘图结果")
		return
	evaluated.emit(request.action, text, preview, curve, "")
