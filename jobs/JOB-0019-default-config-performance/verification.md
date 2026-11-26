# JOB-0019 — 默认配置性能（`census` 1000 beings）验证报告

| 项 | 值 |
| --- | --- |
| 判定 | **completed**（测量与反驳：缺陷 A 被证伪，缺陷 B 已修复，release 1000 tick 13–16 s → 2.35 s） |


> **绑定提交：`0ee27ae`**（"Land twelve jobs: trade, job objects, integrity, population gate, natural layer, performance, fate export, cards, MCP, capacity, model fetch, narrative read path"）。
> 本文件的数字是在该提交的工作树上跑出来的；四条收口门禁 —— `just verify`（exit 0）、`just test-replay`（exit 0）、`just test-fault-injection`（exit 0，`result=PASS windows=3/3`）、`just test-e2e-rebuild`（exit 0，`ready_in=0.68s`、`freshness=ok`）—— 均在该提交上通过；整仓 `cargo test --workspace --all-targets` 为 **141 个 target / 2310 passed / 0 failed / 8 ignored**（上一个提交 `e78b3e4` 是 1743 passed）。
> `SchemaVersion` 仍为 **5**，`kernel-vectors` 仍 3,418 B / 44 向量、`world-golden` 仍 234 向量 / 33 世界 —— 这十二个 job 没有改动 `WorldState` 的任何布局。
> 若要在别的提交上引用本文数字，先在那个提交上重跑同一组门禁。任何后续改动（尤其 `crates/world-sim/**`、`crates/world-gen/**`、`crates/world-store/**`、`assets/content/**`）都要求重跑并把新输出贴回来。

