//! 体育、英雄与传说事实：赛事、冠军与英雄的陨落（CAP-064）。
//!
//! # 本模块是什么，不是什么
//!
//! [`crate::systems::sports_system`] 背后的事实层。它把旧项目的
//! `culture/SportsCompetitionEngine.ts` 与 `military/HeroEngine.ts` 移植为
//! *叙事日志中的记录*：一场赛事、它册封的冠军、一位英雄的觉醒、
//! 一桩英雄事迹与一次英雄陨落。不新增任何 [`crate::state::WorldState`] 字段，
//! 世界 schema 仍停在版本 5。
//!
//! # 两条验收标准，以及它们在哪里被强制执行
//!
//! CAP-064 按「赛果确定」与「英雄状态与死亡一致」判定。
//!
//! * **赛果是确定的。** 旧引擎用 `candidates[floor(rand * len)]` 抽签决定
//!   节庆赛事的冠军——一次忽略参赛者是谁的均匀随机抽取，所以同一个世界上
//!   的同一场节庆可能册封任何人。[`contest`] 把它换成对
//!   状态实际携带之物的纯整数打分（一个 being 的活力与
//!   它的饥饿），加上一条明示的决胜规则（分数更高者胜，其次 [`EntityId`] 更小者胜）。
//!   给定同一状态、同一赛事种类与同一天，胜者总是同一个 being，且
//!   [`Tournament::from_event`] 会拒绝自身分数列无法重新推导的记录。
//! * **英雄的状态与其死亡一致。** 英雄生命周期就是那张全表
//!   [`hero_transition`] —— `Unawakened → Awakened → Fallen`，两条边，别无其他 —— 且
//!   系统在每次写入前都会询问它。[`HeroLedger::is_fallen`] 是对日志的一次折叠，所以
//!   已陨落的英雄不能在更晚的日子得到新事迹：[`HeroLedger::deeds_after_fall`] 是
//!   审计者用来证明此事的查询，而在这里它是被校验的，不是被信任的。
//!
//! # 确定性
//!
//! 不用时钟、不用浮点、不用 [`std::collections::HashMap`]。being 按
//! [`std::collections::BTreeMap`] 顺序遍历，每个分数都是 `i64` 整数运算，每个
//! 标识符都是对日期与身份字节的 FNV-1a。

use std::collections::BTreeMap;

use world_domain::{EntityId, Tick};

use crate::state::WorldState;

/// 一场赛事的事实种类。
///
/// # 错误
///
/// 当种类字符串不是合法的 [`world_domain::KindId`] 时，返回
/// [`world_domain::DomainError`]。
pub fn tournament_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TOURNAMENT)
}

/// 一次册封的事实种类。
///
/// # 错误
///
/// 见 [`tournament_kind`]。
pub fn champion_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_CHAMPION)
}

/// 一次觉醒的事实种类。
///
/// # 错误
///
/// 见 [`tournament_kind`]。
pub fn awakened_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_AWAKENED)
}

/// 一桩事迹的事实种类。
///
/// # 错误
///
/// 见 [`tournament_kind`]。
pub fn deed_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_DEED)
}

/// 一次陨落的事实种类。
///
/// # 错误
///
/// 见 [`tournament_kind`]。
pub fn fallen_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_FALLEN)
}

/// 事实种类：一场赛事被举办并被赢下。
pub const EVENT_KIND_TOURNAMENT: &str = "sports.tournament";
/// 事实种类：一场赛事的冠军被册封。
pub const EVENT_KIND_CHAMPION: &str = "sports.champion_crowned";
/// 事实种类：一个 being 觉醒为英雄。
pub const EVENT_KIND_AWAKENED: &str = "hero.awakened";
/// 事实种类：一位英雄立下一桩事迹。
pub const EVENT_KIND_DEED: &str = "hero.deed";
/// 事实种类：一位英雄陨落。
pub const EVENT_KIND_FALLEN: &str = "hero.fallen";

/// 本模块所响应的 `being.died` 事实。
pub const EVENT_KIND_DEATH: &str = "being.died";

/// 账本向前回读多远，按本地年计。
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// 一个世界在其近期记录中保留多少场赛事（旧 `MAX_TOURNAMENTS`）。
pub const MAX_TOURNAMENTS: usize = 50;
/// 一个世界同一时间最多能容纳多少位英雄。
pub const MAX_HEROES: usize = 8;
/// 一位英雄可达到的最高传说度（旧 `LEGEND_MAX`）。
pub const LEGEND_MAX: u8 = 100;
/// 一位英雄觉醒时带有的传说度。
pub const LEGEND_AWAKENED: u8 = 30;
/// 一次突破增加的传说度（旧 `LEGEND_BREAKTHROUGH_GAIN`）。
pub const LEGEND_BREAKTHROUGH_GAIN: u8 = 8;
/// 一次战功增加的传说度（旧 `LEGEND_WAR_MERIT_GAIN`）。
pub const LEGEND_WAR_MERIT_GAIN: u8 = 12;
/// 一件非凡作品增加的传说度（旧 `LEGEND_WORK_GAIN`）。
pub const LEGEND_WORK_GAIN: u8 = 6;
/// 达到或超过此传说度时，英雄的陨落即为史诗（旧 `EPIC_LEGEND_THRESHOLD`）。
pub const EPIC_LEGEND_THRESHOLD: u8 = 80;
/// 一次突破使 being 觉醒为英雄的概率（基点，旧 `0.3`）。
pub const AWAKEN_BP: i64 = 3_000;
/// 一个世纪最多能容纳多少位天选者（旧 `CHOSEN_ONE_PER_CENTURY_MAX`）。
pub const CHOSEN_ONE_PER_CENTURY_MAX: usize = 2;
/// 一个世纪包含多少个本地年。
pub const YEARS_PER_CENTURY: u32 = 100;

