//! 信息：消息是否沿有界路径传播，并且每 tick 只被记录一次。
//!
//! [`world_sim::information`] 拥有 payload 与规则；
//! [`world_sim::systems::information_system`] 是播种并携带的系统。本文件
//! 在被驱动 tick 的尺度上钉住能力矩阵给出的两项承诺：
//!
//! * **the path is bounded** — a message is born with its witnesses, spends at most
//!   [`information::MAX_HOPS`] 跳，每跳至多获得 [`information::MAX_RECIPIENTS_PER_TICK`]
//!   个接收者，然后停止。消息永远不会抵达整座城镇；
//! * **repetition does not spam the log** — one hop fact per `(message, tick)`, and one record
//!   per `(message, being)`. A reader of the fact log never sees the same news twice in a tick,
//!   而且绝不会看到同一个 being 两次得知同一条消息。
//!
//! # 为什么这里的会面是脚本化的
//!
//! 消息沿 `being.contact` 事实传播，因此测试需要一份它能陈述的会面日程。
//! 真实的 [`world_sim::systems::ContactSystem`] 会把某地点的前八个 being
//! 两两配对，每 tick 四对，而这八个恰好就是该地点一次死亡的
//! 前八位见证者——因此在单地点夹具上，真实
//! contact system can only ever pass news *inside* the block of people who already know it.
//! 那是接触系统的性质，不是信息系统的性质，它会让
//! 信息系统看起来有界，但理由不对。
//!
//! 所以夹具保留真实接触系统，并添加 [`TownCrier`]，一个 [`System`]，它每 tick
//! 沿既定链条提交一条 `being.contact` 事实：第九个 being 在 tick
//! 一遇见第十个，第十个在 tick 二遇见第十一个，依此类推。那是一个
//! 人们每天遇见不同邻居的城镇，也是唯一让“消息能传多远？”
//! 有答案的形态。链条故意比跳数预算更长：那条本应承载
//! 第五跳的边在 tick 五已进日志，而断言是没有任何东西走它。
//!
//! 这座镇里没有市场，因此稀缺传言——消息的另一条诞生途径
//! ——永远不会触发，日志里每条消息都是死亡。两个 being 在不同时间点
//! speeds, so the test gets two messages at two different ticks: one at tick zero (hunger
//! 10 000 dies at once) and one at tick nine (hunger 9 500 climbs fifty basis points a tick).

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, Cadence, EntityId, EntityKind, EventActor, Grams, KindId, Payload, SchemaVersion,
    Stage, StateLens, SystemId, SystemMetaDescriptor, Tick,
};
use world_sim::information::{self, Delivery, Message};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{ContactSystem, InformationSystem, NeedsSystem};
use world_sim::{
    ChangeSet, EventDraft, Mutation, System, SystemContext, SystemError, SystemRegistry,
    advance_once,
};

/// 手臂运行多久。两条消息都在其中诞生，而跳数预算早在
/// before the end, so a budget that has stopped binding shows up as *nothing happening*.
const TICKS: u64 = 24;

/// 文档化的跳数预算。故意写成字面量：与常量比较的测试
/// 会悄悄赞同被放宽的常量，从此不再证明任何东西。
const HOP_BUDGET: u8 = 4;

/// 文档化的每跳接收者预算，同样是字面量。
const RECIPIENTS_PER_HOP: usize = 4;

/// 文档化的见证者预算。
const WITNESSES: usize = 8;

/// The crier's id. It sits in [`Stage::Sense`], after the contact system (id 5), so its facts
/// 与真实会面落在同一 tick，且在信息系统读取它们之前。
const SYSTEM_TOWN_CRIER: SystemId = SystemId::new(30);

