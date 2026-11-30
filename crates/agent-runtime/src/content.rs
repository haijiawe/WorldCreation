//! 四个内容技能：生成、连贯性、研究与前端工具带。
//!
//! # 这里的“技能”是什么
//!
//! 技能不是提示词，而是一个*工具*——[`ToolRegistry`] 中的一项，带有冻结的
//! [`ToolSpec`]、描述其参数的 JSON Schema、能力声明，以及在任何下游使用之前先做结构
//! 校验的输出。这正是 `docs/06-feature-matrix.md` 为 CAP-092 描述的形态，也正是让三条
//! 性质可机器测试（而非空谈）的原因：
//!
//! * **工具权限** ——[`ContentRuntime::admit`] 就技能声明的每个请求向 [`CapabilityRegistry::adjudicate`]
//!   询问，并为每个裁决追加一条 [`CapabilityAuditLog`] 事件，所以一次拒绝就是一个携带既有
//!   [`ManifestErrorCode::PermissionNotGranted`] 的 [`ContentError`]，并在审计日志中留有记录。这一
//!   拒绝并不引入新的词汇：复用 manifest 错误码意味着插件路径与技能路径向用户报告的
//!   是同一件事。
//! * **来源归属** ——[`Sourced`] 是文本加上它的 [`Source`]，而
//!   [`Sourced::is_unsourced`] 是调用方在展示某项主张之前要运行的检查。一个无法指明
//!   来源的技能会如实说明；这里没有任何东西会凭空捏造来源。
//! * **坏输出** ——[`validate_output`] 会用封闭的 [`ContentErrorCode`] 拒绝格式错误、超长、夹带控制
//!   字符或含活动标记的输出，且永不 panic：一个返回垃圾的
//!   工具是一个工具错误，而不是崩溃。
//!
//! # 为什么这些工具做得这么少
//!
//! 这里没有模型调用（`agent-runtime` 从不调用 `model_client`；见 crate 文档），也
//! 没有网络（`io_free: true`）。所以 `content_generation` 是一个确定性的占位实现，而
//! `research_assistant` 转发调用方已收集的来源，而不是自己去抓取。*契约*、
//! 能力门禁、审计与输出校验都已完备；模型与抓取属于更上面的一层。这是一处刻意的、
//! 有记录的缺口——见 `jobs/JOB-0028-import-session-and-content/verification.md`。

use core::fmt;
use std::collections::BTreeSet;

use serde_json::{Value, json};
use world_domain::Tick;

use crate::capability::{
    CapabilityAuditLog, CapabilityError, CapabilityGrant, CapabilityRegistry, CapabilitySet,
    FsScope,
};
use crate::error::ToolError;
use crate::plugin::ManifestErrorCode;
use crate::session::AgentSessionId;
use crate::tool::{AgentTool, ToolContext, ToolOutput, ToolRegistry, ToolSpec};

/// `research_assistant` 声明其所需的主机。
///
/// 声明必须指明一个具体主机，而非“网络”；`example.com` 表明本切片中什么都
/// 不抓取，真实部署必须替换掉这条声明。
pub const RESEARCH_HOST: &str = "research.example.com";

/// 技能输出中可接受的最大文本字段，单位为字节。
///
/// 与 [`crate::untrusted::MAX_STRING_BYTES`] 一致：会在回流时被当作不可信输入而拒绝的输出，
/// 不应在流出时就产出。
pub const MAX_CONTENT_TEXT_BYTES: usize = 8 * 1024;

/// 技能可返回的最大原始输出 JSON，单位为字节。
pub const MAX_CONTENT_OUTPUT_BYTES: usize = 16 * 1024;

/// 一个 [`Sourced`] 可携带的来源数量上限。
pub const MAX_SOURCES: usize = 8;

/// 可接受的 `origin` 字符串最大长度，单位为字节。
pub const MAX_SOURCE_ORIGIN_BYTES: usize = 256;

/// 一份连贯性报告保留的冲突数量上限。
pub const MAX_CONFLICTS: usize = 32;

/// 传给 [`check_continuity`] 的 `existing` / `incoming` 文本最大长度，单位为字节。
pub const MAX_CONTINUITY_TEXT_BYTES: usize = 8 * 1024;

/// [`check_continuity`] 视为名字的最长说话者姓名，单位为字符。
pub const MAX_SPEAKER_CHARS: usize = 16;

/// 置信度以基点表示，因此 `10_000` 表示确定。
pub const CONFIDENCE_FULL_BASIS_POINTS: u16 = 10_000;

/// 使输出变得*活动*而非仅仅带格式的标记。
///
/// 这份清单就是禁令，而非一个解析器：`<section>` 没问题，`<script>` 不行，无论由哪个技能
/// 产出。因此 `frontend_tools` 只输出静态 HTML，别的什么都不发。
pub const ACTIVE_MARKUP: [&str; 12] = [
    "<script",
    "</script",
    "<iframe",
    "<object",
    "<embed",
    "<style",
    "javascript:",
    "vbscript:",
    "data:text/html",
    "onerror=",
    "onload=",
    "onclick=",
];

/// CAP-092 指明的四个技能。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentSkill {
    /// 根据提示词起草散文。
    ContentGeneration,
    /// 将新片段与既有文本对比。
    ContinuityCheck,
    /// 用来源作答，而非凭记忆。
    ResearchAssistant,
    /// 为工作台构建一个 UI 片段。
    FrontendTools,
}

