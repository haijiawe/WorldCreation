//! Scripted scenes: the data model, the closed validation gate and the deterministic executor for
//! CAP-091 (`剧本/场景编辑`, agent side).
//!
//! # What this module is
//!
//! A scene is authored data: who is in it, where it happens, what must already be true, the steps
//! in order, and how it ends. A [`SceneScript`] is several scenes plus the one the script starts
//! in, with jumps between them. [`SceneRuntime`] walks a script one step at a time under
//! [`SceneEvent`]s and never does anything by itself: it returns [`SceneEffect`]s that its caller
//! performs.
//!
//! # The one rule: this module decides, its caller acts
//!
//! `agent-runtime` is `io_free` (see `docs/dependency-rules.json`), so nothing here reads a file,
//! opens a socket, spawns a process, calls a model or renders text. That is not a gap to be filled
//! in later by smuggling a tiny write into this module — it is the boundary. The caller
//! (`app-api`) owns every act:
//!
//! * a [`SceneEffect::Speak`] is text to render, not a render;
//! * a [`SceneEffect::Act`] / [`SceneEffect::Move`] is a world change to *request*; the request
//!   still goes through [`crate::runtime::AgentRuntime`]'s ACL, approval and budget gates;
//! * a [`SceneEffect::Invoke`] is an external tool call, and [`SceneRuntime::step`] refuses to
//!   produce one unless [`SceneGate::admit`] adjudicated it first;
//! * a [`SceneEffect::Finish`] is an outcome to record, not a record.
//!
//! # Determinism
//!
//! [`advance`] is a pure function of `(script, state, event)`: no clock, no randomness, no
//! iteration over a hash map, and it never mutates its arguments. Two calls with the same inputs
//! return values that compare equal — including the tick, which is a count of *scene* steps and
//! not wall time. The two set-valued fields of [`SceneState`] are [`BTreeSet`]s precisely so that
//! serde writes them in one order forever.
//!
//! # Refusal before capability
//!
//! Like the rest of this crate, the module is complete about refusal first. Validation is a closed
//! gate with a closed error-code set ([`SceneErrorCode`], 32 codes, each with a stable spelling),
//! and it runs before anything can be executed: [`SceneRuntime::new`] validates the whole script,
//! [`advance`] re-checks the state it is handed, and a shape that is not a scene never reaches a
//! single effect. Text is checked with the detector this crate already has —
//! [`crate::importer::scan`], whose [`crate::importer::ImportFinding::is_hard`] findings (control
//! characters, bidi overrides, script injection, active `data:` URIs, made-up schemes) are refused
//! here too — so a scene cannot carry a payload the importer would already reject.
//!
//! # Deliberate gaps (recorded, not hidden)
//!
//! * **No persistence.** Reading and writing a script as a file or a row belongs to `app-api`.
//!   This module only freezes the serde shape ([`Scene`], [`SceneStep`], [`SceneScript`],
//!   [`SceneState`]) so that whoever persists it gets the same bytes twice.
//! * **No rendering.** A [`SceneEffect::Speak`] carries the line; deciding how a line looks is the
//!   UI's job.
//! * **No approval gate.** Approval is [`crate::approval::Approval`], enforced by
//!   [`crate::runtime::AgentRuntime`] when an `Act` becomes a real tool call. Duplicating it here
//!   would create a second, weaker copy of the same rule.
//! * **A `Choice` step is a pause, not an effect.** When [`advance`] lands on it the state points
//!   at the step; the caller renders `prompt` from the state and answers with
//!   [`SceneEvent::Choose`]. Effects are for acts, and asking is not an act.
//!
//! [`BTreeSet`]: std::collections::BTreeSet

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, EntityKind, Tick};

use crate::capability::{CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet};
use crate::importer::{ImportFinding, scan};
use crate::plugin::ManifestErrorCode;

/// Most scenes one script may hold.
pub const MAX_SCENES: usize = 32;

/// Most steps one scene may hold.
pub const MAX_SCENE_STEPS: usize = 64;

/// Most participants one scene may name.
pub const MAX_SCENE_PARTICIPANTS: usize = 16;

/// Most options one `Choice` step may offer.
pub const MAX_SCENE_CHOICES: usize = 8;

/// Most preconditions one scene may declare.
pub const MAX_SCENE_PRECONDITIONS: usize = 8;

/// Longest scene or flag identifier, in bytes.
pub const MAX_SCENE_ID_BYTES: usize = 64;

/// Longest scene title or choice label, in bytes.
pub const MAX_SCENE_TITLE_BYTES: usize = 200;

/// Longest line, action, prompt or purpose, in bytes.
pub const MAX_SCENE_TEXT_BYTES: usize = 2_048;

/// Longest a single `Wait` step may pause for, in ticks.
pub const MAX_SCENE_WAIT_TICKS: u64 = 10_000;

/// A validated scene identifier.
///
/// Alphabet: `[a-z0-9][a-z0-9_-]*`, 1 to [`MAX_SCENE_ID_BYTES`] bytes. There is no unchecked
/// constructor, and deserialisation runs the same check (`try_from`), so *every* `SceneId` value
/// that exists is valid — the validation gate never has to re-check an id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SceneId(String);

impl SceneId {
    /// Validate and wrap a scene id.
    ///
    /// # Errors
    ///
    /// [`SceneErrorCode::InvalidId`] when the text is empty, longer than [`MAX_SCENE_ID_BYTES`],
    /// or carries a byte outside the alphabet.
    pub fn new(raw: impl Into<String>) -> Result<Self, SceneError> {
        check_identifier("scene id", raw.into()).map(Self)
    }

    /// The id as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SceneId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for SceneId {
    type Error = SceneError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<SceneId> for String {
    fn from(id: SceneId) -> Self {
        id.0
    }
}

/// A validated flag identifier, used by [`SceneCondition`] and [`SceneChoice`].
///
/// Same alphabet and limits as [`SceneId`]; the two are distinct types so a flag can never be
/// passed where a scene is expected.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FlagId(String);

impl FlagId {
    /// Validate and wrap a flag id.
    ///
    /// # Errors
    ///
    /// [`SceneErrorCode::InvalidId`] under the same conditions as [`SceneId::new`].
    pub fn new(raw: impl Into<String>) -> Result<Self, SceneError> {
        check_identifier("flag id", raw.into()).map(Self)
    }

