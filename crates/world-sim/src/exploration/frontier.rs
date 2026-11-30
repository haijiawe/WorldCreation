//! 远疆：海上航线、域外殖民地、首次接触与远征（CAP-069）。
//!
//! 旧的 `MaritimeNavigationEngine` 与 `InterstellarEngine` 把 `routes[]`、`colonies[]`、
//! `alienRaces[]` 与 `expeditions[]` 作为可变数组保存，从字面名称池生成中文名，
//! 并且每份输出都止于 `recordNarrative`，而不是走事件总线。这里每一项都
//! 成为定长事实，每个问题都成为一次折叠。
//!
//! # 有意缺失的东西
//!
//! * **名称。** `PLANET_NAME_PARTS_A/B` 与 `ALIEN_NAME_PARTS_A/B` 曾是中文字符串池。散文
//!   属于叙事旁路（D-NARR-1）；这里的 colony 是一条带有推导标识符的记录，而不是
//!   一个字符串。
//! * **Resources as text.** `COLONY_RESOURCES = ["钛矿", "氦-3", …]` becomes a closed
//!   [`ResourceKind`] 编码，因为折叠无法校验自由文本。
//! * **Attitudes as text.** `ALIEN_ATTITUDES = ["友好", "中立", "警惕", "敌对", "未知"]` becomes
//!   一个封闭的 [`Stance`] 编码，含义同样是那五种。
//! * **作为实体的 colony。** `WorldState::has_entity` 对它一无所知，因此 colony
//!   无法被走到。事实记录的是：某个定居点被建立、建在哪里、有多少人、
//!   以什么为业。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 `HashMap`。每个标识符都是 [`crate::exploration::artifact_id`]（由
//! 日子与主体得出），每个循环都以 `MAX_*` 常量为界，折叠按标识符顺序
//! 遍历记录。

use std::collections::BTreeMap;

use world_domain::{EntityId, EntityKind, EventEnvelope, KindId, Tick};

use crate::state::WorldState;

/// 事实种类：一条海上航线被勘出。
pub const EVENT_KIND_ROUTE: &str = "exploration.route_charted";
/// 事实种类：一个 colony 被建立。
pub const EVENT_KIND_COLONY: &str = "exploration.colony_founded";
/// 事实种类：遇到了另一个物种。
pub const EVENT_KIND_CONTACT: &str = "exploration.first_contact";
/// 事实种类：一支远征队出发了。
pub const EVENT_KIND_EXPEDITION: &str = "exploration.expedition_launched";

/// 航线的 payload 长度：id(8) + from(16) + to(16) + safety(1) + kind(1) + day(4)。
pub const ROUTE_LEN: usize = 8 + 16 + 16 + 1 + 1 + 4;
/// colony 的 payload 长度：id(8) + mother(16) + resource(1) + population(4) + day(4)。
pub const COLONY_LEN: usize = 8 + 16 + 1 + 4 + 4;
/// 接触的 payload 长度：id(8) + tech(1) + stance(1) + day(4)。
pub const CONTACT_LEN: usize = 8 + 1 + 1 + 4;
/// 远征的 payload 长度：id(8) + leader(16) + destination(16) + day(4)。
pub const EXPEDITION_LEN: usize = 8 + 16 + 16 + 4;

/// 为与其他事实模块对称而保留的别名。
pub const MAX_ROUTE_PAYLOAD_LEN: usize = ROUTE_LEN;
/// 为与其他事实模块对称而保留的别名。
pub const MAX_COLONY_PAYLOAD_LEN: usize = COLONY_LEN;
/// 为与其他事实模块对称而保留的别名。
pub const MAX_CONTACT_PAYLOAD_LEN: usize = CONTACT_LEN;
/// 为与其他事实模块对称而保留的别名。
pub const MAX_EXPEDITION_PAYLOAD_LEN: usize = EXPEDITION_LEN;

