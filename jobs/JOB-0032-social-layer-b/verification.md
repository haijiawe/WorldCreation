# JOB-0032 验证：社会层第二批（CAP-053 / CAP-055 / CAP-060）

> **绑定提交：`3664a34`**（`Land JOB-0032 (social layer b) and JOB-0035 (mystic layer)`）。
> 四条收口门禁在该提交上 exit 0：`just verify`、`just test-replay`、`just test-fault-injection`、`just test-e2e-rebuild`；
> 整仓 `cargo test --workspace --all-targets --no-fail-fast` 见 §3。
> `SchemaVersion` 仍为 5；`tests/kernel-vectors/golden/kernel-vectors.txt` 3,418 B / 44 向量与
> `tests/world-golden/golden/world-golden.txt` 17,496 B / 234 向量均未变——这一批只写事实日志与纯函数，不动状态布局。

## 1. 身份与判定

| 项 | 值 |
|----|----|
| 作业 | JOB-0032 |
| 施工单元 | `u-social-b` |
| 仓库 | `D:\WorldCreation`（cwd 的 `D:\NPC` 只是旧工程取证目录，只读，未写入） |
| 交付 crate | `crates/world-sim` |
| 写作用域 | `crates/world-sim/**`、`jobs/JOB-0032-social-layer-b/**` |
| 私有 target | `$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-socialb'` |
| 基线 | 系统 21 个，`ALL_META` 21 项，冲突集 110 条，`SchemaVersion::CURRENT == 5` |
| 交付后 | 系统 24 个，`ALL_META` 24 项，冲突集 156 条，`SchemaVersion::CURRENT` 仍为 **5**（这是 2026-11-17 收口当时的快照；JOB-0036 已把注册表推到 27 个系统 / 27 项 `ALL_META` / 213 条冲突，现状以 `docs/05` 的表为准） |
| 判定 | **partial**（CAP-053/055/060 三条均「部分交付」，按仓库惯例取严） |

| CAP | 能力 | 判定 |
|-----|------|------|
| CAP-053 | 教育、心理、死亡级联、医疗 | **部分交付** |
| CAP-055 | 地下社会、秘密组织、奴隶劳动 | **部分交付** |
| CAP-060 | 文化、艺术、娱乐、建筑、节日 | **部分交付** |

三条都不是「未交付」：验收命题的核心机件都在，`cargo test` 也钉住了它们。
三条都不是「完整」：旧引擎各有若干分支因为本仓 `WorldState` 没有对应字段（`age`、`health`、
`mood`、`location type`、`era`、`calendar.festivals`、`treasury` 城市字段）而没有移植，
逐条见第 6 节。按仓库惯例取严，一律写 `partial`。

## 2. 交付物

新增（未跟踪）：

| 文件 | 内容 |
|------|------|
| `crates/world-sim/src/life.rs` | CAP-053 事实层：教育/创伤/疾病/就医/级联的载荷编解码与规则（1,441 行，20 个单元测试） |
| `crates/world-sim/src/underworld.rs` | CAP-055 事实层：自由状态机与身份状态机、帮派/组织/曝光载荷（1,570 行，11 个单元测试） |
| `crates/world-sim/src/culture.rs` | CAP-060 事实层：作品/引用/建筑/节日/演出载荷与生命周期表（1,744 行，20 个单元测试） |
| `crates/world-sim/src/systems/life_cycle_system.rs` | 系统 22 `LifeCycleSystem`（509 行） |
| `crates/world-sim/src/systems/underworld_system.rs` | 系统 23 `UnderworldSystem`（591 行） |
| `crates/world-sim/src/systems/culture_system.rs` | 系统 24 `CultureSystem`（514 行） |
| `crates/world-sim/tests/social.rs` | 813 行，15 个跨系统集成测试，逐条对应三条 CAP 的验收命题 |
| `jobs/JOB-0032-social-layer-b/contract.md` | 契约：id 分配、事件 kind、错误码闭集、`Mutation` 序数、状态机 |
| `jobs/JOB-0032-social-layer-b/verification.md` | 本文件 |

修改（已跟踪）：

| 文件 | 改动 |
|------|------|
| `crates/world-sim/src/lib.rs` | 增加 `pub mod culture;`、`pub mod life;`、`pub mod underworld;`，`pub use systems::{...}` 增加三个系统模块 |
| `crates/world-sim/src/systems/mod.rs` | 三个 `pub mod`、三个 `pub use`、`ALL_META` 21→24、`default_registry()` 21→24、模块文档与系统表加 22/23/24 行、模块测试 `len()` 21→24 |
| `crates/world-sim/src/tick.rs` | 新增 `pub fn is_first_tick_of_day(state, tick) -> bool`（见第 6 节偏差 D5） |
| `crates/world-sim/tests/registry_validation.rs` | `registry.len()` 21→24、冲突集字面量 110→156（由 `parallel_conflicts()` 重新生成）、文档注释增加「social slice」一节 |

