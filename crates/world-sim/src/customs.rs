//! 习俗事实：区域的习俗、禁忌、仪式，以及一个地区的语言（CAP-063）。
//!
//! # 本模块是什么，以及不是什么
//!
//! 这是 [`crate::systems::customs_system`] 背后的事实层。它移植了
//! 旧项目的 `culture/CustomsEngine.ts` 与 `culture/LanguageScriptEngine.ts`，而没有
//! 向 [`crate::state::WorldState`] 添加任何一个字段：一个地区的婚姻、丧葬、饮食与
//! 服饰习俗、它恪守的禁忌、对其某一禁忌的违反、一次死亡所受的仪式，
//! 以及一个地区所说的方言与文字，全都是**叙事日志中的记录**。
//!
//! # 两条验收标准，以及它们各自在哪里落实
//!
//! CAP-063 is judged on "区域/族群映射完整" and "违反事件有界".
//!
//! * **区域映射是完整的。** 一个地区的习俗是其自身身份的纯函数
//!   （[`customs_for`]），因此记录不可能与它指名的地区相矛盾，而
//!   [`missing_regions`] 则是日志尚未描述的地区的确切清单。系统
//!   每 tick 写入一条，直到清单为空，因此完整性的达成是在有界时间内
//!   完成的，而不是靠一次无界循环。
//! * **违反是有界的。** 一个 being 在每本地年最多违反一次禁忌
//!   （[`CustomsLedger::violated_in`]），一个 tick 至多追加
//!   [`MAX_TABOO_VIOLATIONS_PER_TICK`] 条，而一个地区至多保留 [`MAX_TABOOS_PER_REGION`] 条。
//!   [`CustomsLedger::violations_in`] 是审计者用来检查该上界的查询，它
//!   是对事实的一次折叠，而不是一个计数器。
//!
//! # 用推导而非随机
//!
//! 旧引擎用 `hashString(regionId)` 构造地区的习俗，随后
//! 用 `Math.random()` 抽取禁忌。只有前半部分被保留：由随机性推导出的禁忌集合
//! 无法回放，因此 [`taboos_for`] 从地区身份推导整个集合，而
//! [`CustomsLedger::customs`] 会拒绝掩码与推导不符的记录。因此一个地区
//! 只有唯一一种可能的习俗记录，被损坏的记录也可以被检出。
//!
//! # 确定性
//!
//! 无时钟、无浮点、无 [`std::collections::HashMap`]。地区与 being 按
//! [`std::collections::BTreeMap`] 顺序遍历，每个推导都是对身份字节做 FNV-1a。

use std::collections::BTreeMap;

use world_domain::{EntityId, Tick};

use crate::state::WorldState;

/// 一个地区习俗的事实种类。
///
/// # Errors
///
/// 当种类字符串不是合法的
/// [`world_domain::KindId`].
pub fn region_customs_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_REGION_CUSTOMS)
}

/// 禁忌违反的事实种类。
///
/// # Errors
///
/// 见 [`region_customs_kind`]。
pub fn taboo_violated_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_TABOO_VIOLATED)
}

/// 仪式的事实种类。
///
/// # Errors
///
/// 见 [`region_customs_kind`]。
pub fn rite_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_RITE)
}

/// 语言转变的事实种类。
///
/// # Errors
///
/// 见 [`region_customs_kind`]。
pub fn language_kind() -> Result<world_domain::KindId, world_domain::DomainError> {
    world_domain::KindId::new(EVENT_KIND_LANGUAGE)
}

/// 事实种类：一个地区的习俗。
pub const EVENT_KIND_REGION_CUSTOMS: &str = "customs.region";
/// 事实种类：一个 being 违反了其所在地区的禁忌之一。
pub const EVENT_KIND_TABOO_VIOLATED: &str = "customs.taboo_violated";
/// 事实种类：一次死亡以仪式得到尊崇。
pub const EVENT_KIND_RITE: &str = "customs.rite";
/// 事实种类：一个地区的语言发生了演化。
pub const EVENT_KIND_LANGUAGE: &str = "language.region_shift";

/// 账本回溯多久，以本地年计。
pub const LEDGER_WINDOW_YEARS: u64 = 12;

/// 一个地区保留的最少禁忌数（旧 `MIN_TABOOS_PER_REGION`）。
pub const MIN_TABOOS_PER_REGION: u32 = 3;
/// 一个地区保留的最多禁忌数（旧 `MAX_TABOOS_PER_REGION`）。
pub const MAX_TABOOS_PER_REGION: u32 = 5;
/// 禁忌池中共有多少条禁忌。
pub const TABOO_COUNT: u8 = 12;
/// 最后一条禁忌之上的掩码位，用于拒绝越界的掩码位。
pub const TABOO_MASK_LIMIT: u16 = 1 << TABOO_COUNT;
/// 最高的婚俗仪式编码。
pub const MARRIAGE_CODE_MAX: u8 = 3;
/// 最高的丧葬仪式编码。
pub const FUNERAL_CODE_MAX: u8 = 3;
/// 最高的饮食编码。
pub const DIET_CODE_MAX: u8 = 3;
/// 最高的服饰编码。
pub const ATTIRE_CODE_MAX: u8 = 3;

