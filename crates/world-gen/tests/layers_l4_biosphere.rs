//! L4 (biosphere): eligibility, per-zone counts, the global species cap, sapient
//! gating, derived sapient traits and determinism.
//!
//! [`world_gen::pipeline::generate`] cannot be used yet — it still stops at L5/L6 —
//! so every test drives L0 → L4 directly, the way `layers_l2_l3.rs` drives L0 → L3.
//!
//! Two kinds of test appear here:
//!
//! * assertions against the *shipped* content pack (`assets/content/**`), which pin
//!   the rules the release build actually applies;
//! * assertions against a *synthetic* pack, built by cloning the shipped
//!   [`BiosphereRules`] / replacing [`SpeciesTemplate`]s, whenever the invariant
//!   cannot be observed in the shipped data (for example: the shipped
//!   `habitat_climate_compat` table has a positive entry in every climate column,
//!   so no shipped template is ever ineligible for a zone).

mod common;

use std::collections::BTreeSet;

use common::{encode, recipe};
use world_content::{
    BiochemistryCode, BiosphereRules, BodyPlanCode, ClimateCode, CountMode, DietCode, HabitatCode,
    PreyCode, SizeRange, SpeciesTemplate, TrophicCode,
};
use world_gen::error::GenError;
use world_gen::layers::biosphere::{self, plan_roster, supplied_prey};
use world_gen::layers::celestial::CelestialSystem;
use world_gen::layers::climate::{self, Climate, ClimateKind, ClimateZone};
use world_gen::layers::geology::{self, Geology};
use world_gen::layers::meta::MetaPhysics;
use world_gen::{Archetype, Fixed, ResolvedContent};

/// Every layer a biosphere test needs, already built for one `(archetype, seed)`.
struct World {
    recipe: world_gen::config::ResolvedRecipe,
    content: ResolvedContent<'static>,
    meta: MetaPhysics,
    celestial: CelestialSystem,
    geology: Geology,
    climate: Climate,
}

/// Runs L0 → L3 and keeps the resolved content, so L4 can be called repeatedly.
fn build_world(archetype: Archetype, raw_seed: u64) -> World {
    let pack = world_content::ContentPack::embedded().expect("embedded content pack");
    let resolved = recipe(archetype, raw_seed);
    let content = ResolvedContent::resolve(pack, resolved.archetype).expect("resolved content");
    let meta = MetaPhysics::build(&resolved).expect("L0");
    let celestial = CelestialSystem::build(&resolved, &meta).expect("L1");
    let geology = geology::build(&resolved, &meta, &celestial).expect("L2");
    let climate = climate::build(&resolved, &meta, &celestial, &geology, &content).expect("L3");
    World {
        recipe: resolved,
        content,
        meta,
        celestial,
        geology,
        climate,
    }
}

impl World {
    /// `biosphere::build` with this world's inputs.
    fn build(&self) -> Result<world_gen::layers::biosphere::Biosphere, GenError> {
        biosphere::build(
            &self.recipe,
            &self.meta,
            &self.celestial,
            &self.geology,
            &self.climate,
            &self.content,
        )
    }

    /// [`plan_roster`] with this world's inputs.
    fn roster(&self) -> Result<biosphere::Roster, GenError> {
        plan_roster(&self.recipe, &self.celestial, &self.climate, &self.content)
    }

    /// Replaces the biosphere rules, keeping everything else (`Box::leak` gives the
    /// `'static` reference the resolved content insists on).
    fn with_rules(mut self, rules: BiosphereRules) -> Self {
        self.content = ResolvedContent {
            biosphere: Box::leak(Box::new(rules)),
            ..self.content
        };
        self
    }

    /// Replaces the species catalog.
    fn with_species(mut self, species: Vec<SpeciesTemplate>) -> Self {
        self.content = ResolvedContent {
            species: Box::leak(species.into_boxed_slice()),
            ..self.content
        };
        self
    }

    /// Sets a hard species cap without re-running recipe validation.
    fn with_cap(mut self, cap: u16) -> Self {
        self.recipe.species_cap = cap;
        self
    }

    /// Sets whether sapients are allowed at all.
    fn with_sapients_allowed(mut self, allowed: bool) -> Self {
        self.recipe.allow_sapient = allowed;
        self
    }

    /// Sets how many sapients the recipe asks for (ignored in random count mode).
    fn with_requested_sapients(mut self, count: u16) -> Self {
        self.recipe.sapient_species_count = count;
        self
    }

    /// Overrides how the preset says to read the sapient count.
    ///
    /// Every shipped archetype is `CountMode::Fixed` — `custom` used to be
    /// `Random`, which made an explicitly set `sapient_species_count` on the
    /// recipe a lie. The `Random` branch still exists for a future author, so it
    /// is exercised through this setter rather than through the shipped data.
    fn with_sapient_count_mode(mut self, mode: CountMode) -> Self {
        let mut template = self.content.archetype.clone();
        template.preset.sapient_species_count_mode = mode;
        self.content = ResolvedContent {
            archetype: Box::leak(Box::new(template)),
            ..self.content
        };
        self
    }

    /// Replaces L3's output with a hand-built climate.
    fn with_climate(mut self, climate: Climate) -> Self {
        self.climate = climate;
        self
    }
}

/// The shipped rules, cloned and mutated.
fn mutated_rules(mutate: impl FnOnce(&mut BiosphereRules)) -> BiosphereRules {
    let pack = world_content::ContentPack::embedded().expect("embedded content pack");
    let mut rules = pack.biosphere_rules().clone();
    mutate(&mut rules);
    rules
}

/// Position of `habitat` in the rules' own `habitat_codes` (the row order of the
/// compatibility matrices). Read from the data instead of assuming an enum ordinal.
fn habitat_row(rules: &BiosphereRules, habitat: HabitatCode) -> usize {
    rules
        .habitat_codes
        .iter()
        .position(|code| *code == habitat)
        .unwrap_or_else(|| panic!("habitat_codes does not list {habitat:?}"))
}

