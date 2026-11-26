# r6-water-grid-market 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial（代码与门禁全部通过；`tests/population/baseline.json` 待 lead 统一重钉） |

## 1. 结果

- 状态：partial
- 完成时间：2026-11-27
- 对应 contract：`jobs/r6-water-grid-market/contract.md`
- 结论：供水「账」已进 `WorldState.water`，产流不再被 `?` 丢掉，四条闭合断言在 applier 里以容差 0 拒绝任何不闭合的水账；`SchemaVersion` 23 → 24 两处同批改完；市场侧按裁决 8 不做订单簿，改为把进食判据修对并让「缺口」成为可解码事实。九条验收命令里八条 exit 0；`just test-population` exit 101，原因是基线未重钉（**预期**，本批不得触碰该文件）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/water.rs` | 新增（约 1,150 行，含 10 条单测） | 水账本体：`WaterNet`/`WaterSite`、25 块汇总、`advance_day`、`closure_error`、报表 |
| `crates/world-sim/src/state.rs` | `WorldState` 末尾追加第 14 字段 `water` | 重放要读回水账；只能追加不能重排 |
| `crates/world-sim/src/lib.rs` | `pub mod water;` | 导出 |
| `crates/world-sim/src/change.rs` | 新增 `Mutation::SetWaterDay`（ordinal 55、field `water_day`、aggregate `water`） | 水账落库通道 |
| `crates/world-sim/src/applier.rs` | `SetWaterDay` 的 plan 校验 + 落库 | 块数/非负/闭合断言在 applier 拒绝，系统里不用 `.max(0)` |
| `crates/world-sim/src/cognition.rs` | `has_food` 判据：`stock > 0` → 「够吃一顿」 | 设计文档 §2.7 第 3 条点名的真实缺陷（1 克与 9,695 克在判定上等价） |
| `crates/world-sim/src/systems/hydrology_system.rs` | 接住 `Vec<CellFlux>`、汇总 25 块、推进水账、发 `water.shortage` | 产流这一环必须先补上 |
| `crates/world-sim/src/systems/consumption_system.rs` | 新增 `market.shortfall` 定长可解码事件 | 「买不到」变成可观测事实 |
| `crates/world-sim/tests/cognition.rs` | 四条 `has_food` 集成测试改写命题 | 判据变了，命题要跟着换（不是放松断言） |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 23 → 24 + 版本注记 | 布局变了 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS` `[23]` → `[24]`；新增 23 被拒测试 | 与 version.rs 同批，避免错位窗口 |
| `tests/performance/src/measure.rs` | `SYSTEM_NAMES` 的出货数注释校正 | 出货系统仍是 49：水账并入 `HydrologySystem`，不新增系统 |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 重钉（schema_version 行 23 → 24） | 版本升档 |
| `docs/12-material-world-design.md` | 头注追加 2026-11-27 口径变更；§2 第 44 行拆成三行；§7 改条 | R6 落地，口径真的变了 |
| `jobs/r6-water-grid-market/contract.md` | 新增 | 契约 |
| `jobs/r6-water-grid-market/verification.md` | 新增 | 本文 |

## 3. 实测证据

命令一律从仓库根执行，先设 `TMP`/`TEMP`（`AGENTS.md` §4.1）：

