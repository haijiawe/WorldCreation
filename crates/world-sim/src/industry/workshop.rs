//! 工坊：聚落存放其机械之处（CAP-046）。
//!
//! 旧引擎持有 `steamWorkshops: SteamWorkshop[]`，元素为
//! `{ id, locationId, ownerBeingId, scale 1..5, specialty, powerLevel }`，每年以 10% 的概率
//! 扩建其中一座，并在城市出现时以 50% 的概率新建一座。这里，一座工坊是
//! 两条事实——它被建立、以及它后来变大了——而关于它的一切问题都是一次 fold。
//!
//! 后果是明说而非隐藏的：**工坊不是实体。** 没有什么能
//! 被送往它，[`crate::state::WorldState::has_entity`] 也不知道它存在，因此工坊
//! 永远不能作为事件主体。它的事实归档在它所处的*地点*之下，而地点
//! 是存在的，同时工坊自带稳定的 `u64`，使两条事实可以配对。
//!
//! # 资源门槛
//!
//! 旧引擎纯粹凭抛硬币建立工坊：十个人、粮库空空的
//! 城市与富庶城市获得工坊的概率相同。CAP-046 的验收要求资源
//! 约束，因此 [`has_materials`] 要求地点至少持有
//! [`crate::industry::MIN_FOOD_FOR_WORKSHOP`] 克粮食，才可在该处建立工坊。
//! 掷骰落在饥饿的小镇上便什么也不归档，来年再试。

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope};

use crate::state::WorldState;

/// 事实类型：某地点建立了一座工坊。
pub const EVENT_KIND_WORKSHOP_FOUNDED: &str = "industry.workshop_founded";
/// 事实类型：现有工坊提升了一档规模。
pub const EVENT_KIND_WORKSHOP_EXPANDED: &str = "industry.workshop_expanded";

/// 建立事实的 payload 长度：id(8) + location(16) + founder(16) + scale(1) + specialty(1)
/// + day(4) = 46 字节。
pub const WORKSHOP_LEN: usize = 8 + 16 + 16 + 1 + 1 + 4;

/// 扩建事实的 payload 长度：id(8) + location(16) + scale(1) + day(4) = 29 字节。
pub const EXPANSION_LEN: usize = 8 + 16 + 1 + 4;

/// 建立事实的事实类型。
///
/// # Errors
///
/// 当类型字符串不是有效字面量时返回 [`world_domain::DomainError`]。
/// [`world_domain::KindId`].
pub fn founded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_WORKSHOP_FOUNDED)
}

/// 扩建事实的事实类型。
///
/// # Errors
///
/// 参见 [`founded_kind`]。
pub fn expanded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_WORKSHOP_EXPANDED)
}

/// 工坊有多大，`1..=5`。旧的 `scale 1..5` 作为封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkshopScale {
    /// 单台工作台。
    Bench = 1,
    /// A shed.
    Shed = 2,
    /// A works.
    Works = 3,
    /// 一座制造工场。
    Manufactory = 4,
    /// A complex.
    Complex = 5,
}

impl WorkshopScale {
    /// 建立时可携带的最低规模。
    pub const LOWEST: Self = Self::Bench;

    /// 工坊可达到的最高规模。
    pub const HIGHEST: Self = Self::Complex;

    /// 全部规模，由小到大。
    pub const ALL: [Self; 5] = [
        Self::Bench,
        Self::Shed,
        Self::Works,
        Self::Manufactory,
        Self::Complex,
    ];

    /// wire code 取值，`1..=5`。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码 wire code；超出 `1..=5` 时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Bench),
            2 => Some(Self::Shed),
            3 => Some(Self::Works),
            4 => Some(Self::Manufactory),
            5 => Some(Self::Complex),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bench => "bench",
            Self::Shed => "shed",
            Self::Works => "works",
            Self::Manufactory => "manufactory",
            Self::Complex => "complex",
        }
    }

    /// 上升一步；已在 [`Self::HIGHEST`] 时返回 `None`。
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        if self.code() >= Self::HIGHEST.code() {
            return None;
        }
        Self::from_code(self.code() + 1)
    }

    /// 该规模的工坊可容纳多少 being。
    ///
    /// 旧引擎没有这种读数；它只把 `scale` 当显示数字用。推导出
    /// 劳动力让规模成为承重结构而非装饰，这也正是投影会取用的
    /// 数字。
    #[must_use]
    pub const fn workforce(self) -> u32 {
        match self {
            Self::Bench => 1,
            Self::Shed => 2,
            Self::Works => 4,
            Self::Manufactory => 8,
            Self::Complex => 16,
        }
    }
}

