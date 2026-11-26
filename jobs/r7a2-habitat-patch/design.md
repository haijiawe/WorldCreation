# R7a-2 生境斑块：设计分析（只读）

> 只读分析，不落实现。工作目录 `E:/GitHub/我的项目/WorldCreation-main`，`SchemaVersion` 当前 **24**。
> 所有行号取自本次分析时的仓库状态（`world-sim` 正在被 R5b 改动 `farming_system.rs` / `hydrology_system.rs`，此处只读引用，未写一字节）。
> 本文的每条结论后跟证据；查不到一手来源的写「未核实」，不硬填。

---

## 0. 一句话结论

**不做生境斑块状态；把 `docs/13` §R7 的出口改写成可验的负结果。** 理由不是「工作量」，而是三条可证的事实：

1. 生境现在**不是存量**，是 `species.counter() % regions.len()` 的派生映射（`crates/world-sim/src/nature/ecology.rs:162-176`）；改存量必须升 `SchemaVersion`（`crates/world-domain/src/version.rs:118`，当前 24）。
2. 升版能换来的**唯一**新语义，是把派生映射变成存量——而现存消费方只读两种东西：
   - 「两个物种是否同区」：`shares_habitat` 的 3 个生产调用点（`nature/race.rs:191` 杂交、`nature/predation.rs:113` 捕食、`systems/nature_life_system.rs:157` 捕食）；
   - 「这个物种在哪个 region」：`habitat()` 的 5 个直接调用（`nature/individuals.rs:103/121/178` 个体视图三处、`systems/nature_world_system.rs:223/242` 生产者容量与资源同步两处）。

   **这 8 处（3 + 5）没有一处读面积、质量或连通性**——它们要的只是「一个 region id」。把派生换成存量不会让任何一处变强，只会让它们多读一次字段。
3. 「生境变化能解释物种丰度」需要一个**能证伪**的判据；本仓现在连「某斑点有多少物种」都读不出来（`Ecology::biomass` 键是物种 id，`crates/world-sim/src/state.rs:371-378`），而做出来之后也**没有真实观测**可对（`docs/13:465` 已判 D 级天花板 D2）。**花一次升版换一个只能判 D2 的自证风险，是负收益。**

所以本文的交付是：**不做 + 一条可执行的结账方式 + 一条明确的重新评估信号**（§6）。

---

## 1. 「生境斑块」在这个仓里到底该是什么

### 1.1 四个词在本仓各自的落点（先分清，再判断）

| 设计卡要的 | 本仓有没有 | 证据 |
|---|---|---|
| 面积 A | **没有**。`area_m2` / `area_km2` / `habitat_area` / `patch_area` 全仓零命中 | 本次 grep `crates/` 命中 **0** |
| 质量 | **没有独立量**，只有 `Region.food_capacity`（克/日）与环境退化度 | `state.rs:338-339`；`nature/geography.rs:248-275` |
| 连通性 | **没有**。最近的量是 `Region.x/y` 的曼哈顿距离（运输网用），与生境无关 | `state.rs:340-349` |
| 斑点身份 | **没有存量**。`habitat()` 把 species id 取模映射到 region | `ecology.rs:162-176` |

**关键事实（本次新查，比旧分析更硬）**：`habitat()` 虽然是派生，但它**不是随机散布**——`materialise.rs:355-412` 按 `output.biosphere.zones` 的顺序、每个 zone 内按模板顺序，以单调整数 `species_counter` 发 id；`regions` 也按 `output.climate.zones` 的同一顺序插入（`materialise.rs:357-371`）。而 `Biosphere::zones` 与 `Climate::zones` **一一对应且同序**（`crates/world-gen/src/layers/biosphere.rs:336-344` 明写 "one entry per `Climate::zones` entry and in that same order"）。

所以 `species_counter % region_count` 的实际语义是：**物种被摊到 zone 上，但摊法是把连续的 id 按取模撒开，一个 zone 的物种会被打散到多个 region，多个 zone 的物种又会落到同一个 region。** 这不是「斑块」，是**一个用取模实现、且与生成器真实分区不一致的伪空间**。

