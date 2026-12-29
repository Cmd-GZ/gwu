# 实验　给同一个 Wasm 解析器换词表

[乘方实验](../wasm-powers/README.md) · [跨语言交付决策](../../docs/decisions/0006-wasm-modules.md) · [本地清单](core.json)

`2^3^2` 应该得 512 还是 64？这里把乘方的结合性写进函数包。三个模式共用 Haskell 编译出的 `parser.wasm`，开房时由 Rust 把本局有效的词表交给它。只要 C 求值器已有对应实现，换结合性、加别名或加中缀记法都无需重新编译任何源码。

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

| 模式 | 函数包 | 求值器 | 上面三次提交的后缀序列与结果 |
|---|---|---|---|
| `normal` | [real](packs/real.json) + [right](packs/right.json) | `real.wasm` | `#2 #3 #2 @real.pow/2 @real.pow/2 = 512` |
| `left` | real + [left](packs/left.json) | `real.wasm` | `#2 #3 @real.pow/2 #2 @real.pow/2 = 64` |
| `lab` | real + right + [extra](packs/extra.json) | `extended.wasm` | `@real.x/0 @lab.y/0 #.25 @lab.blend/3 = 3` |

`blend(a,b,t)` 计算 `a + (b-a)*t`。`lerp` 是同一函数的别名，两种写法都生成 `@lab.blend/3`，其中 `3` 是参数个数。试试 `"$bin" --mode lab 'blend(2,6)'`，解析器会在右括号处指出缺少参数。

## 看本局允许哪些写法

```sh
"$bin" --mode lab --list
"$bin" --mode lab --hide lerp --list 'blend(2,6,.25)'
"$bin" --mode lab --disable lab.blend --list
"$bin" --mode lab --hide-form prefix abs 'abs(-2)'
"$bin" --mode lab --hide-form infix - -- '--x'
```

`--list` 显示本局输入提示。第二条命令只禁用 `lerp`，`blend` 仍算出 3。第三条按函数 ID 禁用，两个名字都从提示中消失，提交任一个都会解析失败。`--hide` 和 `--disable` 均可重复使用。`--hide '*'` 还会关闭借用它的隐式乘法，连 `2x` 也无法通过。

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

长拼写优先匹配，禁用后仍保留分词边界。原有模式可以把 `2pix` 读成 `2*pi*x`。若某模式另有一个名为 `pix` 的原子，禁用它后同一段原文会报错。可用 [custom_pack.rs](tests/custom_pack.rs) 核对同名、长短运算符和跨房间隔离。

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

## 实验边界

- [Haskell 解析器](parser/Expression.hs)按[词表](parser/Grammar.hs)识别常量和变量、调用、前缀、中缀、后缀与成对定界符。[Rust](src/pipeline.rs)核对后缀序列中的函数 ID、参数个数和栈深，再把 ID 换成实现名交给 [C 求值器](evaluator/evaluator.c)。新增运算语义需提供匹配的[求值实现](evaluator/functions.h)，例如 `lab.blend` 依赖扩展模块里的 `mix/3`。
- 单个模式最多 96 条记法，含本局禁用项。输入上限为 256 个 UTF-8 字节。错误位置从第 1 个字符起算。[上限测试](tests/limits.rs)用 256 个连续的 `x` 生成 511 条指令。燃料和内存另有限制。
- [与原生练习场的对照测试](tests/native_parity.rs)覆盖部分样例，发布版还会运行额外的[中缀组合测试](tests/precedence.rs)。这里允许 `**` 和 `pow`，无效标识符通常指向整词起点。例如对 `x2`，这里报告第 1 个字符，原生练习场报告第 2 个字符。两者均拒绝输入。图形客户端与原生房间仍沿用原实现。
- 只运行自己构建或审阅过的本地模块。`buffer/v1`、`grammar/v1` 和 `postfix/v1` 是实验约定。每次运行都会启动新进程，[宿主](../wasm-host/src/lib.rs)会加载并翻译清单中所有模式用到的三个 Wasm 模块。可运行 `cargo run --release --locked --example measure` [测量同一进程内的模块复用](examples/measure.rs)。

## 公式排版需要哪些位置

用 `--sites` 可以看到同一个函数在原文中的不同写法。上例的 `^` 位于 `[3,4)`，右侧的 `(-2)` 结束于 8。`2(` 之间省略的乘号占 `[1,1)`，最后两个 `-` 分别是中缀减法和前缀负号。所有区间以 Unicode 字符计数，从 0 开始，右端不含在内。错误消息给人看，仍从第 1 个字符起算。

解析器声明 `"source_map": "sites/v1"` 后，开房时宿主用选项 2 发送词表和空公式，要求返回 `sites/v1`。选项 3 一次返回后缀文本、一个换行字节和位置记录。每条应用指令按后缀顺序占 7 字节，数字字面量没有记录。首字节依次以 0 至 5 表示原子、调用、前缀、中缀、后缀和成对定界符，后接三个小端 `u16`，记录记法起点、记法终点和作用范围终点。省略声明时仍用旧接口，返回值里的 `sites` 为 `None`。

