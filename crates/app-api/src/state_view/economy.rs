//! 经济层：国库、钱包、市场账本与两类成品库存。
//!
//! 这一层的「总量」都有明确出处，不是把数字加着玩：
//!
//! * [`EconomyView::money_supply`] 是 `state.rs` 自己在 [`WorldState::economy`] 的文档里写下的
//!   恒等式 `polity.treasury + Σ purses`——因为税金与货款都只是搬运，唯一能增加货币的动作是抽税；
//! * [`EconomyView::total_grain_stock_g`] / [`EconomyView::total_meal_stock_g`] 只汇总市场账本里
//!   的库存，别处没有第二种粮食存放点。
//!
//! 钱包列表会被截断（[`MAX_PURSE_ROWS`] 行），但 [`EconomyView::purse_count`] 与
//! `money_supply` 始终按**全部**钱包计算：截断的是画面上放不下的行，不是这笔账。

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use world_domain::EntityId;
use world_sim::economy;
use world_sim::state::{GoodId, GoodLedger, WorldState};

use crate::views::display_name;

/// 钱包列表最多返回多少行。
///
/// 一个世界可能有上万个钱包，而面板只画得出排行榜的前几十名。截断是明确的契约（配合
/// [`EconomyView::purse_count`] 报告真实总数），不是静默丢数据。
pub const MAX_PURSE_ROWS: usize = 50;

/// 一个钱包：谁、叫什么、还有多少钱、人还在不在。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct PurseRow {
    /// 钱包主人的 base32 id。这个键不保证是活人：死亡不删钱包。
    pub being: String,
    /// 主人的名字；状态里没有这个 being 时是 `null`。
    pub name: Option<String>,
    /// 钱包余额，货币最小单位。
    pub money: i64,
    /// 主人是否还活着；状态里没有这个 being 时为 `false`。
    pub alive: bool,
}

/// 一种商品在某个市场里的账本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GoodRow {
    /// 商品的持久 code（[`GoodId::GRAIN`] 是 `0`，[`GoodId::MEAL`] 是 `1`）。
    pub code: u16,
    /// 商品的稳定名（`"grain"`/`"meal"`）；未知 code 给 `"unknown-<code>"`，不 panic。
    pub name: String,
    /// 库存，单位克。
    pub stock_g: i64,
    /// 上一 tick 生产量，单位克。
    pub produced_last_g: i64,
    /// 上一 tick 消耗量，单位克。
    pub consumed_last_g: i64,
    /// 最近一次报价，货币最小单位；`0` 表示这个账本从未报过价。
    pub price: i64,
}

/// 一个市场的当前状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct MarketRow {
    /// 市场所在 location 的 base32 id。
    pub location: String,
    /// 该 location 的名字；查不到时是空串。
    pub location_name: String,
    /// 该 location 所属 region 的名字；查不到时是空串。
    pub region_name: String,
    /// 税率，基点（`i32`）。
    pub tax_bp: i32,
    /// 挂牌 tick，十进制字符串；账本早于挂牌时为 `null`。
    pub chartered_at: Option<String>,
    /// 这个市场里的全部商品账本，按 good code 升序。
    pub goods: Vec<GoodRow>,
}

/// 目录里的一种商品：名字、分类、价格带、营养与保质期，外加全世界库存合计。
///
/// 这是「这个世界的货架上有哪些货」的静态描述，与 MarketRow.goods（某个市场实际持有的
/// 账本）分开：前者来自规格表，后者来自状态。JOB-0094 起规格表有 26 条，界面拿它做物资页。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct GoodDefRow {
    /// 持久 code；0 是谷物，1 是口粮。
    pub code: u16,
    /// 稳定名（grain/meal/bread……）。
    pub name: String,
    /// 中文名，界面直接显示。
    pub name_zh: String,
    /// 分类：raw 原料 / food 食物 / material 材料 / good 成品。
    pub category: String,
    /// 基准价：库存正好等于目标库存时的每克价格。
    pub base_price: i64,
    /// 价格带下限。
    pub min_price: i64,
    /// 价格带上限。
    pub max_price: i64,
    /// 每克营养，基点；0 表示不能吃。
    pub nutrition_bp: i32,
    /// 保质期，天；0 表示不腐坏。
    pub perish_ticks: u32,
    /// 全世界所有市场里这种货的库存合计，单位克。
    pub total_stock_g: i64,
    /// 有多少个市场的账本里出现过这种货。
    pub market_count: u16,
    /// 一件货折多少公斤（JOB-0099）。
    ///
    /// 0 表示这件货按「份」计，一克就是一份：现在的食物全是这样。
    pub mass_kg_per_unit: u32,
    /// 折成「每吨多少钱」，同一种货币下才有可比性（JOB-0099）。
    ///
    /// 价格是按「件」报的，件与件的质量差几十倍，所以两个价签放在一起看不出贵贱。
    /// 这里给人一个统一的尺子：石头 700 / 吨、铁 14,000 / 吨。
    /// 质量未知（mass_kg_per_unit = 0）时为 0，不要当成免费的货。
    pub base_price_per_tonne: i64,
}

