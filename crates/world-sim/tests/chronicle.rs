//! 编年史：每 tick 一条结构化摘要，且从不超过一条。
//!
//! JOB-0004 已经每 tick 追加一个 `narrative.tick_digest` 事件，来自
//! [`world_sim::systems::NarrativeSystem`]。JOB-0009 的编年史在 `CommitFacts` 中加入它，
//! must not double-book the摘要: the contract allows **at most one** digest event per tick, so
//! 编年史读取本 tick 已经落地的事件，并在其中已有摘要时
//! 让位。
//!
//! That rule is only free because the registry sorts by `(stage, system id)`: both systems run
//! 在 `CommitFacts` 中，narrative 是 id 6，编年史是 id 16，因此叙事摘要
//! 总是在编年史查看之前落地。在叙事系统缺席时，编年史
//! 就是提供摘要的那一个，这正是这条兜底值得测试的原因。
//!
//! 摘要是四个计数器加一个 tick，小端，没有散文、没有随机源：
//! `tick(8) | alive(4) | births(4) | deaths(4) | accepted proposals(4)`.

use std::collections::BTreeMap;

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventEnvelope, Grams, Stage, SystemId, Tick,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::birth;
use world_sim::change::{ChangeSet, EventDraft, Mutation};
use world_sim::projection::state_hash;
use world_sim::proposal::EVENT_PROPOSAL_ACCEPTED;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::{RngScope, SystemContext};
use world_sim::systems::PopulationSystem;
use world_sim::systems::chronicle_system::{
    ChronicleSystem, DIGEST_PAYLOAD_LEN, EVENT_KIND_BEING_BORN, EVENT_KIND_BEING_DIED, SYSTEM_ID,
};
use world_sim::systems::narrative_system::{EVENT_KIND_TICK_DIGEST, NarrativeSystem};
use world_sim::{System, SystemRegistry, advance_once, default_registry};

// ------------------------------------------------------------------------ fixtures

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn farm() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

fn world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 3;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: Some(region()),
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(1_000),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            farm(),
            Location {
                id: farm(),
                region: region(),
                name: "farm".to_owned(),
                food_stock: Grams::new(100),
                food_capacity: Grams::new(1_000),
                regen_per_tick: Grams::new(1),
            },
        )]),
        cities: std::collections::BTreeMap::new(),
    };
    state
}

fn add_being(state: &mut WorldState, counter: u128) -> EntityId {
    let id = being_id(counter);
    state.society.beings.insert(
        id,
        Being {
            id,
            name: format!("being {counter}"),
            location: farm(),
            hunger: BasisPoints::new(1_000),
            energy: BasisPoints::new(9_000),
            alive: true,
        },
    );
    id
}

fn run_chronicle(state: &WorldState, events: &[EventEnvelope]) -> ChangeSet {
    let mut changes = ChangeSet::new();
    ChronicleSystem::new()
        .run(
            &SystemContext {
                state,
                tick: state.meta.tick,
                rng: RngScope::new(state.meta.world_seed, SYSTEM_ID, state.meta.tick),
                events,
            },
            &mut changes,
        )
        .expect("the chronicle runs");
    changes
}

fn append_event(state: &mut WorldState, kind: &str, subject: EntityId) {
    let mut changes = ChangeSet::new();
    changes.push(Mutation::AppendEvent {
        draft: EventDraft::new(
            world_domain::KindId::new(kind).expect("a valid event kind"),
            world_domain::EventActor::System(SYSTEM_ID),
            subject,
        ),
    });
    let context = ApplyContext::new(state.meta.tick, SYSTEM_ID, Stage::CommitFacts);
    apply(state, &changes, &context).expect("the event lands");
}

/// `(tick, alive, births, deaths, accepted proposals)` out of the fixed-width digest payload.
fn decode(payload: &[u8]) -> (u64, u32, u32, u32, u32) {
    assert_eq!(
        payload.len(),
        DIGEST_PAYLOAD_LEN,
        "the digest is a fixed-width record, not a sentence"
    );
    let word = |range: std::ops::Range<usize>| -> u32 {
        u32::from_le_bytes(payload[range].try_into().expect("a four-byte word"))
    };
    let tick = u64::from_le_bytes(payload[0..8].try_into().expect("an eight-byte tick"));
    (tick, word(8..12), word(12..16), word(16..20), word(20..24))
}

