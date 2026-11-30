//! 智能体场的封闭词表：驱力、能力、可供性，以及
//! 旧引擎十五种 intents 到内核五种 intents 的投影（CAP-058）。
//!
//! 旧 `agentModel.ts` 里构成一次*决策*的一切，在那里也同样是小的封闭集
//! ——`DRIVE_KEYS` 六项，`ActorView.caps` 六项，`AffordTag` 十七项，
//! `ObjKey` 七项，`OpKey` 六项，`Primitive` 六项。它们本是 TypeScript 联合类型，因而已经
//! 封闭；本模块给它们稳定的数字编码与 `ALL` 数组，好让回放
//! 能校验其中一个、测试能枚举其中一个。
//!
//! # 本文件里唯一真正的决定
//!
//! [`derive_intent`] 就是旧的 `deriveEffect`，再加一层投影。旧函数返回
//! 十五个 `IntentKey` 之一；内核的 [`BeingIntent`] 只有五个。这一投影是
//! 产品决定，不是机械换算，因此它被写成一张每条都带注释的表，
//! 并由 [`LostIntent`] 点明它摧毁的每一处区分。`docs/05` 正是它
//! 存在的理由：intent 是 being 能*执行*的东西，而“向王座请愿”不是
//! `Mutation::SetBeingIntent`——或移动系统——能作用的对象。

use world_domain::BeingIntent;

/// 构成一个行动者欲求的六个权重之一。即旧的 `DRIVE_KEYS`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Drive {
    /// 掌握权柄。
    Power = 0,
    /// 求得安全。
    Security = 1,
    /// 被人谈论。
    Fame = 2,
    /// 变得富有。
    Wealth = 3,
    /// 看到血脉延续。
    Succession = 4,
    /// 不听命于任何人。
    Autonomy = 5,
}

impl Drive {
    /// 所有驱力，按 wire code 顺序。
    pub const ALL: [Self; 6] = [
        Self::Power,
        Self::Security,
        Self::Fame,
        Self::Wealth,
        Self::Succession,
        Self::Autonomy,
    ];

    /// 驱力数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的 wire code。永不重新分配既有编号。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Power),
            1 => Some(Self::Security),
            2 => Some(Self::Fame),
            3 => Some(Self::Wealth),
            4 => Some(Self::Succession),
            5 => Some(Self::Autonomy),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Power => "power",
            Self::Security => "security",
            Self::Fame => "fame",
            Self::Wealth => "wealth",
            Self::Succession => "succession",
            Self::Autonomy => "autonomy",
        }
    }

    /// 该驱力在 [`Drives::weights`] 中的下标。
    #[must_use]
    pub const fn index(self) -> usize {
        self.code() as usize
    }
}

/// 行动者借以行动的六个能力之一。即旧的 `ActorView.caps`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Capability {
    /// 能放置的身体。
    Force = 0,
    /// 能搬动的货物。
    Wealth = 1,
    /// 能够到的人。
    Influence = 2,
    /// 能主张的权利。
    Authority = 3,
    /// 能覆盖的距离。
    Mobility = 4,
    /// 能依赖的意志。
    Loyalty = 5,
}

impl Capability {
    /// 所有能力，按 wire code 顺序。
    pub const ALL: [Self; 6] = [
        Self::Force,
        Self::Wealth,
        Self::Influence,
        Self::Authority,
        Self::Mobility,
        Self::Loyalty,
    ];

    /// 能力数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的 wire code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Force),
            1 => Some(Self::Wealth),
            2 => Some(Self::Influence),
            3 => Some(Self::Authority),
            4 => Some(Self::Mobility),
            5 => Some(Self::Loyalty),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Force => "force",
            Self::Wealth => "wealth",
            Self::Influence => "influence",
            Self::Authority => "authority",
            Self::Mobility => "mobility",
            Self::Loyalty => "loyalty",
        }
    }

    /// 该能力在 [`Caps::values`] 中的下标。
    #[must_use]
    pub const fn index(self) -> usize {
        self.code() as usize
    }
}

