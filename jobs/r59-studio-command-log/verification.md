# R59 验证：Studio 命令日志持久化

- 批次：`r59-studio-command-log`
- 日期：2026-11-30
- 状态：`passed`
- 关联：OPEN-48（从“Studio 路径不写日志”收窄为“日志分段/原子性/跨进程幂等/权限分级”）

## 1. 改了什么

1. `crates/app-api/src/command.rs` 新增 `record_command_history(world_root, session)`：
   - 读 `WorldSession::command_history()`；空历史直接返回 0，不创建文件；
   - 读旧 `CommandLog`，按 `command_id` 建集合，只追加新信封；
   - 返回实际写入条数；坏日志/写失败返回 `InputLogError`。
2. `crates/app-api/src/workspace.rs` 的 `advance_of` 在
   `crate::advance::advance_requested`（内部负责保存快照）成功之后调用它；失败映射成
   `ApiError::internal`，消息写明“世界已推进到 tick N 并保存，但命令输入日志没有写进去”。
3. `advance_world` 的文档补了这条 `Internal` 语义：世界可能已保存，错误只说明日志没落盘。
4. 新增两条 `workspace` 单测：
   - `advance_world_records_submitted_commands_after_the_save`；
   - `advancing_a_world_without_commands_does_not_create_a_command_log`。

没有改 `world-store/src/input_log.rs`、`world-sim/src/command.rs`、`world-sim/src/session.rs`、
schema、快照格式、RNG 或命令裁决顺序。

## 2. 定向测试

```text
cargo test -p app-api --lib workspace::tests::advance_world_records_submitted_commands -- --test-threads=1
=> 1 passed; 0 failed; 343 filtered out
cargo test -p app-api --lib workspace::tests::advancing_a_world_without_commands_does_not_create_a_command_log -- --test-threads=1
=> 1 passed; 0 failed; 343 filtered out
```

证据：`jobs/r59-studio-command-log/targeted-command-log.txt`、
`targeted-command-log-empty.txt`。

第一条测试覆盖：提交命令后日志仍不存在（提交只排队）→ 推进保存后日志恰 1 条 → 同
`command_id` 重试不重复 → 第二次无命令推进仍 1 条 → 被拒绝的未知 being 命令也写日志（第 2 条）。
第二条测试证明没有命令的推进不会创建空 `commands.wcin`。

## 3. `app-api` 全目标

