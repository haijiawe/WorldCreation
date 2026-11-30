# `world-sim` 校准说明

这份文件回答一个问题：**`crates/world-sim` 里那些「看起来像实测」的数是哪来的**。

`crates/world-hydro/CALIBRATION.md` 管水文物理；这里只管**世界系统层**的数值——需求侧、用水侧、
生产侧那些没有流域数据可依的常数。两边口径一致：不得在没有真实数据校准时声称 D3。

| 标记 | 含义 |
|---|---|
| **实测** | 有可追的数据集、时间跨度与统计量 |
| **设计默认** | 没有实测依据，只是一个合理取值 |
| **本仓选择** | 本仓库自己的工程决定，不是物理事实 |

结论先行：**除默认日雨的「湿润日频率 + 湿润日均强度 + 湿干转移 + 15–36 天长旱风险」四项外，本文件登记的常数没有实测。** 日雨四项覆盖年均总量、湿润日频率、平均连续段、逐月季节、极端强度尾与 36 天长旱尾，但**没有逐日回放**；其余全是设计默认或本仓选择，所以这一层的 D 级天花板仍是 **D2**（有代码、有参数、有失败路径、有测试），不是 D3。

## 1. 用水需求侧

### 1.1 `water::PER_CAPITA_ML_PER_DAY` —— 人均生活用水 150 L/人/日

- 等级：**设计默认**
- 出处：无。本仓没有任何一手用水统计。
- 用途：`hydrology_system::site_demands` 把它乘上「活着的人数」，作为每个地点的生活用水需求。

### 1.2 `hydrology_system::AREA_BP_PER_ML_DAY` —— 每份额地块每天的取水量

- 取值：`297_619`（即 `1 area_bp = 297,619 mL/日`，R9 从 `1` 重标）
- 等级：**量级参照（设计默认）**
- 推导：`1 area_bp = 71.43 m²`（10 km² ÷ 14 地点 ÷ 10,000 bp）× 一季灌溉水深 0.5 m
  = 35,714,286 mL/季，除以 120 天生育期 = 297,619 mL/日。一块 2,000 份额的耕地一季取水
  ≈ 71,429 m³，与 14.29 ha × 5,000 m³/ha 的常识定额一致。
- 出处：**无一手来源。** 0.5 m 灌溉水深是农业水文的常识量级（小麦季 400–600 mm），不是本仓
  任何一片灌区的实测定额；71.43 m²/bp 是本仓自己的 1:1 空间设定。
- 旧值 `1` 是**模型自洽值**：它唯一的依据是「让水账在常识上说得通」，没有面积，也没有灌溉
  定额。R9 用空间尺度把它推成物理量，但等级仍是设计默认，不是实测。
- 用途（R5b）：`site_demands` 用
  `Σ{地块 ∈ {ARABLE, WATER}} area_bp × AREA_BP_PER_ML_DAY` 算农业需求，与生活用水相加，
  共同构成 `state.water.sites[*].demand_ml_day`。
- 它**不是**什么：不是作物的生理需水。作物真正的需水判据是 `CropSpec::water_bp`
  （`material::harvest_grams` 的分母），两者不是同一个数，不许在报表里混成一栏。
- 相对任何真实灌溉定额**未校准**。要升到 D3 需要：一片真实灌区的地块面积、作物结构、
  实际取水量，以及一个完整灌溉季的回放。
- 与 OPEN-35 同档：同属「空间/需求侧的程序化补值」，都不是实测。

### 1.3 `water::DEFAULT_WATERSHED_CAP_M3_PER_DAY` —— 全流域每日取水许可 13,699 m³

- 取值：`13_699`（R9 从 8,000 改为此值；文档旧行仍写 8,000，以代码为准）
- 等级：**业务约束**（不是实测）。见 `docs/09` OPEN-34。
- 来历：10 km²、年径流 500 mm → 5,000,000 m³/年 → 13,699 m³/日。它描述的是这个世界承认的取水规模，不是 Alptal 的物理产流。
- R11b 之后：Alptal 年雨 2,297.73 mm、产流系数 0.735 → 年径流约 1,689 mm → 10 km² 约 16.9M m³/年 → 物理日均约 46,300 m³/日。13,699 只相当于约 29.6%，所以许可从「约等于物理日均」变成「天天约束」。这是 OPEN-34 的新证据，不是本文件擅自改许可的理由。
- 报表必须同时给「约束前」与「约束后」两行，见 `water::DayLedger`。

### 1.4 `water::DEFAULT_TREATMENT_LOSS_PPM` / `DEFAULT_LOSS_PPM` —— 水厂 3% / 管网 8%

- 等级：**设计默认**。不是某个水厂的实际回收率，也不是任何一份管网漏损统计。

### 1.5 `water::STORAGE_DAYS` —— 蓄水容量相当于九十天的取水许可

- 取值：`90`（`WaterNet::storage_capacity_ml[c] = cap_ml_day × share_ppm[c] × STORAGE_DAYS`）
- 等级：**设计默认（SEEDED）**
- 出处：**无一手来源。** 本仓没有这座 10 km² 流域的水库库容、坝高、死库容或调度图。
- 选它的理由有两条，都是本仓的工程论证，不是实测：
  1. **量级参照**：真实水库常备 60–180 天供水，90 天落在这条经验区间的正中。这是量级参照，
     不是本流域的实测库容。
  2. **跨过本仓自己的旱季**：R11c3 的逐月二态 Markov + 15–36 天风险表平均连旱约 3 天、平均湿段约 3.9 天；240,000 天样本最大连旱 36 天。容量小于十天时水库在旱季开头就见底，蓄水这一层等于没加；容量给到一年以上，水库又永远装不满，`ΔS` 常年为正、账上看不到「放水」这条分支。90 天两头都不落空。
- 用途（R8）：`water::advance_day` 用它算每块的蓄水容量；取水从「当天产流 + 库存」里拿，
  产流溢出容量的部分才进河道。日账的闭合式因此是
  `产流 − 取水 − 进河道 == 蓄水变化`，容差 0。
- 它**不是**什么：不是一个可以被引用为「本流域水库容量」的数。换流域要换这一项，且必须重新
  登记；`stored_ml` / `storage_capacity_ml` 进状态（随快照读回来）正是为了让「换一个流域」
  换得掉这一套数。
- 与 OPEN-34 的关系：库容按**取水许可**定，不按多年平均产流定。理由是许可才是这个世界承认的
  取水规模，而产流只是一个没有一手数据支撑的降雨情景。

### 1.6 `hydrology_system::rain_climatology` —— 默认日雨逐月 Markov + 160 桶经验强度 + 15–36 天连旱风险（R11c2/R11c3）