    /// The flag as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FlagId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for FlagId {
    type Error = SceneError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<FlagId> for String {
    fn from(id: FlagId) -> Self {
        id.0
    }
}

/// Validate one identifier's alphabet and length.
fn check_identifier(kind: &str, raw: String) -> Result<String, SceneError> {
    if raw.is_empty() {
        return Err(SceneError::new(
            SceneErrorCode::InvalidId,
            format!("{kind} is empty"),
        ));
    }
    if raw.len() > MAX_SCENE_ID_BYTES {
        return Err(SceneError::new(
            SceneErrorCode::InvalidId,
            format!("{kind} is {} bytes, limit {MAX_SCENE_ID_BYTES}", raw.len()),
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
        return Err(SceneError::new(
            SceneErrorCode::InvalidId,
            format!("{kind} carries a byte outside [a-z0-9][a-z0-9_-]*"),
        ));
    }
    Ok(raw)
}

/// How a scene ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneOutcome {
    /// The scripted ending was reached.
    Success,
    /// The scripted ending was reached and it is a failure ending.
    Failure,
    /// The scene was cut short by an [`SceneEvent::Interrupt`].
    Interrupted,
}

impl SceneOutcome {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 3] = [Self::Success, Self::Failure, Self::Interrupted];

    /// The stable lowercase name stored in state and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Interrupted => "interrupted",
        }
    }
}

impl fmt::Display for SceneOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why a running scene was cut short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneInterrupt {
    /// The player, owner or host cancelled the scene.
    Cancelled,
    /// The scene ran out of the time its caller allowed.
    TimedOut,
    /// The external tool the scene needed was refused, so the scene could not continue.
    ToolDenied,
}

impl SceneInterrupt {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 3] = [Self::Cancelled, Self::TimedOut, Self::ToolDenied];

    /// The stable lowercase name recorded with the interruption.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "scene_cancelled",
            Self::TimedOut => "scene_timed_out",
            Self::ToolDenied => "scene_tool_denied",
        }
    }
}

impl fmt::Display for SceneInterrupt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why a scene reached a finished state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneFinishReason {
    /// The script's own ending was reached.
    Authored,
    /// An interrupt ended the scene early.
    Interrupted(SceneInterrupt),
}

impl SceneFinishReason {
    /// The stable lowercase name recorded with the finish.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Authored => "authored",
            Self::Interrupted(_) => "interrupted",
        }
    }
}

impl fmt::Display for SceneFinishReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Where a scene state stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneStatus {
    /// The scene has more steps to run.
    Running,
    /// The scene is over; the state will refuse every further event.
    Finished {
        /// How it ended.
        outcome: SceneOutcome,
        /// What ended it.
        reason: SceneFinishReason,
    },
}

impl SceneStatus {
    /// Whether the scene has more steps to run.
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// Whether the scene is over.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        !self.is_running()
    }

    /// The outcome, once the scene is over.
    #[must_use]
    pub fn outcome(&self) -> Option<SceneOutcome> {
        match self {
            Self::Running => None,
            Self::Finished { outcome, .. } => Some(*outcome),
        }
    }
}

/// A condition a branch or a precondition tests.
///
/// Every variant reads only [`SceneState`] — no clock, no world lookup, no randomness — so
/// [`Self::holds`] is a pure function of the state and two runs agree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneCondition {
    /// Always true. A branch on it is a jump.
    Always,
    /// True once `flag` was set by a choice.
    FlagSet {
        /// The flag to test.
        flag: FlagId,
    },
    /// True until `flag` was set by a choice.
    FlagClear {
        /// The flag to test.
        flag: FlagId,
    },
    /// True once the state has been inside `scene`.
    Visited {
        /// The scene to test.
        scene: SceneId,
    },
    /// True until the state has been inside `scene`.
    NotVisited {
        /// The scene to test.
        scene: SceneId,
    },
}

impl SceneCondition {
    /// Whether the condition holds for `state`.
    #[must_use]
    pub fn holds(&self, state: &SceneState) -> bool {
        match self {
            Self::Always => true,
            Self::FlagSet { flag } => state.flags.contains(flag),
            Self::FlagClear { flag } => !state.flags.contains(flag),
            Self::Visited { scene } => state.visited.contains(scene),
            Self::NotVisited { scene } => !state.visited.contains(scene),
        }
    }

    /// Every scene id the condition names, if any.
    fn scene_reference(&self) -> Option<&SceneId> {
        match self {
            Self::Visited { scene } | Self::NotVisited { scene } => Some(scene),
            Self::Always | Self::FlagSet { .. } | Self::FlagClear { .. } => None,
        }
    }
}

/// An external tool a scene step may ask for.
///
/// The names are the registry keys a host declares capabilities under, so a declaration made with
/// [`SceneGate::declare`] and an adjudication in [`SceneGate::admit`] cannot drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneTool {
    /// Generate a scene illustration.
    GenerateImage,
    /// Send a message about the scene.
    SendMessage,
    /// Synthesize a spoken line.
    SynthesizeSpeech,
}

impl SceneTool {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 3] = [
        Self::GenerateImage,
        Self::SendMessage,
        Self::SynthesizeSpeech,
    ];

    /// The registry key this tool declares and is adjudicated under.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GenerateImage => "scene.generate_image",
            Self::SendMessage => "scene.send_message",
            Self::SynthesizeSpeech => "scene.synthesize_speech",
        }
    }
}

impl fmt::Display for SceneTool {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One option a `Choice` step offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneChoice {
    /// What the chooser sees.
    pub label: String,
    /// The scene the script jumps to.
    pub target: SceneId,
    /// Flags this choice sets before the jump.
    pub sets: Vec<FlagId>,
}

/// One step of a scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneStep {
    /// Someone says a line.
    Speak {
        /// The being who speaks; must be a participant of the scene.
        speaker: EntityId,
        /// The line to render.
        line: String,
    },
    /// Someone performs a visible action.
    Act {
        /// The being who acts; must be a participant of the scene.
        actor: EntityId,
        /// The action to perform.
        action: String,
    },
    /// Someone moves to another place.
    Move {
        /// The being who moves; must be a participant of the scene.
        actor: EntityId,
        /// The place to move to; must be a settlement, region or location.
        to: EntityId,
    },
    /// The scene pauses for a number of ticks.
    Wait {
        /// How long to pause, in ticks.
        ticks: u64,
    },
    /// Jump when a condition holds; fall through to the next step otherwise.
    Branch {
        /// The condition to test.
        when: SceneCondition,
        /// The scene to jump to when it holds.
        target: SceneId,
    },
    /// Pause and offer options.
    Choice {
        /// The question to render.
        prompt: String,
        /// The options, in display order.
        options: Vec<SceneChoice>,
    },
    /// Ask for an external tool; the caller must clear it through the capability gate first.
    Invoke {
        /// The tool to invoke.
        tool: SceneTool,
        /// Why the scene needs it.
        purpose: String,
    },
    /// End the scene with an outcome.
    End {
        /// How the scene ends.
        outcome: SceneOutcome,
    },
}