### 1.2 已有基线里能读出「伪空间」有多歪

金样 `tests/world-golden/golden/world-golden.txt` 第 6 行等 33 行给出每个世界的 `biosphere = species_count=…,sapients=…,zones=…`。把 33 个世界逐条配起来：

- **30 / 33 个世界 `species_count > zones`**，即物种数多于气候区数；
- 极端例：`species=26 zones=7`、`species=24 zones=9`、`species=18 zones=6`。

含义：在 `species % 7` 的映射下，某些 region 会收到 4 个不同 zone 的物种，另一些 region 一个都没有。**这不是"斑块"，是编号取模的副作用。**（这条也解释了为什么 `tests/world-sim/tests/nature.rs:368` 的注释要专门写一句 "places a species in `regions.keys().nth(counter % region_count)`"——它是在提醒读者这是编号约定，不是生态事实。）

### 1.3 判断：**不做「斑块」，只保留派生映射现状**

三个候选方案与裁决：

| 方案 | 内容 | 裁决 | 理由 |
|---|---|---|---|
| A. 全量斑块 | 新增 `Habitat` 段：斑点 id、面积、质量、邻接；`Ecology::biomass` 改键为 `(spot, species)` | **不做** | 见 §2 代价与 §3 判据；换来的语义无人消费（§1.1 第 2 条） |
| B. 最小存量 | 只加 `SpeciesRecord.habitat: EntityId`（把派生结果钉下来） | **不做** | 语义等价于现状，只多一次升版；`habitat()` 已经是纯函数且被内嵌测试钉住（`ecology.rs:450-479`：同余必同区、异余必异区、空世界无生境） |
| C. 换映射（不升版） | 把 `counter % region_count` 改成「按 `Biosphere::zones` 的真实分区」 | **可选，单独排期** | 这不改布局、不升版，但**会改生态行为**（谁和谁同区→捕食/杂交结果变），属于「让生态更像生态」的独立改动，不该挂在生境斑块名下 |

**为什么 C 值得单独提**：它用一条**已被金样钉住的真实空间事实**（`Biosphere::zones` 与 `Climate::zones` 同序同长）替换掉取模撒点，代价只是 `Ecology::biomass` 不变、`SchemaVersion` 不变、只有一个纯函数与被它影响的生态读数改变。**如果"生境"这个词在本仓要落地成任何东西，这是唯一有正收益的方向**，但它仍是「修正一个错误的映射」，不是「新增面积/质量/连通性」。本文不把它算作 R7a-2 的交付，只登记为候选。

---

## 2. 如果要升版，代价是多少

### 2.1 升版本身的机械代价（小）

`SchemaVersion` 从 R4 起连升三次（21→22→23→24，逐条理由见 `crates/world-domain/src/version.rs:100-118`）。第 25 次的机械动作只有三处：

| 文件 | 位置 | 改法 |
|---|---|---|
| `crates/world-domain/src/version.rs` | `:118` `CURRENT` | `Self::new(24)` → `25`，并在 `:100-117` 之后补一条历史条目 |
| `crates/world-store/src/snapshot.rs` | `:95` `SUPPORTED_SCHEMA_VERSIONS = &[24]` | → `&[25]` |
| `crates/app-api/tests/card_export.rs` | `:849-853` | **不用改**，它断言的是两个常量相等，改一边就红——这是设计好的护栏 |

`STATE_SCHEMA_VERSION`（`state.rs:89`）与 `MIN_SUPPORTED_STATE_SCHEMA_VERSION`（`state.rs:98`）都是派生量，不用动。`is_supported()` 只认全等（`version.rs:124-126`），**没有迁移器**，所以旧快照一律拒绝。

### 2.2 要重钉的基线（逐个数出来，这是真代价）