/// 行动者的六个权重，以 basis points 计。旧代码是 `0.0..=1.0` 里的 `Record<DriveKey, number>`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Drives {
    /// 每个 [`Drive`] 一个权重，按 [`Drive::index`] 索引。
    pub weights: [i32; Drive::COUNT],
}

impl Drives {
    /// 什么都不想要的行动者。
    #[must_use]
    pub const fn none() -> Self {
        Self {
            weights: [0; Drive::COUNT],
        }
    }

    /// 权重完全偏向某一种驱力的行动者。
    #[must_use]
    pub const fn only(drive: Drive, weight: i32) -> Self {
        let mut weights = [0; Drive::COUNT];
        weights[drive.index()] = weight;
        Self { weights }
    }

    /// 单个驱力的权重，以 basis points 计。
    #[must_use]
    pub const fn get(&self, drive: Drive) -> i32 {
        self.weights[drive.index()]
    }

    /// 这个行动者多想要某个操作所服务的东西。
    ///
    /// `serve` 就是操作的驱力表，与旧 `OPS[].serve` 完全一样：一组
    /// 部分权重。其总和就是吸引力，以 basis points 表示“我想要的东西里
    /// 这件事满足了多少”。
    #[must_use]
    pub fn appeal(&self, serve: &[(Drive, i32)]) -> i32 {
        let mut total: i64 = 0;
        for (drive, weight) in serve {
            total += i64::from(self.get(*drive)) * i64::from(*weight);
        }
        // 每项最多 10_000 * 10_000，且至多六项，因此总和
        // 完全放得下；除法把它折回以 basis points 计的吸引力。
        i32::try_from(total / i64::from(super::BP_SCALE)).unwrap_or(i32::MAX)
    }
}

/// 行动者的六个能力，以 basis points 计。即旧的 `ActorView.caps`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Caps {
    /// 每个 [`Capability`] 一个值，按 [`Capability::index`] 索引。
    pub values: [i32; Capability::COUNT],
}

impl Caps {
    /// 什么都做不了的行动者。
    #[must_use]
    pub const fn none() -> Self {
        Self {
            values: [0; Capability::COUNT],
        }
    }

    /// 只具备一种能力、取一个值的行动者。
    #[must_use]
    pub const fn only(capability: Capability, value: i32) -> Self {
        let mut values = [0; Capability::COUNT];
        values[capability.index()] = value;
        Self { values }
    }

    /// 单个能力的值，以 basis points 计。
    #[must_use]
    pub const fn get(&self, capability: Capability) -> i32 {
        self.values[capability.index()]
    }

    /// 操作所需诸能力的均值——即旧的 `meanCaps`。
    ///
    /// 空的需求列表是编码错误而不是运行时情形，因此它返回零
    /// 而不是 panic：走到这里说明有张表要修，不是有世界要
    /// halt.
    #[must_use]
    pub fn mean(&self, need: &[Capability]) -> i32 {
        if need.is_empty() {
            return 0;
        }
        let mut total: i64 = 0;
        for capability in need {
            total += i64::from(self.get(*capability));
        }
        let count = i64::try_from(need.len()).unwrap_or(1).max(1);
        i32::try_from(total / count).unwrap_or(i32::MAX)
    }
}

/// 一个对象允许对它做什么。即旧的 `AffordTag`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AffordTag {
    /// 某人自己的立足之地。
    Base = 0,
    /// 权力的座位。
    Seat = 1,
    /// 存放的货物。
    Stock = 2,
    /// A crowd.
    Populace = 3,
    /// A rival.
    Foe = 4,
    /// 领地的边缘。
    Frontier = 5,
    /// 武装的随从。
    Retinue = 6,
    /// 另一个人。
    Person = 7,
    /// A place.
    Place = 8,
    /// 一件物品。
    Item = 9,
    /// 可以保存。
    Holdable = 10,
    /// 可以改良。
    Improvable = 11,
    /// 可以移动。
    Movable = 12,
    /// 可以易手。
    Transferable = 13,
    /// 可以防守。
    Defensible = 14,
    /// 可以劝说。
    Swayable = 15,
    /// 可以打动。
    Impressible = 16,
}

