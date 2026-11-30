//! 剧本化场景：数据模型、封闭的校验门与确定性执行器，服务于
//! CAP-091（`剧本/场景编辑`，agent 侧）。
//!
//! # 这个模块是什么
//!
//! 场景是作者撰写的数据：有谁在场、在哪里发生、事先必须成立什么、按顺序排列的步骤，
//! 以及如何结束。一个 [`SceneScript`] 是若干场景加上脚本起始所在的场景，场景之间可以
//! 跳转。[`SceneRuntime`] 在 [`SceneEvent`] 驱动下一步一步地走完一个脚本，它自己从不做
//! 任何事：它返回 [`SceneEffect`]，由调用方去执行。
//!
//! # 唯一的规则：本模块做决定，调用方去执行
//!
//! `agent-runtime` 是 `io_free` 的（见 `docs/dependency-rules.json`），所以这里不读文件、
//! 不开套接字、不起进程、不调用模型、也不渲染文本。这不是一个日后靠往本模块塞一小段写入
//! 来补齐的缺口——它就是边界。调用方（`app-api`）拥有每一个动作：
//!
//! * [`SceneEffect::Speak`] 是要渲染的文本，而不是渲染本身；
//! * [`SceneEffect::Act`] / [`SceneEffect::Move`] 是*请求*对世界做一次改动；该请求仍要经过
//!   [`crate::runtime::AgentRuntime`] 的 ACL、审批与预算门；
//! * [`SceneEffect::Invoke`] 是一次外部工具调用，且除非 [`SceneGate::admit`] 先裁决过，
//!   [`SceneRuntime::step`] 拒绝产生它；
//! * [`SceneEffect::Finish`] 是要记录的结果，而不是记录本身。
//!
//! # 确定性
//!
//! [`advance`] 是 `(script, state, event)` 的纯函数：没有时钟、没有随机性、不遍历哈希表，
//! 也从不改动它的参数。相同输入两次调用返回的值彼此相等——包括 tick，它是*场景*步数的
//! 计数，而不是墙钟时间。[`SceneState`] 的两个集合字段正是 [`BTreeSet`]，好让 serde 永远
//! 以同一顺序写出它们。
//!
//! # 先拒绝，再谈能力
//!
//! 与本 crate 其余部分一样，本模块先做到"能拒绝"才是完整的。校验是一道封闭的门，错误码集
//! 也是封闭的（[`SceneErrorCode`]，32 个码，每个都有稳定拼写），并且在任何东西被执行之前
//! 就运行：[`SceneRuntime::new`] 校验整个脚本，[`advance`] 重新检查交给它的状态，凡不是
//! 场景的形状都到不了任何一个 effect。文本用本 crate 已有的检测器检查——
//! [`crate::importer::scan`]，其中 [`crate::importer::ImportFinding::is_hard`] 的发现
//! （控制字符、双向覆盖、脚本注入、活动的 `data:` URI、杜撰的 scheme）在这里同样被拒绝——
//! 因此场景无法携带导入器本就会拒绝的载荷。
//!
//! # 有意留下的缺口（记录在案，不藏起来）
//!
//! * **不做持久化。** 把脚本读写为文件或行属于 `app-api`。
//!   本模块只冻结 serde 形状（[`Scene`]、[`SceneStep`]、[`SceneScript`]、
//!   [`SceneState`]），好让持久化它的人两次拿到同样的字节。
//! * **不做渲染。** [`SceneEffect::Speak`] 只携带台词；决定一句台词长什么样是
//!   UI 的事。
//! * **没有审批门。** 审批是 [`crate::approval::Approval`]，由
//!   [`crate::runtime::AgentRuntime`] 在 `Act` 变成真实工具调用时强制执行。在这里复制一份
//!   只会造出同一条规则的第二个、更弱的副本。
//! * **`Choice` 步骤是暂停，不是 effect。** 当 [`advance`] 落在它上面时，状态指向
//!   该步骤；调用方从状态渲染 `prompt`，用 [`SceneEvent::Choose`] 作答。effect 用于行动，
//!   而询问不是行动。
//!
//! [`BTreeSet`]: std::collections::BTreeSet

