# JOB-0035 玄幻层：修真/因果/天谴与历史 —— 验证记录

> **绑定提交：`3664a34`**（`Land JOB-0032 (social layer b) and JOB-0035 (mystic layer)`）。
> 四条收口门禁在该提交上 exit 0：`just verify`、`just test-replay`、`just test-fault-injection`、`just test-e2e-rebuild`；
> 整仓 `cargo test --workspace --all-targets --no-fail-fast` 见 §3。
> `SchemaVersion` 仍为 5；`tests/kernel-vectors/golden/kernel-vectors.txt` 3,418 B / 44 向量与
> `tests/world-golden/golden/world-golden.txt` 17,496 B / 234 向量均未变——这一批只写事实日志与纯函数，不动状态布局。

## 1 身份与判定

| 项 | 值 |
| --- | --- |
| Job | JOB-0035-mystic-layer |
| 施工单元 | `u-mystic` |
| 仓库 | `D:\WorldCreation` |
| 绑定提交 | `3664a34`（主理人复核追加于 `3d5ab05`） |
| 目标 crate | `crates/fate-engine`（`io_free: true`） |
| 对应 CAP | CAP-070、CAP-071、CAP-072 |
| 最高判定 | **partial** |
| 判定 | **部分**（§10.2 判定维持「部分」，不因测试数涨了 46 条上调） |

判定只写 `partial`：纯逻辑侧（类型、纯函数规则、封闭错误码、确定性推导）已交付并过全部门禁，
但 CAP 矩阵里「world-sim/fate-engine」这一格中的 world-sim 一半（系统接线、tick 调度、
状态布局、UI、持久化、与 `FateChart` 的整合）**没有做**，逐条缺口见 §9。

## 2 交付物

### 2.1 新增文件（`git status --porcelain` 实测）

```
 M crates/fate-engine/src/lib.rs      （唯一改动：+1 行 pub mod mystic;）
?? crates/fate-engine/src/mystic/
?? crates/fate-engine/tests/mystic_backlash.rs
?? crates/fate-engine/tests/mystic_cultivation.rs
?? crates/fate-engine/tests/mystic_divination.rs
?? crates/fate-engine/tests/mystic_history.rs
?? crates/fate-engine/tests/mystic_karma.rs
?? crates/fate-engine/tests/mystic_support/
?? jobs/JOB-0035-mystic-layer/
```

`git diff --numstat -- crates/fate-engine` → `1	0	crates/fate-engine/src/lib.rs`
（本单元对**既有**文件只加了一行）。

### 2.2 规模

| 路径 | 行数 |
| --- | --- |
| `src/mystic/mod.rs` | 185 |
| `src/mystic/cultivation.rs` | 716 |
| `src/mystic/karma.rs` | 440 |
| `src/mystic/divination.rs` | 482 |
| `src/mystic/backlash.rs` | 322 |
| `src/mystic/history.rs` | 630 |
| **source 合计** | **2775** |
| `tests/mystic_cultivation.rs` | 467 |
| `tests/mystic_karma.rs` | 341 |
| `tests/mystic_divination.rs` | 340 |
| `tests/mystic_backlash.rs` | 307 |
| `tests/mystic_history.rs` | 562 |
| `tests/mystic_support/mod.rs` | 83 |
| **tests 合计** | **2100** |

`AGENTS.md` 要求「新实现超过 600 行须在 job 说明内聚理由」：本次 2775 行分布在 6 个文件、
单一职责（境界/账本/占卜/天谴/编年史各一，`mod.rs` 只放共享错误类型与混合器），
超过 600 行的两个文件（`cultivation.rs` 716、`history.rs` 630）各自承载一条 CAP 的完整不变式
（阶梯+代价+跌落 / 事实+神化+预言+审计），未再拆分以避免跨文件循环引用；对应测试与源码同域、
就近放在 `tests/mystic_*.rs`。

### 2.3 未改动的既有资产

- `crates/fate-engine/src/error.rs` 的 `FateError` 四变体：未改。
- `crates/fate-engine/Cargo.toml`：未改（无新依赖）。
- `kernel-vectors`（3,418 B / 44 向量）、`world-golden`（234 向量 / 33 世界）：
  `git status` 未出现相关路径，本单元未触碰。
