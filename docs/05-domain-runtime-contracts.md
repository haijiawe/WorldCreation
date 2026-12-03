# 领域模型与运行时实现契约

> 状态：语义契约已冻结的部分按 JOB-0002 落地（ID 布局、tick/Revision、单位、RNG 键、信封、快照容器）；JOB-0004 冻结了模拟内核接缝（§9.5：WorldState 十二字段、System/SystemContext、注册表、applier、advance_once、state_hash），实现进行中；会话状态机与回放仍按 §7、§9.4 的设计契约解释。Rust/JSON 片段用于消除歧义；标着“已冻结”的小节与 `crates/world-*` 的实现和 `tests/kernel-vectors` 金样一致，未标的是待实现语义。

> 实现任务：本文保留为后端运行时与 DTO 的设计依据；可执行任务、依赖和验收见 [`23-implementation-task-backlog.md`](23-implementation-task-backlog.md)。

## 1. 目的

本文件回答 agent 动手前必须一致的问题：核心类型是什么、谁拥有状态、一个 tick 如何执行、AI 如何提交结果、快照如何保持一致。变量名可在实现时微调，语义和所有权不可在单个 job 中自行改变。

## 2. 核心类型

### 2.1 ID

```rust
pub struct WorldId(pub [u8; 16]);
pub struct EntityId(pub u128);
pub enum EntityKind {
    Universe = 0,
    Star = 1,
    Planet = 2,
    Creature = 3,
    Being = 4,
    Faction = 5,
    Settlement = 6,
    Artifact = 7,
    Region = 8,
    Location = 9,
    CreatureSpecies = 10,
    Parcel = 11,
    Structure = 12,
    Field = 13,
    Herd = 14,
    Deposit = 15,
    Vehicle = 16,
}
```

- 冻结的 kind 集合共 **17** 个变体，且 **append-only**：只能追加新 code，不得重排或复用已发布的 code。
- 布局：128 位 id 的**高 8 位**放 kind code，**低 120 位**放 per-kind 计数器；计数器从 **1** 开始，**0 非法并被拒绝**。
- 文本形式：**26** 个**大写** RFC4648 base32 字符。
- `EntityId` 在模拟内由稳定计数器 + `EntityKind` 分配，显示时用固定 base32；禁止 `Uuid::new_v4()`、系统时间或哈希表地址参与。
- `WorldId` 可以在创建时使用通用 UUID，但创建后写入快照，不参与模拟决策。
- `CommandId`、`ProposalId`、`OperationId` 是独立新类型，不能用同一个裸 `String` 到处传。
- 快照/回放中出现的外部 ID 必须原样保留；重新生成实体不得悄悄换 ID。

### 2.2 时间与版本

```rust
pub struct Tick(pub u64);
pub struct Revision(pub u64);
pub struct SystemId(pub u16);
pub struct SchemaVersion(pub u32);
```

- 活跃世界固定 `ticks_per_game_hour`，创建后不可变。
- `Revision` 每次成功提交一个 tick 或外部 command 后单调递增。
- 生成器、快照、事件、proposal、数据集、模型制品各有独立版本，不共用一个模糊的 `version`。
- 所有跨边界时间使用 `Tick`；日志时间使用 UTC 墙钟但不进入决策。

### 2.3 数值与单位

- 金额：最小货币单位 `i64`，不能使用浮点。
- 质量：整数；生态账本只允许一个权威单位（`Grams`，按「克」计）。**商品库存的「件」不是克**：每件多少质量由目录的 `mass_kg_per_unit` 声明，食物一件 = 1 公斤、木料一件 = 50 公斤、铁一件 = 10 公斤，未声明质量（记为 0）的货不参与每吨价换算（JOB-0098 起）。
- 距离、面积、温度等使用带单位 newtype，例如 `Meters(i64)`、`CentiCelsius(i32)`。
- 概率/比例：固定分母的 `BasisPoints(i32)` 或明确 Q 格式，不使用“随手一个 f32”。
- 世界生成可内部用 `f64`，进入 `WorldState` 前必须量化到固定单位。
- 禁止 NaN/Infinity 进入权威状态；反序列化和 command 校验均拒绝。
- 不能直接比较未经容差定义的浮点；测试以 canonical 值或整数域为准。

## 3. 状态分段

`WorldState` 不应是一个几千字段的万能对象。按聚合分段，每段有明确写者：

```text
WorldState
├─ meta          : 世界身份、seed、tick、revision、规则集版本
├─ physical      : 行星/地质/气候/区域/地点/城市
├─ ecology       : 物种、生物量、个体、养分、环境
├─ economy       : 资源、库存、市场、价格、生产、财政
├─ society       : 人口、being、家族、派系、法律、关系
├─ civilization  : 文化、宗教、科技、建筑、语言、艺术
├─ polity        : 政体、官僚、外交、战争、军事
├─ narrative     : 事件、编年史、命运锚点、剧情线
├─ system_state  : 每个领域的显式持久状态，不用隐式全局变量
├─ material      : 目录、地块、建筑、矿脉、载具
├─ rules         : 可数据化的世界规则
├─ world_ruleset : 规则集身份
├─ hydro         : 流域网格、产流系数、土壤含水量
├─ water         : 供水网账本与蓄水
└─ health        : 免疫到期表（R29）
```

规则：

- 集合默认按 typed ID 排序的 `BTreeMap`，或使用具有稳定遍历契约的专用容器。
- `HashMap` 可以用于局部临时索引，但不得决定事件顺序、RNG 抽取或快照字节。
- 派生量不落盘，除非它是昂贵缓存且带版本/失效规则；缓存缺失必须能重建。
- 所有持久字段必须有单位、范围和默认/迁移语义。
- 每个领域只能通过公开访问器读取其他领域；不能把整个 `WorldState` 交给系统任意修改。

**健康段（R29）**：

- `health.immunity_until: BTreeMap<EntityId, u32>` 只存免疫到期日；`u32` 是本地日，`day < until` 免疫、到期当天起可再感染。没有 `health` 标量、慢性病、伤残或心情。
- 唯一写者是 `Mutation::SetImmunity { id, until_day: Option<u32> }`；applier 只接受仍活着的 being，`until_day` 必须大于今天（`culture::day_of(state, tick)`），清除用 `None`。
- 疾病死亡仍由 `AgingSystem` 从 `seir.died` 收口为 `being.died` + `DeathCause::Disease(6)`；R29 追加 `Maternal=8`、`Infant=9`，`being.died` 载荷不变。
- 投影是模块级 `app_api::state_view::health::{HealthView, ClinicRow}`，由 `worldctl info.health` 输出；**不是** `StateLayerKind` 第六层，也不要求 Studio 新面板。

## 4. 系统与调度

### 4.1 System 契约

```rust
pub struct SystemMetaDescriptor {
    pub id: SystemId,
    pub stage: Stage,
    pub reads: &'static [StateLens],
    pub writes: &'static [StateLens],
    pub cadence: Cadence,
    pub version: SchemaVersion,
    pub parallel_safe: bool,
}

pub trait System {
    fn meta(&self) -> &SystemMetaDescriptor;
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError>;
}
```

- `SystemContext` 只提供只读视图和确定性辅助器；不暴露数据库、网络、LLM、文件系统、系统时钟。
- `ChangeSet` 是带类型的状态变更，不是 SQL，也不是任意 JSON patch。
- 系统不能直接修改 `WorldState`；统一 applier 校验范围、版本和不变量后提交。
- 每个 mutation 有 `kind`、`subject`、`field`、`before_hash`（可选）、`after`，用于冲突检查与诊断；最终存储使用类型化枚举。
- `parallel_safe: bool` 表示“内核**可以**把该系统与同一 stage 的其他系统并发执行”；默认 `false`。设为 `true` 必须提供基准证据（计划在 JOB-0004 完成），没有证据时必须保持串行。

### 4.2 Stage

固定 stage 由低到高，系统不能运行时新增顺序：

```text
1. ValidateInputs
2. DerivePhysical
3. Sense
4. DecideLocal
5. ApplyAcceptedProposals
6. ResolveDomains
7. CommitFacts
8. BuildProjections
9. SnapshotBoundary
```

- `cadence` 以 tick 表达，保存 `last_run_tick`，语义固定为“距上次执行达到间隔则运行”。
- 同一 stage 默认串行执行；只有 `reads/writes` 不冲突且测试证明并行结果一致时才并行。
- **`reads ∩ writes` 在同一个系统内是合法的**：读—改—写是绝大多数系统的正常形状（`needs_system` 先读每个 being 的饥饿度再抬高它，`resource_system` 先读存量再扣减）。早期版本把"同一系统内两列表相交"当成自相矛盾拒绝，结果是系统被迫在 `reads` 里撒谎（把实际读的段留空），声明失去意义。现行规则只管**跨系统**冲突：同一 stage 的两个系统之间，`writes ∩ writes`、`writes ∩ reads`、`reads ∩ writes` 任一相交即为 `ParallelConflict`；冲突本身不报错，只有当事系统声明 `parallel_safe: true` 时才拒绝（`RegistryError::ParallelUnsafe`）。JOB-0004 那批的六个系统全部 `parallel_safe: false`（此后新增系统沿用同一约定，今天 47 个出货系统无一声明并发安全），串行执行，冲突清单由 `SystemRegistry::parallel_conflicts()` 可查、也被测试钉住（当前 887 条）。
- 系统注册表在编译/启动时构建并校验：`SystemId` 唯一、`stage` 合法、`StateLens` 已登记、`cadence.ticks() > 0`（零周期会让系统永不运行，属于配置错误而非"停用"）、`parallel_safe` 不得与同 stage 的冲突共存。
- 系统新增/排序变化必须增加对应 deterministic version 或 golden 迁移说明。

### 4.3 提交顺序

同一 tick 的变更按以下稳定键提交：

```text
(stage, system_id, aggregate_kind, entity_id, mutation_sequence)
```

`mutation_sequence` 由系统内确定性循环生成，不能来自并发完成顺序。提交失败必须整 tick 回滚，不能留下半批事实。

## 5. RNG 与确定性数学

### 5.1 RNG

> 状态：JOB-0002 已冻结，以下为契约，不再是候选。

- **分组函数：Philox4x32-10 是默认。** `Threefry4x32-20` 在 crate 中存在但**不是默认**，仅保留为对比/回退参考；调用点不得自行切换。
- 抽取 API 必须接收完整键，键组合已冻结：

```text
RngKey = (world_seed: u64, system_id: u16, entity_id: u128,
          tick: u64, purpose: u16, draw_index: u32)
size_of::<RngKey>() = 64 bytes
```

- `purpose` id **1..=20** 是封闭登记表；其唯一性与稠密性由编译期检查/测试强制。
- `draw_index` 是键的一部分：连续抽取靠改变 `draw_index` 得到不同值，不推进共享状态；因此增加一个系统的随机调用不会改变另一个系统的序列。
- 禁止在创建随机源时只传 seed，然后靠调用顺序获得不同值。
- `purpose_id` 必须登记在枚举中；复用 purpose 造成序列相关的问题需评审。
- 生成器对 planet/entity 使用派生键，保证并行分片与顺序生成一致。

**已知答案证据（KAT）**

- crate 复现 Random123 仓库 `tests/kat_vectors` 与 `tests/old_kat_vectors` 的 **188** 条官方 KAT 向量。
- Philox4x32-10 零输入输出：`6627e8d5 e169c58d bc57ac4c 9b00dbd8`。

**吞吐证据（单机实测）**

- 参考机 i5-14600KF，release + LTO fat，10M ops：Philox **7.5 ns/op**（约 133 Mops/s）对 Threefry **20.7 ns/op**（约 48 Mops/s），即 **2.75-2.95x**；依赖链延迟 **14.4 ns** 对 **30.8 ns**。

**未验证（不得当成已证）**

- 跨平台 bit 一致目前是推断，未实测：只有 x86_64-windows-msvc 上跑过。
- 未跑 TestU01 / PractRand 统计测试套件。

### 5.2 数学

- 进入裁决的算术必须定义溢出、舍入、饱和和负数处理。
- 使用固定实现的三角函数/指数/对数/开方包装；不得让平台 libm 差异无声明地进入权威状态。
- 世界生成输出在写入状态前量化；量化边界要有性质测试。
- 跨平台确定性以 Windows/Linux CI 的 canonical bytes/hash 为门禁。

### 5.3 命名派生（JOB-0003 冻结）

实现：`crates/world-gen/src/naming.rs`（30 个单测）。数据：`assets/content/rules/naming.json`、`assets/content/names/patterns.json`、`assets/content/names/syllables.json`。

