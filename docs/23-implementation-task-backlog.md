# 23. 前端/后端实现任务清单

> 状态：可接单（2026-12-03，基线 `d022e82`）。
> 设计依据：[`07`](07-studio-ui-and-projection.md)、[`05`](05-domain-runtime-contracts.md)、[`10`](10-performance-budgets-and-transport.md)、[`04`](04-contracts-and-verification.md)、[`20`](20-current-implementation-map.md)、[`06`](06-feature-matrix.md)。
> 本文不是设计基线。设计文档回答“世界应该怎样”，本文只回答“哪个 agent 在哪个写作用域、按什么依赖、交什么证据”。冲突时以设计文档和当前代码为准，并回写本文。

## 0. 为什么单独一份

`docs/07` 现在是“UI 目标 IA + 投影协议 + 视觉规范 + 页面原则”的混合体；后端契约又分散在 `docs/05`、`docs/10`、`docs/04`。它们各自成立，但没有一张共同的页面到用例的矩阵，导致 agent 接到“做前端”或“做后端”时无法判断边界。

本文把现有设计拆成可派发任务，不重写设计文档，也不把任务塞回 `docs/07`/`docs/05`。一个任务一个 job；任务卡只写边界、契约和验收，实现步骤由接单 agent 在 `contract.md` 里决定。

开工前必须读：

1. [`AGENTS.md`](../AGENTS.md)。
2. 本任务卡“必读”列出的设计文档。
3. 当前 `jobs/<job>/contract.md`（没有就先从 `jobs/_templates/contract.md` 复制）。
4. 相关代码和测试；任务卡里的“现状”是 2026-12-03 的快照，开工前必须用 `git grep` 或测试复核。

## 1. 接单规则

- 一个任务一个 job 目录；不要一个 job 同时改前端和后端，除非任务卡明确写了跨层。
- 先声明 Owned paths / Forbidden paths；发现越界依赖时停止并更新设计，不顺手扩大范围。
- 共享文件一次只能有一个 job 改：`packages/contracts/src/generated/bindings.ts`、`apps/studio/src-tauri/src/lib.rs`、`crates/app-api/src/dto.rs`、`apps/studio/src/App.tsx`。需要时串行。
- 改 DTO/schema/快照/tick 顺序/RNG 的任务，必须在 contract 里写版本、迁移、兼容策略和串行关系；没有 ADR 不得自行改不可逆边界。
- 验收必须记录真实命令、退出码、关键输出；不允许用固定假结果、弱断言或“stub 全绿”替代真实入口。
- 任务卡里的 D 级只表示目标，不表示已经达到；没有真实数据/回放证据不得升级 D3。
- 任务完成后写 `verification.md`，分开记录：已实测、推断、未验证、偏差、剩余风险。

## 2. 当前 as-built（任务卡的事实底）

| 维度 | 当前值 | 权威位置 |
|---|---|---|
| 一级页面 | 6 个：世界、内容包、媒体、星图、审批队列、应用信息 | `apps/studio/src/App.tsx` 的 `PAGES` |
| 世界页分区 | 7 个：此刻、地图、生灵、事件、分层、产出、运维 | `apps/studio/src/pages/world/sections.ts` |
| Tauri IPC | 46 条已注册命令 | `apps/studio/src-tauri/src/lib.rs` 的 `generate_handler!`；`docs/status.json` |
| 投影视图 | 3 个：`world_overview`、`being_list`、`event_feed` | `crates/app-api/src/projection.rs` 的 `ProjectionView` |
| Agent | `AgentDock` 只有 AI 状态和审批；没有聊天、规划、工具调用/回话 IPC | `apps/studio/src/agent/AgentDock.tsx`；`docs/20` §1.1 |
| 规划器 | `PlaceholderPlanner` 永远返回 `PlanError::Placeholder` | `crates/agent-runtime/src/plan.rs` |
| 训练 | 有 Python CLI 与 705 个 pytest，但没有 Tauri 命令/页面；CLI 明确不启动训练进程 | `services/training/worldcreation_training/cli.py`；`docs/20` §3 |
| 设置 | 没有独立设置页；应用信息页 + 世界页 `ops` 承担一部分 | `docs/20` §3 |
| 二进制投影传输 | 规范有 8 MB/32 MB 两档，当前全部 JSON、单次 256 KB、分页 ≤500 行 | `docs/07` §4.4；`docs/10` §3 |
| 未交付 CAP | 5 条：`CAP-007`、`CAP-019`、`CAP-045`、`CAP-098`、`CAP-117` | `docs/06` §1.1 |

## 3. 目标 IA 与实际的冲突（P0）

`docs/07` §2 的目标 IA 有 9 个页面；`apps/studio/src/App.tsx` 实际导航只有 6 个。`docs/20` §3 已经写明“二者需要一个明确取舍”。在任务开工前必须先做 `FE-01`。