use std::collections::BTreeSet;
use std::fmt;

use serde::{Deserialize, Serialize};
use world_domain::{EntityId, EntityKind, Tick};

use crate::capability::{CapabilityAuditLog, CapabilityGrant, CapabilityRegistry, CapabilitySet};
use crate::importer::{ImportFinding, scan};
use crate::plugin::ManifestErrorCode;

/// 一个脚本最多可容纳的场景数。
pub const MAX_SCENES: usize = 32;

/// 一个场景最多可容纳的步骤数。
pub const MAX_SCENE_STEPS: usize = 64;

/// 一个场景最多可指名的参与人数。
pub const MAX_SCENE_PARTICIPANTS: usize = 16;

/// 一个 `Choice` 步骤最多可提供的选项数。
pub const MAX_SCENE_CHOICES: usize = 8;

/// 一个场景最多可声明的前置条件数。
pub const MAX_SCENE_PRECONDITIONS: usize = 8;

/// 场景或标志标识符的最大长度，以字节计。
pub const MAX_SCENE_ID_BYTES: usize = 64;

/// 场景标题或选项标签的最大长度，以字节计。
pub const MAX_SCENE_TITLE_BYTES: usize = 200;

/// 台词、动作、提示或用途的最大长度，以字节计。
pub const MAX_SCENE_TEXT_BYTES: usize = 2_048;

/// 单个 `Wait` 步骤最多可暂停的时长，以 tick 计。
pub const MAX_SCENE_WAIT_TICKS: u64 = 10_000;

/// 一个已校验的场景标识符。
///
/// 字符表：`[a-z0-9][a-z0-9_-]*`，长度 1 到 [`MAX_SCENE_ID_BYTES`] 字节。没有未校验的
/// 构造函数，反序列化也走同一项检查（`try_from`），因此*每一个*存在的 `SceneId` 值
/// 都是合法的——校验门永远不必重新检查一个 id。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SceneId(String);

impl SceneId {
    /// 校验并包装一个场景 id。
    ///
    /// # Errors
    ///
    /// 当文本为空、长度超过 [`MAX_SCENE_ID_BYTES`]，或含有字符表之外的字节时，返回
    /// [`SceneErrorCode::InvalidId`]。
    pub fn new(raw: impl Into<String>) -> Result<Self, SceneError> {
        check_identifier("scene id", raw.into()).map(Self)
    }

    /// 以文本形式返回该 id。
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

/// 一个已校验的标志标识符，供 [`SceneCondition`] 与 [`SceneChoice`] 使用。
///
/// 与 [`SceneId`] 相同的字符表与限制；两者是不同的类型，因此标志永远不会被
/// 传到处期望场景的位置。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FlagId(String);

impl FlagId {
    /// 校验并包装一个标志 id。
    ///
    /// # Errors
    ///
    /// 在与 [`SceneId::new`] 相同的条件下返回 [`SceneErrorCode::InvalidId`]。
    pub fn new(raw: impl Into<String>) -> Result<Self, SceneError> {
        check_identifier("flag id", raw.into()).map(Self)
    }

    /// 以文本形式返回该标志。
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

/// 校验单个标识符的字符表与长度。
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

/// 场景如何结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneOutcome {
    /// 到达了脚本设定的结局。
    Success,
    /// 到达了脚本设定的结局，且它是一个失败结局。
    Failure,
    /// 场景被一个 [`SceneEvent::Interrupt`] 中止。
    Interrupted,
}

impl SceneOutcome {
    /// 每一个变体，按声明顺序。
    pub const ALL: [Self; 3] = [Self::Success, Self::Failure, Self::Interrupted];

    /// 存入状态并显示在 UI 中的稳定小写名称。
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

/// 运行中的场景为何被中止。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneInterrupt {
    /// 玩家、所有者或宿主取消了场景。
    Cancelled,
    /// 场景耗尽了调用方所允许的时间。
    TimedOut,
    /// 场景所需的外部工具被拒绝，因此场景无法继续。
    ToolDenied,
}

impl SceneInterrupt {
    /// 每一个变体，按声明顺序。
    pub const ALL: [Self; 3] = [Self::Cancelled, Self::TimedOut, Self::ToolDenied];

