# R7a 设计分析：SEIR 与生境斑块怎么接进本仓

> 性质：只读分析，不含实现代码。
> 最后核对时间：本次会话读取时点（R2 正在改写 `crates/world-gen/**`，本文对该 crate 只做了两处读取，见 §1.3 的注记）。
> 证据格式 `文件:行号`；查不到的一律写「全仓零命中」。
> 出口对应：`docs/13-world-engine-core-rewrite.md:321`（SEIR 参数与真实流行病学参照对齐、生境变化能解释物种丰度）。

## 0. 一页结论

1. **SEIR 应当走 facts-only（路线 A），但必须是「A′：事件 + 每日分舱快照事件」，不是纯扫全部转移事件。** 本仓已经有两套同类样板（`life_cycle_system` 的疾病/医疗链、`nature/hazard.rs` 的瘟疫启停），照抄它们的形状即可，**不需要升 `SchemaVersion`**。
2. **纯 A 会真的坏掉，这一点必须写进契约**：日志分两段——实时段受 `DURABLE_KEEP = 2000` 限制，超出的持久事件被移入归档文件；而**系统只能扫实时段**（`world-sim` 与 `app-api` 都不读归档）。一次 1,000 人、跨百日的流行会产生数千条转移事件，越过 2000 之后折叠会「凭空痊愈」。这与 `nature` 模块已写下的「窗口外视为老化」是同一种毛病，但对 SEIR 是致命的（见 §2.1 末段）。
3. **生境斑块不能走 facts-only，它必须升版**：`Ecology::biomass` 是**按物种存的全局账**（`crates/world-sim/src/state.rs:346`），仓里没有「某个斑点里有多少某物种」这回事；也没有任何面积量纲字段（`area_m2`/`area_km2`/`habitat_area` 全仓零命中）。`S = cA^z` 要先有 A 和「按斑点的 S」才能谈。
4. **仓内没有任何真实流行病学参照**：`infect`/`epidemic`/`serial_interval`/`incubation`/`R0` 在 `crates/` 只有 1 处命中，而且是一行注释（`crates/world-sim/src/nature/hazard.rs:141`）。现有 6 个瘟疫常数是拍出来的，其中 3 个**定义了却从未被引用**（§3.1）。
5. **与 R6 抢的不是「功能」而是「文件」**：`tests/population/baseline.json`、`tools/dev/worldctl/src/census.rs`（新增系统必须登记进 `ABSENT_SYSTEM_IDS`，否则漂移测试直接红）、以及 `docs/10` 的 1,000 being 性能账。与 R5a 抢 `crates/world-sim/src/change.rs` 与归档格式（§5）。

---

## 1. 现状盘点

### 1.1 `world-sim` 里已有的「个体健康/死亡」字段与系统

**字段：只有一个三件套，没有健康值。**

`Being` 的全部字段是 `id / name / location / hunger / energy / alive`（`crates/world-sim/src/state.rs:824-837`）。健康相关的只有：

| 字段 | 类型 | 语义 | 证据 |
|---|---|---|---|
| `hunger` | `BasisPoints` | 0 饱 … 10 000 饿死 | `state.rs:831-832` |
| `energy` | `BasisPoints` | 0 力竭 … 10 000 满 | `state.rs:833-834` |
| `alive` | `bool` | 死亡只翻这一位，记录不删 | `state.rs:835-836` |

没有 `health`、没有 `infection`、没有 `age`（年龄住在 `Society::lives`，`aging_system` 读它）。`life_cycle_system` 的文件头把这条明确写成设计选择而不是疏漏：`crates/world-sim/src/systems/life_cycle_system.rs:8-19`（"It does not give a being an age, a health bar or a mood… adding them would change the postcard layout of every snapshot"）。

**死亡由谁写：文档说一个，代码是四个。**

唯一通路是 `Mutation::SetBeingAlive { id, value }`（`crates/world-sim/src/change.rs:52-56`），落点在 `applier` 的 `being.alive = *value`（`crates/world-sim/src/applier.rs:1709`）。

仓里有两处**声称只有一个写者**：

- `crates/world-sim/src/systems/mod.rs:151-152`：「`NeedsSystem` 把 `Being::alive` 置为 false，本 crate 中没有任何其他东西写这个标志」；
- `crates/world-sim/src/state.rs:680-682`：「`needs_system` owns that write; no other system may kill a being」。

**实测（本次 grep + 逐点读上下文）是四处生产代码在写**：

| 写者 | 场景 | 证据 |
|---|---|---|
| `needs_system` | 饥饿到顶 | `crates/world-sim/src/systems/needs_system.rs:191-195` |
| `aging_system` | 寿终 | `crates/world-sim/src/systems/aging_system.rs:125-128` |
| `war_system` | 战死 | `crates/world-sim/src/systems/war_system.rs:339-342`（`crates/world-sim/src/military/war.rs:30-34` 有说明） |
| `exploration_system` | 探洞身亡 | `crates/world-sim/src/systems/exploration_system.rs:335-338`（该文件 `:8-12` 自称"ordinary death"） |

另有系统**明确拒绝**写这个标志：`nature_life_system`（`crates/world-sim/src/systems/nature_life_system.rs:38-41`，灾害/瘟疫不杀人，只记事件，偏差写进 job 的 `verification.md`）、`population_system`（`crates/world-sim/src/systems/population_system.rs:654-659` 用断言守住）。

> **对 R7a 的意义**：SEIR 若要「感染致死」，会变成第五个写者。这不是不能做，但必须先决定一件事——**它算不算对 `alive` 的合法写者**。若走 facts-only，SEIR 根本不碰 `alive`，感染死亡只能作为一条 `seir.died` 事实存在，与 `being.died` 是两条不同的记录，`chronicle_system` 的 `deaths` 计数不会把它算进去（`crates/world-sim/src/systems/chronicle_system.rs:40-44`：死亡数只从 `being.died` 事件数取）。这是路线 A 的第一个可见代价。

**死亡事实的生产不对称**：`being.died` 目前只有 `needs_system` 一个生产者（`crates/world-sim/src/systems/chronicle_system.rs:79-83` 的注释如此声明），但上面三个额外写者是否都补发了 `being.died`，本文未逐点核对（见 §6）。

### 1.2 已有的 facts-only 系统，以及它们的模式

仓里至少四套「只写事件、不加状态字段」的样板，模式高度一致：

