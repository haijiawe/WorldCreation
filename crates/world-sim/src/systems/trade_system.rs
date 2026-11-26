//! Trade: carries grain from markets that have too much to markets that have too little.
//!
//! # What this system is, and what it is not
//!
//! This is a **deterministic cost model of inter-region trade, not a road network**. The
//! world state has no coordinates, no adjacency edges and no route entities (the same gap
//! [`crate::systems::movement_system`] documents for local movement), so "how far is A from
//! B" cannot be read off a graph. What this system does instead:
//!
//! * every market has a target stock ([`economy::GoodSpec::target_stock`] for the good);
//!   a market above it has a **surplus**, one below it has a **demand**;
//! * every ordered pair `(surplus, demand)` is a candidate route; its **hop count** is one
//!   within a region and grows with the Manhattan distance between the two regions' grid
//!   points across regions, capped at [`MAX_HOPS`]. The hop count is a *pseudo-metric*: it
//!   orders trades by
//!   cheapness, it does not claim two same-hop routes are the same road;
//! * shipping costs are **real**: a fraction of the cargo is burned in transit
//!   ([`LOSS_PER_HOP_BP`] per hop) and the commerce guild takes a **levy** on the shipped
//!   value ([`LEVY_PER_HOP_BP`] per hop) which lands in `Polity.treasury`;
//! * each route moves at most [`MAX_SHIPMENT_PER_ROUTE`] grams per run. Transport takes time
//!   in the sense that throughput is bounded; goods are not held "in transit" between two
//!   ticks because no such state exists. That cap is measured rather than assumed — it
//!   truncates about one shipment in five, yet the supply side, not the cap, is what limits a
//!   run (see its calibration note).
//!
//! The gap this closes is the one JOB-0007/0008 measured: rich regions pile up grain while
//! cold regions with no yield starve, because nothing ever moved food between markets.
//!
//! # Demand exists before a market does (JOB-0047)
//!
//! The first version of this system only knew about **markets**, and a market is created by
//! agriculture on a location's first harvest ([`crate::systems::agriculture_system`]). A place
//! whose climate yields nothing therefore never gets a market, so it could never be a
//! destination — which is precisely the ice cap and the tundra the census measured: the two
//! locations of `ice_cap` died identically in both arms because trade could not see them.
//!
//! Hunger does not depend on a granary existing. So demand is now read from **people**:
//! every location holding at least one living being is a demand site whether or not it has a
//! ledger, and the ledger it lacks is the empty one. Supply still comes only from markets,
//! because grain that was never harvested cannot be shipped. The asymmetry is the point: a
//! living being is a claim on food, and a claim does not need a warehouse behind it.
//!
//! The write that fills such a site creates the market and the ledger
//! ([`crate::applier::apply`] does it through `ledger_mut`), so a barren place that trade feeds
//! starts keeping books from that tick on.
//!
//! # Ledger discipline
//!
//! A shipment leaves the origin's books as **consumed** and lands on the destination's books
//! as **produced**:
//!
//! ```text
//! origin.stock      -= shipped
//! origin.consumed_last += shipped
//! destination.stock += delivered
//! destination.produced_last += delivered
//! burned            == shipped - delivered > 0
//! ```
//!
//! which keeps `Σ stock + burned` constant for the trade step alone and lets the market
//! system tax the traded volume on the next tick like any other consumption. Trade never
//! touches `Location.food_stock` (the physical forage pool): only the market ledger moves.
//!
//! # Determinism
//!
//! Every collection is a [`BTreeMap`] or a `Vec` sorted on a total order, every quantity is
//! an integer ([`Grams`], [`Money`], `i128` for the intermediate value product), and no
//! random stream is drawn. Two runs of the same seed ship the same grams to the same
//! places.
//!
//! # One event per run, not one per route
//!
//! A per-route event would append hundreds of events per tick and grow the narrative log
//! without bound. A run that shipped anything appends exactly one
//! [`EVENT_KIND_TRADE_CLEARING`] event carrying the run's totals (shipped, delivered,
//! burned, levy), which is what a projection or a census harness reads back.

use std::collections::BTreeMap;

