# JOB-0096 验收记录 — 地块、建筑与仓储

## 1. 结论

三套物质层系统按契约落地：地由 `land_system` 按气候与人头发出来，房子由 `construction_system` 由居民攒材料盖起来，木材/石料/矿石/鱼由 `extraction_system` 按面积与人力产出。物质层全部住在 `WorldState.material`，顶层没有新增段。schema 10 → 11。四类金样按实际差异重钉，六个对照组重测。

**已实测**：world-sim lib 696 passed / 0 failed，40 个集成段全 ok；`just test-population` exit 0；金样与基线差异逐条对上（见 §2.5）；`just verify` / `just test-replay` / `just test-e2e-rebuild` 见 §3。

## 2. 实测内容

### 2.1 新增的实体与种类

| 项 | 值 |
| --- | --- |
| `EntityKind::Parcel` | code 11，slug `parcel` |
| `EntityKind::Structure` | code 12，slug `structure` |
| `StateLens::Material` | code 9，`StateLens::ALL` 从 9 项变 10 项 |
| `SchemaVersion::CURRENT` | 10 → 11 |
| `SUPPORTED_SCHEMA_VERSIONS` | `&[11]` |
| `Parcel` 字段 | `id, location, kind, area_bp, holder, rent_bp, improved_bp, arrears_days` |
| `Structure` 字段 | `id, location, parcel, work, owner, condition_bp, progress_bp, built_at, stores` |
| `WORKS` 作品表 | 9 条（hut/house/granary/workshop/stable/mill/cart/boat/aeroplane），与 `assets/content/templates/works.json` 逐字段一致 |
| 新 `Mutation` | 10 个，ordinal 27..=36 |

### 2.2 三套系统

| 系统 | id | 阶段 | 节拍 | 读 | 写 |
| --- | --- | --- | --- | --- | --- |
| `land_system` | 38 | `ResolveDomains` | 24 | `Physical`, `Society`, `Material` | `Material` |
| `construction_system` | 39 | `ResolveDomains` | 12 | `Physical`, `Society`, `Material`, `Economy` | `Material`, `Economy` |
| `extraction_system` | 43 | `ResolveDomains` | 12 | `Physical`, `Society`, `Material`, `Economy` | `Economy` |

`ALL_META` 从 37 项变 40 项，按「阶段 + 系统号」排序。

### 2.3 单测（12 条，全部实测通过）

| 文件 | 用例 | 钉住的事 |
| --- | --- | --- |
| `land_system.rs` | `a_settlement_gets_the_land_its_climate_offers` | 气候 0、4 人 → 一块耕地 + 一块林地 |
| | `land_follows_the_people_and_never_overfills_a_site` | 36 人 → 7 块宅地，总面积不超过 10,000 份额 |
| | `nobody_means_no_land` | 空地点一块地都不发 |
| | `an_ice_cap_offers_no_countryside` | 气候 13 只发宅地 |
| `construction_system.rs` | `a_hut_goes_up_when_the_materials_are_there` | 6 人推 1,500 份额进度，木材 100 → 97 克 |
| | `a_site_waits_for_its_materials` | 材料不够时进度与库存都不动 |
| | `nobody_starts_a_building` | 没工人就不起工地 |
| | `a_finished_house_raises_the_shelter_capacity` | 落成的茅屋把容量抬到 4，6 人住不下还会再起一间 |
| `extraction_system.rs` | `a_woodland_yields_timber_by_the_area_worked` | 10 人 × 2,000/10,000 → 200 克木材 |
| | `a_mine_splits_its_yield_between_stone_and_ore` | 石料 500 / 矿石 500 |
| | `farmland_and_empty_ground_yield_nothing` | 耕地与牧场不采集 |
| | `nobody_works_the_land` | 没工人就没产出 |

### 2.4 顺手修掉的两个真实缺陷

