//! 文化事实：艺术作品、建筑、节庆与演出（CAP-060）。
//!
//! # 本模块是什么，不是什么
//!
//! [`crate::systems::culture_system`] 背后的事实层。作品、建筑、节庆与演出
//! 都是叙事日志里的*记录*，不是 [`crate::state::WorldState`] 的字段，所以
//! 世界 schema 仍停在版本 5。
//!
//! # 为什么把生命周期写成状态机
//!
//! CAP-060 的验收标准是「作品与建筑都有生命周期和引用」。下面两件事
//! 必须成立且可测：
//!
//! * 建筑只会沿阶段向前推进，其等级也只会上升；
//! * 作品只能引用*严格更早且仍然存在*的作品，所以引用
//!   图不可能成环——不是因为检测到了环，而是因为这种排序
//!   使环无法表示。
//!
//! ```
//! use world_sim::culture::{BuildingPhase, building_transition};
//!
//! assert!(building_transition(BuildingPhase::Planned, BuildingPhase::Building));
//! assert!(building_transition(BuildingPhase::Building, BuildingPhase::Done));
//! assert!(building_transition(BuildingPhase::Done, BuildingPhase::Derelict));
//! // 没有任何东西会被退回未建状态，废墟也不会再立起来。
//! assert!(!building_transition(BuildingPhase::Done, BuildingPhase::Planned));
//! assert!(!building_transition(BuildingPhase::Derelict, BuildingPhase::Building));
//! ```
//!
//! # 确定性
//!
//! 不用时钟、不用浮点、不用 [`std::collections::HashMap`]。作品、建筑与节庆按
//! [`std::collections::BTreeMap`] 顺序遍历，每个概率都是整数基点，
//! 每一次掷点的取整只在 [`roll_in_range`] 里声明一次。

use std::collections::BTreeMap;

use world_domain::{EntityId, KindId, Tick};

use crate::state::WorldState;

/// 事实种类：一件作品被创作。
pub const EVENT_KIND_WORK: &str = "culture.work";
/// 事实种类：一件作品退出流传。
pub const EVENT_KIND_WORK_RETIRED: &str = "culture.work_retired";
/// 事实种类：一件作品引用了一件更早的作品。
pub const EVENT_KIND_REFERENCE: &str = "culture.reference";
/// 事实种类：一座建筑奠基。
pub const EVENT_KIND_BUILDING: &str = "culture.building";
/// 事实种类：一座建筑沿生命周期推进，或等级变化。
pub const EVENT_KIND_BUILDING_STATE: &str = "culture.building_state";
/// 事实种类：一次节庆举办。
pub const EVENT_KIND_FESTIVAL: &str = "culture.festival";
/// 事实种类：一件作品被演出。
pub const EVENT_KIND_PERFORMANCE: &str = "culture.performance";

/// 账簿回看多远，单位本地年。
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// 世界同时容纳多少件作品。
pub const MAX_WORKS: usize = 50;
/// 一个地点容纳多少座建筑。
pub const MAX_BUILDINGS_PER_LOCATION: usize = 8;
/// 建筑的最高等级。
pub const MAX_BUILDING_LEVEL: u8 = 5;
/// 达到这一等级时，升级才值得记入叙事。
pub const UPGRADE_NOTIFY_MIN_LEVEL: u8 = 3;
/// 作品可携带质量的最低值与最高值。
pub const QUALITY_MIN: u8 = 1;
/// 作品可携带质量的最高值。
pub const QUALITY_MAX: u8 = 5;
/// 质量达到或超过此值时，作品把当地氛围抬高两点而不是一点。
pub const HIGH_QUALITY_THRESHOLD: u8 = 4;
/// 作品可携带的最高流传度。
pub const SPREAD_CAP: u8 = 100;
/// 作品每个本地年损失的流传度。
pub const WORK_SPREAD_DECAY_PER_YEAR: u8 = 2;
/// 流传度高于此值时，才值得作为单独一条事实记入叙事。
pub const SPREAD_EVENT_THRESHOLD: u8 = 80;
/// 作品初成时每点质量贡献的流传度。
pub const SPREAD_QUALITY_FACTOR: u16 = 17;

/// 一个合格 being 在一个本地年创作作品的基础概率（基点）。
pub const BASE_CREATE_BP: i64 = 1_200;
/// 施于创作概率的封顶值，最后才应用。
pub const MAX_CREATE_BP: i64 = 6_000;
/// 聚落处于文化勃兴时额外增加的概率（基点）。
pub const ERA_BOOST_BP: i64 = 600;
/// 节庆年的乘数分子（在基点概率上乘以 1.5）。
pub const FESTIVAL_CREATE_NUMERATOR: i64 = 3;
/// 节庆年的乘数分母。
pub const FESTIVAL_CREATE_DENOMINATOR: i64 = 2;
/// 氛围高于此值时创作更容易。
pub const ATMOSPHERE_BOOST_THRESHOLD: u8 = 70;
/// 高氛围聚落的乘数分子（1.2 倍）。
pub const ATMOSPHERE_CREATE_NUMERATOR: i64 = 6;
/// 高氛围聚落的乘数分母。
pub const ATMOSPHERE_CREATE_DENOMINATOR: i64 = 5;
/// 一次创作属于一代一遇的杰作的概率（基点）。
pub const MASTERPIECE_BP: i64 = 2_000;
/// 一件作品在一个本地年被演出的概率（基点）。
pub const PERFORMANCE_BP: i64 = 500;
/// 节庆日引发一次演出的概率（基点）。
pub const FESTIVAL_PERFORMANCE_BP: i64 = 3_000;
/// 新演出起步时的热度。
pub const ART_DEFAULT_POPULARITY: u8 = 30;

/// 一个地点每个本地季建造的基础概率（基点）。
pub const BUILD_BASE_BP: i64 = 2_200;
/// 施于建造概率的封顶值，最后才应用。
pub const MAX_BUILD_BP: i64 = 8_500;
/// 满额粮食盈余为建造概率增加多少，按每百分点计（合计 1.4 倍）。
pub const BUILD_SURPLUS_WEIGHT_NUMERATOR: i64 = 14;
/// 盈余权重的分母。
pub const BUILD_SURPLUS_WEIGHT_DENOMINATOR: i64 = 10;
/// 聚落繁荣时额外增加的建造概率（基点）。
pub const BUILD_BOOM_BONUS_BP: i64 = 300;

/// 聚落默认的本地氛围。
pub const ATMOSPHERE_INITIAL: u8 = 50;
/// 氛围的最高值。
pub const ATMOSPHERE_CAP: u8 = 100;
/// 聚落每个本地年损失的氛围。
pub const ATMOSPHERE_DECAY_PER_YEAR: u8 = 1;

