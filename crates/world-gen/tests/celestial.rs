//! L1 天体层：pinned 金值、确定性与物理不变量。
//!
//! pinned 用例用 FNV-1a 摘要比对整份 `postcard` 编码（2 KiB 的十六进制串放进断言里没法读），
//! 另加若干标量，这样失败时能说清**哪里**变了。
//!
//! # R2 重钉说明（`jobs/r2-seed-chain`）
//!
//! 种子链接线之后，L1 的系统级流改由 S3 恒星种子开、每颗行星的流改由 S4 行星种子开，不再是
//! 根种子。这些数值全部换了一批，是**这一步设计意图的结果**，不是修测试去迁就实现：
//! 同一根种子下，七层从「共用根种子」变成「各用各的层种子」，内容必然不同。

mod common;

use common::{assert_close, encode, fnv1a64, recipe};
use world_gen::config::Archetype;
use world_gen::layers::celestial::{CelestialSystem, PlanetKind, StarClass};
use world_gen::layers::meta::MetaPhysics;

/// Every archetype whose preset sets `requires_habitable_planet`.
const HABITABLE_ARCHETYPES: [Archetype; 6] = [
    Archetype::RealisticEarth,
    Archetype::HighFantasy,
    Archetype::LowFantasy,
    Archetype::ScienceFiction,
    Archetype::OceanWorld,
    Archetype::JungleWorld,
];

fn system(archetype: Archetype, raw_seed: u64) -> CelestialSystem {
    let resolved = recipe(archetype, raw_seed);
    let meta = MetaPhysics::build(&resolved).expect("L0 never fails");
    CelestialSystem::build(&resolved, &meta).expect("L1 never fails on valid input")
}

#[test]
fn realistic_earth_system_is_pinned() {
    let system = system(Archetype::RealisticEarth, 7);

    // G 型恒星：`E[mass] = 1.0` 收窄到 `0.9 + u * 0.2`。
    assert_eq!(system.star.class, StarClass::G);
    assert_close(system.star.mass.to_f64(), 0.919_752_120_971_679_7);
    assert_close(system.star.radius.to_f64(), 0.935_269_355_773_925_8);
    assert_close(system.star.temperature_k.to_f64(), 5_562.414_271_354_675);
    assert_close(system.star.luminosity.to_f64(), 0.201_470_375_061_035_16);
    assert_close(system.star.age_gyr.to_f64(), 1.979_940_414_428_711);
    assert_eq!(system.star.name, "辰枢");
    assert_eq!(system.star.spectral_type, "G5V");
    assert!(!system.star.flares);

    assert_close(
        system.habitable_zone.inner_au.to_f64(),
        0.427_966_117_858_886_7,
    );
    assert_close(
        system.habitable_zone.outer_au.to_f64(),
        0.616_549_491_882_324_2,
    );
    let belt = system
        .asteroid_belt
        .as_ref()
        .expect("换种子之后 seed 7 会抽到小行星带");
    assert_close(belt.inner_au.to_f64(), 2.184_570_312_5);
    assert_close(belt.outer_au.to_f64(), 3.018_111_228_942_871);
    assert_close(belt.density.to_f64(), 0.531_811_714_172_363_3);

    assert_eq!(system.planet_count(), 6);
    assert_eq!(system.primary_planet_index, 2);
    assert_eq!(system.planets[0].name, "辰枢-I");
    assert_eq!(system.planets[3].name, "辰枢-IV");

    let primary = system
        .primary_planet()
        .expect("a system always has a primary");
    assert_eq!(primary.kind, PlanetKind::Terrestrial);
    assert!(primary.habitable);
    assert!(
        !primary.life_exists,
        "L1 cannot know; the pipeline back-fills it"
    );

    // 整份系统的逐字节金值。
    //
    // 历史：`Fixed` 从 `f64` 换成 Q20 `i64` 时重钉过一次（JOB-0004 审计发现），当时是
    // 2119 字节 / 0xafac30ab30f59c6d。`postcard` 把 `i64` 编码成 varint，所以精确整数大约
    // 只有恒 8 字节浮点的一半——快照预算是赚的，不是亏的。R2 种子链接线是第二次重钉。
    let bytes = encode(&system);
    assert_eq!(bytes.len(), 834, "L1 系统的编码长度变了");
    assert_eq!(
        fnv1a64(&bytes),
        0x3b10_31ca_9ecd_a35c,
        "L1 系统的编码变了；已存的世界会解码成不同的值"
    );
}

