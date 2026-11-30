//! 外交：派系之间的使节、联姻同盟与条约（CAP-066）。
//!
//! 这是 [`crate::systems::diplomacy_system`] 背后的事实层。关系**不是**
//! 字段：[`crate::state::WorldState`] 没有关系表，派系也没有立场，因此
//! 「派系一和派系二今天彼此怎么看」是对使节记录的折账。
//!
//! # 移植过来的旧表
//!
//! 旧引擎每季（`SEASON_DAYS = 90`）审视每一对派系，并可能
//! 采取六种行动之一：和平、同盟、联姻、援助、朝贡与胁迫。它发出
//! 一条使节事实，再单独发出一条携带结果的使节结果事实。本移植保留全部六种
//! 行动、季节时钟、两种事实 kind、中性漂移以及「长久沉默终结
//! 协约」阈值；可变的 `relations` 映射变成一次折账。
//!
//! # 折账所编码的两条规则
//!
//! * **无人交谈时关系向中性衰减。** 旧引擎每个无人说话的季节把一对派系向零
//!   向零移动两点，并在沉默后把任何比中性更暖的关系丢掉。
//!   沉默 [`NO_CONTACT_THRESHOLD_SEASONS`] 季之后，两者都由
//!   [`DiplomacyLedger::relation_between`] 复现 —— 它是该对历史与日期的纯函数。
//! * **条约比使节活得更久。** 联姻或同盟是自身的事实，没有
//!   到期，因此折账能区分「他们第三年结婚」与「他们第三年
//!   three".
//!
//! # 替代处理
//!
//! * **财富没有字段。** 旧引擎中 `aid` 与 `tribute` 在派系之间转移金钱；
//!   这里派系没有钱袋，因此该行动被记录为已声明的意图，国库
//!   效果留给调用方 —— 本模块不移动它无法归属的钱。
//! * **联姻需要两个 being。** 王室联姻从每个派系各点名一个 being
//!   （[`Marriage`]），按以下方式确定性选出
//!   [`lowest_living_member`] 给出的最低存活成员；不隐含任何家族结构，因为 [`crate::state::Being`]
//!   没有亲属。
//!
//! # 确定性
//!
//! 派系按标识符顺序访问，配对按 `(low, high)` 顺序，因此季节
//! 审视是一次确定性扫描；唯一的随机性来自所属系统的、按键分键的流。
//! pair.

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, Tick};

use crate::politics::{LEDGER_WINDOW_YEARS, event_matches, faction_at, id_at, word4};
use crate::state::WorldState;

/// 事实 kind：派出了一名使节。
pub const EVENT_KIND_ENVOY_SENT: &str = "diplomacy.envoy_sent";
/// 事实 kind：使节的使命有了结果。
pub const EVENT_KIND_ENVOY_RESULT: &str = "diplomacy.envoy_result";
/// 事实 kind：达成了一桩联姻。
pub const EVENT_KIND_MARRIAGE: &str = "diplomacy.marriage";
/// 事实 kind：签署了一项条约。
pub const EVENT_KIND_TREATY: &str = "diplomacy.treaty";

/// 365 天历的近似季长；外交关系实际按 `days_per_year` 的比例分季，不用这个常量做边界。
pub const SEASON_DAYS: u32 = 91;

/// 无接触的一个季节里关系向中性移动多少。
pub const NEUTRAL_DRIFT_PER_SEASON: i16 = 2;

/// 沉默多少季会取消一段比中性更暖的关系。
pub const NO_CONTACT_THRESHOLD_SEASONS: u32 = 4;

/// 外交存在所需的最少派系数。
pub const MIN_FACTIONS_FOR_DIPLOMACY: usize = 2;

/// 一次折账保留的使节记录上限。
pub const MAX_ENVOY_HISTORY: usize = 200;

/// 一次折账保留的联姻与条约记录上限。
pub const MAX_TREATY_HISTORY: usize = 200;

/// 每 tick 至多写入的使节使命数。
pub const MAX_ENVOYS_PER_TICK: usize = 2;

/// 每 tick 至多写入的联姻与条约记录数。
pub const MAX_AGREEMENTS_PER_TICK: usize = 1;

