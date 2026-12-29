# 本地双房间实验

[项目首页](../../README.md) · [开发路线](../roadmap.md) · [通信约定](../specs/protocol.md)

第四阶段要确认一件事。客户端发布之后，房间作者能否只改函数包，就让玩家发现并使用新函数？

## 一次会话跑四条轨迹

在仓库根目录运行以下命令。客户端会启动同目录下的房间端，双方通过标准输入输出交换逐行 JSON。示例只需要本机进程，无需大厅、网络连接或图形环境。

```sh
cargo build --workspace --locked
./target/debug/gwu-client < examples/local.txt
./target/debug/gwu-client --all-points < examples/local.txt
```

[输入脚本](../../examples/local.txt)只启动一次客户端会话，依次访问 A 与 B。每个房间各绑定一份 Core，独立从 1 开始编号。加入另一间房时保留原房间的状态，因此用房间和操作编号共同标识每次发射。第五阶段还加入了[练习场](graphical-client.md)。在终端中输入 `join 练习场`，连续执行七次 `fire normal 0.25x`，观察撞击点依次前移，直到弹道穿过圆盘。

| 操作 | 输入 | 解析解 $(X(t),Y(t))$ | 样本数 | 最大位置误差 | 终止原因 |
|---|---|---|---|---|---|
| A#1 | `normal x^2` | $(1+t,2+2t+t^2)$ | 129 | 0 | `ParameterLimit` |
| B#1 | `map i` | $(0,0)$ | 129 | 0 | `ParameterLimit` |
| B#2 | `velocity i` | $(0,t)$ | 129 | 0 | `ParameterLimit` |
| B#3 | `velocity twice(i)` | $(0,2t)$ | 129 | 0 | `ParameterLimit` |

本次 Linux 本地实验在 $t=n/128$（$n=0,\ldots,128$）逐点检查了完整输出。四个样例的网格和结果恰好都能用二进制浮点数精确表示。其他表达式仍需按数值误差判断，例如[单位圆上的速度场](../../crates/complex-fields/tests/trajectories.rs)。

默认输出每段至多五个点，保留各段首尾。加 `--all-points` 时保留全部样本及其顺序。`ParameterLimit` 表示参数走到 1，`NonFinite` 表示初值或计算结果不再有限，`StepMismatch` 表示整步与两个半步的结果偏差过大。提前结束时只显示已接受的点，可能为零个。语法错误会直接拒绝提交，不生成轨迹。

## 交互操作

直接启动 `./target/debug/gwu-client`。提示符显示当前房间，输入 `help` 可以随时查看命令。

| 命令 | 行为 |
|---|---|
| `rooms` | 向房间端查询可加入的房间 |
| `join B` | 加入 B，整体替换客户端保存的模式与词表。加入失败时保留原房间 |
| `modes` | 列出本房间可用的模式 |
| `hint velocity tw` | 显示当前速度场词表里以 `tw` 开头的记法。省略前缀时显示全部 |
| `help velocity twice` | 显示指定记法的用法与说明。省略记法时显示该模式的整份帮助 |
| `fire velocity twice(i)` | 将模式和原文交给当前房间，显示受理结果与轨迹 |
| `reset` | 恢复练习场的目标和地形，保留发射编号。A、B 不提供此操作 |
| `quit` | 结束本地会话，关闭房间进程。输入结束也会退出 |

表达式正文最长 256 个 UTF-8 字节，报错位置按 Unicode 字符从 1 开始计数。命令去掉模式后一个分隔空白，保留表达式内部及两侧的其他空白。两间房都接受十进制数、圆括号、加减、取负和显式乘法。

- A 使用 `x` 和右结合乘方 `^`，乘方优先于取负。试试 `fire normal (2^3^2)*x` 和 `fire normal ((2^3)^2)*x`，两条直线的斜率分别为 512 和 64。
- B 使用 `z`、`i` 和函数包中的一元调用。默认提供的 `twice` 与 `double` 指向同一函数。两个模式共享词表与解析器，在每次发射时分别选择求值器。

## 用现有程序加载新函数

先看[默认包](../../crates/roomserver/packs/example.json)，再用[另一个包](../../examples/curve.json)替换它。第一个 `--` 之后的参数原样交给房间端。若两个程序放在不同目录，可在 `--` 前用 `--server 路径` 指定本机房间端。

```sh
./target/debug/gwu-client -- --pack examples/curve.json
```

