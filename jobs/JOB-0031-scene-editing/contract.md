# JOB-0031-scene-editing 契约（CAP-091 剧本/场景编辑 · Agent 层纯逻辑侧）

> 本文件在写代码之前冻结。`## 9` 是模板之外新增的一节（冻结数据类型与错误码闭集），
> 偏差记入 `verification.md` §6。代码以本节签名与字段顺序为准。

## 1. 身份与状态

- job_id：JOB-0031
- 状态：completed
- owner：u-scene
- 开始日期：2026-11-17
- 依赖 job / 外部决策：JOB-0011（agent-runtime 边界与 io_free 约束）、JOB-0022（`ContentErrorCode`
  风格与 `ContentRuntime::admit` 门禁范式）；无外部决策待定
- 是否可与其他 job 并行：yes；原因：只新增 `crates/agent-runtime/src/scene.rs`、
  `crates/agent-runtime/tests/scene.rs`，并在 `lib.rs` 加两处注册；与并行单元正在改的
  `crates/app-api/**`、`apps/**` 零文件交集
- 并行时不会触碰的其他 owned paths：`crates/agent-runtime` 其余既有模块文件（只读，不重写）

## 2. 目标

在 `agent-runtime` 内新增 `scene` 纯逻辑模块：场景/剧本数据模型、封闭错误码校验层、确定性可重入
执行状态机、以及复用 `CapabilityRegistry::adjudicate` + `CapabilityAuditLog` 的能力闸门；
`cargo test -p agent-runtime --all-targets` 从 395 passed 只增不减，`io-free scan agent-runtime`
命中数仍为 0。

### 对应 capability

- `CAP-091`：剧本/情节/场景/角色编辑生成 —— 本单元交付其中的**执行侧纯逻辑**（数据模型 + 校验 +
  状态机 + 能力闸门）；真实文件读写、渲染、审批接线、可回滚存储不在本单元。

### 非目标

- 本批明确不做：剧本文件的磁盘读写/JSON 落盘、Markdown 导出、UI 渲染、回滚快照。
  原因：`crates/agent-runtime` 在 `docs/dependency-rules.json` 中 `io_free: true`，这些属于
  `app-api` / `apps`。
- 本批明确不做：模型调用与剧本生成（`agent-runtime` 从不调用 `model_client`，见 crate 文档
  `lib.rs:57-65`），`scene` 只接受已经成形的结构，不"创作"它。
- 本批明确不做：`Approval` 接线。`Speak`/`Act` 一旦落到世界写操作，仍必须走
  `AgentRuntime` 现有 ACL/审批门禁；本单元不复制、也不旁路它。
- 不属于本批但发现的问题记录位置：`verification.md` §7。

## 3. 范围与所有权

### Owned paths（本批允许创建/修改）

```text
crates/agent-runtime/src/scene.rs        （新增）
crates/agent-runtime/src/lib.rs          （仅加 `pub mod scene;` 与一条 `pub use scene::{...}`）
crates/agent-runtime/tests/scene.rs      （新增）
jobs/JOB-0031-scene-editing/**           （本契约与 verification.md）
```

### Forbidden paths（即使相关也不改）

```text
crates/app-api/**
apps/**
crates/world-sim/**
crates/world-domain/**
packages/contracts/**
docs/**
Cargo.toml（根）
docs/dependency-rules.json
tools/**
tests/**
justfile
```

### 共享契约变更

- 是否改变 DTO/schema/RNG/tick 顺序/快照格式：no。
  `frozen_api.rs` 钉住的 8 个既有结构体（AgentSession、AgentMessage、ToolSpec、ToolContext<'a>、
  ToolOutput、Approval、Budget、TraceEvent）**一个未动**；`scene` 的 serde 形状是新增命名空间。
- `SceneState.tick` 是**场景内逻辑步数**，不写入任何世界快照，不参与 world tick 排序。
- 依赖：未新增 crate，未改 `crates/agent-runtime/Cargo.toml`（`tests/dependency_freeze.rs` 仍应
  看到 world-domain / model-client / mcp-client / serde / serde_json / thiserror）。
- 需要串行的其他 job：无。

## 4. 输入与约束

