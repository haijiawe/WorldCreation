//! 文化层读模型的契约测试。
//!
//! 这里的每一条事实都由该层自己的记录类型和它们的 `to_payload` 造出来：载荷布局一变，
//! `world-sim` 的测试和这些一起红，而不是让视图去测一个 crate 早就不写的形状。

use app_api::views::culture::culture_view;
use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams,
    KindId, Payload, SystemId, Tick, WorldId,
};
use world_sim::culture::{
    self, Building, BuildingPhase, BuildingState, EVENT_KIND_BUILDING, EVENT_KIND_BUILDING_STATE,
    EVENT_KIND_FESTIVAL, EVENT_KIND_REFERENCE, EVENT_KIND_WORK, EVENT_KIND_WORK_RETIRED, Festival,
    Reference, Work, WorkDomain, WorkRetired,
};
use world_sim::retention;
use world_sim::state::{Being, Location, Region, WorldState};

const SYSTEM: u16 = 24;

fn being(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Being, counter).expect("valid identifier")
}

fn region(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Region, counter).expect("valid identifier")
}

fn location(counter: u128) -> EntityId {
    EntityId::from_parts(EntityKind::Location, counter).expect("valid identifier")
}

fn envelope_at(
    tick: Tick,
    kind: &str,
    sequence: u32,
    subject: EntityId,
    payload: Vec<u8>,
) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_{sequence}")).expect("test event id"),
        WorldId::from_bytes([0; 16]),
        tick,
        EventSequence::new(sequence),
        KindId::new(kind).expect("valid kind"),
        EventActor::System(SystemId::new(SYSTEM)),
        subject,
        Payload::new(payload),
        None,
    )
}

fn envelope(kind: &str, sequence: u32, subject: EntityId, payload: Vec<u8>) -> EventEnvelope {
    envelope_at(Tick::ZERO, kind, sequence, subject, payload)
}

fn commit(state: &mut WorldState, event: EventEnvelope) {
    let next = u32::try_from(state.narrative.events.len()).expect("small log");
    state.narrative.next_sequence = EventSequence::new(next.saturating_add(1));
    state.narrative.events.push(event);
}

/// 一处有名字的地点、一个住在那里的人：视图里的 `location_name` / `author_name` 就从这里来。
fn settled_state() -> (WorldState, EntityId, EntityId) {
    let mut state = WorldState::default();
    let region = region(1);
    let at = location(2);
    state.physical.regions.insert(
        region,
        Region {
            id: region,
            name: "低地".to_string(),
            climate_code: 3,
            food_capacity: Grams::new(1_000_000),
            x: 0,
            y: 0,
        },
    );
    state.physical.locations.insert(
        at,
        Location {
            id: at,
            region,
            name: "灰水磨坊".to_string(),
            food_stock: Grams::new(500_000),
            food_capacity: Grams::new(1_000_000),
            regen_per_tick: Grams::new(10),
        },
    );
    let author = being(3);
    state.society.beings.insert(
        author,
        Being {
            id: author,
            name: "阿禾".to_string(),
            location: at,
            hunger: BasisPoints::new(200),
            energy: BasisPoints::new(800),
            alive: true,
        },
    );
    (state, at, author)
}

fn sited(sequence: u32, day: u32, building_id: u64, at: EntityId, level: u8) -> EventEnvelope {
    envelope(
        EVENT_KIND_BUILDING,
        sequence,
        at,
        Building {
            building_id,
            location: at,
            level,
            day,
        }
        .to_payload(),
    )
}

fn moved(
    sequence: u32,
    day: u32,
    building_id: u64,
    phase: BuildingPhase,
    level: u8,
) -> EventEnvelope {
    envelope(
        EVENT_KIND_BUILDING_STATE,
        sequence,
        location(2),
        BuildingState {
            building_id,
            phase,
            level,
            day,
        }
        .to_payload(),
    )
}

fn made(
    sequence: u32,
    day: u32,
    work_id: u64,
    author: EntityId,
    domain: WorkDomain,
) -> EventEnvelope {
    envelope(
        EVENT_KIND_WORK,
        sequence,
        author,
        Work {
            work_id,
            author,
            domain,
            quality: 4,
            spread: 60,
            day,
        }
        .to_payload(),
    )
}

