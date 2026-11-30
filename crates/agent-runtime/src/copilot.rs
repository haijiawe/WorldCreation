//! Copilot 提案：助手建议了什么、它从哪里读到的，以及拒绝越权建议的能力门禁；
//! 对应 CAP-078（`Copilot`，agent 侧）。
//!
//! # 本模块是什么
//!
//! [`CopilotProposal`] 是建议而非行动：一个已校验的 id、一个 [`ProposalKind`]、助手所提议内容的摘要、
//! 它为此读取的 [`Source`] 列表，以及——对于那些会执行动作的 kind——它需要的工具。
//! [`CopilotGate::admit`] 是把提案变成 [`CopilotPermit`] 的唯一途径；除非工具已声明*且*该工具所需的每项
//! 能力都在授权范围内，否则它会拒绝，并把每个裁决结果记录进 [`CapabilityAuditLog`]。
//!
//! 旧实现（`features/copilot`）是一个面板加一组工具 runner：面板渲染建议，runner 执行建议。面板与执行
//! 都留在调用方。搬到这里的是面板和 runner 都不应拥有的那条规则，因为正是这条规则决定助手能否行动。
//!
//! # 唯一规则：本模块决策，调用方行动
//!
//! `agent-runtime` 是 `io_free` 的（见 `docs/dependency-rules.json`），因此这里不调用模型、不读文件、
//! 不打开套接字。这是边界，不是缺陷：
//!
//! * **提案属于调用方。** 本模块从不向模型索取建议，从不重试建议，也从不改写建议；它只校验交给它的那一个。
//! * **许可是决策，不是行动。** [`CopilotPermit`] 表示"门禁在此 tick 为此次会话接受了该提案"。真正执行
//!   工具调用是调用方的职责，而且它仍要经过 [`crate::runtime::AgentRuntime`] 的 ACL、审批与预算门禁。
//! * **来源是数据。** [`Source`] 是本 crate 既有的引用类型（[`crate::content::Source`]），复用它而非
//!   另造一套，这样提案就与内容回答遵循同样的引用纪律。
//!
//! # 不另设权限模型
//!
//! 这道门禁刻意采用与 [`crate::scene::SceneGate`] 和 [`crate::content::ContentRuntime`] 相同的形态：
//! 一个 [`CapabilityRegistry`] 加一个 [`CapabilityAuditLog`]，由 [`CapabilityRegistry::adjudicate`]
//! 做裁决。没有"copilot 能力"清单，没有针对助手的特例，也没有绕过标志。注册表不认识的工具会被拒绝
//! （[`CopilotErrorCode::UndeclaredTool`]），而不是对着空集合裁决，因此未声明的工具无法看起来像是已授权；
//! 而且一旦对某个工具进行裁决，每个结果都会在返回拒绝之前被审计，所以"被拒却未被审计"是不可达状态。
//!
//! # 提案不能声称已经发生
//!
//! [`CopilotProposal::mark_applied`] 的存在，是为了让回放能把一个声称已执行过的提案交给门禁。
//! [`CopilotGate::admit`] 会*首先*拒绝这种提案，在检查会话、工具或授权之前就拒绝：一个声称已完成的提案
//! 是谎言，无论授权允许什么，门禁都不会把它洗白成许可。
//!
//! # 确定性
//!
//! 这里不读时钟、不遍历哈希表：tick 是参数，审计日志按追加顺序排列，来源保持调用方给定的顺序。
//!
//! # 有意留出的缺口（记录在案，而非隐藏）
//!
//! * **不做模型。** 生成提案属于调用方；本模块只校验并裁决提案。
//! * **不执行。** 许可不是调用。工具调用及其结果与错误，属于执行它的调用方。
//! * **不渲染。** 提案长什么样是 UI 的决定。
//! * **不审批。** 人工审批是 [`crate::approval::Approval`]，当被接受的调用变成真实请求时由
//!   [`crate::runtime::AgentRuntime`] 强制执行。在这里重复实现，只会造出同一条规则的第二个、更弱的副本。

