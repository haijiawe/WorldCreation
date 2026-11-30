//! 宗教事实：教派、皈依、冲突、神化与法纪纪元（CAP-061）。
//!
//! # 本模块是什么，不是什么
//!
//! [`crate::systems::religion_system`] 背后的事实层。教派、皈依、教派之间的冲突、
//! 神化的先祖以及法纪纪元的一轮，全都是*叙事日志里的记录*，而不是
//! [`crate::state::WorldState`] 的字段，所以世界 schema 仍停在
//! 版本 5，每一份快照布局都没有被动过。
//!
//! 本移植取代旧项目的 `apps/desktop/.../culture/ReligionEngine.ts`。它的数据
//! 模型里，每个教派有一个可变的 `influence` 计数器，外加一个每年定时清空的
//! `conflictEmittedRegions` 集合。这两者在这里都不能作为状态字段，所以都改为**派生**：
//! 某个教派在任意一天的影响力，是其创立记录与此后提交的皈依的纯函数；
//! 而「这场冲突今年是否已被叙述过？」则通过扫描日志来回答，
//! 而不是靠记住一个标志位。
//!
//! # 两条验收标准，以及它们在哪里被强制
//!
//! CAP-061 以「教派冲突不重复」和「信仰状态可追溯」为验收标准。
//!
//! * **冲突不重复。** [`Conflict`] 按规范顺序（`a < b`）存放其教派对，
//!   解码器会拒绝不满足该顺序的记录，所以同一对教派不可能以两种顺序
//!   同时存在于日志中。[`ReligionLedger::conflicted`] 回答这一对是否
//!   在某个本地年份已被叙述过，系统在每次写入前都会先问它。因此去重
//!   在重启、回放以及已向前滚动的账本窗口之后依然有效——
//!   不像旧引擎那份只活在内存里的教派级 `Set`。
//! * **信仰状态可追溯。** [`ReligionLedger::belief_in`] 返回某一天某个区域内
//!   每个教派的影响力，[`ReligionLedger::influence_at`] 则返回全世界范围的影响力。
//!   两者都是对已提交事实的折叠：复核者只要重读日志就能得到同一个数字，
//!   无需信任本 crate。
//!
//! # 确定性
//!
//! 不用时钟、不用浮点、不用 [`std::collections::HashMap`]。区域、教派与亡者按
//! [`std::collections::BTreeMap`] / 标识符升序顺序遍历，每个概率都是整数基点，
//! 衰减曲线是一张每千分整数表，而不是 `pow`。

use std::collections::BTreeMap;

use world_domain::{EntityId, Tick};

use crate::state::WorldState;

/// 教派创立的事实类型。
///
/// # 错误
///
/// 当类型字符串不是合法的 [`world_domain::KindId`] 时，返回
/// [`world_domain::DomainError`]。
pub fn sect_founded_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_SECT_FOUNDED)
}

/// 皈依的事实类型。
///
/// # 错误
///
/// 见 [`sect_founded_kind`]。
pub fn conversion_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CONVERSION)
}

/// 冲突的事实类型。
///
/// # 错误
///
/// 见 [`sect_founded_kind`]。
pub fn conflict_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CONFLICT)
}

/// 神化的事实类型。
///
/// # 错误
///
/// 见 [`sect_founded_kind`]。
pub fn deity_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_DEITY_ASCENDED)
}

/// 法纪纪元轮转的事实类型。
///
/// # 错误
///
/// 见 [`sect_founded_kind`]。
pub fn dharma_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_DHARMA)
}

/// 事实类型：一个教派被创立。
pub const EVENT_KIND_SECT_FOUNDED: &str = "religion.sect_founded";
/// 事实类型：一个教派在一个区域内扩大了影响力。
pub const EVENT_KIND_CONVERSION: &str = "religion.conversion";
/// 事实类型：两个教派在一个区域内发生冲突。
pub const EVENT_KIND_CONFLICT: &str = "religion.conflict";
/// 事实类型：一个存在被神化。
pub const EVENT_KIND_DEITY_ASCENDED: &str = "religion.deity_ascended";
/// 事实类型：法纪纪元发生轮转。
pub const EVENT_KIND_DHARMA: &str = "religion.dharma";

/// 账本回溯的时间跨度，单位为本地年。
///
/// 一种信仰的寿命长过文化模块所用的十二年窗口：一代人之前创立的教派
/// 仍是人们所归属的那个教派；丢掉它的创立记录，其派生影响力就会
/// 跳变。
pub const LEDGER_WINDOW_YEARS: u64 = 48;

/// 一个世界同时最多能容纳多少个教派（旧引擎的 `MAX_SECTS`）。
pub const MAX_SECTS: usize = 12;
/// 一个世界同时最多能容纳多少个被神化的存在。
pub const MAX_DEITIES: usize = 16;
/// 一个教派能承载的最高影响力。
pub const MAX_INFLUENCE: u8 = 100;
/// 一个教派要成为冲突一方所必需的影响力（旧 `CONFLICT_MIN_INFLUENCE`）。
pub const CONFLICT_MIN_INFLUENCE: u8 = 25;
/// 竞争力窗口，以较大影响力的每千分之几表示（旧 `0.35`）。
pub const COMPETITIVENESS_WINDOW_PER_MILLE: u16 = 350;
/// 创立不足这么多年的教派要承受「新生劣势」的额外衰减。
pub const SECT_NEWBORN_YEARS: u32 = 8;
/// 一个区域在一个本地年里创立教派的基础概率（基点）。
pub const BASE_FOUND_BP: i64 = 1_500;
/// 施加于创立概率的下限。
pub const MIN_FOUND_BP: i64 = 200;
/// 一个教派在一个本地年里让一个区域皈依的基础概率（基点）。
pub const BASE_CONVERT_BP: i64 = 800;
/// 施加于皈依概率的上限（旧 `0.4`）。
pub const MAX_CONVERT_BP: i64 = 4_000;
/// 达到或超过这一智慧的存有才算有声望（旧 `HIGH_PRESTIGE_WISDOM`）。
pub const HIGH_PRESTIGE_WISDOM: u8 = 70;
/// 一次神化为承载该存在的教派增加的影响力。
pub const DEIFY_INFLUENCE_BONUS: u8 = 10;
/// 法纪终结期创立倍数的分子（旧 `1.8`）。
pub const DHARMA_FOUND_NUMERATOR: i64 = 18;
/// 法纪终结期创立倍数的分母。
pub const DHARMA_FOUND_DENOMINATOR: i64 = 10;
/// 法纪终结期传播倍数的分子（旧 `1.5`）。
pub const DHARMA_SPREAD_NUMERATOR: i64 = 15;
/// 法纪终结期传播倍数的分母。
pub const DHARMA_SPREAD_DENOMINATOR: i64 = 10;
/// 饥荒期创立倍数的分子（旧 `PLAGUE_FOUND_MULTIPLIER`）。
pub const FAMINE_FOUND_NUMERATOR: i64 = 13;
/// 饥荒期创立倍数的分母。
pub const FAMINE_FOUND_DENOMINATOR: i64 = 10;
/// 饥荒期传播倍数的分子（旧 `PLAGUE_SPREAD_MULTIPLIER`）。
pub const FAMINE_SPREAD_NUMERATOR: i64 = 15;
/// 饥荒期传播倍数的分母。
pub const FAMINE_SPREAD_DENOMINATOR: i64 = 10;
/// 法纪终结与世界饥荒同时发生时的倍数的分子（旧 `2`）。
pub const BOTH_BOOST_NUMERATOR: i64 = 2;
/// 双重增益倍数的分母。
pub const BOTH_BOOST_DENOMINATOR: i64 = 1;
/// 达到该教派影响力总量后，创立不再变得更容易（旧 `max(0.2, 1 - total/150)`）。
pub const TOTAL_INFLUENCE_SATURATION: i64 = 150;
/// 饱和因子的下限，以每千分之几表示（旧 `0.2`）。
pub const SATURATION_FLOOR_PER_MILLE: i64 = 200;
/// 单个 tick 最多能创立的教派数。
pub const MAX_SECTS_PER_TICK: usize = 1;
/// 单个 tick 最多能追加的皈依数。
pub const MAX_CONVERSIONS_PER_TICK: usize = 4;
/// 单个 tick 最多能追加的冲突数。
pub const MAX_CONFLICTS_PER_TICK: usize = 2;
/// 单个 tick 最多能追加的神化数。
pub const MAX_DEITIES_PER_TICK: usize = 1;
/// 单个 tick 最多能追加的法纪事实数。
pub const MAX_DHARMA_PER_TICK: usize = 1;

