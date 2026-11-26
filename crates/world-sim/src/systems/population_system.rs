//! Population: births, and only births.
//!
//! Every [`RUN_EVERY_TICKS`] ticks, each location may gain beings. A birth costs grain out of
//! that location's [`GoodId::GRAIN`](crate::state::GoodId::GRAIN) ledger and is paid for in the
//! same change set, so a tick either provisions the child or refuses the birth: there is no
//! state in which a being exists and the grain was never spent.
//!
//! # The caps
//!
//! Births are limited by four independent ceilings, all of them ordinary integers:
//!
//! | ceiling | constant | reads |
//! |---------|----------|-------|
//! | residents | [`BREEDING_RESIDENTS`] | at least two living beings must stand there |
//! | carrying capacity | [`GRAIN_CAPACITY_PER_RESIDENT`] | `Location::food_capacity / 8` |
//! | food budget | [`GRAIN_PER_NEW_BEING`] | this location's grain `stock / 73` |
//! | rate | [`MAX_BIRTHS_PER_LOCATION_PER_RUN`] | at most four per location per run |
//!
//! The first is the *floor* that makes the carrying capacity a real ceiling. A birth is a
//! being that already exists somewhere (see [`BREEDING_RESIDENTS`]); the land cannot mint
//! residents out of nobody, and a location whose residents have all left or died has no
//! population to reproduce, however much `room` its `food_capacity` would allow. Without it the
//! seat cap is not a cap at all: every being born in an empty valley walks away on the next
//! tick, the valley's `residents` returns to zero, and the same `room` is spent again on the
//! next run — a population printer rather than a carrying capacity.
//!
//! The first is the long-run ceiling — how many residents the land can hold at sixteen grams of
//! standing harvest capacity each. The second is the short-run one: a birth is only affordable
//! while there is grain in the ledger *now*, which is what makes the population curve food
//! limited rather than a pure function of the map. The third keeps one run from filling a whole
//! valley in a single tick, so a food surplus is spent over many runs instead of one.
//!
//! Both gram constants are policy, not measurement: they are the conversion this slice chooses
//! between "the land grows this much" and "this many people". They are named and documented so
//! the choice is reviewable, not buried in an expression.
//!
//! # What it writes
//!
//! One [`Mutation::AddBeing`] per birth, with the id derived by
//! [`crate::society::being_id_after`] from the beings already in
//! [`crate::state::Society::beings`] — never a counter, a hash or a clock — plus one
//! [`Mutation::SetGoodStock`] per location that paid for births. The provisioning is added to
//! the ledger's `consumed_last` flow, because the grain did leave the market and a ledger that
//! hides it cannot be audited. `produced_last` and `price` are passed through untouched: this
//! system produces neither.
//!
//! # What it does not write
//!
//! A newborn is born `alive`, and this system has no path that sets `alive` to `false`. Death
//! stays owned by [`crate::systems::needs_system`]: population growth is additive, and the only
//! subtraction in the world remains starvation.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, Cadence, EntityId, EventActor, Grams, KindId, Money, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor,
};
use world_rng::Purpose;

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::inheritance;
use crate::society::{
    NAME_SYLLABLES, NAME_SYLLABLES_PER_NAME, being_id_after, compose_name, population_at,
};
use crate::state::{GoodId, GoodLedger, WorldState};
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_BORN;

/// Identifier of the population system.
pub const SYSTEM_ID: SystemId = SystemId::new(11);

/// How often births are considered, in ticks: once a day at the default clock.
pub const RUN_EVERY_TICKS: u32 = 24;

/// Cadence of the population system.
pub const CADENCE: Cadence = match Cadence::every(RUN_EVERY_TICKS) {
    Ok(cadence) => cadence,
    Err(_) => Cadence::EVERY_TICK,
};

