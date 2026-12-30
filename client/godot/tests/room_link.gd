extends SceneTree

# 独立项目中没有绘图脚本和 GDExtension。由外层测试控制进程超时。
const Link := preload("res://local_link.gd")
var link := Link.new()
var position := [0.0, 0.0]
var idle_updates := 0
var queued_updates := 0
var results := []


class Pipe:
	var io: FileAccess
	var bytes := PackedByteArray()

	func request(text: String) -> bool:
		io.store_line(text)
		io.flush()
		return io.get_error() == OK

	func poll() -> String:
		# 非阻塞管道可以拆开一行甚至一个 UTF-8 字符。按行切分后再解码。
		var end := bytes.find(10)
		if end < 0:
			bytes.append_array(io.get_buffer(4096))
			end = bytes.find(10)
		if end < 0:
			return ""
		var line := bytes.slice(0, end).get_string_from_utf8()
		bytes = bytes.slice(end + 1)
		return line

	func close() -> void:
		io.close()


class Scripted:
	var incoming: Array = []

	func request(_text: String) -> bool:
		return true

	func poll() -> String:
		if incoming.is_empty():
			return ""
		var line = incoming.pop_front()
		return line if line is String else JSON.stringify(line)

	func close() -> void:
		incoming.clear()


func _check_json() -> bool:
	# 用原始行保留转义、重复键和极小数的十进制表示。
	var channel := Scripted.new()
	var conn := Link.new()
	root.add_child(conn)
	var seen := []
	conn.answered.connect(func(_request, reply): seen.append(reply.payload))
	conn.failed.connect(func(reason): seen.append(reason))
	var hello := [
		'{"type":"rooms","rooms":["r"]}',
		'{"type":"joined","room":"r","actions":[{"id":"a","input":"i","output":"o","preview":true}]}',
	]
	conn.start(channel)
	channel.incoming = hello.duplicate()
	conn._process(0)
	conn.send_action("a", 1, true)
	channel.incoming = [
		r'{"type":"preview","action":"a","payload":{"a\\u0000b":"x:\"5e-324\"","a�b":2,"rest":[true,false,null],"n":[1.0,1e-308,2.2250738585072014e-308,5e-324,-5e-324,1e-320,0.000010000000000001,0.000010000000000002,0.00001,-0.0,5e-324]}}',
	]
	conn._process(0)
	if (seen.size() != 1 or not seen[0] is Dictionary or seen[0].get(r"a\u0000b") != 'x:"5e-324"'
			or seen[0].get("a�b") != 2 or not seen[0].get("n") is Array):
		push_error("字面转义、非零字符或数字列表丢失 " + str(seen))
		return false
	var bits := []
	var bytes := PackedByteArray()
	bytes.resize(8)
	for number in seen[0].n:
		bytes.encode_double(0, number)
		bytes.reverse()
		bits.append(bytes.hex_encode())
	if bits != ["3ff0000000000000", "000730d67819e8d2", "0010000000000000",
			"0000000000000001", "8000000000000001", "00000000000007e8",
			"3ee4f8b588e36b3f", "3ee4f8b588e36d8d", "3ee4f8b588e368f1",
			"8000000000000000", "0000000000000001"]:
		push_error("房间数值静默变化 " + str(bits))
		return false
	var invalid := {
		'{"type":"accepted","room":1,"action":"a","id":1,"payload":1}': "标识",
		'{"type":"accepted","room":"r","action":[],"id":1,"payload":1}': "标识",
		'{"type":"preview","action":1,"payload":1}': "标识",
		'{"type":"notice","room":false,"action":"a","id":1,"payload":1}': "标识",
		'{"type":"joined","room":{},"actions":[]}': "标识",
		r'{"type":"accepted","room":"r","action":"a","id":1,"\u0069d":2,"payload":1}': "重复",
		r'{"type":"accepted","room":"r","action":"a","id":1,"payload":[{"a":1,"a":2}]}': "重复",
		r'{"type":"accepted","room":"r","action":"a","id":1,"payload":{"a\u0000b":1,"a�b":2}}': "NUL",
		r'{"type":"accepted","room":"r","action":"a","id":1,"payload":"a\\\u0000b"}': "NUL",
		'{"type":"accepted","room":"r","action":"a","id":1,"payload":1e309}': "数值",
		'{"type":"accepted","room":"r","action":"a","id":1,"payload":1e-400}': "数值",
	}
	for bad in invalid:
		seen.clear()
		conn.start(channel)
		channel.incoming = hello.duplicate()
		conn._process(0)
		conn.send_action("a", 1)
		conn.send_action("a", 2)
		channel.incoming = [bad, '{"type":"accepted","room":"r","action":"a","id":2,"payload":2}']
		conn._process(0)
		if (seen.size() != 1 or not seen[0] is String or invalid[bad] not in seen[0]
				or not conn.pending.is_empty() or not channel.incoming.is_empty()):
			push_error("异常响应未终止连接 " + str(bad) + " " + str(seen))
			return false
	conn.queue_free()
	return true


