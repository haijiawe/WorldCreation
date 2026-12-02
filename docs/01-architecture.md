# WorldCreation 总体架构

- 状态：工程已可运行（25 个 workspace 成员、15 个产品 crate、53 个出货系统、`SchemaVersion` 40、`GeneratorVersion` 4）；2026-11-25 起进入核心重写，批次与当前进度见 `docs/13-world-engine-core-rewrite.md`。本文件只保留稳定架构，不记流水账
- 范围：全功能目标架构
- 决策记录：ADR-0001 / ADR-0002 / ADR-0003

## 1. 硬约束与默认假设

### 已确认

1. 全部现有主要能力都进入目标范围。
2. 旧存档、旧 seed、旧目录不兼容，不迁移。
3. 选择性能、可靠性和 agent 协作综合最优的技术线，而非沿用旧栈。
4. 人与开发 agent 共用一套清晰目录与验收规则。

### 默认假设（可在 JOB-0001 修订）

1. 首个发布目标是单用户、local-first 的 Windows 桌面应用；核心不依赖 Windows 专有 API。
2. 世界在无网络、无 LLM 时仍可确定性运行；在线模型只是可选增强。
3. 单一活动世界一个写者；多世界通过独立会话扩展，不共享可写实体。
4. 训练是离线工作流，不与在线 tick 抢同一个进程。
5. “全功能”指代码基线中的能力族，不承诺逐字段复制旧 UI 和旧内部格式。

## 2. 技术栈与职责

| 技术 | 用于 | 不用于 |
|---|---|---|
| Rust stable | 领域、生成、模拟、AI/Agent、存储、应用 API | 页面视觉组件 |
| Tauri 2 | 桌面窗口、能力权限、命令/事件、sidecar 监督 | 世界规则实现 |
| React + TypeScript + Vite | Studio 页面、编辑器、星图、监控与可视化 | 权威世界状态、同步 tick |
| SQLite | 世界目录、提交指针、事件/输入元数据、查询投影 | 每 tick 全量实体 UPDATE |
| llama-server | GGUF 文本推理、流式、结构化输出、批处理 | 世界裁决、长期业务记忆 |
| Python + uv | 训练、LoRA、评估、数据构建 | 在线模拟、桌面后端 |
| Criterion / proptest / Vitest / Playwright | 各自层级的基准、性质与交互验证 | 相互替代 |

依赖版本在 JOB-0001 通过官方当前文档和实际工具链锁定；蓝图不虚构精确版本。

## 3. 进程与部署拓扑

```text
┌──────────────────────────── Studio 桌面进程 ────────────────────────────┐
│                                                                        │
│  React WebView                 Tauri host / Rust composition root       │
│  ├─ 页面与编辑器               ├─ 权限与命令/事件桥                     │
│  ├─ 只读投影缓存               ├─ WorldSession（专属模拟线程）          │
│  └─ 临时 UI 状态               ├─ AI scheduler（异步，不进 tick）       │
│         ▲                      ├─ Agent Runtime                        │
│         │ commands / DTO       ├─ Snapshot committer                   │
│         ▼ events / deltas      └─ SQLite + snapshot files              │
│                                                                        │
└────────────────────────────────────┬───────────────────────────────────┘
                                     │ loopback HTTP / supervised process
                                     ▼
                           llama-server sidecar

离线、独立、经授权的数据导出 → Python training/evaluation → 模型制品登记
```

- 模拟核心运行在专属线程，不在 WebView 主线程，也不被 Tauri 命令处理器同步占住。
- AI 和 Agent 可以异步运行，但只能通过应用 API 提交 proposal/command。
- 部署仍是模块化单体；只有 llama-server 是必要的独立运行时进程，训练按需启动。
- 未来若增加远程多人服务，复用 crate 新建 server 应用，不提前拆微服务。

### 3.1 异步执行器与时钟归属

