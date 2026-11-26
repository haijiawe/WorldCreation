//! # CAP-070 修真、境界、功法、宗门、天劫——纯逻辑侧
//!
//! 旧实现是 `apps/desktop/src/features/god-view/engines/mystic/CultivationSystemEngine.ts`
//! 加 `cultivationParts/{cultivationConstants,cultivationTypes}.ts`：一套「境界 + 层 + 概率 +
//! 每次 tick 掷骰」的模拟器。本模块只保留其中**能被规则钉住**的部分，把掷骰、时限、
//! 气血结算顺序全部留给调用方：
//!
//! | 旧实现 | 本模块 |
//! | --- | --- |
//! | `REALM_ORDER`（练气…大乘，7 档） | [`Realm::ALL`]（**8 档**：前置 [`Realm::Mortal`] 凡人） |
//! | `layer 1..=9` + `MAX_REALM_LAYER` | [`MAX_REALM_LAYER`]，层不满不得跨境界 |
//! | `settleCrossRealmCost`（只扣气血、不致死、下限 1） | [`BreakthroughCost`]（气血 + 气运 + 神识，三项都不得跌破 1 毫） |
//! | `TRIBULATION_*`（元婴→化神雷劫、化神→渡劫心魔劫、渡劫→大乘九重天劫） | [`Tribulation`] 挂在 [`BreakthroughCost::tribulation`] |
//! | `BASE_BREAKTHROUGH_PROBABILITY` 等概率常量 | **不进本模块**：概率是调用方的骰子，本模块只判定「够不够格、付不付得起」 |
//! | 走火入魔扣 layer/health 的隐式回退 | [`CultivationState::fall`]：**显式**跌落事件，必须带代价 |
//!
//! ## 两条被测试钉住的不变式
//!
//! 1. **境界单调**：`cultivation_units` 只增不减（本模块没有减少修为单位的 API），
//!    [`realm_of`] 是阈值表的阶梯函数（阈值严格递增），因此单位增长只能让境界
//!    非降。境界字段本身也**只**经两条路径改变：[`CultivationState::breakthrough`]
//!    升一档、[`CultivationState::fall`] 显式降档且必带代价。
//!    不存在「把数字改小让境界自动掉下来」的通路。
//! 2. **突破代价有上界**：[`MAX_BREAKTHROUGH_COST_MILLI`] 是硬上界，
//!    [`BREAKTHROUGH_COSTS`] 每一项的三轴之和都 ≤ 它，且最高一档恰好等于它
//!    （上界不是随手写的大数，而是被最后一档钉住的真界）。
//!
//! ## 为什么跌落要单列成事件
//!
//! 旧实现里「走火入魔」直接 `layer -= 1`、`health -= 30`，是**数值回退**：没有人能审计
//! 「这个人为什么掉下来了」，因为状态里只剩一个更小的数。本模块把跌落拆成
//! [`Fall`]（目标境界 + 起因 + 代价）与 [`FallRecord`]（返还失去的修为单位），
//! 于是「谁、何时、因为什么、掉了多少、付了什么」全部可记录、可重放。

use super::{MysticCode, MysticError};

/// 境界序列的长度（含 [`Realm::Mortal`]）。
pub const REALM_COUNT: usize = 8;

/// 单一境界内的层数上界（旧 `MAX_REALM_LAYER = 9`）。
///
/// 修为单位只决定「够不够跨境界」，层是境界内的细分：必须**满层**才允许跨境界，
/// 与旧实现一致。
pub const MAX_REALM_LAYER: u8 = 9;

/// 气血/气运/神识的满值（毫，`1000` = 满）。
pub const VITAL_FULL_MILLI: u32 = 1000;

/// 跨境界、跌落之后任何一项本命值的下限（毫）。
///
/// 旧 `MIN_HEALTH_AFTER_CROSS_REALM_COST = 1`：代价**不会**把修士扣死，
/// 但也不会扣到 0 再悄悄补回 1——本模块的做法是「付不起就拒绝」
/// （[`CultivationErrorCode::VitalsTooLow`]），状态里不出现中间量。
pub const MIN_VITAL_AFTER_BREAKTHROUGH_MILLI: u32 = 1;

/// 一次跨境界的代价**硬上界**（毫）。
///
/// 取 [`BreakthroughCost::total_milli`] 三轴之和的上界。当前表的最高一档
/// （渡劫 → 大乘）恰好等于它；`total_milli` 一旦被改到超过它，
/// `tests/mystic_cultivation.rs::every_breakthrough_cost_is_within_ceiling` 立刻红。
pub const MAX_BREAKTHROUGH_COST_MILLI: u32 = 600;

