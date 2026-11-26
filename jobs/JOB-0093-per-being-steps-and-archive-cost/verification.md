# JOB-0093-per-being-steps-and-archive-cost 验收记录

## 1. 结论

三件欠账都做完了：迁徙回流从「一个世界」扩到八个世界并钉了比例上限；归档体积用真实文件量了（一条记录 96–115 B、步行记录放大 2.3–4.6×、整卷只涨 0.2–2.3%）；`society.beings_moved` 的负载改成逐步记名（48 字节一步、64 步一条），历史因此可以按人重放。

六臂的计数器一条没变，只有真的有人走动的三个臂换了 `state_hash`（负载布局进了 `postcard(WorldState)`）。顺带查清一件旧账：JOB-0092 换聚合负载时就该重钉这三个哈希，但门禁只把哈希当 provenance、不判红，所以一直没人发现——本 job 一并对齐。

## 2. 改动清单

| 文件 | 改了什么 | 证据 |
|---|---|---|
| `crates/world-sim/src/systems/movement_system.rs` | `MAX_FLOWS_PER_EVENT`/`MovedFlow`/`(total, flows)` 负载整体换成 `MAX_STEPS_PER_EVENT = 64`/`MovedStep { from, to, being }`/`steps u32 + 每步 48 字节`；`run()` 收 `Vec<MovedStep>` 并按 64 分块发多条事件（不截断）；`move_event` 的 subject 改成「最忙出发地（并列按 EntityId 升序）」；单测 21 条 | `cargo test -p world-sim --lib movement_system` → 21 passed |
| `crates/app-api/src/state_view/geography.rs` | `recent_flows` 改成把每条事件的**步**折成区对（同区丢弃），与迁徙事件合并 | `cargo test -p app-api --test state_view` → 17 passed |
| `crates/app-api/tests/state_view.rs` | 流动测试改用 `MovedStep`/新 `movement_payload`，并加一条「旧布局不被误读」的断言路径 | 同上 |
| `tests/population/tests/migration.rs` | 新增 `many_worlds_stop_shuttling_too`：八个世界 × 600 tick，比例上限 45%、总迁徙下限 150、被判世界下限 4 | `just test-population` → 2 passed（11.01 s） |
| `tests/population/baseline.json` | movement_on / world_live / nature_live 三个 `state_hash` 重钉；`reason` 与 `extended_by` 写明为什么 | 门禁打印 `BIT-IDENTICAL to the recorded hash` ×6 |
| `docs/05-domain-runtime-contracts.md` | `movement_system` 行的记录描述改成逐步记名 | 见 §4 |
| `docs/03`、`docs/06`、`docs/09`、`docs/11`、`README.md` | 分别记排期、能力矩阵、未压缩取舍、剩余工作、用户可读摘要 | 见 §4 |

## 3. 实测证据

### 3.1 多世界迁徙（600 tick，每世界实测）

| 世界 | seed | migrations | bounce | 回流比例 | alive |
|---|---|---|---|---|---|
| realistic_earth | 1 | 58 | 16 | 27.6% | 364 |
| realistic_earth | 3 | 79 | 12 | 15.2% | 577 |
| realistic_earth | 7 | 51 | 15 | 29.4% | 552 |
| ocean_world | 5 | 43 | 11 | 25.6% | 485 |
| desert_world | 11 | 11 | 0 | 0% | 13 |
| ice_world | 2 | 0 | 0 | — | 4 |
| jungle_world | 9 | 35 | 2 | 5.7% | 451 |
| high_fantasy | 4 | 38 | 11 | 28.9% | 290 |

合计 315 次迁徙、67 次回流（21.3%）；被判世界 7 个（ice_world 迁徙 0 次，不判比例）。修前单世界读数是 89%（279 / 247）。门禁阈值 45% 留了一倍余量，且 ice_world 这类 0 迁徙世界被显式容忍；`totals >= 150` 与 `judged >= 4` 两条下限防「世界冻住也能过」。

### 3.2 归档体积（真实文件，worldctl 跑 600 tick 后解码 `narrative-archive.bin`）

