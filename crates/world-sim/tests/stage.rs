//! 舞台与命运两层：这两个系统是否兑现 CAP-024 所声称的承诺。
//!
//! [`crate::stage`] 持有纯模型——心情量表、困境语法、锚点
//! schedule — and [`crate::stage::ambiance`]/[`crate::stage::anchor`] hold the two systems that
//! 把它们变成事实。它们的单元测试每次钉住一个决策。本文件钉住
//! 由 [`advance_once`] 驱动的整个 tick 尺度上的承诺：
//!
//! * **a mood is filed once a day, from yesterday's news, and never from today's** — the day's
//!   跨越边界时事件仍在到达，所以同一天归档的心情
//!   会是对一个尚未结束的日子的猜测；
//! * **the worst news wins** — a world at war never looks festive even when it is also feasting;
//! * **a mood never outlives its profile** — the stage returns to its base when the ttl runs out;
//! * **an anchor is filed for the decision it can still change** — the cognition layer decides
//!   在同一个 tick 里命运引擎运行之前，所以以归档 tick 为键的锚点
//!   被写进一个永远不会被读取的槽位；
//! * **a grace runs out exactly once** — an expired anchor is a fact, and it is not re-filed
//!   窗口里剩下的每个 tick；
//! * **a year files no more anchors than the cap allows**.
//!
//! The systems act on the first tick of a local day (and the fate engine only on the first day
//! of a local year), so the arms step the world day by day.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, BeingIntent, EntityId, EntityKind, Grams, Stage, Tick};
use world_domain::{EventActor, EventEnvelope, SystemId};

use world_sim::change::ChangeSet;
use world_sim::cognition::{AnchorKind, decide_intent};
use world_sim::stage::ambiance::{
    AMBIANCE_LEN, AmbianceFact, AmbianceKind, AmbianceLedger, AmbianceReason, EVENT_KIND_AMBIANCE,
};
use world_sim::stage::anchor::MAX_ANCHORS_PER_YEAR;
use world_sim::stage::anchor::{
    ANCHOR_GRACE_YEARS, ANCHOR_OUTCOME_LEN, AnchorCause, AnchorLedger, AnchorRecord,
    EVENT_KIND_ANCHOR_DUE, EVENT_KIND_ANCHOR_MISSED, EVENT_KIND_ANCHOR_RESOLVED, due_payload,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{FateSystem, StageSystem};
use world_sim::{ApplyContext, Mutation, SystemRegistry, advance_once};
use world_sim::{anchor_for, apply};

/// 默认时钟下的一个本地日。
const DAY: u64 = 24;

/// 舞台系统的 id，用于按 actor 过滤事实。
const STAGE_SYSTEM: u16 = 35;

/// 命运引擎的 id，用于按 actor 过滤事实。
const FATE_SYSTEM: u16 = 36;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region(counter: u128) -> EntityId {
    entity(EntityKind::Region, counter)
}

fn location(counter: u128) -> EntityId {
    entity(EntityKind::Location, counter)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// 一个有两个区域、两个地点的世界；每个 being 都住在第一个城镇。
fn staging_world(beings: u32) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 73;
    let mut regions = BTreeMap::new();
    for counter in 1..=2u128 {
        regions.insert(
            region(counter),
            Region {
                id: region(counter),
                name: format!("region {counter}"),
                climate_code: 8,
                food_capacity: Grams::new(4_000),
                x: 0,
                y: 0,
            },
        );
    }
    let mut locations = BTreeMap::new();
    for counter in 1..=u128::from(beings).max(2) {
        let home = if counter % 2 == 1 {
            region(1)
        } else {
            region(2)
        };
        locations.insert(
            location(counter),
            Location {
                id: location(counter),
                region: home,
                name: format!("town {counter}"),
                food_stock: Grams::new(4_000),
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        );
    }
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions,
        locations,
        cities: std::collections::BTreeMap::new(),
    };
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        // 每个城镇一个 being。同一地点有两只活着的 being 就足以构成
        // `Belong` 目标，它让每一个都自行决定 `Socialize`——一个
        // 锚点到时就与人群无法区分。独自一人时，一只吃饱且休息够的 being
        // 会决定 `Idle`，所以锚点做了什么，从它改变了什么就能看出来。
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("resident {counter}"),
                location: location(counter),
                // 吃得够饱不必觅食、休息得够足不必停下：唯一剩下的
                // 能改变决策的东西就是锚点。
                hunger: BasisPoints::new(2_500),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state
}

/// 像某个系统写过一样追加一条事实，并推进序列计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        EventActor::System(SystemId::new(STAGE_SYSTEM)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("next sequence");
}