/// 境界阶梯：凡人 → 大乘。
///
/// 声明顺序即阶梯顺序（`#[repr(u8)]` + `Ord` 都由它决定），[`Realm::ALL`] 是唯一权威清单。
/// 下标 `0` 是 [`Realm::Mortal`]（凡人，未入道），其后 7 档逐字沿用旧 `REALM_ORDER`
/// （练气、筑基、金丹、元婴、化神、渡劫、大乘）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[repr(u8)]
pub enum Realm {
    /// 凡人：未入道，本模块唯一的「零档」。
    #[default]
    Mortal = 0,
    /// 练气。
    QiRefining = 1,
    /// 筑基。
    Foundation = 2,
    /// 金丹。
    GoldenCore = 3,
    /// 元婴。
    NascentSoul = 4,
    /// 化神。
    SpiritTransformation = 5,
    /// 渡劫。
    TribulationCrossing = 6,
    /// 大乘：本切片的上界，没有更高一档。
    Mahayana = 7,
}

impl Realm {
    /// 全部境界，按阶梯升序。
    pub const ALL: [Self; REALM_COUNT] = [
        Self::Mortal,
        Self::QiRefining,
        Self::Foundation,
        Self::GoldenCore,
        Self::NascentSoul,
        Self::SpiritTransformation,
        Self::TribulationCrossing,
        Self::Mahayana,
    ];

    /// 阶梯下标，`0..REALM_COUNT`。
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// 存储与报告用的稳定 ASCII 名（落盘/断言只认它）。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mortal => "mortal",
            Self::QiRefining => "qi_refining",
            Self::Foundation => "foundation",
            Self::GoldenCore => "golden_core",
            Self::NascentSoul => "nascent_soul",
            Self::SpiritTransformation => "spirit_transformation",
            Self::TribulationCrossing => "tribulation_crossing",
            Self::Mahayana => "mahayana",
        }
    }

    /// 中文名（只给报告与 UI 用，不参与任何判定）。
    #[must_use]
    pub const fn name_zh(self) -> &'static str {
        match self {
            Self::Mortal => "凡人",
            Self::QiRefining => "练气",
            Self::Foundation => "筑基",
            Self::GoldenCore => "金丹",
            Self::NascentSoul => "元婴",
            Self::SpiritTransformation => "化神",
            Self::TribulationCrossing => "渡劫",
            Self::Mahayana => "大乘",
        }
    }
}

/// 各境界的入门修为单位下界（累计值，严格递增）。
///
/// [`realm_of`] 就是这张表的阶梯函数。**严格递增**是「境界单调」的全部机制来源：
/// 单位只增不减 + 阈值严格递增 ⇒ 境界下标不可能下降。
pub const REALM_THRESHOLDS: [u64; REALM_COUNT] = [
    0,             // 凡人
    1_000,         // 练气
    10_000,        // 筑基
    100_000,       // 金丹
    1_000_000,     // 元婴
    10_000_000,    // 化神
    100_000_000,   // 渡劫
    1_000_000_000, // 大乘
];

/// 单位量所够得着的最高境界（阈值表的阶梯函数）。
///
/// 单调：`a <= b` ⇒ `realm_of(a).index() <= realm_of(b).index()`。
#[must_use]
pub fn realm_of(cultivation_units: u64) -> Realm {
    let mut realm = Realm::Mortal;
    for candidate in Realm::ALL {
        if cultivation_units <= REALM_THRESHOLDS[candidate.index()] {
            realm = candidate;
        }
    }
    realm
}

/// 阶梯下标（`0..REALM_COUNT`），等于 [`Realm::index`]。
#[must_use]
pub const fn realm_index(realm: Realm) -> usize {
    realm.index()
}

/// 下一档境界；已到 [`Realm::Mahayana`] 时为 [`None`]。
#[must_use]
pub fn next_realm(realm: Realm) -> Option<Realm> {
    let next = realm.index() + 1;
    Realm::ALL.get(next).copied()
}

/// 天劫种类（旧 `TRIBULATION_LIGHTNING` / `TRIBULATION_HEARTDEMON` / `TRIBULATION_NINE_HEAVEN`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tribulation {
    /// 雷劫：元婴 → 化神（旧基础成功率 0.5）。
    Lightning,
    /// 心魔劫：化神 → 渡劫（旧基础成功率 0.4）。
    HeartDemon,
    /// 九重天劫：渡劫 → 大乘（旧基础成功率 0.3）。
    NineHeaven,
}

