extends SceneTree

# 独立项目中没有绘图脚本和 GDExtension。仅测试使用阻塞管道，外层进程有超时。
const Link := preload("res://local_link.gd")


class Pipe:
	var io: FileAccess

	func request(text: String) -> bool:
		io.store_line(text)
		io.flush()
		return io.get_error() == OK

	func poll() -> String:
		return io.get_line()

	func close() -> void:
		io.close()


func _initialize() -> void:
	_run.call_deferred()


func _run() -> void:
	var args := OS.get_cmdline_user_args()
	var child := OS.execute_with_pipe(args[0], ["stdio", args[1], "lab"])
	if child.is_empty():
		push_error("无法启动房间")
		quit(1)
		return
	var pipe := Pipe.new()
	pipe.io = child.stdio
	var link := Link.new()
	root.add_child(link)
	var formats := {}
	var fields := {}
	var results := []
	link.actions_received.connect(func(room, actions):
		if room == "lab":
			for action in actions:
				formats[action.input] = action.id
				if action.input == "point/v1":
					for field in action.meta.fields:
						if field.type == "integer":
							fields[field.id] = int(field.default)
	)
	link.answered.connect(func(request, reply):
		results.append([request.payload, reply.type, reply.get("id"), reply.get("payload")])
	)
	link.failed.connect(func(reason): push_error(reason))
	link.start(pipe)
	link._process(0)
	if not formats.has_all(["vec2i/v1", "command/v1", "point/v1"]) or fields != {"x": 0, "y": 0}:
		push_error("房间缺少输入格式")
		link.close()
		quit(1)
		return
	var point := [2, 3]
	link.send_action(formats["vec2i/v1"], point)
	point[0] = 99
	link.send_action(formats["command/v1"], "/swap", true)
	link.send_action(formats["command/v1"], "unknown")
	link.send_action(formats["command/v1"], "/swap")
	fields.y = -7
	link.send_action(formats["point/v1"], fields)
	fields.y = 80
	link.send_action(formats["command/v1"], "/swap")
	link._process(0)
	link.close()
	# 保留发送端的整数快照。Godot 将 JSON 数字读成浮点数。
	if results != [
			[[2, 3], "accepted", 1.0, [2.0, 3.0]],
			["/swap", "preview", null, [3.0, 2.0]],
			["unknown", "rejected", null, null],
			["/swap", "accepted", 2.0, [3.0, 2.0]],
			[{"x": 0, "y": -7}, "accepted", 3.0, [0.0, -7.0]],
			["/swap", "accepted", 4.0, [-7.0, 0.0]],
	]:
		push_error("动作与回复不符 " + str(results))
		quit(1)
		return
	print("GWU_ROOM_LINK_OK")
	quit(0)