impl AffordTag {
    /// 所有标签，按 wire code 顺序。
    pub const ALL: [Self; 17] = [
        Self::Base,
        Self::Seat,
        Self::Stock,
        Self::Populace,
        Self::Foe,
        Self::Frontier,
        Self::Retinue,
        Self::Person,
        Self::Place,
        Self::Item,
        Self::Holdable,
        Self::Improvable,
        Self::Movable,
        Self::Transferable,
        Self::Defensible,
        Self::Swayable,
        Self::Impressible,
    ];

    /// 标签数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的 wire code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Base),
            1 => Some(Self::Seat),
            2 => Some(Self::Stock),
            3 => Some(Self::Populace),
            4 => Some(Self::Foe),
            5 => Some(Self::Frontier),
            6 => Some(Self::Retinue),
            7 => Some(Self::Person),
            8 => Some(Self::Place),
            9 => Some(Self::Item),
            10 => Some(Self::Holdable),
            11 => Some(Self::Improvable),
            12 => Some(Self::Movable),
            13 => Some(Self::Transferable),
            14 => Some(Self::Defensible),
            15 => Some(Self::Swayable),
            16 => Some(Self::Impressible),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Seat => "seat",
            Self::Stock => "stock",
            Self::Populace => "populace",
            Self::Foe => "foe",
            Self::Frontier => "frontier",
            Self::Retinue => "retinue",
            Self::Person => "person",
            Self::Place => "place",
            Self::Item => "item",
            Self::Holdable => "holdable",
            Self::Improvable => "improvable",
            Self::Movable => "movable",
            Self::Transferable => "transferable",
            Self::Defensible => "defensible",
            Self::Swayable => "swayable",
            Self::Impressible => "impressible",
        }
    }
}

/// 一个行动者能作用的对象。即旧的 `ObjKey`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ObjKey {
    /// 它自己的立足之地。
    SelfGround = 0,
    /// 权力之座。
    Throne = 1,
    /// 国库。
    Treasury = 2,
    /// 民众。
    People = 3,
    /// 对立的家族。
    Rivals = 4,
    /// 边境。
    Border = 5,
    /// 它的家臣。
    Retainers = 6,
}

impl ObjKey {
    /// 所有对象，按 wire code 顺序。
    pub const ALL: [Self; 7] = [
        Self::SelfGround,
        Self::Throne,
        Self::Treasury,
        Self::People,
        Self::Rivals,
        Self::Border,
        Self::Retainers,
    ];

    /// 对象数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的 wire code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::SelfGround),
            1 => Some(Self::Throne),
            2 => Some(Self::Treasury),
            3 => Some(Self::People),
            4 => Some(Self::Rivals),
            5 => Some(Self::Border),
            6 => Some(Self::Retainers),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SelfGround => "self",
            Self::Throne => "throne",
            Self::Treasury => "treasury",
            Self::People => "people",
            Self::Rivals => "rivals",
            Self::Border => "border",
            Self::Retainers => "retainers",
        }
    }

    /// 这个对象允许对它做什么。即旧的 `OBJECTS[].tags`，逐项对应。
    #[must_use]
    pub const fn tags(self) -> &'static [AffordTag] {
        match self {
            Self::SelfGround => &[
                AffordTag::Base,
                AffordTag::Improvable,
                AffordTag::Defensible,
            ],
            Self::Throne => &[AffordTag::Seat, AffordTag::Holdable],
            Self::Treasury => &[
                AffordTag::Stock,
                AffordTag::Improvable,
                AffordTag::Transferable,
            ],
            Self::People => &[AffordTag::Populace, AffordTag::Swayable, AffordTag::Movable],
            Self::Rivals => &[AffordTag::Foe, AffordTag::Holdable],
            Self::Border => &[
                AffordTag::Frontier,
                AffordTag::Defensible,
                AffordTag::Transferable,
            ],
            Self::Retainers => &[AffordTag::Retinue, AffordTag::Movable],
        }
    }
}