/// [`Sect`] 载荷的长度：id(8) 创立者(16) 区域(16) 倾向(1) 影响力(1)
/// 区域影响力(1) 日(4)。
pub const SECT_LEN: usize = 8 + 16 + 16 + 1 + 1 + 1 + 4;
/// [`Sect`] 载荷的最大长度。
pub const MAX_SECT_PAYLOAD_LEN: usize = SECT_LEN;
/// [`Conversion`] 载荷的长度。
pub const CONVERSION_LEN: usize = 8 + 16 + 1 + 4;
/// [`Conversion`] 载荷的最大长度。
pub const MAX_CONVERSION_PAYLOAD_LEN: usize = CONVERSION_LEN;
/// [`Conflict`] 载荷的长度。
pub const CONFLICT_LEN: usize = 8 + 8 + 16 + 4 + 4;
/// [`Conflict`] 载荷的最大长度。
pub const MAX_CONFLICT_PAYLOAD_LEN: usize = CONFLICT_LEN;
/// [`Deity`] 载荷的长度。
pub const DEITY_LEN: usize = 16 + 8 + 4;
/// [`Deity`] 载荷的最大长度。
pub const MAX_DEITY_PAYLOAD_LEN: usize = DEITY_LEN;
/// [`DharmaShift`] 载荷的长度。
pub const DHARMA_LEN: usize = 1 + 4;
/// [`DharmaShift`] 载荷的最大长度。
pub const MAX_DHARMA_PAYLOAD_LEN: usize = DHARMA_LEN;

/// 教派的道德倾向。
///
/// 旧引擎用的是三个中文字符串 `正` / `邪` / `中立`；这里封闭集合相同，
/// 但稳定文本形式取英文，以便种类（kind）与载荷像其他事实一样保持 ASCII。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Alignment {
    /// 正义的教派。
    Righteous,
    /// 邪恶的教派。
    Wicked,
    /// 两者皆非。
    Neutral,
}

impl Alignment {
    /// 该倾向的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Righteous => 0,
            Self::Wicked => 1,
            Self::Neutral => 2,
        }
    }

    /// 解码字节编码；不在封闭集合内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Righteous),
            1 => Some(Self::Wicked),
            2 => Some(Self::Neutral),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Righteous => "righteous",
            Self::Wicked => "wicked",
            Self::Neutral => "neutral",
        }
    }

    /// 两个倾向是否对立，这是唯一可以发生冲突的组合。
    pub const fn opposes(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Righteous, Self::Wicked) | (Self::Wicked, Self::Righteous)
        )
    }
}

/// 法纪纪元的阶段。
///
/// 旧引擎只会把 `isDharmaEndingEra = true` 置上而从不清除，所以衰败期是
/// 永久的。本状态机可以退出衰败：一个丰年会把纪元转回去。这是有意为之的
/// 行为差异，已记录在该任务的
/// `verification.md` 中。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DharmaPhase {
    /// 教法尚存。
    Flourishing,
    /// 教法正在终结。
    Declining,
}

impl DharmaPhase {
    /// 该阶段的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Flourishing => 0,
            Self::Declining => 1,
        }
    }

    /// 解码字节编码；不在封闭集合内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Flourishing),
            1 => Some(Self::Declining),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flourishing => "flourishing",
            Self::Declining => "declining",
        }
    }
}

/// 世界当下对教法健康程度给出的判断。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DharmaSignal {
    /// 某处有人在挨饿。
    Famine,
    /// 某个派系已强大到足以动武。
    Unrest,
    /// 一切正常。
    Prosperity,
}

impl DharmaSignal {
    /// 该信号的稳定字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Famine => 0,
            Self::Unrest => 1,
            Self::Prosperity => 2,
        }
    }

    /// 解码字节编码；不在封闭集合内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Famine),
            1 => Some(Self::Unrest),
            2 => Some(Self::Prosperity),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Famine => "famine",
            Self::Unrest => "unrest",
            Self::Prosperity => "prosperity",
        }
    }
}

/// 法纪转移表。
///
/// 恰好三条边，且没有自环：饥饿或战乱的世界令教法终结，
/// 繁荣的世界令其恢复。其他任何 (阶段, 信号) 组合都是空操作，
/// 因此本函数返回 `None` 而不是原样返回阶段——
/// 这样对日志的折叠才能区分「什么都没发生」与「纪元转过去又转回来」。
pub const fn dharma_transition(from: DharmaPhase, signal: DharmaSignal) -> Option<DharmaPhase> {
    match (from, signal) {
        (DharmaPhase::Flourishing, DharmaSignal::Famine)
        | (DharmaPhase::Flourishing, DharmaSignal::Unrest) => Some(DharmaPhase::Declining),
        (DharmaPhase::Declining, DharmaSignal::Prosperity) => Some(DharmaPhase::Flourishing),
        (DharmaPhase::Flourishing, DharmaSignal::Prosperity)
        | (DharmaPhase::Declining, DharmaSignal::Famine)
        | (DharmaPhase::Declining, DharmaSignal::Unrest) => None,
    }
}

/// 一个教派，以已提交的形态表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Sect {
    /// 教派的稳定标识符。
    pub sect_id: u64,
    /// 创立它的存有。
    pub founder: EntityId,
    /// 它创立的区域。
    pub region: EntityId,
    /// 它的倾向。
    pub alignment: Alignment,
    /// 它创立时的全世界影响力，`0..=100`。
    pub influence: u8,
    /// 它在创立区域内的影响力，`0..=100`。
    pub region_influence: u8,
    /// 它创立的本地日。
    pub founded_day: u32,
}

impl Sect {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(SECT_LEN);
        payload.extend_from_slice(&self.sect_id.to_le_bytes());
        payload.extend_from_slice(&self.founder.raw().to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.alignment.code());
        payload.push(self.influence);
        payload.push(self.region_influence);
        payload.extend_from_slice(&self.founded_day.to_le_bytes());
        payload
    }

    /// 解码一条教派事实；事实类型、长度或某个取值不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_SECT_FOUNDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != SECT_LEN {
            return None;
        }
        let influence = payload[41];
        let region_influence = payload[42];
        if influence > MAX_INFLUENCE || region_influence > MAX_INFLUENCE {
            return None;
        }
        Some(Self {
            sect_id: u64::from_le_bytes(word(payload, 0)),
            founder: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?,
            alignment: Alignment::from_code(payload[40])?,
            influence,
            region_influence,
            founded_day: u32::from_le_bytes(word4(payload, 43)),
        })
    }
}

