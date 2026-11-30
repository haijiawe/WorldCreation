//! 军事：战争与军衔系统是否守住该能力所声称的承诺。
//!
//! [`crate::military`] 持有记录模型、强度分级与伤亡算术，把它们作为
//! 纯函数；[`crate::systems`] 持有把规则变成事实的那两个系统。它们的单元
//! 测试一次钉住一个决策。本文件在由
//! [`advance_once`] 驱动的一整个 tick 的尺度上钉住这些承诺，注册表只包含这两个军事系统，因此日志中的每条死亡
//! 事实都来自一场战斗，也没有别的系统可以为此背锅：
//!
//! * **a hostile pair goes to war** — a relation at the bottom of the scale declares, once, and the
//!   原因是从该关系中读取的；
//! * **every battle's casualty is a being that is actually dead** — the alive count, the death facts
//!   与伤亡计数在每个 tick 上都一致；
//! * **a house that cannot field an army makes peace** — a war with a faction below
//!   在 [`crate::military::WAR_MIN_MEMBERS`] 之下的战争会在下一个日界结束；
//! * **merit is the only way up the ladder, one rung at a time** — a promotion record always sits
//!   恰好比前一级高一级。
//!
//! 这些系统在本地一天的第一个 tick 行动，而每条规则都按天计，因此每个分支
//! 都把世界推进到该规则读取的那个确切 tick。在默认时钟下一天是 24 个 tick。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{BasisPoints, EntityId, EntityKind, Grams, Money, Tick};

use world_sim::military::casualties_for;
use world_sim::military::rank::{self, Rank, RankCause};
use world_sim::military::war::{self, Battle, Peace, War, WarCause};
use world_sim::politics::diplomacy::{self, DiplomacyAction, Envoy, EnvoyOutcome, EnvoyResult};
use world_sim::society::Faction;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::systems::{MilitarySystem, WarSystem};
use world_sim::{SystemRegistry, advance_once};

/// 默认时钟下的一个本地日。
const DAY: u64 = 24;

/// 战争系统的 id，用于按 actor 过滤事实。
const WAR_SYSTEM: u16 = 31;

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

/// 一个世界：一个区域、一个城镇，以及分属两个家族的 `beings` 个活着的 being。
fn martial_world(beings: u32) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 43;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "frontier".to_owned(),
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
                name: "frontier town".to_owned(),
                food_stock: Grams::new(4_000),
                food_capacity: Grams::new(4_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
        cities: std::collections::BTreeMap::new(),
    };
    for index in 0..2u128 {
        let id = faction_id(index + 1);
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
                name: format!("soldier {counter}"),
                location: town(),
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(9_000),
                alive: true,
            },
        );
    }
    state.polity.treasury = Money::new(500);
    state
}

/// 像系统写入那样往日志追加一条事实，并推进序列计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = world_domain::EventEnvelope::new(
        world_domain::EventId::new(format!("planted_{}", sequence.get())).expect("event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        world_domain::KindId::new(kind).expect("kind"),
        world_domain::EventActor::System(world_domain::SystemId::new(29)),
        subject,
        world_domain::Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("next sequence");
}

/// 让两大家族彼此仇视：第零天落地的两次 `coerce` 任务把关系
/// 推到 `COERCE` 增量的两倍，这仍低于敌意阈值。
fn make_them_hostile(state: &mut WorldState) {
    let low = faction_id(1);
    let high = faction_id(2);
    for sequence in 0..2u32 {
        let envoy = Envoy {
            from: low,
            to: high,
            action: DiplomacyAction::Coerce,
            day: 0,
        };
        plant(
            state,
            diplomacy::EVENT_KIND_ENVOY_SENT,
            region(),
            envoy.to_payload(),
        );
        let outcome = EnvoyOutcome {
            pair: (low, high),
            result: EnvoyResult::Accepted,
            day: 0,
        };
        plant(
            state,
            diplomacy::EVENT_KIND_ENVOY_RESULT,
            region(),
            outcome.to_payload(),
        );
        let _ = sequence;
    }
}

/// 把世界逐 tick 推进到 `until`。
fn run_to(state: &mut WorldState, registry: &SystemRegistry, until: u64) {
    while state.meta.tick.get() < until {
        advance_once(state, registry).expect("the tick runs");
    }
}

/// 军事注册表：只含被测的两个系统，因此每条死亡事实都来自战斗。
fn martial_registry() -> SystemRegistry {
    SystemRegistry::new(vec![
        Box::new(WarSystem::new()),
        Box::new(MilitarySystem::new()),
    ])
    .expect("the military pair is a valid registry")
}

/// 日志中所有 `kind` 类别的事实，以原始 payload 形式返回，从旧到新。
fn payloads_of(state: &WorldState, kind: &str) -> Vec<Vec<u8>> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .map(|event| event.payload().as_bytes().to_vec())
        .collect()
}

/// 特别是由战争系统写入的某一类事实的 payload。
fn war_payloads(state: &WorldState, kind: &str) -> Vec<Vec<u8>> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .filter(|event| match event.actor() {
            world_domain::EventActor::System(id) => id.get() == WAR_SYSTEM,
            _ => false,
        })
        .map(|event| event.payload().as_bytes().to_vec())
        .collect()
}