    /// 随中断一起记录的稳定小写名称。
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

/// 场景为何进入结束状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneFinishReason {
    /// 到达了脚本自身的结局。
    Authored,
    /// 一次中断提前结束了场景。
    Interrupted(SceneInterrupt),
}

impl SceneFinishReason {
    /// 随结束一起记录的稳定小写名称。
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

/// 场景状态所处的位置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneStatus {
    /// 场景还有步骤要运行。
    Running,
    /// 场景已结束；状态将拒绝之后的每一个事件。
    Finished {
        /// 它如何结束。
        outcome: SceneOutcome,
        /// 是什么结束了它。
        reason: SceneFinishReason,
    },
}

impl SceneStatus {
    /// 场景是否还有步骤要运行。
    #[must_use]
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// 场景是否已结束。
    #[must_use]
    pub fn is_finished(&self) -> bool {
        !self.is_running()
    }

    /// 场景结束后的结果。
    #[must_use]
    pub fn outcome(&self) -> Option<SceneOutcome> {
        match self {
            Self::Running => None,
            Self::Finished { outcome, .. } => Some(*outcome),
        }
    }
}

/// 一个分支或前置条件所测试的条件。
///
/// 每个变体只读取 [`SceneState`]——没有时钟、没有世界查询、没有随机性——因此
/// [`Self::holds`] 是状态的纯函数，两次运行结果一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneCondition {
    /// 恒为真。以它为条件的分支即是一次跳转。
    Always,
    /// 一旦某个选择设置了 `flag` 则为真。
    FlagSet {
        /// 要测试的标志。
        flag: FlagId,
    },
    /// 直到某个选择设置了 `flag` 之前为真。
    FlagClear {
        /// 要测试的标志。
        flag: FlagId,
    },
    /// 一旦状态曾进入过 `scene` 则为真。
    Visited {
        /// 要测试的场景。
        scene: SceneId,
    },
    /// 直到状态进入过 `scene` 之前为真。
    NotVisited {
        /// 要测试的场景。
        scene: SceneId,
    },
}

impl SceneCondition {
    /// 该条件对 `state` 是否成立。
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

    /// 该条件所指名的所有场景 id（若有）。
    fn scene_reference(&self) -> Option<&SceneId> {
        match self {
            Self::Visited { scene } | Self::NotVisited { scene } => Some(scene),
            Self::Always | Self::FlagSet { .. } | Self::FlagClear { .. } => None,
        }
    }
}

/// 场景步骤可以请求的一个外部工具。
///
/// 这些名称是宿主声明能力时所用的注册表键，因此用 [`SceneGate::declare`] 作出的声明
/// 与 [`SceneGate::admit`] 中的裁决不会彼此漂移。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneTool {
    /// 生成一张场景插图。
    GenerateImage,
    /// 发送一条关于场景的消息。
    SendMessage,
    /// 合成一句台词语音。
    SynthesizeSpeech,
}

impl SceneTool {
    /// 每一个变体，按声明顺序。
    pub const ALL: [Self; 3] = [
        Self::GenerateImage,
        Self::SendMessage,
        Self::SynthesizeSpeech,
    ];

    /// 该工具据以声明并受裁决的注册表键。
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

/// `Choice` 步骤提供的一个选项。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneChoice {
    /// 选择者看到的内容。
    pub label: String,
    /// 脚本跳转到的场景。
    pub target: SceneId,
    /// 该选项在跳转前设置的标志。
    pub sets: Vec<FlagId>,
}