use std::fmt;

use world_domain::Tick;

use crate::capability::{CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet};
use crate::content::Source;
use crate::importer::{ImportFinding, scan};
use crate::plugin::ManifestErrorCode;

/// 一个提案最多可引用的来源数（内容技能已经在用的上限）。
pub const MAX_PROPOSAL_SOURCES: usize = crate::content::MAX_SOURCES;

/// 提案标识符的最大长度，以字节计。
pub const MAX_PROPOSAL_ID_BYTES: usize = 64;

/// 提案摘要的最大长度，以字节计。
pub const MAX_PROPOSAL_SUMMARY_BYTES: usize = 2_048;

/// 工具名的最大长度，以字节计。
pub const MAX_PROPOSAL_TOOL_BYTES: usize = 64;

/// 许可所记录的会话标识符的最大长度，以字节计。
pub const MAX_PROPOSAL_SESSION_BYTES: usize = 64;

/// copilot 失败情况的封闭集合。
///
/// 每个变体都有一个稳定的拼写（[`Self::as_str`]），这样 UI、审计过滤器与测试断言能指称同一种失败，
/// 而且这里没有任何自由文本消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CopilotErrorCode {
    /// 提案 id 为空、过长，或超出 `[a-z0-9][a-z0-9_-]*`。
    InvalidId,
    /// 提案摘要为空或全是空白。
    EmptySummary,
    /// 某个文本字段超过其长度上限。
    FieldTooLong,
    /// 某个文本字段含有控制字符或 bidi 覆盖字符。
    ControlCharacter,
    /// 某个文本字段含有生效的标记或可疑的 URI 形态。
    ForbiddenMarkup,
    /// 提案未引用任何来源。
    UncitedProposal,
    /// 提案引用的来源超过 [`MAX_PROPOSAL_SOURCES`]。
    TooManySources,
    /// 提案的 kind 需要工具，却未指明任何工具。
    MissingTool,
    /// 提案的 kind 不执行任何动作，却仍然指明了工具。
    UnexpectedTool,
    /// 许可的会话标识符为空、过长，或带有硬性导入发现项。
    InvalidSession,
    /// 提案声称它已经执行过。
    AlreadyApplied,
    /// 指明的工具未在注册表中声明。
    UndeclaredTool,
    /// 指明的工具所需的某项能力不在授权范围内。
    PermissionNotGranted,
}

impl CopilotErrorCode {
    /// 每个变体，按声明顺序。
    pub const ALL: [Self; 13] = [
        Self::InvalidId,
        Self::EmptySummary,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::UncitedProposal,
        Self::TooManySources,
        Self::MissingTool,
        Self::UnexpectedTool,
        Self::InvalidSession,
        Self::AlreadyApplied,
        Self::UndeclaredTool,
        Self::PermissionNotGranted,
    ];

    /// 存储在报告里、并在 UI 中显示的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidId => "copilot_invalid_id",
            Self::EmptySummary => "copilot_empty_summary",
            Self::FieldTooLong => "copilot_field_too_long",
            Self::ControlCharacter => "copilot_control_character",
            Self::ForbiddenMarkup => "copilot_forbidden_markup",
            Self::UncitedProposal => "copilot_uncited_proposal",
            Self::TooManySources => "copilot_too_many_sources",
            Self::MissingTool => "copilot_missing_tool",
            Self::UnexpectedTool => "copilot_unexpected_tool",
            Self::InvalidSession => "copilot_invalid_session",
            Self::AlreadyApplied => "copilot_already_applied",
            Self::UndeclaredTool => "copilot_undeclared_tool",
            Self::PermissionNotGranted => "copilot_permission_not_granted",
        }
    }
}

impl fmt::Display for CopilotErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次 copilot 失败：一个封闭的 code 与一段有界 detail。
///
/// detail 指明字段、工具或拒绝 code——绝不含提案摘要，因为建议不应变成错误字符串。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopilotError {
    code: CopilotErrorCode,
    detail: String,
}

