# perf-baseline 批次 独立复核报告（auditor）

status: hand_back

一句话原因：被复核交付物里有一条**在 release 档必红**的测试断言（`tests/performance/tests/harness.rs:221` 写死「4 个阶段有数」，实际已是 5），而修复要改 `tests/performance/tests/harness.rs` —— 在我这个只读 Boundary 之外，故交回。

复核对象：`jobs/perf-baseline-w0-w1-w2/` 的 W0/W1/W2 三批交付。
工作目录 `E:\GitHub\我的项目\WorldCreation-main`（无 `.git`，本机无 PowerShell 7）。
**本报告不采信** `verification.md` 与 `evidence/w2-ab-summary.md` 的任何数字，全部重新取。

---

## A. 文档口径（W0）

### A.1 七个代码事实（全部自己查证，不抄文档）

| # | 事实 | 权威值 | 文件:行 |
|---|---|---|---|
| 1a | `SchemaVersion::CURRENT` | **21** | `crates/world-domain/src/version.rs:104` |
| 1b | `SUPPORTED_SCHEMA_VERSIONS` | **`&[21]`**（仅当前版本，无迁移） | `crates/world-store/src/snapshot.rs:82` |
| 2 | 出货系统数 `ALL_META.len()` | **47** | `crates/world-sim/src/systems/mod.rs:289`；:426-427 有断言 |
| 3 | `WorldState` 字段数 | **12** | `crates/world-sim/src/state.rs:149-189` |
| 4 | `generate_handler!` 命令数 | **42** | `apps/studio/src-tauri/src/lib.rs:194-237`（195–236 行逐条计数 = 42） |
| 5a | kernel-vectors 条数 | **50**（4086 B） | `tests/kernel-vectors/src/lib.rs:62`；文件 51 行 = 表头 1 + 50 |
| 5b | world-golden 条数 | **234** | `tests/world-golden/src/lib.rs:64,67,85,94-95`；文件 235 行 = 表头 1 + 234 |
| 6 | 人口臂 `ARMS` | **6** | `tests/population/src/lib.rs:258-265` |
| 7 | `default_registry().parallel_conflicts().len()` | **887** | 钉在 `crates/world-sim/tests/registry_validation.rs:428-431`；我实跑该测试 passed |

`WorldState` 的 12 个字段：meta / physical / ecology / economy / society / civilization / polity / narrative / system_state / material / rules / world_ruleset。

补充事实（用于判文档）：

- `systems/mod.rs:345` 的 `default_registry()` = `default_registry_where(|_| true)`，系统实例 47 个（:364-412）。
- 系统 id 实际占用 1–39 与 43–50；**id 40–42 从未分配**；id 15 是 `CognitionSystem`，定义在 `crates/world-sim/src/cognition.rs:94`（不在 systems/ 目录里）。
- `Stage::COUNT = 9`，但有系统的只有 5 个：Sense 1 / DerivePhysical 1 / DecideLocal 4 / CommitFacts 3 / ResolveDomains 38（合计 47）。

### A.2 八个文件的抽查

| 文件 | 结论 | 依据 |
|---|---|---|
| `docs/05-domain-runtime-contracts.md` | **写对了** | :364「payload schema 当前为 21」、:377「schema_version = 21」、:387「SUPPORTED_SCHEMA_VERSIONS = &[21]」、:441「十二字段」并逐段列出 |
| `docs/10-performance-budgets-and-transport.md` | **部分写错** | schema 段对（:33）；但 **:113 仍写「逐系统覆盖是 6/47」**，与 W1 之后的 47/47 及同批改过的 `docs/06` CAP-027 直接矛盾；:133-135「上表仍然缺三块」里的①分阶段归因、②自然层 18/19 亦已被覆盖 |
| `docs/01-architecture.md` | **写对了** | :3「47 个出货系统、SchemaVersion 21」、:270「50 条向量」、:271「234 条向量」 |
| `docs/07-studio-ui-and-projection.md` | **写对了** | :3「当前宿主注册 42 条 Tauri 命令」，与 lib.rs 实测一致 |
| `docs/14-execution-spec-v2.md` | **写对了** | :40「12 字段（9 基础段 + material + rules + world_ruleset）」、:41「47 个系统」 |
| `docs/06-feature-matrix.md` CAP-027 | **写对了** | :31「出货系统 47 个，逐系统有数字 47 个」，列出 5 个有系统的阶段与 4 个无系统阶段，C1/C2/C3 状态齐全 |
| `README.md` | **主体写对，两处需注意** | :76「50 条内核向量 / 4086 B」「33 个世界 × 7 条 = 234 条」✓；:77「四十二条已注册 IPC」✓；:74「47 个出货系统（id 1–39 与 43–50）」✓。但 **:112 仍写「人口门禁现在是四臂」**（同文件 :78 已写六条）；:74「23 个 workspace 成员」现为 24 |
| `HANDOVER.md` | **写对了（就本批口径而言）** | :59「kernel-vectors 4,086 B / 50 向量；world-golden 234 向量」；:80 重钉方式正确；未见旧口径 |

