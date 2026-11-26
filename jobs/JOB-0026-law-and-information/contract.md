# JOB-0026 — 法律与信息层（CAP-052 / CAP-054）契约

状态：施工契约（先于实现写下；证据由同目录 `verification.md` 给出）。
施工单元：`u-social-a`。基线 HEAD `262ac22`，`SchemaVersion` 冻结在 **5**。

## 1. 目标

把 `docs/06-feature-matrix.md` §7 里两条社会层能力落成 `world-sim` 中的**真实机制**：

| CAP | 名称 | 旧工程来源 | 最小验收（`docs/06` 原文） | 本单元机制 |
| --- | --- | --- | --- | --- |
| CAP-052 | 法律、犯罪、监禁、执法 | `LawEngine.ts`、`lawEnforcement.ts`、`lawVerdictService.ts` | 本地裁决可用，AI 复核不重复处罚 | `law`（成因表 / 裁决 / 监禁 / 配给）+ `law_system`（id 20） |
| CAP-054 | 信息传播、谣言、影响力 | `society/{Information,BeingInfluence}Engine.ts` | 传播路径有界、重复不刷屏 | `information`（消息 / 跳数 / 影响力衰减 / 去重）+ `information_system`（id 21） |

两条能力都必须由**既有状态派生**，不允许为了它们新开字段。

## 2. 扫描（先读后写，记录读到了什么）

1. `docs/05-domain-runtime-contracts.md` —— 出货系统表（当时 19 个 + 1 个非注册通道）、stage/cadence 约定、`ALL_META` 与冲突集口径。**该文件真实文件名是 `05-domain-runtime-contracts.md`，不是任务书里写的 `05-simulation-architecture.md`。**
2. `docs/06-feature-matrix.md:162`、`:164` —— CAP-052 / CAP-054 两行的「最小验收」列，即本单元必须满足的验收。
3. 既有实现样板：`crates/world-sim/src/systems/trade_system.rs`（JOB-0014，事件载荷 + 整数金钱 + 测试骨架）、`needs_system.rs`（`being.died` 的生产者、`hunger` 边界）、`production_system.rs`（`workers_per_location`）、`population_system.rs`（`capacity_for`）、`faction_system.rs`、`contact_system.rs`（`being.contact` 36 字节载荷）。
4. 内核接缝：`crates/world-sim/src/change.rs`（`Mutation` 序数纪律）、`applier.rs`（每个变体的 `apply`/`validate`、`ApplyError`、`DuplicateWrite` 检测）、`state.rs`（`WorldState` 布局、手写 `Default`）、`tick.rs`（`advance_once` 在副本上推进、每 tick 内前序系统的写入对后序系统可见）、`registry.rs`（`parallel_conflicts()` 与 `lens_conflicts()`）。
5. 测试样板：`crates/world-sim/tests/trade.rs`（双臂对照）、`cognition.rs`、`nature.rs`、`registry_validation.rs`（系统数与冲突集断言在 `:209` 与 `:292` 一带）。

## 3. Owned paths（本单元可写）

- `crates/world-sim/src/law.rs`、`crates/world-sim/src/information.rs`（新增）
- `crates/world-sim/src/systems/law_system.rs`、`crates/world-sim/src/systems/information_system.rs`（新增）
- `crates/world-sim/src/lib.rs`（导出两个新模块）、`crates/world-sim/src/systems/mod.rs`（`ALL_META` 19→21、`default_registry()`）
- `crates/world-sim/src/systems/production_system.rs`、`crates/world-sim/src/systems/movement_system.rs`（监禁者退出生产与迁徙）
- `crates/world-sim/tests/law.rs`、`crates/world-sim/tests/information.rs`（新增）
- `crates/world-sim/tests/registry_validation.rs`（同步系统数 19→21 与冲突集）
- `jobs/JOB-0026-law-and-information/**`

## 4. Forbidden paths（本单元不写）

`docs/**`、`crates/app-api/**`、`apps/**`、`crates/world-store/**`、`tools/**`、`tests/population/**`、
`justfile`、`README.md`。`crates/world-domain/**` 名义可写，本单元**没有改**：新数值全部落在既有
`Money` / `Grams` / `BasisPoints` / `Tick` / `SystemId` 上。
需要别人同步的文档改动写作「主理人需同步」清单交回（见 `verification.md` §10），**不自己改 `docs/**`**。

## 5. 关键裁定：不加 `WorldState` 字段，不升 `SchemaVersion`

这是本单元第一个也是最重要的决定，理由必须留档：

- `WorldState` 的 postcard 布局是**冻结的追加式布局**。新增任何字段都会改变序列化字节，代价是
  **44 条 kernel-vectors + 234 条 world-golden + 两条人口基线**全部重生成，任务书明确要求这属于
  「先停下来说明、由主理人裁决」的范围。