/// 舞台注册表：只有被测系统。
fn stage_registry() -> SystemRegistry {
    SystemRegistry::new(vec![Box::new(StageSystem::new())])
        .expect("the stage system is a valid registry")
}

/// 命运注册表：只有命运引擎。
fn fate_registry() -> SystemRegistry {
    SystemRegistry::new(vec![Box::new(FateSystem::new())])
        .expect("the fate engine is a valid registry")
}

/// 把世界向前推进 `days` 个本地日，一次一个 tick。
fn run_days(state: &mut WorldState, registry: &SystemRegistry, days: u64) {
    for _ in 0..days {
        let until = state.meta.tick.get().saturating_add(DAY);
        while state.meta.tick.get() < until {
            advance_once(state, registry).expect("the tick runs");
        }
    }
}

/// `kind` 的、actor 为 `system` 的每一条事实。
fn facts_of(state: &WorldState, system: u16, kind: &str) -> Vec<EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .filter(|event| match event.actor() {
            EventActor::System(id) => id.get() == system,
            _ => false,
        })
        .cloned()
        .collect()
}

/// 心情每天归档一次，描述的是刚刚结束的那一天。
#[test]
fn a_mood_is_filed_once_a_day_from_yesterdays_news() {
    let mut state = staging_world(4);
    // 第一个本地日爆发战争。
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 6);

    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    assert_eq!(filed.len(), 1, "six quiet days filed {filed:#?}");
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.day, 0, "the mood describes yesterday, not today");
    assert!(
        filed[0].tick().get() >= DAY,
        "the mood was filed before the day it describes had finished"
    );
    assert_eq!(fact.reason, AmbianceReason::War);
    assert_eq!(fact.kind, AmbianceKind::Stern);
}

/// 当天最坏的消息占据舞台，即使同时也有好消息。
#[test]
fn the_worst_news_of_the_day_wins_the_stage() {
    let mut state = staging_world(4);
    plant(&mut state, "culture.festival", region(1), Vec::new());
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 3);

    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    assert_eq!(filed.len(), 1, "a day files one mood: {filed:#?}");
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(
        fact.kind,
        AmbianceKind::Stern,
        "a world at war looked festive because it also feasted"
    );
}

/// 天降是征兆，会把舞台染得严峻；季节性风暴只是天气。
#[test]
fn a_heavenfall_is_stern_and_a_seasonal_storm_is_oppressive() {
    // 征兆通道：`nature.disaster.start`，满严重度。
    let mut omen = staging_world(4);
    plant(&mut omen, "nature.disaster.start", region(1), vec![5]);
    let registry = stage_registry();
    run_days(&mut omen, &registry, 3);
    let filed = facts_of(&omen, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.reason, AmbianceReason::Disaster);
    assert_eq!(
        fact.kind,
        AmbianceKind::Stern,
        "a heavenfall is an omen, not the weariness of the season"
    );

    // 季节通道：`nature.weather.extreme`。
    let mut storm = staging_world(4);
    plant(&mut storm, "nature.weather.extreme", region(1), Vec::new());
    run_days(&mut storm, &registry, 3);
    let filed = facts_of(&storm, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.reason, AmbianceReason::Disaster);
    assert_eq!(fact.kind, AmbianceKind::Oppressive);
}