/// 会面日程，每 tick 一对，从 tick 一开始。第一对把 tick 零那次死亡的见证者
/// 与一个陌生人连起来；其余各对让消息一次一个 being 地向外走。
/// 最后几对只是为了证明：当边被递到上限之外时，天花板仍然成立。
const MEETINGS: [(u128, u128); 12] = [
    (9, 10),
    (10, 11),
    (11, 12),
    (12, 13),
    (13, 14),
    (14, 15),
    (15, 16),
    (16, 17),
    (17, 18),
    (18, 19),
    (19, 20),
    (20, 21),
];

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn town() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// One location, no market, forty beings: two of them starve on schedule, the rest outlive the
/// 窗口，并提供消息走向的那些陌生人。
fn town_world() -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 54;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(4_000),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            town(),
            Location {
                id: town(),
                region: region(),
                name: "town".to_owned(),
                food_stock: Grams::ZERO,
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
        cities: std::collections::BTreeMap::new(),
    };
    for counter in 1..=40 {
        // 一个在第一个 tick 饿死，一个在第九个，其余熬过窗口。
        let hunger = match counter {
            1 => 10_000,
            2 => 9_500,
            _ => 100,
        };
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: town(),
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::HUNDRED_PERCENT,
                alive: true,
            },
        );
    }
    state
}

/// 每 tick 提交一次会面，于是消息有了可走的路径。
#[derive(Clone, Copy, Debug, Default)]
struct TownCrier;

impl TownCrier {
    const META: SystemMetaDescriptor = SystemMetaDescriptor::new(
        SYSTEM_TOWN_CRIER,
        Stage::Sense,
        &[StateLens::Society],
        &[StateLens::Narrative],
        Cadence::EVERY_TICK,
        SchemaVersion::CURRENT,
        false,
    );
}

impl System for TownCrier {
    fn meta(&self) -> &SystemMetaDescriptor {
        &Self::META
    }

    fn run(&self, cx: &SystemContext<'_>, out: &mut ChangeSet) -> Result<(), SystemError> {
        let tick = cx.tick.get();
        if tick == 0 {
            return Ok(());
        }
        let Some(&(first, second)) = usize::try_from(tick - 1)
            .ok()
            .and_then(|index| MEETINGS.get(index))
        else {
            return Ok(());
        };
        let kind = KindId::new(world_sim::systems::contact_system::EVENT_KIND_CONTACT).map_err(
            |source| SystemError::InvalidChange {
                system: SYSTEM_TOWN_CRIER,
                detail: source.to_string(),
            },
        )?;
        let (first, second) = (being_id(first), being_id(second));
        let mut payload = Vec::with_capacity(36);
        payload.extend_from_slice(&first.raw().to_le_bytes());
        payload.extend_from_slice(&second.raw().to_le_bytes());
        payload.extend_from_slice(&500_u32.to_le_bytes());
        out.push(Mutation::AppendEvent {
            draft: EventDraft::new(kind, EventActor::System(SYSTEM_TOWN_CRIER), first)
                .with_payload(Payload::new(payload)),
        });
        Ok(())
    }
}

fn registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(NeedsSystem::new()),
        Box::new(ContactSystem::new()),
        Box::new(TownCrier),
        Box::new(InformationSystem::new()),
    ])
    .expect("the information set is a valid registry")
}

/// 日志中关于消息、跳与会面的一切，已解码。
struct Log {
    messages: Vec<Message>,
    deliveries: Vec<(Tick, Delivery)>,
    meetings: Vec<(Tick, EntityId, EntityId)>,
}

fn log(state: &WorldState) -> Log {
    let mut messages = Vec::new();
    let mut deliveries = Vec::new();
    let mut meetings = Vec::new();
    for event in &state.narrative.events {
        if let Some(message) = Message::from_event(event) {
            messages.push(message);
            continue;
        }
        if let Some(delivery) = Delivery::from_event(event) {
            deliveries.push((event.tick(), delivery));
            continue;
        }
        if event.kind().as_str() == world_sim::systems::contact_system::EVENT_KIND_CONTACT {
            let payload = event.payload().as_bytes();
            if payload.len() >= 32 {
                let first = u128::from_le_bytes(payload[0..16].try_into().expect("first block"));
                let second = u128::from_le_bytes(payload[16..32].try_into().expect("second block"));
                if let (Ok(first), Ok(second)) =
                    (EntityId::from_raw(first), EntityId::from_raw(second))
                {
                    meetings.push((event.tick(), first, second));
                }
            }
        }
    }
    Log {
        messages,
        deliveries,
        meetings,
    }
}

