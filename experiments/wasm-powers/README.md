# Wasm 乘方实验：Haskell 解析与 C 求值

[ADR 0006](../../docs/decisions/0006-wasm-modules.md) · [原生乘方样例](../../experiments/local/examples/powers/main.rs) · [Wasm 实数词表实验](../wasm-expressions/README.md)

本实验将独立编译的 Haskell 解析器与 C 求值器分别打包为 `.wasm` 模块，由 Rust 宿主加载同一对文件，验证解析器确立的结合分组能否经由跨语言 Wasm 边界无损传递至求值器：

```text
                        parser.wasm         evaluator.wasm
                        Haskell             C
左结合  2^3^2     →      pow pow 2 3 2   →   64
右结合  2^3^2     →      pow 2 pow 3 2   →   512
```

本例语法仅包含非负整数、乘方运算符 `^`、空白字符与圆括号，由 [表达式库](../../experiments/expressions/src/lib.rs) 负责绑定与调用；程序直接打印前缀序列与求值结果，无需启动房间或客户端。

## 运行实验

依赖支持 Rust 2024 Edition 的 Cargo、Bash、`wasm32-wasi-ghc` 与 `wasm32-wasi-clang`。交叉编译器可按 [ghc-wasm-meta 说明](https://github.com/haskell-wasm/ghc-wasm-meta) 安装（普通 GHC 可在本地调试语法，生成 Wasm 需使用 [GHC WebAssembly 后端](https://downloads.haskell.org/ghc/latest/docs/users_guide/wasm.html)）。

Wasm 实验共享 `experiments/` 下的独立 Cargo 工作区与锁文件。在仓库根目录执行（构建脚本仅调用本地工具链）：

```sh
cd experiments/wasm-powers
./build-guests.sh
cargo test --locked
cargo run --release --locked -- '2^3^2'
```

[构建脚本](build-guests.sh) 会将 `parser.wasm` 与 `evaluator.wasm` 写入本目录的 `target/guests/`；[集成测试](src/tests.rs) 依赖这两个产物，缺文件会直接失败。若仅需验证 Wasm 宿主边界，可在本目录执行 `cargo test --locked -p gwu-wasm-host`（使用 [内嵌 WAT 样例](../wasm-host/src/tests.rs)，不依赖交叉工具链）。

同一进程连续装配两次时，首次新增编译 2 个模块，再次装配新增 0 个；两次均依次输出 `64` 与 `512`。命令行第二个参数可指定其他本地模块目录：

```sh
../target/release/gwu-wasm-powers '(2^3)^2' target/guests
```

也可测试异常路径：`2^32)` 会在解析阶段报告第 5 个字符出现多余右括号；`2^32` 则进入求值阶段并报告 `u32` 溢出。

## 代码结构与 Haskell 解析实现

- **[Power.hs](parser/Power.hs)**：`parsePower` 将文本解析为由 `Number` 与 `Pow` 构成的语法树；`atom` 匹配整数或括号子式，`chainl1` / `chainr1` 分别实现左结合与右结合；语法树仅存在于 Haskell 内部，再经 `prefix` 序列化为跨语言可读的前缀序列。在安装有 `parsec` 的普通 GHCi 中加载 `ghci parser/Power.hs` 即可单独验证：

```haskell
prefix <$> parsePower LeftAssoc  "2^3^2"  -- Right "pow pow 2 3 2"
prefix <$> parsePower RightAssoc "2^3^2"  -- Right "pow 2 pow 3 2"
```

- **Wasm 桥接与求值**：[Export.hs](parser/Export.hs) 调用 [Buffer.hs](../wasm-host/haskell/Buffer.hs) 完成 UTF-8 解码与缓冲区回写，[start.c](../wasm-host/haskell/start.c) 在模块初始化时启动 Haskell 运行时，[evaluator.c](evaluator.c) 从右向左规约前缀序列并计算结果。
- **Rust 宿主装配（[main.rs](src/main.rs)）**：通过 `gwu_expressions::Plan` 声明两个模式——左结合显式指定解析器，右结合沿用默认项，两者共用同一 `u32` 求值器；经 `Registry::bind` 生成 `Pipelines` 后调用 `evaluate` 获取结果或 `EvalError`。[测试套件](src/tests.rs) 同时验证使用 `configure` 关闭一份绑定的左结合模式不会影响另一份绑定。

## 实验 ABI 与格式约定

本实验采用临时性的单缓冲区 ABI，`pow-prefix/v1` 仅服务于这对模块，其他模块组合可自由约定格式：

| 导出符号 | 调用约定 |
|---|---|
| `memory` | 各实例独立的 Wasm32 线性内存 |
| `_initialize()` | 每个新创建的实例调用一次 |
| `malloc(size)` | 为当次调用分配 `2,048` 字节缓冲区，返回非零偏移量 |
| `gwu_parse_pow_prefix_v1(ptr, len, capacity, order)` | 接收最多 `256` 字节的 UTF-8 表达式，`order` 为 `0` 表示左结合、`1` 表示右结合；成功时写回以单空格分隔的十进制数与二元 `pow` |
| `gwu_eval_pow_prefix_v1(ptr, len, capacity, 0)` | 校验前缀序列并求值；成功时写回十进制 `u32`（约定 $0^0 = 1$） |

两个业务入口签名均为 `(i32, i32, i32, i32) -> i32`，`len` 与 `capacity` 均按字节计。返回正值代表成功、负值代表模块诊断，绝对值即为写入缓冲区的字节数；返回 `0`、越界地址、超长响应或无效 UTF-8 均立即中止调用。宿主复制输出后即销毁实例，指针绝不跨模块传递。

## 代码缓存与安全边界

- **只读复用与实例隔离**：[Wasm 宿主](../wasm-host/src/lib.rs) 基于 Wasmi 按完整模块字节缓存只读代码与导入绑定，但每次装配仍重新核验导出名与函数签名；每次解析与求值均创建独立实例，线性内存与燃料预算互不共享。
- **运行配额**：仅应运行自行编译或审阅过的本地模块。单模块体积上限为 `8 MiB`，单实例线性内存上限 `32 MiB`，单次调用燃料上限为 2,000 万（燃料是解释器执行计数，不等同于固定墙钟时间）。
- **受限宿主环境**：宿主仅提供空环境变量与固定时钟；运行库链接的文件操作、等待与退出符号在实际触发时会直接报错，不会继承宿主的 I/O、文件系统或网络能力。本实验尚不包含面向公开上传的编译隔离、自动缓存淘汰或进程级防护。
- **后续延伸**：本例直接在 Rust 代码中硬编码入口与格式；基于清单文件、锁定快照与动态词表的完整验证见 [Wasm 实数词表实验](../wasm-expressions/README.md)。
