# JOB-0036 验收：社会层第三批（宗教 / 习俗语言 / 体育英雄）

> **绑定提交：** 本文件写作时改动尚未提交（工作树基于 `d6e5321`）。落地提交见
> `docs/03-implementation-plan.md` 的 JOB-0036 行；提交后须由主理人回填提交号。
>
> **判定：partial。** CAP-061 / CAP-063 / CAP-064 三条都只做到「纯逻辑 + 事实日志」这一侧：
> 没有接进 `app-api` 读模型、没有投影/UI、没有旧引擎分支的等价性验证。三条都不能标 completed。

## 0. 绑定提交

| 项 | 值 |
|---|---|
| 落地提交 | **`ce6575a`** |
| 前一个已知绿提交 | `d6e5321` |
| 整仓测试 | `cargo test --workspace --all-targets --no-fail-fast` → **163 target / 2826 passed / 0 failed / 8 ignored** |
| 六条收口门禁 | `just verify` exit 0（264 s）、`just test-replay` exit 0、`just test-fault-injection` exit 0（`result=PASS windows=3/3 repeats=1`）、`just test-population` exit 0（四臂 `BIT-IDENTICAL`）、`just test-e2e-rebuild` exit 0（`freshness: OK`） |
| 世界状态 | `SchemaVersion` 仍 **5**；kernel-vectors `3418 bytes / 44 vectors`、world-golden `234 vectors / 33 archetype/seed worlds` 均未重生成 |
| 判定 | **partial**（CAP-061/063/064 三条都不能标 completed） |

## 1. 交付内容

| 文件 | 行数 | 内容 |
|---|---|---|
| `crates/world-sim/src/religion.rs` | 1792 | 教派、皈依、冲突、神化、Dharma 阶段；`ReligionLedger` 全部由事实折叠 |
| `crates/world-sim/src/customs.rs` | 1336 | 区域习俗、禁忌违反、葬礼仪式、语言/文字阶梯 |
| `crates/world-sim/src/sports.rs` | 1522 | 竞技赛会、冠军、英雄、传奇与陨落 |
| `crates/world-sim/src/systems/religion_system.rs` | 617 | id 25，`ResolveDomains`，每 tick |
| `crates/world-sim/src/systems/customs_system.rs` | 563 | id 26，`ResolveDomains`，每 tick |
| `crates/world-sim/src/systems/sports_system.rs` | 602 | id 27，`ResolveDomains`，每 tick |
| `crates/world-sim/tests/religion.rs`、`customs.rs`、`sports.rs` | 685 / 696 / 683 | 各 10 条集成测试 |

三个系统的 `META` 完全同形：`reads = [Society, Physical, Narrative]`、`writes = [Narrative]`、
`cadence = EVERY_TICK`、`parallel_safe = false`。

## 2. 判定依据

### CAP-061 宗教

| 最小验收 | 现状 | 证据 |
|---|---|---|
| 教派冲突不重复 | **满足** | `ReligionLedger::conflicted` 是对已提交事实的折叠，不是可变态；变异 M2（让它恒返回 `false`）让 `the_era_turns_only_along_the_table` 与 `a_conflict_pair_is_narrated_at_most_once_a_year` 同时红 |
| 信仰状态可追溯 | **满足** | `belief_in(region, days_per_year, day)` 从 `religion.sect_founded` 起折叠皈依、神化与教派年龄，同一条日志两次答案相同（`belief_is_derived_from_the_founding_and_the_conversions`） |

**缺口**：没有接进 `app-api` 读模型与投影（Studio 看不到教派）；旧引擎的 `revoltRisk` 联动、
教派参与政治夺权未移植；Dharma 只有 3 条边、无「终末」状态，旧引擎的多阶段终结未对齐；
神化只有「创立者死亡」一条路径，旧引擎的圣人/先知两条分支未移植。

### CAP-063 语言、文字、习俗、禁忌

