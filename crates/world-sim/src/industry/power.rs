//! power 阶梯：一个世界把引擎推进了多远，以及继续推进需要付出什么。
//! (CAP-046).
//!
//! 旧引擎把 `steamPowerLevel` 存为存储里的裸 `number`，并按 4% 概率
//! 掷骰提升，当 `inventions.length < powerLevel * 3` 时拒绝提升。这里的阶梯是一条
//! 一条**事实** —— `industry.power_upgrade` —— 当前阶梯就是最后登记的那条，因此回放
//! 能得到同样的答案，读者也能为每一级标注日期。
//!
//! 五个标签就是旧的 `POWER_LEVEL_LABELS`，作为稳定文本保留在类型上，而不是
//! 以中文散文写进日志：标签是*某一阶梯的名称*，而面向显示的名称属于
//! 叙事旁路（D-NARR-1）。落进事件日志的是整数代码。

use world_domain::{EntityId, EventEnvelope};

use crate::industry::{half_at, word4_at};

/// 「该世界向上提升了一级 power 阶梯」的事实 kind。
pub const EVENT_KIND_POWER_UPGRADE: &str = "industry.power_upgrade";

/// 一级 power 阶梯的 payload 长度：level(1) + day(4) = 5 字节。
pub const POWER_LEN: usize = 1 + 4;

/// 最低的一级：手工工具与烧水。
pub const MIN_POWER_LEVEL: u8 = 1;

/// 旧引擎所知的最高一级：电气时代。
pub const MAX_POWER_LEVEL: u8 = 5;

/// 回落好的 power 阶梯事实 kind。
///
/// # Errors
///
/// 当 kind 字符串不合法时返回 [`world_domain::DomainError`]。
/// [`world_domain::KindId`].
pub fn upgraded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_POWER_UPGRADE)
}

/// 一个世界把引擎推进了多远。
///
/// 旧的 `POWER_LEVEL_LABELS` 即 `as_str`：一级是某一工程阶段的*名称*，而不是
/// 自由格式的数字，因此解码器拒绝 `1..=5` 之外的代码，而不是截断它。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PowerLevel {
    /// Rung 1 — early steam (the old "初级蒸汽").
    EarlySteam = 1,
    /// Rung 2 — high-pressure steam (the old "高压蒸汽").
    HighPressure = 2,
    /// Rung 3 — the compound engine (the old "复合蒸汽机").
    Compound = 3,
    /// Rung 4 — electro-steam (the old "电磁蒸汽混合").
    ElectroSteam = 4,
    /// Rung 5 — the electric age (the old "电力时代").
    ElectricAge = 5,
}

impl PowerLevel {
    /// 最低的一级。
    pub const FIRST: Self = Self::EarlySteam;

    /// 最高的一级。
    pub const LAST: Self = Self::ElectricAge;

    /// 所有阶梯，最低的在最前。
    pub const ALL: [Self; 5] = [
        Self::EarlySteam,
        Self::HighPressure,
        Self::Compound,
        Self::ElectroSteam,
        Self::ElectricAge,
    ];

    /// 线上代码，`1..=5`。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码线上代码，`1..=5` 之外为 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::EarlySteam),
            2 => Some(Self::HighPressure),
            3 => Some(Self::Compound),
            4 => Some(Self::ElectroSteam),
            5 => Some(Self::ElectricAge),
            _ => None,
        }
    }

    /// 投影与测试中使用的稳定英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EarlySteam => "early_steam",
            Self::HighPressure => "high_pressure_steam",
            Self::Compound => "compound_engine",
            Self::ElectroSteam => "electro_steam",
            Self::ElectricAge => "electric_age",
        }
    }

    /// 比本级更高的一级，在 [`Self::LAST`] 处为 `None`。
    #[must_use]
    pub const fn next(self) -> Option<Self> {
        if self.code() >= MAX_POWER_LEVEL {
            return None;
        }
        Self::from_code(self.code() + 1)
    }

    /// 直到并包含本级在内的所有阶梯。这个前缀只在一处定义，即 [`Self::ALL`]。
    #[must_use]
    pub fn reached(self) -> &'static [Self] {
        let end = self.code() as usize;
        &Self::ALL[..end]
    }
}

