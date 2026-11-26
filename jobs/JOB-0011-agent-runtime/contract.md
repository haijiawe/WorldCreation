# JOB-0011 Agent Runtime（第一批切片：会话、trace、审批与工具注册）

- 状态：in progress —— **第一批切片已交付（2026-11-16，149 测试全绿，见 §7 收口裁决）**；**第二批切片已交付（2026-11-16，181 测试全绿，见 verification.md §10）**；**第三批切片部分交付（2026-11-17，269 测试全绿，CAP-094/CAP-095 均判"部分"，见 verification.md §11 与本文 §12）**；规划、编排、技能、MCP、记忆、UI、反馈统计属后续切片
- owner：主理人 + a1-agent-core
- 回滚点：`05a1593`

## 1. 目标

`agent-runtime` 是「外部 agent 操作本世界」的**唯一**通道，它的第一职责不是聪明，而是**可审计、可拒绝、不可越权**。本切片只做骨架与安全边界，不做规划与技能。

| CAP | 能力 | 本切片交付 |
| --- | --- | --- |
| CAP-100 | 会话、消息、流式聊天 | `AgentSession` 的创建/关闭/追加消息 + 单调 `sequence`；**不做流式**（流式属 m3-app-ai 之后的切片） |
| CAP-102 | 技能加载、worker、工具注册 | `ToolSpec` 注册表 + 调用分派 + 未知工具拒绝；**不实现任何具体工具** |
| CAP-104 | 审批、ACL、预算、不可信输入隔离 | `Approval`/`Acl`/`Budget` 三者的**判定函数**与拒绝码；不做 UI |
| CAP-105 | Trace、指标、历史、反思、自改进 | `TraceEvent` 追加式记录 + `trace_hash`；不做反思/自改进 |
| CAP-101/103/106/107/118/119/090-098 | 规划/编排/MCP/记忆/UI/反馈/导入导出 | **不做**，后续切片 |

## 2. 非目标

- 不接模型（`model-client` 的依赖已允许但本切片**不得**调用 `complete`）。
- 不写世界状态：`agent-runtime` 永不 `use world_sim`（依赖规则里也没有这条边）。
- 不做 HTTP、不做 Tauri 命令、不做数据库文件（内存 + 由 app-api 持久化，后续切片）。
- 不碰 `crates/world-*`、`app-api`、`studio`、`docs/**`、`jobs/**`、`justfile`、根 `Cargo.toml`。

## 3. 所有权

- 可写：`crates/agent-runtime/src/**`、`crates/agent-runtime/tests/**`（全部新建）。
- 只由主理人改：`crates/agent-runtime/Cargo.toml`（依赖冻结为 `world-domain` + `model-client`(仅类型) + `serde` + `serde_json` + `thiserror`；**禁** `tokio`、`reqwest`、`rusqlite`、`tauri`、`rand`）。

## 4. 冻结接缝

```rust
pub struct AgentSessionId(String);   // 非空、长度 <= 64、仅 [A-Za-z0-9_-]

pub struct AgentSession {
    pub id: AgentSessionId,
    pub opened_at_tick: Tick,
    pub closed_at_tick: Option<Tick>,
    pub messages: Vec<AgentMessage>,
    pub next_sequence: u64,
}

pub struct AgentMessage {
    pub sequence: u64,
    pub role: AgentRole,          // User, Assistant, Tool
    pub text: String,             // <= 64 KiB
    pub tool_call: Option<ToolCall>,
}

pub struct ToolSpec {
    pub name: &'static str,       // snake_case, 唯一
    pub description: &'static str,
    pub requires_approval: bool,
    pub writes_world: bool,       // true 的工具一律需要审批
    pub schema_json: &'static str, // JSON Schema 文本，启动时校验可解析
}

pub trait AgentTool {
    fn spec(&self) -> &'static ToolSpec;
    fn call(&self, input: &serde_json::Value, ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError>;
}

pub struct ToolContext<'a> { pub session: &'a AgentSessionId, pub tick: Tick, pub approval: Option<&'a Approval> }

pub enum Decision { Allow, Deny { code: DenyCode, reason: String } }

pub enum DenyCode { UnknownTool, NotApproved, AclDenied, BudgetExceeded, SchemaInvalid, UntrustedInput, WorldWriteForbidden }

pub struct Approval { pub tool: &'static str, pub granted_at_tick: Tick, pub expires_at_tick: Tick, pub scope: ApprovalScope }
pub struct Acl { /* allowed_tools: BTreeSet<&'static str> */ }
pub struct Budget { pub max_calls_per_session: u32, pub max_writes_per_session: u32, pub used_calls: u32, pub used_writes: u32 }

pub struct TraceEvent { pub sequence: u64, pub tick: Tick, pub kind: TraceKind, pub detail: String }
pub enum TraceKind { SessionOpened, MessageAppended, ToolCalled, ToolDenied, ApprovalGranted, ApprovalExpired, SessionClosed }

pub fn trace_hash(events: &[TraceEvent]) -> [u8; 32];   // blake3 over a canonical encoding
```