/// 一场节庆举办赛事的概率（基点，旧 `0.6`）。
pub const TOURNAMENT_BP: i64 = 6_000;
/// 一场赛事之后册封冠军的概率（基点，旧 `0.3`）。
pub const CROWN_BP: i64 = 3_000;

/// 一个 tick 最多能举办多少场赛事。
pub const MAX_TOURNAMENTS_PER_TICK: usize = 1;
/// 一个 tick 最多能追加多少次册封。
pub const MAX_CROWNS_PER_TICK: usize = 1;
/// 一个 tick 最多能追加多少次觉醒。
pub const MAX_AWAKENINGS_PER_TICK: usize = 1;
/// 一个 tick 最多能追加多少桩事迹。
pub const MAX_DEEDS_PER_TICK: usize = 2;
/// 一个 tick 最多能追加多少次陨落。
pub const MAX_FALLS_PER_TICK: usize = 2;

/// [`Tournament`] 载荷的长度：赛事 id(8) 种类(1) 冠军(16) 胜者分数(8)
/// 亚军(16) 亚军分数(8) 地区(16) 日期(4)。
pub const TOURNAMENT_LEN: usize = 8 + 1 + 16 + 8 + 16 + 8 + 16 + 4;
/// 最大的 [`Tournament`] 载荷。
pub const MAX_TOURNAMENT_PAYLOAD_LEN: usize = TOURNAMENT_LEN;
/// 一个 [`Champion`] 载荷的长度。
pub const CHAMPION_LEN: usize = 16 + 8 + 4;
/// 最大的 [`Champion`] 载荷。
pub const MAX_CHAMPION_PAYLOAD_LEN: usize = CHAMPION_LEN;
/// 一个 [`Awakening`] 载荷的长度。
pub const AWAKENING_LEN: usize = 16 + 1 + 4;
/// 最大的 [`Awakening`] 载荷。
pub const MAX_AWAKENING_PAYLOAD_LEN: usize = AWAKENING_LEN;
/// 一个 [`Deed`] 载荷的长度。
pub const DEED_LEN: usize = 16 + 1 + 4;
/// 最大的 [`Deed`] 载荷。
pub const MAX_DEED_PAYLOAD_LEN: usize = DEED_LEN;
/// 一个 [`Fall`] 载荷的长度。
pub const FALL_LEN: usize = 16 + 1 + 1 + 4;
/// 最大的 [`Fall`] 载荷。
pub const MAX_FALL_PAYLOAD_LEN: usize = FALL_LEN;

/// 赛事属于哪一种竞赛。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Contest {
    /// 竞速。
    Race,
    /// 射箭。
    Archery,
    /// 摔跤。
    Wrestling,
    /// 骑马。
    Riding,
}

impl Contest {
    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Race => 0,
            Self::Archery => 1,
            Self::Wrestling => 2,
            Self::Riding => 3,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Race),
            1 => Some(Self::Archery),
            2 => Some(Self::Wrestling),
            3 => Some(Self::Riding),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Race => "race",
            Self::Archery => "archery",
            Self::Wrestling => "wrestling",
            Self::Riding => "riding",
        }
    }

    /// 每个变体，按字节码顺序。
    pub const ALL: [Self; 4] = [Self::Race, Self::Archery, Self::Wrestling, Self::Riding];
}

/// 一个 being 属于哪一种英雄。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeroKind {
    /// 一名战士。
    Warrior,
    /// 一名学者。
    Scholar,
    /// 一位先知。
    Prophet,
    /// 一位天命之子。
    ChosenOne,
}

impl HeroKind {
    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Warrior => 0,
            Self::Scholar => 1,
            Self::Prophet => 2,
            Self::ChosenOne => 3,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Warrior),
            1 => Some(Self::Scholar),
            2 => Some(Self::Prophet),
            3 => Some(Self::ChosenOne),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Warrior => "warrior",
            Self::Scholar => "scholar",
            Self::Prophet => "prophet",
            Self::ChosenOne => "chosen_one",
        }
    }

    /// 每个变体，按字节码顺序。
    pub const ALL: [Self; 4] = [Self::Warrior, Self::Scholar, Self::Prophet, Self::ChosenOne];
}

/// 一位英雄做过什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DeedKind {
    /// 修炼上的一次突破。
    Breakthrough,
    /// 一份战功。
    WarMerit,
    /// 一件非凡作品。
    NotableWork,
    /// 一顶冠军桂冠。
    Champion,
}

impl DeedKind {
    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Breakthrough => 0,
            Self::WarMerit => 1,
            Self::NotableWork => 2,
            Self::Champion => 3,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Breakthrough),
            1 => Some(Self::WarMerit),
            2 => Some(Self::NotableWork),
            3 => Some(Self::Champion),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Breakthrough => "breakthrough",
            Self::WarMerit => "war_merit",
            Self::NotableWork => "notable_work",
            Self::Champion => "champion",
        }
    }

    /// 这桩事迹增加的传说度。
    pub const fn legend_gain(self) -> u8 {
        match self {
            Self::Breakthrough => LEGEND_BREAKTHROUGH_GAIN,
            Self::WarMerit => LEGEND_WAR_MERIT_GAIN,
            Self::NotableWork => LEGEND_WORK_GAIN,
            Self::Champion => LEGEND_WORK_GAIN,
        }
    }

    /// 每个变体，按字节码顺序。
    pub const ALL: [Self; 4] = [
        Self::Breakthrough,
        Self::WarMerit,
        Self::NotableWork,
        Self::Champion,
    ];
}

/// 就日志所能判定的范围而言，一位英雄的状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeroState {
    /// 还不是英雄。
    Unawakened,
    /// 一位在世的英雄。
    Awakened,
    /// 一位已死的英雄。
    Fallen,
}