/// 关系能冷到的最低值。
pub const RELATION_MIN: i16 = -100;

/// 关系能暖到的最高值。
pub const RELATION_MAX: i16 = 100;

/// 关系处于或低于此值时，一对派系是敌对的。
pub const HOSTILE_THRESHOLD: i16 = -25;

/// 关系处于或高于此值时，一对派系是友好的。
pub const FRIENDLY_THRESHOLD: i16 = 40;

/// 关系处于或高于此值时，同盟成为可能。
pub const ALLIANCE_THRESHOLD: i16 = 60;

/// 派出使节的 payload 长度：pair、action、day。
pub const ENVOY_LEN: usize = 16 + 16 + 1 + 4;

/// 使节结果的 payload 长度：pair、result、day。
pub const ENVOY_RESULT_LEN: usize = 16 + 16 + 1 + 4;

/// 联姻的 payload 长度：pair、两个 being、day。
pub const MARRIAGE_LEN: usize = 16 + 16 + 16 + 16 + 4;

/// 条约的 payload 长度：pair、action、day。
pub const TREATY_LEN: usize = 16 + 16 + 1 + 4;

/// 使节被派去做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DiplomacyAction {
    /// 提议或确认和平。
    Peace,
    /// 提议长期同盟。
    Alliance,
    /// 提议联姻。
    Marriage,
    /// 提供物质援助。
    Aid,
    /// 献上朝贡。
    Tribute,
    /// 以威胁要求臣服。
    Coerce,
}

impl DiplomacyAction {
    /// 每个变体，按代码顺序。
    pub const ALL: [Self; 6] = [
        Self::Peace,
        Self::Alliance,
        Self::Marriage,
        Self::Aid,
        Self::Tribute,
        Self::Coerce,
    ];

    /// 稳定的字节代码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Peace => 0,
            Self::Alliance => 1,
            Self::Marriage => 2,
            Self::Aid => 3,
            Self::Tribute => 4,
            Self::Coerce => 5,
        }
    }

    /// 解码字节代码，封闭集合之外为 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Peace),
            1 => Some(Self::Alliance),
            2 => Some(Self::Marriage),
            3 => Some(Self::Aid),
            4 => Some(Self::Tribute),
            5 => Some(Self::Coerce),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Peace => "peace",
            Self::Alliance => "alliance",
            Self::Marriage => "marriage",
            Self::Aid => "aid",
            Self::Tribute => "tribute",
            Self::Coerce => "coerce",
        }
    }

    /// 该行动落地时施加的关系变化。
    ///
    /// 胁迫是唯一消耗声望的行动；援助与朝贡是适度的增益；
    /// 同盟或联姻是最强的（除了一无所有）。这些数字是旧
    /// 引擎的意图在一处表达，而不是散落在 switch 里。
    pub const fn relation_delta(self) -> i16 {
        match self {
            Self::Peace => 8,
            Self::Alliance => 20,
            Self::Marriage => 25,
            Self::Aid => 12,
            Self::Tribute => 6,
            Self::Coerce => -18,
        }
    }
}

/// 使节的使命如何结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EnvoyResult {
    /// 对方同意了。
    Accepted,
    /// 对方拒绝了。
    Refused,
    /// 使节从未抵达。
    Lost,
}

impl EnvoyResult {
    /// 每个变体，按代码顺序。
    pub const ALL: [Self; 3] = [Self::Accepted, Self::Refused, Self::Lost];

    /// 稳定的字节代码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Accepted => 0,
            Self::Refused => 1,
            Self::Lost => 2,
        }
    }

    /// 解码字节代码，封闭集合之外为 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Accepted),
            1 => Some(Self::Refused),
            2 => Some(Self::Lost),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Refused => "refused",
            Self::Lost => "lost",
        }
    }

    /// 该使命是否改变了什么。
    pub const fn landed(self) -> bool {
        matches!(self, Self::Accepted)
    }
}

/// 一次使节使命：`from` 在 `day` 向 `to` 派出了一次 `action`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Envoy {
    /// 派出方派系；始终是配对中较低的标识符。
    pub from: EntityId,
    /// 接收方派系；始终是配对中较高的标识符。
    pub to: EntityId,
    /// 使节被派去做什么。
    pub action: DiplomacyAction,
    /// 该使命的本地日。
    pub day: u32,
}