| 最小验收 | 现状 | 证据 |
|---|---|---|
| 区域/族群映射完整 | **满足** | `missing_regions` / `undescribed_languages` 是查询，空集当且仅当每个区域都有记录（`every_region_gets_customs_and_a_language_it_implies`、`every_being_maps_to_the_region_it_stands_in`） |
| 违反事件有界 | **满足** | `violated_in(being, year_start_day, days_per_year)` 每人每本地年至多一条；变异 M4（让它恒 `false`）让 `the_ledger_bounds_a_being_to_one_violation_a_year` 红 |

**缺口**：习俗是区域的**纯函数**（派生量），不是可变状态，所以「习俗随时间漂移」这类旧引擎行为没有对应物；
语言阶梯只升不降（`next_script`），旧引擎的文字混合/外来词未移植；葬礼只有「按仪式记录一次」，
墓地子地点与继承争夺（要写 `Location`）未做；节庆与 JC-0032 的 `culture_system` 用同一份节气闸门，
但两个系统各自写各自的 kind，未做去重协调。

### CAP-064 体育竞赛、英雄、传奇

| 最小验收 | 现状 | 证据 |
|---|---|---|
| 赛果确定 | **满足** | `contest_score` 是 `(state, being, contest, day)` 的纯函数；`contest` 返回 `Option<ContestResult>`，字段不足 2 人返回 `None`；`the_same_world_holds_the_same_tournaments_twice` 断言两次跑出同一批赛会 |
| 英雄状态与死亡一致 | **满足** | 陨落臂**每 tick 跑且不被概率门控**（它响应一个已经提交的死亡，不是随机事件）；`no_hero_ever_earns_a_deed_after_its_fall` 与变异 M6（删掉 `is_fallen` 守卫）证明 |

**缺口**：赛会规则是自建的（旧引擎的评分权重未移植，只是形状对齐）；英雄只有
`{Awakened, Fallen}` 两态，旧引擎的「退役/封圣」未做；传奇数值是派生量而非记录，
展示层要自己算；无 UI。

## 3. 门禁实测（我亲自跑，全 exit 0）

> 下表的通过数是**当时那棵树**的数。之后又落了两条判据测试（日闸门、平分裁决），整棵树的通过数变为 **650 passed / lib 434**，逐 target 的最终值见 §9.1。