三个世界各自 `worldctl new` + `tick --ticks 600`，然后按归档文件自身的记录格式逐条解码（脚本 `.tmp\archstat.cjs`，不入库）：

| 世界 | 归档字节 | 记录数 | 覆盖 tick | 每记录 | 每 tick | 步行事件 | 步行步数 | 新负载 | 旧聚合负载 | 放大 | 步行占归档 | 整卷影响 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| realistic_earth 3 | 45,664 B | 421 | 73 | 108.3 B | 5.77 条 / 625 B | 6 | 28（最多 8 步/条） | 1,368 B | 300 B | 4.56× | 4.0% | +2.3% |
| ocean_world 5 | 6,621 B | 68 | 2（世界没跑满 600 tick） | 96.3 B | — | 0 | 0 | 0 B | 0 B | — | 0% | 0% |
| high_fantasy 4 | 22,737 B | 198 | 49 | 114.5 B | 4.04 条 / 463 B | 1 | 2 | 100 B | 44 B | 2.27× | 0.8% | +0.2% |

读法：**一条事件 96–115 字节**（46 字节节头 + kind + actor + subject + place + payload）。逐人记名把步行事件的负载放大到旧聚合格式的 2.3–4.6 倍（每一步 48 字节 vs 每条流 36 字节，且**一条事件现在最多 64 步而不是 8 条流**），但步行事件在三卷里只占归档的 0–4.0%，所以**整卷只涨 0.2–2.3%**。

**规模估算**：约 625 B/tick（类地世界）→ 100 万 tick 约 0.6 GB；`docs/09` 的 OPEN-28 已记「归档不压缩」。这是按单世界线性外推，没有跨世界实测，写进 §7 风险。

**第一版读数**：本节数字是重建 `movement_system.rs` 之后用当前代码重测的，与事故前那一轮的 45,664 B / 421 条 / 28 步 / 4.56× 逐位相同——重建等价有了第二个证据。

### 3.3 六臂基线（seed 1 / 1000 beings / 1000 tick，两次独立进程逐位相同）

| arm | alive/births/deaths | state_hash[:16] | 与基线 |
|---|---|---|---|
| trade_off | 695 / 18 / 323 | `1ae44f77a4c08a80` | 逐位未变 |
| trade_on | 863 / 71 / 208 | `bc8891c5d4318666` | 逐位未变 |
| movement_on | 864 / 74 / 210 | `6abf8af40c69d0a5` | 哈希重钉（旧 `f76ec671…`） |
| world_live | 893 / 10 / 117 | `af4701546808b80a` | 哈希重钉（旧 `be37e5ed…`） |
| forage_only | 885 / 37 / 152 | `ca535f835b6a46d7` | 逐位未变 |
| nature_live | 790 / 18 / 228 | `41acf0c01653e6a9` | 哈希重钉（旧 `4d7e181f…`） |

三个臂换哈希、六个臂计数器全未变，说明改动只在「这个臂里真的有人走动」时进入世界状态。`state_hash = blake3(postcard(WorldState))`（`crates/world-sim/src/projection.rs:163`），事件负载在 `WorldState` 里，所以负载布局一变、走过人的臂就变哈希。

**旧账**：为确认这三个哈希是不是本 job 才动的，我把 `movement_system.rs` 与 `geography.rs` 临时退到 HEAD（JOB-0092 提交版）量了一遍：HEAD 给的是 movement_on `aefb419c…`、world_live `a4b5b802…`、nature_live `9486297b…`，与 baseline.json 里记的 `f76ec671…`/`be37e5ed…`/`4d7e181f…` 已经不一致。即 JOB-0092 引入聚合负载时这三个哈希就该重钉而没钉，因为 `tests/population/tests/baseline.rs:111` 对哈希只打印 `BIT-IDENTICAL to` / `different from`，不作断言。本 job 已对齐。

### 3.4 单测

