# JOB-0026 — 法律与信息层（CAP-052 / CAP-054）验证报告

> **绑定提交：`f19cf8d`**（"Land JOB-0026/0027/0028: law and information, card UI, agent import"）。
> 本文件的数字是在该提交上跑出来的。四条收口门禁在该提交上均为 exit 0 —— `just verify`（含 fmt / clippy `-D warnings` /
> 生成物 / 边界 / 资产 / kernel-vectors / world-golden / pnpm：contracts 27、studio 287）、`just test-replay`（golden 4）、
> `just test-fault-injection`（`result=PASS windows=3/3`）、`just test-e2e-rebuild`（`E2E SMOKE: PASS`、`ready_in=0.69s`、`freshness=ok`）；
> 另有 `just test-population` exit 0（两臂 `BIT-IDENTICAL`）与整仓 `cargo test --workspace --all-targets --no-fail-fast`
> **146 个 target / 2470 passed / 0 failed / 8 ignored**（`0ee27ae` 时是 141 / 2310 / 8）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这三个 job 都没改 `WorldState` 布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。

施工单元：`u-social-a`。契约见同目录 `contract.md`（先写、后实现）。本报告只写**实测**结果，
命令的原始输出片段都贴在下文；未测的东西集中在 §8。

## 1. 身份与环境

| 项 | 值 |
| --- | --- |
| 仓库 | `D:\WorldCreation` |
| 基线 HEAD | `262ac22 Refresh the README and bind the acceptance records to 0ee27ae` |
| 工作树状态（开工时） | `git status --short` 为空 |
| 工具链 | `rust-version = 1.96`，`edition = 2024` |
| 私有 cargo target | `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-social`（**未使用** `.tmp\target-main`） |
| `SchemaVersion` | **5，未变动** |
| 变更类型 | 无 `WorldState` 字段、无 `Mutation` 变体、无 `world-domain` 改动 |
| 判定 | **部分**（CAP-052 与 CAP-054 最小验收行均已满足，两条能力仍各判「部分」） |

`just test-population` 例外：该 recipe 自己设 `CARGO_TARGET_DIR=.tmp\target-population`（脚本
`tests/population/run.ps1` 硬编码），这是它本来的口径，不是本单元另开 target。

## 2. 交付物

| 文件 | 状态 | 行数 | 内容 |
| --- | --- | --- | --- |
| `crates/world-sim/src/law.rs` | 新增 | 1127 | 成因表、裁决、案件身份、监禁刑期、配给、复核幂等；11 个单测 |
| `crates/world-sim/src/systems/law_system.rs` | 新增 | 583 | `LawSystem`（id 20）；6 个单测 |
| `crates/world-sim/src/information.rs` | 新增 | 854 | 消息 / 播散、跳数与影响力、图谱、去重账本；8 个单测 |
| `crates/world-sim/src/systems/information_system.rs` | 新增 | 470 | `InformationSystem`（id 21）；5 个单测 |
| `crates/world-sim/tests/law.rs` | 新增 | 565 | 8 个集成测试（驱动 `advance_once`） |
| `crates/world-sim/tests/information.rs` | 新增 | 659 | 10 个集成测试 |
| `crates/world-sim/src/lib.rs` | 修改 | 103 | 导出 `information` / `law` 模块与两个 system 模块 |
| `crates/world-sim/src/systems/mod.rs` | 修改 | 265 | 表 19→21 行、`ALL_META` 21 条、`default_registry()` 注册 21 个 |
| `crates/world-sim/src/systems/production_system.rs` | 修改 | 407 | `workers_per_location` 跳过在押者；`reads` 加 `Narrative` |
| `crates/world-sim/src/systems/movement_system.rs` | 修改 | 703 | 在押者不迁徙；`reads` 加 `Narrative` |
| `crates/world-sim/tests/registry_validation.rs` | 修改 | 1208 | 系统数 19→21；冲突集 67→110（重新生成，未放宽） |
| `jobs/JOB-0026-law-and-information/contract.md` | 新增 | — | 施工契约 |
| `jobs/JOB-0026-law-and-information/verification.md` | 新增 | — | 本报告 |

新增测试合计 **48** 条：`law.rs` 单测 11 + `law_system.rs` 单测 6 + `information.rs` 单测 8 +
`information_system.rs` 单测 5 + 集成 8 + 集成 10。世界库单测 292 → 322（+30），target 17 → 19。

## 3. 门禁表

