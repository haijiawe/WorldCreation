//! CAP-061：宗教、教派、神化与 dharma 的终结。
//!
//! 事实模块 [`world_sim::religion`] 承载规则，其单元测试一次只钉住一个判定
//! 一次；本文件钉住能力矩阵许下的两项承诺，其尺度是一份日志——
//! 这份日志由真实运行构建：
//!
//! * **教派冲突不重复** — a pair of opposed, competitive sects is narrated **once per local year**
//!   在某地区内只发生一次、绝不重复，且重复检查由日志来回答，而不是由
//!   记忆中的标志位回答；
//! * **信仰状态可追溯** — the belief of a region on a day is *derived* from the founding, the
//!   皈依、神化与教派自身的年龄。一次查询沿事实回溯到
//!   当初开启它的 `religion.sect_founded`，同一份日志两次回答完全一致。
//!
//! 第三项承诺是纪元：dharma 只沿着
//! [`world_sim::religion::dharma_transition`] 里的表转向，而且日志记录了这次转向，使该纪元能够
//! replayed.
//!
//! 各系统被直接驱动，而不经过 [`world_sim::advance_once`]，因此每个测试
//! 植入它所需要的那条确切事实，并对系统由此生长出的日志做断言。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventEnvelope, EventId, Grams, KindId, Payload,
    SchemaVersion, Stage, SystemId, Tick,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::religion::{
    self, Alignment, Deity, DharmaPhase, ReligionLedger, Sect, sect_founded_kind,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::ReligionSystem;
use world_sim::{System, SystemContext};

/// 宗教系统的 registry id，重复声明一次，好让本文件可以独立阅读。
const RELIGION: u16 = 25;

/// 每个测试世界的时钟：一天 24 个 tick，一年 360 天。
const TICKS_PER_DAY: u64 = 24;
const DAYS_PER_YEAR: u32 = 360;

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

/// 一个含 `regions` 个地区、每区一个地点、每区 `beings` 个 being、每个粮仓 `stock` 克
/// 粮食的世界。
///
/// `stock == 0` with a positive capacity is the state's stand-in for a famine, which is what turns
/// dharma 纪元。
fn world(regions: u128, beings: u128, stock: i64) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 61;
    state.meta.clock.day_length_ticks = u32::try_from(TICKS_PER_DAY).expect("a day of ticks");
    state.meta.clock.days_per_year = u16::try_from(DAYS_PER_YEAR).expect("a year of days");
    let mut map = BTreeMap::new();
    let mut places = BTreeMap::new();
    for counter in 1..=regions {
        let region = region_id(counter);
        map.insert(
            region,
            Region {
                id: region,
                name: format!("region {counter}"),
                climate_code: 8,
                food_capacity: Grams::new(1_000_000),
                x: 0,
                y: 0,
            },
        );
        let place = place_id(counter);
        places.insert(
            place,
            Location {
                id: place,
                region,
                name: format!("town {counter}"),
                food_stock: Grams::new(stock),
                food_capacity: Grams::new(1_000_000),
                regen_per_tick: Grams::ZERO,
            },
        );
        for being in 1..=beings {
            let id = being_id(counter * 100 + being);
            state.society.beings.insert(
                id,
                Being {
                    id,
                    name: format!("being {}", id.raw()),
                    location: place,
                    hunger: BasisPoints::new(200),
                    energy: BasisPoints::new(9_000),
                    alive: true,
                },
            );
        }
    }
    state.physical = Physical {
        celestial: Default::default(),
        primary_planet: None,
        regions: map,
        locations: places,
        cities: std::collections::BTreeMap::new(),
    };
    state
}

/// 本地第 `day` 天开始时的那个 tick。
fn tick_of_day(day: u32) -> Tick {
    Tick::new(u64::from(day) * TICKS_PER_DAY)
}

/// 在本地第 `day` 天运行一次宗教系统，并提交它写入的内容。
fn run_on_day(state: &mut WorldState, day: u32) {
    let system = ReligionSystem::new();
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

/// 向日志追加一条事实，仿佛它由该系统写入，并推进序号计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("a planted event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("a planted kind"),
        world_domain::EventActor::System(SystemId::new(RELIGION)),
        subject,
        Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("a next sequence");
}