| 系统 | 写什么 | 状态怎么来 | 证据 |
|---|---|---|---|
| `life_cycle_system`（id 22） | 教育/创伤/疾病/就医/死亡级联，6 类 `life.*` 事件 | 全部从日志折叠，窗口 12 年 | `crates/world-sim/src/systems/life_cycle_system.rs:1-43`、`crates/world-sim/src/life.rs:49-166` |
| `nature` 层（瘟疫与灾害） | `nature.plague.start/recovered`、`nature.disaster.*` | 折叠最近 512 条事件 | `crates/world-sim/src/nature/hazard.rs:373-408`、`crates/world-sim/src/nature/mod.rs:47-52` |
| `contact_system`（id 5） | `being.contact` | 不折叠，只有当 tick 读者 | `crates/world-sim/src/systems/contact_system.rs:1-46` |
| `chronicle_system`（id 16） | 每 tick 一条 `narrative.tick_digest` | 摘要本身 | `crates/world-sim/src/systems/chronicle_system.rs:1-47` |

**这个模式被写成了明文规矩**，`crates/world-sim/src/nature/mod.rs:4-30` 一段话就是模板：

> 自然层"deliberately *state-light*: nothing here adds a field to `WorldState`, so the snapshot schema version does not move"，只保留两类事实——状态里已经站着的值、以及日志里的历史；派生量"is folded from that log on every read"；折叠只扫最新 `EVENT_SCAN_WINDOW` 条，"a nature fact older than the window is treated as aged out"（`nature/mod.rs:22-24`）。

**逐条固定的取值上限**也是这个模式的一部分：`life.rs:130-141` 的 `MAX_EDUCATION_PER_TICK = 2` … `MAX_CASCADE_PER_TICK = 2`，`contact_system.rs:32` 的 `MAX_CONTACT_PAIRS_PER_TICK = 4`。**每个 facts-only 系统都必须有一个 per-tick 上限**，否则日志量随时间线性爆掉。

**日志不是无限的，这是 SEIR 最关键的一条现状**（后果见 §2.1 末段）：

- 保留策略按 kind 分级，表默认 `Durable`（`crates/world-sim/src/retention.rs:103-121`）；只有 `being.contact` 与 `narrative.tick_digest` 是 `Derived`（同 `:114-116`）。
- `DERIVED_KEEP = 1000`（`retention.rs:70`）、`DURABLE_KEEP = 2000`（`retention.rs:80`）；超过 2000 的持久事件被写进归档文件并从实时日志移走（`retention.rs:41-55`）。
- **归档没有读者**：`crates/world-sim/src/nature/` 下 `archive` 零命中；`hazard.rs:380-382` 只扫 `state.narrative.events`。

### 1.3 生态侧现状：47 个物种模板、生物量账到底长什么样

**47 个模板**在内容包里，不在代码里：`assets/content/templates/species.json` 共 1 134 行，`"id":` 命中 **47** 次（本次实测）。每个模板字段见该文件 `:4-26`（`habitat_tags`、`trophic_level`、`size_grams`、`life_span_years`、`offspring_per_year`、`weight` 等），解析在 `crates/world-content/src/pack.rs:181`，`species_templates()` 在 `pack.rs:334-338`。

**运行态只有三样，没有任何个体/种群结构：**

```
Ecology { species_count: u32, species: Vec<SpeciesRecord>, biomass: BTreeMap<EntityId, Grams> }
SpeciesRecord { id, name, trophic_code }   // 只有三个字段
```

证据：`crates/world-sim/src/state.rs:338-358`。

三条必须点明的结构事实：

1. **`biomass` 是按「物种」存的全局账，不是按「地点/斑点」存的**（`state.rs:346` 的键是 species id）。所以「某斑块的物种丰度」这个概念在本仓**根本不存在**。
2. `SpeciesRecord` 没有个体、没有年龄结构、没有数量——只有营养级（`state.rs:356-357`）。生态模块自己写明「A habitat is a property of the species, not of the individual」（`crates/world-sim/src/nature/ecology.rs:10-12`）。
3. 「个体」是采样视图，不写回种群账（同 `:10-12`）；`crates/world-sim/src/nature/individuals.rs:103-121` 只是按 `habitat()` 取一个区域来做观察。

**`habitat` 是一个派生函数，不是空间单元**：

```
habitat(state, species) = regions.keys().nth(species.counter() % regions.len())
```

证据：`crates/world-sim/src/nature/ecology.rs:162-176`，注释直说 "The habitat is derived, not stored"。也就是说：一个物种的「生境」由它的 id 取模决定，**没有面积、没有质量、没有连通性**。

> 注记：`crates/world-gen/**` 由 R2 并行改写中。本文对该 crate 只读了两处（`crates/world-gen/src/layers/civilization.rs:299,368` 的 `carrying_capacity`、`crates/world-gen/src/layers/biosphere.rs` 的 `habitat_tags` 规则），均为函数签名与常量表，不涉及 R2 正在动的种子链段落；若 R2 之后改了这两处，以彼时为准。

### 1.4 生境相关的全仓检索结果

| 关键词 | `crates/`（`*.rs`）命中 | 说明 |
|---|---|---|
| `habitat` | 167 处 / 14 文件 | 绝大多数是**物种标签**：`habitat_tags`（内容模型 `crates/world-content/src/model.rs:272,421-427`）、生成侧气候适配打分（`crates/world-gen/src/layers/biosphere.rs:70-91`）、派生 `habitat()` 函数（`crates/world-sim/src/nature/ecology.rs:169`）。**没有一处是"生境斑块"这一空间实体。** |
| `patch` | 10 处 / 6 文件 | 全部是 `world-store` 的补丁编解码与 `agent-runtime` 的依赖测试，与生态无关。**生态意义上的 patch 全仓零命中。** |
| `carrying_capacity` | 4 处 / 3 文件 | 生成侧算人口上限（`crates/world-gen/src/layers/civilization.rs:299,368`）、一条测试名（`crates/world-sim/src/systems/population_system.rs:583`）。运行态的叫 `food_capacity`（`state.rs:308,333`）。 |
| `connectivity` | **全仓零命中**（`crates/`、`tools/`、`tests/` 的 `*.rs`） | 连通性完全没有。 |
| `area_m2` / `area_km2` / `habitat_area` | **全仓零命中** | 没有任何面积量纲字段。虽然 `AGENTS.md` §3.1 要求"新增物理量必须有显式单位"，但生态侧现在连面积字段都没有。 |

**现成的、可当作「面积代理」的东西只有一个**：区域的 `food_capacity`（克），由地形查表得出 `TERRAIN_CAPACITY_GRAMS = [800, 1000, 700, 300, 400, 200]`（`crates/world-sim/src/nature/geography.rs:243-261`），再乘环境健康度（`:263-275`）。这**不是面积**，是每日食物克数；拿它当 A 会引入 §4.2 要防的那种自证。

---

## 2. SEIR 的三条路线