/// 行动者能对对象做的事。即旧的 `OpKey`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpKey {
    /// 拿走它。
    Seize = 0,
    /// 让它更多。
    Grow = 1,
    /// 留住它。
    Hold = 2,
    /// 与它交易。
    Exchange = 3,
    /// 远离它。
    Avoid = 4,
    /// 谈论它。
    Speak = 5,
}

impl OpKey {
    /// 所有操作，按 wire code 顺序。
    pub const ALL: [Self; 6] = [
        Self::Seize,
        Self::Grow,
        Self::Hold,
        Self::Exchange,
        Self::Avoid,
        Self::Speak,
    ];

    /// 操作数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的 wire code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Seize),
            1 => Some(Self::Grow),
            2 => Some(Self::Hold),
            3 => Some(Self::Exchange),
            4 => Some(Self::Avoid),
            5 => Some(Self::Speak),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seize => "seize",
            Self::Grow => "grow",
            Self::Hold => "hold",
            Self::Exchange => "exchange",
            Self::Avoid => "avoid",
            Self::Speak => "speak",
        }
    }

    /// 该操作所依的 primitive。即旧的 `OPS[].prim`。
    #[must_use]
    pub const fn primitive(self) -> Primitive {
        match self {
            Self::Seize => Primitive::Transfer,
            Self::Grow | Self::Hold => Primitive::Shift,
            Self::Exchange => Primitive::Link,
            Self::Avoid => Primitive::Abandon,
            Self::Speak => Primitive::Speak,
        }
    }

    /// 它出错的风险，以 basis points 计。即旧的 `OPS[].risk`。
    #[must_use]
    pub const fn risk_bp(self) -> i32 {
        match self {
            Self::Seize => 4_500,
            Self::Grow => 1_500,
            Self::Hold => 500,
            Self::Exchange => 1_500,
            Self::Avoid => 0,
            Self::Speak => 1_500,
        }
    }

    /// 该操作服务于哪些驱力、各多少。即旧的 `OPS[].serve`。
    ///
    /// 这是驱力被挂到操作上的*唯一*位置，与 `OPS` 完全一样，因此
    /// 一条测试可以一次校验整张表。
    #[must_use]
    pub const fn serves(self) -> &'static [(Drive, i32)] {
        match self {
            Self::Seize => &[
                (Drive::Power, 5_500),
                (Drive::Autonomy, 4_500),
                (Drive::Security, 3_500),
            ],
            Self::Grow => &[
                (Drive::Wealth, 4_000),
                (Drive::Power, 3_000),
                (Drive::Security, 2_000),
            ],
            Self::Hold => &[(Drive::Security, 5_000)],
            Self::Exchange => &[
                (Drive::Security, 4_000),
                (Drive::Wealth, 3_000),
                (Drive::Fame, 2_000),
            ],
            Self::Avoid => &[(Drive::Security, 5_000)],
            Self::Speak => &[(Drive::Fame, 6_000), (Drive::Power, 2_000)],
        }
    }
}

/// 一组操作之下唯一的物理动词。即旧的 `Primitive`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Primitive {
    /// 看它——需要注意力。
    Read = 0,
    /// 移动它——需要货物或触及。
    Shift = 1,
    /// 让它易手——需要身体或触及。
    Transfer = 2,
    /// 把自己附着于它——需要触及或货物。
    Link = 3,
    /// 停止触碰它——需要离开的能力。
    Abandon = 4,
    /// 谈论它——需要触及。
    Speak = 5,
}

impl Primitive {
    /// 所有 primitive，按 wire code 顺序。
    pub const ALL: [Self; 6] = [
        Self::Read,
        Self::Shift,
        Self::Transfer,
        Self::Link,
        Self::Abandon,
        Self::Speak,
    ];