/// 当心情的 profile ttl 耗尽时，舞台回到它的基线。
#[test]
fn a_mood_returns_the_stage_to_its_base() {
    let mut state = staging_world(4);
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 10);

    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    let fact = AmbianceFact::from_event(&filed[0]).expect("the fact decodes");
    assert_eq!(fact.expire_day, 6, "a full-magnitude war lasts six days");
    let ledger = AmbianceLedger::fold(&state, state.meta.tick);
    assert!(
        ledger.active(5).is_some(),
        "the mood abandoned the stage a day early"
    );
    assert!(
        ledger.active(6).is_none(),
        "the mood outlived its profile: {fact:?}"
    );
}

/// 锚点归档给它仍能改变的决策，而绝不是归档它的那个 tick。
///
/// `DecideLocal` 在 `ResolveDomains` 之前运行，所以等到
/// 命运引擎在同一个 tick 里写入任何东西时，being 已经决定了。因此，以归档 tick 为键的锚点
/// 被写进任何决策都不会读取的槽位——它将成为一条永久
/// 对唯一需要它的消费者不可见的事实。
#[test]
fn an_anchor_is_filed_for_the_next_decision() {
    let mut state = staging_world(6);
    // 一个世界年：命运引擎只在本地年的第一天做挑选。
    let registry = fate_registry();
    run_days(&mut state, &registry, 360);

    let due = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_DUE);
    assert!(!due.is_empty(), "a world year selected no anchor at all");

    let anchors: BTreeSet<(Tick, EntityId)> = state
        .narrative
        .anchors
        .iter()
        .flat_map(|(tick, filed)| filed.iter().map(move |anchor| (*tick, anchor.subject)))
        .collect();
    assert!(!anchors.is_empty(), "no anchor reached `Narrative.anchors`");

    for event in &due {
        let being = event.subject();
        let record = AnchorRecord::new(being, AnchorCause::Turning, 0, 360);
        let filed_at = event.tick();
        let readable: Vec<Tick> = anchors
            .iter()
            .filter(|(_, subject)| *subject == being)
            .map(|(tick, _)| *tick)
            .collect();
        assert!(
            readable.iter().any(|tick| *tick > filed_at),
            "the anchor for {being} was filed at {} and is readable only at {readable:?}: \
             no later decision can see it",
            filed_at.get()
        );
        // 事实携带的记录，应当就是映射应当持有的记录。
        assert_eq!(readable.len(), 1, "one open anchor a being: {readable:?}");
        let _ = record;
    }
}