- 取值：月份表 `MONTH_INITIAL_WET_PER_MILLE = [522, 498, 538, 549, 635, 681, 639, 639, 582, 496, 483, 514]`；月度湿→湿 `[731, 717, 739, 732, 770, 798, 765, 771, 727, 684, 712, 736]`；月度干→湿 `[296, 283, 297, 338, 396, 439, 412, 413, 374, 295, 271, 284]`；湿润日强度 `RAIN_HISTOGRAM_MM`（160 桶，`i` 桶代表 `i+1 mm` 的天数，总数 `RAIN_HISTOGRAM_TOTAL = 9,898`）；连旱尾 `DRY_RUN_HAZARD_PER_MILLE = [308, 222, 143, 167, 100, 333, 0, 333, 250, 333, 500, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1000]`（第 `15 + i` 天转湿的千分比，`DRY_RUN_TAIL_START = 15`、`DRY_RUN_TAIL_END = 36`）；块长 `WEATHER_BLOCK_DAYS = 256`；上限 `MAX_DAILY_RAIN_UM = 160,000`。
- 等级：**实测（有限）**。数据是 EnviDat `10.16904/envidat.380` 的 Alptal 日气象序列，1978–2025、48 个完整年、17,521 天；派生脚本在 `jobs/r11b-rain-calibration/derive_daily_stats.py`，派生结果在 `crates/world-sim/tests/data/alptal_daily_stats.json`，静态表由 `jobs/r11c2-rain-seasonality/generate_rain_climatology.mjs` 生成，**不手改**。
- 实测统计：湿润日（rain > 0）9,898 天、比例 **0.564922**；年均降水 **2,297.73 mm**（1,777.3–2,934.7）；湿润日均 **11.1428 mm**（中位 6.42、P90 28.4754、P99 59.903、最大 160.356）。连续干旱均值 **3.0 天**、P90 6、最大 **36**；连续湿润均值 **3.9 天**、P90 8、最大 30；相邻日转移 `wet_to_wet=743‰`、`dry_to_wet=333‰`、`wet_to_dry=257‰`、`dry_to_dry=667‰`。干段 15–36 天风险见 `dry_run_hazard_per_mille.per_mille`；月度值见派生 JSON 的 `monthly.<1..12>.initial_wet_per_mille` / `transitions_per_mille` 与 `rain_histogram_mm.counts`。
- 当前模型（R11c3，240,000 天）：逐月湿日 **52.18 / 50.75 / 53.17 / 55.12 / 62.68 / 67.86 / 62.86 / 63.15 / 57.84 / 48.61 / 49.37 / 50.90%**，全部落在实测 ±3pp（最大偏差 1.11pp）；360 天默认年另测，最大偏差 1.00pp。湿润日 134,974 天（56.24%）、日均 **11.30 mm**、P99 **60.00 mm**、最大 **160 mm**、年雨 **2,320.1 mm**（+0.98%）。持续测试另给湿日 56.20%、平均连旱 3.01 天、平均湿段 3.86 天、**最大连旱 36 天**。
- 用途：`hydrology_system::rain_on_planet` 按 `(world_seed, planet, day, clock.days_per_year)` 定位 256 天块；块首按当月初始湿日概率抽状态，块内前 14 天用前一天所在月的湿→湿 / 干→湿转移，干段达到 15 天后改用 `DRY_RUN_HAZARD_PER_MILLE`，36 天强制结束；湿日再按 1 mm 直方图累计逆 CDF 抽雨量。重算第 `offset` 天必须把前 `offset` 天的转移与雨量抽取都消费掉，因此 `rain_on` 仍可单独解释某一天，天气状态不落快照。
- **它不是什么**（D2 的边界，不许越级）：
  1. 不是逐日回放。它只对齐月度湿日比例、年均总量、湿润日强度尾与 36 天长旱尾；没有把 1978–2025 的逐日序列原样驱动。
  2. 不是完整持续模型。26–35 天风险为 **0‰** 是 48 年样本里没有干段在这些长度结束的经验值，属于小样本过拟合风险；块首 `dry_run=1` 会截断跨块干段。36 天尾能出现，但长旱尾的频率仍受这两条近似影响。
  3. 不是「本流域的天气发生器」。取水许可 13,699 m³/日、流域面积 10 km²、人均需求仍是设计默认或业务约束；雨参数仍不在 `calibration_digest` 里。
  要升 D3 需要：用真实逐日序列驱动同一模型并回放，且极值、长旱尾与季节分布都过门禁。
- 与 80 mm 暴雨的关系：`world-hydro` 的 `DESIGN_STORM_UM = 80,000` 是**单场暴雨情景**，不是本文件的日雨默认。两个入口不能混读；R11b 之前的文档把两者混成「10,220 mm/年」是错误口径。

## 2. 跨日蓄水接上之后（R8 实测）

R5b 时 `water::advance_day` **没有跨日蓄水**：供给池只来自当天的 `runoff_ml_day`，产流每天被
整列覆盖、取水每天清零。后果是每一天的水账都是「当天降多少、当天能用多少」，满足率呈双峰
（下雨就够分、不下就一滴没有），部分供给 **0 天**。

R8 把 `stored_ml` / `storage_capacity_ml` 加进 `WaterNet`，取水改从「当天产流 + 昨天库存」里
拿。同一条测试（`systems::farming_system` 的
`a_full_year_says_how_often_the_sky_pays_for_everything`）的改前 / 改后对比：

```text
R5b / schema 24（无蓄水）：零产流 238 天（65%）、喝饱 127 天、部分供给 0 天、一滴没有 238 天、
                        平均满足率 3479 bp、water.shortage 238 条、单日收成 0…3360 g（合计 274080 g）
R8  / schema 25（有蓄水）：零产流 238 天（65%）、喝饱 365 天、部分供给 0 天、一滴没有 0 天、
                        平均满足率 10000 bp、water.shortage 0 条、单日收成 600…3360 g（合计 820800 g）
R11b/schema 25（有蓄水 + 572‰/21 mm）：零产流 158 天（43%）、喝饱 0 天、部分供给 365 天、
                        平均满足率 8215 bp、water.shortage 365 条、单日收成 17600…98563 g（合计 24077530 g）
R11c1/schema 25（Markov 743‰/333‰）：零产流 162 天（44%）、喝饱 0 天、部分供给 365 天、
                        平均满足率 8203 bp、water.shortage 365 条、单日收成 17600…98563 g（合计 24044981 g）
R11c2/schema 25（逐月 Markov + 经验强度）：零产流 159 天（43%）、喝饱 0 天、部分供给 363 天、
                        一滴没有 2 天、平均满足率 8169 bp、water.shortage 365 条、单日收成 0…98563 g
                        （合计 23950806 g；2 天零收成是库容从空启动的前两天，起动期后 0 天）
R11c3/schema 25（加 15–36 天连旱风险）：与 R11c2 逐位相同（1,000 tick 年度场景未触发 15 天以上干段）
```

