# JOB-0004-simulation-slice 契约

## 1. 身份与状态

- job_id：JOB-0004-simulation-slice
- 状态：completed（2026-11-16，见 `verification.md`）
- owner：主理人（契约与集成）+ 并行子代理（s0-core / s5-lenses / s2a-sqlite-saves / s2b-session / s3-api / s4-ui / w1-worldctl / w2-fault / w3-host / w5-compose / u-save-port / u-sim-truth / h1-tighten / p1-perf / s6-audit）
- 开始日期：2026-11-16
- 依赖 job：JOB-0003-world-generation（completed）、JOB-0002-deterministic-kernel（completed）
- 是否可与其他 job 并行：与 JOB-0006（宇宙星图）不可并行（共享 LOD 索引与焦点缓存）；与 JOB-0005（AI 闭环）可并行，本批只留 ModelPort 端口不接模型。

## 2. 目标

把已有的确定性地基（ID/tick/RNG/量化/快照容器/生成器）组装成**第一条能跑起来的世界链路**：一个世界、一颗主星、少量区域与 being，固定 tick 推进 → 产生事件 → 投影到 UI → 存档 → 装载 → 回放出同一 hash。

验收的实质是四条不可替代的性质：

1. **同输入同 hash**：同 seed、同输入段、不同速度档，最终快照字节一致。
2. **UI 不是世界**：React 只收到投影分页，收不到 `WorldState`；关闭重开窗口不销毁后台会话。
3. **存档可恢复**：在快照写、rename、DB commit 三个点杀进程都能恢复，不产生半批事实。
4. **回放不联网**：回放路径不请求模型、不读墙钟、不读环境变量。

### 对应 capability

> **更正（2026-11-16，收口时按 `docs/06-feature-matrix.md` §2 注册表重核）**：本表初版把 CAP-021…CAP-027 的内容名整体错位了一格（把 021 写成"being 需求与移动"、022 写成"资源与环境反馈"、023 写成"社交接触"、024 写成"事件与编年史"、025 写成"存档/装载/回放"、026 写成"投影与增量"）。注册表才是权威定义，下表已按它重写；`verification.md` §4 用同一套编号判定覆盖。这与 JOB-0003 收口时发现的同类错误同源：**写契约时不该凭记忆填 CAP 号**。

| CAP | 注册表内容 | 本批实际交付 | 判定 |
|---|---|---|---|
| CAP-020 | 固定 tick、系统 stage、提交顺序 | 固定整数 tick、九 stage 显式顺序、change buffer 稳定排序、backpressure 不跳 tick | 覆盖 |
| CAP-021 | 世界事件总线、事件契约、sink | `EventEnvelope` 契约、每 tick `sequence` 单调唯一、`state.narrative.events` 为唯一 sink、消费者只读 | 覆盖（订阅/取消侧属 CAP-002，未做） |
| CAP-022 | 编年史、时间线、世界记忆投影 | 仅 `event_feed` 分页投影（可从快照重建、分页稳定） | **部分**：无编年史归档、无世界记忆 |
| CAP-025 | 题材注册、模块清单、引擎耦合审计 | `SystemRegistry` 注册与校验、`parallel_conflicts()`、`boundary-check` 依赖/确定性审计 | 覆盖（"规则包编译"未做） |
| CAP-026 | 世界生命周期与运行状态机 | `WorldSession` 七状态机、非法转移 `IllegalTransition`、暂停中保存、失败后可装载 | **部分**：UI 关闭不隐式销毁只有设计约束，无测试 |
| CAP-027 | 系统性能画像与 cadence 成本 | `TickOutcome.stage_timings` 只带操作计数；C1 基线逐系统耗时由 `tests/performance` 记录 | **部分**：cadence 成本只测不减（无地板/空转反证） |
| CAP-005 | 命名存档、自动保存、导出导入 | 保存/装载、两阶段提交、保留最近 3 代、崩溃窗口可恢复 | **部分**：无命名存档、无自动保存、无导出导入 |
| CAP-004 | 多世界/项目目录与切换 | `list_worlds` 枚举、切换世界时重开会话、坏记录报 `INTERNAL` | **部分**：无分叉、无世界差异 |
| CAP-018 | 世界实体实例化与规则集编译 | `WorldOutput → WorldState` 物化（现仅在 `worldctl`）后可 tick、可存档、可回放到同一 `state_hash` | **部分**：宿主侧"新建世界"命令未做；规则集编译未做 |
| CAP-001 | 桌面启动、窗口、日志与错误诊断 | 复用 JOB-0001（新增两条命令仍走同一 correlation id 与日志格式） | 复用 |

