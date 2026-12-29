# Wasm 房间实验：脱离表达式模块的跨语言装配

[开发路线](../../docs/roadmap.md) · [通信约定](../../docs/specs/protocol.md) · [模块接口](../../docs/specs/module-api.md) · [ADR 0006](../../docs/decisions/0006-wasm-modules.md)

本实验使用三个独立编译的 Wasm 模块（guest）复现 [向量房间测试](../../crates/roomserver/tests/vectors.rs) 的全部验收项：客户端提交一次初始向量后，房间按逻辑时钟自行旋转坐标；也可发送 `/swap` 命令，由 Haskell 模块依据当前坐标生成交换后的向量，再交由既有 C 模块写入房间状态。命令解析、坐标合法范围与旋转方向全部位于 Wasm 模块内部，宿主仅负责声明装配与时钟驱动，全程不加载任何表达式模块。

## 本地构建与运行

在仓库根目录执行，依赖 Rust 2024 Edition、Bash、`wasm32-wasi-clang` 与 `wasm32-wasi-ghc`（后两者用于编译示例 Wasm 模块；测试直接加载编译产物，缺失文件将导致测试失败）：

```sh
cd experiments/wasm-room
./build-guests.sh
cargo test --release --locked
cargo build --release --locked
room=../target/release/gwu-wasm-room
"$room" check .
"$room" stdio . lab 1000
```

最后一条命令以 `lab` 为房间名、以 `1000 ms` 为拍长启动交互会话。逐行输入以下两条请求，输入第二行后保持标准输入管道打开：

```jsonl
{"type":"join","room":"lab"}
{"type":"submit","action":"set","payload":[2,3]}
```

收到 `accepted` 后，无需继续输入即可依次观察到 `[-3,2]`、`[-2,-3]`、`[3,-2]` 等房间主动推送（时钟自宿主启动即开始计时，首次更新的 `tick` 编号取决于实际提交时刻）。随后可继续测试命令预览与提交：

```jsonl
{"type":"preview","action":"run","payload":"/swap"}
{"type":"submit","action":"run","payload":"/swap"}
```

预览不会提交状态或消耗操作编号；若两次操作之间经过时钟推进，正式提交将读取旋转后的最新坐标。关闭标准输入即可退出会话（仅不含定时任务的房间才允许省略每拍毫秒数）。

## 声明装配与模块替换

- **[core.json](core.json)**：由玩法作者声明状态格式及初值、公开动作、步骤序列与定时任务。`set` 与 `run` 为公开动作，`store` 与 `command` 仅用于内部装配；单次动作的所有步骤共享候选状态。
- **[catalog.json](catalog.json)**：由部署方指定模块文件路径与默认槽位映射。例如 `motion` 默认绑定 `turn`（逆时针旋转）；将其 `module` 改为 `back` 并重新装配，即可切换为顺时针旋转，而显式指定 `module` 的绑定不受默认映射变更影响。
- **[清单装配器](src/manifest.rs)**：先解析实际选中的模块再读取对应文件；每个 Wasm 模块在装配阶段自报接口描述，再由公共层 [注册表](../../crates/framework/src/registry.rs) 校验入口角色、相邻数据格式、预览标志与事件流输出格式，状态格式与初值由状态适配器与目标模块共同核验。
- **[Bundle](src/lib.rs)**：持有已校验的配置与模块构造器；调用 `open` 为每个新房间分配独立的状态、提交编号、逻辑时钟与绑定实例。默认开放全部声明动作，嵌入方可在首条客户端消息抵达前通过 `Session::set_rules` 收窄开放范围；外部目录变更仅影响后续重新装配。

### 后台推进与按需公开事件流

若将 `core.json` 中的 `tasks` 改为 `[{"source":{"default":"motion"}}]`，旋转任务仍会按时钟修改内部坐标，但客户端在加入清单中不会看到 `position` 流，也不会收到定时更新事件；此时提交 `/swap` 依然读取旋转后的坐标（启动 `stdio` 时仍须指定拍长）。

声明定时任务时，`stream` 与 `output` 必须成对提供或同时省略，仅填写一项会在装配阶段报错。Wasm 组件可声明自身输出格式供不同 `Core` 选择是否公开；省略输出格式的定时组件仅允许作为内部任务运行。[装配测试](tests/bundles.rs) 验证同一份 C 模块二进制在公开与内部两类房间中均可正常运行。

### 给已有模块增加独立状态

