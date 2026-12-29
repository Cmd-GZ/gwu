"""在不含实验和客户端的临时目录中编译、运行公共层的全部测试。"""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[1]
PUBLIC = ("framework", "protocol", "roomserver")


def main():
    with tempfile.TemporaryDirectory(prefix="gwu-isolation-") as folder:
        tree = Path(folder)
        for name in ("Cargo.toml", "Cargo.lock"):
            shutil.copy2(ROOT / name, tree / name)
        for package in PUBLIC:
            path = Path("crates", package)
            shutil.copytree(ROOT / path, tree / path, ignore=shutil.ignore_patterns("target"))

        # 保留真实清单和锁，不重写依赖关系。单独编译，防止误用原目录的构建产物。
        env = dict(os.environ, CARGO_TARGET_DIR=str(tree / "target"))
        metadata = subprocess.check_output(
            ["cargo", "metadata", "--format-version=1", "--locked"],
            cwd=tree,
            env=env,
        )
        local = {
            item["name"] for item in json.loads(metadata)["packages"] if item["source"] is None
        }
        if local != {"gwu-" + name for name in PUBLIC}:
            raise SystemExit(f"公共层依赖范围发生变化，当前本地包为 {sorted(local)}")
        for args in (["tree", "--edges", "normal,build,dev"], ["test", "--all-targets"]):
            subprocess.run(["cargo", *args, "--workspace", "--locked"], cwd=tree, env=env, check=True)


if __name__ == "__main__":
    main()
