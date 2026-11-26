# JOB-0110 验收记录：仓储搬运与仓粮可食

## 1. 交付身份

- 工单：JOB-0110（仓储搬运与仓粮可食）
- 回滚点：`a03251c`（JOB-0107 的绑定提交）
- 实现提交：见第 8 节

## 2. 已实测

### 2.1 交付物

| 文件 | 改动 |
| --- | --- |
| `crates/world-sim/src/material.rs` | 新增 `pub fn store_capacity_in(catalog, work) -> i64`：只有 `code == "granary"` 的容量按克解释，其余作品 0 |
| `crates/world-sim/src/applier.rs` | `SetStructureStores` 的容量校验改调 `store_capacity_in`，不再内联判断作品代码 |
| `crates/world-sim/src/systems/logistics_system.rs` | 卸货先入仓；`storable_in_granary`、`stash_at_destination`；仓写入计划；6 条新单测 |
| `crates/world-sim/src/systems/consumption_system.rs` | 仓粮兜底；`granary_take`；取仓计划；3 条新单测；META 读写镜头补 `Material` |
| `crates/world-sim/tests/registry_validation.rs` | 冲突集 726 → 733 |
| `jobs/JOB-0110-storage-hauling/contract.md` | 本单契约 |

### 2.2 关键判据与常量

| 项 | 值 | 理由 |
| --- | --- | --- |
| 能存的仓 | `code == "granary"`，容量 2,000 克 | 只有粮仓按克算容量；workshop、mill 容量 0，不许存货 |
| 能进仓的货 | `nutrition_bp > 0` 且 `perish_ticks == 0` | 腐坏只在市场账本记账，进仓就再也不掉；不吃的货白占仓容 |
| 已落成判据 | `Structure::is_built()`（`progress_bp >= 10_000`） | 工地不能存也不能取 |
| 仓粮价格 | 市场账本报价；没有账本时退到 `GoodDef::base` | 不允许零元仓粮 |
| 遍历顺序 | `BTreeMap` 的 id 升序 | 结果只由状态决定 |

### 2.3 单测

`cargo test -p world-sim --lib logistics` — **12 passed**（新增 6 条）

| 测试 | 断言 |
| --- | --- |
| `a_cart_puts_grain_into_the_granary` | 板车拉 200 克粮，仓里有 200 克、市场账本没有谷物 |
| `grain_beyond_the_granary_goes_to_the_market` | 超过仓容的部分进市场账本 |
| `without_a_granary_the_market_gets_everything` | 没有仓时行为与 0104 一致 |
| `a_building_site_stores_nothing` | 工地不存货 |
| `perishable_goods_never_enter_the_granary` | 会腐坏的货不进仓 |
| `two_carts_in_one_tick_write_the_granary_once` | 同一 tick 两辆车卸到同一座仓只写一笔 |

`cargo test -p world-sim --lib consumption` — **14 passed**（新增 3 条）

| 测试 | 断言 |
| --- | --- |
| `a_hungry_town_eats_the_grain_out_of_the_granary` | 市场空、仓里有粮时饿度归零；市场账本不写谷物；仓只写一笔且真的少了 |
| `a_granary_is_written_once_even_when_two_people_eat_from_it` | 两人同日从同一座仓取粮，仍然只写一笔 |
| `a_building_site_holds_nothing_to_eat` | 工地里的粮不能吃，不产生任何写入 |

`cargo test -p world-sim --all-targets` — **exit 0**（含 `applier_validation` 7 passed、`registry_validation` 10 passed）。

### 2.4 金样与基线

| 金样 | 结果 |
| --- | --- |
| 冲突集 | 726 → **733**（+7：消费系统多声明了 `Material` 的读写，与既有写/读者在 `ResolveDomains` 里成对） |
| `kernel-vectors --check` | **OK 4,086 B / 50 向量零 diff**（没升 schema、没加 kind） |
| `world-golden --check` | **234 向量 / 33 世界零 diff** |
| 物化哈希 | 不变（`a41e05b6…`；物化只造初始状态，不经物流与进食） |
| 系统数与 schema | 不变（46 个系统、schema 17） |
| 六组对照 `baseline.json` | **8 passed / 37.94 s，六组数字逐位不变**（六组里既不造车也没有粮仓，两条新路径都不触发） |

### 2.5 四条门禁