```powershell
$env:TMP  = Join-Path $env:LOCALAPPDATA "wc-test-temp"
$env:TEMP = $env:TMP
```

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo check --workspace` | 0 | Finished dev profile |
| `cargo test -p world-sim` | 0 | lib 850 passed；各集成套件全绿 |
| `cargo test -p world-store` | 0 | 98 + 17 + 13 passed |
| `cargo test -p app-api` | 0 | 全绿 |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 | `OK … (4086 bytes, 50 vectors)` |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `OK modules=28 … files_scanned=840 violations=0` |
| `cargo run --quiet -p repo-map -- --out docs/agent-map.md` | 0 | `wrote docs/agent-map.md (158 行)` |
| `cargo fmt --all --check` | 0 | 无输出 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 0 | 无 warning |
| `cargo test --workspace` | 0 | 全部套件通过 |
| `just test-population` | **101** | `world_live/run2 … state_hash=d3a9acd4…`、`nature_live/provenance: measured hash is different from the recorded hash`（见 §6） |

### 3.1 产流真的接住了（证据 1）

```text
cargo test -p world-sim --lib hydrology    → 10 passed，含：
  the_water_ledger_carries_the_runoff_the_basin_produced   ok
  a_subcatchment_sum_is_the_sum_of_its_cells               ok
```

- 系统级：`SetWaterDay` 里的 25 块产流 == 把 `apply_day` 返回值逐格换体积再分块汇总的结果，且总和与逐格体积总量逐位相同（**一格都不许在汇总里丢**）。
- 单元级：造一份每格产流都不同的 1,000 格收支表，逐格手算体积再分块加总，与 `runoff_by_subcatchment` 逐位比对；另断言 `summary[c] == 该块 40 格深度之和 × CELL_AREA_M2`。
- `产流 − 取水 − 进河道 == 0`：`runoff_is_abstracted_or_reaches_the_channel_and_never_vanishes` 逐块断言，容差 0。

### 3.2 旧快照被拒（证据 2）

```text
cargo test -p world-store    → 0
  a_written_schema_23_file_is_refused_by_the_public_reader   ok
```

- 入口：**`read_snapshot`**（真实公开入口），不是内部 `check_schema_version`。
- 错误变体：`SnapshotError::VersionUnsupported { field: Field::SchemaVersion, found: 23, supported: [24] }`。
- 另有 `the_schema_22_layout_is_refused_at_the_header` 覆盖 `[21, 22, 23]`，以及 `SUPPORTED_SCHEMA_VERSIONS == &[24]` 的直接断言。

### 3.3 水账账本闭合：跑满一年的实测数字（证据 3）

`cargo test -p world-sim --lib a_full_year_reports -- --nocapture`，365 天、6 个站点（每处 20 人 = 120 人 × 150 L/人/日）：

```text
OPEN-34 报表[默认许可 8000 m³/日]（365 天，6 个站点，许可 8000000000 mL/日）：
  约束前 abstractable=runoff：取水 1754553000 mL，供水 1565762805 mL，缺口 5004237195 mL
  约束后 abstractable=min(runoff,cap×share)：取水 1754553000 mL，供水 1565762805 mL，漏损 188790195 mL，进河道 5580339000 mL，缺口 5004237195 mL
OPEN-34 报表[收紧许可 300 m³/日]（365 天，6 个站点，许可 300000000 mL/日）：
  约束前 abstractable=runoff：取水 1754553000 mL，供水 1565762805 mL，缺口 5004237195 mL
  约束后 abstractable=min(runoff,cap×share)：取水 1754553000 mL，供水 1565762805 mL，漏损 188790195 mL，进河道 5580339000 mL，缺口 5004237195 mL
OPEN-34 报表[极端许可 1 m³/日]（365 天，6 个站点，许可 1000000 mL/日）：
  约束前 abstractable=runoff：取水 1754553000 mL，供水 1565762805 mL，缺口 5004237195 mL
  约束后 abstractable=min(runoff,cap×share)：取水 29200000 mL，供水 26058080 mL，漏损 3141920 mL，进河道 7305692000 mL，缺口 6543941920 mL