/// One scene: who, where, what must already be true, and what happens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scene {
    /// The scene's stable id.
    pub id: SceneId,
    /// A human-readable title.
    pub title: String,
    /// The beings present. Every speaker and actor must appear here.
    pub participants: Vec<EntityId>,
    /// Where the scene happens, when it is somewhere fixed.
    pub location: Option<EntityId>,
    /// What must hold before the scene may be entered.
    pub preconditions: Vec<SceneCondition>,
    /// The steps, in order. The last one is always [`SceneStep::End`].
    pub steps: Vec<SceneStep>,
}

/// Several scenes plus the one to start in.
///
/// The jump graph is a DAG: [`accept_script`] refuses any cycle, including a scene that jumps to
/// itself. That is what makes "one event, one step, bounded" true without a runtime step counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneScript {
    /// The scenes, in authoring order.
    pub scenes: Vec<Scene>,
    /// The scene the script starts in.
    pub start: SceneId,
}

impl SceneScript {
    /// Build a script and validate it.
    ///
    /// # Errors
    ///
    /// Whatever [`accept_script`] reports.
    pub fn new(scenes: Vec<Scene>, start: SceneId) -> Result<Self, SceneError> {
        let script = Self { scenes, start };
        accept_script(&script)?;
        Ok(script)
    }

    /// The scene with `id`, if the script holds it.
    #[must_use]
    pub fn scene(&self, id: &SceneId) -> Option<&Scene> {
        self.scenes.iter().find(|scene| scene.id == *id)
    }

    /// How many scenes the script holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.scenes.len()
    }

    /// Whether the script holds no scenes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.scenes.is_empty()
    }
}

/// What happened to the scene, as seen by its caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneEvent {
    /// Run the next step.
    Advance,
    /// Answer a `Choice` step with option `option` (0-based, in display order).
    Choose {
        /// The index of the chosen option.
        option: usize,
    },
    /// Cut the scene short.
    Interrupt {
        /// Why it was cut short.
        reason: SceneInterrupt,
    },
}

/// Everything the executor needs to continue, and everything a caller needs to save.
///
/// Fields are public because this *is* the save file shape: a host may keep it in memory, in a
/// row or in a JSON document, and a restored value keeps working. `flags` and `visited` are
/// [`BTreeSet`]s so their serialised order is fixed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneState {
    /// The scene the state is in.
    pub scene: SceneId,
    /// The index of the next step to run.
    pub step: usize,
    /// Scene time: the number of steps taken so far, never wall time.
    pub tick: Tick,
    /// Whether the scene is still running.
    pub status: SceneStatus,
    /// Flags set by choices so far, in sorted order.
    pub flags: BTreeSet<FlagId>,
    /// Scenes entered so far, in sorted order.
    pub visited: BTreeSet<SceneId>,
}

impl SceneState {
    /// The state a script starts in.
    ///
    /// # Errors
    ///
    /// [`SceneErrorCode::UnknownStartScene`] when the start scene is missing, and
    /// [`SceneErrorCode::PreconditionUnsatisfied`] when the start scene's own preconditions do not
    /// hold against an empty state.
    pub fn start(script: &SceneScript) -> Result<Self, SceneError> {
        let Some(scene) = script.scene(&script.start) else {
            return Err(SceneError::new(
                SceneErrorCode::UnknownStartScene,
                format!("scene={} is not in the script", script.start.as_str()),
            ));
        };
        let mut state = Self {
            scene: script.start.clone(),
            step: 0,
            tick: Tick::ZERO,
            status: SceneStatus::Running,
            flags: BTreeSet::new(),
            visited: BTreeSet::new(),
        };
        for precondition in &scene.preconditions {
            if !precondition.holds(&state) {
                return Err(SceneError::new(
                    SceneErrorCode::PreconditionUnsatisfied,
                    format!(
                        "scene={} precondition unmet at start",
                        script.start.as_str()
                    ),
                ));
            }
        }
        state.visited.insert(script.start.clone());
        Ok(state)
    }

    /// Whether the scene is over.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.status.is_finished()
    }

    /// The outcome, once the scene is over.
    #[must_use]
    pub fn outcome(&self) -> Option<SceneOutcome> {
        self.status.outcome()
    }
}

/// Something the scene asks its caller to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneEffect {
    /// Render this line.
    Speak {
        /// Who says it.
        speaker: EntityId,
        /// What is said.
        line: String,
    },
    /// Request this action.
    Act {
        /// Who acts.
        actor: EntityId,
        /// What to do.
        action: String,
    },
    /// Request this move.
    Move {
        /// Who moves.
        actor: EntityId,
        /// Where to.
        to: EntityId,
    },
    /// Wait this long.
    Wait {
        /// How long, in ticks.
        ticks: u64,
    },
    /// Ask for this external tool; the capability gate must clear it first.
    Invoke {
        /// The tool wanted.
        tool: SceneTool,
        /// Why it is wanted.
        purpose: String,
    },
    /// The script moved to another scene.
    Jump {
        /// The scene left.
        from: SceneId,
        /// The scene entered.
        to: SceneId,
    },
    /// The scene ended.
    Finish {
        /// How it ended.
        outcome: SceneOutcome,
        /// What ended it.
        reason: SceneFinishReason,
    },
}

/// One step's worth of progress: the state to keep and the effects to perform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneAdvance {
    /// The state after the step. Replace the old one with it.
    pub state: SceneState,
    /// What the caller must now do, in order. Empty for a plain fall-through and for a `Choice`
    /// step that was reached (a choice is a pause, not an act).
    pub effects: Vec<SceneEffect>,
}

