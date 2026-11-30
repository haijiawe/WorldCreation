//! 命运锚点时间表：哪个 being 会获得一个故事级转折点，以及它的宽限何时
//! 到期（CAP-024；旧的 `fateAnchorService`）。
//!
//! # 旧服务做了什么
//!
//! 它**每世界年运行一次**，而不是每 tick 运行一次，并且把记账放在一个 store
//! （`fateAnchorsResolved`）里，而不是放在世界里。每个到期的锚点都会掷
//! `effectiveAnchorProbability`；未命中**不会**烧掉它——锚点仍留在其
//! `ANCHOR_GRACE_YEARS = 3` 宽限期内，下一年再次掷；命中记为已解决，
//! 到期也同样记录，因此不会有任何东西被触发两次。
//!
//! # 这里如何运作
//!
//! 时间表是从日志中的三项事实推导出的[数据](#AnchorLedger)：
//!
//! * `fate.anchor_due` —— 某天为某个 being 选定了一个锚点，附带宽限截止日；
//! * `fate.anchor_resolved` —— 锚点已兑现（世界围绕它发生了变化）；
//! * `fate.anchor_missed` —— 宽限期耗尽，该锚点永远不会触发。
//!
//! 因为选定、兑现与到期都是事实，账本是一次纯折叠，写入它们的
//! 系统是幂等的：它可以每 tick 都运行，仍能每个锚点恰好归档一次，
//! 因为折叠已经知道归档了什么。
//!
//! 真正全新的一点——也是它成为内核系统而非服务的理由——是
//! **消费者**：[`crate::cognition::anchor_for`] 让一个已结算的锚点在适用它的那个 tick
//! 覆盖 being 的本能。旧服务把锚点归档进文本生成器；这里锚点是 being *做* 的事情。
//! 文本生成器；这里锚点是 being *做* 的事情。
//!
//! # 放弃了什么
//!
//! 旧 `classifyFateAnchor` 把一次命中的映射到四种后果类别之一，然后
//! 伸手改动拥有该事实的任意引擎。这里分类保留为
//! [`AnchorCause`]，而后果就是锚点的 [`FateAnchor`] 种类，认知层
//! 已经知道如何把它变成 intent。一个 `conflict` 锚点过去会从一对派系
//! 扣除信任，这里则变成某 being 上的 [`AnchorCause::Conflict`]：信任记账位于
//! `crate::politics::diplomacy`，不是本层该做的事。
//! touch.

use world_domain::{
    Cadence, DomainError, EntityId, EventActor, EventEnvelope, KindId, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::cognition::{AnchorKind, FateAnchor};
use crate::error::SystemError;
use crate::system::{System, SystemContext};

use super::{BP_SCALE, id_at, word4};

/// “为某 being 选定了一个锚点”的事实种类。
pub const EVENT_KIND_ANCHOR_DUE: &str = "fate.anchor_due";

/// “该锚点已兑现”的事实种类。
pub const EVENT_KIND_ANCHOR_RESOLVED: &str = "fate.anchor_resolved";

/// “宽限期已耗尽；该锚点永远不会触发”的事实种类。
pub const EVENT_KIND_ANCHOR_MISSED: &str = "fate.anchor_missed";

/// `fate.anchor_due` 的 payload：subject(16) + kind(1) + cause(1) + day(4) + due_day(4)
/// + grace_day(4) = 30 字节。
pub const ANCHOR_DUE_LEN: usize = 16 + 1 + 1 + 4 + 4 + 4;

/// `fate.anchor_resolved` / `fate.anchor_missed` 的 payload：subject(16) + kind(1)
/// + resolved_day(4) = 21 字节。
pub const ANCHOR_OUTCOME_LEN: usize = 16 + 1 + 4;

/// 一个错过的锚点允许多少年继续掷。
///
/// 旧 `ANCHOR_GRACE_YEARS = 3`：三年内未落地的故事节点不算迟到，
/// 而是被取消。到期是一项事实，而不是沉默，因此读者能区分“从未发生”
/// 与“从未被提供”。
pub const ANCHOR_GRACE_YEARS: u32 = 3;

/// 一个锚点在给定年份进入到期状态的基础概率，按基点。
///
/// 旧服务称之为 `effectiveAnchorProbability`；这里它是常量，因为
/// 依赖隐藏 store 的概率无法回放。
pub const ANCHOR_PROBABILITY_BP: i32 = 2_500;

/// 一个锚点在等待什么样的世界变化（旧的 `classifyFateAnchor`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AnchorCause {
    /// 该 being 幸存下来的一场灾难。
    Disaster = 0,
    /// 一场波及自家的瘟疫。
    Plague = 1,
    /// 一次并非其选择的迁徙。
    Migration = 2,
    /// 一场争吵、战争、宿怨。
    Conflict = 3,
    /// 平静的一年，却依然改变了一切。
    Turning = 4,
}

