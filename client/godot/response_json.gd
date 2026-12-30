extends RefCounted

# Godot 的 JSON 解析会覆盖重复键、替换 NUL，部分长小数会截断，极小数还可能归零。
# 这些限制只在客户端转换边界处理，房间仍使用原来的 JSON 协议。
const BASE := 1000000000

var _quoted := RegEx.create_from_string(r'"(?:[^"\\]++|\\.)*+"')
var _nul := RegEx.create_from_string(r'(?<!\\)(?:\\\\)*+\\u0000')
var _unusual := RegEx.create_from_string(r'[eE]-[0-9]{3}|[0-9]{18}')
var _gaps := RegEx.create_from_string(r'(?:true|false|null|[^0-9eE.+-])++')
var _small := RegEx.create_from_string(r'^(-?)([1-9])(?:\.([0-9]{1,16}))?[eE]-([0-9]{3})$')
var _powers := {}


# 仅在确有必要时按原文顺序取出数值，避免为大数组里的每个元素分配匹配对象。
class Numbers:
	var text: String
	var offset := 1
	var converted := {}


# 成功时返回完整对象。失败时只返回本地诊断，连接层负责关闭并清空待答队列。
func decode(text: String) -> Variant:
	# 区分实际的 NUL 转义与字符串里用于展示的字面文本 "\\u0000"。
	if r'\u0000' in text and _nul.search(text):
		return "房间响应含 Godot 无法保留的 NUL 字符"
	var result = JSON.parse_string(text)
	if not result is Dictionary:
		return "无法读取房间响应对象"
	# 键被覆盖时，可见字段总数必定小于源文里字符串之外的冒号数。
	var structural := _quoted.sub(text, "", true)
	var numbers: Numbers
	if _unusual.search(structural):
		numbers = Numbers.new()
		# 根对象去掉字符串后，首尾大括号和数字之间的分隔符均折叠为一个空格。
		numbers.text = _gaps.sub(structural, " ", true)
	var fields := _check(result, numbers)
	if fields >= 0 and fields != structural.count(":"):
		return "房间响应含重复字段"
	if fields < 0 or (numbers and numbers.offset != numbers.text.length()):
		return "房间响应含无法表示的数值"
	return result


func _check(container: Variant, numbers: Numbers) -> int:
	var fields: int = container.size() if container is Dictionary else 0
	for key in (container.keys() if container is Dictionary else container.size()):
		var value = container[key]
		if value is Dictionary or value is Array:
			var nested := _check(value, numbers)
			if nested < 0:
				return -1
			fields += nested
		elif value is float:
			if not is_finite(value):
				return -1
			if not numbers:
				continue
			var start := numbers.offset
			var end := numbers.text.find(" ", start)
			if end <= start:
				return -1
			numbers.offset = end + 1
			# 仅复核类似 5e-324 的极小数和小数点后至少 18 位的 0.xxx。
			if end - start < 6 or absf(value) >= 1.0 or (end - start < 20 and absf(value) >= 1e-289):
				continue
			var literal := numbers.text.substr(start, end - start)
			if numbers.converted.has(literal):
				container[key] = numbers.converted[literal]
				continue
			var precise := _fraction(literal, value)
			if not is_finite(precise):
				return -1
			container[key] = precise
			if numbers.converted.size() < 256:
				numbers.converted[literal] = precise
	return fields


func _fraction(literal: String, parsed: float) -> float:
	var small := _small.search(literal)
	var digits: String
	var places: int
	if small and small.get_string(4).to_int() >= 290:
		digits = small.get_string(2) + small.get_string(3)
		places = small.get_string(4).to_int() + digits.length() - 1
	elif literal.length() >= 20 and literal.lstrip("-").begins_with("0.") and "e" not in literal.to_lower():
		var fraction := literal.get_slice(".", 1).rstrip("0")
		digits = fraction.lstrip("0")
		if digits.is_empty():
			return parsed
		places = fraction.length()
	else:
		if parsed == 0.0 and literal.to_lower().get_slice("e", 0).lstrip("-0.") != "":
			return NAN
		return parsed
	# Rust 的最短表示至多 17 位有效数字。
	if digits.length() > 17 or places - digits.length() >= 324:
		return NAN
	var magnitude := _scaled_fraction(digits, places)
	if magnitude == 0.0:
		return NAN
	return -magnitude if literal.begins_with("-") else magnitude


# 以十进制分块计算 2^shift。同一数量级复用系数，最多算到 2^1075。
@warning_ignore("integer_division")
func _power(shift: int) -> PackedInt64Array:
	if _powers.has(shift):
		return _powers[shift]
	var chunks := PackedInt64Array([1])
	for start in range(0, shift, 29):
		var bits := mini(29, shift - start)
		var carry := 0
		for i in chunks.size():
			var block := (chunks[i] << bits) + carry
			chunks[i] = block % BASE
			carry = block / BASE
		if carry:
			chunks.append(carry)
	_powers[shift] = chunks
	return chunks


# 精确求出 floor(digits * 2^shift / 10^places)，多保留一位用于最后舍入。
@warning_ignore("integer_division")
func _scaled_fraction(digits: String, places: int) -> float:
	# 3.322 略大于 log2(10)。最小正数为 2^-1074，舍入只用再算一位。
	var shift := mini(1075, 53 + ceili(3.322 * (places - digits.length() + 1)))
	var numerator := digits.to_int()
	var low := numerator % BASE
	var high := numerator / BASE
	var carry := 0
	var decimal := ""
	for chunk in _power(shift):
		var block: int = low * chunk + carry
		carry = block / BASE + high * chunk
		if places >= 9:
			places -= 9
		else:
			decimal = ("%09d" % (block % BASE)) + decimal
	decimal = str(carry) + decimal
	var scaled := decimal.left(maxi(0, decimal.length() - places)).to_int()
	while scaled >= (1 << 54):
		scaled >>= 1
		shift -= 1
	# 这类数不可能正好落在中点。能约掉分母中所有 5 的数至多需 24 位二进制小数。
	return float((scaled + 1) >> 1) * pow(2.0, 1 - shift)
