//! Contract tests for the projection query (§5.3 of `JOB-0004-simulation-slice`).
//!
//! 夹具是手工搭的 [`WorldState`]：每个计数、tick、id 与名字都在
//! 此处选定，因此断言失败会指向单个数字，而不是一个生成出来的世界。
//! fixture is deliberately interesting in three ways: five beings (so `limit = 2` needs
//! three pages), one dead being (so `being_count != alive_count`), and events pushed in
//! an order that is *not* the wire order (so `event_feed` proves the server sorts).

use std::collections::HashSet;

use app_api::{
    ApiError, CalendarFields, ErrorCode, EventHistory, ProjectionPage, ProjectionRequest,
    ProjectionRow, WorldCatalog, WorldOverviewRow, WorldSummary, list_worlds, projection_query,
    projection_query_with_history,
};
use serde_json::{Value, json};
use world_domain::{
    BasisPoints, EntityId, EntityKind, EventActor, EventEnvelope, EventId, EventSequence, Grams,
    KindId, Payload, Revision, SystemId, Tick, WorldId,
};
use world_sim::state::{Being, Location, Narrative, Region, WorldMeta, WorldState, default_clock};
use world_store::archive::{ArchiveFile, ArchivedEvent, ArchivedIdentity};

/// 夹具 tick；在默认时钟下这是第 1 年、第 104 天、04:00。
const WORLD_TICK: u64 = 2_500;

/// 夹具 revision，因此由它产生的 cursor 可以通过抬高状态来变旧。
const WORLD_REVISION: u64 = 7;

/// 夹具世界 id：十六个 `0x42` 字节，因此其十六进制文本便于肉眼核对。
fn world() -> WorldId {
    WorldId::from_bytes([0x42; 16])
}

/// 夹具世界 id 的 wire 文本。
fn world_hex() -> String {
    world().to_hex()
}

/// 用给定计数器构造 `kind` 的实体 id。
fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

/// 构造一个合法的 kind 标签。
fn kind(text: &str) -> KindId {
    KindId::new(text).expect("fixture kind ids are valid")
}

/// 构造一条已提交的事件信封。
fn event(
    sequence: u32,
    tick: u64,
    kind_text: &str,
    actor: EventActor,
    subject: EntityId,
) -> EventEnvelope {
    EventEnvelope::new(
        EventId::new(format!("evt_{sequence}")).expect("fixture event ids are valid"),
        world(),
        Tick::new(tick),
        EventSequence::new(sequence),
        kind(kind_text),
        actor,
        subject,
        Payload::new(Vec::<u8>::new()),
        None,
    )
}

/// The fixture metadata: world id, name, tick, revision and the default clock.
fn metadata() -> WorldMeta {
    WorldMeta {
        world_id: world(),
        world_seed: 11,
        name: "Testworld".to_string(),
        tick: Tick::new(WORLD_TICK),
        revision: Revision::new(WORLD_REVISION),
        clock: default_clock(),
        ..WorldMeta::default()
    }
}

/// 夹具叙事：四条事件故意不按 wire 顺序推入。
///
/// Append order is 2, 0, 3, 1; the expected feed is (tick desc, sequence desc):
/// 3, 2, 0 (all tick 2500), then 1 (tick 2490).
fn narrative() -> Narrative {
    Narrative {
        events: vec![
            event(
                2,
                WORLD_TICK,
                "being.contact",
                EventActor::Entity(entity(EntityKind::Being, 1)),
                entity(EntityKind::Being, 2),
            ),
            event(
                0,
                WORLD_TICK,
                "world.calendar",
                EventActor::System(SystemId::new(1)),
                entity(EntityKind::Being, 1),
            ),
            event(
                3,
                WORLD_TICK,
                "being.hunger.changed",
                EventActor::System(SystemId::new(2)),
                entity(EntityKind::Being, 4),
            ),
            event(
                1,
                WORLD_TICK - 10,
                "world.calendar",
                EventActor::System(SystemId::new(1)),
                entity(EntityKind::Being, 1),
            ),
        ],
        next_sequence: EventSequence::new(4),
        // JOB-0009 adds fields to `Narrative` (minds/anchors). This fixture only
        // 只关心事件流，因此其余部分从 `Default` 取，而
        // 不去枚举它不测试的字段。
        ..Narrative::default()
    }
}

/// 整份文件据以断言的这个手工搭的世界。
fn fixture() -> WorldState {
    let mut state = WorldState {
        meta: metadata(),
        narrative: narrative(),
        ..WorldState::default()
    };

    let region = entity(EntityKind::Region, 1);
    state.physical.regions.insert(
        region,
        Region {
            id: region,
            name: "Lowlands".to_string(),
            climate_code: 3,
            food_capacity: Grams::new(1_000),
            x: 0,
            y: 0,
        },
    );

    let river = entity(EntityKind::Location, 1);
    let quarry = entity(EntityKind::Location, 2);
    for (id, name) in [(river, "River Camp"), (quarry, "Old Quarry")] {
        state.physical.locations.insert(
            id,
            Location {
                id,
                region,
                name: name.to_string(),
                food_stock: Grams::new(500),
                food_capacity: Grams::new(800),
                regen_per_tick: Grams::new(5),
            },
        );
    }

    // Five beings, four alive: `being_count = 5`, `alive_count = 4`.
    let beings = [
        (1_u128, "Ayla", river, 900_i32, 8_000_i32, true),
        (2, "Borin", river, 1_200, 7_500, true),
        (3, "Ceyla", river, 1_500, 6_000, true),
        (4, "Doran", quarry, 9_000, 100, false),
        (5, "Esen", quarry, 400, 9_900, true),
    ];
    for (counter, name, location, hunger, energy, alive) in beings {
        let id = entity(EntityKind::Being, counter);
        state.society.beings.insert(
            id,
            Being {
                id,
                name: name.to_string(),
                location,
                hunger: BasisPoints::new(hunger),
                energy: BasisPoints::new(energy),
                alive,
            },
        );
    }

    // Pushed out of wire order on purpose: see `narrative()`.

    // R21：给其中一个 being 一张真实的出生台账，其余保持无台账（`census` 这类
    // 不经过 `materialise` 的诊断路径就是如此），这样投影的 `Option` 两种分支都被覆盖。
    let founded = entity(EntityKind::Being, 1);
    let mut record = world_sim::birth::founder_record(&state, founded, 11_900)
        .expect("fixture founder record must be computable");
    // R22：这一行有意立户，另一个 being 仍无台账，覆盖 `household_id` 与 `birth=null` 两条分支。
    record.household_id = 7;
    state.society.births.insert(founded, record);

    state
}

