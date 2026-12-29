extends Node

# 仅转发请求。每次发射只过一次桥，房间返回完整的分段点列。
signal received(request: Dictionary, reply: Dictionary)
signal failed(reason: String)
var native
var pending: Array[Dictionary] = []


func open(pack: String) -> void:
	if not ClassDB.class_exists("GwuLocal"):
		failed.emit("本地适配库未加载，请先运行 client/run.py")
		return
	native = ClassDB.instantiate("GwuLocal")
	var error: String = native.open(pack)
	if not error.is_empty():
		failed.emit(error)
		return
	send({"type": "rooms"})


func send(request: Dictionary) -> void:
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
		received.emit(pending.pop_front(), reply)
	set_process(false)


func _exit_tree() -> void:
	if native:
		native.close()
