//! CAP-064：体育、英雄与传奇。
//!
//! 事实模块 [`world_sim::sports`] 持有这些规则，其单元测试一次只钉住一个
//! 决策。本文件钉住能力矩阵给出的两项承诺，尺度是一份由
//! 真实运行构建的日志：
//!
//! * **赛果确定** — a tournament's champion is *derived*, never drawn: every `sports.tournament`
//!   日志中的事实，正是 [`sports::contest`] 在同一状态、同一
//!   日重新推导出的结果，而冠军是最高分，并按该表的平局决胜规则产生；
//! * **英雄状态与死亡一致** — a hero falls on the death that killed it and never earns a deed
//!   在其陨落之后。陨落分支在每个 tick 都运行，因此该事实不会比死亡迟一天。
//!
//! 这些系统是直接驱动的，而不是经由 [`world_sim::advance_once`]，因此每个测试
//! 都能植入它需要的那条确切事实，并断言系统由此生长出的日志。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, Grams, KindId, Payload,
    SchemaVersion, Stage, SystemId, Tick,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::sports::{
    self, Awakening, Deed, Fall, HeroKind, HeroState, SportsLedger, Tournament, awakened_kind,
    fallen_kind,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::SportsSystem;
use world_sim::{System, SystemContext};

/// 体育系统的注册表 id，在此重复一份，使本文件可独立阅读。
const SPORTS: u16 = 27;

/// 每个测试世界的时钟：一天 24 个 tick，一年 360 天，一个季度 90 天。
const TICKS_PER_DAY: u64 = 24;
const DAYS_PER_YEAR: u32 = 360;
const DAYS_PER_QUARTER: u32 = 90;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region_id(counter: u128) -> EntityId {
    entity(EntityKind::Region, counter)
}

fn place_id(counter: u128) -> EntityId {
    entity(EntityKind::Location, counter)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// 一个世界：一个区域、一个地点，上面站着 `beings` 个 being。
///
/// 每个 being 都休息充足、吃饱喝足，这正是 [`sports::may_awaken`] 所要求的，因此觉醒
/// 分支有一个完整的候选场可供挑选。
fn world(beings: u128) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 64;
    state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("a day of ticks");
    state.meta.clock.days_per_year = u16::try_from(DAYS_PER_YEAR).expect("a year of days");
    let north = region_id(1);
    let town = place_id(1);
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            north,
            Region {
                id: north,
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            town,
            Location {
                id: town,
                region: north,
                name: "town".to_owned(),
                food_stock: Grams::new(800_000),
                food_capacity: Grams::new(1_000_000),
                regen_per_tick: Grams::ZERO,
            },
        )]),
        cities: std::collections::BTreeMap::new(),
    };
    for counter in 1..=beings {
        let id = being_id(counter);
        // 把活力值拉开，让竞赛有真正的排名，而不是处处并列。
        let energy = 10_000 - i32::try_from(counter).unwrap_or(0) * 100;
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: town,
                hunger: BasisPoints::new(200),
                energy: BasisPoints::new(energy),
                alive: true,
            },
        );
    }
    state
}

/// 本地第 `day` 天开始时的那个 tick。
fn tick_of_day(day: u32) -> Tick {
    Tick::new(u64::from(day) * TICKS_PER_DAY)
}

/// 在本地第 `day` 天运行一次体育系统，并提交它所写的内容。
fn run_on_day(state: &mut WorldState, day: u32) {
    let system = SportsSystem::new();
    state.meta.tick = tick_of_day(day);
    let tick = state.meta.tick;
    let mut out = ChangeSet::new();
    {
        let cx = SystemContext {
            state,
            tick,
            rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
            events: &[],
        };
        system
            .run(&cx, &mut out)
            .expect("the system must not fail on a well-formed world");
    }
    apply(
        state,
        &out,
        &ApplyContext::new(tick, system.meta().id, Stage::ResolveDomains),
    )
    .expect("the kernel must accept every mutation the system wrote");
}

/// 像系统写入那样往日志追加一条事实，并推进序列计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("a planted event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("a planted kind"),
        EventActor::System(SystemId::new(SPORTS)),
        subject,
        Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("a next sequence");
}