- `cargo test -p world-sim --lib movement_system` → 21 passed（新增 `a_crowded_tick_is_split_across_several_events`；`a_tick_of_walking_is_recorded_as_one_aggregate_event` 改写为 `…_with_the_being_that_walked`；`a_movement_payload_survives_the_round_trip` 增加「旧 36 B/流布局必须被拒」）。
- `cargo test -p app-api --test state_view` → 17 passed。
- `cargo test -p world-sim` 全 crate：0 failed（含 registry 冲突表，本 job 未改系统写集，冲突数仍 541）。

## 4. 门禁

| 命令 | 退出码 | 关键读数 |
|---|---|---|
| `just verify` | 0 | 189 段 / 3,455 passed / 0 failed / 9 ignored；`check-generated: OK`；`kernel-vectors: OK (3418 bytes, 44 vectors)`；`world-golden` 234 向量零 diff；contracts 1 文件 / 27 passed；studio 79 文件 / 1,166 passed；python 689 passed in 15.72s；`ui-class-check: OK (865 css classes, 743 jsx tokens, 0 orphans, 0 dead blocks)` |
| `just test-population` | 0 | `test-population: 88.8 s wall`；baseline 8 passed（六臂 provenance 全 `BIT-IDENTICAL`）、migration 2 passed、budget 3、coverage 4、money 1、stages 2 |
| `just test-replay` | 0 | `session_persistence` 16 passed；`worldctl golden` 4 passed |
| `just test-e2e-rebuild` | 0 | `E2E SMOKE: PASS exe=studio-host.exe ready_in=0.7s … freshness=ok` |

## 5. 不变量核对

1. **拆分不丢步**：`a_crowded_tick_is_split_across_several_events` 断言 65 个 `SetBeingLocation` 对应 64 + 1 两条事件，步数相加等于走动人数。
2. **纯整数、零随机**：`run()` 未引入浮点与随机；两次独立进程的六臂读数逐位相同。
3. **一处 being 一 tick 最多一次**：`relocations` 的计数断言沿用（65 步对应 65 次 Push，65 个不同 being）。
4. **坏负载不被误读**：`read_movement_payload` 用 `4 + n*48` 精确校验，旧 36 B/流布局与截断负载都返回 `None`。
5. **未放宽既有断言**：`just test-population` 的 band 一个没动（只有三个哈希重钉，哈希本来不是判据）。

## 6. 偏差与取舍

- **负载布局不向后兼容**：旧存档里 `society.beings_moved` 的 36 B/流负载会被跳过（投影少掉那段流动），不报错也不崩。当前没有真实用户存档，`.tmp` 下的演示世界可重建。
- **一条事件最多 64 步**：契约写的是「拆分不截断」，实现是 `chunks(64)`，实测 census 世界一个 tick 通常只有几十步，所以这条路径只在拥挤世界触发（单测用 65 步覆盖）。
- **归档体积只量了三个世界**：`ocean_world` 那卷只覆盖 2 个 tick（世界提前死完），所以「每 tick 字节」只由类地与高魔两卷给出，第三卷只用来说明「没有步行事件的世界整卷不受影响」。
- **迁徙门禁只钉比例**：不钉迁徙总量下限（冰原世界本来就没有可迁之处），只钉「八个世界合计 ≥ 150 次」防冻住。

## 7. 剩余风险

- 归档体积只量了三个世界、且窗口长度不同（w2 只覆盖 2 个 tick），长期外推（每百万 tick 约 0.6 GB）属于估算。
- 逐人记录让单个世界的事件条数上升（极端拥挤世界一个 tick 两条以上），事件流读取端的开销未单独压测。
- 多世界门禁固定 8 个 (archetype, seed) 组合，换生境不能保证同样比例。
- 未做「按人查询历史」的投影视图，本 job 只保证记录本身可重建。

## 8. 交接

- `MovedStep` + `read_movement_payload` 是逐人轨迹的入口：按 `being` 过滤事件即可重建一个人的路线。
- 投影侧 `FLOW_WINDOW_TICKS = 30`、`MAX_FLOWS = 12` 仍是可调参数；地图前端零改动。

提交 `ce54434`（13 个文件，+567 / −139（13 files changed, 567 insertions(+), 139 deletions(-)））
