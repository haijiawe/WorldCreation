//! CAP-015: the planet LOD tiers, from the outside.
//!
//! The rule under test is the contract's: a generation carries **at most one**
//! [`PlanetLod::Full`] planet, that planet really carries its [`WorldOutput`], and
//! the other two tiers never do. Everything else here is the consequence of that
//! invariant being visible in the data instead of being a convention in the map UI.
//!
//! [`WorldOutput`]: world_gen::WorldOutput

mod common;

use common::encode;
use world_gen::PlanetRecord;
use world_gen::config::Archetype;
use world_gen::planet::{PlanetClass, PlanetLod, to_milli_u32};
use world_gen::universe::{MAX_PLANETS_PER_SYSTEM, Universe, UniverseSeed, UniverseShape, lod_for};

/// A 4 × 4 universe: systems 0..3 covered, so all three tiers appear.
fn universe(seed_raw: u64) -> Universe {
    Universe::generate(
        UniverseSeed::new(seed_raw).expect("test seeds are non-zero"),
        Archetype::RealisticEarth,
        UniverseShape::new(4, 4).expect("4x4 is inside the contract bounds"),
    )
    .expect("a legal shape generates")
}

/// Every planet in `universe`, in system then orbit order.
fn planets(universe: &Universe) -> Vec<&PlanetRecord> {
    universe
        .systems
        .iter()
        .flat_map(|system| system.planets.iter())
        .collect()
}

/// Exactly one planet per generation is `Full`, and it is the focused one.
#[test]
fn exactly_one_planet_is_full() {
    let universe = universe(7);

    assert_eq!(universe.full_planet_count(), 1);
    let focus = universe.focus_planet().expect("the focus exists");
    assert_eq!(focus.lod, PlanetLod::Full);

    let full: Vec<&PlanetRecord> = planets(&universe)
        .into_iter()
        .filter(|planet| planet.lod == PlanetLod::Full)
        .collect();
    assert_eq!(full.len(), 1);
    assert_eq!(full[0].id, focus.id);
}

/// `detail.is_some()` iff `lod == Full`, for every planet in a real universe.
///
/// This is the invariant the map view is allowed to rely on.
#[test]
fn only_the_full_planet_carries_a_detail() {
    let universe = universe(7);
    let mut full = 0;
    let mut bare = 0;

    for planet in planets(&universe) {
        assert!(
            planet.lod_is_consistent(),
            "planet {} has lod {:?} but detail.is_some() = {}",
            planet.id,
            planet.lod,
            planet.detail.is_some()
        );
        if planet.lod == PlanetLod::Full {
            full += 1;
            assert!(planet.detail().is_some());
            assert!(planet.detail.is_some());
        } else {
            bare += 1;
            assert!(
                planet.detail().is_none(),
                "planet {} is {:?} yet carries a detail",
                planet.id,
                planet.lod
            );
        }
    }

    assert_eq!(full, 1);
    assert_eq!(bare, universe.planet_count() - 1);
}

/// A `Full` planet's summary fields are projections of the world it carries, so the
/// two views cannot disagree.
#[test]
fn full_planet_summary_matches_its_detail() {
    let universe = universe(7);
    let focus = universe.focus_planet().expect("the focus exists");
    let detail = focus.detail().expect("a full planet carries its world");
    let planet = detail.primary_planet().expect("L1 always has a planet");

    assert_eq!(focus.kind, PlanetClass::from_celestial(planet.kind));
    assert_eq!(focus.mean_temperature_c, planet.mean_temperature_c);
    assert_eq!(focus.mass_earth_milli, to_milli_u32(planet.mass_earth));
    assert_eq!(focus.has_life, planet.life_exists);
    assert_eq!(detail.seed, universe.systems[0].world_seed);
}

/// `Aggregate` planets never claim to know whether there is life: the generator has
/// not looked, so the record says so.
#[test]
fn aggregate_planets_never_claim_life() {
    let universe = universe(7);
    let mut aggregates = 0;

    for planet in planets(&universe) {
        if planet.lod == PlanetLod::Aggregate {
            aggregates += 1;
            assert!(
                !planet.has_life,
                "aggregate planet {} claims life it never computed",
                planet.id
            );
        }
    }

    assert!(
        aggregates > 0,
        "the 4x4 universe must reach the aggregate tier"
    );
}

/// The tier follows the focus distance rule, and the public `lod_for` agrees with
/// what was actually stored.
#[test]
fn lod_follows_distance_from_the_focus() {
    let universe = universe(7);

    for system in &universe.systems {
        for planet in &system.planets {
            assert_eq!(
                planet.lod,
                lod_for(system.index, planet.orbit_index),
                "planet ({}, {}) is stored at the wrong tier",
                system.index,
                planet.orbit_index
            );

            let expected = if system.index == 0 && planet.orbit_index == 0 {
                PlanetLod::Full
            } else if system.index < 3 {
                PlanetLod::Reduced
            } else {
                PlanetLod::Aggregate
            };
            assert_eq!(planet.lod, expected);
        }
    }
}