规则（不可协商）：

1. **默认拒绝**：`Acl` 未显式允许的工具一律 `DenyCode::AclDenied`；`writes_world == true` 且无有效 `Approval` 一律 `NotApproved`。
2. **审批有期限**：`tick >= expires_at_tick` 的审批视为过期，拒绝码 `NotApproved` 并在 trace 里追加 `ApprovalExpired`。
3. **预算**：任何一次调用先查预算，超限 `BudgetExceeded`，且**不消耗** trace sequence 之外的状态（不递增 used_*）。
4. **不可信输入**：`input` 里出现超过 8 KiB 的字符串、或嵌套深度 > 16，一律 `UntrustedInput`。
5. **自改进禁改权限**：本切片不实现自改进；若后续实现，`Acl`/`Budget` 必须只读。
6. 所有拒绝都产生 `TraceEvent`，`trace_hash` 必须随事件变化——测试要钉住这一点。

## 5. 验收命令

```powershell
$env:CARGO_TARGET_DIR='D:\WorldCreation\.tmp\target-a1'
cargo test -p agent-runtime --all-targets    # 0 失败；测试数 >= 30
cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings  # 0
cargo fmt -p agent-runtime -- --check                                      # 0
cargo doc -p agent-runtime --no-deps                                       # 0 警告
```

必须有的测试：未知工具拒绝、未审批写世界拒绝、审批过期拒绝、ACL 白名单外拒绝、预算耗尽拒绝（且 used_* 不递增）、超长/超深输入拒绝、`trace_hash` 对每次拒绝都变化、正常路径 sequence 单调且无空洞、会话关闭后所有调用被拒。

变异（私有 target `D:\WorldCreation\.tmp\a1-mut`）：删掉默认拒绝（改成 Allow）、删掉预算检查、让 `trace_hash` 忽略 `kind`，各让测试变红并贴原始输出。

## 6. 报告要求

- 一张「拒绝码 → 触发条件 → 测试名」的表。
- 明确写出本切片**没有**交付的能力（流式、规划、技能、MCP、记忆、UI、反馈统计）。
- 说明 `serde_json` 只用于工具入参，不用于权威状态（权威状态归 `world-sim`）。

## 7. 第一批切片收口裁决（2026-11-16，主理人）

`a1-agent-core` 交付 149 个测试（lib 78 + 集成 71）、五道门禁 exit 0，已并入真树（`crates/agent-runtime` 进 `members`）。下列 11 条裁定**后续切片不得推翻**。