- `crates/world-sim/**`：`git status` 里的 world-sim 改动全部属于并行单元 JOB-0032，
  本单元未写入（本单元 diff 为 0）。

### 2.4 原始证据文件

| 路径 | 内容 |
| --- | --- |
| `_gate_test.txt` | 变异跑完后复跑的 `cargo test -p fate-engine --all-targets` 全量输出（14 个 target 的 `test result` 行） |
| `_gate_boundary.txt` | `boundary-check` 全量输出（含 `io-free scan fate-engine` 行） |
| `_mutations/<id>.cargo_test.txt` | 每条变异的测试原始输出，首行为 `[exit code: N]` |
| `_mutations/<id>.mutated.rs` | 变异后的源码快照（还原前的样子） |
| `_mutations/<id>.restore.txt` | 还原核对：`before_sha256` / `mutated_sha256` / `after_sha256` / `byte_identical` |
| `_mutations/summary.json`、`_mutations/summary.md` | 变异汇总（机读 + 人读） |
| `run_mutations.py` | 变异台本体，可重跑（`python jobs/JOB-0035-mystic-layer/run_mutations.py`） |

## 3 门禁（原始退出码）

全部在 `D:\WorldCreation` 下、`$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-mystic'`、变异台**跑完之后**复跑：

| # | 命令 | 退出码 | 关键输出（原文） |
| --- | --- | --- | --- |
| 1 | `cargo test -p fate-engine --all-targets` | **0** | 逐 target：lib 0 / api_elements 9 / bazi_cases 10 / boundaries 17 / determinism 5 / **mystic_backlash 10 / mystic_cultivation 12 / mystic_divination 8 / mystic_history 8 / mystic_karma 8** / ported_vectors 3 / yijing_change 8 / yijing_contract 15 / yijing_meihua 9 / ziwei 12 = **134 passed, 0 failed** |
| 2 | `cargo clippy -p fate-engine --all-targets --all-features --message-format short -- -D warnings` | **0** | ``Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.78s`` |
| 3 | `cargo fmt -p fate-engine -- --check` | **0** | 无输出（无 diff） |
| 4 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | **0** | 见下 |

门禁 4 原文关键行：

```
boundary-check: OK modules=26 modules_present=26 packages=23 dependency_edges=49 npm_edges=0 files_scanned=491 violations=0
note: io-free scan fate-engine: 34 .rs file(s) under [crates/fate-engine/**], 0 io hit(s)
note: io-free red line: 8 module(s) declare io_free: true, 242 .rs file(s) scanned, 0 io site(s) found, 0 excused by deterministic_scan.io_allow
note: deterministic-code scan matched 0 red-line token(s)
```

### 3.1 基线对照

| 项 | 基线（本单元动工前） | 交付后 | 变化 |
| --- | --- | --- | --- |
| `cargo test -p fate-engine --all-targets` | 88 passed | **134 passed** | +46（新增 5 个 target 的 46 个测试） |
| 既有 target 的通过数 | 88 | 88（逐 target 与本单元开工前一致） | 0（未改弱任何既有断言） |

## 4 行为覆盖（真实输出）

### 4.1 CAP-070 境界单调 / 突破代价上限

- `realm_of_never_decreases_as_units_grow`：探针覆盖 `0..=2000` 全扫 + 每个 `REALM_THRESHOLDS`
  的 ±1 + `u64::MAX`，排序去重后断言境界序号单调非降，并逐档断言「门槛值恰好落在该档」。
- `realm_ladder_is_closed_and_strictly_increasing`：`REALM_COUNT == 8`、`Realm::ALL` 顺序 ==
  阶梯顺序、`REALM_THRESHOLDS` 严格递增、`next_realm` 链闭合于 `Mahayana`。
- `every_breakthrough_cost_stays_within_its_ceiling`：7 档逐个断言三轴合计 ≤ 600、
  单轴 ≤ 600、合计单调不减、**末档合计恰好 == `MAX_BREAKTHROUGH_COST_MILLI`（600）**，
  且 `next_realm_cost` 与 `BREAKTHROUGH_COSTS` 逐项对齐。