在默认示例中，所有有状态模块共享同一对坐标。若需在同一房间内维护两对独立坐标，可将 `core.json` 中的 `state` 替换为以下字段列表，而无需重新编译已有模块：

```json
{"fields":[
  {"id":"a","format":"vec2i/v1","initial":[2,3]},
  {"id":"b","format":"vec2i/v1","initial":[4,5]}
]}
```

启用 `fields` 后，每个需要访问状态的步骤与定时任务都必须显式选定一个字段：例如为 `set` 的 `store` 步骤和 `position` 的 `motion` 引用添加 `"field":"a"`，再将 `run` 的 `steps` 改为：

```json
[{"module":"command","field":"a"},{"module":"store","field":"b"}]
```

此时 `/swap` 读取字段 `a` 并把交换后的向量写入字段 `b`（基于初值执行后，`a` 保持 `[2,3]`，`b` 更新为 `[3,2]`）。同一份 `store` 二进制仍只编译一次，各绑定分别核验所属字段初值，模块内部看到的依然是单个二维向量。字段名完全归属 `Core` 声明，客户端无法借请求切换目标字段。

[状态适配器](src/state.rs) 仅写回所选字段；当发生预览、后续步骤失败或组合后总状态体积超过 `8 KiB` 时，整次状态变更都会回滚（定时任务遵循相同规则）。[装配测试](tests/bundles.rs) 进一步验证了双坐标独立调度与锁定快照恢复，[ABI 异常测试](tests/abi.rs) 验证了跨字段整步回滚。需要注意，字段隔离限制的是模块直接读写的状态范围，同一次动作的相邻步骤之间仍可通过输出载荷传递数据。

### 无状态输入组件

将 [多字段动作配置](tests/point.json) 追加到 `core.json` 的 `actions` 列表，即可在不改宿主的前提下引入新的结构化输入形态：

```jsonl
{"type":"submit","action":"place","payload":{"x":2,"y":-7}}
```

[Point 模块](guests/Point.hs) 通过 `meta.fields` 声明两个整数字段及默认值，仅负责将输入对象转换为 `[2,-7]`，写入仍交由既有 `store` 完成（单独使用第一步也可独立装配房间）。客户端始终只提交单次请求，内部步骤不会自动暴露为公开动作。

| `Core` 状态声明形式 | 步骤或定时任务省略 `field` 时 | 显式声明 `"field": null` 时 |
|---|---|---|
| 省略 `state` | 无状态绑定 | 无状态绑定 |
| 单值 `format` + `initial` | 共享整份状态值 | 无状态绑定 |
| `fields` 字段列表 | 装配报错（必须指定目标字段或显式放弃状态） | 无状态绑定 |

无状态绑定从接口探测起就不会收到任何状态字节：模块描述须省略 `state`，执行响应不得包含 `next`（即便显式返回 `"next": null` 也会被拒绝）。[装配测试](tests/bundles.rs) 使用同一份 Point 二进制分别在三种状态声明的房间中验证了锁定恢复、预览与提交（默认示例不加载 Point）。

### 锁定快照与复现装配

在 `experiments/wasm-room` 目录下执行以下命令（生成的快照写入被 `.gitignore` 忽略的 `target/` 目录）：

```sh
"$room" lock . > target/room.lock.json
"$room" --locked target/room.lock.json check .
"$room" --locked target/room.lock.json stdio . lab 1000
```

锁定快照展开全部默认项，仅记录被选中模块的相对路径、SHA-256 摘要与完整 `Core` 声明。使用 `--locked` 加载时直接读取快照而不再读取当前 `core.json` 或 `catalog.json`，但引用的模块文件仍须存在且内容摘要完全匹配（缺失或被篡改时明确拒绝，恢复原文件即可重试）。快照仅固定房间初始化装配，不保存进行中的对局状态、历史消息、宿主节拍或运行期规则调整。

单次装配过程中，[文件读取器](../wasm-host/src/artifact.rs) 对同一规范路径仅读取一次磁盘，但仍对每个引用分别核验大小与摘要；不同文件之间不存在原子目录冻结，若部署方需保证整组更新同时生效，应先准备独立版本目录或提供完整锁定快照。

### 代码缓存与实例复用

```sh
cargo run --release --locked --example reuse
```

[复用基准程序](examples/reuse.rs) 报告 11 轮耗时中位数（每轮以全新引擎缓存启动，操作系统页面缓存可能已预热），分别测量首次装配、同代码重装、复用 `Bundle` 创建房间、仅调整规则权限与替换单个任务模块，随后在同一房间内测量向量输入、跨语言命令与时钟推进耗时（含 Wasm 实例创建与缓冲区交换，不含终端 I/O），并在结尾分两步触发代码回收。

