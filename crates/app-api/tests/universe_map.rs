//! Integration tests for the §4.3 star-map read channel (`app_api::universe`).
//!
//! These tests go through the public entry point only, and they compare its answer
//! against a universe regenerated from `world-gen` — the same crate the reader
//! composes. That is deliberate: a test that mirrored the mapping code would keep
//! passing if the mapping drifted from the generator, which is exactly the bug worth
//! catching (a renamed `lod`, a rounded temperature, a `detail` that leaked).
//!
//! The default shape is 8 systems × 4 planets, so "the whole universe" fits in one
//! page at the §4.3 maximum `limit` of 64. The paging tests walk it with `limit: 3`
//! instead, so the cursor is exercised rather than skipped.

use app_api::universe::{DEFAULT_LIMIT, MAX_LIMIT, UniverseMapPage, UniverseMapRequest};
use app_api::{ErrorCode, universe_map, universe_map_with_correlation_id};
use serde_json::Value;
use world_gen::{PlanetLod, Universe, UniverseSeed};

/// One request with the flat defaults filled in.
fn request(seed: &str, cursor: Option<&str>, limit: Option<u32>) -> UniverseMapRequest {
    UniverseMapRequest {
        universe_seed: seed.to_string(),
        cursor: cursor.map(str::to_string),
        limit,
    }
}

fn page(seed: &str, cursor: Option<&str>, limit: Option<u32>) -> UniverseMapPage {
    universe_map(&request(seed, cursor, limit)).expect("the request should be accepted")
}

/// The universe the reader is expected to have described.
fn generated(seed: u64) -> Universe {
    Universe::generate_defaults(UniverseSeed::new(seed).expect("seed")).expect("universe")
}

fn encoded(page: &UniverseMapPage) -> Vec<u8> {
    serde_json::to_vec(page).expect("page encodes")
}

fn system_indexes(page: &UniverseMapPage) -> Vec<u32> {
    page.systems
        .iter()
        .map(|system| system.system_index)
        .collect()
}

// ---------------------------------------------------------------------------
// Shape of a page
// ---------------------------------------------------------------------------

#[test]
fn default_page_lists_every_system_in_order() {
    let page = page("1", None, None);
    let universe = generated(1);

    assert_eq!(page.universe_seed, "1");
    assert_eq!(
        system_indexes(&page),
        (0..universe.system_count() as u32).collect::<Vec<_>>(),
        "the default limit covers the whole default universe"
    );
    assert_eq!(page.totals.systems as usize, universe.system_count());
    assert_eq!(page.next_cursor, None, "nothing follows the last system");
}

#[test]
fn page_totals_count_the_whole_universe_not_the_page() {
    let whole = page("2", None, None);
    let first = page("2", None, Some(3));
    let universe = generated(2);

    assert_eq!(first.systems.len(), 3);
    assert_eq!(
        first.totals, whole.totals,
        "totals describe the universe, not the page"
    );
    assert_eq!(first.totals.systems as usize, universe.system_count());
    assert_eq!(first.totals.planets as usize, universe.planet_count());
    assert_eq!(
        first.totals.planets,
        first.totals.full + first.totals.reduced + first.totals.aggregate
    );
    assert_eq!(first.totals.full, 1, "§4.3: exactly one focused world");
    assert_eq!(
        first.totals.full as usize,
        universe.full_planet_count(),
        "the full-LOD count is the generator's own count"
    );
}

#[test]
fn default_limit_is_sixteen_systems() {
    assert_eq!(DEFAULT_LIMIT, 16);
    assert_eq!(MAX_LIMIT, 64);

    // The default universe is smaller than the default page, so asking for nothing
    // and asking for the maximum must agree.
    let implicit = page("3", None, None);
    let explicit = page("3", None, Some(DEFAULT_LIMIT));
    let largest = page("3", None, Some(MAX_LIMIT));

    assert_eq!(implicit.systems, explicit.systems);
    assert_eq!(implicit.systems, largest.systems);
    assert_eq!(implicit.next_cursor, None);
}

// ---------------------------------------------------------------------------
// Paging: neither duplicate nor skip
// ---------------------------------------------------------------------------

#[test]
fn paging_neither_duplicates_nor_skips_systems() {
    let whole = page("4", None, Some(MAX_LIMIT));
    let mut seen: Vec<u32> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;

    loop {
        let current = page("4", cursor.as_deref(), Some(3));
        pages += 1;
        assert!(
            current.systems.len() <= 3,
            "a page must never exceed the requested limit"
        );
        seen.extend(system_indexes(&current));

        match current.next_cursor {
            Some(next) => {
                assert!(pages < 100, "paging did not terminate");
                assert_ne!(Some(next.clone()), cursor, "the cursor must advance");
                cursor = Some(next);
            }
            None => break,
        }
    }

    assert_eq!(
        seen,
        (0..whole.totals.systems).collect::<Vec<_>>(),
        "every system appears exactly once, in order"
    );
    assert_eq!(pages, whole.totals.systems.div_ceil(3), "page count");
}