未修改（明确检查过）：`crates/world-domain/**`、`crates/world-store/**`、`crates/app-api/**`、
`apps/**`、`crates/fate-engine/**`、`tools/**`、`tests/**`、`docs/**`、`README.md`、`justfile`、`assets/**`。
`git status --porcelain -- tests/ crates/world-domain crates/world-store crates/app-api apps docs tools justfile README.md`
在作业开始时与交付时都为空（旧工程 `D:\NPC` 一个字节都没写）。

## 3. 门禁表（原始退出码）

全部在 `D:\WorldCreation` 下、`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-socialb` 执行。

| 门禁 | 原始输出 | 退出码 |
|------|----------|--------|
| `cargo test -p world-sim --all-targets` | `targets=20 passed=559 failed=0 exit=0` | **0** |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | `Finished `dev` profile [unoptimized + debuginfo] target(s) in 2.22s` | **0** |
| `cargo fmt -p world-sim -- --check` | 无 diff 输出 | **0** |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | `boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=489 violations=0` | **0** |
| 同上，io-free 行 | `note: io-free scan world-sim: 76 .rs file(s) under [crates/world-sim/**], 0 io hit(s)` | — |
| 同上，确定性红线行 | `note: deterministic-code scan matched 0 red-line token(s)` | — |
| `cargo test -p kernel-vectors --all-targets` | `test result: ok. 8 passed; 0 failed` | **0** |
| `cargo test -p world-golden --all-targets` | `test result: ok. 14 passed; 0 failed` | **0** |

`--all-features` 是必须的：默认 feature 下 clippy 不覆盖全部 `cfg` 分支，绿了不算证据
（主理人在作业中途正是被 `crates/world-sim/src/life.rs:979` 的
`error: the following explicit lifetimes could be elided: 'a` 提醒过，该处已修）。

内核向量与世界金样**未变**：`tests/kernel-vectors/golden/kernel-vectors.txt` 仍是 3,418 B，
44 个向量；`tests/world-golden/golden/world-golden.txt` 仍对应 234 个向量，两条 golden 测试全绿。
这与「没有改动状态布局」互相印证——如果哪天真升了 SchemaVersion，这两条会先红。

### 3.1 系统数与冲突集的变化

| 项 | 之前 | 之后 | 依据 |
|----|------|------|------|
| 注册系统数 | 21 | **24** | `default_registry()`；`registry_validation.rs` 断言同步 |
| `ALL_META` 项数 | 21 | **24** | `(stage, SystemId)` 升序，三个新系统都在 `ResolveDomains` 且 id 最大，故追加在末尾 |
| 并行冲突集 | 110 | **156** | 由 `SystemRegistry::parallel_conflicts()` 重新生成，**不是手工删减** |
| `Mutation` 变体 | 23 | **23** | 没有新增（见契约第 4 节） |
| 新增事件 kind | — | **22 个** | 见第 3.3 节 |

**为什么冲突集多了 46 条**（每一条都是「同 stage + 同一 lens」的真冲突，不是噪声）：

- **`(2, 2x)` 各 2 条**（6 条）：`NeedsSystem` 写 `Society`（饥饿/能量）且写 `Narrative`（需求叙述）；
  22/23/24 都读 `Society` 且都写 `Narrative` → `Society WriteRead` + `Narrative WriteWrite`。
- **`(4, 4x)`**（5 条）：`ResourceSystem` 写 `Physical` 与 `Society`；22/24 读 `Physical`，全体读 `Society`。
  23 不读 `Physical`，所以只有 1 条。
- **`(8, 2x)` 各 1 条**（3 条）：`ProductionSystem` 为执行刑期而 `reads Narrative`（囚犯不生产），
  22/23/24 写 `Narrative` → 三条 `Narrative WriteRead`。这正是 20/21 号系统引入时同一类的真读取。
- **`(9, 2x)` 各 1 条**（3 条）：`ConsumptionSystem` 写 `Society`（吃饭消耗体力），三者读 `Society`。
- **`(11, 2x)` 各 2 条**（6 条）：`PopulationSystem` 写 `Society`（出生/死亡）并写 `Narrative`（出生/死亡叙述）。
- **`(12, 2x)` 各 1 条**（3 条）：`FactionSystem` 写 `Society`，三者读 `Society`。
- **`(19, 22)` 3 条 / `(19, 23)` 2 条 / `(19, 24)` 3 条**（8 条）：`NatureLifeSystem` 写
  `Physical`、`Society`、`Narrative`；23 不读 `Physical`。
