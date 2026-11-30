# r60-cross-process-command-idempotence 验证

## 1. 结论

`passed`。R60 把命令日志从“可重放”推进到“新进程打开时先注入、同一个 `command_id` 不再二次落地”：
`app-api::catalog::open_world_session` 与 `worldctl player_command` 在 `start` 前读取
`<world>/inputs/commands.wcin` 并 `attach_command_history`；`WorldSession::submit_command` 对历史里
已有的 id 返回 `DUPLICATE_COMMAND` 拒绝，不重新裁决、不排队、不写事实。真实 `studio-host.exe`
重启后同 id 也返回该拒绝，日志与世界都不变。没有改 schema、快照格式、命令 payload、RNG、tick
顺序或 `world-store` 日志格式。

本批只补 OPEN-48 的“跨进程幂等”一项；日志分段、保存/日志原子性、跨进程持久化原裁决结果、
权限分级仍未做。

## 2. 已实测

### 2.1 world-sim 定向

命令：

```text
cargo test -p world-sim --test command_replay -- --test-threads=1
```

输出：`3 passed; 0 failed`（`world-sim-command-replay.txt`）。新增
`a_reopened_session_refuses_a_command_id_that_is_already_in_its_history`：

- 注入 1 条历史后提交同 id，返回 `Rejected { code: DUPLICATE_COMMAND }`；
- 世界 `Fingerprint` 不变，`command_history().len()` 仍是 1，`commands_rejected()` 仍是 0；
- 推进 1 tick 后与“同一目标代、注入同一历史、不提交重复命令”的对照逐位同哈希。

### 2.2 app-api 定向与全量

命令：

```text
cargo test -p app-api workspace::tests::reopening_a_world_refuses_a_command_id_already_in_its_log -- --test-threads=1
cargo test -p app-api --all-targets -- --test-threads=1
```

输出：定向 `1 passed; 0 failed`（`app-api-reopen.txt`）；全量 `345 passed; 0 failed`
（`app-api-all-targets.txt`，R59 为 344，本批加 1 条）。测试先提交 `cmd-reopen-1`、推进 1 tick
写日志，再关掉 `Workspace`；新 `Workspace` 用同 id 提交，得到 `accepted=false`、
`code=DUPLICATE_COMMAND`、`commands_applied=0`。

### 2.3 真实 CLI 端到端

目录 `.tmp/r60-e2e`，世界 `040825d0c5518aeeb521cee09e106ca8`（seed 1、`realistic_earth`、28 人）：

| 步骤 | 命令 | 结果 |
|---|---|---|
| 初始 | `worldctl new --seed 1` | tick 0 `f30a5f5c…` |
| 第一次 | `command --command-id r60-dup-1 --kind order_being --intent forage --ticks 1` | exit 0，`ACCEPTED`，tick 1 `9545cefa…`，日志 75 字节 |
| 重复 | 同 id、同 payload | **exit 1**，`DUPLICATE_COMMAND`，`commands_applied=0`，世界仍 tick 1 |
| 重放 | `replay --to 1` | exit 0，`first_divergence=null`，`final_hash=9545cefa…` |
| 新 id | `r60-dup-2` | exit 0，`ACCEPTED`，tick 2 `61c8e527…`，日志 140 字节 |
| 重放 | `replay --to 2` | exit 0，`first_divergence=null`，`final_hash=61c8e527…` |

证据文件：`command-first.txt`、`command-dup.txt`、`info-after-dup.txt`、`replay.txt`、
`command-new-id.txt`、`replay-2.txt`、`worldctl-build.txt`。

损坏日志：复制世界为 `.tmp/r60-e2e/world-corrupt`，向 `inputs/commands.wcin` 追加 1 字节，
`worldctl command --command-id r60-corrupt` **exit 1**，stderr 为
`could not read the command log: 命令日志格式错误：记录长度字段被截断`；随后 `worldctl info`
仍是 tick 2 `61c8e527…`，没有前进（`command-corrupt.txt`、`info-corrupt.txt`）。这证明日志损坏
时打开路径拒绝，不静默当成空历史。

### 2.4 真实 Studio 重启（`studio-host.exe` + WebView2 + Tauri IPC）