/// 添一个人要从本地市场拿出多少谷，单位**公斤**（食物的一单位就是一公斤，见
/// [`crate::economy::GoodSpec::mass_kg_per_unit`]）。
///
/// 这是**垫底口粮**，不是价钱：一个新生儿先要有一段时间的饭才活得下来，所以一次生育必须由
/// 真实余粮背书，而不是「来了第一把谷就生」。
///
/// # 1:1 重标（R9 第二阶段）
///
/// 旧值 64，注释写的是「64 克，约等于每天 4 克的两周口粮」——那是食物还叫「克」的年代。
/// 食物的一单位改成公斤之后（JOB-0099），同一个 64 就悄悄变成了 **64 公斤**，是原意的一千倍。
/// R9 第二阶段按同一句话重算：
///
/// ```text
/// 一人一天的谷口粮 = 0.2 公斤   （产量锚点：85.7 吨/年 ÷ 1,428 人 ÷ 365 日，见 HUNGER_PER_TICK）
/// 头一年           = 365 日
/// 一次生育垫底     = 0.2 × 365 = 73 公斤
/// ```
///
/// 一年而不是两周：新生儿在第一年里**不产出任何粮食**，全靠存量供养；两周的垫底粮只够他
/// 活到下一次收成之前，那不是「由真实余粮背书」，而是「谁先抢到一把谷谁就生」。一年这个
/// 口径与产量锚点是同一把尺子——这块地一年的产量正好养得起 1,428 人一年，所以「多一个人」
/// 在账上就是「多一份一年的口粮」。
///
/// 它同时保住了这个常数原本的设计意图：生育必须由**真实余粮**付费，而不是由第一把谷付费。
/// 73 公斤对 600 公斤的目标库存意味着一个市场一次最多添 8 个人；接生的速度因此重新由粮食
/// 决定，而不是由每轮四个的速率上限决定。
pub const GRAIN_PER_NEW_BEING: Grams = Grams::new(73);

/// 一块地要留住一个常住居民，需要多少常备谷容量，单位**公斤**。
///
/// 一个地点的长期人口上限是 `Location::food_capacity / GRAIN_CAPACITY_PER_RESIDENT` 人。
/// 这个数故意**远低于** [`GRAIN_PER_NEW_BEING`]：地能*容*下的人比一次收成能*供*起的人多，
/// 山谷才会慢慢填满，而不是碰上好年成就一季生满。
///
/// # 1:1 重标（R9 第二阶段）
///
/// 旧值 16 是模型自洽值，唯一依据是「比 64 小四倍」。R9 第一阶段把 `food_capacity` 从
/// 「200 + 降水」改成「两天的产量」（800 mm 的地点 587 公斤），这个 16 没跟着动，于是
/// 上限掉到 `587 / 16 = 36` 人，而每个地点实际住 71 人——**容量判据判定所有地点都超载，
/// 生育全停**（六臂 births 全部归零）。
///
/// 正确的算法只有一步：把容量换算回**天数**，再乘 1:1 的人均口粮。
///
/// ```text
/// food_capacity = 2 天的产量                 （app-api::materialise::food_capacity_of）
/// 一人一天的谷口粮 = 0.2 公斤                （见 needs_system::HUNGER_PER_TICK）
/// 一块地的常备存粮要够全体居民吃一个农时 40 天   （设计默认，见下）
/// 每个居民需要的常备容量 = 0.2 × 40 = 8 公斤
/// ```
///
/// 40 天是**设计默认**，没有一手来源：它的意思是「这块地的常备存粮在下一个农时到来之前
/// 不必外购」。它的量级由旧值锚定——旧模型 `1,000 / 16 = 62` 座对每地点 71 人是有余量的，
/// 新值 `587 / 8 = 73` 座对同样的 71 人是同一个形状：地能容下的人与现有的人几乎相等，
/// `room` 是个位数。于是人口上限由**土地**而不是由生育速率决定，一个地点满员约 73 人、
/// 十四个地点约 1,022 人。
///
/// # 为什么不是把 `food_capacity` 改成年产量（brief 的甲案）
///
/// `food_capacity` 同时被 `agriculture_system` 当**产量速率**读（每 12 tick 收
/// `food_capacity / 4`）。改成一年产量会让日产量直接乘 365，一块地一天收 99 吨——那正是
/// brief 明令不许退让的 1:1 锚点。所以走**乙案**：容量保持「两天存量」，改的是每人常备量。
///
/// 它与 [`GRAIN_PER_NEW_BEING`]（73 公斤）的关系也保住了原设计意图：地能*容*下的人
/// （`food_capacity / 4`，800 mm 的地点 146 人）远多于一次收成能*供*起的人（`stock / 73`，
/// 600 公斤的余粮只够 8 人），山谷因此慢慢填满，而不是一季生满。
pub const GRAIN_CAPACITY_PER_RESIDENT: Grams = Grams::new(8);

/// Most births one location may have in one run.
///
/// A rate limit, not a capacity: without it the first grain surplus of a fertile valley would
/// be converted into a whole generation in a single tick.
pub const MAX_BIRTHS_PER_LOCATION_PER_RUN: u32 = 4;

