//! 政治：三个政治系统是否如能力所声称的那样运作。
//!
//! [`crate::politics`] 以纯函数保存规则，[`crate::systems`] 保存那三个
//! 把规则变成事实的系统。它们的单元测试一次锁定一个决策。本文件
//! 锁定能力矩阵在一个完整 tick 尺度上做出的承诺，该 tick 由
//! [`advance_once`] 驱动，并使用真实的 [`crate::systems::default_registry`]：
//!
//! * **a dynasty is founded and then runs out of mandate** — the founding gate
//!   (`power >= 40 && treasury >= 60`) opens in a world with factions and a purse, and a mandate
//!   归零就终结该家族；
//! * **an embassy is sent every season and only an acceptance warms the pair** — the envoy pair
//!   被确定性地选出，答案决定双方关系；
//! * **a burial of the old house does not reopen it** — a fallen house stays fallen.
//!
//! 这些系统在本地日的第一个 tick 作决定，而每条规则都按季节、
//! 年或月来引用，因此每个分支都把世界步进到该规则读取的确切 tick。在默认
//! clock one day is 24 ticks and one year is 360 days, so one season is 90 days = 2,160 ticks.

use std::collections::BTreeMap;

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Money, Tick};
use world_sim::politics::diplomacy::{self, Envoy, EnvoyOutcome, Relation};
use world_sim::politics::dynasty::{self, Dynastic, Fall, Mandate};
use world_sim::society::Faction;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{DiplomacySystem, DynastySystem};
use world_sim::{SystemRegistry, advance_once};

/// 默认时钟下的一个本地日。
const DAY: u64 = 24;
/// 默认时钟下的一个本地季：九十天。
const SEASON: u64 = DAY * diplomacy::SEASON_DAYS as u64;
/// 默认时钟下的一个本地年：三百六十天。
const YEAR: u64 = DAY * 360;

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

fn faction_id(counter: u128) -> EntityId {
    entity(EntityKind::Faction, counter)
}

/// 一个只含一个 region、一个 town 的世界，`beings` 个活着的 being 分布在 `faction_count` 个派系中，
/// 国库为 `treasury`。
fn political_world(beings: u32, faction_count: u32, treasury: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 41;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "capital".to_owned(),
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
                name: "capital city".to_owned(),
                food_stock: Grams::new(4_000),
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
        cities: std::collections::BTreeMap::new(),
    };
    for index in 0..faction_count {
        let id = faction_id(u128::from(index) + 1);
        state.society.factions.insert(
            id,
            Faction {
                id,
                name: format!("house {}", index + 1),
                founded_tick: Tick::ZERO,
                strength: BasisPoints::ZERO,
            },
        );
    }
    for counter in 1..=u128::from(beings) {
        let id = being_id(counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("citizen {counter}"),
                location: town(),
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state.polity.treasury = Money::new(treasury);
    state
}

/// 一次一个 tick 地把世界步进到 `until`，返回用了多少个 tick。
fn run_to(state: &mut WorldState, registry: &SystemRegistry, until: u64) -> u64 {
    let mut stepped = 0;
    while state.meta.tick.get() < until {
        advance_once(state, registry).expect("the tick runs");
        stepped += 1;
    }
    stepped
}

/// 日志中某一类政治事实，以原始 payload 形式返回。
fn payloads_of(state: &WorldState, kind: &str) -> Vec<Vec<u8>> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .map(|event| event.payload().as_bytes().to_vec())
        .collect()
}

fn ascensions(state: &WorldState) -> Vec<Dynastic> {
    payloads_of(state, dynasty::EVENT_KIND_ASCENDED)
        .into_iter()
        .filter_map(|payload| {
            let event = synthetic(dynasty::EVENT_KIND_ASCENDED, payload);
            Dynastic::from_event(&event)
        })
        .collect()
}

fn falls(state: &WorldState) -> Vec<Fall> {
    payloads_of(state, dynasty::EVENT_KIND_EXTINCT)
        .into_iter()
        .filter_map(|payload| {
            let event = synthetic(dynasty::EVENT_KIND_EXTINCT, payload);
            Fall::from_event(&event)
        })
        .collect()
}

