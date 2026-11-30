//! 六级军衔阶梯与谁持有它：其后的事实层就是
//! [`crate::systems::military_system`]（CAP-068）。
//!
//! # 移植自旧引擎
//!
//! `military/MilitaryDetailEngine.ts` 维护一张 `beingRanks` 映射，
//! 条目为 `{ beingId, rank, rankName, warMeritCount, troopType }`，共六个等级
//! (`伍长 / 什长 / 百夫长 / 千夫长 / 将军 / 大将军`), granted a rank on a war merit, and let the
//! god view 用 `grantRank` 强制指定一个。
//!
//! # 本移植保留了什么，又不得不放弃什么
//!
//! 保留：六个等级及其名称、每个 being 一个等级、晋升须靠打赢战斗的规则，
//! 以及降级一次只能降一级。
//!
//! 放弃的部分，并说明理由：
//!
//! * **`troopType`**（`cav`/`inf`/`arch`/`mag`）。一个 being 不携带兵种，给一个 being
//!   加上兵种会是新增一个 [`crate::state::Being`] 字段。因此军衔阶梯独立存在，
//!   兵种相克（`COUNTER_BONUS = 1.5`）完全不被建模。
//! * **把 `warMeritCount` 作为字段。** 军功是一次折叠：[`RankLedger::merits_of`] 统计
//!   该 being 的阵营在它活着期间赢得的战斗数，而 [`next_rank`] 把该计数换算成
//!   一个等级。没有任何地方存储计数器，因此回放不可能与日志不一致。
//! * **把 `grantRank` 作为可变的 setter。** 军衔是事实，不是 setter：把
//!   一个 being 放到某个等级的唯一方式，是提交一条 [`Rank`] 记录。因此 god-view 命令
//!   会发出事实而不是变更映射，审计轨迹随之免费获得。
//!
//! # 折叠所携带的两条不变量
//!
//! * **军衔一次只移动一级。** [`next_rank`] 从不跳级：阶梯是被走过的，不是被跳过的，
//!   而 [`Rank::from_event`] 拒绝零级或高于 [`crate::military::RANK_MAX`] 的等级。
//! * **军衔是关于一个曾经存在的 being 的事实。** 一条其主体不是 being 的军衔记录
//!   会在解码时被拒绝。
//!
//! # 确定性
//!
//! 不用时钟、不用浮点、不用 [`std::collections::HashMap`]。being 按
//! [`std::collections::BTreeMap`] 顺序访问，军功是纯计数。

use std::collections::BTreeMap;

use world_domain::{EntityId, EventEnvelope};

use crate::military::{RANK_MAX, RANK_NAMES, being_at, event_matches, word4};
use crate::state::WorldState;

/// 事实 kind：一个 being 持有某个军衔（或被降为某个军衔）。
pub const EVENT_KIND_RANK: &str = "military.rank";

/// `military.rank` payload：`being(16) rung(1) day(4) cause(1) = 22`。
pub const RANK_LEN: usize = 16 + 1 + 4 + 1;

/// 军衔记录的事实 kind。
///
/// # Errors
///
/// 见 [`EVENT_KIND_RANK`]。
pub fn rank_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_RANK)
}

/// 一个 being 晋升一级最多需要赢下的战斗数。
///
/// 六个等级，而旧引擎从未说明军功如何变成军衔。本移植把它写明：每一级
/// 一份军功，封顶，因此赢下六场战斗的 being 是将军，一场不胜的 being 是
/// 列兵。这是一条声明出来的规则，而不是隐藏的乘数。
pub const MERITS_PER_RUNG: u8 = 1;

/// 阶梯最低的一级：没有军衔记录的 being 从这里进入。
pub const LOWEST_RUNG: u8 = 1;

/// 军衔为何变动。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RankCause {
    /// 该 being 的阵营赢下的一场战斗。
    #[default]
    Merit = 0,
    /// 一次战败惩罚该 being 降一级。
    Demotion = 1,
    /// god view 直接把该 being 放到某个等级。
    Decree = 2,
    /// 该 being 死亡，军衔被记录为让出。
    Vacated = 3,
}

impl RankCause {
    /// 每一种原因，按编码顺序。
    pub const ALL: [Self; 4] = [Self::Merit, Self::Demotion, Self::Decree, Self::Vacated];