impl Envoy {
    /// 把本事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ENVOY_LEN);
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.push(self.action.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一名使节，当 kind、长度或某值不对时为 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_ENVOY_SENT, ENVOY_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let from = faction_at(payload, 0)?;
        let to = faction_at(payload, 16)?;
        if from >= to {
            return None;
        }
        Some(Self {
            from,
            to,
            action: DiplomacyAction::from_code(payload[32])?,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }

    /// 该使命是否发生在 `a` 与 `b` 之间（任一方向）。
    pub fn involves(&self, a: EntityId, b: EntityId) -> bool {
        (self.from == a && self.to == b) || (self.from == b && self.to == a)
    }
}

/// 一条使节结果：两个派系之间的使命在 `day` 以 `result` 结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EnvoyOutcome {
    /// 配对，低标识符在前。
    pub pair: (EntityId, EntityId),
    /// 使命如何结束。
    pub result: EnvoyResult,
    /// 结果的本地日。
    pub day: u32,
}

impl EnvoyOutcome {
    /// 把本事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ENVOY_RESULT_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.push(self.result.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一个结果，当 kind、长度或某值不对时为 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_ENVOY_RESULT, ENVOY_RESULT_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let first = faction_at(payload, 0)?;
        let second = faction_at(payload, 16)?;
        if first >= second {
            return None;
        }
        Some(Self {
            pair: (first, second),
            result: EnvoyResult::from_code(payload[32])?,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }

    /// 该结果是否关于配对 `(a, b)`（任一方向）。
    pub fn about(&self, a: EntityId, b: EntityId) -> bool {
        (self.pair.0 == a && self.pair.1 == b) || (self.pair.0 == b && self.pair.1 == a)
    }
}

/// 两个派系之间的一桩联姻，各点名一个 being。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Marriage {
    /// 配对，低标识符在前。
    pub pair: (EntityId, EntityId),
    /// 低标识符派系所献出的 being。
    pub first: EntityId,
    /// 高标识符派系所献出的 being。
    pub second: EntityId,
    /// 联姻的本地日。
    pub day: u32,
}

impl Marriage {
    /// 把本事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(MARRIAGE_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.extend_from_slice(&self.first.raw().to_le_bytes());
        payload.extend_from_slice(&self.second.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一桩联姻，当 kind、长度或某值不对时为 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_MARRIAGE, MARRIAGE_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let first_faction = faction_at(payload, 0)?;
        let second_faction = faction_at(payload, 16)?;
        if first_faction >= second_faction {
            return None;
        }
        let first = id_at(payload, 32)?;
        let second = id_at(payload, 48)?;
        if first.kind() != EntityKind::Being
            || second.kind() != EntityKind::Being
            || first == second
        {
            return None;
        }
        Some(Self {
            pair: (first_faction, second_faction),
            first,
            second,
            day: u32::from_le_bytes(word4(payload, 64)),
        })
    }

    /// 该联姻是否联结配对 `(a, b)`（任一方向）。
    pub fn joins(&self, a: EntityId, b: EntityId) -> bool {
        (self.pair.0 == a && self.pair.1 == b) || (self.pair.0 == b && self.pair.1 == a)
    }
}

/// 两个派系之间的一项长期条约。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Treaty {
    /// 配对，低标识符在前。
    pub pair: (EntityId, EntityId),
    /// 这是哪一种条约。
    pub action: DiplomacyAction,
    /// 签署它的本地日。
    pub day: u32,
}

