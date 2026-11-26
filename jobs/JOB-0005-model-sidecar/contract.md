# JOB-0005-model-sidecar 契约

## 1. 身份与状态

- job_id：JOB-0005-model-sidecar
- 状态：completed（2026-11-16，见 `verification.md`；CAP-019 未交付，注册表亦未为本批次登记能力行，见该文件 §4）
- owner：主理人（契约、接缝、集成）+ 并行子代理（m1-model-port / m4-sidecar / m7-anthropic / m2-world-ai / m3-app-api / m3b-app-api / m5-ai-panel / m6-model-probe / c4-ai-hash / r7-model-e2e / x1-audit-model）
- 开始日期：2026-11-16
- 依赖 job：JOB-0004-simulation-slice（completed）——需要 `WorldSession`、`WorldState`、`ChangeSet`、`ErrorCode` 全集
- 可并行：与 JOB-0006（星图）可并行；不可与 JOB-0009（Being 叙事，消费 AI）并行

## 2. 目标

让世界在**不破坏确定性**的前提下被模型驱动：

1. 模型调用只有一个入口（`ModelPort`），业务代码看不到 HTTP。
2. 模型只产出 **proposal**，永远不能直接写世界；接受与否由世界在 tick 边界判定。
3. 模型离线/超时/坏 JSON/队列满时，tick 绝不阻塞，世界照常推进并留下可观察的降级痕迹。
4. 回放不联网：已接受的事实进输入段，重放时注入，不调用 `ModelPort`。
5. 全部可验证：结构化输出、取消、过期、离线降级、回放一致，各有测试与真实证据。

**出口标准（`docs/03`）**：complete/stream/cancel/结构化 proposal/离线/过期/回放通过。

## 3. 非目标

- 不做云端模型与 API Key（OPEN-06 首版仅本地 sidecar）。
- 不做训练、数据集、模型登记（JOB-0012）。
- 不做 Agent Runtime 的工具/权限/MCP（JOB-0011）。
- 不做流式 UI 打字机效果：`ModelPort` 必须**支持**流式事件，但 v1 的 UI 只显示最终文本与状态。
- 不引入新 `ErrorCode` 变体：模型超时/离线映射到 `MODEL_UNAVAILABLE`，参数问题映射到 `INVALID_ARGUMENT`，队列满映射到 `BACKPRESSURE`，提案过期映射到 `STALE_PROPOSAL`。

## 4. 冻结的接缝（施工中不得改名、不得改字段顺序）

### 4.1 `world-domain::proposal`（主理人写，**已落盘**，见 `crates/world-domain/src/proposal.rs`）

```rust
pub const PROPOSAL_KIND_BEING_ACTION: &str = "being_action";
pub const BEING_ACTION_SCHEMA_VERSION: u8 = 1;
pub const BEING_ACTION_PAYLOAD_LEN: usize = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BeingIntent { Idle, Forage, Rest, Move, Socialize }

impl BeingIntent {
    pub const ALL: [Self; 5];
    pub const fn code(self) -> u8;          // 稳定线码 0..=4，永不复用
    pub const fn as_str(self) -> &'static str;   // "idle" | "forage" | ...
    pub const fn from_code(code: u8) -> Option<Self>;
    pub fn parse(text: &str) -> Option<Self>;    // 只认精确小写
}

pub struct BeingActionPayload { /* 字段私有 + accessor */ }

impl BeingActionPayload {
    pub const fn new(being_id: EntityId, intent: BeingIntent) -> Self;
    pub const fn being_id(self) -> EntityId;
    pub const fn intent(self) -> BeingIntent;
    pub const fn schema_version(self) -> u8;
    pub fn to_bytes(self) -> [u8; BEING_ACTION_PAYLOAD_LEN];
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, DomainError>;
}
```

**编码不用 postcard**（原计划如此，实施时改为固定 18 字节布局，理由写在模块文档里）：

| offset | 宽度 | 字段 |
|---|---|---|
| 0 | 1 | `BEING_ACTION_SCHEMA_VERSION` |
| 1 | 16 | `EntityId::raw()` 大端 |
| 17 | 1 | `BeingIntent::code()` |

理由：payload 会被存进 `ProposalEnvelope.payload` 并按哈希比较、从输入段回放，自描述格式会把"序列化器版本"引入"同一份提案"的定义；而 `world-domain` 刻意没有序列化依赖。长度不是 18、schema 未知、intent 码未注册，三者分别报错（前两个是存档损坏，第三个是模型要求了不存在的东西）。

理由（为什么放在 `world-domain`）：AI 需要表达"让这个 being 做什么"，而"做什么"必须是**封闭枚举**（`docs/05` §6.1：规则命令不允许携带任意表达式）。放在 `world-domain` 是因为 `world-ai`（造 payload）与 `world-sim`（解 payload 并落到状态）都要用它，而 `world-ai` 不允许依赖 `world-sim`。

**已实测**：`cargo test -p world-domain --lib` → 76 passed（新增 11 个），`from_bytes` 拒绝长度≠18/多一字节/schema≠1/码 99，`to_bytes` 布局位置性可断言。

