//! L2 (geology) and L3 (climate): determinism, physical bounds, the feedback
//! thresholds and zone reachability.
//!
//! [`world_gen::pipeline::generate`] cannot be used yet — it still stops at the L4
//! placeholder — so every test here drives [`geology::build`] and [`climate::build`]
//! directly with L0/L1 from `MetaPhysics::build` and `CelestialSystem::build`.

mod common;

use std::collections::BTreeSet;

use common::{decode, encode, recipe};
use world_content::ContentPack;
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::climate::{self, Climate, ClimateKind};
use world_gen::layers::geology::{self, Geology};
use world_gen::layers::meta::MetaPhysics;
use world_gen::{Archetype, Fixed, ResolvedContent};

/// Lowest and highest temperature the generator may emit, in °C (contract range).
const TEMPERATURE_RANGE_C: (f64, f64) = (-100.0, 100.0);
/// Lowest and highest precipitation the generator may emit, in mm per year.
const PRECIPITATION_RANGE_MM: (f64, f64) = (0.0, 20_000.0);

/// Runs L0 → L3 for one `(archetype, seed)` pair and keeps the L1 planet mean.
fn build_through_l3(archetype: Archetype, raw_seed: u64) -> (Geology, Climate, f64) {
    let pack = ContentPack::embedded().expect("embedded content pack");
    let resolved = recipe(archetype, raw_seed);
    let content = ResolvedContent::resolve(pack, resolved.archetype).expect("resolved content");
    let meta = MetaPhysics::build(&resolved).expect("L0");
    let celestial = CelestialSystem::build(&resolved, &meta).expect("L1");
    let geology = geology::build(&resolved, &meta, &celestial).expect("L2");
    let climate = climate::build(&resolved, &meta, &celestial, &geology, &content).expect("L3");
    let planet_mean_c = celestial
        .primary_planet()
        .expect("L1 always produces a primary planet")
        .mean_temperature_c
        .to_f64();
    (geology, climate, planet_mean_c)
}

/// Runs L0 → L3 for one `(archetype, seed)` pair.
fn build_l2_l3(archetype: Archetype, raw_seed: u64) -> (Geology, Climate) {
    let (geology, climate, _) = build_through_l3(archetype, raw_seed);
    (geology, climate)
}

/// Overrides the recipe's tectonic activity and rebuilds L0 → L2.
fn geology_with_tectonic_activity(archetype: Archetype, raw_seed: u64, activity: f64) -> Geology {
    let mut resolved = recipe(archetype, raw_seed);
    resolved.tectonic_activity = activity;
    let meta = MetaPhysics::build(&resolved).expect("L0");
    let celestial = CelestialSystem::build(&resolved, &meta).expect("L1");
    geology::build(&resolved, &meta, &celestial).expect("L2")
}