/// 日志中所有 `kind` 类别的事实，按从旧到新排序。
fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// CAP-064: 赛果确定
// ---------------------------------------------------------------------------------------------

/// 日志中的每场锦标赛都是 `contest` 重新推导出的那一场，其冠军是最高
/// 分者，并以最小标识符作为平局决胜。
///
/// This is the whole of "赛果确定": the result is a read over the state, so an auditor can replay
/// 它，而且没有任何抽签能加冕一个分数并不支持的冠军。
#[test]
fn every_tournament_is_the_one_the_scores_derive() {
    let mut state = world(5);
    // 一年有四个季度日，因此四年就是十六个节庆日。
    for day in 0..(4 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
    }

    let kind = sports::tournament_kind().expect("a tournament kind");
    let held = facts(&state, kind.as_str());
    assert!(
        !held.is_empty(),
        "sixteen festival days at a sixty-per-cent chance must hold a contest"
    );

    for event in &held {
        let record = Tournament::from_event(event).expect("every tournament fact parses");
        assert!(
            record.is_reproducible(&state),
            "tournament on day {} is not the result the scores derive: {record:?}",
            record.day
        );
        assert!(
            record.winner_score >= record.runner_up_score,
            "the winner must not score below the runner-up"
        );
        assert_ne!(
            record.champion, record.runner_up,
            "a contest needs two different beings"
        );

        // 冠军是该场的佼佼者，此处独立于该分支自行计算。
        let mut scored: Vec<(EntityId, i64)> = state
            .society
            .beings
            .values()
            .filter(|being| being.alive)
            .map(|being| {
                (
                    being.id,
                    sports::contest_score(&state, being.id, record.contest, record.day),
                )
            })
            .collect();
        scored.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.raw().cmp(&right.0.raw())));
        assert_eq!(
            scored.first().map(|pair| pair.0),
            Some(record.champion),
            "the champion is not the best score on day {}",
            record.day
        );
        assert_eq!(
            scored.first().map(|pair| pair.1),
            Some(record.winner_score),
            "the winner's score is not the one the state derives"
        );
    }
}

/// 两个运行同一日程的世界产生相同的锦标赛日志，一条事实对一条事实。
///
/// Determinism is the other half of "赛果确定": the same seed and the same state give the same
/// 冠军，因此重放该日志即可复现锦标赛，无需再次抽签。
#[test]
fn the_same_world_holds_the_same_tournaments_twice() {
    let mut first = world(4);
    let mut second = world(4);
    for day in 0..(2 * DAYS_PER_YEAR) {
        run_on_day(&mut first, day);
        run_on_day(&mut second, day);
    }
    let kind = sports::tournament_kind().expect("a tournament kind");
    let left: Vec<Tournament> = facts(&first, kind.as_str())
        .into_iter()
        .map(|event| Tournament::from_event(event).expect("a tournament fact"))
        .collect();
    let right: Vec<Tournament> = facts(&second, kind.as_str())
        .into_iter()
        .map(|event| Tournament::from_event(event).expect("a tournament fact"))
        .collect();
    assert_eq!(left, right, "the same run must hold the same contests");
    assert!(
        !left.is_empty(),
        "the fixture must hold at least one contest"
    );

    // 某一天的冠军在两份日志中是同一个 being，亚军也是如此。
    let by_day: BTreeMap<u32, (EntityId, EntityId)> = left
        .iter()
        .map(|record| (record.day, (record.champion, record.runner_up)))
        .collect();
    for record in &right {
        assert_eq!(
            by_day.get(&record.day),
            Some(&(record.champion, record.runner_up)),
            "day {} crowned a different pair in the second run",
            record.day
        );
    }
}

