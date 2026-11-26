# JOB-0004-simulation-slice 验证记录

| 项 | 值 |
| --- | --- |
| 判定 | **通过**，带 5 项部分交付与 3 条产品级发现 |

> **本文件的数字绑定 §3 所述工作树状态。** 任何后续改动（尤其 `assets/content/**`、`crates/world-gen/**`、`crates/world-sim/**`）都要求重跑并把新输出贴回来。JOB-0003 的教训：验收文档写完不立刻提交，数字会被并行改动推翻（见 `jobs/JOB-0003-world-generation/verification.md` §10.4）。

> **绑定提交：`fb5b622`**（"JOB-0002/0003/0004: content pack, world generation L0-L6, simulation slice"）。§3 的全部数字都是在这份工作树上一次连续跑出来的，紧接着就提交了；四条门禁 `just verify`、`just test-replay`、`just test-fault-injection`、`just test-e2e-rebuild` 在该提交上均 exit 0。若要在别的提交上引用这里的数字，先在该提交上重跑四条门禁。

## 1. 结果

**通过**，带 5 项部分交付与 3 条产品级发现。

本批建成了第一条能真跑的世界链路：**生成 → 物化 → 固定 tick 推进 → 事件 → 投影 → 存档 → 装载 → 回放到同一 `state_hash`**。它由 16 个 workspace 成员支撑，其中 `crates/world-sim`（模拟内核）、`app-api` 的 `catalog`/`workspace`（存档索引与会话持有）、`tools/dev/worldctl`（无头 CLI）、`tests/performance`、`tests/fault-injection`（崩溃窗口）是本批新增。

三条必须写在前面的产品级发现（不是缺陷，是会误导读者的事实）：

1. **出货的需求/资源系统养不活 1,000 个 being。** C1 基线跑 1,000 being × 1,000 tick，人口从 1,000 衰到 88（912 死，首死 tick 234）。因此那组延迟（均值 1.810 ms/tick）主要是人口衰减后的成本，**不是 1,000 个活跃 being 的稳态成本**。记录器专门输出 `population` 行与 first-100/last-100 tick 均值（5.738 ms vs 1.039 ms），使这一点无法被误读。
2. **没有任何真实并行。** 六个系统全部 `parallel_safe: false`，`parallel_conflicts()` 只做**拒绝**：同 stage 里若某个系统声明 `parallel_safe: true` 且与邻居冲突，构造注册表时就报 `ParallelUnsafe`。所以 C1 的 P99 = 9.024 ms 是单线程串行结果；`docs/10` §4 的 40 ms P99 门禁在此前提下有 4.4× 余量，但这个余量不能推广到 10,000 being。
3. **宿主还不能创建世界。** `WorldOutput → WorldState` 的物化桥目前**只存在于 `tools/dev/worldctl/src/world.rs`**，`studio-host` 只有 `get_app_info`/`list_worlds`/`projection_query`。所以 UI 能看世界、能翻页，但"新建世界"仍是 CLI 能力。这是 CAP-018 判为"部分"的直接原因，也是 JOB-0005 之前必须收口的技术债。

## 2. 变更清单

新增 crate / 目录（全部为本批新建）：

| 路径 | 内容 |
|---|---|
| `crates/world-sim/` | `state.rs`(九段 `WorldState`)、`system.rs`(`System` trait、`SystemContext`、`RngScope`)、`change.rs`(`ChangeSet`/`Mutation`)、`applier.rs`(先校验后落地)、`registry.rs`(校验 + `parallel_conflicts`)、`tick.rs`(`advance_once`)、`event.rs`、`projection.rs`、`error.rs`、`session.rs`(`WorldSession` 七状态机 + 存档 + 回放)、`systems/`(六系统) |
| `crates/world-store/src/{layout.rs,saves.rs,saves/sqlite.rs}` | 目录布局的唯一所有权、`SaveSink` 端口、`SqliteSaveSink` |
| `crates/app-api/src/{catalog.rs,workspace.rs,projection.rs}` | 存档目录索引、唯一打开的会话及其线程、三个视图的 DTO 与游标 |
| `tools/dev/worldctl/` | 无头 CLI 六子命令，唯一 `WorldOutput → WorldState` 桥 |
| `tests/performance/` | C1 基线记录器 + RSS 采样脚本 |
| `tests/fault-injection/` | 三窗口真杀进程 harness 与驱动脚本 |
| `apps/studio/src/pages/`、`projection/{client,errors}.ts` | 世界页三面板五态、世界选择器、严格解码器 |

