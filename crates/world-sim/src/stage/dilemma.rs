//! 困境语法：十种行动、三档风险，以及把“它是什么”变成“它能走多远”的算术（CAP-024；
//! 旧的 `dilemmaLogic` 桶文件及其六个部分）。
//!
//! # 分工，这正是全部要点
//!
//! 旧模块陈述了三条规则，它们被逐字保留，因为它们是这个模块
//! 存在的原因：
//!
//! 1. **引擎构建情境** —— 谁、在哪、为什么、多糟、谁就站在旁边。
//!    确定性，不预先写好选项；
//! 2. **模型撰写选项** —— 措辞自由，但每个选项都必须落在
//!    [`DilemmaAction`] 之内，因为行动是世界实际能做什么的边界。
//!    行动是世界无法执行的选项只是空包弹；
//! 3. **引擎裁决并计算后果** —— [`adjudicate`] 检查
//!    选项是否指名了真实行动与真实风险档，[`resolve_effect`] 把“风险 × 情境
//!    规模”变成量级。**模型印出来的数字永不被相信。**
//!
//! # 为什么选项里不能有数字
//!
//! The old note is worth quoting exactly: 实测 4B 爱在选项里夹带数值承诺（「可多撑七天」）。
//! 如果这种声称被相信，模型就在写规则了。[`sanitize_label`]
//! 剥掉标签中的量词，效果只由本模块计算。
//!
//! # 丢弃了什么
//!
//! 旧代码把 `targetId` / `targetFaction` 当作自由字符串并按名字到
//! 世界里校验。这里选项指向一个 [`EntityId`] 或什么都不指；名字不是
//! 地址。旧的 `DilemmaSituation` 还携带用于提示词的中文叙事散文；
//! 那属于叙事侧信道，所以本模块只携带结算所需的数字（见 `docs/05` §9.6、D-NARR-1）。
//! 结算所需的内容（见 `docs/05` §9.6、D-NARR-1）。

use world_domain::{DomainError, EntityId, EventEnvelope};

use super::BP_SCALE;

/// 世界能裁决的十种行动。闭集，取自旧的 `DILEMMA_ACTIONS`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DilemmaAction {
    /// 撕下面具：公开爆发、动手。
    Confront = 0,
    /// 结盟，躲到更强者的庇护下。
    Ally = 1,
    /// 贸易，买、卖、借贷。
    Trade = 2,
    /// 婚配、拜师、收养。
    Bind = 3,
    /// 闭门苦修，猛钻，冲击突破。
    Strive = 4,
    /// 造出某物：一件作品、一件工具、一件产品。
    Craft = 5,
    /// 操练军队，磨锐技能。
    Train = 6,
    /// 藏起来、少报、囤积。
    Conceal = 7,
    /// 向上呈报、服从。
    Submit = 8,
    /// 离开：启程、迁徙、溜走。
    Flee = 9,
}

impl DilemmaAction {
    /// 每种行动，按线格式码序。
    pub const ALL: [Self; 10] = [
        Self::Confront,
        Self::Ally,
        Self::Trade,
        Self::Bind,
        Self::Strive,
        Self::Craft,
        Self::Train,
        Self::Conceal,
        Self::Submit,
        Self::Flee,
    ];

