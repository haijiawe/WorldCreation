//! The four content skills: generation, continuity, research and the frontend tool belt.
//!
//! # What a "skill" is here
//!
//! A skill is not a prompt. It is a *tool* — an entry in the [`ToolRegistry`] with a frozen
//! [`ToolSpec`], a JSON Schema for its arguments, a capability declaration, and output that is
//! structurally checked before anything downstream may use it. That is the same shape
//! `docs/06-feature-matrix.md` describes for CAP-092, and it is what makes three properties
//! machine-testable instead of aspirational:
//!
//! * **Tool permission** — [`ContentRuntime::admit`] asks [`CapabilityRegistry::adjudicate`] about
//!   every request the skill declares and appends one [`CapabilityAuditLog`] event per verdict, so
//!   a refusal is a [`ContentError`] carrying the existing
//!   [`ManifestErrorCode::PermissionNotGranted`] and a record in the audit log. The refusal is not
//!   a new vocabulary: reusing the manifest code means the plugin path and the skill path report
//!   the same thing to the user.
//! * **Source attribution** — [`Sourced`] is text plus its [`Source`]s, and
//!   [`Sourced::is_unsourced`] is the check the caller runs before showing a claim. A skill that
//!   cannot name a source says so; nothing here invents one.
//! * **Bad output** — [`validate_output`] refuses malformed, over-long, control-laden or
//!   active-markup output with a closed [`ContentErrorCode`], and never panics: a tool returning
//!   garbage is a tool error, not a crash.
//!
//! # Why the tools do so little
//!
//! There is no model call here (`agent-runtime` never calls `model_client`; see the crate docs) and
//! no network (`io_free: true`). So `content_generation` is a deterministic placeholder, and
//! `research_assistant` relays the sources its caller collected instead of fetching them. The
//! *contract*, the capability gate, the audit and the output validation are complete; the model and
//! the fetch are the layer above. That is a deliberate, documented gap — see
//! `jobs/JOB-0028-import-session-and-content/verification.md`.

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

/// The host `research_assistant` declares a need for.
///
/// A declaration must name a concrete host, not "the network"; `example.com` makes clear that
/// nothing is fetched in this slice and that a real deployment has to replace the declaration.
pub const RESEARCH_HOST: &str = "research.example.com";

/// Largest accepted text field in a skill output, in bytes.
///
/// Matches [`crate::untrusted::MAX_STRING_BYTES`]: output that would be rejected as untrusted input
/// on the way back in must not be produced on the way out.
pub const MAX_CONTENT_TEXT_BYTES: usize = 8 * 1024;

/// Largest raw output JSON a skill may return, in bytes.
pub const MAX_CONTENT_OUTPUT_BYTES: usize = 16 * 1024;

/// Most sources one [`Sourced`] may carry.
pub const MAX_SOURCES: usize = 8;

/// Largest accepted `origin` string, in bytes.
pub const MAX_SOURCE_ORIGIN_BYTES: usize = 256;

/// Most conflicts a continuity report keeps.
pub const MAX_CONFLICTS: usize = 32;

/// Largest `existing` / `incoming` text handed to [`check_continuity`], in bytes.
pub const MAX_CONTINUITY_TEXT_BYTES: usize = 8 * 1024;

/// Longest speaker name [`check_continuity`] treats as a name, in characters.
pub const MAX_SPEAKER_CHARS: usize = 16;

/// Confidence is expressed in basis points, so `10_000` is certainty.
pub const CONFIDENCE_FULL_BASIS_POINTS: u16 = 10_000;

/// Markup that makes an output *active* rather than merely formatted.
///
/// The list is the ban, not a parser: `<section>` is fine, `<script>` is not, whichever skill
/// produced it. `frontend_tools` therefore emits static HTML and nothing else.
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

/// The four skills CAP-092 names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentSkill {
    /// Draft prose from a prompt.
    ContentGeneration,
    /// Compare a new passage against the established text.
    ContinuityCheck,
    /// Answer with sources instead of from memory.
    ResearchAssistant,
    /// Build a UI fragment for the studio.
    FrontendTools,
}

