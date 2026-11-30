# R30 多年回放、档案上限与性能 契约

## 1. 身份与状态

- job_id：`r30-multi-year`
- 状态：passed（2026-11-29，门禁见 `gates.txt` 与 `verification.md`）
- owner：MainAgent（用户委托）
- 开始日期：2026-11-29
- 依赖 job / 外部决策：R14（`Narrative.history` 归档镜像、分块对账）、R29（schema 31）、`docs/09` OPEN-42/44
- 是否可与其他 job 并行：no；原因：本批改归档读取、会话错误与 `worldctl info`，并与人口基线共用同一批哈希

## 2. 目标

R29 只跑过「一年 one-shot + 一档 1,000 tick」；`Narrative.history` 是**不进快照、不设上限**的内存镜像，每多跑一年就多一份归档重建成本。R30 要把「多年」变成可复验的事实，并给容量一个明确边界：

1. **十年同哈希**：28 人 seed 1 世界，87,600 tick 的 one-shot 与 10 段 × 8,760 tick 的跨进程分块（每段都是新进程、从磁盘重开）必须得到同一 `state_hash`，且两档 `worldctl replay` 都无分叉。
2. **档案上限**：归档记录数有明确上限，`ArchiveFile::read_all` 超限返回 `ArchiveError::TooManyRecords`（带实际值与上限），会话加载把它原样透出为可诊断错误，不静默截断、不 OOM。
3. **性能与容量原始数据**：release 本机跑 1 年 / 10 年，逐段记录墙钟、事件数、变更数、`narrative-archive.bin` 字节、`history` 条数、进程峰值工作集；`worldctl info` 追加 `archive_records` / `archive_bytes` / `history_records` 三个只读字段。
4. **十年人口与健康**：10 年结束时给出 alive / being / 出生 / 死亡（含死因分布）、城市与地点数、`health` 摘要，作为「人口引擎能连续跑十年」的第一份证据。

### 对应 capability

- `CAP-005`：命名存档、自动保存、导出导入（存档、加载与回放）
- 设计格 `S6-E13` / `S7-E13`（运行/存档/网络）；`S6-E15`（验证/校准/不确定性，只补性能与容量实测）

### 非目标

- **不截断 `Narrative.history`**：仓库里 30 多个折叠读取者（`culture`、`law`、`life`、`underworld`、`exploration`、`industry`、`military`、`politics`、`stage`、`seir`、`aging` 等）都从全历史折叠当前状态；截断会让同一个世界因为跑法不同而得到不同人口与事件，正是 R14 关闭 OPEN-43 时修掉的问题。要做有界内存，前提是先把这些折叠结果物化成状态字段，那是 R30 之后的一批。
- 不做归档格式变更（`FORMAT_VERSION` 3、`BLOCK_RECORDS` 256 不动），不新增 ADR。
- 不做账本物化、分层归档、冷热分层或压缩；`OPEN-47` 记录这条待办。
- 不升 schema（上限是读取侧护栏，不进快照）。
- 不跑 1000 人 × 10 年（本机时间）；1000 人只保留 R29 的 1,000 tick 证据。
- 不改人口六臂基线；本批不动任何模拟裁决。

## 3. 范围与所有权

### Owned paths

```text
crates/world-store/src/archive.rs
crates/world-store/src/lib.rs（仅在需要导出上限常量时）
crates/world-store/README.md
crates/world-sim/src/session.rs（仅错误映射与加载计数）
tools/dev/worldctl/src/commands.rs
jobs/r30-multi-year/**
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/10-performance-budgets-and-transport.md
docs/13-world-engine-core-rewrite.md
docs/15-144-grid-audit.csv
docs/16-remaining-work-queue.md
docs/agent-map.md（由 repo-map 重新生成）
README.md
HANDOVER.md
AGENTS.md
```

### 明确不改

```text
apps/studio/**
crates/world-sim/src/systems/**
crates/world-sim/src/state.rs（除非错误映射需要只读访问）
crates/world-domain/**
packages/contracts/**
tests/population/baseline.json
tests/kernel-vectors/**
tests/world-golden/**
```

## 4. 验收

| # | 检查 | 通过条件 |
|---|---|---|
| 1 | `cargo test --workspace --all-targets --jobs 2 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2` | exit 0，0 failed，段数与 passed 写入 `gates.txt` |
| 2 | `cargo fmt --all -- --check` | exit 0 |
| 3 | `cargo clippy --workspace --all-targets --all-features -- -D warnings` | exit 0 |
| 4 | `just check-generated` / `check-boundaries` / `check-assets` | 全部 exit 0 |
| 5 | `cargo test -p world-store`（含新上限测试） | exit 0，超限夹具真的返回 `TooManyRecords` |
| 6 | 十年 one-shot vs 10 段分块 | 两者 `state_hash` 逐位相同，`replay --to 87600` 两档 `first_divergence=null` |
| 7 | `worldctl info` 新字段 | 28 人十年世界 `archive_records` 与 `narrative-archive.bin` 实读条数一致，`archive_bytes` 与文件字节一致 |
| 8 | 性能原始数据 | `perf.csv` 有 1 年与 10 年、逐段墙钟、事件/变更、归档字节、峰值工作集；标明机器与输入规模 |

## 5. 回滚

- 代码：`git revert` 本批两个提交；归档格式未变，旧世界无需迁移。
- 基线：本批不改任何 `state_hash` 常量；若十年实测与一年基线冲突，先停批查归档重建，不改基线。
- 数据：`jobs/r30-multi-year/world-28/`（十年）与 `world-28-oneshot/`（对照）随证据入库，可直接复跑。