- 名字不是资产，是**确定性派生**：`NameResolver::new(&ResolvedContent)` 在构造期一次解析，之后 `generate(channel, &mut RngStream)` 与 `generate_from_key(channel, key)` 必须给出同一结果。构造期失败好过第 1000 个名字时才失败。
- 候选 pattern = 通道 `pattern_ids` ∩ 原型 `archetype_patterns` ∩ `pattern.used_for` 含该通道 ∩ `weight > 0` ∩ 形状与 phonotactics 有交集 ∩ 存在可行音节数。**交集为空即拒绝（`NoUsablePattern`），不回退到通道全集**——静默降级会让一个原型悄悄说出别的原型风格的名字。
- 音节数在 `[max(pattern.min, channel.min, global.min), min(pattern.max, channel.max, global.max)]` 内均匀抽取；每音节抽形状后取 onset/nucleus/coda，coda 等于 `open_syllable_marker`（`"-"`）表示无 coda；命中 `forbidden_onset_coda` 重抽，上限 32 次；音节间插入 `pattern.separator`；整名超出 `global_bounds` 的字符/音节范围则整名重抽，上限 16 次。两个上限都**报错而非返回近似名**。
- `TitleCase` **按分隔符逐词**首字母大写（空分隔符＝一个词＝一个首字母）。因此 `exotic_flowing`（`'` 分隔）产出 `Ka'Li'No` 是忠于声明的语义；若要改外观，改数据或改 `Capitalization` 的定义，不要在渲染处打补丁。
- 全部整数运算，无浮点、无 HashMap 迭代、无时钟读取（边界检查器强制）。加权和用 `i64` 累加并检查溢出。
- **跨文件不变量**：11 个原型 × 5 个通道的候选交集都非空，由 `crates/world-content/tests/embedded.rs` 的 `every_archetype_can_name_every_channel` 强制；清单哈希证明不了这条，只有测试能证明。JOB-0003 期间正是在这里抓到 8 个原型缺通道的真缺陷（见 task contract「内容包修订」）。

## 6. Command、Proposal、Event

### 6.1 Command

```text
CommandEnvelope {
  schema_version, command_id, world_id, expected_revision,
  issued_at_tick, source, kind, payload
}
```

处理顺序：

1. schema 与权限校验。
2. `command_id` 幂等检查。
3. `expected_revision` 检查；过期则返回 `STALE_REVISION`，由 UI 刷新后重试。
4. 语义预校验，不产生部分写入。
5. 记录到输入段，在下一 tick 的开始应用。
6. 返回 `accepted`（带实际应用 tick）；保存是另一用例。

`command_id` 的幂等分三层（R31/R43/R59/R60/R63）：同一会话由 `decided_commands` 返回第一次的结果；新进程打开世界时先读 `inputs/commands.decisions`（R63），按 `command_id` 还原第一次的 `CommandOutcome`（`Accepted` 带 kind 与原 `decided_at_tick`，`Rejected` 带 code 与 detail），再注入 `inputs/commands.wcin`，同一 id 再提交只返回原裁决、不重新裁决、不排队、不写事实；只有内存裁决与持久裁决都没有、但历史里已有同 id 时才落到 `DUPLICATE_COMMAND`。重复 id 的 CLI 语义因此是“返回原 `ACCEPTED`、`commands_applied=0`，但仍推进请求的 `ticks`”，与 R60 的“拒绝且不推进”不同。

命令日志的写入顺序是「追加日志 → 推进 tick → 保存快照」（R62）。日志写失败时世界不推进；日志写成功而推进/保存失败时，日志尾部会领先快照。快照 tick 是提交水位：打开世界只注入 `issued_at_tick < 快照 tick` 的记录（`CommandLog::load_committed`），达到或晚于水位的记录视为未提交，不进入会话。这个规则不往快照里加字段，也不改单条记录格式。

活动段是 `inputs/commands.wcin`；超过 `COMMAND_LOG_MAX_BYTES = 1 MiB` 时改名为 `inputs/commands.NNNNNN.wcin`，再新建活动段。`load()` 按段号升序读归档段、最后读活动段，对调用方仍是同一条有序输入历史；`worldctl replay` 从更早基线重放时读全部段（包括基线 tick 上尚未落地的那一条）。单条记录仍是 `len(u32) + postcard(CommandEnvelope)`，版本仍为 1。

命令日志的只读诊断走 `worldctl info.command_log`（R61/R62）：`status` 是 `missing` / `ok` / `truncated` / `invalid`，并给出所有段的合计 `bytes`、合计 `records`、`unique_command_ids`、`duplicate_command_id_count`、首末 `issued_at_tick` 与 `unparsed_bytes`。`truncated` 表示头部可读、末尾记录不完整，`invalid` 表示头部或某条记录无法解析；两者都**不会**让 `worldctl info` 失败，也**不会**改变 `CommandLog::load` 的严格拒绝：`worldctl command` / Studio 打开世界仍会拒绝这份日志。诊断不修复、不截断、不合并段，只把现状变可见。

裁决台账是 `inputs/commands.decisions`（R63）：magic `WCDECSN\0`、版本 1，逐条 `len(u32) + postcard(CommandDecisionRecord)`；每条记录原样保存命令信封，裁决只记 `Accepted{kind, decided_at_tick}` / `Rejected{code, detail}`，不复制 `ChangeSet`。`load_committed(baseline)` 对已接受记录只保留 `issued_at_tick < 快照 tick`，拒绝记录不受水位限制（拒绝不改变世界，是同一 `command_id` 的幂等墓碑）；写入按 `command_id` 去重，坏记录/截断/重复 id 均报错。推进顺序因此是「裁决台账 → 命令日志 → 推进 → 保存」，已接受记录用快照 tick 过滤水位。

提交者审计是 `inputs/commands.actors`（R67）：magic `WCACTOR\0`、版本 1，逐条 `len(u32) + postcard(CommandActorRecord)`；每条记录 `command_id`、`user`、`role`、`authenticated`、`accepted`、`code`、`kind`、`issued_at_tick`。它与命令日志、裁决台账是三份独立旁证：不进入世界状态、不参与 `state_hash`、不改 `CommandEnvelope` 或 `commands.wcin` 的字节布局。被拒绝的提交也记录（审计要能回答“谁尝试了什么”），按 `command_id` 去重（重试不覆盖第一次），坏记录/截断/重复 id 严格报错。审计写失败时整次提交返回 `INTERNAL`，并用 `WorldSession::withdraw_command` 撤回本会话刚裁决的命令（队列、待写台账、输入历史与计数，R68）；只有本次提交新增了 `fresh_decisions` 才撤回，同一 `command_id` 的重复提交不会误删先前已接受的命令，修复故障后同 id 可重试。`worldctl info.command_actors` 只读报告存在性、字节数、记录数、不同用户与最后一条；`info.access` 报告用户目录是否存在、用户数与 `missing` / `ok` / `invalid`。

访问身份分两层（R63/R67）。没有 `<world>/access/users.json` 时是 R63 兼容路径：`WORLD_ACCESS_USER`（缺省 `local`）声明名字，`WORLD_ACCESS_ROLE` 未设时是 Operator；显式 `observer` / `readonly` / `read-only` 是 Observer，`operator` / `owner` / `write` 是 Operator，无法识别时按 Observer 处理。文件存在时必须同时提供 `WORLD_ACCESS_USER` 与 `WORLD_ACCESS_TOKEN`；未知用户、错 token、坏 JSON 或不支持的 `schema_version` 一律 `PERMISSION_DENIED`，**不回退**到环境角色。用户目录只保存 token 的 BLAKE3 摘要（`token_blake3`），不保存明文；`worldctl access --action init|add|list` 管理它，`add` 在已有用户时要求已认证的 operator。Observer 在解析请求前拒绝命令，并拒绝推进、保存与建世界；`Workspace::advance_world` 和命令入口都按世界身份复核，因此同一个进程里不同用户可以有不同的角色。这不是 OAuth、网络认证或多租户安全：能改世界目录的人本来就能改 `users.json`。

规则命令不允许携带任意表达式或脚本。配置类能力用封闭枚举，未知 kind 拒绝。

### 6.2 Proposal

```text
ProposalEnvelope {
  schema_version, proposal_id, world_id, base_tick, expires_at_tick,
  context_hash, source, subject_id, kind, payload
}
```

- `source` 区分 `model`、`local_fallback`、`user`。
- 校验：schema、权限、subject 存在、context hash、到期、预算、领域不变量。
- 接受后生成一条已接受事实，写入输入段；过期/上下文变化返回 `STALE_PROPOSAL`。
- 同一 proposal_id 重复到达只允许一个结果，其他返回已有终态。
- 原始文本只能用于展示/审计，不能直接成为结构化状态字段。

### 6.3 Event

```text
EventEnvelope {
  schema_version, event_id, world_id, tick, sequence,
  kind, actor, subject, payload, caused_by,
  place
}
```

- event 是已发生事实，消费者不能修改。
- event schema 消费者与生产者分离；增加字段必须兼容，删除/改义需要版本升级和迁移。
- `place`（JOB-0087）是「这件事发生在哪里」，**由内核在事件提交那一刻从世界状态里读出并永久写入**，不允许读侧拿 subject 的当前位置倒推：人的位置会变，倒推会把「当时在渡口」写成「现在在渡口」。
  - 三种 subject 各有规则：`Location` → 它自己；`Being` → 该生灵此刻所在的地点（死人的记录不删除，所以死亡事件仍定位到死亡地点）；`Region` → 该区域。
  - 其余 subject（派系、物种、星辰……）在切片里没有位置，记 `None`：一条派行政令可以同时落在所有地点，硬挑一个就是编造。
  - 值的类型是 `EntityId`，既可能是 Location 也可能是 Region，判别方法是拿它去地理数据里查（两类 id 位模式不相交），契约里不额外造一个 `place_kind` 词汇。
  - 写入口只有一处：`world-sim` 的 `event::append`。系统不再各自传递位置。
- 高频事件不等于 UI 通知；投影层按需要聚合、节流和保留。

## 7. 会话与时钟

- `WorldSession` 拥有 `WorldState`、系统注册表、输入队列、projection builder、snapshot coordinator。
- 专属模拟线程执行 loop；Tauri/Agent 只发送 command 并接收状态/事件。
- 一个 session 同时最多有一个 tick 在运行；配置加载、重放、快照恢复通过 session 状态机串行化。
- 状态机至少包含 `Loading / Ready / Running / Paused / Backpressured / Saving / Failed / Closed`。
- `close` 必须明确是否 flush；UI 卸载不能隐式销毁 session。
- 调速改变 pacer 的目标 tick 速率；暂停不消耗逻辑 tick。恢复不补暂停期间的 tick。
- 自动保存请求在 tick 边界处理；未完成的保存不阻塞下一 tick 的只读计算，但提交顺序必须明确。

### 7.1 世界本地历（CAP-017，JOB-0003 冻结）

实现：`crates/world-domain/src/calendar.rs`（18 个单测）。语义如下，后续 job 不得在单个批次里改。

- `WorldClock { day_length_ticks: u32, ticks_per_hour: u32, days_per_year: u16, epoch_name: String, epoch_start_tick: Tick, time_zone_offset_ticks: i32 }`。
- 投影顺序：`local_tick = world_tick + time_zone_offset_ticks` → `elapsed = local_tick − epoch_start_tick` → `day_index = elapsed / day_length_ticks` → `year = day_index / days_per_year + 1`。**时区偏移在纪元减法之前应用，因此 `epoch_start_tick` 是本地 tick 坐标**；取整只发生在整日边界，不产生分钟级回绕。
- 非法历法由 `validate()` 显式拒绝，不静默修正：三个字段为零、`ticks_per_hour` 不整除 3600（否则 1 tick 不是整数秒）、`day_length_ticks` 不是 `ticks_per_hour` 的整数倍（每天必须是整小时）、每天小时数超过 255（`hour` 是 `u8`）。**日长不必是 24 小时的倍数**——40 小时日是合法世界。
- 纪元之前的 tick 返回 `CalendarError::TickOutOfRange`，不回绕；超出 `LocalDateTime` 可表示范围返回 `NotRepresentable`；`Tick::MAX` 不得 panic。
- `days_between(a, b) -> Result<i64, CalendarError>`：跨纪元前 tick 用负日号，符号按本地日边界向下取整。
- **首版没有"月"的概念**（只有 `year / day_of_year / hour / minute / second`）。月与季节命名**尚未实现**：L6 目前只输出 `event_count`/`fate_anchor_count` 两个计数，不做任何命名。把"月与季节命名"留给叙事层是有意的分层取舍，但它是待办而不是已交付能力，归属后续叙事批次（JOB-0009），不要据此认为历法层缺了东西。
- **R33 起增加真实公历投影（只读，不改上面的 `WorldClock`）**：`crates/world-domain/src/civil.rs` 以 **1978-01-01** 为纪元（Alptal 校准数据起点），把 `(clock, tick)` 展开成 Gregorian `年-月-日`、ISO 星期与年内日序。闰年按 4/100/400 规则（2000 闰、2100 不闰），月长 28/29/30/31。它与 `WorldClock.year` 并存但语义不同：`WorldClock.year` 是世界内固定 365 天的年编号（RNG 与年窗口用），`CivilDate` 是现实参照坐标（展示与校准用）；两者都从 tick 派生，tick 仍是唯一权威。不改 schema、不改 `state_hash`；多世界各自配纪元要动 `WorldMeta`，留给后续。入口是 `worldctl info` 的 `civil_date`/`civil_weekday`/`civil_day_of_year`。
- **R34 起增加太阳时间投影（只读，纯函数）**：`crates/world-sim/src/astro.rs` 给定 `CivilDate` + `GeoPoint`（经纬度）+ UTC 偏移分钟，用 NOAA 简化式（太阳赤纬 + 均时差 + 时角）算日出、日落、太阳正午、昼长与指定时刻太阳高度；日出阈值 `90.833°`（含 34′ 折射 + 16′ 日面半径）。极昼/极夜返回 `PolarState::PolarDay`/`PolarNight`，日出日落为 `None`，不编造时间。三角函数走 `world_math`，不用平台 `libm`；浮点只用于展示投影，不进入裁决。不写状态、不改 schema/`WorldClock`/`state_hash`。入口是 `worldctl astro --lat --lon --date [--tz-minutes] [--minute]`。**经纬度不是世界坐标**——v1 由调用方给，或取自 `geo.rs` 的 15 个气候代表城市。极圈边缘日（太阳午夜/正午高度距阈值 <2°）误差可达十几分钟，见 `jobs/r34-solar-time/verification.md` §4。
- **R35 起城市带坐标与时区（schema 31→32）**：`CityReference` 末尾追加 `utc_offset_minutes: i16`（标准时固定偏移，不含夏令时）；`City.reference` 从“只展示”升级为“太阳投影的坐标与时区来源”，仍是 SEEDED 的作者参照（15 个气候代表城市，不是导航坐标）。`world_sim::astro::city_solar(clock, tick, city)` 给出该城在给定 tick 的 `CivilDate` + `Daylight`；城市无 `reference` 返回 `NoReference`。入口 `worldctl astro --world-dir <dir> --city <name|id>`。`SUPPORTED_SCHEMA_VERSIONS` 同步为 `&[32]`，31 及更旧快照拒绝。
- **R36 起增加节气与月相投影（只读，纯函数）**：`fate-engine::almanac` 复用八字月柱的定点太阳视黄经求 24 节气（交节二分到分钟）与平均朔望周期月相；`world-domain::civil::civil_time_at` 给出公历日期 + 本地时分秒；`world-sim::almanac::sky_watch(clock, tick)` 把三者合成 `SkyWatch`。只支持 24 小时本地日，其它日长返回 `NonStandardDay`。不写状态、不改 schema/`state_hash`；入口 `worldctl almanac --world-dir <dir> [--tick N]`。月相是近似（平均周期），不是星历。
- **“首版没有月”仍是 `WorldClock` 的事实**：`LocalDateTime` 仍只有 `year/day_of_year`；月与星期只出现在 `civil` 投影里。季节命名仍未实现。
- 全部为整数运算（`i128`/`u64` + `checked_*`），禁止浮点，禁止 `Instant::now`/`SystemTime`（边界检查器同时强制）。

