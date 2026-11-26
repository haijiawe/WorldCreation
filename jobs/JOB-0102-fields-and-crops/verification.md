# JOB-0102 验收记录：田里种上了东西

## 1. 交付物

| 路径 | 内容 |
| --- | --- |
| crates/world-domain/src/id.rs | `EntityKind::Field = 13`；四条冻结测试随之改（种数、未知码、分配器 JSON 长度、binary 码） |
| crates/world-sim/src/material.rs | `CropSpec`/`CROPS`（七种，与 `crops.json` 逐字段一致）、`Field`、`field_id_after`、`growth_per_day`、`harvest_grams`、`RAIN_WATER_BP`(6,000)、`IRRIGATED_WATER_BP`(9,000)；6 条单测 |
| crates/world-sim/src/systems/farming_system.rs（新建） | `farming_system`(47)、`RUN_EVERY_TICKS` = 24、`DESERT_RAIN_BP`(3,000)、`DESERT_CLIMATES`(3/4)；8 条单测 |
| crates/world-sim/src/state.rs | `Catalog.crops: Vec<CropDef>`、`CropDef`（带 `grows_in`）、`Material.fields: BTreeMap<EntityId, Field>`、`fields_at` |
| crates/world-sim/src/change.rs | `Mutation::FoundField`(43)、`Mutation::SetFieldGrowth`(44) 与六处 helper（名字、聚合、实体 id、字段、ordinal、Display） |
| crates/world-sim/src/applier.rs | 两条臂：开田校验 id 连续性 / 地点 / 地块存在 / 必须 `ARABLE` / 一块地只有一块田 / 作物在目录里；`require_field`；`Planned` 计数器结构体（替代五个 `&mut u64` 形参） |
| crates/world-sim/src/systems/mod.rs | `ALL_META` 43 → 44、注册、`registry.len()` 断言 |
| crates/world-domain/src/version.rs | `CURRENT` 14 → 15 |
| crates/world-store/src/snapshot.rs | `SUPPORTED_SCHEMA_VERSIONS = &[15]`，不支持版本测试改 16 |
| crates/world-sim/tests/registry_validation.rs | 冲突表 628 → 655、`registry.len()` 43 → 44 |
| crates/app-api/src/materialise.rs | `catalog_from_pack` 抄作物、`REALISTIC_EARTH_SEED_ONE_STATE_HASH` 重钉 |
| tests/kernel-vectors/golden/kernel-vectors.txt | 46 → 47 向量（新增 `domain.entity.kind_13`，schema 14 → 15 四行） |
| tests/kernel-vectors/src/lib.rs | `EXPECTED_VECTOR_COUNT` 46 → 47 |
| tests/population/baseline.json | 六组读数重钉 + JOB-0102 说明段 |
| tests/population/tests/coverage.rs | `CORE` 加 47 |
| tools/dev/worldctl/src/census.rs | core 23 → 24、`ABSENT_SYSTEM_IDS.len() + 27` → `+ 28`、错误信息补 47 |
| docs/03、05、06、11、12、README.md | 计划表、系统表、能力矩阵、开放工作、阶段表、叙事 |
| jobs/JOB-0102-fields-and-crops/contract.md | 契约八节 |

## 2. 已实测

### 2.1 七种作物是内容，不是代码

`CROPS` 是编译期默认值，系统一律读 `state.material.catalog.crops`。物化时 `catalog_from_pack` 从内容包 `crops.json` 抄进世界，所以用户包能整套换掉。七个内置值（与 `assets/content/templates/crops.json` 逐字段一致）：

| id | 代码 | 中文 | 生长期 tick | 收成 | 单产（克/单位面积） | 种子 | 需水（千分） |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | wheat | 小麦 | 180 | GRAIN | 120 | 10 克粮 | 6,000 |
| 1 | rice | 水稻 | 150 | GRAIN | 140 | 12 克粮 | 9,000 |
| 2 | maize | 玉米 | 160 | GRAIN | 130 | 10 克粮 | 7,000 |
| 3 | potato | 土豆 | 170 | GRAIN | 150 | 12 克粮 | 6,500 |
| 4 | vegetable | 蔬菜 | 60 | 20（蔬菜） | 90 | 6 克粮 | 8,000 |
| 5 | cotton | 棉花 | 200 | 12（布） | 40 | 8 克粮 | 9,500 |
| 6 | flax | 亚麻 | 190 | 12（布） | 35 | 8 克粮 | 7,000 |