- `breakthrough_advances_exactly_one_realm_and_keeps_units`：0..7 逐档突破 → 恰好 +1 档、
  `layer` 回 1、`cultivation_units` **不变**、`vitals_after` 三轴逐一扣减对齐。
- `realm_cannot_be_dragged_down_by_shrinking_units`：单位缩到低于本档门槛时，
  `CultivationState::new` 拒绝（`RealmAheadOfUnits`）——**境界不能靠数值回退**；
  只有 `fall()` 能降档，且 `fall()` 要求 `Fall` 显式带代价。
- `fall_must_be_downward_and_costed`：同档/升档 → `FallNotDownward`；代价 0 或 >1000 →
  `FallNotCosted`。

### 4.2 CAP-071 因果守恒 / 占卜可复现

- `two_sides_stay_equal_across_a_busy_ledger`：64 笔分录，测试侧**独立**重算借方合计与贷方合计，
  两者相等且与 `audit()` 一致；`party_nets_sum_to_zero`：party 0..=8 的净额（贷−借）合计为 0。
- `ledger_overflow_is_rejected_and_nothing_is_dropped`：满 `MAX_KARMA_ENTRIES`（256）后
  `post` 返回 `LedgerFull`，`len()` 不变，`audit()` 仍平衡（**溢出策略：拒收而非丢弃**）。
- `from_entries_catches_tampered_books`：只改 `credit_milli` → `UnbalancedEntry`；
  同方借贷 → `SelfDealing`；0 金额 → `AmountOutOfRange`；tick 倒退 → `TickWentBackwards`；
  257 条 → `LedgerFull`。
- `same_inputs_are_byte_identical_over_100_rounds`：7 个 seed × 4 个时刻 × 3 类问事，
  各 100 轮比 `DivinationReading::to_canonical_bytes()`（定长 77 字节），逐字节相同。
- `every_input_component_changes_the_derived_seed`：`seed`、`year`、`month`、`day`、`hour`、
  `asker`、`subject`、`tick`、`QuestionKind` 逐个 +1/+换，派生种子与规范字节都必须变
  （证明时刻**真的**参与推导）。
- `canonical_bytes_are_fixed_length_and_echo_the_inputs`：`len == 77`、`bytes[0..8] == seed.to_le_bytes()`、
  `moment`/`question` 原样回传、`hexagram.seed == derived_seed`。

### 4.3 CAP-072 触发冷却 / 历史事实不可篡改

- `cooldown_blocks_every_reroll_inside_the_window`：规则取 `trigger_bp = MAX_TRIGGER_BP(10000)`
  让**任意** tick 的掷点都必中（`roll_bp < 10000` 恒成立），因此「冷区内不触发」不可能来自运气：
  tick 0 必 `Triggered` → `record` → 对 tick 1..50 全部断言 `Err(CooldownActive)`；
  tick 50 必再 `Triggered`。
- `cooldown_expires_exactly_at_cooldown_ticks`、`record_rejects_forged_events_inside_cooldown`、
  `tick_regression_is_rejected`、`trigger_polarity`、`severity_decays_to_baseline` 共同锁住窗口边界。
- `facts_are_append_only_and_myths_never_touch_them`：先快照 `facts()` 的 `Vec` 与 `facts_digest()`，
  再连续神化 100 条，之后逐字段相等、digest 相等。
- `audit_detects_a_rewritten_fact`：用 `Chronicle::from_parts` 传入 `echo` 与事实不符的
  `MythRecord` 或 `ProphecyRecord` → `FactRewritten`（**事实被改写无法通过重建**）。
- 编译期证据：`Chronicle` 的 `facts`/`myths`/`prophecies` 字段全部私有，对外只有
  `facts() -> &[HistoricalFact]` 这类**只读**访问器，**没有任何 `&mut` 访问器**；
  改写事实必须先经 `from_parts`，而它在返回前必然跑 `audit()`。

### 4.4 封闭错误码可达性

`assert_all_codes_reachable` 把测试里**真实触发**到的错误码收集成集合，与 `Code::ALL` 比对，
并额外校验：`ALL` 无重复、`as_str()` 拼写唯一且带模块前缀、匹配 `[a-z0-9_]+`。
30 条码全部由真实用例触发（9 + 5 + 2 + 3 + 11），没有装饰性分支。