| # | 歧义 | 裁定 |
| --- | --- | --- |
| A | §4 要求 `trace_hash` 是 blake3，但 §3 的依赖冻结里禁 `blake3` | 裁定**接受它自实现的 BLAKE3**（`src/hash.rs`，无 unsafe、1024 字节分块树），并有 7 条官方向量测试（含 1024/1025/2048 分块边界）。若将来允许外部 `blake3`，只替换 `hash::hash` 一处，摘要值必须逐字节不变（向量测试就是判据） |
| B | `ApprovalScope` 变体未定义 | 裁定 `OneShot`（用一次即耗尽）与 `Repeating`（窗口内可重复）两变体，这是**有效期与配额**语义。若将来要「工具级/世界级/实体级」的范围语义，必须**新增**字段或新类型，不许重用 `scope` 这个名字改变含义 |
| C | `WorldWriteForbidden` 无明文触发点 | 裁定：ACL 允许该工具、但 ACL 未授予「世界写能力」时用它；`NotApproved` 只留给「能力足够但没有有效审批」。七个拒绝码必须同时可达，`decision` 模块有穷尽匹配测试钉死 |
| D | 拒绝码映射未指定（会话未知/已关闭） | 裁定映射为 `AclDenied`（没有 `SessionUnknown` 码），同样写 `ToolDenied` 事件、同样不消耗预算 |
| E | 闸门顺序只约束了「预算先查」 | 裁定闸门顺序为 `session → 未知工具 → 文本总长 → JSON 解析 → 不可信输入 → schema → 预算 → ACL → 世界写能力 → 审批 → 调用`。预算在 ACL 与审批**之前**（耗尽时不泄露 ACL 细节），有专测钉住 |
| F | 分派入口签名未冻结 | 裁定用 `ToolOutcome { Allowed, Failed, Denied { code, reason } }` + `decision() -> Decision`：**工具自身报错走 `Failed`**（不写 `ToolDenied`、不算策略拒绝），策略拒绝走 `Denied`。二者混同会让审计失去意义 |
| G | `AgentRole`/`ToolCall`/`ToolOutput`/`ToolError` 形状未冻结 | 裁定 `ToolCall { tool, input_json: String }`（存 agent 提议的**原始 JSON 文本**，权威状态里没有 `Value` 树）、`ToolOutput { text }`、`ToolError { code, message }`、`AgentRole { User, Assistant, Tool }` |
| H | 「启动时校验 schema」没有启动钩子 | 裁定校验发生在 `ToolRegistry::register`（构造即启动）：坏 schema 在注册时被拒，不需要额外的生命周期点 |
| I | `model-client` 是声明后未使用的依赖 | 裁定**本切片保留**（§3 已冻结「仅类型」），但它是空依赖；在 `Cargo.toml` 注明理由。后续若 `cargo udeps` 要干净，由主理人在接模型的那一批删或真正使用 |
| J | 传递依赖里出现 tokio/reqwest 与禁用清单冲突 | 裁定**禁用清单约束本 crate 自己的声明与使用**，不约束传递依赖（`model-client` 内部用 tokio 是它的分配）。`dependency_freeze` 与 `source_hygiene` 两个测试从「声明」与「源码引用」两侧夹住，这才是能机器判定的东西 |
| K | `crates/agent-runtime/Cargo.toml` 归属 | 授权它建（crate 尚不存在）。依赖已复核为 `world-domain` + `model-client`(未使用) + `serde` + `serde_json` + `thiserror`，无 `tokio`/`reqwest`/`rusqlite`/`tauri`/`rand` |

另外三条我验收时确认为「必须写进后续切片前置」的事实：

- **`serde_json` 只用于工具入参**：`ToolCall::input_json` 是原始文本；`Value` 树只在一次调用的生命周期内存在（解析 → 深度/字符串检查 → schema 校验 → 交给工具），出栈即丢。trace 的规范编码与 `trace_hash` 是手写定长/小端编码，**不经过 serde 的序列化顺序**——所以改一个字段的 `derive` 顺序不会悄悄改变审计摘要。这条是「审计可信」的地基，后续任何把 `TraceEvent` 改成 serde 序列化的提案都必须先证明摘要不变。
- **字段顺序用源码文本扫描而非 `offset_of!`**：`repr(Rust)` 允许编译器重排字段（实测 `offset_of!(AgentSession, id) == 16`），`offset_of` 只能证明布局、证明不了契约冻结的**声明顺序**。`frozen_api` 因此扫源码。后来的「冻结 API」测试都应照这个办法写。
- **畸形 target 与假绿的两个已踩过的坑**（来自本轮全部单元的汇总）：`Copy-Item` 还原源码会保留旧 mtime，cargo 不重编，于是「变异改回去」后仍红或仍绿；跨树共享 `CARGO_TARGET_DIR` 会让 cargo 产出任何源码组合都解释不了的产物。任何变异实验都必须用私有 target + 刷 mtime，并在输出里看到 `Compiling <crate>`。