/// 场景的一个步骤。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneStep {
    /// 某人说一句台词。
    Speak {
        /// 说话的 being；必须是该场景的参与者。
        speaker: EntityId,
        /// 要渲染的台词。
        line: String,
    },
    /// 某人做一个可见动作。
    Act {
        /// 做动作的 being；必须是该场景的参与者。
        actor: EntityId,
        /// 要执行的动作。
        action: String,
    },
    /// 某人移动到另一个地点。
    Move {
        /// 移动的 being；必须是该场景的参与者。
        actor: EntityId,
        /// 要移动到的地点；必须是聚落、区域或地点。
        to: EntityId,
    },
    /// 场景暂停若干 tick。
    Wait {
        /// 要暂停多久，以 tick 计。
        ticks: u64,
    },
    /// 条件成立时跳转；否则落到下一步。
    Branch {
        /// 要测试的条件。
        when: SceneCondition,
        /// 条件成立时要跳转到的场景。
        target: SceneId,
    },
    /// 暂停并提供选项。
    Choice {
        /// 要渲染的问题。
        prompt: String,
        /// 选项，按显示顺序。
        options: Vec<SceneChoice>,
    },
    /// 请求一个外部工具；调用方必须先让它通过能力门。
    Invoke {
        /// 要调用的工具。
        tool: SceneTool,
        /// 场景为何需要它。
        purpose: String,
    },
    /// 以一个结果结束场景。
    End {
        /// 场景如何结束。
        outcome: SceneOutcome,
    },
}

/// 一个场景：谁、在哪里、事先必须成立什么，以及发生了什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scene {
    /// 场景的稳定 id。
    pub id: SceneId,
    /// 一个人类可读的标题。
    pub title: String,
    /// 在场的 beings。每个说话者和行动者都必须出现在这里。
    pub participants: Vec<EntityId>,
    /// 场景发生的地点，当它位于某个固定场所时。
    pub location: Option<EntityId>,
    /// 场景可以进入之前必须成立的条件。
    pub preconditions: Vec<SceneCondition>,
    /// 步骤，按顺序。最后一步总是 [`SceneStep::End`]。
    pub steps: Vec<SceneStep>,
}

/// 若干场景，加上起始所在的场景。
///
/// 跳转图是一个 DAG：[`accept_script`] 拒绝任何环，包括跳回自身的场景。这正是"一个事件、
/// 一步、有界"在没有运行时步数计数器的情况下也成立的原因。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneScript {
    /// 场景，按撰写顺序。
    pub scenes: Vec<Scene>,
    /// 脚本起始所在的场景。
    pub start: SceneId,
}

impl SceneScript {
    /// 构建一个脚本并校验它。
    ///
    /// # Errors
    ///
    /// [`accept_script`] 所报告的任何错误。
    pub fn new(scenes: Vec<Scene>, start: SceneId) -> Result<Self, SceneError> {
        let script = Self { scenes, start };
        accept_script(&script)?;
        Ok(script)
    }

    /// 持有 `id` 的场景，若脚本包含它。
    #[must_use]
    pub fn scene(&self, id: &SceneId) -> Option<&Scene> {
        self.scenes.iter().find(|scene| scene.id == *id)
    }

    /// 脚本持有的场景数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.scenes.len()
    }

    /// 脚本是否不含任何场景。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.scenes.is_empty()
    }
}

/// 场景发生了什么，从调用方的视角看。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneEvent {
    /// 运行下一步。
    Advance,
    /// 用选项 `option`（从 0 起，按显示顺序）回答一个 `Choice` 步骤。
    Choose {
        /// 被选中选项的索引。
        option: usize,
    },
    /// 提前中止场景。
    Interrupt {
        /// 为何被中止。
        reason: SceneInterrupt,
    },
}

/// 执行器继续所需的一切，也是调用方保存所需的一切。
///
/// 字段是公开的，因为这*就是*存档的形状：宿主可以把它放在内存、一行记录或一个 JSON
/// 文档里，恢复后的值仍然可用。`flags` 与 `visited` 是 [`BTreeSet`]，好让它们的
/// 序列化顺序固定不变。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneState {
    /// 状态所处的场景。
    pub scene: SceneId,
    /// 下一步要运行的索引。
    pub step: usize,
    /// 场景时间：目前为止所走的步数，绝不是墙钟时间。
    pub tick: Tick,
    /// 场景是否仍在运行。
    pub status: SceneStatus,
    /// 目前为止由选择设置的标志，按排序顺序。
    pub flags: BTreeSet<FlagId>,
    /// 目前为止进入过的场景，按排序顺序。
    pub visited: BTreeSet<SceneId>,
}

impl SceneState {
    /// 脚本起始所处的状态。
    ///
    /// # Errors
    ///
    /// 当起始场景缺失时返回 [`SceneErrorCode::UnknownStartScene`]；当起始场景自身的前置条件
    /// 对空状态不成立时返回 [`SceneErrorCode::PreconditionUnsatisfied`]。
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

