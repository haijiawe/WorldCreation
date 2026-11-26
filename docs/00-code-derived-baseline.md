# 代码基线：保留领域资产，不复制运行结构

## 1. 取证范围与口径

本基线只读取旧工程的源代码、测试代码、包清单和构建配置，没有读取旧 README、docs、dev-jobs、memory 或交接文档作为判断依据。

只读探测结果：TypeScript/JavaScript + C++，pnpm workspace，主要应用为 Electron/React desktop 与 Fastify agent-os，共享包为 fate-core。对 `apps/desktop/src`、`packages/fate-core/src`、`apps/agent-os/src` 的静态统计为 **1,828 个源码文件、434,771 行**；其中 `src/test` 为 152,307 行。该数字用于说明规模，不代表有效代码比例，也不代表运行时质量。

**复现与第二口径（2026-11-15 复核）：**按 `apps/desktop/src` + `packages/fate-core/src` + `apps/agent-os/src` 三个根重数得 **1,900 个文件 / 438,647 行**（`src/test` 154,279 行）。与上文 1,828 / 434,771 的差异来自 glob 与排除规则（是否计入 `.d.ts`、生成物与测试子目录），不改变规模结论。两个口径都保留，后续引用必须注明口径。

更关键的是**漏了第四个根**：`packages/fate-legacy`（706 个 TypeScript 文件 / 191,663 行）不在上述统计内，见 §2.4。含该根的旧代码总量为 **2,606 个文件 / 630,310 行**。

未运行完整旧测试、桌面应用或基准；下文性能问题凡未实测均标为结构风险，不宣称已获得性能数字。

## 2. 代码中值得保留语义的资产

### 2.1 世界生成与宇宙尺度

- L0–L6 生成链、跨层反馈和生成器版本戳：`packages/fate-core/src/world/virtual/VirtualWorldEngine.ts:94-330`。
- 批量生成只回传 LOD、分片取消、乱序归一和幂等 sink：`packages/fate-core/src/world/universe/bulk.ts:125-216`。
- 种子派生、焦点实例缓存、非焦点聚合与本地历法属于独立领域能力，应保留其职责而不是保留 TS 写法。

### 2.2 规则与 AI 的基本护栏

代码中已经出现“本地行为决策 + LLM 增强”“LLM 提议 → 引擎裁决 → 落地”“异步队列 + 每 tick 预算”等正确方向，见：

- `apps/desktop/src/features/being/engine/autonomous/beingAutonomousEngine.ts` 的候选动作、deferred LLM、pivot/law/event proposal。
- `apps/agent-os/src/runtime/ports.ts` 的模型端口思想。

新工程应把这些边界提升为类型和进程纪律，而不是继续依赖注释与调用者自觉。

### 2.3 验证与可靠性意识

- 大量领域测试、性能探针和存档测试是可复用的行为知识。
- Electron 文件存档中的临时文件、fsync、原子替换语义应转化为新快照提交测试。
- 版本化生成器、引擎状态迁移、快照切片双向检查说明“重算”和“恢复”必须严格区分。

### 2.4 命理域资产：`packages/fate-legacy`

旧仓库除三个主根外，还有第四个根 `packages/fate-legacy`（706 个 TypeScript 文件 / 191,663 行）。它没有被原基线的任何章节提及，却被桌面端直接 import，是命理域的唯一真实实现来源：

- `apps/desktop/src/features/fate-engine/FateEditor.tsx:32`、`FateViewer.tsx:18`、`FateViewer.tsx:29`
- `apps/desktop/src/features/god-view/components/fate-details/FateReportPanel.tsx:6`、`SharedComponents.tsx:9`、`useFateContext.ts:8`、`useFateContext.ts:48`
- `apps/desktop/src/features/god-view/components/FateComparisonView.tsx:11`

需要保留语义的内容集中在两个子树：

| 子树 | 文件 | 语义 |
|---|---|---|
| `core/western` | `AstroEngine`、`aspectInterpretation`、`dignitiesAnalysis`、`houseAnalysis`、`lifeThemeAnalysis`、`elementBalance` | 西占：星盘计算、相位、尊贵、宫位、人生主题、元素平衡 |
| `core/western`（连接层） | `westernMapToBeing`、`worldAstrologyRules` | 命盘→being 映射、世界级占星规则 |
| `core/ziwei/destinyScore` | `core`、`judgments`、`constants`、`types` | 紫微：命盘评分、判据、常量、类型 |

**新决定：**命理域（CAP-070..080）以这两棵子树的**语义**为输入，由 `fate-engine` 用 Rust 重新实现；不迁移这 706 个文件的结构，也不照搬 TS 类型。复现实测口径见 §1。

