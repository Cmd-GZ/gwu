# 实验　给同一个 Wasm 解析器换词表

[乘方实验](../wasm-powers/README.md) · [跨语言交付决策](../../docs/decisions/0006-wasm-modules.md) · [本地清单](core.json)

`2^3^2` 应该得 512 还是 64？这里把乘方的结合性写进函数包。三个模式共用 Haskell 编译出的 `parser.wasm`。只要 C 求值器已有对应实现，换结合性、加别名或加中缀记法都无需重新编译源码。

[实验程序](src/lib.rs)使用独立的 [`gwu_expressions` 库](../../experiments/expressions/src/lib.rs)。`Lab::load` 把 `core.json` 展开为表达式方案 `Plan`，`Lab::bind` 按规则和求值点生成 `Pipelines`。调用 `configure` 更新有效词表，`evaluate` 返回结果或 `EvalError`。房间调度和提交编号由通用框架负责，运行此实验无需启动房间。

## 构建和运行

从仓库根目录开始，以下命令在同一个 Bash 会话中执行。需要支持 Rust 2024 的 Cargo、`wasm32-wasi-ghc` 和 `wasm32-wasi-clang`，安装方法见[乘方实验](../wasm-powers/README.md#运行实验)。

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

[构建脚本](build-guests.sh)把三个 Wasm 文件写到本目录的 `target/guests/`。Rust 程序默认在上一级实验工作区的 `target/release/`。已有这些产物时，进入本目录后可直接从设置 `bin` 开始。省略 `--mode` 和 `--point` 时使用 `normal` 和点 `(2,3)`。

| 模式 | 函数包 | 求值器 | 前三次求值的后缀序列与结果 |
|---|---|---|---|
| `normal` | [real](packs/real.json) + [right](packs/right.json) | `real.wasm` | `#2 #3 #2 @real.pow/2 @real.pow/2 = 512` |
| `left` | real + [left](packs/left.json) | `real.wasm` | `#2 #3 @real.pow/2 #2 @real.pow/2 = 64` |
| `lab` | real + right + [extra](packs/extra.json) | `extended.wasm` | `@real.x/0 @lab.y/0 #.25 @lab.blend/3 = 3` |

`blend(a,b,t)` 计算 `a + (b-a)*t`。`lerp` 是同一函数的别名，两种写法都生成 `@lab.blend/3`，其中 `3` 是参数个数。试试 `"$bin" --mode lab 'blend(2,6)'`，解析器会在右括号处指出缺少参数。

## 查看和筛选有效词表

```sh
"$bin" --mode lab --list
"$bin" --mode lab --hide lerp --list 'blend(2,6,.25)'
"$bin" --mode lab --disable lab.blend --list
"$bin" --mode lab --hide-form prefix abs 'abs(-2)'
"$bin" --mode lab --hide-form infix - -- '--x'
```

`--list` 显示当前模式的输入提示。第二条只禁用 `lerp`，`blend` 仍算出 3。第三条按函数 ID 禁用，两个名字都从提示中消失，输入任一个都会解析失败。`--hide` 和 `--disable` 均可重复使用。`--hide '*'` 还会关闭借用它的隐式乘法，连 `2x` 也无法通过。

`--hide-form` 只关掉某个位置的记法。第四条禁止 `abs x`，仍能使用 `abs(x)` 和 `|x|`。最后一条禁用中缀减法，保留前缀负号，两次取负得到 2。`--` 用来分隔后面以双减号开头的公式。

## 从记法到指令

[函数包](packs/extra.json)给出函数 ID、元数和实现名，每个函数可以有多条 `symbols`。每条记法分别声明拼写、帮助示例和 `form`。

| 位置 | 声明示例 | 输入 |
|---|---|---|
| 原子 | `"atom"` | `x` |
| 调用 | `"call"` | `blend(a,b,t)` |
| 前缀 | `{"prefix":60}` | `-x` |
| 中缀 | `{"infix":{"precedence":80,"associativity":"right"}}` | `x^y` |
| 后缀 | `{"postfix":100}` | `x²` |
| 成对定界符 | `{"circumfix":"⌋"}` | `⌊x⌋` |

优先级取 0 到 255，数值越大结合越紧。同一优先级的中缀须统一选 `left`、`right` 或 `none`。例如 `<` 使用 `none`，所以 `x<y<2` 必须显式分组。括号、逗号和十进制字面量由本解析器提供。对 `-x-y`，先由前缀 `-` 生成 `@real.neg/1`，再由中缀 `-` 生成 `@real.sub/2`。解析器不认识求值器内部的 `negative` 或 `difference`。

长拼写优先匹配，禁用后仍保留分词边界。`normal` 把 `pix` 读成 `pi*x`。若另一模式声明了名为 `pix` 的原子，禁用它后同一段原文会报错。[自定义函数包测试](tests/custom_pack.rs)还检查了运算符冲突和不同绑定的词表隔离。

## 只改一个 JSON，再锁定这套选择

下面用 Python 3 在临时目录生成一份新的 `packs/extra.json`，给算术平均值 `lab.mean` 增加别名 `mid` 和中缀 `◇`。保留原来的 `avg` 和 `⊕`。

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

第一条会列出两种新写法，算出 4。`◇` 的优先级 30 介于 `+` 的 20 和 `*` 的 40 之间，第二条相当于 `1+mid(2,4*2)`，得到 6。两条输出都含 `@lab.mean/2`。

程序的 `--lock` 只新建文件。[快照](src/manifest.rs)展开 `core.json` 的默认项，记录所有模式的选择和所用模块、函数包的 SHA-256。`--locked` 从快照读取选择，仍按 `--root` 下的相对路径读取文件并核对内容。把最后一条命令的 `--root "$demo"` 换成 `--root .` 就会报原版 `packs/extra.json` 摘要不符。

复现时要保留文件和快照，并另行指定模式、禁用规则和求值点。Cargo 的 `--locked` 只管 Rust 依赖。

## 解析与求值的边界

- [Haskell 解析器](parser/Expression.hs)按[词表](parser/Grammar.hs)识别常量和变量、调用、前缀、中缀、后缀与成对定界符。[Rust](src/pipeline.rs)核对后缀序列中的函数 ID、参数个数和栈深，再把 ID 换成实现名交给 [C 求值器](evaluator/evaluator.c)。新增运算语义需提供匹配的[求值实现](evaluator/functions.h)，例如 `lab.blend` 依赖扩展模块里的 `mix/3`。
- 单个模式最多 96 条记法，含禁用项。输入上限为 256 个 UTF-8 字节。[上限测试](tests/limits.rs)用 256 个连续的 `x` 生成 511 条指令。
- [原生实函数对照](tests/native_parity.rs)比较部分输入的数值、定义域错误和报错位置，发布版还运行[中缀组合测试](tests/precedence.rs)。实验词表另支持 `**` 和 `pow`。这些样例只覆盖两套语法的部分交集。
- 只运行自己构建或审阅过的本地模块。`buffer/v1`、`grammar/v1` 和 `postfix/v1` 是实验约定。默认清单共引用三个 Wasm 模块，[Wasm 宿主](../wasm-host/src/lib.rs)在进程内复用只读代码，每次调用创建新实例。

## 公式排版需要哪些位置

用 `--sites` 查看 `2(x^(-2))--y` 的原文位置。`^` 位于 `[3,4)`，右侧的 `(-2)` 结束于 8。`2(` 之间省略的乘号占 `[1,1)`，最后两个 `-` 分别是中缀减法和前缀负号。所有区间以 Unicode 字符计数，从 0 开始，右端不含在内。错误消息从第 1 个字符起算。

解析器声明 `"source_map": "sites/v1"` 后，绑定或重新配置时，Rust 用选项 2 发送词表和空公式，要求返回 `sites/v1`。选项 3 一次返回后缀文本、一个换行字节和位置记录。每条应用指令按后缀顺序占 7 字节，数字字面量没有记录。首字节依次以 0 至 5 表示原子、调用、前缀、中缀、后缀和成对定界符，后接三个小端 `u16`，记录记法起点、记法终点和作用范围终点。省略声明时，返回值里的 `sites` 为 `None`。

[实验程序](src/sites.rs)依据有效记法和输入原文核对记录。[预览对照测试](tests/site_parity.rs)从记录中提取乘方的排版区间，与原生 `Local Room` 的预览结果逐项比较。解析器无需认识乘方的排版规则。

## 装配和求值的成本

```sh
cargo run --release --locked --example measure
cargo run --release --locked --example sample
```

[measure](examples/measure.rs) 只保留 `normal`，在 `x=2` 处求 `x^3^2`。程序报告 21 轮的耗时中位数。每轮首次装配编译两个模块，重复绑定、禁用 `^` 和按相同配置再次装配都不新增编译。换求值器后只新增一个模块。禁用 `^` 的绑定仍可用 `x**3**2` 得到 512，原绑定仍接受 `^`。

[sample](examples/sample.rs) 在 `[-8,8]` 上等距采样 `1/(1+exp(-x))`，逐点核对 513 个值。它比较逐点解析求值、手写固定后缀逐点调用 C、只解析一次再批量求值三种方法，报告 5 轮的耗时中位数，不含装配、绑定和结果校验。

## 批量求值

[批量入口](src/samples.rs)要求求值器额外支持 `samples/v1`，标量求值只需 `real/v1`。每次提供 1 至 513 个有限坐标点。每条公式只解析和绑定一次，每批最多执行 16,384 次后缀指令。长公式会按点列顺序切成最多 17 批。任一批通信或执行失败，整次求值返回错误。

对 `1/x` 输入 `-1, 0, 2` 会依次得到 `-1, None, 0.5`。中间点的数值无效，后续结果仍然保留。[点列对照测试](tests/samples.rs)将 Wasm 结果与原生实函数在同一批横坐标上的值逐点比较，包括定义域缺口。

### 批量数据约定

`gwu_eval_postfix_v1` 的选项 2 收到空请求时返回 `samples/v1`。非空请求依次写入小端 `u32` 点数、每点两个小端 `f64` 坐标和一份已绑定的 ASCII 后缀程序。回复按原顺序每点 9 字节，首字节为 0 时跟一个有限的 `f64`，为 1 时跟 8 个零字节。其他状态、长度错位和非规范的缺失值均会被拒绝。负返回长度仍表示 UTF-8 错误消息。可对照 [C 实现](evaluator/evaluator.c)和[边界测试](tests/batch_wire.rs)。

## 轨迹与碰撞对照测试

```sh
cargo test --release --locked --test trajectory_parity
```

[轨迹测试](tests/trajectory_parity.rs)通过 `Lab::load_with_sampler` 复用已绑定的表达式。Haskell 只解析一次，C 按需计算多批采样点。测试在两份独立地图上比较原生与 Wasm 的采样时刻、坐标、停止原因和碰撞效果。[固定场景](tests/common/arena.rs)负责自适应取样、平移、裁边与碰撞。场景中的目标、障碍和弹坑只用于这组测试。
