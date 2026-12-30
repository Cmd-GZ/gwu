# 原生绘图对照：Godot 图形客户端

[项目首页](../../README.md) · [终端客户端对照](local-rooms.md) · [开发路线](../roadmap.md)

Godot 图形客户端通过 [独立桥接库](../../client/bridge/src/lib.rs) 在后台工作线程运行与终端版相同的 [本地房间会话](../../experiments/local/src/local.rs)，Godot 主线程仅负责输入采集与曲线渲染；房间端本身完全独立于 Godot。

## 本地运行与交互

运行环境需要 Python 3、Rust 1.94 及以上版本以及 Godot 4 标准版（桥接库面向 Godot 4.4 API）。在仓库根目录执行以下命令，[启动脚本](../../client/run.py) 会自动编译桥接库并导入 Godot 工程（若 `godot4` 与 `godot` 均不在 `PATH` 中，可通过环境变量 `GODOT` 指定引擎路径）：

```sh
python3 client/run.py
```

程序启动后自动加入唯一的 `Local Room`：输入框初始为空，画布无轨迹，也不会自动发射；当前不包含目标、障碍物或地图重置功能。可按以下步骤快速验证交互：

1. **普通实函数模式**：输入 `2x^2+3`，画布会以虚线实时预览；按回车键或点击「发射」后以实线播放。房间按 $y = f(t) - f(0)$ 执行起点校正，曲线从 $(0, 0)$ 延伸至 $(1, 2)$。
2. **模式切换与复数场**：通过顶部选择器切换模式时输入框会自动清空。分别在复数位移场与复数速度场输入 `i`：前者静止于原点，后者到达 $(0, 1)$，两者均推进至 $t = 1$。
3. **词表帮助与外部函数包**：点击工具栏的帮助按钮（书本图标）可查看当前模式的示例与可用记法。如需测试外部函数包，以 `python3 client/run.py --pack experiments/inputs/curve.json` 启动（`--pack` 仅适用于本地交互启动），在速度场提交 `bend(i)`，终点应为 $(-1, 3)$。

点击重播按钮（回转箭头图标）可重放最近收到的曲线而不会重新提交；拖拽画布可平移视图，滚轮或双指捏合可缩放，按住 `X` 或 `Y` 键配合滚轮可执行单轴缩放；视角复位按钮（四角图标）仅还原视口范围。

## 架构分层与测试验证

- **通用连接层（[local_link.gd](../../client/godot/local_link.gd)）**：提供统一的 `send_action(action, payload, preview)` 接口，允许同一连接发送不同结构的载荷；待回复队列在发送瞬间保留参数快照，避免后续编辑篡改在途请求；动作回复、房间清单与主动事件流分别经由 `answered`、`room_received` 与 `updated` 信号交付。
- **可选绘图适配器（[plot_link.gd](../../client/godot/plot_link.gd)）**：仅接管输入为 `gwu.formula/v1`、输出为 `gwu.curve/v1` 的动作。该适配器目前仅支持同步请求-应答，遇到带主动事件流的房间会明确拒绝；模式名、有效词表与取景参数均从 `meta` 读取，其中 `plot.bounds` 仅决定初始视野（当前本地房间无固定 `world` 边界）。
- **公式编辑与画布渲染**：[主界面脚本](../../client/godot/main.gd) 仅对声明允许预览的动作触发预览请求，预览与提交均发送公式原文，标题排版依据回复中可选的 `payload.powers` 区间生成；[画布脚本](../../client/godot/plane.gd) 严格按 `payload.events` 顺序播放轨迹，保留折返并在 `break` 处断开连线。

自动化构建与测试命令如下：

```sh
python3 client/run.py --build-only
python3 client/run.py --test
python3 client/run.py --test-render
```

- `--build-only`：仅编译本机桥接库并导入工程资源，随后可在 Godot 编辑器中直接打开 [project.godot](../../client/godot/project.godot)。
- **无窗口集成测试（[smoke.gd](../../client/godot/tests/smoke.gd)）**：加载正式场景与桥接库，验证空白启动、预览、错误恢复、模式切换、曲线重播与外部函数包加载（不覆盖像素级渲染或真机输入法）。
- **窗口渲染测试（[render.gd](../../client/godot/tests/render.gd)）**：读取帧缓冲区校验边界投影、虚线预览与断点渲染（边界与分段数据由测试用例注入）。在无桌面环境的 Linux 下可执行：`LIBGL_ALWAYS_SOFTWARE=1 xvfb-run -a -s '-screen 0 1920x1200x24' python3 client/run.py --test-render`。
- 运行 `python3 tools/check-isolation.py --godot` 需安装 [Wasm 房间工具链](../../experiments/wasm-room/README.md)。[管道连接测试](../../client/godot/tests/room_link.gd) 在无界面临时项目中用非阻塞管道连接 `stdio`，核对多字段输入、参数快照、预览、拒绝、提交以及空闲与排队期间的主动更新。另用构造消息覆盖无效编号、重复声明和同拍多条流。
- 同一命令还执行[双连接测试](../../client/godot/tests/shared_link.gd)。一个 Godot 进程通过两个本地 TCP 连接加入同一实例。[七种装配](../../experiments/wasm-room/README.md#由-core-选择收发与授权)覆盖命令实现、房主与通知范围、授权组件及可调参数的变化。最后一组[连续两局](match-acceptance.md)还核对入房快照、主动推进和重开后的结算。两项检查均不包含绘图控件或 GDExtension，正式绘图界面仍走异步本地桥接。