能长的气候用 `rules/biosphere.json` 的 `climate_codes` 下标（0 热带雨林 … 14 高原）。所以温带草原（5）长小麦，热带雨林（0）只长水稻——`an_arable_parcel_gets_a_crop_that_grows_in_that_climate` 断言这块地拿到 id 1。

### 2.2 生长期与产量都是算出来的

`growth_per_day(grow_ticks) = 24 × 10_000 / grow_ticks`，向下取整、钳在 1..=10_000：小麦 180 tick → 每天 1,333 基点，八天走满；60 tick 的蔬菜 → 每天 4,000。`grow_ticks = 0` 给 10,000（当季熟），不会把田卡死。

`harvest_grams = 单产 × 面积/100 × 季节 × 供水/需水`：一块两千份额（`area_bp = 2_000`）的满额小麦地，季节与供水都满分 → `120 × 2000/100 = 2,400` 克。供水只到需求一半 → 1,200 克；季节 5,000 → 1,200 克；供水超需求不会多收。三条都钉在 `material.rs` 的单测里。

面积抄自地块（乡野地 2,000、宅地 500），季节与野生采集共用同一个 `economy::season_factor_bp`。

### 2.3 一块田的一生

`farming_system` 一天跑一次，两段：

1. **开田**：某块 `ARABLE` 地块还荒着、目录里有作物长在这个地点的气候里、本地粮食账本里的种子够 → 发 `FoundField`，并从账本扣种子（小麦 10 克、水稻与土豆 12 克）。一块地只开一块田（applier 判 `DuplicateWrite`）。
2. **长田 / 收田**：每块田按自己作物的 `growth_per_day` 涨；没满就 `SetFieldGrowth`。满了但本地点没有 `Trade::FARMER` 上工的人 → 把进度钉在 10,000 等着，什么都不收。有农夫 → 收成进同一本粮食账本，进度归零，`harvests` 不加（收割不改 `crop`）。

「有农夫」是查 `society.beings` 里同地点活着且 `society.roles[id].trade == Trade::FARMER` 的人，不是查有没有耕地——地是地，人是人。

供水三档：沙漠气候（3 热带沙漠、4 寒带沙漠）只有三成雨水 3,000；本地有 `WATER` 地块按灌溉 9,000；其余按雨水 6,000。

### 2.4 一个地点的粮食账本一个 tick 只写一次

开田扣的种子与收割进的粮先在内存里合成一本账（`BTreeMap<(EntityId, GoodId), GoodLedger>`，键是地点与货），最后每个键落一条 `SetGoodStock`。若两条直接写同一个 `(location, good)`，applier 会判 `DuplicateWrite` 并拒绝整个变更集——所以这不是风格问题，是正确性要求。落库前再跟世界状态里的那本账比一次，一样就不发（空转不产生变异）。

### 2.5 确定性

`choose_crop` 按目录 id 升序取第一种「这里能长且种子够」的作物，所以结果只取决于状态，不取决于 BTreeMap 的遍历顺序或哈希种子。

### 2.6 十四条单测（全部通过）

`crates/world-sim/src/material.rs`（6 条）：

| 测试 | 断言 |
| --- | --- |
| a_crop_takes_its_own_growing_time_to_ripen | 180 → 1,333；24 → 10,000；60 → 4,000；0 与 1 → 10,000 |
| a_flush_field_yields_twenty_times_its_unit_harvest | 2,000 份额 × 120 克单产 = 2,400 克 |
| a_dry_field_yields_in_proportion_to_the_water_it_got | 供水一半 → 1,200 克；超需不多收 |
| a_bad_season_shrinks_the_harvest | 季节 5,000 → 1,200 克 |
| the_builtin_crops_are_the_content_pack_ones | 七种、首条 wheat、末条 flax、生长期都 ≥ 60 |
| a_field_is_ripe_only_at_a_hundred_percent | 9,999 不熟、10,000 熟 |

