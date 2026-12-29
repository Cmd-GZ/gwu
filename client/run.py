"""构建本机桥接库，再启动、测试或导出 Godot 客户端。"""

import argparse
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
PROJECT = HERE / "godot"
BRIDGE = HERE / "bridge"
TARGET = BRIDGE / "target"
BUILD = HERE / "build"
ANDROID = "aarch64-linux-android"
LIBS = {
    "linux": "libgwu_bridge.so",
    "win32": "gwu_bridge.dll",
    "darwin": "libgwu_bridge.dylib",
}


def android_env():
    env = os.environ.copy()
    key = "CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"
    if key not in env:
        ndk = env.get("ANDROID_NDK_ROOT") or env.get("ANDROID_NDK_HOME")
        if not ndk:
            sys.exit("请设置 ANDROID_NDK_ROOT，或直接指定 " + key)
        compilers = Path(ndk).glob("toolchains/llvm/prebuilt/*/bin/aarch64-linux-android24-clang*")
        linker = next((p for p in compilers if p.name.endswith(("-clang", "-clang.cmd"))), None)
        if not linker:
            sys.exit(f"在 {ndk} 中找不到 Android arm64 的 clang")
        env[key] = str(linker.absolute())
    return env


def build_bridge(release, android=False):
    args = ["cargo", "build", "--locked", "--target-dir", TARGET]
    output = TARGET
    lib = name = LIBS[sys.platform]
    if android:
        args.extend(["--target", ANDROID])
        output /= ANDROID
        lib, name = "libgwu_bridge.so", "libgwu_bridge.android.so"
    if release:
        args.append("--release")
    subprocess.run(args, cwd=BRIDGE, check=True, env=android_env() if android else None)
    source = output / ("release" if release else "debug") / lib
    dest = PROJECT / "native" / name
    # 原子替换，保留另一个正在运行的进程已映射的库。
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        shutil.copy2(source, Path(tmp) / name).replace(dest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--test", action="store_true", help="无窗口运行图形端集成测试")
    action.add_argument("--test-render", action="store_true", help="使用实际窗口检查边界与断点像素")
    action.add_argument("--build-only", action="store_true", help="只构建本机桥接库并导入资源")
    action.add_argument("--linux", action="store_true", help="导出 Linux x86-64 客户端")
    action.add_argument("--android", action="store_true", help="导出 Android arm64 调试 APK")
    parser.add_argument("--pack", type=Path, help="为本地房间的复数模式加载函数包")
    parser.add_argument("--release", action="store_true", help="本地运行时也优化桥接库")
    args = parser.parse_args()
    if args.pack and (args.test or args.test_render or args.build_only or args.linux or args.android):
        parser.error("--pack 仅用于本地交互启动")
    if args.pack and not args.pack.is_file():
        parser.error(f"找不到函数包 {args.pack}")
    if sys.platform not in LIBS:
        parser.error("此平台尚未配置本机桥接库")
    if args.linux and (sys.platform != "linux" or platform.machine() != "x86_64"):
        parser.error("当前 Linux 导出预设需要 Linux x86-64 主机")
    godot = os.getenv("GODOT") or shutil.which("godot4") or shutil.which("godot")
    if not godot:
        parser.error("找不到 Godot 4，请将 GODOT 设为可执行文件的路径")

    build_bridge(args.release or args.linux or args.android)
    if args.android:
        build_bridge(True, android=True)
    # 新检出时让引擎在启动阶段加载桥接库。Godot 4.7.2 在首次扫描途中
    # 动态载入它后可能在 --import 退出时中止。后续列表由编辑器自行维护。
    extensions = PROJECT / ".godot" / "extension_list.cfg"
    if not extensions.exists():
        extensions.parent.mkdir(exist_ok=True)
        extensions.write_text("res://native/gwu.gdextension\n", encoding="utf-8")
    engine = [godot, "--path", PROJECT]
    headless = engine + ["--headless"]
    subprocess.run(headless + ["--import"], check=True)
    if args.test or args.test_render:
        mode = engine + ["--audio-driver", "Dummy"] if args.test_render else headless
        name = "render" if args.test_render else "smoke"
        run = subprocess.run(
            mode + ["--script", f"res://tests/{name}.gd"],
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=45,
        )
        output = run.stdout.decode("utf-8", errors="replace")
        print(output, end="")
        if run.returncode or "ERROR:" in output or f"GWU_{name.upper()}_OK" not in output:
            sys.exit("图形客户端测试未通过")
    elif args.linux or args.android:
        BUILD.mkdir(exist_ok=True)
        if args.linux:
            (BUILD / "linux").mkdir(exist_ok=True)
            subprocess.run(headless + ["--export-release", "Linux"], check=True)
        else:
            subprocess.run(headless + ["--export-debug", "Android"], check=True)
    elif not args.build_only:
        if args.pack:
            engine.extend(["--", f"--pack={args.pack.resolve()}"])
        subprocess.run(engine, check=True)


if __name__ == "__main__":
    try:
        main()
    except (OSError, subprocess.SubprocessError) as exc:
        sys.exit(str(exc))