/// Residents a location needs before it can grow: two.
///
/// This is the floor under the carrying capacity, and it is what makes the capacity a ceiling
/// of the *land* rather than of a single change set. A birth is not created next to a granary;
/// it is created out of the people already living there, so a location with nobody on it (or
/// with a single resident) cannot grow no matter how much grain has piled up in its ledger or
/// how much `room` its `food_capacity` would allow.
///
/// Two is the smallest honest number: it takes a pair to have a child. It is deliberately equal
/// to [`crate::cognition::SOCIAL_MIN_ALIVE_AT_LOCATION`] — the smallest crowd this world still
/// calls social — but the two constants answer different questions (who can reproduce vs. who
/// can socialize) and are kept separate so neither can drift silently with the other.
pub const BREEDING_RESIDENTS: u32 = 2;

/// Hunger a newborn starts with: none.
pub const NEWBORN_HUNGER: BasisPoints = BasisPoints::new(0);

/// Energy a newborn starts with: full.
pub const NEWBORN_ENERGY: BasisPoints = BasisPoints::HUNDRED_PERCENT;

/// The good a birth is paid for in.
pub const GOOD: GoodId = GoodId::GRAIN;

/// The size of the `being.born` event payload in bytes: `tick(8) newborn(16)`.
///
/// The subject of the event is the **location** the being is born in, not the being: the
/// applier only accepts an event subject that already exists in the pre-tick state, and a
/// being born this tick does not. The payload therefore carries the newborn's raw
/// [`world_domain::EntityId`] (16 little-endian bytes) next to the tick.
pub const BIRTH_PAYLOAD_LEN: usize = 24;

/// Number of syllables drawn per newborn name.
const SYLLABLE_COUNT: u32 = NAME_SYLLABLES.len() as u32;

/// Static description of the population system.
///
/// It reads the physical world for the carrying capacity of each location, the economy for the
/// grain a birth has to be paid for, and the society for who already lives there; it writes the
/// society (one new being per birth) and the economy (the grain those births consumed).
///
/// 出生时要给孩子一笔钱（JOB-0111）：不能凭空印，只能从同地点育龄长辈的钱包里分出一小笔
/// （[crate::inheritance::newborn_gift]）。所以它读 Economy 的钱包表，也写钱包表——但只写
/// 两个已有钱包：长辈的（扣）与新生儿的（进），总量一分不增。
///
/// It also writes [`StateLens::Narrative`]: every birth appends a `being.born` event. The
/// subject is the birth location, because the newborn does not exist in the pre-tick state and
/// the applier refuses an event about a dangling entity; the newborn's id travels in the
/// payload instead (see [`BIRTH_PAYLOAD_LEN`]).
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Physical, StateLens::Economy, StateLens::Society],
    &[StateLens::Society, StateLens::Economy, StateLens::Narrative],
    CADENCE,
    SchemaVersion::CURRENT,
    false,
);

/// Grows the population by provisioning births.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PopulationSystem;