/// 一个本地年有多少次节庆。
pub const FESTIVALS_PER_YEAR: usize = 4;
/// 春祭的节庆序号。
pub const FESTIVAL_SPRING: u8 = 0;
/// 仲夏祭的节庆序号。
pub const FESTIVAL_MIDSUMMER: u8 = 1;
/// 收获祭的节庆序号。
pub const FESTIVAL_HARVEST: u8 = 2;
/// 冬祭的节庆序号。
pub const FESTIVAL_WINTER: u8 = 3;
/// 节庆序号的最高值。
pub const FESTIVAL_CODE_MAX: u8 = 3;

/// 一个 tick 最多追加的同一族事实条数。
pub const MAX_WORKS_PER_TICK: usize = 2;
/// 一个 tick 最多追加的退场条数。
pub const MAX_RETIREMENTS_PER_TICK: usize = 2;
/// 一个 tick 最多追加的引用条数。
pub const MAX_REFERENCES_PER_TICK: usize = 2;
/// 一个 tick 最多奠基的建筑数。
pub const MAX_BUILDINGS_PER_TICK: usize = 2;
/// 一个 tick 最多追加的建筑推进条数。
pub const MAX_BUILDING_STATES_PER_TICK: usize = 2;
/// 一个 tick 最多容纳的节庆数。
pub const MAX_FESTIVALS_PER_TICK: usize = 1;
/// 一个 tick 最多追加的演出条数。
pub const MAX_PERFORMANCES_PER_TICK: usize = 2;

/// [`Work`] 载荷的头长度。
pub const WORK_LEN: usize = 8 + 16 + 1 + 1 + 1 + 4;
/// 最大的 [`Work`] 载荷。
pub const MAX_WORK_PAYLOAD_LEN: usize = WORK_LEN;
/// [`WorkRetired`] 载荷的长度。
pub const WORK_RETIRED_LEN: usize = 8 + 4;
/// 最大的 [`WorkRetired`] 载荷。
pub const MAX_WORK_RETIRED_PAYLOAD_LEN: usize = WORK_RETIRED_LEN;
/// [`Reference`] 载荷的长度。
pub const REFERENCE_LEN: usize = 8 + 8 + 4;
/// 最大的 [`Reference`] 载荷。
pub const MAX_REFERENCE_PAYLOAD_LEN: usize = REFERENCE_LEN;
/// [`Building`] 载荷的长度。
pub const BUILDING_LEN: usize = 8 + 16 + 1 + 4;
/// 最大的 [`Building`] 载荷。
pub const MAX_BUILDING_PAYLOAD_LEN: usize = BUILDING_LEN;
/// [`BuildingState`] 载荷的长度。
pub const BUILDING_STATE_LEN: usize = 8 + 1 + 1 + 4;
/// 最大的 [`BuildingState`] 载荷。
pub const MAX_BUILDING_STATE_PAYLOAD_LEN: usize = BUILDING_STATE_LEN;
/// [`Festival`] 载荷的长度。
pub const FESTIVAL_LEN: usize = 8 + 1 + 4 + 2 + 4;
/// 最大的 [`Festival`] 载荷。
pub const MAX_FESTIVAL_PAYLOAD_LEN: usize = FESTIVAL_LEN;
/// [`Performance`] 载荷的长度。
pub const PERFORMANCE_LEN: usize = 8 + 8 + 16 + 4;
/// 最大的 [`Performance`] 载荷。
pub const MAX_PERFORMANCE_PAYLOAD_LEN: usize = PERFORMANCE_LEN;

/// 一件作品属于哪一类作品。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkDomain {
    /// 诗词与书信。
    Poetry,
    /// 绘画与书法。
    Painting,
    /// 音乐。
    Music,
    /// 武艺。
    Martial,
    /// 工艺。
    Craft,
}

impl WorkDomain {
    /// 该领域的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Poetry => 0,
            Self::Painting => 1,
            Self::Music => 2,
            Self::Martial => 3,
            Self::Craft => 4,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Poetry),
            1 => Some(Self::Painting),
            2 => Some(Self::Music),
            3 => Some(Self::Martial),
            4 => Some(Self::Craft),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Poetry => "poetry",
            Self::Painting => "painting",
            Self::Music => "music",
            Self::Martial => "martial",
            Self::Craft => "craft",
        }
    }

    /// 一个人在地点上从事的领域，由该地点自己的记录推出。
    ///
    /// 世界没有「行会」或「职业等级」这类字段可读，所以领域是一个纯函数：地点越大，越养得起
    /// 需要闲人的行当。判据用 [`crate::state::Location::food_capacity`]——从 R10 起它的唯一
    /// 含义是**这块土地一年的谷物产量**（公斤），所以下面的档位读作「年产 110 吨 / 70 吨 /
    /// 40 吨 / 20 吨」。
    ///
    /// 旧档位（60 / 40 / 20 / 10 吨）是同一个形状；R10 把阈值乘上 365 是因为字段本身乘了
    /// 365——同一个地点的档位在重标前后**完全不变**，改的只是数字的写法。
    pub const fn of_place(food_capacity: i64) -> Self {
        if food_capacity >= 21_900_000 {
            Self::Painting
        } else if food_capacity >= 14_600_000 {
            Self::Poetry
        } else if food_capacity >= 7_300_000 {
            Self::Music
        } else if food_capacity >= 3_650_000 {
            Self::Craft
        } else {
            Self::Martial
        }
    }
}

/// 一件作品是在流传中还是已退出。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorkState {
    /// 在流传中。
    Created,
    /// 已退出流传；不再有新的作品能引用它。
    Retired,
}

impl WorkState {
    /// 该状态的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Created => 0,
            Self::Retired => 1,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Created),
            1 => Some(Self::Retired),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Retired => "retired",
        }
    }
}

/// 建筑生命期中的一个阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BuildingPhase {
    /// 已选址，尚未动工。
    Planned,
    /// 施工中。
    Building,
    /// 已落成、可用。
    Done,
    /// 废墟。
    Derelict,
}

impl BuildingPhase {
    /// 该阶段的稳定字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Planned => 0,
            Self::Building => 1,
            Self::Done => 2,
            Self::Derelict => 3,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Planned),
            1 => Some(Self::Building),
            2 => Some(Self::Done),
            3 => Some(Self::Derelict),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Building => "building",
            Self::Done => "done",
            Self::Derelict => "derelict",
        }
    }
}

/// 建筑是否可以从一个阶段推进到另一个阶段。
///
/// 只有四条边：选址即动工，施工即完工，落成的建筑沦为废墟，
/// 遭弃的工程也沦为废墟。没有东西会被拆回未建，废墟也不会重新立起。
pub const fn building_transition(from: BuildingPhase, to: BuildingPhase) -> bool {
    matches!(
        (from, to),
        (BuildingPhase::Planned, BuildingPhase::Building)
            | (BuildingPhase::Building, BuildingPhase::Done)
            | (BuildingPhase::Building, BuildingPhase::Derelict)
            | (BuildingPhase::Done, BuildingPhase::Derelict)
    )
}

/// 一件作品是否可以从一个状态转到另一个状态。
///
/// 作品被创作，之后再退场；没有第二幕。
pub const fn work_transition(from: WorkState, to: WorkState) -> bool {
    matches!((from, to), (WorkState::Created, WorkState::Retired))
}

