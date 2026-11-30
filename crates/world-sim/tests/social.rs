//! The social slice: education, psychology, death cascade, medicine, the underworld and culture.
//!
//! The three fact modules (`world_sim::life`, `world_sim::underworld`, `world_sim::culture`)
//! 守住规则，它们的单元测试每次钉住一个决策。本文件钉住
//! 能力矩阵所做的承诺，尺度是一份由真实运行构建的日志：
//!
//! * **CAP-053, 生命周期单调** — a being's education ladder never goes down, and a medical visit
//!   指明先于它的那次访问，所以记录是一条审计者可以倒着走的链；
//! * **CAP-053, 死亡级联** — a death leaves a cascade fact naming the mourners;
//! * **CAP-055, 身份/自由状态转换合法** — every freedom fact and every identity fact in the log
//!   is *reachable through the transition table* from the being's previous state. This is the
//!   整条验收标准：把日志回放穿过各张表，每一步都必须
//!   通过类型检查，而任意状态的日志做不到这一点。
//! * **CAP-060, 作品/建筑生命周期与引用** — a citation only ever points at a strictly older work
//!   当时仍然流传的，作品只有在它的传播衰减到零之后才退休，而一栋
//!   建筑永远只沿 `Planned → Building → Done → Derelict` 移动。
//!
//! 测试直接驱动系统，而不是走 [`world_sim::advance_once`]，这样每个
//! one can plant the exact fact it needs (a death, a hungry being) and then assert on the log the
//! 系统都长起来。每条断言都落在事实上，因为事实就是这些能力
//! expose.

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams,
    KindId, Payload, SchemaVersion, Stage, SystemId, Tick, WorldId,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::culture::{self, BuildingPhase, Work, WorkDomain};
use world_sim::life;
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::{CultureSystem, LifeCycleSystem, UnderworldSystem};
use world_sim::underworld::{self, FreedomMove, FreedomState, IdentityMove, IdentityState};
use world_sim::{System, SystemContext};

/// 生命周期系统的系统 id，这里重复一遍，让本文件能单独看懂。
const LIFE: u16 = 22;
/// 地下世界系统的系统 id。
const UNDERWORLD: u16 = 23;
/// 文化系统的系统 id。
const CULTURE: u16 = 24;

/// 每个测试世界的时钟：一天 24 个 tick，一年 365 天（R18 的默认世界历）。
const TICKS_PER_DAY: usize = 24;
const TICKS_PER_YEAR: usize = 365 * TICKS_PER_DAY;

fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("test entity id")
}

fn region() -> EntityId {
    entity(EntityKind::Region, 1)
}

fn place() -> EntityId {
    entity(EntityKind::Location, 1)
}

fn being_id(counter: u128) -> EntityId {
    entity(EntityKind::Being, counter)
}

/// 一个定居点，食物容量 `capacity` 克，粮仓里有 `stock` 克，外加一个
/// being per entry of `beings`, where each entry is (counter, hunger, energy, alive).
fn world(capacity: i64, stock: i64, beings: &[(u128, i32, i32, bool)]) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 32;
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: BTreeMap::from([(
            region(),
            Region {
                id: region(),
                name: "north".to_owned(),
                climate_code: 8,
                food_capacity: Grams::new(capacity),
                x: 0,
                y: 0,
            },
        )]),
        locations: BTreeMap::from([(
            place(),
            Location {
                id: place(),
                region: region(),
                name: "town".to_owned(),
                food_stock: Grams::new(stock),
                food_capacity: Grams::new(capacity),
                regen_per_tick: Grams::ZERO,
            },
        )]),
        cities: std::collections::BTreeMap::new(),
    };
    for (counter, hunger, energy, alive) in beings {
        let id = being_id(*counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: format!("being {counter}"),
                location: place(),
                hunger: BasisPoints::new(*hunger),
                energy: BasisPoints::new(*energy),
                alive: *alive,
            },
        );
    }
    state
}