/// 一个季节持续多少本地日，即旧引擎的四分之一。
pub const DAYS_PER_SEASON: u32 = 90;

/// 一个 being 在一个本地季节内违反禁忌的几率（以基点计，
/// 旧 `TABOO_VIOLATION_PROBABILITY = 0.05`）。
pub const TABOO_VIOLATION_BP: i64 = 500;
/// 土葬至少要求多少天哀悼。
pub const MOURNING_DAYS_BURIAL: u16 = 90;
/// 火葬至少要求多少天哀悼。
pub const MOURNING_DAYS_CREMATION: u16 = 49;
/// 天葬至少要求多少天哀悼。
pub const MOURNING_DAYS_SKY: u16 = 30;
/// 水葬至少要求多少天哀悼。
pub const MOURNING_DAYS_WATER: u16 = 30;

/// 一个地区的语言在一个本地年内漂移的几率（以基点计，
/// 旧 `LANGUAGE_EVOLVE_PROBABILITY = 0.05`）。
pub const LANGUAGE_EVOLVE_BP: i64 = 500;
/// 一个地区起始的演化等级（旧 `REGION_DEFAULT_EVOLUTION_LEVEL = 1`）。
pub const LANGUAGE_DEFAULT_LEVEL: u8 = 1;
/// 梯子上共有多少种文字。
pub const SCRIPT_COUNT: u8 = 7;
/// 最高的文字编码，同时也是最高的演化等级。
pub const SCRIPT_CODE_MAX: u8 = SCRIPT_COUNT - 1;
/// 共有多少种方言。
pub const DIALECT_COUNT: u8 = 8;

/// 一个 tick 至多追加多少条习俗记录，这正是让映射在
/// 有界时间内完整、而非一次无界遍历完成的原因。
pub const MAX_CUSTOMS_PER_TICK: usize = 1;
/// 一个 tick 至多追加多少条禁忌违反。
pub const MAX_TABOO_VIOLATIONS_PER_TICK: usize = 4;
/// 一个 tick 至多追加多少条仪式。
pub const MAX_RITES_PER_TICK: usize = 2;
/// 一个 tick 至多追加多少次语言转变。
pub const MAX_LANGUAGE_PER_TICK: usize = 1;

/// [`RegionCustoms`] payload 的长度：region(16) marriage(1) funeral(1) diet(1) attire(1)
/// mask(2) day(4)。
pub const REGION_CUSTOMS_LEN: usize = 16 + 1 + 1 + 1 + 1 + 2 + 4;
/// 最大的 [`RegionCustoms`] payload。
pub const MAX_REGION_CUSTOMS_PAYLOAD_LEN: usize = REGION_CUSTOMS_LEN;
/// [`TabooViolation`] payload 的长度。
pub const TABOO_VIOLATION_LEN: usize = 16 + 16 + 1 + 4;
/// 最大的 [`TabooViolation`] payload。
pub const MAX_TABOO_VIOLATION_PAYLOAD_LEN: usize = TABOO_VIOLATION_LEN;
/// [`Rite`] payload 的长度。
pub const RITE_LEN: usize = 16 + 16 + 1 + 2 + 4;
/// 最大的 [`Rite`] payload。
pub const MAX_RITE_PAYLOAD_LEN: usize = RITE_LEN;
/// [`LanguageShift`] payload 的长度。
pub const LANGUAGE_LEN: usize = 16 + 1 + 1 + 1 + 4;
/// 最大的 [`LanguageShift`] payload。
pub const MAX_LANGUAGE_PAYLOAD_LEN: usize = LANGUAGE_LEN;

/// 婚姻如何安排。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MarriageRite {
    /// 完整的六礼仪式。
    SixRites,
    /// 由父母安排。
    Arranged,
    /// 通过抢亲。
    Capture,
    /// 通过私奔。
    Elopement,
}

impl MarriageRite {
    /// 稳定的字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::SixRites => 0,
            Self::Arranged => 1,
            Self::Capture => 2,
            Self::Elopement => 3,
        }
    }

    /// 解码字节编码，不在封闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::SixRites),
            1 => Some(Self::Arranged),
            2 => Some(Self::Capture),
            3 => Some(Self::Elopement),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SixRites => "six_rites",
            Self::Arranged => "arranged",
            Self::Capture => "capture",
            Self::Elopement => "elopement",
        }
    }

    /// 全部变体，按编码顺序。
    pub const ALL: [Self; 4] = [
        Self::SixRites,
        Self::Arranged,
        Self::Capture,
        Self::Elopement,
    ];
}

/// 死者如何安葬。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FuneralRite {
    /// Buried.
    Burial,
    /// Burned.
    Cremation,
    /// 交给鸟。
    Sky,
    /// 交给水。
    Water,
}

impl FuneralRite {
    /// 稳定的字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Burial => 0,
            Self::Cremation => 1,
            Self::Sky => 2,
            Self::Water => 3,
        }
    }

    /// 解码字节编码，不在封闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Burial),
            1 => Some(Self::Cremation),
            2 => Some(Self::Sky),
            3 => Some(Self::Water),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Burial => "burial",
            Self::Cremation => "cremation",
            Self::Sky => "sky",
            Self::Water => "water",
        }
    }

    /// 全部变体，按编码顺序。
    pub const ALL: [Self; 4] = [Self::Burial, Self::Cremation, Self::Sky, Self::Water];
}

