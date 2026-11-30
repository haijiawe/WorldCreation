//! 王朝循环：四个阶段、天命、内战与继承（CAP-067）。
//!
//! 这是 [`crate::systems::dynasty_system`] 背后的事实层。旧引擎维护一个
//! 可变的王朝对象——`phase`、`power`、`treasury`、`mandateScore`、`eraName`——并原地
//! 推进它。[`crate::state::WorldState`] 没有这样的对象：[`crate::state::Polity`] 带一个
//! schema 版本和一个国库，派系带名字与成员，而没有任何东西带一个
//! 阶段或一份天命。
//!
//! # 用什么替代可变对象
//!
//! 四种事实类型，每种对应一次转变，外加一个从这些事实重建该对象的 fold：
//!
//! * [`EVENT_KIND_ASCENDED`] —— 一个王朝掌权，并带上任时的实力；
//! * [`EVENT_KIND_TURN`] —— 从一个阶段到下一阶段的阶段变化；
//! * [`EVENT_KIND_MANDATE`] —— 天命发生了移动，以及原因；
//! * [`EVENT_KIND_EXTINCT`] —— 王朝覆灭，以及原因；
//! * [`EVENT_KIND_SUCCESSOR`] —— 天命转交给另一个派系。
//!
//! 因此一个阶段是 `last turn's target, or Founding if there was none`；天命则是
//! `last mandate fact, grown by the monthly rule`，重启无法改变循环中的任何东西，
//! 因为重启不能改写一条已提交的事实。
//!
//! # 两条需要历史的规则
//!
//! 旧引擎在 `power` 从它原处水平下降三十时判定王朝衰退，这
//! 是**随时间的导数**，而不是一个水平值。fold 拥有计算它所需的历史：登位
//! 事实记录了王朝开始时的实力，当前实力来自
//! [`crate::politics::power_score`]。奢华同样如此——每年对
//! 天命掷一次骰——由所属系统在日门之后每年执行一次。
//!
//! # 替代关系
//!
//! * **实力是推导出来的。** 地位是派系的成员强度（[`crate::politics::power_score`]），
//!   而不是引擎微调的数字。
//! * **国库属于世界，不属于王朝。** 旧引擎的 `treasury` 是王朝的
//!   钱袋；这里它是 [`crate::state::Polity::treasury`]，与市场征税共用。
//!   世界穷则王朝穷——这是一次语义降级，记在这里而不是藏起来。
//! * **情绪缺失。** 旧引擎在换朝后三十天里提升王朝成员的情绪。
//!   [`crate::state::Being`] 没有情绪字段，所以余波被记录为一条
//!   [`EVENT_KIND_SUCCESSOR`] 事实，暂时没有下游读取它。
//!
//! # 确定性
//!
//! 每个列表按已提交顺序排列，每个循环都有上限，唯一的随机性来自
//! 所属系统以王朝派系为键的流。

use world_domain::{EntityId, EventEnvelope, Tick};

use crate::politics::{
    BP_SCALE, LEDGER_WINDOW_YEARS, event_matches, faction_at, half, id_at, word4,
};
use crate::state::WorldState;

/// 事实类型：一个王朝掌权。
pub const EVENT_KIND_ASCENDED: &str = "politics.dynasty_ascended";
/// 事实类型：一个王朝改变了阶段。
pub const EVENT_KIND_TURN: &str = "politics.dynasty_turn";
/// 事实类型：天命发生了移动。
pub const EVENT_KIND_MANDATE: &str = "politics.mandate";
/// 事实类型：一个王朝覆灭。
pub const EVENT_KIND_EXTINCT: &str = "politics.dynasty_extinct";
/// 事实类型：天命转交给另一个家族。
pub const EVENT_KIND_SUCCESSOR: &str = "politics.successor";
/// 事实类型：内战决出了哪个家族统治。
pub const EVENT_KIND_CIVIL_WAR: &str = "politics.civil_war";

/// 登位事实的 payload 长度：派系、纪元、日、实力。
pub const ASCENSION_LEN: usize = 16 + 1 + 4 + 1;

/// 阶段转变事实的 payload 长度：派系、from、to、日、实力。
pub const TURN_LEN: usize = 16 + 1 + 1 + 4 + 1;

/// 天命事实的 payload 长度：派系、点数、原因、日。
pub const MANDATE_LEN: usize = 16 + 2 + 1 + 4;

/// 覆灭事实的 payload 长度：派系、原因、日。
pub const EXTINCTION_LEN: usize = 16 + 1 + 4;

/// 继承事实的 payload 长度：退位派系、继位派系、日。
pub const SUCCESSION_LEN: usize = 16 + 16 + 4;

