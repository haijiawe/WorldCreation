//! 畜牧：牧场上的家畜一天天吃料、长膘、出奶出毛，太多了就宰（JOB-0103）。
//!
//! 这个系统与 [`crate::systems::farming_system`] 是同一个形状：一天（二十四个 tick）跑一次，
//! 先在内存里合成各地点的货物账本，最后一个账本只落库一次。它做四件事：
//!
//! 1. **开群**——某块牧场还空着、当地又有牧民上工、账本里也拿得出垫底的饲料，就开一群。
//!    与开田一样，起头的是人与料，不是地块自己长出来的。
//! 2. **喂料**——按 `饲料 × 头数` 从本地账本扣，扣到几分饱就记几分饱（[`material::Herd::fed_bp`]）。
//! 3. **长膘与产出**——体况按吃饱程度升降（[`material::condition_after`]）；活体产出（奶、毛、蛋）
//!    按「每头每天产量 × 头数 × 吃饱和 × 体况」进本地账本。
//! 4. **繁殖与屠宰**——成年且没超载的群按品种概率增一头；超出牧场承载的头数按屠宰产出
//!    变成肉与皮。体况掉到零的群直接消失（[`Mutation::RemoveHerd`]）。
//!
//! # 为什么不给每头牛记名字
//!
//! 群是仿真里的最小畜牧单位：一个村子里有几十头牛，登记与寻路都按个体来做的话，成本会
//! 压垮现在的 tick 预算，而世界本身也看不出差别。头数是能查的实数，个体不是。
//!
//! # 饲料为什么从本地市场账本扣
//!
//! 与田块收割进的是同一本账（[`crate::state::GoodLedger`]）。这样「粮食去哪了」只有一个答案：
//! 人吃、动物吃、做种子、磨面，都从同一本账里出，谁都做不出凭空多出来的粮。
//!
//! # 写什么
//!
//! 物质层三条（[`Mutation::FoundHerd`] / [`Mutation::SetHerdVitals`] / [`Mutation::RemoveHerd`]），
//! 货物账本一条（[`Mutation::SetGoodStock`]）。同一账本一个 tick 只写一次，否则会被 applier
//! 判成 [`crate::error::ApplyError::DuplicateWrite`]。

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, Grams, SchemaVersion, Stage, StateLens, SystemId,
    SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, Mutation};
use crate::error::SystemError;
use crate::labour::Trade;
use crate::material;
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};

/// 畜牧系统的编号。
pub const SYSTEM_ID: SystemId = SystemId::new(48);

/// 一天跑一次：家畜也是按天长的。
pub const RUN_EVERY_TICKS: u32 = 24;

/// 畜牧系统的节奏。
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 万分之一万：判定用的满值。
const BP_SCALE: u32 = 10_000;

/// 畜牧系统的静态描述。
///
/// 读地理（其实只用地点与地块）、社会（谁在当牧民）、物质层（牧场、畜群、品种目录）与货物账本；
/// 写物质层与市场。
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[
        StateLens::Physical,
        StateLens::Society,
        StateLens::Material,
        StateLens::Economy,
        StateLens::Meta,
    ],
    &[
        StateLens::Material,
        StateLens::Economy,
        StateLens::Narrative,
    ],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// 放牧、挤奶、剪毛、宰牲。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HusbandrySystem;

impl HusbandrySystem {
    /// 造一个系统。
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for HusbandrySystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // 同一地点的账本只落库一次，所以先在内存里合成。键是（地点，货）。
        let mut ledgers: BTreeMap<(EntityId, GoodId), GoodLedger> = BTreeMap::new();