/// Asserts every quantised quantity of a climate is finite and inside the contract
/// ranges, then returns `(min_temperature, max_temperature, min_precip, max_precip)`.
fn assert_climate_in_bounds(climate: &Climate) -> (f64, f64, f64, f64) {
    // A primary planet always carries at least one zone, there can never be
    // more zones than the closed set of climate kinds, and no kind is repeated.
    assert!(
        !climate.zones.is_empty(),
        "L3 must emit at least one zone for the primary planet"
    );
    assert!(
        climate.zones.len() <= ClimateKind::ALL.len(),
        "L3 emitted {} zones for {} climate kinds",
        climate.zones.len(),
        ClimateKind::ALL.len()
    );
    let mut kinds: Vec<ClimateKind> = climate.zones.iter().map(|zone| zone.kind).collect();
    let drawn = kinds.len();
    kinds.sort_unstable();
    kinds.dedup();
    assert_eq!(drawn, kinds.len(), "L3 repeated a climate kind");

    let mut min_t = f64::INFINITY;
    let mut max_t = f64::NEG_INFINITY;
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;

    for zone in &climate.zones {
        let temperature = zone.avg_temperature_c.to_f64();
        let precipitation = zone.avg_precipitation_mm.to_f64();
        assert!(
            temperature.is_finite(),
            "zone {} emitted a non-finite temperature",
            zone.kind.as_str()
        );
        assert!(
            precipitation.is_finite(),
            "zone {} emitted a non-finite precipitation",
            zone.kind.as_str()
        );
        assert!(
            (TEMPERATURE_RANGE_C.0..=TEMPERATURE_RANGE_C.1).contains(&temperature),
            "zone {} temperature {temperature} outside {:?}",
            zone.kind.as_str(),
            TEMPERATURE_RANGE_C
        );
        assert!(
            (PRECIPITATION_RANGE_MM.0..=PRECIPITATION_RANGE_MM.1).contains(&precipitation),
            "zone {} precipitation {precipitation} outside {:?}",
            zone.kind.as_str(),
            PRECIPITATION_RANGE_MM
        );
        min_t = min_t.min(temperature);
        max_t = max_t.max(temperature);
        min_p = min_p.min(precipitation);
        max_p = max_p.max(precipitation);
    }

    let mean_temperature = climate.mean_temperature_c.to_f64();
    let mean_precipitation = climate.mean_precipitation_mm.to_f64();
    assert!(mean_temperature.is_finite(), "mean temperature not finite");
    assert!(
        mean_precipitation.is_finite(),
        "mean precipitation not finite"
    );
    assert!(
        (TEMPERATURE_RANGE_C.0..=TEMPERATURE_RANGE_C.1).contains(&mean_temperature),
        "mean temperature {mean_temperature} outside {:?}",
        TEMPERATURE_RANGE_C
    );
    assert!(
        (PRECIPITATION_RANGE_MM.0..=PRECIPITATION_RANGE_MM.1).contains(&mean_precipitation),
        "mean precipitation {mean_precipitation} outside {:?}",
        PRECIPITATION_RANGE_MM
    );

    (min_t, max_t, min_p, max_p)
}

/// The `climate_codes` of the embedded content pack, as plain snake_case strings.
///
/// `ClimateCode` carries no `as_str`, so it is stringified through its serde name —
/// which is exactly the id `assets/content/rules/biosphere.json` lists.
fn content_climate_codes() -> Vec<String> {
    let pack = ContentPack::embedded().expect("embedded content pack");
    pack.biosphere_rules()
        .climate_codes
        .iter()
        .map(|code| {
            serde_json::to_string(code)
                .expect("climate code serialises")
                .trim_matches('"')
                .to_owned()
        })
        .collect()
}

#[test]
fn geology_and_climate_encode_identically_across_independent_calls() {
    for archetype in [
        Archetype::RealisticEarth,
        Archetype::JungleWorld,
        Archetype::IceWorld,
        Archetype::DesertWorld,
    ] {
        for raw_seed in [1_u64, 7, 42] {
            let (first_geology, first_climate) = build_l2_l3(archetype, raw_seed);
            let (second_geology, second_climate) = build_l2_l3(archetype, raw_seed);

            let first_geology_bytes = encode(&first_geology);
            let second_geology_bytes = encode(&second_geology);
            let first_climate_bytes = encode(&first_climate);
            let second_climate_bytes = encode(&second_climate);

            // Non-empty is not enough: the bytes must decode back to the value
            // that was encoded, which no constant or truncated blob can do.
            assert_eq!(
                &decode::<Geology>(&first_geology_bytes),
                &first_geology,
                "{} seed {raw_seed}: the geology bytes do not round-trip",
                archetype.as_str()
            );
            assert_eq!(
                &decode::<Climate>(&first_climate_bytes),
                &first_climate,
                "{} seed {raw_seed}: the climate bytes do not round-trip",
                archetype.as_str()
            );
            assert_eq!(
                first_geology_bytes,
                second_geology_bytes,
                "{} seed {raw_seed}: geology is not reproducible",
                archetype.as_str()
            );
            assert_eq!(
                first_climate_bytes,
                second_climate_bytes,
                "{} seed {raw_seed}: climate is not reproducible",
                archetype.as_str()
            );
        }
    }

    // Anti-vacuity: the encoding must actually depend on the seed, otherwise the
    // comparison above would pass on a constant output.
    let (low_geology, low_climate) = build_l2_l3(Archetype::RealisticEarth, 1);
    let (high_geology, high_climate) = build_l2_l3(Archetype::RealisticEarth, 2);
    assert_ne!(
        encode(&low_geology),
        encode(&high_geology),
        "two seeds produced the same geology"
    );
    assert_ne!(
        encode(&low_climate),
        encode(&high_climate),
        "two seeds produced the same climate"
    );
}

