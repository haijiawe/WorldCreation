//! The economic constants of the nature-and-economy slice: what a good is worth, how a price
//! moves, what one harvest cycle yields and what a mouthful is worth.
//!
//! This module is *policy*, not state. [`crate::state`] owns the bytes; this file owns the
//! numbers those bytes are interpreted with. Keeping them apart is what lets the four systems
//! read as "apply [`harvest_grams`]" instead of each carrying its own private magic constant,
//! and it gives the parameter table in the job report one place to quote from.
//!
//! # Goods
//!
//! Two goods, one chain: raw [`GoodId::GRAIN`] is grown by
//! [`crate::systems::agriculture_system`], and [`GoodId::MEAL`] is milled out of grain by
//! [`crate::systems::production_system`]. Both are food; meal is worth more per gram both in
//! money and in hunger relief, which is what makes it worth milling instead of eating the
//! grain straight.
//!
//! | good | code | base | min | max | target stock | produced by |
//! |------|------|------|-----|-----|--------------|-------------|
//! | [`GoodId::GRAIN`] | `0` | 20 | 10 | 200 | 600 g | agriculture |
//! | [`GoodId::MEAL`] | `1` | 50 | 25 | 500 | 300 g | production |
//!
//! # Pricing
//!
//! A price is a function of the stock in front of it, never of history:
//!
//! ```text
//! target = clamp(base * target_stock / max(stock, 1), min, max)
//! ```
//!
//! The `max(stock, 1)` is the whole of the division-safety story: an empty ledger prices at
//! `base * target_stock`, which the `max` band edge then catches, so a famine quotes the cap
//! instead of dividing by zero. Everything is integer arithmetic in `i128` intermediate
//! precision; no `f64` ever touches a price.
//!
//! The target is then approached by at most [`MAX_PRICE_STEP_BP`] per update (see
//! [`step_price`]), so a market cannot teleport from famine to glut in one tick. The only
//! exception is the very first quote of a ledger, where there is no previous price to move
//! from.
//!
//! # Season
//!
//! The year is divided into four equal season quarters (see [`season_of`]); each quarter
//! multiplies the harvest by its entry in [`SEASON_YIELD_BP`]. Winter is deliberately harsh
//! (`250`), which is what gives the population curve its downward slope once a run is long
//! enough to leave spring.
//!
//! # Climate and ecology
//!
//! [`climate_factor_bp`] maps a region's `climate_code` (the `0..=14` table documented on
//! [`crate::state::CLIMATE_CODE_MAX`]) to a yield multiplier, and [`ecology_factor_bp`] turns
//! the standing producer biomass into a fertility multiplier. Climate is per region, ecology is
//! world-wide: species are not yet attributed to locations, so the ecology term can only say
//! "this world is fertile", not "this valley is".

use world_domain::{BasisPoints, Grams, Money};

use crate::state::{GoodId, Recipe, RecipeId};

/// Tax a fresh [`crate::state::Market`] levies on trade value: five percent.
///
/// Basis points of the value traded, not of the stock: a market with nothing sold collects
/// nothing. Chosen as a placeholder rate with an obvious real-world referent; the number is a
/// parameter of this slice, not a derived quantity.
pub const DEFAULT_TAX_BP: BasisPoints = BasisPoints::new(500);

/// Largest price move one update may make, in basis points of the previous price: ten percent.
pub const MAX_PRICE_STEP_BP: i32 = 1_000;

/// Full basis-point scale, as a plain integer for the arithmetic in this module.
const FULL_SCALE: i64 = 10_000;

/// Static description of one tradeable good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoodSpec {
    /// The persisted identity.
    pub id: GoodId,
    /// Stable code name, for reports and logs. Never parsed back.
    pub code: &'static str,
    /// 中文名，界面上直接显示。名字属于内容而不是代码，JOB-0094 起随规格表一起进二进制；
    /// JOB-0095 会把它搬进「世界目录」，让用户自定义的货也能有名字。
    pub name_zh: &'static str,
    /// 分类，给界面分组用：`raw` 原料 / `food` 食物 / `material` 材料 / `good` 成品。
    pub category: &'static str,
    /// 一个库存单位的价格，当账本正好停在 [`Self::target_stock`] 时。
    ///
    /// 单位是「钱」，跟着 [`Self::mass_kg_per_unit`] 走：食物的一个单位是一公斤，
    /// 所以这里是每公斤的价钱（JOB-0099）；木材的一个单位是五十公斤，所以是每料价钱。
    pub base: Money,
    /// Lowest price the band allows.
    pub min: Money,
    /// Highest price the band allows.
    pub max: Money,
    /// 正常供给下的库存，单位是库存单位（食物按公斤、木材按五十公斤一料）。
    ///
    /// 这是价格曲线的支点：库存高于它比 [`Self::base`] 便宜，低于它更贵。
    pub target_stock: Grams,
    /// 一个库存单位这个货能抵消多少饥饿，基点。
    ///
    /// `0` 表示不能吃（木材、矿石、工具）。[`relief_per_gram`] 直接读这个值，
    /// 所以「加一种新食物」只需要在表里填一个数，不必再改任何 match 分支。
    ///
    /// 食物的一单位是一公斤（JOB-0099），而这个数一百年前就写在表里、只是当时被叫作
    /// 「一克」：600 基点意味着「一公斤谷物抵消 600 基点饥饿」，而饥饿每 tick 涨 50 基点、
    /// 一天十二 tick，所以一天涨 600 基点——**一人一天正好一公斤粮**。单位改对之后，
    /// 这张表自己就通顺了。
    pub nutrition_bp: BasisPoints,
    /// 保质期，天；`0` 表示不腐坏。
    ///
    /// 腐烂按「每天掉 `10_000 / (perish_ticks * 12)` 基点」估算，见 [`perish_loss`]。
    pub perish_ticks: u32,
    /// 一个库存单位对应多少公斤真实质量；`0` 表示质量未知（不该出现，留作兜底）。
    ///
    /// 这个数不是装饰：它把「一个单位」钉成可核算的量。JOB-0098 用它把一座茅屋的
    /// 2.5 吨木料换算成 50 料木材、把伐木工一天 350 公斤钉成 7 料；JOB-0099 用它给食物
    /// 补上质量——**食物的一单位就是一公斤**，于是「每吨价」第一次对食物也有意义，
    /// 而在此之前食物是唯一一个质量未知、每吨价只能留 0 的品类。
    pub mass_kg_per_unit: u32,
}

