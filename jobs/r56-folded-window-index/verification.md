# R56 折叠窗口扫描改二分验证（r56-folded-window-index）

## 1. 结论

- `Narrative::folded_events_since` 已从“全历史过滤”改为“两段各做一次二分起点 + 窗口切片”：
  `history.partition_point(tick < since)` 与 `events.partition_point(tick < since)`。
- 行为与 R55 完全一致：闭区间、序号升序、history 在前 / 活日志在后；`folded_events()` 与
  `remember_archive` 未动。
- 新增边界等价性测试：早于全部、正好跨 history/live 边界、窗口中段、晚于全部；`retention`
  **12 passed**。
- 28 人一年 `3c35c000…`、1000 人 1,000 tick `d56a88d5…` 与 R55 逐位相同。
- 六臂六条 `state_hash` 与 R55 逐位相同，计数/逐地点/粮食/运输不变：
  `e5729176`（746/0/254）/ `ec4eaf57` / `014663d3` / `eb9f7123` / `a606e5c0` / `9abc1b6d`。
- `just test-population` 第一次 **228.1 秒 exit 0**；全量低并发重跑后复跑 **191.9 秒 exit 0**（`test-population-rerun.txt`），六条哈希不变。
- 全量 **207 段 / 4,110 passed / 9 ignored / 1 filtered，exit 0**（低并发重跑，含 bench）。
- `cargo fmt --check`、`git diff --check`、`cargo clippy -D warnings`、格审计 16/0 全过。

## 2. 不变量

`history` 与 `events` 都按序号升序；`EventSequence` 只追加，`tick` 随序号单调不减。因此：

- `partition_point(|event| event.tick() < since)` 恰好返回第一条 `tick >= since` 的下标；
- `history[archived_start..]` 与 `events[live_start..]` 的拼接仍是序号升序；
- 两段都为空时返回空迭代器；`since` 早于全部时两段起点都是 0。

`remember_archive` 仍要求调用方按序号接在已有镜像之后；本批没有改这个契约，也没有在
`folded_events_since` 里做排序或去重。

## 3. 等价性测试

`crates/world-sim/src/retention.rs` 新增
`folded_events_since_bisects_both_slices_and_keeps_order`：

```text
事件 tick：1, 1, 2 | 3, 5, 5
归档前缀：前三条；活日志：后三条
since=0 → 1,1,2,3,5,5
since=2 → 2,3,5,5
since=3 → 3,5,5     （正好跨 history/live 边界）
since=4 → 5,5
since=6 → 空
```

`cargo test -p world-sim --lib retention`：**12 passed; 0 failed; 998 filtered out**，exit 0。
`polity_system` 7 passed、`opinion_system` 11 passed；输出 `targeted-retention.txt`。

## 4. 真实世界

| 世界 | 初始 `state_hash` | 推进后 `state_hash` | 读数 |
|---|---|---|---|
| 28 人 seed 1 / realistic_earth / 8,760 tick | `a5a1d13b…` | `3c35c000…` | 28 alive / 28 being / events 4,106 / archive 6,212 / 24.0 秒 |
| 1000 人 seed 20261129 / 1,000 tick | `7df47d8a…` | `d56a88d5…` | 986 alive / 1,001 being / archive 815 / 7 秒 |

两档均与 R55 逐位相同；本批没有改世界状态或随机数，哈希不变是预期。

## 5. 六臂

`target/release/census` 用同一个 schema 38 release 构建重跑六臂，原始 JSON 在
`census-six-arms.json`：

| 臂 | alive / births / deaths | `state_hash` 前 8 位 | 与 R55 |
|---|---|---|---|
| `trade_off` | 746 / 0 / 254 | `e5729176` | 相同 |
| `trade_on` | 988 / 0 / 12 | `ec4eaf57` | 相同 |
| `movement_on` | 988 / 0 / 12 | `014663d3` | 相同 |
| `world_live` | 988 / 0 / 12 | `eb9f7123` | 相同 |
| `forage_only` | 988 / 0 / 12 | `a606e5c0` | 相同 |
| `nature_live` | 988 / 0 / 12 | `9abc1b6d` | 相同 |

