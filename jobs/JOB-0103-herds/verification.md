# JOB-0103 验收记录：牧场上有了畜群

## 1. 结论

牧场上的畜群已经落到世界里：`Herd` 是 `WorldState.material` 里带 `EntityId` 的实体，由 `husbandry_system`(48)
在仿真里开群、喂料、出产、繁殖与出栏，生成器一头牲畜都不放。品种进 `Catalog.breeds`，物化时从内容包
`breeds.json` 抄进世界，所以用户包能换掉它们；模板为此新增 `daily_yields`（每日产奶/毛/蛋），出栏仍走
原有的 `yields`。`SchemaVersion` 15 → 16，四类金样与六组对照全部重钉，四条门禁 全部 exit 0。

## 2. 交付物与实测

### 2.1 交付物

| 文件 | 内容 |
| --- | --- |
| `crates/world-domain/src/id.rs` | `EntityKind::Herd = 14`；四条冻结测试跟到 15 种 |
| `crates/world-content/src/model.rs` | `BreedTemplate.daily_yields: Vec<GoodAmount>`（`#[serde(default)]`） |
| `crates/world-content/src/pack.rs` | `daily_yields` 的货与量的校验（走既有 `check_amounts`） |
| `assets/content/templates/breeds.json` | 五种品种的 `daily_yields`（奶/毛/蛋）与 `yields`（肉/皮） |
| `assets/content/manifest.json` | 重算：`total_bytes` 116,112 → 117,003、`content_hash` → `0fa3e99a…` |
| `crates/world-sim/src/material.rs` | `BreedSpec`/`BREEDS`、`Herd`、`herd_id_after`、`HERD_START_HEAD`、`HERD_FOUND_FEED_GRAMS`、`HERD_START_CONDITION_BP`、`herd_capacity_heads`、`herd_yield_grams`、`condition_after`、`herd_feed_per_day` |
| `crates/world-sim/src/state.rs` | `Catalog.breeds`、`BreedDef`、`Material.herds`、`herds_at` |
| `crates/world-sim/src/change.rs` | `FoundHerd`(45)、`SetHerdVitals`(46)、`RemoveHerd`(47) |
| `crates/world-sim/src/applier.rs` | 三条臂 + `require_herd` + `Planned.herds` |
| `crates/world-sim/src/labour.rs` | `Trade::HERDER = 10`、`COUNT` 11、`ALL` 11 项 |
| `crates/world-sim/src/systems/occupation_system.rs` | 权重表扩到 10 项，牧场数 > 0 时牧民权重 2 + 牧场数 |
| `crates/world-sim/src/systems/husbandry_system.rs` | 新系统 48、每日节奏、开群/喂料/产出/繁殖/出栏/消亡 |
| `crates/world-sim/src/systems/mod.rs` | 注册（`ALL_META` 45） |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 16 |
| `crates/world-store/src/snapshot.rs` | `SUPPORTED_SCHEMA_VERSIONS = [16]` |
| `crates/app-api/src/materialise.rs` | `catalog_from_pack` 映射品种；物化哈希重钉 |
| `crates/world-sim/tests/registry_validation.rs` | 冲突表 655 → 684、`registry.len()` 45 |
| `tests/kernel-vectors/` | `domain.entity.kind_14`、48 向量 |
| `tests/world-golden/` | 内容包哈希 |
| `tests/population/{baseline.json,tests/coverage.rs}` | 六组读数、`CORE` 加 48 |
| `tools/dev/worldctl/src/census.rs` | 核心系统 25、`+29` |

### 2.2 五种品种（`assets/content/templates/breeds.json`）

| 品种 | 每天吃（粮，克/头） | 每日产出（克/头） | 出栏（克/头） | 成熟 tick | 寿数 tick | 繁殖千分点 |
| --- | --- | --- | --- | --- | --- | --- |
| 牛 cattle | 20 | 奶 800 | 牛肉 4,000 + 皮 1,200 | 240 | 3,600 | 4,000 |
| 羊 sheep | 12 | 毛 5 + 奶 60 | 羊肉 1,500 + 皮 400 | 180 | 2,400 | 6,000 |
| 猪 pig | 15 | 无 | 猪肉 3,000 + 皮 500 | 150 | 1,800 | 9,000 |
| 鸡 chicken | 4 | 蛋 60 | 禽肉 150 | 60 | 900 | 12,000 |
| 马 horse | 25 | 无 | 无 | 300 | 4,800 | 3,000 |