impl ContentSkill {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 4] = [
        Self::ContentGeneration,
        Self::ContinuityCheck,
        Self::ResearchAssistant,
        Self::FrontendTools,
    ];

    /// 注册的工具名，同时也是审计中的 `tool` 字段。
    #[must_use]
    pub const fn tool_name(self) -> &'static str {
        match self {
            Self::ContentGeneration => "content_generation",
            Self::ContinuityCheck => "continuity_check",
            Self::ResearchAssistant => "research_assistant",
            Self::FrontendTools => "frontend_tools",
        }
    }

    /// 报告中使用的稳定名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.tool_name()
    }

    /// 按工具名查找技能。
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|skill| skill.tool_name() == name)
    }

    /// 该技能必须返回的输出字段。
    #[must_use]
    pub const fn required_fields(self) -> &'static [&'static str] {
        match self {
            Self::ContentGeneration | Self::ResearchAssistant => &["text", "sources"],
            Self::ContinuityCheck => &["text", "conflicts"],
            Self::FrontendTools => &["text", "html"],
        }
    }

    /// 该技能声明它需要什么。
    ///
    /// 每个技能至少声明一个请求，这正是让“每次裁决一条审计事件”成为性质而非巧合的原因：
    /// 一个什么都不声明的工具，就在任何地方都不会被审计。
    ///
    /// # Errors
    ///
    /// 若某个常量声明变得不再有效，返回 [`ContentErrorCode::InvalidCapabilityDeclaration`]
    ///（有测试断言它不会失效）。
    pub fn capabilities(self) -> Result<CapabilitySet, ContentError> {
        let declared = match self {
            Self::ContentGeneration => CapabilitySet::filesystem(FsScope::Scratch),
            Self::ContinuityCheck => CapabilitySet::filesystem(FsScope::AssetRead),
            Self::ResearchAssistant => CapabilitySet::network(vec![RESEARCH_HOST.to_owned()]),
            Self::FrontendTools => CapabilitySet::filesystem(FsScope::AssetRead),
        };
        declared.map_err(|error: CapabilityError| {
            ContentError::new(
                ContentErrorCode::InvalidCapabilityDeclaration,
                error.as_str(),
            )
        })
    }
}

impl fmt::Display for ContentSkill {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.tool_name())
    }
}

/// 内容技能失败的封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentErrorCode {
    /// 声明的能力不在授权中。通过 [`ContentError::manifest_code`] 复用
    /// [`ManifestErrorCode::PermissionNotGranted`]。
    PermissionNotGranted,
    /// 某个技能工具无法注册。
    ToolRegistrationFailed,
    /// 某个能力声明常量变得无效。
    InvalidCapabilityDeclaration,
    /// 参数不是 JSON。
    InputNotJson,
    /// 参数与工具的 schema 不匹配。
    InputSchemaInvalid,
    /// 参数结构有效，但超出某个大小上限。
    InputTooLong,
    /// 会话 id 不可用。
    InvalidSession,
    /// 工具不在注册表中（属于编程错误，报告出来而非 panic）。
    ToolNotRegistered,
    /// 工具运行了但失败了。
    ToolFailed,
    /// 输出大于 [`MAX_CONTENT_OUTPUT_BYTES`]。
    OutputTooLong,
    /// 输出不是 JSON。
    OutputNotJson,
    /// 输出是 JSON，但不是对象。
    OutputNotObject,
    /// 缺少必需的输出字段。
    OutputMissingField,
    /// 某个字段的 JSON 类型不对。
    OutputWrongType,
    /// 某个字符串字段超出其大小上限。
    OutputFieldTooLong,
    /// 某个必需的文本字段为空。
    EmptyText,
    /// 来源数量超过 [`MAX_SOURCES`]。
    TooManySources,
    /// 冲突数量超过 [`MAX_CONFLICTS`]。
    TooManyConflicts,
    /// 置信度值超出 `0..=10000` 基点范围。
    MalformedConfidence,
    /// 输出包含活动标记（见 [`ACTIVE_MARKUP`]）。
    ForbiddenMarkup,
    /// 输出文本包含控制字符。
    ControlCharacter,
    /// 某项主张在没有来源的情况下产生。
    UnsourcedAssertion,
}

impl ContentErrorCode {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 22] = [
        Self::PermissionNotGranted,
        Self::ToolRegistrationFailed,
        Self::InvalidCapabilityDeclaration,
        Self::InputNotJson,
        Self::InputSchemaInvalid,
        Self::InputTooLong,
        Self::InvalidSession,
        Self::ToolNotRegistered,
        Self::ToolFailed,
        Self::OutputTooLong,
        Self::OutputNotJson,
        Self::OutputNotObject,
        Self::OutputMissingField,
        Self::OutputWrongType,
        Self::OutputFieldTooLong,
        Self::EmptyText,
        Self::TooManySources,
        Self::TooManyConflicts,
        Self::MalformedConfidence,
        Self::ForbiddenMarkup,
        Self::ControlCharacter,
        Self::UnsourcedAssertion,
    ];

    /// 存于报告中并在 UI 展示的稳定小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PermissionNotGranted => "content_permission_not_granted",
            Self::ToolRegistrationFailed => "content_tool_registration_failed",
            Self::InvalidCapabilityDeclaration => "content_invalid_capability_declaration",
            Self::InputNotJson => "content_input_not_json",
            Self::InputSchemaInvalid => "content_input_schema_invalid",
            Self::InputTooLong => "content_input_too_long",
            Self::InvalidSession => "content_invalid_session",
            Self::ToolNotRegistered => "content_tool_not_registered",
            Self::ToolFailed => "content_tool_failed",
            Self::OutputTooLong => "content_output_too_long",
            Self::OutputNotJson => "content_output_not_json",
            Self::OutputNotObject => "content_output_not_object",
            Self::OutputMissingField => "content_output_missing_field",
            Self::OutputWrongType => "content_output_wrong_type",
            Self::OutputFieldTooLong => "content_output_field_too_long",
            Self::EmptyText => "content_empty_text",
            Self::TooManySources => "content_too_many_sources",
            Self::TooManyConflicts => "content_too_many_conflicts",
            Self::MalformedConfidence => "content_malformed_confidence",
            Self::ForbiddenMarkup => "content_forbidden_markup",
            Self::ControlCharacter => "content_control_character",
            Self::UnsourcedAssertion => "content_unsourced_assertion",
        }
    }
}