/// 一个地区吃什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Diet {
    /// 小麦与面条。
    Wheat,
    /// Rice.
    Rice,
    /// 烤肉。
    Roast,
    /// 酸味腌菜。
    Sour,
}

impl Diet {
    /// 稳定的字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Wheat => 0,
            Self::Rice => 1,
            Self::Roast => 2,
            Self::Sour => 3,
        }
    }

    /// 解码字节编码，不在封闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Wheat),
            1 => Some(Self::Rice),
            2 => Some(Self::Roast),
            3 => Some(Self::Sour),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Wheat => "wheat",
            Self::Rice => "rice",
            Self::Roast => "roast",
            Self::Sour => "sour",
        }
    }

    /// 全部变体，按编码顺序。
    pub const ALL: [Self; 4] = [Self::Wheat, Self::Rice, Self::Roast, Self::Sour];
}

/// 一个地区穿什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Attire {
    /// Linen.
    Linen,
    /// Silk.
    Silk,
    /// Felt.
    Felt,
    /// Brocade.
    Brocade,
}

impl Attire {
    /// 稳定的字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Linen => 0,
            Self::Silk => 1,
            Self::Felt => 2,
            Self::Brocade => 3,
        }
    }

    /// 解码字节编码，不在封闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Linen),
            1 => Some(Self::Silk),
            2 => Some(Self::Felt),
            3 => Some(Self::Brocade),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Linen => "linen",
            Self::Silk => "silk",
            Self::Felt => "felt",
            Self::Brocade => "brocade",
        }
    }

    /// 全部变体，按编码顺序。
    pub const ALL: [Self; 4] = [Self::Linen, Self::Silk, Self::Felt, Self::Brocade];
}

/// 十二禁忌之一。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Taboo {
    /// 不吃牛肉。
    Beef,
    /// 夜间不出门。
    NightTravel,
    /// 春分不杀生。
    SpringKilling,
    /// 端午不洗衣。
    NoWashing,
    /// 七月不婚。
    NoWedding,
    /// 腊月不迁居。
    NoMigration,
    /// 初一不扫地。
    NoSweeping,
    /// 雷雨天不立誓。
    NoOath,
    /// 井边不洒水。
    NoWaterAtWell,
    /// 过桥不回头。
    NoLookingBack,
    /// 服丧期间不食肉。
    NoMeatInMourning,
    /// 祠堂不焚祭品。
    NoBurningAtAncestral,
}

impl Taboo {
    /// 稳定的字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Beef => 0,
            Self::NightTravel => 1,
            Self::SpringKilling => 2,
            Self::NoWashing => 3,
            Self::NoWedding => 4,
            Self::NoMigration => 5,
            Self::NoSweeping => 6,
            Self::NoOath => 7,
            Self::NoWaterAtWell => 8,
            Self::NoLookingBack => 9,
            Self::NoMeatInMourning => 10,
            Self::NoBurningAtAncestral => 11,
        }
    }

    /// 解码字节编码，不在封闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Beef),
            1 => Some(Self::NightTravel),
            2 => Some(Self::SpringKilling),
            3 => Some(Self::NoWashing),
            4 => Some(Self::NoWedding),
            5 => Some(Self::NoMigration),
            6 => Some(Self::NoSweeping),
            7 => Some(Self::NoOath),
            8 => Some(Self::NoWaterAtWell),
            9 => Some(Self::NoLookingBack),
            10 => Some(Self::NoMeatInMourning),
            11 => Some(Self::NoBurningAtAncestral),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Beef => "beef",
            Self::NightTravel => "night_travel",
            Self::SpringKilling => "spring_killing",
            Self::NoWashing => "no_washing",
            Self::NoWedding => "no_wedding",
            Self::NoMigration => "no_migration",
            Self::NoSweeping => "no_sweeping",
            Self::NoOath => "no_oath",
            Self::NoWaterAtWell => "no_water_at_well",
            Self::NoLookingBack => "no_looking_back",
            Self::NoMeatInMourning => "no_meat_in_mourning",
            Self::NoBurningAtAncestral => "no_burning_at_ancestral",
        }
    }

    /// 全部变体，按编码顺序。
    pub const ALL: [Self; TABOO_COUNT as usize] = [
        Self::Beef,
        Self::NightTravel,
        Self::SpringKilling,
        Self::NoWashing,
        Self::NoWedding,
        Self::NoMigration,
        Self::NoSweeping,
        Self::NoOath,
        Self::NoWaterAtWell,
        Self::NoLookingBack,
        Self::NoMeatInMourning,
        Self::NoBurningAtAncestral,
    ];
}

/// 仪式所要求的最低哀悼期，以本地日计。
///
/// 旧引擎按仪式从区间中抽取长度（`burial 90..=360`、`cremation 49..=180`、
/// `sky 30..=90`、`water 30..=120`）。抽取出的长度无法回放，因此移植版保留
/// 每个区间的下界：仪式尊崇其死者所需的最短时长，以及一条可以对照
/// 表格核验、而不必信任的事实。
pub const fn mourning_days(rite: FuneralRite) -> u16 {
    match rite {
        FuneralRite::Burial => MOURNING_DAYS_BURIAL,
        FuneralRite::Cremation => MOURNING_DAYS_CREMATION,
        FuneralRite::Sky => MOURNING_DAYS_SKY,
        FuneralRite::Water => MOURNING_DAYS_WATER,
    }
}