这条边界不写清，JOB-0005 会自然长出“领域层自己起线程/自己 await 墙钟”的实现，回放和确定性随之报废。

- **领域层全同步。**`world-domain`、`world-gen`、`world-sim`、`fate-engine` 不做异步、不起线程、不注册定时器、不读墙钟；`world-sim` 只有一条专属模拟线程，从 channel 收 tick 命令与已接受的 proposal，从不 `await`。
- **异步运行环境只有组合根持有。**app-api / Tauri host 创建并持有唯一的异步运行时（Tauri 自带者或显式 Tokio runtime）；`model-client` 与 `agent-runtime` 只提供 `async fn`，由组合根在传入的执行器上驱动，不得自行 `tokio::spawn` 到全局运行时。
- **端口注入替代环境假设。**墙钟与调度经 `ClockPort`（pacer / 单调时钟）与执行器句柄注入，领域与 AI 模块拿到的是端口而非 `std::time`；测试用假时钟即可复现任意节奏。
- **取消与超时不用秒。**模型调用的 deadline 用固定 tick 数表达（见 `09` OPEN-20），取消用 `CancelToken`；超时的 proposal 在下一个 tick 边界被丢弃并记 `STALE_PROPOSAL`，不影响 tick 推进。
- **禁止项**：领域 crate 内出现 `tokio::spawn`、长驻 `std::thread::spawn`、`Instant::now()`/`SystemTime::now()` 进入规则或 RNG；`block_on` 不得出现在 tick 路径上。
- `dependency-rules.json` 目前只约束“能否依赖 tokio/reqwest”这类粗粒度问题，无法表达“能定义 async 但不能自建运行时”；本节在边界检查能表达之前是权威，JOB-0001 落地时补一条自定义检查（禁止 `crates/world-*/src` 出现 `tokio::spawn`/`Runtime::new`）。

## 4. 模块边界与数据写权限

| 模块 | 拥有的数据/职责 | 可以写 | 不可以做 |
|---|---|---|---|
| `world-domain` | ID、值对象、单位、世界 schema、不变量 | 无 IO 的纯数据构造 | 网络、DB、UI、系统时钟 |
| `world-content` | 内容包清单、原型预设、命名与生物圈数据的只读视图 | 编译期内联的只读数据 | 运行时文件/网络 IO、目录扫描、UI |
| `world-gen` | 宇宙/世界/物种/文明的确定性生成 | 新世界的不可变初始状态 | 读取活动世界、调用 LLM |
| `world-sim` | 活动 WorldState、tick、系统、裁决、事件 | 唯一写 WorldState | 直接 HTTP、SQL、LLM、React、时钟、文件 IO |
| `model-client` | 通用 ModelPort、llama-server HTTP adapter、健康/usage/取消 | 模型调用协议与连接状态 | 世界规则、Prompt 业务上下文、世界数据库 |
| `world-ai` | being 认知、提示上下文、AI proposal | AI 队列与自身临时上下文 | 直接改 WorldState、直接开世界 DB |
| `agent-runtime` | 计划、任务、技能、工具、审批、trace、记忆 | run/session/trace 的 SQLite（`<data_dir>/agent/agent.sqlite`，**owner 是 `world-store`**；runtime 本身 `io_free`） | 绕过 app-api 写世界、打开 world 表、直接持 SQLite 句柄 |
| `fate-engine` | 命理、易卦、天文映射与解释规则 | 纯计算结果 | 写 UI store 或活动世界 |
| `world-store` | 快照对象、SQLite、迁移、恢复 | 已授权世界的持久化记录 | 运行业务 tick、反向依赖 world-sim |
| `app-api` | 用例、命令校验、会话组合、投影查询、**存档目录索引与会话持有** | 调用各端口，不复制规则；持有 `catalog.rs`（`SaveIndexCatalog`）与 `workspace.rs`（唯一打开的 `WorldSession` 及其专用线程） | 被领域层反向依赖 |
| `apps/studio/src-tauri`（`studio-host`） | 窗口、权限、进程监督、命令/事件适配 | Tauri 会话状态 | 直接读写世界内部状态；**依赖 `world-*` 任一 crate**（JOB-0004 收口时发现曾违规，已把目录索引与会话持有移入 `app-api`，`cargo tree --depth 1` 现在只剩 `app-api`） |
| `apps/studio/src`（`studio-ui`） | 页面、投影缓存、临时 UI 状态 | 本地 UI 状态 | 世界规则、SQL、模型直连 |
| `services/training` | 数据集、训练 run、评估报告 | 自己的制品目录 | 在线世界写库 |
| `sidecars/llama`（`llama-sidecar`） | 第三方进程配置与健康状态 | 自身进程资源 | 持有世界不变量 |
| `tools/dev`（`dev-tools`） | 生成、检查、构建编排、开发 agent | 仓库工具产物 | 产品运行时数据 |

