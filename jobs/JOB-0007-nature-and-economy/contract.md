# JOB-0007 自然与经济域（第一批切片：资源账本 + 生产 + 消费 + 市场 + 税）

- 状态：**partial**（2026-11-16，第一批切片已交付并通过，见 verification.md 与 §8 收口裁决；贸易路线、信用、货币兑换、跨区域供应链属后续切片）
- owner：主理人 + e1-economy
- 回滚点：`05a1593`

## 1. 目标

把「饿死 91% 人口」这件事从**事故**变成**可解释的经济现象**：食物有产出、有存量、有价格、有税，人口衰减因此可以被读出原因，而不是只看到一条下滑曲线。

JOB-0004 的 C1 基线已经证明问题真实存在：`1,000 being → 88 alive`（首死 tick 234），`NeedsSystem` 每 tick +50 bp 饥饿、`ResourceSystem` 每 6 tick 才补一次且 −400 bp，14 个地点的 regen 养不活 1,000 人。本批次必须让这条链路**有账可查**。

覆盖 CAP：

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-040 | 资源、存量、产出、消耗账本 | `Economy` 段的资源账本（每地点每商品：存量、日产、日耗、缺口） |
| CAP-041 | 农业生产、季节影响、饥荒 | 农业产出随气候区与季节（用 `WorldClock` 的本地日期，不用墙钟） |
| CAP-042 | 生产与加工 | 一条「原料 → 成品」的最小配方链（不超过 3 条） |
| CAP-043 | 市场与价格 | 每个地点单一价格（存量驱动的整数定价），不做撮合簿 |
| CAP-044 | 消费与需求 | being 的需求按商品计，饥饿/能量挂钩 |
| CAP-045 | 税收与财政 | 单一税率从交易额抽取，进入 `Polity` 段的库存 |
| CAP-023 | 跨尺度投影、资源账本 | 资源账本的结构化投影字段（**视图本身**属 0006 之后的投影切片） |

本切片**不做**（明确写出来，避免以后被当成已交付）：CAP-046 贸易路线/商队、CAP-047 信用与银行、CAP-048 货币兑换与通胀、跨区域供应链、劳动力市场、价格预期。

## 2. 非目标

- 不改 `Being` 结构体（与 JOB-0005 同一条纪律：22 处字面量构造点）。
- 不做 UI、不做投影视图、不做 app-api 命令。
- 不动 `crates/world-gen/**`（气候/生态生成已完成）、`crates/world-store/**`、`crates/app-api/**`、`crates/world-ai/**`、`crates/model-client/**`、`crates/fate-engine/**`、`crates/agent-runtime/**`。
- 不动 `tests/world-golden/golden/**`（若你的改动让金样变红，**停下先问我**）。

## 3. 所有权

- 可写：`crates/world-sim/src/state.rs`、`crates/world-sim/src/change.rs`、`crates/world-sim/src/applier.rs`、`crates/world-sim/src/economy.rs`（新建）、`crates/world-sim/src/systems/*.rs`（新增 4 个系统文件 + 在 `systems/mod.rs` 注册）、`crates/world-sim/src/lib.rs`、`crates/world-sim/tests/**`。
- 只由主理人改：`crates/world-domain/**`、根配置、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`、`crates/world-sim/Cargo.toml`。

**先决条件**：`m0-sim` 的 `Society.intents` / `STATE_SCHEMA_VERSION` 必须已经在树上。若你看到 `STATE_SCHEMA_VERSION` 还是 1 或 `Society` 没有 `intents` 字段，**停下问我**，不要自己补。

## 4. 冻结接缝

### 4.1 状态（`state.rs`，追加式）

```rust
// Economy 段（现有占位，允许在其内部新增字段；段本身的位置不变）
pub struct Economy {
    /// Per-location, per-good ledger. Sorted, no HashMap.
    pub markets: BTreeMap<EntityId, Market>,      // key = location id
    /// Recipes the world actually runs; at most 3 in v1.
    pub recipes: Vec<Recipe>,
}

pub struct Market {
    pub location: EntityId,
    /// Good → ledger row.
    pub goods: BTreeMap<GoodId, GoodLedger>,
    /// Tax rate in basis points, `0..=10_000`.
    pub tax_bp: BasisPoints,
}

pub struct GoodLedger {
    pub stock: Grams,
    /// Produced last tick (for the projection and for debugging, not for decisions).
    pub produced_last: Grams,
    pub consumed_last: Grams,
    /// Integer price per gram in `Money` minor units.
    pub price: Money,
}