        // ── 开群 ───────────────────────────────────────────────────────────
        let mut planned: u64 = 0;
        let locations: Vec<EntityId> = cx.state.physical.locations.keys().copied().collect();
        for location in locations {
            if !herder_at(cx.state, location) {
                continue;
            }
            let taken: Vec<EntityId> = cx
                .state
                .material
                .herds
                .values()
                .filter(|herd| herd.location == location)
                .map(|herd| herd.parcel)
                .collect();
            let pastures: Vec<EntityId> = cx
                .state
                .material
                .parcels_at(location)
                .into_iter()
                .filter(|parcel| parcel.kind == material::ParcelKind::PASTURE)
                .filter(|parcel| !taken.contains(&parcel.id))
                .map(|parcel| parcel.id)
                .collect();
            for pasture in pastures {
                let Some(breed) = choose_breed(cx.state, &mut ledgers, location) else {
                    continue;
                };
                let id = material::herd_id_after(cx.state, planned);
                planned = planned.saturating_add(1);
                out.push(Mutation::FoundHerd {
                    id,
                    location,
                    parcel: pasture,
                    breed,
                    head_count: cx.state.rules.herd_start_head,
                });
                charge_founding_feed(&mut ledgers, cx.state, location, breed);
            }
        }

        // ── 喂料、长膘、产出、繁殖与屠宰 ────────────────────────────────────
        let herds: Vec<material::Herd> = cx.state.material.herds.values().cloned().collect();
        for herd in herds {
            let Some(breed) = cx.state.material.catalog.breed(herd.breed).cloned() else {
                continue;
            };
            // 目录里的配方按货 id 存（GoodId，Grams），标定用的是裸码；这里换算一次。
            let feed = pairs(&breed.feed);
            let yields = pairs(&breed.yields);
            let daily = pairs(&breed.daily_yields);
            let fed = feed_herd(&mut ledgers, cx.state, &herd, &feed);
            let condition = material::condition_after(herd.condition_bp, fed);
            if condition.get() <= 0 {
                // 长期喂不饱，全群死光。这一条是「养不活就别养」的硬边界。
                out.push(Mutation::RemoveHerd { id: herd.id });
                // 死光也要留记录（JOB-0118）。事件按 aggregate 排在 herd 之前落库，地点读得到。
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event(
                        crate::material::EVENT_HERD_LOST,
                        SYSTEM_ID,
                        herd.id,
                        Vec::new(),
                    )?,
                });
                continue;
            }
            // 活体产出：奶、毛、蛋。
            for (good, per_head) in &daily {
                let grams = material::herd_yield_grams(*per_head, herd.head_count, fed, condition);
                if grams <= 0 {
                    continue;
                }
                let ledger = ledger_for(&mut ledgers, cx.state, herd.location, GoodId::new(*good));
                ledger.stock = Grams::new(ledger.stock.get().saturating_add(grams));
                ledger.produced_last = Grams::new(ledger.produced_last.get().saturating_add(grams));
            }
            // 变老、繁殖、屠宰。
            let mut head = herd.head_count;
            let age = herd.age_ticks.saturating_add(RUN_EVERY_TICKS);
            let capacity = herd_capacity_of(cx.state, &herd);
            if age >= breed.mature_ticks && head < capacity {
                let span = i32::try_from(BP_SCALE).unwrap_or(10_000);
                let roll = cx
                    .rng
                    .stream(herd.id, Purpose::Economy)
                    .next_u32_below(BP_SCALE)
                    .map_or(span, |roll| i32::try_from(roll).unwrap_or(span));
                if roll < breed.offspring_bp {
                    head = head.saturating_add(1);
                    // 添了口就记一笔，payload 是新生之后的总头数（JOB-0118）。
                    out.push(Mutation::AppendEvent {
                        draft: crate::material::material_event(
                            crate::material::EVENT_HERD_CALVED,
                            SYSTEM_ID,
                            herd.id,
                            head.to_le_bytes().to_vec(),
                        )?,
                    });
                }
            }
            if head > capacity {
                // 牧场装不下的部分宰掉：肉与皮进本地账本。
                let excess = head - capacity;
                for (good, per_head) in &yields {
                    let grams = per_head.saturating_mul(i64::from(excess));
                    if grams <= 0 {
                        continue;
                    }
                    let ledger =
                        ledger_for(&mut ledgers, cx.state, herd.location, GoodId::new(*good));
                    ledger.stock = Grams::new(ledger.stock.get().saturating_add(grams));
                    ledger.produced_last =
                        Grams::new(ledger.produced_last.get().saturating_add(grams));
                }
                head = capacity;
                // 出栏了，payload 是剩下还在圈里的头数（JOB-0118）。
                out.push(Mutation::AppendEvent {
                    draft: crate::material::material_event(
                        crate::material::EVENT_HERD_SLAUGHTERED,
                        SYSTEM_ID,
                        herd.id,
                        head.to_le_bytes().to_vec(),
                    )?,
                });
            }
            out.push(Mutation::SetHerdVitals {
                id: herd.id,
                head_count: head,
                condition_bp: condition,
                fed_bp: fed,
                age_ticks: age,
            });
        }

        // ── 落库 ───────────────────────────────────────────────────────────
        for ((location, good), ledger) in ledgers {
            let existing = existing_ledger(cx.state, location, good);
            if ledger.stock == existing.stock
                && ledger.produced_last == existing.produced_last
                && ledger.consumed_last == existing.consumed_last
            {
                continue;
            }
            out.push(Mutation::SetGoodStock {
                location,
                good,
                stock: ledger.stock,
                produced_last: ledger.produced_last,
                consumed_last: ledger.consumed_last,
            });
        }
        Ok(())
    }
}