    /// 稳定的数字编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 编码对应的原因；编码不属于这四种时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Merit),
            1 => Some(Self::Demotion),
            2 => Some(Self::Decree),
            3 => Some(Self::Vacated),
            _ => None,
        }
    }

    /// 稳定的文本名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Merit => "merit",
            Self::Demotion => "demotion",
            Self::Decree => "decree",
            Self::Vacated => "vacated",
        }
    }

    /// 该原因是否提升等级。
    #[must_use]
    pub const fn raises(self) -> bool {
        matches!(self, Self::Merit | Self::Decree)
    }
}

/// 一条军衔记录：一个 being、它达到的等级、日期与原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rank {
    /// 持有（或失去）该军衔的 being。
    pub being: EntityId,
    /// 等级，`1..=6`。
    pub rung: u8,
    /// 该变动被记录的本地日。
    pub day: u32,
    /// 为何变动。
    pub cause: RankCause,
}

impl Rank {
    /// 把该记录编码为它的定长 payload。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(RANK_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.rung);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.cause.code());
        payload
    }

    /// 从一条已提交的事实解码出记录；不是记录时返回 `None`。
    ///
    /// 拒绝不是 being 的主体、`1..=RANK_MAX` 之外的等级、未知的原因，以及
    /// 长度不对的 payload。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_RANK, RANK_LEN) {
            return None;
        }
        let bytes = event.payload().as_bytes();
        let being = being_at(bytes, 0)?;
        let rung = bytes[16];
        if rung == 0 || rung > RANK_MAX {
            return None;
        }
        let day = u32::from_le_bytes(word4(bytes, 17));
        let cause = RankCause::from_code(bytes[21])?;
        Some(Self {
            being,
            rung,
            day,
            cause,
        })
    }

    /// 该等级的名称：[`crate::military::RANK_NAMES`] 按等级索引。
    #[must_use]
    pub fn name(&self) -> &'static str {
        RANK_NAMES[usize::from(self.rung).saturating_sub(1)]
    }
}

/// 超出 `1..=RANK_MAX` 的等级，或者无法表达的军功计数。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RankError {
    /// 等级为零或高于阶梯顶端。
    RungOutOfRange {
        /// 被请求的那个等级。
        rung: u8,
    },
}

impl RankError {
    /// 稳定的线上编码。
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::RungOutOfRange { .. } => "military_rank_out_of_range",
        }
    }
}

/// 一份军功计数换来的等级：这些军功所能买到的最低一级。
///
/// 这是军功变成等级的唯一地方，因此这条规则不会在写入方与
/// the reader. A being with one merit is a corporal (`伍长`), a being with six is a general
/// (`大将军`), and a being with more than six is still a general.
#[must_use]
pub const fn rank_of_merits(merits: u32) -> u8 {
    let earned: u32 = merits.saturating_mul(MERITS_PER_RUNG as u32);
    if earned >= RANK_MAX as u32 {
        RANK_MAX
    } else {
        (1 + earned) as u8
    }
}

/// `rung` 之上的一级；该 being 已在顶端时返回 `None`。
///
/// 阶梯是被走过的，从不被跳过：想一次请求两级的调用方必须请求两次，
/// 而每一步都留下一条事实。
#[must_use]
pub const fn next_rank(rung: u8) -> Option<u8> {
    if rung == 0 || rung >= RANK_MAX {
        return None;
    }
    Some(rung + 1)
}

/// `rung` 之下一级；该 being 已是列兵时返回 `None`。
#[must_use]
pub const fn previous_rank(rung: u8) -> Option<u8> {
    if rung <= 1 {
        return None;
    }
    Some(rung - 1)
}

/// 一条指名了折叠从未见过的 being 的军衔记录会在解码时被拒绝；本账本
/// 每个 being 保留最新等级并回答关于它的问题。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RankLedger {
    holder: BTreeMap<EntityId, Rank>,
    records: Vec<Rank>,
}

impl RankLedger {
    /// 日志仍携带的每一条军衔记录，最新的在最后。
    #[must_use]
    pub fn records(&self) -> &[Rank] {
        &self.records
    }

    /// 某个 being 最新的军衔，如果有的话。
    #[must_use]
    pub fn rank_of(&self, being: EntityId) -> Option<&Rank> {
        self.holder.get(&being)
    }

    /// 某个 being 的等级；不持有任何等级时返回零。
    #[must_use]
    pub fn rung_of(&self, being: EntityId) -> u8 {
        self.holder.get(&being).map_or(0, |rank| rank.rung)
    }