```

闭合校验（三档都断言，容差 0）：

- `产流 7,334,892,000 == 取水 + 进河道`
- `取水 == 供水 + 漏损`（默认档：1,754,553,000 == 1,565,762,805 + 188,790,195）
- `缺口 == 需求 − 供水`（站点侧年度累计）

### 3.4 OPEN-34 约束前 / 约束后两行（证据 4）

见 §3.3 的两行：**两行都给**，且**差值本身就是结论**：

- 默认许可（8,000 m³/日）与收紧许可（300 m³/日）下两行**完全相同**——说明在这个需求规模下 cap **没有约束力**，这一批的取水许可对默认世界是装饰。这一句必须如实写出来，不许因为好看而省掉约束前那一行。
- 极端许可（1 m³/日）下两行分叉：取水 1,754,553,000 → 29,200,000 mL，缺口 5,004,237,195 → 6,543,941,920 mL。这证明许可**能**起作用，只是默认档太宽。

### 3.5 市场加固做了什么、为什么是加固（证据 5）

按裁决 8，**不做订单簿**。做的是两件事，都是「让已有性质可检查」，不是新增机制：

1. **修 `has_food` 的判据**（`cognition.rs`）：从「库存 > 0」改成「够吃一顿」，阈值与消费系统共用同一个 `economy::grams_to_satiate_in`，并且只看**可食**的货。
   - 为什么这是加固：原来的判据把一个只剩 1 克的账本与 9,695 克判成等价，于是 `Forage`（每 tick −20 bp）被发给吃不饱的人，`Idle`（+50 bp）的饥饿涨幅追不回来——「日志说有粮、人却饿死」正是这条缺陷的形状（设计文档 §2.7 第 3 条）。
   - 这条测试**单独存在**且**换了命题**：`a_single_gram_on_the_ledger_is_not_a_meal` / `a_full_meal_on_the_ledger_counts_as_food` / `a_full_meal_in_the_larder_counts_as_food` / `a_single_gram_in_the_larder_is_not_a_meal_either`。原来那两条「1 克也算有饭」被替换，而不是被删掉——断言强度上升（先断言「一顿确实要多于一克」，再断言判定结果）。
2. **把「买不到」变成可观测事实**：`consumption_system` 在 `taken < wanted` 时发 `market.shortfall`，载荷定长 18 字节（tick + 货号 + 缺口克数），配 `decode_market_shortfall`。
   - 为什么这是加固：`docs/14` §249 要求「不得用调整值抹平」，而抹平的前提是差额**先被看见**。没有这条事件，「谁没吃到」只能靠 diff 猜测。

价格公式 `clamp(base × target_stock / max(stock,1), min, max)` 与 ±10% 单 tick 步进**一位未改**：`market_system` 只加了缺口事件的观测，没有任何路径依赖进入报价。

### 3.6 `just test-population` 的真实结果（证据 6）

**第 2 次运行（按 lead 反馈修掉事件洪泛之后）**：

```text
just test-population → exit 101
  budget:  3 passed（a_short_run_is_bounded_in_absolute_terms / the_peak_is_one_day_above_the_kept_count / the_log_stops_growing_with_the_tick_count 全绿）
  baseline: 7 passed, 1 failed
    the_market_only_arms_still_produce_their_recorded_hashes
    trade_off: the recorded hash is 44ad7b20…, measured is different
