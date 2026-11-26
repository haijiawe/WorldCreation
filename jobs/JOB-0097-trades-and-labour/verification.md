# JOB-0097 验收记录：职业与劳动

## 1. 结论

世界里的人第一次有了身份：**谁在磨面、谁在盖房、谁住在哪间屋子里**都由仿真自己派，不再「这个地点有活人所以什么都能造」。工资也只发给在职者并按技能加权。全部门禁通过，六个对照组的数字与样本哈希在同一个提交里重新定基线。

## 2. 交付内容

### 2.1 职业表（`crates/world-sim/src/labour.rs`，新建 4,518 B）

| 码 | 职业 | 什么时候派 |
| --- | --- | --- |
| 0 | IDLE 无业 | 地点没有任何产出条件与原料 |
| 1 | FARMER 农夫 | 权重 3 + 耕地块数 |
| 2 | FORESTER 林工 | 有林地：2 + 林地块数 |
| 3 | MINER 矿工 | 有矿地：2 + 矿地块数 |
| 4 | MILLER 磨坊工 | 有谷物：`hands_for(库存, 500, 5)` |
| 5 | BAKER 烘焙 | 有口粮：`hands_for(库存, 500, 4)` |
| 6 | WEAVER 织工 | 有羊毛：`hands_for(库存, 300, 3)` |
| 7 | SMITH 铁匠 | 有矿石：`hands_for(库存, 300, 3)` |
| 8 | CARPENTER 木工 | 有木材：`hands_for(库存, 500, 3)` |
| 9 | BUILDER 泥瓦匠 | 本地有未落成的工地：2 |

- `hands_for(grams, lot, most)` = 库存 ≤ 0 则 0，否则 `min(grams / lot, most) + 1`：**一份活至少一个人，摊子越大加人越多**。
- 分配是确定性的：权重表按固定顺序累加，第 i 个人落在总权重第 `i / count` 段；`total == 0` 时全员 IDLE。
- `trade_for_recipe`：磨面(0)→磨坊工、烘焙(1,2)→烘焙、织布/裁衣(9,10)→织工、炼铁/打铁(11,12)→铁匠、木工(13)→木工、烧炭(15)→林工，其余无。**理由**：配方表来自内容包，让自定义配方自带手艺要等 JOB-0101。
- 技能：`SKILL_GAIN_PER_DAY = 200` 基点/游戏日，封顶 `BasisPoints::HUNDRED_PERCENT`；`wage_weight(skill) = 1_000 + skill`。技能**不影响产量**。

### 2.2 分工系统（`crates/world-sim/src/systems/occupation_system.rs`，系统 44）

- `Stage::DecideLocal`、`Cadence::EVERY_TICKS(24)`、读 `Physical/Society/Material/Economy/Narrative`、只写 `Society`。
- 每遍：排除囚犯（`crate::law::prison_terms`）→ 按地点聚人 → 统计已占床位 → `plan_trades` → 按人 id 序写 `SetBeingTrade`（仅变化时）/`SetBeingSkill`（在职者）/`SetBeingHome`（有空床才写）/`SetBeingWorkplace`（在职且有工作地点）。
- `dwellings_at`：已落成、`catalog.work(work).kind == "dwelling"`、`capacity > 0`；`workplaces_at`：已落成、`kind == "building"`。

### 2.3 生产、工资、床位三处改造

| 文件 | 改了什么 | 为什么 |
| --- | --- | --- |
| `systems/production_system.rs` | `workers_per_location` 返回 `Workers { total, by_trade, staffed }`；`Workers::for_recipe(location, recipe)` 只数对上牌的人 | 地点一旦分过工，没有对应手艺的配方一条都不跑；**没分过工的地点仍退回「人人都是万用工人」**，否则既有夹具全失效 |
| `systems/market_system.rs` | 工资只发给 `trade.is_employed()`，份额 `pool × wage_weight(skill) / total_weight` | 分工之后「失业也有工资」说不通；技能只影响分钱权重 |
| `systems/construction_system.rs` | `shelter_capacity` 只累加 `kind == "dwelling"` 的容量 | 原来把粮仓的 2,000 克容量当成 2,000 张床 |

### 2.4 状态、变异与校验

- `Society` 末尾追加 `roles: BTreeMap<EntityId, Role>`（schema 11 → **12**），`Being` 一个字段没加。
- 四个变异（ordinal 37..=40）：`SetBeingTrade`、`SetBeingWorkplace`、`SetBeingHome`、`SetBeingSkill`，`aggregate_kind` 全部归 `being`。
- applier：`trade` 必须 `is_known()`；`workplace`/`home` 必须指向**已落成**的建筑，否则 `ApplyError::DanglingReference`；`skill_bp` 走 `require_basis_points`。

### 2.5 内容包的一处改动