/// Position of `kind` in the rules' own `climate_codes` (the column order).
///
/// `ClimateKind` has no `as_str`-to-`ClimateCode` conversion, so the two are matched
/// through their serialised ids — exactly the strings `biosphere.json` spells out.
fn climate_column(rules: &BiosphereRules, kind: ClimateKind) -> usize {
    let name = kind.as_str();
    rules
        .climate_codes
        .iter()
        .position(|code| code_name(code) == name)
        .unwrap_or_else(|| panic!("climate_codes does not list {name}"))
}

/// The serde id of a content code (`tropical_rainforest`, `terrestrial`, ...).
fn code_name(code: &impl serde::Serialize) -> String {
    serde_json::to_string(code)
        .expect("content codes serialise")
        .trim_matches('"')
        .to_owned()
}

/// The highest `habitat_climate_compat` any of the template's habitats reaches in
/// the given climate column; `<= 0` means "cannot live there".
fn best_compat(rules: &BiosphereRules, template: &SpeciesTemplate, column: usize) -> i8 {
    template
        .habitat_tags
        .iter()
        .map(|habitat| rules.habitat_climate_compat[habitat_row(rules, *habitat)][column])
        .max()
        .unwrap_or(0)
}

/// Finds a template by id in the world's catalog.
fn template<'a>(content: &'a ResolvedContent<'_>, id: &str) -> &'a SpeciesTemplate {
    content
        .species
        .iter()
        .find(|template| template.id == id)
        .unwrap_or_else(|| panic!("catalog has no template {id}"))
}

/// A synthetic catalog entry: terrestrial, mid-sized, weight `weight`.
fn synthetic_species(id: &str, weight: i32) -> SpeciesTemplate {
    SpeciesTemplate {
        id: id.to_owned(),
        name_zh: id.to_owned(),
        weight,
        habitat_tags: vec![HabitatCode::Terrestrial],
        trophic_level: TrophicCode::SecondaryConsumer,
        diet: DietCode::Omnivore,
        biochemistries: vec![BiochemistryCode::CarbonWater],
        body_plans: vec![BodyPlanCode::Bilateral],
        can_be_sapient: false,
        life_span_years: 40,
        offspring_per_year: 2,
        size_grams: SizeRange {
            min: 10_000,
            max: 100_000,
        },
    }
}

/// Asserts a generated name obeys the pack's naming contract: the global
/// character bounds and the validated charset. A blank name fails the lower
/// bound, so this subsumes a mere "not empty" check.
fn assert_naming_bounds(world: &World, name: &str, context: &str) {
    let bounds = world.content.naming.global_bounds;
    let chars = u32::try_from(name.chars().count()).unwrap_or(u32::MAX);
    assert!(
        chars >= bounds.min_chars && chars <= bounds.max_chars,
        "{context}: `{name}` has {chars} characters, outside [{}, {}]",
        bounds.min_chars,
        bounds.max_chars
    );
    assert!(
        name.chars().all(|character| character.is_ascii_alphabetic()
            || character == '-'
            || character == '\''),
        "{context}: `{name}` uses characters outside the name charset"
    );
}

/// A climate with exactly one zone, so a synthetic catalog is tested against a
/// known set of climate columns.
fn single_zone_climate(kind: ClimateKind, temperature_c: i64, precipitation_mm: i64) -> Climate {
    let zone = ClimateZone {
        kind,
        x: 1,
        y: 0,
        avg_temperature_c: Fixed::from_whole(temperature_c),
        avg_precipitation_mm: Fixed::from_whole(precipitation_mm),
    };
    Climate {
        zones: vec![zone],
        mean_temperature_c: Fixed::from_whole(temperature_c),
        mean_precipitation_mm: Fixed::from_whole(precipitation_mm),
    }
}

/// The prey codes a zone offers, derived from the species the layer placed in it.
fn prey_in_zone(zone: &biosphere::ZoneRoster, content: &ResolvedContent<'_>) -> BTreeSet<PreyCode> {
    zone.species
        .iter()
        .map(|id| supplied_prey(template(content, id).trophic_level))
        .collect()
}

/// Whether `id` can eat something that is actually in `zone`: the legal food web the
/// layer promises, checked through the author-supplied `diet_prey_matrix`.
///
/// Producers fix their own carbon and are exempt; every other trophic level needs at
/// least one prey code present in the same zone for which its diet row is `1`.
fn feeds_legally(id: &str, zone: &biosphere::ZoneRoster, content: &ResolvedContent<'_>) -> bool {
    let rules = content.biosphere;
    let placed = template(content, id);
    if placed.trophic_level == TrophicCode::Producer {
        return true;
    }
    let row = rules
        .diet_codes
        .iter()
        .position(|code| *code == placed.diet)
        .and_then(|row| rules.diet_prey_matrix.get(row))
        .unwrap_or_else(|| panic!("{id}: diet_prey_matrix has no row for {:?}", placed.diet));
    prey_in_zone(zone, content).iter().any(|prey| {
        rules
            .prey_codes
            .iter()
            .position(|code| code == prey)
            .and_then(|column| row.get(column))
            .is_some_and(|value| *value == 1)
    })
}

/// Whether `id` at `position` has permitted prey *earlier in the same zone list*.
///
/// The layer places species one at a time in trophic order, so a consumer can only be
/// placed after something it eats is already there. Checking the order (not just the
/// set) is what makes the food web a construction property rather than a coincidence.
fn prey_before(
    position: usize,
    zone: &biosphere::ZoneRoster,
    content: &ResolvedContent<'_>,
) -> bool {
    let rules = content.biosphere;
    let placed = template(content, &zone.species[position]);
    if placed.trophic_level == TrophicCode::Producer {
        return true;
    }
    let row = rules
        .diet_codes
        .iter()
        .position(|code| *code == placed.diet)
        .and_then(|row| rules.diet_prey_matrix.get(row))
        .unwrap_or_else(|| panic!("{placed:?}: diet_prey_matrix has no row for its diet"));
    zone.species[..position].iter().any(|earlier| {
        let prey = supplied_prey(template(content, earlier).trophic_level);
        rules
            .prey_codes
            .iter()
            .position(|code| *code == prey)
            .and_then(|column| row.get(column))
            .is_some_and(|value| *value == 1)
    })
}