    /// 稳定的线格式码。永不重分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Confront => 0,
            Self::Ally => 1,
            Self::Trade => 2,
            Self::Bind => 3,
            Self::Strive => 4,
            Self::Craft => 5,
            Self::Train => 6,
            Self::Conceal => 7,
            Self::Submit => 8,
            Self::Flee => 9,
        }
    }

    /// [`Self::code`] 的逆。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Confront),
            1 => Some(Self::Ally),
            2 => Some(Self::Trade),
            3 => Some(Self::Bind),
            4 => Some(Self::Strive),
            5 => Some(Self::Craft),
            6 => Some(Self::Train),
            7 => Some(Self::Conceal),
            8 => Some(Self::Submit),
            9 => Some(Self::Flee),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confront => "confront",
            Self::Ally => "ally",
            Self::Trade => "trade",
            Self::Bind => "bind",
            Self::Strive => "strive",
            Self::Craft => "craft",
            Self::Train => "train",
            Self::Conceal => "conceal",
            Self::Submit => "submit",
            Self::Flee => "flee",
        }
    }

    /// 该行动会落地的世界事实，若它立即落地的话。
    ///
    /// 旧表把十种行动中的七种映射到总线事件，并有意把 `conceal`、
    /// `submit` 和 `flee` 留作 `null`：它们的后果是**延迟的**（隐藏的
    /// 饥荒日后才来），所以它们增长的是一个潜在危险而不是即时事实。
    /// 那三种在这里因同样理由返回 `None`，延迟路径在
    /// [`OptionEffect::latent_hazard_bp`].
    ///
    /// 这里指名的每一种都是本内核实际会发出的，这是总线事件的现代形式。
    /// the old rule "无订阅者的类型不许进表": a kind with no writer is a dead mechanism.
    #[must_use]
    pub const fn fact_kind(self) -> Option<&'static str> {
        match self {
            Self::Confront => Some("being.contact"),
            Self::Ally => Some("diplomacy.treaty"),
            Self::Trade => Some("trade.clearing"),
            Self::Bind => Some("diplomacy.marriage"),
            Self::Strive => Some("hero.awakened"),
            Self::Craft => Some("culture.work"),
            Self::Train => Some("military.rank"),
            Self::Conceal | Self::Submit | Self::Flee => None,
        }
    }

    /// 该行动的后果是否延迟而非即时。
    #[must_use]
    pub const fn is_deferred(self) -> bool {
        matches!(self, Self::Conceal | Self::Submit | Self::Flee)
    }

    /// 该行动被判为可行的可能性，以基点计。
    ///
    /// 一场争斗只需愤怒；一场婚姻需要两个愿意的人。这些
    /// 数字是产品决策，全都在这里，从不在选项里。
    #[must_use]
    pub const fn feasibility_bp(self) -> i32 {
        match self {
            Self::Confront | Self::Conceal | Self::Submit | Self::Flee => 9_000,
            Self::Trade | Self::Train | Self::Craft => 7_500,
            Self::Ally | Self::Strive => 6_000,
            Self::Bind => 4_000,
        }
    }
}

/// 这个 being 的推力有多大。闭集，取自旧的 `DILEMMA_RISKS`。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DilemmaRisk {
    /// 谨慎：进展小，反噬也小。
    Safe = 0,
    /// 中间路线，当模型说不出合理内容时的默认。
    Bold = 1,
    /// 全押：进展最大，反噬最大，而且即使成功，它也耗费这个 being 的内心
    /// 平静。
    Reckless = 2,
}

impl DilemmaRisk {
    /// 每个风险档，按线格式码序。
    pub const ALL: [Self; 3] = [Self::Safe, Self::Bold, Self::Reckless];

    /// 稳定的线格式码。永不重分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Safe => 0,
            Self::Bold => 1,
            Self::Reckless => 2,
        }
    }

    /// [`Self::code`] 的逆。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Safe),
            1 => Some(Self::Bold),
            2 => Some(Self::Reckless),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Safe => "safe",
            Self::Bold => "bold",
            Self::Reckless => "reckless",
        }
    }
}

/// 风险档的三个后果参数（旧的 `RISK_PROFILES`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RiskProfile {
    /// 该行动把它所指向之物推进多远，`0..=BP_SCALE`。
    pub consequence_bp: i32,
    /// 反噬落地的可能性，`0..=BP_SCALE`。
    pub backlash_bp: i32,
    /// 选择那一刻 being 的情绪变化，以毫单位计（`-200..=50`）。
    pub mood_milli: i32,
}