impl PopulationSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for PopulationSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        // How many births this run has already claimed. The id itself is derived from the state
        // (see [`crate::society::being_id_after`]); this offset only keeps the births of one
        // change set dense, and dies with the run.
        let mut births = 0_u64;
        // 每个长辈这一 tick 一共要给出多少（JOB-0111）。一个地点一天可能生好几个，若每个
        // 孩子都对着父母的原始余额算，父母会被写成好几笔、applier 直接判重复写；所以先在
        // 这里累加，run 末尾统一写一次。
        let mut gifts: BTreeMap<EntityId, Money> = BTreeMap::new();

        for (location_id, location) in &cx.state.physical.locations {
            let residents = population_at(cx.state, *location_id);
            // 能生的人不是「有人住」而是「有育龄的人住」：孩子和过了育龄的人不生（JOB-0101）。
            let breeders = crate::aging::fertile_at(cx.state, *location_id);
            // The land cannot mint residents: a location with fewer than a breeding pair on it
            // has no one to grow from, so the `room` its food capacity would allow is not spent.
            if breeders < usize::try_from(cx.state.rules.breeding_residents).unwrap_or(usize::MAX) {
                continue;
            }
            let ledger = existing_ledger(cx.state, *location_id);
            let room = capacity_for(location.food_capacity).saturating_sub(residents);
            if room == 0 {
                continue;
            }
            let count = room
                .min(affordable_births(ledger.stock))
                .min(MAX_BIRTHS_PER_LOCATION_PER_RUN);
            if count == 0 {
                continue;
            }

            // 谁掏这一笔：同地点、活着、还在育龄的人，按 id 升序（BTreeMap 的遍历序，
            // 确定性由此而来）。第 k 个孩子由第 k % 人数 位长辈出钱，一家连生几个也不至于
            // 全压在同一个人的钱包上。
            let parents: Vec<EntityId> = cx
                .state
                .society
                .beings
                .values()
                .filter(|being| {
                    being.alive
                        && being.location == *location_id
                        && crate::aging::is_fertile(cx.state, being.id)
                })
                .map(|being| being.id)
                .collect();

            for slot in 0..count {
                let id = being_id_after(cx.state, births);
                let name = newborn_name(cx, id)?;
                out.push(Mutation::AddBeing {
                    id,
                    name,
                    location: *location_id,
                    hunger: NEWBORN_HUNGER,
                    energy: NEWBORN_ENERGY,
                });
                // 孩子的那一笔由长辈给：读长辈当前余额，减掉本 tick 已经给出去的，
                // 按十分之一且封顶算。长辈一分没有，孩子就拿零文——不印钞。
                if !parents.is_empty() {
                    let parent = parents[usize::try_from(slot).unwrap_or(0) % parents.len()];
                    let purse = cx
                        .state
                        .economy
                        .purses
                        .get(&parent)
                        .copied()
                        .unwrap_or(Money::ZERO);
                    let already = gifts.get(&parent).copied().unwrap_or(Money::ZERO);
                    let left = Money::new(purse.get().saturating_sub(already.get()).max(0));
                    let gift = inheritance::newborn_gift(left);
                    if gift.get() > 0 {
                        gifts.insert(parent, Money::new(already.get().saturating_add(gift.get())));
                        out.push(Mutation::SetBeingPurse { id, value: gift });
                    }
                }
                // The birth record. One event per being, so the chronicle's `births` field is
                // the count of beings born and not the count of locations that had a birth.
                let kind = KindId::new(EVENT_KIND_BEING_BORN).map_err(|source| {
                    SystemError::InvalidChange {
                        system: SYSTEM_ID,
                        detail: source.to_string(),
                    }
                })?;
                let mut payload = Vec::with_capacity(BIRTH_PAYLOAD_LEN);
                payload.extend_from_slice(&cx.tick.get().to_le_bytes());
                payload.extend_from_slice(&id.raw().to_le_bytes());
                out.push(Mutation::AppendEvent {
                    draft: EventDraft::new(kind, EventActor::System(SYSTEM_ID), *location_id)
                        .with_payload(Payload::new(payload)),
                });
                births = births.saturating_add(1);
            }

            let cost = Grams::new(GRAIN_PER_NEW_BEING.get().saturating_mul(i64::from(count)));
            let stock = Grams::new(ledger.stock.get().saturating_sub(cost.get()).max(0));
            let consumed = Grams::new(ledger.consumed_last.get().saturating_add(cost.get()));
            out.push(Mutation::SetGoodStock {
                location: *location_id,
                good: GOOD,
                stock,
                produced_last: ledger.produced_last,
                consumed_last: consumed,
            });
        }

        // 长辈的钱包：一 tick 一个人只写一次，读原始余额减去这一 tick 给出去的总数。
        for (parent, given) in gifts {
            let purse = cx
                .state
                .economy
                .purses
                .get(&parent)
                .copied()
                .unwrap_or(Money::ZERO);
            out.push(Mutation::SetBeingPurse {
                id: parent,
                value: Money::new(purse.get().saturating_sub(given.get()).max(0)),
            });
        }
        Ok(())
    }
}

/// How many residents `food_capacity` can hold at [`GRAIN_CAPACITY_PER_RESIDENT`] each.
///
/// This is the one place the map's standing harvest capacity is converted into people, so it is
/// public: [`crate::systems::movement_system`] asks the same question when it decides whether a
/// being may walk into a location, and a movement rule that invented its own ceiling would let
/// beings settle somewhere the birth rule considers full.
#[must_use]
pub fn capacity_for(food_capacity: Grams) -> u32 {
    let per_resident = GRAIN_CAPACITY_PER_RESIDENT.get().max(1);
    let residents = food_capacity.get().max(0) / per_resident;
    u32::try_from(residents).unwrap_or(u32::MAX)
}

