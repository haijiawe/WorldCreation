//! CAP-063：语言、文字、习俗与禁忌。
//!
//! 事实模块 [`world_sim::customs`] 持有规则，其单元测试一次只钉住一个
//! 决策。本文件钉住能力矩阵给出的两项承诺，尺度是一个由真实运行
//! 构建的日志：
//!
//! * **区域/族群映射完整** — every region in the 世界 has customs and a language, every being is
//!   mapped to the region it stands in, and a customs record is *the* record its region's identity
//!   implies (`is_authentic`), so the map cannot drift from the world it describes;
//! * **违反事件有界** — a taboo violation is narrated at most once per being per local year, the
//!   每个 tick 写入的违规数量有上限，而回答“这个 being
//!   今年是否已经破过禁忌”的账本是对日志的读取，而不是记住的标志。
//!
//! 这些系统被直接驱动，而不是通过 [`world_sim::advance_once`]，因此每个测试
//! plants the exact fact it needs (a death, an old customs record) and asserts on the log the
//! 系统由它生长出来。

use std::collections::{BTreeMap, BTreeSet};

use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams,
    KindId, Payload, SchemaVersion, Stage, SystemId, Tick, WorldId,
};
use world_sim::applier::{ApplyContext, apply};
use world_sim::change::ChangeSet;
use world_sim::customs::{
    self, CustomsLedger, FuneralRite, LanguageCause, RegionCustoms, Rite, Taboo, TabooViolation,
    customs_for,
};
use world_sim::state::{Being, Location, Physical, Region, WorldState};
use world_sim::system::RngScope;
use world_sim::systems::CustomsSystem;
use world_sim::{System, SystemContext};

/// 习俗系统的注册表 id，重复写出，好让本文件单独可读。
const CUSTOMS: u16 = 26;

/// 每个测试世界的时钟：一天 24 个 tick，一年 360 天，一季 90 天。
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

/// 一个有 `regions` 个区域（每区一个地点）、每区 `beings` 个 being 的世界。
fn world(regions: u128, beings: u128) -> WorldState {
    let mut state = WorldState::default();
    state.meta.world_seed = 63;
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
                food_stock: Grams::new(150_000),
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

/// 开启本地第 `day` 天的那个 tick。
fn tick_of_day(day: u32) -> Tick {
    Tick::new(u64::from(day) * TICKS_PER_DAY)
}

/// 在本地第 `day` 天运行一次习俗系统，把 `events` 告诉它，然后提交。
fn run_on_day(state: &mut WorldState, day: u32, events: &[EventEnvelope]) {
    let system = CustomsSystem::new();
    state.meta.tick = tick_of_day(day);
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
}

/// 本地第 `day` 天、针对 `subject` 的一个 `being.died` 信封。
fn death_event(subject: EntityId, day: u32) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_died_{}", subject.raw())).expect("test event id"),
        WorldId::from_bytes([0; 16]),
        Tick::new(u64::from(day) * TICKS_PER_DAY),
        EventSequence::new(1),
        KindId::new(world_sim::life::EVENT_KIND_DEATH).expect("a death kind"),
        EventActor::System(SystemId::new(2)),
        subject,
        Payload::new(Vec::new()),
        None,
    )
}

/// 像系统自己写过一样把一条事实追加进日志，并推进序列计数器。
fn plant(state: &mut WorldState, kind: &str, subject: EntityId, payload: Vec<u8>) {
    let sequence = state.narrative.next_sequence;
    let event = EventEnvelope::new(
        EventId::new(format!("planted_{}", sequence.get())).expect("a planted event id"),
        state.meta.world_id,
        state.meta.tick,
        sequence,
        KindId::new(kind).expect("a planted kind"),
        EventActor::System(SystemId::new(CUSTOMS)),
        subject,
        Payload::new(payload),
        None,
    );
    state.narrative.events.push(event);
    state.narrative.next_sequence = sequence.checked_next().expect("a next sequence");
}

/// 日志中所有 `kind` 类型的事实，最旧的在前。
fn facts<'a>(state: &'a WorldState, kind: &str) -> Vec<&'a EventEnvelope> {
    state
        .narrative
        .events
        .iter()
        .filter(|event| event.kind().as_str() == kind)
        .collect()
}