use world_domain::{
    Cadence, EntityId, EventActor, Grams, KindId, Money, Payload, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::rules::WorldRules;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// Identifier of the trade system: `17`, the first id after the sixteen-system registry.
pub const SYSTEM_ID: SystemId = SystemId::new(17);

/// The only good this slice trades.
///
/// Grain is the survival good: it is what the cold regions cannot grow and what the birth
/// and consumption systems spend. Meals are milled locally by
/// [`crate::systems::production_system`], so moving grain moves the whole food chain.
pub const GOOD: GoodId = GoodId::GRAIN;

/// Trade clears every tick, like the market it works on.
pub const CADENCE: Cadence = Cadence::EVERY_TICK;

/// The most one route may move in one run.
///
/// This is the throughput of the transport layer: without it a single tick could strip a
/// region bare and hand every gram to its neighbour, which would make the cost model
/// meaningless (and the market prices it sees meaningless too).
///
/// # Calibration: it binds, but it is not the bottleneck
///
/// The number is measured, not chosen for its roundness. On the JOB-0047 census entry point
/// (seed 1, 1 000 beings, 1 000 ticks, `realistic_earth`, `--spawn even --trade on
/// --movement on --forage on`), one instrumented run of `allocate` shows trade shipping at all
/// on only **81 of 1 000 ticks**, and those 81 runs making **1 042 shipments, of which 197
/// (18.9 %) left at exactly 120 g** — truncation on 80 of the 81 shipping ticks. So the cap is
/// not decorative: it cuts nearly one shipment in five. The census cannot see this on its own,
/// because a [`EVENT_KIND_TRADE_CLEARING`] payload carries the run's totals
/// (`shipped, delivered, burned, levy`) and never a per-route size; the instrumented run summed
/// to 52 036 g shipped, byte-for-byte the `transport.shipped` those events report.
///
/// What the cap is *not* is the binding constraint on the food economy. On **all 81** shipping
/// ticks the grams that left their origins equalled the total surplus above target *exactly*:
/// zero grams were left behind, in every tick. The split always found a taker, because
/// **10–13** demand sites wanted 1 719–6 896 g between them (median 1 734 g) against **1–4**
/// surplus markets holding 107–660 g in total (median 660 g, and never more than 260 g in one
/// market) — demand outran supply by a median **2.6×**. A surplus therefore always leaves in
/// full, as `120 + 120 + 20` over three routes rather than as one 260 g shipment: the cap picks
/// the split, never the amount. Sweeping it confirms that. 962 alive / 9 births / 47 deaths come
/// back at 120 g, at 240 g and at 480 g alike, and 480 g reproduces the uncapped (`100 000` g)
/// state hash exactly, while total shipped *falls* slightly as the cap rises
/// (52 036 → 51 878 g) and delivered falls with it (46 079 → 45 919 g). A route runs out of
/// *origin* long before it runs out of cap, which is why widening the cap feeds nobody. The real
/// ceiling is agriculture: trade ships on 8 % of ticks at all, because on the other 92 % no
/// market in the world is above its 600 g target stock.
///
/// So the value stays 120 g. The criterion is the census: a different cap would be better only
/// if it fed one more being, delivered more grams, or burned fewer. Over
/// `{120, 240, 480, 100 000}` g it does none of the three, and the smallest of those already
/// wastes the least. Both halves of that argument are pinned by
/// `the_cap_truncates_a_shipment_and_supply_binds_below_it`.
pub const MAX_SHIPMENT_PER_ROUTE: Grams = Grams::new(120);

/// Cargo lost per hop, in basis points of the shipped weight.
///
/// Four percent per hop: cheap enough that moving food across two regions still pays, dear
/// enough that a surplus region cannot feed the whole world from one side of it.
pub const LOSS_PER_HOP_BP: i64 = 400;

/// Commerce-guild levy per hop, in basis points of the shipped value.
///
/// Two percent per hop, charged on `shipped × origin price` and paid into
/// `Polity.treasury`. This is the **only** money-creation channel in this slice, so it is
/// bounded by construction: see [`levy_for`] and the inflation-boundary test.
pub const LEVY_PER_HOP_BP: i64 = 200;

/// The largest hop count a route can have.
///
/// One for a route inside one region, plus up to [`MAX_EXTRA_HOPS`] for the distance between
/// two region ids.
pub const MAX_HOPS: u32 = 4;

/// Extra hops a cross-region route may accrue from the distance between the two region ids.
pub const MAX_EXTRA_HOPS: u32 = 3;

/// The event kind a run that shipped anything is recorded under.
pub const EVENT_KIND_TRADE_CLEARING: &str = "trade.clearing";

/// The size of the clearing event payload in bytes:
/// `shipped(8) delivered(8) burned(8) levy(8)`.
pub const CLEARING_PAYLOAD_LEN: usize = 32;

/// Static description of the trade system.
///
/// It reads the physical world for the region of each market (the route pseudo-metric) and
/// the economy for the ledgers and prices it moves; it writes the economy (the moved grain)
/// and the polity (the guild levy).
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Economy],
    &[StateLens::Economy, StateLens::Polity],
    CADENCE,
    world_domain::SchemaVersion::CURRENT,
    false,
);

/// Moves grain from surplus markets to deficit markets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TradeSystem;

impl TradeSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

/// One shipment this run intends to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shipment {
    /// The market the cargo leaves.
    origin: EntityId,
    /// The market the cargo arrives at.
    destination: EntityId,
    /// Hops the route costs.
    hops: u32,
    /// Grams that leave the origin.
    shipped: Grams,
    /// Grams that arrive at the destination (`shipped` minus the burned fraction).
    delivered: Grams,
}