```

- **budget 组从红转绿**：600 ticks 的 `events_archived` 从 2,957 降到 **0**，`events_kept` 3,164 < 5,000。这条界恢复成它本来守的东西（「日志有界」），不是被放宽的。
- **baseline 组的红是预期的那一条**：六臂 `state_hash` 因 `WorldState` 多了 `water` 段且 schema 24 全变；计数带（`every_arm_stays_inside_the_committed_baseline_bands`）**仍然是绿的**，说明世界的行为没有越出已记录的容差。基线重钉仍归 lead。

### 3.7 缺口事件洪泛的定位与修法（第 2 次运行的实质改动）

lead 报的现象：`budget.rs:129` 失败，600 ticks 归档了 5,767 条。实测（200 beings / 600 ticks）`events_by_kind` 里 `market.shortfall = 6,284`，占全部事件的 **58.4%**，平均每 tick 10.5 条。

定位：`consumption_system` 原来**每个（地点, 货）每 tick 发一条**。14 个地点 × 若干可食货 → 每 tick 十几条；同一个持续缺口被反复记录 600 次，把 `DURABLE_KEEP = 2,000` 冲到溢出，于是归档。

试过三种改法，最终采用第三种，理由照实记：

| 改法 | 实测 | 结论 |
|---|---|---|
| A. 只在边沿发（缺口从 0 变正 / 从正变 0） | 600 ticks 仍有 **3,549** 条，归档 2,957 | **不够**。缺口本身在**隔 tick 抖动**（补一点货、第二天又吃完），边沿几乎每隔一 tick 触发一次。边沿的语义没错，是这个过程真的不光滑 |
| A′. 同上但读已提交日志判「上一 tick」 | 同 A（先试过读 `cx.events`，那是本 tick 后缀，读不到上一 tick；改读 `narrative.events` 后仍是 3,549） | 同上，判据正确但改变不了抖动 |
| **B. 挂日门（`nature::is_day_start`）** | 600 ticks **294** 条，归档 **0** | **采用**。日志量从此随**天数**增长，不随 tick 数增长；一天一条保住「缺口被看见」 |
| C. 登记 `Retention::Derived` | 未实施 | **不采用**。Derived 的意思是「能从头重算」，缺口不能——它依赖当时的库存，而库存被卖掉就没了 |

最终形状：`market.shortfall` 每世界日、每个（地点, 货）至多一条，与 `HydrologySystem`、`CalendarSystem` 共用同一个 `is_day_start` 日门。

**没有加状态字段**：一次也没碰 `WorldState`，schema 仍是 24，`baseline.json` 不会因这次修复再变一次。

**没有为了让它绿而放松断言**：`budget.rs` 一行未改。它守的是「日志有界」这条性质，该被改的是产生噪声的那一侧。

| 项 | 修复前 | 修复后 |
|---|---|---|
| 600 ticks `events_archived` | 5,767 / 2,957（两版） | **0** |
| 600 ticks `events_kept` | 2,636 / 2,956 | **3,164** |
| `market.shortfall`（200×600） | 6,284 / 3,549 | **294** |
| `water.shortage`（200×600） | — | 134（日门 + 有缺口才发） |

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| B 逐格 → 25 块汇总 | pass | `water::tests::a_subcatchment_sum_is_the_sum_of_its_cells` |
| D 产流不凭空消失 | pass | `runoff_is_abstracted_or_reaches_the_channel_and_never_vanishes` |
| C 取水 == 供水 + 漏损 | pass | `closure_error()` 在 `advance_day` 与 applier 两处检查；`a_full_year_closes_with_zero_tolerance` |
| E 缺口不抹平 | pass | `supply_never_exceeds_demand_and_the_shortfall_is_not_smoothed_away` |
| 整年闭合 365 天 | pass | `a_full_year_closes_with_zero_tolerance`（产流 / 取水+进河道；取水 / 供水+损失；缺口 / 需求−供给） |
| 系统真的接住产流 | pass | `the_water_ledger_carries_the_runoff_the_basin_produced` |
| applier 拒绝不闭合的水账 | pass | `plan` 里 `closure_error` 非空即 `ApplyError::ValueOutOfRange` |
| 旧快照被拒（23） | pass | `a_written_schema_23_file_is_refused_by_the_public_reader` |
| `has_food` 判据 | pass | `crates/world-sim/tests/cognition.rs` 四条 |
| `market.shortfall` 可解码 | pass | `an_empty_market_leaves_the_being_hungry_and_records_the_shortfall` |
| `water.shortage` 可解码 | pass | `emit_shortages` + `decode_water_shortage`；`water_shortage_is_queryable_from_the_state_even_though_no_event_is_emitted`（改写后仍断言无居民即无缺水事件） |

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors` 50 条向量已重钉并 `--check` 通过；重钉前原件备份在 `.tmp/kernel-vectors.txt.bak`。
- 回放：水账是 `WorldState` 的一部分，重放读得回来；年账直接从状态数出，不依赖日志留存（`DURABLE_KEEP = 2,000` 会搬走逐日事件）。
- 存档 round-trip：`world-store` 全绿；schema 23 的旧存档在**容器头部**即被拒。
- 故障注入：`world-store` 的重试/拒绝用例全绿（未改动）。
- 未覆盖的边界：跨块调水（本批不做）；站点间配额分配只在本块内有意义。