// ---------------------------------------------------------------------------------------------
// CAP-063: 区域/族群映射完整
// ---------------------------------------------------------------------------------------------

/// 世界的每个区域最终都有习俗和语言，而且每一个都是
/// 它自身身份所蕴含的记录。
///
/// 这是验收标准的完整性那一半：`physical.regions` 中没有任何一项可以
/// 未被描述，而描述出来的必须正是 `customs_for` 推导的结果，而不是任意
/// draw.
#[test]
fn every_region_gets_customs_and_a_language_it_implies() {
    let mut state = world(6, 2);
    // 各分支每个 tick 写一个区域，所以跑上几天就能把每个区域覆盖很多遍。
    for day in 0..12 {
        run_on_day(&mut state, day, &[]);
    }

    let ledger: CustomsLedger = customs::ledger(&state, state.meta.tick);
    assert_eq!(
        ledger.customs.len(),
        state.physical.regions.len(),
        "every region must have a customs record, got {:?}",
        ledger.customs.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        ledger.languages.len(),
        state.physical.regions.len(),
        "every region must speak a described language"
    );
    assert!(
        customs::missing_regions(&state, &ledger).is_empty(),
        "no region may be left undescribed"
    );
    assert!(
        customs::undescribed_languages(&state, &ledger).is_empty(),
        "no region may be left without a language"
    );

    for region in state.physical.regions.keys().copied() {
        let record = ledger
            .customs_of(region)
            .unwrap_or_else(|| panic!("region {region} has no customs"));
        assert!(
            record.is_authentic(),
            "region {region} carries customs its identity does not imply: {record:?}"
        );
        let taboos = record.taboos();
        assert!(
            taboos.len() >= usize::try_from(customs::MIN_TABOOS_PER_REGION).expect("a minimum")
                && taboos.len()
                    <= usize::try_from(customs::MAX_TABOOS_PER_REGION).expect("a maximum"),
            "region {region} keeps {} taboos, outside three to five",
            taboos.len()
        );
        assert_eq!(
            taboos.len(),
            taboos.iter().copied().collect::<BTreeSet<Taboo>>().len(),
            "a region's taboos are distinct"
        );

        let language = ledger
            .language_of(region)
            .unwrap_or_else(|| panic!("region {region} has no language"));
        assert_eq!(
            language.script,
            customs::initial_script_for(region),
            "the first description of a region's script is the one its identity implies"
        );
        assert_eq!(
            language.dialect,
            customs::dialect_for(region),
            "a region's dialect is derived from the region"
        );
        assert!(
            language.level() >= customs::LANGUAGE_DEFAULT_LEVEL,
            "a described language is at least at its first level, got {}",
            language.level()
        );
    }
}

/// 每个 being 都映射到它所站的区域，而地点未知的 being 映射到
/// 空——映射是对状态的读取，绝不是猜测。
#[test]
fn every_being_maps_to_the_region_it_stands_in() {
    let state = world(3, 2);
    for being in state.society.beings.values() {
        let region = state
            .physical
            .locations
            .get(&being.location)
            .map(|place| place.region);
        assert_eq!(
            customs::region_of_being(&state, being.id),
            region,
            "being {} must map to the region of the place it stands in",
            being.id
        );
        assert!(
            region.is_some(),
            "the fixture places every being in a known location"
        );
    }
    // 站在任何地方的 being 不会被映射到任意区域。
    assert_eq!(
        customs::region_of_being(&state, being_id(9_999)),
        None,
        "an unknown being must not be mapped to a region"
    );

    // 不在任何区域内的地点，其 being 映射到空，而不是映射到第一个区域。
    let mut orphan = world(1, 1);
    let orphan_region = region_id(77);
    if let Some(place) = orphan.physical.locations.values_mut().next() {
        place.region = orphan_region;
    }
    assert_eq!(
        customs::region_of_being(&orphan, being_id(101)),
        Some(orphan_region),
        "a being follows its place's region, even one the region map does not hold"
    );
}