/// 工坊专精于什么——旧的 `WORKSHOP_SPECIALTIES`，封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Specialty {
    /// 机械制造。
    Mechanical = 0,
    /// 蒸汽动力。
    SteamPower = 1,
    /// 齿轮切削。
    Gearcraft = 2,
    /// 青铜锻造。
    BronzeForging = 3,
    /// 精密仪器。
    PrecisionInstruments = 4,
}

impl Specialty {
    /// 全部专精，按 wire code 顺序。
    pub const ALL: [Self; 5] = [
        Self::Mechanical,
        Self::SteamPower,
        Self::Gearcraft,
        Self::BronzeForging,
        Self::PrecisionInstruments,
    ];

    /// wire code。已有编号永不重新分配。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Mechanical => 0,
            Self::SteamPower => 1,
            Self::Gearcraft => 2,
            Self::BronzeForging => 3,
            Self::PrecisionInstruments => 4,
        }
    }

    /// [`Self::code`] 的逆运算。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Mechanical),
            1 => Some(Self::SteamPower),
            2 => Some(Self::Gearcraft),
            3 => Some(Self::BronzeForging),
            4 => Some(Self::PrecisionInstruments),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mechanical => "mechanical",
            Self::SteamPower => "steam_power",
            Self::Gearcraft => "gearcraft",
            Self::BronzeForging => "bronze_forging",
            Self::PrecisionInstruments => "precision_instruments",
        }
    }

    /// 从有界掷骰中选择专精，因此选择是掷骰的纯函数。
    #[must_use]
    pub const fn for_roll(roll: u32) -> Self {
        match roll % 5 {
            0 => Self::Mechanical,
            1 => Self::SteamPower,
            2 => Self::Gearcraft,
            3 => Self::BronzeForging,
            _ => Self::PrecisionInstruments,
        }
    }
}

/// 由某个 being 在某日于某地点建立的一座工坊。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Workshop {
    /// 稳定标识符，[`crate::industry::workshop_id`]`(day, location)`。
    pub workshop_id: u64,
    /// 它所处的地点。
    pub location: EntityId,
    /// 把它建起来的 being。
    pub founder: EntityId,
    /// 初始规模。
    pub scale: WorkshopScale,
    /// 它生产什么。
    pub specialty: Specialty,
    /// 建立的本地日。
    pub day: u32,
}

impl Workshop {
    /// 把该事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WORKSHOP_LEN);
        payload.extend_from_slice(&self.workshop_id.to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.extend_from_slice(&self.founder.raw().to_le_bytes());
        payload.push(self.scale.code());
        payload.push(self.specialty.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码建立事实；类型、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORKSHOP_FOUNDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != WORKSHOP_LEN {
            return None;
        }
        let location = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if location.kind() != EntityKind::Location {
            return None;
        }
        let founder = EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?;
        if founder.kind() != EntityKind::Being {
            return None;
        }
        Some(Self {
            workshop_id: u64::from_le_bytes(word_at(payload, 0)?),
            location,
            founder,
            scale: WorkshopScale::from_code(*payload.get(40)?)?,
            specialty: Specialty::from_code(*payload.get(41)?)?,
            day: u32::from_le_bytes(word4_at(payload, 42)?),
        })
    }
}

/// 某日提升了一档规模的工坊。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Expansion {
    /// 变大的那座工坊。
    pub workshop_id: u64,
    /// 它所处的地点，重复在此以便该事实自足。
    pub location: EntityId,
    /// 它达到的规模。
    pub scale: WorkshopScale,
    /// 此事发生的本地日。
    pub day: u32,
}