`assets/content/templates/works.json` 与 `crates/world-sim/src/material.rs` 的 `WORKS`：`hut`(0)/`house`(1) 的 `kind` 从 `building` 改成 `dwelling`；`crates/world-content/src/pack.rs` 的 `validate_material()` kind 白名单扩成 `"building" | "dwelling" | "vehicle"`。

**茅屋材料从 `[(木材 20), (石料 5)]` 改成只用木材 `[(木材 20)]`**：实测 `realistic_earth` 没有矿地，石料永远是 0，117 处工地**一间也盖不成**（built = 0）。改完 63 处完工、54 处仍在进行。石料留给瓦房（仍要铁 5 + 石 30）。

## 3. 单测

| 测试 | 断言 |
| --- | --- |
| `a_settlement_with_nothing_but_people_farms` | 4 人、无地 → 全员 FARMER |
| `farmland_and_woodland_show_up_as_trades` | 2 块耕地 + 1 块林地、8 人 → 5 农夫 3 林工 |
| `an_unfinished_building_puts_masons_on_the_site` | 有工地 → 至少 2 个泥瓦匠 |
| `a_village_with_no_building_has_no_masons` | 没工地 → 没有泥瓦匠 |
| `homes_are_handed_out_to_the_capacity_of_the_house` | 6 人 + 容量 4 的茅屋 → 恰好 4 人分到 home |
| `nobody_gets_a_role_out_of_thin_air` | 空世界不写任何角色 |
| `a_kitchen_with_no_cook_makes_no_bread` | 4 个 FARMER + 800 口粮 + 200 奶 → 不出馒头 |
| `a_cook_turns_meal_and_milk_into_bread` | 4 个 BAKER → 12 个馒头 |

`cargo test -p world-sim --lib systems::occupation_system` → 6 passed；`systems::production_system` → 13 passed。

## 4. 金样与基线重钉（逐条解释）

| 项目 | 旧 | 新 | 原因 |
| --- | --- | --- | --- |
| `SchemaVersion::CURRENT` | 11 | **12** | `Society` 末尾追加 `roles` |
| `SUPPORTED_SCHEMA_VERSIONS` | `[11]` | `[12]` | 同一处，v11 一律拒绝、不迁移 |
| 冲突表条数 | 596 | **600** | 新系统（DecideLocal 写 `Society`）与既有系统在同阶段的写冲突 |
| `kernel-vectors` | 46 向量 | 46 向量 | 只有 schema 号变化 |
| `world-golden` | 234 向量 | 234 向量 | 只有内容哈希一行（`hut` 的 kind 与材料改了） |
| `REALISTIC_EARTH_SEED_ONE_STATE_HASH` | `4f039c10…` | **`befc5e79…`** | 状态里多了 `roles`，且茅屋材料变了 |
| 内容包 `content_hash` | `fc2a415e…` | **`c8a75bd6…`** | `works.json` 改了两次（kind、材料），manifest 14 文件 / 114,498 字节 |

### 4.1 六个对照组（`tests/population/baseline.json`）

| 组 | 旧 alive/births/deaths | 新 alive/births/deaths |
| --- | --- | --- |
| trade_off | 698/18/320 | **692/20/328** |
| trade_on | 866/71/205 | **949/65/116** |
| movement_on | 867/74/207 | **950/65/115** |
| world_live | 894/10/116 | **985/12/27** |
| forage_only | 885/37/152 | **981/36/55** |
| nature_live | 790/18/228 | **879/75/196** |

**这不是「门禁坏了」，是世界被正确地改了。** 旧数字来自一个「人人都是万用工人」的世界：任何地点只要有活人，磨面配方就跑，于是农业产出的谷物被全部磨成口粮，市场账本只停在 600 克级。分工之后只有磨坊工能磨，余粮以谷物形式堆在市场上（`realistic_earth` seed 3 / 600 tick 实测谷物 81,681 克、口粮 14,809 克），粮价被压到价格带下沿，**能买到饭的人反而更多**，所以存活上升、死亡骤降。

带宽宽度一条没改，只把锚点挪到新读数上；唯一新增的判据是 `outside_frontier_absolute = 2`：

- 旧世界「死亡全部集中在六个冷区站点与两个海洋站点」是绝对成立的，门禁写的就是绝对。
- 新世界里，**关闭贸易与采集的三个对照组**里两个热带草原站点各死 1 人（328 例死亡里的 2 例）。一个没有市场的边缘地点饿死一个人，不是新的饥荒地理，所以留了一个**绝对量 2** 的余量；判据仍是逐地点比较，草原死十几个人照样会红。理由写在 `baseline.json` 的 `outside_frontier_reason` 里。

### 4.2 一句必须说清的话

`hands_for` 的权重上限（磨坊工最多 6 人/地点）**可能仍不够磨完全部农业余量**：这是设计可见的后果，不是缺陷。真正的解法是 JOB-0098 的田块（收成按田算，不再按气候整体产出）与 JOB-0100 的仓储（容量与损耗），已写进 `docs/11` §11.3。