pub struct Recipe {
    pub id: RecipeId,
    pub inputs: Vec<(GoodId, Grams)>,
    pub output: (GoodId, Grams),
    pub labour: u32,     // beings required for one run
    pub per_ticks: u32,  // one run every N ticks
}

// Polity 段：税收进这里
pub struct Polity {
    /* … 既有字段 … */
    pub treasury: Money,
}
```

`GoodId` 是**稳定字符串码**（`&'static str` 或 `u16`，你在报告里定一次并写清），`RecipeId` 同理。**允许**用 `BTreeMap`，**禁止** `HashMap`。

### 4.2 四个系统（stage / cadence 必须写进 `META` 并被 `parallel_safe: false`）

| 系统 | stage | cadence | reads | writes | 职责 |
| --- | --- | --- | --- | --- | --- |
| `agriculture_system` | `ResolveDomains` | 12 | Physical, Ecology, Meta | Economy | 按气候区与季节把生态产能转成食物存量 |
| `production_system` | `ResolveDomains` | 12 | Economy, Society | Economy | 跑配方，扣原料，加成品 |
| `market_system` | `ResolveDomains` | 1 | Economy | Economy | 存量驱动的整数定价 + 税 |
| `consumption_system` | `ResolveDomains` | 1 | Economy, Society | Economy, Society | being 按其需求吃/用，扣存量，调饥饿 |

四个系统都必须过两个门：`reads`/`writes` 按 `run()` 实际访问的段声明；发出 `parallel_conflicts()` 可见的冲突（同 stage 串行是无害的，但必须被列出）。

### 4.3 定价规则（必须是整数、必须有界、必须可解释）

- `price = clamp(base * (target_stock / max(stock, 1)), min, max)` 的整数近似；`base`、`min`、`max` 由 `GoodId` 决定并写在常量表里。
- 价格变化单 tick 不超过 ±10%（防止价格爆炸/塌陷）。这条要有测试。
- 没有存量也没有产出时价格走到 `max`，而不是除零或 panic。

### 4.4 确定性

- 全部整数（`Grams`/`Money`/`BasisPoints`），禁止浮点进状态。
- 系统之间**不许**互相读对方的临时量；一切通过 `WorldState`。
- 随机（如灾年）必须走 `SystemContext::rng`，key 含 `system_id` 与 `purpose`，不得用 `rand`。