fn drive(ticks: u64) -> WorldState {
    let mut state = town_world();
    let registry = registry();
    for _ in 0..ticks {
        advance_once(&mut state, &registry).expect("the tick runs");
    }
    state
}

/// 一条消息的跳事实，最旧在前。
fn hops_of(state: &WorldState, message_id: u64) -> Vec<(Tick, u8)> {
    log(state)
        .deliveries
        .into_iter()
        .filter(|(_, delivery)| delivery.message_id == message_id)
        .map(|(tick, delivery)| (tick, delivery.hops))
        .collect()
}

// ------------------------------------------------------------------------------ 诞生

#[test]
fn a_death_becomes_one_message_signed_by_the_survivors() {
    let state = drive(TICKS);
    let log = log(&state);

    assert!(
        !log.messages.is_empty(),
        "a death in a crowded town must become news, otherwise nothing else here is exercised"
    );
    let mut ids: Vec<u64> = log.messages.iter().map(|message| message.id).collect();
    let unique: BTreeSet<u64> = ids.iter().copied().collect();
    assert_eq!(ids.len(), unique.len(), "one message per birth: {ids:?}");
    ids.sort_unstable();

    for message in &log.messages {
        assert_eq!(
            message.kind,
            information::MessageKind::Death,
            "no market in this town, so no scarcity rumour can be born: {message:?}"
        );
        assert!(
            !message.witnesses.is_empty(),
            "a message nobody witnessed cannot be told: {message:?}"
        );
        assert!(
            message.witnesses.len() <= WITNESSES,
            "at most {WITNESSES} witnesses: {} in {message:?}",
            message.witnesses.len()
        );
        let mut witnesses = message.witnesses.clone();
        let unique: BTreeSet<EntityId> = witnesses.iter().copied().collect();
        assert_eq!(
            witnesses.len(),
            unique.len(),
            "a witness list is a set: {message:?}"
        );
        witnesses.sort_unstable();
        assert_eq!(
            witnesses, message.witnesses,
            "witnesses are recorded in ascending id order: {message:?}"
        );
        assert!(
            !message.witnesses.contains(&message.origin),
            "the dead are not their own witnesses: {message:?}"
        );
    }
}

#[test]
fn a_death_on_the_first_tick_is_news_on_the_first_tick() {
    let state = drive(1);
    let log = log(&state);
    assert_eq!(log.messages.len(), 1, "one death, one message");
    assert_eq!(
        log.messages[0].origin_tick,
        Tick::ZERO,
        "the message is stamped with the tick of the fact, not a later one"
    );
    assert_eq!(
        log.deliveries.len(),
        0,
        "a message born this tick has not travelled yet: birth is hop zero"
    );
    assert_eq!(
        log.messages[0].witnesses.len(),
        WITNESSES,
        "the town is crowded, so the witness list fills to its budget"
    );
}

// ------------------------------------------------------------------------ 有界路径

#[test]
fn the_budgets_are_the_documented_ones() {
    assert_eq!(
        information::MAX_HOPS,
        HOP_BUDGET,
        "the documented budget is four hops; changing it changes this test"
    );
    assert_eq!(information::MAX_RECIPIENTS_PER_TICK, RECIPIENTS_PER_HOP);
    assert_eq!(information::MAX_WITNESSES, WITNESSES);
}

