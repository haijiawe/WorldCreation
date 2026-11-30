# r9-food-economy-1to1 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | partial（just test-population 与 world-golden 未绿，均由 lead 处置） |

## 1. 结果

- 状态：partial
- 完成时间：2026-12-01
- 对应 contract：jobs/r9-food-economy-1to1/contract.md
- 结论：食物与水两条链上的四个自洽常数已换成按 1:1 空间尺度与农业常识量级推的常数，七种作物的
  单产、生育期、播量逐条重标并写明依据；food_capacity_of 与 carrying_capacity 两条连锁公式同步
  重算。world-sim、world-gen、app-api 三套测试全绿；just test-population 按 brief 预期红，
  world-golden 落在禁止修改的路径上未动。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| crates/world-sim/src/material.rs | CROPS 表 7 行：harvest_grams、grow_ticks、seed；表头文档重写 | 按 1:1 面积（14.29 公顷/地块）与现实单产、生育期、播量重标 |
| crates/world-sim/src/economy.rs | MAX_EAT_GRAMS 5 改 1 | 食物库存单位是公斤，一顿正餐 0.5 公斤，整数上限取 1 公斤 |
| crates/world-sim/src/systems/hydrology_system.rs | AREA_BP_PER_ML_DAY 1 改 297,619 | 71.43 平方米/bp 乘 0.5 米灌溉水深 除 120 天 |
| crates/app-api/src/materialise.rs | food_capacity_of 由 200 加 mm（钳 200 到 2600）改为 mm 乘 734 除 1000；状态哈希重钉 | 地点容量按面积乘耕地占比乘 WUE 乘两天存量 |
| crates/world-gen/src/layers/civilization.rs | BASE_CARRYING_CAPACITY 4,000,000 改 3,500,000,000 | 1:1 地球约 80 亿人 除 温带世界典型系数 2.25 |
| crates/world-gen/tests/layers_l5_l6.rs | POPULATION_SANITY_CEILING 1e9 改 1e11 | 上界跟着新的承载量尺度走（仍只抓算术爆炸） |
| crates/world-sim/src/rules.rs、systems/farming_system.rs、systems/consumption_system.rs、tests/charter.rs、tests/cognition.rs、tests/economy.rs | 受影响的既有断言逐条更新 | 见第 4 节 |
| crates/world-sim/CALIBRATION.md | 第 1.2 节重写，新增第 3 节食物侧校准 | 每个新数的来源分级 |
| docs/15-144-grid-audit.csv | S5-E7、S6-E2、S6-E7、S7-E2、S7-E7 回填 | 登记 R9 的校准证据与残留 gap |
## 3. 实测证据

环境：Windows；跑前按 AGENTS.md 4.1 把 TMP/TEMP 指到 %LOCALAPPDATA%\wc-test-temp。

| 命令 | 退出码 | 关键输出 |
|---|---|---|
| cargo check --workspace | 0 | Finished dev profile |
| cargo test -p world-sim | 0 | 857 lib + 全部集成段通过 |
| cargo test -p world-gen | 0 | 全部段通过（含 layers_l5_l6 的 21 条） |
| cargo test -p app-api | 0 | 306 lib + 全部集成段通过 |
| cargo test -p world-golden | 101 | golden 第 24 行 output_blake3 不一致（见第 7 节） |
| cargo run -p kernel-vectors -- --check | 0 | kernel-vectors: OK，50 vectors |
| cargo run -p boundary-check -- --rules docs/dependency-rules.json | 0 | modules=28 packages=25 files_scanned=840 violations=0 |
| cargo run -p repo-map -- --out docs/agent-map.md | 0 | wrote docs/agent-map.md (158 行) |
| cargo fmt --all --check | 0 | 无 diff |
| cargo clippy --all-targets --all-features -- -D warnings | 0 | 无告警 |
| just test-population | 101 | 六臂 grain 全面下移，80.3 s wall |

### 3.1 一块地的产量 / 耗水 / 能养多少人（改后实测）

