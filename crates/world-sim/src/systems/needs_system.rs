//! Needs: hunger and energy move according to what the being intends to do.
//!
//! Every being carries an intent ([`world_domain::BeingIntent`], written only by the proposal
//! intake — see [`crate::proposal`]); this system *reads* it and never writes it. The intent
//! turns the plain decay of a being nobody steers into a choice with consequences:
//!
//! | intent | hunger | energy |
//! |---|---|---|
//! | `Idle` | `+` [`HUNGER_PER_TICK`] | `-` [`ENERGY_PER_TICK`] |
//! | `Move` | `+` [`HUNGER_PER_TICK`] | `-` [`ENERGY_PER_TICK`] |
//! | `Forage` (food in reach) | `-` [`FORAGE_HUNGER_RELIEF`] | `-` [`FORAGE_ENERGY_COST`] |
//! | `Forage` (no food) | `+` [`HUNGER_PER_TICK`] | `-` [`FORAGE_ENERGY_COST`] |
//! | `Rest` | `-` [`REST_HUNGER_RELIEF`] | `+` [`REST_ENERGY_RECOVERY`] |
//! | `Socialize` | `+` [`SOCIALIZE_HUNGER_COST`] | `-` [`SOCIALIZE_ENERGY_COST`] |
//!
//! `Move` keeps the plain decay on purpose: walking is not eating, and the movement system is
//! what makes it costly in time. `Forage` is the one intent that can go either way: it relieves
//! hunger only where the land still holds food ([`crate::cognition::has_food`] — market grain or
//! the location's own stock). Somewhere with neither, searching costs the same energy as a
//! successful search and returns nothing, so the being starves on schedule instead of eating
//! out of an empty larder. Which being actually takes the food out of the stock is
//! [`crate::systems::resource_system`]'s account; this system only decides whether the search
//! could have found anything.
//!
//! All arithmetic is integer basis points, clamped at both ends of the scale, so a being that
//! is never fed eventually reaches `10_000` basis points of hunger and dies (it is marked dead,
//! its record stays for history) while a being never runs below zero energy. No float, no
//! platform maths, no clock.

use world_domain::{
    BasisPoints, BeingIntent, Cadence, CausedBy, EventActor, KindId, Payload, SchemaVersion, Stage,
    StateLens, SystemId, SystemMetaDescriptor,
};

use crate::change::{ChangeSet, EventDraft, Mutation};
use crate::error::SystemError;
use crate::system::{System, SystemContext};
use crate::systems::chronicle_system::EVENT_KIND_BEING_DIED;

/// Identifier of the needs system.
pub const SYSTEM_ID: SystemId = SystemId::new(2);

/// The size of the `being.died` event payload in bytes: `tick(8) hunger(4)`.
///
/// The subject of the event is the being itself, which makes the event readable on its own:
/// the payload adds *when* and *how hungry* the being was, both little-endian integers.
pub const DEATH_PAYLOAD_LEN: usize = 12;

/// 一个 `Idle` 或 `Move` 的人每 tick 涨多少饥饿，基点。
///
/// # 1:1 重标（R9 第二阶段）
///
/// 这条不是独立调的，它是**从食物侧那根锚点反推出来的**，推导链四步、每步都能复核：
///
/// ```text
/// ① 一块地一年 85.7 吨谷，养 1,428 人      （R9 第一阶段锚点，见 CALIBRATION.md 第 3 节）
/// ② 每人每年 85,700 ÷ 1,428 = 60 公斤谷     （口径：一年只算主粮，不含副食）
/// ③ 每人每日 60 ÷ 365 = 0.164 公斤 → 记作 0.2 公斤（整数刻度上取整）
/// ④ 谷一公斤解 600 基点 → 0.2 公斤解 120 基点/日 → 一天 24 tick → **每 tick 5 基点**
/// ```
///
/// 于是「按这块地的产量吃饭」与「饥饿涨到满格」是同一把尺子：一天涨 120 基点，饿死要
/// 10,000 ÷ 120 ≈ **83 天**。现实里断粮只喝水约 30 天，83 天偏长，但方向与食物侧一致；
/// 这一轮的任务是让两侧同尺度，不是精修绝食曲线。
///
/// 旧值 50（一天 1,200 基点，8.3 天饿死）与食物侧差着整整一个数量级：那时候一天要吃
/// 2 公斤谷才不饿，而 1:1 的口粮是 0.2 公斤——**产得够、人却饿死**。R9 第一阶段只改了
/// 产量，这一条留在旧量纲上，六臂 deaths 因此涨到 2–7 倍、births 归零。
pub const HUNGER_PER_TICK: BasisPoints = BasisPoints::new(5);