### 7.2 原型预设与文明/智人语义（JOB-0003 冻结）

生成期的"世界像不像活的"由四个彼此独立的开关决定，它们的组合是合法的、不是互相兜底。

**一个事实只有一个家**：这些开关曾经同时存在于两张表里——代码表 `crates/world-gen/src/config.rs::Archetype::preset()` 与内容包 `assets/content/templates/world.json` 的 `archetypes[].preset`——而没有任何检查保证它们一致。`WorldRecipe::merge` 静默采用代码表，于是内容包里的那几份是死数据，`custom` 已经漂移（内容包写 `narrative_zoom: "regional"`、`sapient_species_count: 0`，代码表写 `Global`/`1`）。JOB-0004 审计发现后按"结构规则归代码、虚构意图归内容"拆开：内容包的 `preset` 现在只剩 `civilization_expected` 与 `sapient_species_count_mode` 两个字段，其余搬去代码表并与 `Archetype` 枚举一起编译、一起单测。

| 字段 | 位置 | 含义 |
|---|---|---|
| `allow_sapient` | 代码表 `Archetype::preset()` | 这个原型是否允许出现智慧物种。`false` 时 L4 不把任何物种选为智人：`Biosphere.sapient_species` 为空、`first_sapient()` 返回 `None`、L5 因此建不出社会。注意它**不等于**"`can_be_sapient` 模板不得作为区域物种出现"——"能成为智人"是物种属性，"本世界出现了智人"才是这个开关控制的事，所以"有潜力却从未醒来的物种"是合法世界。 |
| `sapient_species_count` | 代码表 `Archetype::preset()` | 想要几个智人物种。**想要不等于得到**：实际数量受合格候选数、`species_cap` 与全局去重约束，`ZoneRoster`/`Biosphere.sapient_species` 报告实际值。 |
| `sapient_species_count_mode` | 内容包 `preset` | 上面那个数字怎么读：`Fixed` 逐字采用；`Random` **忽略**它，改为在 `1..=sapience_rules.max_sapient_species` 上均匀抽取。出厂十一个原型全是 `Fixed`——若 `Random` 生效，recipe 上显式设置的 `sapient_species_count` 会被静默覆盖，违反"显式设置的字段永远赢"这条合并规则。`Random` 保留给未来的作者，并由单测直接覆盖而不再由出厂数据覆盖。 |
| `civilization_expected` | 内容包 `preset` | 这个原型是否期望出现文明。**与 `allow_sapient` 正交**：可以有智人而无文明（"前文明"状态），也可以要求文明但没有智人（那种情况下 L5 无法建立社会，属于内容数据错误，由测试而非静默降级暴露）。 |
| `species_cap` | recipe | 一个世界最多多少个物种（全局，非每区域）。默认 64，上限 1024。默认值刻意高于 `species_count_by_climate` 十五个区的上限之和（52），使全局上限成为安全边界而不是实际约束；早先的默认值 8 会让整个星球最多只有八个物种，几乎每个区域都被截断，`species_count_by_climate` 沦为装饰。 |

- **社会存在性判据**（L5）：`biosphere.first_sapient().is_some() && recipe.allow_sapient && recipe.sapient_species_count > 0 && content.archetype.preset.civilization_expected`。四个条件必须同时成立；缺少 `civilization_expected` 这一项会让"有智人的荒芜世界"被迫生成文明。
- **前文明原型是有意的**：`binary_star`、`desert_world`、`dying_earth`、`ice_world`、`ocean_world` 出厂即 `civilization_expected = false`——它们有智人物种但没有社会，`population()` 返回 0。这是旧引擎也建模过的状态，不是遗漏；`custom` 出厂为 `true`（中性默认不得替你决定"没有文明"）。
- **`species_count_by_climate` 是每区域上限，不是保证**：`species_count_by_climate[i]` 对应 `climate_codes[i]`（按位置，没有 climate 键），表示一个该气候区域**最多**尝试容纳多少物种；全局去重与 `species_cap` 命中时实际数量会更少，`ZoneRoster` 同时记录 `target` 与 `species`，缺口是显式可见的。
- **食物网合法性是构造性的**：物种按营养级顺序放入区域（生产者 → 初级消费者 → 次级消费者/顶级/分解者），捕食者只有在同区域已存在其可食猎物（`diet_prey_matrix[diet][prey] == 1`）时才可放入；因此"区域里有食肉动物但没有猎物"这种状态不可能被生成，而不是生成后再校验。
- `trophic_biomass_share_bp` 是**全局生态常数**（一次求和为 10000），不能用来区分世界；它属 JOB-0007 生态域的输入，L5 人口公式用物种丰富度而非它。

## 8. ModelPort 与 AI 队列

### 8.1 ModelPort

`crates/model-client` 是所有模型调用的唯一入口：

```rust
#[async_trait]
pub trait ModelPort: Send + Sync {
    async fn complete(&self, req: ModelRequest, cancel: CancelToken) -> Result<ModelResponse, ModelError>;
    async fn health(&self) -> ModelHealth;
}
```

- `ModelRequest` 包含 `request_id/messages/model/sampling/json_schema/timeout/priority/metadata`。
- 不包含密钥、数据库句柄、WorldState 引用。
- provider 可以是本地 llama-server 或未来经授权的云端；业务模块不感知 HTTP。
- 响应包含文本、usage、finish reason、模型/配置标识、延迟分解；错误使用稳定 code。
- 流式事件通过独立 channel/port，不改变 complete 的语义。

### 8.2 World AI 队列

- 队列键：`(world_id, subject_id, proposal_kind)`；同键默认合并/去重，避免每个 tick 重复请求。
- 优先级、最大并发、每 tick 预算、世界日预算、超时、过期、取消都是显式字段。
- 请求上下文由 `world-ai` 构造，带最小必要信息和来源 hash；禁止把完整世界或隐私字段发给模型。
- 结果只创建 proposal，不直接写世界。
- 模型离线时生成本地确定性 fallback proposal 或明确跳过；状态对 UI 可见。
- 回放注入已接受事实，不调用 ModelPort。

## 9. 存储契约

### 9.1 磁盘布局

```text
<app_data>/worlds/<world_id>/
├─ world.sqlite
├─ snapshots/<blake3>.wcsnap
├─ inputs/<first>-<last>.wcin
├─ narrative.sqlite        （JOB-0009 第二批：模型散文旁路，不进快照、不进 state_hash）
├─ exports/
├─ logs/
└─ artifacts/
```

精确 app data 根由 JOB-0001 选择并记录；业务代码不硬编码用户主目录。

**便携包数据目录（JOB-0050 / CAP-116）**：桌面宿主的唯一入口是 `apps/studio/src-tauri/src/lib.rs::resolve_data_dir`，所有 `get_app_info`、`list_worlds`、投影、叙事、导出导入命令都从这里取得同一个路径。覆盖顺序固定为：

1. `WORLDCREATION_DATA_DIR` 非空白时优先；绝对值原样使用，相对值相对 `studio-host.exe` 所在目录解析；
2. 否则若 exe 目录下存在**文件** `portable.marker`，使用 `<exe_dir>/data`；
3. 否则使用 Tauri 的 `app.path().app_data_dir()`（当前 identifier `com.worldcreation.studio`）。

marker 是显式开关，不以“目录是否可写”猜测便携模式：安装目录只读时不能静默把用户数据换到另一处。每次解析记录 `studio: data_dir source=<environment|portable|default> path=<dir>`，便于诊断；`tests/packaging/portable-bundle.ps1` 对便携腿断言 `data_dir`、真实 `list_worlds` IPC，以及 per-user 目录指纹未变。便携门禁不打 zip，也不改变 sidecar/model 的查找契约；CAP-116 其余签名、更新服务器、真实旧版本回滚与真实版本迁移仍未完成。

**这条树形图由代码拥有，不由调用方各自拼路径。** 自 JOB-0004 起，`crates/world-store/src/layout.rs` 是唯一写下这些名字的地方：`WorldPaths::under_data_dir(data_dir, world_id_hex)` 给出 `<app_data>/worlds/<world_id>`，`paths.index()` / `paths.snapshots()` 喂给 `SqliteSaveSink::open`，常量 `WORLD_INDEX_FILE` / `SNAPSHOT_DIR` / `INPUT_DIR` / `EXPORT_DIR` / `LOG_DIR` / `ARTIFACT_DIR` / `SNAPSHOT_SUFFIX` / `INPUT_SUFFIX` 从 crate 根部再导出。

理由不是整洁癖：`docs/dependency-rules.json` 给 world-store `database_scope: world_only`，而 `just check-boundaries` 把这条加强为「除 world-store 外任何模块都不得**写出**数据库文件名」。规则正确，但它一度让调用方没有合法方式构造要传给 `SqliteSaveSink::open` 的路径 —— 于是 `studio-host` 与 `worldctl` 各自声明了一份 `INDEX_FILE = "world.sqlite"`，边界检查器随即把两处都判为违规。**重复字面量才是缺陷，检查器只是发现了它。** 布局一旦变更，只改这一处。

### 9.2 快照

容器格式已由 JOB-0002 冻结；**payload schema 当前为 31（R29）**，老版本一律拒绝，没有 migrator。下表的早期条目只保留到 9，`10 → 31` 的完整清单以 `crates/world-domain/src/version.rs` 的 `SchemaVersion::CURRENT` 文档注释为唯一权威，不在本文件复制：

- `1 → 2`（JOB-0005）：`world-sim` 的 `Society` 加了 `intents` 映射。
- `2 → 3`（JOB-0007）：`Economy` 加了 `markets`/`recipes`，`Polity` 加了 `treasury`。
- `3 → 4`（JOB-0008）：`Society` 加了 `factions`，`Civilization` 加了 `stage`/`stage_since`/`discovered`。
- `4 → 5`（JOB-0009）：`Society` 加了 `intents_decided_at`，`Narrative` 加了 `minds`/`anchors`。
- `5 → 6`（JOB-0064）：`Region` 加了 `x`/`y`，即运输网络量距离用的世界栅格。
- `6 → 7`（JOB-0073，OPEN-25）：`Narrative` 加了 `archived_through`/`archive_digest`，叙事归档的水位与链摘要。
- `7 → 8`（CAP-044）：`Economy` 加了 `purses`，每个生灵一个钱包。
- `8 → 9`（JOB-0087）：`EventEnvelope` 加了 `place`。事件存在 `Narrative` 里，所以事件布局变化同样是世界布局变化。

postcard 是位置编码：老字节在新布局下**不会报错，会解成貌似合法但错位的值**，所以布局一变就必须升版本号并拒绝旧版本。

- payload：**确定性二进制编码**，codec 为 `postcard`，`schema_version = 31`（`SchemaVersion::CURRENT` 是唯一权威，快照头与领域 wire 同源，`world-sim` 的 `STATE_SCHEMA_VERSION` 由它派生而不是另写一个数字）；canonical JSON 只用于 debug dump、导出与人工 diff，不进入提交路径，也不作为快照的内容身份。
- 文件头恰好 **55 字节**：

```text
magic(8) | format_version(u16) | codec(u8) | schema_version(u32)
| payload_hash(32) | payload_len(u64)
```