impl HeroState {
    /// 稳定的字节码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Unawakened => 0,
            Self::Awakened => 1,
            Self::Fallen => 2,
        }
    }

    /// 解码字节码；不在闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Unawakened),
            1 => Some(Self::Awakened),
            2 => Some(Self::Fallen),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unawakened => "unawakened",
            Self::Awakened => "awakened",
            Self::Fallen => "fallen",
        }
    }
}

/// 英雄生命周期表。
///
/// 恰好两条边：一个 being 觉醒，一位已觉醒的英雄陨落。没有复活、没有
/// 第二次觉醒，也没有不经觉醒的陨落，这就是作为转移规则的
/// 「英雄状态与死亡一致」的全部含义：状态只能向前推进，且系统在每次写入前都会询问
/// 这张表。
pub const fn hero_transition(from: HeroState, to: HeroState) -> bool {
    matches!(
        (from, to),
        (HeroState::Unawakened, HeroState::Awakened) | (HeroState::Awakened, HeroState::Fallen)
    )
}

/// 一场已提交的赛事。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Tournament {
    /// 这场赛事的稳定标识符。
    pub tournament_id: u64,
    /// 它是哪一项竞赛。
    pub contest: Contest,
    /// 谁赢了它。
    pub champion: EntityId,
    /// 胜者的分数，即由 [`contest_score`] 重新推导所得。
    pub winner_score: i64,
    /// 谁得了第二名。
    pub runner_up: EntityId,
    /// 亚军的分数。
    pub runner_up_score: i64,
    /// 它在哪个地区举办。
    pub region: EntityId,
    /// 本地日。
    pub day: u32,
}

impl Tournament {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TOURNAMENT_LEN);
        payload.extend_from_slice(&self.tournament_id.to_le_bytes());
        payload.push(self.contest.code());
        payload.extend_from_slice(&self.champion.raw().to_le_bytes());
        payload.extend_from_slice(&self.winner_score.to_le_bytes());
        payload.extend_from_slice(&self.runner_up.raw().to_le_bytes());
        payload.extend_from_slice(&self.runner_up_score.to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条赛事事实；种类、长度或任一取值不对时返回 `None`。
    ///
    /// # 结果必须是一个结果
    ///
    /// 除非胜者分数至少等于亚军分数、两者是不同的 being，且胜者没有
    /// 以高于并列亚军可允许值的标识符取胜，否则拒绝该记录。这正是
    /// 「赛果确定」的结构那一半：一场赛事若自身的列描述了不可能的结果，
    /// 它就不是事实。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_TOURNAMENT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != TOURNAMENT_LEN {
            return None;
        }
        let champion = EntityId::from_raw(u128::from_le_bytes(block(payload, 9))).ok()?;
        let winner_score = i64::from_le_bytes(word(payload, 25));
        let runner_up = EntityId::from_raw(u128::from_le_bytes(block(payload, 33))).ok()?;
        let runner_up_score = i64::from_le_bytes(word(payload, 49));
        if champion == runner_up {
            return None;
        }
        if winner_score < runner_up_score {
            return None;
        }
        if winner_score == runner_up_score && champion.raw() >= runner_up.raw() {
            // 决胜规则只在 `contest` 里声明一次：更小的标识符获胜。与之相悖的记录
            // 描述的是一个本模块绝不可能产出的结果。
            return None;
        }
        Some(Self {
            tournament_id: u64::from_le_bytes(word(payload, 0)),
            contest: Contest::from_code(payload[8])?,
            champion,
            winner_score,
            runner_up,
            runner_up_score,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 57))).ok()?,
            day: u32::from_le_bytes(word4(payload, 73)),
        })
    }

    /// 这条记录是否就是 [`contest`] 在其当天重新推导出的结果。
    pub fn is_reproducible(&self, state: &WorldState) -> bool {
        match contest(state, self.contest, self.day) {
            Some(derived) => {
                derived.champion == self.champion
                    && derived.winner_score == self.winner_score
                    && derived.runner_up == self.runner_up
                    && derived.runner_up_score == self.runner_up_score
                    && derived.region == self.region
            }
            None => false,
        }
    }
}

/// 一场竞赛的结果，即从状态重新推导所得。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContestResult {
    /// 它是哪一项竞赛。
    pub contest: Contest,
    /// 谁赢了。
    pub champion: EntityId,
    /// 胜者的分数。
    pub winner_score: i64,
    /// 谁得了第二名。
    pub runner_up: EntityId,
    /// 亚军的分数。
    pub runner_up_score: i64,
    /// 在哪里举办。
    pub region: EntityId,
    /// 本地日。
    pub day: u32,
}

/// 一次冠军册封。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Champion {
    /// 被册封的 being。
    pub being: EntityId,
    /// 赢得这顶桂冠的赛事。
    pub tournament_id: u64,
    /// 本地日。
    pub day: u32,
}

impl Champion {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CHAMPION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.tournament_id.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条册封事实；种类或长度不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CHAMPION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CHAMPION_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            tournament_id: u64::from_le_bytes(word(payload, 16)),
            day: u32::from_le_bytes(word4(payload, 24)),
        })
    }
}

/// 一位英雄的一次觉醒。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Awakening {
    /// 那个 being。
    pub being: EntityId,
    /// 它成为了哪一种英雄。
    pub kind: HeroKind,
    /// 本地日。
    pub day: u32,
}

impl Awakening {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(AWAKENING_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条觉醒事实；种类或长度不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_AWAKENED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != AWAKENING_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: HeroKind::from_code(payload[16])?,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// 一位英雄的一桩事迹。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Deed {
    /// 那位英雄。
    pub being: EntityId,
    /// 它做了什么。
    pub kind: DeedKind,
    /// 本地日。
    pub day: u32,
}

impl Deed {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(DEED_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条事迹事实；种类或长度不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_DEED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != DEED_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            kind: DeedKind::from_code(payload[16])?,
            day: u32::from_le_bytes(word4(payload, 17)),
        })
    }
}