/// Energy lost per tick by an `Idle` or `Move` being, in basis points (`20` = 0.2 %).
pub const ENERGY_PER_TICK: BasisPoints = BasisPoints::new(20);

/// Hunger relieved per tick by a `Forage` being, in basis points.
pub const FORAGE_HUNGER_RELIEF: BasisPoints = BasisPoints::new(20);

/// Energy spent per tick by a `Forage` being, in basis points.
pub const FORAGE_ENERGY_COST: BasisPoints = BasisPoints::new(30);

/// Hunger a `Rest` being neither gains nor loses, in basis points.
///
/// Zero, and deliberately so. This used to be 50 bp — exactly [`HUNGER_PER_TICK`] — which made a
/// resting being's hunger flat while its energy refilled at 100 bp a tick. Since
/// `decide_intent` rests whenever energy falls to 2,000 bp, that was an indefinite
/// Forage/Rest oscillation with hunger parked under the 8,000 bp searching threshold: a being
/// could live forever without ever eating. Rest recovers energy; it does not fill a stomach.
pub const REST_HUNGER_RELIEF: BasisPoints = BasisPoints::new(0);

/// Energy recovered per tick by a `Rest` being, in basis points.
pub const REST_ENERGY_RECOVERY: BasisPoints = BasisPoints::new(100);

/// Hunger added per tick by a `Socialize` being, in basis points.
pub const SOCIALIZE_HUNGER_COST: BasisPoints = BasisPoints::new(30);

/// Energy spent per tick by a `Socialize` being, in basis points.
pub const SOCIALIZE_ENERGY_COST: BasisPoints = BasisPoints::new(30);

/// The `(hunger, energy)` deltas one intent applies for a tick, assuming a successful search.
///
/// Returned as signed basis points so the caller adds once and clamps once; the table in the
/// module documentation is this function, and the two are meant to be read together. `Forage`
/// here is the version with food within reach — [`forage_deltas`] is what the run path calls,
/// because a search that finds nothing must not feed anyone.
#[must_use]
pub const fn intent_deltas(intent: BeingIntent, rules: &crate::rules::WorldRules) -> (i32, i32) {
    match intent {
        BeingIntent::Idle | BeingIntent::Move => {
            (rules.hunger_per_tick_bp.get(), -ENERGY_PER_TICK.get())
        }
        BeingIntent::Forage => forage_deltas(true, rules),
        BeingIntent::Rest => (-REST_HUNGER_RELIEF.get(), REST_ENERGY_RECOVERY.get()),
        BeingIntent::Socialize => (SOCIALIZE_HUNGER_COST.get(), -SOCIALIZE_ENERGY_COST.get()),
    }
}

/// The `(hunger, energy)` deltas a foraging tick applies, given whether the land has food.
///
/// A failed search is not free: it burns [`FORAGE_ENERGY_COST`] like a successful one and leaves
/// hunger to rise at the plain [`HUNGER_PER_TICK`] rate. That asymmetry is the point — it is what
/// makes a crowd on barren ground die rather than live forever by foraging nothing.
#[must_use]
pub const fn forage_deltas(has_food: bool, rules: &crate::rules::WorldRules) -> (i32, i32) {
    if has_food {
        (-FORAGE_HUNGER_RELIEF.get(), -FORAGE_ENERGY_COST.get())
    } else {
        (rules.hunger_per_tick_bp.get(), -FORAGE_ENERGY_COST.get())
    }
}