三点必须记住（不许只报好消息）：

1. **旱天绝收在起动期后消失了**：R8 当时 `harvest_min` 从 `0` 变成 `600` g；R11c2 把日雨季节化后，
   年初可能连着两天无产流、库容从空开始，所以 R11c2 的年度读数 `harvest_min` 又出现 `0`。但
   **起动期（前 10 天）之后零收成 0 天**；测试因此只排除前 10 天，不再把「第 1 天就有蓄水」当常态。
   这条改动写在 `farming_system` 的断言旁，不是放宽整年判据。
2. **R8 时「部分供给」在默认场景里仍是 0 天，那不是结构缺口，是库容太大**：默认库容按取水许可乘
   90 天算（每块约 2.9 × 10¹⁰ mL），而这个默认世界的日需求是 10³ mL 量级，差六个数量级——库永远
   灌满、永远抽不干。中间档因此只在**库容与需求同量级**时才出现，`water::tests::
   storage_makes_partial_supply_structurally_possible` 把那条路径钉住了（连旱四天依次走过
   满额 → 部分供给 → 一滴没有）。R11c2 之后局面反过来：逐月 Markov 与经验强度让产流仍有约 43% 的日子为零，
   取水许可 13,699 m³/日 成为天天约束，于是「喝饱 0 天、部分供给 363 天、一滴没有 2 天」——这**不是**
   新的结构缺口，而是许可成了瓶颈；它把 R8 那条「默认场景出不来部分供给」的判据满足了，同时把
   OPEN-34 推到台前。
3. **R8 的零产流天数一位没变**（238 天）：蓄水不改变降雨，只改变「这一天的雨能不能被攒起来」。
   R11b 改降雨后零产流从 238 天降到 **158 天（43%）**；R11c1 换成 Markov 链后是 **162 天（44%）**；
   R11c2 加季节与经验强度后是 **159 天（43%）**，这是天气序列的直接读数，不是蓄水改动。

## 3. 食物侧：作物单产、生育期与播量（R9 重标）

`material::CROPS` 的七个作物在 R9 之前是**模型自洽值**：小麦 120 单位/满额地块、180 tick 一季、
10 单位种子。它们唯一的依据是「与野生采集同一量级」，没有面积、没有单产、没有播量。

R9 按 1:1 空间尺度重标。换算链（`1 area_bp = 71.43 m²`，一块乡野地块 2,000 bp = 14.29 ha）：

    一季产量(kg) = 单产(t/ha) × 14.29 ha × 1000
    harvest_grams = 一季产量 × 100 / 2,000
    grow_ticks    = 生育期(天) × 24
    seed(单位)    = 播量(kg/ha) × 14.29 ha

| 作物 | 单产 t/ha | 生育期 天 | 播量 kg/ha | `harvest_grams` | `grow_ticks` | `seed` |
|---|---|---|---|---|---|---|
| 小麦 | 6.0 | 120 | 150 | 4,285 | 2,880 | 2,145 |
| 水稻 | 6.5 | 130 | 60 | 4,643 | 3,120 | 857 |
| 玉米 | 9.0 | 110 | 25 | 6,429 | 2,640 | 357 |
| 土豆（鲜重） | 20.0 | 105 | 2,500（种薯） | 14,286 | 2,520 | 35,714 |
| 蔬菜 | 25.0 | 75 | 5 | 17,857 | 1,800 | 71 |
| 棉花（皮棉） | 0.8 | 180 | 25 | 571 | 4,320 | 357 |
| 亚麻（纤维） | 0.7 | 100 | 60 | 500 | 2,400 | 857 |

- 等级：**量级参照（设计默认）**。单产与播量取 FAO / USDA 的世界平均量级，本仓没有引具体数据集
  的版本与年度；生育期取农学常识区间（小麦 120 天、水稻 130 天、玉米 110 天、土豆 105 天、
  蔬菜 75 天、棉花 180 天、亚麻 100 天）。
- 出处：**无一手来源的逐项引用。** 要升到 D3 需要一片具体农场/灌区的面积、作物结构、逐年产量
  与播量记录，以及一个完整生长季的回放。
- 它**不是**什么：不是任何单一品种的区试数据。`water_bp`（作物需水的满足率分母）本批**没有改**，
  它仍然是「作物要多少水」的相对判据，与 `AREA_BP_PER_ML_DAY` 的取水量不是同一个数。

### 3.1 连锁面：地点食物容量与行星承载量

| 常数 | 位置 | 旧值 | 新值 | 推导 |
|---|---|---|---|---|
| 地点食物容量 | `app-api/src/materialise.rs::food_capacity_of` | `200 + mm`，钳 200..2_600 | `mm × 734 / 1000` 公斤 | 71.43 ha × 25% 耕地 × 7.5 kg/ha/mm WUE × 2 天 ÷ 365 |
| 行星承载量 | `world-gen/src/layers/civilization.rs::BASE_CARRYING_CAPACITY` | 4,000,000 | 3,500,000,000 | 地球约 80 亿人 ÷ 温带世界典型系数 2.25 |

两者的等级同属**量级参照（设计默认）**：耕地占比 25%、WUE 7.5 kg/ha/mm、地球 80 亿人都是常识
量级，不是本仓任何一块流域的实测。地点容量取「两天的产量」是因为
`agriculture_system` 每 12 tick 产出 `food_capacity / 4`，一天正好 `food_capacity / 2`。

### 3.2 消耗侧与生育侧（R9 第二阶段）

第一阶段只重标了**产出**，消耗与生育还停在旧量纲上，于是「产得够、人却饿死、生育归零」。
第二阶段把这三个常数从第一阶段的产量锚点反推出来，锚点本身一位没动。

推导链（四步，每步可复核）：

```text
① 一块地一年 85.7 吨谷，养 1,428 人     （§3.1 的锚点）
② 每人每年 85,700 ÷ 1,428 = 60 公斤谷
③ 每人每日 60 ÷ 365 = 0.164 → 0.2 公斤（整数刻度取整）
④ 谷一公斤 600 基点 → 120 基点/日 → 24 tick → 5 基点/tick
```

| 常数 | 位置 | 旧值 | 新值 | 依据 | 等级 |
|---|---|---|---|---|---|
| 饥饿速率 | `systems/needs_system.rs::HUNGER_PER_TICK` | 50 基点/tick | **5** | 上面四步：一天 120 基点，正好是一天 0.2 公斤谷的热量 | 由产量锚点反推 |
| 生育垫底粮 | `systems/population_system.rs::GRAIN_PER_NEW_BEING` | 64（实为 64 公斤） | **73** | 新生儿头一年不产粮：0.2 × 365 = 73 公斤 | 由同一锚点反推 |
| 每人年口粮（座位） | `systems/population_system.rs::GRAIN_CAPACITY_PER_RESIDENT` | 16 | **73** | `food_capacity` 是**一年产量**（R10）；一人一年 0.2 × 365 = 73 公斤 | 由同一锚点反推 |