```text
join B
hint velocity be
help velocity bend
fire velocity bend(i)
fire map b3(z)
fire velocity twice(i)
quit
```

新包定义 $g(z)=z^2+3z$，有 `bend` 和 `b3` 两个名字。第一发给出恒定速度 $g(i)=-1+3i$，终点为 $(-1,3)$。第二发映射水平射线，终点为 $(4,0)$。最后一次发射 `fire velocity twice(i)` 会被拒绝，因为替换后的包里没有 `twice`。

每个 JSON 对象有四个字段。

| 字段 | 约定 |
|---|---|
| `id` | 非空且唯一的函数身份，用于 Ruleset 按函数禁用全部记法 |
| `names` | 至少一个调用名，全包唯一，每个名字最长 253 字节。区分大小写，使用 ASCII 字母、数字和下划线，首字符不能是数字。保留 `i`、`z` |
| `expression` | 以 `z` 为参数的复数表达式，按 B 的基础语法在装载时解析。函数体只用基础运算，玩家输入可以嵌套调用 |
| `description` | 下发给客户端的纯文本说明 |

整个文件是对象数组。ID、调用名与说明中不得包含控制字符。`[]` 可以用来关闭所有附加函数。替换包后要重新启动实验，当前没有运行中热更新。默认包内嵌在房间端，修改它的源文件后可通过 `--pack` 显式从磁盘读取。

## 这次实验改动了哪些组件

| 组件 | 首次接通所做的工作 | 已有语法内再加函数 |
|---|---|---|
| [客户端](../../crates/client/src/lib.rs) | 按房间声明提示、查帮助、提交原文和显示事件 | 无需改动 |
| [本地消息](../../crates/protocol/src/lib.rs) | 定义目录、入房、提交、拒绝和有序轨迹事件 | 无需改动 |
| [框架](../../crates/framework/src/lib.rs) | 沿用第三阶段的类型校验和按模式过滤词表 | 无需改动 |
| [房间装配](../../crates/roomserver/src/local.rs) | 分开配置 A 与 B，只有 B 选择本地函数包 | 复用包的绑定 |
| [普通实函数模块](../../crates/roomserver/src/normal.rs) | 为 A 注册实数解析器和校正起点的图像求值器 | A 保持原有语法 |
| [函数包](../../crates/roomserver/src/pack.rs) | 解析函数体和生成每个别名的用法 | 仅修改外部 JSON |
| [复数表达式](../../crates/complex-fields/src/expression.rs) | 沿用第三阶段按词表绑定调用的能力，统一小数与超长输入的错误位置 | 无需改动 |

新增语法或全新数学运算可能需要更换解析器或求值模块。这个 JSON 实验只覆盖用现有基础运算表达的新函数。

### 如果要用 Haskell 写 Parser

可从[注册解析器的位置](../../crates/roomserver/src/lib.rs)接入一个 Rust 包装函数。候选方案是每次提交仅将原文和生效的符号声明传给 Haskell 进程，收回带分组的前缀序列或带源位置的错误。在 Rust 侧校验返回序列、操作数数量和函数引用，按当前词表绑定函数，再交给接受这种表示的求值器。这样整条轨迹只解析一次，RK4 采样循环留在求值器内。

目前注册表用进程内的 Rust 类型检查模块接口。跨进程表示和调用约定需要单独定义，以上路径尚未实现。它也无需改变客户端与房间之间的消息。

## 复核方法

```sh
cargo test --locked -p gwu-roomserver --test local
cargo test --locked -p gwu-client --lib
cargo tree --locked -p gwu-client --edges normal
```

[集成测试](../../crates/roomserver/tests/local.rs)调用正式客户端会话并启动单独的房间进程。除了逐点核对四条轨迹，还在编译后生成新名字和系数，检查提示、帮助、别名、未知函数拒绝以及返回 A 后的规则隔离。[客户端测试](../../crates/client/src/tests.rs)用模拟消息验证折返、显式断点与空轨迹。A 与 B 的三个求值器都输出单段轨迹，测试中的断点由模拟房间提供。

另将客户端单独构建到独立目录，用同一份可执行文件分别加载默认包和临时生成的非线性函数包，运行前后文件摘要一致。客户端唯一直接依赖为 `gwu-protocol`。房间端仅在测试时依赖客户端会话库。

本地进程只服务一个连接。此处的逐行 JSON、操作编号与函数包格式均用于原型验证，尚未定为远端协议或插件接口。