/// Static description of the needs system.
///
/// The system is a read-modify-write over [`StateLens::Society`]: it reads every being's
/// hunger, energy and intent and writes hunger, energy and liveness back into the same
/// aggregate. Declaring the same lens in both lists is what that looks like; it is not a
/// contradiction. The intent is read here and written only by [`crate::proposal`], which is why
/// this system cannot steer a being by itself.
///
/// It also **writes** [`StateLens::Narrative`]: the tick a being starves is the tick the
/// `being.died` event is appended, because this is the one place in the crate that flips
/// [`crate::state::Being::alive`] to false. Declaring the lens is the honest descriptor for
/// that write.
pub const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
    SYSTEM_ID,
    Stage::ResolveDomains,
    &[StateLens::Society],
    &[StateLens::Society, StateLens::Narrative],
    Cadence::EVERY_TICK,
    SchemaVersion::CURRENT,
    false,
);

/// Applies hunger and energy change according to each being's intent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NeedsSystem;

impl NeedsSystem {
    /// Creates the system.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl System for NeedsSystem {
    fn meta(&self) -> &SystemMetaDescriptor {
        &META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        for being in cx.state.society.beings.values() {
            if !being.alive {
                continue;
            }

            let intent = cx.state.society.intent_of(being.id);
            let (hunger_delta, energy_delta) = match intent {
                // The only intent whose outcome depends on the world: searching empty ground
                // must not feed anyone, or the food stock stops being a constraint at all.
                BeingIntent::Forage => forage_deltas(
                    crate::cognition::has_food(cx.state, being.location),
                    &cx.state.rules,
                ),
                other => intent_deltas(other, &cx.state.rules),
            };

            let hunger = being
                .hunger
                .get()
                .saturating_add(hunger_delta)
                .clamp(BasisPoints::ZERO.get(), BasisPoints::HUNDRED_PERCENT.get());
            if hunger != being.hunger.get() {
                out.push(Mutation::SetBeingHunger {
                    id: being.id,
                    value: BasisPoints::new(hunger),
                });
            }

            let energy = being
                .energy
                .get()
                .saturating_add(energy_delta)
                .clamp(BasisPoints::ZERO.get(), BasisPoints::HUNDRED_PERCENT.get());
            if energy != being.energy.get() {
                out.push(Mutation::SetBeingEnergy {
                    id: being.id,
                    value: BasisPoints::new(energy),
                });
            }

            if hunger >= BasisPoints::HUNDRED_PERCENT.get() {
                out.push(Mutation::SetBeingAlive {
                    id: being.id,
                    value: false,
                });
                // The death record: this is the only producer of `being.died` in the crate,
                // and it fires exactly where the flag is flipped, so the event log and the
                // `alive` count can never disagree.
                let kind = KindId::new(EVENT_KIND_BEING_DIED).map_err(|source| {
                    SystemError::InvalidChange {
                        system: SYSTEM_ID,
                        detail: source.to_string(),
                    }
                })?;
                let mut payload = Vec::with_capacity(DEATH_PAYLOAD_LEN);
                payload.extend_from_slice(&cx.tick.get().to_le_bytes());
                payload.extend_from_slice(&hunger.to_le_bytes());
                // R5a：饿死不是从天上掉下来的，是**这个地点上的口粮压力**压垮的。
                // 需求侧唯一已被记录的事实就是出生事件，所以因果边指向本地点最近一条
                // `being.born`；找不到（还没有人在这里出生过）就是 `None`——那时把它
                // 补成任何别的东西都是编造，`worldctl explain` 会把这一环显式报成缺环。
                let mut draft = EventDraft::new(kind, EventActor::System(SYSTEM_ID), being.id)
                    .with_payload(Payload::new(payload));
                if let Some(cause) =
                    crate::event::latest_birth_at(cx.events, being.location).map(CausedBy::Event)
                {
                    draft = draft.with_caused_by(cause);
                }
                out.push(Mutation::AppendEvent { draft });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use world_domain::{EntityId, EntityKind, Grams, Tick};

    use super::*;
    use crate::state::Being;
    use crate::state::{Physical, Region, WorldState};

    fn id(kind: EntityKind, counter: u128) -> EntityId {
        EntityId::from_parts(kind, counter).expect("test entity id")
    }

    fn state_with_being(hunger: i32, energy: i32, alive: bool) -> WorldState {
        let region = id(EntityKind::Region, 1);
        let location = id(EntityKind::Location, 1);
        let being = id(EntityKind::Being, 1);

        let mut state = WorldState::default();
        state.physical = Physical {
            primary_planet: None,
            regions: [(
                region,
                Region {
                    id: region,
                    name: "R".to_owned(),
                    climate_code: 8,
                    food_capacity: Grams::new(100),
                    x: 0,
                    y: 0,
                },
            )]
            .into_iter()
            .collect(),
            locations: [(
                location,
                crate::state::Location {
                    id: location,
                    region,
                    name: "L".to_owned(),
                    food_stock: Grams::ZERO,
                    food_capacity: Grams::new(10),
                    regen_per_tick: Grams::ZERO,
                },
            )]
            .into_iter()
            .collect(),
        };
        state.society.beings.insert(
            being,
            Being {
                id: being,
                name: "B".to_owned(),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(energy),
                alive,
            },
        );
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

    #[test]
    fn hunger_rises_and_energy_falls() {
        let state = state_with_being(100, 100, true);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert_eq!(changes.len(), 2);
        assert_eq!(changes.as_slice()[0].field(), "hunger");
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=105");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=80");
    }

    #[test]
    fn values_clamp_instead_of_wrapping() {
        // 9,999 + 5 越过满格，所以这条测的仍然是「钳住而不是回绕」。
        let state = state_with_being(9_999, 10, true);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=10000");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=0");
        assert_eq!(changes.as_slice()[2].after_text(), "alive=false");
    }

    #[test]
    fn a_starving_being_emits_a_death_event() {
        let being = id(EntityKind::Being, 1);
        let mut state = state_with_being(9_999, 10, true);
        state.meta.tick = Tick::new(7);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");

        let draft = changes
            .as_slice()
            .iter()
            .find_map(|mutation| match mutation {
                Mutation::AppendEvent { draft } => Some(draft),
                _ => None,
            })
            .expect("a death must be recorded as an event");
        assert_eq!(draft.kind.as_str(), EVENT_KIND_BEING_DIED);
        assert_eq!(draft.subject, being, "the subject is the being that died");
        assert_eq!(
            draft.payload.as_bytes().len(),
            DEATH_PAYLOAD_LEN,
            "tick(8) hunger(4)"
        );
        assert_eq!(
            u64::from_le_bytes(draft.payload.as_bytes()[0..8].try_into().expect("8")),
            7,
            "the payload carries the tick of death"
        );
        assert_eq!(
            i32::from_le_bytes(draft.payload.as_bytes()[8..12].try_into().expect("4")),
            10_000,
            "the payload carries the hunger the being died at"
        );
    }

    #[test]
    fn a_living_being_emits_no_death_event() {
        let state = state_with_being(9_000, 10, true);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert!(
            changes
                .iter()
                .all(|mutation| !matches!(mutation, Mutation::AppendEvent { .. })),
            "only a death may append an event, got {:?}",
            changes.as_slice()
        );
    }

    #[test]
    fn dead_beings_are_left_alone() {
        let state = state_with_being(100, 100, false);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(&state), &mut changes)
            .expect("needs run");
        assert!(changes.is_empty());
    }

    /// Runs the system over `state` with `being`'s intent set to `intent`.
    fn run_with_intent(state: &mut WorldState, being: EntityId, intent: BeingIntent) -> ChangeSet {
        state.society.intents.insert(being, intent);
        let mut changes = ChangeSet::new();
        NeedsSystem::new()
            .run(&context(state), &mut changes)
            .expect("needs run");
        changes
    }

    /// A resting being recovers energy and does not recover from hunger.
    ///
    /// The hunger delta is asserted to be exactly flat rather than merely smaller, because the
    /// defect this replaced was `REST_HUNGER_RELIEF == HUNGER_PER_TICK`: hunger that neither rises
    /// nor falls while energy refills, which lets a being loop Forage/Rest forever and never eat.
    /// A test that only demanded "less hungry than before" would have passed on that defect for as
    /// long as the two constants happened to differ, and would not notice them becoming equal.
    #[test]
    fn a_resting_being_recovers_energy_and_not_hunger() {
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Rest);
        let after: Vec<String> = changes
            .iter()
            .map(|mutation| mutation.after_text())
            .collect();
        assert!(
            !after.iter().any(|text| text.starts_with("hunger=")),
            "resting must not move hunger at all: {after:?}"
        );
        assert!(
            after.iter().any(|text| text == "energy=1100"),
            "resting must recover energy: {after:?}"
        );
    }