impl AnchorCause {
    /// 全部原因，按 wire 码顺序。
    pub const ALL: [Self; 5] = [
        Self::Disaster,
        Self::Plague,
        Self::Migration,
        Self::Conflict,
        Self::Turning,
    ];

    /// 稳定的 wire 码。永不复用已有编号。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Disaster => 0,
            Self::Plague => 1,
            Self::Migration => 2,
            Self::Conflict => 3,
            Self::Turning => 4,
        }
    }

    /// [`Self::code`] 的逆运算。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Disaster),
            1 => Some(Self::Plague),
            2 => Some(Self::Migration),
            3 => Some(Self::Conflict),
            4 => Some(Self::Turning),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disaster => "disaster",
            Self::Plague => "plague",
            Self::Migration => "migration",
            Self::Conflict => "conflict",
            Self::Turning => "turning",
        }
    }

    /// 该原因产生的故事节点。这一映射是产品决定：灾难产生一个
    /// doom 锚点，迁徙或争吵产生转折点，平静的转折则产生
    /// rise——该 being 从中走出来时比走进去时更好。
    #[must_use]
    pub const fn anchor_kind(self) -> AnchorKind {
        match self {
            Self::Disaster | Self::Plague => AnchorKind::Doom,
            Self::Migration | Self::Conflict => AnchorKind::TurningPoint,
            Self::Turning => AnchorKind::Rise,
        }
    }

    /// 该原因的锚点所带的稳定标签。
    ///
    /// 标签是 `&'static str`，因为 [`FateAnchor`] 会驻留它：标签是*某类时刻的名字*，
    /// 不是散文。散文位于叙事侧信道。
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Disaster => "the year the sky fell",
            Self::Plague => "the plague summer",
            Self::Migration => "the road out",
            Self::Conflict => "the quarrel that split it",
            Self::Turning => "the year it changed",
        }
    }
}

/// 年度掷骰所跨的天数，作为 `days_per_year` 的回退值。
///
/// 有意只作回退：[`AnchorLedger::fold`] 会从历法读取真实年长。
/// 它存在是为了让纯函数在没有状态时仍可调用。
pub const FALLBACK_DAYS_PER_YEAR: u32 = 365;

/// 在剩余若干年宽限的情况下，锚点进入到期状态的概率。
///
/// 处于宽限第三年的 being *更*可能触发，而不是更不可能：旧服务
/// 正是让错过的锚点存活下来，以便概率累积。这是那条规则最俭省的
/// 诚实版本——只剩一年时概率翻倍。
#[must_use]
pub fn effective_probability_bp(grace_years_left: u32) -> i32 {
    let base = ANCHOR_PROBABILITY_BP;
    if grace_years_left >= ANCHOR_GRACE_YEARS {
        return base;
    }
    let boost = i32::try_from(ANCHOR_GRACE_YEARS - grace_years_left).unwrap_or(0);
    (base + base * boost / i32::try_from(ANCHOR_GRACE_YEARS).unwrap_or(1)).min(BP_SCALE)
}

/// 在 `day` 当天，`due_day` 到期的锚点是否仍在其宽限期内。
#[must_use]
pub const fn is_due(due_day: u32, grace_day: u32, day: u32) -> bool {
    day >= due_day && day < grace_day
}

/// 宽限期是否已耗尽。
#[must_use]
pub const fn is_expired(grace_day: u32, day: u32) -> bool {
    day >= grace_day
}