/// 在当前 tick 运行一次 `system`，并提交它写下的内容。
fn run_once<S: System>(state: &mut WorldState, system: &S, events: &[EventEnvelope]) {
    let tick = state.meta.tick;
    let mut out = ChangeSet::new();
    {
        let cx = SystemContext {
            state,
            tick,
            rng: RngScope::new(state.meta.world_seed, system.meta().id, tick),
            events,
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
    state.meta.tick = tick.next();
}

/// 让 `system` 运行 `ticks` 个 tick，一次一个。
fn run_for<S: System>(state: &mut WorldState, system: &S, ticks: usize) {
    for _ in 0..ticks {
        run_once(state, system, &[]);
    }
}

/// 像某个系统写过一样往日志里追加一条事实，并推进序列计数器。
///
/// 文化规则是年度的，所以一件作品要过九个本地年才会衰减过时。
/// 种下一件古老作品，测试就能抵达退休分支，而不必模拟十年的艺术
/// first — the same trick `tests/law.rs` uses to plant the crime a verdict is about.
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("a planted event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("a planted kind"),
        EventActor::System(SystemId::new(CULTURE)),
        subject,
        Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("a next sequence");
}

/// 日志里 `kind` 的每一条事实，最旧的在前。
fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .collect()
}

/// 为 `subject` 在 `tick` 造一个 `being.died` 信封。
fn death_event(subject: EntityId, tick: u64) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_died_{}", subject.raw())).expect("test event id"),
        WorldId::from_bytes([0; 16]),
        Tick::new(tick),
        EventSequence::new(1),
        KindId::new("being.died").expect("test kind"),
        EventActor::System(world_domain::SystemId::new(2)),
        subject,
        Payload::new(Vec::new()),
        None,
    )
}

// ---------------------------------------------------------------------------------------------
// CAP-053: education, psychology, death cascade, medicine
// ---------------------------------------------------------------------------------------------

/// 一次死亡留下一条级联事实，级联点名当时站在那里的那些 being。
#[test]
fn a_death_leaves_a_cascade_naming_the_mourners() {
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 9_000, true), (2, 100, 9_000, false)],
    );
    let events = vec![death_event(being_id(2), 0)];
    run_once(&mut state, &LifeCycleSystem::new(), &events);

    let cascades = facts(&state, life::EVENT_KIND_CASCADE);
    assert_eq!(
        cascades.len(),
        1,
        "one death must leave exactly one cascade, got {}",
        cascades.len()
    );
    let cascade = life::Cascade::from_event(cascades[0]).expect("a decodable cascade");
    assert_eq!(cascade.deceased, being_id(2));
    assert!(
        cascade.mourners.contains(&being_id(1)),
        "the living being in the same place must mourn, got {:?}",
        cascade.mourners
    );
    assert!(
        !cascade.mourners.contains(&being_id(2)),
        "the dead do not mourn themselves"
    );
}

/// 一次死亡只级联一次，无论同一个事实跨过多少个 tick。
#[test]
fn a_tick_that_cascades_the_same_death_twice_writes_it_once() {
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 9_000, true), (2, 100, 9_000, false)],
    );
    let events = vec![death_event(being_id(2), 0)];
    run_once(&mut state, &LifeCycleSystem::new(), &events);
    // 同一个死亡事实仍在 tick 窗口内：第二次运行不得重复它。
    run_once(&mut state, &LifeCycleSystem::new(), &events);
    assert_eq!(
        facts(&state, life::EVENT_KIND_CASCADE).len(),
        1,
        "one death is one cascade, even when the tick window still holds the death"
    );
}

/// 在日志覆盖的每一个窗口里，being 达到的教育阶梯从不下降。
#[test]
fn the_education_ladder_never_goes_down() {
    let mut state = world(
        200_000,
        150_000,
        &[
            (1, 100, 9_500, true),
            (2, 100, 9_500, true),
            (3, 100, 9_500, true),
            (4, 100, 9_500, true),
        ],
    );
    // 三个学窗：一个窗口是一个本地年，即 365 个每 24 tick 的日子。
    run_for(&mut state, &LifeCycleSystem::new(), 3 * TICKS_PER_YEAR);

    let mut per_being: BTreeMap<EntityId, Vec<u8>> = BTreeMap::new();
    for event in facts(&state, life::EVENT_KIND_EDUCATION) {
        let record = life::EducationRecord::from_event(event).expect("a decodable record");
        per_being
            .entry(record.being)
            .or_default()
            .push(record.ladder);
    }
    let total: usize = per_being.values().map(Vec::len).sum();
    assert!(
        total >= 1,
        "three windows over four eager beings must educate somebody"
    );
    for (being, ladders) in &per_being {
        let mut previous = 0u8;
        for ladder in ladders {
            assert!(
                *ladder >= previous,
                "the ladder of {being:?} fell from {previous} to {ladder}"
            );
            previous = *ladder;
        }
        assert!(
            previous <= life::EDUCATION_LADDER_MAX,
            "no ladder may exceed the ceiling, got {previous}"
        );
    }
}