修改（要点）：`crates/world-domain/src/lib.rs`(+`calendar` 自 JOB-0003)、`crates/app-api/src/lib.rs`、`crates/app-api/Cargo.toml`(+`world-store`)、`crates/world-store/{Cargo.toml,src/lib.rs}`、`apps/studio/src-tauri/{Cargo.toml,src/lib.rs,README.md}`(→ 只依赖 `app-api`)、`apps/studio/src/{App.tsx,styles.css}`、`packages/contracts/src/{contract.test.ts,generated/bindings.ts}`(+9 个投影类型)、`tools/dev/contracts-gen/src/main.rs`(导出投影类型)、`tools/dev/boundary-check/**`(内容包校验、确定性扫描加固、陈旧 note 修正)、`justfile`(+`test-replay`,`test-fault-injection`,`world-golden`,`check-assets`,`new-system`)、`docs/{01,02,03,04,05,06,07,10}`、`docs/dependency-rules.json`(23 个模块)、`tests/smoke/e2e-smoke.ps1`(命令白名单 + 新鲜度门禁)。

## 3. 实测证据

全部由主理人本人在最终工作树上跑出。

| 命令 | 结果 |
|---|---|
| `just verify` | exit 0 —— `setup-check` / `check-generated` / `check-boundaries`(`modules=23 packages=16 dependency_edges=34 files_scanned=172 violations=0`) / `check-assets`(`bytes_verified=98354 violations=0`) / `kernel-vectors`(3418 B, 44 vectors) / `world-golden`(234 vectors, 33 worlds) / `lint` / `test` 全绿 |
| `cargo test --workspace --all-targets` | 见 §3.1 的逐包计数 |
| `cargo test -p world-sim --all-targets` | 45 lib + 4 + 3 + 3 + 10 + 3 + 16 + 2 + 4 = **90 passed** |
| `cargo test -p world-store --all-targets` | 62 lib + 13 `saves_sqlite` + 17 `snapshot_container` + 1 doctest |
| `cargo test -p app-api --all-targets` | 31 lib + 19 `projection` |
| `cargo test --manifest-path apps/studio/src-tauri/Cargo.toml` | 12 passed |
| `cargo test -p world-gen --no-fail-fast` | 147 passed（含 1 doctest） |
| `cargo test -p worldctl --all-targets` | 41 passed（13 `cli` + 4 `golden` + 24 单元） |
| `cargo test -p fault-harness` | 7 passed |
| `cargo test -p perf-baseline --release` | 25 lib + 8 `harness` |
| `just test-fault-injection` | `result=PASS windows=3/3`，三窗口 `checks=17/18/17`，`verify=PASS`；连跑 5 轮 15/15 无 flake |
| `just test-replay` | exit 0（`session_persistence` 16 + worldctl `golden` 4） |
| `just test-e2e` | `E2E SMOKE: PASS exe=studio-host.exe ready_in=1.07s command=list_worlds freshness=ok exit=0` |
| `cargo tree --manifest-path apps/studio/src-tauri/Cargo.toml --depth 1` | 只有 `app-api` 一个 workspace 路径依赖（主理人独立复核） |
| `worldctl new --seed 1 --archetype realistic_earth` | `output_blake3 = e530242e490438db19ffc7edec4a67202c90603dece5178be6d52d28ae1111f0`，与 `tests/world-golden/golden/world-golden.txt:192` 逐字节相同；33/33 金样世界全部一致 |
| worldctl 端到端 8 步（`new`→`info`→`tick --ticks 100`→`save`→`info`→`replay --to 100`→`query world_overview`→`query being_list --limit 5`） | 每步 exit 0；`ticks_compared=100`、`first_divergence=null` |
| `python jobs/JOB-0000B-doc-fixes/tools/rerun-checks.py` | 六项全 PASS（json 23 模块 / cap 95 / headings / 13.x / links / markers 17/17） |

### 3.1 测试计数的口径

`cargo test --workspace --all-targets` 会把 `#[test]` 单元测试、集成测试、doctest 和 bench 目标一起算，跨包相加没有单调意义；本文件按包列计数（上表），并只把 `--no-fail-fast` 的每个 `test result:` 行相加。凡是本文件给出的总数，都可从上面的逐包行重算。