- 必读文档：`docs/dependency-rules.json`（`agent-runtime` 的 `io_free: true`）、
  `crates/agent-runtime/src/{plan.rs,content.rs,capability.rs,importer.rs,lib.rs}`、
  `jobs/_templates/contract.md`、`jobs/_templates/verification.md`
- 相关 ADR：无新增；沿用 JOB-0011 的"默认拒绝 + 每条拒绝都要审计"与 JOB-0022 的"错误码封闭集"
- 当前数据/快照版本：无快照变更
- 不可违反的不变量：
  1. `#![forbid(unsafe_code)]`、`#![deny(missing_docs)]`（crate 级，已存在）
  2. 无 IO：源码不得出现 `std::fs::`/`std::net::`/`std::process::`/`std::env::var`/`reqwest::`/
     `tokio::*`/`rusqlite::`/`TcpStream`/`TcpListener`/`UdpSocket`（boundary-check 红行）
  3. 无时钟、无随机、无 hash map 迭代：`advance` 是纯函数，同输入同输出
  4. 错误码是封闭集：`SceneErrorCode` 常量数组 + `as_str()`，不出现自由字符串错误码
  5. 每个被拒的能力请求都 append `CapabilityAuditLog`，拒绝不推进场景状态
  6. 校验失败不 panic、不回显违规载荷（detail 只命名字段/token/计数）
- 未决事项及采用的默认：
  - "场景图是否允许环"→ 采用 **DAG**（任一环含自环即 `scene_cyclic_script`），因为环让"可重入 +
    有界"必须靠运行时护栏，而静态拒绝更便宜、更好测
  - "跨场景进度由谁保存"→ 本单元只给 `SceneState`（可 serde）；落盘由 `app-api`
  - "中断原因是否进状态"→ 进：`SceneStatus::Finished { outcome, reason }`
- 安全能力：只用既有 `CapabilityRegistry` / `CapabilityGrant` / `CapabilityVerdict` /
  `CapabilityAuditLog`；不新开权限旁路
- 禁止引入的依赖/技术：tauri、react、tokio、reqwest、rand、rusqlite、std::fs/net/process

## 5. 设计摘要

- 模块与依赖边：`scene` → `crate::capability`、`crate::importer`、`crate::ManifestErrorCode`、
  `world_domain::{EntityId, EntityKind, Tick}`；被 `lib.rs` re-export。无反向依赖。
- 状态写者：`SceneRuntime` 是唯一持有 `SceneState` 的可变者；`advance` 借用 `&SceneState` 并返回
  新状态，绝不原位修改。调用方（`app-api`）负责持久化。
- 新命令/事件/proposal：`SceneEvent::{Advance, Choose{option}, Interrupt{reason}}`。
  一步一次事件；跳转本身算一步（目标场景的第 0 步在下一次调用执行）。
- 失败与降级：
  - 结构/内容校验失败 → `SceneError`（封闭码），不产生任何 `SceneEffect`
  - 能力被拒 → `permission`（复用 `ManifestErrorCode::PermissionNotGranted`），**审计照写**，
    状态不推进（"拒绝是免费的"，与 `Budget::would_exceed` 同一纪律）
  - 已结束的场景再收事件 → `scene_exhausted`，幂等拒绝
- 性能规模与最坏输入：`MAX_SCENES = 32` × `MAX_SCENE_STEPS = 64` = 2048 步；校验 O(场景数 × 步数
  + 跳转边数)，单次 `advance` O(1) + O(选项数)；无分配热点
- 回滚方案：删除 `src/scene.rs`、`tests/scene.rs`，撤销 `lib.rs` 两处注册即可完全回滚，
  无数据迁移、无快照格式变更

### 行为提取表