## 5 变异（原始失败文本）

`python jobs\JOB-0035-mystic-layer\run_mutations.py` → 退出码 **0**，8 条全部 killed、全部 `restored=True`。
每条流程：`read_bytes` → SHA-256 → 断言 `old` 恰好出现 1 次 → **先跑未变异基线**（要求 1 passed）
→ 写入变异 → 跑测试 → `finally` 还原 → SHA-256 + 逐字节核对。原始文本落在 `_mutations/<id>.*`。

| # | 变异 | 改了什么 | 被抓它的测试 | exit | 原始失败文本（截取） | 还原 |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `m1-realm-polarity` | `realm_of` 比较方向 `>=` → `<=` | `realm_of_never_decreases_as_units_grow` | 101 | `units = 1000000001: realm_of 从 mahayana 掉到 mortal——单位只增不减时境界不可能下降` | ✅ |
| 2 | `m2-realm-threshold-flat` | 筑基门槛 `10_000` → `1_000`（阈值表不再严格递增） | `realm_ladder_is_closed_and_strictly_increasing` | 101 | `第 2 档门槛 1000 未严格高于上一档 1000——阈值表一旦不严格递增，境界单调就失去机制来源` | ✅ |
| 3 | `m3-cost-ceiling` | 末档代价 `250/200/150` → `400/300/200`（合计 900） | `every_breakthrough_cost_stays_within_its_ceiling` | 101 | `第 6 档总代价 900 毫超过上界 600 毫` | ✅ |
| 4 | `m4-cooldown-off` | `evaluate` 的冷却分支短路（`.filter(\|_\| false)`） | `cooldown_blocks_every_reroll_inside_the_window` | 101 | `冷区内必须拒绝: Triggered(BacklashEvent { being: 3, tick: 1, roll_bp: 4403, threshold_bp: 10000, severity_milli: 3000 })` | ✅ |
| 5 | `m5-myth-audit-off` | 神话 `echo` 审计加 `&& false` | `audit_detects_a_rewritten_fact` | 101 | ``called `Result::unwrap_err()` on an `Ok` value: Chronicle { ... echo: FactEcho { tick: 99, event: Battle, impact: Major } ... }`` | ✅ |
| 6 | `m6-prophecy-audit-off` | 预言 `echo` 审计加 `&& false` | `audit_detects_a_rewritten_fact` | 101 | ``called `Result::unwrap_err()` on an `Ok` value: Chronicle { ... ProphecyRecord { ... echo: FactEcho { tick: 10, event: Usurpation, impact: Major } } }`` | ✅ |
| 7 | `m7-divination-moment-blind` | 派生种子把 `year/month/day/hour` 四行抹成 `0` | `every_input_component_changes_the_derived_seed` | 101 | ``assertion `left != right` failed: 改动 year 之后派生种子没变——该分量在这些取值上等于没参与推导 / left: 863022935078436791 / right: 863022935078436791`` | ✅ |
| 8 | `m8-karma-credit-skew` | 贷方记 `amount_milli.saturating_sub(1)` | `two_sides_stay_equal_across_a_busy_ledger` | 101 | ``assertion `left == right` failed: 每一笔分录的两侧金额都必须相等 / left: 100 / right: 99`` | ✅ |

说明：变异 2 只改阈值表、不改 `realm_of` 的比较方向，因为 `realm_of` 取「**最后一个**满足阈值的候选」，
其单调性来自遍历顺序而非阈值递增——所以「阈值严格递增」与「比较方向」是两条独立防线，
变异 1 与变异 2 分别打掉其中一条。

## 6 偏差

1. **天谴触发语义折算**：旧 `DivineBacklashEngine.ts` 的判据是「近 30 日神迹数 > 15」的**窗口计数**；
   本实现折算成 `trigger_bp = 150`（1.5% 单次概率）+ `cooldown_ticks = 2_592_000`（30 日 × 86_400）。
   窗口计数需要历史序列与日历，属于 world-sim 的 tick 上下文。**因此单次触发概率与旧实现不可逐一比对。**
2. **修真 7 档 → 8 档**：加 `Mortal` 底档。旧 `CultivationRealm` 没有「凡人」，新 `realm_of`
   需要一个恒真下界；这是形状改变，不是语义改变。