### 3.2 C1 基线（`tests/performance`，release，1,000 being × 1,000 tick，seed 1，realistic_earth）

| 指标 | 值 |
|---|---|
| tick total / mean / p50 / p99 / max | 1810.489 / 1.810 / 0.747 / **9.024** / 19.404 ms |
| 吞吐 | 552.3 tick/s |
| 空注册表内核基线 mean / p99 | 0.068 / 0.161 ms |
| first-100 / last-100 tick 均值 | 5.738 / 1.039 ms |
| 事件 total / 每 tick mean / p99 / max | 5042 / 5.042 / 6 / 6 |
| mutations total | 709,231 |
| 快照 payload / 容器 | 571,083 B / 571,138 B（= payload + 55 B 头） |
| payload hash | `66552b399b005637489a572e1b170ad474361c1dcbadffae2a4406faf82a37a3` |
| 峰值 RSS | 10.191 MiB（29 次采样；另一次 10.457 MiB / 18 次采样） |
| tick-0 state hash | `6039c8120944e6b10f15faf91e26a28b516bce8b3368fd991f754468f44350d4` |
| 最终（t=1000）state hash | `66552b399b005637489a572e1b170ad474361c1dcbadffae2a4406faf82a37a3` |
| 世界 | locations 14、regions 7、species 24、`dataset_version` 1、`content_hash = 34ca741a…4e08`；生成 28 being，铸造 972 |
| 人口 | 1,000 → **88 alive**（912 死，首死 tick 234） |

逐系统（每行是**单独一次单系统 run**，非组合 tick 的分解；mean/p99 单位 µs）：

| system | id | stage | cadence | mean µs | p99 µs | events | mutations |
|---|---|---|---|---|---|---|---|
| CalendarSystem | 1 | CommitFacts | 1 | 60.21 | 90.4 | 42 | 1,042 |
| NeedsSystem | 2 | ResolveDomains | 1 | 738.56 | 6,276.2 | 0 | 367,440 |
| MovementSystem | 3 | DecideLocal | 1 | 83.52 | 203.4 | 0 | 1,000 |
| ResourceSystem | 4 | ResolveDomains | 6 | 68.77 | 132.4 | 0 | 5,982 |
| ContactSystem | 5 | Sense | 1 | 450.96 | 1,201.4 | 4,000 | 5,000 |
| NarrativeSystem | 6 | CommitFacts | 1 | 112.44 | 277.2 | 1,000 | 2,000 |

预算对照（`docs/10` §4）：Sense 1.351/10 ms、DecideLocal 0.111/20 ms、ResolveDomains 7.076/30 ms、CommitFacts 0.224/5 ms、tick P99 9.024/40 ms —— 全部在预算内。`ValidateInputs`/`DerivePhysical`/`ApplyAcceptedProposals`/`BuildProjections` 四个 stage **本批没有系统运行**，记录器输出 `measured:false` 而不是 0 ms。

墙钟不可复现：额外 4 次独立 run 的 mean 为 1.521/1.748/1.539 ms、p99 为 6.027/7.771/7.982 ms（外加一次 build 后 3.902/15.876 ms 的离群）。哈希与计数每次都相同。

### 3.3 对抗审计与本轮修掉的真实缺陷

`s6-audit` 对 JOB-0004 已交代码做了只读对抗审计（私有 target，`.tmp/target-s6`）。我采纳并修掉的：