#[test]
fn two_hundred_distinct_seeds_stay_inside_the_physical_bounds() {
    let mut distinct = BTreeSet::new();

    for raw_seed in 1..=200_u64 {
        let archetype = Archetype::ALL[(raw_seed as usize - 1) % Archetype::ALL.len()];
        distinct.insert(raw_seed);

        let (geology, climate) = build_l2_l3(archetype, raw_seed);

        for (name, value) in [
            ("tectonic_activity", geology.tectonic_activity),
            ("volcanism_index", geology.volcanism_index),
            ("seismicity_index", geology.seismicity_index),
        ] {
            let value = value.to_f64();
            assert!(value.is_finite(), "{name} is not finite");
            assert!(
                (0.0..=1.0).contains(&value),
                "{} seed {raw_seed}: {name} = {value} outside 0..=1",
                archetype.as_str()
            );
        }

        // Volcanism and seismicity are shares of the same tectonic budget.
        assert!(
            geology.volcanism_index().to_f64() <= geology.tectonic_activity.to_f64(),
            "{} seed {raw_seed}: volcanism exceeds the tectonic budget",
            archetype.as_str()
        );
        assert!(
            geology.seismicity_index().to_f64() <= geology.tectonic_activity.to_f64(),
            "{} seed {raw_seed}: seismicity exceeds the tectonic budget",
            archetype.as_str()
        );

        let (min_t, max_t, min_p, max_p) = assert_climate_in_bounds(&climate);
        assert!(
            min_t <= max_t && min_p <= max_p,
            "{} seed {raw_seed}: zone ranges are inverted",
            archetype.as_str()
        );
    }

    assert_eq!(
        distinct.len(),
        200,
        "the sweep must cover 200 distinct seeds"
    );
}

#[test]
fn jungle_world_is_a_tropical_rainforest() {
    // The archetype's own bias (aridity 0.15, forest 0.75, ice 0, base 26 °C) is far
    // enough from the thresholds that every seed in the sweep qualifies, even when
    // L1 hands back a cool primary planet.
    for raw_seed in 1..=40_u64 {
        let (_, climate) = build_l2_l3(Archetype::JungleWorld, raw_seed);
        let zone = climate.is_tropical_rainforest().unwrap_or_else(|| {
            panic!(
                "jungle_world seed {raw_seed} has no tropical rainforest; mean {:.1} °C / {:.0} mm, zones {:?}",
                climate.mean_temperature_c.to_f64(),
                climate.mean_precipitation_mm.to_f64(),
                climate
                    .zones
                    .iter()
                    .map(|zone| zone.kind.as_str())
                    .collect::<Vec<_>>()
            )
        });
        assert!(
            zone.avg_precipitation_mm.to_f64() > 2000.0,
            "jungle_world seed {raw_seed} rainforest only gets {:.0} mm",
            zone.avg_precipitation_mm.to_f64()
        );
    }
}

