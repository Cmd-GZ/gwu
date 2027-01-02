# GWU 开发路线

[项目首页](../README.md) · [设计总览与决策索引](design/00-overview.md) · [开发约定](../AGENTS.md)

## 当前阶段目标

当前优先将 `Framework` 与具体玩法模块彻底解耦。最小验收沿用 [架构备忘录](notes/gwu-architecture.md) 中的向量实验：移除全部具体 `Core`、客户端、表达式解析与数值实现后，剩余公共层仍能让测试装配一个仅接收二维向量、且在无新输入时也能按时钟演化的房间；向该房间新增命令功能时，只需调整装配声明与对应模块实现，不必改动公共层。

该解耦目标优先于默认解析器/求值器选型、玩法扩展与客户端新特性。原生数学库、Wasm 桥接与本地绘图暂时作为可选对照保留。完整对局需要单独定义端到端验收场景，仅能提交并绘制单条曲线只覆盖其中一小段链路。

## 已验证的架构检查项

从提交 `2049ac6` 的单房间入口向下游追溯依赖，暴露出早期原型的结构性耦合：旧版 `Core` 必须声明表达式模式，注册表将所有模块强行归类为解析器、求值器或函数包，房间绑定写死了文本提交，客户端协议也硬性要求返回轨迹。即便移除了固定地图，这些耦合依然存在。

完成重构后，各项解耦要求与当前可复核证据如下：

| 检查项 | 当前实现与验证证据 |
|---|---|
| 公共层独立构建 | 根 [Cargo.toml](../Cargo.toml) 仅声明三个公共 crate。[隔离检查脚本](../tools/check-isolation.py) 在临时目录重建，检查 GWU 内部依赖方向，覆盖可选依赖、构建依赖与测试依赖。`Framework` 与 `Protocol` 相互独立，`RoomServer` 同时依赖两者。此项检查不审计第三方库。 |
| 模块跨用途复用 | [注册表装配](../crates/framework/src/registry.rs) 仅依据模块标识、默认槽位、触发方式、输入输出格式与预览标志校验组合。[组合测试](../crates/framework/tests/composition.rs) 覆盖默认项替换、不兼容中间格式拒绝及后续步骤失败回滚。 |
| 状态归属与整步提交 | [房间实例](../crates/framework/src/room.rs) 独占提交编号序列与逻辑时钟，模块仅返回候选状态。[生命周期测试](../crates/framework/tests/lifecycle.rs) 覆盖实例回收、初始化失败、预览隔离、规则更新、静默推进与整步回滚。 |
| 无玩家输入时的自主推进 | [宿主驱动器](../crates/roomserver/src/driver.rs) 维护独立定时循环。[向量房间测试](../crates/roomserver/tests/vectors.rs) 验证提交一次后保持连接且无新输入、关闭全部玩家动作、断连后继续推进、重新加入及双房间隔离。 |
| 内置逻辑提取与跨语言替换 | 向量测试分别以内置 `/swap` 与拆分后的两步组合运行同一套消息；客户端仅见公开动作 `run`，无法直接调用内部依赖。[跨语言替换测试](../experiments/wasm-room/tests/substitution.rs) 使用相同请求序列核对原生 Rust 与 Wasm 实现的回复、状态、时钟与编号（拒绝时允许 Wasm 诊断附带模块位置前缀）。 |
| 单动作多字段输入 | [结构化输入测试](../crates/roomserver/tests/structured_input.rs) 按动作元数据构造多字段载荷，处理器统一校验坐标轴与位移并从房间读取权威起点；预览与提交走同一处理路径。 |
| 多控件共用协议与收发隔离 | [投递测试](../crates/roomserver/tests/delivery.rs) 按刷新后的公开格式解码预览和回执，覆盖内置与独立发包实现。[Godot 管道测试](../client/godot/tests/room_link.gd) 通过同一入口向真实 Wasm 房间提交向量、文本及多字段对象，另用原始 JSON 行检查极小数和错误响应。 |
| 多玩家共享一间房 | [TCP 回环测试](../experiments/wasm-room/tests/network.rs) 用四条连接分别核对队内通知、单发和全房广播，另覆盖半行输入、旧句柄失效、同名重接、定时广播超额后的断连清理和无人在线时的推进。[调度测试](../crates/roomserver/tests/tcp.rs) 和[限额测试](../crates/roomserver/tests/limits.rs) 区分未获写出机会的连接与真正的积压，覆盖同轮多批和空房超长事件。 |
| 局内授权与规则生效 | [权限测试](../crates/roomserver/tests/permissions.rs) 验证不同房间身份、命令与设置共用策略及整项拒绝。[Wasm 策略测试](../experiments/wasm-room/tests/routing.rs) 验证房主交接、私有通知、旧入口拒绝绕过和锁定恢复。[异常样本](../experiments/wasm-room/tests/abi/policies.rs) 检查策略及子调用不能写入状态或更改宿主限额。 |
| 带参数的规则变更 | [框架测试](../crates/framework/tests/parameters.rs) 验证参数与动作子集可分别变更或一起提交。[真实组件测试](../experiments/wasm-room/tests/parameters.rs) 和[受控客体测试](../experiments/wasm-room/tests/abi/parameters.rs) 覆盖权限、整组校验、只读字段、候选值投递和失败回滚。 |
| 更换多人房间策略 | [双连接测试](../client/godot/tests/shared_link.gd) 用同一测试宿主和 Godot 连接层，验证 Haskell 房主策略、离线锁中的不同收件范围、[独立 C 策略](../experiments/wasm-room/standalone/one_change.c)和[参数变化](../experiments/wasm-room/tests/parameters.json)。客户端仍按原协议处理通知、清单刷新和过期提交。 |
| [同一房间连续两局](experiments/match-acceptance.md) | [逐拍和 TCP 测试](../experiments/wasm-room/tests/matches.rs)验证断线暂停、重接快照、结算回滚、同名新房间隔离和私有计分组件替换。[Godot 双连接](../client/godot/tests/rounds.gd)从离线锁开房，两局沿用同一房间时钟和操作编号，局号与结算由测试组件管理。 |
| 按字段限定状态访问 | [Wasm 装配测试](../experiments/wasm-room/tests/bundles.rs) 将同一份模块二进制分别绑定至两个不同状态字段，同时验证无状态输入组件在三种不同状态声明的房间中复用。[ABI 异常测试](../experiments/wasm-room/tests/abi.rs) 验证拒绝越权写入与跨字段整体回滚。 |
| 脱离表达式的跨语言装配 | [独立组件实验](../experiments/wasm-room/standalone/README.md) 仅用现有宿主和示例包验证 C 版命令替换。[双连接测试](../client/godot/tests/shared_link.gd) 在同一客户端上分别使用 Haskell 的 `/swap` 和替换后新增的 `/negate`。[字节流测试](../experiments/wasm-host/tests/byte_route.rs) 另行验证非 JSON 数据。 |
| 父组件私有依赖 | [平移测试](../experiments/wasm-room/tests/private_calls.rs) 让 Haskell 父组件按位移决定调用哪份 C 实现、是否跳过或复用某个绑定。子组件失败、父组件恢复后拒绝或另一个状态字段碰巧同值时均保持整步回滚。 |
| 文件变更隔离与代码回收 | [装配测试](../experiments/wasm-room/tests/bundles.rs) 覆盖新旧房间隔离、默认项升级、缺件报错与缓存命中复核。[锁更新测试](../experiments/wasm-room/tests/locks.rs) 检查更新失败保留旧锁和大小边界。[离线复原](../experiments/wasm-room/tests/private_calls.rs) 移走源文件，另启进程凭实际选中的 Wasm 与展开后的锁开房。活动房间持有的私有依赖不会被手动回收。 |