impl fmt::Display for ContentErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一次内容技能失败：一个封闭的错误码、一段有界详情，以及——对于权限拒绝——既有的 manifest
/// 错误码，好让两道门禁说同一种语言。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentError {
    code: ContentErrorCode,
    detail: String,
}

impl ContentError {
    /// 保留的详情最大长度，单位为字节。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构造一个错误，在字符边界上截断详情。
    #[must_use]
    pub fn new(code: ContentErrorCode, detail: impl Into<String>) -> Self {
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

    /// 一次权限拒绝，始终映射到 [`ManifestErrorCode::PermissionNotGranted`]。
    #[must_use]
    pub fn permission(detail: impl Into<String>) -> Self {
        Self::new(ContentErrorCode::PermissionNotGranted, detail)
    }

    /// 错误码。
    #[must_use]
    pub const fn code(&self) -> ContentErrorCode {
        self.code
    }

    /// 详情。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// 当这次失败是权限拒绝时，复用的 manifest 错误码。
    ///
    /// 关键在于复用既有的封闭集合，而不是另造一套并行的：模型请求一个它没有的能力，
    /// 无论它是经由插件 manifest 还是经由内容技能进来的，都是同一个事件。
    #[must_use]
    pub const fn manifest_code(&self) -> Option<ManifestErrorCode> {
        match self.code {
            ContentErrorCode::PermissionNotGranted => Some(ManifestErrorCode::PermissionNotGranted),
            _ => None,
        }
    }
}

impl fmt::Display for ContentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for ContentError {}

/// 以基点表示的置信度。
///
/// 用整数而非 `f64`：一个来源的置信度会进入 trace、审计记录和测试断言，这三者都想要一个
/// 能精确比较的值。`10_000` 表示确定，`0` 表示“来源已知，但它什么都没断言”。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Confidence(u16);

impl Confidence {
    /// 确定。
    pub const FULL: Self = Self(CONFIDENCE_FULL_BASIS_POINTS);

    /// 无。
    pub const NONE: Self = Self(0);

    /// 从基点构造一个置信度。
    ///
    /// # Errors
    ///
    /// 高于 [`CONFIDENCE_FULL_BASIS_POINTS`] 时返回 [`ContentErrorCode::MalformedConfidence`]。
    pub fn from_basis_points(basis_points: u16) -> Result<Self, ContentError> {
        if basis_points > CONFIDENCE_FULL_BASIS_POINTS {
            return Err(ContentError::new(
                ContentErrorCode::MalformedConfidence,
                format!("{basis_points} basis points is over {CONFIDENCE_FULL_BASIS_POINTS}"),
            ));
        }
        Ok(Self(basis_points))
    }

    /// 基点数。
    #[must_use]
    pub const fn as_basis_points(self) -> u16 {
        self.0
    }

    /// 以百分数表示的置信度，向下取整。
    #[must_use]
    pub const fn as_percent(self) -> u16 {
        self.0 / 100
    }
}

impl fmt::Display for Confidence {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}bp", self.0)
    }
}

/// 主张的某一部分来自何处。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Source {
    /// 来源：工具名、文档 id、章节引用。永不为空。
    pub origin: String,
    /// 来源对该主张的支持程度。
    pub confidence: Confidence,
}

impl Source {
    /// 构造一个来源。
    ///
    /// # Errors
    ///
    /// * `origin` 为空或仅含空白时返回 [`ContentErrorCode::EmptyText`]；
    /// * 超过 [`MAX_SOURCE_ORIGIN_BYTES`] 时返回 [`ContentErrorCode::OutputFieldTooLong`]；
    /// * 来源携带控制字符时返回 [`ContentErrorCode::ControlCharacter`]。
    pub fn new(origin: impl Into<String>, confidence: Confidence) -> Result<Self, ContentError> {
        let origin = origin.into();
        if origin.trim().is_empty() {
            return Err(ContentError::new(
                ContentErrorCode::EmptyText,
                "source origin must not be empty",
            ));
        }
        if origin.len() > MAX_SOURCE_ORIGIN_BYTES {
            return Err(ContentError::new(
                ContentErrorCode::OutputFieldTooLong,
                format!(
                    "source origin is {} bytes, over {MAX_SOURCE_ORIGIN_BYTES}",
                    origin.len()
                ),
            ));
        }
        if origin.chars().any(is_forbidden_control) {
            return Err(ContentError::new(
                ContentErrorCode::ControlCharacter,
                "source origin carries a control character",
            ));
        }
        Ok(Self { origin, confidence })
    }
}