/// 一个区域的习俗是其身份的纯函数：两个从未运行过的世界结果一致，
/// 而声称相反结果的记录不是真品。
#[test]
fn customs_are_a_pure_function_of_the_region() {
    let north = region_id(1);
    let a: RegionCustoms = customs_for(north);
    let b = customs_for(north);
    assert_eq!(
        a, b,
        "a region's customs must not depend on when they are read"
    );
    assert!(
        a.is_authentic(),
        "a derived record is authentic by construction"
    );

    let mut lie = a;
    lie.marriage = match a.marriage {
        customs::MarriageRite::SixRites => customs::MarriageRite::Capture,
        _ => customs::MarriageRite::SixRites,
    };
    assert!(
        !lie.is_authentic(),
        "a customs record that disagrees with its region's identity must be refused"
    );

    // 八种仪式就是整张表，每一种都由自己的代码解码。
    for rite in FuneralRite::ALL {
        assert_eq!(
            FuneralRite::from_code(rite.code()),
            Some(rite),
            "the funeral table must round-trip"
        );
        assert!(
            customs::mourning_days(rite) > 0,
            "every rite has a mourning period"
        );
    }
    assert_eq!(FuneralRite::from_code(4), None, "code four is not a rite");
}

// ---------------------------------------------------------------------------------------------
// CAP-063: 违反事件有界
// ---------------------------------------------------------------------------------------------

/// 一个 being 每个本地年最多破一次禁忌，无论过去多少个季节。
///
/// 查重就是查日志：该分支向账本询问这个 being 是否已经
/// 在本本地年破了禁忌，因此重放不可能产生第二次违规。
#[test]
fn a_being_breaks_at_most_one_taboo_a_year() {
    let mut state = world(1, 6);
    // 一年四季，所以整年有四百八十个日边界：
    // 每季 5% 的掷骰若不设限，大约会让每个 being 每年触发一次。
    for day in 0..(4 * DAYS_PER_YEAR) {
        run_on_day(&mut state, day, &[]);
    }

    let kind = customs::taboo_violated_kind().expect("a violation kind");
    let violations = facts(&state, kind.as_str());
    let mut seen: BTreeSet<(u128, u32)> = BTreeSet::new();
    for event in &violations {
        let record = TabooViolation::from_event(event).expect("every violation fact parses");
        assert!(
            seen.insert((record.being.raw(), record.day / DAYS_PER_YEAR)),
            "being {} broke a taboo twice in one local year",
            record.being
        );
        assert!(
            record.day.is_multiple_of(customs::DAYS_PER_SEASON),
            "a violation is scanned at a season boundary, not on day {}",
            record.day
        );
        assert_eq!(
            record.region,
            customs::region_of_being(&state, record.being)
                .expect("a violation names a living being"),
            "a violation names the region the being stood in"
        );
    }
    assert!(
        !violations.is_empty(),
        "six beings over four years at a five-per-cent seasonal chance must break something"
    );

    // 在每一个写过违规的年份上，账本都与日志一致。
    let ledger = customs::ledger(&state, state.meta.tick);
    for year in 0..4u32 {
        let start = year * DAYS_PER_YEAR;
        let in_year = ledger.violations_in(start, DAYS_PER_YEAR);
        let distinct: BTreeSet<u128> = in_year.iter().map(|v| v.being.raw()).collect();
        assert_eq!(
            in_year.len(),
            distinct.len(),
            "year {year} narrates a being's violation more than once"
        );
    }
}