/// 一个 tick 所携带的那一条摘要事件，如果它携带的话。
fn digest_of(state: &WorldState, tick: Tick) -> Option<&EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .find(|event| event.tick() == tick && event.kind().as_str() == EVENT_KIND_TICK_DIGEST)
}

fn digests_at(state: &WorldState, tick: Tick) -> usize {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.tick() == tick && event.kind().as_str() == EVENT_KIND_TICK_DIGEST)
        .count()
}

// ------------------------------------------------------------- 每 tick 一条摘要

#[test]
fn the_shipped_registry_appends_exactly_one_digest_per_tick() {
    // Twenty ticks is enough for the calendar's day boundary (24) not to fire yet, so this also
    // 证明编年史不会把“发生了某个事件”与“发生了一条摘要”混为一谈。
    let mut state = world();
    add_being(&mut state, 1);
    add_being(&mut state, 2);
    let registry = default_registry().expect("the shipped registry builds");

    for _ in 0..20u64 {
        // `advance_once` 给每个事件盖上运行当时 tick 的戳，然后
        // 推进时钟，因此 tick N 的摘要是在 N 下查找，而不是 N + 1。
        let now = state.meta.tick;
        advance_once(&mut state, &registry).expect("a tick");
        assert_eq!(
            digests_at(&state, now),
            1,
            "tick {now} must carry exactly one digest, not zero and not two"
        );
    }
}

#[test]
fn the_chronicle_supplies_the_digest_when_the_narrative_system_is_absent() {
    let mut state = world();
    add_being(&mut state, 1);
    let registry = SystemRegistry::new(vec![Box::new(ChronicleSystem::new())])
        .expect("a one-system registry is valid");

    advance_once(&mut state, &registry).expect("a tick");
    let digest = digest_of(&state, Tick::new(0)).expect("the chronicle supplies the digest");
    let (tick, alive, births, deaths, accepted) = decode(digest.payload().as_bytes());
    assert_eq!(tick, 0);
    assert_eq!(alive, 1);
    assert_eq!((births, deaths, accepted), (0, 0, 0));
}

#[test]
fn a_digest_already_present_suppresses_the_chronicle() {
    let mut state = world();
    add_being(&mut state, 1);
    append_event(&mut state, EVENT_KIND_TICK_DIGEST, farm());

    let changes = run_chronicle(&state, &state.narrative.events);
    assert!(
        changes.is_empty(),
        "the chronicle must defer to the digest already in the log, but proposed {changes:?}"
    );
}

#[test]
fn an_empty_world_has_nothing_to_digest() {
    let state = WorldState::default();
    let changes = run_chronicle(&state, &[]);
    assert!(
        changes.is_empty(),
        "a world with no planet, region, location or being has no subject to attach an event to"
    );
}

// ------------------------------------------------------- 摘要中的计数器

#[test]
fn the_digest_counts_the_living_births_deaths_and_accepted_proposals() {
    let mut state = world();
    add_being(&mut state, 1);
    let corpse = add_being(&mut state, 2);
    let record = state
        .society
        .beings
        .get_mut(&corpse)
        .expect("the second being");
    record.alive = false;

    append_event(&mut state, EVENT_KIND_BEING_BORN, being_id(1));
    append_event(&mut state, EVENT_KIND_BEING_BORN, being_id(2));
    append_event(&mut state, EVENT_KIND_BEING_DIED, corpse);
    append_event(&mut state, EVENT_PROPOSAL_ACCEPTED, being_id(1));

    let changes = run_chronicle(&state, &state.narrative.events);
    let draft = changes
        .iter()
        .find_map(|mutation| match mutation {
            Mutation::AppendEvent { draft } => Some(draft),
            _ => None,
        })
        .expect("the chronicle appends one event");
    assert_eq!(
        changes.len(),
        1,
        "the chronicle appends exactly one event, not one per counter"
    );
    let (tick, alive, births, deaths, accepted) = decode(draft.payload.as_bytes());
    assert_eq!(tick, 0);
    assert_eq!(alive, 1, "only one of the two records is still alive");
    assert_eq!(births, 2);
    assert_eq!(deaths, 1);
    assert_eq!(
        accepted, 1,
        "accepted proposals are counted from the event log"
    );
}