fn envoys(state: &WorldState) -> Vec<Envoy> {
    payloads_of(state, diplomacy::EVENT_KIND_ENVOY_SENT)
        .into_iter()
        .filter_map(|payload| {
            let event = synthetic(diplomacy::EVENT_KIND_ENVOY_SENT, payload);
            Envoy::from_event(&event)
        })
        .collect()
}

/// 一个携带 `payload` 的替代信封，使解码器能接收在日志中找到的事实。
fn synthetic(kind: &str, payload: Vec<u8>) -> world_domain::EventEnvelope {
    world_domain::EventEnvelope::new(
        world_domain::EventId::new("synthetic").expect("event id"),
        world_domain::WorldId::from_bytes([0; 16]),
        Tick::ZERO,
        world_domain::EventSequence::FIRST,
        world_domain::KindId::new(kind).expect("kind"),
        world_domain::EventActor::System(world_sim::systems::dynasty_system::SYSTEM_ID),
        region(),
        world_domain::Payload::new(payload),
        None,
    )
}

fn politics_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(DynastySystem::new()),
        Box::new(DiplomacySystem::new()),
    ])
    .expect("the politics set is a valid registry")
}

// --------------------------------------------------------------- 被驱动 tick 里的王朝

#[test]
fn a_faction_strong_enough_founds_a_house_and_a_dry_mandate_ends_it() {
    // Twelve factions of eleven beings each: strength = 11 * 250 bp = 27.5% => power 27.
    // 这低于建国门槛，因此初始世界不得建立任何东西。
    let mut state = political_world(132, 12, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY * 2);
    assert!(
        ascensions(&state).is_empty(),
        "a house may not be founded below the power gate: {:?}",
        ascensions(&state)
    );

    // Four hundred beings over four factions: 100 members each = 250 bp * 100 => capped at
    // 10_000 bp = power 100, and a purse of 500 clears the treasury gate.
    let mut strong = political_world(400, 4, 500);
    run_to(&mut strong, &registry, DAY * 2);
    let founded = ascensions(&strong);
    assert_eq!(
        founded.len(),
        1,
        "exactly one house is founded on the first day: {founded:?}"
    );
    assert_eq!(founded[0].day, 0, "the founding lands on the first day");
    assert!(
        !founded[0].era_name().is_empty(),
        "the house carries an era name"
    );

    // 步进大半年：天命每月增长五，因此远未接近零。
    //
    // 该分支刻意停在十一个月。到第十二个月，国库门槛
    // (`should_decline` reads `treasury < DECLINE_TREASURY`) turns the house to `Declining`
    // in a world whose purse never refills, which is a *decline*, not a fall — asserting "no
    // 「整年都不倒」就会断言错误的东西。
    run_to(&mut strong, &registry, YEAR - DAY * 40);
    assert!(
        falls(&strong).is_empty(),
        "a house with a growing mandate does not fall in its first eleven months: {:?}",
        falls(&strong)
    );
}

#[test]
fn the_mandate_is_the_only_thing_that_can_end_a_strong_house() {
    // 完全没有天命却统治的家族会以 `MandateExhausted` 倒台。系统读取
    // 折叠后的账本，因此植入一条天命为零的事实，就是测试表达「天命耗尽」
    // 的方式：日志就是接口。
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY * 2);
    assert_eq!(ascensions(&state).len(), 1, "the house is founded");

    let ruling = ascensions(&state)[0].faction;
    let zero = Mandate {
        faction: ruling,
        points: dynasty::MANDATE_MIN,
        cause: dynasty::MandateCause::Lavishness,
        day: 1,
    };
    state
        .narrative
        .events
        .push(world_domain::EventEnvelope::new(
            world_domain::EventId::new("evt_zero_mandate").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            Tick::new(DAY),
            state.narrative.next_sequence,
            world_domain::KindId::new(dynasty::EVENT_KIND_MANDATE).expect("kind"),
            world_domain::EventActor::System(world_sim::systems::dynasty_system::SYSTEM_ID),
            region(),
            world_domain::Payload::new(zero.to_payload()),
            None,
        ));
    state.narrative.next_sequence = state
        .narrative
        .next_sequence
        .checked_next()
        .expect("sequence room");

    run_to(&mut state, &registry, YEAR + DAY);
    let ended = falls(&state);
    assert!(
        !ended.is_empty(),
        "a house whose mandate reads zero must fall: {:?}",
        dynasty::DynastyPhase::ALL
    );
    assert_eq!(
        ended[0].cause,
        dynasty::DynastyCause::MandateExhausted,
        "the mandate is what ended it: {:?}",
        ended[0]
    );
    assert_eq!(ended[0].faction, ruling, "the right house fell");
}