### 依赖方向

```text
Stable leaves:
  world-domain
  world-rng
  world-math
  model-client              # 通用 ModelPort，不含世界规则

Domain modules:
  world-content    -> world-domain
  world-gen        -> world-domain, world-content, world-math, world-rng
  world-sim        -> world-domain, world-rng, world-math, world-store
  fate-engine      -> world-domain
  world-ai         -> world-domain, world-rng, world-math, model-client
  agent-runtime    -> world-domain, model-client
  world-store      -> world-domain, world-rng, world-math

Composition:
  app-api -> all domain modules + world-store + model-client
  Tauri host -> app-api
  React -> generated contracts only
```

实际允许边以 `dependency-rules.json` 为准。组合根可以依赖多个模块，领域模块不得依赖组合根。`world-ai` 与 `agent-runtime` 只共享通用模型协议，不共享业务会话、可变世界状态或数据库连接。

`world-store` 不反向依赖 `world-sim`。JOB-0004 曾把 `world-sim` 写进 `world-store` 的 allowed，与 `world-sim → world-store` 构成 cargo 不允许的依赖环，已移除；理由与替代路径见 `02` §4.1。

### 4.1 `world-sim` 的客户端边界（JOB-0004）

- **不读时钟、不做 IO/网络/数据库。**`world-sim` 只吃 tick 命令、已接受的输入和不可变的生成产物；`Instant::now`/`SystemTime::now`、sleep、`tokio` 与 SQL 在 `dependency-rules.json` 的 deterministic-scan 里是红线，机器检查而不是口头约定。
- **`WorldOutput → WorldState` 的转换只发生在 `app-api`。**它是唯一同时依赖 `world-gen` 与 `world-sim` 的 crate；`world-sim` 不依赖 `world-gen`、也不依赖 `world-content`，所以模拟内核看不到生成器与内容包的类型。
- **`climate_code: u8` 是 0..=14 的序数，不是枚举名。**它必须与 `assets/content/rules/biosphere.json` 的 `climate_codes` **顺序**一致；映射责任在 `app-api`，`world-sim` 只存这个整数，不做按名查找。

## 5. 固定 Tick 与并行提交

### 5.1 时间

- `WorldTime` 是整数 tick；一个活跃世界的逻辑量子固定，例如 1 游戏小时，具体值由世界规则在创建时固化。
- 墙钟 pacer 计算应执行的 tick 数，调速只改变执行频率。
- 不允许变速时把“每 tick 1 小时”改成“每 tick 100 小时”；那会得到另一段历史。
- 机器跑不动时，世界落后墙钟并报告 backpressure；不得跳过未执行的 tick。
- 非焦点星球的粗粒度推进是另一个显式 LOD 模型，不与活跃世界的逐 tick 语义混淆。

### 5.2 系统 stage

```text
Input validation
  → Sense / derive
  → Local decisions
  → Nature / economy / society systems
  → Accepted proposal application
  → Commit change buffers
  → Emit facts + projection changes
  → Snapshot / input-log boundary
```

