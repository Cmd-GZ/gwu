# 原生绘图对照：终端客户端

[项目首页](../../README.md) · [Godot 图形客户端](graphical-client.md) · [通信约定](../specs/protocol.md)

`gwu-local` 默认仅开放单一 `Local Room`，由单个 `Core` 提供三种绘图动作，共享从 `1` 开始递增的提交编号。本实验用于对照验证原生表达式求值、动态词表与客户端渲染链路；如需验证公共框架脱离表达式模块的独立运行能力，见 [开发路线](../roadmap.md)。

## 构建与运行

在仓库根目录编译服务端与终端客户端（`gwu-client` 默认拉起同目录下的 `gwu-local stdio` 子进程，也可用 `--server <路径>` 指定可执行文件）：

```sh
cargo build --manifest-path experiments/Cargo.toml --locked -p gwu-local -p gwu-client
./experiments/target/debug/gwu-client < experiments/inputs/local.txt
```

[输入脚本](../../experiments/inputs/local.txt) 先执行 `join Local Room` 并查询 `sin` 的帮助说明，随后依次提交四条表达式。下列轨迹均从原点出发，按 $t = n/128$ 均匀采样（共 129 个点）；终端默认每段最多摘录 5 个点，附加 `--all-points` 可输出完整点列：

| 提交编号 | 输入命令 | 轨迹形态 | $t = 1$ 处坐标 |
|---|---|---|---|
| 1 | `fire normal x^2` | $(t, t^2)$ | $(1, 1)$ |
| 2 | `fire map i` | 常量映射，经起点校正后静止于原点 | $(0, 0)$ |
| 3 | `fire velocity i` | $(0, t)$ | $(0, 1)$ |
| 4 | `fire normal 2x` | $(t, 2t)$ | $(1, 2)$ |

去掉输入重定向即可进入交互模式：加入房间后可用 `modes` 查看可用动作，`hint normal si` 按前缀检索补全，`help normal sin` 查看函数说明，`quit` 退出。单条表达式上限为 `256` 字节（UTF-8）；普通实函数模式支持省略乘号，复数模式则需显式写出 `*`。

## 加载外部复数函数包

默认启动不加载示例函数包；`gwu-client` 会将 `--` 之后的参数原样转发给房间进程。下例通过 [curve.json](../../experiments/inputs/curve.json) 仅为 `map` 与 `velocity` 模式新增自定义函数 `bend` 及别名 `b3`（两者均计算 $z^2 + 3z$）：

```sh
./experiments/target/debug/gwu-client -- --pack experiments/inputs/curve.json <<'END'
join Local Room
hint velocity be
help map b3
fire normal bend(x)
fire velocity bend(i)
fire map b3(z)
quit
END
```

预期结果：普通实函数模式拒绝 `bend(x)`；后两次提交分别获得编号 `1` 与 `2`，终点依次为 $(-1, 3)$ 与 $(4, 0)$。函数包文件为 JSON 对象数组，每项包含 `id`、调用名数组 `names`、以 `z` 为自变量的 `expression`（仅限基础复数语法）以及 `description`。更换函数包需重启会话，但无需重新编译客户端。

## 直接检查 JSONL 报文

运行 `./experiments/target/debug/gwu-local stdio`（如需加载函数包，在 `stdio` 后附加 `--pack experiments/inputs/curve.json`），按顺序逐行输入以下请求：

```jsonl
{"type":"rooms"}
{"type":"join","room":"Local Room"}
{"type":"preview","action":"normal","payload":{"expression":"x^2"}}
{"type":"submit","action":"normal","payload":{"expression":"x^"}}
{"type":"submit","action":"normal","payload":{"expression":"x^2"}}
```

[公共协议](../../crates/protocol/src/lib.rs) 通过 `joined.actions` 公布开放动作，请求中的 `action` 对应动作的 `id`，仅当 `preview` 为 `true` 时允许预览。[终端客户端](../../experiments/plot-client/src/lib.rs) 仅展示输入格式为 `gwu.formula/v1`、输出格式为 `gwu.curve/v1` 的动作；其内部结构由 [绘图协议](../../experiments/plot-protocol/src/lib.rs) 解释：

- **动作元数据（`meta`）**：对应 `Presentation`，包含显示标题、有效词表与可选绘图参数。
- **请求载荷（`payload`）**：对应 `Formula`，仅携带表达式原文。上例后三条请求的回复依次为 `preview`、带 `reason` 的 `rejected` 以及编号为 `1` 的 `accepted`（预览与拒绝均不消耗编号）。
- **结果载荷（`payload`）**：对应 `Curve`，包含有序轨迹事件 `events`、可选的指数排版区间 `powers` 与终止原因 `stop`；每个 `point` 记录参数 `t` 与坐标 `x`、`y`。

其中 `stop` 的含义如下：`ParameterLimit` 表示参数推进至上限 `1`；`NonFinite` 表示数值无定义或溢出；`StepMismatch` 表示步长精度检查未通过。后两种情况下，已受理的轨迹可能提前终止，甚至不含任何采样点。

## 自动化验证

```sh
cargo test --manifest-path experiments/Cargo.toml --locked -p gwu-local --test local
cargo test --manifest-path experiments/Cargo.toml --locked -p gwu-client -p gwu-plot-protocol --lib
```

[本地会话测试](../../experiments/local/tests/local.rs) 通过独立子进程核对终端采样点列与外部函数包加载，并直接发送非法请求验证提交编号不递增。`stdio` 模式仅服务单个本地连接，不覆盖远端联机、无输入自主推进或完整对局流程。