    /// 场景是否已结束。
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.status.is_finished()
    }

    /// 场景结束后的结果。
    #[must_use]
    pub fn outcome(&self) -> Option<SceneOutcome> {
        self.status.outcome()
    }
}

/// 场景请其调用方去做的一件事。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneEffect {
    /// 渲染这句台词。
    Speak {
        /// 谁说它。
        speaker: EntityId,
        /// 说了什么。
        line: String,
    },
    /// 请求这个动作。
    Act {
        /// 谁做动作。
        actor: EntityId,
        /// 做什么。
        action: String,
    },
    /// 请求这次移动。
    Move {
        /// 谁移动。
        actor: EntityId,
        /// 移到哪里。
        to: EntityId,
    },
    /// 等待这么久。
    Wait {
        /// 多久，以 tick 计。
        ticks: u64,
    },
    /// 请求这个外部工具；能力门必须先行放行。
    Invoke {
        /// 想要的工具。
        tool: SceneTool,
        /// 为何想要它。
        purpose: String,
    },
    /// 脚本已移动到另一个场景。
    Jump {
        /// 离开的场景。
        from: SceneId,
        /// 进入的场景。
        to: SceneId,
    },
    /// 场景已结束。
    Finish {
        /// 它如何结束。
        outcome: SceneOutcome,
        /// 是什么结束了它。
        reason: SceneFinishReason,
    },
}

/// 一步的进度：要保留的状态与要执行的 effect。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneAdvance {
    /// 这一步之后的状态。用它替换旧的那个。
    pub state: SceneState,
    /// 调用方现在必须做的事，按顺序。对于普通落空（fall-through）以及到达的 `Choice`
    /// 步骤为空（选择是暂停，不是行动）。
    pub effects: Vec<SceneEffect>,
}

/// 场景失败的封闭集合。
///
/// 每个变体都有稳定的拼写（[`Self::as_str`]），并遵循与
/// [`crate::content::ContentErrorCode`] 相同的纪律：UI 开关、审计过滤与测试断言都能
/// 指称同一个失败，且这里没有一处是自由文本消息。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneErrorCode {
    /// 场景或标志 id 为空、过长，或落在 `[a-z0-9][a-z0-9_-]*` 之外。
    InvalidId,
    /// 脚本不含任何场景。
    EmptyScript,
    /// 脚本持有的场景超过 [`MAX_SCENES`] 个。
    TooManyScenes,
    /// 两个场景共用一个 id。
    DuplicateScene,
    /// 脚本的起始场景不是它的某个场景。
    UnknownStartScene,
    /// 场景不含任何步骤。
    EmptyScene,
    /// 场景持有的步骤超过 [`MAX_SCENE_STEPS`] 个。
    TooManySteps,
    /// 场景的最后一步不是结局。
    MissingEnding,
    /// 场景的结局出现在其最后一步之外的位置。
    MisplacedEnding,
    /// 脚本试图撰写 `Interrupted` 结果，而它只能由事件产生。
    AuthoredInterruption,
    /// 文本字段为空或仅含空白。
    EmptyText,
    /// 文本字段超过其长度限制。
    FieldTooLong,
    /// 文本字段含有控制字符或双向覆盖符。
    ControlCharacter,
    /// 文本字段含有活动标记或可疑的 URI 形状。
    ForbiddenMarkup,
    /// 场景指名的参与者超过 [`MAX_SCENE_PARTICIPANTS`] 个。
    TooManyParticipants,
    /// 场景两次指名同一个参与者。
    DuplicateParticipant,
    /// 某个参与者不是 `being`。
    ParticipantNotBeing,
    /// 某步骤指名的 being 不是该场景的参与者之一。
    UnknownParticipant,
    /// 场景的地点不是聚落、区域或地点。
    InvalidLocation,
    /// `Move` 步骤的目的地不是聚落、区域或地点。
    MoveTargetNotLocation,
    /// 场景声明的前置条件超过 [`MAX_SCENE_PRECONDITIONS`] 个。
    TooManyConditions,
    /// `Choice` 步骤提供的选项超过 [`MAX_SCENE_CHOICES`] 个。
    TooManyChoices,
    /// `Choice` 步骤未提供任何选项。
    EmptyChoice,
    /// `Wait` 步骤暂停零 tick，或超过 [`MAX_SCENE_WAIT_TICKS`]。
    InvalidWait,
    /// 条件跳转指名了脚本不持有的场景。
    UnknownJumpTarget,
    /// 脚本的跳转图存在环，包括跳回自身的场景。
    CyclicScript,
    /// 状态指名了脚本不持有的场景。
    UnknownScene,
    /// 场景已结束，或其步骤索引越过了最后一步。
    Exhausted,
    /// 某个事件不适合它所送达的步骤。
    IllegalEvent,
    /// 场景时间会使 [`Tick`] 溢出。
    StepLimitReached,
    /// 场景在其某个前置条件为假时被进入。
    PreconditionUnsatisfied,
    /// 场景所需的外部工具被拒绝，或从未被声明。
    PermissionNotGranted,
}