impl ContentSkill {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 4] = [
        Self::ContentGeneration,
        Self::ContinuityCheck,
        Self::ResearchAssistant,
        Self::FrontendTools,
    ];

    /// The registered tool name, which is also the audit `tool` field.
    #[must_use]
    pub const fn tool_name(self) -> &'static str {
        match self {
            Self::ContentGeneration => "content_generation",
            Self::ContinuityCheck => "continuity_check",
            Self::ResearchAssistant => "research_assistant",
            Self::FrontendTools => "frontend_tools",
        }
    }

    /// The stable name used in reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.tool_name()
    }

    /// Look a skill up by tool name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|skill| skill.tool_name() == name)
    }

    /// The output fields this skill must return.
    #[must_use]
    pub const fn required_fields(self) -> &'static [&'static str] {
        match self {
            Self::ContentGeneration | Self::ResearchAssistant => &["text", "sources"],
            Self::ContinuityCheck => &["text", "conflicts"],
            Self::FrontendTools => &["text", "html"],
        }
    }

    /// What this skill declares it needs.
    ///
    /// Every skill declares at least one request, which is what makes "one audit event per
    /// adjudication" a property rather than a coincidence: a tool that declares nothing is audited
    /// nowhere.
    ///
    /// # Errors
    ///
    /// [`ContentErrorCode::InvalidCapabilityDeclaration`] if a constant declaration stops being
    /// valid (a test asserts it does not).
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

/// Closed set of content-skill failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentErrorCode {
    /// A declared capability is not in the grant. Reuses
    /// [`ManifestErrorCode::PermissionNotGranted`] through [`ContentError::manifest_code`].
    PermissionNotGranted,
    /// A skill tool could not be registered.
    ToolRegistrationFailed,
    /// A capability declaration constant became invalid.
    InvalidCapabilityDeclaration,
    /// The arguments were not JSON.
    InputNotJson,
    /// The arguments did not match the tool's schema.
    InputSchemaInvalid,
    /// The arguments were structurally valid but over a size bound.
    InputTooLong,
    /// The session id was not usable.
    InvalidSession,
    /// The tool is not in the registry (a programming error, reported instead of panicking).
    ToolNotRegistered,
    /// The tool ran and failed.
    ToolFailed,
    /// The output is larger than [`MAX_CONTENT_OUTPUT_BYTES`].
    OutputTooLong,
    /// The output is not JSON.
    OutputNotJson,
    /// The output is JSON but not an object.
    OutputNotObject,
    /// A required output field is missing.
    OutputMissingField,
    /// A field has the wrong JSON type.
    OutputWrongType,
    /// A string field is over its size bound.
    OutputFieldTooLong,
    /// A required text field is empty.
    EmptyText,
    /// More than [`MAX_SOURCES`] sources.
    TooManySources,
    /// More than [`MAX_CONFLICTS`] conflicts.
    TooManyConflicts,
    /// A confidence value outside `0..=10000` basis points.
    MalformedConfidence,
    /// The output contains active markup (see [`ACTIVE_MARKUP`]).
    ForbiddenMarkup,
    /// The output text contains a control character.
    ControlCharacter,
    /// A claim was produced without a source.
    UnsourcedAssertion,
}

impl ContentErrorCode {
    /// Every variant, in declaration order.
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

    /// The stable lowercase name stored in reports and shown in the UI.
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

/// One content-skill failure: a closed code, a bounded detail, and — for a permission refusal — the
/// existing manifest code so both gates speak the same language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentError {
    code: ContentErrorCode,
    detail: String,
}

impl ContentError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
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

    /// A permission refusal, which always maps to [`ManifestErrorCode::PermissionNotGranted`].
    #[must_use]
    pub fn permission(detail: impl Into<String>) -> Self {
        Self::new(ContentErrorCode::PermissionNotGranted, detail)
    }

    /// The code.
    #[must_use]
    pub const fn code(&self) -> ContentErrorCode {
        self.code
    }

    /// The detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The manifest code this failure reuses, when it is a permission refusal.
    ///
    /// Reusing the existing closed set instead of inventing a parallel one is the point: a model
    /// asking for a capability it does not have is the same event whether it arrived through a
    /// plugin manifest or through a content skill.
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

/// A confidence expressed in basis points.
///
/// An integer, not an `f64`: a source's confidence ends up in a trace, an audit record and a test
/// assertion, and all three want a value that compares exactly. `10_000` is certainty, `0` is "the
/// origin is known but it asserts nothing".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Confidence(u16);