/// 内战事实的 payload 长度：胜者、败者、日。
pub const CIVIL_WAR_LEN: usize = 16 + 16 + 4;

/// 最低天命。
pub const MANDATE_MIN: u16 = 0;

/// 最高天命。
pub const MANDATE_MAX: u16 = 100;

/// 一个月有序统治恢复多少天命。
pub const MANDATE_GROWTH_PER_MONTH: u16 = 5;

/// 家族掌权之日积存的天命。
///
/// 天命是一个 fold：[`DynastyLedger::mandate_of`] 从最后记录的点开始增长它，
/// 而没有记录天命的家族读取 [`MANDATE_MIN`]，它同时也是覆灭
/// 阈值。因此开国必须给账本播种，否则每个王朝都会在
/// 登位的次日早晨覆灭。三个月有序统治就是开国的积蓄。
pub const MANDATE_FOUNDING: u16 = MANDATE_GROWTH_PER_MONTH * 3;

/// 旧引擎的一个月，以本世界日计。
pub const DAYS_PER_MONTH: u32 = 30;

/// 一年奢华挥霍掉天命的千分比概率。
pub const LAVISHNESS_PROBABILITY_BP: i64 = 1_000;

/// 一年奢华耗费多少天命。
pub const LAVISHNESS_COST: u16 = 10;

/// 一个王朝为挺过一次崩塌最多能花多少天命。
pub const MANDATE_RELIEF_COST: u16 = 30;

/// 王朝在能够花天命赈济前必须持有的天命下限。
pub const MANDATE_RELIEF_MIN: u16 = 80;

/// 一个家族坐上王位所需的地位。
pub const FOUNDING_POWER: u8 = 40;

/// 一个家族坐上王位所需的国库。
pub const FOUNDING_TREASURY: i64 = 60;

/// 王朝被视为鼎盛时的地位。
pub const FLOURISHING_POWER: u8 = 60;

/// 被视为鼎盛所需的天命。
pub const FLOURISHING_MANDATE: u16 = 60;

/// 地位必须从登位水平下降多少才进入衰退。
pub const DECLINE_POWER_DROP: u8 = 30;

/// 低于这个国库，王朝即处于衰退。
pub const DECLINE_TREASURY: i64 = 30;

/// 低于这个地位，王朝即覆灭。
pub const EXTINCT_POWER: u8 = 10;

/// 换朝之后有多少天的动乱。
pub const TURMOIL_DAYS: u32 = 30;

/// 单次 tick 最多记录的转变数。
pub const MAX_TURNS_PER_TICK: usize = 1;

/// 一个 fold 对每种记录保留的最多条数。
pub const MAX_RECORDS_PER_KIND: usize = 2_048;

/// 新家族可取的纪元名，按确定性索引。
pub const ERA_NAMES: [&str; 8] = [
    "Kaiyuan",
    "Tianbao",
    "Yongle",
    "Zhengtong",
    "Shaowu",
    "Chongzhen",
    "Kangxi",
    "Xianfeng",
];

/// 王朝循环的阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DynastyPhase {
    /// 该家族刚刚掌权。
    Founding,
    /// 该家族处于鼎盛。
    Flourishing,
    /// 该家族正在失去掌控。
    Declining,
    /// 该家族已经覆灭。
    Extinct,
}

impl DynastyPhase {
    /// 每个阶段，按循环顺序。
    pub const ALL: [Self; 4] = [
        Self::Founding,
        Self::Flourishing,
        Self::Declining,
        Self::Extinct,
    ];

    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Founding => 0,
            Self::Flourishing => 1,
            Self::Declining => 2,
            Self::Extinct => 3,
        }
    }

    /// 解码一个字节码，闭集之外返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Founding),
            1 => Some(Self::Flourishing),
            2 => Some(Self::Declining),
            3 => Some(Self::Extinct),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Founding => "founding",
            Self::Flourishing => "flourishing",
            Self::Declining => "declining",
            Self::Extinct => "extinct",
        }
    }

    /// 该家族是否仍在统治。
    pub const fn is_living(self) -> bool {
        !matches!(self, Self::Extinct)
    }
}

/// 王朝为何改变阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DynastyCause {
    /// 该家族步入鼎盛。
    Prime,
    /// 地位从登位水平崩塌。
    PowerCollapse,
    /// 世界耗尽了钱财。
    EmptyTreasury,
    /// 统治派系解体。
    FactionDissolved,
    /// 天命耗尽。
    MandateExhausted,
}

