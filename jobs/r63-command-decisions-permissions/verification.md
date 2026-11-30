# r63-command-decisions-permissions 验证

## 1. 实测

### 1.1 定向测试

```text
cargo test -p world-store decision_log -- --test-threads=1
3 passed / 0 failed（118 filtered）
```

```text
cargo test -p world-sim session -- --test-threads=1
26 passed / 0 failed（988 filtered）
```

包含 `a_persisted_decision_is_returned_instead_of_duplicate_command`。

```text
cargo test -p app-api --lib -- --test-threads=1
349 passed / 0 failed
```

包含 `command::tests::an_observer_cannot_submit_a_command` 与
`workspace::tests::reopening_a_world_returns_the_original_command_decision`。

### 1.2 真实 CLI（`.tmp/r63-e2e`）

世界 `cd2a6558ef097276249197751a22a9d7`，3 人，seed 1：

| 步骤 | 读数 | 证据 |
|---|---|---|
| `new` | tick 0，`state_hash=6d332a70…`，generation 1 | `e2e/new.txt` |
| `command order_being r63-e2e-1` | accepted，tick 1，`state_hash=82dbdd63…`，`commands_applied=1` | `e2e/command-first.txt` |
| `info` | tick 1，`decisions=True`（89 字节） | `e2e/info-first.json`、`e2e/first-summary.txt` |
| 控制组复制世界、不提交命令、推进 1 tick | tick 2，`state_hash=f43644c6…` | `e2e/control-summary.txt` |
| 重开原世界、同 id 再提交 | `accepted=true`、`ACCEPTED`、`commands_applied=0`；tick 2 仍是 `f43644c6…` | `e2e/command-duplicate.txt`、`e2e/duplicate-summary.txt` |
| Observer 提交 `r63-e2e-observer` | exit 1，`PERMISSION_DENIED`；世界仍 tick 2 / `f43644c6…` | `e2e/command-observer.txt`、`e2e/observer-summary.txt` |

重复 id 的命令摘要原文：

```text
{"command_id":"r63-e2e-1","from_tick":"1","generation":"3","kind":"command_summary",
 "revision":"2","state_hash":"f43644c677e61805755504ca2bc1e154ee776dd29116ee531d1b426a8df6bf5d",
 "ticks_applied":1,"to_tick":"2"}
```

### 1.2b 拒绝命令的跨进程原裁决（`.tmp/r63-reject`）

同一 3 人 seed 1 世界，提交一条合法信封但目标不存在的 `order_being`：

| 步骤 | 读数 | 证据 |
|---|---|---|
| `command --kind order_being --being AE…Z --intent move --command-id r63-reject-3` | exit 1，`UNKNOWN_BEING`，`commands_rejected=1`，tick 0 | `e2e/reject/command-rejected.txt` |
| `info` | tick 0；`inputs/commands.decisions` 129 字节 | `e2e/reject/info.txt` |
| 重开世界、同 id 再提交 | exit 1，仍是 `UNKNOWN_BEING` 与同一 detail；`commands_rejected=0`；台账仍 129 字节 | `e2e/reject/command-retry.txt` |

拒绝记录不受提交水位限制：这条命令没有推进，快照 tick 仍是 0，如果按
`issued_at_tick < 快照 tick` 过滤就会被当成未提交尾巴丢掉。现在它作为幂等墓碑保留；
已接受记录仍严格按水位过滤。

### 1.3 全量 / 六臂 / clippy / fmt

- 全量：207 段 / 4,138 passed / 9 ignored / 1 filtered，exit 0（2026-11-30 最终复跑 `jobs/r66-e7a-multiseed/test-all-v5.txt`，`--jobs 1 --test-threads=1`）。
- 六臂：`just test-population` 183.7 秒 exit 0，六条哈希与 R56 逐位相同（`e5729176` / `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`）；R63 只改命令旁证与权限，不进人口通路。
- clippy/fmt 见 R66 收口记录。

## 2. 推断

- “返回原裁决”不是“重新落地”：重复 id 的 `commands_applied=0`，且 tick 2 哈希与
  无命令控制组逐位相同；如果命令被二次应用，`treasury_grant`/`order_being` 会改变状态。
- Observer 是在请求解析之前拒绝：`PERMISSION_DENIED` 来自 `submit_player_command`，
  世界 tick 与哈希未变。
- 台账与命令日志的水位语义：命令日志和已接受裁决都只注入 `issued_at_tick < 快照 tick` 的记录；
  拒绝记录不受水位限制（拒绝不改变世界，是同一 `command_id` 的幂等墓碑），所以
  `worldctl` 在拒绝后先写台账再返回，重启后同 id 仍得到原拒绝码。控制组/重复组证明正常已提交
  记录仍被读到。

## 3. 未验证

- 没有多进程同时写台账；`DecisionLog::append` 是“读全量 → 去重 → 追加”，没有文件锁。
- 没有认证、用户目录、每用户角色、审计“谁提交了什么”；`WORLD_ACCESS_ROLE` 只是进程级
  环境变量，任何能启动进程的人都能声明 operator。
- 台账没有分段/压缩；单文件线性增长，等真实体量再处理。
- 没有断电测试；`sync_data` 只证明调用成功。

## 4. 偏差

- 重复 id 的 CLI 语义从 R60 的 `DUPLICATE_COMMAND`（exit 1、不推进）变成 R63 的
  “返回原 `ACCEPTED` 并继续推进 `ticks`”（exit 0、`commands_applied=0`）。这是本批
  有意的语义变更：原裁决已持久化，重试应得到原结果而不是一次新拒绝。
- `Role` 的“无法识别 → Observer”与注释里“部署错误按最保守处理”一致；未设置仍是
  Operator，保持既有 CLI/Studio 行为。

## 5. 剩余风险

- 台账损坏时 `open_world_session` 拒绝打开；没有修复工具。
- 台账追加与命令日志追加、快照保存仍不是同一个文件系统事务；崩溃窗口由提交水位
  缩小，但没有原子 rename/事务日志。
- “多人”仍只是同一台机器上的多个进程各自声明角色，不是协作权限系统。
