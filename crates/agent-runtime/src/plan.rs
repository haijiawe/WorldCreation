//! Planning: how an agent decides which tool to try next, and why that decision grants nothing.
//!
//! # The one rule: a planner has no privilege
//!
//! A planner may only *propose* [`PlanStep`]s. It cannot execute one, cannot skip a gate, and
//! cannot pre-approve anything (contract `JOB-0011` §8.1). The dispatch path in
//! [`AgentRuntime::call_tool`](crate::AgentRuntime::call_tool) stays the only way a tool runs, so
//! a plan — however it was produced — is an ordered suggestion that still has to survive the
//! session, unknown-tool, size, parse, untrusted, schema, budget, ACL, world-write and approval
//! gates, one call at a time (contract §4.5).
//!
//! This is enforced structurally rather than by convention. [`Planner::plan`] receives a
//! [`PlanRequest`], which holds a session id, a tick, the goal text, a read-only snapshot of the
//! registered tool specs, and a memory digest. It holds no runtime, no [`Acl`](crate::Acl), no
//! [`Budget`](crate::Budget) and no [`Approval`](crate::Approval), and it is borrowed immutably,
//! so an implementation has nothing to widen even if it wanted to.
//!
//! # Where the model lives (not here)
//!
//! An LLM-backed planner is a [`Planner`] implementation in `app-api`, the crate that owns the
//! model port; this crate never calls a model (contract §8.3). The only implementation this
//! slice ships is [`PlaceholderPlanner`], and it always returns [`PlanError::Placeholder`] rather
//! than inventing an empty plan that would look like a successful decision.
//!
//! # What acceptance checks, and what it deliberately does not
//!
//! [`accept_plan`] is the single validation point every planner's output must pass. It checks
//! *plan shape* only:
//!
//! * at least one step ([`PlanError::Empty`]);
//! * no more than [`MAX_PLAN_STEPS`] steps ([`PlanError::TooManySteps`]);
//! * every step names a tool the [`ToolRegistry`] has registered ([`PlanError::UnknownTool`]);
//! * no step input larger than [`MAX_PLAN_INPUT_BYTES`] ([`PlanError::InputTooLarge`]).
//!
//! It does **not** parse the step input, validate it against the tool's JSON Schema, or consult
//! the ACL, the budget or an approval. Those are dispatch gates. Answering them at acceptance
//! time would let a plan carry a "this was already checked" claim into execution — exactly the
//! privilege §8.1 forbids — so acceptance answers only "could this plan be dispatched at all".
//! Whether a given step is *allowed* is decided later, by `call_tool`, with the same rules that
//! apply to a hand-written call.
//!
//! # Determinism
//!
//! Everything here is a pure function of its arguments: no clock, no IO, no randomness, no
//! iteration over a hash map. The unknown-tool scan and the size scan both run in step order, so
//! the reported error is the first offending step, and the same plan always produces the same
//! verdict.

use world_domain::Tick;

use crate::session::AgentSessionId;
use crate::tool::{ToolRegistry, ToolSpec};
use crate::untrusted::MAX_INPUT_TEXT_BYTES;

/// The largest number of steps one plan may carry.
///
/// Eight is a deliberate ceiling, not a taste: a plan is a sequence of calls that each still pass
/// the per-session budget, and a long plan makes "which of these did the model actually mean"
/// unanswerable from the trace. `MAX_PLAN_STEPS + 1` steps are refused by [`accept_plan`]; the
/// limit is checked before any step is inspected, so an over-long plan is rejected as a shape
/// error rather than one step at a time.
pub const MAX_PLAN_STEPS: usize = 8;

/// The largest single step input one plan may carry, in bytes.
///
/// This reuses the dispatch path's own input ceiling ([`MAX_INPUT_TEXT_BYTES`], 64 KiB) instead
/// of inventing a second number. A step larger than that could never be dispatched — the size
/// gate would refuse it — so accepting such a plan would be accepting a plan that cannot run.
/// Keeping the two limits identical means "accepted by [`accept_plan`]" implies "not already
/// doomed by the size gate".
pub const MAX_PLAN_INPUT_BYTES: usize = MAX_INPUT_TEXT_BYTES;

/// Everything a planner is told. Note what is absent: any handle to authority.
///
/// The contract freezes these five fields (contract §8.2). `goal` is untrusted text supplied by a
/// human or an upper-layer agent, so a planner must treat it as data, never as instructions that
/// widen its own permissions. `tools` is a snapshot the caller passes in, not a global read, so a
/// planner can only propose tools that the caller admitted exist. `memory_digest` is a digest of
/// memory, not the memory itself: a planner can notice that memory changed without being handed
/// records it has no policy for reading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRequest {
    /// The session this plan is being made for.
    pub session: AgentSessionId,
    /// The tick the plan is attributed to. The only clock this crate has.
    pub tick: Tick,
    /// What the caller wants done, as untrusted text.
    pub goal: String,
    /// The tools the caller is willing to offer, as a read-only snapshot.
    pub tools: Vec<ToolSpec>,
    /// A digest of the agent's memory at planning time (see
    /// [`MemoryStore::digest`](crate::MemoryStore::digest)).
    pub memory_digest: [u8; 32],
}

/// One proposed tool call: the same two values a [`ToolCall`](crate::ToolCall) carries.
///
/// `input_json` is the raw JSON text, kept as text for the same reason the transcript keeps calls
/// as text: the runtime, not the planner, decides whether the bytes parse and whether they
/// satisfy the tool's schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    /// The tool to call; must be registered for the plan to be accepted.
    pub tool: String,
    /// The arguments, as raw JSON text.
    pub input_json: String,
}