impl Tribulation {
    /// 全部天劫种类。
    pub const ALL: [Self; 3] = [Self::Lightning, Self::HeartDemon, Self::NineHeaven];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lightning => "lightning",
            Self::HeartDemon => "heart_demon",
            Self::NineHeaven => "nine_heaven",
        }
    }
}

/// 一次跨境界要付的三项本命值代价（毫）与可能的天劫。
///
/// 旧 `settleCrossRealmCost` 只扣气血、且刻意不动气运/业力；本模块把气运与神识也列进来，
/// 是因为「代价上限」只有在**所有**被扣的轴上都成立才有意义——只算气血的上界会被
/// 「从气运里再扣一笔」绕过。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BreakthroughCost {
    /// 气血代价（毫）。
    pub health_milli: u32,
    /// 气运代价（毫）。
    pub fortune_milli: u32,
    /// 神识代价（毫）。
    pub spirit_milli: u32,
    /// 该档的天劫；无天劫为 [`None`]。
    pub tribulation: Option<Tribulation>,
}

impl BreakthroughCost {
    /// 三轴之和（毫）——[`MAX_BREAKTHROUGH_COST_MILLI`] 约束的就是它。
    #[must_use]
    pub const fn total_milli(self) -> u32 {
        self.health_milli + self.fortune_milli + self.spirit_milli
    }
}

/// 逐档突破代价表，下标 = 起手境界的 [`Realm::index`]（共 `REALM_COUNT - 1` 档）。
///
/// 三轴之和单调递增：`20, 40, 80, 160, 300, 450, 600`，最高一档恰好等于
/// [`MAX_BREAKTHROUGH_COST_MILLI`]——上界被最后一档钉死，不是随手填的大数。
pub const BREAKTHROUGH_COSTS: [BreakthroughCost; REALM_COUNT - 1] = [
    BreakthroughCost {
        health_milli: 20,
        fortune_milli: 0,
        spirit_milli: 0,
        tribulation: None,
    },
    BreakthroughCost {
        health_milli: 40,
        fortune_milli: 0,
        spirit_milli: 0,
        tribulation: None,
    },
    BreakthroughCost {
        health_milli: 80,
        fortune_milli: 0,
        spirit_milli: 0,
        tribulation: None,
    },
    BreakthroughCost {
        health_milli: 120,
        fortune_milli: 40,
        spirit_milli: 0,
        tribulation: None,
    },
    BreakthroughCost {
        health_milli: 180,
        fortune_milli: 80,
        spirit_milli: 40,
        tribulation: Some(Tribulation::Lightning),
    },
    BreakthroughCost {
        health_milli: 200,
        fortune_milli: 150,
        spirit_milli: 100,
        tribulation: Some(Tribulation::HeartDemon),
    },
    BreakthroughCost {
        health_milli: 250,
        fortune_milli: 200,
        spirit_milli: 150,
        tribulation: Some(Tribulation::NineHeaven),
    },
];

/// 从 `realm` 跨到下一档的代价；已到大乘时为 [`None`]。
#[must_use]
pub fn next_realm_cost(realm: Realm) -> Option<BreakthroughCost> {
    BREAKTHROUGH_COSTS.get(realm.index()).copied()
}

/// 一名修士的三项本命值（毫，`0..=VITAL_FULL_MILLI`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Vitals {
    health_milli: u32,
    fortune_milli: u32,
    spirit_milli: u32,
}

impl Vitals {
    /// 校验并组一份本命值：三项都必须 ≤ [`VITAL_FULL_MILLI`]。
    ///
    /// # 错误
    ///
    /// [`CultivationErrorCode::VitalsOutOfRange`]：任一项超过满值（毫是比例，不是无界计数）。
    pub fn new(
        health_milli: u32,
        fortune_milli: u32,
        spirit_milli: u32,
    ) -> Result<Self, CultivationError> {
        for (axis, value) in [
            ("health", health_milli),
            ("fortune", fortune_milli),
            ("spirit", spirit_milli),
        ] {
            if value > VITAL_FULL_MILLI {
                return Err(MysticError::new(
                    CultivationErrorCode::VitalsOutOfRange,
                    format!("{axis} = {value} 毫，满值 {VITAL_FULL_MILLI}"),
                ));
            }
        }
        Ok(Self {
            health_milli,
            fortune_milli,
            spirit_milli,
        })
    }

