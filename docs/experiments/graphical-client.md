# 原生绘图对照 · Godot

[项目首页](../../README.md) · [终端与消息样例](local-rooms.md) · [开发路线](../roadmap.md)

图形端通过[独立桥接库](../../client/bridge/src/lib.rs)在工作线程里运行与终端相同的[本地会话](../../experiments/local/src/local.rs)。Godot 在主线程采集输入和播放曲线。房间端可脱离 Godot 运行。

## 本地运行

需要 Python 3、Rust 1.94 或更新版本和 Godot 4 标准版。桥接库使用 Godot 4.4 API。在仓库根目录执行下列命令。[启动脚本](../../client/run.py)会构建桥接库并导入项目。若 `godot4` 和 `godot` 都不在 `PATH` 中，请用环境变量 `GODOT` 指定引擎路径。

```sh
python3 client/run.py
```

启动后自动加入唯一的 `Local Room`。输入框为空，画布上没有轨迹，也不会自动发射。当前没有目标、障碍或地图重置操作。

1. 在普通实函数模式输入 `2x^2+3`。虚线显示预览，按回车或点「发射」播放实线。房间按 $y=f(t)-f(0)$ 校正起点，曲线从 $(0,0)$ 到 $(1,2)$。
2. 从顶部切换模式，输入框会清空。分别在复数位移场和速度场输入 `i`。前者停在原点，后者到达 $(0,1)$，两者都能走到 $t=1$。
3. 点书本可查看本模式的示例和可用记法。要试外部函数包，用 `python3 client/run.py --pack experiments/inputs/curve.json` 启动，在速度场提交 `bend(i)`，终点应为 $(-1,3)$。`--pack` 只用于本地交互启动。

用回转箭头重播已收到的曲线，不重复提交。拖动画布平移，滚轮或双指缩放，按住 `X` 或 `Y` 滚动可单独缩放一轴。四角按钮只复位视角。

## 显示与验证

[连接脚本](../../client/godot/local_link.gd)提供 `send_action(action, payload, preview)`。同一连接可以传递不同形状的参数。待回复队列保留发送时的参数副本，后续编辑不会改写已经发送的请求。动作回复、房间清单与主动事件分别通过 `answered`、`room_received` 和 `updated` 交付。

[绘图适配器](../../client/godot/plot_link.gd)只接手输入为 `gwu.formula/v1`、输出为 `gwu.curve/v1` 的动作。它仍要求一问一答，遇到带事件流的房间会明确拒绝。模式名、词表和取景参数来自 `meta`。`plot.bounds` 只给出初始视野，当前房间没有固定的 `world` 边界。

[编辑公式](../../client/godot/main.gd)时，只有允许预览的动作才会触发请求。预览和提交都发送原文，公式标题按回复中可选的 `payload.powers` 排版。[画布](../../client/godot/plane.gd)依次播放 `payload.events`，保留折返，在 `break` 处断开。

```sh
python3 client/run.py --build-only
python3 client/run.py --test
python3 client/run.py --test-render
```

- `--build-only` 只构建本机桥接库并导入资源，之后可在编辑器打开 [project.godot](../../client/godot/project.godot)。
- [无窗口集成测试](../../client/godot/tests/smoke.gd)加载正式场景和桥接库，检查空白启动、预览、错误恢复、模式切换、重播和外部函数包。它不检查像素或真实设备的输入法。
- [窗口渲染测试](../../client/godot/tests/render.gd)读取帧缓冲区，检查边界投影、虚线预览和断点。边界和分段路径由测试提供。Linux 无桌面环境可用 `LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s '-screen 0 1920x1200x24' python3 client/run.py --test-render`。
- [独立连接测试](../../client/godot/tests/room_link.gd)通过 `python3 tools/check-isolation.py --godot` 运行，另需 [Wasm 房间工具链](../../experiments/wasm-room/README.md)。临时房间副本保留定时任务并加入[多字段动作](../../experiments/wasm-room/tests/point.json)。独立项目通过非阻塞管道接入真实的 `stdio` 进程。向量、命令文本和按 `meta.fields` 组装的对象走同一个 `send_action`。测试按实际消息顺序核对预览、拒绝、提交、空闲和排队时的更新及发送后继续编辑时的参数快照。清单刷新、多流同拍及无效事件另用模拟消息核验。这里不创建可见控件。绘图界面仍走异步本地桥接。