（`offspring_bp` 超过 10,000 的品种等于「每天都生」，见 §5 偏差。）

### 2.3 三条变异与校验

| 变异 | ordinal | 校验 |
| --- | --- | --- |
| `FoundHerd { id, location, parcel, breed, head_count }` | 45 | kind → 下一个 id → 不重复 → location 存在 → parcel 存在且 `PASTURE` → 一块牧场只一群 → 目录里有该品种 → `head_count != 0` |
| `SetHerdVitals { id, head_count, condition_bp, fed_bp, age_ticks }` | 46 | `require_herd` + `head_count != 0` + 两个合法基点值 |
| `RemoveHerd { id }` | 47 | `require_herd`；移除失败报 `UnknownEntity` |

三条的 `aggregate()` 都是 `"herd"`，`entity_id()` 都返回 `Some(id)`。写绝对值，重放不会双倍入账。

### 2.4 单测（13 条，全部实测通过）

| 测试 | 断言 |
| --- | --- |
| `material::tests::a_pasture_holds_one_head_per_five_hundred_share_points` | 2,000 → 4 头、500 → 1、120 → 1、0 → 1 |
| `material::tests::a_herd_yields_by_heads_fed_and_condition` | 800 × 3 × 满 × 8,500 = 2,040 克；吃饱或体况为零 → 0 |
| `material::tests::condition_follows_how_well_the_herd_ate` | 满饱 +500、半饱不动、没吃 −500、钳 0..10,000 |
| `material::tests::a_herd_eats_its_feed_times_its_heads` | `[(0,20)]` × 3 → `[(0,60)]`，零克被过滤 |
| `material::tests::the_builtin_breeds_are_the_content_pack_ones` | 5 种、cattle/horse、feed 各一项 |
| `husbandry_system::tests::a_pasture_with_a_herder_gets_a_herd` | 1,000 克粮 → 开群，羊（id 1）、3 头，粮 1,000 → 100 |
| `husbandry_system::tests::a_richer_larder_keeps_cattle` | 3,000 克粮 → 牛（id 0） |
| `husbandry_system::tests::a_pasture_without_a_herder_stays_empty` | 没有牧民 → 零变异 |
| `husbandry_system::tests::a_fed_herd_gains_condition_and_milks` | 吃饱：体况 8,000 → 8,500、奶 2,040 克、粮 1,000 → 940 |
| `husbandry_system::tests::a_hungry_herd_loses_condition_and_yields_nothing` | 没料：体况 8,000 → 7,500、零产出 |
| `husbandry_system::tests::a_herd_that_starves_to_zero_disappears` | 体况 250 再饿 → `RemoveHerd`，不写 `SetHerdVitals` |
| `husbandry_system::tests::a_pasture_over_capacity_slaughters_the_excess` | 6 头 → 4 头，牛肉 8,000 克、皮 2,400 克 |
| `husbandry_system::tests::two_pastures_never_share_one_herd` | 两块牧场 + 一个牧民 → 只开一群 |

### 2.5 数值标定（`material.rs`）

- `HERD_START_HEAD = 3`：开群先放三头。
- `HERD_FOUND_FEED_GRAMS = 25`：开群时每头押二十五天口粮当垫底料（羊 12×3×25 = 900 克，牛 20×3×25 = 1,500 克）。
- `HERD_START_CONDITION_BP = 8_000`：开群体况八成。
- `herd_capacity_heads(area_bp) = max(area_bp / 500, 1)`：两千份额的牧场养四头。
- `herd_yield_grams(per_head, head, fed, condition) = per_head × head × fed/10000 × condition/10000`。
- `condition_after(condition, fed) = condition + (fed − 5,000)/10`，钳 0..10,000：吃满一天 +500，饿一天 −500，半饱不动。
- `herd_feed_per_day(feed, head) = feed × head`，零克的项被过滤。

### 2.6 一天里发生什么

1. **开群**（对每个地点）：有牧民上工 → 取一块没被占用的 `PASTURE` → 按目录 id 升序挑第一种垫底料买得起的
   品种 → 发 `FoundHerd`（3 头、体况 8,000）→ 从账本扣垫底料。
2. **逐群**：先按头数扣料算 `fed_bp`（多种料取最小比例，吃不饱按比例少吃）→ 体况升降 → 体况 ≤ 0 就
   `RemoveHerd` 并跳过 → 每日产出按「每头产量 × 头数 × 吃饱 × 体况」进本地账本 → 年龄 +24 tick →
   成熟且没满承载量就按 `offspring_bp` 抽签加一头 → 超承载量按 `yields` 出栏 → 写 `SetHerdVitals`。
