# 性能与文档审计交接

> 状态：交接文档，不是架构权威，也不是 job contract。新会话开始开发前，仍须按 `AGENTS.md` 建立 `jobs/<JOB-ID>/contract.md`，本文件只作为输入与验收清单。
>
> 审计对象：`E:\GitHub\我的项目\WorldCreation-main` 当前工作树；该副本没有 `.git`，无法绑定 commit，结论状态为 **PARTIAL / revision unknown**。本轮只读，未修改仓库文件；未跑 release 基准，也未跑全量 `just verify`。

## 1. 结论

技术栈没有明显选错：Rust / Tauri / React / SQLite / postcard / llama-server 与当前负载匹配。当前性能上限主要来自实现结构，不是语言或框架：

1. `advance_once` 每个 tick 深拷贝整个 `WorldState`，包括 `Society.beings: BTreeMap` 和 `Narrative.events: Vec<EventEnvelope>`。
2. 47 个出货系统在默认 tick 路径上按注册顺序串行执行；`world-sim` 没有 rayon、`thread::spawn` 或 `par_iter`。
3. 性能证据只覆盖 6/47 个系统的逐系统拆分；唯一有 release 数字的 `docs/10 §4.1` 只覆盖 17/19 个系统、1,000 being，不是 C1。
4. C1（10,000 轻量 + 100 高细节）没有 LOD/detail 模型；C2（100,000 星球）当前生成器上限只有 64 × 12 = 768 星球；C3（72 小时）没有对应门禁。
5. 文档数字大面积停留在旧版本：schema 21 被写成 5/9/13；47 系统在若干处被写成 37（§2 的 W0 清单里仍保留这些旧值，那是**待改项描述**，不是现状）；42 条 Tauri 命令被写成 18；`docs/07` 列出的前端库大多没有安装。

如果只能做一件事：先拆 `advance_once` 的全量 `WorldState` 克隆。第二件是把 47 系统/C1 的真实 release 基线建起来。第三件才是 LTO、并行和数据布局。

## 2. 已确认的代码事实

| 事实 | 证据 |
|---|---|
| 47 个出货系统 | `crates/world-sim/src/systems/mod.rs` 的 `default_registry()` 与 `default_registry_where()`；`ALL_META` 四十七项 |
| 每 tick 深拷贝全状态 | `crates/world-sim/src/tick.rs` 的 `advance_once`：`let mut working = state.clone();`，结束后 `*state = working;` |
| 人物表是 `BTreeMap` | `crates/world-sim/src/state.rs` 的 `Society.beings` |
| 事件日志是 `Vec` | `crates/world-sim/src/state.rs` 的 `Narrative.events` |
| 当前无并行执行器 | `world-sim` 无 rayon / `thread::spawn` / `par_iter`；`advance_once` 顺序遍历 `registry.systems()` |
| schema 当前为 21 | `crates/world-domain/src/version.rs` 的 `SchemaVersion::CURRENT` |
| 只支持 21 | `crates/world-store/src/snapshot.rs` 的 `SUPPORTED_SCHEMA_VERSIONS` |
| `WorldState` 12 个字段 | 9 个基础段 + `material` + `rules` + `world_ruleset` |
| 42 条注册 Tauri 命令 | `apps/studio/src-tauri/src/lib.rs` 的 `generate_handler!` 列表 |
| 当前投影是 JSON | `apps/studio/src/projection/client.ts` 使用 `invoke`；`app-api/src/projection.rs` 的 `MAX_PAGE_BYTES = 256 * 1024`，`limit > 500` 拒绝；`src-tauri` 中 `tauri::ipc::Response` 0 处 |
| 当前 UI 依赖极简 | `apps/studio/package.json`：`@tauri-apps/api`、React 19、contracts；没有 Router / TanStack Query / Zustand / Radix / Tailwind / Lucide / Playwright / `tauri-specta` |
| 生成器上限 768 星球 | `crates/world-gen/src/universe.rs`：`MAX_UNIVERSE_SYSTEMS = 64`、`MAX_PLANETS_PER_SYSTEM = 12` |
| release 无专项 profile | 根 `Cargo.toml` 只有 `[profile.dev]` / `[profile.test]`，没有 `[profile.release]` |
| `world-sim` 间接带 SQLite | `world-sim/Cargo.toml` 依赖 `world-store`；`world-store/Cargo.toml` 带 `rusqlite` 的 `bundled` 特性 |