| # | 命令 | 退出码 | 关键数字 |
| --- | --- | --- | --- |
| 1 | `cargo test -p world-sim --all-targets` | **0** | **19 target / 493 passed / 0 failed**（基线 17 / 445 / 0） |
| 2 | `cargo test -p world-domain --all-targets` | **0** | 78 + 5 = 83 passed（与基线一致） |
| 3 | `cargo clippy -p world-sim -p world-domain --all-targets --all-features -- -D warnings` | **0** | 无输出 |
| 4 | `cargo fmt -p world-sim -p world-domain -- --check` | **0** | 无输出 |
| 5 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | `violations=0`，`files_scanned=446`；io-free scan world-sim 69 文件 0 命中 |
| 6 | `cargo run -q -p kernel-vectors -- --check` | **0** | 44 vectors / 3418 B，**未变** |
| 7 | `cargo run -q -p world-golden -- --check` | **0** | 234 vectors / 33 worlds，**未变** |
| 8 | `just test-population` | **0** | 4 passed / 0 failed；两条臂 `BIT-IDENTICAL` |
| 9 | `cargo clippy -p app-api --all-targets --all-features -- -D warnings`（并行批次回归，§6） | **0** | 无输出 |
| 10 | `cargo clippy --all-targets --all-features -- -D warnings`（整仓，`just lint` 第 2 行） | **0** | 无输出 |
| 11 | `cargo fmt --all --check`（整仓，`just lint` 第 1 行） | **0** | 无输出 |

### 3.1 门禁 1 逐 target（实测）

| target | passed | | target | passed |
| --- | --- | --- | --- | --- |
| lib（单测） | 322 | | population | 16 |
| applier_validation | 4 | | proposals | 10 |
| chronicle | 10 | | registry_validation | 10 |
| cognition | 27 | | scheduling | 10 |
| determinism | 3 | | session_persistence | 3 |
| economy | 13 | | society | 16 |
| events | 3 | | systems_load_bearing | 2 |
| **information（新）** | **10** | | tick_outcome | 4 |
| **law（新）** | **8** | | trade | 3 |
| nature | 9 | | **合计** | **493** |

```
running 322 tests … test result: ok. 322 passed; 0 failed; 0 ignored
Running tests\information.rs … test result: ok. 10 passed; 0 failed; 0 ignored
Running tests\law.rs … test result: ok. 8 passed; 0 failed; 0 ignored
Running tests\registry_validation.rs … test result: ok. 10 passed; 0 failed; 0 ignored
```

### 3.2 门禁 5/6/7 原始输出

```
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=446 violations=0
note: io-free scan world-sim: 69 .rs file(s) under [crates/world-sim/**], 0 io hit(s)
note: deterministic-code scan matched 0 red-line token(s)

kernel-vectors: OK D:\WorldCreation\tests\kernel-vectors\golden/kernel-vectors.txt (3418 bytes, 44 vectors)
ok: D:\WorldCreation\tests\world-golden\golden/world-golden.txt matches the generator (234 vectors, 33 archetype/seed worlds)
```

两条金样**都没有变**，与设计一致：`kernel-vectors` 只钉 RNG/ID/定点/容器字节，不含 `WorldState` 快照；
`world-golden` 只钉 `blake3(postcard(world_gen::WorldOutput))`，从不驱动 `world-sim`。

### 3.3 门禁 8 原始输出（两条臂）

```
trade_off: alive=706 births=18 deaths=312 state_hash=adbbce2f1bc7fd97c8ec30e97aa5e4c649a7578f2fb275ed209b471387b33404
trade_on:  alive=759 births=18 deaths=259 state_hash=f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e
trade_off/provenance: measured hash is BIT-IDENTICAL to the recorded hash
trade_on/provenance:  measured hash is BIT-IDENTICAL to the recorded hash
test result: ok. 4 passed; 0 failed
```

人口路径不经过 `default_registry()`：`tools/dev/worldctl/src/census.rs` 自带 15 系统注册表，
故注册表 19→21 **不影响**人口基线。上面两条哈希是实测证据，不是推断。

## 4. 行为覆盖（每条都指到真实测试名）

### CAP-052 法律、犯罪、监禁、执法