    /// 稳定的 wire code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Read),
            1 => Some(Self::Shift),
            2 => Some(Self::Transfer),
            3 => Some(Self::Link),
            4 => Some(Self::Abandon),
            5 => Some(Self::Speak),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Shift => "shift",
            Self::Transfer => "transfer",
            Self::Link => "link",
            Self::Abandon => "abandon",
            Self::Speak => "speak",
        }
    }

    /// 行动者执行它所需的东西。即旧的 `PRIMITIVE_NEED`。
    #[must_use]
    pub const fn need(self) -> &'static [Capability] {
        match self {
            Self::Read => &[Capability::Influence],
            Self::Shift => &[Capability::Wealth, Capability::Influence],
            Self::Transfer => &[Capability::Force, Capability::Influence],
            Self::Link => &[Capability::Influence, Capability::Wealth],
            Self::Abandon => &[Capability::Mobility],
            Self::Speak => &[Capability::Influence],
        }
    }
}

/// 旧引擎能产生的十五种 intent 之一。即旧的 `IntentKey`。
///
/// 完整保留而不立即合并，因为合并才是有意思的部分：
/// [`Self::kernel_intent`] 说明每个变成什么，[`lost_intent`] 重建
/// 一个内核 intent 吸收了哪些旧 intent。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LostIntent {
    /// 坚守本分。
    Loyal = 0,
    /// 观望。
    Hedge = 1,
    /// 聚敛货物。
    Amass = 2,
    /// 结交朋友。
    Ally = 3,
    /// 巩固地位。
    Fortify = 4,
    /// 施予救济。
    Relief = 5,
    /// 求取某物。
    Petition = 6,
    /// 直接夺走某物。
    Seize = 7,
    /// 起而反抗。
    Rebel = 8,
    /// 离开主人。
    Defect = 9,
    /// 出声反对。
    Critique = 10,
    /// 把它藏起来。
    Hoard = 11,
    /// 与敌人合谋。
    Collude = 12,
    /// 收留某人。
    Shelter = 13,
    /// 把它剥光。
    Plunder = 14,
}

impl LostIntent {
    /// 所有旧 intent，按 wire code 顺序。
    pub const ALL: [Self; 15] = [
        Self::Loyal,
        Self::Hedge,
        Self::Amass,
        Self::Ally,
        Self::Fortify,
        Self::Relief,
        Self::Petition,
        Self::Seize,
        Self::Rebel,
        Self::Defect,
        Self::Critique,
        Self::Hoard,
        Self::Collude,
        Self::Shelter,
        Self::Plunder,
    ];

    /// 旧 intent 数量。
    pub const COUNT: usize = Self::ALL.len();

    /// 稳定的 wire code。
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }

    /// 解码一个 wire code。
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Loyal),
            1 => Some(Self::Hedge),
            2 => Some(Self::Amass),
            3 => Some(Self::Ally),
            4 => Some(Self::Fortify),
            5 => Some(Self::Relief),
            6 => Some(Self::Petition),
            7 => Some(Self::Seize),
            8 => Some(Self::Rebel),
            9 => Some(Self::Defect),
            10 => Some(Self::Critique),
            11 => Some(Self::Hoard),
            12 => Some(Self::Collude),
            13 => Some(Self::Shelter),
            14 => Some(Self::Plunder),
            _ => None,
        }
    }

    /// 稳定的英文名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Loyal => "loyal",
            Self::Hedge => "hedge",
            Self::Amass => "amass",
            Self::Ally => "ally",
            Self::Fortify => "fortify",
            Self::Relief => "relief",
            Self::Petition => "petition",
            Self::Seize => "seize",
            Self::Rebel => "rebel",
            Self::Defect => "defect",
            Self::Critique => "critique",
            Self::Hoard => "hoard",
            Self::Collude => "collude",
            Self::Shelter => "shelter",
            Self::Plunder => "plunder",
        }
    }

    /// 这个旧 intent 变成的内核 intent。
    ///
    /// 规则是“being 在一个 tick 里究竟能*做*什么”，五个内核
    /// intent 就是全部答案：
    ///
    /// | kernel intent | 旧 intents | 原因 |
    /// |---|---|---|
    /// | `Idle` | loyal | 待命就是什么都不做 |
    /// | `Rest` | hedge, fortify, shelter | 三者都是原地不动并巩固 |
    /// | `Forage` | amass, hoard, seize, plunder | 四者都是获取货物 |
    /// | `Socialize` | ally, relief, petition, critique, collude | 五者都需要另一个人的耳朵 |
    /// | `Move` | rebel, defect | 两者都是离开某地 |
    ///
    /// 十五个里有五个原样留存；十个被吸收。`Move` 是最薄的一级——
    /// 只有那两种叛离能够到它——这就是为什么一旦旧语义
    /// 再次变得要紧，它就是最该盯住的那个。
    #[must_use]
    pub const fn kernel_intent(self) -> BeingIntent {
        match self {
            Self::Loyal => BeingIntent::Idle,
            Self::Hedge | Self::Fortify | Self::Shelter => BeingIntent::Rest,
            Self::Amass | Self::Hoard | Self::Seize | Self::Plunder => BeingIntent::Forage,
            Self::Ally | Self::Relief | Self::Petition | Self::Critique | Self::Collude => {
                BeingIntent::Socialize
            }
            Self::Rebel | Self::Defect => BeingIntent::Move,
        }
    }
}

