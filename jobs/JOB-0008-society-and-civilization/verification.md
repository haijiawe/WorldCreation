# JOB-0008-society-and-civilization 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（第一批切片：人口、派系、文明阶段、科技） |

> **绑定提交：`e78b3e4`**（"Land nine batches: model sidecar, universe, economy, society, cognition, fate, agent, training, release"）。
> §3 的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0，4 条金样）、`just test-fault-injection`（exit 0，3/3 窗口 PASS）、`just test-e2e-rebuild`（exit 0，新鲜度门禁通过、真实窗口 `list_worlds` 往返）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 1743 passed / 0 failed / 4 ignored。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-domain/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

> 本文数字绑定本文件写入时的静默工作树。任何后续改动都必须重跑并贴新输出，不得沿用本文数字。
> 收口顺序固定为：静默树 → 跑门禁 → 贴数字 → 立刻提交。

## 1. 结果

- 状态：**completed**（第一批切片：人口、派系、文明阶段、科技）
- 完成时间：2026-11-16
- 对应 contract：`jobs/JOB-0008-society-and-civilization/contract.md`（§4.1–§4.8、§4.7.1 修订 2 与修订 3）
- 结论：人口第一次有了**来源**（出生），而不是只能减少；派系强度由成员数推导；文明阶段单向不可逆；科技按前缀阶梯发现。`world-sim` 从 10 个系统扩到 14 个，测试从 194 涨到 **272**。**postcard 布局改变 → `SchemaVersion` 3→4**。契约里两处字面错误（多出生取 id、付款方是哪本账）在施工中被实现推翻并由我改回契约。

## 2. 变更清单

| 路径 | 变更 | 原因 |
|---|---|---|
| `crates/world-sim/src/society.rs` | 新增：`CivilizationStage`(5)、`TechNode`(8)、`Faction`、`population_at`/`population_total`/`occupied_locations`、`next_being_id`/`being_id_after`、阶段门槛常量、命名音节表 | 本切片全部语义的唯一家 |
| `crates/world-sim/src/state.rs` | `Society` 加 `factions`；`Civilization` 加 `stage`/`stage_since`/`discovered`；`beings` 文档写明"只增不删，死亡只是 `alive=false`" | 布局变更 + 不变量落文档 |
| `crates/world-sim/src/change.rs` | 5 个新 `Mutation`（序数 13..=17）：`AddFaction`/`SetFactionStrength`/`SetCivilizationStage`/`DiscoverTech`/`AddBeing` | 闭合枚举追加 |
| `crates/world-sim/src/applier.rs` | 5 个校验臂 + 落地臂；`AddBeing` 校验 `being_id_after(state, k)` 的派生 id | 只有 intake/cognition 与人口系统能写这些段 |
| `crates/world-sim/src/systems/{population,faction,technology,civilization_stage}_system.rs` | 新增四个系统 id 11..14，全 `ResolveDomains`、全 `parallel_safe: false` | 契约 §4.8 |
| `crates/world-sim/tests/{society,population}.rs` | 新增 20 + 16 个测试 | 守恒、单调、前缀、重排代价 |
| `crates/world-sim/tests/registry_validation.rs` | 10 → 14 系统；冲突集 14 → **40** 条逐项钉死 | 注册表扩大 |
| `crates/world-domain/src/version.rs` | `SchemaVersion::CURRENT` 3 → **4**（含文档三段升级记录、`for stale in [1,2,3]`、serde 断言） | 主理人执行（世界域不在单元可写范围） |
| `crates/world-store/src/{snapshot.rs,tests/saves_sqlite.rs}` | `SUPPORTED_SCHEMA_VERSIONS = &[4]`；`saves_sqlite` 的硬编码 `3` 改为 `SchemaVersion::CURRENT.get()` | 同上，且顺手消灭一处会随版本漂移的字面量 |
| `crates/world-domain/src/envelope.rs`、`tests/envelope_contract.rs` | 冻结 JSON 字面量 `"schema_version":3` → `4`；坏版本探针 `4` → `5` | wire 冻结必须显式 |
| `tests/kernel-vectors/{src/lib.rs,golden/kernel-vectors.txt}` | `Snapshot::new(payload, 4, …)`；golden 重生成，**5 行变化** | 版本进入快照头 |

## 3. 实测证据

**主理人亲自跑的部分**（`CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-main`）：

| 命令/入口 | 退出码 | 关键输出 |
|---|---|---|
| `cargo test -p world-sim --all-targets` | 0 | **272 passed / 0 failed**，13 个 target：lib 168、applier_validation 4、determinism 3、economy 13、events 3、population 16、proposals 10、registry_validation 10、scheduling 3、session_persistence 16、society 20、systems_load_bearing 2、tick_outcome 4 |
| `cargo test -p world-domain -p world-store --all-targets` | 0 | world-domain 78 + 5；world-store 62 + 13 + 17（升版后） |
| `cargo run -p kernel-vectors -- --check`（连跑两次） | 0/0 | `(3418 bytes, 44 vectors)`，幂等 |
| `cargo run -p world-golden -- --check` | 0 | `(234 vectors, 33 archetype/seed worlds)`，**未被布局变更触动** |
| `python jobs\JOB-0000B-doc-fixes\tools\rerun-checks.py` | 0 | 六项全 PASS（modules=24 / cap 95 / headings / 13.x / links / markers 17/17） |