| 承诺 | 测试 | 断言的真实语义 |
| --- | --- | --- |
| 裁决可复现 | `law::tests::a_case_identity_is_stable_and_depends_on_all_three_parts` | `crime_id` 由 `(being, crime, tick)` 三部分决定；改任一部分 id 必变 |
| 裁决可复现（整世界） | `tests/law.rs::the_same_world_twice_files_the_same_verdicts`、`the_court_is_reproducible_on_one_state` | 同 seed 两跑 `state_hash` 逐位相等；同一 `WorldState` 上两次裁决逐字段相同 |
| 成因表看饥饿 | `law::tests::a_starving_thief_is_excused_and_not_fined`、`a_hungry_but_not_desperate_thief_is_fined` | `hunger >= 9000` → `Innocent`；`6000 ≤ hunger < 9000` → `Fine(10)` |
| 成因表看库存缺口 | `law::tests::a_hungry_being_with_a_neighbour_is_imprisoned` | 市场无粮可取时，饥饿转为对邻居的袭击 → `Prison(48)` |
| 成因表看财政缺口 | `law::tests::a_short_treasury_charges_the_taxed_market` | `treasury < 100` 且市场被征税 → `TaxEvasion` → `Fine(25)` |
| 饥荒不集体入狱 | `tests/law.rs::a_famine_does_not_jail_the_whole_settlement` | 全员饥饿时被起诉者数量有界，不是「所有人都判刑」 |
| 本地裁决可用 | `tests/law.rs::a_hungry_being_who_assaults_a_neighbour_is_imprisoned` | 真实 `advance_once` 下由状态自己长出 `law.verdict` 事实 |
| **AI 复核不重复处罚** | `tests/law.rs::a_review_of_a_decided_case_never_punishes_it_twice` | 用 `ReviewClerk`（id 999，`ApplyAcceptedProposals`）每 tick 重复复核同一案件：复核数 > 0，但判决集合、判决条数、`Polity.treasury` 与无复核对照组**完全相等**，且无重复 `crime_id` |
| **AI 复核不重复处罚（单测）** | `law::tests::a_review_of_a_decided_case_reports_it_instead_of_punishing_again`、`a_review_of_an_undecided_case_returns_the_local_verdict` | 已裁决 → `ReviewOutcome::AlreadyAdjudicated(standing)`；未裁决 → `Adjudicated(本地裁决)` |
| 同一犯罪只起诉一次 | `tests/law.rs::one_crime_is_charged_once_per_cooldown` | 冷却窗 `CASE_COOLDOWN_TICKS=96` 内同一 `crime_id` 不再产生新裁决 |
| 监禁期间不产出粮食 | `tests/law.rs::a_prisoner_produces_no_meal_while_the_sentence_runs` | 同一 fixture：自由臂 `MEAL > 0`，在押臂 `MEAL == 0`（tick 37，刑期未满） |
| 出狱后恢复 | `tests/law.rs::a_released_prisoner_works_again` | tick 49（刑期已满）产量 > 在押期产量 |
| 最小配给 | `law_system::tests::a_prisoner_is_fed_on_a_ration_day_and_hunger_is_capped`、`a_free_being_on_a_ration_day_gets_no_ration` | 配给日 `hunger` 被钳到 4000；非法在押者拿不到配给 |
| 配给有成本 | `law::tests::a_ration_is_drawn_from_the_ledger_and_refused_when_empty` | 库存为 0 时 `draw_ration` 返回 `None`，不凭空造粮 |
| 刑期会结束 | `law::tests::prison_terms_run_down_and_end` | `until > now` 才算在押；重叠刑期取最长 |
| 罚款只入账一次 | `law_system::tests::a_fine_lands_in_the_treasury_exactly_once` | 一次运行内多条罚款合并成**一条** `AddPolityTreasury` |
| 事件可解析 | `law::tests::every_verdict_payload_round_trips`、`a_malformed_verdict_event_is_ignored_rather_than_panicking` | 34 B 载荷往返一致；坏载荷被忽略而不是 panic |

### CAP-054 信息传播、谣言、影响力