impl System for TradeSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let state = cx.state;
        // 有载具之后，货由 logistics_system 拉（JOB-0104）：一套路线比两套更好解释，
        // 而且两套都写同一本账会互相抵消。这里留着是退化分支——没有车的世界仍然靠
        // 肩挑的粮，两个对照（trade_off / trade_on）才可比。
        if !state.material.vehicles.is_empty() {
            return Ok(());
        }
        let ledgers = market_ledgers(state);
        // Supply is what markets hold; demand is whatever has people on it. The two maps differ
        // by exactly the places that never harvested anything, which is the gap this system used
        // to fall into.
        let demand_sites = demand_sites(state);
        let target = target_stock(state);

        let mut surplus = BTreeMap::new();
        let mut demand = BTreeMap::new();
        for (location, ledger) in &ledgers {
            let stock = ledger.stock.get().max(0);
            let target = target.get().max(0);
            if stock > target {
                surplus.insert(*location, Grams::new(stock - target));
            }
        }
        for (location, ledger) in &demand_sites {
            let stock = ledger.stock.get().max(0);
            let target = target.get().max(0);
            if stock < target {
                demand.insert(*location, Grams::new(target - stock));
            }
        }
        if surplus.is_empty() || demand.is_empty() {
            return Ok(());
        }

        // Candidate routes, ordered by (hops, origin id, destination id): the cheapest road
        // first, ties broken on entity id so the order is a total order and not a hash order.
        let mut routes: Vec<(u32, EntityId, EntityId)> = Vec::new();
        for origin in surplus.keys() {
            for destination in demand.keys() {
                if origin == destination {
                    continue;
                }
                if let Some(hops) = hops_between(state, *origin, *destination) {
                    routes.push((hops, *origin, *destination));
                }
            }
        }
        routes.sort_unstable();

        let shipments = allocate(&routes, &surplus, &demand, &state.rules);
        if shipments.is_empty() {
            return Ok(());
        }

        let mut delta: BTreeMap<EntityId, StockDelta> = BTreeMap::new();
        let mut totals = Clearing::default();
        for shipment in &shipments {
            let shipped = shipment.shipped.get();
            let delivered = shipment.delivered.get();
            delta.entry(shipment.origin).or_default().ship_out(shipped);
            delta
                .entry(shipment.destination)
                .or_default()
                .receive(delivered);
            let price = ledgers
                .get(&shipment.origin)
                .map_or(Money::ZERO, |ledger| ledger.price);
            totals.add(shipment, price, &state.rules);
        }

        for (location, movement) in delta {
            // A destination that had no ledger — a barren place with people on it — starts from
            // the empty ledger. Its stock cannot go negative either way: an arrival only adds.
            let ledger = ledgers.get(&location).copied().unwrap_or_default();
            let stock = Grams::new(ledger.stock.get() + movement.stock);
            if stock.get() < 0 {
                continue;
            }
            out.push(Mutation::SetGoodStock {
                location,
                good: GOOD,
                stock,
                produced_last: Grams::new(ledger.produced_last.get() + movement.produced),
                consumed_last: Grams::new(ledger.consumed_last.get() + movement.consumed),
            });
        }

        // 商队抽成得有人出（JOB-0108）。以前这条 levy 直接记进国库，没人被扣钱，就是凭空
        // 造币。现在按出发地逐笔收：出发地的在职者（分过工只算在职，没分过工人人有份）
        // 按手艺权重分摊，每人扣到钱包见底为止；国库只收真收上来的部分，事件载荷也改成
        // 实际值——名义值减不掉任何人的余额，写进日志就是假账。
        let mut levy_by_origin: BTreeMap<EntityId, Money> = BTreeMap::new();
        for shipment in &shipments {
            let price = ledgers
                .get(&shipment.origin)
                .map_or(Money::ZERO, |ledger| ledger.price);
            let levy = levy_for(shipment.shipped.get(), price, shipment.hops, &state.rules);
            let entry = levy_by_origin.entry(shipment.origin).or_insert(Money::ZERO);
            *entry = entry.checked_add(levy).unwrap_or(*entry);
        }

        let mut balances: BTreeMap<EntityId, i64> = BTreeMap::new();
        let mut collected = Money::ZERO;
        for (origin, levy) in levy_by_origin {
            if levy <= Money::ZERO {
                continue;
            }
            let locals: Vec<(EntityId, i64)> = state
                .society
                .beings
                .values()
                .filter(|being| being.alive && being.location == origin)
                .map(|being| {
                    let role = state
                        .society
                        .roles
                        .get(&being.id)
                        .cloned()
                        .unwrap_or_default();
                    let staffed = state.society.roles.contains_key(&being.id);
                    let weight = if !staffed || role.trade.is_employed() {
                        crate::labour::wage_weight(role.skill_bp, &state.rules)
                    } else {
                        0
                    };
                    (being.id, weight)
                })
                .filter(|(_, weight)| *weight > 0)
                .collect();
            let total_weight: i64 = locals.iter().map(|(_, weight)| *weight).sum();
            if total_weight <= 0 {
                // 出发地没人能出这笔钱：这一份不收，也不记账。
                continue;
            }
            for (payer, weight) in locals {
                let share = Money::new(levy.get().saturating_mul(weight) / total_weight);
                if share <= Money::ZERO {
                    continue;
                }
                let current = balances.entry(payer).or_insert_with(|| {
                    state
                        .economy
                        .purses
                        .get(&payer)
                        .copied()
                        .unwrap_or(Money::ZERO)
                        .get()
                });
                let paid = (*current).min(share.get()).max(0);
                if paid <= 0 {
                    continue;
                }
                *current -= paid;
                collected = collected.checked_add(Money::new(paid)).unwrap_or(collected);
            }
        }
        if collected > Money::ZERO {
            out.push(Mutation::AddPolityTreasury { delta: collected });
        }
        for (payer, balance) in balances {
            let before = state
                .economy
                .purses
                .get(&payer)
                .copied()
                .unwrap_or(Money::ZERO)
                .get();
            if balance != before {
                out.push(Mutation::SetBeingPurse {
                    id: payer,
                    value: Money::new(balance),
                });
            }
        }
        // 日志里记实际收上来的抽成。
        totals.levy = collected;

        if let Some(subject) = clearing_subject(state) {
            let kind = KindId::new(EVENT_KIND_TRADE_CLEARING).map_err(|source| {
                SystemError::InvalidChange {
                    system: SYSTEM_ID,
                    detail: source.to_string(),
                }
            })?;
            let mut payload = Vec::with_capacity(CLEARING_PAYLOAD_LEN);
            payload.extend_from_slice(&totals.shipped.to_le_bytes());
            payload.extend_from_slice(&totals.delivered.to_le_bytes());
            payload.extend_from_slice(&totals.burned().to_le_bytes());
            payload.extend_from_slice(&totals.levy.get().to_le_bytes());
            out.push(Mutation::AppendEvent {
                draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), subject)
                    .with_payload(Payload::new(payload)),
            });
        }

        Ok(())
    }
}

