# 实验　用 Haskell 解析乘方，用 C 求值

[跨语言交付决策](../../docs/decisions/0006-wasm-modules.md) · [原生乘方样例](../../experiments/local/examples/powers/main.rs) · [可换词表的实数实验](../wasm-expressions/README.md)

两个模块各自编译成 Wasm。Rust 程序加载同一对文件，检查 Haskell 解析器选定的分组能否完整传到 C 求值器。

```text
                        parser.wasm         evaluator.wasm
                        Haskell             C
左结合  2^3^2     →      pow pow 2 3 2   →   64
右结合  2^3^2     →      pow 2 pow 3 2   →   512
```

本例只接受非负整数、乘方、空白与括号。[表达式库](../../experiments/expressions/src/lib.rs)负责绑定和求值。程序直接打印前缀序列与数值，无需启动房间或客户端。

## 运行实验

需要支持 Rust 2024 的 Cargo、Bash、`wasm32-wasi-ghc` 与 `wasm32-wasi-clang`。交叉编译器可按 [ghc-wasm-meta 的安装说明](https://github.com/haskell-wasm/ghc-wasm-meta) 准备。普通 GHC 可单独调试语法，编译 Wasm 需要 [GHC WebAssembly 后端](https://downloads.haskell.org/ghc/latest/docs/users_guide/wasm.html)。

在仓库根目录执行以下命令。Wasm 实验共享独立的 Cargo 工作区和锁文件。构建脚本只调用本地工具链。

```sh
cd experiments/wasm-powers
./build-guests.sh
cargo test --locked
cargo run --release --locked -- '2^3^2'
```

[构建脚本](build-guests.sh)把 `parser.wasm` 和 `evaluator.wasm` 写入本实验的 `target/guests/`。[完整测试](src/tests.rs)会读取它们，缺文件会失败。仅检查宿主边界时，可在本目录执行 `cargo test --locked -p gwu-wasm-host`，这部分使用[内嵌的 WebAssembly 文本样例](../wasm-host/src/tests.rs)。

同一进程装配两次，首次新增编译 2 个模块，再次装配新增 0 个。两次都应先得到 64，再得到 512。第二个参数可指向其他本地模块目录。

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

[Export.hs](parser/Export.hs) 调用 [Buffer.hs](../wasm-host/haskell/Buffer.hs) 处理 UTF-8 与结果回写。[start.c](../wasm-host/haskell/start.c) 在模块初始化时启动 Haskell 运行时。[evaluator.c](evaluator.c) 从右向左处理前缀序列。

[main.rs](src/main.rs) 用 `gwu_expressions::Plan` 声明两个模式。左结合显式选择解析器，右结合沿用默认项。两者共用 `u32` 求值器。`Registry::bind` 返回 `Pipelines`，调用 `evaluate` 得到结果或 `EvalError`。[测试](src/tests.rs)用 `configure` 关闭一份绑定的左结合模式，确认另一份仍能使用它。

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

## 缓存与限制

- [Wasm 宿主](../wasm-host/src/lib.rs)用 Wasmi 按文件内容缓存只读代码与导入绑定。每次绑定仍检查导出名和签名。每次解析、求值都分别创建新实例，线性内存和执行预算相互独立。
- 只运行自己构建或已审阅的本地样本。单模块上限 8 MiB，每实例线性内存上限 32 MiB，每次调用的燃料预算为 2,000 万。燃料是解释器的执行计量，不对应固定的墙钟时间。
- 只模拟空环境与固定时钟。运行库链接的文件操作、等待和退出符号在实际调用时会触发错误。没有继承宿主的输入输出、文件目录或网络能力。该实验没有提供面向公开上传的编译资源隔离、缓存淘汰和进程级防护。
- 本例在 Rust 中指定入口和格式。[实数实验](../wasm-expressions/README.md)另行验证本地清单、依赖快照与有效词表。