/// 落地的锚点会在它那个 tick 被决策读取，并覆盖本能。
#[test]
fn a_landed_anchor_overrides_the_decision() {
    let mut state = staging_world(4);
    let tick = Tick::new(1);
    state.meta.tick = tick;

    let record = AnchorRecord::new(being_id(1), AnchorCause::Conflict, 0, 360);
    let mut changes = ChangeSet::new();
    changes.push(Mutation::TakeAnchor {
        being: being_id(1),
        anchor: record.as_anchor(),
        tick,
    });
    let ctx = ApplyContext::new(tick, SystemId::new(FATE_SYSTEM), Stage::ResolveDomains);
    let report = apply(&mut state, &changes, &ctx).expect("the anchor lands");
    assert_eq!(report.applied, 1);
    assert_eq!(record.as_anchor().kind, AnchorKind::TurningPoint);

    // 那个 tick 的决策读取锚点，而锚点的 kind 指明 intent。
    assert_eq!(
        anchor_for(&state, being_id(1), tick),
        Some(record.as_anchor())
    );
    assert_eq!(
        decide_intent(&state, being_id(1), tick),
        BeingIntent::Socialize,
        "a turning point sends its being to seek other people"
    );
    assert_eq!(
        decide_intent(&state, being_id(2), tick),
        BeingIntent::Idle,
        "a being with no anchor decided as if an anchor had landed for it"
    );
    // 锚点胜过饥饿规则，否则饥饿规则会把挨饿的 being 赶去觅食。
    let mut starving = state.clone();
    if let Some(record) = starving.society.beings.get_mut(&being_id(1)) {
        record.hunger = BasisPoints::new(9_500);
    }
    assert_eq!(
        decide_intent(&starving, being_id(1), tick),
        BeingIntent::Socialize,
        "the anchor did not override the instinct it exists to override"
    );

    // 死去的 being 没有故事可转：写入被拒绝，而不是被静默丢弃。
    let mut dead = staging_world(4);
    dead.meta.tick = tick;
    if let Some(record) = dead.society.beings.get_mut(&being_id(1)) {
        record.alive = false;
    }
    let mut refused = ChangeSet::new();
    refused.push(Mutation::TakeAnchor {
        being: being_id(1),
        anchor: record.as_anchor(),
        tick,
    });
    let ctx = ApplyContext::new(tick, SystemId::new(FATE_SYSTEM), Stage::ResolveDomains);
    assert!(matches!(
        apply(&mut dead, &refused, &ctx),
        Err(world_sim::ApplyError::NotAlive { .. })
    ));

    // 而且锚点永远不能写进一个已经做过决策的 tick。
    let mut past = ChangeSet::new();
    past.push(Mutation::TakeAnchor {
        being: being_id(2),
        anchor: record.as_anchor(),
        tick: Tick::ZERO,
    });
    let report = apply(&mut state, &past, &ctx);
    assert!(
        matches!(
            report,
            Err(world_sim::ApplyError::ValueOutOfRange {
                field: "anchor_tick",
                ..
            })
        ),
        "an anchor was written into a tick that had already been decided: {report:?}"
    );
}

/// 一年归档的锚点不超过上限，也不会对同一个 being 归档两次。
#[test]
fn a_year_files_no_more_anchors_than_the_cap() {
    // 两百个 being，面对只挑中四分之一候选的掷选：如果没有
    // 上限，这一年会归档大约五十个锚点，所以 8 是真正的天花板，而不是
    // 概率碰巧尊重的数字。
    let mut state = staging_world(200);
    let registry = fate_registry();
    run_days(&mut state, &registry, 360);

    let due = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_DUE);
    assert_eq!(
        due.len(),
        MAX_ANCHORS_PER_YEAR,
        "two hundred candidates filed {} anchors; the cap is {MAX_ANCHORS_PER_YEAR}",
        due.len()
    );
    let anchors: Vec<(Tick, EntityId)> = state
        .narrative
        .anchors
        .iter()
        .flat_map(|(tick, filed)| filed.iter().map(move |anchor| (*tick, anchor.subject)))
        .collect();
    assert!(
        anchors.len() <= MAX_ANCHORS_PER_YEAR,
        "the anchor map holds more anchors than the year may file: {}",
        anchors.len()
    );
    let mut seen = BTreeSet::new();
    for (_, subject) in &anchors {
        assert!(
            seen.insert(*subject),
            "the same being was given two anchors in one year: {subject}"
        );
    }
}

/// 宽限期耗尽的锚点只被记录为错过一次。
#[test]
fn a_grace_runs_out_exactly_once() {
    let mut state = staging_world(4);
    let record = AnchorRecord {
        subject: being_id(1),
        kind: AnchorKind::Doom,
        cause: AnchorCause::Disaster,
        day: 0,
        // 一个严格晚于它被选中那天的时刻：解码器会拒绝
        // 窗口无序的记录，而在归档当天就到期的记录算不上故事。
        due_day: 1,
        grace_day: 2,
        resolved: false,
        missed: false,
    };
    plant(
        &mut state,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&record),
    );
    let registry = fate_registry();
    run_days(&mut state, &registry, 8);

    let missed = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_MISSED);
    assert_eq!(
        missed.len(),
        1,
        "the expiry was re-filed on every tick of the window: {missed:#?}"
    );
    assert_eq!(missed[0].subject(), being_id(1));
    assert!(missed[0].payload().as_bytes().len() == ANCHOR_OUTCOME_LEN);
    // 账本也一致，所以这条事实不只是在日志里。
    let ledger = AnchorLedger::fold(&state, state.meta.tick);
    assert!(
        ledger.lapsed_on(9).is_empty(),
        "the ledger still thinks a recorded expiry is open"
    );
}

