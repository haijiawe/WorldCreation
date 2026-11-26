//! 一个世界的 agent 边界：会话、在显式策略下的工具派发、审批、预算与审计轨迹。
//!
//! # 本 crate 的用途
//!
//! `agent-runtime` 是外部 agent 作用于这个世界**唯一**的通道（契约 `JOB-0011` §1）。它的
//! 首要职责不是聪明，而是可审计、可拒绝、且不可能被赋予过大的权限。第一个切片立起了这条
//! 边界 —— 会话、工具注册表、ACL、审批、预算与轨迹 —— 并且在「拒绝」上刻意先于「能力」
//! 完备。第二个切片加入了*决策*接缝（[`Planner`]、[`accept_plan`]、[`SkillRegistry`]、
//! [`MemoryStore`]）而没有拓宽边界：计划只是一份建议，每一个被提议的步骤仍要过与手写调用
//! 完全相同的那几道闸门。MCP、流式、UI、反思与持久化属于更后面的切片。
//!
//! # 六条不可协商的规则（契约 §4）
//!
//! 1. **默认拒绝。** 不在 [`Acl`] 中的工具以 [`DenyCode::AclDenied`] 拒绝；spec 中写着
//!    `writes_world` 的工具以 [`DenyCode::NotApproved`] 拒绝，除非有一份经本运行时授予且仍在
//!    生效的审批。不存在「默认放行」开关：[`Acl::default`] 什么都不允许。
//! 2. **审批会过期。** 审批在左闭右开区间 `[granted_at_tick, expires_at_tick)` 上生效。当
//!    `tick >= expires_at_tick` 时它已过期：调用以 `NotApproved` 被拒绝，轨迹另外记录
//!    [`TraceKind::ApprovalExpired`]。一次性审批被它授权的那次调用用掉，重放的授予不会重新
//!    武装它。
//! 3. **先查预算，且被拒绝的调用免费。** [`Budget::would_exceed`] 是纯函数，因此被拒绝的
//!    调用无法推进 `used_calls`/`used_writes`；计数器只在提交步骤、即每道闸门都通过之后才
//!    移动。
//! 4. **输入不可信。** 参数在解析前先做尺寸限制，随后当某个字符串超过 8 KiB 或嵌套深度超过
//!    16 时拒绝（[`DenyCode::UntrustedInput`]），最后按工具的 JSON Schema 校验。
//! 5. **自我改进不能改变权限。** 这里按设计不实现它 —— 但 [`Acl`] 与 [`Budget`] 的构造保证
//!    将来也做不到：`Acl` 根本没有 `&mut` 修改器，预算的修改是 crate 内部的，运行时只发放
//!    共享引用。工具看到的只有一个 [`ToolContext`]，别的一概没有，因此它手里没有任何指向
//!    自身权限的句柄。
//! 6. **每次拒绝都被记录，摘要随之变化。** 每次拒绝都通过同一个私有辅助函数追加一条
//!    [`TraceKind::ToolDenied`] 事件，因此「没有审计记录」不是一个可达状态；[`trace_hash`]
//!    是对 [`encode_trace`] 中规范编码的 BLAKE3，测试断言摘要会在每次拒绝时改变。
//!
//! # 权威性是文本，不是 `serde_json`
//!
//! [`serde_json`] 在这里只承担一个角色：解码工具参数，好让它们被校验并交给工具。它永远不是
//! 任何权威内容的存储格式 —— 会话记录把输入保持为原始 JSON *文本*，而世界状态属于
//! `world-sim`，本 crate 既不依赖、也永不写入它（契约 §2、§6）。
//!
//! # 哈希从哪来
//!
//! 契约要求 `trace_hash` 是「规范编码上的 blake3」，却把本 crate 的依赖冻结为
//! `world-domain`、`model-client`、`serde`、`serde_json` 与 `thiserror` —— 没有 `blake3`。
//! 为了不打破冻结，无密钥 BLAKE3 函数实现在本 crate 内（`src/hash.rs`，不用 `unsafe`），并
//! 用官方测试向量做已知答案测试钉住。因此摘要与 `blake3::hash` 逐字节相同，这正是后续切片能
//! 用 `blake3` crate 校验这些轨迹的原因。
//!
//! # 本切片未交付的内容
//!
//! 流式对话、MCP、UI、反馈统计、反思/自我改进、持久化以及任何具体工具。规划只以接缝的形式
//! 存在：[`Planner`] 是一个 trait，配一个拒绝做规划的占位实现（[`PlaceholderPlanner`]），
//! 由模型驱动的规划器住在 `app-api`，也就是持有 model port 的那个 crate。技能只是内存中的
//! 数据 —— 加载与解析属于 `app-api` —— 而 [`MemoryStore`] 是有界、驻留内存且不持久化的。
//! 本 crate 也从不调用 `model_client`：这条依赖之所以存在，只是为了让后续切片能在同一个边界
//! 背后加入模型类型，而不必改动本 crate 的 manifest。

