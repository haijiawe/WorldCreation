# JOB-0102 契约：田里种上了东西

## 1. 身份与状态

| 字段 | 值 |
| --- | --- |
| job_id | JOB-0102 |
| 状态 | 已交付 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 job | JOB-0096（地块与建筑、`Material` 布局）、JOB-0097（职业与 `Trade::FARMER`）、JOB-0098（货的量纲）、JOB-0099（食物按公斤）、JOB-0101（同位表与金样重钉套路） |
| 可并行 | 否：改的是 `WorldState` 布局（`Material.fields`、`Catalog.crops`）、注册表、四类金样与六组对照 |
| 回滚点 | 640fa35（JOB-0101 绑定） |

## 2. 目标

粮食此前只有一条来路：`agriculture_system`(7) 按「气候 × 季节 × 生态」给每个地点算一个数写进市场账本。
它不知道那块地有多大，也不知道种的是什么；JOB-0096 划出了耕地（`ARABLE` 地块）但地是空的。本 job 让
地长出东西：

- **子目标 A（田是实体）**：`Field` 住在 `WorldState.material` 里，带 `EntityId`，由系统在仿真里开，生成器不种地。
- **子目标 B（作物是内容）**：七种作物进 `Catalog.crops`，物化时从内容包 `crops.json` 抄，所以用户包能换掉。
- **子目标 C（会生长）**：按作物自己的 `grow_ticks` 一天长一截，不靠一个全局常数。
- **子目标 D（要人收）**：长满了本地真雇着 `Trade::FARMER` 才收，否则荒着等人。
- **子目标 E（重钉）**：`SchemaVersion`、四类金样、六个对照组。

对应能力：CAP-041（农业、收成、饥荒）、CAP-048（聚落实体）、CAP-040（资源流）。

**非目标**：不做畜群（JOB-0103）、不做载具矿脉仓储（JOB-0104）、不做轮作休耕与地力、不做灌溉工程、
不关野生采集（见 §8 第一条风险）、田块不进投影与界面（JOB-0107）。

## 3. 范围与所有权

**Owned paths**

```
crates/world-domain/src/id.rs                       （EntityKind::Field = 13）
crates/world-sim/src/material.rs                   （Field、CROPS、growth_per_day、harvest_grams）
crates/world-sim/src/systems/farming_system.rs     （新建，farming_system 47）
crates/world-sim/src/state.rs                      （Catalog.crops、CropDef、Material.fields）
crates/world-sim/src/change.rs                     （FoundField 43、SetFieldGrowth 44）
crates/world-sim/src/applier.rs                    （两条臂、Planned 计数器）
crates/world-sim/src/systems/mod.rs                （注册）
crates/world-domain/src/version.rs                 （CURRENT 15）
crates/world-store/src/snapshot.rs                 （SUPPORTED_SCHEMA_VERSIONS）
crates/app-api/src/materialise.rs                  （catalog_from_pack：作物、物化哈希）
crates/world-sim/tests/registry_validation.rs      （冲突表 628 → 655）
tests/kernel-vectors/                              （kind_13、47 向量）
tests/population/baseline.json                     （六组读数）
crates/world-sim/tests/chronicle.rs                （数据夹具，未改逻辑）
```

**Forbidden paths**

```
packages/contracts/        （不加投影类型，界面留到 JOB-0107）
apps/studio/               （同上）
assets/content/            （协议不改；作物模板 JOB-0095 就有了）
crates/world-content/      （同上）
```

## 4. 输入与约束

必读：`docs/12-material-world-design.md` §5（阶段表 0102 行）、`docs/11` §16（交付后剩下的六条）、
`crates/world-sim/src/material.rs` 的 `Parcel`/`Structure` 注释（为什么物质层的实体都住在 `Material`），
`crates/world-sim/src/systems/agriculture_system.rs`（要并存的那条老路）。

不可违反的不变量：

1. **田只能开在耕地上，一块地只有一块田**：`FoundField` 校验 `parcel.kind == ARABLE`，并拒绝同一块地
   的第二块田（`DuplicateWrite("field", 已有 id, "parcel")`）。
2. **进度写绝对值**：`SetFieldGrowth { growth_bp }` 直接写，不写增量，重放不会长两倍。
3. **一块地一种作物**：`Field.crop` 是作物号，收割不改它。轮作要等 `fertility_bp`。
4. **没农夫不收**：田长满只把进度钉在 10,000，收割必须本地有 `Trade::FARMER` 的人在场。
5. **一个地点的粮食账本一个 tick 只写一次**：种子与收成在内存里合成一本账，最后一条 `SetGoodStock`
   落库，否则同一 `(location, good)` 会被判重复写。