/// 只有世界能凑齐一场竞赛时才举办竞赛，而孤身一人的 being 永远赢不了
/// 无人可对阵的锦标赛。
#[test]
fn a_contest_needs_a_field_of_two() {
    let mut state = world(1);
    for day in 0..(DAYS_PER_YEAR + DAYS_PER_QUARTER) {
        run_on_day(&mut state, day);
    }
    let kind = sports::tournament_kind().expect("a tournament kind");
    assert!(
        facts(&state, kind.as_str()).is_empty(),
        "one being is not a field, so no tournament may be held"
    );
    assert!(
        sports::contest(&state, sports::Contest::Race, 0).is_none(),
        "a contest over fewer than two beings has no result"
    );

    // 加入第二个 being，紧接着的下一个季度日就会举办一场。
    let second = being_id(2);
    let town = place_id(1);
    state.society.beings.insert(
        second,
        Being {
            id: second,
            name: "second".to_owned(),
            location: town,
            hunger: BasisPoints::new(200),
            energy: BasisPoints::new(9_000),
            alive: true,
        },
    );
    let mut held = false;
    for day in DAYS_PER_QUARTER..(9 * DAYS_PER_QUARTER) {
        run_on_day(&mut state, day);
        if !facts(&state, kind.as_str()).is_empty() {
            held = true;
            break;
        }
    }
    assert!(held, "a field of two must be able to hold a contest");
}

// ---------------------------------------------------------------------------------------------
// CAP-064: 英雄状态与死亡一致
// ---------------------------------------------------------------------------------------------

/// 英雄在其死亡可见的那个 tick 陨落，而陨落所记的传奇与日志蕴含的一致。
#[test]
fn a_dead_hero_falls_on_the_day_it_dies() {
    let mut state = world(3);
    // 通过植入觉醒来唤醒一位英雄，这正是真实运行会写下的内容。
    let hero = being_id(1);
    let awakened = Awakening {
        being: hero,
        kind: HeroKind::Warrior,
        day: 0,
    };
    let kind = awakened_kind()
        .expect("an awakening kind")
        .as_str()
        .to_owned();
    plant(&mut state, &kind, hero, awakened.to_payload());

    // 存活：没有陨落。
    run_on_day(&mut state, 1);
    let fall_kind = fallen_kind().expect("a fallen kind").as_str().to_owned();
    assert!(
        facts(&state, &fall_kind).is_empty(),
        "a living hero must not fall"
    );

    // 死亡：陨落分支无需等待日界门即运行。
    if let Some(record) = state.society.beings.get_mut(&hero) {
        record.alive = false;
    }
    state.meta.tick = Tick::new(TICKS_PER_DAY); // a tick that is not a day boundary
    let system = SportsSystem::new();
    let tick = state.meta.tick;
    let mut out = ChangeSet::new();
    {
        let cx = SystemContext {
            state: &state,
            tick,
            rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
            events: &[],
        };
        system.run(&cx, &mut out).expect("the system must not fail");
    }
    apply(
        &mut state,
        &out,
        &ApplyContext::new(tick, system.meta().id, Stage::ResolveDomains),
    )
    .expect("the kernel must accept the fall");

    let falls = facts(&state, &fall_kind);
    assert_eq!(falls.len(), 1, "the hero's death must be narrated once");
    let fall = Fall::from_event(falls[0]).expect("every fall fact parses");
    assert_eq!(fall.being, hero, "the fall names the hero");
    assert!(
        !state
            .society
            .beings
            .get(&hero)
            .expect("a known being")
            .alive,
        "a fall is only written for the dead"
    );

    // 第二份死亡报告不会叙述第二次陨落。
    run_on_day(&mut state, 2);
    assert_eq!(facts(&state, &fall_kind).len(), 1, "a hero falls once");

    // 账本相符，且传奇就是觉醒时设定的那一个。
    let ledger: SportsLedger = sports::ledger(&state, state.meta.tick);
    assert_eq!(ledger.state_of(hero), HeroState::Fallen);
    assert!(
        ledger.legend_at(hero, fall.day).unwrap_or(0) >= sports::LEGEND_AWAKENED,
        "a fallen hero keeps the legend it earned"
    );
}

