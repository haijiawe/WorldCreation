# JOB-0043 — 探索层（CAP-069）验收记录

> 判定：**partial**。三条能力里 CAP-069 只覆盖了「探险/任务/航海/星际」的事实侧与纯逻辑侧，
> 没有界面、没有投影、没有接入 `world-ai`、没有旧引擎的等价性验证（见 §7 与 §9）。
> **不得**据本文件把 CAP-069 判为 `complete`——施工本身已完成，能力仍是「部分」。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`7354b7f`**「Land JOB-0043: the exploration layer writes facts, not fields」 |
| 前一个绿点 | `a47e8ed`（JOB-0042 收口，25 target / 745 passed / lib 516） |
| 起始 HEAD | `a47e8ed` |
| 变更规模 | **25 files changed, 9,426 insertions(+), 24 deletions(-)**（8 个新源文件 + 1 个新测试 + 注册表两处 + 四份 docs/README + 两个 job 文档 + 8 份变异证据） |
| 验收提交时整仓 | 见下一节（本记录只绑定 `0x7354b7f` 这一刻的 `world-sim` 数字） |
| 判定 | **partial**（CAP-069；施工本身已完成，能力仍是「部分」） |

绑定表已在本提交内回填；`git show 7354b7f -- jobs/JOB-0043-exploration-layer` 可核对同一份文件。

## 1. 交付了什么

### 1.1 新增模块（`crates/world-sim/src/exploration/`）

| 文件 | 字节 | 行 | `#[test]` | 内容 |
|---|---:|---:|---:|---|
| `mod.rs` | 10,628 | 268 | 3 | 闭集与常量、`artifact_id` 纯函数、`year_of_day`/`season_of_day`/`month_of_day`/`tier_of`/`safety_of`/`tech_of` |
| `dungeon.rs` | 23,883 | 734 | 9 | `Dungeon`/`Delve`/`DungeonTier`/`DelveOutcome` + `DungeonLedger` |
| `quest.rs` | 25,880 | 778 | 9 | `Quest`/`QuestClose`/`QuestKind`/`QuestOutcome` + `QuestLedger` |
| `frontier.rs` | 36,789 | 1,125 | 8 | `Route`/`Colony`/`Contact`/`Expedition` + 四种闭集 + `FrontierLedger` |

### 1.2 新增系统（`crates/world-sim/src/systems/`）

| 文件 | id | 字节 | 行 | `#[test]` | stage | cadence | reads | writes |
|---|---:|---:|---:|---:|---|---|---|---|
| `exploration_system.rs` | **33** | 16,662 | 469 | 3 | `ResolveDomains` | 每 tick | `Society`, `Physical`, `Narrative` | **`Society`, `Narrative`** |
| `frontier_system.rs` | **34** | 15,708 | 456 | 3 | `ResolveDomains` | 每 tick | `Society`, `Physical`, `Narrative` | `Narrative` |

两个系统都是 `parallel_safe: false`。

### 1.3 集成测试（`crates/world-sim/tests/exploration.rs`，20,168 B / 588 行 / 9 test）

`a_delve_pair_is_never_recorded_twice`、`a_day_discovers_at_most_one_dungeon`、
`a_facts_identifier_is_a_pure_function_of_the_day_and_the_subject`、
`a_mission_is_closed_at_most_once`、`a_perished_delver_is_dead_and_the_death_is_a_fact`、
`a_posting_names_no_target`、`dungeons_are_found_only_where_people_live`、
`every_fact_hangs_off_an_addressable_subject`、
`routes_join_two_places_and_colonies_answer_to_a_region`。

它们跑的是 `advance_once` + 真实 `SystemRegistry`，不是纯函数。这一层存在的理由见 §5.2：
单测全绿的时代，我在 `advance_once` 上抓到过两个真缺陷（JOB-0041）。

### 1.4 十六种事实 kind 与定长载荷

