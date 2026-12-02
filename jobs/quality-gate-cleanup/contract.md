# quality-gate-cleanup 契约

## 1. 身份与状态

- job_id：`quality-gate-cleanup`
- 状态：completed（完整 `just verify` 被本机宿主环境的 1 条 `mcp-client` 测试阻断；按仓库文档的 4 条跳过参数验证全量 Rust 测试通过，见 `verification.md`）
- owner：MainAgent / 用户共同确认
- 开始日期：2026-12-02
- 依赖 job / 外部决策：审计基线 `jobs/current-implementation-audit`（只读结论）；无外部决策
- 是否可与其他 job 并行：no；本批触碰根文档、前端契约测试与一条 `world-sim` 注释/死函数，先串行收口
- 并行时不会触碰的其他 owned paths：N/A

## 2. 目标

把审计发现的**可验证质量缺口**收口：恢复 contracts/前端测试门禁，清除已确认的计数与文档漂移，删除生产死代码候选，并新增一份按当前代码整理的实现地图；不改变任何世界行为。

### 对应 capability

- 无新增 CAP；本批是质量/文档维护，不升级 D 级、不改 144 格
- 关联既有约束：`CAP-020`（固定 tick/系统注册表的可核对性）、`CAP-021`（事实与投影边界）只作为回归约束，不修改实现

### 非目标

- 不实现 Agent 聊天/规划 IPC、不实现 `CAP-007`/`CAP-019`/`CAP-045`/`CAP-098`/`CAP-117`
- 不补 Training/Settings/Import 独立页面，不在本批决定产品 IA
- 不推进 57 个宇宙层 D1，不推进 `S6-E15`/`S7-E15` 的跨尺度不确定性
- 不重构 `world-sim`/`app-api` 大文件，不改 schema、快照格式、RNG、tick 顺序、命令裁决
- 发现但不属于本批的问题记录在 `progress.md` 的“后续”节，不顺手扩大范围

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
packages/contracts/src/contract.test.ts
docs/status.json
docs/07-studio-ui-and-projection.md
docs/17-design-baseline-audit.md
docs/20-current-implementation-map.md
README.md
AGENTS.md
HANDOVER.md
apps/studio/docs/world-page-ia.md
apps/studio/src/pages/world/sections.ts
apps/studio/src/pages/world/WorldTabs.tsx
apps/studio/src/pages/world/WorldPulse.tsx
apps/studio/src/pages/world.css
apps/studio/src-tauri/src/lib.rs
crates/world-sim/src/systems/mod.rs
crates/world-sim/src/politics/dynasty.rs
tests/performance/src/measure.rs
tools/dev/doc-status-check/main.mjs
jobs/quality-gate-cleanup/**
```

### Forbidden paths（即使相关也不改）

```text
crates/** 的领域行为、DTO、schema、RNG、tick、快照、命令裁决
apps/studio/src 的页面行为与组件实现（只允许上述注释/文档）
packages/contracts/src/generated/**
tests/world-golden/**、tests/kernel-vectors/**
docs/03-implementation-plan.md（历史 job 表，不追加）
jobs/JOB-*/**、docs/archive/**（历史记录，不回改）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 说明：只更新 `FROZEN_EXPORTED_TYPES` 测试基线，使已生成的 8 个公开类型与冻结集合一致；不新增/删除 wire 字段。若确认某类型不应公开，则改为从生成器/导出面移除，而不是放宽测试。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/01`、`docs/04`、`docs/07`、`docs/14`、`docs/16`、`docs/status.json`
- 相关 ADR：ADR-0004（核心重写边界，本批不触碰）
- 当前数据/快照版本：`SchemaVersion 40`、`GeneratorVersion 4`
- 不可违反的不变量：世界状态只由 `world-sim` 写；UI 不直接读 SQLite/文件；生成物不得手改；文档数字以 `docs/status.json` 为真源
- 未决事项及采用的默认：Agent 产品方向、5 个未交付 CAP、宇宙层 backlog 不在本批决定
- 安全能力：只读审计已完成；本批只改测试基线、注释、文档与死函数，不触网、不读凭据
- 禁止引入的依赖/技术：不新增 npm/Rust 依赖；不引入 ESLint/Prettier 等新工具链

## 5. 设计摘要

- 模块与依赖边：无新增模块；`docs/20` 是索引文档，不复制权威数字
- 状态写者：无变化
- 新命令/事件/proposal：无
- 失败与降级：contract 冻结测试失败时保持红灯，不通过删除断言换绿；文档计数由 `doc-status-check` 对 `status.json` 与源码计数交叉校验
- 性能规模与最坏输入：无运行时行为变化
- 回滚方案：按文件恢复本批 diff；不涉及存档迁移，回滚不需要数据修复

### 行为提取表（领域 job 必填）

N/A：本批不改变领域行为；只删除无调用点的私有死函数，并由编译/测试证明无引用。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`packages/contracts` 的冻结类型集合与生成物一致（30/30）
- 边界/失败：`contract.test.ts` 仍保留“生成物必须等于冻结集合”的失败分支，不改成子集断言
- 确定性/golden：无领域改动；`cargo check -p world-sim --lib` 证明死函数删除无引用错误
- 回放/存档：无
- 权限/安全：无
- UI/E2E：不启动桌面；用 `pnpm --filter studio test` 证明注释/文档改动未破坏现有 86 个测试文件
- 性能（如有）：无

### 验收命令（从仓库根运行）

```text
pnpm --filter @worldcreation/contracts test
pnpm --filter studio test
pnpm -r lint
node tools/dev/doc-status-check/main.mjs
cargo fmt --all --check
cargo check -p world-sim --lib
just check-generated
just check-boundaries
```

每项记录真实退出码；完整 `just verify` 若受本机 `ring`/`libsqlite3-sys` 构建环境阻塞，单独记录为 `blocked-external`，不冒充通过。

### 完成定义

- contracts 冻结测试 30/30 通过，生成物无 diff。
- `docs/status.json`、README/AGENTS/HANDOVER/docs/07 的 IPC 计数一致，且 `doc-status-check` 能对源码计数交叉校验。
- 世界页文档与代码一致为 7 个分区（含地图），不再出现“6 个分区/四面板”当前表述。
- `_being_at` 删除后 `cargo check -p world-sim --lib` 通过。
- 新增 `docs/20-current-implementation-map.md`，给出前端 6 页、世界页 7 分区、后端 15 crate/53 系统/44 IPC 与目标 IA 映射。
- `verification.md` 写实测/未验证/偏差；未完成项明确保留为后续。
- 不修改生成物、不新增依赖、不改变任何世界行为。

## 7. 风险与恢复

- 主要风险：把“冻结类型”测试改成子集断言会掩盖未来漂移；本批不允许。
- 失败检测：`contract.test.ts` 若仍红，说明 8 个类型中至少一个排序/名称不一致；逐项对 `generated/bindings.ts`。
- 回滚步骤：`git diff` 逐文件回退；测试基线恢复后重新生成。
- 备份/数据恢复：无世界数据修改。
- 需要人工确认的门：若发现 8 个类型中有不应公开的 wire 类型，停止并改为生成器范围调整；不在本批擅自删字段。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`docs/20-current-implementation-map.md`、更新后的 `docs/status.json`、`jobs/quality-gate-cleanup/verification.md`
- 下一 job 入口：Agent 产品方向决策 / 5 个未交付 CAP 分诊 / E15 不确定性
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate
  - `cargo` 构建被 `ring`/`libsqlite3-sys` 的 cc-rs 环境问题阻塞时，记录命令、退出码、错误文本；换干净 target 或修复环境后再跑。