impl SceneErrorCode {
    /// 每一个变体，按声明顺序。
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

    /// 存入报告并显示在 UI 中的稳定小写名称。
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

/// 一次场景失败：一个封闭的码与一段有界的细节。
///
/// 细节指名字段、词元或计数——绝不含出错的载荷本身。把载荷回显进错误，正是把
/// 坏输出检查变成坏输出通道的做法。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneError {
    code: SceneErrorCode,
    detail: String,
}

impl SceneError {
    /// 保留的细节最大长度，以字节计。
    pub const MAX_DETAIL_BYTES: usize = 160;

    /// 构建一个错误，按字符边界截断细节。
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

    /// 一次权限拒绝，总是映射到 [`ManifestErrorCode::PermissionNotGranted`]。
    #[must_use]
    pub fn permission(detail: impl Into<String>) -> Self {
        Self::new(SceneErrorCode::PermissionNotGranted, detail)
    }

    /// 错误码。
    #[must_use]
    pub const fn code(&self) -> SceneErrorCode {
        self.code
    }

    /// 细节。
    #[must_use]
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// 该失败所复用的 manifest 码，当它是一次权限拒绝时。
    ///
    /// 与 [`crate::content::ContentError::manifest_code`] 出于同样的理由：一次被拒绝的能力
    /// 就是一个事件，无论它是通过插件 manifest、内容技能还是场景抵达的，因此两道门
    /// 必须说同一种语言。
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

/// `kind` 是否是场景可以设置于其中或移动到的地方。
fn is_place_kind(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Settlement | EntityKind::Region | EntityKind::Location
    )
}

/// 校验一个文本字段：非空白、有界，且不含本 crate 的硬性导入发现。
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

/// 要求 `being` 是 `scene` 的参与者之一。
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

/// 孤立地校验一个场景。
///
/// 这是 [`accept_script`] 的按场景那一半：它检查场景自身的形状、文本与参与者引用，
/// 但不检查脚本层面的事实（跳转目标、环），那些是一个场景自身无从知晓的。
///
/// # Errors
///
/// 该场景违反的第一个 [`SceneErrorCode`]，顺序按 [`accept_script`] 上记录的那样。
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

/// 校验整个脚本。
///
/// 检查顺序固定，且第一个失败胜出，因此同一个坏脚本总是报告同一个码：
///
/// 1. 无场景 → [`SceneErrorCode::EmptyScript`]
/// 2. 超过 [`MAX_SCENES`] → [`SceneErrorCode::TooManyScenes`]
/// 3. 场景 id 重复 → [`SceneErrorCode::DuplicateScene`]
/// 4. 起始场景缺失 → [`SceneErrorCode::UnknownStartScene`]
/// 5. 按顺序校验每个场景 → [`accept_scene`] 所报告的任何错误
/// 6. 按场景与步骤顺序校验每个跳转目标 → [`SceneErrorCode::UnknownJumpTarget`]
/// 7. 每个条件所引用的场景 → [`SceneErrorCode::UnknownJumpTarget`]
/// 8. 跳转图中存在环 → [`SceneErrorCode::CyclicScript`]
///
/// # Errors
///
/// 第一个失败检查所对应的 [`SceneErrorCode`]。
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