## 3. W0：文档纠偏（先做，不改架构）

只修“数字与现状”，不重写设计。建议以代码为单一权威，删掉文档里的重复数字，或改为引用：

- `SchemaVersion`：`crates/world-domain/src/version.rs`
- 状态字段：`crates/world-sim/src/state.rs`
- 系统清单：`crates/world-sim/src/systems/mod.rs`
- Tauri 命令：`apps/studio/src-tauri/src/lib.rs`
- UI 依赖：`apps/studio/package.json` / `pnpm-lock.yaml`

### W0 必改清单

| 文件 | 现在的问题 | 改成 |
|---|---|---|
| `docs/05-domain-runtime-contracts.md` | §9.2 同时写 payload 9、`schema_version = 13`、`SUPPORTED_SCHEMA_VERSIONS = [9]`；迁移历史只到 `8 → 9`；开头写“九段”，§9.5 写“十段” | schema 21；`SUPPORTED_SCHEMA_VERSIONS = [21]`；迁移历史改为引用 `version.rs` 的权威记录，不手抄；状态统一为 12 字段（9 基础段 + material + rules + world_ruleset） |
| `docs/10-performance-budgets-and-transport.md` | §2.1 写当前 schema 5；迁移历史只到 5；§4.1 的 17/19 系统、1,000 being 是历史测量，不是 47 系统现状；§8 写“根 Cargo.toml 没有 `[profile.dev]`” | schema 21；把 17 系统测量明确标为历史、非 C1；把 profile 句改成“有 dev/test profile，但未设 opt-level，仍是 opt0” |
| `docs/01-architecture.md` | 开头仍是“蓝图；JOB-0001–0003”；kernel-vectors 写 44 条；P1 写“序列化+压缩+fsync” | 改成当前状态；kernel-vectors 50 条；P1 按 v1 不压缩改为“序列化 + blake3 + fsync，v1 不压缩” |
| `docs/07-studio-ui-and-projection.md` | 开头仍写 JOB-0004 施工中；§1 列 Router / TanStack / Zustand / Radix / Tailwind / Lucide / Playwright / `tauri-specta`，实际均未接入；§4.4 写 8 MB/32 MB 列式二进制，实际是 256 KB JSON、最多 500 行 | 标为当前状态；技术基线分“已接入”和“候选/未接入”两栏；二进制传输标“规范要求，尚未实现”；命令数写 42 |
| `README.md` | 旧口径写 37 个系统、九段 `WorldState`、18 条 IPC、五条人口臂 | 47 个系统、12 字段、42 条注册命令、六条人口臂；保留正确的“24 个 workspace 成员”（本轮新增 `tools/dev/repo-map`） |
| `tests/performance/README.md` | 写“六个系统”，但 combined 实际用 `default_registry()` 跑 47 系统 | 改成“combined 47；逐系统/逐阶段目前只覆盖 6/47”，并说明这是覆盖缺口 |
| `docs/14-execution-spec-v2.md` | 对照表写“47 个系统 + `WorldState` 九段 + 物质层” | 改为 12 字段：9 基础段 + material + rules + world_ruleset |
| `docs/06-feature-matrix.md` 的 CAP-027 | 只写 1,000 being × 1,000 tick 基线，没有说明逐系统只覆盖 6/47，也没有 C1/C2/C3 状态 | 增加“覆盖矩阵”：47 系统、6 个逐系统、0 个 C1、0 个 C2、0 个 C3；不要把历史测量写成当前覆盖 |
| `HANDOVER.md` | 开头写“最后一次交付是 JOB-0120”，但 `jobs/` 已到 JOB-0124；又描述 `D:\WorldCreation` 有 `.git`，本副本没有 | 明确它是“最近一次全量门禁记录”还是“最后交付”；不要把 HANDOVER 当作本副本的 revision 身份 |

### W0 不要做

- 不要改 `docs/03-implementation-plan.md`。
- 不要改 `docs/design/world-engine-20261124/`。
- 不要顺手改架构、目录或安全规则。
- 不要为了让文档通过而改代码；先让文档说真话。

### W0 验收