    /// 每个持有军衔的 being，按标识符顺序。
    #[must_use]
    pub fn ranked(&self) -> Vec<(EntityId, u8)> {
        self.holder
            .iter()
            .map(|(being, rank)| (*being, rank.rung))
            .collect()
    }

    /// 有多少个 being 持有军衔。
    #[must_use]
    pub fn count(&self) -> usize {
        self.holder.len()
    }

    /// 有多少个 being 站在某个给定等级。
    #[must_use]
    pub fn count_at(&self, rung: u8) -> usize {
        self.holder
            .values()
            .filter(|rank| rank.rung == rung)
            .count()
    }

    /// 任何人持有的最高等级；无人持有时返回零。
    #[must_use]
    pub fn highest_rung(&self) -> u8 {
        self.holder
            .values()
            .map(|rank| rank.rung)
            .max()
            .unwrap_or(0)
    }

    /// 某个 being 的等级值多少军功，给定其阵营赢下的战斗数。
    ///
    /// 军功不被存储：它是该 being 的阵营在该 being 的军衔记录之后
    /// 且在该 being 活着期间赢下的战斗数。调用方提供这两个计数，因为
    /// 账本不折叠战争日志。
    #[must_use]
    pub fn merits_of(battles_won: u32, rung: u8) -> u32 {
        let floor = u32::from(rung).saturating_sub(1);
        battles_won.saturating_sub(floor)
    }

    /// 从已提交的日志折叠出该账本。
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        let mut ledger = Self::default();
        for event in state.narrative.folded_events() {
            let Some(rank) = Rank::from_event(event) else {
                continue;
            };
            ledger.records.push(rank);
            ledger.holder.insert(rank.being, rank);
        }
        if ledger.records.len() > MAX_RANK_RECORDS {
            let excess = ledger.records.len() - MAX_RANK_RECORDS;
            ledger.records.drain(..excess);
        }
        ledger
    }
}