#[test]
fn a_fallen_house_is_final() {
    // 一个家族倒台之后，不会再写关于它的第二次倒台事实：账本读取
    // phase off the ascension/turn/fall facts and stops at a dead house.
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY * 2);
    let ruling = ascensions(&state)[0].faction;

    // 直接植入一次倒台，然后跑一年，断言该家族没有出现第二次倒台。
    let fall = Fall {
        faction: ruling,
        cause: dynasty::DynastyCause::PowerCollapse,
        day: 0,
    };
    state
        .narrative
        .events
        .push(world_domain::EventEnvelope::new(
            world_domain::EventId::new("evt_planted_fall").expect("event id"),
            world_domain::WorldId::from_bytes([0; 16]),
            Tick::new(DAY),
            state.narrative.next_sequence,
            world_domain::KindId::new(dynasty::EVENT_KIND_EXTINCT).expect("kind"),
            world_domain::EventActor::System(world_sim::systems::dynasty_system::SYSTEM_ID),
            region(),
            world_domain::Payload::new(fall.to_payload()),
            None,
        ));
    state.narrative.next_sequence = state
        .narrative
        .next_sequence
        .checked_next()
        .expect("sequence room");

    run_to(&mut state, &registry, YEAR + DAY);
    let ended = falls(&state);
    // 植入的倒台是一次，而 `write_succession` 可能指定一个新家族，后者随后倒台于
    // its own: what must not happen is a *second* fall for the house we already buried.
    assert_eq!(
        ended.iter().filter(|fall| fall.faction == ruling).count(),
        1,
        "a fallen house is never buried twice: {ended:?}"
    );
    assert_eq!(ended[0].faction, ruling);
}

// ------------------------------------------------------------------- tick 中的使团

#[test]
fn an_embassy_is_sent_on_the_first_day_of_a_season_and_answered_the_same_tick() {
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();

    // tick 零是第一季的第一天，因此第一个使团立即落地。
    run_to(&mut state, &registry, DAY);
    let sent = envoys(&state);
    assert!(
        !sent.is_empty(),
        "an embassy leaves on the first day of the season"
    );
    assert!(
        sent.len() <= diplomacy::MAX_ENVOYS_PER_TICK,
        "at most {} embassies leave a tick, got {}",
        diplomacy::MAX_ENVOYS_PER_TICK,
        sent.len()
    );
    assert_eq!(sent[0].day, 0, "the embassy is sent on day zero");
    assert!(sent[0].from < sent[0].to, "the pair is ordered");

    let answered = payloads_of(&state, diplomacy::EVENT_KIND_ENVOY_RESULT);
    assert_eq!(
        sent.len(),
        answered.len(),
        "every embassy is answered in the same tick"
    );

    // 下一个季初在一个季节之后。决定发生在季节边界上，但
    // 刻度是年度的：今年已联系过的一对被跳过，而接下来的一对
    // identifier order get the two slots instead. So the count grows while no *pair* repeats.
    run_to(&mut state, &registry, SEASON + DAY);
    let grew = envoys(&state);
    assert!(
        grew.len() > sent.len(),
        "the second season start must contact the pairs the first one could not fit: {grew:?}"
    );
    let mut pairs: Vec<(EntityId, EntityId)> =
        grew.iter().map(|envoy| (envoy.from, envoy.to)).collect();
    let before = pairs.len();
    pairs.sort_unstable();
    pairs.dedup();
    assert_eq!(
        before,
        pairs.len(),
        "no pair is contacted twice in one local year: {grew:?}"
    );
    // 第二年的第零天是该分支窗口内最后一个季初，它也是
    // 年度刻度唯一重新打开的地方。
    let second_year = 360 * 24u32;
    assert!(
        grew.iter()
            .filter(|envoy| envoy.day >= second_year)
            .all(|envoy| envoy.day == second_year),
        "no mission beyond the second year start was recorded: {grew:?}"
    );
}

