# Wasm 实数词表实验：单解析器动态切换词表

[乘方实验](../wasm-powers/README.md) · [ADR 0006](../../docs/decisions/0006-wasm-modules.md) · [本地清单](core.json)

表达式 `2^3^2` 究竟求得 `512` 还是 `64`？本实验将运算符结合性与记法声明从解析器代码中解耦并移入 JSON 函数包：三种模式共用同一份由 Haskell 编译出的 `parser.wasm`。只要 C 求值器已提供对应底层运算，调整结合性、新增别名或定义中缀记法均无需重新编译任何源码。

[实验主程序](src/lib.rs) 基于独立的 [`gwu_expressions` 库](../../experiments/expressions/src/lib.rs)：`Lab::load` 将 `core.json` 展开为表达式方案 `Plan`，`Lab::bind` 结合规则与求值点生成 `Pipelines`；调用 `configure` 即可热更新有效词表，`evaluate` 返回求值结果或 `EvalError`。房间调度与提交编号归公共框架负责，运行本实验无需启动房间服务。

## 构建与运行

以下命令在仓库根目录的同一 Bash 会话中执行，依赖支持 Rust 2024 Edition 的 Cargo、`wasm32-wasi-ghc` 与 `wasm32-wasi-clang`（交叉工具链安装方式见 [乘方实验](../wasm-powers/README.md#运行实验)）：

```sh
cd experiments/wasm-expressions
./build-guests.sh
cargo test --locked
cargo test --release --locked
cargo build --release --locked
bin=../target/release/gwu-wasm-expressions
"$bin" '2^3^2'
"$bin" --mode left '2^3^2'
"$bin" --mode lab --point 2 6 'blend(x,y,.25)'
"$bin" --sites --mode lab '2(x^(-2))--y'
```

[构建脚本](build-guests.sh) 会将三个 `.wasm` 产物输出至本目录的 `target/guests/`，Rust 可执行文件位于上级实验工作区的 `target/release/`（已有产物时进入本目录后可直接从设置 `bin` 开始）。省略 `--mode` 与 `--point` 时默认使用 `normal` 模式与求值点 `(2, 3)`。

| 模式 | 加载的函数包 | 求值器 | 上述前三条命令生成的后缀序列与结果 |
|---|---|---|---|
| `normal` | [real](packs/real.json) + [right](packs/right.json) | `real.wasm` | `#2 #3 #2 @real.pow/2 @real.pow/2 = 512` |
| `left` | real + [left](packs/left.json) | `real.wasm` | `#2 #3 @real.pow/2 #2 @real.pow/2 = 64` |
| `lab` | real + right + [extra](packs/extra.json) | `extended.wasm` | `@real.x/0 @lab.y/0 #.25 @lab.blend/3 = 3` |

`blend(a, b, t)` 计算 $a + (b - a)t$，`lerp` 是该函数的别名，两者均编译为 `@lab.blend/3`（`/3` 表示参数元数）。尝试运行 `"$bin" --mode lab 'blend(2,6)'`，解析器会在右括号位置准确报出参数不足。

## 查看与筛选有效词表

```sh
"$bin" --mode lab --list
"$bin" --mode lab --hide lerp --list 'blend(2,6,.25)'
"$bin" --mode lab --disable lab.blend --list
"$bin" --mode lab --hide-form prefix abs 'abs(-2)'
"$bin" --mode lab --hide-form infix - -- '--x'
```

- `--list`：打印当前模式的输入提示与有效记法。
- `--hide`（可重复）：仅屏蔽指定拼写；第二条禁用 `lerp` 后，`blend` 仍可算出 `3`。屏蔽 `'*'` 时，借用该记法的隐式乘法也会同步关闭（例如 `2x` 将无法解析）。
- `--disable`（可重复）：按函数 ID 整体禁用；第三条禁用 `lab.blend` 后，`blend` 与 `lerp` 均从词表消失且输入任意一个都会解析失败。
- `--hide-form`：仅屏蔽特定语法位置的记法；第四条禁止前缀 `abs x`，但 `abs(x)` 与 `|x|` 仍可用；最后一条禁用中缀减法并保留前缀负号，连续两次取负得 `2`（`--` 用于终止 CLI 参数解析，避免将 `--x` 误判为选项）。

## 记法声明与后缀指令

[函数包文件](packs/extra.json) 为每个函数声明稳定 ID、元数与求值实现名，并可挂载多条 `symbols`，每条记法分别定义拼写 `text`、用法提示 `usage` 与语法位置 `form`：

| 语法位置 | `form` 声明示例 | 输入示例 |
|---|---|---|
| 原子 | `"atom"` | `x` |
| 函数调用 | `"call"` | `blend(a,b,t)` |
| 前缀 | `{"prefix":60}` | `-x` |
| 中缀 | `{"infix":{"precedence":80,"associativity":"right"}}` | `x^y` |
| 后缀 | `{"postfix":100}` | `x²` |
| 成对定界符 | `{"circumfix":"⌋"}` | `⌊x⌋` |

优先级范围为 `0` 到 `255`（数值越大结合越紧）；同一优先级的中缀运算符必须统一声明 `left`、`right` 或 `none`（例如 `<` 为 `none`，故 `x<y<2` 必须显式加括号）。圆括号、逗号与十进制字面量由解析器原生处理。对 `-x-y`，解析器先按前缀 `-` 产出 `@real.neg/1`，再按中缀 `-` 产出 `@real.sub/2`，且完全无需了解求值器内部的 `negative` 或 `difference` 函数名。

词法阶段采用最长匹配，且被禁用的长拼写仍保留分词边界：`normal` 模式会将 `pix` 拆解为 `pi*x`，但若某模式曾声明原子 `pix` 并将其禁用，再次输入 `pix` 会直接报错而非静默拆分。[自定义函数包测试](tests/custom_pack.rs) 同时覆盖了运算符冲突检测与多绑定的词表隔离。

## 动态修改词表与锁定快照

以下脚本在临时目录中复制当前实验配置，仅为算术平均函数 `lab.mean` 追加别名 `mid` 与中缀记法 `◇`（保留原有的 `avg` 与 `⊕`），随后演示锁定快照的生成与校验：

```sh
demo=$(mktemp -d)
mkdir -p "$demo/packs" "$demo/target/guests"
cp core.json "$demo/"
cp packs/{real,left,right}.json "$demo/packs/"
cp target/guests/*.wasm "$demo/target/guests/"
python3 - "$demo/packs/extra.json" <<'PY'
import json, sys
from pathlib import Path

pack = json.loads(Path("packs/extra.json").read_text(encoding="utf-8"))
mean = next(f for f in pack if f["id"] == "lab.mean")
mean["symbols"].extend([
    {"text": "mid", "usage": "mid(a,b)", "form": "call"},
    {"text": "◇", "usage": "a◇b", "form": {
        "infix": {"precedence": 30, "associativity": "left"}}}
])
with Path(sys.argv[1]).open("x", encoding="utf-8") as out:
    json.dump(pack, out, ensure_ascii=False, indent=2)
PY

lock="$demo/core.lock.json"
"$bin" --root "$demo" --mode lab --lock "$lock" --list 'mid(2,6)'
"$bin" --root "$demo" --mode lab --locked "$lock" '1+2◇4*2'
```

第一条命令会列出两种新增记法并算出 `4`；由于 `◇` 的优先级 `30` 介于 `+`（`20`）与 `*`（`40`）之间，第二条等价于 `1 + mid(2, 4*2)`，结果为 `6`；两条输出的后缀程序均包含 `@lab.mean/2`。

`--lock` 仅用于新建快照文件：[快照逻辑](src/manifest.rs) 展开 `core.json` 的默认项，记录所有模式的选择以及关联模块与函数包的 SHA-256 摘要。使用 `--locked` 加载时，程序依据快照中的选择与相对路径从 `--root` 下读取文件并逐项核对摘要——将最后一条命令的 `--root "$demo"` 改为 `--root .`，便会因原版 `packs/extra.json` 摘要不匹配而拒绝执行。完整复现实验时需同时保存相关文件与快照，并另行提供模式、禁用规则与求值点（Cargo 的 `--locked` 仅约束 Rust 依赖锁文件）。

## 解析与求值边界

- **跨语言职责链**：[Haskell 解析器](parser/Expression.hs) 依据 [词表声明](parser/Grammar.hs) 识别各类记法；[Rust 宿主管线](src/pipeline.rs) 逐条核对后缀序列中的函数 ID、参数元数与最终栈深，再将函数 ID 映射为实现名交由 [C 求值器](evaluator/evaluator.c) 执行。新增运算语义时须在 [求值函数表](evaluator/functions.h) 中提供对应实现（例如 `lab.blend` 对应扩展模块里的 `mix/3`）。
- **输入与词表上限**：单模式最多声明 `96` 条记法（含禁用项），表达式输入上限为 `256` 字节（UTF-8）；[上限测试](tests/limits.rs) 验证 256 个连续 `x` 可生成 511 条后缀指令。
- **原生对照范围**：[原生实函数对拍测试](tests/native_parity.rs) 比对部分输入的数值、定义域错误与报错位置，发布构建还会运行 [中缀组合测试](tests/precedence.rs)。实验词表额外支持 `**` 与 `pow`，测试样例仅覆盖两套语法的交集。
- **实验约定与运行隔离**：仅应运行自行编译或审阅过的本地 Wasm 模块。`buffer/v1`、`grammar/v1` 与 `postfix/v1` 均属实验约定；默认清单共引用三个 Wasm 模块，[Wasm 宿主](../wasm-host/src/lib.rs) 在进程内复用只读代码，但每次调用均创建全新的线性内存实例。

## 公式排版源码映射（`sites/v1`）

运行 `--sites` 可查看 `2(x^(-2))--y` 的源码位置映射：`^` 位于 `[3, 4)`，右侧 `(-2)` 结束于 `8`；`2(` 之间补入的隐式乘号占空区间 `[1, 1)`，末尾两个 `-` 依次识别为中缀减法与前缀负号。所有位置区间均按 0 基 Unicode 字符偏移、左闭右开计数（错误诊断面向用户仍按 1 基字符列号报告）。

当解析器声明 `"source_map": "sites/v1"` 时，Rust 宿主在绑定或重配阶段以选项 `2` 发送词表与空公式，校验返回是否为 `sites/v1`；正式解析调用选项 `3`，一次返回后缀文本、一个换行字节与紧随其后的位置记录。每条函数应用指令按后缀顺序占 `7` 字节（数字字面量不产生记录）：首字节以 `0`–`5` 依次编码原子、调用、前缀、中缀、后缀与成对定界符，后接三个小端 `u16`，分别记录记法起点、记法终点与作用范围终点。若解析器未声明 `source_map`，返回值中的 `sites` 为 `None`。

[位置校验逻辑](src/sites.rs) 依据有效记法与输入原文核对记录合法性；[预览对拍测试](tests/site_parity.rs) 从中提取乘方排版区间并与原生 `Local Room` 的预览结果逐项比对，整个过程解析器无需感知乘方的排版规则。

## 装配与求值基准测试

```sh
cargo run --release --locked --example measure
cargo run --release --locked --example sample
```

- **[measure](examples/measure.rs)**：仅保留 `normal` 模式并在 $x = 2$ 处求值 `x^3^2`，报告 21 轮耗时中位数。每轮冷装配编译 2 个模块，而重复绑定、禁用 `^` 及相同配置重装均新增 0 次编译，替换求值器仅新增 1 个模块；禁用 `^` 的绑定仍可用 `x**3**2` 求得 `512`，原绑定继续接受 `^`。
- **[sample](examples/sample.rs)**：在 $[-8, 8]$ 上等距采样 $1/(1 + e^{-x})$ 并逐点核对 513 个值，对比“逐点解析求值”“固定后缀逐点调用 C”“单次解析后批量求值”三种方案，报告 5 轮中位数（不含装配、绑定与结果校验耗时）。

## 批量求值（`samples/v1`）

[批量求值入口](src/samples.rs) 要求求值器额外声明支持 `samples/v1`（单点标量求值仅需 `real/v1`）。每次调用接受 `1` 至 `513` 个有限坐标点：每条公式仅解析和绑定一次，每批最多执行 `16,384` 条后缀指令，超长公式按点列顺序拆分为最多 `17` 批；任意批次通信或执行失败时整次求值返回错误。

例如对 `1/x` 传入 `-1, 0, 2`，返回依次为 `-1, None, 0.5`——中间点的定义域无效不会阻断后续有效点计算。[点列对拍测试](tests/samples.rs) 将 Wasm 批量输出与原生实函数在同一组横坐标（含定义域缺口）下逐点比对。

### 批量二进制协议约定

`gwu_eval_postfix_v1` 在选项 `2` 收到空请求时须返回 `samples/v1`。非空请求依次打包小端 `u32` 点数、每点两个小端 `f64` 坐标以及绑定后的 ASCII 后缀程序；回复按原顺序每点占 `9` 字节：首字节为 `0` 后接一个有限 `f64`，首字节为 `1` 后接 8 个零字节表示缺失值。任何未知状态字、长度错位或非规范缺失编码均会被拒绝；负返回值长度仍代表 UTF-8 错误诊断。细节见 [C 求值器](evaluator/evaluator.c) 与 [批量边界测试](tests/batch_wire.rs)。

## 轨迹与碰撞对照测试

```sh
cargo test --release --locked --test trajectory_parity
```

[轨迹对拍测试](tests/trajectory_parity.rs) 通过 `Lab::load_with_sampler` 复用已绑定的表达式：Haskell 仅解析一次，C 按需分批计算采样点，并在两张独立地图上逐项比对原生实现与 Wasm 实现的采样时刻、坐标、停止原因及碰撞效果。[固定测试场景](tests/common/arena.rs) 负责自适应取样、起点平移、裁边与碰撞判定，其中的目标、障碍与弹坑仅服务于该测试套件。