/// 把目录里的（货 id，克）换算成标定用的（裸码，克）。
fn pairs(items: &[(GoodId, Grams)]) -> Vec<(u16, i64)> {
    items
        .iter()
        .map(|(good, grams)| (good.code(), grams.get()))
        .collect()
}

/// 一个地点的货物账本（读世界状态里的那一本）。
fn existing_ledger(state: &WorldState, location: EntityId, good: GoodId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&good))
        .copied()
        .unwrap_or_default()
}

/// 取（或建）内存里合成的那本账。
fn ledger_for<'a>(
    ledgers: &'a mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    state: &WorldState,
    location: EntityId,
    good: GoodId,
) -> &'a mut GoodLedger {
    ledgers
        .entry((location, good))
        .or_insert_with(|| existing_ledger(state, location, good))
}

/// 挑一种这里养得起、饲料也够的品种：按目录 id 升序取第一种，所以结果只取决于状态。
///
/// 这条规矩与开田挑作物同源：仿真不给「哪个品种好吃」的判断，只给一个稳定可重放的顺序。
fn choose_breed(
    state: &WorldState,
    ledgers: &mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    location: EntityId,
) -> Option<u16> {
    let head = i64::from(state.rules.herd_start_head);
    for breed in &state.material.catalog.breeds {
        let affordable = breed.feed.iter().all(|(good, grams)| {
            let need = grams
                .get()
                .saturating_mul(head)
                .saturating_mul(state.rules.herd_found_feed_grams);
            let stock = ledger_for(ledgers, state, location, *good).stock.get();
            stock >= need
        });
        if affordable {
            return Some(breed.id);
        }
    }
    None
}

/// 开群时从账本里扣垫底的饲料：每头 [`material::HERD_FOUND_FEED_GRAMS`] 克。
fn charge_founding_feed(
    ledgers: &mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    state: &WorldState,
    location: EntityId,
    breed: u16,
) {
    let Some(def) = state.material.catalog.breed(breed) else {
        return;
    };
    let head = i64::from(state.rules.herd_start_head);
    for (good, grams) in &def.feed {
        let need = grams
            .get()
            .saturating_mul(head)
            .saturating_mul(state.rules.herd_found_feed_grams);
        let ledger = ledger_for(ledgers, state, location, *good);
        ledger.stock = Grams::new(ledger.stock.get().saturating_sub(need));
    }
}