impl DynastyCause {
    /// 每个原因，按码序。
    pub const ALL: [Self; 5] = [
        Self::Prime,
        Self::PowerCollapse,
        Self::EmptyTreasury,
        Self::FactionDissolved,
        Self::MandateExhausted,
    ];

    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Prime => 0,
            Self::PowerCollapse => 1,
            Self::EmptyTreasury => 2,
            Self::FactionDissolved => 3,
            Self::MandateExhausted => 4,
        }
    }

    /// 解码一个字节码，闭集之外返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Prime),
            1 => Some(Self::PowerCollapse),
            2 => Some(Self::EmptyTreasury),
            3 => Some(Self::FactionDissolved),
            4 => Some(Self::MandateExhausted),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Prime => "prime",
            Self::PowerCollapse => "power-collapse",
            Self::EmptyTreasury => "empty-treasury",
            Self::FactionDissolved => "faction-dissolved",
            Self::MandateExhausted => "mandate-exhausted",
        }
    }
}

/// 天命为何移动。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MandateCause {
    /// 每月的有序统治恢复了其中一部分。
    Growth,
    /// 一年的奢华花掉了其中一部分。
    Lavishness,
    /// 王朝付出代价以挺过一次崩塌。
    Relief,
}

impl MandateCause {
    /// 每个原因，按码序。
    pub const ALL: [Self; 3] = [Self::Growth, Self::Lavishness, Self::Relief];

    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Growth => 0,
            Self::Lavishness => 1,
            Self::Relief => 2,
        }
    }

    /// 解码一个字节码，闭集之外返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Growth),
            1 => Some(Self::Lavishness),
            2 => Some(Self::Relief),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Growth => "growth",
            Self::Lavishness => "lavishness",
            Self::Relief => "relief",
        }
    }

    /// 这次变动是否提升天命。
    pub const fn raises(self) -> bool {
        matches!(self, Self::Growth)
    }
}

/// 一个家族掌权：哪个派系、哪个纪元名、在哪一天、从什么地位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Dynastic {
    /// 统治派系。
    pub faction: EntityId,
    /// [`ERA_NAMES`] 的索引。
    pub era: u8,
    /// 家族掌权的本世界日。
    pub day: u32,
    /// 它上任时的地位。
    pub power: u8,
}

impl Dynastic {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ASCENSION_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.push(self.era);
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.power);
        payload
    }

    /// 解码一条登位事实，种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_ASCENDED, ASCENSION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let era = payload[16];
        if usize::from(era) >= ERA_NAMES.len() {
            return None;
        }
        let day = u32::from_le_bytes(word4(payload, 17));
        let power = payload[21];
        if power > 100 {
            return None;
        }
        Some(Self {
            faction,
            era,
            day,
            power,
        })
    }

    /// 这个家族所取的纪元名。
    pub fn era_name(&self) -> &'static str {
        ERA_NAMES.get(usize::from(self.era)).copied().unwrap_or("")
    }
}

/// 一次阶段变化：在 `day` 从 `from` 变为 `to`，那时处于该地位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DynastyTurn {
    /// 发生转变的王朝。
    pub faction: EntityId,
    /// 它离开的阶段。
    pub from: DynastyPhase,
    /// 它进入的阶段。
    pub to: DynastyPhase,
    /// 转变的本世界日。
    pub day: u32,
    /// 转变时的地位。
    pub power: u8,
}

impl DynastyTurn {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TURN_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.push(self.from.code());
        payload.push(self.to.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload.push(self.power);
        payload
    }

    /// 解码一条转变事实，种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_TURN, TURN_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let from = DynastyPhase::from_code(payload[16])?;
        let to = DynastyPhase::from_code(payload[17])?;
        // 循环只向前走：主继承沿阶段上升，除
        // 全新家族之外没有任何东西重新进入 Founding，那属于登位而不是转变。
        if to <= from || to == DynastyPhase::Founding {
            return None;
        }
        let day = u32::from_le_bytes(word4(payload, 18));
        let power = payload[22];
        if power > 100 {
            return None;
        }
        Some(Self {
            faction,
            from,
            to,
            day,
            power,
        })
    }
}

/// 某家族某一时刻的天命，以及它上次移动的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Mandate {
    /// 天命所属的王朝。
    pub faction: EntityId,
    /// 天命点数，`0..=100`。
    pub points: u16,
    /// 天命上次移动的原因。
    pub cause: MandateCause,
    /// 移动发生的本世界日。
    pub day: u32,
}

impl Mandate {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(MANDATE_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.extend_from_slice(&self.points.to_le_bytes());
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条天命事实，种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_MANDATE, MANDATE_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let points = u16::from_le_bytes(half(payload, 16));
        if points > MANDATE_MAX {
            return None;
        }
        Some(Self {
            faction,
            points,
            cause: MandateCause::from_code(payload[18])?,
            day: u32::from_le_bytes(word4(payload, 19)),
        })
    }
}