#[test]
fn high_fantasy_system_is_pinned() {
    let system = system(Archetype::HighFantasy, 42);

    assert_eq!(system.star.class, StarClass::K);
    assert_close(system.star.mass.to_f64(), 0.659_002_304_077_148_4);
    assert_eq!(system.star.name, "苍阴");
    assert_eq!(system.star.spectral_type, "K4V");
    assert_eq!(system.planet_count(), 4);
    assert_eq!(system.primary_planet_index, 1);
    let belt = system
        .asteroid_belt
        .as_ref()
        .expect("seed 42 抽到了小行星带");
    assert_close(belt.inner_au.to_f64(), 2.042_855_262_756_347_7);
    assert_close(belt.outer_au.to_f64(), 3.251_957_893_371_582);
    assert_close(belt.density.to_f64(), 0.192_620_277_404_785_16);

    // `Fixed` 换线上格式时重钉过一次，当时是 773 字节 / 0xdf49931f09fe8b1d；
    // R2 种子链接线是第二次重钉。
    let bytes = encode(&system);
    assert_eq!(bytes.len(), 638);
    assert_eq!(fnv1a64(&bytes), 0xede8_ce1c_69dc_61c0);
}

#[test]
fn same_seed_twice_encodes_to_the_same_bytes() {
    for archetype in Archetype::ALL {
        let first = system(archetype, 31);
        let second = system(archetype, 31);
        assert_eq!(first, second, "{archetype} is deterministic");
        assert_eq!(encode(&first), encode(&second));
    }
}

#[test]
fn different_seeds_produce_different_systems() {
    let mut digests = Vec::new();
    for raw_seed in [1u64, 2, 3, 7, 42, 99, 1234, 999_999] {
        digests.push(fnv1a64(&encode(&system(
            Archetype::RealisticEarth,
            raw_seed,
        ))));
    }
    digests.sort_unstable();
    digests.dedup();
    assert_eq!(digests.len(), 8, "each seed produced a distinct system");
}

#[test]
fn planet_count_stays_within_the_frozen_bounds() {
    for archetype in Archetype::ALL {
        for raw_seed in 1u64..=24 {
            let system = system(archetype, raw_seed);
            let count = system.planet_count();
            assert!(
                (3..=9).contains(&count),
                "{archetype} seed {raw_seed}: {count} planets is outside 3..=9"
            );
            assert_eq!(system.planets.len(), count);
            assert!(
                usize::from(system.primary_planet_index) < count,
                "the primary index points at a planet that exists"
            );
        }
    }
}

#[test]
fn coverage_sums_never_exceed_the_planet_surface() {
    for archetype in Archetype::ALL {
        for raw_seed in 1u64..=16 {
            let system = system(archetype, raw_seed);
            for planet in &system.planets {
                let water = planet.water_coverage.to_f64();
                let land = planet.land_coverage.to_f64();
                let ice = planet.ice_coverage.to_f64();

                assert!((0.0..=1.0).contains(&water), "water {water}");
                assert!((0.0..=1.0).contains(&land), "land {land}");
                assert!((0.0..=1.0).contains(&ice), "ice {ice}");
                assert!(
                    water + land + ice <= 1.0 + 1e-6,
                    "{} seed {raw_seed} {}: water {water} + land {land} + ice {ice} > 1",
                    archetype,
                    planet.name
                );
            }
        }
    }
}

