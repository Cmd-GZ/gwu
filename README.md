# Graphwar Universe (GWU)

Graphwar Universe (GWU) 是一个以数学函数弹道对战游戏 [Graphwar](https://github.com/catabriga/graphwar) 为起点的模块化数学游戏框架，提供统一客户端与可组合的房间服务架构。

该项目面向两类核心场景：

- **兼容既有版本**：通过本地兼容层接入 Graphwar I 与 Graphwar II 房间，在客户端侧统一交互与绘制，同时保留各代原有的网络协议、数值求值语义与同步机制。
- **扩展原创玩法**：将表达式解析器、求值器、函数包、地图生成与对局规则解耦为独立模块。房间作者可以新增数学函数、替换求值模型（例如复平面上的位移场、速度场与加速度场等 GWX 玩法）或组合不同玩法规则；只要客户端现有的输入与绘制能力能够承载，玩家切换房间即可游玩，无需重新发布客户端。

## 当前状态

[开发路线](docs/roadmap.md)的五个原型阶段已在本地跑通。现在可以在暗色图形客户端里输入公式、预览轨迹、发射和重播，也可以用[文本客户端](#本地双房间)检查完整点列。练习场提供圆形障碍与目标，A、B 两间实验房提供普通实函数、复数位移场和复数速度场。当前只支持单个本地玩家，尚未实现联机、完整对局或旧版本兼容。

当前在验证[跨语言模块的 Wasm 交付边界](docs/decisions/0006-wasm-modules.md)。[可换词表的实数实验](experiments/wasm-expressions/README.md)用 Rust 装配房间、Haskell 解析表达式、C 求值。只改函数包里的记法，同一个 `parser.wasm` 就能把 `2^3^2` 分组为 `2^(3^2)` 或 `(2^3)^2`，分别得到 512 和 64，还能识别自定义中缀运算和三元函数。图形端及 A、B、练习场仍使用原生模块，运行它们无需安装 Haskell 工具链。

![练习场中的青色虚线绕过四个圆形障碍，穿过右上方红色目标](docs/experiments/practice.png)

## 本地运行

需要支持 Rust 2024 Edition 的工具链。以下命令均在仓库根目录执行。首次构建实验时 Cargo 会按需下载依赖。

### 图形客户端

图形端另需 Python 3、Rust 1.94 或更新版本和 Godot 4 标准版。桥接库使用 Godot 4.4 API，实测引擎版本为 4.7.2。脚本使用环境变量 `GODOT` 指定的可执行文件，也会在 `PATH` 中查找 `godot4` 或 `godot`。

```sh
python3 client/run.py
```

打开练习场，直接按回车，观察预填的正弦曲线穿过红色目标后继续飞到右边界。再输入 `0.25x` 连发七次。前六发逐次挖穿中间的圆盘，第七发能直达右边界。点顶部房间名选择「重置地图」可恢复目标和地形。拖动画布平移，滚轮或双指缩放，四角图标仅复位视角。

练习场支持省略乘号和嵌套指数。试试 `(1+(2.718281828)^(-99(x-1.5)))^(-1)`，也可以点书本选择使用 `e` 的版本。切到 A 或 B 后以各自的房间词表为准。

运行 `python3 client/run.py --test` 检查图形端与本地房间的交互。运行 `python3 client/run.py --test-render` 在窗口中检查边界、曲线断点、命中和弹坑。详见[图形客户端与练习场](docs/experiments/graphical-client.md)，包括 Linux 和 Android 构建、输入方式、地图边界与命中规则。下列文本实验可以独立运行，无需 Godot。

### 本地双房间

先构建房间端和客户端，再用[示例输入](examples/local.txt)在一次会话里走完 A → B → A。

```sh
cargo build --workspace --locked
./target/debug/gwu-client < examples/local.txt
```

使用 PowerShell 时，第二条命令可以写成 `Get-Content -Raw examples/local.txt | ./target/debug/gwu-client.exe`。如果设置了其他 Cargo 输出目录，按实际位置运行。客户端默认启动同目录下的 `gwu-roomserver`。

| 房间 | 命令 | 预期结果 |
|---|---|---|
| A | `fire normal x^2` | 从 $(1,2)$ 沿抛物线到达 $(2,5)$ |
| B | `fire map i` | 始终停在原点，参数正常走到 $t=1$ |
| B | `fire velocity i` | 从原点向上到达 $(0,1)$ |
| B | `fire velocity twice(i)` | 从原点向上到达 $(0,2)$ |

直接运行 `./target/debug/gwu-client` 可交互输入。试试下面这些命令，查看房间提供的记法和说明。

```text
join B
hint velocity tw
help velocity twice
fire velocity twice(i)
join A
fire normal x^2
quit
```

终端默认每段摘录至多五个点。加 `--all-points` 可以看到每次发射的完整点列。要给 B 换一套函数，运行 `./target/debug/gwu-client -- --pack examples/curve.json`，加入 B 后输入 `fire velocity bend(i)`。函数由房间端在启动时读取，两个程序都可以直接复用。

详见[双房间实验记录](docs/experiments/local-rooms.md)，包括命令说明、自定义函数写法、验收方法和模块边界。

### 乘方分组

```sh
cargo run -p gwu-roomserver --example powers
```

默认输入是 `2^3^2`。同一行的语法树（用括号显示分组）和前缀序列各自求值，结果应当相同。

```text
右结合   (2^(3^2)) = 512   pow 2 pow 3 2 = 512
左结合   ((2^3)^2) = 64   pow pow 2 3 2 = 64
```

给左边的乘方加上括号，再看两行结果。也可以用 `--mismatch` 故意把前缀解析器接到只接受语法树的求值器上，观察程序在绑定时报告错误并以非零状态退出。

```sh
cargo run -p gwu-roomserver --example powers -- '(2^3)^2'
cargo run -p gwu-roomserver --example powers -- --mismatch
```

实验只接受非负整数、`^`、圆括号和空白，输入最长 256 字节。整数和中间结果使用 `u32`，溢出时报错，`0^0` 取 `1`。这些约定仅用于本实验。

读代码可以从 [`power` 中的 `match`](crates/roomserver/examples/powers/parser.rs) 开始。左结合只读取紧邻的操作数，右结合递归解析整个右侧。两种表示各自实现 `Build`，分别由 [AST 求值器](crates/roomserver/examples/powers/ast.rs) 递归求值、[前缀求值器](crates/roomserver/examples/powers/prefix.rs) 从右向左扫描求值。

### 复数轨迹

[`fields` 实验](crates/complex-fields/examples/fields.rs) 使用独立的 [`gwu-complex-fields` 模块](crates/complex-fields/src/lib.rs)。实验将表达式[解析为函数](crates/complex-fields/src/expression.rs)，再把同一个函数交给[两种求值器](crates/complex-fields/src/trajectory.rs)。默认从原点发射 `i`，也可以依次传入表达式、发射点横坐标和纵坐标。

```sh
cargo run --example fields
cargo run --example fields -- 'i*z' 1 0
```

| 输入与发射点 | 位移场（映射水平射线并校正起点） | 速度场（沿当前位置的速度积分） |
|---|---|---|
| `i`，原点 | 始终停在原点 | 沿虚轴向上，$t=1$ 时到达 $(0,1)$ |
| `i*z`，$(1,0)$ | 竖直向上，$t=1$ 时到达 $(1,1)$ | 沿单位圆逆时针运动，$t=1$ 时到达 $(\cos 1,\sin 1)$ |

这个实验支持十进制整数和小数、`i`、`z`、`+`、`-`、`*` 和圆括号，最长 256 字节。乘法需要显式写出，例如 `2*i`。两种模式都在 $0\le t\le 1$ 上按 $1/128$ 的间隔采样。即使弹头静止，参数仍会推进。终端摘录每隔 32 步的位置，另显示最后一个采样点和终止原因。

速度场使用四阶龙格–库塔法（RK4）。每步从同一起点试算一个整步和两个半步，取两个半步的结果 $q$。若两个候选终点相距超过 $10^{-8}\max(1,\mid q\mid)$，则舍弃本步并停止。任一模式遇到非有限值也会停止。若有轨迹提前结束，实验会保留此前通过检查的点并以非零状态退出。这个局部检查无法保证全程误差，也无法定位所有奇点。

### 房间规则切换

让两个房间共用一份 Core，然后只让甲房间换局。

```sh
cargo run -p gwu-roomserver -- rules
```

```text
首局   甲 [map, velocity]   乙 [map, velocity]
换局   甲 [map]   乙 [map, velocity]
甲 velocity i   拒绝，本局未开放模式「velocity」
甲 map i   #1   t=1   (0, 0)   ParameterLimit
乙 velocity i   #1   t=1   (0, 1)   ParameterLimit
```

本例使用 [RoomServer 装配代码](crates/roomserver/src/lib.rs)提供的默认复数解析器、两种复数求值器与 Core 声明。[框架](crates/framework/src/registry.rs)在开房时核对每条管线交换的 Rust 类型。选定的求值器一次接收整条表达式，逐点运算留在数学模块内。

[房间](crates/framework/src/room.rs)按本局允许的模式 ID 受理表达式，从自己的状态读取发射点。每个房间独立编号，拒绝请求不占用编号。切换 Ruleset 时先检查新规则，全部通过后再替换生效表。函数包中的一元复函数可以有多个名字，按函数 ID 禁用时会移除全部别名。按记法禁用时仍可用其他名字调用。可见记法和实际能调用的函数由[同一次筛选](crates/framework/src/vocabulary.rs)产生。

这套验证使用同一进程内的可信、无状态模块。默认清单与 Core 暂用 Rust 数据结构表示。模块发现、第三方上传隔离和正式跨语言接口仍待验证。

### 验证

跨语言实验共用[独立工作区](experiments/Cargo.toml)。构建[乘方样例](experiments/wasm-powers/README.md)和[可换词表的实数样例](experiments/wasm-expressions/README.md)后，在仓库根目录执行 `cargo test --manifest-path experiments/Cargo.toml --workspace --release --locked`。下方的根工作区命令仅覆盖原生实现。

运行 `cargo test --workspace --locked` 可检查[乘方分组](crates/roomserver/examples/powers/tests.rs)、[复数轨迹](crates/complex-fields/tests/trajectories.rs)、[函数调用](crates/complex-fields/tests/functions.rs)、[模块绑定](crates/framework/tests/bindings.rs)、[房间规则隔离](crates/roomserver/tests/rounds.rs)与[双房间会话](crates/roomserver/tests/local.rs)。用 `cargo test -p gwu-complex-fields --test trajectories -- --nocapture --test-threads=1` 查看各用例相对解析解的最大位置误差。运行 `cargo run -p gwu-roomserver` 可查看 RoomServer 版本号。

## 文档索引

| 分类 | 文档 | 说明 |
|---|---|---|
| 设计文档 | [设计总览](docs/design/00-overview.md) | 系统角色划分、架构总览与各章索引 |
| | [Framework 与房间生命周期](docs/design/01-framework.md) | 房间初始化、单次操作流转、资源回收与实例隔离 |
| | [Module 与模块组合](docs/design/02-module.md) | 模块职责边界、数据管线与组合方式 |
| | [Core 与玩法组合](docs/design/03-core.md) | Core 声明、多模式共存与本地兼容层 |
| | [Ruleset 与房间配置](docs/design/04-ruleset.md) | 决策层级、符号筛选、视口策略与界面权限 |
| | [表达式与轨迹模型](docs/design/05-expression.md) | 符号/词法分层、解析分组与 GWX 复数轨迹模型 |
| 行为约定 | [模块接口约定](docs/specs/module-api.md) | 模块绑定校验、错误处理与状态隔离语义 |
| | [Core 声明约定](docs/specs/core-manifest.md) | 缺省模块解析、启动前校验与锁定清单语义 |
| | [房间与客户端通信约定](docs/specs/protocol.md) | 房间-客户端信息交换边界与典型场景约束 |
| 架构决策 | [ADR 目录](docs/design/00-overview.md#架构决策索引) | 关键架构取舍、状态与复核条件（`docs/decisions/`） |
| 开发计划 | [开发路线](docs/roadmap.md) | 首个本地验证里程碑与后续实验顺序 |
| 设计备忘录 | [GWU 架构设计备忘录](docs/notes/gwu-architecture.md) | 完整架构推演、配置草案、兼容性调研依据与待定议题 |
| | [GWX 复数轨迹数学笔记](docs/notes/gwx-complex-modes.md) | 复数位移场、速度场与加速度场的数学推导及解析算例 |