/// 日志显示正在等待其时机的锚点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnchorRecord {
    /// 这是谁的故事。
    pub subject: EntityId,
    /// 故事节点。
    pub kind: AnchorKind,
    /// 该节点在等待什么。
    pub cause: AnchorCause,
    /// 它被选定的日期。
    pub day: u32,
    /// 它最早可以触发的日期。
    pub due_day: u32,
    /// 它最晚仍可触发的日期。
    pub grace_day: u32,
    /// 世界是否已兑现它。
    pub resolved: bool,
    /// 宽限期是否先耗尽了。
    pub missed: bool,
}

impl AnchorRecord {
    /// 创建一个待定记录，根据日期与历法推导各个窗口。
    #[must_use]
    pub fn new(subject: EntityId, cause: AnchorCause, day: u32, days_per_year: u32) -> Self {
        let year = days_per_year.max(1);
        Self {
            subject,
            kind: cause.anchor_kind(),
            cause,
            day,
            // 下一年到期：该时刻必须*早于*该 being，否则
            // 锚点就只是对当下的描述，而不是故事的一次转折。
            due_day: day.saturating_add(year),
            grace_day: day.saturating_add(year.saturating_mul(ANCHOR_GRACE_YEARS)),
            resolved: false,
            missed: false,
        }
    }

    /// 该记录能否在 `day` 触发。
    #[must_use]
    pub const fn fires_on(&self, day: u32) -> bool {
        !self.resolved && !self.missed && is_due(self.due_day, self.grace_day, day)
    }

    /// 到 `day` 时宽限期是否已耗尽且未获解决。
    ///
    /// 已标记为 `missed` 的记录即已结算：到期事实已在日志中，再次询问
    /// 会在窗口剩余时间里的每个 tick 都重新归档它。
    #[must_use]
    pub const fn lapsed_on(&self, day: u32) -> bool {
        !self.resolved && !self.missed && is_expired(self.grace_day, day)
    }

    /// 在 `day` 当天还剩多少年宽限。
    #[must_use]
    pub fn years_left(&self, day: u32, days_per_year: u32) -> u32 {
        let year = days_per_year.max(1);
        self.grace_day
            .saturating_sub(day.max(self.day))
            .div_euclid(year)
    }

    /// 认知层想要的那种锚点形式。
    #[must_use]
    pub const fn as_anchor(&self) -> FateAnchor {
        FateAnchor::new(self.subject, self.kind, self.cause.label())
    }
}

/// 折叠出的锚点时间表。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AnchorLedger {
    records: Vec<AnchorRecord>,
}

impl AnchorLedger {
    /// 日志所持的每一条记录，最旧的在前。
    #[must_use]
    pub fn records(&self) -> &[AnchorRecord] {
        &self.records
    }

    /// 日志持有多少条记录。
    #[must_use]
    pub fn len(&self) -> usize {
        self.records.len()
    }

    /// 账本是否为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// `subject` 宽限期仍开放的记录，最新的在前。
    #[must_use]
    pub fn open_for(&self, subject: EntityId) -> Option<&AnchorRecord> {
        self.records
            .iter()
            .rev()
            .find(|record| record.subject == subject && !record.resolved && !record.missed)
    }

    /// 可能在 `day` 触发的记录。
    #[must_use]
    pub fn fireable_on(&self, day: u32) -> Vec<&AnchorRecord> {
        self.records
            .iter()
            .filter(|record| record.fires_on(day))
            .collect()
    }

    /// 到 `day` 时宽限期已耗尽的记录。
    #[must_use]
    pub fn lapsed_on(&self, day: u32) -> Vec<&AnchorRecord> {
        self.records
            .iter()
            .filter(|record| record.lapsed_on(day))
            .collect()
    }

    /// 自 `day` 以来，是否曾为 `subject` 归档过 `cause` 的锚点。
    #[must_use]
    pub fn filed_for(&self, subject: EntityId, cause: AnchorCause, day: u32) -> bool {
        self.records
            .iter()
            .any(|record| record.subject == subject && record.cause == cause && record.day >= day)
    }

    /// 登记一条记录；已在账本中的记录不会被重复添加。
    pub fn register(&mut self, record: AnchorRecord) {
        if self.records.iter().any(|existing| {
            existing.subject == record.subject
                && existing.cause == record.cause
                && existing.day == record.day
        }) {
            return;
        }
        self.records.push(record);
    }

