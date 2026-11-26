# W4 可行性批次 — W4（系统并行）可行性分析

> 只读分析，生产代码零改动。原始表格与逐系统数据见同目录 `data.md`。
> 数据来源：`.tmp/w2-{release,releaseperf}-{1,2,3}.jsonl`（W1 产出，release ×3 + release-perf ×3，各 1,000 tick combined + 200 tick 逐系统/逐 stage，世界 1,000 beings / seed 1 / realistic_earth）。
> 全部数字取自这 6 个文件，未跑新的性能测试。

## 结论（先看这里）

**W4 不该做。理由是"收益太小，不值得"，而且并行的现实形态还额外受一层结构限制——但不是"结构绝对不允许"。**

- 收益侧：按 47 个系统声明的镜头冲突精确求解，能真正并行起来的最大一组只有 **NeedsSystem + TradeSystem 两个**，上限收益 **≈ 24 µs / tick = 0.6%**（按 t 检验级别的噪声看，这在一台 20 逻辑核的机器上被调度开销吃掉的风险极高）。
- 结构侧：38 个系统挤在 `ResolveDomains`，且它们之间是**真实的串行数据依赖**（`tick.rs:70-110`：每个系统跑在**上一个系统的写已经 apply 进去的** `working` 上）。这不是声明保守，是语义要求。但"结构不允许"只对**声明口径下**成立：同一 stage 内部理论上可以用显式的"只读快照 + 提交"契约把一部分系统改造成无依赖，代价是改语义、改系统实现、改冲突表，那已经不是"并行调度"而是"重写系统依赖"。
- 决定性的第三条理由（比上面两条更硬）：**耗时高度集中在两个系统上，而其中一个正是并行不掉的串行头**。CognitionSystem 一个系统就占 combined tick 的 **28.4%**；它和 DecideLocal 里另外三个系统两两冲突，**无冲突组里只能有它自己**，并行收益 0。NeedsSystem 占 11.4%，它是 ResolveDomains 里最重的那个，按声明冲突它只能和 TradeSystem 同跑，收益 24 µs。

对应 `docs/15` §7 的三条"不做并行的情况"，**三条全部命中**：

| `docs/15` §7 的不做条件 | 本次实测 | 是否命中 |
|---|---|---|
| 逐系统耗时显示大部分系统很便宜，并行收益小于调度/合并开销 | 47 个系统里 29 个净时间 ≤ 10 µs，40 个 ≤ 20 µs；能并行的最大组收益 24 µs | **命中** |
| 同 stage 冲突太多，实际只能串行 | 声明冲突 887 条，其中 ResolveDomains 一个 stage 就 873 条；38 个系统的 703 对里 568 对（80.8%）有声明冲突 | **命中** |
| 不能保证失败回滚和提交顺序 | `tick.rs:65` 的整 tick 克隆就是当前的失败回滚机制，并行化的前提是先把它换掉（即先做 W3），W3 与 W4 又被 `docs/15` §6 明令不许同批 | **命中** |

## 1. 逐系统成本的真实构成：clone 固定成本的估计

### 1.1 为什么必须先扣掉它

`tests/performance/src/measure.rs:732-753` 的 `measure_systems` 对 47 个系统**各建一个只含它自己的 registry**，然后 `run_series` 跑 200 tick。而 `run_series`（`measure.rs:651-712`）每个 tick 调一次 `advance_once`，`advance_once`（`crates/world-sim/src/tick.rs:64-65`）第一件事就是：

```rust
let tick = state.meta.tick;
let mut working = state.clone();          // tick.rs:65
```

所以**每一条逐系统 mean_us 里都含一次完整的 `WorldState` clone**。报告自己也写明了这一点（`.tmp/w2-release-1.jsonl` 的 `systems.note`）：

> "each row is a separate one-system-at-a-time run, not a decomposition of the combined tick"

这不是可忽略的小项：本仓的 W3 测量已经实测出 1,000 being / 24 tick 时单次 clone 保留口径 P50 = **349.3 µs**、丢弃口径（分配器复用，正是 kernel_baseline 的口径）P50 = **169.1 µs**（`jobs/w3-clone-attribution/verification.md` §3.2）。