用 R59 的 28 人世界做“重启后重试同 id”的真实入口验证：

- 数据目录：`.tmp/r60-studio-e2e/data`（从 R59 的 `cd2a6558…` 世界复制，起始 tick 2、
  日志 75 字节、历史含 `e2e-r59-1`）；
- 宿主：重新构建的 `apps/studio/src-tauri/target/debug/studio-host.exe`（2026-11-30 19:55:27，
  含 R60 的 `app-api`）；`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`；
- 前端：`node node_modules/vite/bin/vite.js --port 1420 --strictPort`；
- 通过 `Runtime.evaluate` 调 `window.__TAURI_INTERNALS__.invoke`。

| # | 动作 | 读数 |
|---|---|---|
| 1 | `invoke('list_worlds')` | `cd2a6558…`，tick 2、revision 2 |
| 2 | `player_command` 同 `e2e-r59-1` / `order_being` / `forage` | `code=DUPLICATE_COMMAND`、`accepted=false`、`commands_applied=0`、`commands_rejected=0`、tick 2；日志仍 **75 字节** |
| 3 | `advance_world(1)` | tick 2→3、events 7、`a671e951a93db3087d1f2e9b8427d46a80b8396cbc3840aebac1822d891cb0ba`；日志仍 **75 字节** |
| 4 | 跨进程 `worldctl replay --to 3` | exit 0、`first_divergence=null`、`final_hash=a671e951…` |

宿主日志对应行：

```text
player_command ok ... command_id=e2e-r59-1 kind=order_being code=DUPLICATE_COMMAND accepted=false tick=2 session=reused
advance_world ok ... from_tick=2 to_tick=3 events=7 ... state_hash=a671e951…
```

这条真实入口证明：Studio 进程重启后，`open_world_session` 注入磁盘日志，Tauri `player_command`
对同 id 返回拒绝，世界与日志都没有被第二次改动；随后正常推进仍可重放。

### 2.5 全量