#[test]
fn news_walks_exactly_one_being_per_hop_and_stops_at_the_budget() {
    let state = drive(TICKS);
    let log = log(&state);

    let first = log.messages.first().expect("a message must exist").id;
    let hops = hops_of(&state, first);
    assert_eq!(
        hops.iter().map(|(_, hop)| *hop).collect::<Vec<_>>(),
        vec![1, 2, 3, 4],
        "the crier offers a new neighbour every tick, so the news walks one being a tick until \
         the budget runs out: {hops:?}"
    );

    // 第五条边已在日志中——第十三个 being 在 tick 五遇见了第十四个——而
    // 没有任何东西走它。这是以事实而非常量陈述的天花板。
    let fifth = log
        .meetings
        .iter()
        .find(|(tick, _, _)| *tick == Tick::new(5))
        .expect("the fixture must offer a fifth hop");
    assert!(
        !log.deliveries
            .iter()
            .any(|(tick, delivery)| *tick == fifth.0 && delivery.message_id == first),
        "the message was still in the ledger at tick 5 but must not take a fifth hop: {fifth:?}"
    );

    for (tick, delivery) in &log.deliveries {
        assert!(
            delivery.hops >= 1 && delivery.hops <= HOP_BUDGET,
            "a hop is between one and {HOP_BUDGET}, got {} at tick {tick}",
            delivery.hops
        );
        assert!(
            !delivery.recipients.is_empty(),
            "an empty hop is not a fact worth recording: {delivery:?} at {tick}"
        );
        assert!(
            delivery.recipients.len() <= RECIPIENTS_PER_HOP,
            "at most {RECIPIENTS_PER_HOP} recipients in one hop, got {} at tick {tick}",
            delivery.recipients.len()
        );
    }
}

#[test]
fn a_message_advances_at_most_one_hop_per_tick() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut by_message: BTreeMap<u64, Vec<(Tick, u8)>> = BTreeMap::new();
    for (tick, delivery) in &log.deliveries {
        by_message
            .entry(delivery.message_id)
            .or_default()
            .push((*tick, delivery.hops));
    }

    for (message_id, mut hops) in by_message {
        hops.sort_unstable();
        let mut previous: Option<(Tick, u8)> = None;
        for (tick, hop) in hops {
            match previous {
                None => assert_eq!(hop, 1, "message {message_id} starts at hop one, got {hop}"),
                Some((last_tick, last_hop)) => {
                    assert!(
                        tick > last_tick,
                        "one hop per tick: message {message_id} has two hops at tick {tick}"
                    );
                    assert_eq!(
                        hop,
                        last_hop + 1,
                        "message {message_id} skips from hop {last_hop} to {hop}"
                    );
                }
            }
            previous = Some((tick, hop));
        }
    }
}

#[test]
fn reach_is_bounded_by_the_witnesses_and_the_hop_budget() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut believers: BTreeMap<u64, BTreeSet<EntityId>> = BTreeMap::new();
    for message in &log.messages {
        believers.insert(
            message.id,
            message
                .witnesses
                .iter()
                .copied()
                .collect::<BTreeSet<EntityId>>(),
        );
    }
    for (_, delivery) in &log.deliveries {
        believers
            .entry(delivery.message_id)
            .or_default()
            .extend(delivery.recipients.iter().copied());
    }

    // 设计承诺的上界：八个见证者，以及四跳各四个接收者。
    let ceiling = WITNESSES + RECIPIENTS_PER_HOP * HOP_BUDGET as usize;
    for (message_id, set) in &believers {
        assert!(
            set.len() <= ceiling,
            "message {message_id} reached {} beings, above the {ceiling} the budget allows",
            set.len()
        );
    }

    // 而夹具显示该上界是精确的，而非仅仅被满足：tick 零死亡的八个见证者，
    // 然后四跳各一个陌生人——四十个 being 中的十二个。
    let first = log.messages.first().expect("a message must exist").id;
    let reached = believers
        .get(&first)
        .expect("the first message reached somebody");
    assert_eq!(
        reached.len(),
        WITNESSES + usize::from(HOP_BUDGET),
        "eight witnesses plus one being a hop, and no further: {reached:?}"
    );
    assert!(
        reached.len() < state.society.beings.len(),
        "the news must not reach the whole town: {} of {}",
        reached.len(),
        state.society.beings.len()
    );
}

// ------------------------------------------------------------------- 无重复，无刷屏

#[test]
fn the_same_message_is_recorded_at_most_once_per_tick() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut seen: BTreeSet<(Tick, u64)> = BTreeSet::new();
    for (tick, delivery) in &log.deliveries {
        assert!(
            seen.insert((*tick, delivery.message_id)),
            "message {} wrote two hop facts at tick {tick}, which is the spam this must prevent",
            delivery.message_id
        );
    }

    // 诞生也是每条消息一次。
    let mut births: BTreeSet<u64> = BTreeSet::new();
    for message in &log.messages {
        assert!(
            births.insert(message.id),
            "message {} was born twice",
            message.id
        );
    }
}