    /// 把 `subject` 的开放记录标记为已解决。
    pub fn resolve(&mut self, subject: EntityId) {
        if let Some(record) = self
            .records
            .iter_mut()
            .rev()
            .find(|record| record.subject == subject && !record.resolved && !record.missed)
        {
            record.resolved = true;
        }
    }

    /// 把 `subject` 的开放记录标记为错过。
    pub fn miss(&mut self, subject: EntityId) {
        if let Some(record) = self
            .records
            .iter_mut()
            .rev()
            .find(|record| record.subject == subject && !record.resolved && !record.missed)
        {
            record.missed = true;
        }
    }

    /// 在 `now` 折叠日志。
    #[must_use]
    pub fn fold(state: &crate::state::WorldState, now: Tick) -> Self {
        let today = crate::culture::day_of(state, now);
        let floor = today.saturating_sub(super::ANCHOR_WINDOW_DAYS);
        let mut ledger = Self::default();
        for event in state.narrative.folded_events() {
            match AnchorFact::from_event(event) {
                Some(AnchorFact::Due(record)) if record.day >= floor => ledger.register(record),
                Some(AnchorFact::Resolved { subject, day }) if day >= floor => {
                    ledger.resolve(subject)
                }
                Some(AnchorFact::Missed { subject, day }) if day >= floor => ledger.miss(subject),
                _ => {}
            }
        }
        ledger
    }
}

/// 解码后的锚点事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorFact {
    /// 选定了一个锚点。
    Due(AnchorRecord),
    /// 该锚点已兑现。
    Resolved {
        /// 这是谁的故事。
        subject: EntityId,
        /// 何时兑现的。
        day: u32,
    },
    /// 宽限期耗尽。
    Missed {
        /// 这是谁的故事。
        subject: EntityId,
        /// 宽限期何时耗尽。
        day: u32,
    },
}

impl AnchorFact {
    /// 从一条已提交事件中解码出事实。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        let kind = event.kind().as_str();
        let payload = event.payload().as_bytes();
        if kind == EVENT_KIND_ANCHOR_DUE {
            if payload.len() != ANCHOR_DUE_LEN {
                return None;
            }
            let subject = id_at(payload, 0)?;
            let kind = AnchorKind::from_code(payload[16])?;
            let cause = AnchorCause::from_code(payload[17])?;
            let day = u32::from_le_bytes(word4(payload, 18));
            let due_day = u32::from_le_bytes(word4(payload, 22));
            let grace_day = u32::from_le_bytes(word4(payload, 26));
            if due_day <= day || grace_day <= due_day {
                return None;
            }
            return Some(Self::Due(AnchorRecord {
                subject,
                kind,
                cause,
                day,
                due_day,
                grace_day,
                resolved: false,
                missed: false,
            }));
        }
        if kind == EVENT_KIND_ANCHOR_RESOLVED || kind == EVENT_KIND_ANCHOR_MISSED {
            if payload.len() != ANCHOR_OUTCOME_LEN {
                return None;
            }
            let subject = id_at(payload, 0)?;
            // 种类字节即使记录已携带也要校验有效性：
            // 一个其节点无法解码的事实来自未来的 schema。
            AnchorKind::from_code(payload[16])?;
            let day = u32::from_le_bytes(word4(payload, 17));
            return Some(if kind == EVENT_KIND_ANCHOR_RESOLVED {
                Self::Resolved { subject, day }
            } else {
                Self::Missed { subject, day }
            });
        }
        None
    }
}

/// 编码 `fate.anchor_due` payload。
#[must_use]
pub fn due_payload(record: &AnchorRecord) -> Vec<u8> {
    let mut payload = Vec::with_capacity(ANCHOR_DUE_LEN);
    payload.extend_from_slice(&record.subject.raw().to_le_bytes());
    payload.push(record.kind.code());
    payload.push(record.cause.code());
    payload.extend_from_slice(&record.day.to_le_bytes());
    payload.extend_from_slice(&record.due_day.to_le_bytes());
    payload.extend_from_slice(&record.grace_day.to_le_bytes());
    payload
}