impl CopilotError {
    /// 保留的 detail 最大长度，以字节计。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构造一个错误，在字符边界处截断 detail。
    #[must_use]
    pub fn new(code: CopilotErrorCode, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        let detail = if detail.len() <= Self::MAX_DETAIL_BYTES {
            detail
        } else {
            let mut end = Self::MAX_DETAIL_BYTES.saturating_sub('…'.len_utf8());
            while !detail.is_char_boundary(end) {
                end = end.saturating_sub(1);
            }
            let mut shortened = detail;
            shortened.truncate(end);
            shortened.push('…');
            shortened
        };
        Self { code, detail }
    }

    /// 一次权限拒绝，总是映射到 [`ManifestErrorCode::PermissionNotGranted`]。
    #[must_use]
    pub fn permission(detail: impl Into<String>) -> Self {
        Self::new(CopilotErrorCode::PermissionNotGranted, detail)
    }

    /// 该 code。
    #[must_use]
    pub const fn code(&self) -> CopilotErrorCode {
        self.code
    }

    /// 该 detail。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// 本失败复用的 manifest code，仅在它是权限拒绝时给出。
    ///
    /// 与 [`crate::scene::SceneError::manifest_code`] 同理：一项被拒绝的能力无论来自插件 manifest、
    /// 内容技能、场景还是 copilot，都是同一个事件，所以每道门禁都必须说同一种语言。
    #[must_use]
    pub const fn manifest_code(&self) -> Option<ManifestErrorCode> {
        match self.code {
            CopilotErrorCode::PermissionNotGranted => Some(ManifestErrorCode::PermissionNotGranted),
            _ => None,
        }
    }
}

impl fmt::Display for CopilotError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for CopilotError {}

/// 校验一个文本字段：非空白、有界，且不含本 crate 的硬性导入发现项。
fn check_text(
    place: &str,
    text: &str,
    limit: usize,
    blank_code: CopilotErrorCode,
) -> Result<(), CopilotError> {
    if text.trim().is_empty() {
        return Err(CopilotError::new(blank_code, format!("{place} is empty")));
    }
    if text.len() > limit {
        return Err(CopilotError::new(
            CopilotErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    for (finding, count) in scan(text).findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                CopilotErrorCode::ControlCharacter
            }
            _ => CopilotErrorCode::ForbiddenMarkup,
        };
        return Err(CopilotError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// 校验许可所记录的会话。
///
/// 会话不合格的所有情况都归并为 [`CopilotErrorCode::InvalidSession`]——空白、过长，或带有硬性导入
/// 发现项——因为调用方能采取行动的只有一种结果：会话不可用。与提案字段不同，会话没有第二个读者会
/// 从一个更细的 code 里获得好处。
fn check_session(session: &str) -> Result<(), CopilotError> {
    if session.trim().is_empty() {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidSession,
            "session is empty",
        ));
    }
    if session.len() > MAX_PROPOSAL_SESSION_BYTES {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidSession,
            format!(
                "session is {} bytes, limit {MAX_PROPOSAL_SESSION_BYTES}",
                session.len()
            ),
        ));
    }
    for (finding, count) in scan(session).findings() {
        if !finding.is_hard() {
            continue;
        }
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidSession,
            format!("session carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// 校验一个标识符的字符集与长度。
fn check_identifier(kind: &str, raw: String) -> Result<String, CopilotError> {
    if raw.is_empty() {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidId,
            format!("{kind} is empty"),
        ));
    }
    if raw.len() > MAX_PROPOSAL_ID_BYTES {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidId,
            format!(
                "{kind} is {} bytes, limit {MAX_PROPOSAL_ID_BYTES}",
                raw.len()
            ),
        ));
    }
    let mut bytes = raw.bytes();
    let first_ok = bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    let rest_ok = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
    });
    if !first_ok || !rest_ok {
        return Err(CopilotError::new(
            CopilotErrorCode::InvalidId,
            format!("{kind} carries a byte outside [a-z0-9][a-z0-9_-]*"),
        ));
    }
    Ok(raw)
}