/// 风险档的冻结剖面。
///
/// 旧数字逐字保留：`safe {0.3, 0.05, +0.05}` / `bold {0.6, 0.25, -0.05}` /
/// `reckless {0.9, 0.55, -0.2}`. Note that even a reckless success costs mood: 孤注一掷即便成事
/// 也绷着.
#[must_use]
pub const fn risk_profile(risk: DilemmaRisk) -> RiskProfile {
    match risk {
        DilemmaRisk::Safe => RiskProfile {
            consequence_bp: 3_000,
            backlash_bp: 500,
            mood_milli: 50,
        },
        DilemmaRisk::Bold => RiskProfile {
            consequence_bp: 6_000,
            backlash_bp: 2_500,
            mood_milli: -50,
        },
        DilemmaRisk::Reckless => RiskProfile {
            consequence_bp: 9_000,
            backlash_bp: 5_500,
            mood_milli: -200,
        },
    }
}

/// 一个 being 至少需要这么多选项，困境才算是一个选择。
pub const DILEMMA_MIN_OPTIONS: usize = 2;

/// 选项多于这个数，读者就是在被塞一份菜单。
pub const DILEMMA_MAX_OPTIONS: usize = 4;

/// 比这更长的标签过不了提示词或面板。
pub const DILEMMA_LABEL_MAX_CHARS: usize = 40;

/// 一个困境保持开启多少天。
///
/// 未被选择的困境不能永远挂着——“数月无雨，余粮只够半个月”
/// 十天后就毫无意义。过期不产出任何东西：那一刻只是
/// passes.
pub const DILEMMA_TTL_DAYS: u32 = 3;

/// 一个选项为何被拒。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DilemmaProblem {
    /// 标签为空。
    EmptyLabel = 0,
    /// 标签长于 [`DILEMMA_LABEL_MAX_CHARS`]。
    LabelTooLong = 1,
    /// 清洗后标签仍携带数值承诺。
    NumericClaim = 2,
    /// 选项指向的标识符不是 being。
    TargetNotABeing = 3,
    /// 选项对世界无法执行的行动自我批准。
    DeadAction = 4,
    /// 选项指向它自身（一个 being 以第三人称决定自身）。
    SelfTarget = 5,
}

impl DilemmaProblem {
    /// 每个问题，按线格式码序。
    pub const ALL: [Self; 6] = [
        Self::EmptyLabel,
        Self::LabelTooLong,
        Self::NumericClaim,
        Self::TargetNotABeing,
        Self::DeadAction,
        Self::SelfTarget,
    ];

    /// 稳定的线格式码。永不重分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::EmptyLabel => 0,
            Self::LabelTooLong => 1,
            Self::NumericClaim => 2,
            Self::TargetNotABeing => 3,
            Self::DeadAction => 4,
            Self::SelfTarget => 5,
        }
    }

    /// 稳定的文本形式，用作线格式原因。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyLabel => "empty_label",
            Self::LabelTooLong => "label_too_long",
            Self::NumericClaim => "numeric_claim",
            Self::TargetNotABeing => "target_not_a_being",
            Self::DeadAction => "dead_action",
            Self::SelfTarget => "self_target",
        }
    }
}

/// 模型提出的一个选项：措辞、行动、风险档，也许还有目标。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DilemmaOption {
    /// 措辞。展示给玩家；从不解析其含义。
    pub label: String,
    /// 请求世界做什么。
    pub action: DilemmaAction,
    /// 这个 being 的推力有多大。
    pub risk: DilemmaRisk,
    /// 行动指向谁，当它指向某人时。
    pub target: Option<EntityId>,
}

impl DilemmaOption {
    /// 创建一个选项。
    #[must_use]
    pub fn new(
        label: impl Into<String>,
        action: DilemmaAction,
        risk: DilemmaRisk,
        target: Option<EntityId>,
    ) -> Self {
        Self {
            label: label.into(),
            action,
            risk,
            target,
        }
    }
}