impl Expansion {
    /// 把该事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXPANSION_LEN);
        payload.extend_from_slice(&self.workshop_id.to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.push(self.scale.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码扩建事实；类型、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORKSHOP_EXPANDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EXPANSION_LEN {
            return None;
        }
        let location = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if location.kind() != EntityKind::Location {
            return None;
        }
        Some(Self {
            workshop_id: u64::from_le_bytes(word_at(payload, 0)?),
            location,
            scale: WorkshopScale::from_code(*payload.get(24)?)?,
            day: u32::from_le_bytes(word4_at(payload, 25)?),
        })
    }
}

/// 一个世界建过的全部工坊，以及各自达到的规模。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorkshopLedger {
    workshops: BTreeMap<u64, Workshop>,
}

impl WorkshopLedger {
    /// 从已提交日志 fold 出该账本。
    ///
    /// 按构造，建立事实在日志中先出现（工坊不可能在存在之前被扩建），
    /// 因此一趟即可；扩建指名未知工坊时予以忽略，
    /// 而不是为它凭空造一条建立事实。
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        Self::from_events(state.narrative.folded_events())
    }

    /// 从显式的事件切片 fold 出该账本。
    #[must_use]
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(workshop) = Workshop::from_event(event) {
                ledger.found(workshop);
            } else if let Some(expansion) = Expansion::from_event(event) {
                ledger.expand(expansion);
            }
        }
        ledger
    }

    /// 记录一次建立。世界达到 [`crate::industry::MAX_WORKSHOPS`] 后拒绝，
    /// 除非该标识符已知（重新 fold 不能丢失它）。
    pub fn found(&mut self, workshop: Workshop) -> bool {
        if self.workshops.len() >= crate::industry::MAX_WORKSHOPS
            && !self.workshops.contains_key(&workshop.workshop_id)
        {
            return false;
        }
        self.workshops.insert(workshop.workshop_id, workshop);
        true
    }

    /// 记录一次扩建。工坊未知或规模未上升时拒绝。
    pub fn expand(&mut self, expansion: Expansion) -> bool {
        let Some(workshop) = self.workshops.get_mut(&expansion.workshop_id) else {
            return false;
        };
        if expansion.scale <= workshop.scale {
            return false;
        }
        workshop.scale = expansion.scale;
        true
    }

    /// 全部工坊，按标识符顺序排列。
    #[must_use]
    pub fn workshops(&self) -> Vec<Workshop> {
        self.workshops.values().copied().collect()
    }

    /// 存在多少座工坊。
    #[must_use]
    pub fn count(&self) -> usize {
        self.workshops.len()
    }

    /// 世界是否已达到工坊上限。
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.workshops.len() >= crate::industry::MAX_WORKSHOPS
    }

    /// 该标识符对应的工坊（若存在）。
    #[must_use]
    pub fn workshop(&self, workshop_id: u64) -> Option<Workshop> {
        self.workshops.get(&workshop_id).copied()
    }

    /// 位于某地点的全部工坊，按标识符顺序排列。
    #[must_use]
    pub fn of_location(&self, location: EntityId) -> Vec<Workshop> {
        self.workshops
            .values()
            .filter(|workshop| workshop.location == location)
            .copied()
            .collect()
    }

    /// 某地点是否已持有工坊。
    #[must_use]
    pub fn has_one_at(&self, location: EntityId) -> bool {
        self.workshops
            .values()
            .any(|workshop| workshop.location == location)
    }

    /// 最大的工坊，并列时取较小标识符，使答案唯一。
    #[must_use]
    pub fn largest(&self) -> Option<Workshop> {
        self.workshops
            .values()
            .max_by_key(|workshop| (workshop.scale, std::cmp::Reverse(workshop.workshop_id)))
            .copied()
    }

    /// 仍可成长的最小工坊，并列时取较小标识符。
    ///
    /// 扩建取*最小*而非最大者：一个世界若有一座制造工场和
    /// 一台工作台，应当先让工作台成长，否则第一座工坊就触到上限，
    /// 其余再不动弹。
    #[must_use]
    pub fn smallest_growable(&self) -> Option<Workshop> {
        self.workshops
            .values()
            .filter(|workshop| workshop.scale.next().is_some())
            .min_by_key(|workshop| (workshop.scale, workshop.workshop_id))
            .copied()
    }

    /// 在用专精，按升序排列。
    #[must_use]
    pub fn specialities(&self) -> Vec<Specialty> {
        let mut seen: Vec<Specialty> = self
            .workshops
            .values()
            .map(|workshop| workshop.specialty)
            .collect();
        seen.sort_unstable();
        seen.dedup();
        seen
    }
}

