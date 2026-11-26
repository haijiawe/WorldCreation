# perf-baseline-w0-w1-w2 契约

## 1. 身份与状态

- job_id：perf-baseline 批次
- 状态：in_progress
- owner：dev-agent（lead 会话）
- 开始日期：2026-11-26
- 依赖 job / 外部决策：JOB-0124（R1 收口）；`docs/15-performance-and-docs-handoff.md` 的 W0/W1/W2 清单
- 是否可与其他 job 并行：no；原因：W0 触及 README 与多份架构文档的全局数字口径，W1 改 `tests/performance` 唯一实现
- 并行时不会触碰的其他 owned paths：无（本批独占上述路径）

## 2. 目标

让仓库里被引用的"系统数 / SchemaVersion / 快照支持版本 / WorldState 字段数 / IPC 命令数 / 金样条数"与代码一致，把逐系统性能覆盖从 6/47 暴露成真实覆盖矩阵，并给出一次同机 A/B 的 release 基线。

### 对应 capability

- `CAP-027`：系统性能画像与 cadence 成本 —— 本批把"逐系统 measured 6/47"这一事实显式化，并补 `systems_total`/`systems_measured` 等字段。
- `CAP-004`：确定性模拟内核 —— 只涉及报告文本，不触碰内核行为。

### 非目标

- 不做 W3（tick 克隆重构），不做 W4、W5。
- 不改任何 `.rs` 的领域语义、不改 schema、不改快照字节、不重生成金样、不动人口基线。
- 不实现 C1/C2/C3 的真实场景，只如实标注它们当前的状态。
- 不修改 `docs/03-implementation-plan.md`（只保留 JOB-0000–0122 历史）。
- 不修改 `docs/design/world-engine-20261124/`。

## 3. 范围与所有权

### Owned paths

```text
jobs/perf-baseline-w0-w1-w2/**
docs/01-architecture.md
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/07-studio-ui-and-projection.md
docs/10-performance-budgets-and-transport.md
docs/12-material-world-design.md（仅一处数字订正：九段 → 12 字段）
docs/13-world-engine-core-rewrite.md（仅一处数字订正：九段 → 12 字段）
docs/14-execution-spec-v2.md
docs/15-performance-and-docs-handoff.md
README.md
HANDOVER.md
tests/performance/**
Cargo.toml（仅追加 [profile.release-perf]）
```

### Forbidden paths

```text
docs/03-implementation-plan.md
docs/design/world-engine-20261124/**
crates/**（除 tests/performance 外的所有 Rust 源码）
tests/kernel-vectors/golden/**
tests/world-golden/golden/**
tests/population/baseline.json
packages/contracts/src/generated/**
apps/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：**no**
- 说明：W1 只改 `tests/performance` 内部的测量清单与报告字段，报告是测量工具的产物，不是世界契约；W2 只追加一个非默认的 cargo profile，`[profile.release]` 不动。

## 4. 输入与约束

- 必读文档：`docs/15`、`docs/13`、`docs/14`、`docs/05`、`docs/06`（CAP-027）、`docs/10`
- 相关 ADR：ADR-0004
- 当前数据/快照版本：`SchemaVersion::CURRENT = 21`，`SUPPORTED_SCHEMA_VERSIONS = &[21]`
- 不可违反的不变量：
  - 单写者、整数 tick、无全局 RNG、无 `HashMap` 遍历顺序影响结果。
  - 生成物只有一个来源，禁止手改 `packages/contracts/src/generated`。
  - 性能声明必须带机器、profile、输入规模、预热、重复次数与原始结果。
  - 不得伪造 C1/C2/C3 状态。
- 未决事项及采用的默认：
  - JOB 编号 = perf-baseline 批次（用户确认）
  - 逐系统/逐阶段 tick = 200，combined = 1000（用户确认）
  - W2 原始 JSON 留 `.tmp/`，摘要入库（用户确认）
  - `docs/15` 自身旧口径允许只订正数字（用户确认）
- 安全能力：无新增
- 禁止引入的依赖/技术：不新增 crate 依赖，不引入 criterion

## 5. 设计摘要

- 模块与依赖边：W1 只改 `tests/performance` 三文件与其 README；从 `world_sim::systems::ALL_META` 派生系统清单，杜绝手写列表漏系统。
- 状态写者：无变化（`world-sim` 仍是唯一写者）。
- 新命令/事件/proposal：无。
- 失败与降级：若某系统 id 在 `default_registry()` 里找不到，测量直接失败而不是跳过。
- 性能规模与最坏输入：47 个逐系统 run + 47 个逐阶段 run（200 tick）+ 1 次 combined（1000 tick）。
- 回滚方案：本副本无 `.git`，回滚靠改前文件级备份，备份放在 `.tmp/backup-w0/`。

### 行为提取表

| 来源证据 | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `tests/performance/src/measure.rs:246-309` | 手写 `SYSTEM_SPECS` 只列 6 个系统 | 改为从 `ALL_META` 派生 47 个 | 新增断言"派生清单 == ALL_META" |
| `crates/world-sim/src/systems/mod.rs:289` | `ALL_META` 有 47 项 | 报告新增 `systems_total = 47` | 同一断言 |
| `crates/world-store/src/snapshot.rs:82` | `SUPPORTED_SCHEMA_VERSIONS = &[21]` | 文档统一写 21 | 全仓检索旧口径 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`cargo test -p perf-baseline` 全绿；新增"派生系统清单条数 == `ALL_META` 条数"断言。
- 边界/失败：报告字段缺失时序列化必须有明确值（`null` 或 `not_modeled`），不得省略键。
- 确定性/golden：`kernel-vectors` 与 `world-golden` 零 diff。
- 回放/存档：不涉及。
- 权限/安全：不涉及。
- UI/E2E：不涉及。
- 性能：W2 同机 A/B，两个 profile 各 ≥3 次。

### 验收命令（从仓库根运行）

```text
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo run --quiet -p boundary-check -- --check-assets
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
cargo run --quiet -p contracts-gen -- --out .tmp/generated && git diff --no-index --stat --exit-code .tmp/generated packages/contracts/src/generated
cargo test --all-targets
python -m ruff check services/training --select E4,E7,E9,F
python tools/dev/ui-class-check.py
```

`just verify` 整链本机不可达（缺 PowerShell 7，见 verification §7），故按等价底层命令逐条取证。

### 完成定义

- 全仓检索不再出现"37 个系统""18 条 IPC""schema 5/9/13""九段 WorldState""kernel-vectors 44"，除非明确标注为历史记录。
- 逐系统覆盖矩阵是真实跑出来的，不是估的。
- W2 原始数据带机器、profile、输入规模、预热、重复次数。
- `verification.md` 已写实测/推断/未验证/偏差。

## 7. 风险与恢复

- 主要风险：W1 扩到 47 个系统后单次运行显著变长；文档改动较多，容易漏掉某处旧口径。
- 失败检测：全仓 grep 旧口径；`cargo test -p perf-baseline` 的清单断言。
- 回滚步骤：从 `.tmp/backup-w0/` 逐文件还原。
- 备份/数据恢复：见上。
- 需要人工确认的门：W2 若发现 `release-perf` 反而更慢，需人工决定是否保留该 profile。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`tests/performance/` 的覆盖矩阵与 `jobs/perf-baseline 批次/evidence/` 的 A/B 摘要。
- 下一 job 入口：`docs/13` §7 的 R2。
- 若阻塞：blocker / evidence / unblock_condition / resume_trigger / owner_gate 见 `verification.md` §7。