/// 文本加上支持它的来源：承载来源归属的单元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sourced {
    /// 文本。
    pub text: String,
    /// 来源。为空表示文本在没有依据的情况下作了断言。
    pub sources: Vec<Source>,
}

impl Sourced {
    /// 构造一段带来源的文本。
    #[must_use]
    pub fn new(text: impl Into<String>, sources: Vec<Source>) -> Self {
        Self {
            text: text.into(),
            sources,
        }
    }

    /// 这段文本是否在没有来源的情况下作了断言。
    #[must_use]
    pub fn is_unsourced(&self) -> bool {
        self.sources.is_empty()
    }

    /// 各来源中最高的置信度（若存在）。
    #[must_use]
    pub fn strongest_confidence(&self) -> Option<Confidence> {
        self.sources.iter().map(|source| source.confidence).max()
    }
}

/// `items` 中不带来源的项下标，按顺序。
///
/// 这正是“不得有无来源断言”规则所需的检测：它指明*哪些*主张缺少依据，好让调用方拒绝或标记
/// 它们，而不是只用一个说“有一些”的布尔值。
#[must_use]
pub fn unsourced_indexes(items: &[Sourced]) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.is_unsourced())
        .map(|(index, _)| index)
        .collect()
}

/// 若 `items` 中有任一项缺少来源则失败。
///
/// # Errors
///
/// 返回 [`ContentErrorCode::UnsourcedAssertion`]，并指明第一个无来源的下标。
pub fn require_sources(items: &[Sourced]) -> Result<(), ContentError> {
    match unsourced_indexes(items).first() {
        Some(index) => Err(ContentError::new(
            ContentErrorCode::UnsourcedAssertion,
            format!("item {index} has no source"),
        )),
        None => Ok(()),
    }
}

/// 通过了 [`validate_output`] 的输出。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedOutput {
    /// 由哪个技能产出。
    pub skill: ContentSkill,
    /// 必需的文本字段。
    pub text: String,
    /// 声明的来源（生成、研究和前端三类技能为 `sources`；其余为空）。
    pub sources: Vec<Source>,
    /// 连贯性报告列出的冲突数量。
    pub conflict_count: usize,
    /// 输出是否完全没有指明来源。
    pub unsourced: bool,
}

impl ValidatedOutput {
    /// 输出是否在没有来源的情况下作了断言。
    #[must_use]
    pub fn is_unsourced(&self) -> bool {
        self.unsourced
    }
}

/// 校验技能输出的结构。
///
/// 这里的“坏输出”指的是消费者无法信任的形态：不是 JSON、不是对象、缺字段、类型错误、值超出
/// 上限、含控制字符或含活动标记。每种失败都是一个封闭的 [`ContentErrorCode`]；都不会 panic，
/// 也都不回显违规的值（详情只点名字段或标记，而不含载荷内容）。
///
/// # Errors
///
/// 上述各错误码。
pub fn validate_output(skill: ContentSkill, output: &str) -> Result<ValidatedOutput, ContentError> {
    if output.len() > MAX_CONTENT_OUTPUT_BYTES {
        return Err(ContentError::new(
            ContentErrorCode::OutputTooLong,
            format!(
                "{} bytes is over the {MAX_CONTENT_OUTPUT_BYTES}-byte limit",
                output.len()
            ),
        ));
    }
    let value: Value = serde_json::from_str(output)
        .map_err(|error| ContentError::new(ContentErrorCode::OutputNotJson, error.to_string()))?;
    let Value::Object(map) = &value else {
        return Err(ContentError::new(
            ContentErrorCode::OutputNotObject,
            "output must be a JSON object",
        ));
    };
    for field in skill.required_fields() {
        if !map.contains_key(*field) {
            return Err(ContentError::new(
                ContentErrorCode::OutputMissingField,
                format!("missing required field {field}"),
            ));
        }
    }

    let text = required_string(map, "text", MAX_CONTENT_TEXT_BYTES)?;
    if text.trim().is_empty() {
        return Err(ContentError::new(
            ContentErrorCode::EmptyText,
            "text must not be empty",
        ));
    }
    if text.chars().any(is_forbidden_control) {
        return Err(ContentError::new(
            ContentErrorCode::ControlCharacter,
            "text carries a control character",
        ));
    }

    let mut sources = Vec::new();
    if let Some(raw) = map.get("sources") {
        sources = parse_sources(raw)?;
    }
    let mut conflict_count = 0usize;
    if let Some(raw) = map.get("conflicts") {
        conflict_count = parse_conflicts(raw)?;
    }
    if let Some(raw) = map.get("html") {
        let html = raw.as_str().ok_or_else(|| {
            ContentError::new(ContentErrorCode::OutputWrongType, "html must be a string")
        })?;
        if html.len() > MAX_CONTENT_TEXT_BYTES {
            return Err(ContentError::new(
                ContentErrorCode::OutputFieldTooLong,
                format!("html is {} bytes", html.len()),
            ));
        }
    }

    let mut strings = Vec::new();
    collect_strings(&value, &mut strings);
    for candidate in strings {
        if let Some(token) = first_markup(candidate) {
            return Err(ContentError::new(
                ContentErrorCode::ForbiddenMarkup,
                format!("active markup {token} present"),
            ));
        }
    }

    Ok(ValidatedOutput {
        skill,
        text: text.to_owned(),
        unsourced: sources.is_empty(),
        sources,
        conflict_count,
    })
}