/// The cumulative effect of all shipments on one market, in grams.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StockDelta {
    /// Change applied to the ledger's `stock` field.
    stock: i64,
    /// Change applied to `produced_last` (arrivals).
    produced: i64,
    /// Change applied to `consumed_last` (departures).
    consumed: i64,
}

impl StockDelta {
    /// Cargo left this market: stock falls, consumption rises.
    fn ship_out(&mut self, grams: i64) {
        self.stock -= grams;
        self.consumed += grams;
    }

    /// Cargo arrived at this market: stock rises, production rises.
    fn receive(&mut self, grams: i64) {
        self.stock += grams;
        self.produced += grams;
    }
}

/// Totals of one run, both for the clearing event and for the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Clearing {
    /// Grams that left their origin.
    shipped: i64,
    /// Grams that arrived at a destination.
    delivered: i64,
    /// Money the guild levied.
    levy: Money,
}

impl Default for Clearing {
    fn default() -> Self {
        Self {
            shipped: 0,
            delivered: 0,
            levy: Money::ZERO,
        }
    }
}

impl Clearing {
    /// Grams burned in transit: what left minus what arrived.
    fn burned(&self) -> i64 {
        self.shipped - self.delivered
    }

    /// Folds one shipment in, pricing the cargo at its origin's price.
    fn add(&mut self, shipment: &Shipment, price: Money, rules: &WorldRules) {
        let shipped = shipment.shipped.get();
        self.shipped += shipped;
        self.delivered += shipment.delivered.get();
        self.levy = Money::new(
            self.levy
                .get()
                .saturating_add(levy_for(shipped, price, shipment.hops, rules).get()),
        );
    }
}

