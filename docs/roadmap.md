# GWU 开发路线

[项目首页](../README.md) · [设计总览与决策索引](design/00-overview.md) · [开发约定](../AGENTS.md)

## 当前目标

先把 Framework 与模块分开。最小验收沿用[架构备忘录](notes/gwu-architecture.md)的向量实验。删去所有具体 Core、客户端、表达式与数值实现后，剩余代码仍能让测试装配一间只收二维向量、没有新输入也会演化的房间。给这间房添加命令，只改装配和相应实现。

这项工作先于默认解析器和求值器的选型、玩法扩展及新客户端功能。原生数学、Wasm 和绘图保留为可选对照。完整对局需要独立验收，能提交和显示一条曲线只覆盖其中一段。

## 本轮审计与验收

从 `2049ac6` 的单房间入口继续追踪依赖，可以看到旧设计的限制。旧 `Core` 必须声明表达式模式，注册表将所有模块分进解析器、求值器和函数包，房间绑定提交文本，客户端协议要求返回轨迹。去掉固定地图后，这些限制仍然存在。

| 检查重点 | 当前实现与可复核证据 |
|---|---|
| 去掉实验目录能否编译 | 根 [Cargo.toml](../Cargo.toml) 只列公共三包。[隔离检查](../tools/check-isolation.py)在临时目录使用原清单与锁文件重建，同时检查包之间的依赖方向，包含可选、构建和测试依赖。Framework 与协议各自独立，RoomServer 同时使用两者。 |
| 模块能否跨用途复用 | [装配](../crates/framework/src/registry.rs)只解析模块标识、默认槽位、触发方式、输入输出格式与预览能力。[组合测试](../crates/framework/tests/composition.rs)验证替换默认项、拒绝不兼容的中间格式和后续失败回滚。 |
| 谁能改变状态 | [房间](../crates/framework/src/room.rs)持有唯一提交序列与时钟。模块返回候选状态。[生命周期测试](../crates/framework/tests/lifecycle.rs)覆盖实例回收、开房失败、预览、规则更新、静默推进和整步回滚。 |
| 没有玩家输入时会怎样 | [宿主](../crates/roomserver/src/driver.rs)有独立计时循环。[向量测试](../crates/roomserver/tests/vectors.rs)覆盖一次提交后保持连接且无新输入、关闭全部动作、断连后推进、重连及双房间隔离。 |
| 提取内置逻辑会影响谁 | 向量测试分别调用内置 `/swap` 和两段组合。客户端只看到 `run`，无法调用内部模块。[跨语言对照](../experiments/wasm-room/tests/substitution.rs)用相同请求复核原生与 Wasm 实现的回复、状态、时钟与编号。拒绝时允许客体诊断附带模块位置。 |
| 一个动作能否接收多个字段 | [位移实验](../crates/roomserver/tests/structured_input.rs)按动作元数据构造参数。处理器一次校验坐标轴与位移，从房间读取起点。预览与提交走相同路径。 |
| 分开的输入能否共用发包入口 | [收发实验](../crates/roomserver/tests/delivery.rs)在进程内模拟多连接，验证全房、队内和私有消息，拒绝伪造身份或调用内部组件。[独立连接测试](../client/godot/tests/room_link.gd)让 Godot 通过同一入口向真实 Wasm 房间提交向量、文本和多字段对象，不加载绘图适配器。 |
| 组件是否需要理解整份房间状态 | [装配实验](../experiments/wasm-room/tests/bundles.rs)把同一份二进制绑定到两个不同字段，也让不接触状态的输入组件在三种房间中复用。[异常测试](../experiments/wasm-room/tests/abi.rs)验证拒绝越权写入及跨字段整体回滚。 |
| 跨语言是否必须借用公式 | [Wasm 房间](../experiments/wasm-room/README.md)仅靠声明装配 C 写入、Haskell 命令和独立的定时任务。[标准输入输出测试](../experiments/wasm-room/tests/stdio.rs)通过真实进程复核无输入推进。[字节流测试](../experiments/wasm-host/tests/byte_route.rs)另验证非 JSON 的原始字节。 |
| 替换文件会影响旧房间吗 | [装配测试](../experiments/wasm-room/tests/bundles.rs)覆盖同名新旧房间、默认项升级、快照恢复、缺件与缓存命中后的复核。[引擎测试](../experiments/wasm-host/src/tests.rs)用弱引用检查只回收无绑定、无房间引用的代码。 |

独立复核运行 `python3 tools/check-isolation.py`。加 `--wasm` 可验证只带上述公共三包、Wasm 宿主和 Wasm 房间时的构建与运行。其余验证命令见[项目首页](../README.md)。根工作区的绿灯只覆盖公共层。未生成 Wasm 客体、没有图形环境或未连接真机时，应分别标明哪些验证没有执行。

## 暂时保留的对照

- [原生表达式库](../experiments/expressions/src/lib.rs)管理词表、解析和求值的绑定。`Pipelines` 只返回求值结果。房间准入、编号和时钟统一由公共层负责。
- [绘图装配](../experiments/local/src/local.rs)将普通实函数、复数位移场和速度场挂到同一间 `Local Room`。[终端](experiments/local-rooms.md)与 [Godot](experiments/graphical-client.md)只验证同步绘图，不消费主动事件流。
- [多配置数学测试](../experiments/local/tests/rounds.rs)保留旧双房间的不同起点、词表、模式与解析参照值。[历史轨迹对照](../experiments/wasm-expressions/tests/trajectory_parity.rs)仍可用固定地图检查浮点和碰撞行为。两者均不定义默认房间。
- [Wasm 词表实验](../experiments/wasm-expressions/README.md)继续保留清单、默认项、内容摘要与原生数值对照。它的表达式清单只覆盖该实验。通用 Core 清单格式和正式 ABI 仍待验证。

## 继续推进的顺序

1. 用不同用途的真实模块复核当前接口。先确认替换单一实现只影响局部。需要新能力时，用实际调用方证明应放在内部函数、可替换依赖、公开动作还是宿主任务。
2. 复核组件替换后的输入、状态和投递边界。原生实验已验证分开的控件能共用协议，Wasm 实验已验证每次绑定只读写指定状态字段。继续检查宿主如何处理错误、断连和资源上限。[ADR 0006](decisions/0006-wasm-modules.md)确定了交付方向，当前实验使用的具体调用约定仍可调整。
3. 再决定正式数学模块选型。需要对照完整语法、错误位置、数值语义和目标设备成本。继续开发客户端与完整对局前，先定义进入房间、规则生效、对局状态改变和退出的验收场景。

## 原型之后的验证议题

- 让不同格式的真实消费者验证[显式转接](decisions/0004-adapters.md)的必要性。用独有计分或其他局内行为检验[纯声明式 Core](decisions/0005-declarative-core.md)是否足够。两者仍是提案。
- 以可重复的测量决定依赖锁定、预编译缓存及复用粒度。独立发布的模块与进程内辅助函数可以采取不同方式。
- 多人会话、身份与权限、事件归属、远端直连、大厅发现、兼容层和回放分别验收。公开接收第三方可执行模块之前还需验证隔离与资源管理。