| 基线 | 规模 | 本次是否会动 | 证据 |
|---|---|---|---|
| `tests/kernel-vectors/golden/kernel-vectors.txt` | 51 行，其中 **4 行** | **必动**：第 41/43 行 JSON 内嵌 `"schema_version":24`，42/44 行是它们的 blake3 | 本次已读 `:41-44` 原文 |
| `tests/world-golden/golden/world-golden.txt` | 235 行 / 33 世界 × 7 字段（`jobs/r4-schema-impact/analysis.md:125-137` 已数过；本次实测同为 235 行） | **不动**：`tests/world-golden/Cargo.toml` 只依赖 `world-gen`/`world-domain`/`world-content`/`world-rng`，**不依赖 `world-sim`**，钉的是 `WorldOutput` 而非 `WorldState` | 本次已读该 Cargo.toml 全文 |
| `tests/population/baseline.json` | 373 行 / **6 臂**，`state_hash` 在 `:58/104/165/226/281/336` | **必动**：`state_hash = blake3(postcard(WorldState))`，多一个字段就换值。若只追加字段而不改行为，只是 6 个哈希重钉；若改 `Ecology` 布局则生态读数也可能漂 | 本次已数出行号与臂名（`trade_off/trade_on/movement_on/world_live/forage_only/nature_live`，`:48/94/140/201/256/311`） |
| 物化哈希 | `crates/app-api/src/materialise.rs:1115` 一处常量 | **必动** | 同上，整个 `WorldState` 进哈希 |
| 144 格表 `docs/15-144-grid-audit.csv` | 145 行（1 表头 + 144 格） | **仅 S5/S6/S7-E5 三行**：`:97/115/133` 的 `gap` 都写着「无演替、生境斑块、食物网」，做了就要改，不做就**照实留着** | 本次已读这三行 |
| UI 投影 | `crates/app-api/src/state_view/mod.rs:83/92` 五层 | **只有在顺带交付生境读模型时才动**（层数是契约，新层只能排最后） | 本次已核 `NAMES: [&'static str; 5]` / `ALL: [Self; 5]` |

**结论**：一次升版 = 6 个 `state_hash` + 1 个物化哈希 + kernel-vectors 4 行 + 可能 3 行 CSV，**外加`app-api` 与 `world-store` 两个 crate 的测试重跑**。这**不是天文数字，但也绝不是零**——而它换来的东西见 §1.1 第 2 条。

### 2.3 能不能与已有字段复用？**能，而且这是本文最重要的正面结论**

`state.water.sites[*].subcatchment` 已经是 25 块的空间事实：

- 每个地点落在哪一块：`crates/world-sim/src/water.rs:192-198`（`WaterSite.subcatchment: u8`，取值 0…24）；
- 映射函数：`water.rs:297-302` `subcatchment_for_region(x, y)`——把 `Region.x`（0…14 纬度带）× `Region.y`（0…2 内陆度）线性缩到 5×5；
- 每块 0.4 km²：`crates/world-hydro/src/calibration.rs:67-85`（`GRID_COLUMNS=20`、`GRID_ROWS=50`、`CELL_SIDE_M=100`、`SUBCATCHMENTS=25`，20×50×10,000 m² = 10 km² / 25 = 0.4 km²）；
- 逐块产流已经按块汇总：`water.rs:315-341` `runoff_by_subcatchment`。

**所以「斑点」不需要新字段就能有身份与面积。** 但复用的**限制**必须写清，否则会变成假精确：

1. **面积是常量，不是变量。** 25 块全是 0.4 km²（`calibration.rs:81-85` 的均匀切块），所以 `S = cA^z` 里 `A` 恒等于 0.4 → 幂律退化成常数，**零解释力**。要让 A 变成变量，要么按真实流域边界（`docs/09` OPEN-35，另立数据批次），要么换一个随环境变化的量当「有效面积」——那就是 §4 讨论的「质量」，性质完全不同。
2. **这块空间事实是 SEEDED 的二次投影，不是流域边界。** `water.rs:195-197` 原文写着「程序化补值（SEEDED）……这是均匀切块的二次投影，不是流域边界，分辨率 0.4 km²，相对真实流域边界未校准（OPEN-35）」。
3. **它与 `Region` 是两个坐标系。** `water.rs:188-190` 明确：`Region.x/y` 是 JOB-0064 的运输网格（纬度带 × 内陆度），与 20×50 水文网格不是同一个坐标系，映射单独记在 `WaterSite` 上而不改 `Region`。

