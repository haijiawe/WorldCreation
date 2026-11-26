//! L0..L6 couplings (`CrossLayerFeedback`), including the boundaries.
//!
//! The six couplings mirror `deriveCrossLayerFeedback` in the old engine
//! (`D:\NPC\packages\fate-core\src\world\virtual\VirtualWorldEngine.ts:98-141`). The old
//! code was verified against these same six conditions; what changed is that each edge
//! now carries a Q20 `trigger` value instead of only a human-readable string, and the
//! edge list is ordered by [`FeedbackKind::ALL`] rather than by insertion accident.
//!
//! L2..L6 are placeholders that always fail, so these tests build the layer values by
//! hand — the point is the coupling logic, not the (not yet existing) generators.

mod common;

use world_gen::layers::biosphere::{Biosphere, SapientTraits};
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::civilization::{Civilization, Society, TechId, Technology};
use world_gen::layers::climate::{Climate, ClimateKind, ClimateZone};
use world_gen::layers::geology::Geology;
use world_gen::layers::meta::MetaPhysics;
use world_gen::pipeline::{backfill_life_exists, derive_cross_layer_feedback};
use world_gen::types::{FeedbackKind, Fixed};

fn mono(kind: ClimateKind, precipitation_mm: i64) -> Climate {
    Climate {
        zones: vec![ClimateZone {
            kind,
            x: 1,
            y: 0,
            avg_temperature_c: Fixed::from_whole(24),
            avg_precipitation_mm: Fixed::from_whole(precipitation_mm),
        }],
        mean_temperature_c: Fixed::from_whole(24),
        mean_precipitation_mm: Fixed::from_whole(precipitation_mm),
    }
}

fn sapient(fire_use: bool, manipulators: bool) -> Biosphere {
    Biosphere {
        species_count: 1,
        sapient_species: vec![SapientTraits {
            common_name: "人类".to_owned(),
            fire_use,
            manipulators,
        }],
        zones: Vec::new(),
    }
}

fn industrial(population: u64, steam: bool) -> Civilization {
    Civilization {
        society: Some(Society {
            population,
            name: "测试文明".to_owned(),
        }),
        technology: Technology {
            discovered: if steam {
                vec![TechId::SteamPower]
            } else {
                Vec::new()
            },
            max_level: 3,
        },
    }
}

/// A world where nothing couples to anything.
fn quiet() -> (MetaPhysics, Geology, Climate, Biosphere, Civilization) {
    (
        MetaPhysics::default(),
        Geology::default(),
        mono(ClimateKind::Oceanic, 900),
        Biosphere::default(),
        Civilization::default(),
    )
}

#[test]
fn a_quiet_world_reports_no_couplings() {
    let (meta, geology, climate, biosphere, civilization) = quiet();
    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &civilization);

    assert!(feedback.is_empty(), "edges: {:?}", feedback.edges);
    assert_eq!(feedback.len(), 0);
    assert!(
        feedback.narrative_highlights.is_empty(),
        "highlights stay empty"
    );
    for kind in FeedbackKind::ALL {
        assert!(!feedback.contains(kind), "{kind} must not fire");
    }
}