/// The closed set of scene failures.
///
/// Every variant has a stable spelling ([`Self::as_str`]) and the same discipline as
/// [`crate::content::ContentErrorCode`]: a UI toggle, an audit filter and a test assertion can all
/// name the same failure, and nothing here is a free-text message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneErrorCode {
    /// A scene or flag id is empty, too long, or outside `[a-z0-9][a-z0-9_-]*`.
    InvalidId,
    /// A script holds no scenes.
    EmptyScript,
    /// A script holds more than [`MAX_SCENES`] scenes.
    TooManyScenes,
    /// Two scenes share an id.
    DuplicateScene,
    /// A script's start scene is not one of its scenes.
    UnknownStartScene,
    /// A scene holds no steps.
    EmptyScene,
    /// A scene holds more than [`MAX_SCENE_STEPS`] steps.
    TooManySteps,
    /// A scene's last step is not an ending.
    MissingEnding,
    /// A scene has an ending somewhere other than its last step.
    MisplacedEnding,
    /// A script tries to author the `Interrupted` outcome, which only an event may produce.
    AuthoredInterruption,
    /// A text field is empty or whitespace.
    EmptyText,
    /// A text field is longer than its limit.
    FieldTooLong,
    /// A text field carries a control character or a bidi override.
    ControlCharacter,
    /// A text field carries active markup or a suspicious URI shape.
    ForbiddenMarkup,
    /// A scene names more than [`MAX_SCENE_PARTICIPANTS`] participants.
    TooManyParticipants,
    /// A scene names the same participant twice.
    DuplicateParticipant,
    /// A participant is not a `being`.
    ParticipantNotBeing,
    /// A step names a being that is not one of the scene's participants.
    UnknownParticipant,
    /// A scene's location is not a settlement, region or location.
    InvalidLocation,
    /// A `Move` step's destination is not a settlement, region or location.
    MoveTargetNotLocation,
    /// A scene declares more than [`MAX_SCENE_PRECONDITIONS`] preconditions.
    TooManyConditions,
    /// A `Choice` step offers more than [`MAX_SCENE_CHOICES`] options.
    TooManyChoices,
    /// A `Choice` step offers no options.
    EmptyChoice,
    /// A `Wait` step pauses for zero ticks or more than [`MAX_SCENE_WAIT_TICKS`].
    InvalidWait,
    /// A conditional jump names a scene the script does not hold.
    UnknownJumpTarget,
    /// The script's jump graph has a cycle, including a scene that jumps to itself.
    CyclicScript,
    /// A state names a scene the script does not hold.
    UnknownScene,
    /// The scene is over, or its step index is past the last step.
    Exhausted,
    /// An event does not fit the step it was sent to.
    IllegalEvent,
    /// Scene time would overflow a [`Tick`].
    StepLimitReached,
    /// A scene was entered with one of its preconditions false.
    PreconditionUnsatisfied,
    /// An external tool the scene needs was refused, or was never declared.
    PermissionNotGranted,
}

impl SceneErrorCode {
    /// Every variant, in declaration order.
    pub const ALL: [Self; 32] = [
        Self::InvalidId,
        Self::EmptyScript,
        Self::TooManyScenes,
        Self::DuplicateScene,
        Self::UnknownStartScene,
        Self::EmptyScene,
        Self::TooManySteps,
        Self::MissingEnding,
        Self::MisplacedEnding,
        Self::AuthoredInterruption,
        Self::EmptyText,
        Self::FieldTooLong,
        Self::ControlCharacter,
        Self::ForbiddenMarkup,
        Self::TooManyParticipants,
        Self::DuplicateParticipant,
        Self::ParticipantNotBeing,
        Self::UnknownParticipant,
        Self::InvalidLocation,
        Self::MoveTargetNotLocation,
        Self::TooManyConditions,
        Self::TooManyChoices,
        Self::EmptyChoice,
        Self::InvalidWait,
        Self::UnknownJumpTarget,
        Self::CyclicScript,
        Self::UnknownScene,
        Self::Exhausted,
        Self::IllegalEvent,
        Self::StepLimitReached,
        Self::PreconditionUnsatisfied,
        Self::PermissionNotGranted,
    ];

    /// The stable lowercase name stored in reports and shown in the UI.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidId => "scene_invalid_id",
            Self::EmptyScript => "scene_empty_script",
            Self::TooManyScenes => "scene_too_many_scenes",
            Self::DuplicateScene => "scene_duplicate_scene",
            Self::UnknownStartScene => "scene_unknown_start",
            Self::EmptyScene => "scene_empty_scene",
            Self::TooManySteps => "scene_too_many_steps",
            Self::MissingEnding => "scene_missing_ending",
            Self::MisplacedEnding => "scene_misplaced_ending",
            Self::AuthoredInterruption => "scene_authored_interruption",
            Self::EmptyText => "scene_empty_text",
            Self::FieldTooLong => "scene_field_too_long",
            Self::ControlCharacter => "scene_control_character",
            Self::ForbiddenMarkup => "scene_forbidden_markup",
            Self::TooManyParticipants => "scene_too_many_participants",
            Self::DuplicateParticipant => "scene_duplicate_participant",
            Self::ParticipantNotBeing => "scene_participant_not_being",
            Self::UnknownParticipant => "scene_unknown_participant",
            Self::InvalidLocation => "scene_invalid_location",
            Self::MoveTargetNotLocation => "scene_move_target_not_location",
            Self::TooManyConditions => "scene_too_many_conditions",
            Self::TooManyChoices => "scene_too_many_choices",
            Self::EmptyChoice => "scene_empty_choice",
            Self::InvalidWait => "scene_invalid_wait",
            Self::UnknownJumpTarget => "scene_unknown_jump_target",
            Self::CyclicScript => "scene_cyclic_script",
            Self::UnknownScene => "scene_unknown_scene",
            Self::Exhausted => "scene_exhausted",
            Self::IllegalEvent => "scene_illegal_event",
            Self::StepLimitReached => "scene_step_limit_reached",
            Self::PreconditionUnsatisfied => "scene_precondition_unsatisfied",
            Self::PermissionNotGranted => "scene_permission_not_granted",
        }
    }
}

impl fmt::Display for SceneErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One scene failure: a closed code and a bounded detail.
///
/// The detail names the field, the token or the count — never the offending payload. Echoing a
/// payload into an error is how a bad-output check becomes a bad-output channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneError {
    code: SceneErrorCode,
    detail: String,
}

impl SceneError {
    /// Longest detail kept, in bytes.
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// Build an error, truncating the detail on a character boundary.
    #[must_use]
    pub fn new(code: SceneErrorCode, detail: impl Into<String>) -> Self {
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
        Self::new(SceneErrorCode::PermissionNotGranted, detail)
    }

    /// The code.
    #[must_use]
    pub const fn code(&self) -> SceneErrorCode {
        self.code
    }

    /// The detail.
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// The manifest code this failure reuses, when it is a permission refusal.
    ///
    /// Same reason as [`crate::content::ContentError::manifest_code`]: a capability that is
    /// refused is one event, whether it arrived through a plugin manifest, a content skill or a
    /// scene, so both gates must speak the same language.
    #[must_use]
    pub const fn manifest_code(&self) -> Option<ManifestErrorCode> {
        match self.code {
            SceneErrorCode::PermissionNotGranted => Some(ManifestErrorCode::PermissionNotGranted),
            _ => None,
        }
    }
}

impl fmt::Display for SceneError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}: {}", self.code.as_str(), self.detail)
    }
}

impl std::error::Error for SceneError {}

/// Whether `kind` is a place a scene may be set in or moved to.
fn is_place_kind(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Settlement | EntityKind::Region | EntityKind::Location
    )
}