/// 构造一个面向夹具世界的请求。
fn request(view: &str, cursor: Option<&str>, limit: Option<u32>) -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_hex(),
        view: view.to_string(),
        cursor: cursor.map(str::to_string),
        limit,
    }
}

/// 唯一那行 overview，并在此处落实“恰好一行”规则。
fn overview_row(page: &ProjectionPage) -> &WorldOverviewRow {
    assert_eq!(
        page.rows.len(),
        1,
        "world_overview must return exactly one row"
    );
    match &page.rows[0] {
        ProjectionRow::WorldOverview(row) => row,
        other => panic!("expected a world_overview row, got {other:?}"),
    }
}

/// 某页的 being id，按页内顺序。
fn being_ids(page: &ProjectionPage) -> Vec<String> {
    page.rows
        .iter()
        .map(|row| match row {
            ProjectionRow::Being(row) => row.being_id.clone(),
            other => panic!("expected a being row, got {other:?}"),
        })
        .collect()
}

/// 某页的事件行，按页内顺序。
fn event_rows(page: &ProjectionPage) -> Vec<&app_api::EventRow> {
    page.rows
        .iter()
        .map(|row| match row {
            ProjectionRow::Event(row) => row,
            other => panic!("expected an event row, got {other:?}"),
        })
        .collect()
}

/// 逐页走完一个视图，按顺序返回每一页。
fn collect_pages(state: &WorldState, view: &str, limit: u32) -> Vec<ProjectionPage> {
    let mut pages = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = projection_query(state, &request(view, cursor.as_deref(), Some(limit)))
            .unwrap_or_else(|error| panic!("paging {view} failed: {error}"));
        cursor = page.next_cursor.clone();
        pages.push(page);
        if cursor.is_none() {
            return pages;
        }
        assert!(pages.len() <= 50, "paging {view} did not terminate");
    }
}

/// 查询并断言该请求被拒绝。
fn query_err(state: &WorldState, request: &ProjectionRequest) -> ApiError {
    projection_query(state, request).expect_err("the request must be rejected")
}

/// 断言一个 `INVALID_ARGUMENT`，其消息点名 `needle`。
fn assert_invalid(error: &ApiError, needle: &str) {
    assert_eq!(
        error.code,
        ErrorCode::InvalidArgument,
        "unexpected error: {}",
        error.message
    );
    assert!(
        error.message.contains(needle),
        "message {:?} does not name the offending value {needle:?}",
        error.message
    );
}

// ---------------------------------------------------------------------------
// (a) world_overview: exactly one row carrying the fixture's counts and calendar.
// ---------------------------------------------------------------------------

#[test]
fn world_overview_returns_one_row_with_fixture_counts_and_calendar() {
    let state = fixture();
    let page =
        projection_query(&state, &request("world_overview", None, None)).expect("overview page");

    assert_eq!(page.world_id, world_hex());
    assert_eq!(page.view, "world_overview");
    assert_eq!(page.revision, WORLD_REVISION.to_string());
    assert!(!page.reset, "the first page always has reset: false");
    assert_eq!(page.next_cursor, None);
    assert_eq!(page.projection_hash, None);

    let row = overview_row(&page);
    assert_eq!(row.world_id, world_hex());
    assert_eq!(row.name, "Testworld");
    assert_eq!(row.tick, WORLD_TICK.to_string());
    assert_eq!(row.revision, WORLD_REVISION.to_string());
    assert_eq!(row.being_count, 5);
    assert_eq!(row.alive_count, 4);
    assert_eq!(row.location_count, 2);
    // Tick 2500 on the default clock (24 ticks/day, 1 tick/hour, 360 days/year):
    // 2500 / 24 = 104 days plus 4 ticks, so year 1, day 104, 04:00.
    assert_eq!(
        row.calendar,
        CalendarFields {
            year: 1,
            day_of_year: 104,
            hour: 4,
            minute: 0,
        }
    );
}

#[test]
fn world_overview_ignores_a_larger_limit_and_never_pages() {
    let state = fixture();
    // The shared default `limit` (100) is already above the view's single row, so the
    // view 必须截断而不是拒绝：每个不特判 overview 的客户端
    // 仍能拿到自己的页。
    for limit in [None, Some(1), Some(500)] {
        let page = projection_query(&state, &request("world_overview", None, limit))
            .expect("overview page");
        assert_eq!(page.rows.len(), 1);
        assert_eq!(page.next_cursor, None);
        assert!(!page.reset);
    }
}

