//! Markets: what a good costs here, what the trade was worth, and what the authority takes.
//!
//! Every tick, each market does three things in order:
//!
//! 1. **报价** — 每种货的价格朝 [`economy::next_price`] 算出的目标走，每 tick 最多移动
//!    [`economy::MAX_PRICE_STEP_BP`]。
//! 2. **结算** — `produced_last` 与 `consumed_last` 清零，因为它们记的是「上次结算以来」的
//!    流量，而这就是那次结算。
//!
//! # 税与工资搬走了（JOB-0108）
//!
//! 以前本系统还会按 `Σ consumed_last × price` 抽一次税、再把其中一半当工资从国库发给居民。
//! 那套做法有两个毛病：`consumed_last` 里混着生产、维修这些没有货币流动的量，税基是假的；
//! 工资从国库出，而国库的钱是税收上来的——等于拿别人的钱发工资，雇主根本不存在。
//! 现在税在 [`crate::systems::consumption_system`] 里按**真实付款额**抽，货款直接进本地在职
//! 者的钱包，国库只在没人收得到的时候接住零头。本系统只管报价与结算。
//!
//! # Why the price is a function of stock and nothing else
//!
//! Price memory is what makes a market interesting in a real economy, and it is exactly what
//! makes a simulation impossible to check. Here the *target* is a pure function of stock, and
//! the only history is the rate limit, which bounds how fast the quote can move. Two markets
//! with the same stock therefore quote the same price after the same number of ticks, no matter
//! how they got there. The contract's formula is
//! `clamp(base × target_stock / max(stock, 1), min, max)`; the rate limit is applied on top by
//! [`crate::economy::step_price`], and the whole of it is integer arithmetic.
//!
//! # Declared lenses
//!
//! 本系统只写 [`StateLens::Economy`]：报价与结算都在这层。税与工资搬去 consumption 之后，
//! 它不再碰国库，所以写面只有一层（JOB-0108 前它还要声明 `Polity`）。

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Money, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::economy;
use crate::error::SystemError;
use crate::state::{GoodId, GoodLedger};
use crate::system::{System, SystemContext};

/// Identifier of the market system.
pub const SYSTEM_ID: SystemId = SystemId::new(10);

/// Cadence of the market system: prices are quoted every tick.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// Static description of the market system.
///
/// 读面在 CAP-044 之后多了 `Physical` 与 `Society`：开设规则要看一个地点的承载
/// （[`crate::state::Location::food_capacity`]）和站在那里的人数
/// （[`crate::society::population_at`]）。这两样都是它真正读的东西，所以声明里必须有，
/// 否则注册表的镜片账就是假的。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Economy, StateLens::Society],
    &[StateLens::Economy],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Prices goods and collects tax at every market.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarketSystem;

