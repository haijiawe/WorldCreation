# JOB-0023 — 人口承载上限：验证报告


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

施工单元：`u-population`（父代理 `lead`）。
契约：[`contract.md`](contract.md)。本报告按 9 节格式给出。

---

## 1. 身份与判定

| 项 | 值 |
| --- | --- |
| 任务 | 全开臂（`--movement on --forage on`）deaths = 0 且人口 1000 tick 涨到 2318、99.96% 挤在 `tropical_rainforest site 1` |
| 判定粒度 | **部分（partial）** —— 承载上限现在真正约束「社会迁移目的地」与「生育」，但**不是生存侧的硬上限**，详见 §7/§8 |
| 是否升 `SchemaVersion` | 否（仍为 5，未新增任何 `WorldState` 字段） |
| 是否新增系统 | 否（`systems/mod.rs` 的 `ALL_META`、`registry_validation.rs` 的系统数与冲突集均未改动） |
| 是否碰自然层 18/19 | 否。`tools/dev/worldctl/src/census.rs` 的 `registry(trade, movement)` 是手写 15 个核心系统 + 按 flag push `MovementSystem`(3)/`TradeSystem`(17)，**从不包含** `NatureWorldSystem`(18)/`NatureLifeSystem`(19)。缺陷与自然层无关 |
| 已提交基线 | **逐位不变**（§3 门禁 6，§5 四臂中的 `off/off` 臂 hash 即 `trade_on` 基线） |
| 判定 | **部分（partial）**（承载上限真正约束社会迁移目的地与生育，但不是生存侧硬上限） |

**对主理人判断的裁决：部分正确，但因果链错了一环。**
「无承载上限」成立（但真身不是"数值太大"，而是"座位按 resident 计数 + 新生儿立刻迁走 ⇒ room 被反复花掉"）；
「迁移全往最肥点送」**不成立**——把人全部搬到 `site 1` 的是 `Socialize` 走的 `busiest_location`（**最挤**、不是最肥），
`Forage` 的 `most_stocked_location` 只是每 12 tick 约 100 人的次要通道。证据见 §2.1。

---

## 2. 交付物

### 2.1 机制证明（探针实测，seed 1 / `realistic_earth` / 1000 beings / `Spawn::Even`）

临时探针 `tools/dev/worldctl/src/bin/pop23_probe.rs`（已删除）逐 tick 打印 `alive/dead/max_hunger/over8k/sum_h/intent 分布`、
`site 1` 的 `stock/cap/regen/market_grain/has_food/residents`，以及每 location 终局表。

**初始地理（14 个 location，7 个 region）**

| location | `food_capacity` | `food_stock` | `regen_per_tick` | 座位 `cap/16` |
| --- | --- | --- | --- | --- |
| `tropical_rainforest site 1,2` | 1300 | 1300 | 13 | 81 |
| `ice_cap site 1,2` | 1300 | 1300 | 13 | 81 |
| `tropical_monsoon site 1,2` | 707 | 707 | 7 | 44 |
| `tropical_savanna site 1,2` | 497 | 497 | 4 | 31 |
| `oceanic site 1,2` | 463 | 463 | 4 | 28 |
| `continental_dry site 1,2` | 253 | 253 | 2 | 15 |
| `tundra site 1,2` | 176 | 176 | 1 | 11 |