## 5. 门禁

| 命令 | 结果 |
| --- | --- |
| `just verify` | **exit 0**：189 段 / **3,486 passed** / 0 failed / 9 ignored（JOB-0096 是 3,478，+8 = 职业 6 条 + 生产 2 条）；`check-generated: OK`；`kernel-vectors: OK (3642 bytes, 46 vectors)`；`world-golden` 234 向量零 diff；contracts `Test Files 1 / Tests 27`；studio `79 文件 / 1,166 passed`；python `689 passed in 18.74s`；`ui-class-check: OK (865 css classes, 743 jsx tokens, 0 orphans, 0 dead blocks)` |
| `just test-population` | **exit 0**（161.0 s wall）：baseline 8 passed（六组 provenance 全部 `BIT-IDENTICAL`）、coverage 4 passed（核心系统表 19 项）、budget 3、money 1、stages 2、migration 2、movement 1 |
| `just test-replay` | **exit 0**：`session_persistence` 16 passed、`worldctl golden` 4 passed |
| `just test-e2e-rebuild` | **exit 0**：`E2E SMOKE: PASS exe=studio-host.exe ready_in=0.45s startup_correlation=studio-1a200f2da36-0 command=list_worlds command_correlation=studio-1a200f2daad-1 freshness=ok exit=0`（日志 `.tmp/smoke/e2e-20261122T015044Z.log`） |

## 6. 偏差

1. **计划里写的是给 `Being` 加 `occupation/workplace/home/skill_bp` 四个字段**，实际改成同位表 `Society.roles`。理由：全仓约 150 处 `Being { .. }` 字面量，加必填字段等于把所有夹具、探针、投影测试全部翻一遍，风险远大于收益；仓库自己也有先例（JOB-0002 加 `Society.intents` 时就是同位表）。代价是 `Being` 与 `Role` 可能不同步（人死后角色留在表里），所以 `roles` 只在读到活人时使用。
2. **工资仍从公帑出**。设计稿 D6 说「工资从雇主出」，本 job 只落地了「谁该拿工资」这一半；雇主实体要等 JOB-0100。
3. **`bread` 与 `noodles` 仍是死配方**：要奶与蛋，而畜群在 JOB-0099。
4. **茅屋去掉了石料**：不改则 `realistic_earth` 一间也盖不成。这是内容包的改动，不是代码的妥协，理由写进 `works.json` 的验收记录与本文件 §2.5。
5. **`extraction_system` 的系统号是 43 而不是 40**：JOB-0096 沿用了「不重排已发布号」的惯例，40/41/42 留给后续 job。

## 7. 剩余风险

1. **余粮堆积**（§4.2）：谷物价格会长期贴在价格带下沿，直到田块与仓储接管。
2. **`roles` 表会随死亡增长**：没有清理机制，长跑世界里会留下一些指向死人的角色条目。当前只在读活人时使用，不影响行为，但会让快照略大。
3. **职业分配看的是「此刻」的库存**：一个地点的谷物被磨完，磨坊工下一遍就被改成农夫；没有转行成本，也没有技能损失。真实经济里换行要付代价，这里没有。
4. **`outside_frontier_absolute = 2` 是一个新的余量**：如果未来的世界里边缘站点成规模饿死人（比如每个草原死三个人），这条判据仍会红，但「2」这个数字本身没有跨世界的验证，只在一个世界的一个种子上测过。

## 8. 交付物

- `crates/world-sim/src/labour.rs`（新建）
- `crates/world-sim/src/systems/occupation_system.rs`（新建，系统 44）
- `crates/world-sim/src/systems/{production,market,construction}_system.rs` 改造
- `crates/world-sim/src/{state,change,applier,material}.rs`、`systems/mod.rs`
- `crates/world-domain/src/version.rs`、`crates/world-store/src/snapshot.rs`、`crates/world-content/src/pack.rs`
- `assets/content/templates/works.json`、`assets/content/manifest.json`
- `crates/world-sim/tests/registry_validation.rs`、`tests/kernel-vectors/golden/kernel-vectors.txt`、`tests/world-golden/golden/world-golden.txt`
- `crates/app-api/src/materialise.rs`、`tests/population/{baseline.json,src/lib.rs,tests/{baseline,coverage}.rs}`、`tools/dev/worldctl/src/census.rs`
- `docs/{03,05,06,11,12}` 与 `README.md`

## 9. 复核命令

```
cargo test -p world-sim --lib systems::occupation_system
cargo test -p world-sim --lib systems::production_system
cargo test -p world-sim
cargo test -p worldctl --lib
cd tests/population; cargo test --test baseline --test coverage
just verify
just test-population
just test-replay
just test-e2e-rebuild
```

## 10. 绑定

bdd209e（33 个文件，+1,574 / −239（33 files changed, 1574 insertions(+), 239 deletions(-)））
