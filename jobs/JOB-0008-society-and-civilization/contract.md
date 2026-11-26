# JOB-0008 社会与文明（第一批切片：人口、派系、文明阶段、科技）

- 状态：**completed**（2026-11-16，见 `verification.md`；第一批切片范围，法律/教育/信息/地下社会/文化/宗教/官僚/外交/战争/探险属后续切片）
- owner：主理人 + s8-society / s8b-society（两个单元接力交付）
- 回滚点：JOB-0007 收口后的提交 `05a1593`

## 1. 目标

让「人口」和「社会」第一次成为**有来源、有约束、单向演化**的量：

- 人口只能因为**出生**增加，死亡仍然只由 `needs_system` 的饥饿决定（本批次不许再添一条杀死 being 的路径）。
- 派系有成员基础，强度由成员决定，不是凭空写进去的数字。
- 文明阶段**只升不降**，每次跃迁都有可读的门槛。
- 科技是**前缀阶梯**，发现需要接触，不是全球瞬时扩散。

覆盖 CAP：

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-050 | 人口动态、聚合人口、承载容量 | `population_system`：按地点的食物盈余与承载容量产生出生；`population_at(state, location)` 作为唯一人口读数 |
| CAP-051 | 派系、势力强度 | `Society.factions` + `faction_system`：派系自成员聚集形成，强度随成员数变化 |
| CAP-057 | 社会发展路径、文明阶段 | `Civilization.stage` + `stage_since` + `civilization_stage_system`：五阶段，门槛见 §4 |
| CAP-062 | 科技、发明、传播 | `Civilization.discovered` + `technology_system`：八级前缀阶梯，发现需要同地点接触 |

本切片**不做**（写出来防止以后被当成已交付）：CAP-052 法律/犯罪/监禁、CAP-053 教育/心理/死亡级联/医疗、CAP-054 信息传播/谣言、CAP-055 地下社会/奴隶、CAP-060 文化艺术建筑节日、CAP-061 宗教、CAP-063 语言文字习俗、CAP-064 体育/英雄、CAP-065 官僚/考试、CAP-066 外交/联姻/条约、CAP-067 王朝周期/内战、CAP-068 战争/军备、CAP-069 探险/任务/航海、CAP-070–072 修真/武术/天谴。

## 2. 非目标

- 不改 `Being` 结构体（JOB-0005 起的老纪律：22 处字面量构造点）。
- 不新增任何**杀死** being 的路径。若你的实现需要让 being 死，停下先问我。
- 不做 UI、不做投影视图、不做 app-api 命令、不做 worldctl 子命令。
- 不动 `crates/world-domain/**`、`crates/world-gen/**`、`crates/world-store/**`、`crates/app-api/**`、`crates/world-ai/**`、`crates/model-client/**`、`crates/fate-engine/**`、`crates/agent-runtime/**`。
- 不动 `tests/world-golden/golden/**`（`world-sim` 不在其依赖里，估不会红；**若红，停下问我**）。
- 不碰 `SchemaVersion`（`world-domain/src/version.rs` 与 `world-store/src/snapshot.rs` 是主理人的地界，见 §8）。

## 3. 所有权

可写：

- `crates/world-sim/src/state.rs`
- `crates/world-sim/src/change.rs`
- `crates/world-sim/src/applier.rs`
- `crates/world-sim/src/society.rs`（新建：`Faction`、`CivilizationStage`、`population_at`、门槛常量；`TechNode` 自 JOB-0065 起改由 `world-domain` 声明并在此再导出）
- `crates/world-sim/src/systems/population_system.rs`（新建）
- `crates/world-sim/src/systems/faction_system.rs`（新建）
- `crates/world-sim/src/systems/technology_system.rs`（新建）
- `crates/world-sim/src/systems/civilization_stage_system.rs`（新建）
- `crates/world-sim/src/systems/mod.rs`（注册 4 个系统 + 更新表）
- `crates/world-sim/src/lib.rs`（模块声明与再导出）
- `crates/world-sim/tests/**`（新增 `society.rs`、`population.rs`；可改 `registry_validation.rs`、`common/mod.rs`）