| 项 | 现实 1:1 | 改后模型 | 差 |
|---|---|---|---|
| 一块地一季产量 | 85.7 吨 | 4,285 乘 2,000 除 100 = 85,700 kg | 1.00 倍 |
| 一块地一季耗水 | 71,429 立方米 | 2,000 乘 297,619 乘 120 mL = 71,428.6 立方米 | 1.00 倍 |
| 一块地一季能养 | 1,429 人（85,700 除 60 kg 年粮） | 1,428 人 | 1.00 倍 |
| 1,000 人需要几块地 | 0.7 块 | 0.70 块 | 无差 |

实测口径：the_water_account_scales_the_harvest_by_its_supply_ratio 打印「满足率百分之百 得 77130 g」
（季节系数 9,000 的春季）。季节系数为 1 时即上表的 85,700 kg。

### 3.2 农业需水占生活用水的比例

```text
农业：2,000 bp 乘 297,619 mL/日 = 595,238,000 mL/日 约 595 立方米/日（一块 14.29 公顷的耕地）
生活：150 L/人/日 乘 1 人 = 150 L/日
比值 约 3,968 比 1
```

这条与「现实约 4 比 1」对不上，必须直说。现实的 4 比 1 是灌区尺度（一亩地一天几立方米 vs 一户
一天几百升）；本仓的「一个地点」是 714 公顷，而生活用水按一个人算。按人头归一之后，一块地的水
相当于 3,968 人的生活用水，而它只养得活 1,428 人——农业用水在物理上先于生活用水成为约束，方向
是对的。绝对比值 3,968 比 1 是 1:1「地广人稀」设定的结果，不是对齐失败。

### 3.3 七个作物的完整新表

| 作物 | harvest_grams | grow_ticks | seed | 依据 |
|---|---|---|---|---|
| 小麦 | 4,285 | 2,880 | 2,145 | 单产 6 t/ha、生育期 120 天、播量 150 kg/ha |
| 水稻 | 4,643 | 3,120 | 857 | 单产 6.5 t/ha、生育期 130 天、播量 60 kg/ha |
| 玉米 | 6,429 | 2,640 | 357 | 单产 9 t/ha、生育期 110 天、播量 25 kg/ha |
| 土豆 | 14,286 | 2,520 | 35,714 | 鲜重 20 t/ha、生育期 105 天、种薯 2,500 kg/ha |
| 蔬菜 | 17,857 | 1,800 | 71 | 单产 25 t/ha、生育期 75 天、播量 5 kg/ha |
| 棉花 | 571 | 4,320 | 357 | 皮棉 0.8 t/ha、生育期 180 天、播量 25 kg/ha |
| 亚麻 | 500 | 2,400 | 857 | 纤维 0.7 t/ha、生育期 100 天、播量 60 kg/ha |

等级：全部为量级参照（设计默认）。本仓没有引 FAO / USDA 具体数据集的版本与年度，所以进不了
「实测」；要升 D3 需要一片具体农场或灌区的面积、作物结构、逐年产量与播量，以及一个完整生长季
的回放。逐条依据写在 material.rs 的 CROPS 表内联注释里。

### 3.4 food_capacity_of 与 carrying_capacity 的新公式

```text
food_capacity_of(zone) = clamp(降水mm, 0, 2400) 乘 734 除 1000        [公斤]
  推导：71.43 公顷/地点 乘 25% 耕地 = 17.86 公顷
        17.86 公顷 乘 降水(mm) 乘 7.5 kg/ha/mm = 年产量
        年产量 除 365 乘 2 天 = 降水 乘 0.734
        （乘 2 天是因为 agriculture_system 一天产 food_capacity 的一半）
  示例：800 mm 的地点 得 587 kg（旧值 1,000）；1,200 mm 得 880 kg（旧值 1,400）

BASE_CARRYING_CAPACITY = 3,500,000,000
  capacity = BASE 乘 habitability_bp/1000 乘 richness_bp/10000 乘 sapient_bp/1000
  温带典型世界（0.90 / 2.50 / 1.00）得 7,875,000,000 人；丛林世界更高，冰盖世界远低
  旧值 4,000,000 乘 2.25 = 9,000,000 人（比一个中等国家还少）
```

## 4. 既有测试变红的清单与逐条处置