### 1.2 三条线索

**线索一 · `tick.kernel_baseline`。** `measure.rs:714-722` 的 `measure_kernel_baseline` 用一个**空 registry**（`SystemRegistry::new(Vec::new())`）跑同一条 `run_series`。空 registry 意味着 `tick.rs:70` 的循环一次都不进，于是这个 tick 剩下的全部工作就是 `tick.rs:65` 的 clone 加上 tick/revision 自增。这是三条线索里**唯一一条纯 clone 的直测**。

6 次运行：mean = **81.0 / 48.0 / 47.0 / 43.0 / 41.0 / 44.0 µs**，p50 = 74.0 / 43.0 / 43.0 / 39.0 / 39.0 / 41.0 µs。
中位数 **45.5 µs（mean）/ 42.0 µs（p50）**。

第一个文件（`w2-release-1`）是个冷启动离群值：它的 combined 也是 6 次里最高的（4,633 µs），文件内 `tick.last_100_mean_ms = 8.423` 对 `first_100 = 3.121`，说明那次运行整体处于降频/抢核状态。剩下 5 次非常一致（41–48 µs）。

**线索二 · 最便宜的几条逐系统数字。** 47 条里净时间接近 0 的系统，其 mean_us 基本就是"一次 clone + 一点点"：
ReliefSystem 47.6（200 tick 共 9 次 mutation）、DynastySystem 48.9、ProductionSystem 49.0、ExtractionSystem 49.5、MaintenanceSystem 49.5、CalendarSystem 49.5。
**最便宜 10 条的均值 = 49.5 µs**，最小值 47.6 µs。这条线索给出的是**上界**：它包含 clone 加上那个系统自己的（极小）CPU 时间，所以真值只会比它低，不会更高。

**线索三 · 逐 stage 一起跑。** `measure_stages`（`measure.rs:761-789`）把**同一 stage 的系统放进一个 registry**跑 200 tick。一个含 n 个系统的 stage 跑一次，clone 次数是 n（不是 n+1，也不是 1），所以

> 隐含 clone ≈ (Σ 该 stage 各系统单跑的 mean_us − 该 stage 一起跑的 mean_us) / (n − 1)

| stage | n | 隐含 clone（6 次运行） | 说明 |
|---|---|---|---|
| CommitFacts | 3 | 88.2 / 46.4 / 52.6 / 48.3 / 47.9 / 45.0 | n−1=2，中位 ~48 |
| DecideLocal | 4 | 26.4 / 66.4 / 13.9 / −7.2 / 23.4 / 31.0 | n−1=3，抖动大（被 Cognition 主导，噪声被放大 3 倍） |
| ResolveDomains | 38 | 16.1 / 13.2 / 14.1 / 11.5 / 10.3 / 10.9 | n−1=37，分母最大、信噪比最好，中位 ~12 |

ResolveDomains 那一行把 37 次 clone 的差值摊到 37 个 clone 上，所以它天然最稳——但得到的是 **12 µs 上下，明显低于线索一的 42–45 µs**。

**为什么线索三偏低？** 两个原因，都可核对：

1. 分母口径。stage 一起跑时这 n 个 clone 是**背靠背**的，每次 clone 之后紧跟着跑系统、状态被改、再 clone；而 kernel_baseline 是 clone→立刻丢弃→再 clone，分配器复用同一批块。两者的分配器/缓存状态不同，同一份 state 的 clone 在两种上下文下不是同一个数。
2. `Σ mean_us` 里的那 38 个 mean 各自还含它们**自己那次运行**的 clone，而 stage 一起跑时 38 个系统共享同一个 working 状态、只有 38 次 clone——`Σmean − stage` 实际是 (37 次 clone 在 solo 上下文的成本) − (37 次 clone 在 stage 上下文的成本) + 系统 CPU 差异。系统 CPU 部分在 solo 上下文里也被测量了两次（一次含、一次不含），所以这个差分近似是干净的，但前提是两种上下文的 clone 成本相同——实测显然不完全相同。

### 1.3 结论：取 **C ≈ 45 µs，区间 [40, 50]**

