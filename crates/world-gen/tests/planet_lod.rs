//! CAP-015：从外部看行星 LOD 层级。
//!
//! The rule under test is the contract's: a generation carries **at most one**
//! [`PlanetLod::Full`] 行星，那颗行星确实携带它的 [`WorldOutput`]，而
//! 另外两个层级从不如此。此处的其他一切，都是那条
//! 不变量在数据中可见、而非地图 UI 里的一种约定，所带来的结果。
//!
//! [`WorldOutput`]: world_gen::WorldOutput

mod common;

use common::encode;
use world_gen::PlanetRecord;
use world_gen::config::Archetype;
use world_gen::planet::{PlanetClass, PlanetLod, to_milli_u32};
use world_gen::universe::{MAX_PLANETS_PER_SYSTEM, Universe, UniverseSeed, UniverseShape, lod_for};

/// 一个 4 × 4 的宇宙：覆盖系统 0..3，因此三个层级都会出现。
fn universe(seed_raw: u64) -> Universe {
    Universe::generate(
        UniverseSeed::new(seed_raw).expect("test seeds are non-zero"),
        Archetype::RealisticEarth,
        UniverseShape::new(4, 4).expect("4x4 is inside the contract bounds"),
    )
    .expect("a legal shape generates")
}

/// `universe` 中的每颗行星，按系统、再按轨道顺序。
fn planets(universe: &Universe) -> Vec<&PlanetRecord> {
    universe
        .systems
        .iter()
        .flat_map(|system| system.planets.iter())
        .collect()
}

/// 每次 generation 恰好有一颗行星是 `Full`，且就是焦点那颗。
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
/// 这就是地图视图可以依赖的不变量。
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

/// `Full` 行星的摘要字段是它所携带世界的投影，因此这
/// 两个视图不可能互相矛盾。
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

/// `Aggregate` 行星从不声称知道是否有生命：生成器并
/// 没有去看，因此记录如实说明。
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

/// 层级遵循焦点距离规则，而公开的 `lod_for` 与实际存储的
/// 内容一致。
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

/// `Reduced` 行星保持在其类型质量窗口内——摘要可以粗糙，
/// 但不能自相矛盾。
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

/// 在每个系统中，轨道索引恰好是 `0..n`，且有序。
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

/// 各层级按名称序列化，因此存储的宇宙跨版本时仍可读。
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

/// 每系统零颗行星的形态是合法的：没有焦点、没有 full 行星、没有
/// 记录——但恒星依然存在。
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

/// 行星数量正是该形态所要求的。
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

/// 只有一个系统的宇宙仍然有一颗焦点行星，而该系统中
/// 的其他行星是 `Reduced`——焦点规则基于坐标，而不是“系统 0”。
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

/// 同一个 seed 的两次 generation 产生相同的层级和相同的字节，即使
/// 对只是摘要的那些部分也是如此。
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