/// 一个王朝覆灭，以及原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fall {
    /// 覆灭的王朝。
    pub faction: EntityId,
    /// 它为何覆灭。
    pub cause: DynastyCause,
    /// 它覆灭的本世界日。
    pub day: u32,
}

impl Fall {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXTINCTION_LEN);
        payload.extend_from_slice(&self.faction.raw().to_le_bytes());
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条覆灭事实，种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_EXTINCT, EXTINCTION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let faction = faction_at(payload, 0)?;
        let cause = DynastyCause::from_code(payload[16])?;
        if cause == DynastyCause::Prime {
            return None;
        }
        Some(Self {
            faction,
            cause,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// 天命从一族转到另一族。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Succession {
    /// 失去天命的家族。
    pub from: EntityId,
    /// 接过天命的家族。
    pub to: EntityId,
    /// 变更发生的本世界日。
    pub day: u32,
}

impl Succession {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(SUCCESSION_LEN);
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条继承事实，种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_SUCCESSOR, SUCCESSION_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let from = faction_at(payload, 0)?;
        let to = faction_at(payload, 16)?;
        if from == to {
            return None;
        }
        Some(Self {
            from,
            to,
            day: u32::from_le_bytes(word4(payload, 32)),
        })
    }
}

/// 两个家族间的内战：谁赢、谁输、何时。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CivilWar {
    /// 获胜的家族。
    pub winner: EntityId,
    /// 落败的家族。
    pub loser: EntityId,
    /// 它结束的本世界日。
    pub day: u32,
}

impl CivilWar {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CIVIL_WAR_LEN);
        payload.extend_from_slice(&self.winner.raw().to_le_bytes());
        payload.extend_from_slice(&self.loser.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条内战事实，种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if !event_matches(event, EVENT_KIND_CIVIL_WAR, CIVIL_WAR_LEN) {
            return None;
        }
        let payload = event.payload().as_bytes();
        let winner = faction_at(payload, 0)?;
        let loser = faction_at(payload, 16)?;
        if winner == loser {
            return None;
        }
        Some(Self {
            winner,
            loser,
            day: u32::from_le_bytes(word4(payload, 32)),
        })
    }
}

/// 某一时刻一个王朝的状态，从日志中 fold 出来。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DynastySignal {
    /// 它所描述的王朝。
    pub faction: EntityId,
    /// 它的阶段。
    pub phase: DynastyPhase,
    /// 它的天命。
    pub mandate: u16,
    /// 它当前的地位。
    pub power: u8,
    /// 它上任时的地位。
    pub founded_power: u8,
    /// 纪元名索引。
    pub era: u8,
}

impl DynastySignal {
    /// 地位从登位水平下降了多少。
    pub fn power_drop(&self) -> u8 {
        self.founded_power.saturating_sub(self.power)
    }

    /// 该家族是否仍在统治。
    pub fn is_living(&self) -> bool {
        self.phase.is_living()
    }
}

/// 从已提交日志 fold 出来的王朝账本。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DynastyLedger {
    /// 每一次登位，按已提交顺序。
    pub ascensions: Vec<Dynastic>,
    /// 每一次转变，按已提交顺序。
    pub turns: Vec<DynastyTurn>,
    /// 每一条天命事实，按已提交顺序。
    pub mandates: Vec<Mandate>,
    /// 每一次覆灭，按已提交顺序。
    pub falls: Vec<Fall>,
    /// 每一次继承，按已提交顺序。
    pub successions: Vec<Succession>,
    /// 每一次内战，按已提交顺序。
    pub civil_wars: Vec<CivilWar>,
}

impl DynastyLedger {
    /// 统治家族，若尚无人掌权则为 `None`。
    pub fn current(&self) -> Option<EntityId> {
        self.ascensions
            .iter()
            .rev()
            .map(|ascension| ascension.faction)
            .find(|faction| !self.is_extinct(*faction))
    }

    /// `faction` 的登位事实，若它曾掌权。
    pub fn ascension_of(&self, faction: EntityId) -> Option<Dynastic> {
        self.ascensions
            .iter()
            .find(|ascension| ascension.faction == faction)
            .copied()
    }

    /// `faction` 的阶段：它进入的最近一次转变，否则为 Founding。
    pub fn phase_of(&self, faction: EntityId) -> Option<DynastyPhase> {
        self.ascension_of(faction)?;
        let mut phase = DynastyPhase::Founding;
        for turn in &self.turns {
            if turn.faction == faction {
                phase = turn.to;
            }
        }
        Some(phase)
    }