#[test]
fn the_digest_records_the_tick_it_belongs_to() {
    let mut state = world();
    add_being(&mut state, 1);
    state.meta.tick = Tick::new(77);
    let changes = run_chronicle(&state, &[]);
    let draft = changes
        .iter()
        .find_map(|mutation| match mutation {
            Mutation::AppendEvent { draft } => Some(draft),
            _ => None,
        })
        .expect("the chronicle appends one event");
    let (tick, ..) = decode(draft.payload.as_bytes());
    assert_eq!(tick, 77);
}

// ------------------------------------------------------------------ producers
//
// 只有当摘要所计数的事件由拥有它们的系统产出时，摘要才值得一提。
// 这两个测试通过出货注册表跑完整 tick，因此若
// `being.died` 或 `being.born` 失去了生产者，它们就会失败——那正是所担心的回归。
// JOB-0014 fixed (the two kinds existed with no producer at all, so the digest's births and
// deaths columns were structurally zero).

#[test]
fn a_being_that_starves_through_a_whole_tick_reaches_the_digest() {
    let mut state = world();
    // A barren farm: no standing crop, no regeneration, no capacity to harvest, and no market
    // 库存。这个世界上没有任何东西能供养该 being，因此 tick 必须让它饿死。
    let barren = state.physical.locations.get_mut(&farm()).expect("the farm");
    barren.food_stock = Grams::ZERO;
    barren.food_capacity = Grams::ZERO;
    barren.regen_per_tick = Grams::ZERO;
    let starving = add_being(&mut state, 1);
    state
        .society
        .beings
        .get_mut(&starving)
        .expect("the being")
        // 9,999 + 5（HUNGER_PER_TICK，R9 第二阶段从 50 收到 5）越过满格，这一 tick 必死。
        .hunger = BasisPoints::new(9_999);

    let registry = default_registry().expect("the shipped registry builds");
    advance_once(&mut state, &registry).expect("a tick runs");

    assert!(
        !state.society.beings[&starving].alive,
        "hunger at 10 000 basis points must kill, being was {:?}",
        state.society.beings[&starving]
    );
    let died: Vec<&EventEnvelope> = state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == EVENT_KIND_BEING_DIED)
        .collect();
    assert_eq!(died.len(), 1, "one death is one event, got {died:?}");
    assert_eq!(died[0].subject(), starving, "the event names the being");

    let digest = digest_of(&state, Tick::new(0)).expect("the first tick carries its digest");
    let (tick, alive, births, deaths, _accepted) = decode(digest.payload().as_bytes());
    assert_eq!(tick, 0);
    assert_eq!(alive, 0, "the only being is dead");
    assert_eq!(births, 0);
    assert_eq!(
        deaths, 1,
        "the death producer must reach the chronicle's deaths column"
    );
}

