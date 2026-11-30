//! 任务板：发布、指派给某个 being、并结单的任务（CAP-069）。
//!
//! 旧 `QuestMissionEngine` 维护一个 `quests: QuestRecord[]`，含生成的字符串 id、从三个
//! 字面池之一取出的标题、自由形式的 `reward`、自由形式的 `difficulty`，以及
//! `"open" | "completed"` 状态。这里一个任务就是两条事实——已发布、已结单——
//! 而 fold 回答了旧数组回答的那组问题。
//!
//! # 刻意缺失的部分
//!
//! **标题。** 旧引擎从 `GENERIC_QUEST_TITLES`、`ALLIANCE_QUEST_TITLES` 与
//! `DESTINY_QUEST_TITLES` 中挑，都是中文字符串字面量。散文属于叙事旁路
//! （D-NARR-1），而 fold 层里的第二套命名方案会把未版本化的文本塞进
//! 事件日志。任务改而携带 [`QuestKind`]，那才是 fold 能校验的东西。
//!
//! **发布者对目标的挑选。** 旧引擎按生命模拟状态筛选候选者，而那份状态
//! 本 crate 并不建模；这里任务要么有目标 being，要么没有，由系统
//! 决定是否要指派一个。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。任务的标识符是其发布日、发布者
//! 与类型的 fold，因此同一个世界重放两次会得到同一个任务。

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, KindId, Tick};

use crate::state::WorldState;

/// 事实类型：一个任务被发布。
pub const EVENT_KIND_POSTED: &str = "exploration.quest_posted";
/// 事实类型：一个任务被结单。
pub const EVENT_KIND_CLOSED: &str = "exploration.quest_closed";

/// 发布事实的 payload 长度：id(8) + poster(16) + target(16) + reward(4) + kind(1) + day(4)。
pub const QUEST_LEN: usize = 8 + 16 + 16 + 4 + 1 + 4;
/// 结单事实的 payload 长度：id(8) + closer(16) + outcome(1) + day(4)。
pub const CLOSE_LEN: usize = 8 + 16 + 1 + 4;

/// 为与其他事实模块对称而保留的别名。
pub const MAX_QUEST_PAYLOAD_LEN: usize = QUEST_LEN;
/// 为与其他事实模块对称而保留的别名。
pub const MAX_QUEST_CLOSE_PAYLOAD_LEN: usize = CLOSE_LEN;

/// 发布事实的事实类型。
///
/// # Errors
///
/// 当类型字符串不是合法的 [`world_domain::KindId`] 时，返回 [`world_domain::DomainError`]。
/// [`world_domain::KindId`].
pub fn posted_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_POSTED)
}

/// 结单事实的事实类型。
///
/// # Errors
///
/// 见 [`posted_kind`]。
pub fn closed_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_CLOSED)
}

/// 旧引擎会从哪个池取标题。
///
/// 这是三个标题池中唯一留存的东西：任务的*类型*，而不是
/// 措辞。`Generic` 是日常板，`Alliance` 在两大派系达成一致后发布，
/// `Destiny` 则是一个世界只有一次的差事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuestKind {
    /// 日常板：剿灭强盗、采集草药、护送商队。
    Generic = 0,
    /// 两个派系之间的联合差事。
    Alliance = 1,
    /// 一个世界只有一次的差事。
    Destiny = 2,
}

impl QuestKind {
    /// 所有类型。
    pub const ALL: [Self; 3] = [Self::Generic, Self::Alliance, Self::Destiny];

    /// wire code 取值范围为 `0..=2`。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code，超出 `0..=2` 则返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Generic),
            1 => Some(Self::Alliance),
            2 => Some(Self::Destiny),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Generic => "generic",
            Self::Alliance => "alliance",
            Self::Destiny => "destiny",
        }
    }

    /// 该类型任务支付的报酬，以克谷物计。
    #[must_use]
    pub const fn reward(self) -> u32 {
        match self {
            Self::Generic => 20,
            Self::Alliance => 45,
            Self::Destiny => 120,
        }
    }

    /// 被指派的任务因目标取得突破而结单的几率（以 basis points 计）。
    #[must_use]
    pub const fn close_bp(self) -> i32 {
        match self {
            Self::Generic => 1_000,
            Self::Alliance => 2_000,
            Self::Destiny => 3_500,
        }
    }
}