    /// Puts `grams` of food on the only location of the fixture.
    fn feed_the_land(state: &mut WorldState, grams: i64) {
        let location = id(EntityKind::Location, 1);
        state
            .physical
            .locations
            .get_mut(&location)
            .expect("the fixture location")
            .food_stock = Grams::new(grams);
    }

    #[test]
    fn a_foraging_being_where_food_grows_loses_hunger_faster_than_an_idle_one() {
        let mut idle = state_with_being(1_000, 1_000, true);
        feed_the_land(&mut idle, 50);
        let idle_changes = run_with_intent(&mut idle, id(EntityKind::Being, 1), BeingIntent::Idle);

        let mut forage = state_with_being(1_000, 1_000, true);
        feed_the_land(&mut forage, 50);
        let forage_changes =
            run_with_intent(&mut forage, id(EntityKind::Being, 1), BeingIntent::Forage);

        assert_eq!(idle_changes.as_slice()[0].after_text(), "hunger=1005");
        assert_eq!(forage_changes.as_slice()[0].after_text(), "hunger=980");
    }

    #[test]
    fn foraging_on_empty_ground_makes_a_being_hungrier_not_fed() {
        // The defect this guards: `Forage` used to relieve hunger with nothing to find, so a
        // crowd on barren ground could live forever by searching an empty larder.
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Forage);