**单元报告的部分**（`s8-society` 与 `s8b-society`，数字我未逐个复跑，标注来源）：

| 命令/入口 | 结果 | 来源 |
|---|---|---|
| `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | exit 0，零警告 | 两个单元都跑过 |
| `cargo fmt -p world-sim -- --check` | exit 0 | 两个单元都跑过 |
| `cargo doc -p world-sim --no-deps` | exit 0 | 单元 |
| `cargo check --workspace --all-targets` | exit 0（中途因 `app-api/src/export/**` 被另一单元半写完而红过一次，非本切片文件） | 单元 |
| `cargo run -p boundary-check -- --rules docs/dependency-rules.json` | `violations=0`，`files_scanned=315`，io-free world-sim 43 文件 **0 命中** | 单元 |

### 3.1 人口曲线（1,000 being × 1,000 tick，seed 1，`realistic_earth`，14 系统）

harness 不在仓库里（`D:\WorldCreation\.tmp\s8\poprun`，独立 workspace，跑完即删），**这是本验证最弱的一环**，见 §7。

| 指标 | 14 系统（本切片） | 13 系统（关掉 `population_system`） | JOB-0007 记录 |
|---|---|---|---|
| alive @1000 | **691** | 673 | 673 |
| births | **18** | 0 | — |
| deaths | **327** | 327 | 327 |
| 真实首死 tick | **190**（逐地点诊断） | 190 | 190 |
| harness 报的首死 tick | 196 | 190 | — |
| 期末 grain | 54,307 g | 55,459 g | 55,459 g |
| stage / factions | `chiefdom`（since tick 24）/ 8 个（86,86,86,87,87,87,86,86） | `band` / 0 | — |

- **守恒恒等式逐 tick 成立**：`1,000 + 18 − 327 == 691`（harness 每个采样点都打印 `CONSERVATION … identity_holds=true`；单元另有一个 400 tick 逐 tick 校验的测试）。
- 关掉 `population_system` 精确复现 673 / 190 / 327 —— 证明**本切片没有改变任何死亡机制**（唯一差异是那 18 对 `AddBeing` + `SetGoodStock`）。
- 为什么只生 18 个：`capacity_for(food_capacity) = food_capacity / 16`，只有两个 climate-0 富谷（各 72→81 人）留出座位；其余 12 个地点一开始就超编。期粮 54,307 g 从来不是约束。
- **`first_death_tick=196` 是 harness 度量口径的错觉**：它用 `alive < initial_alive` 判定首死，而 18 个出生把 alive 抬回去，直到累计死亡超过 18 才触发。逐地点诊断证明真实首死仍是 **tick 190**。这条已写进 §7 当风险，不是本切片的 bug，但**下一个人读这个数字会读错**。

### 3.2 变异证明（5/5，均编译通过、均让指定测试变红、还原后 SHA-256 与仓库逐字节相等）

| # | 变异 | 变红的测试与原文 |
|---|---|---|
| 1 | `civilization_stage_system.rs:93` `>` → `>=` | `only_a_higher_reachable_stage_is_ever_proposed`：`Band was proposed over Band at 0 beings` |
| 2 | `applier.rs:356` 前缀校验置假 | `a_technology_cannot_be_discovered_out_of_order`：`Agriculture without Fire is refused` |
| 3 | `population_system.rs:171` 删 `SetGoodStock`（不扣粮） | `a_birth_is_paid_for_at_the_location_it_happens_in`：`one grain write for the whole location / left: 0 / right: 1` |
| 4 | `applier.rs:291` 删 `EntityKind::Faction` 校验 | `a_faction_id_of_the_wrong_kind_is_refused`：`a settlement id is not a faction id` |
| 5 | `applier.rs:381` 跳过 id 派生校验 | `a_birth_must_use_the_next_issued_id`：`an id from the future is refused` |

每次变异后都 `cargo clean -p world-sim`（`Removed 1887 files, 833.3MiB` / `1627 files, 734.4MiB`）再重建——**不是假绿**。全部只在 `.tmp\s8-mut` 私有副本内进行，仓库本身从未被改。

## 4. 行为覆盖（按注册表口径）

| CAP | 结果 | 证据 / 缺口 |
|---|---|---|
| CAP-050 人口动态、聚合人口、承载容量 | **部分** | 出生有来源（粮食付款 + 座位上限）、死亡仍只由饥饿、守恒式逐 tick 成立、`population_at` 是唯一读数。**没有年龄结构**（`Being` 无年龄字段），承载容量是 `food_capacity/16` 的单常量而非生态推导 |
| CAP-051 派系、势力强度 | **部分** | `Faction` 强度由成员数推导（`STRENGTH_PER_MEMBER_BP=250`）、成员按 `id % n` 确定性划分、上限 8、成派门槛 100 人。**继承与家族谱系未实现**；成员归属的代价是"派系集合变动会重排全部成员"（已钉住） |
| CAP-057 社会发展路径、文明阶段 | **部分** | 五阶段单向阶梯（`>` 严格、有变异证明）、门槛 pop/科技双条件、`stage_since` 记录。**只有一条阶梯、没有多条发展路径** |
| CAP-062 科技、发明、传播、学术 | **部分** | 前缀阶梯强制（跨级被拒，有变异证明）、`discovered` 是 `BTreeSet`。**传播/学术/版本化作品未实现**；后四阶在本切片只进集合、不影响门槛（已写进契约） |

## 5. 确定性和恢复

- Golden/hash：`kernel-vectors` 44 向量（5 行因版本升级变化）、`world-golden` 234 向量（未变）。
- 回放：`session_persistence` 16 个测试全绿；`Society.beings` 只增不删 + id 由状态派生，保证回放不会重发 id。
- 存档 round-trip：`SchemaVersion` 3→4，v1/v2/v3 一律**拒绝**（`for stale in [1,2,3]`），没有 migrator。
- 故障注入：未在本切片内新增窗口（沿用 JOB-0004 的三窗口，仍全 PASS）。
- 未覆盖的边界：同 tick 多地点同时大量出生（上限 56）只有单点测试，没有"56 个出生同时落地"的集成测试。

## 6. 偏差

1. **`being_id_after(state, k)`（修订 3）**：契约 §4.7.1 修订 2 只写 `AddBeing.id == next_being_id(state)`，字面实现会让同 tick 第二个出生必被拒（校验看的是 tick 前状态）。实现与我的契约修正都采用「第 k 个出生 = `being_id_after(state, k)`」，且 `next_being_id == being_id_after(_, 0)`。
2. **付款方是 `Economy.markets[loc].goods[GRAIN].stock`**，不是 `Physical.locations[..].food_stock`。契约 §4.5 的"食物盈余"没点名哪本账，已在 §4.7 校验说明与 `population_system` 模块文档里写清。
3. **`factions` 成员按 `id % n` 推导**（不改 `Being`、不加成员表）——代价是派系集合变动重排全部成员，已有测试钉住并在契约里写明。
4. **`TechNode` 定义在 `world-sim` 内**，不复用 `world-gen::TechId`（`world-sim` 禁止依赖 `world-gen`）。两套枚举目前各自维护，是已知重复。
5. **冲突集从 14 涨到 40**，契约原本只说"重算"，我已把 40 写进契约。
6. **`saves_sqlite` 里硬编码的 `supported == 3`** 已改为 `SchemaVersion::CURRENT.get()`：一个数字一个家，避免下次升版在无关测试里爆。
7. 单元报告与契约的两处措辞差异（`first_death_tick` 196 vs 190）不是偏差，是 harness 口径；已记录在 §3.1 与 §7。

## 7. 未验证与风险

- **人口 harness 不在仓库、不在 CI**：`.tmp\s8\poprun` 是独立 workspace（path 依赖 world-sim/world-gen/perf-baseline），跑完即删。§3.1 的数字**无法由门禁复现**，只能靠"关掉 `population_system` 精确复现 673/190/327"这条对照来支撑因果。**下一个人要么把它搬进 `tests/performance`，要么不要引用这些数字。**
- **`first_death_tick` 口径误导**：harness 用 `alive < initial_alive` 判首死，出生会把它推后 6 tick。若将来有人用这个字段做验收，会得出错误结论。
- **同 tick 56 个出生**的上限只有单元级测试，没有集成级证据。
- **跨平台确定性**仍无取证（无 WSL 发行版、无 docker）。
- **CI 从未真跑**（无 remote）。
- **阶段门槛的数值**（50/500/5000/50000）是设计初值，没有标定；人口 691 意味着本基线只能走到 `chiefdom`，`state`/`empire` 在本 C1 形状下不可达。
- **`TechNode` 与 `world-gen::TechId` 双份维护**会漂移。

## 8. 安全与性能

- `world-sim` 仍是 `io_free: true`，`boundary-check` 机器证明 43 个 `.rs` 文件 0 个 IO 命中；确定性红线 0 token。
- 本切片**没有新增任何杀死 being 的路径**（`the_society_systems_never_kill_anyone`、`births_never_kill_anyone`），死亡仍只由 `needs_system` 产生。
- 性能：4 个新系统 cadence 24/12/24/24，`world-sim` 全量测试 272 个仍在秒级；本切片未做 C1 复测（人口曲线 harness 是唯一的性能侧证据，见 §7）。

## 9. 关闭

- 是否允许后续 job 依赖本结果：**yes**（JOB-0009 的 `decide_intent` 可读 `Society`；JOB-0013 的导出可依赖 v4 存档）。
- 标记 completed 的依据：§3 主理人自跑的两组测试 exit 0、§3.2 五条变异各自让指定测试变红、§3.1 的对照组复现旧基线。
- 回滚点：`05a1593`。
- 需要重新评估的 ADR/未决事项：阶段门槛标定（是否该按 C1 形状重新定）、`TechNode`/`TechId` 是否合并、人口 harness 是否进 `tests/performance`。