### 非目标

- 不做真实经济/市场/税收/军队/外交（JOB-0007/0008）。
- 不做完整行为树/记忆/情绪（JOB-0009）。
- 不接模型（JOB-0005）；`ModelPort` 只留端口与确定性降级桩。
- 不做宇宙尺度多星系统（JOB-0006）；本批单星单世界。
- 不做 `parallel_safe` 的真实并行（本批全部 `false`，基准留到 JOB-0006）。

## 3. 范围与所有权

| 路径 | 归属 | 内容 |
|---|---|---|
| `crates/world-sim/**` | sim-core | `WorldState`、`System`/`SystemContext`/`ChangeSet`、注册表、applier、tick 推进、事件日志、最小系统集 |
| `crates/world-sim/src/persist/**` | session-store | 会话状态机、快照读写（走 `world-store`）、输入段记录、回放 |
| `crates/app-api/**` | api-projection | 命令与投影用例、wire DTO、错误码映射 |
| `packages/contracts/src/generated/**` | api-projection | 由 `just generate` 产出，禁止手改 |
| `apps/studio/src/**` | studio-page | 世界页、控制条、投影渲染、五态 |
| `tools/dev/worldctl/**` | worldctl | 无头 CLI |
| `tests/replay/**`、`tests/fault-injection/**` | fault-injection | 回放等价、S1 三处故障注入 |
| `crates/world-domain/**` | **主理人** | 只允许主理人按需扩类型；施工方不得改 |

### Forbidden paths

- 任何施工方不得改 `docs/**`、`jobs/**`、`assets/content/**`、`justfile`、根 `Cargo.toml`、`docs/dependency-rules.json`、`tests/kernel-vectors/**`、`tools/dev/boundary-check/**`。
- 不得在 `crates/world-*/src` 引入墙钟/睡眠/环境随机/网络（边界检查器强制）。
- 不得让 React 直接持有或重建世界状态（`docs/02` §4 已机器强制）。

## 4. 输入与约束

- `Tick` 从 `Tick::ZERO` 起，`quantum = 1 游戏小时`（世界本地历由 `WorldClock` 决定，见 `docs/05` §7.1）。
- 单写者：只有 `world-sim` 写 `WorldState`；`world-gen` 的产物是**生成输入**，装载后不再变。
- RNG 键固定 `(world_seed, system_id, entity_id, tick, purpose_id, draw_index)`；每个系统每个实体每次 tick 从 `draw_index = 0` 起，禁止跨系统共享流。
- 所有持久量整数或 `Fixed`（Q20）；金额 `i64` 最小单位。
- 每个 mutation 必须可诊断：`kind`、`subject`、`field`、`after`；不允许裸 `serde_json::Value` patch。
- 提交顺序固定 `(stage, system_id, aggregate_kind, entity_id, mutation_sequence)`；`mutation_sequence` 来自系统内确定性循环。
- 系统间不共享可变集合；`SystemContext` 只给只读视图 + 本系统自己的 RNG 作用域。

## 5. 设计摘要

### 5.1 已冻结的接缝（后续批次不得改名；改名即快照破坏）

```rust
// crates/world-sim/src/state/ —— 九段，字段只能追加（postcard 按声明顺序编码）
pub struct WorldState {
    pub meta: WorldMeta,            // world_id, world_seed, tick, revision, generator_version, dataset_version, clock
    pub physical: Physical,         // 生成产物：主星、行星、地质、气候、区域、地点
    pub ecology: Ecology,           // 物种、生物量、资源点
    pub economy: Economy,           // JOB-0007 填充；本批只有空结构与版本号
    pub society: Society,           // beings、关系
    pub civilization: Civilization, // JOB-0008 填充
    pub polity: Polity,             // JOB-0008 填充
    pub narrative: Narrative,       // 事件序列、编年史
    pub system_state: SystemState,  // 每系统自己的 last_run_tick 等显式状态
}

// crates/world-sim/src/system.rs —— trait 与上下文；系统实现在 src/systems/ 下
pub trait System {
    fn meta(&self) -> &SystemMetaDescriptor;
    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError>;
}

pub struct SystemContext<'a> {
    pub state: &'a WorldState,      // 只读
    pub tick: Tick,
    pub rng: RngScope<'a>,          // 本系统本 tick 的作用域，key 里已含 system_id
    pub events: &'a [EventEnvelope], // 本 tick 已发生的事件（只读，按 sequence 升序）
}

pub struct ChangeSet { /* 私有 */ }   // push(Mutation) / iter() / is_empty() / len()
pub enum Mutation { /* 穷尽枚举，按聚合分段 */ }
```

