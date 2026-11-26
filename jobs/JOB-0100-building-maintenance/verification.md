# JOB-0100 验收记录：房子会旧，修要料也要人

## 1. 交付物

| 路径 | 内容 |
| --- | --- |
| crates/world-sim/src/material.rs | REPAIR_THRESHOLD_BP 7,000 / REPAIR_SHARE_BP 3,000 / wear_bp_per_day / scaled_capacity / repair_materials |
| crates/world-sim/src/change.rs | Mutation::RepairStructure（ordinal 41）与六个 helper |
| crates/world-sim/src/applier.rs | 校验臂与落状态臂 |
| crates/world-sim/src/systems/maintenance_system.rs | maintenance_system(45) + 6 条单测 |
| crates/world-sim/src/systems/mod.rs | ALL_META 42、注册、断言 |
| crates/world-sim/src/systems/construction_system.rs | shelter_capacity 按完好度打折 |
| crates/world-sim/src/systems/occupation_system.rs | dwellings_at 按完好度打折 |
| crates/world-sim/tests/registry_validation.rs | 冲突表 600 → 625、registry 长度 42 |
| tests/population/baseline.json | 六组 state_hash 重钉 + job 名 + 说明 |
| tests/population/tests/coverage.rs | CORE 加 45 |
| tools/dev/worldctl/src/census.rs | core 22、absent + 26 |

## 2. 已实测

### 2.1 折旧不是拍脑袋：寿命从工期推出来

wear_bp_per_day(build_ticks) = clamp(10_000 / (build_ticks × 300), 1, 100)。

| 作品 | 工期 | 寿命（天） | 折旧/天 |
| --- | --- | --- | --- |
| 茅屋 | 6 | 1,800（约 5 年） | 5 基点 |
| 瓦房 | 20 | 6,000（约 16 年） | 1 基点 |
| 粮仓 | 12 | 3,600（约 10 年） | 2 基点 |
| 磨坊 | 24 | 7,200（约 20 年） | 1 基点 |
| 板车 | 3 | 900（约 2.5 年） | 11 基点 |

这样自定义作品不必再声明一个寿命字段：工期合理，寿命就合理。

### 2.2 维修成本是造价的三成

repair_materials(work, step_bp) 把一次维修折算成 造价 × step / 10_000 × 30%。修一间茅屋从 6,000 修到 7,995
（step 2,000）要 3 木、1 土、3 草；把整栋从零修回满值要 15 木、6 土、18 草，即造价（50/20/60）的三成。

### 2.3 六条单测（全部通过）

| 测试 | 断言 |
| --- | --- |
| a_house_wears_down_by_its_own_age | 满值茅屋一天后 9,995 |
| a_worn_house_is_repaired_when_the_materials_are_there | 6,000 + 8 人 + 有料 → 7,995，TIMBER 1,000 → 997 |
| repair_waits_for_the_materials | 空账本 → 不修、也不扣任何料 |
| a_house_that_reaches_zero_is_gone | 完好度 3 → RemoveStructure |
| beds_shrink_as_the_house_wears | 容量 4、完好度 5,000 → 2 张床 |
| nobody_repairs_a_building_in_a_town_with_nobody_in_it | 没人 → 只折旧不修 |

cargo test -p world-sim --lib systems::maintenance_system → 6 passed。

### 2.4 全 crate 与冲突表

- cargo test -p world-sim → lib 710 passed / 0 failed，全部集成段 ok（registry_validation 10、session_persistence 16 等）。
- 冲突表：the_shipped_registry_pins_its_exact_conflict_set 现在钉 625 条（JOB-0099 时 600）。新增的 25 条来自
  MaintenanceSystem(45) 在 ResolveDomains 阶段写 Material 与 Economy：与 38（LandSystem）在 Material 上、
  与 39（ConstructionSystem）在 Material 与 Economy 上、以及一批 Economy 读写对。表是用临时 dumper
  从 parallel_conflicts() 重新生成后整段替换的，没有手改。
- the_shipped_registry_has_no_parallel_safe_system 的 registry.len() 断言 41 → 42。

### 2.5 金样与六组对照

- cargo run -p kernel-vectors -- --check → OK (3642 bytes, 46 vectors)，零变化（Mutation 枚举不在向量里）。
- cargo run -p world-golden -- --check → 234 向量，零变化（状态布局与内容包都没动）。
- REALISTIC_EARTH_SEED_ONE_STATE_HASH 不变：物化只建初始状态，折旧要跑 tick 才发生；cargo test -p app-api --lib materialise 11 passed。
- 六组对照 state_hash 全换，alive/births/deaths 与逐地点死亡、粮仓、运输四项逐位不变：