`just test-population`：第一次 **228.1 秒 wall，exit 0**（`test-population.txt`）；全量低并发重跑
完成后复跑同一门禁：**191.9 秒 wall，exit 0**（`test-population-rerun.txt`），六臂哈希与上表
逐位相同。R55 同一门禁是 177.1 秒；两次墙钟差异属于机器负载/构建差异，不据此声明加速。
R56 改变的是扫描复杂度（O(全历史) → O(log n + 窗口大小)），不是单次小世界的固定开销。

## 6. 全量与门禁

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
→ 207 段 / 4,110 passed / 9 ignored / 1 filtered；exit 0
```

**全量门禁有两次读数，必须一起看**：

1. 第一次 `--jobs 2 --test-threads=2`：207 个测试段全部通过，但 `world-store` 的
   `snapshot_bench`（dev-only bench，被 `--all-targets` 当测试目标跑）在 64 MiB 场景报
   `memory allocation of 16777216 bytes failed`，exit 101；见 `test-all.txt` 第 5283 行。
   bench 不是 R56 改动，也不是断言失败，是宿主进程在并发跑完整 workspace 时的分配失败。
2. 同一份 bench 单独运行 `target/debug/deps/snapshot_bench-…exe`：exit 0，三档场景全部输出
   （`snapshot-bench-rerun.txt`）。
3. `cargo test -p world-store --all-targets --jobs 2 -- …`：108 + 13 + 17 passed，bench 三档
   全部输出，exit 0（`world-store-all-targets.txt`）。
4. 低并发重跑全量 `--jobs 1 --test-threads=1`：**207 段 / 4,110 passed / 0 failed / 9 ignored /
   1 filtered，bench 也通过，exit 0**（`test-all-rerun.txt`）。这是最终采用的读数。

R55 为 4,109 passed；R56 新增 1 条等价性测试。

```text
cargo fmt --all -- --check                                  → exit 0
git diff --check                                            → exit 0
node jobs/grid-audit-v2/verify-grid-audit.mjs               → PASS 16 / FAIL 0，exit 0（R57 新增 1c-subcells）
cargo clippy --workspace --all-targets --jobs 2 -- -D warnings → exit 0
```

格审计输出 `grid-audit.txt`，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**；clippy 输出
`clippy.txt`。

## 7. 改动文件

- `crates/world-sim/src/state.rs`（`folded_events_since` 二分起点）
- `crates/world-sim/src/retention.rs`（只加等价性测试与 `Tick` 导入）
- `docs/13-world-engine-core-rewrite.md`、`docs/14-execution-spec-v2.md`、
  `docs/16-remaining-work-queue.md`、`AGENTS.md`、`README.md`
- `jobs/r56-folded-window-index/{contract.md,verification.md,measure-six-arms.mjs,census-six-arms.json,six-arms.txt,targeted-retention.txt,test-population.txt,test-population-rerun.txt,test-all.txt,test-all-rerun.txt,snapshot-bench-rerun.txt,world-store-all-targets.txt,grid-audit.txt,fmt.txt,clippy.txt}`

没有改 schema、快照、归档格式、`folded_events()`、`remember_archive`、任何系统或 UI。

## 8. 未验证 / 风险

- **没有 microbenchmark**：本批证明的是复杂度与等价性，没有给出“每次查询快多少纳秒”的
  微基准；228.1 / 191.9 秒门禁墙钟都不能拿来当加速证据。
- **依赖排序不变量**：如果以后允许把旧 tick 的事件回填到 `history` 或 `events`，二分起点会
  返回错误结果；代码注释已写明“必须改回全量过滤”。当前所有写入方都按序号追加。
- **十年端到端未复跑**：R30 的 87,600 tick 场景没有在本批重跑；窗口扫描成本已从线性降为
  对数 + 窗口，但十年总墙钟仍受其他系统支配。
- **没有新增 D 级**：`S6-E10`/`S6-E11` 仍 D2；本批只修读取成本，不改变证据等级。

## 9. 偏差

- `just test-population` 两次读数 228.1 秒与 191.9 秒，R55 为 177.1 秒；没有把这次读数写成
  性能改进，也没有改任何 band。
- 没有为二分写“失败夹具”：行为不变的纯优化没有可区分的红/绿断言；用边界等价性 + 六臂逐位
  对照作为基线。