/// 航线的事实种类。
///
/// # Errors
///
/// 当种类字符串不是合法的
/// [`world_domain::KindId`].
pub fn route_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_ROUTE)
}

/// colony 的事实种类。
///
/// # Errors
///
/// 见 [`route_kind`]。
pub fn colony_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_COLONY)
}

/// 首次接触的事实种类。
///
/// # Errors
///
/// 见 [`route_kind`]。
pub fn contact_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_CONTACT)
}

/// 远征的事实种类。
///
/// # Errors
///
/// 见 [`route_kind`]。
pub fn expedition_kind() -> Result<KindId, world_domain::DomainError> {
    KindId::new(EVENT_KIND_EXPEDITION)
}

/// 航线为何被勘出——旧的两个触发条件，作为一个封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RouteKind {
    /// 一项条约打开了通道（旧的 40% 触发）。
    Treaty = 0,
    /// 一位英雄出海并发现了它（旧的 10% 触发）。
    Voyage = 1,
}

impl RouteKind {
    /// 全部种类。
    pub const ALL: [Self; 2] = [Self::Treaty, Self::Voyage];

    /// 线上编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码线上编码，超出 `0..=1` 时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Treaty),
            1 => Some(Self::Voyage),
            _ => None,
        }
    }

    /// 稳定的英文名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Treaty => "treaty",
            Self::Voyage => "voyage",
        }
    }
}

/// colony 的建立是为了开采什么——旧的 `COLONY_RESOURCES` 作为封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceKind {
    /// Ore.
    Ore = 0,
    /// Helium-3.
    Helium = 1,
    /// 稀有金属。
    RareMetal = 2,
    /// Antimatter.
    Antimatter = 3,
    /// Crystal.
    Crystal = 4,
    /// Biomass.
    Biomass = 5,
    /// 水冰。
    WaterIce = 6,
    /// 稀土。
    RareEarth = 7,
}

impl ResourceKind {
    /// 全部资源。
    pub const ALL: [Self; 8] = [
        Self::Ore,
        Self::Helium,
        Self::RareMetal,
        Self::Antimatter,
        Self::Crystal,
        Self::Biomass,
        Self::WaterIce,
        Self::RareEarth,
    ];

    /// 线上编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码线上编码，超出 `0..=7` 时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Ore),
            1 => Some(Self::Helium),
            2 => Some(Self::RareMetal),
            3 => Some(Self::Antimatter),
            4 => Some(Self::Crystal),
            5 => Some(Self::Biomass),
            6 => Some(Self::WaterIce),
            7 => Some(Self::RareEarth),
            _ => None,
        }
    }

    /// 稳定的英文名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ore => "ore",
            Self::Helium => "helium_3",
            Self::RareMetal => "rare_metal",
            Self::Antimatter => "antimatter",
            Self::Crystal => "crystal",
            Self::Biomass => "biomass",
            Self::WaterIce => "water_ice",
            Self::RareEarth => "rare_earth",
        }
    }
}

/// 另一个物种如何看待这个世界——旧的 `ALIEN_ATTITUDES` 作为封闭集合。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stance {
    /// Friendly.
    Friendly = 0,
    /// Neutral.
    Neutral = 1,
    /// Wary.
    Wary = 2,
    /// Hostile.
    Hostile = 3,
    /// Unknown.
    Unknown = 4,
}

impl Stance {
    /// 全部立场。
    pub const ALL: [Self; 5] = [
        Self::Friendly,
        Self::Neutral,
        Self::Wary,
        Self::Hostile,
        Self::Unknown,
    ];

    /// 线上编码。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码线上编码，超出 `0..=4` 时返回 `None`。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Friendly),
            1 => Some(Self::Neutral),
            2 => Some(Self::Wary),
            3 => Some(Self::Hostile),
            4 => Some(Self::Unknown),
            _ => None,
        }
    }

    /// 稳定的英文名称。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Friendly => "friendly",
            Self::Neutral => "neutral",
            Self::Wary => "wary",
            Self::Hostile => "hostile",
            Self::Unknown => "unknown",
        }
    }

    /// 该物种是否愿意贸易而非交战。
    #[must_use]
    pub const fn is_amicable(self) -> bool {
        matches!(self, Self::Friendly | Self::Neutral)
    }
}

