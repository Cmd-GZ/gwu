extends Node

# 本地绘图客户端只解读声明了这对格式的动作。
const INPUT := "gwu.formula/v1"
const OUTPUT := "gwu.curve/v1"

signal joined(room: String, modes: Array)
signal evaluated(action: String, expression: String, preview: bool, curve: Dictionary, reason: String)
signal failed(reason: String)
var native
var pending: Array[Dictionary] = []
var _room := ""


func open(pack: String) -> void:
	if not ClassDB.class_exists("GwuLocal"):
		failed.emit("本地适配库未加载，请先运行 client/run.py")
		return
	native = ClassDB.instantiate("GwuLocal")
	var error: String = native.open(pack)
	if not error.is_empty():
		failed.emit(error)
		return
	_send({"type": "rooms"})


func evaluate(action: String, expression: String, preview: bool) -> void:
	_send({"type": "preview" if preview else "submit", "action": action,
			"payload": {"expression": expression}})


func _send(request: Dictionary) -> void:
	if not native or not native.request(JSON.stringify(request)):
		failed.emit("本地房间连接已关闭")
		return
	pending.append(request)
	set_process(true)


func _process(_delta: float) -> void:
	while not pending.is_empty():
		var text: String = native.poll()
		if text.is_empty():
			return
		var reply = JSON.parse_string(text)
		if not reply is Dictionary or not "type" in reply:
			failed.emit("无法读取房间响应")
			pending.clear()
			break
		_receive(pending.pop_front(), reply)
	set_process(false)


func _receive(request: Dictionary, reply: Dictionary) -> void:
	if reply.type == "update" or (reply.type == "joined"
			and (request.type != "join" or not reply.get("streams", []).is_empty())):
		pending.clear()
		failed.emit("当前绘图客户端仅支持一问一答，无法接收房间主动推送")
		return
	if ((reply.type == "joined" and reply.get("room") != request.get("room"))
			or (reply.type == "accepted" and reply.get("room") != _room)):
		pending.clear()
		failed.emit("响应来自其他房间")
		return
	if request.type in ["preview", "submit"]:
		var preview: bool = request.type == "preview"
		var text: String = request.payload.expression
		if reply.type == "rejected":
			evaluated.emit(request.action, text, preview, {}, reply.reason)
			return
		var curve = reply.get("payload")
		if (reply.type != ("preview" if preview else "accepted") or reply.get("action") != request.action
				or not curve is Dictionary or not curve.get("events") is Array or not curve.get("stop") is String):
			failed.emit("无法读取绘图结果")
			return
		evaluated.emit(request.action, text, preview, curve, "")
	elif request.type == "rooms" and reply.type == "rooms":
		if reply.rooms.size() == 1:
			_send({"type": "join", "room": reply.rooms.front()})
		else:
			failed.emit("本地服务应提供一个房间，实际收到 %d 个" % reply.rooms.size())
	elif request.type == "join" and reply.type == "joined" and reply.get("actions") is Array:
		var modes := []
		for action in reply.actions:
			if action.input != INPUT or action.output != OUTPUT:
				continue
			var meta = action.meta
			if not meta is Dictionary or not meta.get("title") is String or not meta.get("symbols") is Array:
				continue
			modes.append({"id": action.id, "preview": action.preview, "title": meta.title,
					"symbols": meta.symbols, "plot": meta.plot if meta.get("plot") is Dictionary else {}})
		if modes.is_empty():
			failed.emit("房间没有可用的绘图模式")
		else:
			_room = reply.room
			joined.emit(_room, modes)
	else:
		failed.emit(reply.get("reason", "无法读取房间响应"))


func _exit_tree() -> void:
	if native:
		native.close()