## 8. 第二批切片：规划、技能、记忆（CAP-101 / CAP-103 / CAP-106，2026-11-16 冻结）

第一批切片把「能不能安全地调一个工具」做成了机器可证的事。第二批要回答的是**「凭什么决定调哪个」**，并且必须在不破坏那条安全边界的前提下回答。

### 8.1 一条铁律：规划器没有特权

第一批的闸门链（§4.5）是所有工具调用的唯一入口。规划器**只能提议 `PlanStep`**，不能执行、不能跳过、不能预先批准任何东西：

- `Plan` 里出现的每个工具名必须在 `ToolRegistry` 中已注册，否则整份计划在**接受时**被拒（`PlanError::UnknownTool`），不等到执行时才发现。
- 计划不会绕过 `Acl`/`Budget`/`Approval`/不可信输入隔离——它只影响「先试哪个工具」，不影响「允许不允许」。
- 规划器**不许**读写 `Acl`/`Budget`/`Approval`（编译期靠可见性，运行期靠测试断言它们的取值在 `plan()` 前后不变）。

### 8.2 冻结接缝

```rust
// crates/agent-runtime/src/plan.rs

pub const MAX_PLAN_STEPS: usize = 8;

pub struct PlanRequest {
    pub session: AgentSessionId,
    pub tick: Tick,
    pub goal: String,                 // 人类或上层 agent 给的目标，不可信文本
    pub tools: Vec<ToolSpec>,         // 可用工具的只读快照（由调用方给，不从全局读）
    pub memory_digest: [u8; 32],      // 记忆内容的摘要，不是记忆本体
}

pub struct PlanStep {
    pub tool: String,
    pub input_json: String,           // 原始 JSON 文本，与 ToolCall.input_json 同源
}

pub struct Plan {
    pub steps: Vec<PlanStep>,         // 1..=MAX_PLAN_STEPS
    pub rationale: String,            // 仅供 trace，绝不参与判定
}

pub trait Planner {
    fn plan(&self, request: &PlanRequest) -> Result<Plan, PlanError>;
}

pub enum PlanError {
    UnknownTool { tool: String },
    TooManySteps { count: usize, max: usize },
    Empty,
    InputTooLarge { bytes: usize, max: usize },
    Placeholder,                      // 占位实现专用，见 §8.5
}

/// 接受前的唯一校验点。任何 Planner 的产出都必须过这里。
pub fn accept_plan(plan: Plan, registry: &ToolRegistry) -> Result<Plan, PlanError>;
```

```rust
// crates/agent-runtime/src/skill.rs

pub struct SkillSpec {
    pub name: String,
    pub description: String,
    pub steps: Vec<PlanStep>,
}

/// 内存内注册表。加载/解析在 app-api（它拥有 IO），这里只存已解析的 spec。
pub struct SkillRegistry { /* private */ }

impl SkillRegistry {
    pub fn new(specs: Vec<SkillSpec>) -> Result<Self, SkillError>;  // 重名/空名/0 步/超长 一律 Err
    pub fn get(&self, name: &str) -> Option<&SkillSpec>;
    pub fn names(&self) -> Vec<&str>;                                // 已排序
    pub fn is_empty(&self) -> bool;
}

pub enum SkillError {
    DuplicateName { name: String },
    EmptyName,
    EmptySteps { name: String },
    TooManySteps { name: String, count: usize, max: usize },
    DescriptionTooLong { name: String, bytes: usize, max: usize },
}

/// 把技能展开成计划：步骤逐个过 `accept_plan` 的同一份校验。
pub fn plan_from_skill(
    registry: &ToolRegistry,
    skill: &SkillSpec,
) -> Result<Plan, PlanError>;
```

