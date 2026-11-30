# R55 窗口事实改用折叠历史验证（r55-folded-window-facts）

## 1. 结论

- `PolitySystem` 的“最近一个世界年有没有危机”、`OpinionSystem` 的“最近一个世界日死了几个人 /
  最近一个世界年有没有传言四起”三处窗口，已从只读 `Narrative.events` 改为
  `Narrative::folded_events_since(Tick)`；归档镜像里的旧事实仍能压住同一窗口里的重复写入。
- 三条失败夹具在改实现前红过，改后绿：`polity_system` **7 passed**、`opinion_system` **11 passed**。
- 真实 28 人 seed 1 一年 `state_hash=3c35c000…`、1000 人 seed 20261129 1,000 tick
  `state_hash=d56a88d5…`，均与 R52 逐位相同；一年 replay `first_divergence=null`。
- 六臂只有 `trade_off` 的 `state_hash` 从 `5a20f502…` 移到 `e5729176…`：该臂 1,000 tick 内归档
  **2,519** 条事实、死 254 人，旧日窗漏掉归档里的死者；其余五条哈希与四项计数/逐地点/粮食/运输
  逐位不变。`just test-population` **177.1 秒，exit 0**。
- 全量 **207 段 / 4,109 passed / 9 ignored / 1 filtered**（R52 的 4,106 + 本批 3 条），exit 0。
- `cargo fmt --check`、`git diff --check`、`node jobs/grid-audit-v2/verify-grid-audit.mjs`
  （15 PASS / 0 FAIL）与 `cargo clippy --workspace --all-targets -- -D warnings` 全过。
- 没有 schema/快照/DTO/UI/命令变更，144 格分布不变：**D1 63 / D2 36 / D3 1 / N/A 44**。

## 2. 问题

census 每个游戏日 `prune` 一次：`Narrative.events` 里较旧的事实被折进
`narrative-archive.bin`，内存镜像追加进 `Narrative.history`。R51/R52 写窗口时只扫
`Narrative.events`，于是：

- `PolitySystem` 在分块保存后看不见同一年窗里已经写过的 `polity.legitimacy_crisis`，下一次日界
  会重复写一条；
- `OpinionSystem` 的日死亡窗把归档里的昨日死者当成零，传言少算；年传言窗也会重复写
  `information.rumor_surge`。

R44 已把 `history` 做成归档的内存镜像，且 `history` 不进入 postcard 快照与 `PartialEq`；R55 只是
让这三个窗口改读它，不新增状态。

## 3. 失败夹具（改实现前红，改后绿）

| 测试 | 改前行为 | 改后 |
|---|---|---|
| `polity_system::tests::a_crisis_in_the_archive_still_suppresses_the_next_one` | 危机只在 `narrative.history`，旧代码扫 `events` 看不见，仍写 1 条 → `assert_eq!(crises, 0)` 左 1 右 0 | 0 条 |
| `opinion_system::tests::a_surge_in_the_archive_still_suppresses_the_next_one` | 传言四起只在 `history`，旧代码仍写 1 条 → 左 1 右 0 | 0 条 |
| `opinion_system::tests::a_death_in_the_archive_still_raises_rumor` | `being.died` 只在 `history`，旧日窗死亡数为 0，没有 `SetOpinion` → `expect("归档里的近期死亡也必须抬传言")` 失败 | 写入 `rumor_bp=200` |

三条夹具都用 `Narrative::remember_archive` 模拟分块保存后的镜像；没有改 `Narrative` 结构，也没有
用测试专用分支绕过生产路径。改前的红是实测，原始输出未落盘，只保留了测试名、断言与左右值。

## 4. 实现

- `crates/world-sim/src/systems/polity_system.rs`
  - `a_crisis_is_recent`：`state.narrative.folded_events_since(Tick::new(cutoff)).any(is_crisis)`。
  - 新增 `is_crisis(&EventEnvelope)`；原 `crisis_within` 标 `#[cfg(test)]`，只给窗口边界单测用。