impl Treaty {
    /// 把本事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TREATY_LEN);
        payload.extend_from_slice(&self.pair.0.raw().to_le_bytes());
        payload.extend_from_slice(&self.pair.1.raw().to_le_bytes());
        payload.push(self.action.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一项条约，当 kind、长度或某值不对时为 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_TREATY, TREATY_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let first = faction_at(payload, 0)?;
        let second = faction_at(payload, 16)?;
        if first >= second {
            return None;
        }
        let action = DiplomacyAction::from_code(payload[32])?;
        // 只有和平与同盟是长期协议；其余四种是使命，
        // 把一次侵袭登记为条约会让它比自己的使节活得更久。
        if !matches!(action, DiplomacyAction::Peace | DiplomacyAction::Alliance) {
            return None;
        }
        Some(Self {
            pair: (first, second),
            action,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }
}

/// 两个派系之间的关系，夹取到 [`RELATION_MIN`]`..=`[`RELATION_MAX`]。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Relation(i16);

impl Relation {
    /// 中性关系。
    pub const NEUTRAL: Self = Self(0);

    /// 构造一个关系，夹取到合法范围而不是拒绝。
    pub const fn new(points: i16) -> Self {
        if points < RELATION_MIN {
            Self(RELATION_MIN)
        } else if points > RELATION_MAX {
            Self(RELATION_MAX)
        } else {
            Self(points)
        }
    }

    /// 刻度上的点数。
    pub const fn points(self) -> i16 {
        self.0
    }

    /// 把 `step` 点向中性移动，绝不越过。
    pub const fn drift_toward_neutral(self, step: i16) -> Self {
        let step = if step < 0 { 0 } else { step };
        if self.0 == 0 {
            return Self::NEUTRAL;
        }
        if self.0 > 0 {
            Self::new(self.0.saturating_sub(step))
        } else {
            Self::new(self.0.saturating_add(step))
        }
    }

    /// 该关系是否敌对。
    pub const fn hostile(self) -> bool {
        self.0 <= HOSTILE_THRESHOLD
    }

    /// 该关系是否友好。
    pub const fn friendly(self) -> bool {
        self.0 >= FRIENDLY_THRESHOLD
    }

    /// 在该关系下同盟是否可能。
    pub const fn alliance_ready(self) -> bool {
        self.0 >= ALLIANCE_THRESHOLD
    }
}

/// 配对键：较小的标识符在前，使 `(a, b)` 与 `(b, a)` 折到一起。
pub fn pair_key(a: EntityId, b: EntityId) -> (EntityId, EntityId) {
    if a <= b { (a, b) } else { (b, a) }
}

/// 从已提交日志折出的账。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiplomacyLedger {
    /// 按提交顺序的每一次使节使命。
    pub envoys: Vec<Envoy>,
    /// 按提交顺序的每一个使节结果。
    pub outcomes: Vec<EnvoyOutcome>,
    /// 按提交顺序的每一桩联姻。
    pub marriages: Vec<Marriage>,
    /// 按提交顺序的每一项条约。
    pub treaties: Vec<Treaty>,
    /// 每一对派系最后接触的本地日。
    pub last_contact: BTreeMap<(EntityId, EntityId), u32>,
}

impl DiplomacyLedger {
    /// 两个派系在本地日 `day` 的关系。
    ///
    /// 该值是截至 `day` 所有落地使命之和，减去自最后接触以来每个季节
    /// 的漂移，再夹取到合法范围。沉默达
    /// [`NO_CONTACT_THRESHOLD_SEASONS`] 季的配对无论曾经如何都读作中性。
    ///
    /// 这个无历法参数的重载按默认 365 天历计算；需要读取 360/366 天世界时用
    /// [`Self::relation_between_on_calendar`]。
    pub fn relation_between(&self, a: EntityId, b: EntityId, day: u32) -> Relation {
        self.relation_between_on_calendar(a, b, day, 365)
    }

    /// 两个派系在本地日 `day` 的关系，季节边界按 `days_per_year` 的比例。
    pub fn relation_between_on_calendar(
        &self,
        a: EntityId,
        b: EntityId,
        day: u32,
        days_per_year: u32,
    ) -> Relation {
        let pair = pair_key(a, b);
        let mut points: i16 = 0;
        for outcome in &self.outcomes {
            if outcome.about(pair.0, pair.1) && outcome.day <= day && outcome.result.landed() {
                points = points.saturating_add(self.action_delta_for(pair, outcome.day));
            }
        }
        let last = self.last_contact.get(&pair).copied().unwrap_or(0);
        let seasons_silent = seasons_between_on_calendar(last, day, days_per_year);
        if seasons_silent >= NO_CONTACT_THRESHOLD_SEASONS {
            return Relation::NEUTRAL;
        }
        let drift = i16::try_from(seasons_silent).unwrap_or(i16::MAX);
        Relation::new(points).drift_toward_neutral(drift.saturating_mul(NEUTRAL_DRIFT_PER_SEASON))
    }