先摆出三条路线共用的地基事实：**`Mutation` 有 54 个变体，没有任何健康/感染变体**（枚举从 `crates/world-sim/src/change.rs:30` 开始，54 个变体散在 `:32-617`）；`Being` 只有 `hunger/energy/alive`（§1.1）。所以三条路线的差别不是"接哪个字段"，而是"新事实住在哪儿"。

### 2.1 路线 A：纯 facts-only

**内容**：新增 4 类事件 `seir.exposed` / `seir.infectious` / `seir.recovered` / `seir.died`，全部 `Retention::Durable`。状态靠扫日志折叠，折叠函数放在 `crates/world-sim/src/seir.rs`（对应 `crates/world-sim/src/life.rs` 的位置）。一个新系统（建议 id 52，`Stage::ResolveDomains`，`StateLens::Society` 读 + `StateLens::Narrative` 写）每 tick 决定谁被感染。

**要不要升 `SchemaVersion`**：**不要**。这正是 `nature` 层与 `life` 层共用的话术：`crates/world-sim/src/nature/mod.rs:4-6`（"nothing here adds a field to `WorldState`, so the snapshot schema version does not move"）、`crates/world-sim/src/systems/life_cycle_system.rs:8-11`。

**四条评价**：

| 维度 | 判定 | 依据 |
|---|---|---|
| 能不能重放 | **能，且是天然可重放**。所有事实进 `Narrative::events`，进 `state_hash`；随机全靠 `cx.rng.stream(entity, Purpose)` | `crates/world-sim/src/nature/mod.rs:26-30`；`crates/world-rng/src/purpose.rs:29-70` |
| 能不能被 `worldctl explain` 追因果 | **不能，因为 `worldctl explain` 根本不存在** | `grep explain tools/dev/worldctl/src` 零命中；`crates/world-sim/src/change.rs` 的 `caused_by` 全仓只有 1 个写入点（`jobs/r5-semantic-replay/analysis.md:40`、`crates/world-sim/src/proposal.rs` 的 `with_caused_by`） |
| 1,000 being 开销 | **取决于 per-tick 上限**。照 `life.rs` 的上限（每类每 tick ≤2）、`contact_system`（≤4）做，就会是每天几十条事件，不是每人一条 | `crates/world-sim/src/life.rs:130-141`、`crates/world-sim/src/systems/contact_system.rs:32` |
| 对既有 48 个系统的影响面 | **零代码改动**，但**新增一个系统就要动 5 个地方**（见 §2.4） | `crates/world-sim/src/systems/mod.rs:273`（`ALL_META: [...; 48]`）、`:412`（断言 48）、`:349-398`（构造列表）、`tools/dev/worldctl/src/census.rs:988-990`、`crates/world-sim/src/retention.rs:110-127` |

**A 的致命缺陷（必须写进契约）**：纯 A 的折叠会"忘事"。

- 系统只能读 `state.narrative.events`（实时段）。`crates/world-sim/src/nature/hazard.rs:380-382` 就是这样扫的。
- 超过 `DURABLE_KEEP = 2000` 的持久事件会被搬进归档文件（`crates/world-sim/src/retention.rs:80`、`crates/world-sim/src/session.rs:1049-1064`）。
- **归档在 `world-sim` 与 `app-api` 里没有任何读取者**（`grep ArchiveFile|read_all|load_verified` 在这两个 crate 零命中；`crates/world-sim/src/nature/` 下 `archive` 也零命中）。`life.rs` 同样是固定窗口（12 年，`life.rs:73-80`），不读归档。
- 于是：一次跨百日的流行发几千条转移事件，越过 2000 之后早期事件被归档，折叠会认为"这些人从来没病过"，然后可能二次感染。这不是精度问题，是**语义错误**。

`nature` 层已经把这个毛病写成已知偏差（`nature/mod.rs:22-24`："bound is a documented deviation"），但对灾害它可以接受（灾害只有启停两条事件）；对 SEIR 不可接受。

### 2.2 路线 B：逐 being 健康字段

**内容**：`Being` 加 `health: BasisPoints`（或 `infection_state: u8` + `since: Tick`），`Mutation` 加 `SetBeingHealth`。

**要不要升 `SchemaVersion`**：**要**。`Being` 在快照里；`STATE_SCHEMA_VERSION = SchemaVersion::CURRENT.get()`（`crates/world-sim/src/state.rs:89`），当前 `CURRENT = 22`（`crates/world-domain/src/version.rs:108`）。postcard 是位置编码，`docs/05-domain-runtime-contracts.md:375`：老字节在新布局下"不会报错，会解成貌似合法但错位的值"；`MIN_SUPPORTED_STATE_SCHEMA_VERSION = STATE_SCHEMA_VERSION`（`state.rs:98`）意味着旧快照一律拒绝，没有迁移器。

**代价是 98 个构造点**：`Being` 字面量里的 `alive:` 字段在 `crates/` 命中 **98** 处（76 个文件），`tests/` 另 2 处。加一个必填字段就要全部改一遍。这是本仓反复拒绝走这条路的直接原因（`life_cycle_system.rs:8-11` 的措辞就是"adding them would change the postcard layout of every snapshot"）。

| 维度 | 判定 |
|---|---|
| 重放 | 能（状态进 hash） |
| `worldctl explain` | 仍不能——`explain` 不存在，且状态字段没有因果链 |
| 1,000 being 开销 | 每个 being 多 5–9 字节状态；每 tick 全表扫一遍改 health，与 `needs_system` 同阶（`needs_system.rs:151` 已是 O(beings)），在 1,000 being / 2.4–4.1 ms per tick 的盘子里可忽略（`docs/10-performance-budgets-and-transport.md:118-121`） |
| 影响面 | 98 个构造点 + 快照拒绝旧存档 + 所有 `schema_version` 相关测试 |

**即时查询能力是它唯一真正的优势**：`WorldOverviewRow` 能直接加 `infected: u32`（`crates/world-sim/src/projection.rs:101-116` 现在只有 `alive_beings`）。

### 2.3 路线 C：聚合 compartment

**内容**：新增 `WorldState` 段 `Epidemic { schema_version, compartments: BTreeMap<EntityId /*location*/, Compartment { s, e, i, r }> }`。每 tick 写一次计数。

**要不要升 `SchemaVersion`**：**要**，且是加整段（`WorldState` 有新字段），比 B 更重——B 是加字段，C 是加段 + 加 `StateLens`。

| 维度 | 判定 |
|---|---|
| 重放 | 能，但**计数是无来源的推导值**：从 S/E/I/R 反推不出"谁病了"，与 `AGENTS.md` §3.1「新增数据必须带 `Provenance`」冲突 |
| `worldctl explain` | 仍不能 |
| 1,000 being 开销 | 最低（每地点 4 个整数） |
| 影响面 | 新状态段 + 快照版本 + 投影 + 所有 golden |