impl GoodSpec {
    /// The price a ledger with `stock` grams should quote, before the per-update rate limit.
    #[must_use]
    pub fn target_price(&self, stock: Grams) -> Money {
        price_at(self.base, self.target_stock, self.min, self.max, stock)
    }

    /// Clamps `price` into this good's `[min, max]` band.
    #[must_use]
    pub fn clamp_price(&self, price: Money) -> Money {
        clamp_price_to(price, self.min, self.max)
    }
}

/// The price curve itself, shared by the compile-time table and the runtime catalogue.
///
/// Never divide by zero: an empty ledger is treated as one gram of stock, which then prices
/// far above `target_stock` and is caught by the band's `max`.
#[must_use]
pub fn price_at(base: Money, target_stock: Grams, min: Money, max: Money, stock: Grams) -> Money {
    let stock = i128::from(stock.get().max(1));
    let raw = i128::from(base.get()) * i128::from(target_stock.get()) / stock;
    let low = i128::from(min.get());
    let high = i128::from(max.get());
    Money::new(i64::try_from(raw.clamp(low, high)).unwrap_or(max.get()))
}

/// Clamps `price` into `[min, max]`.
#[must_use]
pub fn clamp_price_to(price: Money, min: Money, max: Money) -> Money {
    Money::new(price.get().clamp(min.get(), max.get()))
}

impl crate::state::GoodDef {
    /// The price a ledger with `stock` grams should quote, before the per-update rate limit.
    #[must_use]
    pub fn target_price(&self, stock: Grams) -> Money {
        price_at(self.base, self.target_stock, self.min, self.max, stock)
    }

    /// Clamps `price` into this good's `[min, max]` band.
    #[must_use]
    pub fn clamp_price(&self, price: Money) -> Money {
        clamp_price_to(price, self.min, self.max)
    }
}

/// 内置目录，懒建一次。
///
/// 系统运行时一律读 `state.material.catalog`；这个函数只服务那些手里没有世界状态的
/// 调用——单元测试、报表、以及「这个 code 在内置包里叫什么」这类问题。
#[must_use]
pub fn builtin_catalog() -> &'static crate::state::Catalog {
    static BUILTIN: std::sync::OnceLock<crate::state::Catalog> = std::sync::OnceLock::new();
    BUILTIN.get_or_init(crate::state::Catalog::builtin)
}