### 3.2b `food_capacity` 的语义统一（R10）

R9 留下的矛盾：同一个字段被一半消费者当**流量**读（`agriculture_system` 每 12 tick 收
`cap / 4`），被另一半当**存量**读（`capacity_for` 算 `cap / 8` 个座位）。一块年产 107 吨、
够养 1,464 人的地，座位只给 73 个——**差 20 倍**。

R10 把语义统一为**一年的谷物产量**，每个消费者各自求派生量：

| 消费者 | 派生 | 位置 |
|---|---|---|
| 收成 | `food_capacity / 730`（一个半模拟日） | `agriculture_system::cycle_capacity` |
| 座位 | `food_capacity / 73`（一人一年口粮） | `population_system::capacity_for` |
| 文化档位 / 开市门槛 / 医疗档位 | 年产量本身（阈值同步 × 365） | `culture.rs` / `charter.rs` / `life.rs` |

收成节奏与 R9 **逐位相同**：`cycle_capacity` 先把年产量折成 `harvest_grams` 读的等效容量
（× `HARVEST_CAPACITY_DIVISOR` 4 ÷ 730），两个常数合起来正是「每年 730 个收成周期」。
1:1 的产量锚点（一块地一年 107 吨、耗水 71,429 m³、够养约 1,464 人）一分未动。

**没有改的两个**（并在代码注释里写明理由）：

- `MAX_EAT_GRAMS` 仍是 1：库存单位是**整公斤**，比 1 小的非零值不存在；取 0.5 会被整型截断成 0，
  那是「永远不能吃」而不是「吃得少」。
- `GRAIN_RELIEF_PER_GRAM` 仍是 600：它是**食物配比**（谷 600 / 口粮 1000 / 面包 1200）而不是节奏，
  改它等于改营养表；且它与内容包 `assets/content/templates/goods.json` 的 `nutrition_bp` 是同一份
  数据的两个副本，改一处必须同步另一处。

### 3.3 单位口径（一次说清，避免再错）

`Grams` 是**质量**，到处都是公斤；一个库存单位折多少公斤由 `GoodSpec::mass_kg_per_unit` 定义：
食物 1、铁 10、秆草 25、木材/石料/黏土/炭 50、布/工具 5。所以 `food_capacity`、`food_stock`、
`GoodLedger::stock` 在食物上都是**公斤**；`relief_per_gram`、`MAX_EAT_GRAMS`、`GRAIN_PER_NEW_BEING`
名字里的 gram 是历史称呼，读作「每库存单位」。

### 3.4 人口侧：粗出生率、年龄别参照、命理寿元、寿数硬上限与出生台账（R12 / R15 / R16 / R17 / R18 / R19 / R21）

现实参照是**瑞士 2024 年**的一年粗率与 UN WPP 2024 分年龄死亡率，不是 Alptal 村级生命表：

| 量 | 参照 | 代码 | 等级 |
|---|---|---|---|
| 常住人口 | 9,048,900 | — | 实测（BFS 2024 临时结果） |
| 出生 / 死亡 | 78,000 / 71,800 | — | 实测（同上） |
| 粗出生率 | 8.7‰/年 | `BIRTHS_PER_MILLE_PER_YEAR = 9` | 参照四舍五入 |
| 粗死亡率 | 7.93‰/年 | `DEATHS_PER_MILLE_PER_YEAR = 8` | **仅参照**；R15/R17 用分年龄表，R18 默认改用命理寿元 |
| 分年龄死亡率 | 0 段 3.175‰、65–69 段 8.765‰、100+ 段 517.385‰ | `AGE_DEATH_RATE_PER_MILLION_PER_YEAR`（22 段） | UN WPP 2024，男女合计取整；**R18 起只作参照/诊断**，不在默认自然死亡路径 |
| 出生时预期寿命 | 84.2 岁（女 86.0 / 男 82.5） | 年龄别表逐日累加 **period e0 = 84.07 岁** | 参照 BFS 84.2，差 0.13；R18 只用它作命基锚点 84 的依据 |
| 寿数 | — | `MAX_FATE_LIFESPAN_YEARS = 98` | R18 生理硬上限，**不是人均寿命** |

数据文件：`crates/world-sim/tests/data/demography_switzerland_2024.json`；测试：`crates/world-sim/tests/demography_calibration.rs`。