#[test]
fn derived_planet_values_are_self_consistent() {
    for archetype in Archetype::ALL {
        for raw_seed in 1u64..=8 {
            let system = system(archetype, raw_seed);
            for planet in &system.planets {
                let au = planet.semi_major_axis_au.to_f64();
                let radius = planet.radius_earth.to_f64();
                let gravity = planet.gravity_g.to_f64();

                assert!(au > 0.0, "{} has no orbit", planet.name);
                assert!(radius > 0.0, "{} has no radius", planet.name);
                assert!(gravity > 0.0, "{} has no gravity", planet.name);
                assert!(
                    planet.escape_velocity_kms.to_f64() > 0.0,
                    "{} cannot escape",
                    planet.name
                );
                assert!(
                    planet.surface_pressure_atm.to_f64() >= 0.0,
                    "{} has negative pressure",
                    planet.name
                );
                assert!(
                    planet.mass_earth.to_f64() > 0.0,
                    "{} has no mass",
                    planet.name
                );
                assert!(
                    planet.temperature_range_c.to_f64() > 0.0,
                    "{} has no temperature range",
                    planet.name
                );

                // Kepler: `orbital_period = au^1.5 * 365.25`. The period was computed from the
                // unquantised AU and the AU then rounded to Q20, so compare with enough
                // slack for that boundary effect and not more.
                let expected_period = au.powf(1.5) * 365.25;
                let period = planet.orbital_period_days.to_f64();
                assert!(
                    (period - expected_period).abs() <= expected_period * 1e-4,
                    "{}: period {period} does not match kepler {expected_period}",
                    planet.name
                );

                // An atmosphere is either absent or normalised.
                let composition = &planet.atmosphere.composition;
                if composition.is_empty() {
                    assert_eq!(
                        planet.surface_pressure_atm.to_f64(),
                        0.0,
                        "{} has pressure without an atmosphere",
                        planet.name
                    );
                } else {
                    let total: f64 = composition
                        .iter()
                        .map(|share| share.fraction.to_f64())
                        .sum();
                    assert!(
                        (total - 1.0).abs() < 1e-3,
                        "{} atmosphere sums to {total}",
                        planet.name
                    );
                }

                // Only rocky bodies carry moons, and giants are hydrogen-dominated.
                if planet.kind.is_giant() {
                    assert!(
                        planet.moons.is_empty(),
                        "{} is a giant with moons",
                        planet.name
                    );
                    let hydrogen = composition
                        .iter()
                        .find(|share| share.gas.as_str() == "h2")
                        .map(|share| share.fraction.to_f64())
                        .unwrap_or(0.0);
                    assert!(hydrogen > 0.5, "{} is not hydrogen-dominated", planet.name);
                }

                assert!(
                    !planet.life_exists,
                    "{} claims life before the L4 back-fill",
                    planet.name
                );
            }
        }
    }
}

#[test]
fn habitable_archetypes_always_land_a_habitable_primary_planet() {
    for archetype in HABITABLE_ARCHETYPES {
        for raw_seed in 1u64..=32 {
            let system = system(archetype, raw_seed);
            let primary = system
                .primary_planet()
                .unwrap_or_else(|| panic!("{archetype} seed {raw_seed}: no primary planet"));

            assert!(
                primary.habitable,
                "{archetype} seed {raw_seed}: primary {} is not habitable",
                primary.name
            );
            assert!(!primary.kind.is_giant());
            assert!(system.has_habitable_planet());
            let pressure = primary.surface_pressure_atm.to_f64();
            let mean = primary.mean_temperature_c.to_f64();
            assert!(
                (0.3..=5.0).contains(&pressure),
                "{archetype} seed {raw_seed}: pressure {pressure}"
            );
            assert!(
                (-20.0..=50.0).contains(&mean),
                "{archetype} seed {raw_seed}: mean temperature {mean}"
            );
        }
    }
}