| 来源证据（旧代码路径/测试） | 可观察行为 | 新契约/规则 | 测试或 golden |
|---|---|---|---|
| `src/content.rs:1306-1330` `ContentRuntime::admit` | 逐个 outcome 写审计，首个拒绝拼 `capability=… code=…` 返回 permission | `SceneGate::admit` 同形；拒绝码复用 `CapabilityDenyCode::as_str()` | `gate_*` 系列 |
| `src/content.rs:191-298` `ContentErrorCode`（22 条，`ALL` + `as_str` + `Display`） | 错误码是封闭集，UI/测试/策略可命名同一件事 | `SceneErrorCode` 31 条，同三件套 + `ALL` | `error_codes_*` |
| `src/content.rs:305-371` `ContentError`（`MAX_DETAIL_BYTES=160`，char 边界截断） | detail 有界、不 panic | `SceneError` 同形，`permission()` + `manifest_code()` | `detail_is_bounded` |
| `src/importer.rs:508-698` `ImportFinding`/`scan`（`is_hard()` 5 条硬发现） | 控制符/bidi/`<script`/`data:`/可疑 scheme 是"坏输出"的既有形状 | 场景文本直接用 `scan()`，`is_hard()` 决定拒绝；Control/Bidi→`scene_control_character`，其余→`scene_forbidden_markup` | `text_safety_*` |
| `src/plan.rs` 模块文档「Determinism」 | 无时钟、无随机、无 hash map 迭代；首个违规步优先 | `advance` 同纪律；状态内集合用 `BTreeSet` 保证序列化顺序稳定 | `advance_is_deterministic` |
| `src/session.rs:27-90` `AgentSessionId`（`serde(try_from="String")`） | 反序列化跑同一套校验 | `SceneId`/`FlagId` 同形，非法 id 在 parse 期即失败 | `scene_id_*` |
| `src/capability.rs:737-760` `adjudicate` 对未声明工具返回空 | 未声明 = 无可审 = 静默放行 | `SceneGate::admit` 额外要求"必须已声明"，未声明用同一 `PermissionNotGranted` 拒绝（更严，不是旁路） | `undeclared_tool_is_refused` |

## 6. 测试与验收

### 必须新增/更新的测试

- 正向：剧本通过 `accept_script`；`SceneRuntime` 从 start 跑到 `Success`；Choice 分支设 flag；
  Branch 命中/落空；Jump 一步一跳
- 边界/失败：空剧本、超 32 场景、重复 id、未知 start、空场景、超 64 步、末步非 End、End 不在末位、
   authored `Interrupted`、空文本、超长字段、控制符/`<script>`、非 Being 参与者、未知参与者、
  非法地点、`Move.to` 非地点、超 8 条件、超 8 选项、空选项、`Wait 0`、未知跳转目标、
  自环/两场景环、已结束后再推进、Choice 步收到 Advance、非 Choice 步收到 Choose、WAIT 超上限
- 确定性/golden：同输入两次 `advance` 结果全等（含 effects 与 tick）；serde round-trip；
  两个 `BTreeSet` 字段序列化顺序稳定
- 回放/存档：`SceneState` serde round-trip 后继续推进与不 round-trip 结果一致
- 权限/安全：授予→放行；不授予→拒绝且审计 len 增长；未声明→拒绝；拒绝不推进状态；
  审计 sequence 递增；`hash` 随拒绝变化
- UI/E2E：不适用（纯逻辑层）
- 性能：不适用（上限由常量钉死）

### 验收命令（从仓库根运行）

```text
cargo test -p agent-runtime --all-targets
cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings
cargo fmt -p agent-runtime -- --check
cargo run --quiet -p boundary-check -- --rules docs/dependency-rules.json
cargo test --workspace --all-targets --no-fail-fast
```

每项真实退出码与原始输出记入 `verification.md` §3。

### 完成定义

- 对应 CAP 有真实入口（`agent_runtime::scene::*`）和证据（见 verification.md）
- 无越界依赖，`io-free scan agent-runtime` 命中数仍为 0
- `advance` 的确定性与 `SceneState` round-trip 有测试
- 坏输出/注入形状被拒绝且不 panic、不回显载荷
- 能力拒绝路径有审计
- 未完成项保留为缺口，不藏在注释/TODO 里

## 7. 风险与恢复

- 主要风险：`scene` 的 serde 形状将来被 `app-api` 当持久化格式使用后不易改 → 缓解：字段顺序与
  变体在本节 §9 冻结，后续变更需新 job 升版本
- 失败检测：`source_hygiene`（禁用字串）、`dependency_freeze`（依赖集）、boundary-check（IO）、
  clippy `-D warnings`、fmt
- 回滚步骤：删两个新文件 + 撤 `lib.rs` 两行
- 备份/数据恢复：无数据写入，无需备份
- 需要人工确认的门：无（本单元不引入新权限）