/// 任务如何结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum QuestOutcome {
    /// 有人完成了它。
    Completed = 0,
    /// 无人完成，任务板放弃。
    Abandoned = 1,
    /// 任务尚未完成，目标已死亡。
    Mourned = 2,
}

impl QuestOutcome {
    /// 所有结果。
    pub const ALL: [Self; 3] = [Self::Completed, Self::Abandoned, Self::Mourned];

    /// wire code 取值范围为 `0..=2`。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code，超出 `0..=2` 则返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Completed),
            1 => Some(Self::Abandoned),
            2 => Some(Self::Mourned),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Abandoned => "abandoned",
            Self::Mourned => "mourned",
        }
    }

    /// 该任务是否付出报酬。
    #[must_use]
    pub const fn pays(self) -> bool {
        matches!(self, Self::Completed)
    }
}

/// 由 `poster` 在 `day` 发布、可选指定 `target` 的任务。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Quest {
    /// 稳定标识符（对日期、发布者与类型调用 [`crate::exploration::artifact_id`]）。
    pub quest_id: u64,
    /// 发布它的 being。
    pub poster: EntityId,
    /// 它所指的 being，如果有的话。
    pub target: Option<EntityId>,
    /// 它支付什么，以克谷物计。
    pub reward: u32,
    /// 旧引擎会从哪个池为它命名。
    pub kind: QuestKind,
    /// 它被发布时的本地日期。
    pub day: u32,
}

impl Quest {
    /// 把该事实编码为 payload 字节。缺失的 target 会写成十六个零字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(QUEST_LEN);
        payload.extend_from_slice(&self.quest_id.to_le_bytes());
        payload.extend_from_slice(&self.poster.raw().to_le_bytes());
        payload.extend_from_slice(
            &self
                .target
                .map_or(0u128, |target| target.raw())
                .to_le_bytes(),
        );
        payload.extend_from_slice(&self.reward.to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条发布事实，当类型、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_POSTED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != QUEST_LEN {
            return None;
        }
        let poster = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if poster.kind() != EntityKind::Being {
            return None;
        }
        let target_raw = u128::from_le_bytes(block(payload, 24));
        let target = if target_raw == 0 {
            None
        } else {
            let target = EntityId::from_raw(target_raw).ok()?;
            if target.kind() != EntityKind::Being {
                return None;
            }
            Some(target)
        };
        Some(Self {
            quest_id: u64::from_le_bytes(word(payload, 0)),
            poster,
            target,
            reward: u32::from_le_bytes(word4(payload, 40)),
            kind: QuestKind::from_code(payload[44])?,
            day: u32::from_le_bytes(word4(payload, 45)),
        })
    }

    /// 该任务是否指派给 `being`。
    #[must_use]
    pub fn aims_at(&self, being: EntityId) -> bool {
        self.target == Some(being)
    }
}

/// 由 `closer` 在 `day` 结单、结果为 `outcome` 的任务。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuestClose {
    /// 被结单的那个任务。
    pub quest_id: u64,
    /// 结单的那个 being。
    pub closer: EntityId,
    /// 它如何结束。
    pub outcome: QuestOutcome,
    /// 它被结单时的本地日期。
    pub day: u32,
}

impl QuestClose {
    /// 把该事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CLOSE_LEN);
        payload.extend_from_slice(&self.quest_id.to_le_bytes());
        payload.extend_from_slice(&self.closer.raw().to_le_bytes());
        payload.push(self.outcome.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条结单事实，当类型、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CLOSED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CLOSE_LEN {
            return None;
        }
        let closer = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if closer.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            quest_id: u64::from_le_bytes(word(payload, 0)),
            closer,
            outcome: QuestOutcome::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// 一个世界发布过的所有任务，以及每一个如何结束。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestLedger {
    quests: BTreeMap<u64, Quest>,
    closes: BTreeMap<u64, QuestClose>,
}

impl QuestLedger {
    /// 从已提交日志折叠出账本。
    ///
    /// 两种事实都是持久的，因此 fold 读取整份日志。超出
    /// [`crate::exploration::MAX_QUESTS`] 上限的任务从未由本 crate 写入，因此保存更多
    /// 条目的日志会按原样合并而不是被悄悄截断——上限在
    /// 写入侧强制。
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        Self::from_events(state.narrative.folded_events())
    }