/// 编码结果 payload（`*_resolved` / `*_missed`）。
#[must_use]
pub fn outcome_payload(subject: EntityId, kind: AnchorKind, day: u32) -> Vec<u8> {
    let mut payload = Vec::with_capacity(ANCHOR_OUTCOME_LEN);
    payload.extend_from_slice(&subject.raw().to_le_bytes());
    payload.push(kind.code());
    payload.extend_from_slice(&day.to_le_bytes());
    payload
}

/// 在原因未知时，`kind` 的锚点所带的标签。
#[must_use]
pub const fn anchor_label(kind: AnchorKind) -> &'static str {
    match kind {
        AnchorKind::TurningPoint => AnchorCause::Migration.label(),
        AnchorKind::Doom => AnchorCause::Disaster.label(),
        AnchorKind::Rise => AnchorCause::Turning.label(),
    }
}

/// 把一条已提交事件归类为它可能解决的锚点原因（若有）。
///
/// 这是旧 `classifyFateAnchor` 的现代形式：它读取本内核
/// 发出的事件种类，而不是总线事件上的 `disasterType` 字符串。
#[must_use]
pub fn classify_anchor(kind: &str) -> Option<AnchorCause> {
    match kind {
        "nature.disaster.start" | "nature.weather.extreme" => Some(AnchorCause::Disaster),
        "nature.plague.start" => Some(AnchorCause::Plague),
        "nature.population.migration" => Some(AnchorCause::Migration),
        "military.war" | "military.battle" | "underworld.gang_hit" => Some(AnchorCause::Conflict),
        "culture.reference" => Some(AnchorCause::Turning),
        _ => None,
    }
}

/// `fate.anchor_due` 的种类限定。
///
/// # Errors
///
/// 当 [`EVENT_KIND_ANCHOR_DUE`] 不是合法种类字面量时返回 [`DomainError`]。
pub fn due_kind() -> Result<KindId, DomainError> {
    KindId::new(EVENT_KIND_ANCHOR_DUE)
}

/// 命运引擎系统：归档锚点、解决它们、让它们到期（id 36）。
pub const SYSTEM_ID: SystemId = SystemId::new(36);

/// 节奏：旧服务一年掷一次，这里也一样——每 tick 都跑，但只在
/// 世界年的第一个 tick 才真正行动。
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// 一个世界年内最多选定这么多锚点。
pub const MAX_ANCHORS_PER_YEAR: usize = 8;