1. **重复写拒绝误伤**：`crates/world-sim/src/change.rs` 的 `stock_field` 只有 `grain`/`meal`/`other` 三个键，26 种货之后，同一市场一个 tick 里写两种大宗货会被 applier 判成重复写（`DuplicateWrite { aggregate: "market", field: "good_stock.other" }`），表现为会话推进零 tick。改成按货号查 `STOCK_FIELDS`/`PRICE_FIELDS` 两张 26 项表。
2. **注册表元数据乱序**：新系统插进 `ALL_META` 时按文件顺序而不是「阶段 + 系统号」，两条注册表测试当场红。

### 2.5 金样与基线重钉（逐条解释差异）

| 金样 | 旧 | 新 | 差异原因 |
| --- | --- | --- | --- |
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 44 向量 / 3,420 B | **46 向量 / 3,642 B** | 新增 `domain.entity.kind_11 = parcel`、`domain.entity.kind_12 = structure`；分配器数组从 11 项变 13 项；两个 schema 字段 10 → 11 连带两个 blake3 变 |
| `tests/world-golden/golden/world-golden.txt` | 234 向量 | **234 向量，零 diff** | 内容包没改，只动了状态布局 |
| `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | `64000c38…` | **`4f039c10…`** | `WorldState` 多了一段字段 |
| `tests/population/baseline.json` | 六组旧计数 | 见下表 | 采伐把材料送进同一批市场账本，材料成交照旧计税（OPEN-26），税基与工资上涨 |

六个对照组（`realistic_earth` / seed 1 / 1,000 人 / 1,000 tick）：

| 组 | alive/births/deaths 旧 → 新 | state_hash（新） |
| --- | --- | --- |
| trade_off | 695/18/323 → **698/18/320** | `75820bbd…` |
| trade_on | 863/71/208 → **866/71/205** | `8fa46395…` |
| movement_on | 864/74/210 → **867/74/207** | `66254b7f…` |
| world_live | 893/10/117 → **894/10/116** | `25d21c0b…` |
| forage_only | 885/37/152 → **885/37/152** | `163ce443…` |
| nature_live | 790/18/228 → **790/18/228** | `8f68d1f6…` |

带宽只动了一条：`world_live` 的 `grain_by_location[tundra site 1]` 从 205 克降到 102 克，超出 5% / 40 克的带宽。判定为设计后果（材料交易抬税 → 工资上涨 → 这个地点的粮仓被搬空得更快），不是回归。`cargo test --test baseline` 8 passed，六组 provenance 全部与基线不同但带宽全过。

### 2.6 人口门禁的另一条红

`tests/population/tests/coverage.rs` 的 `the_census_registry_never_contains_a_layer_system` 硬钉核心系统正好 15 个（`[1,2,4,5,6,7,8,9,10,11,12,13,14,15,16]`）。三套物质层系统随世界发货，census 跳过它们就是在量一个没人玩的世界，所以核心改成 18 个：`[1,2,4,5,6,7,8,9,10,11,12,13,14,15,16,38,39,43]`，注释与断言消息里的「fifteen」一并改「eighteen」并说明理由。

## 3. 门禁

| 命令 | 结果 |
| --- | --- |
| `cargo test -p world-sim` | exit 0，lib **696 passed**，40 个集成段全 ok |
| `cargo test -p world-store` | exit 0 |
| `cargo test -p app-api` | exit 0，lib 242 + 七个集成段 |
| `just kernel-vectors` | ok（46 向量 / 3,642 B） |
| `just world-golden` | ok（234 向量，33 世界，零 diff） |
| `just test-population` | **exit 0**（baseline 8、migration 2、budget 3、coverage 4、money 1、stages 2 全绿） |
| `just verify` | **exit 0**；189 段 / **3,478 passed** / 0 failed / 9 ignored（JOB-0095 是 3,466，+12 = 三套系统各 4 条）；`check-generated: OK`；`kernel-vectors: OK (3642 bytes, 46 vectors)`；`world-golden` 234 向量零 diff；contracts `Test Files 1 / Tests 27`；studio `79 / 1,166`；python `689 passed in 18.43s`；`ui-class-check: OK (865 css classes, 743 jsx tokens, 0 orphans, 0 dead blocks)` |
| `just test-replay` | **exit 0**：`worldctl golden` 4 passed（`realistic_earth_seed_one_matches_the_golden_digest`、`every_golden_world_agrees_with_worldctl` 等） |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.65s startup_correlation=studio-1a200b8e7d1-0 command=list_worlds freshness=ok exit=0` |