| 线索 | 估计值 | 偏向 |
|---|---|---|
| ① 空 registry（纯 clone 直测） | **45.5（mean）/ 42.0（p50）** | 最直接的 clone 成本；含空 tick 的固定开销（tick/revision 自增、`stage_ops` 空向量） |
| ② 最便宜 10 条逐系统均值 | **49.5（上界）** | clone + 极小系统时间，只会偏高 |
| ③ ResolveDomains 差分（37 个分母） | **~12（下界）** | 上下文差异导致系统性偏低 |
| ③ Σsolo − combined 差分（46 个分母） | 37.1 / −19.1 / 0.5 / −4.1 / −4.6 / −5.0（中位 −4.4） | **不可用**：它假设 47 个 solo run 的成本等于 combined 的一倍，而实际上 combined 里很多系统按 cadence 并不每 tick 跑、clone 的 state 也不同。负值就是这个假设错的直接证据 |

**采用 C = 45 µs**（①的 mean 与 ②的下界之间，且贴近 ①）。**不确定性 [40, 50] µs，约 ±11%。**

对结论的影响：C 在 40–50 之间变化时，CognitionSystem 的净时间从 1114 变到 1124 µs、NeedsSystem 从 445 变到 455 µs、能并行的最大组收益从 19.6 变到 27 µs——**W4 的判断不变**。C 要是真到了 60 µs，第 1 名的占比还会更高，对 W4 更不利。换句话说，**这个估计的不确定性不改变任何结论**。

逐系统表在 **C=45 时没有出现负的净时间**（最少的是 ReliefSystem 的 +2.55 µs，其次是 DynastySystem +2.9、ProductionSystem +3.0）。这本身是一条正面交叉验证：说明 C 没估到天上去。把 C 拉到上限 50 µs 时，会出现 **6 个轻微负值**（ReliefSystem −2.45、DynastySystem −1.07、ProductionSystem −0.97、ExtractionSystem −0.55、MaintenanceSystem −0.49、CalendarSystem −0.49）——按任务要求如实说明：这些是**噪声 + clone 估计偏高的信号**，绝对值都落在 C 的 ±11% 不确定区间内，且都属于「200 tick 只跑 9–209 次 mutation」的空转系统，结论上应读作「净时间 ≈ 0」，而不是「系统时间是负的」。反过来把 C 压到下限 40 µs 时，47 条全部为正，最小 +7.55 µs。

### 1.4 一处必须说清的偏差

kernel_baseline（45 µs）比 W3 归因批次 实测的"1,000 being / 24 tick 单次 clone 丢弃口径 P50 = 169 µs"低一大截。原因不是矛盾的：W3 归因批次 那次的事件日志已经养到 231 条（clone 要连带复制 `Narrative.events`），而 harness 里的逐系统/kernel_baseline 序列从**初始状态**起跑，`coverage_ticks = 200` 期间日志只长到 tick 0 的那个量级。所以 45 µs 是"tick 0 附近的 clone"，169 µs 是"tick 24 之后的 clone"。**本报告的所有 C 都是 tick-0 量级的 clone**，与逐系统数字来自同一段序列，口径一致。

## 2. 有多少个系统真正 CPU-bound

**判据（本报告自己定的，写在这里供复核）：**

- **net > 50 µs** → 真 CPU-bound 系统（单系统吃掉 tick 的 1% 以上，且明显高于 clone 固定成本的量级）；
- **10 < net ≤ 50 µs** → 有真实但很小的 CPU 成本；
- **net ≤ 10 µs** → 实质上接近 0，与"clone + 一个空转系统"不可区分（C 的不确定性就有 ±5 µs）。

### 2.1 前 10 名

分母用 `combined` 中位数 **3,936 µs**（6 次运行 combined mean 的中位数）。

