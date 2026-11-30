# R59 契约：Studio 命令日志持久化（OPEN-48 剩余项）

- 状态：passed（2026-11-30）
- 开工日期：2026-11-30
- 依赖：R43（`world-store::input_log`、`WorldSession::command_history`）、R45（Studio 真实窗口端到端配方）
- 关联：`docs/09` OPEN-48、`docs/05` §6.2、`docs/10` 存档与传输、CAP-122

## 1. 问题

R43 只让 `worldctl command` 在保存成功后追加 `<world>/inputs/commands.wcin`；Studio/Tauri 的
`player_command` 只把命令交给会话，下一次 `advance_world` 保存后**不写日志**，所以 Studio
产生的命令世界在新进程里仍然不可重放。`docs/09` 的 OPEN-48 因此只收窄、未关闭。

## 2. 目标

在不改 schema、快照格式、命令裁决语义与 RNG 的前提下，让 `Workspace::advance_world` 在
**保存成功之后**把当前会话的命令历史追加到该世界的 `inputs/commands.wcin`，按
`command_id` 去重；这样 Studio 与 `worldctl` 写出的日志形状一致，`worldctl replay` 可以
直接读回。

## 3. 范围与所有权

### Owned paths

```text
crates/app-api/src/command.rs
crates/app-api/src/workspace.rs
jobs/r59-studio-command-log/**
docs/09-open-decisions.md（只改 OPEN-48 一行状态与剩余项）
docs/13-world-engine-core-rewrite.md（追加 R59 小节与状态行）
docs/16-remaining-work-queue.md（追加 R59 队列条）
AGENTS.md / README.md / HANDOVER.md（只同步批次号与基线）
```

### Forbidden paths

```text
crates/world-store/src/input_log.rs   # R43 的格式与 API，本批不改
crates/world-sim/src/command.rs       # 裁决语义，本批不改
crates/world-sim/src/session.rs       # 命令历史语义，本批不改
docs/15-144-grid-audit.csv            # 等级不变
```

### 共享契约变更

- 不改 DTO/schema/RNG/tick 顺序/快照格式。
- 新增的持久化文件是 R43 已存在的 `inputs/commands.wcin`，格式与版本都不变。

## 4. 输入与约束

- 必读：`docs/09` OPEN-48、`docs/13` R43、`crates/world-store/src/input_log.rs`、
  `crates/world-sim/src/session.rs` 的 `command_history`/`submit_command`。
- 当前数据/快照版本：`SchemaVersion::CURRENT = 38`。
- 不变量：
  - 命令信封只在**状态已经保存**之后追加，日志不得领先于快照；
  - 同一 `command_id` 只出现一次；
  - 被拒绝的命令也要记录（它会写 `command.rejected` 事件，属于世界事实）；
  - 没有命令的推进不创建日志文件；
  - 日志写失败必须返回显式错误，不能静默成功。
- 默认：日志写失败时返回 `ApiError::internal`，消息明确“世界已推进并保存，但命令日志
  未写入”；不做回滚（快照已经提交，回滚会丢 tick）。这是与 R43 `worldctl` 相同的
  contradiction 语义，本批不引入新事务层。
- 安全：日志是本地输入事实，不含模型凭据；路径由 `WorldPaths` 固定。

## 5. 设计摘要

- 模块与依赖边：`app-api::command::record_command_history` 读取
  `WorldSession::command_history()`，用 `world_store::CommandLog` 读旧日志、按
  `command_id` 去重后追加新信封；`app-api::workspace::advance_of` 在
  `advance_requested` 保存成功后调用它。
- 状态写者：日志不是世界状态，不参与 `Fingerprint`；tick 仍只由 `WorldSession` 推进。
- 新命令/事件/proposal：无。
- 失败与降级：日志读/写失败 map 成 `ApiError::internal`，保留已保存的世界；调用方重试
  `advance_world` 会再写一次，去重保证不重复。
- 回滚：删除 `jobs/r59` 与两处代码改动即可；已写出的 `commands.wcin` 可手工删除，
  不影响快照加载。

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：`Workspace::submit_player_command`（`order_being` 接受）→ `advance_world` 后
  `CommandLog::load` 恰有一条，`command_id` 与提交一致。
- 边界/失败：被拒绝的 `order_being`（未知 being）也进日志；同 `command_id` 重试不重复；
  没有命令的推进不创建文件。
- 确定性/golden：日志内容用 postcard 往返，比较 `CommandEnvelope` 全等；不改六臂。
- 回放/存档：日志写入点必须在 `advance_requested` 保存成功之后；用测试证明
  `submit_player_command` 单独不创建日志。
- 权限/安全：无新增权限面。
- UI/E2E：如有时间，用 R45 的 `studio-host.exe` 窗口发一条命令并推进，检查
  `commands.wcin`；至少要有 `app-api` 真实 `Workspace` 路径测试。
- 性能：日志追加是 O(已有记录) 去重 + O(新记录) 写；不测大规模。

### 验收命令

```text
cargo test -p app-api --lib workspace::tests::advance_world_records_submitted_commands
cargo test -p app-api --all-targets
cargo fmt --all --check
cargo clippy -p app-api --all-targets -- -D warnings
node jobs/grid-audit-v2/verify-grid-audit.mjs
```

全量门禁按仓库惯例使用 `--jobs 1 --test-threads=1`，并设 `TMP`/`TEMP` 到
`%LOCALAPPDATA%\wc-test-temp`。

## 7. 风险与恢复

- 主要风险：日志写失败发生在快照保存之后，调用方会看到错误但世界已前进；这与 R43
  的 `worldctl` 相同，文档必须如实写。
- 失败检测：`CommandLog::load` 对坏魔数/截断记录报错；`advance_world` 把它转成
  `INTERNAL` 并带 correlation id。
- 回滚：删除日志文件或 `git revert` 本批；快照无 schema 变化。
- 需要人工确认：无。

## 8. 交接

- 完成后：Studio 与 `worldctl` 共用同一种命令日志；`OPEN-48` 只剩“日志分段、保存与日志
  原子性、跨进程幂等、权限分级、多人”。
- 下一 job：日志分段或命令权限分级，二选一。