- 出生概率按 `residents × rate × 1e6 / (1000 × days_per_year)` 每天每地点抽一次，28 人一年期望 **0.252**（R15 年龄金字塔改变育龄占比后，开局期望随结构小幅变化；模型本身未改）。
- R12 的粗死亡按 `rate × 1e6 / (1000 × days_per_year)` 每人每天抽一次，28 人一年期望 **0.224**；**R15 起默认系统不再用这条平线**，改为按 `Life::years(days_per_year)` 取分年龄年率；**R18 起分年龄表也退出默认路径**，改由命理寿元决定 `lifespan_days`。`DEATHS_PER_MILLE_PER_YEAR` 与 `AGE_DEATH_RATE_PER_MILLION_PER_YEAR` 只保留作全国参照与测试固定率（`with_mortality_rate_per_mille`）。
- 默认世界 R15 8,640 tick 实测 **28 条记录 / 28 存活**（0 出生、0 死亡）；第二年（17,280 tick）**25 存活 / 3 死**，3 条 `being.died` 全 actor **46**（年龄/自然），没有 actor 33（探险）。一年 0 死是 28 人小样本的正常结果，不是死亡逻辑没跑。
- **R16 死因账本**：每条生产 `being.died` 后紧跟一条 1 字节 `being.death_cause`，`being.died` 仍是 tick(8)+hunger(4)=12B；R16 默认年 one-shot **20.86 秒**、28 alive / 0 死 / 4,069 实时事件 / 8,536 档案、`state_hash=cd118a8b…`，`being.death_cause` 0 条；第二年 25 alive / 3 死 / 3 条 cause，全是 `OldAge=2`。实时 `event_count` 只 +3 是因为死亡与 cause 都是 durable 并已归档，不是少写。
- **R17 寿数硬上限**：`Life.lifespan_days` 固定为 98 年，`MIN_LIFESPAN_YEARS=70` 只保留一次 RNG 抽签位置，`initial_life` 不再把年龄夹到 `lifespan-1`，`newborn_life` 寿数同样 98。`OldAge` 只在 98 岁触发，98 岁前死亡全部由年龄别表抽 `Natural`。默认年 one-shot **26.88 秒**、12×720 **15.11 秒**、两者 `state_hash=0e37f14e…`、28 alive / 0 出生 / 0 死亡 / 4,069 实时事件 / 8,536 档案；第二年 **27 alive / 1 死 / 1 条 `Natural`（tick 9696）**，不再有 R16 的 tick 8640 集中 `OldAge`。`being.died` 12B 与 `SchemaVersion=25` 未动。
- **五年探针（契约外，不是多年回放）**：从第二年按 8,640 tick 分三段推到 43,200 tick，**26 alive / 2 死亡 / 2 条 `Natural`**（tick 9,696 与 24,936，actor 均为 46），无 `OldAge`，47,646 条档案，`state_hash=265287d0…`；三段合计 223.01 秒。没有 one-shot 43,200 tick，避免长调用 backpressure/OOM。
- **R18 命理寿元（默认路径）**：默认 `AgingSystem` 不再按年龄别表抽 `Natural`。`birth_day=current_day-age_days`，`civil_year=2000+birth_year_index`，出生时/分由 BLAKE3 派生；命基 `84 + 2*support - drain - balance`（`support=counts[day]+counts[resource]`、`resource=(day+4)%5`、`drain=8-support`、`balance=max-min`，夹 40..=95），大运 10 岁起运/10 年一步/只看年干阴阳，流年逐年，锚点 `Disaster/Plague/Conflict -2`、`Migration -1`、`Turning +2`（合计 ±8），最终夹 1..=98。到期写 `DeathCause::Fate=7`。
- **命基锚点从 65 调到 84 的实测原因**：首版 `65 + 3*support - 2*drain - balance` 均值约 62 岁。六臂 census（每臂 1,000 人）在 1,000 tick 内出现 **161 条 `Fate`**：`trade_on`/`movement_on`/`world_live`/`forage_only`/`nature_live` 均 839 alive / 161 deaths，`trade_off` 669 / 331。锚点 84 对回 R17 的 e0=84.07 后，同一六臂五臂降到 **988 / 12**，`trade_off` 746 / 254（242 饥荒 + 12 命理）。不是放宽断言，是纠正命基基准。
- **默认年（R18，365 天）**：one-shot 8,760 tick **24.37 秒**；12×730 **17.19 秒**；两者 `state_hash=42c79d1a…`、**28 alive / 28 being / 0 出生 / 0 死亡**、4,069 实时事件、8,680 档案、`mismatches=0`。续跑越过 tick **17,520** 后，档案出现 1 条 `being.died`/`being.death_cause`（actor 46，payload `07`=`Fate`）；但第二年快照的归档游标尚未包含它（`deaths-year2.json` 0 条），五年探针的 `deaths-5y.json` 才在 `through=262221` 中看到。五年探针到 43,800 tick **27 alive / 1 死**，档案 49,625 条，`state_hash=90d9a235…`，三段合计 **250.16 秒**。
- **R19 出生台账（默认路径）**：`Society.births` 为每个 being 存 `BirthRecord{birth_day, birth_hour, birth_minute, sex, father, mother, ancestral_virtue, bazi}`；开局 28 人由 `aging::initial_life` 抽起始年龄后写 `birth::founder_record`（开局既有居民：父母没有进入本世界人口表，但四柱完整，祖德按未知中性记 0，性别按种子/id 摘要，时/分沿用 R18 `fate_lifespan::birth_time` 的同一 BLAKE3 投影）。新生儿由 `PopulationSystem` 在同一 change set 先 `AddBeing` 再 `SetBeingBirth`，父亲/母亲按 `day_index + slot` 从同地点一男一女育龄者中确定；出生八字按当前 tick 的日/时/分排盘，性别按父母十六字 + 子女流年二字 + 祖德，祖德 = 父母均值 + 双方已兑现锚点均值（夹 ±100）。`SchemaVersion` 25→26，旧快照拒绝。
- **默认年（R19）**：one-shot 8,760 tick **23.22 秒**、`state_hash=e3d41350…`；12×730 分块同 `e3d41350…`、28 alive / 28 being / 0 出生 / 0 死亡、8,680 档案。第二年 `d8fe8d62…`，五年 `f9a635c1…` / 27 alive / 1 死（tick 17,520，`Fate`，出生日 `-30660`、时 3 分 51、男、开局既有居民）。默认一年 0 出生是 28 人、9‰/年下的正常小样本结果；新生闭环由 `a_birth_carries_a_birth_record_with_both_parents` 与出生率夹具证明。
- **R20 开局人口（默认与世界参照）**：`StartPopulation{total,regions}` 只选人数与 Region，年龄仍走 `aging::initial_life` 的 12 桶金字塔，性别仍由种子/id 摘要，四柱仍由出生时刻派生；不传参数仍是 28 人、初始 `8356c413…`、一年 `e3d41350…`。`--beings 28` 同哈希；`--beings 3` 一年 3 alive `e43258a7…`；`--beings 1000` 1,000 tick 988 alive `110ce6ad…`、一年 997 alive / 1,009 being（9 出生、12 死）`a3f5e817…`、用时 123.07 秒；3 人指定 `tropical_rainforest 1` 1,000 tick 3 alive `b9615c99…`。没有 City 实体，不把 Location 冒充真实城市；1000 人超过默认地点承载，“能跑”不等于“能繁荣”。
- **R21 出生台账投影（只读）**：`app-api::projection::BeingRow` 末尾追加 `birth: BirthRow | null`，正式开局 28 人的 28 行全部有性别、整岁、四柱、五行与出生时分；四柱只由 `fate-engine::constants` 转文本，年龄由 `culture::day_of` 与 `state.rules.days_per_year` 派生，不重算命盘。没有台账的 `census`/诊断状态是 `null`，Studio 显示“未登记”；不改 schema 26、快照、RNG、tick。这是读模型，不产生新的现实校准，也不把四柱文本当成现实出生登记。
- **R22 出生户（作者设定，不是住户调查校准）**：`BirthRecord` 末尾追加 `household_id: u32`，0 表示未立户。开局既有居民由 `app-api::materialise` 在写完出生台账后调用 `birth::assign_founder_households`：按 `Location` 的 `BTreeMap` 顺序、地点内 being id 升序，以固定尺寸循环 `[2,2,3,2,1,3,2,4,2,1]`（10 户 22 人，平均 2.2 人/户）切户，户号从 1 连续。这个 2.2 只是对瑞士 2023 户规模的粗对齐，尺寸是作者设定（SEEDED）。新生儿 `newborn_household` 优先继承母亲户号，无母亲继承父亲，均无则 0；同一 tick 多胎不新建户。真实世界读数：28 人 14 户、每户 2 人；3 人全地点 3 户、每户 1 人；1000 人 462 户（1–4 人/户，分布 92/244/84/42）。`BirthRow`/Studio 只读显示户号与同户存活人数。R26 前**没有** `Household` 实体、户主、成员表、住址、婚姻、抚养义务与继承顺序；R26 已补户实体/成员表，其余仍无。`census` 仍无出生台账。这是 D2，不是 D3。
- **R23 SEIR 病死并入死亡账本**：`seir_system` 仍只写 `seir.died`，不碰 `Being.alive`；`AgingSystem` 在下一个日界扫描 `Narrative.folded_events()` 里的 `seir.died`，对仍活着的 subject 写 `SetBeingAlive(false)`、`being.died`（12B）与 `being.death_cause=Disease(6)`，同一 subject 只收口一次。默认 28 人一年 8,760 tick `state_hash=8e8aa361…`、28 alive / 28 being / 0 出生 / 0 死亡；`event_feed` 4,102 条、`seir.census` 102 条，实时窗口内 `seir` 转移与 `being.died` 均为 0——但补审 `narrative-archive.bin` 5,599 条发现 6 条 SEIR 转移（2 例轻症：tick 0/43 暴露、26/48 发病、97/121 康复），0 条 `seir.died`。所以默认一年有 2 例轻症、0 疾病死亡，收口路径由 `aging_system` 的 `a_seir_death_is_settled...` 夹具证明，不能声称默认世界已经发生疾病死亡。一天延迟是 `AgingSystem` 日界节奏的已知代价；没有疾病发生率、接触网络、医疗资源或免疫期。
- **R25 分年龄生育形状（SEEDED，不是 D3）**：`aging::FERTILITY_RATE_PER_MILLION_PER_YEAR` 取 UN WPP 2024 瑞士 2024 的 7 段年龄别生育率（15–19 1.5‰、20–24 19.7‰、25–29 72.1‰、30–34 111.0‰、35–39 68.0‰、40–44 15.3‰、45–49 1.4‰，经 PopulationPyramid.net 读出；TFR 1.44）。代码表按每百万名女性每年存整数，JSON 参照与单测逐段对齐。**总出生率没有换成 TFR**：地点仍用 `birth_chance_per_million(residents, 9‰/年, days_per_year)`，年龄表只给母亲候选的相对权重；父亲仍按 `day_index + slot` 选，不改两个自由度。无年龄台账时用显式回退权重 50,000；只有一个母亲候选直接选；权重全零时退回旧顺序；多候选复用“本地点本 tick 已出生”的条件抽签，不新增 RNG。真实读数：默认 28 人 replay 8,760 tick `state_hash=8e8aa361…`、`first_divergence=null`（与 R24 逐位一致）；1000 人一年 8,760 tick **112.36 秒**、`state_hash=4e053372…`、995 alive / 1,010 being / **10 出生 / 15 死**，10 位母亲生育时年龄为 21–40 岁（20–24 2 人、25–29 2 人、30–34 4 人、35–39 1 人、40–44 1 人，15–19 与 45–49 各 0）。R20 同 seed 1000 人一年是 997 alive / 1,009 being / 9 出生 / 12 死；R25 的母亲 id 改变会改子女八字/性别，进而改后续配对与死亡，所以计数移动是真实下游效应，不是回归。R25 只改了“谁生”，没有婴儿/孕产妇死亡、婚姻、户实体或疾病概率；`S6-E7`/`CAP-050` 仍 D2。
- **R26 户实体 v1（SEEDED，不是 D3）**：`Society.households` 追加 `Household{id, founded_tick, members}`（成员表含死者），`SchemaVersion` 27→28，旧快照拒绝。开局沿用 R22 的 `[2,2,3,2,1,3,2,4,2,1]` 切户并建实体；新生儿在 `SetBeingBirth` 落地时由 `enroll_in_household` 入籍继承户；R24 摘要改为实体成员表优先、旧状态回退台账。真实 28 人（seed 1）初始 `926e947b…`、14 户 1..14 各 2 人、28 行全部有摘要；一年 8,760 tick **23.21 秒**、`9c5e244b…`、28 alive / 28 being / 0 出生 / 0 死。1000 人（seed 20261129）初始 `18eaa3c8…`；1,000 tick **6.46 秒**、`8f11bf47…`、1001 being / 986 alive / 462 户、1,001 行全部有摘要。六臂 1,000 tick 的 alive/births/deaths、逐地点死亡、粮食与运输逐位未变，只重钉六条 `state_hash`。户主、住址、婚姻、抚养、继承与迁出/分家/合并仍无；`S6-E7`/`CAP-121` 仍 D2。
- **R27 家庭 v1（SEEDED，不是 D3）**：`Society` 追加 `marriages`/`guardians`，`SchemaVersion` 28→29；`FamilySystem`（id 53，日频）按同地点、成年、异性、无有效配偶、非父母子女/同父同母兄弟姐妹、年龄差 ≤10 岁稳定贪心配对，每户每日最多 16 段；`AgingSystem` 在死亡当 tick 结束婚姻，其它死亡通道由 `FamilySystem` 兜底；孤儿优先同户最年长成年在世监护人；遗产按“有效配偶 → 子女 → 同户存活 → 同地点存活 → 国库”第一非空层独占，未成年份额给监护人或本人。真实 28 人（seed 1）初始 `fe7df288…`、一年 8,760 tick **25.43 秒**、`201b1313…`、28 alive / 28 being、1 段有效婚姻、3 个孤儿有监护人、总货币 28,000 文（钱包 26,242 + 国库 1,758）；1000 人（seed 20261129）初始 `9a902d11…`、1,000 tick **8.00 秒**、`4a7bec7c…`、1001 being / 986 alive / 462 户、247 段有效婚姻、202 个孤儿（163 个有监护人）、总货币 1,000,000 文（钱包 997,345 + 国库 2,655）。两档 replay 均 `first_divergence=null`。婚姻/监护/继承规则是作者设定/SEEDED，不是中国/瑞士婚姻法或继承法校准；离婚/再婚/收养/遗嘱/遗产税/户主/住址/迁出/分家/合并仍无；`S6-E7`/`CAP-120`/`CAP-121` 仍 D2。
- **R28 城市层级（SEEDED，不是 D3）**：`Physical` 追加 `cities`，`SchemaVersion` 29→30；`City` 是区域内的地点集合（不是行政区），复用 `EntityKind::Settlement`，每 region 一城、覆盖该区全部地点，`name="{region_name}城"`，`reference` 取 `geo.rs` 的 15 个气候代表城市。真实 28 人（seed 1）初始 `d1698d50…`、一年 8,760 tick `30d50da0…`、28 alive / 28 being / 7 城 / 14 地点；1000 人（seed 20261129）初始 `8d5a0f96…`、1,000 tick `0ca40d8c…`、1001 being / 986 alive / 7 城。两档 replay 均 `first_divergence=null`；事件/变更计数与 R27 逐位相同（28 人 54,845 / 1,856,570；1000 人 7,829 / 4,403,465），只有 `state_hash` 因 schema+`cities` 换新。城市无边界/政府/财政/人口普查/建城拆城迁城；现实参照是作者选取的气候代表、不是世界坐标；真实高程/地形与路程仍缺。
- **R29 疾病与医疗 v1（SEEDED，不是 D3）**：`WorldState` 末尾追加 `health: Health { immunity_until: BTreeMap<EntityId,u32> }`，`SchemaVersion` 30→31，旧快照拒绝。免疫是本地日语义：`day < until` 免疫，到期当天起可再感染；免疫期 `IMMUNITY_DAYS=180` 是“一个流感季”的设计默认，无同株血清学数据。SEIR 的易感集合改为“当前 E/I + 未免疫”，不再用所有历史转移当终身免疫；引入只在没有活跃病例的日界抽 `INTRODUCTION_PROBABILITY_BP=50`（0.5%/日，28 人一年期望约 1.8 次），对齐 R23 档案里的 2 例轻症观测。分年龄 CFR 五档 `[10,2,5,15,60]` bp（0–4/5–17/18–49/50–64/65+），总体仍锚 0.1%；治疗容量按 `life::medical_level(food_capacity)` 得每地点 1–5 位，活跃病例按 being id 排序，序号小于容量者按 `TREATED_CFR_FACTOR_BP=4000`（40%）折减，治疗不是自动全愈。暴露在同一 change set 写 `SetBeingEnergy`，精力减 `DISEASE_ENERGY_COST_BP=1500`（最低 0），恢复不额外补。孕产妇死亡用 MMR `5/100000`（<18 2×、35–39 2×、40+ 5×）在产后次日抽；婴儿死亡用 NMR `2.4/1000` 折日风险（24/10,000、365 天折日 = 6 百万分）对 `age_days < 365` 每日抽；命中分别写 `DeathCause::Maternal=8`、`Infant=9`。真实 28 人（seed 1）初始 `e94e0d14…`、一年 8,760 tick `e15625d4…`、28 alive / 28 being / 0 出生 / 0 死，`health` 全零、归档 8,674 条无 SEIR 记录（R28 同 seed 有 6 条 SEIR 转移，0.5%/日下这一年没有引入）；1000 人（seed 20261129）初始 `666e6d89…`、1,000 tick `645f9d1f…`、1001 being / 986 alive，`health` 有 **41 活跃病例（33 暴露 + 8 感染）、98 免疫、1 在治**，全部在 `tropical_savanna site 2`；`seir` 档案 139 暴露 / 17 感染 / 8 康复 / 0 疾病死亡，孕产妇/婴儿死亡 0。两档 replay 均 `first_divergence=null`。CFR/MMR/NMR 是公开参照下的 D2 参数，不是年龄别真实校准；没有医院/医生实体、医疗财政、药品供应链、接触网络、家庭内传播、疫苗/隔离/多种疾病。
- **这不是 D3**：命基、喜忌、大运顺逆与事件权重都是作者设定（SEEDED），不是命理典籍校准；世界历投影不是真实出生时刻，也没有真实星历/经纬度/真太阳时；性别规则是典籍方向 + 作者量化（R19 已落地性别，但不等于现实性别比校准）。`S6-E7`/`CAP-050`/`CAP-053` 仍 D2，`CAP-073`/`CAP-120`/`CAP-121` 仍部分。