/// 解码从日志中找到的一条事实。
fn decode<T>(
    kind: &str,
    payload: Vec<u8>,
    decoder: fn(&world_domain::EventEnvelope) -> Option<T>,
) -> Option<T> {
    let event = world_domain::EventEnvelope::new(
        world_domain::EventId::new("synthetic").expect("event id"),
        world_domain::WorldId::from_bytes([0; 16]),
        Tick::ZERO,
        world_domain::EventSequence::FIRST,
        world_domain::KindId::new(kind).expect("kind"),
        world_domain::EventActor::System(world_domain::SystemId::new(WAR_SYSTEM)),
        region(),
        world_domain::Payload::new(payload),
        None,
    );
    decoder(&event)
}

fn wars(state: &WorldState) -> Vec<War> {
    payloads_of(state, war::EVENT_KIND_WAR)
        .into_iter()
        .filter_map(|payload| decode(war::EVENT_KIND_WAR, payload, War::from_event))
        .collect()
}

fn battles(state: &WorldState) -> Vec<Battle> {
    payloads_of(state, war::EVENT_KIND_BATTLE)
        .into_iter()
        .filter_map(|payload| decode(war::EVENT_KIND_BATTLE, payload, Battle::from_event))
        .collect()
}

fn peaces(state: &WorldState) -> Vec<Peace> {
    payloads_of(state, war::EVENT_KIND_PEACE)
        .into_iter()
        .filter_map(|payload| decode(war::EVENT_KIND_PEACE, payload, Peace::from_event))
        .collect()
}

fn ranks(state: &WorldState) -> Vec<Rank> {
    payloads_of(state, rank::EVENT_KIND_RANK)
        .into_iter()
        .filter_map(|payload| decode(rank::EVENT_KIND_RANK, payload, Rank::from_event))
        .collect()
}

/// 每个 being 死亡的本地日，从其作为主体的死亡事实中读取。
fn death_days(state: &WorldState) -> BTreeMap<EntityId, u32> {
    let mut out = BTreeMap::new();
    for event in &state.narrative.events {
        if event.kind().as_str() != world_sim::systems::chronicle_system::EVENT_KIND_BEING_DIED {
            continue;
        }
        let payload = event.payload().as_bytes();
        if payload.len() != world_sim::systems::needs_system::DEATH_PAYLOAD_LEN {
            continue;
        }
        let mut tick = [0u8; 8];
        tick.copy_from_slice(&payload[0..8]);
        let day = (u64::from_le_bytes(tick) / DAY) as u32;
        out.insert(event.subject(), day);
    }
    out
}

/// 活着的 being 数量。
fn alive(state: &WorldState) -> usize {
    state
        .society
        .beings
        .values()
        .filter(|being| being.alive)
        .count()
}

// --------------------------------------------------------------------------- 一个 tick 内的战争

#[test]
fn a_hostile_pair_goes_to_war_and_the_cause_is_read_from_the_relation() {
    let mut state = martial_world(80);
    make_them_hostile(&mut state);
    let registry = martial_registry();
    // 二十天，而不是一天：已经开打的战争不能被再次宣战，而单独一天
    // 永远不会给战争系统第二次犯这个错误的机会。
    run_to(&mut state, &registry, DAY * 20);

    let declared = wars(&state);
    assert_eq!(
        declared.len(),
        1,
        "a hostile pair declares exactly one war, got {declared:?}"
    );
    let ended = peaces(&state);
    assert!(
        ended.is_empty(),
        "a faction of eighty does not run out of soldiers inside twenty days, got {ended:?}"
    );
    let war = &declared[0];
    assert_eq!(
        war.pair,
        (faction_id(1), faction_id(2)),
        "the pair is the two houses, low identifier first"
    );
    assert_eq!(
        war.cause,
        WarCause::Grievance,
        "a relation at the bottom of the scale is a grievance, not a border"
    );
}

#[test]
fn a_friendly_pair_never_declares() {
    let mut state = martial_world(80);
    let registry = martial_registry();
    run_to(&mut state, &registry, DAY * 20);

    assert!(
        wars(&state).is_empty(),
        "without a hostile relation nothing is declared: {:?}",
        wars(&state)
    );
}