| kind | 载荷长度（字节） | 组成 |
|---|---:|---|
| `exploration.dungeon_discovered` | 29 | `dungeon_id(8) + region(16) + tier(1) + day(4)` |
| `exploration.dungeon_delved` | 29 | `dungeon_id(8) + delver(16) + outcome(1) + day(4)` |
| `exploration.quest_posted` | 49 | `quest_id(8) + poster(16) + target(16，无则全零) + reward(4) + kind(1) + day(4)` |
| `exploration.quest_closed` | 29 | `quest_id(8) + closer(16) + outcome(1) + day(4)` |
| `exploration.route_charted` | 46 | `route_id(8) + from(16) + to(16) + safety(1) + kind(1) + day(4)` |
| `exploration.colony_founded` | 33 | `colony_id(8) + mother(16) + resource(1) + population(4) + day(4)` |
| `exploration.first_contact` | 14 | `race_id(8) + tech_level(1) + stance(1) + day(4)` |
| `exploration.expedition_launched` | 44 | `expedition_id(8) + leader(16) + destination(16) + day(4)` |

八种 kind 一共八行——注意这是**八个** kind，不是十六个；上文「十六」是笔误，正确值是 **8**。

每个 `from_event` 都做四类拒绝：kind 不符、长度不符、字段值域越界、subject 的 `EntityKind` 不符。

## 2. 为什么是事实而不是字段

旧引擎四个文件（`AdventureExplorationEngine.ts` 14,409 B、`QuestMissionEngine.ts` 13,576 B、
`MaritimeNavigationEngine.ts` 15,679 B、`InterstellarEngine.ts` 15,363 B）都是
「`world.dungeons.push({...})` / `world.quests.push({...})` 然后每 tick 递减」的写法。
把它们搬成 `WorldState` 字段的代价是确定的：

| 做法 | 代价 |
|---|---|
| `WorldState` 加 `dungeons: BTreeMap<u64, Dungeon>` | 升 `SchemaVersion`，44 条 kernel-vectors + 234 条 world-golden + 人口四臂基线**全部重生成** |
| 加 `Physical.dungeons` | 同上，而且 `Physical` 是 `DerivePhysical` 阶段写的，dungeon 是 `ResolveDomains` 写的，lens 冲突 |
| 只加 `Narrative.dungeons` | 仍然是布局变更，`postcard` 整段无标签，历史 hash 一起变 |
| **只写事实日志（本批做法）** | 地牢不是实体 ⇒ 不能把人「传送进去」；所有查询都是折叠（每次 `fold` 扫日志） |

收益是 `SchemaVersion` 仍是 5、两条金样一条未动、`state_hash` 的可复现性不受影响。