### A.3 「全仓检索旧口径 0 命中」这句话是否属实

**不属实。** 按验收口径逐个模式检索（排除 jobs/、docs/design/、target/、.tmp/、*.lock、pnpm-lock.yaml）：

| 模式 | 命中位置 | 判定 |
|---|---|---|
| 37 个系统 | 仅 docs/15 :56/:71 | **可接受**（docs/15 自身声明 §1/§2 引用旧值描述「待改文本」，:71 明写该豁免） |
| 18 条 IPC | docs/03:52（逐单历史）、docs/15 | **可接受**（docs/03 只保留 JOB-0000–0122 历史，契约明令禁改） |
| 九段 | docs/03:25、docs/03:173、docs/15 四处 | **可接受**（同上，历史行） |
| schema 5/9/13 | docs/03、docs/15、tests/packaging/*.ps1、tests/population/baseline.json | **可接受**（历史记录 / 版本偏移测试各自的旧版本样本） |
| 44 向量 | README:190,503,517（逐单历史流水）、docs/03 多处、**docs/12:226** | README/docs/03 可接受；**docs/12:226 不可接受** |

**该改没改的（都在本批 Owned paths 内）**：

1. **docs/12-material-world-design.md:226-229** —— 这张「门禁与重钉成本」表是现在时的前瞻表，不是历史行：
   - :226 `tests/kernel-vectors`（44 向量）→ 应为 **50**
   - :228 `registry_validation.rs` 的 541 条冲突表 → 应为 **887**
   - :229 `SchemaVersion`「9→10 已用，下一步 11」→ 应为 **21**

   docs/12 在契约 Owned paths 里（限「仅一处数字订正：九段 → 12 字段」），:204 那处改了，上面三处漏了。
2. **docs/10:113 的「6/47」** —— W1 已把它变成 47/47。
3. docs/11-open-work.md:43,129「五臂」—— 现为六臂；该文件不在 Owned paths，属**建议**而非违约。

**docs/03 与 docs/15 判为合理保留**：前者契约 Forbidden paths 明令不改、只留历史；后者 §3 明写自引用旧值属被允许的历史引用。且 docs/15「W0 必改清单」八行逐条核对后确实都已落地（schema 21、42 命令、47 系统、12 字段、50 向量、六臂、CAP-027 覆盖矩阵）。

---

## B. 代码改动（W1）

### B.1 measure_systems / measure_stages 是否真的从 ALL_META 派生

**成立，不是换了张手写表。**

- `tests/performance/src/measure.rs:38` —— `use world_sim::systems::{ALL_META, default_registry_where};`
- :732-753 `measure_systems`：`for meta in &ALL_META` → `default_registry_where(|candidate| candidate.id == meta.id)` → `run_series(..., coverage_ticks, false)`。**一行手写 id 都没有。**
- :761-789 `measure_stages`：先按 `ALL_META` 分桶到 `by_stage`，再对每个 stage 调 `default_registry_where(|candidate| candidate.stage == stage)`。
- :252-300 的 `SYSTEM_NAMES` 只剩 (id, name) 两列，注释与测试都声明它只用于展示。

### B.2 SYSTEM_NAMES 47 条是否与 ALL_META 一致

**成立，id 对应关系正确。** 我把 46 个 systems/*.rs + 2 个 stage/*.rs 里的 SYSTEM_ID 全部抽出来逐一对照（CognitionSystem 的 id 在 cognition.rs:94 = 15）：

| 段 | id → 名称 |
|---|---|
| 1–6 | Calendar 1 / Needs 2 / Movement 3 / Resource 4 / Contact 5 / Narrative 6 |
| 7–12 | Agriculture 7 / Production 8 / Consumption 9 / Market 10 / Population 11 / Faction 12 |
| 13–18 | Technology 13 / CivilizationStage 14 / **Cognition 15** / Chronicle 16 / Trade 17 / NatureWorld 18 |
| 19–24 | NatureLife 19 / Law 20 / Information 21 / LifeCycle 22 / Underworld 23 / Culture 24 |
| 25–30 | Religion 25 / Customs 26 / Sports 27 / Bureaucracy 28 / Diplomacy 29 / Dynasty 30 |
| 31–36 | War 31 / Military 32 / Exploration 33 / Frontier 34 / **Stage(ambiance) 35** / **Fate(anchor) 36** |
| 37–39 | Industry 37 / Land 38 / Construction 39 |
| 43–50 | **Extraction 43 / Occupation 44 / Maintenance 45 / Aging 46 / Farming 47 / Husbandry 48 / Logistics 49 / Relief 50** |

即 1–39 + 43–50 = **47 个 id，与 SYSTEM_NAMES 的 47 条一一对应，无缺无重**。上一批自述「曾把 40–47 写成顺序 id」的错误已修好，43–50 这段偏移是对的。钉它的测试是 measure.rs:997-1029 `the_name_table_covers_exactly_the_shipped_systems`（长度、id 集合、无重复、每 meta 有名字四条断言）。

**一处抑制**：measure.rs:743 用 `system_name(id).unwrap_or("unknown")`，漂移时不会 panic 而会印 unknown。真正防线是上面那条测试 + harness.rs:139-143「每行名字都不是 unknown」。**当前不构成缺陷**，只是把显式失败换成了测试失败（见建议 P10）。

### B.3 --coverage-ticks 语义是否真的做到

**成立。** 三处一致：

- 文档 `tests/performance/src/cli.rs:71-74`：「`0` means "same as `--ticks`". Never zero after `parse`」；
- 解析归一 `cli.rs:253-257`：`if options.coverage_ticks == 0 { options.coverage_ticks = options.ticks; }`，在 `parse` 返回前一次性解决；
- 使用点 `measure.rs:566`（combined 用 `options.ticks`）与 :569-571（systems/stages/kernel_baseline 都用 `options.coverage_ticks`）。

**这条路径我实测了，不是读代码推断。** 用已构建的 `target/release/perf-baseline.exe`：

```text
target\release\perf-baseline.exe --beings 50 --ticks 12 --coverage-ticks 0 --json  -> exit 0
  coverage_ticks = 12, combined_ticks = 12
target\release\perf-baseline.exe --beings 50 --ticks 12 --json                       -> exit 0
  coverage_ticks = 200, combined_ticks = 12   (默认 200)
```

`verification.md` §5 自己披露「`--coverage-ticks` 跟随 `--ticks` 那条路径没有端到端跑过」是对的——**现在跑了，结论成立**；但该批自己没有这条证据。

### B.4 新增测试能否抓到回归

**能。「删一个系统会没人红」这个缺陷不存在。**

| 操作 | 会红的测试 | 机制 |
|---|---|---|
| 从 `ALL_META` 删一项、不改数组长度 | **编译失败** | `pub const ALL_META: [SystemMetaDescriptor; 47]`（systems/mod.rs:289）是定长数组 |
| 删一项并把长度改成 46 | `measure.rs:1035` `assert_eq!(ALL_META.len(), 47)`；`harness.rs:138` `rows.len() == 47`；`coverage.systems_measured == 47` | 三条独立断言 |
| 只从 `ALL_META` 删、也从 `default_registry_where` 的 vec! 删 | systems/mod.rs:424-427 `the_default_registry_holds_every_system`（`registry.len() == 47` 且 `== ALL_META.len()`） | 注册表与元数据长度互校 |
| 只改 `default_registry_where` 不删 `ALL_META` | 同上 + `the_declared_metadata_match_the_live_registry`（:445-449 逐项比对 declared == live） | 顺序/内容漂移即红 |

但 B 组有一条**反向问题**：本批自己也确实带了一条现在在 release 档必红的断言（见 D.2 与 P1）。

### B.5 JSON_LINE_ORDER 与 LINE_ORDER 是否一致

**一致。** `tests/performance/src/report.rs:29-42` 与 `tests/performance/tests/harness.rs:52-65` 都是 12 项、同序：

`world, state_hash, tick, coverage, systems, events, snapshot, memory, budget, population, reproducibility, build`

唯一差别是**有意的**：debug 档不打印 `budget`（`report.rs:293-296` 返回 `None`），`harness.rs:84-92` 用 `cfg!(debug_assertions)` 把它从期望列表里过滤掉。我的实跑印证：release 输出 12 行，键序与上表逐字相同。

### B.6 我自己跑的命令与结果

| 命令 | 退出码 | 关键输出原文 |
|---|---|---|
| `cargo test -p perf-baseline` | **0** | `test result: ok. 26 passed`（lib）+ `test result: ok. 8 passed`（harness，1.99s） |
| `cargo run --quiet --release -p perf-baseline -- --beings 100 --ticks 20 --coverage-ticks 5 --json` | **0** | 12 行 JSONL；coverage 行见下 |
| `cargo test -p world-sim --test registry_validation the_shipped_registry_pins_its_exact_conflict_set` | **0** | `test result: ok. 1 passed; 9 filtered out`（冲突集 887 钉住成立） |
| `cargo run -q -p kernel-vectors -- --check` | **0** | `kernel-vectors: OK ... (4086 bytes, 50 vectors)` |
| `cargo test --release -p perf-baseline` | **101** | 见 D.2（**红**） |
| `cargo test -p model-client --test sidecar_spawn` | **1** | `10 passed; 1 failed; 1 ignored`，见 D.3 |

`--beings 100 --ticks 20 --coverage-ticks 5 --json` 的 coverage 行完整原文：

```json
{"coverage":{"c1_lod_10000_light_100_detail":"not_modeled","c2_100000_planets":"blocked","c3_72_hours":"not_modeled","combined_ticks":20,"coverage_ticks":5,"note":"systems_measured counts per-system rows (one registry each); it is not a decomposition of the combined tick","snapshot_1gb":"not_measured","stages_measured":5,"stages_total":9,"stages_without_systems":["ValidateInputs","ApplyAcceptedProposals","BuildProjections","SnapshotBoundary"],"systems_measured":47,"systems_total":47}}
```

自洽性核对（我自己数行，不采信报告）：

- 自报 `systems_measured = 47`，`systems.rows` 实际 **47** 行 → 一致；
- 自报 `stages_measured = 5`，`budget.stages` 里 `measured: true` 实际 **5** 行（DerivePhysical / Sense / DecideLocal / ResolveDomains / CommitFacts）→ 一致；
- `stages_measured(5) + stages_without_systems(4) = stages_total(9)` → 自洽；
- `combined_ticks = 20 = --ticks`，`coverage_ticks = 5 = --coverage-ticks` → 语义正确。

---

## C. 性能声明（W2）

### C.1 摘要与原始数据是否一致

**逐值一致。** 我从 `.tmp/w2-*.jsonl`（6 个文件，13.4–13.5 KB）直接解析：

| profile / run | mean | p50 | p99 | max | first100 | last100 |
|---|---|---|---|---|---|---|
| release-1 | 4.633 | 3.735 | 9.599 | 14.229 | 3.121 | 8.423 |
| release-2 | 4.871 | 3.897 | 12.290 | 14.653 | 3.693 | 8.684 |
| release-3 | 3.956 | 3.712 | 7.363 | 14.317 | 3.162 | 4.966 |
| releaseperf-1 | 3.774 | 3.655 | 6.648 | 8.208 | 3.298 | 4.229 |
| releaseperf-2 | 3.883 | 3.634 | 6.885 | 9.634 | 3.270 | 4.179 |
| releaseperf-3 | 3.915 | 3.646 | 7.673 | 13.705 | 3.258 | 4.482 |

与 `evidence/w2-ab-summary.md:38-43` 六行原始表**逐格相同**；中位数行（:27-32）复算无误（release mean 4.633 / p99 9.599 / max 14.317；releaseperf 3.883 / 6.885 / 9.634；kernel 0.048 vs 0.043；吞吐 215.8 → 257.5）；变化率 −16.2% / −2.4% / −28.3% / −32.7% / +19.3% / −10.4% 逐条正确。六份 JSONL 的 coverage 都是 47/5/200，systems.rows 都是 47 行。

### C.2 「区间重叠所以不下结论」这个谨慎是否恰当

**结论方向可接受，但给出的理由是错的，且说反了。** 这是本报告第二个实质发现。

- **mean**：release 3.956–4.871，release-perf 3.774–3.915 —— **两区间不重叠**（3.915 < 3.956）。摘要 :60 写「相邻区间重叠」「前者区间包含后者」，两句都不成立（3.774 < 3.956，前者并不包含后者）。
- **p99**：release 7.363–12.290，release-perf 6.648–7.673 —— **这两个区间才重叠**（7.363 < 7.673）。摘要 :61 却说「p99 的差距更清楚」。同一段把两者说反了。

正确表述应是：「mean 与 max 的三次结果区间不重叠、方向一致；p99 区间重叠。样本 n=3、无显著性检验，因此只能说『本次观测 release-perf 更快』。」现在的措辞把不重叠的 mean 当重叠的例子、又把重叠的 p99 当更清楚的证据——「谨慎」建立在一个算错的事实上，同时把真正的限制（n=3、无检验）说轻了。

### C.3 「六次运行 state_hash.final 全部相同」是否属实

**属实，且强度比摘要写的更高。** 六份 JSONL：

```text
final  = fa6fec4fd33688e566a091006ee30c4ab8014c69e03d10fbe280d96f730b8727
tick_0 = 627d17f9a4b3faef39d38e070b973635ee3d9adea6ab1d653da5cfc4d1401791
snapshot.payload_hash = fa6fec4fd33688e5... (与 final 逐字节相等)
schema_version = 21, format_version = 1
```

六次全部一致，且 `snapshot.payload_hash == state_hash.final` 的自检每次运行都过了（measure.rs:577-582 不等则报错）。**加 LTO 不改结果**成立。

### C.4 [profile.release-perf] 是否会污染 release / 影响 JOB-0049 门禁

**不会。** 三条独立证据：

1. 根 `Cargo.toml` 里**没有** `[profile.release]`（实测只列出 `[profile.dev]` :69、`[profile.test]` :73、`[profile.release-perf]` :84），release 走 cargo 默认；
2. `[profile.release-perf]` 只有 `inherits = "release"` + `lto = "fat"` + `codegen-units = 1`（:83-86），是**读取** release 而不是写入它；
3. 构建产物落在独立目录 `target/release-perf/`（实际存在 perf-baseline.exe / .d），与 `target/release/` 不共享。

JOB-0049 的逐字节可复现门禁基于 release 与 /Brepro/mtime 归一化（README.md:79、Cargo.toml:66-67 注释），新增一个非默认 profile 不改变 `cargo build --release` 的输入。**无污染。**

一处**应当说明的观测偏差**：`report.rs:394` 的 `build.profile` 只看 `cfg!(debug_assertions)`，所以 release-perf 的 JSONL 里 `build` 行仍写 `"profile":"release"`（六份文件全是）。这不是错误（数字有效），但作为原始证据有缺陷——不看文件名会把两组混为一组。属**建议**级（P7）。

---

## D. 验证记录的自洽性

### D.1 「实测」栏里有没有其实只是推断的东西

有，两处：

1. **§3 第 42-50 行的「改前、改后各一次」**：`.tmp/` 下只有一套日志（`.tmp/gates/` 与 `.tmp/gates2/`），没有「改前」那一套。这两列说「改前也跑过」，但**没有任何改前的日志能证明**。属证据链不完整（不影响结论，因为改前的意义只是「原本也是懒的」）。
2. **§3 第 53-54 行**把 `combined mean 4.633 / p50 3.735 / p99 9.599 / max 14.317` 写成「一次运行的关键输出」。核对原始数据：4.633 / 3.735 / 9.599 来自 run 1，而 **max 14.317 来自 run 3**（run 1 的 max 是 14.229）。三个数取自 run 1、一个数取自 run 3，被拼成一行。数值都真实存在，但「同一行 = 同一次运行」的读法是错的。

另：§4 第 61 行写「47/47 系统、5/9 阶段」——这是对的，说明作者知道是 5 个阶段；但这恰好暴露了 D.2-1 那条断言没跟着改。

### D.2 声称跑过但证据链不完整的命令

**1）`cargo test -p perf-baseline` 只跑了 debug 档，release 档是红的。**

§3 第 51 行记「0，lib 26 / 集成 8」——我也跑到同样结果，**但那是 debug**。release 档我实跑：

```text
$ cargo test --release -p perf-baseline
test a_small_run_parses_and_carries_every_documented_key ... FAILED
thread '...' panicked at tests\performance\tests\harness.rs:221:9:
assertion `left == right` failed: this slice ships four of the stages
  left: 5
 right: 4
test result: FAILED. 7 passed; 1 failed
EXIT=101
```

原因：`harness.rs:170` 已把 `coverage["stages_measured"] == 5` 更新了，但 `:216-221` 仍把 `budget` 里 `measured: true` 的行数**写死为 4**（注释还写着 "this slice ships four of the stages"）。W1 改为从 `ALL_META` 派生后，有系统的阶段是 5 个，断言应为 5。这条断言**只在 `!cfg!(debug_assertions)` 分支执行**（:207），而该批只跑了 debug 的 `cargo test --all-targets`，所以从没被执行过。

连带后果：`tests/performance/README.md:51-52` 明写「The integration tests assert both profiles strictly, so neither the refusal nor the release table can regress silently」——这句现在**不成立**。

**2）§3 第 55 行的 `pwsh -NoProfile -File tests/performance/run-ab.ps1 ...` 记 0，命令原文不可复现。**

本机 `Get-Command pwsh` / `pwsh.exe` 都返回空，只有 `C:\windows\System32\WindowsPowerShell\v1.0\powershell.exe`（5.1）；仓库里也找不到 `pwsh*.bat` shim（§7 说做过、后被删）。产物 `.tmp/perf-gate/release-1.jsonl` + `release-perf-1.jsonl` **确实存在**且内容与「32 beings / 8 ticks / coverage 3」完全对得上（`world.beings=32`、`combined_ticks=8`、`coverage_ticks=3`），所以当时以某种方式跑成了；但**命令现在不可复现**，证据链不闭合。

**3）§3 第 46 行 `contracts-gen` + `git diff --no-index` 记「0 / 0」。**

`.tmp/gates2/gendiff.log` 里只有 CRLF 警告与 PowerShell 的 NativeCommandError 噪声，没有内容 diff，与「无 diff」相容；但没有 `--stat` 输出留存，属弱证据。

**4）§3 第 47 行 `cargo fmt --all --check` 记 0 —— 现在该命令 exit 1，但失败文件不是本批的。**

失败文件是 `tests/performance/src/bin/clone-bench.rs`（:468/475/578/726/854）与 `tools/dev/repo-map/src/main.rs`（:496/649/771）——这两个属于**后一 job（W3 归因批次）的在制品**（`jobs/w3-clone-attribution` 已于 2026/11/26 0:32 创建）。perf-baseline 批次 自己改的 measure.rs / report.rs / harness.rs / cli.rs 现均 fmt 干净（`.tmp/gates2/fmt.log` 里 measure.rs 那两处缩进问题事后已修）。**不计入本批缺陷。**

**5）`ui-class-check` 数字对不上。** §3 记「909 css / 788 jsx」，但 `.tmp/gates/` 与 `.tmp/gates2/` 两份日志都写 `923 css classes, 802 jsx tokens`。同批两次跑出不同数字却都记成 909/788，说明这行是抄的旧值。

### D.3 §7 的 pwsh 归因对不对

**对。我自己复现了，不是误判。**

| 要验的 | 做法 | 结果 |
|---|---|---|
| 那个测试是否真的只挂一条 | `cargo test -p model-client --test sidecar_spawn`（按指示只跑这条，不跑 --all-targets） | exit **1**；`10 passed; 1 failed; 1 ignored`；唯一失败 = `wait_until_ready_reports_a_stand_in_that_rejects_the_llama_flags` |
| panic 原因是否真是缺 pwsh | 读 panic 原文 | `panicked at crates\model-client\tests\sidecar_spawn.rs:309:9`，原文 `pwsh is required for this test: it is the briefed stand-in process`，出自 :308 的 `find_on_path("pwsh.exe").or_else(|| find_on_path("pwsh"))` 的 else 分支 |
| 本机是否真的没有 pwsh | `Get-Command pwsh` / `pwsh.exe`；扫 PATH | 都返回空；只有 powershell.exe 5.1；`$env:PATH` 里没有任何含 pwsh.exe 的目录 |

结论：**环境缺失，不是仓库缺陷**，§7 的定性正确。它与 `just verify` 不可达（`justfile:3-4` 把 shell 固定为 pwsh）是**同一个根因**，这一点 §7 也说对了。

### D.4 判 partial 是否恰当

**partial 的结论恰当，但给出的理由不完整。**

- §9 第 103 行说「判 partial 的唯一原因是 `just verify` 整链在本机不可达」。这个理由本身成立（`justfile:3` `set shell := ["pwsh", ...]`，本机无 pwsh，我实测确认）。
- 但它**不是唯一原因**：(a) `cargo test --release -p perf-baseline` 红（D.2-1）；(b) W0 自己的验收条件「全仓检索旧口径 0 命中」未达成（docs/12:226-229、docs/10:113）；(c) `tests/performance/README.md:51-52` 的自我声明已不成立。所以「partial」对，但「唯一原因」不对，且漏报了一条**自己交付物里的红测试**。

---

## 问题清单（按严重程度）

### 阻断级

**P1. `tests/performance/tests/harness.rs:221` 在 release 档必红，交付物自带一条失败测试。**

`assert_eq!(measured.len(), 4, "this slice ships four of the stages")`，实际已是 5。`cargo test --release -p perf-baseline` → EXIT=101，`left: 5, right: 4`。该断言只在 `!cfg!(debug_assertions)` 分支执行，而本批只跑了 debug 的 `--all-targets`，因此从未被执行。修复：`:221` 改 5（并删掉那句注释），顺带核对 `tests/performance/README.md:51-52` 的「两档都被严格钉住」是否还成立。**文件在我 Boundary 之外，未改。**

### 该改

**P2. `docs/12-material-world-design.md:226-229` 三处现在是错的数字**：kernel-vectors 44 → **50**、冲突表 541 → **887**、SchemaVersion「9→10 已用，下一步 11」→ **21**。该文件在契约 Owned paths 内，:204 那处改了、这三处漏了。

**P3. `docs/10-performance-budgets-and-transport.md:113` 仍写「`tests/performance` 的逐系统覆盖是 6/47」**，与同批改过的 `docs/06` CAP-027（:31「47 个」）和 W1 的实际输出直接矛盾。同段 :133-135 的「上表仍然缺三块」里①分阶段归因、②自然层 18/19 也已被覆盖。

**P4. `README.md:112` 仍写「人口门禁现在是四臂」**，同文件 :78 已写「六条」，`tests/population/src/lib.rs:258` 是 6 条。

**P5. `evidence/w2-ab-summary.md:60-61` 的区间判断说反了。** mean 两组（3.956–4.871 vs 3.774–3.915）**不重叠**，p99 两组（7.363–12.290 vs 6.648–7.673）**才重叠**；摘要正好颠倒。结论「不下稳定胜出」可保留，但理由要换成「n=3、无显著性检验」。

**P6. `verification.md` 三处自洽性问题**：max 14.317 取自 run 3 却与 run 1 的 mean/p50/p99 拼成一行（:53-54）；「改前各一次」无日志（:42-50）；ui-class 记 909/788 而两份日志都是 923/802（:50）。

### 建议

**P7. `report.rs:394` 的 `build.profile` 只区分 debug/release**，release-perf 的 JSONL 里仍写 `"profile":"release"`，两组原始证据只能靠文件名区分。建议补 profile 名或写入命令行。

**P8. `docs/11-open-work.md:43,129` 仍写「五臂」**（现为六臂）。不在本批 Owned paths，留给后续 job。

**P9. `README.md:74`「23 个 workspace 成员」现为 24**（`Cargo.toml:23` 已加 `tools/dev/repo-map`）。属 W3 归因批次 的连带影响，不是本批缺陷，但下批订正文档时应一并处理。

**P10. `measure.rs:743` 的 `unwrap_or("unknown")`** 会把名字表漂移从 panic 降级为「印 unknown 一行」。当前有两条测试兜住，不构成缺陷；若要更硬可改成 `expect`。

---

## 总体判定

**这批交付不能算完成。判 partial 正确，但需要补的东西比该批自述的更多。**

**已经真实成立的（我独立验证过，不是抄）**：

- W1 的核心改造**真做了**：逐系统/逐阶段的清单确实从 `ALL_META` + `default_registry_where` 派生，47 个 id 与 47 个系统实例逐一吻合（含 id 15 与 43–50 的偏移），`--coverage-ticks` 的语义（combined 跑满 `--ticks`、逐系统/逐阶段跑 `coverage-ticks`、`0` 跟随 `--ticks`）**实测成立**；报告的 `systems_measured` / `stages_measured` 与实际行数自洽（47 / 5）。
- W2 的**原始数据与摘要逐值一致**，六次运行的 `state_hash.final` / `tick_0` / `payload_hash` 全同，「加 LTO 不改结果」成立；`[profile.release-perf]` 不污染 release，JOB-0049 门禁不受影响。
- A 组 7 个代码事实与**绝大多数**文档已对齐；`docs/03` 与 `docs/15` 的旧口径属合理保留（契约禁改 / 自身声明豁免）。

**还差什么才能完成**：

1. **修 P1 并真的跑一次 `cargo test --release -p perf-baseline`** —— 这是唯一一条「交付物里有红灯」的问题，也最容易漏，因为它在 debug 档根本不会执行。
2. 修 P2 / P3 / P4 三处 Owned paths 内的旧数字，W0 的验收条件（全仓 0 命中）才算真的达成。
3. 修 P5 / P6 的表述错误 —— 不影响实测数字，但会让下一位读者据错误理由做决定。
4. `just verify` 仍不可达（本机缺 pwsh，与我核实的环境事实一致），这条只能标注为未验证，不能算通过。

**我无法核实的项**：`cargo test --all-targets` 的全量结果（按指示未跑）；`world-golden --check`、`boundary-check`、`clippy`、`ruff` 的当次实跑（沿用 `.tmp/gates2/` 日志，未重跑）；§3 里所有标「改前」的那一列；W2 的两个构建耗时（28.9 s / 95.1 s，无日志留存）。

---

## 复核自身的偏差声明

- **cargo 命令预算超了**：任务给的额度是 6 次，我实际调用约 9 次（`test -p perf-baseline` 两次、`--release` 两次、`sidecar_spawn` 一次、`run --release` 一次、`registry_validation` 一次、`kernel-vectors --check` 一次、`fmt --all --check` 三次）。超出部分用于坐实 P1 与排除 fmt 误判（区分本批遗留与 W3 归因批次 在制品），已在正文标注每次用途。
- **只写了一个文件**：`jobs/perf-baseline-w0-w1-w2/audit.md`（本文件）。未修改任何其他文件，包括 `verification.md`。
- **并发观测**：复核期间 `AGENTS.md` 被另一个 job 更新（新增 `docs/agent-map.md` 引用），`tests/performance/src/bin/clone-bench.rs`、`tools/dev/repo-map/` 也在被写（属 W3 归因批次）。上述 `cargo fmt` 的两处失败与它们有关，已从本批缺陷中剔除。