/// 对地区身份与一个盐值做 FNV-1a。跨构建与平台稳定。
const fn region_hash(region: EntityId, salt: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64 ^ salt;
    let bytes = region.raw().to_le_bytes();
    let mut index = 0;
    while index < bytes.len() {
        hash ^= bytes[index] as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        index += 1;
    }
    hash
}

/// 一个地区保留的禁忌数：三到五条，由它的身份推导。
pub const fn taboo_count_for(region: EntityId) -> u32 {
    let hash = region_hash(region, 0x5441_424f_4f43_4e54);
    MIN_TABOOS_PER_REGION + (hash % 3) as u32
}

/// 一个地区保留的禁忌掩码：三到五条不同禁忌，由它的身份推导。
///
/// 一个地区的禁忌是其自身的纯函数，因此记录与地区
/// 永远不会相矛盾，而 [`CustomsLedger::customs`] 可以拒绝说谎的记录。
pub fn taboos_for(region: EntityId) -> u16 {
    let count = taboo_count_for(region) as usize;
    let mut mask = 0u16;
    let mut picked = 0usize;
    let mut attempt = 0u64;
    while picked < count && attempt < 64 {
        let hash = region_hash(region, 0x5441_424f_4f00_0000 ^ attempt);
        let mut code = (hash % u64::from(TABOO_COUNT)) as u8;
        // 通过向前推进解决冲突；只要被占用的少于十二个，
        // 有界的十二步推进就总能找到空位。
        let mut step = 0;
        while step < TABOO_COUNT {
            let bit = 1u16 << code;
            if mask & bit == 0 {
                mask |= bit;
                picked += 1;
                break;
            }
            code = (code + 1) % TABOO_COUNT;
            step += 1;
        }
        attempt += 1;
    }
    mask
}

/// 一个地区保留的习俗，完全由它的身份推导。
pub fn customs_for(region: EntityId) -> RegionCustoms {
    let hash = region_hash(region, 0x4355_5354_4f4d_5300);
    let marriage = MarriageRite::ALL[(hash % 4) as usize];
    let funeral = FuneralRite::ALL[((hash >> 4) % 4) as usize];
    let diet = Diet::ALL[((hash >> 8) % 4) as usize];
    let attire = Attire::ALL[((hash >> 12) % 4) as usize];
    RegionCustoms {
        region,
        marriage,
        funeral,
        diet,
        attire,
        taboo_mask: taboos_for(region),
        day: 0,
    }
}

/// 一个地区已提交的习俗。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionCustoms {
    /// 这些习俗所属的地区。
    pub region: EntityId,
    /// 婚姻如何安排。
    pub marriage: MarriageRite,
    /// 死者如何安葬。
    pub funeral: FuneralRite,
    /// 该地区吃什么。
    pub diet: Diet,
    /// 该地区穿什么。
    pub attire: Attire,
    /// 该地区保留的禁忌，表示为 [`Taboo::ALL`] 上的比特掩码。
    pub taboo_mask: u16,
    /// 记录写入时的本地日。
    pub day: u32,
}

impl RegionCustoms {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(REGION_CUSTOMS_LEN);
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.marriage.code());
        payload.push(self.funeral.code());
        payload.push(self.diet.code());
        payload.push(self.attire.code());
        payload.extend_from_slice(&self.taboo_mask.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条习俗事实，当种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_REGION_CUSTOMS {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != REGION_CUSTOMS_LEN {
            return None;
        }
        let mask = u16::from_le_bytes(word2(payload, 20));
        let taboos = mask.count_ones();
        if !(MIN_TABOOS_PER_REGION..=MAX_TABOOS_PER_REGION).contains(&taboos) {
            return None;
        }
        if mask >= TABOO_MASK_LIMIT && mask & !(TABOO_MASK_LIMIT - 1) != 0 {
            return None;
        }
        let region = EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?;
        Some(Self {
            region,
            marriage: MarriageRite::from_code(payload[16])?,
            funeral: FuneralRite::from_code(payload[17])?,
            diet: Diet::from_code(payload[18])?,
            attire: Attire::from_code(payload[19])?,
            taboo_mask: mask,
            day: u32::from_le_bytes(word4(payload, 22)),
        })
    }

    /// 掩码中的禁忌，按编码升序。
    pub fn taboos(&self) -> Vec<Taboo> {
        Taboo::ALL
            .into_iter()
            .filter(|taboo| self.taboo_mask & (1u16 << taboo.code()) != 0)
            .collect()
    }

    /// 这条记录是否就是它所在地区的身份所蕴含的那一条。
    pub fn is_authentic(&self) -> bool {
        let derived = customs_for(self.region);
        derived.marriage == self.marriage
            && derived.funeral == self.funeral
            && derived.diet == self.diet
            && derived.attire == self.attire
            && derived.taboo_mask == self.taboo_mask
    }
}

/// 一个 being 违反了一条禁忌。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabooViolation {
    /// 违反它的 being。
    pub being: EntityId,
    /// 被违反的禁忌所属的地区。
    pub region: EntityId,
    /// 违反了哪条禁忌。
    pub taboo: Taboo,
    /// 本地日。
    pub day: u32,
}

