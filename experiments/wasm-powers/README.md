# 实验　用 Haskell 和 C 给同一个 Rust 房间装模块

[跨语言交付决策](../../docs/decisions/0006-wasm-modules.md) · [原生乘方样例](../../crates/roomserver/examples/powers/main.rs) · [后续计划](../../docs/roadmap.md)

这里沿用 `2^3^2`。两个模块分别编译，宿主运行时才读取文件。修改 Haskell 语法后，只要交接格式不变，就可以直接用原来的 C 求值器和 Rust 宿主验证。

```text
                        parser.wasm         evaluator.wasm
                        Haskell             C
左结合  2^3^2     →      pow pow 2 3 2   →   64
右结合  2^3^2     →      pow 2 pow 3 2   →   512
```

本例只接受非负整数、乘方、空白与括号。它在现有 [Framework](../../crates/framework/src/lib.rs) 中开房，没有替换图形端的实数或复数解析器。

## 运行实验

需要支持 Rust 2024 的 Cargo、Bash、`wasm32-wasi-ghc` 与 `wasm32-wasi-clang`。交叉编译器可按 [ghc-wasm-meta 的安装说明](https://github.com/haskell-wasm/ghc-wasm-meta) 准备。普通 GHC 可用于单独调试语法，编译 Wasm 需要专用的 [GHC WebAssembly 后端](https://downloads.haskell.org/ghc/latest/docs/users_guide/wasm.html)。本次在 Linux x86-64 上使用 GHC `9.14.1.20261206`、WASI SDK 的 Clang `21.1.8` 和 Rust `1.101.0`。

在仓库根目录执行以下命令。Wasm 实验共享独立的 Cargo 工作区和锁文件。构建脚本只调用本地工具链。

```sh
cd experiments/wasm-powers
./build-guests.sh
cargo test --locked
cargo run --release --locked -- '2^3^2'
```

[构建脚本](build-guests.sh)把 `parser.wasm` 和 `evaluator.wasm` 写入本实验的 `target/guests/`。[完整测试](src/tests.rs)会读取它们，缺文件会失败。仅检查宿主边界时，可在本目录执行 `cargo test --locked -p gwu-wasm-host`，这部分使用[内嵌的 WebAssembly 文本样例](../wasm-host/src/tests.rs)。

运行程序会先后创建两个房间。首次装配新增编译数应为 2，再次装配为 0。两个房间的第一笔提交编号都应为 1。已有宿主和这两个文件时，可以直接运行，第二个参数可指向其他本地模块目录。

```sh
../target/release/gwu-wasm-powers '(2^3)^2' target/guests
```

试试 `2^32)` 和 `2^32`。前者应先报告第 5 个字符多了右括号，后者会进入求值阶段并报 `u32` 溢出。

## 从 Haskell 读起

先看 [Power.hs](parser/Power.hs)。`parsePower` 将文本读成由 `Number` 和 `Pow` 构成的树。`atom` 读整数或带括号的子式，`chainl1` 和 `chainr1` 决定连续乘方的分组。树只在 Haskell 内部存在，`prefix` 再把分组写成另一种语言也能读的前缀序列。

装有 `parsec` 的普通 GHCi 可以直接加载 `ghci parser/Power.hs`，试这两行。

```haskell
prefix <$> parsePower LeftAssoc  "2^3^2"  -- Right "pow pow 2 3 2"
prefix <$> parsePower RightAssoc "2^3^2"  -- Right "pow 2 pow 3 2"
```

再看 [Export.hs](parser/Export.hs)。它调用 [Buffer.hs](../wasm-host/haskell/Buffer.hs) 处理字节交换、UTF-8 与结果回写。[start.c](../wasm-host/haskell/start.c) 在模块初始化时启动 Haskell 运行时。最后看 [evaluator.c](evaluator.c) 怎样从右向左处理序列，以及 [main.rs](src/main.rs) 怎样把这两个入口注册到房间。

## 这次具体约定了什么

这里用的是实验 ABI。`pow-prefix/v1` 仅属于这对模块，其他模块可另选格式。

| 导出 | 约定 |
|---|---|
| `memory` | 各实例自己的 Wasm32 线性内存 |
| `_initialize()` | 每个新实例调用一次 |
| `malloc(size)` | 为本次调用分配 2,048 字节，返回非零偏移量 |
| `gwu_parse_pow_prefix_v1(ptr, len, capacity, order)` | 最多 256 字节的 UTF-8 表达式，`0` 左结合、`1` 右结合。成功时写回用单个空格分隔的十进制数和二元 `pow` |
| `gwu_eval_pow_prefix_v1(ptr, len, capacity, 0)` | 校验前缀序列并求值，成功时写回十进制 `u32`，`0^0` 取 1 |

两个业务入口均接收四个 `i32`，返回一个 `i32`。参数 `len` 和 `capacity` 均以字节计。返回正值表示成功，负值表示模块诊断，绝对值是输出字节数。零、越界地址、超长回复和无效 UTF-8 都会中止本次调用。宿主复制输出后丢弃实例，指针不跨模块传递。

## 开房与单次提交分开测

[宿主](../wasm-host/src/lib.rs)使用 [Wasmi 的模块编译接口](https://docs.rs/wasmi/latest/wasmi/struct.Module.html)。它在同一个引擎中把 Wasm 预先翻译为解释器字节码。小样本直接比较完整文件内容，按模块保存只读代码和导入绑定。每次绑定仍要检查所需的入口和签名。每次解析、求值都分别创建新实例，包含独立的线性内存和执行预算。

本机发布版以 `2^3^2` 启动 21 个独立进程。每个进程从已读入内存的同一对模块开始，连续装配两次，每次各提交一条左结合和右结合表达式。下表为中位数，供后续选择测量项时参考。

| 测量项 | 样本数 | 耗时 |
|---|---|---|
| 首次装配，含编译、初始化检查、注册和开房 | 21 | 47.31 ms |
| 同进程再次装配，含缓存查找、重新绑定和开房 | 21 | 0.21 ms |
| 第二间房的单次提交，含两个新实例的初始化、解析与求值 | 42 | 0.87 ms |

时间不含编译 Haskell/C 源码、进程启动、读文件、创建引擎和终端输出。这个样本无法预测完整轨迹、移动设备或并发服务器的性能。缓存随进程退出而消失，未缓存解析结果或整套 Core。

## 范围与限制

- 只运行自己构建或已审阅的本地样本。单模块上限 8 MiB，每实例线性内存上限 32 MiB，每次调用的燃料预算为 2,000 万。燃料是解释器的执行计量，不对应固定的墙钟时间。
- 只模拟空环境与固定时钟。运行库链接的文件操作、等待和退出符号在实际调用时会触发错误。没有继承宿主的输入输出、文件目录或网络能力。该实验没有提供面向公开上传的编译资源隔离、缓存淘汰和进程级防护。
- Rust 装配代码仍写明了入口和格式。接口按导出名和签名检查，无法单靠签名证明语义正确。真正的声明、依赖锁定和有效函数表传递留给下个阶段。