#[test]
fn all_six_couplings_fire_in_the_frozen_order() {
    let mut meta = MetaPhysics::default();
    meta.matter.has_magic_essence = true;
    meta.matter.mana_conductivity = Fixed::from_f64(0.7).expect("0.7 is quantisable");

    let geology = Geology {
        tectonic_activity: Fixed::from_f64(0.9).expect("quantisable"),
        volcanism_index: Fixed::from_f64(0.9).expect("quantisable"),
        seismicity_index: Fixed::from_f64(0.4).expect("quantisable"),
    };
    let climate = mono(ClimateKind::TropicalRainforest, 2500);
    let biosphere = sapient(true, true);
    let civilization = industrial(2_000_000, true);

    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &civilization);

    let kinds: Vec<FeedbackKind> = feedback.edges.iter().map(|edge| edge.kind).collect();
    assert_eq!(
        kinds,
        FeedbackKind::ALL.to_vec(),
        "edges are ordered by FeedbackKind::ALL, not by insertion accident"
    );
    assert_eq!(feedback.len(), 6);
    assert!(feedback.narrative_highlights.is_empty());

    // Each edge reports the value that triggered it, so later layers can read it back.
    let trigger = |kind: FeedbackKind| {
        feedback
            .edges
            .iter()
            .find(|edge| edge.kind == kind)
            .map(|edge| edge.trigger)
            .expect("edge present")
    };
    assert_eq!(
        trigger(FeedbackKind::PhysicsToBiology),
        meta.matter.mana_conductivity
    );
    assert_eq!(
        trigger(FeedbackKind::GeologyToClimate),
        geology.volcanism_index
    );
    assert_eq!(
        trigger(FeedbackKind::ClimateToBiology),
        Fixed::from_whole(2500)
    );
    assert_eq!(trigger(FeedbackKind::BiologyToCivilization), Fixed::ONE);
    assert_eq!(
        trigger(FeedbackKind::CivilizationToClimate),
        Fixed::from_whole(2_000_000)
    );
    assert_eq!(
        trigger(FeedbackKind::CivilizationToClimate),
        trigger(FeedbackKind::CivilizationToGeology),
        "both industrial edges carry the same population trigger"
    );

    // Endpoints are declared by the kind itself.
    assert_eq!(
        FeedbackKind::PhysicsToBiology.from_layer(),
        world_gen::types::Layer::MetaPhysics
    );
    assert_eq!(
        FeedbackKind::PhysicsToBiology.to_layer(),
        world_gen::types::Layer::Biosphere
    );
    assert_eq!(
        FeedbackKind::CivilizationToGeology.to_layer(),
        world_gen::types::Layer::Geology
    );
}

#[test]
fn magic_alone_is_not_enough_without_essence() {
    // Mana conductivity without `has_magic_essence` is inert (a dead knob).
    let mut meta = MetaPhysics::default();
    meta.matter.mana_conductivity = Fixed::from_f64(0.9).expect("quantisable");
    let (_, geology, climate, biosphere, civilization) = quiet();

    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &civilization);
    assert!(!feedback.contains(FeedbackKind::PhysicsToBiology));
}

#[test]
fn volcanism_threshold_is_strictly_greater_than_zero_point_six() {
    let (mut meta, _, climate, biosphere, civilization) = quiet();
    meta.matter.has_magic_essence = false;

    let at_threshold = Geology {
        volcanism_index: Fixed::from_milli(600),
        ..Geology::default()
    };
    let feedback =
        derive_cross_layer_feedback(&meta, &at_threshold, &climate, &biosphere, &civilization);
    assert!(
        !feedback.contains(FeedbackKind::GeologyToClimate),
        "exactly 0.6 does not fire (the old check was `> 0.6`)"
    );

    let above = Geology {
        volcanism_index: Fixed::from_milli(601),
        ..Geology::default()
    };
    let feedback = derive_cross_layer_feedback(&meta, &above, &climate, &biosphere, &civilization);
    assert!(feedback.contains(FeedbackKind::GeologyToClimate));
}

#[test]
fn rainforest_needs_both_the_zone_and_the_rain() {
    let (mut meta, geology, _, biosphere, civilization) = quiet();
    meta.matter.has_magic_essence = false;

    // Right rainfall, wrong zone.
    let wrong_zone = mono(ClimateKind::Oceanic, 2500);
    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &wrong_zone, &biosphere, &civilization);
    assert!(!feedback.contains(FeedbackKind::ClimateToBiology));

    // Right zone, rainfall exactly at the 2000 mm boundary.
    let at_boundary = mono(ClimateKind::TropicalRainforest, 2000);
    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &at_boundary, &biosphere, &civilization);
    assert!(
        !feedback.contains(FeedbackKind::ClimateToBiology),
        "2000 mm is not `> 2000`"
    );

    let above = mono(ClimateKind::TropicalRainforest, 2001);
    let feedback = derive_cross_layer_feedback(&meta, &geology, &above, &biosphere, &civilization);
    assert!(feedback.contains(FeedbackKind::ClimateToBiology));
}