| 目标 IA | 当前实际入口 | 现状 | 建议 |
|---|---|---|---|
| Overview | 世界页 `pulse`（此刻） | 已折叠 | 保留折叠，补页面级契约 |
| World | 世界页 `map`/`beings`/`events`/`layers`/`outputs`/`ops` | 已折叠 | 保留 7 分区 |
| Universe | 星图页 | 已交付 | 不新开页面 |
| Beings | 世界页 `beings` | 只有列表，没有详情 | 补详情面板（`FE-04`） |
| Story | 世界页 `events` + `outputs` 的叙事面板 | 部分折叠 | 归入 `FE-04`，不新开一级页 |
| Agent | 常驻 `AgentDock` | 只有状态 + 审批 | 补聊天/规划/轨迹（`FE-03`） |
| Import | 内容包页 + 世界页 `ops` | 部分折叠 | 保留，补契约 |
| Training | 无 | 未建页面 | 新建（`FE-05`） |
| Settings | 应用信息页 + `ops` | 部分折叠 | 新建或明确不建（`FE-01`/`FE-06`） |

**建议默认（可在 `FE-01` 推翻）**：采用“6 个一级页 + 世界页 7 分区 + AgentDock”作为交付面；`docs/07` 的 9 页保留为目标 IA，新增一级页必须先改 IA 文档、导航契约和测试，不得只加一个路由。这样不会为了凑页面数量把已经折叠清楚的入口再拆散。

## 4. 任务总表

| ID | 层 | 任务 | 优先级 | 依赖 | 建议 job 目录 | CAP |
|---|---|---|---|---|---|---|
| BE-01 | 后端/文档 | 页面 → 用例契约矩阵 | P0 | 无 | `jobs/page-api-contract-matrix/` | CAP-002 |
| BE-02 | 后端 | Being 详情投影/命令 | P1 | BE-01 | `jobs/being-detail-projection/` | CAP-077 |
| BE-03 | 后端 | Agent 聊天/会话/流式 IPC | P1 | BE-01 | `jobs/agent-chat-ipc/` | CAP-100 |
| BE-04 | 后端 | 模型规划器与计划执行 | P1 | BE-03 | `jobs/model-backed-planner/` | CAP-101 |
| BE-05 | 后端 | 高风险工具审批闭环 | P1 | BE-03/BE-04 | `jobs/approval-tool-closure/` | CAP-104 |
| BE-06 | 后端 | 训练产物/评估 API | P2 | BE-01 | `jobs/training-artifact-api/` | CAP-112 |
| BE-07 | 后端 | 设置/配置读写 API | P2 | BE-01 | `jobs/settings-config-api/` | CAP-003 |
| BE-08 | 后端 | AI 世界生成提案/确认 | P2 | BE-04 | `jobs/ai-world-generation/` | CAP-098 |
| BE-09 | 后端 | 二进制投影传输 | P3 | ADR | `jobs/projection-binary-transport/` | CAP-002/023 |
| FE-01 | 前端/文档 | 目标 IA 与路由取舍 | P0 | 无 | `jobs/studio-ia-decision/` | CAP-107 |
| FE-02 | 前端 | 共享页面状态/查询层 | P0 | 无 | `jobs/studio-page-contract-layer/` | CAP-002/107 |
| FE-03 | 前端 | AgentDock 聊天/规划/轨迹 | P1 | BE-03/04/05 | `jobs/agent-dock-chat/` | CAP-107 |
| FE-04 | 前端 | Being 详情与 Story 接线 | P1 | BE-02 | `jobs/being-story-detail/` | CAP-077/022 |
| FE-05 | 前端 | 训练页 | P2 | BE-06 | `jobs/training-page/` | CAP-112 |
| FE-06 | 前端 | 设置页 | P2 | BE-07/FE-01 | `jobs/settings-page/` | CAP-003 |
| FE-07 | 前端 | AI 世界生成流程 | P2 | BE-08/FE-01 | `jobs/world-creation-flow/` | CAP-098 |
| FE-08 | 前端/测试 | 逐页 E2E 与契约门禁 | P1 | FE-02 | `jobs/studio-e2e-contract/` | CAP-107 |
| FE-09 | 前端 | 内容包/媒体/审批页契约清理 | P2 | BE-01 | `jobs/studio-page-contract-cleanup/` | CAP-079/096/107 |

## 5. 后端任务

### BE-01 页面 → 用例契约矩阵