四条门禁都是在 **0109 与 0110 同时在同一个工作树里** 的状态下跑的（两单合并验证，未分树），结果如下：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,605 passed** / 0 failed / 9 ignored；contracts 27；studio 83 文件 / 1,224 条；python 689 in 26.97s；ui-class 904 css / 783 jsx；kernel-vectors 4,086 B / 50 向量（零 diff）；world-golden 234 向量（零 diff） |
| `just test-population` | **exit 0**：9 段 / **21 passed**（baseline 段 42.75 s；六组数字逐位不变） |
| `just test-replay` | **exit 0**：2 段 / **20 passed**（16 + 4） |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.66s`，`list_worlds` 往返一次，干净退出 |

注：六组对照里既没有车也没有粮仓，所以入仓与仓粮可食两条新路径在基线上**一次都不触发**，这就是数字逐位不变的原因（不是碰巧，是这六组世界不满足触发条件）。

## 3. 推断（未直接测量）

- 推断一：仓粮兜底把「锁进保险柜」的粮重新接回食物链，因此仓库不会让一个地点在粮荒时更早死。**未测**：造一个「市场空、仓有粮、人口长期饥饿」的长程世界，看死亡率是否与无仓时一致。
- 推断二：仓粮按市场报价付钱，钱仍然在人与人、人与国库之间转，货币总量守恒不变。**未测**：仓粮交易的守恒在 600 tick 以上是否仍然精确成立。
- 推断三：`Material` 镜头的读写声明不会引入新的并行调度风险（消费系统本来就 `parallel_safe = false`）。

## 4. 未验证

- 没跑长程世界：全部证据来自单测与 1,000 tick 的六组对照，而六组里没有车也没有仓。
- 没测「车往仓里送货 → 仓里粮被吃 → 车再来补」的完整闭环，只测了两端各自成立。
- 没测多地点同 tick 写同一座仓以外的冲突面（例如同一 tick 车入仓、人取仓、仓被拆）。
- 没测自定义内容包里新定义的「能吃不腐坏」的货在仓里的表现。
- 没测仓容为 0 与货重为 0 的边界组合。

## 5. 偏差

1. **仓只对粮仓开放**：stable（20）、cart（200）、boat（600）、aeroplane（300）的容量字段仍存在，但判据一律视为 0。做材料棚/货栈要另立作品种类。
2. **仓没有主人分账**：仓粮出售的货款进本地在职者与国库，与市场售粮同路，而不是进仓的主人（`Structure::owner`）。
3. **仓里的货不计 `consumed_last`**：仓粮被吃只在仓的存货上体现，市场账本完全不知道这件事。
4. **没有人往仓里补货**：除了路过的车，没有任何系统主动把市场余粮搬进仓。
5. **没有仓储维护成本**：仓不磨损、不吃维护料。

## 6. 剩余风险

- 仓可能变成只进不出的死库存（要靠车路过 + 本地有人饿才动）。
- 仓粮定价用市场报价，与仓主的真实意愿无关；将来做仓主分账时要改这条路径。
- 入仓判据读货属性，自定义包里的「药剂」类货只要填了营养就会进粮仓。
- 一座仓一 tick 只写一笔的保证依赖「两个系统各自一次 apply」；若将来把多个系统的变更合并成一次 apply，这条会立刻变成 `DuplicateWrite`。

## 7. 复核入口

- `crates/world-sim/src/material.rs` 的 `store_capacity_in`。
- `crates/world-sim/src/systems/logistics_system.rs` 的 `storable_in_granary`、`stash_at_destination` 与「六、落库仓」。
- `crates/world-sim/src/systems/consumption_system.rs` 的 `granary_take` 与取仓计划。
- `crates/world-sim/tests/registry_validation.rs` 的冲突集。

## 8. 绑定

| 项 | 值 |
| --- | --- |
| 实现提交 | `6dffe12065bb52106264f287703dc6c05b253444`（JOB-0110：仓里的粮终于能吃到了） |
| 绑定提交 | 本文件所在提交 |
| 回滚点 | `a03251c`（JOB-0107 的绑定提交） |

一句话结论：**车到站先入仓、仓粮能吃**这两件事已经接上，容量判据只留一处；仿真行为之外的四个金样一位未动，冲突表按声明变化如实重钉 726 → 733。

说明：本单与 JOB-0109 在同一工作树里合跑四条门禁（见 §2.5），因此门禁数字是两单共同的结果；单看本单的落点，是 `crates/world-sim` 两个系统加一个共用函数、冲突表 +7、其余金样零变化。