extends Node

# 一个连接可同时有待答请求和房间主动更新。控件解释各自的载荷。
signal room_received(room: String, actions: Array, streams: Array)
signal answered(request: Dictionary, reply: Dictionary)
signal updated(event: Dictionary)
signal failed(reason: String)
var pending: Array[Dictionary] = []
var _connection: Object
var _room := ""
var _streams := {}
var _seen := {}
var _tick := 0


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
	# 事件流可能一直有数据。每帧给输入和绘制留出时间。
	for _message in 64:
		if not _connection:
			set_process(false)
			return
		var text: String = _connection.poll()
		if text.is_empty():
			return
		var reply = JSON.parse_string(text)
		if not reply is Dictionary or not reply.get("type") is String:
			_fail("无法读取房间响应")
			return
		_dispatch(reply)


static func _valid_id(id: Variant) -> bool:
	# Godot 将 JSON 数字读作双精度数。相邻编号必须始终可以区分。
	return (id is int or id is float) and id >= 1 and id < 9007199254740992 and id == floor(id)


func _dispatch(reply: Dictionary) -> void:
	if reply.type == "joined" and not _room.is_empty():
		# 规则更新可在没有请求时到达，也可以穿插在请求与回复之间。
		_manifest(_room, reply)
	elif reply.type == "update":
		var stream = reply.get("stream")
		var tick = reply.get("tick")
		if reply.get("room") != _room or not stream is String or not _streams.has(stream):
			_fail("更新来自其他房间或未声明的事件流")
		elif not _valid_id(tick) or tick < _tick or (tick == _tick and _seen.has(stream)) or "payload" not in reply:
			_fail("无法读取事件或时钟顺序错误")
		else:
			if tick > _tick:
				_tick = int(tick)
				_seen.clear()
			_seen[stream] = true
			updated.emit(reply)
	elif pending.is_empty():
		_fail("没有与房间响应对应的请求")
	else:
		_receive(pending.pop_front(), reply)


func _receive(request: Dictionary, reply: Dictionary) -> void:
	if reply.type == "accepted" and reply.get("room") != _room:
		_fail("响应来自其他房间")
		return
	if reply.type == "accepted" and not _valid_id(reply.get("id")):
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
		if reply.rooms.size() == 1 and reply.rooms.front() is String and not reply.rooms.front().strip_edges().is_empty():
			_send({"type": "join", "room": reply.rooms.front()})
		else:
			_fail("本地服务应提供一个有效房间")
	elif request.type == "join" and reply.type == "joined":
		_manifest(request.room, reply)
	else:
		_fail(str(reply.get("reason", "无法读取房间响应")))


func _manifest(room: String, reply: Dictionary) -> void:
	if reply.get("room") != room:
		_fail("响应来自其他房间")
		return
	var streams = reply.get("streams", [])
	if not reply.get("actions") is Array or not streams is Array:
		_fail("无法读取房间清单")
		return
	var names := {}
	for stream in streams:
		if (not stream is Dictionary or not stream.get("id") is String or stream.id.strip_edges().is_empty()
				or not stream.get("output") is String or stream.output.strip_edges().is_empty()
				or names.has(stream.id)):
			_fail("事件流声明无效或重复")
			return
		names[stream.id] = true
	_streams = names
	_room = room
	room_received.emit(_room, reply.actions, streams)


func _fail(reason: String) -> void:
	close()
	failed.emit(reason)


func close() -> void:
	set_process(false)
	pending.clear()
	_room = ""
	_streams.clear()
	_seen.clear()
	_tick = 0
	if _connection:
		_connection.close()
		_connection = null


func _exit_tree() -> void:
	close()