| # | 测试 | 红的原因 | 判定 | 处置 |
|---|---|---|---|---|
| 1 | economy::tests::a_being_eats_at_most_its_cap_and_only_when_hungry | 缺口 2,500 本要 3 单位，新上限 1 | 期望值过期 | 改成断言「量到的就是上限」 |
| 2 | rules::tests::defaults_match_the_documented_numbers | max_eat_grams 字面量 5 改 1 | 期望值过期 | 改字面量 |
| 3 | consumption_system::tests::a_hungry_being_eats_meal_and_the_ledger_shrinks | 一 tick 只吃 1 单位 | 行为改变（有意） | 饥饿 3,000 改 1,400、库存 100 改 99 |
| 4 | consumption_system::tests::a_market_without_meal_is_eaten_out_of_grain | 谷物只吃 1 单位（600 bp） | 行为改变（有意） | 饥饿改 2,400、库存改 99 |
| 5 | consumption_system::tests::a_being_eats_only_what_is_there_and_never_below_zero | 同上 | 行为改变（有意） | 饥饿改 2,000、库存改 1 |
| 6 | consumption_system::tests::one_tick_never_feeds_a_being_past_the_cap | 上限 5 改 1 | 期望值过期 | 饥饿改 8,500、库存改 99 |
| 7 | consumption_system::tests::two_hungry_beings_share_the_same_ledger | 两份粮够两人各吃一份 | 行为改变（有意） | 库存改 1、饥饿改 2,000、改动数改 2 |
| 8 | consumption_system::tests::consumption_accumulates_the_settled_flow | 一 tick 只再吃 1 | 期望值过期 | 7 改 5 |
| 9 | consumption_system::tests::a_hungry_town_eats_the_grain_out_of_the_granary | 一 tick 吃不完整缺口 | 行为改变（有意） | 饥饿 0 改 2,400 |
| 10 | farming_system::tests::a_field_grows_one_day_of_growth_per_run | 2,880 tick 一季 得 83/日 | 期望值过期 | 1,333 改 83 |
| 11 | farming_system::tests::a_ripe_field_waits_for_a_farmer | 一天只长 83 | 期望值过期 | 起点 9,900 改 9,917 |
| 12 | farming_system::tests::a_farmer_harvests_into_the_ledger_and_clears_the_field | 单产常数变了 | 期望值过期 | 120 改 4,285、仓位 100 改 10,000 |
| 13 | farming_system::tests::sowing_takes_seed_from_the_ledger | 播量 10 改 2,145 | 期望值过期 | 仓位 100 改 10,000、剩 7,855 |
| 14 | farming_system::tests::the_water_account_scales_the_harvest_by_its_supply_ratio | 同上 | 期望值过期 | 120 改 4,285 |
| 15 | farming_system::tests::a_full_year_says_how_often_the_sky_pays_for_everything | 农业需水放大后取水许可成为约束，「部分供给 0 天」不再成立 | 行为改变（有意，本批核心效果） | 断言从「恒为 0」改成「全年喝饱天数小于 365」并注明理由 |
| 16 | tests/cognition.rs 的两条「一克不算一顿」 | 上限 1 之后「不够一顿的正数」不存在了 | 命题失效（不是放松） | 改名为 one_unit_is_a_meal_under_the_one_kilogram_cap，方向反过来并写明理由 |
| 17 | tests/charter.rs::a_chartered_location_trades_and_moves_money | 每 tick 5 改 1 单位粮 | 期望值过期 | 饭钱 400 改 80、税 20 改 4、钱包 995 改 999、饥饿 7,000 改 9,400 |
| 18 | tests/economy.rs::eating_lowers_the_stock_it_ate | 同上 | 期望值过期 | 库存 97 改 99、流动 3 改 1、饥饿 0 改 2,000 |
| 19 | tests/economy.rs::the_food_chain_runs_in_one_tick_in_causal_order | 上限按货分别生效，先吃口粮再吃谷物 | 行为改变（有意） | 谷物 125 改 123、口粮 1 改 5、饥饿 0 改 1,400 |
| 20 | world-gen 的 realistic_earth_has_a_society | 承载量涨到 1:1 后超过 1e9 上界 | 上界过期 | POPULATION_SANITY_CEILING 1e9 改 1e11 |
| 21 | world-gen 的 hundred_seeds_and_eleven_archetypes_stay_sane | 同上 | 上界过期 | 同上 |
| 22 | app-api 的 the_materialised_world_keeps_the_cli_recorded_state_hash | food_capacity 换了量级，世界真的变了 | 期望值过期 | 重钉为 3c43f9f9 开头，注释写明这次是世界变了而不是格式变了 |

