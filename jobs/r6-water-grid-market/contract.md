# r6-water-grid-market 契约

> 由 design.md（679 行只读分析）收敛而来。裁决 8 与裁决 9 已由 lead 定死，本文不重开。

## 1. 身份与状态

- job_id：`r6-water-grid-market`
- 状态：in_progress
- owner：r6-water-impl
- 开始日期：2026-11-27
- 依赖 job / 外部决策：R4（hydro 进状态）、R5a（caused_by）、裁决 8（不做订单簿）、裁决 9（本批独占 SchemaVersion 23 → 24）
- 是否可与其他 job 并行：no。`tests/population/baseline.json` 是 R6 与 R7b 的公共写点，本批**不碰**，由 lead 在两批落地后统一重钉。
- 并行时不会触碰的其他 owned paths：`crates/world-gen/**`、`tests/world-golden/**`、`tests/population/baseline.json` 一律未改。

## 2. 目标

供水「账」进状态并逐日闭合，市场侧把「价格与库存」的可检查性加固到可观测，`SchemaVersion` 23 → 24。

### 对应 capability

- `CAP-WATER-SUPPLY`（水源/水厂/管网/用户四段的账）：D2
- `CAP-MARKET-OBSERVABILITY`（缺口可观测 + 进食判据）：D2

### 非目标

- 订单簿、撮合、部分成交、价格记忆、跨市场套利、信贷（裁决 8）。
- 管径、节点水头、拓扑求解、压力场（`docs/12` §7「真实流体」仍然不做）。
- 电网、热量传导。
- 跨块调水（那等于把 25 块焊成一张真网）。
- 种作物用水（属于 R5b）。

## 3. 范围与所有权

### Owned paths

```text
crates/world-sim/src/water.rs                       （新增：水账本体）
crates/world-sim/src/state.rs                       （WorldState 第 14 字段 water）
crates/world-sim/src/lib.rs                         （导出 water 模块）
crates/world-sim/src/change.rs                      （Mutation::SetWaterDay）
crates/world-sim/src/applier.rs                     （水账校验与落库）
crates/world-sim/src/cognition.rs                   （has_food 判据）
crates/world-sim/src/systems/hydrology_system.rs    （接住 CellFlux、汇总、发缺水事件）
crates/world-sim/src/systems/consumption_system.rs  （market.shortfall 事件）
crates/world-sim/tests/cognition.rs                 （has_food 判据的集成测试）
crates/world-domain/src/version.rs                  （SchemaVersion 23 → 24）
crates/world-store/src/snapshot.rs                  （SUPPORTED_SCHEMA_VERSIONS [24] + 旧版本拒绝测试）
tests/performance/src/measure.rs                    （SYSTEM_NAMES 注释与出货数一致）
tests/kernel-vectors/golden/kernel-vectors.txt      （schema_version 行重钉）
docs/12-material-world-design.md                    （§2 表格拆行 + §7 改条 + 头注追加）
jobs/r6-water-grid-market/contract.md
jobs/r6-water-grid-market/verification.md
```

### Forbidden paths（本批一个字都没改）

```text
crates/world-gen/**               （R7b 的边界）
tests/world-golden/**             （R7b 的边界）
tests/population/baseline.json    （R6 与 R7b 的公共写点，由 lead 统一重钉）
```

### 共享契约变更

- 是。快照格式：`WorldState` 末尾追加 `water: WaterNet`。
- 版本：`SchemaVersion` 23 → 24；`SUPPORTED_SCHEMA_VERSIONS` 同批改为 `[24]`（两处同批，不留「版本门禁全绿但快照错位」的窗口）。
- 迁移：不写迁移器。postcard 是位置编码，按 24 去读 23 的字节会把 `water` 的长度前缀吃成后面字段的值——**错位而非失败**，所以一律拒绝。
- 需要串行的其他 job：无（R7a 已收口并释放基线）。

## 4. 输入与约束