#[test]
fn last_page_has_no_cursor_even_when_it_is_exactly_full() {
    let universe = generated(5);
    let systems = universe.system_count() as u32;
    assert!(systems >= 2, "the default shape has several systems");

    // A page that ends exactly on the last system must not hand out a cursor: the
    // client would fetch an empty page and have to throw it away.
    let exact = page("5", None, Some(systems));
    assert_eq!(exact.systems.len() as u32, systems);
    assert_eq!(exact.next_cursor, None);

    // One system short: the page is full *and* more systems exist, so it must page on.
    let full_but_more = page("5", None, Some(systems - 1));
    assert_eq!(full_but_more.systems.len() as u32, systems - 1);
    assert_eq!(full_but_more.next_cursor.as_deref(), Some("s7"));
}

#[test]
fn cursor_from_the_previous_page_resumes_exactly_after_it() {
    let first = page("6", None, Some(3));
    let cursor = first.next_cursor.clone().expect("more systems follow");
    let second = page("6", Some(&cursor), Some(3));

    assert_eq!(
        system_indexes(&second),
        (3..6).collect::<Vec<_>>(),
        "the second page continues where the first stopped"
    );
    assert_eq!(second.universe_seed, first.universe_seed);
    assert_eq!(second.totals, first.totals);
}

// ---------------------------------------------------------------------------
// Determinism and identity
// ---------------------------------------------------------------------------

#[test]
fn same_seed_produces_identical_pages() {
    let left = encoded(&page("7", None, None));
    let right = encoded(&page("7", None, None));
    assert_eq!(left, right, "regenerating the same seed is deterministic");

    // …and the second call through the correlation-carrying entry point agrees too.
    let correlated =
        universe_map_with_correlation_id(&request("7", None, None), "test-7").expect("page");
    assert_eq!(left, encoded(&correlated));
}

#[test]
fn different_seeds_produce_different_stars() {
    let one = page("8", None, None);
    let other = page("9", None, None);

    let names = |page: &UniverseMapPage| -> Vec<String> {
        page.systems
            .iter()
            .map(|system| system.star.name.clone())
            .collect()
    };
    assert_ne!(
        names(&one),
        names(&other),
        "a different seed must not describe the same universe"
    );
    assert_eq!(one.totals.systems, other.totals.systems);
}

#[test]
fn universe_seed_is_echoed_as_a_decimal_string() {
    let largest = page("18446744073709551615", None, None);
    assert_eq!(largest.universe_seed, "18446744073709551615");

    let small = page("42", None, None);
    assert_eq!(small.universe_seed, "42");

    // Every u64 on the wire is text, including the per-system world seed.
    for system in &largest.systems {
        assert!(
            system.world_seed.chars().all(|c| c.is_ascii_digit()),
            "world_seed must be decimal text, got {:?}",
            system.world_seed
        );
        assert!(system.world_seed.parse::<u64>().is_ok());
    }
}

// ---------------------------------------------------------------------------
// Rows mirror the generator, and carry no world content
// ---------------------------------------------------------------------------

#[test]
fn planet_rows_mirror_the_generator_record_field_by_field() {
    let universe = generated(11);
    let page = page("11", None, Some(MAX_LIMIT));

    assert_eq!(page.systems.len(), universe.systems.len());
    for (row, record_system) in page.systems.iter().zip(&universe.systems) {
        assert_eq!(row.system_index, record_system.index);
        assert_eq!(row.world_seed, record_system.world_seed.get().to_string());
        assert_eq!(row.star.name, record_system.star.name);
        assert_eq!(
            row.star.spectral_class,
            record_system.star.spectral_class.as_str()
        );
        assert_eq!(
            row.star.luminosity_milli,
            record_system.star.luminosity_milli
        );
        assert_eq!(row.star.age_gyr_milli, record_system.star.age_gyr_milli);
        assert_eq!(row.planets.len(), record_system.planets.len());

        for (planet, record) in row.planets.iter().zip(&record_system.planets) {
            assert_eq!(planet.planet_id, record.id.to_string());
            assert_eq!(planet.name, record.name);
            assert_eq!(planet.orbit_index, record.orbit_index);
            assert_eq!(planet.lod, record.lod.as_str());
            assert_eq!(planet.kind, record.kind.as_str());
            assert_eq!(
                planet.mean_temperature_milli_c,
                record.mean_temperature_c.raw(),
                "the row carries the stored Q20 value"
            );
            assert_eq!(planet.mass_earth_milli, record.mass_earth_milli);
            assert_eq!(planet.has_life, record.has_life);
        }
    }
}

