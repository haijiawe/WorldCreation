//! 野外的地牢：发现、评级与深入（CAP-069）。
//!
//! 旧的 `AdventureExplorationEngine` 保存一个 `dungeons: DungeonRecord[]`，其中带生成的字符串
//! id、自由形式的 `difficulty`、一个 `explored` 标志与一个可选探索者。这里一个地牢是
//! 两条事实——它被发现了，以及有人进去了——关于它的每个问题都是一次折叠。
//!
//! 实际后果是：**地牢不是实体。** 没有东西能走进它，因为
//! `WorldState::has_entity` 对它一无所知。一次深入所记录的是某个 being 去过
//! 某种危险之处并回来了（或没有回来）；其后果是深入那个 being 的
//! 能量，以及在最糟评级下，它的生命。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。标识符是 [`crate::exploration::artifact_id`] 的输出，
//! 因此同一个世界的两次回放会到达同一个地牢，且记录按
//! [`MAX_DUNGEONS`].

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, KindId, Tick};

use crate::state::WorldState;

/// 事实种类：在一个地区发现了一个地牢。
pub const EVENT_KIND_DISCOVERED: &str = "exploration.dungeon_discovered";
/// 事实种类：一个地牢被深入过。
pub const EVENT_KIND_DELVED: &str = "exploration.dungeon_delved";

/// 一次发现的 payload 长度：id(8) + region(16) + tier(1) + day(4)。
pub const DUNGEON_LEN: usize = 8 + 16 + 1 + 4;
/// 一次深入的 payload 长度：id(8) + delver(16) + outcome(1) + day(4)。
pub const DELVE_LEN: usize = 8 + 16 + 1 + 4;

/// 为与其他事实模块对称而保留的别名。
pub const MAX_DISCOVERY_PAYLOAD_LEN: usize = DUNGEON_LEN;
/// 为与其他事实模块对称而保留的别名。
pub const MAX_DELVE_PAYLOAD_LEN: usize = DELVE_LEN;

/// 发现的事实种类。
///
/// # Errors
///
/// 当种类字符串不是合法的
/// [`world_domain::KindId`].
pub fn discovered_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_DISCOVERED)
}

/// 深入的事实种类。
///
/// # Errors
///
/// 见 [`discovered_kind`]。
pub fn delved_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_DELVED)
}

/// 旧引擎自由形式的 `difficulty` 在这里允许读到多危险。
///
/// 层级是封闭集合，以便折叠能校验回放：集合之外的记录会被
/// 解码器拒绝而不是钳制，因为会钳制的解码器会掩盖损坏的日志。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DungeonTier {
    /// 1 级 —— 一处浅坑。
    Shallow = 1,
    /// 2 级 —— 一处不大的洞穴系统。
    Modest = 2,
    /// 3 级 —— 一片深埋的废墟。
    Deep = 3,
    /// 4 级 —— 一座庞大的建筑群。
    Vast = 4,
    /// 5 级 —— 一处深渊之地。
    Abyssal = 5,
}

impl DungeonTier {
    /// 全部层级，最浅的在前。
    pub const ALL: [Self; 5] = [
        Self::Shallow,
        Self::Modest,
        Self::Deep,
        Self::Vast,
        Self::Abyssal,
    ];

    /// 线上编码，`1..=5`。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码线上编码，超出 `1..=5` 时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Shallow),
            2 => Some(Self::Modest),
            3 => Some(Self::Deep),
            4 => Some(Self::Vast),
            5 => Some(Self::Abyssal),
            _ => None,
        }
    }

    /// 投影与测试中使用的稳定英文名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Shallow => "shallow",
            Self::Modest => "modest",
            Self::Deep => "deep",
            Self::Vast => "vast",
            Self::Abyssal => "abyssal",
        }
    }

    /// 深入者在进入时耗费的能量，以整池的基点计。
    #[must_use]
    pub const fn cost_bp(self) -> i32 {
        match self {
            Self::Shallow => 500,
            Self::Modest => 1_500,
            Self::Deep => 2_500,
            Self::Vast => 3_500,
            Self::Abyssal => 5_000,
        }
    }

    /// 深入会杀死深入者的几率（以基点计）。
    #[must_use]
    pub const fn lethal_bp(self) -> i32 {
        match self {
            Self::Shallow => 0,
            Self::Modest => 200,
            Self::Deep => 800,
            Self::Vast => 1_800,
            Self::Abyssal => 3_500,
        }
    }
}

