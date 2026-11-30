# r60-cross-process-command-idempotence 契约

## 1. 身份与状态

- job_id：`r60-cross-process-command-idempotence`
- 状态：passed
- owner：MainAgent
- 开始日期：2026-11-30
- 完成日期：2026-11-30
- 依赖 job / 外部决策：R31（命令闭环）、R43（CLI 命令日志）、R59（Studio 命令日志）；无新的外部决策
- 是否可与其他 job 并行：no；本批会改 `world-sim::WorldSession::submit_command` 与 `app-api`/`worldctl` 的打开路径
- 并行时不会触碰的其他 owned paths：无

## 2. 目标

世界在新进程打开时读回 `inputs/commands.wcin` 并注入会话；同一个 `command_id` 在新进程再次提交时返回稳定的 `DUPLICATE_COMMAND` 拒绝，不重新裁决、不写第二条事实。可观察结果是重启后的重试不会把同一条命令应用两次。

### 对应 capability

- `CAP-122`：玩家命令与交互闭环（R31；本批补跨进程幂等）

### 非目标

- 不做日志分段、保存与日志的原子提交、权限分级/多人。
- 不持久化 `CommandOutcome`；跨进程重复 id 返回拒绝码，不承诺复现第一次的 `ACCEPTED` 载荷。
- 不改 schema、快照格式、RNG、tick 顺序或命令 payload。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/world-sim/src/command.rs
crates/world-sim/src/session.rs
crates/world-sim/src/lib.rs
crates/world-sim/tests/command_replay.rs
crates/app-api/src/catalog.rs
crates/app-api/src/workspace.rs
tools/dev/worldctl/src/commands.rs
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/09-open-decisions.md
docs/13-world-engine-core-rewrite.md
docs/14-execution-spec-v2.md
docs/16-remaining-work-queue.md
AGENTS.md
README.md
HANDOVER.md
jobs/r60-cross-process-command-idempotence/
```

### Forbidden paths（即使相关也不改）

```text
crates/world-store/src/input_log.rs（日志格式不变）
crates/world-domain/src/command.rs（payload/拒绝码类型不变）
docs/15-144-grid-audit.csv（本批不改 D 级）
apps/studio/**（无 UI 变更）
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no
- 若 yes：不适用。只新增一个拒绝码常量与打开时的日志注入。

## 4. 输入与约束

- 必读文档：`docs/05` §6.1、`docs/06` CAP-122、`docs/09` OPEN-48、`docs/13` R31/R43/R59、`docs/14` §5
- 相关 ADR：ADR-0004
- 当前数据/快照版本：`SchemaVersion=38`、`GeneratorVersion=4`
- 不可违反的不变量：同一构建、同一初始快照、同一命令日志必须得到同一快照哈希；命令重复不得产生第二条 `command.accepted`
- 未决事项及采用的默认：跨进程重复 id 采用“拒绝且不重放”，因为当前日志只存信封、不存裁决结果；把“复现原裁决”留给后续批次
- 安全能力：无新权限；仍只接受已登记的命令 kind
- 禁止引入的依赖/技术：不新增 crate、不改 `world-store` 文件格式

## 5. 设计摘要

- 模块与依赖边：`world-sim` 新增 `DUPLICATE_COMMAND` 与 `submit_command` 的历史守卫；`app-api::catalog::open_world_session` 与 `worldctl player_command` 在打开后读 `CommandLog` 并 `attach_command_history`
- 状态写者：仍是 `world-sim`；日志只作输入事实，不参与 `state_hash`
- 新命令/事件/proposal：无。`DUPLICATE_COMMAND` 只出现在返回值，不写事件
- 失败与降级：日志损坏时打开世界返回 `INTERNAL`/`contradiction`，不静默当作无历史；日志不存在时保持旧行为
- 性能规模与最坏输入：每次打开多读一遍命令日志；日志是本地线性文件，命令数远小于 tick 数
- 回滚方案：移除 `attach_command_history` 调用与 `DUPLICATE_COMMAND` 守卫即可回到 R59 行为；不涉及状态迁移

### 行为提取表（领域 job 必填）

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `WorldSession::attach_command_history` / `command_replay.rs` | 注入历史后 `replay_to` 可复现命令世界 | 打开世界时自动注入日志 | `reopening_a_world_attaches_its_command_log` |
| `WorldSession::submit_command` 的 `decided_commands` 短路 | 同会话同 id 返回第一次结果 | 保持；新进程没有 `decided_commands` | 原 R31 测试 |
| R59 的 `record_command_history` 只按日志去重 | 重启后同 id 仍可能重新裁决 | 历史中已有的 id 返回 `DUPLICATE_COMMAND`，不排队、不写事实 | `a_reopened_session_refuses_a_command_id_that_is_already_in_its_history` |
| R43 `worldctl command` 只写日志、不注入 | CLI 重启后同 id 可重复应用 | `player_command` 打开后注入日志 | `worldctl` 真实命令重试证据 |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：重启后提交新 id 仍可接受并落地
- 边界/失败：重启后同 id 返回 `DUPLICATE_COMMAND`，世界哈希与无重复命令的对照相同
- 确定性/golden：同一保存、同一日志打开两次得到同一状态
- 回放/存档：`worldctl replay` 仍 `first_divergence=null`
- 权限/安全：无
- UI/E2E：真实 `worldctl command` 重试；如时间允许，Studio 重启 IPC 重试
- 性能（如有）：不做基准，只记录打开时多读日志

### 验收命令（从仓库根运行）

```text
cargo test -p world-sim --test command_replay -- --test-threads=1
cargo test -p app-api --all-targets -- --test-threads=1
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy -p world-sim -p app-api --all-targets -- -D warnings
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

### 完成定义

- 对应 CAP 有真实入口和证据。
- 无越界依赖，生成物无 diff。
- 涉及状态时 golden/replay/round-trip 通过。
- `verification.md` 已写实测/推断/未验证/偏差。
- 未完成项明确保留为后续 job，不隐藏在注释/TODO。

## 7. 风险与恢复

- 主要风险：把命令历史注入所有打开路径后，`advance` 从 `history_injected` 分支重新裁决当前 tick 的命令。若保存点正好落在“命令已裁决、尚未落地”的 tick，重开后会按同一输入再裁决一次；本批用“已落地命令的 issued_at_tick < 当前 tick”边界测试守住，仍不覆盖所有中间保存时序。
- 失败检测：同 id 重试导致事件数增加、哈希与对照分叉、`worldctl replay` 出现 `first_divergence`。
- 回滚步骤：删除打开路径的 `attach_command_history` 调用与 `DUPLICATE_COMMAND` 守卫。
- 备份/数据恢复：不改快照；日志损坏时保留原文件并拒绝打开，不自动截断。
- 需要人工确认的门：无。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`world-sim::WorldSession` 的历史注入语义、`app-api::catalog::open_world_session`、`worldctl player_command`；下一批可做日志分段/保存日志原子性或权限分级。