| # | 系统 | id | stage | cad | mean_us | **net_us** | 占 Σnet | **占 combined** | p99_us |
|---|---|---|---|---|---|---|---|---|---|
| 1 | CognitionSystem | 15 | DecideLocal | 1 | 1163.8 | **1118.8** | 53.5% | **28.43%** | 1822 |
| 2 | NeedsSystem | 2 | ResolveDomains | 1 | 494.8 | **449.8** | 21.5% | **11.43%** | 842 |
| 3 | ContactSystem | 5 | Sense | 1 | 106.2 | 61.2 | 2.9% | 1.55% | 190 |
| 4 | OccupationSystem | 44 | DecideLocal | 24 | 77.1 | 32.1 | 1.5% | 0.82% | 421 |
| 5 | AgingSystem | 46 | DecideLocal | 24 | 70.9 | 25.9 | 1.2% | 0.66% | 349 |
| 6 | TradeSystem | 17 | ResolveDomains | 1 | 69.5 | 24.5 | 1.2% | 0.62% | 95 |
| 7 | NatureLifeSystem | 19 | ResolveDomains | 12 | 68.5 | 23.5 | 1.1% | 0.60% | 253 |
| 8 | NarrativeSystem | 6 | CommitFacts | 1 | 64.8 | 19.8 | 0.9% | 0.50% | 124 |
| 9 | UnderworldSystem | 23 | ResolveDomains | 1 | 64.7 | 19.7 | 0.9% | 0.50% | 170 |
| 10 | FrontierSystem | 34 | ResolveDomains | 1 | 64.2 | 19.2 | 0.9% | 0.49% | 324 |

前 10 合计 **1,794.6 µs = Σnet 的 85.7% = combined 的 45.6%**。完整 47 行见 `data.md` §C。

### 2.2 接近 0 的那一批

- **net ≤ 5 µs：6 个**（ReliefSystem 1.5、DynastySystem 2.9、ProductionSystem 3.0、ExtractionSystem 3.4、MaintenanceSystem 3.5、CalendarSystem 3.5）
- **net ≤ 10 µs：29 个**（47 个里的 62%）
- **net ≤ 20 µs：40 个**（85%）
- **net > 50 µs：只有 3 个**（Cognition、Needs、Contact）

### 2.3 这就是 Amdahl 的上限

只有 3 个系统够得上 CPU-bound，而其中**两个（Cognition 28.4% + Needs 11.4%）合计 39.9% 的 tick**。剩下 44 个系统加起来才 2,093 − 1,569 = 524 µs（13.3%）。

**即使把剩下 44 个系统全部并行且耗时归零，tick 也只从 3,936 µs 降到 3,936 − 524 = 3,412 µs，加速 1.15×。** 而 Cognition 单独一个系统就值 28.4%，它并行不掉的话，任何并行方案的收益天花板都低于那条线。

## 3. 并行的结构障碍

### 3.1 47 个系统落在哪些 stage（自己数的）

来源：`crates/world-sim/src/systems/mod.rs:289-337` 的 `ALL_META`，逐个 `META` 的 `Stage::` 实参（行号为 `Stage::` 所在行）：

| stage | 系统数 | 出处（示例，全表见下） |
|---|---|---|
| DerivePhysical | **1** | `systems/nature_world_system.rs:67` |
| Sense | **1** | `systems/contact_system.rs:40` |
| DecideLocal | **4** | `systems/cognition_system.rs:68`、`movement_system.rs:148`、`occupation_system.rs:62`、`aging_system.rs:62` |
| ResolveDomains | **38** | `systems/needs_system.rs:125` … `systems/relief_system.rs:60`（38 个文件，见下表） |
| CommitFacts | **3** | `systems/calendar_system.rs:38`、`narrative_system.rs:52`、`chronicle_system.rs:65` |
| 合计 | **47** | — |

**上一批自报的 "ResolveDomains 38 / DecideLocal 4 / CommitFacts 3 / Sense 1 / DerivePhysical 1" 核实无误。**

ResolveDomains 的 38 个（`Stage::` 行号）：`stage/ambiance.rs:486`、`stage/anchor.rs:535`、agriculture:74、bureaucracy:67、civilization_stage:50、construction:54、consumption:80、culture:72、customs:66、diplomacy:56、dynasty:61、exploration:75、extraction:77、faction:70、farming:77、frontier:72、husbandry:66、industry:82、information:51、land:65、law:67、life_cycle:68、logistics:93、maintenance:48、market:60、military:57、nature_life:79、needs:125、population:154、production:57、relief:60、religion:63、resource:53、sports:66、technology:61、trade:180、underworld:73、war:82（`crates/world-sim/src/systems/*.rs`）。