**判断**：复用 `subcatchment` 拿「身份 + 常量面积」是**免费**的；但**它不足以支撑 `S = cA^z`**，因为 A 没有变化。这一条直接决定了 §3 的结论。

---

## 3. `S = cA^z` 能不能落地

### 3.1 `A` 从哪里来

| 候选 A | 是否变量 | 裁决 |
|---|---|---|
| `WaterSite.subcatchment` 的 0.4 km² | **常量** | 退化，不可用（`calibration.rs:81-85`） |
| `Region.food_capacity`（克/日，地形查表 `[800,1000,700,300,400,200]`） | 变量，但**单位是每日食物克数，不是面积** | 拿它当 A 就是把「容量」当「面积」，公式变同义反复（`nature/geography.rs:248-261`） |
| `derived_capacity(terrain, output_bp)` | 变量，且**与物种数无关** | 这是唯一合格的「独立因」，但它是容量不是面积；见 §3.3 的替代判据 |
| 真实流域边界（OPEN-35） | 变量 | **未做**，需另立数据批次（`docs/09:302`） |

**结论：本仓没有可作为 `A` 的、既是面积又随空间变化的量。** 这不是实现难度问题，是**数据不存在**。

### 3.2 `z` 事先登记的区间

**未核实。** 本次 `web_search` 返回 `HTTP 402 Insufficient Balance`（`api.deepseek.com/v1/tools/search`），无法检索一手文献；仓内也没有任何生态丰度数据或 `z` 的登记。按「查不到就明写」的规则：**本仓现在没有任何可引用的 `z` 区间**。

旧分析 `jobs/r7a-seir-habitat/design.md:295-298` 记过两条来自 Wikipedia 的二手转述（`c` 依赖面积单位因而不可跨世界比较；2006 年近 700 条 SAR 的元分析发现岛屿型斜率**低于**大陆型），并明确要求「不要预设 `z` 的方向，它必须是拟合出来的、可被证伪的量」。**这两条我本次无法核实原文，只能照抄旧分析的转述并标注为二手。**

也就是说：**要用 `z`，先得有一个能引用的区间；而取区间需要一手来源；一手来源需要检索；检索在本会话不可用。** 这不是我能在这里补上的洞，必须由一个能联网的批次先补。

### 3.3 「生境变化能解释物种丰度」的不自证判据

旧分析 `jobs/r7a-seir-habitat/design.md:300-309` 给的四条判据，**逐条复核后仍成立**，但要按本仓现状**加一条前置**：

| # | 旧判据 | 现状复核 | 结论 |
|---|---|---|---|
| 0（新） | **必须真的有一个随空间变化的 A** | `area_*` 零命中；`subcatchment` 面积恒为 0.4 km² | **不满足**，这是硬前置 |
| 1 | A 的变动来自与物种数无关的独立因 | `derived_capacity(terrain, output_bp)`（`geography.rs:268-275`）确实是独立因：地形 + 退化度，均不被生态回写 | 成立，但它是**容量**不是面积，需改名 |
| 2 | z 事先登记区间，不在区间即负结果 | 区间**未核实**（§3.2） | **不满足** |
| 3 | 必须有留出集 | 33 个世界里最大 `zones=9`（金样实测），多数世界只有 1–7 个气候区 | **样本量不够**：留出集至少要 2 组斑点，1–7 个区的世界做不出统计 |
| 4 | 必须有「同面积异连通性」的阴性对照 | 连通性**完全没有承载**（`Region.x/y` 是运输网坐标系，`state.rs:340-349`），且所有斑点同面积 | **不可构造** |

**所以判据不是「仍成立」，而是「四条里有三条在本仓当前结构下不可满足」。**

### 3.4 一个可以**现在**就立起来的替代判据（不升版、不自证）

如果一定要给 `docs/13` §R7 的出口一个可验的形态，唯一**不需要新状态**、也**不能自证**的判据是把因果方向反过来：

> **给定同一世界，改变 `Region` 的退化度（`environment::degradation`，`nature/environment.rs:50-59`），生产者承载容量按 `derived_capacity` 线性下降（`geography.rs:268-275`），生产者生物量随之下降，消费者生物量随之下降；且这条链上的每一环都有事件或状态证据。**

