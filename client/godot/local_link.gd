extends Node

# 本地单连接的一问一答协议。控件自行决定动作、载荷和结果的解释方式。
signal actions_received(room: String, actions: Array)
signal answered(request: Dictionary, reply: Dictionary)
signal failed(reason: String)
var pending: Array[Dictionary] = []
var _connection: Object
var _room := ""


func start(connection: Object) -> void:
	close()
	_connection = connection
	_send({"type": "rooms"})


func send_action(action: String, payload: Variant, preview := false) -> void:
	_send({"type": "preview" if preview else "submit", "action": action, "payload": payload})


func _send(request: Dictionary) -> void:
	if not _connection or not _connection.request(JSON.stringify(request, "", true, true)):
		_fail("本地房间连接已关闭")
		return
	# 控件可继续编辑原始参数。配对回复时只使用发送时的值。
	pending.append(request.duplicate(true))
	set_process(true)


func _process(_delta: float) -> void:
	while not pending.is_empty():
		var text: String = _connection.poll()
		if text.is_empty():
			return
		var reply = JSON.parse_string(text)
		if not reply is Dictionary or not reply.get("type") is String:
			_fail("无法读取房间响应")
			return
		_receive(pending.pop_front(), reply)
	set_process(false)


func _receive(request: Dictionary, reply: Dictionary) -> void:
	if reply.type == "update" or (reply.type == "joined" and (request.type != "join"
			or not reply.get("streams", []) is Array or not reply.get("streams", []).is_empty())):
		_fail("当前连接仅支持一问一答，无法接收房间主动推送")
		return
	if ((reply.type == "joined" and reply.get("room") != request.get("room"))
			or (reply.type == "accepted" and reply.get("room") != _room)):
		_fail("响应来自其他房间")
		return
	if reply.type == "accepted":
		# Godot 将 JSON 数字读作双精度数。相邻编号必须始终可以区分。
		var id = reply.get("id")
		if not (id is int or id is float) or not (id >= 1 and id < 9007199254740992 and id == floor(id)):
			_fail("无法准确读取提交编号")
			return
	if request.type in ["preview", "submit"]:
		var expected := "preview" if request.type == "preview" else "accepted"
		if reply.type == "rejected" and reply.get("reason") is String:
			answered.emit(request, reply)
		elif reply.type == expected and reply.get("action") == request.action and "payload" in reply:
			answered.emit(request, reply)
		else:
			_fail("房间响应与当前动作不匹配")
	elif request.type == "rooms" and reply.type == "rooms" and reply.get("rooms") is Array:
		if reply.rooms.size() == 1 and reply.rooms.front() is String:
			_send({"type": "join", "room": reply.rooms.front()})
		else:
			_fail("本地服务应提供一个有效房间")
	elif request.type == "join" and reply.type == "joined" and reply.get("actions") is Array:
		_room = reply.room
		actions_received.emit(_room, reply.actions)
	else:
		_fail(str(reply.get("reason", "无法读取房间响应")))


func _fail(reason: String) -> void:
	close()
	failed.emit(reason)


func close() -> void:
	set_process(false)
	pending.clear()
	_room = ""
	if _connection:
		_connection.close()
		_connection = null


func _exit_tree() -> void:
	close()
