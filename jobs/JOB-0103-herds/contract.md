# JOB-0103 契约：牧场上有了畜群

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0103 |
| 状态 | 已交付 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0095/JOB-0096（内容包与地块、`Material` 布局）、JOB-0097（职业表）、JOB-0098（货的量纲）、JOB-0099（食物按公斤）、JOB-0101（同位表与金样重钉套路）、JOB-0102（田块：同一套「系统写本地账本」的写法） |
| 可并行 | 否：改的是 `WorldState` 布局（`Material.herds`、`Catalog.breeds`）、职业码表、注册表、四类金样与六组对照 |
| 回滚点 | 0ccd252（JOB-0102 绑定提交） |

## 2. 目标

田块上了之后，动物仍然只是一张内容包里的表：`templates/breeds.json` 早就有五种品种（牛、羊、猪、鸡、马），
参数也有，但`yields` 全是空数组，没有每日产出字段，世界里也没有任何东西认得它们。本 job 让牧场真的有畜群：

- **子目标 A（畜群是实体）**：`Herd` 住在 `WorldState.material` 里，带 `EntityId`，由系统在仿真里开群，生成器不放牧。
- **子目标 B（品种是内容）**：五种品种进 `Catalog.breeds`，物化时从内容包 `breeds.json` 抄，所以用户包能换掉；
  为支持「产奶、产毛、产蛋」给模板加了 `daily_yields`（`#[serde(default)]`，老包不写也读得进）。
- **子目标 C（要喂）**：每「天」按「每头口粮 × 头数」从本地市场账本扣料，扣到多少算`fed_bp`。
- **子目标 D（吃得好才产）**：每日产出与出栏都乘吃饱度与体况；吃不饱体况下降，归零则整群消失。
- **子目标 E（要人管）**：开群要求本地真有 `Trade::HERDER`，牧场没有牧民就是空地。
- **子目标 F（重钉）**：`SchemaVersion`、四类金样、六个对照组。

对应能力：CAP-041（农业、收成、饥荒）、CAP-048（聚落实体）、CAP-040（资源流）。

**非目标**：不做载具、矿脉、仓储（JOB-0104）；不做品种改良与配种选择；不做兽疫与天气灾害；
不做放牧路线（畜群不移动，牧场是固定的）；畜群不进投影与界面（JOB-0107）。

## 3. 范围与所有权

**Owned paths**

```
crates/world-domain/src/id.rs                       （EntityKind::Herd = 14）
crates/world-content/src/model.rs                  （BreedTemplate.daily_yields）
crates/world-content/src/pack.rs                   （daily_yields 的量与货校验）
assets/content/templates/breeds.json               （五种品种的每日产出与出栏）
assets/content/manifest.json                       （内容哈希重算）
crates/world-sim/src/material.rs                   （BreedSpec、BREEDS、Herd、承载量与产出算法）
crates/world-sim/src/state.rs                      （Catalog.breeds、BreedDef、Material.herds）
crates/world-sim/src/change.rs                     （FoundHerd 45、SetHerdVitals 46、RemoveHerd 47）
crates/world-sim/src/applier.rs                    （三条臂、Planned.herds）
crates/world-sim/src/labour.rs                     （Trade::HERDER = 10）
crates/world-sim/src/systems/occupation_system.rs  （牧民权重）
crates/world-sim/src/systems/husbandry_system.rs   （新建，husbandry_system 48）
crates/world-sim/src/systems/mod.rs                （注册）
crates/world-domain/src/version.rs                 （CURRENT 16）
crates/world-store/src/snapshot.rs                 （SUPPORTED_SCHEMA_VERSIONS）
crates/app-api/src/materialise.rs                  （catalog_from_pack：品种、物化哈希）
crates/world-sim/tests/registry_validation.rs      （冲突表 655 → 684）
tests/kernel-vectors/                              （kind_14、48 向量）
tests/world-golden/                                （内容包哈希）
tests/population/baseline.json                     （六组读数）
tests/population/tests/coverage.rs                 （CORE 里的 48）
tools/dev/worldctl/src/census.rs                   （核心系统计数）
```

**Forbidden paths**

```
packages/contracts/        （不加投影类型，界面留到 JOB-0107）
apps/studio/               （同上）
crates/world-gen/          （生成器不放牲畜：开群必须是仿真里的行为）
```

## 4. 输入与约束

必读：`docs/12-material-world-design.md` §5（阶段表 0103 行）、`crates/world-sim/src/systems/farming_system.rs`
（同一套内存账本写法）、`crates/world-sim/src/material.rs` 的 `Parcel`/`Field` 注释、
`assets/content/templates/breeds.json`（原有五个品种的参数）。

不可违反的不变量：

1. **畜群只能开在牧场上，一块牧场只有一群**：`FoundHerd` 校验 `parcel.kind == PASTURE`，并拒绝同一块地的
   第二群（`DuplicateWrite("herd", 已有 id, "parcel")`）。
2. **体质指标写绝对值**：`SetHerdVitals { head_count, condition_bp, fed_bp, age_ticks }` 直接写，不写增量。
3. **饲料从本地账本扣**：不够就是吃不饱（`fed_bp` 低），不凭空生成饲料。
4. **一个地点的同一种货一个 tick 只写一次**：吃掉的料与产出的奶在内存里合成一本账，最后一条
   `SetGoodStock` 落库，否则会被判重复写。