impl Confidence {
    /// Certainty.
    pub const FULL: Self = Self(CONFIDENCE_FULL_BASIS_POINTS);

    /// Nothing.
    pub const NONE: Self = Self(0);

    /// Build a confidence from basis points.
    ///
    /// # Errors
    ///
    /// [`ContentErrorCode::MalformedConfidence`] above [`CONFIDENCE_FULL_BASIS_POINTS`].
    pub fn from_basis_points(basis_points: u16) -> Result<Self, ContentError> {
        if basis_points > CONFIDENCE_FULL_BASIS_POINTS {
            return Err(ContentError::new(
                ContentErrorCode::MalformedConfidence,
                format!("{basis_points} basis points is over {CONFIDENCE_FULL_BASIS_POINTS}"),
            ));
        }
        Ok(Self(basis_points))
    }

    /// The basis points.
    #[must_use]
    pub const fn as_basis_points(self) -> u16 {
        self.0
    }

    /// The confidence as a percentage, truncated.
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

/// Where one piece of a claim came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Source {
    /// The origin: a tool name, a document id, a chapter reference. Never empty.
    pub origin: String,
    /// How much the origin supports the claim.
    pub confidence: Confidence,
}

impl Source {
    /// Build a source.
    ///
    /// # Errors
    ///
    /// * [`ContentErrorCode::EmptyText`] when `origin` is empty or only whitespace;
    /// * [`ContentErrorCode::OutputFieldTooLong`] past [`MAX_SOURCE_ORIGIN_BYTES`];
    /// * [`ContentErrorCode::ControlCharacter`] when the origin carries one.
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

/// Text plus the sources that support it: the unit that carries source attribution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sourced {
    /// The text.
    pub text: String,
    /// The sources. Empty means the text asserts something without support.
    pub sources: Vec<Source>,
}

impl Sourced {
    /// Build a sourced text.
    #[must_use]
    pub fn new(text: impl Into<String>, sources: Vec<Source>) -> Self {
        Self {
            text: text.into(),
            sources,
        }
    }

    /// Whether this text asserts something without a source.
    #[must_use]
    pub fn is_unsourced(&self) -> bool {
        self.sources.is_empty()
    }

    /// The highest confidence among the sources, if there is one.
    #[must_use]
    pub fn strongest_confidence(&self) -> Option<Confidence> {
        self.sources.iter().map(|source| source.confidence).max()
    }
}

/// The indexes of `items` that carry no source, in order.
///
/// This is the detection the "no unsourced assertion" rule needs: it names *which* claims are
/// unsupported so the caller can refuse or mark them, instead of a boolean that says only "some".
#[must_use]
pub fn unsourced_indexes(items: &[Sourced]) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.is_unsourced())
        .map(|(index, _)| index)
        .collect()
}

/// Fail if any item in `items` is unsourced.
///
/// # Errors
///
/// [`ContentErrorCode::UnsourcedAssertion`] naming the first unsourced index.
pub fn require_sources(items: &[Sourced]) -> Result<(), ContentError> {
    match unsourced_indexes(items).first() {
        Some(index) => Err(ContentError::new(
            ContentErrorCode::UnsourcedAssertion,
            format!("item {index} has no source"),
        )),
        None => Ok(()),
    }
}

/// Output that passed [`validate_output`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedOutput {
    /// Which skill produced it.
    pub skill: ContentSkill,
    /// The required text field.
    pub text: String,
    /// The declared sources (`sources` for generation, research and frontend; empty otherwise).
    pub sources: Vec<Source>,
    /// How many conflicts a continuity report listed.
    pub conflict_count: usize,
    /// Whether the output named no source at all.
    pub unsourced: bool,
}

impl ValidatedOutput {
    /// Whether the output asserted something without a source.
    #[must_use]
    pub fn is_unsourced(&self) -> bool {
        self.unsourced
    }
}

/// Validate the structure of a skill's output.
///
/// "Bad output" here means a shape a consumer cannot trust: not JSON, not an object, a missing
/// field, a wrong type, a value over its bound, a control character, or active markup. Each failure
/// is a closed [`ContentErrorCode`]; none of them panics, and none of them echoes the offending
/// value back (the detail names the field or the token, not the payload).
///
/// # Errors
///
/// The codes above.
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

