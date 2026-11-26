# r5b-water-to-crop 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial（作物环已接上、六环旁证与年度实测已落地；`just test-population` 红，基线由 lead 重钉） |

## 1. 结果

- 状态：partial
- 完成时间：2026-11-28（第 2 次运行追加年度实测与校准登记）
- 对应 contract：[`contract.md`](contract.md)
- 结论：`farming_system::water_supply_bp` 从 `state.water.sites[loc]` 读当天供水满足率并折减
  收成，六环里的「作物」这一环接上了；`worldctl explain` 新增 `water_chain`，给定缺水日能逐环
  打出七个读数并标证据类型。第 2 次运行补了**一整年的实测**，量化了水账没有跨日蓄水这件事，
  并把它登记进 `crates/world-sim/CALIBRATION.md`。八条验收命令全部 exit 0；
  `just test-population` exit 101（基线属主是 lead，本批不碰）。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/systems/farming_system.rs` | `water_supply_bp` 拆成 `water_supply_ceiling_bp`（三条历史分支原样保留）+ `supply_ratio_bp`；模块文档补「供水接到水账上」一节；新增 4 条单测（含年度实测） | 作物环断在这里：它完全不读 `state.water` |
| `crates/world-sim/src/systems/hydrology_system.rs` | `site_demands` 并入农业需求（耕地 + 水面）；新增 `AREA_BP_PER_ML_DAY`、`site_demand`、`subcatchment_of`、`irrigable`；`daily_rain` 抽出 `rain_on_planet` + 公开 `rain_on` | 需求侧只有生活用水，作物无账可读；降雨要做状态侧旁证 |
| `crates/world-sim/CALIBRATION.md` | **新建**：用水需求侧四条常数的等级登记 + §2 记录「没有跨日蓄水」与年度实测 | lead 要求把 SEEDED 登记写进文档而不是只写在注释里 |
| `tools/dev/worldctl/src/explain.rs` | 新增 `water_chain`（七环）与六个环函数；新增 `state_stale` 证据类型；补 2 条单测 | 六环里三环不是事件，需要状态侧旁证而不是伪造事件 |
| `docs/agent-map.md` | 生成物重跑 | 验收命令要求；`--check` 逐字节一致 |
| `jobs/r5b-water-to-crop/contract.md` / `verification.md` | 本批契约与记录 | — |

未改（守住边界）：`crates/world-gen`、`world-domain`、`world-store`、`world-hydro`、
`tests/world-golden`、**`tests/population/baseline.json`**。`SchemaVersion` 仍 24。

## 3. 实测证据

### 3.1 八条验收命令（`AGENTS.md` §4.1 的 TMP/TEMP 已设）

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| `cargo check --workspace` | **0** | `Finished dev profile` |
| `cargo test -p world-sim` | **0** | lib 855 passed / 0 failed（比第 1 次多 1 条年度实测），集成段全 ok |
| `cargo test -p worldctl` | **0** | lib 42 passed / 0 failed |
| `cargo run --quiet -p kernel-vectors -- --check` | **0** | 向量零 diff（未重生成） |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | violations=0 |
| `cargo run --quiet -p repo-map -- --out docs/agent-map.md` | **0** | `--check` → `OK (158 行, 与生成器字节一致)` |
| `cargo fmt --all --check` | **0** | 两次都先 `cargo fmt --all` 再 check，最终 0 |
| `cargo clippy --all-targets --all-features -- -D warnings` | **0** | 无告警 |
| `just test-population` | **101** | 见 §3.5（预期红，重钉由 lead 做） |

### 3.2 §1.3 要求的三行实测（证据 1）

`cargo test -p world-sim --lib the_water_account_scales -- --nocapture`：

```text
R5b 收成实测：满足率 100% → 2160 g；50% → 1080 g；0% → 0 g
（季节系数 9000，小麦 120 g/份额，2,000 份额，上限 6,000）
```

| 情景 | 供水满足率 | 收成 |
|---|---|---|
| 正常（`supplied = demand`） | 10,000 bp | **2,160 g** |
| 缺水 50%（`supplied = demand/2`） | 5,000 bp | **1,080 g** |
| 完全断水（`supplied = 0`） | 0 bp | **0 g**（不进账、不记编年） |

满额那一行与 R5b 之前**逐位相同**
（`harvest_grams(120, 2_000, 9000, 6_000, 6_000) == 2,160`）。

### 3.3 一整年的实测（lead 第 2 次运行要求补的证据）

`cargo test -p world-sim --lib a_full_year_says -- --nocapture`：

```text
R5b 年度实测（365 天）：零产流 238 天（65%）、喝饱 127 天、部分供给 0 天、
一滴没有 238 天、平均满足率 3479 bp、water.shortage 238 条、
单日收成 0…3360 g（合计 274080 g）
```

| 项 | 实测值 |
|---|---|
| 全年零产流的天数 / 总天数 | **238 / 365 = 65%** |
| 全年平均满足率 | **3,479 bp（34.8%）** |
| 全年 `water.shortage` 事件总数 | **238 条**（= 零产流天数，一天一点） |
| 收成的年内波动（最小 / 最大单日） | **0 g … 3,360 g** |

满足率的分布比平均值更能说明问题：

| 档 | 天数 | 含义 |
|---|---|---|
| 满额（10,000 bp） | **127** | 那天下雨，产流够分 |
| 部分（0 < ratio < 10,000） | **0** | **一天都没有** |
| 一滴没有（0 bp） | **238** | 那天零产流 |

**结论一：零产流占 65%，超过 50% 的红线。** 「作物接水」在当前模型下实际是「约三分之二的
日子绝收」。这不是参数没调好，是**模型缺了跨日蓄水**。已在
`crates/world-sim/CALIBRATION.md` §2 与本文 §7 明确写出，不粉饰。

**结论二：满足率是双峰，不是渐变。** 「部分供给 0 天」是「没有蓄水」的直接指纹：供给池只来自
当天产流，下雨就够分、不下就一滴没有，中间那一档在结构上不可能出现。加入水库或地下水之后，
这一行应该变成非零——第 4 条断言（`harvest_min == 0`）届时会红，提醒重写这条口径。

这条测试同时钉住：`harvest_min == 0`（「当前模型没有跨日蓄水：一年里必然有产流为零、
收成为零的日子」）。蓄水一旦加上，这条会红——那正是它存在的意义。

### 3.4 六环链的真实输出（证据 2）

真实入口（不是单测）：

```text
worldctl new   --world-dir .tmp/r5b-world --seed 1 --archetype realistic_earth
worldctl tick  --world-dir .tmp/r5b-world --ticks 732
worldctl explain --world-dir .tmp/r5b-world --tick 720
```

tick 720 那天的 `water_chain`：

| 环 | 证据类型 | 读数 |
|---|---|---|
| 降雨 | `state_recompute` | `depth_um = 0`（重抽同一条 RNG 流：那天没下雨） |
| 土壤水 | `state` | 1,000 格合计 63,354,000 µm，容量 150,000 µm/格 |
| 产流 | `state` | 25 块合计 **0 mL** |
| 取水 | `state` | cap 8,000,000,000 mL（OPEN-34）、实取 0、进河道 0 |
| 供水/缺口 | `event` | 14 站、需求 86,266,000 mL、供给 **0**、缺口 **86,266,000 mL**、`water.shortage` **14 条**（`evt_6234…`） |
| 作物 | `state_recompute` | 8 块田；14 站满足率**全 0** |
| 价格 | `state` | 14 市场，例如 site 1 谷物 15,568 g @ 3 |

完整链条当天成立：降雨 0 → 产流 0 → 取水 0 → 供给 0 → 满足率 0 → 收成 0。

**证据类型口径**（`docs/14:236`）：`event` / `state` / `state_recompute` / `missing`，
外加 R5b 新增的 `state_stale`——状态里只有**当前日**的水账，追更早的日子时那几环读到的是今天
的数，标成 `state` 就是拿今天的数冒充历史。实测（`--tick 600`，state_tick=720）：

```text
tick=600 state_tick=720 day_matches=False
rainfall     [state_recompute] {"depth_um":0}
soil_water   [state          ] {"capacity_um":150000,"cells":1000,"total_depth_um":65354000}
runoff       [state_stale    ] {"blocks":25,"total_ml":11780000000}
withdrawal   [state_stale    ] {"abstracted_ml":93305694,"cap_ml_day":8000000000,"decision":"OPEN-34",...}
supply       [state          ] {"agriculture_in_demand":true,"demand_ml":83266000,...,"shortfall_ml":2}
crop         [state_stale    ] {"fields":8,"sites":[...]}
price        [state_stale    ] {"markets":[...]}
```

**没有伪造任何事件**：`water.shortage` 是 R6 就有的真事件；降雨、产流、取水的 `caused_by`
仍是 `None`，`explain` 的 `chain` 段照旧报 `missing`。

### 3.5 `just test-population` 的真实结果（证据 4）

```text
test-population: 56.2 s wall, exit 101
test result: FAILED. 6 passed; 2 failed
失败：every_arm_stays_inside_the_committed_baseline_bands
      the_market_only_arms_still_produce_their_recorded_hashes