/// 要求 `target` 是 `script` 的一个场景。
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

/// 要求某个条件指名的每个场景都是 `script` 的一个场景。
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

/// `scene` 可以跳转到的场景，按步骤顺序。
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

/// 拒绝跳转图中的任何环，包括自环。
fn check_acyclic(script: &SceneScript) -> Result<(), SceneError> {
    let mut colour = vec![Colour::White; script.scenes.len()];
    for (index, _) in script.scenes.iter().enumerate() {
        if colour[index] == Colour::White {
            visit(script, index, &mut colour)?;
        }
    }
    Ok(())
}

/// [`check_acyclic`] 所使用的三色标记。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Colour {
    /// 尚未到达。
    White,
    /// 在当前路径上。
    Grey,
    /// 已完成。
    Black,
}

/// 从场景 `index` 出发的深度优先遍历，拒绝回边。
fn visit(script: &SceneScript, index: usize, colour: &mut [Colour]) -> Result<(), SceneError> {
    colour[index] = Colour::Grey;
    let scene = &script.scenes[index];
    for target in outgoing_edges(scene) {
        let Some(next) = script
            .scenes
            .iter()
            .position(|candidate| candidate.id == *target)
        else {
            // 未知目标会在本函数运行之前由 `require_target` 报告；当手工构建的脚本
            // 从未经过校验门时，跳过它可以让遍历保持完整。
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

/// 返回同一个状态前进了一步后的结果，保持在原场景内。
fn continue_with(state: &SceneState, tick: Tick, effects: Vec<SceneEffect>) -> SceneAdvance {
    let mut next = state.clone();
    next.step = state.step.saturating_add(1);
    next.tick = tick;
    SceneAdvance {
        state: next,
        effects,
    }
}

/// 场景时间加上 `delta`，或以一次拒绝代替 panic。
fn advance_tick(state: &SceneState, delta: u64) -> Result<Tick, SceneError> {
    state.tick.checked_add(delta).ok_or_else(|| {
        SceneError::new(
            SceneErrorCode::StepLimitReached,
            format!("scene={} tick would overflow", state.scene.as_str()),
        )
    })
}

/// 从 `state` 进入 `target`，当前置条件不成立时拒绝。
///
/// 前置条件针对抵达*之前*的状态进行测试，因此首次进入时 `Visited { scene: target }` 为假，
/// 而 `NotVisited { scene: target }` 为真。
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

/// 一个不适合它所送达的步骤的事件。
fn illegal_event(scene: &SceneId, index: usize, what: &str) -> SceneError {
    SceneError::new(
        SceneErrorCode::IllegalEvent,
        format!("scene={} step={index} {what}", scene.as_str()),
    )
}

/// 运行一步。
///
/// 该函数是纯的：它借用 `script` 与 `state`，从不改动二者，不读时钟、
/// 不用随机性、也不遍历任何无序结构。返回的 [`SceneAdvance`] 是一个新
/// 状态，由调用方保留或丢弃。
///
/// 一次调用恰好运行一步。跳转本身也是一步：[`SceneEffect::Jump`] 报告这次
/// 移动，而目标场景的第一步在下一次调用时运行。
///
/// # Errors
///
/// * [`SceneErrorCode::Exhausted`] 当场景已结束时，或当手工构建的状态指向最后一步之后
///   时——是拒绝，不是 panic；
/// * [`SceneErrorCode::UnknownScene`] 当状态指名了脚本不持有的场景时；
/// * [`SceneErrorCode::IllegalEvent`] 当一个 `Choose` 落到不接受选择的步骤上，或一个
///   `Advance` 落到 `Choice` 步骤上时；
/// * [`SceneErrorCode::UnknownJumpTarget`] 当跳转目标缺失时；
/// * [`SceneErrorCode::PreconditionUnsatisfied`] 当目标的前置条件不成立时；
/// * [`SceneErrorCode::StepLimitReached`] 当场景时间会溢出时。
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

/// 场景工具的能力门。
///
/// 它刻意保持轻薄：一个 [`CapabilityRegistry`] 与一个 [`CapabilityAuditLog`]，接线方式与
/// [`crate::content::ContentRuntime`] 相同。这里没有第二套权限模型——一个场景工具由运行时
/// 已经在用的注册表裁决，以 [`crate::capability::CapabilityDenyCode`] 拒绝，并记录进同一个
/// 审计日志。
///
/// 有一条规则比单靠 [`crate::capability::CapabilityRegistry::adjudicate`] 更严：从未声明过的
/// 工具会被拒绝，而不是被默默放行（未声明的工具没有任何请求，裁决它就既不会审计任何东西、
/// 又会放行一切）。该拒绝保持封闭的码集——它就是 [`SceneErrorCode::PermissionNotGranted`]，
/// 与真实拒绝所用的同一个码——细节里写着 `undeclared`，好让宿主修正它的声明。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneGate {
    registry: CapabilityRegistry,
    audit: CapabilityAuditLog,
}

impl SceneGate {
    /// 一个以 `grant` 衡量每一条声明的门。
    #[must_use]
    pub fn new(grant: CapabilityGrant) -> Self {
        Self {
            registry: CapabilityRegistry::new(grant),
            audit: CapabilityAuditLog::new(),
        }
    }

    /// 记录 `tool` 需要什么。没有声明，该工具就被拒绝。
    pub fn declare(&mut self, tool: SceneTool, capabilities: CapabilitySet) {
        self.registry.declare(tool.as_str(), capabilities);
    }

    /// 替换授权。声明会被保留，因此下一次裁决报告的就是新授权所拒绝的东西。
    pub fn set_grant(&mut self, grant: CapabilityGrant) {
        self.registry.set_grant(grant);
    }

    /// 本门据以裁决的注册表。
    #[must_use]
    pub fn capabilities(&self) -> &CapabilityRegistry {
        &self.registry
    }

    /// 审计日志：每个被裁决的请求一条事件，拒绝也包括在内。
    #[must_use]
    pub fn audit(&self) -> &CapabilityAuditLog {
        &self.audit
    }

    /// 裁决 `tool` 并记录每一个判定。
    ///
    /// 每一个结果都在拒绝被返回*之前*追加进审计日志，因此"被拒绝却未审计"不是一个
    /// 可达的状态。
    ///
    /// # Errors
    ///
    /// 当工具未声明或其任一请求被拒绝时返回 [`SceneErrorCode::PermissionNotGranted`]；
    /// 细节会指名该能力与拒绝码。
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

/// 一个脚本加上它所处的状态，一次一个事件地向前推进。
///
/// 这是模块里唯一会改动的对象：它持有 [`SceneState`] 并拥有 [`SceneGate`]，因此需要外部
/// 工具的步骤无法跳过裁决——effect 与权限要么一起产生，要么都不产生。被拒绝的步骤会让状态
/// 保持不变（拒绝是免费的，与 [`crate::budget::Budget::would_exceed`] 遵循同样的纪律），
/// 但仍会留在审计日志里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneRuntime {
    script: SceneScript,
    state: SceneState,
    session: String,
    gate: SceneGate,
}

impl SceneRuntime {
    /// 校验 `script`，构建它的起始状态并接管 `gate`。
    ///
    /// # Errors
    ///
    /// [`accept_script`] 或 [`SceneState::start`] 所报告的任何错误。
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

    /// 正在运行的脚本。
    #[must_use]
    pub fn script(&self) -> &SceneScript {
        &self.script
    }

    /// 当前状态。
    #[must_use]
    pub fn state(&self) -> &SceneState {
        &self.state
    }

    /// 能力门。
    #[must_use]
    pub fn gate(&self) -> &SceneGate {
        &self.gate
    }

    /// 运行一步并返回要执行的 effect。
    ///
    /// 先算出这一步，然后其中的每一个 [`SceneEffect::Invoke`] 都在尝试发生的那个 tick
    /// 接受裁决。只有当它们全部被授予时，新状态才会被保留。
    ///
    /// # Errors
    ///
    /// [`advance`] 所报告的任何错误，加上当某个被调用的工具被拒绝时的
    /// [`SceneErrorCode::PermissionNotGranted`]——此时状态**不会**推进。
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