注意 `Stage` 枚举本身有 9 个变体（`crates/world-domain/src/stage.rs:14-33`），但 `ValidateInputs` / `ApplyAcceptedProposals` / `BuildProjections` / `SnapshotBoundary` 四个**没有出货系统**——报告里也已如实记录（`coverage.stages_without_systems`）。

### 3.2 是不是全都 `parallel_safe: false`

**是，47/47 全部 `false`。** 三重证据：

1. 静态核对：逐个解析 47 个 `META` 定义的 `parallel_safe` 实参，结果全为 `false`。
2. `crates/world-sim/tests/registry_validation.rs:203-218` 的 `the_shipped_registry_has_no_parallel_safe_system` 断言：

   ```rust
   assert!(!meta.parallel_safe,
       "system {} claims parallel safety while the kernel runs everything serially", meta.id);
   ```
   注释（205-207 行）说得很直接："This slice runs every system serially, stage by stage, so no shipped system can honestly claim it is safe to run concurrently with a peer of its stage: the flag only becomes meaningful once a scheduler honours it, and none does yet."

3. `crates/world-sim/src/systems/mod.rs:139-143`："Conflicts between two *different* systems of one stage are only allowed for systems declaring `parallel_safe: false`, **which is every system in this batch**."

冲突集合：**887 条**，本次用解析出的 47 份 `META` 独立重算得到 **887 条，逐条匹配**（按 stage 分布：CommitFacts 3、DecideLocal 11、ResolveDomains 873）。

### 3.3 关键判断：38 个系统挤在 ResolveDomains，同 stage 并行在语义上可不可能

**答案：按当前系统契约，不可能——而且不是"声明保守"，是语义本来就要求串行。**

三条代码证据：

**证据 A —— 每个系统读到的是上一个系统刚提交的写。** `crates/world-sim/src/tick.rs:70-110`：

```rust
for system in registry.systems() {                    // tick.rs:70
    let meta = *system.meta();
    if !is_due(&working, meta.id, meta.cadence, tick) { continue; }
    ...
    let cx = SystemContext {
        state: &working,                              // tick.rs:86  ← 读的是"已经 apply 过前面所有系统"的状态
        tick,
        rng: RngScope::new(working.meta.world_seed, meta.id, tick),
        events: &working.narrative.events[first_event..],   // tick.rs:89 ← 同一个 tick 里前面系统刚 append 的事件
    };
    system.run(&cx, &mut changes)?;                   // tick.rs:91
    ...
    let report = applier::apply(&mut working, &changes, &ctx)?;   // tick.rs:102 ← 立刻落地，下一个系统看得见
}
```

`crates/world-sim/src/system.rs:38-50` 的 `SystemContext` 字段文档写死了这个契约：

> `pub state: &'a WorldState` — "The world as committed so far this tick. **Systems run in commit order, so a later system sees the changes an earlier one already landed.** A system never sees its own pending `ChangeSet`."
>
> `pub events: &'a [EventEnvelope]` — "Events committed **earlier in this same tick**, in ascending sequence order."

**证据 B —— 这个依赖是设计出来并被写进文档的，不是巧合。** `crates/world-sim/src/systems/mod.rs` 的模块文档：

- 145-150 行："Execution order is `(stage, SystemId)` ascending … Inside `ResolveDomains` the ids are deliberately assigned so that the food chain runs in causal order within one tick: 7 produces grain, 8 mills it into meal, 9 eats meal and grain, and 10 prices what is left and settles the trade. **A later system sees the writes of an earlier one, so `MarketSystem` quotes the prices of the very tick in which the food was eaten.**"
- 154-158 行："Each of them **reads what the ones before it wrote in the same tick**, so a birth can already be counted by the faction and the stage systems on the tick it happens."
- 104-107 行：22→23→24 的顺序有具体语义理由（"a death is what frees a bond…"）。

