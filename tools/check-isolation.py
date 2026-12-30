"""在临时目录独立构建公共层。可选地再加入通用 Wasm 装配与示例客体。"""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


ROOT = Path(__file__).resolve().parents[1]
PUBLIC = ("framework", "protocol", "roomserver")
WASM = ("wasm-host", "wasm-room")


def check_dependencies(metadata, packages):
    # 同一批包即使互相引用也可能整组编译通过。按清单检查，覆盖别名、可选项和目标平台条件。
    local = {p["name"]: p for p in metadata["packages"] if p["source"] is None}
    if set(local) != {"gwu-" + name for name in packages}:
        raise SystemExit(f"依赖范围发生变化，当前本地包为 {sorted(local)}")
    allowed = {
        "gwu-framework": set(),
        "gwu-protocol": set(),
        "gwu-roomserver": {"gwu-framework", "gwu-protocol"},
        "gwu-wasm-host": set(),
        "gwu-wasm-room": {"gwu-" + name for name in (*PUBLIC, "wasm-host")},
    }
    for name, package in local.items():
        for dep in package["dependencies"]:
            target = dep["name"]
            if dep["source"] is not None and not target.startswith("gwu-"):
                continue
            # 字节流对照在测试中将 Wasm 与原生组件组合。宿主自身不依赖调度器。
            if (name, dep["kind"], target) == ("gwu-wasm-host", "dev", "gwu-framework"):
                continue
            if target not in allowed[name]:
                kind = dep["kind"] or "normal"
                raise SystemExit(f"依赖方向错误 {name} -> {target} ({kind})")
    print(f"独立构建 {sorted(local)}", flush=True)


def copy_packages(tree, parent, packages):
    for name in packages:
        path = Path(parent, name)
        shutil.copytree(ROOT / path, tree / path, ignore=shutil.ignore_patterns("target"))


def verify(folder, env, packages, *, release=False):
    def cargo(*args):
        return ["cargo", *args, "--locked"]

    metadata = subprocess.check_output(
        cargo("metadata", "--format-version=1"), cwd=folder, env=env
    )
    check_dependencies(json.loads(metadata), packages)
    test = ["test", "--all-targets"]
    if release:
        test.append("--release")
    for args in (["tree", "--edges", "normal,build,dev"], test):
        subprocess.run(cargo(*args, "--workspace"), cwd=folder, env=env, check=True)


def pins(lock):
    import tomllib

    with lock.open("rb") as source:
        packages = tomllib.load(source)["package"]
    return {
        (p["name"], p["version"], p["source"], p.get("checksum"))
        for p in packages if "source" in p
    }


def with_wasm(tree, env):
    # 只增加两个目录，不带实验工作区清单、不生成替代包。两个包应可独立解析。
    copy_packages(tree, "experiments", WASM)
    room = tree / "experiments/wasm-room"
    original = ROOT / "experiments/Cargo.lock"
    lock = room / "Cargo.lock"
    shutil.copy2(original, lock)
    # Cargo 需要从临时副本剔除其他实验，拒绝随之出现任何新版本、来源或校验值。
    subprocess.run(
        ["cargo", "metadata", "--format-version=1"],
        cwd=room, env=env, stdout=subprocess.DEVNULL, check=True,
    )
    if extra := pins(lock) - pins(original):
        raise SystemExit(f"独立构建意外改变了锁定依赖 {extra}")
    subprocess.run(["./build-guests.sh"], cwd=room, env=env, check=True)
    verify(room, env, PUBLIC + WASM, release=True)
    # 组件作者只有独立 C 文件、可执行宿主与示例包。替换前后复用同一宿主。
    subprocess.run(
        [sys.executable, "standalone/verify.py", tree / "target/release/gwu-wasm-room", room,
         "--output", room / "standalone.wasm"],
        cwd=room, env={**env, "WASM_CLANG": env.get("WASM_CLANG", "wasm32-wasi-clang")},
        check=True, timeout=90,
    )