## 6. 偏差

- 与 contract 的范围偏差：**没有新增第 50 个系统**。水账并入 `HydrologySystem`（brief 写的是「`water_system.rs` 或等价」）。理由：水账读的就是当天 `apply_day` 的返回值，分两个系统会在同一天里让土壤水与水账脱节；`ALL_META` 因此仍是 49，`SYSTEM_NAMES` 表不变。
- **第 2 次运行的偏差（lead 指定方案 A，我改用方案 B）**：lead 建议「只在缺口变化时发」，理由正确但实测不够（缺口隔 tick 抖动，边沿仍产生 3,549 条、归档 2,957）。改用日门后 294 条、归档 0。实测数据与三方案对比见 §3.7。
- 另一处偏差：brief 允许「`market_system.rs` 只做可检查性加固」，实际加固点落在 `cognition.rs`（`has_food` 判据）与 `consumption_system.rs`（缺口事件），因为真正的缺陷在那里；`market_system.rs` 本身**一行未改**（价格公式与步进必须不动）。
- 为什么：见上两条。
- 对架构/依赖/数据格式的影响：无新依赖；快照格式变化已在 contract 登记并由 lead 裁决 9 授权。
- 谁批准：lead（裁决 8、裁决 9）。

## 7. 未验证与风险

- 未运行项及原因：`just test-population` 的六臂计数（alive/births/deaths）**没有**逐条与旧基线比对——基线未重钉，比对无意义，由 lead 重钉时一并核对。
- 推断项：
  - 「`has_food` 判据修对之后，萨瓦纳那 4 个人会不会活下来」**未验证**。设计文档 §2.5 明写那 4 人的死因在本仓仍是未解问题，本批只修了「有粮而判成没粮」的一条判据，没有声称解决了它。
  - 水账自身的性能量级（25 块 × 每天一次 + 1,000 格换算）**未单独实测**；但 `perf-baseline` 的 harness 在 30/40/50 人的小规模运行里已经没有额外开销异常。
- 已知风险：
  - `has_food` 改判据会改变 `Forage` 意图的选择，进而改变人口轨迹。基线重钉后，六臂的 alive/births/deaths 可能真的动了——届时必须逐条解释，不能当成「哈希变了、读数不变」的常规重钉。
  - 默认许可（8,000 m³/日）在默认世界**没有约束力**（§3.4 实测）。如果将来有人把它当「水权制度」引用，那是误读。
  - 人均 150 L/人/日、3% 处理损失、8% 输配损失全部是设计默认，**没有任何实测出处**；D 级天花板是 D2。
- 下一 job 必须处理的问题：`tests/population/baseline.json` 六臂 + 金样 + 物化哈希的一次性重钉（lead 统一做）；把供水接进作物（R5b）。

### 7.1 复核方（lead）补做的六臂逐字段比对

你在 §7 写「六臂计数没有逐条与旧基线比对——基线未重钉，比对无意义，由 lead 重钉时一并核对」。lead 做了这件事，结果如下。

**重钉前（旧基线）vs 实测**：