#[test]
fn a_birth_through_a_whole_tick_reaches_the_digest() {
    let mut state = world();
    // 一个还有余量容纳更多人的粮仓。人口系统按日节律运行，因此
    // tick 0 和 24 是到期的那两个。两名居民站在这片土地上，因为一个地点会增长
    // only from the people already living there (JOB-0023: `BREEDING_RESIDENTS`), and one
    // 居民并不等于一对繁殖配偶。
    state.economy.markets.insert(
        farm(),
        world_sim::state::Market {
            location: farm(),
            goods: BTreeMap::from([(
                world_sim::state::GoodId::GRAIN,
                world_sim::state::GoodLedger {
                    stock: Grams::new(640),
                    produced_last: Grams::ZERO,
                    consumed_last: Grams::ZERO,
                    price: world_domain::Money::new(20),
                },
            )]),
            tax_bp: world_sim::DEFAULT_TAX_BP,
            // 直接插的账本没走过挂牌规则；这个测试只关心生育，不关心制度。
            chartered_at: None,
        },
    );
    add_being(&mut state, 1);
    add_being(&mut state, 2);
    // 年龄现在会决定谁能生育（JOB-0101）：两个居民是二十四岁的成人，一个零岁的村子不会有
    // 下一代。年龄写死在这里，测试就不依赖抽取起始年龄的那次抽签。
    for counter in [1_u128, 2_u128] {
        state.society.lives.insert(
            being_id(counter),
            world_sim::aging::Life::new(
                24 * world_sim::aging::DAYS_PER_YEAR,
                70 * world_sim::aging::DAYS_PER_YEAR,
            ),
        );
        // R19：没有出生台账就没有性别，也就不能当父母。测试里固定一男一女。
        let mut record = birth::founder_record(
            &state,
            being_id(counter),
            24 * world_sim::aging::DAYS_PER_YEAR,
        )
        .expect("founder chart");
        record.sex = if counter == 1 {
            birth::Sex::Male
        } else {
            birth::Sex::Female
        };
        state.society.births.insert(being_id(counter), record);
    }

    // 现实出生率下两个成年人一年只有约 0.018 个孩子，这个测试要的是“出生会进摘要”，
    // 不是“概率会发生”；所以只换人口系统的率，保留叙事与编年史的真实顺序。
    let registry = SystemRegistry::new(vec![
        Box::new(PopulationSystem::with_birth_rate_per_mille(1_000_000)),
        Box::new(NarrativeSystem::new()),
        Box::new(ChronicleSystem::new()),
    ])
    .expect("the birth-digest registry builds");
    for _ in 0..25 {
        advance_once(&mut state, &registry).expect("a tick runs");
    }

    let born_at = |state: &WorldState, tick: Tick| -> usize {
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.tick() == tick && event.kind().as_str() == EVENT_KIND_BEING_BORN)
            .count()
    };
    let born = born_at(&state, Tick::new(24));
    assert!(
        born > 0,
        "640 g of grain and room to spare must produce births"
    );
    assert!(
        state
            .narrative
            .events
            .iter()
            .filter(|event| event.kind().as_str() == EVENT_KIND_BEING_BORN)
            .all(|event| event.subject() == farm()),
        "a birth is filed against its birthplace, because the newborn does not exist yet"
    );

    let digest = digest_of(&state, Tick::new(24)).expect("the tick carries its digest");
    let (_tick, _alive, births, _deaths, _accepted) = decode(digest.payload().as_bytes());
    assert_eq!(
        births as usize, born,
        "the chronicle's births column counts the births of its own tick"
    );
}

// ------------------------------------------------------------------- determinism

#[test]
fn the_chronicle_is_deterministic() {
    let build = || {
        let mut state = world();
        add_being(&mut state, 1);
        add_being(&mut state, 2);
        append_event(&mut state, EVENT_KIND_BEING_DIED, being_id(2));
        state
    };
    let registry = default_registry().expect("the shipped registry builds");

    let mut left = build();
    let mut right = build();
    for _ in 0..12u64 {
        advance_once(&mut left, &registry).expect("a tick");
        advance_once(&mut right, &registry).expect("a tick");
        assert_eq!(
            state_hash(&left),
            state_hash(&right),
            "two runs of the same seed must agree"
        );
    }
    let tick = Tick::new(left.meta.tick.get() - 1);
    let left_digest = digest_of(&left, tick).expect("a digest");
    let right_digest = digest_of(&right, tick).expect("a digest");
    assert_eq!(left_digest.payload(), right_digest.payload());
    assert_eq!(left_digest.event_id(), right_digest.event_id());
}

#[test]
fn the_digest_carries_no_prose() {
    // 契约禁止摘要中出现散文：payload 是定宽记录，任何
    // 文本都必须带外到达。四计数器记录恰好是 24 字节。
    let mut state = world();
    add_being(&mut state, 1);
    let changes = run_chronicle(&state, &[]);
    let draft = changes
        .iter()
        .find_map(|mutation| match mutation {
            Mutation::AppendEvent { draft } => Some(draft),
            _ => None,
        })
        .expect("the chronicle appends one event");
    assert_eq!(draft.payload.len(), DIGEST_PAYLOAD_LEN);
    assert_eq!(draft.kind.as_str(), EVENT_KIND_TICK_DIGEST);
    assert_eq!(
        draft.actor,
        world_domain::EventActor::System(SystemId::new(16))
    );
}