    /// `pair` 在 `day` 落地的那次使命的关系变化，若无则为零。
    fn action_delta_for(&self, pair: (EntityId, EntityId), day: u32) -> i16 {
        self.envoys
            .iter()
            .find(|envoy| envoy.day == day && envoy.from == pair.0 && envoy.to == pair.1)
            .map_or(0, |envoy| envoy.action.relation_delta())
    }

    /// 该对是否有长期和平条约。
    pub fn at_peace(&self, a: EntityId, b: EntityId) -> bool {
        let pair = pair_key(a, b);
        self.treaties
            .iter()
            .any(|treaty| treaty.pair == pair && treaty.action == DiplomacyAction::Peace)
    }

    /// 该对是否结盟。
    pub fn allied(&self, a: EntityId, b: EntityId) -> bool {
        let pair = pair_key(a, b);
        self.treaties
            .iter()
            .any(|treaty| treaty.pair == pair && treaty.action == DiplomacyAction::Alliance)
    }

    /// 该对是否由联姻联结。
    pub fn married(&self, a: EntityId, b: EntityId) -> bool {
        self.marriages.iter().any(|marriage| marriage.joins(a, b))
    }

    /// 该对是否在自 `year_start_day` 起的本地年派出过使节。
    pub fn envoy_this_year(
        &self,
        a: EntityId,
        b: EntityId,
        year_start_day: u32,
        days_per_year: u32,
    ) -> bool {
        self.envoys.iter().any(|envoy| {
            envoy.involves(a, b)
                && envoy.day >= year_start_day
                && envoy.day < year_start_day.saturating_add(days_per_year)
        })
    }

    /// 自 `year_start_day` 起的本地年内派出过使节的每一对。
    pub fn contacted_in(
        &self,
        year_start_day: u32,
        days_per_year: u32,
    ) -> Vec<(EntityId, EntityId)> {
        let end = year_start_day.saturating_add(days_per_year);
        let mut pairs: Vec<(EntityId, EntityId)> = self
            .envoys
            .iter()
            .filter(|envoy| envoy.day >= year_start_day && envoy.day < end)
            .map(|envoy| (envoy.from, envoy.to))
            .collect();
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    }

    /// 从未接触过的每一对，低标识符在前。
    pub fn uncontacted(&self, factions: &[EntityId]) -> Vec<(EntityId, EntityId)> {
        let mut pairs = Vec::new();
        for (index, first) in factions.iter().enumerate() {
            for second in factions.iter().skip(index + 1) {
                let pair = pair_key(*first, *second);
                if !self.last_contact.contains_key(&pair) {
                    pairs.push(pair);
                }
            }
        }
        pairs
    }
}

/// `from_day` 与 `to_day` 相隔多少个整季节（默认 365 天历）。
pub const fn seasons_between(from_day: u32, to_day: u32) -> u32 {
    seasons_between_on_calendar(from_day, to_day, 365)
}

/// `from_day` 与 `to_day` 相隔多少个整季节，按 `days_per_year` 的比例。
pub const fn seasons_between_on_calendar(from_day: u32, to_day: u32, days_per_year: u32) -> u32 {
    if days_per_year == 0 {
        return 0;
    }
    season_ordinal(to_day, days_per_year).saturating_sub(season_ordinal(from_day, days_per_year))
}

/// 绝对日所在的季序号；跨年时每年加四。
pub const fn season_ordinal(day: u32, days_per_year: u32) -> u32 {
    if days_per_year == 0 {
        return 0;
    }
    let year = day / days_per_year;
    let day_of_year = day % days_per_year;
    let mut quarter = day_of_year.saturating_mul(4) / days_per_year;
    if quarter > 3 {
        quarter = 3;
    }
    year.saturating_mul(4).saturating_add(quarter)
}

/// 本地日 `day` 是否是一季的第一天。
///
/// 时钟一年四季，因此审视发生在本地历法的每个季度边界，
/// 包括一年的第一天。365 天历的边界是 0/91/182/273，最后一段多一天。
pub fn is_season_start(day: u32, days_per_year: u32) -> bool {
    if days_per_year < 4 {
        return false;
    }
    let day_of_year = day % days_per_year;
    let quarter = days_per_year / 4;
    quarter > 0 && day_of_year.is_multiple_of(quarter)
}

/// `faction` 中最低的存活成员，无成员时为 `None`。
pub fn lowest_living_member(state: &WorldState, faction: EntityId) -> Option<EntityId> {
    if crate::society::faction_members(state, faction) == 0 {
        return None;
    }
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .filter(|being| crate::society::faction_of(state, being.id) == Some(faction))
        .map(|being| being.id)
        .min()
}

/// 派出使节的事实 kind。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_ENVOY_SENT`](EVENT_KIND_ENVOY_SENT)。
pub fn envoy_sent_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_ENVOY_SENT)
}

