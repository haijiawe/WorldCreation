# JOB-0009 Being 与叙事（第一批切片：自主行动、心智、事件提案、命运锚）

- 状态：**completed（第一批切片）** 2026-11-16；**第二批切片（模型散文接入旁路存储）2026-11-17 已实施，verification.md §11**。四张 CAP（056/075/076/077）**仍均判「部分」**；§11 只推进了 CAP-076 的「散文叙事未实现」这一条缺口（改为旁路 `(world_id,tick,sequence)`，不进 `WorldState`），律法提案、`NarrativeLayer` 图层、旁路保留策略、UI 读取仍缺；群聊、Copilot、命运弧推进属后续切片
- owner：主理人（契约、`SchemaVersion` 4→5、集成、验收）+ s9-being（第一批切片实施）
- 回滚点：JOB-0008 收口后的提交 `05a1593`
- 先决条件：JOB-0008 已收口（`Society.factions`、`Civilization.stage` 在树上）

## 1. 目标

一条判据：**模型离线时，世界照常推进**。

JOB-0005 把 AI 提案接进了世界，但如果没有模型，每个 being 的意图表就是空的——`needs_system`/`movement_system` 读不到任何意图，世界表面在跑、里面是静止的。本批次给每个 being 一个**确定性的本地决策器**，让它不依赖任何模型也能行动；模型的作用从「让它会动」降格为「让它动得更有想法」。这也正是 `docs/01` A1「模型离线/超时/坏 JSON/队列满不阻塞 tick」的字面含义。

覆盖 CAP：

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-056 | Being 自主行动、需求、晋升活跃集 | `decide_intent(state, being, tick)` 纯函数 + `cognition_system`：每 tick 给每个无意图的 being 一个确定性意图 |
| CAP-077 | Being 脑、记忆、知识、情绪、目标 | `Narrative.minds`：每 being 有界记忆（≤32 条）、三项情绪（安全/饱食/归属）、一个目标 |
| CAP-076 | 事件提案、世界叙事 | `chronicle_system`：每 tick 至多一条编年摘要事件（结构化，不出散文） |
| CAP-075 | 命运弧、天道、抉择 | 消费 `Narrative.anchors`：锚点存在的 tick，`decide_intent` 按锚点种类改判 |

本切片**不做**：CAP-052 法律裁决、CAP-058 Agent 社会引擎、CAP-070–072 修真/武术/天谴、CAP-078 编年日志/聊天/Copilot/群聊、CAP-079 角色卡导入导出（属 0013）、任何自然语言生成（**本批次不调用模型**）。

## 2. 非目标

- 不改 `Being` 结构体（老纪律）。所有新增状态进 `Narrative` 段或 `Society` 段的新字段。
- 不调用 `model-client`、不依赖 `world-ai`、不做流式、不做提示词。本批次**完全离线**。
- 不改 `Society.intents` 的类型（仍是 `BTreeMap<EntityId, BeingIntent>`）。
- 不动 `crates/world-domain/**`、`crates/world-gen/**`、`crates/world-store/**`、`crates/app-api/**`、`crates/world-ai/**`、`crates/model-client/**`、`crates/fate-engine/**`、`crates/agent-runtime/**`。
- 不动 `tests/world-golden/golden/**`（若红，停下问我）。
- 不碰 `SchemaVersion`（主理人地界）。

## 3. 所有权

可写：

- `crates/world-sim/src/state.rs`
- `crates/world-sim/src/change.rs`
- `crates/world-sim/src/applier.rs`
- `crates/world-sim/src/cognition.rs`（新建：`Mind`、`Memory`、`Mood`、`Goal`、`decide_intent`）
- `crates/world-sim/src/systems/cognition_system.rs`（新建）
- `crates/world-sim/src/systems/chronicle_system.rs`（新建）
- `crates/world-sim/src/systems/mod.rs`（注册 2 个系统）
- `crates/world-sim/src/lib.rs`
- `crates/world-sim/tests/**`（新增 `cognition.rs`、`chronicle.rs`）

只由主理人改：`crates/world-domain/**`、`crates/world-sim/Cargo.toml`、根配置、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`。

## 4. 冻结契约

### 4.1 `Narrative` 段新增字段（追加在既有字段之后）

```rust
pub struct Narrative {
    pub events: Vec<EventEnvelope>,
    pub next_sequence: EventSequence,
    pub minds: BTreeMap<EntityId, Mind>,      // JOB-0009
    pub anchors: BTreeMap<Tick, Vec<FateAnchor>>, // JOB-0009
}

pub struct Mind {
    pub memories: std::collections::VecDeque<Memory>,  // 容量上限 MEMORY_CAP = 32
    pub mood: Mood,
    pub goal: Goal,
}

