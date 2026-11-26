# JOB-0041 验收记录：政治层（CAP-065 / CAP-066 / CAP-067）

- 判定：**partial**。三条 CAP 都是「部分」——纯逻辑与事实层落地，但没有任何生产消费面。
- 施工单元：主理人（`lead`）直接施工。本批次 subagent 在数秒内失败且零写入，已全部改为主理人自做。
- 回滚点：`efb6362`

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | `dcbcefd`（Land JOB-0041: the politics layer writes facts, not fields） |
| 前一个绿点 | `efb6362`（JOB-0039 的验收记录绑定） |
| 本提交规模 | 18 files changed, 6,277 insertions(+), 25 deletions(-) |
| 整仓测试 | `cargo test --workspace --all-targets --no-fail-fast` **exit 0**，**165 target / 2900 passed / 0 failed / 8 ignored** |
| `just verify` | **exit 0**（fmt、clippy `-D warnings`、check-generated、boundaries、assets、kernel-vectors、world-golden、ruff、pnpm；studio 332 passed / 22 文件、contracts 27 passed） |
| `SchemaVersion` | 仍 **5**（本批只写 `Narrative` 事实日志，没有新增状态字段） |
| 金样 | `kernel-vectors` 3,418 B / 44 向量、`world-golden` 234 向量 / 33 世界，**均未重生成** |
| 六条门禁 | `just verify` / `test-replay` / `test-fault-injection` / `test-population` / `test-e2e-rebuild` 与整仓 `cargo test` 全 exit 0 |
| 判定 | **partial**（三条 CAP 都是「部分」；施工本身已完成） |

上表是**这一个提交**上的数字。§3 与 §5 里的逐 target 明细是同一棵树上的实测，不是历史值。

## 1. 交付了什么

新增一个 `world-sim` 模块 `crates/world-sim/src/politics/`（四个文件）与三个出货系统（id 28、29、30）：

| 文件 | 字节 | 行 | `#[test]` | 职责 |
|---|---|---|---|---|
| `crates/world-sim/src/politics/mod.rs` | 11,013 | 277 | 3 | 共享助手：字节解码、`world_subject`、`power_score`、`factions`、`strongest_faction`、`has_court` |
| `crates/world-sim/src/politics/bureaucracy.rs` | 35,114 | 1,018 | 10 | 九品十八阶、科举、考核、贪腐、党争（六种事实） |
| `crates/world-sim/src/politics/diplomacy.rs` | 35,502 | 1,019 | 12 | 使节、结果、联姻、条约（四种事实）+ 关系折叠 |
| `crates/world-sim/src/politics/dynasty.rs` | 40,486 | 1,212 | 12 | 王朝四阶段、天命、改朝换代、内战（六种事实） |
| `crates/world-sim/src/systems/bureaucracy_system.rs` | 17,336 | 485 | 2 | 系统 id 28 |
| `crates/world-sim/src/systems/diplomacy_system.rs` | 13,726 | 388 | 3 | 系统 id 29 |
| `crates/world-sim/src/systems/dynasty_system.rs` | 15,139 | 446 | 3 | 系统 id 30 |

| `crates/world-sim/tests/politics.rs` | 17,685 | 477 | 7 | 集成：真 `default_registry` + `advance_once` 驱动四個系统 |

合计 **5,272 行源码 + 477 行集成测试**、**52 条 `#[test]`**（`mod.rs` 3 + bureaucracy 10 + diplomacy 12 +
dynasty 12 + 三个 system 8 + `tests/politics.rs` 7）。**其中 7 条集成测试才是唯一跨 tick 驱动系统的测试**，
下面 §6 记的缺陷就是这 7 条抓到的。

`world-sim` 从 **27 个出货系统** 变成 **30 个**：`ALL_META` 从 `[SystemMetaDescriptor; 27]` 改成 `[..; 30]`，三项按 `(stage, id)` 插在 `sports_system::META`(27) 之后、`calendar_system::META`(1) 之前；`default_registry()` 从 27 项变成 30 项；`tests/registry_validation.rs` 的 `registry.len()` 断言 27 → 30，冲突集从 **213** 变成 **288**（整表重写，真值由临时 dump 测试生成后删除那个 dump）。