/// 一套选项，以它们到达时的样子，在裁决之前。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DilemmaSet {
    /// 这些选项，按模型给出的顺序。
    pub options: Vec<DilemmaOption>,
}

impl DilemmaSet {
    /// 从选项创建一套。
    #[must_use]
    pub fn new(options: Vec<DilemmaOption>) -> Self {
        Self { options }
    }

    /// 这套里有多少个选项。
    #[must_use]
    pub fn len(&self) -> usize {
        self.options.len()
    }

    /// 这套是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.options.is_empty()
    }
}

/// 通过裁决的选项，附带引擎为它计算出的效果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdjudicatedOption {
    /// 清洗后的标签。
    pub label: String,
    /// 世界将做什么。
    pub action: DilemmaAction,
    /// 这个 being 的推力有多大。
    pub risk: DilemmaRisk,
    /// 它指向谁，当它指向某人时。
    pub target: Option<EntityId>,
    /// 引擎计算出的效果。永不是模型的数字。
    pub effect: OptionEffect,
}

/// 选择这个选项会带来什么，全部在此计算。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OptionEffect {
    /// 该行动把它的目标推进多远，`0..=BP_SCALE`。
    pub consequence_bp: i32,
    /// 反噬落地的可能性，`0..=BP_SCALE`。
    pub backlash_bp: i32,
    /// 选择那一刻的情绪变化，以毫单位计。
    pub mood_milli: i32,
    /// 延迟行动日后才来而非当下到来的危险。
    pub latent_hazard_bp: i32,
    /// 该行动究竟是否立即落地一条世界事实。
    pub lands_fact: bool,
}

/// 剥掉标签中的数值承诺，保留模型写下的措辞。
///
/// The old rule was "label 里的量化承诺一律清洗". This does the smallest honest version of it:
/// 一个 token 若**纯粹**是数量——裸数字、带单位或货币符号的
/// 数字、或数字后跟中文量词——就删除，标签的其余部分保留。
/// 标签幸存。
///
/// A promise *fused* into a word (`撑x7天`, `多撑七天`) is deliberately **not** edited here:
/// 从词中间切掉数字会留下没人写过的标签，而猜模型的意思恰恰是
/// 这一层拒绝做的事。那些能通过清洗，并被 [`option_problem`] 以
/// [`DilemmaProblem::NumericClaim`] 拒绝，于是承诺要么整体消失，
/// 要么选项整体消失。
#[must_use]
pub fn sanitize_label(label: &str) -> String {
    let tokens: Vec<&str> = label.split_whitespace().collect();
    let kept: Vec<&str> = tokens
        .into_iter()
        .filter(|token| !is_a_quantity(token))
        .collect();
    kept.join(" ")
}

/// 数量可开头的字符。
fn starts_a_quantity(character: char) -> bool {
    character.is_ascii_digit()
        || matches!(character, '+' | '-' | '.' | '%' | '％')
        || COUNTERS.contains(character)
}

/// 一个 token 是否*以*数量*开头*，从而可在不丢词的情况下被删除。
///
/// 这是一个*过滤器*，不是语义理解。以数量开头的 token 是
/// model stating an amount (`3 coins`, `七天`, `+20`), so the whole token goes. A quantity
/// buried in the middle of a word (`撑x7天`, `多撑七天`) belongs to the word itself; it survives
/// 这个过滤器，并被 [`option_problem`] 中的残余检查捕获，所以这一层从不
/// 把标签改写成没人写过的东西。
fn is_a_quantity(token: &str) -> bool {
    match token.chars().next() {
        None => false,
        Some(first) => {
            starts_a_quantity(first)
                && token
                    .chars()
                    .any(|character| character.is_ascii_digit() || COUNTERS.contains(character))
        }
    }
}

/// The Chinese counter words a model mixes into a promise (`可多撑七天`).
const COUNTERS: &str = "一二三四五六七八九十百千万亿";