#[test]
fn jungle_worlds_fill_their_rainforest_zone() {
    // L3 guarantees a tropical rainforest for this archetype, so the rainforest zone
    // must come back with a non-empty species set — and those species must be real
    // catalog entries, not placeholders.
    for raw_seed in 1..=12_u64 {
        let world = build_world(Archetype::JungleWorld, raw_seed);
        let roster = world.roster().expect("L4 roster");
        let biosphere = world.build().expect("L4");

        let rainforest = roster
            .zones
            .iter()
            .find(|zone| zone.kind == ClimateKind::TropicalRainforest)
            .unwrap_or_else(|| panic!("jungle_world seed {raw_seed} has no rainforest zone"));
        // The default cap is far above this zone's target and the catalog has
        // enough jungle-compatible templates, so the zone must be filled *exactly*
        // to its target, not merely non-empty: a short fill would mean the catalog
        // is starved again.
        assert_eq!(
            rainforest.species.len(),
            rainforest.target as usize,
            "jungle_world seed {raw_seed} did not fill its rainforest target {}",
            rainforest.target
        );
        for id in &rainforest.species {
            template(&world.content, id);
        }

        assert!(biosphere.has_life(), "jungle_world seed {raw_seed}");
        assert!(biosphere.species_count > 0, "jungle_world seed {raw_seed}");
    }
}

#[test]
fn tropical_only_species_never_cross_into_an_ice_world() {
    // The shipped compatibility table gives every climate column at least one
    // positive habitat, so "ineligible" cannot be observed as-is. This synthetic pack
    // makes it observable: `terrestrial` reaches positive compatibility *only* in the
    // tropical rainforest column, and the catalog holds a single terrestrial-only
    // species. That species is therefore a strict tropical specialist.
    let rules = mutated_rules(|rules| {
        let row = habitat_row(rules, HabitatCode::Terrestrial);
        let column = rules
            .climate_codes
            .iter()
            .position(|code| *code == ClimateCode::TropicalRainforest)
            .expect("climate_codes lists the tropical rainforest");
        for (position, value) in rules.habitat_climate_compat[row].iter_mut().enumerate() {
            *value = if position == column { 3 } else { 0 };
        }
    });
    assert_eq!(
        rules.habitat_climate_compat[habitat_row(&rules, HabitatCode::Terrestrial)],
        {
            let mut expected = vec![0_i8; 15];
            expected[rules
                .climate_codes
                .iter()
                .position(|code| *code == ClimateCode::TropicalRainforest)
                .expect("tropical rainforest column")] = 3;
            expected
        },
        "the synthetic table must leave exactly one positive terrestrial column"
    );

    let mut bloom = synthetic_species("tropical_bloom", 20);
    bloom.habitat_tags = vec![HabitatCode::Terrestrial];
    // A producer: producers are self-feeding, so the food-web rule of the layer
    // cannot interfere with what this test measures (climate eligibility only).
    bloom.trophic_level = TrophicCode::Producer;
    bloom.diet = DietCode::Herbivore;

    // Jungle worlds: a rainforest zone exists, so the specialist is selected there and
    // nowhere else — it is the world's only species.
    for raw_seed in 1..=6_u64 {
        let world = build_world(Archetype::JungleWorld, raw_seed)
            .with_rules(rules.clone())
            .with_species(vec![bloom.clone()]);
        let roster = world.roster().expect("L4 roster");
        let rainforest = roster
            .zones
            .iter()
            .find(|zone| zone.kind == ClimateKind::TropicalRainforest)
            .unwrap_or_else(|| panic!("jungle_world seed {raw_seed} has no rainforest zone"));

        assert_eq!(
            rainforest.species,
            vec!["tropical_bloom".to_owned()],
            "jungle_world seed {raw_seed} did not select the tropical specialist"
        );
        let elsewhere: Vec<&str> = roster
            .zones
            .iter()
            .filter(|zone| zone.kind != ClimateKind::TropicalRainforest)
            .flat_map(|zone| zone.species.iter().map(String::as_str))
            .collect();
        assert!(
            elsewhere.is_empty(),
            "jungle_world seed {raw_seed} placed the tropical specialist outside the rainforest: {elsewhere:?}"
        );

        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.species_count, 1);
        assert!(biosphere.has_life());
    }

    // Ice worlds: no rainforest zone, so every zone has zero eligible templates. That
    // is a legitimate empty biosphere, not an error.
    for raw_seed in 1..=6_u64 {
        let world = build_world(Archetype::IceWorld, raw_seed)
            .with_rules(rules.clone())
            .with_species(vec![bloom.clone()]);
        assert!(
            world.climate.is_tropical_rainforest().is_none(),
            "ice_world seed {raw_seed} has a rainforest zone"
        );

        let roster = world.roster().expect("L4 roster");
        // L4 must mirror L3 zone-for-zone: the roster is never empty and never
        // adds or drops a zone relative to the climate it was built from.
        assert_eq!(
            roster.zones.len(),
            world.climate.zones.len(),
            "ice_world seed {raw_seed}: one roster entry per climate zone"
        );
        assert!(
            !roster.zones.is_empty(),
            "ice_world seed {raw_seed}: L3 emits at least one zone"
        );
        for zone in &roster.zones {
            assert!(
                zone.target > 0,
                "ice_world seed {raw_seed}: the rules asked for no species at all, \
                 so an empty zone would prove nothing"
            );
            assert!(
                zone.species.is_empty(),
                "ice_world seed {raw_seed}: {} selected for {}",
                zone.species.join(", "),
                zone.kind.as_str()
            );
        }
        assert!(
            roster.sapients.is_empty(),
            "the synthetic species is not sapient"
        );

        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.species_count, 0, "ice_world seed {raw_seed}");
        assert!(!biosphere.has_life(), "ice_world seed {raw_seed}");
    }
}