def with_godot(tree, env):
    godot = env.get("GODOT") or shutil.which("godot4") or shutil.which("godot")
    if not godot:
        raise SystemExit("找不到 Godot，请设置 GODOT")
    room = tree / "experiments/wasm-room"
    # 三个动作的参数相同，分别作转换、覆盖和相对平移。原有定时任务继续运行。
    core = room / "core.json"
    config = json.loads(core.read_text(encoding="utf-8"))
    place = json.loads((room / "tests/point.json").read_text(encoding="utf-8"))
    convert = {**place, "id": "convert", "steps": place["steps"][:1]}
    shift = json.loads((room / "tests/shift.json").read_text(encoding="utf-8"))
    config["actions"].extend([convert, place, shift])
    core.write_text(json.dumps(config), encoding="utf-8")
    project = tree / "link"
    project.mkdir()
    (project / "project.godot").write_text("config_version=5\n", encoding="utf-8")
    (project / "tests").mkdir()
    for name in ("local_link.gd", "response_json.gd", "tests/room_link.gd",
                 "tests/shared_link.gd", "tests/rounds.gd"):
        shutil.copy2(ROOT / "client/godot" / name, project / name)
    # 测试项目的日志、导入缓存和用户配置全部随隔离目录移除。
    godot_env = {**env, "HOME": str(tree)}
    for key in ("DATA", "CONFIG", "CACHE"):
        godot_env[f"XDG_{key}_HOME"] = str(tree / key.lower())

    def check(script, binary, marker, *args):
        result = subprocess.run(
            [godot, "--headless", "--path", project, "--script", "res://" + script,
             "--", tree / "target/release" / binary, *args],
            env=godot_env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=30,
        )
        output = result.stdout.decode("utf-8", errors="replace")
        print(output, end="")
        if result.returncode or "ERROR:" in output or marker not in output:
            raise SystemExit(f"独立客户端连接未通过 {script}")

    check("tests/room_link.gd", "gwu-wasm-room", "GWU_ROOM_LINK_OK", room)
    # 双连接验证的收包、授权和投递均由 Core 选定，宿主只分配两个测试身份。
    shutil.copyfile(room / "tests/pair.json", core)
    subprocess.run(
        ["cargo", "build", "--locked", "--release", "--example", "pair"],
        cwd=room, env=env, check=True,
    )

    def pair(command, policy, owner, *, source=room, locked=False):
        marker = f"GWU_SHARED_LINK_OK {command} {policy} {owner}"
        lock = [source / "room.lock.json"] if locked else []
        check("tests/shared_link.gd", "examples/pair", marker, policy, owner, source, *lock)

    pair("/swap", "notify", "first")
    # 固定同一份宿主、Core 和客户端，第二次只替换目录里的命令实现。
    catalog = room / "catalog.json"
    data = json.loads(catalog.read_text(encoding="utf-8"))
    command = next(entry for entry in data["modules"] if entry["id"] == "command")
    command["source"] = {"file": "standalone.wasm"}
    catalog.write_text(json.dumps(data), encoding="utf-8")
    pair("/negate", "notify", "first")
    # 只改房主，其他人仍须收到通知。
    config = json.loads(core.read_text(encoding="utf-8"))
    owner = next(field for field in config["state"]["fields"] if field["id"] == "owner")
    owner["initial"] = "second"
    core.write_text(json.dumps(config), encoding="utf-8")
    pair("/negate", "notify", "second")
    # 转让要求通知目标入队，去掉投递组件时同时撤下该动作。
    config["actions"] = [a for a in config["actions"] if a["id"] != "handoff"]
    del config["routing"]["send"]
    core.write_text(json.dumps(config), encoding="utf-8")
    offline = tree / "offline"
    subprocess.run(
        [tree / "target/release/gwu-wasm-room", "export", room, offline], env=env, check=True,
    )
    pair("/negate", "private", "second", source=offline, locked=True)
    # 独立作者只编译一份 C 文件。新策略没有房主概念，任何人都能用掉唯一一次提交。
    author = tree / "author"
    author.mkdir()
    shutil.copyfile(room / "standalone/one_change.c", author / "one_change.c")
    subprocess.run(
        [env.get("WASM_CLANG", "wasm32-wasi-clang"), "--target=wasm32", "-std=c11",
         "-Oz", "-nostdlib", "-fno-builtin", "-Wl,--no-entry,--export-memory",
         "one_change.c", "-o", "one_change.wasm"], cwd=author, env=env, check=True,
    )
    shutil.copyfile(author / "one_change.wasm", room / "one_change.wasm")
    data["modules"].append({"id": "single", "source": {"file": "one_change.wasm"}})
    catalog.write_text(json.dumps(data), encoding="utf-8")
    config["state"]["fields"].remove(owner)
    config["routing"]["authorize"] = {"module": "single", "field": None}
    core.write_text(json.dumps(config), encoding="utf-8")
    pair("/negate", "single", "none")

    # 保留同一份宿主和连接代码，改用参数房间。检查清单更新前已经发出的旧输入。
    shutil.copyfile(room / "tests/parameters.json", core)
    pair("motion/v1", "bounds", "first")

    # 整套两局验收从导出的锁和实际使用的九个客体启动，不再读取源清单。
    shutil.copyfile(room / "tests/match/core.json", core)
    shutil.copyfile(room / "tests/match/catalog.json", catalog)
    rounds = tree / "offline-rounds"
    subprocess.run(
        [tree / "target/release/gwu-wasm-room", "export", room, rounds], env=env, check=True,
    )
    pair("round/v1", "rounds", "first", source=rounds, locked=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wasm", action="store_true", help="追加 C 和 Haskell 模块的独立房间测试")
    parser.add_argument("--godot", action="store_true", help="追加 Wasm 房间并用独立的 Godot 连接收发")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="gwu-isolation-") as folder:
        tree = Path(folder)
        for name in ("Cargo.toml", "Cargo.lock"):
            shutil.copy2(ROOT / name, tree / name)
        copy_packages(tree, "crates", PUBLIC)

        # 保留真实清单和锁，不重写依赖关系。单独编译，防止误用原目录的构建产物。
        env = dict(os.environ, CARGO_TARGET_DIR=str(tree / "target"))
        verify(tree, env, PUBLIC)
        if args.wasm or args.godot:
            with_wasm(tree, env)
        if args.godot:
            with_godot(tree, env)


if __name__ == "__main__":
    main()