/// 一个已校验的提案标识符。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProposalId(String);

impl ProposalId {
    /// 校验并包装一个提案 id。
    ///
    /// # Errors
    ///
    /// 当文本为空、过长，或带有超出 `[a-z0-9][a-z0-9_-]*` 的字节时，返回
    /// [`CopilotErrorCode::InvalidId`]。
    pub fn new(raw: impl Into<String>) -> Result<Self, CopilotError> {
        check_identifier("proposal id", raw.into()).map(Self)
    }

    /// 该 id 的文本形式。
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProposalId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// 提案所请求的内容。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProposalKind {
    /// 一个回答：给用户的文本，完全不需要任何能力。
    Answer,
    /// 一次对世界的改动，需要一个工具。
    WorldEdit,
    /// 一份生成的资源，需要一个工具。
    Asset,
    /// 一次对具名工具的调用，需要该工具。
    ToolCall,
}

impl ProposalKind {
    /// 每个变体，按声明顺序。
    pub const ALL: [Self; 4] = [Self::Answer, Self::WorldEdit, Self::Asset, Self::ToolCall];

    /// 存储在报告里、并在 UI 中显示的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Answer => "answer",
            Self::WorldEdit => "world_edit",
            Self::Asset => "asset",
            Self::ToolCall => "tool_call",
        }
    }

    /// 该 kind 是否执行动作、因而需要一个工具。
    #[must_use]
    pub const fn requires_tool(self) -> bool {
        !matches!(self, Self::Answer)
    }
}

impl fmt::Display for ProposalKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 助手做出的一条建议，且已校验。
///
/// 字段是私有的，因为不变量才是关键：一个存在的值必然有有界的摘要、至少一个且至多
/// [`MAX_PROPOSAL_SOURCES`] 个来源，并且当且仅当其 kind 需要时才带有工具。没有未校验的构造函数，
/// 因此门禁永远不必重新检查形态。
#[derive(Debug, Clone)]
pub struct CopilotProposal {
    id: ProposalId,
    kind: ProposalKind,
    summary: String,
    sources: Vec<Source>,
    tool: Option<String>,
    applied: bool,
}

impl CopilotProposal {
    /// 校验并构建一个提案。
    ///
    /// 检查按固定顺序执行，并在第一次失败时停止：
    ///
    /// 1. 摘要——[`CopilotErrorCode::EmptySummary`]、
    ///    [`CopilotErrorCode::FieldTooLong`]、[`CopilotErrorCode::ControlCharacter`] 或
    ///    [`CopilotErrorCode::ForbiddenMarkup`]；
    /// 2. 来源——没有来源时 [`CopilotErrorCode::UncitedProposal`]，
    ///    超过 [`MAX_PROPOSAL_SOURCES`] 时 [`CopilotErrorCode::TooManySources`]；
    /// 3. 工具——kind 需要工具却缺失时 [`CopilotErrorCode::MissingTool`]，
    ///    kind 不需要工具却给出了时 [`CopilotErrorCode::UnexpectedTool`]，随后对工具名执行
    ///    [`CopilotErrorCode::FieldTooLong`] / [`CopilotErrorCode::ControlCharacter`] /
    ///    [`CopilotErrorCode::ForbiddenMarkup`] 检查。
    ///
    /// # Errors
    ///
    /// 上述任一 code。
    pub fn new(
        id: ProposalId,
        kind: ProposalKind,
        summary: impl Into<String>,
        sources: Vec<Source>,
        tool: Option<String>,
    ) -> Result<Self, CopilotError> {
        let summary = summary.into();
        check_text(
            "proposal summary",
            &summary,
            MAX_PROPOSAL_SUMMARY_BYTES,
            CopilotErrorCode::EmptySummary,
        )?;
        if sources.is_empty() {
            return Err(CopilotError::new(
                CopilotErrorCode::UncitedProposal,
                "a proposal must cite at least one source",
            ));
        }
        if sources.len() > MAX_PROPOSAL_SOURCES {
            return Err(CopilotError::new(
                CopilotErrorCode::TooManySources,
                format!("{} sources, limit {MAX_PROPOSAL_SOURCES}", sources.len()),
            ));
        }
        let tool = match (kind.requires_tool(), tool) {
            (true, None) => {
                return Err(CopilotError::new(
                    CopilotErrorCode::MissingTool,
                    format!("kind {} needs a tool", kind.as_str()),
                ));
            }
            (false, Some(name)) => {
                return Err(CopilotError::new(
                    CopilotErrorCode::UnexpectedTool,
                    format!("kind {} performs nothing, tool={name}", kind.as_str()),
                ));
            }
            (_, tool) => tool,
        };
        if let Some(name) = &tool {
            check_text(
                "tool name",
                name,
                MAX_PROPOSAL_TOOL_BYTES,
                CopilotErrorCode::MissingTool,
            )?;
        }
        Ok(Self {
            id,
            kind,
            summary,
            sources,
            tool,
            applied: false,
        })
    }