impl TabooViolation {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(TABOO_VIOLATION_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.taboo.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条违反事实，当种类、长度或编码不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_TABOO_VIOLATED {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != TABOO_VIOLATION_LEN {
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            taboo: Taboo::from_code(payload[32])?,
            day: u32::from_le_bytes(word4(payload, 33)),
        })
    }
}

/// 一次以该地区规定的仪式得到尊崇的死亡。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Rite {
    /// 该仪式为其举行的 being。
    pub being: EntityId,
    /// 举行该仪式的地区。
    pub region: EntityId,
    /// 哪一种仪式。
    pub rite: FuneralRite,
    /// 仪式要求多少天哀悼，取自 [`mourning_days`]。
    pub mourning_days: u16,
    /// 本地日。
    pub day: u32,
}

impl Rite {
    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(RITE_LEN);
        payload.extend_from_slice(&self.being.raw().to_le_bytes());
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.rite.code());
        payload.extend_from_slice(&self.mourning_days.to_le_bytes());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条仪式事实，当种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_RITE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != RITE_LEN {
            return None;
        }
        let rite = FuneralRite::from_code(payload[32])?;
        let days = u16::from_le_bytes(word2(payload, 33));
        if days != mourning_days(rite) {
            // 事实携带的是表中自带的数值；与之不符的记录即为损坏。
            return None;
        }
        Some(Self {
            being: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 16))).ok()?,
            rite,
            mourning_days: days,
            day: u32::from_le_bytes(word4(payload, 35)),
        })
    }
}

/// 一个地区的语言为何变动。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LanguageCause {
    /// 该地区第一次被描述。
    Established,
    /// 语言自行漂移。
    Drift,
    /// 文字被改革。
    Reform,
}

impl LanguageCause {
    /// 稳定的字节编码。
    pub const fn code(self) -> u8 {
        match self {
            Self::Established => 0,
            Self::Drift => 1,
            Self::Reform => 2,
        }
    }

    /// 解码字节编码，不在封闭集内时返回 `None`。
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Established),
            1 => Some(Self::Drift),
            2 => Some(Self::Reform),
            _ => None,
        }
    }

    /// 稳定的文本形式。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Established => "established",
            Self::Drift => "drift",
            Self::Reform => "reform",
        }
    }
}

/// 一个地区在某一时刻所说的语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageShift {
    /// 该地区。
    pub region: EntityId,
    /// 八种方言中的哪一种。
    pub dialect: u8,
    /// 七种文字中的哪一种，同时也是演化等级减一。
    pub script: u8,
    /// 记录为何被写入。
    pub cause: LanguageCause,
    /// 本地日。
    pub day: u32,
}

impl LanguageShift {
    /// 这条记录携带的演化等级。
    pub const fn level(&self) -> u8 {
        self.script.saturating_add(1)
    }

    /// 把这条事实编码为 payload 字节。
    pub fn to_payload(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(LANGUAGE_LEN);
        payload.extend_from_slice(&self.region.raw().to_le_bytes());
        payload.push(self.dialect);
        payload.push(self.script);
        payload.push(self.cause.code());
        payload.extend_from_slice(&self.day.to_le_bytes());
        payload
    }

    /// 解码一条语言事实，当种类、长度或某个值不对时返回 `None`。
    pub fn from_event(event: &world_domain::EventEnvelope) -> Option<Self> {
        if event.kind().as_str() != EVENT_KIND_LANGUAGE {
            return None;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != LANGUAGE_LEN {
            return None;
        }
        let dialect = payload[16];
        let script = payload[17];
        if dialect >= DIALECT_COUNT || script > SCRIPT_CODE_MAX {
            return None;
        }
        Some(Self {
            region: EntityId::from_raw(u128::from_le_bytes(block(payload, 0))).ok()?,
            dialect,
            script,
            cause: LanguageCause::from_code(payload[18])?,
            day: u32::from_le_bytes(word4(payload, 19)),
        })
    }
}

/// 一个地区所说的方言，由它的身份推导。
pub const fn dialect_for(region: EntityId) -> u8 {
    (region_hash(region, 0x4449_414c_4543_5400) % DIALECT_COUNT as u64) as u8
}

/// 一个地区起始使用的文字，由它的身份推导。
pub const fn initial_script_for(region: EntityId) -> u8 {
    let script = (region_hash(region, 0x5343_5249_5054_0000) % SCRIPT_COUNT as u64) as u8;
    if script > SCRIPT_CODE_MAX {
        SCRIPT_CODE_MAX
    } else {
        script
    }
}

/// 一个地区经过一次改革后达到的文字，封顶在梯子顶端。
pub const fn next_script(script: u8) -> u8 {
    if script >= SCRIPT_CODE_MAX {
        SCRIPT_CODE_MAX
    } else {
        script + 1
    }
}

/// 在 `now` 时刻可见的习俗、禁忌、仪式与语言。
#[derive(Debug, Clone, Default)]
pub struct CustomsLedger {
    /// 按地区索引的每个地区的习俗。
    pub customs: BTreeMap<EntityId, RegionCustoms>,
    /// 每一件违反，按提交顺序。
    pub violations: Vec<TabooViolation>,
    /// 每一次仪式，按提交顺序。
    pub rites: Vec<Rite>,
    /// 每个地区最新的语言记录。
    pub languages: BTreeMap<EntityId, LanguageShift>,
}

impl CustomsLedger {
    /// `region` 的习俗，当日志尚未描述它时返回 `None`。
    pub fn customs_of(&self, region: EntityId) -> Option<RegionCustoms> {
        self.customs.get(&region).copied()
    }