```rust
// crates/agent-runtime/src/memory.rs

pub const MEMORY_CAP: usize = 64;
pub const MEMORY_TEXT_MAX_BYTES: usize = 512;

pub enum MemoryKind { Observation, Decision, Denial, Advice, Reflection }

pub struct MemoryRecord {
    pub sequence: u64,        // 单调，从 1 起
    pub tick: Tick,
    pub kind: MemoryKind,
    pub text: String,         // 已截断到 MEMORY_TEXT_MAX_BYTES
}

/// 有界、确定性淘汰（满了丢最旧的）。无 IO——持久化由 app-api 负责。
pub struct MemoryStore { /* private */ }

impl MemoryStore {
    pub fn new() -> Self;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
    pub fn push(&mut self, tick: Tick, kind: MemoryKind, text: &str) -> MemoryRecord;
    pub fn recent(&self, kind: Option<MemoryKind>, limit: usize) -> Vec<&MemoryRecord>;
    pub fn digest(&self) -> [u8; 32];   // 供 PlanRequest.memory_digest
}
```

### 8.3 确定性要求

- `agent-runtime` 是 `io_free: true` 的 crate，**零 IO、零时钟、零 tokio**；所有时间来自参数 `Tick`。
- `MemoryStore` 的淘汰与 `recent()` 的顺序只依赖插入顺序；**不许**用 `HashMap` 迭代序。
- `digest()` 用第一批切片已冻结的自实现 BLAKE3（`crate::hash`），沿用同一版本化规范编码：`sequence(u64 LE) | tick(u64 LE) | kind(u8) | text_len(u32 LE) | text bytes`，逐条拼接后求 BLAKE3。
- `plan_from_skill` 必须**纯函数**：同一 `(SkillSpec, ToolRegistry)` 两次调用产出逐字段相等的 `Plan`。
- **`agent-runtime` 里不许出现任何模型调用**：LLM 规划器是 `Planner` 的一个实现，放在 `app-api`（它才有 `ModelPort`）。这条是本切片的分层核心，与 `ModelPort` 在 `model-client`、AI 泵在 `app-api` 的分工一致。

### 8.4 所有权

可写：

- `crates/agent-runtime/src/{plan,skill,memory}.rs`（新建）
- `crates/agent-runtime/src/lib.rs`（加 3 个 `pub mod` 与 re-export）
- `crates/agent-runtime/tests/{plan,skill,memory}.rs`（新建）