// ---------------------------------------------------------------------------
// (b) being_list paging with limit = 2: no duplicates, no gaps.
// ---------------------------------------------------------------------------

#[test]
fn being_list_paging_walks_the_whole_list_without_duplicates_or_gaps() {
    let state = fixture();

    let one_shot =
        projection_query(&state, &request("being_list", None, Some(500))).expect("one-shot list");
    let one_shot_ids = being_ids(&one_shot);
    assert_eq!(one_shot_ids.len(), 5);
    assert_eq!(one_shot.next_cursor, None, "the whole list fits one page");
    assert!(!one_shot.reset);

    let pages = collect_pages(&state, "being_list", 2);
    let sizes: Vec<usize> = pages.iter().map(|page| page.rows.len()).collect();
    assert_eq!(sizes, vec![2, 2, 1], "five rows at limit 2 is 2+2+1");

    let paged_ids: Vec<String> = pages.iter().flat_map(being_ids).collect();
    assert_eq!(
        paged_ids, one_shot_ids,
        "paging must reproduce the one-shot list exactly"
    );
    assert_eq!(
        paged_ids,
        vec![
            entity(EntityKind::Being, 1).to_base32(),
            entity(EntityKind::Being, 2).to_base32(),
            entity(EntityKind::Being, 3).to_base32(),
            entity(EntityKind::Being, 4).to_base32(),
            entity(EntityKind::Being, 5).to_base32(),
        ]
    );

    let unique: HashSet<&String> = paged_ids.iter().collect();
    assert_eq!(unique.len(), paged_ids.len(), "paging returned a duplicate");

    let mut sorted = paged_ids.clone();
    sorted.sort();
    assert_eq!(
        sorted, paged_ids,
        "being_list must be ascending by being_id"
    );
}

#[test]
fn being_list_projects_the_birth_ledger_without_inventing_records() {
    let state = fixture();
    let page =
        projection_query(&state, &request("being_list", None, Some(500))).expect("one-shot list");
    let rows: Vec<&app_api::BeingRow> = page
        .rows
        .iter()
        .map(|row| match row {
            ProjectionRow::Being(row) => row,
            other => panic!("expected a being row, got {other:?}"),
        })
        .collect();

    let founded = entity(EntityKind::Being, 1);
    let ayla = rows
        .iter()
        .find(|row| row.being_id == founded.to_base32())
        .expect("fixture being 1 is present");
    let birth = ayla.birth.as_ref().expect("fixture being 1 has a ledger");
    let record = state
        .society
        .births
        .get(&founded)
        .expect("fixture being 1 has a ledger");

    assert_eq!(birth.birth_day, record.birth_day);
    assert_eq!(birth.birth_hour, record.birth_hour);
    assert_eq!(birth.birth_minute, record.birth_minute);
    assert_eq!(birth.sex, record.sex.as_str());
    assert_eq!(birth.father_id, None);
    assert_eq!(birth.mother_id, None);
    assert_eq!(birth.ancestral_virtue, 0);
    assert_eq!(birth.pillars.len(), 4);
    assert!(
        birth
            .pillars
            .iter()
            .all(|pillar| pillar.chars().count() == 2),
        "each pillar is one stem plus one branch, got {:?}",
        birth.pillars
    );
    assert_eq!(birth.element_counts.iter().sum::<u16>(), 8);
    // R22：只有 this fixture 一行立户，因此同户存活人数是 1。
    assert_eq!(birth.household_id, 7);
    assert_eq!(birth.household_size, 1);
    // R24：出生户摘要由同一张台账派生；单成员户的推定户主就是本人。
    let household = birth
        .household
        .as_ref()
        .expect("fixture household 7 has a ledger and must get a summary");
    assert_eq!(household.head_id.as_deref(), Some(ayla.being_id.as_str()));
    assert_eq!(household.head_name.as_deref(), Some("Ayla"));
    assert_eq!(household.head_age_years, Some(32));
    assert_eq!(household.member_count, 1);
    assert_eq!(household.alive_count, 1);
    assert_eq!(
        household.current_location_name.as_deref(),
        Some("River Camp"),
        "the fixture's only living member is at River Camp"
    );
    // WORLD_TICK = 2_500、默认 24 tick/天 → 第 104 天；出生日为 -11_900。
    assert_eq!(birth.age_days, 12_004);
    assert_eq!(birth.age_years, 32);

    let unfounded = rows
        .iter()
        .find(|row| row.being_id == entity(EntityKind::Being, 2).to_base32())
        .expect("fixture being 2 is present");
    assert_eq!(
        unfounded.birth, None,
        "no ledger must stay null, not a fake record"
    );

    let json = serde_json::to_value(ayla).expect("row serializes");
    assert_eq!(json["birth"]["birth_day"], -11_900);
    assert_eq!(json["birth"]["pillars"][0], birth.pillars[0]);
    assert_eq!(json["birth"]["household_id"], 7);
    assert_eq!(json["birth"]["household_size"], 1);
    assert_eq!(
        serde_json::to_value(unfounded).expect("row serializes")["birth"],
        Value::Null,
        "the wire keeps an explicit null for a missing ledger"
    );
}