5. **开群要有底料**：`feed × 头数 × 25 天` 的粮必须在本地账本里，不够就这一季不开。
6. **开群要有人**：本地必须有活着的 `Trade::HERDER`。
7. **头数与体况都有边界**：`head_count != 0`、`condition_bp`/`fed_bp` 必须是合法基点值（≤10,000）。
8. **确定性**：开群按目录 id 升序取第一种「垫底料买得起」的品种；繁殖用
   `RngScope::new(world_seed, 48, tick).stream(herd.id)` 抽签，结果只取决于状态与世界种子。
9. **每个阶段要能在没有该实体的世界空转**（D7）：没有牧场、没有牧民、没有饲料时这个系统零变异。

## 5. 行为提取

| 输入 | 期望行为 |
| --- | --- |
| 一块 `PASTURE` 地块 + 本地有牧民 + 1,000 克粮 | 开群，羊（id 1，牛要 1,500 克垫底料），3 头，扣 900 克料 |
| 同一块地已经有畜群 | 不再开第二群 |
| 一块 `ARABLE` 地块 | 永远不放牧 |
| 本地没有牧民 | 牧场空着 |
| 3 头羊吃饱（`fed_bp` 10,000）、体况 8,000、跑一天 | 体况 8,000 → 8,500，产奶 2,040 克 |
| 同样的群一点料都没有 | 体况 8,000 → 7,500，当日零产出 |
| 体况 250 的群再饿一天 | 体况 ≤ 0，整群从世界里移除（发 `RemoveHerd`，不写 `SetHerdVitals`） |
| 两千份额的牧场（承载 4 头）+ 6 头 | 出栏 2 头：8,000 克牛肉、2,400 克皮 |
| 两块牧场 + 一个牧民 | 只开一群 |
| 品种目录 | 五种与 `breeds.json` 一致 |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-sim --lib material::tests
cargo test -p world-sim --lib husbandry_system
cargo test -p world-sim --test registry_validation
cargo test -p worldctl --lib
cargo test -p app-api
cargo test -p kernel-vectors -p world-golden
cd tests/population; cargo test --test baseline; cargo test --test coverage
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-domain/src/id.rs`：`EntityKind::Herd = 14`（四条冻结测试跟到 15 种）。
- `crates/world-content/src/model.rs` + `pack.rs`：`BreedTemplate.daily_yields`，校验量与货。
- `assets/content/templates/breeds.json`：牛 800 克奶/天、羊 5 克毛 + 60 克奶、鸡 60 克蛋；出栏肉与皮；
  manifest 重算（`content_hash` = `0fa3e99a…`）。
- `crates/world-sim/src/material.rs`：`BreedSpec`/`BREEDS`（五种）、`Herd`、`herd_id_after`、
  `HERD_START_HEAD`(3)、`HERD_FOUND_FEED_GRAMS`(25)、`HERD_START_CONDITION_BP`(8,000)、
  `herd_capacity_heads`（每 500 份额养一头，至少一头）、`herd_yield_grams`、`condition_after`、
  `herd_feed_per_day`；5 条单测。
- `crates/world-sim/src/systems/husbandry_system.rs`：`husbandry_system`(48)、`RUN_EVERY_TICKS`=24、
  `BP_SCALE`(10,000)、开群/喂养/产出/繁殖/出栏/消亡六段；8 条单测。
- `crates/world-sim/src/state.rs`：`Catalog.breeds`、`BreedDef`、`Material.herds`、`herds_at`。
- `crates/world-sim/src/change.rs`：`FoundHerd`(45)、`SetHerdVitals`(46)、`RemoveHerd`(47) 与六处 helper。
- `crates/world-sim/src/applier.rs`：三条臂 + `require_herd` + `Planned.herds`。
- `crates/world-sim/src/labour.rs`：`Trade::HERDER = 10`、`COUNT` 11、`ALL` 11 项；`occupation_system`
  的权重表扩到 10 项（牧场数 > 0 时牧民权重 2 + 牧场数）。
- `SchemaVersion` 15 → 16；冲突表 655 → 684；kernel-vectors 47 → 48 向量；物化哈希
  `e3441f2e…`；六组基线重钉（trade_off 691/20/329 不变，其余五组死亡往冷地方挪几个）。
- 验收记录与 docs 更新（`docs/03`、`05`、`06`、`11`、`12`、`README`）。

## 8. 风险与回滚点

- **风险（已知偏差）**：畜群与田块、野生采集一起抢同一本粮账，但没有任何一个系统知道「这块草地够几头牛」。
  承载量是 `area_bp/500` 的几何常数，不看草场产量；真实牧业要按草场面积与季节轮牧。
- **风险（已知偏差）**：开群门槛 25 天的垫底料是为了让「粮够的地方才养得起」，不是农学数据；真实农户
  可能只备几天的料。换一个数会改变六组对照里哪些地点能开群。
- **风险**：饲料只有一种总量（`feed` 表里目前只有粮），没有豆粕、青贮与盐；也没有「羊吃草不吃饭」这件事。
- **风险**：每日产出与出栏量是标定值（牛 800 克奶/天、鸡 60 克蛋/天），不是真实产奶量与产蛋率。
- **风险**：没有兽疫、极端天气、被盗，所以体况只由吃饱程度决定，畜群只会饿死不会被别的因素带走。
- **风险**：畜群不进投影与界面（JOB-0107），界面上现在看不到牧场里有几头牛。
- 回滚点：`0ccd252`（JOB-0102 绑定提交）。