/// 一次皈依：`sect_id` 在 `day` 这天使 `region` 增加了 `gain` 影响力。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Conversion {
    /// 获益的教派。
    pub sect_id: u64,
    /// 它获益的区域。
    pub region: EntityId,
    /// 获得的影响力，`1..=100`。
    pub gain: u8,
    /// 发生此事的本地日。
    pub day: u32,
}

impl Conversion {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CONVERSION_LEN);
        payload.extend_from_slice(&self.sect_id.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.gain);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条皈依事实；事实类型、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CONVERSION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CONVERSION_LEN {
            return None;
        }
        let gain = payload[24];
        if !(1..=MAX_INFLUENCE).contains(&gain) {
            return None;
        }
        Some(Self {
            sect_id: u64::from_le_bytes(word(payload, 0)),
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            gain,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// 一场在一个区域内两个教派之间被叙述的冲突。
///
/// 教派对按规范顺序（`a < b`）存放。这是「教派冲突不重复」的结构性一半：
/// 同一对教派的两种顺序不是两条记录，[`Conflict::from_event`] 会拒绝
/// 试图引入第二种顺序的载荷。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Conflict {
    /// 较小的教派标识符。
    pub a: u64,
    /// 较大的教派标识符。
    pub b: u64,
    /// 两者竞争所在的区域。
    pub region: EntityId,
    /// 本地日。
    pub day: u32,
    /// 本地年，随之携带，使去重无需知道历法。
    pub year: u32,
}

impl Conflict {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CONFLICT_LEN);
        payload.extend_from_slice(&self.a.to_le_bytes());
        payload.extend_from_slice(&self.b.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.extend_from_slice(&self.year.to_le_bytes());
        payload
    }

    /// 解码一条冲突事实；事实类型、长度或顺序不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CONFLICT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CONFLICT_LEN {
            return None;
        }
        let a = u64::from_le_bytes(word(payload, 0));
        let b = u64::from_le_bytes(word(payload, 8));
        if a >= b {
            return None;
        }
        Some(Self {
            a,
            b,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            day: u32::from_le_bytes(word4(payload, 32)),
            year: u32::from_le_bytes(word4(payload, 36)),
        })
    }

    /// 本条记录是否就是 `(a, b, year)` 对应的那一条，参数顺序不限。
    pub fn matches(&self, a: u64, b: u64, year: u32) -> bool {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        self.a == lo && self.b == hi && self.year == year
    }
}

/// 一次神化。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deity {
    /// 被神化的存有。
    pub being: EntityId,
    /// 承载该信仰的教派，或 [`NO_SECT`]。
    pub sect_id: u64,
    /// 本地日。
    pub day: u32,
}

/// 一次神化没有承载教派时使用的教派标识符。
pub const NO_SECT: u64 = 0;

impl Deity {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DEITY_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.sect_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条神化事实；事实类型或长度不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DEITY_ASCENDED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DEITY_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            sect_id: u64::from_le_bytes(word(payload, 16)),
            day: u32::from_le_bytes(word4(payload, 24)),
        })
    }
}

/// 法纪纪元的一次轮转。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DharmaShift {
    /// 纪元转向的阶段。
    pub phase: DharmaPhase,
    /// 本地日。
    pub day: u32,
}

impl DharmaShift {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DHARMA_LEN);
        payload.push(self.phase.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条法纪事实；事实类型、长度或阶段编码不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DHARMA {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DHARMA_LEN {
            return None;
        }
        Some(Self {
            phase: DharmaPhase::from_code(payload[0])?,
            day: u32::from_le_bytes(word4(payload, 1)),
        })
    }
}

/// 在 `now` 时刻可见的宗教事实。
#[derive(Debug, Clone, Default)]
pub struct ReligionLedger {
    /// 按标识符存放的每个教派。
    pub sects: BTreeMap<u64, Sect>,
    /// 按提交顺序存放的每次皈依。
    pub conversions: Vec<Conversion>,
    /// 按提交顺序存放的每场冲突。
    pub conflicts: Vec<Conflict>,
    /// 按存有存放的每次神化。
    pub deities: BTreeMap<EntityId, Deity>,
    /// 最近一次法纪阶段以及它轮转的那一天。
    pub dharma: Option<DharmaShift>,
}

impl ReligionLedger {
    /// 标识符为 `sect_id` 的教派。
    pub fn sect(&self, sect_id: u64) -> Option<Sect> {
        self.sects.get(&sect_id).copied()
    }

    /// 该存有创立的教派，若它创立过。
    pub fn sect_founded_by(&self, being: EntityId) -> Option<Sect> {
        self.sects
            .values()
            .find(|sect| sect.founder == being)
            .copied()
    }

    /// 该存有是否已被神化。
    pub fn is_deified(&self, being: EntityId) -> bool {
        self.deities.contains_key(&being)
    }

    /// `year` 年里被叙述过的每一场冲突，升序。
    pub fn conflicts_in(&self, year: u32) -> Vec<Conflict> {
        self.conflicts
            .iter()
            .copied()
            .filter(|conflict| conflict.year == year)
            .collect()
    }

    /// `(a, b)` 是否已在 `year` 年发生过冲突。
    ///
    /// 这就是「教派冲突不重复」的全部：答案是已提交事实的折叠，因此
    /// 重启与回放后依然成立，也不需要可变的教派级集合。
    pub fn conflicted(&self, a: u64, b: u64, year: u32) -> bool {
        self.conflicts
            .iter()
            .any(|conflict| conflict.matches(a, b, year))
    }

    /// 当前的法纪阶段；在第一条事实之前为 [`DharmaPhase::Flourishing`]。
    pub fn phase(&self) -> DharmaPhase {
        self.dharma
            .map_or(DharmaPhase::Flourishing, |shift| shift.phase)
    }

    /// 在 `day` 所在的本地年里，`region` 是否已创立过教派。
    ///
    /// 旧引擎每个游戏年在每个区域至多创立一个教派；这条规则是由创立记录
    /// 派生出来的，而不是记在一个区域级标志位里。
    pub fn region_founded_this_year(&self, region: EntityId, days_per_year: u32, day: u32) -> bool {
        let year = year_of_day(days_per_year, day);
        self.sects.values().any(|sect| {
            sect.region == region && year_of_day(days_per_year, sect.founded_day) == year
        })
    }

    /// `sect_id` 是否在 `day` 所在的本地年里已经扩大过地盘。
    pub fn converted_this_year(&self, sect_id: u64, days_per_year: u32, day: u32) -> bool {
        let year = year_of_day(days_per_year, day);
        self.conversions.iter().any(|conversion| {
            conversion.sect_id == sect_id && year_of_day(days_per_year, conversion.day) == year
        })
    }