| 承诺 | 测试 | 断言的真实语义 |
| --- | --- | --- |
| **传播路径有界（跳数）** | `tests/information.rs::news_walks_exactly_one_being_per_hop_and_stops_at_the_budget` | 实测跳数序列恰为 `[1, 2, 3, 4]`；tick 5 的会面事实**存在**于日志里，但该消息不再产生第 5 跳 |
| 有界（触达） | `reach_is_bounded_by_the_witnesses_and_the_hop_budget` | 上界 `8 + 4×4 = 24`；首条消息实测触达 `8 + 4 = 12` 人（40 人中） |
| 有界（每 tick 一跳） | `a_message_advances_at_most_one_hop_per_tick` | 同一 `message_id` 每 tick 至多一条 `info.spread`，`hops` 只能 +1 |
| 有界（常量钉死） | `the_budgets_are_the_documented_ones` | 直接断言 `MAX_HOPS==4`、`MAX_RECIPIENTS_PER_TICK==4`、`MAX_WITNESSES==8`，放宽常量即红 |
| 有界（单测） | `information::tests::a_hop_never_exceeds_the_cap`、`a_graph_without_edges_spreads_nothing`、`influence_halves_at_every_hop_and_stops_at_the_cap` | 无接触边则零传播；跳数到顶即停 |
| **重复不刷屏（每 tick 一条）** | `the_same_message_is_recorded_at_most_once_per_tick` | 同 tick 同 `message_id` 只出现一条事件 |
| **重复不刷屏（每人一次）** | `nobody_hears_the_same_message_twice` | 全日志里 `(message_id, being)` 收件记录至多一次 |
| 重复不刷屏（单测） | `information::tests::a_believer_is_never_a_recipient_twice` | 已信者不再作为收件人 |
| 影响力随距离衰减 | `influence_halves_with_every_hop` | `influence(hops+1) × 2 == influence(hops)`；日志值 == `influence_at(hops)`：10000/5000/2500/1250/625 |
| 消息来源真实 | `a_death_becomes_one_message_signed_by_the_survivors`、`a_death_on_the_first_tick_is_news_on_the_first_tick` | `being.died` → 一条 `info.message`，见证人是该地活着的 being；首 tick 死亡首 tick 成消息 |
| 播散需真实接触 | `information_system::tests::a_message_hops_once_along_a_contact_edge`、`without_a_contact_edge_nothing_spreads` | 只有本 tick 的 `being.contact` 边能传递消息 |
| 可复现 | `the_same_world_twice_spreads_the_same_news`、`information_system::tests::the_information_system_is_deterministic` | 同 seed 两跑 `state_hash` 与消息/播散元组完全一致 |
| 载荷可解析 | `information::tests::a_message_payload_round_trips`、`a_delivery_payload_round_trips_and_is_capped_at_four_recipients`、`a_malformed_event_is_ignored_rather_than_panicking` | 往返一致；收件人超过 4 个时被截断而不是溢出 |
| 身份稳定 | `information::tests::a_message_id_depends_on_the_sequence_and_the_kind` | `message_id` 由来源事件 `sequence` + 种类决定 |

## 5. 变异表