#[test]
fn every_zone_stays_inside_its_climate_bounds_and_the_global_cap() {
    let mut full_zones = 0_usize;

    for archetype in Archetype::ALL {
        for raw_seed in 1..=6_u64 {
            let world = build_world(archetype, raw_seed);
            let rules = world.content.biosphere;
            let roster = world.roster().expect("L4 roster");
            let biosphere = world.build().expect("L4");

            assert_eq!(
                roster.zones.len(),
                world.climate.zones.len(),
                "{} seed {raw_seed}: one roster entry per climate zone",
                archetype.as_str()
            );
            for (zone, climate_zone) in roster.zones.iter().zip(&world.climate.zones) {
                assert_eq!(
                    zone.kind,
                    climate_zone.kind,
                    "{} seed {raw_seed}: roster order must follow climate order",
                    archetype.as_str()
                );
                let range = rules.species_count_by_climate[climate_column(rules, zone.kind)];
                assert!(
                    (range.min..=range.max).contains(&zone.target),
                    "{} seed {raw_seed}: {} target {} outside {}..={}",
                    archetype.as_str(),
                    zone.kind.as_str(),
                    zone.target,
                    range.min,
                    range.max
                );
                assert!(
                    zone.species.len() <= zone.target as usize,
                    "{} seed {raw_seed}: {} picked {} > target {}",
                    archetype.as_str(),
                    zone.kind.as_str(),
                    zone.species.len(),
                    zone.target
                );
                if zone.species.len() == zone.target as usize {
                    full_zones += 1;
                }
            }

            let total = biosphere.species_count as usize + biosphere.sapient_species.len();
            assert!(
                total <= usize::from(world.recipe.species_cap),
                "{} seed {raw_seed}: {total} species exceed the cap {}",
                archetype.as_str(),
                world.recipe.species_cap
            );
            assert_eq!(
                biosphere.species_count as usize,
                roster.species_count() as usize,
                "{} seed {raw_seed}: the count must be the roster's zone total",
                archetype.as_str()
            );

            // One template id at most once per world, including sapients.
            let ids: Vec<&str> = roster
                .zones
                .iter()
                .flat_map(|zone| zone.species.iter().map(String::as_str))
                .chain(roster.sapients.iter().map(String::as_str))
                .collect();
            let distinct = ids.iter().collect::<BTreeSet<_>>().len();
            assert_eq!(
                distinct,
                ids.len(),
                "{} seed {raw_seed}: a template was selected twice",
                archetype.as_str()
            );
        }
    }

    // Non-vacuity: at the default cap the catalog, not the cap, decides fill, so the
    // property to prove here is that targets genuinely fill somewhere. Truncation can no
    // longer arise at the default cap of 64 once the catalog is large enough, so it is
    // proved separately below with a cap that actually binds — a guard that demands
    // truncation while the data never truncates would force the data to stay starved.
    assert!(full_zones > 0, "no zone ever filled its target");

    // A cap that binds must truncate *and* be spent exactly: the cap is one budget shared
    // across zones, not a per-zone allowance.
    let capped = build_world(Archetype::RealisticEarth, 5).with_cap(8);
    let capped_roster = capped.roster().expect("L4 roster");
    let placed: usize = capped_roster
        .zones
        .iter()
        .map(|zone| zone.species.len())
        .sum();
    assert_eq!(
        placed + capped_roster.sapients.len(),
        usize::from(capped.recipe.species_cap),
        "a binding cap must be spent exactly, not left part-used"
    );
    assert!(
        capped_roster
            .zones
            .iter()
            .any(|zone| zone.species.len() < zone.target as usize),
        "with a cap of eight some zone must be short of its target"
    );

    let world = build_world(Archetype::RealisticEarth, 5).with_cap(1024);
    let roster = world.roster().expect("L4 roster");
    assert_eq!(
        roster.zones[0].species.len(),
        roster.zones[0].target as usize,
        "with a cap of 1024 the first zone must fill its whole target"
    );

    // A cap of one is spent entirely on the sapient, leaving nothing for a zone.
    let world = build_world(Archetype::RealisticEarth, 5).with_cap(1);
    let biosphere = world.build().expect("L4");
    assert_eq!(biosphere.sapient_species.len(), 1);
    assert_eq!(biosphere.species_count, 0);
    assert!(biosphere.has_life(), "the sapient still counts as life");
}

#[test]
fn no_species_lands_in_a_zone_it_cannot_inhabit() {
    // `habitat_climate_compat[habitat][climate] == 0` means "cannot live there", so a
    // selected template must always have at least one habitat tag above zero for the
    // zone it was selected for. In the shipped data the only zero cell is
    // subterranean × oceanic, which is what makes this test non-vacuous.
    let mut oceanic_zones = 0_usize;
    let mut zero_cells = 0_usize;

    for archetype in Archetype::ALL {
        for raw_seed in 1..=6_u64 {
            let world = build_world(archetype, raw_seed);
            let rules = world.content.biosphere;
            if rules.habitat_climate_compat[habitat_row(rules, HabitatCode::Subterranean)]
                [climate_column(rules, ClimateKind::Oceanic)]
                != 0
            {
                continue;
            }
            zero_cells += 1;
            let roster = world.roster().expect("L4 roster");

            for zone in &roster.zones {
                if zone.kind == ClimateKind::Oceanic {
                    oceanic_zones += 1;
                }
                let column = climate_column(rules, zone.kind);
                for id in &zone.species {
                    let template = template(&world.content, id);
                    assert!(
                        best_compat(rules, template, column) > 0,
                        "{} seed {raw_seed}: {} was selected for {}, where none of its \
                         habitats reach a positive compatibility ({:?}, column {column})",
                        archetype.as_str(),
                        id,
                        zone.kind.as_str(),
                        template.habitat_tags
                    );
                }
            }
        }
    }

    assert!(zero_cells > 0, "the shipped table lost its only zero cell");
    assert!(
        oceanic_zones > 0,
        "no oceanic zone was generated, so the subterranean exclusion was never exercised"
    );

    // The one shipped species that is exclusively subterranean.
    let world = build_world(Archetype::RealisticEarth, 1);
    let lichen = template(&world.content, "crystal_lichen");
    assert_eq!(lichen.habitat_tags, vec![HabitatCode::Subterranean]);

    // Deterministic version of the same rule: hand L4 an oceanic-only climate and a
    // catalog holding nothing but that subterranean specialist. Every habitat tag of
    // `crystal_lichen` has compatibility 0 for `oceanic`, so no zone may select it —
    // if the eligibility check disappeared, this world would suddenly have life.
    let ocean = Climate {
        zones: vec![world_gen::layers::climate::ClimateZone {
            kind: ClimateKind::Oceanic,
            x: 1,
            y: 0,
            avg_temperature_c: world_gen::Fixed::from_whole(12),
            avg_precipitation_mm: world_gen::Fixed::from_whole(900),
        }],
        mean_temperature_c: world_gen::Fixed::from_whole(12),
        mean_precipitation_mm: world_gen::Fixed::from_whole(900),
    };
    let world = build_world(Archetype::RealisticEarth, 1)
        .with_climate(ocean)
        .with_species(vec![lichen.clone()]);
    let roster = world.roster().expect("L4 roster");
    assert_eq!(roster.zones.len(), 1);
    assert!(
        roster.zones[0].target > 0,
        "the rules must ask for species, or an empty zone proves nothing"
    );
    assert!(
        roster.zones[0].species.is_empty(),
        "a subterranean-only species was selected for an oceanic zone"
    );
    let biosphere = world.build().expect("L4");
    assert_eq!(biosphere.species_count, 0);
    assert!(
        !biosphere.has_life(),
        "an inhabitable-by-nobody world must report no life"
    );
}

