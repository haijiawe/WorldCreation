//! `WorldRecipe`: validation, preset resolution, override precedence, serde.

mod common;

use common::{recipe, seed};
use world_gen::config::{
    Archetype, MAX_NAME_BYTES, MetaPhysicsOverrides, WorldRecipe, WorldSeed, ZoomLevel,
};
use world_gen::error::ConfigError;

/// The old `ARCHETYPE_PRESETS` table (`VirtualWorldEngine.ts:21-85`), pinned.
///
/// Each row is `(archetype, name, sapient_species_count, narrative_zoom,
/// fate_anchors_count, requires_habitable_planet)`.
const PRESETS: &[(Archetype, &str, u16, ZoomLevel, u16, bool)] = &[
    (
        Archetype::RealisticEarth,
        "类地世界",
        1,
        ZoomLevel::Global,
        0,
        true,
    ),
    (
        Archetype::HighFantasy,
        "高魔世界",
        2,
        ZoomLevel::Regional,
        5,
        true,
    ),
    (
        Archetype::LowFantasy,
        "低魔世界",
        1,
        ZoomLevel::Regional,
        3,
        true,
    ),
    (
        Archetype::ScienceFiction,
        "科幻世界",
        1,
        ZoomLevel::Global,
        0,
        true,
    ),
    (
        Archetype::DyingEarth,
        "垂死世界",
        1,
        ZoomLevel::Local,
        4,
        true,
    ),
    (
        Archetype::OceanWorld,
        "海洋世界",
        1,
        ZoomLevel::Regional,
        0,
        true,
    ),
    (
        Archetype::DesertWorld,
        "沙漠世界",
        1,
        ZoomLevel::Regional,
        0,
        false,
    ),
    (
        Archetype::IceWorld,
        "冰封世界",
        1,
        ZoomLevel::Local,
        0,
        false,
    ),
    (
        Archetype::JungleWorld,
        "丛林世界",
        1,
        ZoomLevel::Regional,
        0,
        true,
    ),
    (
        Archetype::BinaryStar,
        "双星世界",
        1,
        ZoomLevel::Global,
        0,
        false,
    ),
    (
        Archetype::Custom,
        "自定义世界",
        1,
        ZoomLevel::Global,
        0,
        false,
    ),
];

#[test]
fn zero_seed_is_rejected() {
    assert_eq!(WorldSeed::new(0), Err(ConfigError::ZeroSeed));
    assert_eq!(WorldSeed::new(1).map(WorldSeed::get), Ok(1));
    assert!(WorldSeed::new(u64::MAX).is_ok());
}

#[test]
fn every_archetype_declares_a_matching_preset() {
    assert_eq!(Archetype::ALL.len(), PRESETS.len());

    for (archetype, name, sapient, zoom, anchors, habitable) in PRESETS {
        let preset = archetype.preset();

        assert_eq!(
            preset.archetype, *archetype,
            "preset belongs to its archetype"
        );
        assert_eq!(preset.name, *name, "preset name is the old Chinese name");
        assert_eq!(archetype.default_name(), *name);
        assert_eq!(preset.sapient_species_count, *sapient);
        assert_eq!(preset.narrative_zoom, *zoom);
        assert_eq!(preset.fate_anchors_count, *anchors);
        assert_eq!(preset.requires_habitable_planet, *habitable);
        assert!(preset.allow_sapient, "every old preset allowed sapients");
        // The table above already pins the exact name; this adds the invariant
        // every preset name must satisfy so a blank or over-long name is caught
        // even if the table were edited carelessly.
        assert!(
            !preset.name.trim().is_empty() && preset.name.len() <= MAX_NAME_BYTES,
            "preset name must be a non-blank name inside the byte cap"
        );
    }

    // The archetype list is closed and ordered as in the old table.
    assert_eq!(
        Archetype::ALL.map(Archetype::as_str),
        [
            "realistic_earth",
            "high_fantasy",
            "low_fantasy",
            "science_fiction",
            "dying_earth",
            "ocean_world",
            "desert_world",
            "ice_world",
            "jungle_world",
            "binary_star",
            "custom",
        ]
    );
}

#[test]
fn presets_fill_only_unspecified_fields() {
    let mut recipe = WorldRecipe::new(seed(7));
    recipe.archetype = Archetype::HighFantasy;

    let resolved = recipe.merge().expect("high fantasy preset is valid");

    assert_eq!(resolved.sapient_species_count, 2, "from the preset");
    assert_eq!(resolved.fate_anchors_count, 5, "from the preset");
    assert_eq!(resolved.narrative_zoom, ZoomLevel::Regional);
    assert_eq!(
        resolved.name, "高魔世界",
        "default name comes from the preset"
    );
    assert_eq!(resolved.civilization_name, None);
    assert!(resolved.requires_habitable_planet);
    assert_eq!(resolved.seed, seed(7));
}