/// 医疗记录是一条链：病人的第一次就诊不指向任何东西，之后的每次
/// 就诊都指向它之前那次就诊，所以病史可以倒着走。
#[test]
fn a_medical_record_is_traceable_backwards() {
    // 低能量是这个 port 的低心情信号，所以这些 being 会生病并接受治疗。
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 500, true), (2, 100, 500, true)],
    );
    run_for(&mut state, &LifeCycleSystem::new(), 4_000);

    let mut per_patient: BTreeMap<EntityId, Vec<(u64, u64)>> = BTreeMap::new();
    for event in facts(&state, life::EVENT_KIND_MEDICAL) {
        let visit = life::MedicalVisit::from_event(event).expect("a decodable visit");
        per_patient
            .entry(visit.patient)
            .or_default()
            .push((visit.visit_id, visit.prev_visit));
    }
    assert!(
        !per_patient.is_empty(),
        "four thousand ticks of low mood must produce a medical record"
    );
    for (patient, visits) in &per_patient {
        let (first_id, first_prev) = visits[0];
        assert_eq!(
            first_prev, 0,
            "the first visit of {patient:?} must not claim a predecessor"
        );
        let mut seen = BTreeSet::from([first_id]);
        for (visit_id, prev) in &visits[1..] {
            assert!(
                seen.contains(prev),
                "visit {visit_id} of {patient:?} points at {prev}, which is not an earlier visit"
            );
            assert!(
                seen.insert(*visit_id),
                "visit {visit_id} of {patient:?} is recorded twice"
            );
        }
    }
}