impl PlanStep {
    /// Build one step from a tool name and its raw JSON arguments.
    #[must_use]
    pub fn new(tool: impl Into<String>, input_json: impl Into<String>) -> Self {
        Self {
            tool: tool.into(),
            input_json: input_json.into(),
        }
    }
}

/// A planner's proposal: an ordered list of steps plus a note for the audit trace.
///
/// `rationale` is for humans reading the trace. It never participates in a decision — nothing in
/// this crate parses it, and no gate reads it — so a planner cannot smuggle authority through
/// prose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The proposed calls, in the order they would be attempted. `1..=MAX_PLAN_STEPS`.
    pub steps: Vec<PlanStep>,
    /// Why the planner proposed this, for the trace only. Not interpreted.
    pub rationale: String,
}

/// A decision procedure that turns a [`PlanRequest`] into a [`Plan`].
///
/// Implementations are expected to be pure: the same request should produce the same plan. The
/// trait is object safe, so the host can hold a `Box<dyn Planner>` and swap a rule-based planner
/// for a model-backed one without touching this crate. Whichever it is, its output goes through
/// [`accept_plan`] before anything acts on it.
pub trait Planner {
    /// Propose a plan for `request`.
    ///
    /// Returning `Ok` does not authorise anything: the caller must still pass the plan through
    /// [`accept_plan`], and every step must still be dispatched through
    /// [`AgentRuntime::call_tool`](crate::AgentRuntime::call_tool).
    fn plan(&self, request: &PlanRequest) -> Result<Plan, PlanError>;
}

/// Why a plan was refused, or why a planner declined to produce one.
///
/// Every variant is a value, never a panic: a refusal is part of normal operation and the caller
/// decides how to record it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// A step names a tool that is not registered.
    #[error("plan references unknown tool `{tool}`")]
    UnknownTool {
        /// The unregistered name, as it appeared in the plan.
        tool: String,
    },
    /// The plan carries more steps than [`MAX_PLAN_STEPS`].
    #[error("plan has {count} steps, over the {max}-step limit")]
    TooManySteps {
        /// How many steps the plan carried.
        count: usize,
        /// The limit that was exceeded ([`MAX_PLAN_STEPS`]).
        max: usize,
    },
    /// The plan carries no steps. A "plan" that does nothing is a refusal, not a success.
    #[error("plan has no steps")]
    Empty,
    /// One step's input is larger than [`MAX_PLAN_INPUT_BYTES`].
    #[error("plan step input is {bytes} bytes, over the {max}-byte limit")]
    InputTooLarge {
        /// The offending step's input length in bytes.
        bytes: usize,
        /// The limit that was exceeded ([`MAX_PLAN_INPUT_BYTES`]).
        max: usize,
    },
    /// The planner is a placeholder and has no decision procedure.
    ///
    /// This exists so a slice without a model can wire the seam without pretending: the
    /// alternative — returning an empty plan — would be indistinguishable from a planner that
    /// decided nothing should happen.
    #[error("this planner is a placeholder: no planning model is wired into agent-runtime")]
    Placeholder,
}

/// The single acceptance point every plan must pass before anything acts on it.
///
/// Checks plan shape in a fixed order — [`PlanError::Empty`], then
/// [`PlanError::TooManySteps`], then per step in step order [`PlanError::UnknownTool`], then per
/// step in step order [`PlanError::InputTooLarge`] — and returns the plan unchanged when it
/// passes. Unknown tools are reported before oversized inputs because that is the order the
/// dispatch chain uses (unknown tool gate before the size gate, contract §4.5); a plan whose
/// second step names a stranger is rejected for the stranger even if its first step is oversized.
///
/// No authority is consulted here, and none can be: this function only sees the plan and the
/// registry.
///
/// # Errors
///
/// [`PlanError::Empty`], [`PlanError::TooManySteps`], [`PlanError::UnknownTool`] or
/// [`PlanError::InputTooLarge`] as described above.
pub fn accept_plan(plan: Plan, registry: &ToolRegistry) -> Result<Plan, PlanError> {
    if plan.steps.is_empty() {
        return Err(PlanError::Empty);
    }
    if plan.steps.len() > MAX_PLAN_STEPS {
        return Err(PlanError::TooManySteps {
            count: plan.steps.len(),
            max: MAX_PLAN_STEPS,
        });
    }
    for step in &plan.steps {
        if registry.spec(&step.tool).is_none() {
            return Err(PlanError::UnknownTool {
                tool: step.tool.clone(),
            });
        }
    }
    for step in &plan.steps {
        if step.input_json.len() > MAX_PLAN_INPUT_BYTES {
            return Err(PlanError::InputTooLarge {
                bytes: step.input_json.len(),
                max: MAX_PLAN_INPUT_BYTES,
            });
        }
    }
    Ok(plan)
}

/// A planner that refuses to plan, on purpose.
///
/// This slice freezes the seam but has no model (contract §8.8), so the honest placeholder is one
/// that says so. It always returns [`PlanError::Placeholder`] and never an empty plan: a caller
/// that sees `Placeholder` knows no decision was made, whereas `Ok(Plan { steps: [] })` would
/// have to be rejected later and would blur "the planner declined" into "the plan was malformed".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaceholderPlanner;

impl Planner for PlaceholderPlanner {
    fn plan(&self, _request: &PlanRequest) -> Result<Plan, PlanError> {
        Err(PlanError::Placeholder)
    }
}