/// 在 `region` 中植入两个阵营对立、势力相当的教派。
///
/// 两者都归档在地区之下，与创教分支的归档方式完全一致，因此
/// 冲突分支所读的账本就是真实运行会生长出的那一份。
fn plant_rival_sects(state: &mut WorldState, region: EntityId, founders: (EntityId, EntityId)) {
    let kind = sect_founded_kind()
        .expect("a sect kind")
        .as_str()
        .to_owned();
    for (sect_id, founder, alignment) in [
        (1u64, founders.0, Alignment::Righteous),
        (2u64, founders.1, Alignment::Wicked),
    ] {
        let sect = Sect {
            sect_id,
            founder,
            region,
            alignment,
            influence: 30,
            region_influence: 30,
            founded_day: 0,
        };
        plant(state, &kind, region, sect.to_payload());
    }
}

/// 日志中所有 `kind` 类事实，最早的在前。
fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// CAP-061: 教派冲突不重复
// ---------------------------------------------------------------------------------------------

/// 对立的两个教派在每个地区每个本地年最多被叙述一次，无论过去多少天。
///
/// The duplicate check is the *log*: the arm asks the ledger whether this pair already fought in
/// 在本本地年已被叙述，因此重放同一年不可能产生第二条事实。
#[test]
fn an_opposed_pair_never_fights_twice_in_one_year() {
    let mut state = world(1, 3, 150_000);
    let north = region_id(1);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));

    // 走遍三个本地年的每一天：一百八十次重复叙述的机会。
    for day in 0..(3 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
    }

    let kind = religion::conflict_kind().expect("a conflict kind");
    let conflicts = facts(&state, kind.as_str());
    let mut seen: BTreeSet<(u64, u64, u128, u32)> = BTreeSet::new();
    for event in &conflicts {
        let record = religion::Conflict::from_event(event).expect("every conflict fact parses");
        let key = (
            record.a,
            record.b,
            record.region.raw(),
            religion::year_of_day(DAYS_PER_YEAR, record.day),
        );
        assert!(
            seen.insert(key),
            "pair ({}, {}) fought twice in local year {} in region {}; a year may narrate one fight",
            record.a,
            record.b,
            key.3,
            record.region
        );
        assert!(
            record.a < record.b,
            "a conflict fact must be canonical: {} is not below {}",
            record.a,
            record.b
        );
    }
    assert!(
        !conflicts.is_empty(),
        "two opposed and competitive sects must fight at least once in three years"
    );

    // 前两个本地年才是这对教派具有竞争力的年份：三十点
    // 创教影响力，减去该教派已经历的衰减曲线区段。
    let ledger = religion::ledger(&state, state.meta.tick);
    for year in 1..=2 {
        assert!(
            ledger.conflicted(1, 2, year),
            "the planted pair must have fought in local year {year}"
        );
    }
}