/// Every built-in good, in ascending [`GoodId`] order (JOB-0094: 2 → 26；JOB-0098: → 28，加了黏土与秆草).
///
/// 价格带一律派生：`min = base / 2`、`max = base * 10`，所以表里只写基准价与目标库存，
/// 上下限不会与基准价走散。目标库存 `target_stock` 是价格曲线的支点：库存正好这么多时
/// 报价等于基准价，多了便宜、少了贵。
///
/// 新增的 24 种货在 JOB-0094 里只有「数据」：它们没有生产者（牛、羊、矿、林要等
/// JOB-0096/0097/0098 才落地），所以既不会进任何市场的账本，也不会改变任何读数。
///
/// # 单位（JOB-0099）
///
/// 每一行的数量单位由 [`GoodSpec::mass_kg_per_unit`] 定义：食物是一公斤，木材与石料是
/// 五十公斤一料，铁是十公斤一件。价格是「一个库存单位的钱」，所以食物的价目是每公斤价、
/// 建材的价目是每料价——把它们折成每吨价才能横向比（`GoodDefRow::base_price_per_tonne`）。
///
/// 食物那一栏原先标成「克」，而饥饿模型早就是按公斤在走：一人一天吃一公斤粮、
/// 消耗六十钱。改的只是标签与价钱，`nutrition_bp` 与库存阈值一个数都没动，
/// 所以人口曲线不动、钱流按新价重算。
pub const GOODS: [GoodSpec; 28] = [
    GoodSpec {
        id: GoodId::GRAIN,
        code: "grain",
        name_zh: "谷物",
        category: "raw",
        base: Money::new(6),
        min: Money::new(3),
        max: Money::new(60),
        target_stock: Grams::new(600),
        nutrition_bp: BasisPoints::new(600),
        perish_ticks: 0,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::MEAL,
        code: "meal",
        name_zh: "口粮",
        category: "food",
        base: Money::new(12),
        min: Money::new(6),
        max: Money::new(120),
        target_stock: Grams::new(300),
        nutrition_bp: BasisPoints::new(1000),
        perish_ticks: 0,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::BREAD,
        code: "bread",
        name_zh: "馒头",
        category: "food",
        base: Money::new(18),
        min: Money::new(9),
        max: Money::new(180),
        target_stock: Grams::new(2700),
        nutrition_bp: BasisPoints::new(1200),
        perish_ticks: 24,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::NOODLES,
        code: "noodles",
        name_zh: "面条",
        category: "food",
        base: Money::new(16),
        min: Money::new(8),
        max: Money::new(160),
        target_stock: Grams::new(2550),
        nutrition_bp: BasisPoints::new(1150),
        perish_ticks: 24,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::PORK,
        code: "pork",
        name_zh: "猪肉",
        category: "food",
        base: Money::new(60),
        min: Money::new(30),
        max: Money::new(600),
        target_stock: Grams::new(7800),
        nutrition_bp: BasisPoints::new(2500),
        perish_ticks: 12,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::BEEF,
        code: "beef",
        name_zh: "牛肉",
        category: "food",
        base: Money::new(90),
        min: Money::new(45),
        max: Money::new(900),
        target_stock: Grams::new(9000),
        nutrition_bp: BasisPoints::new(2400),
        perish_ticks: 12,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::MUTTON,
        code: "mutton",
        name_zh: "羊肉",
        category: "food",
        base: Money::new(70),
        min: Money::new(35),
        max: Money::new(700),
        target_stock: Grams::new(7200),
        nutrition_bp: BasisPoints::new(2300),
        perish_ticks: 12,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::POULTRY,
        code: "poultry",
        name_zh: "禽肉",
        category: "food",
        base: Money::new(40),
        min: Money::new(20),
        max: Money::new(400),
        target_stock: Grams::new(6000),
        nutrition_bp: BasisPoints::new(2000),
        perish_ticks: 12,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::MILK,
        code: "milk",
        name_zh: "奶",
        category: "food",
        base: Money::new(12),
        min: Money::new(6),
        max: Money::new(120),
        target_stock: Grams::new(1800),
        nutrition_bp: BasisPoints::new(800),
        perish_ticks: 6,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::EGG,
        code: "egg",
        name_zh: "蛋",
        category: "food",
        base: Money::new(24),
        min: Money::new(12),
        max: Money::new(240),
        target_stock: Grams::new(3600),
        nutrition_bp: BasisPoints::new(2000),
        perish_ticks: 48,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::WOOL,
        code: "wool",
        name_zh: "羊毛",
        category: "material",
        base: Money::new(180),
        min: Money::new(90),
        max: Money::new(1800),
        target_stock: Grams::new(5400),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 5,
    },
    GoodSpec {
        id: GoodId::HIDE,
        code: "hide",
        name_zh: "皮",
        category: "material",
        base: Money::new(150),
        min: Money::new(75),
        max: Money::new(1500),
        target_stock: Grams::new(4500),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 5,
    },
    GoodSpec {
        id: GoodId::CLOTH,
        code: "cloth",
        name_zh: "布",
        category: "good",
        base: Money::new(420),
        min: Money::new(210),
        max: Money::new(4200),
        target_stock: Grams::new(12600),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 5,
    },
    GoodSpec {
        id: GoodId::CLOTHES,
        code: "clothes",
        name_zh: "衣物",
        category: "good",
        base: Money::new(900),
        min: Money::new(450),
        max: Money::new(9000),
        target_stock: Grams::new(27000),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 2,
    },
    GoodSpec {
        id: GoodId::TIMBER,
        code: "timber",
        name_zh: "木材",
        category: "raw",
        base: Money::new(30),
        min: Money::new(15),
        max: Money::new(300),
        target_stock: Grams::new(900),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 50,
    },
    GoodSpec {
        id: GoodId::STONE,
        code: "stone",
        name_zh: "石料",
        category: "raw",
        base: Money::new(35),
        min: Money::new(17),
        max: Money::new(350),
        target_stock: Grams::new(1050),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 50,
    },
    GoodSpec {
        id: GoodId::ORE,
        code: "ore",
        name_zh: "矿石",
        category: "raw",
        base: Money::new(45),
        min: Money::new(22),
        max: Money::new(450),
        target_stock: Grams::new(1350),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 50,
    },
    GoodSpec {
        id: GoodId::IRON,
        code: "iron",
        name_zh: "铁",
        category: "material",
        base: Money::new(140),
        min: Money::new(70),
        max: Money::new(1400),
        target_stock: Grams::new(4200),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 10,
    },
    GoodSpec {
        id: GoodId::TOOLS,
        code: "tools",
        name_zh: "工具",
        category: "good",
        base: Money::new(300),
        min: Money::new(150),
        max: Money::new(3000),
        target_stock: Grams::new(9000),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 5,
    },
    GoodSpec {
        id: GoodId::FURNITURE,
        code: "furniture",
        name_zh: "家具",
        category: "good",
        base: Money::new(500),
        min: Money::new(250),
        max: Money::new(5000),
        target_stock: Grams::new(15000),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 40,
    },
    GoodSpec {
        id: GoodId::VEGETABLES,
        code: "vegetables",
        name_zh: "蔬菜",
        category: "food",
        base: Money::new(8),
        min: Money::new(4),
        max: Money::new(80),
        target_stock: Grams::new(1200),
        nutrition_bp: BasisPoints::new(700),
        perish_ticks: 18,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::FRUIT,
        code: "fruit",
        name_zh: "水果",
        category: "food",
        base: Money::new(9),
        min: Money::new(4),
        max: Money::new(90),
        target_stock: Grams::new(1350),
        nutrition_bp: BasisPoints::new(600),
        perish_ticks: 18,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::FISH,
        code: "fish",
        name_zh: "鱼",
        category: "food",
        base: Money::new(20),
        min: Money::new(10),
        max: Money::new(200),
        target_stock: Grams::new(2100),
        nutrition_bp: BasisPoints::new(900),
        perish_ticks: 8,
        mass_kg_per_unit: 1,
    },
    GoodSpec {
        id: GoodId::SALT,
        code: "salt",
        name_zh: "盐",
        category: "material",
        base: Money::new(55),
        min: Money::new(27),
        max: Money::new(550),
        target_stock: Grams::new(1650),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 25,
    },
    GoodSpec {
        id: GoodId::COAL,
        code: "coal",
        name_zh: "煤",
        category: "material",
        base: Money::new(40),
        min: Money::new(20),
        max: Money::new(400),
        target_stock: Grams::new(1200),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 50,
    },
    GoodSpec {
        id: GoodId::CHARCOAL,
        code: "charcoal",
        name_zh: "木炭",
        category: "material",
        base: Money::new(60),
        min: Money::new(30),
        max: Money::new(600),
        target_stock: Grams::new(1800),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 20,
    },
    GoodSpec {
        id: GoodId::CLAY,
        code: "clay",
        name_zh: "黏土",
        category: "raw",
        base: Money::new(18),
        min: Money::new(9),
        max: Money::new(180),
        target_stock: Grams::new(900),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 50,
    },
    GoodSpec {
        id: GoodId::THATCH,
        code: "thatch",
        name_zh: "秆草",
        category: "raw",
        base: Money::new(12),
        min: Money::new(6),
        max: Money::new(120),
        target_stock: Grams::new(600),
        nutrition_bp: BasisPoints::new(0),
        perish_ticks: 0,
        mass_kg_per_unit: 25,
    },
];

/// Returns the specification of `good`, or `None` for a code this slice does not define.
#[must_use]
pub fn spec(good: GoodId) -> Option<&'static GoodSpec> {
    GOODS.iter().find(|spec| spec.id == good)
}

/// The price `good` quotes at `stock` grams right now, rate limit applied.
///
/// `previous` is the ledger's current price. A non-positive previous price means "never quoted",
/// and is replaced by the target outright: there is nothing to move ten percent away from.
#[must_use]
pub fn next_price(good: GoodId, previous: Money, stock: Grams) -> Money {
    next_price_in(builtin_catalog(), good, previous, stock)
}

/// 同 [`next_price`]，但价格带与支点库存从**这一世界的目录**读。
///
/// 目录里没有这条货时原价返回：一个没有定义的货不能凭空得到一个价格。
#[must_use]
pub fn next_price_in(
    catalog: &crate::state::Catalog,
    good: GoodId,
    previous: Money,
    stock: Grams,
) -> Money {
    let Some(def) = catalog.good(good) else {
        return previous;
    };
    let target = def.target_price(stock);
    if previous.get() <= 0 {
        return def.clamp_price(target);
    }
    def.clamp_price(step_price(previous, target))
}