- 全仓检索不再出现“37 个系统”“18 条 IPC”“schema 5/9/13”“九段 WorldState”“kernel-vectors 44”这些旧口径，除非明确标为历史记录。**注意**：本文件 §1/§2 自身引用这些旧值来描述“待改文本”，属于被允许的历史引用；改完之后仍应在本文件之外 0 命中。
- `just check-boundaries`、`just check-generated`、`just verify` 仍然通过。
- 文档改动不触碰 schema、快照、金样、人口基线和 IPC 契约。

## 4. W1：性能证据（47 系统 + 覆盖矩阵）

目标不是马上变快，而是让“快不快”可测、可归因、可回归。

### W1.1 统一系统清单

`crates/world-sim/src/systems/mod.rs` 的 `default_registry_where` 注释已经写明：测量工具不应自己写系统列表，而应从出货列表过滤。当前 `tests/performance` 的 `SYSTEM_SPECS` 手写了 6 个，正是漂移来源。

建议：

- 用 `ALL_META` 或 `default_registry_where` 生成 47 个系统 id 的清单。
- 逐系统测量时，对每个 id 调 `default_registry_where(|meta| meta.id == id)`，不要手写 `make_*`。
- 逐阶段测量时，用 `default_registry_where(|meta| meta.stage == stage)` 建该阶段的 registry。
- combined 继续用 `default_registry()`，但报告里显式写 `systems_total = 47`、`systems_measured = 47`。

### W1.2 报告必须带覆盖矩阵

`perf-baseline` 的 JSON/human 报告至少增加：

- `systems_total`
- `systems_measured`
- `stages_total`
- `stages_measured`
- `c1_status`（`measured` / `not_modeled` / `blocked`）
- `c2_status`
- `c3_status`
- `snapshot_1gb_status`

不要只给一个总耗时数字。

### W1.3 C1 / C2 / C3 的真实状态

- **C1**：当前 `Being` 没有 detail/LOD 字段，`perf-baseline` 只有总 `--beings`。可以把 10,000 人跑起来，但不能表达“100 个高细节个体”，所以不是 C1 证据。先标 `not_modeled`；等 R6/LOD 落地后再接。
- **C2**：当前生成器上限 768 星球，C2 的 100,000 约是 130 倍，C2' 的 1,000,000 约是 1,300 倍。先标 `blocked`；不要用 768 星球的结果冒充 100k。
- **C3**：没有 72 小时长跑 harness。先标 `not_modeled`；不要用 1,000 tick 结果冒充 72 小时。

### W1.4 性能门禁

`just verify` 保持快速功能门禁，不要把长跑塞进去。新增独立的 `just test-performance`：

- 固定参考机 / nightly 或手动触发。
- 先记录，后门禁；阈值稳定后再加硬红线。
- 输出原始 JSON、机器信息、profile、seed、规模、预热、重复次数。
- 失败要能定位到系统/stage，而不是只报“总时间超了”。

### W1 验收

- 逐系统覆盖 47/47；逐阶段覆盖所有 stage。
- 报告能区分 combined、逐系统、逐阶段，不会把 stage 操作计数当成耗时。
- 不伪造 C1/C2/C3 数据；未建模/不可生成的项目明确标 `not_modeled` / `blocked`。
- `cargo test -p perf-baseline` 与 `just verify` 仍然通过。

## 5. W2：构建基线（release-perf）

不要直接改 shipping `[profile.release]`，先加一个独立 profile 做 A/B：

```toml
[profile.release-perf]
inherits = "release"
lto = "fat"
codegen-units = 1
```

运行方式：

```text
cargo run --profile release-perf -p perf-baseline -- --beings 1000 --ticks 6000 --runs 3 --json
cargo run --release -p perf-baseline -- --beings 1000 --ticks 6000 --runs 3 --json
```

要求：

- 同一台机器、同一输入、同一预热、至少 3 次；记录 P50/P99、CPU、RSS、构建时间。
- 先比较默认 release 与 release-perf；不要凭“LTO 通常更快”下结论。
- 如果收益成立，再决定是否提升为 shipping release；提升前必须重跑 JOB-0049 的可复现构建门禁。
- `mimalloc`/`jemalloc` 只在分配 profile 证明是热点后引入；不要和 LTO 混在一个变量里测。