/// 一次深入是如何结束的。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DelveOutcome {
    /// 深入者抵达了底部并回来了。
    Claimed = 0,
    /// 深入者活着折返。
    Repelled = 1,
    /// 深入者没有回来。
    Perished = 2,
}

impl DelveOutcome {
    /// 全部结局。
    pub const ALL: [Self; 3] = [Self::Claimed, Self::Repelled, Self::Perished];

    /// 线上编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码线上编码，超出 `0..=2` 时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Claimed),
            1 => Some(Self::Repelled),
            2 => Some(Self::Perished),
            _ => None,
        }
    }

    /// 稳定的英文名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claimed => "claimed",
            Self::Repelled => "repelled",
            Self::Perished => "perished",
        }
    }

    /// 深入者事后是否仍然存活。
    #[must_use]
    pub const fn survives(self) -> bool {
        !matches!(self, Self::Perished)
    }
}

/// 一个在 `day` 于 `region` 被发现、评级为 `tier`、标识符为 `dungeon_id` 的地牢。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dungeon {
    /// 稳定的标识符（对日子与地区做 [`crate::exploration::artifact_id`]）。
    pub dungeon_id: u64,
    /// 它被发现于哪个地区。
    pub region: EntityId,
    /// 它的危险评级。
    pub tier: DungeonTier,
    /// 它被发现的本地日。
    pub day: u32,
}

