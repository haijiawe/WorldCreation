# JOB-0120 世界规则再搬八项 — 验收记录

## 1. 交付身份

- 工单号：JOB-0120（世界规则再搬八项）
- 实现提交：**ebd7458398ec8ef809f0e73b96f2c673c4b1f54f**（「JOB-0120：世界怎么运转，也从内容包里来」）
- 回滚点：`a25437c8b67aedb656f903b60aa4255bb547d032`（JOB-0118 与 JOB-0119 的绑定提交）
- 前置：JOB-0114 把十五条规则搬进 `WorldState.rules`；JOB-0116 把载具在途状态放进 `Vehicle`；本单把剩下八类搬完，并把 `SchemaVersion` 从 19 升到 20。

## 2. 交付物

| 交付物 | 位置 |
| --- | --- |
| `WorldRules` 30 个新字段与两个嵌套结构体（`OccupationRules`、`HandsRule`） | `crates/world-sim/src/rules.rs` |
| 育龄按年存、天数现算 | `crates/world-sim/src/aging.rs` |
| 工资权重与手艺增长改读规则 | `crates/world-sim/src/labour.rs` |
| 畜群承载与开群参数改读规则 | `crates/world-sim/src/material.rs` |
| 迁徙门槛与规模改读规则 | `crates/world-sim/src/nature/race.rs` |
| 贪污概率与额度改读规则 | `crates/world-sim/src/politics/bureaucracy.rs` |
| 八个系统改读 `state.rules` | `systems/{occupation,trade,consumption,relief,bureaucracy,population,aging,nature_life,husbandry}_system.rs` |
| 内容包 `rules` 段新增可选字段与校验 | `crates/world-content/src/model.rs`、`pack.rs` |
| 物化时把规则读进世界 | `crates/app-api/src/materialise.rs` |
| 刷新后的物化哈希 | `crates/app-api/src/materialise.rs`（`REALISTIC_EARTH_SEED_ONE_STATE_HASH`） |
| `SchemaVersion` 20 与快照支持表 | `crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs` |
| 重钉的 kernel-vectors | `tests/kernel-vectors/golden/kernel-vectors.txt` |
| 重钉的六组 `state_hash` | `tests/population/baseline.json` |

## 3. 八类规则的字段与默认值

| 类别 | 新字段 | 默认值（旧常量） |
| --- | --- | --- |
| 生育 | `breeding_residents` | `BREEDING_RESIDENTS = 2` |
| 育龄 | `fertile_from_years` / `fertile_to_years` | `16` / `50`（岁） |
| 职业权重 | `occupation`（五个基数 + 五个 `HandsRule`） | 3/2/2/2/2；磨坊 500/5、面包 500/4、织工 300/3、铁匠 300/3、木匠 500/3 |
| 工资 | `wage_base_weight` / `skill_gain_per_day_bp` | `1_000` / `200` |
| 贸易 | `trade_loss_per_hop_bp` / `trade_levy_per_hop_bp` / `trade_max_extra_hops` | `400` / `200` / `3` |
| 迁徙 | `migration_pressure_bp` / `migration_min_gain` / `migration_return_cooldown_days` / `migration_min_beings` / `migration_max_beings` | `4_000` / `2` / `4` / `10` / `100` |
| 贪污 | `corruption_probability_bp` / `corruption_caught_bp` / `corruption_min_amount` / `corruption_max_amount` / `max_corruption_per_tick` | `3_000` / `1_000` / `10` / `50` / `2` |
| 赈济 | `relief_hunger_bp` / `relief_purse_floor` / `relief_grant` / `relief_budget_bp` | `6_000` / `30` / `20` / `2_000` |
| 畜群 | `herd_capacity_divisor` / `herd_start_head` / `herd_found_feed_grams` / `herd_start_condition_bp` | `500` / `3` / `25` / `8_000` |

`WorldRules::default()` 的每个新字段都**直接引用**被它取代的旧常量，没有重写字面量；`rules.rs` 的 `defaults_are_bit_for_bit_the_old_constants` 与 `defaults_match_the_documented_numbers` 两条测试守着这件事。

## 4. 两条设计决定

**育龄存年不存天。** JOB-0114 让 `days_per_year` 可配；如果育龄存成天数，换一年几天之后育龄窗口会跟着错位（十六岁变成十六年零若干天）。所以规则里存 16 与 50 两个**年**，`is_fertile` 里用 `rules.fertile_from_years × rules.days_per_year` 现算天数。单测 `the_fertile_window_follows_days_per_year_not_a_frozen_day_count` 用 `days_per_year = 100` 钉住这一点。