/// 某地点是否有余量支撑一座工坊。
///
/// 两种读法都来自状态而非某个存储：该地点须至少持有
/// [`crate::industry::MIN_FOOD_FOR_WORKSHOP`] 克粮食，且那里必须有足够的人
/// 来支撑它。旧引擎两者都没有检查。
#[must_use]
pub fn has_materials(state: &WorldState, location: EntityId) -> bool {
    let Some(entry) = state.physical.locations.get(&location) else {
        return false;
    };
    if entry.food_stock.get() < crate::industry::MIN_FOOD_FOR_WORKSHOP {
        return false;
    }
    crate::society::population_at(state, location) >= crate::industry::MIN_BEINGS_FOR_WORKSHOP
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

use crate::industry::{word_at, word4_at};

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, Grams, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn location(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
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
            EventActor::System(SystemId::new(37)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn workshop(day: u32, at: EntityId) -> Workshop {
        Workshop {
            workshop_id: crate::industry::workshop_id(day, at),
            location: at,
            founder: being(1),
            scale: WorkshopScale::Bench,
            specialty: Specialty::SteamPower,
            day,
        }
    }

    #[test]
    fn scales_and_specialities_round_trip_and_refuse_the_outside() {
        for scale in WorkshopScale::ALL {
            assert_eq!(WorkshopScale::from_code(scale.code()), Some(scale));
            assert!(!scale.as_str().is_empty());
        }
        assert_eq!(WorkshopScale::from_code(0), None);
        assert_eq!(WorkshopScale::from_code(6), None);
        for specialty in Specialty::ALL {
            assert_eq!(Specialty::from_code(specialty.code()), Some(specialty));
            assert!(!specialty.as_str().is_empty());
        }
        assert_eq!(Specialty::from_code(5), None);
        // 每次掷骰都落在封闭集合内，且五种皆可到达。
        let mut seen = std::collections::BTreeSet::new();
        for roll in 0..25 {
            seen.insert(Specialty::for_roll(roll));
        }
        assert_eq!(seen.len(), Specialty::ALL.len());
    }

    #[test]
    fn a_bigger_workshop_holds_more_people_and_stops_growing() {
        let mut previous = 0;
        for scale in WorkshopScale::ALL {
            assert!(scale.workforce() > previous);
            previous = scale.workforce();
        }
        assert_eq!(WorkshopScale::LOWEST.next(), Some(WorkshopScale::Shed));
        assert_eq!(WorkshopScale::HIGHEST.next(), None);
    }

    #[test]
    fn a_founding_round_trips_and_refuses_a_wrong_shape() {
        let built = workshop(40, location(3));
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                built.to_payload()
            )),
            Some(built)
        );
        // 另一种类型不是该事实。
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_EXPANDED,
                1,
                built.location,
                built.to_payload()
            )),
            None
        );
        let mut short = built.to_payload();
        short.pop();
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                short
            )),
            None
        );
        let mut bad_scale = built.to_payload();
        bad_scale[40] = 9;
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                bad_scale
            )),
            None
        );
        // 创建者不是 being 时被拒绝：只有 being 才能建造。
        let mut bad_founder = built.to_payload();
        bad_founder[24..40].copy_from_slice(&location(9).raw().to_le_bytes());
        assert_eq!(
            Workshop::from_event(&envelope(
                EVENT_KIND_WORKSHOP_FOUNDED,
                1,
                built.location,
                bad_founder
            )),
            None
        );
    }

    #[test]
    fn an_expansion_round_trips() {
        let expansion = Expansion {
            workshop_id: crate::industry::workshop_id(40, location(3)),
            location: location(3),
            scale: WorkshopScale::Works,
            day: 400,
        };
        assert_eq!(
            Expansion::from_event(&envelope(
                EVENT_KIND_WORKSHOP_EXPANDED,
                1,
                location(3),
                expansion.to_payload()
            )),
            Some(expansion)
        );
        let mut short = expansion.to_payload();
        short.pop();
        assert_eq!(
            Expansion::from_event(&envelope(
                EVENT_KIND_WORKSHOP_EXPANDED,
                1,
                location(3),
                short
            )),
            None
        );
    }

    #[test]
    fn the_ledger_grows_only_upward_and_only_for_known_workshops() {
        let mut ledger = WorkshopLedger::default();
        let built = workshop(40, location(3));
        assert!(ledger.found(built));
        assert_eq!(ledger.count(), 1);
        assert!(ledger.has_one_at(location(3)));
        assert!(!ledger.has_one_at(location(4)));

        // 扩建指名未知工坊时被拒绝，而非凭空编造。
        assert!(!ledger.expand(Expansion {
            workshop_id: 999,
            location: location(3),
            scale: WorkshopScale::Shed,
            day: 41,
        }));
        // 上升生效；同等或更小的规模不生效。
        assert!(ledger.expand(Expansion {
            workshop_id: built.workshop_id,
            location: location(3),
            scale: WorkshopScale::Shed,
            day: 41,
        }));
        assert!(!ledger.expand(Expansion {
            workshop_id: built.workshop_id,
            location: location(3),
            scale: WorkshopScale::Shed,
            day: 42,
        }));
        assert_eq!(
            ledger.workshop(built.workshop_id).map(|entry| entry.scale),
            Some(WorkshopScale::Shed)
        );
    }

    #[test]
    fn expansion_picks_the_smallest_growable_not_the_biggest() {
        let mut ledger = WorkshopLedger::default();
        let small = workshop(40, location(1));
        let big = Workshop {
            workshop_id: crate::industry::workshop_id(41, location(2)),
            location: location(2),
            founder: being(1),
            scale: WorkshopScale::Manufactory,
            specialty: Specialty::Gearcraft,
            day: 41,
        };
        assert!(ledger.found(small));
        assert!(ledger.found(big));
        assert_eq!(
            ledger.largest().map(|entry| entry.scale),
            Some(WorkshopScale::Manufactory)
        );
        assert_eq!(
            ledger.smallest_growable().map(|entry| entry.workshop_id),
            Some(small.workshop_id)
        );
        assert_eq!(ledger.specialities().len(), 2);
    }

    #[test]
    fn a_location_without_surplus_gets_no_workshop() {
        use crate::state::{Being, Location, Physical, Region, WorldState};
        use world_domain::BasisPoints;

        let mut state = WorldState::default();
        let region = EntityId::from_parts(EntityKind::Region, 1).expect("region");
        let at = location(1);
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "r".to_string(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [(
                at,
                Location {
                    id: at,
                    region,
                    name: "l".to_string(),
                    food_stock: Grams::new(crate::industry::MIN_FOOD_FOR_WORKSHOP - 1),
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
            cities: std::collections::BTreeMap::new(),
        };
        for counter in 1..=crate::industry::MIN_BEINGS_FOR_WORKSHOP as u128 {
            let id = being(counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("b{counter}"),
                    location: at,
                    hunger: BasisPoints::new(1_000),
                    energy: BasisPoints::new(9_000),
                    alive: true,
                },
            );
        }
        // 人够多，粮食太少。
        assert!(!has_materials(&state, at));
        // 填满粮库，同一个地方就合格了。
        if let Some(entry) = state.physical.locations.get_mut(&at) {
            entry.food_stock = Grams::new(crate::industry::MIN_FOOD_FOR_WORKSHOP);
        }
        assert!(has_materials(&state, at));
        // 清空小镇，单有粮食还不够。
        for counter in 1..=crate::industry::MIN_BEINGS_FOR_WORKSHOP as u128 {
            if let Some(entry) = state.society.beings.get_mut(&being(counter)) {
                entry.alive = false;
            }
        }
        assert!(!has_materials(&state, at));
    }
}