func _check_streams() -> bool:
	# 单独构造真实样例不产生的消息。两条流可共享一拍，刷新清单不能重置时钟。
	var channel := Scripted.new()
	var conn := Link.new()
	root.add_child(conn)
	var seen := []
	conn.room_received.connect(func(_room, actions, _streams): seen.append(actions.size()))
	conn.updated.connect(func(event): seen.append(event.stream))
	conn.answered.connect(func(request, _reply): seen.append(request.action))
	conn.failed.connect(func(_reason): seen.append("failed"))
	var a := {"id":"a", "output":"v1"}
	var b := {"id":"b", "output":"v1"}
	var join := {"type":"joined", "room":"r", "actions":[], "streams":[a,b]}
	var run := {"id":"run", "input":"v1", "output":"v1", "preview":false}
	var enabled := join.merged({"actions":[run]}, true)
	var event := {"type":"update", "room":"r", "tick":4, "stream":"a", "payload":null}
	var hello := [{"type":"rooms", "rooms":["r"]}, enabled]
	conn.start(channel)
	channel.incoming = hello.duplicate(true)
	conn._process(0)
	conn.send_action("run", {})
	channel.incoming = [
		event, enabled, event.merged({"stream":"b"}, true),
		{"type":"accepted", "id":1, "room":"r", "action":"run", "payload":null},
		join.merged({"streams":[b]}, true), join, event,
	]
	conn._process(0)
	if seen != [1, "a", 1, "b", "run", 0, 0, "failed"] or not conn.pending.is_empty():
		push_error("刷新或事件错误地消耗了请求 " + str(seen))
		return false
	for invalid in [
			join.merged({"room":"elsewhere"}, true), join.merged({"streams":[a,a]}, true),
			join.merged({"actions":[run, run]}, true), join.merged({"actions":[null]}, true),
			join.merged({"actions":[run.merged({"id":" "}, true)]}, true),
			join.merged({"actions":[run.merged({"input":null}, true)]}, true),
			join.merged({"actions":[run.merged({"output":""}, true)]}, true),
			join.merged({"actions":[run.merged({"preview":1}, true)]}, true),
			event.merged({"room":"elsewhere"}, true), event.merged({"stream":"missing"}, true),
			event.merged({"tick":3, "stream":"b"}, true), event.merged({"tick":4.5}, true),
			event.merged({"tick":9007199254740992}, true),
			{"type":"update", "room":"r", "stream":"b", "tick":5},
	]:
		seen.clear()
		conn.start(channel)
		channel.incoming = hello + [event, invalid]
		conn._process(0)
		if seen != [1, "a", "failed"]:
			push_error("错误事件未被拒绝 " + str(invalid) + " " + str(seen))
			return false
	conn.queue_free()
	return true