fn retired(sequence: u32, day: u32, work_id: u64) -> EventEnvelope {
    envelope(
        EVENT_KIND_WORK_RETIRED,
        sequence,
        being(3),
        WorkRetired { work_id, day }.to_payload(),
    )
}

fn cited(sequence: u32, day: u32, work_id: u64, cited_id: u64) -> EventEnvelope {
    envelope(
        EVENT_KIND_REFERENCE,
        sequence,
        being(3),
        Reference {
            work_id,
            cited_id,
            day,
        }
        .to_payload(),
    )
}

fn held(sequence: u32, day: u32, festival_id: u64, index: u8, year: u32) -> EventEnvelope {
    envelope(
        EVENT_KIND_FESTIVAL,
        sequence,
        location(2),
        Festival {
            festival_id,
            index,
            year,
            attendance: 120,
            day,
        }
        .to_payload(),
    )
}

#[test]
fn a_synthetic_log_folds_into_buildings_works_and_festivals() {
    let (mut state, at, author) = settled_state();
    let grain = BuildingPhase::from_code(1).expect("valid phase");
    let done = BuildingPhase::from_code(2).expect("valid phase");
    let poetry = WorkDomain::from_code(0).expect("valid domain");

    commit(&mut state, sited(0, 10, 7, at, 1));
    commit(&mut state, moved(1, 12, 7, grain, 1));
    commit(&mut state, moved(2, 40, 7, done, 2));
    commit(&mut state, sited(3, 50, 9, at, 3));
    commit(&mut state, made(4, 60, 11, author, poetry));
    commit(&mut state, made(5, 61, 12, author, poetry));
    commit(&mut state, retired(6, 70, 12));
    commit(&mut state, cited(7, 80, 11, 12));
    commit(&mut state, held(8, 90, 21, 1, 4));

    let view = culture_view(&state);
    let ledger = culture::ledger(&state, state.meta.tick);

    // 建筑：BTreeMap 的键序就是编号升序；视图不再排一次。
    assert_eq!(view.buildings.len(), 2);
    assert_eq!(view.buildings.len(), ledger.buildings.len());
    assert_eq!(view.buildings[0].building_id, "7");
    assert_eq!(view.buildings[1].building_id, "9");
    assert_eq!(
        view.buildings[0].location,
        at.to_base32(),
        "地点按 base32 上行"
    );
    assert_eq!(
        view.buildings[0].location_name.as_deref(),
        Some("灰水磨坊"),
        "名字来自 state 自己的地点表"
    );
    assert_eq!(
        view.buildings[0].location_name,
        state.physical.locations[&at].name.clone().into()
    );
    assert_eq!(view.buildings[0].phase, done.as_str());
    assert_eq!(view.buildings[0].phase_code, done.code());
    assert_eq!(
        view.buildings[0].level, 2,
        "等级取账本的 level_of，而不是定址时的等级"
    );
    assert_eq!(view.buildings[0].day, 10);
    assert!(
        (1..=culture::MAX_BUILDING_LEVEL).contains(&view.buildings[0].level),
        "接口只承诺 1..=5 的等级"
    );
    // 没有生命周期事实的建筑按账本默认值出现，而不是消失。
    assert_eq!(view.buildings[1].phase, BuildingPhase::Planned.as_str());
    assert_eq!(view.buildings[1].phase_code, 0);

    // 作品：两件都在，退休的那件 live=false。
    assert_eq!(view.works.len(), 2);
    assert_eq!(view.works.len(), ledger.works.len());
    assert_eq!(view.works[0].work_id, "11");
    assert_eq!(view.works[0].author, author.to_base32());
    assert_eq!(view.works[0].author_name.as_deref(), Some("阿禾"));
    assert_eq!(view.works[0].domain, poetry.as_str());
    assert_eq!(view.works[0].domain_code, poetry.code());
    assert_eq!(view.works[0].quality, 4);
    assert_eq!(view.works[0].spread, 60);
    assert!(view.works[0].live);
    assert!(!view.works[1].live, "退休之后不再流传");
    assert!(
        ledger.retired.contains_key(&12),
        "退休事实被账本记下，视图只反映它的后果"
    );

    // 节日：按（年、年内序号）排，不是按编号。
    assert_eq!(view.festivals.len(), 1);
    assert_eq!(view.festivals.len(), ledger.festivals.len());
    assert_eq!(view.festivals[0].festival_id, "21");
    assert_eq!(view.festivals[0].index, 1);
    assert_eq!(view.festivals[0].year, 4);
    assert_eq!(view.festivals[0].attendance, 120);
    assert_eq!(view.festivals[0].day, 90);

    // 引用与演出只进 coverage 的计数，不单列行：界面目前没有它们的位置。
    assert_eq!(view.coverage.facts_matched, 9);
    assert_eq!(view.coverage.undecodable_facts, 0);
    assert_eq!(view.coverage.verdict(), "complete");
}