/// 命运引擎声明它读取和写入的内容。
///
/// 它读取 `Society`，因为锚点只为存活的 being 归档；也读取 `Physical`，
/// 因为 bein 的区域是灾难必须抵达的地方。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Society,
        StateLens::Physical,
        StateLens::Narrative,
    ],
    &[StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 命运引擎。
#[derive(Debug, Default)]
pub struct FateSystem;

impl FateSystem {
    /// 创建该系统。
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl System for FateSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let now = cx.tick;
        let days_per_year = crate::culture::days_per_year(cx.state);
        if days_per_year == 0 {
            return Ok(());
        }
        // 没有区域的世界无处悬挂命运，因此它是惰性的而不是
        // 坏掉的——JOB-0042 §5.2 用一次故障注入窗口换来的同一教训。世界 id
        // 不被用作事实主体：锚点是那个 being 的故事，因此关于它的每项
        // 事实都挂在 being 上（关于曾把它们全挂在世界首个区域的那一处，见第 3 步）。
        // 它们全部挂在世界首个区域）。
        if crate::politics::world_subject(cx.state).is_none() {
            return Ok(());
        }
        let today = crate::culture::day_of(cx.state, now);
        let ledger = AnchorLedger::fold(cx.state, now);
        let due_kind_id = match due_kind() {
            Ok(kind) => kind,
            Err(source) => {
                return Err(SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                });
            }
        };

        // 1. 到期：已耗尽的宽限期是一项事实，因此读者能区分“从未触发”
        //    与“从未被提供”。
        for record in ledger.lapsed_on(today) {
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    match KindId::new(EVENT_KIND_ANCHOR_MISSED) {
                        Ok(kind) => kind,
                        Err(source) => {
                            return Err(SystemError::InvalidChange {
                                system: SYSTEM_ID,
                                detail: source.to_string(),
                            });
                        }
                    },
                    EventActor::System(SYSTEM_ID),
                    record.subject,
                )
                .with_payload(Payload::new(outcome_payload(
                    record.subject,
                    record.kind,
                    today,
                ))),
            });
        }

        // 2. 解决：一个原因此 tick 到达的开放锚点得到兑现。锚点
        //    不会在其时刻之前兑现：`due_day` 正是让它成为故事中的转折，
        //    而不是对当下的描述。
        for record in &ledger.records {
            if !record.fires_on(today) {
                continue;
            }
            let Some(being) = cx.state.society.beings.get(&record.subject) else {
                continue;
            };
            if !being.alive {
                // 已死亡 being 的故事由其死亡了结；该锚点由落地那个 tick 的
                // `being.died` 解决，而不是在这里。
                continue;
            }
            let reached = cx.events.iter().any(|event| {
                classify_anchor(event.kind().as_str()) == Some(record.cause)
                    && event.subject() == record.subject
            });
            if !reached {
                continue;
            }
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(
                    match KindId::new(EVENT_KIND_ANCHOR_RESOLVED) {
                        Ok(kind) => kind,
                        Err(source) => {
                            return Err(SystemError::InvalidChange {
                                system: SYSTEM_ID,
                                detail: source.to_string(),
                            });
                        }
                    },
                    EventActor::System(SYSTEM_ID),
                    record.subject,
                )
                .with_payload(Payload::new(outcome_payload(
                    record.subject,
                    record.kind,
                    today,
                ))),
            });
        }

        // 3. 选定：在世界年第一天第一个 tick，为尚无开放锚点的
        //    being 归档新锚点。旧服务对每个锚点各掷一次概率；这里
        //    掷骰是每年一次，对着同一常量。
        //
        //    单看 `day_of_year == 0` 在第一天全部二十四个 tick 都为真，而每 tick
        //    检查一次的上限八会在这些 tick 的每一个再归档八个锚点：上限必须约束
        //    *一年*，因此日边界才是门。在该门存在之前，一个只有二十个
        //    being 的世界归档了二十个锚点。
        if crate::culture::day_of_year(cx.state, now) != 0
            || !crate::tick::is_first_tick_of_day(cx.state, now)
        {
            return Ok(());
        }
        let mut selected = 0_usize;
        let mut candidates: Vec<(EntityId, AnchorCause)> = Vec::new();
        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }
            if ledger.open_for(being.id).is_some() {
                continue;
            }
            if ledger.filed_for(being.id, AnchorCause::Turning, today) {
                continue;
            }
            // 原因是世界对这个 being 做了什么，而不是该 being 想要什么：
            // 身处天气极端区域的 being 获得灾难锚点，其区域正在清空的
            // 获得迁徙锚点，其余所有人获得平静转折。
            let cause = cause_for(cx.state, being.location, cx.events);
            candidates.push((being.id, cause));
        }
        // 确定性的顺序与上限：掷骰不得依赖映射遍历顺序，
        // 而且一年不得为世界里的每个 being 都归档一个锚点。
        candidates.sort_by_key(|(id, _)| id.raw());
        for (id, cause) in candidates {
            if selected >= MAX_ANCHORS_PER_YEAR {
                break;
            }
            let mut stream = cx.rng.stream(id, world_rng::Purpose::Fate);
            let roll = stream
                .next_u32_below(u32::try_from(BP_SCALE).unwrap_or(10_000))
                .map_err(|source| SystemError::Rng {
                    system: SYSTEM_ID,
                    source,
                })?;
            if i32::try_from(roll).unwrap_or(BP_SCALE)
                >= effective_probability_bp(ANCHOR_GRACE_YEARS)
            {
                continue;
            }
            let year_days = u32::try_from(days_per_year).unwrap_or(u32::MAX);
            let record = AnchorRecord::new(id, cause, today, year_days);
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(due_kind_id.clone(), EventActor::System(SYSTEM_ID), id)
                    .with_payload(Payload::new(due_payload(&record))),
            });
            // 一个 being 一个锚点，每个原因每年一个锚点：折叠还看不到这个
            // 变更集，因此阻止重复归档的是本地预算。
            selected += 1;
            // 该记录也会写入世界的锚点映射，以便认知层
            // 能对它行动。这是唯一一次非事实写入：`Narrative.anchors`
            // 正是为此存在（见 `docs/05` §7.3）。
            //
            // 该 tick 是*下一个*，而不是这一个。`DecideLocal` 在
            // `ResolveDomains` 之前运行，因此到本系统写入时每个 being 都已决策：
            // 一个以 `now` 为键的锚点会落在没有任何决策读取的槽位，
            // 成为其唯一消费者永远看不见的事实。
            out.push(Mutation::TakeAnchor {
                being: id,
                anchor: record.as_anchor(),
                tick: now.next(),
            });
        }
        Ok(())
    }
}

