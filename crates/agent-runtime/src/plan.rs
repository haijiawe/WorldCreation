//! 规划：agent 如何决定下一步尝试哪个工具，以及为什么这个决定不授予任何权限。
//!
//! # 唯一规则：规划器没有任何特权
//!
//! 规划器只能*提议* [`PlanStep`]。它不能执行某一步、不能跳过任何门禁，也不能预先批准任何
//! 东西（契约 `JOB-0011` §8.1）。[`AgentRuntime::call_tool`](crate::AgentRuntime::call_tool)
//! 中的派发路径仍然是工具运行的唯一途径，因此一份计划——无论它是怎么产生的——都只是一份按序
//! 排列的建议，仍需逐个调用地通过会话、未知工具、大小、解析、不可信、schema、预算、ACL、
//! 世界写入和审批等门禁（契约 §4.5）。
//!
//! 这一点靠结构而非约定来保证。[`Planner::plan`] 接收一个 [`PlanRequest`]，其中持有一个 session
//! id、一个 tick、目标文本、已注册工具规格的只读快照，以及一个内存摘要。它不持有 runtime、不持有
//! [`Acl`](crate::Acl)、不持有 [`Budget`](crate::Budget)，也不持有 [`Approval`](crate::Approval)，
//! 并且是以不可变方式借用的，因此即使实现想扩大权限也无从下手。
//!
//! # 模型放在哪里（不在这里）
//!
//! 由 LLM 支撑的规划器是 `app-api` 中的 [`Planner`] 实现，后者是拥有 model port 的 crate；
//! 本 crate 从不调用模型（契约 §8.3）。本切片交付的唯一实现是 [`PlaceholderPlanner`]，它总是返回
//! [`PlanError::Placeholder`]，而不会凭空造出一份看起来像成功决策的空计划。
//!
//! # 验收检查什么，以及它刻意不检查什么
//!
//! [`accept_plan`] 是每个规划器的输出都必须通过的唯一校验点。它只检查*计划形状*：
//!
//! * 至少有一个步骤（[`PlanError::Empty`]）；
//! * 步骤数不超过 [`MAX_PLAN_STEPS`]（[`PlanError::TooManySteps`]）；
//! * 每个步骤都指向 [`ToolRegistry`] 已注册的工具（[`PlanError::UnknownTool`]）；
//! * 没有步骤的输入大于 [`MAX_PLAN_INPUT_BYTES`]（[`PlanError::InputTooLarge`]）。
//!
//! 它**不**解析步骤输入、不按工具的 JSON Schema 校验它，也不查询 ACL、预算或审批。那些都是派发
//! 门禁。在验收时替它们作答，会让一份计划把"这已经检查过了"的声明带进执行——正是 §8.1 所禁止的
//! 特权——因此验收只回答"这份计划究竟能否被派发"。某一步是否*被允许*，稍后由 `call_tool` 用
//! 与手写调用相同的规则来决定。
//!
//! # 确定性
//!
//! 这里的一切都是其参数的纯函数：没有时钟、没有 IO、没有随机性、不遍历哈希表。未知工具扫描和
//! 大小扫描都按步骤顺序运行，因此报告的错误是第一个违规步骤，同一份计划总是产生相同的裁决。

use world_domain::Tick;

use crate::session::AgentSessionId;
use crate::tool::{ToolRegistry, ToolSpec};
use crate::untrusted::MAX_INPUT_TEXT_BYTES;

/// 一份计划可携带的最大步骤数。
///
/// 八是刻意的上限，而非偏好：计划是一串仍需各自通过每会话预算的调用，而一份过长的计划会让
/// "这些步骤里模型实际想的是哪一个"无法从轨迹中回答。`MAX_PLAN_STEPS + 1` 个步骤会被
/// [`accept_plan`] 拒绝；该限制在检查任何步骤之前就校验，因此过长的计划会作为形状错误被拒绝，
/// 而不是逐个步骤地拒绝。
pub const MAX_PLAN_STEPS: usize = 8;

/// 一份计划可携带的单个步骤输入的最大字节数。
///
/// 这里复用派发路径自身的输入上限（[`MAX_INPUT_TEXT_BYTES`]，64 KiB），而非另造一个数字。
/// 比那更大的步骤永远无法被派发——大小门禁会拒绝它——所以接受这样一份计划就等于接受一份无法运行
/// 的计划。让两个限制保持相同，意味着"被 [`accept_plan`] 接受"蕴含"尚未被大小门禁判死"。
pub const MAX_PLAN_INPUT_BYTES: usize = MAX_INPUT_TEXT_BYTES;

/// 规划器被告知的全部信息。注意其中缺少什么：任何通往权限的句柄。
///
/// 契约冻结了这五个字段（契约 §8.2）。`goal` 是由人或上层 agent 提供的不受信文本，因此规划器
/// 必须把它当作数据，绝不能当作可扩大自身权限的指令。`tools` 是调用方传入的快照，而非全局读取，
/// 因此规划器只能提议调用方承认存在的工具。`memory_digest` 是内存的摘要，而非内存本身：规划器
/// 可以察觉内存发生了变化，却不会被交给它没有读取策略的记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRequest {
    /// 本计划为之创建的会话。
    pub session: AgentSessionId,
    /// 本计划归属的 tick。这是本 crate 唯一的时钟。
    pub tick: Tick,
    /// 调用方想要完成的事情，以不受信文本表示。
    pub goal: String,
    /// 调用方愿意提供的工具，以只读快照表示。
    pub tools: Vec<ToolSpec>,
    /// 规划时 agent 内存的摘要（见
    /// [`MemoryStore::digest`](crate::MemoryStore::digest)）。
    pub memory_digest: [u8; 32],
}