/// Moves `previous` towards `target` by at most [`MAX_PRICE_STEP_BP`].
///
/// Integer minor units cannot express ten percent of a price below ten units, so the step is
/// allowed a floor of one unit: the bound is exact for prices of ten units and above, and
/// coarser below that. This is a property of the unit, not a loosening of the rule — a price of
/// `1` whose ten percent is `0` could otherwise only ever stay where it is.
#[must_use]
pub fn step_price(previous: Money, target: Money) -> Money {
    let prev = i128::from(previous.get());
    let step = (prev.abs() * i128::from(MAX_PRICE_STEP_BP) / i128::from(FULL_SCALE)).max(1);
    let low = prev - step;
    let high = prev + step;
    let target = i128::from(target.get());
    Money::new(i64::try_from(target.clamp(low, high)).unwrap_or(previous.get()))
}

/// The tax owed on `value` traded at `tax_bp` basis points.
///
/// Rounds **down**: a fraction of a minor unit is not collected at all, so the treasury can
/// never hold money that no one paid.
#[must_use]
pub fn tax_on(value: Money, tax_bp: BasisPoints) -> Money {
    let value = i128::from(value.get().max(0));
    let rate = i128::from(tax_bp.get().max(0));
    Money::new(i64::try_from(value * rate / i128::from(FULL_SCALE)).unwrap_or(0))
}

/// Number of seasons in a year.
pub const SEASON_COUNT: usize = 4;

/// Stable season names, indexed by [`season_of`].
pub const SEASON_NAMES: [&str; SEASON_COUNT] = ["spring", "summer", "autumn", "winter"];

/// Harvest multiplier per season, in basis points: spring, summer, autumn, winter.
///
/// The yearly mean is `9_375` basis points (0.9375), i.e. a location yields slightly less than
/// its nominal capacity over a whole year. Winter is the pinch point; the values are a
/// parameter table, listed in the job report.
pub const SEASON_YIELD_BP: [i32; SEASON_COUNT] = [9_000, 12_000, 14_000, 2_500];

/// The season of `day_of_year`, as an index into [`SEASON_YIELD_BP`].
///
/// The year is split into four equal quarters counted from day zero, which is spring. A
/// `days_per_year` of zero is treated as one day rather than dividing by zero.
#[must_use]
pub fn season_of(day_of_year: u16, days_per_year: u16) -> usize {
    let days = u32::from(days_per_year.max(1));
    let day = u32::from(day_of_year) % days;
    let season = day * u32::try_from(SEASON_COUNT).unwrap_or(1) / days;
    usize::try_from(season).unwrap_or(0).min(SEASON_COUNT - 1)
}

/// The harvest multiplier of `day_of_year`, in basis points.
#[must_use]
pub fn season_factor_bp(day_of_year: u16, days_per_year: u16) -> i32 {
    SEASON_YIELD_BP[season_of(day_of_year, days_per_year)]
}

/// Yield multiplier per climate code, in basis points, indexed by
/// [`crate::state::Region::climate_code`].
///
/// The codes are the frozen biosphere order documented on [`crate::state::CLIMATE_CODE_MAX`]:
/// tropical rainforest through ice cap, then highland.
pub const CLIMATE_YIELD_BP: [i32; 15] = [
    13_000, // 0  tropical_rainforest
    12_000, // 1  tropical_monsoon
    10_000, // 2  tropical_savanna
    2_000,  // 3  desert_hot
    1_500,  // 4  desert_cold
    6_000,  // 5  steppe
    9_000,  // 6  mediterranean
    11_000, // 7  humid_subtropical
    10_000, // 8  oceanic
    9_000,  // 9  continental_humid
    5_000,  // 10 continental_dry
    3_500,  // 11 subarctic
    1_500,  // 12 tundra
    0,      // 13 ice_cap
    5_000,  // 14 highland
];

/// Yield of a climate code the table does not name.
pub const UNKNOWN_CLIMATE_YIELD_BP: i32 = 5_000;

/// The harvest multiplier of `climate_code`, in basis points.
///
/// An unknown code is not an error: the content layer may add climates without a kernel
/// migration, so anything outside the table yields [`UNKNOWN_CLIMATE_YIELD_BP`].
#[must_use]
pub fn climate_factor_bp(climate_code: u8) -> i32 {
    CLIMATE_YIELD_BP
        .get(usize::from(climate_code))
        .copied()
        .unwrap_or(UNKNOWN_CLIMATE_YIELD_BP)
}

/// Producer biomass per species at which ecology neither helps nor hurts, in grams.
pub const ECOLOGY_REFERENCE_PER_SPECIES: Grams = Grams::new(500);

/// Floor of the ecology multiplier, in basis points: half of neutral.
pub const ECOLOGY_FACTOR_MIN_BP: i32 = 5_000;

/// Ceiling of the ecology multiplier, in basis points: one and a half times neutral.
pub const ECOLOGY_FACTOR_MAX_BP: i32 = 15_000;

/// The fertility multiplier from standing producer biomass, in basis points.
///
/// `producer_biomass` is the summed [`crate::state::Ecology::biomass`] of the species whose
/// `trophic_code` is `0` (producers), divided by how many such species there are and compared
/// to [`ECOLOGY_REFERENCE_PER_SPECIES`]. A world with no producers is at the floor, not at
/// zero: the harvest is climate- and season-driven, and the absence of recorded biomass is an
/// absence of *evidence*, not of plants.
#[must_use]
pub fn ecology_factor_bp(producer_biomass: Grams, producer_species: u32) -> i32 {
    if producer_species == 0 {
        return ECOLOGY_FACTOR_MIN_BP;
    }
    let per_species = producer_biomass.get().max(0) / i64::from(producer_species);
    let ratio = per_species.saturating_mul(FULL_SCALE) / ECOLOGY_REFERENCE_PER_SPECIES.get().max(1);
    let clamped = ratio.clamp(
        i64::from(ECOLOGY_FACTOR_MIN_BP),
        i64::from(ECOLOGY_FACTOR_MAX_BP),
    );
    i32::try_from(clamped).unwrap_or(ECOLOGY_FACTOR_MIN_BP)
}

/// Fraction of a location's food capacity grown in one harvest cycle: one quarter.
///
/// [`crate::state::Location::food_capacity`] is a *standing* capacity in stock units, so a yield rate
/// has to be derived from it. A quarter per cycle is the parameter this slice picked; it is
/// quoted in the job report along with the resulting grams per day.
pub const HARVEST_CAPACITY_DIVISOR: i64 = 4;