只由主理人改：`crates/world-domain/**`、`crates/world-sim/Cargo.toml`、根配置、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`。

**先决条件**（任一不满足就停下问我，不要自己补）：

- `crates/world-sim/src/state.rs` 里 `Society.intents` 存在，`STATE_SCHEMA_VERSION` 是 `world_domain::SchemaVersion::CURRENT.get()` 派生值。
- `crates/world-sim/src/systems/mod.rs` 里已有 10 个系统（id 1..=10）。
- `SYSTEM_PROPOSAL_INTAKE = SystemId::new(1000)`（注册系统用 1..=999）。

## 4. 冻结契约（形状不可改；改名就等于让别的批次编译不过）

### 4.1 新增状态字段

```rust
// state.rs：Society 增一个字段（追加在 intents 之后，postcard 顺序即字段顺序）
pub struct Society {
    pub beings: BTreeMap<EntityId, Being>,
    pub intents: BTreeMap<EntityId, BeingIntent>,
    pub factions: BTreeMap<EntityId, Faction>,   // JOB-0008
}
// 没有 `beings_issued` 字段，见 §4.7.1（修订 2）：下一个 id 由 `beings` 自己推导。

// state.rs：Civilization 从「只有 version」变成有内容的段（字段顺序即 postcard 顺序）
pub struct Civilization {
    pub schema_version: SchemaVersion,
    pub stage: CivilizationStage,        // 见 4.2
    pub stage_since: Tick,               // 进入当前阶段的 tick
    pub discovered: BTreeSet<TechNode>,  // 见 4.3
}
```

`Civilization` 现在的 `Default` 必须是 `Band` + `stage_since = Tick::ZERO` + 空集合。

### 4.2 `CivilizationStage`（封闭枚举，5 个，序号即次序）

```rust
pub enum CivilizationStage { Band = 0, Tribe = 1, Chiefdom = 2, State = 3, Empire = 4 }
```

- `ordinal() -> u8`、`as_str() -> &'static str`（`"band"|"tribe"|"chiefdom"|"state"|"empire"`）、`parse(&str)`（只认精确小写）、`ALL: [Self; 5]`、`next() -> Option<Self>`。
- **单调不减**：`SetCivilizationStage` 只接受**严格更大**的阶段；相等或更小一律 `ApplyError`（不是静默忽略）。
- 门槛（详见 4.5）：`Band→Tribe` 人口 ≥ 50；`→Chiefdom` 人口 ≥ 500 且已发现 `Agriculture`；`→State` 人口 ≥ 5 000 且已发现 `Writing`；`→Empire` 人口 ≥ 50 000 且已发现 `Metallurgy`。

### 4.3 `TechNode`（封闭枚举，8 个，前缀阶梯）

```rust
pub enum TechNode { Fire = 0, Agriculture = 1, Metallurgy = 2, Writing = 3,
                    SteamPower = 4, Electricity = 5, Computing = 6, Spaceflight = 7 }
```

- **自 JOB-0065 起定义在 `crates/world-domain/src/tech.rs`，`world-sim` 与 `world-gen` 各自再导出**。
  本行原先写的是「定义在 `world-sim` 自己的 `society.rs` 里 … `app-api` 物化时按 `as_str()` 对照，
  不按序号硬转换」——那段物化对照**从未存在**（`crates/app-api/src` 里既没有 `TechId` 也没有 `TechNode`），
  而两侧的拼写其实全不一致（`"Fire"` 对 `"fire"`，八个 rung 全不同），按名字对照会把八级全部映射到 `None`。
  JOB-0065 把阶梯收成**一个类型**、零转换函数，见
  `jobs/JOB-0065-technode-single-source/verification.md`。
- `ordinal() -> u8`、`as_str()`、`parse()`、`ALL: [Self; 8]`。
- **前缀约束（applier 强制）**：`DiscoverTech{t}` 要求 `t` 之前的每一级都已在 `discovered` 里；跳级一律 `ApplyError`。已发现再发现 → `ApplyError`（不是幂等忽略，重复写说明有 bug）。

### 4.4 `Faction`

```rust
pub struct Faction {
    pub id: EntityId,          // kind 必须是 EntityKind::Faction
    pub name: String,          // 复用 world-gen 的确定性命名（见 4.6）
    pub founded_tick: Tick,
    pub strength: BasisPoints, // 0..=10000
}
```