func _check_notices() -> bool:
	# 单连接 Wasm 样例没有其他玩家。这里按服务端的投递顺序交错通知、回执和清单。
	var channel := Scripted.new()
	var conn := Link.new()
	root.add_child(conn)
	var seen := []
	conn.notified.connect(func(note): seen.append([note.action, note.id, note.payload, conn.pending.size()]))
	conn.answered.connect(func(_request, reply): seen.append(reply.type))
	conn.updated.connect(func(event): seen.append(event.tick))
	conn.failed.connect(func(_reason): seen.append("failed"))
	var run := {"id":"run", "input":"v1", "output":"v1", "preview":false}
	var joined := {"type":"joined", "room":"r", "actions":[run], "streams":[{"id":"a", "output":"v1"}]}
	var refresh := joined.merged({"actions":[run.merged({"id":"other"}, true)]}, true)
	var hello := [{"type":"rooms", "rooms":["r"]}, joined]
	var event := {"type":"update", "room":"r", "stream":"a", "tick":7, "payload":null}
	var notice := {"type":"notice", "room":"r", "id":4, "action":"run", "payload":null}
	var later := notice.merged({"action":"other", "id":9, "payload":["ok"]}, true)
	conn.start(channel)
	channel.incoming = hello.duplicate(true)
	conn._process(0)
	conn.send_action("run", {})
	conn.send_action("run", {})
	channel.incoming = [
		event, notice.merged({"type":"accepted"}, true), notice, refresh,
		{"type":"rejected", "reason":"已关闭"}, later, event.merged({"tick":8}, true),
	]
	conn._process(0)
	var expected := [7.0, "accepted", ["run", 4.0, null, 1], "rejected", ["other", 9.0, ["ok"], 0], 8.0]
	if seen != expected or not conn.pending.is_empty():
		push_error("通知与回执或时钟互相干扰 " + str(seen))
		return false
	# 重连时重新计数，清单刷新时延续编号，只允许刷新后仍开放的动作。
	for invalid in [
			later.merged({"id":4}, true), later.merged({"id":3}, true),
			later.merged({"id":0}, true), later.merged({"id":"9"}, true),
			later.merged({"id":4.5}, true), later.merged({"id":9007199254740992}, true),
			later.merged({"room":"elsewhere"}, true), later.merged({"action":"run"}, true),
			later.merged({"action":"a"}, true), later.merged({"action":null}, true),
			{"type":"notice", "room":"r", "id":9, "action":"other"},
	]:
		seen.clear()
		conn.start(channel)
		channel.incoming = hello + [notice, refresh, invalid]
		conn._process(0)
		if seen != [["run", 4.0, null, 0], "failed"]:
			push_error("通知校验错误 " + str(invalid) + " " + str(seen))
			return false
	var accepted := notice.merged({"type":"accepted"}, true)
	for invalid in [
			[accepted], [notice.merged({"id":3}, true)],
			[refresh, later.merged({"id":4}, true)],
			[later.merged({"id":4}, true)],
	]:
		seen.clear()
		conn.start(channel)
		channel.incoming = hello.duplicate(true)
		conn._process(0)
		conn.send_action("run", {})
		conn.send_action("run", {})
		channel.incoming = [accepted] + invalid
		conn._process(0)
		if seen != ["accepted", "failed"]:
			push_error("回执与通知的编号冲突未被拒绝 " + str(seen))
			return false
	conn.queue_free()
	return true


func _initialize() -> void:
	_run.call_deferred()


func _fail(reason: String) -> void:
	push_error(reason)
	link.close()
	quit(1)


# 按房间实际执行次序核对，不假定两条请求间恰好推进几拍。
func _updated(event: Dictionary) -> void:
	position = [-position[1], position[0]]
	if event.stream != "position" or event.payload != position:
		_fail("坐标更新不符 " + str(event))
	if link.pending.is_empty():
		idle_updates += 1
	else:
		queued_updates += 1


func _answered(request: Dictionary, reply: Dictionary) -> void:
	results.append([request.action, request.payload, reply.type, reply.get("id")])
	if reply.type == "rejected":
		return
	var expected: Array
	match request.action:
		"set":
			expected = [2.0, 3.0]
		"convert", "place":
			expected = [0.0, -7.0]
		"move":
			expected = [position[0] + request.payload.x, position[1] + request.payload.y]
		"run":
			expected = [position[1], position[0]]
	if reply.payload != expected:
		_fail("操作结果不符 " + str(reply))
	if reply.type == "accepted" and request.action != "convert":
		position = expected


