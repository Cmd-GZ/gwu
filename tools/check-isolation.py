"""在临时目录独立构建公共层。可选地再加入通用 Wasm 装配与示例客体。"""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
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


def with_godot(tree, env):
    godot = env.get("GODOT") or shutil.which("godot4") or shutil.which("godot")
    if not godot:
        raise SystemExit("找不到 Godot，请设置 GODOT")
    room = tree / "experiments/wasm-room"
    # 两个动作接收完全相同的参数，仅第二个写入状态。房间原有定时任务继续运行。
    core = room / "core.json"
    config = json.loads(core.read_text(encoding="utf-8"))
    place = json.loads((room / "tests/point.json").read_text(encoding="utf-8"))
    convert = {**place, "id": "convert", "steps": place["steps"][:1]}
    config["actions"].extend([convert, place])
    core.write_text(json.dumps(config), encoding="utf-8")
    project = tree / "link"
    project.mkdir()
    (project / "project.godot").write_text("config_version=5\n", encoding="utf-8")
    for name in ("local_link.gd", "tests/room_link.gd"):
        shutil.copy2(ROOT / "client/godot" / name, project)
    binary = tree / "target/release/gwu-wasm-room"
    result = subprocess.run(
        [godot, "--headless", "--path", project, "--script", "res://room_link.gd",
         "--", binary, room],
        env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=30,
    )
    output = result.stdout.decode("utf-8", errors="replace")
    print(output, end="")
    if result.returncode or "ERROR:" in output or "GWU_ROOM_LINK_OK" not in output:
        raise SystemExit("独立客户端连接未通过")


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