/// Validate one text field: non-blank, bounded, and free of the crate's hard import findings.
fn check_text(place: &str, text: &str, limit: usize) -> Result<(), SceneError> {
    if text.trim().is_empty() {
        return Err(SceneError::new(
            SceneErrorCode::EmptyText,
            format!("{place} is empty"),
        ));
    }
    if text.len() > limit {
        return Err(SceneError::new(
            SceneErrorCode::FieldTooLong,
            format!("{place} is {} bytes, limit {limit}", text.len()),
        ));
    }
    let findings = scan(text);
    for (finding, count) in findings.findings() {
        if !finding.is_hard() {
            continue;
        }
        let code = match finding {
            ImportFinding::ControlCharacter | ImportFinding::BidiControl => {
                SceneErrorCode::ControlCharacter
            }
            _ => SceneErrorCode::ForbiddenMarkup,
        };
        return Err(SceneError::new(
            code,
            format!("{place} carries {} x{count}", finding.as_str()),
        ));
    }
    Ok(())
}

/// Require `being` to be one of `scene`'s participants.
fn require_participant(
    scene: &Scene,
    being: EntityId,
    place: &str,
    field: &str,
) -> Result<(), SceneError> {
    if scene.participants.contains(&being) {
        return Ok(());
    }
    Err(SceneError::new(
        SceneErrorCode::UnknownParticipant,
        format!(
            "{place} field={field} participant={} is not present",
            being.to_base32()
        ),
    ))
}

/// Validate one scene in isolation.
///
/// This is the per-scene half of [`accept_script`]: it checks the scene's own shape, its text and
/// its participant references, but not the script-level facts (jump targets, cycles), which a
/// scene on its own cannot know.
///
/// # Errors
///
/// The first [`SceneErrorCode`] the scene violates, in the order documented on
/// [`accept_script`].
pub fn accept_scene(scene: &Scene) -> Result<(), SceneError> {
    let id = scene.id.as_str();
    check_text(
        &format!("scene={id} field=title"),
        &scene.title,
        MAX_SCENE_TITLE_BYTES,
    )?;

    if scene.participants.len() > MAX_SCENE_PARTICIPANTS {
        return Err(SceneError::new(
            SceneErrorCode::TooManyParticipants,
            format!(
                "scene={id} field=participants has {}, limit {MAX_SCENE_PARTICIPANTS}",
                scene.participants.len()
            ),
        ));
    }
    let mut seen: Vec<EntityId> = Vec::with_capacity(scene.participants.len());
    for participant in &scene.participants {
        if seen.contains(participant) {
            return Err(SceneError::new(
                SceneErrorCode::DuplicateParticipant,
                format!(
                    "scene={id} field=participants duplicates {}",
                    participant.to_base32()
                ),
            ));
        }
        if participant.kind() != EntityKind::Being {
            return Err(SceneError::new(
                SceneErrorCode::ParticipantNotBeing,
                format!(
                    "scene={id} field=participants {} is kind={}",
                    participant.to_base32(),
                    participant.kind().as_str()
                ),
            ));
        }
        seen.push(*participant);
    }

    if let Some(location) = scene.location
        && !is_place_kind(location.kind())
    {
        return Err(SceneError::new(
            SceneErrorCode::InvalidLocation,
            format!(
                "scene={id} field=location {} is kind={}",
                location.to_base32(),
                location.kind().as_str()
            ),
        ));
    }

    if scene.preconditions.len() > MAX_SCENE_PRECONDITIONS {
        return Err(SceneError::new(
            SceneErrorCode::TooManyConditions,
            format!(
                "scene={id} field=preconditions has {}, limit {MAX_SCENE_PRECONDITIONS}",
                scene.preconditions.len()
            ),
        ));
    }

    if scene.steps.is_empty() {
        return Err(SceneError::new(
            SceneErrorCode::EmptyScene,
            format!("scene={id} field=steps is empty"),
        ));
    }
    if scene.steps.len() > MAX_SCENE_STEPS {
        return Err(SceneError::new(
            SceneErrorCode::TooManySteps,
            format!(
                "scene={id} field=steps has {}, limit {MAX_SCENE_STEPS}",
                scene.steps.len()
            ),
        ));
    }

    let last = scene.steps.len() - 1;
    for (index, step) in scene.steps.iter().enumerate() {
        let place = format!("scene={id} step={index}");
        match step {
            SceneStep::Speak { speaker, line } => {
                require_participant(scene, *speaker, &place, "speaker")?;
                check_text(&format!("{place} field=line"), line, MAX_SCENE_TEXT_BYTES)?;
            }
            SceneStep::Act { actor, action } => {
                require_participant(scene, *actor, &place, "actor")?;
                check_text(
                    &format!("{place} field=action"),
                    action,
                    MAX_SCENE_TEXT_BYTES,
                )?;
            }
            SceneStep::Move { actor, to } => {
                require_participant(scene, *actor, &place, "actor")?;
                if !is_place_kind(to.kind()) {
                    return Err(SceneError::new(
                        SceneErrorCode::MoveTargetNotLocation,
                        format!(
                            "{place} field=to {} is kind={}",
                            to.to_base32(),
                            to.kind().as_str()
                        ),
                    ));
                }
            }
            SceneStep::Wait { ticks } => {
                if *ticks == 0 || *ticks > MAX_SCENE_WAIT_TICKS {
                    return Err(SceneError::new(
                        SceneErrorCode::InvalidWait,
                        format!("{place} field=ticks is {ticks}, limit 1..={MAX_SCENE_WAIT_TICKS}"),
                    ));
                }
            }
            SceneStep::Branch { .. } => {}
            SceneStep::Choice { prompt, options } => {
                check_text(
                    &format!("{place} field=prompt"),
                    prompt,
                    MAX_SCENE_TEXT_BYTES,
                )?;
                if options.is_empty() {
                    return Err(SceneError::new(
                        SceneErrorCode::EmptyChoice,
                        format!("{place} field=options is empty"),
                    ));
                }
                if options.len() > MAX_SCENE_CHOICES {
                    return Err(SceneError::new(
                        SceneErrorCode::TooManyChoices,
                        format!(
                            "{place} field=options has {}, limit {MAX_SCENE_CHOICES}",
                            options.len()
                        ),
                    ));
                }
                for (option_index, option) in options.iter().enumerate() {
                    check_text(
                        &format!("{place} field=options[{option_index}].label"),
                        &option.label,
                        MAX_SCENE_TITLE_BYTES,
                    )?;
                }
            }
            SceneStep::Invoke { purpose, .. } => {
                check_text(
                    &format!("{place} field=purpose"),
                    purpose,
                    MAX_SCENE_TEXT_BYTES,
                )?;
            }
            SceneStep::End { outcome } => {
                if index != last {
                    return Err(SceneError::new(
                        SceneErrorCode::MisplacedEnding,
                        format!("{place} ends a scene that has {} later steps", last - index),
                    ));
                }
                if *outcome == SceneOutcome::Interrupted {
                    return Err(SceneError::new(
                        SceneErrorCode::AuthoredInterruption,
                        format!("{place} authors the interrupted outcome"),
                    ));
                }
            }
        }
    }

    if !matches!(scene.steps[last], SceneStep::End { .. }) {
        return Err(SceneError::new(
            SceneErrorCode::MissingEnding,
            format!("scene={id} step={last} is not an ending"),
        ));
    }

    Ok(())
}