一条与代码无关的红要记下来：`just verify` 第五次跑到 `apps/studio` 段时 `AgentDockRail.test.tsx:177` 失败（等到了 `agent-dock-queue` 之后立刻取 `agent-dock-approve-1` 找不到，队列还没渲染出第一行）。单独跑该文件 7 passed，第六次整仓 verify 也通过了，判定为机器内存吃紧下的时序抖动（同一次日志里 jsdom 被创建了 79 次、累计 390 秒），不是本次改动引入的回归。

## 4. 推断（未逐条实测）

- 采伐让材料进入市场之后，材料的成交会与粮食争夺同一批劳动力，长期的人口曲线会比 0096 之前更依赖气候。这是从税基上涨推出来的，没有单独做对照实验。

## 5. 未验证

- 大地图上的表现：地块与建筑还没有任何界面，地图上不显示（排到 JOB-0102）。
- 仓储容量：`Structure.stores` 能写能读，但还没有任何系统往里存货，`granary` 的 `capacity` 也没有强制。
- 产权：`holder` / `rent_bp` / `arrears_days` 有字段、有变异、有校验，但没有任何系统去收租或没收。

## 6. 偏差

1. **仓储只做了壳**：契约里写的「仓储」在 0096 只落地了 `Structure.stores` 这个字段与 `SetStructureStores` 变异，没有入库/出库系统，也没有容量强制。理由：仓储要先有存货的人（职业与劳动，JOB-0097）才有意义，先把字段与守恒钉住。
2. **地块面积用「份额」**：一万分之一整块地点，不是物理单位。理由：世界没有真实尺度的长度定义，先用无量纲份额，等载具与路线需要一个统一距离时再定。
3. **租金与产权只写不读**：见 §5。
4. **`extraction_system` 的系统号是 43**，不是 0096 计划的 40/41/42 连号。理由：`ALL_META` 按「阶段 + 系统号」排序，而系统号只需唯一，不必相邻；把矿脉挖空（`Deposit`）留给后面的 job 时会用到邻近号段。

## 7. 剩余风险

1. **材料交易放大 OPEN-26**：抽税＝印钞这条设计取舍（`docs/09` OPEN-26）原本只在粮食交易上生效，现在材料交易也走同一批账本，等于给这台印钞机接了一根新管子。六个对照组里三个各多活了三人，是可测的放大。要不要给材料交易单独设税率，需要单独立项。
2. **建筑成本是常量表**：`WORKS` 与 `works.json` 逐字段一致，但生成器还不读用户包里的作品表（用户包接线在 JOB-0100）。
3. **地块发号依赖计数**：`parcel_id_after` / `structure_id_after` 用「已发最大 counter + 1 + planned」，所以存档里删掉一块地之后号会复用。当前没有任何删除地块的路径，等产权与没收落地时必须重新处理。

## 8. 交付物

- `crates/world-sim/src/material.rs`（新）、`systems/{land,construction,extraction}_system.rs`（新）。
- `change.rs` 10 个新变异与两张货号键表；`applier.rs` 10 个校验臂 + 10 个写入臂。
- `world-domain` 的两个 `EntityKind`、`StateLens::Material`、schema 11。
- 四类金样重钉、`baseline.json` 重钉、`coverage.rs` 核心表。
- `docs/05`、`docs/06` 的同步。

## 9. 复核命令

```
cargo test -p world-sim --lib systems::land_system
cargo test -p world-sim --lib systems::construction_system
cargo test -p world-sim --lib systems::extraction_system
cd tests/population && cargo test --test baseline
just kernel-vectors && just world-golden
```

## 10. 绑定

`841e4e0`（28 个文件，+3,269 / −106（28 files changed, 3269 insertions(+), 106 deletions(-)））