- 优先级：P0；建议 job：`jobs/page-api-contract-matrix/`
- 目标：产出一张覆盖 6 个一级页、世界页 7 分区、AgentDock 的矩阵，把每个数据依赖映射到 query/command、DTO、`app-api` 函数、错误码、权限、revision 语义和现有测试。
- 现状：`docs/07` 只有原则；`docs/20` 是 as-built；46 条 IPC 和 3 个投影视图没有统一矩阵。
- 写作用域：新建 `docs/24-page-api-contract-matrix.md`；可改 `docs/07`、`docs/20` 的引用。**只读** `apps/studio/src-tauri/src/lib.rs`、`crates/app-api/**`、`packages/contracts/**`。
- 契约：矩阵每行至少包含：页面/分区 → 用户动作 → query/command 名称 → 请求 DTO → 成功 DTO → 主要错误码 → 权限/审批 → revision/游标语义 → 现有测试/证据。46 条命令必须全部有归属；没有页面的命令标 `unused` 并写原因。
- 验收：矩阵覆盖 46/46 条 IPC、3/3 个投影视图、6/6 个一级页、7/7 个世界分区；`just check-doc-status` 通过；`git diff --check` 为空。不改代码，不改生成物。
- 依赖：无。后续所有任务引用本矩阵；矩阵没覆盖的入口不得开工。
- 非目标：不评价命令命名好坏；不新增命令；不改 DTO。
- CAP：CAP-002。

### BE-02 Being 详情投影/命令

- 优先级：P1；建议 job：`jobs/being-detail-projection/`
- 目标：让 Studio 能按 `being_id + revision` 读取一个 being 的详情，支撑 `FE-04` 的关系、脑、记忆三个懒加载页签。
- 现状：`ProjectionView` 只有 `world_overview`、`being_list`、`event_feed`；`docs/07` §3.3 承诺的 `being_id + revision` 查询没有对应实现。`entity_history` 是历史事件，不是详情。
- 写作用域：`crates/app-api/src/{dto.rs,projection.rs,workspace.rs}`、`apps/studio/src-tauri/src/lib.rs`、`packages/contracts/src/generated/**`、对应测试。
- 契约：优先新增专用命令（例如 `being_detail`），不要把 `being_id` 塞进 `ProjectionRequest` 的游标语义；若选择新增 `ProjectionView`，必须同步 `ProjectionView::ALL`、`parse`、`as_str`、生成 TS 和所有 `match`。详情至少包含身份、出生、当前地点/状态、关系摘要；脑/记忆可以是独立子查询，避免单次载荷过大。
- 验收：真实 Tauri IPC 能打开一个 being 详情；`revision` 过期返回 `STALE_REVISION` 而不是旧数据；世界 A/B 切换不串数据；无该 being 返回稳定错误；`just check-generated`、`just check-boundaries`、`just test` 通过。
- 依赖：BE-01。
- 非目标：不实现完整“脑编辑器”；不新增世界状态字段；不改 `being_list` 既有字段语义。
- CAP：CAP-077。

### BE-03 Agent 聊天/会话/流式 IPC

- 优先级：P1；建议 job：`jobs/agent-chat-ipc/`
- 目标：把 `agent-runtime` 已有的 chat/copilot/session/trace 能力接到 Studio，支持创建会话、发送消息、流式接收、取消和重启后恢复。
- 现状：`agent-runtime` 有 `chat`、`copilot`、`group_chat`、`session`、`trace` 模块；`docs/20` 明确“chat/copilot/group_chat 没有接到 Studio IPC”；`AgentDock` 只有 `ai_status` 和审批。
- 写作用域：`crates/agent-runtime/src/{chat,copilot,session,runtime,trace}.rs`（只在必要处改）、`crates/app-api/src/ai/**`、`apps/studio/src-tauri/src/lib.rs`、`packages/contracts/src/generated/**`、对应测试。
- 契约：一条命令负责发送，事件通道负责流式 chunk/完成/错误；会话必须落在 `agent.sqlite` 或既有 agent 存储，不能打开/写 world 表；每条消息/工具调用带 `session_id`、`run_id`、`correlation_id`；取消只停止后续步骤，已提交的世界 command 不回滚。
- 验收：真实 Tauri 创建会话 → 发送消息 → 收到至少一个流式事件 → 完成；取消后不再产生新 chunk；重启 Studio 能列出会话；模型离线返回显式降级状态而不是空成功；`agent.sqlite` 不碰 world 表。
- 依赖：BE-01。
- 非目标：不实现规划器（BE-04）；不做多 agent 群聊 UI；不把模型 HTTP 客户端写进 `agent-runtime`。
- CAP：CAP-100。

### BE-04 模型规划器与计划执行