#[test]
fn nobody_hears_the_same_message_twice() {
    let state = drive(TICKS);
    let log = log(&state);

    let mut heard: BTreeSet<(u64, EntityId)> = BTreeSet::new();
    for message in &log.messages {
        for witness in &message.witnesses {
            assert!(
                heard.insert((message.id, *witness)),
                "being {witness} witnessed message {} twice",
                message.id
            );
        }
    }
    for (_, delivery) in &log.deliveries {
        for recipient in &delivery.recipients {
            assert!(
                heard.insert((delivery.message_id, *recipient)),
                "being {recipient} heard message {} twice: hop facts are one record per pair",
                delivery.message_id
            );
        }
    }
}

// ------------------------------------------------------------------------- 触及的衰减

#[test]
fn influence_halves_with_every_hop() {
    let base = information::influence_at(0);
    assert_eq!(
        base,
        BasisPoints::HUNDRED_PERCENT,
        "a message is at full force where it is born"
    );
    for hop in 0..HOP_BUDGET {
        let here = information::influence_at(hop);
        let next = information::influence_at(hop + 1);
        assert!(
            next < here,
            "influence must fall with distance: hop {hop} is {here:?}, hop {} is {next:?}",
            hop + 1
        );
        assert_eq!(
            next.get() * 2,
            here.get(),
            "influence halves per hop: hop {hop} is {here:?}, hop {} is {next:?}",
            hop + 1
        );
    }

    // 日志与表格一致：每一条跳事实都携带其距离的影响。
    let state = drive(TICKS);
    let log = log(&state);
    assert!(
        !log.deliveries.is_empty(),
        "nothing spread, so nothing decayed"
    );
    for (tick, delivery) in &log.deliveries {
        assert_eq!(
            delivery.influence,
            information::influence_at(delivery.hops),
            "hop {} at tick {tick} must carry the influence of its distance",
            delivery.hops
        );
    }

    // 更长的路径严格更弱：最后一跳总是最安静的。
    let deepest = log
        .deliveries
        .iter()
        .map(|(_, delivery)| delivery.hops)
        .max()
        .expect("at least one hop");
    let shallowest = log
        .deliveries
        .iter()
        .map(|(_, delivery)| delivery.hops)
        .min()
        .expect("at least one hop");
    assert_eq!(deepest, HOP_BUDGET, "the news does spend its whole budget");
    assert!(
        information::influence_at(deepest) < information::influence_at(shallowest),
        "the deepest hop must be quieter than the first: {deepest} vs {shallowest}"
    );
}

// --------------------------------------------------------------------------- determinism

#[test]
fn the_same_world_twice_spreads_the_same_news() {
    let left = drive(TICKS);
    let right = drive(TICKS);

    assert_eq!(
        world_sim::state_hash(&left),
        world_sim::state_hash(&right),
        "same seed, same world, same hash"
    );

    let (left_log, right_log) = (log(&left), log(&right));
    assert_eq!(
        left_log
            .messages
            .iter()
            .map(|message| (message.id, message.origin_tick, message.witnesses.clone()))
            .collect::<Vec<_>>(),
        right_log
            .messages
            .iter()
            .map(|message| (message.id, message.origin_tick, message.witnesses.clone()))
            .collect::<Vec<_>>(),
        "the same deaths father the same messages"
    );
    assert_eq!(
        left_log
            .deliveries
            .iter()
            .map(|(tick, delivery)| (
                *tick,
                delivery.message_id,
                delivery.hops,
                delivery.influence,
                delivery.recipients.clone()
            ))
            .collect::<Vec<_>>(),
        right_log
            .deliveries
            .iter()
            .map(|(tick, delivery)| (
                *tick,
                delivery.message_id,
                delivery.hops,
                delivery.influence,
                delivery.recipients.clone()
            ))
            .collect::<Vec<_>>(),
        "and the same hops carry them"
    );
}