```

| 臂 | alive | births | deaths | state_hash |
|---|---|---|---|---|
| trade_off | 719（未变） | 24（未变） | 305（未变） | `32369762…` → `53300416…` |
| trade_on | 923（未变） | 65（未变） | 142（未变） | `77d53702…` → `9c68a8e2…` |
| movement_on | 931（未变） | 65（未变） | 134（未变） | `e0fe1524…` → `56bf8ed2…` |
| world_live | 1,005（未变） | 18（未变） | 13（未变） | `ddd08de4…` → `d29fe343…` |
| forage_only | 1,005（未变） | 36（未变） | 31（未变） | `efedd8c1…` → `8c57bb93…` |
| nature_live | 954（未变） | 65（未变） | 111（未变） | `235029b7…` → `72dd676a…` |

- **计数三条一位未动**：`alive` / `births` / `deaths` 的带宽断言全部通过，红的是
  `grain_by_location` 与 `state_hash`。
- **粮食库存系统性下降**：48 条违规（六臂 × 8 地点），全部是减少。例：
  `world_live tropical_savanna site 1` 6,204 → 969 g、`world_live mediterranean site 1`
  7,296 → 603 g、`trade_off tropical_monsoon site 1` 17,474 → 10,814 g。
- **六个 `state_hash` 全换**：`state.water.sites[*].demand_ml_day` 数值变了。

把这一条与 §3.3 放在一起读是关键：**65% 的日子绝收，而人口计数一位没动**——说明作物并非六臂
人口的主要托底，雨天补回来的粮食把旱天减产平均掉了。这是当前模型的真实形状。

按 brief：`tests/population/baseline.json` **一个字未改**，重钉由 lead 执行。

### 3.6 旧语义没丢（证据 3）

`cargo test -p world-sim --lib farming_system` → 12 passed，其中：

- `desert_and_dry_plots_keep_their_old_supply_as_a_ceiling`：沙漠气候（code 3）→
  `rules.desert_rain_bp`（3,000）；有 `ParcelKind::WATER` 地块 → `IRRIGATED_WATER_BP`（9,000）；
  否则 → `RAIN_WATER_BP`（6,000）。
- `a_farmer_harvests_into_the_ledger_and_clears_the_field`（既有测试，未改）仍通过：它构造的
  世界没有 `state.water.sites`，收成与改之前逐位相同——这是「没有水账的世界行为不变」的直接证据。
- `a_place_without_a_water_account_is_not_throttled`：没有账 → 不折减；需求 0 → 不折减；
  `supplied/demand = 1/4` → 2,500 bp。
- `harvest_grams` 的 clamp **未动**（`material.rs` 一行未改）。

## 4. 行为覆盖

| CAP / 测试 | 结果 | 证据 |
|---|---|---|
| 作物读水账 | pass | `the_water_account_scales_the_harvest_by_its_supply_ratio` |
| 年度口径（零产流/满足率/事件/收成波动） | pass | `a_full_year_says_how_often_the_sky_pays_for_everything` |
| 干旱/水面/靠天三条历史语义 | pass | `desert_and_dry_plots_keep_their_old_supply_as_a_ceiling` |
| 无水账/零需求不折减 | pass | `a_place_without_a_water_account_is_not_throttled` |
| 六环逐环标证据 | pass | `the_water_chain_reports_every_ring_with_its_evidence_kind` |
| 缺环报缺不猜 | pass | `a_missing_ring_is_reported_as_missing_and_never_invented` |
| 参数包不符仍拒绝 | pass | `a_different_calibration_pack_is_refused`（既有） |
| 因果链追查 | pass | 既有 5 条 `explain` 单测全绿 |
| R4/R6 水账闭合 | pass | `cargo test -p world-sim` 855 passed |

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors --check` exit 0（**零重生成**）；`world-golden` 未触碰。
- 回放：`cargo test -p worldctl` 42 passed（含端到端 replay 生命周期）。
- 存档 round-trip：`WaterNet` 结构一字未改，postcard 编码不变，`SchemaVersion` 仍 24。
- 故障注入：未跑（本批不动宿主进程模型与存档写入路径）。
- 未覆盖的边界：历史日的水账（见 §7 风险 1）。