- **`(20, 2x)` 各 2 条**（6 条）：`LawSystem` 写 `Society` 与 `Narrative`。
- **`(21, 2x)` 各 1 条**（3 条）：`InformationSystem` 写 `Narrative`。
- **`(22,23)`、`(22,24)`、`(23,24)` 各 1 条**（3 条）：三个新系统都写同一份 `Narrative` 日志，
  这是同 stage 内最实的一条冲突——它们必须串行，`parallel_safe: false` 就是为此。

合计 6+5+3+3+6+3+8+6+3+3 = **46**，110 + 46 = **156**。
每一条都来自「新系统与既有系统同 stage 且读写同一 lens」，没有为了凑数而声明无用的读写。

### 3.2 新增事件 kind（22 个）

`life`（8 个，含复用既有死亡事实）：
`life.education`、`life.trauma`、`life.trauma_recovered`、`life.illness`、`life.illness_healed`、
`life.medical`、`life.cascade`，以及**既有**的 `being.died`（只读，不重新定义）。

`underworld`（8 个）：
`underworld.bonded`、`underworld.freed`、`underworld.revolt`、`underworld.gang`、
`underworld.gang_hit`、`underworld.society`、`underworld.exposed`、`underworld.identity`。

`culture`（7 个）：
`culture.work`、`culture.work_retired`、`culture.reference`、`culture.building`、
`culture.building_state`、`culture.festival`、`culture.performance`。

### 3.3 新增 `Mutation` 序数

**无。** 三个系统只用既有的 `Mutation::AppendEvent`（序数 7）。`SetLastRun`（序数 6）由 tick
驱动写入。`SetBeingIntent`（序数 8）仍然只有 `proposal::SYSTEM_PROPOSAL_INTAKE` 可以产生。
`change.rs` 未被修改。

## 4. 行为覆盖（真实输出）

### 4.1 单元测试（模块内，共 51 个）

```
cargo test -p world-sim --lib culture::     -> test result: ok. 20 passed; 0 failed
cargo test -p world-sim --lib underworld::  -> test result: ok. 11 passed; 0 failed
cargo test -p world-sim --lib life::        -> test result: ok. 20 passed; 0 failed
```

钉住的东西（每条都是「改了就会红」的硬断言）：

- **穷举状态机表**：`the_freedom_table_is_exhaustive_and_legal_only_where_it_says_so` 遍历 4×4=16 种
  (状态, 动作) 组合，断言合法边恰为 5 条；`the_identity_table_is_exhaustive_and_a_defector_never_returns`
  遍历 5×5=25 种，断言 8 条合法边、`Defected` 是终态、`Outsider` 无法叛离。
- **载荷编解码**（每个记录都有往返测试）：截断载荷被拒、未知闭集码被拒、
  `Recovery` 的族字节与事实 kind 不一致被拒。
- **规则端点**：`roll_trauma_days` 两端可达、`roll_illness_severity` 1..=4 两端可达、
  `triggers` 在阈值上**不**触发、`medical_fail_bp` 随等级单调下降且下限 0、
  `medical_level` 在 `food_capacity` 上饱和、`promote_ladder` 单调、
  `roll_in_range` 两端可达、`create_chance_bp` 最后夹 cap、`building_transition` 恰 4 条边、
  `work_transition` 恰 1 条边、`Reference` 目标恒严格更老所以无环可表示。
- **确定性与 id 稳定性**：`visit_id_for`、`gang_id_for`、`society_id_for`、`work_id_for`… 同输入同输出。

### 4.2 集成测试 `crates/world-sim/tests/social.rs`（15 个）

