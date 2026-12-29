# Graphwar Universe (GWU)

Graphwar Universe (GWU) 是一个以数学函数弹道对战游戏 [Graphwar](https://github.com/catabriga/graphwar) 为起点的模块化数学游戏框架，提供统一客户端与可组合的房间服务架构。

该项目面向两类核心场景：

- **兼容既有版本**：通过本地兼容层接入 Graphwar I 与 Graphwar II 房间，在客户端侧统一交互与绘制，同时保留各代原有的网络协议、数值求值语义与同步机制。
- **扩展原创玩法**：将表达式解析器、求值器、函数包、地图生成与对局规则解耦为独立模块。房间作者可以新增数学函数、替换求值模型（例如复平面上的位移场、速度场与加速度场等 GWX 玩法）或组合不同玩法规则；只要客户端现有的输入与绘制能力能够承载，玩家切换房间即可游玩，无需重新发布客户端。

## 当前状态

项目处于原型阶段。[乘方实验](crates/roomserver/examples/powers/main.rs) 已能在本地验证解析分组、求值与模块接口匹配。[RoomServer 入口](crates/roomserver/src/main.rs) 仍只输出版本号，房间运行时、网络层及图形客户端尚未实现。

## 本地运行

需要支持 Rust 2024 Edition 的工具链。在仓库根目录运行第一个实验。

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

运行 `cargo test --workspace` 可检查[验收样例](crates/roomserver/examples/powers/tests.rs)。运行 `cargo run -p gwu-roomserver` 可查看 RoomServer 版本号。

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
