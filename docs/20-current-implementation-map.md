# 20. 当前前端/后端实现地图（as-built）

> 实现任务：本文只记录 as-built；可执行任务、依赖和验收见 [`23-implementation-task-backlog.md`](23-implementation-task-backlog.md)。

> 快照日期：2026-12-02（`82a7419` 审计基线，quality-gate-cleanup 校正后）。
> 这是**按当前代码整理的实现索引**，不是设计目标，也不替代 `docs/01`、`docs/05`、`docs/07`、`docs/14`。
> 计数以 `docs/status.json` 为真源：本文的 **46 条已注册 IPC**、**53 个出货系统**、**105 条 CAP** 与 **D1 63 / D2 36 / D3 1 / N/A 44** 都会被 `just check-doc-status` 校验。

## 1. 前端

### 1.1 一级页面

实际导航只有 6 项，入口是 `apps/studio/src/App.tsx` 的 `StudioPage` 与 `PAGES`：

| 页面 id | 标签 | 主要职责 |
|---|---|---|
| `world` | 世界 | 世界选择、投影、推进/命令、内容与运维入口 |
| `content` | 内容包 | 内容包的创建、导入导出、文件编辑、校验 |
| `media` | 媒体 | 媒体状态与生成 |
| `universe` | 星图 | 宇宙/星系/行星 LOD 与聚焦 |
| `approvals` | 审批队列 | Agent 工具审批的提交与裁决 |
| `app-info` | 应用信息 | 版本、数据目录、诊断与模型下载 |

Agent 不是独立页面，而是 `apps/studio/src/agent/AgentDock.tsx` 的常驻右侧栏。它当前只做三件事：看/开关 AI 状态、看待审批行并就地裁决、跳到审批队列；**没有聊天、规划、工具调用或回话 IPC**。`agent-runtime` 的规划器仍是 `PlaceholderPlanner`，永远返回 `PlanError::Placeholder`。

### 1.2 世界页 7 个分区

权威清单是 `apps/studio/src/pages/world/sections.ts` 的 `WORLD_SECTIONS`：

| id | 标签 | 回答的问题 | 主要读取 |
|---|---|---|---|
| `pulse` | 此刻 | 世界现在怎么样、最近发生了什么 | `world_overview`、`event_feed` |
| `map` | 地图 | 世界长什么样、谁在哪里 | `world_state_view`、`being_list`、`event_feed` |
| `beings` | 生灵 | 谁活着/死了 | `being_list` |
| `events` | 事件 | 已提交的世界事实 | `event_feed` |
| `layers` | 分层 | 账本视图还是事实日志 | `world_state_view`、`world_layer_view` |
| `outputs` | 产出 | 从世界导出了什么 | `narrative_query`、`list_character_cards` |
| `ops` | 运维 | 导出、模型、诊断 | `growth_export`、`export_world`、`model_download`、`ai_status`、`diagnostics_report` |

### 1.3 技术基线

实际接入的是 React + TypeScript strict + Vite、Vitest + Testing Library，以及 `contracts-gen` 从 Rust DTO 生成的 TypeScript 契约。`docs/07` 表中的 React Router、TanStack Query、Zustand、Radix/Tailwind、Lucide、TanStack Virtual、Playwright、`tauri-specta` 仍是候选，**没有接入**；不要按“已使用”理解。

## 2. 后端

### 2.1 crate 与系统

`crates/` 下 15 个产品 crate：`agent-runtime`、`app-api`、`fate-engine`、`mcp-client`、`model-client`、`process-guard`、`world-ai`、`world-content`、`world-domain`、`world-gen`、`world-hydro`、`world-math`、`world-rng`、`world-sim`、`world-store`。

`world-sim` 的 `ALL_META` 是 53 个出货系统的唯一权威清单，`default_registry()` 按 `(stage, SystemId)` 升序注册。`studio-host` 的 `generate_handler!` 是 Tauri 命令的唯一权威清单；当前 **46 条已注册 IPC**（`docs/status.json` 同值）。