**C 的根本问题不是性能，是它答不了本仓真正要问的问题**：`docs/13:100` 把 E7 的缺口写成「无家庭/户、SEIR、医疗资源、接触网络」——**接触网络**是一等公民。聚合 compartment 恰恰把接触网络抹掉了；而 `contact_system` 已经在写 `being.contact` 事件（`crates/world-sim/src/systems/contact_system.rs:29`），A 可以直接站在它上面，C 不能。

### 2.4 对比与推荐

| 维度 | A 纯 facts-only | B 逐 being 字段 | C 聚合 compartment |
|---|---|---|---|
| 升 `SchemaVersion` | 否 | 是（22→23） | 是（22→23，加段） |
| 重放 | 能 | 能 | 能（但计数不可溯源） |
| `worldctl explain` 追因果 | 不能（`explain` 全仓不存在） | 不能 | 不能 |
| 1,000 being 每 tick 增量 | 受 per-tick 上限约束，可做到 ≤ `life` 同阶 | O(beings) 全表扫，同 `needs_system` | 近似 0 |
| 对 48 系统的影响 | 0 行代码改动 + 5 处装配点 | 98 个构造点 | 新段 + 投影 + golden |
| 能否利用已有 `being.contact` | **能** | 能 | 不能 |
| 即时查询"现在多少人感染" | **不能**（见下） | 能 | 能 |

**推荐：A，但必须是 A′——「事件 + 周期性分舱快照事件」。**

A′ 的实质是：转移事件照发（`seir.exposed/infectious/recovered/died`），**外加每天一条 `seir.census` 事件**，payload 是 `day(8) ‖ location(16) ‖ s(4) ‖ e(4) ‖ i(4) ‖ r(4)`，由折叠结果算出、写进日志。这样：

1. 折叠只需要读**最近一条 census** + 之后没被归档的转移事件，窗口问题从「必须记住全部历史」降级为「必须记住一天」；
2. "现在多少人感染"变成"读最近一条 census"，不需要新状态字段，也不需要 `SchemaVersion`；
3. `seir.census` 是 `Derived` 类（照 `retention.rs:110-121` 加一行），一天一条，1,000 tick ≈ 42 天 ≈ 42 条，对 `DERIVED_KEEP = 1000` 完全无压力。

**分布式的代价（必须写进 contract）**：

- 不升 schema 的代价是**没有任何状态字段能直接回答"现在多少人感染"**——只能读最近一条 `seir.census`，粒度是**一天**，不是 tick。想要 tick 级就得升版走 B。
- `WorldOverviewRow`（`crates/world-sim/src/projection.rs:101-116`）、`BeingRow`（`:119-133`）都读状态，**不会**自动多出感染字段；要显示就得让投影去读日志，那是 `app-api` 的新活。
- 感染死亡**不写 `Being::alive`**（除非另行决定，见 §1.1），所以 `chronicle_system` 的 `deaths` 计数（`crates/world-sim/src/systems/chronicle_system.rs:155-160`）不含它，`tests/population/baseline.json` 的 `deaths` 也不含它。
- `seir.*` 是新的 `KindId`，长度与字符集受 `KindId::MAX_LEN = 64` 与 `[a-z0-9._]` 限制（`crates/world-domain/src/envelope.rs:184-258`），`seir.exposed` 合规。

**新增一个系统的装配点（A 与 A′ 都要做，共 6 处，少一处就红）**：

> **R7a 实现后的订正（本表原写 5 处，漏了第 6 处）**：加一个系统不仅改 5 个注册点，还会
> 改变 `ResolveDomains` 的镜头冲突集，而那张表在 `crates/world-sim/tests/registry_validation.rs`
> 里被逐条钉死（原 888 条，R7a 之后 924 条）。**照旧表做的人会在 `cargo test -p world-sim`
> 时撞上 `the_shipped_registry_pins_its_exact_conflict_set` 才知道，等于一次返工。**

| # | 位置 | 改什么 |
|---|---|---|
| 1 | `crates/world-sim/src/systems/mod.rs:273` | `ALL_META: [SystemMetaDescriptor; 48]` → 49 |
| 2 | 同上 `:349-398` | 往 `vec![...]` 里加 `Box::new(SeirSystem::new())` |
| 3 | 同上 `:412` | `assert_eq!(registry.len(), 48)` → 49 |
| 4 | `tools/dev/worldctl/src/census.rs:988-990` | `ABSENT_SYSTEM_IDS` 加新 id，否则 `the_census_registry_is_the_shipped_batch_minus_this_list`（`census.rs:1247`）直接红 |
| 5 | `crates/world-sim/src/retention.rs:110-121` | 若 `seir.census` 定为 `Derived`，加表项并同步 `derived_kinds()`（`:125-127`）**以及 `derived_kind()` 那个 `match`（`:181-187`）**——两处不一致会让 `plan` 与 `retention_of` 分叉 |
| 6 | `crates/world-sim/tests/registry_validation.rs` | **冲突集重钉**：`the_shipped_registry_pins_its_exact_conflict_set` 逐条钉死 `parallel_conflicts()` 的结果（R7a 前 888 条，R7a 后 **924** 条），同文件 `registry.len()` 断言也要 48→49。重钉方式：临时加一句 `println!("{:?}", conflicts)` 导出，**不要**留环境变量开关——`world-sim` 在 `docs/dependency-rules.json` 里声明了 `io_free: true`，读环境变量会被 `boundary-check` 判 deterministic-io 违规 |

---

## 3. 真实流行病学参照

`docs/13:321` 与 `docs/14:254` 的出口写的是「SEIR 参数与真实流行病学参照对齐（**至少一个参照**）」，`docs/14:257` 还要求「SEIR 校准报告」。这一节回答：仓里现在有什么、缺什么、外部拿什么当参照。

### 3.1 本仓现有的传染病相关常数

**先给结论：仓里没有任何真实流行病学参照，只有 6 个拍出来的常数，其中 3 个定义了从未被引用。**

`grep -E "infect|epidemic|serial_interval|incubation|R0"` 在 `crates/`（`*.rs`）命中 **1 处**，且只是一行注释：`crates/world-sim/src/nature/hazard.rs:141`（"The chance an exposed being is infected, in basis points"）。**`epidemic`、`serial_interval`、`incubation`、`R0` 全仓零命中。**

现有瘟疫常数（`crates/world-sim/src/nature/hazard.rs:135-151`）：