### W2 验收

- A/B 原始结果保留；没有“只跑一次就宣布提升”。
- shipping release 配置未被动过，或提升决定有独立记录。
- 可复现构建、快照 hash、金样不受影响。

## 6. W3：热路径（全量克隆）

**前置条件：W1 + W2 已有基线。** 没有基线不要直接改 `advance_once`。

先做三件事：

1. 微基准：分别测 1,000 / 10,000 beings、不同事件日志长度下的 `WorldState::clone()` 耗时和内存。
2. 拆分归因：确认耗时主要来自 `Society.beings`、`Narrative.events`，还是其他段。
3. 设计回滚语义：`advance_once` 必须保持“系统失败时调用方状态不变”；不能简单改成原地修改。

候选方案（按风险从低到高）：

- 事件日志分块：`Narrative.events` 改成 `Vec<Arc<[EventEnvelope]>>` 或类似结构，追加只写新块，克隆只复制块指针。
- 分段 COW：给 `WorldState` 的段加 `Arc`，克隆是浅拷贝，写入时 `Arc::make_mut`；失败时丢弃 working，原状态不动。
- overlay + undo：系统写 change buffer，提交时按稳定顺序应用；失败用 undo 回滚。

约束：

- 不改 schema 就不改字节布局；如果必须改布局，单独开 schema job，升 `SchemaVersion`，重钉 kernel-vectors/world-golden/人口基线。
- 不允许用 `HashMap` 遍历顺序影响结果。
- 不允许把“全量克隆”换成“全局可变单例”来省内存。
- 并行化不能和克隆重构混在同一批；先串行、确定性，再谈并行。

### W3 验收

- 相同初始快照、相同输入日志，`state_hash` 与重构前逐位一致。
- `world-golden`、replay、fault-injection 通过。
- 1,000 / 10,000 beings 的 P50/P99 有可重复改善；没有改善就回滚，不保留“看起来更先进”的结构。
- `verification.md` 分别记录实测、推断、未验证、偏差、剩余风险。

### W3 结论（W3 归因批次，2026-11-26）：建议不做

先做完了上面三件前置事，结论是**不进入克隆重构**。证据见 `jobs/w3-clone-attribution/verification.md`。

| beings | 事件条数 | `WorldState` clone P50 | 占 combined tick P50 |
|---|---|---|---|
| 1,000 | 0 | 70.8 µs | 2.6% |
| 1,000 | 231 | 349.3 µs | 12.7% |
| 1,000 | 1,803 | 535.0 µs | 19.4% |

分母是同机 `--beings 1000 --ticks 60` 的 combined P50 = 2,751 µs。

**三个候选方案的实测代价**：

- **A 事件日志分块**：收益上限 30.2%（1,000 being / 1,803 事件档），但 `Vec<Arc<[T]>>` 多一层长度前缀，**字节必变** → 必须升 `SchemaVersion`、重钉 kernel-vectors 50 条 / world-golden 234 条 / 人口基线 6 臂；写站点 31 处。高成本、低收益。
- **B 分段 COW**：需先给 workspace 的 serde 开 `rc` 特性（当前 `cargo tree` 只显示 `alloc/default/derive/serde_derive/std`）。开之后 `Arc<T>` 按 `T` 编码，**字节可不变、不用 schema job**；但观测到 12 段里有 9 段每 tick 都变，只省下 material/ecology/economy/physical 那点，**约 4%**。
- **C overlay + undo**：类型不变、`state_hash` 天然一致，但 `applier` 的 55 个 `Mutation` 都要正确逆操作，回滚语义最难。

**为什么不做**：clone 占 tick 的 2.6%–19%，最好的方案 A 只能省 30%（还要升 schema），方案 B 约 4%。**Clone 这一项撑不起“tick P50/P99 可重复改善”这条验收标准。**

**两处必须知道的证据缺陷**（写在这里防止后面的人误用）：

1. bench 的 `clone_dropped` 口径测出 100.9 µs，而既有 harness 的空注册表 `advance_once`（**含** clone + 写回）只要 44 µs。纯 clone 比含 clone 的操作慢 1.4 倍，物理上不成立——测量位点本身存疑。好消息是方向更稳：真实 clone 若只有 44 µs，占比只会更低。
2. **10,000 being 档完全没有 combined 基线**（harness 只跑了 1,000 being / 60 tick），所以 10,000 档只有分子没有分母，那几行百分比算不出来。