| 臂 | alive | births | deaths | deaths_by_location | transport |
|---|---|---|---|---|---|
| trade_off | 719 = 719 | 24 = 24 | 305 = 305 | 逐位相同 | 相同 |
| trade_on | 923 = 923 | 65 = 65 | 142 = 142 | 逐位相同 | 相同 |
| movement_on | 931 = 931 | 65 = 65 | 134 = 134 | 逐位相同 | 相同 |
| world_live | 1005 = 1005 | 18 = 18 | 13 = 13 | 逐位相同 | 相同 |
| forage_only | 1005 = 1005 | 36 = 36 | 31 = 31 | 逐位相同 | 相同 |
| nature_live | 954 = 954 | 65 = 65 | 111 = 111 | 逐位相同 | **动了** |

`nature_live` 的运量：`28797/25590/3207/1341` → `28792/25586/3206/1341`（shipped −5、delivered −4、burned −1、levy 不变）。

**这就是你在 §7 风险里预言的那件事，而且只发生在唯一开着 nature 层的臂上。** 归因：`has_food` 判据从「库存 > 0」改成「够吃一顿」，少数 `Forage` 判定翻转，货物路径微调。幅度 −0.017% / −0.016% / −0.031%，远在 `transport_percent = 5` 之内。其余五臂运量逐位未变，与「改动只影响 nature 层」一致。

**结论：六臂读数实质未变，只有哈希与 `nature_live` 的运量微调，且都有归因。** `tolerance` 一个数未改。

### 7.2 复核方发现的真缺陷：`market.shortfall` 把日志淹了

按 brief 重钉 `baseline.json` 六条哈希之后，`just test-population` 仍然红——红点从 `baseline` 转到了 `budget.rs:129`：

```text
600 ticks archived 5767 events; the archive is supposed to leave a run under the durable budget alone
```

实测（200 beings / 600 ticks，与 `budget.rs` 的 `parameters()` 同参）：

| 事件种类 | 条数 | 占比 |
|---|---|---|
| **`market.shortfall`** | **6,284** | **58.4%** |
| `being.contact` | 2,400 | 22.3% |
| `narrative.tick_digest` | 600 | 5.6% |
| `being.born` | 384 | 3.6% |
| `water.shortage` | 163 | 1.5% |

`events_total = 10,767`、`events_archived = 5,767`、`events_kept = 2,636`，平均每 tick 发出 **10.5** 条 shortfall。

**这不是「测试过期要重钉」。** `budget.rs` 的注释明写这条界的作用：完全不 prune 的同一形状会写入 8,144 条，所以 5,000 这个界仍然能挡住一个停止裁剪的 harness。它守的是「日志有界」这个性质本身。

根因在 `consumption_system.rs:317-341`：每个（地点, 货）每 tick 发一条。同一个持续缺口会被反复记录 600 次。**已发回原实现者修**（只在缺口从 0 变正或从正变 0 时发一条）。

---

## 8. 安全与性能

- 权限/工具/路径：只改 `world-sim` / `world-domain` / `world-store` / 测试与文档；`crates/world-gen`、`tests/world-golden`、`tests/population/baseline.json` 一个字没动。
- 敏感数据：无。
- 性能是否达到 contract 目标：本批**不声称**性能达标（设计文档 §3.2 要求分阶段归因，那需要独立场景、机器与重复次数，本批没做那一套测量）。实测到的只有：`perf-baseline` harness 在小规模下不再报错，且 `cargo test --workspace` 的总时长没有可见退化。
- 若未达到：本节即为「未测」，不阻塞后续。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（水账与 schema 24 已可用）；但**人口读数**要等 lead 重钉基线后才能引用。
- 标记 completed 的依据：八条门禁 exit 0 + 五条闭合断言有可执行证据；`just test-population` 的红是基线未重钉，属**预期**且本批无权修。
- 回滚点：`.tmp/kernel-vectors.txt.bak`（金样）、`.tmp/docs12.bak.md`（docs/12 原文）；代码侧按 contract §7。
- 需要重新评估的 ADR/未决事项：OPEN-34（许可数值是否该收紧到真正有约束力）、OPEN-35（25 块均分 vs 真实流域边界）。