### 3.5 文明法七字段（R47，业务约束不是实测）

`WorldRules.civil: CivilLaw` 把 R27 的家庭规则从 Rust 常量搬进世界状态，`SchemaVersion` 34→35。

| 字段 | 默认值 | 合法范围 | 依据 |
|---|---|---|---|
| `adult_from_years` | 18 | 14..=30 | R27 常量；18 是《民法典》成年年龄的数量级参照，不是法律移植 |
| `spouse_max_age_gap` | 10 | 0..=40 | R27 常量；作者设定的配对稳定性参数，没有婚配年龄差的统计分布 |
| `max_marriages_per_day` | 16 | 1..=256 | R27 常量；每户每日婚配上上限，防同 tick 配对爆炸，不是民政局办件量 |
| `marry_to_years_male` | 59 | `adult`..=99 | R27 常量；男方可婚上限，作者设定 |
| `marry_to_years_female` | 49 | `adult`..=99 | R27 常量；女方可婚上限，作者设定 |
| `inheritance_tax_bp` | 0 | 0..=10000 | 零表示不征；遗产税没有现实参照，只是让「税」成为一个可调的量 |
| `inheritance_rule` | `SpouseFirst` | 0/1/2 | R27 的「配偶→子女→同户→同地」；`ChildrenFirst` / `EqualSplit` 是作者设定的另两档 |