/// 使节结果的事实 kind。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_ENVOY_RESULT`](EVENT_KIND_ENVOY_RESULT)。
pub fn envoy_result_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_ENVOY_RESULT)
}

/// 联姻的事实 kind。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_MARRIAGE`](EVENT_KIND_MARRIAGE)。
pub fn marriage_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_MARRIAGE)
}

/// 条约的事实 kind。
///
/// # Errors
///
/// 参见 [`EVENT_KIND_TREATY`](EVENT_KIND_TREATY)。
pub fn treaty_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TREATY)
}
/// 从 `state` 的已提交日志折出外交账。
///
/// 使节往来是流事实，只读取 `now` 之前 [`LEDGER_WINDOW_YEARS`] 内的部分；联姻与
/// 条约是永久的，读取整份日志。每个列表至多保留其 `MAX_*` 条最新
/// records.
pub fn ledger(state: &WorldState, now: Tick) -> DiplomacyLedger {
    let days_per_year = u32::try_from(crate::culture::days_per_year(state)).unwrap_or(u32::MAX);
    let day_now = crate::culture::day_of(state, now);
    let window = u32::try_from(LEDGER_WINDOW_YEARS)
        .unwrap_or(u32::MAX)
        .saturating_mul(days_per_year);
    let window_start = day_now.saturating_sub(window);

    let mut folded = DiplomacyLedger::default();
    for event in state.narrative.folded_events() {
        match event.kind().as_str() {
            EVENT_KIND_ENVOY_SENT => {
                if let Some(envoy) = Envoy::from_event(event)
                    && envoy.day >= window_start
                {
                    {
                        folded
                            .last_contact
                            .entry(pair_key(envoy.from, envoy.to))
                            .and_modify(|day| *day = (*day).max(envoy.day))
                            .or_insert(envoy.day);
                        folded.envoys.push(envoy);
                    }
                }
            }
            EVENT_KIND_ENVOY_RESULT => {
                if let Some(outcome) = EnvoyOutcome::from_event(event)
                    && outcome.day >= window_start
                {
                    folded.outcomes.push(outcome);
                }
            }
            EVENT_KIND_MARRIAGE => {
                if let Some(marriage) = Marriage::from_event(event) {
                    folded.marriages.push(marriage);
                }
            }
            EVENT_KIND_TREATY => {
                if let Some(treaty) = Treaty::from_event(event) {
                    folded.treaties.push(treaty);
                }
            }
            _ => {}
        }
    }
    trim_to_newest(&mut folded.envoys, MAX_ENVOY_HISTORY);
    trim_to_newest(&mut folded.outcomes, MAX_ENVOY_HISTORY);
    trim_to_newest(&mut folded.marriages, MAX_TREATY_HISTORY);
    trim_to_newest(&mut folded.treaties, MAX_TREATY_HISTORY);
    folded
}

