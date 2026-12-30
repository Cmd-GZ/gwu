# Wasm 房间实验：脱离表达式模块的跨语言装配

[开发路线](../../docs/roadmap.md) · [通信约定](../../docs/specs/protocol.md) · [模块接口](../../docs/specs/module-api.md) · [ADR 0006](../../docs/decisions/0006-wasm-modules.md)

默认 [core.json](core.json) 使用三个独立编译的 Wasm 模块（guest）复现 [向量房间测试](../../crates/roomserver/tests/vectors.rs) 的全部验收项：客户端提交一次初始向量后，房间按逻辑时钟自行旋转坐标；也可发送 `/swap` 命令，由 Haskell 模块依据当前坐标生成交换后的向量，再交由既有 C 模块写入房间状态。命令解析、坐标合法范围与旋转方向全部位于 Wasm 模块内部，宿主仅负责声明装配与时钟驱动，全程不加载任何表达式模块。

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

[独立 C 组件示例](standalone/README.md) 提供了只用宿主程序与发布目录替换命令处理器的步骤。宿主在接收请求前会检查模块路径、导出名、类型签名和自报接口。`cargo test` 包含[多人回环测试](tests/network.rs)，运行时需要 `127.0.0.1` 临时端口。

修改客体源码后须重新运行 `./build-guests.sh`。Cargo 测试读取 `target/guests` 下现有的 Wasm 文件，不会编译 C 和 Haskell。使用仓库根目录的 `python3 tools/check-isolation.py --wasm` 可以在独立目录中从源码复核。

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

### 由父组件选择调用顺序

在临时副本的 `actions` 中加入 [shift.json](tests/shift.json) 即可启用 `move`。示例目录已登记所需实现，默认房间不会加载它们。

```json
{
  "id": "move", "input": "point/v1", "output": "vec2i/v1", "preview": true,
  "steps": [{
    "module": "shift",
    "uses": {
      "x": {"module": "advance"},
      "y": {"default": "vertical"}
    }
  }]
}
```

玩家提交 `{"type":"submit","action":"move","payload":{"x":3,"y":-4}}` 时，Haskell [Shift](guests/Shift.hs) 先让 `x` 处理 `[3,0]`，再让 `y` 处理 `[0,-4]`。每个子组件读到前一步留下的候选坐标。默认 `vertical` 选择 [C 版 advance](guests/vector.c)，将 `y` 显式指定为 `{"module":"retreat"}` 则反向移动纵轴。零位移会跳过相应调用。省略 `y` 或写成 `"y":null` 时，父组件自行选择再调用一次 `x`。

父组件在 `gwu_describe_v1` 中用 `room-call/v1` 声明非空的 `requires`。例如上面两个槽位的声明如下。

```json
[
  {"id":"x","input":"vec2i/v1","output":"vec2i/v1"},
  {"id":"y","input":"vec2i/v1","output":"vec2i/v1","optional":true}
]
```

- `uses` 的键只能取自父组件声明。必需槽位必须绑定，可选槽位允许留空。非空值递归使用步骤的选择语法，每处只写一个 `module` 或 `default`。选定了不存在的实现会直接报错，即使槽位可选也不会回退。
- 子组件须为动作步骤，输入与输出格式必须匹配。父组件声明支持预览时，绑定的子组件也须支持预览。每处绑定单独校验状态初值及 `field`。对同一实现可多次绑定，实例共享只读编译代码，状态访问范围由各自声明决定。分字段时须逐个指定字段或放弃状态。作为依赖的 `null` 表示不绑定，写入步骤内的 `"field":null` 则表示绑定该步骤但不授予状态。
- `room-json/v1` 可直接作为叶子。动作步骤和定时任务都能以 `room-call/v1` 调用普通步骤。定时任务只能由宿主调度，不能作为子组件。私有依赖不会出现在 `joined.actions`。父组件可以调用同一依赖多次，也可以完全不调用。
- 单次装配最多 256 个绑定位置，沿任一路径最多 8 层，含顶层步骤。每个顶层步骤的整棵调用树共用 32 次执行预算，计入父入口、子调用与每次恢复。它不代替整间房的 CPU 或内存配额。

#### 子调用和恢复

`gwu_apply_v1`、`gwu_tick_v1` 和 `gwu_resume_v1` 使用相同的单缓冲区签名。父组件可以直接结束，也可请求一次子调用。两种回复互斥。结束时，普通步骤必须返回 `payload`，定时任务可以省略它，两者都可返回 `next`。子调用请求必须恰好包含以下三个字段。

