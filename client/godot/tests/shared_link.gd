extends SceneTree

# 同一个 Godot 进程中的两条独立连接。房间程序仅由隔离验收启动。
const Link := preload("res://local_link.gd")
const Rounds := preload("res://tests/rounds.gd")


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
	conn.room_received.connect(func(room, actions, streams):
		var manifest := [room, actions.map(func(action): return action.id)]
		for action in actions:
			if action.id == "run":
				commands.append(action.meta.commands.back())
			if action.meta is Dictionary and "parameters" in action.meta:
				manifest.append([action.id, action.meta.parameters])
			if action.meta is Dictionary and "snapshot" in action.meta:
				manifest.append([action.id, action.meta.snapshot])
		if not streams.is_empty():
			manifest.append(streams)
		log.append(manifest))
	conn.answered.connect(func(request, reply):
		log.append([reply.type, request.action, reply.get("id"), reply.get("payload")]))
	conn.notified.connect(func(note): log.append(["notice", note.action, note.id, note.payload]))
	conn.updated.connect(func(event): log.append(["update", event.stream, event.tick, event.payload]))
	conn.start(channel)
	while log.is_empty():
		await process_frame
	return conn


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	# 测试场景仅供断言。宿主从 Core 读取策略，客户端不传身份。
	var policy := args[1]
	var expected_owner := args[2]
	var child := OS.execute_with_pipe(args[0], args.slice(3), true)
	if child.is_empty():
		_fail("无法启动双连接测试宿主")
		return
	var port := int(child.stdio.get_line())
	if port <= 0:
		_fail("没有收到回环端口 " + child.stderr.get_as_text())
		return
	var a := []
	var b := []
	create_timer(15.0).timeout.connect(func(): _fail("等待连接消息超时 " + str([a, b])))
	var commands := []
	var first = await _connect_peer(port, a, commands)
	var second = await _connect_peer(port, b, commands)
	if first == null or second == null:
		return
	var command := "motion/v1"
	var expected: Dictionary
	if policy == "rounds":
		command = "round/v1"
		expected = await Rounds.run(self, first, second, a, b)
	elif policy == "bounds":
		expected = await _parameters(first, second, a, b)
	else:
		if commands.size() != 2 or commands[0] != commands[1]:
			_fail("两条连接看到的命令不同")
			return
		command = commands.front()
		if policy == "single":
			expected = await _one_change(first, second, a, b)
		else:
			expected = await _owner_policy(first, second, a, b, command, expected_owner, policy == "private")
	first.close()
	second.close()
	if expected.is_empty():
		_fail("回执、权限与清单不同步 " + str([a, b]))
		return
	var final_state: String = child.stdio.get_line()
	if (not final_state.begins_with("closed ") or
			JSON.parse_string(final_state.trim_prefix("closed ")) != expected):
		_fail("宿主没有正确清理两个连接或状态不符")
		return
	print("GWU_SHARED_LINK_OK ", command, " ", policy, " ", expected_owner)
	quit(0)


func _bounds_manifest(value: Dictionary) -> Array:
	var data := {"format":"motion/v1", "value":value}
	return ["pair", ["configure", "move", "handoff"], ["configure", data], ["move", data]]


func _parameters(first, second, a: Array, b: Array) -> Dictionary:
	var before := _bounds_manifest({"max":9.0, "axes":"xy"})
	var patch := {"max":3, "axes":"x"}
	var after := {"max":3.0, "axes":"x"}
	var changed := _bounds_manifest(after)
	second.send_action("configure", patch)
	second.send_action("move", {"x":8, "y":-9}, true)
	while not second.pending.is_empty():
		await process_frame
	first.send_action("configure", {"max":0, "axes":"y"})
	first.send_action("configure", patch, true)
	first.send_action("configure", patch)
	# 该请求发出时客户端还没读到新清单，服务端必须依照已经生效的上限处理。
	first.send_action("move", {"x":4, "y":0})
	while not first.pending.is_empty():
		await process_frame
	second.send_action("move", {"x":0, "y":1}, true)
	second.send_action("move", {"x":-3, "y":0})
	while not second.pending.is_empty():
		await process_frame
	first.send_action("move", {"x":0, "y":0}, true)
	while not first.pending.is_empty():
		await process_frame
	var denied := ["rejected", "configure", null, null]
	var outside := ["rejected", "move", null, null]
	var moved := [-3.0, 0.0]
	if a != [before, denied, ["preview", "configure", null, after],
			["accepted", "configure", 1.0, after], changed, outside,
			["notice", "move", 2.0, moved], ["preview", "move", null, moved]]:
		return {}
	if b != [before, denied, ["preview", "move", null, [8.0, -9.0]],
			["notice", "configure", 1.0, after], changed, outside, ["accepted", "move", 2.0, moved]]:
		return {}
	return {"owner":"first", "position":moved, "bounds":after}