## 8. 交接

- 完成后哪些路径供下一 job 使用：`agent_runtime::scene` 全部公开项（见 §9）
- 下一 job 入口：`SceneScript` 的 JSON 落盘与 `SceneRuntime` 的渲染/审批接线在 `app-api`；
  建议新 job 直接用 `accept_script` + `SceneRuntime::step`，不要再实现一套校验
- 若阻塞：无

## 9. 冻结契约（数据类型与错误码闭集）

### 9.1 常量

```rust
pub const MAX_SCENES: usize = 32;
pub const MAX_SCENE_STEPS: usize = 64;
pub const MAX_SCENE_PARTICIPANTS: usize = 16;
pub const MAX_SCENE_CHOICES: usize = 8;
pub const MAX_SCENE_PRECONDITIONS: usize = 8;
pub const MAX_SCENE_ID_BYTES: usize = 64;
pub const MAX_SCENE_TITLE_BYTES: usize = 200;
pub const MAX_SCENE_TEXT_BYTES: usize = 2_048;
pub const MAX_SCENE_WAIT_TICKS: u64 = 10_000;
```

`SceneId` / `FlagId` 字母表：`[a-z0-9][a-z0-9_-]*`，1..=`MAX_SCENE_ID_BYTES` 字节。
空串、字母表外、反向跳字节问题一律 → `scene_invalid_id`（标识符是结构，不是文本，所以不复用
`scene_forbidden_markup`）。标识符校验发生在 `new()`，因此任何存在的 `SceneId` 值都合法。

### 9.2 数据模型（字段声明顺序即 serde 顺序，冻结）

```rust
pub struct SceneId(String);   // serde(try_from = "String", into = "String")
pub struct FlagId(String);    // 同上

pub enum SceneOutcome { Success, Failure, Interrupted }              // ALL: [Self; 3]
pub enum SceneInterrupt { Cancelled, TimedOut, ToolDenied }         // ALL: [Self; 3]
pub enum SceneFinishReason { Authored, Interrupted(SceneInterrupt) }
pub enum SceneStatus {
    Running,
    Finished { outcome: SceneOutcome, reason: SceneFinishReason },
}

pub enum SceneCondition {
    Always,
    FlagSet { flag: FlagId },
    FlagClear { flag: FlagId },
    Visited { scene: SceneId },
    NotVisited { scene: SceneId },
}

pub enum SceneTool { GenerateImage, SendMessage, SynthesizeSpeech }  // ALL: [Self; 3]
// as_str(): "scene.generate_image" / "scene.send_message" / "scene.synthesize_speech"

pub struct SceneChoice { pub label: String, pub target: SceneId, pub sets: Vec<FlagId> }

pub enum SceneStep {
    Speak  { speaker: EntityId, line: String },
    Act    { actor: EntityId, action: String },
    Move   { actor: EntityId, to: EntityId },
    Wait   { ticks: u64 },
    Branch { when: SceneCondition, target: SceneId },
    Choice { prompt: String, options: Vec<SceneChoice> },
    Invoke { tool: SceneTool, purpose: String },
    End    { outcome: SceneOutcome },
}

pub struct Scene {
    pub id: SceneId,
    pub title: String,
    pub participants: Vec<EntityId>,
    pub location: Option<EntityId>,
    pub preconditions: Vec<SceneCondition>,
    pub steps: Vec<SceneStep>,
}

pub struct SceneScript { pub scenes: Vec<Scene>, pub start: SceneId }

pub enum SceneEvent { Advance, Choose { option: usize }, Interrupt { reason: SceneInterrupt } }

pub struct SceneState {
    pub scene: SceneId,
    pub step: usize,
    pub tick: Tick,
    pub status: SceneStatus,
    pub flags: BTreeSet<FlagId>,      // 有序，序列化稳定
    pub visited: BTreeSet<SceneId>,   // 有序，序列化稳定
}

pub enum SceneEffect {
    Speak  { speaker: EntityId, line: String },
    Act    { actor: EntityId, action: String },
    Move   { actor: EntityId, to: EntityId },
    Wait   { ticks: u64 },
    Invoke { tool: SceneTool, purpose: String },
    Jump   { from: SceneId, to: SceneId },
    Finish { outcome: SceneOutcome, reason: SceneFinishReason },
}

pub struct SceneAdvance { pub state: SceneState, pub effects: Vec<SceneEffect> }

pub struct SceneGate { registry: CapabilityRegistry, audit: CapabilityAuditLog }
pub struct SceneRuntime { script: SceneScript, state: SceneState, session: String, gate: SceneGate }
```