**证据 C —— 有系统按设计直接消费同 tick 的事件窗口。** 6 个出货系统 + 1 个 stage 模块读 `cx.events`（同 tick 刚提交的事件）：
`systems/life_cycle_system.rs:191`（`life::deaths_this_tick(cx.events)`）、`customs_system.rs:167`（同）、`underworld_system.rs:73`（同）、`information_system.rs:98`（`contact_graph(cx.events)`）、`law_system.rs:125`（`reviews_in(cx.events)`）、`chronicle_system.rs:181`、`stage/anchor.rs:630,687`。
这些系统**必须**看到本 tick 里 `NeedsSystem`（`tick.rs` 里 `SetBeingAlive`/死亡）刚提交的事件。让它们与产生事件的系统并行，等于让它们读一个空窗口——行为会变，不是变慢而已。

**所以：**

- 在**当前 `SystemContext` 契约下**，ResolveDomains 内部的"并行"不是调度问题，是**语义不可能**：并行的定义就是"互相看不见对方的本次写"，而这 38 个系统里有相当一部分显式依赖看得见。
- 但这不等于"物理上绝对不允许"。理论上可以重新设计成"只读快照 + 多份 change buffer + 按稳定顺序提交"，并把那些确实不依赖同 tick 写的系统拆出来单独分组——那需要逐个系统证明它不读同 tick 事件、不与同 stage 任何系统的写相交。本次的静态分析给出的答案是：**做这件事的收益上限只有 24 µs/tick（见 §3.4），而代价是重写 38 个系统的依赖契约 + 重生成 887 条冲突表 + 重钉所有 golden/replay。**
- 这正是 `docs/15` §7 第 3 条"不能保证失败回滚和提交顺序"的实质内容：当前唯一的回滚机制就是 `tick.rs:65` 的整 tick 克隆。并行后每系统一份 buffer、失败要整体回滚，必须先有 W3 的 COW/undo 语义；而 `docs/15` §6 又明令"并行化不能和克隆重构混在同一批"。

### 3.4 就算把冲突当"可以重新声明"，收益能到多少

两个层次都算了：

**(a) 完全并行（不现实的上限，用来封顶）**：假设每个 stage 内所有系统同时跑、耗时取最大值（stage 屏障仍然存在）。

| stage | n | Σnet | max net | 理想节省 |
|---|---|---|---|---|
| DerivePhysical | 1 | 5.3 | 5.3 | 0 |
| Sense | 1 | 61.2 | 61.2 | 0 |
| DecideLocal | 4 | 1188.8 | 1118.8 | 70.0 |
| ResolveDomains | 38 | 796.5 | 449.8 | 346.7 |
| CommitFacts | 3 | 41.3 | 19.8 | 21.5 |
| **合计** | 47 | 2093.1 | — | **438.2 µs = 11.1% of tick，加速 1.125×** |

**(b) 按当前声明冲突（现实上限）**：用 `parallel_conflicts()` 的镜头语义（Writes∩Writes 或 Writes∩Reads 即冲突）在"兼容"图上精确求最大权团（branch-and-bound，不是启发式）：

| stage | 最大权无冲突组 | 组内 Σnet | 该 stage 最大单项 | **实际节省** |
|---|---|---|---|---|
| DecideLocal | 只有 CognitionSystem（4 个系统 6 对**全部冲突**，0 对可并行） | 1118.8 | 1118.8 | **0** |
| ResolveDomains | NeedsSystem + TradeSystem（703 对里 135 对无声明冲突，但权重大头互相冲突） | 474.3 | 449.8 | **24.5 µs** |
| CommitFacts | 只有 NarrativeSystem（3 个系统全部 WriteWrite Narrative） | 19.8 | 19.8 | **0** |
| **合计** | — | — | — | **24.5 µs = 0.62% of tick，加速 1.006×** |

换 C=50 µs 重算，结论不变（无冲突组仍是 Needs+Trade，节省 19.6 µs）。

**为什么 135 对"无声明冲突"却只能凑出 2 个？** 因为能并行的必须是**两两**都不冲突：NeedsSystem 写 `Society`、`Narrative`，这两个镜头几乎和 ResolveDomains 里所有系统都相交（38 个里 27 个读或写 Narrative、9 个写 Society），所以它的兼容集合只有 TradeSystem 一个。权重集中在少数几个镜头上的系统，天然无法互相并行。