### 2.2 能力账与格子账

- CAP：`docs/06-feature-matrix.md` §1.1 是 107 行登记、**105 条 CAP**；当前 5 已交付、97 部分、5 未交付。5 个未交付是 `CAP-007`、`CAP-019`、`CAP-045`、`CAP-098`、`CAP-117`。
- 144 格：`docs/15-144-grid-audit.csv` 当前 **D1 63 / D2 36 / D3 1 / N/A 44**。世界层 36 格中 D1 6：`S6/S7-E14`、`S6/S7-E17` 已判终局，`S6/S7-E15` 是敏感度/不确定性；宇宙层 108 格中 44 N/A、64 非 N/A（57 D1 + 7 D2）是 backlog。

## 3. 目标 IA → 实际入口

`docs/07` 的目标信息架构列了 9 个页面；当前没有独立实现其中多数页面，而是折叠进世界页分区、常驻 Agent 栏或应用信息页。映射如下：

| 目标 IA | 当前实际入口 | 状态 |
|---|---|---|
| Overview | 世界页 `pulse`（此刻） | 已折叠 |
| World | 世界页 `map`/`beings`/`events`/`layers`/`outputs`/`ops` | 已折叠 |
| Universe | 星图页 | 已交付 |
| Beings | 世界页 `beings` | 已折叠 |
| Story | 世界页 `events` + `outputs` 的叙事面板 | 部分折叠 |
| Agent | 常驻 `AgentDock`；只有 AI 状态与审批 | **未接入聊天/规划** |
| Import | 内容包页 + 世界页 `ops` 的导入导出 | 部分折叠 |
| Training | 无独立页；`ops` 只有成长日志导出 | **未建页面** |
| Settings | 应用信息页 + `ops` | 部分折叠 |

实际另有 `content`/`media`/`approvals`/`app-info` 四个目标 IA 未列的一级页；这是当前落地结构，不是 `docs/07` 的目标结构。二者需要一个明确取舍：补目标页面，或把 `docs/07` 改成“目标 → 实际入口”的映射。取舍任务见 [`docs/23`](23-implementation-task-backlog.md) 的 `FE-01`。

## 4. 已知未实现与占位

- Agent 规划：`crates/agent-runtime/src/plan.rs` 的 `PlaceholderPlanner`，永远返回 `PlanError::Placeholder`；`agent-runtime` 的 chat/copilot/group_chat 模块没有接到 Studio IPC。
- 成长质量：`crates/app-api/src/growth.rs` 的 `QUALITY_UNASSESSED = 0.5`，是诚实占位；前端 `growth/samples.ts` 也标注“常量占位”，不是测量值。
- 5 个未交付 CAP 见 §2.2；其中 `CAP-117` 的 `nodemailer` 需求本身未确认，属于决定不是遗漏。
- `S6-E15`/`S7-E15` 只有 R82–R84 的单参数 OAT 局部弹性，没有跨尺度误差传播、参数先验、置信区间、全局方差分解。
- 宇宙层 57 个 D1 是设计 backlog，不是世界层主线的缺陷。

## 5. 权威来源

| 要核对什么 | 看哪里 |
|---|---|
| 一级页面/导航 | `apps/studio/src/App.tsx` 的 `StudioPage`、`PAGES` |
| 世界页分区 | `apps/studio/src/pages/world/sections.ts` 的 `WORLD_SECTIONS` |
| Tauri 命令 | `apps/studio/src-tauri/src/lib.rs` 的 `generate_handler!` |
| 系统清单 | `crates/world-sim/src/systems/mod.rs` 的 `ALL_META` |
| CAP 状态 | `docs/06-feature-matrix.md` §1.1、`docs/06-cap-evidence.md` |
| 144 格 | `docs/15-144-grid-audit.csv`、`docs/16-remaining-work-queue.md` |
| 状态数字 | `docs/status.json`；`just check-doc-status` 对账 |
| 设计目标 | `docs/07`；不要把本文的 as-built 映射当成目标 |
