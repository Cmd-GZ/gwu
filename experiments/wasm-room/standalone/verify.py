"""只使用指定的宿主、房间清单和已编译的示例组件。"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def exercise(host, room, extended, *options):
    # 使用同一条长拍会话。关闭输入后等待全部回执，管道读写有统一的超时。
    cases = [
        ("submit", "set", [2, 3], [2, 3], 1),
        ("preview", "run", "/swap", [3, 2], None),
        ("submit", "run", "/unknown", None, None),
        ("submit", "command", "/swap", None, None),
        ("submit", "set", [1000001, 0], None, None),
        ("submit", "run", "/swap", [3, 2], 2),
    ]
    if extended:
        cases.extend([
            ("preview", "run", "/negate", [-3, -2], None),
            ("submit", "run", "/negate", [-3, -2], 3),
            ("submit", "run", "/swap", [-2, -3], 4),
        ])
    else:
        cases.extend([
            ("submit", "run", "/negate", None, None),
            ("submit", "run", "/swap", [2, 3], 3),
        ])
    requests = [{"type": "join", "room": "lab"}]
    requests.extend({"type": kind, "action": action, "payload": value}
                    for kind, action, value, _, _ in cases)
    output = subprocess.run(
        [host, *options, "stdio", room, "lab", "60000"],
        input="".join(json.dumps(r) + "\n" for r in requests),
        stdout=subprocess.PIPE, encoding="utf-8", check=True, timeout=15,
    ).stdout
    joined, *replies = map(json.loads, output.splitlines())
    assert joined["type"] == "joined" and joined["room"] == "lab", joined
    actions = {a["id"]: a for a in joined["actions"]}
    assert set(actions) == {"set", "run"}
    commands = ["/swap", "/negate"] if extended else ["/swap"]
    assert actions["run"]["meta"]["commands"] == commands
    assert actions["run"]["preview"]
    assert len(replies) == len(cases), replies
    for reply, (_, action, _, expected, number) in zip(replies, cases):
        if expected is None:
            assert reply["type"] == "rejected" and reply["reason"], reply
        else:
            assert reply["type"] == ("accepted" if number else "preview"), reply
            assert reply["action"] == action and reply["payload"] == expected, reply
        assert reply.get("id") == number, reply


def verify(host, sample, room):
    def cli(*args, reject=None):
        result = subprocess.run([host, *args, room], capture_output=True, encoding="utf-8", timeout=15)
        if reject:
            assert result.returncode > 0 and reject in result.stderr, result
        else:
            result.check_returncode()
        return result.stdout

    shutil.copyfile(sample / "core.json", room / "core.json")
    catalog = room / "catalog.json"
    shutil.copyfile(sample / catalog.name, catalog)
    data = json.loads(catalog.read_text())
    files = {m["id"]: m["source"] for m in data["modules"]}
    # 反向旋转只用于测试把任务错接到动作。精简发行包可以省略它。
    wrong = "back" if "back" in files and (sample / files["back"]["file"]).is_file() else "turn"
    for name in {"store", "turn", "command", wrong}:
        path = Path(files[name]["file"])
        if path.is_absolute() or ".." in path.parts:
            raise ValueError(path)
        (room / path).parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(sample / path, room / path)
    cli("check")
    exercise(host, room, False)

    guest = room / "command.wasm"
    subprocess.run([os.getenv("WASM_CLANG", "clang"), "--target=wasm32", "-std=c11", "-Oz",
                    "-nostdlib", "-fno-builtin", "-Wl,--no-entry,--export-memory",
                    Path(__file__).with_name("command.c"), "-o", guest], check=True)
    built = guest.read_bytes()
    files["command"].clear()
    files["command"]["file"] = guest.name
    catalog.write_text(json.dumps(data))
    cli("check")
    exercise(host, room, True)
    lock = room / "room.lock.json"
    lock.write_text(cli("lock"))

    files["command"]["file"] = files[wrong]["file"]
    catalog.write_text(json.dumps(data))
    cli("check", reject="command")
    catalog.unlink()
    (room / "core.json").unlink()
    exercise(host, room, True, "--locked", lock)
    shutil.copyfile(room / files[wrong]["file"], guest)
    cli("--locked", lock, "check", reject=guest.name)
    return built


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("host", type=Path, help="已编译的 gwu-wasm-room 路径")
    parser.add_argument("sample", type=Path, help="含 core.json、catalog.json 和示例 Wasm 的目录")
    parser.add_argument("--output", type=Path, help="把通过验证的组件另存为新文件")
    args = parser.parse_args()
    if not __debug__:
        parser.error("请启用 Python 断言，去掉 -O 或 PYTHONOPTIMIZE")
    with tempfile.TemporaryDirectory() as tmp:
        module = verify(args.host.resolve(), args.sample, Path(tmp))
    if args.output:
        with args.output.open("xb") as target:
            target.write(module)
    print("原版与替换版、预览与拒绝、编号与状态、错绑、锁定恢复与摘要校验均通过")