## 4. 结论

### 4.1 W4 该不该做

**不该做。** 判断依据按重要性排序：

1. **收益太小，不值得**（首要理由）。现实上限 24.5 µs/tick = **0.62%**，加速 1.006×。连理想化的、不考虑任何冲突的完全并行也只有 11.1% / 1.125×。而这 0.62% 还没扣并行本身的成本（线程池调度、每系统 change buffer 分配、跨线程合并 change set、确定性的稳定排序）——以 25 µs 的预算，在一个 tick 只有 3.9 ms 的场景下，这些开销大概率**超过**收益。
2. **耗时极度集中，Amdahl 封顶**。CognitionSystem 一个系统 28.4%，NeedsSystem 11.4%，两个就 39.9%。它们恰好是"并行不掉"的那两个（Cognition 在 DecideLocal 里与其余三个全部冲突，组里只能有它自己）。
3. **结构上，当前语义要求串行**（`tick.rs:86-102` + `system.rs:38-50` + `systems/mod.rs:145-158`）。要打破它就得改系统依赖契约，那不是并行调度，是重写。

### 4.2 "结构不允许"还是"收益不够"

**两者都有，但分量不同：**

- **「收益不够」是决定性的**。即使结构完全允许并行（§3.4(a) 的理想上限），收益也只有 11.1%（438.2 µs）。而这 438.2 µs 里，ResolveDomains 贡献 346.7 µs、DecideLocal 贡献 70.0 µs——**ResolveDomains 的 346.7 µs 是「把这个 stage 除 NeedsSystem 之外的全部并行掉」才拿到的数，而 NeedsSystem（449.8 µs，占该 stage Σnet 的 56.5%）本身就是并行不掉的那个**。换句话说，理想上限里有 79% 是「并行掉一堆本来就很便宜的系统」，而不是「并行掉贵的那个」。
- **"结构不允许"是当前契约下的硬约束，但不是绝对的**。准确说法是：**在 `SystemContext` 的"后跑的系统看得见先跑系统的写"契约下，ResolveDomains 内部串行是语义要求，不是保守声明。** 想并行必须先改契约（重写系统、重钉 887 条冲突、重跑 golden/replay），成本远超收益。
- **还有第三条独立的硬约束**：失败回滚。`tick.rs:65` 的整 tick 克隆是当前唯一的回滚机制，而 `docs/15` §6 明令"并行化不能和克隆重构混在同一批"。所以 W4 在流程上必须排在 W3 之后。

**如果 W3 不做，W4 连动手的前提都不齐（回滚语义）；如果 W3 做了，W4 的收益反而更小（见 §4.4）。** 这是一个"两头堵"的局面，这也是建议**不做 W4** 的最短论证。

### 4.3 如果非要做（不推荐）

- **哪几个系统**：只有 `NeedsSystem` + `TradeSystem` 这一对（ResolveDomains 内唯一有意义的无冲突组），收益 24.5 µs。
- **预期收益上限**：**0.62%**（24.5 / 3936），加速 1.006×。
- **需要改的文件**：`crates/world-sim/src/tick.rs`（调度循环，70-110 行）、`crates/world-sim/src/registry.rs`（`SystemRegistry::new` 的 `ParallelUnsafe` 校验，108-130 行）、`crates/world-sim/src/system.rs`（`SystemContext` 契约）、`crates/world-domain/src/stage.rs:142-143`（`parallel_safe` 语义）、`crates/world-sim/tests/registry_validation.rs`（887 条钉死冲突集要重生成）、`Cargo.toml`（要新增并行执行器依赖，如 rayon —— 本仓 `world-sim` 当前无 rayon / `thread::spawn` / `par_iter`，见 `docs/15` 第 27 行的审计结论）。
- **风险**：① 确定性（`AGENTS.md` §3.1 "并行系统只能写自己的 change buffer；提交顺序必须显式且稳定"）；② `parallel_safe: true` 只有在"顺序/并行 hash 一致"测试通过后才允许（`docs/15` §7 第 3 条），而 NeedsSystem 写 `Society` + `Narrative`、TradeSystem 写 `Economy` + `Polity`，两者目前是**真的**无冲突（本次重算确认），但要把 NeedsSystem 标成 true，就必须同时证明它和 ResolveDomains 里**其余 36 个**都不冲突——它跟其中大部分都冲突，所以只能靠"分组调度"而不是"标 true"。③ 失败回滚要靠 W3。