3. **落库**：一个地点的同一种货只写一条 `SetGoodStock`，三个字段都没变就跳过。

### 2.7 确定性

开群按目录 id 升序，繁殖用 `RngScope::new(world_seed, 48, tick).stream(herd.id, Purpose::Economy)` 抽签，
遍历全用 `BTreeMap`，所以同一个世界种子重跑逐位相同。

### 2.8 冲突表与注册表

`registry.len()` 44 → 45，冲突表 655 → **684**（+29）：`HusbandrySystem`(48) 在 `ResolveDomains` 读
`Physical`/`Society`/`Material`/`Economy`/`Meta`、写 `Material`/`Economy`，与既有的写同名透镜的系统在两
个透镜上各有一条 `WriteWrite`，加上读-写交叉。`cargo test -p world-sim --test registry_validation` 10 passed。

### 2.9 金样重钉（全部实测）

| 指纹 | 旧 | 新 |
| --- | --- | --- |
| `SchemaVersion` | 15 | 16 |
| kernel-vectors | 47 向量 / 3,753 B | **48 向量 / 3,864 B**（新增 `domain.entity.kind_14`；command/proposal 的 schema 号 15→16 并换两个 blake3：`4cc96db7…` / `abf8d677…`） |
| world-golden | 234 向量 | 234 向量，唯一一行 `world.dataset.content_hash` → `0fa3e99a…` |
| 物化哈希（`REALISTIC_EARTH_SEED_ONE_STATE_HASH`） | `49eb42d7…` | `e3441f2e…` |
| 冲突表 | 655 | 684 |
| 内容包 manifest | 14 文件 / 116,112 B / `b09414e8…` | 14 文件 / 117,003 B / `0fa3e99a…` |

### 2.10 六组对照（1,000 人 / 1,000 tick / `realistic_earth` seed 1）

| 组 | 存活/出生/死亡（旧 → 新） | state_hash（前 8 位） |
| --- | --- | --- |
| trade_off | 691/20/329 → **691/20/329**（逐位不变） | 977cb13e → 239f6065 |
| trade_on | 939/65/126 → **929/65/136** | e42d141b → 71af2653 |
| movement_on | 941/65/124 → **932/65/133** | 7eca03c3 → e4d1475e |
| world_live | 987/12/25 → **980/12/32** | e21931b6 → 4d8ed6db |
| forage_only | 982/36/54 → **976/36/60** | 3bc9a868 → 40521b8c |
| nature_live | 915/65/150 → **913/65/152** | 827906c2 → 15977096 |

带宽计数一条未改，只挪锚点。`cargo test --test baseline` **8 passed**（35.80 s）；`baseline.json` 的 `reason`
末尾追加了中文 JOB-0103 段，JOB-0102 那段英文也翻成了中文。

### 2.11 四条门禁

四条门禁全部实测 exit 0：

| 门禁 | 结果 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,534 passed** / 0 failed / 9 ignored（比 JOB-0102 多 13 条 = 新增 5 + 8 条单测）；contracts 27、studio 79 文件 / 1,166、python 689 in 18.94s、ui-class 865/743、kernel-vectors 48 向量 / 3,864 B、world-golden 234 向量零 diff |
| `just test-population` | **exit 0**（9 段 / 21 passed，合计约 75.8 s） |
| `just test-replay` | **exit 0**（16 + 4） |
| `just test-e2e-rebuild` | **exit 0**（`E2E SMOKE: PASS ready_in=0.66s`） |

第一次 `just verify` 倒在 clippy `redundant_field_names`（`FoundHerd { breed: breed }` → `breed`），第二次倒在
`world-store` 的 `unknown_schema_version_is_version_unsupported`（它钉的「不支持版本」还是 16，而 16 现在是
当前版本，已挪到 17 并补注释）。两次都是新增系统必然碰到的计数类坑，不是逻辑缺陷。

## 3. 推断

1. **死亡往干冷地方挪是牧场吃粮造成的**。证据是 `trade_off` 的 `continental_dry` 两个站点粮从 439/448 克
   掉到 27/30 克，而这两处恰好有牧场；开贸易组里粮被运到别处，所以牧场只能吃到更少的、死亡出现在 tundra。
   这是对读数的解释，不是单独跑对照得出的因果证明。