- `SystemRegistry::new(Vec<Box<dyn System>>) -> Result<Self, RegistryError>`：校验 `SystemId` 唯一、`Stage` 合法、`StateLens` 已登记、`cadence.ticks() > 0`、`parallel_safe: true` 不得与同 stage 的冲突共存。**不**校验同一系统内 `reads ∩ writes`：读—改—写是正常形状（早期草案把它当自相矛盾拒绝，结果逼得 `needs_system`/`resource_system`/`narrative_system` 在 `reads` 里撒谎，见 `docs/05` §9.5）。
- 注册表按 `(stage, system_id)` 排序执行；同一 stage 内本批一律串行（六个系统全部 `parallel_safe: false`）。`parallel_conflicts()` 公开同 stage 两两的 `WriteWrite`/`WriteRead` 冲突，是把 `parallel_safe` 变成真门的依据。
- `applier::apply(state: &mut WorldState, cs: &ChangeSet, ctx: &ApplyContext) -> Result<ApplyReport, ApplyError>`：先全量校验（范围、版本、不变量），再按提交键排序落地；任一失败整 tick 回滚（`WorldState` 未被触碰——实现上先 clone 分段校验或先收集再落，二者择一并写清）。
- `WorldSession` 状态机：`Loading → Ready → Running ⇄ Paused → Saving → Running`，异常进 `Failed`，关闭进 `Closed`；`Backpressured` 是 `Running` 的子态（继续收 tick 但不排新 tick，见 `docs/05` §7）。非法转移返回 `SessionError::IllegalTransition{from,to}`。
- `advance_once(...) -> Result<TickOutcome, SimError>`，`TickOutcome { tick, revision, events: usize, mutations: usize, stage_timings: Vec<(Stage, u64)> }`。事件本体只在 `state.narrative.events`，`events` 只报数量（两份真相会让回放比对分裂）；`stage_timings` 是操作计数不是耗时（tick 路径禁读时钟）。
- 投影三档与 `docs/07` §4 一致：本批只实现第一档（小 DTO JSON，≤256KB/页）。**页面信封、游标语义与三个视图的行类型见 §5.3（本批冻结）。**
- 存档：`save_world` 写 `world-store` 快照（55 字节头、postcard、`payload_hash = blake3(未压缩 payload)`）+ 记录输入段；**先写快照、再事务提交指针**，保留上一代；`load_world` 校验 `schema_version` 与 `payload_hash`。
- 回放：`replay_world(snapshot, inputs, to_tick)` 重放输入段并逐步比较 `revision` 与每 tick 的 `state_hash`（`blake3(postcard(WorldState))`）。

### 5.2 本批最小系统集（每个都必须有"删掉它就有测试变红"的证明）

| 系统 | stage | cadence | reads | writes | 做什么 |
|---|---|---|---|---|---|
| `calendar_system` | `CommitFacts` | 1 | `Meta`, `Physical`, `Society` | `Narrative` | 只在本地日边界追加 `calendar.day_boundary` 事件；`meta.tick`/`meta.revision` 由 `advance_once` 推进（系统再写就是重复写入），`last_run` 由驱动统一发 `SetLastRun` |
| `needs_system` | `ResolveDomains` | 1 | `Society` | `Society` | being 的饥饿/精力按 tick 衰减（整数 Q20），下限钳制 |
| `movement_system` | `DecideLocal` | 1 | `Physical`, `Society` | `Society` | 饥饿 > 阈值时迁往同区域内有食物、`EntityId` 最小的地点（跨区域取全局最小）。v1 状态无坐标无邻接，**"向最近食物点移动一格"做不到**，这是显式近似 |
| `resource_system` | `ResolveDomains` | 6 | `Physical`, `Society` | `Physical`, `Society` | 食物点按再生速率恢复，上限钳制；采集扣减 |
| `contact_system` | `Sense` | 1 | `Society` | `Narrative` | 同一地点内按 `EntityId` 升序取前 N 对生成接触事件（有界，避免 O(n²)） |
| `narrative_system` | `CommitFacts` | 1 | `Physical`, `Society`, `Narrative` | `Narrative` | 每 tick 追加一条 `narrative.tick_digest` 摘要事件（本 tick 的事件数），不开 RNG |