五条变异全部**真红**。做法：备份四个源文件到 `.tmp\mut-backup\`，逐条改、跑目标测试、记原始文本、
从备份恢复；**未使用 git**（不 commit / 不 checkout / 不 stash / 不 reset）。恢复后用 SHA256 逐个核对
与原文件**逐字节相同**：

```
RESTORED OK  crates\world-sim\src\law.rs                          A48D97AF8D4C73D251A64B960D82CCE57699209555FF8E9FB56BEC6D1C7FEB4C
RESTORED OK  crates\world-sim\src\information.rs                  B8AF62824AC84311FE6E784D785796A71EFCBE4C6B48D27A99E27EAB0045A53F
RESTORED OK  crates\world-sim\src\systems\law_system.rs           46A4252556CCA3B8620EF67EE84EEC250DD9509EFB7154AE8FEE75AFCCF18148
RESTORED OK  crates\world-sim\src\systems\production_system.rs    E14BBED8BF21CCB7D8DD08F5A1BF91B39C7F1159316B143C0DC15C61E50C8D20
```

| # | CAP | 变异（改了什么） | 位置 | 变红的测试 | 原始失败文本（`left` / `right`） |
| --- | --- | --- | --- | --- | --- |
| M1 | CAP-052 | 删掉「已裁决就丢弃」的守卫 `if !outcome.is_new() { … continue; }` | `systems/law_system.rs:124` | `tests/law.rs::a_review_of_a_decided_case_never_punishes_it_twice` | `assertion left == right failed: reviews must not multiply verdicts: with=60 without=1` / `left: 60` `right: 1` |
| M2 | CAP-052 | 生产系统不再排除在押者：`if !being.alive \|\| imprisoned.contains_key(...)` → `if !being.alive` | `systems/production_system.rs:200` | `tests/law.rs::a_prisoner_produces_no_meal_while_the_sentence_runs` 与 `a_released_prisoner_works_again`（**两条同时红**） | 前者 `a prisoner is not a worker: one free being cannot staff a two-person batch (control: 28)` / `left: 28` `right: 0`；后者 `nothing is milled while the sentence runs` / `left: 28` `right: 0` |
| M3 | CAP-052 | 裁决不再看饥饿：删掉 `Crime::Theft if severity_bp >= DESPERATION_HUNGER_BP => Innocent` 分支 | `law.rs:684` | `law::tests::a_starving_thief_is_excused_and_not_fined` | `assertion left == right failed` / `left: Fine` `right: Innocent` |
| M4 | CAP-054 | 拆掉跳数上限的**两处**实现：`next_hop` 去掉 `if next <= MAX_HOPS`，`ledger` 去掉 `origin_tick + MAX_HOPS < now` 出列条件 | `information.rs:318` 与 `information.rs:417-425` | `tests/information.rs::news_walks_exactly_one_being_per_hop_and_stops_at_the_budget`、`reach_is_bounded_by_the_witnesses_and_the_hop_budget`、`influence_halves_with_every_hop`（**三条同时红**） | ① `the crier offers a new neighbour every tick, so the news walks one being a tick until the budget runs out: [(Tick(1), 1), (Tick(2), 2), (Tick(3), 3), (Tick(4), 4), (Tick(5), 5)]` / `left: [1, 2, 3, 4, 5]` `right: [1, 2, 3, 4]`；② `eight witnesses plus one being a hop, and no further` / `left: 13` `right: 12`；③ `the news does spend its whole budget` / `left: 5` `right: 4` |
| M5 | CAP-054 | 拆掉 `(message_id, being)` 去重：`recipients_for` 删掉 `if message.believers.contains_key(neighbour) { continue; }` | `information.rs:622` | `tests/information.rs::nobody_hears_the_same_message_twice`、`reach_is_bounded_by_the_witnesses_and_the_hop_budget` | ① `being AEAAAAAAAAAAAAAAAAAAAAAAAC heard message 586857767355016009 twice: hop facts are one record per pair`（无 left/right，是自定义消息）；② `eight witnesses plus one being a hop, and no further` / `left: 8` `right: 12`（去重被拆后，收件名额被「已信者」吃掉，触达反而变小） |

### 5.1 M4/M5 暴露的两个真实结论（不是形式记录）

1. **跳数上限是冗余实现的**：`MessageState::next_hop()` 与 `ledger()` 的年龄过滤各挡一次。
   只删其中一处在行为上**不可观测**，所以 M4 必须两处同删——这条已写进 `contract.md` §6.2，
   也提醒后来者：想改上限必须同时改两处，否则会出现「改了代码但测试仍绿」的假安全感。
2. **去重不只是防刷屏，也是传播的边界**：M5 里触达从 12 掉到 8，因为「已经知道的人」占用了
   `MAX_RECIPIENTS_PER_TICK = 4` 的名额却没带来新信众。这说明「不重复」与「有效触达」是同一个机制
   的两面，不能当两件事分别优化。

### 5.2 未做的变异（如实交代）

- 没有为「配给下限」单独做变异（`hold_prisoners` 的钳制）：现有 `law_system` 单测
  `a_prisoner_is_fed_on_a_ration_day_and_hunger_is_capped` 会在钳制被删时变红，但本单元只跑了上述
  五条，**这一条未实跑**，不写成「已证」。
- 没有做「谣言来源」变异（`RUMOUR_SHORTAGE_GRAIN`）：集成 fixture 故意不放市场，谣言分支在集成
  测试里根本没被走到，只有 `seed_message` 的单测覆盖。

## 6. 并行批次暴露的 clippy 回归（必须记录）

**现象**：并行单元 `u-ui-cards` 跑 `cargo clippy -p app-api --all-targets --all-features -- -D warnings`
时变红，报的是**本单元的文件**：

```
crates/world-sim/src/law.rs:544: error: manual implementation of `.is_multiple_of()`（clippy::manual_is_multiple_of）
```

**根因**：`law::is_ration_day` 里写的是 `day != 0 && now.get() % day == 0`。这个 lint 只在
`--all-features` 下激活，而我第一次跑自己的 clippy 时用的开关组合没有让它出现，于是「我只跑
world-sim 是绿的」给了我错误的安全感。

**修复**：改成 `day != 0 && now.get().is_multiple_of(day)`（现在位于 `law.rs:553`）。报错当时报的是
`law.rs:544`；其间我在同一文件里还做过其他改动并跑过 `cargo fmt`，行号因此位移，两处指的是同一行代码。

**复核（全部 exit 0，实测）**：

```
cargo clippy -p world-sim -p world-domain --all-targets --all-features -- -D warnings   → 0
cargo clippy -p app-api --all-targets --all-features -- -D warnings                     → 0   （跨 crate，会重查 world-sim）
cargo clippy --all-targets --all-features -- -D warnings                                → 0   （整仓，just lint 第 2 行）
cargo fmt --all --check                                                                 → 0   （整仓，just lint 第 1 行）
```

**教训（写给自己也给后来者）**：`world-sim` 的改动会让**别人的**门禁变红，因为 clippy 是跨 crate
的。「本 crate 绿」不构成通过证据，交付前至少要跑一次整仓 clippy/fmt。

另有一处同类修正：`information.rs` 的 `#[cfg(test)]` 前有一段悬空 `///` 注释，触发
`clippy::empty_line_after_doc_comments`，已改为 `//` 注释。