`EntityId` 必须是 `EntityKind::Being`；`Scene.location` 与 `SceneStep::Move.to` 必须是
`EntityKind::{Settlement, Region, Location}` 之一。

### 9.3 函数签名

```rust
impl SceneId  { pub fn new(raw: impl Into<String>) -> Result<Self, SceneError>; pub fn as_str(&self) -> &str; }
impl FlagId   { pub fn new(raw: impl Into<String>) -> Result<Self, SceneError>; pub fn as_str(&self) -> &str; }
impl SceneScript {
    pub fn new(scenes: Vec<Scene>, start: SceneId) -> Result<Self, SceneError>;
    pub fn scene(&self, id: &SceneId) -> Option<&Scene>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
impl SceneState {
    pub fn start(script: &SceneScript) -> Result<Self, SceneError>;
    pub fn is_finished(&self) -> bool;
    pub fn outcome(&self) -> Option<SceneOutcome>;
}
impl SceneCondition { pub fn holds(&self, state: &SceneState) -> bool; }

pub fn accept_scene(scene: &Scene) -> Result<(), SceneError>;
pub fn accept_script(script: &SceneScript) -> Result<(), SceneError>;
pub fn advance(
    script: &SceneScript,
    state: &SceneState,
    event: SceneEvent,
) -> Result<SceneAdvance, SceneError>;

impl SceneGate {
    pub fn new(grant: CapabilityGrant) -> Self;
    pub fn declare(&mut self, tool: SceneTool, capabilities: CapabilitySet);
    pub fn set_grant(&mut self, grant: CapabilityGrant);
    pub fn capabilities(&self) -> &CapabilityRegistry;
    pub fn audit(&self) -> &CapabilityAuditLog;
    pub fn admit(&mut self, tool: SceneTool, session: &str, tick: Tick) -> Result<(), SceneError>;
}
impl SceneRuntime {
    pub fn new(script: SceneScript, session: impl Into<String>, gate: SceneGate)
        -> Result<Self, SceneError>;
    pub fn script(&self) -> &SceneScript;
    pub fn state(&self) -> &SceneState;
    pub fn gate(&self) -> &SceneGate;
    pub fn step(&mut self, event: SceneEvent) -> Result<Vec<SceneEffect>, SceneError>;
}
```

### 9.4 执行语义（冻结）

1. `advance` 一次执行**一步**。跳转也是步骤：`Jump` 效果发出后，目标场景的第 0 步在下一次调用执行。
2. tick 前进量：`Wait{ticks}` 前进 `ticks`；其余被执行的一步前进 1；`Interrupt` 前进 0。
   tick 溢出 → `scene_step_limit_reached`（用 `Tick::checked_add`，不 panic）。
3. 事件匹配：
   - `Advance` 可推进 `Speak/Act/Move/Wait/Branch/Invoke/End`
   - `Choose{option}` 只能落在 `Choice` 步；越界 → `scene_illegal_event`
   - 非 `Choice` 步收到 `Choose` → `scene_illegal_event`
   - `Choice` 步收到 `Advance` → `scene_illegal_event`
   - `Interrupt` 在 `Running` 态一律结束为 `Interrupted`（任何步都可以被打断）
4. `Branch` 条件为假时不产生效果，落到下一步；不提供 `else`。
5. 进入场景（start 或 Jump）时先判 `preconditions`：不满足 → `scene_precondition_unsatisfied`，
   且 `visited` 尚未插入该场景（因此 `Visited{self}` 作为前置恒假，`NotVisited{self}` 恒真）。
6. 已 `Finished` 的状态再收到任何事件 → `scene_exhausted`（幂等拒绝，不改状态）。
7. `SceneRuntime::step` = `advance` + 对本步 `Invoke` 效果逐个 `gate.admit`。任一被拒则返回 `Err`，
   **不写回新状态**（拒绝是免费的），但审计事件保留。
