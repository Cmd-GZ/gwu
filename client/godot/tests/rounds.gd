extends RefCounted

# 仅用于验证两条连接。断言与阶段名称均留在测试中，普通 Link 不解释任何局内字段。
static func _state(number: int, phase: String, velocity := [0, 0], steps := 0) -> Dictionary:
	var x: float = velocity[0]
	var y: float = velocity[1]
	var score = (x * x + y * y) * 9.0 if steps == 3 else null
	return {"owner":"first", "round":float(number), "phase":phase, "online":2.0,
			"position":[x * steps, y * steps], "velocity":[x, y],
			"remaining":float(3 - steps) if phase == "Running" else 0.0, "score":score}


static func _manifest(limit: float, state: Dictionary) -> Array:
	return ["pair", ["configure", "start", "move"],
			["configure", {"format":"motion/v1", "value":{"max":limit, "axes":"xy"}}],
			["start", {"format":"round/v1", "value":state}],
			[{"id":"flight", "output":"round/v1"}]]


static func _waiting(log: Array) -> bool:
	# A 加入后可能已经推进一拍，B 的首次快照对应最近一次已提交的状态。
	var state := _state(0, "Waiting")
	for n in [0.0, 1.0]:
		state.online = n
		if log.front() == _manifest(9.0, state):
			return true
	return false


static func _both_joined(log: Array) -> bool:
	var last: Array = log.back()
	return last[0] == "update" and last[1] == "flight" and last[3] == _state(0, "Waiting")


static func run(tree: SceneTree, first, second, a: Array, b: Array) -> Dictionary:
	if not _waiting(a) or not _waiting(b):
		return {}
	while not _both_joined(a) or not _both_joined(b):
		await tree.process_frame
	if a.back() != b.back():
		return {}
	var tick := int(a.back()[2])
	a.clear()
	b.clear()
	var bounds := {"max":3.0, "axes":"xy"}
	var changed := _manifest(3.0, _state(0, "Waiting"))
	second.send_action("configure", {"max":3})
	while not second.pending.is_empty():
		await tree.process_frame
	first.send_action("configure", {"max":3}, true)
	first.send_action("configure", {"max":3})
	while not a.has(changed) or not b.has(changed):
		await tree.process_frame
	if a != [["preview", "configure", null, bounds], ["accepted", "configure", 1.0, bounds], changed]:
		return {}
	if b != [["rejected", "configure", null, null], ["notice", "configure", 1.0, bounds], changed]:
		return {}

	var result: Dictionary
	for number in [1, 2]:
		a.clear()
		b.clear()
		var id := float(number * 2)
		first.send_action("start", {"round":number - 1})
		first.send_action("start", {"round":number})
		while not first.pending.is_empty() or b.is_empty():
			await tree.process_frame
		var ready := _state(number, "Ready")
		if a != [["accepted", "start", id, ready], ["rejected", "start", null, null]]:
			return {}
		if b != [["notice", "start", id, ready]]:
			return {}
		a.clear()
		b.clear()
		var v := [3, 0] if number == 1 else [-2, 1]
		second.send_action("move", {"round":number - 1, "x":1, "y":0})
		second.send_action("move", {"round":number, "x":4, "y":0})
		second.send_action("move", {"round":number, "x":v[0], "y":v[1]})
		# 此后不再发输入。两端各收三次更新，首拍取决于真实时钟，三拍必须连续。
		while a.size() < 4 or b.size() < 6:
			await tree.process_frame
		var running := _state(number, "Running", v)
		var denied := ["rejected", "move", null, null]
		if a[0] != ["notice", "move", id + 1, running]:
			return {}
		if b.slice(0, 3) != [denied, denied, ["accepted", "move", id + 1, running]]:
			return {}
		if a.slice(1) != b.slice(3) or a.size() != 4 or a[1][2] <= tick:
			return {}
		tick = int(a[1][2]) - 1
		for i in range(1, 4):
			tick += 1
			result = _state(number, "Settled" if i == 3 else "Running", v, i)
			if a[i] != ["update", "flight", float(tick), result]:
				return {}
	return {"bounds":bounds, "flight":result}