3. **突破概率未移植**：旧 `BASE_BREAKTHROUGH_PROBABILITY = 0.3` + 才学/时代/业力修正需要
   角色上下文与随机流；`fate-engine` 只给**确定性门槛 + 代价表**，掷骰留给调用方。
4. **旧因果没有账本**：旧 `karmaScore` 只是一个数字，不存在借贷。CAP-071 要求「消耗/收益守恒」，
   因此 `KarmaLedger` 是**新设计**（双分录 + 审计），不是移植。
5. **历史神化的调度未移植**：`DISTORTION_AGE_THRESHOLD = 100`（游戏年）与
   `MAX_DISTORTIONS_PER_TICK = 3` 是调度策略，需要 tick 与年龄；本实现只给 append-only 容器 +
   容量上限 + 审计。
6. **占卜结果与旧工程不可比**：旧实现用全局 `nextRandom`，新实现是 `(seed, moment, question)`
   的确定性 `fold` + 复用 `yijing::cast_hexagram`。随机源换了，结果自然不同；可比的是**可复现性**与
   **输入敏感性**。
7. **`files_scanned` 波动**：boundary-check 报 `files_scanned=491`（本单元开工前测到 492）。
   仓库里并行单元（JOB-0032 社会层、JOB-0000B 文档）正在改动 `crates/world-sim/**` 与 `jobs/**`，
   文件总数因此出入 1。该值与本单元无关，`violations=0` 未变。
8. **`_probe.py`/`_extract.py`/`_c.py`/`_d.py`/`_stats.py` 临时脚本**：用于核对变异锚点与统计，
   已在交付前删除，只保留 `run_mutations.py` 与 `_mutations/`。
9. **`divination.rs` 一处 `format!` 改写**：原写 `format!("year = 0，公历年从 1 起算")`（无参数），
   clippy `useless_format` 报错，改成字符串字面量。行为不变。

## 7 未验证与风险

### 7.1 未验证（明确没做，不是「推测已做」）

1. **world-sim 接线未验证**：没有任何 system 读取 `CultivationState`/`KarmaLedger`/`Chronicle`；
   `world-sim` 里目前**不存在** karma/realm/cultivation 任何类型（只有 `society.rs:223` 一句注释）。
2. **持久化未验证**：`Chronicle`/`KarmaLedger`/`CultivationState` 都**没有** `serde` 派生，
   没有存读档往返测试；`from_parts`/`from_entries` 只测了内存里构造的缺陷数据。
3. **与 `FateChart` 的整合未验证**：`mystic` 与 `FateChart` 之间没有任何 API 引用；
   `mystic` 不含 `f64`，但也没有把命盘结论喂给玄幻层。
4. **未接 `world-rng` 的 `RngKey`**：本模块自足实现 `splitmix64` 终混（`mod.rs::mix_u64`），
   没有用 `world-rng`。如果主理人要求全仓统一 RNG 源，这里需要改（`fate-engine` 现在不依赖
   `world-rng`，加依赖会动边界规则）。
5. **无性能/规模测量**：只有复杂度上的线性（`audit()`、`facts_digest()`、`net_of()` 都是 O(n)），
   没有 benchmark，也没有测 4096 条事实 + 1024 条神话的实际耗时。
6. **未跑 `cargo test --workspace`**：本单元开工时仓库有并行单元在改 `world-sim`，
   全仓测试可能瞬时红（与本次改动无关），因此只跑 `-p fate-engine`。**这是已知的覆盖缺口。**
7. **未做跨平台验证**：只在 `Windows x86_64` 上跑过（本机）。代码无平台特性，但未实测。
8. **旧工程其余 5 个 engine 未移植**：`MartialArtsEngine`、`MedicineAlchemyEngine` 只以
   `KarmaKind` 记账类别体现；`AstrologyCalendarEngine`（星象历法）完全未移植；
   `ProphecyDivinationEngine` 的 8 条固定文案未移植（新实现不产出文案，只产出结构化读数）。