#[test]
fn sapients_are_gated_by_recipe_diet_trophic_and_mass() {
    // A recipe that forbids sapients keeps the count at zero even though the shipped
    // catalog has an eligible candidate.
    for raw_seed in 1..=6_u64 {
        let world = build_world(Archetype::RealisticEarth, raw_seed).with_sapients_allowed(false);
        let roster = world.roster().expect("L4 roster");
        assert!(
            roster.sapients.is_empty(),
            "allow_sapient = false still produced {:?}",
            roster.sapients
        );
        let biosphere = world.build().expect("L4");
        assert!(biosphere.sapient_species.is_empty());
        assert!(biosphere.first_sapient().is_none());
    }

    // One template breaks each gate exactly once. Only the first two may be chosen.
    let mut valid = synthetic_species("valid_sapient", 10);
    valid.can_be_sapient = true;
    valid.trophic_level = TrophicCode::SecondaryConsumer;
    valid.diet = DietCode::Omnivore;
    valid.size_grams = SizeRange {
        min: 30_000,
        max: 90_000,
    };

    let mut on_the_boundary = synthetic_species("mass_on_the_boundary", 10);
    on_the_boundary.can_be_sapient = true;
    on_the_boundary.trophic_level = TrophicCode::Apex;
    on_the_boundary.diet = DietCode::Carnivore;
    // Exactly `min_body_mass_g`: the comparison is inclusive on `size_grams.min`.
    on_the_boundary.size_grams = SizeRange {
        min: 1_000,
        max: 2_000,
    };

    let mut wrong_diet = synthetic_species("wrong_diet", 10);
    wrong_diet.can_be_sapient = true;
    wrong_diet.diet = DietCode::Herbivore;
    wrong_diet.trophic_level = TrophicCode::SecondaryConsumer;
    wrong_diet.size_grams = SizeRange {
        min: 40_000,
        max: 40_000,
    };

    let mut wrong_trophic = synthetic_species("wrong_trophic", 10);
    wrong_trophic.can_be_sapient = true;
    wrong_trophic.diet = DietCode::Carnivore;
    wrong_trophic.trophic_level = TrophicCode::Producer;
    wrong_trophic.size_grams = SizeRange {
        min: 40_000,
        max: 40_000,
    };

    let mut too_light = synthetic_species("too_light", 10);
    too_light.can_be_sapient = true;
    too_light.diet = DietCode::Carnivore;
    too_light.trophic_level = TrophicCode::Apex;
    // One gram under the inclusive boundary.
    too_light.size_grams = SizeRange { min: 999, max: 999 };

    let expected: BTreeSet<&str> = ["valid_sapient", "mass_on_the_boundary"]
        .into_iter()
        .collect();

    for raw_seed in 1..=4_u64 {
        let world = build_world(Archetype::RealisticEarth, raw_seed)
            .with_requested_sapients(8)
            .with_species(vec![
                valid.clone(),
                on_the_boundary.clone(),
                wrong_diet.clone(),
                wrong_trophic.clone(),
                too_light.clone(),
            ]);
        let roster = world.roster().expect("L4 roster");
        let chosen: BTreeSet<&str> = roster.sapients.iter().map(String::as_str).collect();
        assert_eq!(
            chosen, expected,
            "seed {raw_seed}: a candidate that breaks a sapience rule was chosen"
        );
        assert_eq!(roster.sapients.len(), expected.len());

        // Requesting more than the candidates never multiplies them, and the cap
        // cannot be exceeded.
        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.sapient_species.len(), expected.len());
        for traits in &biosphere.sapient_species {
            assert_naming_bounds(
                &world,
                &traits.common_name,
                &format!("seed {raw_seed}: a sapient's common name"),
            );
        }
    }

    // The shipped catalog offers three sapient-capable templates, so `high_fantasy`'s
    // request for two is satisfied exactly.
    let world = build_world(Archetype::HighFantasy, 1);
    assert_eq!(world.recipe.sapient_species_count, 2);
    assert_eq!(world.build().expect("L4").sapient_species.len(), 2);

    // Requesting eight (the shipped `max_sapient_species`) cannot invent candidates:
    // the count clamps down to the three that exist, without repeats.
    let world = build_world(Archetype::HighFantasy, 1).with_requested_sapients(8);
    assert_eq!(
        world.content.biosphere.sapience_rules.max_sapient_species,
        8
    );
    let expected_sapients: BTreeSet<&str> = world
        .content
        .species
        .iter()
        .filter(|template| template.can_be_sapient)
        .map(|template| template.id.as_str())
        .collect();
    assert_eq!(
        expected_sapients.len(),
        3,
        "the shipped catalog holds three sapient-capable templates"
    );
    let roster = world.roster().expect("L4 roster");
    assert_eq!(
        roster
            .sapients
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>(),
        expected_sapients,
        "every sapient-capable template is selected once"
    );
    assert_eq!(world.build().expect("L4").sapient_species.len(), 3);

    // `custom` reads the recipe's count like every other archetype: the preset's
    // mode is `fixed` in the shipped pack. It used to be `random`, which silently
    // ignored an explicitly set `sapient_species_count` — the one thing the merge
    // rule forbids. Two tables disagreeing was the root cause; the content pack no
    // longer carries the duplicated fields at all.
    let world = build_world(Archetype::Custom, 1);
    assert_eq!(
        world.content.archetype.preset.sapient_species_count_mode,
        CountMode::Fixed,
        "custom must honour the recipe's sapient count"
    );
    assert_eq!(world.recipe.sapient_species_count, 1);
    assert_eq!(
        world.roster().expect("L4 roster").sapients.len(),
        1,
        "the shipped custom preset asks for exactly one sapient"
    );

    // The `random` mode is still reachable and still means "uniform in
    // `1..=max_sapient_species`, ignoring the recipe". It is forced here because no
    // shipped archetype uses it.
    //
    // The shipped catalog has only three sapient-capable templates, and the count is
    // clamped by that: with three candidates every draw of three or more collapses
    // to 3, which would hide the draw entirely. So this case widens the catalog to
    // eight qualifying candidates first, making the drawn number observable.
    let seed_world = build_world(Archetype::Custom, 1);
    let mut species = seed_world.content.species.to_vec();
    let base = template(&seed_world.content, "abyssal_hunter").clone();
    for index in 0..5u8 {
        let mut extra = base.clone();
        extra.id = format!("synthetic_sapient_{index}");
        species.push(extra);
    }
    drop(seed_world);
    let wide = |seed: u64| {
        build_world(Archetype::Custom, seed)
            .with_species(species.clone())
            .with_sapient_count_mode(CountMode::Random)
            .with_requested_sapients(0)
    };

    // R2 种子链接线之后，seed 1 这次抽到 1 个（流改由 S4 行星种子开）。用 seed 3 固定这组
    // 断言：它抽 6 个，既不是下界也不是上界，能证明抽样真的发生、没有塌缩成 1。
    let world = wide(3);
    let roster = world.roster().expect("L4 roster");
    assert_eq!(
        roster.sapients.len(),
        6,
        "seed 3 must draw six sapients from the widened catalog"
    );
    assert_eq!(
        roster.sapients,
        world.roster().expect("L4 roster").sapients,
        "a random count is still deterministic for one seed"
    );

    // The recipe's count must be ignored: two recipes that ask for completely
    // different counts draw identically for one seed.
    let asked_zero = wide(3).with_requested_sapients(0);
    let asked_eight = wide(3).with_requested_sapients(8);
    assert_eq!(
        asked_zero.roster().expect("L4 roster").sapients,
        asked_eight.roster().expect("L4 roster").sapients,
        "random mode must ignore the recipe's sapient count"
    );

    // And it must actually vary with the seed, staying inside `1..=8`. The seeds
    // are literal, so this is a stable assertion rather than a flaky one.
    let counts: BTreeSet<usize> = (1..=8u64)
        .map(|seed| wide(seed).roster().expect("L4 roster").sapients.len())
        .collect();
    assert!(
        counts.len() > 1,
        "the random mode must vary with the seed, saw counts {counts:?}"
    );
    assert!(
        counts.iter().all(|count| (1..=8).contains(count)),
        "a random count stays inside 1..=max_sapient_species, saw {counts:?}"
    );
}