| 字段 | 含义 |
|---|---|
| `call` | 父组件在 `requires` 中声明的槽位名。 |
| `input` | 传给子组件的 JSON 值，语义由槽位的输入格式约定。 |
| `context` | 恢复时交还父组件的 JSON 值。无需记录进度时可写 `null`，字段不可省略。 |

下面从 `[0,0]` 出发。第一行是 Shift 的子调用请求，第二行是宿主恢复 Shift 时传入的参数对象。

```jsonl
{"call":"x","input":[3,0],"context":[[0,0],[3,0],[-4,0]]}
{"context":[[0,0],[3,0],[-4,0]],"payload":[3,0]}
```

宿主只把子组件可见的候选状态与 `input` 交给子组件。子组件成功后，宿主重新读取父组件可见的候选状态，将它与恢复参数紧密拼接，传给新实例的 `gwu_resume_v1`。本例传入的字节以 `[3,0]` 开头，`option = 5`。未绑定的可选槽位只返回 `context`，已绑定的子组件返回 JSON 空值时仍含 `"payload":null`。子组件失败时直接中止本次动作或整拍推进，父组件不会恢复。

宿主会重新编码紧凑 JSON，父组件按键读取恢复参数，不能依赖字段顺序或上次调用的线性内存。Shift 的 `context` 依次记录调用前位置、本次位移和后续选择。最后一对数中，第一个分量是下一步的纵向位移，第二个是 `y` 未绑定时交给 `x` 的备用位移。

Shift 要求子组件把当前位置加上或减去指定位移，并返回更新后的位置。虽然 `store` 与 `advance` 的输入输出都是 `vec2i/v1`，从 `[3,0]` 移动 `[1,0]` 时，`store` 会直接写成 `[1,0]`。Shift 在恢复时据此拒绝该次动作。这个约束由 Shift 检查，公共层只核对声明和调用结果的结构。

[私有依赖测试](tests/private_calls.rs) 覆盖恢复参数的两种字段顺序、零位移跳过调用和空槽回退。预览、子调用越界、父组件拒绝或后续步骤失败都会丢弃整次动作的候选变更，保留下一次提交编号。其他拒绝情形见 [ABI 测试](tests/abi.rs)。

### 锁定快照与复现装配

在 `experiments/wasm-room` 目录下执行以下命令，可创建或更新 `target/` 下的锁，再按锁复核并开房。

```sh
"$room" lock . --output target/room.lock.json
"$room" --locked target/room.lock.json check .
"$room" --locked target/room.lock.json stdio . lab 1000
```

`--output` 要求父目录已存在。[写入器](src/manifest/save.rs) 在同目录暂存新锁，按锁重新装配成功后才重命名。装配、写入或复核失败时，原锁保持不变。已有目标必须是可写的普通文件且符合当前房间锁结构。命令拒绝符号链接、`core.json`、`catalog.json`、`.wasm` 文件和本次 `--locked` 的输入路径。请一次只让一个进程更新同一份锁。

省略 `--output` 时，`"$room" lock .` 仍将 JSON 写到标准输出。请勿用 `>` 直接更新旧锁，shell 会在宿主启动前清空目标。锁文件最多为 1 MiB。带缩进的 JSON 超限时改用紧凑格式，恰好达到上限时省略末尾换行。

