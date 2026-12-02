# R68 契约：审计写失败时回滚已裁决命令

## 0. 批次

- 批次目录：`jobs/r68-audit-rollback/`
- 上游：R67（命令身份、认证与提交者审计）
- 设计格：`S6-E12` / `S7-E12`（命令闭环）
- CAP：`CAP-122`
- OPEN：`OPEN-48` 的“审计失败后队列残留”边界
- 目标：审计文件写失败时，调用方既拿不到 `ACCEPTED`，也不会在当前会话里留下一条已裁决、未审计的命令
- D 级：**不升 D3**；这是软件工程可靠性补丁，`S6-E12`/`S7-E12` 仍 D2

## 1. 允许修改

- `crates/world-sim/src/session.rs`
- `crates/app-api/src/command.rs`
- `docs/05-domain-runtime-contracts.md` §6.1（只补一句回滚语义）
- `docs/06-feature-matrix.md`（CAP-122 只补回滚语义）
- `docs/09-open-decisions.md` OPEN-48（收窄剩余边界）
- `docs/13-world-engine-core-rewrite.md` R68 段
- `docs/14-execution-spec-v2.md` 测试基线
- `docs/15-144-grid-audit.csv`（S6-E12/S7-E12 的证据指针与日期）
- `docs/16-remaining-work-queue.md`
- `docs/18-d3-feasibility.md`（只补软件证据边界）
- `AGENTS.md`、`README.md`、`HANDOVER.md`
- 本批次目录

## 2. 明确不改

- `WorldState`、`SchemaVersion`（仍 38）、快照格式、`Fingerprint`、RNG、tick 语义。
- `CommandEnvelope`、`commands.wcin`、`commands.decisions`、`commands.actors` 的字节布局。
- 命令裁决规则、玩家命令的落地顺序与 replay 语义。
- 不引入网络服务、OAuth、中心化用户数据库或 UI 登录页。
- 不改弱 R67 的任何断言。

## 3. 问题与方案

R67 的 `submit_player_command_authenticated` 在 `WorldSession::submit_command`
成功之后才写 `inputs/commands.actors`。如果审计写失败：

- 调用方拿到 `INTERNAL`，不会拿到 `ACCEPTED`；
- 但命令已经进入 `queued_commands`、`fresh_decisions`、`decided_commands` 与
  `command_history`，下一次 `advance` 仍可能把它落地。

R68 在 `WorldSession` 增加一个**仅用于提交后失败回滚**的入口：

```rust
pub fn withdraw_command(&mut self, command_id: &CommandId) -> bool
```

- 只有 `fresh_decisions` 里存在该 id 时才动作，避免误删跨进程注入的原裁决；
- 调用方只有在本次提交确实新增了 `fresh_decisions`（`len` 增加）时才撤回；同一
  `command_id` 的重复提交返回缓存裁决、不新增记录，审计再失败也不能把先前那条
  已接受、仍在队列里的命令撤掉；
- 删除该 id 的 `queued_commands`、`fresh_decisions`、`decided_commands` 与
  `command_history`；
- 按原裁决回退 `commands_applied` / `commands_rejected`；
- 不写世界状态、不改 `landed_commands`，因此调用方必须在 `advance` 之前使用；
- `submit_player_command_authenticated` 在审计写失败时调用它，再返回原来的
  `INTERNAL`。

## 4. 验收

- 单测：审计路径为目录导致追加失败时，提交返回 `INTERNAL`，`command_history`
  为空、`commands_applied` 与 `commands_rejected` 都是 0；移除故障后同 id 重试
  成功，证明队列与裁决都被清理。
- 单测：同一 id 第一次接受且审计成功后，把审计文件换成目录再重复提交；返回
  `INTERNAL` 时原命令的 `commands_applied`、`fresh_decisions` 与 `command_history`
  都必须仍是 1，证明重复提交没有误撤回原命令。
- 定向：`cargo test -p app-api command`、`cargo test -p world-sim session`。
- 全量：`cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1`。
- 六臂：`just test-population`，六条 hash 必须不变。
- clippy/fmt/generated/boundaries/repo-map/assets/diff-check。

## 5. 回滚

删除 `withdraw_command` 的调用即回到 R67 的“审计失败返回 `INTERNAL`、但队列可能残留”
行为；`WorldSession` 的队列与裁决语义不变。