- `payload_hash = blake3(未压缩的 payload 字节)`；内容身份与未来是否压缩无关。
- **v1 不压缩。** 以后增加压缩必须使用新的 codec/tag，且不改变 payload 身份。
- `SUPPORTED_SCHEMA_VERSIONS = &[21]`；读到一个不在表里的头一律 `SNAPSHOT_VERSION_UNSUPPORTED`，不猜测字段。表结构版本（SQLite `schema_migrations`，`INDEX_SCHEMA_VERSION = 1`）是另一个数字，不可混用。
- codec 字节值：`1 = postcard`（v1 冻结默认）、`2 = bincode`（仅 debug/测量基线，**永不进入提交路径**）。
- 禁止 `serde_json` 进入提交路径；字段顺序、集合排序、整数格式、浮点量化全部固定；空值不用 `null` 与缺失混用。
- 生成快照后重新读取并验证 hash 才算可提交。
- JOB-0002 出口要求：同场景 JSON 与二进制基准、跨平台 hash 一致 CI、以及 `N → N+1` 的迁移往返测试；其中跨平台 hash 一致尚未实测，见 §5.1 未验证项。

**体积证据（三次运行，每次字节完全相同）**

- bincode/postcard 体积比：**1.057x**（1 KiB 对象，1176 个）、**1.117x**（单个 1 MiB 对象）、**1.129x**（84 个 1 MiB 对象：66.59 MiB 对 75.20 MiB payload）。

**计时证据：不可用，已撤回**

- 计时不能作为证据：区间互相重叠，赢家在不同轮次之间翻转，因为机器同时在编译。此前宣称的 27% / 74% 速度优势已撤回。

**为什么选 postcard**

- payload 更小（确定性事实）；计时中性；配置面更小；`bincode 3.0.0` 上游是 tombstone 发布，只剩 `compile_error!` 且没有 serde feature，因此只有 `2.0.1` 可用，必须精确 pin。

**Windows 替换语义**

- 快照替换使用 `std::fs::rename`（Windows 上即 `MoveFileExW` + `MOVEFILE_REPLACE_EXISTING`）；`ReplaceFileW` 需要 `unsafe`，而本 crate 禁止 `unsafe`。这是 `10` §7 记录的 fallback 路径，属已知偏差，不是疏漏。

### 9.3 SQLite

最小表职责：

```text
worlds(id, name, path, created_at, current_revision, current_snapshot_hash, ...)
saves(save_id, world_id, label, snapshot_hash, revision, created_at, kind, ...)
input_segments(segment_id, world_id, first_tick, last_tick, path, hash, ...)
operations(operation_id, kind, state, progress, error_code, created_at, finished_at)
schema_migrations(version, applied_at, checksum)
```

- 不在 SQLite 中存每个 being 的逐 tick 状态。
- projection 表必须可以从当前快照重建。
- 事务提交指针后才发 `SaveCommitted`。
- 删除/清理是独立操作，默认保留上一代快照和输入段。
- Agent Runtime 的 run/session/trace 落在 `<data_dir>/agent/agent.sqlite`，该文件的唯一 owner 是 `world-store`（JOB-0061）；runtime 本身 `io_free`，不能写 world 表。

### 9.4 输入段与回放

- 输入段按 tick 范围不可变；写入后计算 hash。
- 回放输入 = 初始快照 + 全部 command + 已接受 proposal + 显式管理操作。
- 回放期间禁止模型、网络、系统时间和未登记环境输入。
- 每个 N tick（N 可配置）生成对比 hash；不一致立即定位首个分歧 tick 和系统。
- 回放结束状态必须与保存快照的 payload hash（未压缩二进制字节的 `blake3`）一致。

### 9.5 模拟内核接缝（JOB-0004 冻结）

本节把 §4 的实现语义收敛成 `crates/world-sim` 的对外接缝：其他 crate 只能对这些名字编程，改名即快照破坏。与 §4 冲突时以本节为准。

**状态与序列化**

- `WorldState { meta, physical, ecology, economy, society, civilization, polity, narrative, system_state, material, rules, world_ruleset, hydro, water, health }` 十五字段，字段只能追加：`postcard` 按声明顺序编码，改顺序、删字段、换类型都等于换快照格式。后批次只能追加字段并同步 `SchemaVersion`；`hydro` 由 R4 追加（流域网格与土壤含水量），`water` 由 R6 追加（供水网与蓄水），`health` 由 R29 追加（`Health { immunity_until }`，本地日免疫到期）；三者都在末尾，`health` 是当前第十五字段。
- 序列化顺序即 `postcard` 声明顺序，`state_hash` 只由这一份字节决定，不经过 canonical JSON。

**系统**

```rust
pub trait System {
    fn meta(&self) -> &SystemMetaDescriptor;
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError>;
}

pub struct SystemContext<'a> {
    pub state: &'a WorldState,
    pub tick: Tick,
    pub rng: RngScope<'a>,
    pub events: &'a [EventEnvelope],
}
```

- `RngScope::stream(entity, purpose) -> RngStream` 用 `RngKey::from_parts(world_seed, system_id, entity_id, tick, purpose, 0)` 派生：`system_id` 已含在作用域里，系统拿不到别的系统的流；`draw_index` 从 0 起由 `RngStream` 自行推进。
- `SystemRegistry::new(Vec<Box<dyn System>>) -> Result<Self, RegistryError>` 校验：`SystemId` 唯一、`Stage` 合法、`cadence > 0`、同 stage 冲突不得与 `parallel_safe: true` 共存；**不**校验同一系统内 `reads ∩ writes`（读—改—写合法）；同 stage 内按 `SystemId` 升序执行（本批一律串行，注册顺序不是业务规则）。`parallel_conflicts()` 公开同一 stage 内两两的 `WriteWrite`/`WriteRead` 冲突，供并行调度前审计。
- `applier::apply(state, &ChangeSet, &ApplyContext) -> Result<ApplyReport, ApplyError>`：**先全量校验再落地**（范围、版本、不变量），任一失败整 tick 不落地、`WorldState` 保持原样；落地按 `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)` 稳定排序。
- `advance_once(state, &SystemRegistry) -> Result<TickOutcome, SimError>`，`TickOutcome { tick, revision, events: usize, mutations: usize, stage_timings: Vec<(Stage, u64)> }`。
- **`events` 是计数不是事件本体**：本 tick 追加的事件已在 `state.narrative.events` 里，再往 `TickOutcome` 放一份就是第二份真相，回放比对会分裂成两个来源。需要事件内容的调用方读 state 的 `next_sequence` 之后的尾部。`mutations` 含**本 tick 真正运行的**每个系统的 `SetLastRun` 记账写入（cadence 未到期的系统不运行、也不记账），故它衡量的是"落地次数"而非"业务变化次数"。
- **`stage_timings` 本批不是真实耗时。**确定性红线禁止 tick 路径读时钟，所以它只能装操作计数（每 stage 的系统数、mutation 数、事件数）。真实耗时不进 `TickOutcome`，只在 `benches/` 里量并写进 verification 的性能基线：把 `Instant::now()` 塞进 tick 既会被 deterministic-scan 判红，也会让回放结果依赖机器速度。
- `state_hash(state) -> [u8; 32]` = `blake3(postcard(WorldState))`，是回放比对的唯一指纹；存档的 `payload_hash` 由同一份字节算出。

**出货系统集（50 个 + 1 个非注册通道；R27 接入 `family_system`，R29 不加系统但扩展 `seir_system`）**

| 系统 | id | stage | cadence | reads | writes | 职责 |
|---|---|---|---|---|---|---|
| `calendar_system` | 1 | `CommitFacts` | 1 | `Meta`, `Physical`, `Society` | `Narrative` | 只在本地日边界追加 `calendar.day_boundary` 事件；**不**推进 `meta.tick`/`meta.revision`（那是 `advance_once` 的职责，系统写会与驱动写入重复），也不写 `last_run`（驱动统一发 `SetLastRun`）。读三段的理由：日边界事件要挂在一个具体主体上，得先查出星球/区域/地点/being |
| `needs_system` | 2 | `ResolveDomains` | 1 | `Society` | `Society`, `Narrative` | 饥饿/精力按 tick 衰减，整数 Q20，下限钳制；生命归零时追加 `being.died` 事件（JOB-0014 补的生产者，故 `writes` 含 `Narrative`；此前本表漏写这一侧） |
| `movement_system` | 3 | `DecideLocal` | 1 | `Physical`, `Society`, `Narrative` | `Society`, `Narrative` | 按意图一步到位地换地点（**v1 状态里没有坐标也没有邻接边**，所以"向最近食物点移动一格"无法成立：一步到位、按 id 决定目标，不留中间态）。`Forage` 与 `Move` 只在本 region 内挑（区域内有粮取最富、其余取 id 最小；全 region 无粮的 `Move` 才看全球）。`Socialize` 只在本 region 内挑**明显更热闹**且仍有座位的地点：目的地人数须 ≥ `原地人数 + SOCIALIZE_CROWD_GAP`（出厂 1 = 严格更吵）；全世界的「最热闹」会把每个 `Belong` 者赶到同一个山谷再散开，形成传送带（JOB-0091 实测抖动 7,277 → 1,884）。每 tick 把走法记成 `society.beings_moved`：**逐步记名**（每步 `from`/`to`/`being`，48 字节一步），一条最多 64 步，走得更多就拆成连续多条事件而不是截断，所以一个 tick 的走法既不丢步也不淹掉事件流；地图与投影把步折成区对（JOB-0092 建的目录，JOB-0093 改成逐步记名） |
| `resource_system` | 4 | `ResolveDomains` | 6 | `Physical`, `Society` | `Physical`, `Society` | 食物点按再生速率恢复、采集扣减，上限钳制 |
| `contact_system` | 5 | `Sense` | 1 | `Society` | `Narrative` | 同地点按 `EntityId` 升序取前 N 对生成接触事件（有界） |
| `narrative_system` | 6 | `CommitFacts` | 1 | `Physical`, `Society`, `Narrative` | `Narrative` | 每 tick 追加一条 `narrative.tick_digest` 摘要事件，载荷与 `chronicle_system` 共用同一个 `digest_payload`（24 字节 `tick(8) alive(4) births(4) deaths(4) accepted(4)`），不开 RNG、不做归约推理。它读 `cx.events`（`Narrative` 视角）并挑选摘要主体，故也读 `Physical`/`Society` |