- **默认零变化靠测试钉死**：`defaults_are_bit_for_bit_the_old_constants` 逐字段对齐 `family::ADULT_FROM_YEARS` 等常量；六臂的 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 与 R46 逐位相同，只有六条 `state_hash` 因 schema 35 换新。
- **范围是业务约束**：14..=30 岁的成年年龄、≤40 岁的婚配年龄差、≤256 的每日婚配数都是「不许写出自相矛盾的法律」的护栏，没有任何一条来自人口学或法学实测。写进去的数只要落在范围内就会被接受，不保证能跑出合理社会——那是后续批次的事。
- **遗产税没有真实世界 A/B**：`world_id` 全局唯一，同 seed 的第二份世界目录会被 save 索引拒绝（`stale generation`），所以「同一段死亡在 0% 与 100% 税下的国库差」无法用两份真实世界对照。税的实际效果只在 `an_inheritance_tax_lands_in_the_treasury_before_the_heirs`（300 文 → 国库 30 / 配偶 270）与命令落地/读回上验证。
- **没有立法程序**：`set_civil_law` 是玩家命令直接改法，`civil_law.changed` 记的是「谁在哪个 tick 把哪条法律从什么改成什么」，不是议会表决或判例。

### 3.6 土壤与侵蚀（R48，生物群区参照不是实测）

`world_hydro::soil` 把「这块地的土好不好」做成 `Region::climate_code` 的纯函数：15 档气候码各一套
质地、年降水参照、USLE 可蚀性 `K` 与未侵蚀地力，侵蚀率按 USLE 的简化式算出，最后折成
`farming` 的收成乘数。**不新增世界状态，`SchemaVersion` 仍是 35。**