#[test]
fn explicit_fields_override_the_preset() {
    // The old `applyArchetypePresets` was `{...presets, ...config}`: every field the
    // caller set wins, every field left unset comes from the preset.
    let mut recipe = WorldRecipe::new(seed(11));
    recipe.archetype = Archetype::HighFantasy;
    recipe.name = Some("自定义世界名".to_owned());
    recipe.civilization_name = Some("银月帝国".to_owned());
    recipe.sapient_species_count = Some(4);
    recipe.species_cap = Some(64);
    recipe.narrative_zoom = Some(ZoomLevel::Local);
    recipe.fate_anchors_count = Some(9);
    recipe.resource_abundance = Some(4.5);
    recipe.tech_level = Some(8.0);
    recipe.tectonic_activity = Some(0.25);
    recipe.allow_sapient = Some(false);

    let resolved = recipe.merge().expect("overrides are in range");

    assert_eq!(resolved.name, "自定义世界名");
    assert_eq!(resolved.civilization_name.as_deref(), Some("银月帝国"));
    assert_eq!(resolved.sapient_species_count, 4);
    assert_eq!(resolved.species_cap, 64);
    assert_eq!(resolved.narrative_zoom, ZoomLevel::Local);
    assert_eq!(resolved.fate_anchors_count, 9);
    assert_eq!(resolved.resource_abundance, 4.5);
    assert_eq!(resolved.tech_level, 8.0);
    assert_eq!(resolved.tectonic_activity, 0.25);
    assert!(!resolved.allow_sapient);
    // Not overridden, so still from the preset.
    assert!(resolved.requires_habitable_planet);
    assert_eq!(resolved.archetype, Archetype::HighFantasy);
}

#[test]
fn defaults_apply_when_neither_preset_nor_recipe_sets_a_field() {
    let mut recipe = WorldRecipe::new(seed(3));
    recipe.archetype = Archetype::Custom;

    let resolved = recipe.merge().expect("custom preset is valid");

    assert_eq!(
        resolved.name, "自定义世界",
        "Custom falls back to the preset's name"
    );
    assert_eq!(resolved.resource_abundance, 2.0);
    assert_eq!(resolved.tech_level, 5.0);
    assert_eq!(resolved.species_cap, 64);
    assert_eq!(resolved.tectonic_activity, 0.5);
    assert_eq!(resolved.sapient_species_count, 1);
    assert!(resolved.civilization_name.is_none());
}

#[test]
fn species_cap_below_sapient_count_is_rejected() {
    let mut recipe = WorldRecipe::new(seed(5));
    // High fantasy wants 2 sapient species; a cap of 1 cannot hold them.
    recipe.archetype = Archetype::HighFantasy;
    recipe.species_cap = Some(1);

    assert_eq!(
        recipe.merge(),
        Err(ConfigError::SpeciesCapTooSmall {
            species_cap: 1,
            sapient_species_count: 2,
        })
    );
}

#[test]
fn out_of_range_values_are_rejected() {
    type Mutation = fn(&mut WorldRecipe);
    let cases: [(Mutation, &str); 6] = [
        (
            |recipe| recipe.resource_abundance = Some(9.0),
            "resource_abundance",
        ),
        (|recipe| recipe.tech_level = Some(-1.0), "tech_level"),
        (
            |recipe| recipe.tectonic_activity = Some(2.0),
            "tectonic_activity",
        ),
        (
            |recipe| recipe.sapient_species_count = Some(9),
            "sapient_species_count",
        ),
        (
            |recipe| recipe.fate_anchors_count = Some(13),
            "fate_anchors_count",
        ),
        (|recipe| recipe.species_cap = Some(0), "species_cap"),
    ];

    for (mutate, field) in cases {
        let mut recipe = WorldRecipe::new(seed(7));
        mutate(&mut recipe);

        match recipe.merge() {
            Err(ConfigError::OutOfRange { field: failed, .. }) => {
                assert_eq!(failed, field, "reported field names the offending one");
            }
            other => panic!("expected OutOfRange({field}), got {other:?}"),
        }
    }

    // Not-a-number is refused by the quantiser rather than silently clamped.
    let mut recipe = WorldRecipe::new(seed(7));
    recipe.tech_level = Some(f64::NAN);
    assert!(matches!(
        recipe.merge(),
        Err(ConfigError::NotQuantisable { .. })
    ));
}