#[test]
fn sapient_traits_are_derived_from_body_plan_and_chemistry() {
    // Three one-species catalogs separate the two derived booleans.
    let cases = [
        // (body plan, chemistries, manipulators, fire_use)
        (
            vec![BodyPlanCode::Bilateral],
            vec![BiochemistryCode::CarbonWater],
            true,
            true,
        ),
        (
            vec![BodyPlanCode::Bilateral],
            vec![BiochemistryCode::Exotic],
            true,
            false,
        ),
        (
            vec![BodyPlanCode::Colonial],
            vec![BiochemistryCode::CarbonWater],
            false,
            false,
        ),
    ];

    for (plans, chemistries, manipulators, fire_use) in cases {
        let mut candidate = synthetic_species("derived_sapient", 10);
        candidate.can_be_sapient = true;
        candidate.diet = DietCode::Omnivore;
        candidate.trophic_level = TrophicCode::SecondaryConsumer;
        candidate.size_grams = SizeRange {
            min: 50_000,
            max: 60_000,
        };
        candidate.body_plans = plans.clone();
        candidate.biochemistries = chemistries.clone();

        let world = build_world(Archetype::RealisticEarth, 3)
            .with_requested_sapients(1)
            .with_species(vec![candidate]);
        let biosphere = world.build().expect("L4");
        assert_eq!(biosphere.sapient_species.len(), 1);
        let traits = biosphere.first_sapient().expect("one sapient");
        assert_eq!(
            traits.manipulators, manipulators,
            "body plans {plans:?} should give manipulators = {manipulators}"
        );
        assert_eq!(
            traits.fire_use, fire_use,
            "body plans {plans:?} with {chemistries:?} should give fire_use = {fire_use}"
        );
        assert_naming_bounds(
            &world,
            &traits.common_name,
            &format!("body plans {plans:?} common name"),
        );
    }
}

#[test]
fn identical_seeds_encode_identically_and_distinct_seeds_diverge() {
    let mut seen = BTreeSet::new();

    for archetype in [
        Archetype::RealisticEarth,
        Archetype::JungleWorld,
        Archetype::IceWorld,
        Archetype::HighFantasy,
        Archetype::Custom,
    ] {
        for raw_seed in [1_u64, 9, 34] {
            let first = build_world(archetype, raw_seed);
            let second = build_world(archetype, raw_seed);
            let first_bytes = encode(&first.build().expect("L4"));
            let second_bytes = encode(&second.build().expect("L4"));
            assert_eq!(
                first_bytes,
                second_bytes,
                "{} seed {raw_seed}: L4 is not reproducible",
                archetype.as_str()
            );
            assert_eq!(
                first.roster().expect("roster"),
                second.roster().expect("roster"),
                "{} seed {raw_seed}: the roster is not reproducible",
                archetype.as_str()
            );
            seen.insert(first_bytes);
        }
    }

    // Anti-vacuity: the encoding has to depend on the seed, otherwise the equality
    // check above would pass on a constant output.
    assert!(
        seen.len() > 1,
        "all seed/archetype pairs produced one identical biosphere"
    );
}