| `agriculture_system` | 7 | `ResolveDomains` | 12 | `Physical`, `Ecology`, `Meta` | `Economy` | 按季节、气候带与生态产出把粮食入账到本地市场；季节由 `meta.clock` 推导，读 `Meta` 正是为此 |
| `production_system` | 8 | `ResolveDomains` | 12 | `Economy`, `Society`, `Narrative` | `Economy` | 按配方把投入转成产出（v1 只有研磨：粮 → 餐）；读 `Society` 是为了知道谁还活着、能做工 |
| `consumption_system` | 9 | `ResolveDomains` | 1 | `Economy`, `Society` | `Economy`, `Society` | 饥饿的 being 吃掉本地市场的餐，同时降低自己的饥饿度——一个系统同时写两侧，故两侧都在 `writes` 里 |
| `market_system` | 10 | `ResolveDomains` | 1 | `Economy` | `Economy`, `Polity` | 报价（存量越低价格越高，单 tick 变动 ≤ ±10%）并抽税入 `Polity.treasury`。**`writes` 含 `Polity` 不是笔误**：税确实落在那一侧，声明成只写 `Economy` 就是让 lens 表撒谎 |
| `population_system` | 11 | `ResolveDomains` | 24 | `Physical`, `Economy`, `Society` | `Society`, `Economy` | 按座位上限（`Location.food_capacity / 16`）与本地 `GRAIN` 市场存量出生；每次运行每地点最多 `MAX_BIRTHS_PER_LOCATION_PER_RUN` 个；**只出生不杀死**（死亡仍只由 `needs_system` 造成），id 由 `next_being_id`/`being_id_after(state, k)` 派生 |
| `faction_system` | 12 | `ResolveDomains` | 12 | `Society` | `Society` | 人口过 `FACTION_FORMATION_POPULATION` 且派系数 < `MAX_FACTIONS` 时成派；强度 = 成员数 × `STRENGTH_PER_MEMBER_BP`。**成员按 `being.id.counter() % factions.len()` 确定性划分**，故派系集合变动会重排全部成员（已知代价，有测试） |
| `technology_system` | 13 | `ResolveDomains` | 24 | `Physical`, `Society`, `Civilization` | `Civilization` | 按八级前缀阶梯发现下一个 `TechNode`（跨级由 `applier` 拒绝）；后四阶在本切片只进 `discovered`，不影响任何阶段门槛 |
| `civilization_stage_system` | 14 | `ResolveDomains` | 24 | `Society`, `Civilization` | `Civilization` | 按人口 + 科技双条件把阶段单向推一级（`Band→Tribe→Chiefdom→State→Empire`，严格不可逆，另写 `stage_since`）。`stage_unlocked(Band)` 恒为真 |
| `cognition_system` | 15 | `DecideLocal` | 1 | `Physical`, `Society`, `Economy`, `Narrative` | `Society`, `Narrative` | 为**本 tick 还没有意图**的 being 跑 `decide_intent` 七级优先级（死→Idle；命运锚；饥饿有食→Forage / 无食→Move；精力低→Rest；目标 Belong 且同地 ≥2 人→Socialize；否则 Idle），并把决策记进 `Society.intents_decided_at`。**必须与 `movement_system` 同 stage 串行**（movement 读意图、cognition 写意图），这是真实的 `WriteWrite` 冲突，不许消除 |
| `chronicle_system` | 16 | `CommitFacts` | 1 | `Society`, `Narrative` | `Narrative` | 每 tick 追加**至多一条** 24 字节结构化摘要（`tick(8) alive(4) births(4) deaths(4) accepted(4)`）。若本 tick 已有 `narrative.tick_digest`（`narrative_system` 在更早的 stage 已发），整轮跳过；不开 RNG、不写散文。`being.born` 由 `population_system` 产生、`being.died` 由 `needs_system` 产生（JOB-0014 补齐生产者），故 births/deaths 是真实计数，不再是常量 0 |
| `trade_system` | 17 | `ResolveDomains` | 1 | `Physical`, `Economy` | `Economy`, `Polity` | 把粮食从过剩市场（`stock > target_stock` 600）运到亏空市场。**路线是伪度量不是路网**：同 region 记 1 跳、跨 region 记 `1 + clamp(曼哈顿格距, 1, MAX_EXTRA_HOPS)` 并截断到 `MAX_HOPS = 4`（格距取 `Region.x`/`Region.y` —— 气候层在生成期给出的世界格点，JOB-0064 起；此前是 region 序号差，序号不是距离），按 `(hops, origin, dest)` 排序贪心，每路线每 tick ≤ 120 g。每跳损耗 `LOSS_PER_HOP_BP = 400`（4%，且至少 1 g，故 `transport_always_costs_at_least_one_gram` 成立），公会抽成 `LEVY_PER_HOP_BP = 200`（2%/跳）进 `Polity.treasury`，整轮汇总成一条 32 字节 `trade.clearing` 事件。读 `Physical` 只为拿每个市场的 region （路线伪度的唯一来源）。**只遍历既有 market**：没有市场的地点（如 `CLIMATE_YIELD_BP[13] = 0` 的 ice_cap，永无 harvest 故永无台账）它救不到，这是该 CAP 只判『部分』的首要理由 |
| `nature_world_system` | 18 | `DerivePhysical` | 1 | `Meta`, `Physical`, `Ecology`, `Narrative` | `Physical`, `Ecology`, `Narrative` | 自然层慢通道：地形与海拔分带、四季天气权重与极端天气、环境退化、灾害启停与 oldest-first 幂等折叠、瘟疫启停、文明等级派生（6 档，由总生物量得出） |
| `nature_life_system` | 19 | `ResolveDomains` | **12** | `Meta`, `Physical`, `Ecology`, `Society`, `Narrative` | `Physical`, `Ecology`, `Society`, `Narrative` | 生态交互：生物量增长与容量夹紧、捕食（栖息地门控 + 昼夜/追逐/兽群稀释/防御）、受伤与自愈、出生与混血（守恒由运行时自检对账）、迁徙（相邻门控、`from/to/count` 可追溯）、兽群个体观察（纯派生，不反写种群真源） |
| `law_system` | 20 | `ResolveDomains` | 1 | `Society`, `Economy`, `Polity`, `Narrative` | `Society`, `Polity`, `Narrative` | 采集犯罪成因（饥饿偷窃 → 有产袭击 → 逃税，均由既有状态派生）、按本地确定性规则裁决（罚金/监禁/无罪，饥饿超 `DESPERATION_HUNGER_BP` 的偷窃判无罪）、把判决与监禁事实写进事实日志；**每个 `(being, tick, crime)` 只裁决一次**，`LawReview` 复核通道遇到已裁决案件只回「已裁决」不再处罚（CAP-052 的最小验收）。监禁者由 `production_system`/`movement_system` 读 `Narrative` 侧事实后摘出生产与迁徙 |
| `information_system` | 21 | `ResolveDomains` | 1 | `Narrative`, `Society`, `Economy` | `Narrative` | 每 tick 至多产生一条消息（由饥饿、市场缺口、派系张力派生），沿接触与派系关系有界扩散：每跳最多推进一步、`hops` 上限截断、影响力逐跳衰减（定点 BP）；**同一个 `(message_id, being)` 只记一次**，故事件流里同一条消息不会每 tick 重复刷屏（CAP-054 的最小验收）。消息只活在 5 tick 窗口内，不做长期记忆 |
| `life_cycle_system` | 22 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 教育与心理、疾病与医疗、死亡级联全部走事实日志：教育阶梯八档**只升不降**（`the_education_ladder_never_goes_down`）、医疗记录 `prev_visit` 链恒指向更早且存在的 visit（4000 tick 可追溯）、疾病/创伤是 1..=4 闭集码 + `family` 字节（早期版本用 `(EntityId, u8)` 会把「关掉 code 0 的创伤」顺带关掉「code 0 的疾病」）。**没有 `age`/`health`/`mood` 字段**，教育门槛用能量 ≥ 2000 bp 代理、健康用 `energy/100` 代理、心情用「有未愈创伤 或 energy < 3000」代理——这是「旧引擎按 16..25 岁判教育」无法移植后的显式近似 |
| `underworld_system` | 23 | `ResolveDomains` | 1 | `Society`, `Narrative` | `Narrative` | **逐人**自由状态机 `FreedomState{Free,Bonded,Rebel,Manumitted}` × `FreedomMove{Bond,Revolt,Manumit,Rebind}` 恰 5 条合法边、身份状态机 `IdentityState{Outsider,Initiate,Member,Leader,Defected}` × 5 动作恰 8 条合法边且 `Defected` 是终态；日志逐条回放过 `transition()`/`identity_transition()`，表上任何一步非法即 panic。旧引擎 `SlaveryLaborEngine.ts` 只有群组级 `slaveCount`/`revoltRisk` 数字，这套逐人状态机是新结构；群组级的俘获比例 0.3、era 起义/解放概率、`revoltRisk` 公式均未移植 |
| `religion_system` | 25 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 教派、皈依、冲突、神化与 Dharma 阶段全部由**已提交事实折叠**得出（`ReligionLedger` 没有一个可变态字段，所以重启与重放改变不了答案）。**教派冲突不重复**由 `ReligionLedger::conflicted(a, b, year)` 回答——它扫的是日志，不是一个记忆集合（变异让它恒假即红）；**信仰状态可追溯**由 `belief_in(region, days_per_year, day)` 从 `religion.sect_founded` 起折叠皈依、神化与教派年龄。Dharma 只有 3 条边且无自环（`the_dharma_table_is_exhaustive_and_has_exactly_three_edges`），旧引擎「一旦终末就回不去」被改成可回退表。**缺口**：旧 `ReligionEngine.ts` 的 `revoltRisk` 联动与教派政治夺权未移植；神化只有「创立者死亡」一条路径 |
| `customs_system` | 26 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 区域习俗、禁忌违反、葬礼仪式与语言/文字阶梯。习俗是区域的**纯函数**（FNV-1a 派生），所以「映射完整」由一个查询表达：`missing_regions`/`undescribed_languages` 为空当且仅当每个区域都有记录；**违反事件有界**由 `violated_in(being, year_start_day, days_per_year)` 回答「每人每本地年至多一条」，变异把它改成恒假即被抓。文字阶梯 `next_script` 单调上行、到 `SCRIPT_CODE_MAX` 夹取。**缺口**：习俗不可随时间漂移（纯函数的代价）；文字混合/外来词未移植；葬礼只有「按仪式记录一次」，墓地子地点与继承争夺要写 `Location`，本批按「不升 SchemaVersion」舍弃 |
| `sports_system` | 27 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 竞技赛会、冠军、英雄、传奇与陨落。**赛果确定**：`contest_score(state, being, contest, day)` 是纯函数，平分按**低 `EntityId`** 裁决（且与 beings 的插入顺序无关，`a_level_field_is_won_by_the_lower_identifier_everywhere` 用「体力差 1 被天赋差 10 抵消」的真实黄平局验证）；**英雄状态与死亡一致**：陨落臂**每 tick 跑且不被概率门控**（它响应一个已提交的死亡，不是随机事件），`no_hero_ever_earns_a_deed_after_its_fall` 扫日志断言无 deed 晚于 fall。**缺口**：评分权重是自建形状而非旧权重移植（旧引擎冠军是均匀随机抽，为了「赛果确定」有意改掉）；英雄只有 `{Awakened, Fallen}` 两态，旧引擎「退役/封圣」未做；传奇是派生量不是记录 |
| `bureaucracy_system` | 28 | `ResolveDomains` | 1 | `Society`, `Physical`, `Polity`, `Narrative` | `Narrative` | 九品十八阶的任免、科举、考核、贪腐、党争（CAP-065）。**全部按日首或年初闸门**：科举每 3 个游戏年（`is_exam_year(year) = year.is_multiple_of(3)`）、考核在 `day == year_start_day`、贪腐「一年一次」用 `embezzled_in(year_start_day, days_per_year) > 0` 短路。**国库只在一个 ChangeSet 里写一笔**（`Mutation::AddPolityTreasury { delta: Money::new(-embezzled) }`），两笔会让账本依赖应用顺序。**没有官职字段**：`grade` 是从 `politics.appointment`/`politics.removal` 事实折叠出来的（`BureaucracyLedger::grade_of`），加到 `Being` 上就等于升 `SchemaVersion`。**缺口**：没有法庭/法条实体、罚款不入个人账户、无保释/假释/累犯 |
| `diplomacy_system` | 29 | `ResolveDomains` | 1 | `Society`, `Physical`, `Polity`, `Narrative` | `Narrative` | 使节、结果、联姻、条约（CAP-066）。**决策在季节边界，但「一年一次」的刻度从年初算起**——`YearWindow { day, start: year_start_day, days: days_per_year }` 打包传进 `write_missions`，否则窗口随季节滑动、同一对派系一年被派四次（集成层变异 M8 钉住）。六种行动按 `DiplomacyAction::ALL` 均分掷骰，`Accepted/Refused/Lost` 三态里**只有 `Accepted` 升温**（`only_an_acceptance_warms_the_pair`），关系是 `DiplomacyLedger::relation_between` 折叠 + 四季无往来向中立漂移。**缺口**：只有 stdio 级事实、无阵营实体、条约只在 `ALLIANCE_THRESHOLD=60` 触发、2,700 tick 里 `marriage`/`treaty` 再没被观测到 |
| `dynasty_system` | 30 | `ResolveDomains` | 1 | `Society`, `Physical`, `Polity`, `Narrative` | `Narrative` | 王朝四阶段、天命、改朝换代、内战（CAP-067）。**登基时必须写一条「天命存底」**（`politics.mandate`，`points = MANDATE_FOUNDING = 3 × 月增长`），否则 `mandate_of` 在没有事实时返回 `MANDATE_MIN`，而 `should_fall` 的第一分支就是「天命 == 最小 ⇒ 天命耗尽」，于是每座新王朝登基次日必亡（这正是集成测试抓到的缺陷一，见 `jobs/JOB-0041-politics-layer/verification.md` §5.2）。天命是**折叠**：每月 +5、每年骄奢 −10、疲惫时耗 30 撑一次（`MANDATE_RELIEF_MIN=80`），上限 100。**相位单向**：`DynastyTurn::from_event` 拒绝倒退或重复，已灭的房子 `current()` 永不返回。**缺口**：没有「天命转移给最强候选」之外的继承规则、无 UI/投影、旧引擎四阶段门槛是重构不是对齐 |
| `war_system` | 31 | `ResolveDomains` | 1 | `Society`, `Physical`, `Polity`, `Narrative` | **`Society`, `Narrative`** | 宣战、交战、停战、围攻（CAP-068）。**本仓唯一写两个 lens 的新系统**：它真的把 `being` 翻成 `dead`，所以声明 `Society` 是诚实的描述，也正因此与所有社会层写者串行（`parallel_safe: false`）——冲突集从 288 涨到 **352** 的主因就是这条诚实声明。**死亡成对**：每杀一个 being 必须同 tick 写一条 `being.died`（12 B = tick(8)+hunger(4)，复用 `needs_system::DEATH_PAYLOAD_LEN`），否则 `alive` 与死亡事实立刻失配。**平手给防守方**（`attacker_holds(a,b) = a > b`，命名函数而非裸比较，因为运行世界无法按需造出平手）。伤亡 = 上场人数的十分之一 × 烈度（0.6/1.0/1.5）× 份额，上限 8。**缺口**：军备只读科技等级（`civilization.discovered.len()` 夹 5）、领地易主未实现（`Location` 无 owner）、无兵种与克制、无 UI/投影 |
| `military_system` | 32 | `ResolveDomains` | 1 | `Society`, `Narrative` | `Narrative` | 军衔与战功（CAP-068）。六阶阶梯（伍长→大将军，`RANK_NAMES`），**未受勋者从 `LOWEST_RUNG=1` 入场、一天只走一阶**（`next = if current < LOWEST_RUNG { LOWEST_RUNG } else { next_rank(current)… }`；写成 `next_rank(current.max(1))` 会让首阶直接是 2，这是集成测试抓到的缺陷）。`merit_is_the_only_way_up` 钉住五件事：cause 恒 `Merit`、首阶必须 1、序列逐级 +1、同日不重复、**死后不得受勋**。**缺口**：没有降阶/革职的触发路径（`RankCause::Demotion` 无生产者）、无 UI |
| `exploration_system` | 33 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | **`Society`, `Narrative`** | 地牢发现、下潜、任务发布与关闭（CAP-069）。**致命地牢真的杀人**：`Perished` 的探索者必须同时拿到 `Mutation::SetBeingAlive { value: false }` 与一条 12 B 的 `being.died`（复用 `needs_system::DEATH_PAYLOAD_LEN`），否则 `alive` 与死亡事实失配——`a_perished_delver_is_dead_and_the_death_is_a_fact` 只比**每个探索者的最后一次下潜**，因为同一个人可以先前活着、后来被杀（写「每一次都一致」会红）。**地牢不是实体**：`exploration.dungeon_discovered` 挂 region 而不是地牢自己，所以「把人传送进地牢」在本批做不到。**任务不带目标**（`target: None`）：旧引擎的 `targetBeingId?` 需要「谁欠谁什么」的语义，本批宁可留空也不伪造。**标识符是纯函数**：`artifact_id(kind, day, subject) = kind<<56 | day<<24 | (subject.raw() & 0xffffff)` 替代旧引擎的时间戳 `generateId()`，否则「同一天同一主体得到同一 id」不可测。**缺口**：无 UI/投影/app-api 路由；地牢、任务、航路、殖民地都看不见 |
| `frontier_system` | 34 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 航路、初见、殖民地、远征（CAP-069）。**只写 `Narrative`**：它不杀人不产物资，四种记录（`route_charted` 46 B / `colony_founded` 33 B / `first_contact` 14 B / `expedition_launched` 44 B）全是事实。**航路取相邻两个地点**（按 `EntityId` 升序 `for index in 0..len-1`），不依赖旧引擎硬编码的 `CANDIDATE_LOCATION_IDS = ["loc_port_east", …]`；外交同盟在时用 `TREATY_ROUTE_PROBABILITY_BP = 4000`（旧 `0.4` 原样保留），否则用 `ROUTE_DISCOVER_PROBABILITY_BP = 4000`。**殖民地必须挂有活人的 region、远征目的必须不是出发地**（`routes_join_two_places_and_colonies_answer_to_a_region` 逐条断言）。**缺口**：无 UI/投影；`Colony.resources` 从数组收成单个 `ResourceKind`；`AlienRace`/`Expedition` 的名与状态不移植 |
| `stage_system` | 35 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 舞台氛围与心境（CAP-024）。**氛围是展示侧状态，不是因果关系**：旧 `StageDirectorEngine` 订阅事件总线后只调 `setStageAmbiance`、不新增因果事件，本系统同构——它只往事实日志追加 `stage.ambiance`（12 B = `kind(1) + weight_bp(2) + day(4) + expire_day(4) + reason(1)`）。**只描述昨天**：窗口是 `floor = now - ticks_per_day`，当天事件还在陆续到来，先下结论就是猜（变异 M6 把 `floor` 改成 `now`，`a_war_yesterday_colours_the_stage_today_once_and_only_once` 立刻报 `one filing a day, not one a tick`）。**三档原样保留**：肃杀 `0.9/6 天`、压抑 `0.8/5`、欢腾 `0.7/3`，强度与时长共用一把尺 `scale_bp = 6_000 + 4_000 × clamp01(weight)`（下限 0.6 的理由是「小摩擦不静默消失」）。**同 kind 覆盖不叠加**（重复触发只刷强度与到期日），平手时按 `AmbianceKind` 码升序即坏消息优先。`nature.disaster.start`（天示）判肃杀、`nature.weather.extreme`（时令之苦）仍判压抑，这是旧引擎 `HEAVENFALL_DISASTER_TYPES` 的改判语义。**缺口**：皮肤名（猩红/幽蓝/暖金）不进内核、无 UI 消费者、无投影 |
| `fate_system` | 36 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 命运锚点（CAP-024）。**`Narrative.anchors` 的第一个也是唯一一个写入者**：该字段是 JOB-0009 随 `SchemaVersion` 5 加的，文档当时写着「目前没有任何 mutation 会往里写，命运引擎将拥有那个写」——本批兑现，新增 `Mutation::TakeAnchor`（变体 24，唯一写 `anchors` 的 mutation）。三阶段：①逾期落 `fate.anchor_missed` ②本 tick 事件命中 cause 且 subject 相同落 `fate.anchor_resolved` ③`day_of_year == 0` **且** `is_first_tick_of_day` 时按 id 升序给无 open anchor 的活 being 掷 `effective_probability_bp(3)`（宽限越少概率越高，封顶 `BP_SCALE`），一年至多 `MAX_ANCHORS_PER_YEAR = 8`。**四个真缺陷都是这里发现的**：①只查 `day_of_year` 会漏掉日闸门（`day_of_year == 0` 覆盖 24 个 tick，20 人世界发 20 个锚）②`TakeAnchor { tick: now }` 写进当 tick 已无人再读的槽位（`DecideLocal`(15) 在 `ResolveDomains`(35/36) 之前），必须 `now.next()` ③`fate.anchor_due` 的 subject 曾用 `world_subject`（第一个 region），与那个 being 无关，必须挂 being 自己 ④只查 `resolved || missed` 会让因果早到就把三年后的事提前兑现，必须 `record.fires_on(day)`。**缺口**：无投影/app-api/UI、无 `world-ai` 接入、无旧引擎等价性验证 |
| `industry_system` | 37 | `ResolveDomains` | 1 | `Physical`, `Society`, `Civilization`, `Economy`, `Narrative` | `Narrative` | 工坊、发明与动力阶梯（CAP-046）。**旧引擎的三个事件名一个都没用**：`SteamMachineryEngine` 的文件头注释承诺 emit `steam.invention`/`steam.workshop_expanded`/`steam.power_upgrade`，但全文**没有任何 `emit` 调用**，产出全走 `recordNarrative()`——照注释订阅必得死订阅（同类事故已两次：`construction.city_built`、`tech.breakthrough`）。四种定长事实 `industry.workshop_founded` 46 B / `workshop_expanded` 29 B / `invention` 32 B / `power_upgrade` 5 B，**没有新增任何 `Mutation` 变体**（全是 `AppendEvent`），所以 `writes` 只有 `Narrative`。**两道闸门是本批的整个卖点**：科技门槛读既有梯子的 `TechNode::SteamPower`（第 4 级，不另造一套），资源门槛要求 location 同时有 `food_stock >= 20 g` 与 `population_at >= 3`——旧引擎**一道门都没有**，只看骰子和上限。年闸门沿用 `day_of_year == 0` **且** `is_first_tick_of_day`（只查前者会让「一年一次」退化成「一天 24 次」，JOB-0044 为此付过代价）。**工坊不是实体**：`has_entity` 不认识它，所以建坊与扩建都挂 location 而不是挂工坊自己；发明挂 inventor；动力等级挂 `world_subject()`。阶梯只许上行：`PowerLedger::climb` 拒收不高于当前的记录，`current()` 取**最后一条**。升级价钱是旧引擎的 `inventions_required_for(level) = level.code() * 3`，写成乘法所以与表无法漂移。**缺口**：无投影/app-api/UI、未接 `world-ai`、**发明不改变任何产量**（`efficiency_bp` 是装饰值，`production_system` 不读它）、没有旧引擎等价性、建坊不花粮食（`MIN_FOOD_FOR_WORKSHOP` 是门槛不是支付）、`Economy` 被声明为 reads 但本批实际没读它（过度声明，记录在案） |
| `land_system` | 38 | `ResolveDomains` | 24 | `Physical`, `Society`, `Material` | `Material` | 划地：每个地点按气候给出乡野地（耕地/牧场/林地/矿地/水面），再按在场人头补宅地（每人 100 份额、一块 500 份额）。**地不是生成器摆好的**：世界开局一块地都没有，第一天由这个系统按当时的人口与气候发出去（JOB-0096）。地的种类由 `countryside_kinds` 从 `climate_code` 映射，冰原一种乡野地都不给，只有宅地；总面积上限 10,000 份额（一整块地点），发到上限就停。`holder` 留空（产权登记与租金在后续 job），`rent_bp` 出厂 500。 |
| `construction_system` | 39 | `ResolveDomains` | 12 | `Physical`, `Society`, `Material`, `Economy` | `Material`, `Economy` | 盖房：人数超过已有房子的容量就在一块空宅地上开一间茅屋；所有没盖完的工地按在场工人数推进（`min(workers x 10_000 / labour, 2_500)` 份额），材料按进度切片从本地市场账本扣（`need_i = grams_i x after / 10_000 - grams_i x before / 10_000`，整条进度走完累计正好等于配方量）。**材料不够就整步不动**，不欠账把房子盖起来；每个 `(location, good)` 一个 tick 只写一次（applier 的重复写拒绝）。房子是人盖出来的：生成器不摆建筑，第一间茅屋也要等居民攒够木材与石料（JOB-0096）。 |
| `extraction_system` | 43 | `ResolveDomains` | 12 | `Physical`, `Society`, `Material`, `Economy` | `Economy` | 采集：林地产木材、矿地产石料与矿石、水面产鱼、耕地黏土与秆草、牧地秆草。按货种各有一份日产量（`daily_yield`：木 7 / 石 10 / 矿 5 / 土 8 / 草 6 / 鱼 3 件/人日），`gain = min(活着的人, 20) x 日产量 x 地块面积份额 / 10_000`，一个 tick 里同一地点的同一种货先在内存合并再一笔写进账本（JOB-0098 起不再用一刀切 100）。耕地与牧场不在这里：粮食归 agriculture，牲口归后续 job 的畜牧。 |
| `occupation_system` | 44 | `DecideLocal` | 24 | `Physical`, `Society`, `Material`, `Economy`, `Narrative` | `Society` | 分工：每个地点按本地产出条件（耕地/林地/矿地各几块）与原料库存给居民派职业（农夫/林工/矿工/磨坊工/烘焙/织工/铁匠/木工/泥瓦匠），有工地的地点至少有泥瓦匠；然后给在职者派工作地点（已落成的 `building`，按 id 轮转）、给所有人按住所容量派床位（只算 `kind == dwelling` 的建筑，**粮仓的 2,000 克不是 2,000 张床**）、给在职者加技能（每天 200 个基点，封顶 100%）。囚犯不派职业。**职业是同位表 `Society.roles`，缺席即无业**，`Being` 一个字段没加（JOB-0097）。 |
| `maintenance_system` | 45 | `ResolveDomains` | 12 | `Physical`, `Society`, `Material`, `Economy` | `Material`, `Economy` | 维护：每「天」每座已落成的建筑按自己的工期折旧（茅屋 5 基点/天、瓦房 1 基点/天，寿命从 `build_ticks × 300` 天推出来），掉到 7,000 基点以下由本地泥瓦匠从本地市场账本扣料修回；完好度打折床位，掉到 0 就 `RemoveStructure` 把房子清出状态（JOB-0100）。 |
| `aging_system` | 46 | `DecideLocal` | 24 | `Society` | `Society` | 年龄与寿命：谁的表里没有年龄就按世界种子用 `BeingTraits` 流（作用域钉在 `Tick::ZERO`）抽一条命，生成期的人因此有零到六十岁的起始年龄；活着的人每天长一天，到寿数就翻 `alive = false` 并发一条 12 字节的 `being.died`（8 B tick + 4 B 饥饿度，与饿死那条逐字节相同，下游不需要知道怎么死的）。**年龄不往 `Being` 加字段**，用同位表 `Society.lives`（`Life { age_days, lifespan_days }`，JOB-0101）。育龄 16–50 岁、寿数 50–90 岁、起始年龄按金字塔抽（六分之四育龄、六分之一孩子、六分之一老人；实测千抽 700/148/152、平均寿数 70.9 岁、平均起始年龄 32.2 岁）。**它只写一张表**：「孩子不上工」由 `occupation_system` 读 `aging::can_work`、「过育龄不生育」由 `population_system` 读 `aging::fertile_at`，一个系统只写一张表冲突图才小，改规则只改一处。 |
| `farming_system` | 47 | `ResolveDomains` | 24 | `Physical`, `Society`, `Material`, `Meta` | `Material`, `Economy` | 种地：某地点还有没人种的耕地、目录里又有一种作物在那里的气候里长，就从本地粮食账本扣种子开一块田（同一块地只能一块田）；田按作物自己的 `grow_ticks` 一天长一截，满了以后**只有本地真有农夫才收**——没有人的田只能荒着等人。收成按「单产 × 面积 / 100 × 季节 × 供水 / 需水」折算进本地粮食账本（两千份额的小麦地一季约 2.4 公斤），进度归零重新长。供水由本地有没有水面地块与气候决定（沙漠只有三成雨水）。|
| `husbandry_system` | 48 | `ResolveDomains` | 24 | `Physical`, `Society`, `Material`, `Economy`, `Meta` | `Material`, `Economy` | 养畜群：某地点还有没人用的牧场、本地又真雇着牧民、账本里垫得起「每头每天口粮 × 3 头 × 25 天」的料，就开一群（同一块地只能一群；按目录 id 升序取第一种买得起的品种，所以粮少的地方先养羊、粮多才养牛）。此后每「天」按「每头口粮 × 头数」从本地账本扣料算出吃饱度，体况按 `(吃饱 − 5,000)/10` 每天升降：吃饱的按品种产奶、产毛、产蛋（牛 800 克奶、羊 5 克毛 + 60 克奶、鸡 60 克蛋），超出承载量（每 500 份额养一头）的部分按品种的 `yields` 一次性出栏成肉与皮，体况归零整群从世界里消失。**饲料与人是同一本粮账**：牧场多开一群，附近人的饭碗就薄一层。|
| `logistics_system` | 49 | `ResolveDomains` | 24 | `Physical`, `Society`, `Material`, `Economy`, `Meta` | `Material`, `Economy` | 物流：落成的板车棚、船坞、机场各派生出唯一一辆载具（同一座作品只派生一次，重放不会变出车队）；每「天」把本地超出目标库存的货按货号升序装车，装到「作品容量 × 完好度」为止，运到缺口加权最大的地点（主货权重 2，平局取 id 小）；一趟烧载重 2% 的木炭（至少 1 克），没炭硬跑掉 500 点完好度，车越旧拉得越少；载具不报废。**世界里有车之后 `trade_system` 退场**，没有车才回到肩挑。 |
| `culture_system` | 24 | `ResolveDomains` | 1 | `Society`, `Physical`, `Narrative` | `Narrative` | 作品、建筑、节日、演出：**引用恒指向严格更老且未退休的作品**（故引用图构造上无环）、建筑每个时间线首项必须 `Planned` 且每步过 `building_transition()`、作品退休条件是传播度归零（把按年回写的 `spread-2` 改成派生量 `spread_at(days_per_year, work, day)`，否则 17 起步永远到不了 0、退休分支成死代码）。年度/季节规则由 `crate::tick::is_first_tick_of_day` 单点闸门控制——初版把「每年 30%/12%」按 tick 掷，年配额在第一个小时就变必然；季节闸门写成 `day_of_year % 90 == 0` 曾在当天 24 个 tick 全真，导致同一建筑被反复 `Planned→Building→Done→Planned` |