#[test]
fn ice_world_is_never_a_tropical_rainforest() {
    for raw_seed in 1..=40_u64 {
        let (_, climate) = build_l2_l3(Archetype::IceWorld, raw_seed);
        assert!(
            climate.is_tropical_rainforest().is_none(),
            "ice_world seed {raw_seed} produced a tropical rainforest; mean {:.1} °C, zones {:?}",
            climate.mean_temperature_c.to_f64(),
            climate
                .zones
                .iter()
                .map(|zone| zone.kind.as_str())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn earth_like_worlds_are_a_tropical_rainforest() {
    // `RealisticEarth` is a template, not a guarantee: L1's `habitable` planet test
    // accepts anything in -20..50 °C, so some seeds hand L3 a frozen planet and a
    // frozen Earth correctly has no rainforest. The invariant is therefore: *whenever*
    // the primary planet is temperate, the equator is a rainforest.
    let mut temperate_seeds = 0;

    for raw_seed in 1..=200_u64 {
        let (_, climate, planet_mean_c) = build_through_l3(Archetype::RealisticEarth, raw_seed);
        if !(10.0..=40.0).contains(&planet_mean_c) {
            continue;
        }
        temperate_seeds += 1;
        // `is_tropical_rainforest` already demands the kind and >2000 mm, so the
        // only new information is the zone's own temperature: a rainforest belt
        // must clear the 18 °C tropical floor the classifier uses.
        let rainforest = climate.is_tropical_rainforest().unwrap_or_else(|| {
            panic!(
                "realistic_earth seed {raw_seed} has a {planet_mean_c:.1} °C planet but no \
                 rainforest; world mean {:.1} °C / {:.0} mm, zones {:?}",
                climate.mean_temperature_c.to_f64(),
                climate.mean_precipitation_mm.to_f64(),
                climate
                    .zones
                    .iter()
                    .map(|zone| zone.kind.as_str())
                    .collect::<Vec<_>>()
            )
        });
        assert_eq!(rainforest.kind, ClimateKind::TropicalRainforest);
        assert!(
            rainforest.avg_temperature_c.to_f64() >= 18.0,
            "realistic_earth seed {raw_seed}: the rainforest zone is {:.1} °C, \
             below the 18 °C tropical floor",
            rainforest.avg_temperature_c.to_f64()
        );
    }

    // Non-vacuity: 111 of the 200 seeds land in the band today, so the loop above is
    // not silently skipping everything.
    assert!(
        temperate_seeds >= 100,
        "only {temperate_seeds} of 200 realistic_earth seeds had a temperate primary planet"
    );
}

#[test]
fn volcanism_tracks_the_requested_tectonic_activity() {
    // `pipeline::derive_cross_layer_feedback` pushes the L2 → L3 edge exactly when
    // `geology.volcanism_index() > Fixed::from_milli(600)`, so both sides of that
    // strict threshold must be genuinely reachable from the recipe.
    let threshold = Fixed::from_milli(600);

    for raw_seed in 1..=20_u64 {
        let hot = geology_with_tectonic_activity(Archetype::RealisticEarth, raw_seed, 0.95);
        assert!(
            hot.volcanism_index() > threshold,
            "seed {raw_seed}: tectonic 0.95 gave volcanism {:.4}, which does not fire the L2 → L3 edge",
            hot.volcanism_index().to_f64()
        );

        let calm = geology_with_tectonic_activity(Archetype::RealisticEarth, raw_seed, 0.05);
        assert!(
            calm.volcanism_index() <= threshold,
            "seed {raw_seed}: tectonic 0.05 gave volcanism {:.4}, which fires the L2 → L3 edge",
            calm.volcanism_index().to_f64()
        );
        assert!(
            calm.volcanism_index().to_f64() < hot.volcanism_index().to_f64(),
            "seed {raw_seed}: volcanism does not separate the two recipes"
        );
    }

    // The clamp is honoured, not merely applied to the intermediate values.
    let saturated = geology_with_tectonic_activity(Archetype::RealisticEarth, 3, 1.0);
    assert!(saturated.volcanism_index().to_f64() <= 1.0);
    assert!(saturated.tectonic_activity.to_f64() <= 1.0);
}

#[test]
fn every_emitted_zone_is_a_content_climate_code() {
    let codes = content_climate_codes();
    assert_eq!(codes.len(), 15, "biosphere.json must list 15 climate codes");

    let mut seen = BTreeSet::new();
    for archetype in Archetype::ALL {
        // R2 种子链接线之后，1..=20 这一段的组合不再覆盖全部 15 个气候码：`highland` 第一次
        // 出现在 DyingEarth seed 23。扫描区间扩到 1..=40，判据本身（每个码都能被抽到）不变。
        for raw_seed in 1..=40_u64 {
            let (_, climate) = build_l2_l3(archetype, raw_seed);
            for zone in &climate.zones {
                let name = zone.kind.as_str();
                assert!(
                    codes.iter().any(|code| code == name),
                    "{} seed {raw_seed}: zone {name} is not a climate code of biosphere.json",
                    archetype.as_str()
                );
                seen.insert(name.to_owned());
            }
        }
    }

    assert_eq!(
        seen.len(),
        15,
        "expected every climate code to be reachable, saw only {seen:?}"
    );
}

#[test]
fn all_fifteen_zones_are_reachable() {
    // Every `ClimateKind` is reachable across 11 archetypes × 20 seeds. What each one
    // needs, in the ladder's order (`crates/world-gen/src/layers/climate.rs`,
    // `Cell::classify`):
    //
    // - `ice_cap`            any band whose summer stays at or below `0 + 6 * ice_cover`
    //                        °C — every ice world, plus both poles of a temperate one.
    // - `tundra`             summer above the ice line but at or below `10 + 6 * ice`
    //                        °C: the band just equatorward of the cap.
    // - `subarctic`          |lat| >= 55° with a mild summer (<= 15 °C) and an annual
    //                        mean <= `6 + 8 * ice`: the short growing season in between.
    // - `highland`           a highland cell (only created when L1's
    //                        `max_elevation_km >= 2.0`) cooled by the lapse rate to
    //                        <= 10 °C — e.g. a tropical summit.
    // - `desert_hot`         < 250 mm with a mean >= 18 °C: the subtropical dry belt.
    // - `desert_cold`        < 250 mm with a mean < 18 °C: a rain-shadow basin.
    // - `steppe`             250..500 mm on a hot or coastal cell.
    // - `continental_dry`    250..500 mm on a temperate interior cell.
    // - `tropical_rainforest`>= 18 °C and >= 1500 mm at the ITCZ: from a high
    //                        `forest_cover_bp` / low `aridity_bp` archetype.
    // - `tropical_monsoon`   >= 18 °C with 800..1500 mm: the same belt, less rain.
    // - `tropical_savanna`   >= 18 °C with 500..800 mm: the dry edge of the tropics.
    // - `mediterranean`      30..45°, coastal, 500..900 mm: the subtropical west coast.
    // - `humid_subtropical`  20..40° with >= 600 mm and a mean below 18 °C.
    // - `oceanic`            35..62° with >= 600 mm: the temperate maritime belt.
    // - `continental_humid`  an interior cell with >= 400 mm and a cold enough mean.
    let mut seen = BTreeSet::new();
    for archetype in Archetype::ALL {
        // 同 `every_emitted_zone_is_a_content_climate_code`：R2 换种子后 1..=20 不再覆盖
        // `highland`（最高海拔从 2.0 km 门槛以上落到 DyingEarth seed 23 才出现），因此扫描到 40。
        for raw_seed in 1..=40_u64 {
            let (_, climate) = build_l2_l3(archetype, raw_seed);
            for zone in &climate.zones {
                seen.insert(zone.kind.as_str());
            }
        }
    }

    let missing: Vec<&str> = ClimateKind::ALL
        .iter()
        .map(|kind| kind.as_str())
        .filter(|name| !seen.contains(name))
        .collect();
    assert!(
        missing.is_empty(),
        "unreachable climate zones: {missing:?} (seen: {seen:?})"
    );
}