/// 两个地点之间的一条海上航线，勘出于 `day`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Route {
    /// 稳定的标识符。
    pub route_id: u64,
    /// 它出发的地点。
    pub from: EntityId,
    /// 它抵达的地点。
    pub to: EntityId,
    /// 它的安全评级，`0..=`[`crate::exploration::MAX_ROUTE_SAFETY`]。
    pub safety: u8,
    /// 为何被勘出。
    pub kind: RouteKind,
    /// 勘出的本地日。
    pub day: u32,
}

impl Route {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(ROUTE_LEN);
        payload.extend_from_slice(&self.route_id.to_le_bytes());
        payload.extend_from_slice(&self.from.raw().to_le_bytes());
        payload.extend_from_slice(&self.to.raw().to_le_bytes());
        payload.push(self.safety);
        payload.push(self.kind.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条航线事实，当种类、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_ROUTE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != ROUTE_LEN {
            return None;
        }
        let from = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        let to = EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?;
        if from.kind() != EntityKind::Location || to.kind() != EntityKind::Location {
            return None;
        }
        if from == to {
            return None;
        }
        if payload[40] > crate::exploration::MAX_ROUTE_SAFETY {
            return None;
        }
        Some(Self {
            route_id: u64::from_le_bytes(word(payload, 0)),
            from,
            to,
            safety: payload[40],
            kind: RouteKind::from_code(payload[41])?,
            day: u32::from_le_bytes(word4(payload, 42)),
        })
    }
}

/// 一个在 `day` 于域外建立的 colony。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Colony {
    /// 稳定的标识符。
    pub colony_id: u64,
    /// 派出它的母地区。
    pub mother: EntityId,
    /// 它建立起来开采什么。
    pub resource: ResourceKind,
    /// 它容纳多少定居者。
    pub population: u32,
    /// 建立的本地日。
    pub day: u32,
}

impl Colony {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(COLONY_LEN);
        payload.extend_from_slice(&self.colony_id.to_le_bytes());
        payload.extend_from_slice(&self.mother.raw().to_le_bytes());
        payload.push(self.resource.code());
        payload.extend_from_slice(&self.population.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条 colony 事实，当种类、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_COLONY {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != COLONY_LEN {
            return None;
        }
        let mother = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        if mother.kind() != EntityKind::Region {
            return None;
        }
        Some(Self {
            colony_id: u64::from_le_bytes(word(payload, 0)),
            mother,
            resource: ResourceKind::from_code(payload[24])?,
            population: u32::from_le_bytes(word4(payload, 25)),
            day: u32::from_le_bytes(word4(payload, 29)),
        })
    }
}

/// 在 `day` 首次遇到的另一个物种。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Contact {
    /// 该物种的稳定标识符，按这个世界给它的命名。
    pub race_id: u64,
    /// 它的发达程度评级，`0..=`[`crate::exploration::MAX_TECH_LEVEL`]。
    pub tech_level: u8,
    /// 它如何看待这个世界。
    pub stance: Stance,
    /// 遇到它的本地日。
    pub day: u32,
}

impl Contact {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(CONTACT_LEN);
        payload.extend_from_slice(&self.race_id.to_le_bytes());
        payload.push(self.tech_level);
        payload.push(self.stance.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条接触事实，当种类、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_CONTACT {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != CONTACT_LEN {
            return None;
        }
        if payload[8] > crate::exploration::MAX_TECH_LEVEL {
            return None;
        }
        Some(Self {
            race_id: u64::from_le_bytes(word(payload, 0)),
            tech_level: payload[8],
            stance: Stance::from_code(payload[9])?,
            day: u32::from_le_bytes(word4(payload, 10)),
        })
    }
}

/// 一支在 `day` 出发、由 `leader` 率领、以 `destination` 为目标的远征队。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Expedition {
    /// 稳定的标识符。
    pub expedition_id: u64,
    /// 率领它的 being。
    pub leader: EntityId,
    /// 它所指向的地区。
    pub destination: EntityId,
    /// 出发的本地日。
    pub day: u32,
}

