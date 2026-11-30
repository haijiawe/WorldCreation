# r63-command-decisions-permissions 契约

## 1. 身份与状态

- job_id：`r63-command-decisions-permissions`
- 状态：passed
- owner：dev-agent
- 开始日期：2026-11-30
- 依赖 job / 外部决策：R43/R59/R60 已让 `command_id` 跨进程去重，但只返回 `DUPLICATE_COMMAND`；R62 已让日志分段并建立提交水位。用户要求把 OPEN-48 剩余两项一起做掉。
- 是否可与其他 job 并行：no；会改 `world-sim::session` 的提交路径与 `app-api` 的命令入口
- 并行时不会触碰的其他 owned paths：—

## 2. 目标

1. 同一个 `command_id` 在重启后返回**第一次的裁决**（接受/拒绝码与说明），而不是把“已裁决过”误报成一次新拒绝。
2. 给进程一个显式的只读角色：`WORLD_ACCESS_ROLE=observer` 时，提交命令、推进、建世界都被拒绝；未设置时保持既有 operator 行为。
3. 裁决台账与命令日志使用同一个提交水位：只注入 `issued_at_tick < 快照 tick` 的记录，领先快照的尾巴不进入新会话。

### 对应 capability

- `CAP-122`：玩家命令与交互闭环；本批补裁决持久化与最小权限门，不新增命令种类。

### 非目标

- 不做用户目录、登录、认证、每用户角色、审计“谁提交了什么”；角色只是进程级声明。
- 不做裁决台账分段；台账是每条命令一条的小文件，等真实体量再分段。
- 不改 schema、快照格式、命令编码、RNG、tick 顺序、`CommandEnvelope` payload。
- 不改变“同一 id 不二次落地”的既有语义；只改变返回值。

## 3. 范围与所有权

### Owned paths

```text
crates/world-domain/src/decision.rs
crates/world-domain/src/lib.rs
crates/world-store/src/decision_log.rs
crates/world-store/src/lib.rs
crates/world-sim/src/session.rs
crates/world-sim/src/command.rs
crates/app-api/src/access.rs
crates/app-api/src/lib.rs
crates/app-api/src/catalog.rs
crates/app-api/src/command.rs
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
jobs/r63-command-decisions-permissions/
```

### Forbidden paths

```text
crates/world-store/src/{input_log,saves,snapshot,archive,layout}.rs
crates/world-sim/src/{birth,health}.rs
apps/studio/**
assets/content/**
docs/15-144-grid-audit.csv
docs/design/world-engine-20261124/**
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
- 新增 `<world>/inputs/commands.decisions` 文件，magic `WCDECSN\0`、version 1、逐条 `len(u32)+postcard(CommandDecisionRecord)`。
- 新增环境变量 `WORLD_ACCESS_ROLE`；未设置时行为不变。

## 4. 输入与约束

- 必读文档：`AGENTS.md`、`docs/05` §6.1、`docs/09` OPEN-48、`docs/08-security-capabilities.md`。
- 当前数据/快照版本：`SchemaVersion=38`，`GeneratorVersion=4`。
- 不可违反的不变量：`world-sim` 是唯一世界状态写入方；台账不是世界状态，不参与 `state_hash`；同一输入日志 + 同一裁决台账得到同一结果。
- 未决事项及采用的默认：OPEN-48 的“跨进程原裁决结果”与“权限分级 v1”按本契约实现；“多人/认证”保留 OPEN。
- 安全能力：只新增进程级只读角色；不新增网络、文件或模型能力。

## 5. 设计摘要

### 5.1 裁决台账

- `CommandDecisionRecord { command: CommandEnvelope, decision: CommandDecision }`，`CommandDecision::Accepted { kind, decided_at_tick }` 或 `Rejected { code, detail }`。
- 文件只追加、按 `command_id` 去重；同一 id 出现两次视为损坏并拒绝。
- `load_committed(baseline)` 过滤 `issued_at_tick < baseline`，与 R62 的命令日志水位一致。

### 5.2 会话

- `WorldSession` 增加 `persisted_decisions` 与 `fresh_decisions`；`attach_command_decisions()` 注入已提交台账，`fresh_command_decisions()` 交给调用方追加。
- `submit_command` 的顺序：内存已裁决 → 持久裁决（还原原 `CommandOutcome`）→ 历史同 id（`DUPLICATE_COMMAND`）→ 正常裁决。
- 还原持久裁决时 `commands_applied` 不增加、`fresh_decisions` 为空，避免同一条命令被记两次。

### 5.3 角色门

- `Role::{Observer, Operator}`；`WORLD_ACCESS_ROLE` 未设置 → Operator；显式 `observer`/`readonly`/`read-only` → Observer；无法识别 → Observer（部署错误按最保守处理）。
- Observer 在解析请求之前拒绝 `submit_player_command`，并拒绝 `Workspace::create_world` 与 `advance_world`；错误码 `PERMISSION_DENIED`。
- Operator 行为与 R62 完全一致。

### 5.4 写入顺序

`advance_of` 的顺序改为：裁决台账 → 命令日志 → 推进 → 保存。台账写失败同样不推进；打开世界时台账与日志都用快照 tick 过滤。

## 6. 测试与验收

### 必须新增/更新的测试

- `decision_log`：round-trip 去重、`load_committed` 水位、截断拒绝。
- `world-sim`：`a_persisted_decision_is_returned_instead_of_duplicate_command`。
- `app-api`：`an_observer_cannot_submit_a_command`、`reopening_a_world_returns_the_original_command_decision`。
- 全量、六臂、clippy/fmt。

### 验收命令

```text
cargo test -p world-store decision_log -- --test-threads=1
cargo test -p world-sim session -- --test-threads=1
cargo test -p app-api --lib -- --test-threads=1
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
just test-population
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
git diff --check
```

### 完成定义

- 重启后同一 `command_id` 返回原裁决，不二次落地。
- 显式 observer 不能写；默认 operator 行为不变。
- 台账不进入世界哈希；schema/快照/命令编码不变。
- `verification.md` 写实测/推断/未验证/偏差；OPEN-48 只剩“多人/认证”。

## 7. 风险与恢复

- 主要风险：把“返回原裁决”误当成“命令重新落地”；测试必须断言 `commands_applied` 不增加。
- 失败检测：CLI 重复 id 返回原 `ACCEPTED` 且 tick 只推进一次；台账截断时打开世界拒绝。
- 回滚：删除 `commands.decisions` 即可回到 R62 的 `DUPLICATE_COMMAND` 语义；代码 `git revert`。
- 备份/数据恢复：台账只追加，不删除旧记录；损坏时人工移走文件，世界仍可打开（但失去原裁决）。

## 8. 交接

- 完成后哪些路径供下一 job 使用：`DecisionLog` 与 `Role` 作为后续用户目录/审计的接入点；当前没有每用户身份。
