//! 技能：具名、预先校验过的步骤序列，可展开为一个 [`Plan`]。
//!
//! # 为什么技能是数据而非代码
//!
//! 一个技能是一个 [`SkillSpec`]：一个名字、一段给人看的描述，以及一列
//! [`PlanStep`]。它是惰性的。注册一个技能不会注册工具、不会授予 ACL 条目、
//! 不会授予审批、也不会预留预算；它只是让一份有序建议可按名字取用。
//! 展开一个技能（[`plan_from_skill`]）产生一个 [`Plan`]，而计划仍须通过
//! [`accept_plan`]，然后每一步各过一道派发闸——与规划器输出走的是同一条路径。
//!
//! # 加载住在哪里（不在这里）
//!
//! 本 crate 是 `io_free` 的：它没有文件系统，也没有网络。读取技能文件、解析它，
//! 以及决定一个世界可以提哪些技能，都属于拥有 IO 的 `app-api`。
//! 到这里来的内容已解析完毕，并且只存于内存。
//!
//! # 确定性
//!
//! 规格以名字为键存于 [`BTreeMap`]，因此 [`SkillRegistry::names`] 是有序的，查找
//! 与插入顺序无关。校验按规格被交入的顺序报告 *第一个* 问题，
//! 因此同一输入总是以同一方式失败。

use std::collections::BTreeMap;

use crate::plan::{MAX_PLAN_STEPS, Plan, PlanError, PlanStep, accept_plan};
use crate::tool::{MAX_TOOL_DESCRIPTION_BYTES, ToolRegistry};

/// 可接受的技能描述的最大字节数。
///
/// 技能描述与工具描述并排展示给人看，出现在同一个类似审批的
/// 提示中，因此它采用同一上限，而不是另发明一个：1 KiB 的散文
/// 对一个选择器来说已经远超所需，更长的任何东西是文档，而不是描述。
pub const MAX_SKILL_DESCRIPTION_BYTES: usize = MAX_TOOL_DESCRIPTION_BYTES;

/// 一个技能：一个名字、一段给人的描述，以及它展开成的步骤。
///
/// 契约冻结这三个字段（契约 §8.2）。`name` 是被
/// [`SkillRegistry`] 使用的身份；它刻意是 `String` 而非 `&'static str`，因为技能
/// 由 `app-api` 在运行时加载，并未编译进本 crate。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSpec {
    /// 技能在注册表内的身份。不得为空。
    pub name: String,
    /// 供选择器展示给人的一段话。不被解释。
    pub description: String,
    /// 该技能展开成的步骤；`1..=MAX_PLAN_STEPS`。
    pub steps: Vec<PlanStep>,
}

/// 一个内存中的技能集合，在构造时一次性校验。
///
/// 私有 map 以名字为键，这正是让 [`Self::names`] 有序、并让
/// 重复检测成为单次查找而非扫描的原因。没有变更器：注册表
/// 由一份已校验的列表构建，此后只被读取，因此技能无法在
/// 被检查的那一刻与被展开的那一刻之间改变其步骤。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRegistry {
    skills: BTreeMap<String, SkillSpec>,
}