## 7. 偏差与取舍（每条都是我自己裁定的）

| # | 偏差 | 理由 |
| --- | --- | --- |
| 7.1 | 没有新增 `WorldState` 字段、没有新增 `Mutation` 变体 | 见 `contract.md` §5：新增字段会改 postcard 布局，牵动 44 条 kernel-vectors + 234 条 world-golden + 两条人口基线；改用「事实日志 + 派生量不入状态」 |
| 7.2 | `production_system` / `movement_system` 的 `reads` 各加 `StateLens::Narrative` | 监禁状态来自 `law.verdict` 事实日志，两个系统确实要读 `Narrative`。这是**真实契约变化**，因此冲突集 67 → 110；冲突集是从 `parallel_conflicts()` 打印重新生成的，**没有放宽任何断言** |
| 7.3 | 配给不扣个人库存 | `Being` 没有物品栏，只有 `hunger`/`energy`；只能从市场库存扣粮 + 钳 `hunger` |
| 7.4 | 集成测试里的复核方是 `ReviewClerk`（id 999）而不是 `world-ai` | `world-ai` 不在本单元写作用域；只保证「结构化入口 + 幂等语义」可被任何复核方接入 |
| 7.5 | 袭击需要「有受害邻居」而不是「有邻居」 | 否则「全员饥饿」的饥荒场景会让所有人互相袭击、全员入狱，与 `tests/cognition.rs::a_hungry_crowd_migrates_instead_of_starving` 直接冲突（该测试要求饥饿人群迁徙而不是互相打死） |
| 7.6 | `law.rs` 里 `crime_id_for` 用 `crime.code() as u64` 而不是 `u64::from(...)` | `const fn` 里 `From` 尚未稳定（E0658），必须用 `as` 转换 |

## 8. 未验证与风险

1. **AI 复核只验了「结构化入口 + 幂等」，没有验真实 AI**：没有接 `world-ai`，没有模型往返，
   没有「AI 提案与本地裁决不一致时怎么办」的策略（当前策略是：本地裁决是唯一权威，复核只能问、
   不能改）。
2. **人口基线不受影响是「路径不经过」而非「跑过全量」**：`just test-population` 用的是
   `worldctl census` 自己的 15 系统注册表，它不含 id 20/21，也不含改过 `reads` 的 production/movement。
   真实 `default_registry()` 下的 1000×1000 tick 人口对照**本单元没跑**。
3. **`law` / `information` 没有进入任何 UI/投影**：`projection.rs` 未改，Studio 看不到判决与消息。
4. **性能未测**：两个新系统每 tick 都跑，`ledger()` 每 tick 扫 5 tick 的事件窗口
   （`partition_point` 定位），但在大事件量下的成本没有量化。
5. **`docs/05` 的既有漂移（非本单元造成，仅记录）**：该表 `needs_system` 行写 `writes: Society`，
   而实际 `META` 是 `Society, Narrative`（它生产 `being.died`）。这是 JOB-0014 补生产者时留下的疏漏，
   我按纪律**没有改 `docs/**`**，列入 §10 交给主理人。
6. **`information` 的消息窗口是 5 tick**：比消息寿命短的消息不会被读到；这对「不刷屏」有利，
   但意味着「一条消息的完整历史」无法从 `ledger()` 重建，只能扫全量事件。

## 9. 逐 CAP 判定

### CAP-052 法律、犯罪、监禁、执法 —— **部分**（最小验收行已满足）

`docs/06` 该行的最小验收是「本地裁决可用，AI 复核不重复处罚」。两条都**有真实测试钉住**：

- 本地裁决：由 `hunger` / 市场库存缺口 / `Polity.treasury` 缺口派生三类成因，`adjudicate` 是纯函数，
  同 seed 两跑 `state_hash` 逐位相等（§4、§5 M1/M3）。
- AI 复核不重复处罚：`LawReview` 是纯输入，`review()` 对已裁决案件返回 `AlreadyAdjudicated`，
  `law_system` 丢弃该请求；集成测试用重复复核的 `ReviewClerk` 证明判决数与金库**完全不变**（§5 M1）。

**逐条缺口**：

1. 没有「法律」实体：无法庭、无法条、无警察、无审判流程；裁决是成因表的纯函数。
2. 没有真实 AI 复核：`world-ai` 未接，复核方是测试替身。
3. 罚款不入个人账户（`Being` 无财产），直接从金库视角记账；罚款不影响当事 being，只影响 `Polity.treasury`。
4. 配给不追踪「谁吃了哪份」，只钳 `hunger` 并扣市场库存。
5. 没有保释、假释、越狱、重复犯罪加重、监禁对 `energy`/意图的影响。
6. 没有死刑/流放等其他刑罚种类。