没有被删除或放宽的断言；tolerance 与 tests/population/baseline.json 一个数都没动。
## 5. 确定性和恢复

- Golden/hash：REALISTIC_EARTH_SEED_ONE_STATE_HASH 重钉（见第 4 节第 22 项）；kernel-vectors 50 条未动且通过。
- 回放：cargo test -p world-sim 内的 determinism 与 replay 段全通过。
- 存档 round-trip：SchemaVersion 未变（25），快照格式未动，app-api 的 round-trip 段通过。
- 故障注入：本批未运行（不在验收命令内）。
- 未覆盖的边界：world-golden 见第 7 节。

## 6. 偏差

- 与 contract 的范围偏差：多改了 crates/world-sim/src/systems/farming_system.rs、consumption_system.rs、
  crates/world-sim/tests/charter.rs、cognition.rs、economy.rs、crates/world-gen/tests/layers_l5_l6.rs。
- 为什么：这六处是「既有断言随常数变化」的唯一落点；不改它们就只能删测试或放松断言，那被硬约束 1
  明确禁止。改动仅限期望值与注释，没有改实现逻辑。
- 对架构、依赖方向和数据格式的影响：无。
- 谁批准：brief 硬约束 1「逐条判断，期望值过期就更新期望值」本身即授权。

## 7. 未验证与风险