    /// `faction` 是否已覆灭。
    pub fn is_extinct(&self, faction: EntityId) -> bool {
        self.falls.iter().any(|fall| fall.faction == faction)
    }

    /// `faction` 为何覆灭，若它覆灭了。
    pub fn fall_of(&self, faction: EntityId) -> Option<Fall> {
        self.falls
            .iter()
            .find(|fall| fall.faction == faction)
            .copied()
    }

    /// `faction` 最后一条天命事实。
    pub fn last_mandate_of(&self, faction: EntityId) -> Option<Mandate> {
        self.mandates
            .iter()
            .rev()
            .find(|mandate| mandate.faction == faction)
            .copied()
    }

    /// `faction` 在本世界日 `day` 的天命：由它最后一条事实按月增长并封顶。
    ///
    /// 增长封顶于 [`MANDATE_MAX`]，所以长久和平不能积存超过
    /// 尺度允许的天命；花费永不被增长冲销，这就是为什么这是 fold 而不是
    /// 滚动累计。
    pub fn mandate_of(&self, faction: EntityId, day: u32) -> u16 {
        let Some(last) = self.last_mandate_of(faction) else {
            return MANDATE_MIN;
        };
        let grown = mandate_growth(day.saturating_sub(last.day));
        if last.cause.raises() {
            last.points.saturating_add(grown).min(MANDATE_MAX)
        } else {
            // 一次花费或挥霍之后，天命从新的水平开始恢复。
            last.points.saturating_add(grown).min(MANDATE_MAX)
        }
    }

    /// 最后一次继承，若天命曾经易手。
    pub fn last_succession(&self) -> Option<Succession> {
        self.successions.last().copied()
    }

    /// 每个已覆灭的家族，按覆灭日升序。
    pub fn fallen(&self) -> Vec<(EntityId, u32)> {
        self.falls
            .iter()
            .map(|fall| (fall.faction, fall.day))
            .collect()
    }

    /// `faction` 在本世界日 `day` 的信号，若它从未掌权则为 `None`。
    pub fn signal(&self, faction: EntityId, power: u8, day: u32) -> Option<DynastySignal> {
        let ascension = self.ascension_of(faction)?;
        Some(DynastySignal {
            faction,
            phase: self.phase_of(faction).unwrap_or(DynastyPhase::Founding),
            mandate: self.mandate_of(faction, day),
            power,
            founded_power: ascension.power,
            era: ascension.era,
        })
    }
}

/// 一个王朝在 `days` 天的有序统治中恢复的天命，按月封顶。
pub const fn mandate_growth(days: u32) -> u16 {
    let months = (days / DAYS_PER_MONTH) as u16;
    let grown = months.saturating_mul(MANDATE_GROWTH_PER_MONTH);
    if grown > MANDATE_MAX {
        MANDATE_MAX
    } else {
        grown
    }
}

/// `power` 与 `treasury` 是否足够让新家族坐上王位。
pub const fn can_found(power: u8, treasury: i64) -> bool {
    power >= FOUNDING_POWER && treasury >= FOUNDING_TREASURY
}

/// 处于鼎盛的王朝是否可称繁荣。
pub const fn can_flourish(power: u8, mandate: u16) -> bool {
    power >= FLOURISHING_POWER && mandate >= FLOURISHING_MANDATE
}

/// 王朝是否已下降到足以判定覆灭。
pub const fn should_fall(power: u8, treasury: i64, mandate: u16) -> Option<DynastyCause> {
    if mandate == MANDATE_MIN {
        return Some(DynastyCause::MandateExhausted);
    }
    if power < EXTINCT_POWER {
        return Some(DynastyCause::PowerCollapse);
    }
    if treasury < DECLINE_TREASURY {
        return None;
    }
    None
}

/// 王朝是否陷入衰退：地位从原处下降 [`DECLINE_POWER_DROP`]，
/// 或世界国库低于 [`DECLINE_TREASURY`]。
pub const fn should_decline(founded_power: u8, power: u8, treasury: i64) -> Option<DynastyCause> {
    if treasury < DECLINE_TREASURY {
        return Some(DynastyCause::EmptyTreasury);
    }
    if founded_power.saturating_sub(power) >= DECLINE_POWER_DROP {
        return Some(DynastyCause::PowerCollapse);
    }
    None
}

/// 王朝是否可以花天命挺过一次崩塌。
pub const fn can_pay_relief(mandate: u16) -> bool {
    mandate >= MANDATE_RELIEF_MIN
}