/// 读取一个必需的字符串字段，并强制其字节上限。
fn required_string<'a>(
    map: &'a serde_json::Map<String, Value>,
    field: &str,
    max_bytes: usize,
) -> Result<&'a str, ContentError> {
    let value = map.get(field).ok_or_else(|| {
        ContentError::new(
            ContentErrorCode::OutputMissingField,
            format!("missing required field {field}"),
        )
    })?;
    let text = value.as_str().ok_or_else(|| {
        ContentError::new(
            ContentErrorCode::OutputWrongType,
            format!("{field} must be a string"),
        )
    })?;
    if text.len() > max_bytes {
        return Err(ContentError::new(
            ContentErrorCode::OutputFieldTooLong,
            format!("{field} is {} bytes, over {max_bytes}", text.len()),
        ));
    }
    Ok(text)
}

/// 解析并限制一个 `sources` 数组。
fn parse_sources(raw: &Value) -> Result<Vec<Source>, ContentError> {
    let Value::Array(items) = raw else {
        return Err(ContentError::new(
            ContentErrorCode::OutputWrongType,
            "sources must be an array",
        ));
    };
    if items.len() > MAX_SOURCES {
        return Err(ContentError::new(
            ContentErrorCode::TooManySources,
            format!("{} sources, over {MAX_SOURCES}", items.len()),
        ));
    }
    let mut sources = Vec::with_capacity(items.len());
    for item in items {
        let Value::Object(fields) = item else {
            return Err(ContentError::new(
                ContentErrorCode::OutputWrongType,
                "each source must be an object",
            ));
        };
        let origin = fields
            .get("origin")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ContentError::new(
                    ContentErrorCode::OutputWrongType,
                    "source origin must be a string",
                )
            })?;
        let basis_points = fields
            .get("confidence")
            .and_then(Value::as_u64)
            .ok_or_else(|| {
                ContentError::new(
                    ContentErrorCode::OutputWrongType,
                    "source confidence must be an unsigned integer",
                )
            })?;
        let basis_points = u16::try_from(basis_points).map_err(|_| {
            ContentError::new(
                ContentErrorCode::MalformedConfidence,
                format!("{basis_points} does not fit a u16"),
            )
        })?;
        let confidence = Confidence::from_basis_points(basis_points)?;
        sources.push(Source::new(origin, confidence)?);
    }
    Ok(sources)
}

/// 解析并限制一个 `conflicts` 数组，返回其包含的数量。
fn parse_conflicts(raw: &Value) -> Result<usize, ContentError> {
    let Value::Array(items) = raw else {
        return Err(ContentError::new(
            ContentErrorCode::OutputWrongType,
            "conflicts must be an array",
        ));
    };
    if items.len() > MAX_CONFLICTS {
        return Err(ContentError::new(
            ContentErrorCode::TooManyConflicts,
            format!("{} conflicts, over {MAX_CONFLICTS}", items.len()),
        ));
    }
    for item in items {
        let text = item.as_str().ok_or_else(|| {
            ContentError::new(
                ContentErrorCode::OutputWrongType,
                "each conflict must be a string",
            )
        })?;
        if text.len() > MAX_SOURCE_ORIGIN_BYTES {
            return Err(ContentError::new(
                ContentErrorCode::OutputFieldTooLong,
                format!("a conflict is {} bytes", text.len()),
            ));
        }
    }
    Ok(items.len())
}

/// 按确定性的前序收集 `value` 中的每个字符串。
fn collect_strings<'a>(value: &'a Value, out: &mut Vec<&'a str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Array(items) => {
            for item in items {
                collect_strings(item, out);
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                collect_strings(item, out);
            }
        }
        _ => {}
    }
}

/// `text` 中包含的第一个 [`ACTIVE_MARKUP`] 标记，大小写不敏感。
fn first_markup(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    ACTIVE_MARKUP
        .into_iter()
        .find(|token| lower.contains(token))
}

/// `character` 是否是转写文本不得携带的控制字符（制表符/换行/回车除外）。
fn is_forbidden_control(character: char) -> bool {
    character.is_control() && !matches!(character, '\t' | '\n' | '\r')
}

/// 找到的是哪一类连贯性问题。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConflictKind {
    /// 同一个人有两种写法（一处写 `李明`，另一处写 `李铭`）。
    PersonNameVariant,
    /// 新片段的时间设定早于既有文本已达到的时间。
    TimelineRegression,
}

impl ConflictKind {
    /// 所有变体，按声明顺序。
    pub const ALL: [Self; 2] = [Self::PersonNameVariant, Self::TimelineRegression];

    /// 稳定的小写名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PersonNameVariant => "continuity_person_name_variant",
            Self::TimelineRegression => "continuity_timeline_regression",
        }
    }
}

impl fmt::Display for ConflictKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// 一个连贯性冲突。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// 这是哪一类问题。
    pub kind: ConflictKind,
    /// 一段简短、确定性的描述（`existing=李明 incoming=李铭`）。
    pub detail: String,
}

impl fmt::Display for Conflict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.kind.as_str(), self.detail)
    }
}

/// 在既有文本与新片段之间找到的冲突。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContinuityReport {
    conflicts: Vec<Conflict>,
}