**回滚语义的现成防线**：`crates/world-sim/tests/tick_outcome.rs:160-215` 逐项钉住“失败时调用方状态不变”，包括 `system_state.last_run` 两个系统都仍为 `None`——连调度器记账都不能留。将来真做 W3，这条测试变绿即说明回滚没破。

## 7. W4：并行（可选，后置）

### W4 结论（W4 可行性批次，2026-11-26）：不做，且理由是收益太小

用 W1 的 47 行逐系统数据算出。证据见 `jobs/w4-feasibility/analysis.md` 与 `data.md`。

**关键前提**：逐系统 `mean_us` 里含着一次完整 clone 的固定成本（每个系统单独一个 registry、各跑一遍）。扣掉它之后的**净 CPU 时间**：

| # | 系统 | stage | 净时间 | 占 tick |
|---|---|---|---|---|
| 1 | CognitionSystem | DecideLocal | 1,118.8 µs | **28.4%** |
| 2 | NeedsSystem | ResolveDomains | 449.8 µs | **11.4%** |
| 3 | ContactSystem | Sense | 61.2 µs | 1.6% |
| 4–10 | Occupation / Aging / Trade / NatureLife / Narrative / Underworld / Frontier | — | 19–32 µs 各 | ≤0.8% 各 |

clone 固定成本估计 **C ≈ 45 µs**，区间 [40, 50]，由 `kernel_baseline`（中位 45.5）、最便宜 10 条逐系统均值（49.5）、逐 stage 差分（约 12）三条线索交叉推出。C 在 40–50 间变动不改变任何结论。

**净时间 ≤10 µs 的有 29 个系统，前 2 名占 tick 的 39.9%。**

**收益上限**：

| 口径 | 可拿走 | 加速比 |
|---|---|---|
| 理想完全并行（stage 内全部同时跑） | 438.2 µs = 11.14% | 1.125× |
| 按声明冲突求最大权无冲突组 | **24.5 µs = 0.62%** | 1.006× |

后者才是现实值：DecideLocal 的 4 个系统两两全冲突（最多只能选 Cognition 自己），CommitFacts 只能选 Narrative，ResolveDomains 的 703 对里 568 对冲突，唯一能拼的是 Needs + Trade。

**结构判断**：`ResolveDomains` 一个 stage 挤了 38 个系统，但它们**按契约是串行依赖的**——`tick.rs:86` 的 `state: &working` 读的是「已 apply 过前面所有系统」的状态，`system.rs:38-50` 把这点写成契约原文（"a later system sees the changes an earlier one already landed"），另有 7 处 `cx.events` 按设计消费同 tick 事件。所以「同 stage 内并行」在当前契约下**语义上不可能**，不是声明保守。真要做得重写这 38 个系统的依赖契约。

**W3 先做也不会改变这个结论**：clone 只占 tick 的 1.14%，去掉后 Cognition/Needs 的绝对微秒数不变，能拿走的仍然是 24.5 µs。**「W3 做完占比更高所以更该并行」是错的推理。**

**三条建议不做**：29/47 系统净时间 ≤10 µs；现实并行上限 0.62%，而线程调度与 buffer 合并开销很可能吃掉它；`docs/15` §6 明令并行不得与克隆重构同批。

只有 W1 的逐系统数据证明存在多个 CPU-bound 系统时才做。

建议顺序：

1. 同 stage 内无冲突系统并行；每系统独立 change buffer。
2. 按稳定顺序提交，保持确定性。
3. 只有通过“顺序/并行 hash 一致”测试的系统，才允许 `parallel_safe: true`。
4. 使用 `RngScope` 的 seed/system/tick 派生，不引入全局 RNG。
5. 先做单 stage 小范围，再做多 stage；不要一次性重写 47 系统调度。

不做并行的情况：

- 逐系统耗时显示大部分系统很便宜，并行收益小于调度/合并开销。
- 同 stage 冲突太多，实际只能串行。
- 不能保证失败回滚和提交顺序。

## 8. W5：投影二进制（暂缓）