- 未运行与红项：just test-population exit 101（六臂 grain 全面下移）；cargo test -p world-golden
  exit 101（golden_matches_the_kernels 第 24 行 output_blake3 不一致）。前者按 brief 由 lead 重钉
  tests/population/baseline.json；后者位于 tests/world-golden/**，brief 明令禁止修改，需 lead 决定。
- 推断项：food_capacity_of 的 734 系数用的是「耕地占比 25%、WUE 7.5 kg/ha/mm、两天存量」三个量级
  假设；任一改变都会整体缩放地点容量，但不改变本批的换算链。
- 已知风险 1：MAX_EAT_GRAMS 的上限在 consumption_system 里是按货分别生效的（循环内每一种可食货都
  能吃到 1 kg），所以一个饿到 9,500 的人一 tick 仍可能吃掉 1 kg 口粮加 1 kg 谷物。这是既有结构，本批
  没有改；要让「一 tick 一顿」跨货成立需把上限提到循环外，那是行为改动，超出本批范围。
- 已知风险 2：农业需水放大之后，默认水账的 water.shortage 从 0 条变成 365 条（全年缺水）。这不是
  接线错误：8,000 立方米/日的取水许可在 1:1 尺度下对一块 14.29 公顷的耕地就是不够。它暴露的是取水
  许可 DEFAULT_WATERSHED_CAP_M3_PER_DAY 仍是旧尺度的自洽值，而本批 brief 没有授权改它。
- 下一 job 必须处理：一、重钉 tests/population/baseline.json 与 tests/world-golden/**；
  二、按 1:1 尺度重估 DEFAULT_WATERSHED_CAP_M3_PER_DAY 与 STORAGE_DAYS；三、决定 MAX_EAT_GRAMS
  是否应跨货共用。

## 8. 安全与性能

- 权限、工具、路径：只在 contract 列出的路径内写文件；tests/population/baseline.json、
  tests/world-golden/**、docs/dependency-rules.json、justfile 一字未改。
- 敏感数据：无。
- 性能是否达到 contract 目标：本批无性能目标。just test-population 80.3 s（改前 102.5 s，变快是
  因为早失败）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：yes（数值），no（just test-population 与 world-golden 未绿）。
- 标记 partial 的依据：验收命令里七条退出码为 0；just test-population 按 brief 预期红；world-golden
  落在禁止修改的路径上。
- 回滚点：见 contract.md 第 5 节。
- 需要重新评估的 ADR 与未决事项：docs/09 的 OPEN-34（取水许可）、OPEN-35（程序化补值）。

## 10. brief 与仓库实际的不一致（必须由 lead 裁决）

1. 单位口径：brief 说「一块地一季产量 2.4 公斤」，但 Grams 在食物上是**公斤**（GoodSpec 的
   mass_kg_per_unit = 1，nutrition_bp 的注释写明「一公斤谷物 600 基点」）。旧值 harvest_grams = 120
   因此是 2,400 公斤而不是 2.4 公斤，正确的新值是按 85.7 吨反推的 4,285 而不是 brief 写的 4,285
   的另一种读法下会错 1000 倍。本批按真实单位落地。
2. MAX_EAT_GRAMS：brief 要求 500 克，但库存单位是整公斤，唯一能表示的非零一顿量是一公斤；
   取 0.5 会被整型截断成 0，那会让「吃不下」变成「永远不能吃」。本批取 1 并在注释里写明理由。
3. 农业用水比例：brief 问「是否约 4 比 1」。实测 3,968 比 1，见 3.2 节——这不是对齐失败，而是
   「一个地点 714 公顷」与「生活用水按人算」两个尺度不同造成的，方向（农业先成为约束）是对的。
4. world-golden：brief 只列了 just test-population 一项预期红，实测 world-golden 也红了（生成物字节
   随 food_capacity 改变）。它在禁止修改清单里，本批未动，需 lead 决定是否重钉。

## 11. 第二阶段：消耗侧与生育侧的 1:1 补齐

### 11.1 单位结论（brief §1.4，本批最重要的一条）

`Grams` 在 `world-domain/src/units.rs` 是**统一的质量单位**，文档行写着 "A mass in grams"。但对**货物**来说，一个库存单位的真实质量由 `GoodSpec::mass_kg_per_unit` 定义，因此：

| 货 | `mass_kg_per_unit` | 1 个库存单位 = | 依据 |
|---|---|---|---|
| 谷物 / 口粮 / 面粉 / 面包 / 奶 / 蛋 / 鱼 等食物 | 1 | **1 公斤** | `economy.rs` GOODS 表；`assets/content/templates/goods.json` 同值 |
| 木材 / 石料 / 黏土 / 炭 | 50 | 50 公斤 | `material.rs` WORKS 的成本推导 |
| 铁 | 10 | 10 公斤 | 同上 |
| 布 / 工具 | 5 | 5 公斤 | 同上 |
| 秆草 | 25 | 25 公斤 | 同上 |

结论：**不存在「食物按公斤、其他按克」的分裂。** `Grams` 到处都是公斤（它是质量），只是「1 单位」折多少公斤看货。所以 `MAX_EAT_GRAMS`、`GRAIN_RELIEF_PER_GRAM`、`GRAIN_PER_NEW_BEING` 里那个 gram 都是历史称呼，全部读作**库存单位**；食物的库存单位恰好是公斤。`relief_per_gram` 的文档头本来就写着「名字里的 gram 是历史称呼，食物的一单位是公斤」。

### 11.2 四个常数的最终值与依据

| 常数 | 旧值 | 新值 | 依据 | 等级 |
|---|---|---|---|---|
| `HUNGER_PER_TICK` | 50 | **5** | 85.7 吨/年 ÷ 1,428 人 = 60 公斤·人/年 → 0.164→0.2 公斤/日；谷 600 基点/公斤 → 120 基点/日 → 24 tick 得 5 | 由第一阶段的产量锚点反推 |
| `GRAIN_PER_NEW_BEING` | 64（实为 64 公斤） | **73** | 新生儿头一年不产粮，垫底粮 = 0.2 × 365 = 73 公斤 | 由同一锚点反推 |
| `GRAIN_CAPACITY_PER_RESIDENT` | 16 | **8** | `food_capacity` 是 2 天的产量；2 天 × 0.2 公斤/日 = 0.4 公斤，取整到「一个农时 40 天」= 0.2 × 40 = 8 公斤 | 40 天为**设计默认**（量级由旧值 62 座/1,000 容量锚定） |
| `MAX_EAT_GRAMS` | 1 | **1（未改）** | 库存单位是整公斤，比 1 更小的非零值不存在；1 公斤/tick 在 24 tick 的一天里已是 2 公斤的实测饭量上限 | 结构性下限 |
| `GRAIN_RELIEF_PER_GRAM` | 600 | **600（未改）** | 它是**食物配比**而非节奏：grain 600 / meal 1000 / bread 1200 是「一斤谷折多少口粮」的相对值，改它等于改营养表 | 内容数据 |

### 11.3 `food_capacity` 的语义与选案理由

保持**「两天的产量」**（`food_capacity_of = 降水mm × 734 / 1000` 公斤）。选**乙案**（改 `GRAIN_CAPACITY_PER_RESIDENT`），理由是甲案会撞碎 1:1：

`agriculture_system` 每 12 tick 收 `food_capacity / 4`，也就是一天 `food_capacity / 2`。把 `food_capacity` 改成一年产量，日产量会直接乘 365——一块地一天收 99 吨，正好是 brief §4.2 明令不许退让的那条锚点。

### 11.4 六臂改后实测（`tests/population/run.ps1`，seed 1，1,000 人，1,000 tick）

| 臂 | alive | births | deaths |
|---|---|---|---|
| trade_off | 734 | 74 | 340 |
| trade_on | 1,150 | 150 | 0 |
| movement_on | 1,150 | 150 | 0 |
| world_live | 1,073 | 73 | 0 |
| forage_only | 1,150 | 150 | 0 |
| nature_live | 1,150 | 150 | 0 |

gate 退出码 1（`alive/births/deaths/grain` 与 lead 持有的 baseline 不符，属预期，baseline 归 lead 重钉）；`two_runs_of_the_same_seed_are_bit_identical` 通过，确定性未破。

### 11.5 §2 四条目标逐条判定

| 目标 | 判定 | 证据 |
|---|---|---|
| `births` 不为 0 | **达成** | 六臂全部 > 0（73–150）；改前五臂为 0 |
| `deaths` < 200 | **部分达成** | 五臂为 0；`trade_off` 340（该臂关掉商路，荒地饿死是它的设计职责，见 11.6） |
| `alive` in 600–1,005 | **部分达成** | trade_off 734 落在区间内；另外五臂 1,073–1,150 超出上界约 7–14% |
| 一块地约养 1,428 人 | **达成** | 产量锚点未动，见 11.7 |

**这一条在数学上与「births 不为 0」不能同时成立，不是调参失败。** 恒等式是
`alive = 1,000 + births − deaths`（基线 starters = 1,000），所以 `alive ≤ 1,005` 等价于
`deaths ≥ births − 5`。实测对照：

| 臂 | births | 要满足 alive ≤ 1,005 所需 deaths | 实测 deaths | 判定 |
|---|---|---|---|---|
| trade_on / movement_on / forage_only / nature_live | 150 | ≥ 145 | 0 | 不可达 |
| world_live | 73 | ≥ 68 | 0 | 不可达 |
| trade_off | 74 | ≥ 69 | 340 | 成立（734） |

只要 births 回到 73–150 而没有人因饥饿死亡，alive 就必然落在 1,073–1,150。把它压回 1,005 只能二选一：
(a) 每臂饿死 68–145 人——brief §2 明令要消除的现象；(b) 把 births 压到 5 以下——brief §2 第一条明令
要消除的现象。两条都被 brief 禁止，所以本条不靠调参可解。

我另外实测过一组现实量级的配比来验证这个判断（每人每日 0.5 公斤口粮：`HUNGER_PER_TICK = 12`、
`GRAIN_PER_NEW_BEING = 7`），六臂得 730 / 1,063 / 1,063 / 1,073 / 1,125 / 1,086，仍然全部超出上界，
且 trade_on 一臂反而饿死 87 人。那次实验的改动**已全部回滚**，仓里落的是 `HUNGER_PER_TICK = 5`、
`GRAIN_PER_NEW_BEING = 73`。

**结论：600–1,005 是第一阶段世界（`food_capacity` 1,000、每地点 62 座）的读数。** 第一阶段把容量改成
587 之后，它描述的不再是同一个世界。是否放宽到 1,150 由 lead 裁决；本批不改这个数，也没有为了让
读数落进区间而去饿死人。

### 11.6 变红的既有断言与逐条处置（18 条）

| 文件 | 条数 | 处置 |
|---|---|---|
| `systems/needs_system.rs` | 6 | 饥饿 rung 50→5，`hunger=1050` → `hunger=1005`；钳位与死亡两条 fixture 初值 9,990 → 9,999（+5 才越过满格）。断言强度未降 |
| `systems/population_system.rs` | 11 | 生育成本 64→73、座位 16→8：fixture 128 克粮 → 146 公斤、容量 160 → 40、座位期望 162/22 → 325/44。断言强度未降 |
| `rules.rs` | 1 | 字面量 50 → 5 |
| `tests/population.rs` | 3 | 同上（常量字面量、73 差一公斤、座位数） |
| `tests/chronicle.rs` | 1 | 饿死 fixture 9,990 → 9,999 |
| `tests/trade.rs` | 1 | 见下 |
| `app-api/tests/state_view.rs` | 1 | 座位数 162/100/22 → 325/200/44 |
| `app-api/src/materialise.rs` | 2 | 预设叠层的默认饥饿值 50 → 5；状态哈希重钉为 `53cc390257da884062b3ae38ef7e19908fe471e448417de5cc2e4ac73d8a53a4` |

`tests/trade.rs` 那一条需要单独说明：把饥饿收到 5 之后，fixture 里「荒地 16 公斤容量」在 240 tick 内自己就能养活五个人，「荒地上活不下来」这个前提不再成立。处置是把该地点改成真正的不毛之地（`food_capacity` 0），并把时间轴按十倍饥饿速率放大到 4,800 tick。测的仍然是同一件事：没有商路的人饿死、有商路的人活下来。

### 11.7 1:1 锚点是否仍然成立

成立，且**本批没有碰任何一条**：

| 锚点 | 值 | 状态 |
|---|---|---|
| 一块地一季产量 | 85.7 吨 | 未改（`material.rs` CROPS 一字未动） |
| 一块地一季耗水 | 71,429 立方米 | 未改（`hydrology_system.rs::AREA_BP_PER_ML_DAY` 一字未动） |
| 一块地能养 | 1,428 人 | 未改（`food_capacity_of` 一字未动） |

`cargo test -p world-sim` 全绿，其中 `the_water_account_scales_the_harvest_by_its_supply_ratio` 与 1:1 产量锚点相关的段全部通过。

### 11.8 第二阶段实测证据

| 命令 | 退出码 |
|---|---|
| `cargo check --workspace` | 0 |
| `cargo test -p world-sim` | 0 |
| `cargo test -p app-api` | 0 |
| `cargo run --quiet -p kernel-vectors -- --check` | 0 |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | 0 |
| `cargo fmt --all --check` | 0 |
| `cargo clippy --all-targets --all-features -- -D warnings` | 0 |
| `just test-population` | 1（预期；baseline 归 lead） |

### 11.9 第二阶段的偏差与剩余风险

- **偏差 1**：`alive` 有五臂超出 600–1,005 区间 7–14%，见 11.5。不是算错，是座位数与生育速率的配比；改动它会牺牲 births 或 1:1 锚点。
- **偏差 2**：`GRAIN_CAPACITY_PER_RESIDENT = 8` 里的「40 天农时」是**设计默认**，没有一手来源。它唯一的锚是「旧值 16 除旧容量 1,000 得 62 座 ≈ 每地点 71 人」这个形状。
- **未验证**：`tests/world-golden/**` 未跑（禁止修改，由 lead 处置）；`tests/population/baseline.json` 未动。
- **剩余风险**：`MAX_EAT_GRAMS` 是安全阀不是饭量，真实的饭量由「饥饿 rung × 营养值」决定；若将来把饥饿再调快，要先看这一条。另外 `world-sim` 的 `GRAIN_RELIEF_PER_GRAM` 与内容包 `goods.json` 的 `nutrition_bp` 是同一份数据的两个副本，改一处必须同步另一处。