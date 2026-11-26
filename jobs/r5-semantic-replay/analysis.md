# R5 语义回放可行性分析

> 分析日期：2026-11-26
> 分析者：r5-replay-analysis（只读子代理）
> 依据：`docs/13` §5.3 / §7 R5、`docs/14` §6 R5
> **未运行任何 cargo / just / 测试**。本文所有结论来自读代码与读文档，行号即证据。

状态：**完成**（只读分析，未改任何代码）
范围：只回答「R5 能不能做、要做什么、卡在哪」，不含实现方案细化。

---

## 目录

- [0. 一句话结论](#0-一句话结论)
- [1. 参数包现在冻结了什么](#1-参数包现在冻结了什么)
- [2. 事件能不能反查因果](#2-事件能不能反查因果)
- [3. 「缺水日 → 因果链」六环判定](#3-缺水日--因果链六环判定)
- [4. 回放会不会重新请求模型](#4-回放会不会重新请求模型)
- [5. 结论与建议](#5-结论与建议)

**六环速览**（详表见 §3.7）：

| 环 | 判定 |
|---|---|
| 降雨 | 部分（算出来但不落状态、不产事件） |
| 土壤水 | 存在（状态）/ 空（事件） |
| 产流 | **空**（`CellFlux` 被丢弃） |
| 取水上限 | **空**（OPEN-34 判给 R6） |
| 作物 | 部分（供水读常数，不读水文） |
| 价格 | 存在（但上游三环全断） |

---

## 0. 一句话结论

**R5 现在不能按 docs/14 那个出口验收，但它的基础设施可以现在做——前提是把 R5 拆成两半。**

- R5 的六环出口里，**取水上限整环不存在**（docs/09 OPEN-34 把它判给 R6），**产流环在快照里根本不存在**（`Basin::apply_day` 返回的 `CellFlux` 在 `hydrology_system.rs:139-141` 被 `?` 掉丢弃），**土壤水→作物那条边没接线**（`farming_system` 读的是常数 `RAIN_WATER_BP=6000` / `IRRIGATED_WATER_BP=9000`，不读 `state.hydro`）。
- `caused_by` 全仓只有 **1 个写入点**（`proposal.rs:499`）；63 处 `EventDraft::new` 里其余全部 `caused_by: None`。而**归档格式压根不存 `caused_by`**（`archive.rs:184-192` 的 `ArchivedIdentity` 只有 actor/subject/place），所以事件一旦进归档，因果链不是断了，是那条信息从来没被写下来。
- 「回放不重新请求模型」现在**事实上成立**，但成立的方式是"根本不重放 AI 输入"，不是"把 AI 输入持久化后重放"：`world-sim` 与 `worldctl` 对 `model-client` 零依赖（grep 命中 0），代价是跨进程回放里 AI 决策的变更集**是丢的**（`session.rs:1316` 加载时 `landed.clear()`）。

**建议：拆成 R5a（现在做）+ R5b（R6 之后）。** 详见 §5。

---

## 1. 参数包现在冻结了什么

docs/13 §5.3 把参数包定义为五项：**seed、生成器版本、内容包、规则集、校准数据版本**。逐项对照：

| 参数包项 | 冻结在哪 | 状态 | 证据 |
|---|---|---|---|
| seed | `WorldMeta.world_seed: u64` | **有** | `crates/world-sim/src/state.rs:248` |
| 生成器版本 | `WorldMeta.generator_version: GeneratorVersion` | **有** | `state.rs:256`；类型在 `crates/world-domain/src/version.rs:12`；物化时写入 `crates/app-api/src/materialise.rs:320` |
| 内容包 | `WorldMeta.content_hash: [u8;32]` + `content_origin: u8` | **有，但只有摘要没有身份** | `state.rs:265`、`state.rs:267`；常量 `CONTENT_ORIGIN_BUILTIN=0` / `CONTENT_ORIGIN_USER=1` 在 `state.rs:110-113` |
| 规则集 | `WorldState.world_ruleset: Option<String>` + 全量 `WorldState.rules: WorldRules` | **有，而且是两份** | `state.rs:188`（预设 id）、`state.rs:175`（逐字段规则）；写入点 `materialise.rs:341` |
| 校准数据版本 | —— | **缺** | 见下 |

### 1.1 已经冻结的部分（逐条给证据）

`WorldMeta` 是快照的第一个字段（`state.rs:151`），字段顺序即 postcard 编码顺序（`state.rs:147` "Field order is the wire format: append only."）。当前十项：

```
world_id, world_seed, name, tick, revision,
generator_version, dataset_version, clock, content_hash, content_origin
```

- **seed**：`world_seed`，注释写明是"Root seed of every deterministic random stream"（`state.rs:247-248`）。RNG 键 `(world_seed, system_id, entity_id, tick, purpose_id, draw_index)` 见 `crates/world-rng/src/key.rs:9`，键里带 world_seed，所以只换种子必然换流。
- **生成器版本**：`generator_version: GeneratorVersion`（`state.rs:256`），在 `materialise.rs:320` 从 `output.generator_version` 写入。配套的 `DatasetVersion` 在 `state.rs:258`、`materialise.rs:321`。
- **内容包**：`content_hash: [u8;32]`（`state.rs:265`）是"按文档名排序的规范化 JSON 的 blake3 摘要"，注释明说"仅供审计与重放时核对，不参与任何计算"。`content_origin`（`state.rs:267`）只有 builtin / user 两值。
- **规则集**：两处。`WorldState.rules`（`state.rs:175`）是逐字段的数值规则，运行期系统只读这里；`WorldState.world_ruleset`（`state.rs:188`）只记"当初选的是哪一套命名预设"的 id。注释（`state.rs:176-183`）明确两者刻意不冗余。

### 1.2 缺什么

**缺 1：校准数据版本（硬缺口，R5 出口的直接拦路项）**

参数包要求的第五项在快照里没有任何对应字段。证据链：

- `WorldMeta` 十项里没有（`state.rs:245-267`）。
- `WorldState` 十三个字段里没有（`state.rs:149-198`）。
- `crates/world-hydro/src/calibration.rs` 里 `grep "VERSION"` **命中 0**：整套定标常数（`SOIL_CAPACITY_UM`、`ALPTAL_RUNOFF_PPM`、`DESIGN_STORM_UM` 等，`calibration.rs:67-152`）没有版本号，`CALIBRATION.md` 也没有版本标识。
- 唯一的"校准出处"只落到单个数上：`Hydro.runoff_ppm`（`state.rs:1050`）把产流系数 0.735 收进快照，注释（`state.rs:1044-1049`）说是 EnviDat `10.16904/envidat.380` 的中位数。**但那是"一个系数的值"，不是"这套校准的版本"**——土壤容量 150 mm、初始 60 mm、网格 20×50 这些同样是校准输出，它们没有版本号，也没进任何一个可复算的摘要。

后果很直接：docs/14 §6 R5 的"必须成立"第 3 条要求"参数包哈希可复算；参数包变更会让回放拒绝"。现在改了 `calibration.rs` 里任一常数重建世界，`state_hash` 会变（因为改了的值进了 `hydro`），但**没有任何东西能告诉回放"这是换了一套校准"，而不是"这个世界本来就这样"**。

**缺 2：内容包身份只有摘要、没有可读身份**

`content_hash` 是 32 字节摘要，`content_origin` 只有 builtin/user。内容包的 `pack_id`、`dataset_version`、`content_hash: String` 在 `ContentPack` 侧都在（`crates/world-content/src/pack.rs:298-317`），但**进快照的只有摘要与来源标记**。审计时能说"和当初那份字节一样"，不能说"当初是哪一份包"——客服从用户手里拿到一个世界，无法反向指认包。

**缺 3：provenance 段没进世界**

AGENTS.md §3.1 要求"新增数据必须带 `Provenance`（REAL / SEEDED / HYBRID、权威、来源、种子、分辨率、版本）"。`grep "provenance"` 在 `crates/world-sim/src/state.rs` **命中 0**、在 `crates/world-gen/src/output.rs` **命中 0**。这与 docs/13 §7 里"R2 实际完成度：只交付了设计账那一半，代码那一半未开工"（`docs/13:199`）一致——provenance 接线是 R2 的欠账，R5 的参数包要完整，得先还这笔账。

### 1.3 本节判定

| 项 | 判定 |
|---|---|
| seed | 存在 |
| 生成器版本 | 存在 |
| 内容包 | 部分（有摘要，无身份、无包版本号进快照） |
| 规则集 | 存在，且质量最好（值 + 预设名双份） |
| 校准数据版本 | **空** |
| provenance 段 | **空**（R2 欠账） |

---

## 2. 事件能不能反查因果

### 2.1 结构上有什么

`EventEnvelope`（`crates/world-domain/src/envelope.rs:744-761`）的十个字段：

```
schema_version, event_id, world_id, tick, sequence,
kind, actor, subject, payload, caused_by, place
```

- **`caused_by: Option<CausedBy>`**（`envelope.rs:754`）。`CausedBy` 有三个变体（`envelope.rs:457-464`）：`Event(EventId)` / `Command(CommandId)` / `Proposal(ProposalId)`。**只能指一级**，没有父链数组。
- **`place: Option<EntityId>`**（`envelope.rs:760`）。唯一写入点是 `crates/world-sim/src/event.rs:50` 的 `place_of()`，按 subject 的 `EntityKind` 分派：Location 自己、Being 取其 `location`、Region 自己、物质六表各取 `location`，其余 `None`（`event.rs:75`）。注释（`event.rs:48-49`）强调"这里是唯一写 place 的地方，读侧不许倒推"——这是对的，人的位置会变。
- 读取口：`caused_by()` 在 `envelope.rs:874`，`place()` 在 `envelope.rs:824`。

### 2.2 实测：能追到哪，在哪断

**断点 1：63 个事件构造点里只有 1 个写 caused_by。**

`grep "EventDraft::new" crates/` 命中 **63** 处（生产代码 + 测试）。`EventDraft` 的构造函数（`crates/world-sim/src/change.rs:646-654`）默认 `caused_by: None`；唯一设置它的 API 是 `with_caused_by()`（`change.rs:665`）。而 `grep "with_caused_by"` 全仓只有 **2 处**：定义本身，和 **`crates/world-sim/src/proposal.rs:499`**。

也就是说：

| 事件来源 | caused_by | 例子 |
|---|---|---|
| 被接受的 proposal | `Proposal(prp_xxx)` | `proposal.rs:430` 的 `proposal.accepted` |
| **其余全部系统事件** | `None` | 收成 `material.field_harvested`（`farming_system.rs:204-211`）、开市 `trade.market_opened`（`market_system.rs:174-179`）、出生/死亡、战争、审判…… |

**断点 2：即使写了 `CausedBy::Event`，也只能跳一步。**

`CausedBy::Event(EventId)` 只存一个 id。要往上追，得自己按 `event_id -> sequence` 反查（`event.rs:31-36` 的 `event_id_for` 是 `evt_<sequence>`，所以能反解），再从 `state.narrative.events` 线性扫。**但链路在一跳后就大概率撞上 `None`**：一条 `proposal.accepted` 的上游是 proposal，再往上是 submit 的 command——而 command **不进事件日志**，它只以 `CommandId` 的形式被 `CausedBy::Command` 引用，**没有任何地方存 `CommandEnvelope` 本身**。所以 `Command` 变体在事件里出现时，指向的是一个查不到的 id。

**断点 3：归档压根不存 caused_by。**

`world-store` 的 `grep "caused_by"` 命中 **1**，而且是注释（`crates/world-store/src/snapshot.rs:71`，讲 schema 版本）。归档记录的磁盘结构是 `ArchivedEvent`（`crates/world-store/src/archive.rs:164-176`），字段只有 `sequence / kind / payload / tick / identity`；`ArchivedIdentity`（`archive.rs:184-192`）只有 `actor / subject / place`。

编码器 `ArchivedEvent::encode()`（`archive.rs:202-239`）逐字段写：sequence、tick、kind、actor、subject、place、payload——**没有 caused_by 的位置，连一个 None 标记都没有**。

这意味着：一条事件被归档之后，它的 `caused_by` 是**永久丢失**的，不是"读不到"。归档格式 v2（`archive.rs:126`）升版理由写的是"added the identity triple"（`archive.rs:124`），当次没有把 caused_by 一起带上。要补，得升到 v3，且按现行规矩（`archive.rs:124-125` "Version 1 files are refused; see the module documentation for why there is no migration path"）旧归档一律拒绝。

### 2.3 现有的器物履历能做到什么

`crates/app-api/src/history.rs` 的 `entity_history()`（`history.rs:172-303`）是今天唯一的反查读口，接在 `workspace.rs:1472`。

它能做的：

- **按实体查**：三分支合并——内存活日志（`history.rs:206-210`，按 `event.subject() == entity_id`）、状态推导行（`history.rs:213-224`，目前只有建筑的 `built_at`）、归档扫描（`history.rs:229-255`）。行上标 `source: live / archive / state`（`history.rs:68-74`）。
- **按 tick 排序**：`ORDER_NEWEST_FIRST`（`history.rs:56`），排序逻辑在 `history.rs:273-278`。
- **覆盖度诚实**：`coverage: complete / partial` + `notes`（`history.rs:295-300`），且 `history.rs:267-270` 明写"事件按主体（subject）匹配：只有这个实体本身是事件主体时才会出现在这里"。

它做不到的（全部是硬限制）：

| 限制 | 证据 |
|---|---|
| **只按 subject 匹配，不能按 place / actor 查** | `history.rs:207`、`history.rs:626` 两处都是 `subject == entity_id` |
| **不能按资源查**（"哪些事件动了这格土壤水"） | 无任何按 `KindId` / 载荷查询的入口；`HistoryRequest` 只有 `world_id / entity_id / limit`（`history.rs:88-97`） |
| **不能按 tick 区间查** | 同上，请求里没有 tick 字段 |
| **不返回 `caused_by`** | `EntityHistoryRow` 字段（`history.rs:102-119`）只有 tick / sequence / kind / kind_name / summary / place_id / place_name / source |
| **归档无实体索引，只顺序扫 **4096** 条封顶 | `ARCHIVE_SCAN_LIMIT = 4096`（`history.rs:50`）、扫描循环 `history.rs:614`、撞上限时 `history.rs:249-251` 写 note |
| **归档打不开就降级成 partial** | `history.rs:231-237` |

### 2.4 本节判定

| 问题 | 答案 |
|---|---|
| 给定事件能顺着 caused_by 往上追吗？ | **只有 proposal.accepted 一条能追**，且只能追一步到 proposal id，再往前就没有 command 实体了 |
| 追到哪断了？ | 三处：① 62/63 的构造点不写 caused_by（`change.rs:652`）；② `CausedBy::Command` 指向的 command 没有持久化实体；③ 归档格式不存 caused_by（`archive.rs:164-192`） |
| 归档会不会让反查断链？ | **会，而且是不可恢复的**：不是读不到，是压根没写。归档后只剩 actor/subject/place/kind/payload/tick |

**结论：今天没有任何"按 tick / 实体 / 资源反查因果"的能力。** 按实体查履历有，但那是"这个实体当过主体的事"，不是因果。

---

## 3. 「缺水日 → 因果链」六环判定

docs/13 §5.3（`docs/13:156`）与 §7 R5（`docs/13:241`）要求这条链：

```
降雨 → 土壤水 → 产流 → 取水上限 → 作物 → 价格
```

出口要求是"链上每环有事件或状态证据"。逐环判定：

| # | 环 | 判定 | 在哪 | 证据 |
|---|---|---|---|---|
| 1 | 降雨 | **部分** | `hydrology_system.rs:175-198` | 雨量由 RNG 现算，**不落状态也不产事件** |
| 2 | 土壤水 | **存在（状态）/ 空（事件）** | `state.hydro.basin.soils()` | 逐格 i64 在快照里，但水文系统"不产事件" |
| 3 | 产流 | **空** | 只在 `Basin::apply_day` 的返回值里 | `CellFlux` 被丢弃，快照里没有 |
| 4 | 取水上限 | **空** | 不存在 | OPEN-34 判给 R6 |
| 5 | 作物 | **部分（有产量，没接水）** | `farming_system.rs:188-195` | 供水是常数，不读 hydro |
| 6 | 价格 | **存在（但接不到上游）** | `market_system.rs:97-138` | 价格只对库存，与作物产量无因果边 |

### 3.1 环 1「降雨」— 部分

`crates/world-sim/src/systems/hydrology_system.rs:175-198` 的 `daily_rain()`：先从 `RngScope::stream(planet, Purpose::Hydrology)` 抽"下不下"（`RAIN_CHANCE_PER_MILLE = 350`，即 35%），再在 1..=`MAX_DAILY_RAIN_UM`(40 mm) 里抽雨量。

**问题**：这个雨量是一个**函数内的局部变量**。系统读完就用来算水账，**既没写进 `state.hydro`，也没发事件**。模块文档（`hydrology_system.rs:3-4`）写得很直白：

> 它不产事件、不写别的段，只把算出来的逐格土壤含水量写回 `crate::state::Hydro`。

所以"当天下了多少雨"这条事实，**只能靠重放重算得回来**——而重放重算要求世界种子 + 当时 tick + RNG 流未被改动。这就是为什么 §1 的参数包必须是"可复算"的，而现在它复算不了（校准无版本）。

注意两份不同的雨：`crates/world-sim/src/nature/climate.rs` 里有一个 **`Weather::Drought`** 枚举（`climate.rs:26-27`、`:82` "drought"），但那是 `nature` 层的天气叙述枚举，与 `hydrology` 的数值雨量**没有任何数据流连接**。这两套"雨"现在是各写各的——这是本节最容易被误认为"已有"的地方，必须说清。

### 3.2 环 2「土壤水」— 状态存在，事件为空

状态侧是真的：`Hydro.basin: world_hydro::Basin`（`state.rs:1052`），`Basin.soil_um: Vec<i64>`（`crates/world-hydro/src/basin.rs:258`），1000 格逐格微米值，在快照里，跟着 `state_hash` 走。

事件侧是空的：系统只发 `Mutation::SetSoilWater { cell, value }`（`hydrology_system.rs:162-165`），那是 **change set 里的写指令，不是事件**。落库后 `state_hydro` 变了，但事件日志里没有任何一条"第 N 天第 K 格土壤水变成 X"。

对 R5 的直接影响：这一环**只能靠状态证据**（快照差量），不能靠事件证据。docs/13:156 说的是"事件**或**状态证据"，所以这一环形式上是合规的——但前提是 R5 能拿到"昨天这一格是多少"，而现在没有历史快照差分的接口。

### 3.3 环 3「产流」— 空

产流确实算出来了：`Basin::apply_day()`（`crates/world-hydro/src/basin.rs:384-428`）内部 `RunoffCoefficient::split()` 把雨拆成 `(runoff, infiltration)`（`basin.rs:400`），并逐格填进 `CellFlux.runoff`（`basin.rs:422`）。

**但调用点把它扔了**：

```rust
// crates/world-sim/src/systems/hydrology_system.rs:139-141
basin
    .apply_day(rain, evapotranspiration, coefficient)
    .map_err(|error| hydro_failure("推进一天的水账", error))?;
```

返回的 `Vec<CellFlux>` 被 `?` 直接丢弃。实测：`grep "CellFlux" crates/world-sim/` **在生产代码里零命中**（只在 `world-hydro` 内部与测试里出现）。

而 `Basin` 结构体（`basin.rs:253-259`）只有 `capacity_um` 与 `soil_um` 两个字段——**没有任何地方存 runoff**。子流域汇聚 `route_subcatchments()`（`basin.rs:437-455`）确实存在，但它的唯一调用者是 `storm::run_storm()`（`storm.rs:149`），而 `run_storm` 在 `world-sim` 里**零调用**——`world-sim` 只从 `storm` 引了 `storm_evapotranspiration` 一个函数（`hydrology_system.rs:36`）。所以整条暴雨/汇聚链路在运行时是死的，只活在 `world-hydro` 自己的测试里。

**判定：产流环在快照里不存在，在事件里不存在，在状态里也不存在。** 它每天被算一遍然后丢掉。这是六环里最干净的一处"空"。

### 3.4 环 4「取水上限」— 空，且已被判给 R6

- `docs/09-open-decisions.md:301` 的 **OPEN-34**：`watershed_share` / `watershed_cap_m3` 是实测参数还是业务约束 —— 当前默认"业务约束，不是实测"，**最晚决策点 R6**，影响"取水许可、校准口径、玩家可见数字"。
- `grep "watershed_cap_m3|watershed_share" crates/` **命中 0**。这两个名字只存在于 `docs/design/world-engine-20261124/` 的 Python 参照实现里（`worldsim/world.py:111-112`）。
- R4 的出口（`docs/14:222`）写的是"缺水事件可查"，但 R4 的"不做"清单（`docs/14:220`）写着"不做供水网（R6）"。**"缺水事件"目前没有任何生产代码**：`grep "缺水" crates/` 只命中 `nature/climate.rs` 的天气枚举，没有缺水事件种类。

**判定：整环不存在。R5 的六环出口里，这一环在 R6 之前造不出来**——除非 R5 自己发明一个水位上限，那正好是 OPEN-34 等着被决策的东西。

### 3.5 环 5「作物」— 有产量，但那条水边没接

存在的一半：`farming_system` 收成时调 `material::harvest_grams()`（`farming_system.rs:189-195`），公式在 `crates/world-sim/src/material.rs:615-629`：

```rust
let supply = i64::from(supply_bp.max(0)).min(need);
let base = crop_grams.saturating_mul(area) / 100;
let grams = base.saturating_mul(season) / 10_000 * supply / need;
```

缺的一半：`supply` 从 `water_supply_bp()` 来（`farming_system.rs:322-338`），它的三个分支是**常数**：

```rust
if DESERT_CLIMATES.contains(&climate) { return state.rules.desert_rain_bp.get(); }
if has_water { material::IRRIGATED_WATER_BP } else { material::RAIN_WATER_BP }
```

- `RAIN_WATER_BP = 6_000`（`material.rs:590`）
- `IRRIGATED_WATER_BP = 9_000`（`material.rs:593`）

判断依据是"这块地上有没有一块 `ParcelKind::WATER` 地块"（`farming_system.rs:328-332`），**完全没读 `state.hydro`**。实测：`grep "hydro" crates/world-sim/src/systems/farming_system.rs` **命中 0**。

所以今天的因果是断的：土壤水再怎么干，作物产量也不会变。R4 把水文接进了 `WorldState`，**但没有接到任何下游系统上**——`grep "\.hydro" crates/` 的全部命中是 `state.rs`（定义）、`applier.rs`（写校验）、`hydrology_system.rs`（生产者自己）三处，**零消费系统**。

### 3.6 环 6「价格」— 存在，但上游没有边

价格是真的在跑：`market_system.rs` 每 tick 报价，`economy::next_price_in()`（`market_system.rs:97`），公式在 `crates/world-sim/src/economy.rs:27`：

```
target = clamp(base * target_stock / max(stock, 1), min, max)
```

写 `Mutation::SetGoodPrice`（`market_system.rs:135-139`）。**价格是库存的纯函数**，`market_system.rs:18-26` 的注释专门解释了"为什么价格只与库存有关"（为了让同库存的世界必然同价）。

这意味着"作物减产 → 库存降 → 价格上涨"这条链**在机制上是通的**：收成进 `GoodLedger`（`farming_system.rs:197-201`），市场读同一个账本报价。所以第 5→6 环之间有真实的数据流。

但第 4→5 环没有（取水上限不存在），第 3→4 环没有（产流被丢），第 2→5 环没有（作物不读土壤水）。**从"缺水日"往回追，只能追到"库存低 → 价高"，再往上全断。**

### 3.7 六环汇总

| 环 | 存在 / 部分 / 空 | 断在哪 |
|---|---|---|
| 降雨 | 部分 | 算出来但不落状态、不产事件，只能靠重放重算 |
| 土壤水 | 存在（状态）/ 空（事件） | 有逐格状态，无事件、无历史差分接口 |
| 产流 | **空** | `CellFlux` 被丢弃（`hydrology_system.rs:139-141`） |
| 取水上限 | **空** | OPEN-34 判给 R6，代码零命中 |
| 作物 | 部分 | 有产量公式，供水读常数不读 `state.hydro` |
| 价格 | 存在 | 有价格公式，但上游第 4/3/2 环全断 |

**六环里：1 环存在、2 环部分、3 环空。** 按 docs/14:236 "缺环显式报缺，不猜"的口径，现在跑 `worldctl explain` 只能输出"降雨(重算) → 土壤水(状态) → ⚠缺失：产流 → ⚠缺失：取水上限 → 作物(常数供水，与水无关) → 价格(库存函数)"——一条挂着两个大字"缺失"的链。**这不是 R5 失败，这恰恰是 R5 该输出的东西**：把"缺"显式化。但 docs/14 的出口写的是"输出完整的六环链"，那就过不了。

### 3.8 一条必须说清的边界

`world-hydro` 这个 crate 本身**能力是够的**：产流有（`basin.rs:400-425`），子流域汇聚有（`basin.rs:437-455`），完整暴雨报告有（`storm::run_storm`，`storm.rs:132-200`），25 块子流域有（`calibration.rs:85`）。缺的**全部在 R4 接线那一侧**：R4 只取了 `apply_day` 的副作用（改 `soil_um`），把返回值扔了，也没把结果给下游。连 `run_storm` 这个现成的暴雨入口都没被 `world-sim` 调用过。

所以"产流环"的修复量很小（接住返回值 + 加两个状态字段），**它的阻碍是 schema 升版，不是物理模型**。这一条对 §5 的建议很关键。

---

## 4. 回放会不会重新请求模型

**结论：不会。而且不是"小心避开了"，是结构上够不着。** 但这句话有一个必须同时说出口的代价，见 §4.3。

### 4.1 代码证据一：回放路径对 model-client 零依赖

- `grep "model-client|model_client|ModelPort" tools/dev/worldctl/` **命中 0**。
- `grep "model-client|model_client" crates/world-sim/` **命中 0**。

`worldctl replay`（`tools/dev/worldctl/src/commands.rs:320-450`）的整条路径是：列存档 → `load_generation`（:379）→ `start`（:382）→ `advance_to`（:387）→ `settle_archive`（:393）→ 比 `state_hash`（:400-409）→ `replay_to`（:421）。**没有任何一步能产生模型调用**——它连 `model-client` 这个 crate 都没链接。

### 4.2 代码证据二：proposal 的落地走内存，不走模型

`session.rs:1369-1380` 的重放内层循环：

```rust
// Re-inject the accepted proposals (and recorded refusals) that landed in this
// tick's input stage, exactly as advance did before running it. Without this a
// world steered by proposals could never replay.
for (_, changes) in self.landed.iter().filter(|(tick, _)| *tick == entry.tick) {
    for change in changes {
        proposal::land_decision(&mut scratch, change.clone())...
```

注入的是**已经裁决好的 `ChangeSet`**（`session.rs:412` `landed: Vec<(Tick, Vec<ChangeSet>)>`），直接 `land_decision` 落库。模型在裁决那一刻就已经出场完毕，回放时没有第二次提问。

配套的实测在 `crates/app-api/tests/ai_isolation.rs`：`saving_loading_and_replaying_never_asks_the_model`（`ai_isolation.rs:186`）用一个会计数的 `ModelPort` 先证明"真的调到了模型"（`:208`、`:220` baseline > 0），再跑完整的 save / start / advance(4) / replay_to / save / load_previous / load_generation / save / projection_query 序列，断言调用计数**一动不动**（`ai_isolation.rs:251-255`）。第二个测试 `a_replay_against_a_reloaded_state_decides_nothing_new`（`:271`）用 session 自己的 `proposals_applied / rejected / expired` 计数器做同样的见证（`:286-288`）。

**这条是站得住的，有测试钉着。** 我不复跑（本任务限制 cargo 0 次），但读代码能确认断言写的是 `assert_eq!(calls.load(...), baseline, "save, load and replay must perform no model calls")`。

### 4.3 代价：跨进程回放里，AI 的输入事实是丢的

这是本节最需要说清的一点，也是"回放不重请求模型"这句话**当前成立的方式并不体面**的原因。

AGENTS.md §3.2 要求"被接受的 proposal 和生成结果必须作为输入事实持久化。回放不得重新请求模型"。前半句的后半截——**"生成结果持久化"——没有做到**：

| 事实 | 落在哪 | 跨进程能读回吗 |
|---|---|---|
| 被接受的 proposal 的**意图** | `Mutation::SetBeingIntent`（`proposal.rs:424-427`）写进 `state` | **能**，在快照里 |
| 被接受的 proposal 的**事件** | `proposal.accepted`（`proposal.rs:87`、`:430`），带 `CausedBy::Proposal(id)` | **能**（归档前） |
| 被接受的 proposal 的**变更集** `ChangeSet` | `session.landed: Vec<(Tick, Vec<ChangeSet>)>`（`session.rs:412`） | **不能**——纯内存 |
| **模型原始输出**（prompt / response / artifact） | 无处 | **不能**——`grep` 在 `world-store` 里只命中 `artifacts/` 目录名（`layout.rs:103-104`），没有模型产物落盘 |

`session.rs:1308-1317` 的 `finish_loading` 里写着：

```rust
self.baseline = world.clone();
self.world = world;
self.trace.clear();
// The loaded world is a new baseline: decisions made against the old one are void, and
// the proposals that already landed are part of the loaded snapshot, not of this queue.
self.queued.clear();
self.pending.clear();
self.landed.clear();   // ← 这里
```

注释说得很诚实："已经落地的 proposal 是已加载快照的一部分"。这句话对**状态**成立（`SetBeingIntent` 已经在快照里），但对**"这一 tick 到底注入了什么"**不成立——那个 `ChangeSet` 序列没了。

**后果**：`worldctl replay`（跨进程，`commands.rs:377-421`）从存档加载后重跑，AI 曾经注入的那些 change set **不会被重放**。它能通过，是因为 `state_hash` 的对照基线是**同一份已含 AI 结果的快照**，而且 `replay_to` 的 trace 是本次进程内新记录的（`commands.rs:19-21` 的注释明说：`WorldSession::replay_to` only compares ticks **this process** advanced through）。

所以现在的真相是：

- **同进程内**：AI 输入被完整重放（`landed` 还在），哈希逐 tick 对上。
- **跨进程**：AI 输入不重放，但因为基线快照已含其结果，哈希照样对上——**这不是验证了 AI 因果，是绕开了它**。

对 R5 而言，**这不是阻断项**（"不重新请求模型"确实成立），但它是 R5 要写进 verification 的**诚实边界**：不能说"回放重放了 AI 决策"，只能说"回放不重请求模型；AI 决策由快照承载，其注入顺序不可跨进程复现"。要真正做到 AGENTS.md §3.2 的"生成结果持久化"，得给 `landed` 加一条持久化路径（输入日志文件或表），**这是 R5 该顺手做的事**，见 §5。

### 4.4 §4 判定

| 问题 | 答案 | 证据 |
|---|---|---|
| 回放一个世界，模型会被重新调用吗？ | **不会** | `worldctl` / `world-sim` 对 `model-client` 零依赖；`ai_isolation.rs:251-255` 用计数端口钉住 |
| 那是靠什么保证的？ | 靠"回放路径够不着模型"+"已裁决变更集直接落库" | `session.rs:1369-1380` |
| AI 的输入事实持久化了吗？ | **部分**：意图与事件持久化了，变更集与模型原始输出没有 | `session.rs:412`、`session.rs:1316` |
| 跨进程回放能复现 AI 决策吗？ | **不能**，但哈希仍然对得上（基线已含结果） | `commands.rs:19-21`、`commands.rs:377` |

---

## 5. 结论与建议

### 5.1 R5 该不该现在做

**该做，但不能按 docs/14 §6 那个出口一次做完。** 逐条对照 `docs/14:234-237` 的三条"必须成立"：

| docs/14 要求 | 现在能满足吗 | 为什么 |
|---|---|---|
| ① 给定缺水日，输出六环链（`:235`） | **不能** | 六环里 3 环是空的（§3.7） |
| ② 链上每环有事件或状态证据；缺环显式报缺，不猜（`:236`） | **能，而且这正是现在唯一诚实的输出** | 缺的东西都能被代码证明缺 |
| ③ 参数包哈希可复算；参数包变更会让回放拒绝（`:237`） | **不能** | "校准数据版本"这一项在快照里不存在（§1.2 缺 1） |

第 ② 条反而是最容易做的：R5 今天就能上线一个"诚实地报缺"的 explain。卡的是 ① 和 ③。

拆法：

| 批次 | 内容 | 依赖 | 现在能做吗 |
|---|---|---|---|
| **R5a** | 定义并冻结"校准数据版本"，让参数包哈希可复算 | 无 | **能**，但要定语义（§5.3-1），会升 schema |
| **R5a** | `caused_by` 贯通：给系统事件补因果边、持久化 command 输入日志 | 无 | **能**，是纯加法 |
| **R5a** | 归档格式升 v3，记录 `caused_by` | 依赖上一行的字段稳定 | **能**，代价是旧归档拒绝 |
| **R5a** | `worldctl explain` 骨架：按 tick / 实体 反查，缺环显式报缺 | 前两项 | **能** |
| **R5b** | 六环全链（产流落状态、取水上限、作物接水） | **R6 的 OPEN-34 决策 + R4 接线补完** | **不能** |

**关键判断：R5a 不是 R5b 的减配版，它是 R5b 的前置条件。** 理由很硬——

- 产流环要修，得给 `Hydro` 加字段（例如逐子流域产流体积）。而 `Hydro` 的字段顺序就是 postcard 编码顺序（`state.rs:1032-1034` "与 `WorldState` 同一条规矩：只能追加，不能重排"），加字段就是升 `SchemaVersion`。R6 要把人口扩到 1,000 个活跃个体、要接供水网，**它自己也要动 schema**。两批都动 schema 而不是合并成一次升版，就是两次"旧快照一律拒绝"。这是 R5a / R5b 必须商量排期的地方。
- 取水上限这一环由 OPEN-34 决定（`docs/09:301`，"最晚决策点 R6"）。R5 若自己发明一个 cap，等于提前替 R6 做了不可逆决定，违反 AGENTS.md §2 的"不可逆边界不得由单个 job 自行改动"。

### 5.2 如果现在做，最大的阻碍

按严重度排：

| # | 卡点 | 性质 | 证据 | 谁来解 |
|---|---|---|---|---|
| 1 | **校准数据版本不存在** | 设计缺口，R5 出口第 3 条的正面拦路 | `calibration.rs` 无 VERSION；`WorldMeta` 无对应字段 | R5a 自己加，但要定"版本"的语义（见 5.3） |
| 2 | **产流被丢弃** | 接线 bug | `hydrology_system.rs:139-141` `?` 掉 `Vec<CellFlux>`；`Basin` 无此字段（`basin.rs:253-259`） | R5b 或 R4 补丁，要升 schema |
| 3 | **取水上限不存在且未决策** | OPEN 未决 | OPEN-34（`docs/09:301`）；代码 `grep` 命中 0 | **R6**，R5 不能代替 |
| 4 | **作物不读土壤水** | 接线缺失 | `farming_system.rs:322-338` 三分支全常数；`grep "hydro"` 在该文件命中 0 | R5b，纯代码，不升 schema |
| 5 | **caused_by 只有 1 个写入点** | 数据缺失 | `change.rs:652` 默认 None；`with_caused_by` 仅 `proposal.rs:499` | R5a |
| 6 | **归档不存 caused_by** | 格式缺口 | `archive.rs:164-192` `ArchivedEvent` 无该字段 | R5a，升 v3 |
| 7 | **command 无持久化实体** | 数据缺失 | `CausedBy::Command` 指向的 `CommandId` 查不到任何记录 | R5a，要新增输入日志 |
| 8 | **反查请求形状不够** | API 缺口 | `HistoryRequest` 只有 `world_id/entity_id/limit`（`history.rs:88-97`） | R5a |
| 9 | **跨进程 AI 输入不重放** | 事实边界 | `session.rs:1316` `landed.clear()` | R5a 记边界，可选补持久化 |

**第 1 条是最贵的**，因为"校准数据版本"到底指什么，现在没有定义：是指 `calibration.rs` 全体常数的摘要？是指 `CALIBRATION.md` 的某次修订？还是指"本次校准所用的原始数据集版本"？这三者粒度差很多，而它一旦进 `WorldMeta` 就是不可逆布局。

### 5.3 拿不准的，直说

1. **"校准数据版本"的语义没有权威来源。** `docs/13:154` 只列了名字，`docs/14` 没展开，`crates/world-hydro/CALIBRATION.md` 也没有版本号。我在仓库里找不到"它应该是摘要还是修订号"的依据。**这需要 R5 的 contract.md 明确，否则实现会各写一套。** 我倾向"全体定标常数的 blake3 摘要"，因为它能真正满足"参数包变更会让回放拒绝"，但这是**我的建议，不是仓库已定的规矩**。

2. **"降雨"这环算不算存在，取决于口径。** 雨量被算出来、决定了当天所有下游数值，但它既不在状态也不在事件里。如果 docs/13:156 的"状态证据"允许用"重放重算"，它算存在；如果要求"能在快照里指着一个数说这就是那天的雨"，它算空。我按后者判了"部分"。**这个口径应由 R5 contract 定义。**

3. **两套"雨"要不要合并，我没查到决策。** `nature/climate.rs` 的 `Weather::Drought`（`climate.rs:26-27`）与 `hydrology_system` 的数值雨量互不相干。R5 的六环用的是数值那套；但用户说"缺水日"时，感知到的可能是天气那套。要不要把 `Weather` 接到水文上，是个产品或设计决策，**不在我的证据范围内**。

4. **R5a 与 R4 的排期冲突我没有判断依据。** 任务背景说 R4 正在接入，而我看到的是 R4 的接线把产流丢了。这到底是"R4 尚未做完所以没接"还是"R4 决定不接"，我分辨不出——`docs/14:220` 的 R4"不做"清单只写了"不做供水网"，没写"不做产流落库"。**如果 R4 本来就计划接住产流，那 R5b 的第 2 条卡点会提前消失**，这个要问 R4 的所有者。

5. **schema 升版代价我没量化。** 我只知道 `Hydro` 加字段要升 `SchemaVersion`、旧快照一律拒绝（`state.rs:185-186`、`hydro/basin.rs:243-252`），但"一次升版 vs 两次升版"的实际返工量（金样重钉、六组人口基线重钉、契约重生成、前端解码器）我在只读条件下估不出来。

6. **`worldctl explain` 的命令形态没有设计。** docs/14:238 只写了 `cargo run -p worldctl -- explain ...` 这个调用形状，参数是什么、输出是 JSON 还是文本、链怎么表达（节点数组？带缺失标记的树？）都没有。今天 `worldctl` 有 6 个子命令（`cli.rs:101` `new/tick/info/save/replay/query`），没有 explain。这是 R5a 要自己设计的东西。

### 5.4 顺序建议

**如果只能给一条建议：先做 R5a，把 R5b 挂在 R6 后面。**

理由不是"R5 太难"，而是**R5b 的六环里有两环的输入来自 R6**（取水上限由 OPEN-34 定义、价格机制 R6 要重做成订单撮合 `docs/14:242`）。现在硬做 R5b，等于拿今天这个"价格 = 库存纯函数"的机制去解释一条 R6 会推翻的链，做完了还得重做。

R5a 反而越早越好，因为它是**纯加法 + 一次 schema 升版**，而且它的两项产出（参数包可复算、caused_by 贯通）是 R6 验证"水/钱/货三账闭合"时的必需品——R6 出一笔对不上的账，没有因果链就只能靠 diff 猜。

具体顺序：

1. **R5a-1**：定义并冻结"校准数据版本"语义 → 进 `WorldMeta`（或 `Hydro`）→ 升 `SchemaVersion`。
2. **R5a-2**：`caused_by` 贯通。给各系统事件补因果边；新增 command 输入日志（落盘），让 `CausedBy::Command` 能解析。
3. **R5a-3**：归档升 v3，带 `caused_by`；旧归档拒绝，不做迁移（与 v1→v2 的既有规矩一致，`archive.rs:124-125`）。
4. **R5a-4**：`HistoryRequest` 扩形状（加 tick 区间 / kind / place 过滤），`worldctl explain` 落地，缺环显式报缺。
5. **R5a-5**（可选，若 R6 排期允许）：把 `session.landed` 持久化成输入日志，关掉 §4.3 那个边界。
6. **R5b**：等 OPEN-34 决策 + R6 市场机制定稿后做六环。

**R5b 里最小、最独立的一块是第 4 号卡点（作物接水）**——它不升 schema、不依赖 OPEN-34，只是把 `water_supply_bp()` 从常数改成读 `state.hydro`。如果 R6 排期紧，这一条可以单独提前做，让"土壤水 → 作物 → 价格"这三环先通起来（第 5→6 环本来就有真实数据流）。

### 5.5 本文没做的事

- 没有运行任何 cargo / just / 测试。所有"能通过/不能通过"的判断都来自读代码与读文档。
- 没有验证 `ai_isolation.rs` 的两个测试当前是否真的绿。我只确认断言存在且指向正确的东西。
- 没有量化 R5a 的实现量（文件数、行数）。
- 没有验证 `entity_history` 的 UI 侧交互（Tauri 层 `apps/studio/src-tauri/src/lib.rs` 12 处、前端 `apps/studio/src` 4 处，含 `map/EntityHistoryPanel.tsx` 与 `state/history/client.ts`，说明界面入口已存在，但没到页面点过）。
- 没有核实 docs/13 / docs/14 的行号引用是否会被后续文档改动挪位；本文引用的是 2026-11-26 这一版。