| 常数 | 值 | 语义 | 被引用次数 |
|---|---|---|---|
| `PLAGUE_DURATION_DAYS` | 6 | 一场瘟疫持续天数 | 3（`nature_life_system.rs:326,355` + 定义处） |
| `PLAGUE_BASE_TRIGGER_BP` | 1 500 | 某日爆发的基准概率 | 2（定义处 + `hazard.rs:418` 实引用） |
| `PLAGUE_INFECTION_BP` | 2 500 | 暴露者被感染的概率 | **1，仅定义处** |
| `PLAGUE_SPREAD_BP` | 1 200 | 向邻区扩散概率 | **1，仅定义处** |
| `PLAGUE_DEATH_MULTIPLIER_BP` | 2 500 | 死亡概率乘数 | **1，仅定义处** |
| `PLAGUE_DENSITY_THRESHOLD` | 20 | 低于此人数不能爆发 | 5（定义处 + `hazard.rs:415` + 三个测试断言 `:632,633,635`） |

三个未被引用的常数是 §1.2 那套「facts-only 瘟疫」的半成品：机制只做到**启停**，感染/扩散/致死三个环节从未接线。`nature_life_system.rs:346` 把 `plague_trigger_bp` 返回的 `_victims` 直接丢掉，`:38-41` 的文件头也明说这一层**不杀人**。

另有 `crates/world-sim/src/life.rs` 的一组健康常数（`ILLNESS_PROBABILITY_BP = 3_000`、`ILLNESS_MIN_DURATION_DAYS = 60`、`ILLNESS_SELF_HEAL_BP = 1_000`、`MEDICAL_FAIL_BASE_BP = 6_000` 等，`life.rs:101-125`），但它是**个体疾病**，不是人传人，没有传染率、没有潜伏期。**不能拿它冒充 SEIR 参照。**

### 3.2 SEIR 必须的参数，以及它们的量级

一个最小可校准 SEIR 需要 5 个量。下表把「必须性」和「量级」分开写：

| 参数 | 为什么必须 | 量级（有据的） | 依据 |
|---|---|---|---|
| 基本传染数 `R0` | `beta` 与 `gamma` 的比值必须能对上真实疾病，否则整套动力学只是任意参数 | 季节性流感 **1.3（区间 1.2–1.4）** | Chowell/Miller/Viboud 2008, *Epidemiol Infect* 136:852–64，经 Wikipedia R0 条目表格转述 |
| | | 麻疹 **12–18** | Guerra et al. 2017, *Lancet Infect Dis* 17:e420–e428（系统综述），同上转述 |
| 潜伏期（E→I） | 决定 E 舱停留时长，是 SEIR 区别于 SIR 的唯一理由 | 流感 **1–3 天** | Wikipedia *Incubation period* 条目引 CDC 流感页 |
| 传染期（I→R） | 决定 `gamma`；本仓一天默认 24 tick（`crates/world-sim/src/state.rs:122` 的 `DEFAULT_DAY_LENGTH_TICKS = 24`），要能换算 | 流感按 `R0=1.3`、潜伏 1–3 天反推，传染期约 **2–4 天** | 由前两项推得，**不是引用值** |
| 病死率 CFR | 决定 `seir.died` 的量级，也是唯一能对着历史数据检查的量 | 1918 流感 **>2.5%**；1957–58 与 1968–69 流感 **≈0.2%** | Wikipedia *Case fatality rate* 条目引 WHO A64/10 报告第 37 页 |
| 接触率 / 有效接触数 | 把 `R0` 摊到「每个感染者每天接触几个人」；本仓已有 `being.contact` 事件可当代理 | **无权威值可直接套用**——它依赖人群结构 | 见下 |

**关键提醒（必须写进 contract）**：上面 5 个量里，前 4 个能引文献，**第 5 个不能**。`R0 = beta * S / gamma` 的 `beta` 是「单位时间有效接触率」，它在本仓必须由 `contact_system` 的接触对密度决定（`crates/world-sim/src/systems/contact_system.rs:32` 每 tick 最多 4 对）。**所以校准的正确姿势不是「把 beta 设成文献值」，而是「给定接触结构，调 beta 使模拟的 R0 落在文献区间」。** 这一步就是 `docs/14:257` 要的「SEIR 校准报告」的实质内容。

### 3.3 可引用的权威数据源

**我能确认存在的（读到了页面原文，非二手记忆）：**

- Wikipedia *Basic reproduction number* 的 "Sample values" 表，逐行带一手期刊引用（麻疹 12–18 引 Guerra 2017 系统综述；季节性流感 1.3 [1.2, 1.4] 引 Chowell 2008；COVID-19、百日咳、水痘、腮腺炎、风疹、结核、埃博拉均有行）。
- Wikipedia *Incubation period* 的疾病-潜伏期表（流感 1–3 天，标 CDC 出处）。
- Wikipedia *Serial interval*：COVID-19 的 serial interval 为 4–8 天，引 Park et al. 2020 *J Clin Med* 9(4):967 系统综述。
- Wikipedia *Case fatality rate* 的 Examples 段：1918 流感 CFR >2.5%，1957–58 / 1968–69 流感 ≈0.2%，引 WHO A64/10 报告 p.37 与 Taubenberger & Morens 2006。

**必须声明的限制**：以上全部是**经 Wikipedia 转述的二手引用**。我**没有**打开过 Chowell 2008、Guerra 2017、WHO A64/10 的原文 PDF 去核对数字。写 contract 时若要声称"对齐真实参照"，**必须由实现者去核实一手来源**，否则只能写"对齐到一个公开转述值"，D 级判定按 `AGENTS.md` §2 不得因此升 D3。

另外：`web_search` 在本会话不可用（provider 返回 HTTP 402），所以本文的外部参照全部来自直接 `web_fetch` 的 Wikipedia raw 页面，覆盖面有限。**我没能核实任何 CDC/WHO 的一手页面正文。**

---

## 4. 生境斑块

### 4.1 `S = cA^z` 在本仓能不能落地

**现在不能，缺口是硬的两条：**

1. **没有面积 A。** `area_m2` / `area_km2` / `habitat_area` 全仓零命中（§1.4）。最接近的量是区域 `food_capacity`（克/日，`crates/world-sim/src/nature/geography.rs:243-261` 的地形查表 `[800,1000,700,300,400,200]`），但它是**每日食物克数**，不是面积。拿它当 A 就等于把「容量」和「面积」当成同一个量，`S = cA^z` 立刻退化成同义反复。
2. **没有「某斑点里有多少物种」。** `Ecology::biomass` 的键是 **species id**（`crates/world-sim/src/state.rs:345-346`），`habitat()` 是把 species 取模映射到一个 region 的派生函数（`crates/world-sim/src/nature/ecology.rs:162-176`），**不是存储的空间单元**。所以"斑点的物种数 S"无处可读。

**要落地，必须先加状态，也就是必须升 `SchemaVersion`**（`Ecology` 或新段；`STATE_SCHEMA_VERSION` 由 `crates/world-sim/src/state.rs:89` 定义，当前 22）。