`crates/world-sim/src/systems/farming_system.rs`（8 条）：

| 测试 | 断言 |
| --- | --- |
| an_arable_parcel_gets_a_crop_that_grows_in_that_climate | 热带雨林的地拿到水稻（id 1） |
| a_parcel_that_already_has_a_field_is_not_sown_again | 已有田的地不再开 |
| a_field_grows_one_day_of_growth_per_run | 小麦田一跑长 1,333 基点 |
| a_ripe_field_waits_for_a_farmer | 没有农夫时零变异（田停在满值） |
| a_farmer_harvests_into_the_ledger_and_clears_the_field | 有农夫 → 账本加粮、进度归零 |
| sowing_takes_seed_from_the_ledger | 播种后账本 100 → 90 克 |
| a_woodland_parcel_is_never_sown | 林地永不开田 |
| a_climate_nothing_grows_in_stays_fallow | 冰原（13）不种 |

### 2.7 冲突表 628 → 655，注册表 43 → 44

`farming_system`(47) 在 `ResolveDomains` 读 `Material`+`Economy`、写 `Material`+`Economy`，与同在 `ResolveDomains` 写物质层的 `land_system`(38)、`construction_system`(39)、`extraction_system`(43)、`maintenance_system`(45) 各多若干条 `WriteWrite`，合计 27 条。表是用临时 dumper 从 `parallel_conflicts()` 重新生成后整段替换的，没有手改。

### 2.8 金样：kernel-vectors 46 → 47，world-golden 零 diff

`cargo run --quiet -p kernel-vectors -- --write` → 47 向量 / 3,753 字节。diff 是 6 增 5 删：新增 `domain.entity.kind_13`（field，raw `0d00…`，text `ANAAAAAAAAAAAAAAAAAAAAAAAB`）；`domain.allocator.json` 尾部多一个 0（13 → 14 项）；command 与 proposal 的 `schema_version` 14 → 15，两个 blake3 随之变（command `434e37aa…` → `aac9fa28…`，proposal `3e8b7e53…` → `3c30179a…`）。`EXPECTED_VECTOR_COUNT` 46 → 47 后 `--check` OK。

**world-golden 零 diff**（234 vectors / 33 worlds）：它钉生成器的可观察输出，本 job 只加运行期系统与目录，生成器的地块划分没动过。

物化哈希：`REALISTIC_EARTH_SEED_ONE_STATE_HASH` 从 `669b317c…` 改为 `49eb42d79b68c6270f17a37e85318c31b733e0cde1d2d3580206cf512dd21b6c`。变化来自 `Material.fields` 空表（postcard 多一个长度前缀）与 `Catalog.crops` 七条，不是人口。

### 2.9 六组对照

| 组 | 存活 / 出生 / 死亡（旧 → 新） | state_hash |
| --- | --- | --- |
| trade_off | 691 / 20 / 329 → 691 / 20 / 329（一位不差） | bb88cccc → 977cb13e |
| trade_on | 933 / 65 / 132 → 939 / 65 / 126 | e42d141b |
| movement_on | 937 / 65 / 128 → 941 / 65 / 124 | 7eca03c3 |
| world_live | 984 / 12 / 28 → 987 / 12 / 25 | e21931b6 |
| forage_only | 980 / 36 / 56 → 982 / 36 / 54 | 3bc9a868 |
| nature_live | 867 / 75 / 208 → 895 / 70 / 175 → 915 / 65 / 150 | 827906c2 |

（trade_on / movement_on / world_live / forage_only 的新数值与 JOB-0101 的读数相同，因为 JOB-0102 的工牌与工资没有改动；nature_live 继续漂移，see baseline.json 的 reason。）