8. `scene.step` 越界（手工构造的非法状态）→ `scene_exhausted`；`state.scene` 不在脚本里 →
   `scene_unknown_scene`。

### 9.5 错误码闭集（32 条，顺序即 `ALL` 顺序）

```text
scene_invalid_id                scene_empty_script
scene_too_many_scenes           scene_duplicate_scene
scene_unknown_start             scene_empty_scene
scene_too_many_steps            scene_missing_ending
scene_misplaced_ending          scene_authored_interruption
scene_empty_text                scene_field_too_long
scene_control_character         scene_forbidden_markup
scene_too_many_participants     scene_duplicate_participant
scene_participant_not_being     scene_unknown_participant
scene_invalid_location          scene_move_target_not_location
scene_too_many_conditions       scene_too_many_choices
scene_empty_choice              scene_invalid_wait
scene_unknown_jump_target       scene_cyclic_script
scene_unknown_scene             scene_exhausted
scene_illegal_event             scene_step_limit_reached
scene_precondition_unsatisfied  scene_permission_not_granted
```

`SceneError { code: SceneErrorCode, detail: String }`，`MAX_DETAIL_BYTES = 160`，超长在 char 边界
截断并补 `…`；`Display` = `"{code}: {detail}"`；`impl std::error::Error`。
`SceneError::permission(detail)` → `scene_permission_not_granted`；
`manifest_code()` 对该码返回 `Some(ManifestErrorCode::PermissionNotGranted)`，其余 `None`
（与 `ContentError::manifest_code` 同一理由：两个门说同一种语言）。

### 9.6 校验顺序（冻结；首个违规决定错误码）

`accept_script`：
1. `scenes.len() == 0` → `scene_empty_script`
2. `scenes.len() > MAX_SCENES` → `scene_too_many_scenes`
3. 重复 `SceneId`（按声明顺序，后出现的那个）→ `scene_duplicate_scene`
4. `start` 不在场景集 → `scene_unknown_start`
5. 按声明顺序对每个场景跑 `accept_scene`
6. 按声明顺序、步序检查每个跳转目标（`Branch.target`、`Choice.options[].target`）存在 →
   `scene_unknown_jump_target`
7. 按声明顺序、步序检查 `SceneCondition::{Visited, NotVisited}.scene` 存在 →
   `scene_unknown_jump_target`（同一条码：脚本里任何指向不存在场景的引用）
8. 三色 DFS 环检测（声明顺序 + 步序，确定性）→ `scene_cyclic_script`（含自环）

`accept_scene`：
1. `title`：空 → `scene_empty_text`；> `MAX_SCENE_TITLE_BYTES` → `scene_field_too_long`；
   `scan()` 硬发现 → `scene_control_character` / `scene_forbidden_markup`
2. `participants`：> `MAX_SCENE_PARTICIPANTS` → `scene_too_many_participants`；
   重复 → `scene_duplicate_participant`；`kind() != Being` → `scene_participant_not_being`
3. `location`：`Some(id)` 且 kind 不是 Settlement/Region/Location → `scene_invalid_location`
4. `preconditions.len() > MAX_SCENE_PRECONDITIONS` → `scene_too_many_conditions`
5. `steps.is_empty()` → `scene_empty_scene`；`> MAX_SCENE_STEPS` → `scene_too_many_steps`
6. 逐步（步序）：`End` 不在末位 → `scene_misplaced_ending`；`End{Interrupted}` →
   `scene_authored_interruption`；`Speak/Act` 的 being 不在 participants →
   `scene_unknown_participant`；`Move.to` 非地点 → `scene_move_target_not_location`；
   `Wait{0}` 或 `> MAX_SCENE_WAIT_TICKS` → `scene_invalid_wait`；`Choice` 空选项 →
   `scene_empty_choice`，> `MAX_SCENE_CHOICES` → `scene_too_many_choices`；文本字段过长/含硬发现 →
   对应码
7. 末步不是 `End` → `scene_missing_ending`

detail 一律形如 `scene=<id> step=<n> field=<name> <finding|reason>`，只命名字段/token/计数，
不回显载荷。