- 既有容器里没有合适位置：`Polity` 只有 `treasury`；`Society` 的四个 map 都是按 `EntityId` 键的
  实体表，塞裁决记录会破坏「记录不删除、id 由最高键派生」的既有语义；`Narrative` 的
  `minds`/`anchors` 各有领域含义。
- 因此采用任务书自己给出的原则：**派生量不入状态**。两条能力的持久事实写成**事实日志里的事件**，
  所有派生量（谁在服刑、某条消息走到第几跳、`(being, tick, crime_id)` 与 `(message_id, being)`
  的去重）由扫描 `state.narrative.events` 现算。

结论：**`SchemaVersion` 保持 5；`change.rs` 与 `applier.rs` 一行未改；不新增 `Mutation` 变体。**

## 6. 事实日志契约（新增事件种类与载荷布局）

所有载荷都是定宽小端整数，无浮点、无变长字段、无字符串。

### 6.1 CAP-052（`crates/world-sim/src/law.rs`）

| 事件种类 | 长度 | 布局 |
| --- | --- | --- |
| `law.verdict` | 34 B | `crime_id u64 \| crime u8 \| verdict u8 \| fine i64 \| sentence u64 \| crime_tick u64` |
| `law.review` | 9 B | `crime u8 \| crime_tick u64`（subject = 被复核的 being） |
| `law.ration` | 16 B | `grams i64 \| sentence_until u64` |

- 成因表 `detect_crimes`：三类，全部由既有状态派生。
  - `Crime::Theft`：`being.hunger >= THEFT_HUNGER_BP (6000)` **且** 该 being 所在 location 的市场
    `GRAIN.stock >= THEFT_MIN_GRAIN (50)`（粮食缺口）。
  - `Crime::Assault`：`being.hunger >= ASSAULT_HUNGER_BP (8000)` **且** 取不到粮（市场无粮）**且**
    同地存在一个受害邻居（`other.hunger < ASSAULT_HUNGER_BP`）。
  - `Crime::TaxEvasion`：`Polity.treasury < TAX_TREASURY_FLOOR (100)` 且该市场被征税（财政缺口）。
- 裁决 `adjudicate`（本地确定性规则，纯函数）：`Theft` 在 `hunger >= DESPERATION_HUNGER_BP (9000)`
  判 `Innocent`（生存所需），否则 `Fine(10)`；`Assault` 判 `Prison(48 tick)`；`TaxEvasion` 判 `Fine(25)`。
- 案件身份 `crime_id_for(being, crime, at)` 是 `const fn`，把 `being.raw()` 两半 + crime code + tick
  混合成 `u64`，**同一 (being, crime, tick) 恒得同一 id**——这是幂等的地基。
- 监禁 `prison_terms(state, now)`：从 `law.verdict` 事实派生 `until = crime_tick + sentence_ticks`，
  `until > now` 为在押；重叠刑期取最长 `until`。
- 配给：在押者**每 tick** 被 `hold_prisoners` 把 `hunger` 钳到 `PRISON_RATION_HUNGER_BP (4000)`；
  每个游戏日（`now % clock.day_length_ticks == 0`）`feed_prisoners` 从该 location 的市场
  `GRAIN` 库存扣 `PRISON_RATION_GRAMS (12)/人`（按 location 聚合成**一次** `SetGoodStock`，
  避免 `DuplicateWrite`），并写一条 `law.ration`。

### 6.2 CAP-054（`crates/world-sim/src/information.rs`）

| 事件种类 | 长度 | 布局 |
| --- | --- | --- |
| `info.message` | 35 + 16×见证人数（≤8） | `message_id u64 \| origin u128 \| origin_tick u64 \| kind u8 \| witnesses u16 \| witness u128 × n` |
| `info.spread` | 15 + 16×收件人数（≤4） | `message_id u64 \| hops u8 \| influence i32 \| count u16 \| recipient u128 × n` |

- 消息来源 `seed_message`：本 tick 的 `being.died`（死亡消息）、本 tick 的 `law.verdict`
  （判决消息），或「某市场粮 < `RUMOUR_SHORTAGE_GRAIN (100)` 且该地 ≥ `RUMOUR_MIN_WITNESSES (2)` 人」
  的稀缺谣言。每 tick 至多 `MAX_NEW_MESSAGES_PER_TICK (1)` 条新消息，同时活跃 ≤ `MAX_ACTIVE_MESSAGES (8)`。
- 传播边界（「传播路径有界」的全部实现）：
  - `MAX_HOPS = 4`：`MessageState::next_hop()` 只允许 `max_hop + 1 <= 4`；
  - `MAX_HOPS_PER_TICK = 1`：每条消息每 tick 至多一条 `info.spread`，跳数只能 +1；
  - `MAX_RECIPIENTS_PER_TICK = 4`：单条 `info.spread` 的收件人上限；
  - `MESSAGE_WINDOW_TICKS = MAX_HOPS + 1 = 5`：`ledger()` 只回看 5 tick 的事件，且消息
    `origin_tick + MAX_HOPS < now` 即出列（第二道封顶，与 `next_hop` 冗余，见 `verification.md` §5.4）；
  - 传播只沿 **本 tick 真实存在的 `being.contact` 边**扩散（`contact_graph(cx.events)`），
    不凭空连通。