- 优先级：P1；建议 job：`jobs/model-backed-planner/`
- 目标：用 `app-api` 的 ModelPort 实现一个真正的 `Planner`，替换生产路径里的 `PlaceholderPlanner`；计划仍然只是建议，必须逐步通过工具门禁。
- 现状：`crates/agent-runtime/src/plan.rs` 的唯一实现是 `PlaceholderPlanner`，永远返回 `PlanError::Placeholder`；`docs/20` 已记为已知未实现。
- 写作用域：`crates/app-api/src/ai/**`、`crates/agent-runtime/src/plan.rs`（仅 trait/验收需要时）、`crates/model-client/**`（仅适配需要时）、对应测试。
- 契约：规划器只接收 `PlanRequest`，不得持有 ACL/预算/审批句柄；模型输出必须过 `accept_plan` 形状校验；模型不可用时返回显式错误/降级，不伪造空计划；回放不得重新请求模型；计划中的工具调用必须走 `AgentRuntime::call_tool` 的既有门禁。
- 验收：真实模型端口（或录制回放）生成计划；未知工具/超过 8 步/超 64 KiB 输入被拒绝；模型离线有稳定错误；同一请求的计划/轨迹可重放；没有绕过 ACL/预算/审批的路径。
- 依赖：BE-03。
- 非目标：不做 prompt 调优；不新增工具；不让规划器直接执行工具。
- CAP：CAP-101、CAP-102、CAP-104。

### BE-05 高风险工具审批闭环

- 优先级：P1；建议 job：`jobs/approval-tool-closure/`
- 目标：把“计划 → 高风险工具调用 → 待审批 → 批准/驳回 → 执行或拒绝 → 审计”接通，确保模型不能靠文字声称已批准。
- 现状：已有 `approval_submit`、`approval_list`、`approval_decide` 三条 IPC；`AgentDock` 能列出并裁决，但没有从聊天/计划发起的完整工具执行路径。
- 写作用域：`crates/app-api/src/{approval.rs,approval_host.rs}`、`crates/agent-runtime/src/{approval.rs,approval_queue.rs}`、`apps/studio/src-tauri/src/lib.rs`、对应测试。
- 契约：高风险工具在审批通过前不得执行；同一 `approval_id` 重复裁决幂等；过期/已裁决的请求返回稳定错误；批准必须带执行上下文（目标、参数摘要、影响范围）；拒绝后不产生世界写入；所有裁决写审计。
- 验收：真实 Tauri 触发一条待审批工具 → 批准后只执行一次 → 审计可查；驳回后零副作用；重复批准/驳回不二次执行；伪造“已批准”文本无效；取消/超时不留下半执行状态。
- 依赖：BE-03、BE-04。
- 非目标：不扩大工具集合；不改 ACL 模型；不做审批 UI（FE-03）。
- CAP：CAP-104。

### BE-06 训练产物/评估 API

- 优先级：P2；建议 job：`jobs/training-artifact-api/`
- 目标：让 Studio 能列出训练数据集、训练配置、评估报告和产物状态；在没有真实训练运行器时明确返回“不可用”，不伪装训练已开始。
- 现状：`services/training` 有 `export`、`plan`、`run --dry-run`、`eval`、`eval-audit`、`report`、`growth-export/verify` 等 CLI；CLI 明确“任何路径都不启动训练进程”；没有 Tauri 命令/页面。
- 写作用域：`crates/app-api/src/training/**`（新建）、`apps/studio/src-tauri/src/lib.rs`、`services/training/**`（仅补 JSON 输出/错误码时）、`packages/contracts/**`、对应测试。
- 契约：命令至少覆盖 `training_plan`、`training_eval`、`training_report`、`training_artifacts`；真实训练启动单独标记为 `TRAINING_RUNTIME_UNAVAILABLE`，由产品决策后再接 worker；Python 进程只读授权导出目录，不连接运行中世界写库；所有路径来自系统文件选择器/显式授权。
- 验收：真实调用 `python -m worldcreation_training eval --json` 能得到结构化结果；无效数据集返回稳定错误；没有训练 runtime 时 UI/API 都显示不可用而不是假进度；`just test-python` 通过。
- 依赖：BE-01。
- 非目标：不实现 GPU/LoRA 训练器；不把 Python 训练写进 Rust tick；不新增 Python/ruff CI（用户已明确“先不搞”）。
- CAP：CAP-112、CAP-080。

### BE-07 设置/配置读写 API

- 优先级：P2；建议 job：`jobs/settings-config-api/`
- 目标：提供主题、语言、数据目录、模型路径、诊断开关等设置的读写与校验，支撑 `FE-06`；敏感值不回显、不落日志。
- 现状：CAP-003 部分；应用信息页与世界页 `ops` 承担一部分；没有统一设置 API。
- 写作用域：`crates/app-api/src/**`（设置模块）、`apps/studio/src-tauri/src/lib.rs`、`packages/contracts/**`、对应测试。
- 契约：读取返回默认值 + 来源（默认/用户/环境）；写入必须校验路径存在/可写、语言在支持列表、主题在 `auto|light|dark`；秘密只返回 `configured: bool`，不返回值；写入原子（tmp + rename）；重启后保持。
- 验收：真实 Tauri 读 → 改主题/数据目录 → 重启仍生效；非法路径被拒绝且旧值不变；日志/错误不出现密钥；`just test` 通过。
- 依赖：BE-01。
- 非目标：不重做应用信息页；不管理模型下载（已有命令）；不引入新的配置框架。
- CAP：CAP-003、CAP-114。

