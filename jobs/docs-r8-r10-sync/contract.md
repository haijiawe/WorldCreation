# docs-r8-r10-sync 契约

## 1. 身份与状态

- job_id：`docs-r8-r10-sync`
- 状态：done（2026-11-28，验收见 `verification.md`）
- owner：lead
- 开始日期：2026-11-28
- 依赖 job / 外部决策：R8（`jobs/r8-water-storage`）、R9（`jobs/r9-food-economy-1to1`）、R10（`jobs/r10-food-capacity-semantics`）的 `verification.md`；无外部决策
- 是否可与其他 job 并行：no；本批独占文档状态行与 144 格审计表
- 并行时不会触碰的其他 owned paths：无（本批不与其他 job 并行）

## 2. 目标

把 R8、R9、R10 三批的真实进度、证据与遗留写回 `docs/13`（设计基线）与 `docs/14`（执行规范），并把两份文档里停在 2026-11-25 / R7 的状态行、字段数、系统数、测试数、D 级分布改到 2026-11-28 的实测值；同时把用户新定的两条工作规则写进 `AGENTS.md`。

### 对应 capability

- 不涉及 `CAP-*`；本批只改账本与入口文档，不改任何能力判定。

### 非目标

- 不写代码、不升 `SchemaVersion`、不改金样 / 六臂基线 / 生成契约。
- 不追加 `docs/03-implementation-plan.md`。
- 不修改 `docs/design/world-engine-20261124/**` 的任何数字与结论。
- 不为 R8 的「部分供给 0 天」做产品裁决；只把待决状态写清。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/11-open-work.md
docs/15-144-grid-audit.csv
HANDOVER.md
README.md
AGENTS.md
jobs/docs-r8-r10-sync/**
```

### Forbidden paths（即使相关也不改）

```text
docs/03-implementation-plan.md
docs/design/world-engine-20261124/**
crates/**
apps/**
packages/**
services/**
tests/**
tools/**
assets/**
justfile
Cargo.toml
docs/dependency-rules.json
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 若 yes：无。

## 4. 输入与约束

- 必读文档：`docs/13`、`docs/14`、`AGENTS.md`、`HANDOVER.md`，以及 R8/R9/R10 的 `verification.md`。
- 相关 ADR：ADR-0004（核心重写边界）。
- 当前数据/快照版本：`SchemaVersion` 25、`GeneratorVersion` 4。
- 不可违反的不变量：文档中的实测 / 推断 / 未验证必须分开；D3 仍为 0，不得因为 R9/R10 的量级参照升格。
- 未决事项及采用的默认：R8「部分供给」的库容锚点仍按「许可」记录，不擅自改成「需求」；OPEN-34 仍未决。
- 安全能力：无。
- 禁止引入的依赖/技术：无。

## 5. 设计摘要

- 模块与依赖边：无代码。
- 状态写者：无。
- 新命令/事件/proposal：无。
- 失败与降级：文档写错即按账本偏差处理，不改代码来迁就文字。
- 性能规模与最坏输入：无。
- 回滚方案：`git checkout -- docs/13-world-engine-core-rewrite.md docs/14-execution-spec-v2.md docs/11-open-work.md docs/15-144-grid-audit.csv HANDOVER.md README.md AGENTS.md`，并删除 `jobs/docs-r8-r10-sync/`。

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `jobs/r8-water-storage/verification.md` | 蓄水落地、`SchemaVersion` 25、默认「部分供给」0 天 | 写进 `docs/13` §R8 与 `docs/14` §R8，保留 hand_back | `node jobs/grid-audit-v2/verify-grid-audit.mjs` |
| `jobs/r9-food-economy-1to1/verification.md` | 1:1 食物/水重标，baseline 与 golden 当时红 | 写进两文档，注明由 R10 收尾 | 同上 |
| `jobs/r10-food-capacity-semantics/verification.md` | `food_capacity` 语义统一、`just verify` exit 0、196 段/3,824 | 写进两文档，标 ready | 同上 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：无新增代码测试；文档检查替代。
- 边界/失败：144 格审计表回填不得破坏 15 列结构。
- 确定性/golden：无。
- 回放/存档：无。
- 权限/安全：无。
- UI/E2E：无。
- 性能（如有）：无。

### 验收命令（从仓库根运行）

```text
node jobs/grid-audit-v2/verify-grid-audit.mjs
git diff --check
git diff --stat
```

每项必须记录真实退出码；不能只写“全绿”。

### 完成定义

- `docs/13` 的批次表覆盖 R0–R10，状态行与 §3/§4.2 的当前值不再停在 R7 / 12 字段。
- `docs/14` 的 §1 状态表覆盖 R0–R10，§2 的字段数与系统数、§12 的对照表同步。
- `HANDOVER.md` / `README.md` 的索引与 `docs/13` 一致。
- `AGENTS.md` 记下「不再搞英文注释」与「终端脚本优先用 Node」。
- 144 格审计表 `S1-E1` / `S1-E2` 的 `test_evidence` 回填，`S5-E7` 的未来日期改正，校验脚本 exit 0。
- 本批零代码改动。

## 7. 风险与恢复

- 主要风险：文档数字抄错、把 R9 的量级参照写成 REAL、把 hand_back / partial 写成已收口。
- 失败检测：`node` 校验失败、`git diff` 出现禁止路径、D3 分布被误改。
- 回滚步骤：见 §5。
- 备份/数据恢复：工作树在 `79e7863` 干净，`git checkout` 可回滚。
- 需要人工确认的门：无（用户已明确要求推进文档进度）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`docs/13` §7 的 R0–R10 批次表、`docs/14` §1/§6、`AGENTS.md` §4.2/§5。
- 下一 job 入口：`docs/11-open-work.md` 的 R8「部分供给」待决项与 OPEN-34。
- 若阻塞：无。