#[test]
fn two_hundred_seeds_across_every_archetype_stay_bounded() {
    let mut archetypes_seen = BTreeSet::new();
    let mut living_worlds = 0_usize;

    for raw_seed in 1..=200_u64 {
        let archetype = Archetype::ALL[(raw_seed as usize - 1) % Archetype::ALL.len()];
        archetypes_seen.insert(archetype.as_str());

        let world = build_world(archetype, raw_seed);
        let roster = world.roster().expect("L4 roster");
        let biosphere = world.build().expect("L4");

        assert_eq!(
            biosphere.species_count as usize,
            roster.species_count() as usize,
            "{} seed {raw_seed}: count disagrees with the roster",
            archetype.as_str()
        );
        assert_eq!(
            roster.zones.len(),
            world.climate.zones.len(),
            "{} seed {raw_seed}",
            archetype.as_str()
        );

        let total = biosphere.species_count as usize + biosphere.sapient_species.len();
        assert!(
            total <= usize::from(world.recipe.species_cap),
            "{} seed {raw_seed}: {total} species exceed the cap",
            archetype.as_str()
        );
        let ceiling: usize = roster.zones.iter().map(|zone| zone.target as usize).sum();
        assert!(
            biosphere.species_count as usize <= ceiling,
            "{} seed {raw_seed}: more species than the zones asked for",
            archetype.as_str()
        );

        if biosphere.has_life() {
            living_worlds += 1;
        }
        for id in roster
            .zones
            .iter()
            .flat_map(|zone| zone.species.iter())
            .chain(roster.sapients.iter())
        {
            template(&world.content, id);
        }
    }

    assert_eq!(
        archetypes_seen.len(),
        11,
        "the sweep must cover every archetype"
    );
    assert!(
        living_worlds > 100,
        "only {living_worlds} of 200 worlds had life, the sweep proves little"
    );
}

#[test]
fn climate_codes_must_match_the_compiled_climate_order() {
    // `species_count_by_climate` is indexed by `ClimateKind`, so a pack whose
    // `climate_codes` list disagrees with the compiled order would silently read the
    // wrong row. That must be a data error, not a wrong world.
    let rules = mutated_rules(|rules| rules.climate_codes.swap(0, 1));
    let world = build_world(Archetype::RealisticEarth, 1).with_rules(rules);
    let error = world
        .build()
        .expect_err("a swapped climate order must fail");
    assert!(
        matches!(error, GenError::Content { ref path, .. } if path == "rules/biosphere.json"),
        "expected a content error about rules/biosphere.json, got {error:?}"
    );

    // A truncated per-climate table is caught the same way.
    let rules = mutated_rules(|rules| {
        rules.species_count_by_climate.truncate(14);
    });
    let error = build_world(Archetype::RealisticEarth, 1)
        .with_rules(rules)
        .build()
        .expect_err("a short species_count_by_climate must fail");
    assert!(
        matches!(error, GenError::Content { ref path, .. } if path == "rules/biosphere.json"),
        "expected a content error about rules/biosphere.json, got {error:?}"
    );

    // So is a matrix with a missing column.
    let rules = mutated_rules(|rules| {
        rules.habitat_climate_compat[0].pop();
    });
    let error = build_world(Archetype::RealisticEarth, 1)
        .with_rules(rules)
        .build()
        .expect_err("a short habitat row must fail");
    assert!(
        matches!(error, GenError::Content { ref path, .. } if path == "rules/biosphere.json"),
        "expected a content error about rules/biosphere.json, got {error:?}"
    );

    // And a catalog whose selected id vanished: the roster is planned from the same
    // slice, so this is only reachable through an inconsistent catalog slice. Guard
    // the good path explicitly instead: every selected id exists in the catalog.
    let world = build_world(Archetype::JungleWorld, 2);
    let roster = world.roster().expect("L4 roster");
    for id in roster
        .zones
        .iter()
        .flat_map(|zone| zone.species.iter())
        .chain(roster.sapients.iter())
    {
        assert!(
            world.content.species.iter().any(|entry| &entry.id == id),
            "{id} is not in the catalog"
        );
    }
}

#[test]
fn a_zone_whose_only_candidates_are_carnivores_stays_empty() {
    // A secondary consumer can only live where something it may eat already lives. A
    // zone offering nothing but carnivores therefore degrades to zero species — the
    // documented degradation, not an error.
    let mut hunter = synthetic_species("lonely_hunter", 10);
    hunter.trophic_level = TrophicCode::SecondaryConsumer;
    hunter.diet = DietCode::Carnivore;
    let eligible_hunter = hunter.clone();

    let world = build_world(Archetype::JungleWorld, 1)
        .with_climate(single_zone_climate(
            ClimateKind::TropicalRainforest,
            24,
            2_400,
        ))
        .with_species(vec![hunter])
        .with_sapients_allowed(false);
    let roster = world.roster().expect("L4 roster");

    // Anti-vacuity: the hunter *is* climate-eligible here, so the food web is the only
    // reason it is absent. Without that rule this zone would hold one species.
    let rules = world.content.biosphere;
    let column = climate_column(rules, ClimateKind::TropicalRainforest);
    assert!(
        best_compat(rules, &eligible_hunter, column) > 0,
        "the synthetic hunter must be climate-eligible, otherwise this proves nothing"
    );

    assert_eq!(roster.zones.len(), 1);
    let zone = &roster.zones[0];
    assert_eq!(zone.kind, ClimateKind::TropicalRainforest);
    assert!(
        zone.target > 0,
        "the rules asked for no species, so an empty zone proves nothing"
    );
    assert!(
        zone.species.is_empty(),
        "a secondary consumer with no prey in its zone was placed: {:?}",
        zone.species
    );

    let biosphere = world.build().expect("L4");
    assert_eq!(biosphere.species_count, 0);
    assert!(
        !biosphere.has_life(),
        "a zone of carnivores alone is no biosphere"
    );
    assert_eq!(biosphere.zones, roster.zones);
}