impl MarketSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for MarketSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // Plan phase. Prices first, because the tax is charged at this tick's quote.
        let mut prices: BTreeMap<(EntityId, GoodId), Money> = BTreeMap::new();
        let mut settled: BTreeMap<(EntityId, GoodId), GoodLedger> = BTreeMap::new();

        for (location, market) in &cx.state.economy.markets {
            let mut quoted: BTreeMap<GoodId, Money> = BTreeMap::new();
            // 只给「这个市场真的持有账本」的货报价（JOB-0094）。原先遍历的是
            // economy::GOODS；货表从 2 条扩到 26 条之后，那会变成每个市场凭空给 26 种货
            // 各报一次价、并为每种货开一本账——既涨状态也涨事件，而给没人持有的货报价
            // 没有意义。现在「有账本」就是「这里有这种货」，报价跟着账本走。
            for (good, ledger) in &market.goods {
                let price = economy::next_price_in(
                    &cx.state.material.catalog,
                    *good,
                    ledger.price,
                    ledger.stock,
                );
                quoted.insert(*good, price);
                if price != ledger.price {
                    prices.insert((*location, *good), price);
                }
            }

            // Settle the flows.
            for (good, ledger) in &market.goods {
                // 腐坏（JOB-0094）：只有 perish_ticks > 0 的货会掉，而且只在库存非空时掉。
                // 现在世界里的货都不过期，所以这一步是惰性的；等牧场与鱼汛落地（JOB-0097）
                // 才会真的开始扣库存，扣多少由 economy::perish_loss 定，与本系统无关。
                let lost = economy::perish_loss_in(&cx.state.material.catalog, *good, ledger.stock);
                if ledger.produced_last == Grams::ZERO
                    && ledger.consumed_last == Grams::ZERO
                    && lost == Grams::ZERO
                {
                    continue;
                }
                settled.insert(
                    (*location, *good),
                    GoodLedger {
                        stock: Grams::new(ledger.stock.get().saturating_sub(lost.get()).max(0)),
                        produced_last: Grams::ZERO,
                        consumed_last: Grams::ZERO,
                        price: quoted.get(good).copied().unwrap_or(ledger.price),
                    },
                );
            }
        }

        // Emit phase, in deterministic order.
        for ((location, good), price) in prices {
            out.push(Mutation::SetGoodPrice {
                location,
                good,
                price,
            });
        }
        for ((location, good), ledger) in settled {
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }

        // Charter phase (CAP-044). 挂牌是这条系统唯一的制度性动作：地点够格（承载与人口
        // 双门槛，见 [`crate::charter`]）就挂牌并留一条可解码的开张记录。遍历的是
        // `physical.locations` 这个 `BTreeMap`，所以同一条 tick 里的挂牌顺序是 id 序。
        for location in cx.state.physical.locations.keys() {
            if !crate::charter::should_charter(cx.state, *location) {
                continue;
            }
            let residents = crate::society::population_at(cx.state, *location);
            let capacity = cx
                .state
                .physical
                .locations
                .get(location)
                .map_or(Grams::ZERO, |entry| entry.food_capacity);
            let kind = KindId::new(crate::charter::EVENT_KIND_MARKET_OPENED).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            out.push(Mutation::OpenMarket {
                location: *location,
            });
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), *location)
                    .with_payload(crate::charter::encode_market_opened(
                        cx.tick, residents, capacity,
                    )),
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Tick};

    use super::*;
    use crate::state::{Market, Physical, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn location() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn state(grain: i64, grain_price: i64) -> WorldState {
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: BTreeMap::new(),
                locations: BTreeMap::new(),
            },
            ..WorldState::default()
        };
        let mut market = Market::new(location());
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(grain),
                produced_last: Grams::ZERO,
                consumed_last: Grams::ZERO,
                price: Money::new(grain_price),
            },
        );
        // Meal sits at its target stock so it does not re-quote and confuse the tests that
        // only care about grain. 价钱取规格表的基准价（JOB-0099 起食物按公斤计价），
        // 写死一个数会在改价时把这条测试一起带红。
        market.goods.insert(
            GoodId::MEAL,
            GoodLedger {
                stock: Grams::new(300),
                produced_last: Grams::ZERO,
                consumed_last: Grams::ZERO,
                price: crate::economy::spec(GoodId::MEAL).expect("meal").base,
            },
        );
        state.economy.markets.insert(location(), market);
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::ZERO),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> Vec<Mutation> {
        let mut changes = ChangeSet::new();
        MarketSystem::new()
            .run(&context(state), &mut changes)
            .expect("market run");
        changes.as_slice().to_vec()
    }

    fn base_price() -> i64 {
        crate::economy::spec(GoodId::GRAIN)
            .expect("grain")
            .base
            .get()
    }

    fn price_of(changes: &[Mutation], good: GoodId) -> Option<i64> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodPrice {
                good: written,
                price,
                ..
            } if *written == good => Some(price.get()),
            _ => None,
        })
    }

    #[test]
    fn a_scarce_market_quotes_higher_than_a_well_stocked_one() {
        // 60 单位对 600 单位的目标库存是基准价的十倍，但单次调价只许 10%。
        let base = crate::economy::spec(GoodId::GRAIN)
            .expect("grain")
            .base
            .get();
        let scarce = run(&state(60, base));
        let stocked = run(&state(600, base));
        assert_eq!(price_of(&scarce, GoodId::GRAIN), Some(base + 1));
        assert_eq!(
            price_of(&stocked, GoodId::GRAIN),
            None,
            "a market at its target stock has no reason to re-quote"
        );
    }

    #[test]
    fn an_empty_ledger_quotes_the_ceiling_without_dividing_by_zero() {
        let changes = run(&state(0, 0));
        assert_eq!(
            price_of(&changes, GoodId::GRAIN),
            Some(
                crate::economy::spec(GoodId::GRAIN)
                    .expect("grain")
                    .max
                    .get()
            )
        );
    }

    #[test]
    fn a_quote_never_moves_more_than_ten_percent_in_one_tick() {
        let spec = crate::economy::spec(GoodId::GRAIN).expect("grain");
        let start = spec.max.get() * 2;
        let changes = run(&state(0, start));
        assert_eq!(
            price_of(&changes, GoodId::GRAIN),
            Some(spec.max.get()),
            "an empty market is priced at the cap, and the step limit lands exactly on it"
        );
    }

    /// 市场不再碰钱（JOB-0108）。
    ///
    /// 以前这里会按 `Σ consumed_last × price` 抽税、再把一半当工资从国库发给居民。两个毛病：
    /// 税基里混着生产与维修这些没有货币流动的量；工资从国库出，等于拿别人的税发工资。
    /// 现在税与货款都在 [`crate::systems::consumption_system`] 里按**真实付款额**结算，本
    /// 系统只报价、只结算流量——一条 `SetBeingPurse` 或 `AddPolityTreasury` 都不该出现。
    #[test]
    fn a_market_never_touches_a_purse_or_the_treasury() {
        let mut state = state(600, base_price());
        let earner = id(EntityKind::Being, 7);
        state.society.beings.insert(
            earner,
            crate::state::Being {
                id: earner,
                name: "测试居民".to_owned(),
                location: location(),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        state.polity.treasury = Money::new(1_000);
        let market = state.economy.markets.get_mut(&location()).expect("market");
        market
            .goods
            .get_mut(&GoodId::GRAIN)
            .expect("grain")
            .consumed_last = Grams::new(100);
        market.tax_bp = BasisPoints::new(500);

        let changes = run(&state);
        assert!(
            !changes.iter().any(|mutation| matches!(
                mutation,
                Mutation::SetBeingPurse { .. } | Mutation::AddPolityTreasury { .. }
            )),
            "市场不该动任何人的钱包，也不该动国库：税与货款都在 consumption 里按真实付款额结算"
        );
    }

    #[test]
    fn no_trade_means_no_tax() {
        let changes = run(&state(600, base_price()));
        assert!(changes.is_empty());
    }

    #[test]
    fn flows_are_settled_to_zero() {
        let mut state = state(600, base_price());
        let market = state.economy.markets.get_mut(&location()).expect("market");
        let ledger = market.goods.get_mut(&GoodId::GRAIN).expect("grain");
        ledger.produced_last = Grams::new(30);
        ledger.consumed_last = Grams::new(10);
        let changes = run(&state);
        let settled = changes.iter().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                produced_last,
                consumed_last,
                ..
            } => Some((produced_last.get(), consumed_last.get())),
            _ => None,
        });
        assert_eq!(settled, Some((0, 0)));
    }

    #[test]
    fn a_market_only_quotes_the_goods_it_holds() {
        // JOB-0094：报价跟着账本走。一个货都没进过的市场不该凭空给 26 种货各报一次价，
        // 那会给每种货开一本账（状态膨胀）并写一串没人看的价格事件。
        let mut state = state(0, 0);
        let market = state.economy.markets.get_mut(&location()).expect("market");
        market.goods.clear();
        let changes = run(&state);
        assert_eq!(price_of(&changes, GoodId::GRAIN), None);
        assert_eq!(price_of(&changes, GoodId::MEAL), None);
    }

    #[test]
    fn an_empty_ledger_that_exists_still_quotes_the_ceiling() {
        // 「有这个货、只是暂时没库存」与「没有这个货」是两件事：前者要报出上限价，
        // 因为它是一个真实的缺货信号。
        let mut state = state(0, 0);
        let market = state.economy.markets.get_mut(&location()).expect("market");
        market.goods.clear();
        market
            .goods
            .insert(GoodId::GRAIN, crate::state::GoodLedger::default());
        let changes = run(&state);
        assert_eq!(
            price_of(&changes, GoodId::GRAIN),
            Some(
                crate::economy::spec(GoodId::GRAIN)
                    .expect("grain")
                    .max
                    .get()
            )
        );
    }

    #[test]
    fn the_price_never_leaves_its_band() {
        for stock in [0, 1, 5, 60, 600, 6_000, 600_000] {
            for previous in [0, 1, 20, 200, 10_000] {
                let changes = run(&state(stock, previous));
                if let Some(price) = price_of(&changes, GoodId::GRAIN) {
                    let spec = crate::economy::spec(GoodId::GRAIN).expect("grain");
                    assert!(
                        price >= spec.min.get() && price <= spec.max.get(),
                        "stock {stock} previous {previous} quoted {price}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_registry_accepts_the_market_system_on_every_tick() {
        let registry = crate::registry::SystemRegistry::new(vec![Box::new(MarketSystem::new())])
            .expect("the market descriptor is valid");
        let meta = registry.systems().next().expect("one system").meta();
        assert_eq!(meta.id, SYSTEM_ID);
        assert_eq!(meta.stage, Stage::ResolveDomains);
        assert_eq!(meta.cadence, Cadence::EVERY_TICK);
        assert!(!meta.parallel_safe);
        // JOB-0108：税与工资搬去 consumption 之后，市场不再碰国库。
        assert!(!meta.writes.contains(&StateLens::Polity));
        assert!(meta.writes.contains(&StateLens::Economy));
    }
}