- 必读文档：`docs/13` §7 R6、`docs/14` §R6 执行手册、`docs/09` OPEN-34/OPEN-35、`docs/12` §2/§7、`jobs/r6-water-grid-market/design.md`。
- 当前数据/快照版本：本条落地前 `SchemaVersion::CURRENT = 23`，落地后 24。
- 不可违反的不变量（五条，容差全部为 0）：
  ```text
  A  每格每天 CellFlux::imbalance() == 0                       （world-hydro 保证，R4 已证，本批复验）
  B  runoff_ml_day[c] == Σ{ cell ∈ 子流域 c } (flux.runoff × 10_000 m²)
  C  abstracted_ml_day[c] == Σ{ site ∈ c } supplied_ml_day + lost_ml_day[c]
  D  runoff_ml_day[c] == abstracted_ml_day[c] + to_channel_ml_day[c]
  E  shortfall_ml_day == demand − supplied，且 0 ≤ supplied ≤ demand
  ```
- 已落地的默认：份额 25 × 40,000 ppm；许可 8,000 m³/日（业务约束，非实测）；人均 150 L/人/日（设计默认）；水厂损失 3%、管网损失 8%（设计默认）。全部 `SEEDED`，D 级天花板 **D2**。
- 禁止引入的依赖/技术：无新依赖。

## 5. 设计摘要

- **模块与依赖边**：`water.rs` 在 `world-sim` 内，只依赖 `world-domain`（单位与换算）与 `world-hydro`（`CellFlux`、`Grid`、`CellIndex::subcatchment`）。不新增 crate，不动 `docs/dependency-rules.json`。
- **日门**：复用 `crate::nature::is_day_start`（与 `hydrology_system.rs` 的土壤水同一个门），同一天里两段账不会脱节。
- **换算唯一来源**：`Millilitres::from_depth_and_area`，系统里没有第二份「× 10_000」。
- **子流域汇总**：用 `CellIndex::subcatchment()` 这个纯函数，**不用** `Basin::route_subcatchments`（那是 `storm` 专用路径，会把暴雨语义带进逐日账）。
- **空间映射**：`WaterNet.sites[*].subcatchment`，由 `Region.x/y`（纬度带 × 内陆度）线性缩放到 5 × 5 块。不改 `Location` / `Region` / `Basin`。
- **落库形状**：`Mutation::SetWaterDay` 整天一次写。拆成 25 条会让闭合断言在中途有一瞬不成立。
- **校验在 applier**：块数、非负、闭合断言，系统里**不用** `.max(0)` 抹平。
- **市场**：`has_food` 判据从「库存 > 0」改为「够吃一顿」（与消费系统共用 `grams_to_satiate_in`，只看可食货）；新增 `market.shortfall` 定长可解码事件。价格公式与 ±10% 步进**一位未改**。

## 6. 测试计划

| 断言 | 落在哪 |
|---|---|
| B 逐格 ≈ 25 块汇总 | `water::tests::a_subcatchment_sum_is_the_sum_of_its_cells` |
| D 产流不凭空消失 | `water::tests::runoff_is_abstracted_or_reaches_the_channel_and_never_vanishes` |
| E 缺口不抹平 | `water::tests::supply_never_exceeds_demand_and_the_shortfall_is_not_smoothed_away` |
| OPEN-34 两行报表 | `water::tests::a_full_year_reports_the_open_34_before_and_after_rows` |
| 整年闭合容差 0 | `water::tests::a_full_year_closes_with_zero_tolerance` |
| 系统真的接住了产流 | `hydrology_system::tests::the_water_ledger_carries_the_runoff_the_basin_produced` |
| 旧快照被拒 | `world-store`：`a_written_schema_23_file_is_refused_by_the_public_reader` |
| `has_food` 判据 | `tests/cognition.rs` 四条 |
| 缺口事件可解码 | `consumption_system::tests::an_empty_market_leaves_the_being_hungry_and_records_the_shortfall` |

## 7. 回滚

`SchemaVersion` 24 → 23、删掉 `water` 字段与 `water.rs`、恢复 `has_food` 旧判据与两条测试、删除两类事件、`kernel-vectors --write` 重钉。金样重钉前的原件备份在 `.tmp/kernel-vectors.txt.bak`，`docs/12` 改前原件在 `.tmp/docs12.bak.md`。