### BE-08 AI 世界生成提案/确认

- 优先级：P2；建议 job：`jobs/ai-world-generation/`
- 目标：实现 `CAP-098` 的后端闭环：模型生成世界 schema 提案 → 预览/校验 → 用户确认 → 创建世界；模型不能直接创建或覆盖世界。
- 现状：`CAP-098` 未交付；`create_world` 已有直接创建命令；没有提案/预览/确认链路。
- 写作用域：`crates/app-api/src/ai/**`、`crates/world-gen/**`（只读/校验接口）、`apps/studio/src-tauri/src/lib.rs`、`packages/contracts/**`、对应测试。
- 契约：提案是 `proposal`，不是世界事实；必须过 schema/规则/预算校验；预览返回将创建的世界摘要与差异；确认时用一次性 token/幂等键创建；取消/过期不产生世界；生成结果持久化为输入事实，回放不重新请求模型。
- 验收：非法提案被拒绝；预览不落盘；确认只创建一次；取消/重复确认无副作用；创建后的世界可打开、可回放；`just check-generated`、`just test` 通过。
- 依赖：BE-04。
- 非目标：不替代 `create_world` 的确定性路径；不做完整世界编辑器（只做提案/预览/确认）。
- CAP：CAP-098、CAP-019。

### BE-09 二进制投影传输

- 优先级：P3（parked）；建议 job：`jobs/projection-binary-transport/`
- 目标：按 `docs/07` §4.4 与 `docs/10` §3 实现 8 MB 批量表格、32 MB 几何/LOD 两档二进制传输，并保留 JSON 小 DTO 档。
- 现状：所有投影走 JSON，单次 256 KB、分页 ≤500 行；列式二进制路径没有代码。
- 写作用域：`packages/contracts/**`、`tools/dev/contracts-gen/**`、`crates/app-api/src/projection.rs`、`apps/studio/src/**`、基准测试。
- 契约：先有 ADR（不可逆边界）；二进制载荷由生成的分片解码器解析，UI 不手写字节偏移；字段增删必须过 `just check-generated`；超限记 `PROJECTION_PAYLOAD_TOO_LARGE` 并降级分页。
- 验收：三档载荷各有基准；10k 行/100k 星球场景不击穿 UI 预算；JSON 回退可用；`just check-generated`、`just test`、性能门禁通过。
- 依赖：ADR；不与 BE-02/BE-03 并行（共享契约生成物）。
- 非目标：不为“以后可能大”提前改所有投影；不引入 3D 引擎。
- CAP：CAP-002、CAP-023。

## 6. 前端任务

### FE-01 目标 IA 与路由取舍

- 优先级：P0；建议 job：`jobs/studio-ia-decision/`
- 目标：在 `docs/07` 的 9 页目标 IA 与 `App.tsx` 的 6 个实际导航之间做一个明确取舍，并把它写进文档/测试；后续页面任务不得各自猜。
- 现状：`docs/07` §2 列 9 页；`App.tsx` 的 `PAGES` 只有 6 项；`docs/20` §3 已指出需要取舍。
- 写作用域：`docs/07`、`docs/20`、`apps/studio/docs/world-page-ia.md`、`apps/studio/src/App.tsx`（仅当决定改路由）、对应测试。
- 契约：产出“目标 IA → 实际入口 → 保留/折叠/新建”的一张表；明确哪些页面永不新建（避免为了凑数拆散已折叠入口）；新增一级页必须同时定义导航、权限入口、空/错/加载态和 E2E。
- 验收：表覆盖 9 个目标 IA；`docs/07`/`docs/20` 不再互相矛盾；`PAGES`/`NAV_PAGES`/testid 断言同步；`just test` 通过。
- 依赖：无；建议与 BE-01 并行，但不要改同一文件（BE-01 只读 App.tsx）。
- 非目标：不在本任务实现新页面；不改视觉规范。
- CAP：CAP-107。

### FE-02 共享页面状态/查询层

- 优先级：P0；建议 job：`jobs/studio-page-contract-layer/`
- 目标：把 `loading/empty/ready/error/backpressure`、错误码、revision/游标、世界切换隔离做成共享页面契约，避免每个页面各写一套 fetch/错误处理。
- 现状：`apps/studio/src/pages/panelStates.tsx` 已有状态片段；`WorldPage` 自己持有多个 client；`docs/07` §3 只有原则，没有共享实现。
- 写作用域：`apps/studio/src/pages/panelStates.tsx`、新建 `apps/studio/src/lib/pageContract.ts`（或等价文件）、`apps/studio/src/**` 的测试；不要新建 `utils/`/`common/`。
- 契约：共享层只做 UI 状态/查询编排，不复制后端业务规则；错误必须保留稳定 `code` 和可执行恢复动作；`STALE_REVISION` 走整页刷新而不是清屏；世界 A/B 切换必须重置查询键；空数组不能冒充成功。
- 验收：至少 3 个页面（世界/审批/内容包）接入同一套五态；有 `STALE_REVISION`、空、错误、backpressure 的组件测试；不产生重复 IPC；`just test` 通过。
- 依赖：无；建议先于 FE-03/04/05/06。
- 非目标：不引入 TanStack Query/Zustand（未接入的候选）；不改后端。
- CAP：CAP-002、CAP-107。