锁定快照展开全部默认项，仅记录被选中模块的相对路径、SHA-256 摘要与完整 `Core` 声明。使用 `--locked` 时宿主直接读取快照，跳过当前的 `core.json` 和 `catalog.json`。引用的模块文件仍须存在且内容摘要完全匹配。替换模块前若需保留回退能力，请先[导出离线目录](#导出离线目录)。快照仅固定房间初始化装配，不保存进行中的对局状态、历史消息、宿主节拍或运行期规则调整。

单次装配过程中，[文件读取器](../wasm-host/src/artifact.rs) 对同一规范路径仅读取一次磁盘，对每个引用分别核验大小与摘要。不同路径的文件须实际读取，确认内容相同后共用一份字节。若部署方需保证整组文件同时更新，应先准备独立版本目录或提供完整锁定快照。

### 导出离线目录

若原目录会被覆盖，在变更前执行 `export`。目的目录必须是一个尚不存在的路径，父目录必须存在。

```sh
"$room" export . target/portable
"$room" --locked target/portable/room.lock.json check target/portable
"$room" --locked target/portable/room.lock.json stdio target/portable lab 1000
```

也可用 `"$room" --locked target/room.lock.json export . target/portable` 从已有锁导出。[导出器](src/manifest/export.rs) 重新核验每条引用，只保存选中的原始 Wasm，内容相同的模块共用一个按摘要命名的文件。新锁保留每个使用位置与字段选择。发布 `room.lock.json` 前，宿主用普通锁加载器从新目录完整装配一次。写入途中失败可能留下不完整目录，只有最后发布的锁才表示导出完成。该目录可整份搬移，仍需本机有兼容的宿主程序。当前锁只固定初始装配。

### 代码缓存与实例复用

```sh
cargo run --release --locked --example reuse
```

[复用基准程序](examples/reuse.rs) 报告 11 轮耗时中位数（每轮以全新引擎缓存启动，操作系统页面缓存可能已预热），分别测量首次装配、同代码重装、复用 `Bundle` 创建房间、仅调整规则权限与替换单个任务模块，随后在同一房间内测量向量输入、跨语言命令与时钟推进耗时（含 Wasm 实例创建与缓冲区交换，不含终端 I/O），并在结尾分两步触发代码回收。

- **按内容判等与内存隔离**：[Cache](../wasm-host/src/lib.rs) 按完整 Wasm 字节判等，支持跨目录复用相同代码（输出中的原始字节数仅统计模块文件大小，不代表引擎实际内存占用）。重新装配仍会读取磁盘、核对摘要并重验入口与初值，直接复用已有 `Bundle` 创建房间则不再触碰磁盘；两条路径均不共享可写线性内存，每次调用创建独立实例，持久变更仅通过返回值交由房间提交。
- **按引用计数手动回收**：每份不同的模块字节拥有独立引擎实例，嵌入方可在切换版本、装配失败或关闭房间后调用 `Cache::discard_unused()` 回收已无引用的缓存条目；只要仍有 `Guest`、`Bundle` 或运行中房间持有引用，对应代码便不会被释放。基准示例中两个版本共用写入与命令模块，先后释放两个版本并触发回收后，缓存条目依次从 `4` 降至 `3`、最终归 `0`（当前不自动淘汰，常驻进程须自行规划回收时机）。

基准还比较私有依赖树从作者目录和离线目录冷装配的耗时，以及相同绑定下平移零轴、一轴和两轴的耗时。三种提交分别经过 1、3、5 次 Wasm 执行。编译代码缓存不会消除实例创建与恢复传参的成本。

一次 Linux x86-64 本机测量使用 Rust 1.101.0 的 release 构建，连续启动三次基准，每次取 11 轮的中位数。下表列出三次中位数的范围。系统负载和页面缓存会影响结果，这些数值仅用于比较这份装配的几种使用方式。

| 带私有依赖的平移房间 | 本机耗时 |
| --- | ---: |
| 从作者目录冷装配并开房 | 39.9～44.4 ms |
| 从离线目录冷装配并开房 | 38.9～43.7 ms |
| 复用已验证的 `Bundle` 开房 | 约 2.4 µs |
| 提交零轴、一轴、两轴位移 | 0.59～0.68、1.13～1.24、1.44～1.63 ms |

离线目录解决了迁移时原文件缺失的问题。两种冷装配耗时接近，同一进程反复开房时可以直接复用绑定。多次子调用仍会增加单次操作的耗时。正式引入磁盘预编译缓存前，还需测量实际重启频率、常驻内存和目标设备上的开销。

### 多连接验收

[TCP 回环测试](tests/network.rs) 让三名队友和一名裁判同时接入。队员设置坐标时只通知另两名队友，命令结果只通知裁判，裁判设置坐标时通知全房。每次提交后，各连接再查询一次房间列表，利用同一条流上的回复顺序检查漏发和多发。收件策略由测试装配提供。这项检查只覆盖通知投递，坐标仍然属于共享房间状态。

用 `Bundle::open_routed(name, limits)` 按 Core 声明创建多连接房间。宿主先确认身份，再用 `Shared::connect` 或 `TcpRoom::attach` 接入。只有未声明 `routing` 的 Core 才能走单连接 `open`、`stdio` 或自行提供 Rust 策略的 `open_shared`。误用这些入口会在处理请求前报错，防止静默跳过授权。

在仓库根目录执行 `python3 tools/check-isolation.py --wasm` 可在不含表达式源码的隔离目录中重建并运行本实验测试；其中 [跨语言替换测试](tests/substitution.rs) 以独立 Rust 实现为参照，逐条比对加入、预览、提交、拒绝、规则刷新、时钟推进与重连行为（允许 Wasm 诊断额外附带模块位置前缀）。

### 由 Core 选择收发与授权

[双连接测试装配](tests/pair.json) 把坐标和房主放在不同的状态字段中。以下是其中的策略声明。

```json
{
  "routing": {
    "receive":   { "module": "trim", "field": null },
    "authorize": { "module": "once", "field": "owner" },
    "send":      { "default": "delivery", "field": null }
  }
}
```

三个位置均可单独省略。未绑定时依次沿用原始输入、不追加授权或规则变更、只向本人返回动作结果。全部省略时直接移除 `routing`。空对象、`null`、未知位置及没有玩家动作的策略装配均会报错。绑定沿用普通步骤的 `module` 或 `default`、`field` 和私有依赖 `uses` 语法。生成锁时展开默认项，导出时只带选中的依赖。任一动作支持预览时，所有选定策略也须支持预览。

策略复用 `kind: "step"` 的执行入口。[适配器](src/routing.rs) 按下表校验接口并构造输入。第一段是绑定范围内的状态，第二段是参数对象。每个客体返回 `{"payload": ...}`，表中最后一列描述 `payload` 里的值。

| 位置与调用时机 | 输入 → 输出 | 状态段与参数 | 返回值 |
|---|---|---|---|
| `receive`，动作开放性检查之后、动作步骤之前 | `gwu.receive/v1` → `gwu.input/v1` | 原状态和 `{actor, action, payload}` | 交给动作第一步的新载荷 |
| `authorize`，动作生成候选结果之后 | `gwu.authorize/v1` → `gwu.decision/v1` | 原状态和 `{actor, action, result, candidate?}` | `{allow, actions?, parameters?}` |
| `send`，授权与规则校验通过后、提交前 | `gwu.send/v1` → `gwu.delivery/v1` | 包含新参数的候选状态和 `{actor, action, result, members}` | `{reply, notices?, require_enqueue?}` |

- `actor` 取自连接，`members` 只列已加入的身份。`candidate` 与原状态段严格使用同一字段范围。无状态时省略该键，字段值为 JSON 空值时保留 `"candidate": null`。策略和它们的私有依赖都只读，返回 `next` 会拒绝整次操作。
- `allow` 必须是布尔值。拒绝时不调用 `send`。`actions` 是拟开放的完整动作列表，省略表示保留当前动作子集，`[]` 关闭所有玩家动作，但不停止时钟。重复动作、未声明动作和 `null` 无效。`parameters` 可以单独变更，也可与 `actions` 一并变更。需要在执行动作前拒绝的输入可在 `receive` 拦截。
- `reply` 发给本人。`notices` 是 `{to, payload}` 的列表，每次提交每人至多一条。`require_enqueue` 列出提交时必须能排入本步消息的身份，不能保证网络送达。预览核对目标和规则，只返回预览结果，不预留队列。回执、通知与清单刷新的顺序见[多连接协议](../../docs/specs/protocol.md#多连接与主动通知)。
- 公开格式仍由动作声明，收发组件须维持该约定。只有选定的策略位置能提出相应请求，普通动作结果中同名的 `actions` 或 `notices` 只是数据。此实验不处理进房、认证、定时广播的改写，也没有授予宿主管理权的字段。

[收包示例](guests/Receive.hs) 去掉命令两端的 ASCII 空格。[授权示例](guests/Authorize.hs) 只允许原房主使用一次命令，成功后仅开放 `set` 和 `move`。[交接动作](guests/Handoff.hs) 提出新房主，[发包示例](guests/Send.hs) 只向交接目标发送通知并要求能入队。[交接测试](tests/routing.rs) 复核了自我提权、目标未加入、队列不足、重接和跨房间隔离。[异常样本](tests/abi/policies.rs) 另行覆盖越权写入、无效决定和投递失败。

在仓库根目录执行 `python3 tools/check-isolation.py --godot`，可用同一份[测试宿主](examples/pair.rs)和 [Godot 连接层](../../client/godot/local_link.gd) 复核七种装配。每轮仅在回环临时端口按接入顺序分配两个测试身份，最多等 20 秒。

| 装配变动 | 两端应观察到的行为 |
|---|---|
| 首次加载测试 Core | 仅第一人能提交 `/swap`，预览不占编号，两人均收到刷新 |
| 仅替换命令组件 | 第一人可用独立 C 实现提供的 `/negate`，授权保持原样 |
| 只改 Core 中的初始房主 | 仅第二人取得命令权限，两端仍能收到对方的通知 |
| 撤下交接与通知后从离线锁启动 | 第二人保留命令权限，两人均收到清单刷新，不再收到对方的动作通知 |
| 去掉房主字段并换入[独立 C 策略](standalone/one_change.c) | 两人共享一次成功提交的机会，错误输入与预览不占用，之后两人的动作清单均为空 |
| 换成[带参数的装配](tests/parameters.json) | 只修改上限和可用轴，动作标识保持不变。两人收到新参数，在旧清单下已发出的请求也受新上限约束 |
| 从[连续两局的装配](tests/match/core.json)导出离线锁 | 两条连接保留同一组参数。两局各自连续推进三拍，得到 81 和 45 分，重开不复用旧局的操作 |

### 局内参数与清单刷新

[示例 Core](tests/parameters.json) 用同一份 `bounds` 字段保存本局的位移规则。开房时，允许沿两轴移动，每轴单次位移的绝对值不超过 9。房主可以只改其中一项，也可以同时修改两项。以下片段摘自该装配。

```json
{
  "parameters": { "module": "check-motion", "field": "bounds" },
  "routing": {
    "authorize": { "module": "once", "field": "owner" },
    "send": { "default": "delivery", "field": null }
  }
}
```

1. 客户端沿用普通动作请求，例如 `{"type":"submit","action":"configure","payload":{"max":3,"axes":"x"}}`。[编辑步骤](guests/Configure.hs) 读取当前参数、补齐省略项并返回完整提议。它不能直接写入参数。
2. [授权步骤](guests/Authorize.hs) 读取操作前的房主身份，核对连接身份。放行后可返回 `{"payload":{"allow":true,"parameters":{"format":"motion/v1","value":{"max":3,"axes":"x"}}}}`。只有此处的 `parameters` 才代表规则提议。授权结果不得指明写入字段。
3. 适配器核对格式，将拟替换的整份 `value` 交给 [`check-motion`](guests/CheckMotion.hs)。本例要求 `max` 为 1 到 100 的整数，`axes` 为 `x`、`y` 或 `xy`。同一校验器在装配时也要接受初值。随后发包步骤可按自己的绑定读取新值。失败或预览都会丢弃本次变更。
4. 提交成功，两位玩家都收到新清单。此时 [`move` 的第一步](guests/LimitMotion.hs) 会拒绝 `{"x":4,"y":0}` 和 `{"x":0,"y":1}`，接受 `{"x":-3,"y":0}`。通过后仍由原先的 `shift` 与 C 子组件更新坐标。

`parameters` 在本实验里只绑定一个具名状态字段，字段值可包含多项参数。校验器沿用普通步骤及私有依赖，须支持预览，状态与输入格式都等于字段格式，输出格式为 `gwu.validation/v1`。只有 `{"payload":true}` 表示通过。校验器及其调用树完全只读。即使其他步骤、子调用或定时任务绑定了相同字段，也不能通过 `next` 修改该字段。未声明 `parameters` 时，任何试图变更参数的授权决定都会被拒绝。

首步绑定该字段的动作可声明 `"publish_parameters":true`。宿主在动态生成 `joined` 时把 `{format,value}` 写入该动作的 `meta.parameters`，保留原有的 `meta.fields` 等说明。原 `meta` 必须为 `null`、省略或不含 `parameters` 的对象。此选项公开整份参数，私有数据应另存。关闭此项只阻止自动附加元数据，组件仍需自行控制回执和通知中公开的内容。

[真实组件测试](tests/parameters.rs) 覆盖换房主、旧输入、清单过大、离线重载与普通入口无法直接改规则。[受控客体测试](tests/abi/parameters.rs) 另行替换校验器，检查越权写入、格式错误、发包读取时机与回滚。这里的单字段绑定、参数对象和具体控件说明都属于实验约定。

### 每拍输入与入房快照

[两局验收](../../docs/experiments/match-acceptance.md) 使用两项独立的可选声明。省略时沿用原来的时钟参数和入口元数据。

- `tasks[].input` 和对应客体 `kind: "task"` 的 `input` 都声明为 `"gwu.tick-count/v1"` 时，`gwu_tick_v1` 的第二段为 `{"tick":3,"joined":2}` 这样的对象。两侧都省略时只传整数拍号。只声明一侧、写入 `null` 或使用未知格式都会在装配时失败。
- `joined` 是宿主在本拍开始时统计的已加入人数。同一拍所有任务共用一次采样。仅建立连接的人不计入，客体看不到身份名单。人数无法反映两拍间的全部进出过程。[推进任务](tests/match/AdvanceRound.hs) 自行决定暂停和恢复的条件，最终位置经 `uses.score` 交给独立计分步骤。
- `actions[].publish_snapshot` 必须点名该动作第一步绑定的具名状态字段。例如 `"publish_snapshot":"flight"` 在清单中写入 `meta.snapshot`，内含字段的 `format` 和完整 `value`。它对取得这份清单的所有人可见，只能选择适合公开的字段。默认不附加快照。不能指定整个房间、其他字段、无状态步骤或受保护的局内参数。公开局内参数仍需 `publish_parameters`。原有 `meta` 若不是空值或不含 `snapshot` 的对象，装配会失败。

入房和规则刷新时读取快照。普通状态变化通过动作回执、通知和事件流传递，不逐拍重发清单。若候选状态会使入房清单超出上限，宿主在提交前拒绝整步。详见[异常声明与调用测试](tests/abi/clock.rs)和[断连、重接与回滚测试](tests/matches.rs)。

## 实验调用约定（`room-json/v1`）

[Wasm 房间适配器](src/adapter.rs) 复用单缓冲区接口承载 `room-json/v1`。每个模块导出 `memory`、`malloc`、`_initialize`、`gwu_describe_v1` 及对应的执行入口；描述与执行函数签名均为 `(ptr, len, capacity, option) -> i32`，成功时向原缓冲区写回 UTF-8 JSON 并返回正字节数，负返回值绝对值表示 UTF-8 错误诊断长度，返回 `0` 或越界长度均视为异常。

| 导出入口 | 输入缓冲区内容 | 响应要求 |
|---|---|---|
| `gwu_describe_v1` | 所绑定初值的紧凑 JSON 或 0 字节（`option = 0`） | 返回包含 `abi`、`kind` 与可选 `state` 的接口声明：`step` 必须提供 `input`、`output` 并可声明 `preview`、`meta`；`task` 仅在对外发布事件流时必须提供 `output`。模块可直接拒绝非法初值。 |
| `gwu_apply_v1` | 当前候选状态 JSON 与动作载荷 JSON 紧密拼接 | 必须返回 `payload`，有状态组件可附带 `next` |
| `gwu_tick_v1` | 当前候选状态 JSON 与拍号或[已选定的每拍输入](#每拍输入与入房快照)紧密拼接 | 可选返回 `next` 与 `payload`。省略 `payload` 表示本拍静默不发事件 |

两个执行入口的 `option` 参数传递第一段（状态）的**字节长度**——无状态绑定传入 `0`，而当绑定状态恰为 JSON `null` 时传入 `4`。有状态组件省略 `next` 表示保留原状态，显式返回 `"next": null` 则将状态置为 JSON 空值；同理，绑定了公开事件流的定时任务省略 `payload` 表示不发事件，显式返回 `"payload": null` 则发出值为 `null` 的事件（未绑定公开流的内部任务载荷会被丢弃）。任意步骤被拒或返回非法结构时，房间丢弃该次全部候选修改。示例 [C 模块](guests/vector.c) 限定坐标分量位于 $[-10^6, 10^6]$，[Haskell 模块](guests/Swap.hs) 仅解释自身命令与对应向量状态。

### 当前实验限额与边界

- 单次 Wasm 调用缓冲区上限为 `16 KiB`，整份房间状态上限为 `8 KiB`。`stdio` 单行请求上限为 `1 MiB`，数值解析与超限处理见[通信约定](../../docs/specs/protocol.md)。单个模块文件上限为 `8 MiB`，`core.json` 与 `catalog.json` 各限 `256 KiB`，锁定快照上限为 `1 MiB`。
- [Wasm 宿主](../wasm-host/src/lib.rs) 禁用 Wasm 的自动启动段（start）。每个新实例最多使用一块 `32 MiB` 的线性内存和一张含 65,536 个元素的表，初始执行预算为 20,000,000 单位燃料。通过装配检查只能说明已执行的路径可用。WASI 提供空环境和固定零时钟。为兼容工具链，`fd_*`、`path_*`、`proc_exit`、`poll_oneoff` 可以作为函数导入，一旦实际调用就会失败。其他未支持的导入在绑定时拒绝。

当前实现只面向本地可信目录。SHA-256 摘要核验内容一致性，无法认证发布者。第三方上传隔离、远程拉取、磁盘预编译缓存与通用状态迁移均尚未实现，文件格式、JSON 结构和 ABI 均未冻结。