#[test]
fn tidal_locking_removes_axial_tilt() {
    for archetype in Archetype::ALL {
        for raw_seed in 1u64..=32 {
            let system = system(archetype, raw_seed);
            for planet in &system.planets {
                if planet.tidal_locked {
                    assert_eq!(
                        planet.axial_tilt_deg.to_f64(),
                        0.0,
                        "{} is tidally locked but tilted",
                        planet.name
                    );
                } else {
                    let tilt = planet.axial_tilt_deg.to_f64();
                    assert!(
                        (0.0..50.0).contains(&tilt),
                        "{} tilt {tilt} outside [0, 50)",
                        planet.name
                    );
                }
            }
        }
    }
}

#[test]
fn star_class_follows_the_archetype_preset() {
    for raw_seed in 1u64..=16 {
        assert_eq!(
            system(Archetype::RealisticEarth, raw_seed).star.class,
            StarClass::G,
            "a realistic earth always orbits a G star"
        );

        let dying = system(Archetype::DyingEarth, raw_seed).star.class;
        assert!(
            matches!(dying, StarClass::K | StarClass::M),
            "a dying earth orbits K or M, got {dying:?}"
        );

        let binary = system(Archetype::BinaryStar, raw_seed).star.class;
        assert!(
            matches!(binary, StarClass::F | StarClass::G | StarClass::K),
            "a binary system's primary is F/G/K, got {binary:?}"
        );

        // Luminosity and habitable zone are derived from the star, not rolled.
        let star = system(Archetype::RealisticEarth, raw_seed).star;
        let luminosity = star.luminosity.to_f64();
        assert!(luminosity > 0.0);
        let zone = system(Archetype::RealisticEarth, raw_seed).habitable_zone;
        assert_close(zone.inner_au.to_f64(), (luminosity / 1.1).sqrt());
        assert_close(zone.outer_au.to_f64(), (luminosity / 0.53).sqrt());
        assert!(zone.inner_au.to_f64() < zone.outer_au.to_f64());
    }
}

#[test]
fn a_habitable_primary_is_never_a_gas_giant() {
    for archetype in Archetype::ALL {
        for raw_seed in 1u64..=16 {
            let system = system(archetype, raw_seed);
            let Some(primary) = system.primary_planet() else {
                panic!("{archetype} seed {raw_seed}: no primary planet");
            };
            if primary.habitable {
                assert!(
                    !primary.kind.is_giant(),
                    "{archetype} seed {raw_seed}: habitable gas giant"
                );
            }
        }
    }
}

#[test]
fn planet_names_are_roman_numbered_after_the_star() {
    let system = system(Archetype::RealisticEarth, 7);
    for (index, planet) in system.planets.iter().enumerate() {
        assert_eq!(planet.orbit_index as usize, index);
        assert!(
            planet.name.starts_with(&system.star.name),
            "{} does not start with the star name",
            planet.name
        );
        let suffix = &planet.name[system.star.name.len()..];
        assert!(
            suffix.starts_with('-') && suffix.len() > 1,
            "{} has no roman suffix",
            planet.name
        );
    }
}

#[test]
fn asteroid_belts_sit_between_the_inner_and_outer_edges() {
    let mut belts = 0;
    for archetype in Archetype::ALL {
        for raw_seed in 1u64..=32 {
            if let Some(belt) = system(archetype, raw_seed).asteroid_belt {
                belts += 1;
                let inner = belt.inner_au.to_f64();
                let outer = belt.outer_au.to_f64();
                assert!(inner < outer, "belt [{inner}, {outer}] is inverted");
                assert!((1.8..=2.3).contains(&inner), "belt inner {inner}");
                assert!((2.5..=3.3).contains(&outer), "belt outer {outer}");
                assert!((0.1..=0.6).contains(&belt.density.to_f64()));
            }
        }
    }
    assert!(belts > 0, "some seed in the sweep draws a belt");
}