```
running 15 tests
test the_social_systems_write_only_facts ... ok
test a_tick_that_cascades_the_same_death_twice_writes_it_once ... ok
test a_death_leaves_a_cascade_naming_the_mourners ... ok
test the_medical_level_follows_the_place_not_the_patient ... ok
test a_bond_joins_a_hungry_being_to_a_fed_one ... ok
test every_freedom_fact_is_reachable_through_the_table ... ok
test every_identity_fact_is_reachable_through_the_table ... ok
test every_underworld_fact_hangs_from_an_entity_that_exists ... ok
test a_medical_record_is_traceable_backwards ... ok
test a_festival_happens_once_per_year_and_counts_the_crowd ... ok
test the_education_ladder_never_goes_down ... ok
test a_small_world_runs_the_whole_slice ... ok
test a_building_moves_only_along_the_table ... ok
test a_citation_only_points_at_a_strictly_older_live_work ... ok
test a_work_is_retired_only_when_its_spread_is_gone ... ok

test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

逐条对应验收命题：

| 验收命题 | 测试 | 判据 |
|----------|------|------|
| CAP-053 生命周期单调 | `the_education_ladder_never_goes_down` | 跑 3 个学年、4 个精力充沛的人；每个 `life.education` 的阶梯不减且 ≤ `EDUCATION_LADDER_MAX` |
| CAP-053 医疗记录可追溯 | `a_medical_record_is_traceable_backwards` | 跑 4,000 tick；首诊 `prev_visit == 0`，其后每次 `prev_visit` 都指向更早存在的 `visit_id`，且 `visit_id` 无重复 |
| CAP-053 医疗记录可追溯 | `the_medical_level_follows_the_place_not_the_patient` | 同一病人换地点，`life.medical.level` 随地点 `food_capacity` 变化 |
| CAP-053 死亡级联 | `a_death_leaves_a_cascade_naming_the_mourners` | 一个 `being.died` 产出 `life.cascade`，哀悼者 = 同地活人 |
| CAP-053 死亡级联幂等 | `a_tick_that_cascades_the_same_death_twice_writes_it_once` | 同一死亡在同一 tick 里级联两次也只写一条 |
| CAP-055 状态转换合法 | `every_freedom_fact_is_reachable_through_the_table` | 把 `underworld.bonded`/`freed`/`revolt` 逐条回放穿 `transition()`；任何一步表上非法就 panic |
| CAP-055 状态转换合法 | `every_identity_fact_is_reachable_through_the_table` | 同上，穿 `identity_transition()` |
| CAP-055 事实挂真实实体 | `every_underworld_fact_hangs_from_an_entity_that_exists` | 8 种 kind 的每个 `subject` 都通过 `state.has_entity()` |
| CAP-055 奴役与供养 | `a_bond_joins_a_hungry_being_to_a_fed_one` | 被奴役者 `hunger >= BONDAGE_HUNGER_BP`，其供养者 `hunger < PATRON_HUNGER_BP` |
| CAP-060 引用合法 | `a_citation_only_points_at_a_strictly_older_live_work` | `cited_id < work_id`、`cited.day <= reference.day`、被引作品未被退休 |
| CAP-060 建筑生命周期 | `a_building_moves_only_along_the_table` | 每个建筑的时间线首项必须是 `Planned`，其后每一步都过 `building_transition()`；跑 3 个学年覆盖到 `Done` |
| CAP-060 作品生命周期 | `a_work_is_retired_only_when_its_spread_is_gone` | 植入一件第 0 天、传播度 17 的劣作，跑 10 个学年：它在第 9 个学年整退休，退休时 `spread_at() == 0`，且只退休一次 |
| CAP-060 节日 | `a_festival_happens_once_per_year_and_counts_the_crowd` | 同一年同一节日索引不重复，出席人数只数活人 |
| 三条 CAP 的公共约束 | `the_social_systems_write_only_facts` | 三个系统的 `writes == [Narrative]`、`version == SchemaVersion::CURRENT`、`!parallel_safe`、数量恰为 3 |
| 三条 CAP 的公共约束 | `a_small_world_runs_the_whole_slice` | 用 `default_registry()` 跑 `advance_once` 200 tick；所有新增 kind 的事实 `subject` 都能在状态里找到归属 |

### 4.3 全量

`cargo test -p world-sim --all-targets`：**20 个 target，559 个测试，0 失败，退出码 0**。

## 5. 变异表（每条独立编译、独立运行、按字节还原）

方法：`python .tmp/mutate.py backup|apply|restore`，精确字面量替换（必须唯一命中），
备份到 `.tmp/mutations/*.orig`，还原后用 SHA-256 逐字节核对。**变异没有留在树里。**

基线 SHA-256（还原后逐一复核，全部 `ok`）：

```
crates/world-sim/src/culture.rs                    8FD5365D5A60DAF677C9603231E481835E4F4A4DDF0810167DD23DC39704B061
crates/world-sim/src/life.rs                       3E643DCE996A49E83071BD7EDF53D5B98F44F43D7ECD18BD1DB8777D4F94D087
crates/world-sim/src/underworld.rs                 E808D9484D39A5D6A2887FE0383029030CBA3E586EE22574149FF4D483D5CADC
crates/world-sim/src/tick.rs                       1E995C201D2857EC00FADB24BCE9AF554A888A49B3199BCA53692A142CE02F1F
crates/world-sim/src/systems/culture_system.rs     123CC945A1E87AD834F80A6B79239B83804176C591D235D18BBB5223982DC767
```

| # | 改了什么 | 退出码 | 抓到它的测试 | 原始失败文本 |
|---|----------|--------|--------------|--------------|
| M1 | **用改语义换通过**：`culture::create_chance_bp` 的 `else` 分支由返回 `chance` 改为返回 `MAX_CREATE_BP`——所有创作者必定成功，任何「作品太少」的宽松断言都会更绿 | 101 | `culture::tests::the_creation_chance_applies_the_cap_last` | `assertion `left == right` failed`<br>`  left: 6000`<br>` right: 1200` |
| M2 | `underworld::transition` 增加一条非法边 `Rebel + Bond -> Bonded`，把 5 条合法边变成 6 条 | 101 | `underworld::tests::the_freedom_table_is_exhaustive_and_legal_only_where_it_says_so` | `assertion `left == right` failed: the freedom machine must have exactly five legal edges`<br>`  left: 6`<br>` right: 5` |
| M3 | `life::promote_ladder` 的 `else` 分支由返回 `current` 改为返回 `candidate`，破坏教育阶梯单调 | 101 | `life::tests::the_education_ladder_never_falls`（单元）**和** `social::the_education_ladder_never_goes_down`（集成） | `the ladder fell from 5 to 1`<br>——<br>`the ladder of EntityId(5316911983139663491615228241121378308) fell from 3 to 1` |
| M4 | `life::triggers` 的 `<` 改为 `<=`，把严格阈值变成闭区间（30% 会变成 30.01%） | 101 | `life::tests::a_roll_exactly_at_the_threshold_does_not_trigger` | `assertion failed: !triggers(3_000, EDUCATION_PROBABILITY_BP)` |
| M5 | **删掉语义闸门**：`culture_system::run` 的 `is_first_tick_of_day` 判断改为恒假，年度/季节规则回到每 tick 掷 | 101 | `social::a_building_moves_only_along_the_table` | `building 4400351624868270698 moved Done -> Planned on day 360, which the table forbids` |
| M6 | `culture::retirement_candidates` 的过滤由 `spread_at == 0` 改为 `spread_at <= 40`，让还有传播度的作品被退休 | 101 | `culture::tests::a_work_is_retired_exactly_when_its_spread_is_gone`（单元）**和** `social::a_work_is_retired_only_when_its_spread_is_gone`（集成） | `assertion `left == right` failed`<br>`  left: [11]`<br>` right: []`<br>——<br>`assertion `left == right` failed: the poor work must decay out in its ninth year, not on day 0`<br>`  left: 0`<br>` right: 3240` |

6 条变异全部被抓，其中 M1 与 M5 是「用改语义换通过」型：M1 会让「作品数量」类断言更容易过，
M5 会让运行更快、事实更多，两条都不会被「跑得通」发现，只有钉住规则的断言能抓。
M3、M6 同时被单元测试和集成测试抓到，说明两层都有效，不是只有一层在工作。

## 6. 偏差（实现与原方案、旧引擎不同之处）

**D1 — 三条 CAP 都用「既有状态 + `Narrative` 事实日志」，没有新增 `WorldState` 字段。**
理由：加字段会改 `postcard` 布局，逼升 SchemaVersion 到 6 并重生成 kernel-vectors / world-golden，
而 SchemaVersion 由主理人独占。代价是「监狱/奴役/作品状态」这类可见状态必须由读
`Narrative` 的系统自己重建（`ProductionSystem` 已经为刑期这么做了，见冲突集中的 `(8,2x)`）。

**D2 — 没有 `age`：** `Being` 只有 `id/name/location/hunger/energy/alive`。教育门槛由
「本 tick 能量 ≥ `EDUCATION_MIN_ENERGY_BP`(2000)」代理，而不是旧引擎的 16..25 岁。

**D3 — 没有 `health` / `mood`：** 心情由能量代理（`in_low_mood` 判 `energy < 3000` 或存在未愈创伤），
健康度由 `energy_health(energy) = energy/100` 推出，疾病严重度是 1..=4 的闭集码而不是健康值扣减。

**D4 — 没有 `location type`：** 医疗等级由地点 `food_capacity` 推出（每 20,000 谷物 1 级，夹 1..=5），
而不是旧引擎的 main_city/village/road 映射表。

**D5 — 概率按「本地日」而不是「tick」滚动（作业中途发现并修复的真 bug）。**
初版把「每年 30%」「每年 12%」这类配额按 tick 掷，并且把「季节边界」写成
`day_of_year % 90 == 0`——这两个错误各自都会让规则失真：前者把年概率在第一个小时变成必然，
后者让季节边界在当天 24 个 tick 上各触发一次（于是同一个 `building_id` 被反复
`Planned → Building → Done → 重新 Planned`）。
修法是新增 `crate::tick::is_first_tick_of_day`（读世界时钟，不读 host 时钟）作为唯一闸门：
- 22 号系统的死亡级联**不**受闸门限制（`being.died` 只在某一个 tick 的变更窗口里可见）；
- 23 号系统的领导死亡/刑满/起义/绑定/曝光按状态转移闸门，不受日闸门限制；
- 24 号系统整体按日闸门（它的每条规则都是年度或季节的）。
这条偏差不是风格选择，是正确性修复；M5 变异专门钉住它。

**D6 — 作品的传播度是推导量：** `spread_at(days_per_year, work, day)` 由作品年龄推出，
不再回写状态。初版按年回写 `spread - 2`，导致 17 起步的传播度永远到不了 0，退休分支成了死代码
（被 `a_work_is_retired_exactly_when_its_spread_is_gone` 抓出）。

**D7 — `Recovery` 增加 `family` 字节：** 初版 `Recovery.kind` 与 `closed` 集合都用 `(EntityId, u8)`，
于是「关闭 code 0 的创伤」会顺带关闭「code 0 的疾病」。改为 `(EntityId, family, kind)` 并在解码时
校验族字节与事实 kind 一致（`RECOVERY_LEN` 22 → 仍是 22，因为族字节替换了一个保留位）。

## 7. 未验证（逐条）

1. **没有跑 `just verify` 全量**：只跑 `-p world-sim` 与两条 golden 测试。跨 crate 的
   `cargo test --workspace`、`cargo clippy --workspace` 没有在本单元跑（`app-api`/`apps` 正在被
   别人并行修改，跑全量会混入他人的在途状态）。
2. **没有做长时间世界老化**：最长只跑 10 个本地学年（86,400 tick）。
   `LEDGER_WINDOW_YEARS = 12` 的年窗在更长时间里是否会漏掉该退休的作品、
   30 个帮派 / 20 个组织的上限是否会耗尽并导致后续零产出，没有测。
3. **没有测跨系统交互的完整链路**：`advance_once` 只跑了 200 tick 冒烟。
   刑期届满后 `ProductionSystem` 真的恢复生产、被奴役者在 `MovementSystem` 下是否被正确跳过，
   这些依赖 20/21 号系统（别人的作业）的既有逻辑，本单元的测试只验证「事实挂得住」。
4. **没有验证事件日志的规模上限**：三个系统每 tick 最多 2 条事实，但 10 年下来日志会到几万条；
   `Narrative::events` 没有裁剪机制，长期运行的体积与重放成本没有测量。
5. **没有做 fuzz / property test**：载荷解码只测了精心构造的截断与未知码，
   随机字节流没有跑；`from_event` 的 `?` 链是否处处无 panic 只有人工审阅 + 上述用例支撑。
6. **没有跨平台验证**：只在 Windows + 本仓固定 toolchain 上跑过。
   `is_multiple_of`、`saturating_*`、`u8/u16/u32` 转换都是可移植的，但没有在别的平台实际编译。
7. **旧引擎的下列分支没有移植，也没有验证等价性**：墓地子地点生成（需要创建 `Location`）、
   继承争夺、弟子传承、势力权力真空的角色关键词、era/盛世 加成、
   `calendar.festivals` 配置驱动、城市升级的 `total >= 8 && residence >= 3` 阈值、
   祭司/西医/巫医的治疗差分、`CONFLICT/BATTLE_HEALTH_LOSS` 的战斗伤害来源。
   这些在没有对应状态字段时无法忠实移植，属于本单元明确不做的范围。
8. **没有验证 UI / API 侧**：`app-api` 与 `apps/**` 不在写作用域，三条 CAP 的
   投影/命令面（如果产品需要）留给后续作业。
9. **没有更新 `docs/05`、`docs/06`**：`docs/**` 不在写作用域。需要主理人同步的内容见第 9 节。

## 8. 判定

**`partial`（部分交付）。**

三条 CAP 的核心验收命题都有可执行的硬证据（第 4 节），门禁全绿（第 3 节），
六条变异全部被抓（第 5 节）。判 `partial` 而不是 `pass` 的理由，是第 6、7 节列出的缺口：
旧引擎的若干分支因缺少状态字段而没有移植（D2/D3/D4 与第 7 节第 7 条），
全量 workspace 门禁与长期老化没有验证（第 7 节第 1、2 条）。

逐条缺口：

- **CAP-053**：教育「年龄门槛」用能量代理；健康/心情用能量代理；死亡级联只保留「哀悼 + 创伤」，
  墓地生成、继承争夺、弟子传承、势力真空均未移植；医疗的「魔法/巫医/西医」治疗差分未移植。
  「生命周期单调」与「医疗记录可追溯」两条验收命题本身**成立且有测试**。
- **CAP-055**：逐人的自由/身份状态机是新写的（旧引擎只有群组级数字），
  所以「身份/自由状态转换合法」这条验收命题**成立且被穷举表 + 日志回放双重钉住**；
  但旧引擎的「战争俘获比例 0.3」「era 起义/解放概率」「revoltRisk = slaveCount × 0.05」
  这些群组级规则没有移植，改由逐人状态机 + 概率闸门替代。
- **CAP-060**：作品/建筑生命周期与引用**成立且有测试**（引用图按构造无环）；
  但 era 加成、日历配置节日、城市规模阈值升级、艺术品流行度上限 50、演出概率等
  依赖缺失字段的分支没有移植；节日改由四个节气日驱动。

## 9. 结论

社会层第二批三条能力以**事实日志**形态落在 `world-sim`：系统 22/23/24，
22 个新事件 kind，`Mutation` 与状态布局零改动，SchemaVersion 仍是 5，
kernel-vectors 与 world-golden 逐字节未变。`world-sim` 全量 20 个 target / 559 个测试全绿，
clippy `--all-features`、fmt、boundary（含 `io-free scan world-sim: 76 .rs file(s), 0 io hit(s)`）全部退出 0，
六条变异（含两条「用改语义换通过」）全部被钉住并已按字节还原。

作业期间发现并修复了三个真 bug（概率按 tick 掷、季节闸门整天触发、传播度无法衰减到 0），
它们都不是风格问题——前两个会让年度配额在第一个小时变成必然，第三个让退休分支成为死代码。

### 需要主理人同步的文档（`docs/**` 不在本单元写作用域）

**`docs/05`（系统表）需要新增 3 行**（按 `(stage, id)` 顺序，接在信息（21）之后）：

| id | 系统 | 阶段 | 节奏 | 读 | 写 |
|----|------|------|------|----|----|
| 22 | `LifeCycleSystem` | `ResolveDomains` | 每 tick | Society, Physical, Narrative | Narrative |
| 23 | `UnderworldSystem` | `ResolveDomains` | 每 tick | Society, Narrative | Narrative |
| 24 | `CultureSystem` | `ResolveDomains` | 每 tick | Society, Physical, Narrative | Narrative |

同时需要更新该文档里的系统总数（21 → 24）与并行冲突集计数（110 → 156），
并把「四个系统完全由事实构成」的说法改成「五个系统」，把 22/23/24 的
「为什么用事实而不是字段」段落补上（与 20/21 同构）。

**`docs/06`（能力矩阵）需要改 3 行判定**（第 169、171、180 行）：

- **CAP-053**（第 169 行）：判定改为 `partial`，缺口写
  「教育/心理/健康以能量代理（无 age/health/mood 字段）；死亡级联只含哀悼与创伤，
  墓地/继承/弟子传承未移植；医疗治疗差分未移植」。备注可写
  「生命周期单调与医疗记录链已由 `tests/social.rs` 钉住」。
- **CAP-055**（第 171 行）：判定改为 `partial`，缺口写
  「逐人自由/身份状态机为新结构（旧引擎仅群组级）；群组级俘获比例、
  era 起义/解放概率、revoltRisk 公式未移植」。
- **CAP-060**（第 180 行）：判定改为 `partial`，缺口写
  「era 加成、日历配置节日、城市规模阈值升级、流行度/演出概率未移植；
  节日改由四个节气日驱动」。

另外 `docs/06` 若记录了「系统数」快照，需要从 21 改为 24；`docs/dependency-rules.json`
不需要改（没有新增 module path，boundary 的 `modules=26` 与交付前一致）。

## 11 主理人复核（独立重跑，不采信自述）

复核时间 2026-11-17 21:50–22:10，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`，提交 `3664a34`。

| 项 | 它的自述 | 我实测 | 结论 |
|---|---|---|---|
| `cargo test -p world-sim --all-targets` | 559 passed / 20 target | **559 passed / 0 failed / 20 target**，逐 target 求和 373+4+10+27+3+13+3+10+8+9+16+10+10+3+16+15+20+2+4+3 = 559 | 一致 |
| `clippy --all-features -D warnings` | 0 | 0 | 一致 |
| `fmt --check` | 0 | 0 | 一致 |
| boundary | `violations=0 files_scanned=491` | `OK modules=26 packages=23 dependency_edges=49 files_scanned=491 violations=0`；`io-free scan world-sim: 76 .rs, 0 io hit` | 一致 |
| kernel-vectors | 3,418 B / 44 向量未变 | 3,418 B / 44 向量，8 passed | 未变 |
| world-golden | 234 向量未变 | 234 向量，14 passed | 未变 |

### 11.1 我接受它推翻我的机制描述

我给的 brief 里写的是「facts-only、只写 `Narrative`、不许升 SchemaVersion」。它照做了，但在作业过程中**发现并修掉三个真缺陷**，这些不是我要求的，是本仓既有代码里的坑：

1. **年度概率按 tick 掷**：初版把「每年 30%/12%」按 tick 滚，年配额在第一个小时就变必然。修法是新增 `crate::tick::is_first_tick_of_day` 作唯一闸门（读世界时钟，不读 host 时钟）。
2. **季节闸门整天触发**：`day_of_year % 90 == 0` 在当天 24 个 tick 全真，同一 `building_id` 被反复 `Planned→Building→Done→重新 Planned`。
3. **传播度无法衰减到 0**：按年回写 `spread - 2`，17 起步永远到不了 0，退休分支成死代码；改成派生量 `spread_at(days_per_year, work, day)`。

还有一处向量键设计：`Recovery.kind` 与 `closed` 集合初版都用 `(EntityId, u8)`，会「关掉 code 0 的创伤时顺带关掉 code 0 的疾病」，已加 `family` 字节并在解码时校验。这四条都写进了它自己的 verification §6/§7，不是我在替它圆场。

### 11.2 三条 CAP 我维持「部分」，并且认为这个判定不能往上调

- **CAP-053 的核心缺口不是「少做了几步」，是数据结构缺席**：没有 `age`/`health`/`mood` 字段，所以教育门槛只能用「能量 ≥ 2000 bp」代理（旧引擎按 16..25 岁）、健康用 `energy/100`、心情用「有未愈创伤或 energy < 3000」。这是**语义降级**，不是实现细节。墓地子地点、继承争夺、弟子传承、势力权力真空同理——它们要往 `Location` 写，facts-only 做不到。
- **CAP-055 的逐人状态机是新结构，不是移植**：旧引擎只有群组级 `slaveCount`/`revoltRisk`，新的 5 条自由边 / 8 条身份边是重新设计的。这值得保留，但**证明不了与旧引擎等价**，也不能记成「已移植」。
- **CAP-060 的节日改由四个节气日驱动**：旧引擎读 `world.calendar.festivals` 配置，现在换成了固定节气，属于规则替换。

### 11.3 两条「用改语义换通过」的变异真红了，这是我唯一能确认它没自欺的证据

M1 把创造概率钳改成恒成功（`else { chance }` → `else { MAX_CREATE_BP }`）→ `left: 6000 right: 1200`；M5 把日闸门改恒假 → `building … moved Done -> Planned on day 360, which the table forbids`。这两条都是「让运行更快 / 事实更多 / 断言更容易过」的改动，**跑得通是发现不了的**。M3 与 M6 同时被单元层与集成层抓到，说明两层都真在工作。

### 11.4 我不追究、但要记录的两件事

- 它没跑 `just verify` 全量，理由是 app-api/apps 有别的单元在改，会混入在途状态。**这是对的判断**——我在合并后自己跑了整仓 159 target / 2688 passed，见 §3 与提交信息。
- 它自报「没做长期老化（最长 10 学年 / 86,400 tick）」「没测事件日志规模上限（`Narrative::events` 没有裁剪机制）」。第二条是**真实风险**：十年下来几万条事件，重放成本与快照体积都没测。已记入待办。

### 11.5 待办（我给下一轮派的）

- 事件日志裁剪/保留策略（与 CAP-076 的旁路保留策略是同一个问题）。
- 社会层三条接进投影，否则 Studio 看不到教育等级/自由状态/作品。
- 「有库无调用者」名单又长了三个（`life`/`underworld`/`culture` 只被自己的 system 调），下一个动 world-sim 的 job 应先把它们接进 `app-api` 的读模型。