    /// `sect_id` 在本地日 `day` 于 `region` 承载的影响力。
    ///
    /// 创立记录贡献其区域数值，该区域内每一次皈依加上其增益，
    /// 由本教派承载的一次神化加上 [`DEIFY_INFLUENCE_BONUS`]，
    /// 再减去教派年岁的衰减。结果夹在 `0..=100`。
    pub fn region_influence_at(
        &self,
        sect_id: u64,
        region: EntityId,
        days_per_year: u32,
        day: u32,
    ) -> i64 {
        let Some(sect) = self.sects.get(&sect_id).copied() else {
            return 0;
        };
        if day < sect.founded_day {
            return 0;
        }
        let mut raw = 0i64;
        if sect.region == region {
            raw += i64::from(sect.region_influence);
        }
        for conversion in &self.conversions {
            if conversion.sect_id == sect_id && conversion.region == region && conversion.day <= day
            {
                raw += i64::from(conversion.gain);
            }
        }
        // 被神化的先祖是教派自己的合法性主张，所以它所承载的信仰给该教派
        // 的区域地位加上这份增益。
        for deity in self.deities.values() {
            if deity.sect_id == sect_id && deity.day <= day {
                raw += i64::from(DEIFY_INFLUENCE_BONUS);
            }
        }
        raw = raw.saturating_sub(i64::from(decay_points(
            days_per_year,
            sect.founded_day,
            day,
        )));
        raw.clamp(0, i64::from(MAX_INFLUENCE))
    }

    /// `sect_id` 在本地日 `day` 承载的全世界影响力。
    pub fn influence_at(&self, sect_id: u64, days_per_year: u32, day: u32) -> i64 {
        let Some(sect) = self.sects.get(&sect_id).copied() else {
            return 0;
        };
        if day < sect.founded_day {
            return 0;
        }
        let mut raw = i64::from(sect.influence);
        for conversion in &self.conversions {
            if conversion.sect_id == sect_id && conversion.day <= day {
                raw = raw.saturating_add(i64::from(conversion.gain) / 2);
            }
        }
        raw = raw.saturating_sub(i64::from(decay_points(
            days_per_year,
            sect.founded_day,
            day,
        )));
        raw.clamp(0, i64::from(MAX_INFLUENCE))
    }

    /// `region` 在本地日 `day` 的信仰状态：每个在此有影响力的教派，
    /// 按教派标识符升序。
    ///
    /// 这就是「信仰状态可追溯」查询。它只读事实。
    pub fn belief_in(&self, region: EntityId, days_per_year: u32, day: u32) -> Vec<(u64, i64)> {
        let mut belief = Vec::new();
        for sect_id in self.sects.keys().copied() {
            let influence = self.region_influence_at(sect_id, region, days_per_year, day);
            if influence > 0 {
                belief.push((sect_id, influence));
            }
        }
        belief
    }

    /// 本地日 `day` 时所有教派的全世界影响力总和。
    pub fn total_influence(&self, days_per_year: u32, day: u32) -> i64 {
        self.sects
            .keys()
            .map(|sect_id| self.influence_at(*sect_id, days_per_year, day))
            .sum()
    }
}

/// 一个教派在第 `age_years` 年损失一个影响力点的每千分比。
///
/// 这是旧引擎 [`sectYearlyDecay`](crate) 曲线的整数版：零岁时 `2500` 每千分（2.5
/// 点），线性下降到 [`SECT_NEWBORN_YEARS`] 时的 `1000`（一点），
/// 此后每年固定一点。
pub const fn decay_per_mille(age_years: u32) -> u16 {
    if age_years >= SECT_NEWBORN_YEARS {
        return 1_000;
    }
    let span = SECT_NEWBORN_YEARS;
    let fall = (2_500u32 - 1_000) * age_years / span;
    (2_500u32 - fall) as u16
}

/// 一个在本地日 `founded_day` 创立的教派到本地日 `day` 为止损失的全部影响力。
pub fn decay_points(days_per_year: u32, founded_day: u32, day: u32) -> u32 {
    let years = crate::culture::years_between(days_per_year, founded_day, day);
    let mut per_mille = 0u32;
    for age in 0..years {
        per_mille = per_mille.saturating_add(u32::from(decay_per_mille(age)));
    }
    per_mille / 1_000
}

/// 一个本地日落在哪个本地年。
///
/// 用的是日计数器而非 tick：本模块每条规则都按本地年表述，而事实携带了
/// 日，使复核者不必知道历法也能重新推导出年份。
pub const fn year_of_day(days_per_year: u32, day: u32) -> u32 {
    if days_per_year == 0 {
        return 0;
    }
    day / days_per_year
}

/// 给定是否有教派承载，一个存在被神化的概率（基点）。
///
/// 对旧 `deifyProbability` 的忠实整数移植：基础值为 `3500`（有承载）或 `300`
/// （无承载）基点，按 `(60 + max(0, wisdom - 70)) / 60` 缩放，上限为必然。
pub const fn deify_probability_bp(has_carrier_sect: bool, wisdom: u8) -> i64 {
    let base: i64 = if has_carrier_sect { 3_500 } else { 300 };
    let above = if wisdom > HIGH_PRESTIGE_WISDOM {
        (wisdom - HIGH_PRESTIGE_WISDOM) as i64
    } else {
        0
    };
    let scaled = base.saturating_mul(60i64.saturating_add(above)) / 60;
    if scaled > 10_000 { 10_000 } else { scaled }
}

/// 两个教派的影响力是否足够接近、且都足够大，从而算得上对手。
///
/// 旧的 `isCompetitivePair`：双方都至少 [`CONFLICT_MIN_INFLUENCE`]，且差值
/// 不超过较大者的百分之三十五。
pub fn is_competitive_pair(influence_a: u8, influence_b: u8) -> bool {
    if influence_a < CONFLICT_MIN_INFLUENCE || influence_b < CONFLICT_MIN_INFLUENCE {
        return false;
    }
    let large = i64::from(influence_a.max(influence_b));
    let difference = i64::from(influence_a.max(influence_b) - influence_a.min(influence_b));
    if large <= 0 {
        return false;
    }
    difference.saturating_mul(1_000)
        <= large.saturating_mul(i64::from(COMPETITIVENESS_WINDOW_PER_MILLE))
}

/// 一个区域的创立概率（基点）。
///
/// 旧规则是 `0.15 * dharma * plague * max(0.2, 1 - total_influence / 150)`，其中
/// 瘟疫因子在这里换成饥荒：新状态没有瘟疫标志，但它确实有
/// 谷仓空空的聚落，而这就是旧引擎的瘟疫年对一个
/// 区域所意味着的东西。
pub const fn founding_chance_bp(dharma_ending: bool, famine: bool, total_influence: i64) -> i64 {
    let mut chance = BASE_FOUND_BP;
    if dharma_ending {
        chance = chance.saturating_mul(DHARMA_FOUND_NUMERATOR) / DHARMA_FOUND_DENOMINATOR;
    }
    if famine {
        chance = chance.saturating_mul(FAMINE_FOUND_NUMERATOR) / FAMINE_FOUND_DENOMINATOR;
    }
    if dharma_ending && famine {
        chance = chance.saturating_mul(BOTH_BOOST_NUMERATOR) / BOTH_BOOST_DENOMINATOR;
    }
    let saturation = if total_influence <= 0 {
        1_000
    } else {
        let fallen = 1_000 - total_influence.saturating_mul(1_000) / TOTAL_INFLUENCE_SATURATION;
        if fallen < SATURATION_FLOOR_PER_MILLE {
            SATURATION_FLOOR_PER_MILLE
        } else {
            fallen
        }
    };
    let scaled = chance.saturating_mul(saturation) / 1_000;
    if scaled < MIN_FOUND_BP {
        MIN_FOUND_BP
    } else {
        scaled
    }
}

