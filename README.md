# Graphwar Universe（GWU）

GWU 从 [Graphwar](https://github.com/catabriga/graphwar) 出发，探索同一套房间服务如何承载不同的数学游戏。一个房间运行一个 Core。Core 选择模块、组合方式和玩家能执行的动作，Framework 负责装配、调度和状态隔离。

**现在优先验证框架能否脱离任何具体玩法。** 根工作区只含三个包。原生绘图、表达式解析和 Wasm 对照在独立工作区，删去整个实验目录和客户端仍可编译公共层。当前实现是本地单连接原型。完整对局、联机大厅、旧版兼容和第三方模块托管尚未实现。

## 从一次向量输入开始

需要支持 Rust 2024 的工具链。在仓库根目录执行以下命令。

```sh
cargo test --workspace --locked
cargo test --locked -p gwu-roomserver --test vectors
```

[向量测试](crates/roomserver/tests/vectors.rs)给房间发送一次 `[2,3]`，随后保持连接，不再输入。宿主定期推进，依次发出 `[-3,2]`、`[-2,-3]`、`[3,-2]`。关闭全部玩家动作后，定时任务仍然运行。旋转、向量格式及可选的 `/swap` 命令由测试装配或下方的独立 Wasm 模块提供。

[多字段测试](crates/roomserver/tests/structured_input.rs)从房间声明中读取坐标轴与位移两个字段，组装成一次操作。[收发测试](crates/roomserver/tests/delivery.rs)让公告文本和地图坐标分别通过同一入口发包，使用模拟连接检验队内投递和私有确认。

要复核代码能否独立构建，运行 `python3 tools/check-isolation.py`。[脚本](tools/check-isolation.py)会把根清单、锁文件和三个公共包拷到临时目录，列出含测试在内的依赖树并重跑测试。依赖已缓存时可设 `CARGO_NET_OFFLINE=true`。

| 从哪里读 | 该层负责什么 |
|---|---|
| [gwu-framework](crates/framework/src/lib.rs) | 用版本化格式校验绑定，按声明组合步骤，为每个房间持有一份状态、时钟和提交序列。只用标准库。 |
| [gwu-protocol](crates/protocol/src/lib.rs) | 定义本地 JSON 消息的外层结构。各动作自行约定输入、输出和元数据的含义。 |
| [gwu-roomserver](crates/roomserver/src/lib.rs) | 处理加入、断连、规则刷新与消息转发。[宿主循环](crates/roomserver/src/driver.rs)可在没有输入时推进房间。 |

打开 [装配测试](crates/framework/tests/composition.rs) 可查看默认清单、串联模块与失败回滚。[生命周期测试](crates/framework/tests/lifecycle.rs)覆盖实例隔离、规则变更和任务清理。开发前请先读 [AGENTS.md](AGENTS.md) 和 [当前路线](docs/roadmap.md)。

## 可选实验

### 本地绘图

原生绘图实验只提供一个 `Local Room`。输入框初始为空，可用普通实函数、复数位移场和速度场检查一条轨迹。它使用同一个通用宿主，只支持一问一答。示例函数包需显式加载。

```sh
cargo build --manifest-path experiments/Cargo.toml --locked -p gwu-local -p gwu-client
./experiments/target/debug/gwu-client < experiments/inputs/local.txt
```

[终端实验](docs/experiments/local-rooms.md)列出了输入脚本、预期轨迹和原始消息。现有图形对照另需 Python 3、Rust 1.94 或更新版本和 Godot 4 标准版。用 `GODOT` 指定引擎路径，或将 `godot4` 或 `godot` 加到 `PATH`。

```sh
python3 client/run.py
python3 client/run.py --test
python3 client/run.py --test-render
```

[图形端说明](docs/experiments/graphical-client.md)区分无窗口连接测试与窗口渲染测试。单独检查原生乘方分组和复数轨迹可运行下面两条命令。

```sh
cargo run --manifest-path experiments/Cargo.toml --locked -p gwu-local --example powers
cargo run --manifest-path experiments/Cargo.toml --locked -p gwu-complex-fields --example fields
```

### Wasm 边界

独立发布的可执行模块按 [ADR 0006](docs/decisions/0006-wasm-modules.md)走 Wasm。当前在验证接口，尚未冻结正式 ABI。[字节流测试](experiments/wasm-host/tests/byte_route.rs)把 Rust 和 Wasm 串联起来传递非 UTF-8 字节。只跑这项对照无需安装 Haskell 或 C 交叉编译器。

```sh
cargo test --manifest-path experiments/Cargo.toml --locked -p gwu-wasm-host
```

[Wasm 房间](experiments/wasm-room/README.md)可以从两份 JSON 声明装入 C 语言的向量写入与定时任务、Haskell 的命令模块。无需加载表达式模块。按说明生成客体后可以运行 `stdio`，在保持连接时观察主动更新，再更改默认任务或用锁文件复现原来的选择。

如果只想验证框架与模块能否分开，安装 Python 3.11 或更新版本及 `wasm32-wasi-ghc` 和 `wasm32-wasi-clang` 后运行 `python3 tools/check-isolation.py --wasm`。脚本先测公共三包，再只加 `wasm-host` 和 `wasm-room`，从源码构建客体，测试原生和跨语言实现能否接收同一组客户端消息。这一步在临时副本中让 Cargo 移除无关实验的锁定条目，核对剩下的外部依赖和原锁一致后再用 `--locked` 测试。

有 Godot 时可改用 `python3 tools/check-isolation.py --godot`。它包含 `--wasm` 的全部检查，随后单独提取[连接脚本](client/godot/local_link.gd)，在没有绘图代码、资源和桥接库的临时项目里连接刚刚构建的 Wasm 房间。向量、命令文本和按房间声明组装的多字段对象都通过 `send_action` 发送。空闲和等待操作回复时都能收到房间主动更新。

[乘方](experiments/wasm-powers/README.md)与[实数词表](experiments/wasm-expressions/README.md)另行验证 Haskell 解析和 C 求值。完整实验测试需先准备 `wasm32-wasi-ghc` 和 `wasm32-wasi-clang`。缺失 Wasm 产物时相关测试会失败。

```sh
./experiments/wasm-room/build-guests.sh
./experiments/wasm-powers/build-guests.sh
./experiments/wasm-expressions/build-guests.sh
cargo test --manifest-path experiments/Cargo.toml --workspace --release --locked
```

## 设计与约定

- [设计总览及架构决策](docs/design/00-overview.md)解释客户端、房间、框架、Core 与模块的职责。
- [Core 声明](docs/specs/core-manifest.md)、[模块接口](docs/specs/module-api.md)和[通信约定](docs/specs/protocol.md)记录可观察行为。当前原型的覆盖范围见[开发路线](docs/roadmap.md)。
- [架构备忘录](docs/notes/gwu-architecture.md)与[复数轨迹笔记](docs/notes/gwx-complex-modes.md)保留讨论中的推导和备选方案。