为什么它不自证：**因是退化度**（由灾害事件累加，不被生态回写），**果是丰度**（`Ecology::biomass`），中间的传导是既有的 `producer_capacity → growth_grams`（`systems/nature_world_system.rs:221-237`）。这**不是**物种—面积律，但它是「生境变化能解释物种丰度」这句话在**没有面积数据**的世界里唯一站得住的读法。

它也不需要留出集很多：**33 个金样世界的 `zones` 数与 `species_count` 已经是一份现成的横截面**（30/33 个世界 `species > zones`）。缺陷是：`zones` 与 `species_count` 都由生成器决定，属于**同一个原因的两个结果**，拿它们互回归仍然是自证——**所以这条横截面不能当证据，只能用来说明「斑块这条路走不通」**。

---

## 4. 与 R6 水账的关系

### 4.1 质量能不能用「供水满足率」表达

**技术上能算，语义上不能这么用。** 拆开看：

**能的部分**：

- 满足率已经是现成的量：`farming_system.rs:391-404` 的 `supply_ratio_bp` = `supplied / demand`，钳在 0…10,000，**并且已经被作物系统消费**（R5b 正在做的就是这样接过水）。所以「某地点的供水质量」在图上有承载。
- 它来自 `state.water.sites[*]`，是状态而不是派生，能被回放读回来（`water.rs:233-263`）。

**不能的部分（这是关键）**：

1. **它只覆盖生活用水。** `hydrology_system.rs:226-262` 的 `site_demands` 原文写着「今天每个地点要多少水：常住人口 × 人均生活用水」，只数 `being.alive` 的人，没有农业、没有生态。所以 `supplied/demand` 衡量的是**居民水龙头**，不是**生境的水**。
2. **要向生态扩展，就得改 `state.water` 的语义。** `SiteDemand` 只有 `subcatchment` 与 `demand_ml`（`water.rs:343-350`），一个地点只有**一条**需求行。要加农业/生态需求，要么在同一地点上叠第二条需求（现有 `BTreeMap<EntityId, WaterSite>` 一个地点只能有一条记录，`water.rs:263`），要么给 `SiteDemand` 加用途维度——**两种都是布局变化，都要再升一次版**。这与 §2 的代价叠加，等于**用两次升版换一个 D2**。
3. **满足率是「人有没有水喝」，不是「生境好不好」。** 一个没人住的子流域满足率恒为满额（`hydrology_system.rs:228-229` 原文：没有人的地点不进需求表），而它恰恰是生境最该关心的地方。**这个量在有生境的地方没有定义。**

### 4.2 裁决

**不在本批扩 `site_demands`。** 理由：扩它会同时改 `state.water` 的语义（R6 刚收口的一次升版成果）与 `docs/12:216` 画下的边界（「只做四段的账」，农业/生态用水是第五段），属于**跨模块责任变更**，不是本批能自行决定的。

留一条**可执行的将来路**（不承诺）：若将来要做「生境质量」，正确的形态是新增一条**与生活用水并列**的账（例如 `WaterNet.eco[*]`），而不是往 `SiteDemand` 里塞用途；届时它同样要搭一次升版的车，理由与 R6 那次相同（`docs/12:216` 的边界只覆盖四段账）。

---

## 5. 拿不准的 / 不敢断言的