`reads`/`writes` 按 `run()` 实际访问的段声明。冲突清单（`parallel_conflicts()`）：`calendar`(1) × `narrative`(6) 在 `Narrative` 上 `WriteWrite`，`needs`(2) × `resource`(4) 在 `Society` 上 `WriteWrite`；两者串行执行，因为本批 `parallel_safe` 全为 `false`。

**"删掉就有测试变红"的判据是排除 `system_state.last_run` 之后的 `content_hash`，不是 `state_hash`**：驱动每 tick 都发 `SetLastRun`，用 `state_hash` 比较会让空系统恒绿。

### 5.3 投影查询契约（JOB-0004 冻结；裁决 studio-page 施工中提出的 8 条接口歧义，另加 3 条本批自身的漏洞）

施工方（`studio-page`）在实现世界页时提出 8 个契约缺口，全部在此裁决。**这些形状是被测试钉住的，不是建议。**

1. **命令形参必含 `world_id`**：`{ world_id: String, view: String, cursor: Option<String>, limit: Option<u32> }`。`docs/07` §3 要求查询键含 `world_id`，而本契约早先草案漏了它，导致页面无法把查询限定到选定世界（`worldId` 只能当 React `key` 用）。缺 `world_id` → `INVALID_ARGUMENT`。
2. **`limit`**：缺省 100，上限 500；超上限 → `INVALID_ARGUMENT`（**不静默截断**，静默截断会让 UI 以为看到了全部）。
3. **信封**：`ProjectionPage { world_id: String, view: String, revision: String, reset: bool, rows: Vec<Row>, next_cursor: Option<String>, projection_hash: Option<String> }`。`revision` 与行内所有 u64（`tick`/`revision`/`sequence`）**一律十进制字符串**：`number` 超 2^53 会静默丢精度，而目标是十万 tick 级模拟。
4. **`rows` 是唯一行载体**（不用 `items|detail` 二选一）：单行视图的 `rows` 长度为 1，客户端不为两种形状写两条路径。
5. **`next_cursor` 恒以 `null` 出现**（`Option` 不加 `skip_serializing_if`）；客户端仍须同时接受「字段缺失」与 `null`。恰好填满 `limit` 但已无更多行时也是 `null`——游标只在真有下一行时存在。
6. **`reset` 语义**：**成功返回的页（无论首页还是带游标页）`reset` 恒为 `false`**；`reset: true` 只出现在 `STALE_REVISION` 错误的 `details.page` 里。客户端不得据 `reset` 清屏。
7. **游标有效期与陈旧返回形态**：`BACKPRESSURE` **不**使游标失效（瞬时状态，原位重试合法）；**只有 `STALE_REVISION` 使游标失效**，且它是一次**错误返回**而不是一页数据：`ApiError { code: "STALE_REVISION", details: { cursor_revision, current_revision, page } }`，其中 `page` 是一整页新鲜的首行页（`reset: true`）。理由：`ApiError` 没有行字段，把行塞进 `details` 让客户端既能按码分支、又不必自己再发一次请求。必须有测试：`backpressure_keeps_the_cursor_valid`、`stale_revision_invalidates_the_cursor`。
8. **超载降级**：`PROJECTION_PAYLOAD_TOO_LARGE` 表示该页越过 256KB 上限；推荐步长 100 → 25 → 10 → 5，仍超则报错而**不截断**（截断等于静默少数据）。
9. **`event_feed` 顺序**：服务端按 `(tick desc, sequence desc)` 返回；客户端不得依赖它做正确性推理，也不得反转它（显示层防御性重排是允许的，但必须不改变集合）。
10. **`projection_hash` 本批恒为 `null`**（保留字段、不进 v1），避免 UI 对未实现的完整性校验形成依赖。
11. **世界列举**：本批新增 `list_worlds() -> Vec<WorldSummary { world_id, name, tick, revision }>`。理由：`get_app_info` 不含 `world_id`，否则页面只能落在「未选择世界」分支，没有真实入口。