#[test]
fn birth_household_summary_uses_the_oldest_living_member_as_head() {
    let mut state = fixture();
    let founded = entity(EntityKind::Being, 1);
    let second = entity(EntityKind::Being, 2);
    let mut second_record =
        world_sim::birth::founder_record(&state, second, 11_000).expect("second founder record");
    second_record.household_id = 7;
    state.society.births.insert(second, second_record);

    // 让一个已死者也有出生台账，验证 member_count 含死者、alive_count 不含，
    // 且死者所在地不参与“当前最常见地点”的统计。
    let dead = entity(EntityKind::Being, 4);
    let mut dead_record =
        world_sim::birth::founder_record(&state, dead, 10_000).expect("dead founder record");
    dead_record.household_id = 7;
    state.society.births.insert(dead, dead_record);

    // R26：有实体时成员表是权威，台账只提供出生日/性别等字段。
    state.society.households.insert(
        7,
        world_sim::birth::Household {
            id: 7,
            founded_tick: state.meta.tick,
            members: [founded, second, dead].into_iter().collect(),
        },
    );

    let page =
        projection_query(&state, &request("being_list", None, Some(500))).expect("one-shot list");
    let ayla = page
        .rows
        .iter()
        .find_map(|row| match row {
            ProjectionRow::Being(being) if being.name == "Ayla" => Some(being),
            _ => None,
        })
        .expect("Ayla is present");
    let household = ayla
        .birth
        .as_ref()
        .and_then(|birth| birth.household.as_ref())
        .expect("Ayla's household summary must be present");

    assert_eq!(household.member_count, 3);
    assert_eq!(household.alive_count, 2);
    assert_eq!(household.head_name.as_deref(), Some("Ayla"));
    assert_eq!(household.head_age_years, Some(32));
    assert_eq!(
        household.current_location_name.as_deref(),
        Some("River Camp"),
        "dead Doran at Old Quarry must not pull the household location"
    );
    assert_eq!(
        ayla.birth.as_ref().map(|birth| birth.household_size),
        Some(2)
    );
}

#[test]
fn being_list_reports_no_cursor_once_the_list_is_exhausted() {
    let state = fixture();
    let pages = collect_pages(&state, "being_list", 5);
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].rows.len(), 5);
    assert_eq!(pages[0].next_cursor, None);
}

// ---------------------------------------------------------------------------
// (c) reset is false on a first page and on a page continued by a valid cursor.
// ---------------------------------------------------------------------------

#[test]
fn reset_is_false_for_the_first_page_and_for_a_cursor_page() {
    let state = fixture();

    let first =
        projection_query(&state, &request("being_list", None, Some(2))).expect("first page");
    assert!(!first.reset);

    let cursor = first
        .next_cursor
        .clone()
        .expect("five beings at limit 2 leave rows for a second page");
    let second = projection_query(&state, &request("being_list", Some(&cursor), Some(2)))
        .expect("second page");
    assert!(!second.reset);
    assert_ne!(being_ids(&first), being_ids(&second));
}

// ---------------------------------------------------------------------------
// (d) a cursor from an older revision is STALE_REVISION, reset, and carries the
//     完整的第一页。
// ---------------------------------------------------------------------------

#[test]
fn stale_revision_invalidates_the_cursor() {
    let state = fixture();
    let first =
        projection_query(&state, &request("being_list", None, Some(2))).expect("first page");
    let cursor = first.next_cursor.clone().expect("more rows follow");

    // 世界在 cursor 签发之后推进了。
    let mut advanced = state.clone();
    advanced.meta.revision = Revision::new(WORLD_REVISION + 1);
    let fresh = projection_query(&advanced, &request("being_list", None, Some(2)))
        .expect("fresh first page at the new revision");
    let fresh_row_count = fresh.rows.len();
    let fresh_rows = serde_json::to_value(&fresh.rows).expect("serialise rows");

    let error = query_err(&advanced, &request("being_list", Some(&cursor), Some(2)));
    assert_eq!(error.code, ErrorCode::StaleRevision);

    let details = error
        .details
        .as_ref()
        .expect("STALE_REVISION must carry details the client can act on");
    assert_eq!(details["cursor_revision"], "7");
    assert_eq!(details["current_revision"], "8");

    // §5.3 rule 7: the invalidated page is a *full first page* with reset: true — not an
    // 那种要客户端重新请求的空错误。
    let page = &details["page"];
    assert_eq!(page["reset"], json!(true), "a stale cursor must set reset");
    assert_eq!(page["revision"], "8");
    assert_eq!(page["world_id"], world_hex());
    assert_eq!(page["view"], "being_list");
    assert_eq!(
        page["rows"], fresh_rows,
        "the stale page must be the first page at the current revision"
    );
    assert_eq!(
        page["rows"].as_array().map(Vec::len),
        Some(fresh_row_count),
        "the stale page must not be empty"
    );
    assert!(page["next_cursor"].is_string());
    assert_eq!(page["projection_hash"], Value::Null);
}

// ---------------------------------------------------------------------------
// (e) BACKPRESSURE never invalidates a cursor.
// ---------------------------------------------------------------------------

#[test]
fn backpressure_keeps_the_cursor_valid() {
    let state = fixture();
    let first =
        projection_query(&state, &request("being_list", None, Some(2))).expect("first page");
    let cursor = first.next_cursor.clone().expect("more rows follow");

    // 两次调用之间的 BACKPRESSURE 拒绝是可重试的拒绝，而不是
    // cursor 失效：客户端重试的是同一个 cursor。
    let refused = ApiError::new(ErrorCode::Backpressure, "queue is full", "test");
    assert!(
        refused.code.is_retryable(),
        "BACKPRESSURE must stay retryable, otherwise a client cannot tell it from a stale cursor"
    );

    let second = projection_query(&state, &request("being_list", Some(&cursor), Some(2)))
        .expect("a BACKPRESSURE rejection must not invalidate the cursor");
    assert!(!second.reset, "only STALE_REVISION sets reset");
    assert_eq!(being_ids(&second).len(), 2);

    // 同一 cursor、同一 revision：仍然有效，且逐字节确定。
    let again = projection_query(&state, &request("being_list", Some(&cursor), Some(2)))
        .expect("the cursor stays valid while the revision does not move");
    assert_eq!(again, second);
}