/// Read a required string field and enforce its byte bound.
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

/// Parse and bound a `sources` array.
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

/// Parse and bound a `conflicts` array, returning how many it held.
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

/// Collect every string in `value`, in a deterministic pre-order.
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

/// The first [`ACTIVE_MARKUP`] token `text` contains, case-insensitively.
fn first_markup(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    ACTIVE_MARKUP
        .into_iter()
        .find(|token| lower.contains(token))
}

/// Whether `character` is a control character a transcript must not carry (tab/newline/CR excepted).
fn is_forbidden_control(character: char) -> bool {
    character.is_control() && !matches!(character, '\t' | '\n' | '\r')
}

/// What kind of continuity problem was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ConflictKind {
    /// A person is named two ways (`李明` in one passage, `李铭` in the other).
    PersonNameVariant,
    /// The new passage is set before the established text already reached.
    TimelineRegression,
}

impl ConflictKind {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 2] = [Self::PersonNameVariant, Self::TimelineRegression];

    /// The stable lowercase name.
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

/// One continuity conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// What kind of problem this is.
    pub kind: ConflictKind,
    /// A short, deterministic description (`existing=李明 incoming=李铭`).
    pub detail: String,
}

impl fmt::Display for Conflict {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.kind.as_str(), self.detail)
    }
}

/// The conflicts found between an established text and a new passage.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContinuityReport {
    conflicts: Vec<Conflict>,
}

impl ContinuityReport {
    /// The conflicts, in a deterministic order (names first, then the timeline).
    #[must_use]
    pub fn conflicts(&self) -> &[Conflict] {
        &self.conflicts
    }

    /// How many conflicts.
    #[must_use]
    pub fn len(&self) -> usize {
        self.conflicts.len()
    }

    /// Whether there are no conflicts.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// Whether the new passage is consistent with the established text.
    #[must_use]
    pub fn is_consistent(&self) -> bool {
        self.conflicts.is_empty()
    }

    /// The kinds present, in first-seen order.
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

/// Compare a new passage against the established text.
///
/// The check is a deterministic, documented *subset* of continuity, not a model judgement:
///
/// * speakers are the left side of `Name: text` / `Name：text` lines (a name has no whitespace, at
///   most [`MAX_SPEAKER_CHARS`] characters, and starts with an uppercase letter or a non-ASCII
///   character — so `https://…` is not a speaker);
/// * two names conflict when they are the same length with exactly one character differing, or
///   when one is a strict prefix of the other differing by at most two characters;
/// * `第N天` markers give a timeline, and an incoming maximum day below the established maximum is
///   a regression.
///
/// Running it twice on the same inputs produces the same report, in the same order.
///
/// # Errors
///
/// [`ContentErrorCode::InputTooLong`] when either text is over [`MAX_CONTINUITY_TEXT_BYTES`].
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

/// The speaker names in `text`, sorted.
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

/// The speaker of one `Name: text` line, if the left side looks like a name.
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

/// Whether two names are the same person spelled differently.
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

/// The largest `第N天` day marker in `text`.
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

/// Escape the five characters that could end an attribute or start a tag.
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

/// Schema of `content_generation`.
pub static CONTENT_GENERATION_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "prompt": { "type": "string", "minLength": 1, "maxLength": 4096 },
    "style": { "type": "string", "maxLength": 64 }
  },
  "required": ["prompt"],
  "additionalProperties": false
}"#;

/// Spec of `content_generation`.
pub static CONTENT_GENERATION_SPEC: ToolSpec = ToolSpec {
    name: "content_generation",
    description: "Draft prose from a prompt; returns text plus its sources.",
    requires_approval: false,
    writes_world: false,
    schema_json: CONTENT_GENERATION_SCHEMA,
};

/// Schema of `continuity_check`.
pub static CONTINUITY_CHECK_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "existing": { "type": "string", "minLength": 1, "maxLength": 8192 },
    "incoming": { "type": "string", "minLength": 1, "maxLength": 8192 }
  },
  "required": ["existing", "incoming"],
  "additionalProperties": false
}"#;