func _one_change(first, second, a: Array, b: Array) -> Dictionary:
	# 先失败，再预览，最后一人提交，另一人不能再用先前的清单提交。
	first.send_action("set", [1000001, 0])
	first.send_action("set", [8, 7], true)
	while not first.pending.is_empty():
		await process_frame
	second.send_action("set", [2, 9])
	var closed := ["pair", []]
	while not a.has(closed) or not b.has(closed):
		await process_frame
	first.send_action("set", [8, 7])
	while not first.pending.is_empty():
		await process_frame
	var opened := ["pair", ["set", "run", "move"]]
	var denied := ["rejected", "set", null, null]
	if (a != [opened, denied, ["preview", "set", null, [8.0, 7.0]], closed, denied] or
			b != [opened, ["accepted", "set", 1.0, [2.0, 9.0]], closed]):
		return {}
	return {"position":[2.0, 9.0]}


func _owner_policy(first, second, a: Array, b: Array, command: String,
		expected_owner: String, private_only: bool) -> Dictionary:
	var result := [9.0, 2.0] if command == "/swap" else [-2.0, -9.0]
	var moved := [result[0] + 3.0, result[1] - 4.0]
	var reversed_roles := expected_owner == "second"
	var owner = second if reversed_roles else first
	var peer = first if reversed_roles else second
	var owner_log := b if reversed_roles else a
	var peer_log := a if reversed_roles else b
	var padded := "  " + command + " "
	# 权限拒绝和预览都不能关掉动作、占用编号或向其他人发送通知。
	peer.send_action("set", [2, 9])
	peer.send_action("run", padded)
	while not peer.pending.is_empty():
		await process_frame
	owner.send_action("run", padded, true)
	owner.send_action("run", padded)
	owner.send_action("run", padded)
	var changed := ["pair", ["set", "move"]]
	while not owner.pending.is_empty() or not peer_log.has(changed):
		await process_frame
	# run 刚刚关闭。另一玩家按刷新后的清单使用带私有依赖的动作。
	peer.send_action("move", {"x":3, "y":-4})
	while not peer.pending.is_empty():
		await process_frame
	# 等同一条连接上的后续回执，确认前一条通知已到达或确实未发送。
	owner.send_action("set", [0, 0], true)
	while not owner.pending.is_empty():
		await process_frame
	var opened := ["pair", ["set", "run", "move"]]
	if not private_only:
		opened[1].append("handoff")
	var denied := ["rejected", "run", null, null]
	var expected_owner_log := [
			opened, ["notice", "set", 1.0, [2.0, 9.0]], ["preview", "run", null, result],
			["accepted", "run", 2.0, result], changed, denied, ["notice", "move", 3.0, moved],
			["preview", "set", null, [0.0, 0.0]],
	]
	var expected_peer_log := [
			opened, ["accepted", "set", 1.0, [2.0, 9.0]], denied,
			["notice", "run", 2.0, result], changed, ["accepted", "move", 3.0, moved],
	]
	if private_only:
		expected_owner_log = expected_owner_log.filter(func(e): return e[0] != "notice")
		expected_peer_log = expected_peer_log.filter(func(e): return e[0] != "notice")
	if owner_log != expected_owner_log or peer_log != expected_peer_log:
		return {}
	return {"owner":expected_owner, "position":moved}