- 强度由**成员数**推导，不是自由字段：`faction_system` 计算 `strength = min(members * STRENGTH_PER_MEMBER_BP, 10_000)`，`STRENGTH_PER_MEMBER_BP` 必须是具名常量并写文档。
- 「成员」的唯一真源是 `Society.beings`（不新增成员表）：若需要归属，用 `Faction.id` 与 `Being` 的既有字段组合，**不许改 `Being` 结构体**。若这一点无法在不改 `Being` 的前提下表达，**停下问我**，不要偷偷加字段。

### 4.5 人口（唯一读数 + 只增不减的一条路径）

```rust
/// 人口的唯一真源：指定地点里 alive 的 being 数。任何"人口"数字都必须走它。
pub fn population_at(state: &WorldState, location: EntityId) -> u32;

/// 全世界的 alive being 数。等价于 Σ population_at，但 O(beings) 一次扫完。
pub fn population_total(state: &WorldState) -> u32;
```

- `population_system`（id 11，`ResolveDomains`，cadence 24）**只产生出生**：
  - 出生上限由地点食物盈余决定；食物来源是本批次已有的 `Economy.markets` 账本（`GoodId::GRAIN` 的 `stock`）。
  - 承载容量与出生成本必须是具名常量（例如 `GRAIN_PER_NEW_BEING: Grams`），并在模块文档里写清推导。
  - 出生必须扣减对应市场的粮食存量（与 `consumption_system` 竞争同一笔存量时必须走同一套 `Mutation`，不许直接改内存）。
- 出生发出的 `EntityId` 必须走 §4.7.1（修订 2）的 `next_being_id`，不许用 `Uuid`、时间戳、哈希或任何运行期计数器。
- **守恒恒等式**：`initial_alive + total_births - total_deaths == population_total(state)`。必须有一条测试逐 tick 校验它；`total_births` 由本系统计数（写进 `SystemState` 或事件计数皆可，但要可读）。

### 4.6 命名

派系名走 `world-gen` 的 `NameResolver`？**不行**——`world-sim` 不依赖 `world-gen`。所以：

- `Faction.name` 由调用方（`faction_system`）用**确定性音节拼接**在 `world-sim` 内生成，规则：`NAME_SYLLABLES: [&str; N]` 常量表 + `RngScope::stream(entity, Purpose::Faction)` 抽取；同一 `(world_seed, faction_id, tick)` 必须得到同一个名字。
- **不许**读 `world_gen`、不许读墙钟、不许用 `HashMap` 迭代顺序。

### 4.7 新增 `Mutation`（追加在既有变体之后，序号连续）

```rust
AddFaction { id: EntityId, name: String, founded_tick: Tick, strength: BasisPoints },
SetFactionStrength { id: EntityId, strength: BasisPoints },
SetCivilizationStage { stage: CivilizationStage },
DiscoverTech { tech: TechNode },
AddBeing { id: EntityId, name: String, location: EntityId, hunger: BasisPoints, energy: BasisPoints },
```

#### 4.7.1 出生如何发放 `EntityId`（**本批次最容易写错的地方**；修订 2，2026-11-16）

`WorldState` 里没有通用 id 分配器，而出生必须给新 being 一个 id。

**修订 2 的决定：不要 `beings_issued` 字段，下一个 id 从 `beings` 自己推导。**

最初的设计在 `Society` 上加一个 `beings_issued: u64` 计数器。实现时发现它有一个无法接受的副作用：**每一个"从外部把 being 塞进 `Society.beings` 的代码"都必须同时把计数器设对**，否则第一次出生就会撞 id。这些代码不在本批次的可写范围内，而且很多（`tests/performance/src/world.rs`、`crates/app-api/src/test_support.rs`、`crates/app-api/tests/ai_pulse.rs`、`tests/fault-injection/harness/src/main.rs`…），要求它们各自记得写一行计数器，等于把一条不变量散落到六个与本事无关的文件里。**一个事实只有一个家**：id 已经在家（`beings`）里了，计数器是它的副本。

推导规则（`society.rs` 提供，`applier` 使用）：

```rust
/// The next being id this world would issue: one past the highest counter already in use.
///
/// Derived, never stored: `Society.beings` is the only home of "which being ids exist", and
/// dead beings are kept (with `alive == false`), so the highest counter in the map *is* the
/// highest id ever issued. Deriving instead of storing removes the only way the two could
/// disagree, and removes the need for every materialiser of beings to remember to bump a
/// counter.
pub fn next_being_id(state: &WorldState) -> EntityId;
```