施工单元：`u-perf-default`。契约见同目录 `contract.md`。本文件只记录**实测**结果：所有数字、退出码与失败文本都来自真实跑过的命令。
命令一律在 `D:\WorldCreation` 下执行，私有构建目录 `CARGO_TARGET_DIR=D:\WorldCreation\.tmp\target-perf`（opt2）、`.tmp\target-perf0`（opt0）、
`.tmp\target-perf-rel`（release）；临时探针在 `.tmp\perf-0019\`，交付前删除。

三个 profile 的区分是本报告的关键，先说清楚：

| profile | 怎么得到 | 用途 |
| --- | --- | --- |
| **opt0** | 不设任何环境变量（根 `Cargo.toml` **没有** `[profile.dev]` 段） | 复现主理人报的「146 ms/tick」 |
| **opt2** | `$env:CARGO_PROFILE_DEV_OPT_LEVEL='2'` | 与 opt0 同代码不同 codegen 的对照 |
| **release** | `cargo build --release` | 与 JOB-0004 / JOB-0014 历史基线同 profile 的唯一可比口径 |

---

## 1. 门禁表

所有门禁在**最终树**（全部变异已回退、四个 canonical hash 已复核）上重跑一遍。

| # | 门禁 | 命令 | 退出码 | 实测结果 |
| --- | --- | --- | --- | --- |
| 1 | 测试 | `cargo test -p world-sim --all-targets` | 0 | **436 passed; 0 failed**（17 个 test target，逐项见 §1.1），与 JOB-0018 基线逐位相同 |
| 2 | clippy | `cargo clippy -p world-sim --all-targets --all-features -- -D warnings` | 0 | 无 error、无 warning |
| 3 | fmt | `cargo fmt -p world-sim -- --check` | 0 | 无 diff |
| 4 | 边界 | `cargo run -q -p boundary-check -- --rules docs/dependency-rules.json` | 0 | `boundary-check: OK modules=25 modules_present=25 packages=22 dependency_edges=47 npm_edges=0 files_scanned=392 violations=0` |
| 5 | 确定性红线 | 同上 | 0 | `note: deterministic-code scan matched 0 red-line token(s)`；`io-free scan world-sim: 63 .rs file(s) … 0 io hit(s)` |
| 6 | 行为逐位不变 | `census` 四臂 + 200 tick + `just test-population` | 0 | 见 §6（四个 `state_hash` 与两条已绑定基线全部相同） |

> 门禁 5 同时证明本单元没有引入 `std::time` / `rand` / 系统时钟：红-line token 命中 0，world-sim 的 io-free 扫描 0 命中。
> 临时探针里的 `std::time::Instant` 全部活在本单元私有的 `.tmp\perf-0019\` 独立 workspace 里，**从未进入 `crates/**`**，交付前整个目录删除。

### 1.1 `cargo test -p world-sim --all-targets` 逐 target（实测，最终树）

| target | passed | | target | passed |
| --- | --- | --- | --- | --- |
| `lib` | **283** | | `population` | 16 |
| `applier_validation` | 4 | | `proposals` | 10 |
| `chronicle` | 10 | | `registry_validation` | 10 |
| `cognition` | 27 | | `scheduling` | 3 |
| `determinism` | 3 | | `session_persistence` | 16 |
| `economy` | 13 | | `society` | 20 |
| `events` | 3 | | `systems_load_bearing` | 2 |
| `nature` | 9 | | `tick_outcome` | 4 |
| | | | `trade` | 3 |
| **合计** | | | | **436** |

---

## 2. 结论摘要（三个问题的直接回答）

1. **缺陷 A（「17→19 自然层导致 146 ms/tick，≈14×」）不成立，主理人的归因方向是错的。** 两个独立原因，任一都足以否定这个假设：
   - **(a) `census` 的 registry 里根本没有自然层**。`tools/dev/worldctl/src/census.rs:492` 的 `registry(trade, movement)` 手写 15 个系统再按 flag push，运行时探针实测 `len=17`、`nature_world(18) present: false`、`nature_life(19) present: false`（§4.1 原始输出）。**18/19 号系统在 `census` 里一次都没被调用**，它们不可能贡献任何耗时。
   - **(b) 146 ms/tick 是 opt-level 0 的 codegen，不是回归**。同一棵树、同一命令、`state_hash` 完全相同（`43b548…` = 50-tick off/off）：opt0 = 150.8 ms/tick，opt2 = 18.6 ms/tick，差 **8.1×**。主理人报的 7.3 / 7.9 / 34.3 / 37.5 s 与我用**不设任何环境变量**的 opt0 构建跑出的 7.54 / 7.72 / 29.82 / 37.04 s 几乎逐臂重合，而与 opt2 的 0.88 / 0.97 / 3.09 / 3.33 s 差一个量级。根 `Cargo.toml` 没有 `[profile.dev]` 段，所以「opt-level=2」并没有生效。
   - 但**确实存在真实的慢**，只是它的名字不叫自然层：慢在 `CognitionSystem` 与 `MovementSystem` 的 per-being O(n²) 扫描（§3、§4）。修掉之后 release 1000 tick 从 JOB-0014 的 13–16 s 降到 **2.35 s**。
2. **缺陷 B（movement）真实存在，且主理人猜的方向基本正确但量级猜错。** 热点不是「每 being 扫全部 location」（那是 O(beings×locations)，只有 14 个 location，太便宜），而是 `busiest_location` 的 **O(beings × locations × beings)/tick**：它对每个 location 都做一次「扫全部 beings 数人头」，而它又被**每个 Socialize 的 being** 各调一次。实测 opt2 下 `MovementSystem.run` = 41.0 ms/tick，占全开 tick 时间的 **70.5%**（2053 / 2878 ms）。
3. **另有一个不在本单元写作用域、但必须记录的建模缺陷**：`--movement on --forage on` 下 deaths 恒为 0 且人口向单一最肥 location 塌缩（§8）。

---

## 3. 修前 / 修后基线表

### 3.1 纯 tick 成本（**已扣除世界生成**，探针口径）

主理人要求「扣除世界生成固定开销」。做法：探针 `.tmp\perf-0019\harness` 逐行复刻 `world_sim::tick::advance_once`，
但 `generate` / `materialise` / `populate` 在计时循环**之外**（`main.rs:62–71`），循环内只累计 clone + 每系统 run + 每系统 apply + 元数据推进。
探针终态 `state_hash` 与 `census` 完全相同，证明复刻忠实（否则等于在测另一个程序）。

1000 beings、seed 1、trade on、50 ticks，**ms/tick（纯 tick，不含生成）**：

| 消融臂 | 修前 opt2 | 修后 opt2 | 修后 opt0 | 加速比(opt2) |
| --- | --- | --- | --- | --- |
| `--movement off --forage off` | **13.874** | **2.305** | 9.301 | **6.0×** |
| `--movement off --forage on` | —— | **2.698** | 10.520 | —— |
| `--movement on --forage off` | **46.548** | **3.249** | 14.954 | **14.3×** |
| `--movement on --forage on` | **58.247** | **2.755** | 13.330 | **21.1×** |

> 「修前 opt2」的 `off/on` 一格没有测（修前只跑了 off/off、on/off、on/on 三臂做归因），如实留空，不推断。
> 修后 opt2 的 `on/off`(3.249) 略高于 `on/on`(2.755) 是真实测量：forage 关闭时饥饿者更多、迁移距离更远，contact/needs 更贵；机器同时被其他单元占用，单次运行有 ±10% 抖动。

**第二种独立方法交叉验证（`census` 边际法，opt2）**：同一进程 250 tick 与 50 tick 相减除以 200，
`(t250−t50)/200` = **2.04 / 2.24 / 2.91 / 3.07 ms/tick**（顺序同上表）。与探针的 2.305 / 2.698 / 3.249 / 2.755 同量级；
边际值略低是因为前 50 tick 的种群更小、事件更少。两种方法互相印证，说明 §3.1 的数字不是计时假象。

### 3.2 端到端命令耗时（含世界生成，主理人的原始口径）

`cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 50 --trade on <flags>`，
子进程 CPU 时间（`$p.TotalProcessorTime`，机器被其他单元占用，wall 不可信）：

| 消融臂 | 修前 opt0 | 修后 opt0 | 修前 opt2 | 修后 opt2 | 修后 release |
| --- | --- | --- | --- | --- | --- |
| `off / off` | **7.54 s** | 0.55 s | **0.88 s** | 0.16 s | 0.14 s |
| `off / on` | **7.72 s** | 0.56 s | 0.97 s | 0.12 s | —— |
| `on / off` | **29.82 s** | 0.53 s | **3.09 s** | 0.12 s | —— |
| `on / on` | **37.04 s** | 0.52 s | **3.33 s** | 0.19 s | 0.12 s |

> 「修前 opt0」四个数字就是主理人 7.3 / 7.9 / 34.3 / 37.5 s 的复现（我这台机器上略慢，因为同时有其他单元在编译）。
> 生成 + 启动固定开销实测 ≈0.15 s（`--ticks 1` 时 wall 0.17 s、CPU 0.02 s），所以 50 tick 的 opt0/off-off 里约 0.15 s 与 tick 无关——
> 这正是主理人「把生成算进 tick」的来源。

### 3.3 长跑（1000 tick，这才与历史基线可比）

| 口径 | 消融臂 | 修前 | 修后 | 历史基线 |
| --- | --- | --- | --- | --- |
| **release** | `off / off` | —— | **2.35 s（2.4 ms/tick）** | JOB-0014：**13–16 s（13–16 ms/tick）** |
| **release** | `on / on` | 主理人：>12 min 未完成（659 CPU-s 未跑完） | **4.10 s（4.1 ms/tick）** | 无 |
| opt2 | `off / off` | —— | 2.08 s（2.1 ms/tick） | —— |
| opt2 | `on / on` | —— | 4.71 s（4.7 ms/tick） | —— |
| opt0 | `off / off` | 主理人：659 CPU-s 未完成（全开） | 15.83 s（15.8 ms/tick） | —— |

**release 口径是唯一与 JOB-0004/JOB-0014 可比的**：JOB-0014 的 `contract.md:167` 明确写 `cargo build --release -p worldctl --bin census`，
`verification.md:22` 写「release 约 13–16 s/臂」。所以修复后 release 1000 tick = 2.35 s 对历史 13–16 s 是 **5.5–6.8× 的真实提升**，
而 main 报的 146 ms/tick 与这组历史数字本来就不是同一 profile，不能直接相减。

### 3.4 主理人指定的 `--ticks 200` 全开臂

| 项 | 值 |
| --- | --- |
| 命令 | `census -- --seed 1 --beings 1000 --ticks 200 --trade on --movement on --forage on` |
| 修后耗时 | 0.53 s wall / **0.50 s CPU（2.7 ms/tick，含生成）** |
| 修后 `state_hash` | `b062ef1e02d6ea8ddeb0955de154b8d1c43a733ab010121d7720669368c0098f` |
| 修后 `alive / births / deaths` | **1225 / 225 / 0** |
| 修前同臂 | **无**：修前树无法重建（见 §9 偏差 D1），且该臂无任何已绑定基线，故本行不提供修前对照 |

---

## 4. 热点归因（函数、每 tick 次数、单次成本）

归因不是推断：上面那个探针按系统分别累计 `run` 与 `apply` 的纳秒数。**修前 opt2、50 ticks、1000 beings** 的原始表：

`--movement off --forage off`（总 0.694 s = 13.874 ms/tick，系统时间合计 669.1 ms）：

| id | system | calls | run_ms | apply_ms | 占比 |
| --- | --- | --- | --- | --- | --- |
| 15 | cognition | 50 | 240.3 | 287.8 | **528.1 = 79%** |
| 2 | needs | 50 | 5.3 | 130.4 | **135.7 = 20%** |
| 5 | contact | 50 | 1.4 | 0.6 | <1% |
| 9 | consumption | 50 | 1.2 | 0.3 | <1% |
| 其余 12 个系统 | | | 全部 <1 ms | | |

`--movement on --forage on`（总 2.912 s = 58.247 ms/tick，合计 2878.5 ms）：

| id | system | calls | run_ms | apply_ms | 占比 |
| --- | --- | --- | --- | --- | --- |
| 3 | movement | 50 | **2051.5** | 1.4 | **2053 = 71%（41.0 ms/次调用）** |
| 15 | cognition | 50 | 311.3 | 337.7 | 649 = 22% |
| 2 | needs | 50 | 7.7 | 154.2 | 162 = 5.6% |
| 其余 | | | <2 ms | | |

### 4.1 精确到循环与调用次数

**(1) `movement_system.rs:117 fn busiest_location` —— 缺陷 B 的真凶，O(beings² × locations)/tick**
它为了找「人最多的 location」，对**每个** location 都 `beings.values().filter(|b| b.alive && b.location == *id).count()`，
即 O(locations × beings) ≈ 14 × 1000 = 1.4e4 次比较；而它被**每个 Socialize 的 being** 各调用一次 ⇒ 每 tick 约 1000 × 1.4e4 = **1.4e7 次比较**。
单次调用实测 41.0 ms（opt2），50 tick 累计 2051.5 ms。

**(2) `movement_system.rs:100 fn most_stocked_location` 与 `:140 fn best_food_location`** —— 同为每 being 各调一次，各 O(locations)。
它们只占 `MovementSystem` 的一小部分（大头是 (1)），但同样是纯函数被重复求值。

**(3) `cognition.rs:656 fn alive_count_at(state, location)` —— 消融臂 79% 的来源，O(beings²)/tick**
一次调用扫全部 beings 数「这个 location 有几个活人」。它被 `decide_intent`（`:597`）与 `derive_goal`（`:727`）**每个 being 各调一次**
⇒ 每 tick 1000 × 1000 = **1e6 次 beings 遍历**。

**(4) `cognition.rs:642 fn neighbours_alive`** —— 同样是全 beings 扫描，经 `mood_for` 被 `applier.rs:584`（`SetMindGoal`）
与 `:597`（`PushMemory`）在**每次写 mind** 时调用，而每 tick 有约 2000–3000 次 mind 写入 ⇒ 再一个 O(beings²)/tick。

**(5) `applier.rs` `plan()` 的重复写检测 `written.contains(&key)`** —— `written` 是 `Vec`，线性查找 ⇒ O(k²)，
k = 每 tick 的 mutation 数（实测 2000–3000）⇒ 每 tick 约 4e6–9e6 次元组比较。

> 为什么 (3)(4) 会让**消融臂**（movement/forage 都关）也慢？因为它们属于 `CognitionSystem`，与 movement/forage 无关。
> 主理人观察到「连消融臂都 146 ms/tick」是对的，但把它归给自然层是错的——它一直都在，只是 opt0 的 codegen 把它放大到看起来像回归。

### 4.2 `census` 不含自然层的运行时证据（回答主理人 (a)/(b)）

探针 `ids.exe` 直接调用 `worldctl::census::registry(trade, movement)` 打印组成：

```
trade=true movement=true len=17 ids=[5, 3, 15, 2, 4, 7, 8, 9, 10, 11, 12, 13, 14, 17, 1, 6, 16]
nature_world(18) present: false   nature_life(19) present: false
trade=true movement=false len=16 ids=[5, 15, 2, 4, 7, 8, 9, 10, 11, 12, 13, 14, 17, 1, 6, 16]
nature_world(18) present: false   nature_life(19) present: false
trade=false movement=false len=15 ids=[5, 15, 2, 4, 7, 8, 9, 10, 11, 12, 13, 14, 1, 6, 16]
nature_world(18) present: false   nature_life(19) present: false
```

三种组合都不含 18/19。因此不是「自然层跑了但没写」、不是「day==0 被门控掉」、不是「被别的系统覆盖」——
是 `run` 从未被调用。`census.rs:307` 那句 "the shipped seventeen systems" 是陈旧注释，但 17 这个**数量**恰好吻合。

---

## 5. 修复清单（每处一句话理由）

语义不变量：所有修的都是「同一 tick 内、对同一份**不可变** `state` 的同一个纯函数的重复求值」。
`advance_once` 在 `system.run` 期间 `state` 只读（change set 要等 `run` 返回后由 `applier` 落到 `working` 上），所以把这类求值
提到循环外、或在 tick 内缓存，**对每个 being 得到的值与被修前逐一相同**——这是 hash 逐位不变的原因，不是巧合。

| # | 文件 | 改动 | 一句话理由 |
| --- | --- | --- | --- |
| 1 | `systems/movement_system.rs` | 把三个「目的地」提出 per-being 循环，用惰性单元缓存：`most_stocked: Option<Option<EntityId>>`、`busiest: Option<Option<EntityId>>`、`best_food: BTreeMap<EntityId, Option<EntityId>>`，分支内改为 `get_or_insert_with` / `entry(region).or_insert_with` | 目的地是本 tick 状态的纯函数，所有 being 同值；`best_food_location` 只读原 location 的 region（7 个 region 而非 1000 个 being），故按 region 建缓存。`MovementSystem.run` 41.0 → 0.098 ms/tick。 |
| 2 | `cognition.rs` | 新增 `pub struct Crowd { alive_at: BTreeMap<EntityId, usize> }`：`Crowd::of(state)` 单趟计数，`alive_count_at` / `neighbours_alive` 改为查表；新增 `decide_intent_with` / `derive_goal_with` / `mood_for_with` / `refresh_mood_with` 接 `&Crowd`；旧公开一次性函数保留原签名并内部 `Crowd::of` 委托 | 一次 O(beings log locations) 建索引替代每 being 一次的 O(beings) 扫描，结果逐值相同（`neighbours_alive` = 本地点活人数减自身，与全扫等价）。旧 API 不动，外部行为不变。 |
| 3 | `systems/cognition_system.rs` | `let crowd = Crowd::of(cx.state);` 提到循环外，两处调用改 `_with` 变体 | 系统内每个 being 的 intent/goal 计算共用同一份 crowd。`CognitionSystem.run` 240.3 → 14.8 ms。 |
| 4 | `applier.rs` | `apply()` 持 `let mut crowd: Option<Crowd> = None` 并传入 `land`；`SetBeingLocation` / `SetBeingAlive` / `AddBeing` 三个会改变「某地点活人数」的分支显式 `*crowd = None;`；两处 mood 刷新改 `crowd.get_or_insert_with(...)` + `refresh_mood_with` | 缓存必须与「已落地的 mutation」保持一致：能改变人数的写入一落地就作废缓存，其余写入可安全复用。这是把 O(beings²) 的 mood 计算降为 O(beings log locations)。 |
| 5 | `applier.rs` | `plan()` 的重复写检测从 `Vec` + `contains` 改成 `BTreeSet` + `insert` 的返回值 | 同一个 key、同一个检测顺序、同一个 `DuplicateWrite` 错误，只是 O(log k) 取代 O(k²)；k≈2000–3000/tick。 |

> 改动 4 的失效点是**防御性**的：本报告的变异 M3 证明，去掉 `SetBeingLocation` 的失效处理在 `census` 四个臂上**观察不到差异**（§7）。保留它的理由是
> 「缓存与状态一致」本身是正确性要求，而 `census` 只是众多调用方之一（`default_registry` 下 movement 与 cognition 的分阶段落地更容易撞上）。

---

## 6. 行为不变的证明（护栏）

### 6.1 四个 canonical hash（修前 = 修后，逐位）

| 消融臂（seed 1 / beings 1000 / trade on / 50 ticks） | 修前 `state_hash` | 修后 `state_hash` | |
| --- | --- | --- | --- |
| `--movement off --forage off` | `43b548765daf964a274a7c089aee876692a92998de129c2d24f1b8db0fc17005` | 同 | ✅ |
| `--movement off --forage on` | `8c13e1398e10aa99637a74829f24a6795a7be03429e22d56a6a518744804a912` | 同 | ✅ |
| `--movement on --forage off` | `da0374da6855ac450562a1bad4a5c3b6ab4a2a3521839c106cb8dd902618682f` | 同 | ✅ |
| `--movement on --forage on` | `0ad2d069994727a9735c66faf4b501615d251995650d1ab0d65bdb709ea77622` | 同 | ✅ |

`alive / births / deaths` 同样逐位相同：`935/16/81`、`1018/18/0`、`983/42/59`、`1052/52/0`。
这四组 hash 在 **opt0 与 opt2 之间也相同**，所以「同 workload 不同 codegen」这一条也顺带被证明。

### 6.2 已绑定的外部证据（不得被我改动，实测仍相同）

| 证据 | 期望 | 修后实测 | |
| --- | --- | --- | --- |
| `--ticks 200 --movement off --forage off` | `alive 815 / births 18 / deaths 203`、`1c5977808af60650f3660d4296f4d4eafbd6338eea6cc37d741117fe1bb1aacd` | `815 / 18 / 203`、`1c5977808af60650f3660d4296f4d4eafbd6338eea6cc37d741117fe1bb1aacd` | ✅ |
| `--ticks 1000 --movement off --forage off`（= `just test-population` 的 `trade_on` 臂） | `759 / 18 / 259`、`f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e` | `759 / 18 / 259`、`f1c4521a588ebdcba602b3e40ed42081c810ad85da4361f424ea44e80eb7e35e` | ✅ |

`tests/population/baseline.json` 未被修改（本单元无权写 `tests/**`）。

---

## 7. 变异表（每条都实跑，附原始失败文本）

方法：用 `edit` 工具改一处源码 → 重新编译 `census`（opt2）→ 跑四臂 hash + `cargo test -p world-sim --all-targets` → 记录 → 回退。
每条变异都单独回退并复核四个 canonical hash 恢复（§6.1）。

| # | 变异（「为了快而改语义」的具体形式） | census hash | 测试 | 判定 |
| --- | --- | --- | --- | --- |
| **M1** | `cognition.rs` `Crowd::neighbours_alive` 去掉自身排除：`here.saturating_sub(1)` → `here`（少一次减法、少一个分支） | `0ad2d069…` → **`2275fa596a4f269b52ce3a1bb7bc79abc834cf4f8ccefde4da98eef6ab2eda34`** | **红** | ✅ 被抓 |
| **M4** | `applier.rs` `plan()` 关掉重复写检测：`if !written.insert(key) { return Err(DuplicateWrite …) }` → `let _ = written.insert(key);`（省掉错误路径） | ——（不跑 census） | **红** | ✅ 被抓 |
| **M6** | `movement_system.rs` Socialize 分支用错目的地：`busiest_location(cx.state)` → `most_stocked_location(cx.state)`（少建一个索引） | `0ad2d069…` → **`f721a113741aa34411e39af4dc991465d2eae251c16870be8e3e04b162e00fa4`** | **红** | ✅ 被抓 |
| M2 | `movement_system.rs` 把 per-region 的 `best_food` 缓存塌成单一全局单元（所有 region 复用首次结果） | `0ad2d069…` 不变；`da0374…` 也不变 | 绿 | ❌ **未抓到**（fixture 不敏感，见 §7.1） |
| M3 | `applier.rs` 去掉 `SetBeingLocation` 的 `*crowd = None;`（缓存不失效） | 四臂全部不变 | 绿 | ❌ **未抓到** |
| M5 | `cognition.rs` `Crowd::of` 去掉 `if being.alive` 过滤（把死人也计入 crowd） | 四臂 + 200 tick 全部不变 | 绿 | ❌ **未抓到** |

### 7.1 原始失败文本

**M1**（`cargo test -p world-sim --all-targets`，退出码 101）：

```
failures:
thread 'the_mood_meters_follow_the_body_and_the_crowd' (33568) panicked at crates\world-sim\tests\cognition.rs:584:5:
assertion `left == right` failed: two neighbours at 2500 each fill half the safety meter
failures:
test result: FAILED. 26 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.70s
```

**M4**（`cargo test -p world-sim --test applier_validation -- --nocapture --test-threads=1`，退出码 1）：

```
thread 'applier_refuses_a_repeated_identical_write_and_leaves_state_identical' (31384) panicked at crates\world-sim\tests\applier_validation.rs:159:64:
rejected: ApplyReport { applied: 2, events_appended: 0 }
thread 'applier_rejects_two_conflicting_writes_to_the_same_field' (24952) panicked at crates\world-sim\tests\applier_validation.rs:199:64:
rejected: ApplyReport { applied: 2, events_appended: 0 }
test result: FAILED. 2 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**M6**（测试退出码 101 + census hash 变化）：

```
thread 'systems::movement_system::tests::a_socializing_being_walks_to_the_busiest_location' (2440) panicked at crates\world-sim\src\systems\movement_system.rs:379:9:
assertion `left == right` failed
test result: FAILED. 282 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.60s

M6 on/on hash=f721a113741aa34411e39af4dc991465d2eae251c16870be8e3e04b162e00fa4
    expected 0ad2d069994727a9735c66faf4b501615d251995650d1ab0d65bdb709ea77622
```

**M2 / M3 / M5 的原始「没红」输出**（同样实跑，作为负面结果记录）：

```
M2: forage=off hash=da0374da6855ac450562a1bad4a5c3b6ab4a2a3521839c106cb8dd902618682f  (期望同值)
    forage=on  hash=0ad2d069994727a9735c66faf4b501615d251995650d1ab0d65bdb709ea77622  (期望同值)
    M2_TEST_EXIT=0
M3: movement=off forage=off hash=43b548… / off,on 8c13e1… / on,off da0374… / on,on 0ad2d0…  四臂全不变
M5: 四臂 + 200 tick off/off 1c597780… 全不变；M5_TEST_EXIT=0
```

### 7.2 这三条为什么抓不到（诚实说明，不是「护栏很好」）

- **M2**：`census` 世界上 `BeingIntent::Move` 的触发被 `hunger >= 2000bps 且 当前 location.food_stock == 0` 门控。
  forage 开时几乎所有地点有存粮，该分支极少进；forage 关时活着且够饿的 being 又集中在同一 region。
  于是「按 region 缓存」与「全局单缓存」在这个 fixture 上给出同一结果。**这是 fixture 的盲区，不是变异无害**：
  在多 region 同时饥饿的世界里它会立刻改变目的地。本单元因此选择保留 per-region 缓存（正确），
  并把「一个跨 region 的饥饿 fixture」列为建议新增的测试（§9 建议 S1）。
- **M3**：`census` 下 `MovementSystem`（只发 `SetBeingLocation`）与 `CognitionSystem`（只发 mind 写入）在不同 `apply()` 调用里落地，
  同一次 `apply` 内既有位置迁移又有 mood 计算的组合没有出现，所以「不失效」观察不到差异。
  但 `default_registry()`（19 系统）的分阶段调度允许同批落地，届时过期缓存就会算错 mood。保留失效点是正确性要求。
- **M5**：死亡的 being 留在 `beings` 里且仍在原 location，故 `Crowd::of` 不筛 `alive` 会把尸体计入人数。50 tick 有 81 死、200 tick 有 203 死，
  摊到 14 个 location 是每处 +2…+15；`mood` 的安全感是按 band 取值的整数比较，这点增量没有跨过任何 band，所以 hash 不动。
  这是「护栏没抓到」，我如实记录；正确的修法仍然是筛 `alive`（本单元就是这么写的）。

> 结论：**三条红灯变异证明护栏有效，三条绿灯变异证明护栏有已知盲区**。我不把「变异全红」当作卖点——
> 一个只在 fixture 敏感处才红的护栏，其盲区必须写下来（见 §9 建议 S1、S2）。

---

## 8. 证据完整性限制（主理人点名要的，比速度更重要）

主理人问：**`census` 不含自然层，是否意味着 JOB-0008 / 0014 / 0017 的所有人口数字都是在「没有自然层」的世界里测的？**

**答：是，三份证据都成立在没有自然层的世界里，但原因分两种，必须分开说。**

| 证据 | 测量通道 | 自然层参与了吗 | 依据 |
| --- | --- | --- | --- |
| **JOB-0017** `tests/population/baseline.json` + `just test-population` | `tests/population/src/lib.rs:227` 直接调 **`worldctl::census::run`** | **没有** | census registry 不含 18/19（§4.2 运行时证据）；baseline 的 `world` 段为 `movement:false, forage:false`（market-only 消融） |
| **JOB-0014** 交易消融 `706/18/312`、`759/18/259` | 同 `census`（`contract.md:167` 的 `cargo build --release -p worldctl --bin census`） | **没有** | 同上 |
| **JOB-0008** `691/18/327` | 独立 harness `.tmp\s8\poprun`（不在仓库，`verification.md:115` 自认「无法由门禁复现」），path 依赖 world-sim/world-gen/perf-baseline | **没有**（但机制不同：**当时自然层还不存在**，见 JOB-0008 `contract.md:198` 记录 `default_registry().len()` 由 10 → **14**） | JOB-0018 才引入 18/19；JOB-0008 时期 registry 只有 14 个系统 |

因此：

1. **「自然层零变更」不是被证明的，而是因为自然层压根没跑。** 主理人在后续消息里也独立得出了同一结论，本报告给出运行时证据。
2. **这三份人口数字在任何意义上都不能用来评价自然层的影响。** 它们评价的是「不含自然层的 14/16/17 系统世界」。
3. **我没有把自然层加进 `census`**（契约 §4 禁止）：那会一次改掉三份已绑定证据的 hash，等于把证据作废。
   建议由主理人裁决是否另开一个**新增**臂（例如 `--nature on` 默认关）来单独测量自然层影响（§9 建议 S3）。

### 8.1 顺带记录的人口建模缺陷（不在本单元写作用域，主理人另派单元）

`census --seed 1 --beings 1000 --ticks N --trade on --movement on --forage on`（**canonical 构建，hash 见右列**）：

| ticks | alive | births | deaths | 最大 location 及其人数 | state_hash |
| --- | --- | --- | --- | --- | --- |
| 50 | 1052 | 52 | **0** | `tropical_rainforest site 1` = **1026 / 1052**（97.5%） | `0ad2d069…` |
| 200 | 1225 | 225 | **0** | `tropical_rainforest site 1` = **1221 / 1225**（99.7%） | `b062ef1e02d6ea8ddeb0955de154b8d1c43a733ab010121d7720669368c0098f` |
| 1000 | 2318 | 1318 | **0** | `tropical_rainforest site 1` = **2317 / 2318**（99.96%） | `cab8487b81e5d0e5c5e8d6bb6e04a9a3cfa146168fc059231bc8e6e8a649cf3d` |

对照同一世界关掉 movement 的 `off/off` 臂：50 tick `935/16/81`、200 tick `815/18/203`、1000 tick `759/18/259`——**有死亡、有人口下降**。

结论：`movement on + forage on` 下 **deaths 恒等于 0**，且 99.96% 的活人挤在单一最肥 location。
这与 JOB-0008 的 `691/18/327` 是**完全不同的世界行为**，不是同一机制的漂移。成因方向（供另派单元参考，本单元未修）：
地点食物再生没有承载上限，而迁移/觅食又把所有人送到 `food_capacity` 最大的那一个 location；
`tropical_rainforest site 1` 的 grain 在 50 tick 就被吃空（`"tropical_rainforest site 1":0`），但没人饿死。

> 与主理人转述的 JOB-0017「1000 tick = 2122 alive / 1122 births」有差异（我实测 2318 / 1318）。
> 差异原因是**臂不同**：`baseline.json` 的已绑定臂是 `movement:false, forage:false`（market-only），我这一行是 `movement on + forage on`，
> 后者没有任何已提交基线。我没有改任何与人口有关的代码（四臂 hash 逐位不变已证），所以这不是回归。

---

## 9. 偏差、未验证与交接（诚实清单）

| # | 项 | 事实 | 影响 |
| --- | --- | --- | --- |
| **D1** | **修前 opt0 的逐系统归因无法测得** | 修前树不可重建：`crates/world-sim/src/applier.rs` 同时含**另一单元**未提交的自然层 hunk（`git diff -U0` 显示 `@@ -433,0 +458,80 @@`、`@@ -613,0 +733,54 @@`：`SetBiomass`/`SetRegionCapacity`/`SetLocationCapacity`/`AddSpecies`）。用 `git checkout/stash` 回退会连带回退他们的未提交工作并让 `change.rs` 的变体失配（match 不再穷尽），树会编译不过。**我没有为了取证去破坏别人的工作树。** | 修前证据立在两处：① **opt2 的逐系统归因**（§4，hash 校验过复刻忠实）；② **opt0/opt2 的 8.1× codegen 比**（同 hash 不同 profile）。两者相乘可解释 146 ms/tick，但我没有「opt0 下每个系统各占多少」的直测数字。 |
| **D2** | 修前 `off/on` 纯 tick 成本缺一格 | 修前只跑了 off/off、on/off、on/on 三臂探针 | §3.1 该格留空，未用插值填 |
| **D3** | 修前 `--ticks 200` 全开无对照 | 同 D1 | §3.4 只给修后值并注明 |
| **D4** | 计时机器被其他单元占用 | 20 逻辑核，观测期整体 CPU 60–73%，多个 cargo 构建并行 | 报告一律用子进程 CPU 时间与探针内部计时，不用 wall；单次运行仍有 ±10% 抖动，四臂差异 <0.5 ms/tick 的不要当事 |
| **D5** | 三条变异未被抓（M2/M3/M5） | §7.2 逐条给出原因 | **不声称「护栏完整」**；见建议 S1/S2 |
| **D6** | 自然层在 `census` 外仍未做性能测量 | 本单元只测 `census` 的 17 系统；`default_registry()` 的 19 系统（含 18/19）未计时 | 若自然层本身有 O(n²)，本报告发现不了；建议 S3 |
| **D7** | 未做 1000+ beings 的规模曲线 | 只测 1000 beings | 现在的复杂度是 per-tick O(beings log locations)，但 `contact` 的 pair 上限、`events` 增长、`state.clone()` 仍是线性以上项，未量化 |

### 建议（交主理人裁决，本单元未实施）

- **S1**：新增一个「两个 region 同时饥饿」的 integration test/夹具，让 M2（per-region 缓存塌成全局）能被抓。
- **S2**：新增一个「同一 `apply()` 内先 `SetBeingLocation` 后写 mind」的 applier 单元测试，让 M3（缓存不失效）能被抓。
- **S3**：给 `census` 加一个**新增**开关（默认关，例如 `--nature on`）来单独测量自然层 18/19 的成本与人口影响。
  **不要**改动既有臂的 registry 组成，否则 JOB-0008/0014/0017 三份绑定证据会一次性作废。
- **S4**：`census.rs:307` 的注释 "the shipped seventeen systems" 与 `default_registry()` 的 19 已经不一致，建议主理人顺手更正（本单元禁改 `tools/**`）。

### 收尾

- 临时探针（`.tmp\perf-0019\harness`、`measure.ps1`、`ids.rs`）全部位于 `.tmp`，从未进入 `crates/**`；交付前删除，见 `SHA-256.txt`。
- 私有构建目录 `.tmp\target-perf`、`.tmp\target-perf0`、`.tmp\target-perf-rel`、`.tmp\target-probe`、`.tmp\target-probe0` 删除。
- 被改文件的 SHA-256 记录在同目录 `SHA-256.txt`。

## 10. 主理人复核（2026-11-17 03:24–03:35，独立复跑）

判定采信，但每一条关键数字都是我自己重跑的，不是转述。

| 复核项 | 我跑的命令 | 结果 |
| --- | --- | --- |
| world-sim 全绿 | `cargo test -p world-sim --all-targets` | **436 passed / 0 failed，17 target**（与交付自述一致，未增未减） |
| 200 tick 护栏 | `cargo run -q -p worldctl --bin census -- --seed 1 --beings 1000 --ticks 200 --trade on --movement off --forage off` | `alive 815 / births 18 / deaths 203`，`state_hash 1c5977808af60650f3660d4296f4d4eafbd6338eea6cc37d741117fe1bb1aacd` — 与我在 JOB-0018 之后、性能修复之前测到的值**逐位相同** |
| 全开 50 tick | `… --ticks 50 --trade on --movement on --forage on` | `alive 1052 / births 52 / deaths 0`，hash `0ad2d069994727a9…`（前 16 位对上交付表） |
| 全开 1000 tick（端到端墙钟） | `… --ticks 1000 --trade on --movement on --forage on` | **27.6 s**，`alive 2318 / births 1318 / deaths 0`，hash `cab8487b81e5d0e5…`。修复前同一命令我实测**烧掉 659 CPU 秒仍未结束**（>12 分钟），故实际提速 **>26×** |
| clippy / fmt | `cargo clippy -p world-sim --all-targets --all-features -- -D warnings`、`cargo fmt -p world-sim -- --check` | 两条均 exit 0 |
| 边界 | `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` | `boundary-check: OK modules=25 modules_present=25 packages=22 dependency_edges=47 npm_edges=0 files_scanned=392 violations=0`，`io-free scan world-sim: 63 .rs file(s), 0 io hit(s)` |
| **人口门禁仍然绿** | `just test-population` | **exit 0，4 passed，34.5 s**；关键行 `trade_on/provenance: measured hash is BIT-IDENTICAL to the recorded hash`。修复前同一门禁冷启动实测 162.2 s，热跑 49.9 s — 修后 **34.5 s**，说明提速是真实的、而且**已提交的人口基线逐位未变** |

### 10.1 我承认的那次误诊（写在这里防止后人重犯）

在派发本单元之前，我用 `cargo run -q -p worldctl --bin census …` 的**端到端墙钟时间除以 tick 数**，
得出「自然层让每 tick 从 10.5 ms 涨到 146 ms（14× 回归）」并据此判定「重大性能缺陷」。这条结论**是错的**，
两条独立原因：

1. **我把世界生成算进了每 tick**。`materialise` + 世界生成是固定开销（本机约 0.15 s），除以 50 tick 就是
   3 ms/tick 的假成本；tick 数越小误差越大。
2. **profile 不同不能相减**。根 `Cargo.toml` **没有** `[profile.dev]` 段，`cargo run` 就是 `opt-level 0`；
   而 JOB-0004/JOB-0014 的历史基线是 **release**，`tests/population/Cargo.toml`（独立 workspace）又设了
   `opt-level = 2`。同一棵树 opt0 与 opt2 实测差 **8.1×**，且 `state_hash` 相同——纯 codegen，不是回归。

**沉淀成纪律**：①测每 tick 成本要用两点相减或进程内探针，不许用总墙钟 ÷ tick；②跨批次比时间必须先对齐
profile 与入口，否则数字没有意义；③「某模块没跑」这类结论必须用运行时打印验证，不能只读源码（census 的
registry 是手写的 15 系统列表，从不含 id 18/19——这一点在本单元之前没人证实过）。

### 10.2 我对交付内容的裁量

- 它报告的三条**惰性变异（M2/M3/M5）**是我采信它这次交付的关键理由之一：它没有把「没抓到」说成「护栏很
  好」，而是明确写成**当前测试的真实盲区**。我接受这个状态，但把补测挂进待办（见下）。
- 它的 §8「证据完整性限制」承认「修前 opt0 的逐系统归因拿不到，因为 `applier.rs` 里有另一单元未提交的
  自然层 hunk」——这是如实交代并发受限，不是掩盖。
- 它未修 `needs` apply（修后仍占 off/off 约 25%）。我**同意停在这里**：再优化要改数据结构，收益递减且会
  动到确定性最容易出错的地方。

### 10.3 由此挂出的待办（未做，明码标价）

1. 补两条 fixture 让 M2（per-region 缓存塌成全局）与 M3（`crowd` 缓存不失效）变红——现在它们是盲区。
2. `census` 加一个**默认关闭**的 `--nature on` 臂，单独量自然层 18/19（今天全仓没有一条自然层的性能证据）。
3. 稳态人口下的 C1 重测（现在的人口门禁基线是 `movement:false/forage:false` 的 706/759 臂）。
4. 全开臂「2318 人挤在一个点、零死亡」是**产品缺陷不是性能问题**，已另派单元（JOB-0023）。