/// 一位英雄的一次陨落。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Fall {
    /// 那位英雄。
    pub being: EntityId,
    /// 它当时已达到的传说度。
    pub legend: u8,
    /// 这次陨落是否为史诗。
    pub epic: bool,
    /// 本地日。
    pub day: u32,
}

impl Fall {
    /// 把这条事实编码为载荷字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(FALL_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.push(self.legend);
        payload.push(u8::from(self.epic));
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条陨落事实；种类、长度或任一取值不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_FALLEN {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != FALL_LEN {
            return None;
        }
        let legend = payload[16];
        if legend > LEGEND_MAX {
            return None;
        }
        let epic = payload[17] != 0;
        if epic != (legend >= EPIC_LEGEND_THRESHOLD) {
            // `epic` 由传说度推导，从不自行选择：一条与其
            // 自身阈值相矛盾的记录即为损坏。
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            legend,
            epic,
            day: u32::from_le_bytes(word4(payload, 18)),
        })
    }
}

/// `now` 时可见的体育与英雄事实。
#[derive(Debug, Clone, Default)]
pub struct SportsLedger {
    /// 按标识符索引的每一场赛事。
    pub tournaments: BTreeMap<u64, Tournament>,
    /// 每一次册封，按提交顺序。
    pub crowns: Vec<Champion>,
    /// 按 being 索引的每一次觉醒。
    pub heroes: BTreeMap<EntityId, Awakening>,
    /// 每一桩事迹，按提交顺序。
    pub deeds: Vec<Deed>,
    /// 按 being 索引的每一次陨落。
    pub falls: BTreeMap<EntityId, Fall>,
}

impl SportsLedger {
    /// `being` 作为英雄的状态。
    pub fn state_of(&self, being: EntityId) -> HeroState {
        if self.falls.contains_key(&being) {
            return HeroState::Fallen;
        }
        if self.heroes.contains_key(&being) {
            return HeroState::Awakened;
        }
        HeroState::Unawakened
    }

    /// `being` 是否曾被册封为冠军。
    pub fn is_champion(&self, being: EntityId) -> bool {
        self.crowns.iter().any(|crown| crown.being == being)
    }

    /// `being` 是否已经陨落。
    pub fn is_fallen(&self, being: EntityId) -> bool {
        self.falls.contains_key(&being)
    }

    /// `being` 在本地日 `day` 已达到的传说度。
    ///
    /// 派生之物，从不回写：觉醒设定下限，每桩事迹各加上自己的
    /// 增量，并以 [`LEGEND_MAX`] 封顶。不是英雄的 being 没有传说度。
    pub fn legend_at(&self, being: EntityId, day: u32) -> Option<u8> {
        let awakening = self.heroes.get(&being)?;
        if day < awakening.day {
            return None;
        }
        let mut legend = LEGEND_AWAKENED;
        for deed in &self.deeds {
            if deed.being == being && deed.day >= awakening.day && deed.day <= day {
                legend = legend
                    .saturating_add(deed.kind.legend_gain())
                    .min(LEGEND_MAX);
            }
        }
        Some(legend)
    }

    /// `being` 在其陨落之后写下的事迹，按日期升序。
    ///
    /// 这是「英雄状态与死亡一致」背后的查询：空答案正是
    /// 没有任何已死英雄被赋予更晚事迹的证据。
    pub fn deeds_after_fall(&self, being: EntityId) -> Vec<Deed> {
        let Some(fall) = self.falls.get(&being).copied() else {
            return Vec::new();
        };
        self.deeds
            .iter()
            .copied()
            .filter(|deed| deed.being == being && deed.day > fall.day)
            .collect()
    }

    /// 日志中是否有任何英雄在陨落之后被写入了事迹。
    pub fn any_deed_after_fall(&self) -> bool {
        self.falls
            .keys()
            .copied()
            .any(|being| !self.deeds_after_fall(being).is_empty())
    }

    /// 在自本地年 `century_start` 起的那个世纪内觉醒的天选者。
    pub fn chosen_ones_in_century(
        &self,
        days_per_year: u32,
        century_start_year: u32,
    ) -> Vec<Awakening> {
        let start_day = century_start_year.saturating_mul(days_per_year);
        let end_day = century_start_year
            .saturating_add(YEARS_PER_CENTURY)
            .saturating_mul(days_per_year);
        self.heroes
            .values()
            .copied()
            .filter(|awakening| awakening.kind == HeroKind::ChosenOne)
            .filter(|awakening| awakening.day >= start_day && awakening.day < end_day)
            .collect()
    }

    /// 在 `region` 举办的赛事，按标识符升序。
    pub fn tournaments_in(&self, region: EntityId) -> Vec<Tournament> {
        self.tournaments
            .values()
            .copied()
            .filter(|tournament| tournament.region == region)
            .collect()
    }
}

/// `being` 在本地日 `day` 于 `contest` 中会拿到的分数。
///
/// 分数就是「赛果确定」的全部：对状态所携带之物的纯整数运算。活力
/// 权重最大，饥饿的 being 竞技表现更差；竞赛种类会挪动这两个权重，所以
/// 四项竞赛并不总是册封同一个人。日期只作为对 being 自身身份的一次微小
/// 稳定扰动而进入，这使冠军不会成为一个常数，同时又
/// 保持完全可复现。
pub fn contest_score(state: &WorldState, being: EntityId, contest: Contest, day: u32) -> i64 {
    let Some(record) = state.society.beings.get(&being) else {
        return i64::MIN;
    };
    let vigour = i64::from(record.energy.get().clamp(0, 10_000));
    let hunger = i64::from(record.hunger.get().clamp(0, 10_000));
    let stamina = vigour.saturating_sub(hunger / 4);
    let talent = i64::try_from((being.raw() ^ u128::from(day)) % 1_000).unwrap_or(0);
    match contest {
        Contest::Race => stamina.saturating_mul(10).saturating_add(talent),
        Contest::Archery => stamina
            .saturating_mul(9)
            .saturating_add(talent.saturating_mul(3) / 2),
        Contest::Wrestling => stamina.saturating_mul(11).saturating_add(talent / 2),
        Contest::Riding => stamina
            .saturating_mul(8)
            .saturating_add(talent.saturating_mul(2)),
    }
}