pub struct Memory {
    pub tick: Tick,
    pub kind: MemoryKind,
    pub salience: BasisPoints,   // 0..=10000
}

pub enum MemoryKind { Ate, Starved, Rested, Moved, Met, WasTold, FateAnchor }  // 7 个，封闭

pub struct Mood {   // 三项都是 0..=10000 的 BasisPoints
    pub safety: BasisPoints,
    pub satiety: BasisPoints,
    pub belonging: BasisPoints,
}

pub enum Goal { Survive, Belong, Prosper, SeekMeaning }  // 4 个，封闭

pub struct FateAnchor {
    pub subject: EntityId,
    pub kind: AnchorKind,
    pub label: &'static str,   // 结构化短标签，不是散文
}

pub enum AnchorKind { TurningPoint, Doom, Rise }  // 3 个，封闭
```

`Default`：`minds`/`anchors` 空，`Mind::default()` = 空记忆 + 三项 `BasisPoints::ZERO` + `Goal::Survive`。

**记忆有界**：`VecDeque` 的容量由 `MEMORY_CAP` 常量维持，写入时若已满必须弹出最旧的一条。必须有测试证明「跑 10,000 tick 后每个 mind 的记忆数 ≤ 32」。

### 4.2 `decide_intent`（纯函数，无 IO、无 RNG、无时钟）

```rust
/// 给定世界状态、being、当前 tick，给出这一 tick 的意图。
/// 纯函数：不修改 state，不读 RNG，不读时钟。同输入必须同输出。
pub fn decide_intent(state: &WorldState, being: EntityId, tick: Tick) -> BeingIntent;
```

判定顺序（**顺序即优先级，不许重排**）：

1. being 不存在或 `!alive` → `Idle`
2. 当前 tick 有命运锚命中该 being → 按 `AnchorKind`：`Doom` → `Rest`（收束）、`Rise` → `Move`（出发）、`TurningPoint` → `Socialize`
3. `hunger >= 8000` 且所在地点有食物 → `Forage`
4. `hunger >= 8000` 且所在地点无食物 → `Move`
5. `energy <= 2000` → `Rest`
6. `goal == Belong` 且同地点 alive being ≥ 2 → `Socialize`
7. 否则 `Idle`

「有食物」的判据必须是可读的一行：优先 `Economy.markets[location].goods[GRAIN].stock > 0`，回退到 `Location.food_stock > 0`（两者都为空才算没食物）。**判据写进模块文档，并有一条测试分别覆盖两条来源。**

### 4.3 两个新系统

| id | 文件 | stage | cadence | reads | writes |
| --- | --- | --- | --- | --- | --- |
| 15 | `cognition_system.rs` | `DecideLocal` | 1 | `Physical`、`Society`、`Economy`、`Narrative` | `Society`、`Narrative` |
| 16 | `chronicle_system.rs` | `CommitFacts` | 1 | `Society`、`Narrative` | `Narrative` |

- 两个都 `parallel_safe: false`。
- `tests/registry_validation.rs` 的 `default_registry().len()` 从 14 改 **16**，冲突清单重算（`cognition_system` 在 `DecideLocal` 与 `movement_system` 同 stage 且都写 `Society`，会成为新的 `WriteWrite` 冲突记录；这是**预期的**，串行执行，不要试图消除它）。

### 4.4 意图的优先级：模型提案 > 本地决策（**关键**）

现状：`Mutation::SetBeingIntent` 只允许 `SYSTEM_PROPOSAL_INTAKE`（id 1000）发出，所以 `cognition_system` 现在**写不了意图**。本批次要把这条规则改成**两个作者**，并解决"谁覆盖谁"：

- 新增 `crates/world-sim/src/state.rs` 的字段：

```rust
pub struct Society {
    pub beings: BTreeMap<EntityId, Being>,
    pub intents: BTreeMap<EntityId, BeingIntent>,
    pub intents_decided_at: BTreeMap<EntityId, Tick>,   // JOB-0009：这条意图是哪个 tick 决定的
    pub factions: BTreeMap<EntityId, Faction>,
}
```

- `applier` 的通道检查放宽为：`SetBeingIntent` 的 `ctx.system_id` 必须是 `SYSTEM_PROPOSAL_INTAKE`（1000）**或** `SYSTEM_COGNITION`（15），并新增 `SYSTEM_COGNITION: SystemId = SystemId::new(15)` 常量。
- `cognition_system` 的规则：**只为「本 tick 还没有意图」的 being 决策**，即 `intents_decided_at.get(&id) == Some(tick)` 时跳过。这样：
  - 模型在 `ValidateInputs` 落地（intake）→ 同 tick 的 cognition 跳过 → **模型的意图赢**；
  - 模型离线 → 没有 intake 写入 → cognition 覆盖本 tick → **世界照常动**。
- `SetBeingIntent` 落地时必须同时写 `intents_decided_at[id] = ctx.tick`（两个 map 永远同进同出，要有测试）。

**这一条是本批次最容易写错的地方**：若 cognition 无条件写，模型提案会在同一 tick 被覆盖，AI 等于白接；若 cognition 只在"完全没有意图"时写，则过期意图会永远留着。测试必须同时覆盖这两种失败模式。

### 4.5 `chronicle_system`

- 每 tick **至多一条** `narrative.tick_digest` 事件（沿用 JOB-0004 的既有事件种类；若已存在同类事件，复用它而不是造第二个）。
- 内容必须是结构化字段（本次 tick 的 alive 数、出生数、死亡数、被接受提案数），**不出散文**。
- 不开 RNG（与 JOB-0004 冻结的 `narrative_system` 同类纪律）。

### 4.6 新增 `Mutation`（追加在既有变体之后）

```rust
SetMindGoal { id: EntityId, goal: Goal },
PushMemory { id: EntityId, memory: Memory },
```

- `SetMindGoal`：`id` 必须是存在的 alive being；写 `Narrative.minds[id].goal`（不存在则先建默认 `Mind`）。
- `PushMemory`：同上；`salience <= 10_000`；写入后若超 `MEMORY_CAP` 必须弹出最旧。
- 两条都要有独立测试（含"给不存在的 being 写"必须 `ApplyError`）。

### 4.7 情绪更新（在 `cognition_system` 里，不新增 Mutation）

`mood.satiety` 从 `hunger` 反推（`10_000 - hunger` 的饱和减法）、`mood.safety` 由同地点 alive 邻居数决定、`mood.belonging` 由 `goal == Belong` 且有邻居决定。三个都是整数，写清公式与常量。

## 5. 验收命令（全部 exit 0，逐条贴原始输出摘要）

```powershell
cargo test -p world-sim --all-targets
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo doc -p world-sim --no-deps
cargo check --workspace --all-targets
cargo run -p boundary-check -- --rules docs/dependency-rules.json
```

额外三条**产品级证据**（缺一不可）：

1. **离线可动**：构造一个从不让 intake 写入的世界，跑 200 tick，断言 `Society.intents` 里**非 Idle 的意图数 > 0**，且意图分布随 tick 变化（不是恒为同一个值）。
2. **每拍确定**：同一 seed 跑两次，`state_hash` 序列逐 tick 相等；两次运行的意图序列文本相等。
3. **记忆有界**：跑 10,000 tick 后每个 mind 的 `memories.len() <= 32`，且 `minds` 不随 tick 无界增长（死亡 being 的 mind 是否保留必须**明确决定并在文档里写明**；若要回收，就是一个 Mutation 或系统内清理，不要默默留）。

## 6. 必须存在的变异（私有副本，逐条贴原始失败文本 + 还原 SHA-256 相等）

1. `decide_intent` 恒返回 `Idle` → 「离线可动」测试必须红。
2. `cognition_system` 无条件写意图（不查 `intents_decided_at`）→ 「模型提案不被同 tick 覆盖」测试必须红。
3. `cognition_system` 只在意图表为空时写（不清过期）→ 「过期意图被替换」测试必须红。
4. `PushMemory` 不弹出旧条目 → 记忆有界测试必须红。

## 7. 私有目录纪律

- 私有 target：`D:\WorldCreation\.tmp\target-b9`；变异副本：`D:\WorldCreation\.tmp\b9-mut`。
- 还原后 `cargo clean -p world-sim`（`Copy-Item` 保留旧 mtime → 假绿）。
- 用完删私有 target（曾因多个私有 target 撑爆磁盘导致 `ENOSPC`）。

## 8. Schema 版本（主理人地界）

`Society.intents_decided_at`、`Society.factions`（0008）、`Narrative.minds/anchors` 改变 postcard 布局 → 本批次交付后由主理人把 `SchemaVersion::CURRENT` 升到 **5**。你只需在报告里明确写「布局已变，需要 v5」。

## 9. 交付报告格式

按协议第 4 步的表 + 每条验收命令的原始输出摘要（测试数逐个 target）+ 三条产品级证据的原始断言输出 + 四条变异的失败文本与还原证明 + 你认为契约写错的地方（`Faction` 成员归属若无法在不改 `Being` 的前提下表达，**先说再动**）。

## 10. 回滚

丢弃 `cognition.rs`、`cognition_system.rs`、`chronicle_system.rs`，并按 §3 反向撤销 `state.rs`/`change.rs`/`applier.rs`/`systems/mod.rs`/`lib.rs`。旧存档因 schema 版本不符被拒绝（设计如此）。