2. **`trade_off` 计数逐位不变说明畜群没有改变「谁能活」**。这一组不跑贸易，牧场开在粮多的地点，所以多出来
   的奶与肉没有救活任何人。这是推断——没有关掉畜群跑一次对照。
3. **开群门槛 25 天垫底料决定了哪些地点先有牲畜**。实测 1,000 克只够羊，3,000 克才够牛；真实世界里
   一个地点的牲畜结构由草场与价格决定，不由账本余额决定。

## 4. 未验证

1. **没有跑「关掉畜群」的对照**：无法把六组读数的变化定量拆给畜群与既有系统。
2. **没有长世界**：1,000 tick ≈ 42 天，畜群成熟（牛 240 tick = 10 天）能到，但寿数（牛 3,600 tick = 150 天）
   与长期繁殖-屠宰平衡都没被观测到。
3. **schema 15 的旧快照读不进来**：`SUPPORTED_SCHEMA_VERSIONS = [16]`，没有迁移路径（与 0101/0102 一致）。
4. **畜群不进投影与界面**：`app-api` 没有畜群视图，`packages/contracts` 没有类型，界面看不到牧场。
5. **没有测用户包换掉 `breeds.json`**：品种从内容包抄进 `Catalog.breeds` 这条路只有物化哈希间接证明。
6. **没有测「牧场被宰空之后能不能重开」**：`RemoveHerd` 之后的牧场理论上可以再开群，没有单测覆盖。

## 5. 偏差

1. **饲料就是人吃的粮**：牧场从本地市场账本扣 `GRAIN`，没有草场产量模型（`docs/11` §17.1）。
2. **每日产出与出栏量是标定值**，不对应真实产奶量与屠宰率（`docs/11` §17.4）。
3. **`offspring_bp` 允许超过 10,000**：鸡 12,000 意味着抽签恒中、每天生一头，直到撞上承载量被宰。这个值
   是内容包给的，仿真不钳制；看起来像 bug 但语义是「繁殖快得离谱的品种」。
4. **开群门槛 25 天是标定**，不是农学数据（`docs/11` §17.2）。
5. **品种选择只看垫底料买不买得起**，不看价格、不看地块适合什么（`docs/11` §17.3）。
6. **繁殖不看性别与配种对象**，整群就是一个 `head_count` 数（`docs/11` §17.7）。

## 6. 剩余风险

1. 牧场与田块抢同一本粮账，而没有草场：畜群规模实际上由「人吃剩多少粮」决定，不由草地决定。
2. 饲料只有 `GRAIN` 一种：内容包可以给 `feed` 写别的货，但没有系统为「草」或「青贮」建账。
3. 承载量是几何常数（`area_bp/500`），与气候、季节、地力无关。
4. 没有兽疫、天气、盗抢；畜群唯一的死法是饿（`docs/11` §17.5）。
5. 畜群不进投影与界面（`docs/11` §17.6），界面上看不到牧场与存栏。
6. 品种目录顺序会改变每个地点先养什么——用户包换掉 `breeds.json` 的顺序就是换掉结果。

## 7. 复核入口

```
cargo test -p world-sim --lib husbandry_system
cargo test -p world-sim --lib material::tests
cargo test -p world-sim --test registry_validation
cargo test -p worldctl --lib
cd tests/population && cargo test --test baseline && cargo test --test coverage
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify && just test-population && just test-replay && just test-e2e-rebuild
```

## 8. 绑定

| 项 | 值 |
| --- | --- |
| 实现提交 | `d79bad9103c520acbb0c67b4b95a4e5dfaf81b2a`（「JOB-0103：牧场上也有畜群了」，31 文件 +2,184/−143） |
| 绑定提交 | 本次提交，仅改本文件的 §8 |
| 回滚点 | JOB-0102 绑定提交 `0ccd252`（`git reset --hard 0ccd252` 回到没有畜群的世界，schema 15） |
| 重钉的金样 | 冲突表 684、kernel-vectors 48 向量、world-golden 的 `content_hash`、物化哈希 `e3441f2e…`、六组 baseline 六条 |

本文件里的数字全部在实现提交的工作区上实测；签收的判断是「四条门禁 exit 0 + 六组带宽测试未改动一条断言」，
而不是「所有现象都被解释」。§4 未验证与 §5 偏差两节列出的缺口仍然成立，不在本批范围内。