#[test]
fn mean_temperature_is_the_fixed_point_raw_value_not_a_float() {
    let universe = generated(12);
    let page = page("12", None, Some(MAX_LIMIT));
    let json: Value = serde_json::from_slice(&encoded(&page)).expect("page is JSON");

    // One planet whose stored value has a fractional degree: only a raw Q20 copy can
    // reproduce it, a "degrees Celsius" number or a rounded integer cannot.
    const UNITS_PER_UNIT: i64 = 1_048_576;
    let mut fractional: Option<(usize, usize, i64)> = None;
    for (system_position, record_system) in universe.systems.iter().enumerate() {
        for (planet_position, record) in record_system.planets.iter().enumerate() {
            let raw = record.mean_temperature_c.raw();
            if raw.rem_euclid(UNITS_PER_UNIT) != 0 {
                fractional = Some((system_position, planet_position, raw));
                break;
            }
        }
        if fractional.is_some() {
            break;
        }
    }
    let (system_position, planet_position, raw) =
        fractional.expect("the fixture must contain a temperature that is not a whole degree");

    let row = &page.systems[system_position].planets[planet_position];
    assert_eq!(row.mean_temperature_milli_c, raw, "bit for bit");

    // A whole-degree conversion would have thrown the fraction away.
    assert_ne!(
        row.mean_temperature_milli_c,
        raw.div_euclid(UNITS_PER_UNIT) * UNITS_PER_UNIT,
        "the row must not be rounded to whole degrees"
    );

    // …and the wire value is that same integer, not a re-scaled number or a string.
    let wire =
        json["systems"][system_position]["planets"][planet_position]["mean_temperature_milli_c"]
            .as_i64()
            .expect("mean_temperature_milli_c is a JSON integer");
    assert_eq!(wire, raw);
}

#[test]
fn planet_rows_carry_no_world_content() {
    let page = page("13", None, Some(MAX_LIMIT));
    let json: Value = serde_json::from_slice(&encoded(&page)).expect("page is JSON");
    let text = String::from_utf8(encoded(&page)).expect("page is UTF-8 JSON");

    // The field set is the contract's, exactly: no `detail`, no extra layer.
    let expected = [
        "has_life",
        "kind",
        "lod",
        "mass_earth_milli",
        "mean_temperature_milli_c",
        "name",
        "orbit_index",
        "planet_id",
    ];
    let mut seen_planets = 0;
    for system in json["systems"].as_array().expect("systems is an array") {
        let planets = system["planets"].as_array().expect("planets is an array");
        assert!(!planets.is_empty(), "the default shape has planets");
        for planet in planets {
            let mut keys: Vec<&str> = planet
                .as_object()
                .expect("a planet row is an object")
                .keys()
                .map(String::as_str)
                .collect();
            keys.sort_unstable();
            assert_eq!(keys, expected, "a planet row must not grow a detail field");
            seen_planets += 1;
        }
    }
    assert!(seen_planets > 0);

    // No world-layer payload anywhere in the encoded page.
    for forbidden in [
        "detail",
        "meta_physics",
        "geology",
        "climate",
        "biosphere",
        "civilization",
    ] {
        assert!(
            !text.contains(forbidden),
            "the star map must not carry {forbidden:?} (a planet row is a summary)"
        );
    }
}

#[test]
fn page_encoding_stays_under_the_payload_budget() {
    // §4.3: a page at the maximum limit must encode to strictly less than 256 KiB.
    const BUDGET: usize = 256 * 1024;

    for seed in ["1", "18446744073709551615"] {
        let page = page(seed, None, Some(MAX_LIMIT));
        let bytes = encoded(&page).len();
        assert!(
            bytes < BUDGET,
            "seed {seed} encodes to {bytes} bytes, over the {BUDGET} byte budget"
        );
        // The default shape is small; if this grows by an order of magnitude, the map
        // is carrying something it should not (the budget alone would not notice).
        assert!(
            bytes < 64 * 1024,
            "seed {seed} encodes to {bytes} bytes, which is far above the map's size"
        );
    }
}

#[test]
fn truncated_planets_is_zero_because_nothing_is_dropped() {
    // §4.3 allows dropping planet rows, but this channel reports instead (see the
    // module docs), so the honest count is always zero while every row is present.
    let universe = generated(14);
    let page = page("14", None, Some(MAX_LIMIT));
    let listed: usize = page.systems.iter().map(|s| s.planets.len()).sum();

    assert_eq!(page.truncated_planets, 0);
    assert_eq!(
        listed,
        universe.planet_count(),
        "every planet of every listed system is present"
    );
}