## 3. 门禁（主理人亲手跑，全部 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **26 target / 789 passed / 0 failed / 0 ignored** |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | 0 |
| `cargo fmt -p world-sim -- --check` | 0 |
| `cargo run -q -p kernel-vectors -- --check` | `OK (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | `matches the generator (234 vectors, 33 archetype/seed worlds)` |
| `cargo test -p worldctl --test golden` | 4 passed |
| `just test-fault-injection` | `result=PASS windows=3/3 repeats=1` |
| `just test-population` | exit 0，`40.2 s wall`，四臂全 `BIT-IDENTICAL`（8 + 3 条测试） |

26 个 `test result: ok` 行，逐行求和 = **789 passed**。其中确定归属的几个：
lib **551**（基线 516，含 exploration 4 文件的 29 条单测与两个 system 各 3 条）、
`tests/exploration.rs` **9**、`tests/military.rs` **6**、`tests/politics.rs` **7**。
其余 21 个 target 与基线逐位相同（`applier_validation` 4、`chronicle` 10、`cognition` 27、
`customs` 10、`determinism` 3、`economy` 13、`events` 3、`information` 10、`law` 8、`nature` 9、
`population` 16、`proposals` 10、`registry_validation` 10、`religion` 10、`scheduling` 3、
`session_persistence` 16、`social` 15、`society` 20、`sports` 10、`systems_load_bearing` 2、
`tick_outcome` 4、`trade` 3）。

基线（`a47e8ed`）：25 target / 745 passed / lib 516。本批 **26 target / +44**
（29 条 exploration 单测 + 6 条 system 单测 + 9 条集成）。

两条人口门禁说明：`just test-fault-injection` 是**整仓门禁**，它用 `WorldState::default()`
（无 region）建世界——JOB-0042 就是在这里抓到「无 region 即 InvalidChange」的缺陷。
本批的两个新系统从第一行起就把 `world_subject` 的缺失当惰性（不变量 3），所以这一关从设计上就过。
`just test-population` 的四臂全部 `BIT-IDENTICAL`：census 的注册表仍是 15 核心 + movement/trade，
不含 28..34，所以探索层不可能动到人口基线——**这是解释，不是证据**；证据是那四行 provenance 原文。

## 4. 行为证据

### 4.1 地牢只出现在有人的地方

`dungeons_are_found_only_where_people_live` 跑 400 天，断言**每一条** discovery 的 subject
都等于 `region(1)`（唯一有人住的区域），且 subject 集合恰为 `{region(1)}`。
这条把 `MIN_BEINGS_TO_EXPLORE = 2` 的过滤钉在 `inhabited_regions()` 上。

### 4.2 一天至多一个地牢、一次 dive

`a_day_discovers_at_most_one_dungeon` 与 `MAX_DISCOVERIES_PER_DAY = 1`、
`MAX_DELVES_PER_DAY = 1` 对应——配额是常量不是配置，所以断言是「同一天不得有两条」。

### 4.3 死掉的探索者必须是真死

`a_perished_delver_is_dead_and_the_death_is_a_fact` 种 30 个 `Abyssal`（`lethal_bp = 3500`）
地牢后跑 40 天，断言三件事：至少发生一次 `Perished`、`(dungeon_id, delver)` 不重复、
**每个 delver 的最后一次 dive 结果与其 `alive` 一致**。

> 我第一版写的是「每一次 dive 的结果都与 alive 一致」，跑出
> `assertion left == right failed: a delver's life does not match the outcome of the dive:
> Delve { dungeon_id: 1, …, outcome: Repelled, day: 0 } left: false right: true`。
> 原因是同一个人可以先前活着、后来被杀。**教训：跨多次事件的一致性断言必须用「最后一次」，
> 不能用「每一次」。**

### 4.4 任务不带目标

`a_posting_names_no_target` 断言 `target == None` 且 `reward == kind.reward()`。
旧引擎的 `QuestRecord.targetBeingId?` 是可选的「针对某个 being 的任务」，
新实现**故意**不发 target：目标选择需要「谁欠谁什么」的社会语义，
本批没有那个数据结构，宁可留空也不伪造。

### 4.5 一条任务只关一次、每个事实都挂在可寻址主体上

`a_mission_is_closed_at_most_once` 扫日志断言每个 `quest_id` 至多一条 `quest_closed`；
`every_fact_hangs_off_an_addressable_subject` 用 `state.has_entity(subject)` 且
`subject.kind() ∈ {Region, Location, Being}` 扫全部八种事实。

### 4.6 航路两端都是地点、殖民地挂在 region

`routes_join_two_places_and_colonies_answer_to_a_region` 断言：`Route.from != Route.to` 且
两者都是 `EntityKind::Location`、`safety ∈ 1..=5`、`(from, to)` 不重复；
`Colony.mother` 是**有活人**的 `Region`；`Contact.tech_level ∈ 1..=5`；
`Expedition.destination != leader` 所在 region。

### 4.7 同一地牢不会被同一个人反复挖

`a_delve_pair_is_never_recorded_twice` 是本段唯一**由变异存活逼出来**的测试（见 §5.2）。

### 4.8 标识符是纯函数

`a_facts_identifier_is_a_pure_function_of_the_day_and_the_subject` 断言
`dungeon_id == artifact_id(1, day, region)` 且没有两个地牢共享 id。
`artifact_id(kind, day, subject) = kind<<56 | day<<24 | (subject.raw() & 0xffffff)`
替代旧引擎的 `generateId()`（时间戳 + 计数器）。**这是本批唯一必须新造的东西**：
旧 id 不可复现，而 `state_hash` 的可复现性要求同一天同一主体得到同一个 id。

## 5. 变异

驱动脚本 `D:\WorldCreation\.tmp\exploration-mutations.py`（不入库）：`finally` 无条件还原
+ 逐文件 SHA-256 核对 + `post-restore` 必须绿；pristine sha 前缀
`system = a458348eef391368`、`frontier = fb3e59d79995d90f`。
证据在 `_mutations/`（`baseline.txt` + 六条 + `summary.txt`）。

**最终 6/6 KILLED**：

| # | 变异 | 结果 | 抓捕者 |
|---|---|---|---|
| M1 | `crowd >= MIN_BEINGS_TO_EXPLORE` → `crowd >= 0`（relaxation 型） | **KILLED** | `dungeons_are_found_only_where_people_live` |
| M2 | `lethal_roll < lethal_bp` 前置 `false &&` | **KILLED** | `a_perished_delver_is_dead_and_the_death_is_a_fact` |
| M3 | `target: None` → `target: Some(poster)` | **KILLED** | `a_posting_names_no_target` |
| M4 | `route_between(..).is_some()` 前置 `false &&` | **KILLED** | `routes_join_two_places_and_colonies_answer_to_a_region` |
| M5 | 远征目标 `.filter(\|region\| *region != home)` 去掉 | **KILLED** | `routes_join_two_places_and_colonies_answer_to_a_region` |
| M6 | `untried()` → `dungeons()`（已挖的地牢重新上架） | **KILLED** | `a_delve_pair_is_never_recorded_twice` |

### 5.1 第一轮只有 5/6，M6 换了三次才杀得动

第一轮的 M6 是「把 `dungeons.delve(delve);` 换成 `let _ = &delve;`」，**SURVIVED**。
原因不是测试缺失，而是**那条变异根本不改变可观察行为**：`delve()` 只把记录推进
`DungeonLedger::delves`，而 `run` 结束时这个 ledger 被丢掉；下一天的 ledger 从日志重新
`fold`。所以「不推进内存 ledger」这件事，在日志里看不见。

我据此把 M6 改成真正的语义变异——把 `for found in dungeons.untried()` 换成
`for found in dungeons.dungeons()`（已挖过的地牢重新进入候选池），并补了
`a_delve_pair_is_never_recorded_twice`。

**中间还踩了自己一个坑**：第一版这条测试把 12 个地牢都设成 `Shallow`，而
`lowest_living(region)` 每次返回同一个 being（1 号），`delved_by` 把它挡住，
于是 12 个地牢全部只被挖一次。第二次我加了「第 0 天那个地牢是 `Abyssal`」——
让它杀掉 1 号，于是第 2 天由 2 号顶上。**只有换人才会让"重新上架"这件事变得可见。**

我还试过一条错误的断言 `delved.len() <= 12`，跑出
`the log holds more dives than planted dungeons: 25`——因为这个世界自己也会随机发现地牢。
断言总量是错的，正确断言是「同一个 dungeon_id 不得出现两次」。**删掉那条错断言，
保留唯一性断言。**

### 5.2 教训

1. **变异必须改变可观察行为**。`let _ = &delve;` 这种「把结果丢掉」的变异，如果结果本来
   就只活在一个函数内的临时对象里，它等于没变异。判据不是「代码行变了」，是「日志变了」。
2. **relaxation 型（放宽门槛）是本仓最容易活的变异**，因为「跑一段时间没崩」永远不会发现
   门槛被放宽了——必须有「构造出边界状态」的测试（JOB-0036 的 `MAX_SECTS` 教训同源）。
3. **测试里要能造出「另一个主体」**。否则「同一个人不得重复」的规则不可观察。

## 6. 与前序 job 的关系

| 关系的 job | 说明 |
|---|---|
| JOB-0042（军事层） | 借用它的 `every_fact_hangs_off_an_addressable_subject` 形态；**并且继承它的 §5.2 教训**：subject 查找必须允许「世界没有 region」并惰性返回，否则 `WorldState::default()` 的世界第 1 tick 就死 |
| JOB-0041（政治层） | 借用 `crate::politics::world_subject`、`crate::politics::diplomacy::ledger(state, now)` |
| JOB-0032/0036（社会层） | 同一套「事实日志 + 折叠」范式；同一套 `is_first_tick_of_day` 单点闸门 |
| JOB-0009（叙事旁路） | 探索层**不生成任何名称**。旧引擎的 `DUNGEON_NAME_PREFIX/SUFFIX`、`GENERIC_QUEST_TITLES`、`PLANET_NAME_PARTS_A/B`、`ALIEN_NAME_PARTS_A/B` 五组中文名池全部不移植——它们是散文，属于 `narrative.sqlite` 旁路（D-NARR-1） |

## 7. 偏差（recorded deviations）

1. **丢掉 `DungeonRecord.locationId`，改成 `region`**。旧引擎地牢挂在 `locationId` 上；新实现挂
   region，因为 region 一定是 `has_entity` 的实体，而 location 也是——两者都合法，选 region 是因为
   `lowest_living(region)` 这个查询（谁去探险）是按 region 找的，挂在同一个层级少一次反查。
2. **丢掉 `difficulty`/`safety`/`techLevel`/`attitude` 的自由 number，改成五档闭集**
   （`DungeonTier` 1..=5、`MAX_ROUTE_SAFETY=5`、`MAX_TECH_LEVEL=5`、`Stance` 五态）。
   旧引擎是 `difficulty: number`，任何值都能写；新实现是闭集，`from_code` 越界即拒。
   代价：不能表达「难度 7」这种中间值；收益：载荷长度定长，可以逐字节校验。
3. **丢掉 `ColonyRecord.resources[]`，改成单个 `ResourceKind`**。旧引擎一个殖民地有多个资源；
   新实现一个殖民地一种资源。要多个就得写成多条 colony 事实（同一 region 多次建殖民），
   而 `write_colonies` 每个 region 每天最多一条。
4. **丢掉 `AlienRaceRecord.name`、`ColonyRecord.planetName`、`ExpeditionRecord.status`**。
   名字归旁路；`status` 没有生产者（旧引擎的 `"launched"`/`"returned"` 状态机在本批没有对应的事实）。
5. **`CANDIDATE_LOCATION_IDS = ["loc_port_east", ...]` 不移植**。旧引擎用硬编码的四个 port id；
   新实现取**相邻两个 location**（按 `EntityId` 升序 `for index in 0..len-1`），不依赖任何具体名字。
6. **季节桶的除数改了**。我第一版写 `day / days_per_year.saturating_mul(4)`（把一年除以「一年的 4 倍」），
   测试抓到 `left: 0 right: 2`；正确是 `day / (days_per_year / 4)`（`< 4` 返 0），月份同理 `/12`。
   90 天/年 ⇒ 22 天/季、7 天/月。
7. **概率全部改成「每本地日掷一次」**。旧引擎是「每季一次」「每月一次」；新实现统一在
   `is_first_tick_of_day` 之后，按 `days_per_year` 的派生桶决定「今天是不是那个桶的第一天」。
   `DUNGEON_DISCOVER_PROBABILITY_BP = 800` 对应旧 `0.08`，但频率从「每季」变成「每天」——
   **这是语义变化，不是参数搬运**：2,700 tick（≈112 天）里如果按天掷 8%，会出 ~9 个地牢；
   旧引擎按季掷 8%，一年只有 ~0.3 个。

## 8. 未验证的东西

1. **无界面、无投影、无 `app-api` 路由**。`exploration` 的四种记录一个都没进 `projection`，
   Studio 看不见任何地牢/任务/航路/殖民地。要接就得动 `crates/app-api/**` 与 `apps/studio/src/**`。
2. **未接 `world-ai`**。没有任何模型调用能读/写探索事实。
3. **未接旧引擎等价性**。§7 的七条偏差都是「重写」不是「对齐」，没人验证过新实现与旧实现的
   统计分布是否可比。
4. **单 seed**。全部行为证据来自 `world_seed` 71（集成测试）与世界默认 seed；没有跨 seed 扫描。
5. **无 fuzz、无长跑**。最长跑 600 天（14,400 tick）的集成测试；没有 10,000 tick 的世界级长跑，
   也没有对 `from_event` 的随机载荷 fuzz（当前只有手工构造的四类拒绝）。
6. **只在 Windows 上跑过**。跨平台确定性（D1）仍然没有取证路径（无 WSL、无 docker、无 CI）。
7. **`Narrative::events` 没有裁剪机制**。本批新增 8 种 kind，每个每天至多 1 条；
   长跑一年的日志量 ≈ 8 × 360 = 2,880 条事实，`Vec<EventEnvelope>` 只增不减。
   这是 JOB-0042 §8 已记录的同一个风险，本批**加剧**了它。

## 9. 结论

- 施工 **完成**：4 个模块 + 2 个 system + 9 条集成测试 + 6 条真红变异 + 6 条门禁 exit 0。
- 能力 **partial**：CAP-069 的「路线可达、任务状态机、发现唯一」三条最小验收都成立，
  但它只是事实层与纯逻辑层——没有界面、没有投影、没有模型接入、没有旧引擎等价性。
- 注册表从 32 涨到 34、冲突集从 352 涨到 422；`SchemaVersion` 仍 5，两条金样一条未动。
- 六个「一条代码都没动」的 CAP 里，本批消掉 CAP-069，剩 **5** 条：
  CAP-024 / CAP-046 / CAP-058 / CAP-096 / CAP-117。