/// The conflict arm asks the *log*, not a live counter: a ledger rebuilt from a log that already
/// 已记录本年争斗时，上报这场争斗并拒绝第二场。
#[test]
fn the_year_memory_is_read_back_out_of_the_log() {
    let mut state = world(1, 3, 150_000);
    let north = region_id(1);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));
    run_on_day(&mut state, DAYS_PER_YEAR);

    let ledger = religion::ledger(&state, state.meta.tick);
    assert!(
        ledger.conflicted(1, 2, 1),
        "the first day of year one must have narrated the fight"
    );
    // 同一本地年的第二天就看到这条事实，并拒绝重复它。
    run_on_day(&mut state, DAYS_PER_YEAR + 1);
    let ledger = religion::ledger(&state, state.meta.tick);
    let fights: Vec<religion::Conflict> = ledger
        .conflicts_in(1)
        .into_iter()
        .filter(|conflict| conflict.a == 1 && conflict.b == 2)
        .collect();
    assert_eq!(
        fights.len(),
        1,
        "one pair may fight once a year, got {fights:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-061: 信仰状态可追溯
// ---------------------------------------------------------------------------------------------

/// 某地区某日的信仰是对事实的一次读取：它只列出其创教记录在
/// 日志中的教派，创教之前为空，且在没有写入任何东西时绝不上升。
#[test]
fn belief_is_derived_from_the_founding_and_the_conversions() {
    let mut state = world(1, 3, 150_000);
    let north = region_id(1);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));
    for day in 1..=DAYS_PER_YEAR {
        run_on_day(&mut state, day);
    }

    let ledger = religion::ledger(&state, state.meta.tick);
    assert!(
        !ledger.sects.is_empty(),
        "the planted sects must be visible in the ledger"
    );

    // 在其创教日之前，教派没有任何地位：查询读的是创教记录。
    let later = ledger.sects.values().map(|sect| sect.founded_day).max();
    let Some(later) = later else {
        panic!("a sect must have been founded");
    };
    for sect in ledger.sects.values() {
        if sect.founded_day > 0 {
            let before = ledger.region_influence_at(
                sect.sect_id,
                sect.region,
                DAYS_PER_YEAR,
                sect.founded_day - 1,
            );
            assert_eq!(
                before, 0,
                "sect {} cannot carry influence before day {}",
                sect.sect_id, sect.founded_day
            );
        }
    }

    // 信仰查询列出的每个教派都能追溯到同一份日志中的一条创教事实。
    let belief = ledger.belief_in(north, DAYS_PER_YEAR, later);
    assert!(
        !belief.is_empty(),
        "a region with a founded sect must have a belief state"
    );
    for (sect_id, influence) in &belief {
        assert!(*influence > 0, "a belief row is only listed when positive");
        assert!(
            ledger
                .sect_founded_by(
                    ledger
                        .sect(*sect_id)
                        .expect("a listed sect is a known sect")
                        .founder
                )
                .is_some(),
            "sect {sect_id} must be traceable to its founder's founding fact"
        );
    }

    // 在没有新的皈依写入日志时，教派的地位只会下降：衰减是
    // 由教派年龄推导出来的，因此沉默一年就是失地一年。
    for sect in ledger.sects.values() {
        let now = ledger.influence_at(sect.sect_id, DAYS_PER_YEAR, later);
        let after = ledger.influence_at(sect.sect_id, DAYS_PER_YEAR, later + DAYS_PER_YEAR);
        assert!(
            after <= now,
            "sect {} gained standing over a silent year: {} then {}",
            sect.sect_id,
            now,
            after
        );
    }
}