每个系统声明：`id`、`stage`、`reads`、`writes`、`cadence`、`version`、`parallel_safe`（`SystemMetaDescriptor`，见 `05` §4.1）。

- 同 stage 可并行读取状态，但不能直接写共享状态。
- 每个系统写自己的 change buffer，以 `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)` 稳定排序后提交（见 `05` §4.3）。
- `cadence` 用逻辑 tick 表达，不能用 `Date.now`。
- 新增系统必须提供 golden 和 order-independence 测试；不允许把注册顺序当隐式业务规则。

### 5.3 RNG

采用带测试向量的 counter-based RNG：**Philox4x32-10 为默认，JOB-0002 已冻结**；`Threefry4x32-20` 仅作对比/回退参考，不是默认（契约见 `05` §5.1）。每次抽取由以下键派生：

```text
(world_seed, system_id, entity_id, tick, purpose_id, draw_index)
```

增加一个系统的随机调用不会改变另一个系统的序列。世界生成也使用实体/星球派生键，使并行生成与顺序生成结果一致。

## 6. AI 与 Agent 闭环

### 6.1 世界 AI

```text
World snapshot at tick N
  → 构建受限上下文（不含秘密、不含无关全量世界）
  → AI queue（预算、去重、容量、超时）
  → ModelPort.complete/stream
  → schema 校验 proposal
  → 在 tick M > N 检查 context_hash 和不变量
  → 接受 / 拒绝 / 标记 stale
  → 接受的 proposal 作为回放输入固化
```

- 每个 proposal 有 `proposal_id`、`world_id`、`base_tick`、`subject_id`、`kind`、`context_hash`、`expires_at_tick`。
- 同一 `proposal_id` 只能落地一次；过期或上下文已变的结果不能悄悄覆盖新现实。
- 离线时走本地行为与模板降级，并在状态中明确显示“模型不可用”，不能伪装成模型输出。
- 回放直接注入已接受 proposal，不访问网络。

### 6.2 Agent Runtime

- run/session、plan、tool call、approval、budget、trace 属于 Agent Runtime 自有存储。
- 世界工具只获得 `app-api` 的窄接口，不获得 Rust WorldState 引用或 SQLite 写连接。
- MCP 和外部技能是独立进程能力，默认拒绝文件系统和网络，按 capability 开启。
- 多 Agent 并行不能并行写同一世界；写入仍经命令序列化和幂等检查。

### 6.3 模型与训练

- `model-client` 是所有模型调用的唯一协议入口；`world-ai` 与 `agent-runtime` 只依赖该端口，不各自实现 HTTP/提示词传输。
- 模型服务只有一个监督入口：start/stop/health/restart/model switch。
- 全仓只有一个 SQLite 持有者：`world-store`。它同时拥有 `<world_dir>/world.sqlite` 与 `<data_dir>/agent/agent.sqlite`（JOB-0061 把后者的 owner 从 `agent-runtime` 移过来——runtime 是 `io_free`，结构上就打不开库）。Agent Runtime 的 run/session/trace 由 `app-api` 经端口落到那张库，runtime 自身对 `worlds/saves/input_segments` 无权限。
- 训练输入是显式版本化数据集，训练输出是不可变模型制品 + 指标 + 来源哈希。
- 新模型先登记、评估，再由用户切换；训练完成不得自动替换正在运行的世界模型。

## 7. 存储、存档与投影

### 7.1 三类数据分开

| 类型 | 内容 | 存储 |
|---|---|---|
| 权威状态 | 世界实体、规则、tick、已接受事实 | Rust WorldState + 不可变快照 |
| 回放输入 | 外部 command、接受的 proposal、管理操作 | 顺序输入段 + SQLite 索引 |
| 查询投影 | 页面列表、时间线、统计、搜索索引 | SQLite 表，可重建 |

世界事件是已发生事实，可供通知、审计和时间线使用；它不是 UI 自行修改世界的通道。