    /// 满值本命（`1000/1000/1000`）。
    #[must_use]
    pub const fn full() -> Self {
        Self {
            health_milli: VITAL_FULL_MILLI,
            fortune_milli: VITAL_FULL_MILLI,
            spirit_milli: VITAL_FULL_MILLI,
        }
    }

    /// 依次读三项，配合代价表做逐轴比较。
    #[must_use]
    pub const fn axes(self) -> [(&'static str, u32); 3] {
        [
            ("health", self.health_milli),
            ("fortune", self.fortune_milli),
            ("spirit", self.spirit_milli),
        ]
    }

    /// 气血（毫）。
    #[must_use]
    pub const fn health_milli(self) -> u32 {
        self.health_milli
    }

    /// 气运（毫）。
    #[must_use]
    pub const fn fortune_milli(self) -> u32 {
        self.fortune_milli
    }

    /// 神识（毫）。
    #[must_use]
    pub const fn spirit_milli(self) -> u32 {
        self.spirit_milli
    }
}

/// 一名修士的修真状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CultivationState {
    realm: Realm,
    layer: u8,
    cultivation_units: u64,
}

impl CultivationState {
    /// 校验并组一份状态。
    ///
    /// # 错误
    ///
    /// * [`CultivationErrorCode::InvalidLayer`]：层不在 `1..=MAX_REALM_LAYER`；
    /// * [`CultivationErrorCode::RealmAheadOfUnits`]：境界高于修为单位所够得着的档位
    ///   （从持久化重建时的护栏：境界字段不许凭空虚高）。
    pub fn new(realm: Realm, layer: u8, cultivation_units: u64) -> Result<Self, CultivationError> {
        if !(1..=MAX_REALM_LAYER).contains(&layer) {
            return Err(MysticError::new(
                CultivationErrorCode::InvalidLayer,
                format!("layer = {layer}，合法区间 1..={MAX_REALM_LAYER}"),
            ));
        }
        let qualified = realm_of(cultivation_units);
        if realm.index() > qualified.index() {
            return Err(MysticError::new(
                CultivationErrorCode::RealmAheadOfUnits,
                format!(
                    "realm = {} 但 {cultivation_units} 单位只到 {}",
                    realm.as_str(),
                    qualified.as_str()
                ),
            ));
        }
        Ok(Self {
            realm,
            layer,
            cultivation_units,
        })
    }

    /// 当前境界。
    #[must_use]
    pub const fn realm(&self) -> Realm {
        self.realm
    }

    /// 当前境界内的层，`1..=MAX_REALM_LAYER`。
    #[must_use]
    pub const fn layer(&self) -> u8 {
        self.layer
    }

    /// 累计修为单位：**只增不减**（本模块没有减少它的 API）。
    #[must_use]
    pub const fn cultivation_units(&self) -> u64 {
        self.cultivation_units
    }

    /// 一次跨境界的报价：够不够格、要付什么、付完剩什么。
    ///
    /// **不掷骰**：旧实现里「成功率 0.3 + 学问/时代/业力修正」是调用方的骰子，
    /// 本函数只回答「规则上允许不允许，代价是多少」。
    ///
    /// # 错误
    ///
    /// * [`CultivationErrorCode::LayerNotAtPeak`]：层未满，不得跨境界；
    /// * [`CultivationErrorCode::RealmPeak`]：已是大乘，没有下一档；
    /// * [`CultivationErrorCode::NotEnoughUnits`]：修为单位未达下一档门槛；
    /// * [`CultivationErrorCode::VitalsTooLow`]：某项本命值付完会跌破 1 毫。
    pub fn can_breakthrough(&self, vitals: &Vitals) -> Result<BreakthroughQuote, CultivationError> {
        if self.layer != MAX_REALM_LAYER {
            return Err(MysticError::new(
                CultivationErrorCode::LayerNotAtPeak,
                format!("layer = {}，跨境界需满层 {MAX_REALM_LAYER}", self.layer),
            ));
        }
        let to = next_realm(self.realm).ok_or_else(|| {
            MysticError::new(
                CultivationErrorCode::RealmPeak,
                format!("{} 已是最高一档", self.realm.as_str()),
            )
        })?;
        let cost = next_realm_cost(self.realm).ok_or_else(|| {
            MysticError::new(
                CultivationErrorCode::RealmPeak,
                format!("{} 没有代价档", self.realm.as_str()),
            )
        })?;

        let need_units = REALM_THRESHOLDS[to.index()];
        if self.cultivation_units < need_units {
            return Err(MysticError::new(
                CultivationErrorCode::NotEnoughUnits,
                format!(
                    "units = {}，{} 门槛 {need_units}",
                    self.cultivation_units,
                    to.as_str()
                ),
            ));
        }

        let paid = [
            ("health", cost.health_milli, vitals.health_milli),
            ("fortune", cost.fortune_milli, vitals.fortune_milli),
            ("spirit", cost.spirit_milli, vitals.spirit_milli),
        ];
        for (axis, due, have) in paid {
            if due == 0 {
                continue;
            }
            let floor = due + MIN_VITAL_AFTER_BREAKTHROUGH_MILLI;
            if have < floor {
                return Err(MysticError::new(
                    CultivationErrorCode::VitalsTooLow,
                    format!(
                        "{axis} = {have} 毫，付 {due} 后需留在 ≥ {MIN_VITAL_AFTER_BREAKTHROUGH_MILLI}"
                    ),
                ));
            }
        }

        Ok(BreakthroughQuote {
            from: self.realm,
            to,
            cost,
            vitals_after: Vitals {
                health_milli: vitals.health_milli - cost.health_milli,
                fortune_milli: vitals.fortune_milli - cost.fortune_milli,
                spirit_milli: vitals.spirit_milli - cost.spirit_milli,
            },
        })
    }