/// 把任意评级夹到 `1..=`[`MAX_POWER_LEVEL`]，显式拒绝零。
///
/// 旧引擎声明 `powerLevel: 1 | 2 | 3 | 4 | 5`，却从类型为
/// `any` 的存储给它赋值；零会让 `powerLevel * 3` 变成零，从而放行第一次升级
/// unconditionally.
///
/// 这里刻意**没有**单独的 `if rating == 0` 分支：`0` 会落到
/// 通配分支，最终仍落在 [`PowerLevel::FIRST`]，因此为它加守卫会多出一个
/// 任何断言都无法区分其存在与否的分支 —— 对它的变异能通过所有测试，
/// 本问题正是这样发现的。规则只存在一处，即通配分支，而测试钉住该规则。
#[must_use]
pub const fn level_of(rating: u8) -> PowerLevel {
    if rating >= MAX_POWER_LEVEL {
        return PowerLevel::LAST;
    }
    match PowerLevel::from_code(rating) {
        Some(level) => level,
        None => PowerLevel::FIRST,
    }
}

/// 一个在 `day` 提升到 `level` 的世界。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PowerRung {
    /// 所达到的阶梯。
    pub level: PowerLevel,
    /// 达到它的本地日。
    pub day: u32,
}

impl PowerRung {
    /// 把本事实编码为 payload 字节：level(1) + day(4)。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(POWER_LEN);
        payload.push(self.level.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一级 power 阶梯，当 kind、长度或某值不对时为 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_POWER_UPGRADE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != POWER_LEN {
            return None;
        }
        Some(Self {
            level: PowerLevel::from_code(payload[0])?,
            day: u32::from_le_bytes(word4_at(payload, 1)?),
        })
    }
}

/// 一个世界攀爬过的每一级 power 阶梯，按攀爬顺序排列。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PowerLedger {
    rungs: Vec<PowerRung>,
}

impl PowerLedger {
    /// 从已提交的日志折出本账。
    #[must_use]
    pub fn fold(state: &crate::state::WorldState) -> Self {
        Self::from_events(state.narrative.folded_events())
    }

    /// 从显式事件切片折出本账。
    #[must_use]
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(rung) = PowerRung::from_event(event) {
                ledger.climb(rung);
            }
        }
        ledger
    }

    /// 记录一级。只有*高于*当前级时才被接受：旧引擎
    /// 只提升等级，若日志降低等级，那它并非来自本 crate。
    pub fn climb(&mut self, rung: PowerRung) -> bool {
        if rung.level <= self.current() {
            return false;
        }
        self.rungs.push(rung);
        true
    }

    /// 当前阶梯：最后登记的那一级；从未攀爬过的世界则为 [`PowerLevel::FIRST`]。
    /// 世界从第一级而非空无开始，因为旧引擎的
    /// `powerLevel` 初始化为 1，且所有消费者都将其读作「至少一级」。
    #[must_use]
    pub fn current(&self) -> PowerLevel {
        self.rungs
            .last()
            .map_or(PowerLevel::FIRST, |rung| rung.level)
    }

    /// 已攀爬的阶梯，最低的在最前。
    #[must_use]
    pub fn rungs(&self) -> &[PowerRung] {
        &self.rungs
    }

    /// 该世界是否处在最高一级。
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.current() >= PowerLevel::LAST
    }

    /// 该世界达到 `level` 的那一天（如果达到过）。
    #[must_use]
    pub fn reached_on(&self, level: PowerLevel) -> Option<u32> {
        self.rungs
            .iter()
            .find(|rung| rung.level == level)
            .map(|rung| rung.day)
    }

    /// 该世界接下来会攀爬的阶梯，不计攀爬的代价。
    #[must_use]
    pub fn next(&self) -> Option<PowerLevel> {
        self.current().next()
    }
}

/// 从没有信封的 payload 中读取一级，供持有原始字节的调用方使用。
#[must_use]
pub fn rung_from_bytes(payload: &[u8]) -> Option<PowerRung> {
    if payload.len() != POWER_LEN {
        return None;
    }
    let _ = half_at(payload, 0);
    Some(PowerRung {
        level: PowerLevel::from_code(payload[0])?,
        day: u32::from_le_bytes(word4_at(payload, 1)?),
    })
}