命令：

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
```

结果：**207 段 / 4,114 passed / 0 failed / 9 ignored / 1 filtered，exit 0**
（`test-all.txt`、`test-all-exit.txt`）。R59 为 4,112；本批新增 world-sim 1 条与 app-api 1 条。

### 2.6 六臂

命令：`just test-population`。结果 **196.7 秒 exit 0**（`test-population.txt`、
`test-population-exit.txt`）。六条 `state_hash` 与 R56/R59 逐位相同：

```text
trade_off   e5729176…  alive=746 births=0 deaths=254
trade_on    ec4eaf57…  alive=988 births=0 deaths=12
movement_on 014663d3…  alive=988 births=0 deaths=12
world_live  eb9f7123…  alive=988 births=0 deaths=12
forage_only a606e5c0…  alive=988 births=0 deaths=12
nature_live 9abc1b6d…  alive=988 births=0 deaths=12
```

`grain_by_location`、transport 四项、逐地点死亡与 band 宽度均未改。

### 2.7 其他门禁

- `cargo fmt --all --check`：exit 0（`fmt.txt`）。
- `cargo clippy -p world-sim -p app-api -p worldctl --all-targets -- -D warnings`：exit 0（`clippy.txt`）。
- `node jobs/grid-audit-v2/verify-grid-audit.mjs`：**16 PASS / 0 FAIL**（`grid-audit.txt`）。
- `git diff --check`：exit 0（`diff-check.txt`，可能含 `docs/16` CRLF 提示）。

## 3. 推断（未直接实测）

- 日志损坏时 app-api 返回 `INTERNAL` 是代码路径推断；实测的是 CLI 的
  `ToolError::contradiction` exit 1、Studio 入口未单独造损坏日志，以及“世界未前进”。

## 4. 未验证

- 没有测“保存成功、日志写失败”的窗口；这是 R59 已登记的原子性缺口，R60 未改变。
- 没有测多客户端并发提交不同 id、日志同时追加的竞态。
- 没有测同一个 id 在“日志已写、快照未保存”或“快照已保存、日志未写”的崩溃点行为。
- 没有做 1000 人或多年命令世界的重启重试；本批证据是 28 人 tick 0→3（CLI 0→2、Studio 2→3）。
- 没有做 Studio 的 UI 点击路径（`CommandPanel` 按钮）；真实入口是 Tauri IPC `player_command`，
  与 R59 的验证方式一致。

## 5. 偏差

- `just test-population` 本批 **196.7 秒**，R59 为 212.9 秒；六条哈希逐位不变，耗时差异按机器负载
  记录，不声明加速。
- 重复 id 在 CLI 的 exit code 是 **1**（`worldctl` 把 `Rejected` 当“结果与预期不符”），不是 0；
  这是既有 CLI 约定，不是新错误。
- `app-api --all-targets` 从 344 涨到 345，是全量 4,112→4,114 的两条新测试之一；另一条在
  `world-sim`。

## 6. 剩余风险

- **打开即注入改变了正常 `advance` 的分支**：只要 `<world>/inputs/commands.wcin` 存在且有记录，
  `open_world_session` 就会设 `history_injected=true`，`advance` 走“从历史重新裁决”的分支而
  不是 `queued_commands`。R43 只把这条分支用于 `replay_to`；R60 把它扩到正常打开。现有 E2E
  （tick 0→2）与六臂（无命令日志）没有暴露分叉，但“命令已裁决、尚未落地时保存”的中间时序仍未
  覆盖。
- 跨进程重复 id 返回的是拒绝，不是第一次的 `ACCEPTED` 载荷；调用方不能把“重启后重试”当作
  可重入成功。文档已写明。
- 日志仍是单文件线性增长、保存与日志非同事务；R60 没有改变 OPEN-48 的这两项。

## 7. 证据文件

```text
jobs/r60-cross-process-command-idempotence/contract.md
jobs/r60-cross-process-command-idempotence/verification.md
jobs/r60-cross-process-command-idempotence/world-sim-command-replay.txt
jobs/r60-cross-process-command-idempotence/app-api-reopen.txt
jobs/r60-cross-process-command-idempotence/app-api-all-targets.txt
jobs/r60-cross-process-command-idempotence/test-all.txt
jobs/r60-cross-process-command-idempotence/test-all-exit.txt
jobs/r60-cross-process-command-idempotence/test-population.txt
jobs/r60-cross-process-command-idempotence/test-population-exit.txt
jobs/r60-cross-process-command-idempotence/clippy.txt
jobs/r60-cross-process-command-idempotence/fmt.txt
jobs/r60-cross-process-command-idempotence/grid-audit.txt
jobs/r60-cross-process-command-idempotence/diff-check.txt
jobs/r60-cross-process-command-idempotence/worldctl-build.txt
jobs/r60-cross-process-command-idempotence/studio-host-build.txt
jobs/r60-cross-process-command-idempotence/studio-e2e/list-worlds.txt
jobs/r60-cross-process-command-idempotence/studio-e2e/player-command-duplicate.txt
jobs/r60-cross-process-command-idempotence/studio-e2e/advance-after-duplicate.txt
jobs/r60-cross-process-command-idempotence/studio-e2e/replay-to3.txt
jobs/r60-cross-process-command-idempotence/studio-e2e/studio-host.out.log
jobs/r60-cross-process-command-idempotence/studio-e2e/vite.out.log
jobs/r60-cross-process-command-idempotence/e2e/new.txt
jobs/r60-cross-process-command-idempotence/e2e/being.txt
jobs/r60-cross-process-command-idempotence/e2e/command-first.txt
jobs/r60-cross-process-command-idempotence/e2e/command-dup.txt
jobs/r60-cross-process-command-idempotence/e2e/info-after-dup.txt
jobs/r60-cross-process-command-idempotence/e2e/replay.txt
jobs/r60-cross-process-command-idempotence/e2e/command-new-id.txt
jobs/r60-cross-process-command-idempotence/e2e/replay-2.txt
jobs/r60-cross-process-command-idempotence/e2e/command-corrupt.txt
jobs/r60-cross-process-command-idempotence/e2e/info-corrupt.txt
```

`.tmp/r60-e2e` 是 gitignore 的本地世界；上面 `e2e/` 是同一批输出的归档副本，随提交。