/// 一年奢华挥霍天命时，基点掷骰必须低于的
/// mandate.
///
/// 掷骰在 [`crate::politics::BP_SCALE`] 尺度上抽取，该常量已在这个
/// 尺度上，所以这是让单位显式化的恒等，而不是一次换算。
pub const fn lavishness_threshold_bp() -> i64 {
    let _ = BP_SCALE;
    LAVISHNESS_PROBABILITY_BP
}

/// 新家族所取的纪元索引，由日和派系确定性决定。
pub fn era_for(day: u32, faction: EntityId) -> u8 {
    let mixed = u64::from(day).wrapping_add(faction.raw() as u64 % 8);
    u8::try_from(mixed % ERA_NAMES.len() as u64).unwrap_or(0)
}

/// 登位的事实类型。
///
/// # Errors
///
/// 见 [`EVENT_KIND_ASCENDED`](EVENT_KIND_ASCENDED)。
pub fn ascension_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_ASCENDED)
}

/// 王朝转变的事实类型。
///
/// # Errors
///
/// 见 [`EVENT_KIND_TURN`](EVENT_KIND_TURN)。
pub fn turn_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TURN)
}

/// 天命的事实类型。
///
/// # Errors
///
/// 见 [`EVENT_KIND_MANDATE`](EVENT_KIND_MANDATE)。
pub fn mandate_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_MANDATE)
}

/// 覆灭的事实类型。
///
/// # Errors
///
/// 见 [`EVENT_KIND_EXTINCT`](EVENT_KIND_EXTINCT)。
pub fn fall_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_EXTINCT)
}

/// 继承的事实类型。
///
/// # Errors
///
/// 见 [`EVENT_KIND_SUCCESSOR`](EVENT_KIND_SUCCESSOR)。
pub fn succession_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_SUCCESSOR)
}

/// 内战的事实类型。
///
/// # Errors
///
/// 见 [`EVENT_KIND_CIVIL_WAR`](EVENT_KIND_CIVIL_WAR)。
pub fn civil_war_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CIVIL_WAR)
}
/// 从 `state` 的已提交日志 fold 出王朝账本。
///
/// 登位、转变、覆灭与继承是永久的；天命事实只在
/// [`LEDGER_WINDOW_YEARS`] 的 `now` 范围之内读取，因为累积规则让更早的失效。每个
/// 列表最多保留 [`MAX_RECORDS_PER_KIND`] 条最新记录。
pub fn ledger(state: &WorldState, now: Tick) -> DynastyLedger {
    let days_per_year = u32::try_from(crate::culture::days_per_year(state)).unwrap_or(u32::MAX);
    let day_now = crate::culture::day_of(state, now);
    let window = u32::try_from(LEDGER_WINDOW_YEARS)
        .unwrap_or(u32::MAX)
        .saturating_mul(days_per_year);
    let window_start = day_now.saturating_sub(window);

    let mut folded = DynastyLedger::default();
    for event in state.narrative.folded_events() {
        match event.kind().as_str() {
            EVENT_KIND_ASCENDED => {
                if let Some(ascension) = Dynastic::from_event(event) {
                    folded.ascensions.push(ascension);
                }
            }
            EVENT_KIND_TURN => {
                if let Some(turn) = DynastyTurn::from_event(event) {
                    folded.turns.push(turn);
                }
            }
            EVENT_KIND_MANDATE => {
                if let Some(mandate) = Mandate::from_event(event)
                    && mandate.day >= window_start
                {
                    folded.mandates.push(mandate);
                }
            }
            EVENT_KIND_EXTINCT => {
                if let Some(fall) = Fall::from_event(event) {
                    folded.falls.push(fall);
                }
            }
            EVENT_KIND_SUCCESSOR => {
                if let Some(succession) = Succession::from_event(event) {
                    folded.successions.push(succession);
                }
            }
            EVENT_KIND_CIVIL_WAR => {
                if let Some(war) = CivilWar::from_event(event) {
                    folded.civil_wars.push(war);
                }
            }
            _ => {}
        }
    }
    trim_to_newest(&mut folded.ascensions, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.turns, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.mandates, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.falls, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.successions, MAX_RECORDS_PER_KIND);
    trim_to_newest(&mut folded.civil_wars, MAX_RECORDS_PER_KIND);
    folded
}

/// 只保留 `list` 最新的 `cap` 条记录。
fn trim_to_newest<T>(list: &mut Vec<T>, cap: usize) {
    let excess = list.len().saturating_sub(cap);
    if excess > 0 {
        list.drain(..excess);
    }
}

