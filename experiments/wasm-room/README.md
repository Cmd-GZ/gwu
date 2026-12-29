# 不加载表达式模块的 Wasm 房间

[开发路线](../../docs/roadmap.md) · [通信约定](../../docs/specs/protocol.md) · [模块接口](../../docs/specs/module-api.md) · [ADR 0006](../../docs/decisions/0006-wasm-modules.md)

这个实验用三个独立编译的模块重复[向量房间](../../crates/roomserver/tests/vectors.rs)的验收。操作者只提交一次向量，房间随后自行旋转。还可以发出 `/swap`，让 Haskell 模块根据当前坐标生成交换后的向量，再交给已有 C 模块写入房间状态。命令的实现、坐标范围和旋转方向都在客体中。宿主只负责装配和驱动。

## 在本机运行

从仓库根目录执行。需要 Rust 2024、Bash、`wasm32-wasi-clang` 和 `wasm32-wasi-ghc`。后两者用于生成示例模块。测试用到实际文件，缺少文件会报错。

```sh
cd experiments/wasm-room
./build-guests.sh
cargo test --release --locked
cargo build --release --locked
room=../target/release/gwu-wasm-room
"$room" check .
"$room" stdio . lab 1000
```

最后一条命令以 `lab` 为房间名，每 1000 毫秒推进一拍。逐行输入下面两条消息，第二行之后保持管道打开。

```jsonl
{"type":"join","room":"lab"}
{"type":"submit","action":"set","payload":[2,3]}
```

在 `accepted` 之后可以依次看到 `[-3,2]`、`[-2,-3]`、`[3,-2]` 等主动更新。时钟从宿主启动时开始推进，首次更新的编号取决于输入时刻。接着可预览和提交命令。

```jsonl
{"type":"preview","action":"run","payload":"/swap"}
{"type":"submit","action":"run","payload":"/swap"}
```

预览不会提交状态或消耗编号。若两次操作之间有时钟推进，正式提交会读到新坐标。关闭标准输入即可结束。只有不含定时任务的房间才可以省略每拍毫秒数。

## 装配与替换

- [core.json](core.json) 由作者选择状态格式及初值、公开动作、处理步骤和定时任务。`set`、`run` 是两个对外动作，`store`、`command` 仅用于内部装配。一次动作的所有步骤共享候选状态。
- [catalog.json](catalog.json) 由部署方指定模块文件和默认选择。`motion` 默认绑定 `turn`。把该项的 `module` 改成 `back`，重新装配后就会顺时针旋转。显式指定 `module` 的绑定不受默认选择影响。
- [装配器](src/manifest.rs)先确定实际使用的模块，只读取选中的文件。每个模块在装配时返回自己的接口描述。[注册表](../../crates/framework/src/registry.rs)检查入口、相邻格式、预览能力和流的输出格式。状态格式与初值由适配器和模块共同核验。
- [Bundle](src/lib.rs) 保留已校验的配置及模块构造器，`open` 为新房间创建独立状态、编号、时钟和绑定实例。默认开放全部声明的动作。嵌入方可在第一条客户端消息到达前调用 `Session::set_rules` 收窄权限。目录变化只影响重新装配的结果。

### 在后台推进，按需公开结果

将 `core.json` 中的 `tasks` 改为 `[{"source":{"default":"motion"}}]`，旋转任务仍会按时改变坐标。玩家不会在入房清单中看到 `position`，也不会收到旋转事件。此时 `/swap` 仍能读到旋转后的值。运行 `stdio` 仍须指定时钟间隔。

`stream` 和 `output` 需要同时提供或同时省略。只写一项会在装配时失败。组件可以声明自己的输出格式，让不同 Core 选择是否发布。省略输出格式的定时组件只允许内部使用。[装配对照](tests/bundles.rs)验证同一份 C 客体在两种房间中都能运行。

### 给已有模块增加独立状态

原例中每个模块都能访问同一对坐标。若要保存两对坐标，可以将 `core.json` 的 `state` 改为下面的对象，保持原来的模块二进制不变。

```json
{"fields":[
  {"id":"a","format":"vec2i/v1","initial":[2,3]},
  {"id":"b","format":"vec2i/v1","initial":[4,5]}
]}
```

采用 `fields` 后，需要状态的步骤和定时任务都要选定一个字段。给 `set` 的 `store` 步骤和 `position` 的 `motion` 默认引用各加一个 `"field":"a"`，再把 `run` 的 `steps` 换成下面的列表。

```json
[{"module":"command","field":"a"},{"module":"store","field":"b"}]
```

此时 `/swap` 读取 a，将交换结果写到 b。若仍用初值，操作后 a 为 `[2,3]`，b 为 `[3,2]`。同一个 `store` 只需编译一次。每个绑定分别核验初值，模块看到的状态仍是一个向量。字段名属于 Core，玩家不能通过请求切换字段。

[状态适配器](src/state.rs)只替换所选字段。预览、后续步骤失败或组合后总状态超过 8 KiB 时，整次变化都会丢弃。时钟任务沿用同一规则。[实际客体对照](tests/bundles.rs)还分别调度两份坐标并恢复锁文件。[异常客体测试](tests/abi.rs)验证了跨字段回滚。这里限制了模块直接接收的状态，步骤之间仍可通过载荷传递信息。

### 只处理输入的组件

把[多字段动作](tests/point.json)追加到 `core.json` 的 `actions`，即可在原房间里使用另一种输入。

```jsonl
{"type":"submit","action":"place","payload":{"x":2,"y":-7}}
```

[Point](guests/Point.hs) 用 `meta.fields` 声明两个整数及其默认值。它只把对象转换成 `[2,-7]`。写入仍由 `store` 负责。单独使用第一步也能开房。客户端始终只发一个请求，内部步骤不会自动变成公开动作。