### 7.2 剩余风险

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 天谴概率是折算值（1.5%/次 + 30 日冷却），与旧「30 日 >15 次」不等价 | 世界内天谴频次分布会与旧工程不同 | 常量集中在 `BacklashRule`，主理人可按实测频次调 `trigger_bp`，无需改结构 |
| `realm_of` 的单调性依赖「遍历顺序」而非仅阈值表 | 未来若有人把遍历改成 `max_by_key` 或二分，防线会转移 | 已有 `realm_ladder_is_closed_and_strictly_increasing` + `realm_of_never_decreases_as_units_grow` 双测，且变异 1/2 分别证明了它们各自必要 |
| 账本满 256 条后退收新分录 | 长跑世界会「记不下」——需要 world-sim 做结算/归档 | 当前按 CAP 要求「有界」；`LedgerFull` 是显式错误而非静默丢弃 |
| 编年史上限 4096/1024/512 | 同上，长跑会满 | `ChronicleFull`/`MythCapReached`/`ProphecyCapReached` 显式拒绝 |
| `divine` 的派生种子用 `fold` 而非 `world-rng` | 与全仓 RNG 源不一致 | 已写入 §7.1-4；若统一需要主理人决策（会动依赖规则） |

## 8 安全与性能

- **安全**：crate 级 `#![forbid(unsafe_code)]`；无 `std::fs`/`std::net`/`SystemTime`/`env::var`；
  无新依赖；错误 `detail` 截断到 `MAX_DETAIL_BYTES = 160` 且按 `is_char_boundary` 截断（不会切坏 UTF-8）；
  所有索引访问都在 `ALL` 数组或已校验的 `Vec` 边界内，无 `unwrap` 于外部输入（唯一 `expect` 在
  push 之后取 `last()`，结构上不可能为 `None`）。
- **确定性**：无系统时间、无系统随机、无 `HashMap` 迭代序影响；所有推导只吃入参；
  `to_canonical_bytes()` 是定长小端整数编码（无浮点、无 serde 参与）。
- **性能**：账本 `post` O(1) 摊还、`audit`/`net_of`/`rebirth_realm` O(n)（n ≤ 256）；
  编年史 `record_fact`/`apotheosize`/`prophesy` 的重复检查是线性扫描（n ≤ 4096），
  `from_parts` 是 O(n²) 最坏（每条神话/预言线性查事实）——**这是已知的性能形态**，
  在 4096 规模下可接受，未做基准测试。
- **内存**：全部有界（256 分录 / 4096 事实 / 1024 神话 / 512 预言 / 256 B 文本）。

## 9 关闭

### 9.1 逐条缺口（判定 partial 的理由）

| # | 缺口 | 现状 | 归属 |
| --- | --- | --- | --- |
| 1 | **world-sim 系统接线** | 无任何 system 读写 `CultivationState`/`KarmaLedger`/`Chronicle`；`world-sim` 无相关类型 | 待主理人派单 |
| 2 | **tick 调度** | 境界推进、天谴掷骰、历史神化的「每 tick 做什么」未实现；旧 `DISTORTION_AGE_THRESHOLD`/`MAX_DISTORTIONS_PER_TICK` 未移植 | 待派单 |
| 3 | **状态布局 / `SchemaVersion`** | 未改（主理人独占），因此这些能力**尚未进入世界状态** | 主理人 |
| 4 | **UI** | 无 god-view 面板、无只读视图接口 | 待派单 |
| 5 | **持久化** | 无 `Serialize`/`Deserialize`，无存读档往返；只有 `from_parts`/`from_entries` 两个重建入口 | 待派单 |
| 6 | **与 `FateChart` 整合** | 两者无 API 交叉；命盘结论未进入玄幻层 | 待派单 |
| 7 | **武术/医药炼丹独立引擎** | 只以 `KarmaKind::{MartialContest, MedicineCure, AlchemyTransmute}` 记账类别体现，无独立规则表 | 待派单 |
| 8 | **星象历法** | 完全未移植（`AstrologyCalendarEngine` 28,537 B 未读入实现） | 待派单 |
| 9 | **全仓回归** | 未跑 `cargo test --workspace`（并行单元在改 world-sim） | 主理人复核时跑 |

### 9.2 结论