- 实现：`state.society.beings.keys().next_back()`（`BTreeMap` 的键顺序就是 `EntityId` 的 `Ord`；所有 being 的 kind 相同，故顺序即计数器顺序），取其 `counter() + 1`；世界为空（没有 being）时是 `1`。**不要**遍历求 max，`next_back()` 就够。
- **修订 3（施工中发现的字面错误）**：只校验 `AddBeing.id == next_being_id(state)` 无法表达「一个 change set 里多个出生」——`applier` 校验时看的是 **tick 前**的状态，同 tick 第二个出生的期望 id 和第一个相同，于是第二个必被拒。而 `population_system` 每个地点每次最多生 `MAX_BIRTHS_PER_LOCATION_PER_RUN = 4`，14 个地点意味着单 tick 最多 56 个出生。**正确规则**：`society.rs` 同时提供
  ```rust
  /// The being id this world would issue as its `offset`-th birth in one change set.
  pub fn being_id_after(state: &WorldState, offset: u32) -> EntityId;
  ```
  且 `next_being_id(state) == being_id_after(state, 0)`；`applier` 对 change set 内的**第 k 个** `AddBeing` 校验 `id == being_id_after(state, k)`（`k` 从 0 计，按落地顺序）。调用方仍然不能挑 id，只能按序取下一个。
- **`applier` 必须校验上述 id 规则**（不等就是调用方自己在造 id，`ApplyError`）；同时校验 `location` 存在、`name` 非空且 ≤64 字节、`hunger`/`energy` ≤ 10 000、`id` 不在 `beings` 里、`id.kind() == EntityKind::Being`。
- 因此**不变量**：`Society.beings` 里的 being **永不删除**，死亡只是 `alive = false`。删掉一个 being 会让它的 id 被重新发放，回放就会分叉。这条要写进 `state.rs` 的文档注释。
- 于是「第 n 个出生的 being 的 id」完全由状态决定，任何机器、任何回放都一致；任何写入者都不需要维护额外计数器。

`applier` 的校验与落地（每条都要有独立测试）：

- `AddFaction`：`id.kind() == EntityKind::Faction`；`id` 不在 `Society.factions` 里；`strength <= 10_000`；`name` 非空且 ≤ 64 字节。
- `SetFactionStrength`：`id` 必须存在；`strength <= 10_000`。
- `SetCivilizationStage`：必须**严格大于**当前阶段（`>`），否则报错。
- `DiscoverTech`：前缀齐全、非重复。
- `AddBeing`：见 §4.7.1（修订 2 + 修订 3）的全部校验，其中 id 必须等于 `being_id_after(state, k)`（k 为 change set 内第几个出生）；出生必须**同时**扣减该地点市场的 `GRAIN` 存量（`population_system` 负责成对发出 `SetGoodStock` + `AddBeing`，两者在同一 tick 内要么都落地要么都不落地）。注意付款方是 **`Economy.markets[location].goods[GoodId::GRAIN].stock`**，不是 `Physical.locations[..].food_stock`——两个粮食池，别写错。
- 失败必须整 tick 回滚（沿用既有 `advance_once` 的「clone → 全成功才 swap」语义）。

### 4.8 注册表

- 四个新系统全部 `parallel_safe: false`。
- `reads`/`writes` 按 `run()` **实际访问**的段声明（`docs/05` §9.5 的规则）。预估：`population_system` 读 `Society`+`Economy`+`Physical`，写 `Society`+`Economy`；`faction_system` 读 `Society`，写 `Society`；`technology_system` 读 `Civilization`+`Physical`+`Society`，写 `Civilization`；`civilization_stage_system` 读 `Society`+`Civilization`，写 `Civilization`。**若与你实现不符，以实际访问为准并说明。**
- `tests/registry_validation.rs` 的 `default_registry().len() == 10` 改为 `14`，并重算冲突清单（`parallel_conflicts()` 的条数与内容会变，逐条核）。**实测结果是 40 条**（原 14 条），已由 `assert_eq!(conflicts.len(), 40, …)` 逐条钉住。

三条必须在契约里写明的后果（施工中实证，否则下一位读者会以为是 bug）：