func _run() -> void:
	if not _check_json() or not _check_streams() or not _check_notices():
		quit(1)
		return
	var args := OS.get_cmdline_user_args()
	var child := OS.execute_with_pipe(args[0], ["stdio", args[1], "lab", "25"], false)
	if child.is_empty():
		_fail("无法启动房间")
		return
	var pipe := Pipe.new()
	pipe.io = child.stdio
	root.add_child(link)
	var formats := {}
	var forms := {}
	link.room_received.connect(func(room, actions, streams):
		if room == "lab" and streams == [{"id": "position", "output": "vec2i/v1"}]:
			for action in actions:
				formats[action.id] = action.input
				if action.input == "point/v1":
					forms[action.id] = {}
					for field in action.meta.fields:
						if field.type == "integer":
							forms[action.id][field.id] = int(field.default)
	)
	link.answered.connect(_answered)
	link.updated.connect(_updated)
	link.failed.connect(_fail)
	link.start(pipe)
	await link.room_received
	if formats != {"set":"vec2i/v1", "run":"command/v1", "convert":"point/v1", "place":"point/v1", "move":"point/v1"}:
		_fail("房间缺少输入格式或事件流")
		return
	if forms != {"convert":{"x":0, "y":0}, "place":{"x":0, "y":0}, "move":{"x":0, "y":0}}:
		_fail("相同格式的动作需要各自的参数")
		return
	var point := [2, 3]
	link.send_action("set", point)
	point[0] = 99
	await link.answered
	await link.updated
	# 等到下一份真实更新已抵达管道，再排入请求，保证先读到的更新不会消耗请求。
	link.set_process(false)
	while pipe.bytes.find(10) < 0 and pipe.io.get_length() == 0:
		await process_frame
	link.send_action("run", "/swap", true)
	link.send_action("run", "unknown")
	link.send_action("run", "/swap")
	forms.convert.y = -7
	link.send_action("convert", forms.convert)
	forms.convert.x = 80
	# 相同参数先只转换，再写入。两次交换读取的状态由实际动作决定。
	link.send_action("run", "/swap", true)
	forms.place.y = -7
	link.send_action("place", forms.place)
	forms.place.y = 80
	link.send_action("run", "/swap")
	# 平移使用同一组字段。预览和被拒请求不能改变下一次提交读取的位置。
	forms.move.x = 3
	forms.move.y = -4
	link.send_action("move", forms.move, true)
	link.send_action("move", {"x":1, "y":1000001})
	link.send_action("move", forms.move)
	forms.move.x = 0
	forms.move.y = 0
	link.send_action("move", forms.move, true)
	while not link.pending.is_empty():
		await process_frame
	link.close()
	if idle_updates == 0 or queued_updates == 0:
		_fail("未覆盖空闲和排队时的推送")
		return
	# 保留发送端的整数快照。Godot 将 JSON 数字读成浮点数。
	if results != [
			["set", [2, 3], "accepted", 1.0],
			["run", "/swap", "preview", null],
			["run", "unknown", "rejected", null],
			["run", "/swap", "accepted", 2.0],
			["convert", {"x": 0, "y": -7}, "accepted", 3.0],
			["run", "/swap", "preview", null],
			["place", {"x": 0, "y": -7}, "accepted", 4.0],
			["run", "/swap", "accepted", 5.0],
			["move", {"x": 3, "y": -4}, "preview", null],
			["move", {"x": 1, "y": 1000001}, "rejected", null],
			["move", {"x": 3, "y": -4}, "accepted", 6.0],
			["move", {"x": 0, "y": 0}, "preview", null],
	]:
		_fail("动作与回复不符 " + str(results))
		return
	print("GWU_ROOM_LINK_OK idle=", idle_updates, " queued=", queued_updates)
	quit(0)