    /// 提案的 id。
    #[must_use]
    pub const fn id(&self) -> &ProposalId {
        &self.id
    }

    /// 提案所请求的内容。
    #[must_use]
    pub const fn kind(&self) -> ProposalKind {
        self.kind
    }

    /// 所提议内容的摘要。
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// 提案为此读取的来源，按调用方的顺序。
    #[must_use]
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// 提案将使用的工具，仅当其 kind 需要工具时给出。
    #[must_use]
    pub fn tool(&self) -> Option<&str> {
        self.tool.as_deref()
    }

    /// 提案是否声称它已经执行过。
    #[must_use]
    pub const fn is_applied(&self) -> bool {
        self.applied
    }

    /// 把提案标记为已执行。
    ///
    /// 用于回放日志和取证：[`CopilotGate::admit`] 必须拒绝这样的提案，而这是构造这种提案的唯一方式。
    #[must_use]
    pub fn mark_applied(mut self) -> Self {
        self.applied = true;
        self
    }
}

/// 门禁对一个提案的准入。
///
/// 许可是一次决策，而非行动：它说明哪个提案可以运行、用哪个工具、属于哪个会话、在哪个 tick。
/// 执行调用的是调用方——而该调用仍要经过运行时的 ACL、审批与预算门禁。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopilotPermit {
    proposal: ProposalId,
    tool: Option<String>,
    tick: Tick,
    session: String,
}

impl CopilotPermit {
    /// 被准入的提案。
    #[must_use]
    pub const fn proposal(&self) -> &ProposalId {
        &self.proposal
    }

    /// 调用方可以调用的工具，仅当提案指明了工具时给出。
    #[must_use]
    pub fn tool(&self) -> Option<&str> {
        self.tool.as_deref()
    }

    /// 门禁进行裁决时所处的 tick。
    #[must_use]
    pub const fn tick(&self) -> Tick {
        self.tick
    }

    /// 该许可签发给的会话。
    #[must_use]
    pub fn session(&self) -> &str {
        &self.session
    }
}

impl fmt::Display for CopilotPermit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.tool {
            Some(tool) => write!(
                formatter,
                "copilot permit {} for {tool} at tick {}",
                self.proposal,
                self.tick.get()
            ),
            None => write!(
                formatter,
                "copilot permit {} (answer) at tick {}",
                self.proposal,
                self.tick.get()
            ),
        }
    }
}

/// 每个提案都要经过的能力门禁。
///
/// 只持有一个 [`CapabilityRegistry`] 和一个 [`CapabilityAuditLog`]，别无其他：注册表按它对待场景与
/// 内容的相同规则做裁决，审计日志记录每个裁决结果，无论提案被准入还是被拒绝。
#[derive(Debug, Clone)]
pub struct CopilotGate {
    registry: CapabilityRegistry,
    audit: CapabilityAuditLog,
}