/// 旧的 `deriveEffect`：（对象允许什么，正在做什么）-> 一个旧 intent。
///
/// 各分支就是旧的 switch，保持旧顺序。顺序很重要：对王座执行 `seize`
/// 是请愿，不是夺取，因为座位只能请求。
#[must_use]
pub fn old_intent(tags: &[AffordTag], op: OpKey) -> LostIntent {
    let has = |tag: AffordTag| tags.contains(&tag);
    match op {
        OpKey::Seize => {
            if has(AffordTag::Frontier) || has(AffordTag::Foe) {
                LostIntent::Plunder
            } else if has(AffordTag::Seat) {
                LostIntent::Petition
            } else if has(AffordTag::Populace) {
                LostIntent::Rebel
            } else if has(AffordTag::Stock) {
                LostIntent::Amass
            } else if has(AffordTag::Retinue) {
                LostIntent::Defect
            } else {
                LostIntent::Seize
            }
        }
        OpKey::Grow => {
            if has(AffordTag::Populace) {
                LostIntent::Relief
            } else if has(AffordTag::Stock) || has(AffordTag::Retinue) {
                LostIntent::Amass
            } else if has(AffordTag::Seat) {
                LostIntent::Seize
            } else {
                LostIntent::Fortify
            }
        }
        OpKey::Hold => {
            if has(AffordTag::Stock) {
                LostIntent::Hoard
            } else if has(AffordTag::Populace) {
                LostIntent::Shelter
            } else if has(AffordTag::Foe) {
                LostIntent::Hedge
            } else {
                LostIntent::Loyal
            }
        }
        OpKey::Exchange => {
            if has(AffordTag::Populace) {
                LostIntent::Relief
            } else if has(AffordTag::Frontier) {
                LostIntent::Collude
            } else {
                LostIntent::Ally
            }
        }
        OpKey::Avoid => {
            if has(AffordTag::Populace) || has(AffordTag::Foe) {
                LostIntent::Shelter
            } else {
                LostIntent::Hedge
            }
        }
        OpKey::Speak => {
            if has(AffordTag::Populace) || has(AffordTag::Retinue) {
                LostIntent::Ally
            } else if has(AffordTag::Stock) {
                LostIntent::Relief
            } else {
                LostIntent::Critique
            }
        }
    }
}

/// 投影 CAP-058 真正要说的是：(tags, op) -> 内核五个 intent 之一。
#[must_use]
pub fn derive_intent(tags: &[AffordTag], op: OpKey) -> BeingIntent {
    old_intent(tags, op).kernel_intent()
}