**政治层（28、29、30）、军事层（31、32）、探索层（33、34）、舞台层（35、36）、工业层（37）与更早的社会层（22、23、24 与 25、26、27）为什么都由事实构成**：这三条能力（教育/医疗/死亡级联、地下社会、文化/建筑/节日）在旧引擎里几乎都是「给实体加字段再每 tick 递减」的写法，而本仓的 `WorldState` 布局一经写入就进了 `state_hash`，加字段等于升 `SchemaVersion` 并让 50 条 kernel-vectors、234 条 world-golden 与人口六臂基线全部重生成。所以它们与 20/21 号系统同构：**只往 `Narrative` 事实日志写结构化的、可从既有状态重新推出的事实**，`writes` 里没有 `Society`/`Physical`。代价是「记忆体」没有强类型字段（教育等级、创伤集合、自由状态都是从事实回放算出来的派生量），收益是这一批落地时 `SchemaVersion` 仍是 5、金样一条未动（此后 JOB-0064 升 6、JOB-0073 升 7，都不是这些层造成的）。

**六层读模型（app-api，2026-11-21）**：政治（28/29/30）、军事（31/32）、探索（33/34）、舞台（35/36）、工业（37）之外，文化层（24）补上了 `crates/app-api/src/views/culture.rs`——`CultureView { coverage, buildings, works, festivals }`，`LayerKind::NAMES` 在末尾追加 `"culture"` 成为六项（`NAMES` 是**只追加**的上行词汇，新层不许插队）。**建筑的事实里没有种类、没有名称、也没有住户**：`Building` 只有 `{ building_id, location, level(1..=5), day }`，being 只挂在 `location` 上，所以界面只该说「某地有一栋 N 级建筑、现在处于 planned/building/done/derelict 哪一相」，不要许下模型给不了的承诺。文化层还是第三个读时钟的层：`culture::ledger(state, now)` 只看 `now` 之前 `LEDGER_WINDOW_YEARS = 12` 年，而 `Coverage` 数的是整条日志，因此 `facts_matched` 可以大于行数（`facts_older_than_the_ledger_window_are_counted_but_not_folded` 钉住这一点）。