### 4.2 `world-sim` 的状态与提案落地（主理人写）

```rust
// state.rs：Being 追加最后一个字段（postcard 只能追加）
pub struct Being {
    /* … JOB-0004 的既有字段 … */
    pub intent: BeingIntent,   // 新：AI/玩家指定的意图；系统读它，不写它
}

// world-sim/src/proposal.rs
pub const STATE_SCHEMA_VERSION: u32 = 2;   // Being.intent 之后的存档布局版本

pub struct AcceptedProposal {
    pub proposal_id: ProposalId,
    pub base_tick: Tick,
    pub accepted_at_tick: Tick,
    pub context_hash: [u8; 32],
}

pub enum ProposalOutcome {
    Accepted(AcceptedProposal),
    Rejected { code: &'static str, detail: String },  // STALE_PROPOSAL / INVALID_ARGUMENT / PERMISSION_DENIED
}

/// 主体在某一 tick 的因果指纹：blake3(postcard(subject_snapshot))。
/// 请求时算一次放进 context_hash，落地时再算一次比较；不等即 STALE_PROPOSAL。
pub fn subject_fingerprint(state: &WorldState, subject: EntityId) -> Option<[u8; 32]>;

// session.rs 追加
impl<S: SaveSink> WorldSession<S> {
    pub fn submit_proposal(&mut self, envelope: ProposalEnvelope) -> Result<ProposalOutcome, SessionError>;
    pub fn pending_proposals(&self) -> &[AcceptedProposal];
    pub fn proposals_applied(&self) -> u64;
    pub fn proposals_rejected(&self) -> u64;
    pub fn proposals_expired(&self) -> u64;
}
```

落地规则（`advance_once` 内、`ValidateInputs` 阶段、任何系统运行之前，按 `(base_tick, proposal_id)` 升序）：

1. `expires_at_tick < current_tick` → `proposals_expired += 1`，丢弃，记一条 `proposal.expired` 事件（`source=system`）。
2. `subject_fingerprint` 当前值 ≠ `context_hash` → `proposals_rejected += 1`，丢弃，记 `proposal.stale`。
3. `kind` 未知 → `proposals_rejected += 1`，记 `proposal.unknown_kind`。
4. payload 解不出 → `proposals_rejected += 1`，记 `proposal.malformed`。
5. 否则写 `Being.intent`（一条 `SetIntent` mutation）并记 `proposal.accepted` 事件，`proposals_applied += 1`。

**accept 之后意图不会被系统改动**：`needs_system` / `movement_system` **读** `intent` 决定行为，**不写**它。这是"AI 提供选择、世界提供物理"的分界，也是测试"AI 真的改变了世界"的抓手：同一 seed，`intent=Forage` 的 being 饥饿度必须比 `intent=Idle` 降得快。