#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub mod acl;
pub mod approval;
pub mod approval_queue;
pub mod budget;
pub mod capability;
pub mod chat;
pub mod chronicle;
pub mod content;
pub mod copilot;
pub mod decision;
pub mod error;
pub mod group_chat;
mod hash;
pub mod importer;
pub mod mcp;
pub mod memory;
pub mod message;
pub mod network;
pub mod plan;
pub mod plugin;
pub mod runtime;
pub mod satisfaction;
pub mod scene;
pub mod schema;
pub mod session;
pub mod skill;
pub mod tool;
pub mod trace;
pub mod untrusted;

pub use acl::Acl;
pub use approval::{Approval, ApprovalScope};
pub use approval_queue::{
    ApprovalQueue, ApprovalQueueError, ApprovalRequest, ApprovalRequestState, AuditEntry,
    AuditKind, DenialReason, MAX_AUDIT, MAX_NOTE_BYTES, MAX_PENDING,
};
// `crate::decision::Decision` already owns the bare name at the crate root (it is the tool-dispatch
// verdict), so the queue's decision is exported under a distinct alias here. It stays reachable as
// `approval_queue::Decision`.
pub use approval_queue::Decision as ApprovalDecision;
pub use budget::Budget;
pub use capability::{
    CAPABILITY_AUDIT_TAG, Capability, CapabilityAuditEvent, CapabilityAuditLog,
    CapabilityAuditVerdict, CapabilityDenyCode, CapabilityError, CapabilityGrant,
    CapabilityOutcome, CapabilityRegistry, CapabilityRequest, CapabilitySet, CapabilityVerdict,
    FsScope, MAX_CAPABILITIES_PER_TOOL, MAX_CAPABILITY_AUDIT_EVENTS, MAX_CAPABILITY_HOSTS,
    capability_audit_hash, encode_capability_audit,
};
pub use chat::{
    Backoff, ChatError, ChatErrorCode, ChatMessage, Conversation, ConversationState,
    DeliveryOutcome, MAX_BACKOFF_FACTOR, MAX_DELTA_BYTES, MAX_DELTAS, MAX_PARTS_PER_MESSAGE,
    MAX_RECONNECT_ATTEMPTS, MessageLog, Part, ReconnectPolicy, ResumeRange,
};
pub use chronicle::{
    ChronicleEntry, ChronicleError, ChronicleErrorCode, ChronicleSummary, ChronicleWindow,
    DailyChronicle, Fact, FactKind, MAX_CHRONICLE_ENTRIES, MAX_FACT_TEXT_BYTES,
    MAX_FACTS_PER_ENTRY,
};
pub use content::{
    ACTIVE_MARKUP, CONFIDENCE_FULL_BASIS_POINTS, CONTENT_GENERATION_SCHEMA,
    CONTENT_GENERATION_SPEC, CONTINUITY_CHECK_SCHEMA, CONTINUITY_CHECK_SPEC, Confidence, Conflict,
    ConflictKind, ContentError, ContentErrorCode, ContentRuntime, ContentSkill, ContinuityReport,
    FRONTEND_TOOLS_SCHEMA, FRONTEND_TOOLS_SPEC, MAX_CONFLICTS, MAX_CONTENT_OUTPUT_BYTES,
    MAX_CONTENT_TEXT_BYTES, MAX_CONTINUITY_TEXT_BYTES, MAX_SOURCE_ORIGIN_BYTES, MAX_SOURCES,
    MAX_SPEAKER_CHARS, RESEARCH_ASSISTANT_SCHEMA, RESEARCH_ASSISTANT_SPEC, RESEARCH_HOST, Source,
    Sourced, ValidatedOutput, check_continuity, require_sources, unsourced_indexes,
    validate_output,
};
pub use copilot::{
    CopilotError, CopilotErrorCode, CopilotGate, CopilotPermit, CopilotProposal,
    MAX_PROPOSAL_ID_BYTES, MAX_PROPOSAL_SESSION_BYTES, MAX_PROPOSAL_SOURCES,
    MAX_PROPOSAL_SUMMARY_BYTES, MAX_PROPOSAL_TOOL_BYTES, ProposalId, ProposalKind,
};
pub use decision::{Decision, DenyCode};
pub use error::{AgentError, ToolError};
pub use group_chat::{
    GroupChat, GroupError, GroupErrorCode, GroupId, GroupMember, GroupMessage, GroupState,
    MAX_GROUP_ID_BYTES, MAX_GROUP_MEMBERS, MAX_GROUP_MESSAGES, MAX_GROUP_NAME_BYTES,
    MAX_GROUP_ROUNDS, MAX_GROUP_TEXT_BYTES, MIN_GROUP_ACTIVE_MEMBERS, MemberState,
};
pub use importer::{
    Chunk, ChunkId, DEFAULT_CHUNK_BYTES, DetectedEncoding, ImportError, ImportErrorCode,
    ImportFinding, ImportPolicy, ImportReport, ImportScan, ImportedText, MAX_CHUNK_BYTES,
    MAX_CHUNKS, MAX_IMPORT_BYTES, MAX_IMPORT_DETAIL_BYTES, MAX_LINE_CHARS, MIN_CHUNK_BYTES,
    TextEncoding, chunk, count_control_characters, decode, detect, import, looks_like_gb18030,
    scan,
};
pub use mcp::{
    MAX_MCP_SERVER_ID_BYTES, MAX_MCP_SERVERS, MAX_MCP_TOOL_NAME_BYTES, McpCallError, McpCallPermit,
    McpRegistration, McpServerRegistry,
};
pub use memory::{MEMORY_CAP, MEMORY_TEXT_MAX_BYTES, MemoryKind, MemoryRecord, MemoryStore};
pub use message::{AgentMessage, AgentRole, MAX_MESSAGE_BYTES, ToolCall};
pub use network::{
    HostPattern, MAX_ALLOWLIST_RULES, MAX_HOST_BYTES, MAX_LABEL_BYTES, MAX_REQUEST_BYTES,
    MAX_RULE_BYTES, NetworkDenyCode, NetworkPolicy, NetworkRule, NetworkRuleError, NetworkScheme,
    NetworkTarget, NetworkVerdict, PortRule,
};
pub use plan::{
    MAX_PLAN_INPUT_BYTES, MAX_PLAN_STEPS, PlaceholderPlanner, Plan, PlanError, PlanRequest,
    PlanStep, Planner, accept_plan,
};
pub use plugin::{
    MANIFEST_SCHEMA_VERSION, MAX_MANIFEST_BYTES, MAX_MANIFEST_PERMISSIONS, MAX_PERMISSION_HOSTS,
    MAX_PLUGIN_ID_BYTES, MAX_PLUGIN_NAME_BYTES, MAX_PLUGIN_VERSION_BYTES, ManifestError,
    ManifestErrorCode, PluginManifest, PluginRegistry,
};
pub use runtime::{AgentRuntime, ToolOutcome, ToolRequest};
pub use satisfaction::{
    MAX_SATISFACTION_COMMENT_BYTES, MAX_SATISFACTION_ENTRIES, MAX_SATISFACTION_SESSION_BYTES,
    RATING_BUCKETS, RATING_MAX, RATING_MIN, Rating, SatisfactionEntry, SatisfactionError,
    SatisfactionErrorCode, SatisfactionLog, SatisfactionStats, SatisfactionWindow,
};
pub use scene::{
    FlagId, MAX_SCENE_CHOICES, MAX_SCENE_ID_BYTES, MAX_SCENE_PARTICIPANTS, MAX_SCENE_PRECONDITIONS,
    MAX_SCENE_STEPS, MAX_SCENE_TEXT_BYTES, MAX_SCENE_TITLE_BYTES, MAX_SCENE_WAIT_TICKS, MAX_SCENES,
    Scene, SceneAdvance, SceneChoice, SceneCondition, SceneEffect, SceneError, SceneErrorCode,
    SceneEvent, SceneFinishReason, SceneGate, SceneId, SceneInterrupt, SceneOutcome, SceneRuntime,
    SceneScript, SceneState, SceneStatus, SceneStep, SceneTool, accept_scene, accept_script,
    advance,
};
pub use schema::{JsonType, Schema, SchemaError, SchemaViolation};
pub use session::{AgentSession, AgentSessionId, MAX_SESSION_ID_LEN};
pub use skill::{
    MAX_SKILL_DESCRIPTION_BYTES, SkillError, SkillRegistry, SkillSpec, plan_from_skill,
};
pub use tool::{
    AgentTool, MAX_TOOL_DESCRIPTION_BYTES, MAX_TOOL_NAME_LEN, ToolContext, ToolOutput,
    ToolRegistry, ToolSpec,
};
pub use trace::{
    MAX_TRACE_DETAIL_BYTES, TRACE_ENCODING_TAG, TraceEvent, TraceKind, TraceLog, encode_trace,
    trace_hash,
};
pub use untrusted::{
    MAX_INPUT_TEXT_BYTES, MAX_NESTING_DEPTH, MAX_STRING_BYTES, UntrustedInput, UntrustedKind,
    check_text, check_value,
};