当前投影是 JSON、256 KB、最多 500 行；对当前页面规模够用。`docs/07` 的 8 MB/32 MB 列式二进制是规范目标，不是现状。

先不做，除非满足以下之一：

- 星图/大地图真实 payload 超过 256 KB 或 P95 超过 100 ms。
- C2 的 100k 星球生成器真正落地。
- 现有 JSON 分页在真实交互中成为瓶颈。

实现时再引入 `tauri::ipc::Response` + typed array；不要现在为了“看起来性能强”而增加一套未使用的二进制协议。

## 9. 明确不做

- 不换 Rust / Tauri / React / SQLite / postcard / llama-server 技术栈。
- 不因为 `docs/07` 列了 TanStack / Zustand / Radix / Tailwind 就加这些依赖；当前极简栈更轻。
- 不为了性能改 schema、快照字节或金样；要改就单独开 job。
- 不跳过 tick、不伪造 backpressure、不用固定假结果换绿灯。
- 不把历史测量（17/19 系统、1,000 being）写成 47 系统/C1 现状。
- 不改 `docs/03` 和设计包原件。

## 10. 新会话提示词

把下面这段复制到新会话：

```text
你现在在 E:\GitHub\我的项目\WorldCreation-main 开发。先按顺序读：
AGENTS.md、docs/13-world-engine-core-rewrite.md、docs/14-execution-spec-v2.md、
docs/05-domain-runtime-contracts.md、docs/06-feature-matrix.md、
docs/07-studio-ui-and-projection.md、docs/10-performance-budgets-and-transport.md、
docs/15-performance-and-docs-handoff.md。

本次任务不是继续做审计，而是按 docs/15 的 W0 → W1 → W2 顺序落地；
W3（全量克隆重构）必须先有 W1/W2 的 release 基线，不要提前动 tick。
W4（并行）和 W5（二进制 IPC）先不做。

硬约束：
- 先按 AGENTS.md 建立 jobs/<JOB-ID>/contract.md，范围只写 W0/W1/W2；
  本文件不是 contract，不能替代它。
- 不改 docs/03、不改 docs/design/world-engine-20261124/。
- W0 只修文档数字与现状，不改架构；W1/W2 不改 schema、不改快照字节、不改金样。
- 不伪造 C1/C2/C3 数据：C1 没有 LOD/detail 模型就标 not_modeled；
  C2 当前生成器上限 768 星球就标 blocked；C3 没有 72h harness 就标 not_modeled。
- 性能结论必须带机器、profile、输入规模、预热、重复次数、原始结果；
  没有 release 基线就不要声称“变快”。
- 保持确定性：单写者、整数 tick、无全局 RNG、无 HashMap 遍历顺序、
  系统失败时调用方状态不变。

执行顺序：
1. 先输出 W0 的文件清单和 W1/W2 的 contract 草案，等我确认；
2. 做 W0：修 docs/05、docs/10、docs/01、docs/07、README、
   tests/performance/README、docs/14、docs/06 CAP-027、HANDOVER 的过期口径；
3. 做 W1：把 tests/performance 的逐系统覆盖从 6 扩到 47，
   报告加 systems_total/systems_measured/stages_total/stages_measured/
   c1_status/c2_status/c3_status；新增独立 just test-performance，不塞进 verify；
4. 做 W2：加 [profile.release-perf]（lto=fat, codegen-units=1），
   与默认 release 做同机 A/B，保留原始结果；不要直接改 shipping release；
5. 停下来汇报 W0/W1/W2 结果、未验证项和 W3 建议，不要自行开始大规模重构。

每批结束给出：改了哪些文件、跑了哪些命令、exit code、关键输出、
未验证项、偏差、剩余风险。不要用“应该”“大概”代替实测。
```

## 11. 已知未知

- 本副本没有 `.git`，所有结论只对当前工作树有效；新会话开始时先确认是否有版本库或快照。
- 没有跑 release 基准；`advance_once` 全量克隆的实际耗时占比是结构推断，不是实测。
- 没有跑全量 `just verify`；`HANDOVER.md` 里的 3,670 tests 是历史记录，不是本轮复核。
- C1/C2/C3、1 GB 快照保存都还没有实测证据。
- 文档中的旧数字可能有些是历史记录；W0 修改时必须保留“历史测量”的上下文，不能把历史事实改成现状。
