# JOB-0032 契约：社会层第二批（CAP-053 / CAP-055 / CAP-060）

本文件固定 `world-sim` 社会层第二批的对外契约：系统身份、事实类型、载荷编码、状态机闭集、
`Mutation` 序数、错误码闭集与读取/写入 lens。实现见
`crates/world-sim/src/life.rs`、`crates/world-sim/src/underworld.rs`、`crates/world-sim/src/culture.rs`
与 `crates/world-sim/src/systems/{life_cycle_system,underworld_system,culture_system}.rs`。

## 1. SchemaVersion

**仍是 5，未升版本，未新增 `WorldState` 字段。** 三条能力全部落在既有状态 + `Narrative` 事实日志上，
与 `law`（20）/`information`（21）同一范式。因此 `postcard` 布局不变，
`tests/kernel-vectors/golden/kernel-vectors.txt`（3,418 B / 44 向量）与
`tests/world-golden/golden/world-golden.txt`（234 向量）在本作业后必须逐字节不变——
两条 golden 测试均通过，见 `verification.md` 第 3 节。

这条契约是硬约束：任何一条 CAP 若被认为必须加结构字段，应当停工上报，而不是自行升 6。

## 2. 系统 id 分配

| id | 系统 | 阶段 | 节奏 | reads | writes |
|----|------|------|------|-------|--------|
| 20 | `LawSystem` | ResolveDomains | 每 tick | Society, Economy, Polity, Narrative | Society, Polity, Narrative |
| 21 | `InformationSystem` | ResolveDomains | 每 tick | Narrative, Society, Economy | Narrative |
| **22** | **`LifeCycleSystem`** | **ResolveDomains** | **每 tick** | **Society, Physical, Narrative** | **Narrative** |
| **23** | **`UnderworldSystem`** | **ResolveDomains** | **每 tick** | **Society, Narrative** | **Narrative** |
| **24** | **`CultureSystem`** | **ResolveDomains** | **每 tick** | **Society, Physical, Narrative** | **Narrative** |

- 三个新系统都是 `parallel_safe: false`、`version: SchemaVersion::CURRENT`（= 5）。
- 执行顺序按 `(stage, SystemId)` 升序，故 22 → 23 → 24：死亡级联先发生（22 读本 tick 的
  `being.died`），地下社会再据其状态转移，文化最后把当天的作品/建筑/节日记成事实。
- `ALL_META` 由 21 项增加到 **24** 项；`default_registry()` 由 21 个系统增加到 **24** 个，
  按 id 顺序追加。`tests/registry_validation.rs` 的 `registry.len()` 断言由 21 改为 24。
- 并行冲突集由 **110** 条增加到 **156** 条（+46），由 `SystemRegistry::parallel_conflicts()` 重新生成，
  不是手工删减；逐条来源见 `verification.md` 第 3 节与 `tests/registry_validation.rs` 的文档注释。

## 3. 事实类型（新增事件 kind）

全部是新增 `KindId` 字符串，写入 `state.narrative.events`，不新增状态字段。

### 3.1 CAP-053 — `life`（系统 22）

| kind | 含义 | 载荷长度 |
|------|------|----------|
| `life.education` | 一个学窗内的一次受教育/科举尝试 | `EDUCATION_LEN` = 23 |
| `life.trauma` | 心理创伤发生 | `TRAUMA_LEN` = 25 |
| `life.trauma_recovered` | 创伤关闭 | `RECOVERY_LEN` = 22 |
| `life.illness` | 疾病发生（含严重度 1..=4） | `ILLNESS_LEN` = 22 |
| `life.illness_healed` | 疾病痊愈 | `RECOVERY_LEN` = 22 |
| `life.medical` | 一次就医记录（含前一次就诊 id） | `MEDICAL_LEN` = 39 |
| `life.cascade` | 一次死亡的级联（列出哀悼者） | `CASCADE_HEADER_LEN` 18 + 16×n，n ≤ 8 |
| `being.died` | **既有**死亡事实，本系统只读 | — |

闭集码（越界即 `from_event` 返回 `None`）：

- `Cause { Bereavement=0, PriorTrauma=1, Exhaustion=2, Death=3 }`
- `TraumaKind { Grief=0, Fear=1, Rage=2 }`
- `IllnessKind { Frenzy=0, Dullness=1, Obsession=2 }`
- `VisitOutcome { Cured=0, Failed=1 }`
- `RecoveryFamily { Trauma=0, Illness=1 }`——`Recovery` 的族字节必须与事实 kind 一致，
  否则解码失败。这条是为修掉「关闭 code 0 的创伤会顺带关闭 code 0 的疾病」而加的。