视图与行类型（`docs/07` §4.1 的封闭枚举在本批的子集）：

| view | Row | 排序 | 页大小默认/上限 |
|---|---|---|---|
| `world_overview` | `WorldOverviewRow { world_id, name, tick, revision, being_count, alive_count, location_count, calendar: { year, day_of_year, hour, minute } }` | 单行 | 1 / 1 |
| `being_list` | `BeingRow { being_id, name, location_id, location_name, hunger_bp, energy_bp, alive }` | `being_id` 升序 | 100 / 500 |
| `event_feed` | `EventRow { sequence, tick, kind, subject_id, summary }` | `tick desc, sequence desc` | 100 / 500 |

`projection_query` 是这三个视图的**唯一**入口；不存在 `query(view, params)` 这种把参数塞进 `serde_json::Value` 的泛型形态（`docs/05` §11 禁止裸 `Value` patch 的同一理由）。

#### 5.3.1 施工期澄清（JOB-0004 已实现并钉住，不是建议）

`crates/app-api/src/projection.rs` 实现时遇到 17 处上面没写死的地方，逐条裁决如下；每条都有测试。

1. **只 `u64` 变字符串**。`hunger_bp`/`energy_bp`（`i32`）、`being_count`/`alive_count`/`location_count`（`u32`）、`calendar` 各字段仍是 JSON 数字（远低于 2^53）。`sequence` 虽是 `u32`，按第 3 条一律出字符串。
2. **两种实体 id 形状不同，别混**：`world_id` 是 **32 位小写 hex**；`being_id`/`location_id`/`subject_id` 是 **26 位大写 base32**（领域 `EntityId` 文本形）。客户端看着像，语义完全不同。
3. **`EventRow.summary` 是不透明展示文本**，服务端按 `<kind> by <actor>` 渲染（`system:<id>` / `entity:<base32>` / `user`）。事件负载是二进制、没有文本字段，故客户端**不得解析**它，只显示。
4. **`BeingRow.location_name` 找不到对应地点时回退为地点 id 文本**（字段类型是 `String`，没有 `null`）。
5. **`world_overview` 与 `limit` 的关系**：`limit` 仍按第 2 条校验（`0` 与 `>500` 都 `INVALID_ARGUMENT`），但**视图本身钳到 1 行**，不因共享默认 100 而报错。它**不接受游标**（单行没有下一行可绑）。
6. **游标也绑 `world_id`**（第 138 行只写了 view/revision/last key）。跨世界游标 → `INVALID_ARGUMENT`（"cursor belongs to world …"）。理由：否则 A 世界的游标能翻 B 世界的页，而 revision 区分不出这两个世界。
7. **游标线格式** `p1.<world_hex>.<view>.<revision>.<key>`，`key` 为 `being_list` 的 base32 id、`event_feed` 的 `<tick>-<sequence>`。全部成分严格 canonical（拒绝符号/前导零/空白），解析失败时错误信息**指名哪一段**坏了。
8. **预算是按整份编码后的信封测量**（行 + 游标字符串），256 KiB = 262 144 字节，触发条件是严格 `>`。
9. **`suggested_limit` 在 `world_overview` 上为 `null`**（单行不可再切；建议 25 会让客户端去要一个不存在的页），在 5 行下限处也为 `null`。
10. **陈旧首行页本身超预算时**，返回 `PROJECTION_PAYLOAD_TOO_LARGE`（预算在构造该页时就检查，早于把它塞进陈旧错误里）。客户端应缩小后重试，而不是从 `details` 里接一个超大负载。
11. **`list_worlds` 按 `world_id` 升序**（契约原本没写顺序；确定性线序优于宿主的迭代顺序）。每条记录都校验（world_id 为 canonical 小写 hex、`tick`/`revision` 为 canonical 十进制），坏记录 → `INTERNAL`，因为那是宿主 bug。
12. **冻结签名里没有 `correlation_id`**，故新增 `projection_query_with_correlation_id`；无 id 的入口用固定串 `"projection_query"` 而不是现编一个随机 id。
13. **校验优先级（确定性）**：`world_id` → `view` → `limit` → 游标解码 → 陈旧 revision → 预算。错误信息只报第一个失败的检查。
14. **`crates/world-sim/src/projection.rs` 的 `ProjectionCursor`/`ProjectionPage` 是内部词汇，不复用为线格式**：`ProjectionCursor` 只是 `u64` 偏移，`world_sim::ProjectionPage` 没有 `world_id`/`view`/`projection_hash`。两者同名不同物，实现时不要互相转。
15. **投影 DTO 已进生成契约**：`just generate` 会输出 `ProjectionView`（含 `as const` 对象与 `PROJECTION_VIEWS` 元组）、`ProjectionRequest`、`ProjectionPage`、`ProjectionRow`、`CalendarFields`、`WorldOverviewRow`、`BeingRow`、`EventRow`、`WorldSummary`。**UI 禁止手写这些类型的副本**——施工期的手写占位已经漂移过一次（多出 `food_total_g`/`region_count`、`BeingRow` 用 `id` 缺 `location_id`、信封 `revision` 写成 `number`），而只有再生成才能发现。
16. **`workspace` 侧对应关系**：`crates/app-api` 因此新增对 `world-sim` 的依赖（读 `WorldState` 造 DTO）。这是 `docs/dependency-rules.json` 里 `app-api` 的合法依赖，不是越界。
17. **本模块不产生 `BACKPRESSURE`**：它由队列层产生。投影层只保证「`BACKPRESSURE` 不会让游标失效」，用测试 `backpressure_keeps_the_cursor_valid` 模拟该语义。
18. **Tauri 命令的参数形状（本条是施工中发现的真缺陷，契约原文有误）**：原文把命令写成 `projection_query(request: ProjectionRequest)`，那样 Tauri 只会接受 `{ "request": { … } }` 信封，而 §5.3 让 UI 发的是扁平对象 `{ world_id, view, cursor, limit }` —— 结果是命令体一次都没真正执行，`invoke` 直接因反序列化失败被拒。落地形状：`#[tauri::command(rename_all = "snake_case")]`，形参为 `request: Option<ProjectionRequest>` 加 `world_id`/`view`/`cursor`/`limit` 四个可选形参，命令体把「扁平四参」与「嵌套 `request`」两种形状合并成一个请求（两者都给时以扁平为准），缺失或冲突按 §5.3 的校验优先级报 `INVALID_ARGUMENT`。`rename_all = "snake_case"` 不是装饰：Tauri 2 默认把 Rust 形参名转成 camelCase，于是 `world_id` 会被当成 `worldId` 收不到值，表现为「总是缺 world_id」。三种形状都必须有测试：纯扁平、纯嵌套、两者并存。
19. **`list_worlds` 与 `projection_query` 必须先能打开一条会话/目录**：`worlds/` 不存在时 `list_worlds` 返回空列表而不是错误（首次启动就是这样）；`projection_query` 的 `world_id` 必须能在索引里找到，否则 `INVALID_ARGUMENT`（不是 `INTERNAL`）。