/// 一个教派在一个区域的皈依概率（基点）。
///
/// 旧规则是 `min(0.4, 0.08 * multiplier * pop_factor)`，其中 `multiplier` 即法纪
/// 倍数，人口因子随聚落增长。这里把人口因子换成了站在该区域各地点上的人群，
/// 这是状态实际能统计出来的东西。
pub fn conversion_chance_bp(dharma_ending: bool, famine: bool, crowd: u32) -> i64 {
    let mut chance = BASE_CONVERT_BP;
    if dharma_ending {
        chance = chance.saturating_mul(DHARMA_SPREAD_NUMERATOR) / DHARMA_SPREAD_DENOMINATOR;
    }
    if famine {
        chance = chance.saturating_mul(FAMINE_SPREAD_NUMERATOR) / FAMINE_SPREAD_DENOMINATOR;
    }
    if dharma_ending && famine {
        chance = chance.saturating_mul(BOTH_BOOST_NUMERATOR) / BOTH_BOOST_DENOMINATOR;
    }
    let crowd = i64::from(crowd).clamp(1, 1_000);
    // 旧引擎里是 `1 + log10(crowd) / 5`；`10..=1000` 人最多给出两倍。
    let factor = 1_000 + crowd.min(1_000) / 5;
    let scaled = chance.saturating_mul(factor) / 1_000;
    scaled.min(MAX_CONVERT_BP)
}

/// 一次皈依授予的影响力，由一次基点掷点决定。
pub const fn conversion_gain(roll_bp: i32) -> u8 {
    // 旧引擎：`max(1, floor(5 * multiplier))`，乘数（multiplier）>= 1。
    let roll = if roll_bp < 0 { 0 } else { roll_bp as u32 };
    1u8.saturating_add((roll % 5) as u8)
}

/// 世界能赋予一个存有的智慧：其活力，`40..=100`。
///
/// [`crate::state::Being`] 没有智慧、魅力或年龄字段，也不得新增一个。它有的是
/// `energy`，这是状态所携带的、最接近存有资质的东西：一个精疲力竭的存有
/// 不是智者。映射只在这里声明一次，以便复核者复现。
pub fn wisdom_of(energy_bp: i32) -> u8 {
    let energy = energy_bp.clamp(0, 10_000);
    let span = i64::from(energy).saturating_mul(60) / 10_000;
    u8::try_from((40i64 + span).clamp(0, 100)).unwrap_or(40)
}

/// 创立者身份所隐含的倾向。
///
/// 旧引擎随机分配倾向。状态里没有倾向字段，所以倾向是创立者标识符的
/// 稳定函数：同一个存有总是创立同一类教派，
/// 这正是记录可回放的原因。
pub const fn alignment_for(founder: EntityId) -> Alignment {
    match founder.raw() % 3 {
        0 => Alignment::Righteous,
        1 => Alignment::Wicked,
        _ => Alignment::Neutral,
    }
}