/// being 从不在没有诊所的地方被治疗，在这个 port 里，那指的是一个
/// 容量把医疗等级压在其范围底部的地方。
///
/// R10：`food_capacity` 改成一年产量之后，医疗档位的台阶也跟着乘 365，所以「大到顶格」的
/// 容量同样是旧值乘 365（1,000,000 → 365,000,000）。档位本身一格未动。
#[test]
fn the_medical_level_follows_the_place_not_the_patient() {
    let level = life::medical_level(Grams::new(0));
    assert_eq!(level, life::MEDICAL_LEVEL_MIN);
    assert_eq!(
        life::medical_level(Grams::new(365_000_000)),
        life::MEDICAL_LEVEL_MAX
    );
    assert!(
        life::medical_fail_bp(level) > life::medical_fail_bp(life::MEDICAL_LEVEL_MAX),
        "a worse place must fail more often"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-055：地下世界、秘密会社、债役劳工
// ---------------------------------------------------------------------------------------------

/// 日志里每一条自由状态事实都能通过迁移表抵达。
///
/// 这就是验收标准本身：对每个 being 从 `Free` 开始回放日志，依次应用
/// 每一步记录下来的迁移，每一步都必须有目标状态。一个系统凭空编出来而不是
/// 推导出来的日志，会在这里失败。
#[test]
fn every_freedom_fact_is_reachable_through_the_table() {
    let mut state = world(
        60_000,
        20_000,
        &[
            (1, 9_500, 8_000, true),
            (2, 9_600, 8_000, true),
            (3, 200, 9_000, true),
            (4, 9_700, 8_000, true),
        ],
    );
    run_for(&mut state, &UnderworldSystem::new(), 800);

    let mut moves: BTreeMap<EntityId, Vec<(u32, FreedomMove)>> = BTreeMap::new();
    for event in facts(&state, underworld::EVENT_KIND_BONDED) {
        let record = underworld::Servitude::from_bond(event).expect("a decodable bond");
        moves
            .entry(record.being)
            .or_default()
            .push((record.day, FreedomMove::Bond));
    }
    for event in facts(&state, underworld::EVENT_KIND_FREED) {
        let record = underworld::Servitude::from_release(event).expect("a decodable release");
        let movement = match record.reason {
            underworld::ReleaseReason::TermServed => FreedomMove::Manumit,
            underworld::ReleaseReason::Revolt => FreedomMove::Revolt,
        };
        moves
            .entry(record.being)
            .or_default()
            .push((record.day, movement));
    }

    let total: usize = moves.values().map(Vec::len).sum();
    assert!(
        total >= 1,
        "eight hundred ticks of hungry beings beside a well-fed patron must bond somebody"
    );

    for (being, mut timeline) in moves {
        timeline.sort_by_key(|(day, movement)| (*day, movement.code()));
        let mut current = FreedomState::Free;
        let mut released_at: Option<u32> = None;
        for (day, movement) in timeline {
            let since = released_at.map_or(u32::MAX, |released| day.saturating_sub(released));
            let next = underworld::transition(current, movement, since).unwrap_or_else(|| {
                panic!("{being:?} moved {movement:?} from {current:?} on day {day}, which the table forbids")
            });
            if next == FreedomState::Manumitted {
                released_at = Some(day);
            }
            current = next;
        }
    }
}

/// 只有当 being 真的饿了才会写下债契，而庇护者并不饿。
#[test]
fn a_bond_joins_a_hungry_being_to_a_fed_one() {
    let mut state = world(
        60_000,
        20_000,
        &[(1, 9_500, 8_000, true), (2, 100, 9_000, true)],
    );
    run_for(&mut state, &UnderworldSystem::new(), 120);

    let bonds = facts(&state, underworld::EVENT_KIND_BONDED);
    assert!(
        !bonds.is_empty(),
        "a starving being beside a fed one must bond"
    );
    for event in bonds {
        let record = underworld::Servitude::from_bond(event).expect("a decodable bond");
        let being = state.being(record.being).expect("the bonded being exists");
        let holder = state.being(record.holder).expect("the holder exists");
        assert!(
            being.hunger >= BasisPoints::new(underworld::BONDAGE_HUNGER_BP),
            "only a hungry being is bonded, got hunger {}",
            being.hunger.get()
        );
        assert!(
            holder.hunger < BasisPoints::new(underworld::PATRON_HUNGER_BP),
            "only a fed being holds a bond, got hunger {}",
            holder.hunger.get()
        );
    }
}

/// Every identity fact in the log is reachable through the identity table, per (being, society).
#[test]
fn every_identity_fact_is_reachable_through_the_table() {
    let mut state = world(
        60_000,
        20_000,
        &[
            (1, 100, 9_000, true),
            (2, 100, 9_000, true),
            (3, 100, 9_000, true),
        ],
    );
    run_for(&mut state, &UnderworldSystem::new(), 2_000);

    let mut timelines: BTreeMap<(EntityId, u64), Vec<(u32, IdentityState)>> = BTreeMap::new();
    for event in facts(&state, underworld::EVENT_KIND_IDENTITY) {
        let record = underworld::IdentityFact::from_event(event).expect("a decodable identity");
        timelines
            .entry((record.being, record.society_id))
            .or_default()
            .push((record.day, record.state));
    }

    for ((being, society), mut timeline) in timelines {
        timeline.sort_by_key(|(day, state)| (*day, state.code()));
        let mut current = IdentityState::Outsider;
        for (day, recorded) in timeline {
            let movement = identity_move_towards(current, recorded).unwrap_or_else(|| {
                panic!("{being:?} of society {society} recorded {recorded:?} on day {day} from {current:?}, which no move reaches")
            });
            current = underworld::identity_transition(current, movement).unwrap_or_else(|| {
                panic!("{being:?} of society {society} moved {movement:?} from {current:?} on day {day}, which the table forbids")
            });
            assert_eq!(
                current, recorded,
                "the move {movement:?} from the table landed on {current:?}, not the recorded {recorded:?}"
            );
        }
    }
}

/// 从 `from` 抵达 `target` 的唯一迁移，前提是恰好只有一个。
fn identity_move_towards(from: IdentityState, target: IdentityState) -> Option<IdentityMove> {
    const ALL: [IdentityMove; 5] = [
        IdentityMove::Recruit,
        IdentityMove::Promote,
        IdentityMove::Lead,
        IdentityMove::Defect,
        IdentityMove::Expel,
    ];
    ALL.into_iter()
        .find(|movement| underworld::identity_transition(from, *movement) == Some(target))
}

/// 帮派、会社和地盘之争都是关于某个存在着的 being 或地点的事实。
#[test]
fn every_underworld_fact_hangs_from_an_entity_that_exists() {
    let mut state = world(
        60_000,
        20_000,
        &[
            (1, 100, 9_000, true),
            (2, 100, 9_000, true),
            (3, 100, 9_000, true),
        ],
    );
    run_for(&mut state, &UnderworldSystem::new(), 2_000);

    let mut seen = 0usize;
    for kind in [
        underworld::EVENT_KIND_GANG,
        underworld::EVENT_KIND_GANG_HIT,
        underworld::EVENT_KIND_SOCIETY,
        underworld::EVENT_KIND_EXPOSED,
        underworld::EVENT_KIND_BONDED,
        underworld::EVENT_KIND_FREED,
        underworld::EVENT_KIND_REVOLT,
        underworld::EVENT_KIND_IDENTITY,
    ] {
        for event in facts(&state, kind) {
            seen += 1;
            assert!(
                state.has_entity(event.subject()),
                "fact {kind} has subject {:?}, which is not in the state",
                event.subject()
            );
        }
    }
    assert!(
        seen > 0,
        "two thousand ticks must leave some underworld fact"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-060: culture, art, entertainment, building, festival
// ---------------------------------------------------------------------------------------------

/// 日志里每一次引用都指向一件严格更古老、且在引用发生时尚在
/// 流传的作品。这正是让引用图保持无环的原因。
#[test]
fn a_citation_only_points_at_a_strictly_older_live_work() {
    // 创造者每个本地年掷一次，而系统每个 tick 只取前两个候选，所以十二个
    // 创造者在六年里只掷出约一件作品；R18 的 365 天历法又挪动了每个作者的
    // 掷骰日。跑十二年，日志才有足够的两件作品来形成引用。
    let mut beings = Vec::new();
    for counter in 1..=12u128 {
        beings.push((counter, 100, 9_000, true));
    }
    let mut state = world(200_000, 150_000, &beings);
    run_for(&mut state, &CultureSystem::new(), 12 * TICKS_PER_YEAR);

    let works: BTreeMap<u64, Work> = facts(&state, culture::EVENT_KIND_WORK)
        .into_iter()
        .filter_map(Work::from_event)
        .map(|work| (work.work_id, work))
        .collect();
    let retired: BTreeSet<u64> = facts(&state, culture::EVENT_KIND_WORK_RETIRED)
        .into_iter()
        .filter_map(culture::WorkRetired::from_event)
        .map(|record| record.work_id)
        .collect();

    let mut citations = 0usize;
    for event in facts(&state, culture::EVENT_KIND_REFERENCE) {
        let reference = culture::Reference::from_event(event).expect("a decodable citation");
        citations += 1;
        assert!(
            reference.cited_id < reference.work_id,
            "a citation must point at a strictly smaller work id, got {} -> {}",
            reference.cited_id,
            reference.work_id
        );
        let cited = works
            .get(&reference.cited_id)
            .unwrap_or_else(|| panic!("citation names unknown work {}", reference.cited_id));
        assert!(
            cited.day <= reference.day,
            "citation of work {} is dated {} but the work was made {}",
            cited.work_id,
            reference.day,
            cited.day
        );
        assert!(
            !retired.contains(&reference.cited_id),
            "citation names work {}, which was already retired",
            reference.cited_id
        );
    }
    assert!(
        citations > 0,
        "twelve years with twelve makers must produce a citation"
    );
}

/// 建筑永远只沿表里那四条合法边移动。
#[test]
fn a_building_moves_only_along_the_table() {
    let mut state = world(
        200_000,
        150_000,
        &[(1, 100, 9_000, true), (2, 100, 9_000, true)],
    );
    // 建造在季节边界上运行，所以三年是十二个边界：足以让
    // 一个空壳被规划、建造并完工。
    run_for(&mut state, &CultureSystem::new(), 3 * TICKS_PER_YEAR);

    let mut phases: BTreeMap<u64, Vec<(u32, BuildingPhase)>> = BTreeMap::new();
    for event in facts(&state, culture::EVENT_KIND_BUILDING_STATE) {
        let record = culture::BuildingState::from_event(event).expect("a decodable building state");
        phases
            .entry(record.building_id)
            .or_default()
            .push((record.day, record.phase));
    }
    assert!(
        !phases.is_empty(),
        "three years with a surplus must plan a building"
    );
    for (building, timeline) in phases {
        let mut current = BuildingPhase::Planned;
        let seen = timeline.clone();
        for (index, (day, recorded)) in timeline.into_iter().enumerate() {
            if index == 0 {
                assert_eq!(
                    recorded,
                    BuildingPhase::Planned,
                    "building {building} must start planned, timeline {seen:?}"
                );
                continue;
            }
            assert!(
                culture::building_transition(current, recorded),
                "building {building} moved {current:?} -> {recorded:?} on day {day}, which the table forbids"
            );
            current = recorded;
        }
    }
}

/// 作品只有在它推导出的传播衰减到零之后才退休。
///
/// The test plants one poor work (quality one, spread seventeen) on day zero and runs ten local
/// 年：它的传播在九年后消失，所以退休分支是被真正走到的，而不是
/// 仅仅被守卫的。
#[test]
fn a_work_is_retired_only_when_its_spread_is_gone() {
    let mut state = world(200_000, 150_000, &[(1, 100, 9_000, true)]);
    let author = being_id(1);
    let poor = Work {
        work_id: culture::work_id_for(0, author),
        author,
        domain: WorkDomain::Poetry,
        quality: 1,
        spread: 17,
        day: 0,
    };
    plant(
        &mut state,
        culture::EVENT_KIND_WORK,
        author,
        poor.to_payload(),
    );
    run_for(&mut state, &CultureSystem::new(), 10 * TICKS_PER_YEAR);

    let works: BTreeMap<u64, Work> = facts(&state, culture::EVENT_KIND_WORK)
        .into_iter()
        .filter_map(Work::from_event)
        .map(|work| (work.work_id, work))
        .collect();
    let days_per_year = u32::try_from(culture::days_per_year(&state)).expect("a sane year");

    let mut retirements = 0usize;
    let mut times_retired = 0usize;
    for event in facts(&state, culture::EVENT_KIND_WORK_RETIRED) {
        let record = culture::WorkRetired::from_event(event).expect("a decodable retirement");
        retirements += 1;
        if record.work_id == poor.work_id {
            times_retired += 1;
            assert_eq!(
                record.day,
                9 * days_per_year,
                "the poor work must decay out in its ninth year, not on day {}",
                record.day
            );
        }
        let work = works
            .get(&record.work_id)
            .unwrap_or_else(|| panic!("retired work {} was never created", record.work_id));
        assert_eq!(
            culture::spread_at(days_per_year, work, record.day),
            0,
            "work {} was retired on day {} with spread still left",
            record.work_id,
            record.day
        );
    }
    assert!(retirements > 0, "the planted work must be retired");
    assert_eq!(times_retired, 1, "a work is retired once, not once a day");
}

/// 庆典每年每个节日只举办一次，出席人数就是到场的群众。
#[test]
fn a_festival_happens_once_per_year_and_counts_the_crowd() {
    let mut state = world(
        200_000,
        150_000,
        &[
            (1, 100, 9_000, true),
            (2, 100, 9_000, true),
            (3, 100, 9_000, false),
        ],
    );
    // 一个完整的本地年：四个四分日。
    run_for(&mut state, &CultureSystem::new(), TICKS_PER_YEAR);

    let mut per_year: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    for event in facts(&state, culture::EVENT_KIND_FESTIVAL) {
        let festival = culture::Festival::from_event(event).expect("a decodable festival");
        assert_eq!(
            festival.attendance, 2,
            "only the living attend, got {}",
            festival.attendance
        );
        per_year
            .entry(festival.year)
            .or_default()
            .push(festival.index);
    }
    assert!(
        !per_year.is_empty(),
        "a full local year must hold at least one festival"
    );
    for (year, indexes) in per_year {
        let unique: BTreeSet<u8> = indexes.iter().copied().collect();
        assert_eq!(
            unique.len(),
            indexes.len(),
            "year {year} celebrated festival {indexes:?} twice"
        );
    }
}

/// 三个社会系统从不写叙事 lens 之外的东西，这正是让
/// schema 停在版本 5 的原因。
#[test]
fn the_social_systems_write_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if !matches!(meta.id.get(), LIFE | UNDERWORLD | CULTURE) {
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
        assert!(!meta.parallel_safe, "no shipped system is parallel safe");
    }
    assert_eq!(
        checked, 3,
        "the three social systems must be in the registry"
    );
}

/// 默认注册表跑完整个社会切片，不用模型，也不用浮点。
#[test]
fn a_small_world_runs_the_whole_slice() {
    let mut state = world(
        200_000,
        150_000,
        &[
            (1, 100, 9_000, true),
            (2, 9_500, 8_000, true),
            (3, 100, 500, true),
        ],
    );
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..200 {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    // tick 推进了，日志增长了，每条事实的每个 subject 都是真实实体。
    assert_eq!(state.meta.tick, Tick::new(200));
    assert!(!state.narrative.events.is_empty());
    for event in &state.narrative.events {
        if !event.kind().as_str().starts_with("life.")
            && !event.kind().as_str().starts_with("underworld.")
            && !event.kind().as_str().starts_with("culture.")
        {
            continue;
        }
        assert!(
            state.has_entity(event.subject()),
            "fact {} has subject {:?}, which is not in the state",
            event.kind().as_str(),
            event.subject()
        );
    }
}