1. **`z` 的一手文献与区间：完全未核实。** `web_search` 在本会话返回 HTTP 402（余额不足），我没有任何一手 PDF/论文正文。§3.2 里两条转述来自 `jobs/r7a-seir-habitat/design.md`，是二手，不能进 contract。
2. **`SpeciesRecord` 与 zone 的真实对应关系没在运行时验证过。** §1.1 的推理链是「`materialise.rs:355-412` 按 `biosphere.zones` 顺序发 id」+「`biosphere.zones` 与 `climate.zones` 同序同长（`biosphere.rs:336-344` 文档断言）」。**文档断言不等于测试断言**——我没有找到一条测试直接钉「第 i 个 zone 的物种 id 模 region_count 后落在第 i 个 region」。所以「取模撒点与生成器分区不一致」这个结论是**读代码得出**，没有运行证据。
3. **没有跑任何 cargo / just。** 按任务边界要求。所以「升版会让 6 个 state_hash 变」是**从 `state_hash = blake3(postcard(WorldState))` 的定义推的**（`projection.rs:163` 一线），不是实测；「kernel-vectors 动 4 行」是从文件原文读的，不是跑出来的。
4. **方案 C（换映射）的影响面没量化。** 我只确认它不升版，没算它会改多少生态读数、会不会打红 `tests/world-sim/tests/nature.rs` 的既有断言（`:403-407` 有两条 CAP-033 断言依赖 habitat）。要做必须先跑一遍。
5. **`docs/09` OPEN-35 的「另立数据批次」没有排期。** 真实流域边界进来会同时改 `WaterSite.subcatchment` 的 SEEDED 性质与 0.4 km² 的均匀切块，那时 §2.3 的复用前提**全部作废**，本文 §2.3 的正面结论也随之失效。
6. **R5b 正在改 `farming_system.rs` / `hydrology_system.rs`。** 我读到的 `supply_ratio_bp`（`farming_system.rs:391-404`）与 `site_demands`（`hydrology_system.rs:226-262`）是**当前工作副本**，R5b 落地后行号与内容都可能变。§4 的结论建立在「生活用水是唯一需求」这一点上，若 R5b 顺手扩了需求维度，§4.2 需要重判。

---

## 6. 结账方式与重新评估信号

### 6.1 建议改写 `docs/13` §R7 的出口措辞

现文（`docs/13:418`）：「SEIR 参数与真实流行病学参照对齐（至少一个参照）；生境变化能解释物种丰度；S0–S2 同 seed 同目录。」
现文（`docs/14:256`）：「……生境斑块（面积/质量/连通性）。至少一个真实流行病学参照；生境变化能解释物种丰度。」

**建议改成**（不改数字，只把不可验的措辞换成可结账的）：

> 生境斑块：**不做**。理由与替代判据见 `jobs/r7a2-habitat-patch/design.md` §3.4：本仓没有随空间变化的面积（`area_*` 全仓零命中，`subcatchment` 面积为常量 0.4 km²），`z` 无可引用区间，连通性无承载，三条判据不可满足。**替代出口**：退化度 → 承载容量 → 生产者生物量 → 消费者生物量的传导链有状态与事件证据（该链已有代码：`geography.rs:268-275`、`nature_world_system.rs:221-237`），并在 144 格 S5/S6/S7-E5 的 `gap` 字段里照实保留「无生境斑块」。

这一改的实质是：**把「解释物种丰度」从「必须做出来」降级为「必须说清为什么不做」，并把 144 格表的三行 gap 变成这条结论的登记处。**

### 6.2 重新评估的信号（满足任意一条再回来）

1. **OPEN-35 的真实流域边界数据批次落地**，25 块不再等面积 → `A` 变成变量，§3.1 的第一个硬前置解开。
2. **能联网的批次补到 `z` 的一手来源与区间** → §3.2 解开。
3. **`state.water` 需要第五段（农业/生态用水）** → §4.2 的边界变化，届时生态质量有了承载。
4. **R5b 落地后证明作物产量确实随满足率变化** → 那么「供水满足率 → 生境质量」这条链至少在农业侧有了先例，可以重新讨论是否值得扩到生态侧。

### 6.3 本批明确不做的事

- 不加 `Habitat` / `Patch` 任何状态段，不升 `SchemaVersion`。
- 不改 `Ecology::biomass` 的键，不动 `habitat()` 的取模映射（方案 C 只登记为候选，未排期）。
- 不扩 `SiteDemand` / `site_demands`，不改 `state.water` 的语义。
- 不动任何基线（kernel-vectors / world-golden / baseline.json / 物化哈希），因为不升版就没有重钉。
- 不声称任何 D 级提升：144 格 S5/S6/S7-E5 保持 D1 与既有 gap 文案（`docs/15:97/115/133`）。