    /// 从显式事件切片折叠出账本。
    #[must_use]
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(quest) = Quest::from_event(event) {
                ledger.quests.insert(quest.quest_id, quest);
            } else if let Some(close) = QuestClose::from_event(event) {
                let known = ledger.quests.contains_key(&close.quest_id);
                if known {
                    ledger.closes.insert(close.quest_id, close);
                }
            }
        }
        ledger
    }

    /// 发布一个任务。当世界已达上限时返回 `false`。
    pub fn post(&mut self, quest: Quest) -> bool {
        if self.quests.len() >= crate::exploration::MAX_QUESTS
            && !self.quests.contains_key(&quest.quest_id)
        {
            return false;
        }
        self.quests.insert(quest.quest_id, quest);
        true
    }

    /// 结单一个任务。当该任务从未发布、或已结单时返回 `false`。
    pub fn close(&mut self, close: QuestClose) -> bool {
        if !self.quests.contains_key(&close.quest_id) {
            return false;
        }
        if self.closes.contains_key(&close.quest_id) {
            return false;
        }
        self.closes.insert(close.quest_id, close);
        true
    }

    /// 所有任务，按标识符顺序。
    #[must_use]
    pub fn quests(&self) -> Vec<Quest> {
        self.quests.values().copied().collect()
    }

    /// 发布了多少任务。
    #[must_use]
    pub fn count(&self) -> usize {
        self.quests.len()
    }

    /// 任务板是否已满。
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.quests.len() >= crate::exploration::MAX_QUESTS
    }

    /// 该标识符对应的任务，如果它被发布过。
    #[must_use]
    pub fn quest(&self, quest_id: u64) -> Option<Quest> {
        self.quests.get(&quest_id).copied()
    }

    /// 任务如何结束，仍在进行中时为 `None`。
    #[must_use]
    pub fn close_of(&self, quest_id: u64) -> Option<QuestClose> {
        self.closes.get(&quest_id).copied()
    }

    /// 任务是否仍在进行。
    #[must_use]
    pub fn is_open(&self, quest_id: u64) -> bool {
        self.quests.contains_key(&quest_id) && !self.closes.contains_key(&quest_id)
    }

    /// 仍进行中的任务，按标识符顺序。
    #[must_use]
    pub fn open(&self) -> Vec<Quest> {
        self.quests
            .values()
            .filter(|quest| !self.closes.contains_key(&quest.quest_id))
            .copied()
            .collect()
    }

    /// 指派给某个 being 且仍在进行中的任务。
    #[must_use]
    pub fn aimed_at(&self, being: EntityId) -> Vec<Quest> {
        self.open()
            .into_iter()
            .filter(|quest| quest.aims_at(being))
            .collect()
    }

    /// 某个 being 发布的任务，按标识符顺序。
    #[must_use]
    pub fn posted_by(&self, being: EntityId) -> Vec<Quest> {
        self.quests
            .values()
            .filter(|quest| quest.poster == being)
            .copied()
            .collect()
    }

    /// 某个 being 结单的任务，按标识符顺序。
    #[must_use]
    pub fn closed_by(&self, being: EntityId) -> Vec<QuestClose> {
        self.closes
            .values()
            .filter(|close| close.closer == being)
            .copied()
            .collect()
    }

    /// 某个 being 从任务中赚得多少，以克谷物计。
    ///
    /// 只有 `Completed` 结单才付款，且按发布时的报酬付——因此这个数字是两条事实
    /// 上的 fold，而不是旧引擎会改动的计数器。
    #[must_use]
    pub fn earned_by(&self, being: EntityId) -> u32 {
        self.closes
            .values()
            .filter(|close| close.closer == being && close.outcome.pays())
            .filter_map(|close| self.quests.get(&close.quest_id))
            .fold(0u32, |total, quest| total.saturating_add(quest.reward))
    }

    /// 每种类型各发布多少任务，以 `(kind, count)` 对按类型顺序给出。
    #[must_use]
    pub fn by_kind(&self) -> Vec<(QuestKind, usize)> {
        QuestKind::ALL
            .into_iter()
            .map(|kind| {
                (
                    kind,
                    self.quests
                        .values()
                        .filter(|quest| quest.kind == kind)
                        .count(),
                )
            })
            .collect()
    }

    /// 给定一年的天数，某一本地年度内发布了多少任务。
    #[must_use]
    pub fn posted_in_year(&self, year: u32, days_per_year: u32) -> usize {
        self.quests
            .values()
            .filter(|quest| crate::exploration::year_of_day(quest.day, days_per_year) == year)
            .count()
    }
}