- `crates/world-sim/src/systems/opinion_system.rs`
  - `recent_deaths_by_region`：遍历 `folded_events_since(Tick::new(cutoff))`，不再 `events.iter().rev()`。
  - `a_surge_is_recent`：`folded_events_since(Tick::new(cutoff)).any(|e| is_surge_for(e, region))`。
  - 新增 `is_surge_for`；原 `surge_within` 标 `#[cfg(test)]`。
- 窗口下界仍是闭区间：`event.tick() >= cutoff`；`cutoff` 仍由
  `cx.tick - ticks_per_day`（日窗）或 `cx.tick - ticks_per_day * days_per_year`（年窗）饱和相减。
- `average_trust`、系数、阈值、事件载荷全部未动。

## 5. 定向测试

```text
cargo test -p world-sim --lib polity_system     → 7 passed; 0 failed
cargo test -p world-sim --lib opinion_system    → 11 passed; 0 failed
```

两条命令都在本机 `TMP=%LOCALAPPDATA%\wc-test-temp` 下执行，exit 0；输出
`targeted-tests.txt`。

## 6. 真实世界

| 世界 | 初始 `state_hash` | 推进后 `state_hash` | 读数 |
|---|---|---|---|
| 28 人 seed 1 / realistic_earth / 8,760 tick | `a5a1d13b…` | `3c35c000…` | 28 alive / 28 being / events 4,106 / archive 6,212 条 572,669 字节 / treasury 1,750 / polity 5000·7500·3000·1750 / 24.3 秒 |
| 1000 人 seed 20261129 / 1,000 tick | `7df47d8a…` | `d56a88d5…` | 986 alive / 1,001 being / 7 秒 |

- 28 人一年 `worldctl replay --to 8760`：`first_divergence=null`、`ticks_compared=8760`、
  `state_hash=3c35c000…`。输出里的 `final_hash=b5e9a613…` 与 `state_hash` 不同，该字段语义未查，
  本批只以 `first_divergence` 与 `state_hash` 为回放判据。
- **分块保存后继续推进**：1000 人 seed 20261129 先 `tick --ticks 500` 再 `tick --ticks 500`，
  最终 `state_hash=d56a88d5…` 与一次跑完 1,000 tick 逐位相同（archive 815 条 / 101,888 字节）；
  `replay --to 1000` 从 tick 500 的存档续跑，`first_divergence=null`、`ticks_compared=500`，
  `saves_verified` 同时核对了 tick 500 `f5f75f0f…` 与 tick 1000 `d56a88d5…`。输出
  `chunked-1000.txt`。
- 两档读数与 R52 逐位相同；说明默认世界没有窗口事实跨越归档，改法不改变它在一年内的行为。

## 7. 六臂

六臂用同一个 schema 38 release `census` 重跑，原始 JSON 在
`jobs/r55-folded-window-facts/census-six-arms.json`：

| 臂 | alive / births / deaths | `state_hash` 前 8 位 | 归档条数 |
|---|---|---|---|
| `trade_off` | 746 / 0 / 254 | `e5729176`（R52 `5a20f502`） | 2,519 |
| `trade_on` | 988 / 0 / 12 | `ec4eaf57`（不变） | 45 |
| `movement_on` | 988 / 0 / 12 | `014663d3`（不变） | 66 |
| `world_live` | 988 / 0 / 12 | `eb9f7123`（不变） | 0 |
| `forage_only` | 988 / 0 / 12 | `a606e5c0`（不变） | 0 |
| `nature_live` | 988 / 0 / 12 | `9abc1b6d`（不变） | 1,627 |

- `trade_off` 是唯一把“窗口内归档死亡”落到状态上的臂：1,000 tick 归档 2,519 条事实，旧日窗
  漏掉 254 个死者，新日窗看见后舆论/合法性状态改变，哈希移动。
- 其余五臂的归档事实没有落在能改变窗口裁决的位置（`nature_live` 虽归档 1,627 条，但死亡/传言
  窗口没有产生可见差异），哈希与 R52 逐位相同。