impl ContinuityReport {
    /// 冲突，按确定性顺序（先是姓名，然后是时间线）。
    #[must_use]
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }

    /// 冲突数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.conflicts.len()
    }

    /// 是否没有冲突。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// 新片段是否与既有文本一致。
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// 出现的冲突种类，按首次出现的顺序。
    #[must_use]
    pub fn kinds(&self) -> Vec<ConflictKind> {
        let mut kinds: Vec<ConflictKind> = Vec::new();
        for conflict in &self.conflicts {
            if !kinds.contains(&conflict.kind) {
                kinds.push(conflict.kind);
            }
        }
        kinds
    }
}

/// 将新片段与既有文本对比。
///
/// 这项检查是连贯性中一个确定性的、有文档说明的*子集*，而非模型判断：
///
/// * 说话者是 `Name: text` / `Name：text` 这类行的左侧（姓名不含空白，最多
///   [`MAX_SPEAKER_CHARS`] 个字符，且以大写字母或非 ASCII 字符开头——因此 `https://…`
///   不会被当作说话者）；
/// * 两个姓名等长且仅有一个字符不同，或其中一个是另一个的严格前缀且至多相差两个字符时，
///   视为冲突；
/// * `第N天` 标记给出一条时间线，若传入的最大天数低于既有的最大天数，即为
///   一次回退。
///
/// 对相同输入运行两次，会产出相同顺序的相同报告。
///
/// # Errors
///
/// 任一文本超过 [`MAX_CONTINUITY_TEXT_BYTES`] 时返回 [`ContentErrorCode::InputTooLong`]。
pub fn check_continuity(existing: &str, incoming: &str) -> Result<ContinuityReport, ContentError> {
    if existing.len() > MAX_CONTINUITY_TEXT_BYTES {
        return Err(ContentError::new(
            ContentErrorCode::InputTooLong,
            format!("existing text is {} bytes", existing.len()),
        ));
    }
    if incoming.len() > MAX_CONTINUITY_TEXT_BYTES {
        return Err(ContentError::new(
            ContentErrorCode::InputTooLong,
            format!("incoming text is {} bytes", incoming.len()),
        ));
    }
    let established = speakers(existing);
    let incoming_speakers = speakers(incoming);
    let mut conflicts = Vec::new();
    for name in &incoming_speakers {
        if established.contains(name) {
            continue;
        }
        if let Some(variant) = established
            .iter()
            .find(|candidate| is_variant(candidate, name))
        {
            conflicts.push(Conflict {
                kind: ConflictKind::PersonNameVariant,
                detail: format!("existing={variant} incoming={name}"),
            });
        }
    }
    if let (Some(established_day), Some(incoming_day)) = (max_day(existing), max_day(incoming))
        && incoming_day < established_day
    {
        conflicts.push(Conflict {
            kind: ConflictKind::TimelineRegression,
            detail: format!("existing_day={established_day} incoming_day={incoming_day}"),
        });
    }
    conflicts.truncate(MAX_CONFLICTS);
    Ok(ContinuityReport { conflicts })
}

/// `text` 中的说话者姓名，已排序。
fn speakers(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for line in text.lines() {
        let Some(name) = speaker_name(line) else {
            continue;
        };
        names.insert(name.to_owned());
    }
    names
}

/// 一行 `Name: text` 的说话者（若左侧看起来像姓名）。
fn speaker_name(line: &str) -> Option<&str> {
    let (left, _) = line.split_once('：').or_else(|| line.split_once(':'))?;
    let name = left.trim();
    let mut characters = name.chars();
    let first = characters.next()?;
    if !first.is_uppercase() && first.is_ascii() {
        return None;
    }
    if name.chars().count() > MAX_SPEAKER_CHARS {
        return None;
    }
    if name
        .chars()
        .any(|character| character.is_whitespace() || is_forbidden_control(character))
    {
        return None;
    }
    if max_day(name).is_some() {
        return None;
    }
    Some(name)
}

/// 两个姓名是否是同一个人的不同写法。
fn is_variant(left: &str, right: &str) -> bool {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    if left.len() < 2 || right.len() < 2 {
        return false;
    }
    if left.len() == right.len() {
        let differing = left
            .iter()
            .zip(right.iter())
            .filter(|(a, b)| a != b)
            .count();
        return differing == 1;
    }
    let (shorter, longer) = if left.len() < right.len() {
        (&left, &right)
    } else {
        (&right, &left)
    };
    let surplus = longer.len() - shorter.len();
    surplus <= 2 && longer.starts_with(shorter)
}

/// `text` 中最大的 `第N天` 天数标记。
fn max_day(text: &str) -> Option<u32> {
    let mut best: Option<u32> = None;
    let mut rest = text;
    while let Some(position) = rest.find('第') {
        let after = &rest[position + '第'.len_utf8()..];
        let digits: String = after
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .take(9)
            .collect();
        if !digits.is_empty()
            && after[digits.len()..].starts_with('天')
            && let Ok(day) = digits.parse::<u32>()
        {
            best = Some(best.map_or(day, |current: u32| current.max(day)));
        }
        if after.is_empty() {
            break;
        }
        rest = after;
    }
    best
}

/// 转义可能结束属性或开启标签的五个字符。
fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// `content_generation` 的 schema。
pub static CONTENT_GENERATION_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "prompt": { "type": "string", "minLength": 1, "maxLength": 4096 },
    "style": { "type": "string", "maxLength": 64 }
  },
  "required": ["prompt"],
  "additionalProperties": false
}"#;

/// `content_generation` 的 spec。
pub static CONTENT_GENERATION_SPEC: ToolSpec = ToolSpec {
    name: "content_generation",
    description: "Draft prose from a prompt; returns text plus its sources.",
    requires_approval: false,
    writes_world: false,
    schema_json: CONTENT_GENERATION_SCHEMA,
};