| Core 的状态声明 | 步骤或定时任务省略 `field` 时 | 显式指定 `"field":null` 时 |
|---|---|---|
| 省略 `state` | 无状态 | 无状态 |
| `format` 与 `initial` | 共享整个值 | 无状态 |
| `fields` 列表 | 拒绝装配，需要选定字段或明确放弃状态 | 无状态 |

无状态绑定从接口探测开始就收不到状态字节。模块描述省略 `state`，响应不能含 `next`，连 `"next":null` 也会被拒绝。[装配测试](tests/bundles.rs)用同一份 Point 文件分别在三种房间中恢复锁定配置、预览和提交。默认示例不加载 Point。

### 锁定一次选择

仍在 `experiments/wasm-room` 内运行以下命令。生成的快照位于忽略的构建目录中。

```sh
"$room" lock . > target/room.lock.json
"$room" --locked target/room.lock.json check .
"$room" --locked target/room.lock.json stdio . lab 1000
```

快照展开默认项，仅记录被选中的模块、相对路径、SHA-256 和完整 Core 声明。锁定加载直接使用这份快照，不读取当前的 `core.json` 或 `catalog.json`。文件仍须存在，缺失或内容有变化时明确拒绝。恢复原文件即可重试。它保留的是开房所需的初始配置，没有保存进行中的房间状态、已发消息、宿主节拍或外部权限调整。

同一次装配中，[文件读取器](../wasm-host/src/artifact.rs)对同一规范路径只读取一次，每个引用仍单独检查大小和摘要。不同文件不会同时冻结。部署方若要保证一整套更新同时生效，应先准备独立目录或指定完整的锁文件。

### 两层复用

```sh
cargo run --release --locked --example reuse
```

[测量程序](examples/reuse.rs)报告 11 轮中位数。每轮以新的引擎缓存启动，磁盘文件可能已被操作系统缓存。首次装配、同代码重新装配、已绑定对象再次开房、仅改权限、更换一个任务模块分别计时。随后在同一房间测一次向量输入、一次跨语言命令和一次时钟推进，最后分两次回收代码。调用计时含 Wasm 实例创建和数据交换，不含终端收发。

[Cache](../wasm-host/src/lib.rs) 按完整 Wasm 字节判等，跨目录复用相同代码。表中原始字节数只统计用于判等的文件内容，不代表引擎实际占用的内存。重复装配仍读取文件、检查摘要、核验入口和初值。直接使用同一份 `Bundle` 开房则不再接触磁盘。两种路径都不共享可写线性内存。每次调用创建新的实例，持久变化只能通过返回值交给房间。

每份不同的代码拥有独立引擎。嵌入方可在切换版本、装配失败或关闭房间后调用 `Cache::discard_unused()`。只要仍有 `Guest`、`Bundle` 或房间持有代码，就不会回收该条目。示例中两个版本共用写入和命令模块，先后释放两个版本再分别回收，缓存条目从 4 降到 3，最后降到 0。当前不自动淘汰，长期保留缓存的程序需自行选择回收时机。

从仓库根目录运行 `python3 tools/check-isolation.py --wasm` 可在不带表达式源码的目录里重建并运行本包测试。[替换测试](tests/substitution.rs)以独立的 Rust 实现为对照，逐次比较入房、预览、提交、拒绝、权限刷新、时钟推进和重新加入。客体诊断可以多一个模块位置前缀。

## 目前试用的调用约定

[适配器](src/adapter.rs) 在已有单缓冲区接口上使用 `room-json/v1`。同一模块导出 `memory`、`malloc`、`_initialize`、`gwu_describe_v1` 和相应的执行入口。描述与执行函数均为 `(ptr, len, capacity, option) -> i32`。成功时在原缓冲区写入 UTF-8 JSON 并返回正字节数，负数的绝对值表示 UTF-8 诊断长度。零和越界长度均视为错误。

| 入口 | 输入 | 输出 |
|---|---|---|
| `gwu_describe_v1` | 所绑定初值的紧凑 JSON 或零字节，`option = 0` | 以 `abi`、`kind` 和可选的 `state` 声明接口。`step` 必须提供 `input` 和 `output`，可声明 `preview` 与 `meta`。`task` 仅在需要公开事件时必须有 `output`。组件可直接拒绝不合法的初值。 |
| `gwu_apply_v1` | 当前候选状态与动作载荷各序列化一次，紧密相接 | 必须有 `payload`，可附带 `next` |
| `gwu_tick_v1` | 当前候选状态与下一拍编号各序列化一次，紧密相接 | 可选 `next` 和 `payload`。省略 `payload` 时不发事件。 |

两个执行入口的 `option` 是第一段的**字节长度**。无状态时为 0，绑定的值恰为 JSON `null` 时为 4。有状态组件省略 `next` 会保留原值，显式返回 `"next":null` 则把状态设成 JSON 空值。相同的区别也适用于任务是否发送值为 `null` 的事件。任一步拒绝或返回错误结构，房间丢弃该次候选变化。示例 [C 模块](guests/vector.c) 限定向量由两个介于负一百万和正一百万之间的整数组成。[Haskell 模块](guests/Swap.hs) 仅解释自己的命令和这份状态。

当前试验将单次客体交换限制为 16 KiB，整份房间状态最多 8 KiB。`stdio` 的请求行最多 1 MiB，数值与超限处理见[本地协议](../../docs/specs/protocol.md)。单个文件上限 8 MiB，作者声明和目录各限 256 KiB，锁定清单限 1 MiB。仅用于本地可信目录。摘要用于识别版本，无法认证发布者。尚无面向第三方上传的权限隔离、远程下载、磁盘预编译或通用状态迁移。此处的文件格式、JSON 编码和 ABI 均未冻结。