| 组 | alive/births/deaths | 新 state_hash |
| --- | --- | --- |
| trade_off | 691 / 20 / 329 | 374cf0d29d7d26ff49c5c74522d0f6fdb6c0df613720f3c202e49ec69345c453 |
| trade_on | 933 / 65 / 132 | 4185cac12cdd18c135ddd9fe98d07d461f1d913711706c616db2c1cf38fc4e46 |
| movement_on | 937 / 65 / 128 | 9cbbb41a6ef67a9309c3a6f81dca1be907ef4e6d2507a9a47587e4283f3ff140 |
| world_live | 984 / 12 / 28 | 6cc6f6ee090dbeb6f5602de716765da14d863ec21d38d7a58a7d9b9e50cdc268 |
| forage_only | 980 / 36 / 56 | e3088904e758134b296a2ed8251c2b366ac6ad46050336c3f042c8709443fe21 |
| nature_live | 867 / 75 / 208 | e05f0eedc7ecc612c14ab296f7929ddbb8e67ed4859a734249ddaeae5ffbfab1 |

为什么只有哈希换了：1000 tick 只有 83 天，茅屋折旧 415 基点，完好度仍 9,585，scaled_capacity(4, 9585) = 3，
但茅屋是后期才盖起来的、活人本来就少于床位，所以没有一个人的去留因此改变。基线里的 bands 一条未改。

### 2.6 门禁

| 命令 | 结果 |
| --- | --- |
| just verify | exit 0：189 段 / 3,492 passed / 0 failed / 9 ignored；check-generated OK；kernel-vectors 46；world-golden 234；contracts 27；studio 79 文件 / 1,166；python 689 in 17.76s；ui-class 865/743 |
| just test-population | exit 0：86.6 s wall；baseline 8（六组 provenance 全 BIT-IDENTICAL）、budget 3、coverage 4、money 1、stages 2、migration 2、movement 1 |
| just test-replay | exit 0：session_persistence 16 + worldctl golden 4 |
| just test-e2e-rebuild | exit 0：E2E SMOKE: PASS ready_in=0.68s startup_correlation=studio-1a201561917-0 freshness=ok |
| cargo test -p worldctl --lib | 34 passed |
| cd tests/population; cargo test --test coverage | 4 passed |

## 3. 推断

- 把维修工从「在场活人」细分为「泥瓦匠」这一步只在有职业表的地点生效（repair_crew 先看有没有角色记录）；
  没有职业系统的裁剪世界仍然人人可修，这是 D5「旧路径留作退化分支」的又一次应用。
- 折旧不写事件（DamageStructure 不是事件），所以编年史记不到「房子旧了」，也记不到「房子修好了」
  （RepairStructure 还没有对应的事件 kind）。器物履历要等 JOB-0107。

## 4. 未验证

- 没有跑过长时段（10 万 tick）的崩坏率统计：不知道房子会不会整批同时塌、也不知道维修能不能跟上折旧。
- 没有验证过「房子掉到零之后，地点会不会因为没床位而重新盖房」：construction_system 的 first_empty_urban
  只看地块有没有被占，塌掉的房子清出后地块会重新空出来，但没有专门测试。

## 5. 偏差

1. 没有给 WORKS 加 decay 字段。原计划想显式声明寿命，实现时改成从 build_ticks 推。
   理由：改内容包文档要连带 manifest 的 content_hash、world-golden 的 234 个向量一起动，而工期本身就是
   「这栋房子有多结实」的代理变量。代价是寿命不能独立调。
2. 维修料从市场账本扣，不从 Structure.stores 扣。仓里从来没有货（入库系统排在 JOB-0104），
   从仓里扣等于永远修不了。从市场扣的副作用是放大了 OPEN-26 的印钞（见 docs/11 §14.4）。
3. 没有独立的「维护」职业，沿用 Trade::BUILDER。
4. 容量打折只落在床位（shelter_capacity 与 dwellings_at）；粮仓的 2,000 与工坊的 0 都还没有任何系统在读，
   等 JOB-0104 的仓储系统再接。

## 6. 剩余风险

1. 折旧率与维修成本都是估算，没有史料支撑；把它们当真会让「一栋房子几年就没」变成世界设定而不是物理规律。
2. 维修从市场扣料 → 市场按成交额抽税 → 多铸钱，长时段会把 OPEN-26 的偏差放大。闭环 job 要处理。
3. 冲突表 625 条只钉了数量与内容，没有钉「哪些对其实可以并行」；parallel_safe 仍然全是 false。

## 7. 交付物与复核

复核命令见 contract.md §6。工作区应为干净状态。

## 8. 绑定

42fc5d4（19 个文件，+1,075 / −27（19 files changed, 1075 insertions(+), 27 deletions(-)））