/// 某条事实被提交时的 tick，供需要按日分桶的调用方使用。
#[must_use]
pub fn day_of(state: &WorldState, now: Tick) -> u32 {
    crate::culture::day_of(state, now)
}

fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{EventActor, EventId, EventSequence, Payload, SystemId, WorldId};

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("valid kind"),
            EventActor::System(SystemId::new(33)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn quest(day: u32, poster: EntityId, target: Option<EntityId>, kind: QuestKind) -> Quest {
        Quest {
            quest_id: crate::exploration::artifact_id(kind.code(), day, poster),
            poster,
            target,
            reward: kind.reward(),
            kind,
            day,
        }
    }

    #[test]
    fn kinds_and_outcomes_round_trip_and_refuse_the_outside() {
        for kind in QuestKind::ALL {
            assert_eq!(QuestKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
            assert!(kind.reward() > 0);
        }
        assert_eq!(QuestKind::from_code(3), None);
        for outcome in QuestOutcome::ALL {
            assert_eq!(QuestOutcome::from_code(outcome.code()), Some(outcome));
            assert!(!outcome.as_str().is_empty());
            assert_eq!(outcome.pays(), outcome == QuestOutcome::Completed);
        }
        assert_eq!(QuestOutcome::from_code(3), None);
    }

    #[test]
    fn a_posting_round_trips_with_and_without_a_target() {
        let plain = quest(5, being(1), None, QuestKind::Generic);
        let aimed = quest(5, being(1), Some(being(2)), QuestKind::Destiny);
        assert_eq!(
            Quest::from_event(&envelope(
                EVENT_KIND_POSTED,
                1,
                plain.poster,
                plain.to_payload()
            )),
            Some(plain)
        );
        assert_eq!(
            Quest::from_event(&envelope(
                EVENT_KIND_POSTED,
                1,
                aimed.poster,
                aimed.to_payload()
            )),
            Some(aimed)
        );
        assert!(aimed.aims_at(being(2)));
        assert!(!plain.aims_at(being(2)));
    }

    #[test]
    fn a_posting_refuses_a_wrong_shape() {
        let plain = quest(5, being(1), None, QuestKind::Generic);
        assert_eq!(
            Quest::from_event(&envelope(
                EVENT_KIND_CLOSED,
                1,
                plain.poster,
                plain.to_payload()
            )),
            None
        );
        let mut short = plain.to_payload();
        short.pop();
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, short)),
            None
        );
        let mut bad_kind = plain.to_payload();
        bad_kind[44] = 9;
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, bad_kind)),
            None
        );
        let mut bad_poster = plain.to_payload();
        bad_poster[8..24].copy_from_slice(
            &EntityId::from_parts(EntityKind::Region, 1)
                .expect("valid")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, bad_poster)),
            None
        );
        let mut bad_target = plain.to_payload();
        bad_target[24..40].copy_from_slice(
            &EntityId::from_parts(EntityKind::Region, 2)
                .expect("valid")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            Quest::from_event(&envelope(EVENT_KIND_POSTED, 1, plain.poster, bad_target)),
            None
        );
    }

    #[test]
    fn a_closing_round_trips_and_refuses_a_wrong_shape() {
        let close = QuestClose {
            quest_id: 7,
            closer: being(3),
            outcome: QuestOutcome::Completed,
            day: 30,
        };
        assert_eq!(
            QuestClose::from_event(&envelope(
                EVENT_KIND_CLOSED,
                1,
                being(3),
                close.to_payload()
            )),
            Some(close)
        );
        assert_eq!(
            QuestClose::from_event(&envelope(
                EVENT_KIND_POSTED,
                1,
                being(3),
                close.to_payload()
            )),
            None
        );
        let mut bad_outcome = close.to_payload();
        bad_outcome[24] = 5;
        assert_eq!(
            QuestClose::from_event(&envelope(EVENT_KIND_CLOSED, 1, being(3), bad_outcome)),
            None
        );
        let mut bad_closer = close.to_payload();
        bad_closer[8..24].copy_from_slice(
            &EntityId::from_parts(EntityKind::Faction, 4)
                .expect("valid")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            QuestClose::from_event(&envelope(EVENT_KIND_CLOSED, 1, being(3), bad_closer)),
            None
        );
    }

    #[test]
    fn the_fold_tracks_open_and_closed_missions() {
        let first = quest(5, being(1), Some(being(7)), QuestKind::Alliance);
        let second = quest(9, being(2), None, QuestKind::Generic);
        let close = QuestClose {
            quest_id: first.quest_id,
            closer: being(7),
            outcome: QuestOutcome::Completed,
            day: 12,
        };
        let events = vec![
            envelope(EVENT_KIND_POSTED, 1, first.poster, first.to_payload()),
            envelope(EVENT_KIND_POSTED, 2, second.poster, second.to_payload()),
            envelope(EVENT_KIND_CLOSED, 3, being(7), close.to_payload()),
        ];
        let ledger = QuestLedger::from_events(&events);
        assert_eq!(ledger.count(), 2);
        assert!(!ledger.is_open(first.quest_id));
        assert!(ledger.is_open(second.quest_id));
        assert_eq!(ledger.close_of(first.quest_id), Some(close));
        assert_eq!(ledger.open(), vec![second]);
        assert_eq!(ledger.aimed_at(being(7)), Vec::<Quest>::new());
        assert_eq!(ledger.posted_by(being(2)), vec![second]);
        assert_eq!(ledger.closed_by(being(7)), vec![close]);
        assert_eq!(ledger.earned_by(being(7)), QuestKind::Alliance.reward());
        assert_eq!(ledger.earned_by(being(5)), 0);
        assert_eq!(
            ledger.by_kind(),
            vec![
                (QuestKind::Generic, 1),
                (QuestKind::Alliance, 1),
                (QuestKind::Destiny, 0),
            ]
        );
        assert_eq!(
            ledger.posted_in_year(0, crate::exploration::DEFAULT_DAYS_PER_YEAR),
            2
        );
    }

    #[test]
    fn a_mission_cannot_be_closed_twice_or_closed_unposted() {
        let mut ledger = QuestLedger::default();
        let quest = quest(5, being(1), None, QuestKind::Generic);
        assert!(!ledger.close(QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Completed,
            day: 6,
        }));
        assert!(ledger.post(quest));
        let close = QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Completed,
            day: 6,
        };
        assert!(ledger.close(close));
        assert!(!ledger.close(QuestClose { day: 7, ..close }));
        assert_eq!(ledger.close_of(quest.quest_id), Some(close));
    }

    #[test]
    fn an_abandoned_mission_pays_nothing_but_the_targets_death_is_mourned() {
        let quest = quest(5, being(1), Some(being(2)), QuestKind::Destiny);
        let abandoned = QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Abandoned,
            day: 40,
        };
        let mourned = QuestClose {
            quest_id: quest.quest_id,
            closer: being(1),
            outcome: QuestOutcome::Mourned,
            day: 40,
        };
        for close in [abandoned, mourned] {
            let ledger = QuestLedger::from_events(&[
                envelope(EVENT_KIND_POSTED, 1, quest.poster, quest.to_payload()),
                envelope(EVENT_KIND_CLOSED, 2, being(1), close.to_payload()),
            ]);
            assert_eq!(ledger.earned_by(being(1)), 0);
            assert_eq!(ledger.close_of(quest.quest_id), Some(close));
        }
    }

    #[test]
    fn the_board_ceiling_stops_new_missions() {
        let mut ledger = QuestLedger::default();
        for counter in 1..=crate::exploration::MAX_QUESTS as u128 {
            let quest = quest(counter as u32, being(counter), None, QuestKind::Generic);
            assert!(ledger.post(quest));
        }
        assert!(ledger.is_full());
        assert_eq!(ledger.count(), crate::exploration::MAX_QUESTS);
        let extra = quest(999, being(999), None, QuestKind::Generic);
        assert!(!ledger.post(extra));
        assert_eq!(ledger.count(), crate::exploration::MAX_QUESTS);
    }

    #[test]
    fn today_is_read_from_the_calendar_not_the_host() {
        let state = WorldState::default();
        assert_eq!(day_of(&state, Tick::ZERO), 0);
    }
}