#[test]
fn festivals_are_ordered_by_year_then_index() {
    let (mut state, _, _) = settled_state();
    // 编号顺序故意与（年、序号）顺序相反。
    commit(&mut state, held(0, 400, 1, 3, 5));
    commit(&mut state, held(1, 100, 2, 0, 4));
    commit(&mut state, held(2, 200, 3, 2, 4));

    let view = culture_view(&state);

    let order: Vec<(u32, u8)> = view
        .festivals
        .iter()
        .map(|festival| (festival.year, festival.index))
        .collect();
    assert_eq!(order, vec![(4, 0), (4, 2), (5, 3)]);
}

#[test]
fn an_empty_log_is_reported_as_nothing_happened() {
    let view = culture_view(&WorldState::default());

    assert!(view.buildings.is_empty());
    assert!(view.works.is_empty());
    assert!(view.festivals.is_empty());
    assert_eq!(view.coverage.events_committed, 0);
    assert_eq!(view.coverage.facts_matched, 0);
    assert_eq!(view.coverage.verdict(), "no_facts_written");
}

#[test]
fn culture_facts_are_durable_under_the_retention_policy() {
    let (mut state, at, author) = settled_state();
    commit(&mut state, sited(0, 10, 7, at, 2));
    commit(
        &mut state,
        made(1, 20, 11, author, WorkDomain::from_code(1).expect("valid")),
    );

    let plan = retention::prune(&mut state, 0);

    assert_eq!(plan.drop, 0);
    assert_eq!(state.narrative.events.len(), 2);
    let view = culture_view(&state);
    assert_eq!(view.buildings.len(), 1);
    assert_eq!(view.works.len(), 1);
    assert_eq!(view.coverage.pruned_events, 0);
}

#[test]
fn a_building_level_outside_one_to_five_is_reported_rather_than_shown() {
    let (mut state, at, _) = settled_state();
    commit(&mut state, sited(0, 10, 7, at, 2));
    // 长度合法、等级越界：编码器能读长度，解码器拒绝这个值。
    let mut bad = Building {
        building_id: 8,
        location: at,
        level: 2,
        day: 20,
    }
    .to_payload();
    bad[24] = 9;
    commit(&mut state, envelope(EVENT_KIND_BUILDING, 1, at, bad));

    let view = culture_view(&state);

    assert_eq!(view.buildings.len(), 1, "只有合法的建筑折进来");
    assert_eq!(view.coverage.facts_matched, 2);
    assert_eq!(view.coverage.facts_decoded, 1);
    assert_eq!(view.coverage.undecodable_facts, 1);
    assert_eq!(view.coverage.verdict(), "payloads_unreadable");
}

#[test]
fn facts_older_than_the_ledger_window_are_counted_but_not_folded() {
    // 账本只看 now 之前 12 年，coverage 数的是整条日志：两者不是一回事，这里把它钉住，
    // 免得有人把「行数少于 facts_matched」当成视图丢记录。
    let (mut state, at, _) = settled_state();
    commit(&mut state, sited(0, 10, 7, at, 2));

    state.meta.tick = Tick::new(
        culture::ticks_per_year(&state)
            .saturating_mul(culture::LEDGER_WINDOW_YEARS)
            .saturating_add(1),
    );

    let view = culture_view(&state);

    assert!(view.buildings.is_empty(), "窗口之外的事实不折进行里");
    assert_eq!(view.coverage.facts_matched, 1, "但 coverage 仍然数到了它");
    assert_eq!(view.coverage.undecodable_facts, 0);
    assert_eq!(view.coverage.verdict(), "complete");
}