- `alive/births/deaths`、逐地点死亡、`grain_by_location` 与 transport 四项六组全部与 R52 相同；
  没有一条 band 被放宽或收紧，只重钉 `trade_off` 的锚点。
- `just test-population`：**177.1 秒 wall，exit 0**；输出 `test-population.txt`。

## 8. 全量与门禁

```text
cargo test --workspace --all-targets --no-fail-fast --jobs 2 -- \
  --skip the_child_receives_only_the_variables_the_spec_names --test-threads=2
→ 207 段 / 4,109 passed / 9 ignored / 1 filtered；exit 0
```

输出 `test-all.txt`。R52 基线是 4,106 passed；R55 新增 3 条测试，全部通过。

```text
cargo fmt --all -- --check                          → exit 0
git diff --check                                    → exit 0
node jobs/grid-audit-v2/verify-grid-audit.mjs       → PASS 15 / FAIL 0，exit 0
cargo clippy --workspace --all-targets --jobs 2 -- -D warnings → exit 0
```

格审计输出 `grid-audit.txt`，分布仍 **D1 63 / D2 36 / D3 1 / N/A 44**（565 处证据指针全过）；
clippy 输出 `clippy.txt`。

## 9. 改动文件

- `crates/world-sim/src/systems/polity_system.rs`
- `crates/world-sim/src/systems/opinion_system.rs`
- `tests/population/baseline.json`（只重钉 `trade_off` 的 `state_hash`；`job`/`reason`/`measured_from`
  追加 R55 来源）
- `docs/13-world-engine-core-rewrite.md`（R55 小节、顶部状态到 R55）
- `docs/14-execution-spec-v2.md`（顶部基线、§5.3 窗口事实规则）
- `docs/15-144-grid-audit.csv`（只改 `S6-E11` 的 gap：删除“死亡压力只读实时事件窗口”旧话）
- `docs/16-remaining-work-queue.md`（R55 队列条、基线、HEAD）
- `AGENTS.md`、`README.md`（各一段）
- `jobs/r55-folded-window-facts/{contract.md,verification.md,census-six-arms.json,repin-baseline.mjs,test-population.txt,test-all.txt,targeted-tests.txt,clippy.txt,grid-audit.txt,chunked-1000.txt}`

没有改 `crates/world-sim/src/state.rs`、`opinion.rs`、`politics/legitimacy.rs`、`app-api`、
`apps/studio`、`docs/design/**`。

## 10. 未验证 / 风险

- **十年性能未测**：`folded_events_since` 仍是线性过滤；日频系统在 544k 条历史上每天扫两遍的
  成本没有 profile。1,000 tick 实测未见异常，但不能据此声称十年档不退化。
- **`trade_off` 哈希移动是机制归因，不是逐字段 diff**：证据是“该臂归档 2,519 条、死 254 人”与
  “三条夹具证明归档死亡/危机会改变写入”，没有把 `public_opinion`/`polity` 每个字段在 R52 与 R55
  之间逐项打印。若以后要更强的归因，应在 census 报告里加 `opinion`/`polity` 摘要。
- **`final_hash` 语义未查**：replay 输出同时有 `state_hash` 与 `final_hash`，本批只验证前者。
- **没有 UI/DTO**：`worldctl info.opinion` 与 Studio 不展示“窗口是否跨归档”，本批不新增投影。
- **没有新增 D 级**：`S6-E10`/`S6-E11` 与 `S7-E10`/`S7-E11` 仍是 D2；本批只修证据缺口，不改变
  真实数据校准状态。

## 11. 偏差

- 契约预期“默认世界哈希不变；若变，先解释再重钉”。默认 28 人与 1000 人确实不变；六臂的
  `trade_off` 变了，已按契约的“哈希变化才允许重钉”条款解释并只重钉该臂，其余五条与所有 band
  未动。
- `just test-population` 本次 177.1 秒，R52 记录 259.3 秒；这是机器负载/构建差异，不是性能改进，
  不据此声明加速。
- 三条失败夹具的红是会话内实测，原始日志未落盘；`test-all.txt` 只证明改后全绿。