座位总量 Σ = **582**。`census::populate` 用全部 14 个点轮转撒人 ⇒ 每点 71–72 人（前 8 点 72）；
饥饿阶梯 `HUNGER_BASE=400 + 1900 * (counter % 5)` ⇒ 400/2300/4200/6100/**8000**（每 5 人一个 8000）。
初始市场 GRAIN 全 0。

#### 问题 1：谁在给这些人食物？

三条彼此独立的供粮通道，全都不看"这个点有多少人"：

1. `resource_system`（`RUN_EVERY_TICKS = 6`）：`food_stock + regen_per_tick` clamp 到 `food_capacity`，然后每个
   `hunger > 0` 的 alive being **最多吃 1 g**（`HARVEST_PER_BEING`），`hunger - 400 bp`、`energy + 100 bp`。
   实测：t=1 `site1.stock` 1300 → 约 1228（`d_sum = -1_302_350`）；t=7 1228 → 240（`d_sum = -323_590`，914–988 g/次）；
   t=13 之后 `site1.stock = 0`。
2. `agriculture_system`（`RUN_EVERY_TICKS = 12`）：每点按 `economy::harvest_grams(food_capacity, climate, season, ecology)`
   产 GRAIN 进市场 ledger。`site1` 每次约 **282–325 g**（`1300/4 × climate × season × ecology`）。
3. `consumption_system` + `market`：同 tick 内把上面产的粮吃掉（每人最多 `MAX_EAT_GRAMS = 5 g`，`MEAL_RELIEF_PER_GRAM = 1000 bp`）。

#### 问题 2：为什么 `grain = 0` 却不饿？

`grain_by_location` 是在 tick 边界取的市场快照，而 `site1` 的粮**在同 tick 内被吃干净**，所以快照恒为 0 —— 0 不等于没粮。
决定性数字（t=13）：`site1` 市场 grain 快照 0，但 `mkt_grain` 从 9 跳到 1263，同 tick `d_sum = -285_220`（全场饥饿总降）；
t=37 同样 `mkt 9 → 1263`、`d_sum = -212_220`。`cognition::has_food()` 是「市场 GRAIN 库存 **或** `location.food_stock` 任一 > 0」的并集，
在被吃空之前它一直是真 ⇒ 饥饿者拿到 `Forage`/`Move`。

**deaths = 0 的真实原因**（不是我关掉了死亡通道，`needs_system` 的 `hunger >= 10000 ⇒ alive = false` 一直有效）：
`HUNGER_FORAGE_THRESHOLD = 8000`，饥饿一越过 8000，`movement_system` 就能在 **1–2 tick 内**把该 being 送到全图任一有粮/有 stock 的点吃满，
把 hunger 压回 8000 以下，`hunger` 永远到不了 10000。实测通勤环：
t=28–29 出现 100 人 `intent = move`；t=30 到达 `mkt 1263 → 981 → 481`（100 人 × 5 g），t=31 回 `idle`；t=32 起又全员 `socialize`。
t=200 时 `max_hunger = 7830`，t=40 时 6520，**从未到 9000**；`over8k` 计数恒 0。
每 tick 饥饿总增量精确等于 `30 × 社交人数 (+50 × idle)` = 30080/tick（1001 人社交），与 `needs_system::intent_deltas` 逐位吻合。

#### 问题 3：为什么 2318 人能活在同一个点？

两件事叠加，**都不是"迁移往最肥点送"**：

**(a) 聚集：`Socialize` 走向"最挤"的点。** `movement_system` 旧代码 `BeingIntent::Socialize => busiest_location`，
而 `busiest_location` 取 alive 人数最多的 location（平局最小 id）。t=1 时 `site1` 有 72 人（最多），
于是 1000 人中所有走 `Belong` 目标的人（除 hunger = 8000 的那 200 人）在 t=2/t=3 两跳内全部走进 `site1`；
`site1` 从此永远最大 ⇒ 正反馈锁死。t=3 起 `site1 = 1001/1002`，t=200 = 1221/1225，t=1000 = 2317/2318。
**旧规则把人往最挤的地方送，不是往最肥的地方送。** `Forage → most_stocked_location` 只是次要通道。

**(b) 印人：`population_system` 的座位上限按 resident 计，而新生儿立刻迁走。** 旧 `run()` 对每个 location 算
`residents = population_at(...)`、`room = capacity_for(food_capacity) - residents`。
**`residents = 0` 的空点 `room` 仍是 81**，而且空点的市场 GRAIN 因无人消费而累积（终局 594/534/453/…，每个 ≥ 64）⇒
`affordable_births = stock/64 ≥ 4` ⇒ 每个空点每 24 tick 生成 `MAX_BIRTHS_PER_LOCATION_PER_RUN = 4` 个新生儿；
新生儿下一 tick 就走去 `site1`，空点 `residents` 回到 0，`room` 又被花掉一次。12 个空点 × 约 2.6 × 41 次 run ≈ **1318 births**，
与实测 1318 吻合。**这才是"无承载上限"的真身：不是上限数值太大，而是上限被反复重花。**

基线臂（`movement off / forage off`，1000 tick）逐点终局旁证：`rainforest1 81 (= seats)`、`rainforest2 81`、`monsoon 72`、`tundra 35`，
`ice_cap 1/2 = 0` —— 后期 `room = 0`，所以 births 只有 18。基线本来就在用这个座位上限。

### 2.2 修复（3 个语义点，全部由状态派生，无新增魔数）

| # | 文件 | 改动 | 理由 |
| --- | --- | --- | --- |
| 1 | `crates/world-sim/src/systems/population_system.rs` | 新增 `pub const BREEDING_RESIDENTS: u32 = 2;`；`run()` 内 `if residents < BREEDING_RESIDENTS { continue; }`；`capacity_for` 改为 `pub` | 出生是"已经住在这里的人"产生的，不是土地凭空造人。没有这一条，座位上限就不是上限：空谷出生的人下一 tick 就走掉，`residents` 归零，`room` 被反复花掉 —— 人口印钞机。`2` 是最小的诚实数字（一对才能生育），且刻意等于 `cognition::SOCIAL_MIN_ALIVE_AT_LOCATION` 但**分开保留**（两者回答不同问题，不能让一个悄悄跟着另一个漂移） |
| 2 | `crates/world-sim/src/systems/movement_system.rs` | `Forage` 改为只在本 region 内、且目标 `food_stock` **严格大于**当前点才移动（新 `richest_in_region`） | 觅食是本地的、只上坡；旧规则走向全图最肥点会把各区域的存量抽干，且与"觅食是本地行为"语义矛盾 |
| 3 | `crates/world-sim/src/systems/movement_system.rs` | `Socialize` 改为走向「人数最多但仍有 room」的点（新 `busiest_location_with_room`），`room = capacity_for(location.food_capacity)`（与生育**同一口径**），且一 tick 内进入某目的地的名额受剩余座位限制、按 `EntityId` 升序分配 | 人群不能在下一次人口 run 之间挤爆山谷。座位数**由 `Location::food_capacity` 派生**，复用 JOB-0017 已有的政策常数 `GRAIN_CAPACITY_PER_RESIDENT = 16 g/居民`，让"人群容量"与"生育容量"回答同一个问题 |

**没有做的事**：`needs_system` 的饥饿致死通道一行未改；`resource_system`/`agriculture_system`/`consumption_system` 未改；
`census` 的 `registry()` 未改；未新增 `WorldState` 字段；未升 `SchemaVersion`。

### 2.3 修后行为（`cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks N --trade on --movement on --forage on`）

| ticks | alive | births | deaths | 最大站点占比 | `state_hash` |
| --- | --- | --- | --- | --- | --- |
| 50 | 1006 | 6 | **0** | `tropical_rainforest site 1` 95/1006 = **9.4%** | `e835abb2c887ecf97477129a892d8ee9845189d0adebc3dc34f53b45b990845f` |
| 200 | 989 | 6 | 17 | `tropical_rainforest site 1` 109/989 = **11.0%** | `8cfb3e66e88c8726e0accac77ebbcde5d3440b59ef1263a8f8ccc94ad4e400a2` |
| 1000 | 859 | 6 | 147 | `tropical_rainforest site 1` 99/859 = **11.5%** | `df44b12398ae3a23821415f0e8331130b303df4bcadd2cab174ac15df6b5e354` |
| 2000（稳定性外推） | 779 | 6 | 227 | `tropical_rainforest site 1` 89 = 11.4% | `5c016a98e509465204f8d2ad480f6b88ff69e23adb842c9237dcbca725b2a5c5` |

修前对照（主理人表）：50 → 1052/52/0，site1 97.5%；200 → 1225/225/0，99.7%；1000 → 2318/1318/0，**99.96%**。

50 tick 时 1006 人仍略多于座位总和 582 —— 这是**有意保留**的：座位是"生育上限"，不是"生存上限"，
初始 1000 人是被撒进来的，不该被座位瞬间抹掉。

### 2.4 四臂（1000 tick）

| movement | forage | alive | births | deaths | `state_hash` |
| --- | --- | --- | --- | --- | --- |
| off | off | 759 | 18 | 259 | `f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e`（**= 已提交 `trade_on` 基线，逐位一致**） |
| off | on | 834 | 18 | 184 | `0c110fffa7ae36146edd7f356407967fe3e1c3fbd0bda2b0531df5726cf32ec7` |
| on | off | 725 | 47 | 322 | `3b69df7534181611771b17f33565dacab234130b85a269ac237c07cc50ab0a62` |
| on | on | 859 | 6 | 147 | `df44b12398ae3a23821415f0e8331130b303df4bcadd2cab174ac15df6b5e354` |

另：`--trade off --movement off --forage off`，1000 tick ⇒ `706 / 18 / 312`、
`adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404`（**= 已提交 `trade_off` 基线，由 `just test-population` 实测**）。

---

## 3. 门禁表

| # | 门禁 | 命令 | 原始结论 |
| --- | --- | --- | --- |
| 1 | 编译 | `cargo check -p world-sim --all-targets` | `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 3.43s` |
| 2 | 测试 | `cargo test -p world-sim --all-targets` | `targets=17 passed_sum=445 failed_sum=0`（旧：436 passed / 0 failed / 17 target；**+9 条新增测试**，全部在 lib target：283 → 292） |
| 3 | clippy | `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | `Finished \`dev\` profile ... in 4.96s`（无 warning，`-D warnings` 未触发） |
| 4 | fmt | `cargo fmt -p world-sim -- --check` | `fmt_exit=0` |
| 5 | 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | `boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=416 violations=0` |
| 6 | 基线 | `just test-population` | 见下方原始行，两条都 BIT-IDENTICAL |
| 7 | 行为 | 3 条 `census` 命令 | 见 §2.3/§2.4 |
| 8 | 变异 | 5 条 | 见 §5，全部真红 |

门禁 6 原始行（尾随运行，`exit 0`，`test-population: 36.9 s wall`）：

```
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 10.09s
trade_off/baseline: alive=706 births=18 deaths=312 state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404
trade_off/provenance: measured hash is BIT-IDENTICAL to the recorded hash
trade_on/baseline: alive=759 births=18 deaths=259 state_hash=f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e
trade_on/provenance: measured hash is BIT-IDENTICAL to the recorded hash
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 10.09s
```

`tests/population/baseline.json` **逐字节未改**（SHA-256 `F1D55B9EB6009409B451D04D56CDA3AE9B2D6C567AD8935A643566AD26E0D9C8`，本单元从未写入该文件）。

---

## 4. 行为覆盖（真实命令输出）

### 4.1 全开臂 50 tick（注意 `grain_by_location` 里 `site 1` 已非 0 —— 不再被吃空到快照为 0）

```json
{"alive":1006,"alive_by_location":{"continental_dry site 1":66,"continental_dry site 2":66,"ice_cap site 1":71,"ice_cap site 2":81,"oceanic site 1":70,"oceanic site 2":70,"tropical_monsoon site 1":71,"tropical_monsoon site 2":71,"tropical_rainforest site 1":95,"tropical_rainforest site 2":90,"tropical_savanna site 1":70,"tropical_savanna site 2":70,"tundra site 1":58,"tundra site 2":57},"archetype":"realistic_earth","beings":1000,"births":6,"deaths":0,"deaths_by_location":{},"forage":true,"grain_by_location":{"continental_dry site 1":0,"continental_dry site 2":0,"oceanic site 1":6,"oceanic site 2":6,"tropical_monsoon site 1":491,"tropical_monsoon site 2":413,"tropical_rainforest site 1":600,"tropical_rainforest site 2":600,"tropical_savanna site 1":17,"tropical_savanna site 2":2,"tundra site 1":0,"tundra site 2":0},"identity":"1000 + 6 - 0 = 1006","locations":14,"movement":true,"seed":1,"spawn":"even","state_hash":"e835abb2c887ecf97477129a892d8ee9845189d0adebc3dc34f53b45b990845f","tick":50,"ticks":50,"trade":true,"transport":{"burned":56,"delivered":480,"levy":578,"shipped":536}}
```

### 4.2 全开臂 1000 tick（人口 859、deaths 147、最大点 11.5%；死亡只发生在不产粮的 `ice_cap`/`tundra`）

```json
{"alive":859,"alive_by_location":{"continental_dry site 1":50,"continental_dry site 2":48,"ice_cap site 1":43,"ice_cap site 2":81,"oceanic site 1":62,"oceanic site 2":62,"tropical_monsoon site 1":63,"tropical_monsoon site 2":63,"tropical_rainforest site 1":99,"tropical_rainforest site 2":90,"tropical_savanna site 1":62,"tropical_savanna site 2":62,"tundra site 1":36,"tundra site 2":38},"archetype":"realistic_earth","beings":1000,"births":6,"deaths":147,"deaths_by_location":{"ice_cap site 1":63,"ice_cap site 2":83,"tundra site 2":1},"forage":true,"grain_by_location":{"continental_dry site 1":599,"continental_dry site 2":599,"oceanic site 1":599,"oceanic site 2":599,"tropical_monsoon site 1":1180,"tropical_monsoon site 2":4706,"tropical_rainforest site 1":600,"tropical_rainforest site 2":2412,"tropical_savanna site 1":599,"tropical_savanna site 2":599,"tundra site 1":599,"tundra site 2":599},"identity":"1000 + 6 - 147 = 859","locations":14,"movement":true,"seed":1,"spawn":"even","state_hash":"df44b12398ae3a23821415f0e8331130b303df4bcadd2cab174ac15df6b5e354","tick":1000,"ticks":1000,"trade":true,"transport":{"burned":6896,"delivered":39014,"levy":54036,"shipped":45910}}
```

### 4.3 护栏臂 `movement off / forage off`（与已提交 `trade_on` 基线逐位相同）

```json
{"alive":759,"births":18,"deaths":259,...,"state_hash":"f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e","tick":1000}
```

### 4.4 新增测试（9 条，全部真跑）

`cargo test -p world-sim --lib -- breeding empty_location single_resident`、`-- socializing crowd`、`-- foraging` 三组过滤器均全绿并入 445。

---

## 5. 变异表（5 条，全部真红；还原后强制 `cargo clean -p world-sim`）

还原纪律：每条变异用 `edit` 反向写回 → `cargo clean -p world-sim`（`Removed 3193 files, 1.7GiB total`）→ 重跑全量。
重跑结果 `targets=17 passed_sum=445 failed_sum=0`，并重跑 `census` 三行 + 四臂，hash 与 §2.3/§2.4 **逐位相同**，证明没有过期 rlib 假红/假绿。

| # | 变异（作弊式改动） | 目标测试 | 原始失败文本 |
| --- | --- | --- | --- |
| M1 | **承载上限写成常数**：`capacity_for` 体改为 `let _ = food_capacity; 4` | `the_capacity_and_cost_constants_are_the_documented_ones`、`the_carrying_capacity_caps_births` | `panicked at crates\world-sim\src\systems\population_system.rs:636:9: assertion \`left == right\` failed  left: 4  right: 162`；`panicked at ...:501:9: assertion \`left == right\` failed: one seat left in the valley  left: 0  right: 1` |
| M2 | **去掉生育前置居民**（删 `if residents < BREEDING_RESIDENTS { continue; }`），即回到缺陷版 | `an_empty_location_grows_no_one_however_much_grain_it_holds`、`a_single_resident_cannot_grow_the_valley`、`the_breeding_floor_blocks_only_the_empty_land` | `panicked at ...:644:9: an empty location must not give birth, chronicle it or spend grain, got ChangeSet { mutations: [AddBeing {...}, AppendEvent {.."being.born"..}, AddBeing {...}, ..., SetGoodStock { ..., consumed_last: Grams(256) }] }`（**空洞里凭空 4 个新生儿、花掉 256 g** —— 正是人口印钞机）；`panicked at ...:659:9: one resident is not a breeding pair, so the valley cannot grow`；`panicked at ...:683:13: 0 residents cannot grow a valley` |
| M3 | **社会迁移忽略承载上限**：`busiest_location_with_room` 去掉 `count >= capacity_for(..)` 判据，且 run() 的 `taken < cap` 入场门去掉 | `a_socializing_being_does_not_join_a_full_location`、`a_crowd_cannot_overfill_a_location_in_one_tick`、`a_socializing_being_prefers_the_busiest_location_that_still_has_room` | `panicked at ...movement_system.rs:516:9: a full location is not a social destination, got ChangeSet { mutations: [SetBeingLocation { id: EntityId(5316911983139663491615228241121378305), location: EntityId(11963051962064242856134263542523101188) }] }`；`panicked at ...:566:9: assertion \`left == right\` failed: exactly the free seats are taken: 6 seats, 2 residents  left: 0  right: 4`；`panicked at ...:629:9: assertion \`left == right\` failed: the full valley is skipped, not queued  left: EntityId(...1188)  right: EntityId(...1190)` |
| M4 | **关死亡通道（作弊式）**：`if hunger >= HUNDRED_PERCENT` 改成 `if hunger > HUNDRED_PERCENT`（hunger 被 clamp 到 10000 ⇒ 永不触发，死亡静默消失，人口数字"变好看"） | `a_starving_being_emits_a_death_event`、`values_clamp_instead_of_wrapping` | `panicked at ...needs_system.rs:290:14: a death must be recorded as an event`；`panicked at ...:270:20: index out of bounds: the len is 2 but the index is 2` |
| M5 | **觅食跨 region 传送**：`richest_in_region` 删掉 `location.region != region` 条件（回到"全图最肥点"） | `a_foraging_being_does_not_cross_into_another_region` | `panicked at ...movement_system.rs:478:9: a forager must not teleport to another region's harvest` |

M1/M3/M4 就是任务点名的两类作弊（"把承载上限写成常数"与"为修人口数字关掉死亡通道"），都被普通单测抓住，不需要端到端才能发现。

---

## 6. 偏差（改了什么语义、什么数字因此变了）

1. **`Socialize` 的目的地从「最挤的点」变成「最挤但仍有座位的点」。** 这是可见行为变化：人群不再向单点雪崩。副作用：
   当所有点都满时，社交者留在原地（不再有目的地）。
2. **`Forage` 不再跨 region、也不再往下坡走。** 语义上更贴合"觅食是本地行为"；副作用：一个 region 内没有更肥的点时，
   觅食者留在原地（即使全图别处有粮）。
3. **生育需要 ≥2 名在世居民。** 这是唯一改变出生数量的规则；它使 `population_system` 的座位上限真正 binding。
4. **受影响的数字**：全开臂（§2.3）与 `on/off` 臂显著变化（人群分布、死亡、出生）。`off/off` 臂**逐位不变**（§2.4 第一行 = 已提交基线）。
   `tests/population/baseline.json` 未改。
5. **新增 9 条测试**（4 条 population + 5 条 movement），并在 4 个既有测试里把 `residents` 参数从 0 改成 `BREEDING_RESIDENTS`、
   给 `tests/chronicle.rs` 的整 tick 生育测试补了第二个居民：它们原来依赖"空点也能生育"的缺陷语义。
6. **`tests/population.rs` 的一处修正**：`the_carrying_capacity_and_the_rate_limit_both_bind` 第三段从 1 个居民改为 2 个，
   因为 1 个居民在新规则下不是育龄对。这是既有测试对新语义的必要适配，不是放宽断言。

---

## 7. 未验证

1. **`movement off / forage on` 与 `movement on / forage off` 两臂的修前 1000 tick 数字没有留档**，所以我**不能声称**这两臂未变
   ——事实上 `on/off`（movement on）必然因 `Socialize` 改动而变化。只有两条已提交基线（都是 `movement off + forage off`）是**实测逐位不变**的。
2. **生存侧不受座位上限约束**：`resource_system` 的每 6 tick 每人 1 g 与 `consumption_system` 的每人 5 g 都不看该点人数，
   所以"2318 人挤在一点"在修后依然**理论上可能**（只要该点持续产粮）；本次只是让**迁移与生育**不再主动把人堆上去。
   `ice_cap` 在 1000 tick 死 146 人，说明贫瘠地仍会饿死 —— 但如果把这些人搬到富点，他们能活。这是有意的（座位是生育上限，不是生存上限）。
3. **没有做超长时段（>2000 tick）的稳定性证明**。2000 tick 外推为 779 人、11.4% 最大点，趋势平缓但没有形式化不动点论证。
4. **没有验证 `--trade off` 与 movement/forage 同开的组合**（只跑了 `trade off + off/off`）。
5. **入场排序按 `EntityId` 升序**（低 id 先得座位）保确定性，但没有测公平性性质。
6. 施工期间观察到一次 `app-api` 编译失败（`error: could not compile \`app-api\` (lib) due to 1 previous error`），
   30 秒后重试即通过 —— 是**另一个单元正在写 `crates/app-api/**`** 的瞬时中间态，不在本单元写作用域内，非本单元引入。
7. 探针只在 `seed 1 / realistic_earth / 1000 beings / Even` 上跑过，未做多 seed 扫描。

---

## 8. 判定

**部分（partial）。**

- 契约 §4.1 的可观察判据达成：全开臂任一 location 存活占比 9.4% / 11.0% / 11.5%（< 50%），人口量级 859–1006（不再是 2318），
  且不再"deaths = 0 单调上涨"（1000 tick deaths = 147）。已提交两条基线**逐位不变**。门禁 1–8 全绿，436 → 445 passed，17 target 不变。
- **覆盖到的路径**：生育（`population_system` 的座位上限 + 居民前置）、社会迁移目的地（`movement_system` 的 `Socialize` 入场配额）。
  两条路径读的是**同一个**由 `Location::food_capacity` 派生的座位数。
- **未覆盖的路径（这就是"部分"的原因）**：
  1. 生存/取粮侧（`resource_system`、`agriculture_system`、`consumption_system`）完全不看该点人数，没有"点内人均食物"约束；
  2. `Move`（饥饿驱动的迁移）仍不考虑目的地容量，一个饿着的人可以走进已满的山谷；
  3. `Forage` 的移动只看本 region 存量，不看容量。
  因此承载上限只覆盖了人口增长的**主动**通道，不是生态系统意义上的硬容量。

---

## 9. 结论

缺陷的根因不是"缺乏一个更大的容量常数"，而是**容量被反复花掉**：座位上限按 `resident` 计，而 `Socialize` 把人往**最挤**的点送、
新生儿下一 tick 就迁走，使空点的 `room` 每 24 tick 都能再生一次（实测 `site 1` 从 72 涨到 2318、deaths 恒 0）。
修法是把同一个由 `Location::food_capacity / 16 g` 派生的座位数**同时**接到"社会迁移目的地"和"生育前置居民数"上，
并让觅食回到本地、只上坡。结果：1000 tick 859 人 / 6 births / 147 deaths / 最大点 11.5%，两条已提交基线逐位不变。

判定保守取 **部分**：这是"人口学"意义的承载上限，不是"生存"意义的；生存侧仍由食物存量与饥饿致死支配（`ice_cap` 仍会饿死）。

收尾：临时探针 `tools/dev/worldctl/src/bin/pop23_probe.rs` 已删除；私有 target `D:\WorldCreation\.tmp\target-pop23`
（10246 个文件、**4258.7 MiB**）已用 `Remove-Item -Recurse -Force` 删除。

被改文件 SHA-256：

| 文件 | SHA-256 |
| --- | --- |
| `crates/world-sim/src/systems/population_system.rs` | `782880213B16E0134CFBA75FDFB5A16AAB6463A53011CF5C30128EB29248C7F0` |
| `crates/world-sim/src/systems/movement_system.rs` | `72AB45D7AEA6B8F3ECA5D73FBC60C0BE0650E0D57753394496427896C63E10EE` |
| `crates/world-sim/src/systems/needs_system.rs` | `595892C529E68A77BFE5722F47A098766B36772F37C71655EF1E309D970C3C12`（仅变异-还原，`if hunger >= ...` 原样） |
| `crates/world-sim/tests/chronicle.rs` | `50A534802AA2DBED923B73BBCEF5BE4181F7A3933595DF603C2E2CA6525FBAF3` |
| `crates/world-sim/tests/population.rs` | `0D24F5E28384184027250FE606D57B5BB0260C8F76D6003054C256F6BAB5B12D` |
| `tests/population/baseline.json` | `F1D55B9EB6009409B451D04D56CDA3AE9B2D6C567AD8935A643566AD26E0D9C8`（**未改**） |

## 10. 主理人复核（2026-11-17 04:07–04:08，独立复跑）

判定采信，关键数字我自己重跑过。

| 复核项 | 命令 | 结果 |
| --- | --- | --- |
| world-sim 全绿 | `cargo test -p world-sim --all-targets` | **445 passed / 0 failed，17 target**（旧 436；lib 283→**292**，与自述一致） |
| 全开 1,000 tick | `cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 1000 --trade on --movement on --forage on` | `alive 859 / births 6 / deaths 147`，`identity "1000 + 6 - 147 = 859"`，最大点 `tropical_rainforest site 1: 99`（**11.5%**，修前 99.96%），`state_hash df44b12398ae3a23821415f0e8331130b303df4bcadd2cab174ac15df6b5e354` — 与交付自述逐位相同 |
| 死亡去向 | 同上输出 `deaths_by_location` | `ice_cap site 1: 63`、`ice_cap site 2: 83`、`tundra site 2: 1` —— 寒冷地仍饿死 146 人，说明**死亡通道没被关**，只是人群不再被塞进冰盖 |
| 人口门禁 | `just test-population` | **exit 0，4 passed，17.1 s**，两条臂都是 `provenance: measured hash is BIT-IDENTICAL to the recorded hash` |

### 10.1 它对判断的修正，我接受

我派这个单元时的因果链是「无承载上限 + 迁移全往最肥点送 ⇒ 挤在 site 1」。它用探针证明：
**结论对，但第二环错**。把人堆到一点的不是「最肥」（`Forage → most_stocked_location`，每 12 tick 才约 100 人），
而是 **`Socialize → busiest_location`（最挤，不是最肥）**：t=1 时 site 1 已有 72 人（最多），所有想社交的人
2–3 tick 内全走进去，site 1 永远最大，形成正反馈锁死。同时它把「无承载上限」的真身指得更准：
座位 `room = food_capacity/16 - residents` **按 resident 计数**，空点 `residents=0` 时 room 恒有，
而新生儿下一 tick 就迁走 ⇒ **同一个空点的座位每 24 tick 被重新花一次**，12 个空点 × ~2.6 × 41 ≈ 1,318 次出生，
与实测 1,318 吻合。这比我的「容量太大」精确得多，也解释了 `deaths=0`（hunger 过 8,000 就被 1–2 tick 内送去吃满，
200 tick 实测 `max_hunger=7830`，永远到不了 10,000）。

**再次沉淀纪律**：我提出的因果链只是假设。子代理把假设拆成可测的三段（座位计数口径 / 迁移目标 / 死亡通道），
这比我说「往最肥点送」有价值——**派活时要允许它推翻我的机制描述，只钉住可观察现象**。

### 10.2 我点出的两条覆盖缺口（已确认，挂待办）

1. **人口门禁盖不到这次的改动**。`just test-population` 的两条臂是 `movement:false / forage:false`，
   而本次改的是 `movement_system` 的 `Forage`/`Socialize` 与 `population_system` 的生育前置。
   所以「基线逐位不变」证明的是**没碰到的路径没变**，不是**改过的路径正确**。改过的路径靠 §5 的五条变异
   与 `crates/world-sim/tests/{population,movement}.rs` 的新增 9 条测试兜。**待办**：给门禁加一条
   `movement:true / forage:true` 的臂并定基线（否则下次谁再动 movement 都没门禁）。
2. **生存侧仍不受座位约束**（它 §7.2 自己写的）：`resource_system` 每人 1 g / 6 tick、`consumption_system`
   每人 5 g 都不看该点人数，所以「持续产粮的点仍可能被无限灌人」。本次只让**迁移与生育**不再主动堆人。

### 10.3 我核过、但没改的一处

它 §7.6 记了「施工期间 app-api 编译失败 30 秒后自愈」。那是我并行派发的 `u-cards2` 在写
`crates/app-api/src/export/cards/**` 的中间态，与它无关，我确认后不追究。