1. **`stage_unlocked(Band)` 恒为真**（人口门槛 0、无科技门槛），这正是变异「`>` 改 `>=`」可被观测的前提；改那段过滤器前先读这条。
2. **派系成员按 `being.id.counter() % factions.len()` 归属**，因此**新增一个派系会重排全部已入伙成员**（实测 8 人里 5 人换阵营）。这是「不改 `Being` 又不给成员表」的必然代价，已被 `changing_the_faction_set_reshuffles_every_member` 钉住。
3. **`TechNode` 后四阶（Fire 之外的 SteamPower/Electricity/Computing/Spaceflight 与 Fire 本身）在本切片只进 `discovered` 集合，不影响任何门槛**；阶段门槛只引用 Agriculture / Writing / Metallurgy。这不是漏实现，是切片边界。

## 5. 验收命令（全部必须 exit 0，逐条贴原始输出摘要）

```powershell
cargo test -p world-sim --all-targets
cargo clippy -p world-sim --all-targets --all-features -- -D warnings
cargo fmt -p world-sim -- --check
cargo doc -p world-sim --no-deps
cargo check --workspace --all-targets
cargo run -p boundary-check -- --rules docs/dependency-rules.json
```

额外要求：

1. **人口曲线**：用与 JOB-0007 相同的 C1 形状（1,000 being × 1,000 tick，seed 1，`realistic_earth`，10 系统 → 本批次 14 系统），给出 `alive / births / deaths / first_death_tick`，并**与 JOB-0007 的 673 对比**。允许结论是「仍然 673 或更低，因为出生受粮食限制」，但必须写清机制；禁止只说数字不说原因。
2. 若人口曲线与 JOB-0007 不同，必须能一句话解释差异来自哪一行代码（例如某地点的出生上限、或某阶段门槛）。

## 6. 必须存在的变异（在**私有副本**里做，逐条贴原始失败文本 + 还原 SHA-256 相等）

1. 让 `civilization_stage_system` 允许回退（`>=` 改 `>` 或直接写死）→ 阶段单调性测试必须红。
2. 让 `DiscoverTech` 不校验前缀（允许跳级）→ 阶梯测试必须红。
3. 让 `population_system` 不扣粮食 → 守恒/账本测试必须红。
4. 让 `AddFaction` 不校验 `EntityKind::Faction` → kind 测试必须红。
5. 让 `AddBeing` 不校验 id 等于 `next_being_id(state)`（接受任意 id）→ id 分配测试必须红。

每条变异必须**能编译**（编译错误不算证据）；变异后 `cargo test <filter>` 若「0 passed, all filtered out」不算红。

## 7. 变异与私有目录纪律

- 私有 target：`D:\WorldCreation\.tmp\target-s8`；变异副本：`D:\WorldCreation\.tmp\s8-mut`。
- 还原后必须 `cargo clean -p world-sim`（`Copy-Item` 保留旧 mtime 会让 cargo 不重编，得到假绿）。
- 用完删掉私有 target（本仓曾因多代理私有 target 撑爆磁盘导致 `ENOSPC`）。

## 8. Schema 版本（**主理人的地界，你不要动**）

`Economy`/`Society`/`Civilization` 的布局在本批次改变，所以存档 `schema_version` 必须从 **3 升到 4**。这件事由主理人在你交付后做（`world-domain/src/version.rs` 的 `CURRENT`、`world-store/src/snapshot.rs` 的 `SUPPORTED_SCHEMA_VERSIONS`、`kernel-vectors` 金样的 5 行）。

**你必须做的**：交付时在报告里明确写「`Society`/`Civilization` 的 postcard 布局变了，需要升到 v4」，并确认 `STATE_SCHEMA_VERSION` 仍是派生值（它会自动变成 4）。

## 9. 交付报告格式

按协议第 4 步：一张表「单元 / 状态 / 证据（命令 + 输出摘要）/ 未过原因」，再加：

- 每条验收命令的原始输出摘要（测试数逐个 target 列出）。
- 人口曲线数字与一句机制解释。
- 四条变异的原始失败文本与还原证明。
- 你认为契约写错或写漏的地方（**不要自己改契约**，写进报告由我裁定）。

## 10. 回滚

本批次不动 `main` 之外的任何东西；回滚 = 丢弃本批次新增的 4 个系统文件与 `society.rs`，并把 `state.rs`/`change.rs`/`applier.rs`/`systems/mod.rs`/`lib.rs` 的改动按 §3 清单反向撤销。**没有数据迁移**：旧存档会因 schema 版本不符被拒绝（这是设计，不是 bug）。