**粮食账本动得很厉害**：`economy::GoodSpec::GRAIN.target_stock` = 600 克，`trade_system` 把每个市场补到目标库存。以前没有余粮可运，冷站点读 0 / 5 / 439；现在田块产了粮，`continental_dry` / `ice_cap` / `tundra` 全部读 **599**（补满 600 后又被吃掉 1 克）。trade_off 臂不跑贸易，所以那些值仍是 439 / 448 / 0 / 0 / 5 / 0。暖站点涨幅：oceanic 2,156 → 9,186、tropical_monsoon 9,545 → 17,893、tropical_rainforest 22,667 → 31,056。这不变量是「贸易把库存补齐到目标」，不是 bug。

`cargo test --test baseline`（在 tests/population）8 passed。

### 2.10 门禁

四条门禁全部 exit 0（2026-11-22 晚，本机 Windows x86_64）：

| 门禁 | 命令 | 结果 |
|---|---|---|
| 整仓 | `just verify` | **exit 0**，189 段 / 3,521 passed / 0 failed / 9 ignored；contracts 27、studio 79 文件 / 1,166、python 689 in 15.94s、ui-class 865/743、kernel-vectors 47 向量 / 3,753 B（`--check` OK）、world-golden 234 向量零 diff |
| 人口 | `just test-population` | **exit 0**（69.0 s）；六组 `state_hash` 与新基线逐位一致，`--test coverage` 4 passed、`--test baseline` 8 passed |
| 重放 | `just test-replay` | **exit 0**（`session_persistence` 16 passed + `worldctl --test golden` 4 passed） |
| 端到端 | `just test-e2e-rebuild` | **exit 0**，`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.68s startup_correlation=studio-1a203e47c56-0 command=list_worlds freshness=ok exit=0` |

三轮失败与修法（同一类：「新增系统 / 新增枚举种类必然改计数」）：① `cargo fmt --check` 三处链式调用需要换行；② clippy `too_many_arguments`(8/7)（`validate` 的八个形参收进 `Planned`）与 `map_entry`；③ `world-domain` 四条冻结测试的 `EntityKind` 13→14、`worldctl::census` 的 `core.len()` 23→24 与 `+27`→`+28`、`tests/population/tests/coverage.rs` 的 `CORE` 21→22 并补 47。改完后重跑，`just verify` 的通过数从 3,507 增到 **3,521**（+14 = material 6 条 + farming 8 条）。

## 3. 推断

- **产量是标定，不是农学**：七种作物 35–150 克/单位面积、`grow_ticks` 60–200 tick，配两千份额的地得到「一天几百克」，量级是为了与野生采集（每十二 tick 约三百克）可比。现实小麦一亩一季约四百公斤、生长期 120–150 天。换算关系是抄来的形状，不是测定。
- **八天熟一季偏快**：小麦 180 tick ≈ 七个半模拟日。真实温带小麦一季要四五个月。选这个数是为了让六组对照（一千 tick ≈ 四十二天）里能看见至少五季收成。
- **`599` 的归因**是读代码（`target_stock` 与补库存逻辑）加对比两组读数得出的，不是逐笔追踪每克粮食的流向。
- **田块对存活曲线的贡献很小**：六组里只有 nature_live 明显移动，其余四位数字几乎不动或未动。这是因为田块的产量相对野生采集仍是个零头，而不是因为田块没跑起来。

## 4. 未验证

- **没有把田块关掉跑一次对照**：本 job 只有「田块开着」的六组读数，「关掉田块」的差值没有测。所以「田块贡献了多少粮食」是推断，不是实测。
- **没有跑过长世界**（> 1,000 tick），所以「多季连作」的长期效应（市场粮价被压到什么位置、人口承载力上升多少）未实测。
- **没有验证 15 号 schema 的向后兼容**：只支持 `[15]`，14 号快照读不进来（与历次升版一致）。
- **田块不进投影与界面**：`GeographyView` / `PopulationView` 都还不显示田块与作物，排 JOB-0107。所以「玩家能不能看见田」这件事完全没有证据。
- **没有验证用户内容包换掉 `crops.json` 的效果**：`CropDef` 全字段来自目录，代码里只剩默认值，但只有 `the_builtin_crops_are_the_content_pack_ones` 一条测试钉住「内置表与模板一致」，没有一条测试跑「换一份 `crops.json` 后能种出不同的东西」。