**事件日志有保留策略（JOB-0048），而且它是按 kind 分级的**：

`Narrative::events` 此前只增不减。实测 200 being、默认 37 系统、10,000 tick：日志 58,900 条 / 约 5.66 MB，其中 **`being.contact` 40,000 条 + `narrative.tick_digest` 10,000 条 = 71%**，其余 46 种 kind 合计 8,900 条。统一上限会把「10,000 tick 里只有 1 条」的 `politics.dynasty_ascended` 和一对陌生人的接触一起删掉，所以政策是：

- `Retention::Derived`——内核能从当前状态重算，或只对自己的 tick 有意义。只有两种：`being.contact`（`information_system` 只用**本 tick** 的 `cx.events` 后缀建接触图，没有读者需要昨天的接触）与 `narrative.tick_digest`（对一个 tick 的总结）。保留 newest `DERIVED_KEEP = 1_000` 条。
- `Retention::Durable`——**其他一切，包括任何没被分类过的 kind**。永不丢弃；活日志里超过
  `DURABLE_KEEP = 2_000` 条之后，最老的前缀被**搬进归档文件**（JOB-0073，见下）。

`retention_of` 的默认分支是 `Durable`，这是整个策略的安全边界：一个没人想到的 kind 会被保留，而不是被静默丢弃。分类用**精确字符串匹配**（`being.contact_attempt` 不会被吸进 `being.contact`）。

**裁剪发生在 `session::advance` 末尾，不在 tick 里**：tick 内的读者必须看得见它这一 tick 提交的全部事件，这正是「丢掉昨天的接触是安全的」的前提。`prune` 是过滤而非重编号——幸存事件保留原`EventSequence`，`next_sequence` 不动；同一预算下第二次调用是 no-op。`calendar.day_boundary` 刻意**不是** `Derived`：日历是给一切事情定日期的依据，且一天只有一条。

**durable 的边界是归档，不是删除（JOB-0073，OPEN-25）**：`retention::plan_archive` 挑出「第 overflow 个 durable 事件」为止的前缀并算出新的链摘要（纯函数，不碰 IO），调用方先把这些记录写进 `<worlds>/<wid>/narrative-archive.bin`、比对文件返回的摘要与计划摘要一致，**然后**才 `commit_archive` 移走前缀并推进 `Narrative::archived_through` / `archive_digest`。顺序不能反：先改状态再写盘，会得到一个声称文件里不存在的摘要的世界。`replay` 读回时必须用 `world_store::archive::verify` 从零重算整条链并核对水位（`archived_through` 必须等于文件里最后一条的序号），失败一律报错、**没有跳过分支**。`verify` 不假设序号连续——derived 事件本来就被裁掉，序号天然有洞。

`Derived` 仍然是被**丢弃**而不是被归档：它们能从当前状态重算，搬进文件只是让文件变大。

**归档镜像的读取上限（R30）**：`Narrative::history` 是归档的内存镜像（`#[serde(skip)]`，不进快照、不进哈希），加载时由 `WorldSession` 从 `narrative-archive.bin` 全量重建。`world_store::archive::MAX_ARCHIVE_RECORDS = 1_000_000` 是**读取护栏**：`ArchiveFile::read_all_limited` 先看头部 `records` 再决定是否读文件，超限返回 `ArchiveError::TooManyRecords { found, limit }`；`read_all()` 用默认上限，传更大的值仍按默认执行。实测 28 人十年 100,835 条 / 9.13 MB（约 90 字节/条），100 万条约 90 MB、约 100 年；1000 人 1,000 tick 为 801 条（约 126 字节/条）。它不改变写入格式与 `FORMAT_VERSION`，也不截断任何历史——30 多个折叠读取者（`culture`/`law`/`life`/`underworld`/`exploration`/`industry`/`military`/`politics`/`stage`/`seir`/`aging` 等）都依赖 `folded_events()` 的全历史，截断会让同一世界的 one-shot 与分块跑法得到不同人口。分层归档与折叠账本物化登记在 `docs/09` OPEN-47。

`worldctl::census`（走 `advance_once`）在 JOB-0058 之前完全拿不到这套预算，日志按 tick 线性增长；JOB-0058 给了它按游戏日的同样预算，JOB-0073 又给了它同一套归档。所以人口基线**受这两个策略影响的部分只有哈希**：六臂的 `alive`/`births`/`deaths` 在 JOB-0058、JOB-0073 两次重钉里**逐字段未变**，只有 `state_hash` 因为 `Narrative` 多了两个字段而变。这是实测，不是推断。

**agent 场（`agentfield`，CAP-058）是一个模块，不是一个系统**：

`crates/world-sim/src/agentfield/{mod,field,choice}.rs` 没有 `System` 实现、没有 `META`、没有 `SystemId`，**不注册**——它不增加系统数、也不进冲突集。它是一组纯函数：吃`(Drives, Caps)`，吐 `Vec<Action>` 或 `Option<BeingIntent>`，零 IO、零时钟、零 rng、零浮点。

它存在的理由只有一条，也就是 CAP-058 的验收本身：**主体的自由在「对什么、做什么」上，不在「能做哪些动作」上**。旧 `agentModel.ts` 有 15 个 `IntentKey`，内核的 `BeingIntent` 只有 5 个（`Idle`/`Forage`/`Rest`/`Move`/`Socialize`），所以 `derive_intent(tags, op)` 是一次**有损投影**：15 → 5，分布是 `Idle←loyal(1)`、`Rest←hedge/fortify/shelter(3)`、`Forage←amass/seize/hoard/plunder(4)`、`Socialize←ally/relief/petition/critique/collude(5)`、`Move←rebel/defect(2)`。每一个被吸收的区别都能用 `lost_intent(intent)` 反查回来，`Σ lost_intent(i) = 15` 由测试钉死。

**旧引擎的两个兜底被拒绝**：①`chooseAction` 在无路可走时返回伪造的 `{self, hold, afford: 0.5}`，本层返回 `None`——「做不到就说做不到，而不是编一个能做的」；②`chooseAction` 每次打分都加 `noise(rng, ...)`，本层没有 rng——同输入必得同输出是复现红线，噪声必须由调用方用自己的密钥制造。

**自然层（18、19）的两道门**（读这段之前先读这两条，它们决定了自然层在哪些入口是活的）：

1. **状态门**：`crates/world-sim/src/nature/mod.rs:110` 的 `layer_active(state)` 要求 `physical.primary_planet.is_some() && !physical.regions.is_empty()`。`tools/dev/worldctl/src/world.rs:153` 的 `materialise` 会设 `primary_planet`，157–188 行填 `regions` 与 `locations`，所以 materialise 造出的世界状态门为真；而手搭的 fixture（`primary_planet: None`）对自然层完全惰性——这让自然层落地时零回归，也意味着绕过 materialise 的新造世界路径会静默失去自然层。
2. **注册表门**：状态门为真还不够，世界必须把 18、19 号系统放进跑这世界的 registry。`world_sim::systems::default_registry()` 含 18、19（`worldctl new` 在 `commands.rs:93/135` 用它，`tests/performance` 在 `measure.rs:502` 用它）；但 **`worldctl census` 不用 default_registry**——`tools/dev/worldctl/src/census.rs:492` 的 `registry(trade, movement)` 是手写的 15 个系统清单（再按 flag 追加 `MovementSystem`/`TradeSystem`），**不含 `NatureWorldSystem`/`NatureLifeSystem`**（:307 那句「the shipped seventeen systems」是陈旧注释）。因此 **JOB-0008/0014/0017 的每一条人口数字都是在「世界有 planet 与 regions、但注册表里没有自然层」的配置下测出来的**，与跑 default_registry 的 `worldctl new` 不是同一个世界。这不是缺陷报告，是证据口径：引用那些数字时必须同时说明用的是 census registry。

**这条口径现在有测量支撑，不再只是读码结论**（JOB-0029）：`tests/population/tests/coverage.rs` 用同一组参数（seed 1、400 beings、200 tick、三通道全开）跑两层注册表，`census-only` 得 `alive=495 births=95 deaths=0`（`hash 8c95da1b…defd004b`），`Layers::WithNatureAndLaw` 得 `alive=581 births=181 deaths=0`（`hash 46856452…3cf50f`）——两层不是同一个世界。同一个文件还断言 census 注册表恰为「15 个核心系统 + movement(3)/trade(17)」，且 id 18/19/20/21 在四种开关组合下都不出现。

**训练侧的成长归档目前是提案，不是契约**（JOB-0034）：`services/training` 的 `growth-export --archive <dir>` **只读显式传入的那个目录**——递归扫其中的 `*.jsonl`，可选 `<archive>/names.json` 作为名字词典；**它从不自己解析世界数据目录**（既不找 `AppData`，也不认 `world.sqlite`/`.wcsnap`），`--out` 写 `growth_samples.jsonl` + `growth_manifest.json`（带 `schema_version` 与 `dataset_hash`）。架构依据是 `docs/02` §4.1 规则 9：Python 与 Rust 只经数据集/模型制品契约通信。
现状缺口：`crates/app-api` **还没有产出这种归档的写入方**，本文件 §9 的目录布局也未收录成长归档该放在哪里，而 `docs/02` §4.2 明确禁止训练脚本去碰运行中的存储。**因此在写入方 + 归档位置写进本文件之前，训练侧读到的都是构造数据；谁要接生产者，先改本节再写代码。**

**注意状态门与注册表门不同步的后果**：任何「把 18、19 加进 census」的改动都会一次性改变三份已绑定提交的人口证据（691/18/327、706/18/312、759/18/259），必须先立项重定基线，不得顺手改。