## 6. 偏差

- **brief 允许改 8 个文件，实际改了 7 个**（其中 3 个是 job 文档/生成物）：没有动 `water.rs`、
  `material.rs`、`commands.rs`、`cli.rs`。
- **第 2 次运行改了 3 个文件**（farming、hydrology、CALIBRATION.md），另有 contract/verification/
  agent-map 三处记录；lead 给的上限是 3 个源文件，满足。
- **路线 A**（农业需求并入水账）：B 等于让作物蹭居民的水，因果不成立。代价已在 §3.5 量化。
- **新增 `state_stale`**：`state.water` 的逐日列每天整列覆盖、不存历史，追旧日子时那几环读到的
  是今天的数。标成 `state` 就是拿今天的数冒充历史。
- **`daily_rain` 抽成 `rain_on_planet` / `rain_on`**：降雨旁证必须用同一条 RNG 流重抽，键写
  两处必然分叉。抽取顺序与键完全没变。
- **年度实测落在 `farming_system` 的测试模块**而非 `hydrology_system`：判据（`supply_ratio_bp`）
  住在这里，测试跟着判据走就不必把私有函数开成 `pub(crate)`。
- 对架构/依赖/数据格式的影响：无。新增依赖 0，schema 不变。

## 7. 未验证与风险