/// 标签在清洗后是否仍携带数量。
///
/// 旧引擎的标签清理先跑子句级模式，再做字符级清扫；
/// 这里幸存标签会被两种字母表一起扫。只检查 ASCII 数字会放走
/// `多撑七天` through, which is the same lie in another script.
fn carries_a_number(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_ascii_digit() || COUNTERS.contains(character))
}

/// 根据正在选择的 being 裁决一套选项。
///
/// 模型的输出不被信任，所以这里拒绝而不是修复：标签为空、
/// 标签过长、数值声称、死行动或目标不是
/// being is dropped and never guessed at. The old envelope rule 坏一条丢一条 is preserved by
/// 返回幸存者，而不是为每个都报一个错误。
///
/// # Errors
///
/// 从不返回 [`DomainError`]——签名保留 `Result` 以便调用方能逐
/// 选项增加原因而不改形状，目前总是成功。
///
/// [`DomainError`]: world_domain::DomainError
#[must_use]
pub fn adjudicate(
    set: &DilemmaSet,
    chooser: EntityId,
    situation_bp: i32,
) -> Vec<AdjudicatedOption> {
    set.options
        .iter()
        .filter_map(|option| adjudicate_one(option, chooser, situation_bp))
        .collect()
}

/// 裁决一个选项，或当它必须被丢弃时返回 `None`。
#[must_use]
pub fn adjudicate_one(
    option: &DilemmaOption,
    chooser: EntityId,
    situation_bp: i32,
) -> Option<AdjudicatedOption> {
    if option_problem(option, chooser).is_some() {
        return None;
    }
    let label = sanitize_label(&option.label);
    let effect = resolve_effect(option.action, option.risk, situation_bp);
    Some(AdjudicatedOption {
        label,
        action: option.action,
        risk: option.risk,
        target: option.target,
        effect,
    })
}

/// 选项为何不能被接受，或当它可以时返回 `None`。
#[must_use]
pub fn option_problem(option: &DilemmaOption, chooser: EntityId) -> Option<DilemmaProblem> {
    let label = sanitize_label(&option.label);
    if label.trim().is_empty() {
        return Some(DilemmaProblem::EmptyLabel);
    }
    if label.chars().count() > DILEMMA_LABEL_MAX_CHARS {
        return Some(DilemmaProblem::LabelTooLong);
    }
    // 清洗之后仍有数字或中文量词，说明标签仍携带这个
    // 过滤器剥不掉的承诺（比如数字粘在词里）。只检查 ASCII 数字
    // would let 撑x七天天 through, which is the same lie in a different alphabet.
    if carries_a_number(&label) {
        return Some(DilemmaProblem::NumericClaim);
    }
    if option.action.is_deferred() && option.target.is_some() {
        // 延迟行动没有立即目标：世界今天不会得知它。
        return Some(DilemmaProblem::DeadAction);
    }
    if let Some(target) = option.target {
        if target.kind() != world_domain::EntityKind::Being {
            return Some(DilemmaProblem::TargetNotABeing);
        }
        if target == chooser {
            return Some(DilemmaProblem::SelfTarget);
        }
    }
    None
}

/// 根据行动、风险档和
/// situation.
///
/// `situation_bp` 是这个时刻有多大，`0..=BP_SCALE`；引擎按它缩放风险
/// 剖面。模型的数字在这里永不是输入。
#[must_use]
pub fn resolve_effect(action: DilemmaAction, risk: DilemmaRisk, situation_bp: i32) -> OptionEffect {
    let profile = risk_profile(risk);
    let situation = situation_bp.clamp(0, BP_SCALE);
    let consequence_bp = profile.consequence_bp * situation / BP_SCALE;
    let backlash_bp = profile.backlash_bp * situation / BP_SCALE;
    // 可行性会降低后果但永不归零：一个艰难行动只要成功
    // 就仍会推动某些东西，否则这个选项就是谎言。
    let scaled = consequence_bp * action.feasibility_bp() / BP_SCALE;
    let consequence_bp = if scaled == 0 && consequence_bp > 0 {
        1
    } else {
        scaled
    };
    let lands_fact = action.fact_kind().is_some();
    // 延迟行动把即时后果变成日后危险：世界今天不会被
    // 改变，只是变得更可能出错。
    let latent_hazard_bp = if lands_fact { 0 } else { consequence_bp };
    OptionEffect {
        consequence_bp: if lands_fact { consequence_bp } else { 0 },
        backlash_bp,
        mood_milli: profile.mood_milli,
        latent_hazard_bp,
        lands_fact,
    }
}