/// Validate a whole script.
///
/// The check order is fixed and the first failure wins, so the same broken script always reports
/// the same code:
///
/// 1. no scenes → [`SceneErrorCode::EmptyScript`]
/// 2. over [`MAX_SCENES`] → [`SceneErrorCode::TooManyScenes`]
/// 3. duplicate scene id → [`SceneErrorCode::DuplicateScene`]
/// 4. start scene missing → [`SceneErrorCode::UnknownStartScene`]
/// 5. each scene, in order → whatever [`accept_scene`] reports
/// 6. each jump target, in scene and step order → [`SceneErrorCode::UnknownJumpTarget`]
/// 7. each condition's scene reference → [`SceneErrorCode::UnknownJumpTarget`]
/// 8. a cycle in the jump graph → [`SceneErrorCode::CyclicScript`]
///
/// # Errors
///
/// The [`SceneErrorCode`] of the first failing check.
pub fn accept_script(script: &SceneScript) -> Result<(), SceneError> {
    if script.scenes.is_empty() {
        return Err(SceneError::new(
            SceneErrorCode::EmptyScript,
            "script holds no scenes",
        ));
    }
    if script.scenes.len() > MAX_SCENES {
        return Err(SceneError::new(
            SceneErrorCode::TooManyScenes,
            format!(
                "script holds {} scenes, limit {MAX_SCENES}",
                script.scenes.len()
            ),
        ));
    }
    for (index, scene) in script.scenes.iter().enumerate() {
        if script.scenes[..index]
            .iter()
            .any(|earlier| earlier.id == scene.id)
        {
            return Err(SceneError::new(
                SceneErrorCode::DuplicateScene,
                format!("scene={} repeats an earlier id", scene.id.as_str()),
            ));
        }
    }
    if script.scene(&script.start).is_none() {
        return Err(SceneError::new(
            SceneErrorCode::UnknownStartScene,
            format!("scene={} is not in the script", script.start.as_str()),
        ));
    }
    for scene in &script.scenes {
        accept_scene(scene)?;
    }
    for scene in &script.scenes {
        for (index, step) in scene.steps.iter().enumerate() {
            let place = format!("scene={} step={index}", scene.id.as_str());
            match step {
                SceneStep::Branch { target, .. } => {
                    require_target(script, target, &place, "branch.target")?;
                }
                SceneStep::Choice { options, .. } => {
                    for (option_index, option) in options.iter().enumerate() {
                        require_target(
                            script,
                            &option.target,
                            &place,
                            &format!("options[{option_index}].target"),
                        )?;
                    }
                }
                _ => {}
            }
        }
    }
    for scene in &script.scenes {
        for (index, step) in scene.steps.iter().enumerate() {
            if let SceneStep::Branch { when, .. } = step {
                require_condition(
                    script,
                    when,
                    &format!("scene={} step={index}", scene.id.as_str()),
                )?;
            }
        }
        for (index, precondition) in scene.preconditions.iter().enumerate() {
            require_condition(
                script,
                precondition,
                &format!("scene={} field=preconditions[{index}]", scene.id.as_str()),
            )?;
        }
    }
    check_acyclic(script)
}

/// Require `target` to be a scene of `script`.
fn require_target(
    script: &SceneScript,
    target: &SceneId,
    place: &str,
    field: &str,
) -> Result<(), SceneError> {
    if script.scene(target).is_some() {
        return Ok(());
    }
    Err(SceneError::new(
        SceneErrorCode::UnknownJumpTarget,
        format!(
            "{place} field={field} scene={} is not in the script",
            target.as_str()
        ),
    ))
}

/// Require every scene a condition names to be a scene of `script`.
fn require_condition(
    script: &SceneScript,
    condition: &SceneCondition,
    place: &str,
) -> Result<(), SceneError> {
    let Some(reference) = condition.scene_reference() else {
        return Ok(());
    };
    if script.scene(reference).is_some() {
        return Ok(());
    }
    Err(SceneError::new(
        SceneErrorCode::UnknownJumpTarget,
        format!(
            "{place} field=condition scene={} is not in the script",
            reference.as_str()
        ),
    ))
}

/// The scenes `scene` may jump to, in step order.
fn outgoing_edges(scene: &Scene) -> Vec<&SceneId> {
    let mut edges = Vec::new();
    for step in &scene.steps {
        match step {
            SceneStep::Branch { target, .. } => edges.push(target),
            SceneStep::Choice { options, .. } => {
                for option in options {
                    edges.push(&option.target);
                }
            }
            _ => {}
        }
    }
    edges
}

/// Refuse any cycle in the jump graph, including a self-loop.
fn check_acyclic(script: &SceneScript) -> Result<(), SceneError> {
    let mut colour = vec![Colour::White; script.scenes.len()];
    for (index, _) in script.scenes.iter().enumerate() {
        if colour[index] == Colour::White {
            visit(script, index, &mut colour)?;
        }
    }
    Ok(())
}

/// Three-colour mark used by [`check_acyclic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Colour {
    /// Not reached yet.
    White,
    /// On the current path.
    Grey,
    /// Finished.
    Black,
}

/// Depth-first walk from scene `index`, refusing a back edge.
fn visit(script: &SceneScript, index: usize, colour: &mut [Colour]) -> Result<(), SceneError> {
    colour[index] = Colour::Grey;
    let scene = &script.scenes[index];
    for target in outgoing_edges(scene) {
        let Some(next) = script
            .scenes
            .iter()
            .position(|candidate| candidate.id == *target)
        else {
            // An unknown target is reported by `require_target` before this runs; skipping keeps
            // the walk total when a hand-built script never went through the gate.
            continue;
        };
        match colour[next] {
            Colour::Grey => {
                return Err(SceneError::new(
                    SceneErrorCode::CyclicScript,
                    format!(
                        "scene={} jumps back to scene={}",
                        scene.id.as_str(),
                        target.as_str()
                    ),
                ));
            }
            Colour::White => visit(script, next, colour)?,
            Colour::Black => {}
        }
    }
    colour[index] = Colour::Black;
    Ok(())
}

/// Return the same state advanced by one step, keeping its scene.
fn continue_with(state: &SceneState, tick: Tick, effects: Vec<SceneEffect>) -> SceneAdvance {
    let mut next = state.clone();
    next.step = state.step.saturating_add(1);
    next.tick = tick;
    SceneAdvance {
        state: next,
        effects,
    }
}

