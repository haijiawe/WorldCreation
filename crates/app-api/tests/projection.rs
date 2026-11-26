//! Contract tests for the projection query (§5.3 of `JOB-0004-simulation-slice`).
//!
//! The fixture is a hand-built [`WorldState`]: every count, tick, id and name is chosen
//! here so an assertion failure points at one number, not at a generated world. The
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

/// The fixture tick; on the default clock this is year 1, day 104, 04:00.
const WORLD_TICK: u64 = 2_500;

/// The fixture revision, so a cursor from it can be made stale by bumping the state.
const WORLD_REVISION: u64 = 7;

/// The fixture world id: sixteen `0x42` bytes, so its hex text is easy to eyeball.
fn world() -> WorldId {
    WorldId::from_bytes([0x42; 16])
}

/// The fixture world id as wire text.
fn world_hex() -> String {
    world().to_hex()
}

/// Builds an entity id of `kind` with the given counter.
fn entity(kind: EntityKind, counter: u128) -> EntityId {
    EntityId::from_parts(kind, counter).expect("fixture entity ids are valid")
}

/// Builds a valid kind tag.
fn kind(text: &str) -> KindId {
    KindId::new(text).expect("fixture kind ids are valid")
}

/// Builds one committed event envelope.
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

/// The fixture narrative: four events pushed out of wire order on purpose.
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
        // cares about the event feed, so take the rest from `Default` rather than
        // enumerate fields it does not test.
        ..Narrative::default()
    }
}

/// The hand-built world the whole file asserts against.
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

    state
}

/// Builds a request against the fixture world.
fn request(view: &str, cursor: Option<&str>, limit: Option<u32>) -> ProjectionRequest {
    ProjectionRequest {
        world_id: world_hex(),
        view: view.to_string(),
        cursor: cursor.map(str::to_string),
        limit,
    }
}

/// The single overview row, with the "exactly one row" rule enforced here.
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

/// The being ids of a page, in page order.
fn being_ids(page: &ProjectionPage) -> Vec<String> {
    page.rows
        .iter()
        .map(|row| match row {
            ProjectionRow::Being(row) => row.being_id.clone(),
            other => panic!("expected a being row, got {other:?}"),
        })
        .collect()
}

/// The event rows of a page, in page order.
fn event_rows(page: &ProjectionPage) -> Vec<&app_api::EventRow> {
    page.rows
        .iter()
        .map(|row| match row {
            ProjectionRow::Event(row) => row,
            other => panic!("expected an event row, got {other:?}"),
        })
        .collect()
}

/// Walks a view page by page, returning every page in order.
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

/// Queries and asserts the request is rejected.
fn query_err(state: &WorldState, request: &ProjectionRequest) -> ApiError {
    projection_query(state, request).expect_err("the request must be rejected")
}

/// Asserts an `INVALID_ARGUMENT` whose message names `needle`.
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
    // view must clamp rather than reject: every client that does not special-case the
    // overview still gets its page.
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
//     full first page.
// ---------------------------------------------------------------------------

#[test]
fn stale_revision_invalidates_the_cursor() {
    let state = fixture();
    let first =
        projection_query(&state, &request("being_list", None, Some(2))).expect("first page");
    let cursor = first.next_cursor.clone().expect("more rows follow");

    // The world advanced after the cursor was issued.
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
    // empty error the client would have to re-request.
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

    // A BACKPRESSURE rejection between the two calls is a retryable refusal, not a
    // cursor invalidation: the client retries the very same cursor.
    let refused = ApiError::new(ErrorCode::Backpressure, "queue is full", "test");
    assert!(
        refused.code.is_retryable(),
        "BACKPRESSURE must stay retryable, otherwise a client cannot tell it from a stale cursor"
    );

    let second = projection_query(&state, &request("being_list", Some(&cursor), Some(2)))
        .expect("a BACKPRESSURE rejection must not invalidate the cursor");
    assert!(!second.reset, "only STALE_REVISION sets reset");
    assert_eq!(being_ids(&second).len(), 2);

    // Same cursor, same revision: still valid, and byte-for-byte deterministic.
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

    // The row payload is projected from the envelope, not from opaque payload bytes.
    let newest = event_rows(&page)[0];
    assert_eq!(newest.kind, "being.hunger.changed");
    assert_eq!(newest.subject_id, entity(EntityKind::Being, 4).to_base32());
    assert_eq!(newest.summary, "being.hunger.changed by system:2");
}

#[test]
fn event_feed_reports_the_place_the_envelope_recorded() {
    // JOB-0087: the place is written into the envelope at commit time and projected as-is.
    // The projection never guesses from the subject's current whereabouts.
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

    // A cursor minted for another world is rejected even when its view, revision and key
    // are otherwise valid.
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

    // Five names of 60 kB are ~300 kB of JSON: over the 256 KiB budget.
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

    // Nothing was truncated: a smaller page of the same view still fits and succeeds.
    let smaller = projection_query(&inflated, &request("being_list", None, Some(2)))
        .expect("two inflated rows fit the budget");
    assert_eq!(smaller.rows.len(), 2);
    assert!(!smaller.reset);

    // At the floor of the shrink ladder there is no smaller step to suggest.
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
    // Narrow counters stay numbers: only u64 fields move to strings.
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

    // An exhausted page still carries both nullable fields, as explicit nulls.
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

/// A catalog the tests control, standing in for the host's SQLite-backed one.
struct FakeCatalog {
    worlds: Vec<WorldSummary>,
}

impl WorldCatalog for FakeCatalog {
    fn worlds(&self) -> Vec<WorldSummary> {
        self.worlds.clone()
    }
}

/// Builds a catalog entry.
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