/// `Reduced` planets stay inside their kind's mass window — a summary may be coarse,
/// but it cannot be self-contradictory.
#[test]
fn reduced_planets_stay_inside_their_kind_mass_window() {
    let universe = universe(7);
    let mut reduced = 0;

    for planet in planets(&universe) {
        if planet.lod == PlanetLod::Reduced {
            reduced += 1;
            let low = planet.kind.min_mass_milli();
            let high = planet.kind.max_mass_milli();
            assert!(
                (low..=high).contains(&planet.mass_earth_milli),
                "planet {} is {:?} ({}..={}) but masses {}{}",
                planet.id,
                planet.kind,
                low,
                high,
                planet.mass_earth_milli,
                " thousandths of an Earth mass"
            );
        }
    }

    assert!(reduced > 0, "the 4x4 universe must reach the reduced tier");
}

/// Orbit indices are exactly `0..n`, in order, in every system.
#[test]
fn orbit_indices_are_contiguous_from_zero() {
    let universe = universe(7);

    for system in &universe.systems {
        assert_eq!(system.planets.len(), 4);
        for (position, planet) in system.planets.iter().enumerate() {
            assert_eq!(
                usize::from(planet.orbit_index),
                position,
                "system {} has a gap or a swap at position {position}",
                system.index
            );
        }
    }
}

/// Tiers serialise by name, so a stored universe stays readable across versions.
#[test]
fn lod_tiers_serialise_as_snake_case() {
    assert_eq!(
        serde_json::to_string(&PlanetLod::Full).expect("unit enums serialise"),
        "\"full\""
    );
    assert_eq!(
        serde_json::to_string(&PlanetLod::Reduced).expect("unit enums serialise"),
        "\"reduced\""
    );
    assert_eq!(
        serde_json::to_string(&PlanetLod::Aggregate).expect("unit enums serialise"),
        "\"aggregate\""
    );
    assert_eq!(PlanetLod::ALL.len(), 3);
}

/// A shape with zero planets per system is legal: no focus, no full planet, no
/// records — but the stars still exist.
#[test]
fn zero_planets_per_system_is_legal_and_has_no_focus() {
    let universe = Universe::generate(
        UniverseSeed::new(7).expect("non-zero"),
        Archetype::RealisticEarth,
        UniverseShape::new(3, 0).expect("zero planets is legal"),
    )
    .expect("generates");

    assert_eq!(universe.system_count(), 3);
    assert_eq!(universe.planet_count(), 0);
    assert_eq!(universe.full_planet_count(), 0);
    assert!(universe.focus_planet().is_none());
    universe
        .validate()
        .expect("an empty universe is still valid");
    assert!(
        universe
            .systems
            .iter()
            .all(|system| !system.star.name.is_empty())
    );
}

/// The planet count is exactly what the shape asked for.
#[test]
fn planet_count_matches_the_shape() {
    for planets_per_system in [0_u8, 1, 4, MAX_PLANETS_PER_SYSTEM] {
        let universe = Universe::generate(
            UniverseSeed::new(7).expect("non-zero"),
            Archetype::RealisticEarth,
            UniverseShape::new(2, planets_per_system).expect("legal"),
        )
        .expect("generates");
        assert_eq!(
            universe.planet_count(),
            2 * usize::from(planets_per_system),
            "2 systems x {planets_per_system} planets"
        );
    }
}

/// A universe with one system still has a focused planet, and the other planets in
/// that system are `Reduced` — the focus rule is coordinate based, not "system 0".
#[test]
fn a_single_system_universe_focuses_its_inner_planet() {
    let universe = Universe::generate(
        UniverseSeed::new(7).expect("non-zero"),
        Archetype::RealisticEarth,
        UniverseShape::new(1, 4).expect("legal"),
    )
    .expect("generates");

    let system = &universe.systems[0];
    assert_eq!(system.planets[0].lod, PlanetLod::Full);
    for planet in &system.planets[1..] {
        assert_eq!(planet.lod, PlanetLod::Reduced);
    }
    assert_eq!(universe.full_planet_count(), 1);
}

/// Two generations of the same seed produce the same tiers and the same bytes, even
/// for the parts that are only summaries.
#[test]
fn lod_assignment_is_deterministic() {
    let first = universe(7);
    let second = universe(7);

    let first_tiers: Vec<PlanetLod> = planets(&first)
        .into_iter()
        .map(|planet| planet.lod)
        .collect();
    let second_tiers: Vec<PlanetLod> = planets(&second)
        .into_iter()
        .map(|planet| planet.lod)
        .collect();

    assert_eq!(first_tiers, second_tiers);
    assert_eq!(encode(&first), encode(&second));
}