/// 某个内核 intent 所吸收的旧 intent，按编码顺序。
///
/// 由测试以及任何想表达“这个 being 正在觅食，而在旧
/// 引擎里它会被说成囤积”的投影使用——损失因此可见而非无声。
#[must_use]
pub fn lost_intent(intent: BeingIntent) -> Vec<LostIntent> {
    LostIntent::ALL
        .into_iter()
        .filter(|old| old.kernel_intent() == intent)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_closed_set_round_trips_and_is_exhaustive() {
        for drive in Drive::ALL {
            assert_eq!(Drive::from_code(drive.code()), Some(drive));
            assert!(!drive.as_str().is_empty());
            assert_eq!(drive.index(), drive.code() as usize);
        }
        assert_eq!(Drive::from_code(6), None);
        for capability in Capability::ALL {
            assert_eq!(Capability::from_code(capability.code()), Some(capability));
            assert!(!capability.as_str().is_empty());
        }
        assert_eq!(Capability::from_code(6), None);
        for tag in AffordTag::ALL {
            assert_eq!(AffordTag::from_code(tag.code()), Some(tag));
            assert!(!tag.as_str().is_empty());
        }
        assert_eq!(AffordTag::from_code(17), None);
        for object in ObjKey::ALL {
            assert_eq!(ObjKey::from_code(object.code()), Some(object));
            assert!(!object.tags().is_empty());
        }
        assert_eq!(ObjKey::from_code(7), None);
        for op in OpKey::ALL {
            assert_eq!(OpKey::from_code(op.code()), Some(op));
            assert_eq!(
                Primitive::from_code(op.primitive().code()),
                Some(op.primitive())
            );
            assert!(!op.serves().is_empty(), "{op:?} serves no drive at all");
            assert!((0..=super::super::BP_SCALE).contains(&op.risk_bp()));
        }
        assert_eq!(OpKey::from_code(6), None);
        for primitive in Primitive::ALL {
            assert_eq!(Primitive::from_code(primitive.code()), Some(primitive));
            assert!(!primitive.need().is_empty());
        }
        assert_eq!(Primitive::from_code(6), None);
        for old in LostIntent::ALL {
            assert_eq!(LostIntent::from_code(old.code()), Some(old));
            assert!(!old.as_str().is_empty());
        }
        assert_eq!(LostIntent::from_code(15), None);
    }

    #[test]
    fn the_operation_table_is_the_old_one() {
        // 六张 serve 表与六种风险，从 `OPS` 抄录并在此校验，好让日后的
        // 改动无法悄悄重调游戏平衡。
        assert_eq!(OpKey::Seize.risk_bp(), 4_500);
        assert_eq!(OpKey::Grow.risk_bp(), 1_500);
        assert_eq!(OpKey::Hold.risk_bp(), 500);
        assert_eq!(OpKey::Exchange.risk_bp(), 1_500);
        assert_eq!(OpKey::Avoid.risk_bp(), 0);
        assert_eq!(OpKey::Speak.risk_bp(), 1_500);
        assert_eq!(OpKey::Hold.serves(), &[(Drive::Security, 5_000)]);
        assert_eq!(OpKey::Avoid.serves(), &[(Drive::Security, 5_000)]);
        assert_eq!(
            OpKey::Speak.serves(),
            &[(Drive::Fame, 6_000), (Drive::Power, 2_000)]
        );
        // 每个操作都映射到一个 primitive，且每个 primitive 都可达。
        let mut seen = std::collections::BTreeSet::new();
        for op in OpKey::ALL {
            seen.insert(op.primitive());
        }
        // `read` 在旧表里没有操作：旧表中没有一项是纯粹的观看。
        assert_eq!(seen.len(), 5);
        assert!(!seen.contains(&Primitive::Read));
    }

    #[test]
    fn the_object_table_is_the_old_one() {
        assert_eq!(
            ObjKey::SelfGround.tags(),
            &[
                AffordTag::Base,
                AffordTag::Improvable,
                AffordTag::Defensible
            ]
        );
        assert_eq!(
            ObjKey::Throne.tags(),
            &[AffordTag::Seat, AffordTag::Holdable]
        );
        assert_eq!(
            ObjKey::People.tags(),
            &[AffordTag::Populace, AffordTag::Swayable, AffordTag::Movable]
        );
        assert_eq!(
            ObjKey::Rivals.tags(),
            &[AffordTag::Foe, AffordTag::Holdable]
        );
        // 没有对象是未打标签的，否则它永远无法被作用。
        for object in ObjKey::ALL {
            assert!(
                !object.tags().is_empty(),
                "{object:?} affords nothing and could never be chosen"
            );
        }
    }

    #[test]
    fn the_projection_reaches_every_kernel_intent() {
        // 投影的像就是整个内核词表：没有哪个 intent 是死的。
        let mut reached = std::collections::BTreeSet::new();
        for object in ObjKey::ALL {
            for op in OpKey::ALL {
                reached.insert(derive_intent(object.tags(), op));
            }
        }
        assert_eq!(reached.len(), BeingIntent::ALL.len());
        for intent in BeingIntent::ALL {
            assert!(
                reached.contains(&intent),
                "{intent:?} can never be produced"
            );
            assert!(
                !lost_intent(intent).is_empty(),
                "{intent:?} absorbed nothing"
            );
        }
    }

    #[test]
    fn the_projection_is_lossy_and_the_loss_is_named() {
        // 十五个旧 intent 变成五个，因此十处区分消失。这个数字是被断言
        // 出来的而非描述出来的：若日后改动保留得更多，此项失败，模块
        // 文档里的计数也得随之改。
        let total: usize = BeingIntent::ALL
            .into_iter()
            .map(|intent| lost_intent(intent).len())
            .sum();
        assert_eq!(total, LostIntent::COUNT);
        let surviving = BeingIntent::ALL
            .into_iter()
            .filter(|intent| lost_intent(*intent).len() == 1)
            .count();
        assert_eq!(surviving, 1, "only `Idle` maps one-to-one");
    }

    #[test]
    fn a_seat_is_asked_for_and_a_border_is_plundered() {
        // 旧 switch 的顺序，在当初为它写下的两个用例上校验。
        assert_eq!(
            old_intent(ObjKey::Throne.tags(), OpKey::Seize),
            LostIntent::Petition
        );
        assert_eq!(
            derive_intent(ObjKey::Throne.tags(), OpKey::Seize),
            BeingIntent::Socialize
        );
        assert_eq!(
            old_intent(ObjKey::Border.tags(), OpKey::Seize),
            LostIntent::Plunder
        );
        assert_eq!(
            derive_intent(ObjKey::Border.tags(), OpKey::Seize),
            BeingIntent::Forage
        );
        // 未打标签的对象被夺取时，只能得到一次赤裸的夺取。
        assert_eq!(old_intent(&[], OpKey::Seize), LostIntent::Seize);
        assert_eq!(old_intent(&[], OpKey::Hold), LostIntent::Loyal);
    }

    #[test]
    fn appeal_is_a_weighted_sum_in_basis_points() {
        // 一个只想要安全的 being，被给到一半是安全的操作，就取回一半
        // 它所要的东西。
        let drives = Drives::only(Drive::Security, super::super::BP_SCALE);
        assert_eq!(drives.appeal(&[(Drive::Security, 5_000)]), 5_000);
        // 什么都不想要，就什么都得不到。
        assert_eq!(Drives::none().appeal(OpKey::Seize.serves()), 0);
        // 操作不服务的驱力不贡献任何东西。
        let fame_only = Drives::only(Drive::Fame, super::super::BP_SCALE);
        assert_eq!(fame_only.appeal(&[(Drive::Security, 5_000)]), 0);
        assert_eq!(fame_only.appeal(OpKey::Speak.serves()), 6_000);
    }

    #[test]
    fn capability_means_ignore_the_capabilities_an_action_does_not_need() {
        let caps = Caps {
            values: [
                super::super::BP_SCALE, // force
                0,                      // wealth
                5_000,                  // influence
                0,                      // authority
                super::super::BP_SCALE, // mobility
                0,                      // loyalty
            ],
        };
        assert_eq!(caps.mean(Primitive::Speak.need()), 5_000);
        assert_eq!(
            caps.mean(Primitive::Transfer.need()),
            7_500,
            "force and influence average"
        );
        assert_eq!(caps.mean(Primitive::Abandon.need()), super::super::BP_SCALE);
        // 空的需求列表返回零而不是 panic。
        assert_eq!(caps.mean(&[]), 0);
        // 什么都做不了的行动者，处处均值为零。
        for primitive in Primitive::ALL {
            assert_eq!(Caps::none().mean(primitive.need()), 0);
        }
    }
}
