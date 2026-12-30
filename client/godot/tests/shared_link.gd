extends SceneTree

# 同一个 Godot 进程中的两条独立连接。房间程序仅由隔离验收启动。
const Link := preload("res://local_link.gd")


class Channel:
	var socket := StreamPeerTCP.new()
	var bytes := PackedByteArray()

	func request(text: String) -> bool:
		return socket.put_data((text + "\n").to_utf8_buffer()) == OK

	func poll() -> String:
		socket.poll()
		var size := socket.get_available_bytes()
		if size > 0:
			var data := socket.get_data(size)
			if data[0] != OK:
				return "invalid"
			bytes.append_array(data[1])
		var end := bytes.find(10)
		if end < 0:
			return ""
		var line := bytes.slice(0, end).get_string_from_utf8()
		bytes = bytes.slice(end + 1)
		return line

	func close() -> void:
		socket.disconnect_from_host()


func _initialize() -> void:
	_run.call_deferred()


func _fail(reason: String) -> void:
	push_error(reason)
	quit(1)


func _connect_peer(port: int, log: Array, commands: Array):
	var channel := Channel.new()
	if channel.socket.connect_to_host("127.0.0.1", port) != OK:
		_fail("无法连接回环房间")
		return null
	while channel.socket.get_status() == StreamPeerTCP.STATUS_CONNECTING:
		await process_frame
		channel.socket.poll()
	if channel.socket.get_status() != StreamPeerTCP.STATUS_CONNECTED:
		_fail("回环连接未建立")
		return null
	var conn := Link.new()
	root.add_child(conn)
	conn.failed.connect(_fail)
	conn.room_received.connect(func(room, actions, _streams):
		for action in actions:
			if action.id == "run":
				commands.append(action.meta.commands.back())
		log.append([room, actions.map(func(action): return action.id)]))
	conn.answered.connect(func(request, reply):
		log.append([reply.type, request.action, reply.get("id"), reply.get("payload")]))
	conn.notified.connect(func(note): log.append(["notice", note.action, note.id, note.payload]))
	conn.start(channel)
	while log.is_empty():
		await process_frame
	return conn


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	var child := OS.execute_with_pipe(args[0], [args[1]], true)
	if child.is_empty():
		_fail("无法启动双连接测试宿主")
		return
	var port := int(child.stdio.get_line())
	if port <= 0:
		_fail("没有收到回环端口 " + child.stderr.get_as_text())
		return
	var a := []
	var b := []
	var commands := []
	var first = await _connect_peer(port, a, commands)
	var second = await _connect_peer(port, b, commands)
	if first == null or second == null:
		return
	if commands.size() != 2 or commands[0] != commands[1]:
		_fail("两条连接看到的命令不同")
		return
	var command: String = commands.front()
	var result := [9.0, 2.0] if command == "/swap" else [-2.0, -9.0]
	var moved := [result[0] + 3.0, result[1] - 4.0]
	# 权限拒绝和预览都不能关掉动作、占用编号或向其他人发送通知。
	second.send_action("set", [2, 9])
	second.send_action("run", command)
	while a.size() < 2 or b.size() < 3:
		await process_frame
	first.send_action("run", command, true)
	first.send_action("run", command)
	first.send_action("run", command)
	while a.size() < 6 or b.size() < 5:
		await process_frame
	# 交换动作刚刚关闭。另一玩家按刷新后的清单使用带私有依赖的动作。
	second.send_action("move", {"x":3, "y":-4})
	while a.size() < 7 or b.size() < 6:
		await process_frame
	var opened := ["pair", ["set", "run", "move"]]
	var changed := ["pair", ["set", "move"]]
	var denied := ["rejected", "run", null, null]
	if a != [
			opened, ["notice", "set", 1.0, [2.0, 9.0]], ["preview", "run", null, result],
			["accepted", "run", 2.0, result], changed, denied, ["notice", "move", 3.0, moved],
	] or b != [
			opened, ["accepted", "set", 1.0, [2.0, 9.0]], denied,
			["notice", "run", 2.0, result], changed, ["accepted", "move", 3.0, moved],
	] or not first.pending.is_empty() or not second.pending.is_empty():
		_fail("回执、权限与清单不同步 " + str([a, b]))
		return
	first.close()
	second.close()
	if child.stdio.get_line() != "closed [%d,%d]" % moved:
		_fail("宿主没有正确清理两个连接或状态不符")
		return
	print("GWU_SHARED_LINK_OK ", command)
	quit(0)