impl Dungeon {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DUNGEON_LEN);
        payload.extend_from_slice(&self.dungeon_id.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.tier.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条发现事实，当种类、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DISCOVERED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DUNGEON_LEN {
            return None;
        }
        let region = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if region.kind() != EntityKind::Region {
            return None;
        }
        Some(Self {
            dungeon_id: u64::from_le_bytes(word(payload, 0)),
            region,
            tier: DungeonTier::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// `delver` 在 `day` 对 `dungeon_id` 的一次深入，结局为 `outcome`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Delve {
    /// 被进入的地牢。
    pub dungeon_id: u64,
    /// 进去的那个 being。
    pub delver: EntityId,
    /// 它是如何结束的。
    pub outcome: DelveOutcome,
    /// 事情发生的本地日。
    pub day: u32,
}

impl Delve {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DELVE_LEN);
        payload.extend_from_slice(&self.dungeon_id.to_le_bytes());
        payload.extend_from_slice(&self.delver.raw().to_le_bytes());
        payload.push(self.outcome.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条深入事实，当种类、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DELVED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DELVE_LEN {
            return None;
        }
        let delver = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if delver.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            dungeon_id: u64::from_le_bytes(word(payload, 0)),
            delver,
            outcome: DelveOutcome::from_code(payload[24])?,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// 一个世界找到的每个地牢，以及对它们的每次深入。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DungeonLedger {
    dungeons: BTreeMap<u64, Dungeon>,
    delves: Vec<Delve>,
}

impl DungeonLedger {
    /// 从已提交日志折叠出账本。
    ///
    /// 两种事实种类都是永久的：一个地牢不会停止曾经被发现过，因此折叠读取
    /// 整个日志。超出 [`MAX_DUNGEONS`] 的记录不会再被折叠——系统拒绝
    /// 写入它们，因此持有更多的日志来自本 crate 之外，并会按已满上报，
    /// 而不是被静默合并。
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        let mut ledger = Self::default();
        for event in state.narrative.folded_events() {
            if let Some(dungeon) = Dungeon::from_event(event) {
                ledger.discover(dungeon);
            } else if let Some(delve) = Delve::from_event(event) {
                ledger.delves.push(delve);
            }
        }
        ledger
    }

    /// 从一段显式事件切片折叠出账本。
    #[must_use]
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(dungeon) = Dungeon::from_event(event) {
                ledger.discover(dungeon);
            } else if let Some(delve) = Delve::from_event(event) {
                ledger.delves.push(delve);
            }
        }
        ledger
    }

    fn discover(&mut self, dungeon: Dungeon) {
        if self.dungeons.len() < crate::exploration::MAX_DUNGEONS
            || self.dungeons.contains_key(&dungeon.dungeon_id)
        {
            self.dungeons.insert(dungeon.dungeon_id, dungeon);
        }
    }

    /// 记录一次深入。当地牢从未在此被发现过时返回 `false`。
    pub fn delve(&mut self, delve: Delve) -> bool {
        if !self.dungeons.contains_key(&delve.dungeon_id) {
            return false;
        }
        self.delves.push(delve);
        true
    }

    /// 地牢，按标识符顺序。
    #[must_use]
    pub fn dungeons(&self) -> Vec<Dungeon> {
        self.dungeons.values().copied().collect()
    }

    /// 发现过多少个地牢。
    #[must_use]
    pub fn count(&self) -> usize {
        self.dungeons.len()
    }

    /// 这个世界是否已达到其地牢上限。
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.dungeons.len() >= crate::exploration::MAX_DUNGEONS
    }

    /// 那个标识符对应的地牢，若曾被找到。
    #[must_use]
    pub fn dungeon(&self, dungeon_id: u64) -> Option<Dungeon> {
        self.dungeons.get(&dungeon_id).copied()
    }

    /// 某一层级的全部地牢，按标识符顺序。
    #[must_use]
    pub fn by_tier(&self, tier: DungeonTier) -> Vec<Dungeon> {
        self.dungeons
            .values()
            .filter(|dungeon| dungeon.tier == tier)
            .copied()
            .collect()
    }

    /// 最先进入某个地牢的深入者，若有人进去过。
    #[must_use]
    pub fn first_delver(&self, dungeon_id: u64) -> Option<EntityId> {
        self.delves
            .iter()
            .find(|delve| delve.dungeon_id == dungeon_id)
            .map(|delve| delve.delver)
    }

    /// 结束了某个 being 生命的那个地牢，若存在。
    #[must_use]
    pub fn death(&self, being: EntityId) -> Option<Delve> {
        self.delves
            .iter()
            .find(|delve| delve.delver == being && !delve.outcome.survives())
            .copied()
    }

    /// 一个 being 深入过的标识符，按日志顺序。
    #[must_use]
    pub fn delved_by(&self, being: EntityId) -> Vec<u64> {
        self.delves
            .iter()
            .filter(|delve| delve.delver == being)
            .map(|delve| delve.dungeon_id)
            .collect()
    }

    /// 尚无人涉足的地牢。
    #[must_use]
    pub fn untried(&self) -> Vec<Dungeon> {
        self.dungeons
            .values()
            .filter(|dungeon| {
                !self
                    .delves
                    .iter()
                    .any(|delve| delve.dungeon_id == dungeon.dungeon_id)
            })
            .copied()
            .collect()
    }

    /// 有人抵达了底部的地牢。
    #[must_use]
    pub fn claimed(&self) -> Vec<Dungeon> {
        self.dungeons
            .values()
            .filter(|dungeon| {
                self.delves.iter().any(|delve| {
                    delve.dungeon_id == dungeon.dungeon_id && delve.outcome == DelveOutcome::Claimed
                })
            })
            .copied()
            .collect()
    }

    /// 已记录多少次深入。
    #[must_use]
    pub fn delve_count(&self) -> usize {
        self.delves.len()
    }

    /// 仍然无人涉足的最危险层级，若存在。
    #[must_use]
    pub fn hardest_untried(&self) -> Option<Dungeon> {
        self.untried()
            .into_iter()
            .max_by_key(|dungeon| (dungeon.tier, std::cmp::Reverse(dungeon.dungeon_id)))
    }
}

