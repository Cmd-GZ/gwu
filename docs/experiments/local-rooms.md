# 原生绘图对照 · 终端

[项目首页](../../README.md) · [图形客户端](graphical-client.md) · [通信约定](../specs/protocol.md)

`gwu-local` 只开一个 `Local Room`。同一个 Core 提供三种绘图动作，共用从 1 开始的提交编号。这里验证原生求值、词表与客户端显示能否配合。要检验框架能否脱离表达式模块独立运行，见[开发路线](../roadmap.md)。

## 运行示例

在仓库根目录构建两个程序。终端客户端默认启动同目录的 `gwu-local stdio` 子进程，也可用 `--server 路径` 指定可执行文件。

```sh
cargo build --manifest-path experiments/Cargo.toml --locked -p gwu-local -p gwu-client
./experiments/target/debug/gwu-client < experiments/inputs/local.txt
```

[输入脚本](../../experiments/inputs/local.txt)先执行 `join Local Room`，查询 `sin` 的用法，再依次提交四次。下列曲线均从原点出发，按 $t=n/128$ 采样，共 129 点。终端默认每段摘录至多五个点，添加 `--all-points` 可查看全部。

| 编号 | 命令 | 轨迹 | $t=1$ 时的位置 |
|---|---|---|---|
| 1 | `fire normal x^2` | $(t,t^2)$ | $(1,1)$ |
| 2 | `fire map i` | 常量映射，校正后静止在原点 | $(0,0)$ |
| 3 | `fire velocity i` | $(0,t)$ | $(0,1)$ |
| 4 | `fire normal 2x` | $(t,2t)$ | $(1,2)$ |

去掉输入重定向即可交互。加入后用 `modes` 查看动作，`hint normal si` 查前缀，`help normal sin` 查说明，`quit` 退出。表达式最多 256 个 UTF-8 字节。普通实函数允许省略乘号，复数模式需要写出 `*`。

## 换一份复数函数包

默认不加载示例函数包。客户端把 `--` 后的参数传给房间端。运行下例时，[curve.json](../../experiments/inputs/curve.json) 只为 `map` 和 `velocity` 增加 `bend` 及其别名 `b3`，两者都计算 $z^2+3z$。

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

普通实函数应拒绝 `bend(x)`，后两次提交分别得到编号 1 和 2，终点为 $(-1,3)$ 和 $(4,0)$。函数包是 JSON 对象数组，每项含 `id`、调用名列表 `names`、以 `z` 为参数的 `expression` 和 `description`。函数体只使用基础复数语法。换包需重启会话，无需重编客户端。

## 直接检查消息

运行 `./experiments/target/debug/gwu-local stdio`，按下列顺序逐行输入 JSON。要加载函数包，在 `stdio` 后加 `--pack experiments/inputs/curve.json`。

```jsonl
{"type":"rooms"}
{"type":"join","room":"Local Room"}
{"type":"preview","action":"normal","payload":{"expression":"x^2"}}
{"type":"submit","action":"normal","payload":{"expression":"x^"}}
{"type":"submit","action":"normal","payload":{"expression":"x^2"}}
```

[公共协议](../../crates/protocol/src/lib.rs)用 `joined.actions` 列出已开放的动作。请求的 `action` 填动作的 `id`。只有 `preview` 为真时才允许预览。[终端客户端](../../experiments/plot-client/src/lib.rs)只列出 `input` 为 `gwu.formula/v1`、`output` 为 `gwu.curve/v1` 的动作。以下字段由[绘图协议](../../experiments/plot-protocol/src/lib.rs)解释。

- 动作的 `meta` 是 `Presentation`，含标题、有效词表和可选绘图参数。
- 请求的 `payload` 是 `Formula`，只含表达式原文。上例后三条回复依次为 `preview`、带 `reason` 的 `rejected` 和编号为 1 的 `accepted`。预览和拒绝均不占编号。
- 预览和受理回复的 `payload` 是 `Curve`，含有序事件 `events`、可选的指数区间 `powers` 和终止原因 `stop`。每个 `point` 记录参数 `t` 和坐标 `x`、`y`。

`ParameterLimit` 表示参数走到 1。`NonFinite` 表示数值无效或超出范围，`StepMismatch` 表示步长精度检查失败。这两种情况下，已受理的轨迹可能提前终止，甚至没有采样点。

## 复核

```sh
cargo test --manifest-path experiments/Cargo.toml --locked -p gwu-local --test local
cargo test --manifest-path experiments/Cargo.toml --locked -p gwu-client -p gwu-plot-protocol --lib
```

[会话测试](../../experiments/local/tests/local.rs)用独立进程核对终端点列和外部函数包，并直接向本地会话发送错误请求检查编号。`stdio` 只服务单个本地连接，不验证联网、无输入推进或完整对局。