/// Scene time plus `delta`, or a refusal instead of a panic.
fn advance_tick(state: &SceneState, delta: u64) -> Result<Tick, SceneError> {
    state.tick.checked_add(delta).ok_or_else(|| {
        SceneError::new(
            SceneErrorCode::StepLimitReached,
            format!("scene={} tick would overflow", state.scene.as_str()),
        )
    })
}

/// Enter `target` from `state`, refusing when its preconditions do not hold.
///
/// The preconditions are tested against the state as it stands *before* the arrival, so
/// `Visited { scene: target }` is false on first entry and `NotVisited { scene: target }` is true.
fn jump(
    script: &SceneScript,
    state: &SceneState,
    target: &SceneId,
    tick: Tick,
    flags: BTreeSet<FlagId>,
) -> Result<SceneAdvance, SceneError> {
    let Some(scene) = script.scene(target) else {
        return Err(SceneError::new(
            SceneErrorCode::UnknownJumpTarget,
            format!(
                "scene={} field=target scene={} is not in the script",
                state.scene.as_str(),
                target.as_str()
            ),
        ));
    };
    let mut next = state.clone();
    next.flags = flags;
    for precondition in &scene.preconditions {
        if !precondition.holds(&next) {
            return Err(SceneError::new(
                SceneErrorCode::PreconditionUnsatisfied,
                format!(
                    "scene={} cannot enter scene={}: precondition unmet",
                    state.scene.as_str(),
                    target.as_str()
                ),
            ));
        }
    }
    next.scene = target.clone();
    next.step = 0;
    next.tick = tick;
    next.status = SceneStatus::Running;
    next.visited.insert(target.clone());
    Ok(SceneAdvance {
        state: next,
        effects: vec![SceneEffect::Jump {
            from: state.scene.clone(),
            to: target.clone(),
        }],
    })
}

/// An event that does not fit the step it was sent to.
fn illegal_event(scene: &SceneId, index: usize, what: &str) -> SceneError {
    SceneError::new(
        SceneErrorCode::IllegalEvent,
        format!("scene={} step={index} {what}", scene.as_str()),
    )
}

/// Run one step.
///
/// The function is pure: it borrows `script` and `state`, never mutates either, reads no clock,
/// uses no randomness and iterates nothing unordered. The returned [`SceneAdvance`] is a new
/// state the caller keeps or discards.
///
/// One call runs exactly one step. A jump is itself a step: [`SceneEffect::Jump`] reports the
/// move, and the target scene's first step runs on the next call.
///
/// # Errors
///
/// * [`SceneErrorCode::Exhausted`] once the scene is over, or when a hand-built state points past
///   the last step — refusal, not panic;
/// * [`SceneErrorCode::UnknownScene`] when the state names a scene the script does not hold;
/// * [`SceneErrorCode::IllegalEvent`] when a `Choose` lands on a step that takes no choice, or an
///   `Advance` lands on a `Choice` step;
/// * [`SceneErrorCode::UnknownJumpTarget`] when a jump target is missing;
/// * [`SceneErrorCode::PreconditionUnsatisfied`] when the target's preconditions do not hold;
/// * [`SceneErrorCode::StepLimitReached`] when scene time would overflow.
pub fn advance(
    script: &SceneScript,
    state: &SceneState,
    event: SceneEvent,
) -> Result<SceneAdvance, SceneError> {
    if state.status.is_finished() {
        return Err(SceneError::new(
            SceneErrorCode::Exhausted,
            format!("scene={} is finished", state.scene.as_str()),
        ));
    }
    if let SceneEvent::Interrupt { reason } = event {
        let mut next = state.clone();
        next.status = SceneStatus::Finished {
            outcome: SceneOutcome::Interrupted,
            reason: SceneFinishReason::Interrupted(reason),
        };
        return Ok(SceneAdvance {
            state: next,
            effects: vec![SceneEffect::Finish {
                outcome: SceneOutcome::Interrupted,
                reason: SceneFinishReason::Interrupted(reason),
            }],
        });
    }

    let Some(scene) = script.scene(&state.scene) else {
        return Err(SceneError::new(
            SceneErrorCode::UnknownScene,
            format!("scene={} is not in the script", state.scene.as_str()),
        ));
    };
    let Some(step) = scene.steps.get(state.step) else {
        return Err(SceneError::new(
            SceneErrorCode::Exhausted,
            format!(
                "scene={} step={} is past the last step",
                state.scene.as_str(),
                state.step
            ),
        ));
    };

    match event {
        SceneEvent::Interrupt { .. } => Err(illegal_event(
            &state.scene,
            state.step,
            "cannot be interrupted twice in one step",
        )),
        SceneEvent::Advance => match step {
            SceneStep::Choice { .. } => Err(illegal_event(
                &state.scene,
                state.step,
                "is a choice and needs a choice",
            )),
            SceneStep::Speak { speaker, line } => {
                let tick = advance_tick(state, 1)?;
                Ok(continue_with(
                    state,
                    tick,
                    vec![SceneEffect::Speak {
                        speaker: *speaker,
                        line: line.clone(),
                    }],
                ))
            }
            SceneStep::Act { actor, action } => {
                let tick = advance_tick(state, 1)?;
                Ok(continue_with(
                    state,
                    tick,
                    vec![SceneEffect::Act {
                        actor: *actor,
                        action: action.clone(),
                    }],
                ))
            }
            SceneStep::Move { actor, to } => {
                let tick = advance_tick(state, 1)?;
                Ok(continue_with(
                    state,
                    tick,
                    vec![SceneEffect::Move {
                        actor: *actor,
                        to: *to,
                    }],
                ))
            }
            SceneStep::Wait { ticks } => {
                let tick = advance_tick(state, *ticks)?;
                Ok(continue_with(
                    state,
                    tick,
                    vec![SceneEffect::Wait { ticks: *ticks }],
                ))
            }
            SceneStep::Branch { when, target } => {
                let tick = advance_tick(state, 1)?;
                if when.holds(state) {
                    jump(script, state, target, tick, state.flags.clone())
                } else {
                    Ok(continue_with(state, tick, Vec::new()))
                }
            }
            SceneStep::Invoke { tool, purpose } => {
                let tick = advance_tick(state, 1)?;
                Ok(continue_with(
                    state,
                    tick,
                    vec![SceneEffect::Invoke {
                        tool: *tool,
                        purpose: purpose.clone(),
                    }],
                ))
            }
            SceneStep::End { outcome } => {
                let tick = advance_tick(state, 1)?;
                let mut next = state.clone();
                next.tick = tick;
                next.status = SceneStatus::Finished {
                    outcome: *outcome,
                    reason: SceneFinishReason::Authored,
                };
                Ok(SceneAdvance {
                    state: next,
                    effects: vec![SceneEffect::Finish {
                        outcome: *outcome,
                        reason: SceneFinishReason::Authored,
                    }],
                })
            }
        },
        SceneEvent::Choose { option } => match step {
            SceneStep::Choice { options, .. } => {
                let Some(chosen) = options.get(option) else {
                    return Err(illegal_event(
                        &state.scene,
                        state.step,
                        &format!("offers {} options, not option={option}", options.len()),
                    ));
                };
                let mut flags = state.flags.clone();
                for flag in &chosen.sets {
                    flags.insert(flag.clone());
                }
                let tick = advance_tick(state, 1)?;
                jump(script, state, &chosen.target, tick, flags)
            }
            _ => Err(illegal_event(&state.scene, state.step, "takes no choice")),
        },
    }
}