/// Stock units of grain one harvest cycle of a location yields.
///
/// `capacity` is [`crate::state::Location::food_capacity`]; the three multipliers are the
/// climate, season and ecology factors. All arithmetic is integer, computed in `i128` so a
/// large capacity times three multipliers cannot overflow, and the result is non-negative
/// (a zero climate multiplier, e.g. ice cap, grows nothing).
#[must_use]
pub fn harvest_grams(capacity: Grams, climate_bp: i32, season_bp: i32, ecology_bp: i32) -> Grams {
    let base = i128::from(capacity.get().max(0)) / i128::from(HARVEST_CAPACITY_DIVISOR);
    let scaled = base
        * i128::from(climate_bp.max(0))
        * i128::from(season_bp.max(0))
        * i128::from(ecology_bp.max(0))
        / i128::from(FULL_SCALE)
        / i128::from(FULL_SCALE)
        / i128::from(FULL_SCALE);
    Grams::new(i64::try_from(scaled).unwrap_or(i64::MAX))
}

/// 一公斤口粮能抵消多少饥饿，基点（JOB-0099 起食物的一单位就是一公斤）。
///
/// 一公斤口粮抵消 1000 基点，够二十个 tick 的饥饿涨幅——不到两天。
pub const MEAL_RELIEF_PER_GRAM: BasisPoints = BasisPoints::new(1_000);

/// 一公斤生谷物能抵消多少饥饿，基点。
///
/// 比口粮低，差额正是磨面的回报：十公斤谷物磨成七公斤口粮，得到 7000 基点，
/// 而生吃十公斤谷物只有 6000 基点。
pub const GRAIN_RELIEF_PER_GRAM: BasisPoints = BasisPoints::new(600);

/// Hunger at which a being starts looking for food: twenty percent.
///
/// Beings do not nibble continuously; they wait until they are hungry enough to bother, which
/// keeps the ledger from being touched by every being every tick.
pub const EAT_THRESHOLD: BasisPoints = BasisPoints::new(2_000);

/// Hunger a being eats down to, in basis points: it stops when comfortably fed.
pub const SATIATED: BasisPoints = BasisPoints::new(500);

/// 一个 tick 里一个人最多吃掉多少个库存单位（食物按公斤，即一公斤）。
///
/// 这是安全阀不是饭量：真实的饭量由 [`SATIATED`] 决定——吃到舒服就停，
/// 只有极端饥饿才会碰到这个上限。
///
/// # 1:1 重标（R9）
///
/// 现实里一个成年人一次正餐的主食约 **500 克**，一人一天主粮 0.5–1 公斤。本仓的库存单位是
/// **整公斤**（[`crate::economy::GoodSpec::mass_kg_per_unit`] 对食物为 1），一个 tick 是
/// 一天的 1/24，所以 500 克既不能写成 0.5 单位、也不能向下取整成 0——取 0 会让「吃不下」
/// 变成「永远不能吃」，那是行为错误而不是重标。因此上界取**整一公斤**：它是能表示的最小
/// 非零上界，仍然是一顿正餐的量级。
///
/// 原值 5（五公斤/tick）等于一天最多吃 120 公斤，比现实高两个数量级，属模型自洽值，本次收紧。
pub const MAX_EAT_GRAMS: Grams = Grams::new(1);

/// 一个库存单位的 `good` 能抵消多少饥饿，基点（名字里的 gram 是历史称呼，食物的一单位是公斤）。
#[must_use]
pub fn relief_per_gram(good: GoodId) -> BasisPoints {
    relief_in(builtin_catalog(), good)
}

/// 同 [`relief_per_gram`]，营养值从这一世界的目录读（JOB-0095）。
#[must_use]
pub fn relief_in(catalog: &crate::state::Catalog, good: GoodId) -> BasisPoints {
    catalog
        .good(good)
        .map_or(BasisPoints::ZERO, |def| def.nutrition_bp)
}

/// 一个库存单位的 `good` 每个 tick 的腐坏比例，基点；`0` 表示不腐坏。
///
/// 保质期按「天」给（`perish_ticks`），一个游戏日十二个 tick。比例取
/// `10_000 / (perish_ticks × 12)`，保证保质期正好走完时库存按指数衰减到约三分之一——
/// 再精确就不是模拟而是账本了。
#[must_use]
pub fn perish_bp_per_tick(good: GoodId) -> i64 {
    perish_bp_in(builtin_catalog(), good)
}

/// 同 [`perish_bp_per_tick`]，保质期从这一世界的目录读（JOB-0095）。
#[must_use]
pub fn perish_bp_in(catalog: &crate::state::Catalog, good: GoodId) -> i64 {
    let Some(def) = catalog.good(good) else {
        return 0;
    };
    if def.perish_ticks == 0 {
        return 0;
    }
    let life = i64::from(def.perish_ticks).saturating_mul(12);
    if life <= 0 {
        return 0;
    }
    (FULL_SCALE / life).clamp(1, FULL_SCALE)
}

/// 一条账本这一 tick 因腐坏要掉的克数，向下取整。
///
/// 只在 `stock > 0` 时有意义；不满一克的损耗会一直攒着，直到够一克才落地，所以
/// 「一克小货永远不会烂」不会发生。
#[must_use]
pub fn perish_loss(good: GoodId, stock: Grams) -> Grams {
    perish_loss_in(builtin_catalog(), good, stock)
}

/// 同 [`perish_loss`]，保质期从这一世界的目录读（JOB-0095）。
#[must_use]
pub fn perish_loss_in(catalog: &crate::state::Catalog, good: GoodId, stock: Grams) -> Grams {
    let bp = perish_bp_in(catalog, good);
    if bp <= 0 || stock <= Grams::ZERO {
        return Grams::ZERO;
    }
    let lost = i128::from(stock.get()) * i128::from(bp) / i128::from(FULL_SCALE);
    Grams::new(i64::try_from(lost).unwrap_or(i64::MAX))
}

/// 可食用的内置货，按「每克营养降序、同营养按 id 升序」排好。
///
/// [`crate::systems::consumption_system`] 按这个顺序在账本里找能吃的东西，所以：
/// 更顶饱的先吃、顺序是确定的（同一个世界每次跑都一样），而且加一种新食物只需要改表。
#[must_use]
pub fn edible_preference() -> Vec<GoodId> {
    edible_preference_in(builtin_catalog())
}

/// 同 [`edible_preference`]，可食清单从这一世界的目录读（JOB-0095）。
#[must_use]
pub fn edible_preference_in(catalog: &crate::state::Catalog) -> Vec<GoodId> {
    let mut edible: Vec<&crate::state::GoodDef> = catalog
        .goods
        .iter()
        .filter(|def| def.nutrition_bp > BasisPoints::ZERO)
        .collect();
    edible.sort_by(|left, right| {
        right
            .nutrition_bp
            .cmp(&left.nutrition_bp)
            .then_with(|| left.id.cmp(&right.id))
    });
    edible.into_iter().map(|def| def.id).collect()
}