在仓库根目录执行 `python3 tools/check-isolation.py` 独立复核公共三包。`--wasm` 加入跨语言房间和本机回环测试。`--godot` 还会在不含绘图与桥接代码的临时项目内核对客户端。具体环境和命令见[项目首页](../README.md)。完整对局、移动端真机和远端部署需分别验收。

## 保留作为对照的实验

- [原生表达式库](../experiments/expressions/src/lib.rs)：管理词表、解析与求值管线的绑定，`Pipelines` 仅返回求值结果；房间准入、提交编号与时钟统一交由公共层负责。
- [本地绘图装配](../experiments/local/src/local.rs)：将普通实函数、复数位移场与复数速度场挂载至单一 `Local Room`；[终端客户端](experiments/local-rooms.md) 与 [Godot 客户端](experiments/graphical-client.md) 目前仅验证同步绘图请求，不消费房间主动事件流。
- [多配置数学测试](../experiments/local/tests/rounds.rs) 与 [历史轨迹对照](../experiments/wasm-expressions/tests/trajectory_parity.rs)：前者保留原双房间配置下的不同起点、词表、模式与解析参照值，后者用于在固定地图上对拍浮点误差与碰撞行为；两者仅作测试夹具，不作为默认启动房间。
- [Wasm 实数词表实验](../experiments/wasm-expressions/README.md)：保留本地清单、默认项展开、SHA-256 摘要校验与原生数值对拍；其表达式清单格式仅服务于该实验，通用 `Core` 清单格式与正式 ABI 均待后续定稿。

## 后续推进顺序

1. **讨论显示协议的具体表示。** [两局验收](experiments/match-acceptance.md)已覆盖本机宿主和连接层。[显示职责](design/06-display.md)已确定。下一步讨论分层场景、对象标识、控件绑定与按接收者更新的方式，再分别验证实际交互与玩法。[网格细分方案](notes/gwu-architecture.md#网格细分与数据供给)仍待比较。测试房间的字段名、阶段和人数限制不能成为客户端或公共层的约定。通用参数格式、正式 ABI 和分仓方式仍待定。
2. **区分本地验证与对外托管。** [本机测量](../experiments/wasm-room/README.md#代码缓存与实例复用)支持在同一进程里复用已验证的装配。离线目录另行解决跨进程搬移。下一步可按实际负载判断是否需要磁盘缓存。公开托管还需要独立验证身份来源、执行配额、隔离与失败恢复。
3. **推进正式数学模块与完整对局验收。** 对照完整语法覆盖、错误定位、数值语义及目标设备开销，再敲定正式默认解析器与求值器选型。房间生命周期和图形客户端的可操作性分别验收。

## 原型之后的验证议题

- **模块转接与纯声明式边界**：借助存在真实表示差异的调用方验证 [ADR 0004（显式转接模块）](decisions/0004-adapters.md) 的必要性；借助房间独有计分或局内行为验证 [ADR 0005（纯声明式 Core）](decisions/0005-declarative-core.md) 是否足够表达。两项均保持提案状态。
- **锁定清单与缓存策略**：基于可重复基准测量确定依赖锁定格式、磁盘预编译缓存及代码复用粒度；独立交付的 Wasm 模块与进程内辅助函数可采用不同策略。
- **联机能力与隔离。** 现有回环实验从宿主已确认的身份开始。远端认证、断线补发、大厅房间发现、兼容层及回放需分项验收。上传不可信模块前仍须专项验证运行时隔离与配额。