## 3. 不应带入新工程的结构

### 3.1 渲染进程拥有世界

GodView 创建和销毁 `SimulationOrchestrator`，编排器在 renderer 内直接读写大量全局 store 并启动各引擎。页面生命周期、模拟生命周期和持久化生命周期因此相互牵制。

证据：`apps/desktop/src/pages/overview/GodView.tsx:56,93`，`SimulationOrchestrator.ts:150,394-428`。

**新决定：**模拟会话属于 Rust host；UI 只是 attach/detach 一个会话。

### 3.2 墙钟调度不是可回放时钟

`engineClock` 使用 `Date.now` 和 `setInterval`，按 cadence 触发；冻结恢复会重置计时，长间隔只触发一次。这是墙钟 fan-out，不是可精确回放的逻辑时钟。

证据：`apps/desktop/src/features/god-view/engines/core/engineClock.ts:35-37,120-130,180-215`。

**新决定：**逻辑 tick 是唯一时间推进单位，调速只改变单位墙钟时间内执行的 tick 数。

### 3.3 Zustand persist 被用成世界数据库

`engineStateStore` 将数百个异构引擎字段放在一个 persist store；`beingBrainStore` 持久化完整 brains 字典。IndexedDB 合写只能减少落盘次数，不能消除整份状态序列化，也不构成可靠的提交协议。

证据：`shared/stores/engineStateStore.ts:978-1005`，`shared/stores/beingBrain/persist.ts:29-80`，`shared/stores/beingBrain/idbStorage.ts:53-149`。

**新决定：**Rust 单一世界状态 + 显式快照提交；前端只缓存按页面订阅的只读投影。

### 3.4 巨型编排和微引擎碎片并存

静态扫描在 `god-view/engines` 下找到 62–64 处 `engineClock.register`（复核实测 64，差异来自是否计入子目录，口径见 §1）。`SimulationOrchestrator` 近一千行，仍有手工 start/stop/flush 清单；同时多个引擎状态汇聚为巨型 store。

**新决定：**按领域系统组拆分，显式 stage 和依赖图；不为每个小规则创建一个拥有生命周期的“引擎”。

### 3.5 多套模型与 Agent 通道

现有代码同时包含 Electron 原生 addon、agent-os 子进程 addon、llama-server HTTP、desktop 直接 LLM 客户端、LegacyRuntime/Orchestrator 以及多个业务旁路。

证据：`apps/agent-os/src/adapters/cppEngine.ts:174-480`，`apps/desktop/src/shared/services/nativeEngineService.ts:175-442`，`apps/agent-os/src/api/server.ts:121-151`。

**新决定：**模型访问只有一个 `ModelPort`；文本推理由 llama-server sidecar 提供，产品 Agent Runtime 与世界 AI 分层。

### 3.6 原生 ABI 与构建负担

现有 C++ addon 绑定 llama.cpp、Node-API 和 Electron runtime，同时还存在 swisseph、目录同步等原生能力。换语言并不能自动解决这些 ABI 和打包问题。

**新决定：**不自维护文本推理 addon；系统能力按需要逐项选择 Rust 原生实现或隔离 sidecar。

## 4. 全功能目标映射

| 能力族 | 新工程归属 | 实施批次 |
|---|---|---|
| L0–L6 世界、宇宙种子、LOD、历法 | `world-domain` / `world-gen` / `world-sim` | JOB-0002/3/6 |
| 生态、资源、经济、社会、文化、政治、军事、修真 | `world-sim` 的领域系统组 | JOB-0007/8 |
| Being 认知、行为、记忆、关系、叙事、聊天 | `world-ai` + `world-sim` | JOB-0005/9 |
| 八字、紫微、西占、易经、神煞 | `fate-engine`，天文算法独立端口；语义来源为 `packages/fate-legacy/core/{western,ziwei}` | JOB-0010 |
| 规划、专家、工具、技能、MCP、审批、预算、trace | `agent-runtime` | JOB-0011 |
| 世界/项目存档、导入导出、回放 | `world-store` + `app-api` | JOB-0004/13 |
| 模型扫描、切换、评估、训练 | `apps/studio` + `services/training` + sidecar | JOB-0012 |
| 全部桌面页面与可视化 | `apps/studio` | 各垂直批次同步交付 |

## 5. 重写理由与代价

重写理由不是“TS 不好看”，而是状态所有权、时间模型和持久化协议已成为所有功能共同依赖的地基；继续复制这些边界会把成本带入每个新功能。

代价同样明确：需要重新验证全部领域规则、Rust/Tauri 工程链、天文算法精度、UI 兼容性和模型行为。旧档丢弃消除了迁移成本，但**不会消除正确性验证成本**。