/// Spec of `continuity_check`.
pub static CONTINUITY_CHECK_SPEC: ToolSpec = ToolSpec {
    name: "continuity_check",
    description: "Compare a new passage against the established text; returns conflicts.",
    requires_approval: false,
    writes_world: false,
    schema_json: CONTINUITY_CHECK_SCHEMA,
};

/// Schema of `research_assistant`.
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

/// Spec of `research_assistant`.
pub static RESEARCH_ASSISTANT_SPEC: ToolSpec = ToolSpec {
    name: "research_assistant",
    description: "Answer a research question with the sources the caller collected.",
    requires_approval: false,
    writes_world: false,
    schema_json: RESEARCH_ASSISTANT_SCHEMA,
};

/// Schema of `frontend_tools`.
pub static FRONTEND_TOOLS_SCHEMA: &str = r#"{
  "type": "object",
  "properties": {
    "component": { "type": "string", "minLength": 1, "maxLength": 64 }
  },
  "required": ["component"],
  "additionalProperties": false
}"#;

/// Spec of `frontend_tools`.
pub static FRONTEND_TOOLS_SPEC: ToolSpec = ToolSpec {
    name: "frontend_tools",
    description: "Render one studio panel fragment as static HTML.",
    requires_approval: false,
    writes_world: false,
    schema_json: FRONTEND_TOOLS_SCHEMA,
};

/// Deterministic stand-in for a model-backed draft.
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
        // No model is reachable from this crate, so the draft is an explicit, labelled echo. The
        // shape is what the rest of the pipeline consumes; the text is what a later slice replaces.
        let body = json!({
            "text": format!("[{style}] {prompt}"),
            "sources": [],
        });
        Ok(ToolOutput::new(body.to_string()))
    }
}

/// Runs [`check_continuity`] and reports it as tool output.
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

/// Relays the sources the caller collected; fetching them is the missing layer.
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

/// Emits one static HTML fragment.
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

/// The four CAP-092 tools, ready to register.
fn content_tools() -> Vec<Box<dyn AgentTool>> {
    vec![
        Box::new(ContentGenerationTool),
        Box::new(ContinuityCheckTool),
        Box::new(ResearchAssistantTool),
        Box::new(FrontendToolsTool),
    ]
}

/// The content skills wired to the registry, the capability gate and the audit log.
///
/// This is the object a host uses: it owns the [`ToolRegistry`] (so schema validation is the
/// registry's, not a parallel copy), the [`CapabilityRegistry`] (so a refusal is adjudicated, not
/// guessed) and the [`CapabilityAuditLog`] (so every adjudication leaves a record).
pub struct ContentRuntime {
    tools: ToolRegistry,
    capabilities: CapabilityRegistry,
    audit: CapabilityAuditLog,
}

impl ContentRuntime {
    /// Register the four tools and declare their capabilities against `grant`.
    ///
    /// # Errors
    ///
    /// * [`ContentErrorCode::ToolRegistrationFailed`] if a static spec stops being registrable;
    /// * [`ContentErrorCode::InvalidCapabilityDeclaration`] if a declaration stops being valid.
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

    /// The registry holding the four skills.
    #[must_use]
    pub fn tools(&self) -> &ToolRegistry {
        &self.tools
    }

    /// The capability registry the skills are adjudicated against.
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.capabilities
    }

    /// The audit log: one event per adjudicated request.
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// Replace the grant. Declarations are kept, so the next adjudication reports what the new
    /// grant refuses.
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.capabilities.set_grant(grant);
    }

    /// Adjudicate `skill` and record every verdict.
    ///
    /// This is the permission gate on its own, without running the tool: a host can ask "may I?"
    /// before building arguments, and the audit log is identical either way.
    ///
    /// # Errors
    ///
    /// [`ContentErrorCode::PermissionNotGranted`] on the first refused request, whose detail names
    /// the capability and its deny code.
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

    /// Parse, schema-check, adjudicate, run and validate one skill call.
    ///
    /// The order is the runtime's gate order reduced to what a content skill needs: a call is
    /// validated before it is adjudicated (so a malformed request is never audited as if it were a
    /// permission attempt), adjudicated before it runs, and its output validated before it is
    /// returned.
    ///
    /// # Errors
    ///
    /// The [`ContentErrorCode`] of whichever step refused.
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