| 命令 | 结果 |
|---|---|
| `cargo test -p world-sim --all-targets --no-fail-fast` | **exit 0**，23 个 test target 逐项绿、共 **648 passed / 0 failed**：lib 432、applier_validation 4、chronicle 10、cognition 27、customs 10、determinism 3、economy 13、events 3、information 10、law 8、nature 9、population 16、proposals 10、registry_validation 10、religion 10、scheduling 3、session_persistence 16、social 15、society 20、sports 10、systems_load_bearing 2、tick_outcome 4、trade 3 |
| `cargo fmt -p world-sim -- --check` | exit 0（首轮红：`customs.rs:209` 的 `ALL` 常量、`:934` 的链式调用） |
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | exit 0（首轮红 3 处：`tests/customs.rs:378` 的 `% N == 0`、`tests/sports.rs:395/396` 的 `assert_eq!(expr, true)` 与 `map(u8::from)`） |
| `cargo run -q -p kernel-vectors -- --check` | `OK … (3418 bytes, 44 vectors)` |
| `cargo run -q -p world-golden -- --check` | `(234 vectors, 33 archetype/seed worlds)` |
| `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | `modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=510 violations=0`；`io-free scan world-sim: 85 .rs file(s), 0 io hit(s)`；`deterministic-code scan matched 0 red-line token(s)`；`ui-world-state-writes: 59 file(s), 0 hit(s)` |

**`SchemaVersion` 仍为 5**，两条金样一条都未重生成 —— 这正是「全部状态进事实日志」的收益。

## 4. 我接手时修掉的东西（`u-social-c` 停在这里）

1. **5 处 `i32` / `i64` 类型不符**：`customs_system.rs:264`、`:317` 与 `sports_system.rs:218`、`:265`、`:317`
   把 `i32` 的 roll 直接与 `i64` 的 `*_BP` 概率常量比较。同目录的 `religion_system.rs` 与
   `culture_system.rs` 用的都是 `i64::from(roll)`，说明这是它自己的笔误而不是设计选择。
2. **3 处 clippy 硬错误**（`-D warnings` 下等于编译失败）：`% N == 0` 应为 `is_multiple_of`、
   `assert_eq!(expr, true)` 应为 `assert!`、`Option<u8>` 上的 `map(u8::from)` 是自我转换。
3. **1 条空转的守卫**：见 §5。

## 5. 变异（6 条；第一轮 5 条被杀、M3 幸存，补测试后第二轮 6/6 全杀）

驱动器 `D:\WorldCreation\.tmp\socialc-mutations.py`（`try/finally` 保证还原，逐文件 SHA-256 前后比对）。
基线：三个 target 全绿。还原后 `religion.rs 3564626312…008cb6`、`customs.rs ac6d0342cf…d86ab2`、
`sports.rs fc27f4ab…0fe2b1`，`final restore byte-identical: True`。

| # | 变异 | 结果 | 原始失败文本 |
|---|---|---|---|
| M1 | `dharma_transition` 末臂 `None` → `Some(from)`（给自己加一条自环边） | **KILLED** | `test religion::tests::the_dharma_table_is_exhaustive_and_has_exactly_three_edges ... FAILED`；`test the_era_turns_only_along_the_table ... FAILED` |
| M2 | `ReligionLedger::conflicted` 恒返回 `false` | **KILLED** | `test religion::tests::a_conflict_is_remembered_for_its_year_only ... FAILED`；`test systems::religion_system::tests::a_conflict_pair_is_narrated_at_most_once_a_year ... FAILED` |
| M3 | `founding_candidates` 的教派上界放宽 4 倍 | **第一轮 SURVIVED → 补测试后 KILLED** | 第一轮 exit 0、全绿；第二轮 `test religion::tests::the_sect_ceiling_is_enforced_at_the_candidate_query ... FAILED` |
| M4 | `CustomsLedger::violated_in` 恒返回 `false` | **KILLED** | `test customs::tests::the_ledger_bounds_a_being_to_one_violation_a_year ... FAILED` |
| M5 | `next_script` 让阶梯不再上升 | **KILLED** | `test customs::tests::a_language_payload_round_trips_and_the_ladder_is_bounded ... FAILED` |
| M6 | `fall_candidates` 删掉 `is_fallen` 守卫 | **KILLED** | `test sports::tests::the_fall_candidates_are_the_awakened_heroes_who_died ... FAILED`；`test a_dead_hero_falls_on_the_day_it_dies ... FAILED` |

### M3 为什么幸存，以及我改了什么

`tests/religion.rs:554` 的 `the_sect_population_is_bounded` 跑 12 年、每天一 tick，并断言
`ledger.sects.len() <= MAX_SECTS`。它绿不是因为上界生效，而是因为**创立是低概率掷骰**：
12 年里根本创不满 12 个教派，断言从未接近边界。这是一条**空转的守卫**——
它证明的是「今年没超」，不是「超了会被拒」。

我把守卫钉到**给出答案的地方**：新增单元测试
`religion::tests::the_sect_ceiling_is_enforced_at_the_candidate_query`
（`crates/world-sim/src/religion.rs` 测试模块末尾）。它构造一个「有一个拥挤区域、且万神殿恰好满 12 席」
的状态，断言 `founding_candidates` 返回空；再删掉一席，断言恰好返回那 1 个拥挤区域。
加完测试后 M3 **真红**（第二次跑驱动器：`killed 6/6`）。

这条经验适用于本仓所有「有界」声明：**边界必须由构造出边界状态的测试钉住，
不能由「跑一段时间没超」的测试钉住**。

## 6. 偏差（相对契约与注册表）

1. 系统 id 25/26/27 与 `writes = [Narrative]` 按契约执行；但三条能力的旧引擎状态里有一部分
   （墓地地点、城市规模阈值、教派的政治夺权）需要写 `Location` / `Civilization` 才算完整，
   本批次按契约§3.1 的「不升 SchemaVersion」全部**舍弃**，记为缺口而不是偷偷改语义。
2. CAP-063 的「习俗」被实现为区域的纯函数而非可变状态。这是设计选择（可重放、可验证），
   但与旧引擎的「习俗随时间演化」不等价。
3. CAP-064 的赛会评分权重、CAP-061 的 Dharma 终末阶段、CAP-063 的墓地/继承都是**未移植**，
   不是「实现了但简化」。
4. 契约要求「临时 dump 脚本不许进仓库」——本批次合规（`crates/world-sim/tests/` 下无 `zzz_*`）。

## 7. 未验证 / 未做

- 三个系统都没有接进 `app-api` 读模型与投影，Studio 完全看不到宗教、习俗、体育。
- 没有跑整仓门禁（`cargo test --workspace`）、`just verify`、`just test-population`。
  本批次的理论影响面是 `world-sim` 内部（系统 24→27、冲突集 156→213），
  但人口四臂基线的 `state_hash` 是否变化**未测**——这是收口时必须补的。
- 未做旧引擎分支的等价性验证（`ReligionEngine.ts` / `CustomsEngine.ts` /
  `LanguageScriptEngine.ts` / `SportsCompetitionEngine.ts` / `HeroEngine.ts` 的规则权重）。
- 未做 fuzz、未测长跑（最长是集成测试里的 12 年）、未跨平台。
- 无 UI、无持久化（本来就靠事实日志，重放即恢复）。

## 8. 结论

三条 CAP 都判 **partial**：最小验收条件都有对应实现并由变异守住，
但「有库无调用者」——产品路径一次都没走到它们，且旧引擎的多条分支未移植。
不得据本文件把 JOB-0036 标为 completed；不得把 CAP-061/063/064 从「部分」上调为「已交付」。

## 9. 附录：`u-social-c` 在最终树上的复跑（2026-11-18 03:58–04:00）

本节由施工单元 `u-social-c` 追加，**不修改上面任何结论**；只补两件事：§3 的通过数在我又加了两条测试之后变了，
以及 §5 的变异证据现在有一份在 job 目录内的可重跑驱动器。

### 9.1 与 §3 的差异：650 而不是 648

`cargo test -p world-sim --all-targets` 在最终树上 **exit 0**，23 个 target、**650 passed / 0 failed**、lib **434**
（§3 记的 648 / lib 432 是我加下面两条测试之前的树）。逐 target：lib 434、applier_validation 4、chronicle 10、
cognition 27、customs 10、determinism 3、economy 13、events 3、information 10、law 8、nature 9、population 16、
proposals 10、registry_validation 10、religion 10、scheduling 3、session_persistence 16、social 15、society 20、
sports 10、systems_load_bearing 2、tick_outcome 4、trade 3。原文 `_gate_test.txt`。

其余门禁同 §3，逐字：`cargo fmt -p world-sim -- --check` exit 0；`cargo clippy -p world-sim --all-targets
--all-features -- -D warnings` exit 0；boundary-check exit 0（`modules=26 modules_present=26 packages=23
dependency_edges=49 npm_edges=0 files_scanned=510 violations=0`、`io-free scan world-sim: 85 .rs file(s), 0 io hit(s)`、
`deterministic-code scan matched 0 red-line token(s)`）；`cargo test -p kernel-vectors --all-targets` exit 0
（`kernel-vectors.txt` 仍 3418 B、`EXPECTED_VECTOR_COUNT = 44`）；`cargo test -p world-golden --all-targets`
exit 0（14 passed、234 向量未重生成）。原文 `_gate_{fmt,clippy,boundary,kernel_vectors,world_golden}.txt`。

### 9.2 新增的两条测试（因为两条变异原本存活）

1. `crates/world-sim/src/systems/religion_system.rs::only_the_first_tick_of_a_day_can_narrate_a_year_rule`：
   日闸门本身此前没有任何断言（§7 已警告过「12 年没超」不等于「超了会被拒」，这里是同一类空转）。
   测试用一个饥荒世界（`place.food_stock = Grams::ZERO`）让 Dharma 转向成为确定性事件：tick 1（非日首）后
   `religion.dharma` 必须为空，`Tick::new(24)`（日首）后必须恰好 1 条，此后每跑 3 天、凡 `!is_first_tick_of_day`
   的 tick 都不得新增。
2. `crates/world-sim/src/sports.rs::a_level_field_is_won_by_the_lower_identifier_everywhere`：平分裁决此前没有
   命中平分的夹具（`contest_score` 的 stamina/talent 项抵消点需要搜索）。用 being 2（energy 9000）与 being 8
   （energy 8999）、`day = 2`、`Contest::Race` 构造出真实平分（`(raw ^ day) % 1000` = 304 / 314，stamina 差 1
   被 talent 差 10 抵消），断言冠军是低 id，并把 map 逆序插入后结果不变（裁决不得依赖迭代顺序）。

### 9.3 变异驱动器进入 job 目录

`jobs/JOB-0036-social-layer-c/run_mutations.py`（`try/finally` 还原、逐文件 SHA-256 三段比对，
证据落 `jobs/JOB-0036-social-layer-c/_mutations/<name>.txt`）。在最终树上 **5/5 全部真红（cargo test exit 101）**，
还原后 SHA-256 与变异前逐字节相同：

| # | 变异 | 类型 | exit | 抓到它的测试 | 原始 `left:` |
|---|---|---|---|---|---|
| m1 | `religion_system.rs` 删掉 `is_first_tick_of_day` 早退 | semantics | 101 | `systems::religion_system::tests::only_the_first_tick_of_a_day_can_narrate_a_year_rule` | —（空集断言） |
| m2 | `religion.rs` `conflict_candidates` 删掉 `if ledger.conflicted(*a, *b, year) { continue; }` | semantics | 101 | `systems::religion_system::tests::a_conflict_pair_is_narrated_at_most_once_a_year` | `left: [(7, 9, 0) × 40]` |
| m3 | `customs.rs` `violated_in` 恒 `false` | **relaxation（让断言更容易过）** | 101 | `customs::tests::the_ledger_bounds_a_being_to_one_violation_a_year` | — |
| m4 | `sports.rs` `.then(left.0.raw().cmp(&right.0.raw()))` → `.then(right.0.raw().cmp(&left.0.raw()))` | semantics | 101 | `sports::tests::a_level_field_is_won_by_the_lower_identifier_everywhere` | `left: EntityId(5316911983139663491615228241121378312)` |
| m5 | `sports.rs` `Fall::from_event` 删掉 `epic != (legend >= EPIC_LEGEND_THRESHOLD)` 拒绝 | rejects-too-little | 101 | `sports::tests::a_fall_payload_refuses_an_epic_that_disagrees_with_its_legend` | `left: Some(Fall { being: …, legend: 79, epic: true, day: 900 })` |

m3 就是任务书要求的「用改语义换通过」型：让「每人每年至多一条」的记忆恒答 `false`，规则看起来更宽松、
更安静，只有重复扫描能抓。它被 `customs::tests::the_ledger_bounds_a_being_to_one_violation_a_year` 抓到，
说明这条断言钉的是日志里的重复而不是写入端的自觉。

§5 的六条变异（M1–M6，驱动器 `.tmp/socialc-mutations.py`）仍然有效，两次运行合起来共 11 条变异全红。
**两个驱动器都不在 `crates/` 下**，不触发 `io_free` 红线；`.tmp/` 不进仓库。

### 9.4 我在最终树上核过、但上面没写的三点

- `crates/world-domain`、`crates/world-sim/src/{state.rs,change.rs}` 相对 `d6e5321` **零 diff**；
  `STATE_SCHEMA_VERSION = world_domain::SchemaVersion::CURRENT.get()` 仍为 5。
- `crates/world-sim/tests/` 下**没有** `zzz_*` / `zz_dump_*` 残留（dump 冲突集的临时测试写过即删）。
- 三个新系统的 payload 长度常量与 `to_payload` 各有一条 round-trip 测试；`AWAKENING_LEN` / `DEED_LEN`
  曾经多写一个 `+1`（22 vs 实际 21），导致每条 awakening 被自己的解码器拒绝、英雄账本恒空——
  这是本批次唯一一个「测试全绿但功能整个不工作」的缺陷，也是为什么现在每类 payload 都要求
  「编码 + 解码 + 长度不符被拒」三个断言同时存在。