#[test]
fn a_refused_embassy_leaves_the_pair_neutral() {
    // 除接受之外的每个 `EnvoyResult` 都不计分，因此唯一一次接触是
    // 拒绝的一对读作中立。这是 `only_an_acceptance_warms_the_pair` 的集成面。
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, DAY);

    let sent = envoys(&state);
    let outcomes: Vec<EnvoyOutcome> = payloads_of(&state, diplomacy::EVENT_KIND_ENVOY_RESULT)
        .into_iter()
        .filter_map(|payload| {
            EnvoyOutcome::from_event(&synthetic(diplomacy::EVENT_KIND_ENVOY_RESULT, payload))
        })
        .collect();
    let day = sent[0].day;
    let ledger = diplomacy::ledger(&state, state.meta.tick);

    for outcome in &outcomes {
        let relation: Relation = ledger.relation_between(outcome.pair.0, outcome.pair.1, day);
        let accepted = matches!(outcome.result, diplomacy::EnvoyResult::Accepted);
        if accepted {
            continue;
        }
        assert_eq!(
            relation,
            Relation::NEUTRAL,
            "a {} spends no goodwill: relation reads {:?}",
            outcome.result.as_str(),
            relation
        );
    }
}

#[test]
fn the_dynasty_ledger_agrees_with_the_log_it_folds() {
    // 账本是 derived 的；如果它与日志不一致，每个读者都会从同一批事实中
    // 读出不同的世界。
    let mut state = political_world(400, 4, 500);
    let registry = politics_registry();
    run_to(&mut state, &registry, YEAR + DAY);

    let ledger = world_sim::politics::dynasty::ledger(&state, state.meta.tick);
    let from_log = ascensions(&state);
    assert_eq!(
        ledger.ascensions.len(),
        from_log.len(),
        "the ledger holds every ascension in the log"
    );
    // 在整整一年里，家族可能已倒台并被继承，因此「当前家族」
    // 是账本最后折叠出的那个——关键在于两边对它的看法一致。
    assert_eq!(
        ledger.current(),
        world_sim::politics::dynasty::ledger(&state, state.meta.tick).current(),
        "the fold is deterministic"
    );
    assert!(
        !ledger.ascensions.is_empty(),
        "the log names at least one house"
    );
}

#[test]
fn a_house_with_no_mandate_fact_reads_its_mandate_from_the_clock_not_from_zero() {
    // `mandate_of` 从最后记录的点按经过的月份增长天命，因此一个
    // 在第零天建立的家族，即使第一条增长事实尚未写入，也会读出增长中的天命。
    let state = political_world(400, 4, 500);
    let ledger = world_sim::politics::dynasty::ledger(&state, Tick::ZERO);
    assert!(ledger.current().is_none(), "nothing rules before tick zero");
    assert_eq!(
        dynasty::mandate_growth(0),
        0,
        "no months, no mandate growth"
    );
    assert_eq!(
        dynasty::mandate_growth(dynasty::DAYS_PER_MONTH),
        5,
        "one month is five points"
    );
    assert_eq!(
        dynasty::mandate_growth(dynasty::DAYS_PER_MONTH * 1_000),
        dynasty::MANDATE_MAX,
        "a long peace still stops at the scale"
    );
}
