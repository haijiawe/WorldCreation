# JOB-0018 — 自然层（CAP-030 … CAP-036）验证报告

| 项 | 值 |
| --- | --- |
| 判定 | **部分**（7 条 CAP 逐条判「部分」，见 §5；§4 D2：生产路径上自然层休眠） |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

施工单元：`u-nature`。契约见同目录 `contract.md`。本文件只记录**实测**结果：所有数字、退出码与失败文本都来自真实跑过的命令，
没有一条是推断。命令一律在 `D:\WorldCreation` 下执行，构建目录 `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-nature`。

---

## 1. 门禁表

| # | 门禁 | 命令 | 退出码 | 实测结果 |
| --- | --- | --- | --- | --- |
| 1 | 编译 | `cargo check -p world-sim --all-targets` | 0 | 0 error / 0 warning |
| 2 | 单元 + 集成测试（本单元范围） | `cargo test -p world-sim --all-targets` | 0 | **436 passed; 0 failed**（17 个 test target 全绿，逐项见 §1.1） |
| 3 | clippy | `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | 0 | 无 error、无 warning |
| 4 | fmt（本包） | `cargo fmt -p world-sim -- --check` | 0 | 无 diff |
| 5 | fmt（全仓） | `cargo fmt --all -- --check` | **1** | diff 全部落在 `crates/app-api/**`，**不是本单元的写作用域**（见 §5 偏差 D6） |
| 6 | 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `deterministic-code scan matched 0 red-line token(s)`；`io-free scan world-sim: 63 .rs file(s) … 0 io hit(s)`；UI 写世界状态 0 hit |
| 7 | 全仓测试 | `cargo test --workspace --all-targets` | 0 | 全绿；无 `could not compile`、无 `panicked at` |

> 门禁 6 的输出同时证明本单元没有引入任何 `std::time` / `rand` / 系统时钟调用：deterministic 扫描的红线 token 命中数为 0。

### 1.1 `cargo test -p world-sim --all-targets` 逐 target（实测）

| target | passed | 说明 |
| --- | --- | --- |
| `lib` | **283** | 其中 **93** 个是本单元 `crates/world-sim/src/nature/*.rs` 的单元测试 |
| `applier_validation` | 4 | 既有 |
| `chronicle` | 10 | 既有（并发单元在改，仍绿） |
| `cognition` | 27 | 既有 |
| `determinism` | 3 | 既有 |
| `economy` | 13 | 既有 |
| `events` | 3 | 既有 |
| **`nature`** | **9** | **本单元新建的集成测试** |
| `population` | 16 | 既有 |
| `proposals` | 10 | 既有 |
| `registry_validation` | 10 | 既有，本单元同步了系统数与冲突集 |
| `scheduling` | 3 | 既有 |
| `session_persistence` | 16 | 既有 |
| `society` | 20 | 既有（`the_stage_system_walks_a_big_world_up_the_ladder_and_never_back` 单测 ≈60s，改造前后同量级） |
| `systems_load_bearing` | 2 | 既有 |
| `tick_outcome` | 4 | 既有 |
| `trade` | 3 | 既有 |
| **合计** | **436** | 0 failed |

### 1.2 计数前后对比（本单元自己造成的增量）

| 计数项 | 改造前 | 改造后 | 增量 | 证据 |
| --- | --- | --- | --- | --- |
| `systems::ALL_META` 长度 / `default_registry()` 系统数 | 17 | **19** | +2 | `crates/world-sim/src/systems/mod.rs`（`ALL_META: [SystemMetaDescriptor; 19]`、模块内断言 `registry.len() == 19`） |
| `registry_validation::the_shipped_registry_has_no_parallel_safe_system` 的 `registry.len()` 断言 | 17 | **19** | +2 | `crates/world-sim/tests/registry_validation.rs` |
| 声明式 lens 冲突条数 | 51 | **67** | +16 | 同上，`assert_eq!(conflicts.len(), 67)`；17→19 后由真实 registry 打印生成，未手算 |
| `Mutation` 变体 / 最大 ordinal | 19 个 / 19 | **23 个 / 23** | +4 | `crates/world-sim/src/change.rs`（ordinal 20–23，旧 1–19 未漂移） |
| world-sim lib 测试数 | 190（不含 nature 模块） | **283** | +93 | 93 个 `#[test]` 分布见 §1.3 |
| world-sim 集成测试文件 | 16 | **17** | +1 | 新增 `crates/world-sim/tests/nature.rs` |
| 新事件 kind（`nature.*`） | 0 | **13** | +13 | `crates/world-sim/src/nature/mod.rs` |
| SchemaVersion | `CURRENT` | 未变 | 0 | `crates/world-domain/src/version.rs` 与 `world-store` 的 `SUPPORTED_SCHEMA_VERSIONS` 均未改；`WorldState` 字段未增删 |

> lib 的 283 与 190 之差**全部**来自本单元新增的 93 个 nature 单元测试；另有三个单元同期也在改 `world-sim`
> （chronicle / narrative / needs / population 系统与 `tests/chronicle.rs`、`tests/trade.rs`），它们对 lib 计数的贡献无法从本单元侧拆分，
> 因此上表只用「nature 模块自身的 93」作为本单元增量，不做整体归因。

### 1.3 新增测试分布（实测 `#[test]` 计数与行数）

| 文件 | 单元测试 | 行数 |
| --- | --- | --- |
| `crates/world-sim/src/nature/climate.rs` | 9 | 447 |
| `crates/world-sim/src/nature/ecology.rs` | 12 | 601 |
| `crates/world-sim/src/nature/environment.rs` | 9 | 366 |
| `crates/world-sim/src/nature/geography.rs` | 11 | 630 |
| `crates/world-sim/src/nature/hazard.rs` | 12 | 690 |
| `crates/world-sim/src/nature/individuals.rs` | 9 | 432 |
| `crates/world-sim/src/nature/mod.rs` | 0 | 245 |
| `crates/world-sim/src/nature/predation.rs` | 12 | 539 |
| `crates/world-sim/src/nature/race.rs` | 10 | 579 |
| `crates/world-sim/src/nature/resource_sync.rs` | 9 | 294 |
| `crates/world-sim/src/systems/nature_world_system.rs` | 0（经集成测试覆盖） | 406 |
| `crates/world-sim/src/systems/nature_life_system.rs` | 0（经集成测试覆盖） | 552 |
| `crates/world-sim/tests/nature.rs` | **9**（集成） | 725 |

### 1.4 集成测试清单（`crates/world-sim/tests/nature.rs`，9 个）

1. `the_layer_is_dormant_until_the_world_has_a_planet` — 关闭自然层的世界跑 48 tick 后，生物量/区域容量不变、`nature.*` 事件数为 0。
2. `predation_births_and_hybrids_only_move_mass_between_species` — CAP-032 守恒恒等式 `Σbiomass` 前后严格相等，且确有 `nature.herbivory` / `nature.predation` / `nature.species.born`。
3. `a_consumer_only_feeds_where_its_prey_lives` — CAP-033 栖息地门控（不同 region 的消费者不得跨栖息地取食）。
4. `a_region_never_starts_a_second_disaster_while_one_is_running` — CAP-034 生命周期：400 天内每日全量扫日志，start 前必无未关闭 streak，运行中灾害数 ≤ 区域数。
5. `the_land_recovers_only_after_a_quiet_month` — CAP-031 退化恢复：每条 `nature.environment.recover` 与其前最近一次 `nature.environment.degrade` 相隔 ≥ 30 游戏日。
6. `a_migration_is_recorded_with_both_endpoints_and_moves_exactly_that_many_beings` — CAP-035 可追溯：`count` 之和 == 实际 `SetBeingLocation` 数量，`to` ∈ 邻接区域，落地后的 being 确实在新 region。
7. `a_second_resource_sync_does_not_add_the_same_food_twice` — CAP-036 不双计：连续两次同步不叠加，且库存 ≤ 地点容量。
8. `a_replayed_disaster_start_does_not_open_a_second_streak` — CAP-034 幂等（读模型层）：直接向日志注入重复 start，fold 后仍是**第一条** streak（kind/magnitude/start_day/end_day 全不变）。
9. `two_worlds_with_the_same_seed_walk_the_same_nature_history` — 确定性：同 seed 两个世界跑 240 tick，`state_hash` 相等且 nature 事件 kind 序列相同。

---

## 2. 行为覆盖（真实常量，全部可在源码中 grep 到）

两个新系统（`parallel_safe = false`，均为串行）：

| id | 类型 | Stage | Cadence | reads | writes | 承担的 CAP |
| --- | --- | --- | --- | --- | --- | --- |
| 18 | `NatureWorldSystem` | `DerivePhysical`（此前 0 系统的 stage） | 1 tick（内部只在**日界**做重活） | Meta, Physical, Ecology, Narrative | Physical, Ecology, Narrative | 030 / 031 / 032(生长) / 034(启动) / 036 |
| 19 | `NatureLifeSystem` | `ResolveDomains` | 12 tick | Meta, Physical, Ecology, Society, Narrative | Physical, Ecology, Society, Narrative | 032(守恒/出生) / 033 / 034(关闭/瘟疫) / 035 |

### CAP-030 地质、地形、地理、领土

- 站点格 `SITE_GRID_WIDTH = 8`；`are_adjacent` 仅在**曼哈顿距离 = 1** 时为真（对角不算），自反不算。
- 海拔 `altitude = splitmix64(world_seed ^ site_counter) % 100`，6 个地形分带：Coastal ≤ 20、Plains ≤ 45、Forest ≤ 65、Mountains ≤ 80、Swamp ≤ 90、Volcanic > 90；低地或**邻接低地**的区域降级为 Coastal。
- 地形产能表 `TERRAIN_CAPACITY_GRAMS = [800, 1000, 700, 300, 400, 200]`（Coastal/Plains/Forest/Mountains/Swamp/Volcanic），`derived_capacity = base × output_bp / 10000` 写回 `Region.food_capacity`。
- 领土：`can_claim` 要求——势力存在且 kind = Faction、区域存在、区域未被他人占据、**无领地者可占任意区域 / 有领地者只能占与自己已有领地相邻的区域**；声明写 `nature.territory.claim`（payload = faction.raw + region.raw），`territorial_claims()` 后写覆盖前写。
- 资源边界不变量 `resource_boundary_violations()`：`Σ location.food_capacity ≤ region.food_capacity`，恰好等于**不**算违规。

### CAP-031 气候、天气、环境退化

- 10 种天气；4 季权重表每行精确求和 `10 000 bp`，并由「遍历 0..10 000 全部 roll、逐天气计数必须精确等于权重」的单元测试钉死。
- 极端天气概率 `[300, 200, 200, 350] bp`（春 3%、夏 2%、秋 2%、冬 3.5%/日）；极端种类受季节表约束（冬可雪、夏可旱，反之禁止）。
- 温度 `= SEASON_BASE_TEMPERATURE[season] + CLIMATE_TEMPERATURE_OFFSET[climate_code]`，15 个气候码；夏 > 春 > 秋 > 冬，冰盖（code 13）冬季 < 0。
- 退化：`0..=100`；极端天气日 `+5`；灾害 `+10 × 等级`；**30 游戏日无新增退化**后每日 `-2`；产出修正 `output_bp = 10 000 − degradation × 100`（下限 0）。

### CAP-032 生态系统：生物量、植物、能量、养分、个体、出生

- 账本 = `Ecology.biomass: BTreeMap<EntityId, Grams>`，全部数值为 `Grams`（无 f64 进 state）。
- 生产量增长 `GROWTH_PER_DAY_BP = 2 000`（即 20%/日），容量 `= region.food_capacity × 2 × output_bp/10 000`；增长被 headroom 夹紧，收敛到容量而不越过（实现里 `.max(1)` 保证远未填满时也能推进）。
- 出生：`BIRTH_MIN_BIOMASS = 400 g`、`BIRTH_FRACTION_BP = 2 500`，`birth_split` 返回 `(kept, child)` 且 `kept + child == parent` **精确成立**（单元测试对 `[0, 1, 3, 400, 401, 2 000, 1 000 001]` 逐点断言）。
- 能量传递：`transfer(prey, predator, amount)` 前后 `Σ` 严格相等；捕食/植食/出生/混血全部走这条路径，系统在每 pass 结束做**运行时守恒自检**（`before_total == after_total + added`，否则 `SystemError::InvalidChange`）。
- 个体：`individuals::observe(state, species) -> Vec<IndividualView>` 纯派生（≤ 8 个采样/物种，个体质量 10 g），**不写任何 state**，因此结构上不可能反写种群真源。

### CAP-033 捕食、兽群、生物行为、受伤

- 栖息地门控：`habitat = regions.keys().nth(species_counter % regions.len())`，`shares_habitat` 是捕食的**前置条件**。
- 捕食：基础命中 `3 500 bp`，夜间 `−700`、每追 1 小时 `+800`、兽群每头稀释 `150 bp`（上限 8 头）、猎物防御 `600 bp`、体型比影响命中；`herd_size = biomass / 1000 g` clamp 1..=8。
- 受伤：风险 `900 bp`、捕获时 `400 bp`、失败时 `150 bp`、每日自愈 `50 bp`、上限 `10 000`；`effective_health_bp = health − injury` 是**纯函数**，刻意不写 `health`（与旧工程 `creatureBehavior` 的注释一致）。
- 需求：`hunger` 由胃内容物（= 最近一次捕食事件的质量）派生，不回写 `Being.hunger`。

### CAP-034 灾害、灾变、瘟疫

- 6 种灾害，日概率 `[30, 50, 40, 200, 300, 5] bp`（0.3%–3%/日，日界只滚一次）；地形/季节/沿海三重门控（Volcano 需 erupts 地形、Flood 需 floods 地形 + 春夏、Typhoon 需沿海 + 夏秋、Tsunami 需沿海）。
- 等级 `1..=10`；时长 `10 日 × 等级`；恢复 `90 日`；`≥7` 记灾变、`≥5` 记编年史级；退化 `10 × 等级`。
- 幂等：启动前查 `has_active_disaster`（系统级闸门），启动后 `active_disasters()` 以 **oldest-first 状态机**折叠（重复 start 完全无效，`recovered` 回 idle）；对同一 region 同时至多 1 条运行中灾害。两层都有测试（M4 变异证明两层各自可证伪）。
- 瘟疫：持续 `6 日`，触发基础 `1 500 bp`、密度门槛 `20` 人/区域、感染 `2 500 bp`、扩散 `1 200 bp`、死亡倍率 `2 500 bp`。

### CAP-035 种族生态、迁徙、混血、文明等级

- 混血：`HYBRID_PROBABILITY_BP = 6 000` × `CROSS_RACE_FERTILITY_BP = 8 000` → 生效阈值 `4 800 bp`；要求两个**不同**物种、双方生物量 ≥ `300 g`、**同一栖息地**；子代各取双亲 `12.5%`（`HYBRID_SHARE_BP = 1 250`），父代与子代的生物量转移严格守恒；写 `nature.species.hybrid`（parent_a/parent_b/child/day），`hybrid_records()` 可回读。
- 迁徙：压力门槛 `4 000 bp`（按 `100 g/人` 的充足线计算缺水度），迁徙人数 clamp 到 `10..=100` 且不超过现有人口，目的地必须是**相邻区域**且容量 > 0；写 `nature.population.migration`（from/to/count/day），事件里的 count 必须等于同一 tick 实际 `SetBeingLocation` 的条数。
- 文明等级：由总生物量派生 6 档（`0/1 000/3 000/6 000/10 000/15 000 g` 分界），标签 `savage … transcendent`。

### CAP-036 生态资源同步与动物个体观察

- 同步比例 `2 500..8 000 bp`（按区域生产者生物量/容量比），濒危物种（< `100 g`）同步比例 0。
- 同步是**绝对目标**：`target = f(location.food_capacity, region 生产者生物量, output_bp)`，与当前库存无关；系统只在 `target > stock` 时抬升（floor），因此 `target(target(x)) == target(x)`，连续同步不叠加，也不会擦掉农业收成。
- 个体观察：`observe()` 派生 `IndividualView { id, species, region, mass, hunger_bp, health_bp, injury_bp, herd_size }` + `card_title()`，**只读**。

---

## 3. 变异表（每条都实跑出红灯，附原始失败文本）

方法：直接改实现 → `cargo test` → 记录**原始**输出 → 还原并 `touch` 时间戳 → 全量重跑门禁。
下表的行号是**变异当时**的位置（之后只做过 fmt 排版，函数内容未变）。

### M1 — CAP-030 领土邻接门控被拆掉

变异：`crates/world-sim/src/nature/geography.rs` `can_claim` 里 `if are_adjacent(*held, region) {` → `if true {`（任何势力都能占任何区域）。

```
failures:
thread 'nature::geography::tests::a_claim_records_the_faction_and_blocks_a_second_claim_until_it_is_adjacent' (19700) panicked at crates\world-sim\src\nature\geography.rs:604:9:
assertion failed: !can_claim(&state, faction, region(4))
failures:
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 281 filtered out; finished in 0.00s
```

### M2 — CAP-032 守恒被破坏（转移不再扣猎物）

变异：`crates/world-sim/src/nature/ecology.rs` `transfer` 的 `Grams::new(prey.get().saturating_sub(moved))` → `Grams::new(prey.get())`（凭空造质量）。

单元测试（原始）：

```
thread 'nature::ecology::tests::transfers_conserve_the_total_exactly' (6628) panicked at crates\world-sim\src\nature\ecology.rs:566:13:
assertion `left == right` failed: transfer of 50 from 500 to 100 lost mass
  left: 650
 right: 600
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 282 filtered out; finished in 0.00s
```

集成测试同时被运行期自检抓住（原始）：

```
thread 'predation_births_and_hybrids_only_move_mass_between_species' (16816) panicked at crates\world-sim\tests\nature.rs:208:39:
the system ran: InvalidChange { system: SystemId(19), detail: "births and hybrids added Grams(1123) but the ledger moved 4900 -> 4260 grams" }
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 7 filtered out; finished in 0.00s
```

### M3 — CAP-033 栖息地门控被拆掉

变异：`crates/world-sim/src/nature/ecology.rs` `shares_habitat` 直接返回 `true`。

```
failures:
thread 'nature::ecology::tests::an_empty_world_has_no_habitats' (32944) panicked at crates\world-sim\src\nature\ecology.rs:470:9:
assertion failed: !shares_habitat(&state, id(EntityKind::CreatureSpecies, 1),
thread 'nature::race::tests::hybrids_need_two_distinct_well_fed_species_in_one_habitat' (2732) panicked at crates\world-sim\src\nature\race.rs:442:9:
thread 'nature::predation::tests::a_predator_must_share_the_preys_habitat' (16596) panicked at crates\world-sim\src\nature\predation.rs:379:9:
thread 'nature::ecology::tests::habitat_is_stable_and_derived_from_the_counter' (33508) panicked at crates\world-sim\src\nature\ecology.rs:459:9:
assertion failed: !shares_habitat(&state, grain, id(EntityKind::CreatureSpecies, 2))
failures:
test result: FAILED. 0 passed; 4 failed; 0 ignored; 0 measured; 279 filtered out; finished in 0.00s
```

集成层（原始）：

```
thread 'a_consumer_only_feeds_where_its_prey_lives' (24976) panicked at crates\world-sim\tests\nature.rs:403:5:
CAP-033: a consumer whose habitat holds no prey must not feed across habitats
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 7 filtered out; finished in 0.00s
```

### M4 — CAP-034 灾害幂等被拆掉（重复 start 覆盖原 streak）

变异：`crates/world-sim/src/nature/hazard.rs` `active_disasters` 折叠时删掉 `&& !running.contains_key(&subject)`（后写覆盖前写）。

单元测试（原始）：

```
thread 'nature::hazard::tests::one_running_disaster_per_region_and_no_second_start' (18480) panicked at crates\world-sim\src\nature\hazard.rs:577:9:
assertion `left == right` failed
  left: 9
 right: 4
failures:
    nature::hazard::tests::one_running_disaster_per_region_and_no_second_start
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 282 filtered out; finished in 0.00s
```

集成层（原始，见 §4 D1 —— 这条集成测试是**为此变异补写**的）：

```
thread 'a_replayed_disaster_start_does_not_open_a_second_streak' (34568) panicked at crates\world-sim\tests\nature.rs:711:5:
assertion `left == right` failed: the first start owns the streak, a replay must not replace it
  left: Flood
 right: Earthquake
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 7 filtered out; finished in 0.00s
```

### M5 — CAP-036 资源同步从「绝对写」退化成「累加」

变异：`crates/world-sim/src/systems/nature_world_system.rs` 把 floor 语义
（`if target > stock { plan = target }`）改成累加并夹到容量（`plan = min(capacity, stock + target)`）。

```
thread 'a_second_resource_sync_does_not_add_the_same_food_twice' (8720) panicked at crates\world-sim\tests\nature.rs:623:5:
assertion `left == right` failed: CAP-036: two consecutive syncs must not stack (Grams(712) then \
         Grams(1000))
  left: Grams(1000)
 right: Grams(712)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 8 filtered out; finished in 0.00s
```

### M6 — CAP-035 迁徙记录失去可追溯性（目的地写成原地）

变异：`crates/world-sim/src/systems/nature_life_system.rs` 写 migration 事件时把 `destination` 换成 `region`。

```
thread 'a_migration_is_recorded_with_both_endpoints_and_moves_exactly_that_many_beings' (29356) panicked at crates\world-sim\tests\nature.rs:533:9:
assertion `left != right` failed: CAP-035: a migration must change region
  left: EntityId(10633823966279326983230456482242756609)
 right: EntityId(10633823966279326983230456482242756609)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 8 filtered out; finished in 0.00s
```

### 3.1 变异过程中暴露的两个真实问题（不是形式记录，是实际教训）

1. **第一版 CAP-036 测试放过了 M5**。最初断言 `third == second.max(target)`，但同步目标一旦把库存顶到接近容量，floor 与累加在**饱和点**上给出同一个值，变异因此漏网（实测 `ok. 1 passed`）。
   于是给测试加了「清空库存后连续两天同步必须完全相等」这一锐利断言，再跑同一变异才红（上面的原始文本即第二轮）。
   这说明「变异+门禁」不是形式：如果我不做变异，这条测试本来会是一条**假绿**。
2. **M4 一开始只有单元测试能抓到**。集成测试当时只验证「系统不会发出第二个 start」，而 M4 破坏的是「日志被重复写入时如何读回」——系统自己不会产生这种输入。
   为此新增 `a_replayed_disaster_start_does_not_open_a_second_streak`（直接向日志注入重复 start），M4 才在集成层也红。

---

## 4. 偏差与未验证（诚实清单）

**D1 判定标准：本单元把「不变量已实现且有门禁证据」与「旧工程子能力全部覆盖」分开看。**
7 条 CAP 在 `docs/06-feature-matrix.md` 里登记的不变量全部实现、全部有可证伪测试、全部被变异验证过；
但若按「旧工程子功能是否逐条搬完」来判定，7 条都**不是 100%**，理由见 §5 的逐条判定。宁可标「部分」，不留模糊。

**D2 生产路径上自然层目前是休眠的。**
闸门是 `Physical::primary_planet.is_some() && !regions.is_empty()`。全仓 `primary_planet` 的赋值点只有
`crates/world-sim/src/systems/calendar_system.rs`（`state.physical.primary_planet = Some(planet)` 的日历路径）、
`crates/world-sim/src/systems/trade_system.rs`（测试）与 `tests/performance/src/world.rs`（测试）。
`crates/app-api` / `crates/world-store` / `crates/world-gen` 的**产品路径没有任何地方给 `WorldState` 设 `primary_planet`**，
而这三个 crate 不在本单元写作用域内，我没有去改它们。后果：真实产品链路里自然层**不会运行**。
这是本单元最大的未完成项，必须由主理人决定由哪个单元补「world-gen 产物 → `WorldState.physical.primary_planet`」的适配。
（同样因此，除日历/贸易路径外，世界生成器造出的世界也需要这一步才看得见自然层。）

**D3 活动态从事件日志窗口派生，窗口外的事实会过期。**
灾害/瘟疫/退化/迁徙/混血/领土全部通过 `Nature.events` 反向折叠派生（这是「不改 `WorldState` 布局、不升 SchemaVersion」的代价）。
折叠只看最近 `EVENT_SCAN_WINDOW = 512` 条事件。若某区域发生灾害后在 512 条事件内既没有 recovered 也没有新事件，
该灾害会被当作「不存在」，可能被重复启动。窗口是常数级成本（满足性能门禁），但语义上是**有损**的。
未改 `WorldState` 的替代方案（在 `SystemState` 或新私有表里持久化）需要加字段 → 按用户约束「若必须改布局就停下来写进报告」，故未做。

**D4 灾害的人口损失只算了常量，没有杀人。**
`hazard::population_loss_bp`（`500 bp × 等级`，上限 `5 000 bp`）已实现并有单元测试，但系统**不写 `SetBeingAlive(false)`**：
死亡通道属于 `needs_system`，抢通道会破坏「死亡只在 needs 里发生」的既有约定。因此「灾害真的减员」这条**未验证、未接线**。

**D5 旧工程里若干子能力没搬（逐条见 §5）。**
包括：矿物/矿脉（`GeologyTerrainEngine` 的 `CITY_MINERAL_PROBABILITY = 0.15`、`MAX_MINERALS = 50`、`MINERAL_TYPES`）、
全球变暖趋势（`ClimateEngine` 的 `WARMING_PROBABILITY = 0.1/年`）、养分池（CAP-032 名称里的「养分」只体现为营养级能量传递，没有独立 nutrient 库存）、
兽潮/物种入侵（`EcologyCatastrophe` 的 `checkBeastTide` / `checkSpeciesInvasion`，`BEAST_TIDE_TRIGGER_PROBABILITY = 0.3`、`INVASION_TRIGGER_PROBABILITY = 0.12`）、
旧工程的行为状态机细分（`stress` / `loneliness`）、技术等级驱动的文明等级（本单元只用总生物量派生）、
兽卡 UI（`observe()` + `card_title()` 只在 world-sim 内可用，**没有接 app-api 的 projection wire**，因为 app-api 是禁写目录）。

**D6 `cargo fmt --all -- --check` 红，但不是我的文件。**
diff 全在 `crates/app-api/src/lib.rs`、`crates/app-api/src/narrative.rs`、`crates/app-api/src/workspace.rs`、`crates/app-api/tests/narrative.rs`——
那是另一个单元正在改的 app-api。我没有碰这些文件，也没有运行 `cargo fmt --all` 去「顺手修好」（那会改动禁写目录）。
本单元范围内 `cargo fmt -p world-sim -- --check` 为 0。

**D7 world-sim 有并发单元在改，格式化会波及他人文件。**
`cargo fmt -p world-sim` 格式化的是**整个包**，包括同期的 chronicle/narrative/needs/population 系统与 `tests/trade.rs`。
我在实现过程中跑过一次 `cargo fmt -p world-sim`（当时本包 check 为红），最后一次为新测试只对 `tests/nature.rs` 单独运行 `rustfmt`，
`cargo fmt -p world-sim -- --check` 的 exit 0 是在这之后测的。集成方合并时请以 `git diff` 复核，不要把别人正在写的格式化 diff 算进本单元。

**D8 天气/地形是派生值，不落 state。**
`altitude` / `terrain` / 当日天气都由 `splitmix64(world_seed ^ site_counter)` 或 tick RNG 流**现算**，不进快照。
好处是零 schema 影响；代价是「昨天的天气」无法从状态里查，只能从 `nature.weather.extreme` 事件日志看（且受 512 事件窗口限制）。

**D9 变异测试的还原坑（可复现性提醒）。**
`Copy-Item` 会保留源文件的旧 `LastWriteTime`，用它还原被变异的文件后 cargo 可能**复用变异过的 artifact**
（我第一次还原 `hazard.rs` 后就出现过「代码已还原、测试仍按变异行为失败」）。解决办法是还原后 `touch` 时间戳再全量重跑门禁；
§1 的 436 passed 是在所有还原文件都 `touch` 过后重跑得到的。

**D10 `EVENT_SCAN_WINDOW` 之外的另一种损失：`active_disasters` 只保留「最新一条未关闭 streak」。**
`active_disasters` 用 `BTreeMap<region, DisasterRecord>` 折叠，`into_values()` 返回；对同一区域历史上曾有多条 streak 时只可能有一条在跑，
因此不会丢活跃信息，但「历史灾害次数」需要读事件日志而不是这个函数。

---

## 5. 逐 CAP 判定（保守）

| CAP | 判定 | 已交付（有门禁证据的不变量） | 缺口（因此不能算「已交付」） |
| --- | --- | --- | --- |
| CAP-030 地质、地形、地理、领土 | **部分** | 站点格邻接、6 类地形派生、地形产能→区域容量、领土声明的邻接门控与可追溯、资源边界不变量 | **矿物/矿脉未实现**（旧工程 `GeologyTerrainEngine` 的核心产出之一）；没有「发现/勘探」流程 |
| CAP-031 气候、天气、环境退化 | **部分** | 四季天气权重表（精确到 bp 可证伪）、极端天气概率表、15 气候码温度、退化累积/恢复/产出修正 | **长期变暖趋势未实现**（`WARMING_PROBABILITY`）；天气不落状态（D8），历史只能读事件 |
| CAP-032 生态系统：生物量/植物/能量/养分/个体/出生 | **部分** | 生物量账本、生产量增长与容量夹紧、出生守恒、营养级转移守恒、个体纯派生读模型 | **「养分」没有独立库存**（只有营养级能量传递）；无分解者层级（`trophic_code` 仅 0/1/2） |
| CAP-033 捕食、兽群、生物行为、受伤 | **部分** | 栖息地门控、命中率（昼/夜/追逐/兽群稀释/防御）、受伤派生与自愈、hunger 由胃内容物派生 | **行为状态机未实现**（`stress` / `loneliness` 等只在旧工程有）；需求不回写 `Being`（设计上如此，但与「行为」子能力仍有距离） |
| CAP-034 灾害、灾变、瘟疫 | **部分** | 6 种灾害的概率/地形/季节门控、等级→时长/退化/编年史级、三相位生命周期、双层幂等、瘟疫启停 | **兽潮与物种入侵未实现**；人口损失常量已实现但**不实际减员**（D4） |
| CAP-035 种族生态、迁徙、混血、文明等级 | **部分** | 迁徙（压力+邻接门控，from/to/count 可追溯且与实际移动条数一致）、混血（同栖息地+双亲生物量转移守恒+可追溯）、文明等级派生 | **文明等级只由总生物量派生**，没有「升级/降级记录」与技术水平参与；种族层面的属性（aptitude 等）只有常量 `HYBRID_APTITUDE_BONUS_BP` 未被消费 |
| CAP-036 生态资源同步与动物个体观察 | **部分** | 绝对写同步（幂等、不双计、不超容量、不擦农业收成）、濒危物种不同步、个体观察读模型与兽卡标题 | **兽卡未接 app-api projection wire**（禁写目录）；游戏内没有可查询的「个体列表」入口 |

7 条 CAP 的**登记不变量**全部落地；「部分」的原因全部是旧工程子能力未搬迁或跨 crate 接线未做，不是不变量缺失。
每条缺口都写进了上表，没有用「已交付」掩盖。