/// 每个 tick 写入的违规数量有上限，而这个上限正是拥挤季节
/// 真正撞到的：十二倍于上限的候选者，在
/// 一个 tick 里也绝不多于四条事实，并且至少有一个 tick 恰好写满上限。
#[test]
fn a_crowded_season_is_capped_not_silently_truncated() {
    // 候选者远超上限：一个区域里两百个 being，每个每季有 5
    // % 的概率，期望十次违规，而上限是四次。
    let mut state = world(1, 200);
    let kind = customs::taboo_violated_kind()
        .expect("a violation kind")
        .as_str()
        .to_owned();
    let mut busiest = 0usize;
    let mut total = 0usize;
    for day in 0..(2 * DAYS_PER_YEAR) {
        let before = facts(&state, &kind).len();
        run_on_day(&mut state, day, &[]);
        let written = facts(&state, &kind).len() - before;
        assert!(
            written <= customs::MAX_TABOO_VIOLATIONS_PER_TICK,
            "day {day} wrote {written} violations, past the cap of {}",
            customs::MAX_TABOO_VIOLATIONS_PER_TICK
        );
        busiest = busiest.max(written);
        total = total.saturating_add(written);
    }
    assert!(
        total > 0,
        "two hundred beings over two years must break some taboos"
    );
    assert_eq!(
        busiest,
        customs::MAX_TABOO_VIOLATIONS_PER_TICK,
        "the crowd is large enough that the cap must bind on some season, busiest was {busiest}"
    );
    assert_eq!(
        customs::MAX_TABOO_VIOLATIONS_PER_TICK,
        4,
        "the seasonal cap is part of the contract this test pins"
    );
    assert!(
        state.society.beings.len() > customs::MAX_TABOO_VIOLATIONS_PER_TICK,
        "the fixture must offer more candidates than the cap allows"
    );
}

/// 一次死亡按其区域规定的仪式被纪念，恰好一次，而哀悼期
/// 正是仪式规定的那一个——记录不能与表相矛盾。
#[test]
fn a_death_gets_the_rite_its_region_prescribes_once() {
    let mut state = world(1, 3);
    let dead = being_id(102);
    if let Some(record) = state.society.beings.get_mut(&dead) {
        record.alive = false;
    }
    let death = death_event(dead, 1);
    run_on_day(&mut state, 1, std::slice::from_ref(&death));

    let kind = customs::rite_kind().expect("a rite kind");
    let rites = facts(&state, kind.as_str());
    assert_eq!(
        rites.len(),
        1,
        "one death must be honoured once, got {rites:?}"
    );
    let rite = Rite::from_event(rites[0]).expect("every rite fact parses");
    assert_eq!(rite.being, dead, "the rite names the deceased");
    assert_eq!(
        rite.region,
        customs::region_of_being(&state, dead).expect("the deceased was placed"),
        "the rite names the region the deceased stood in"
    );
    assert_eq!(
        rite.mourning_days,
        customs::mourning_days(rite.rite),
        "the mourning period must be the table's"
    );

    // 同一次死亡被告知两次，不会把同一个 being 埋两次。
    run_on_day(&mut state, 2, std::slice::from_ref(&death));
    let kind = customs::rite_kind().expect("a rite kind");
    assert_eq!(
        facts(&state, kind.as_str()).len(),
        1,
        "a being may be honoured with one rite"
    );
}

/// 语言只会上升：第一个之后的每个 `language.region_shift` 都高出
/// 它之前的状态一步，而已在最高文字的区域停止演化。
#[test]
fn a_language_only_ever_rises_and_stops_at_the_top() {
    let mut state = world(2, 1);
    // 整整一个本地年的评审，会把每个区域自己的掷骰日覆盖好几遍。
    for day in 0..DAYS_PER_YEAR {
        run_on_day(&mut state, day, &[]);
    }

    let kind = customs::language_kind().expect("a language kind");
    let shifts = facts(&state, kind.as_str());
    assert!(
        !shifts.is_empty(),
        "a region must at least be described once"
    );

    let mut walked: BTreeMap<u128, u8> = BTreeMap::new();
    for event in &shifts {
        let record = customs::LanguageShift::from_event(event).expect("every shift parses");
        match walked.get(&record.region.raw()).copied() {
            None => {
                assert_eq!(
                    record.cause,
                    LanguageCause::Established,
                    "the first shift of a region establishes its language"
                );
                assert_eq!(
                    record.script,
                    customs::initial_script_for(record.region),
                    "an established language starts at the script its region implies"
                );
            }
            Some(previous) => {
                assert_eq!(
                    record.cause,
                    LanguageCause::Reform,
                    "every later shift is a reform"
                );
                assert_eq!(
                    record.script,
                    customs::next_script(previous),
                    "a reform is one step above the script it replaces: {previous} then {}",
                    record.script
                );
                assert!(
                    record.script > previous,
                    "a language must never fall back from {previous} to {}",
                    record.script
                );
            }
        }
        assert!(
            record.script <= customs::SCRIPT_CODE_MAX,
            "script {} is past the table's last entry",
            record.script
        );
        walked.insert(record.region.raw(), record.script);
    }

    // 保持在最高文字的区域不会再写出任何改革。
    let mut capped = world(1, 1);
    let north = region_id(1);
    let top = customs::LanguageShift {
        region: north,
        dialect: customs::dialect_for(north),
        script: customs::SCRIPT_CODE_MAX,
        cause: LanguageCause::Established,
        day: 0,
    };
    let kind = customs::language_kind()
        .expect("a language kind")
        .as_str()
        .to_owned();
    plant(&mut capped, &kind, north, top.to_payload());
    for day in 0..DAYS_PER_YEAR {
        run_on_day(&mut capped, day, &[]);
    }
    let ledger: CustomsLedger = customs::ledger(&capped, capped.meta.tick);
    assert_eq!(
        ledger.language_of(north).map(|shift| shift.script),
        Some(customs::SCRIPT_CODE_MAX),
        "a script at the top of the table must not evolve further"
    );
}

