# Graphwar Universe (GWU)

Graphwar Universe (GWU) 是一个以数学函数弹道对战游戏 [Graphwar](https://github.com/catabriga/graphwar) 为起点的模块化数学游戏框架，旨在让同一套房间服务与客户端体系承载不同的数学玩法。每个运行中的房间实例仅装载一个 `Core`：由 `Core` 声明所用模块、组合方式与玩家可执行动作，由 `Framework` 负责装配校验、运行时调度与状态隔离。

**当前阶段优先验证公共框架能否彻底脱离具体玩法独立运行。** 根工作区仅包含三个公共 crate；原生绘图、表达式求值与 Wasm 实验均置于独立的 `experiments/` 工作区，删去整个实验目录和客户端后，公共层依然可以完整编译与测试。当前实现仍属本地单连接原型，完整对局流程、联机大厅、既有版本兼容及第三方模块托管均尚未实现。

## 快速验证：公共层与向量房间

需要支持 Rust 2024 Edition 的工具链。在仓库根目录执行：

```sh
cargo test --workspace --locked
cargo test --locked -p gwu-roomserver --test vectors
```

- [向量房间测试](crates/roomserver/tests/vectors.rs)向房间提交一次 `[2,3]` 后保持连接且不再输入，由宿主定时推进，依次广播 `[-3,2]`、`[-2,-3]`、`[3,-2]`；即便关闭全部玩家动作，定时任务仍正常演化。旋转逻辑、向量格式及可选的 `/swap` 命令由测试装配或下文独立的 Wasm 模块提供。
- [多字段输入测试](crates/roomserver/tests/structured_input.rs)依据房间声明的坐标轴与位移两个字段组装单次操作请求。
- [消息收发测试](crates/roomserver/tests/delivery.rs)使用同一提交入口分别发送公告文本与地图坐标，通过模拟多连接验证队内投递与私有确认。

如需验证公共层可脱离实验目录独立构建，执行 `python3 tools/check-isolation.py`。[隔离检查脚本](tools/check-isolation.py)会将根 `Cargo.toml`、`Cargo.lock` 与三个公共 crate 复制到临时目录，审计包含测试在内的完整依赖树并重跑测试（依赖已缓存时可附加 `CARGO_NET_OFFLINE=true`）。

| 模块 | 职责说明 |
|---|---|
| [gwu-framework](crates/framework/src/lib.rs) | 依据带版本的数据格式校验模块绑定、按声明组合步骤，并为每个房间维护独立的状态、逻辑时钟与提交编号（仅依赖 Rust 标准库）。 |
| [gwu-protocol](crates/protocol/src/lib.rs) | 定义本地 JSON 通信信封的外层结构；各动作的具体输入、输出与元数据由对应格式自行约定。 |
| [gwu-roomserver](crates/roomserver/src/lib.rs) | 处理客户端加入、断连、规则刷新与消息转发；[宿主驱动循环](crates/roomserver/src/driver.rs)支持在无玩家输入时持续推进房间。 |

更多公共层行为可参考 [装配组合测试](crates/framework/tests/composition.rs)（默认清单补全、多步串联与失败回滚）与 [生命周期测试](crates/framework/tests/lifecycle.rs)（实例隔离、规则变更与任务清理）。参与开发前请先阅读 [开发约定](AGENTS.md) 与 [开发路线](docs/roadmap.md)。

## 可选实验

### 本地绘图对照

原生绘图实验仅默认开放一个 `Local Room`：输入框初始为空，不预置固定地图或示例函数包，可用于在普通实函数、复数位移场与复数速度场三种模式下检查单条轨迹。该实验复用同一套通用宿主，但当前仅支持同步请求-应答，示例函数包需通过参数显式加载。

```sh
cargo build --manifest-path experiments/Cargo.toml --locked -p gwu-local -p gwu-client
./experiments/target/debug/gwu-client < experiments/inputs/local.txt
```

输入脚本、解析参照值与原始 JSONL 报文见 [终端绘图对照说明](docs/experiments/local-rooms.md)。图形客户端对照另需 Python 3、Rust 1.94 及以上版本与 Godot 4 标准版（可通过环境变量 `GODOT` 指定引擎路径，或将 `godot4` / `godot` 加入 `PATH`）：

```sh
python3 client/run.py
python3 client/run.py --test
python3 client/run.py --test-render
```

无窗口集成测试与窗口渲染测试的覆盖边界见 [Godot 图形端说明](docs/experiments/graphical-client.md)。如需单独验证原生乘方结合性或复数轨迹算例，可执行：

```sh
cargo run --manifest-path experiments/Cargo.toml --locked -p gwu-local --example powers
cargo run --manifest-path experiments/Cargo.toml --locked -p gwu-complex-fields --example fields
```

### WebAssembly 模块边界

独立发布的可执行模块按 [ADR 0006](docs/decisions/0006-wasm-modules.md) 以 WebAssembly（Wasm）作为交付边界，当前仍处于接口试验阶段，正式 ABI 尚未冻结。[原始字节流测试](experiments/wasm-host/tests/byte_route.rs)验证 Rust 宿主与 Wasm 模块串联传递非 UTF-8 字节序列，运行此项对照无需安装 Haskell 或 C 交叉编译器：

```sh
cargo test --manifest-path experiments/Cargo.toml --locked -p gwu-wasm-host
```

- [Wasm 房间实验](experiments/wasm-room/README.md)仅凭两份 JSON 声明装配 C 编写的向量写入/定时旋转模块与 Haskell 编写的命令模块，全程不加载任何表达式模块。构建 Wasm 模块（guest）后可运行 `stdio` 模式，在保持连接时观察房间主动推送，并测试替换默认任务或通过锁定清单复现既有装配。
- 如需在隔离源码树中同时验证公共框架与跨语言 Wasm 房间装配，安装 Python 3.11+、`wasm32-wasi-ghc` 与 `wasm32-wasi-clang` 后执行 `python3 tools/check-isolation.py --wasm`。脚本先验证三个公共 crate，再仅引入 `wasm-host` 与 `wasm-room` 从源码编译 Wasm 模块，对照验证原生与跨语言实现在相同客户端消息序列下的行为一致性（并在临时副本中剔除无关实验的锁文件条目，核对剩余外部依赖与原锁一致后以 `--locked` 运行测试）。
- 若环境装有 Godot，可执行 `python3 tools/check-isolation.py --godot`。该模式在包含 `--wasm` 全部检查的基础上，单独提取 [连接脚本](client/godot/local_link.gd) 至不含绘图代码、美术资源与桥接库的临时 Godot 项目，直接连接刚构建的 Wasm 房间进程，验证向量、命令文本及按房间声明组装的多字段对象共用 `send_action` 发送，且在空闲与等待回复期间均能正常接收房间主动更新。
- [乘方实验](experiments/wasm-powers/README.md) 与 [实数词表实验](experiments/wasm-expressions/README.md) 分别验证 Haskell 解析器与 C 求值器的跨语言协作及动态词表筛选。完整运行实验工作区测试前，需先使用 `wasm32-wasi-ghc` 与 `wasm32-wasi-clang` 编译各实验的 Wasm 模块（缺少产物将导致对应测试失败）：

```sh
./experiments/wasm-room/build-guests.sh
./experiments/wasm-powers/build-guests.sh
./experiments/wasm-expressions/build-guests.sh
cargo test --manifest-path experiments/Cargo.toml --workspace --release --locked
```

## 文档索引

- **设计文档与架构决策**：[设计总览与 ADR 索引](docs/design/00-overview.md)说明 `Client`、`RoomServer`、`Framework`、`Core`、`Module` 与 `Ruleset` 的职责划分及已采纳决策。
- **行为约定（Specs）**：[Core 声明约定](docs/specs/core-manifest.md)、[模块接口约定](docs/specs/module-api.md) 与 [房间与客户端通信约定](docs/specs/protocol.md) 记录外部可观测语义；当前原型的实现范围见 [开发路线](docs/roadmap.md)。
- **设计备忘录与数学笔记**：[GWU 架构设计备忘录](docs/notes/gwu-architecture.md) 与 [GWX 复数轨迹数学笔记](docs/notes/gwx-complex-modes.md) 保留完整推导、备选方案与兼容性调研依据。
- **开发规范**：[AGENTS.md](AGENTS.md) 约定架构边界、内置转独立模块的判断标准及交付前验证要求。