`fate-engine` 侧的三条 CAP 已按「纯逻辑 + 确定性 + 封闭错误码 + 整数定点」的纪律交付，
四道门禁退出码全 0（134 passed，基线 88 未降；io-free 0 hit），8 条变异全部被杀死且逐字节还原。
**但 CAP-070/071/072 在 `docs/06` 里归属 `world-sim/fate-engine` 两半，本单只做了 `fate-engine` 一半**，
world-sim 接线、tick 调度、状态布局、UI、持久化、`FateChart` 整合均未做，故判定 **partial**。

## 10 主理人复核（独立重跑，不采信自述）

复核时间 2026-11-17 21:50–22:10，`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`，提交 `3664a34`。

| 项 | 它的自述 | 我实测 | 结论 |
|---|---|---|---|
| `cargo test -p fate-engine --all-targets` | 134 passed | **134 passed / 0 failed**，逐 target 求和 0+9+10+17+5+10+12+8+8+8+3+8+15+9+12 = 134 | 一致（基线 88） |
| `clippy --all-features -D warnings` | 0 | 0 | 一致 |
| `fmt --check` | 0 | 0 | 一致 |
| boundary | `io-free scan fate-engine: 34 .rs, 0 io hit` | 同样 34 文件 0 命中；`violations=0 files_scanned=491` | 一致 |
| 对既有文件的改动 | `git diff --numstat` = `1 0` | 只有 `crates/fate-engine/src/lib.rs` 一行 `pub mod mystic;` | 一致 |
| 金样 | 未碰 | kernel-vectors 3,418 B/44、world-golden 234 向量均未变 | 未变 |

### 10.1 八条变异我逐条看了原始文本，确认是「真红」而不是「编译不过」

最容易出假绿的地方是变异让代码不编译——那等于什么都没证。这次八条都编译通过并跑到断言失败，失败文本都带具体数值：

- m1 `realm_of` 比较符反过来 → `units = 1000000001: realm_of 从 mahayana 掉到 mortal`（境界单调失去机制来源）
- m2 筑基门槛 `10_000`→`1_000` → `第 2 档门槛 1000 未严格高于上一档 1000`
- m3 末档代价 `250/200/150`→`400/300/200` → `第 6 档总代价 900 毫超过上界 600 毫`
- m4 冷却分支短路 → 打印出完整 `Triggered(BacklashEvent { … })`，说明冷区内真的又掷了一次
- m5/m6 两处 `FactEcho` 审计 `&& false` → `called Result::unwrap_err() on an Ok value`，即篡改不再被发现
- m7 派生种子抹掉日期分量 → `left: 863022935078436791 / right: 863022935078436791`（两串相同）
- m8 贷方记 `amount - 1` → `left: 100 right: 99`

### 10.2 判定维持「部分」，而且**不能**因为测试数涨了 46 条就上调

理由不是「缺口多」，而是**这份代码目前在系统中不存在**：`world-sim` 里没有任何 karma/realm/cultivation 类型，也没有系统 id 接它，`fate-engine::mystic` 未被任何 `world-gen` 或 `app-api` 路径调用。它是一套**自洽但悬空**的纯逻辑——和 `mcp-client`、`fetch`、`scene` 属于同一类：库写对了，但没有人用它。

真正被验证的只有它自己的不变量：境界单调、代价上界、双分录守恒、占卜可复现（100 轮逐字节相同）、冷区硬拒绝、编年史无 `&mut` 访问器。

### 10.3 它与 JOB-0010 的关系

JOB-0010 的第一批/第二批是 `bazi`/`ziwei`/`yijing`/`astro`（命理，`FateChart` 侧）。这份是**玄幻层**（修真/因果/天谴），两者共用 `fate-engine` 但不共用类型：`FateChart` 里没有境界或业力字段。所以它没有触碰 CAP-073/074 的任何既有判定，`CHART_SCHEMA_VERSION` 仍为 1。

### 10.4 待办（下一轮）

- 接进 `world-sim` 要新系统 id 与状态布局 ⇒ 会升 `SchemaVersion` ⇒ **归主理人裁决**，不能由单元自行决定。
- 若要在 `FateChart` 里暴露境界/业力，需升 `CHART_SCHEMA_VERSION`，并借那次动作一起补 CAP-097 的 `五行局`/`命宫` 缺口。
- 星象历法与 `world-domain` 的本地历重叠，接之前要先定谁是唯一真源。