关于公式本身的两个事实（都读到原文）：

- 幂律 `S = cA^z` 的 `z` 是 **log-log 空间的斜率**，`c` 是「面积取一个单位时的物种数」，**依赖面积单位**（Wikipedia *Species–area relationship* 原文："`c` is a constant which depends on the unit used for area measurement"）。这意味着：**换单位就换 `c`**，所以 `c` 不能跨世界比较，只有 `z` 可比。
- 同一页面还记了一条对设计有用的警告：一直以来的假设是「岛屿型（离散生境）的斜率比大陆型陡」，但 2006 年对近 700 条 SAR 的元分析发现**岛屿型斜率反而更低**。**所以不要预设 `z` 的取值方向，它必须是拟合出来的、可被证伪的量。**

### 4.2 「生境变化能解释物种丰度」需要一个什么样的判据

`docs/13:321` 的措辞是「生境变化**能解释**物种丰度」。这句话如果不加约束，最省事的实现就是「改面积 → 数字跟着变」，那是自证。**能算数的判据至少要满足下面四条，缺一条就不算：**

1. **`A` 的变动必须来自与物种数无关的独立原因。** 允许的原因只有地形、环境退化度这类**已经存在且不被 SEIR/生态回写**的量（`crates/world-sim/src/nature/geography.rs:268-275` 的 `derived_capacity` 就是一个现成的独立因）。**禁止**为了拟合而调参让 S 好看。
2. **`z` 必须事先登记，事后只能落在预先声明的区间里。** 做法：先在 contract 里写死「预期 `z ∈ [z_lo, z_hi]`」以及这个区间的文献出处，再跑；跑出来不在区间就是**负结果**，照实记录，不许回头改区间。
3. **必须有留出集（held-out）。** 用一部分斑点的 (A, S) 拟合 (c, z)，在另一部分斑点上预测 S 并报误差。只用全部数据拟合再宣称"解释得好"不算。
4. **必须有阴性对照。** 至少一组「面积相同但连通性不同」的斑点对：若模型里没有连通性，两组 S 的差异必须能被面积解释掉；若加了连通性，差异必须显著大于面积能解释的部分。**这条是把"生境斑块"和"只有面积"区分开的唯一办法。**

判据的落地形式建议写成一句可执行的话：*给定 N 个斑点，用其中一半拟合 `S = cA^z`，在另一半上报告预测误差与 `z` 的置信区间；同时报告一组同面积异连通性斑点的 S 差值。`z` 落在预登记区间内、留出集误差低于 contract 声明的阈值、且连通性对照组给出可解释的方向，才算"解释"。*

### 4.3 与 R2 种子链的依赖

**SEIR：不依赖种子链。** 感染动力学只消费「谁在哪、谁和谁接触」，这两样都由 `Society::beings`（`state.rs:675-686`）与 `contact_system` 提供，不需要任何新的 seed 层。SEIR 的随机性走 `cx.rng.stream(entity, Purpose)`（`crates/world-sim/src/nature/mod.rs:26-30`），用的是既有的 `Purpose` 枚举（`crates/world-rng/src/purpose.rs:29-70`，现有 20 个，SEIR 可复用 `Population = 6` 或 `Event = 17`，**不必新增 `Purpose` 变体**——这很重要，因为新增变体会动 RNG 键空间）。

**生境斑块：依赖 R2，且是硬依赖。** 理由：斑点的身份、数量、面积都要么来自生成层（region / location），要么来自新增状态。而 `jobs/r2-seed-chain/design.md:12-14` 已经写明，R2 要把 L0–L6 从根 seed 拆到父 seed 上，那一步「会让 33 个世界的内容**真的变**，金样 234 行里 66 行要重钉」。**在 R2 落定之前钉任何斑点清单或面积数字，都会在 R2 之后全部作废。** 所以 §4.2 的判据可以现在写，**数字必须等 R2 之后测**。

---

## 5. 与其它批次的冲突

### 5.1 `tests/population/baseline.json` 的影响面

**先纠正一个流传中的判断：baseline 并不直接断言事件条数。** `violations()` 逐项比较的是 `trade / locations / tick / identity / alive / births / deaths / deaths_by_location / grain_by_location / shipped / delivered / burned / levy` 外加 frontier 与 settlement 两组结构断言（`tests/population/src/lib.rs:347-455`）。**没有任何一项是"事件总数"或 `events_by_kind`**——那两个字段确实存在于报告里（`tools/dev/worldctl/src/census.rs:250-286`），但基线不拿它当门。所以「新系统写事件 → `narrative.events` 变 → 基线必红」这个推理链**在世界的这一层不成立**。

**但基线仍会红，原因换成了三个更硬的：**

1. **新系统一旦进 census 注册表，整场跑的数字全变。** census 的注册表是「出货集减去 `ABSENT_SYSTEM_IDS`」（`tools/dev/worldctl/src/census.rs:988-990, 1032-1048`），而 `ABSENT_SYSTEM_IDS` 现在只登记了 22–37。**新系统 id 若不登记，它就会自动进入基线跑**，`alive/births/deaths` 全部漂移。反过来，`the_census_registry_is_the_shipped_batch_minus_this_list`（`census.rs:1247`）会在你**忘了登记**时直接红——这是设计好的护栏，不是意外。
2. **只要 SEIR 杀一个人，`alive`/`deaths` 就动。** 容差是 `alive_percent = 2`（±14 人）、`deaths_percent = 2.5`（`tests/population/baseline.json:12-18`）。1,000 tick 里多死 15 人就越界。
3. **`state_hash` 必然变。** 基线把它打印出来但**不作硬门**（`tests/population/src/lib.rs:29-33` 明确写了这一点），所以 hash 变不红；但 `two_runs_of_the_same_seed_are_bit_identical`（`tests/population/tests/baseline.rs:67-93`）要求**两次运行互相一致**，这个必须保住。

**影响面判断（可执行）**：

| 情形 | baseline.json 要不要改 |
|---|---|
| SEIR 只发事件、不改生死、不进 census 注册表 | **不用改**，但也测不到——它没被跑 |
| SEIR 只发事件、不改生死、**进** census 注册表 | `alive/births/deaths` 大概率不动（`DURABLE_KEEP` 归档只影响日志，不影响人口），但**必须实测确认**；若动了就按 `tests/population/src/lib.rs:128-131` 的提示在同一 commit 里改基线并写明哪条设计决定推的 |
| SEIR 致死（写 `Being::alive`） | **必改**，且要重测 `deaths_by_location` 与 frontier 结构断言 |
| 生境斑块（升版、改 `Ecology`） | **必改**，且 golden 可能要重钉 |