### 4.4 如果 W3（去掉全量克隆）先做，W4 的收益估计怎么变

用本次数字直接算（C = 45 µs，combined 中位数 3,936 µs）：

| 项 | 现在 | W3 之后 | 变化 |
|---|---|---|---|
| combined tick | 3,936 µs | **3,891 µs** | −45 µs（−1.14%） |
| CognitionSystem 净时间 | 1,118.8 µs | 1,118.8 µs（**不变**） | 它不是 clone 成本 |
| Cognition 占 tick | 28.43% | **28.76%** | **占比变大** |
| NeedsSystem 占 tick | 11.43% | 11.56% | 占比变大 |
| 前 2 名合计占 tick | 39.86% | **40.32%** | 占比变大 |
| W4 理想上限（438.2 µs） | 11.14% | **11.26%** | 占比变大 |
| W4 现实上限（24.5 µs） | 0.62% | **0.63%** | 几乎不变 |

**结论：W3 先做会让 W4 的相对收益略微变大（0.62% → 0.63%，理想上限 11.14% → 11.26%），但绝对收益一分不变（仍是 24.5 µs / 438.2 µs）。**

反过来说，**W3 做掉之后 W4 更没有理由做**：因为 W3 消掉的是那 45 µs 的固定成本，而并行要对付的正是"扣掉 clone 之后剩下的那部分"，这部分里 Cognition+Needs 占了 74.9%，并行不掉。W3 把分母做小了 1.14%，却让"并行不掉的那部分"从 39.86% 涨到 40.32%——**Amdahl 的天花板是被抬高的，不是被压低的，但绝对值一动不动，所以任何以"占比"为理由推进 W4 的论证都是错的。**

顺带一个数量级的对照（供决策参考，不是本次结论）：W3 归因批次 已经实测 `WorldState::clone()` 在 1,000 being / 24 tick 时 P50 = 349.3 µs（保留口径）——那个数远大于这里 kernel_baseline 的 45 µs，因为 deep tick 之后日志长、状态大。**在世界推进到 tick 数很高时，clone 的绝对成本会长到 349 µs 量级，而 W4 能拿走的仍然只是那 24.5 µs。** 这条对比比本节的占比分析更能说明"该做的是 W3，不是 W4"。

## 5. 未验证 / 剩余风险

- **未验证**：C = 45 µs 是三条线索交叉推出来的，**没有直接测量过**"空 registry 一次 tick 到底多少次 clone、clone 本身多少 ns"这种分离测量。W3 归因批次 的 clone-bench 测的是深 tick 后的状态，口径不同。
- **未验证**：并行后的真实调度开销。本报告用的是"净 CPU 时间"口径，没有扣线程池唤醒、buffer 分配、合并提交的成本；考虑到预算只有 24.5 µs，这些开销很可能让净收益为负。**这正是"不该做"的一部分理由，但它本身没有被实测验证过。**
- **未验证**：``NeedsSystem + TradeSystem`` 并行后行为是否真的等价——需要"顺序/并行 hash 一致"测试，本报告只做了静态的镜头冲突分析，没有跑过。
- **偏差**：第 1 个数据文件（`w2-release-1`）整体偏慢（combined 4,633 vs 其余 3,774–3,915，kernel_baseline 81 vs 41–48），我把它保留在 6 次均值里没有剔除；如果剔除，Cognition 的均值会降低约 3%，不改变任何结论。
- **机器与口径**：Windows x86_64，release / release-perf（lto=fat, codegen-units=1）两个 profile 各 3 次；1,000 beings、seed 1、realistic_earth、1,000 tick（combined）/ 200 tick（逐系统）；预热 0 轮（报告 `warmup_rounds: 0`）。这些都由 W1 的报告记录，本次未重跑。