#[test]
fn a_zone_is_filled_into_a_legal_food_web() {
    // One zone, three templates: a producer, a herbivore and a carnivore. All three are
    // climate-eligible, but only the chain as a whole is legal — the carnivore may only
    // appear after the herbivore it eats, which may only appear after the producer.
    let mut bloom = synthetic_species("chain_bloom", 10);
    bloom.trophic_level = TrophicCode::Producer;
    bloom.diet = DietCode::Herbivore;

    let mut grazer = synthetic_species("chain_grazer", 10);
    grazer.trophic_level = TrophicCode::PrimaryConsumer;
    grazer.diet = DietCode::Herbivore;

    let mut hunter = synthetic_species("chain_hunter", 10);
    hunter.trophic_level = TrophicCode::SecondaryConsumer;
    hunter.diet = DietCode::Carnivore;

    let world = build_world(Archetype::JungleWorld, 1)
        .with_climate(single_zone_climate(
            ClimateKind::TropicalRainforest,
            24,
            2_400,
        ))
        // Deliberately out of trophic order: the layer must order them itself.
        .with_species(vec![hunter, grazer, bloom])
        .with_sapients_allowed(false);
    let roster = world.roster().expect("L4 roster");
    let zone = &roster.zones[0];

    let placed: BTreeSet<&str> = zone.species.iter().map(String::as_str).collect();
    let expected: BTreeSet<&str> = ["chain_bloom", "chain_grazer", "chain_hunter"]
        .into_iter()
        .collect();
    assert_eq!(
        placed, expected,
        "the whole chain is eligible and must be placed: {:?}",
        zone.species
    );

    // The carnivore's permitted prey (a herbivore) is present in the same zone, and so
    // is the herbivore's (the producer).
    let prey = prey_in_zone(zone, &world.content);
    assert!(
        prey.contains(&PreyCode::Herbivore),
        "the carnivore has nothing to eat: prey codes in zone = {prey:?}"
    );
    assert!(
        prey.contains(&PreyCode::Producer),
        "the herbivore has nothing to eat: prey codes in zone = {prey:?}"
    );
    for id in &zone.species {
        assert!(
            feeds_legally(id, zone, &world.content),
            "{id} has no permitted prey in {:?}",
            zone.species
        );
    }
    // ...and it arrives in trophic order: the producer first, the carnivore last.
    for (position, id) in zone.species.iter().enumerate() {
        assert!(
            prey_before(position, zone, &world.content),
            "{id} at position {position} precedes the prey it eats: {:?}",
            zone.species
        );
    }
    assert_eq!(zone.species.len(), 3);
    assert_eq!(world.build().expect("L4").species_count, 3);
}

#[test]
fn shipped_worlds_only_place_species_that_can_eat_something_in_their_zone() {
    // The same legality check over the shipped catalog: no zone of any archetype may
    // contain a species whose permitted prey is absent from that zone.
    let mut zones_checked = 0_usize;
    let mut consumers_checked = 0_usize;

    for archetype in Archetype::ALL {
        for raw_seed in 1..=8_u64 {
            let world = build_world(archetype, raw_seed);
            let roster = world.roster().expect("L4 roster");
            for zone in &roster.zones {
                if zone.species.is_empty() {
                    continue;
                }
                zones_checked += 1;
                let prey = prey_in_zone(zone, &world.content);
                for (position, id) in zone.species.iter().enumerate() {
                    let placed = template(&world.content, id);
                    if placed.trophic_level == TrophicCode::Producer {
                        continue;
                    }
                    consumers_checked += 1;
                    assert!(
                        feeds_legally(id, zone, &world.content),
                        "{} seed {raw_seed}: {id} ({:?} / {:?}) sits in {} with no permitted prey; \
                         prey codes in zone = {prey:?}",
                        archetype.as_str(),
                        placed.trophic_level,
                        placed.diet,
                        zone.kind.as_str()
                    );
                    assert!(
                        prey_before(position, zone, &world.content),
                        "{} seed {raw_seed}: {id} sits at position {position} of {} before any prey \
                         it may eat; zone = {:?}",
                        archetype.as_str(),
                        zone.kind.as_str(),
                        zone.species
                    );
                }
            }
        }
    }

    assert!(
        zones_checked > 100,
        "only {zones_checked} non-empty zones were checked, the sweep proves little"
    );
    assert!(
        consumers_checked > 50,
        "only {consumers_checked} consumers were checked, the sweep proves little"
    );
}

#[test]
fn biosphere_zones_mirror_the_climate_and_the_roster() {
    // UPGRADE A: the output carries the per-zone roster, so a consumer can see which
    // species live in which climate. It must be exactly what `plan_roster` planned.
    for archetype in Archetype::ALL {
        for raw_seed in 1..=5_u64 {
            let world = build_world(archetype, raw_seed);
            let roster = world.roster().expect("L4 roster");
            let biosphere = world.build().expect("L4");

            assert_eq!(
                biosphere.zones.len(),
                world.climate.zones.len(),
                "{} seed {raw_seed}: one emitted zone per climate zone",
                archetype.as_str()
            );
            for (emitted, planned) in biosphere.zones.iter().zip(&roster.zones) {
                assert_eq!(
                    emitted,
                    planned,
                    "{} seed {raw_seed}: the emitted zone disagrees with the plan",
                    archetype.as_str()
                );
            }

            let recomputed: usize = biosphere.zones.iter().map(|zone| zone.species.len()).sum();
            assert_eq!(
                recomputed,
                biosphere.species_count as usize,
                "{} seed {raw_seed}: species_count is not the non-sapient zone total",
                archetype.as_str()
            );
            assert_eq!(biosphere.species_count, roster.species_count());
        }
    }
}