### 5.2 与 R5a（`caused_by` 贯通）抢哪些文件

R5a 的范围是「校准数据版本语义冻结、`caused_by` 贯通、归档 v3、`worldctl explain` 骨架」（`docs/13:304`）。它与 SEIR 的交叉点：

| 文件 | R5a 要动什么 | SEIR 要动什么 | 冲突等级 |
|---|---|---|---|
| `crates/world-sim/src/change.rs` | `EventDraft` 的 `caused_by` 默认值与写入 API（现默认 `None`，全仓仅 1 个写入点） | 新增 4–5 个 `seir.*` 事件构造点 | **高**：两边都改这个文件的 `EventDraft` 部分 |
| `crates/world-sim/src/retention.rs` | 若新增事件 kind 需分类 | `seir.census` 要登记为 `Derived`（表在 `:110-121`） | **中**：同一张表 |
| `crates/world-store/src/archive.rs` | 归档 v3，补 `caused_by` 字段 | A′ 方案**刻意不读归档**，理想情况下零接触 | **低**（这是 A′ 相对纯 A 的又一个好处） |
| `crates/world-sim/src/systems/mod.rs` | 可能不动 | 必动（`ALL_META` 长度、构造列表） | **中**：仅当 R5a 也加系统 |
| `tools/dev/worldctl/src/**` | `explain` 骨架 | 若要让 SEIR 可解释，需要读 `seir.*` | **高**：同一目录 |

**建议的隔离办法**：SEIR 的系统与折叠函数全部放进新文件 `crates/world-sim/src/seir.rs` + `crates/world-sim/src/systems/seir_system.rs`，**对 `change.rs` 只做「加事件 kind 常量 + 加构造点」，不动 `EventDraft` 的结构**。这样 R5a 改 `caused_by` 默认值时与 SEIR 只在同一文件的**不同函数**上相遇。

### 5.3 与 R6（供水网、1,000 智能体）的重叠

| 重叠点 | 性质 | 证据 |
|---|---|---|
| **升版排队** | R6「接供水网自己也要升版」（`docs/13:299` 原文），R5b 也要；生境斑块也要。**三次「旧快照一律拒绝」若各升一次，代价是三轮** | `docs/13:299`；`crates/world-sim/src/state.rs:98` |
| `tests/population/baseline.json` | R6 明确拥有它（`docs/14:243` 允许改 `tests/population/**`），SEIR 若也要改就是同一文件两主 | `docs/14:243` |
| `tools/dev/worldctl/src/census.rs` | R6 要测 1,000 活人 + 水网，必然改 census 的场景与断言；SEIR 要在 `ABSENT_SYSTEM_IDS` 登记新系统 | `tools/dev/worldctl/src/census.rs:988-990` |
| **性能预算** | `docs/10` 的 P99 ≤40 ms / 1,000 being 每 tick 2.4–4.1 ms（`docs/10-performance-budgets-and-transport.md:86-98, 118-121`）。R6 的供水网会吃掉大部分余量，SEIR 的每 tick 增量必须**在这个盘子里**，不能假设能扩预算 | 同左 |
| **功能重叠** | 无。R6 是水/钱/货三账，SEIR 是健康；医疗容量（`docs/14:254`）与 R6 的「用户节点」有语义邻接但不同账 | — |

**结论**：SEIR 与 R6 **不抢功能，抢的是三个共享文件和一次升版窗口**。若 R6 也决定升版，生境斑块应**搭同一次升版的车**，而不是自己再升一次。

---

## 6. 拿不准的 / 不敢断言的

按「查不到就明写」处理，以下都是本次**没有查清**的：

1. **额外三个 `SetBeingAlive` 写者是否都补发了 `being.died` 事件。** `aging_system` 的注释说它发（`crates/world-sim/src/systems/aging_system.rs:8`），`war_system` 与 `exploration_system` 的注释也这么说（`crates/world-sim/src/military/war.rs:30-34`、`exploration_system.rs:8-12`），但我**没有逐行核对事件构造点**。这直接影响 `chronicle_system` 的 `deaths` 计数是否准确，也直接影响 §5.1 的基线判断。
2. **"只有一个写者"这条文档声明是错的，但错多久、是有意退化还是遗漏，不知道。** `crates/world-sim/src/systems/mod.rs:151-152` 与 `state.rs:680-682` 都这么写。我没有查 git 历史确认是哪个 job 引入的。
3. **`web_search` 不可用**（provider HTTP 402），所以流行病学参照全部是 Wikipedia 转述，**没有核实过任何一手 PDF 或 CDC/WHO 页面正文**。§3.3 的数字若要进 contract，必须重新核实。
4. **本仓的 region 数量与面积关系没查。** 基线里 `locations = 14`（`tests/population/baseline.json:56` 等 6 处），但 region 数没查；`habitat()` 用 `species.counter() % regions.len()`，所以 region 数直接决定一个 region 里挤几个物种。这个数不确认，§4 的斑点设计无法定量。
5. **`world-gen` 的 `carrying_capacity` 到底用没用任何面积量。** 我只读到函数签名与调用点（`crates/world-gen/src/layers/civilization.rs:299, 368`），没读函数体；且该 crate 正被 R2 改写中（本文对它的读取时点已在 §1.3 注明）。
6. **`Purpose` 枚举能不能不改就容纳 SEIR 的随机性。** 我判断可以复用 `Population`/`Event`（`crates/world-rng/src/purpose.rs:41, 63`），但**没有验证复用是否会与既有系统在同一 (entity, tick, purpose) 上撞流**。若撞了就必须新增 `Purpose` 变体，那会动 RNG 键空间，属于不可逆边界。
7. **`docs/09-open-decisions.md` 里没有任何 SEIR / 生境相关的 OPEN 项**（`grep SEIR|生境|流行病` 零命中）。这意味着 SEIR 目前**没有已裁决的默认值**可依，按 `AGENTS.md` §2 的规矩，升不升版这类不可逆边界**必须取得决策**，不能由 R7a 自己定。本文的推荐只是推荐。
8. **`docs/14:243` 允许 R6 改 `tests/population/**`，但没写 R7a 能不能改。** 这是 contract 要补的一条边界。
9. **生境斑块的 `A` 用什么单位没定。** 本仓 `AGENTS.md` §3.1 要求显式单位，而选 m² 还是 km² 会直接改变 `c`（§4.1 已说明 `c` 依赖单位）。这必须先定，否则 `z` 可比、`c` 不可比这条事实会被写错。

---

## 7. 读完就能写 contract 的落地骨架

这一节把前面结论压成 contract 要填的槽位。**它没有新增结论，全部回指前文。**

### 7.1 如果走推荐的 A′（不升版）