### CAP-054 信息传播、谣言、影响力 —— **部分**（最小验收行已满足）

`docs/06` 该行的最小验收是「传播路径有界、重复不刷屏」。两条都**有真实测试钉住，且有变异证明**：

- 传播路径有界：`MAX_HOPS=4` + 每 tick 至多一跳 + 每跳至多 4 收件人 + 只沿本 tick 真实
  `being.contact` 边；实测跳数序列 `[1,2,3,4]`，触达 12/40（§5 M4 三条红）。
- 重复不刷屏：`(message_id, being)` 只记一次、同 tick 同消息只一条事件（§5 M5 两条红）。

**逐条缺口**：

1. 只有三种消息来源（死亡、判决、单市场稀缺谣言），无跨市场谣言、无辟谣、无失真/夸大变体。
2. 影响力只是事件里的一个衰减数值，**不反作用**于 `BeingIntent`、声誉、派系强度或任何状态。
3. 扩散只沿 `being.contact` 边；`contact_system` 每 tick 只取同地前 8 人配 4 对，因此单点人口 >8 时
   消息在「同一批人」内部打转——集成测试必须外挂 `TownCrier`（id 30）才能观察跨点传播，这本身
   说明**现有接触网络太稀疏**（真实限制，已写进测试注释）。
4. 没有记忆持久化：消息只活在 5 tick 窗口里，无法回答「某人上周听过什么」。
5. 谣言不区分真假、不因被更多人相信而增强、不影响经济或政治。

## 10. 主理人需同步（`docs/**` 不在我的写作用域）

### 10.1 `docs/05-domain-runtime-contracts.md`

1. `:444` 标题 **「出货系统集（19 个 + 1 个非注册通道）」→「（21 个 + 1 个非注册通道）」**。
2. `:450` `movement_system` 行：`reads` 由 `` `Physical`, `Society` `` 改为
   `` `Physical`, `Society`, `Narrative` ``，并在「职责」列补一句：
   「读 `Narrative` 是为了从 `law.verdict` 事实派生刑期，在押者不迁徙」。
3. `:456` `production_system` 行：`reads` 由 `` `Economy`, `Society` `` 改为
   `` `Economy`, `Society`, `Narrative` ``，职责列补一句：「在押者不计入 `workers_per_location`」。
4. 在 `:467`（`nature_life_system` 行）之后追加两行：

```markdown
| `law_system` | 20 | `ResolveDomains` | 1 | `Society`, `Economy`, `Polity`, `Narrative` | `Society`, `Polity`, `Narrative` | 从既有状态派生三类犯罪（饥饿 + 市场粮缺口 → 盗窃；饥饿 + 无粮 + 有受害邻居 → 袭击；`Polity.treasury` 低于地板 → 逃税），用 `adjudicate` 本地裁决（罚金/监禁/无罪），写 34 字节 `law.verdict` 事实。**复核幂等**：`LawReview` 只收结构化提案，已裁决案件返回 `AlreadyAdjudicated` 且不二次处罚（`(being, crime, tick)` 决定 `crime_id`）。在押者每 tick 把 `hunger` 钳到 `PRISON_RATION_HUNGER_BP`，每个游戏日从市场扣 `PRISON_RATION_GRAMS` 并写 `law.ration` |
| `information_system` | 21 | `ResolveDomains` | 1 | `Narrative`, `Society`, `Economy` | `Narrative` | 把本 tick 的 `being.died` / `law.verdict`（以及单市场稀缺）变成 `info.message`，再沿**本 tick 真实的 `being.contact` 边**播散：每条消息每 tick 至多一跳、`MAX_HOPS=4`、每跳 ≤4 收件人，影响力每跳减半（10000/5000/2500/1250/625）。`(message_id, being)` 只记一次，同 tick 同消息只一条 `info.spread`。**不新增任何 `WorldState` 字段**，一切由事实日志派生 |
```

5. 另有一段**既有漂移**（不是本单元造成，建议顺手修）：`:449` `needs_system` 行的 `writes` 写的是
   `` `Society` ``，实际 `META` 是 `Society, Narrative`（它生产 `being.died`）。

### 10.2 `docs/06-feature-matrix.md`

1. §7 表里 CAP-052 / CAP-054 两行（`:162`、`:164`）的 `Job` 列 `0009` / `0008` 建议改为
   `0009/0026` / `0008/0026`（真实落地在本单元）。
2. §1.1「已交付与部分交付的能力」表末尾追加两行：