/// The capability gate for scene tools.
///
/// It is deliberately thin: a [`CapabilityRegistry`] and a [`CapabilityAuditLog`], wired the same
/// way [`crate::content::ContentRuntime`] wires them. There is no second permission model here — a
/// scene tool is adjudicated by the registry the runtime already uses, refused with
/// [`crate::capability::CapabilityDenyCode`] and recorded in the same audit log.
///
/// One rule is stricter than [`crate::capability::CapabilityRegistry::adjudicate`] alone: a tool
/// that was never declared is refused rather than silently allowed (an undeclared tool has no
/// requests, so adjudicating it would audit nothing and grant everything). The refusal keeps the
/// closed code set — it is [`SceneErrorCode::PermissionNotGranted`], the same code a real denial
/// uses — and the detail says `undeclared` so the host can fix its declaration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneGate {
    registry: CapabilityRegistry,
    audit: CapabilityAuditLog,
}

impl SceneGate {
    /// A gate measuring every declaration against `grant`.
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            registry: CapabilityRegistry::new(grant),
            audit: CapabilityAuditLog::new(),
        }
    }

    /// Record what `tool` needs. Without a declaration the tool is refused.
    pub fn declare(&mut self, tool: SceneTool, capabilities: CapabilitySet) {
        self.registry.declare(tool.as_str(), capabilities);
    }

    /// Replace the grant. Declarations are kept, so the next adjudication reports what the new
    /// grant refuses.
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.registry.set_grant(grant);
    }

    /// The registry this gate adjudicates with.
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.registry
    }

    /// The audit log: one event per adjudicated request, denials included.
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// Adjudicate `tool` and record every verdict.
    ///
    /// Every outcome is appended to the audit log *before* the refusal is returned, so "refused
    /// and not audited" is not a reachable state.
    ///
    /// # Errors
    ///
    /// [`SceneErrorCode::PermissionNotGranted`] when the tool is undeclared or any of its requests
    /// is refused; the detail names the capability and the deny code.
    pub fn admit(&mut self, tool: SceneTool, session: &str, tick: Tick) -> Result<(), SceneError> {
        let name = tool.as_str();
        if self.registry.declared(name).is_none() {
            return Err(SceneError::permission(format!("tool={name} is undeclared")));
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
            Some(detail) => Err(SceneError::permission(detail)),
            None => Ok(()),
        }
    }
}

/// A script plus the state it is in, walking forward one event at a time.
///
/// This is the only thing in the module that mutates: it holds the [`SceneState`] and owns the
/// [`SceneGate`], so a step that needs an external tool cannot skip the adjudication — the effect
/// and the permission are produced together or not at all. A refused step leaves the state
/// untouched (a denial is free, the same discipline as [`crate::budget::Budget::would_exceed`])
/// but is still in the audit log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneRuntime {
    script: SceneScript,
    state: SceneState,
    session: String,
    gate: SceneGate,
}

impl SceneRuntime {
    /// Validate `script`, build its starting state and take ownership of `gate`.
    ///
    /// # Errors
    ///
    /// Whatever [`accept_script`] or [`SceneState::start`] reports.
    pub fn new(
        script: SceneScript,
        session: impl Into<String>,
        gate: SceneGate,
    ) -> Result<Self, SceneError> {
        accept_script(&script)?;
        let state = SceneState::start(&script)?;
        Ok(Self {
            script,
            state,
            session: session.into(),
            gate,
        })
    }

    /// The script being run.
    #[must_use]
    pub fn script(&self) -> &SceneScript {
        &self.script
    }

    /// The current state.
    #[must_use]
    pub fn state(&self) -> &SceneState {
        &self.state
    }

    /// The capability gate.
    #[must_use]
    pub fn gate(&self) -> &SceneGate {
        &self.gate
    }

    /// Run one step and return the effects to perform.
    ///
    /// The step is computed first, then every [`SceneEffect::Invoke`] in it is adjudicated at the
    /// tick the attempt was made at. Only when all of them are granted is the new state kept.
    ///
    /// # Errors
    ///
    /// Whatever [`advance`] reports, plus [`SceneErrorCode::PermissionNotGranted`] when an
    /// invoked tool is refused — in which case the state is **not** advanced.
    pub fn step(&mut self, event: SceneEvent) -> Result<Vec<SceneEffect>, SceneError> {
        let next = advance(&self.script, &self.state, event)?;
        let tick = self.state.tick;
        for effect in &next.effects {
            if let SceneEffect::Invoke { tool, .. } = effect {
                self.gate.admit(*tool, &self.session, tick)?;
            }
        }
        self.state = next.state;
        Ok(next.effects)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_error_code_has_a_distinct_scene_name() {
        let mut names: Vec<&'static str> = SceneErrorCode::ALL
            .iter()
            .map(|code| code.as_str())
            .collect();
        assert_eq!(names.len(), 32);
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 32, "every code spells itself differently");
        assert!(
            SceneErrorCode::ALL
                .iter()
                .all(|code| code.as_str().starts_with("scene_")),
            "every code is in the scene namespace"
        );
    }

    #[test]
    fn ids_reject_what_is_not_an_identifier() {
        for accepted in ["a", "scene-1", "act_2", "0", "z9_-"] {
            let id = SceneId::new(accepted).expect("valid id");
            assert_eq!(id.as_str(), accepted);
        }
        for rejected in ["", "-a", "_a", "A", "a b", "a.b", "场景"] {
            let error = SceneId::new(rejected).expect_err("invalid id");
            assert_eq!(error.code(), SceneErrorCode::InvalidId, "{rejected:?}");
        }
        let too_long = "a".repeat(MAX_SCENE_ID_BYTES + 1);
        assert_eq!(
            SceneId::new(too_long).expect_err("too long").code(),
            SceneErrorCode::InvalidId
        );
    }

    #[test]
    fn error_detail_is_bounded_and_does_not_panic_on_a_char_boundary() {
        let detail = "错".repeat(SceneError::MAX_DETAIL_BYTES);
        let error = SceneError::new(SceneErrorCode::FieldTooLong, detail);
        assert!(error.detail().len() <= SceneError::MAX_DETAIL_BYTES);
        assert!(error.detail().ends_with('…'));
    }
}