```text
cargo test -p app-api --all-targets -- --test-threads=1
=> 344 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

证据：`jobs/r59-studio-command-log/app-api-all-targets.txt`。

## 4. 真实 Studio 端到端（`studio-host.exe` + WebView2 + Tauri IPC）

环境：

- 数据目录：`.tmp/r59-e2e/data`，世界 `cd2a6558ef097276249197751a22a9d7`（seed 1、tick 0、
  初始 `a5a1d13b…`）；
- 前端：`node node_modules/vite/bin/vite.js --port 1420 --strictPort`；
- 宿主：`apps/studio/src-tauri/target/debug/studio-host.exe`，`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`；
- 通过 `Runtime.evaluate` 调 `window.__TAURI_INTERNALS__.invoke`，读真实 Tauri 命令返回值与磁盘。

| # | 动作 | 读数 |
|---|---|---|
| 1 | `invoke('list_worlds')` | `[{"world_id":"cd2a6558…","tick":"0","revision":"0"}]` |
| 2 | `invoke('projection_query', {request:{view:'being_list',limit:1}})` | 第一位 `AEAAAA…`、地点 `AJAAAA…`（tropical_rainforest site 1） |
| 3 | `invoke('player_command', {request:{command_id:'e2e-r59-1',kind:'order_being',being:'AEAAAA…',intent:'forage'}})` | `ACCEPTED`、tick 0、`commands_applied=1`；磁盘 **`inputs/commands.wcin` 不存在** |
| 4 | `invoke('advance_world', {ticks:1})` | 0 → 1、events 47、`6d18cf34300f6546db95db6fc32cc499258a9941c2d63e16794c1c7d2528c2e8`；日志出现，**75 字节** |
| 5 | 跨进程 `worldctl replay --to 1` | `first_divergence=null`、`ticks_compared=1`、`final_hash=6d18cf34…` |
| 6 | 移走日志，再 `replay --to 1` | `replay_divergence`、actual `8eea77231fb043cae84de435e3548884b565ae1e86b322858e632211ffca9f87`、exit 1 |
| 7 | 恢复日志；同 `command_id` 重试 + `advance_world` 到 2 | 仍是 `ACCEPTED`；tick 2 `e6003bc3f64b81fc1abdf8d94448b02ad468d6f49eb6b8a7ed976b2d7a8df229`；日志仍 **75 字节** |
| 8 | `worldctl replay --to 2` | `first_divergence=null`、`final_hash=e6003bc3…` |

宿主日志 `studio-host.out.log` 的对应行：

```text
player_command ok command_id=e2e-r59-1 kind=order_being code=ACCEPTED accepted=true tick=0
advance_world ok from_tick=0 to_tick=1 events=47 state_hash=6d18cf34…
player_command ok command_id=e2e-r59-1 kind=order_being code=ACCEPTED accepted=true tick=1
advance_world ok from_tick=1 to_tick=2 events=7 state_hash=e6003bc3…
```

证据文件：

- `jobs/r59-studio-command-log/e2e-list-worlds.txt`
- `e2e-being-list.txt`
- `e2e-player-command.txt`
- `e2e-advance.txt`
- `e2e-replay.txt`
- `e2e-replay-without-log.txt`
- `e2e-dedupe-advance.txt`
- `e2e-replay-to2.txt`
- `studio-host.out.log`
- `studio-host.err.log`
- `vite.out.log`
- `vite.err.log`

## 5. 门禁

```text
cargo fmt --all --check                         => exit 0
cargo clippy -p app-api --all-targets -- -D warnings => exit 0
node jobs/grid-audit-v2/verify-grid-audit.mjs   => PASS 16 / FAIL 0
git diff --check                                => exit 0（只有 docs/16 的 CRLF 提示）
```

分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**；`S6-E7` 子格不变。

全量测试与 `just test-population` 的最终读数见 §6 与 §7（本节先落已完成的定向/入口证据）。

## 6. 全量测试

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 1 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=1
=> 207 段 / 4,112 passed / 0 failed / 9 ignored / 1 filtered，exit 0
```

证据：`jobs/r59-studio-command-log/test-all.txt`、`test-all-exit.txt`。

R56 为 4,110；本批新增 2 条 `workspace` 测试，故 4,112。没有改弱任何断言、没有删失败分支。

## 7. 六臂

`just test-population` 用于确认命令日志只影响 `app-api` 的保存后写文件，不改变世界裁决。
实测 **212.9 秒 exit 0**；六臂 alive/births/deaths、逐地点死亡、`grain_by_location` 与
transport 四项与 R56 逐位相同，六条哈希逐位相同（`e5729176` / `ec4eaf57` / `014663d3` /
`eb9f7123` / `a606e5c0` / `9abc1b6d`）。证据：
`jobs/r59-studio-command-log/test-population.txt`、`test-population-exit.txt`。

## 8. 未验证 / 偏差 / 剩余风险

- **未验证**：日志分段（>N 条后的滚动/归档）、保存与日志的原子提交、两个进程同时写同一世界、
  Studio 命令的权限分级/多人。这些仍是 OPEN-48 的剩余项。
- **未验证（规模）**：真实 Studio 端到端只跑 28 人 seed 1 的 tick 0→2，不是 1000 人或长跑；
  1000 人路径由 `app-api` 单测与既有 R45 端到端覆盖，本批没有新的 1000 人 Studio 读数。
- **已知道偏差**：日志写失败发生在快照保存之后，调用方会看到 `INTERNAL` 但世界已前进；这与
  R43 的 `worldctl` 相同，本批没有引入新事务层。消息明确写出“世界已推进并保存”，没有静默成功。
- **性能**：每次 `advance_world` 先 `CommandLog::load()` 读全文件、再只写新记录；命令数很大时
  是 O(已有条数) 的去重成本。本批不声称已做分段或索引。
- **未做**：没有改 `S6-E7` 任何子格等级；没有推进 `S6-E7a`/`S6-E7e` 的 D3 证据；没有改宇宙层
  台账。