/// 给一群料，返回吃到几分饱（千分），并把这顿料从账本里扣掉。
///
/// 吃几分饱取「每种料各自能供上的最小比例」：一种料不够，这群就算没吃饱。
fn feed_herd(
    ledgers: &mut BTreeMap<(EntityId, GoodId), GoodLedger>,
    state: &WorldState,
    herd: &material::Herd,
    feed: &[(u16, i64)],
) -> BasisPoints {
    let need = material::herd_feed_per_day(feed, herd.head_count);
    let mut fed = i64::from(BasisPoints::HUNDRED_PERCENT.get());
    for (good, grams) in &need {
        if *grams <= 0 {
            continue;
        }
        let stock = ledger_for(ledgers, state, herd.location, GoodId::new(*good))
            .stock
            .get();
        let ratio = stock.saturating_mul(10_000) / *grams;
        fed = fed.min(ratio.clamp(0, 10_000));
    }
    let fed_bp = i32::try_from(fed).unwrap_or(0);
    // 按吃饱程度折算实际吃掉多少：吃不饱就按比例少吃，不会把账本吃穿。
    for (good, grams) in &need {
        let take = grams.saturating_mul(fed) / 10_000;
        if take <= 0 {
            continue;
        }
        let ledger = ledger_for(ledgers, state, herd.location, GoodId::new(*good));
        ledger.stock = Grams::new(ledger.stock.get().saturating_sub(take));
        ledger.consumed_last = Grams::new(ledger.consumed_last.get().saturating_add(take));
    }
    BasisPoints::new(fed_bp)
}

/// 一群占的牧场能养几头。
fn herd_capacity_of(state: &WorldState, herd: &material::Herd) -> u32 {
    state
        .material
        .parcels
        .get(&herd.parcel)
        .map_or(1, |parcel| {
            material::herd_capacity_heads(parcel.area_bp, &state.rules)
        })
}