/// 王朝事实归档到的实体：世界的 subject 区域。
pub fn world_subject(state: &WorldState) -> Option<EntityId> {
    crate::politics::world_subject(state)
}

/// 从 payload 块中读出一个 being 标识符，供下面的测试使用。
#[allow(dead_code)]
fn _being_at(payload: &[u8], offset: usize) -> Option<EntityId> {
    id_at(payload, offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_domain::{
        EntityId, EntityKind, EventActor, EventId, EventSequence, KindId, Payload, Tick, WorldId,
    };

    fn faction(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Faction, counter).expect("faction")
    }

    fn envelope(kind: &str, payload: &[u8]) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new("evt_1").expect("id"),
            WorldId::from_bytes([0; 16]),
            Tick::new(3),
            EventSequence::new(1),
            KindId::new(kind).expect("kind"),
            EventActor::System(crate::systems::dynasty_system::SYSTEM_ID),
            faction(1),
            Payload::new(payload.to_vec()),
            None,
        )
    }

    fn house() -> EntityId {
        faction(1)
    }

    #[test]
    fn the_phase_table_is_closed_and_round_trips() {
        for phase in DynastyPhase::ALL {
            assert_eq!(DynastyPhase::from_code(phase.code()), Some(phase));
            assert!(!phase.as_str().is_empty());
        }
        assert_eq!(DynastyPhase::from_code(4), None);
        assert!(DynastyPhase::Founding.is_living());
        assert!(!DynastyPhase::Extinct.is_living());
        for cause in DynastyCause::ALL {
            assert_eq!(DynastyCause::from_code(cause.code()), Some(cause));
        }
        assert_eq!(DynastyCause::from_code(5), None);
        for cause in MandateCause::ALL {
            assert_eq!(MandateCause::from_code(cause.code()), Some(cause));
        }
        assert_eq!(MandateCause::from_code(3), None);
    }

    #[test]
    fn an_ascension_round_trips_and_keeps_the_era_inside_the_table() {
        let ascension = Dynastic {
            faction: house(),
            era: 2,
            day: 40,
            power: 44,
        };
        assert_eq!(
            Dynastic::from_event(&envelope(EVENT_KIND_ASCENDED, &ascension.to_payload())),
            Some(ascension)
        );
        assert_eq!(ascension.era_name(), ERA_NAMES[2]);

        let mut broken = ascension.to_payload();
        broken[16] = u8::try_from(ERA_NAMES.len()).expect("fits");
        assert_eq!(
            Dynastic::from_event(&envelope(EVENT_KIND_ASCENDED, &broken)),
            None,
            "an era name outside the table is not a fact"
        );
    }

    #[test]
    fn the_cycle_only_runs_forward() {
        for from in DynastyPhase::ALL {
            for to in DynastyPhase::ALL {
                let turn = DynastyTurn {
                    faction: house(),
                    from,
                    to,
                    day: 4,
                    power: 55,
                };
                let expect = to > from && to != DynastyPhase::Founding;
                assert_eq!(
                    DynastyTurn::from_event(&envelope(EVENT_KIND_TURN, &turn.to_payload()))
                        .is_some(),
                    expect,
                    "{} -> {}",
                    from.as_str(),
                    to.as_str()
                );
            }
        }
    }

    #[test]
    fn a_mandate_fact_refuses_more_than_the_scale() {
        let mandate = Mandate {
            faction: house(),
            points: 77,
            cause: MandateCause::Growth,
            day: 12,
        };
        assert_eq!(
            Mandate::from_event(&envelope(EVENT_KIND_MANDATE, &mandate.to_payload())),
            Some(mandate)
        );

        let mut broken = mandate.to_payload();
        broken[16..18].copy_from_slice(&(MANDATE_MAX + 1).to_le_bytes());
        assert_eq!(
            Mandate::from_event(&envelope(EVENT_KIND_MANDATE, &broken)),
            None,
            "the mandate is a hundred-point scale"
        );
    }

    #[test]
    fn a_fall_needs_a_cause_that_is_not_the_prime() {
        for cause in DynastyCause::ALL {
            let fall = Fall {
                faction: house(),
                cause,
                day: 9,
            };
            let expect = cause != DynastyCause::Prime;
            assert_eq!(
                Fall::from_event(&envelope(EVENT_KIND_EXTINCT, &fall.to_payload())).is_some(),
                expect,
                "{}",
                cause.as_str()
            );
        }
    }

    #[test]
    fn a_succession_and_a_civil_war_name_two_houses() {
        let succession = Succession {
            from: faction(1),
            to: faction(2),
            day: 5,
        };
        assert_eq!(
            Succession::from_event(&envelope(EVENT_KIND_SUCCESSOR, &succession.to_payload())),
            Some(succession)
        );

        let war = CivilWar {
            winner: faction(2),
            loser: faction(1),
            day: 5,
        };
        assert_eq!(
            CivilWar::from_event(&envelope(EVENT_KIND_CIVIL_WAR, &war.to_payload())),
            Some(war)
        );

        let mut same = succession.to_payload();
        same[16..32].copy_from_slice(&faction(1).raw().to_le_bytes());
        assert_eq!(
            Succession::from_event(&envelope(EVENT_KIND_SUCCESSOR, &same)),
            None,
            "a house cannot succeed itself"
        );
    }

    #[test]
    fn the_mandate_grows_per_month_and_stops_at_the_scale() {
        assert_eq!(mandate_growth(0), 0);
        assert_eq!(mandate_growth(DAYS_PER_MONTH), MANDATE_GROWTH_PER_MONTH);
        assert_eq!(
            mandate_growth(DAYS_PER_MONTH * 3),
            MANDATE_GROWTH_PER_MONTH * 3
        );
        assert_eq!(
            mandate_growth(u32::MAX),
            MANDATE_MAX,
            "no amount of peace banks more than the scale allows"
        );
    }

    #[test]
    fn a_fold_reconstructs_the_signal_from_facts() {
        let ledger = DynastyLedger {
            ascensions: vec![Dynastic {
                faction: house(),
                era: 0,
                day: 0,
                power: 44,
            }],
            turns: vec![DynastyTurn {
                faction: house(),
                from: DynastyPhase::Founding,
                to: DynastyPhase::Flourishing,
                day: 300,
                power: 70,
            }],
            mandates: vec![Mandate {
                faction: house(),
                points: 50,
                cause: MandateCause::Growth,
                day: 300,
            }],
            ..DynastyLedger::default()
        };
        let signal = ledger.signal(house(), 70, 300).expect("a house in power");
        assert_eq!(signal.phase, DynastyPhase::Flourishing);
        assert_eq!(signal.mandate, 50);
        assert_eq!(signal.founded_power, 44);
        assert_eq!(signal.power_drop(), 0);
        assert!(signal.is_living());
        assert_eq!(ledger.current(), Some(house()));
    }

    #[test]
    fn the_founding_and_decline_thresholds_are_the_documented_ones() {
        assert!(can_found(FOUNDING_POWER, FOUNDING_TREASURY));
        assert!(!can_found(FOUNDING_POWER - 1, FOUNDING_TREASURY));
        assert!(!can_found(FOUNDING_POWER, FOUNDING_TREASURY - 1));
        assert!(can_flourish(FLOURISHING_POWER, FLOURISHING_MANDATE));
        assert!(!can_flourish(FLOURISHING_POWER - 1, FLOURISHING_MANDATE));

        assert_eq!(
            should_decline(70, 40, 100),
            Some(DynastyCause::PowerCollapse),
            "a thirty-point fall is decline"
        );
        assert_eq!(should_decline(70, 41, 100), None);
        assert_eq!(
            should_decline(70, 70, DECLINE_TREASURY - 1),
            Some(DynastyCause::EmptyTreasury)
        );
        assert_eq!(
            should_fall(EXTINCT_POWER - 1, 100, 50),
            Some(DynastyCause::PowerCollapse)
        );
        assert_eq!(should_fall(EXTINCT_POWER, 100, 50), None);
        assert_eq!(
            should_fall(EXTINCT_POWER, 100, 0),
            Some(DynastyCause::MandateExhausted)
        );
    }

    #[test]
    fn relief_needs_a_strong_mandate() {
        assert!(can_pay_relief(MANDATE_RELIEF_MIN));
        assert!(!can_pay_relief(MANDATE_RELIEF_MIN - 1));
        let cost = MANDATE_RELIEF_COST;
        let floor = MANDATE_RELIEF_MIN;
        assert!(cost < floor);
    }

    #[test]
    fn the_era_index_is_deterministic_and_inside_the_table() {
        for day in [0u32, 1, 7, 365, 9_999] {
            let era = era_for(day, house());
            assert!(usize::from(era) < ERA_NAMES.len());
            assert_eq!(era, era_for(day, house()));
        }
    }

    #[test]
    fn the_trim_keeps_the_newest_records() {
        let mut list: Vec<u32> = (0..(MAX_RECORDS_PER_KIND as u32 + 3)).collect();
        trim_to_newest(&mut list, MAX_RECORDS_PER_KIND);
        assert_eq!(list.len(), MAX_RECORDS_PER_KIND);
        assert_eq!(list.first(), Some(&3));
    }
}