| contract 槽位 | 该填什么 | 依据 |
|---|---|---|
| 允许改 | `crates/world-sim/src/seir.rs`（新）、`crates/world-sim/src/systems/seir_system.rs`（新）、`crates/world-sim/src/systems/mod.rs`（3 处装配）、`crates/world-sim/src/retention.rs`（表 + `derived_kinds` + `derived_kind`）、`tools/dev/worldctl/src/census.rs`（`ABSENT_SYSTEM_IDS`）、**`crates/world-sim/tests/registry_validation.rs`（冲突集重钉 + `registry.len()`）** | §2.4 的 6 个装配点 |
| 明确不改 | `crates/world-sim/src/state.rs`、`crates/world-domain/src/version.rs`、`crates/world-sim/src/change.rs` 的 `EventDraft` 结构 | §2.1、§5.2 |
| 新事件 kind | `seir.exposed` / `seir.infectious` / `seir.recovered` / `seir.died` / `seir.census`（全部合规：`[a-z0-9._]`、≤64 字节） | `crates/world-domain/src/envelope.rs:184-258` |
| 保留分级 | 前四类 `Durable`（默认，无需登记）；`seir.census` 登记为 `Derived` | `crates/world-sim/src/retention.rs:110-127` |
| per-tick 上限 | 必须声明（建议照 `life.rs:130-141`：每类 ≤2） | §1.2 |
| 随机 | 复用既有 `Purpose`，**不新增变体**（先用 `Event = 17` 或 `Population = 6`）；但必须先验证不与既有系统撞流 | §4.3、§6 第 6 条 |
| 校准参照 | R0 = 1.3（年度区间 0.9–2.1，季节性流感）；潜伏 1–4 天；CFR <0.1%（大流行之外的季节性流感） | §3.2、§3.3；**数值已由 R7a 用一手来源核实并订正，见下一行** |
| 校准报告要报什么 | 给定接触结构下的实测 R0、与参照区间的比对、`seir.census` 的 S/E/I/R 时间序列 | §3.2 的「关键提醒」 |
| 来源核实的结果（R7a 实测） | 三项**已从 Wikipedia 转述升级为一手原文**：WHO 季节性流感 fact sheet 正文（潜伏期「about 2 days, ranges from 1–4 days」）、Chowell et al. 2008 摘要（R0「mean value 1.3, range 0.9-2.1」，PMID 17634159）、Taubenberger & Morens 2006 全文（CFR「>2.5%, compared to <0.1%」，PMC3291398）。**CDC 站点返回 403，未采用**。传染期仍无一手值，按设计默认处理。逐条分类见 `crates/world-sim/SEIR_CALIBRATION.md` | §3.3 的限制声明就是要求实现者做这件事 |
| `seir.census` 的粒度 | **全世界一条/天**，payload = `day(4) ‖ s(4) ‖ e(4) ‖ i(4) ‖ r(4) ‖ d(4)` = 24 B，subject 取「星球 → 区域 → 地点 → being」的降级链 | **本节原写「按地点各一条」，R7a 实现时推翻并订正，理由见下** |
| 验收命令 | `just verify` 的等价逐条命令（R7a 实跑，全部 exit 0）：`cargo check --workspace`、`cargo test -p world-sim --lib --tests`、`cargo run -p kernel-vectors -- --check`、`cargo run -p boundary-check -- --rules docs/dependency-rules.json`、`cargo run -p repo-map -- --check docs/agent-map.md`、`cargo fmt --all --check`、`cargo clippy --all-targets --all-features -- -D warnings`、`cargo test -p worldctl --lib`、`just test-population`（67.6 s）。唯一未过的是 `cargo test -p world-sim --doc`，两个 doctest 报 `Os { code: 5, 拒绝访问 }`，是宿主拒绝派生进程 | `docs/14:257`；实测记录见 `jobs/r7a-seir-habitat/verification.md` §3 |
| 明确不做 | 不写 `Being::alive`（感染死亡只作为 `seir.died` 事实）；不加投影字段；不读归档 | §1.1、§2.4 |

#### 7.1.1 R7a 实现时的订正：`seir.census` 为什么是全世界一条

本节初稿建议 `seir.census` 的 payload 带 `location(16)` 并按地点各写一条，好让「某个地点
现在有多少人感染」可查。实现时这条被推翻了，理由是可核算的：

1. **它会冲掉每类每 tick ≤2 的硬约束。** 基线里 `locations = 14`（`tests/population/baseline.json`
   里 6 处出现该数）；按地点各一条就是每天 14 条 census，而 `seir` 层面声明的上限是
   一天 1 条 census。两者不能同时成立。
2. **它回答不了它想回答的问题。** 舱位计数要有意义，前提是「谁在哪个地点」本身是模型里的
   一等公民。本仓的地点只是 `Location` 记录，being 会走动（`MovementSystem` 每 tick 都改
   `Being::location`），所以按地点的 S/E/I/R 是**每一 tick 都在重排**的快照，写进日志后
   既不可比也不可加。
3. **它是生境斑块的活，不是 SEIR 的活。** 按地点（乃至按斑点）的流行病学需要空间模型：
   面积、连通性、通勤。那正是 §4 生境斑块要做的，而它**必须升版**、必须与 R6 合并升版
   （§7.2）。SEIR 这一批的前提就是不升版，所以它拿不到空间维度。

**实现的形状**：每天一条世界级 census，subject 走「星球 → 区域 → 地点 → being」的降级链
（与 `chronicle_system` 的 tick 摘要同一规则，见 `crates/world-sim/src/systems/seir_system.rs`
的 `census_subject`）。A′ 要回答的问题——「现在全世界多少人感染、多少人康复」——由此
变成「读最近一条 census」，O(1) 一次扫描。按地点的拆分留给 §7.2。
### 7.2 如果同时要做生境斑块

- **必须与 R6 的升版合并**，不要单独升（§5.3）。
- 面积单位必须先定（§6 第 9 条）：`c` 依赖单位，`z` 不依赖。
- 斑点清单与面积数字**等 R2 落定后再钉**（§4.3）。
- 判据用 §4.2 的四条，缺一条不算「能解释」。
- 若 R2 未落定就要先写 contract，只能写「判据」不能写「数字」。

### 7.3 本文没有验证的事（重述，避免被当成已验证）

- **没有运行任何命令**：没有 `cargo build`、`cargo test`、`just verify`、`just test-population`。所有关于「会红 / 会通过」的判断都是**读代码推断**，不是实测。
- **没有改任何 `crates/**`、`tests/**`、`docs/**`、`Cargo.toml`、`justfile`**。唯一写入的文件是本文 `jobs/r7a-seir-habitat/design.md`。
- **外部参照全部是 Wikipedia 转述**，见 §3.3 的限制声明与 §6 第 3 条。