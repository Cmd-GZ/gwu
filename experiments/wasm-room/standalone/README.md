# 用独立 C 组件替换向量房间的命令处理器

已有房间公开 `set` 和 `run` 两个动作。`run` 先由 `command` 读取当前坐标，再由 `store` 写入结果。[command.c](command.c) 保留 `/swap`，新增 `/negate`，将 `[x,y]` 变成 `[-x,-y]`。替换时只改 `catalog.json` 中 `id` 为 `command` 的条目，沿用原来的 `core.json`、宿主、写入模块和客户端消息。

## 复现

作者只需本目录的三个文件、已编译的 `gwu-wasm-room`、可信的向量示例目录，以及 Python 3、支持 wasm32 的 Clang 和 wasm-ld。组件不依赖 libc 或 WASI。以已有构建产物为例，在 `experiments/wasm-room` 运行

```sh
python3 standalone/verify.py ../target/release/gwu-wasm-room .
```

两个参数分别是宿主可执行文件和含 `core.json`、`catalog.json` 的示例目录，也可使用绝对路径。默认调用 `clang`，可通过环境变量 `WASM_CLANG` 指定编译器路径。附加 `--output new-command.wasm` 可把通过验证的组件写入新文件，路径已存在时会报错。示例只需清单中 `store`、`turn`、`command` 引用的二进制文件。若另有 `back`，脚本用它测试将定时任务错接到动作，否则复用 `turn`。

[verify.py](verify.py) 在临时目录中编译和装配。它通过 `check` 和真实 `stdio` 会话检查新旧命令、预览、非法输入、内部模块不可直调、拒绝后的状态与编号。随后导出锁，检查错绑会被拒绝，删除临时清单后从锁恢复新组件，并检查替换锁定二进制会被拒绝。测试使用长拍以隔离命令行为，不覆盖持续推进或图形界面。

手动安装时，在本目录执行下列命令，将产物放到房间目录根部，并把上述条目的 `source.file` 改为 `command.wasm`。已有锁固定了旧实现，需对新装配重新执行 `check` 和 `lock`。

```sh
clang --target=wasm32 -std=c11 -Oz -nostdlib -fno-builtin \
  -Wl,--no-entry,--export-memory command.c -o command.wasm
```

## 当前实验接口 room-json/v1

本例是有状态的动作步骤。下面列出与当前宿主配合的 Wasm32 导出。实验 ABI 尚未冻结。

| 导出 | 签名或用途 |
|---|---|
| `memory` | 保存输入和返回值的线性内存 |
| `_initialize` | `() -> ()`，初始化实例 |
| `malloc` | `(i32) -> i32`，接收所需字节数，返回非零缓冲区偏移 |
| `gwu_describe_v1` | `(i32, i32, i32, i32) -> i32`，装配时核验绑定初值并返回接口描述 |
| `gwu_apply_v1` | 同上，预览和正式提交使用同一入口 |

后两个入口的参数依次为缓冲区偏移、输入总字节数、可写容量和 `option`。输入按长度读取，不依赖结尾零字节。先读完输入再覆盖同一缓冲区。成功时写入 UTF-8 JSON，返回正字节数。拒绝时写入 UTF-8 诊断文本，返回字节数的负值。返回零或长度超过容量均视为异常。

描述入口的输入为所绑定的初值 JSON，`option = 0`。本例返回以下描述，`meta.commands` 是该示例与客户端之间的提示约定。

```json
{
  "abi": "room-json/v1", "kind": "step", "state": "vec2i/v1",
  "input": "command/v1", "output": "vec2i/v1", "preview": true,
  "meta": {"commands": ["/swap", "/negate"]}
}
```

执行入口接收紧密拼接的两段 JSON，`option` 是第一段候选状态的字节数。以 `[2,3]"/swap"` 为例，输入总长为 12，`option = 5`。组件写回 `{"payload":[3,2]}`，省略 `next`，后续的 `store` 返回候选状态。房间仅在正式提交且全部步骤成功时写入该状态，预览或任一步拒绝都会丢弃整次操作的状态变更。

## 实现假设与交互样例

当前宿主每次调用使用独立实例，缓冲区上限为 16 KiB。本例的静态数组只适用于单次分配，不能当作通用分配器。它只识别当前宿主传入的紧凑十进制整数对和直接编码的命令字符串，坐标分量限于 ±1000000。若接入其他 JSON 编码器，需核对空白、转义和数字表示，或改用完整 JSON 解析器。

启动 `gwu-wasm-room stdio 房间目录 lab 60000` 后逐行发送，每次等到回复再继续。

```jsonl
{"type":"join","room":"lab"}
{"type":"submit","action":"set","payload":[2,3]}
{"type":"preview","action":"run","payload":"/negate"}
{"type":"submit","action":"run","payload":"/unknown"}
{"type":"submit","action":"run","payload":"/swap"}
```

若期间没有经过定时更新，预览和最后一次提交分别收到下列回复。中间的未知命令会收到带 `reason` 的 `rejected`，诊断文案可由组件和宿主补充。

```jsonl
{"type":"preview","action":"run","payload":[-2,-3]}
{"type":"accepted","room":"lab","id":2,"action":"run","payload":[3,2]}
```