#[test]
fn names_are_validated() {
    let mut empty = WorldRecipe::new(seed(7));
    empty.name = Some(String::new());
    assert!(matches!(
        empty.merge(),
        Err(ConfigError::EmptyField { field: "name" })
    ));

    let mut blank = WorldRecipe::new(seed(7));
    blank.name = Some("   ".to_owned());
    assert!(matches!(
        blank.merge(),
        Err(ConfigError::EmptyField { field: "name" })
    ));

    let mut control = WorldRecipe::new(seed(7));
    control.name = Some("坏\n名字".to_owned());
    assert!(matches!(
        control.merge(),
        Err(ConfigError::ControlCharacter { field: "name" })
    ));

    let mut long = WorldRecipe::new(seed(7));
    long.name = Some("x".repeat(world_gen::config::MAX_NAME_BYTES + 1));
    assert!(matches!(
        long.merge(),
        Err(ConfigError::TooLong { field: "name", .. })
    ));

    let mut civilization = WorldRecipe::new(seed(7));
    civilization.civilization_name = Some(String::new());
    assert!(matches!(
        civilization.merge(),
        Err(ConfigError::EmptyField {
            field: "civilization_name"
        })
    ));
}

#[test]
fn meta_physics_dimensions_must_be_three_four_or_five() {
    let mut recipe = WorldRecipe::new(seed(7));
    recipe.meta_physics = Some(MetaPhysicsOverrides {
        dimensions: Some(7),
        ..MetaPhysicsOverrides::default()
    });

    assert!(matches!(
        recipe.merge(),
        Err(ConfigError::OutOfRange {
            field: "meta_physics.dimensions",
            ..
        })
    ));

    for dimensions in [3u8, 4, 5] {
        let mut recipe = WorldRecipe::new(seed(7));
        recipe.meta_physics = Some(MetaPhysicsOverrides {
            dimensions: Some(dimensions),
            ..MetaPhysicsOverrides::default()
        });
        assert!(recipe.merge().is_ok(), "{dimensions} dimensions is valid");
    }
}

#[test]
fn recipe_round_trips_through_json() {
    let mut recipe = WorldRecipe::new(seed(1234));
    recipe.archetype = Archetype::OceanWorld;
    recipe.name = Some("海之歌".to_owned());
    recipe.sapient_species_count = Some(3);
    recipe.meta_physics = Some(MetaPhysicsOverrides {
        light_speed: Some(0.5),
        has_magic_essence: Some(true),
        ..MetaPhysicsOverrides::default()
    });

    let json = serde_json::to_string(&recipe).expect("recipe is serialisable");
    let decoded: WorldRecipe = serde_json::from_str(&json).expect("recipe round-trips");

    assert_eq!(decoded, recipe);
    assert_eq!(decoded.seed, seed(1234));
    assert_eq!(decoded.archetype, Archetype::OceanWorld);
    // Unset fields stay absent instead of becoming `null`, so the JSON stays small
    // and a missing field keeps meaning "use the preset".
    assert!(!json.contains("null"));
    assert!(!json.contains("civilization_name"));
}

#[test]
fn a_recipe_without_a_seed_is_rejected_by_deserialisation() {
    let error = serde_json::from_str::<WorldRecipe>(r#"{"archetype":"realistic_earth"}"#)
        .expect_err("seed is required");
    assert!(
        error.to_string().contains("seed"),
        "error names the field: {error}"
    );
}

#[test]
fn unknown_recipe_fields_are_rejected() {
    let error = serde_json::from_str::<WorldRecipe>(r#"{"seed":7,"unknown_knob":1}"#)
        .expect_err("deny_unknown_fields");
    assert!(error.to_string().contains("unknown_knob"), "{error}");
}

#[test]
fn archetype_serde_uses_the_old_string_ids() {
    for (archetype, _, _, _, _, _) in PRESETS {
        let json = serde_json::to_string(archetype).expect("archetype serialises");
        assert_eq!(json, format!("\"{}\"", archetype.as_str()));
        let back: Archetype = serde_json::from_str(&json).expect("archetype round-trips");
        assert_eq!(back, *archetype);
    }

    // The default archetype is the one the old `recipeToConfig` used.
    assert_eq!(Archetype::default(), Archetype::RealisticEarth);
    let decoded: WorldRecipe = serde_json::from_str(r#"{"seed":7}"#).expect("archetype defaults");
    assert_eq!(decoded.archetype, Archetype::RealisticEarth);
    assert_eq!(recipe(Archetype::RealisticEarth, 7).name, "类地世界");
}