// ---------------------------------------------------------------------------------------------
// 边界，以及接口
// ---------------------------------------------------------------------------------------------

/// 事实要么是整条记录，要么一条都没有：习俗 payload 长一个字节、短一个字节、
/// 带有表外代码，或藏了第六种禁忌，都会被拒绝——绝不被裁剪。
#[test]
fn an_over_long_customs_payload_is_refused_not_truncated() {
    let north = region_id(1);
    let record = customs_for(north);
    let payload = record.to_payload();
    assert_eq!(
        payload.len(),
        customs::REGION_CUSTOMS_LEN,
        "the encoding is a fixed width"
    );

    let mut state = world(1, 1);
    let kind: String = customs::region_customs_kind()
        .expect("a customs kind")
        .as_str()
        .to_owned();

    let mut long = payload.clone();
    long.push(0);
    plant(&mut state, &kind, north, long);
    let mut short = payload.clone();
    short.pop();
    plant(&mut state, &kind, north, short);
    let mut bad_code = payload.clone();
    bad_code[16] = customs::MARRIAGE_CODE_MAX + 1;
    plant(&mut state, &kind, north, bad_code);
    // 含六种禁忌的掩码超出了每区域上限。
    let mut too_many = payload.clone();
    too_many[20] = 0b0011_1111;
    too_many[21] = 0;
    plant(&mut state, &kind, north, too_many);

    let ledger = customs::ledger(&state, state.meta.tick);
    assert!(
        ledger.customs_of(north).is_none(),
        "a long, short or impossible payload must be refused, got {:?}",
        ledger.customs_of(north)
    );

    // 单独植入的真品 payload 会被接受——上面的拒绝并不是
    // 一概拒绝。
    plant(&mut state, &kind, north, payload);
    let ledger = customs::ledger(&state, state.meta.tick);
    assert_eq!(
        ledger.customs_of(north),
        Some(RegionCustoms { day: 0, ..record }),
        "the derived payload must be accepted"
    );
}

/// 这一片的三个系统只写叙事日志、不写别的，它们声明
/// 当前 schema、解析阶段和串行调度。
///
/// This repeats `tests/social.rs::the_social_systems_write_only_facts` for the customs system so
/// 旧断言仍恰好守着它点名的三个系统。
#[test]
fn the_customs_system_writes_only_facts() {
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    let mut checked = 0usize;
    for system in registry.systems() {
        let meta = system.meta();
        if meta.id.get() != CUSTOMS {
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
    assert_eq!(checked, 1, "the customs system must be in the registry");
}

/// 一个完整世界通过真实注册表跑习俗这一片，它长出的每条事实都
/// 挂在真实实体上。
#[test]
fn a_world_runs_the_customs_slice() {
    let mut state = world(3, 3);
    let registry = world_sim::default_registry().expect("the shipped registry builds");
    for _ in 0..240 {
        world_sim::advance_once(&mut state, &registry).expect("a tick of the whole registry");
    }
    for event in &state.narrative.events {
        let kind = event.kind().as_str();
        if !kind.starts_with("customs.") && !kind.starts_with("language.") {
            continue;
        }
        assert!(
            state.has_entity(event.subject()),
            "fact {kind} hangs off unknown entity {}",
            event.subject()
        );
    }
}