6. **种子从本地账本扣**：不够就这一季不种，不凭空生成种子。
7. **确定性**：选作物按目录 id 升序取第一种「这里能长且种子够」的，所以结果只取决于状态，不取决于遍历顺序。
8. **每个阶段要能在没有该实体的世界空转**（D7）：没有耕地、没有种子、没有农夫时这个系统零变异。

## 5. 行为提取

| 输入 | 期望行为 |
| --- | --- |
| 一块 `ARABLE` 地块 + 气候 0 + 100 克粮 | 开田，水稻（id 1，唯一能长在热带雨林的作物），扣 12 克种子 |
| 同一块地已经有田 | 不再开第二块 |
| 一块 `WOODLAND` 地块 | 永远不种 |
| 气候 13（冰原） | 不种（目录里没有作物长在冰原） |
| 小麦田（`grow_ticks` 180）+ 跑一天 | 进度 +1,333 基点 |
| 进度 10,000 的田 + 本地没有农夫 | 什么都不收，田停在满值 |
| 进度 10,000 的田 + 本地有农夫 | 收成写进账本，进度归零 |
| 播种 | 账本 100 克 → 90 克（小麦 10 克） |
| 两千份额的满额小麦地、季节 10,000、供水足够 | 2,400 克 |
| 同一块地供水只剩 3,000（需水 6,000） | 收成减半（1,200 克） |
| 季节 5,000 | 收成减半 |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-sim --lib material::tests
cargo test -p world-sim --lib farming_system
cargo test -p world-sim --test registry_validation
cargo test -p worldctl --lib
cd tests/population; cargo test --test baseline
cargo run --quiet -p kernel-vectors -- --check
cargo run --quiet -p world-golden -- --check
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-domain/src/id.rs`：`EntityKind::Field = 13`。
- `crates/world-sim/src/material.rs`：`CropSpec`/`CROPS`（七种，与 `crops.json` 一一对应）、`Field`、
  `field_id_after`、`growth_per_day`（24×10000/grow_ticks，clamp 1..=10000）、`harvest_grams`
  （单产 × 面积/100 × 季节 × 供水/需水）、`RAIN_WATER_BP`(6,000)、`IRRIGATED_WATER_BP`(9,000)；6 条单测。
- `crates/world-sim/src/systems/farming_system.rs`：`farming_system`(47)、`RUN_EVERY_TICKS`=24、
  `DESERT_RAIN_BP`(3,000)、8 条单测。
- `crates/world-sim/src/state.rs`：`Catalog.crops`、`CropDef`（带 `grows_in`）、`Material.fields`、
  `fields_at`。
- `crates/world-sim/src/change.rs`：`FoundField`(43)、`SetFieldGrowth`(44) 与六处 helper。
- `crates/world-sim/src/applier.rs`：两条臂 + `require_field` + `Planned` 计数器结构体。
- `SchemaVersion` 14 → 15；冲突表 628 → 655；kernel-vectors 46 → 47 向量；物化哈希重钉；六组基线重钉。
- 验收记录与 docs 更新（`docs/03`、`05`、`06`、`11` §16、`12`、`README`）。

## 8. 风险与回滚点

- **风险（已知偏差）**：野生采集没有关。`agriculture_system` 仍在每个地点按老公式放粮，田块是增量而不是
  替代。真实世界里开垦会把野地改成农田、总产不会相加。关掉它需要一次「粮食总量重标定」（同时改编牲畜、
  消耗、价格与人口承载力），否则开局即饥荒。见 `docs/11` §16.1。
- **风险**：产量与生长期是标定出来的，不是农学数据。七种作物 35–150 克/单位面积、`grow_ticks` 60–200 tick
  （约 2.5–8 天），配合两千份额的地得到「一天几百克」，量级是为了与野生采集可比。现实小麦一亩一季约
  400 公斤、生长期 120–150 天。
- **风险**：供水只有三档（水面地块 9,000 / 沙漠 3,000 / 其余 6,000），没有水渠与灌溉工程，也没有「修好
  灌溉提高供水」这条路。
- **风险**：一块地永远种同一种作物，没有轮作、休耕、地力衰减。
- **风险**：种子只从本地粮食账本扣，没有独立种库与留种；长期缺粮的地方田永远开不出来。
- 回滚点：`640fa35`（JOB-0101 绑定提交）。