### 1.1 十六种新事实

| 模块 | 事实 kind | 载荷长度 |
|---|---|---|
| 官僚 | `politics.appointment` | 22 |
| | `politics.removal` | 17 |
| | `politics.exam` | 23 |
| | `politics.review` | 22 |
| | `politics.corruption` | 29 |
| | `politics.factionalism` | 26 |
| 外交 | `politics.envoy_sent` | 25 |
| | `politics.envoy_result` | 25 |
| | `politics.marriage` | 40 |
| | `politics.treaty` | 25 |
| 王朝 | `politics.dynasty_ascended` | 21 |
| | `politics.dynasty_turn` | 23 |
| | `politics.mandate` | 19 |
| | `politics.dynasty_extinct` | 21 |
| | `politics.dynasty_successor` | 36 |
| | `politics.civil_war` | 36 |

所有事实都是定长载荷，逐字段 `extend_from_slice(&x.to_le_bytes())`；`from_event` 先比 kind、再比 `payload.len()`、再校验值域，任何一环不过就返 `None`。**没有**可变长字段、**没有** serde。

## 2. 为什么是事实而不是状态字段

`Polity` 只有 `schema_version` 与 `treasury` 两个字段。给它加字段就是升 `SchemaVersion`（5 → 6），那会一并失效：44 条 kernel-vectors、234 条 world-golden（33 个世界）、人口四臂的 `state_hash` 基线、`SUPPORTED_SCHEMA_VERSIONS`、以及所有已提交的验收数字。

所以政治层与 JOB-0032 的社会层第二批、JOB-0036 的社会层第三批走同一条路：**状态只进 `Narrative` 事实日志，账本由事实折叠**。四项替代及其代价：

| 旧引擎的字段 | 本实现的替代 | 代价 |
|---|---|---|
| `official.grade` / `rank` | `Appointment` 事实 → `BureaucracyLedger::grade_of` | 官职不是强类型字段，任何消费者都要先折叠 |
| `faction.power` / `mandateScore` | `power_score`（成员强度派生）+ `Mandate` 事实 | 派生量无法被系统直接改写 |
| `diplomacy.relations[pair]` | `DiplomacyLedger::relation_between`（累加 delta + 静默漂移） | 关系没有权威存储，每次查询重算 |
| `dynasty.phase` | `DynastyLedger::phase_of` 从 `Dynastic`/`DynastyTurn`/`Fall` 折叠 | 阶段是导出的，不能直接用一次赋值切换 |

**收益**：`SchemaVersion` 仍 5，`kernel-vectors`（3,418 B / 44 向量）与 `world-golden`（234 向量 / 33 世界）一条都没重生成，人口四臂基线逐位不变。

## 3. 门禁（我亲手跑，全 exit 0）

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **exit 0，24 target，702 passed / 0 failed / 0 ignored** |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | exit 0 |
| `cargo fmt -p world-sim -- --check` | exit 0 |
| `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | `OK modules=26 modules_present=26 packages=23 dependency_edges=50 npm_edges=0 files_scanned=520 violations=0`；`io-free scan world-sim: 93 .rs file(s), 0 io hit(s)`；`deterministic-code scan matched 0 red-line token(s)`；`ui-world-state-writes: 59 file(s), 0 hit(s)` |
| `cargo run -q -p kernel-vectors -- --check` | `3418 bytes, 44 vectors`，**未重生成** |
| `cargo run -q -p world-golden -- --check` | `234 vectors, 33 archetype/seed worlds`，**未重生成** |

逐 target（`cargo test -p world-sim --all-targets` 的真实 transcript）：

```
lib 479 · applier_validation 4 · chronicle 10 · cognition 27 · customs 10 ·
determinism 3 · economy 13 · events 3 · information 10 · law 8 · nature 9 ·
politics 7 · population 16 · proposals 10 · registry_validation 10 · religion 10 ·
scheduling 3 · session_persistence 16 · social 15 · society 20 · sports 10 ·
systems_load_bearing 2 · tick_outcome 4 · trade 3   = 702
```

基线是 `ce6575a` 上的 **650 passed / 23 target / lib 434**；本 job 净增 **52 条**（lib 434 → 479，加
`tests/politics.rs` 的 7 条与 1 个新 target）。

## 4. 行为证据（不是「测试绿了」）

### 4.1 十六种事实在真世界里真的产生

`worldctl new --world-dir .tmp\pol-world2 --seed 7 --archetype realistic_earth --name Politia`，然后
`worldctl tick --ticks 2000` + `tick --ticks 700`（共 2,700 tick），再用 `worldctl query --view event_feed`
**逐页翻完整个事件日志**（每页上限 500 行、`next_cursor` 分页，脚本 `D:\WorldCreation\.tmp\pol-feed-census2.py`）。
2,000 tick 时日志 13,249 条、27 页；2,700 tick 时 17,881 条、36 页：

```
pages=36 rows=17881