### FE-03 AgentDock 聊天/规划/轨迹

- 优先级：P1；建议 job：`jobs/agent-dock-chat/`
- 目标：在现有 `AgentDock` 中加入聊天输入、流式消息、计划卡片、工具调用轨迹、就地审批和取消，保留现有 AI 状态/待审批计数。
- 现状：`AgentDock` 只有 `ai_status`、`approval_list/decide`；没有聊天、规划、工具调用/回话 IPC；`docs/20` 已记。
- 写作用域：`apps/studio/src/agent/**`、`apps/studio/src/styles.css`（仅 agent 段）、对应测试；消费 BE-03/04/05 的 DTO。
- 契约：消息按 `session_id/run_id` 隔离；工具调用显示目标、参数摘要、影响范围、审批状态；取消只停后续步骤；错误/离线有显式状态；不把模型文本当世界事实。
- 验收：真实 Tauri 发一条消息 → 看到流式回复 → 看到计划/工具调用 → 批准后继续 → 取消后停止；重启后能恢复会话列表；无重复 IPC；`just test` 通过。
- 依赖：BE-03、BE-04、BE-05；与 FE-02 共享状态层。
- 非目标：不做多 agent 群聊；不做完整 Copilot 侧栏；不新增模型客户端。
- CAP：CAP-107、CAP-100、CAP-101。

### FE-04 Being 详情与 Story 接线

- 优先级：P1；建议 job：`jobs/being-story-detail/`
- 目标：在 `beings` 分区加入详情面板，按 tab 懒加载关系/脑/记忆；把 `events` 与 `outputs` 的叙事面板接到同一套 Story 视图。
- 现状：`BeingListPanel` 只有列表；`narrative/NarrativePanel` 存在，但没有 being 详情；`docs/07` §3.3 是目标。
- 写作用域：`apps/studio/src/pages/world/**`、`apps/studio/src/narrative/**`（仅接线）、对应样式/测试；消费 BE-02。
- 契约：详情按 `being_id + revision` 查询；关系/脑/记忆懒加载；世界切换/刷新后旧详情回退到列表；缺失/过期/无权限分别显示；AI 文本与权威状态分开。
- 验收：点列表行 → 详情打开；三个 tab 各自请求且不一次性拉全量；世界切换不串数据；`STALE_REVISION` 显示刷新动作；E2E/组件测试通过。
- 依赖：BE-02；与 FE-02 共享五态。
- 非目标：不做 Being 编辑器；不改 `being_list` 投影；不重写叙事后端。
- CAP：CAP-077、CAP-022。

### FE-05 训练页

- 优先级：P2；建议 job：`jobs/training-page/`
- 目标：新增训练页，展示数据集/配置/评估/产物；能触发 `plan`/`eval`/`report`；真实训练运行器未配置时显示明确不可用。
- 现状：无训练页；`services/training` 有 CLI，不启动训练；`docs/20` §3 已记“Training 未建页面”。
- 写作用域：`apps/studio/src/pages/training/**`（新建）、`apps/studio/src/App.tsx`（路由）、样式/测试；消费 BE-06。
- 契约：页面只读授权目录；不伪造训练进度；`run --dry-run` 与真实训练明确区分；取消只在有 runtime 时可用；错误显示 Python/路径/权限原因。
- 验收：真实 IPC 列出数据集 → plan → eval → 报告；没有 runtime 时显示 `TRAINING_RUNTIME_UNAVAILABLE` 而不是 0%；路由可键盘到达；`just test` 通过。
- 依赖：BE-06、FE-01（是否新建页）、FE-02。
- 非目标：不在前端启动 Python 子进程；不做模型市场；不改训练算法。
- CAP：CAP-112。

### FE-06 设置页

- 优先级：P2；建议 job：`jobs/settings-page/`
- 目标：按 FE-01 的决定，新建独立设置页或把应用信息页升级为设置入口；覆盖主题、语言、数据目录、模型路径、诊断。
- 现状：无独立设置页；应用信息页 + 世界页 `ops` 承担；CAP-003 部分。
- 写作用域：`apps/studio/src/pages/settings/**`（新建）或 `App.tsx` 的 `AppInfoPage`、对应样式/测试；消费 BE-07。
- 契约：主题三档意图存 `localStorage` 的意图而非解析结果；数据目录/模型路径由系统文件选择器授权；秘密只显示“已配置”；非法值不落盘。
- 验收：真实 Tauri 改主题/数据目录 → 重启生效；非法路径拒绝且旧值不变；键盘可达；`just test` 通过。
- 依赖：BE-07、FE-01。
- 非目标：不重做应用信息/诊断全部内容；不管理模型下载。
- CAP：CAP-003、CAP-114。