#[test]
fn every_casualty_is_a_being_that_is_actually_dead() {
    let mut state = martial_world(80);
    make_them_hostile(&mut state);
    let registry = martial_registry();
    // 在声明的触发概率下，二十天足够发生数场战斗，同时短
    // 到军队不会被全歼。
    run_to(&mut state, &registry, DAY * 20);

    let fought = battles(&state);
    assert!(!fought.is_empty(), "a live war must eventually fight");

    let deaths = war_payloads(
        &state,
        world_sim::systems::chronicle_system::EVENT_KIND_BEING_DIED,
    );
    let total_casualties: u32 = fought
        .iter()
        .map(|battle| u32::from(battle.casualties))
        .sum();
    assert_eq!(
        u32::try_from(deaths.len()).expect("death count"),
        total_casualties,
        "every casualty leaves exactly one death fact: {} facts for {} casualties",
        deaths.len(),
        total_casualties
    );
    let causes = war_payloads(&state, world_sim::death::EVENT_KIND_DEATH_CAUSE);
    assert_eq!(
        causes.len(),
        deaths.len(),
        "every war death must have exactly one cause fact"
    );
    assert!(
        causes.iter().all(|payload| {
            payload.len() == world_sim::death::DEATH_CAUSE_PAYLOAD_LEN
                && payload[0] == world_sim::death::DeathCause::War.code()
        }),
        "war deaths must carry the war cause: {causes:?}"
    );
    assert_eq!(
        80 - alive(&state),
        usize::try_from(total_casualties).expect("casualty count"),
        "the living census must fall by exactly the casualties"
    );
    for battle in &fought {
        assert!(
            battle.attacker != battle.defender || battle.casualties > 0,
            "an even battle that kills nobody is not a battle"
        );
    }
}

#[test]
fn a_house_that_cannot_field_an_army_makes_peace() {
    // 两个各有两名 being 的家族：一次伤亡就会让一个家族低于 WAR_MIN_MEMBERS，因此
    // 下一个日界必须结束战争。
    let mut state = martial_world(4);
    make_them_hostile(&mut state);
    let registry = martial_registry();
    run_to(&mut state, &registry, DAY * 12);

    let fought = battles(&state);
    assert!(
        !fought.is_empty(),
        "the small war still fights before it ends"
    );
    let ended = peaces(&state);
    assert!(
        !ended.is_empty(),
        "a house below the fielding minimum ends its war: {:?}",
        ended
    );
    let peace = &ended[0];
    assert_eq!(peace.pair, (faction_id(1), faction_id(2)));
    assert!(peace.days >= 1, "a peace records how long the war lasted");
    let minimum = war::WAR_MIN_MEMBERS;
    assert!(
        minimum >= 2,
        "the fielding minimum is at least a pair of beings, got {minimum}"
    );
}

#[test]
fn the_casualty_count_is_the_documented_fraction() {
    // 小家族损失一名士兵：十名成员只出一人，而在最低份额下的边境战争
    // 恰好杀死那一人。
    let small = casualties_for(10, war::WarIntensity::Border.casualty_scale_bp(), 1_000);
    assert_eq!(small, 1, "ten members field one and one of them dies");
    let none = casualties_for(0, war::WarIntensity::Border.casualty_scale_bp(), 2_000);
    assert_eq!(none, 0, "a house with no members loses nobody");
    let capped = casualties_for(500, war::WarIntensity::Total.casualty_scale_bp(), 2_000);
    assert_eq!(
        usize::from(capped),
        world_sim::military::MAX_CASUALTIES_PER_BATTLE,
        "a huge battle is capped"
    );
}

// ------------------------------------------------------------- 驱动 tick 中的阶梯

#[test]
fn merit_is_the_only_way_up_and_a_promotion_walks_one_rung() {
    let mut state = martial_world(80);
    make_them_hostile(&mut state);
    let registry = martial_registry();
    run_to(&mut state, &registry, DAY * 20);

    let promoted = ranks(&state);
    assert!(
        !promoted.is_empty(),
        "a faction that wins battles promotes somebody"
    );
    for record in &promoted {
        assert_eq!(
            record.cause,
            RankCause::Merit,
            "the ladder is walked on merit, not on decree: {record:?}"
        );
        assert!(
            (1..=world_sim::military::RANK_MAX).contains(&record.rung),
            "a rung is on the ladder, got {}",
            record.rung
        );
    }
    // 阶梯从底部一级一级地走。对每个出现的 being，其
    // first record is the lowest rung and the rungs it collects are 1, 2, 3, ... with no gap: a jump
    // 会剩下一个，而从底部以外的任何位置起步，都意味着功绩直接买到了军衔。
    for being in promoted
        .iter()
        .map(|record| record.being)
        .collect::<BTreeSet<_>>()
    {
        let mut rungs: Vec<u8> = promoted
            .iter()
            .filter(|record| record.being == being)
            .map(|record| record.rung)
            .collect();
        rungs.sort_unstable();
        assert_eq!(
            rungs[0], 1,
            "the first rung of {being} is the lowest rung, got {rungs:?}"
        );
        for window in rungs.windows(2) {
            assert_eq!(
                window[1],
                window[0] + 1,
                "the ladder is walked one rung a day, got {rungs:?} for {being}"
            );
        }
    }
    assert_eq!(
        promoted
            .iter()
            .map(|record| record.being)
            .collect::<Vec<_>>()
            .len(),
        promoted.len(),
        "one being cannot be promoted twice on the same day"
    );
    // 功绩属于生者：任何人都不可能在死亡之日之后被晋升。
    let deaths = death_days(&state);
    for record in &promoted {
        if let Some(day) = deaths.get(&record.being) {
            assert!(
                record.day < *day,
                "{} was promoted on day {} but died on day {day}",
                record.being,
                record.day
            );
        }
    }
}