**最多几跳不是独立旋钮。** 一条路线最多 `1 + trade_max_extra_hops` 跳（同区域算一跳，跨区域按网格距离再加）。如果把 `MAX_HOPS = 4` 也做成字段，两个数就可能互相矛盾，所以只留 `trade_max_extra_hops`，旧常量保留给文档与测试。

## 5. 单测

每个规则族都有至少一条「改了规则，行为跟着变」的测试，共新增 11 条：

| 族 | 测试 | 断言要点 |
| --- | --- | --- |
| 生育 | `the_breeding_pair_rule_decides_whether_a_place_grows` | 一个居民默认不生；`breeding_residents = 1` 就生 |
| 育龄 | `moving_the_fertile_window_moves_who_can_bear_children`、`the_fertile_window_follows_days_per_year_not_a_frozen_day_count` | 窗口挪到 35/25 岁；`days_per_year = 100` 时十六岁是第 1600 天 |
| 职业 | `occupation_weights_and_hands_follow_the_rules` | 牧场权重 2 → 3 后多一个牧民；磨坊 `(most, lot)` 改了名额跟着变 |
| 工资 | `the_labour_rules_decide_whether_skill_and_wages_move` | 手艺增长调 0 就不涨；底薪调 0 只剩技能那一份 |
| 贸易 | `the_trade_rules_decide_the_cut_taken_in_transit_and_at_the_gate` | 损耗调 0 → 119 克（「每跳至少损一克」的既有不变式仍在）；抽成调 0 → `Money::ZERO` |
| 迁徙 | `migration_rules_decide_who_leaves_how_far_and_how_many` | 压力门槛 3,000 / 10,000 翻转判定；规模上下限 50/60 生效 |
| 贪污 | `the_corruption_rules_decide_who_steals_and_how_much` | 概率 0 → 一桩没有；概率满且 `min = max = 42` → 三桩各 42；`max_corruption_per_tick` 1/0 生效 |
| 赈济 | `the_relief_rules_decide_who_is_paid_and_how_much` | 预算份额调 0 不发钱；额度 40、门槛 9,500/200 生效 |
| 畜群 | `a_smaller_divisor_lets_the_same_pasture_hold_more_heads` | 两千份额：分母 500 → 4 头、250 → 8 头、2000 → 1 头 |

内容包一侧新增两条：`the_second_batch_of_rules_is_refused_when_it_is_obviously_wrong`（七种写错在装载期被拒且报错点名）与 `the_second_batch_of_rules_reaches_the_world_rules`（包里写了什么，`material_rules().rules` 就读出什么）。

## 6. 金样与计数点

| 项目 | 变化 |
| --- | --- |
| `SchemaVersion` | 19 → **20**；`SUPPORTED_SCHEMA_VERSIONS = &[20]`；「不支持版本」用例样本 20 → 21 |
| 物化哈希 `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | `d8688a06…` → **`cceefa0cf867faf5b56aac3346a46c95ed8ceb28afa50cc8dc5803966550b7be`** |
| kernel-vectors | 仍 50 向量 / 4,086 B；两条信封 `schema_version` 19 → 20，command blake3 → `353378c625ccdaea2c65b608abc4b49b5db1b44727705fca443c05f7078514b5`，proposal blake3 → `451c354f838a049bf5ce57cf7e7780385cdb2e783264dff4a9345aac5d6d2b6f` |
| world-golden | 234 向量 / 33 世界**零 diff**（内置内容包一个字节没动） |
| 冲突集 | 仍 **887**（没有系统新增镜头） |
| 系统数 | 仍 **47** |
| 六组 `state_hash` | 六条全换：trade_off `c6b1e166`→`6a4f1b18`、trade_on `ccef0f4b`→`599379c8`、movement_on `8a8ae731`→`117f18e6`、world_live `522343c3`→`10f2b2c4`、forage_only `562391ab`→`11ba16ff`、nature_live `aba7a793`→`524596ff` |
| 六组读数 | 存活/出生/死亡/地点/分地点死亡与粮食/运量四项**逐位不变**（trade_off 691/20/329、trade_on 929/65/136、movement_on 932/65/133、world_live 980/12/32、forage_only 976/36/60、nature_live 913/65/152） |

哈希为什么换而读数为什么不换：`rules` 是 `WorldState` 的线格式字段，多出三十个整数与两张嵌套表，字节必然变；而默认值逐位等于旧常量，所以判定阈值一位没动。`baseline.json` 的 `reason` 里逐条写了这件事。

## 7. 四条门禁

`| 门禁 | 命令 | 结果 |
| --- | --- | --- |
| 全仓 | `just verify` | **exit 0**：189 段 / **3,670 passed** / 0 failed / 9 ignored；contracts **29 passed**；studio **83 文件 / 1,257 条**；python **689 passed in 24.15s**；ui-class **919 css classes / 798 jsx tokens**（0 orphans / 0 dead blocks）；kernel-vectors **4,086 B / 50 向量**；world-golden **234 向量 / 33 世界**零 diff |
| 人口 | `just test-population` | **exit 0**：9 段 / **21 passed** |
| 重放 | `just test-replay` | **exit 0**：2 段 / **20 passed**（16 + 4） |
| 端到端 | `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS` |