impl Expedition {
    /// 把这条事实编码为 payload 字节。
    #[must_use]
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(EXPEDITION_LEN);
        payload.extend_from_slice(&self.expedition_id.to_le_bytes());
        payload.extend_from_slice(&self.leader.raw().to_le_bytes());
        payload.extend_from_slice(&self.destination.raw().to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条远征事实，当种类、长度或某个值不对时返回 `None`。
    #[must_use]
    pub fn from_event(event: &EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_EXPEDITION {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != EXPEDITION_LEN {
            return None;
        }
        let leader = EntityId::from_raw(u128::from_le_bytes(block(payload, 8))).ok()?;
        let destination = EntityId::from_raw(u128::from_le_bytes(block(payload, 24))).ok()?;
        if leader.kind() != EntityKind::Being || destination.kind() != EntityKind::Region {
            return None;
        }
        Some(Self {
            expedition_id: u64::from_le_bytes(word(payload, 0)),
            leader,
            destination,
            day: u32::from_le_bytes(word4(payload, 40)),
        })
    }
}

/// 远疆所发现的一切，分四类折叠及其上限。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrontierLedger {
    routes: BTreeMap<u64, Route>,
    colonies: BTreeMap<u64, Colony>,
    contacts: BTreeMap<u64, Contact>,
    expeditions: Vec<Expedition>,
}

impl FrontierLedger {
    /// 从已提交日志折叠出账本。
    ///
    /// 四种事实种类都是永久的，因此折叠读取整个日志。上限在
    /// 写入侧落实；折叠遇到超过上限的记录时保留日志所拥有的内容，
    /// 而不截断它，因为丢弃一条已提交事实会让回放与
    /// itself.
    #[must_use]
    pub fn fold(state: &WorldState) -> Self {
        Self::from_events(state.narrative.folded_events())
    }

    /// 从一段显式事件切片折叠出账本。
    #[must_use]
    pub fn from_events<'a>(events: impl IntoIterator<Item = &'a EventEnvelope>) -> Self {
        let mut ledger = Self::default();
        for event in events {
            if let Some(route) = Route::from_event(event) {
                ledger.routes.insert(route.route_id, route);
            } else if let Some(colony) = Colony::from_event(event) {
                ledger.colonies.insert(colony.colony_id, colony);
            } else if let Some(contact) = Contact::from_event(event) {
                ledger.contacts.insert(contact.race_id, contact);
            } else if let Some(expedition) = Expedition::from_event(event) {
                ledger.expeditions.push(expedition);
            }
        }
        ledger
    }

    /// 记录一条航线。已达上限时返回 `false`。
    pub fn chart(&mut self, route: Route) -> bool {
        if self.routes.len() >= crate::exploration::MAX_ROUTES
            && !self.routes.contains_key(&route.route_id)
        {
            return false;
        }
        self.routes.insert(route.route_id, route);
        true
    }

    /// 记录一个 colony。已达上限时返回 `false`。
    pub fn settle(&mut self, colony: Colony) -> bool {
        if self.colonies.len() >= crate::exploration::MAX_COLONIES
            && !self.colonies.contains_key(&colony.colony_id)
        {
            return false;
        }
        self.colonies.insert(colony.colony_id, colony);
        true
    }

    /// 记录一次首次接触。已达上限时返回 `false`。
    pub fn meet(&mut self, contact: Contact) -> bool {
        if self.contacts.len() >= crate::exploration::MAX_ALIEN_RACES
            && !self.contacts.contains_key(&contact.race_id)
        {
            return false;
        }
        self.contacts.insert(contact.race_id, contact);
        true
    }