## 5. 偏差

- **野生采集没有关**（已知偏差，写进 `docs/11` §16.1）：`agriculture_system` 仍在每个地点按老公式放粮，一个地点可以同时有田和野生采集。真实世界里开垦是把野地改成农田、总产不会相加。不改的原因：野生采集一天几千公斤、田块一季两公斤多，一旦让有田的地点停采，开局就饿死、六组对照与金样全崩。这是「粮食总量重标定」，要同时改编牲畜、消耗、价格与人口承载力。
- **`Planned` 结构体是 clippy 逼出来的**：`validate` 原本有八个形参（`state`/`mutation`/`ctx` 加五个 `&mut u64` 计数器），撞上 `too_many_arguments`(8/7)。改成 `&mut Planned` 后形参降到四个，计数器语义不变。
- **`core.len()` 与 `+27` 又欠一次**：`farming_system`(47) 不在 `ABSENT_SYSTEM_IDS` 里，于是进了 census 注册表，`the_layers_add_exactly_what_they_name` 的 core 从 23 改成 24、`the_census_registry_is_the_shipped_batch_minus_this_list` 从 `+27` 改成 `+28`。这两条与 JOB-0101 时踩的是同一类坑（新增系统必然改 census 计数），本 job 忘了提前改。
- **`chronicle.rs` 只是数据夹具**：出生/死亡测试里加田块不需要，但 `WorldState` 字面量随 `Material.fields` 与 `Catalog.crops` 变化而调整，逻辑没动。

## 6. 剩余风险

- **田块是增量而不是替代**（同 §5 第一条）：经济上多出一份粮食，长期会让粮价与人口承载力偏离「一片地只产一份粮」的真实关系。下一步做粮食总量重标定时必须一次改完，否则中途世界会震荡。
- **一块地永远种同一种作物**：没有轮作、休耕、地力衰减、连作病害。`Field.crop` 一旦写上就不再改。想做轮作得先有 `fertility_bp`。
- **种子只从本地粮食账本扣**，没有独立种库与留种：长期缺粮的地方永远开不出田（也会把最后的口粮当种子吃掉）。
- **供水只有三档**，没有水渠与灌溉工程，也没有「修好灌溉提高供水」这条路。
- **田块没有所有权**：田不属于任何个人或家族，谁在本地当农夫谁就能收。一旦做土地私有与地租，这块要重写。
- **收割判定只看「本地有没有农夫」**，不看有几个、不看产能：一个农夫能收光一个地点的所有田。

## 7. 交付物与复核

- 契约：`jobs/JOB-0102-fields-and-crops/contract.md`（回滚点 JOB-0101 的绑定提交 `640fa35`）。
- 复核入口：`cargo test -p world-sim --lib material::tests`、`cargo test -p world-sim --lib farming_system`、`cargo test -p world-sim --test registry_validation`、`cargo run --quiet -p kernel-vectors -- --check`、`just test-population`。
- 证据日志：`.tmp/verify-0102d.log`、`.tmp/pop-0102b.log`、`.tmp/replay-0102.log`、`.tmp/e2e-0102.log`（本地临时目录，未入库）。

## 8. 绑定

实现提交 **fc45de3**（`JOB-0102：田里种上了东西`）包含本契约、实现、四处金样重钉（kernel-vectors、world-golden 零 diff、物化哈希、六组基线）与本文档的第一次版本；本记录自身的绑定提交是它的子提交，信息为 `JOB-0102：把验收记录绑定到 fc45de3`。四个门禁（`just verify`、`just test-population`、`just test-replay`、`just test-e2e-rebuild`）都在 fc45de3 之前的工作区上跑过并全绿，日志见第 7 节。