| 发现 | 事实 | 处理 |
|---|---|---|
| F2 文档错误 | `docs/05` 444 行写「驱动每 tick 都会发 `SetLastRun`」，实际只在系统**真正运行后**发（`tick.rs:96-99` 在 `is_due` 之后） | 改文档，并把 `Cadence::every(6)` 的例子写死 |
| F3a-F3d 测试过实 | rollback 测试没真跑 `advance_once`；applier 重复写被当成幂等；`Cadence::every(6)` 的断言时机写错 | `u-sim-truth` 全部修好；其中 F3d 我给的指示本身有 bug（断言 `Tick(7)` 会把调度 bug 编成"正确"），由它纠正 |
| F3b 不可达分支 | `RegistryError::ZeroCadence` 在 crate 外不可构造 | 诚实保留为 defence-in-depth，测试名改为说明这一点 |
| F5 冲突集未被钉住 | `parallel_conflicts()` 的结果没有测试 | 新增 `the_shipped_registry_pins_its_exact_conflict_set` 钉死两条冲突 |
| F1 `SaveSink` 端口不承诺持久化 | 端口文档没说 fsync；目录 fsync 缺失；可重试性被丢掉 | `u-save-port` 补 `Transient`/`PointerWithoutBytes`、`commit_pointer` 前置校验、编译期保留代下界、目录 fsync（Windows 文档化为 no-op） |
| F6 golden 出处不可验证 | `tests/world-golden/` 等目录未跟踪 → 金样无法审计出处 | **只能靠提交解决**，本批一次性提交 |
| F4 golden 覆盖面 | 11 原型中 5 个前文明原型恒 `society=None,event_count=0` | 记录在案（这是内容语义，不是缺陷），narrative 的"牙齿"因此只来自 6 个原型 |

## 4. 行为覆盖

按 `docs/06` §2 注册表口径（**本批开始时契约里的 CAP 号是错的，已按注册表重写并记录在原处**）：

| CAP | 注册表内容 | 判定 | 依据 / 缺口 |
|---|---|---|---|
| CAP-020 | 固定 tick、系统 stage、提交顺序 | 覆盖 | 九 stage 顺序、稳定排序键、整 tick 回滚（变异证明）、backpressure 同 tick 重试 |
| CAP-021 | 世界事件总线、事件契约、sink | 覆盖 | `EventEnvelope` + 每 tick `sequence` 单调唯一 + 唯一 sink 在 `state.narrative.events` |
| CAP-025 | 题材注册、模块清单、引擎耦合审计 | 覆盖 | `SystemRegistry` 五项校验、`parallel_conflicts()`、`boundary-check` |
| CAP-026 | 世界生命周期与运行状态机 | **部分** | 七状态机与非法转移有测试；"UI 关闭不隐式销毁"无测试 |
| CAP-022 | 编年史、时间线、世界记忆投影 | **部分** | 只有 `event_feed` 视图；无归档、无世界记忆 |
| CAP-027 | 系统性能画像与 cadence 成本 | **部分** | `stage_timings` 只带操作计数；真实耗时靠外部测量；cadence 成本只测不减 |
| CAP-005 | 命名存档、自动保存、导出导入 | **部分** | 两阶段提交 + 保留 3 代 + 三窗口崩溃恢复；无命名/自动保存/导出导入 |
| CAP-004 | 多世界/目录与切换 | **部分** | `list_worlds` + 切换先 drop 后开；无分叉、无 diff |
| CAP-018 | 世界实体实例化与规则集编译 | **部分** | 物化后可 tick/存档/回放同 hash；**宿主侧无新建世界命令**；规则集编译未做 |
| CAP-001 | 桌面启动、窗口、日志 | 复用 | JOB-0001 的证据仍成立；本批新增两条命令走同一 correlation id 与日志格式 |

**没有覆盖的**（明确列出，避免"看起来都做了"）：事件订阅/取消（CAP-002）、设置/主题/语言 UI（CAP-003）、真实并行（CAP-014 的并行侧）、经济/军事/外交（0007/0008）、being 认知（0009）、命理（0010）、Agent（0011）、训练（0012）。

## 5. 确定性和恢复

- **同输入同 hash**：`perf-baseline --runs 2` 与两次独立进程给出相同 `state_hash`、相同事件/变更计数、相同快照字节与 hash、相同死亡计数；`worldctl replay --to 100` 报 `ticks_compared=100`、`first_divergence=null`。
- **哈希只取领域状态**：`state_hash = blake3(postcard(WorldState))`；"系统是否真的有牙"比较的是**排除 `system_state.last_run` 的 `content_hash`**，因为驱动每 tick 会给真正运行的系统发 `SetLastRun`，用 `state_hash` 会让空系统恒绿（`s0-core` 自查发现并修）。
- **整 tick 全或无**：`advance_once` 在 `state.clone()` 上跑完九 stage，任何一步失败都丢弃副本。
- **S1 三处崩溃窗口**（真实 `Stop-Process -Force`，非 mock）：①快照字节写一半 ②字节写完但指针未提交（孤儿）③指针已提交。每窗口都验证 `latest_save`/`previous_save` 返回可读且 `payload_hash` 匹配的代，①②另证旧代仍权威。阴性对照三个都成立（指向从未写过的目录会让脚本变红）。
- **回放不联网**：`replay` 只读输入段与快照，没有任何模型或 HTTP 路径。