    /// 记录一支远征队。已达上限时返回 `false`。
    pub fn launch(&mut self, expedition: Expedition) -> bool {
        if self.expeditions.len() >= crate::exploration::MAX_EXPEDITIONS {
            return false;
        }
        self.expeditions.push(expedition);
        true
    }

    /// 航线，按标识符顺序。
    #[must_use]
    pub fn routes(&self) -> Vec<Route> {
        self.routes.values().copied().collect()
    }

    /// colony，按标识符顺序。
    #[must_use]
    pub fn colonies(&self) -> Vec<Colony> {
        self.colonies.values().copied().collect()
    }

    /// 遇到过的物种，按标识符顺序。
    #[must_use]
    pub fn contacts(&self) -> Vec<Contact> {
        self.contacts.values().copied().collect()
    }

    /// 远征队，按日志顺序。
    #[must_use]
    pub fn expeditions(&self) -> &[Expedition] {
        &self.expeditions
    }

    /// 勘出过多少条航线。
    #[must_use]
    pub fn route_count(&self) -> usize {
        self.routes.len()
    }

    /// 建立过多少个 colony。
    #[must_use]
    pub fn colony_count(&self) -> usize {
        self.colonies.len()
    }

    /// 遇到过多少个物种。
    #[must_use]
    pub fn contact_count(&self) -> usize {
        self.contacts.len()
    }

    /// 出发过多少支远征队。
    #[must_use]
    pub fn expedition_count(&self) -> usize {
        self.expeditions.len()
    }

    /// 两个地点之间是否已有航线，无论方向。
    #[must_use]
    pub fn route_between(&self, first: EntityId, second: EntityId) -> Option<Route> {
        self.routes
            .values()
            .find(|route| {
                (route.from == first && route.to == second)
                    || (route.from == second && route.to == first)
            })
            .copied()
    }