/// 这个地点今天有没有牧民上工。
fn herder_at(state: &WorldState, location: EntityId) -> bool {
    state.society.beings.values().any(|being| {
        being.alive
            && being.location == location
            && state
                .society
                .roles
                .get(&being.id)
                .is_some_and(|role| role.trade == Trade::HERDER)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use world_domain::{EntityKind, Money, Tick};

    use super::*;
    use crate::labour::Role;
    use crate::material::{Herd, Parcel, ParcelKind};
    use crate::state::{Being, Location, Market, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("测试用的实体 id")
    }

    fn place() -> EntityId {
        id(EntityKind::Location, 1)
    }

    fn pasture(counter: u128) -> Parcel {
        Parcel {
            id: id(EntityKind::Parcel, counter),
            location: place(),
            kind: ParcelKind::PASTURE,
            area_bp: BasisPoints::new(2_000),
            holder: None,
            rent_bp: BasisPoints::new(0),
            improved_bp: BasisPoints::new(0),
            arrears_days: 0,
        }
    }

    fn state_with(parcels: Vec<Parcel>, grain: i64) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut market = Market::new(place());
        market.goods.insert(
            GoodId::GRAIN,
            GoodLedger {
                stock: Grams::new(grain),
                produced_last: Grams::ZERO,
                consumed_last: Grams::ZERO,
                price: Money::ZERO,
            },
        );
        let markets = BTreeMap::from([(place(), market)]);
        let mut state = WorldState {
            physical: Physical {
                celestial: Default::default(),
                primary_planet: None,
                regions: BTreeMap::from([(
                    region_id,
                    Region {
                        id: region_id,
                        name: "here".to_owned(),
                        climate_code: 6,
                        food_capacity: Grams::new(1_000),
                        x: 0,
                        y: 0,
                    },
                )]),
                locations: BTreeMap::from([(
                    place(),
                    Location {
                        id: place(),
                        region: region_id,
                        name: "site".to_owned(),
                        food_stock: Grams::new(1_000),
                        food_capacity: Grams::new(1_000),
                        regen_per_tick: Grams::new(1),
                    },
                )]),
                cities: std::collections::BTreeMap::new(),
            },
            ..WorldState::default()
        };
        for parcel in parcels {
            state.material.parcels.insert(parcel.id, parcel);
        }
        state.economy.markets = markets;
        state
    }

    fn add_herd(
        state: &mut WorldState,
        counter: u128,
        head_count: u32,
        condition: i32,
    ) -> EntityId {
        let herd_id = id(EntityKind::Herd, counter);
        let herd = Herd {
            id: herd_id,
            location: place(),
            parcel: id(EntityKind::Parcel, counter),
            breed: 0,
            head_count,
            condition_bp: BasisPoints::new(condition),
            fed_bp: BasisPoints::new(0),
            age_ticks: 0,
        };
        state.material.herds.insert(herd_id, herd);
        herd_id
    }

    fn employ_herder(state: &mut WorldState) {
        let being = id(EntityKind::Being, 1);
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "herder".to_owned(),
                location: place(),
                hunger: BasisPoints::new(0),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
        state.society.roles.insert(
            being,
            Role {
                trade: Trade::HERDER,
                ..Role::default()
            },
        );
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
        HusbandrySystem::new()
            .run(&context(state), &mut changes)
            .expect("畜牧系统能跑");
        changes.as_slice().to_vec()
    }

    fn stock_of(changes: &[Mutation], good: GoodId) -> Option<Grams> {
        changes.iter().rev().find_map(|mutation| match mutation {
            Mutation::SetGoodStock {
                good: written,
                stock,
                ..
            } if *written == good => Some(*stock),
            _ => None,
        })
    }

    fn vitals_of(changes: &[Mutation]) -> Option<(u32, BasisPoints, BasisPoints, u32)> {
        changes.iter().find_map(|mutation| match mutation {
            Mutation::SetHerdVitals {
                head_count,
                condition_bp,
                fed_bp,
                age_ticks,
                ..
            } => Some((*head_count, *condition_bp, *fed_bp, *age_ticks)),
            _ => None,
        })
    }

    #[test]
    fn a_pasture_with_a_herder_gets_a_herd() {
        // 有牧场、有牧民、账本里又有垫底料，就该开出一群，并扣掉三头二十 五天的垫底料。
        // 垫底料按「每头每天的口粮 × 头数 × 二十五天」算，所以一千克只够养活价最便宜的羊。
        let mut state = state_with(vec![pasture(1)], 1_000);
        employ_herder(&mut state);
        let changes = run(&state);
        let found: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::FoundHerd {
                    breed,
                    head_count,
                    parcel,
                    ..
                } => Some((*breed, *head_count, *parcel)),
                _ => None,
            })
            .collect();
        assert_eq!(found.len(), 1, "一块空牧场开一群");
        assert_eq!(found[0].0, 1, "一千克只够养羊（一天十二克），牛要一千五");
        assert_eq!(found[0].1, material::HERD_START_HEAD);
        assert_eq!(found[0].2, id(EntityKind::Parcel, 1));
        // 三头乘十二克乘二十五天：垫底料九百克，从谷物账本里扣。
        let grain = stock_of(&changes, GoodId::GRAIN).expect("垫底料要落库");
        assert_eq!(grain, Grams::new(100));
    }

    #[test]
    fn a_richer_larder_keeps_cattle() {
        // 账本厚一点就养得起牛：目录顺序是牛在先，所以这里第一顺位就是牛。
        let mut state = state_with(vec![pasture(1)], 3_000);
        employ_herder(&mut state);
        let changes = run(&state);
        let found: Vec<u16> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::FoundHerd { breed, .. } => Some(*breed),
                _ => None,
            })
            .collect();
        assert_eq!(found, vec![0], "三千克够养牛");
    }

    #[test]
    fn a_pasture_without_a_herder_stays_empty() {
        // 地是地，人是人：没有牧民就没人开群，与「没有农夫不收田」同一条道理。
        let state = state_with(vec![pasture(1)], 1_000);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::FoundHerd { .. })),
            "没有牧民就不开群"
        );
    }

    #[test]
    fn a_fed_herd_gains_condition_and_milks() {
        // 三头牛一天吃六十克，谷子够，吃到满饱：体况从八千涨到八千五，产奶按两个乘数折算。
        let mut state = state_with(vec![pasture(1)], 1_000);
        let herd = add_herd(&mut state, 1, 3, 8_000);
        let changes = run(&state);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::RemoveHerd { id } if *id == herd))
        );
        let (head, condition, fed, age) = vitals_of(&changes).expect("喂完要落一次体况");
        assert_eq!(head, 3);
        assert_eq!(fed, BasisPoints::new(10_000));
        assert_eq!(condition, BasisPoints::new(8_500));
        assert_eq!(age, RUN_EVERY_TICKS);
        // 八百克奶乘三头满饱乘体况八千五：二千零四十克。
        assert_eq!(stock_of(&changes, GoodId::MILK), Some(Grams::new(2_040)));
        assert_eq!(stock_of(&changes, GoodId::GRAIN), Some(Grams::new(940)));
    }

    #[test]
    fn a_hungry_herd_loses_condition_and_yields_nothing() {
        // 账本里一粒粮也没有：吃不饱就按比例少吃，一口没有就不出奶。
        let mut state = state_with(vec![pasture(1)], 0);
        add_herd(&mut state, 1, 3, 8_000);
        let changes = run(&state);
        let (head, condition, fed, _) = vitals_of(&changes).expect("饿着也要落一次体况");
        assert_eq!(head, 3);
        assert_eq!(fed, BasisPoints::new(0));
        assert_eq!(condition, BasisPoints::new(7_500), "饿一天掉五百点");
        assert_eq!(stock_of(&changes, GoodId::MILK), None, "没料就没奶");
    }

    #[test]
    fn a_herd_that_starves_to_zero_disappears() {
        // 体况已经是两百五十点，再饿一天就归零：全群死光，落在物质层的是移除。
        let mut state = state_with(vec![pasture(1)], 0);
        let herd = add_herd(&mut state, 1, 3, 250);
        let changes = run(&state);
        assert!(
            changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::RemoveHerd { id } if *id == herd)),
            "体况归零的群要被移除"
        );
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetHerdVitals { .. })),
            "移除的群不再写体况"
        );
        // 死光也要在编年里留一笔（JOB-0118）。
        assert!(recorded(&changes).contains(&crate::material::EVENT_HERD_LOST.to_owned()));
    }

    /// 这一批变更里记了哪些事件（JOB-0118 起物质系统也发事件）。
    fn recorded(changes: &[Mutation]) -> Vec<String> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft.kind.as_str().to_owned()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_pasture_over_capacity_slaughters_the_excess() {
        // 两千份额的牧场养四头；放了六头就宰掉两头，肉与皮进本地账本。
        let mut state = state_with(vec![pasture(1)], 1_000);
        add_herd(&mut state, 1, 6, 8_000);
        let changes = run(&state);
        let (head, ..) = vitals_of(&changes).expect("宰完要落一次体况");
        assert_eq!(head, 4, "超出的头数被宰掉");
        assert_eq!(stock_of(&changes, GoodId::BEEF), Some(Grams::new(8_000)));
        assert_eq!(stock_of(&changes, GoodId::HIDE), Some(Grams::new(2_400)));
        // 出栏要记一笔，payload 是剩下还在圈里的头数（JOB-0118）。
        let payload = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::AppendEvent { draft }
                    if draft.kind.as_str() == crate::material::EVENT_HERD_SLAUGHTERED =>
                {
                    Some(draft.payload.as_bytes().to_vec())
                }
                _ => None,
            })
            .expect("出栏要记一笔");
        let left = u32::from_le_bytes(payload.as_slice().try_into().expect("四字节"));
        assert_eq!(left, 4);
    }

    #[test]
    fn two_pastures_never_share_one_herd() {
        // 一块牧场只养一群：已经有群的那块地不会再开，空着的那块才开。
        let mut state = state_with(vec![pasture(1), pasture(2)], 1_000);
        employ_herder(&mut state);
        add_herd(&mut state, 1, 3, 8_000);
        let changes = run(&state);
        let found: Vec<EntityId> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::FoundHerd { parcel, .. } => Some(*parcel),
                _ => None,
            })
            .collect();
        assert_eq!(found, vec![id(EntityKind::Parcel, 2)]);
    }
}