## 5. 验收命令

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-e1'
cargo test -p world-sim --all-targets
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo doc -p world-sim --no-deps
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
```

**必须有一项产品级证据**（这是本批次存在的理由）：跑 `1,000 being × 1,000 tick`，报告 `alive` 曲线与首死 tick，并与 JOB-0004 的 `88 alive / tick 234` 对比。允许结论是「仍然衰减，但原因现在是 X」；**不允许**为了让数字好看而调参后不说清改了什么。把「食物日产 vs 日耗 vs 人口」三条数字并列给出来。

## 6. 必须做的变异（私有副本 + 私有 target）

1. 定价不看存量（`price` 恒 `base`）→ 价格响应测试必须红。
2. 农业不看季节 → 季节测试必须红。
3. 税不进 `treasury` → 财政测试必须红。
4. `consumption_system` 不扣存量 → 「人口与食物存量相关性」测试必须红。

## 7. 报告要求

- 一张「商品 → 基准价 → 上下界 → 由哪个系统产出」的表。
- 人口曲线对比表（JOB-0004 的 88 vs 本批次），并明确写出参数改动清单。
- 明确列出未交付能力与后续切片的归属。
- 若 `STATE_SCHEMA_VERSION` 需要再升一级，说明「升到几、为什么、旧存档如何被拒绝」。

## 8. 收口裁决（2026-11-16，主理人）

第一批切片已交付：`crates/world-sim/src/economy.rs`（商品表、整数定价、季节/气候/生态因子、收获、消费、配方表）、
四个系统 `agriculture_system`(7) / `production_system`(8) / `consumption_system`(9) / `market_system`(10)、
`tests/economy.rs`，以及 `state.rs` / `change.rs` / `applier.rs` / `systems/mod.rs` / `tests/registry_validation.rs` 的追加。

### 8.1 `market_system` 的 `writes` 含 `Polity`：**接受**

契约 §4.2 的表只写了 `Economy`，实现写了 `Economy` + `Polity`。**实现是对的，表是错的**：税确实落进
`Polity.treasury`，`docs/05` §9.5 的规则是"`reads`/`writes` 按 `run()` 实际访问的段声明，不是按主题"。声明成只写
`Economy` 会让 lens 表撒谎，而 `parallel_safe: false` 的系统之间的冲突集正是靠这张表算出来的。
`docs/05` 的系统表已补 `id` 列与四行经济系统，`market_system` 行的"职责"里写明这一点。

### 8.2 applier 的重复写检测键加宽为 `(ordinal, aggregate_kind, subject, field)`：**接受**

原键是 `(ordinal, aggregate_kind, subject)`。`SetGoodStock` 会对**同一个市场的两种货物**各发一次，只按前三项会被误判
`DuplicateWrite`。加 `field` 一维后，8 个旧变异仍然是 1:1（旧行为不变，194 个测试含旧集成测试全绿），
新变异按字段区分。**排序键本身没动**——落地顺序仍由 `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)`
决定，"同键重复"检查与"落地顺序"是两件事。

### 8.3 `STATE_SCHEMA_VERSION` 改为派生：**接受，且已由我升级**

`pub const STATE_SCHEMA_VERSION: u32 = world_domain::SchemaVersion::CURRENT.get();` 消灭了两个数字两个家
（此前 `world-sim` 写死 `2`、`world-domain` 也写 `2`）。本批次改变了存档布局（`Economy.markets`/`.recipes`、
`Polity.treasury`），故我已把 `SchemaVersion::CURRENT` 从 `2` 升到 `3`、`SUPPORTED_SCHEMA_VERSIONS` 改为 `&[3]`，
并重生成 `tests/kernel-vectors`（5 行变化，44 向量不变）与确认 `tests/world-golden` 不受影响（`WorldOutput`
不含 `SchemaVersion`）。`INDEX_SCHEMA_VERSION`（SQLite 表结构）仍是 `1`，与它无关。

### 8.4 人口曲线：**仍衰减，但衰减在 tick≈400 触底后停止，且原因已定位**

| | JOB-0004 基线 | JOB-0007 本切片 |
|---|---|---|
| tick 1000 存活 | 88 / 1000（8.8%） | 673 / 1000（67.3%） |
| 首死 tick | 234 | 190 |
| 衰减是否停止 | 否，持续到结束 | **是，tick≈400 后完全平** |

死亡 **100% 集中在 6 个低容量/严寒 location**（冰盖 `climate 13` 产量 0 bp ×2、`climate 10` 5 000 bp ×2、
`climate 12` 1 500 bp ×2：59+59+39+40+65+65 = 327 死），而 8 个良田的粮仓在暴涨（tick 1000 时 55 459 g 粮、
29 802 g 餐闲置）。DIAG 口径下总产出 4 706 g/日 vs 消费 2 750 g/日 = **1.71 倍过剩**。

**结论：这不是"食物总量不足"，是"没有把食物运到冷区的路"。** CAP-044（商业公会、贸易、运输、货币通胀）不在本切片，
正是它缺失的直接后果，不是调参调出来的。旧的物理通道 `Location.food_stock` 仍在 tick≈200 被抽干（`resource_system` 每 tick 采集 1 g/人
vs `regen` 6 g/tick），JOB-0004 的崩溃机制没有消失——是新的市场通道把它兜住了。

这条记录同时是对 `docs/10` P5 那类"目标值 vs 实测值"纪律的延续：**数字必须带口径，结论必须说清是结构问题还是参数问题。**

### 8.5 未交付（明确归属后续切片）

- 跨区贸易路线/运输/货币通胀（CAP-044）、节庆经济（CAP-045）、聚落实体与器物履历（CAP-048）、物化的食物网（CAP-013 生态侧）
  ——均属后续切片。**没有任何 CAP-047**：注册表里 047 是空号，引用它是笔误。
- 市场没有播种路径：`Economy::default()` 不含市场，市场由 applier 首次写入时惰性创建；配方表由 default 提供。
- ±10% 上限在价格 < 10（最小货币单位）时退化为"至少动 1 单位"，这是整数单位的性质，已在 `step_price` 文档写清。
- 1000×1000 的人口曲线 harness 放在 `.tmp/e1/poprun/`，**不在仓库、不在 CI**；要常驻得像 `tests/performance` 那样新开
  一个 workspace member（超出该单元的可改范围，需另立批次）。