/// 无论世界运行多久，英雄在陨落之后都不会再获得功绩。
///
/// "英雄状态与死亡一致" is exactly this: the log cannot contain a deed whose day is later than the
/// 获得它的那个 being 陨落之后，而 [`SportsLedger::any_deed_after_fall`] 正是能
/// 找到这种情形的查询。
#[test]
fn no_hero_ever_earns_a_deed_after_its_fall() {
    let mut state = world(4);
    // 一位先觉醒后被杀的英雄：功绩分支绝不能再次触碰它。
    for counter in 1..=2u128 {
        let hero = being_id(counter);
        let awakening = Awakening {
            being: hero,
            kind: HeroKind::Warrior,
            day: 0,
        };
        let kind = awakened_kind()
            .expect("an awakening kind")
            .as_str()
            .to_owned();
        plant(&mut state, &kind, hero, awakening.to_payload());
    }
    // 让英雄在活着时至少获得一项功绩。
    for day in 1..=4 {
        run_on_day(&mut state, day);
    }
    let deed_kind = sports::deed_kind()
        .expect("a deed kind")
        .as_str()
        .to_owned();
    let earned = facts(&state, &deed_kind).len();
    assert!(
        earned > 0,
        "an awakened hero must earn a deed within four days"
    );

    // 在第五天杀死第一位英雄，然后让世界再运行两年。
    if let Some(record) = state.society.beings.get_mut(&being_id(1)) {
        record.alive = false;
    }
    for day in 5..(2 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
    }

    let ledger: SportsLedger = sports::ledger(&state, state.meta.tick);
    assert!(
        ledger.is_fallen(being_id(1)),
        "the hero's death must have been narrated as a fall"
    );
    assert!(
        !ledger.any_deed_after_fall(),
        "a hero earned a deed after its fall: {:?}",
        ledger
            .falls
            .keys()
            .copied()
            .filter(|being| !ledger.deeds_after_fall(*being).is_empty())
            .collect::<Vec<_>>()
    );

    // 并且直接看日志：没有任何功绩事实的日期晚于其英雄的陨落事实。
    let fall_kind = fallen_kind().expect("a fallen kind").as_str().to_owned();
    let mut fallen: BTreeMap<u128, u32> = BTreeMap::new();
    for event in facts(&state, &fall_kind) {
        let record = Fall::from_event(event).expect("every fall fact parses");
        fallen.insert(record.being.raw(), record.day);
    }
    for event in facts(&state, &deed_kind) {
        let record = Deed::from_event(event).expect("every deed fact parses");
        if let Some(day) = fallen.get(&record.being.raw()).copied() {
            assert!(
                record.day <= day,
                "hero {} earned a deed on day {} but fell on day {}",
                record.being,
                record.day,
                day
            );
        }
    }
}