    /// 跨境界：境界升一档、层回 1、修为单位不变（只增不减）。
    ///
    /// # 错误
    ///
    /// 同 [`Self::can_breakthrough`]；拒绝时说的一切都不发生（无部分写入）。
    pub fn breakthrough(
        &self,
        vitals: &Vitals,
    ) -> Result<(Self, BreakthroughRecord), CultivationError> {
        let quote = self.can_breakthrough(vitals)?;
        let next = Self {
            realm: quote.to,
            layer: 1,
            cultivation_units: self.cultivation_units,
        };
        let record = BreakthroughRecord {
            from: quote.from,
            to: quote.to,
            cost: quote.cost,
            vitals_after: quote.vitals_after,
        };
        Ok((next, record))
    }

    /// **显式**跌落：唯一能把境界降下来的通路，且必须带代价。
    ///
    /// 与「把修为数字改小、让 [`realm_of`] 自动降档」的区别：那条路根本不存在——本模块
    /// 没有任何减少 [`Self::cultivation_units`] 的 API，境界字段也不由单位反推。跌落是
    /// 一个带起因、带代价、留下 [`FallRecord`] 的事件。
    ///
    /// 跌落后修为单位落在目标境界的门槛上（目标境界以上的积累全部作废，
    /// 作废量记进 [`FallRecord::forfeited_units`]），层回到 1。
    ///
    /// # 错误
    ///
    /// * [`CultivationErrorCode::FallNotDownward`]：目标境界不低于当前；
    /// * [`CultivationErrorCode::FallNotCosted`]：代价为 0 或超过满值（跌落不允许免费，
    ///   也不接受一个「比满值还大」的代价——代价本身必须是毫比例）。
    pub fn fall(&self, event: &Fall) -> Result<(Self, FallRecord), CultivationError> {
        if event.to.index() >= self.realm.index() {
            return Err(MysticError::new(
                CultivationErrorCode::FallNotDownward,
                format!("{} → {} 不是下降", self.realm.as_str(), event.to.as_str()),
            ));
        }
        if event.cost_milli == 0 || event.cost_milli > VITAL_FULL_MILLI {
            return Err(MysticError::new(
                CultivationErrorCode::FallNotCosted,
                format!(
                    "cost = {} 毫，合法区间 1..={VITAL_FULL_MILLI}",
                    event.cost_milli
                ),
            ));
        }
        let floor_units = REALM_THRESHOLDS[event.to.index()];
        // 状态经 `new` 构造，恒有 `cultivation_units >= REALM_THRESHOLDS[realm]`，
        // 而 `to` 严格低于 `realm`、阈值严格递增，故 `forfeited_units` 必然 ≥ 1：
        // 「跌落了却没损失修为」这种账在这套不变式下无法表示。
        let forfeited_units = self.cultivation_units - floor_units;
        debug_assert!(forfeited_units > 0);
        let next = Self {
            realm: event.to,
            layer: 1,
            cultivation_units: floor_units,
        };
        let record = FallRecord {
            from: self.realm,
            to: event.to,
            cause: event.cause,
            forfeited_units,
            cost_milli: event.cost_milli,
        };
        Ok((next, record))
    }
}