#[test]
fn lod_kind_and_spectral_strings_stay_within_the_contract_sets() {
    let page = page("15", None, Some(MAX_LIMIT));

    for system in &page.systems {
        assert!(
            ["O", "B", "A", "F", "G", "K", "M"].contains(&system.star.spectral_class.as_str()),
            "unexpected spectral class {:?}",
            system.star.spectral_class
        );
        for planet in &system.planets {
            assert!(
                ["full", "reduced", "aggregate"].contains(&planet.lod.as_str()),
                "unexpected lod {:?}",
                planet.lod
            );
            assert!(
                ["rocky", "gas_giant", "ice", "ocean", "barren"].contains(&planet.kind.as_str()),
                "unexpected kind {:?}",
                planet.kind
            );
            if planet.lod == PlanetLod::Aggregate.as_str() {
                assert!(!planet.has_life, "aggregate planets cannot know about life");
            }
        }
    }
}

#[test]
fn versions_match_the_world_the_map_was_generated_with() {
    let universe = generated(16);
    let page = page("16", None, Some(MAX_LIMIT));
    let focused = universe.focus_planet().expect("one focused world");
    let detail = focused
        .detail()
        .expect("the focused world carries a detail");

    assert_eq!(page.generator_version, detail.generator_version.get());
    assert_eq!(page.dataset_version, detail.dataset_version.get());
    assert_eq!(
        page.generator_version,
        world_gen::CURRENT_GENERATOR_VERSION.get(),
        "the map names the version this build implements"
    );
}

// ---------------------------------------------------------------------------
// Refusals (§4.3: INVALID_ARGUMENT, with details, never a silent default)
// ---------------------------------------------------------------------------

#[test]
fn invalid_seeds_are_invalid_argument_with_details() {
    for seed in [
        "",
        "0",
        "00",
        " 1",
        "1 ",
        "+1",
        "-1",
        "01",
        "1e3",
        "abc",
        "0x10",
        "18446744073709551616",
    ] {
        let error = universe_map(&request(seed, None, None)).expect_err(seed);
        assert_eq!(error.code, ErrorCode::InvalidArgument, "seed {seed:?}");
        assert!(!error.message.is_empty());
        let details = error.details.expect("details");
        assert_eq!(details["field"], "universe_seed", "seed {seed:?}");
    }
}

#[test]
fn limits_of_zero_and_above_the_maximum_are_invalid_argument() {
    for limit in [0u32, MAX_LIMIT + 1, 1000] {
        let error = universe_map(&request("1", None, Some(limit))).expect_err("limit");
        assert_eq!(error.code, ErrorCode::InvalidArgument, "limit {limit}");
        assert_eq!(error.details.expect("details")["field"], "limit");
    }
}

#[test]
fn invalid_cursors_are_invalid_argument() {
    let systems = generated(17).system_count() as u32;

    let cases: Vec<String> = vec![
        String::new(),
        "s".to_string(),
        "1".to_string(),
        "S1".to_string(),
        "s01".to_string(),
        "s+1".to_string(),
        "s-1".to_string(),
        "s 1".to_string(),
        "p1".to_string(),
        "s0".to_string(),
        format!("s{systems}"),
        format!("s{}", systems + 10),
    ];

    for cursor in &cases {
        let error = universe_map(&request("17", Some(cursor), None)).expect_err(cursor);
        assert_eq!(error.code, ErrorCode::InvalidArgument, "cursor {cursor:?}");
        assert_eq!(error.details.expect("details")["field"], "cursor");
    }
}

#[test]
fn correlation_id_is_stamped_on_every_error() {
    let error = universe_map_with_correlation_id(&request("0", None, None), "studio-deadbeef-1")
        .expect_err("zero is refused");
    assert_eq!(error.correlation_id, "studio-deadbeef-1");
    assert_eq!(error.code, ErrorCode::InvalidArgument);

    let unbound = universe_map(&request("0", None, None)).expect_err("zero is refused");
    assert_eq!(unbound.correlation_id, "universe_map");
}

#[test]
fn a_refused_request_reports_only_the_first_defect() {
    // Seed first, then limit, then cursor: one request can be wrong three ways and
    // the answer must be stable, or a client cannot learn from it.
    let error = universe_map(&UniverseMapRequest {
        universe_seed: "0".to_string(),
        cursor: Some("nonsense".to_string()),
        limit: Some(0),
    })
    .expect_err("refused");
    assert_eq!(error.details.expect("details")["field"], "universe_seed");

    let error = universe_map(&UniverseMapRequest {
        universe_seed: "1".to_string(),
        cursor: Some("nonsense".to_string()),
        limit: Some(0),
    })
    .expect_err("refused");
    assert_eq!(error.details.expect("details")["field"], "limit");

    let error = universe_map(&UniverseMapRequest {
        universe_seed: "1".to_string(),
        cursor: Some("nonsense".to_string()),
        limit: Some(1),
    })
    .expect_err("refused");
    assert_eq!(error.details.expect("details")["field"], "cursor");
}