只由主理人改：`crates/agent-runtime/Cargo.toml`（**不许加任何依赖**）、根配置、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`、`assets/**`。

**硬约束**：不许改第一批切片的既有语义（七个拒绝码、闸门链顺序、`trace_hash` 编码、`ToolOutcome` 形状）；不许削弱任何既有测试。

### 8.5 必须存在的证明

1. **未知工具在计划被接受时就死**：计划引用未注册工具 → `accept_plan` 返回 `PlanError::UnknownTool`，且**此时没有任何工具被调用**（用计数型 `AgentTool` 证明调用次数为 0）。
2. **步数上限**：`MAX_PLAN_STEPS + 1` 步被拒；`MAX_PLAN_STEPS` 步通过（边界两侧各一个测试，不许只测一侧）。
3. **空计划被拒**：0 步 → `PlanError::Empty`。
4. **规划器没有特权**：`plan()` 前后 `Acl`/`Budget`/`Approval` 的取值逐字段不变（同一份 `ToolContext` 快照比较）；且即使 `Plan` 里排了需要审批的工具，`call_tool` 仍然照旧走审批链（复用第一批的拒绝测试，**不许新开一条旁路**）。
5. **记忆有界**：`MEMORY_CAP + 10` 次 `push` 后 `len() == MEMORY_CAP`，最旧 10 条不见、最新一条还在；`sequence` 严格递增无空洞。
6. **截断可见**：超过 `MEMORY_TEXT_MAX_BYTES` 的文本被截断（按 UTF-8 字符边界，不许切出半个字符），并有一条测试用多字节汉字证明切点合法。
7. **digest 稳定**：同一内容两次 `digest()` 相等；改一个字、改一个 `kind`、改一个 `tick` 三者都必须让 digest 变（三个独立断言）。
8. **技能注册表守卫**：重名/空名/0 步/超步/超长描述各自 `Err`，五个变体各一个测试。
9. **`plan_from_skill` 纯函数**：两次调用逐字段相等；且 `SkillSpec.steps` 引用未知工具时返回 `PlanError::UnknownTool`。

### 8.6 验收命令

```
cargo test -p agent-runtime --all-targets
cargo clippy -p agent-runtime --all-targets --all-features -- -D warnings
cargo fmt -p agent-runtime -- --check
cargo doc -p agent-runtime --no-deps
cargo run -p boundary-check -- --rules docs/dependency-rules.json
```

期望全 exit 0；基线是**第一批的 149 个测试**，**不许减少任何既有测试**；`boundary-check` 里 `agent-runtime` 仍是 `io_free` 报 `0 io hit(s)`（当前 22 个 `.rs`，会变多但必须仍为 0 命中）。

### 8.7 变异（3 条，私有副本 + SHA-256 还原证明）

1. 把 `accept_plan` 的未知工具检查删掉 → 证明 1 必须变红。
2. 把 `MemoryStore::push` 的容量裁剪去掉（`Vec` 无界增长）→ 证明 5 必须变红。
3. 把 `digest()` 里的 `kind` 去掉 → 证明 7 的「改 kind 必须变 digest」必须变红。

变异必须**能编译**才算数，贴原始失败断言文本；每次变异后 `cargo clean -p agent-runtime` 再跑。

### 8.8 明确不做

- **不做 LLM 规划器实现**（属 `app-api`，需要 `ModelPort`；本切片只冻结 `Planner` trait）。若本切片要留一个占位实现，只能是返回 `PlanError::Placeholder` 的 `PlaceholderPlanner`，且**不许**让它默默返回空计划冒充成功。
- 不做 MCP（CAP-107）、不做流式聊天（CAP-100 后半）、不做 UI（CAP-118）、不做自改进反馈回写（CAP-119）、不做导入导出（CAP-090..098）。
- 不做记忆持久化（app-api 的事）、不做反思生成（CAP-119）。

## 12. 第三批切片：外部工具权限与插件能力（CAP-094 / CAP-095，2026-11-17 冻结）

> 本节记录**已经落地的边界**，后续切片不得推翻；证据与变异见 `verification.md` §11。判定：CAP-094 **部分**、CAP-095 **部分**。

### 12.1 上限与封闭码（新增的常量与枚举，改动即破坏兼容）

| 名称 | 值 | 位置 |
|---|---|---|
| `MAX_HOST_BYTES` | 253 | `src/network.rs` |
| `MAX_LABEL_BYTES` | 63 | `src/network.rs` |
| `MAX_REQUEST_BYTES` | 2048 | `src/network.rs` |
| `MAX_RULE_BYTES` | 300 | `src/network.rs` |
| `MAX_ALLOWLIST_RULES` | 64 | `src/network.rs` |
| `MAX_CAPABILITIES_PER_TOOL` | 8 | `src/capability.rs` |
| `MAX_CAPABILITY_HOSTS` | 8 | `src/capability.rs` |
| `MAX_CAPABILITY_AUDIT_EVENTS` | 1024 | `src/capability.rs` |
| `MAX_MANIFEST_BYTES` | 65536 | `src/plugin.rs` |
| `MAX_PLUGIN_ID_BYTES` / `MAX_PLUGIN_NAME_BYTES` / `MAX_PLUGIN_VERSION_BYTES` | 64 / 128 / 32 | `src/plugin.rs` |
| `MAX_MANIFEST_PERMISSIONS` | = `MAX_CAPABILITIES_PER_TOOL`（8） | `src/plugin.rs` |
| `MAX_PERMISSION_HOSTS` | = `MAX_CAPABILITY_HOSTS`（8） | `src/plugin.rs` |
| `MANIFEST_SCHEMA_VERSION` | 1 | `src/plugin.rs` |

封闭码集（**只许追加，不许改名/复用**）：

- `NetworkDenyCode`：解析失败 11 个（`ALL`）+ 策略结果 `NotAllowlisted`（**故意不在 `ALL` 里**：它不是"输入非法"，而是"输入合法但不被允许"，两者必须能区分）。
- `NetworkRuleError`：12 个（规则写错）。
- `CapabilityDenyCode`：3 个（`network_not_allowlisted` / `filesystem_not_granted` / `process_not_granted`）。
- `CapabilityError`：5 个（声明构造失败）。
- `ManifestErrorCode`：19 个，全部以 `manifest_` 前缀，`ALL` 可枚举。

### 12.2 判定点的位置（不可绕过性）

`AgentRuntime::call_tool` 的闸门链现在是 **12 步**，能力裁决插在 **第 10 步**（ACL 之后、审批之前）：

1 会话 → 2 未知工具 → 3 尺寸 → 4 解析 → 5 不可信输入 → 6 schema → 7 预算 → 8 ACL → 9 世界写 → **10 能力** → 11 审批 → 12 提交。

要求：

- 能力裁决**必须在** `tool.call()` 之前，且**必须**对每个请求写一条审计记录（得逞也写）。删掉审计写入 = 7 条测试变红（`verification.md` §11.4-③）。
- 拒绝沿用 `DenyCode::AclDenied`（`DenyCode` 冻结在 7 个，不许加），机器可读码放 reason 的 `capability=<label> code=<code>` 与审计事件的 `code` 字段。
- `TraceKind` 同样冻结在 7 个：得逞写 `ToolCalled`，拒绝写 `ToolDenied`。声明了能力的工具在 `ToolCalled` 的 detail 里多 `caps=<a|b|…>`，**未声明能力的工具 detail 逐字节不变**（这是既有 181 条测试不被打扰的原因）。

### 12.3 网络语义（`NetworkPolicy`）

- 默认拒绝：空规则表对任何目标都答 `NotAllowlisted`。
- 规则只描述 **host**，不接受 URL/scheme/路径/userinfo/通配符；后缀规则以 `.` 开头，**不覆盖裸域**（`.example.com` 不含 `example.com`）。
- **端口三态**：`默认`（不写端口 = 只匹配 scheme 默认端口）、`精确(u16)`、`任意`（`:*` 或 `:any`）。带端口的 host 必须显式写规则，否则默认端口规则不放行。
- 决策**不含 path/query**：审计标签只到 `network:host`，URL 的查询串不可能漏进日志。
- 以下输入各有**具名**拒绝码，不允许任何一条"没考虑到就放行"：`file://` / 其它 scheme、`user@host` 与 `user:pass@host`、IPv4/IPv6/IPv4-mapped/八进制/十六进制/纯数字 IP 字面量、`localhost` 与单标签主机名、非 ASCII 域名、超长 host/label、端口 0/越界/非数字。

### 12.4 插件语义（`PluginManifest` / `PluginRegistry`）

- 解析是**纯函数**：`parse(&[u8])` / `parse_str(&str) → Result<_, ManifestError>`，**不读文件系统**。上限顺序：字节长度 → UTF-8 → JSON → `untrusted::check_value`（深度 16 / 单串 8192）→ 字段白名单 → 各字段语义。
- **未知字段一律拒绝**（不是忽略）：`deny_unknown_fields` 语义，detail 里的字段名经 `sanitise_key` 处理后才进错误信息。
- 版本必须是裸 `MAJOR.MINOR.PATCH`（数字、`u32` 范围内）；预发布/构建元数据**拒绝**，因为当前没有比较它们的语义。
- **权限只能收缩**：注册时 `manifest.capabilities() ⊆ registry.grant`，否则整个插件被拒（`manifest_permission_not_granted`）且**不留下部分注册**。
- **插件之间互不影响**：声明按 id 分开存放；`PluginRegistry` 没有"放宽授权"的方法；`CapabilityGrant::intersect` 只减不增（有测试钉死）。
- **同一 id 重复注册拒绝**；`register_bytes` 是"全有或全无"。

### 12.5 明确不做（属宿主层）

- 不做真实网络调用（`io_free` 红线）、不做 `webSearch`/`githubTools` 具体工具。
- 不做审计落盘/轮转/防篡改（只给 `to_json_line()` 与 `capability_audit_hash()`）。
- 不做 allowlist 的配置加载（从哪读属宿主）。
- 不做脚本执行、不做沙箱、不做进程/内存隔离；`Process`/`Filesystem{scope}` 只是**声明**，不映射到真实资源。
- 不做 manifest 签名校验、不做插件生命周期/热加载、不做公共后缀表。