### 7.2 提交流程

- snapshot 内容寻址、带 schema/generator/system 版本和 checksum。
- 先完整写 snapshot，再事务提交 SQLite 指针；保存确认只发生在事务成功后。
- 快照生成可与下一 tick 并行，但必须基于不可变状态或 COW，不能读取正在变化的半成品。
- 启动时验证 snapshot + 输入段连续性；损坏时回到上一已验证提交并明确告警。
- 自动保存、命名存档、导出是三个不同用例，不共享隐式 localStorage 键。

### 7.3 UI 投影

- 首屏按页获取 DTO；后续只接收 revision + delta。
- 禁止每 tick 推送整份 WorldState。
- 星图只接收 LOD；聚焦后才加载该星球所需详情。
- 大列表分页/虚拟化；投影可丢失并重建，权威状态不依赖 UI 缓存。

## 8. API 与错误模型

- Rust DTO 是契约源；生成 TypeScript 类型，UI 不手维护第二份字段声明。
- command 返回 `accepted` 不代表“保存完成”；保存是独立用例。
- 所有异步任务返回 `operation_id`，支持状态查询、取消和终态事件。
- 错误采用稳定代码，`crates/app-api/src/error.rs` 的 `ErrorCode` 是唯一来源（JOB-0002 起共 10 个，wire 字符串即枚举名）：`INVALID_ARGUMENT`、`PERMISSION_DENIED`、`STALE_PROPOSAL`、`STALE_REVISION`、`MODEL_UNAVAILABLE`、`BACKPRESSURE`、`SNAPSHOT_CORRUPT`、`SNAPSHOT_VERSION_UNSUPPORTED`、`PROJECTION_PAYLOAD_TOO_LARGE`、`INTERNAL`。新增码必须同时更新生成物与 `packages/contracts` 的冻结断言。
- `STALE_REVISION` 与 `STALE_PROPOSAL` 不是同义词：前者是 `expected_revision` 过期（刷新后按原意图重试即可），后者是 proposal 的 `base_tick`/`context_hash` 已变（重发等于重新决策，属终局）。UI 不得合并成同一提示。
- 领域错误不能用任意字符串匹配；UI 可以本地化 message，但逻辑只看 code。

## 9. 质量属性目标

以下是**新工程验收目标，不是当前实测**。性能数值在 JOB-0004 用参考机器校准；调整必须记录 ADR 或 job 决策。

| 场景 | 初始目标 |
|---|---|
| D1 确定性 | 同构建 + 同快照 + 同输入日志，重复 20 次 snapshot hash 完全一致；Windows/Linux CI 一致 |
| C1 活跃世界 | 10,000 轻量 being + 100 高细节 being，持续 10 tick/s ≥10 分钟（≥6,000 tick），单 tick **P99 ≤ 40 ms、P99.9 ≤ 80 ms**，期间 backpressure 事件 0；LLM 不参与同步计时 |
| C2 宇宙索引 | 100,000 星球 L0：索引常驻 ≤1 GB；星图平移/缩放 P95 ≤100 ms、首帧 ≤300 ms；聚焦切换 ≤200 ms。1,000,000 星球只要求可生成且 LOD 可浏览（生成 ≥5,000 星球/s；索引 ≤6 GB 或显式声明降级为流式） |
| C3 长时运行 | 参考负载连续 72 小时：RSS 增长率 ≤0.5 %/h 且无单调上升；WebView2 与 sidecar 进程内存单列统计；队列、日志和事件均有明确保留策略 |
| S1 保存恢复 | 在写文件、rename、DB commit 各阶段杀进程，均能恢复到最后完整提交，无“成功但丢档” |
| A1 AI 隔离 | 模型离线、超时、坏 JSON、重复返回、队列满均不阻塞 tick，回放不请求网络 |
| U1 UI 响应 | C1/C2 后台负载下，除模型生成和显式大导出外，普通操作 P95 < 100 ms |
| P1 快照吞吐 | 1 GB 快照保存（序列化+压缩+fsync）≤3 s；保存可后台执行且不阻塞 tick |
| P2 加载 | 1 GB 快照 `load_world` ≤5 s 到 Ready；冷启动 ≤8 s |
| P3 回放 | 无 UI 投影时回放 ≥100 tick/s（10× 实时） |
| P4 内存 | 轻量 being 常驻 ≤2 KB/个；高细节 being ≤200 KB/个 |
| P5 模型 | 默认 GGUF 可在 8 GB VRAM 加载；上下文 ≤8k token；单 proposal 生成 P95 ≤2 s（本地 GPU） |
| P6 事件日志 | 单世界事件日志 ≤20 MB/游戏年，或给出 per-tick 均值与保留窗口 |