与 JOB-0119 相比 `just verify` 的 passed 从 3,657 涨到 **3,670**，+13 全部是这一单新增的测试：`rules.rs` 与八个系统侧 11 条「改了规则行为就变」，world-content 侧 2 条（写错的数被拒 / 写了什么就读出什么）。冲突集与系统数都没有变——这一单只让系统改读 `state.rules`，没有新增镜头。`

## 8. 推断

1. 「规则真的生效」这件事只在单测里逐族验过；六组对照里没有一组改过规则，所以**六组读数不变不能证明规则生效**，只能证明默认值没变。
2. 换一套规则的世界没有被长时间跑过（例如把育龄窗口改成 20–25 岁、把迁徙门槛调到 10,000），所以极端规则下的稳定性是推断。
3. 内容包的规则段没有在真实 GUI 里编辑过（0106/0113 的编辑器改的是内容包文档，规则段理论上可改，但没试过）。

## 9. 未验证

1. 没有做规则迁移器：`SchemaVersion` 19 的旧快照读不进 20（快照层整档拒绝），这是既有约定，不是本单新增的缺口。
2. 没有验证「同一世界里中途改规则」——规则在 `WorldState` 里，理论上可以由变异改，但没有变异入口，也没有热改通道。
3. 没有测过 `occupation` 那五个 `HandsRule` 同时改到极端的组合（例如名额全给磨坊）。
4. 贸易损耗的「每跳至少损一克」不变式使 `bp = 0` 不等于零损耗，这条已在单测里如实记下，但没改。

## 10. 偏差

1. `MAX_HOPS = 4` 没有做成独立字段，只留 `trade_max_extra_hops`。
2. `Corruption::from_event` 的 `10..=50` 载荷校验仍读旧常量（那里没有 `state`，且事件线格式属历史），已加中文注释说明。
3. `herd_capacity_divisor` 运行期配 0 按 1 处理（不清零、不除零），校验层拒绝 0。
4. 内置内容包仍然不写这些字段：写进去要连带重算 `assets/content/manifest.json` 与 `crates/app-api/src/content/verify.rs` 里硬钉的 `content_hash`、字节数与文件数。

## 11. 剩余风险

1. 纯函数改签名（`wage_weight`、`herd_capacity_heads`、迁徙四函数、贸易四函数）牵到的调用点很多，靠编译器兜住；将来新增调用点若不传规则，会立即编译失败（这是好事，但要有人记得规则是必传参数）。
2. 规则字段多而平（30 个），将来若要「规则集」概念（多套规则并存、按世界切换）需要再包一层，届时又是一次 schema 变更。
3. 校验只挡明显写错的数，挡不住「合法但荒谬」（例如 `breeding_residents = 1` 且 `fertile_from_years = 1`，人口会爆炸）。

## 12. 复核入口

- `cargo test -p world-sim --all-targets`
- `cargo test -p world-content`（24 passed，含两条新规则测试）
- `cargo test -p app-api`（物化哈希）
- `cargo test -p world-sim --test registry_validation`（冲突集 887）
- `cargo run -q -p kernel-vectors -- --check` 与 `cargo run -q -p world-golden -- --check`
- `cargo test --manifest-path tests/population/Cargo.toml --test baseline`

## 13. 绑定

- 实现提交：`ebd7458398ec8ef809f0e73b96f2c673c4b1f54f`（「JOB-0120：世界怎么运转，也从内容包里来」）
- 绑定提交：紧接着的下一笔提交（「JOB-0120：把验收记录绑定到 ebd7458」），只修改本文件
- 回滚点：`a25437c8b67aedb656f903b60aa4255bb547d032`（JOB-0118 与 JOB-0119 的绑定提交）

回滚这一单要一起退掉的是：`crates/world-sim/src/rules.rs` 的三十个新字段与八个系统改读 `state.rules`、`crates/world-content` 的两段校验、`SchemaVersion` 20、物化哈希、`kernel-vectors` 两条 blake3、`tests/population/baseline.json` 的六条 `state_hash`。