- **未运行项**：`just test-replay`、`just test-fault-injection`、`just test-e2e` 未跑。
  本批不动 tick 顺序、宿主进程模型、存档格式；`cargo test -p worldctl` 已覆盖 replay 生命周期。
  「完整金样回放」没有现场证据。
- **风险 1（最重要）：水账没有跨日蓄水，65% 的日子零产流 → 绝收。** 已实测（§3.3）并登记进
  `crates/world-sim/CALIBRATION.md` §2。加蓄水要往 `state.water` 加存量字段并升
  `SchemaVersion` 25，属另一批，**不在 R5b 边界内**。
- **风险 2：`AREA_BP_PER_ML_DAY = 1` 无一手来源**，SEEDED 设计默认，D 级天花板 D2。
  已登记进 `CALIBRATION.md` §1.2，与 OPEN-35 同档。
- **风险 3：水账只存当前日**。追任意历史缺水日只能拿到当前日读数（已用 `state_stale` 显式标出）。
  要真正回答「那一天」需要把日账进归档或加日序列表——schema 变更，超出本批。
- **风险 4：降雨旁证是重算**。`rain_on` 依赖同一条 RNG 流与同一份 `world_seed`，事实正确，
  但它不是「那天的观测」，而且只能给行星级雨量，落不到逐格。
- **风险 5：地块需水 ≠ 作物生理需水**。水账的农业需求按面积份额算，与那块地种什么无关；
  作物真正需水判据在 `harvest_grams` 的 `water_bp` 里。两个数不许混成一栏。
- **下一 job 必须处理**：①重钉 `baseline.json`（lead 执行）；②决定是否加跨日蓄水（水库/地下水）
  并升 schema——这是把 65% 拉下来的唯一正解；③决定日水账是否进归档，好让 `explain` 追历史缺水日。

## 8. 安全与性能

- 权限/工具/路径：无新增能力，无网络、无文件写入路径变更。
- 敏感数据：无。
- 性能：`site_demands` 每天多遍历一遍地块表（本仓 14 地点、百余块地），无感；年度实测
  365 天跑完 0.51 s；`cargo test -p world-sim` 855 passed 用时 44–105 s（与改动前同量级）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（作物环、`water_chain`、年度口径都可用），
  基线重钉除外。
- 标记 partial 的依据：功能与证据齐备，但 `just test-population` 红且重钉属 lead。
- 回滚点：`water_supply_bp` 去掉 `supply_ratio_bp` 这一乘；`site_demands` 去掉地块循环；
  `explain` 去掉 `water_chain` 字段。三处互不依赖。
- 需要重新评估的未决事项：OPEN-34（取水上限）、OPEN-35（份额切法）；新增一条待登记——
  「农业用水定额 `AREA_BP_PER_ML_DAY` 无一手数据」，已与 OPEN-35 同档写进 CALIBRATION.md。