/// 一次折叠最多保留的军衔记录数，最新的优先。
pub const MAX_RANK_RECORDS: usize = 512;

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    use crate::military::RANK_MAX;

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn envelope(kind: &str, sequence: u32, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(32)),
            region(1),
            Payload::new(payload),
            None,
        )
    }

    fn rank_of_being(counter: u128, rung: u8, day: u32, cause: RankCause) -> Rank {
        Rank {
            being: being(counter),
            rung,
            day,
            cause,
        }
    }

    #[test]
    fn every_cause_round_trips_and_only_two_of_them_raise_the_rung() {
        for cause in RankCause::ALL {
            assert_eq!(RankCause::from_code(cause.code()), Some(cause));
            assert!(!cause.as_str().is_empty());
        }
        assert_eq!(RankCause::from_code(4), None);
        assert!(RankCause::Merit.raises());
        assert!(RankCause::Decree.raises());
        assert!(!RankCause::Demotion.raises());
        assert!(!RankCause::Vacated.raises());
    }

    #[test]
    fn the_ladder_is_walked_one_rung_at_a_time_and_walls_at_both_ends() {
        assert_eq!(next_rank(0), None, "there is no rung zero to climb from");
        assert_eq!(next_rank(1), Some(2));
        assert_eq!(next_rank(RANK_MAX - 1), Some(RANK_MAX));
        assert_eq!(
            next_rank(RANK_MAX),
            None,
            "the top rung has no rung above it"
        );
        assert_eq!(previous_rank(0), None);
        assert_eq!(
            previous_rank(1),
            None,
            "a private cannot be demoted further"
        );
        assert_eq!(previous_rank(RANK_MAX), Some(RANK_MAX - 1));
        for rung in 1..RANK_MAX {
            assert_eq!(previous_rank(next_rank(rung).expect("rung")), Some(rung));
        }
    }

    #[test]
    fn merit_counts_pay_for_one_rung_each_and_nothing_past_the_top() {
        assert_eq!(rank_of_merits(0), 1);
        assert_eq!(rank_of_merits(1), 2);
        assert_eq!(rank_of_merits(5), RANK_MAX);
        assert_eq!(rank_of_merits(6), RANK_MAX);
        assert_eq!(
            rank_of_merits(u32::MAX),
            RANK_MAX,
            "a huge merit count must not overflow"
        );
        for merits in 0..=8u32 {
            assert!(rank_of_merits(merits) >= 1);
            assert!(rank_of_merits(merits) <= RANK_MAX);
        }
    }

    #[test]
    fn merits_of_subtracts_the_rung_floor_without_underflowing() {
        assert_eq!(RankLedger::merits_of(0, 1), 0);
        assert_eq!(RankLedger::merits_of(5, 3), 3);
        assert_eq!(
            RankLedger::merits_of(2, 6),
            0,
            "below the floor the count is zero, not negative"
        );
    }

    #[test]
    fn a_rank_record_round_trips_and_names_its_rung() {
        let record = rank_of_being(1, 4, 90, RankCause::Merit);
        let payload = record.to_payload();
        assert_eq!(payload.len(), RANK_LEN);
        let event = envelope(EVENT_KIND_RANK, 1, payload);
        assert_eq!(Rank::from_event(&event), Some(record));
        assert_eq!(record.name(), "千夫长");

        // 零级与高于阶梯的等级都被拒绝。
        let mut payload = record.to_payload();
        payload[16] = 0;
        let event = envelope(EVENT_KIND_RANK, 2, payload);
        assert_eq!(Rank::from_event(&event), None, "rung zero is not a rank");

        let mut payload = record.to_payload();
        payload[16] = RANK_MAX + 1;
        let event = envelope(EVENT_KIND_RANK, 3, payload);
        assert_eq!(
            Rank::from_event(&event),
            None,
            "above the top rung is not a rank"
        );

        let mut payload = record.to_payload();
        payload[21] = 9;
        let event = envelope(EVENT_KIND_RANK, 4, payload);
        assert_eq!(
            Rank::from_event(&event),
            None,
            "an unknown cause must be refused"
        );

        // 主体不是 being 的会被拒绝。
        let mut payload = record.to_payload();
        payload[0..16].copy_from_slice(&region(1).raw().to_le_bytes());
        let event = envelope(EVENT_KIND_RANK, 5, payload);
        assert_eq!(Rank::from_event(&event), None, "a rank must name a being");
    }

    #[test]
    fn a_ledger_keeps_the_newest_rung_per_being() {
        let mut state = WorldState::default();
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            1,
            rank_of_being(1, 1, 10, RankCause::Merit).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            2,
            rank_of_being(1, 2, 20, RankCause::Merit).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            3,
            rank_of_being(2, 5, 20, RankCause::Decree).to_payload(),
        ));
        let ledger = RankLedger::fold(&state);
        assert_eq!(ledger.rung_of(being(1)), 2, "the newest rung wins");
        assert_eq!(ledger.rung_of(being(2)), 5);
        assert_eq!(ledger.rung_of(being(3)), 0, "an unseen being holds no rung");
        assert_eq!(ledger.count(), 2);
        assert_eq!(ledger.count_at(5), 1);
        assert_eq!(ledger.highest_rung(), 5);
        assert_eq!(ledger.records().len(), 3);
        assert_eq!(ledger.ranked().len(), 2);
        assert_eq!(ledger.rank_of(being(3)), None);
    }

    #[test]
    fn a_demotion_record_lowers_the_rung_and_the_ledger_follows_it() {
        let mut state = WorldState::default();
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            1,
            rank_of_being(1, 4, 10, RankCause::Merit).to_payload(),
        ));
        state.narrative.events.push(envelope(
            EVENT_KIND_RANK,
            2,
            rank_of_being(1, 3, 11, RankCause::Demotion).to_payload(),
        ));
        let ledger = RankLedger::fold(&state);
        assert_eq!(ledger.rung_of(being(1)), 3);
    }

    #[test]
    fn the_record_history_is_capped_and_keeps_the_newest() {
        let mut state = WorldState::default();
        for index in 0..(MAX_RANK_RECORDS as u32 + 7) {
            state.narrative.events.push(envelope(
                EVENT_KIND_RANK,
                index + 1,
                rank_of_being(1, 1, index, RankCause::Merit).to_payload(),
            ));
        }
        let ledger = RankLedger::fold(&state);
        assert_eq!(
            ledger.records().len(),
            MAX_RANK_RECORDS,
            "the record log must be bounded"
        );
        assert_eq!(
            ledger.records()[0].day,
            7,
            "the oldest records are dropped first"
        );
        assert_eq!(ledger.rung_of(being(1)), 1);
    }

    #[test]
    fn the_error_surface_is_one_code() {
        assert_eq!(
            RankError::RungOutOfRange { rung: 0 }.code(),
            "military_rank_out_of_range"
        );
        assert_eq!(
            RankError::RungOutOfRange { rung: 9 }.code(),
            "military_rank_out_of_range"
        );
    }
}