不变量：受教育阶梯（`EducationRecord.ladder`）单调不减，退学记录的是**当前**阶梯而不是 0。

### 3.2 CAP-055 — `underworld`（系统 23）

| kind | 含义 |
|------|------|
| `underworld.bonded` | 一个自由人成为奴役状态 |
| `underworld.freed` | 解除奴役（刑期届满 `TermServed` 或起义 `Revolt`） |
| `underworld.revolt` | 起义 |
| `underworld.gang` | 帮派成立 |
| `underworld.gang_hit` | 帮派势力受损（火并 `TurfWar` / 首领死亡 `LeaderDeath`） |
| `underworld.society` | 秘密组织成立 |
| `underworld.exposed` | 秘密组织被曝光 |
| `underworld.identity` | 身份状态转移事实 |

状态机（CAP-055 的验收对象，全部是闭表）：

```
FreedomState { Free=0, Bonded=1, Rebel=2, Manumitted=3 }
FreedomMove  { Bond=0, Revolt=1, Manumit=2, Rebind=3 }

transition(from, move, days_since_manumission) -> Option<FreedomState>
  合法边恰好 5 条：
    Free      + Bond    -> Bonded
    Bonded    + Revolt  -> Rebel
    Bonded    + Manumit -> Manumitted
    Rebel     + Manumit -> Manumitted
    Manumitted+ Rebind  -> Bonded   仅当 days_since_manumission >= PROTECTION_DAYS (1080)
  其余 11 种组合一律 None。
```

```
IdentityState { Outsider=0, Initiate=1, Member=2, Leader=3, Defected=4 }
IdentityMove  { Recruit=0, Promote=1, Lead=2, Defect=3, Expel=4 }

identity_transition(from, move) -> Option<IdentityState>
  合法边 8 条；Defected 是终态；Leader + Promote 非法；
  叛离（Defect）只能从 Initiate/Member/Leader 出发，Outsider 不在组织内，无法叛离。
```

闭集码：`ReleaseReason { TermServed=0, Revolt=1 }`、`GangCause { TurfWar=0, LeaderDeath=1 }`。
`Gang.influence`、`Society.influence`、`Society.secrecy` 均在 0..=100 的闭区间内（越界解码失败）；
`Society.doctrine` 在 0..=`DOCTRINE_CODE_MAX`（=4）内。

### 3.3 CAP-060 — `culture`（系统 24）

| kind | 含义 |
|------|------|
| `culture.work` | 作品诞生（带领域、品质 1..=5、初始传播度） |
| `culture.work_retired` | 作品退出流通 |
| `culture.reference` | 新作品引用旧作品 |
| `culture.building` | 建筑落成计划（带等级 1..=5） |
| `culture.building_state` | 建筑阶段推进 |
| `culture.festival` | 节日举办（带出席人数） |
| `culture.performance` | 演出 |

生命周期（CAP-060 的验收对象）：

```
WorkState    { Created=0, Retired=1 }        work_transition：仅 Created -> Retired
BuildingPhase{ Planned=0, Building=1, Done=2, Derelict=3 }
building_transition：恰好 4 条边
    Planned  -> Building
    Building -> Done
    Building -> Derelict
    Done     -> Derelict
```

引用合法性（`Reference::is_legal`）：`cited_id < work_id`，且被引作品存在、当时仍在流通
（`ledger.is_live`）、且 `cited.day <= reference.day`。因此引用图**按构造无环**，
不需要额外的环检测。

作品的传播度是**推导量**而不是回写状态：`spread_at(days_per_year, work, day)` 由作品年龄推出，
每年衰减 2，下限 0。只有当推导出的传播度为 0 时才产生 `culture.work_retired`。
（初版把 `spread − 2` 当年度回写，导致 17 起步的传播度永远到不了 0、退休分支成死代码，
由 `a_work_is_retired_exactly_when_its_spread_is_gone` 抓出。）

## 4. 新增 `Mutation` 序数

