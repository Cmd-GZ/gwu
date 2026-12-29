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
    local = {
        item["name"] for item in json.loads(metadata)["packages"] if item["source"] is None
    }
    if local != {"gwu-" + name for name in packages}:
        raise SystemExit(f"依赖范围发生变化，当前本地包为 {sorted(local)}")
    print(f"独立构建 {sorted(local)}", flush=True)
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--wasm", action="store_true", help="追加 C 和 Haskell 模块的独立房间测试")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="gwu-isolation-") as folder:
        tree = Path(folder)
        for name in ("Cargo.toml", "Cargo.lock"):
            shutil.copy2(ROOT / name, tree / name)
        copy_packages(tree, "crates", PUBLIC)

        # 保留真实清单和锁，不重写依赖关系。单独编译，防止误用原目录的构建产物。
        env = dict(os.environ, CARGO_TARGET_DIR=str(tree / "target"))
        verify(tree, env, PUBLIC)
        if args.wasm:
            with_wasm(tree, env)


if __name__ == "__main__":
    main()
