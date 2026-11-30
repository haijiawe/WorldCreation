//! 发明：一个工坊产出了什么，以及它本该带来多少帮助（CAP-046）。
//!
//! 旧引擎保存 `steamInventions: SteamInvention[]`，元素为
//! `{ id, name, type, inventorBeingId, powerReq 1..5, efficiency 20..100, year }`，每年掷
//! 8% 概率归档一条，并把 `inventions.length` 当作一次动力升级的代价。其中三个
//! 字段不再按原样保留：
//!
//! * **`name` 被丢弃。** 它由 `INVENTION_NAME_PARTS_A` × `_B` 生成（中文前缀
//!   and suffixes). Naming belongs to the content pack and the narrative bypass (D-NARR-1);
//!   一个自行发明方案的 fold 层会把无版本文本写进事件日志。
//! * **`type` 是闭集**（[`InventionType`]）而不是裸字符串，这样解码器可以
//!   拒绝它不认识的值。
//! * **`efficiency 20..100` 变成基点**（`0..=10_000`），因为本内核里其他每个比例
//!   都以基点计，第二个尺度迟早会与它混淆。
//!
//! # 一项发明做什么，不做什么
//!
//! 它**不**改变生产。旧的 `efficiency` 数字只是装饰——没有任何消费者
//! 读过它——在这里假装并非如此，就意味着每条发明都要重写配方表。
//! 它作为事实保留下来，好让投影能绘制它，而它*确实*改变的一件事
//! 是下一级动力的代价（[`crate::industry::inventions_required_for`]）。
//!
//! 旧记录的 `power_req` 保留为 [`Invention::level`]：世界必须处于
//! 该等级，该项发明才可能存在。这是关于当时世界能力的事实，
//! 不是第二道门，因为等级已经门控了产出它的那次掷骰。

use world_domain::{EntityId, EntityKind, EventEnvelope};

use crate::industry::power::PowerLevel;
use crate::industry::{half_at, word_at, word4_at};

/// “一项发明被归档”的事实种类。
pub const EVENT_KIND_INVENTION: &str = "industry.invention";

/// 一项发明的 payload 长度：id(8) + inventor(16) + kind(1) + level(1) + efficiency_bp(2)
/// + day(4) = 32 字节。
pub const INVENTION_LEN: usize = 8 + 16 + 1 + 1 + 2 + 4;

/// 一项发明可携带的最少效率基点数。
///
/// 旧引擎的下限是 `100` 中的 `20`，即 2,000 基点。低于它的值
/// 会描述一项让事情变糟的发明，而这不是掷骰产出的东西。
pub const MIN_EFFICIENCY_BP: i32 = 2_000;

/// 一项发明可携带的最多效率基点数：旧的上限 `100`。
pub const MAX_EFFICIENCY_BP: i32 = 10_000;

/// 一项发明的事实种类，已解析。
///
/// # Errors
///
/// 当种类字符串不是有效值的时候返回 [`world_domain::DomainError`]。
/// [`world_domain::KindId`].
pub fn invented_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_INVENTION)
}

/// 一项发明是什么——旧的 `INVENTION_TYPES`，已封闭。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum InventionType {
    /// 一种动力来源。
    PowerDevice = 0,
    /// 一种工艺工具。
    CraftTooling = 1,
    /// 一种把力从一处传到另一处的方法。
    Transmission = 2,
    /// 一种测量方法。
    Instrument = 3,
    /// 一种会建造的机器。
    EngineeringMachine = 4,
}

impl InventionType {
    /// 每种类型，按线格式码序。
    pub const ALL: [Self; 5] = [
        Self::PowerDevice,
        Self::CraftTooling,
        Self::Transmission,
        Self::Instrument,
        Self::EngineeringMachine,
    ];

    /// 线格式码。永不重分配已有的数字。
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::PowerDevice => 0,
            Self::CraftTooling => 1,
            Self::Transmission => 2,
            Self::Instrument => 3,
            Self::EngineeringMachine => 4,
        }
    }

    /// [`Self::code`] 的逆。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::PowerDevice),
            1 => Some(Self::CraftTooling),
            2 => Some(Self::Transmission),
            3 => Some(Self::Instrument),
            4 => Some(Self::EngineeringMachine),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PowerDevice => "power_device",
            Self::CraftTooling => "craft_tooling",
            Self::Transmission => "transmission",
            Self::Instrument => "instrument",
            Self::EngineeringMachine => "engineering_machine",
        }
    }

    /// 从有界掷骰中选择一种类型，所以选择是掷骰的纯函数。
    #[must_use]
    pub const fn for_roll(roll: u32) -> Self {
        match roll % 5 {
            0 => Self::PowerDevice,
            1 => Self::CraftTooling,
            2 => Self::Transmission,
            3 => Self::Instrument,
            _ => Self::EngineeringMachine,
        }
    }
}