### 5.4 无头 CLI `worldctl`（JOB-0004 冻结）

图形界面是给人和视觉的；`worldctl` 是**同一条链路**的无头入口，用来在没有窗口的情况下复现 bug、跑长 tick、在 CI 里验证存档与回放。它不是调试辅助工具，而是"世界能脱离 UI 运行"这件事的证据。

```text
worldctl new    --dir <path> --seed <u64> --archetype <name> [--name <text>]
worldctl tick   --dir <path> --ticks <n>
worldctl info   --dir <path>
worldctl save   --dir <path>
worldctl replay --dir <path> --to <tick>
worldctl query  --dir <path> --view <view> [--limit <n>] [--cursor <c>]
```

1. **stdout 只输出结果**（每行一个紧凑 JSON 对象），**日志一律走 stderr**。这样 `worldctl ... | ConvertFrom-Json` 可解析，而人类仍能在终端看到进度。
2. `new` 用 `world-gen` 生成世界、实例化 `WorldState`、写第一代存档；同一 `--seed` 与 `--archetype` 必须产出相同的 `state_hash`（与 `tests/world-golden` 的生成结果一致）。
3. `tick` 用 `WorldSession::advance(n)`；`info` 打印 `{ world_id, tick, revision, state_hash, alive_count }`。
4. `replay --to` 从最新存档回放到目标 tick 并打印 `ReplayReport`；不一致时退出码 1 并打印首个分歧的 tick 与两侧 `state_hash`。
5. `query --view` 直接调 `app-api` 的 `projection_query`，用来证明投影不依赖 Tauri。
6. **退出码**：0 成功；1 运行期失败（回放分歧、装载损坏、非法状态）；2 用法错误。与 `new-system`/`kernel-vectors` 一致。
7. `worldctl` 属 `tools/dev`（`dev-tools` 模块），可以依赖 `app-api`/`world-sim`/`world-gen`/`world-store`；**不得**依赖 `tauri`、`react`。