### FE-07 AI 世界生成流程

- 优先级：P2；建议 job：`jobs/world-creation-flow/`
- 目标：在 UI 中实现“描述 → 生成提案 → 预览/编辑 → 确认创建/取消”，并明确模型提案不是世界事实。
- 现状：`create_world` 直接创建；没有 AI 提案/预览；CAP-098 未交付。
- 写作用域：`apps/studio/src/pages/world/**` 或新建 `WorldCreationPage`、`App.tsx`（路由）、样式/测试；消费 BE-08。
- 契约：提案必须显示将创建的世界摘要/差异；确认前不落盘；取消/过期无副作用；重复确认幂等；错误显示稳定 code。
- 验收：真实 Tauri 生成提案 → 预览 → 确认创建 → 打开世界；取消后无新世界；非法提案显示原因；E2E/组件测试通过。
- 依赖：BE-08、FE-01、FE-02。
- 非目标：不做完整世界编辑器；不把模型输出直接写世界。
- CAP：CAP-098、CAP-019。

### FE-08 逐页 E2E 与契约门禁

- 优先级：P1；建议 job：`jobs/studio-e2e-contract/`
- 目标：为 6 个一级页 + 世界页 7 分区 + AgentDock 建立可重复的真实入口 E2E；至少覆盖加载/空/错误/世界切换和三条关键链路。
- 现状：已有 Vitest/Testing Library、`tests/smoke` 与桌面逐页回归；`docs/07` §7 列了 9 个 E2E 场景，但没有统一门禁。
- 写作用域：`apps/studio/src/**/*.test.tsx`、`tests/smoke/**`、`apps/studio/e2e/**`（若引入）、CI/justfile 仅加不改变现有门禁的入口。
- 契约：优先复用现有 Tauri smoke harness；不为了测试把真实 IPC 全换成 stub；关键链路至少一条走真实 Rust；测试数据用固定 seed/临时目录；失败保留截图/日志。
- 验收：三条关键链路（推进 tick、审批、世界切换/保存）在真实入口通过；页面五态至少各一条；CI 或 `just` 可重复；不产生 flake。
- 依赖：FE-02；建议在 FE-03/04/05/06 后补对应页面。
- 非目标：不重写现有测试框架；不为覆盖率造断言。
- CAP：CAP-107、CAP-002。

### FE-09 内容包/媒体/审批页契约清理

- 优先级：P2；建议 job：`jobs/studio-page-contract-cleanup/`
- 目标：用 BE-01 矩阵核对 `content`/`media`/`approvals` 三个已存在页面，补齐五态、错误码、空态、分页和禁用态，移除死按钮/占位入口。
- 现状：三页已存在；`ApprovalsPage` 较完整；`content`/`media` 有部分占位；`docs/07` §3.5 与 `docs/20` §4 有缺口。
- 写作用域：`apps/studio/src/pages/**`（content/media/approvals）、`apps/studio/src/approvals/**`、对应样式/测试。
- 契约：错误必须显示稳定 code；空态不是错误；媒体无真实端点时显示“未配置”而不是假成功；审批页显示工具上下文/影响范围；禁用态可辨。
- 验收：三页各有加载/空/错误/就绪/backpressure 测试；真实 Tauri 走一遍；无死按钮；`just test` 通过。
- 依赖：BE-01、FE-02。
- 非目标：不实现媒体端点；不新增审批后端。
- CAP：CAP-079、CAP-096、CAP-107。

## 7. 先做哪三个垂直切片

任务很多，但第一批只做三条能打通“前端点击 → IPC → app-api → world-sim/agent → 投影回 UI”的链路。每条都必须有真实入口证据，不能只交组件测试。

### VS-01 推进 tick

- 涉及任务：BE-01、FE-02；复用现有 `advance_world`、`projection_query(world_overview)`。
- 验收：真实 Tauri 打开世界 → 开始/暂停/调速 → tick/revision/backpressure 与后端一致 → 关闭重开恢复；错误态可重试；`replay`/hash 不因 UI 改变。
- 目的：先证明共享页面状态层和页面契约矩阵能覆盖最核心的会话操作。

### VS-02 审批裁决

- 涉及任务：BE-05、FE-03、FE-09（审批页）。
- 验收：聊天/计划触发一条高风险工具 → 待审批 → 批准只执行一次 / 驳回零副作用 → 审计可查 → 重启后记录仍在；伪造“已批准”无效。
- 目的：先打通 Agent 的安全闭环，而不是先做聊天外观。

### VS-03 世界切换/保存