### 4.3 `crates/model-client`（model-port 子代理写）

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage { pub role: ChatRole, pub content: String }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChatRole { System, User, Assistant }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sampling { pub temperature_milli: i32, pub top_p_milli: i32, pub max_tokens: u32, pub seed: Option<u64> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsonSchemaSpec { pub name: String, pub schema: serde_json::Value, pub strict: bool }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRequest {
    pub request_id: String,
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub sampling: Sampling,
    pub json_schema: Option<JsonSchemaSpec>,
    pub timeout_ms: u64,
    pub priority: u8,
    pub metadata: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Usage { pub prompt_tokens: u32, pub completion_tokens: u32 }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FinishReason { Stop, Length, Cancelled, Timeout, Error }

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Latency { pub enqueue_ms: u64, pub ttft_ms: u64, pub total_ms: u64 }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelResponse {
    pub request_id: String,
    pub text: String,
    pub usage: Usage,
    pub finish: FinishReason,
    pub model_id: String,
    pub config_id: String,
    pub latency: Latency,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelError {
    Unavailable { detail: String },
    Timeout { limit_ms: u64 },
    Cancelled,
    BadResponse { detail: String },
    SchemaViolation { detail: String },
    Http { status: u16, detail: String },
    Io { detail: String },
}
impl ModelError {
    pub const fn code(&self) -> &'static str;   // "MODEL_UNAVAILABLE" | "MODEL_TIMEOUT" | "MODEL_CANCELLED" | …
    pub const fn is_retryable(&self) -> bool;   // Timeout/Unavailable/Http5xx=true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelHealth { pub ready: bool, pub model_id: Option<String>, pub context_tokens: Option<u32>, pub detail: String }

pub struct CancelToken { /* clone-able, fire()-able; 已取消后 complete 立即返回 Cancelled */ }
impl CancelToken { pub fn new() -> Self; pub fn fire(&self); pub fn is_fired(&self) -> bool; pub fn child(&self) -> Self; }

#[async_trait::async_trait]
pub trait ModelPort: Send + Sync {
    async fn complete(&self, req: ModelRequest, cancel: CancelToken) -> Result<ModelResponse, ModelError>;
    async fn health(&self) -> ModelHealth;
}

pub struct LlamaServerPort { /* base_url, default_model, client */ }
impl LlamaServerPort {
    pub fn new(base_url: impl Into<String>, default_model: impl Into<String>) -> Self;
    pub fn with_timeout(self, timeout_ms: u64) -> Self;
}

/// 脚本化的确定性假模型：给 world-ai / app-api 的测试用，不联网。
pub struct MockModelPort { /* 队列化的应答脚本 */ }
impl MockModelPort {
    pub fn new(responses: Vec<Result<ModelResponse, ModelError>>) -> Self;
    pub fn from_texts(texts: impl IntoIterator<Item = impl Into<String>>) -> Self;
    pub fn calls(&self) -> Vec<ModelRequest>;
}
```

约定：
- `LlamaServerPort` 只允许 OpenAI 兼容端点 `POST {base}/v1/chat/completions` 与 `GET {base}/health`；`json_schema` 映射为 `response_format: {"type":"json_schema","json_schema":{"name","schema","strict"}}`（已实测该 server 接受此形状）。
- `model` 字段透传；`config_id = "<model>@<base_url>"`，`model_id` 取响应里的 `model`。
- 超时由 `tokio::time::timeout` 施加；取消由 `CancelToken` 与 `select!` 竞争；两者都要在错误里区分 `Timeout` 与 `Cancelled`。
- **不重试**在 `complete` 内部自动发生；重试策略由调用方（app-api）显式决定，`is_retryable()` 是给它的判据。

### 4.4 `crates/model-client/src/sidecar.rs`（sidecar 子代理写）

```rust
pub struct SidecarConfig {
    pub server_path: PathBuf,
    pub model_path: PathBuf,
    pub host: String,            // 默认 "127.0.0.1"
    pub port: u16,               // 默认 18080
    pub context_tokens: u32,     // 默认 4096
    pub gpu_layers: Option<u32>, // None = 不传 -ngl
    pub threads: Option<u32>,
    pub extra_args: Vec<String>,
    pub startup_timeout_ms: u64, // 默认 60_000
}
impl SidecarConfig {
    /// 依次尝试：显式参数 → WORLDCREATION_LLAMA_SERVER / WORLDCREATION_MODEL_GGUF → <data_dir>/models/llama-server/llama-server.exe。
    /// 找不到返回 None（不是错误：AI 功能降级为不可用）。
    pub fn discover(explicit_server: Option<PathBuf>, explicit_model: Option<PathBuf>, data_dir: &Path) -> Option<Self>;
    pub fn base_url(&self) -> String;
    pub fn to_args(&self) -> Vec<String>;
}

pub struct SidecarHandle { /* child + port + base_url + logs */ }
impl SidecarHandle {
    pub fn spawn(config: &SidecarConfig, log_dir: &Path) -> Result<Self, SidecarError>;
    pub fn base_url(&self) -> &str;
    pub fn pid(&self) -> u32;
    /// 阻塞轮询 /health 直到 ready 或 startup_timeout_ms；不忙等（sleep 50ms 步长，仅此处允许墙钟）。
    pub fn wait_until_ready(&mut self) -> Result<(), SidecarError>;
    pub fn is_running(&mut self) -> bool;
    pub fn stop(&mut self) -> Result<(), SidecarError>;  // 结束进程并等待退出；幂等
}
impl Drop for SidecarHandle { /* 尽力 stop，绝不 panic */ }
pub enum SidecarError { NotFound{searched:Vec<String>}, Spawn{detail}, NotReady{waited_ms, detail}, AlreadyStopped }
```

- `sidecars/llama/manifest.json` 记录**期望**的二进制与参数（不含二进制本身），`sidecars/llama/README.md` 写清楚"从这里放什么、去哪拿"。
- 进程生命周期归 `app-api`（`AiRuntime`），`model-client` 只提供能力。

### 4.5 `crates/world-ai`（world-ai 子代理写）

**完全同步、确定性、无 IO**。所有异步与网络在 `app-api`。不依赖 `world-sim`（规则不允许），故上下文用自己定义的 DTO。

```rust
// context.rs
pub struct ContextBeingView {
    pub being_id: EntityId,
    pub name: String,
    pub location_name: String,
    pub hunger_bp: i32,
    pub energy_bp: i32,
    pub alive: bool,
    pub hour: u8,
    pub day_of_year: u16,
    pub nearby_beings: u8,
}
impl ContextBeingView { pub fn fingerprint(&self) -> [u8; 32]; }   // blake3(postcard(self)) — 诊断用，**不进信封**

pub struct ContextView {
    pub world_id: WorldId,
    pub tick: Tick,
    pub revision: u64,
    pub subject: ContextBeingView,
    pub legal_intents: Vec<BeingIntent>,
}
impl ContextView {
    pub fn context_hash(&self) -> [u8; 32];     // blake3(postcard(self))
    pub fn to_messages(&self) -> Vec<ChatMessage>;
    pub fn to_request(&self, request_id: &str, model: &str, timeout_ms: u64, priority: u8) -> ModelRequest;
}

// queue.rs
pub enum AiQueueEvent { Submitted{key, request_id}, Dropped{key, reason}, Started{request_id}, Completed{request_id}, Failed{request_id, code} }
pub enum QueueDropReason { DuplicateInFlight, PerTickBudgetExhausted, WorldDayBudgetExhausted, QueueFull, NotEnabled }

pub struct AiQueueSettings {
    pub enabled: bool,
    pub max_in_flight: u32,        // 默认 2
    pub max_requests_per_tick: u32,// 默认 8
    pub max_requests_per_world_day: u32, // 默认 240
    pub max_queue_depth: u32,      // 默认 64
    pub request_timeout_ms: u64,   // 默认 20_000
    pub expiry_ticks: u32,         // 默认 60（OPEN-20）
}
impl Default for AiQueueSettings;

pub struct AiQueue { /* 键去重、优先级、预算记账 */ }
impl AiQueue {
    pub fn new(settings: AiQueueSettings);   // 从 Tick::ZERO 起记账
    pub fn settings(&self) -> &AiQueueSettings;
    pub fn set_enabled(&mut self, enabled: bool) -> Result<(), AiQueueError>;
    /// 为这一 tick 挑选要发出的请求；同 (world_id, subject_id, kind) 已在飞则丢弃。
    pub fn plan_tick(&mut self, ctx: &ContextView, kind: &str, world_day: u32) -> Vec<PlannedRequest>;
    pub fn on_started(&mut self, request_id: &str);
    pub fn on_finished(&mut self, request_id: &str);
    pub fn counters(&self) -> AiCounters;    // queued/in_flight/accepted/rejected/expired/dropped/last_latency_ms
}

// proposal.rs
pub fn proposal_from_response(ctx: &ContextView, resp: &ModelResponse, intent: BeingIntent, now: Tick) -> Result<ProposalEnvelope, AiProposalError>;
/// 校验：JSON 解出 {"intent":<封闭枚举>}，intent ∈ ctx.legal_intents，request_id 与 ctx 一致；
/// base_tick = ctx.tick，expires_at_tick = ctx.tick + expiry_ticks，context_hash = ctx.subject.fingerprint()。

// fallback.rs
/// 模型不可用时的确定性替代：RngKey(world_seed, SYSTEM_WORLD_AI, subject, tick, Purpose::BeingCognition, 0)
/// 在 legal_intents 里均匀抽一个，标记 source = LocalFallback。绝不在同一 tick 返回与 AI 相同的结果。
pub fn fallback_proposal(ctx: &ContextView, world_seed: u64, now: Tick) -> ProposalEnvelope;

// status.rs
pub struct AiStatusSnapshot { enabled, mode: AiMode, queued, in_flight, accepted, rejected, expired, dropped, last_error, model_id, last_latency_ms }
pub enum AiMode { Disabled, NoModel, Ready, Degraded, Failing }
```

`kind` 只允许 `world_domain::PROPOSAL_KIND_BEING_ACTION`；`legal_intents` 由调用方给（v1 恒为 `BeingIntent::ALL`，但契约留口子以便后续按状态裁剪）。

#### 4.5.1 两个指纹，两件事（2026-11-16 收口裁决）

**这是本批次最危险的一处接缝，已经踩到过。** `ContextView` 必须带一个由**调用方**传入的
`subject_state_hash: [u8; 32]`，`proposal_from_response` / `fallback_proposal` 里的 `context_hash` 只能来自它。

| 指纹 | 算法 | 谁算 | 干什么 |
|---|---|---|---|
| `ContextBeingView::fingerprint()` | `blake3(postcard(ContextBeingView))` | `world-ai` 自己 | 诊断/测试用。**绝不能进信封** |
| `subject_state_hash`（信封的 `context_hash`） | `blake3(postcard(SubjectRecord{being, location, hunger, energy, alive}))` | `world-sim::proposal::subject_fingerprint` | 落地时比对"提案看到的物理状态"是否已经变了 |

为什么必须分开：`world-ai` 看见的是**模型摘要**（含名字、时刻、邻居数），`world-sim` 的权威是**物理记录**。
两者字节永远不相等。最初版本让 `world-ai` 从自己的摘要算 `context_hash`，结果是**每一条提案落地时都会因
`context_hash` 不符被判 `STALE_PROPOSAL`**——AI 永远不会影响世界，而且测试会全绿（因为单元测试两边各测各的）。
收口做法：`world-sim` 是因果指纹唯一的家，`world-ai` 只**接收**它，`app-api`（唯一同时看得见两边的组合根）负责接线。

**通道 id 约定**：注册系统用 `1..=999`，不进注册表、只作"作者身份"的通道用 `>= 1000`。目前两个：
`SYSTEM_PROPOSAL_INTAKE = 1000`（`world-sim`）、`SYSTEM_WORLD_AI = 1001`（`world-ai`）。此前的 `7` 与
`agriculture_system` 撞号，两个作者共用一个 RNG 派生命名空间。

### 4.6 `crates/app-api`（app-ai 子代理写）

`ai.rs` + `ai/runtime.rs`。**异步只在这里**：专用线程 + `tokio::runtime::Builder::new_current_thread`，通过 mpsc 收请求、回结果；`Workspace` 每 tick 用 `try_recv` 非阻塞取回已完成响应。

```rust
pub struct AiSettings { pub enabled: bool, pub server_path: Option<PathBuf>, pub model_path: Option<PathBuf> }
pub struct AiStatusDto {   // 线格式；**形状以 §4.7.1 为准**（四个 u64 计数用十进制字符串，`last_latency_ms` 用 JSON 数字）
    pub enabled: bool,
    pub mode: String,                        // "disabled"|"no_model"|"ready"|"degraded"|"failing"
    pub queued: u32,
    pub in_flight: u32,
    pub proposals_accepted: String,
    pub proposals_rejected: String,
    pub proposals_expired: String,
    pub requests_dropped: String,
    pub last_error: Option<String>,
    pub model_id: Option<String>,
    pub last_latency_ms: Option<u64>,   // 见 §4.7.1：这是 u64，且**以 JSON 数字**过线，不是字符串
}
impl Workspace {
    pub fn ai_status(&self) -> AiStatusDto;
    pub fn set_ai_enabled(&mut self, enabled: bool) -> Result<AiStatusDto, ApiError>;
    /// 每 tick 由宿主调用：发出该 tick 的请求、收回已完成响应、把接受/拒绝的提案交给 session。
    pub fn pump_ai(&mut self, tick: Tick, world_day: u32) -> AiPumpReport;
}
pub struct AiPumpReport { pub planned: u32, pub completed: u32, pub submitted: u32, pub accepted: u32, pub rejected: u32, pub expired: u32 }
```

规则：
- `advance` 的 tick 循环里每 tick 调一次 `pump_ai`；`pump_ai` 必须**不阻塞**（`try_recv` + 只在 `plan_tick` 允许时发请求）。
- 模型不可用 → `world_ai::fallback_proposal`，`mode = "degraded"`；`last_error` 保留原始 code。
- 队列满/预算耗尽 → 直接不请求，计数 `requests_dropped`，**不得**让 tick 变慢。
- 保存/加载/回放路径完全不触碰 `ModelPort`；回放时已接受事实从输入段注入（`submit_proposal` 的 `source=model` 记录已在存档里）。

Tauri 命令（`apps/studio/src-tauri/src/lib.rs`，宿主保持薄）：
```rust
#[tauri::command(rename_all = "snake_case")] fn ai_status(ws) -> Result<AiStatusDto, ApiError>
#[tauri::command(rename_all = "snake_case")] fn set_ai_enabled(ws, enabled: bool) -> Result<AiStatusDto, ApiError>
```
两条都要打 `studio:` 日志，并 `stamp_correlation_id`。

### 4.7 投影与 UI（ai-panel 子代理写）

契约 §5.3 的信封不变；`AiStatusDto` 走 `just generate` 进 `packages/contracts`，UI **禁止**手写副本。页面新增一个 AI 面板：模式徽章、队列/在飞、三个计数器、最近错误、启用开关、模型不可用时的显式降级横幅（不是第六态——它是 ready 之上的横幅）。

**已施工后的三条裁决（2026-11-16，主理人；`m5-ai-panel` 交付时上报的三处歧义）**

- **A. `AiStatusDto` 的手写副本是临时豁免，不是先例。** `m5-ai-panel` 在 `apps/studio/src/ai/status.ts` 里给了唯一一份手写声明并标了 PROVENANCE，因为当时 `contracts-gen` 还没有 `ai_status` 的导出（那是我的活，不是它的）。**收口条件**：我把 `AiStatusDto` 加进 `tools/dev/contracts-gen` 的 `exported_types` 并跑 `just generate`，然后 UI 改成 `import { type AiStatusDto } from '@worldcreation/contracts'`。在此之前，`ai/status.test.ts` 里那条「十一字段逐字段锁定」的测试是唯一的防漂移手段，不许删。
- **B.「本 tick 提交请求数」没有 wire 字段，就不要显示数字。** 冻结 DTO 里只有 `AiPumpReport.submitted`（进程内），没有命令暴露它。面板显示「—（契约未提供）」并附一句解释，**禁止**用 `in_flight` 或 `queue_depth` 冒充。若将来要显示真实值，那是**契约变更**（新增字段），按流程回第 0 步，不许在 UI 里自己算。
- **C. 被拒提案列表从 `event_feed` 派生，依赖 Rust 侧真的发出那三种 kind。** 事件 kind 即拒绝码（`proposal.stale`/`proposal.unknown_kind`/`proposal.malformed`），**排除** `proposal.expired` 与 `proposal.accepted`（各有独立计数）。限制：只扫最新一页（100 条），所以面板文案必须写「最近一页内最新的 5 条」，不能说「最近 5 条」。**跨单元依赖**：`m0-sim` 落地时必须真的发出这三种 kind，否则这个列表永远为空——它为空时 UI 应显示空态而不是错误。

### 4.7.1 `AiStatusDto`（2026-11-16 冻结，`m5-ai-panel` 已按此实现并锁字段）

AI 面板（`apps/studio/src/ai/**`）已交付并有一个逐字段锁定测试（11 个字段）。`m2-world-ai` 与 `m3-app-api` 必须产出**恰好**这个形状；`contracts-gen` 收口时由主理人把它加进 `exported_types`，前端改为 import 生成类型并删掉手写副本。

```rust
pub struct AiStatusDto {
    pub enabled: bool,
    pub mode: AiModeDto,                 // "disabled" | "no_model" | "ready" | "degraded" | "failing"
    pub queued: u32,
    pub in_flight: u32,
    pub proposals_accepted: String,      // u64 十进制字符串
    pub proposals_rejected: String,      // u64 十进制字符串
    pub proposals_expired: String,       // u64 十进制字符串
    pub requests_dropped: String,        // u64 十进制字符串
    pub last_error: Option<String>,
    pub model_id: Option<String>,
    pub last_latency_ms: Option<u64>,
}
```

- 字段名与大小写是 wire 形状（snake_case），**不得**重命名。
- 四个计数字段是 u64，过线**必须是十进制字符串**；`queued`/`in_flight` 是 u32，保持数字。
  **这条不是"所有 u64 都变字符串"**：`last_latency_ms` 类型也是 u64，但它**以 JSON 数字**过线。
  规则的真实形状是「计数器可能涨到超过 2^53，延迟不会」，所以只有计数器需要字符串。
  早期版本写成"u64 一律十进制字符串"，与同一节的 `last_latency_ms: Option<u64>` 自相矛盾，已在此纠正。
- `last_latency_ms` 是 u64，允许 `null`（还没成功过一次）。它由模型侧测得，**不得**在 tick 路径上读墙钟来产生（见 docs/10 §4 的「实测耗时不得出现在 tick 路径」）。
- `mode` 的五个取值是封闭集合：`disabled`（用户关闭）/`no_model`（没有可用模型或 sidecar 未就绪）/`ready`（能调且最近成功）/`degraded`（能调但最近有失败或降级）/`failing`（连续失败，UI 显示降级横幅）。前端已按这五个值做标签，新增取值必须同步改前端并回第 0 步。
- 未知额外字段前端容忍（不报错），所以后端可加字段，但**删改已有字段是破坏性变更**。

### 4.8 `crates/model-client/src/anthropic.rs`（anthropic 子代理写）：Anthropic Messages 第二提供方

本机已对真实端点做过只读实测（证据在 `.tmp/ai-probe/REPORT.md`，不入库）。该通道与本地 llama 的差异是**契约差异，不是实现细节**，因此单列一节冻结。

- 传输：`POST {base}/v1/messages`，头 `x-api-key: <key>`、`anthropic-version: 2023-06-01`、`content-type: application/json`。也接受 `authorization: Bearer`，但我们只用 `x-api-key`。
- 请求体必须含：`model`、`max_tokens`、`messages: [{role:"user"|"assistant", content:[{type:"text",text}]}]`、`system`（若 prompt 有系统段）、**`thinking: {"type":"disabled"}`**。
- **`thinking:disabled` 是该提供方的私有开关，只能写在 `anthropic.rs` 内部**，绝不允许进入 `ModelRequest` 或 `llama.rs`（本地 llama 是 OpenAI 兼容，多一个未知字段会被拒绝或静默忽略，两种都不可接受）。
- 实测缺陷 → 必须显式处理：该上游默认开启隐藏思维链，`max_tokens` 会被思维链吃光，返回 **HTTP 200 + `content[].text` 为空 + `usage.output_tokens == 0`**。开启 `thinking:disabled` 后同一提示词 12/12 返回合规 JSON、p50 754 ms。
- 因此新增错误变体：`ModelError::EmptyCompletion { model_id, finish_reason: Option<String> }`（`is_retryable() == false`）。判定条件：响应 200 且（`text` 去空白后为空 **或** `output_tokens == 0`）。**这一条是本批次最容易出静默 bug 的地方**：不判它，AI 闭环会持续产出空提案而所有门禁仍是绿的。
- 结构化输出不可依赖：该通道的 `tools`/`tool_choice` 与 OpenAI 路径的 `response_format` 实测都返回空内容。因此 `anthropic.rs` **不发送**工具定义，只发提示词；解析仍在 `world-ai::proposal` 做严格校验 + fallback。`json_schema` 字段在该提供方下忽略（不得因此报错）。
- 字段缺失容错：实测 `stop_reason` **整个字段缺失**（不是 null），`error` 体无顶层 `type`、`code` 为空串、`type:"new_api_error"`。解析器必须把缺失 `stop_reason` 映射为 `FinishReason::Unknown`，不得 panic；非 2xx 一律 `Http{status, detail}`，detail 取 `error.message`（缺失则取原文前 240 字符）。
  - **已落地（2026-11-16，主理人）**：`FinishReason::Unknown` 原本在冻结的 `types.rs` 里不存在，`m7-anthropic` 只能映射成 `Error`，而那会让**每一条真实云端回复都看起来像后端故障**（该网关每条回复都缺 `stop_reason`）。我已在 `crates/model-client/src/types.rs` 补上 `Unknown` 变体，并让 `anthropic.rs`（缺失/未识别 → `Unknown`）与 `llama.rs`（未识别 → `Unknown`）一致；`Error` 从此只表示「后端报告了失败」。
  - **对上层（`world-ai`，JOB-0005 的下一单元）的硬约束**：**不得用 `FinishReason` 判断一次补全是否可用**。可用性 = 解析成功 + 文本非空 + payload 通过 schema/枚举校验；`Unknown` 不是失败，`Stop` 也不保证内容合法。
- `usage` 可能多一层 `billing_usage{source, semantic, openai_usage}`：忽略未知字段，只读 `input_tokens`/`output_tokens`。
- 未知 model → 实测 **403**（不是 404），消息形如 `This token has no access to model <id>`：映射为 `Http{status:403,...}`，**不要**猜成 `ConfigError`。
- 密钥来源：环境变量 `WORLDCREATION_MODEL_API_KEY`。**不得**出现在任何测试 fixture、日志、README、错误消息里；错误消息里若包含 URL，必须剥掉 query 与 userinfo。
- `config_id = "anthropic-messages@{base_url}"`；`model_id` 取请求里的 model。

验收：纯函数 `build_body`/`parse_messages_response`/`parse_error_body` 必须可离线测（至少 14 个测试，含"空文本 → EmptyCompletion"、"output_tokens=0 → EmptyCompletion"、"缺 stop_reason 不 panic"、"403 映射"、"billing_usage 被忽略"）；真实端点测试**必须环境门控**（`WORLDCREATION_MODEL_API_KEY` 与 `WORLDCREATION_ANTHROPIC_BASE_URL` 都齐才跑，否则打印 `SKIPPED` 并退 3，不许退 0）。

**门控与 `cargo test --all-targets` 的冲突及其冻结解法**（JOB-0005 实测发现，长期适用）：上面那条「缺变量退 3」与「全量门禁必须 exit 0」不能同时成立，因为 `cargo test --all-targets` 会把测试里的 `process::exit(3)` 原样透出。冻结解法：

- 真实端点测试写成 `#[ignore]` 并**注明忽略原因**（`requires WORLDCREATION_MODEL_API_KEY and WORLDCREATION_ANTHROPIC_BASE_URL`），于是 `--all-targets` 不含它、门禁保持绿。
- 显式运行时用 `cargo test -p model-client --test anthropic_real -- --ignored --nocapture`；缺变量时打印 `SKIPPED: …` 并使整体 **exit 3**（已实测 cargo 会原样透出该退出码）。
- **禁止**为了让门禁变绿而把断言删掉或改成 `return`；「忽略但可显式运行」是本项目接受的形式，「静默跳过」不是。

### 4.9 `tools/dev/model-probe`（model-probe 子代理写）

无头基准工具，回答「这台机器上、这两档硬件、这条通道，单 proposal 的 P50/P95 是多少」。

- CLI：`model-probe run --base-url <url> --model <id> [--provider llama|anthropic] [--requests N=30] [--concurrency 1] [--out <dir>] [--json]`，退出码 0 成功 / 1 有请求失败 / 2 用法或环境错误。
- 只依赖 `model-client`（走 `ModelPort`，不自己写 HTTP）与 `serde_json`；**禁** `tokio`（用 `current_thread` runtime 由 `app-api` 之外的路径自建也是禁止的 → 改用 `futures` 阻塞等待？不：允许 `tokio` 但仅 feature `rt` + `macros`，因为 `ModelPort` 是 async trait，同步 CLI 必须自带最小 runtime；这一点在规则里显式放行并写理由）。
- 输出必须含：每个请求的 `latency_ms`、`usage`、`finish_reason`；汇总 `p50`/`p95`/`min`/`max`、`empty_completion_count`、`http_error_count`、`provider`、`base_url`（剥掉 userinfo）、`model`、`generated_at_tick`（无 tick 则用 `null`，**不许读 `Instant::now` 进结果字段**，墙钟只用于统计耗时）。
- 必须能把 `docs/10` 的 P5 判为「分档」：输出里带 `p5_cpu_ok`/`p5_cloud_ok` 两个布尔与所用阈值（2000 ms），并打印一行诚实的判定句。

**§4.9.1 收口裁定（2026-11-16，主理人）——P5 布尔的口径**

审计 P1-8 抓到「2 个样本也能把 `p5_cpu_ok` 置 true」，这是假绿，必须收紧。裁定如下，且以**更严**的一侧为准：

- `p5_cpu_ok` / `p5_cloud_ok` 的语义是「**本档满足 P5**」，即 `P95 ≤ 阈值` **且** 零空补全 **且** 成功样本数 ≥ `docs/10` 要求的证据下限（100）。**不是**「这次测到的延迟在预算内」。
- 三个布尔必须同时存在、各自回答不同问题，缺一不可：
  - `p5_cpu_ok` / `p5_cloud_ok`：本档是否满足 P5（含证据下限）；
  - `p5_cpu_measured` / `p5_cloud_measured`：本档到底测没测（「没测」与「测了不达标」不能压成同一个 `false`）；
  - `p5_sample_sufficient`：样本量够不够。
- `p5_verdict` 的首句在样本不足时**必须先说这件事**，并且不得出现「满足 P5」这类结论句。允许的写法：「本地档 P95 54 ms ≤ 2000 ms，但只有 3 个成功样本 < 100，还不足以宣称满足 P5，本次不作 P5 结论」。
- 理由：`docs/10` 的 P5 是**验收指标**，不是单次观测的描述。把样本量从布尔里摘出去，就等于允许「跑两次就宣布达标」，而这正是 JOB-0002 收口时被推翻过的那类声明。
- `--timeout-ms`（默认 20000）是**契约外扩展，予以承认**：没有单请求上限时，一个挂住的通道会把探针本身挂住，那是工具缺陷而不是严格。它不改变退出码语义。
- `--help` 走 stdout + exit 0（与 `tools/dev/worldctl` 走 stderr 不同）**予以承认**：本工具的 stdout 是结果流，`--help` 属于成功输出。
- 密钥从环境变量读，绝不写入 `--out` 产物。

## 5. 文件归属（越界即失败）

| 单元 | 可写路径 |
|---|---|
| model-port | `crates/model-client/src/{types,port,llama,error,mock}.rs`、`crates/model-client/tests/**`、`crates/model-client/README.md` |
| sidecar | `crates/model-client/src/sidecar.rs`、`crates/model-client/src/sidecar/**`、`crates/model-client/tests/sidecar*.rs`、`sidecars/llama/**` |
| world-ai | `crates/world-ai/**`（`Cargo.toml` 除外，主理人已写好） |
| app-ai | `crates/app-api/src/ai.rs`、`crates/app-api/src/ai/**`、`crates/app-api/tests/ai*.rs` |
| ai-panel | `apps/studio/src/**`（不含 `src-tauri/**`） |
| model-probe | `tools/dev/model-probe/**` |
| 主理人 | `world-domain/src/proposal.rs`、`world-sim/src/{state,proposal,session,systems/*}.rs`、`crates/model-client/{Cargo.toml,src/lib.rs}`、`crates/world-ai/{Cargo.toml,src/lib.rs}`、根 `Cargo.toml`、`docs/**`、`jobs/**`、`justfile`、`docs/dependency-rules.json`、`apps/studio/src-tauri/**` |

## 6. 验收命令

- `cargo test -p model-client -p world-ai -p app-api -p world-sim -p world-domain`
- `cargo clippy --all-targets --all-features -- -D warnings`、`cargo fmt --all -- --check`
- `just generate && just check-generated`
- `just check-boundaries`（新模块 `model-probe` 若加入需先改规则）
- `pwsh -File tests/model/run-model-e2e.ps1`（**环境门控**：需要真实 `llama-server.exe` + 一个 GGUF；缺失时退 3 并打印 `SKIPPED`，不得退 0）
- 四条批次门禁：`just verify`、`just test-replay`、`just test-fault-injection`、`just test-e2e-rebuild`

## 7. 必须存在的负向证据（变异）

1. 删掉 `expires_at_tick` 比较 → 过期提案仍被接受，必须有一条测试变红。
2. 删掉 `context_hash` 比较 → 主体被改动后提案仍被接受，必须变红。
3. `fallback_proposal` 返回固定 `BeingIntent::Forage` → 「同一 seed 下 fallback 结果分布」测试变红。
4. `plan_tick` 忽略 `max_requests_per_tick` → 预算测试变红。
5. `pump_ai` 改成 `recv()` 阻塞 → 「模型卡住时 tick 仍推进」测试变红（用 `MockModelPort` 永不返回那条）。
6. 回放路径调用 `ModelPort` → `mock.calls()` 在 replay 后仍为空，测试变红。

变异必须在 `.tmp` 副本 + 私有 `CARGO_TARGET_DIR` 里做，改回后刷 mtime 或 `cargo clean -p`。

## 8. 环境门控的诚实边界

- 真实 `llama-server.exe` 在本机存在（LM Studio 打包的 `0.4.1-dev` / `b49650a`），`llama-3.2-1b-instruct-q8_0.gguf` 存在。已实测：`/health` 1 秒内 200；`POST /v1/chat/completions` 带 `response_format.json_schema(strict)` 返回合规 JSON；45 prompt + 16 completion token 在 **CPU（`-ngl 0`）下 2138 ms**。
- 因此 `docs/10` 的 P5「单 proposal P95 ≤ 2 s」**在 CPU 档上不成立**（2.138 s）。契约要求：`model-probe` 必须实测并报告 CPU 与 GPU（`-ngl` 拉满）两档的 P50/P95，JOB-0005 的 verification 据此**重定 P5 的硬件档**（OPEN-05 由基准决定），不允许把 CPU 的 2.1 s 写成"满足 ≤2 s"。
- 不承诺掉电持久性、不承诺跨平台确定性（本机无 WSL/docker）。

## 9. 回滚点

`fb5b622`（JOB-0004 收口）。本批新增 crate 与 `Being.intent` 都是追加式的；回滚只需回退提交，`STATE_SCHEMA_VERSION=2` 的存档不会被旧代码误读（v1 代码会拒绝）。