/// Every market's grain ledger, in market-id order.
fn market_ledgers(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {
    state
        .economy
        .markets
        .iter()
        .map(|(location, market)| {
            (
                *location,
                market.goods.get(&GOOD).copied().unwrap_or_default(),
            )
        })
        .collect()
}

/// Every place that has a claim on grain, in location-id order.
///
/// A place with people is a demand site even when it has no market: the census's ice caps have
/// population and no agriculture, so no ledger ever existed there and the market-only version of
/// this system could not route to them. Locations with a ledger but nobody are included too —
/// they are still places grain can sit, and excluding them would make the surplus map disagree
/// with the ledger map.
fn demand_sites(state: &WorldState) -> BTreeMap<EntityId, GoodLedger> {
    let mut sites = market_ledgers(state);
    for location in state.physical.locations.keys() {
        if !sites.contains_key(location) && crate::society::population_at(state, *location) > 0 {
            sites.insert(*location, GoodLedger::default());
        }
    }
    sites
}

/// The stock a market wants to hold: the good's target stock, or zero if the good is unknown.
fn target_stock(state: &WorldState) -> Grams {
    state
        .material
        .catalog
        .good(GOOD)
        .map_or(Grams::ZERO, |def| def.target_stock)
}

/// The hop count of the route from `origin` to `destination`, if both have a region.
///
/// A route inside one region costs one hop. A route between two regions costs one hop
/// plus their Manhattan distance on the world grid, capped at [`MAX_EXTRA_HOPS`] so the
/// levy and transit-loss bounds below keep their proofs.
///
/// The grid is real: [`Region::x`]/[`Region::y`] are the latitude band and the inland
/// column of the climate cell the region was generated from (JOB-0064), and no two
/// regions share a point. What it is *not* is a road network: there is still no
/// adjacency, no capacity and no route entity, and this function does not pretend
/// otherwise. It measures distance as the crow flies over a coarse grid.
fn hops_between(state: &WorldState, origin: EntityId, destination: EntityId) -> Option<u32> {
    let from = state.physical.locations.get(&origin)?.region;
    let to = state.physical.locations.get(&destination)?.region;
    if from == to {
        return Some(1);
    }
    let origin = state.physical.regions.get(&from)?;
    let destination = state.physical.regions.get(&to)?;
    let distance =
        u32::from(origin.x.abs_diff(destination.x)) + u32::from(origin.y.abs_diff(destination.y));
    // Two regions never share a point, so the distance is at least one and a
    // cross-region route always costs more than a local one.
    // 额外跳数上限是规则（JOB-0120）。内容包可能把它配成零，clamp 的上下界反过来会 panic，
    // 所以下限自己兜一次。
    let extra = distance.clamp(1, state.rules.trade_max_extra_hops.max(1));
    Some(1 + extra)
}

/// Picks the shipments a run makes: cheapest routes first, each bounded by what the origin
/// has left, what the destination still needs, and the per-route throughput cap.
fn allocate(
    routes: &[(u32, EntityId, EntityId)],
    surplus: &BTreeMap<EntityId, Grams>,
    demand: &BTreeMap<EntityId, Grams>,
    rules: &WorldRules,
) -> Vec<Shipment> {
    let mut left: BTreeMap<EntityId, i64> = surplus
        .iter()
        .map(|(location, grams)| (*location, grams.get().max(0)))
        .collect();
    let mut needed: BTreeMap<EntityId, i64> = demand
        .iter()
        .map(|(location, grams)| (*location, grams.get().max(0)))
        .collect();

    let mut shipments = Vec::new();
    for (hops, origin, destination) in routes {
        let available = left.get(origin).copied().unwrap_or(0).max(0);
        let wanted = needed.get(destination).copied().unwrap_or(0).max(0);
        let shipped = available
            .min(wanted)
            .min(MAX_SHIPMENT_PER_ROUTE.get().max(0));
        if shipped <= 0 {
            continue;
        }
        let shipped = Grams::new(shipped);
        let delivered = delivered_after_loss(shipped, *hops, rules);
        if delivered.get() <= 0 {
            // Burning the whole cargo is not a trade; a route that cannot deliver anything
            // is not worth taking, and charging for it would be a cost with no good.
            continue;
        }
        left.insert(*origin, available - shipped.get());
        needed.insert(*destination, wanted - shipped.get());
        shipments.push(Shipment {
            origin: *origin,
            destination: *destination,
            hops: *hops,
            shipped,
            delivered,
        });
    }
    shipments
}

/// The cargo left after the transit loss of `hops` hops, in whole grams, rounded down.
#[must_use]
pub fn delivered_after_loss(shipped: Grams, hops: u32, rules: &WorldRules) -> Grams {
    let grams = shipped.get().max(0);
    let loss = transport_loss(grams, hops, rules);
    Grams::new((grams - loss).max(0))
}

/// Grams lost moving `shipped` grams over `hops` hops, rounded down.
///
/// A non-empty shipment loses at least one gram: a route that costs nothing would make the
/// cost model unobservable, and "free transport everywhere" is exactly the bug the
/// mutation test for this module looks for.
#[must_use]
pub fn transport_loss(shipped: i64, hops: u32, rules: &WorldRules) -> i64 {
    if shipped <= 0 {
        return 0;
    }
    let hops = i64::from(hops.max(1));
    let per_hop = i64::from(rules.trade_loss_per_hop_bp.get());
    let loss = scale_bp(shipped, hops.saturating_mul(per_hop));
    loss.max(1).min(shipped)
}

/// The commerce guild's levy on a shipment of `shipped` grams at `price` per gram, over
/// `hops` hops, in whole money units, rounded down.
///
/// This is the whole inflation story of the slice: money is created here and nowhere else,
/// the rate is fixed in basis points, and the amount is a floor of the traded value — so the
/// treasury can never grow faster than [`LEVY_PER_HOP_BP`] × [`MAX_HOPS`] of the value that
/// actually moved through the market.
#[must_use]
pub fn levy_for(shipped: i64, price: Money, hops: u32, rules: &WorldRules) -> Money {
    let shipped = i128::from(shipped.max(0));
    let price = i128::from(price.get().max(0));
    let rate =
        i128::from(hops.max(1)).saturating_mul(i128::from(rules.trade_levy_per_hop_bp.get()));
    let levy = shipped.saturating_mul(price).saturating_mul(rate) / 10_000;
    Money::new(i64::try_from(levy).unwrap_or(i64::MAX).max(0))
}

/// `value × bp / 10_000`, rounded down, in `i128` precision.
fn scale_bp(value: i64, bp: i64) -> i64 {
    let scaled = i128::from(value.max(0)).saturating_mul(i128::from(bp.max(0))) / 10_000;
    i64::try_from(scaled).unwrap_or(i64::MAX)
}

/// The entity the clearing event is filed against: the planet, else the first market.
///
/// A clearing event is about the trade network as a whole, and an event needs *some*
/// subject that already exists in the pre-tick state (the applier refuses dangling ones), so
/// the planet is used when there is one and the first market otherwise.
fn clearing_subject(state: &WorldState) -> Option<EntityId> {
    state
        .physical
        .primary_planet
        .or_else(|| state.economy.markets.keys().next().copied())
        .or_else(|| state.physical.locations.keys().next().copied())
}

#[cfg(test)]
mod tests {
    use world_domain::{BasisPoints, EntityKind, Money, Tick};

    use super::*;
    use crate::rules::WorldRules;
    use crate::state::{Location, Market, Region};

    /// 默认世界规则：这些纯函数的单测只关心函数本身，规则取默认值。
    fn rules() -> WorldRules {
        WorldRules::default()
    }

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// One region with one location, holding `grain` grams in its market.
    fn world(locations: &[(u128, u128, i64)]) -> WorldState {
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(5);
        state.physical.primary_planet = Some(id(EntityKind::Planet, 1));
        for (location_counter, region_counter, grain) in locations {
            let region = id(EntityKind::Region, *region_counter);
            let location = id(EntityKind::Location, *location_counter);
            state.physical.regions.entry(region).or_insert(Region {
                id: region,
                name: "R".to_owned(),
                climate_code: 0,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            });
            state.physical.locations.insert(
                location,
                Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::new(1_000),
                    regen_per_tick: Grams::ZERO,
                },
            );
            let mut market = Market::new(location);
            market.goods.insert(
                GOOD,
                GoodLedger {
                    stock: Grams::new(*grain),
                    produced_last: Grams::ZERO,
                    consumed_last: Grams::ZERO,
                    price: Money::new(20),
                },
            );
            state.economy.markets.insert(location, market);
        }
        state
    }

    fn context(state: &WorldState) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: state.meta.tick,
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
            events: &[],
        }
    }

    fn run(state: &WorldState) -> ChangeSet {
        let mut changes = ChangeSet::new();
        TradeSystem::new()
            .run(&context(state), &mut changes)
            .expect("trade run");
        changes
    }

    /// Applies the trade change set and returns the resulting state.
    fn applied(state: &WorldState) -> WorldState {
        let mut next = state.clone();
        let changes = run(state);
        crate::applier::apply(
            &mut next,
            &changes,
            &crate::applier::ApplyContext::new(state.meta.tick, SYSTEM_ID, Stage::ResolveDomains),
        )
        .expect("the trade change set validates");
        next
    }

    fn stock(state: &WorldState, location: EntityId) -> i64 {
        state.economy.markets[&location].goods[&GOOD].stock.get()
    }

    #[test]
    fn a_place_with_people_is_a_demand_site_even_with_no_market() {
        // The census failure in miniature: a location whose climate yields nothing never gets a
        // ledger, because agriculture only writes one when the harvest is non-zero. Before
        // JOB-0047 such a place could not be a destination at all.
        let barren = id(EntityKind::Location, 1);
        let granary = id(EntityKind::Location, 2);
        let mut state = world(&[(2, 1, 2_000)]);
        // A second location, no market, one living being standing on it.
        let region = id(EntityKind::Region, 1);
        state.physical.locations.insert(
            barren,
            Location {
                id: barren,
                region,
                name: "barren".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::ZERO,
            },
        );
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            crate::state::Being {
                id: being,
                name: "castaway".to_owned(),
                location: barren,
                hunger: BasisPoints::new(9_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );

        // The market map does not know the barren place...
        assert!(!market_ledgers(&state).contains_key(&barren));
        // ...but the demand map does, and the route reaches it.
        assert!(demand_sites(&state).contains_key(&barren));
        let next = applied(&state);
        let ledger = next
            .economy
            .markets
            .get(&barren)
            .and_then(|market| market.goods.get(&GOOD))
            .copied()
            .unwrap_or_default();
        assert!(
            ledger.stock.get() > 0,
            "cargo never reached a place with people and no market"
        );
        // The granary paid for it, and the ledger identity still holds.
        assert_eq!(stock(&next, granary), 2_000 - MAX_SHIPMENT_PER_ROUTE.get());
        assert_eq!(
            stock(&next, granary)
                + ledger.stock.get()
                + transport_loss(MAX_SHIPMENT_PER_ROUTE.get(), 1, &rules()),
            2_000
        );
    }

    #[test]
    fn a_location_with_nobody_on_it_gets_no_delivery() {
        // The other half of the rule: an empty place is not a claim. A barren location with no
        // living being must not attract a shipment, or trade would fill puddles nobody drinks.
        let barren = id(EntityKind::Location, 1);
        let mut state = world(&[(2, 1, 2_000)]);
        let region = id(EntityKind::Region, 1);
        state.physical.locations.insert(
            barren,
            Location {
                id: barren,
                region,
                name: "empty".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::ZERO,
            },
        );
        assert!(!demand_sites(&state).contains_key(&barren));
        assert_eq!(run(&state).len(), 0, "trade shipped to an empty place");
    }

    #[test]
    fn a_surplus_feeds_a_deficit() {
        let poor = id(EntityKind::Location, 1);
        let rich = id(EntityKind::Location, 2);
        let state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        let next = applied(&state);
        assert_eq!(stock(&next, poor), 120 - transport_loss(120, 1, &rules()));
        assert_eq!(stock(&next, rich), 2_000 - 120);
    }

    #[test]
    fn the_cap_truncates_a_shipment_and_supply_binds_below_it() {
        // The two halves of the calibration note on MAX_SHIPMENT_PER_ROUTE, and neither half is
        // visible from the other: above the cap the cap is what decides, below it the origin's
        // own surplus decides. The magnitudes are the ones the census run measured.
        let origin = id(EntityKind::Location, 1);
        let dest = id(EntityKind::Location, 2);

        // A: 1 400 g of surplus against a 600 g want. Both ends are above the cap, so the cap is
        // the deciding term and the route moves 120 g, not the 600 g the destination wants.
        let mut surplus = BTreeMap::new();
        surplus.insert(origin, Grams::new(1_400));
        let mut demand = BTreeMap::new();
        demand.insert(dest, Grams::new(600));
        let shipments = allocate(&[(1, origin, dest)], &surplus, &demand, &rules());
        assert_eq!(shipments.len(), 1);
        assert_eq!(
            shipments[0].shipped, MAX_SHIPMENT_PER_ROUTE,
            "a surplus deeper than the cap must be truncated to the cap"
        );

        // B: the same destination, an origin only 100 g above target. The cap is not the limiting
        // term here — supply is — so the whole surplus moves.
        let mut thin = BTreeMap::new();
        thin.insert(origin, Grams::new(100));
        let shipments = allocate(&[(1, origin, dest)], &thin, &demand, &rules());
        assert_eq!(
            shipments[0].shipped,
            Grams::new(100),
            "a surplus below the cap must move whole"
        );

        // C: the shape the census actually has — 260 g of surplus (that run's measured maximum)
        // facing three destinations that each want 600 g. What leaves the origin is its 260 g
        // either way; the cap only splits it into 120 + 120 + 20. This is why raising the cap
        // moved no population number: it changes the split, never the amount.
        let mut routes = Vec::new();
        let mut wanting = BTreeMap::new();
        for counter in 2..=4 {
            let site = id(EntityKind::Location, counter);
            wanting.insert(site, Grams::new(600));
            routes.push((1, origin, site));
        }
        let mut shallow = BTreeMap::new();
        shallow.insert(origin, Grams::new(260));
        let shipments = allocate(&routes, &shallow, &wanting, &rules());
        let shipped: i64 = shipments
            .iter()
            .map(|shipment| shipment.shipped.get())
            .sum();
        assert_eq!(shipped, 260, "the origin's surplus must leave it whole");
        assert_eq!(
            shipments[0].shipped, MAX_SHIPMENT_PER_ROUTE,
            "the first route takes the cap, and that is what splits the surplus"
        );
        assert!(
            shipments
                .iter()
                .all(|shipment| shipment.shipped <= MAX_SHIPMENT_PER_ROUTE),
            "no route may exceed the cap"
        );
    }

    #[test]
    fn trade_without_a_deficit_does_nothing() {
        let state = world(&[(1, 1, 2_000), (2, 1, 900)]);
        // Both are above the target stock, so there is no deficit to fill.
        let changes = run(&state);
        assert_eq!(changes.len(), 0);
    }

    #[test]
    fn transport_always_costs_at_least_one_gram() {
        let rules = rules();
        assert_eq!(transport_loss(1, 1, &rules), 1);
        assert_eq!(transport_loss(0, 1, &rules), 0);
        assert_eq!(transport_loss(100, 2, &rules), 8);
        assert!(transport_loss(120, 1, &rules) > 0);
        assert_eq!(
            delivered_after_loss(Grams::new(120), 1, &rules),
            Grams::new(116)
        );
    }

    #[test]
    fn the_trade_rules_decide_the_cut_taken_in_transit_and_at_the_gate() {
        // 路上损耗归零：只掉「至少一克」的底损，而不是默认规则下的四克。
        let poor = id(EntityKind::Location, 1);
        let mut free = world(&[(1, 1, 0), (2, 1, 2_000)]);
        free.rules.trade_loss_per_hop_bp = BasisPoints::new(0);
        assert_eq!(
            stock(&applied(&free), poor),
            119,
            "损耗份额为零，只剩运输本身必扣的那一克"
        );
        assert_eq!(
            stock(&applied(&world(&[(1, 1, 0), (2, 1, 2_000)])), poor),
            116,
            "默认规则仍按每跳四成损耗烧掉四克"
        );

        // 抽成归零：同样的货同样的价，国库收不到一分。
        let mut free = rules();
        free.trade_levy_per_hop_bp = BasisPoints::new(0);
        assert_eq!(
            levy_for(120, Money::new(20), 1, &free),
            Money::ZERO,
            "抽成比例为零就不收"
        );
        assert!(
            levy_for(120, Money::new(20), 1, &rules()) > Money::ZERO,
            "默认规则必须收得上来"
        );
    }

    #[test]
    fn a_cross_region_route_costs_more_than_a_local_one() {
        let local = hops_between(
            &world(&[(1, 1, 0), (2, 1, 1_000)]),
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
        )
        .expect("same region");
        let far = hops_between(
            &world(&[(1, 1, 0), (2, 4, 1_000)]),
            id(EntityKind::Location, 1),
            id(EntityKind::Location, 2),
        )
        .expect("cross region");
        assert_eq!(local, 1);
        assert!(far > local, "far {far} must cost more than local {local}");
        assert!(far <= MAX_HOPS);
    }

    #[test]
    fn the_levy_is_bounded_by_the_traded_value() {
        for hops in 1..=MAX_HOPS {
            let value = Money::new(120 * 20);
            let levy = levy_for(120, Money::new(20), hops, &rules());
            let cap = Money::new(value.get() * i64::from(hops) * LEVY_PER_HOP_BP / 10_000);
            assert!(levy <= cap, "levy {levy:?} over cap {cap:?}");
        }
        assert_eq!(levy_for(0, Money::new(20), 1, &rules()), Money::ZERO);
        assert_eq!(levy_for(120, Money::ZERO, 1, &rules()), Money::ZERO);
    }

    #[test]
    fn a_run_that_ships_pays_the_levy_into_the_treasury() {
        // The bound above is a bound on one shipment. This arm checks that the money actually
        // arrives: a system that silently stopped charging would satisfy every `levy <= cap`
        // assertion above, because zero is under every cap. The treasury starts at zero and must
        // end at exactly the sum of the shipments' levies.
        let mut state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        // 抽成要有人出（JOB-0108）：出发地站一个带钱的居民，否则这一份根本收不上来，
        // 而「收不上来」和「收了但没人被扣」在国库读数上没法区分。
        let payer = id(EntityKind::Being, 1);
        state.society.beings.insert(
            payer,
            crate::state::Being {
                id: payer,
                name: "出发地居民".to_owned(),
                location: id(EntityKind::Location, 2),
                hunger: BasisPoints::new(1_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        state.economy.purses.insert(payer, Money::new(500));
        assert_eq!(
            state.polity.treasury,
            Money::ZERO,
            "the arm starts with no money"
        );
        let changes = run(&state);
        let expected = Money::new(levy_for(120, Money::new(20), 1, &rules()).get());
        assert!(
            expected > Money::ZERO,
            "the fixture must levy something, or the arm proves nothing"
        );
        let mut charged = Money::ZERO;
        for change in changes.as_slice() {
            if let Mutation::AddPolityTreasury { delta } = change {
                charged = charged.checked_add(*delta).expect("treasury sum");
            }
        }
        assert_eq!(
            charged, expected,
            "the run did not charge the levy it computed"
        );
        let next = applied(&state);
        assert_eq!(
            next.polity.treasury, expected,
            "the levy never reached the treasury"
        );
        assert_eq!(
            next.economy.purses[&payer],
            Money::new(500 - expected.get()),
            "the levy came out of the payer's purse, not out of nowhere"
        );
    }

    #[test]
    fn only_markets_supply_grain() {
        // JOB-0047 made demand read people rather than ledgers. Supply must NOT follow: a
        // location with no ledger has harvested nothing, so it has nothing to ship. This arm
        // pins the asymmetry by giving a barren, market-less location a *crowd* and checking the
        // route still runs from the market to it, never the other way.
        let barren = id(EntityKind::Location, 1);
        let granary = id(EntityKind::Location, 2);
        let mut state = world(&[(2, 1, 2_000)]);
        let region = id(EntityKind::Region, 1);
        state.physical.locations.insert(
            barren,
            Location {
                id: barren,
                region,
                name: "barren".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(0),
                regen_per_tick: Grams::ZERO,
            },
        );
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            crate::state::Being {
                id: being,
                name: "castaway".to_owned(),
                location: barren,
                hunger: BasisPoints::new(9_000),
                energy: BasisPoints::new(5_000),
                alive: true,
            },
        );
        // The barren site has a market-less ledger of zero: it can never be a surplus.
        let sites = demand_sites(&state);
        assert_eq!(
            sites.get(&barren).copied().unwrap_or_default().stock,
            Grams::ZERO,
            "a market-less place must read as empty, not as stocked"
        );
        let next = applied(&state);
        assert_eq!(
            stock(&next, granary),
            2_000 - MAX_SHIPMENT_PER_ROUTE.get(),
            "grain must leave the market, not arrive at it"
        );
        assert!(stock(&next, barren) > 0, "the barren site received nothing");
    }

    #[test]
    fn the_ledger_identity_holds_for_one_shipment() {
        let poor = id(EntityKind::Location, 1);
        let rich = id(EntityKind::Location, 2);
        let state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        let next = applied(&state);
        let shipped = 120;
        let delivered = stock(&next, poor);
        // Pin the burn independently of the state, so a recipient that books the *shipped* grams
        // (grain conjured out of the transport cost) cannot satisfy the identity below by
        // reading its own mistake back out of the ledger.
        assert_eq!(
            shipped - delivered,
            transport_loss(shipped, 1, &rules()),
            "the missing grams are exactly the transport loss of a one-hop route"
        );
        assert!(delivered > 0, "a one-hop route still delivers something");
        assert_eq!(
            stock(&next, rich) + stock(&next, poor) + transport_loss(shipped, 1, &rules()),
            2_000,
            "stock plus what burned must equal the pre-trade stock"
        );
        let rich_ledger = &next.economy.markets[&rich].goods[&GOOD];
        let poor_ledger = &next.economy.markets[&poor].goods[&GOOD];
        assert_eq!(rich_ledger.consumed_last, Grams::new(shipped));
        assert_eq!(poor_ledger.produced_last, Grams::new(delivered));
    }

    #[test]
    fn the_clearing_event_carries_the_run_totals() {
        let state = world(&[(1, 1, 0), (2, 1, 2_000)]);
        let changes = run(&state);
        let event = changes
            .as_slice()
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .expect("a run that shipped appends one clearing event");
        assert_eq!(event.kind.as_str(), EVENT_KIND_TRADE_CLEARING);
        assert_eq!(event.payload.len(), CLEARING_PAYLOAD_LEN);
        let shipped = i64::from_le_bytes(event.payload.as_bytes()[0..8].try_into().expect("8"));
        let delivered = i64::from_le_bytes(event.payload.as_bytes()[8..16].try_into().expect("8"));
        let burned = i64::from_le_bytes(event.payload.as_bytes()[16..24].try_into().expect("8"));
        assert_eq!(shipped, 120);
        assert!(delivered < shipped);
        assert_eq!(shipped - delivered, burned);
    }

    #[test]
    fn trade_is_deterministic_across_runs() {
        let state = world(&[(1, 1, 0), (2, 1, 2_000), (3, 2, 0), (4, 2, 1_500)]);
        let left = applied(&state);
        let right = applied(&state);
        assert_eq!(
            crate::projection::state_hash(&left),
            crate::projection::state_hash(&right)
        );
    }

    #[test]
    fn one_market_is_never_stripped_below_its_target() {
        let rich = id(EntityKind::Location, 2);
        let state = world(&[(1, 1, 0), (2, 1, 700)]);
        let next = applied(&state);
        assert!(
            stock(&next, rich) >= target_stock(&next).get(),
            "a market must keep its target stock, got {}",
            stock(&next, rich)
        );
        assert!(stock(&next, rich) < 700);
        assert_eq!(next.meta.tick, Tick::new(5));
    }

    #[test]
    fn hunger_free_world_is_untouched() {
        // No markets at all: the system has nothing to read and must not panic.
        let mut state = WorldState::default();
        state.meta.tick = Tick::new(1);
        let mut changes = ChangeSet::new();
        TradeSystem::new()
            .run(&context(&state), &mut changes)
            .expect("empty world");
        assert_eq!(changes.len(), 0);
        assert_eq!(BasisPoints::HUNDRED_PERCENT.get(), 10_000);
    }
}