参考机器必须记录 CPU、内存、GPU、OS、构建 profile、输入种子、数据规模、预热和原始结果。CI 不用共享机器的绝对耗时作假红线；性能门禁在固定环境运行并保留趋势。

### 9.1 预算、编码与传输的权威来源

上表数值门禁与 `10-performance-budgets-and-transport.md` 绑定：该文件给出每游戏小时算力预算、快照编码、投影传输编码和指标样本量。调整任何数字必须同时改两处并记录 job 决策，不能只改代码常量。

下表给出跨 crate 确定性基线；它是 RNG、math、id 与快照字节同时被钉住的唯一来源，`just verify` 会运行它。

| 权威来源 | 覆盖内容 |
|---|---|
| `tests/kernel-vectors/golden/kernel-vectors.txt`（`just kernel-vectors` 校验） | 50 条向量：RNG 分组函数与派生键、libm 包装位型、Q20 量化、实体 id 布局与分配器序列、两个 envelope 的 canonical JSON 及 blake3、快照容器字节 |
| `tests/world-golden/golden/world-golden.txt`（`just world-golden` 校验） | 234 条向量：11 archetype × 3 seed 的 `WorldOutput` 字节指纹与各层摘要、内容包 `content_hash` 指纹。它把「确定性」从类型层推进到生成结果层，是 `D1` 在生成链路上的证据 |

## 10. 安全与可观测性

- Tauri capability 最小授权，UI 无任意 shell/文件权限。
- sidecar 仅 loopback；模型和插件路径限制在登记目录。
- 凭据由系统安全存储或服务端持有，不进入世界快照、prompt 日志或 trace 明文。
- 每个 tick、command、proposal、save、model call 有 correlation ID。
- 指标至少包括 tick duration、queue depth、backpressure、snapshot commit、AI latency/failure、IPC payload bytes。
- 失败可见；任何“降级”都必须有状态与统计，不能只写一条 debug 日志。

## 11. 实现契约入口

- 基础类型、System/tick、command/proposal/event、快照与回放细节：`05-domain-runtime-contracts.md`。
- 全功能 CAP 追踪与旧代码入口覆盖：`06-feature-matrix.md`。
- UI 路由、投影和 E2E：`07-studio-ui-and-projection.md`。
- 能力权限、不可信输入、工具审批：`08-security-capabilities.md`。
- 未定边界及默认：`09-open-decisions.md`。
- 算力预算、快照/投影编码、确定性数学与 Windows I/O：`10-performance-budgets-and-transport.md`。

## 12. 演进规则

- 先优化数据布局和减少传输，再增加并行，再考虑原生推理绑定或 GPU。编码格式（快照与投影）属于不可逆边界，只在 JOB-0002 冻结一次，之后靠版本迁移演进。
- 只有可独立部署/扩容的真实需求出现时，才把某个 app-api 用例拆成服务。
- 只有跨版本兼容测试证明安全时才升级快照、生成器和系统语义版本。
- 改架构边界必须改 ADR、dependency rules 和对应适应度测试，不能只改 import。