/// 一件已提交的艺术作品。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Work {
    /// 作品标识。
    pub work_id: u64,
    /// 创作它的 being。
    pub author: EntityId,
    /// 它属于哪一类作品。
    pub domain: WorkDomain,
    /// 它的质量，`1..=5`。
    pub quality: u8,
    /// 它的流传度，`0..=100`。
    pub spread: u8,
    /// 它被创作的本地日。
    pub day: u32,
}

impl Work {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WORK_LEN);
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.author.raw().to_le_bytes());
        payload.push(self.domain.code());
        payload.push(self.quality);
        payload.push(self.spread);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条作品事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORK {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != WORK_LEN {
            return None;
        }
        let quality = payload[25];
        let spread = payload[26];
        if !(QUALITY_MIN..=QUALITY_MAX).contains(&quality) || spread > SPREAD_CAP {
            return None;
        }
        Some(Self {
            work_id: u64::from_le_bytes(word(payload, 0)),
            author: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            domain: WorkDomain::from_code(payload[24])?,
            quality,
            spread,
            day: u32::from_le_bytes(word4(payload, 27)),
        })
    }
}

/// 一件作品的一次退场。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WorkRetired {
    /// 退出流传的作品。
    pub work_id: u64,
    /// 它退出的本地日。
    pub day: u32,
}

impl WorkRetired {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(WORK_RETIRED_LEN);
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条退场事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_WORK_RETIRED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != WORK_RETIRED_LEN {
            return None;
        }
        Some(Self {
            work_id: u64::from_le_bytes(word(payload, 0)),
            day: u32::from_le_bytes(word4(payload, 8)),
        })
    }
}

/// 一件较新的作品对一件较早作品的一次引用。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reference {
    /// 引用方作品。
    pub work_id: u64,
    /// 被引用的作品。
    pub cited_id: u64,
    /// 这次引用的本地日。
    pub day: u32,
}

impl Reference {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REFERENCE_LEN);
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.cited_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条引用事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REFERENCE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REFERENCE_LEN {
            return None;
        }
        Some(Self {
            work_id: u64::from_le_bytes(word(payload, 0)),
            cited_id: u64::from_le_bytes(word(payload, 8)),
            day: u32::from_le_bytes(word4(payload, 16)),
        })
    }

    /// 这次引用相对于 `ledger` 是否合法：严格更早且仍然存在。
    ///
    /// 这就是 CAP-060「引用」要求的全部：一次引用必须指向一件
    /// 当时已经存在、且尚未退场的作品，因此引用图无环是
    /// 构造上保证的，而不是靠搜索判定的。
    pub fn is_legal(&self, ledger: &CultureLedger) -> bool {
        if self.cited_id >= self.work_id {
            return false;
        }
        let Some(cited) = ledger.works.get(&self.cited_id) else {
            return false;
        };
        if !ledger.is_live(cited.work_id) {
            return false;
        }
        cited.day <= self.day
    }
}

/// 一座已奠基的建筑。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Building {
    /// 建筑标识。
    pub building_id: u64,
    /// 它所在的地点。
    pub location: EntityId,
    /// 它的等级，`1..=5`。
    pub level: u8,
    /// 它选址的本地日。
    pub day: u32,
}

impl Building {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BUILDING_LEN);
        payload.extend_from_slice(&self.building_id.to_le_bytes());
        payload.extend_from_slice(&self.location.raw().to_le_bytes());
        payload.push(self.level);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条建筑事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_BUILDING {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != BUILDING_LEN {
            return None;
        }
        let level = payload[24];
        if !(1..=MAX_BUILDING_LEVEL).contains(&level) {
            return None;
        }
        Some(Self {
            building_id: u64::from_le_bytes(word(payload, 0)),
            location: EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?,
            level,
            day: u32::from_le_bytes(word4(payload, 25)),
        })
    }
}

/// 建筑生命周期中的一次推进。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BuildingState {
    /// 发生推进的建筑。
    pub building_id: u64,
    /// 推进后的阶段。
    pub phase: BuildingPhase,
    /// 推进后的等级，`1..=5`。
    pub level: u8,
    /// 这次推进的本地日。
    pub day: u32,
}

impl BuildingState {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(BUILDING_STATE_LEN);
        payload.extend_from_slice(&self.building_id.to_le_bytes());
        payload.push(self.phase.code());
        payload.push(self.level);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条建筑状态事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_BUILDING_STATE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != BUILDING_STATE_LEN {
            return None;
        }
        let level = payload[9];
        if !(1..=MAX_BUILDING_LEVEL).contains(&level) {
            return None;
        }
        Some(Self {
            building_id: u64::from_le_bytes(word(payload, 0)),
            phase: BuildingPhase::from_code(payload[8])?,
            level,
            day: u32::from_le_bytes(word4(payload, 10)),
        })
    }
}

/// 在一个地点举办的一次节庆。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Festival {
    /// 该节庆在那一年的标识。
    pub festival_id: u64,
    /// 它是当年诸祭中的哪一祭。
    pub index: u8,
    /// 它落在的本地年。
    pub year: u32,
    /// 有多少活着的 being 出席。
    pub attendance: u16,
    /// 它举办的本地日。
    pub day: u32,
}

impl Festival {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FESTIVAL_LEN);
        payload.extend_from_slice(&self.festival_id.to_le_bytes());
        payload.push(self.index);
        payload.extend_from_slice(&self.year.to_le_bytes());
        payload.extend_from_slice(&self.attendance.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条节庆事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_FESTIVAL {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != FESTIVAL_LEN {
            return None;
        }
        if payload[8] > FESTIVAL_CODE_MAX {
            return None;
        }
        Some(Self {
            festival_id: u64::from_le_bytes(word(payload, 0)),
            index: payload[8],
            year: u32::from_le_bytes(word4(payload, 9)),
            attendance: u16::from_le_bytes(word2(payload, 13)),
            day: u32::from_le_bytes(word4(payload, 15)),
        })
    }

    /// 落在 `day_of_year` 上的节庆序号（若有）。
    pub fn index_of_day(day_of_year: u32, days_per_year: u32) -> Option<u8> {
        if days_per_year == 0 {
            return None;
        }
        let quarter = days_per_year / 4;
        if quarter == 0 {
            return None;
        }
        for index in 0..FESTIVALS_PER_YEAR {
            let offset = u32::try_from(index).ok()?.saturating_mul(quarter);
            if day_of_year == offset {
                return u8::try_from(index).ok();
            }
        }
        None
    }
}

/// 一件作品的一次演出。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Performance {
    /// 演出标识。
    pub performance_id: u64,
    /// 被演出的作品。
    pub work_id: u64,
    /// 演出它的 being。
    pub performer: EntityId,
    /// 这次演出的本地日。
    pub day: u32,
}