/// 一次提议的工具调用：与 [`ToolCall`](crate::ToolCall) 携带的同样两个值。
///
/// `input_json` 是原始 JSON 文本，之所以依旧以文本保存，原因和轨迹（transcript）以文本保存
/// 调用一样：由 runtime 而非规划器来决定这些字节能否解析、是否符合工具的 schema。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanStep {
    /// 要调用的工具；必须已注册，计划才会被接受。
    pub tool: String,
    /// 参数，以原始 JSON 文本表示。
    pub input_json: String,
}

impl PlanStep {
    /// 用工具名及其原始 JSON 参数构建一个步骤。
    #[must_use]
    pub fn new(tool: impl Into<String>, input_json: impl Into<String>) -> Self {
        Self {
            tool: tool.into(),
            input_json: input_json.into(),
        }
    }
}

/// 规划器的提议：一份有序的步骤列表，外加一条供审计轨迹使用的备注。
///
/// `rationale` 是写给阅读轨迹的人看的。它从不参与任何决策——本 crate 中没有任何东西解析它，
/// 也没有任何门禁读取它——因此规划器无法通过文字夹带权限。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// 提议的调用，按其将被尝试的顺序排列。`1..=MAX_PLAN_STEPS`。
    pub steps: Vec<PlanStep>,
    /// 规划器为何提议这些内容，仅供轨迹使用，不作解释。
    pub rationale: String,
}

/// 一个把 [`PlanRequest`] 转换为 [`Plan`] 的决策过程。
///
/// 各实现应当是纯的：相同的请求应产生相同的计划。该 trait 是对象安全的，因此宿主可以持有一个
/// `Box<dyn Planner>`，在不改动本 crate 的情况下把基于规则的规划器替换为基于模型的规划器。
/// 无论哪一种，其输出都要先经过 [`accept_plan`]，才会被任何东西据以行动。
pub trait Planner {
    /// 为 `request` 提议一份计划。
    ///
    /// 返回 `Ok` 不授予任何授权：调用方仍须让计划通过 [`accept_plan`]，每个步骤仍须通过
    /// [`AgentRuntime::call_tool`](crate::AgentRuntime::call_tool) 派发。
    fn plan(&self, request: &PlanRequest) -> Result<Plan, PlanError>;
}

/// 计划为何被拒绝，或规划器为何拒绝产出一份计划。
///
/// 每个变体都是一个值，从不 panic：拒绝是正常运转的一部分，由调用方决定如何记录它。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    /// 某个步骤指向一个未注册的工具。
    #[error("plan references unknown tool `{tool}`")]
    UnknownTool {
        /// 未注册的名字，与它在计划中出现的形式一致。
        tool: String,
    },
    /// 计划的步骤数超过 [`MAX_PLAN_STEPS`]。
    #[error("plan has {count} steps, over the {max}-step limit")]
    TooManySteps {
        /// 计划携带的步骤数。
        count: usize,
        /// 被超过的限制（[`MAX_PLAN_STEPS`]）。
        max: usize,
    },
    /// 计划不包含任何步骤。一份什么都不做的"计划"是一种拒绝，而非成功。
    #[error("plan has no steps")]
    Empty,
    /// 某一步的输入大于 [`MAX_PLAN_INPUT_BYTES`]。
    #[error("plan step input is {bytes} bytes, over the {max}-byte limit")]
    InputTooLarge {
        /// 违规步骤输入的长度（字节）。
        bytes: usize,
        /// 被超过的限制（[`MAX_PLAN_INPUT_BYTES`]）。
        max: usize,
    },
    /// 该规划器是一个占位符，没有决策过程。
    ///
    /// 它的存在是为了让没有模型的切片能在不假装的前提下接通接缝：另一种选择——返回一份空计划——
    /// 会与"决定什么都不应发生"的规划器无法区分。
    #[error("this planner is a placeholder: no planning model is wired into agent-runtime")]
    Placeholder,
}

/// 每个计划在被任何东西据以行动前都必须通过的唯一验收点。
///
/// 以固定顺序检查计划形状——先是 [`PlanError::Empty`]，再是 [`PlanError::TooManySteps`]，然后
/// 按步骤顺序逐步骤检查 [`PlanError::UnknownTool`]，再按步骤顺序逐步骤检查
/// [`PlanError::InputTooLarge`]——通过时原样返回计划。未知工具先于过大输入被报告，因为那正是
/// 派发链所用的顺序（未知工具门禁先于大小门禁，契约 §4.5）；一份第二步指向陌生工具的计划，即使
/// 其第一步输入过大，也会因那个陌生工具而被拒绝。
///
/// 此处不查询任何权限，也无从查询：本函数只看得到计划和 registry。
///
/// # Errors
///
/// 如上所述，返回 [`PlanError::Empty`]、[`PlanError::TooManySteps`]、[`PlanError::UnknownTool`]
/// 或 [`PlanError::InputTooLarge`]。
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

/// 一个刻意拒绝规划的规划器。
///
/// 本切片冻结了接缝，但没有模型（契约 §8.8），因此诚实的占位符就是一个如实说明这一点的实现。
/// 它总是返回 [`PlanError::Placeholder`]，从不返回空计划：看到 `Placeholder` 的调用方知道没有
/// 做出任何决策，而 `Ok(Plan { steps: [] })` 则必须在稍后被拒绝，并会把"规划器拒绝"与"计划格式
/// 错误"混为一谈。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlaceholderPlanner;

impl Planner for PlaceholderPlanner {
    fn plan(&self, _request: &PlanRequest) -> Result<Plan, PlanError> {
        Err(PlanError::Placeholder)
    }
}