// ---------------------------------------------------------------------------
// (f) event_feed ordering: (tick desc, sequence desc).
// ---------------------------------------------------------------------------

#[test]
fn event_feed_is_ordered_by_tick_desc_then_sequence_desc() {
    let state = fixture();
    let page =
        projection_query(&state, &request("event_feed", None, Some(500))).expect("event feed");

    let sequences: Vec<&str> = event_rows(&page)
        .into_iter()
        .map(|row| row.sequence.as_str())
        .collect();
    let ticks: Vec<&str> = event_rows(&page)
        .into_iter()
        .map(|row| row.tick.as_str())
        .collect();
    assert_eq!(
        sequences,
        vec!["3", "2", "0", "1"],
        "tick desc first, sequence desc inside a tick"
    );
    assert_eq!(ticks, vec!["2500", "2500", "2500", "2490"]);
    assert_eq!(page.next_cursor, None);

    // 行 payload 由信封投影而来，而不是来自不透明的 payload 字节。
    let newest = event_rows(&page)[0];
    assert_eq!(newest.kind, "being.hunger.changed");
    assert_eq!(newest.subject_id, entity(EntityKind::Being, 4).to_base32());
    assert_eq!(newest.summary, "being.hunger.changed by system:2");
}

#[test]
fn event_feed_reports_the_place_the_envelope_recorded() {
    // JOB-0087：地点在提交时被写入信封，并原样投影。
    // 投影从不根据主体当前所在的位置去猜。
    let mut state = fixture();
    let river = entity(EntityKind::Location, 1);
    let lowlands = entity(EntityKind::Region, 1);
    let stranger = entity(EntityKind::Location, 77);

    for (sequence, place) in [
        (4, Some(river)),
        (5, Some(lowlands)),
        (6, None),
        (7, Some(stranger)),
    ] {
        let envelope = event(
            sequence,
            WORLD_TICK + 1,
            "site.note",
            EventActor::System(SystemId::new(2)),
            river,
        )
        .with_place(place);
        state.narrative.events.push(envelope);
    }
    state.narrative.next_sequence = EventSequence::new(8);

    let page =
        projection_query(&state, &request("event_feed", None, Some(500))).expect("event feed");
    let rows = event_rows(&page);
    let by_sequence: std::collections::BTreeMap<&str, &app_api::EventRow> = rows
        .iter()
        .map(|row| (row.sequence.as_str(), *row))
        .collect();

    let at_river = by_sequence["4"];
    assert_eq!(
        at_river.place_id.as_deref(),
        Some(river.to_base32().as_str())
    );
    assert_eq!(at_river.place_name.as_deref(), Some("River Camp"));

    let in_region = by_sequence["5"];
    assert_eq!(
        in_region.place_name.as_deref(),
        Some("Lowlands"),
        "a region is a place too: the frontier fact happened somewhere"
    );

    let placeless = by_sequence["6"];
    assert!(
        placeless.place_id.is_none() && placeless.place_name.is_none(),
        "an event with no place stays placeless; the projection must not invent one"
    );

    let unknown = by_sequence["7"];
    assert_eq!(
        unknown.place_id.as_deref(),
        Some(stranger.to_base32().as_str())
    );
    assert_eq!(
        unknown.place_name.as_deref(),
        Some(stranger.to_base32().as_str()),
        "no name in this slice: fall back to the id rather than inventing a name"
    );
}