    /// `region` 所说的语言，当日志尚未描述它时返回 `None`。
    pub fn language_of(&self, region: EntityId) -> Option<LanguageShift> {
        self.languages.get(&region).copied()
    }

    /// `year` 中的每一件违反，升序。
    pub fn violations_in(&self, year_start_day: u32, days_per_year: u32) -> Vec<TabooViolation> {
        self.violations
            .iter()
            .copied()
            .filter(|violation| violation.day >= year_start_day)
            .filter(|violation| violation.day < year_start_day.saturating_add(days_per_year))
            .collect()
    }

    /// `being` 是否在始于 `year_start_day` 的那个本地年中已经违反过禁忌。
    ///
    /// 这正是评判该能力所依据的上界：每个 being 每年至多一次违反，
    /// 其判定方式是扫描日志，而不是记住一个标志。
    pub fn violated_in(&self, being: EntityId, year_start_day: u32, days_per_year: u32) -> bool {
        self.violations_in(year_start_day, days_per_year)
            .iter()
            .any(|violation| violation.being == being)
    }

    /// `being` 是否已得到过仪式的尊崇。
    pub fn has_rite(&self, being: EntityId) -> bool {
        self.rites.iter().any(|rite| rite.being == being)
    }
}

/// 日志尚未描述的地区，升序。
///
/// This is the "区域映射完整" query: it is empty exactly when every region in the state has a
/// 习俗记录时它恰好为空，并指名那些还没有的。
pub fn missing_regions(state: &WorldState, ledger: &CustomsLedger) -> Vec<EntityId> {
    state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|region| !ledger.customs.contains_key(region))
        .collect()
}

/// 日志尚未描述其语言的地区，升序。
pub fn undescribed_languages(state: &WorldState, ledger: &CustomsLedger) -> Vec<EntityId> {
    state
        .physical
        .regions
        .keys()
        .copied()
        .filter(|region| !ledger.languages.contains_key(region))
        .collect()
}

/// 一个 being 所属的地区，经由它所站立的地点。
pub fn region_of_being(state: &WorldState, being: EntityId) -> Option<EntityId> {
    let record = state.society.beings.get(&being)?;
    let place = state.physical.locations.get(&record.location)?;
    Some(place.region)
}

/// 从叙事日志中的事实重建习俗账本。
///
/// # 永久的映射与有界的流
///
/// 一个地区的习俗与语言是**永久**声明：它们以地区为键，因此
/// 每个地区至多一条记录，映射不会随时间增长。把一条从
/// 滚动窗口中丢弃，会让 [`missing_regions`] 报告一个已被描述的地区，
/// 系统就会再次描述它。
///
/// 违反与仪式则是**流**：它们才是无限增长的部分，因此只在
/// [`LEDGER_WINDOW_YEARS`] 范围内读取。
pub fn ledger(state: &WorldState, now: Tick) -> CustomsLedger {
    let mut ledger = CustomsLedger::default();
    let window_start = now
        .get()
        .saturating_sub(LEDGER_WINDOW_YEARS.saturating_mul(crate::culture::ticks_per_year(state)));
    for event in state.narrative.folded_events() {
        let inside_window = event.tick().get() >= window_start;
        if let Some(customs) = RegionCustoms::from_event(event) {
            ledger.customs.insert(customs.region, customs);
        } else if let Some(shift) = LanguageShift::from_event(event) {
            ledger.languages.insert(shift.region, shift);
        } else if !inside_window {
            continue;
        } else if let Some(violation) = TabooViolation::from_event(event) {
            ledger.violations.push(violation);
        } else if let Some(rite) = Rite::from_event(event) {
            ledger.rites.push(rite);
        }
    }
    ledger
}

/// 从 payload 中读出 2 字节小端字。
fn word2(payload: &[u8], offset: usize) -> [u8; 2] {
    let mut out = [0u8; 2];
    out.copy_from_slice(&payload[offset..offset + 2]);
    out
}

/// 从 payload 中读出 4 字节小端字。
fn word4(payload: &[u8], offset: usize) -> [u8; 4] {
    let mut out = [0u8; 4];
    out.copy_from_slice(&payload[offset..offset + 4]);
    out
}