/// 一条事实提交时的 tick，供需要按日分桶的调用方使用。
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
    use world_domain::{EventActor, EventId, EventSequence, Payload, WorldId};

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("valid identifier")
    }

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
            EventActor::System(world_domain::SystemId::new(33)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn discovery(day: u32, region: EntityId, tier: DungeonTier) -> Dungeon {
        Dungeon {
            dungeon_id: crate::exploration::artifact_id(1, day, region),
            region,
            tier,
            day,
        }
    }

    #[test]
    fn tiers_and_outcomes_round_trip_and_refuse_the_outside() {
        for tier in DungeonTier::ALL {
            assert_eq!(DungeonTier::from_code(tier.code()), Some(tier));
            assert!(!tier.as_str().is_empty());
            assert!(tier.cost_bp() > 0);
        }
        assert_eq!(DungeonTier::from_code(0), None);
        assert_eq!(DungeonTier::from_code(6), None);
        for outcome in DelveOutcome::ALL {
            assert_eq!(DelveOutcome::from_code(outcome.code()), Some(outcome));
            assert!(!outcome.as_str().is_empty());
        }
        assert_eq!(DelveOutcome::from_code(3), None);
        assert!(DelveOutcome::Claimed.survives());
        assert!(DelveOutcome::Repelled.survives());
        assert!(!DelveOutcome::Perished.survives());
    }

    #[test]
    fn deeper_places_cost_more_and_kill_more_often() {
        let mut previous_cost = 0;
        let mut previous_risk = 0;
        for tier in DungeonTier::ALL {
            assert!(tier.cost_bp() > previous_cost);
            assert!(tier.lethal_bp() >= previous_risk);
            previous_cost = tier.cost_bp();
            previous_risk = tier.lethal_bp();
        }
        assert_eq!(DungeonTier::Shallow.lethal_bp(), 0);
    }

    #[test]
    fn a_discovery_round_trips_and_refuses_a_wrong_shape() {
        let dungeon = discovery(40, region(3), DungeonTier::Deep);
        let decoded = Dungeon::from_event(&envelope(
            EVENT_KIND_DISCOVERED,
            1,
            dungeon.region,
            dungeon.to_payload(),
        ));
        assert_eq!(decoded, Some(dungeon));

        assert_eq!(
            Dungeon::from_event(&envelope(
                EVENT_KIND_DELVED,
                1,
                dungeon.region,
                dungeon.to_payload()
            )),
            None
        );
        let mut short = dungeon.to_payload();
        short.pop();
        assert_eq!(
            Dungeon::from_event(&envelope(EVENT_KIND_DISCOVERED, 1, dungeon.region, short)),
            None
        );
        let mut bad_tier = dungeon.to_payload();
        bad_tier[24] = 9;
        assert_eq!(
            Dungeon::from_event(&envelope(
                EVENT_KIND_DISCOVERED,
                1,
                dungeon.region,
                bad_tier
            )),
            None
        );
        let mut bad_subject = dungeon.to_payload();
        bad_subject[8..24].copy_from_slice(&being(3).raw().to_le_bytes());
        assert_eq!(
            Dungeon::from_event(&envelope(
                EVENT_KIND_DISCOVERED,
                1,
                dungeon.region,
                bad_subject
            )),
            None
        );
    }

    #[test]
    fn a_delve_round_trips_and_refuses_a_wrong_shape() {
        let delve = Delve {
            dungeon_id: 7,
            delver: being(2),
            outcome: DelveOutcome::Claimed,
            day: 41,
        };
        let decoded = Delve::from_event(&envelope(
            EVENT_KIND_DELVED,
            1,
            being(2),
            delve.to_payload(),
        ));
        assert_eq!(decoded, Some(delve));

        let mut bad_kind = delve.to_payload();
        bad_kind[0] = 0;
        let mut bad_subject = delve.to_payload();
        bad_subject[8..24].copy_from_slice(&region(2).raw().to_le_bytes());
        assert_eq!(
            Delve::from_event(&envelope(EVENT_KIND_DELVED, 1, being(2), bad_subject)),
            None
        );
        assert_eq!(
            Delve::from_event(&envelope(
                EVENT_KIND_DISCOVERED,
                1,
                being(2),
                delve.to_payload()
            )),
            None
        );
        let mut bad_outcome = delve.to_payload();
        bad_outcome[24] = 7;
        assert_eq!(
            Delve::from_event(&envelope(EVENT_KIND_DELVED, 1, being(2), bad_outcome)),
            None
        );
    }

    #[test]
    fn the_fold_orders_records_and_tracks_delves() {
        let first = discovery(10, region(1), DungeonTier::Shallow);
        let second = discovery(12, region(2), DungeonTier::Abyssal);
        let delve = Delve {
            dungeon_id: second.dungeon_id,
            delver: being(5),
            outcome: DelveOutcome::Claimed,
            day: 13,
        };
        let events = vec![
            envelope(EVENT_KIND_DISCOVERED, 1, first.region, first.to_payload()),
            envelope(EVENT_KIND_DISCOVERED, 2, second.region, second.to_payload()),
            envelope(EVENT_KIND_DELVED, 3, being(5), delve.to_payload()),
        ];
        let ledger = DungeonLedger::from_events(&events);
        assert_eq!(ledger.count(), 2);
        assert_eq!(ledger.delve_count(), 1);
        assert_eq!(ledger.dungeon(second.dungeon_id), Some(second));
        assert_eq!(ledger.first_delver(second.dungeon_id), Some(being(5)));
        assert_eq!(ledger.first_delver(first.dungeon_id), None);
        assert_eq!(ledger.claimed(), vec![second]);
        assert_eq!(ledger.untried(), vec![first]);
        assert_eq!(ledger.delved_by(being(5)), vec![second.dungeon_id]);
        assert_eq!(ledger.death(being(5)), None);
        assert_eq!(ledger.by_tier(DungeonTier::Shallow), vec![first]);
        assert_eq!(ledger.hardest_untried(), Some(first));
    }

    #[test]
    fn a_delve_into_an_unfound_place_is_not_recorded() {
        let mut ledger = DungeonLedger::default();
        assert!(!ledger.delve(Delve {
            dungeon_id: 11,
            delver: being(1),
            outcome: DelveOutcome::Repelled,
            day: 1,
        }));
        assert_eq!(ledger.delve_count(), 0);
        let dungeon = discovery(1, region(1), DungeonTier::Modest);
        ledger.discover(dungeon);
        assert!(ledger.delve(Delve {
            dungeon_id: dungeon.dungeon_id,
            delver: being(1),
            outcome: DelveOutcome::Repelled,
            day: 2,
        }));
        assert_eq!(ledger.delve_count(), 1);
        assert_eq!(ledger.death(being(1)), None);
    }

    #[test]
    fn a_perished_delver_is_a_death() {
        let dungeon = discovery(1, region(1), DungeonTier::Abyssal);
        let delve = Delve {
            dungeon_id: dungeon.dungeon_id,
            delver: being(9),
            outcome: DelveOutcome::Perished,
            day: 3,
        };
        let ledger = DungeonLedger::from_events(&[
            envelope(
                EVENT_KIND_DISCOVERED,
                1,
                dungeon.region,
                dungeon.to_payload(),
            ),
            envelope(EVENT_KIND_DELVED, 2, being(9), delve.to_payload()),
        ]);
        assert_eq!(ledger.death(being(9)), Some(delve));
    }

    #[test]
    fn the_ceiling_stops_new_discoveries_but_keeps_known_ones() {
        let mut ledger = DungeonLedger::default();
        for counter in 1..=crate::exploration::MAX_DUNGEONS as u128 {
            ledger.discover(discovery(
                counter as u32,
                region(counter),
                DungeonTier::Shallow,
            ));
        }
        assert!(ledger.is_full());
        assert_eq!(ledger.count(), crate::exploration::MAX_DUNGEONS);
        // 重新折叠一条已知记录即便在上限处也是幂等的。
        let known = discovery(1, region(1), DungeonTier::Shallow);
        ledger.discover(known);
        assert_eq!(ledger.count(), crate::exploration::MAX_DUNGEONS);
        // 新的记录会被拒绝。
        ledger.discover(discovery(999, region(999), DungeonTier::Shallow));
        assert_eq!(ledger.count(), crate::exploration::MAX_DUNGEONS);
    }

    #[test]
    fn today_is_read_from_the_calendar_not_the_host() {
        let mut state = WorldState::default();
        assert_eq!(day_of(&state, Tick::ZERO), 0);
        state.meta.clock.day_length_ticks = 4;
        assert_eq!(day_of(&state, Tick::new(4)), 1);
    }
}