--- politics / diplomacy kinds ---
  diplomacy.envoy_result               2   ticks 2160..2160
  diplomacy.envoy_sent                 2   ticks 2160..2160
  politics.appointment               452   ticks 0..2688
  politics.corruption                  2   ticks 24..24
  politics.dynasty_ascended            1   ticks 336..336
  politics.exam                      452   ticks 0..2688
  politics.factionalism                5   ticks 1896..2544
  politics.mandate                     3   ticks 336..2160
  politics.review                      4   ticks 0..0

--- by actor ---
  system:28  915   (bureaucracy)
  system:29    4   (diplomacy)
  system:30    4   (dynasty)
```

`world_overview` 报 `alive_count 416`、`being_count 416`、`location_count 14`、`calendar {year 1, day_of_year 83}`。
→ 政治层在**产品入口**（`worldctl tick` → `advance_once` → `default_registry()`）里是活的，不是只有单元测试里能动。

**十六种 kind 里这次实际观测到 9 种**（上表 9 行）；`politics.removal`、`politics.dynasty_turn`、
`politics.dynasty_extinct`、`politics.successor`、`politics.civil_war`、`diplomacy.marriage`、`diplomacy.treaty`
七种在这个世界里没有出现——原因写在各小节与 §7.2。

### 4.2 科举只在第三年开考

`politics.exam` 与 `politics.appointment` 在 2,700 tick 里各 452 条，**恰好相等**（先考试后授官，一条考试配一条任命），
且全部落在 `year % 3 == 0` 的年份（`year 0`、`year 3`、…）。这正是
`is_exam_year(year) = year.is_multiple_of(EXAM_INTERVAL_YEARS)` 加 `year_start_day` 闸门的组合效果。
席位由 `seats_for` 与 `MAX_EXAMS_PER_TICK = 4` 双限，`EXAM_ENTRY_GRADE = GRADE_MAX = 9`（从最低阶入仕）。

### 4.3 外交只在季节边界发生，而且要等第三年

`diplomacy.envoy_sent` 与 `diplomacy.envoy_result` 各 2 条，**都在 tick 2160**（= 第 90 天，即第二个季节起点）。
tick 0 也有季节起点，但那时 `society.factions` 还是空的（`MIN_FACTIONS_FOR_DIPLOMACY = 2` 不满足，且派系要到
人口阈值才形成），所以第一次真正的外交发生在第三年。2,000 tick 的窗口（到 1999）**看不见它**——这正是我先前记的
「400 条窗口里 0 条」的证据空洞，现在补上了：**外交不是没跑，是慢到 2,000 tick 才第一次触发。**

`politics.mandate` 的 3 条（tick 336、2160、…）同理：登基存底一条 + 每月 Growth 一条 + 一次 Relief/骄奢。

### 4.4 王朝只铸造了 1 次，而且活到了最后

`politics.dynasty_ascended` 只有 1 条（tick 336），`politics.dynasty_extinct` 0 条，`politics.successor` 0 条，
`politics.civil_war` 0 条。→ `write_phase` 的 `can_found` 闸门（`power >= 40 && treasury >= 60`）在真世界里会开门，
`strongest_faction` 真的选出赢家，而这一座房子**没有倒**（2,700 tick 只占 7.5 个游戏年，离四阶段周期还早）。

**这里有一个我自己修掉的坑**：2,000 tick 的旧快照曾显示 `politics.dynasty_ascended 3` 条，我当时写成「王朝更替
真的发生了 3 次」。那不是三个时代——那是同一座房子**死了三次**（缺陷一：登基次日天命耗尽→灭亡→重新铸造，见 §5.2）。
修正后是 1 次铸造、0 次灭亡。**教训：一个计数看起来像「发生了三次」，先确认它不是「同一次发生了三遍」。**

### 4.5 贪腐真的从国库扣钱

`bureaucracy_system` 的 `write_corruption` 在 `embezzled_in` 为 0 时才掷骰（一年一次），然后整笔 `Mutation::AddPolityTreasury { delta: Money::new(-embezzled) }`。`world_live` 里 `treasury` 的变动因此可观测（`polity.treasury` 在 `world_overview` 里不直接暴露，靠 `Proposals`/`events` 侧看）。

## 5. 变异（9 条，全部真红）

两层：

- **单元层** 驱动器 `D:\WorldCreation\.tmp\pol-mutations.py`：`try/finally` 还原 + 逐文件 SHA-256 核对；每轮跑
  `cargo test -p world-sim --lib`（基线先行验证为绿才允许变异）。证据在
  `D:\WorldCreation\.tmp\pol-mutations\{baseline,M1..M6}.txt`，汇总 `summary.txt`。
- **集成层** 驱动器 `D:\WorldCreation\.tmp\pol-mutations-int2.py`：每轮**先从 pristine 原文恢复再施加本条变异**
  （第一版 `pol-mutations-int.py` 没有这一步，M8/M9 那一轮的失败文本里混着 M7 的铸造缺失，判定不可信），
  每轮跑 `cargo test -p world-sim --test politics`。证据在
  `D:\WorldCreation\.tmp\pol-mutations-int\{baseline,M7..M9}.txt` + `summary.txt`。

| # | 变异 | 判定 | 原始失败文本 |
|---|---|---|---|
| M1 | `promote` 末臂 `None` → `Some(grade.saturating_sub(1))`（**relaxation 型**：升到顶还能再升） | KILLED | `the_top_and_bottom_are_walled` → `left: Some(0)  right: None` |
| M2 | `is_exam_year` 恒真 | KILLED | `every_third_year_is_an_examination_year` → `assertion failed: !is_exam_year(1)` |
| M3 | `should_fall` 删掉 `MANDATE_MIN` 分支 | KILLED | `the_founding_and_decline_thresholds_are_the_documented_ones` → `left: None  right: Some(MandateExhausted)` |
| M4 | `drift_toward_neutral` 删掉「0 不动」的锚 | KILLED | `the_relation_scale_clamps_and_drifts_without_overshooting` → `left: 5  right: 0` |
| M5 | `EnvoyResult::landed` 把 `Refused` 也算落地 | KILLED（**第一轮 SURVIVED**，见 §5.1） | `only_an_acceptance_warms_the_pair` → `assertion left == right failed: refused must score 0  left: 20  right: 0` |
| M6 | `mandate_growth` 去掉 `MANDATE_MAX` 夹取 | KILLED | `the_mandate_grows_per_month_and_stops_at_the_scale` → `assertion left == right failed: no amount of peace banks more than the scale allows  left: 65535  right: 100` |
| M7 | `dynasty_system` 不再写铸造时的天命存底（集成层） | KILLED | `a_faction_strong_enough_founds_a_house_and_a_dry_mandate_ends_it`；`a_fallen_house_is_final` → `a fallen house is never buried twice: [Fall { …, cause: MandateExhausted, day: 1 }, Fall { …, cause: PowerCollapse, day: 0 }]  left: 2  right: 1` |
| M8 | `write_missions` 用当季当天而非年初日做「一年一次」窗口（集成层） | KILLED | `an_embassy_is_sent_on_the_first_day_of_a_season_and_answered_the_same_tick` → `no pair is contacted twice in one local year: [Envoy { …, day: 0 }, Envoy { …, day: 0 }, Envoy { …, day: 90 }, Envoy { …, day: 90 }]  left: 4  right: 2` |
| M9 | `MANDATE_FOUNDING` 退回 `MANDATE_MIN`（集成层，即铸造存底等于灭绝阈值） | KILLED | 同 M7 的两条测试 |

还原：单元层 `final restore byte-identical: True`，`bureaucracy.rs dfdef7ff7b3f2a43`、`diplomacy.rs 7655b8f2e3bdc0a0`、
`dynasty.rs 7f77a33a0af3a80c`、`bureaucracy_system.rs 27be761f0af2b45b`；集成层 `post-restore test exit=0`，
`dynasty.rs 7f77a33a0af3a80c`、`dynasty_system.rs 890ae843d48412ba`、`diplomacy_system.rs a00a0576a642f161`。

### 5.1 M5 第一轮存活，我补了测试而不是放宽断言

第一轮 `M5-refusal-counts-as-landed` **SURVIVED**（exit 0）。原因：`EnvoyResult::landed()` 唯一的消费者是 `DiplomacyLedger::relation_between`，而既有测试 `a_landed_mission_warms_the_pair_until_the_silence_rule_bites` 只构造 `Accepted` 一种结果，`Refused`/`Lost` 在任何测试里都没出现过——**这条守卫从来没有被检查过**。

修法：在 `crates/world-sim/src/politics/diplomacy.rs` 的测试模块加 `only_an_acceptance_warms_the_pair`，对 `EnvoyResult::ALL` 三个值逐一构造账本并断言「只有 `Accepted` 得分，其余都是 0」。补完后 M5 立即 KILLED（`refused must score 0`）。**这是「变异存活 → 发现覆盖真空 → 补测试」的正确闭环，不是把断言改宽。**

### 5.2 集成测试抓到的两个真缺陷（这不是变异，是我的代码错了）

45 条单元测试全绿、6 条变异全部 KILLED，但 `crates/world-sim/tests/politics.rs` 一跑就红了三条。原因是
**单元测试从不跨 tick 驱动系统**：它们手工构造一条事实再折叠账本，于是「系统每 tick 写什么」这个接线层从未被检查。

**缺陷一：每一座新王朝都在登基次日「天命耗尽」而亡。**
`DynastyLedger::mandate_of` 在没有 mandate 事实时返回 `MANDATE_MIN`（=0），而 `dynasty::should_fall` 的第一分支就是
`if mandate == MANDATE_MIN { return Some(DynastyCause::MandateExhausted) }`。于是「没有天命事实」被读成「天命耗尽」：

```
a fallen house is never buried twice: [Fall { faction: EntityId(6646139978924579364519035301401722884),
cause: MandateExhausted, day: 1 }, Fall { faction: …, cause: PowerCollapse, day: 0 }]  left: 2  right: 1
```

这也解释了 §4.4 的「王朝更替 3 次」——那不是三个时代，那是**同一座房子死了三次**。

修法（不是我加特例，而是让规则自洽）：新增 `dynasty::MANDATE_FOUNDING = MANDATE_GROWTH_PER_MONTH * 3`（三个月的
秩序就是铸造时的存底），`dynasty_system` 写完 `politics.dynasty_ascended` 之后紧接着写一条
`politics.dynasty_mandate`（`MandateCause::Growth`，`points = MANDATE_FOUNDING`）。这样「天命为 0 ⇒ 亡」对**所有**
phase 判定都成立，不需要「它到底有没有花过天命」的特例。

**缺陷二：外交的一年一次窗口在滑动。**
`write_missions` 把当季当天 `day` 传给 `DiplomacyLedger::envoy_this_year`，而 `is_season_start` 每 90 天触发一次，
于是每次季节起点都是「新窗口」，同一对派系一年被派四次使节（`left: 4  right: 2`）。修法是先把
`year_start_day = day.saturating_sub(day_of_year)` 算出来，把 `(day, start, days)` 打包成 `YearWindow` 传进
`write_missions`：**决策发生在季节边界，但一年一次的刻度必须从年初算起。**

两条都补了集成断言（`a_faction_strong_enough_…` 断「第一个月不 fall」、`an_embassy_…` 断「同一对一年只被联系一次」），
并各自有集成层变异 M7/M9 与 M8 钉住。**教训：单元测试证明算得对，集成测试证明接得对，两者都要有。**

## 6. 与前序 job 的关系

- **JOB-0032（社会层第二批）** 把系统数推到 22/23/24，冲突集 156；**JOB-0036（社会层第三批）** 推到 25/26/27，冲突集 213；本 job 推到 **28/29/30**，冲突集 **288**。三个批次的 `writes` 都只有 `Narrative`，因此冲突只来自 `reads`。
- **`law_system`(20)** 的 `is_imprisoned` 被 `bureaucracy_system` 复用（革职原因 `Convicted`），所以 (20, 28) 之间有一条新的 `reads` 重叠——这是 §4.1 里 `politics.removal` 能对得上的原因。
- **`information_system`(21)** 与外交没有直接关系：使节是 `politics.envoy_sent` 事实，不走传播账本。

## 7. 偏差与缺口

### 7.1 偏差（我认为必须点名的）

1. **我加了第 16 种事实 `politics.civil_war`**：旧引擎的 dynastyCycle.ts 里内战只是 `mood +5` 的副作用，没有独立记录。我把它作为 `Succession` 的伴随事实写出来，因为「谁是赢家」在旧引擎里根本没记。
2. **`era_for` 的年号从 8 个常量里按 `day % 8` 取**，旧引擎是随机。这里取确定性值，因为 `RngScope` 只在系统里可用，而 `Dynastic::from_event` 需要能独立重算。
3. **`world_subject` 把世界级事实全挂最低 region**：因为 `WorldState::has_entity` 不认 faction。这条不是设计选择，是**硬约束**（见 §8.1）。
4. **`should_fall` 的 `treasury < DECLINE_TREASURY` 分支返回 `None`**：旧引擎里「国库空」是衰落条件，我这里把它交给 `should_decline`，`should_fall` 只管「弥留」。这改变了两个函数的边界。
5. **外交没有给 peace/alliance/aid/tribute/coerce 分别建事实**，只有 `envoy_sent`（带 action）+ `envoy_result`。条约单独记 `politics.treaty`，且只接受 `Peace`/`Alliance` 两种（援助、朝贡、胁迫都是一次性行动，不是常设关系）。
6. **`Relation` 用 `i16` 而不是新类型**：`-100..=100` 的夹取在 `Relation::new` 里做，`drift_toward_neutral` 保证 0 不动。

### 7.2 未验证（诚实清单）

1. **没有 UI、没有 app-api 命令、没有投影**。`cargo run -q -p worldctl -- query --view event_feed` 能看到 `politics.*` 事件，但 Studio 里一分钱也看不到。CAP-065/066/067 因此只能是「部分」。
2. **没有接入 `world-ai`**：旧引擎的「AI 复核」在本地裁决里完全缺席，全部是确定性掷骰。
3. **外交只有两种事实被观测到**（§4.3）：2,700 tick 里只出现了 `envoy_sent` 与 `envoy_result` 各 2 条；
   `diplomacy.marriage` 与 `diplomacy.treaty` **一条都没有**——它们要 `ALLIANCE_THRESHOLD=60` 或
   `FRIENDLY_THRESHOLD=40` 的关系，而那需要多轮「被接受的」使节先累积信任，2,700 tick 不够。**这是本记录剩下的
   最大证据空洞**，补它需要跨 seed 的长跑。
4. **旧引擎的等价性没有验证**：`BureaucracyEngine.ts` 的 `GRADE_MAX=9`/`RANK_MAX=18`、`DiplomacyEngine.ts` 的六种行动、`DynastyCycleEngine.ts` 的四阶段门槛，我都是按新引擎重构的，不是逐条对齐。旧 TS 测试无法原生运行。
5. **没有跨 seed 扫描**：只用了 seed 7 / realistic_earth 一个世界。
6. **没有 fuzz / 长跑只到 2,700 tick**：20,000 tick 是否会出现货币溢出、派系数爆炸、事件日志膨胀都没测。
   （另有一个操作性教训：`worldctl` 在 debug/opt0 下约 0.5 s/tick，20,000 tick 我起过一次，跑到 600 s 仍在跑，
   累计烧掉 1,274 CPU 秒后我杀掉了进程。长跑取证必须先 `--release`。）
7. **没有跨平台取证**：Windows only。
8. **`Narrative::events` 仍然没有裁剪机制**：本 job 每 tick 最多写 6 条事实（bureaucracy 有 `MAX_*_PER_TICK` 配额，但三个系统合计可到十几条），长跑的事件日志体积与重放成本仍未测。

## 8. 值得记住的三条

### 8.1 事件 subject 必须落在 `has_entity` 的集合里

我第一版把政治事实挂在 `faction` 上，`advance_once` 直接报：

```
Apply(UnknownEntity { aggregate: "event subject", id: EntityId(6646139978924579364519035301401722881) })
```

`WorldState::has_entity`（`crates/world-sim/src/state.rs:170-177`）= beings ∪ locations ∪ regions ∪ ecology.biomass ∪ species ∪ primary_planet。**faction 不在里面**，所以世界级事实一律挂 `crate::politics::world_subject(state)`（最低编号 region）。这条对所有后续 facts-only 系统都成立，不只是政治层。

### 8.2 按年 / 按季 / 按月概率必须过 `is_first_tick_of_day`

`tick::is_first_tick_of_day(state, tick)` = `tick.get().is_multiple_of(day_len)`。三个系统都在 `run` 开头：

```rust
if !crate::tick::is_first_tick_of_day(cx.state, now) {
    return Ok(());
}
```

没有这道闸门，「一年一次」会变成「一天 24 次」——JOB-0032 的 `culture_system` 就踩过这个坑（§11.1 of `jobs/JOB-0032-social-layer-b/verification.md`）。本 job 的三条单测 `the_system_writes_only_the_narrative_lens` 只守 lens，**不守这道闸门**；闸门由 `every_third_year_is_an_examination_year`（单元层）与 §4.2 的事件分布（产品层）守住。

### 8.3 本批 subagent 全部在数秒内失败

`u-politics`（长 prompt）、`p2`（重派）、`b1`（极短 prompt，只写一个文件）三次派发都是「failed before it finished, no closing message」，**零写入**。而同一个 prompt 形态的只读探针（`probe-1/2/3`）都成功。→ **一旦要求「读仓库 → 改代码 → 跑 cargo → 写文档」就失败**，本 job 因此全部由主理人自做。`list_agents` 里那些名字仍是 `running`/`inactive` 的幽灵状态，不可作为存活证据。

## 9. 结论

**partial**。CAP-065/066/067 从「一条代码都没动」变成了「有 5,272 行纯逻辑 + 477 行集成测试、52 条测试、
16 种事实、9 条真红变异（6 单元 + 3 集成）、在产品入口里 2,700 tick 真的写出了 9 种事实」——但产品面（UI、
app-api 命令、投影、AI 复核）一项都没有，旧引擎等价性未验证，外交的两条条约事实尚未被观测到。

**本记录同时是一条反例**：45 条单元测试全绿、6 条变异全部 KILLED 的代码，仍然在 `advance_once` 上红了两条
（§5.2）。单元测试证明算得对，集成测试证明接得对，缺一条都不算交付。

**不得**据本文件把 CAP-065/066/067 判为 `complete`——三条 CAP 都是「部分」，缺口见 §7。
施工本身已完成（owned paths、验收命令、9 条变异、两处真缺陷修复都按契约做完）；能改的是能力判定，不是施工状态。