impl CopilotGate {
    /// 一个拿 `grant` 来衡量每项声明的门禁。
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            registry: CapabilityRegistry::new(grant),
            audit: CapabilityAuditLog::new(),
        }
    }

    /// 记录 `tool` 所需的能力。没有声明，该工具就会被拒绝。
    pub fn declare(&mut self, tool: &str, capabilities: CapabilitySet) {
        self.registry.declare(tool, capabilities);
    }

    /// 替换授权。声明会被保留，因此下一次裁决会报告新授权拒绝哪些能力。
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.registry.set_grant(grant);
    }

    /// 本门禁用于裁决的注册表。
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.registry
    }

    /// 审计日志：每个被裁决的请求一条事件，包含拒绝。
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// 裁决一个提案，并在通过时签发一个 [`CopilotPermit`]。
    ///
    /// 检查按固定顺序执行，并在第一次失败时停止：
    ///
    /// 1. 声称已执行过的提案——[`CopilotErrorCode::AlreadyApplied`]，在任何会话、工具或授权被检查之前
    ///    就拒绝；
    /// 2. 会话——当它空白、过长或带有硬性导入发现项时 [`CopilotErrorCode::InvalidSession`]，因为许可
    ///    与审计行都会记录它；
    /// 3. [`ProposalKind::Answer`] 不需要任何能力，在此直接准入且不产生审计事件：没有可裁决的内容；
    /// 4. 否则提案需要一个工具：未指明时 [`CopilotErrorCode::MissingTool`]，注册表不认识时
    ///    [`CopilotErrorCode::UndeclaredTool`]（未声明的工具绝不针对空集合裁决），随后审计每项能力
    ///    的裁决结果，第一个拒绝项变成 [`CopilotErrorCode::PermissionNotGranted`]。
    ///
    /// # Errors
    ///
    /// 上述任一 code。拒绝仍会把它各条裁决结果留在审计日志里；而裁决之前的拒绝（1、2、4a、4b）
    /// 不记录任何内容，因为没有发生裁决。
    pub fn admit(
        &mut self,
        proposal: &CopilotProposal,
        session: &str,
        tick: Tick,
    ) -> Result<CopilotPermit, CopilotError> {
        if proposal.is_applied() {
            return Err(CopilotError::new(
                CopilotErrorCode::AlreadyApplied,
                format!("proposal {} claims it already acted", proposal.id),
            ));
        }
        check_session(session)?;
        if !proposal.kind.requires_tool() {
            return Ok(CopilotPermit {
                proposal: proposal.id.clone(),
                tool: None,
                tick,
                session: session.to_owned(),
            });
        }
        let Some(name) = proposal.tool() else {
            return Err(CopilotError::new(
                CopilotErrorCode::MissingTool,
                format!("kind {} needs a tool", proposal.kind.as_str()),
            ));
        };
        if self.registry.declared(name).is_none() {
            return Err(CopilotError::new(
                CopilotErrorCode::UndeclaredTool,
                format!("tool={name} is undeclared"),
            ));
        }
        let outcomes = self.registry.adjudicate(name);
        let mut denial: Option<String> = None;
        for outcome in &outcomes {
            self.audit
                .push(tick, session, name, outcome.capability(), outcome.verdict());
            if !outcome.verdict().is_granted() && denial.is_none() {
                let code = outcome
                    .verdict()
                    .code()
                    .map_or("denied", |deny| deny.as_str());
                denial = Some(format!("capability={} code={code}", outcome.capability()));
            }
        }
        match denial {
            Some(detail) => Err(CopilotError::permission(detail)),
            None => Ok(CopilotPermit {
                proposal: proposal.id.clone(),
                tool: Some(name.to_owned()),
                tick,
                session: session.to_owned(),
            }),
        }
    }
}