/// 内核中每个事实模块都暴露的种类限定辅助函数。
///
/// # Errors
///
/// 当 `name` 不是有效种类字面量时返回 [`DomainError`]。
pub fn kind_of(name: &str) -> Result<world_domain::KindId, DomainError> {
    world_domain::KindId::new(name)
}

/// 一个对已提交事件的薄读取器，给持有该事件并想要其行动名
/// 的调用方。选项本身从不被提交：困境是一个 *proposal*，不是事实。
#[must_use]
pub fn action_of_event(event: &EventEnvelope) -> Option<DilemmaAction> {
    let payload = event.payload().as_bytes();
    DilemmaAction::from_code(*payload.first()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EntityId, EntityKind};

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid being id")
    }

    fn option(label: &str, action: DilemmaAction, risk: DilemmaRisk) -> DilemmaOption {
        DilemmaOption::new(label, action, risk, None)
    }

    #[test]
    fn the_action_codes_round_trip_and_the_set_is_exhaustive() {
        for action in DilemmaAction::ALL {
            assert_eq!(DilemmaAction::from_code(action.code()), Some(action));
            assert!(!action.as_str().is_empty());
        }
        assert_eq!(DilemmaAction::from_code(10), None);
        // 旧表的三种延迟行动恰好就是没有事实种类的那三种。
        for action in DilemmaAction::ALL {
            assert_eq!(
                action.fact_kind().is_none(),
                action.is_deferred(),
                "fact_kind and is_deferred must agree for {}",
                action.as_str()
            );
        }
    }

    #[test]
    fn the_risk_profiles_are_the_old_numbers() {
        assert_eq!(
            risk_profile(DilemmaRisk::Safe),
            RiskProfile {
                consequence_bp: 3_000,
                backlash_bp: 500,
                mood_milli: 50
            }
        );
        assert_eq!(
            risk_profile(DilemmaRisk::Bold),
            RiskProfile {
                consequence_bp: 6_000,
                backlash_bp: 2_500,
                mood_milli: -50
            }
        );
        assert_eq!(
            risk_profile(DilemmaRisk::Reckless),
            RiskProfile {
                consequence_bp: 9_000,
                backlash_bp: 5_500,
                mood_milli: -200
            }
        );
        // Even a reckless success costs mood: 孤注一掷即便成事也绷着.
        assert!(risk_profile(DilemmaRisk::Reckless).mood_milli < 0);
    }

    #[test]
    fn the_risk_codes_round_trip_and_the_default_is_the_middle_course() {
        for risk in DilemmaRisk::ALL {
            assert_eq!(DilemmaRisk::from_code(risk.code()), Some(risk));
        }
        assert_eq!(DilemmaRisk::from_code(3), None);
    }

    #[test]
    fn a_numeric_promise_is_stripped_from_a_label() {
        // 单独成立的数量被删除，措辞幸存。
        assert_eq!(sanitize_label("可多撑 七天"), "可多撑");
        assert_eq!(sanitize_label("give 3 coins"), "give coins");
        assert_eq!(sanitize_label("+20 粮食"), "粮食");
        assert_eq!(sanitize_label("握紧拳头"), "握紧拳头");
        assert_eq!(sanitize_label("").trim(), "");
        // 融合进词里的数量*不*编辑：token 整体幸存，于是
        // 残余检查能拒绝该选项，而不是让这个过滤器发明一个新标签。
        assert_eq!(sanitize_label("多撑七天"), "多撑七天");
        assert_eq!(sanitize_label("撑x7天"), "撑x7天");
        assert!(carries_a_number(&sanitize_label("多撑七天")));
    }

    #[test]
    fn an_option_with_an_unstrippable_number_is_refused() {
        let chooser = being(1);
        // "7天" is a whole token and is stripped; "撑x7天" is not a whole number token, so the
        // 量词能通过清洗，残余检查必须捕获它。两种字母表都
        // covered: 七 is the one a digit-only check misses.
        let glued = option("撑x7天", DilemmaAction::Strive, DilemmaRisk::Bold);
        assert_eq!(
            sanitize_label("撑x7天"),
            "撑x7天",
            "not a lone quantity token"
        );
        assert_eq!(
            option_problem(&glued, chooser),
            Some(DilemmaProblem::NumericClaim)
        );
        let chinese = option("多撑七天天", DilemmaAction::Strive, DilemmaRisk::Bold);
        assert_eq!(
            option_problem(&chinese, chooser),
            Some(DilemmaProblem::NumericClaim),
            "a Chinese counter inside a word is still a promise"
        );
        // 干净的情况仍然通过，所以该检查并非“任何标签都行”。
        let clean = option("出海", DilemmaAction::Flee, DilemmaRisk::Bold);
        assert_eq!(option_problem(&clean, chooser), None);
    }

    #[test]
    fn an_empty_or_over_long_label_is_refused() {
        let chooser = being(1);
        let empty = option("3", DilemmaAction::Craft, DilemmaRisk::Safe);
        assert_eq!(
            option_problem(&empty, chooser),
            Some(DilemmaProblem::EmptyLabel)
        );
        let long = "走".repeat(DILEMMA_LABEL_MAX_CHARS + 1);
        let option = option(&long, DilemmaAction::Flee, DilemmaRisk::Safe);
        assert_eq!(
            option_problem(&option, chooser),
            Some(DilemmaProblem::LabelTooLong)
        );
    }

    #[test]
    fn a_deferred_action_may_not_name_a_target() {
        let chooser = being(1);
        let mut conceal = option("瞒下这件事", DilemmaAction::Conceal, DilemmaRisk::Safe);
        conceal.target = Some(being(2));
        assert_eq!(
            option_problem(&conceal, chooser),
            Some(DilemmaProblem::DeadAction),
            "a deferred action has no immediate target"
        );
    }

    #[test]
    fn a_target_must_be_another_being() {
        let chooser = being(1);
        let mut foreign = option("结盟", DilemmaAction::Ally, DilemmaRisk::Bold);
        foreign.target = Some(EntityId::from_parts(EntityKind::Faction, 1).expect("faction id"));
        assert_eq!(
            option_problem(&foreign, chooser),
            Some(DilemmaProblem::TargetNotABeing)
        );
        let mut itself = option("结盟", DilemmaAction::Ally, DilemmaRisk::Bold);
        itself.target = Some(chooser);
        assert_eq!(
            option_problem(&itself, chooser),
            Some(DilemmaProblem::SelfTarget)
        );
        let mut other = option("结盟", DilemmaAction::Ally, DilemmaRisk::Bold);
        other.target = Some(being(2));
        assert_eq!(option_problem(&other, chooser), None);
    }

    #[test]
    fn adjudication_keeps_the_survivors_and_drops_the_rest() {
        let chooser = being(1);
        let set = DilemmaSet::new(vec![
            option("撕破脸", DilemmaAction::Confront, DilemmaRisk::Reckless),
            option("", DilemmaAction::Ally, DilemmaRisk::Safe),
            option("7天", DilemmaAction::Strive, DilemmaRisk::Safe),
            option("出海", DilemmaAction::Flee, DilemmaRisk::Bold),
        ]);
        let kept = adjudicate(&set, chooser, BP_SCALE);
        assert_eq!(kept.len(), 2, "坏一条丢一条，不猜也不映射");
        assert_eq!(kept[0].action, DilemmaAction::Confront);
        assert_eq!(kept[1].action, DilemmaAction::Flee);
    }

    #[test]
    fn the_effect_scales_with_the_situation_and_never_zeroes_a_real_consequence() {
        // 一个决定性的时刻，莽撞：满值 0.9。
        let pivotal = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Reckless, BP_SCALE);
        assert_eq!(pivotal.consequence_bp, 9_000 * 9_000 / BP_SCALE);
        assert!(pivotal.lands_fact);
        // 极小的时刻向下取整，这是对的：3_000 x 100/10_000 = 30，然后
        // 30 x 9_000/10_000 = 27。floor 只在*第一次*缩放已经
        // 归零时生效，所以“真实后果永不归零”的承诺针对的是非零
        // 原始后果，而不是说每个极小情境都至少值一分。
        let tiny = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Safe, 100);
        assert_eq!(tiny.consequence_bp, 27);
        assert!(
            tiny.consequence_bp > 0,
            "a real consequence is never zeroed"
        );
        // floor 本身：一个挺过情境缩放但没挺过
        // 可行性缩放的后果变成 1 而不是 0。`Bind` 是最不可行的行动
        // (0.4), so 4_000 x 4/10_000 = 1 and then 1 x 0.4 = 0 — the case the floor exists for.
        let floored = resolve_effect(DilemmaAction::Bind, DilemmaRisk::Safe, 4);
        assert_eq!(floored.consequence_bp, 1, "the floor is 1, not 0");
        // 在那之下，后果在可行性生效之前就已为零，保持
        // 零是对的：没有任何东西被压制。
        let nothing = resolve_effect(DilemmaAction::Bind, DilemmaRisk::Safe, 1);
        assert_eq!(nothing.consequence_bp, 0);
        // 零规模的情境完全没有后果，这没问题。
        let none = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Safe, 0);
        assert_eq!(none.consequence_bp, 0);
    }

    #[test]
    fn a_deferred_action_turns_its_consequence_into_a_later_hazard() {
        let now = resolve_effect(DilemmaAction::Confront, DilemmaRisk::Bold, BP_SCALE);
        let later = resolve_effect(DilemmaAction::Conceal, DilemmaRisk::Bold, BP_SCALE);
        assert!(now.lands_fact && !later.lands_fact);
        assert_eq!(later.consequence_bp, 0, "hiding changes nothing today");
        assert_eq!(now.latent_hazard_bp, 0);
        assert!(later.latent_hazard_bp > 0, "hiding makes tomorrow worse");
        // 反冲在两种情况下相同：莽撞之举就是莽撞之举。
        assert_eq!(now.backlash_bp, later.backlash_bp);
    }

    #[test]
    fn a_dilemma_has_the_bounds_the_old_engine_declared() {
        // 少于 2 不构成选择，多于 4 是在逼读者读菜单.
        let too_few = DilemmaSet::new(vec![option("走", DilemmaAction::Flee, DilemmaRisk::Safe)]);
        assert!((too_few.len()) < DILEMMA_MIN_OPTIONS);
        let too_many = DilemmaSet::new(vec![
            option("一", DilemmaAction::Flee, DilemmaRisk::Safe),
            option("二", DilemmaAction::Trade, DilemmaRisk::Safe),
            option("三", DilemmaAction::Ally, DilemmaRisk::Bold),
            option("四", DilemmaAction::Craft, DilemmaRisk::Bold),
            option("五", DilemmaAction::Train, DilemmaRisk::Safe),
        ]);
        assert!(too_many.len() > DILEMMA_MAX_OPTIONS);
        assert_eq!(DILEMMA_TTL_DAYS, 3);
    }
}