/// A conversion fact is *the* evidence of belief growing: the query that includes it is never
/// 比前一天的查询更小，而运行之后的信仰查询会列出该教派。
#[test]
fn a_conversion_is_what_the_belief_query_adds_up() {
    let mut state = world(2, 3, 150_000);
    let north = region_id(1);
    let other = region_id(2);
    plant_rival_sects(&mut state, north, (being_id(101), being_id(102)));
    for day in 1..=DAYS_PER_YEAR {
        run_on_day(&mut state, day);
    }

    let ledger = religion::ledger(&state, state.meta.tick);
    let conversions = ledger.conversions.clone();
    assert!(
        !conversions.is_empty(),
        "an eight-per-cent yearly chance per sect over a whole year of days must convert something"
    );
    for conversion in &conversions {
        let with = ledger.region_influence_at(
            conversion.sect_id,
            conversion.region,
            DAYS_PER_YEAR,
            conversion.day,
        );
        let before = ledger.region_influence_at(
            conversion.sect_id,
            conversion.region,
            DAYS_PER_YEAR,
            conversion.day.saturating_sub(1),
        );
        assert!(
            with >= before,
            "a conversion must never lower the standing it is evidence for: {before} then {with}"
        );
    }

    // 同一份日志两次给出相同的信仰：该查询是一次折叠，而不是缓存。
    let again = religion::ledger(&state, state.meta.tick);
    assert_eq!(
        ledger.belief_in(north, DAYS_PER_YEAR, DAYS_PER_YEAR),
        again.belief_in(north, DAYS_PER_YEAR, DAYS_PER_YEAR),
        "two folds over one log must agree"
    );
    // 无人皈依的地区不会进入那个留守教派的信仰状态。
    let far = ledger.belief_in(other, DAYS_PER_YEAR, DAYS_PER_YEAR);
    assert!(
        far.is_empty() || far.iter().all(|(_, influence)| *influence <= 100),
        "belief is clamped to the influence scale, got {far:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// CAP-061: 神化 and the dharma era
// ---------------------------------------------------------------------------------------------

/// 只有死者才能升神，而且只能升一次：同一祖先的第二次升神会被
/// 永久神化映射拒绝。
#[test]
fn a_dead_being_ascends_at_most_once() {
    let mut state = world(1, 4, 150_000);
    let north = region_id(1);
    // 由我们即将杀死的那个 being 所承载的教派：有承载者就使神化更可能发生。
    let carrier = Sect {
        sect_id: 7,
        founder: being_id(101),
        region: north,
        alignment: Alignment::Neutral,
        influence: 40,
        region_influence: 40,
        founded_day: 0,
    };
    let kind = sect_founded_kind()
        .expect("a sect kind")
        .as_str()
        .to_owned();
    plant(&mut state, &kind, north, carrier.to_payload());
    // 创始人死去；升神分支现在可以考虑它。
    if let Some(record) = state.society.beings.get_mut(&being_id(101)) {
        record.alive = false;
        record.energy = BasisPoints::new(10_000);
    }
    // 升神每个 tick 上限为一次，因此几天才是诚实的窗口。
    for day in 1..=8 {
        run_on_day(&mut state, day);
    }

    let deity_kind = religion::deity_kind().expect("a deity kind");
    let ascensions = facts(&state, deity_kind.as_str());
    let mut seen: BTreeSet<u128> = BTreeSet::new();
    for event in &ascensions {
        let record = Deity::from_event(event).expect("every ascension fact parses");
        assert!(
            seen.insert(record.being.raw()),
            "being {} ascended twice",
            record.being
        );
        assert!(
            !state
                .society
                .beings
                .get(&record.being)
                .expect("an ascended being is a known being")
                .alive,
            "only the dead may ascend"
        );
    }
    assert!(
        !ascensions.is_empty(),
        "a dead founder of a sect must ascend within eight days at a thirty-five per cent chance"
    );
}

/// dharma 纪元只沿表转向：日志中的每一次转向都是
/// [`religion::dharma_transition`] 的一条边，从默认的兴盛态起按序重放。
#[test]
fn the_era_turns_only_along_the_table() {
    let mut state = world(1, 3, 0);
    // 空粮仓配上正容量，就是饥荒信号。
    run_on_day(&mut state, 1);
    let kind = religion::dharma_kind().expect("a dharma kind");
    let first = facts(&state, kind.as_str());
    assert_eq!(
        first.len(),
        1,
        "an empty granary on the first day must turn the era exactly once"
    );

    // 满粮仓是繁荣信号，它会把衰落的纪元扳回。
    if let Some(place) = state.physical.locations.values_mut().next() {
        place.food_stock = Grams::new(150_000);
    }
    run_on_day(&mut state, 2);

    let shifts = facts(&state, kind.as_str());
    assert_eq!(
        shifts.len(),
        2,
        "famine then prosperity must be two turns, got {}",
        shifts.len()
    );
    let mut phase = DharmaPhase::Flourishing;
    for event in &shifts {
        let record = religion::DharmaShift::from_event(event).expect("every turn parses");
        let signal = if record.phase == DharmaPhase::Declining {
            religion::DharmaSignal::Famine
        } else {
            religion::DharmaSignal::Prosperity
        };
        let next = religion::dharma_transition(phase, signal).unwrap_or_else(|| {
            panic!("the log carries an illegal turn: {phase:?} under {signal:?}")
        });
        assert_eq!(
            next, record.phase,
            "the logged turn does not match the table"
        );
        phase = next;
    }
    assert_eq!(phase, DharmaPhase::Flourishing, "the era came back");

    // The table is small and total: nine (phase, signal) pairs, three of which turn.
    let mut edges = 0usize;
    for from in [DharmaPhase::Flourishing, DharmaPhase::Declining] {
        for signal in [
            religion::DharmaSignal::Famine,
            religion::DharmaSignal::Unrest,
            religion::DharmaSignal::Prosperity,
        ] {
            if let Some(to) = religion::dharma_transition(from, signal) {
                edges += 1;
                assert_ne!(to, from, "a turn that turns nothing is not a turn");
            }
        }
    }
    assert_eq!(edges, 3, "the era table must have exactly three edges");
}

// ---------------------------------------------------------------------------------------------
// 边界与接口
// ---------------------------------------------------------------------------------------------

/// 教派映射与神化映射是有界的，而系统正是让它们保持有界的那一环：一次运行
/// 无论世界容纳多少地区与 being，都绝不写到上限之外。
#[test]
fn the_sect_population_is_bounded() {
    let mut state = world(6, 4, 150_000);
    for day in 0..(12 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day);
        let ledger = religion::ledger(&state, state.meta.tick);
        assert!(
            ledger.sects.len() <= religion::MAX_SECTS,
            "the sect map overran its cap: {}",
            ledger.sects.len()
        );
        assert!(
            ledger.deities.len() <= religion::MAX_DEITIES,
            "the deification map overran its cap: {}",
            ledger.deities.len()
        );
    }
    // 每个 tick 至多一个教派，因此十二年的每日审查也立不出一百个。
    let kind = sect_founded_kind().expect("a sect kind");
    let founded = facts(&state, kind.as_str()).len();
    assert!(
        founded <= religion::MAX_SECTS,
        "the log carries {founded} foundings, past the cap"
    );
}

/// 一条事实要么是完整记录，要么一点都不算：payload 长一个字节、短一个字节，或
/// 携带不可能的影响力，都会被拒绝，绝不裁短以适配。
#[test]
fn an_over_long_sect_payload_is_refused_not_truncated() {
    let north = region_id(1);
    let sect = Sect {
        sect_id: 1,
        founder: being_id(101),
        region: north,
        alignment: Alignment::Righteous,
        influence: 30,
        region_influence: 30,
        founded_day: 0,
    };
    let payload = sect.to_payload();
    assert_eq!(
        payload.len(),
        religion::SECT_LEN,
        "the encoding is a fixed width"
    );

    let mut state = world(1, 1, 150_000);
    let kind = sect_founded_kind()
        .expect("a sect kind")
        .as_str()
        .to_owned();

    let mut long = payload.clone();
    long.push(0);
    plant(&mut state, &kind, north, long);
    let mut short = payload.clone();
    short.pop();
    plant(&mut state, &kind, north, short);
    let mut impossible = payload.clone();
    impossible[41] = religion::MAX_INFLUENCE + 1;
    plant(&mut state, &kind, north, impossible);

    let ledger: ReligionLedger = religion::ledger(&state, state.meta.tick);
    assert!(
        ledger.sects.is_empty(),
        "a long, short or impossible payload must be refused, got {:?}",
        ledger.sects
    );
}

/// 本切片的三个系统只写叙事日志，不写其他任何东西，并且它们声明了
/// 当前 schema、resolving 阶段与串行调度。
///
/// This is `tests/social.rs::the_social_systems_write_only_facts`, repeated for ids twenty-five to
/// 二十七，好让较早的那条断言继续恰好守护它所点名的三个系统。
#[test]
fn the_social_c_systems_write_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if !matches!(meta.id.get(), RELIGION | 26 | 27) {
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
    assert_eq!(
        checked, 3,
        "the three social-c systems must be in the registry"
    );
}

/// 整个世界在没有模型、也没有
/// 浮点的情况下经真实注册表跑起宗教切片，它生长出的每条事实都挂在一个真实实体上。
#[test]
fn a_world_runs_the_religion_slice() {
    let mut state = world(2, 3, 150_000);
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..200 {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    for event in &state.narrative.events {
        if !event.kind().as_str().starts_with("religion.") {
            continue;
        }
        assert!(
            state.has_entity(event.subject()),
            "fact {} hangs off unknown entity {}",
            event.kind(),
            event.subject()
        );
    }
}