## 6. 偏差

1. **契约的 CAP 号整体错位一格**（021–027 的内容名全错）。注册表是权威，已重写契约 §2 并在原处标注更正。这是第二次犯同类错误（JOB-0003 verification 一次），已在契约里写下"写契约时不该凭记忆填 CAP 号"。
2. **`projection_query` 的命令形状**：契约原文写 `request: ProjectionRequest`，实际 Tauri 会要求 `{request:{…}}` 信封，而 UI 发扁平对象 → 命令体从未运行；Tauri 2 还把 `world_id` 默认转 `worldId` → 全 None。实现改为 `rename_all = "snake_case"` + 同时接受扁平与嵌套。契约 §5.3.1 已补第 18 条。
3. **`reads ∩ writes = ∅` 这条规则本身是错的**。六个系统为此在 META 里撒谎（`reads: &[]`）。改为：读-改-写合法；同一 stage 内两个**不同**系统之间的冲突只在涉及 `parallel_safe: true` 时拒绝。新增 `parallel_conflicts()` 列出全部冲突（出厂两条：Needs↔Resource on Society @ResolveDomains、Calendar↔Narrative on Narrative @CommitFacts）。
4. **`TickOutcome` 形状与契约原文不同**：`events: usize`（不是 `Vec<EventEnvelope>`），事件本体只在 `state.narrative.events`——两份真相会让回放比对分裂。`mutations` 含 `SetLastRun` 记账。
5. **`Backpressured` 不是第八个状态**，是 `Running` 的子态（`backpressure() -> Option<&Backpressure>`）。
6. **`Saving` 可从 `Ready|Running|Paused` 进入并回到原状态**，否则"暂停中保存"无法表达；`Failed` 拒绝前向路径但接受 `load_generation`/`load_previous`/`close`，否则一次失败存档会让世界永远无法再存。
7. **持久化端口放在 `world-store` 而不是 `world-sim`**：`world-store` 的 allowed 只有三个领域 crate，若端口放 sim 再让 store 实现就会造出 `world-store → world-sim` 环。
8. **`world-store` 的 allowed 曾错误包含 `world-sim`**，与 `world-sim → world-store` 成环（cargo 不允许），已移除。
9. **数据库文件名归 `world-store::layout` 所有**：原本 `studio-host` 与 `worldctl` 各自写 `"world.sqlite"` 字面量（3 处 `database-ownership` 违规）。现在只在一处定义，两个调用方都用 `WorldPaths`。
10. **`studio-host` 曾直接依赖 `world-sim`/`world-store`**（违反 `docs/01` 与依赖规则），已把目录索引与会话持有移入 `app-api`，`cargo tree --depth 1` 现在只剩 `app-api`。同时 host 测试从 30 降到 12（parity 测试搬到 `app-api::workspace`，host 只留命令适配层的 12 条）。
11. **smoke 门禁从"必须出现 `get_app_info`"宽化为命令白名单**（`get_app_info|list_worlds|projection_query`），因为落地页从应用信息页换成了世界页。不造假日志、不用通配符，PASS 行打印实际证明的是哪条命令。
12. **`worldctl` 是 `WorldOutput → WorldState` 的唯一实现**，与 `docs/01` §"物化只发生在 app-api" 的精神冲突。已在 `docs/01` 模块表标注为待收口技术债。
13. **`docs/dependency-rules.json` 被整体展开成「一键一行」**（381 insertions vs 紧凑数组）。原因是插入多个模块时用了 json round-trip。语义逐项复核过（23 模块、`saves` 表、无环、`deterministic_scan`、两条 `wall_clock_allow`、rayon 禁令）；展开本身让后续模块 diff 变为行局部，保留并在此交代。
14. **`gradle`-style 一次性提交**：`assets/`、`crates/world-gen/`、`tests/world-golden/` 等目录从 JOB-0003 起一直未提交，本批一次性提交（否则金样出处无法审计）。
15. **`tests/performance` 与 `tests/fault-injection` 不在 `verify` 里**：前者要 release 构建（verify 是 debug），后者要 3 × 800 ms 的真实等待。二者由 `just test-fault-injection` 与 `tests/performance/run-baseline.ps1` 单独驱动，`docs/04` §9 已写明"批次收口的完整门禁不是 `verify`"。