        assert_eq!(
            changes.as_slice()[0].after_text(),
            "hunger=1005",
            "a failed search must not feed anyone"
        );
        assert_eq!(
            changes.as_slice()[1].after_text(),
            "energy=970",
            "but it still burns the same energy a successful search does"
        );
    }

    #[test]
    fn foraging_from_the_market_granary_counts_as_food_in_reach() {
        // `has_food` accepts either the location's own stock or grain held at its market; this
        // pins the market half so a change to one is not silently a change to the other.
        let mut state = state_with_being(1_000, 1_000, true);
        let location = id(EntityKind::Location, 1);
        state.economy.markets.insert(
            location,
            crate::state::Market {
                location,
                goods: [(
                    crate::GoodId::GRAIN,
                    crate::state::GoodLedger {
                        stock: Grams::new(10),
                        produced_last: Grams::ZERO,
                        consumed_last: Grams::ZERO,
                        price: world_domain::Money::ZERO,
                    },
                )]
                .into_iter()
                .collect(),
                tax_bp: BasisPoints::ZERO,
                // 直接插的账本没走过挂牌规则；这个测试只关心觅食判定，不关心制度。
                chartered_at: None,
            },
        );
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Forage);
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=980");
    }

    #[test]
    fn a_socializing_being_spends_energy_and_gets_hungrier() {
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Socialize);
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=1030");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=970");
    }

    #[test]
    fn a_moving_being_decays_like_an_idle_one() {
        assert_eq!(
            intent_deltas(BeingIntent::Move, &crate::rules::WorldRules::default()),
            intent_deltas(BeingIntent::Idle, &crate::rules::WorldRules::default())
        );
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Move);
        assert_eq!(changes.as_slice()[0].after_text(), "hunger=1005");
        assert_eq!(changes.as_slice()[1].after_text(), "energy=980");
    }

    #[test]
    fn the_system_never_writes_an_intent() {
        let mut state = state_with_being(1_000, 1_000, true);
        let changes = run_with_intent(&mut state, id(EntityKind::Being, 1), BeingIntent::Socialize);
        assert!(
            changes.iter().all(|mutation| mutation.field() != "intent"),
            "needs must read the intent, never write it"
        );
    }
}