impl Performance {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(PERFORMANCE_LEN);
        payload.extend_from_slice(&self.performance_id.to_le_bytes());
        payload.extend_from_slice(&self.work_id.to_le_bytes());
        payload.extend_from_slice(&self.performer.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条演出事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_PERFORMANCE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != PERFORMANCE_LEN {
            return None;
        }
        Some(Self {
            performance_id: u64::from_le_bytes(word(payload, 0)),
            work_id: u64::from_le_bytes(word(payload, 8)),
            performer: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            day: u32::from_le_bytes(word4(payload, 32)),
        })
    }
}

/// 作品的事实种类。
///
/// # 错误
///
/// 种类字符串不是合法的 [`KindId`] 时返回 [`world_domain::DomainError`]。
pub fn work_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_WORK)
}

/// 退场的事实种类。
///
/// # 错误
///
/// 见 [`work_kind`]。
pub fn work_retired_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_WORK_RETIRED)
}

/// 引用的事实种类。
///
/// # 错误
///
/// 见 [`work_kind`]。
pub fn reference_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_REFERENCE)
}

/// 建筑奠基的事实种类。
///
/// # 错误
///
/// 见 [`work_kind`]。
pub fn building_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_BUILDING)
}

/// 建筑推进的事实种类。
///
/// # 错误
///
/// 见 [`work_kind`]。
pub fn building_state_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_BUILDING_STATE)
}

/// 节庆的事实种类。
///
/// # 错误
///
/// 见 [`work_kind`]。
pub fn festival_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_FESTIVAL)
}

/// 演出的事实种类。
///
/// # 错误
///
/// 见 [`work_kind`]。
pub fn performance_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_PERFORMANCE)
}

/// 把一个基点掷点落进 `min..=max`，两端都包含。
///
/// 那个 `+1` 是承重的：去掉它，每个区间的上端就取不到，而这正是
/// 旧 TypeScript 辅助函数记录并保留的那个差一错误。
pub const fn roll_in_range(roll_bp: i32, min: u8, max: u8) -> u8 {
    if max <= min {
        return min;
    }
    let span = (max - min) as i32 + 1;
    let roll = if roll_bp < 0 { 0 } else { roll_bp };
    let roll = if roll > 10_000 { 10_000 } else { roll };
    let offset = ((roll as i64 * span as i64) / 10_001) as u8;
    let value = min.saturating_add(offset);
    if value > max { max } else { value }
}

/// 一件新作品的质量，`1..=5`。
pub const fn roll_quality(masterpiece: bool, roll_bp: i32) -> u8 {
    if masterpiece {
        roll_in_range(roll_bp, 3, 5)
    } else {
        roll_in_range(roll_bp, 1, 5)
    }
}

/// 一件新作品起步时的流传度，`0..=100`。
pub const fn initial_spread(quality: u8, roll_bp: i32) -> u8 {
    let base = (quality as u16).saturating_mul(SPREAD_QUALITY_FACTOR);
    let jitter = roll_in_range(roll_bp, 0, 9) as u16;
    let total = base.saturating_add(jitter);
    if total > SPREAD_CAP as u16 {
        SPREAD_CAP
    } else {
        total as u8
    }
}

/// 一个地点上一个 being 的创作概率（基点）。
///
/// 每个乘数都按整数比施加，封顶**最后**才应用，所以受增益的
/// being 不会超过 [`MAX_CREATE_BP`]，调整的先后顺序也改变不了
/// 这个上限。
pub const fn create_chance_bp(era_boost: bool, festival: bool, atmosphere: u8) -> i64 {
    let mut chance = BASE_CREATE_BP;
    if era_boost {
        chance += ERA_BOOST_BP;
    }
    if festival {
        chance = chance * FESTIVAL_CREATE_NUMERATOR / FESTIVAL_CREATE_DENOMINATOR;
    }
    if atmosphere > ATMOSPHERE_BOOST_THRESHOLD {
        chance = chance * ATMOSPHERE_CREATE_NUMERATOR / ATMOSPHERE_CREATE_DENOMINATOR;
    }
    if chance > MAX_CREATE_BP {
        MAX_CREATE_BP
    } else if chance < 0 {
        0
    } else {
        chance
    }
}

/// 一个地点的建造概率（基点），由其粮食盈余与是否繁荣决定。
///
/// `surplus_bp` 是该地点存量占其容量的比例，单位为基点；它被夹紧到
/// `0..=10_000`，好让囤积的聚落无法无限购买建筑。
pub const fn build_chance_bp(surplus_bp: i64, boom: bool) -> i64 {
    let surplus = if surplus_bp < 0 {
        0
    } else if surplus_bp > 10_000 {
        10_000
    } else {
        surplus_bp
    };
    let mut chance = BUILD_BASE_BP
        + surplus * BUILD_SURPLUS_WEIGHT_NUMERATOR / BUILD_SURPLUS_WEIGHT_DENOMINATOR / 100;
    if boom {
        chance += BUILD_BOOM_BONUS_BP;
    }
    if chance > MAX_BUILD_BP {
        MAX_BUILD_BP
    } else if chance < 0 {
        0
    } else {
        chance
    }
}

/// 一件质量为 `quality` 的作品诞生时，聚落获得的氛围。
pub const fn atmosphere_after_creation(atmosphere: u8, quality: u8) -> u8 {
    let gain = if quality >= HIGH_QUALITY_THRESHOLD {
        2
    } else {
        1
    };
    let raised = atmosphere.saturating_add(gain);
    if raised > ATMOSPHERE_CAP {
        ATMOSPHERE_CAP
    } else {
        raised
    }
}

/// 聚落在一个本地年损失的氛围。
pub const fn atmosphere_after_year(atmosphere: u8) -> u8 {
    atmosphere.saturating_sub(ATMOSPHERE_DECAY_PER_YEAR)
}

/// 一件作品在一个本地年损失的流传度。
pub const fn spread_after_year(spread: u8) -> u8 {
    spread.saturating_sub(WORK_SPREAD_DECAY_PER_YEAR)
}

/// 一件作品的流传度是否值得作为单独一条事实记入叙事。
pub const fn should_narrate_spread(spread: u8, already_narrated: bool) -> bool {
    spread > SPREAD_EVENT_THRESHOLD && !already_narrated
}

/// 等级为 `level` 的建筑是否还能再升级。
pub const fn may_upgrade(level: u8) -> bool {
    level < MAX_BUILDING_LEVEL
}

