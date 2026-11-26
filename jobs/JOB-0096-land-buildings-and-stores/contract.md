# JOB-0096 — 地块、建筑与仓储：物质层第一段

## 1. 身份与状态

| 项 | 值 |
| --- | --- |
| job_id | JOB-0096 |
| 状态 | 已实现，待验收 |
| owner | mobai |
| 开始日期 | 2026-11-22 |
| 依赖 | JOB-0095（内容包内核、目录进状态、schema 10） |
| 可并行 | 否（改状态布局与 schema，后续物质层 job 都跟它） |
| 回滚点 | 20ecd9c（JOB-0095 提交） |

## 2. 目标

用户的要求是「跟真实世界那样的存在：车、飞机、房子、地、种地、养牛马」，并且在 m07107 明确了一条底线：**建筑都是生物造起来的**——生成器不许把房子摆好。JOB-0096 是物质层第一段，只做三件事：地、房、仓。

三条子目标：

1. **地是发出来的，不是摆好的**：新增 `land_system`（系统号 38），按地点气候给出乡野地（耕地/牧场/林地/矿地/水面），再按在场人头补宅地。世界开局一块地都没有。
2. **房子是盖出来的**：新增 `construction_system`（系统号 39），人不够住才起工地，工地按在场工人推进，材料按进度切片从本地市场账本扣，材料不够就整步不动。
3. **地里有产出**：新增 `extraction_system`（系统号 43），林地出木材、矿地出石料与矿石、水面出鱼，产量按面积与人力。产出的货进市场账本，于是它自然被抽税、被运输、被消费。

对应 capability：CAP-048（聚落实体，从「未交付」改「部分」）、CAP-040（资源流与生产）、CAP-041（农业的前置：田块已划出）。

非目标：

- 产权登记、租金收缴、欠租没收（结构体字段已留 `holder`/`rent_bp`/`improved_bp`/`arrears_days`，但 0096 只写不读）。
- 职业与劳动分工（现在仍然是「在场的人就是工人」）。
- 田块与作物（`ARABLE` 地已划出，收成仍归 `agriculture_system`）。
- 家畜、载具、矿脉储量（`Deposit`）、仓储容量强制。
- 界面（地图图层与物资页排到 JOB-0102）。

## 3. 范围与所有权

Owned paths：

```
crates/world-domain/src/{id,stage,version}.rs
crates/world-store/src/snapshot.rs
crates/world-sim/src/material.rs
crates/world-sim/src/{state,change,applier,lib}.rs
crates/world-sim/src/systems/{land,construction,extraction}_system.rs
crates/world-sim/src/systems/mod.rs
crates/world-sim/tests/registry_validation.rs
crates/app-api/src/materialise.rs
tests/kernel-vectors/golden/kernel-vectors.txt
tests/kernel-vectors/src/lib.rs
tests/population/baseline.json
tests/population/tests/coverage.rs
docs/05-domain-runtime-contracts.md
docs/06-feature-matrix.md
docs/03-implementation-plan.md
docs/11-open-work.md
README.md
```

Forbidden paths：

```
apps/studio/**
packages/contracts/**
assets/content/**
crates/world-store/src/archive.rs
crates/world-content/**
```

共享契约变更：`EntityKind` 追加 `Parcel = 11`、`Structure = 12`（旧编码不变）；`StateLens` 追加 `Material = 9`；`SchemaVersion::CURRENT` 10 → 11。投影 DTO 一字未改，所以 `packages/contracts` 无 diff。

## 4. 输入与约束

必读：`crates/world-sim/src/state.rs`（`WorldState` 字段顺序即 wire 格式，只能追加）、`crates/world-sim/src/change.rs`（`Mutation` 的 ordinal 与重复写键）、`crates/world-sim/src/applier.rs`（`validate` 与 `land` 成对）、`crates/world-sim/src/systems/mod.rs`（`ALL_META` 必须按「阶段 + 系统号」排序）、`docs/12-material-world-design.md`。

快照：`SchemaVersion::CURRENT = 11`。

不可违反的不变量：

1. `WorldState` 字段只能末尾追加；物质层的一切都进已有的 `material` 段，顶层不新增段。
2. `EntityKind` 的 code 是冻结 id 布局的一部分，只能按下一个未用 code 追加。
3. 建筑只能由 `construction_system` 在仿真里造出来；生成器、物化、任何后台代码都不许直接写 `structures`。
4. 施工扣材料必须按进度切片（累计正好等于配方量），不许一次性扣完，也不许先欠账把房子盖起来。
5. 同一个 tick 里同一个 `(location, good)` 只能写一次库存——applier 的重复写检查会拒绝。
6. 每个新系统都要能在没有对应实体的世界里空转（旧世界照样跑）。
7. 钱只能来自抽税（OPEN-26）；0096 不新增任何铸币路径。

## 5. 行为提取表

| 行为 | 期望 | 证据 |
| --- | --- | --- |
| 气候给什么地 | 温带给耕地+林地、草原给耕地+牧场、沙漠/苔原给牧场、冰原一种乡野地都不给 | `land_system` 4 条单测 |
| 人头决定宅地 | 每人 100 份额、每块宅地 500 份额，发到 10,000 份额上限就停 | `land_follows_the_people_and_never_overfills_a_site` |
| 没人就没地 | 一个活人都没有的地点一块地都不发 | `nobody_means_no_land` |
| 房子按需起 | 在场人数 > 已有房子容量才起工地 | `a_finished_house_raises_the_shelter_capacity` |
| 施工按人力推进 | 进度 = 工人数 × 10,000 / labour，单 tick 上限 2,500 份额 | `a_hut_goes_up_when_the_materials_are_there` |
| 材料不够不动 | 任一材料不足则整步不推进，也不扣别的材料 | `a_site_waits_for_its_materials` |
| 林地出木材 | 10 人 × 100 克 × 2000/10000 = 200 克 | `a_woodland_yields_timber_by_the_area_worked` |
| 矿地对半分 | 石料与矿石各一半 | `a_mine_splits_its_yield_between_stone_and_ore` |
| 耕地不采集 | 耕地与牧场在本系统不产出 | `farmland_and_empty_ground_yield_nothing` |

## 6. 验收命令

```
cargo test -p world-sim
cargo test -p world-store
cargo test -p app-api
cargo test -p contracts-gen
just kernel-vectors
just world-golden
just test-population
just verify
just test-replay
just test-e2e-rebuild
```

## 7. 交付物

- `crates/world-sim/src/material.rs`：`ParcelKind`、`Parcel`、`Structure`、`WORKS` 作品规格表、发号与面积辅助。
- 三套新系统各一个文件、各 4 条单测。
- `Mutation` 新增 10 个变体（ordinal 27..=36）与 applier 的 10 个校验、10 个写入臂。
- schema 11、`EntityKind` 两个新种类、`StateLens::Material`。
- 四类金样的重钉记录与 `baseline.json`。
- `jobs/JOB-0096-land-buildings-and-stores/{contract.md,verification.md}`。

## 8. 风险与回滚

- 回归：旧存档（schema 10）一律拒绝，不迁移。本仓没有真实用户存档，`.tmp` 下的都是开发产物。
- 语义：地块面积用「份额」（一万分之一整块地点），不是物理面积；先够用，不与真实单位对齐。
- 平衡：采伐把材料送进市场账本，材料的成交照旧计税，于是税基上涨、工资上涨。这是 OPEN-26 的既有取舍被放大，六个对照组的读数因此动了（见验收记录）。

回滚点：`20ecd9c`。