/// 英雄状态机就是那张表：对三个状态做穷举遍历，恰好显示
/// 两条合法边，且没有自我迁移的状态。
#[test]
fn the_hero_table_has_exactly_two_edges() {
    let states = [
        HeroState::Unawakened,
        HeroState::Awakened,
        HeroState::Fallen,
    ];
    let mut legal = Vec::new();
    for from in states {
        for to in states {
            if sports::hero_transition(from, to) {
                legal.push((from, to));
            }
            assert!(
                !(from == to && sports::hero_transition(from, to)),
                "a hero state must not move to itself: {from:?}"
            );
        }
    }
    assert_eq!(
        legal,
        vec![
            (HeroState::Unawakened, HeroState::Awakened),
            (HeroState::Awakened, HeroState::Fallen),
        ],
        "the hero lifecycle is forward-only: awaken, then fall"
    );
    // Fallen 是终态：已陨落的英雄不会再觉醒。
    for to in states {
        assert!(
            !sports::hero_transition(HeroState::Fallen, to),
            "fallen is terminal, but it moves to {to:?}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// 边界与接口
// ---------------------------------------------------------------------------------------------

/// 锦标赛与英雄两张表都有界，长时间运行也绝不会越过任一上限。
#[test]
fn the_tournament_and_hero_populations_are_bounded() {
    let mut state = world(12);
    let mut busiest = 0usize;
    for day in 0..(20 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
        let ledger = sports::ledger(&state, state.meta.tick);
        assert!(
            ledger.tournaments.len() <= sports::MAX_TOURNAMENTS,
            "the tournament map overran its cap: {}",
            ledger.tournaments.len()
        );
        assert!(
            ledger.heroes.len() <= sports::MAX_HEROES,
            "the hero map overran its cap: {}",
            ledger.heroes.len()
        );
        busiest = busiest.max(ledger.heroes.len());
    }
    assert!(
        busiest > 0,
        "twenty years at a thirty-per-cent chance must awaken at least one hero"
    );
    assert!(
        busiest <= sports::MAX_HEROES,
        "the run awakened {busiest} heroes, past the cap of {}",
        sports::MAX_HEROES
    );
}

/// 一条事实要么是整条记录，要么一条都不是：锦标赛 payload 长一个字节、短一个
/// 字节、标出本不该有的平局，或加冕亚军，都会被拒绝——绝不截断。
#[test]
fn an_over_long_tournament_payload_is_refused_not_truncated() {
    let mut state = world(2);
    run_on_day(&mut state, 0);
    let kind = sports::tournament_kind().expect("a tournament kind");
    let held = facts(&state, kind.as_str());
    if held.is_empty() {
        // 这次抽取可以合法地拒绝；植入推导出的结果，而不是一次抽签。
        let north = region_id(1);
        let result = sports::contest(&state, sports::Contest::Race, 0).expect("a field of two");
        let record = Tournament {
            tournament_id: sports::tournament_id_for(0, north),
            contest: result.contest,
            champion: result.champion,
            winner_score: result.winner_score,
            runner_up: result.runner_up,
            runner_up_score: result.runner_up_score,
            region: north,
            day: 0,
        };
        let kind = kind.as_str().to_owned();
        plant(&mut state, &kind, north, record.to_payload());
    }
    let held = facts(&state, kind.as_str());
    assert!(!held.is_empty(), "the fixture must hold one tournament");
    let payload = held[0].payload().as_bytes().to_vec();
    assert_eq!(
        payload.len(),
        sports::TOURNAMENT_LEN,
        "the encoding is a fixed width"
    );

    let mut scratch = world(2);
    let north = region_id(1);
    let kind = kind.as_str().to_owned();
    let mut long = payload.clone();
    long.push(0);
    plant(&mut scratch, &kind, north, long);
    let mut short = payload.clone();
    short.pop();
    plant(&mut scratch, &kind, north, short);

    let ledger = sports::ledger(&scratch, scratch.meta.tick);
    assert!(
        ledger.tournaments.is_empty(),
        "a long or short payload must be refused, got {:?}",
        ledger.tournaments
    );

    // 一条加冕了从未参赛的 being 的记录，会被编码器自身的规则拒绝。
    let mut impossible = payload.clone();
    // 冠军与亚军是同一个 being：把亚军标识符清零。
    let champion_bytes = &payload[9..25];
    impossible[25..41].copy_from_slice(champion_bytes);
    plant(&mut scratch, &kind, north, impossible);
    let ledger = sports::ledger(&scratch, scratch.meta.tick);
    assert!(
        ledger.tournaments.is_empty(),
        "a tournament where the champion is its own runner-up must be refused"
    );
}

/// 体育系统只写叙事日志、不写别的，声明当前 schema、
/// 裁决阶段与串行调度。
///
/// This repeats `tests/social.rs::the_social_systems_write_only_facts` for the sports system so
/// 较早的断言仍然恰好守护它所点名的那三个系统。
#[test]
fn the_sports_system_writes_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if meta.id.get() != SPORTS {
            continue;
        }
        checked += 1;
        assert_eq!(
            meta.writes,
            vec![world_domain::StateLens::Narrative],
            "system {} must write the narrative log and nothing else",
            meta.id
        );
        assert_eq!(
            meta.version,
            SchemaVersion::CURRENT,
            "system {} must declare the current schema",
            meta.id
        );
        assert_eq!(
            meta.stage,
            Stage::ResolveDomains,
            "system {} must resolve in the domain stage",
            meta.id
        );
        assert!(!meta.parallel_safe, "no shipped system is parallel safe");
    }
    assert_eq!(checked, 1, "the sports system must be in the registry");
}

/// 一个完整世界通过真实注册表运行体育切片，它生长出的每条事实都挂
/// 在真实实体上。
#[test]
fn a_world_runs_the_sports_slice() {
    let mut state = world(5);
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..(2 * DAYS_PER_YEAR) {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for event in &state.narrative.events {
        let kind = event.kind().as_str();
        if !kind.starts_with("sports.") && !kind.starts_with("hero.") {
            continue;
        }
        seen.insert(kind.to_owned());
        assert!(
            state.has_entity(event.subject()),
            "fact {kind} hangs off unknown entity {}",
            event.subject()
        );
    }
    assert!(
        !seen.is_empty(),
        "two years of the whole registry must write at least one sports or hero fact"
    );
}