[宿主检查](src/sites.rs)依据本局有效的记法和输入原文核对记录。[预览对照测试](tests/site_parity.rs)从这些通用记录中提取乘方的排版区间，与原生房间的预览结果逐项比较。解析器无需认识乘方的排版规则。

## 装配和提交的成本

一次 Linux x86-64 本地测量，使用上述工具链，启用 `sites/v1`，限制清单只开 `normal`，对 `x=2` 提交 `x^3^2`。同一进程执行 21 轮，每轮从空缓存开始。下表记录各操作的中位数，包含装配时的文件读取与校验，不计创建引擎及从源码构建 Wasm 的耗时。

| 操作 | 中位耗时 | 新编译模块数 |
|---|---:|---:|
| 首次装配 | 42.88 ms | 2 |
| 首次开房 | 1.49 ms | 0 |
| 单次提交 | 1.52 ms | 0 |
| 再次开房 | 1.01 ms | 0 |
| 换局禁用 `^` | 0.82 ms | 0 |
| 同配置再次装配 | 1.67 ms | 0 |
| 只替换求值器后装配 | 3.24 ms | 1 |

测量程序断言编译数量和计算结果，不设墙钟时间门槛。缓存只复用只读代码，每次调用仍分配新的线性内存。

## 一条公式求 513 个点

在本目录运行 `cargo run --release --locked --example sample`。[样例](examples/sample.rs)在 `[-8,8]` 上等距采样 `1/(1+exp(-x))`，逐点比对三种方法与 Rust 参考值。一次 Linux x86-64 测量的 5 轮中位数如下，均排除装配、开房、绑定模块和校验的时间。

| 计算方式 | 整条曲线 |
|---|---:|
| 513 个单点房间各提交一次，每点都重新解析 | 433.50 ms |
| 手写固定后缀，逐点格式化坐标、调用 C 求值器并读取数值 | 7.75 ms |
| 1 个房间提交一次，Haskell 解析一次，C 批量求值 | 1.46 ms |

第一行衡量重复提交的代价。第二行省去了整条表达式的解析和绑定，可用来单独观察逐点调用的成本。这组数据只比较实验接口，不能推出游戏帧率的变化。

[批量入口](src/samples.rs)要求求值器额外支持 `samples/v1`。标量房间仍然可以加载只支持 `real/v1` 的模块。每次开房提供 1 至 513 个有限坐标点。提交时只分词、解析和绑定一次，每批最多执行 16,384 次后缀指令。长公式会按点列顺序切成最多 17 批。每批都受相同的宿主燃料上限约束。若任一批通信或执行失败，整次提交失败，操作编号不变。

对 `1/x` 输入 `-1, 0, 2` 会依次得到 `-1, None, 0.5`。中间点的数值无效，后续结果仍然保留。[点列对照测试](tests/samples.rs)也用原生练习场的一条轨迹提供横坐标，验证竖直平移后全部 513 个纵坐标。

### 批量数据约定

`gwu_eval_postfix_v1` 的选项 2 收到空请求时返回 `samples/v1`。非空请求依次写入小端 `u32` 点数、每点两个小端 `f64` 坐标和一份已绑定的 ASCII 后缀程序。回复按原顺序每点 9 字节，首字节为 0 时跟一个有限的 `f64`，为 1 时跟 8 个零字节。其他状态、长度错位和非规范的缺失值均会被拒绝。负返回长度仍表示 UTF-8 错误消息。可对照 [C 实现](evaluator/evaluator.c)和[边界测试](tests/batch_wire.rs)。

## 用同一条公式生成练习场弹道

```sh
cargo run --release --locked --example practice
cargo run --release --locked --example practice -- 'x^2/1' '(1+e^(-99(x-1.5)))^(-1)'
```

[命令行练习场](examples/practice.rs)在一次运行中沿用同一张地图。没有参数时先连续发射七次 `0.25x`，前六次依次炸出弹坑，第七次穿过障碍。随后正弦轨迹打掉目标并继续飞到边界。最后一发是陡峭的 sigmoid，能观察自适应补点与碰撞裁剪。

`Lab::load_with_sampler` 让算法在一次提交内多次借用同一条已绑定的表达式。Haskell 只解析一次，C 每次接收一列取样点。[练习场](../../crates/roomserver/src/practice.rs)继续负责选择取样点、相对发射点平移、裁边和碰撞，完全不依赖 Wasm 引擎。一次取样请求可能按指令数继续分批。[整条轨迹对照](tests/practice_parity.rs)在两份独立地图上比较原生和 Wasm 的采样时刻、坐标、停止原因及碰撞效果。