- 去重（「重复不刷屏」的全部实现）：`(message_id, being)` 在 `Ledger.believers` 里只记一次，
  `recipients_for` 跳过 `message.believers` 里的邻居；同 tick 同消息只允许一条事件。
- 影响力衰减 `influence_at(hops)`：`INFLUENCE_BASE_BP (10000)` 每跳乘 `INFLUENCE_DECAY_BP (5000)/10000`，
  即 `10000 / 5000 / 2500 / 1250 / 625`（整数运算，无浮点）。

## 7. 注册与冲突集

| id | 系统 | stage | cadence | reads | writes |
| --- | --- | --- | --- | --- | --- |
| 20 | `LawSystem` | `ResolveDomains` | 1 | Society, Economy, Polity, Narrative | Society, Polity, Narrative |
| 21 | `InformationSystem` | `ResolveDomains` | 1 | Narrative, Society, Economy | Narrative |

`ALL_META` 由 19 条变 21 条，`default_registry()` 注册 21 个系统。因监禁状态来自
`law.verdict` 事实日志，`production_system` 与 `movement_system` 的 `reads` 各新增
`StateLens::Narrative`（**这是真实契约，不是为了让断言通过**），因此**冲突集由 67 条变 110 条**：
用临时测试从 `registry.parallel_conflicts()` 打印生成，绝不手工删减、也不放宽断言。

## 8. 不变量（每条都可单独证伪）

1. **裁决可复现**：同一 `WorldState` 上同一 `CrimeCause` 两次 `adjudicate` 得到逐字段相同的
   `Verdict`；同 seed 两跑 `state_hash` 逐位相等。
2. **同一犯罪只罚一次**：`review(state, &LawReview)` 对已裁决案件返回
   `ReviewOutcome::AlreadyAdjudicated(standing)`，`law_system` 必须丢弃该请求——不二次罚款、
   不二次判刑、不二次发事件。跨 tick 重复复核也不得改变 `Polity.treasury` 与事件计数。
3. **监禁摘出生产与迁徙**：`workers_per_location` 与 `movement_system` 都跳过在押者；
   同一 fixture 下在押期产量为 0，出狱后恢复为正。
4. **配给下限**：在押者 `hunger` 不超过 `PRISON_RATION_HUNGER_BP`，因此不会在狱中饿死。
5. **传播有界**：任何消息的 `hops` 不超过 `MAX_HOPS`；每 tick 每消息至多一条 `info.spread`；
   单条播散收件人 ≤ `MAX_RECIPIENTS_PER_TICK`；消息总触达 ≤ `MAX_WITNESSES + MAX_RECIPIENTS_PER_TICK × MAX_HOPS`。
6. **重复不刷屏**：`(message_id, being)` 在整份日志里至多一次收件记录。
7. **影响力随距离衰减**：`influence(hops+1) * 2 == influence(hops)`，且日志里的 `influence`
   恒等于 `influence_at(hops)`。

## 9. 验收标准

- `cargo test -p world-sim --all-targets` 全绿且**不下降**（基线 445 passed / 0 failed / 17 target）。
- `cargo test -p world-domain --all-targets` 全绿（基线 78 + 5）。
- `cargo clippy -p world-sim -p world-domain --all-targets --all-features -- -D warnings` exit 0。
- `cargo fmt -p world-sim -p world-domain -- --check` exit 0。
- `cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json` → `violations=0`。
- `cargo run -q -p kernel-vectors -- --check`、`cargo run -q -p world-golden -- --check` **不得变**。
- 至少 4 条变异真红，附原始失败文本；存活变异如实写「未致死，原因是 X」。
- `just test-population` exit 0 且两条臂 `BIT-IDENTICAL`。

## 10. 已知非目标（本切片明确不做）

1. **没有「法律」实体**：无法庭、无警察、无法条表、无审判流程状态机；裁决是 `detect_crimes` 的纯函数。
2. **没有 world-ai 的复核实现**：只提供结构化入口 `LawReview`（纯输入）+ `ReviewOutcome`（幂等返回），
   真实 AI 复核属 `world-ai`/后续批次；本单元用测试里的 `ReviewClerk` 系统代替复核方。
3. **配给不扣个人库存**：`Being` 没有个人物品栏，配给只从市场库存扣粮并把 `hunger` 钳住，
   不追踪「谁吃了哪一份」。
4. **信息只有三种来源**，且只沿 `being.contact` 边扩散；无长期记忆、无失真/夸大变体、无舆论值、
   无「影响力」对 `BeingIntent` 的反向作用（影响力只是事件里的数值）。
5. **谣言只在单一市场稀缺下生成**，无跨市场谣言、无谣言被辟谣。
6. **系统间无并行**：两个新系统 `parallel_safe: false`，与既有 19 个一致。