/// 多少个库存单位（食物按公斤）的 `good` 能把 `hunger` 吃到 [`SATIATED`]。
///
/// 已经在 [`SATIATED`] 或以下时返回 [`Grams::ZERO`]，且永远不超过 [`MAX_EAT_GRAMS`]。
/// 每个单位的营养是常数，所以除法足够精确：
/// the caller rounds up, because a being that stops half a gram short is still hungry.
///
/// 这里用**默认规则**（JOB-0114）；世界自己的规则走 [`grams_to_satiate_in`]。
#[must_use]
pub fn grams_to_satiate(good: GoodId, hunger: BasisPoints) -> Grams {
    grams_to_satiate_in(
        builtin_catalog(),
        good,
        hunger,
        &crate::rules::WorldRules::default(),
    )
}

/// 同 [`grams_to_satiate`]，营养值从这一世界的目录读（JOB-0095），饱足线与单次上限从
/// 这一世界的规则读（JOB-0114）。
#[must_use]
pub fn grams_to_satiate_in(
    catalog: &crate::state::Catalog,
    good: GoodId,
    hunger: BasisPoints,
    rules: &crate::rules::WorldRules,
) -> Grams {
    let deficit = hunger.get().saturating_sub(rules.satiation_bp.get()).max(0);
    let relief = relief_in(catalog, good).get().max(1);
    let grams = (i64::from(deficit) + i64::from(relief) - 1) / i64::from(relief);
    Grams::new(grams.clamp(0, rules.max_eat_grams.get()))
}