/// 只保留 `list` 最新的 `cap` 条记录。
fn trim_to_newest<T>(list: &mut Vec<T>, cap: usize) {
    let excess = list.len().saturating_sub(cap);
    if excess > 0 {
        list.drain(..excess);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EventActor, EventId, EventSequence, KindId, Payload, Tick, WorldId};

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("faction")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("being")
    }

    fn envelope(kind: &str, payload: &[u8]) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(3),
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(crate::systems::diplomacy_system::SYSTEM_ID),
            faction(1),
            Payload::new(payload.to_vec()),
            None,
        )
    }

    #[test]
    fn the_action_table_is_closed_and_round_trips() {
        for action in DiplomacyAction::ALL {
            assert_eq!(DiplomacyAction::from_code(action.code()), Some(action));
            assert!(!action.as_str().is_empty());
        }
        assert_eq!(DiplomacyAction::from_code(6), None);
        for result in EnvoyResult::ALL {
            assert_eq!(EnvoyResult::from_code(result.code()), Some(result));
        }
        assert_eq!(EnvoyResult::from_code(3), None);
    }

    #[test]
    fn coercion_is_the_only_action_that_costs_standing() {
        for action in DiplomacyAction::ALL {
            let delta = action.relation_delta();
            if action == DiplomacyAction::Coerce {
                assert!(delta < 0);
            } else {
                assert!(delta > 0, "{} must warm the pair", action.as_str());
            }
        }
    }

    #[test]
    fn an_envoy_round_trips_and_refuses_a_reversed_pair() {
        let envoy = Envoy {
            from: faction(1),
            to: faction(2),
            action: DiplomacyAction::Aid,
            day: 40,
        };
        let payload = envoy.to_payload();
        assert_eq!(payload.len(), ENVOY_LEN);
        assert_eq!(
            Envoy::from_event(&envelope(EVENT_KIND_ENVOY_SENT, &payload)),
            Some(envoy)
        );

        let reversed = Envoy {
            from: faction(2),
            to: faction(1),
            ..envoy
        };
        assert_eq!(
            Envoy::from_event(&envelope(EVENT_KIND_ENVOY_SENT, &reversed.to_payload())),
            None,
            "the pair is stored low-first, so a high-first envoy is not a fact"
        );
    }

    #[test]
    fn a_marriage_round_trips_and_needs_two_distinct_beings() {
        let marriage = Marriage {
            pair: (faction(1), faction(2)),
            first: being(5),
            second: being(6),
            day: 40,
        };
        let payload = marriage.to_payload();
        assert_eq!(payload.len(), MARRIAGE_LEN);
        assert_eq!(
            Marriage::from_event(&envelope(EVENT_KIND_MARRIAGE, &payload)),
            Some(marriage)
        );

        let mut broken = payload.clone();
        broken[32..48].copy_from_slice(&faction(9).raw().to_le_bytes());
        assert_eq!(
            Marriage::from_event(&envelope(EVENT_KIND_MARRIAGE, &broken)),
            None,
            "a marriage names beings, not factions"
        );

        let mut same = payload;
        same[48..64].copy_from_slice(&being(5).raw().to_le_bytes());
        assert_eq!(
            Marriage::from_event(&envelope(EVENT_KIND_MARRIAGE, &same)),
            None,
            "nobody marries themselves"
        );
    }

    #[test]
    fn only_peace_and_alliance_are_treaties() {
        for action in [DiplomacyAction::Peace, DiplomacyAction::Alliance] {
            let treaty = Treaty {
                pair: (faction(1), faction(2)),
                action,
                day: 3,
            };
            assert_eq!(
                Treaty::from_event(&envelope(EVENT_KIND_TREATY, &treaty.to_payload())),
                Some(treaty)
            );
        }
        for action in [
            DiplomacyAction::Marriage,
            DiplomacyAction::Aid,
            DiplomacyAction::Tribute,
            DiplomacyAction::Coerce,
        ] {
            let treaty = Treaty {
                pair: (faction(1), faction(2)),
                action,
                day: 3,
            };
            assert_eq!(
                Treaty::from_event(&envelope(EVENT_KIND_TREATY, &treaty.to_payload())),
                None,
                "{} is a mission, not a standing treaty",
                action.as_str()
            );
        }
    }

    #[test]
    fn the_relation_scale_clamps_and_drifts_without_overshooting() {
        assert_eq!(Relation::new(500).points(), RELATION_MAX);
        assert_eq!(Relation::new(-500).points(), RELATION_MIN);
        assert_eq!(Relation::NEUTRAL.drift_toward_neutral(5).points(), 0);
        assert_eq!(Relation::new(10).drift_toward_neutral(3).points(), 7);
        assert_eq!(Relation::new(-10).drift_toward_neutral(3).points(), -7);
        assert_eq!(Relation::new(10).drift_toward_neutral(-1).points(), 10);
        assert!(Relation::new(-40).hostile());
        assert!(Relation::new(45).friendly());
        assert!(Relation::new(65).alliance_ready());
    }

    #[test]
    fn silence_cancels_a_relation() {
        let ledger = DiplomacyLedger::default();
        assert_eq!(
            ledger.relation_between(faction(1), faction(2), 0),
            Relation::NEUTRAL
        );
    }

    #[test]
    fn a_landed_mission_warms_the_pair_until_the_silence_rule_bites() {
        let envoy = Envoy {
            from: faction(1),
            to: faction(2),
            action: DiplomacyAction::Marriage,
            day: 10,
        };
        let outcome = EnvoyOutcome {
            pair: (faction(1), faction(2)),
            result: EnvoyResult::Accepted,
            day: 10,
        };
        let ledger = DiplomacyLedger {
            envoys: vec![envoy],
            outcomes: vec![outcome],
            last_contact: [(pair_key(faction(1), faction(2)), 10u32)]
                .into_iter()
                .collect(),
            ..DiplomacyLedger::default()
        };
        assert_eq!(
            ledger.relation_between(faction(1), faction(2), 10).points(),
            DiplomacyAction::Marriage.relation_delta()
        );
        // 两个季节后，四点漂移已被扣掉。
        assert_eq!(
            ledger
                .relation_between(faction(1), faction(2), 10 + 2 * SEASON_DAYS)
                .points(),
            DiplomacyAction::Marriage.relation_delta() - 4
        );
        // 越过沉默阈值后，该对再次读作中性。
        assert_eq!(
            ledger
                .relation_between(faction(1), faction(2), 10 + 5 * SEASON_DAYS)
                .points(),
            0
        );
    }

    #[test]
    fn only_an_acceptance_warms_the_pair() {
        // 被拒绝或丢失的使命是发生过却未改变任何东西的接触。
        // 区别在于 `EnvoyResult::landed`，因此必须在这里钉住：把它放宽为
        // 「任何答复」会让一次冷落算作让步，而其他测试都不会察觉。
        for result in EnvoyResult::ALL {
            let envoy = Envoy {
                from: faction(1),
                to: faction(2),
                action: DiplomacyAction::Alliance,
                day: 10,
            };
            let outcome = EnvoyOutcome {
                pair: (faction(1), faction(2)),
                result,
                day: 10,
            };
            let ledger = DiplomacyLedger {
                envoys: vec![envoy],
                outcomes: vec![outcome],
                last_contact: [(pair_key(faction(1), faction(2)), 10u32)]
                    .into_iter()
                    .collect(),
                ..DiplomacyLedger::default()
            };
            let points = ledger.relation_between(faction(1), faction(2), 10).points();
            let expected = if result == EnvoyResult::Accepted {
                DiplomacyAction::Alliance.relation_delta()
            } else {
                0
            };
            assert_eq!(
                points,
                expected,
                "{} must score {}",
                result.as_str(),
                expected
            );
        }
    }

    #[test]
    fn a_season_boundary_is_a_quarter_of_the_year() {
        assert!(is_season_start(0, 360));
        assert!(is_season_start(90, 360));
        assert!(is_season_start(180, 360));
        assert!(is_season_start(270, 360));
        assert!(!is_season_start(89, 360));
        assert!(!is_season_start(0, 0));
    }

    #[test]
    fn the_pair_key_is_symmetric() {
        assert_eq!(
            pair_key(faction(1), faction(2)),
            pair_key(faction(2), faction(1))
        );
        assert_eq!(pair_key(faction(1), faction(2)), (faction(1), faction(2)));
    }

    #[test]
    fn the_trim_keeps_the_newest_records() {
        let mut list: Vec<u32> = (0..(MAX_ENVOY_HISTORY as u32 + 7)).collect();
        trim_to_newest(&mut list, MAX_ENVOY_HISTORY);
        assert_eq!(list.len(), MAX_ENVOY_HISTORY);
        assert_eq!(list.first(), Some(&7));
    }
}