/// 一件价折成每吨价：`base × 1000 ÷ 每件公斤`，质量未知返回 0。
fn base_price_per_tonne(spec: &world_sim::economy::GoodSpec) -> i64 {
    if spec.mass_kg_per_unit == 0 {
        return 0;
    }
    let base = i128::from(spec.base.get().max(0));
    let mass = i128::from(spec.mass_kg_per_unit);
    i64::try_from(base * 1_000 / mass).unwrap_or(i64::MAX)
}
/// 经济层的完整视图。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EconomyView {
    /// 国库余额，货币最小单位。
    pub treasury: i64,
    /// 货币总量：`treasury + Σ purses`（见模块文档）。
    pub money_supply: i64,
    /// 钱包总数，**不受** [`MAX_PURSE_ROWS`] 截断影响。
    pub purse_count: u32,
    /// 钱包排行榜：按余额降序、同额按 id 升序，至多 [`MAX_PURSE_ROWS`] 行。
    pub purses: Vec<PurseRow>,
    /// 全部市场，按 location id 升序。
    pub markets: Vec<MarketRow>,
    /// 全部市场的粮食库存之和，单位克。
    pub total_grain_stock_g: i64,
    /// 全部市场的成品餐库存之和，单位克。
    pub total_meal_stock_g: i64,
    /// 商品目录：规格表里的每一种内置货，按 code 升序，带全世界库存合计。
    pub catalog: Vec<GoodDefRow>,
}

/// 构造经济层视图。
pub(super) fn build(state: &WorldState) -> EconomyView {
    let treasury = state.polity.treasury.get();
    let purse_total = state
        .economy
        .purses
        .values()
        .fold(0i64, |sum, money| sum.saturating_add(money.get()));

    // 先全部取出再排序：`purses` 是 `BTreeMap<EntityId, Money>`，直接迭代是 id 序，
    // 而排行榜要的是「钱多的在前」，同额时回到 id 序以保证同一份状态永远得到同一份输出。
    let mut ranked: Vec<(EntityId, i64)> = state
        .economy
        .purses
        .iter()
        .map(|(being, money)| (*being, money.get()))
        .collect();
    ranked.sort_by(|left, right| {
        right
            .1
            .cmp(&left.1)
            .then_with(|| left.0.raw().cmp(&right.0.raw()))
    });

    let purses: Vec<PurseRow> = ranked
        .iter()
        .take(MAX_PURSE_ROWS)
        .map(|(being, money)| PurseRow {
            being: being.to_base32(),
            name: display_name(state, *being),
            money: *money,
            alive: state
                .society
                .beings
                .get(being)
                .is_some_and(|record| record.alive),
        })
        .collect();

    let mut markets = Vec::with_capacity(state.economy.markets.len());
    let mut total_grain_stock_g: i64 = 0;
    let mut total_meal_stock_g: i64 = 0;
    for (location_id, market) in &state.economy.markets {
        let location = state.physical.locations.get(location_id);
        let mut goods = Vec::with_capacity(market.goods.len());
        for (good, ledger) in &market.goods {
            match good.code() {
                code if code == GoodId::GRAIN.code() => {
                    total_grain_stock_g = total_grain_stock_g.saturating_add(ledger.stock.get());
                }
                code if code == GoodId::MEAL.code() => {
                    total_meal_stock_g = total_meal_stock_g.saturating_add(ledger.stock.get());
                }
                _ => {}
            }
            goods.push(good_row(*good, ledger));
        }
        markets.push(MarketRow {
            location: location_id.to_base32(),
            location_name: display_name(state, *location_id).unwrap_or_default(),
            region_name: location
                .and_then(|location| display_name(state, location.region))
                .unwrap_or_default(),
            tax_bp: market.tax_bp.get(),
            chartered_at: market.chartered_at.map(|tick| tick.get().to_string()),
            goods,
        });
    }

    // 目录按规格表顺序（code 升序）铺开，再把各市场的库存累加进去。这样界面上
    // 「有这种货吗、全世界有多少」是一次查询就够的事，不必让前端自己去 join。
    let mut catalog: Vec<GoodDefRow> = economy::GOODS
        .iter()
        .map(|spec| GoodDefRow {
            code: spec.id.code(),
            name: spec.code.to_owned(),
            name_zh: spec.name_zh.to_owned(),
            category: spec.category.to_owned(),
            base_price: spec.base.get(),
            min_price: spec.min.get(),
            max_price: spec.max.get(),
            nutrition_bp: spec.nutrition_bp.get(),
            perish_ticks: spec.perish_ticks,
            total_stock_g: 0,
            market_count: 0,
            mass_kg_per_unit: spec.mass_kg_per_unit,
            base_price_per_tonne: base_price_per_tonne(spec),
        })
        .collect();
    for market in state.economy.markets.values() {
        for (good, ledger) in &market.goods {
            if let Some(row) = catalog.iter_mut().find(|row| row.code == good.code()) {
                row.total_stock_g = row.total_stock_g.saturating_add(ledger.stock.get());
                row.market_count = row.market_count.saturating_add(1);
            }
        }
    }

    EconomyView {
        treasury,
        money_supply: treasury.saturating_add(purse_total),
        purse_count: u32::try_from(ranked.len()).unwrap_or(u32::MAX),
        purses,
        markets,
        total_grain_stock_g,
        total_meal_stock_g,
        catalog,
    }
}

/// 一行商品账本。
fn good_row(good: GoodId, ledger: &GoodLedger) -> GoodRow {
    GoodRow {
        code: good.code(),
        name: good_name(good),
        stock_g: ledger.stock.get(),
        produced_last_g: ledger.produced_last.get(),
        consumed_last_g: ledger.consumed_last.get(),
        price: ledger.price.get(),
    }
}

/// 商品的稳定名；`economy::GOODS` 不认识的 code 给 `"unknown-<code>"`。
///
/// 这不是防御性编程的迷信：`GoodId` 的 code 是持久身份，存档里可能出现比当前构建更新的
/// code。读模型宁可把 `unknown-99` 摆在面板上，也不该让整个视图 panic。
fn good_name(good: GoodId) -> String {
    economy::spec(good).map_or_else(
        || format!("unknown-{}", good.code()),
        |spec| spec.code.to_string(),
    )
}