/// The built-in recipe table (JOB-0094: 1 → 9 goods-to-goods chains; 16 recipes were planned).
///
/// # 为什么是 9 条而不是 16 条
///
/// 契约里列的 16 条工艺里有 7 条（屠宰猪/牛/羊/家禽、挤奶、剪毛、捕鱼）的**投入不是货**，
/// 而是一头活畜、一处渔场。[`Recipe`] 的投入是 `(GoodId, Grams)`、产出是**一种**货，
/// 既不能表达“一头牛”，也表达不了“屠宰牛同时出牛肉和牛皮”这种多产出。那七条属于
/// JOB-0097 的畜牧系统（`husbandry_system`）与水域规则，不是货物配方。所以
/// [`RecipeId`] 里预留的 `SLAUGHTER_*`/`MILKING`/`SHEARING`/`FISHING` 七个号在这里
/// **不出现**，等它们的生产者一起落地。
///
/// # 除磨面以外全是惰性的
///
/// 其余八条链的投入在 JOB-0094 时还没有生产者（木材、矿石、煤、羊毛、皮、奶、蛋都要等
/// 地块/牧场/矿业），所以 [`crate::systems::production_system`] 每条都尝试、每条都因缺料
/// 而跳过。这不是死数据：它们定义了“一旦有人挖矿、养羊，世界会怎样转化这些材料”。
///
/// `labour` 是一批占几个工，`per_ticks` 是一批要几 tick；生产系统每十二 tick 跑一轮。
#[must_use]
pub fn default_recipes() -> Vec<Recipe> {
    vec![
        Recipe {
            id: RecipeId::MILLING,
            inputs: vec![(GoodId::GRAIN, Grams::new(10))],
            output: (GoodId::MEAL, Grams::new(7)),
            labour: 2,
            per_ticks: 1,
        },
        Recipe {
            id: RecipeId::BAKING,
            inputs: vec![(GoodId::MEAL, Grams::new(8)), (GoodId::MILK, Grams::new(2))],
            output: (GoodId::BREAD, Grams::new(6)),
            labour: 2,
            per_ticks: 1,
        },
        Recipe {
            id: RecipeId::NOODLE_MAKING,
            inputs: vec![(GoodId::MEAL, Grams::new(8)), (GoodId::EGG, Grams::new(1))],
            output: (GoodId::NOODLES, Grams::new(6)),
            labour: 2,
            per_ticks: 1,
        },
        Recipe {
            id: RecipeId::WEAVING,
            inputs: vec![(GoodId::WOOL, Grams::new(6))],
            output: (GoodId::CLOTH, Grams::new(4)),
            labour: 2,
            per_ticks: 2,
        },
        Recipe {
            id: RecipeId::TAILORING,
            inputs: vec![(GoodId::CLOTH, Grams::new(4))],
            output: (GoodId::CLOTHES, Grams::new(3)),
            labour: 3,
            per_ticks: 3,
        },
        Recipe {
            id: RecipeId::SMELTING,
            inputs: vec![
                (GoodId::ORE, Grams::new(10)),
                (GoodId::CHARCOAL, Grams::new(4)),
            ],
            output: (GoodId::IRON, Grams::new(5)),
            labour: 3,
            per_ticks: 2,
        },
        Recipe {
            id: RecipeId::BLACKSMITHING,
            inputs: vec![
                (GoodId::IRON, Grams::new(5)),
                (GoodId::CHARCOAL, Grams::new(2)),
            ],
            output: (GoodId::TOOLS, Grams::new(3)),
            labour: 3,
            per_ticks: 2,
        },
        Recipe {
            id: RecipeId::CARPENTRY,
            inputs: vec![(GoodId::TIMBER, Grams::new(12))],
            output: (GoodId::FURNITURE, Grams::new(2)),
            labour: 3,
            per_ticks: 3,
        },
        Recipe {
            id: RecipeId::CHARCOAL_BURNING,
            inputs: vec![(GoodId::TIMBER, Grams::new(6))],
            output: (GoodId::CHARCOAL, Grams::new(3)),
            labour: 1,
            per_ticks: 2,
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_good_has_a_spec_and_the_band_contains_the_base() {
        for code in 0..GoodId::COUNT {
            let good = GoodId::new(code);
            let spec = spec(good).expect("every defined good has a spec");
            assert_eq!(spec.id, good);
            assert!(spec.min <= spec.base && spec.base <= spec.max);
            assert!(spec.min > Money::ZERO);
            assert!(spec.target_stock > Grams::ZERO);
        }
        assert!(spec(GoodId::new(GoodId::COUNT)).is_none());
    }

    #[test]
    fn at_target_stock_a_good_quotes_its_base_price() {
        let spec = spec(GoodId::GRAIN).expect("grain");
        assert_eq!(spec.target_price(spec.target_stock), spec.base);
    }

    #[test]
    fn scarcity_dear_thens_and_glut_cheapens() {
        let spec = spec(GoodId::GRAIN).expect("grain");
        let half = spec.target_price(Grams::new(spec.target_stock.get() / 2));
        let double = spec.target_price(Grams::new(spec.target_stock.get() * 2));
        assert!(half > spec.base, "half the target stock must be dearer");
        assert!(double < spec.base, "twice the target stock must be cheaper");
        assert_eq!(double, spec.min, "the glut is stopped by the floor");
    }

    #[test]
    fn an_empty_ledger_quotes_the_ceiling_instead_of_dividing_by_zero() {
        for good in [GoodId::GRAIN, GoodId::MEAL] {
            let spec = spec(good).expect("spec");
            assert_eq!(spec.target_price(Grams::ZERO), spec.max);
            assert_eq!(spec.target_price(Grams::new(-5)), spec.max);
        }
    }

    #[test]
    fn a_fresh_ledger_takes_the_target_price_outright() {
        // No previous price means nothing to limit: a market must not spend twenty ticks
        // walking from zero to its first honest quote.
        let spec = spec(GoodId::GRAIN).expect("grain");
        let price = next_price(GoodId::GRAIN, Money::ZERO, spec.target_stock);
        assert_eq!(price, spec.base);
    }

    #[test]
    fn the_catalogue_covers_every_builtin_code_in_order() {
        assert_eq!(GOODS.len(), usize::from(GoodId::COUNT));
        for (index, entry) in GOODS.iter().enumerate() {
            assert_eq!(
                entry.id.code(),
                u16::try_from(index).expect("index fits"),
                "the table is in ascending code order"
            );
            assert!(entry.id.is_builtin());
            assert!(!entry.name_zh.is_empty(), "{} has no name", entry.code);
            assert!(entry.min <= entry.base && entry.base <= entry.max);
            assert!(entry.min > Money::ZERO);
            assert!(entry.target_stock > Grams::ZERO);
            assert_eq!(super::spec(entry.id).expect("spec finds itself"), entry);
        }
        assert!(
            super::spec(GoodId::new(GoodId::COUNT)).is_none(),
            "COUNT itself is not a good"
        );
    }

    #[test]
    fn every_food_is_edible_and_nothing_else_is() {
        for spec in &GOODS {
            let edible = spec.nutrition_bp > BasisPoints::ZERO;
            // 每种标成 food 的货都必须能吃；反过来不成立（谷物是 raw，但生吃也有营养）。
            if spec.category == "food" {
                assert!(edible, "{} is food but has no nutrition", spec.code);
            }
            assert_eq!(relief_per_gram(spec.id), spec.nutrition_bp);
        }
        // 旧的具名常量仍然是这两个数，否则历史上写下的读数就失去参照。
        assert_eq!(relief_per_gram(GoodId::GRAIN), GRAIN_RELIEF_PER_GRAM);
        assert_eq!(relief_per_gram(GoodId::MEAL), MEAL_RELIEF_PER_GRAM);
        assert_eq!(relief_per_gram(GoodId::TIMBER), BasisPoints::ZERO);
    }

    #[test]
    fn the_preference_is_dense_first_and_deterministic() {
        let order = edible_preference();
        assert!(order.len() >= 10, "most of the table is food");
        assert_eq!(
            order.first().copied(),
            Some(GoodId::PORK),
            "pork is densest"
        );
        assert_eq!(
            order.last().copied(),
            Some(GoodId::FRUIT),
            "fruit is thinnest"
        );
        for pair in order.windows(2) {
            let left = spec(pair[0]).expect("spec").nutrition_bp;
            let right = spec(pair[1]).expect("spec").nutrition_bp;
            assert!(left >= right, "the order descends by nutrition");
        }
        assert!(!order.contains(&GoodId::TIMBER), "wood is not food");
        assert_eq!(edible_preference(), order, "same input, same order");
    }

    #[test]
    fn bread_rots_and_grain_does_not() {
        assert_eq!(perish_bp_per_tick(GoodId::GRAIN), 0);
        assert_eq!(perish_loss(GoodId::GRAIN, Grams::new(1_000)), Grams::ZERO);
        // 24 天保质期：每 tick 34 bp，一千克一天掉 3 克。
        assert_eq!(perish_bp_per_tick(GoodId::BREAD), 34);
        assert_eq!(perish_loss(GoodId::BREAD, Grams::new(1_000)), Grams::new(3));
        // 不满一克的损耗向下取整为零，不会把库存算成负数。
        assert_eq!(perish_loss(GoodId::BREAD, Grams::new(10)), Grams::ZERO);
        assert_eq!(perish_loss(GoodId::BREAD, Grams::ZERO), Grams::ZERO);
    }

    #[test]
    fn every_recipe_names_known_goods_and_unique_ids() {
        let recipes = default_recipes();
        for (index, recipe) in recipes.iter().enumerate() {
            // 号码是预留的（屠宰/挤奶/剪毛/捕鱼那七个号留给 JOB-0097 的畜牧系统），
            // 所以这里只能要求严格递增，不能要求与下标相等。
            if index > 0 {
                assert!(
                    recipes[index - 1].id < recipe.id,
                    "recipe ids ascend in table order"
                );
            }
            assert!(
                spec(recipe.output.0).is_some(),
                "output must be a known good"
            );
            assert!(recipe.output.1 > Grams::ZERO);
            assert!(!recipe.inputs.is_empty(), "a recipe must consume something");
            for (good, grams) in &recipe.inputs {
                assert!(spec(*good).is_some(), "input must be a known good");
                assert!(*grams > Grams::ZERO);
            }
            assert!(recipe.labour > 0 && recipe.per_ticks > 0);
        }
        // 磨面仍是第一条，所以历史上的价格与产量曲线保持可比。
        assert_eq!(recipes[0].id, RecipeId::MILLING);
        assert_eq!(recipes[0].output, (GoodId::MEAL, Grams::new(7)));
    }

    #[test]
    fn a_price_moves_by_at_most_ten_percent_per_update() {
        let start = Money::new(100);
        // Exactly ten percent is allowed.
        assert_eq!(step_price(start, Money::new(110)), Money::new(110));
        assert_eq!(step_price(start, Money::new(90)), Money::new(90));
        // One unit past ten percent is not.
        assert_eq!(step_price(start, Money::new(111)), Money::new(110));
        assert_eq!(step_price(start, Money::new(89)), Money::new(90));
        // Far past it is clamped to the same edge.
        assert_eq!(step_price(start, Money::new(1_000)), Money::new(110));
        assert_eq!(step_price(start, Money::new(1)), Money::new(90));
    }

    #[test]
    fn a_tiny_price_still_moves_one_unit() {
        // Ten percent of one unit rounds to zero; the floor of one unit is what keeps a
        // one-unit price from being frozen forever.
        assert_eq!(step_price(Money::new(1), Money::new(10)), Money::new(2));
        assert_eq!(step_price(Money::new(3), Money::new(300)), Money::new(4));
    }

    #[test]
    fn the_rate_limit_composes_with_the_band() {
        // 六十单位对六百单位的目标库存要报基准价的十倍，被价格带封在 max；
        // 从基准价出发只许走 10%，所以落在基准价 +1 上。
        let spec = spec(GoodId::GRAIN).expect("grain");
        let price = next_price(GoodId::GRAIN, spec.base, Grams::new(60));
        assert_eq!(price, Money::new(spec.base.get() + 1));
        // A price that starts below the floor is pulled up into the band, not left there.
        assert_eq!(
            next_price(GoodId::GRAIN, Money::new(1), spec.target_stock),
            spec.min
        );
    }

    #[test]
    fn tax_rounds_down_and_never_exceeds_the_value() {
        assert_eq!(tax_on(Money::new(1_000), DEFAULT_TAX_BP), Money::new(50));
        // 1 minor unit at 5% is less than one unit, so nothing is collected.
        assert_eq!(tax_on(Money::new(1), DEFAULT_TAX_BP), Money::ZERO);
        assert_eq!(tax_on(Money::new(19), DEFAULT_TAX_BP), Money::ZERO);
        assert_eq!(tax_on(Money::new(0), DEFAULT_TAX_BP), Money::ZERO);
        // A negative or absurd rate cannot mint money out of a trade.
        assert_eq!(
            tax_on(Money::new(1_000), BasisPoints::new(-10)),
            Money::ZERO
        );
        assert_eq!(tax_on(Money::new(-5), DEFAULT_TAX_BP), Money::ZERO);
    }

    #[test]
    fn the_year_splits_into_four_equal_seasons() {
        assert_eq!(season_of(0, 360), 0);
        assert_eq!(season_of(89, 360), 0);
        assert_eq!(season_of(90, 360), 1);
        assert_eq!(season_of(180, 360), 2);
        assert_eq!(season_of(270, 360), 3);
        assert_eq!(season_of(359, 360), 3);
        // Out-of-range days wrap instead of panicking, and a zero-length year is one day.
        assert_eq!(season_of(360, 360), 0);
        assert_eq!(season_of(7, 0), 0, "a zero-length year is one spring day");
        for day in 0..1_000u16 {
            assert!(season_of(day, 360) < SEASON_COUNT);
        }
    }

    #[test]
    fn winter_yields_less_than_summer() {
        let winter = season_factor_bp(300, 360);
        let summer = season_factor_bp(120, 360);
        assert!(
            winter < summer,
            "winter {winter} must be below summer {summer}"
        );
        assert_eq!(winter, SEASON_YIELD_BP[3]);
        assert_eq!(summer, SEASON_YIELD_BP[1]);
    }

    #[test]
    fn climate_codes_beyond_the_table_fall_back() {
        assert_eq!(climate_factor_bp(0), 13_000);
        assert_eq!(climate_factor_bp(13), 0);
        assert_eq!(
            climate_factor_bp(crate::state::CLIMATE_CODE_MAX),
            CLIMATE_YIELD_BP[14]
        );
        assert_eq!(
            climate_factor_bp(crate::state::CLIMATE_CODE_MAX + 1),
            UNKNOWN_CLIMATE_YIELD_BP
        );
    }

    #[test]
    fn ecology_is_a_bounded_multiplier() {
        assert_eq!(
            ecology_factor_bp(Grams::new(500), 1),
            FULL_SCALE as i32,
            "the reference biomass is neutral"
        );
        assert_eq!(ecology_factor_bp(Grams::ZERO, 1), ECOLOGY_FACTOR_MIN_BP);
        assert_eq!(ecology_factor_bp(Grams::new(0), 0), ECOLOGY_FACTOR_MIN_BP);
        assert_eq!(
            ecology_factor_bp(Grams::new(1_000_000), 1),
            ECOLOGY_FACTOR_MAX_BP
        );
    }

    #[test]
    fn the_harvest_is_the_product_of_its_three_multipliers() {
        let capacity = Grams::new(600);
        // 600 / 4 = 150 g at neutral factors.
        assert_eq!(
            harvest_grams(capacity, 10_000, 10_000, 10_000),
            Grams::new(150)
        );
        // A winter at 2 500 bp yields a quarter of neutral: 150 * 2500 / 10 000 = 37.5 -> 37.
        assert_eq!(
            harvest_grams(capacity, 10_000, SEASON_YIELD_BP[3], 10_000),
            Grams::new(37)
        );
        // An ice cap grows nothing whatever the season.
        assert_eq!(harvest_grams(capacity, 0, 14_000, 15_000), Grams::ZERO);
        // No capacity, no harvest; a negative capacity is not a debt of grain.
        assert_eq!(
            harvest_grams(Grams::ZERO, 10_000, 10_000, 10_000),
            Grams::ZERO
        );
        assert_eq!(
            harvest_grams(Grams::new(-600), 10_000, 10_000, 10_000),
            Grams::ZERO
        );
    }

    #[test]
    fn milling_is_worth_more_relief_than_the_grain_it_eats() {
        let recipe = default_recipes().into_iter().next().expect("one recipe");
        let (input_good, input_grams) = recipe.inputs[0];
        let (output_good, output_grams) = recipe.output;
        let raw = i64::from(relief_per_gram(input_good).get()) * input_grams.get();
        let milled = i64::from(relief_per_gram(output_good).get()) * output_grams.get();
        assert!(
            milled > raw,
            "milling {input_grams:?} into {output_grams:?} must beat eating it raw"
        );
    }

    #[test]
    fn a_being_eats_at_most_its_cap_and_only_when_hungry() {
        assert_eq!(grams_to_satiate(GoodId::MEAL, SATIATED), Grams::ZERO);
        // 缺口 2,500 基点、口粮每单位 1,000 基点，本要三个单位；R9 把单次上限收到一公斤，
        // 所以这里量到的就是上限本身（不是饭量算错）。
        assert_eq!(
            grams_to_satiate(GoodId::MEAL, BasisPoints::new(3_000)),
            MAX_EAT_GRAMS
        );
        assert_eq!(
            grams_to_satiate(GoodId::GRAIN, BasisPoints::new(HUNDRED_PERCENT)),
            MAX_EAT_GRAMS,
            "a starving being stops at the per-tick cap"
        );
    }

    const HUNDRED_PERCENT: i32 = BasisPoints::HUNDRED_PERCENT.get();
}