/// `continuity_check` 的 schema。
pub static CONTINUITY_CHECK_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "existing": { "type": "string", "minLength": 1, "maxLength": 8192 },
    "incoming": { "type": "string", "minLength": 1, "maxLength": 8192 }
  },
  "required": ["existing", "incoming"],
  "additionalProperties": false
}"#;

/// `continuity_check` 的 spec。
pub static CONTINUITY_CHECK_SPEC: ToolSpec = ToolSpec {
    name: "continuity_check",
    description: "Compare a new passage against the established text; returns conflicts.",
    requires_approval: false,
    writes_world: false,
    schema_json: CONTINUITY_CHECK_SCHEMA,
};

/// `research_assistant` 的 schema。
pub static RESEARCH_ASSISTANT_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "query": { "type": "string", "minLength": 1, "maxLength": 512 },
    "sources": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "origin": { "type": "string", "maxLength": 256 },
          "confidence": { "type": "integer", "minimum": 0, "maximum": 10000 }
        },
        "required": ["origin", "confidence"],
        "additionalProperties": false
      }
    }
  },
  "required": ["query"],
  "additionalProperties": false
}"#;

/// `research_assistant` 的 spec。
pub static RESEARCH_ASSISTANT_SPEC: ToolSpec = ToolSpec {
    name: "research_assistant",
    description: "Answer a research question with the sources the caller collected.",
    requires_approval: false,
    writes_world: false,
    schema_json: RESEARCH_ASSISTANT_SCHEMA,
};

/// `frontend_tools` 的 schema。
pub static FRONTEND_TOOLS_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "component": { "type": "string", "minLength": 1, "maxLength": 64 }
  },
  "required": ["component"],
  "additionalProperties": false
}"#;

/// `frontend_tools` 的 spec。
pub static FRONTEND_TOOLS_SPEC: ToolSpec = ToolSpec {
    name: "frontend_tools",
    description: "Render one studio panel fragment as static HTML.",
    requires_approval: false,
    writes_world: false,
    schema_json: FRONTEND_TOOLS_SCHEMA,
};

/// 模型生成草稿的确定性替代实现。
struct ContentGenerationTool;

impl AgentTool for ContentGenerationTool {
    fn spec(&self) -> &'static ToolSpec {
        &CONTENT_GENERATION_SPEC
    }

    fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let prompt = input
            .get("prompt")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::new("invalid_input", "prompt must be a string"))?;
        let style = input
            .get("style")
            .and_then(Value::as_str)
            .unwrap_or("plain");
        // 从这个 crate 无法触达任何模型，所以草稿是一个显式、带标记的回显。其形态
        // 才是流水线其余部分消费的东西；文本则是后续切片会替换掉的内容。
        let body = json!({
            "text": format!("[{style}] {prompt}"),
            "sources": [],
        });
        Ok(ToolOutput::new(body.to_string()))
    }
}

/// 运行 [`check_continuity`] 并将其作为工具输出报告。
struct ContinuityCheckTool;

impl AgentTool for ContinuityCheckTool {
    fn spec(&self) -> &'static ToolSpec {
        &CONTINUITY_CHECK_SPEC
    }

    fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let existing = input
            .get("existing")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::new("invalid_input", "existing must be a string"))?;
        let incoming = input
            .get("incoming")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::new("invalid_input", "incoming must be a string"))?;
        let report = check_continuity(existing, incoming)
            .map_err(|error| ToolError::new(error.code().as_str(), error.detail().to_owned()))?;
        let conflicts: Vec<String> = report
            .conflicts()
            .iter()
            .map(|conflict| conflict.to_string())
            .collect();
        let body = json!({
            "text": format!("conflicts={}", conflicts.len()),
            "conflicts": conflicts,
        });
        Ok(ToolOutput::new(body.to_string()))
    }
}

/// 转发调用方已收集的来源；抓取它们才是缺失的那一层。
struct ResearchAssistantTool;

impl AgentTool for ResearchAssistantTool {
    fn spec(&self) -> &'static ToolSpec {
        &RESEARCH_ASSISTANT_SPEC
    }

    fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let query = input
            .get("query")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::new("invalid_input", "query must be a string"))?;
        let sources = input
            .get("sources")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let body = json!({
            "text": format!("research: {query}"),
            "sources": sources,
        });
        Ok(ToolOutput::new(body.to_string()))
    }
}

/// 输出一个静态 HTML 片段。
struct FrontendToolsTool;

impl AgentTool for FrontendToolsTool {
    fn spec(&self) -> &'static ToolSpec {
        &FRONTEND_TOOLS_SPEC
    }

    fn call(&self, input: &Value, _ctx: &ToolContext<'_>) -> Result<ToolOutput, ToolError> {
        let component = input
            .get("component")
            .and_then(Value::as_str)
            .ok_or_else(|| ToolError::new("invalid_input", "component must be a string"))?;
        let safe = escape_html(component);
        let body = json!({
            "text": format!("component {safe}"),
            "html": format!("<section data-component=\"{safe}\"></section>"),
        });
        Ok(ToolOutput::new(body.to_string()))
    }
}

/// CAP-092 的四个工具，可直接注册。
fn content_tools() -> Vec<Box<dyn AgentTool>> {
    vec![
        Box::new(ContentGenerationTool),
        Box::new(ContinuityCheckTool),
        Box::new(ResearchAssistantTool),
        Box::new(FrontendToolsTool),
    ]
}