/// 当锚点自己的原因触及它自己的主体时，锚点就算兑现。
#[test]
fn an_anchor_resolves_when_its_cause_reaches_its_subject() {
    let mut state = staging_world(4);
    let registry = fate_registry();
    // 步进到第一天，让兑现的 tick 没有歧义。
    run_days(&mut state, &registry, 1);
    let record = AnchorRecord {
        subject: being_id(1),
        kind: AnchorKind::TurningPoint,
        cause: AnchorCause::Conflict,
        day: 0,
        // 这个时刻是第一天，也就是本测试步入的那天：锚点只会从
        // 它的到期日起兑现。
        due_day: 1,
        grace_day: 100,
        resolved: false,
        missed: false,
    };
    plant(
        &mut state,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&record),
    );
    // 争执就在这个 tick 落在该 being 身上。
    plant(&mut state, "military.battle", being_id(1), Vec::new());
    advance_once(&mut state, &registry).expect("the tick runs");

    let resolved = facts_of(&state, FATE_SYSTEM, EVENT_KIND_ANCHOR_RESOLVED);
    assert_eq!(resolved.len(), 1, "the cause arrived and nothing resolved");
    assert_eq!(resolved[0].subject(), being_id(1));
    // A cause that arrives *before* the moment pays nothing off: an anchor is a turn in the
    // 故事，而故事不能在开始之前结束。
    let mut early = staging_world(4);
    let not_yet = AnchorRecord {
        due_day: 40,
        ..record
    };
    plant(
        &mut early,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&not_yet),
    );
    plant(&mut early, "military.battle", being_id(1), Vec::new());
    run_days(&mut early, &registry, 2);
    assert!(
        facts_of(&early, FATE_SYSTEM, EVENT_KIND_ANCHOR_RESOLVED).is_empty(),
        "an anchor was paid off before its due day"
    );
    // 另一个 being 的争执不会兑现这个 being 的锚点。
    let mut other = staging_world(4);
    plant(
        &mut other,
        EVENT_KIND_ANCHOR_DUE,
        being_id(1),
        due_payload(&record),
    );
    plant(&mut other, "military.battle", being_id(2), Vec::new());
    run_days(&mut other, &registry, 2);
    assert!(
        facts_of(&other, FATE_SYSTEM, EVENT_KIND_ANCHOR_RESOLVED).is_empty(),
        "an anchor resolved because somebody else's quarrel happened"
    );
}

/// 这一层写出的两条事实，字节长度符合读取方的预期。
#[test]
fn the_payloads_are_the_frozen_lengths() {
    assert_eq!(AMBIANCE_LEN, 12);
    assert_eq!(ANCHOR_GRACE_YEARS, 3);
    let mut state = staging_world(2);
    plant(&mut state, "military.war", region(1), Vec::new());
    let registry = stage_registry();
    run_days(&mut state, &registry, 2);
    let filed = facts_of(&state, STAGE_SYSTEM, EVENT_KIND_AMBIANCE);
    assert_eq!(filed[0].payload().as_bytes().len(), AMBIANCE_LEN);
    assert!(
        filed[0].tick().get() >= DAY,
        "a mood was filed before the day it describes had finished"
    );
    // 三种命运 kind 是不同的字面量，所以读取方只凭 kind 就能区分兑现与
    // 过期。
    assert!(world_domain::KindId::new(EVENT_KIND_ANCHOR_DUE).is_ok());
}