/// being 自身区域提示什么原因，回退为平静转折。
fn cause_for(
    state: &crate::state::WorldState,
    location: EntityId,
    events: &[EventEnvelope],
) -> AnchorCause {
    let region = state
        .physical
        .locations
        .get(&location)
        .map(|record| record.region);
    if let Some(region) = region
        && crate::nature::hazard::plague_active(state, region)
    {
        return AnchorCause::Plague;
    }
    for event in events {
        if let Some(cause) = classify_anchor(event.kind().as_str()) {
            return cause;
        }
    }
    AnchorCause::Turning
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::EventSequence;

    fn region() -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Region, 1).expect("region id")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Being, counter).expect("being id")
    }

    fn envelope(kind: &str, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            world_domain::EventId::new("evt_1").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(SYSTEM_ID),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn the_grace_is_three_years_and_the_windows_are_ordered() {
        for days_per_year in [360_u32, 365, 400] {
            let record = AnchorRecord::new(being(1), AnchorCause::Conflict, 0, days_per_year);
            assert_eq!(record.due_day, days_per_year);
            assert_eq!(record.grace_day, days_per_year * ANCHOR_GRACE_YEARS);
            assert!(record.due_day > record.day);
            assert!(record.grace_day > record.due_day);
        }
        assert_eq!(ANCHOR_GRACE_YEARS, 3, "the old number, verbatim");
    }

    #[test]
    fn a_record_does_not_fire_before_its_due_day_and_stops_at_its_grace_day() {
        let record = AnchorRecord::new(being(1), AnchorCause::Disaster, 0, 360);
        assert!(!record.fires_on(0));
        assert!(!record.fires_on(359));
        assert!(record.fires_on(360));
        assert!(record.fires_on(1079));
        assert!(!record.fires_on(1080));
        assert!(record.lapsed_on(1080));
        assert!(!record.lapsed_on(1079));
    }

    #[test]
    fn a_failed_roll_stays_alive_because_the_grace_keeps_it_rolling() {
        // 旧规则正是 `is_due` 是窗口而非单日的理由：锚点
        // 在宽限期保持期间每年再掷一次。
        let record = AnchorRecord::new(being(1), AnchorCause::Plague, 0, 360);
        for day in [360_u32, 720, 1_079] {
            assert!(record.fires_on(day), "a rolled-again anchor is still due");
        }
    }

    #[test]
    fn the_probability_rises_as_the_grace_runs_out_and_is_capped() {
        assert_eq!(effective_probability_bp(3), ANCHOR_PROBABILITY_BP);
        assert_eq!(
            effective_probability_bp(2),
            ANCHOR_PROBABILITY_BP + ANCHOR_PROBABILITY_BP / 3
        );
        assert_eq!(
            effective_probability_bp(1),
            ANCHOR_PROBABILITY_BP + 2 * ANCHOR_PROBABILITY_BP / 3
        );
        assert!(effective_probability_bp(0) <= BP_SCALE);
        for left in 0..=5 {
            assert!(effective_probability_bp(left) <= BP_SCALE);
        }
    }

    #[test]
    fn a_record_round_trips_through_its_payload() {
        let record = AnchorRecord::new(being(7), AnchorCause::Migration, 40, 360);
        let event = envelope(EVENT_KIND_ANCHOR_DUE, region(), due_payload(&record));
        assert_eq!(
            AnchorFact::from_event(&event),
            Some(AnchorFact::Due(record))
        );
        assert_eq!(
            due_payload(&record).len(),
            ANCHOR_DUE_LEN,
            "payload is frozen"
        );

        let resolved = envelope(
            EVENT_KIND_ANCHOR_RESOLVED,
            record.subject,
            outcome_payload(record.subject, record.kind, 500),
        );
        assert_eq!(
            AnchorFact::from_event(&resolved),
            Some(AnchorFact::Resolved {
                subject: record.subject,
                day: 500
            })
        );
        let missed = envelope(
            EVENT_KIND_ANCHOR_MISSED,
            record.subject,
            outcome_payload(record.subject, record.kind, 1_080),
        );
        assert_eq!(
            AnchorFact::from_event(&missed),
            Some(AnchorFact::Missed {
                subject: record.subject,
                day: 1_080
            })
        );
    }

    #[test]
    fn a_fact_with_an_impossible_window_is_refused() {
        let record = AnchorRecord::new(being(7), AnchorCause::Plague, 40, 360);
        let mut payload = due_payload(&record);
        // due_day <= day：根本不是未来时刻。
        payload[22..26].copy_from_slice(&record.day.to_le_bytes());
        let event = envelope(EVENT_KIND_ANCHOR_DUE, region(), payload);
        assert_eq!(AnchorFact::from_event(&event), None);

        // 未知的故事节点被拒绝，因此未来 schema 无法被当作本 schema 读取。
        let mut bytes = due_payload(&record);
        bytes[16] = 9;
        assert_eq!(
            AnchorFact::from_event(&envelope(EVENT_KIND_ANCHOR_DUE, region(), bytes)),
            None
        );
    }

    #[test]
    fn the_ledger_resolves_and_expires_without_duplicating() {
        let mut ledger = AnchorLedger::default();
        let record = AnchorRecord::new(being(1), AnchorCause::Conflict, 10, 360);
        ledger.register(record);
        ledger.register(record);
        assert_eq!(ledger.len(), 1, "the same filing is not counted twice");

        ledger.resolve(being(1));
        assert_eq!(ledger.open_for(being(1)), None);
        assert!(ledger.records()[0].resolved);
        assert!(
            !ledger.records()[0].fires_on(400),
            "a resolved anchor never fires"
        );

        let mut other = AnchorLedger::default();
        other.register(AnchorRecord::new(being(2), AnchorCause::Plague, 10, 360));
        other.miss(being(2));
        assert!(other.records()[0].missed);
        assert!(
            !other.records()[0].lapsed_on(5_000),
            "a missed anchor is already settled"
        );
    }

    #[test]
    fn the_cause_decides_the_story_beat() {
        assert_eq!(AnchorCause::Disaster.anchor_kind(), AnchorKind::Doom);
        assert_eq!(AnchorCause::Plague.anchor_kind(), AnchorKind::Doom);
        assert_eq!(
            AnchorCause::Migration.anchor_kind(),
            AnchorKind::TurningPoint
        );
        assert_eq!(
            AnchorCause::Conflict.anchor_kind(),
            AnchorKind::TurningPoint
        );
        assert_eq!(AnchorCause::Turning.anchor_kind(), AnchorKind::Rise);
        for cause in AnchorCause::ALL {
            assert_eq!(AnchorCause::from_code(cause.code()), Some(cause));
            assert!(!cause.label().is_empty());
            assert!(!cause.as_str().is_empty());
        }
        assert_eq!(AnchorCause::from_code(5), None);
    }

    #[test]
    fn the_classifier_reads_the_kinds_this_world_actually_emits() {
        assert_eq!(
            classify_anchor("nature.disaster.start"),
            Some(AnchorCause::Disaster)
        );
        assert_eq!(
            classify_anchor("nature.plague.start"),
            Some(AnchorCause::Plague)
        );
        assert_eq!(
            classify_anchor("nature.population.migration"),
            Some(AnchorCause::Migration)
        );
        assert_eq!(classify_anchor("military.war"), Some(AnchorCause::Conflict));
        assert_eq!(classify_anchor("being.born"), None);
        assert_eq!(classify_anchor("trade.clearing"), None);
    }

    #[test]
    fn the_system_declares_the_one_lens_it_writes() {
        assert_eq!(META.writes, &[StateLens::Narrative]);
        assert_eq!(META.stage, Stage::ResolveDomains);
        assert_eq!(META.id.get(), 36);
        // `parallel_safe` 是 `const` 字段，因此 clippy 能在编译期折叠该断言；
        // 在 const 块中声明它可让声明保持钉住，而无需运行时断言。
        const { assert!(!META.parallel_safe) };
    }
}