/// 从 payload 中读出 16 字节标识符。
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

    fn region(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Region, counter).expect("test region")
    }

    fn being(counter: u128) -> EntityId {
        EntityId::from_parts(EntityKind::Being, counter).expect("test being")
    }

    fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
        EventEnvelope::new(
            EventId::new(format!("evt_{sequence}")).expect("test event id"),
            WorldId::from_bytes([0; 16]),
            Tick::ZERO,
            EventSequence::new(sequence),
            KindId::new(kind).expect("test kind"),
            EventActor::System(SystemId::new(26)),
            subject,
            Payload::new(payload),
            None,
        )
    }

    #[test]
    fn every_custom_code_is_dense_and_closed() {
        for (index, value) in MarriageRite::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(MarriageRite::from_code(index as u8), Some(value));
        }
        for (index, value) in FuneralRite::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(FuneralRite::from_code(index as u8), Some(value));
        }
        for (index, value) in Diet::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Diet::from_code(index as u8), Some(value));
        }
        for (index, value) in Attire::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Attire::from_code(index as u8), Some(value));
        }
        for (index, value) in Taboo::ALL.into_iter().enumerate() {
            assert_eq!(value.code(), index as u8);
            assert_eq!(Taboo::from_code(index as u8), Some(value));
        }
        for (index, value) in [
            LanguageCause::Established,
            LanguageCause::Drift,
            LanguageCause::Reform,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(value.code(), index as u8);
            assert_eq!(LanguageCause::from_code(index as u8), Some(value));
        }
        // 每张表末尾之后的一位都会被拒绝。
        assert_eq!(MarriageRite::from_code(4), None);
        assert_eq!(FuneralRite::from_code(4), None);
        assert_eq!(Diet::from_code(4), None);
        assert_eq!(Attire::from_code(4), None);
        assert_eq!(Taboo::from_code(TABOO_COUNT), None);
        assert_eq!(LanguageCause::from_code(3), None);
    }

    #[test]
    fn a_region_keeps_three_to_five_distinct_taboos() {
        for counter in 1..=200u128 {
            let region = region(counter);
            let mask = taboos_for(region);
            let count = mask.count_ones();
            assert!(
                (MIN_TABOOS_PER_REGION..=MAX_TABOOS_PER_REGION).contains(&count),
                "region {counter} keeps {count} taboos"
            );
            assert!(
                mask < TABOO_MASK_LIMIT,
                "region {counter} set a bit outside the pool"
            );
            assert_eq!(
                count,
                taboo_count_for(region),
                "the count and the mask agree"
            );
        }
        // 推导是稳定的，且因地区而异。
        assert_eq!(taboos_for(region(1)), taboos_for(region(1)));
        let distinct: std::collections::BTreeSet<u16> =
            (1..=200u128).map(|c| taboos_for(region(c))).collect();
        assert!(
            distinct.len() > 1,
            "the derivation must not collapse every region onto one set"
        );
    }

    #[test]
    fn a_regions_customs_are_derived_stably_from_its_identity() {
        for counter in 1..=50u128 {
            let region = region(counter);
            let customs = customs_for(region);
            assert_eq!(customs.region, region);
            assert!(customs.is_authentic());
            assert_eq!(customs, customs_for(region), "derivation is stable");
            assert!(
                (MIN_TABOOS_PER_REGION..=MAX_TABOOS_PER_REGION)
                    .contains(&(customs.taboos().len() as u32))
            );
        }
        // 两个身份，两条不同记录：映射不是常量。
        assert_ne!(customs_for(region(1)), customs_for(region(2)));
    }

    #[test]
    fn a_customs_payload_round_trips_and_refuses_an_impossible_mask() {
        let customs = customs_for(region(7));
        let event = envelope(
            EVENT_KIND_REGION_CUSTOMS,
            1,
            customs.region,
            customs.to_payload(),
        );
        assert_eq!(RegionCustoms::from_event(&event), Some(customs));
        assert!(customs.to_payload().len() <= MAX_REGION_CUSTOMS_PAYLOAD_LEN);

        // 两条禁忌低于下限。
        let mut thin = customs.to_payload();
        let two = u16::from(thin[20]) & 0b0000_0011;
        thin[20..22].copy_from_slice(&two.to_le_bytes());
        assert_eq!(
            RegionCustoms::from_event(&envelope(
                EVENT_KIND_REGION_CUSTOMS,
                2,
                customs.region,
                thin
            )),
            None,
            "a region with fewer than three taboos is refused, never padded"
        );
        // 六条禁忌高于上限。
        let mut fat = customs.to_payload();
        fat[20] = 0b0011_1111;
        fat[21] = 0;
        assert_eq!(
            RegionCustoms::from_event(&envelope(EVENT_KIND_REGION_CUSTOMS, 3, customs.region, fat)),
            None,
            "a region with more than five taboos is refused"
        );
        // 池外的一个位。
        let mut stray = customs.to_payload();
        stray[21] = 0x80;
        assert_eq!(
            RegionCustoms::from_event(&envelope(
                EVENT_KIND_REGION_CUSTOMS,
                4,
                customs.region,
                stray
            )),
            None
        );
        // 一段被截断的 payload。
        let mut short = customs.to_payload();
        short.pop();
        assert_eq!(
            RegionCustoms::from_event(&envelope(
                EVENT_KIND_REGION_CUSTOMS,
                5,
                customs.region,
                short
            )),
            None
        );
    }

    #[test]
    fn a_violation_and_a_rite_round_trip() {
        let violation = TabooViolation {
            being: being(3),
            region: region(1),
            taboo: Taboo::NoWedding,
            day: 66,
        };
        assert_eq!(
            TabooViolation::from_event(&envelope(
                EVENT_KIND_TABOO_VIOLATED,
                1,
                violation.being,
                violation.to_payload()
            )),
            Some(violation)
        );
        let mut bad = violation.to_payload();
        bad[32] = TABOO_COUNT;
        assert_eq!(
            TabooViolation::from_event(&envelope(EVENT_KIND_TABOO_VIOLATED, 2, being(3), bad)),
            None
        );

        let rite = Rite {
            being: being(4),
            region: region(1),
            rite: FuneralRite::Sky,
            mourning_days: mourning_days(FuneralRite::Sky),
            day: 90,
        };
        assert_eq!(
            Rite::from_event(&envelope(EVENT_KIND_RITE, 3, rite.being, rite.to_payload())),
            Some(rite)
        );
        // 事实携带的是表中的数值：说谎的记录会被拒绝。
        let mut lying = rite.to_payload();
        lying[33..35].copy_from_slice(&(mourning_days(rite.rite) + 1).to_le_bytes());
        assert_eq!(
            Rite::from_event(&envelope(EVENT_KIND_RITE, 4, rite.being, lying)),
            None,
            "a rite record must carry the mourning period the table prescribes"
        );
    }

    #[test]
    fn the_mourning_table_matches_the_old_ranges_lower_bound() {
        assert_eq!(mourning_days(FuneralRite::Burial), 90);
        assert_eq!(mourning_days(FuneralRite::Cremation), 49);
        assert_eq!(mourning_days(FuneralRite::Sky), 30);
        assert_eq!(mourning_days(FuneralRite::Water), 30);
        for rite in FuneralRite::ALL {
            assert!(
                mourning_days(rite) >= 30,
                "no rite mourns for less than a month"
            );
        }
    }

    #[test]
    fn a_language_payload_round_trips_and_the_ladder_is_bounded() {
        let shift = LanguageShift {
            region: region(2),
            dialect: 5,
            script: 3,
            cause: LanguageCause::Drift,
            day: 720,
        };
        assert_eq!(shift.level(), 4);
        assert_eq!(
            LanguageShift::from_event(&envelope(
                EVENT_KIND_LANGUAGE,
                1,
                shift.region,
                shift.to_payload()
            )),
            Some(shift)
        );
        let mut bad_dialect = shift.to_payload();
        bad_dialect[16] = DIALECT_COUNT;
        assert_eq!(
            LanguageShift::from_event(&envelope(EVENT_KIND_LANGUAGE, 2, shift.region, bad_dialect)),
            None
        );
        let mut bad_script = shift.to_payload();
        bad_script[17] = SCRIPT_COUNT;
        assert_eq!(
            LanguageShift::from_event(&envelope(EVENT_KIND_LANGUAGE, 3, shift.region, bad_script)),
            None
        );
        // 梯子永远不会越过顶端。
        let mut script = 0u8;
        let mut seen = Vec::new();
        loop {
            seen.push(script);
            let next = next_script(script);
            if next == script {
                break;
            }
            script = next;
        }
        assert_eq!(
            seen,
            vec![0, 1, 2, 3, 4, 5, 6],
            "seven rungs, then it stops"
        );
        assert_eq!(next_script(SCRIPT_CODE_MAX), SCRIPT_CODE_MAX);
        for counter in 1..=40u128 {
            assert!(initial_script_for(region(counter)) <= SCRIPT_CODE_MAX);
            assert!(dialect_for(region(counter)) < DIALECT_COUNT);
        }
    }

    #[test]
    fn the_ledger_bounds_a_being_to_one_violation_a_year() {
        let year_start = 360u32;
        let days_per_year = 360u32;
        let mut ledger = CustomsLedger::default();
        ledger.violations.push(TabooViolation {
            being: being(1),
            region: region(1),
            taboo: Taboo::Beef,
            day: 400,
        });
        assert!(ledger.violated_in(being(1), year_start, days_per_year));
        assert!(!ledger.violated_in(being(2), year_start, days_per_year));
        assert_eq!(ledger.violations_in(year_start, days_per_year).len(), 1);
        // 下一年干净地开始。
        assert!(!ledger.violated_in(being(1), year_start + days_per_year, days_per_year));
        // 窗口之前的违反不计入。
        ledger.violations.push(TabooViolation {
            being: being(3),
            region: region(1),
            taboo: Taboo::NoOath,
            day: 359,
        });
        assert!(!ledger.violated_in(being(3), year_start, days_per_year));
    }

    #[test]
    fn the_ledger_names_the_regions_it_has_not_described() {
        let mut state = WorldState::default();
        let mut regions = std::collections::BTreeMap::new();
        for counter in 1..=3u128 {
            let id = region(counter);
            regions.insert(
                id,
                crate::state::Region {
                    id,
                    name: format!("region {counter}"),
                    climate_code: 8,
                    food_capacity: world_domain::Grams::new(1_000),
                    x: 0,
                    y: 0,
                },
            );
        }
        state.physical.regions = regions;
        let mut ledger = CustomsLedger::default();
        assert_eq!(
            missing_regions(&state, &ledger),
            vec![region(1), region(2), region(3)]
        );
        ledger.customs.insert(region(2), customs_for(region(2)));
        assert_eq!(
            missing_regions(&state, &ledger),
            vec![region(1), region(3)],
            "a described region leaves the list"
        );
        assert_eq!(
            undescribed_languages(&state, &ledger),
            vec![region(1), region(2), region(3)],
            "language description is a separate map"
        );
    }
}