/// 在本地日 `day` 于 `region` 创立的教派的稳定标识符。
pub const fn sect_id_for(day: u32, region: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (region.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x5345_4354;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 世界状态所隐含的法纪信号。
pub fn dharma_signal(state: &WorldState) -> DharmaSignal {
    let starving = state
        .physical
        .locations
        .values()
        .any(|place| place.food_capacity.get() > 0 && place.food_stock.get() <= 0);
    if starving {
        return DharmaSignal::Famine;
    }
    let unrest = state
        .society
        .factions
        .values()
        .any(|faction| faction.strength.get() >= 7_500);
    if unrest {
        return DharmaSignal::Unrest;
    }
    DharmaSignal::Prosperity
}

/// 世界上是否有任何地点谷仓空空，这是新状态对瘟疫的替代说法。
pub fn famine(state: &WorldState) -> bool {
    state
        .physical
        .locations
        .values()
        .any(|place| place.food_capacity.get() > 0 && place.food_stock.get() <= 0)
}

/// 从叙事日志中的事实重建宗教账本。
///
/// # 永久核心与有界流量
///
/// 教派、神化与法纪轮转都是**永久**主张：一个滑出滚动窗口的教派会
/// 看起来从未被创立过，于是可能在同一个区域以新的标识符被再次创立。
/// 因此它们从整份日志读取。
///
/// 皈依与冲突则是**流量**：它们正是窗口需要限定的东西，因为它们是
/// 会无限增长的事件。窗口的作用，是不让一个长命世界在每个 tick 都去
/// 折叠数量无界的它们。
pub fn ledger(state: &WorldState, now: Tick) -> ReligionLedger {
    let mut ledger = ReligionLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(crate::culture::ticks_per_year(state)));
    for event in state.narrative.folded_events() {
        let inside_window = event.tick().get() >= window_start;
        if let Some(sect) = Sect::from_event(event) {
            ledger.sects.insert(sect.sect_id, sect);
        } else if let Some(deity) = Deity::from_event(event) {
            ledger.deities.insert(deity.being, deity);
        } else if let Some(shift) = DharmaShift::from_event(event) {
            ledger.dharma = Some(shift);
        } else if !inside_window {
            continue;
        } else if let Some(conversion) = Conversion::from_event(event) {
            ledger.conversions.push(conversion);
        } else if let Some(conflict) = Conflict::from_event(event) {
            ledger.conflicts.push(conflict);
        }
    }
    ledger
}

/// 整份日志里的每一次神化，按存有升序。
///
/// 与 [`ledger`] 分开，使神化那一支可以在永久计数上自我限定，而不必每个 tick
/// 都去折叠整份日志的皈依与冲突。
pub fn deifications(state: &WorldState) -> Vec<Deity> {
    state
        .narrative
        .events
        .iter()
        .filter_map(Deity::from_event)
        .collect()
}

/// 会在 `region` 创立教派的存有：站在那里、标识符最小的存活存有。
///
/// 创立者必须是真实的存有，因为创立记在区域名下，并在载荷中写明
/// 创立者；一个空无一人的区域无法创立信仰。
pub fn founder_in(state: &WorldState, region: EntityId) -> Option<EntityId> {
    state
        .society
        .beings
        .values()
        .find(|being| {
            being.alive
                && state
                    .physical
                    .locations
                    .get(&being.location)
                    .is_some_and(|place| place.region == region)
        })
        .map(|being| being.id)
}

/// 世界级事实登记在哪个实体名下：标识符最小的区域。
///
/// 法纪轮转属于世界而非某个地点，但每条事实都需要一个可挂靠的实体，
/// 而 [`WorldState::has_entity`] 只认得存有、地点、区域与生态。把它挂在
/// 标识符最小的区域名下，可使主体在回放中保持稳定。
pub fn world_subject(state: &WorldState) -> Option<EntityId> {
    state.physical.regions.keys().next().copied()
}

/// 可以在其中创立教派的区域，升序，并附上站在那里的人群。
pub fn founding_candidates(state: &WorldState, ledger: &ReligionLedger) -> Vec<(EntityId, u32)> {
    if ledger.sects.len() >= MAX_SECTS {
        return Vec::new();
    }
    let mut candidates = Vec::new();
    for region in state.physical.regions.keys().copied() {
        let crowd = crowd_in(state, region);
        if crowd == 0 {
            // 空无一人的区域无法创立信仰。
            continue;
        }
        candidates.push((region, crowd));
    }
    candidates.truncate(MAX_SECTS_PER_TICK);
    candidates
}

/// 有多少存活存有站在 `region` 的各地点上。
pub fn crowd_in(state: &WorldState, region: EntityId) -> u32 {
    let places: Vec<EntityId> = state
        .physical
        .locations
        .values()
        .filter(|place| place.region == region)
        .map(|place| place.id)
        .collect();
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && places.contains(&being.location))
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// 本 tick 可以皈依某个区域的教派，升序。
pub fn conversion_candidates(ledger: &ReligionLedger, day: u32) -> Vec<(u64, EntityId)> {
    let mut candidates = Vec::new();
    for sect in ledger.sects.values() {
        if day < sect.founded_day {
            continue;
        }
        candidates.push((sect.sect_id, sect.region));
        if candidates.len() >= MAX_CONVERSIONS_PER_TICK {
            break;
        }
    }
    candidates
}

/// `day` 那天日志所隐含的冲突对，按对升序。
///
/// 一对教派满足条件是指：两者倾向对立、都在某个区域至少承载
/// [`CONFLICT_MIN_INFLUENCE`]、在那里互为对手，且这一对尚未在本本地年
/// 被叙述过。
pub fn conflict_candidates(
    state: &WorldState,
    ledger: &ReligionLedger,
    days_per_year: u32,
    day: u32,
    year: u32,
) -> Vec<Conflict> {
    let mut candidates = Vec::new();
    let sect_ids: Vec<u64> = ledger.sects.keys().copied().collect();
    for (index, a) in sect_ids.iter().enumerate() {
        for b in sect_ids.iter().skip(index + 1) {
            if candidates.len() >= MAX_CONFLICTS_PER_TICK {
                return candidates;
            }
            let (Some(sect_a), Some(sect_b)) =
                (ledger.sects.get(a).copied(), ledger.sects.get(b).copied())
            else {
                continue;
            };
            if !sect_a.alignment.opposes(sect_b.alignment) {
                continue;
            }
            if ledger.conflicted(*a, *b, year) {
                continue;
            }
            for region in state.physical.regions.keys().copied() {
                let influence_a = ledger.region_influence_at(*a, region, days_per_year, day);
                let influence_b = ledger.region_influence_at(*b, region, days_per_year, day);
                let Ok(influence_a) = u8::try_from(influence_a) else {
                    continue;
                };
                let Ok(influence_b) = u8::try_from(influence_b) else {
                    continue;
                };
                if !is_competitive_pair(influence_a, influence_b) {
                    continue;
                }
                candidates.push(Conflict {
                    a: *a,
                    b: *b,
                    region,
                    day,
                    year,
                });
                break;
            }
        }
    }
    candidates
}

/// 从载荷中读出一个 8 字节小端字。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// 从载荷中读出一个 4 字节小端字。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从载荷中读出一个 16 字节标识符。
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventEnvelope, EventId, EventSequence, KindId, Payload, SystemId,
        WorldId,
    };

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(25)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn closed_set<T, const N: usize>(all: [T; N], code: fn(T) -> u8, back: fn(u8) -> Option<T>)
    where
        T: Copy + std::fmt::Debug + PartialEq,
    {
        for value in all {
            assert_eq!(back(code(value)), Some(value), "a code must round-trip");
        }
        // 编码是稠密的：每个变体的每个编码，再加末端之后的一个，都被覆盖。
        for code in 0u8..=N as u8 {
            let decoded = back(code);
            if code < N as u8 {
                assert!(decoded.is_some(), "code {code} must decode");
            } else {
                assert!(decoded.is_none(), "code {code} must be refused");
            }
        }
    }

    #[test]
    fn the_alignment_and_dharma_codes_are_dense_and_closed() {
        closed_set(
            [Alignment::Righteous, Alignment::Wicked, Alignment::Neutral],
            Alignment::code,
            Alignment::from_code,
        );
        closed_set(
            [DharmaPhase::Flourishing, DharmaPhase::Declining],
            DharmaPhase::code,
            DharmaPhase::from_code,
        );
        closed_set(
            [
                DharmaSignal::Famine,
                DharmaSignal::Unrest,
                DharmaSignal::Prosperity,
            ],
            DharmaSignal::code,
            DharmaSignal::from_code,
        );
    }

    #[test]
    fn only_opposed_alignments_may_conflict() {
        let all = [Alignment::Righteous, Alignment::Wicked, Alignment::Neutral];
        let mut opposed = Vec::new();
        for a in all {
            for b in all {
                if a.opposes(b) {
                    opposed.push((a, b));
                }
            }
        }
        assert_eq!(
            opposed,
            vec![
                (Alignment::Righteous, Alignment::Wicked),
                (Alignment::Wicked, Alignment::Righteous),
            ],
            "only the righteous/wicked pair is opposed, in both directions"
        );
    }

    #[test]
    fn the_dharma_table_is_exhaustive_and_has_exactly_three_edges() {
        let phases = [DharmaPhase::Flourishing, DharmaPhase::Declining];
        let signals = [
            DharmaSignal::Famine,
            DharmaSignal::Unrest,
            DharmaSignal::Prosperity,
        ];
        let mut legal = Vec::new();
        for from in phases {
            for signal in signals {
                if let Some(to) = dharma_transition(from, signal) {
                    legal.push((from, signal, to));
                }
            }
        }
        assert_eq!(
            legal,
            vec![
                (
                    DharmaPhase::Flourishing,
                    DharmaSignal::Famine,
                    DharmaPhase::Declining
                ),
                (
                    DharmaPhase::Flourishing,
                    DharmaSignal::Unrest,
                    DharmaPhase::Declining
                ),
                (
                    DharmaPhase::Declining,
                    DharmaSignal::Prosperity,
                    DharmaPhase::Flourishing
                ),
            ],
            "the dharma era must turn on exactly three signals"
        );
        for phase in phases {
            for signal in signals {
                if let Some(to) = dharma_transition(phase, signal) {
                    assert_ne!(
                        to, phase,
                        "the table must never return the phase it was given"
                    );
                }
            }
        }
        // 衰败不是陷阱：旧引擎把标志位置上后就再没清除过。
        assert_eq!(
            dharma_transition(DharmaPhase::Declining, DharmaSignal::Prosperity),
            Some(DharmaPhase::Flourishing),
            "a prosperous year must be able to restore the teaching"
        );
    }

    #[test]
    fn the_decay_curve_is_monotone_and_flattens_after_the_newborn_years() {
        let mut previous = 0u16;
        for age in 0..24u32 {
            let decay = decay_per_mille(age);
            assert!(
                (1_000..=2_500).contains(&decay),
                "decay {decay} out of range"
            );
            if age == 0 {
                assert_eq!(decay, 2_500, "a newborn sect bleeds fastest");
            }
            if age > 0 {
                assert!(
                    decay <= previous,
                    "the decay must not rise with age, age {age} gave {decay} after {previous}"
                );
            }
            if age >= SECT_NEWBORN_YEARS {
                assert_eq!(decay, 1_000, "past the newborn years the decay is flat");
            }
            previous = decay;
        }
        // 八年的累积衰减就是旧曲线的积分：远小于创立时的影响力，
        // 这正是让年轻教派活下来的原因。
        let points = decay_points(360, 0, 8 * 360);
        assert_eq!(points, 14, "eight years of decay must cost fourteen points");
        assert_eq!(decay_points(360, 100, 100), 0, "no time, no decay");
        assert_eq!(decay_points(360, 200, 100), 0, "a day before the founding");
    }

    #[test]
    fn the_deify_port_matches_the_old_curve() {
        // 无承载、无声望：旧值 0.03。
        assert_eq!(deify_probability_bp(false, 0), 300);
        assert_eq!(deify_probability_bp(true, 0), 3_500);
        // 在声望阈值处，智慧带来的加成为零。
        assert_eq!(deify_probability_bp(true, HIGH_PRESTIGE_WISDOM), 3_500);
        // 高于阈值三十点即 1.5 倍。
        assert_eq!(deify_probability_bp(true, 100), 5_250);
        assert_eq!(deify_probability_bp(false, 100), 450);
        // 并且它是单调的，也从不超过必然。
        let mut previous = 0i64;
        for wisdom in 0..=100u8 {
            let chance = deify_probability_bp(true, wisdom);
            assert!(
                chance >= previous,
                "the chance must not fall as wisdom rises"
            );
            assert!(chance <= 10_000);
            previous = chance;
        }
    }

    #[test]
    fn a_pair_is_competitive_only_when_both_are_large_and_close() {
        assert!(!is_competitive_pair(24, 24), "below the floor");
        assert!(is_competitive_pair(25, 25), "exactly at the floor");
        assert!(is_competitive_pair(25, 30), "close enough");
        assert!(!is_competitive_pair(25, 60), "too far apart");
        assert!(is_competitive_pair(60, 60));
        assert!(!is_competitive_pair(0, 0));
        // 较大者的百分之三十五为边界，含边界。
        assert!(is_competitive_pair(65, 100));
        assert!(!is_competitive_pair(64, 100));
        assert!(is_competitive_pair(100, 65), "the test is symmetric");
    }

    #[test]
    fn founding_is_easier_in_a_plague_year_and_harder_in_a_devout_world() {
        let calm = founding_chance_bp(false, false, 0);
        let ending = founding_chance_bp(true, false, 0);
        let starving = founding_chance_bp(false, true, 0);
        let both = founding_chance_bp(true, true, 0);
        assert_eq!(calm, BASE_FOUND_BP);
        assert!(ending > calm, "an ending teaching founds faster");
        assert!(starving > calm, "a famine founds faster");
        assert!(both > ending && both > starving, "both boosts stack");
        // 饱和：一个已充满信仰的世界创立得慢，但从不会完全停止创立。
        let saturated = founding_chance_bp(false, false, TOTAL_INFLUENCE_SATURATION * 2);
        assert!(saturated < calm);
        assert!(saturated >= MIN_FOUND_BP);
    }

    #[test]
    fn conversion_is_capped_and_scales_with_the_crowd() {
        let empty = conversion_chance_bp(false, false, 1);
        let crowded = conversion_chance_bp(false, false, 1_000);
        assert!(crowded > empty, "a crowd converts faster than a hermit");
        assert!(crowded <= MAX_CONVERT_BP, "the cap is honoured");
        assert!(conversion_chance_bp(true, true, 1_000) <= MAX_CONVERT_BP);
        assert!((1..=5).contains(&conversion_gain(0)));
        assert!((1..=5).contains(&conversion_gain(9_999)));
        assert_eq!(conversion_gain(0), 1, "a gain is never zero");
    }

    #[test]
    fn wisdom_follows_energy_and_stays_in_range() {
        assert_eq!(wisdom_of(0), 40);
        assert_eq!(wisdom_of(10_000), 100);
        assert_eq!(wisdom_of(-5), 40, "clamped");
        assert_eq!(wisdom_of(50_000), 100, "clamped");
        let mut previous = 0u8;
        for energy in (0..=10_000).step_by(500) {
            let wisdom = wisdom_of(energy);
            assert!(wisdom >= previous);
            previous = wisdom;
        }
        assert_eq!(
            wisdom_of(5_000),
            HIGH_PRESTIGE_WISDOM,
            "half vigour is exactly the prestige threshold"
        );
    }

    #[test]
    fn a_sect_payload_round_trips_and_refuses_an_impossible_influence() {
        let sect = Sect {
            sect_id: 7,
            founder: being(1),
            region: region(1),
            alignment: Alignment::Wicked,
            influence: 30,
            region_influence: 40,
            founded_day: 12,
        };
        let event = envelope(EVENT_KIND_SECT_FOUNDED, 1, sect.founder, sect.to_payload());
        assert_eq!(Sect::from_event(&event), Some(sect));
        assert!(sect.to_payload().len() <= MAX_SECT_PAYLOAD_LEN);

        let mut too_high = sect.to_payload();
        too_high[41] = MAX_INFLUENCE + 1;
        assert_eq!(
            Sect::from_event(&envelope(
                EVENT_KIND_SECT_FOUNDED,
                2,
                sect.founder,
                too_high
            )),
            None,
            "an out-of-range influence is refused, never clamped"
        );
        let mut wrong_alignment = sect.to_payload();
        wrong_alignment[40] = 9;
        assert_eq!(
            Sect::from_event(&envelope(
                EVENT_KIND_SECT_FOUNDED,
                3,
                sect.founder,
                wrong_alignment
            )),
            None
        );
        let mut short = sect.to_payload();
        short.pop();
        assert_eq!(
            Sect::from_event(&envelope(EVENT_KIND_SECT_FOUNDED, 4, sect.founder, short)),
            None,
            "a truncated payload is refused, never silently accepted"
        );
    }

    #[test]
    fn a_conflict_payload_round_trips_and_refuses_an_unnormalised_pair() {
        let conflict = Conflict {
            a: 1,
            b: 2,
            region: region(1),
            day: 30,
            year: 1,
        };
        let event = envelope(EVENT_KIND_CONFLICT, 1, region(1), conflict.to_payload());
        assert_eq!(Conflict::from_event(&event), Some(conflict));
        assert!(conflict.matches(2, 1, 1), "the match is order-insensitive");
        assert!(!conflict.matches(1, 2, 2), "but the year is not");

        let swapped = Conflict {
            a: 2,
            b: 1,
            ..conflict
        };
        assert_eq!(
            Conflict::from_event(&envelope(
                EVENT_KIND_CONFLICT,
                2,
                region(1),
                swapped.to_payload()
            )),
            None,
            "only the canonical ordering is a record, so one pair cannot have two"
        );
        let same = Conflict { b: 1, ..conflict };
        assert_eq!(
            Conflict::from_event(&envelope(
                EVENT_KIND_CONFLICT,
                3,
                region(1),
                same.to_payload()
            )),
            None,
            "a sect cannot conflict with itself"
        );
    }

    #[test]
    fn a_conversion_of_zero_or_over_the_cap_is_refused() {
        let conversion = Conversion {
            sect_id: 4,
            region: region(1),
            gain: 3,
            day: 9,
        };
        assert_eq!(
            Conversion::from_event(&envelope(
                EVENT_KIND_CONVERSION,
                1,
                region(1),
                conversion.to_payload()
            )),
            Some(conversion)
        );
        let mut zero = conversion.to_payload();
        zero[24] = 0;
        assert_eq!(
            Conversion::from_event(&envelope(EVENT_KIND_CONVERSION, 2, region(1), zero)),
            None,
            "a conversion of nothing is not a fact"
        );
        let mut over = conversion.to_payload();
        over[24] = MAX_INFLUENCE + 1;
        assert_eq!(
            Conversion::from_event(&envelope(EVENT_KIND_CONVERSION, 3, region(1), over)),
            None
        );
    }

    #[test]
    fn a_deification_and_a_dharma_turn_round_trip() {
        let deity = Deity {
            being: being(3),
            sect_id: 2,
            day: 40,
        };
        assert_eq!(
            Deity::from_event(&envelope(
                EVENT_KIND_DEITY_ASCENDED,
                1,
                being(3),
                deity.to_payload()
            )),
            Some(deity)
        );
        let shift = DharmaShift {
            phase: DharmaPhase::Declining,
            day: 700,
        };
        assert_eq!(
            DharmaShift::from_event(&envelope(
                EVENT_KIND_DHARMA,
                2,
                being(3),
                shift.to_payload()
            )),
            Some(shift)
        );
        let mut bad = shift.to_payload();
        bad[0] = 9;
        assert_eq!(
            DharmaShift::from_event(&envelope(EVENT_KIND_DHARMA, 3, being(3), bad)),
            None
        );
    }

    #[test]
    fn a_sect_identifier_is_stable_and_region_specific() {
        assert_eq!(sect_id_for(10, region(1)), sect_id_for(10, region(1)));
        assert_ne!(sect_id_for(10, region(1)), sect_id_for(11, region(1)));
        assert_ne!(sect_id_for(10, region(1)), sect_id_for(10, region(2)));
    }

    fn ledger_of(facts: &[EventEnvelope]) -> ReligionLedger {
        let mut ledger = ReligionLedger::default();
        for event in facts {
            if let Some(sect) = Sect::from_event(event) {
                ledger.sects.insert(sect.sect_id, sect);
            } else if let Some(conversion) = Conversion::from_event(event) {
                ledger.conversions.push(conversion);
            } else if let Some(conflict) = Conflict::from_event(event) {
                ledger.conflicts.push(conflict);
            } else if let Some(shift) = DharmaShift::from_event(event) {
                ledger.dharma = Some(shift);
            }
        }
        ledger
    }

    #[test]
    fn a_sect_grows_with_conversions_decays_with_age_and_saturates() {
        let sect = Sect {
            sect_id: 1,
            founder: being(1),
            region: region(1),
            alignment: Alignment::Righteous,
            influence: 30,
            region_influence: 35,
            founded_day: 0,
        };
        let mut facts = vec![envelope(
            EVENT_KIND_SECT_FOUNDED,
            1,
            sect.founder,
            sect.to_payload(),
        )];
        for (index, day) in [0u32, 360, 720].into_iter().enumerate() {
            let conversion = Conversion {
                sect_id: 1,
                region: region(1),
                gain: 5,
                day,
            };
            facts.push(envelope(
                EVENT_KIND_CONVERSION,
                u32::try_from(index + 2).unwrap(),
                region(1),
                conversion.to_payload(),
            ));
        }
        let ledger = ledger_of(&facts);
        assert_eq!(
            ledger.influence_at(1, 360, 0),
            32,
            "at its founding the sect has its founding influence plus half of the same-day conversion"
        );
        assert_eq!(
            ledger.influence_at(1, 360, 360),
            32,
            "two conversions of five add two world-wide each, and the first year of decay takes two"
        );
        assert_eq!(
            ledger.region_influence_at(1, region(1), 360, 720),
            46,
            "the region holds its founding thirty-five plus three conversions of five minus four points of decay"
        );
        assert!(
            ledger.influence_at(1, 360, 100 * 360) < ledger.influence_at(1, 360, 720),
            "with no new conversions the sect fades"
        );
        assert!(ledger.influence_at(1, 360, 0) <= 100);
        // 饱和的教派停在上限，而不是溢出。
        let mut saturated = ledger.clone();
        for _ in 0..40 {
            saturated.conversions.push(Conversion {
                sect_id: 1,
                region: region(1),
                gain: 100,
                day: 0,
            });
        }
        assert_eq!(
            saturated.influence_at(1, 360, 0),
            i64::from(MAX_INFLUENCE),
            "influence saturates at the cap"
        );
        // 信仰查询读的是区域，而不是全世界。
        let belief = ledger.belief_in(region(1), 360, 720);
        assert_eq!(belief, vec![(1, 46)]);
        assert!(ledger.belief_in(region(2), 360, 720).is_empty());
    }

    #[test]
    fn a_conflict_is_remembered_for_its_year_only() {
        let conflict = Conflict {
            a: 1,
            b: 2,
            region: region(1),
            day: 5,
            year: 3,
        };
        let ledger = ledger_of(&[envelope(
            EVENT_KIND_CONFLICT,
            1,
            region(1),
            conflict.to_payload(),
        )]);
        assert!(ledger.conflicted(1, 2, 3));
        assert!(
            ledger.conflicted(2, 1, 3),
            "either argument order asks the same question"
        );
        assert!(
            !ledger.conflicted(1, 2, 4),
            "a new year may narrate the same rivalry again"
        );
        assert!(!ledger.conflicted(1, 3, 3));
        assert_eq!(ledger.conflicts_in(3), vec![conflict]);
        assert!(ledger.conflicts_in(4).is_empty());
    }

    #[test]
    fn the_dharma_phase_folds_and_defaults_to_flourishing() {
        let mut ledger = ReligionLedger::default();
        assert_eq!(ledger.phase(), DharmaPhase::Flourishing);
        let shift = DharmaShift {
            phase: DharmaPhase::Declining,
            day: 5,
        };
        ledger.dharma = Some(shift);
        assert_eq!(ledger.phase(), DharmaPhase::Declining);
    }

    /// 一个只有一个区域、一座城镇、一个存活存有站在其中的世界：即
    /// `founding_candidates` 能给出候选的最小状态。
    fn world_with_one_crowded_region() -> WorldState {
        use crate::state::{Being, Location, Physical, Region};
        use world_domain::{BasisPoints, Grams};

        let mut state = WorldState::default();
        let region_id = region(1);
        let place_id = EntityId::from_parts(EntityKind::Location, 1).expect("test place");
        let being_id = being(1);
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: BTreeMap::from([(
                region_id,
                Region {
                    id: region_id,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(1_000_000),
                    x: 0,
                    y: 0,
                },
            )]),
            locations: BTreeMap::from([(
                place_id,
                Location {
                    id: place_id,
                    region: region_id,
                    name: "town".to_owned(),
                    food_stock: Grams::new(1_000),
                    food_capacity: Grams::new(1_000_000),
                    regen_per_tick: Grams::ZERO,
                },
            )]),
            cities: std::collections::BTreeMap::new(),
        };
        state.society.beings.insert(
            being_id,
            Being {
                id: being_id,
                name: "founder".to_owned(),
                location: place_id,
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
        state
    }

    /// 上限是在给出答案处强制的，而不只是在日志被读回时强制。
    ///
    /// 集成测试驱动真实 tick 并断言该映射从不突破上限；
    /// 创立是一次低概率掷点，所以十二年的运行从不到达天花板，
    /// 即便把天花板放宽四倍，那条断言依然是绿的。本测试钉住
    /// 查询本身：满额神系不提供任何候选，而比上限低一位时
    /// 恰好提供那个拥挤的区域。
    #[test]
    fn the_sect_ceiling_is_enforced_at_the_candidate_query() {
        let state = world_with_one_crowded_region();
        let mut ledger = ReligionLedger::default();
        for sect_id in 1..=u64::try_from(MAX_SECTS).expect("a small cap") {
            ledger.sects.insert(
                sect_id,
                Sect {
                    sect_id,
                    founder: being(100 + u128::from(sect_id)),
                    region: region(1),
                    alignment: Alignment::Righteous,
                    influence: 30,
                    region_influence: 30,
                    founded_day: 0,
                },
            );
        }
        assert_eq!(ledger.sects.len(), MAX_SECTS);
        assert!(
            founding_candidates(&state, &ledger).is_empty(),
            "a world already holding {MAX_SECTS} sects must not found another"
        );
        assert_eq!(crowd_in(&state, region(1)), 1, "the region is not empty");
        ledger.sects.remove(&1);
        assert_eq!(
            founding_candidates(&state, &ledger).len(),
            1,
            "one seat below the cap, the crowded region is a candidate"
        );
    }
}