#[test]
fn event_feed_paging_follows_the_same_order_without_duplicates() {
    let state = fixture();
    let pages = collect_pages(&state, "event_feed", 2);
    let sizes: Vec<usize> = pages.iter().map(|page| page.rows.len()).collect();
    assert_eq!(sizes, vec![2, 2]);

    let sequences: Vec<String> = pages
        .iter()
        .flat_map(|page| {
            event_rows(page)
                .into_iter()
                .map(|row| row.sequence.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(sequences, vec!["3", "2", "0", "1"]);
}

// (f2) 快路径：语料本身已升序时走反向迭代，产物必须与全量排序逐行相同。
#[test]
fn event_feed_ascending_fast_path_returns_the_same_rows_as_sorting() {
    let interleaved = fixture();
    let mut ascending = fixture();
    ascending.narrative.events.sort_by(|left, right| {
        (left.tick(), left.sequence()).cmp(&(right.tick(), right.sequence()))
    });
    assert_ne!(
        interleaved
            .narrative
            .events
            .iter()
            .map(EventEnvelope::sequence)
            .collect::<Vec<_>>(),
        ascending
            .narrative
            .events
            .iter()
            .map(EventEnvelope::sequence)
            .collect::<Vec<_>>(),
        "the fixture must not already be in ascending order, or this test proves nothing"
    );

    let read = |state: &WorldState, limit: u32| -> Vec<(String, String)> {
        collect_pages(state, "event_feed", limit)
            .iter()
            .flat_map(|page| {
                event_rows(page)
                    .into_iter()
                    .map(|row| (row.tick.clone(), row.sequence.clone()))
                    .collect::<Vec<_>>()
            })
            .collect()
    };

    for limit in [1_u32, 2, 3, 10] {
        assert_eq!(
            read(&interleaved, limit),
            read(&ascending, limit),
            "fast path changed the page order at limit {limit}"
        );
    }
}

// ---------------------------------------------------------------------------
// (g) argument validation names the offending value.
// ---------------------------------------------------------------------------

#[test]
fn invalid_arguments_name_the_offending_value() {
    let state = fixture();

    let zero = query_err(&state, &request("being_list", None, Some(0)));
    assert_invalid(&zero, "0");

    let too_large = query_err(&state, &request("being_list", None, Some(501)));
    assert_invalid(&too_large, "501");

    let unknown = query_err(&state, &request("timeline_page", None, None));
    assert_invalid(&unknown, "timeline_page");
    assert!(
        unknown.message.contains("world_overview")
            && unknown.message.contains("being_list")
            && unknown.message.contains("event_feed"),
        "an unknown view must list the legal set, got {:?}",
        unknown.message
    );

    let mut foreign = request("being_list", None, None);
    foreign.world_id = WorldId::from_bytes([0x99; 16]).to_hex();
    let mismatched = query_err(&state, &foreign);
    assert_invalid(&mismatched, &foreign.world_id);

    let mut unparsable = request("being_list", None, None);
    unparsable.world_id = "not-a-world".to_string();
    assert_invalid(&query_err(&state, &unparsable), "not-a-world");

    let mut missing = request("being_list", None, None);
    missing.world_id = String::new();
    assert_invalid(&query_err(&state, &missing), "missing world_id");
}

#[test]
fn malformed_cursor_is_rejected() {
    let state = fixture();
    let being = entity(EntityKind::Being, 1).to_base32();
    let cases = [
        "not-a-cursor".to_string(),
        format!("p1.{}", world_hex()),
        format!("p1.{}.being_list.7", world_hex()),
        format!("p1.{}.being_list.07.{being}", world_hex()),
        format!("p1.{}.being_list.not-a-revision.{being}", world_hex()),
        format!("p1.{}.being_list.7.not-a-being", world_hex()),
        format!("p1.{}.event_feed.7.not-a-tick.3", world_hex()),
        format!("p9.{}.being_list.7.{being}", world_hex()),
    ];
    for case in cases {
        let error = query_err(&state, &request("being_list", Some(&case), None));
        assert_eq!(
            error.code,
            ErrorCode::InvalidArgument,
            "cursor {case:?} should be malformed"
        );
        assert!(
            error.message.contains("cursor"),
            "message {:?} must mention the cursor",
            error.message
        );
    }
}

#[test]
fn cursor_is_bound_to_its_world_and_view() {
    let state = fixture();
    let first =
        projection_query(&state, &request("being_list", None, Some(2))).expect("first page");
    let cursor = first.next_cursor.clone().expect("more rows follow");

    // Same cursor, different view: the binding is (world, view, revision, last key).
    let error = query_err(&state, &request("event_feed", Some(&cursor), Some(2)));
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(error.message.contains("being_list"), "{:?}", error.message);
    assert!(error.message.contains("event_feed"), "{:?}", error.message);

    // 为另一个世界铸造的 cursor 会被拒绝，即使它的 view、revision 与 key
    // 在其他方面都合法。
    let other = WorldId::from_bytes([0x99; 16]).to_hex();
    let being = entity(EntityKind::Being, 2).to_base32();
    let foreign = format!("p1.{other}.being_list.{WORLD_REVISION}.{being}");
    let error = query_err(&state, &request("being_list", Some(&foreign), Some(2)));
    assert_eq!(error.code, ErrorCode::InvalidArgument);
    assert!(
        error.message.contains("cursor belongs to world"),
        "{:?}",
        error.message
    );
}

#[test]
fn default_limit_is_the_contract_default() {
    let state = fixture();
    let omitted =
        projection_query(&state, &request("being_list", None, None)).expect("default page");
    let explicit =
        projection_query(&state, &request("being_list", None, Some(100))).expect("explicit page");
    assert_eq!(omitted, explicit);
}

// ---------------------------------------------------------------------------
// (h) an oversized page is rejected, never truncated.
// ---------------------------------------------------------------------------

#[test]
fn oversized_page_is_rejected_with_a_smaller_limit_suggestion() {
    let mut inflated = fixture();
    for being in inflated.society.beings.values_mut() {
        being.name = "x".repeat(60_000);
    }

    // 五个 60 kB 的名字约合 300 kB JSON：超出 256 KiB 预算。
    let error = query_err(&inflated, &request("being_list", None, None));
    assert_eq!(error.code, ErrorCode::ProjectionPayloadTooLarge);

    let details = error
        .details
        .as_ref()
        .expect("PROJECTION_PAYLOAD_TOO_LARGE must say what to retry with");
    assert_eq!(details["view"], "being_list");
    assert_eq!(details["limit"], 100);
    assert_eq!(details["max_bytes"], 256 * 1024);
    let actual = details["actual_bytes"]
        .as_u64()
        .expect("actual_bytes is a number");
    assert!(
        actual > 256 * 1024,
        "the fixture must actually exceed the budget, got {actual} bytes"
    );
    assert_eq!(
        details["suggested_limit"], 25,
        "the suggestion walks 100 -> 25 -> 10 -> 5"
    );
    assert_eq!(details["shrink_steps"], json!([25, 10, 5]));

    // 什么都没被截断：同一视图更小的一页仍然装得下并成功。
    let smaller = projection_query(&inflated, &request("being_list", None, Some(2)))
        .expect("two inflated rows fit the budget");
    assert_eq!(smaller.rows.len(), 2);
    assert!(!smaller.reset);

    // 在收缩阶梯的底部，没有更小的步长可建议。
    let at_floor = query_err(&inflated, &request("being_list", None, Some(5)));
    assert_eq!(at_floor.code, ErrorCode::ProjectionPayloadTooLarge);
    let details = at_floor.details.expect("details are present");
    assert_eq!(details["suggested_limit"], Value::Null);
}

#[test]
fn world_overview_is_also_checked_against_the_payload_budget() {
    let mut inflated = fixture();
    inflated.meta.name = "y".repeat(300_000);
    let error = query_err(&inflated, &request("world_overview", None, None));
    assert_eq!(error.code, ErrorCode::ProjectionPayloadTooLarge);
    let details = error.details.expect("details are present");
    assert_eq!(details["view"], "world_overview");
    assert_eq!(details["suggested_limit"], Value::Null);
}

// ---------------------------------------------------------------------------
// (i) every u64 is a decimal string on the wire.
// ---------------------------------------------------------------------------

#[test]
fn every_u64_field_is_a_decimal_string_on_the_wire() {
    let state = fixture();

    let overview =
        projection_query(&state, &request("world_overview", None, None)).expect("overview page");
    let text = serde_json::to_string(&overview).expect("serialise overview");
    assert!(
        text.contains("\"revision\":\"7\""),
        "page revision must be a quoted decimal string: {text}"
    );
    assert!(
        text.contains("\"tick\":\"2500\""),
        "row tick must be a quoted decimal string: {text}"
    );
    assert!(
        !text.contains("\"tick\":2500"),
        "tick must never be a JSON number: {text}"
    );
    assert!(
        !text.contains("\"revision\":7"),
        "revision must never be a JSON number: {text}"
    );
    // 窄计数器仍保持数字：只有 u64 字段会变为字符串。
    assert!(text.contains("\"being_count\":5"), "{text}");
    assert!(text.contains("\"alive_count\":4"), "{text}");
    assert!(text.contains("\"location_count\":2"), "{text}");
    assert!(text.contains("\"year\":1"), "{text}");

    let events = projection_query(&state, &request("event_feed", None, Some(2))).expect("events");
    let text = serde_json::to_string(&events).expect("serialise events");
    assert!(
        text.contains("\"sequence\":\"3\""),
        "sequence must be a quoted decimal string: {text}"
    );
    assert!(
        text.contains("\"tick\":\"2500\""),
        "event tick must be a quoted decimal string: {text}"
    );
    assert!(
        !text.contains("\"sequence\":3"),
        "sequence must never be a JSON number: {text}"
    );
    assert!(
        text.contains("\"next_cursor\":\"p1."),
        "a continued page must carry its cursor: {text}"
    );

    // 耗尽的一页仍携带两个可空字段，以显式 null 出现。
    let last =
        projection_query(&state, &request("event_feed", None, Some(500))).expect("last page");
    let value = serde_json::to_value(&last).expect("serialise last page");
    assert_eq!(value["next_cursor"], Value::Null);
    assert_eq!(value["projection_hash"], Value::Null);
    assert!(value.get("next_cursor").is_some(), "the key is present");
    assert!(value.get("projection_hash").is_some(), "the key is present");
}

// ---------------------------------------------------------------------------
// (11) list_worlds, behind the host-implemented catalog seam.
// ---------------------------------------------------------------------------

/// 一个测试自己掌控的目录，代替宿主那套基于 SQLite 的实现。
struct FakeCatalog {
    worlds: Vec<WorldSummary>,
}

impl WorldCatalog for FakeCatalog {
    fn worlds(&self) -> Vec<WorldSummary> {
        self.worlds.clone()
    }
}

/// 构造一条目录条目。
fn summary(world_id: WorldId, name: &str, tick: u64, revision: u64) -> WorldSummary {
    WorldSummary {
        world_id: world_id.to_hex(),
        name: name.to_string(),
        tick: tick.to_string(),
        revision: revision.to_string(),
    }
}

#[test]
fn list_worlds_sorts_catalog_entries_by_world_id() {
    let catalog = FakeCatalog {
        worlds: vec![
            summary(WorldId::from_bytes([0xbb; 16]), "Second", 20, 2),
            summary(WorldId::from_bytes([0xaa; 16]), "First", 10, 1),
        ],
    };

    let worlds = list_worlds(&catalog).expect("a valid catalog lists");
    assert_eq!(worlds.len(), 2);
    assert_eq!(worlds[0].name, "First");
    assert_eq!(worlds[1].name, "Second");
    assert!(worlds[0].world_id < worlds[1].world_id);
    assert_eq!(worlds[0].tick, "10");
    assert_eq!(worlds[0].revision, "1");
}

#[test]
fn empty_catalog_lists_no_worlds() {
    let catalog = FakeCatalog { worlds: vec![] };
    assert_eq!(
        list_worlds(&catalog).expect("an empty catalog is valid"),
        vec![]
    );
}

#[test]
fn list_worlds_rejects_a_corrupt_catalog_entry() {
    let mut worlds = vec![summary(WorldId::from_bytes([0xaa; 16]), "Broken", 7, 1)];
    worlds[0].tick = "07".to_string();
    let error = list_worlds(&FakeCatalog { worlds }).expect_err("a non-canonical tick is a bug");
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(error.message.contains("tick"), "{:?}", error.message);
    assert!(error.message.contains("07"), "{:?}", error.message);

    let mut worlds = vec![summary(WorldId::from_bytes([0xaa; 16]), "Broken", 7, 1)];
    worlds[0].world_id = worlds[0].world_id.to_uppercase();
    let error = list_worlds(&FakeCatalog { worlds }).expect_err("a non-canonical id is a bug");
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(error.message.contains("world_id"), "{:?}", error.message);
}

/// 归档里的一条事件：只有身份与键，载荷为空——投影从不读载荷。
fn archived(sequence: u32, tick: u64, kind_text: &str) -> ArchivedEvent {
    ArchivedEvent {
        sequence,
        kind: kind_text.to_string(),
        payload: Vec::new(),
        tick,
        identity: ArchivedIdentity {
            actor: EventActor::System(SystemId::new(1)),
            subject: entity(EntityKind::Being, 1),
            place: Some(entity(EntityKind::Location, 1)),
            // 投影从不读因果边：它只渲染 kind / actor / subject / place。
            caused_by: None,
        },
    }
}

/// 建一个临时归档并写入 events；返回的文件已经打开，可以直接递给投影。
fn archive(name: &str, events: &[ArchivedEvent]) -> ArchiveFile {
    let dir = std::env::temp_dir().join(format!(
        "app-api-projection-archive-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(world_store::archive::ARCHIVE_FILE);
    let mut file = ArchiveFile::open_or_create(&path, world()).expect("open archive");
    file.append(events).expect("append archive");
    file
}

/// 顺着游标把 event_feed 全部翻完，返回 (tick, sequence) 序列。
fn page_all_events(
    state: &WorldState,
    limit: u32,
    mut history: Option<&mut (dyn EventHistory + 'static)>,
) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = projection_query_with_history(
            state,
            &request("event_feed", cursor.as_deref(), Some(limit)),
            history.as_deref_mut(),
            "test",
        )
        .expect("event_feed page");
        for row in &page.rows {
            let ProjectionRow::Event(event) = row else {
                panic!("event_feed must only return event rows");
            };
            rows.push((event.tick.clone(), event.sequence.clone()));
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    rows
}

#[test]
fn event_feed_pages_past_the_live_log_into_the_archive() {
    // 归档里的行比活日志里最老的一条（tick 2490）还老；保留策略搬走的就是这种。
    let mut file = archive(
        "pages",
        &[
            archived(100, 100, "being.born"),
            archived(101, 200, "being.born"),
            archived(102, 300, "world.calendar"),
            archived(103, 400, "being.born"),
            archived(104, 500, "world.calendar"),
        ],
    );
    let state = fixture();

    // 没有归档时，翻到活日志尽头就到底了。
    let live_only = page_all_events(&state, 3, None);
    assert_eq!(
        live_only,
        vec![
            ("2500".to_string(), "3".to_string()),
            ("2500".to_string(), "2".to_string()),
            ("2500".to_string(), "0".to_string()),
            ("2490".to_string(), "1".to_string()),
        ],
        "the live log alone ends after four rows"
    );

    // 有归档时，同一条游标继续往更老的方向走，直到归档也没有了。
    let with_archive = page_all_events(&state, 3, Some(&mut file));
    assert_eq!(
        with_archive,
        vec![
            ("2500".to_string(), "3".to_string()),
            ("2500".to_string(), "2".to_string()),
            ("2500".to_string(), "0".to_string()),
            ("2490".to_string(), "1".to_string()),
            ("500".to_string(), "104".to_string()),
            ("400".to_string(), "103".to_string()),
            ("300".to_string(), "102".to_string()),
            ("200".to_string(), "101".to_string()),
            ("100".to_string(), "100".to_string()),
        ],
        "paging continues into the archive and stops when it is exhausted"
    );
}

#[test]
fn an_archived_row_renders_the_same_fields_as_a_live_one() {
    let mut file = archive("render", &[archived(100, 100, "being.born")]);
    let state = fixture();

    let page = projection_query_with_history(
        &state,
        &request("event_feed", None, Some(500)),
        Some(&mut file),
        "test",
    )
    .expect("one page");
    assert_eq!(page.rows.len(), 5, "four live rows plus the archived one");
    let ProjectionRow::Event(last) = page.rows.last().expect("at least the archived row") else {
        panic!("event rows only");
    };
    assert_eq!(last.tick, "100");
    assert_eq!(last.sequence, "100");
    assert_eq!(last.kind, "being.born");
    assert_eq!(
        last.summary, "being.born by system:1",
        "the summary is rebuilt from the archived actor, not stored as text"
    );
    assert_eq!(
        last.place_name.as_deref(),
        Some("River Camp"),
        "the place keeps the current name, like every other row"
    );
    assert_eq!(
        last.subject_id,
        entity(EntityKind::Being, 1).to_base32(),
        "the subject survives the round trip through the archive"
    );
}

/// 一个读不出来的归档：只用来证明错误会往上走，而不是变成「历史到此为止」。
struct BrokenArchive;

impl EventHistory for BrokenArchive {
    fn older_than(
        &mut self,
        _before: Option<(u64, u32)>,
        _limit: usize,
    ) -> Result<Vec<ArchivedEvent>, world_store::archive::ArchiveError> {
        Err(world_store::archive::ArchiveError::BadMagic)
    }
}

#[test]
fn a_broken_archive_is_an_error_not_an_early_end_of_history() {
    let state = fixture();
    let error = projection_query_with_history(
        &state,
        &request("event_feed", None, Some(500)),
        Some(&mut BrokenArchive),
        "test",
    )
    .expect_err("a broken archive must not look like the end of the feed");
    assert_eq!(error.code, ErrorCode::Internal);
    assert!(
        error.message.contains("archive cannot page history"),
        "the message must say what failed: {}",
        error.message
    );
}