### 5.5 行为提取表

| 旧代码证据 | 旧行为 | 新契约 |
|---|---|---|
| `engineClock.ts:35-37,120-130,180-215` | 墙钟驱动、可跳 tick | 固定 tick，只允许 backpressure（`docs/01` §6） |
| `SimulationOrchestrator.ts:150,394-428` | renderer 拥有世界 | 世界在 Rust；React 只拿投影 |
| `engineStateStore.ts:978-1005` | Zustand 当世界库 | Zustand 只存 UI 临时态 |
| `beingAutonomousEngine.ts` | 每 being 每帧自主 | 每 being 每 tick 一次，RNG 键含 entity_id |
| `bulk.ts:125-216` | 只回 LOD 的批量接口 | 本批只做分页投影；LOD 属 JOB-0006 |

## 6. 测试与验收

- **确定性**：同 seed 跑 1,000 tick 两次，逐步 `state_hash` 相同；不同 seed 不同；改变任一系统实现必须让 golden 变红。
- **回放**：跑 200 tick、存档、从存档 + 输入段回放到 200 tick，`state_hash` 相同；回放路径注入"网络调用即失败"的桩。
- **投影**：`revision_cursor` 过期返回 `reset`；页面字节上限；UI 单测证明不 import `crate::state`。
- **故障注入（S1，Windows 必跑）**：① 快照写一半 → 旧快照仍可装载；② 写完成、rename 前 → 同上；③ rename 完成、DB 指针提交前 → 装载到旧代，第二次 save 成功。三处都用真实杀进程（`Stop-Process -Force`）而不是 mock。
- **会话**：关闭窗口不销毁会话（`docs/01` U2）；非法状态转移返回 `IllegalTransition`。
- **性能（只记录）**：1,000 being × 1,000 tick 的每 stage 耗时、事件数、快照字节、RSS，写进 verification 作 C1 初版基线。

```text
just setup-check
just check-generated
just check-boundaries
just check-assets
just kernel-vectors
just world-golden
just lint
just test
just test-replay
just test-fault-injection
just test-e2e
just verify
```

## 7. 风险与恢复

- 主要风险：① `WorldState` 一次定义过大导致后续每批都要改快照格式；② 最小系统集写得像玩具，JOB-0007 全部重写；③ 投影分页在 1,000 being 上不够快；④ 故障注入在 Windows 上依赖文件占用语义。
- 缓解：字段只追加、九段先建空壳；每个系统都必须带"删掉它测试就红"的证据；投影先做小 DTO + 明确上限，二进制档留到 JOB-0006 的度量之后。
- 回滚：`git revert` 到 JOB-0003 的提交。

## 8. 交接

- 供 JOB-0005 使用：`ModelPort` 端口位置、`expires_at_tick` 语义、proposal 校验入口（`ApplyAcceptedProposals` stage）。
- 供 JOB-0006 使用：投影分页协议、`revision_cursor`、`state_hash`。
- 供 JOB-0007/0008 使用：`Economy`/`Civilization`/`Polity` 空壳与 `System` 注册流程（`just new-system`）。
- 供 JOB-0013 使用：`tests/fault-injection` 的 Windows 行与 `just test-fault-injection`。