/// 接入注册表、能力门禁与审计日志的内容技能。
///
/// 这是宿主使用的对象：它拥有 [`ToolRegistry`]（因此 schema 校验交给注册表，而非另做一份）、
/// [`CapabilityRegistry`]（因此拒绝是经裁决得出的，而非猜测）以及 [`CapabilityAuditLog`]
///（因此每次裁决都会留下记录）。
pub struct ContentRuntime {
    tools: ToolRegistry,
    capabilities: CapabilityRegistry,
    audit: CapabilityAuditLog,
}

impl ContentRuntime {
    /// 注册四个工具，并依据 `grant` 声明它们各自的能力。
    ///
    /// # Errors
    ///
    /// * 某个静态 spec 变得无法注册时返回 [`ContentErrorCode::ToolRegistrationFailed`]；
    /// * 某个声明变得无效时返回 [`ContentErrorCode::InvalidCapabilityDeclaration`]。
    pub fn new(grant: CapabilityGrant) -> Result<Self, ContentError> {
        let mut tools = ToolRegistry::new();
        for tool in content_tools() {
            tools.register(tool).map_err(|error| {
                ContentError::new(ContentErrorCode::ToolRegistrationFailed, error.to_string())
            })?;
        }
        let mut capabilities = CapabilityRegistry::new(grant);
        for skill in ContentSkill::ALL {
            capabilities.declare(skill.tool_name(), skill.capabilities()?);
        }
        Ok(Self {
            tools,
            capabilities,
            audit: CapabilityAuditLog::new(),
        })
    }

    /// 持有这四个技能的注册表。
    #[must_use]
    pub fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// 技能据此接受裁决的能力注册表。
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.capabilities
    }

    /// 审计日志：每个被裁决的请求对应一条事件。
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// 替换授权。声明会保留，因此下一次裁决会报告新授权拒绝掉了什么。
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.capabilities.set_grant(grant);
    }

    /// 裁决 `skill` 并记录每一次判决。
    ///
    /// 这就是权限门禁本身，不运行工具：宿主可以在构造参数之前先问“我可以吗？”，无论哪种方式
    /// 审计日志都相同。
    ///
    /// # Errors
    ///
    /// 在第一个被拒的请求上返回 [`ContentErrorCode::PermissionNotGranted`]，其详情指明
    /// 该能力及其拒绝码。
    pub fn admit(
        &mut self,
        skill: ContentSkill,
        session: &str,
        tick: Tick,
    ) -> Result<(), ContentError> {
        let tool = skill.tool_name();
        let outcomes = self.capabilities.adjudicate(tool);
        let mut denial: Option<String> = None;
        for outcome in &outcomes {
            self.audit
                .push(tick, session, tool, outcome.capability(), outcome.verdict());
            if !outcome.verdict().is_granted() && denial.is_none() {
                let code = outcome
                    .verdict()
                    .code()
                    .map_or("denied", |deny| deny.as_str());
                denial = Some(format!("capability={} code={code}", outcome.capability()));
            }
        }
        match denial {
            Some(detail) => Err(ContentError::permission(detail)),
            None => Ok(()),
        }
    }

    /// 解析、校验 schema、裁决、运行并校验一次技能调用。
    ///
    /// 这个顺序是运行时门禁顺序缩减到内容技能所需的部分：调用在裁决前先被校验（这样格式错误
    /// 的请求绝不会被当成一次权限尝试来审计），在运行前先被裁决，其输出在返回前先被
    /// 校验。
    ///
    /// # Errors
    ///
    /// 返回拒绝它的那一步所对应的 [`ContentErrorCode`]。
    pub fn run(
        &mut self,
        skill: ContentSkill,
        session: &str,
        tick: Tick,
        input_json: &str,
    ) -> Result<ValidatedOutput, ContentError> {
        let input: Value = serde_json::from_str(input_json).map_err(|error| {
            ContentError::new(ContentErrorCode::InputNotJson, error.to_string())
        })?;
        let schema = self.tools.schema(skill.tool_name()).ok_or_else(|| {
            ContentError::new(
                ContentErrorCode::ToolNotRegistered,
                format!("{} is not registered", skill.tool_name()),
            )
        })?;
        schema.validate(&input).map_err(|violation| {
            ContentError::new(ContentErrorCode::InputSchemaInvalid, violation.summary())
        })?;
        let session_id = AgentSessionId::try_new(session).map_err(|error| {
            ContentError::new(ContentErrorCode::InvalidSession, error.to_string())
        })?;
        self.admit(skill, session, tick)?;
        let output = match self.tools.get(skill.tool_name()) {
            Some(tool) => {
                let context = ToolContext::new(&session_id, tick, None);
                tool.call(&input, &context)
            }
            None => {
                return Err(ContentError::new(
                    ContentErrorCode::ToolNotRegistered,
                    format!("{} is not registered", skill.tool_name()),
                ));
            }
        };
        let output = output.map_err(|error: ToolError| {
            ContentError::new(
                ContentErrorCode::ToolFailed,
                format!("{}: {}", error.code(), error.message()),
            )
        })?;
        validate_output(skill, &output.text)
    }
}

impl fmt::Debug for ContentRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ContentRuntime")
            .field("tools", &self.tools.len())
            .field("capabilities", &self.capabilities.len())
            .field("audit", &self.audit.len())
            .finish()
    }
}