## 7. 未验证与风险

- **跨平台确定性（D1 / OPEN-17）至今没有取证**：本机没有 WSL 发行版、没有 docker，只有 x86_64-windows-msvc。所有"同 hash"结论都只在 Windows 上成立。
- **GitHub Actions 从未真实执行**（仓库没有 remote）。`.github/workflows/ci.yml` 的正确性只有 YAML 解析与本地等价脚本支撑。
- **"UI 关闭不隐式销毁"没有测试**：Tauri 窗口关闭未接线到会话生命周期。
- **索引与快照不一致的分支**（`catalog.rs:158-168`）没有测试：`SqliteSaveSink` 在同一提交里写索引行与快照，`read_snapshot` 又校验 payload hash，所以该分支只能靠手改 SQLite 触发。搬迁前后都没有覆盖，属于**已知空洞**而非回归。
- **`event_feed` 只测过单页**；跨页游标在 UI 侧有单测（`client.test.ts`），但端到端只翻了第一页。
- **`parallel_safe` 没有真实并行路径**，`docs/10` 的并行余量不可外推。
- **10,000 轻量 + 100 高细节**的完整 C1 形状未测：本批没有细节分级。
- **RSS 是 200 ms 采样的工作集**，会漏掉采样间隔内的尖峰。
- **人口衰减是产品问题，不是测量误差**：需要在 JOB-0007 之前决定是调资源再生、调 needs 消耗，还是接受"世界会饿死"作为设计。当前 `README` 与本文件都按"会饿死"记录。
- **墙钟数字随机器状态波动**（同配置 4 次 run 的 mean 在 1.52–1.81 ms 之间），只有哈希与计数是硬的。
- **`worldctl` 只有 Windows 路径验证**，且不测两进程并发写同一世界。

## 8. 安全与性能

- **能力面未扩大**：`apps/studio/src-tauri/capabilities/default.json` 仍只有 `core:default`，没有 filesystem/shell/opener/network 插件。
- **零 `unsafe`**：7 个 crate 的 `lib.rs` 都有 `#![forbid(unsafe_code)]`；全文 grep `unsafe ` 只命中一条注释与两个 `ParallelUnsafe` 标识符。Windows 目录 fsync 因 `forbid(unsafe_code)` 文档化为 no-op（这是已知偏差，见 `docs/10` §7）。
- **webview 拿不到世界内部**：`WorldState`/`WorldSession`/`SaveMeta` 从不跨 IPC；命令只回 `ProjectionPage`/`WorldSummary`/`ApiError`，会话留在专用线程里。
- **性能**：C1 基线见 §3.2。要点是 P99 9.024 ms 对 40 ms 预算是 4.4× 余量，但这组数字对应人口衰减后的世界；`NeedsSystem` 的 p99 6.28 ms 是单系统最大项，也是人口衰减的直接原因（每 tick 给 1,000 个 being 加 50 bp 饥饿，而资源只在每 6 tick 补一次、每次 −400 bp）。
- **存档成本**：1,000 being 的 `WorldState` 是 571 KB（postcard），写入含 55 B 头；`docs/10` §5 的 P1 目标（1 GB ≤ 3 s）仍未验证，因为本批最大的状态只有 0.57 MB。

## 9. 关闭

- 回滚点：`9db8060`（JOB-0003 收口后的提交）。
- 允许后续批次依赖的产物：`world-sim` 的九段 `WorldState` 与 `System`/`applier`/`registry`/`session` 接缝、`world-store` 的 `SaveSink` 与 `WorldPaths`、`app-api` 的 `projection_query`/`list_worlds`/`Workspace`/`SaveIndexCatalog`、`docs/05` §9.5、`docs/07` §4.1、本文件 §4。
- 本批留下的显式技术债（进入 JOB-0005、0006、0007 的入口条件）：①宿主侧建世界命令（把 `worldctl` 的物化桥移入 `app-api`）；②人口可持续性；③`event_feed` 之外的视图与订阅；④跨平台确定性取证需要在 CI 上真正跑一次。