| code | 气候 | 年降水 mm | 质地 | K×1e4 | 肥力 bp | 耕地侵蚀 0.01 t/(ha·yr) | 耕地地力 bp |
|---|---|---|---|---|---|---|---|
| 0 | tropical_rainforest | 2,400 | clay | 1,800 | 7,500 | 14,357 | 5,346 |
| 1 | tropical_monsoon | 1,800 | clay_loam | 2,800 | 9,000 | 14,392 | 6,409 |
| 2 | tropical_savanna | 1,000 | loamy_sand | 1,200 | 6,000 | 2,380 | 5,714 |
| 3 | desert_hot | 150 | sand | 300 | 3,500 | 32 | 3,497 |
| 4 | desert_cold | 120 | loamy_sand | 1,200 | 3,500 | 86 | 3,494 |
| 5 | steppe | 350 | silt_loam | 4,500 | 8,000 | 1,687 | 7,730 |
| 6 | mediterranean | 650 | clay_loam | 2,800 | 9,000 | 2,817 | 8,493 |
| 7 | humid_subtropical | 1,400 | clay | 1,800 | 8,500 | 6,165 | 7,451 |
| 8 | oceanic | 900 | silt_loam | 4,500 | 10,000 | 7,597 | 8,481 |
| 9 | continental_humid | 750 | silt_loam | 4,500 | 9,500 | 5,610 | 8,434 |
| 10 | continental_dry | 300 | loamy_sand | 1,200 | 5,000 | 342 | 4,966 |
| 11 | subarctic | 400 | loamy_sand | 1,200 | 5,500 | 558 | 5,438 |
| 12 | tundra | 250 | sand | 300 | 3,000 | 67 | 2,996 |
| 13 | ice_cap | 100 | sand | 300 | 0 | 14 | 0 |
| 14 | highland | 600 | loamy_sand | 1,200 | 5,500 | 1,063 | 5,383 |

口径：

- **降雨侵蚀力是插值不是幂**：`R = 0.0489 · P^1.61` 只在 8 个节点上算出来（100/300/500/750/1000/1500/2000/2500 mm），中间线性插值，表下沿走「过原点的直线」。领域代码禁止 `pow`，这是唯一的合规做法；节点值与公式的偏差在节点上是 0，在节点之间按线性逼近。
- **`LS` 是常量 0.3**：没有坡度与坡长数据，山区与平原一个样。这是本批最大的缺口，写在 `docs/15` 的 gap 里，不是隐藏假设。
- **侵蚀没有存量**：没有「表土厚度」状态，所以侵蚀只折当年地力，一块地不会越种越薄。封顶 40% 是防止「把一块地判死」。
- **`P = 1`**：没有水土保持措施、梯田、等高耕作。
- **表值是生物群区参照**：年降水来自 Whittaker 生物群区图的量级，`K` 取 FAO 质地分类范围的中点，肥力是作者按「保水保肥」排的相对值。没有一条来自这个世界的实测。
- **`agriculture_system` 不接**：它读 `economy::harvest_grams`（4 参数），算的是「这块地一年能产多少」的容量口径；田块的实际收成是 `material::harvest_grams`（6 参数）。两条路径只折一条，避免容量与产量双重打折。
- **六臂动的是粮食不是人**：R48 实测 alive/births/deaths 与逐地点死亡、transport 四项与 R47 逐位相同，`grain_by_location` 全线下移（savanna 两站点 −600 到 −1,600 g 最明显），六条 `state_hash` 全换。band 宽度一条未改，只重钉锚点。

### 3.7 种群结构与演替（R49，作者设定不是实测）

R49 把「一个物种有多少生物量」补成「这些生物量里有多少是幼体、成体、老体」，再给每个区域一个
演替成熟度。**`SchemaVersion` 35→36**：`Ecology` 末尾追加 `cohorts`/`succession` 两张表。

三条日率（`world_sim::nature::ecology`）：

| 常量 | 值 | 含义 | 折算到一次通路（默认半日） |
|---|---|---|---|
| `RECRUIT_PER_DAY_BP` | 300 | 幼体每天长成成体 | 150 bp |
| `SENESCE_PER_DAY_BP` | 40 | 成体每天进入老年 | 20 bp |
| `ELDER_MORTALITY_PER_DAY_BP` | 120 | 老体每天自然死亡（离开账本） | 60 bp |
| `JUVENILE_TAKE_BP` | 6,000 | 单次捕食最多取走幼体的份额 | 60% |

稳态形状（解析解，不是实测）：设 `J→A = 0.03J`、`A→E = 0.004A`、`E→死 = 0.012E`，解
`0.03J = 0.004A` 与 `0.004A = 0.012E` 得 `J = 0.1333A`、`E = 0.3333A`，于是
**幼 9.1% / 成 68.2% / 老 22.7%**。这个形状只用来判断参数是否「长得像种群」，不是校准结论。

演替（`world_sim::nature::ecology`）：

| 常量 | 值 | 含义 |
|---|---|---|
| `SUCCESSION_PER_DAY_BP` | 10 | 成熟度每天上升（从 50% 恢复到顶极约 500 天） |
| `SUCCESSION_FLOOR_BP` | 2,000 | 成熟度为零时仍保留的承载能力份额（先锋群落 20%） |

`succession_bp = 2,000 + 8,000 × maturity / 10,000`，`producer_capacity = base × output_bp/10,000 × succession_bp/10,000`。
退化（`output_modifier_bp` 下降）**立刻**把成熟度压回，恢复按日爬升；缺省成熟度是 10,000
（顶极群落），所以没有登记演替的区域承载能力与 R48 逐位相同。

口径与缺口：

- **参数是作者设定**：三条日率与演替速度都是「看起来合理」的整数，没有一条来自真实种群统计。
  `E7a` 才是有真实数据的那一格（粗出生率/粗死亡率/预期寿命），本格是它的结构前提，不是它的校准。
- **`biomass` 仍是唯一权威总量**：`cohorts` 是最近一次生命通路写下的细分，允许滞后一次通路；
  读取时缺省读作「全是成体」。任何把三项相加当总量的读取都是错的。
- **只做结构，不做个体**：个体仍是生物量的纯投影（CAP-032），生境斑块判定明确不做（`docs/15` 的 gap）。
- **老体死亡不写事件**：它是一个 mutation（`SetCohorts` 少一份、`SetBiomass` 少一份），
  不进 `narrative.events`；观测走 `info.ecology` 与 `EcologyView`。
- **六臂看不到它**：六臂只跑 1,000 tick = 83 次通路 ≈ 41 个世界日，老化还没把老体份额推到能改变
  捕食与出生的程度，所以 alive/births/deaths、逐地点死亡、`grain_by_location` 与 transport 与 R48
  逐位相同，只有六条 `state_hash` 因 schema 36 换新。真正的行为差异要跑一年才看得见
  （28 人 seed 1 一年的归档从 8,674 条降到 6,212 条，见 `jobs/r49-population-structure/verification.md` §7）。

## 4. 复现方式

- 年度实测：`cargo test -p world-sim --lib a_full_year_says -- --nocapture`
- 作物供水三行：`cargo test -p world-sim --lib the_water_account_scales -- --nocapture`