/// How many births `stock` grams can pay for at [`GRAIN_PER_NEW_BEING`] each.
fn affordable_births(stock: Grams) -> u32 {
    let cost = GRAIN_PER_NEW_BEING.get().max(1);
    let births = stock.get().max(0) / cost;
    u32::try_from(births).unwrap_or(u32::MAX)
}

/// The grain ledger `location` currently has, or an empty one.
fn existing_ledger(state: &WorldState, location: EntityId) -> GoodLedger {
    state
        .economy
        .markets
        .get(&location)
        .and_then(|market| market.goods.get(&GOOD))
        .copied()
        .unwrap_or_default()
}

/// Composes a name for the newborn `id`.
///
/// The stream is keyed by the new being's own id, so the name is a pure function of
/// `(world_seed, tick, system, entity, purpose)` and two runs of the same world agree on it
/// without the name ever being stored as an input.
fn newborn_name(cx: &SystemContext<'_>, id: EntityId) -> Result<String, SystemError> {
    let mut stream = cx.rng.stream(id, Purpose::Name);
    let mut syllables = [0u32; NAME_SYLLABLES_PER_NAME];
    for slot in &mut syllables {
        *slot = stream
            .next_u32_below(SYLLABLE_COUNT)
            .map_err(|source| SystemError::Rng {
                system: SYSTEM_ID,
                source,
            })?;
    }
    Ok(compose_name(&syllables))
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityKind, Tick};

    use super::*;
    use crate::state::{Being, Location, Market, Physical, Region};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    /// A test location with no physical food stock: births are paid out of the market, not here.
    fn location(id: EntityId, region: EntityId, capacity: i64) -> Location {
        Location {
            id,
            region,
            name: "L".to_owned(),
            food_stock: Grams::ZERO,
            food_capacity: Grams::new(capacity),
            regen_per_tick: Grams::ZERO,
        }
    }

    /// One world with `count` locations of `capacity` grams, all holding `grain` grams, and
    /// `residents` beings at the first location.
    ///
    /// The residents get ids `1..=residents`, which is what makes the next birth id derivable:
    /// see [`crate::society::next_being_id`].
    fn state(count: usize, capacity: i64, grain: i64, residents: u32) -> WorldState {
        let region_id = id(EntityKind::Region, 1);
        let mut state = WorldState {
            physical: Physical {
                primary_planet: None,
                regions: [(
                    region_id,
                    Region {
                        id: region_id,
                        name: "R".to_owned(),
                        climate_code: 8,
                        food_capacity: Grams::new(capacity),
                        x: 0,
                        y: 0,
                    },
                )]
                .into_iter()
                .collect(),
                locations: (1..=count)
                    .map(|index| {
                        let location_id = id(
                            EntityKind::Location,
                            u128::try_from(index).expect("small index"),
                        );
                        (location_id, location(location_id, region_id, capacity))
                    })
                    .collect(),
            },
            ..WorldState::default()
        };
        for location_id in state.physical.locations.keys().copied().collect::<Vec<_>>() {
            let mut market = Market::new(location_id);
            market.goods.insert(
                GOOD,
                GoodLedger {
                    stock: Grams::new(grain),
                    ..GoodLedger::default()
                },
            );
            state.economy.markets.insert(location_id, market);
        }
        let first = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("at least one location");
        for counter in 1..=u128::from(residents) {
            let being_id = id(EntityKind::Being, counter);
            state.society.beings.insert(
                being_id,
                Being {
                    id: being_id,
                    name: format!("being {counter}"),
                    location: first,
                    hunger: BasisPoints::new(0),
                    energy: BasisPoints::HUNDRED_PERCENT,
                    alive: true,
                },
            );
        }
        state
    }

    fn context(state: &WorldState, tick: u64) -> SystemContext<'_> {
        SystemContext {
            state,
            tick: Tick::new(tick),
            rng: crate::system::RngScope::new(state.meta.world_seed, SYSTEM_ID, Tick::new(tick)),
            events: &[],
        }
    }

    fn run(state: &WorldState, tick: u64) -> ChangeSet {
        let mut changes = ChangeSet::new();
        PopulationSystem::new()
            .run(&context(state, tick), &mut changes)
            .expect("population run");
        changes
    }

    fn births(changes: &ChangeSet) -> Vec<(EntityId, EntityId)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AddBeing {
                    id,
                    location,
                    hunger,
                    energy,
                    ..
                } => {
                    assert_eq!(*hunger, NEWBORN_HUNGER, "a newborn starts unhungry");
                    assert_eq!(*energy, NEWBORN_ENERGY, "a newborn starts rested");
                    Some((*id, *location))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_breeding_pair_rule_decides_whether_a_place_grows() {
        // 默认要一对育龄居民才生：一个人守着满仓粮食也不会添丁。
        let lonely = state(1, 1_600, 128, 1);
        assert!(
            births(&run(&lonely, 24)).is_empty(),
            "一个人不算一对，地不会自己添人"
        );
        // 把门槛降到一个人，同一个人口就开始生了。
        let mut one = state(1, 1_600, 128, 1);
        one.rules.breeding_residents = 1;
        assert!(!births(&run(&one, 24)).is_empty(), "门槛降到一人之后就能生");
        // 反过来把门槛抬到三个人：两个人也不生。
        let pair = state(1, 1_600, 128, 2);
        assert!(!births(&run(&pair, 24)).is_empty(), "默认两人可生");
        let mut crowded = state(1, 1_600, 128, 2);
        crowded.rules.breeding_residents = 3;
        assert!(births(&run(&crowded, 24)).is_empty(), "门槛抬到三人就不生");
    }

    #[test]
    fn every_birth_emits_a_birth_event_at_the_location() {
        // A location grows only from the residents already on it (BREEDING_RESIDENTS), so the
        // valley starts with a breeding pair and the grain funds two more beings.
        let state = state(1, 1_600, 146, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        let location = id(EntityKind::Location, 1);
        let born = births(&changes);
        assert_eq!(born.len(), 2);

        let drafts: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .collect();
        assert_eq!(drafts.len(), born.len(), "one event per birth, no more");

        for draft in &drafts {
            assert_eq!(draft.kind.as_str(), EVENT_KIND_BEING_BORN);
            // The newborn does not exist yet in the pre-tick state, so the event is filed
            // against the place it was born into.
            assert_eq!(draft.subject, location, "the subject is the birthplace");
            assert_eq!(
                draft.payload.as_bytes().len(),
                BIRTH_PAYLOAD_LEN,
                "tick(8) id(16)"
            );
            assert_eq!(
                u64::from_le_bytes(draft.payload.as_bytes()[0..8].try_into().expect("8")),
                24,
                "the payload carries the tick of birth"
            );
            let carried =
                u128::from_le_bytes(draft.payload.as_bytes()[8..24].try_into().expect("16"));
            assert!(
                born.iter().any(|(id, _)| id.raw() == carried),
                "the payload names the newborn {carried}, one of {:?}",
                born.iter().map(|(id, _)| id.raw()).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_birth_deducts_its_grain_cost() {
        // 146 公斤谷按每人 73 公斤的垫底粮正好供两个孩子，地也容得下他们。
        let state = state(1, 1_600, 146, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert_eq!(
            births(&changes).len(),
            2,
            "146 kg funds exactly two births at 73 kg each"
        );
        let paid: Vec<_> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetGoodStock {
                    stock,
                    consumed_last,
                    ..
                } => Some((stock.get(), consumed_last.get())),
                _ => None,
            })
            .collect();
        assert_eq!(
            paid,
            vec![(0, 146)],
            "the whole cost leaves the ledger and is recorded as consumed"
        );
    }

    #[test]
    fn no_grain_means_no_birth_and_no_write() {
        // 72 公斤差一公斤才够一个人：什么也不会发生，连空账本写入都没有。
        // 这里有育龄的一对，所以唯一能拒绝生育的就是粮食。
        let state = state(1, 1_600, 72, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert!(
            changes.is_empty(),
            "an unaffordable birth is not half-written"
        );
    }

    #[test]
    fn the_carrying_capacity_caps_births() {
        // 40 公斤容量、每人 8 公斤，是五个座位；这里已经住了四个。
        let state = state(1, 40, 10_000, 4);
        let changes = run(&state, 24);
        assert_eq!(births(&changes).len(), 1, "one seat left in the valley");
    }

    #[test]
    fn the_rate_limit_caps_births() {
        // Room and grain for thousands, but a run may only add four.
        let state = state(1, 100_000, 100_000, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert_eq!(
            births(&changes).len(),
            usize::try_from(MAX_BIRTHS_PER_LOCATION_PER_RUN).expect("small constant")
        );
    }

    #[test]
    fn births_take_consecutive_ids_after_the_highest_existing_one() {
        // Seven beings already hold ids 1..=7, so the next births take 8 and 9: the id is
        // derived from the map, never re-issued and never chosen by this system.
        let state = state(1, 1_600, 146, 7);
        let changes = run(&state, 24);
        let counters: Vec<u128> = births(&changes)
            .iter()
            .map(|(being, _)| being.counter())
            .collect();
        assert_eq!(counters, vec![8, 9]);
        for (being, _) in births(&changes) {
            assert_eq!(being.kind(), EntityKind::Being);
        }
    }

    #[test]
    fn a_birth_is_paid_at_the_location_the_child_is_born_into() {
        // Two locations, only the first is stocked: the second cannot fund anyone and must not
        // be charged for the first one's children. The residents live at the first location.
        let mut state = state(2, 1_600, 0, BREEDING_RESIDENTS);
        let first = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("at least one location");
        state
            .economy
            .markets
            .get_mut(&first)
            .expect("market")
            .goods
            .get_mut(&GOOD)
            .expect("grain ledger")
            .stock = Grams::new(146);
        let changes = run(&state, 24);
        let locations: Vec<EntityId> = births(&changes).into_iter().map(|(_, at)| at).collect();
        assert_eq!(locations, vec![first, first]);
        let charged: Vec<EntityId> = changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetGoodStock { location, .. } => Some(*location),
                _ => None,
            })
            .collect();
        assert_eq!(charged, vec![first], "only the funding location is debited");
    }

    #[test]
    fn births_never_kill_anyone() {
        let state = state(1, 1_600, 1_000, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert!(
            !changes
                .iter()
                .any(|mutation| matches!(mutation, Mutation::SetBeingAlive { .. })),
            "death stays owned by needs_system"
        );
    }

    #[test]
    fn a_birth_keeps_the_ledger_flows_and_price_of_the_market() {
        let mut state = state(1, 1_600, 146, BREEDING_RESIDENTS);
        let first = *state
            .physical
            .locations
            .keys()
            .next()
            .expect("at least one location");
        let ledger = state
            .economy
            .markets
            .get_mut(&first)
            .expect("market")
            .goods
            .get_mut(&GOOD)
            .expect("grain ledger");
        ledger.produced_last = Grams::new(40);
        ledger.consumed_last = Grams::new(5);
        let changes = run(&state, 24);
        let written = changes
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::SetGoodStock {
                    produced_last,
                    consumed_last,
                    ..
                } => Some((produced_last.get(), consumed_last.get())),
                _ => None,
            })
            .expect("the funding location is written");
        assert_eq!(
            written,
            (40, 5 + 146),
            "flows accumulate, they are not reset"
        );
    }

    #[test]
    fn the_registry_accepts_the_population_system_with_its_daily_cadence() {
        let registry =
            crate::registry::SystemRegistry::new(vec![Box::new(PopulationSystem::new())])
                .expect("one valid system");
        assert_eq!(registry.len(), 1);
        assert_eq!(META.cadence.ticks(), RUN_EVERY_TICKS);
        let system = PopulationSystem::new();
        assert!(!system.meta().parallel_safe, "births are not parallel safe");
        assert!(
            META.cadence
                .is_due(Tick::ZERO, Tick::new(u64::from(RUN_EVERY_TICKS))),
            "the first run happens one day in"
        );
    }

    #[test]
    fn the_capacity_and_cost_constants_are_the_documented_ones() {
        assert_eq!(GRAIN_PER_NEW_BEING.get(), 73);
        assert_eq!(GRAIN_CAPACITY_PER_RESIDENT.get(), 8);
        assert_eq!(MAX_BIRTHS_PER_LOCATION_PER_RUN, 4);
        assert_eq!(BREEDING_RESIDENTS, 2);
        assert_eq!(capacity_for(Grams::new(587)), 73);
        assert_eq!(capacity_for(Grams::new(2_600)), 325);
        assert_eq!(capacity_for(Grams::new(352)), 44);
        assert_eq!(capacity_for(Grams::ZERO), 0);
    }

    #[test]
    fn an_empty_location_grows_no_one_however_much_grain_it_holds() {
        // The bug this test pins down: an empty valley with a grain surplus used to mint four
        // beings every day, and they walked away on the next tick, so the same `room` was spent
        // over and over. Land with nobody standing on it has no one to grow from.
        let state = state(1, 100_000, 100_000, 0);
        let changes = run(&state, 24);
        assert!(
            changes.iter().all(|mutation| !matches!(
                mutation,
                Mutation::AddBeing { .. }
                    | Mutation::AppendEvent { .. }
                    | Mutation::SetGoodStock { .. }
            )),
            "an empty location must not give birth, chronicle it or spend grain, got {changes:?}"
        );
        assert!(
            births(&changes).is_empty(),
            "no being is born out of nobody"
        );
    }

    #[test]
    fn a_single_resident_cannot_grow_the_valley() {
        let state = state(1, 100_000, 100_000, 1);
        let changes = run(&state, 24);
        assert!(
            births(&changes).is_empty(),
            "one resident is not a breeding pair, so the valley cannot grow"
        );
    }

    #[test]
    fn a_breeding_pair_can_grow_the_valley() {
        let state = state(1, 100_000, 100_000, BREEDING_RESIDENTS);
        let changes = run(&state, 24);
        assert_eq!(
            births(&changes).len(),
            usize::try_from(MAX_BIRTHS_PER_LOCATION_PER_RUN).expect("small constant"),
            "a breeding pair with grain and room does have children"
        );
    }

    #[test]
    fn the_breeding_floor_blocks_only_the_empty_land() {
        // Same grain, same room: only the number of residents differs, and it decides whether
        // the valley grows at all. This is the property that makes the seat cap a ceiling of
        // the land: `room` alone would have said "plenty of seats" in every one of these.
        for residents in 0..BREEDING_RESIDENTS {
            let state = state(1, 100_000, 100_000, residents);
            assert!(
                births(&run(&state, 24)).is_empty(),
                "{residents} residents cannot grow a valley"
            );
        }
        let state = state(1, 100_000, 100_000, BREEDING_RESIDENTS);
        assert!(!births(&run(&state, 24)).is_empty(), "two residents can");
    }
    /// 本 change set 里所有钱包写入，按出现顺序。
    fn purses(changes: &ChangeSet) -> Vec<(EntityId, i64)> {
        changes
            .iter()
            .filter_map(|mutation| match mutation {
                Mutation::SetBeingPurse { id, value } => Some((*id, value.get())),
                _ => None,
            })
            .collect()
    }

    /// 给同地点的居民每人一份开局钱包。
    fn with_purses(mut state: WorldState, money: i64) -> WorldState {
        let ids: Vec<EntityId> = state.society.beings.keys().copied().collect();
        for being in ids {
            state.economy.purses.insert(being, Money::new(money));
        }
        state
    }

    #[test]
    fn a_newborn_is_given_a_tenth_of_a_elders_purse_and_nothing_is_minted() {
        // 两个育龄居民各 1,000 文，一天生两个孩子：每人出一笔 100 文，孩子各收 100 文。
        let state = with_purses(state(1, 1_600, 128, BREEDING_RESIDENTS), 1_000);
        let changes = run(&state, 24);
        let born = births(&changes);
        assert_eq!(born.len(), 2);

        let written = purses(&changes);
        // 两笔是长辈扣款，两笔是孩子进账。
        assert_eq!(
            written.len(),
            4,
            "two debits and two credits, one per being"
        );

        let mut minted = 0_i64;
        let mut spent_by_elders = 0_i64;
        for (being, value) in &written {
            if born.iter().any(|(newborn, _)| newborn == being) {
                assert_eq!(*value, 100, "孩子拿到父母余额的十分之一");
                minted = minted.saturating_add(*value);
            } else {
                assert_eq!(*value, 900, "长辈只少了 100 文");
                spent_by_elders = spent_by_elders.saturating_sub(1_000 - *value);
            }
        }
        // 守恒：孩子收到的正好等于长辈给出的，世界上没有多出一文钱。
        assert_eq!(minted, -spent_by_elders, "赠予是转账，不是发行");
    }

    #[test]
    fn a_purse_too_thin_gives_the_newborn_nothing() {
        // 每个长辈只有 5 文，十分之零点五向下取整为零：孩子拿零文，长辈一分不动。
        let state = with_purses(state(1, 1_600, 128, BREEDING_RESIDENTS), 5);
        let written = purses(&run(&state, 24));
        assert_eq!(written.len(), 0, "太薄的钱包不写任何一笔");
    }

    #[test]
    fn elders_without_a_purse_do_not_owe_the_newborn_anything() {
        // 一条钱包都没有的世界：孩子照样出生，只是手里没钱。
        let state = state(1, 1_600, 128, BREEDING_RESIDENTS);
        assert_eq!(purses(&run(&state, 24)).len(), 0);
    }
}