**没有新增。** 三个系统只用既有的 `Mutation::AppendEvent`（序数 7）。
`SetLastRun`（序数 6）由 tick 驱动写入，系统不自行产生。
`SetBeingIntent`（序数 8）仍然只有 `proposal::SYSTEM_PROPOSAL_INTAKE` 可以产生。
`change.rs` 的 `Mutation` 枚举一个字都没有改动——这是「不动状态布局」的具体含义。

## 5. 错误码闭集

三个系统只可能返回 `SystemError` 的两种变体，没有新错误码：

- `SystemError::InvalidChange { system, detail }` —— `KindId::new` 失败时包装 `DomainError`。
- `SystemError::Rng { system, source }` —— `RngStream::next_u32_below` 失败时包装 `RngError`。
  （注意：`SystemError::Rng` 没有 `purpose` 字段。）

写入失败时的错误来自既有的 `ApplyError`，本作业没有新增变体：`Mutation::AppendEvent` 只校验
`state.narrative.next_sequence` 未溢出与 `state.has_entity(draft.subject)`，
`EventId` 与序号由 applier 分配，所以系统不预知事件 id，也不靠 `CausedBy` 串因果。

## 6. 确定性与随机源

- 所有集合遍历按下标/`BTreeMap` 升序；没有 `HashMap`。
- 没有系统时间、环境变量、无种子随机。
- 随机一律走 `cx.rng.stream(entity, Purpose::*)`，`RngKey` = (world_seed, system_id, entity, tick, purpose, 0)。
  每个 (entity, purpose) 在每个 tick 只取一次流，多次抽样从同一个流里连续取。
- 使用的 `Purpose` 变体全部是既有值，没有新增：`Narrative`、`Event`、`BeingTraits`、
  `BeingCognition`、`Fate`、`Faction`、`Religion`、`Conflict`、`Economy`、`Culture`。
- 概率按「本地日」而不是「tick」滚动：`crate::tick::is_first_tick_of_day` 是唯一闸门。
  老引擎的 30%/年、12%/年这类配额若按 tick 掷，会在世界第一个小时变成必然，
  这条是 `verification.md` 第 5 节记录的偏差修复之一。

## 7. 与旧工程（<legacy-repo>）的对应关系

| 旧引擎 | 新实现 | 说明 |
|--------|--------|------|
| `life/EducationEngine.ts` | `life::EducationRecord` + 22 号系统 | 年龄门槛由「本 tick 能量 ≥ 2000」代理（无 `age` 字段） |
| `life/PsychologyEngine.ts` | `life::Trauma` / `life::Illness` | 心情由能量代理（无 `mood` 字段） |
| `life/DeathCascadeEngine.ts` | `life::Cascade` | 哀悼者 = 同地活人（上限 8）；墓地/继承/弟子传承不移植 |
| `life/MedicalEngine.ts` + `medicalLogic.ts` | `life::MedicalVisit` | 医疗等级由地点 `food_capacity` 代理（无 location type） |
| `underworld/UnderworldEngine.ts` | `underworld::Gang` / `GangHit` | 势力数值 0..=100 |
| `underworld/SecretSocietyEngine.ts` | `underworld::Society` / `SocietyExposed` | 教义用闭集码，不用自由文本 |
| `underworld/SlaveryLaborEngine.ts` | `underworld::Servitude` + 自由状态机 | 旧引擎只有群组级数字，逐人状态机是 CAP-055 验收要求的新结构 |
| `culture/CultureEngine.ts` + `cultureLogic.ts` | `culture::Work` / `WorkRetired` / `Reference` | 品质闭集 1..=5 |
| `culture/ConstructionEngine.ts` | `culture::Building` / `BuildingState` | 建筑阶段闭表 |
| `culture/FestivalEngine.ts` | `culture::Festival` | 节日改由四个节气日驱动（无日历配置） |
| `culture/ArtEntertainmentEngine.ts` | `culture::Performance` | 演出由作品驱动 |

## 8. 未纳入本契约的东西

- 不新增 `WorldState` 字段（因此不升 SchemaVersion）。
- 不新增 `Mutation` 变体、不新增 `Purpose` 变体、不新增 `ApplyError`/`SystemError` 变体。
- 不改 `world-domain`、`world-store`、`app-api`、`apps`、`fate-engine`、`tools`、`tests`、`docs`。
- 墓地子地点、继承争夺、弟子传承、era/盛世加成、日历节日配置、城市升级阈值等旧引擎分支未移植，
  逐条列在 `verification.md` 第 6、7 节。