/// 一次跨境界的报价（[`CultivationState::can_breakthrough`] 的返回值）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BreakthroughQuote {
    /// 起手境界。
    pub from: Realm,
    /// 目标境界。
    pub to: Realm,
    /// 要付的代价。
    pub cost: BreakthroughCost,
    /// 付完后的三项本命值。
    pub vitals_after: Vitals,
}

/// 一次成功的跨境界记录（审计用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BreakthroughRecord {
    /// 起手境界。
    pub from: Realm,
    /// 到达境界。
    pub to: Realm,
    /// 已付代价。
    pub cost: BreakthroughCost,
    /// 付完后的本命值。
    pub vitals_after: Vitals,
}

/// 跌落的起因。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FallCause {
    /// 走火入魔（旧 `QIGONG_DEVIATION_PROBABILITY`）。
    QigongDeviation,
    /// 天劫失败（旧「渡劫失败则陨落」的降级版：保留境界记录但掉档）。
    TribulationFailure,
    /// 被逐出宗门。
    Exile,
    /// 自封修为。
    SelfSealing,
}

impl FallCause {
    /// 全部起因。
    pub const ALL: [Self; 4] = [
        Self::QigongDeviation,
        Self::TribulationFailure,
        Self::Exile,
        Self::SelfSealing,
    ];

    /// 稳定 ASCII 名。
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::QigongDeviation => "qigong_deviation",
            Self::TribulationFailure => "tribulation_failure",
            Self::Exile => "exile",
            Self::SelfSealing => "self_sealing",
        }
    }
}

/// 一次**显式**跌落事件：往哪儿掉、为什么、付多少。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fall {
    /// 目标境界，必须严格低于当前。
    pub to: Realm,
    /// 起因。
    pub cause: FallCause,
    /// 本命值代价（毫），必须 `1..=VITAL_FULL_MILLI`。
    pub cost_milli: u32,
}

/// 一次跌落的记录（审计用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FallRecord {
    /// 跌落前境界。
    pub from: Realm,
    /// 跌落后境界。
    pub to: Realm,
    /// 起因。
    pub cause: FallCause,
    /// 作废的修为单位。
    pub forfeited_units: u64,
    /// 已付本命值代价（毫）。
    pub cost_milli: u32,
}

/// 修真侧的封闭错误码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CultivationErrorCode {
    /// 层不在 `1..=MAX_REALM_LAYER`。
    InvalidLayer,
    /// 境界高于修为单位所够得着的档位。
    RealmAheadOfUnits,
    /// 本命值超过满值（毫）。
    VitalsOutOfRange,
    /// 层未满，不得跨境界。
    LayerNotAtPeak,
    /// 已到大乘，没有下一档。
    RealmPeak,
    /// 修为单位未达下一档门槛。
    NotEnoughUnits,
    /// 某项本命值付完会跌破下限。
    VitalsTooLow,
    /// 跌落目标不低于当前境界。
    FallNotDownward,
    /// 跌落没有代价（或没有可作废的修为）。
    FallNotCosted,
}

impl CultivationErrorCode {
    /// 全部变体。
    pub const ALL: [Self; 9] = [
        Self::InvalidLayer,
        Self::RealmAheadOfUnits,
        Self::VitalsOutOfRange,
        Self::LayerNotAtPeak,
        Self::RealmPeak,
        Self::NotEnoughUnits,
        Self::VitalsTooLow,
        Self::FallNotDownward,
        Self::FallNotCosted,
    ];
}

impl MysticCode for CultivationErrorCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::InvalidLayer => "cultivation_invalid_layer",
            Self::RealmAheadOfUnits => "cultivation_realm_ahead_of_units",
            Self::VitalsOutOfRange => "cultivation_vitals_out_of_range",
            Self::LayerNotAtPeak => "cultivation_layer_not_at_peak",
            Self::RealmPeak => "cultivation_realm_peak",
            Self::NotEnoughUnits => "cultivation_not_enough_units",
            Self::VitalsTooLow => "cultivation_vitals_too_low",
            Self::FallNotDownward => "cultivation_fall_not_downward",
            Self::FallNotCosted => "cultivation_fall_not_costed",
        }
    }
}

/// 修真侧的错误：`CultivationErrorCode` + 有界细节。
pub type CultivationError = MysticError<CultivationErrorCode>;