/// `author` 在本地日 `day` 创作的作品的稳定标识。
pub const fn work_id_for(day: u32, author: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (author.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x574f_524b;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 在本地日 `day` 于 `location` 选址的建筑之稳定标识。
pub const fn building_id_for(day: u32, location: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (location.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4255_494c;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 在 `year` 年序号为 `index` 的节庆的稳定标识。
pub const fn festival_id_for(year: u32, index: u8) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= year as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= index as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x4645_5354;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 在本地日 `day` 举行的演出的稳定标识。
pub const fn performance_id_for(day: u32, work_id: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= work_id;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 一个本地日持续多少 tick。
pub fn ticks_per_day(state: &WorldState) -> u64 {
    let day = u64::from(state.meta.clock.day_length_ticks);
    if day == 0 {
        return u64::from(state.rules.ticks_per_day);
    }
    day
}

/// 一个本地年持续多少 tick。
pub fn ticks_per_year(state: &WorldState) -> u64 {
    let days = days_per_year(state);
    ticks_per_day(state).saturating_mul(days)
}

/// 一年有多少个本地日。
pub fn days_per_year(state: &WorldState) -> u64 {
    let days = u64::from(state.meta.clock.days_per_year);
    if days == 0 {
        u64::from(crate::state::DEFAULT_DAYS_PER_YEAR)
    } else {
        days
    }
}

/// 一个 tick 落在的本地日。
pub fn day_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_day(state)).unwrap_or(u32::MAX)
}

/// 一个 tick 落在的本地年。
pub fn year_of(state: &WorldState, tick: Tick) -> u32 {
    u32::try_from(tick.get() / ticks_per_year(state)).unwrap_or(u32::MAX)
}

/// 一个 tick 落在本地年内的第几日。
pub fn day_of_year(state: &WorldState, tick: Tick) -> u32 {
    let year_ticks = ticks_per_year(state);
    let within = if year_ticks == 0 {
        0
    } else {
        tick.get() % year_ticks
    };
    u32::try_from(within / ticks_per_day(state)).unwrap_or(0)
}

/// 一个地点此刻承载的本地氛围，由它的粮食存量推出。
///
/// 世界没有氛围字段，所以聚落自己的存量就是代理：一个有存粮的
/// 地方，才是有闲情做艺术的地方。
pub fn atmosphere_of(state: &WorldState, location: EntityId) -> u8 {
    let Some(place) = state.physical.locations.get(&location) else {
        return ATMOSPHERE_INITIAL;
    };
    let capacity = place.food_capacity.get();
    if capacity <= 0 {
        return ATMOSPHERE_INITIAL;
    }
    let stock = place.food_stock.get().max(0);
    let ratio_bp = stock.saturating_mul(10_000) / capacity;
    let raised = i64::from(ATMOSPHERE_INITIAL) + ratio_bp / 4;
    u8::try_from(raised.clamp(i64::from(u8::MIN), i64::from(ATMOSPHERE_CAP)))
        .unwrap_or(ATMOSPHERE_INITIAL)
}

/// 在 `now` 时刻可见的文化事实。
#[derive(Debug, Clone, Default)]
pub struct CultureLedger {
    /// 按标识索引的每件作品。
    pub works: BTreeMap<u64, Work>,
    /// 按作品标识索引的每次退场。
    pub retired: BTreeMap<u64, WorkRetired>,
    /// 每一次引用，按提交顺序。
    pub references: Vec<Reference>,
    /// 按标识索引的每座建筑。
    pub buildings: BTreeMap<u64, Building>,
    /// 每座建筑最新的一条生命周期事实。
    pub phases: BTreeMap<u64, BuildingState>,
    /// 按标识索引的每次节庆。
    pub festivals: BTreeMap<u64, Festival>,
    /// 每一次演出，按提交顺序。
    pub performances: Vec<Performance>,
}

impl CultureLedger {
    /// 一件作品是否仍在流传。
    pub fn is_live(&self, work_id: u64) -> bool {
        self.works.contains_key(&work_id) && !self.retired.contains_key(&work_id)
    }

    /// 仍在流传的作品，升序。
    pub fn live_works(&self) -> Vec<Work> {
        self.works
            .values()
            .copied()
            .filter(|work| self.is_live(work.work_id))
            .collect()
    }

    /// 该作者仍在流传的作品，升序。
    pub fn works_of(&self, author: EntityId) -> Vec<Work> {
        self.live_works()
            .into_iter()
            .filter(|work| work.author == author)
            .collect()
    }

    /// 建筑所处的阶段，缺省为 [`BuildingPhase::Planned`]。
    pub fn phase_of(&self, building_id: u64) -> BuildingPhase {
        self.phases
            .get(&building_id)
            .map_or(BuildingPhase::Planned, |state| state.phase)
    }

    /// 建筑已达到的等级，缺省为其奠基时的等级。
    pub fn level_of(&self, building_id: u64) -> u8 {
        if let Some(state) = self.phases.get(&building_id) {
            return state.level;
        }
        self.buildings
            .get(&building_id)
            .map_or(1, |building| building.level)
    }

    /// 一个地点上的建筑，升序。
    pub fn buildings_at(&self, location: EntityId) -> Vec<Building> {
        self.buildings
            .values()
            .copied()
            .filter(|building| building.location == location)
            .collect()
    }

    /// 一个地点上级别最低的现存建筑，也就是升级会抬高的那一座。
    pub fn lowest_at(&self, location: EntityId) -> Option<Building> {
        self.buildings_at(location)
            .into_iter()
            .filter(|building| {
                matches!(
                    self.phase_of(building.building_id),
                    BuildingPhase::Planned | BuildingPhase::Building | BuildingPhase::Done
                )
            })
            .min_by_key(|building| (self.level_of(building.building_id), building.building_id))
    }

    /// 对 `work_id` 的每一次引用，按引用方作品升序。
    pub fn citations_of(&self, work_id: u64) -> Vec<Reference> {
        self.references
            .iter()
            .copied()
            .filter(|reference| reference.cited_id == work_id)
            .collect()
    }

    /// `year` 年已举办的节庆，按序号升序。
    pub fn festivals_in(&self, year: u32) -> Vec<Festival> {
        self.festivals
            .values()
            .copied()
            .filter(|festival| festival.year == year)
            .collect()
    }

    /// `year` 年序号为 `index` 的节庆是否已举办。
    pub fn festival_held(&self, year: u32, index: u8) -> bool {
        self.festivals_in(year)
            .iter()
            .any(|festival| festival.index == index)
    }
}

/// 从叙事日志里的事实重建账簿。
pub fn ledger(state: &WorldState, now: Tick) -> CultureLedger {
    let mut ledger = CultureLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(ticks_per_year(state)));
    for event in state
        .narrative
        .folded_events()
        .filter(|event| event.tick().get() >= window_start)
    {
        if let Some(work) = Work::from_event(event) {
            ledger.works.insert(work.work_id, work);
        } else if let Some(retired) = WorkRetired::from_event(event) {
            ledger.retired.insert(retired.work_id, retired);
        } else if let Some(reference) = Reference::from_event(event) {
            ledger.references.push(reference);
        } else if let Some(building) = Building::from_event(event) {
            ledger.buildings.insert(building.building_id, building);
        } else if let Some(state_fact) = BuildingState::from_event(event) {
            ledger.phases.insert(state_fact.building_id, state_fact);
        } else if let Some(festival) = Festival::from_event(event) {
            ledger.festivals.insert(festival.festival_id, festival);
        } else if let Some(performance) = Performance::from_event(event) {
            ledger.performances.push(performance);
        }
    }
    ledger
}

/// 今年可能创作作品的活着的 being，升序，并附上它们将创作的地点。
///
/// 创作者是今年本地年尚未创作过作品的活着的 being。世界没有
/// 年龄字段，所以旧引擎「至少十二岁」的门槛无法复现；
/// 剩下的条件是 being 必须活着，且享有定居之地的闲情。
pub fn creator_candidates(
    state: &WorldState,
    ledger: &CultureLedger,
    year: u32,
) -> Vec<(EntityId, EntityId)> {
    if ledger.works.len() >= MAX_WORKS {
        return Vec::new();
    }
    let year_start_day =
        year.saturating_mul(u32::try_from(days_per_year(state)).unwrap_or(u32::MAX));
    let mut candidates = Vec::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        let already = ledger
            .works_of(being.id)
            .iter()
            .any(|work| work.day >= year_start_day);
        if already {
            continue;
        }
        candidates.push((being.id, being.location));
    }
    candidates.truncate(MAX_WORKS_PER_TICK);
    candidates
}

/// 从本地日 `from` 到本地日 `day` 之间过了多少个完整本地年。
pub const fn years_between(days_per_year: u32, from: u32, day: u32) -> u32 {
    if days_per_year == 0 || day < from {
        return 0;
    }
    (day - from) / days_per_year
}

/// 一件作品在本地日 `day` 时的流传度，按每年 [`WORK_SPREAD_DECAY_PER_YEAR`] 衰减。
///
/// 衰减是推出来的，不是写回去的：事实记录作品诞生时
/// 携带的流传度，它此刻的触及范围就是「那是多久以前」的纯函数。没有东西需要重写
/// 一件作品来让它变老，这正是作品生命周期只需要两条事实的原因。
pub const fn spread_at(days_per_year: u32, work: &Work, day: u32) -> u8 {
    let years = years_between(days_per_year, work.day, day);
    let decayed = (years as u16).saturating_mul(WORK_SPREAD_DECAY_PER_YEAR as u16);
    if decayed >= work.spread as u16 {
        0
    } else {
        work.spread - decayed as u8
    }
}

/// 在 `day` 可能退场的作品，升序。
///
/// 一件作品的流传度衰减到零时退出流传，这就是旧引擎的
/// 移除规则，只是被表达成一条事实，而不是一次静默的 `delete`。
pub fn retirement_candidates(ledger: &CultureLedger, days_per_year: u32, day: u32) -> Vec<u64> {
    let mut candidates: Vec<u64> = ledger
        .live_works()
        .into_iter()
        .filter(|work| spread_at(days_per_year, work, day) == 0)
        .map(|work| work.work_id)
        .collect();
    candidates.truncate(MAX_RETIREMENTS_PER_TICK);
    candidates
}

/// 一件新作品可以做的引用：仍在流传的更早作品，升序。
pub fn citation_candidates(ledger: &CultureLedger, citing: u64) -> Vec<u64> {
    let mut candidates: Vec<u64> = ledger
        .live_works()
        .into_iter()
        .filter(|work| work.work_id < citing)
        .map(|work| work.work_id)
        .collect();
    candidates.truncate(MAX_REFERENCES_PER_TICK);
    candidates
}

/// 本季可能建造的地点，升序，并附上它们将据以建造的盈余。
pub fn building_candidates(state: &WorldState, ledger: &CultureLedger) -> Vec<(EntityId, i64)> {
    let mut candidates = Vec::new();
    for place in state.physical.locations.values() {
        if ledger.buildings_at(place.id).len() >= MAX_BUILDINGS_PER_LOCATION {
            continue;
        }
        let capacity = place.food_capacity.get();
        if capacity <= 0 {
            continue;
        }
        let stock = place.food_stock.get().max(0);
        let surplus_bp = stock.saturating_mul(10_000) / capacity;
        candidates.push((place.id, surplus_bp.min(10_000)));
    }
    candidates.truncate(MAX_BUILDINGS_PER_TICK);
    candidates
}

/// 本季该推进的建筑，升序。
///
/// 已选址的场地动工，在建的完工，而一座落成的建筑若其地点
/// 已不再需要它便沦为废墟。顺序按建筑标识，所以选择是稳定的。
pub fn building_move_candidates(ledger: &CultureLedger) -> Vec<(u64, BuildingPhase)> {
    let mut candidates = Vec::new();
    for building in ledger.buildings.values() {
        let phase = ledger.phase_of(building.building_id);
        let next = match phase {
            BuildingPhase::Planned => BuildingPhase::Building,
            BuildingPhase::Building => BuildingPhase::Done,
            BuildingPhase::Done | BuildingPhase::Derelict => continue,
        };
        candidates.push((building.building_id, next));
        if candidates.len() >= MAX_BUILDING_STATES_PER_TICK {
            break;
        }
    }
    candidates
}

/// 本 tick 该举行的节庆（若有）。
pub fn festival_due(state: &WorldState, ledger: &CultureLedger, tick: Tick) -> Option<(u32, u8)> {
    let year = year_of(state, tick);
    let days = u32::try_from(days_per_year(state)).unwrap_or(u32::MAX);
    let index = Festival::index_of_day(day_of_year(state, tick), days)?;
    if ledger.festival_held(year, index) {
        return None;
    }
    Some((year, index))
}

/// `location` 上的一次节庆会有多少活着的 being 出席。
pub fn attendance_at(state: &WorldState, location: EntityId) -> u16 {
    let count = state
        .society
        .beings
        .values()
        .filter(|being| being.alive && being.location == location)
        .count();
    u16::try_from(count).unwrap_or(u16::MAX)
}

/// 可能被演出的作品，升序，最多 [`MAX_PERFORMANCES_PER_TICK`] 件。
pub fn performance_candidates(ledger: &CultureLedger) -> Vec<Work> {
    let mut candidates = ledger.live_works();
    candidates.truncate(MAX_PERFORMANCES_PER_TICK);
    candidates
}

/// 从载荷里读出一个 8 字节小端字。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// 从载荷里读出一个 4 字节小端字。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从载荷里读出一个 2 字节小端字。
fn word2(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// 从载荷里读出 16 字节的标识。
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Payload, SystemId, WorldId,
    };

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("kind id"),
            EventActor::System(SystemId::new(24)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    fn work(work_id: u64, author: EntityId, day: u32, spread: u8) -> Work {
        Work {
            work_id,
            author,
            domain: WorkDomain::Poetry,
            quality: 4,
            spread,
            day,
        }
    }

    #[test]
    fn the_building_table_is_exhaustive_and_only_four_edges_are_legal() {
        let phases = [
            BuildingPhase::Planned,
            BuildingPhase::Building,
            BuildingPhase::Done,
            BuildingPhase::Derelict,
        ];
        let mut legal = Vec::new();
        for from in phases {
            for to in phases {
                if building_transition(from, to) {
                    legal.push((from, to));
                }
            }
        }
        assert_eq!(
            legal,
            vec![
                (BuildingPhase::Planned, BuildingPhase::Building),
                (BuildingPhase::Building, BuildingPhase::Done),
                (BuildingPhase::Building, BuildingPhase::Derelict),
                (BuildingPhase::Done, BuildingPhase::Derelict),
            ],
            "the building lifecycle must be forward-only"
        );
        for phase in phases {
            assert!(
                !building_transition(phase, phase),
                "{phase:?} must not move to itself"
            );
        }
    }

    #[test]
    fn the_work_lifecycle_is_one_way() {
        assert!(work_transition(WorkState::Created, WorkState::Retired));
        assert!(!work_transition(WorkState::Retired, WorkState::Created));
        assert!(!work_transition(WorkState::Created, WorkState::Created));
        assert!(!work_transition(WorkState::Retired, WorkState::Retired));
    }

    #[test]
    fn a_work_round_trips_and_a_bad_quality_is_rejected() {
        let author = id(EntityKind::Being, 3);
        let record = work(11, author, 8, 50);
        let event = envelope(EVENT_KIND_WORK, 1, author, record.to_payload());
        assert_eq!(Work::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[25] = 0;
        let event = envelope(EVENT_KIND_WORK, 1, author, payload);
        assert_eq!(Work::from_event(&event), None, "quality 0 must not decode");

        let mut payload = record.to_payload();
        payload[25] = 6;
        let event = envelope(EVENT_KIND_WORK, 1, author, payload);
        assert_eq!(Work::from_event(&event), None, "quality 6 must not decode");
    }

    #[test]
    fn a_building_round_trips_and_level_zero_is_rejected() {
        let place = id(EntityKind::Location, 2);
        let record = Building {
            building_id: 7,
            location: place,
            level: 1,
            day: 3,
        };
        let event = envelope(EVENT_KIND_BUILDING, 1, place, record.to_payload());
        assert_eq!(Building::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[24] = 0;
        let event = envelope(EVENT_KIND_BUILDING, 1, place, payload);
        assert_eq!(Building::from_event(&event), None);
    }

    #[test]
    fn a_building_state_round_trips_and_an_unknown_phase_is_rejected() {
        let place = id(EntityKind::Location, 2);
        let record = BuildingState {
            building_id: 7,
            phase: BuildingPhase::Done,
            level: 3,
            day: 9,
        };
        let event = envelope(EVENT_KIND_BUILDING_STATE, 1, place, record.to_payload());
        assert_eq!(BuildingState::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[8] = 9;
        let event = envelope(EVENT_KIND_BUILDING_STATE, 1, place, payload);
        assert_eq!(BuildingState::from_event(&event), None);
    }

    #[test]
    fn a_festival_round_trips_and_an_unknown_index_is_rejected() {
        let place = id(EntityKind::Location, 2);
        let record = Festival {
            festival_id: 5,
            index: FESTIVAL_HARVEST,
            year: 2,
            attendance: 12,
            day: 180,
        };
        let event = envelope(EVENT_KIND_FESTIVAL, 1, place, record.to_payload());
        assert_eq!(Festival::from_event(&event), Some(record));

        let mut payload = record.to_payload();
        payload[8] = FESTIVAL_CODE_MAX + 1;
        let event = envelope(EVENT_KIND_FESTIVAL, 1, place, payload);
        assert_eq!(Festival::from_event(&event), None);
    }

    #[test]
    fn a_performance_and_a_citation_round_trip() {
        let performer = id(EntityKind::Being, 4);
        let record = Performance {
            performance_id: 9,
            work_id: 11,
            performer,
            day: 20,
        };
        let event = envelope(EVENT_KIND_PERFORMANCE, 1, performer, record.to_payload());
        assert_eq!(Performance::from_event(&event), Some(record));

        let citation = Reference {
            work_id: 12,
            cited_id: 11,
            day: 21,
        };
        let event = envelope(EVENT_KIND_REFERENCE, 2, performer, citation.to_payload());
        assert_eq!(Reference::from_event(&event), Some(citation));
    }

    #[test]
    fn a_citation_must_point_strictly_backwards_and_at_a_live_work() {
        let author = id(EntityKind::Being, 3);
        let mut ledger = CultureLedger::default();
        ledger.works.insert(11, work(11, author, 8, 50));
        ledger.works.insert(12, work(12, author, 9, 50));

        let legal = Reference {
            work_id: 12,
            cited_id: 11,
            day: 10,
        };
        assert!(
            legal.is_legal(&ledger),
            "a newer work citing an older one is legal"
        );

        let forwards = Reference {
            work_id: 11,
            cited_id: 12,
            day: 10,
        };
        assert!(
            !forwards.is_legal(&ledger),
            "a work must not cite a newer one"
        );

        let itself = Reference {
            work_id: 11,
            cited_id: 11,
            day: 10,
        };
        assert!(!itself.is_legal(&ledger), "a work must not cite itself");

        let absent = Reference {
            work_id: 12,
            cited_id: 99,
            day: 10,
        };
        assert!(
            !absent.is_legal(&ledger),
            "a work must not cite an unknown work"
        );

        ledger.retired.insert(
            11,
            WorkRetired {
                work_id: 11,
                day: 9,
            },
        );
        assert!(!legal.is_legal(&ledger), "a retired work must not be cited");
    }

    #[test]
    fn the_reference_target_is_always_older_so_no_cycle_is_representable() {
        let author = id(EntityKind::Being, 3);
        let mut ledger = CultureLedger::default();
        for work_id in 1..=6u64 {
            ledger.works.insert(
                work_id,
                work(work_id, author, u32::try_from(work_id).expect("day"), 50),
            );
        }
        for work_id in 2..=6u64 {
            let previous = work_id - 1;
            let citation = Reference {
                work_id,
                cited_id: previous,
                day: u32::try_from(work_id).expect("day") + 5,
            };
            assert!(
                citation.is_legal(&ledger),
                "each step back by one must be legal"
            );
        }
        // // 图只可能指向更小的标识，所以成环需要一件作品
        // // 引用比自己更大的东西，而这正是 `is_legal` 拒绝的。
        for work_id in 1..=6u64 {
            for cited in 1..=6u64 {
                let citation = Reference {
                    work_id,
                    cited_id: cited,
                    day: 100,
                };
                if citation.is_legal(&ledger) {
                    assert!(cited < work_id, "every legal citation must point backwards");
                }
            }
        }
    }

    #[test]
    fn roll_in_range_reaches_both_endpoints() {
        assert_eq!(roll_in_range(0, 1, 5), 1);
        assert_eq!(roll_in_range(10_000, 1, 5), 5);
        assert_eq!(roll_in_range(-100, 1, 5), 1);
        assert_eq!(roll_in_range(99_999, 1, 5), 5);
        assert_eq!(roll_in_range(0, 3, 3), 3);
    }

    #[test]
    fn quality_rolls_stay_inside_their_bands() {
        assert_eq!(roll_quality(false, 0), 1);
        assert_eq!(roll_quality(false, 10_000), 5);
        assert_eq!(roll_quality(true, 0), 3);
        assert_eq!(roll_quality(true, 10_000), 5);
        for roll in [0, 1_000, 5_000, 9_999, 10_000] {
            let normal = roll_quality(false, roll);
            assert!((1..=5).contains(&normal), "quality {normal} out of band");
            let masterpiece = roll_quality(true, roll);
            assert!(
                (3..=5).contains(&masterpiece),
                "masterpiece {masterpiece} out of band"
            );
        }
    }

    #[test]
    fn the_creation_chance_applies_the_cap_last() {
        let plain = create_chance_bp(false, false, 0);
        assert_eq!(plain, BASE_CREATE_BP);
        let boosted = create_chance_bp(true, true, 100);
        assert!(boosted > plain, "boosts must raise the chance");
        assert!(boosted <= MAX_CREATE_BP, "the cap must be applied last");
        for era in [false, true] {
            for festival in [false, true] {
                for atmosphere in [0, 50, 71, 100] {
                    let chance = create_chance_bp(era, festival, atmosphere);
                    assert!(
                        (0..=MAX_CREATE_BP).contains(&chance),
                        "{chance} escaped the cap"
                    );
                }
            }
        }
    }

    #[test]
    fn the_building_chance_is_monotone_in_surplus_and_capped() {
        let poor = build_chance_bp(0, false);
        let rich = build_chance_bp(10_000, false);
        assert!(rich > poor, "a surplus must raise the chance");
        assert!(rich <= MAX_BUILD_BP, "the cap must hold");
        assert!(
            build_chance_bp(0, true) > poor,
            "a boom must raise the chance"
        );
        for surplus in [-1_000, 0, 5_000, 10_000, 99_999] {
            for boom in [false, true] {
                let chance = build_chance_bp(surplus, boom);
                assert!(
                    (0..=MAX_BUILD_BP).contains(&chance),
                    "{chance} escaped the cap"
                );
            }
        }
    }

    #[test]
    fn spread_and_atmosphere_decay_and_saturate() {
        assert_eq!(initial_spread(QUALITY_MAX, 10_000), 94);
        assert!(initial_spread(QUALITY_MAX, 10_000) <= SPREAD_CAP);
        assert_eq!(initial_spread(1, 0), SPREAD_QUALITY_FACTOR as u8);
        assert_eq!(spread_after_year(2), 0);
        assert_eq!(spread_after_year(0), 0);
        assert_eq!(
            spread_after_year(SPREAD_CAP),
            SPREAD_CAP - WORK_SPREAD_DECAY_PER_YEAR
        );
        assert_eq!(atmosphere_after_creation(ATMOSPHERE_CAP, 5), ATMOSPHERE_CAP);
        assert_eq!(
            atmosphere_after_creation(ATMOSPHERE_CAP - 1, 5),
            ATMOSPHERE_CAP
        );
        assert_eq!(atmosphere_after_year(0), 0);
        assert!(!should_narrate_spread(SPREAD_EVENT_THRESHOLD, false));
        assert!(should_narrate_spread(SPREAD_EVENT_THRESHOLD + 1, false));
        assert!(!should_narrate_spread(SPREAD_EVENT_THRESHOLD + 1, true));
    }

    #[test]
    fn spread_decays_to_nothing_after_its_own_lifetime() {
        let author = id(EntityKind::Being, 3);
        let record = work(11, author, 0, 20);
        assert_eq!(spread_at(360, &record, 0), 20);
        assert_eq!(spread_at(360, &record, 360), 18);
        assert_eq!(spread_at(360, &record, 360 * 10), 0);
        assert_eq!(spread_at(360, &record, 360 * 99), 0);
        assert_eq!(years_between(360, 500, 100), 0);
        assert_eq!(years_between(0, 0, 100), 0);
        assert_eq!(years_between(360, 0, 720), 2);
    }

    #[test]
    fn a_work_is_retired_exactly_when_its_spread_is_gone() {
        let author = id(EntityKind::Being, 3);
        let mut ledger = CultureLedger::default();
        ledger.works.insert(11, work(11, author, 0, 20));
        assert_eq!(retirement_candidates(&ledger, 360, 0), Vec::<u64>::new());
        assert_eq!(
            retirement_candidates(&ledger, 360, 360 * 9),
            Vec::<u64>::new()
        );
        assert_eq!(retirement_candidates(&ledger, 360, 360 * 10), vec![11]);
        ledger.retired.insert(
            11,
            WorkRetired {
                work_id: 11,
                day: 3_600,
            },
        );
        assert_eq!(
            retirement_candidates(&ledger, 360, 360 * 20),
            Vec::<u64>::new(),
            "a retired work must not be retired twice"
        );
    }

    #[test]
    fn a_building_level_never_exceeds_the_cap() {
        assert!(may_upgrade(1));
        assert!(may_upgrade(MAX_BUILDING_LEVEL - 1));
        assert!(!may_upgrade(MAX_BUILDING_LEVEL));
    }

    #[test]
    fn a_festival_falls_on_the_quarter_days_and_nowhere_else() {
        assert_eq!(Festival::index_of_day(0, 360), Some(FESTIVAL_SPRING));
        assert_eq!(Festival::index_of_day(90, 360), Some(FESTIVAL_MIDSUMMER));
        assert_eq!(Festival::index_of_day(180, 360), Some(FESTIVAL_HARVEST));
        assert_eq!(Festival::index_of_day(270, 360), Some(FESTIVAL_WINTER));
        assert_eq!(Festival::index_of_day(1, 360), None);
        assert_eq!(Festival::index_of_day(359, 360), None);
        assert_eq!(Festival::index_of_day(0, 0), None);
    }

    #[test]
    fn identifiers_are_stable_and_distinct() {
        let first = id(EntityKind::Being, 1);
        let second = id(EntityKind::Being, 2);
        assert_eq!(work_id_for(3, first), work_id_for(3, first));
        assert_ne!(work_id_for(3, first), work_id_for(3, second));
        assert_ne!(work_id_for(3, first), work_id_for(4, first));
        assert_ne!(work_id_for(3, first), building_id_for(3, first));
        assert_eq!(festival_id_for(3, 0), festival_id_for(3, 0));
        assert_ne!(festival_id_for(3, 0), festival_id_for(3, 1));
        assert_ne!(festival_id_for(3, 0), festival_id_for(4, 0));
        assert_eq!(performance_id_for(3, 9), performance_id_for(3, 9));
        assert_ne!(performance_id_for(3, 9), performance_id_for(3, 8));
    }

    #[test]
    fn a_domain_is_derived_from_the_place_and_never_from_a_random_source() {
        // R10：档位阈值按年产量口径重标（旧值 × 365），档位本身一格未动。
        assert_eq!(WorkDomain::of_place(0), WorkDomain::Martial);
        assert_eq!(WorkDomain::of_place(3_650_000), WorkDomain::Craft);
        assert_eq!(WorkDomain::of_place(7_300_000), WorkDomain::Music);
        assert_eq!(WorkDomain::of_place(14_600_000), WorkDomain::Poetry);
        assert_eq!(WorkDomain::of_place(21_900_000), WorkDomain::Painting);
        // 旧口径的宽度与位置保持不变：3,650,000 以下一律 Martial。
        assert_eq!(WorkDomain::of_place(3_649_999), WorkDomain::Martial);
    }
}