- **按内容判等与内存隔离**：[Cache](../wasm-host/src/lib.rs) 按完整 Wasm 字节判等，支持跨目录复用相同代码（输出中的原始字节数仅统计模块文件大小，不代表引擎实际内存占用）。重新装配仍会读取磁盘、核对摘要并重验入口与初值，直接复用已有 `Bundle` 创建房间则不再触碰磁盘；两条路径均不共享可写线性内存，每次调用创建独立实例，持久变更仅通过返回值交由房间提交。
- **按引用计数手动回收**：每份不同的模块字节拥有独立引擎实例，嵌入方可在切换版本、装配失败或关闭房间后调用 `Cache::discard_unused()` 回收已无引用的缓存条目；只要仍有 `Guest`、`Bundle` 或运行中房间持有引用，对应代码便不会被释放。基准示例中两个版本共用写入与命令模块，先后释放两个版本并触发回收后，缓存条目依次从 `4` 降至 `3`、最终归 `0`（当前不自动淘汰，常驻进程须自行规划回收时机）。

在仓库根目录执行 `python3 tools/check-isolation.py --wasm` 可在不含表达式源码的隔离目录中重建并运行本实验测试；其中 [跨语言替换测试](tests/substitution.rs) 以独立 Rust 实现为参照，逐条比对加入、预览、提交、拒绝、规则刷新、时钟推进与重连行为（允许 Wasm 诊断额外附带模块位置前缀）。

## 实验调用约定（`room-json/v1`）

[Wasm 房间适配器](src/adapter.rs) 复用单缓冲区接口承载 `room-json/v1`。每个模块导出 `memory`、`malloc`、`_initialize`、`gwu_describe_v1` 及对应的执行入口；描述与执行函数签名均为 `(ptr, len, capacity, option) -> i32`，成功时向原缓冲区写回 UTF-8 JSON 并返回正字节数，负返回值绝对值表示 UTF-8 错误诊断长度，返回 `0` 或越界长度均视为异常。

| 导出入口 | 输入缓冲区内容 | 响应要求 |
|---|---|---|
| `gwu_describe_v1` | 所绑定初值的紧凑 JSON 或 0 字节（`option = 0`） | 返回包含 `abi`、`kind` 与可选 `state` 的接口声明：`step` 必须提供 `input`、`output` 并可声明 `preview`、`meta`；`task` 仅在对外发布事件流时必须提供 `output`。模块可直接拒绝非法初值。 |
| `gwu_apply_v1` | 当前候选状态 JSON 与动作载荷 JSON 紧密拼接 | 必须返回 `payload`，有状态组件可附带 `next` |
| `gwu_tick_v1` | 当前候选状态 JSON 与下一拍编号 JSON 紧密拼接 | 可选返回 `next` 与 `payload`；省略 `payload` 表示本拍静默不发事件 |

两个执行入口的 `option` 参数传递第一段（状态）的**字节长度**——无状态绑定传入 `0`，而当绑定状态恰为 JSON `null` 时传入 `4`。有状态组件省略 `next` 表示保留原状态，显式返回 `"next": null` 则将状态置为 JSON 空值；同理，绑定了公开事件流的定时任务省略 `payload` 表示不发事件，显式返回 `"payload": null` 则发出值为 `null` 的事件（未绑定公开流的内部任务载荷会被丢弃）。任意步骤被拒或返回非法结构时，房间丢弃该次全部候选修改。示例 [C 模块](guests/vector.c) 限定坐标分量位于 $[-10^6, 10^6]$，[Haskell 模块](guests/Swap.hs) 仅解释自身命令与对应向量状态。

**当前实验限额与边界**：单次 Wasm 调用缓冲区上限 `16 KiB`，整份房间状态上限 `8 KiB`，`stdio` 单行请求上限 `1 MiB`（数值解析与超限处理见 [通信约定](../../docs/specs/protocol.md)）；单个模块文件上限 `8 MiB`，`core.json` 与 `catalog.json` 各限 `256 KiB`，锁定快照上限 `1 MiB`。上述实现仅适用于本地可信目录——SHA-256 摘要仅核验内容一致性，无法认证发布者身份；面向第三方上传的权限隔离、远程拉取、磁盘预编译缓存与通用状态迁移均尚未实现，所有文件格式、JSON 结构与 ABI 均未冻结。