/// 某个 being 在某天归档的一项发明，附带当时世界的动力等级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Invention {
    /// 稳定标识符，[`crate::industry::invention_id`]`(day, inventor)`。
    pub invention_id: u64,
    /// 归档它的那个 being。
    pub inventor: EntityId,
    /// 它是什么。
    pub kind: InventionType,
    /// 它要成为可能，世界必须处于的动力等级。
    pub level: PowerLevel,
    /// 它本该带来多少帮助，以旧 `efficiency` 的基点计。
    pub efficiency_bp: i32,
    /// 它被归档的本世界日。
    pub day: u32,
}

impl Invention {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(INVENTION_LEN);
        payload.extend_from_slice(&self.invention_id.to_le_bytes());
        payload.extend_from_slice(&self.inventor.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.push(self.level.code());
        // 基点是 `i32`，但接受范围是 `0..=10_000`，所以两个字节就能承载它。
        let efficiency = u16::try_from(self.efficiency_bp).unwrap_or(0);
        payload.extend_from_slice(&efficiency.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条发明事实，种类、长度或某个值不对时返回 `None`。
    ///
    /// 效率范围在*写入*时强制执行：超出
    /// [`MIN_EFFICIENCY_BP`]`..=`[`MAX_EFFICIENCY_BP`] 的记录被拒绝而不是钳制，因为
    /// 会钳制的解码器会掩盖损坏的日志。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_INVENTION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != INVENTION_LEN {
            return None;
        }
        let inventor = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if inventor.kind() != EntityKind::Being {
            return None;
        }
        let efficiency_bp = i32::from(u16::from_le_bytes(half_at(payload, 26)?));
        if !(MIN_EFFICIENCY_BP..=MAX_EFFICIENCY_BP).contains(&efficiency_bp) {
            return None;
        }
        Some(Self {
            invention_id: u64::from_le_bytes(word_at(payload, 0)?),
            inventor,
            kind: InventionType::from_code(*payload.get(24)?)?,
            level: PowerLevel::from_code(*payload.get(25)?)?,
            efficiency_bp,
            day: u32::from_le_bytes(word4_at(payload, 28)?),
        })
    }

    /// 效率是否在本层写入的范围之内。
    #[must_use]
    pub const fn efficiency_is_in_range(&self) -> bool {
        self.efficiency_bp >= MIN_EFFICIENCY_BP && self.efficiency_bp <= MAX_EFFICIENCY_BP
    }
}

/// 一个世界已归档的每一件发明。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InventionLedger {
    inventions: Vec<Invention>,
}

impl InventionLedger {
    /// 从已提交日志 fold 出账本。
    #[must_use]
    pub fn fold(state: &crate::state::WorldState) -> Self {
        Self::from_events(state.narrative.folded_events())
    }

    /// 从显式事件切片 fold 出账本。
    #[must_use]
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(invention) = Invention::from_event(event) {
                ledger.file(invention);
            }
        }
        ledger
    }

    /// 记录一项发明。当世界达到
    /// [`crate::industry::MAX_INVENTIONS`] 时被拒绝，除非标识符已然已知。
    pub fn file(&mut self, invention: Invention) -> bool {
        if self.inventions.len() >= crate::industry::MAX_INVENTIONS
            && !self
                .inventions
                .iter()
                .any(|entry| entry.invention_id == invention.invention_id)
        {
            return false;
        }
        if !invention.efficiency_is_in_range() {
            return false;
        }
        self.inventions.push(invention);
        true
    }

    /// 这些发明，按归档顺序。
    #[must_use]
    pub fn inventions(&self) -> &[Invention] {
        &self.inventions
    }

    /// 存在多少项发明。这就是动力门所读取的数字。
    #[must_use]
    pub fn count(&self) -> usize {
        self.inventions.len()
    }

    /// 世界是否已到其发明上限。
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.inventions.len() >= crate::industry::MAX_INVENTIONS
    }

    /// 某一类型的发明，按归档顺序。
    #[must_use]
    pub fn by_kind(&self, kind: InventionType) -> Vec<Invention> {
        self.inventions
            .iter()
            .filter(|invention| invention.kind == kind)
            .copied()
            .collect()
    }

    /// 某个 being 归档的发明，按归档顺序。
    #[must_use]
    pub fn of_inventor(&self, inventor: EntityId) -> Vec<Invention> {
        self.inventions
            .iter()
            .filter(|invention| invention.inventor == inventor)
            .copied()
            .collect()
    }

    /// 某个 being 是否已经发明过什么。年度掷骰会在前一个人
    /// 归档后另选一个人，所以一个人不会握有全部专利。
    #[must_use]
    pub fn has_invented(&self, inventor: EntityId) -> bool {
        self.inventions
            .iter()
            .any(|invention| invention.inventor == inventor)
    }

    /// 平均效率，以基点计；在没有任何发明的世界里为 `None`。
    #[must_use]
    pub fn mean_efficiency_bp(&self) -> Option<i32> {
        if self.inventions.is_empty() {
            return None;
        }
        let total: i64 = self
            .inventions
            .iter()
            .map(|invention| i64::from(invention.efficiency_bp))
            .sum();
        let count = i64::try_from(self.inventions.len()).unwrap_or(1).max(1);
        i32::try_from(total / count).ok()
    }
}

fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
    }

    fn envelope(sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(EVENT_KIND_INVENTION).expect("valid kind"),
            EventActor::System(SystemId::new(37)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn invention(day: u32, who: EntityId) -> Invention {
        Invention {
            invention_id: crate::industry::invention_id(day, who),
            inventor: who,
            kind: InventionType::PowerDevice,
            level: PowerLevel::HighPressure,
            efficiency_bp: 6_000,
            day,
        }
    }

    #[test]
    fn types_round_trip_and_refuse_the_outside() {
        for kind in InventionType::ALL {
            assert_eq!(InventionType::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        assert_eq!(InventionType::from_code(5), None);
        let mut seen = std::collections::BTreeSet::new();
        for roll in 0..25 {
            seen.insert(InventionType::for_roll(roll));
        }
        assert_eq!(seen.len(), InventionType::ALL.len());
    }

    #[test]
    fn an_invention_round_trips_and_refuses_a_wrong_shape() {
        let filed = invention(40, being(1));
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), filed.to_payload())),
            Some(filed)
        );
        let mut short = filed.to_payload();
        short.pop();
        assert_eq!(Invention::from_event(&envelope(1, being(1), short)), None);
        let mut bad_kind = filed.to_payload();
        bad_kind[24] = 9;
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), bad_kind)),
            None
        );
        let mut bad_level = filed.to_payload();
        bad_level[25] = 0;
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), bad_level)),
            None
        );
        // 不是 being 的发明人被拒绝：只有人才会发明。
        let mut bad_inventor = filed.to_payload();
        bad_inventor[8..24].copy_from_slice(
            &EntityId::from_parts(EntityKind::Location, 1)
                .expect("location")
                .raw()
                .to_le_bytes(),
        );
        assert_eq!(
            Invention::from_event(&envelope(1, being(1), bad_inventor)),
            None
        );
    }

    #[test]
    fn an_efficiency_outside_the_range_is_refused_rather_than_clamped() {
        let filed = invention(40, being(1));
        // 低于旧的 20/100 下限：解码时被拒绝。
        let mut too_low = filed.to_payload();
        too_low[26..28].copy_from_slice(&(MIN_EFFICIENCY_BP as u16 - 1).to_le_bytes());
        assert_eq!(Invention::from_event(&envelope(1, being(1), too_low)), None);
        // 在下限与上限处：被接受。
        let mut at_floor = filed.to_payload();
        at_floor[26..28].copy_from_slice(&(MIN_EFFICIENCY_BP as u16).to_le_bytes());
        assert!(Invention::from_event(&envelope(1, being(1), at_floor)).is_some());
        let mut at_ceiling = filed.to_payload();
        at_ceiling[26..28].copy_from_slice(&(MAX_EFFICIENCY_BP as u16).to_le_bytes());
        assert!(Invention::from_event(&envelope(1, being(1), at_ceiling)).is_some());
    }

    #[test]
    fn the_ledger_counts_files_and_refuses_out_of_range_records() {
        let mut ledger = InventionLedger::default();
        assert_eq!(ledger.count(), 0);
        assert_eq!(ledger.mean_efficiency_bp(), None);
        let first = invention(40, being(1));
        assert!(ledger.file(first));
        assert!(ledger.has_invented(being(1)));
        assert!(!ledger.has_invented(being(2)));
        assert_eq!(ledger.by_kind(InventionType::PowerDevice).len(), 1);
        assert_eq!(ledger.by_kind(InventionType::Transmission).len(), 0);
        assert_eq!(ledger.of_inventor(being(1)).len(), 1);

        // 范围外的记录即使直接递交也无法被归档。
        let mut broken = invention(41, being(2));
        broken.efficiency_bp = 1;
        assert!(!ledger.file(broken));
        assert_eq!(ledger.count(), 1);

        let second = Invention {
            invention_id: crate::industry::invention_id(42, being(2)),
            efficiency_bp: 8_000,
            ..invention(42, being(2))
        };
        assert!(ledger.file(second));
        assert_eq!(ledger.mean_efficiency_bp(), Some(7_000));
    }

    #[test]
    fn the_ceiling_is_enforced_at_the_file() {
        let mut ledger = InventionLedger::default();
        for day in 0..crate::industry::MAX_INVENTIONS as u32 {
            assert!(ledger.file(invention(day, being(u128::from(day) + 1))));
        }
        assert!(ledger.is_full());
        // 新发明被拒绝……
        assert!(!ledger.file(invention(500, being(9_999))));
        assert_eq!(ledger.count(), crate::industry::MAX_INVENTIONS);
    }
}