/// 世界级 power 阶梯登记时所用的主体。
///
/// 阶梯关乎整个世界，而事件主体必须指向一个存在的实体，因此由
/// 最低的区域承载它 —— 与宗教、信息和政治层使用的是同一个锚点。
#[must_use]
pub fn world_subject(state: &crate::state::WorldState) -> Option<EntityId> {
    crate::politics::world_subject(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EventActor, EventId, EventSequence, KindId, Payload, SystemId, Tick, WorldId,
    };

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(world_domain::EntityKind::Region, counter).expect("valid identifier")
    }

    fn envelope(sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(EVENT_KIND_POWER_UPGRADE).expect("valid kind"),
            EventActor::System(SystemId::new(37)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn rungs_round_trip_and_refuse_the_outside() {
        for level in PowerLevel::ALL {
            assert_eq!(PowerLevel::from_code(level.code()), Some(level));
            assert!(!level.as_str().is_empty());
            assert_eq!(level.reached().last(), Some(&level));
        }
        assert_eq!(PowerLevel::from_code(0), None);
        assert_eq!(PowerLevel::from_code(6), None);
        assert_eq!(PowerLevel::FIRST.next(), Some(PowerLevel::HighPressure));
        assert_eq!(PowerLevel::LAST.next(), None);
    }

    #[test]
    fn a_zero_rating_is_the_first_rung_not_an_unpriced_upgrade() {
        // 旧引擎的 `powerLevel * 3` 门禁把零读作「免费」；夹取堵住了这条路。
        assert_eq!(level_of(0), PowerLevel::FIRST);
        assert_eq!(level_of(3), PowerLevel::Compound);
        assert_eq!(level_of(200), PowerLevel::LAST);
    }

    #[test]
    fn a_rung_round_trips_and_refuses_a_wrong_shape() {
        let rung = PowerRung {
            level: PowerLevel::Compound,
            day: 400,
        };
        assert_eq!(
            PowerRung::from_event(&envelope(1, region(1), rung.to_payload())),
            Some(rung)
        );
        let mut short = rung.to_payload();
        short.pop();
        assert_eq!(PowerRung::from_event(&envelope(1, region(1), short)), None);
        let mut bad = rung.to_payload();
        bad[0] = 9;
        assert_eq!(PowerRung::from_event(&envelope(1, region(1), bad)), None);
        assert_eq!(rung_from_bytes(&rung.to_payload()), Some(rung));
        assert_eq!(rung_from_bytes(&[]), None);
    }

    #[test]
    fn the_ledger_only_ever_climbs() {
        let mut ledger = PowerLedger::default();
        assert_eq!(ledger.current(), PowerLevel::FIRST);
        assert!(ledger.climb(PowerRung {
            level: PowerLevel::HighPressure,
            day: 400
        }));
        assert!(ledger.climb(PowerRung {
            level: PowerLevel::Compound,
            day: 800
        }));
        // 更低或相等的阶梯一律拒绝。
        assert!(!ledger.climb(PowerRung {
            level: PowerLevel::Compound,
            day: 900
        }));
        assert!(!ledger.climb(PowerRung {
            level: PowerLevel::EarlySteam,
            day: 900
        }));
        assert_eq!(ledger.current(), PowerLevel::Compound);
        assert_eq!(ledger.reached_on(PowerLevel::Compound), Some(800));
        assert_eq!(ledger.reached_on(PowerLevel::ElectroSteam), None);
        assert_eq!(ledger.next(), Some(PowerLevel::ElectroSteam));
        assert!(!ledger.is_complete());
    }

    #[test]
    fn the_top_rung_has_nowhere_to_go() {
        let mut ledger = PowerLedger::default();
        for (offset, level) in PowerLevel::ALL.into_iter().skip(1).enumerate() {
            assert!(ledger.climb(PowerRung {
                level,
                day: 400 * (offset as u32 + 1)
            }));
        }
        assert!(ledger.is_complete());
        assert_eq!(ledger.next(), None);
    }
}