#[test]
fn a_sapient_without_fire_or_hands_does_not_found_a_civilisation() {
    let (mut meta, geology, climate, _, civilization) = quiet();
    meta.matter.has_magic_essence = false;

    let no_tools = sapient(false, false);
    let feedback = derive_cross_layer_feedback(&meta, &geology, &climate, &no_tools, &civilization);
    assert!(!feedback.contains(FeedbackKind::BiologyToCivilization));

    // Either trait is enough (the old check was `fireUse || manipulators`).
    let fire_only = sapient(true, false);
    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &climate, &fire_only, &civilization);
    assert!(feedback.contains(FeedbackKind::BiologyToCivilization));

    let hands_only = sapient(false, true);
    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &climate, &hands_only, &civilization);
    assert!(feedback.contains(FeedbackKind::BiologyToCivilization));

    // No sapient species at all: nothing to found a civilisation.
    let lifeless = Biosphere::default();
    let feedback = derive_cross_layer_feedback(&meta, &geology, &climate, &lifeless, &civilization);
    assert!(!feedback.contains(FeedbackKind::BiologyToCivilization));
}

#[test]
fn industrialisation_needs_population_and_steam() {
    let (mut meta, geology, climate, biosphere, _) = quiet();
    meta.matter.has_magic_essence = false;

    // Population below the threshold.
    let small = industrial(999_999, true);
    let feedback = derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &small);
    assert!(!feedback.contains(FeedbackKind::CivilizationToClimate));

    // Exactly at the threshold: not `> 1_000_000`.
    let boundary = industrial(1_000_000, true);
    let feedback = derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &boundary);
    assert!(
        !feedback.contains(FeedbackKind::CivilizationToClimate),
        "exactly 1,000,000 does not fire"
    );

    // Large enough but no steam power.
    let pre_industrial = industrial(2_000_000, false);
    let feedback =
        derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &pre_industrial);
    assert!(!feedback.contains(FeedbackKind::CivilizationToClimate));
    assert!(!feedback.contains(FeedbackKind::CivilizationToGeology));

    // No society at all.
    let empty = Civilization::default();
    let feedback = derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &empty);
    assert!(!feedback.contains(FeedbackKind::CivilizationToClimate));
    assert_eq!(empty.population(), 0);

    // Both conditions met: both edges appear together.
    let big = industrial(2_000_001, true);
    let feedback = derive_cross_layer_feedback(&meta, &geology, &climate, &biosphere, &big);
    assert!(feedback.contains(FeedbackKind::CivilizationToClimate));
    assert!(feedback.contains(FeedbackKind::CivilizationToGeology));
}

#[test]
fn feedback_is_deterministic_and_repeatable() {
    let mut meta = MetaPhysics::default();
    meta.matter.has_magic_essence = true;
    let geology = Geology {
        volcanism_index: Fixed::from_milli(700),
        ..Geology::default()
    };
    let climate = mono(ClimateKind::TropicalRainforest, 3000);

    let first = derive_cross_layer_feedback(
        &meta,
        &geology,
        &climate,
        &Biosphere::default(),
        &Civilization::default(),
    );
    let second = derive_cross_layer_feedback(
        &meta,
        &geology,
        &climate,
        &Biosphere::default(),
        &Civilization::default(),
    );
    assert_eq!(first, second, "no hidden state between calls");
    assert_eq!(first.len(), 3);
}

#[test]
fn backfill_uses_the_species_table_not_the_civilisation() {
    // The old bug (`VirtualWorldEngine.ts:288-293`): `lifeExists` was set from a
    // separate flag instead of the species table. Guard the fixed direction here.
    let resolved = common::recipe(world_gen::config::Archetype::RealisticEarth, 7);
    let meta = MetaPhysics::build(&resolved).expect("L0 never fails");
    let mut celestial = CelestialSystem::build(&resolved, &meta).expect("L1 never fails");

    // A civilisation with a population but an empty species table is not life.
    let mut celestial_with_people = celestial.clone();
    backfill_life_exists(&mut celestial_with_people, &Biosphere::default())
        .expect("primary planet");
    assert!(
        !celestial_with_people
            .primary_planet()
            .expect("primary")
            .life_exists,
        "civilisation data alone must not imply life"
    );

    // Species without a civilisation is life.
    backfill_life_exists(
        &mut celestial,
        &Biosphere {
            species_count: 12,
            sapient_species: Vec::new(),
            zones: Vec::new(),
        },
    )
    .expect("primary planet");
    assert!(celestial.primary_planet().expect("primary").life_exists);
}