- 涉及任务：BE-01、FE-02；复用 `list_worlds`、`create_world`、`advance_world`、`export_world`/`import_world`。
- 验收：世界 A/B 切换不串数据；保存/载入后 revision/hash 一致；切换中的旧请求不覆盖新世界；错误/空态正确。
- 目的：先证明查询键、revision、缓存隔离是可靠的，再铺详情/训练/设置页。

## 8. 推荐执行顺序

**Wave 0（先行，1 个 agent 或主理人）**

1. `BE-01` 页面 → 用例契约矩阵（只读代码，产出文档）。
2. `FE-01` 目标 IA 与路由取舍（文档 + 必要测试）。
3. `FE-02` 共享页面状态/查询层（纯前端，避开 App.tsx 路由改动）。

**Wave 1（第一条产品纵切）**

4. `BE-02` Being 详情投影；`FE-04` 详情面板（前后端可并行，但先合 BE-02 的 DTO）。
5. `BE-03` Agent 聊天 IPC；`BE-04` 规划器；`BE-05` 审批闭环；`FE-03` AgentDock（按 03→04→05→FE-03 串行，因为共享 `lib.rs`/契约生成物）。
6. `FE-08` 三条关键链路 E2E（在 FE-02 后开始，随页面落地补）。

**Wave 2（产品面扩展）**

7. `BE-06` + `FE-05` 训练页；`BE-07` + `FE-06` 设置页；`BE-08` + `FE-07` AI 世界生成。
8. `FE-09` 内容包/媒体/审批页契约清理。

**Wave 3（parked）**

9. `BE-09` 二进制投影传输：先 ADR，不与任何改契约生成物的任务并行。

**并行硬约束**

- `packages/contracts/src/generated/bindings.ts`：同一时间只允许一个任务重新生成。
- `apps/studio/src-tauri/src/lib.rs`：BE-02/03/05/06/07/08 都会碰，按顺序串行；不要为了并行各自改 handler 列表。
- `apps/studio/src/App.tsx`：FE-01/05/06/07 都会碰路由，串行。
- `crates/app-api/src/dto.rs`、`workspace.rs`：跨任务共享，先合 DTO 再接 UI。
- 任何动 `SchemaVersion`、快照、RNG、tick 顺序的任务不进并行波次。

## 9. 任务卡模板

接单 agent 在 `jobs/<job>/contract.md` 至少写清：

```text
job_id / owner / 状态 / 开始日期
目标（一句话可观察结果）
对应 CAP 与设计格
Owned paths / Forbidden paths
共享契约变更（DTO/schema/RNG/tick/快照）与串行关系
必读文档 / 相关 ADR / 当前版本
失败与降级 / 权限与审批 / 幂等与取消
验收命令（真实退出码）
非目标
```

收口 `verification.md` 必须分开写：已实测、推断、未验证、偏差、剩余风险。不能只写“全绿”。

## 10. 完成定义

一个任务只有同时满足以下条件才算完成：

- 任务卡目标通过真实入口验证，不只是静态检查或组件测试。
- 对应 `CAP-*` 有证据；D 级不越级。
- 边界、格式、lint、类型、单元测试通过。
- 涉及模拟：golden/replay；涉及存档：round-trip、故障恢复、版本迁移；涉及 AI：离线、超时、取消、坏输出、重复提交、回放；涉及 UI：到达目标页面并验证交互，构建成功不算。
- 错误码、权限、幂等、取消、审计至少各有一条失败路径测试。
- `verification.md` 完整，无未说明的范围偏差。

## 11. 明确不做

- 不重写 `docs/07`/`docs/05` 的全文；它们是设计依据，本文只做任务派生。
- 不为了“页面数量看起来完整”新建空壳页；FE-01 决定折叠的就保持折叠。
- 不把 Python/ruff 加进 GitHub CI（用户 2026-12-03 明确“先不搞”）。
- 不恢复 Windows 代码签名（用户明确不要）；不碰 `E:\wc-updater.key`。
- 不改 schema/快照/tick 顺序/RNG 来“方便前端”；需要时先 ADR。
- 不把 `PlaceholderPlanner`、`QUALITY_UNASSESSED` 一类诚实占位说成已实现。
- 不在 `agent-runtime` 里写模型 HTTP 客户端；模型只经 `model-client`/`app-api` 的 ModelPort。
- 不把世界写入绕过 `world-sim`；UI/Agent 只能提交 command/proposal。

## 12. 维护规则

- 任务状态变化（ready/in_progress/blocked/done）只改本文件的任务表，不在任务卡里复制第二份状态。
- 新增任务必须写清依赖、写作用域、验收；没有这三项的条目不得进 Wave 0/1。
- 任务完成后把实际 job 目录、提交号、证据链接回填到任务表；不要在本文重复测试数字。
- 设计文档改了 IA/DTO/权限模型时，先改设计文档，再改本文件；不要反过来让任务卡成为事实源。