/// 在 `day` 于世界上活着的 being 之间举办 `contest`。
///
/// # 决胜规则
///
/// 胜者是分数最高者，分数相等时取 [`EntityId`] 最小者。两条规则都只
/// 在这里声明、别处再无：[`Tournament::from_event`] 会拒绝违反它们的记录，
/// 所以日志不可能包含这个函数不会产出的结果。
pub fn contest(state: &WorldState, contest: Contest, day: u32) -> Option<ContestResult> {
    let mut scored: Vec<(EntityId, i64)> = Vec::new();
    for being in state.society.beings.values() {
        if !being.alive {
            continue;
        }
        scored.push((being.id, contest_score(state, being.id, contest, day)));
    }
    if scored.len() < 2 {
        // 一场竞赛至少需要两名参赛者。
        return None;
    }
    scored.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.raw().cmp(&right.0.raw())));
    let (champion, winner_score) = scored[0];
    let (runner_up, runner_up_score) = scored[1];
    // 竞赛在冠军所在的地方举办；若冠军不属于任何地方，则回退到
    // 最小的地区，这样即使冠军无处立身，事实仍有一个实体可依附。
    let region = state
        .society
        .beings
        .get(&champion)
        .and_then(|being| state.physical.locations.get(&being.location))
        .map(|place| place.region)
        .or_else(|| state.physical.regions.keys().next().copied())?;
    Some(ContestResult {
        contest,
        champion,
        winner_score,
        runner_up,
        runner_up_score,
        region,
        day,
    })
}

/// 某一天节庆会举办的那项竞赛，由日期推导。
///
/// 旧引擎随机挑选竞赛种类。节庆的竞赛是本地年的稳定函数，
/// 所以同一场节庆永远是同一项运动。
pub const fn contest_for_year(year: u32) -> Contest {
    Contest::ALL[(year % Contest::ALL.len() as u32) as usize]
}

/// 一个 being 会觉醒为哪一种英雄，由其身份与最强驱动力推导。
///
/// 旧引擎在资质与魅力阈值之间做选择。状态里两者都没有，所以
/// 种类是 being 身份的一个稳定函数：同一个 being 永远是同一位英雄。
pub const fn hero_kind_for(being: EntityId) -> HeroKind {
    HeroKind::ALL[(being.raw() % HeroKind::ALL.len() as u128) as usize]
}

/// 在 `region` 于本地日 `day` 举办的赛事的稳定标识符。
pub const fn tournament_id_for(day: u32, region: EntityId) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    hash ^= day as u64;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= (region.raw() as u64) & 0xffff_ffff;
    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    hash ^= 0x544f_5552;
    hash.wrapping_mul(0x0000_0100_0000_01b3)
}

/// 一个 being 是否有足够的地位觉醒：它必须活着且不挨饿。
///
/// 旧引擎的资质与魅力阈值在状态里没有对应物；活力才是它拥有的东西，
/// 所以 being 只有在仍能行动时才会觉醒。
pub fn may_awaken(state: &WorldState, being: EntityId) -> bool {
    let Some(record) = state.society.beings.get(&being) else {
        return false;
    };
    record.alive && record.hunger.get() < 9_000 && record.energy.get() >= 5_000
}

/// 本 tick 可以立下事迹的英雄，按升序。
pub fn deed_candidates(state: &WorldState, ledger: &SportsLedger) -> Vec<EntityId> {
    let mut candidates = Vec::new();
    for being in ledger.heroes.keys().copied() {
        if ledger.state_of(being) != HeroState::Awakened {
            continue;
        }
        if !state.society.beings.contains_key(&being) {
            continue;
        }
        candidates.push(being);
        if candidates.len() >= MAX_DEEDS_PER_TICK {
            break;
        }
    }
    candidates
}

/// 死亡尚未被日志记录的英雄，按升序。
pub fn fall_candidates(state: &WorldState, ledger: &SportsLedger) -> Vec<EntityId> {
    let mut candidates = Vec::new();
    for being in ledger.heroes.keys().copied() {
        if ledger.is_fallen(being) {
            continue;
        }
        let dead = state
            .society
            .beings
            .get(&being)
            .is_some_and(|record| !record.alive);
        if !dead {
            continue;
        }
        candidates.push(being);
        if candidates.len() >= MAX_FALLS_PER_TICK {
            break;
        }
    }
    candidates
}

/// 从叙事日志中的事实重建体育账本。
///
/// # 一个永久核心与一段有界流量
///
/// 赛事、觉醒与陨落是**永久的**：它们带键，每个标识符或每个 being 至多一行，
/// [`crate::state::WorldState`] 永不遗忘它们。一位英雄的觉醒若跌出滚动窗口，
/// 就会看起来从未觉醒，进而可能第二次觉醒；一次陨落若跌出全区，
/// 一位已死的英雄就会再次立下事迹。
///
/// 册封与事迹则是**流量** —— 日志中无界的那部分 —— 所以只
/// 在 [`LEDGER_WINDOW_YEARS`] 范围内读取。
pub fn ledger(state: &WorldState, now: Tick) -> SportsLedger {
    let mut ledger = SportsLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(crate::culture::ticks_per_year(state)));
    for event in state.narrative.folded_events() {
        let inside_window = event.tick().get() >= window_start;
        if let Some(tournament) = Tournament::from_event(event) {
            ledger
                .tournaments
                .insert(tournament.tournament_id, tournament);
        } else if let Some(awakening) = Awakening::from_event(event) {
            ledger.heroes.insert(awakening.being, awakening);
        } else if let Some(fall) = Fall::from_event(event) {
            ledger.falls.insert(fall.being, fall);
        } else if !inside_window {
            continue;
        } else if let Some(crown) = Champion::from_event(event) {
            ledger.crowns.push(crown);
        } else if let Some(deed) = Deed::from_event(event) {
            ledger.deeds.push(deed);
        }
    }
    ledger
}