```markdown
| CAP-052 | 法律、犯罪、监禁、执法 | 0009, 0026 | 部分 | JOB-0026 落地本地裁决链：成因表全部由既有状态派生（`hunger` → 盗窃/袭击，`Polity.treasury` 地板 → 逃税，市场 `GRAIN` 缺口 → 盗窃 vs 袭击的分叉），`adjudicate` 是纯函数（生存线以上盗窃罚 10、袭击判 48 tick 监禁、逃税罚 25），`crime_id = f(being, crime, tick)` 保证同案同 id；**复核幂等有变异证明**（删掉「已裁决即丢弃」守卫后 `reviews must not multiply verdicts: with=60 without=1` 变红）；在押者退出生产与迁徙（`left: 28 right: 0`）、每 tick 钳 `hunger` 到 4000、每游戏日从市场扣 12 g 配给。**缺口：没有法庭/法条/警察实体，没有真实 `world-ai` 复核（只有 `LawReview` 结构化入口 + 测试替身 `ReviewClerk`），罚款不入个人账户，无保释/假释/越狱/累犯加重/死刑流放** |
| CAP-054 | 信息传播、谣言、影响力 | 0008, 0026 | 部分 | JOB-0026 落地有界传播：`info.message` 由本 tick 的 `being.died` / `law.verdict` / 单市场稀缺生成，`info.spread` 只沿**本 tick 真实的 `being.contact` 边**、每消息每 tick 至多一跳、`MAX_HOPS=4`、每跳 ≤4 收件人，影响力整数减半（10000/5000/2500/1250/625）；`(message_id, being)` 只记一次、同 tick 同消息只一条事件。**有界与不刷屏各有变异证明**（拆跳数上限 → `left: [1, 2, 3, 4, 5] right: [1, 2, 3, 4]`；拆去重 → `heard message 586857767355016009 twice`）。**缺口：影响力只是衰减数值，不反作用于意图/声誉/派系；只有三种来源，无失真/夸大/辟谣；消息只活 5 tick 窗口，无长期记忆；`contact_system` 每地只取前 8 人配 4 对，单点人口 >8 时消息在内部打转（集成测试需外挂 id 30 的 `TownCrier` 才能观察跨点传播）** |
```

### 10.3 `docs/03-implementation-plan.md`

1. §2「批次总览」表尾（JOB-0025 行之后）追加：

```markdown
| JOB-0026 | 法律与信息层（CAP-052 / CAP-054，**已交付（部分）** 2026-11-17；两条最小验收都满足且有变异证明，但法律无实体、AI 复核只有结构化入口、影响力不反作用、消息无长期记忆） | 本地裁决可复现、AI 复核不重复处罚；传播路径有界、重复不刷屏 | 0008/0009 |
```

2. §2 的「进行中的批次与已落地的部分」表格末尾追加一行：

```markdown
| JOB-0026-law-and-information | `crates/world-sim/src/law.rs`（1127 行）+ `systems/law_system.rs`（id 20）+ `information.rs`（854 行）+ `systems/information_system.rs`（id 21）；`ALL_META` 19→**21**、冲突集 67→**110**（由 `parallel_conflicts()` 打印生成，未手工删减）；`production_system`/`movement_system` 的 `reads` 各加 `Narrative` 以排除在押者；**`SchemaVersion` 不动（仍 5）**、无 `WorldState` 字段、无新 `Mutation` 变体 | `cargo test -p world-sim --all-targets` **493 passed / 0 failed / 19 target**（基线 445/17）；`cargo test -p world-domain --all-targets` 83 passed；clippy/fmt 整仓 exit 0；`boundary-check … violations=0`；`kernel-vectors` 44 向量与 `world-golden` 234 向量**均未变**；`just test-population` exit 0 且两臂 `BIT-IDENTICAL`；五条变异真红（重复处罚 `left:60 right:1`、监禁者仍做工 `left:28 right:0`、裁决不看饥饿 `left:Fine right:Innocent`、拆跳数上限 `left:[1,2,3,4,5]`、拆去重 `heard … twice`） |
```

3. 若采纳上面的「已交付（部分）」，也请同步 §2 末尾那段「2026-11-17 新增交付（均 `partial`…）」的名单。

## 11. 结论

CAP-052 与 CAP-054 的**最小验收行都已经满足**并且**各有变异证明**；两条能力各自仍判「部分」，
缺口逐条列在 §9。`SchemaVersion` 未动、金样未变、依赖方向 0 违规、同 seed 两跑逐位相等。
所有写作用域内改动都已在 §2 列出；`docs/**` 的同步项全部交回主理人（§10）。