    /// 从 `origin` 经一条航线可达的每个地点，按地点标识符顺序。
    #[must_use]
    pub fn neighbours_of(&self, origin: EntityId) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = self
            .routes
            .values()
            .flat_map(|route| {
                if route.from == origin {
                    vec![route.to]
                } else if route.to == origin {
                    vec![route.from]
                } else {
                    Vec::new()
                }
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    /// 最危险的一条航线，若有。
    #[must_use]
    pub fn most_dangerous_route(&self) -> Option<Route> {
        self.routes
            .values()
            .min_by_key(|route| (route.safety, route.route_id))
            .copied()
    }

    /// 最大的 colony，若有。
    #[must_use]
    pub fn largest_colony(&self) -> Option<Colony> {
        self.colonies
            .values()
            .max_by_key(|colony| (colony.population, std::cmp::Reverse(colony.colony_id)))
            .copied()
    }

    /// 一个母地区派出过多少个 colony。
    #[must_use]
    pub fn colonies_of(&self, mother: EntityId) -> Vec<Colony> {
        self.colonies
            .values()
            .filter(|colony| colony.mother == mother)
            .copied()
            .collect()
    }

    /// 域外人口总数，饱和而非回绕。
    #[must_use]
    pub fn colonial_population(&self) -> u32 {
        self.colonies.values().fold(0u32, |total, colony| {
            total.saturating_add(colony.population)
        })
    }

    /// 遇到过的最发达物种，若有。
    #[must_use]
    pub fn most_advanced_contact(&self) -> Option<Contact> {
        self.contacts
            .values()
            .max_by_key(|contact| (contact.tech_level, std::cmp::Reverse(contact.race_id)))
            .copied()
    }

    /// 愿意贸易而非交战的物种，按标识符顺序。
    #[must_use]
    pub fn amicable_contacts(&self) -> Vec<Contact> {
        self.contacts
            .values()
            .filter(|contact| contact.stance.is_amicable())
            .copied()
            .collect()
    }

    /// 一个 being 率领过的远征队，按日志顺序。
    #[must_use]
    pub fn led_by(&self, leader: EntityId) -> Vec<Expedition> {
        self.expeditions
            .iter()
            .filter(|expedition| expedition.leader == leader)
            .copied()
            .collect()
    }

    /// 远疆是否处于它的任一上限。
    #[must_use]
    pub fn any_ceiling_reached(&self) -> bool {
        self.routes.len() >= crate::exploration::MAX_ROUTES
            || self.colonies.len() >= crate::exploration::MAX_COLONIES
            || self.contacts.len() >= crate::exploration::MAX_ALIEN_RACES
            || self.expeditions.len() >= crate::exploration::MAX_EXPEDITIONS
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
    use world_domain::{EventActor, EventId, EventSequence, Payload, SystemId, WorldId};

    fn location(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
    }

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
            EventActor::System(SystemId::new(34)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn every_code_set_round_trips_and_refuses_the_outside() {
        for kind in RouteKind::ALL {
            assert_eq!(RouteKind::from_code(kind.code()), Some(kind));
            assert!(!kind.as_str().is_empty());
        }
        assert_eq!(RouteKind::from_code(2), None);
        for resource in ResourceKind::ALL {
            assert_eq!(ResourceKind::from_code(resource.code()), Some(resource));
            assert!(!resource.as_str().is_empty());
        }
        assert_eq!(ResourceKind::from_code(8), None);
        for stance in Stance::ALL {
            assert_eq!(Stance::from_code(stance.code()), Some(stance));
            assert!(!stance.as_str().is_empty());
        }
        assert_eq!(Stance::from_code(5), None);
        assert!(Stance::Friendly.is_amicable());
        assert!(Stance::Neutral.is_amicable());
        assert!(!Stance::Wary.is_amicable());
        assert!(!Stance::Hostile.is_amicable());
        assert!(!Stance::Unknown.is_amicable());
    }

    #[test]
    fn a_route_round_trips_and_refuses_a_wrong_shape() {
        let route = Route {
            route_id: 3,
            from: location(1),
            to: location(2),
            safety: 2,
            kind: RouteKind::Treaty,
            day: 30,
        };
        assert_eq!(
            Route::from_event(&envelope(
                EVENT_KIND_ROUTE,
                1,
                location(1),
                route.to_payload()
            )),
            Some(route)
        );
        assert_eq!(
            Route::from_event(&envelope(
                EVENT_KIND_COLONY,
                1,
                location(1),
                route.to_payload()
            )),
            None
        );
        let mut self_loop = route.to_payload();
        self_loop[24..40].copy_from_slice(&location(1).raw().to_le_bytes());
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), self_loop)),
            None
        );
        let mut bad_ends = route.to_payload();
        bad_ends[8..24].copy_from_slice(&region(1).raw().to_le_bytes());
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), bad_ends)),
            None
        );
        let mut bad_safety = route.to_payload();
        bad_safety[40] = crate::exploration::MAX_ROUTE_SAFETY + 1;
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), bad_safety)),
            None
        );
        let mut bad_kind = route.to_payload();
        bad_kind[41] = 4;
        assert_eq!(
            Route::from_event(&envelope(EVENT_KIND_ROUTE, 1, location(1), bad_kind)),
            None
        );
    }

    #[test]
    fn a_colony_round_trips_and_refuses_a_wrong_shape() {
        let colony = Colony {
            colony_id: 11,
            mother: region(1),
            resource: ResourceKind::Helium,
            population: 42,
            day: 200,
        };
        assert_eq!(
            Colony::from_event(&envelope(
                EVENT_KIND_COLONY,
                1,
                region(1),
                colony.to_payload()
            )),
            Some(colony)
        );
        let mut bad_resource = colony.to_payload();
        bad_resource[24] = 9;
        assert_eq!(
            Colony::from_event(&envelope(EVENT_KIND_COLONY, 1, region(1), bad_resource)),
            None
        );
        let mut bad_mother = colony.to_payload();
        bad_mother[8..24].copy_from_slice(&location(1).raw().to_le_bytes());
        assert_eq!(
            Colony::from_event(&envelope(EVENT_KIND_COLONY, 1, region(1), bad_mother)),
            None
        );
        let mut short = colony.to_payload();
        short.pop();
        assert_eq!(
            Colony::from_event(&envelope(EVENT_KIND_COLONY, 1, region(1), short)),
            None
        );
    }

    #[test]
    fn a_contact_round_trips_and_refuses_a_wrong_shape() {
        let contact = Contact {
            race_id: 5,
            tech_level: 3,
            stance: Stance::Wary,
            day: 500,
        };
        assert_eq!(
            Contact::from_event(&envelope(
                EVENT_KIND_CONTACT,
                1,
                region(1),
                contact.to_payload()
            )),
            Some(contact)
        );
        let mut bad_tech = contact.to_payload();
        bad_tech[8] = crate::exploration::MAX_TECH_LEVEL + 1;
        assert_eq!(
            Contact::from_event(&envelope(EVENT_KIND_CONTACT, 1, region(1), bad_tech)),
            None
        );
        let mut bad_stance = contact.to_payload();
        bad_stance[9] = 9;
        assert_eq!(
            Contact::from_event(&envelope(EVENT_KIND_CONTACT, 1, region(1), bad_stance)),
            None
        );
    }

    #[test]
    fn an_expedition_round_trips_and_refuses_a_wrong_shape() {
        let expedition = Expedition {
            expedition_id: 9,
            leader: being(4),
            destination: region(2),
            day: 300,
        };
        assert_eq!(
            Expedition::from_event(&envelope(
                EVENT_KIND_EXPEDITION,
                1,
                being(4),
                expedition.to_payload()
            )),
            Some(expedition)
        );
        let mut bad_leader = expedition.to_payload();
        bad_leader[8..24].copy_from_slice(&region(4).raw().to_le_bytes());
        assert_eq!(
            Expedition::from_event(&envelope(EVENT_KIND_EXPEDITION, 1, being(4), bad_leader)),
            None
        );
        let mut bad_destination = expedition.to_payload();
        bad_destination[24..40].copy_from_slice(&being(2).raw().to_le_bytes());
        assert_eq!(
            Expedition::from_event(&envelope(
                EVENT_KIND_EXPEDITION,
                1,
                being(4),
                bad_destination
            )),
            None
        );
    }

    #[test]
    fn the_fold_separates_the_four_kinds_and_answers_the_old_queries() {
        let route = Route {
            route_id: 1,
            from: location(1),
            to: location(2),
            safety: 4,
            kind: RouteKind::Voyage,
            day: 10,
        };
        let other = Route {
            route_id: 2,
            from: location(3),
            to: location(4),
            safety: 1,
            kind: RouteKind::Treaty,
            day: 20,
        };
        let colony = Colony {
            colony_id: 3,
            mother: region(1),
            resource: ResourceKind::Ore,
            population: 60,
            day: 30,
        };
        let smaller = Colony {
            colony_id: 4,
            mother: region(1),
            resource: ResourceKind::Crystal,
            population: 20,
            day: 31,
        };
        let contact = Contact {
            race_id: 5,
            tech_level: 4,
            stance: Stance::Friendly,
            day: 40,
        };
        let hostile = Contact {
            race_id: 6,
            tech_level: 2,
            stance: Stance::Hostile,
            day: 41,
        };
        let expedition = Expedition {
            expedition_id: 7,
            leader: being(8),
            destination: region(2),
            day: 50,
        };
        let events = vec![
            envelope(EVENT_KIND_ROUTE, 1, location(1), route.to_payload()),
            envelope(EVENT_KIND_ROUTE, 2, location(3), other.to_payload()),
            envelope(EVENT_KIND_COLONY, 3, region(1), colony.to_payload()),
            envelope(EVENT_KIND_COLONY, 4, region(1), smaller.to_payload()),
            envelope(EVENT_KIND_CONTACT, 5, region(1), contact.to_payload()),
            envelope(EVENT_KIND_CONTACT, 6, region(1), hostile.to_payload()),
            envelope(EVENT_KIND_EXPEDITION, 7, being(8), expedition.to_payload()),
        ];
        let ledger = FrontierLedger::from_events(&events);
        assert_eq!(ledger.route_count(), 2);
        assert_eq!(ledger.colony_count(), 2);
        assert_eq!(ledger.contact_count(), 2);
        assert_eq!(ledger.expedition_count(), 1);
        assert_eq!(ledger.route_between(location(1), location(2)), Some(route));
        assert_eq!(ledger.route_between(location(2), location(1)), Some(route));
        assert_eq!(ledger.neighbours_of(location(1)), vec![location(2)]);
        assert_eq!(ledger.neighbours_of(location(9)), Vec::<EntityId>::new());
        assert_eq!(ledger.most_dangerous_route(), Some(other));
        assert_eq!(ledger.largest_colony(), Some(colony));
        assert_eq!(ledger.colonies_of(region(1)), vec![colony, smaller]);
        assert_eq!(ledger.colonial_population(), 80);
        assert_eq!(ledger.most_advanced_contact(), Some(contact));
        assert_eq!(ledger.amicable_contacts(), vec![contact]);
        assert_eq!(ledger.led_by(being(8)), vec![expedition]);
        assert!(!ledger.any_ceiling_reached());
    }

    #[test]
    fn every_ceiling_refuses_the_write_past_it_but_keeps_known_records() {
        let mut ledger = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_ROUTES as u128 {
            assert!(ledger.chart(Route {
                route_id: counter as u64,
                from: location(counter),
                to: location(counter * 2),
                safety: 3,
                kind: RouteKind::Treaty,
                day: counter as u32,
            }));
        }
        assert_eq!(ledger.route_count(), crate::exploration::MAX_ROUTES);
        let known = Route {
            route_id: 1,
            from: location(1),
            to: location(2),
            safety: 3,
            kind: RouteKind::Treaty,
            day: 1,
        };
        assert!(ledger.chart(known));
        assert_eq!(ledger.route_count(), crate::exploration::MAX_ROUTES);
        assert!(!ledger.chart(Route {
            route_id: 9999,
            from: location(5),
            to: location(6),
            safety: 3,
            kind: RouteKind::Voyage,
            day: 9,
        }));

        let mut colonies = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_COLONIES as u128 {
            assert!(colonies.settle(Colony {
                colony_id: counter as u64,
                mother: region(counter),
                resource: ResourceKind::Ore,
                population: 10,
                day: counter as u32,
            }));
        }
        assert!(!colonies.settle(Colony {
            colony_id: 9999,
            mother: region(1),
            resource: ResourceKind::Ore,
            population: 10,
            day: 9,
        }));

        let mut contacts = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_ALIEN_RACES as u128 {
            assert!(contacts.meet(Contact {
                race_id: counter as u64,
                tech_level: 2,
                stance: Stance::Neutral,
                day: counter as u32,
            }));
        }
        assert!(!contacts.meet(Contact {
            race_id: 9999,
            tech_level: 2,
            stance: Stance::Neutral,
            day: 9,
        }));

        let mut expeditions = FrontierLedger::default();
        for counter in 1..=crate::exploration::MAX_EXPEDITIONS as u128 {
            assert!(expeditions.launch(Expedition {
                expedition_id: counter as u64,
                leader: being(counter),
                destination: region(1),
                day: counter as u32,
            }));
        }
        assert!(!expeditions.launch(Expedition {
            expedition_id: 9999,
            leader: being(1),
            destination: region(1),
            day: 9,
        }));
        assert!(expeditions.any_ceiling_reached());
    }

    #[test]
    fn today_is_read_from_the_calendar_not_the_host() {
        let state = WorldState::default();
        assert_eq!(day_of(&state, Tick::ZERO), 0);
    }
}