**系统 id 与通道 id 是两个编号空间。** 注册系统（进 `SystemRegistry` 的那些）用 `1..=999`；不进注册表、只作为"作者身份"存在的通道用 `>= 1000`——目前有三个：`SYSTEM_PROPOSAL_INTAKE = 1000`（提案落地，`world-sim`）、`SYSTEM_WORLD_AI = 1001`（AI 侧 RNG 派生，`world-ai`）与 `SYSTEM_PLAYER_COMMAND = 1002`（玩家命令落地，`world-sim`，R31）。这条约定是有代价换来的：`SYSTEM_PROPOSAL_INTAKE` 最初是 `7`，而 `agriculture_system` 也选了 `7`，两个不同作者共用一个 `(system_id, entity, tick, purpose)` 命名空间，一旦哪个真去抽随机数就会串流。编号检查由 `tests/registry_validation.rs` 的 `the_shipped_registry_pins_its_exact_conflict_set` 与两个 crate 各自的断言分担。

`marks`: 上下两段之间不要插空行以外的内容。
`reads`/`writes` 是**按 `run()` 实际访问的段**声明的，不是按"这个系统主题上属于哪一段"。`calendar_system` 与 `narrative_system` 的读列表比直觉宽，因为两者都要挑一个具体主体挂事件——早期版本把它们写成只读一段，等于在声明里撒谎。同 stage 的 `calendar_system`(1) 与 `narrative_system`(6) 在 `Narrative` 上有 `WriteWrite` 冲突，两者 `parallel_safe: false`，故串行且被 `parallel_conflicts()` 记录。

每个系统都必须有「从 registry 移除它，跑 100 tick 后世界内容改变」的测试。**比较的是排除了 `system_state.last_run` 的 `content_hash`，不是 `state_hash`**：驱动会为该 tick **真正运行的**系统发 `SetLastRun`，用 `state_hash` 比较会让一个什么都不做的系统也"有牙"（恒绿的假证据）。golden 只能证明字节变了，不能证明变化是这个系统引起的。

`SetLastRun` 的时机容易记错，这里写死：它在**系统确实运行之后**才发（`tick.rs` 里在 `if !is_due(..) { continue; }` 之后），**不是**每 tick 每系统一条。故 `Cadence::every(6)` 的 `resource_system` 在 tick 1–5 不留任何 `last_run` 记录，第 6 tick 才写 `Tick(6)`。（2026-11-16 对抗审计 F2 指出：本条此前写成"每 tick 都会发"，与代码不符；`content_hash` 会清空 `last_run`，所以这条措辞错误没有让有牙测试变成假绿，但机制描述是错的。）

**平台边界**

- `world-sim` 不读时钟、不做 IO/网络/数据库；存档所需的字节工作由它自己序列化后交给 `world-store`（见 §9.4 与 `02` §4.1）。
- `world-gen` 的 `WorldOutput → WorldState` 转换**只允许在 `app-api` 发生**；`world-sim` 不依赖 `world-gen`/`world-content`。`climate_code: u8` 的 0..=14 与 `assets/content/rules/biosphere.json` 的 `climate_codes` 顺序一致，映射责任在 `app-api`（见 `01` §4.1）。
  - **当前实现与这条规则的差**（JOB-0004 收口时如实记录）：物化桥目前是 `tools/dev/worldctl/src/world.rs` 里的唯一实现，`app-api` 还没有它，因为宿主侧还没有"新建世界"命令。`worldctl` 是开发工具（`dev-tools`），不在产品依赖图里，所以这不算 `docs/01` 的越界，但它意味着**同一个物理转换将来会存在两份**。收口方式是在 JOB-0005/0006 之前把桥移入 `app-api`，让 `worldctl` 只调用它——见 `jobs/JOB-0004-simulation-slice/verification.md` §6 第 12 条与 §9 的技术债清单。

### 9.6 叙事两层契约（D-NARR-1，JOB-0009 第二批冻结）

模型产出的自由文本**永远不进 `WorldState`**。原因是硬性的：`state_hash = blake3(postcard(WorldState))`，
文本一进状态，同 seed 换机器或换模型版本就会得到不同 hash，回放、金样、内核向量与「同 seed 两跑相等」
这条护栏会同时失效。

两层这样分：

| 层 | 存什么 | 在哪 | 谁保证 |
|---|---|---|---|
| 权威层 | 「某个提案在某 tick 被接受了」这件**事实** | `WorldState` 的事件/提案记录 | `world-sim`，确定性 |
| 表现层 | 当初那句散文本身（≤1024 B，无控制符） | 旁路 `narrative.sqlite` | `world-store`，可丢可重建 |

- 旁路行：`NarrativeRow { world_id, tick, sequence, proposal_id, text, text_hash = blake3(text) }`，
  主键语义 `(world_id, tick, sequence)`，并有 `UNIQUE(world_id, proposal_id)` 防同一提案重复落文。
- **只有世界返回 `Accepted` 才落文**；被拒的提案不产生散文。拒绝码闭集：
  `STALE_PROPOSAL` / `DUPLICATE_NARRATIVE` / `NARRATIVE_TOO_LARGE` / `NARRATIVE_SCHEMA_INVALID`，
  另有 `NARRATIVE_STORE_UNAVAILABLE`（有文本但没有开旁路库，宁可报错也不静默丢弃）。
- **两层靠 key 对上**：`(world_id, tick, sequence)` 与 `proposal_id`。UI 展示时 join 一次：
  这一 tick 发生了什么（权威）＋ 当时怎么被描述的（旁路）。
- 旁路丢失 = 少一段散文，世界仍然完整可回放；旁路存在 = 可以按 tick/世界整段读出来。
- **「固化」承诺的对象是 `text_hash`**（git 存 blob sha 的同构做法）：世界可以对「我接受过这段确切的
  文字」作出可验证的承诺，而正文不必进状态。截到今天，`text_hash` 只在旁路表里、**还没有回到世界
  事件载荷里**——这是已知缺口，见 `jobs/JOB-0009-being-and-narrative/verification.md`。
- 读路径现状：`world-store::NarrativeStore` 有 `rows_for_tick` / `rows_for_world` / `count` /
  `contains_proposal`；`app-api` 的 workspace 持有 `Option<NarrativeStore>` 并负责落文；**宿主还没有读
  叙事的 IPC 命令，`apps/studio` 也还没有界面**，所以今天前端拿不到这段文字。补读路径属于
  CAP-076/CAP-077 的剩余工作，不改本节的确定性规则。
- 模型调用只在 tick 之外（`app-api`/`world-ai`）。回放期间禁止模型与网络，见 §9.4。

### 9.7 Agent 运行时窄接口（D-AGENT-1，JOB-0039 冻结第一半）

`crates/agent-runtime` 是 `io_free` 的纯逻辑 crate（策略、工具注册、场景、审批队列），
它**不是**产品入口。产品路径由 `crates/app-api` 持有并驱动它，UI 不直接驱动 runtime。
这条边在 `docs/dependency-rules.json` 里早已声明（`app-api` 的 `allowed_dependencies` 含
`agent-runtime`），`docs/09-open-decisions.md` 的 OPEN-22 记录了「为什么是 app-api 持有」。

窄接口的形状（`crates/app-api/src/approval.rs`）：

| 层 | 谁持有 | 做什么 |
|---|---|---|
| `agent-runtime::ApprovalQueue` | 纯内存队列 | 待批/批准/拒绝/过期四态、只追加审计（1024）、封闭错误码 |
| `app_api::ApprovalService` | 产品层唯一入口 | wire 解析、limit 夹取、错误映射到十元 `ErrorCode`、`granted_approval` 交出 `Approval` |
| `agent_runtime::AgentRuntime` | **不在 `ApprovalService` 里** | 真正放行：`grant_approval` 写 ledger + 花额度 |

**不变量 1（队列授权 ≠ 放行）是结构性的，不是纪律性的**：`ApprovalService` 的类型里没有
runtime 字段，所以它**不可能**顺手把队列的「批准」写进 ledger。要放行必须由调用方单独调用
`AgentRuntime::grant_approval`，那条路径上有 `TraceKind::ApprovalGranted` 审计。

**新语义不许新增 `ErrorCode`**：十元闭集在 `packages/contracts` 里有孪生 TS 清单，产品层
新语义一律走 `INVALID_ARGUMENT` + `details.reason`（先例：JOB-0025 叙事读路径的
`"world-not-found"` / `"NARRATIVE_STORE_UNAVAILABLE"`，JOB-0039 的 `"unknown-tool"` /
`"unknown-decision"` / `"approval_queue_audit_full"`）。唯一例外是 `QueueFull` → `Backpressure`，
因为那是唯一「稍后重试即正确处置」的一类。

**工具名白名单是编译期表**（`APPROVAL_TOOL_NAMES`，7 个名字）。`Approval::tool` 是
`&'static str`，为运行期字符串造 `'static` 等于把「工具不能改名提权」这条防线拆掉。代价：
新增工具要同时改这张表与 `ToolRegistry`，两者不一致时编译器/测试会拦下。

**已定（2026-11-20，JOB-0061）**：`agent.sqlite` 的唯一 owner 是 `world-store`，不是 `app-api`。理由是可机检的而不是偏好：`app-api` 与 `agent-runtime` 的 `forbidden_technologies` 都不允许 `rusqlite`，而 `world-store` 是全仓唯一允许持 SQLite 句柄的 crate，`app-api` 也已经依赖它。表 `agent_runs`/`agent_sessions`/`agent_traces`/`agent_approvals`/`agent_memory_*` 与三张 world 表并列在 `docs/dependency-rules.json` 的 `world-store` 条目下；`agent-runtime` 的 `database_scope: agent_only` 一并删除。run 与 trace 同库不同表，队列的实际落地见 `crates/world-store/src/agent.rs` 与 `crates/app-api/src/approval_host.rs`。

### 9.8 成长日志（D-GROWTH-1，JOB-0063 冻结）

成长日志是**已存叙述的投影**，不是生成步骤：`app_api::growth::growth_export` 读 `<data>/worlds/<wid>/narrative.sqlite` 的行，把主体是**存活 being** 的写成 `<data>/worlds/<wid>/growth/journal.jsonl`，同时写 `growth/names.json`（训练侧脱敏用的名称词典）。四条冻结项：

1. **散文逐字**：`payload.assistant` 就是 `NarrativeRow::text`。改写会让语料变成「世界从未说过的话」的转述，而导出的全部意义就是「存下来的就是喂进去的」。
2. **只写 living being**：主体不是实体、不存在或已死，一律计入 `skipped.subject_is_not_a_being` 而不写。因此 `being_id` 的顶 8 位恒为 kind code `4`，这正是 `growth.py::_being_id` 重算并校验的形状。
3. **`quality` 是常量占位**：`QUALITY_UNASSESSED = 0.5`。生产者没有质量信号；写 `1.0` 是假装测量过，写 `0.0` 会被消费者的 `0.3` 下限静默丢弃。
4. **顺序是 `(tick, sequence)`**：存储的行序不是契约，同一世界两次导出必须能逐行 diff。

两条不能违反的边界：**缺口不是空库**（`NarrativeStore::open` 会创建缺失的库，所以先 `is_file()` 判断，缺失时返回 `narrative-store-missing` 且不留下空库）、**只写自己的目录**（存档索引、快照、叙述旁路在导出前后逐字节相同，写入是 `<file>.tmp` + rename）。`ErrorCode` 仍是十元闭集，拒绝走 `details.reason`。

## 10. App API 用例

最小用例分组：

| 用例 | 主要输入 | 输出 |
|---|---|---|
| create_world | 配置/seed/规则集 | world_id、初始 revision |
| open_world | world_id | session 状态、首屏投影 |
| submit_command | CommandEnvelope | accepted、applied_tick 或错误 |
| query_projection | QueryKey/游标 | DTO、revision/delta |
| save_world | 保存类型/标签 | SaveCommitted 或错误 |
| load_world | save_id | 恢复结果、当前状态 |
| replay_world | 快照/输入段范围 | 进度、hash 对比、报告 |
| start/stop/pause/speed | 会话操作 | 状态事件 |
| submit_proposal | ProposalEnvelope | accepted/rejected/stale |
| model_health/switch | ModelControl | ModelHealth/operation |
| agent_run/approve/cancel | AgentControl | operation/trace |
| export/import | 范围/目标 | operation + 制品 |
| training_start/status | manifest | run/指标 |

每个用例定义权限、幂等、取消、错误 code 和审计；具体 DTO 在 JOB-0001/0004 冻结。

## 11. 不变量清单（首版）

- `WorldState.revision` 单调递增；tick 不回退。
- 任何 `EntityId` 在其 kind 内唯一且不再复用。
- 质量/资源账本非负，守恒式在允许损耗项后成立。
- 关系、库存、派系成员引用不能悬空。
- event sequence 在同 world/tick 唯一。
- accepted proposal 恰好应用一次；stale 不修改状态。
- 快照 hash 与 revision/输入段范围一致。
- projection 可删除重建，不得反过来影响权威状态。
- 关闭 session 后不再接受 command；已接受 command 不会只应用一半。

## 12. 实现顺序约束

1. 先冻结类型、版本、错误 code、canonical 序列化和 RNG 测试向量。
2. 再实现最小 tick 与单一系统。
3. 再实现 command/proposal/event + snapshot/replay。
4. 再让 UI 消费 projection。
5. 最后接 sidecar 和更多领域系统。

任何 job 若为了赶功能绕过上述顺序，必须在 contract 中写明临时旁路、关闭期限和不允许进入的持久数据。