/// 从载荷中读取一个 8 字节小端字。
fn word(payload: &[u8], offset: usize) -> [u8; 8] {
    let mut out = [0u8; 8];
    out.copy_from_slice(&payload[offset..offset + 8]);
    out
}

/// 从载荷中读取一个 4 字节小端字。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从载荷中读取一个 16 字节的标识符。
fn block(payload: &[u8], offset: usize) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(&payload[offset..offset + 16]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use world_domain::{
        BasisPoints, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams, KindId,
        Payload, SystemId, WorldId,
    };

    use crate::state::{Being, Location, Physical, Region};

    fn entity(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity")
    }

    fn being(counter: u128) -> EntityId {
        entity(EntityKind::Being, counter)
    }

    fn region(counter: u128) -> EntityId {
        entity(EntityKind::Region, counter)
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(27)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    /// 一个世界，含一个地区、一个地点，以及给定的（计数器、饥饿、能量、活着）being。
    fn world(beings: &[(u128, i32, i32, bool)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.world_seed = 36;
        let region_id = region(1);
        let place_id = entity(EntityKind::Location, 1);
        state.physical = Physical {
            celestial: Default::default(),
            primary_planet: None,
            regions: BTreeMap::from([(
                region_id,
                Region {
                    id: region_id,
                    name: "north".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(100_000),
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
                    food_stock: Grams::new(50_000),
                    food_capacity: Grams::new(100_000),
                    regen_per_tick: Grams::ZERO,
                },
            )]),
            cities: std::collections::BTreeMap::new(),
        };
        for (counter, hunger, energy, alive) in beings {
            let id = being(*counter);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being {counter}"),
                    location: place_id,
                    hunger: BasisPoints::new(*hunger),
                    energy: BasisPoints::new(*energy),
                    alive: *alive,
                },
            );
        }
        state
    }

    #[test]
    fn every_sport_and_hero_code_is_dense_and_closed() {
        for (index, value) in Contest::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Contest::from_code(index as u8), Some(value));
        }
        assert_eq!(Contest::from_code(4), None);
        for (index, value) in HeroKind::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(HeroKind::from_code(index as u8), Some(value));
        }
        assert_eq!(HeroKind::from_code(4), None);
        for (index, value) in DeedKind::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(DeedKind::from_code(index as u8), Some(value));
        }
        assert_eq!(DeedKind::from_code(4), None);
        for (index, value) in [
            HeroState::Unawakened,
            HeroState::Awakened,
            HeroState::Fallen,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(value.code(), index as u8);
            assert_eq!(HeroState::from_code(index as u8), Some(value));
        }
        assert_eq!(HeroState::from_code(3), None);
    }

    #[test]
    fn the_hero_table_is_exhaustive_and_has_exactly_two_edges() {
        let states = [
            HeroState::Unawakened,
            HeroState::Awakened,
            HeroState::Fallen,
        ];
        let mut legal = Vec::new();
        for from in states {
            for to in states {
                if hero_transition(from, to) {
                    legal.push((from, to));
                }
            }
        }
        assert_eq!(
            legal,
            vec![
                (HeroState::Unawakened, HeroState::Awakened),
                (HeroState::Awakened, HeroState::Fallen),
            ],
            "the hero lifecycle must be forward-only, with exactly two edges"
        );
        for state in states {
            assert!(
                !hero_transition(state, state),
                "no hero state may transition to itself"
            );
        }
        // 该能力据以判定的各项性质，以拒绝的形式陈述。
        assert!(
            !hero_transition(HeroState::Fallen, HeroState::Awakened),
            "a fallen hero must never rise again"
        );
        assert!(
            !hero_transition(HeroState::Unawakened, HeroState::Fallen),
            "nobody falls as a hero without having awakened"
        );
    }

    /// 一个分数齐平的赛场由更小的标识符赢下，而这一选择是从
    /// 状态读出的，不是从 being 恰好排在映射（map）中的顺序读出的。
    #[test]
    fn a_level_field_is_won_by_the_lower_identifier_everywhere() {
        // being 2 与 8 在第二天的竞速中分数相同：8 拥有的那一点活力
        // 恰好被它的十点天赋抵消，所以只有明示的决胜规则才能
        // 将二者分开。
        let state = world(&[
            (2, 0, 9_000, true),
            (8, 0, 8_999, true),
            (5, 0, 1_000, true),
        ]);
        let result = contest(&state, Contest::Race, 2).expect("a field of three");
        assert_eq!(
            result.winner_score, result.runner_up_score,
            "the fixture must produce a level field to exercise the tie-break"
        );
        assert_eq!(
            result.champion,
            being(2),
            "the lower identifier must win a level field"
        );
        assert_eq!(result.runner_up, being(8));

        // 把映射（map）以相反顺序填充，得到的结果相同：规则中没有什么
        // 可以依赖插入顺序或遍历顺序。
        let mut reversed = WorldState::default();
        reversed.meta.world_seed = state.meta.world_seed;
        reversed.physical = state.physical.clone();
        for (id, record) in state.society.beings.iter().rev() {
            reversed.society.beings.insert(*id, record.clone());
        }
        for contest_kind in Contest::ALL {
            let forward = contest(&state, contest_kind, 2).expect("a field of three");
            let backward = contest(&reversed, contest_kind, 2).expect("a field of three");
            assert_eq!(
                forward, backward,
                "the result must not depend on the order the beings were inserted"
            );
            if forward.winner_score == forward.runner_up_score {
                assert!(
                    forward.champion.raw() < forward.runner_up.raw(),
                    "a level field is always won by the lower identifier"
                );
            }
        }
    }

    #[test]
    fn a_contest_result_is_reproducible_and_the_tie_break_is_stated() {
        let state = world(&[
            (1, 0, 9_000, true),
            (2, 0, 9_000, true),
            (3, 100, 500, true),
            (4, 0, 9_500, false),
        ]);
        for contest_kind in Contest::ALL {
            for day in [0u32, 1, 359, 1_000] {
                let first = contest(&state, contest_kind, day).expect("a field of two or more");
                let second = contest(&state, contest_kind, day).expect("a field of two or more");
                assert_eq!(first, second, "the same state must reach the same result");
                // 已死的 being 永不胜出。
                assert_ne!(first.champion, being(4));
                assert_ne!(first.runner_up, being(4));
                // 各分数列与记录的标识符相符。
                assert_eq!(
                    first.winner_score,
                    contest_score(&state, first.champion, contest_kind, day)
                );
                assert_eq!(
                    first.runner_up_score,
                    contest_score(&state, first.runner_up, contest_kind, day)
                );
                assert!(first.winner_score >= first.runner_up_score);
                if first.winner_score == first.runner_up_score {
                    assert!(
                        first.champion.raw() < first.runner_up.raw(),
                        "on a tie the lower identifier wins"
                    );
                }
            }
        }
        // 只有一人的赛场不是竞赛。
        let lonely = world(&[(1, 0, 9_000, true)]);
        assert_eq!(contest(&lonely, Contest::Race, 0), None);
    }

    #[test]
    fn a_tournament_payload_round_trips_and_refuses_an_impossible_result() {
        let state = world(&[(1, 0, 9_000, true), (2, 0, 8_000, true)]);
        let result = contest(&state, Contest::Wrestling, 42).expect("a result");
        let tournament = Tournament {
            tournament_id: tournament_id_for(42, result.region),
            contest: result.contest,
            champion: result.champion,
            winner_score: result.winner_score,
            runner_up: result.runner_up,
            runner_up_score: result.runner_up_score,
            region: result.region,
            day: 42,
        };
        let event = envelope(
            EVENT_KIND_TOURNAMENT,
            1,
            tournament.champion,
            tournament.to_payload(),
        );
        assert_eq!(Tournament::from_event(&event), Some(tournament));
        assert!(tournament.is_reproducible(&state), "the record re-derives");
        assert!(tournament.to_payload().len() <= MAX_TOURNAMENT_PAYLOAD_LEN);

        // 胜者分数低于亚军的，不是结果。
        let inverted = Tournament {
            winner_score: tournament.runner_up_score - 1,
            ..tournament
        };
        assert_eq!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                2,
                tournament.champion,
                inverted.to_payload()
            )),
            None,
            "a tournament whose winner scored less is refused"
        );
        // 由更大的标识符赢下的并列，同样不是结果。
        let cheat = Tournament {
            winner_score: tournament.runner_up_score,
            champion: being(2),
            runner_up: being(1),
            ..tournament
        };
        assert_eq!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                3,
                cheat.champion,
                cheat.to_payload()
            )),
            None,
            "the tie-break is part of the record, not a convention"
        );
        // 冠军也不能与自己同场竞技。
        let alone = Tournament {
            runner_up: tournament.champion,
            ..tournament
        };
        assert_eq!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                4,
                alone.champion,
                alone.to_payload()
            )),
            None
        );
    }

    #[test]
    fn a_wrong_score_is_not_reproducible() {
        let state = world(&[(1, 0, 9_000, true), (2, 0, 8_000, true)]);
        let result = contest(&state, Contest::Race, 7).expect("a result");
        let mut tournament = Tournament {
            tournament_id: tournament_id_for(7, result.region),
            contest: result.contest,
            champion: result.champion,
            winner_score: result.winner_score,
            runner_up: result.runner_up,
            runner_up_score: result.runner_up_score,
            region: result.region,
            day: 7,
        };
        assert!(tournament.is_reproducible(&state));
        // 把两个分数同时抬高可以让载荷合法，但会破坏可复现性。
        tournament.winner_score += 100;
        tournament.runner_up_score += 100;
        assert!(
            Tournament::from_event(&envelope(
                EVENT_KIND_TOURNAMENT,
                1,
                tournament.champion,
                tournament.to_payload()
            ))
            .is_some()
        );
        assert!(
            !tournament.is_reproducible(&state),
            "a legal-looking record with invented scores must not re-derive"
        );
    }

    #[test]
    fn a_fall_payload_refuses_an_epic_that_disagrees_with_the_legend() {
        let legend = EPIC_LEGEND_THRESHOLD;
        let fall = Fall {
            being: being(1),
            legend,
            epic: true,
            day: 900,
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                1,
                fall.being,
                fall.to_payload()
            )),
            Some(fall)
        );
        let modest = Fall {
            legend: EPIC_LEGEND_THRESHOLD - 1,
            epic: false,
            ..fall
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                2,
                modest.being,
                modest.to_payload()
            )),
            Some(modest)
        );
        // 低于阈值的史诗、以及高于阈值的普通陨落，两者都是损坏的。
        let lying = Fall {
            legend: EPIC_LEGEND_THRESHOLD - 1,
            epic: true,
            ..fall
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                3,
                lying.being,
                lying.to_payload()
            )),
            None,
            "`epic` is derived from the legend, never asserted"
        );
        let too_high = Fall {
            legend: LEGEND_MAX + 1,
            epic: true,
            ..fall
        };
        assert_eq!(
            Fall::from_event(&envelope(
                EVENT_KIND_FALLEN,
                4,
                too_high.being,
                too_high.to_payload()
            )),
            None
        );
    }

    #[test]
    fn legend_is_derived_from_awakening_and_deeds_and_saturates() {
        let mut ledger = SportsLedger::default();
        ledger.heroes.insert(
            being(1),
            Awakening {
                being: being(1),
                kind: HeroKind::Warrior,
                day: 10,
            },
        );
        assert_eq!(ledger.state_of(being(1)), HeroState::Awakened);
        assert_eq!(ledger.state_of(being(2)), HeroState::Unawakened);
        assert_eq!(ledger.legend_at(being(1), 10), Some(LEGEND_AWAKENED));
        assert_eq!(
            ledger.legend_at(being(1), 9),
            None,
            "a hero has no legend before it awakens"
        );
        ledger.deeds.push(Deed {
            being: being(1),
            kind: DeedKind::WarMerit,
            day: 11,
        });
        assert_eq!(
            ledger.legend_at(being(1), 11),
            Some(LEGEND_AWAKENED + LEGEND_WAR_MERIT_GAIN)
        );
        assert_eq!(
            ledger.legend_at(being(1), 10),
            Some(LEGEND_AWAKENED),
            "a deed only counts from its own day"
        );
        // 一千桩事迹仍然封顶于最大值。
        for _ in 0..1_000 {
            ledger.deeds.push(Deed {
                being: being(1),
                kind: DeedKind::WarMerit,
                day: 12,
            });
        }
        assert_eq!(ledger.legend_at(being(1), 12), Some(LEGEND_MAX));
        assert_eq!(ledger.legend_at(being(2), 12), None);
    }

    #[test]
    fn a_fallen_hero_shows_as_fallen_and_has_no_earlier_deeds() {
        let mut ledger = SportsLedger::default();
        ledger.heroes.insert(
            being(1),
            Awakening {
                being: being(1),
                kind: HeroKind::Prophet,
                day: 10,
            },
        );
        ledger.deeds.push(Deed {
            being: being(1),
            kind: DeedKind::NotableWork,
            day: 20,
        });
        ledger.falls.insert(
            being(1),
            Fall {
                being: being(1),
                legend: LEGEND_AWAKENED,
                epic: false,
                day: 30,
            },
        );
        assert_eq!(ledger.state_of(being(1)), HeroState::Fallen);
        assert!(ledger.is_fallen(being(1)));
        assert!(!ledger.any_deed_after_fall(), "no deed may follow a fall");
        // 审计者的查询找到了一桩写得太晚的事迹。
        ledger.deeds.push(Deed {
            being: being(1),
            kind: DeedKind::Champion,
            day: 31,
        });
        assert_eq!(ledger.deeds_after_fall(being(1)).len(), 1);
        assert!(ledger.any_deed_after_fall());
    }

    #[test]
    fn the_chosen_one_bound_is_per_century() {
        let mut ledger = SportsLedger::default();
        for (index, day) in [10u32, 20, 200 * 360, 200 * 360 + 5]
            .into_iter()
            .enumerate()
        {
            let id = being(u128::try_from(index + 1).unwrap());
            ledger.heroes.insert(
                id,
                Awakening {
                    being: id,
                    kind: HeroKind::ChosenOne,
                    day,
                },
            );
        }
        // 其中两位在第一个世纪陨落，另外两位在第三个世纪。
        assert_eq!(ledger.chosen_ones_in_century(360, 0).len(), 2);
        assert_eq!(ledger.chosen_ones_in_century(360, 100).len(), 0);
        assert_eq!(ledger.chosen_ones_in_century(360, 200).len(), 2);
        assert_eq!(
            ledger.chosen_ones_in_century(360, 0).len(),
            CHOSEN_ONE_PER_CENTURY_MAX
        );
    }

    #[test]
    fn the_fall_candidates_are_the_awakened_heroes_who_died() {
        let state = world(&[
            (1, 0, 9_000, false),
            (2, 0, 9_000, true),
            (3, 0, 9_000, false),
        ]);
        let mut ledger = SportsLedger::default();
        for counter in 1..=3u128 {
            ledger.heroes.insert(
                being(counter),
                Awakening {
                    being: being(counter),
                    kind: HeroKind::Warrior,
                    day: 0,
                },
            );
        }
        assert_eq!(fall_candidates(&state, &ledger), vec![being(1), being(3)]);
        ledger.falls.insert(
            being(1),
            Fall {
                being: being(1),
                legend: LEGEND_AWAKENED,
                epic: false,
                day: 5,
            },
        );
        assert_eq!(
            fall_candidates(&state, &ledger),
            vec![being(3)],
            "a hero that already fell is not a candidate again"
        );
    }

    #[test]
    fn awakening_requires_a_living_and_vigorous_being() {
        let state = world(&[
            (1, 0, 9_000, true),
            (2, 0, 4_999, true),
            (3, 9_500, 9_000, true),
            (4, 0, 9_000, false),
        ]);
        assert!(may_awaken(&state, being(1)));
        assert!(!may_awaken(&state, being(2)), "too exhausted to be a hero");
        assert!(
            !may_awaken(&state, being(3)),
            "starving beings do not awaken"
        );
        assert!(!may_awaken(&state, being(4)), "the dead do not awaken");
        assert!(
            !may_awaken(&state, being(99)),
            "a stranger is not a candidate"
        );
    }

    #[test]
    fn identifiers_and_derivations_are_stable() {
        assert_eq!(
            tournament_id_for(3, region(1)),
            tournament_id_for(3, region(1))
        );
        assert_ne!(
            tournament_id_for(3, region(1)),
            tournament_id_for(4, region(1))
        );
        assert_ne!(
            tournament_id_for(3, region(1)),
            tournament_id_for(3, region(2))
        );
        assert_eq!(contest_for_year(0), contest_for_year(4));
        assert_eq!(hero_kind_for(being(4)), HeroKind::Warrior);
        assert_eq!(hero_kind_for(being(4)), hero_kind_for(being(4)));
        let kinds: std::collections::BTreeSet<HeroKind> =
            (1..=8u128).map(|c| hero_kind_for(being(c))).collect();
        assert_eq!(kinds.len(), 4, "all four hero kinds are reachable");
    }
}
