# 同一房间连续两局的验收

[当前路线](../roadmap.md) · [房间生命周期](../design/01-framework.md) · [局内规则](../design/04-ruleset.md) · [消息顺序](../specs/protocol.md#多连接与主动通知)

**本机房间与连接层已通过。** 两位参与者在同一进程、同一房间和同一对连接上完成等待、调参、开局、操作、结算和重开。局号、阶段、人数要求和计分全部由[测试 Core](../../experiments/wasm-room/tests/match/core.json) 及其选择的 Wasm 组件定义。`Local Room` 仍是独立的绘图入口。图形界面上的完整对局尚未验收。

## 如何复现

在仓库根目录执行以下命令。两组都需要 [Wasm 工具链](../../experiments/wasm-room/README.md#本地构建与运行)和本机回环端口。第二组还需要 Python 3.11+ 和 Godot。

```sh
./experiments/wasm-room/build-guests.sh
cargo test --manifest-path experiments/Cargo.toml --locked --release -p gwu-wasm-room --test matches --test parameters --test abi
```

```sh
python3 tools/check-isolation.py --godot
```

- [逐拍测试](../../experiments/wasm-room/tests/matches.rs) 通过 `Shared` 的请求解码与逐连接输出队列执行。测试控制每一拍，核对房间状态、提交编号和两端实际读到的回执、通知、清单与更新。
- 同一测试文件的 `reconnect_over_tcp_receives_a_snapshot_before_resumed_updates` 通过 `TcpRoom` 断开并换接真实套接字。B 重接后的第一条消息必须是带暂停快照的入房清单，随后恢复和结算更新须与 A 收到的完全一致。
- [双连接测试](../../client/godot/tests/rounds.gd) 从导出的离线锁与九个实际使用的 Wasm 启动[测试宿主](../../experiments/wasm-room/examples/pair.rs)。同一无界面 Godot 进程用两条独立 TCP 连接读写。收到最后的结算后，关闭连接并核对宿主最终状态。成功标记为 `GWU_SHARED_LINK_OK round/v1 rounds first`。

## 测试房间的约定

宿主按连接顺序指定 A 为 `first`、B 为 `second`。A 是初始房主。只有房主能在第一局开始前调参、在等待或结算后开局。开局请求带上最后看到的局号，成功后进入下一局的 `Ready`。任一参与者可在这个阶段提交一次带当前局号的位移。开局和位移都要求恰有两人已加入，正式提交还要求两端的消息都能入队。

[推进任务](../../experiments/wasm-room/tests/match/AdvanceRound.hs) 每拍移动一次。第三次移动后调用[独立计分组件](../../experiments/wasm-room/tests/match/score.c)，把终点到原点的距离平方写入本局结果。后续拍次保持静默。下一局保留连接、房主和位移规则，清空位置、速度、剩余步数与分数。房间时钟和提交编号各自递增。

## 两局记录

下表中的绝对拍号来自逐拍测试。真实 TCP 测试的首拍取决于连接和提交时机，要求两端看到的拍号一致、每局三拍连续且跨局不倒退。

| 操作 | 提交编号 | 两端与宿主的核对结果 |
|---|---|---|
| A 加入，B 只连接，随后 B 加入 | 无 | 第 1、2 拍的已加入人数依次为 1、2。等待时拒绝移动，B 加入前不收广播，A 不能提前开局 |
| B 越权改上限，A 预览并正式将上限从 9 改为 3 | 1 | 只有正式提交生效。A 收回执，B 收通知，随后各收一份更新清单 |
| A 开第 1 局，B 提交 `(4,0)` 后改为 `(3,0)` | 2、3 | 重复开局、旧局号和越界请求均被拒绝。第 3 至 5 拍依次到达 `(3,0)`、`(6,0)`、`(9,0)`，结算 81 分 |
| 额外推进两拍，尝试迟到操作 | 无 | 第 6、7 拍无重复结算，旧开局请求不能触发下一局 |
| A 开第 2 局，B 提交 `(-2,1)` | 4、5 | 回到原点，上限仍为 3。第 8 至 10 拍到达 `(-6,3)`，结算 45 分。第 11、12 拍静默 |
| 断开并关闭房间，以原名创建新房间 | 新房从 1 开始 | 旧句柄失效，新房时钟为 0，初值与队列独立。对照房间未受影响 |

## 拒绝、重接与替换

- [投递预算测试](../../experiments/wasm-room/tests/parameters.rs) 按实际编码计算回执、通知和两份清单的总长度。预算少一个字节时整步失败，减少收件人后重试仍从编号 1 开始。
- [快照上限测试](../../experiments/wasm-room/tests/abi/clock.rs) 让一次小更新导致入房清单增长一个字节。超限时整拍回滚，新人仍能取得旧值。预算刚好足够时事件只发一次，新人取得新值。
- 等待时替换同名连接，旧连接的待发消息与迟到的断开均不影响新连接。进行中断开 B，下一拍 A 看到 `Paused` 与已加入人数 1。B 重新连接并加入后先读到暂停快照，下一拍双方恢复为 `Running`。暂停和恢复两拍都不移动。
- 第 3 拍准备结算后，排在后面的测试任务故意返回非法结果。连续失败两次，时钟仍为 2，位置仍为 `(6,0)`，两端均无待发结果。B 断开后重试第 3 拍进入暂停，重接恢复后只结算一次。
- 只替换任务的私有 `score` 绑定，旧房间沿用 C 组件，新房间改用 [Haskell 组件](../../experiments/wasm-room/tests/match/Manhattan.hs)。删除临时源目录并释放编译缓存后，两间房都到达 `(-6,3)`，分别得到 45 和 9。两边的动作清单相同，玩家不能直接调用计分组件。

## 验证边界

入房和规则刷新时，`start.meta.snapshot` 携带指名公开的 `flight` 状态，`configure.meta.parameters` 携带当前规则。之后通过回执、通知和 `update` 得知变化。重连取最近一次提交的状态，旧连接积压的消息不会补发。

本实验只用[每拍采样的已加入人数](../../experiments/wasm-room/README.md#每拍输入与入房快照)判断是否暂停。`online` 记录组件上次提交的观察值。两拍之间离开又返回，或同人数替换成员，单靠人数无法识别。身份认证、固定席位、离线补发和真实玩家的图形交互仍需单独验证。按终点计分也未覆盖 [ADR 0005](../decisions/0005-declarative-core.md) 中按发射身份对多次命中去重的情形。