impl SkillRegistry {
    /// 从规格校验并构建注册表。
    ///
    /// 每份规格按被交入的顺序检查，第一个失败即返回。对每份
    /// 规格，顺序是：名字非空、不重复、至少一个步骤、至多
    /// [`MAX_PLAN_STEPS`] 步、描述不超过 [`MAX_SKILL_DESCRIPTION_BYTES`]。步骤的工具
    /// 名 **不** 在此检查：本函数从不接收 [`ToolRegistry`]，在没有它的情况下
    /// 假装校验工具名，比交给
    /// [`plan_from_skill`]（它同时拥有技能与注册表）更糟。
    ///
    /// # Errors
    ///
    /// [`SkillError::EmptyName`], [`SkillError::DuplicateName`], [`SkillError::EmptySteps`],
    /// [`SkillError::TooManySteps`] or [`SkillError::DescriptionTooLong`].
    pub fn new(specs: Vec<SkillSpec>) -> Result<Self, SkillError> {
        let mut skills: BTreeMap<String, SkillSpec> = BTreeMap::new();
        for spec in specs {
            if spec.name.trim().is_empty() {
                return Err(SkillError::EmptyName);
            }
            if skills.contains_key(&spec.name) {
                return Err(SkillError::DuplicateName {
                    name: spec.name.clone(),
                });
            }
            if spec.steps.is_empty() {
                return Err(SkillError::EmptySteps {
                    name: spec.name.clone(),
                });
            }
            if spec.steps.len() > MAX_PLAN_STEPS {
                return Err(SkillError::TooManySteps {
                    name: spec.name.clone(),
                    count: spec.steps.len(),
                    max: MAX_PLAN_STEPS,
                });
            }
            if spec.description.len() > MAX_SKILL_DESCRIPTION_BYTES {
                return Err(SkillError::DescriptionTooLong {
                    name: spec.name.clone(),
                    bytes: spec.description.len(),
                    max: MAX_SKILL_DESCRIPTION_BYTES,
                });
            }
            skills.insert(spec.name.clone(), spec);
        }
        Ok(Self { skills })
    }

    /// 按名字查找一个技能。
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&SkillSpec> {
        self.skills.get(name)
    }

    /// 所有技能名，有序。有序是因为 map 本身有序，而不是因为这里做了排序。
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.skills.keys().map(String::as_str).collect()
    }

    /// 注册了多少个技能。
    #[must_use]
    pub fn len(&self) -> usize {
        self.skills.len()
    }

    /// 是否没有任何技能被注册。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.skills.is_empty()
    }
}

/// 技能在注册时被拒绝的原因。
///
/// 与 [`PlanError`] 一样，每个变体都是值：坏的技能文件是宿主
/// 报告的启动错误，而不是拖垮应用的 panic。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkillError {
    /// 两份规格共用同一名字。第一次出现者胜出；第二个被拒绝。
    #[error("duplicate skill name `{name}`")]
    DuplicateName {
        /// 出现了两次的名字。
        name: String,
    },
    /// 某规格的名字为空（或只有空白）。
    #[error("a skill has an empty name")]
    EmptyName,
    /// 某规格没有任何步骤，展开它会产生空计划。
    #[error("skill `{name}` has no steps")]
    EmptySteps {
        /// 出问题的技能名。
        name: String,
    },
    /// 某规格的步骤多于 [`MAX_PLAN_STEPS`]。
    #[error("skill `{name}` has {count} steps, over the {max}-step limit")]
    TooManySteps {
        /// 出问题的技能名。
        name: String,
        /// 它声明了多少步骤。
        count: usize,
        /// 被超出的上限（[`MAX_PLAN_STEPS`]）。
        max: usize,
    },
    /// 某规格的描述大于 [`MAX_SKILL_DESCRIPTION_BYTES`]。
    #[error("skill `{name}` description is {bytes} bytes, over the {max}-byte limit")]
    DescriptionTooLong {
        /// 出问题的技能名。
        name: String,
        /// 描述的字节长度。
        bytes: usize,
        /// 被超出的上限（[`MAX_SKILL_DESCRIPTION_BYTES`]）。
        max: usize,
    },
}

/// 把一个技能展开成计划，经过与规划器输出相同的接受检查。
///
/// 这是一个纯函数：同一 `(skill, registry)` 对每次都产生字段相等的 [`Plan`]，
/// 因为这里不读取时钟、计数器或 map 的迭代顺序。
/// 理由仅由技能名与步骤数推导。
///
/// # Errors
///
/// 即 [`accept_plan`] 报告的任何东西——尤其是当技能指名的工具不在
/// `registry` 中时的 [`PlanError::UnknownTool`]，以及无步骤技能的 [`PlanError::Empty`]（一个
/// `SkillSpec` 可以绕过 [`SkillRegistry::new`] 手工构建）。
pub fn plan_from_skill(registry: &ToolRegistry, skill: &SkillSpec) -> Result<Plan, PlanError> {
    let plan = Plan {
        steps: skill.steps.clone(),
        rationale: format!(
            "expanded skill `{}` into {} step(s)",
            skill.name,
            skill.steps.len()
        ),
    };
    accept_plan(plan, registry)
}
